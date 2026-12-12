//! Backup server ("mirror").
//!
//! The backup links to the main server (`S2M_MIRROR_OF`, shared `S2M_MIRROR_KEY`)
//! and keeps a copy of its data folder, kept in step every couple of seconds.
//! While the main server is up the backup answers nobody: people who reach it get
//! `Standby` and their app silently tries the same address again (DNS with both
//! machines, or a virtual IP), so they end up on the main server.
//! When the main server stops answering, the backup loads the copied data and
//! takes over. When the main server comes back, the backup first hands it what
//! changed meanwhile, then steps back; people reconnect without noticing.
//! Clients never learn the backup's address.

use crate::state::{Config, Shared, State};
use s2m_proto::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, SystemTime};
use tokio::net::TcpStream;
use tracing::{info, warn};

pub const PRIMARY: u8 = 0;
pub const STANDBY: u8 = 1;
pub const ACTIVE: u8 = 2;

static ROLE: AtomicU8 = AtomicU8::new(PRIMARY);

pub fn role() -> u8 {
    ROLE.load(Ordering::Relaxed)
}
fn set_role(r: u8) {
    ROLE.store(r, Ordering::Relaxed);
}

/// Mirror settings from the environment.
#[derive(Clone, Debug)]
pub struct MirrorCfg {
    pub key: String,
    /// set on the backup: the main server's address
    pub of: Option<String>,
    /// set on the main server: its backup's address (`S2M_MIRROR_BACKUP`). Only
    /// that machine may link as the backup, and the apps get it to fall back to.
    pub backup: String,
}

impl MirrorCfg {
    pub fn from_env() -> Option<Self> {
        let key = std::env::var("S2M_MIRROR_KEY")
            .unwrap_or_default()
            .trim()
            .to_string();
        if key.trim().is_empty() {
            return None;
        }
        let of = std::env::var("S2M_MIRROR_OF")
            .ok()
            .filter(|s| !s.trim().is_empty());
        if of.is_some() {
            set_role(STANDBY);
        }
        let backup = std::env::var("S2M_MIRROR_BACKUP")
            .unwrap_or_default()
            .trim()
            .to_string();
        Some(Self { key, of, backup })
    }
}

const CHUNK: usize = 1024 * 1024;

/// Every file of the data folder: relative path → (size, modified).
fn scan(dir: &Path) -> HashMap<String, (u64, SystemTime)> {
    let mut out = HashMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(md) = e.metadata() else { continue };
            if md.is_dir() {
                stack.push(p);
            } else if md.is_file() {
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                if name.ends_with(".tmp") || name.ends_with(".mirror-part") {
                    continue;
                }
                if let Ok(rel) = p.strip_prefix(dir) {
                    let rel = rel.to_string_lossy().replace('\\', "/");
                    // each server keeps its own backups, and its own local tools'
                    // password (the web panel's way in), which is made at every start
                    if rel.starts_with("backups/") || is_local(&rel) {
                        continue;
                    }
                    out.insert(
                        rel,
                        (md.len(), md.modified().unwrap_or(SystemTime::UNIX_EPOCH)),
                    );
                }
            }
        }
    }
    out
}

/// A path from the other side, kept inside the data folder.
fn safe_path(dir: &Path, rel: &str) -> Option<PathBuf> {
    if rel.is_empty()
        || rel.starts_with('/')
        || rel.split('/').any(|p| p == ".." || p.is_empty())
        || rel.contains(':')
    {
        return None;
    }
    Some(dir.join(rel))
}

/// Files that belong to one machine and are never copied either way.
fn is_local(rel: &str) -> bool {
    rel == "local-admin-token"
}

/// Writes incoming file pieces (to a side file, renamed when complete).
fn write_piece(dir: &Path, path: &str, offset: u64, total: u64, data: &[u8]) {
    if is_local(path) {
        return;
    }
    let Some(dest) = safe_path(dir, path) else {
        return;
    };
    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let part = PathBuf::from(format!("{}.mirror-part", dest.display()));
    use std::io::Write;
    let f = if offset == 0 {
        std::fs::File::create(&part)
    } else {
        std::fs::OpenOptions::new().append(true).open(&part)
    };
    if let Ok(mut f) = f {
        let _ = f.write_all(data);
    }
    if offset + data.len() as u64 >= total {
        let _ = std::fs::rename(&part, &dest);
        // the backup answers with the main server's key from the moment it has it,
        // even on standby: apps that try it never see "this server's identity changed"
        if path == "server_key" && role() != PRIMARY {
            *crate::SERVER_KEY.write().unwrap() = crate::load_server_key(dir);
            info!("backup: now using the main server's key");
        }
    }
}

