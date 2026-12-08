//! Automatic updates from GitHub Releases.
//! On start it checks the latest release; if newer, it downloads the
//! installer and runs it silently (the installer reopens the app).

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
    let asset = v["assets"].as_array().and_then(|a| {
        a.iter().find(|x| {
            let n = x["name"].as_str().unwrap_or_default();
            n.starts_with("SPEAK2MUCH-Setup") && n.ends_with(".exe")
        })
    });
    let Some(asset) = asset else { return Ok(None) };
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
    }))
}

pub fn download(info: UpdateInfo, tx: Sender<UpdateEvent>, wake: impl Fn() + Send + 'static) {
    std::thread::Builder::new()
        .name("s2m-update-dl".into())
        .spawn(move || {
            let r = (|| -> Result<PathBuf, String> {
                let resp = agent()
                    .get(&info.url)
                    .set("User-Agent", "SPEAK2MUCH-updater")
                    .call()
                    .map_err(|e| e.to_string())?;
                let total = resp
                    .header("Content-Length")
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(info.size)
                    .max(1);
                let path =
                    std::env::temp_dir().join(format!("SPEAK2MUCH-Setup-{}.exe", info.version));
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

/// Runs the installer silently; the installer closes this instance and reopens the app.
pub fn run_installer(path: &std::path::Path) -> Result<(), String> {
    std::process::Command::new(path)
        .arg("/S")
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
