//! Windows-specific integrations.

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
    Err("Only available on Windows".into())
}

#[cfg(not(windows))]
pub fn is_session_locked() -> bool {
    false
}

/// Short description of this machine for admins ("Player details").
/// Only the OS and app version: no computer name, user name or hardware IDs.
pub fn device_info() -> s2m_proto::DeviceInfo {
    s2m_proto::DeviceInfo {
        os: os_name(),
        client: format!("SPEAK2MUCH {}", env!("CARGO_PKG_VERSION")),
        kind: "desktop".into(),
        arch: std::env::consts::ARCH.into(),
    }
}

#[cfg(windows)]
fn os_name() -> String {
    use winreg::enums::*;
    use winreg::RegKey;
    let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion") else {
        return "Windows".into();
    };
    let product: String = k.get_value("ProductName").unwrap_or_else(|_| "Windows".into());
    let display: String = k.get_value("DisplayVersion").unwrap_or_default();
    let build: String = k.get_value("CurrentBuildNumber").unwrap_or_default();
    // Windows 11 still reports "Windows 10" in ProductName
    let product = if build.parse::<u32>().unwrap_or(0) >= 22000 {
        product.replace("Windows 10", "Windows 11")
    } else {
        product
    };
    let mut s = product;
    if !display.is_empty() {
        s.push(' ');
        s.push_str(&display);
    }
    if !build.is_empty() {
        s.push_str(&format!(" (build {build})"));
    }
    s
}

#[cfg(not(windows))]
fn os_name() -> String {
    std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|t| {
            t.lines()
                .find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_string()))
        })
        .unwrap_or_else(|| std::env::consts::OS.into())
}

/// Firewall state of this program on Windows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)] // only Unknown is built off Windows
pub enum Firewall {
    /// an enabled inbound "allow" rule exists and nothing blocks the program
    Allowed,
    /// no rule: Windows will ask (or silently block on public networks)
    Missing,
    /// an enabled inbound "block" rule exists (e.g. "Cancel" on Windows' prompt)
    Blocked,
    /// could not check (not Windows, or PowerShell unavailable)
    Unknown,
}

#[cfg(windows)]
fn hidden(cmd: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000) // CREATE_NO_WINDOW
}

/// Checks the inbound firewall rules that apply to this exe. Takes ~1 s: call it off the UI thread.
#[cfg(windows)]
pub fn firewall_status() -> Firewall {
    let Ok(exe) = std::env::current_exe() else { return Firewall::Unknown };
    let exe = exe.display().to_string().replace('\'', "''");
    let script = format!(
        "Get-NetFirewallApplicationFilter -Program '{exe}' -ErrorAction SilentlyContinue | \
         Get-NetFirewallRule | Where-Object {{ $_.Direction -eq 'Inbound' -and $_.Enabled -eq 'True' }} | \
         ForEach-Object {{ [string]$_.Action }}"
    );
    let out = hidden(std::process::Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script])).output();
    let Ok(out) = out else { return Firewall::Unknown };
    if !out.status.success() {
        return Firewall::Unknown;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    if text.lines().any(|l| l.trim() == "Block") {
        Firewall::Blocked
    } else if text.lines().any(|l| l.trim() == "Allow") {
        Firewall::Allowed
    } else {
        Firewall::Missing
    }
}

/// Replaces every inbound rule for this exe with one "allow" rule. Shows the Windows
/// admin prompt (UAC); returns once the elevated command has finished.
#[cfg(windows)]
pub fn repair_firewall() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?.display().to_string();
    let netsh = format!(
        "netsh advfirewall firewall delete rule name=all dir=in program=\"{exe}\" & \
         netsh advfirewall firewall add rule name=\"SPEAK2MUCH\" dir=in action=allow program=\"{exe}\" enable=yes profile=any"
    );
    let ps = format!(
        "Start-Process cmd -Verb RunAs -WindowStyle Hidden -Wait -ArgumentList '/c {}'",
        netsh.replace('\'', "''")
    );
    let st = hidden(std::process::Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &ps]))
        .status()
        .map_err(|e| e.to_string())?;
    if st.success() {
        Ok(())
    } else {
        Err("The change was cancelled".into())
    }
}

#[cfg(not(windows))]
pub fn firewall_status() -> Firewall {
    Firewall::Unknown
}

#[cfg(not(windows))]
pub fn repair_firewall() -> Result<(), String> {
    Err("Only available on Windows".into())
}
