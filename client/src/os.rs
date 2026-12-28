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

/// Lets Windows open `speak2much://` invite links with this app (per user, no admin).
#[cfg(windows)]
pub fn register_invite_links() {
    use winreg::enums::*;
    use winreg::RegKey;
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let cmd = format!("\"{}\" \"%1\"", exe.display());
    let set = || -> std::io::Result<()> {
        let (k, _) = hkcu.create_subkey(r"Software\Classes\speak2much")?;
        let cur: String = hkcu
            .open_subkey(r"Software\Classes\speak2much\shell\open\command")
            .and_then(|c| c.get_value(""))
            .unwrap_or_default();
        if cur == cmd {
            return Ok(());
        }
        k.set_value("", &"URL:SPEAK2MUCH invite")?;
        k.set_value("URL Protocol", &"")?;
        let (i, _) = hkcu.create_subkey(r"Software\Classes\speak2much\DefaultIcon")?;
        i.set_value("", &format!("\"{}\",0", exe.display()))?;
        let (c, _) = hkcu.create_subkey(r"Software\Classes\speak2much\shell\open\command")?;
        c.set_value("", &cmd)
    };
    if let Err(e) = set() {
        log::warn!("invite links: {e}");
    }
}

#[cfg(not(windows))]
pub fn register_invite_links() {}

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
        kind: if crate::mobile() { "mobile" } else { "desktop" }.into(),
        arch: std::env::consts::ARCH.into(),
        mac: mac_fingerprint(),
    }
}

/// A fingerprint of this PC's network card (for bans by MAC). Only a hash is sent,
/// never the address itself.
#[cfg(not(target_os = "android"))]
fn mac_fingerprint() -> String {
    match mac_address::get_mac_address() {
        Ok(Some(m)) => s2m_proto::secure::digest_hex(&format!("s2m-mac:{m}"))[..32].to_string(),
        _ => String::new(),
    }
}

/// Phones don't let apps read the network card's address.
#[cfg(target_os = "android")]
fn mac_fingerprint() -> String {
    String::new()
}

#[cfg(windows)]
fn os_name() -> String {
    use winreg::enums::*;
    use winreg::RegKey;
    let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
    else {
        return "Windows".into();
    };
    let product: String = k
        .get_value("ProductName")
        .unwrap_or_else(|_| "Windows".into());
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
            t.lines().find_map(|l| {
                l.strip_prefix("PRETTY_NAME=")
                    .map(|v| v.trim_matches('"').to_string())
            })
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
    let Ok(exe) = std::env::current_exe() else {
        return Firewall::Unknown;
    };
    let exe = exe.display().to_string().replace('\'', "''");
    let script = format!(
        "Get-NetFirewallApplicationFilter -Program '{exe}' -ErrorAction SilentlyContinue | \
         Get-NetFirewallRule | Where-Object {{ $_.Direction -eq 'Inbound' -and $_.Enabled -eq 'True' }} | \
         ForEach-Object {{ [string]$_.Action }}"
    );
    let out = hidden(std::process::Command::new("powershell").args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        &script,
    ]))
    .output();
    let Ok(out) = out else {
        return Firewall::Unknown;
    };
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
    let exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .display()
        .to_string();
    let netsh = format!(
        "netsh advfirewall firewall delete rule name=all dir=in program=\"{exe}\" & \
         netsh advfirewall firewall add rule name=\"SPEAK2MUCH\" dir=in action=allow program=\"{exe}\" enable=yes profile=any"
    );
    let ps = format!(
        "Start-Process cmd -Verb RunAs -WindowStyle Hidden -Wait -ArgumentList '/c {}'",
        netsh.replace('\'', "''")
    );
    let st = hidden(std::process::Command::new("powershell").args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        &ps,
    ]))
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

/// Size of the main (primary) screen in egui points: the overlay goes there,
/// where games usually run, even if SPEAK2MUCH's window is on another screen.
#[cfg(windows)]
pub fn primary_screen_points(ctx: &eframe::egui::Context) -> Option<eframe::egui::Vec2> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    if w <= 0 || h <= 0 {
        return None;
    }
    let ppp = ctx
        .input(|i| i.viewport().native_pixels_per_point)
        .unwrap_or(1.0)
        .max(0.5);
    Some(eframe::egui::vec2(w as f32 / ppp, h as f32 / ppp))
}

