//! Integrações específicas do Windows.

#[cfg(windows)]
pub fn set_start_with_windows(enable: bool) -> Result<(), String> {
    use winreg::enums::*;
    use winreg::RegKey;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (run, _) = hkcu
        .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")
        .map_err(|e| e.to_string())?;
    if enable {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        run.set_value("Speak2Much", &format!("\"{}\" --minimized", exe.display()))
            .map_err(|e| e.to_string())
    } else {
        let _ = run.delete_value("Speak2Much");
        Ok(())
    }
}

#[cfg(windows)]
pub fn is_session_locked() -> bool {
    use windows_sys::Win32::System::StationsAndDesktops::*;
    unsafe {
        let h = OpenInputDesktop(0, 0, DESKTOP_SWITCHDESKTOP);
        if h.is_null() {
            return true;
        }
        CloseDesktop(h);
        false
    }
}

#[cfg(not(windows))]
pub fn set_start_with_windows(_enable: bool) -> Result<(), String> {
    Err("Só disponível no Windows".into())
}

#[cfg(not(windows))]
pub fn is_session_locked() -> bool {
    false
}
