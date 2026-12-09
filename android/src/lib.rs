//! The library inside the APK: Android starts the app here.

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: android_activity::AndroidApp) {
    speak2much::android::run(app);
}
