//! Bots made in the web panel: a flow of boxes (triggers → conditions → actions)
//! drawn in the page, run here. Each enabled bot connects to its server's bot API
//! (ws://127.0.0.1:<bot port>) with its token, like any bot program would.

use futures_util::{SinkExt, StreamExt};
use s2m_proto::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, Mutex};
use tokio_tungstenite::tungstenite::Message;

const LOG_LINES: usize = 1500;
const MAX_STEPS: usize = 2000;
/// the ports of a Switch box: one per case (up to 20), then "default"
const CASES: [&str; 20] = [
    "c0", "c1", "c2", "c3", "c4", "c5", "c6", "c7", "c8", "c9", "c10", "c11", "c12", "c13",
    "c14", "c15", "c16", "c17", "c18", "c19",
];
const MAX_LOOP: usize = 200;

// ------------------------------------------------------------------ saved

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Node {
    pub id: String,
    pub kind: String,
    pub x: f32,
    pub y: f32,
    pub props: Map<String, Value>,
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Edge {
    pub from: String,
    /// "out", "yes" or "no"
    pub port: String,
    pub to: String,
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Flow {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BotDef {
    pub id: u64,
    pub name: String,
    pub server: u64,
    /// the bot account on that server
    pub account: u32,
    pub token: String,
    pub enabled: bool,
    pub status: String,
    pub flow: Flow,
    /// variables kept between runs ({count}, seen news…)
    pub vars: BTreeMap<String, String>,
    /// "flow" (boxes, the default) or "code" (Python)
    pub kind: String,
    /// code bots: main.py, the libraries (requirements.txt lines), or a git repo
    pub code: String,
    pub requirements: String,
    pub repo: String,
    /// the file to run (main.py by default)
    pub entry: String,
    /// on a backup server: runs only while its main server is down
    pub standby: bool,
    /// who may use its commands: "all" (default), "groups" or "none"
    pub access: String,
    pub access_groups: Vec<String>,
    /// said (in private) to someone who may not use it; empty = ignore them
    pub deny_text: String,
}

impl BotDef {
    pub fn is_code(&self) -> bool {
        self.kind == "code"
    }
}

#[derive(Default)]
pub struct Log {
    pub next: u64,
    pub lines: VecDeque<(u64, String)>,
}

impl Log {
    pub fn push(&mut self, l: String) {
        if self.lines.len() >= LOG_LINES {
            self.lines.pop_front();
        }
        let t = chrono_now();
        self.lines.push_back((self.next, format!("{t}  {l}")));
        self.next += 1;
    }
}

fn chrono_now() -> String {
    let s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{:02}:{:02}:{:02}", s / 3600 % 24, s / 60 % 60, s % 60)
}

pub type SharedLog = Arc<std::sync::Mutex<Log>>;

/// A running bot: stop it by dropping `stop`.
pub struct Running {
    pub stop: mpsc::Sender<()>,
    pub connected: Arc<std::sync::atomic::AtomicBool>,
    /// its music (box bots): the panel's player shows and drives it
    pub music: Option<Arc<super::music::Player>>,
}

pub struct Bots {
    pub file: PathBuf,
    pub list: Vec<BotDef>,
    pub logs: HashMap<u64, SharedLog>,
    pub running: HashMap<u64, Running>,
}

impl Bots {
    pub fn load(file: PathBuf) -> Self {
        let list = std::fs::read_to_string(&file)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Self {
            file,
            list,
            logs: HashMap::new(),
            running: HashMap::new(),
        }
    }
    pub fn save(&self) {
        if let Ok(j) = serde_json::to_string_pretty(&self.list) {
            let tmp = self.file.with_extension("json.tmp");
            if std::fs::write(&tmp, j).is_ok() {
                let _ = std::fs::rename(tmp, &self.file);
            }
        }
    }
    pub fn log(&mut self, id: u64) -> SharedLog {
        self.logs.entry(id).or_default().clone()
    }
}

pub type SharedBots = Arc<Mutex<Bots>>;

// ------------------------------------------------------------------ templates

fn node(id: &str, kind: &str, x: f32, y: f32, props: Value) -> Node {
    Node {
        id: id.into(),
        kind: kind.into(),
        x,
        y,
        props: props.as_object().cloned().unwrap_or_default(),
    }
}

fn edge(from: &str, port: &str, to: &str) -> Edge {
    Edge {
        from: from.into(),
        port: port.into(),
        to: to.into(),
    }
}

/// Ready-made flows for the "new bot" wizard.
pub fn template(name: &str, pt: bool) -> Flow {
    let t = |en: &'static str, p: &'static str| if pt { p } else { en };
    match name {
        "welcome" => Flow {
            nodes: vec![
                node("t1", "trigger.join", 60.0, 80.0, json!({})),
                node(
                    "a1",
                    "act.send",
                    360.0,
                    40.0,
                    json!({"to": "private", "text": t("Welcome to the server, {user}! 👋", "Bem-vindo ao servidor, {user}! 👋")}),
                ),
                node("c1", "cond.first", 360.0, 200.0, json!({})),
                node(
                    "a2",
                    "act.send",
                    660.0,
                    180.0,
                    json!({"to": "private", "text": t("**Rules**\n1. Be kind.\n2. No spam.\n3. Have fun!", "**Regras**\n1. Respeito por todos.\n2. Sem spam.\n3. Diverte-te!")}),
                ),
                node(
                    "t2",
                    "trigger.command",
                    60.0,
                    360.0,
                    json!({"command": t("!rules", "!regras")}),
                ),
            ],
            edges: vec![
                edge("t1", "out", "a1"),
                edge("t1", "out", "c1"),
                edge("c1", "yes", "a2"),
                edge("t2", "out", "a2"),
            ],
        },
        "news" => Flow {
            nodes: vec![
                node("t1", "trigger.every", 60.0, 80.0, json!({"minutes": 30})),
                node(
                    "a1",
                    "act.news",
                    360.0,
                    80.0,
                    json!({"source": "steam:730"}),
                ),
                node(
                    "a2",
                    "act.announce",
                    660.0,
                    80.0,
                    json!({"room": "", "title": "{title}", "text": "{summary}\n{link}"}),
                ),
            ],
            edges: vec![edge("t1", "out", "a1"), edge("a1", "out", "a2")],
        },
        "commands" => Flow {
            nodes: vec![
                node(
                    "t1",
                    "trigger.command",
                    60.0,
                    60.0,
                    json!({"command": "!ping"}),
                ),
                node(
                    "a1",
                    "act.send",
                    360.0,
                    60.0,
                    json!({"to": "same", "text": "pong 🏓"}),
                ),
                node(
                    "t2",
                    "trigger.command",
                    60.0,
                    220.0,
                    json!({"command": t("!dice", "!dado")}),
                ),
                node("w2", "cond.cooldown", 260.0, 220.0, json!({"seconds": 10, "per": "person"})),
                node(
                    "a2",
                    "act.random",
                    460.0,
                    200.0,
                    json!({"name": "dice", "options": "1\n2\n3\n4\n5\n6"}),
                ),
                node(
                    "n2",
                    "act.send",
                    460.0,
                    330.0,
                    json!({"to": "same", "text": t("Easy, {user}: again in {wait} s ⏳", "Calma, {user}: outra vez daqui a {wait} s ⏳")}),
                ),
                node(
                    "a3",
                    "act.send",
                    760.0,
                    200.0,
                    json!({"to": "same", "text": t("{user} rolled **{dice}** 🎲", "{user} tirou **{dice}** 🎲")}),
                ),
            ],
            edges: vec![
                edge("t1", "out", "a1"),
                edge("t2", "out", "w2"),
                edge("w2", "yes", "a2"),
                edge("w2", "no", "n2"),
                edge("a2", "out", "a3"),
            ],
        },
        "schedule" => Flow {
            nodes: vec![
                node(
                    "t1",
                    "trigger.daily",
                    60.0,
                    80.0,
                    json!({"time": "21:00", "days": "1234567"}),
                ),
                node(
                    "a1",
                    "act.send",
                    360.0,
                    80.0,
                    json!({"to": "room", "room": "", "text": t("🎮 Game night starts now!", "🎮 A noite de jogos começa agora!")}),
                ),
            ],
            edges: vec![edge("t1", "out", "a1")],
        },
        "dj" => {
            let cmd = |id: &str, y: f32, c: &str| node(id, "trigger.command", 60.0, y, json!({"command": c}));
            let say = |id: &str, x: f32, y: f32, text: &str| {
                node(id, "act.send", x, y, json!({"to": "same", "text": text}))
            };
            Flow {
                nodes: vec![
                    node("t0", "trigger.start", 60.0, 40.0, json!({})),
                    node("j0", "act.join", 360.0, 40.0, json!({"room": ""})),
                    node("v0", "act.volume", 660.0, 40.0, json!({"value": "30"})),
                    cmd("t1", 180.0, "!play"),
                    node("r1", "cond.sameroom", 240.0, 180.0, json!({})),
                    say("o1", 420.0, 260.0, t("Come to the music room first 🎧", "Entra primeiro na sala da música 🎧")),
                    node("p1", "act.play", 420.0, 150.0, json!({"source": ""})),
                    say("s1", 660.0, 150.0, "▶ {song} ({songs})"),
                    say("e1", 660.0, 250.0, "✖ {error}"),
                    cmd("t2", 360.0, t("!queue", "!fila")),
                    node("p2", "act.queue", 360.0, 360.0, json!({"source": ""})),
                    say("s2", 660.0, 340.0, t("＋ {song} ({songs})", "＋ {song} ({songs})")),
                    cmd("t3", 500.0, "!skip"),
                    node("k3", "act.skip", 360.0, 500.0, json!({})),
                    cmd("t4", 600.0, "!stop"),
                    node("k4", "act.stopmusic", 360.0, 600.0, json!({})),
                    cmd("t5", 700.0, "!vol"),
                    node("k5", "act.volume", 360.0, 700.0, json!({"value": "{args}"})),
                    say("s5", 660.0, 700.0, "🔊 {volume}%"),
                    node("t6", "trigger.command", 60.0, 820.0, json!({"command": "!np", "who": "all"})),
                    node("c6", "cond.playing", 360.0, 820.0, json!({})),
                    say("s6", 660.0, 790.0, "♪ {song}"),
                    say("n6", 660.0, 890.0, t("Nothing playing.", "Nada a tocar.")),
                ],
                edges: vec![
                    edge("t0", "out", "j0"),
                    edge("j0", "out", "v0"),
                    edge("t1", "out", "r1"),
                    edge("r1", "yes", "p1"),
                    edge("r1", "no", "o1"),
                    edge("p1", "out", "s1"),
                    edge("p1", "fail", "e1"),
                    edge("t2", "out", "p2"),
                    edge("p2", "out", "s2"),
                    edge("p2", "fail", "e1"),
                    edge("t3", "out", "k3"),
                    edge("t4", "out", "k4"),
                    edge("t5", "out", "k5"),
                    edge("k5", "out", "s5"),
                    edge("t6", "out", "c6"),
                    edge("c6", "yes", "s6"),
                    edge("c6", "no", "n6"),
                ],
            }
        }
        _ => Flow::default(),
    }
}

// ------------------------------------------------------------------ running

struct World {
    music: Arc<super::music::Player>,
    me: u32,
    people: HashMap<u32, ClientInfo>,
    rooms: HashMap<u32, ChannelInfo>,
    groups: HashMap<u32, GroupInfo>,
    /// "Used recently?" boxes: (box, who) -> when
    cooldowns: HashMap<String, std::time::Instant>,
}

impl World {
    /// Group names of someone (SUPERADMIN for a session with the admin password).
    fn group_names(&self, c: &ClientInfo) -> Vec<String> {
        let mut v: Vec<String> = c
            .groups
            .iter()
            .filter_map(|g| self.groups.get(g).map(|g| g.name.clone()))
            .collect();
        if c.is_admin {
            v.push("SUPERADMIN".into());
        }
        v
    }
    /// Their permissions, from their groups.
    fn perms(&self, c: &ClientInfo) -> u32 {
        if c.is_admin {
            return PERM_ALL;
        }
        c.groups
            .iter()
            .filter_map(|g| self.groups.get(g))
            .fold(0, |a, g| a | g.perms)
    }
    fn power(&self, c: &ClientInfo) -> u8 {
        if c.is_admin {
            return 255;
        }
        c.groups
            .iter()
            .filter_map(|g| self.groups.get(g))
            .map(|g| g.power)
            .max()
            .unwrap_or(0)
    }
    fn room_id(&self, name: &str) -> Option<u32> {
        let n = name.trim().to_lowercase();
        self.rooms
            .values()
            .find(|r| r.name.to_lowercase() == n)
            .map(|r| r.id)
    }
}

/// What the flow knows while it runs: {user}, {room}, {text}, {args} and friends.
type Ctx = BTreeMap<String, String>;

pub struct Env {
    /// the bot's music player: kept across reconnections (the queue stays)
    pub music: Arc<super::music::Player>,
    pub bots: SharedBots,
    pub id: u64,
    pub port: u16,
    pub token: String,
    pub flow: Flow,
    pub status: String,
    pub avatar: Option<Vec<u8>>,
    pub log: SharedLog,
    pub access: String,
    pub access_groups: Vec<String>,
    pub deny_text: String,
}

fn p<'a>(n: &'a Node, k: &str) -> &'a str {
    n.props.get(k).and_then(|v| v.as_str()).unwrap_or("")
}

fn pn(n: &Node, k: &str, d: f64) -> f64 {
    match n.props.get(k) {
        Some(Value::Number(x)) => x.as_f64().unwrap_or(d),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(d),
        _ => d,
    }
}

fn pb(n: &Node, k: &str) -> bool {
    match n.props.get(k) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s == "true",
        _ => false,
    }
}