fn remove_file(dir: &Path, path: &str) {
    if is_local(path) {
        return;
    }
    if let Some(p) = safe_path(dir, path) {
        let _ = std::fs::remove_file(p);
    }
}

/// Send one file in pieces; `mk` builds the message for a piece.
async fn send_file<F>(wr: &mut crate::SWrite, dir: &Path, rel: &str, mk: F) -> anyhow::Result<()>
where
    F: Fn(String, u64, u64, Vec<u8>) -> Vec<u8>,
{
    let data = match std::fs::read(dir.join(rel)) {
        Ok(d) => d,
        Err(_) => return Ok(()),
    };
    let total = data.len() as u64;
    if data.is_empty() {
        wr.write_frame(&mk(rel.to_string(), 0, 0, vec![])).await?;
        return Ok(());
    }
    for (i, c) in data.chunks(CHUNK).enumerate() {
        wr.write_frame(&mk(rel.to_string(), (i * CHUNK) as u64, total, c.to_vec()))
            .await?;
    }
    Ok(())
}

/// Throw away the live state and load it again from the data folder.
const MAIN_CONFIG: &str = "mirror-config.json";

/// On the main server: the passwords the backup needs (they live in the environment,
/// not in the data folder the backup copies).
pub fn write_main_config(cfg: &Config) {
    let j = serde_json::json!({
        "password": cfg.password,
        "admin_password": cfg.admin_password,
    });
    let _ = std::fs::write(cfg.data_dir.join(MAIN_CONFIG), j.to_string());
}

/// On the backup: its settings, with the main server's passwords when it has its own
/// empty (so one only types the key and the main's address).
pub fn backup_cfg(cfg: &Config) -> Config {
    let mut c = cfg.clone();
    if let Some(j) = std::fs::read_to_string(cfg.data_dir.join(MAIN_CONFIG))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
    {
        let get = |k: &str| j.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        if c.password.is_empty() {
            c.password = get("password");
        }
        if c.admin_password.is_empty() {
            c.admin_password = get("admin_password");
        }
    }
    c
}

pub fn reload(state: &Shared, cfg: &Config, tell: Option<ServerMsg>) {
    let mut st = state.lock().unwrap();
    if let Some(m) = tell {
        st.tell_all(&m);
    }
    *st = State::new(backup_cfg(cfg));
    // the copied data folder holds the main server's key: use it from now on
    *crate::SERVER_KEY.write().unwrap() = crate::load_server_key(&cfg.data_dir);
}

// ------------------------------------------------------------------ main server side

/// The main server talking to its backup (the backup connected to us).
pub async fn serve_backup(
    mut rd: crate::SRead,
    mut wr: crate::SWrite,
    state: Shared,
    cfg: Config,
    active: bool,
) -> anyhow::Result<()> {
    let dir = cfg.data_dir.clone();
    if active {
        // the backup served people while we were down: take its data first
        info!("backup was serving while this server was down: taking its data");
        wr.write_frame(&encode(&ServerMsg::MirrorPull)).await?;
        loop {
            let body = tokio::time::timeout(Duration::from_secs(60), rd.read_frame()).await??;
            match decode::<ClientMsg>(&body) {
                Some(ClientMsg::MirrorFile {
                    path,
                    offset,
                    total,
                    data,
                }) => write_piece(&dir, &path, offset, total, &data),
                Some(ClientMsg::MirrorDone) => break,
                _ => {}
            }
        }
        reload(&state, &cfg, Some(ServerMsg::Standby));
        info!("data from the backup loaded; this server is the main one again");
    }
    // everything once, then what changes
    let mut known: HashMap<String, (u64, SystemTime)> = HashMap::new();
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    let mut ping = tokio::time::interval(Duration::from_secs(5));
    info!("backup server linked");
    loop {
        tokio::select! {
            _ = tick.tick() => {
                let now = scan(&dir);
                for (rel, meta) in &now {
                    if known.get(rel) != Some(meta) {
                        send_file(&mut wr, &dir, rel, |path, offset, total, data| {
                            encode(&ServerMsg::MirrorFile { path, offset, total, data })
                        }).await?;
                    }
                }
                for rel in known.keys() {
                    if !now.contains_key(rel) {
                        wr.write_frame(&encode(&ServerMsg::MirrorRemove { path: rel.clone() })).await?;
                    }
                }
                known = now;
            }
            _ = ping.tick() => {
                wr.write_frame(&encode(&ServerMsg::MirrorPing)).await?;
            }
            r = tokio::time::timeout(Duration::from_secs(20), rd.read_frame()) => {
                // the backup only sends pings; silence or a closed link ends this
                r??;
            }
        }
    }
}

