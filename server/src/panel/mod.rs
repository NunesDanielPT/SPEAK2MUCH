//! `speak2much-server panel`: a web page to run several SPEAK2MUCH servers in one
//! container. Each server is this same program started as a child process with its
//! own settings and folder (`/data/servers/<name>`); the page starts and stops them,
//! shows their log, edits every setting, makes privilege keys and backups.
//!
//! The page asks for a password. Without `S2M_PANEL_PASSWORD`, the first visit sets
//! one using a setup code printed in the container's log.

mod bots;
mod code;
mod music;
mod news;

use anyhow::Result;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::extract::{ConnectInfo, Path as AxPath, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::Mutex;
use tracing::{info, warn};

const PAGE: &str = include_str!("page.html");
const ICON: &[u8] = include_bytes!("icon.png");
const LOG_LINES: usize = 3000;
const SESSION_HOURS: u64 = 24 * 14;

/// Settings the page shows as fields (everything else goes in "extra").
const KNOWN: &[&str] = &[
    "S2M_WELCOME",
    "S2M_DESCRIPTION",
    "S2M_TAGS",
    "S2M_PUBLIC_ADDRESS",
    "S2M_PUBLIC_PRESENCE",
    "S2M_RELAY",
    "S2M_RELAY_MAX_KBPS",
    "S2M_LINK_PREVIEWS",
    "S2M_MAX_FILE_MB",
    "S2M_FILES_QUOTA_GB",
    "S2M_MAX_PER_IP",
    "S2M_BACKUP_HOURS",
    "S2M_BACKUP_KEEP",
    "S2M_BACKUP_FILES",
    "S2M_MIRROR_KEY",
    "S2M_MIRROR_OF",
    "S2M_MIRROR_BACKUP",
];
/// Set by the panel itself for every server, never inherited from the container.
const OWN: &[&str] = &[
    "S2M_DATA",
    "S2M_PORT",
    "S2M_BOT_PORT",
    "S2M_BOT_BIND",
    "S2M_NAME",
    "S2M_ADMIN_PASSWORD",
    "S2M_PASSWORD",
    "S2M_MAX_CLIENTS",
    "S2M_BACKUP_DIR",
    "S2M_LOGO",
    "S2M_BANNER",
    "S2M_BIND",
];

// ------------------------------------------------------------------ saved state

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct ServerCfg {
    id: u64,
    name: String,
    port: u16,
    bot_port: u16,
    admin_password: String,
    server_password: String,
    max_clients: u32,
    auto_start: bool,
    /// folder name under /data/servers
    folder: String,
    /// S2M_* settings (KNOWN ones and any other)
    settings: BTreeMap<String, String>,
}

/// Someone who may open the panel.
#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct User {
    name: String,
    hash: String,
    /// the owner may do everything; an admin only runs the servers in `servers`
    owner: bool,
    servers: Vec<u64>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Saved {
    /// before there were users: the one password (becomes user "admin")
    password_hash: String,
    users: Vec<User>,
    servers: Vec<ServerCfg>,
    lang: String,
}

struct Proc {
    child: Child,
    stdin: Option<ChildStdin>,
    since: Instant,
    stopping: Option<Instant>,
    cfg_at_start: String,
}

#[derive(Default)]
struct Logs {
    next: u64,
    lines: VecDeque<(u64, String)>,
}

impl Logs {
    fn push(&mut self, l: String) {
        if self.lines.len() >= LOG_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back((self.next, l));
        self.next += 1;
    }
}

struct Panel {
    data: PathBuf,
    saved: Saved,
    procs: HashMap<u64, Proc>,
    logs: HashMap<u64, Arc<std::sync::Mutex<Logs>>>,
    restart_after: Vec<u64>,
    /// token -> (user name, last use)
    sessions: HashMap<String, (String, Instant)>,
    fails: HashMap<std::net::IpAddr, (u32, Instant)>,
    setup_code: Option<String>,
    ports: (u16, u16),
    bots: bots::SharedBots,
}

type Shared = Arc<Mutex<Panel>>;

impl Panel {
    fn file(&self) -> PathBuf {
        self.data.join("panel.json")
    }
    fn save(&self) {
        if let Ok(j) = serde_json::to_string_pretty(&self.saved) {
            let tmp = self.data.join("panel.json.tmp");
            if std::fs::write(&tmp, j).is_ok() {
                let _ = std::fs::rename(tmp, self.file());
            }
        }
    }
    fn dir_of(&self, c: &ServerCfg) -> PathBuf {
        self.data.join("servers").join(&c.folder)
    }
    fn cfg(&self, id: u64) -> Option<&ServerCfg> {
        self.saved.servers.iter().find(|s| s.id == id)
    }
    fn logs(&mut self, id: u64) -> Arc<std::sync::Mutex<Logs>> {
        self.logs.entry(id).or_default().clone()
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn random_token(n: usize) -> String {
    use rand::Rng;
    const A: &[u8] = b"abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut r = rand::thread_rng();
    (0..n).map(|_| A[r.gen_range(0..A.len())] as char).collect()
}

fn hash_password(p: &str) -> String {
    let salt = SaltString::generate(&mut argon2::password_hash::rand_core::OsRng);
    Argon2::default()
        .hash_password(p.as_bytes(), &salt)
        .map(|h| h.to_string())
        .unwrap_or_default()
}

fn check_password(p: &str, hash: &str) -> bool {
    PasswordHash::new(hash)
        .map(|h| Argon2::default().verify_password(p.as_bytes(), &h).is_ok())
        .unwrap_or(false)
}

fn slug(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let s = s
        .split('-')
        .filter(|x| !x.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if s.is_empty() {
        "server".into()
    } else {
        s.chars().take(40).collect()
    }
}

// ------------------------------------------------------------------ start

pub async fn run(data: PathBuf) -> Result<()> {
    std::fs::create_dir_all(data.join("servers"))?;
    let port: u16 = std::env::var("S2M_PANEL_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8080);
    let ports = std::env::var("S2M_PANEL_PORTS")
        .ok()
        .and_then(|v| {
            let (a, b) = v.split_once('-')?;
            Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
        })
        .unwrap_or((9987u16, 9996u16));
    let mut saved: Saved = std::fs::read_to_string(data.join("panel.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let first_time = !data.join("panel.json").exists();
    if first_time {
        adopt_existing(&data, &mut saved, ports);
    }
    // the single password of earlier versions becomes the owner "admin"
    if saved.users.is_empty() && !saved.password_hash.is_empty() {
        saved.users.push(User {
            name: "admin".into(),
            hash: std::mem::take(&mut saved.password_hash),
            owner: true,
            servers: vec![],
        });
    }
    // S2M_PANEL_PASSWORD: the owner "admin" with that password (made or updated)
    if let Ok(pw) = std::env::var("S2M_PANEL_PASSWORD") {
        if !pw.is_empty() {
            let user = std::env::var("S2M_PANEL_USER").unwrap_or_else(|_| "admin".into());
            match saved.users.iter_mut().find(|u| u.name == user) {
                Some(u) => {
                    if !check_password(&pw, &u.hash) {
                        u.hash = hash_password(&pw);
                    }
                    u.owner = true;
                }
                None => saved.users.push(User {
                    name: user,
                    hash: hash_password(&pw),
                    owner: true,
                    servers: vec![],
                }),
            }
        }
    }
    let setup_code = if saved.users.is_empty() {
        let code = random_token(8).to_uppercase();
        warn!("==============================================================");
        warn!("  Web panel: open it and choose a password with this code:");
        warn!("      {code}");
        warn!("==============================================================");
        Some(code)
    } else {
        None
    };
    let panel = Panel {
        data: data.clone(),
        saved,
        procs: HashMap::new(),
        logs: HashMap::new(),
        restart_after: Vec::new(),
        sessions: HashMap::new(),
        fails: HashMap::new(),
        setup_code,
        ports,
        bots: Arc::new(Mutex::new(bots::Bots::load(data.join("bots.json")))),
    };
    panel.save();
    let shared: Shared = Arc::new(Mutex::new(panel));
    // servers set to start with the panel
    {
        let mut p = shared.lock().await;
        let autos: Vec<u64> = p
            .saved
            .servers
            .iter()
            .filter(|s| s.auto_start)
            .map(|s| s.id)
            .collect();
        for id in autos {
            if let Err(e) = start(&mut p, id).await {
                warn!("panel: start {id}: {e}");
            }
        }
    }
    tokio::spawn(watch(shared.clone()));
    tokio::spawn(music::keep_updated());
    // bots start a little after their servers
    {
        let s = shared.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(3)).await;
            let ids: Vec<u64> = {
                let p = s.lock().await;
                let b = p.bots.lock().await;
                b.list.iter().filter(|x| x.enabled).map(|x| x.id).collect()
            };
            for id in ids {
                start_bot(&s, id).await;
            }
        });
    }

    let app = Router::new()
        .route("/", get(page))
        .route("/icon.png", get(icon))
        .route("/api/state", get(api_state))
        .route("/api/setup", post(api_setup))
        .route("/api/login", post(api_login))
        .route("/api/logout", post(api_logout))
        .route("/api/password", post(api_password))
        .route("/api/lang", post(api_lang))
        .route("/api/servers", get(api_servers).post(api_create))
        .route("/api/servers/:id", post(api_update).delete(api_delete))
        .route("/api/servers/:id/:action", post(api_action))
        .route("/api/servers/:id/log", get(api_log))
        .route("/api/servers/:id/backups", get(api_backups))
        .route("/api/servers/:id/backups/:file", get(api_backup_file))
        .route("/api/servers/:id/info", get(api_server_info))
        .route("/api/users", get(api_users).post(api_user_create))
        .route("/api/users/:name", post(api_user_update).delete(api_user_delete))
        .route("/api/bots", get(api_bots).post(api_bot_create))
        .route("/api/bots/:id", post(api_bot_update).delete(api_bot_delete))
        .route("/api/bots/:id/log", get(api_bot_log))
        .with_state(shared.clone());
    let addr: SocketAddr = ([0, 0, 0, 0], port).into();
    info!(
        "web panel on http://{addr} (servers' ports {}-{})",
        ports.0, ports.1
    );
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tokio::select! {
        r = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()) => { r?; }
        _ = tokio::signal::ctrl_c() => {}
        _ = term() => {}
    }
    info!("panel stopping its servers");
    let mut p = shared.lock().await;
    let ids: Vec<u64> = p.procs.keys().copied().collect();
    for id in &ids {
        ask_stop(&mut p, *id).await;
    }
    let until = Instant::now() + Duration::from_secs(8);
    for id in ids {
        if let Some(pr) = p.procs.get_mut(&id) {
            while Instant::now() < until {
                if let Ok(Some(_)) = pr.child.try_wait() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            let _ = pr.child.kill().await;
        }
    }
    Ok(())
}

async fn term() {
    #[cfg(unix)]
    {
        if let Ok(mut t) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            t.recv().await;
            return;
        }
    }
    std::future::pending::<()>().await
}

/// The first time: a server that was already running in this volume (the usual
/// one-server setup) becomes "Main", with the container's settings, and its files
/// move to /data/servers/main.
fn adopt_existing(data: &Path, saved: &mut Saved, ports: (u16, u16)) {
    let has_server = ["perms.json", "channels.json", "server.key"]
        .iter()
        .any(|f| data.join(f).exists());
    if !has_server || !saved.servers.is_empty() {
        return;
    }
    let target = data.join("servers").join("main");
    let _ = std::fs::create_dir_all(&target);
    let mut moved = true;
    if let Ok(rd) = std::fs::read_dir(data) {
        for e in rd.flatten() {
            let n = e.file_name();
            let n = n.to_string_lossy();
            if n == "servers" || n.starts_with("panel.json") {
                continue;
            }
            if std::fs::rename(e.path(), target.join(&*n)).is_err() {
                moved = false;
            }
        }
    }
    if !moved {
        warn!("panel: could not move every file of the existing server into servers/main");
    }
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    let mut settings = BTreeMap::new();
    for k in KNOWN {
        let v = env(k);
        if !v.is_empty() {
            settings.insert(k.to_string(), v);
        }
    }
    saved.servers.push(ServerCfg {
        id: 1,
        name: Some(env("S2M_NAME"))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "SPEAK2MUCH Server".into()),
        port: env("S2M_PORT").parse().unwrap_or(ports.0),
        bot_port: env("S2M_BOT_PORT").parse().unwrap_or(0),
        admin_password: env("S2M_ADMIN_PASSWORD"),
        server_password: env("S2M_PASSWORD"),
        max_clients: env("S2M_MAX_CLIENTS").parse().unwrap_or(64),
        auto_start: true,
        folder: "main".into(),
        settings,
    });
    info!("panel: the server already in this volume is now \"Main\" (servers/main)");
}

// ------------------------------------------------------------------ processes

async fn start(p: &mut Panel, id: u64) -> Result<(), String> {
    if p.procs.contains_key(&id) {
        return Ok(());
    }
    let c = p.cfg(id).cloned().ok_or("no such server")?;
    let dir = p.dir_of(&c);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(exe);
    for (k, _) in std::env::vars() {
        if k.starts_with("S2M_") {
            cmd.env_remove(k);
        }
    }
    cmd.env("S2M_DATA", &dir)
        .env("S2M_PORT", c.port.to_string())
        .env("S2M_BOT_PORT", c.bot_port.to_string())
        .env("S2M_NAME", &c.name)
        .env("S2M_ADMIN_PASSWORD", &c.admin_password)
        .env("S2M_PASSWORD", &c.server_password)
        .env("S2M_MAX_CLIENTS", c.max_clients.to_string())
        .env("S2M_STOP_ON_STDIN", "1")
        .env("NO_COLOR", "1");
    for (k, v) in &c.settings {
        if k.starts_with("S2M_") && !OWN.contains(&k.as_str()) && !v.is_empty() {
            cmd.env(k, v);
        }
    }
    cmd.current_dir(&dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let logs = p.logs(id);
    logs.lock().unwrap().push("── starting ──".into());
    if let Some(out) = child.stdout.take() {
        let l = logs.clone();
        tokio::spawn(async move {
            let mut r = BufReader::new(out).lines();
            while let Ok(Some(line)) = r.next_line().await {
                l.lock().unwrap().push(line);
            }
        });
    }
    if let Some(err) = child.stderr.take() {
        let l = logs.clone();
        tokio::spawn(async move {
            let mut r = BufReader::new(err).lines();
            while let Ok(Some(line)) = r.next_line().await {
                l.lock().unwrap().push(line);
            }
        });
    }
    p.procs.insert(
        id,
        Proc {
            stdin: child.stdin.take(),
            child,
            since: Instant::now(),
            stopping: None,
            cfg_at_start: serde_json::to_string(&c).unwrap_or_default(),
        },
    );
    Ok(())
}

async fn ask_stop(p: &mut Panel, id: u64) {
    if let Some(pr) = p.procs.get_mut(&id) {
        if pr.stopping.is_none() {
            if let Some(mut i) = pr.stdin.take() {
                let _ = i.write_all(b"stop\n").await;
                let _ = i.flush().await;
            }
            pr.stopping = Some(Instant::now());
        }
    }
}

/// Every second: notice servers that ended, kill slow stops, do pending restarts.
async fn watch(shared: Shared) {
    loop {
        tokio::time::sleep(Duration::from_millis(700)).await;
        let mut p = shared.lock().await;
        let mut ended = Vec::new();
        for (id, pr) in p.procs.iter_mut() {
            match pr.child.try_wait() {
                Ok(Some(st)) => ended.push((*id, st.code(), pr.stopping.is_some())),
                Ok(None) => {
                    if pr.stopping.map(|t| t.elapsed() > Duration::from_secs(8)) == Some(true) {
                        let _ = pr.child.start_kill();
                    }
                }
                Err(_) => ended.push((*id, None, pr.stopping.is_some())),
            }
        }
        for (id, code, asked) in ended {
            p.procs.remove(&id);
            let l = p.logs(id);
            l.lock().unwrap().push(if asked {
                "── stopped ──".into()
            } else {
                format!(
                    "── the server ended by itself (code {}) ──",
                    code.map(|c| c.to_string()).unwrap_or_else(|| "?".into())
                )
            });
            if let Some(i) = p.restart_after.iter().position(|x| *x == id) {
                p.restart_after.remove(i);
                if let Err(e) = start(&mut p, id).await {
                    l.lock().unwrap().push(format!("✖ {e}"));
                }
            }
        }
        let cutoff = Duration::from_secs(SESSION_HOURS * 3600);
        p.sessions.retain(|_, (_, t)| t.elapsed() < cutoff);
    }
}

// ------------------------------------------------------------------ auth

fn cookie(h: &HeaderMap) -> Option<String> {
    let c = h.get(header::COOKIE)?.to_str().ok()?;
    c.split(';')
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == "s2m_panel")
        .map(|(_, v)| v.to_string())
}

/// Who is asking, and what they may touch.
#[derive(Clone)]
struct Who {
    name: String,
    owner: bool,
    servers: Vec<u64>,
}

impl Who {
    fn can(&self, server: u64) -> bool {
        self.owner || self.servers.contains(&server)
    }
}

/// A logged-in request (cookie) that also came from the page (header).
async fn authed(s: &Shared, h: &HeaderMap) -> Option<Who> {
    if h.get("x-s2m").is_none() {
        return None;
    }
    who_by_cookie(s, h).await
}

async fn who_by_cookie(s: &Shared, h: &HeaderMap) -> Option<Who> {
    let tok = cookie(h)?;
    let mut p = s.lock().await;
    let name = {
        let (n, t) = p.sessions.get_mut(&tok)?;
        *t = Instant::now();
        n.clone()
    };
    let u = p.saved.users.iter().find(|u| u.name == name)?;
    Some(Who {
        name: u.name.clone(),
        owner: u.owner,
        servers: u.servers.clone(),
    })
}

fn forbid() -> Response {
    err(StatusCode::FORBIDDEN, "not-allowed")
}

fn err(code: StatusCode, msg: &str) -> Response {
    (code, Json(json!({ "error": msg }))).into_response()
}

fn deny() -> Response {
    err(StatusCode::UNAUTHORIZED, "login")
}

fn login_cookie(tok: &str) -> String {
    format!(
        "s2m_panel={tok}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}",
        SESSION_HOURS * 3600
    )
}

async fn page() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        PAGE,
    )
}

