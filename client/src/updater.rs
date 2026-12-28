//! Automatic updates from GitHub Releases.
//! On start it checks the latest release. If the app's folder is writable (per-user
//! install, portable, or an install made by a recent installer, which lets users
//! write there) it downloads the new exe and swaps itself — no admin needed.
//! Otherwise it downloads the installer and runs it asking Windows for permission
//! once (UAC); that installer also opens the folder up so later updates are silent.

use crossbeam_channel::Sender;
use std::io::Read;
use std::path::PathBuf;

/// `owner/repo` on GitHub that publishes the releases. Set at build time with the
/// `S2M_UPDATE_REPO` environment variable (CI sets it to the repository being built).
/// When it is not set, update checks are disabled.
pub const REPO: Option<&str> = option_env!("S2M_UPDATE_REPO");

/// Web page of the project, if known.
pub fn project_url() -> Option<String> {
    REPO.map(|r| format!("https://github.com/{r}"))
}

#[derive(Clone, Debug)]
pub struct UpdateInfo {
    pub version: String,
    pub url: String,
    pub notes: String,
    pub size: u64,
    /// the portable exe of the same release, for updating in place
    pub portable_url: String,
    pub portable_size: u64,
}

pub enum UpdateEvent {
    Available(UpdateInfo),
    UpToDate,
    Progress(f32),
    Ready(PathBuf),
    Error(String),
}

fn parse_ver(v: &str) -> (u32, u32, u32) {
    let mut it = v
        .trim_start_matches('v')
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().unwrap_or(0));
    (
        it.next().unwrap_or(0),
        it.next().unwrap_or(0),
        it.next().unwrap_or(0),
    )
}

pub fn is_newer(remote: &str, local: &str) -> bool {
    parse_ver(remote) > parse_ver(local)
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(8))
        .timeout_read(std::time::Duration::from_secs(30))
        .build()
}

pub fn check(tx: Sender<UpdateEvent>, wake: impl Fn() + Send + 'static) {
    std::thread::Builder::new()
        .name("s2m-update-check".into())
        .spawn(move || {
            let ev = match check_now() {
                Ok(Some(u)) => UpdateEvent::Available(u),
                Ok(None) => UpdateEvent::UpToDate,
                Err(e) => UpdateEvent::Error(e),
            };
            let _ = tx.send(ev);
            wake();
        })
        .ok();
}

fn check_now() -> Result<Option<UpdateInfo>, String> {
    let Some(repo) = REPO else { return Ok(None) };
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let resp = agent()
        .get(&url)
        .set("User-Agent", "SPEAK2MUCH-updater")
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("GitHub: {e}"))?;
    let v: serde_json::Value = resp.into_json().map_err(|e| e.to_string())?;
    let tag = v["tag_name"].as_str().unwrap_or_default().to_string();
    if !is_newer(&tag, env!("CARGO_PKG_VERSION")) {
        return Ok(None);
    }
    // phones take the APK, PCs the installer
    let (prefix, ext) = if cfg!(target_os = "android") {
        ("SPEAK2MUCH-", ".apk")
    } else {
        ("SPEAK2MUCH-Setup", ".exe")
    };
    let asset = v["assets"].as_array().and_then(|a| {
        a.iter().find(|x| {
            let n = x["name"].as_str().unwrap_or_default();
            n.starts_with(prefix) && n.ends_with(ext)
        })
    });
    let Some(asset) = asset else { return Ok(None) };
    let portable = v["assets"].as_array().and_then(|a| {
        a.iter().find(|x| {
            let n = x["name"].as_str().unwrap_or_default();
            n.starts_with("SPEAK2MUCH-portable") && n.ends_with(".exe")
        })
    });
    Ok(Some(UpdateInfo {
        version: tag.trim_start_matches('v').to_string(),
        url: asset["browser_download_url"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        notes: v["body"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(600)
            .collect(),
        size: asset["size"].as_u64().unwrap_or(0),
        portable_url: portable
            .and_then(|p| p["browser_download_url"].as_str())
            .unwrap_or_default()
            .to_string(),
        portable_size: portable.and_then(|p| p["size"].as_u64()).unwrap_or(0),
    }))
}

/// Can this app replace its own exe (no admin needed)?
pub fn can_self_update() -> bool {
    let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.to_path_buf()))
    else {
        return false;
    };
    let probe = dir.join(".s2m-write-test");
    let ok = std::fs::write(&probe, b"ok").is_ok();
    let _ = std::fs::remove_file(probe);
    ok
}

