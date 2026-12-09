//! Android: start-up, folders, and the few things only Java can do
//! (the call notification that keeps the mic alive, opening links, permissions).
//! The Java side is android/app/src/main/java/.../MainActivity.java.

use android_activity::AndroidApp;
use jni::objects::{JObject, JString, JValue};
use std::path::PathBuf;
use std::sync::OnceLock;

static APP: OnceLock<AndroidApp> = OnceLock::new();
static CTX: OnceLock<eframe::egui::Context> = OnceLock::new();

/// Java calls this when something happened that the app should look at
/// (the back button): draw a frame now instead of at the next tick.
#[no_mangle]
pub extern "system" fn Java_com_speak2much_app_MainActivity_wake(
    _env: jni::JNIEnv,
    _this: JObject,
) {
    if let Some(c) = CTX.get() {
        c.request_repaint();
    }
}

pub fn run(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("speak2much"),
    );
    // a crash in Rust goes to Android's log (adb logcat), not into the void
    std::panic::set_hook(Box::new(|info| {
        let bt = std::backtrace::Backtrace::force_capture();
        log::error!("RustPanic: {info}\n{bt}");
    }));
    log::info!("start: android_main");
    let _ = APP.set(app.clone());
    let options = eframe::NativeOptions {
        event_loop_builder: Some(Box::new(move |b| {
            use winit::platform::android::EventLoopBuilderExtAndroid;
            b.with_android_app(app);
        })),
        ..Default::default()
    };
    if let Err(e) = eframe::run_native(
        "SPEAK2MUCH",
        options,
        Box::new(|cc| {
            log::info!("start: creating the app");
            let _ = CTX.set(cc.egui_ctx.clone());
            let a = crate::ui::app::App::new(cc, false);
            log::info!("start: app ready");
            Ok(Box::new(a))
        }),
    ) {
        log::error!("app stopped: {e}");
    }
}

/// Where settings and caches live (private to the app).
pub fn data_dir() -> PathBuf {
    APP.get()
        .and_then(|a| a.internal_data_path())
        .unwrap_or_else(|| PathBuf::from("/data/local/tmp/speak2much"))
}

/// Where downloads go (visible to file managers on most phones).
pub fn files_dir() -> PathBuf {
    APP.get()
        .and_then(|a| a.external_data_path())
        .unwrap_or_else(data_dir)
        .join("Downloads")
}

fn with_activity<T>(
    f: impl FnOnce(&mut jni::JNIEnv, &JObject) -> jni::errors::Result<T>,
) -> Option<T> {
    let app = APP.get()?;
    let vm = unsafe { jni::JavaVM::from_raw(app.vm_as_ptr() as *mut _) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let act = unsafe { JObject::from_raw(app.activity_as_ptr() as jni::sys::jobject) };
    let r = f(&mut env, &act);
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    // the activity reference belongs to Android: don't let JObject free it
    std::mem::forget(act);
    match r {
        Ok(v) => Some(v),
        Err(e) => {
            log::warn!("java call failed: {e}");
            None
        }
    }
}

/// In a server: shows the "in a voice room" notification, which keeps the
/// microphone and the connection alive when the screen is off or another app is open.
pub fn set_in_call(on: bool) {
    with_activity(|env, act| {
        env.call_method(act, "setInCall", "(Z)V", &[JValue::Bool(on as u8)])
            .map(|_| ())
    });
}

pub fn open_url(url: &str) {
    with_activity(|env, act| {
        let s = env.new_string(url)?;
        env.call_method(
            act,
            "openUrl",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&s)],
        )
        .map(|_| ())
    });
}

pub fn has_mic_permission() -> bool {
    with_activity(|env, act| env.call_method(act, "hasMicPermission", "()Z", &[])?.z())
        .unwrap_or(false)
}

pub fn ask_mic_permission() {
    with_activity(|env, act| {
        env.call_method(act, "askMicPermission", "()V", &[])
            .map(|_| ())
    });
}

/// A speak2much:// link the app was opened with (once).
pub fn take_link() -> Option<String> {
    with_activity(|env, act| {
        let o = env
            .call_method(act, "takeLink", "()Ljava/lang/String;", &[])?
            .l()?;
        if o.is_null() {
            return Ok(None);
        }
        let s: String = env.get_string(&JString::from(o))?.into();
        Ok(Some(s))
    })
    .flatten()
}

/// The phone's back button was pressed (since the last call).
pub fn take_back() -> bool {
    with_activity(|env, act| env.call_method(act, "takeBack", "()Z", &[])?.z()).unwrap_or(false)
}

/// Heights of the status bar (top) and navigation bar (bottom), in pixels.
pub fn system_bars() -> (f32, f32) {
    let v =
        with_activity(|env, act| env.call_method(act, "systemBars", "()I", &[])?.i()).unwrap_or(0);
    ((v >> 16) as f32, (v & 0xffff) as f32)
}

/// Height of the on-screen keyboard, in pixels (0 when it's hidden).
pub fn keyboard_height() -> f32 {
    with_activity(|env, act| env.call_method(act, "keyboardHeight", "()I", &[])?.i()).unwrap_or(0)
        as f32
}