async fn icon() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "image/png")], ICON)
}

async fn api_state(State(s): State<Shared>, h: HeaderMap) -> Response {
    let who = authed(&s, &h).await;
    let p = s.lock().await;
    Json(json!({
        "setup": p.saved.users.is_empty(),
        "logged_in": who.is_some(),
        "me": who.map(|w| json!({"name": w.name, "owner": w.owner})),
        "lang": p.saved.lang,
        "version": env!("CARGO_PKG_VERSION"),
    }))
    .into_response()
}

#[derive(Deserialize)]
struct SetupReq {
    code: String,
    #[serde(default)]
    user: String,
    password: String,
}

async fn api_setup(State(s): State<Shared>, Json(r): Json<SetupReq>) -> Response {
    let mut p = s.lock().await;
    let Some(code) = p.setup_code.clone() else {
        return err(StatusCode::BAD_REQUEST, "already set up");
    };
    if !r.code.trim().eq_ignore_ascii_case(&code) {
        return err(StatusCode::FORBIDDEN, "wrong code");
    }
    if r.password.chars().count() < 8 {
        return err(StatusCode::BAD_REQUEST, "short");
    }
    let name = clean_name(&r.user).unwrap_or_else(|| "admin".into());
    p.saved.users.push(User {
        name: name.clone(),
        hash: hash_password(&r.password),
        owner: true,
        servers: vec![],
    });
    p.setup_code = None;
    p.save();
    let tok = random_token(40);
    p.sessions.insert(tok.clone(), (name, Instant::now()));
    (
        [(header::SET_COOKIE, login_cookie(&tok))],
        Json(json!({"ok": true})),
    )
        .into_response()
}