/// Keeps an overlay window (found by its title) visible, on top and see-through.
///
/// To let the mouse through, winit makes the window "layered" but never sets how it
/// is drawn; Windows then ignores its transparency and may stop showing it at all.
/// Here: black (the clear colour) is fully see-through, the rest is drawn at
/// `alpha` (the overlay's opacity), and the window goes back on top of the game.
#[cfg(windows)]
pub fn keep_overlay(title: &str, alpha: f32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowLongPtrW, SetLayeredWindowAttributes, SetWindowLongPtrW,
        SetWindowPos, GWL_EXSTYLE, HWND_TOPMOST, LWA_ALPHA, LWA_COLORKEY, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, WS_EX_LAYERED, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };
    let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let h = FindWindowW(std::ptr::null(), wide.as_ptr());
        if h.is_null() {
            return;
        }
        let want =
            (WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) as isize;
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        if ex & want != want {
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex | want);
        }
        let a = (alpha.clamp(0.1, 1.0) * 255.0).round() as u8;
        SetLayeredWindowAttributes(h, 0, a, LWA_ALPHA | LWA_COLORKEY);
        SetWindowPos(
            h,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
}

/// A game in exclusive full screen (Direct3D): it owns the screen and no other
/// window can show over it, the overlays included.
#[cfg(windows)]
pub fn exclusive_fullscreen() -> bool {
    use windows_sys::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    let mut st = 0i32;
    unsafe { SHQueryUserNotificationState(&mut st) == 0 && st == QUNS_RUNNING_D3D_FULL_SCREEN }
}

#[cfg(not(windows))]
pub fn exclusive_fullscreen() -> bool {
    false
}

/// The program in front and its window title, e.g. "cs2.exe — Counter-Strike 2".
#[cfg(windows)]
pub fn front_window_name() -> String {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
    };
    unsafe {
        let w = GetForegroundWindow();
        if w.is_null() {
            return String::new();
        }
        let mut t = [0u16; 128];
        let n = GetWindowTextW(w, t.as_mut_ptr(), t.len() as i32).max(0) as usize;
        let title = String::from_utf16_lossy(&t[..n]);
        let mut pid = 0u32;
        GetWindowThreadProcessId(w, &mut pid);
        let mut exe = String::new();
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if !h.is_null() {
            let mut buf = [0u16; 520];
            let mut len = buf.len() as u32;
            if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0 {
                let p = String::from_utf16_lossy(&buf[..len as usize]);
                exe = p.rsplit(['\\', '/']).next().unwrap_or("").to_string();
            }
            CloseHandle(h);
        }
        match (exe.is_empty(), title.trim().is_empty()) {
            (false, false) => format!("{exe} — {}", title.trim()),
            (false, true) => exe,
            _ => title.trim().to_string(),
        }
    }
}

#[cfg(not(windows))]
pub fn front_window_name() -> String {
    std::env::var("S2M_FAKE_GAME").unwrap_or_default()
}

#[cfg(not(windows))]
pub fn keep_overlay(_title: &str, _alpha: f32) {}

#[cfg(not(windows))]
pub fn primary_screen_points(_ctx: &eframe::egui::Context) -> Option<eframe::egui::Vec2> {
    None
}

/// Ctrl+V is down right now (egui hides the key when the clipboard holds a picture).
#[cfg(windows)]
pub fn paste_keys_down() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL};
    unsafe {
        (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0
            && (GetAsyncKeyState(0x56) as u16 & 0x8000) != 0
    }
}

#[cfg(not(windows))]
pub fn paste_keys_down() -> bool {
    false
}

/// The picture in the clipboard, as PNG bytes.
#[cfg(target_os = "android")]
pub fn clipboard_image_png() -> Option<Vec<u8>> {
    None
}

/// The picture in the clipboard, as PNG bytes.
#[cfg(not(target_os = "android"))]
pub fn clipboard_image_png() -> Option<Vec<u8>> {
    let mut cb = arboard::Clipboard::new().ok()?;
    let img = cb.get_image().ok()?;
    let rgba =
        image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned())?;
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(rgba)
        .write_to(&mut out, image::ImageFormat::Png)
        .ok()?;
    Some(out.into_inner())
}