// ------------------------------------------------------------------ backup side

/// The backup's loop: stay linked to the main server, take over when it's gone.
pub async fn run_backup(state: Shared, cfg: Config, m: MirrorCfg) {
    let Some(of) = m.of.clone() else { return };
    let dir = cfg.data_dir.clone();
    let mut fails = 0u32;
    info!("backup server: following {of}");
    loop {
        let link =
            tokio::time::timeout(Duration::from_secs(2), TcpStream::connect(of.as_str())).await;
        let sock = match link {
            Ok(Ok(s)) => s,
            _ => {
                fails += 1;
                // about 3 seconds without the main server: take over
                if role() == STANDBY && fails >= 3 {
                    set_role(ACTIVE);
                    reload(&state, &cfg, None);
                    warn!("main server {of} is unreachable: this backup is now serving");
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
        };
        fails = 0;
        let _ = sock.set_nodelay(true);
        let (rd, wr) = sock.into_split();
        let Ok(Ok((mut rd, mut wr, _))) = tokio::time::timeout(
            Duration::from_secs(6),
            s2m_proto::secure::client_handshake(rd, wr, None),
        )
        .await
        else {
            tokio::time::sleep(Duration::from_secs(2)).await;
            continue;
        };
        let hello = ClientMsg::MirrorHello {
            version: PROTOCOL_VERSION,
            key: m.key.clone(),
            active: role() == ACTIVE,
        };
        if wr.write_frame(&encode(&hello)).await.is_err() {
            continue;
        }
        let r: anyhow::Result<()> = async {
            let mut ping = tokio::time::interval(Duration::from_secs(5));
            loop {
                tokio::select! {
                    _ = ping.tick() => {
                        wr.write_frame(&encode(&ClientMsg::Ping { t: 0 })).await?;
                    }
                    f = tokio::time::timeout(Duration::from_secs(20), rd.read_frame()) => {
                        let body = f??;
                        match decode::<ServerMsg>(&body) {
                            Some(ServerMsg::MirrorPull) => {
                                // hand back what changed while we were serving, then step back
                                for rel in scan(&dir).keys() {
                                    send_file(&mut wr, &dir, rel, |path, offset, total, data| {
                                        encode(&ClientMsg::MirrorFile { path, offset, total, data })
                                    }).await?;
                                }
                                wr.write_frame(&encode(&ClientMsg::MirrorDone)).await?;
                                set_role(STANDBY);
                                reload(&state, &cfg, Some(ServerMsg::Standby));
                                info!("handed the data back to the main server; on standby again");
                            }
                            Some(ServerMsg::MirrorFile { path, offset, total, data }) => {
                                write_piece(&dir, &path, offset, total, &data);
                            }
                            Some(ServerMsg::MirrorRemove { path }) => remove_file(&dir, &path),
                            Some(ServerMsg::Disconnect { reason }) => anyhow::bail!(reason),
                            _ => {}
                        }
                    }
                }
            }
        }
        .await;
        if let Err(e) = r {
            warn!("link to the main server lost: {e}");
            // refused: don't knock again at once (it would retry many times a second);
            // gone: check right away, so a takeover is quick
            if e.to_string().contains("refused") {
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }
    }
}