#[derive(Deserialize)]
struct LoginReq {
    #[serde(default)]
    user: String,
    password: String,
}

/// A user name: letters, digits, . _ - (2 to 32).
fn clean_name(n: &str) -> Option<String> {
    let n = n.trim();
    (n.chars().count() >= 2
        && n.chars().count() <= 32
        && n.chars().all(|c| c.is_alphanumeric() || "._-".contains(c)))
    .then(|| n.to_string())
}

async fn api_login(
    State(s): State<Shared>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(r): Json<LoginReq>,
) -> Response {
    let ip = addr.ip();
    {
        let p = s.lock().await;
        if let Some((n, t)) = p.fails.get(&ip) {
            if *n >= 5 && t.elapsed() < Duration::from_secs(60) {
                return err(StatusCode::TOO_MANY_REQUESTS, "wait");
            }
        }
    }
    // no name typed: the only user (older pages, single-user panels)
    let (name, hash) = {
        let p = s.lock().await;
        let u = if r.user.trim().is_empty() && p.saved.users.len() == 1 {
            p.saved.users.first()
        } else {
            p.saved
                .users
                .iter()
                .find(|u| u.name.eq_ignore_ascii_case(r.user.trim()))
        };
        u.map(|u| (u.name.clone(), u.hash.clone()))
            .unwrap_or_else(|| (String::new(), String::new()))
    };
    let ok = !hash.is_empty()
        && tokio::task::spawn_blocking(move || check_password(&r.password, &hash))
            .await
            .unwrap_or(false);
    let mut p = s.lock().await;
    if !ok {
        let e = p.fails.entry(ip).or_insert((0, Instant::now()));
        if e.1.elapsed() > Duration::from_secs(60) {
            *e = (0, Instant::now());
        }
        e.0 += 1;
        e.1 = Instant::now();
        tokio::time::sleep(Duration::from_millis(600)).await;
        return err(StatusCode::FORBIDDEN, "wrong");
    }
    p.fails.remove(&ip);
    let tok = random_token(40);
    p.sessions.insert(tok.clone(), (name, Instant::now()));
    (
        [(header::SET_COOKIE, login_cookie(&tok))],
        Json(json!({"ok": true})),
    )
        .into_response()
}