/// Games we recognise by their program name (lower case).
const GAMES: &[(&str, &str)] = &[
    ("cs2.exe", "Counter-Strike 2"),
    ("valorant-win64-shipping.exe", "VALORANT"),
    ("league of legends.exe", "League of Legends"),
    ("fortniteclient-win64-shipping.exe", "Fortnite"),
    ("r5apex.exe", "Apex Legends"),
    ("r5apex_dx12.exe", "Apex Legends"),
    ("overwatch.exe", "Overwatch 2"),
    ("rocketleague.exe", "Rocket League"),
    ("gta5.exe", "GTA V"),
    ("gta5_enhanced.exe", "GTA V"),
    ("rdr2.exe", "Red Dead Redemption 2"),
    ("minecraft.windows.exe", "Minecraft"),
    ("dota2.exe", "Dota 2"),
    ("eldenring.exe", "Elden Ring"),
    ("cod.exe", "Call of Duty"),
    ("bf2042.exe", "Battlefield 2042"),
    ("bf6.exe", "Battlefield 6"),
    ("rainbowsix.exe", "Rainbow Six Siege"),
    ("rainbowsix_vulkan.exe", "Rainbow Six Siege"),
    ("rustclient.exe", "Rust"),
    ("escapefromtarkov.exe", "Escape from Tarkov"),
    ("tslgame.exe", "PUBG"),
    ("deadbydaylight-win64-shipping.exe", "Dead by Daylight"),
    ("fc25.exe", "EA SPORTS FC 25"),
    ("fc26.exe", "EA SPORTS FC 26"),
    ("helldivers2.exe", "Helldivers 2"),
    ("cyberpunk2077.exe", "Cyberpunk 2077"),
    ("witcher3.exe", "The Witcher 3"),
    ("bg3.exe", "Baldur's Gate 3"),
    ("bg3_dx11.exe", "Baldur's Gate 3"),
    ("palworld-win64-shipping.exe", "Palworld"),
    ("marvel-win64-shipping.exe", "Marvel Rivals"),
    ("discovery.exe", "THE FINALS"),
    ("wow.exe", "World of Warcraft"),
    ("diablo iv.exe", "Diablo IV"),
    ("hearthstone.exe", "Hearthstone"),
    ("starfield.exe", "Starfield"),
    ("forzahorizon5.exe", "Forza Horizon 5"),
    ("eurotrucks2.exe", "Euro Truck Simulator 2"),
    ("amtrucks.exe", "American Truck Simulator"),
    ("arma3_x64.exe", "Arma 3"),
    ("dayz_x64.exe", "DayZ"),
    ("pathofexile_x64.exe", "Path of Exile"),
    ("pathofexile2.exe", "Path of Exile 2"),
    ("destiny2.exe", "Destiny 2"),
    ("warframe.x64.exe", "Warframe"),
    ("seaofthieves.exe", "Sea of Thieves"),
    ("phasmophobia.exe", "Phasmophobia"),
    ("lethal company.exe", "Lethal Company"),
    ("among us.exe", "Among Us"),
    ("terraria.exe", "Terraria"),
    ("stardew valley.exe", "Stardew Valley"),
    ("factorio.exe", "Factorio"),
    ("satisfactory.exe", "Satisfactory"),
    ("valheim.exe", "Valheim"),
    ("sons of the forest.exe", "Sons of the Forest"),
    ("deadlock.exe", "Deadlock"),
    ("project8.exe", "Deadlock"),
    ("brawlhalla.exe", "Brawlhalla"),
    ("smite2.exe", "SMITE 2"),
    ("hunt.exe", "Hunt: Showdown"),
    (
        "insurgencyclient-win64-shipping.exe",
        "Insurgency: Sandstorm",
    ),
    ("squadgame.exe", "Squad"),
    ("hll-win64-shipping.exe", "Hell Let Loose"),
    ("rocketleague-win64-shipping.exe", "Rocket League"),
];

/// Name of a known game from its program name.
pub fn game_name(exe: &str) -> Option<&'static str> {
    let exe = exe.to_lowercase();
    GAMES.iter().find(|(e, _)| *e == exe).map(|(_, n)| *n)
}

/// The program in front (Windows), when it's a game we know.
#[cfg(windows)]
pub fn foreground_game() -> Option<&'static str> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };
    unsafe {
        let w = GetForegroundWindow();
        if w.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(w, &mut pid);
        if pid == 0 {
            return None;
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        if ok == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        let exe = path.rsplit(['\\', '/']).next().unwrap_or("");
        game_name(exe)
    }
}