/// Fills {name} placeholders from the run and the bot's saved variables.
fn fill(t: &str, ctx: &Ctx, vars: &BTreeMap<String, String>) -> String {
    fill_with(t, ctx, vars, false)
}

/// For If / Calculate: values become one piece each ("Ana Silva" stays together).
fn fill_expr(t: &str, ctx: &Ctx, vars: &BTreeMap<String, String>) -> String {
    fill_with(t, ctx, vars, true)
}

fn fill_with(t: &str, ctx: &Ctx, vars: &BTreeMap<String, String>, quote: bool) -> String {
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('}') {
            Some(j) if j <= 40 && !after[..j].contains(' ') => {
                let k = &after[..j];
                // inside quotes the person already made it one piece
                let in_quotes = out.ends_with('"') || out.ends_with('\'');
                if let Some(v) = super::logic::resolve(k, ctx, vars) {
                    if quote && !in_quotes {
                        out.push_str(&super::logic::quote(&v));
                    } else {
                        out.push_str(&v);
                    }
                } else if quote {
                    // unknown: empty (an empty text, unless already in quotes)
                    if !in_quotes {
                        out.push_str("\"\"");
                    }
                } else {
                    out.push('{');
                    out.push_str(k);
                    out.push('}');
                }
                rest = &after[j + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Runs one bot until told to stop; reconnects by itself.
pub async fn run(
    env: Env,
    mut stop: mpsc::Receiver<()>,
    connected: Arc<std::sync::atomic::AtomicBool>,
) {
    let log = env.log.clone();
    loop {
        let r = tokio::select! {
            r = session(&env, &connected) => r,
            _ = stop.recv() => { log.lock().unwrap().push("■ stopped".into()); return; }
        };
        connected.store(false, std::sync::atomic::Ordering::Relaxed);
        match r {
            Ok(()) => log
                .lock()
                .unwrap()
                .push("connection closed — again in 5 s".into()),
            Err(e) => log.lock().unwrap().push(format!("✖ {e} — again in 5 s")),
        }
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(5)) => {}
            _ = stop.recv() => { log.lock().unwrap().push("■ stopped".into()); return; }
        }
    }
}

enum Out {
    Msg(ClientMsg),
    /// one Opus packet of the bot's music
    Audio(Vec<u8>),
}

/// Stops the session's tasks (and so closes its connection) when the session ends
/// or is dropped — the server refuses a bot that is still connected.
struct AbortOnDrop(Vec<tokio::task::JoinHandle<()>>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        for h in &self.0 {
            h.abort();
        }
    }
}

async fn session(env: &Env, connected: &Arc<std::sync::atomic::AtomicBool>) -> anyhow::Result<()> {
    let tcp = tokio::net::TcpStream::connect(("127.0.0.1", env.port))
        .await
        .map_err(|e| anyhow::anyhow!("can't reach the server's bot port {}: {e}", env.port))?;
    let (ws, _) =
        tokio_tungstenite::client_async(format!("ws://127.0.0.1:{}/", env.port), tcp).await?;
    let (mut sink, mut stream) = ws.split();
    sink.send(Message::Text(json!({"token": env.token}).to_string()))
        .await?;
    let (tx, mut rx) = mpsc::channel::<Out>(256);
    // writer
    let writer = tokio::spawn(async move {
        while let Some(o) = rx.recv().await {
            let m = match o {
                Out::Msg(m) => match serde_json::to_string(&m) {
                    Ok(t) => Message::Text(t),
                    Err(_) => continue,
                },
                Out::Audio(p) => Message::Binary(p),
            };
            if sink.send(m).await.is_err() {
                break;
            }
        }
    });
    let music = env.music.clone();
    let world = Arc::new(Mutex::new(World {
        music: music.clone(),
        me: 0,
        people: HashMap::new(),
        rooms: HashMap::new(),
        groups: HashMap::new(),
        cooldowns: HashMap::new(),
    }));
    // timers
    let timers = {
        let env_flow = env.flow.clone();
        let tx = tx.clone();
        let world = world.clone();
        let bots = env.bots.clone();
        let id = env.id;
        let log = env.log.clone();
        tokio::spawn(async move { timers(env_flow, tx, world, bots, id, log).await })
    };
    // music: the player, and what it says passed on to the server and the log
    let (ev_tx, mut ev_rx) = mpsc::channel::<super::music::Event>(64);
    let player = tokio::spawn(super::music::run(music, ev_tx));
    let relay = {
        let tx = tx.clone();
        let log = env.log.clone();
        let status = env.status.clone();
        tokio::spawn(async move {
            use super::music::Event;
            while let Some(e) = ev_rx.recv().await {
                match e {
                    Event::Opus(p) => {
                        if tx.send(Out::Audio(p)).await.is_err() {
                            break;
                        }
                    }
                    Event::Playing(t) => {
                        if let Some(t) = &t {
                            log.lock().unwrap().push(format!("♪ {t}"));
                        }
                        let text = match t {
                            Some(t) => format!("♪ {t}"),
                            None => status.clone(),
                        };
                        let _ = tx
                            .send(Out::Msg(ClientMsg::SetStatus {
                                text: text.chars().take(60).collect(),
                            }))
                            .await;
                    }
                    Event::Log(l) => log.lock().unwrap().push(l),
                }
            }
        })
    };
    let _guard = AbortOnDrop(vec![writer, timers, player, relay]);
    let r = async {
        while let Some(m) = stream.next().await {
            let m = m?;
            let Message::Text(t) = m else { continue };
            let Ok(msg) = serde_json::from_str::<ServerMsg>(&t) else {
                continue;
            };
            handle(env, &tx, &world, msg, connected).await;
        }
        anyhow::Ok(())
    }
    .await;
    r
}

async fn handle(
    env: &Env,
    tx: &mpsc::Sender<Out>,
    world: &Arc<Mutex<World>>,
    msg: ServerMsg,
    connected: &Arc<std::sync::atomic::AtomicBool>,
) {
    let mut fire: Vec<(String, Ctx)> = Vec::new(); // (trigger kind, context)
    {
        let mut w = world.lock().await;
        match msg {
            ServerMsg::Welcome {
                client_id,
                channels,
                clients,
                groups,
                server_name,
                ..
            } => {
                w.me = client_id;
                w.people = clients.into_iter().map(|c| (c.id, c)).collect();
                w.rooms = channels.into_iter().map(|c| (c.id, c)).collect();
                w.groups = groups.into_iter().map(|g| (g.id, g)).collect();
                connected.store(true, std::sync::atomic::Ordering::Relaxed);
                env.log
                    .lock()
                    .unwrap()
                    .push(format!("● connected to {server_name}"));
                if !env.status.is_empty() {
                    let _ = tx
                        .send(Out::Msg(ClientMsg::SetStatus {
                            text: env.status.clone(),
                        }))
                        .await;
                }
                if let Some(a) = &env.avatar {
                    let _ = tx
                        .send(Out::Msg(ClientMsg::SetAvatar { data: a.clone() }))
                        .await;
                }
                fire.push(("trigger.start".into(), Ctx::new()));
            }
            ServerMsg::Error { message } => {
                let hint = if message.contains("post")
                    || message.contains("allowed")
                    || message.contains("permission")
                {
                    " — give the bot a group that may do it: in the app, right-click the bot > Groups (or the page's settings > who can post)"
                } else {
                    ""
                };
                env.log
                    .lock()
                    .unwrap()
                    .push(format!("server says: {message}{hint}"));
            }
            ServerMsg::Disconnect { reason } => {
                env.log
                    .lock()
                    .unwrap()
                    .push(format!("server says: {reason}"));
            }
            ServerMsg::Channels(list) => w.rooms = list.into_iter().map(|c| (c.id, c)).collect(),
            ServerMsg::ChannelAdded(c) | ServerMsg::ChannelUpdated(c) => {
                w.rooms.insert(c.id, c);
            }
            ServerMsg::ChannelRemoved { id } => {
                w.rooms.remove(&id);
            }
            ServerMsg::Groups(g) => w.groups = g.into_iter().map(|g| (g.id, g)).collect(),
            ServerMsg::ClientJoined(c) => {
                if !c.bot && c.id != w.me {
                    let first =
                        c.member_since > 0 && now_secs().saturating_sub(c.member_since) < 180;
                    let mut ctx = person_ctx(&w, &c);
                    ctx.insert("first".into(), first.to_string());
                    fire.push(("trigger.join".into(), ctx.clone()));
                    fire.push(("trigger.room".into(), ctx));
                }
                w.people.insert(c.id, c);
            }
            ServerMsg::ClientUpdated(c) => {
                if let Some(old) = w.people.get(&c.id).cloned() {
                    if !c.bot && c.id != w.me {
                        if old.channel_id != c.channel_id {
                            // left the old room, entered the new one
                            let mut ctx = person_ctx(&w, &old);
                            ctx.insert("to_room".into(), w.rooms.get(&c.channel_id).map(|r| r.name.clone()).unwrap_or_default());
                            fire.push(("trigger.leaveroom".into(), ctx));
                            fire.push(("trigger.room".into(), person_ctx(&w, &c)));
                        }
                        if old.game != c.game && !c.game.is_empty() {
                            fire.push(("trigger.game".into(), person_ctx(&w, &c)));
                        }
                        if old.stream.is_none() && c.stream.is_some() {
                            fire.push(("trigger.stream".into(), person_ctx(&w, &c)));
                        }
                    }
                }
                w.people.insert(c.id, c);
            }
            ServerMsg::ClientLeft { id, .. } => {
                if let Some(c) = w.people.remove(&id) {
                    if !c.bot {
                        fire.push(("trigger.leave".into(), person_ctx(&w, &c)));
                    }
                }
            }
            ServerMsg::Chat { scope, msg } => {
                let from_bot = w.people.get(&msg.from).map(|c| c.bot).unwrap_or(false);
                if msg.from != w.me && !from_bot {
                    let mut ctx = match w.people.get(&msg.from) {
                        Some(c) => person_ctx(&w, c),
                        None => {
                            let mut c = Ctx::new();
                            c.insert("user".into(), msg.from_name.clone());
                            c.insert("user_id".into(), msg.from.to_string());
                            c
                        }
                    };
                    ctx.insert("text".into(), msg.text.clone());
                    ctx.insert("msg_id".into(), msg.id.to_string());
                    ctx.insert("words".into(), super::logic::list_text(
                        &msg.text.split_whitespace().map(String::from).collect::<Vec<_>>(),
                    ));
                    let me = w.people.get(&w.me).map(|c| c.nickname.to_lowercase()).unwrap_or_default();
                    let low = msg.text.to_lowercase();
                    ctx.insert(
                        "mention".into(),
                        (!me.is_empty() && (low.contains(&format!("@{me}")) || low.contains(&me))).to_string(),
                    );
                    ctx.insert(
                        "scope".into(),
                        match scope {
                            ChatScope::Server => "server".into(),
                            ChatScope::Channel(id) => format!("room:{id}"),
                            ChatScope::Private(_) => "private".into(),
                        },
                    );
                    if let ChatScope::Channel(id) = scope {
                        if let Some(r) = w.rooms.get(&id) {
                            ctx.insert("room".into(), r.name.clone());
                            ctx.insert("room_id".into(), id.to_string());
                        }
                    }
                    fire.push(("chat".into(), ctx));
                }
            }
            _ => {}
        }
    }
    for (kind, ctx) in fire {
        let starts: Vec<Node> = env
            .flow
            .nodes
            .iter()
            .filter(|n| match (kind.as_str(), n.kind.as_str()) {
                ("chat", "trigger.command") => {
                    let cmd = p(n, "command").trim().to_lowercase();
                    let t = ctx
                        .get("text")
                        .map(|s| s.trim().to_lowercase())
                        .unwrap_or_default();
                    !cmd.is_empty() && (t == cmd || t.starts_with(&format!("{cmd} ")))
                }
                ("chat", "trigger.text") => {
                    let want = p(n, "contains").trim().to_lowercase();
                    let t = ctx
                        .get("text")
                        .map(|s| s.to_lowercase())
                        .unwrap_or_default();
                    !want.is_empty() && t.contains(&want)
                }
                ("chat", "trigger.private") => ctx.get("scope").map(|x| x == "private").unwrap_or(false),
                ("chat", "trigger.mention") => ctx.get("mention").map(|x| x == "true").unwrap_or(false),
                ("chat", "trigger.any") => true,
                ("trigger.game", "trigger.game") => {
                    let want = p(n, "game").trim().to_lowercase();
                    want.is_empty()
                        || ctx
                            .get("game")
                            .map(|g| g.to_lowercase().contains(&want))
                            .unwrap_or(false)
                }
                ("trigger.leaveroom", "trigger.leaveroom") | ("trigger.room", "trigger.room") => {
                    let r = p(n, "room").trim().to_lowercase();
                    r.is_empty()
                        || ctx
                            .get("room")
                            .map(|x| x.to_lowercase() == r)
                            .unwrap_or(false)
                }
                (k, nk) => k == nk,
            })
            .cloned()
            .collect();
        for n in starts {
            let mut ctx = ctx.clone();
            if kind == "chat" {
                let (allowed, said) = {
                    let w = world.lock().await;
                    let uid: u32 = ctx.get("user_id").and_then(|v| v.parse().ok()).unwrap_or(0);
                    let names = w.people.get(&uid).map(|c| w.group_names(c)).unwrap_or_default();
                    (may_use(env, &n, &names), uid)
                };
                if !allowed {
                    // only commands answer "not allowed"; the rest just don't react
                    if n.kind == "trigger.command" && !env.deny_text.trim().is_empty() && said != 0 {
                        let _ = tx
                            .send(Out::Msg(ClientMsg::Chat {
                                scope: ChatScope::Private(said),
                                text: env.deny_text.clone(),
                                image: None,
                            }))
                            .await;
                    }
                    continue;
                }
            }
            if n.kind == "trigger.command" {
                let cmd = p(&n, "command").trim();
                let t = ctx.get("text").cloned().unwrap_or_default();
                let args = t.trim().get(cmd.len()..).unwrap_or("").trim().to_string();
                ctx.insert("args".into(), args);
            }
            let env2 = Runner {
                flow: env.flow.clone(),
                tx: tx.clone(),
                world: world.clone(),
                bots: env.bots.clone(),
                id: env.id,
                log: env.log.clone(),
                locals: Default::default(),
            };
            tokio::spawn(async move { env2.from(&n.id, "out", ctx).await });
        }
    }
}

/// Who may set off a chat box: the box's own choice, else the bot's.
fn may_use(env: &Env, n: &Node, groups: &[String]) -> bool {
    let in_any = |list: &[String]| {
        list.iter()
            .any(|g| groups.iter().any(|x| x.eq_ignore_ascii_case(g.trim())))
    };
    match p(n, "who") {
        "all" => return true,
        "groups" => {
            let list: Vec<String> = p(n, "groups")
                .split(',')
                .map(|g| g.trim().to_string())
                .filter(|g| !g.is_empty())
                .collect();
            return in_any(&list);
        }
        _ => {}
    }
    match env.access.as_str() {
        "none" => false,
        "groups" => in_any(&env.access_groups),
        _ => true,
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn person_ctx(w: &World, c: &ClientInfo) -> Ctx {
    let mut ctx = Ctx::new();
    ctx.insert("user".into(), c.nickname.clone());
    ctx.insert("user_id".into(), c.id.to_string());
    if let Some(r) = w.rooms.get(&c.channel_id) {
        ctx.insert("room".into(), r.name.clone());
        ctx.insert("room_id".into(), c.channel_id.to_string());
    }
    ctx.insert("groups".into(), w.group_names(c).join(","));
    if !c.game.is_empty() {
        ctx.insert("game".into(), c.game.clone());
    }
    ctx.insert(
        "online".into(),
        w.people.values().filter(|p| !p.bot).count().to_string(),
    );
    ctx
}

async fn timers(
    flow: Flow,
    tx: mpsc::Sender<Out>,
    world: Arc<Mutex<World>>,
    bots: SharedBots,
    id: u64,
    log: SharedLog,
) {
    let mut last_every: HashMap<String, std::time::Instant> = HashMap::new();
    let mut last_daily: HashSet<String> = HashSet::new();
    let start = std::time::Instant::now();
    loop {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let secs = now_secs();
        // local time: the container's TZ is usually UTC; S2M_TZ_OFFSET_MIN shifts it
        let off: i64 = std::env::var("S2M_TZ_OFFSET_MIN")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let local = (secs as i64 + off * 60).max(0) as u64;
        let hhmm = format!("{:02}:{:02}", local / 3600 % 24, local / 60 % 60);
        let weekday = ((local / 86400 + 3) % 7) + 1; // 1 = Monday
        let day = local / 86400;
        for n in &flow.nodes {
            let go = match n.kind.as_str() {
                "trigger.every" => {
                    let every =
                        Duration::from_secs((pn(n, "minutes", 30.0).max(1.0) * 60.0) as u64);
                    let last = last_every.get(&n.id).copied().unwrap_or(start);
                    if last.elapsed() >= every {
                        last_every.insert(n.id.clone(), std::time::Instant::now());
                        true
                    } else {
                        false
                    }
                }
                "trigger.daily" => {
                    let days = p(n, "days");
                    let days = if days.is_empty() { "1234567" } else { days };
                    let key = format!("{}:{day}", n.id);
                    if p(n, "time").trim() == hhmm
                        && days.contains(&weekday.to_string())
                        && !last_daily.contains(&key)
                    {
                        last_daily.insert(key);
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            };
            if go {
                let r = Runner {
                    flow: flow.clone(),
                    tx: tx.clone(),
                    world: world.clone(),
                    bots: bots.clone(),
                    id,
                    log: log.clone(),
                    locals: Default::default(),
                };
                let nid = n.id.clone();
                tokio::spawn(async move { r.from(&nid, "out", Ctx::new()).await });
            }
        }
    }
}

struct Runner {
    /// values made during this run (Set, Calculate, List, Text tools): shared by
    /// every branch and loop of the run, so a total can add up across a For each
    locals: Arc<std::sync::Mutex<Ctx>>,
    flow: Flow,
    tx: mpsc::Sender<Out>,
    world: Arc<Mutex<World>>,
    bots: SharedBots,
    id: u64,
    log: SharedLog,
}

impl Runner {
    fn log(&self, s: String) {
        self.log.lock().unwrap().push(s);
    }

    /// Saved variables, with this run's values on top.
    async fn vars(&self) -> BTreeMap<String, String> {
        let mut v = {
            let b = self.bots.lock().await;
            b.list
                .iter()
                .find(|x| x.id == self.id)
                .map(|x| x.vars.clone())
                .unwrap_or_default()
        };
        v.extend(self.locals.lock().unwrap().iter().map(|(k, x)| (k.clone(), x.clone())));
        v
    }

    fn set_local(&self, k: &str, v: String) {
        self.locals.lock().unwrap().insert(k.to_string(), v);
    }

    async fn set_var(&self, k: &str, v: String) {
        let mut b = self.bots.lock().await;
        if let Some(x) = b.list.iter_mut().find(|x| x.id == self.id) {
            x.vars.insert(k.to_string(), v);
        }
        b.save();
    }

    async fn send(&self, m: ClientMsg) {
        let _ = self.tx.send(Out::Msg(m)).await;
    }

    /// `from` as a boxed future, so a loop box can run its branch and wait for it.
    fn from_boxed<'a>(
        &'a self,
        node: &'a str,
        port: &'a str,
        ctx: Ctx,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
        Box::pin(self.from(node, port, ctx))
    }

    /// Follows the arrows leaving `node` through `port`.
    async fn from(&self, node: &str, port: &str, ctx: Ctx) {
        let mut queue: VecDeque<(String, Ctx)> = self
            .flow
            .edges
            .iter()
            .filter(|e| e.from == node && e.port == port)
            .map(|e| (e.to.clone(), ctx.clone()))
            .collect();
        let mut steps = 0;
        while let Some((id, ctx)) = queue.pop_front() {
            steps += 1;
            if steps > MAX_STEPS {
                self.log("✖ stopped: too many steps (a loop?)".into());
                return;
            }
            let Some(n) = self.flow.nodes.iter().find(|n| n.id == id).cloned() else {
                continue;
            };
            for (port, ctx) in self.step(&n, ctx).await {
                for e in self
                    .flow
                    .edges
                    .iter()
                    .filter(|e| e.from == n.id && e.port == port)
                {
                    queue.push_back((e.to.clone(), ctx.clone()));
                }
            }
        }
    }

    /// Does one box; says which way(s) to go next.
    async fn step(&self, n: &Node, mut ctx: Ctx) -> Vec<(&'static str, Ctx)> {
        let vars = self.vars().await;
        let f = |s: &str| fill(s, &ctx, &vars);
        match n.kind.as_str() {
            // ---------------- conditions
            "cond.first" => {
                let yes = ctx.get("first").map(|v| v == "true").unwrap_or(false);
                vec![(if yes { "yes" } else { "no" }, ctx)]
            }
            "cond.group" => {
                let want = p(n, "group").trim().to_uppercase();
                let yes = ctx
                    .get("groups")
                    .map(|g| g.split(',').any(|x| x.trim().to_uppercase() == want))
                    .unwrap_or(false);
                vec![(if yes { "yes" } else { "no" }, ctx)]
            }
            "cond.text" => {
                let want = f(p(n, "contains")).to_lowercase();
                let yes = ctx
                    .get("text")
                    .map(|t| t.to_lowercase().contains(&want))
                    .unwrap_or(false);
                vec![(if yes { "yes" } else { "no" }, ctx)]
            }
            // ---------- logic
            "cond.if" => {
                let src = fill_expr(p(n, "expr"), &ctx, &vars);
                match super::logic::truth(&src) {
                    Ok(yes) => vec![(if yes { "yes" } else { "no" }, ctx)],
                    Err(e) => {
                        self.log(format!("✖ If \"{}\": {e}", p(n, "expr")));
                        vec![("no", ctx)]
                    }
                }
            }
            "logic.switch" => {
                let v = f(p(n, "value")).trim().to_lowercase();
                let cases: Vec<String> = p(n, "cases")
                    .lines()
                    .map(|l| l.trim().to_lowercase())
                    .filter(|l| !l.is_empty())
                    .take(CASES.len())
                    .collect();
                // a case line may list several values: "rock, pedra"
                let hit = cases.iter().position(|c| {
                    c.split(',').any(|x| {
                        let x = x.trim();
                        x == v || (x.ends_with('*') && v.starts_with(x.trim_end_matches('*')))
                    })
                });
                ctx.insert("case".into(), v);
                match hit {
                    Some(i) => vec![(CASES[i], ctx)],
                    None => vec![("default", ctx)],
                }
            }
            "logic.foreach" | "logic.repeat" => {
                let items: Vec<String> = if n.kind == "logic.repeat" {
                    let times = f(p(n, "times")).trim().parse::<usize>().unwrap_or(1);
                    (1..=times.min(MAX_LOOP)).map(|i| i.to_string()).collect()
                } else {
                    super::logic::split(&f(p(n, "list")), p(n, "split"))
                };
                if items.len() > MAX_LOOP {
                    self.log(format!("⚠ only the first {MAX_LOOP} items are used"));
                }
                let name = match p(n, "name").trim() {
                    "" => "item".to_string(),
                    x => x.to_string(),
                };
                let count = items.len().min(MAX_LOOP);
                for (i, it) in items.into_iter().take(MAX_LOOP).enumerate() {
                    let mut c = ctx.clone();
                    c.insert(name.clone(), it);
                    c.insert("index".into(), i.to_string());
                    c.insert("number".into(), (i + 1).to_string());
                    c.insert("count".into(), count.to_string());
                    self.from_boxed(&n.id, "each", c).await;
                }
                ctx.insert("count".into(), count.to_string());
                vec![("done", ctx)]
            }
            "logic.stop" => vec![],
            "cond.perm" => {
                let w = self.world.lock().await;
                let uid: u32 = ctx.get("user_id").and_then(|v| v.parse().ok()).unwrap_or(0);
                let bit: u32 = p(n, "perm").trim().parse().unwrap_or(0);
                let yes = w.people.get(&uid).map(|c| bit != 0 && w.perms(c) & bit == bit).unwrap_or(false);
                drop(w);
                vec![(if yes { "yes" } else { "no" }, ctx)]
            }
            "cond.power" => {
                let w = self.world.lock().await;
                let uid: u32 = ctx.get("user_id").and_then(|v| v.parse().ok()).unwrap_or(0);
                let pw = w.people.get(&uid).map(|c| w.power(c)).unwrap_or(0);
                drop(w);
                ctx.insert("power".into(), pw.to_string());
                let yes = pw as f64 >= pn(n, "min", 50.0);
                vec![(if yes { "yes" } else { "no" }, ctx)]
            }
            "cond.sameroom" => {
                let w = self.world.lock().await;
                let uid: u32 = ctx.get("user_id").and_then(|v| v.parse().ok()).unwrap_or(0);
                let mine = w.people.get(&w.me).map(|c| c.channel_id);
                let theirs = w.people.get(&uid).map(|c| c.channel_id);
                drop(w);
                let yes = mine.is_some() && mine == theirs;
                vec![(if yes { "yes" } else { "no" }, ctx)]
            }
            "cond.cooldown" => {
                let secs = pn(n, "seconds", 10.0).max(0.0);
                let who = if p(n, "per") == "everyone" {
                    String::new()
                } else {
                    ctx.get("user_id").cloned().unwrap_or_default()
                };
                let key = format!("{}|{who}", n.id);
                let mut w = self.world.lock().await;
                let now = std::time::Instant::now();
                let left = w
                    .cooldowns
                    .get(&key)
                    .map(|t| secs - now.duration_since(*t).as_secs_f64())
                    .unwrap_or(0.0);
                if left > 0.0 {
                    drop(w);
                    ctx.insert("wait".into(), (left.ceil() as u64).to_string());
                    vec![("no", ctx)]
                } else {
                    w.cooldowns.insert(key, now);
                    if w.cooldowns.len() > 5000 {
                        w.cooldowns.retain(|_, t| now.duration_since(*t).as_secs() < 3600);
                    }
                    drop(w);
                    vec![("yes", ctx)]
                }
            }
            "cond.time" => {
                let off: i64 = std::env::var("S2M_TZ_OFFSET_MIN").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
                let t = now_secs() as i64 + off * 60;
                let mins = (t / 60).rem_euclid(1440);
                let day = ((t / 86400) + 3).rem_euclid(7) + 1; // 1 = Monday
                let hm = |s: &str| -> Option<i64> {
                    let (h, m) = s.trim().split_once(':')?;
                    Some(h.trim().parse::<i64>().ok()? * 60 + m.trim().parse::<i64>().ok()?)
                };
                let (a, b) = (hm(p(n, "from")).unwrap_or(0), hm(p(n, "to")).unwrap_or(1440));
                let in_time = if a <= b { mins >= a && mins < b } else { mins >= a || mins < b };
                let days = p(n, "days");
                let in_day = days.trim().is_empty() || days.contains(&day.to_string());
                vec![(if in_time && in_day { "yes" } else { "no" }, ctx)]
            }
            "cond.online" => {
                let who = f(p(n, "user")).trim().to_lowercase();
                let w = self.world.lock().await;
                let found = w.people.values().find(|c| c.nickname.to_lowercase() == who).map(|c| (c.id, c.channel_id));
                let room = found.and_then(|(_, r)| w.rooms.get(&r).map(|r| r.name.clone()));
                drop(w);
                if let Some(r) = room {
                    ctx.insert("their_room".into(), r);
                }
                vec![(if found.is_some() { "yes" } else { "no" }, ctx)]
            }
            "act.calc" => {
                let name = match p(n, "name").trim() {
                    "" => "result".to_string(),
                    x => x.to_string(),
                };
                let src = fill_expr(p(n, "expr"), &ctx, &vars);
                match super::logic::value(&src) {
                    Ok(v) => {
                        ctx.remove(&name);
                        self.set_local(&name, v.clone());
                        if pb(n, "keep") {
                            self.set_var(&name, v).await;
                        }
                        vec![("out", ctx)]
                    }
                    Err(e) => {
                        self.log(format!("✖ Calculate \"{}\": {e}", p(n, "expr")));
                        ctx.insert("error".into(), e);
                        vec![("fail", ctx)]
                    }
                }
            }
            "act.list" => {
                let name = match p(n, "name").trim() {
                    "" => "list".to_string(),
                    x => x.to_string(),
                };
                let cur = vars.get(&name).cloned().unwrap_or_default();
                let mut list = super::logic::split(&cur, "");
                let val = f(p(n, "value"));
                match p(n, "op") {
                    "set" => list = super::logic::split(&val, p(n, "split")),
                    "add" => list.push(val),
                    "add_unique" => {
                        if !list.iter().any(|x| x.eq_ignore_ascii_case(&val)) {
                            list.push(val)
                        }
                    }
                    "remove" => list.retain(|x| !x.eq_ignore_ascii_case(&val)),
                    "remove_at" => {
                        if let Ok(i) = val.trim().parse::<i64>() {
                            let i = if i < 0 { list.len() as i64 + i } else { i };
                            if i >= 0 && (i as usize) < list.len() {
                                list.remove(i as usize);
                            }
                        }
                    }
                    "clear" => list.clear(),
                    "shuffle" => {
                        use rand::seq::SliceRandom;
                        list.shuffle(&mut rand::thread_rng());
                    }
                    "sort" => list.sort_by_key(|a| a.to_lowercase()),
                    "reverse" => list.reverse(),
                    "pick" => {
                        use rand::seq::SliceRandom;
                        let it = list.choose(&mut rand::thread_rng()).cloned().unwrap_or_default();
                        ctx.insert("picked".into(), it);
                    }
                    _ => {}
                }
                let text = super::logic::list_text(&list);
                ctx.remove(&name);
                self.set_local(&name, text.clone());
                ctx.insert("count".into(), list.len().to_string());
                // lists are kept between runs unless "Forget after this run"
                if !pb(n, "temp") {
                    self.set_var(&name, text).await;
                }
                vec![("out", ctx)]
            }
            "act.textop" => {
                let name = match p(n, "name").trim() {
                    "" => "result".to_string(),
                    x => x.to_string(),
                };
                let src = f(p(n, "text"));
                let arg = f(p(n, "with"));
                let out = match p(n, "op") {
                    "upper" => src.to_uppercase(),
                    "lower" => src.to_lowercase(),
                    "capital" => {
                        let mut c = src.chars();
                        c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
                    }
                    "trim" => src.trim().to_string(),
                    "length" => src.chars().count().to_string(),
                    "words" => src.split_whitespace().count().to_string(),
                    "replace" => {
                        let (a, b) = arg.split_once("=>").unwrap_or((arg.as_str(), ""));
                        if a.is_empty() { src.clone() } else { src.replace(a, b) }
                    }
                    "split" => super::logic::list_text(&super::logic::split(&src, if arg.is_empty() { "" } else { &arg })),
                    "join" => super::logic::as_list(&src).join(if arg.is_empty() { ", " } else { &arg }),
                    "first" => src.chars().take(arg.trim().parse().unwrap_or(100)).collect(),
                    "number" => src.chars().filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-').collect(),
                    _ => src.clone(),
                };
                ctx.remove(&name);
                self.set_local(&name, out);
                vec![("out", ctx)]
            }
            "act.kick" | "act.move" => {
                let uid: u32 = ctx.get("user_id").and_then(|v| v.parse().ok()).unwrap_or(0);
                if uid == 0 {
                    return vec![("out", ctx)];
                }
                if n.kind == "act.kick" {
                    let reason = f(p(n, "reason"));
                    if p(n, "from") == "room" {
                        self.send(ClientMsg::KickFromRoom { client_id: uid, reason }).await;
                    } else {
                        self.send(ClientMsg::Kick { client_id: uid, reason }).await;
                    }
                } else {
                    let room = f(p(n, "room"));
                    match self.world.lock().await.room_id(&room) {
                        Some(id) => self.send(ClientMsg::Move { client_id: uid, channel_id: id }).await,
                        None => self.log(format!("✖ \"Move the person\": no room called \"{room}\"")),
                    }
                }
                vec![("out", ctx)]
            }
            "act.react" | "act.delete" => {
                let id: u64 = ctx.get("msg_id").and_then(|v| v.parse().ok()).unwrap_or(0);
                let scope = match ctx.get("scope").map(|s| s.as_str()) {
                    Some("server") => Some(ChatScope::Server),
                    Some(s) if s.starts_with("room:") => s[5..].parse().ok().map(ChatScope::Channel),
                    Some("private") => ctx.get("user_id").and_then(|v| v.parse().ok()).map(ChatScope::Private),
                    _ => None,
                };
                if let (Some(scope), true) = (scope, id != 0) {
                    if n.kind == "act.react" {
                        let emoji = match f(p(n, "emoji")).trim() {
                            "" => "👍".to_string(),
                            e => e.to_string(),
                        };
                        self.send(ClientMsg::React { scope, id, emoji }).await;
                    } else {
                        self.send(ClientMsg::DeleteMessage { scope, id }).await;
                    }
                }
                vec![("out", ctx)]
            }
            "cond.compare" => {
                let a = f(p(n, "left"));
                let b = f(p(n, "right"));
                let (na, nb) = (a.trim().parse::<f64>(), b.trim().parse::<f64>());
                let yes = match p(n, "op") {
                    "!=" => a != b,
                    ">" => matches!((na, nb), (Ok(x), Ok(y)) if x > y),
                    "<" => matches!((na, nb), (Ok(x), Ok(y)) if x < y),
                    "contains" => a.to_lowercase().contains(&b.to_lowercase()),
                    _ => a == b,
                };
                vec![(if yes { "yes" } else { "no" }, ctx)]
            }
            "cond.chance" => {
                use rand::Rng;
                let yes = rand::thread_rng().gen_range(0.0..100.0) < pn(n, "percent", 50.0);
                vec![(if yes { "yes" } else { "no" }, ctx)]
            }
            "cond.room" => {
                let want = p(n, "room").trim().to_lowercase();
                let yes = ctx
                    .get("room")
                    .map(|r| r.to_lowercase() == want)
                    .unwrap_or(false);
                vec![(if yes { "yes" } else { "no" }, ctx)]
            }
            // ---------------- actions
            "act.send" => {
                let text = f(p(n, "text"));
                if text.trim().is_empty() {
                    return vec![("out", ctx)];
                }
                let scope = match p(n, "to") {
                    "private" => ctx
                        .get("user_id")
                        .and_then(|v| v.parse().ok())
                        .map(ChatScope::Private),
                    "server" => Some(ChatScope::Server),
                    "room" => {
                        let w = self.world.lock().await;
                        w.room_id(&f(p(n, "room"))).map(ChatScope::Channel)
                    }
                    // the same place the message came from
                    _ => match ctx.get("scope").map(|s| s.as_str()) {
                        Some("server") => Some(ChatScope::Server),
                        Some("private") => ctx
                            .get("user_id")
                            .and_then(|v| v.parse().ok())
                            .map(ChatScope::Private),
                        Some(s) if s.starts_with("room:") => {
                            s[5..].parse().ok().map(ChatScope::Channel)
                        }
                        _ => ctx
                            .get("user_id")
                            .and_then(|v| v.parse().ok())
                            .map(ChatScope::Private),
                    },
                };
                match scope {
                    Some(scope) => {
                        if let ChatScope::Channel(id) = scope {
                            self.send(ClientMsg::ViewRoom { channel: Some(id) }).await;
                        }
                        self.send(ClientMsg::Chat {
                            scope,
                            text,
                            image: None,
                        })
                        .await
                    }
                    None => self.log(format!(
                        "✖ \"Send message\": nowhere to send it ({})",
                        p(n, "to")
                    )),
                }
                vec![("out", ctx)]
            }
            "act.announce" => {
                let room = f(p(n, "room"));
                if room.trim().is_empty() {
                    self.log("✖ \"Go to a room\": pick the room in the box".into());
                    return vec![("out", ctx)];
                }
                let id = self.world.lock().await.room_id(&room);
                match id {
                    Some(id) => {
                        let kind = self.world.lock().await.rooms.get(&id).map(|r| r.kind);
                        self.send(ClientMsg::ViewRoom { channel: Some(id) }).await;
                        let title = f(p(n, "title"));
                        let text = f(p(n, "text"));
                        if kind == Some(RoomKind::Info) {
                            self.send(ClientMsg::Announce {
                                channel: id,
                                title: title.chars().take(120).collect(),
                                text,
                                image: None,
                                images: vec![],
                                color: None,
                                pin: pb(n, "pin"),
                                notify: pb(n, "notify"),
                            })
                            .await;
                        } else {
                            let t = if title.is_empty() {
                                text
                            } else {
                                format!("## {title}\n{text}")
                            };
                            self.send(ClientMsg::Chat {
                                scope: ChatScope::Channel(id),
                                text: t,
                                image: None,
                            })
                            .await;
                        }
                    }
                    None => self.log(format!("✖ \"Post\": no room called \"{room}\"")),
                }
                vec![("out", ctx)]
            }
            "act.status" => {
                self.send(ClientMsg::SetStatus {
                    text: f(p(n, "text")).chars().take(60).collect(),
                })
                .await;
                vec![("out", ctx)]
            }
            "act.join" => {
                let room = f(p(n, "room"));
                if room.trim().is_empty() {
                    self.log("✖ \"Go to a room\": pick the room in the box".into());
                    return vec![("out", ctx)];
                }
                let id = self.world.lock().await.room_id(&room);
                match id {
                    Some(id) => {
                        self.send(ClientMsg::JoinChannel {
                            channel_id: id,
                            password: String::new(),
                        })
                        .await
                    }
                    None => self.log(format!("✖ \"Go to room\": no room called \"{room}\"")),
                }
                vec![("out", ctx)]
            }
            "act.play" | "act.queue" => {
                if let Some(t) = super::music::tools_missing() {
                    self.log(format!("✖ music needs {t} (the Docker image has it)"));
                    return vec![("fail", ctx)];
                }
                let src = f(p(n, "source"));
                let src = if src.trim().is_empty() {
                    ctx.get("args").cloned().unwrap_or_default()
                } else {
                    src
                };
                match super::music::songs_for(&src).await {
                    Ok(songs) => {
                        let music = self.world.lock().await.music.clone();
                        ctx.insert("song".into(), songs[0].title.clone());
                        ctx.insert("songs".into(), songs.len().to_string());
                        self.log(format!(
                            "{} {} song(s): {}",
                            if n.kind == "act.play" { "▶" } else { "＋" },
                            songs.len(),
                            songs[0].title
                        ));
                        music.add(songs, n.kind == "act.play");
                        vec![("out", ctx)]
                    }
                    Err(e) => {
                        self.log(format!("✖ music: {e}"));
                        ctx.insert("error".into(), e);
                        vec![("fail", ctx)]
                    }
                }
            }
            "act.skip" => {
                self.world.lock().await.music.skip();
                vec![("out", ctx)]
            }
            "act.stopmusic" => {
                self.world.lock().await.music.stop();
                vec![("out", ctx)]
            }
            "act.volume" => {
                let music = self.world.lock().await.music.clone();
                let v = f(p(n, "value"));
                let v = v.trim();
                let now = music.volume.load(std::sync::atomic::Ordering::SeqCst) as i64;
                let new = if let Some(d) = v.strip_prefix('+') {
                    now + d.trim().parse::<i64>().unwrap_or(0)
                } else if let Some(d) = v.strip_prefix('-') {
                    now - d.trim().parse::<i64>().unwrap_or(0)
                } else {
                    v.parse::<i64>().unwrap_or(now)
                };
                let new = new.clamp(0, 100) as u32;
                music.set_volume(new);
                ctx.insert("volume".into(), new.to_string());
                vec![("out", ctx)]
            }
            "act.repeat" => {
                let music = self.world.lock().await.music.clone();
                music
                    .repeat
                    .store(pb(n, "on"), std::sync::atomic::Ordering::SeqCst);
                vec![("out", ctx)]
            }
            "cond.playing" => {
                let music = self.world.lock().await.music.clone();
                match music.playing() {
                    Some(t) => {
                        ctx.insert("song".into(), t);
                        ctx.insert("queued".into(), music.queued().to_string());
                        vec![("yes", ctx)]
                    }
                    None => vec![("no", ctx)],
                }
            }
            "act.poke" => {
                if let Some(to) = ctx.get("user_id").and_then(|v| v.parse().ok()) {
                    self.send(ClientMsg::Poke {
                        to,
                        text: f(p(n, "text")),
                    })
                    .await;
                }
                vec![("out", ctx)]
            }
            "act.wait" => {
                let s = pn(n, "seconds", 5.0).clamp(0.0, 86400.0);
                tokio::time::sleep(Duration::from_secs_f64(s)).await;
                vec![("out", ctx)]
            }
            "act.set" => {
                let name = p(n, "name").trim().to_string();
                if !name.is_empty() {
                    let v = f(p(n, "value"));
                    let new = if p(n, "mode") == "add" {
                        let a: f64 = vars.get(&name).and_then(|x| x.parse().ok()).unwrap_or(0.0);
                        let b: f64 = v.trim().parse().unwrap_or(0.0);
                        let s = a + b;
                        if s.fract() == 0.0 {
                            format!("{}", s as i64)
                        } else {
                            s.to_string()
                        }
                    } else {
                        v
                    };
                    ctx.remove(&name);
                    self.set_local(&name, new.clone());
                    self.set_var(&name, new).await;
                }
                vec![("out", ctx)]
            }
            "act.random" => {
                use rand::seq::SliceRandom;
                let opts: Vec<String> = f(p(n, "options"))
                    .lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect();
                let pick = opts
                    .choose(&mut rand::thread_rng())
                    .cloned()
                    .unwrap_or_default();
                let name = p(n, "name").trim();
                ctx.insert(
                    if name.is_empty() {
                        "random".into()
                    } else {
                        name.into()
                    },
                    pick,
                );
                vec![("out", ctx)]
            }
            "act.log" => {
                self.log(format!("📝 {}", f(p(n, "text"))));
                vec![("out", ctx)]
            }
            "act.http" => {
                let url = f(p(n, "url"));
                let path = p(n, "path").to_string();
                let name = {
                    let s = p(n, "name").trim();
                    if s.is_empty() {
                        "result".to_string()
                    } else {
                        s.to_string()
                    }
                };
                let got = tokio::task::spawn_blocking(move || -> Result<String, String> {
                    let body = ureq::get(&url)
                        .timeout(Duration::from_secs(15))
                        .call()
                        .map_err(|e| e.to_string())?
                        .into_string()
                        .map_err(|e| e.to_string())?;
                    if path.trim().is_empty() {
                        return Ok(body.chars().take(4000).collect());
                    }
                    let v: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
                    let mut cur = &v;
                    for part in path.split('.').filter(|s| !s.is_empty()) {
                        cur = match part.parse::<usize>() {
                            Ok(i) => cur.get(i),
                            Err(_) => cur.get(part),
                        }
                        .ok_or_else(|| format!("no \"{part}\" in the answer"))?;
                    }
                    Ok(match cur {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    })
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
                match got {
                    Ok(v) => {
                        ctx.insert(name, v);
                        vec![("out", ctx)]
                    }
                    Err(e) => {
                        self.log(format!("✖ \"Get from a website\": {e}"));
                        vec![("fail", ctx)]
                    }
                }
            }
            "act.news" => {
                let source = f(p(n, "source"));
                let key = format!("_seen:{}:{}", n.id, source);
                let seen: Vec<String> = vars
                    .get(&key)
                    .map(|s| s.split('\n').map(String::from).collect())
                    .unwrap_or_default();
                let src = source.clone();
                let items = tokio::task::spawn_blocking(move || super::news::items(&src))
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()));
                match items {
                    Err(e) => {
                        self.log(format!("✖ \"News\" ({source}): {e}"));
                        vec![]
                    }
                    Ok(mut items) => {
                        let first_time = seen.is_empty();
                        items.sort_by_key(|i| i.ts);
                        let mut new: Vec<_> = items
                            .iter()
                            .filter(|i| !seen.contains(&i.id))
                            .cloned()
                            .collect();
                        if first_time {
                            // only the newest, so a room isn't flooded
                            new = new.into_iter().last().into_iter().collect();
                        }
                        let mut all = seen.clone();
                        all.extend(
                            items
                                .iter()
                                .map(|i| i.id.clone())
                                .filter(|i| !seen.contains(i)),
                        );
                        let keep = all.len().saturating_sub(300);
                        self.set_var(&key, all[keep..].join("\n")).await;
                        if !new.is_empty() {
                            self.log(format!("📰 {} new from {source}", new.len()));
                        }
                        new.into_iter()
                            .map(|i| {
                                let mut c = ctx.clone();
                                c.insert("title".into(), i.title);
                                c.insert("summary".into(), i.text);
                                c.insert("link".into(), i.link);
                                ("out", c)
                            })
                            .collect()
                    }
                }
            }
            other => {
                self.log(format!("✖ unknown box \"{other}\""));
                vec![]
            }
        }
    }
}