async fn api_logout(State(s): State<Shared>, h: HeaderMap) -> Response {
    if let Some(t) = cookie(&h) {
        s.lock().await.sessions.remove(&t);
    }
    (
        [(
            header::SET_COOKIE,
            "s2m_panel=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0".to_string(),
        )],
        Json(json!({"ok": true})),
    )
        .into_response()
}

#[derive(Deserialize)]
struct PassReq {
    old: String,
    new: String,
}

async fn api_password(State(s): State<Shared>, h: HeaderMap, Json(r): Json<PassReq>) -> Response {
    let Some(who) = authed(&s, &h).await else {
        return deny();
    };
    let hash = {
        let p = s.lock().await;
        p.saved
            .users
            .iter()
            .find(|u| u.name == who.name)
            .map(|u| u.hash.clone())
            .unwrap_or_default()
    };
    let old = r.old.clone();
    if !tokio::task::spawn_blocking(move || check_password(&old, &hash))
        .await
        .unwrap_or(false)
    {
        return err(StatusCode::FORBIDDEN, "wrong");
    }
    if r.new.chars().count() < 8 {
        return err(StatusCode::BAD_REQUEST, "short");
    }
    let mut p = s.lock().await;
    if let Some(u) = p.saved.users.iter_mut().find(|u| u.name == who.name) {
        u.hash = hash_password(&r.new);
    }
    // this user's other sessions log in again
    let keep = cookie(&h);
    p.sessions
        .retain(|k, (n, _)| *n != who.name || Some(k) == keep.as_ref());
    p.save();
    Json(json!({"ok": true})).into_response()
}

#[derive(Deserialize)]
struct LangReq {
    lang: String,
}

async fn api_lang(State(s): State<Shared>, h: HeaderMap, Json(r): Json<LangReq>) -> Response {
    let Some(who) = authed(&s, &h).await else {
        return deny();
    };
    let _ = &who;
    let mut p = s.lock().await;
    p.saved.lang = r.lang.chars().take(5).collect();
    p.save();
    Json(json!({"ok": true})).into_response()
}

// ------------------------------------------------------------------ servers

fn server_json(p: &Panel, c: &ServerCfg) -> Value {
    let pr = p.procs.get(&c.id);
    let dir = p.dir_of(c);
    let changed = pr
        .map(|r| r.cfg_at_start != serde_json::to_string(c).unwrap_or_default())
        .unwrap_or(false);
    json!({
        "id": c.id,
        "name": c.name,
        "port": c.port,
        "bot_port": c.bot_port,
        "admin_password": c.admin_password,
        "server_password": c.server_password,
        "max_clients": c.max_clients,
        "auto_start": c.auto_start,
        "folder": c.folder,
        "path": dir.display().to_string(),
        "settings": c.settings,
        "running": pr.is_some(),
        "stopping": pr.map(|r| r.stopping.is_some()).unwrap_or(false),
        "uptime": pr.map(|r| r.since.elapsed().as_secs()).unwrap_or(0),
        "needs_restart": changed,
        "has_key_file": dir.join("server.key").exists(),
    })
}

async fn api_servers(State(s): State<Shared>, h: HeaderMap) -> Response {
    let Some(who) = authed(&s, &h).await else {
        return deny();
    };
    let p = s.lock().await;
    let list: Vec<Value> = p
        .saved
        .servers
        .iter()
        .filter(|c| who.can(c.id))
        .map(|c| server_json(&p, c))
        .collect();
    Json(json!({
        "servers": list,
        "ports": [p.ports.0, p.ports.1],
        "known": KNOWN,
        "version": env!("CARGO_PKG_VERSION"),
        "me": {"name": who.name, "owner": who.owner},
    }))
    .into_response()
}

#[derive(Deserialize)]
struct Edit {
    name: String,
    port: u16,
    bot_port: u16,
    admin_password: String,
    server_password: String,
    max_clients: u32,
    auto_start: bool,
    #[serde(default)]
    settings: BTreeMap<String, String>,
}

fn validate(p: &Panel, id: u64, e: &Edit) -> Result<(), String> {
    if e.name.trim().is_empty() {
        return Err("name".into());
    }
    if e.port == 0 || e.port == e.bot_port {
        return Err("port".into());
    }
    for o in p.saved.servers.iter().filter(|s| s.id != id) {
        let theirs = [o.port, o.bot_port];
        if theirs.contains(&e.port) || (e.bot_port != 0 && theirs.contains(&e.bot_port)) {
            return Err(format!("taken:{}", o.name));
        }
    }
    for k in e.settings.keys() {
        if !k.starts_with("S2M_") || OWN.contains(&k.as_str()) {
            return Err(format!("setting:{k}"));
        }
    }
    Ok(())
}