/// Is a game in front? A game we know, or any window filling its whole screen
/// (borderless/fullscreen) that isn't the desktop, a browser-like shell or us.
#[cfg(windows)]
pub fn game_in_front() -> bool {
    if foreground_game().is_some() {
        return true;
    }
    use windows_sys::Win32::Foundation::{CloseHandle, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsZoomed,
        GWL_STYLE, WS_CAPTION,
    };
    unsafe {
        let w = GetForegroundWindow();
        if w.is_null() {
            return false;
        }
        // a normal window (title bar, or just maximised) is a program, not a game in
        // full screen; games run borderless or exclusive
        let style = GetWindowLongW(w, GWL_STYLE) as u32;
        if style & WS_CAPTION == WS_CAPTION || IsZoomed(w) != 0 {
            return false;
        }
        let mut r: RECT = std::mem::zeroed();
        if GetWindowRect(w, &mut r) == 0 {
            return false;
        }
        let mon = MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(mon, &mut mi) == 0 {
            return false;
        }
        let m = mi.rcMonitor;
        let full = r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom;
        if !full {
            return false;
        }
        // which program is it?
        let mut pid = 0u32;
        GetWindowThreadProcessId(w, &mut pid);
        if pid == std::process::id() {
            return false;
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return true;
        }
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        if ok == 0 {
            return true;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
        let exe = path.rsplit(['\\', '/']).next().unwrap_or("");
        // full-screen things that aren't games
        const NOT_GAMES: [&str; 18] = [
            "discord.exe",
            "steamwebhelper.exe",
            "steam.exe",
            "spotify.exe",
            "code.exe",
            "obs64.exe",
            "explorer.exe",
            "chrome.exe",
            "msedge.exe",
            "firefox.exe",
            "opera.exe",
            "brave.exe",
            "vlc.exe",
            "mpc-hc64.exe",
            "powerpnt.exe",
            "applicationframehost.exe",
            "searchhost.exe",
            "shellexperiencehost.exe",
        ];
        !NOT_GAMES.contains(&exe)
    }
}

#[cfg(not(windows))]
pub fn game_in_front() -> bool {
    foreground_game().is_some()
}

#[cfg(not(windows))]
pub fn foreground_game() -> Option<&'static str> {
    // tests and other systems: S2M_FAKE_GAME="cs2.exe"
    std::env::var("S2M_FAKE_GAME")
        .ok()
        .and_then(|e| game_name(&e))
}

/// NVIDIA drivers show OpenGL windows through a DXGI swapchain by default ("Vulkan/OpenGL
/// present method"), and then the app flickers black while the screen is being captured
/// (going live). The fix is "Prefer native" in the driver profile of speak2much.exe:
/// win_nvprofile.cpp does it, in a child process so a driver problem can't take the app
/// down. Returns the process exit code: 0 no NVIDIA, 1 set, 2 already set, 1000+ an
/// error (1137: needs admin rights). The result is noted for this version.
#[cfg(windows)]
pub fn nvidia_profile_now() -> i32 {
    extern "C" {
        fn s2m_nv_present_native(exe: *const u16, profile: *const u16) -> i32;
    }
    let w = |s: &str| {
        s.encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    };
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .unwrap_or_else(|| "speak2much.exe".into());
    let r = unsafe { s2m_nv_present_native(w(&exe).as_ptr(), w("SPEAK2MUCH").as_ptr()) };
    // exit codes are unsigned on Windows: keep errors recognisable
    let code = if r < 0 { 1000 + (-r) } else { r };
    let _ = std::fs::create_dir_all(crate::config::config_dir());
    let _ = std::fs::write(
        nvidia_mark(),
        format!("{} {code}", env!("CARGO_PKG_VERSION")),
    );
    code
}

#[cfg(not(windows))]
pub fn nvidia_profile_now() -> i32 {
    0
}

fn nvidia_mark() -> std::path::PathBuf {
    crate::config::config_dir().join("nvidia-profile")
}

/// What the NVIDIA profile step gave for this version, if it ran.
fn nvidia_result() -> Option<i32> {
    let s = std::fs::read_to_string(nvidia_mark()).ok()?;
    let (v, c) = s.trim().split_once(' ')?;
    (v == env!("CARGO_PKG_VERSION")).then(|| c.parse().ok())?
}

/// An NVIDIA card whose profile we couldn't set without admin rights: offer to do it.
pub fn nvidia_needs_admin() -> bool {
    nvidia_result() == Some(1137)
}

/// Sets the NVIDIA profile with admin rights (Windows asks once).
pub fn nvidia_profile_elevated() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    crate::updater::run_elevated(&exe, "--nvidia-profile")
}

/// Once per version, in the background: set the NVIDIA profile (see `nvidia_profile_now`).
/// Without admin rights the driver may refuse; the installer (elevated) does it, and
/// the share window offers it.
#[cfg(windows)]
pub fn nvidia_profile_once() {
    if nvidia_result().is_some() {
        return;
    }
    std::thread::spawn(move || {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let code = std::process::Command::new(exe)
            .arg("--nvidia-profile")
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .ok()
            .and_then(|s| s.code());
        log::info!("NVIDIA profile (OpenGL present method: native): {code:?}");
    });
}

#[cfg(not(windows))]
pub fn nvidia_profile_once() {}