/// Leftover from the last in-place update.
pub fn cleanup_old() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(exe.with_extension("old.exe"));
    }
}

/// Put the new exe in place of this one and start it.
fn self_replace(new: &std::path::Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let old = exe.with_extension("old.exe");
    let _ = std::fs::remove_file(&old);
    // a running exe can't be overwritten on Windows, but it can be renamed
    std::fs::rename(&exe, &old).map_err(|e| format!("Could not update: {e}"))?;
    if let Err(e) = std::fs::copy(new, &exe) {
        let _ = std::fs::rename(&old, &exe);
        return Err(format!("Could not update: {e}"));
    }
    let _ = std::fs::remove_file(new);
    std::process::Command::new(&exe)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not restart: {e}"))
}

pub fn download(info: UpdateInfo, tx: Sender<UpdateEvent>, wake: impl Fn() + Send + 'static) {
    std::thread::Builder::new()
        .name("s2m-update-dl".into())
        .spawn(move || {
            // in place when we can write our own folder; otherwise the installer
            let in_place = !info.portable_url.is_empty() && can_self_update();
            let (url, size, name) = if in_place {
                (
                    info.portable_url.clone(),
                    info.portable_size,
                    format!("SPEAK2MUCH-portable-{}.exe", info.version),
                )
            } else {
                (
                    info.url.clone(),
                    info.size,
                    format!("SPEAK2MUCH-Setup-{}.exe", info.version),
                )
            };
            let r = (|| -> Result<PathBuf, String> {
                let resp = agent()
                    .get(&url)
                    .set("User-Agent", "SPEAK2MUCH-updater")
                    .call()
                    .map_err(|e| e.to_string())?;
                let total = resp
                    .header("Content-Length")
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(size)
                    .max(1);
                let path = std::env::temp_dir().join(name);
                let mut out = std::fs::File::create(&path).map_err(|e| e.to_string())?;
                let mut rd = resp.into_reader();
                let mut buf = vec![0u8; 64 * 1024];
                let mut got = 0u64;
                let mut last = 0.0f32;
                loop {
                    let n = rd.read(&mut buf).map_err(|e| e.to_string())?;
                    if n == 0 {
                        break;
                    }
                    std::io::Write::write_all(&mut out, &buf[..n]).map_err(|e| e.to_string())?;
                    got += n as u64;
                    let p = got as f32 / total as f32;
                    if p - last > 0.02 {
                        last = p;
                        let _ = tx.send(UpdateEvent::Progress(p.min(1.0)));
                        wake();
                    }
                }
                if got < 100_000 {
                    return Err("Incomplete download".into());
                }
                Ok(path)
            })();
            let _ = tx.send(match r {
                Ok(p) => UpdateEvent::Ready(p),
                Err(e) => UpdateEvent::Error(format!("Update download: {e}")),
            });
            wake();
        })
        .ok();
}

/// Applies a downloaded update: swaps the exe in place, or runs the installer silently
/// (asking Windows for permission when it needs it). Then this instance should quit.
pub fn run_installer(path: &std::path::Path) -> Result<(), String> {
    let portable = path
        .file_name()
        .map(|n| n.to_string_lossy().contains("portable"))
        .unwrap_or(false);
    if portable {
        return self_replace(path);
    }
    run_elevated(path, "/S")
}

#[cfg(windows)]
pub(crate) fn run_elevated(path: &std::path::Path, args: &str) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let verb = wide(std::ffi::OsStr::new("runas"));
    let file = wide(path.as_os_str());
    let params = wide(std::ffi::OsStr::new(args));
    // "runas" shows the Windows permission prompt instead of failing like a plain start would
    let r = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if r > 32 {
        Ok(())
    } else {
        Err("The update needs your permission: click Yes when Windows asks.".into())
    }
}

#[cfg(not(windows))]
pub(crate) fn run_elevated(path: &std::path::Path, args: &str) -> Result<(), String> {
    std::process::Command::new(path)
        .arg(args)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not open the installer: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        assert!(is_newer("v0.2.0", "0.1.9"));
        assert!(is_newer("1.0.0", "0.9.9"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("v0.0.9", "0.1.0"));
    }
}