async fn api_create(State(s): State<Shared>, h: HeaderMap, Json(e): Json<Edit>) -> Response {
    let Some(who) = authed(&s, &h).await else {
        return deny();
    };
    if !who.owner {
        return forbid();
    }
    let mut p = s.lock().await;
    if let Err(m) = validate(&p, 0, &e) {
        return err(StatusCode::BAD_REQUEST, &m);
    }
    let id = p.saved.servers.iter().map(|s| s.id).max().unwrap_or(0) + 1;
    let base = slug(&e.name);
    let mut folder = base.clone();
    let mut n = 2;
    while p.saved.servers.iter().any(|s| s.folder == folder)
        || p.data.join("servers").join(&folder).exists()
    {
        folder = format!("{base}-{n}");
        n += 1;
    }
    let c = ServerCfg {
        id,
        name: e.name.trim().to_string(),
        port: e.port,
        bot_port: e.bot_port,
        admin_password: e.admin_password,
        server_password: e.server_password,
        max_clients: e.max_clients.clamp(1, 4096),
        auto_start: e.auto_start,
        folder,
        settings: e
            .settings
            .into_iter()
            .filter(|(_, v)| !v.is_empty())
            .collect(),
    };
    p.saved.servers.push(c);
    p.save();
    let _ = start(&mut p, id).await;
    Json(json!({"id": id})).into_response()
}

async fn api_update(
    State(s): State<Shared>,
    h: HeaderMap,
    AxPath(id): AxPath<u64>,
    Json(e): Json<Edit>,
) -> Response {
    let Some(who) = authed(&s, &h).await else {
        return deny();
    };
    if !who.can(id) {
        return forbid();
    }
    let mut p = s.lock().await;
    if let Err(m) = validate(&p, id, &e) {
        return err(StatusCode::BAD_REQUEST, &m);
    }
    let Some(c) = p.saved.servers.iter_mut().find(|s| s.id == id) else {
        return err(StatusCode::NOT_FOUND, "none");
    };
    c.name = e.name.trim().to_string();
    c.port = e.port;
    c.bot_port = e.bot_port;
    c.admin_password = e.admin_password;
    c.server_password = e.server_password;
    c.max_clients = e.max_clients.clamp(1, 4096);
    c.auto_start = e.auto_start;
    c.settings = e
        .settings
        .into_iter()
        .filter(|(_, v)| !v.is_empty())
        .collect();
    p.save();
    Json(json!({"ok": true})).into_response()
}

#[derive(Deserialize)]
struct DelQ {
    #[serde(default)]
    files: bool,
}

async fn api_delete(
    State(s): State<Shared>,
    h: HeaderMap,
    AxPath(id): AxPath<u64>,
    Query(q): Query<DelQ>,
) -> Response {
    let Some(who) = authed(&s, &h).await else {
        return deny();
    };
    if !who.owner {
        return forbid();
    }
    let mut p = s.lock().await;
    let Some(c) = p.cfg(id).cloned() else {
        return err(StatusCode::NOT_FOUND, "none");
    };
    ask_stop(&mut p, id).await;
    if let Some(mut pr) = p.procs.remove(&id) {
        let until = Instant::now() + Duration::from_secs(6);
        while Instant::now() < until {
            if let Ok(Some(_)) = pr.child.try_wait() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let _ = pr.child.kill().await;
    }
    p.saved.servers.retain(|s| s.id != id);
    p.logs.remove(&id);
    p.save();
    if q.files {
        let dir = p.dir_of(&c);
        if dir.starts_with(p.data.join("servers")) && !c.folder.is_empty() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
    Json(json!({"ok": true})).into_response()
}

async fn api_action(
    State(s): State<Shared>,
    h: HeaderMap,
    AxPath((id, action)): AxPath<(u64, String)>,
) -> Response {
    let Some(who) = authed(&s, &h).await else {
        return deny();
    };
    if !who.can(id) {
        return forbid();
    }
    let mut p = s.lock().await;
    let Some(c) = p.cfg(id).cloned() else {
        return err(StatusCode::NOT_FOUND, "none");
    };
    match action.as_str() {
        "start" => {
            if !port_free(c.port).await {
                return err(StatusCode::CONFLICT, &format!("busy:{}", c.port));
            }
            match start(&mut p, id).await {
                Ok(()) => Json(json!({"ok": true})).into_response(),
                Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e),
            }
        }
        "stop" => {
            ask_stop(&mut p, id).await;
            Json(json!({"ok": true})).into_response()
        }
        "restart" => {
            if p.procs.contains_key(&id) {
                if !p.restart_after.contains(&id) {
                    p.restart_after.push(id);
                }
                ask_stop(&mut p, id).await;
            } else if let Err(e) = start(&mut p, id).await {
                return err(StatusCode::INTERNAL_SERVER_ERROR, &e);
            }
            Json(json!({"ok": true})).into_response()
        }
        "privilege-key" => {
            let key = crate::store::new_privilege_key();
            let dir = p.dir_of(&c);
            let _ = std::fs::create_dir_all(&dir);
            match std::fs::write(dir.join(crate::store::NEW_KEY_FILE), &key) {
                Ok(()) => Json(json!({"key": key})).into_response(),
                Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
            }
        }
        "backup" => {
            let dir = p.dir_of(&c);
            drop(p);
            let r = tokio::task::spawn_blocking(move || {
                let cfg = crate::backup::BackupCfg {
                    every_hours: 0,
                    keep: 1000,
                    dir: dir.join("backups"),
                    files: true,
                };
                crate::backup::make(&dir, &cfg)
            })
            .await;
            match r {
                Ok(Ok((name, size))) => Json(json!({"name": name, "size": size})).into_response(),
                Ok(Err(e)) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
                Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
            }
        }
        _ => err(StatusCode::NOT_FOUND, "action"),
    }
}

async fn port_free(port: u16) -> bool {
    tokio::net::TcpListener::bind(("0.0.0.0", port))
        .await
        .is_ok()
        && tokio::net::UdpSocket::bind(("0.0.0.0", port)).await.is_ok()
}

#[derive(Deserialize)]
struct LogQ {
    #[serde(default)]
    after: Option<u64>,
}

async fn api_log(
    State(s): State<Shared>,
    h: HeaderMap,
    AxPath(id): AxPath<u64>,
    Query(q): Query<LogQ>,
) -> Response {
    let Some(who) = authed(&s, &h).await else {
        return deny();
    };
    if !who.can(id) {
        return forbid();
    }
    let logs = s.lock().await.logs(id);
    let l = logs.lock().unwrap();
    let lines: Vec<Value> = l
        .lines
        .iter()
        .filter(|(n, _)| q.after.map(|a| *n > a).unwrap_or(true))
        .map(|(n, t)| json!([n, t]))
        .collect();
    Json(json!({ "lines": lines })).into_response()
}

async fn api_backups(State(s): State<Shared>, h: HeaderMap, AxPath(id): AxPath<u64>) -> Response {
    let Some(who) = authed(&s, &h).await else {
        return deny();
    };
    if !who.can(id) {
        return forbid();
    }
    let p = s.lock().await;
    let Some(c) = p.cfg(id) else {
        return err(StatusCode::NOT_FOUND, "none");
    };
    let dir = p.dir_of(c).join("backups");
    let mut list: Vec<(String, u64, u64)> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    if !n.ends_with(".zip") {
                        return None;
                    }
                    let md = e.metadata().ok()?;
                    let t = md
                        .modified()
                        .ok()
                        .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    Some((n, md.len(), t))
                })
                .collect()
        })
        .unwrap_or_default();
    list.sort_by(|a, b| b.2.cmp(&a.2));
    Json(json!({
        "backups": list.iter().map(|(n, sz, t)| json!({"name": n, "size": sz, "time": t})).collect::<Vec<_>>(),
        "now": now(),
    }))
    .into_response()
}

