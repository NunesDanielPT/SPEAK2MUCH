//! The library inside the APK: Android starts the app here.

// keep the JNI entry point the Java side calls
#[cfg(target_os = "android")]
pub use speak2much::android::Java_com_speak2much_app_MainActivity_wake;

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: android_activity::AndroidApp) {
    speak2much::android::run(app);
}