async fn api_backup_file(
    State(s): State<Shared>,
    headers: HeaderMap,
    AxPath((id, file)): AxPath<(u64, String)>,
) -> Response {
    // downloads are plain links: the cookie is enough (no page header on a link)
    let Some(who) = who_by_cookie(&s, &headers).await else {
        return deny();
    };
    if !who.can(id) {
        return forbid();
    }
    if file.contains('/') || file.contains('\\') || file.contains("..") || !file.ends_with(".zip") {
        return err(StatusCode::BAD_REQUEST, "name");
    }
    let path = {
        let p = s.lock().await;
        let Some(c) = p.cfg(id) else {
            return err(StatusCode::NOT_FOUND, "none");
        };
        p.dir_of(c).join("backups").join(&file)
    };
    match tokio::fs::File::open(&path).await {
        Ok(f) => (
            [
                (header::CONTENT_TYPE, "application/zip".to_string()),
                (
                    header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{file}\""),
                ),
            ],
            axum::body::Body::from_stream(tokio_util::io::ReaderStream::new(f)),
        )
            .into_response(),
        Err(_) => err(StatusCode::NOT_FOUND, "file"),
    }
}

// ------------------------------------------------------------------ bots

/// Rooms and groups of a server, for the bot editor's pick lists.
async fn api_server_info(
    State(s): State<Shared>,
    h: HeaderMap,
    AxPath(id): AxPath<u64>,
) -> Response {
    let Some(who) = authed(&s, &h).await else {
        return deny();
    };
    if !who.can(id) {
        return forbid();
    }
    let dir = {
        let p = s.lock().await;
        let Some(c) = p.cfg(id) else {
            return err(StatusCode::NOT_FOUND, "none");
        };
        p.dir_of(c)
    };
    let rooms: Vec<Value> = std::fs::read_to_string(dir.join("channels.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<Value>>(&t).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|r| json!({"name": r["name"], "kind": r["kind"]}))
        .collect();
    let groups: Vec<Value> = std::fs::read_to_string(dir.join("perms.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["groups"].as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .map(|g| json!({"id": g["id"], "name": g["name"]}))
        .collect();
    Json(json!({"rooms": rooms, "groups": groups})).into_response()
}

fn bot_json(
    b: &bots::BotDef,
    servers: &[ServerCfg],
    running: &HashMap<u64, bots::Running>,
) -> Value {
    let srv = servers.iter().find(|s| s.id == b.server);
    json!({
        "id": b.id,
        "name": b.name,
        "server": b.server,
        "server_name": srv.map(|s| s.name.clone()).unwrap_or_default(),
        "bot_port": srv.map(|s| s.bot_port).unwrap_or(0),
        "enabled": b.enabled,
        "running": running.contains_key(&b.id),
        "connected": running.get(&b.id).map(|r| r.connected.load(std::sync::atomic::Ordering::Relaxed)).unwrap_or(false),
        "status": b.status,
        "flow": b.flow,
        "kind": if b.is_code() { "code" } else { "flow" },
        "code": b.code,
        "requirements": b.requirements,
        "repo": b.repo,
        "entry": b.entry,
        "vars": b.vars.iter().filter(|(k, _)| !k.starts_with('_')).collect::<BTreeMap<_, _>>(),
        "has_avatar": false,
    })
}

async fn api_bots(State(s): State<Shared>, h: HeaderMap) -> Response {
    let Some(who) = authed(&s, &h).await else {
        return deny();
    };
    let p = s.lock().await;
    let b = p.bots.lock().await;
    let list: Vec<Value> = b
        .list
        .iter()
        .filter(|x| who.can(x.server) && (who.owner || !x.is_code()))
        .map(|x| bot_json(x, &p.saved.servers, &b.running))
        .collect();
    Json(json!({"bots": list})).into_response()
}

fn code_dir(data: &Path, id: u64) -> PathBuf {
    data.join("bots").join(id.to_string())
}

fn avatar_file(data: &Path, id: u64) -> PathBuf {
    data.join("bots").join(format!("{id}.png"))
}

/// Starts (or restarts) a bot with its saved flow.
async fn start_bot(s: &Shared, id: u64) {
    let p = s.lock().await;
    let bots_arc = p.bots.clone();
    let mut b = bots_arc.lock().await;
    if let Some(r) = b.running.remove(&id) {
        let _ = r.stop.try_send(());
    }
    let Some(def) = b.list.iter().find(|x| x.id == id).cloned() else {
        return;
    };
    let log = b.log(id);
    let Some(srv) = p.cfg(def.server) else {
        log.lock().unwrap().push("✖ its server is gone".into());
        return;
    };
    if srv.bot_port == 0 {
        log.lock()
            .unwrap()
            .push("✖ the server's bot port is off (Settings > Bot port)".into());
        return;
    }
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let connected = Arc::new(std::sync::atomic::AtomicBool::new(false));
    if def.is_code() {
        let env = code::CodeEnv {
            dir: code_dir(&p.data, id),
            port: srv.bot_port,
            token: def.token.clone(),
            lang: if p.saved.lang == "pt" { "pt".into() } else { "en".into() },
            code: def.code.clone(),
            requirements: def.requirements.clone(),
            repo: def.repo.clone(),
            entry: def.entry.clone(),
            log: log.clone(),
        };
        log.lock().unwrap().push("▶ starting".into());
        let c2 = connected.clone();
        tokio::spawn(async move { code::run(env, rx, c2).await });
        b.running.insert(id, bots::Running { stop: tx, connected });
        return;
    }
    let avatar = std::fs::read(avatar_file(&p.data, id)).ok();
    let env = bots::Env {
        bots: bots_arc.clone(),
        id,
        port: srv.bot_port,
        token: def.token.clone(),
        flow: def.flow.clone(),
        status: def.status.clone(),
        avatar,
        log: log.clone(),
    };
    log.lock().unwrap().push("▶ starting".into());
    let c2 = connected.clone();
    tokio::spawn(async move { bots::run(env, rx, c2).await });
    b.running.insert(
        id,
        bots::Running {
            stop: tx,
            connected,
        },
    );
}

async fn stop_bot(s: &Shared, id: u64) {
    let p = s.lock().await;
    let mut b = p.bots.lock().await;
    if let Some(r) = b.running.remove(&id) {
        let _ = r.stop.try_send(());
    }
}

#[derive(Deserialize)]
struct NewBot {
    name: String,
    server: u64,
    #[serde(default)]
    group: Option<u32>,
    #[serde(default)]
    template: String,
    /// "code" for a Python bot
    #[serde(default)]
    kind: String,
    #[serde(default)]
    repo: String,
}

async fn api_bot_create(State(s): State<Shared>, h: HeaderMap, Json(r): Json<NewBot>) -> Response {
    let Some(who) = authed(&s, &h).await else {
        return deny();
    };
    if !who.can(r.server) {
        return forbid();
    }
    let is_code = r.kind == "code";
    // code runs on this machine: only owners write it
    if is_code && !who.owner {
        return forbid();
    }
    if is_code && !code::valid_repo(&r.repo) {
        return err(StatusCode::BAD_REQUEST, "repo");
    }
    let name = r.name.trim().to_string();
    if name.is_empty() {
        return err(StatusCode::BAD_REQUEST, "name");
    }
    let (dir, port, pw, running, bot_port) = {
        let p = s.lock().await;
        let Some(c) = p.cfg(r.server) else {
            return err(StatusCode::NOT_FOUND, "server");
        };
        (
            p.dir_of(c),
            c.port,
            c.server_password.clone(),
            p.procs.contains_key(&c.id),
            c.bot_port,
        )
    };
    if !running {
        return err(StatusCode::CONFLICT, "server-stopped");
    }
    if bot_port == 0 {
        return err(StatusCode::CONFLICT, "bot-port-off");
    }
    let n2 = name.clone();
    let made =
        tokio::task::spawn_blocking(move || crate::demo::create_bot(&dir, port, &pw, &n2, r.group))
            .await
            .map_err(|e| e.to_string())
            .and_then(|x| x.map_err(|e| e.to_string()));
    let (account, token) = match made {
        Ok(x) => x,
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    };
    let id = {
        let p = s.lock().await;
        let mut b = p.bots.lock().await;
        let id = b.list.iter().map(|x| x.id).max().unwrap_or(0) + 1;
        b.list.push(bots::BotDef {
            id,
            name,
            server: r.server,
            account,
            token,
            enabled: true,
            status: "!help".into(),
            flow: if is_code {
                bots::Flow::default()
            } else {
                bots::template(&r.template, p.saved.lang == "pt")
            },
            vars: BTreeMap::new(),
            kind: if is_code { "code".into() } else { "flow".into() },
            code: if is_code && r.repo.trim().is_empty() {
                code::example(p.saved.lang == "pt")
            } else {
                String::new()
            },
            requirements: String::new(),
            repo: r.repo.trim().to_string(),
            entry: if is_code { "main.py".into() } else { String::new() },
        });
        b.save();
        id
    };
    start_bot(&s, id).await;
    Json(json!({"id": id})).into_response()
}

#[derive(Deserialize)]
struct BotEdit {
    name: Option<String>,
    status: Option<String>,
    enabled: Option<bool>,
    flow: Option<bots::Flow>,
    /// a picture link; "" removes the picture
    avatar_url: Option<String>,
    code: Option<String>,
    requirements: Option<String>,
    repo: Option<String>,
    entry: Option<String>,
    /// get the repo again (latest version)
    #[serde(default)]
    pull: bool,
}

async fn api_bot_update(
    State(s): State<Shared>,
    h: HeaderMap,
    AxPath(id): AxPath<u64>,
    Json(e): Json<BotEdit>,
) -> Response {
    let Some(who) = authed(&s, &h).await else {
        return deny();
    };
    {
        let p = s.lock().await;
        let b = p.bots.lock().await;
        let found = b.list.iter().find(|x| x.id == id);
        let server = found.map(|x| x.server);
        if !server.map(|sv| who.can(sv)).unwrap_or(false) {
            return forbid();
        }
        if found.map(|x| x.is_code()).unwrap_or(false) && !who.owner {
            return forbid();
        }
    }
    if let Some(r) = &e.repo {
        if !code::valid_repo(r) {
            return err(StatusCode::BAD_REQUEST, "repo");
        }
    }
    let data = s.lock().await.data.clone();
    if let Some(url) = e.avatar_url.clone() {
        let file = avatar_file(&data, id);
        if url.trim().is_empty() {
            let _ = std::fs::remove_file(&file);
        } else {
            let got = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
                let mut bytes = Vec::new();
                use std::io::Read;
                ureq::get(url.trim())
                    .timeout(Duration::from_secs(20))
                    .call()
                    .map_err(|e| e.to_string())?
                    .into_reader()
                    .take(10 * 1024 * 1024)
                    .read_to_end(&mut bytes)
                    .map_err(|e| e.to_string())?;
                let img = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
                let img = img.resize_to_fill(256, 256, image::imageops::FilterType::Lanczos3);
                let mut out = std::io::Cursor::new(Vec::new());
                img.write_to(&mut out, image::ImageFormat::Png)
                    .map_err(|e| e.to_string())?;
                Ok(out.into_inner())
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|x| x);
            match got {
                Ok(png) => {
                    let _ = std::fs::create_dir_all(data.join("bots"));
                    let _ = std::fs::write(&file, png);
                }
                Err(er) => return err(StatusCode::BAD_REQUEST, &format!("picture:{er}")),
            }
        }
    }
    let (enabled, was_running) = {
        let p = s.lock().await;
        let mut b = p.bots.lock().await;
        let was = b.running.contains_key(&id);
        let Some(x) = b.list.iter_mut().find(|x| x.id == id) else {
            return err(StatusCode::NOT_FOUND, "none");
        };
        if let Some(n) = e.name.filter(|n| !n.trim().is_empty()) {
            x.name = n.trim().to_string();
        }
        if let Some(st) = e.status {
            x.status = st.chars().take(60).collect();
        }
        if let Some(f) = e.flow {
            x.flow = f;
        }
        if let Some(en) = e.enabled {
            x.enabled = en;
        }
        if x.is_code() {
            if let Some(c) = e.code {
                x.code = c;
            }
            if let Some(r) = e.requirements {
                x.requirements = r;
            }
            if let Some(en) = e.entry {
                x.entry = en.trim().to_string();
            }
            let new_repo = e.repo.map(|r| r.trim().to_string());
            if e.pull || new_repo.as_ref().map(|r| *r != x.repo).unwrap_or(false) {
                let _ = std::fs::remove_dir_all(code_dir(&data, id).join("repo"));
            }
            if let Some(r) = new_repo {
                x.repo = r;
            }
        }
        let en = x.enabled;
        b.save();
        (en, was)
    };
    if enabled {
        start_bot(&s, id).await;
    } else if was_running {
        stop_bot(&s, id).await;
    }
    Json(json!({"ok": true})).into_response()
}

async fn api_bot_delete(
    State(s): State<Shared>,
    h: HeaderMap,
    AxPath(id): AxPath<u64>,
) -> Response {
    let Some(who) = authed(&s, &h).await else {
        return deny();
    };
    {
        let p = s.lock().await;
        let b = p.bots.lock().await;
        let found = b.list.iter().find(|x| x.id == id);
        if !found.map(|x| who.can(x.server) && (who.owner || !x.is_code())).unwrap_or(false) {
            return forbid();
        }
    }
    stop_bot(&s, id).await;
    let (def, srv) = {
        let p = s.lock().await;
        let mut b = p.bots.lock().await;
        let Some(i) = b.list.iter().position(|x| x.id == id) else {
            return err(StatusCode::NOT_FOUND, "none");
        };
        let def = b.list.remove(i);
        b.logs.remove(&id);
        b.save();
        let srv = p.cfg(def.server).map(|c| {
            (
                p.dir_of(c),
                c.port,
                c.server_password.clone(),
                p.procs.contains_key(&c.id),
            )
        });
        let _ = std::fs::remove_file(avatar_file(&p.data, id));
        let _ = std::fs::remove_dir_all(code_dir(&p.data, id));
        (def, srv)
    };
    // take the account off the server too, when it's running
    if let Some((dir, port, pw, true)) = srv {
        let _ = tokio::task::spawn_blocking(move || {
            crate::demo::delete_bot(&dir, port, &pw, def.account)
        })
        .await;
    }
    Json(json!({"ok": true})).into_response()
}

async fn api_bot_log(
    State(s): State<Shared>,
    h: HeaderMap,
    AxPath(id): AxPath<u64>,
    Query(q): Query<LogQ>,
) -> Response {
    let Some(who) = authed(&s, &h).await else {
        return deny();
    };
    {
        let p = s.lock().await;
        let b = p.bots.lock().await;
        let found = b.list.iter().find(|x| x.id == id);
        if !found.map(|x| who.can(x.server) && (who.owner || !x.is_code())).unwrap_or(false) {
            return forbid();
        }
    }
    let log = {
        let p = s.lock().await;
        let mut b = p.bots.lock().await;
        b.log(id)
    };
    let l = log.lock().unwrap();
    let lines: Vec<Value> = l
        .lines
        .iter()
        .filter(|(n, _)| q.after.map(|a| *n > a).unwrap_or(true))
        .map(|(n, t)| json!([n, t]))
        .collect();
    Json(json!({ "lines": lines })).into_response()
}

// ------------------------------------------------------------------ panel users

async fn api_users(State(s): State<Shared>, h: HeaderMap) -> Response {
    let Some(who) = authed(&s, &h).await else {
        return deny();
    };
    if !who.owner {
        return forbid();
    }
    let p = s.lock().await;
    let list: Vec<Value> = p
        .saved
        .users
        .iter()
        .map(|u| json!({"name": u.name, "owner": u.owner, "servers": u.servers, "me": u.name == who.name}))
        .collect();
    Json(json!({"users": list})).into_response()
}

#[derive(Deserialize)]
struct UserEdit {
    #[serde(default)]
    name: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    owner: Option<bool>,
    #[serde(default)]
    servers: Option<Vec<u64>>,
}

async fn api_user_create(State(s): State<Shared>, h: HeaderMap, Json(e): Json<UserEdit>) -> Response {
    let Some(who) = authed(&s, &h).await else {
        return deny();
    };
    if !who.owner {
        return forbid();
    }
    let Some(name) = clean_name(&e.name) else {
        return err(StatusCode::BAD_REQUEST, "user-name");
    };
    if e.password.chars().count() < 8 {
        return err(StatusCode::BAD_REQUEST, "short");
    }
    let mut p = s.lock().await;
    if p.saved.users.iter().any(|u| u.name.eq_ignore_ascii_case(&name)) {
        return err(StatusCode::CONFLICT, "user-exists");
    }
    p.saved.users.push(User {
        name,
        hash: hash_password(&e.password),
        owner: e.owner.unwrap_or(false),
        servers: e.servers.unwrap_or_default(),
    });
    p.save();
    Json(json!({"ok": true})).into_response()
}

async fn api_user_update(
    State(s): State<Shared>,
    h: HeaderMap,
    AxPath(name): AxPath<String>,
    Json(e): Json<UserEdit>,
) -> Response {
    let Some(who) = authed(&s, &h).await else {
        return deny();
    };
    if !who.owner {
        return forbid();
    }
    if !e.password.is_empty() && e.password.chars().count() < 8 {
        return err(StatusCode::BAD_REQUEST, "short");
    }
    let mut p = s.lock().await;
    let owners = p.saved.users.iter().filter(|u| u.owner).count();
    let Some(u) = p.saved.users.iter_mut().find(|u| u.name == name) else {
        return err(StatusCode::NOT_FOUND, "none");
    };
    if e.owner == Some(false) && u.owner && owners <= 1 {
        return err(StatusCode::CONFLICT, "last-owner");
    }
    if !e.password.is_empty() {
        u.hash = hash_password(&e.password);
    }
    if let Some(o) = e.owner {
        u.owner = o;
    }
    if let Some(sv) = e.servers {
        u.servers = sv;
    }
    let pw_changed = !e.password.is_empty();
    if pw_changed && name != who.name {
        p.sessions.retain(|_, (n, _)| *n != name);
    }
    p.save();
    Json(json!({"ok": true})).into_response()
}

async fn api_user_delete(State(s): State<Shared>, h: HeaderMap, AxPath(name): AxPath<String>) -> Response {
    let Some(who) = authed(&s, &h).await else {
        return deny();
    };
    if !who.owner {
        return forbid();
    }
    if name == who.name {
        return err(StatusCode::CONFLICT, "self");
    }
    let mut p = s.lock().await;
    p.saved.users.retain(|u| u.name != name);
    p.sessions.retain(|_, (n, _)| *n != name);
    p.save();
    Json(json!({"ok": true})).into_response()
}
