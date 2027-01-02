use crate::store::{self, Community, Perms};
use rand::Rng;
use s2m_proto::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::sync::mpsc::UnboundedSender;
use tracing::info;

pub type Shared = Arc<Mutex<State>>;
type Tx = UnboundedSender<Arc<Vec<u8>>>;

#[derive(Clone, Debug)]
pub struct Config {
    pub bind: String,
    pub port: u16,
    pub name: String,
    pub welcome: String,
    pub password: String,
    pub admin_password: String,
    pub max_clients: usize,
    pub data_dir: PathBuf,
    pub description: String,
    pub tags: Vec<String>,
    pub logo: Option<PathBuf>,
    pub banner: Option<PathBuf>,
    pub relay: bool,
    /// max kbps one live may use through the relay
    pub relay_max_kbps: u32,
    pub link_previews: bool,
    /// address shown by the {ip} spacer variable
    pub public_address: String,
    /// biggest file one can upload to a file room
    pub max_file_mb: u64,
    /// all file rooms together
    pub files_quota_gb: u64,
    /// the public query lists who is online (for friends lists)
    pub public_presence: bool,
    /// a password made fresh at every start and kept in `<data>/local-admin-token`:
    /// tools running next to the server (`speak2much-server seed-demo`) log in with it
    pub local_admin: String,
}

impl Config {
    /// The admin password (S2M_ADMIN_PASSWORD) or the local tools' token.
    pub fn is_admin_password(&self, pw: &str) -> bool {
        (!self.admin_password.is_empty() && pw == self.admin_password)
            || (!self.local_admin.is_empty() && pw == self.local_admin)
    }
}

impl Config {
    pub fn from_env() -> Self {
        let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_string());
        Self {
            bind: env("S2M_BIND", "0.0.0.0"),
            port: env("S2M_PORT", "9987").parse().unwrap_or(DEFAULT_PORT),
            name: env("S2M_NAME", "SPEAK2MUCH Server"),
            welcome: env("S2M_WELCOME", "Welcome to SPEAK2MUCH!"),
            password: env("S2M_PASSWORD", ""),
            admin_password: env("S2M_ADMIN_PASSWORD", ""),
            max_clients: env("S2M_MAX_CLIENTS", "64").parse().unwrap_or(64),
            data_dir: PathBuf::from(env("S2M_DATA", "./data")),
            description: env("S2M_DESCRIPTION", "A SPEAK2MUCH community server."),
            tags: env("S2M_TAGS", "")
                .split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .take(6)
                .collect(),
            logo: std::env::var("S2M_LOGO").ok().map(PathBuf::from),
            banner: std::env::var("S2M_BANNER").ok().map(PathBuf::from),
            relay: !matches!(
                env("S2M_RELAY", "true").to_lowercase().as_str(),
                "false" | "0" | "no" | "off"
            ),
            relay_max_kbps: env("S2M_RELAY_MAX_KBPS", "4000").parse().unwrap_or(4000),
            link_previews: !matches!(
                env("S2M_LINK_PREVIEWS", "true").to_lowercase().as_str(),
                "false" | "0" | "no" | "off"
            ),
            public_address: env("S2M_PUBLIC_ADDRESS", ""),
            max_file_mb: env("S2M_MAX_FILE_MB", "200").parse().unwrap_or(200),
            files_quota_gb: env("S2M_FILES_QUOTA_GB", "10").parse().unwrap_or(10),
            public_presence: env("S2M_PUBLIC_PRESENCE", "true") != "false",
            local_admin: String::new(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct SavedChannel {
    id: u32,
    parent: Option<u32>,
    name: String,
    topic: String,
    password: String,
    order: i32,
    max_clients: u32,
    #[serde(default)]
    default: bool,
    #[serde(default)]
    kind: RoomKind,
    #[serde(default)]
    description: String,
    #[serde(default)]
    icon: String,
    #[serde(default)]
    banner: Option<String>,
    #[serde(default)]
    visible_to: Vec<u32>,
    #[serde(default)]
    rotate_secs: u16,
    #[serde(default)]
    upload_to: Vec<u32>,
    #[serde(default)]
    opts: RoomOptions,
}

struct Channel {
    info: ChannelInfo,
    password: String,
}

struct Client {
    /// encrypts this person's voice packets (both ways)
    pub voice_key: [u8; 32],
    /// last counter seen on their voice packets (replays are dropped)
    pub voice_up: AtomicU64,
    /// counter for voice packets we send them
    pub voice_down: AtomicU64,
    info: ClientInfo,
    tx: Tx,
    token: u64,
    voice_addr: Option<SocketAddr>,
    p2p_addr: Option<SocketAddr>,
    p2p_local: Vec<SocketAddr>,
    /// viewer_id -> session
    viewers: HashMap<u32, u64>,
    /// streamer_id -> session
    watching: HashMap<u32, u64>,
    pending: HashSet<u32>,
    /// control connection address (public IP:port)
    addr: SocketAddr,
    connected: Instant,
    device: Option<DeviceInfo>,
    rtt_ms: Option<u32>,
    loss_in_pct: Option<f32>,
    stats: Arc<NetCounters>,
    perms: u32,
    power: u8,
    /// text/announcement/forum room open on screen (reads its chat without being in it)
    viewing: Option<u32>,
    /// relay budget: (second, bytes in that second)
    relay_window: (u64, u64),
    /// logged in with S2M_ADMIN_PASSWORD: SUPERADMIN for this session
    admin_session: bool,
    /// the local tools (web panel, Windows manager) with the local-admin-token: a
    /// service connection nobody sees join, leave or appear in lists
    service: bool,
    pub presence_hidden: bool,
    /// friend notes sent in the current minute (start, count)
    pub friend_rate: (std::time::Instant, u32),
}

/// A link to preview, done off the lock by main.rs.
pub enum Job {
    Preview {
        scope: Option<ChatScope>,
        forum: Option<(u32, u64)>,
        id: u64,
        url: String,
    },
    /// stream a stored file to one client, piece by piece, outside the lock
    SendFile {
        tx: Tx,
        channel: u32,
        file: u64,
        name: String,
        path: PathBuf,
        total: u64,
        /// set when they cancel
        stop: Arc<std::sync::atomic::AtomicBool>,
    },
    /// a message that must wait (upload answers held back by the upload limit)
    Later {
        tx: Tx,
        frame: Arc<Vec<u8>>,
        wait: std::time::Duration,
    },
}

/// An upload in progress (key: client id, upload id).
struct Upload {
    channel: u32,
    name: String,
    total: u64,
    received: u64,
    tmp: PathBuf,
    out: std::fs::File,
}

/// Per-player traffic counters, updated from the UDP loop without `&mut`.
#[derive(Default)]
pub struct NetCounters {
    sent_pkts: AtomicU64,
    sent_bytes: AtomicU64,
    recv_pkts: AtomicU64,
    recv_bytes: AtomicU64,
    lost: AtomicU64,
    /// last voice sequence + 1 (0 = none yet)
    next_seq: AtomicU32,
    /// ms since `connected` of the last voice packet (0 = never)
    last_talk_ms: AtomicU64,
    relay_bytes: AtomicU64,
}

pub struct Asset {
    pub mime: String,
    pub data: Arc<Vec<u8>>,
}

pub struct State {
    /// the server's home page in the app (`home.json`)
    pub home: HomeLayout,
    /// where people reach our backup server (told by the backup, kept in `backup-address`)
    pub backup_addr: String,
    cfg: Config,
    assets: HashMap<String, Asset>,
    /// name, description, tags, welcome, logo, banner (env first, then server.json)
    settings: ServerSettings,
    perms: Perms,
    community: Community,
    files: store::FileStore,
    uploads: HashMap<(u32, u32), Upload>,
    /// downloads going on (client, room, file): set the flag to stop one
    downloads: HashMap<(u32, u32, u64), Arc<std::sync::atomic::AtomicBool>>,
    jobs: Vec<Job>,
    started: Instant,
    clients: HashMap<u32, Client>,
    channels: BTreeMap<u32, Channel>,
    tokens: HashMap<u64, u32>,
    default_channel: u32,
    next_client: u32,
    next_channel: u32,
    /// light links that only carry friend messages
    messengers: HashMap<u32, Messenger>,
    next_messenger: u32,
    /// audit log and invites
    admin: store::AdminLog,
}

struct Messenger {
    identity: String,
    nickname: String,
    tx: Tx,
    rate: (Instant, u32),
}

impl State {
    pub fn new(cfg: Config) -> Self {
        let _ = std::fs::create_dir_all(&cfg.data_dir);
        store::migrate_identities(&cfg.data_dir);
        let cfg_data_dir = cfg.data_dir.clone();
        let backup_addr = std::fs::read_to_string(cfg_data_dir.join("backup-address"))
            .unwrap_or_default()
            .trim()
            .to_string();
        let home: HomeLayout = store::load(&cfg_data_dir.join("home.json"));
        let mut s = Self {
            home,
            backup_addr,
            cfg,
            assets: HashMap::new(),
            settings: ServerSettings::default(),
            perms: Perms::default(),
            community: Community::new(&cfg_data_dir),
            files: store::FileStore::new(&cfg_data_dir),
            uploads: HashMap::new(),
            downloads: HashMap::new(),
            jobs: vec![],
            started: Instant::now(),
            clients: HashMap::new(),
            channels: BTreeMap::new(),
            tokens: HashMap::new(),
            messengers: HashMap::new(),
            next_messenger: MESSENGER_ID_BASE,
            admin: Default::default(),
            default_channel: 1,
            next_client: 1,
            next_channel: 1,
        };
        s.load_channels();
        s.load_uploads();
        let logo = s.load_asset(
            s.cfg.logo.clone(),
            "logo",
            &["png", "webp", "jpg", "gif"],
            1024 * 1024,
        );
        let banner = s.load_asset(
            s.cfg.banner.clone(),
            "banner",
            &["gif", "webp", "png", "jpg"],
            3 * 1024 * 1024,
        );
        s.settings = ServerSettings {
            name: s.cfg.name.clone(),
            description: s.cfg.description.clone(),
            tags: s.cfg.tags.clone(),
            welcome_message: s.cfg.welcome.clone(),
            logo,
            banner,
            max_clients: s.cfg.max_clients as u32,
            relay: s.cfg.relay,
            gate: RulesGate::default(),
        };
        // changes made in the app win over the environment
        if let Some(saved) = std::fs::read_to_string(s.settings_file())
            .ok()
            .and_then(|t| serde_json::from_str::<ServerSettings>(&t).ok())
        {
            let known =
                |h: &Option<String>| h.as_ref().map(|h| s.assets.contains_key(h)).unwrap_or(true);
            if known(&saved.logo) && known(&saved.banner) {
                s.settings = saved;
            } else {
                tracing::warn!(
                    "server.json points to a missing image; using the environment settings"
                );
            }
        }
        if s.settings.max_clients == 0 {
            s.settings.max_clients = s.cfg.max_clients as u32;
        }
        s.apply_env_changes();
        s.load_perms();
        s.admin = store::load(&s.cfg.data_dir.join("admin.json"));
        s
    }

    fn save_admin(&self) {
        store::save(&self.cfg.data_dir.join("admin.json"), &self.admin);
    }

    /// Writes down who did what (moderation, rooms, groups, settings…).
    fn audit(&mut self, by: u32, kind: AuditKind, target: &str, detail: &str) {
        let who = self
            .clients
            .get(&by)
            .map(|c| c.info.nickname.clone())
            .unwrap_or_else(|| "?".into());
        self.audit_as(who, kind, target, detail);
    }

    /// Same, done by the server itself (automatic backups).
    pub fn audit_system(&mut self, kind: AuditKind, target: &str, detail: &str) {
        self.audit_as("server".into(), kind, target, detail);
    }

    fn audit_as(&mut self, who: String, kind: AuditKind, target: &str, detail: &str) {
        self.admin.audit.push_back(AuditEntry {
            ts: store::now(),
            who,
            kind,
            target: target.chars().take(80).collect(),
            detail: detail.chars().take(160).collect(),
        });
        while self.admin.audit.len() > store::AUDIT_KEEP {
            self.admin.audit.pop_front();
        }
        self.save_admin();
    }

    fn send_bots(&self, id: u32) {
        let list = self
            .admin
            .bots
            .iter()
            .map(|b| {
                let ident = b.identity();
                BotInfo {
                    id: b.id,
                    name: b.name.clone(),
                    created: b.created,
                    by: b.by.clone(),
                    groups: self.perms.groups_of(&ident),
                    online: self.clients.values().any(|c| c.info.identity == ident),
                }
            })
            .collect();
        self.send_to(id, &ServerMsg::Bots(list));
    }

    fn kick_identity(&mut self, ident: &str, why: &str) {
        let ids: Vec<u32> = self
            .clients
            .values()
            .filter(|c| c.info.identity == ident)
            .map(|c| c.info.id)
            .collect();
        for c in ids {
            self.send_to(c, &ServerMsg::Disconnect { reason: why.into() });
            self.remove_client(c, why);
        }
    }

    /// Invites still valid, newest first (expired ones are dropped).
    fn send_invites(&mut self, id: u32) {
        let now = store::now();
        let n = self.admin.invites.len();
        self.admin.invites.retain(|i| i.valid(now));
        if n != self.admin.invites.len() {
            self.save_admin();
        }
        let mut list = self.admin.invites.clone();
        list.reverse();
        let a = self.public_addr();
        for i in &mut list {
            i.address = a.clone();
        }
        self.send_to(id, &ServerMsg::Invites(list));
    }

    /// S2M_PUBLIC_ADDRESS with the port (empty when not set).
    fn public_addr(&self) -> String {
        let a = self.cfg.public_address.trim();
        if a.is_empty() || a.contains(char::is_whitespace) {
            return String::new();
        }
        let has_port = a
            .rsplit_once(':')
            .map(|(h, p)| !h.contains(':') && p.parse::<u16>().is_ok())
            .unwrap_or(false)
            || (a.starts_with('[') && a.contains("]:"));
        if has_port {
            a.to_string()
        } else {
            format!("{a}:{}", self.cfg.port)
        }
    }

    fn nick(&self, id: u32) -> String {
        self.clients
            .get(&id)
            .map(|c| c.info.nickname.clone())
            .unwrap_or_default()
    }
    fn room_name(&self, ch: u32) -> String {
        self.channels
            .get(&ch)
            .map(|c| c.info.name.clone())
            .unwrap_or_default()
    }

    fn perms_file(&self) -> PathBuf {
        self.cfg.data_dir.join("perms.json")
    }

    fn load_perms(&mut self) {
        self.perms = store::load(&self.perms_file());
        let fresh = self.perms.groups.is_empty();
        if fresh {
            self.perms.version = store::PERMS_VERSION;
        }
        self.perms.migrate();
        // built-in groups always exist; SUPERADMIN always has every permission
        for g in store::default_groups() {
            match self.perms.groups.iter_mut().find(|x| x.id == g.id) {
                Some(x) => {
                    x.builtin = true;
                    if x.id == GROUP_SUPERADMIN {
                        x.perms = PERM_ALL;
                        x.power = 100;
                    }
                }
                None => self.perms.groups.push(g),
            }
        }
        if self.perms.has_superadmin() && self.perms.owner.is_none() {
            tracing::info!(
                "No owner yet. To become the owner (above every SUPERADMIN), run `speak2much-server privilege-key` and use the key in the app."
            );
        }
        if !self.perms.has_superadmin() {
            let key = self
                .perms
                .privilege_key
                .get_or_insert_with(store::new_privilege_key)
                .clone();
            tracing::warn!("==============================================================");
            tracing::warn!(" No SUPERADMIN yet. Privilege key (use once in the app:");
            tracing::warn!(" click the server name > Use privilege key):");
            tracing::warn!("     {key}");
            tracing::warn!("==============================================================");
        }
        self.save_perms();
    }

    fn save_perms(&self) {
        store::save(&self.perms_file(), &self.perms);
    }

    // ------------------------------------------------------------ permissions
    fn perm(&self, id: u32, flag: u32) -> bool {
        self.clients
            .get(&id)
            .map(|c| c.perms & flag != 0)
            .unwrap_or(false)
    }

    fn power(&self, id: u32) -> u8 {
        self.clients.get(&id).map(|c| c.power).unwrap_or(0)
    }

    /// `a` may act on `b` (kick, move, ban, change groups): strictly more power
    fn outranks(&self, a: u32, b: u32) -> bool {
        self.power(a) > self.power(b)
    }

    /// Still has to accept the rules (rules gate on, in NEWCOMER).
    fn gated(&self, c: &Client) -> bool {
        self.settings.gate.enabled
            && c.info.groups.contains(&GROUP_NEWCOMER)
            && c.perms & PERM_ROOM_VISIBILITY == 0
    }

    /// Rooms a gated person may use: the rules room and the lobby.
    fn gate_open(&self, ch: &ChannelInfo) -> bool {
        Some(ch.id) == self.settings.gate.room || ch.id == self.default_channel
    }

    /// May use the room (open it, join it, read it).
    fn can_see(&self, c: &Client, ch: &ChannelInfo) -> bool {
        let groups_ok = ch.visible_to.is_empty()
            || c.perms & PERM_ROOM_VISIBILITY != 0
            || ch.visible_to.iter().any(|g| c.info.groups.contains(g));
        groups_ok && (!self.gated(c) || self.gate_open(ch))
    }

    /// Sees the room in the list (with the gate in "blur" style: everything, locked).
    fn can_list(&self, c: &Client, ch: &ChannelInfo) -> bool {
        if self.gated(c) && self.settings.gate.style == GateStyle::Blur {
            return ch.visible_to.is_empty()
                || ch.visible_to.iter().any(|g| c.info.groups.contains(g))
                || self.gate_open(ch);
        }
        self.can_see(c, ch)
    }

    fn visible_channels(&self, id: u32) -> Vec<ChannelInfo> {
        let Some(c) = self.clients.get(&id) else {
            return vec![];
        };
        self.channels
            .values()
            .filter(|ch| self.can_list(c, &ch.info))
            .map(|ch| ch.info.clone())
            .collect()
    }

    /// Sends a room's new state: added/updated for those who see it, removed for the others.
    fn broadcast_room(&self, channel: u32, added: bool) {
        let Some(ch) = self.channels.get(&channel) else {
            return;
        };
        let show = Arc::new(encode(&if added {
            ServerMsg::ChannelAdded(ch.info.clone())
        } else {
            ServerMsg::ChannelUpdated(ch.info.clone())
        }));
        let hide = Arc::new(encode(&ServerMsg::ChannelRemoved { id: channel }));
        for c in self.clients.values() {
            let _ = c.tx.send(if self.can_list(c, &ch.info) {
                show.clone()
            } else {
                hide.clone()
            });
        }
    }

    /// Recomputes groups, power and permissions of an online client and tells everyone.
    fn refresh_client(&mut self, id: u32) {
        let Some(c) = self.clients.get(&id) else {
            return;
        };
        let mut groups = self.perms.groups_of(&c.info.identity);
        if c.admin_session && !groups.contains(&GROUP_SUPERADMIN) {
            groups.insert(0, GROUP_SUPERADMIN);
        }
        let owner = self.perms.owner.as_deref() == Some(c.info.identity.as_str());
        let power = self.perms.power_for(&c.info.identity, &groups);
        let perms = self.perms.perms_of(&groups);
        let c = self.clients.get_mut(&id).unwrap();
        let changed = c.info.groups != groups || c.perms != perms || c.info.owner != owner;
        c.info.groups = groups;
        c.info.owner = owner;
        c.power = power;
        c.perms = perms;
        c.info.is_admin = power >= 80;
        if changed {
            self.update_client(id);
            let list = self.visible_channels(id);
            self.send_to(id, &ServerMsg::Channels(list));
        }
    }

    fn settings_file(&self) -> PathBuf {
        self.cfg.data_dir.join("server.json")
    }

    /// The app and the environment (docker-compose, the web panel, the Windows window)
    /// can both change the name, card, welcome, slots and relay. The last change wins:
    /// a value that changed in the environment since the last start replaces what the
    /// app saved; one that didn't change leaves the app's choice alone.
    fn apply_env_changes(&mut self) {
        // a backup keeps exactly what it copied from the main server
        if std::env::var("S2M_MIRROR_OF").map(|v| !v.trim().is_empty()).unwrap_or(false) {
            return;
        }
        let file = self.cfg.data_dir.join("env-applied.json");
        let now: BTreeMap<String, String> = [
            ("name", self.cfg.name.clone()),
            ("description", self.cfg.description.clone()),
            ("tags", self.cfg.tags.join(",")),
            ("welcome", self.cfg.welcome.clone()),
            ("max_clients", self.cfg.max_clients.to_string()),
            ("relay", self.cfg.relay.to_string()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        let before: Option<BTreeMap<String, String>> = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok());
        // the first time there is no record: a value someone set on purpose (not the
        // default) that differs from the app's counts as a change
        let defaults: BTreeMap<&str, String> = [
            ("name", "SPEAK2MUCH Server".to_string()),
            ("description", "A SPEAK2MUCH community server.".to_string()),
            ("tags", String::new()),
            ("welcome", "Welcome to SPEAK2MUCH!".to_string()),
            ("max_clients", "64".to_string()),
            ("relay", "true".to_string()),
        ]
        .into_iter()
        .collect();
        let changed = |k: &str| match &before {
            Some(b) => b.get(k) != now.get(k),
            None => now.get(k) != defaults.get(k),
        };
        let mut any = false;
        if changed("name") && self.settings.name != self.cfg.name {
            self.settings.name = self.cfg.name.clone();
            any = true;
        }
        if changed("description") && self.settings.description != self.cfg.description {
            self.settings.description = self.cfg.description.clone();
            any = true;
        }
        if changed("tags") && self.settings.tags != self.cfg.tags {
            self.settings.tags = self.cfg.tags.clone();
            any = true;
        }
        if changed("welcome") && self.settings.welcome_message != self.cfg.welcome {
            self.settings.welcome_message = self.cfg.welcome.clone();
            any = true;
        }
        if changed("max_clients") && self.settings.max_clients != self.cfg.max_clients as u32 {
            self.settings.max_clients = self.cfg.max_clients as u32;
            any = true;
        }
        if changed("relay") && self.settings.relay != self.cfg.relay {
            self.settings.relay = self.cfg.relay;
            any = true;
        }
        // written even when nothing changed: a backup server copies this file, and
        // without it would come up with its own name and card
        if any || !self.settings_file().exists() {
            if any {
                tracing::info!("settings changed outside the app (name, card, slots…): applied");
            }
            if let Ok(j) = serde_json::to_string_pretty(&self.settings) {
                let _ = std::fs::write(self.settings_file(), j);
            }
        }
        if let Ok(j) = serde_json::to_string_pretty(&now) {
            let _ = std::fs::write(file, j);
        }
    }

    fn uploads_dir(&self) -> PathBuf {
        self.cfg.data_dir.join("assets")
    }

    /// Images uploaded from the app, stored as `<data>/assets/<hash>`.
    fn load_uploads(&mut self) {
        let Ok(rd) = std::fs::read_dir(self.uploads_dir()) else {
            return;
        };
        for e in rd.flatten() {
            let Ok(data) = std::fs::read(e.path()) else {
                continue;
            };
            let Some(mime) = image_mime(&data) else {
                continue;
            };
            let hash = content_hash(&data);
            self.assets.insert(
                hash,
                Asset {
                    mime: mime.into(),
                    data: Arc::new(data),
                },
            );
        }
    }

    /// Validates and keeps an uploaded image. Avatars stay in memory only.
    fn store_asset(
        &mut self,
        purpose: AssetPurpose,
        data: Vec<u8>,
    ) -> Result<String, &'static str> {
        if data.len() > purpose.max_bytes() {
            return Err("Image is too large");
        }
        let mime = image_mime(&data).ok_or("Unsupported image (use PNG, JPEG, GIF or WebP)")?;
        let hash = content_hash(&data);
        if purpose != AssetPurpose::Avatar && !self.assets.contains_key(&hash) {
            let dir = self.uploads_dir();
            let _ = std::fs::create_dir_all(&dir);
            if let Err(e) = std::fs::write(dir.join(&hash), &data) {
                tracing::warn!("could not save upload: {e}");
            }
        }
        self.assets.insert(
            hash.clone(),
            Asset {
                mime: mime.into(),
                data: Arc::new(data),
            },
        );
        Ok(hash)
    }

    /// Loads an image from an explicit path or from `<data>/<stem>.<ext>`.
    fn load_asset(
        &mut self,
        explicit: Option<PathBuf>,
        stem: &str,
        exts: &[&str],
        max: usize,
    ) -> Option<String> {
        let path = explicit.or_else(|| {
            exts.iter()
                .map(|e| self.cfg.data_dir.join(format!("{stem}.{e}")))
                .find(|p| p.exists())
        })?;
        let data = match std::fs::read(&path) {
            Ok(d) => d,
            Err(e) => {
                tracing::warn!("could not read {}: {e}", path.display());
                return None;
            }
        };
        if data.len() > max {
            tracing::warn!(
                "{} is larger than {} KB, ignoring it",
                path.display(),
                max / 1024
            );
            return None;
        }
        let mime = match path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_lowercase())
            .as_deref()
        {
            Some("gif") => "image/gif",
            Some("webp") => "image/webp",
            Some("jpg") | Some("jpeg") => "image/jpeg",
            _ => "image/png",
        };
        let hash = content_hash(&data);
        info!("{stem}: {} ({} KB)", path.display(), data.len() / 1024);
        self.assets.insert(
            hash.clone(),
            Asset {
                mime: mime.into(),
                data: Arc::new(data),
            },
        );
        Some(hash)
    }

    pub fn asset(&self, hash: &str) -> Option<(String, Arc<Vec<u8>>)> {
        self.assets
            .get(hash)
            .map(|a| (a.mime.clone(), a.data.clone()))
    }

    pub fn query(&self) -> ServerQuery {
        ServerQuery {
            name: self.settings.name.clone(),
            description: self.settings.description.clone(),
            tags: self.settings.tags.clone(),
            online: self.clients.values().filter(|c| !c.service).count() as u32,
            max: self.settings.max_clients,
            has_password: !self.cfg.password.is_empty(),
            logo: self.settings.logo.clone(),
            banner: self.settings.banner.clone(),
            version: env!("CARGO_PKG_VERSION").into(),
            protocol: PROTOCOL_VERSION,
            relay: self.settings.relay,
            people: self.presence(),
        }
    }

    /// Who is online, for friends lists on other people's home screens.
    fn presence(&self) -> Vec<Presence> {
        if !self.cfg.public_presence {
            return vec![];
        }
        let mut v: Vec<Presence> = self
            .clients
            .values()
            .filter(|c| !c.presence_hidden)
            .map(|c| {
                let room = self
                    .channels
                    .get(&c.info.channel_id)
                    .filter(|ch| ch.info.visible_to.is_empty() && !self.settings.gate.enabled)
                    .map(|ch| ch.info.shown().to_string());
                Presence {
                    id: c.info.identity.chars().take(PRESENCE_ID_LEN).collect(),
                    name: c.info.nickname.clone(),
                    room,
                    game: c.info.game.clone(),
                }
            })
            .collect();
        v.truncate(100);
        v
    }

    /// Where to forward a relayed P2P packet: the other side of `session`.
    pub fn relay_target(
        &mut self,
        token: u64,
        from: SocketAddr,
        session: u64,
        len: usize,
    ) -> Option<SocketAddr> {
        if !self.settings.relay {
            return None;
        }
        let id = *self.tokens.get(&token)?;
        let max = self.cfg.relay_max_kbps as u64 * 1000 / 8;
        let me = self.clients.get_mut(&id)?;
        me.p2p_addr = Some(from); // follow NAT rebinding
                                  // per-second budget so one live can't eat the server's upload
        let sec = me.connected.elapsed().as_secs();
        if me.relay_window.0 != sec {
            me.relay_window = (sec, 0);
        }
        me.relay_window.1 += len as u64;
        if max > 0 && me.relay_window.1 > max {
            return None;
        }
        me.stats
            .relay_bytes
            .fetch_add(len as u64, Ordering::Relaxed);
        let other = me
            .viewers
            .iter()
            .find(|(_, s)| **s == session)
            .map(|(v, _)| *v)
            .or_else(|| {
                me.watching
                    .iter()
                    .find(|(_, s)| **s == session)
                    .map(|(st, _)| *st)
            })?;
        self.clients.get(&other)?.p2p_addr
    }

    fn channels_file(&self) -> PathBuf {
        self.cfg.data_dir.join("channels.json")
    }

    fn load_channels(&mut self) {
        let saved: Vec<SavedChannel> = std::fs::read_to_string(self.channels_file())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if saved.is_empty() {
            for (i, (name, topic)) in [
                ("Lobby", "Default channel"),
                ("[cspacer]GAMING", ""),
                ("Gaming", "Games and streams"),
                ("Meeting", "Work talk"),
                ("[cspacer]AFK", ""),
                ("AFK", "Away from keyboard"),
            ]
            .iter()
            .enumerate()
            {
                let id = self.alloc_channel();
                self.channels.insert(
                    id,
                    Channel {
                        info: ChannelInfo {
                            id,
                            parent: None,
                            name: name.to_string(),
                            topic: topic.to_string(),
                            has_password: false,
                            permanent: true,
                            order: i as i32,
                            max_clients: 0,
                            kind: RoomKind::Voice,
                            description: String::new(),
                            icon: String::new(),
                            banner: None,
                            visible_to: vec![],
                            rotate_secs: 0,
                            display: String::new(),
                            upload_to: vec![],
                            opts: RoomOptions::default(),
                        },
                        password: String::new(),
                    },
                );
            }
            self.default_channel = 1;
            self.save_channels();
            return;
        }
        let mut default = None;
        for c in saved {
            self.next_channel = self.next_channel.max(c.id + 1);
            if c.default {
                default = Some(c.id);
            }
            self.channels.insert(
                c.id,
                Channel {
                    info: ChannelInfo {
                        id: c.id,
                        parent: c.parent,
                        name: c.name,
                        topic: c.topic,
                        has_password: !c.password.is_empty(),
                        permanent: true,
                        order: c.order,
                        max_clients: c.max_clients,
                        kind: c.kind,
                        description: c.description,
                        icon: c.icon,
                        banner: c.banner,
                        visible_to: c.visible_to,
                        rotate_secs: c.rotate_secs,
                        display: String::new(),
                        upload_to: c.upload_to,
                        opts: c.opts,
                    },
                    password: c.password,
                },
            );
        }
        self.default_channel = default.unwrap_or_else(|| *self.channels.keys().next().unwrap());
    }

    fn save_channels(&self) {
        let list: Vec<SavedChannel> = self
            .channels
            .values()
            .filter(|c| c.info.permanent)
            .map(|c| SavedChannel {
                id: c.info.id,
                parent: c.info.parent,
                name: c.info.name.clone(),
                topic: c.info.topic.clone(),
                password: c.password.clone(),
                order: c.info.order,
                max_clients: c.info.max_clients,
                default: c.info.id == self.default_channel,
                kind: c.info.kind,
                description: c.info.description.clone(),
                icon: c.info.icon.clone(),
                banner: c.info.banner.clone(),
                visible_to: c.info.visible_to.clone(),
                rotate_secs: c.info.rotate_secs,
                upload_to: c.info.upload_to.clone(),
                opts: c.info.opts.clone(),
            })
            .collect();
        let _ = std::fs::create_dir_all(&self.cfg.data_dir);
        if let Err(e) = std::fs::write(
            self.channels_file(),
            serde_json::to_string_pretty(&list).unwrap(),
        ) {
            tracing::warn!("could not save channels: {e}");
        }
    }

    fn alloc_channel(&mut self) -> u32 {
        let id = self.next_channel;
        self.next_channel += 1;
        id
    }

    // ------------------------------------------------------------ envio
    /// Who is sending a friend note/message (client or messenger link), rate limited.
    fn friend_sender(&mut self, id: u32) -> Option<(String, String)> {
        let (rate, who) = if let Some(c) = self.clients.get_mut(&id) {
            (
                &mut c.friend_rate,
                (c.info.identity.clone(), c.info.nickname.clone()),
            )
        } else if let Some(m) = self.messengers.get_mut(&id) {
            (&mut m.rate, (m.identity.clone(), m.nickname.clone()))
        } else {
            return None;
        };
        if rate.0.elapsed() > std::time::Duration::from_secs(60) {
            *rate = (Instant::now(), 0);
        }
        rate.1 += 1;
        // generous for chatting, still stops floods
        (rate.1 <= 120).then_some(who)
    }

    /// Hand a friend note/message to whoever here (client or link) has that friend ID.
    fn friend_forward(&self, to_code: &str, msg: &ServerMsg) {
        let f = Arc::new(encode(msg));
        for c in self.clients.values() {
            if friend_code(&c.info.identity) == to_code {
                let _ = c.tx.send(f.clone());
            }
        }
        for m in self.messengers.values() {
            if friend_code(&m.identity) == to_code {
                let _ = m.tx.send(f.clone());
            }
        }
    }

    /// A messenger link: same checks as joining (version, password, bans), nothing else.
    pub fn admit_messenger(
        &mut self,
        version: u32,
        identity: &str,
        nickname: &str,
        server_password: &str,
        tx: Tx,
        addr: SocketAddr,
    ) -> Result<u32, String> {
        if version < MIN_PROTOCOL {
            return Err("Your SPEAK2MUCH is too old for this server. Please update the app.".into());
        }
        if !self.cfg.password.is_empty() && server_password != self.cfg.password {
            return Err("Wrong server password".into());
        }
        let identity: String = identity.chars().take(128).collect();
        if identity.is_empty()
            || self
                .perms
                .ban_for(&identity, &addr.ip().to_string())
                .is_some()
        {
            return Err("Not allowed".into());
        }
        if self.messengers.len() >= 1000 {
            return Err("Too many links".into());
        }
        let id = self.next_messenger;
        self.next_messenger = self.next_messenger.wrapping_add(1).max(MESSENGER_ID_BASE);
        let _ = tx.send(Arc::new(encode(&ServerMsg::MessengerReady)));
        self.messengers.insert(
            id,
            Messenger {
                identity,
                nickname: sanitize(nickname, MAX_NICK),
                tx,
                rate: (Instant::now(), 0),
            },
        );
        Ok(id)
    }

    /// Messages on a messenger link: only friend traffic and pings.
    pub fn handle_messenger(&mut self, id: u32, msg: ClientMsg) {
        match msg {
            ClientMsg::Ping { t } => {
                if let Some(m) = self.messengers.get(&id) {
                    let _ = m.tx.send(Arc::new(encode(&ServerMsg::Pong { t })));
                }
            }
            ClientMsg::Friend { to_code, note } => {
                if let Some((from_identity, from_name)) = self.friend_sender(id) {
                    self.friend_forward(
                        &to_code,
                        &ServerMsg::Friend {
                            from_identity,
                            from_name,
                            note,
                        },
                    );
                }
            }
            ClientMsg::FriendChat {
                to_code,
                text,
                poke,
            } => {
                if let Some((from_identity, from_name)) = self.friend_sender(id) {
                    let text: String = text.trim().chars().take(MAX_CHAT).collect();
                    if !text.is_empty() || poke {
                        self.friend_forward(
                            &to_code,
                            &ServerMsg::FriendChat {
                                from_identity,
                                from_name,
                                text,
                                poke,
                            },
                        );
                    }
                }
            }
            _ => {}
        }
    }

    pub fn remove_messenger(&mut self, id: u32) {
        self.messengers.remove(&id);
    }

    /// Tell everyone connected (people and friend links), e.g. before reloading.
    pub fn tell_all(&self, msg: &ServerMsg) {
        let f = Arc::new(encode(msg));
        for c in self.clients.values() {
            let _ = c.tx.send(f.clone());
        }
        for m in self.messengers.values() {
            let _ = m.tx.send(f.clone());
        }
    }

    fn send_to(&self, id: u32, msg: &ServerMsg) {
        if let Some(c) = self.clients.get(&id) {
            let _ = c.tx.send(Arc::new(encode(msg)));
        }
    }
    fn broadcast(&self, msg: &ServerMsg) {
        let f = Arc::new(encode(msg));
        for c in self.clients.values() {
            let _ = c.tx.send(f.clone());
        }
    }
    /// true when `node` is `root` or sits somewhere below it
    fn is_descendant(&self, node: u32, root: u32) -> bool {
        let mut cur = Some(node);
        let mut guard = 0;
        while let Some(c) = cur {
            if c == root {
                return true;
            }
            cur = self.channels.get(&c).and_then(|x| x.info.parent);
            guard += 1;
            if guard > 256 {
                return true;
            }
        }
        false
    }

    fn err(&self, id: u32, m: &str) {
        self.send_to(
            id,
            &ServerMsg::Error {
                message: m.to_string(),
            },
        );
    }
    fn update_client(&self, id: u32) {
        if let Some(c) = self.clients.get(&id) {
            if c.service {
                // only it learns its own changes
                self.send_to(id, &ServerMsg::ClientUpdated(c.info.clone()));
                return;
            }
            self.broadcast(&ServerMsg::ClientUpdated(c.info.clone()));
        }
    }

    // ------------------------------------------------------------ entrada
    pub fn admit(
        &mut self,
        version: u32,
        nickname: &str,
        identity: &str,
        server_password: &str,
        admin_password: &str,
        tx: Tx,
        addr: SocketAddr,
    ) -> Result<u32, String> {
        self.admit_inner(
            version,
            nickname,
            identity,
            server_password,
            admin_password,
            tx,
            addr,
            false,
        )
    }

    /// A bot that showed a valid token.
    pub fn admit_bot(&mut self, bot: u32, tx: Tx, addr: SocketAddr) -> Result<u32, String> {
        let Some(b) = self.admin.bots.iter().find(|b| b.id == bot).cloned() else {
            return Err("This bot was removed".into());
        };
        let ident = b.identity();
        if self.clients.values().any(|c| c.info.identity == ident) {
            return Err("This bot is already connected".into());
        }
        self.admit_inner(PROTOCOL_VERSION, &b.name, &ident, "", "", tx, addr, true)
    }

    /// Which bot a token belongs to.
    pub fn bot_for_token(&self, token: &str) -> Option<u32> {
        let h = secure::digest_hex(token.trim());
        self.admin
            .bots
            .iter()
            .find(|b| b.token_hash == h)
            .map(|b| b.id)
    }

    /// A bot's sound (an Opus packet of 20 ms) to everyone in its room.
    pub fn bot_voice(&self, id: u32, seq: u16, opus: &[u8], out: &mut Vec<(SocketAddr, Vec<u8>)>) {
        let Some(me) = self.clients.get(&id) else {
            return;
        };
        if !me.info.bot || me.info.input_muted || opus.is_empty() || opus.len() > 1275 {
            return;
        }
        let mut plain = Vec::with_capacity(3 + opus.len());
        plain.extend_from_slice(&seq.to_le_bytes());
        plain.push(0);
        plain.extend_from_slice(opus);
        me.stats.last_talk_ms.store(
            me.connected.elapsed().as_millis().max(1) as u64,
            Ordering::Relaxed,
        );
        self.fan_out(id, me.info.channel_id, &plain, out);
    }

    #[allow(clippy::too_many_arguments)]
    fn admit_inner(
        &mut self,
        version: u32,
        nickname: &str,
        identity: &str,
        server_password: &str,
        admin_password: &str,
        tx: Tx,
        addr: SocketAddr,
        bot: bool,
    ) -> Result<u32, String> {
        // from protocol 24 on, older and newer apps both work: each side skips what
        // it doesn't know
        if version < MIN_PROTOCOL {
            return Err(
                "Your SPEAK2MUCH is too old for this server. Please update the app.".into(),
            );
        }
        // an invite link lets people in without the password, maybe into a room and a group
        let mut invite: Option<InviteInfo> = None;
        if bot {
            // bots come in with their token, checked before this
        } else if let Some(code) = server_password.strip_prefix(INVITE_PREFIX) {
            let now = store::now();
            match self.admin.invites.iter().find(|i| i.code == code.trim()) {
                Some(i) if i.valid(now) => invite = Some(i.clone()),
                _ => {
                    return Err(
                        "This invite link doesn't work any more (expired, used up or removed)"
                            .into(),
                    )
                }
            }
        } else if !self.cfg.password.is_empty()
            && server_password != self.cfg.password
            && !self
                .perms
                .members
                .get(identity)
                .map(|m| m.invited)
                .unwrap_or(false)
        {
            return Err("Wrong server password".into());
        }
        let identity: String = identity.chars().take(128).collect();
        let ip = addr.ip().to_string();
        if let Some(b) = self.perms.ban_for(&identity, &ip) {
            let until = match b.until {
                Some(u) => format!(
                    " for {} more minutes",
                    (u.saturating_sub(store::now()) + 59) / 60
                ),
                None => String::new(),
            };
            let why = if b.reason.is_empty() {
                String::new()
            } else {
                format!(": {}", b.reason)
            };
            return Err(format!("You are banned from this server{until}{why}"));
        }
        let admin_session = self.cfg.is_admin_password(admin_password);
        let service =
            !self.cfg.local_admin.is_empty() && admin_password == self.cfg.local_admin;
        if !bot && self.clients.len() >= self.settings.max_clients as usize && !admin_session {
            return Err("Server is full".into());
        }
        let nick = self.unique_nick(&sanitize(nickname, MAX_NICK), None);
        if nick.is_empty() {
            return Err("Invalid nickname".into());
        }
        let id = self.next_client;
        self.next_client += 1;
        let mut token: u64 = rand::thread_rng().gen();
        while self.tokens.contains_key(&token) {
            token = rand::thread_rng().gen();
        }
        let info = ClientInfo {
            id,
            nickname: nick,
            identity: identity.clone(),
            channel_id: self.default_channel,
            input_muted: false,
            output_muted: false,
            away: false,
            away_message: String::new(),
            is_admin: false,
            stream: None,
            avatar: None,
            groups: vec![],
            game: String::new(),
            member_since: 0,
            rtt_ms: 0,
            loss_permille: 0,
            status: String::new(),
            bot,
            owner: false,
        };
        // remember who came, under which name
        let t = store::now();
        let gate_on = self.settings.gate.enabled;
        let m = self.perms.members.entry(identity.clone()).or_default();
        let newcomer = m.first_seen == 0;
        if m.first_seen == 0 {
            m.first_seen = t;
            if gate_on {
                m.groups = vec![GROUP_NEWCOMER];
            }
        }
        m.last_seen = t;
        m.nickname = info.nickname.clone();
        m.last_ip = ip;
        let mut info = info;
        if let Some(inv) = &invite {
            m.invited = true;
            // the invite's group, for people who don't have it yet
            if let Some(g) = inv.group {
                if !m.groups.contains(&g) {
                    m.groups
                        .retain(|x| *x != GROUP_USER && *x != GROUP_NEWCOMER);
                    m.groups.push(g);
                }
            }
            if let Some(i) = self.admin.invites.iter_mut().find(|i| i.code == inv.code) {
                i.uses += 1;
            }
            // start in the invite's room when it's an open voice room
            if let Some(r) = inv.room.and_then(|r| self.channels.get(&r)) {
                if !r.info.kind.is_text() && !r.info.opts.no_entry && r.password.is_empty() {
                    info.channel_id = r.info.id;
                }
            }
        }
        self.save_perms();
        if let Some(inv) = &invite {
            let (nick, code, by) = (info.nickname.clone(), inv.code.clone(), inv.by.clone());
            self.audit_as(nick, AuditKind::JoinedByInvite, &code, &by);
        }
        self.tokens.insert(token, id);
        self.clients.insert(
            id,
            Client {
                info: info.clone(),
                tx,
                token,
                voice_addr: None,
                p2p_addr: None,
                p2p_local: vec![],
                viewers: HashMap::new(),
                watching: HashMap::new(),
                pending: HashSet::new(),
                addr,
                connected: Instant::now(),
                device: None,
                rtt_ms: None,
                loss_in_pct: None,
                stats: Arc::default(),
                perms: 0,
                power: 0,
                viewing: None,
                relay_window: (0, 0),
                admin_session,
                service,
                presence_hidden: false,
                friend_rate: (std::time::Instant::now(), 0),
                voice_key: secure::random_key(),
                voice_up: AtomicU64::new(0),
                voice_down: AtomicU64::new(0),
            },
        );
        // groups, power and permissions (quietly: nobody knows this client yet)
        {
            let mut groups = self.perms.groups_of(&identity);
            if admin_session && !groups.contains(&GROUP_SUPERADMIN) {
                groups.insert(0, GROUP_SUPERADMIN);
            }
            let power = self.perms.power_for(&identity, &groups);
            let perms = self.perms.perms_of(&groups);
            let owner = self.perms.owner.as_deref() == Some(identity.as_str());
            let since = self
                .perms
                .members
                .get(&identity)
                .map(|m| m.first_seen)
                .unwrap_or(0);
            let c = self.clients.get_mut(&id).unwrap();
            c.info.member_since = since;
            c.info.owner = owner;
            c.info.groups = groups;
            c.power = power;
            c.perms = perms;
            c.info.is_admin = power >= 80;
        }
        let info = self.clients[&id].info.clone();
        let is_admin = info.is_admin;
        let welcome = ServerMsg::Welcome {
            client_id: id,
            udp_token: token,
            info: self.query(),
            server_name: self.settings.name.clone(),
            welcome_message: self.settings.welcome_message.clone(),
            settings: self.settings.clone(),
            is_admin,
            default_channel: self.default_channel,
            groups: self.perms.groups.clone(),
            channels: self.visible_channels(id),
            clients: self
                .clients
                .iter()
                .filter(|(cid, c)| !c.service || **cid == id)
                .map(|(_, c)| c.info.clone())
                .collect(),
        };
        self.send_to(id, &welcome);
        // the voice key comes right after the welcome (apps and tests count on it)
        let key = self.clients[&id].voice_key;
        self.send_to(id, &ServerMsg::VoiceKey { key });
        self.send_to(id, &ServerMsg::Home(self.home.clone()));
        let previews = self.previews_for(id);
        self.send_to(id, &ServerMsg::Previews(previews));
        // the very first visit: the welcome page, if the server has one
        if newcomer && !bot {
            if let Some(p) = self.home.welcome_page {
                let me = &self.clients[&id];
                if self
                    .channels
                    .get(&p)
                    .map(|c| self.can_see(me, &c.info))
                    .unwrap_or(false)
                {
                    self.send_to(id, &ServerMsg::OpenPage { channel: p });
                }
            }
        }
        if !self.backup_addr.is_empty() {
            self.send_to(
                id,
                &ServerMsg::BackupAddress {
                    addr: self.backup_addr.clone(),
                },
            );
        }
        self.send_to(
            id,
            &ServerMsg::History {
                scope: ChatScope::Server,
                messages: self.community.history(ChatScope::Server),
            },
        );
        let def = self.clients[&id].info.channel_id;
        self.send_to(
            id,
            &ServerMsg::History {
                scope: ChatScope::Channel(def),
                messages: self.community.history(ChatScope::Channel(def)),
            },
        );
        if !self.clients[&id].service {
            let joined = ServerMsg::ClientJoined(info);
            let f = Arc::new(encode(&joined));
            for (cid, c) in &self.clients {
                if *cid != id {
                    let _ = c.tx.send(f.clone());
                }
            }
        }
        Ok(id)
    }

    /// The backup told us where people reach it: remember it and tell everyone.
    pub fn set_backup_addr(&mut self, addr: &str) {
        let addr = addr.trim();
        if addr == self.backup_addr {
            return;
        }
        self.backup_addr = addr.to_string();
        let _ = std::fs::write(self.cfg.data_dir.join("backup-address"), addr);
        tracing::info!("backup server reachable at '{addr}' (sent to the apps)");
        self.broadcast(&ServerMsg::BackupAddress {
            addr: addr.to_string(),
        });
    }

    fn unique_nick(&self, base: &str, except: Option<u32>) -> String {
        let taken = |n: &str| {
            self.clients
                .values()
                .any(|c| Some(c.info.id) != except && c.info.nickname.eq_ignore_ascii_case(n))
        };
        if !taken(base) {
            return base.to_string();
        }
        (2..)
            .map(|i| format!("{base}{i}"))
            .find(|n| !taken(n))
            .unwrap()
    }

    fn details(&self, id: u32) -> Option<ClientDetails> {
        let c = self.clients.get(&id)?;
        let st = &c.stats;
        let sent = st.sent_pkts.load(Ordering::Relaxed);
        let lost = st.lost.load(Ordering::Relaxed);
        let last = st.last_talk_ms.load(Ordering::Relaxed);
        let now_ms = c.connected.elapsed().as_millis() as u64;
        Some(ClientDetails {
            id,
            nickname: c.info.nickname.clone(),
            identity: c.info.identity.chars().take(16).collect(),
            is_admin: c.info.is_admin,
            device: c.device.clone(),
            address: c.addr.to_string(),
            voice_address: c.voice_addr.map(|a| a.to_string()),
            p2p_public: c.p2p_addr.map(|a| a.to_string()),
            p2p_local: c.p2p_local.iter().map(|a| a.to_string()).collect(),
            connected_secs: c.connected.elapsed().as_secs(),
            last_talk_secs: (last > 0).then(|| now_ms.saturating_sub(last) / 1000),
            rtt_ms: c.rtt_ms,
            loss_in_pct: c.loss_in_pct,
            loss_out_pct: if sent + lost > 0 {
                lost as f32 * 100.0 / (sent + lost) as f32
            } else {
                0.0
            },
            voice_sent_packets: sent,
            voice_sent_bytes: st.sent_bytes.load(Ordering::Relaxed),
            voice_received_packets: st.recv_pkts.load(Ordering::Relaxed),
            voice_received_bytes: st.recv_bytes.load(Ordering::Relaxed),
            relay_bytes: st.relay_bytes.load(Ordering::Relaxed),
            streaming: c.info.stream.is_some(),
            viewers: c.viewers.len() as u32,
            watching: c.watching.len() as u32,
        })
    }

    pub fn remove_client(&mut self, id: u32, reason: &str) {
        let avatar = self.clients.get(&id).and_then(|c| c.info.avatar.clone());
        self.stop_stream(id);
        let watching: Vec<u32> = self
            .clients
            .get(&id)
            .map(|c| c.watching.keys().copied().collect())
            .unwrap_or_default();
        for s in watching {
            self.unwatch(id, s);
        }
        // remove pedidos pendentes noutros streamers
        for c in self.clients.values_mut() {
            c.pending.remove(&id);
        }
        let gone: Vec<(u32, u32)> = self.uploads.keys().filter(|k| k.0 == id).copied().collect();
        for k in gone {
            if let Some(u) = self.uploads.remove(&k) {
                let _ = std::fs::remove_file(&u.tmp);
            }
        }
        // their unfinished uploads and downloads
        let gone: Vec<(u32, u32)> = self.uploads.keys().filter(|k| k.0 == id).copied().collect();
        for k in gone {
            if let Some(u) = self.uploads.remove(&k) {
                drop(u.out);
                let _ = std::fs::remove_file(&u.tmp);
            }
        }
        self.downloads.retain(|k, f| {
            if k.0 == id {
                f.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            k.0 != id
        });
        if let Some(c) = self.clients.remove(&id) {
            self.tokens.remove(&c.token);
            if !c.service {
                self.broadcast(&ServerMsg::ClientLeft {
                    id,
                    reason: reason.to_string(),
                });
            }
            self.cleanup_temp(c.info.channel_id);
        }
        self.drop_avatar(avatar);
    }

    /// Forgets an avatar image once nobody uses it any more.
    fn drop_avatar(&mut self, hash: Option<String>) {
        let Some(h) = hash else { return };
        let used = self
            .clients
            .values()
            .any(|c| c.info.avatar.as_deref() == Some(h.as_str()))
            || self.settings.logo.as_deref() == Some(h.as_str())
            || self.settings.banner.as_deref() == Some(h.as_str())
            || self
                .channels
                .values()
                .any(|c| c.info.banner.as_deref() == Some(h.as_str()));
        if !used && !self.uploads_dir().join(&h).exists() {
            self.assets.remove(&h);
        }
    }

    // ------------------------------------------------------------ UDP
    pub fn udp_hello(&mut self, kind: u8, token: u64, from: SocketAddr) -> bool {
        let Some(id) = self.tokens.get(&token).copied() else {
            return false;
        };
        let c = self.clients.get_mut(&id).unwrap();
        match kind {
            UDP_VOICE_HELLO => c.voice_addr = Some(from),
            UDP_P2P_HELLO => {
                if c.p2p_addr != Some(from) {
                    info!("#{id} public P2P endpoint {from}");
                }
                c.p2p_addr = Some(from)
            }
            _ => {}
        }
        true
    }

    /// A voice packet from someone: check it, then seal a copy for each listener in
    /// their room with that listener's own key. `out` gets (address, packet).
    pub fn voice_route(&self, pkt: &[u8], from: SocketAddr, out: &mut Vec<(SocketAddr, Vec<u8>)>) {
        // [UDP_VOICE][token u64][ctr u64] + sealed([seq u16][flags u8][opus])
        if pkt.len() < 17 + secure::TAG + 3 {
            return;
        }
        let token = u64::from_le_bytes(pkt[1..9].try_into().unwrap());
        let ctr = u64::from_le_bytes(pkt[9..17].try_into().unwrap());
        let Some(&id) = self.tokens.get(&token) else {
            return;
        };
        let Some(me) = self.clients.get(&id) else {
            return;
        };
        if me.voice_addr != Some(from) || me.info.input_muted {
            return;
        }
        // a room to listen in: only the groups it names (and SUPERADMIN) are heard
        if let Some(ch) = self.channels.get(&me.info.channel_id) {
            if ch.info.opts.no_talk
                && !me.info.is_admin
                && !me.info.groups.iter().any(|g| ch.info.opts.talk_to.contains(g))
            {
                return;
            }
        }
        // replayed or forged packets are dropped
        if ctr <= me.voice_up.load(Ordering::Relaxed) {
            return;
        }
        let Some(plain) = secure::open(&me.voice_key, secure::DIR_UP, ctr, &pkt[..17], &pkt[17..])
        else {
            return;
        };
        me.voice_up.store(ctr, Ordering::Relaxed);
        let len = pkt.len();
        let seq = u16::from_le_bytes([plain[0], plain[1]]);
        let st = &me.stats;
        st.sent_pkts.fetch_add(1, Ordering::Relaxed);
        st.sent_bytes.fetch_add(len as u64, Ordering::Relaxed);
        st.last_talk_ms.store(
            me.connected.elapsed().as_millis().max(1) as u64,
            Ordering::Relaxed,
        );
        let next = st.next_seq.swap(seq as u32 + 1, Ordering::Relaxed);
        if next != 0 {
            let gap = (seq as u32 + 0x10000 - (next & 0xFFFF)) & 0xFFFF;
            if (1..64).contains(&gap) {
                st.lost.fetch_add(gap as u64, Ordering::Relaxed);
            }
        }
        self.fan_out(id, me.info.channel_id, &plain, out);
    }

    /// Seals a voice packet for each listener in room `ch` with their own key.
    fn fan_out(&self, id: u32, ch: u32, plain: &[u8], out: &mut Vec<(SocketAddr, Vec<u8>)>) {
        for c in self.clients.values() {
            if c.info.id != id && c.info.channel_id == ch && !c.info.output_muted {
                if let Some(a) = c.voice_addr {
                    let n = c.voice_down.fetch_add(1, Ordering::Relaxed) + 1;
                    let mut p = Vec::with_capacity(13 + plain.len() + secure::TAG);
                    p.push(UDP_VOICE);
                    p.extend_from_slice(&id.to_le_bytes());
                    p.extend_from_slice(&n.to_le_bytes());
                    let sealed = secure::seal(&c.voice_key, secure::DIR_DOWN, n, &p, plain);
                    p.extend_from_slice(&sealed);
                    c.stats.recv_pkts.fetch_add(1, Ordering::Relaxed);
                    c.stats
                        .recv_bytes
                        .fetch_add(p.len() as u64, Ordering::Relaxed);
                    out.push((a, p));
                }
            }
        }
    }

    // ------------------------------------------------------------ comandos
    /// returns false to disconnect the client
    pub fn handle(&mut self, id: u32, msg: ClientMsg) -> bool {
        if !self.clients.contains_key(&id) {
            return false;
        }
        match msg {
            ClientMsg::Hello { .. } | ClientMsg::FetchAsset { .. } => {}
            ClientMsg::Ping { t } => self.send_to(id, &ServerMsg::Pong { t }),
            ClientMsg::Device(mut d) => {
                let cut = |x: &mut String| *x = x.chars().take(80).collect();
                cut(&mut d.os);
                cut(&mut d.client);
                cut(&mut d.kind);
                cut(&mut d.arch);
                d.mac = d
                    .mac
                    .chars()
                    .filter(|c| c.is_ascii_hexdigit())
                    .take(64)
                    .collect();
                // a ban on the network card: known only now, after the login
                if !d.mac.is_empty() {
                    if let Some(b) = self.perms.ban_for_all("", "", &d.mac) {
                        let why = if b.reason.is_empty() {
                            String::new()
                        } else {
                            format!(": {}", b.reason)
                        };
                        self.send_to(
                            id,
                            &ServerMsg::Disconnect {
                                reason: format!("You are banned from this server{why}"),
                            },
                        );
                        self.remove_client(id, "banned (network card)");
                        // like a kick: the message goes out, then the line closes
                        return true;
                    }
                }
                if let Some(c) = self.clients.get_mut(&id) {
                    c.device = Some(d);
                }
            }
            ClientMsg::NetStats {
                rtt_ms,
                voice_loss_pct,
            } => {
                let mut changed = None;
                if let Some(c) = self.clients.get_mut(&id) {
                    c.rtt_ms = Some(rtt_ms.min(60_000));
                    c.loss_in_pct = voice_loss_pct
                        .is_finite()
                        .then_some(voice_loss_pct.clamp(0.0, 100.0));
                    // everyone sees a small signal icon: share it when it moves noticeably
                    let rtt = rtt_ms.min(9999) as u16;
                    let loss = (c.loss_in_pct.unwrap_or(0.0) * 10.0).round() as u16;
                    let before = link_quality(c.info.rtt_ms, c.info.loss_permille);
                    let moved = before != link_quality(rtt, loss)
                        || (rtt as i32 - c.info.rtt_ms as i32).abs() > 25
                        || (loss as i32 - c.info.loss_permille as i32).abs() > 10;
                    if moved {
                        c.info.rtt_ms = rtt;
                        c.info.loss_permille = loss;
                        changed = Some(c.info.clone());
                    }
                }
                if let Some(info) = changed {
                    self.broadcast(&ServerMsg::ClientUpdated(info));
                }
            }
            ClientMsg::SetAvatar { data } => {
                let old = self.clients.get(&id).and_then(|c| c.info.avatar.clone());
                let new = if data.is_empty() {
                    None
                } else {
                    match self.store_asset(AssetPurpose::Avatar, data) {
                        Ok(h) => Some(h),
                        Err(e) => {
                            self.err(id, e);
                            return true;
                        }
                    }
                };
                if let Some(c) = self.clients.get_mut(&id) {
                    c.info.avatar = new.clone();
                }
                self.update_client(id);
                if old != new {
                    self.drop_avatar(old);
                }
            }
            ClientMsg::UploadAsset { purpose, data } => {
                let need = match purpose {
                    AssetPurpose::Avatar | AssetPurpose::ChatImage => 0,
                    AssetPurpose::ServerLogo | AssetPurpose::ServerBanner => PERM_SERVER,
                    AssetPurpose::RoomBanner => PERM_ROOMS,
                    AssetPurpose::GroupIcon => PERM_GROUPS,
                };
                let ok = need == 0
                    || self.perm(id, need)
                    || (purpose == AssetPurpose::RoomBanner && self.perm(id, PERM_FILE_ROOMS));
                if !ok {
                    self.err(id, "You don't have permission to upload that image");
                    return true;
                }
                match self.store_asset(purpose, data) {
                    Ok(hash) => self.send_to(id, &ServerMsg::AssetStored { purpose, hash }),
                    Err(e) => self.err(id, e),
                }
            }
            ClientMsg::UpdateServer(mut st) => {
                if !self.perm(id, PERM_SERVER) {
                    self.err(id, "You can't change the server");
                    return true;
                }
                st.name = sanitize(&st.name, 60);
                if st.name.is_empty() {
                    self.err(id, "The server needs a name");
                    return true;
                }
                st.description = st.description.chars().take(300).collect();
                st.welcome_message = st.welcome_message.chars().take(500).collect();
                st.tags = st
                    .tags
                    .iter()
                    .map(|t| sanitize(t, 16))
                    .filter(|t| !t.is_empty())
                    .take(6)
                    .collect();
                if !self.perm(id, PERM_SLOTS) {
                    st.max_clients = self.settings.max_clients;
                }
                st.max_clients = st.max_clients.clamp(1, 1024);
                let missing = |h: &Option<String>| {
                    h.as_ref()
                        .map(|h| !self.assets.contains_key(h))
                        .unwrap_or(false)
                };
                if missing(&st.logo) || missing(&st.banner) {
                    self.err(id, "Upload the image first");
                    return true;
                }
                st.gate.button = sanitize(&st.gate.button, 40);
                if st
                    .gate
                    .room
                    .map(|r| !self.channels.contains_key(&r))
                    .unwrap_or(false)
                {
                    st.gate.room = None;
                }
                if st.gate.enabled && st.gate.room.is_none() {
                    self.err(id, "Pick the rules room first");
                    return true;
                }
                if self.perms.group(st.gate.accept_group).is_none()
                    || st.gate.accept_group == GROUP_NEWCOMER
                {
                    st.gate.accept_group = GROUP_USER;
                }
                let gate_changed = st.gate != self.settings.gate;
                self.settings = st.clone();
                store::save(&self.settings_file(), &st);
                self.audit(id, AuditKind::SettingsChanged, &st.name, "");
                self.broadcast(&ServerMsg::ServerUpdated { settings: st });
                if gate_changed {
                    // what people may see changed: send every list again
                    let ids: Vec<u32> = self.clients.keys().copied().collect();
                    for cid in ids {
                        let list = self.visible_channels(cid);
                        self.send_to(cid, &ServerMsg::Channels(list));
                    }
                }
                self.notice(id, "Server saved");
            }
            ClientMsg::Inspect { id: target } => {
                // device, IP and network data are private: SUPERADMIN and ADMIN only
                if !self.perm(id, PERM_PLAYER_DETAILS) {
                    self.err(id, "Only admins can see player details");
                    return true;
                }
                match self.details(target) {
                    Some(d) => self.send_to(id, &ServerMsg::Details(d)),
                    None => self.err(id, "That player is no longer here"),
                }
            }
            ClientMsg::JoinChannel {
                channel_id,
                password,
            } => {
                let me = &self.clients[&id];
                let Some(ch) = self.channels.get(&channel_id) else {
                    self.err(id, "That room doesn't exist");
                    return true;
                };
                if spacer_kind(&ch.info.name).is_some() || !self.can_see(me, &ch.info) {
                    return true;
                }
                if ch.info.kind.is_text() {
                    // text rooms are opened, not joined
                    return self.handle(
                        id,
                        ClientMsg::ViewRoom {
                            channel: Some(channel_id),
                        },
                    );
                }
                let boss = self.perm(id, PERM_MOVE);
                if ch.info.opts.no_entry && channel_id != self.default_channel {
                    self.err(id, "Nobody can enter this room");
                    return true;
                }
                if !boss && !ch.password.is_empty() && ch.password != password {
                    self.err(id, "Wrong room password");
                    return true;
                }
                if ch.info.max_clients > 0 && !boss {
                    let n = self
                        .clients
                        .values()
                        .filter(|c| c.info.channel_id == channel_id)
                        .count();
                    if n as u32 >= ch.info.max_clients {
                        self.err(id, "This room is full");
                        return true;
                    }
                }
                self.move_client(id, channel_id);
            }
            ClientMsg::ViewRoom { channel } => {
                if let Some(ch) = channel {
                    let ok = self
                        .channels
                        .get(&ch)
                        .map(|c| {
                            self.can_see(&self.clients[&id], &c.info)
                                && spacer_kind(&c.info.name).is_none()
                        })
                        .unwrap_or(false);
                    if !ok {
                        return true;
                    }
                    self.clients.get_mut(&id).unwrap().viewing = Some(ch);
                    let kind = self.channels[&ch].info.kind;
                    if kind == RoomKind::Forum {
                        self.send_to(
                            id,
                            &ServerMsg::ForumList {
                                channel: ch,
                                posts: self.community.forum_list(ch),
                            },
                        );
                    } else {
                        self.send_to(
                            id,
                            &ServerMsg::History {
                                scope: ChatScope::Channel(ch),
                                messages: self.community.history(ChatScope::Channel(ch)),
                            },
                        );
                    }
                } else if let Some(c) = self.clients.get_mut(&id) {
                    c.viewing = None;
                }
            }
            ClientMsg::CreateChannel {
                name,
                parent,
                topic,
                password,
                permanent,
                max_clients,
                kind,
                description,
                icon,
                banner,
                visible_to,
                rotate_secs,
                upload_to,
                opts,
            } => {
                let rooms = self.perm(id, PERM_ROOMS);
                let files_ok = self.perm(id, PERM_FILE_ROOMS);
                // a file room is a permanent shared folder; it needs its own permission
                let permanent = permanent || kind == RoomKind::Files;
                let name = sanitize(&name, 60);
                if name.is_empty() {
                    self.err(id, "The room needs a name");
                    return true;
                }
                if kind == RoomKind::Files {
                    if !files_ok {
                        self.err(id, "You can't create file rooms");
                        return true;
                    }
                } else if (spacer_kind(&name).is_some() || permanent || kind != RoomKind::Voice)
                    && !rooms
                {
                    self.err(id, "You can only create temporary voice rooms");
                    return true;
                }
                if !permanent && !rooms && !files_ok && !self.perm(id, PERM_TEMP_ROOMS) {
                    self.err(id, "You can't create rooms");
                    return true;
                }
                if let Some(p) = parent {
                    if !self.channels.contains_key(&p) {
                        self.err(id, "That room doesn't exist any more");
                        return true;
                    }
                }
                if spacer_kind(&name).is_none()
                    && self
                        .channels
                        .values()
                        .any(|c| c.info.parent == parent && c.info.name.eq_ignore_ascii_case(&name))
                {
                    self.err(id, "A room with that name already exists here");
                    return true;
                }
                let cid = self.alloc_channel();
                let order = self
                    .channels
                    .values()
                    .filter(|c| c.info.parent == parent)
                    .map(|c| c.info.order + 1)
                    .max()
                    .unwrap_or(0);
                let info = ChannelInfo {
                    id: cid,
                    parent,
                    name,
                    topic: sanitize(&topic, 200),
                    has_password: !password.is_empty(),
                    permanent,
                    order,
                    max_clients,
                    kind,
                    description: description.chars().take(2000).collect(),
                    icon: icon.trim().chars().take(4).collect(),
                    banner: banner.filter(|h| (rooms || files_ok) && self.assets.contains_key(h)),
                    visible_to: if self.perm(id, PERM_ROOM_VISIBILITY) {
                        visible_to.into_iter().take(32).collect()
                    } else {
                        vec![]
                    },
                    rotate_secs: rotate_secs.min(3600),
                    display: String::new(),
                    upload_to: upload_to.into_iter().take(32).collect(),
                    opts: clean_opts(opts),
                };
                let spacer = spacer_kind(&info.name).is_some();
                let rname = info.name.clone();
                self.channels.insert(cid, Channel { info, password });
                self.resolve_display(cid);
                self.broadcast_room(cid, true);
                if permanent {
                    self.save_channels();
                    self.audit(id, AuditKind::RoomCreated, &rname, "");
                }
                if !spacer && kind == RoomKind::Voice && !permanent {
                    self.move_client(id, cid);
                }
            }
            ClientMsg::EditChannel {
                channel_id,
                name,
                topic,
                password,
                max_clients,
                kind,
                description,
                icon,
                banner,
                parent,
                order,
                visible_to,
                rotate_secs,
                upload_to,
                opts,
            } => {
                let Some(ch) = self.channels.get(&channel_id) else {
                    return true;
                };
                let files_ok = self.perm(id, PERM_FILE_ROOMS);
                // people who may make file rooms may also edit them
                let rooms = self.perm(id, PERM_ROOMS)
                    || (files_ok && ch.info.kind == RoomKind::Files && kind == RoomKind::Files);
                if kind == RoomKind::Files && ch.info.kind != RoomKind::Files && !files_ok {
                    self.err(id, "You can't create file rooms");
                    return true;
                }
                let in_it = self.clients[&id].info.channel_id == channel_id;
                // temporary rooms can be edited by the people inside them
                if !rooms && (ch.info.permanent || !in_it) {
                    self.err(id, "You can't edit this room");
                    return true;
                }
                if let Some(Some(p)) = parent {
                    if !rooms {
                        self.err(id, "You can't move rooms");
                        return true;
                    }
                    if !self.channels.contains_key(&p) || self.is_descendant(p, channel_id) {
                        self.err(id, "A room can't go inside itself");
                        return true;
                    }
                }
                if let Some(Some(h)) = &banner {
                    if !self.assets.contains_key(h) {
                        self.err(id, "Upload the banner first");
                        return true;
                    }
                }
                if visible_to.is_some() && !self.perm(id, PERM_ROOM_VISIBILITY) {
                    self.err(id, "Only SUPERADMIN can hide rooms from groups");
                    return true;
                }
                let ch = self.channels.get_mut(&channel_id).unwrap();
                let n = sanitize(&name, 60);
                if !n.is_empty() {
                    ch.info.name = n;
                }
                ch.info.topic = sanitize(&topic, 200);
                ch.info.max_clients = max_clients;
                if let Some(p) = password {
                    ch.info.has_password = !p.is_empty();
                    ch.password = p;
                }
                ch.info.description = description.chars().take(2000).collect();
                ch.info.icon = icon.trim().chars().take(4).collect();
                ch.info.rotate_secs = rotate_secs.clamp(0, 3600);
                if rooms {
                    ch.info.kind = kind;
                    if let Some(b) = banner {
                        ch.info.banner = b;
                    }
                    if let Some(p) = parent {
                        ch.info.parent = p;
                    }
                    if let Some(o) = order {
                        ch.info.order = o;
                    }
                }
                if let Some(v) = visible_to {
                    ch.info.visible_to = v.into_iter().take(32).collect();
                }
                if let Some(u) = upload_to {
                    ch.info.upload_to = u.into_iter().take(32).collect();
                }
                if let Some(o) = opts {
                    ch.info.opts = clean_opts(o);
                }
                if ch.info.kind == RoomKind::Files {
                    ch.info.permanent = true;
                }
                let permanent = ch.info.permanent;
                self.resolve_display(channel_id);
                self.broadcast_room(channel_id, false);
                if permanent {
                    self.save_channels();
                    let n = self.room_name(channel_id);
                    self.audit(id, AuditKind::RoomEdited, &n, "");
                }
            }
            ClientMsg::DeleteChannel { channel_id } => {
                let Some(ch) = self.channels.get(&channel_id) else {
                    return true;
                };
                if channel_id == self.default_channel {
                    self.err(id, "You can't delete the default room");
                    return true;
                }
                let files_admin = ch.info.kind == RoomKind::Files && self.perm(id, PERM_FILE_ROOMS);
                if !self.perm(id, PERM_ROOMS) && !files_admin && ch.info.permanent {
                    self.err(id, "You can't delete this room");
                    return true;
                }
                let permanent = ch.info.permanent;
                let n = ch.info.name.clone();
                self.delete_channel_tree(channel_id);
                if permanent {
                    self.save_channels();
                    self.audit(id, AuditKind::RoomDeleted, &n, "");
                }
            }
            ClientMsg::Chat { scope, text, image } => self.chat(id, scope, text, image),
            ClientMsg::ClearChat { scope } => {
                if !self.perm(id, PERM_CLEAR_CHAT) || matches!(scope, ChatScope::Private(_)) {
                    self.err(id, "You can't clear this chat");
                    return true;
                }
                if let ChatScope::Channel(ch) = scope {
                    if !self.channels.contains_key(&ch) {
                        return true;
                    }
                }
                self.community.clear(scope);
                let place = match scope {
                    ChatScope::Channel(c) => self.room_name(c),
                    _ => "server chat".into(),
                };
                self.audit(id, AuditKind::ChatCleared, &place, "");
                let by = self.clients[&id].info.nickname.clone();
                self.send_scope(scope, &ServerMsg::ChatCleared { scope, by });
            }
            ClientMsg::MoveRoom {
                channel_id,
                parent,
                before,
            } => self.move_room(id, channel_id, parent, before),
            ClientMsg::KickFromRoom { client_id, reason } => {
                if !self.perm(id, PERM_KICK) || !self.outranks(id, client_id) {
                    self.err(id, "You can't kick this person");
                    return true;
                }
                let def = self.default_channel;
                if self
                    .clients
                    .get(&client_id)
                    .map(|c| c.info.channel_id == def)
                    .unwrap_or(true)
                {
                    return true;
                }
                let reason: String = reason.chars().take(120).collect();
                let by = self.clients[&id].info.nickname.clone();
                let (t, from) = (
                    self.nick(client_id),
                    self.room_name(self.clients[&client_id].info.channel_id),
                );
                self.audit(id, AuditKind::KickFromRoom, &t, &format!("{from} {reason}"));
                self.move_client(client_id, def);
                let text = if reason.trim().is_empty() {
                    format!("{by} kicked you out of the room")
                } else {
                    format!("{by} kicked you out of the room: {reason}")
                };
                self.notice(client_id, &text);
            }
            ClientMsg::FilesOpen { channel } => {
                if self.files_room(id, channel) {
                    self.send_file_list(Some(id), channel);
                }
            }
            ClientMsg::FileUpload {
                channel,
                upload,
                name,
                total,
                offset,
                data,
            } => self.file_upload(id, channel, upload, name, total, offset, data),
            ClientMsg::FileDownload { channel, file } => {
                if !self.files_room(id, channel) {
                    return true;
                }
                let Some(f) = self.files.get_mut(channel, file) else {
                    self.err(id, "That file is gone");
                    return true;
                };
                f.downloads += 1;
                let (name, total) = (f.name.clone(), f.size);
                self.files.save(channel);
                self.send_file_list(None, channel);
                let path = self.files.blob(channel, file);
                let tx = self.clients[&id].tx.clone();
                let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
                if let Some(old) = self.downloads.insert((id, channel, file), stop.clone()) {
                    old.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                self.jobs.push(Job::SendFile {
                    tx,
                    channel,
                    file,
                    name,
                    path,
                    total,
                    stop,
                });
            }
            ClientMsg::FileDownloadCancel { channel, file } => {
                if let Some(f) = self.downloads.remove(&(id, channel, file)) {
                    f.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            ClientMsg::FileCancel { upload } => {
                if let Some(u) = self.uploads.remove(&(id, upload)) {
                    drop(u.out);
                    let _ = std::fs::remove_file(&u.tmp);
                }
            }
            ClientMsg::FileDelete { channel, file } => {
                if !self.files_room(id, channel) || !self.file_owner_or_mod(id, channel, file) {
                    self.err(id, "You can only delete your own files");
                    return true;
                }
                if self.files.remove(channel, file) {
                    self.send_file_list(None, channel);
                    self.push_preview(channel);
                }
            }
            ClientMsg::FileRename {
                channel,
                file,
                name,
            } => {
                if !self.files_room(id, channel) || !self.file_owner_or_mod(id, channel, file) {
                    self.err(id, "You can only rename your own files");
                    return true;
                }
                let name = store::clean_file_name(&name);
                if let Some(f) = self.files.get_mut(channel, file) {
                    f.name = name;
                    self.files.save(channel);
                    self.send_file_list(None, channel);
                }
            }
            ClientMsg::React {
                scope,
                id: mid,
                emoji,
            } => {
                if !REACTIONS.contains(&emoji.as_str()) || !self.scope_allowed(id, scope) {
                    return true;
                }
                if let ChatScope::Channel(ch) = scope {
                    if self
                        .channels
                        .get(&ch)
                        .map(|c| c.info.opts.no_reactions)
                        .unwrap_or(false)
                    {
                        self.err(id, "Reactions are off in this room");
                        return true;
                    }
                }
                let who = self.clients[&id].info.identity.clone();
                let Some(m) = self.community.get_mut(scope, mid) else {
                    return true;
                };
                match m.reactions.iter_mut().find(|r| r.emoji == emoji) {
                    Some(r) => {
                        if let Some(i) = r.by.iter().position(|b| *b == who) {
                            r.by.remove(i);
                        } else {
                            r.by.push(who);
                        }
                    }
                    None => m.reactions.push(Reaction {
                        emoji,
                        by: vec![who],
                    }),
                }
                m.reactions.retain(|r| !r.by.is_empty());
                let m = m.clone();
                self.community.touch(scope);
                self.send_scope(scope, &ServerMsg::ChatUpdated { scope, msg: m });
            }
            ClientMsg::DeleteMessage { scope, id: mid } => {
                let who = self.clients[&id].info.identity.clone();
                let own = self
                    .community
                    .history(scope)
                    .iter()
                    .any(|m| m.id == mid && m.from_identity == who);
                if !own && !self.perm(id, PERM_MODERATE_POSTS) {
                    self.err(id, "You can only delete your own messages");
                    return true;
                }
                let text = self
                    .community
                    .history(scope)
                    .iter()
                    .find(|m| m.id == mid)
                    .map(|m| {
                        (
                            m.from_name.clone(),
                            m.text.chars().take(80).collect::<String>(),
                        )
                    });
                if self.community.delete(scope, mid) {
                    self.send_scope(scope, &ServerMsg::ChatDeleted { scope, id: mid });
                    if !own {
                        if let Some((from, t)) = text {
                            self.audit(id, AuditKind::MessageDeleted, &from, &t);
                        }
                    }
                }
            }
            ClientMsg::Poke { to, text } => {
                let from_name = self.clients[&id].info.nickname.clone();
                self.send_to(
                    to,
                    &ServerMsg::Poke {
                        from: id,
                        from_name,
                        text: text.chars().take(200).collect(),
                    },
                );
            }
            ClientMsg::SetState {
                input_muted,
                output_muted,
                away,
                away_message,
            } => {
                if let Some(c) = self.clients.get_mut(&id) {
                    c.info.input_muted = input_muted;
                    c.info.output_muted = output_muted;
                    c.info.away = away;
                    c.info.away_message = away_message.chars().take(80).collect();
                }
                self.update_client(id);
            }
            ClientMsg::SetStatus { text } => {
                if let Some(c) = self.clients.get_mut(&id) {
                    c.info.status = sanitize(&text, 60);
                }
                self.update_client(id);
            }
            ClientMsg::Search { query } => {
                let hits = self.search(id, &query);
                self.send_to(id, &ServerMsg::SearchResults { query, hits });
            }
            ClientMsg::GetAudit => {
                if !self.perm(id, PERM_AUDIT) {
                    self.err(id, "You can't see the audit log");
                    return true;
                }
                let list: Vec<AuditEntry> =
                    self.admin.audit.iter().rev().take(500).cloned().collect();
                self.send_to(id, &ServerMsg::Audit(list));
            }
            ClientMsg::ListInvites => {
                if self.perm(id, PERM_INVITE) {
                    self.send_invites(id);
                }
            }
            ClientMsg::CreateInvite {
                hours,
                max_uses,
                room,
                group,
            } => {
                if !self.perm(id, PERM_INVITE) {
                    self.err(id, "You can't create invite links");
                    return true;
                }
                // a group can be given only by someone who may give it
                if let Some(g) = group {
                    let ok = self.perm(id, PERM_ASSIGN_GROUPS)
                        && self
                            .perms
                            .group(g)
                            .map(|x| x.power < self.power(id) || self.power(id) >= 100)
                            .unwrap_or(false)
                        && g != GROUP_USER;
                    if !ok {
                        self.err(id, "You can't give that group");
                        return true;
                    }
                }
                let now = store::now();
                self.admin.invites.retain(|i| i.valid(now));
                if self.admin.invites.len() >= 200 {
                    self.err(id, "Too many invite links: remove some first");
                    return true;
                }
                let inv = InviteInfo {
                    code: store::new_invite_code(),
                    by: self.nick(id),
                    created: now,
                    expires: if hours == 0 {
                        0
                    } else {
                        now + hours.min(24 * 365) as u64 * 3600
                    },
                    max_uses,
                    uses: 0,
                    room: room.filter(|r| self.channels.contains_key(r)),
                    group,
                    address: self.public_addr(),
                };
                self.admin.invites.push(inv.clone());
                let detail = match (hours, max_uses) {
                    (0, 0) => "never expires, no use limit".to_string(),
                    (h, 0) => format!("{h} h"),
                    (0, u) => format!("{u} uses"),
                    (h, u) => format!("{h} h, {u} uses"),
                };
                self.audit(id, AuditKind::InviteCreated, &inv.code, &detail);
                self.send_to(id, &ServerMsg::InviteCreated(inv));
                self.send_invites(id);
            }
            ClientMsg::RevokeInvite { code } => {
                if !self.perm(id, PERM_INVITE) {
                    return true;
                }
                let before = self.admin.invites.len();
                self.admin.invites.retain(|i| i.code != code);
                if self.admin.invites.len() != before {
                    self.audit(id, AuditKind::InviteRevoked, &code, "");
                }
                self.send_invites(id);
            }
            ClientMsg::ListBots => {
                if self.perm(id, PERM_BOTS) {
                    self.send_bots(id);
                }
            }
            ClientMsg::CreateBot { name, group } => {
                if !self.perm(id, PERM_BOTS) {
                    self.err(id, "You can't create bots");
                    return true;
                }
                let name = sanitize(&name, MAX_NICK);
                if name.is_empty() {
                    self.err(id, "The bot needs a name");
                    return true;
                }
                if self.admin.bots.len() >= 50 {
                    self.err(id, "Too many bots");
                    return true;
                }
                // a group can be given only by someone above it
                let my = self.power(id);
                let groups = match group {
                    Some(g) => {
                        let ok = self
                            .perms
                            .group(g)
                            .map(|x| x.power < my || my >= 100)
                            .unwrap_or(false);
                        if !ok {
                            self.err(id, "You can't give that group");
                            return true;
                        }
                        vec![g]
                    }
                    None => vec![GROUP_USER],
                };
                let bid = self.admin.bots.iter().map(|b| b.id).max().unwrap_or(0) + 1;
                let token = store::new_bot_token();
                let acc = store::BotAccount {
                    id: bid,
                    name: name.clone(),
                    token_hash: secure::digest_hex(&token),
                    created: store::now(),
                    by: self.nick(id),
                };
                let m = self.perms.members.entry(acc.identity()).or_default();
                m.nickname = name.clone();
                m.groups = groups;
                m.first_seen = store::now();
                self.save_perms();
                self.admin.bots.push(acc);
                self.audit(id, AuditKind::BotCreated, &name, "");
                self.send_bots(id);
                self.send_to(id, &ServerMsg::BotToken { id: bid, token });
            }
            ClientMsg::Alert { text } => {
                if !self.perm(id, PERM_ANNOUNCE) {
                    self.err(id, "Only some groups can send alerts");
                    return true;
                }
                let text: String = text.trim().chars().take(500).collect();
                if text.is_empty() {
                    return true;
                }
                let from_name = self.nick(id);
                self.audit(
                    id,
                    AuditKind::SettingsChanged,
                    &from_name,
                    &format!("alert: {text}"),
                );
                self.broadcast(&ServerMsg::Alert {
                    from_name,
                    text,
                    ts: store::now(),
                });
            }
            ClientMsg::SetHome(mut h) => {
                if !self.perm(id, PERM_SERVER) {
                    self.err(id, "You can't change the server");
                    return true;
                }
                h.title = h.title.chars().take(80).collect();
                h.subtitle = h.subtitle.chars().take(200).collect();
                if h.background
                    .as_ref()
                    .map(|b| !self.assets.contains_key(b))
                    .unwrap_or(false)
                {
                    h.background = None;
                }
                if h.header
                    .as_ref()
                    .map(|b| !self.assets.contains_key(b))
                    .unwrap_or(false)
                {
                    h.header = None;
                }
                let page = |p: Option<u32>| {
                    p.filter(|c| {
                        self.channels
                            .get(c)
                            .map(|ch| ch.info.kind != RoomKind::Voice)
                            .unwrap_or(false)
                    })
                };
                h.welcome_page = page(h.welcome_page);
                h.start_page = page(h.start_page);
                h.sections.truncate(12);
                let mut seen = std::collections::HashSet::new();
                for sec in &mut h.sections {
                    sec.title = sec.title.chars().take(40).collect();
                    sec.cards.retain(|c| {
                        self.channels
                            .get(&c.channel)
                            .map(|ch| ch.info.kind != RoomKind::Voice)
                            .unwrap_or(false)
                            && seen.insert(c.channel)
                    });
                    sec.cards.truncate(60);
                }
                self.home = h;
                store::save(&self.cfg.data_dir.join("home.json"), &self.home);
                let who = self.nick(id);
                self.audit(id, AuditKind::SettingsChanged, &who, "home page");
                self.broadcast(&ServerMsg::Home(self.home.clone()));
            }
            ClientMsg::SetDefaultRoom { channel_id } => {
                if !self.perm(id, PERM_SERVER) {
                    self.err(id, "You can't change the server");
                    return true;
                }
                let Some(ch) = self
                    .channels
                    .get(&channel_id)
                    .map(|c| (c.info.clone(), c.password.is_empty()))
                else {
                    return true;
                };
                let (info, open) = ch;
                if info.kind != RoomKind::Voice
                    || !open
                    || !info.visible_to.is_empty()
                    || info.opts.no_entry
                    || info.opts.afk
                    || spacer_kind(&info.name).is_some()
                {
                    self.err(
                        id,
                        "People start in a voice room everyone can see and enter (no password, not AFK)",
                    );
                    return true;
                }
                if channel_id != self.default_channel {
                    self.default_channel = channel_id;
                    self.save_channels();
                    let name = self.room_name(channel_id);
                    self.audit(
                        id,
                        AuditKind::SettingsChanged,
                        &name,
                        "room people start in",
                    );
                    self.broadcast(&ServerMsg::DefaultRoom {
                        channel: channel_id,
                    });
                }
            }
            ClientMsg::ResetBotToken { id: bid } => {
                if !self.perm(id, PERM_BOTS) {
                    return true;
                }
                let token = store::new_bot_token();
                let Some(b) = self.admin.bots.iter_mut().find(|b| b.id == bid) else {
                    return true;
                };
                b.token_hash = secure::digest_hex(&token);
                let ident = b.identity();
                self.save_admin();
                self.kick_identity(&ident, "The bot's token was changed");
                self.send_bots(id);
                self.send_to(id, &ServerMsg::BotToken { id: bid, token });
            }
            ClientMsg::DeleteBot { id: bid } => {
                if !self.perm(id, PERM_BOTS) {
                    return true;
                }
                let Some(b) = self.admin.bots.iter().find(|b| b.id == bid).cloned() else {
                    return true;
                };
                self.admin.bots.retain(|x| x.id != bid);
                self.perms.members.remove(&b.identity());
                self.save_perms();
                self.kick_identity(&b.identity(), "This bot was removed");
                self.audit(id, AuditKind::BotDeleted, &b.name, "");
                self.send_bots(id);
            }
            ClientMsg::BackupNow => {
                if !self.perm(id, PERM_AUDIT) {
                    self.err(id, "You can't make backups");
                    return true;
                }
                let data = self.cfg.data_dir.clone();
                let bcfg = crate::backup::BackupCfg::from_env(&data);
                let tx = self.clients[&id].tx.clone();
                let who = self.nick(id);
                self.audit(id, AuditKind::Backup, "", "by hand");
                std::thread::spawn(move || {
                    let msg = match crate::backup::make(&data, &bcfg) {
                        Ok((name, bytes)) => {
                            tracing::info!("backup {name} made by {who}");
                            ServerMsg::BackupDone { name, bytes }
                        }
                        Err(e) => ServerMsg::Error {
                            message: format!("Backup failed: {e}"),
                        },
                    };
                    let _ = tx.send(Arc::new(encode(&msg)));
                });
            }
            ClientMsg::SetNickname { nickname } => {
                let n = self.unique_nick(&sanitize(&nickname, MAX_NICK), Some(id));
                if n.is_empty() {
                    return true;
                }
                let ident = self.clients[&id].info.identity.clone();
                self.clients.get_mut(&id).unwrap().info.nickname = n.clone();
                if let Some(m) = self.perms.members.get_mut(&ident) {
                    m.nickname = n;
                    self.save_perms();
                }
                self.update_client(id);
            }
            ClientMsg::Kick { client_id, reason } => {
                if !self.perm(id, PERM_KICK) || !self.outranks(id, client_id) {
                    self.err(id, "You can't remove this person");
                    return true;
                }
                let reason: String = reason.chars().take(120).collect();
                let t = self.nick(client_id);
                self.audit(id, AuditKind::Kick, &t, &reason);
                self.send_to(
                    client_id,
                    &ServerMsg::Disconnect {
                        reason: format!("Removed from the server: {reason}"),
                    },
                );
                self.remove_client(client_id, &format!("removed ({reason})"));
            }
            ClientMsg::Move {
                client_id,
                channel_id,
            } => {
                if client_id != id && (!self.perm(id, PERM_MOVE) || !self.outranks(id, client_id)) {
                    self.err(id, "You can't move this person");
                    return true;
                }
                if self
                    .channels
                    .get(&channel_id)
                    .map(|c| !c.info.kind.is_text())
                    .unwrap_or(false)
                    && self.clients.contains_key(&client_id)
                {
                    if client_id != id {
                        let (t, r) = (self.nick(client_id), self.room_name(channel_id));
                        self.audit(id, AuditKind::Move, &t, &r);
                    }
                    self.move_client(client_id, channel_id);
                }
            }
            ClientMsg::Ban {
                client_id,
                minutes,
                reason,
                by_ip,
                by_id,
                by_mac,
            } => {
                if !self.perm(id, PERM_BAN) || !self.outranks(id, client_id) {
                    self.err(id, "You can't ban this person");
                    return true;
                }
                let Some(t) = self.clients.get(&client_id) else {
                    return true;
                };
                let mac = t.device.as_ref().map(|d| d.mac.clone()).unwrap_or_default();
                if by_mac && !by_ip && !by_id && mac.is_empty() {
                    self.err(id, "This person's app didn't send a network card, so it can't be banned by MAC");
                    return true;
                }
                if !by_ip && !by_id && !by_mac {
                    self.err(id, "Choose what to ban: IP, ID or MAC");
                    return true;
                }
                self.perms.next_ban += 1;
                let ban = BanInfo {
                    id: self.perms.next_ban,
                    nickname: t.info.nickname.clone(),
                    identity: if by_id {
                        t.info.identity.clone()
                    } else {
                        String::new()
                    },
                    mac: if by_mac { mac } else { String::new() },
                    ip: if by_ip {
                        t.addr.ip().to_string()
                    } else {
                        String::new()
                    },
                    reason: reason.chars().take(120).collect(),
                    by: self.clients[&id].info.nickname.clone(),
                    created: store::now(),
                    until: (minutes > 0).then(|| store::now() + minutes as u64 * 60),
                };
                self.perms.bans.push(ban.clone());
                self.save_perms();
                let how = if minutes == 0 {
                    "permanently".to_string()
                } else {
                    format!("for {minutes} minutes")
                };
                let what: Vec<&str> = [(by_ip, "IP"), (by_id, "ID"), (!ban.mac.is_empty(), "MAC")]
                    .iter()
                    .filter(|x| x.0)
                    .map(|x| x.1)
                    .collect();
                self.audit(
                    id,
                    AuditKind::Ban,
                    &ban.nickname,
                    &format!("{how} ({}) {}", what.join("+"), ban.reason),
                );
                self.send_to(
                    client_id,
                    &ServerMsg::Disconnect {
                        reason: format!("Banned {how}: {}", ban.reason),
                    },
                );
                self.remove_client(client_id, &format!("banned ({})", ban.reason));
                self.notice(id, &format!("{} was banned {how}", ban.nickname));
            }
            ClientMsg::Unban { id: ban } => {
                if !self.perm(id, PERM_BAN) {
                    return true;
                }
                if let Some(b) = self.perms.bans.iter().find(|b| b.id == ban) {
                    let n = b.nickname.clone();
                    self.audit(id, AuditKind::Unban, &n, "");
                }
                self.perms.bans.retain(|b| b.id != ban);
                self.save_perms();
                self.send_to(id, &ServerMsg::Bans(self.perms.bans.clone()));
            }
            ClientMsg::ListBans => {
                if self.perm(id, PERM_BAN) {
                    self.perms.ban_for("", ""); // drops expired bans
                    self.send_to(id, &ServerMsg::Bans(self.perms.bans.clone()));
                }
            }
            ClientMsg::ListMembers => {
                if self.perm(id, PERM_ASSIGN_GROUPS) {
                    let online: Vec<String> = self
                        .clients
                        .values()
                        .map(|c| c.info.identity.clone())
                        .collect();
                    self.send_to(id, &ServerMsg::Members(self.perms.member_list(&online)));
                }
            }
            ClientMsg::UsePrivilegeKey { key } => {
                let fresh_file = self.cfg.data_dir.join(store::NEW_KEY_FILE);
                let fresh = std::fs::read_to_string(&fresh_file)
                    .ok()
                    .map(|k| k.trim().to_string())
                    .filter(|k| !k.is_empty());
                let ok = self
                    .perms
                    .privilege_key
                    .iter()
                    .chain(fresh.iter())
                    .any(|k| k.eq_ignore_ascii_case(key.trim()));
                if !ok {
                    self.err(id, "That key is not valid (it works only once)");
                    return true;
                }
                let ident = self.clients[&id].info.identity.clone();
                let m = self.perms.members.entry(ident.clone()).or_default();
                m.groups.retain(|g| *g != GROUP_USER);
                if !m.groups.contains(&GROUP_SUPERADMIN) {
                    m.groups.insert(0, GROUP_SUPERADMIN);
                }
                // whoever holds the key owns the server: above every SUPERADMIN
                let before = self.perms.owner.replace(ident);
                self.perms.privilege_key = None;
                let _ = std::fs::remove_file(&fresh_file);
                if let Some(old) = before {
                    let ids: Vec<u32> = self
                        .clients
                        .values()
                        .filter(|c| c.info.identity == old)
                        .map(|c| c.info.id)
                        .collect();
                    for c in ids {
                        self.refresh_client(c);
                    }
                }
                self.save_perms();
                let n = self.nick(id);
                self.audit(id, AuditKind::PrivilegeKey, &n, "SUPERADMIN");
                tracing::info!("privilege key used by #{id}");
                self.refresh_client(id);
                self.notice(id, "You are now SUPERADMIN of this server");
            }
            ClientMsg::SetGroups { identity, groups } => self.set_groups(id, identity, groups),
            ClientMsg::SaveGroup(g) => self.save_group(id, g),
            ClientMsg::OrderGroups { ids } => {
                if !self.perm(id, PERM_GROUPS) {
                    self.err(id, "Only SUPERADMIN can edit groups");
                    return true;
                }
                let mut next: Vec<GroupInfo> = ids
                    .iter()
                    .filter_map(|g| self.perms.groups.iter().find(|x| x.id == *g).cloned())
                    .collect();
                next.dedup_by_key(|g| g.id);
                for g in &self.perms.groups {
                    if !next.iter().any(|x| x.id == g.id) {
                        next.push(g.clone());
                    }
                }
                self.perms.groups = next;
                self.save_perms();
                self.broadcast(&ServerMsg::Groups(self.perms.groups.clone()));
            }
            ClientMsg::DeleteGroup { id: gid } => {
                if !self.perm(id, PERM_GROUPS) {
                    return true;
                }
                if self.perms.group(gid).map(|g| g.builtin).unwrap_or(true) {
                    self.err(id, "Built-in groups can't be deleted");
                    return true;
                }
                if let Some(n) = self.perms.group(gid).map(|g| g.name.clone()) {
                    self.audit(id, AuditKind::GroupDeleted, &n, "");
                }
                self.perms.groups.retain(|g| g.id != gid);
                for m in self.perms.members.values_mut() {
                    m.groups.retain(|g| *g != gid);
                }
                for ch in self.channels.values_mut() {
                    ch.info.visible_to.retain(|g| *g != gid);
                }
                self.save_perms();
                self.save_channels();
                self.broadcast(&ServerMsg::Groups(self.perms.groups.clone()));
                let ids: Vec<u32> = self.clients.keys().copied().collect();
                for c in ids {
                    self.refresh_client(c);
                }
            }
            ClientMsg::ForumOpen { channel } => {
                if self.forum_ok(id, channel) {
                    self.clients.get_mut(&id).unwrap().viewing = Some(channel);
                    self.send_to(
                        id,
                        &ServerMsg::ForumList {
                            channel,
                            posts: self.community.forum_list(channel),
                        },
                    );
                }
            }
            ClientMsg::ForumNewPost {
                channel,
                title,
                text,
                image,
            } => self.forum_save(id, channel, None, title, text, image, vec![], vec![], None),
            ClientMsg::ForumSave {
                channel,
                post,
                title,
                text,
                image,
                images,
                tags,
                color,
            } => self.forum_save(id, channel, post, title, text, image, images, tags, color),
            ClientMsg::ForumModerate {
                channel,
                post,
                pinned,
                locked,
            } => {
                if !self.forum_ok(id, channel) || !self.perm(id, PERM_MODERATE_POSTS) {
                    self.err(id, "Only moderators can pin or close posts");
                    return true;
                }
                let f = self.community.forum(channel);
                let Some(p) = f.posts.iter_mut().find(|p| p.id == post) else {
                    return true;
                };
                if let Some(v) = pinned {
                    p.pinned = v;
                }
                if let Some(v) = locked {
                    p.locked = v;
                }
                self.community.save_forum(channel);
                self.send_forum_list(channel);
                self.send_thread(channel, post);
            }
            ClientMsg::ForumDeleteReply {
                channel,
                post,
                reply,
            } => {
                if !self.forum_ok(id, channel) {
                    return true;
                }
                let who = self.clients[&id].info.identity.clone();
                let moderator = self.perm(id, PERM_MODERATE_POSTS);
                let f = self.community.forum(channel);
                let Some(list) = f.replies.get_mut(&post) else {
                    return true;
                };
                let before = list.len();
                list.retain(|m| !(m.id == reply && (m.from_identity == who || moderator)));
                if list.len() == before {
                    self.err(id, "You can only delete your own replies");
                    return true;
                }
                if let Some(p) = f.posts.iter_mut().find(|p| p.id == post) {
                    p.replies = p.replies.saturating_sub(1);
                }
                self.community.save_forum(channel);
                self.send_forum_list(channel);
                self.send_thread(channel, post);
            }
            ClientMsg::SetGame { game } => {
                let game = sanitize(&game, 40);
                let Some(c) = self.clients.get_mut(&id) else {
                    return true;
                };
                if c.info.game != game {
                    c.info.game = game;
                    let info = c.info.clone();
                    self.broadcast(&ServerMsg::ClientUpdated(info));
                }
            }
            ClientMsg::Friend { to_code, note } => {
                if let Some((from_identity, from_name)) = self.friend_sender(id) {
                    self.friend_forward(
                        &to_code,
                        &ServerMsg::Friend {
                            from_identity,
                            from_name,
                            note,
                        },
                    );
                }
            }
            ClientMsg::FriendChat {
                to_code,
                text,
                poke,
            } => {
                if let Some((from_identity, from_name)) = self.friend_sender(id) {
                    let text: String = text.trim().chars().take(MAX_CHAT).collect();
                    if text.is_empty() && !poke {
                        return true;
                    }
                    self.friend_forward(
                        &to_code,
                        &ServerMsg::FriendChat {
                            from_identity,
                            from_name,
                            text,
                            poke,
                        },
                    );
                }
            }
            ClientMsg::Messenger { .. }
            | ClientMsg::MirrorHello { .. }
            | ClientMsg::MirrorFile { .. }
            | ClientMsg::MirrorDone => {}
            ClientMsg::SetPresence { hidden } => {
                if let Some(c) = self.clients.get_mut(&id) {
                    c.presence_hidden = hidden;
                }
            }
            ClientMsg::AcceptRules => {
                let c = &self.clients[&id];
                if !c.info.groups.contains(&GROUP_NEWCOMER) {
                    return true;
                }
                let identity = c.info.identity.clone();
                let give = self.settings.gate.accept_group;
                let give = if self.perms.group(give).is_some() && give != GROUP_NEWCOMER {
                    give
                } else {
                    GROUP_USER
                };
                let m = self.perms.members.entry(identity).or_default();
                m.groups.retain(|g| *g != GROUP_NEWCOMER);
                if !m.groups.contains(&give) {
                    m.groups.push(give);
                }
                self.save_perms();
                self.refresh_client(id);
                self.notice(id, "Welcome! You can now see the whole server.");
            }
            ClientMsg::Announce {
                channel,
                title,
                text,
                image,
                images,
                color,
                pin,
                notify,
            } => {
                if !self.scope_allowed(id, ChatScope::Channel(channel))
                    || !self.may_announce(id, channel)
                {
                    self.err(id, "You can't post in this room");
                    return true;
                }
                let title = sanitize(&title, 120);
                let text: String = text.chars().take(MAX_POST).collect();
                let image = image.filter(|h| self.assets.contains_key(h));
                let images: Vec<String> = images
                    .into_iter()
                    .filter(|h| self.assets.contains_key(h))
                    .take(8)
                    .collect();
                if title.is_empty()
                    && text.trim().is_empty()
                    && image.is_none()
                    && images.is_empty()
                {
                    return true;
                }
                let me = self.clients[&id].info.clone();
                let scope = ChatScope::Channel(channel);
                let msg = ChatMessage {
                    id: self.community.alloc(),
                    ts: store::now(),
                    from: id,
                    from_name: me.nickname.clone(),
                    from_identity: me.identity.clone(),
                    text: text.clone(),
                    image,
                    title: title.clone(),
                    color,
                    images,
                    pinned: pin,
                    ..Default::default()
                };
                self.community.push(scope, msg.clone());
                self.send_scope(
                    scope,
                    &ServerMsg::Chat {
                        scope,
                        msg: msg.clone(),
                    },
                );
                self.room_activity(channel, id);
                if notify {
                    let ping = Arc::new(encode(&ServerMsg::Announcement {
                        channel,
                        title: if title.is_empty() {
                            short_text(&text, 80)
                        } else {
                            title
                        },
                        from_name: me.nickname,
                    }));
                    if let Some(ch) = self.channels.get(&channel) {
                        for c in self
                            .clients
                            .values()
                            .filter(|c| c.info.id != id && self.can_see(c, &ch.info))
                        {
                            let _ = c.tx.send(ping.clone());
                        }
                    }
                }
                if self.settings_link_previews() {
                    if let Some(url) = store::first_link(&text) {
                        self.jobs.push(Job::Preview {
                            scope: Some(scope),
                            forum: None,
                            id: msg.id,
                            url,
                        });
                    }
                }
            }
            ClientMsg::EditMessage {
                scope,
                id: mid,
                title,
                text,
                image,
                images,
                color,
            } => {
                if !self.scope_allowed(id, scope) {
                    return true;
                }
                let who = self.clients[&id].info.identity.clone();
                let announcer = matches!(scope, ChatScope::Channel(ch) if self.channels.get(&ch).map(|c| c.info.kind == RoomKind::Info).unwrap_or(false) && self.may_announce(id, ch));
                let image = image.filter(|h| self.assets.contains_key(h));
                let images: Vec<String> = images
                    .into_iter()
                    .filter(|h| self.assets.contains_key(h))
                    .take(8)
                    .collect();
                let Some(m) = self.community.get_mut(scope, mid) else {
                    return true;
                };
                if m.from_identity != who && !announcer {
                    self.err(id, "You can only edit your own messages");
                    return true;
                }
                m.title = sanitize(&title, 120);
                m.text = text
                    .chars()
                    .take(if announcer { MAX_POST } else { MAX_CHAT })
                    .collect();
                m.image = image;
                m.images = images;
                m.color = color;
                m.edited = store::now();
                m.preview = None;
                let m = m.clone();
                self.community.touch(scope);
                self.send_scope(
                    scope,
                    &ServerMsg::ChatUpdated {
                        scope,
                        msg: m.clone(),
                    },
                );
                if self.settings_link_previews() {
                    if let Some(url) = store::first_link(&m.text) {
                        self.jobs.push(Job::Preview {
                            scope: Some(scope),
                            forum: None,
                            id: m.id,
                            url,
                        });
                    }
                }
            }
            ClientMsg::PinMessage {
                scope,
                id: mid,
                pinned,
            } => {
                let ok = match scope {
                    ChatScope::Channel(ch) => {
                        self.scope_allowed(id, scope)
                            && (self.perm(id, PERM_MODERATE_POSTS)
                                || (self
                                    .channels
                                    .get(&ch)
                                    .map(|c| c.info.kind == RoomKind::Info)
                                    .unwrap_or(false)
                                    && self.may_announce(id, ch)))
                    }
                    ChatScope::Server => self.perm(id, PERM_MODERATE_POSTS),
                    ChatScope::Private(_) => false,
                };
                if !ok {
                    self.err(id, "You can't pin messages here");
                    return true;
                }
                let Some(m) = self.community.get_mut(scope, mid) else {
                    return true;
                };
                m.pinned = pinned;
                let m = m.clone();
                self.community.touch(scope);
                self.send_scope(scope, &ServerMsg::ChatUpdated { scope, msg: m });
            }
            ClientMsg::ForumOpenPost { channel, post } => {
                if !self.forum_ok(id, channel) {
                    return true;
                }
                let f = self.community.forum(channel);
                if let Some(p) = f.posts.iter().find(|p| p.id == post).cloned() {
                    let replies = f.replies.get(&post).cloned().unwrap_or_default();
                    self.send_to(
                        id,
                        &ServerMsg::ForumThread {
                            channel,
                            post: p,
                            replies,
                        },
                    );
                }
            }
            ClientMsg::ForumReply {
                channel,
                post,
                text,
            } => {
                if !self.forum_ok(id, channel) {
                    return true;
                }
                let moderator = self.perm(id, PERM_MODERATE_POSTS);
                let reply_to = self
                    .channels
                    .get(&channel)
                    .map(|c| c.info.opts.reply_to.clone())
                    .unwrap_or_default();
                if !moderator && !reply_to.is_empty() && !self.in_groups(id, &reply_to) {
                    self.err(id, "Only some groups can reply here");
                    return true;
                }
                if !moderator
                    && self
                        .community
                        .forum(channel)
                        .posts
                        .iter()
                        .any(|p| p.id == post && p.locked)
                {
                    self.err(id, "This post is closed");
                    return true;
                }
                let text: String = text.chars().take(MAX_CHAT).collect();
                if text.trim().is_empty() {
                    return true;
                }
                let me = self.clients[&id].info.clone();
                let rid = self.community.alloc();
                let t = store::now();
                let f = self.community.forum(channel);
                let Some(p) = f.posts.iter_mut().find(|p| p.id == post) else {
                    return true;
                };
                p.replies += 1;
                p.last_activity = t;
                let p = p.clone();
                let msg = ChatMessage {
                    id: rid,
                    ts: t,
                    from: id,
                    from_name: me.nickname,
                    from_identity: me.identity,
                    text,
                    ..Default::default()
                };
                f.replies.entry(post).or_default().push(msg);
                let replies = f.replies[&post].clone();
                self.community.save_forum(channel);
                let thread = Arc::new(encode(&ServerMsg::ForumThread {
                    channel,
                    post: p,
                    replies,
                }));
                for c in self.clients.values().filter(|c| c.viewing == Some(channel)) {
                    let _ = c.tx.send(thread.clone());
                }
                self.send_forum_list(channel);
            }
            ClientMsg::ForumDelete { channel, post } => {
                let who = self.clients[&id].info.identity.clone();
                let own = self
                    .community
                    .forum(channel)
                    .posts
                    .iter()
                    .any(|p| p.id == post && p.author_identity == who);
                if !own && !self.perm(id, PERM_MODERATE_POSTS) {
                    self.err(id, "You can only delete your own posts");
                    return true;
                }
                let f = self.community.forum(channel);
                f.posts.retain(|p| p.id != post);
                f.replies.remove(&post);
                self.community.save_forum(channel);
                self.send_forum_list(channel);
            }
            ClientMsg::P2pLocal { addrs } => {
                if let Some(c) = self.clients.get_mut(&id) {
                    c.p2p_local = addrs.into_iter().take(8).collect();
                }
            }
            ClientMsg::StreamStart { mut info } => {
                info.title = sanitize(&info.title, 80);
                self.stop_stream(id);
                self.clients.get_mut(&id).unwrap().info.stream = Some(info);
                self.update_client(id);
            }
            ClientMsg::StreamStop => {
                self.stop_stream(id);
                self.update_client(id);
            }
            ClientMsg::StreamUpdate { mut info } => {
                let Some(c) = self.clients.get_mut(&id) else {
                    return true;
                };
                if c.info.stream.is_some() {
                    info.title = sanitize(&info.title, 80);
                    c.info.stream = Some(info);
                    self.update_client(id);
                }
            }
            ClientMsg::StreamWatch { streamer } => self.watch(id, streamer),
            ClientMsg::StreamUnwatch { streamer } => self.unwatch(id, streamer),
            ClientMsg::StreamDecision { viewer, accept } => {
                let had = self
                    .clients
                    .get_mut(&id)
                    .map(|c| c.pending.remove(&viewer))
                    .unwrap_or(false);
                if !had {
                    return true;
                }
                if accept {
                    self.connect_peers(id, viewer);
                } else {
                    self.send_to(
                        viewer,
                        &ServerMsg::StreamDenied {
                            streamer: id,
                            reason: "Request declined".into(),
                        },
                    );
                }
            }
        }
        // the client may have been removed (kicked itself)
        self.clients.contains_key(&id)
    }

    // ------------------------------------------------------------ community helpers
    // ------------------------------------------------------------ room order (drag and drop)
    fn move_room(&mut self, id: u32, channel_id: u32, parent: Option<u32>, before: Option<u32>) {
        if !self.perm(id, PERM_REORDER_ROOMS) && !self.perm(id, PERM_ROOMS) {
            self.err(id, "You can't move rooms");
            return;
        }
        if !self.channels.contains_key(&channel_id) || before == Some(channel_id) {
            return;
        }
        if let Some(p) = parent {
            if !self.channels.contains_key(&p) || self.is_descendant(p, channel_id) {
                self.err(id, "A room can't go inside itself");
                return;
            }
            if self
                .channels
                .get(&p)
                .map(|c| spacer_kind(&c.info.name).is_some())
                .unwrap_or(false)
            {
                return;
            }
        }
        let before = before.filter(|b| {
            self.channels
                .get(b)
                .map(|c| c.info.parent == parent)
                .unwrap_or(false)
        });
        let mut sibs: Vec<(i32, u32)> = self
            .channels
            .values()
            .filter(|c| c.info.parent == parent && c.info.id != channel_id)
            .map(|c| (c.info.order, c.info.id))
            .collect();
        sibs.sort();
        let mut ids: Vec<u32> = sibs.into_iter().map(|(_, i)| i).collect();
        let at = before
            .and_then(|b| ids.iter().position(|x| *x == b))
            .unwrap_or(ids.len());
        ids.insert(at, channel_id);
        let mut changed = vec![];
        if let Some(ch) = self.channels.get_mut(&channel_id) {
            if ch.info.parent != parent {
                ch.info.parent = parent;
                changed.push(channel_id);
            }
        }
        for (i, cid) in ids.iter().enumerate() {
            if let Some(ch) = self.channels.get_mut(cid) {
                if ch.info.order != i as i32 {
                    ch.info.order = i as i32;
                    if !changed.contains(cid) {
                        changed.push(*cid);
                    }
                }
            }
        }
        for cid in &changed {
            self.broadcast_room(*cid, false);
        }
        if !changed.is_empty() {
            self.save_channels();
        }
    }

    // ------------------------------------------------------------ file rooms
    /// `id` sees `channel` and it is a file room
    fn files_room(&self, id: u32, channel: u32) -> bool {
        let (Some(c), Some(ch)) = (self.clients.get(&id), self.channels.get(&channel)) else {
            return false;
        };
        ch.info.kind == RoomKind::Files && self.can_see(c, &ch.info)
    }

    fn can_upload(&self, id: u32, channel: u32) -> bool {
        let (Some(c), Some(ch)) = (self.clients.get(&id), self.channels.get(&channel)) else {
            return false;
        };
        c.perms & PERM_FILES_ANYWHERE != 0
            || ch.info.upload_to.is_empty()
            || ch.info.upload_to.iter().any(|g| c.info.groups.contains(g))
    }

    fn file_owner_or_mod(&self, id: u32, channel: u32, file: u64) -> bool {
        let me = &self.clients[&id].info.identity;
        self.files
            .get(channel, file)
            .map(|f| &f.uploader_identity == me)
            .unwrap_or(false)
            || self.perm(id, PERM_MODERATE_POSTS)
            || self.perm(id, PERM_FILE_ROOMS)
    }

    fn quota(&self) -> u64 {
        self.cfg.files_quota_gb.saturating_mul(1 << 30)
    }

    /// The list to one client, or to everyone who has the room open.
    fn send_file_list(&self, to: Option<u32>, channel: u32) {
        let msg = Arc::new(encode(&ServerMsg::FileList {
            channel,
            files: self.files.list(channel),
            used: self.files.used(),
            quota: self.quota(),
        }));
        for c in self.clients.values() {
            let wanted = match to {
                Some(t) => c.info.id == t,
                None => c.viewing == Some(channel),
            };
            if wanted
                && self
                    .channels
                    .get(&channel)
                    .map(|ch| self.can_see(c, &ch.info))
                    .unwrap_or(false)
            {
                let _ = c.tx.send(msg.clone());
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn file_upload(
        &mut self,
        id: u32,
        channel: u32,
        upload: u32,
        name: String,
        total: u64,
        offset: u64,
        data: Vec<u8>,
    ) {
        let key = (id, upload);
        let fail = |s: &mut Self, m: &str| {
            if let Some(u) = s.uploads.remove(&key) {
                let _ = std::fs::remove_file(&u.tmp);
            }
            s.err(id, m);
            s.send_to(
                id,
                &ServerMsg::FileUploadAck {
                    upload,
                    received: 0,
                    done: true,
                },
            );
        };
        if offset == 0 {
            if !self.files_room(id, channel) || !self.can_upload(id, channel) {
                return fail(self, "You can't upload files to this room");
            }
            if total > self.cfg.max_file_mb.saturating_mul(1 << 20) {
                return fail(
                    self,
                    &format!(
                        "Files can be up to {} MB on this server",
                        self.cfg.max_file_mb
                    ),
                );
            }
            let pending: u64 = self.uploads.values().map(|u| u.total).sum();
            if self.files.used() + pending + total > self.quota() {
                return fail(self, "The server's file space is full");
            }
            if self.uploads.keys().filter(|k| k.0 == id).count() >= 4 {
                return fail(self, "Wait for your other uploads to finish");
            }
            let dir = self.files.room_dir(channel);
            let _ = std::fs::create_dir_all(&dir);
            let tmp = dir.join(format!(".up-{id}-{upload}"));
            let out = match std::fs::File::create(&tmp) {
                Ok(f) => f,
                Err(_) => return fail(self, "The server could not store the file"),
            };
            self.uploads.insert(
                key,
                Upload {
                    channel,
                    name: store::clean_file_name(&name),
                    total,
                    received: 0,
                    tmp,
                    out,
                },
            );
        }
        let Some(u) = self.uploads.get_mut(&key) else {
            return;
        };
        if u.channel != channel
            || offset != u.received
            || u.received + data.len() as u64 > u.total
            || data.len() > FILE_CHUNK
        {
            return fail(self, "The upload got mixed up, try again");
        }
        use std::io::Write;
        if u.out.write_all(&data).is_err() {
            return fail(self, "The server could not store the file");
        }
        crate::traffic::add(&crate::traffic::T.files_in, data.len());
        u.received += data.len() as u64;
        let (received, finished) = (u.received, u.received == u.total);
        if !finished {
            let ack = ServerMsg::FileUploadAck {
                upload,
                received,
                done: false,
            };
            // the upload limit: the app sends more only as answers come back
            let wait = crate::traffic::UP.reserve(data.len());
            match self.clients.get(&id) {
                Some(c) if !wait.is_zero() => self.jobs.push(Job::Later {
                    tx: c.tx.clone(),
                    frame: Arc::new(encode(&ack)),
                    wait,
                }),
                _ => self.send_to(id, &ack),
            }
            return;
        }
        let u = self.uploads.remove(&key).unwrap();
        drop(u.out);
        let me = &self.clients[&id].info;
        let entry = FileEntry {
            id: 0,
            name: u.name,
            size: u.total,
            uploader: me.nickname.clone(),
            uploader_identity: me.identity.clone(),
            ts: store::now(),
            downloads: 0,
        };
        match self.files.add(channel, &u.tmp, entry) {
            Ok(_) => {
                self.send_to(
                    id,
                    &ServerMsg::FileUploadAck {
                        upload,
                        received,
                        done: true,
                    },
                );
                self.send_file_list(Some(id), channel);
                self.send_file_list(None, channel);
                self.room_activity(channel, id);
            }
            Err(_) => {
                let _ = std::fs::remove_file(&u.tmp);
                self.err(id, "The server could not store the file");
            }
        }
    }

    fn notice(&self, id: u32, text: &str) {
        self.send_to(id, &ServerMsg::Notice { text: text.into() });
    }

    fn settings_link_previews(&self) -> bool {
        self.cfg.link_previews
    }

    /// `id` is in at least one of `groups`
    fn in_groups(&self, id: u32, groups: &[u32]) -> bool {
        self.clients
            .get(&id)
            .map(|c| groups.iter().any(|g| c.info.groups.contains(g)))
            .unwrap_or(false)
    }

    /// may post in an announcement room: "Post announcements", or one of the room's poster groups
    fn may_announce(&self, id: u32, channel: u32) -> bool {
        let post_to = self
            .channels
            .get(&channel)
            .map(|c| c.info.opts.post_to.clone())
            .unwrap_or_default();
        self.perm(id, PERM_ANNOUNCE) || self.in_groups(id, &post_to)
    }

    /// Sends the open thread again to everyone reading the forum.
    fn send_thread(&mut self, channel: u32, post: u64) {
        let f = self.community.forum(channel);
        let Some(p) = f.posts.iter().find(|p| p.id == post).cloned() else {
            return;
        };
        let replies = f.replies.get(&post).cloned().unwrap_or_default();
        let thread = Arc::new(encode(&ServerMsg::ForumThread {
            channel,
            post: p,
            replies,
        }));
        for c in self.clients.values().filter(|c| c.viewing == Some(channel)) {
            let _ = c.tx.send(thread.clone());
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn forum_save(
        &mut self,
        id: u32,
        channel: u32,
        post: Option<u64>,
        title: String,
        text: String,
        image: Option<String>,
        images: Vec<String>,
        tags: Vec<u32>,
        color: Option<[u8; 3]>,
    ) {
        if !self.forum_ok(id, channel) {
            return;
        }
        let opts = self
            .channels
            .get(&channel)
            .map(|c| c.info.opts.clone())
            .unwrap_or_default();
        let moderator = self.perm(id, PERM_MODERATE_POSTS);
        if post.is_none()
            && !moderator
            && !opts.post_to.is_empty()
            && !self.in_groups(id, &opts.post_to)
        {
            self.err(id, "Only some groups can start posts here");
            return;
        }
        let title = sanitize(&title, 120);
        let text: String = text.chars().take(MAX_POST).collect();
        if title.is_empty() {
            self.err(id, "The post needs a title");
            return;
        }
        let tags: Vec<u32> = tags
            .into_iter()
            .filter(|t| opts.tags.iter().any(|x| x.id == *t))
            .take(5)
            .collect();
        if opts.require_tag && tags.is_empty() && !opts.tags.is_empty() {
            self.err(id, "Pick at least one tag");
            return;
        }
        let image = image.filter(|h| self.assets.contains_key(h));
        let images: Vec<String> = images
            .into_iter()
            .filter(|h| self.assets.contains_key(h))
            .take(8)
            .collect();
        let me = self.clients[&id].info.clone();
        let t = store::now();
        let pid = match post {
            Some(pid) => {
                let f = self.community.forum(channel);
                let Some(p) = f.posts.iter_mut().find(|p| p.id == pid) else {
                    return;
                };
                if p.author_identity != me.identity && !moderator {
                    self.err(id, "You can only edit your own posts");
                    return;
                }
                p.title = title;
                p.text = text.clone();
                p.image = image;
                p.images = images;
                p.tags = tags;
                p.color = color;
                p.edited = t;
                p.preview = None;
                pid
            }
            None => {
                let pid = self.community.alloc();
                let p = ForumPost {
                    id: pid,
                    title,
                    author: me.nickname.clone(),
                    author_identity: me.identity.clone(),
                    ts: t,
                    text: text.clone(),
                    image,
                    images,
                    tags,
                    color,
                    last_activity: t,
                    ..Default::default()
                };
                self.community.forum(channel).posts.push(p);
                self.room_activity(channel, id);
                pid
            }
        };
        self.community.save_forum(channel);
        if self.settings_link_previews() {
            if let Some(url) = store::first_link(&text) {
                self.jobs.push(Job::Preview {
                    scope: None,
                    forum: Some((channel, pid)),
                    id: pid,
                    url,
                });
            }
        }
        self.send_forum_list(channel);
        if post.is_some() {
            self.send_thread(channel, pid);
        }
    }

    fn forum_ok(&self, id: u32, channel: u32) -> bool {
        self.channels
            .get(&channel)
            .map(|c| c.info.kind == RoomKind::Forum && self.can_see(&self.clients[&id], &c.info))
            .unwrap_or(false)
    }

    fn send_forum_list(&self, channel: u32) {
        let list = Arc::new(encode(&ServerMsg::ForumList {
            channel,
            posts: self.community.forum_list(channel),
        }));
        for c in self.clients.values().filter(|c| c.viewing == Some(channel)) {
            let _ = c.tx.send(list.clone());
        }
    }

    /// Who reads a scope: the whole server, a room (members + viewers), or two people.
    fn send_scope(&self, scope: ChatScope, msg: &ServerMsg) {
        let f = Arc::new(encode(msg));
        match scope {
            ChatScope::Server => {
                for c in self.clients.values() {
                    let _ = c.tx.send(f.clone());
                }
            }
            ChatScope::Channel(ch) => {
                for c in self
                    .clients
                    .values()
                    .filter(|c| c.info.channel_id == ch || c.viewing == Some(ch))
                {
                    let _ = c.tx.send(f.clone());
                }
            }
            ChatScope::Private(_) => {}
        }
    }

    /// Tells people named with @nick that they were mentioned (if they can see that room
    /// and aren't already reading it).
    fn notify_mentions(&self, author: u32, scope: ChatScope, msg: &ChatMessage) {
        let lower = msg.text.to_lowercase();
        if !lower.contains('@') {
            return;
        }
        let everyone = lower.contains("@everyone") || lower.contains("@todos");
        let may_everyone = self.perm(author, PERM_ANNOUNCE);
        let f = Arc::new(encode(&ServerMsg::Mentioned {
            scope,
            msg: msg.clone(),
        }));
        for c in self.clients.values() {
            if c.info.id == author {
                continue;
            }
            let named = lower.contains(&format!("@{}", c.info.nickname.to_lowercase()));
            if !(named || (everyone && may_everyone)) {
                continue;
            }
            let ok = match scope {
                ChatScope::Server => true,
                ChatScope::Channel(ch) => self
                    .channels
                    .get(&ch)
                    .map(|r| self.can_see(c, &r.info))
                    .unwrap_or(false),
                ChatScope::Private(_) => false,
            };
            if ok {
                let _ = c.tx.send(f.clone());
            }
        }
    }

    /// Messages that contain every word of `query`, in rooms this person can see.
    fn search(&self, id: u32, query: &str) -> Vec<(ChatScope, ChatMessage)> {
        let words: Vec<String> = query
            .to_lowercase()
            .split_whitespace()
            .take(6)
            .map(String::from)
            .collect();
        if words.is_empty() || words.iter().all(|w| w.chars().count() < 2) {
            return vec![];
        }
        let Some(me) = self.clients.get(&id) else {
            return vec![];
        };
        let mut scopes = vec![ChatScope::Server];
        for ch in self.channels.values() {
            if spacer_kind(&ch.info.name).is_none() && self.can_see(me, &ch.info) {
                scopes.push(ChatScope::Channel(ch.info.id));
            }
        }
        let mut hits = vec![];
        for sc in scopes {
            for m in self.community.history(sc) {
                let t = m.text.to_lowercase();
                if words.iter().all(|w| {
                    t.contains(w.as_str()) || m.from_name.to_lowercase().contains(w.as_str())
                }) {
                    hits.push((sc, m));
                }
            }
        }
        hits.sort_by(|a, b| b.1.ts.cmp(&a.1.ts));
        hits.truncate(50);
        hits
    }

    fn scope_allowed(&self, id: u32, scope: ChatScope) -> bool {
        match scope {
            ChatScope::Server => true,
            ChatScope::Channel(ch) => {
                let me = &self.clients[&id];
                (me.info.channel_id == ch || me.viewing == Some(ch))
                    && self
                        .channels
                        .get(&ch)
                        .map(|c| self.can_see(me, &c.info))
                        .unwrap_or(false)
            }
            ChatScope::Private(_) => true,
        }
    }

    /// Tells everyone who can see the room (and isn't reading it) that something new was written.
    /// What a home-page card shows of a page.
    fn preview(&self, channel: u32) -> Option<PagePreview> {
        let ch = self.channels.get(&channel)?;
        let short = |s: &str| -> String {
            let plain = plain_text(s);
            let one = plain.lines().next().unwrap_or("").trim();
            if one.chars().count() > 90 {
                format!("{}…", one.chars().take(90).collect::<String>())
            } else {
                one.to_string()
            }
        };
        Some(match ch.info.kind {
            RoomKind::Voice => return None,
            RoomKind::Text | RoomKind::Info => {
                let h = self.community.history(ChatScope::Channel(channel));
                let last = h.iter().rev().find(|m| {
                    !m.text.trim().is_empty() || !m.title.is_empty() || m.image.is_some()
                });
                PagePreview {
                    channel,
                    line: last
                        .map(|m| {
                            let body = if !m.title.is_empty() {
                                m.title.clone()
                            } else if m.text.trim().is_empty() {
                                "🖼".into()
                            } else {
                                m.text.clone()
                            };
                            if ch.info.kind == RoomKind::Info {
                                short(&body)
                            } else {
                                format!("{}: {}", m.from_name, short(&body))
                            }
                        })
                        .unwrap_or_default(),
                    count: h.len() as u32,
                    ts: last.map(|m| m.ts).unwrap_or(0),
                }
            }
            RoomKind::Forum => {
                let posts = self.community.forum_list(channel);
                let latest = posts.iter().max_by_key(|p| p.last_activity);
                PagePreview {
                    channel,
                    line: latest.map(|p| short(&p.title)).unwrap_or_default(),
                    count: posts.len() as u32,
                    ts: latest.map(|p| p.last_activity).unwrap_or(0),
                }
            }
            RoomKind::Files => {
                let files = self.files.list(channel);
                let latest = files.iter().max_by_key(|f| f.ts);
                PagePreview {
                    channel,
                    line: latest.map(|f| short(&f.name)).unwrap_or_default(),
                    count: files.len() as u32,
                    ts: latest.map(|f| f.ts).unwrap_or(0),
                }
            }
        })
    }

    /// Previews of every page this person can see.
    fn previews_for(&self, id: u32) -> Vec<PagePreview> {
        let Some(me) = self.clients.get(&id) else {
            return vec![];
        };
        self.channels
            .values()
            .filter(|c| c.info.kind != RoomKind::Voice && self.can_see(me, &c.info))
            .filter_map(|c| self.preview(c.info.id))
            .collect()
    }

    /// A page changed: its card, fresh, to everyone who can see it.
    fn push_preview(&self, channel: u32) {
        let (Some(ch), Some(p)) = (self.channels.get(&channel), self.preview(channel)) else {
            return;
        };
        let f = Arc::new(encode(&ServerMsg::Previews(vec![p])));
        for c in self.clients.values() {
            if self.can_see(c, &ch.info) {
                let _ = c.tx.send(f.clone());
            }
        }
    }

    fn room_activity(&self, channel: u32, author: u32) {
        self.push_preview(channel);
        let Some(ch) = self.channels.get(&channel) else {
            return;
        };
        let f = Arc::new(encode(&ServerMsg::RoomActivity { channel }));
        for c in self.clients.values() {
            if c.info.id != author
                && c.info.channel_id != channel
                && c.viewing != Some(channel)
                && self.can_see(c, &ch.info)
            {
                let _ = c.tx.send(f.clone());
            }
        }
    }

    fn chat(&mut self, id: u32, scope: ChatScope, text: String, image: Option<String>) {
        if self
            .clients
            .get(&id)
            .map(|c| self.gated(c))
            .unwrap_or(false)
        {
            self.err(id, "Accept the rules first");
            return;
        }
        let text = text.chars().take(MAX_CHAT).collect::<String>();
        let image = image.filter(|h| self.assets.contains_key(h));
        if text.trim().is_empty() && image.is_none() {
            return;
        }
        let me = self.clients[&id].info.clone();
        let scope = match scope {
            ChatScope::Channel(ch) => {
                if !self.scope_allowed(id, ChatScope::Channel(ch)) {
                    self.err(id, "Open the room first");
                    return;
                }
                let kind = self
                    .channels
                    .get(&ch)
                    .map(|c| c.info.kind)
                    .unwrap_or_default();
                if kind == RoomKind::Info && !self.may_announce(id, ch) {
                    self.err(id, "Only admins can post in announcement rooms");
                    return;
                }
                if kind == RoomKind::Forum {
                    self.err(id, "Start a post in forum rooms");
                    return;
                }
                ChatScope::Channel(ch)
            }
            ChatScope::Server => {
                // everyone reads the server chat; only some write in it
                if !self.perm(id, PERM_SERVER_CHAT) {
                    self.err(id, "Only some groups can write in the server chat");
                    return;
                }
                ChatScope::Server
            }
            s => s,
        };
        let msg = ChatMessage {
            id: self.community.alloc(),
            ts: store::now(),
            from: id,
            from_name: me.nickname.clone(),
            from_identity: me.identity.clone(),
            text: text.clone(),
            image,
            reactions: vec![],
            preview: None,
            ..Default::default()
        };
        match scope {
            ChatScope::Private(to) => {
                if !self.clients.contains_key(&to) {
                    self.err(id, "That person is not connected");
                    return;
                }
                self.send_to(
                    to,
                    &ServerMsg::Chat {
                        scope: ChatScope::Private(id),
                        msg: msg.clone(),
                    },
                );
                if to != id {
                    self.send_to(
                        id,
                        &ServerMsg::Chat {
                            scope: ChatScope::Private(to),
                            msg,
                        },
                    );
                }
                return;
            }
            ChatScope::Server | ChatScope::Channel(_) => {
                self.community.push(scope, msg.clone());
                self.send_scope(
                    scope,
                    &ServerMsg::Chat {
                        scope,
                        msg: msg.clone(),
                    },
                );
                if let ChatScope::Channel(ch) = scope {
                    self.room_activity(ch, id);
                }
                self.notify_mentions(id, scope, &msg);
            }
        }
        if self.settings_link_previews() {
            if let Some(url) = store::first_link(&text) {
                self.jobs.push(Job::Preview {
                    scope: Some(scope),
                    forum: None,
                    id: msg.id,
                    url,
                });
            }
        }
    }

    pub fn take_jobs(&mut self) -> Vec<Job> {
        std::mem::take(&mut self.jobs)
    }

    /// Called by main.rs when a link preview finished.
    pub fn apply_preview(
        &mut self,
        job: &Job,
        result: Result<(LinkPreview, Option<Vec<u8>>), String>,
    ) {
        let Job::Preview {
            scope, forum, id, ..
        } = job
        else {
            return;
        };
        let (mut p, thumb) = match result {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("link preview: {e}");
                return;
            }
        };
        if let Some(t) = thumb {
            p.image = self.store_asset(AssetPurpose::ChatImage, t).ok();
        }
        if let Some(s) = scope {
            if let Some(m) = self.community.get_mut(*s, *id) {
                m.preview = Some(p);
                let m = m.clone();
                self.community.touch(*s);
                self.send_scope(*s, &ServerMsg::ChatUpdated { scope: *s, msg: m });
            }
        } else if let Some((ch, pid)) = forum {
            if let Some(post) = self
                .community
                .forum(*ch)
                .posts
                .iter_mut()
                .find(|x| x.id == *pid)
            {
                post.preview = Some(p);
            }
            self.community.save_forum(*ch);
            self.send_forum_list(*ch);
        }
    }

    // ------------------------------------------------------------ groups
    fn set_groups(&mut self, id: u32, identity: String, groups: Vec<u32>) {
        if !self.perm(id, PERM_ASSIGN_GROUPS) {
            self.err(id, "You can't give groups");
            return;
        }
        let my = self.power(id);
        let top = my >= 100;
        let target_power = self
            .perms
            .power_for(&identity, &self.perms.groups_of(&identity));
        let me_ident = self.clients[&id].info.identity.clone();
        if target_power > my || (target_power >= my && !top) {
            self.err(
                id,
                "You can't change the groups of someone at your level or above",
            );
            return;
        }
        // a group can be given or taken only when it is below your level (SUPERADMIN gives anything)
        let own = me_ident == identity;
        let allowed = |g: &GroupInfo| g.power < my || (top && (own || g.power < 100));
        let current = self.perms.groups_of(&identity);
        let mut next: Vec<u32> = vec![];
        for g in &self.perms.groups {
            let had = current.contains(&g.id);
            let want = groups.contains(&g.id);
            if (had != want && !allowed(g)) || (want && g.id == GROUP_USER) {
                if had && g.id != GROUP_USER {
                    next.push(g.id);
                }
                continue;
            }
            if want {
                next.push(g.id);
            }
        }
        let names: Vec<String> = next
            .iter()
            .filter_map(|g| self.perms.group(*g).map(|g| g.name.clone()))
            .collect();
        let m = self.perms.members.entry(identity.clone()).or_default();
        let who = m.nickname.clone();
        m.groups = next;
        self.save_perms();
        self.audit(id, AuditKind::GroupsGiven, &who, &names.join(", "));
        let online: Vec<u32> = self
            .clients
            .values()
            .filter(|c| c.info.identity == identity)
            .map(|c| c.info.id)
            .collect();
        for c in online {
            self.refresh_client(c);
        }
        let all: Vec<String> = self
            .clients
            .values()
            .map(|c| c.info.identity.clone())
            .collect();
        self.send_to(id, &ServerMsg::Members(self.perms.member_list(&all)));
    }

    fn save_group(&mut self, id: u32, mut g: GroupInfo) {
        if !self.perm(id, PERM_GROUPS) {
            self.err(id, "Only SUPERADMIN can edit groups");
            return;
        }
        g.name = sanitize(&g.name, 24);
        if g.name.is_empty() {
            self.err(id, "The group needs a name");
            return;
        }
        if let Some(h) = &g.icon {
            if !self.assets.contains_key(h) {
                self.err(id, "Upload the icon first");
                return;
            }
        }
        g.perms &= PERM_ALL;
        g.power = g.power.min(99);
        let gname = g.name.clone();
        if g.id == 0 {
            g.id = self
                .perms
                .groups
                .iter()
                .map(|x| x.id)
                .max()
                .unwrap_or(10)
                .max(10)
                + 1;
            g.builtin = false;
            // a new group goes in by its level; after that people arrange it themselves
            let at = self
                .perms
                .groups
                .iter()
                .position(|x| x.power < g.power)
                .unwrap_or(self.perms.groups.len());
            self.perms.groups.insert(at, g);
        } else if let Some(x) = self.perms.groups.iter_mut().find(|x| x.id == g.id) {
            x.name = g.name;
            x.icon = g.icon;
            x.color = g.color;
            if x.id != GROUP_SUPERADMIN {
                x.perms = g.perms;
                x.power = g.power;
            }
        } else {
            return;
        }
        self.save_perms();
        self.audit(id, AuditKind::GroupSaved, &gname, "");
        self.broadcast(&ServerMsg::Groups(self.perms.groups.clone()));
        let ids: Vec<u32> = self.clients.keys().copied().collect();
        for c in ids {
            self.refresh_client(c);
        }
    }

    // ------------------------------------------------------------ spacer variables
    /// `{online}`, `{max}`, `{ip}`, `{name}`, `{uptime}`, `{time}` and `{rotate:a|b|c}`.
    fn resolve(&self, raw: &str, rotate_secs: u16) -> String {
        if !raw.contains('{') {
            return String::new();
        }
        let mut s = raw.to_string();
        if let Some(a) = s.find("{rotate:") {
            if let Some(b) = s[a..].find('}') {
                let inner = &s[a + 8..a + b];
                let parts: Vec<&str> = inner.split('|').collect();
                let every = rotate_secs.max(1) as u64;
                let pick = parts
                    [(self.started.elapsed().as_secs() / every) as usize % parts.len().max(1)]
                .to_string();
                s = format!("{}{}{}", &s[..a], pick, &s[a + b + 1..]);
            }
        }
        let up = self.started.elapsed().as_secs();
        let uptime = if up >= 86400 {
            format!("{}d {}h", up / 86400, up / 3600 % 24)
        } else {
            format!("{}h {:02}m", up / 3600, up / 60 % 60)
        };
        let t = store::now();
        s.replace(
            "{online}",
            &self.clients.values().filter(|c| !c.service).count().to_string(),
        )
            .replace("{max}", &self.settings.max_clients.to_string())
            .replace("{ip}", &self.cfg.public_address)
            .replace("{name}", &self.settings.name)
            .replace("{uptime}", &uptime)
            .replace(
                "{time}",
                &format!("{:02}:{:02}", t / 3600 % 24, t / 60 % 60),
            )
    }

    /// Recomputes the shown name; true when it changed.
    fn resolve_display(&mut self, channel: u32) -> bool {
        let Some(ch) = self.channels.get(&channel) else {
            return false;
        };
        let d = self.resolve(&ch.info.name, ch.info.rotate_secs);
        let ch = self.channels.get_mut(&channel).unwrap();
        if ch.info.display != d {
            ch.info.display = d;
            true
        } else {
            false
        }
    }

    /// Once a second: live spacer values.
    pub fn tick(&mut self) {
        let ids: Vec<u32> = self
            .channels
            .values()
            .filter(|c| c.info.name.contains('{'))
            .map(|c| c.info.id)
            .collect();
        for c in ids {
            if self.resolve_display(c) {
                self.broadcast_room(c, false);
            }
        }
    }

    fn move_client(&mut self, id: u32, channel: u32) {
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        let old = c.info.channel_id;
        if old == channel {
            return;
        }
        c.info.channel_id = channel;
        self.update_client(id);
        self.send_to(
            id,
            &ServerMsg::History {
                scope: ChatScope::Channel(channel),
                messages: self.community.history(ChatScope::Channel(channel)),
            },
        );
        // channel-only streams: viewers no longer sharing the channel are dropped
        self.enforce_channel_privacy(id);
        self.cleanup_temp(old);
    }

    fn enforce_channel_privacy(&mut self, id: u32) {
        let mut drop_pairs = vec![];
        if let Some(me) = self.clients.get(&id) {
            if matches!(
                me.info.stream.as_ref().map(|s| s.privacy),
                Some(StreamPrivacy::Channel)
            ) {
                for v in me.viewers.keys() {
                    if self.clients.get(v).map(|c| c.info.channel_id) != Some(me.info.channel_id) {
                        drop_pairs.push((*v, id));
                    }
                }
            }
            for s in me.watching.keys() {
                if let Some(sc) = self.clients.get(s) {
                    if matches!(
                        sc.info.stream.as_ref().map(|s| s.privacy),
                        Some(StreamPrivacy::Channel)
                    ) && sc.info.channel_id != me.info.channel_id
                    {
                        drop_pairs.push((id, *s));
                    }
                }
            }
        }
        for (v, s) in drop_pairs {
            self.unwatch(v, s);
            self.send_to(
                v,
                &ServerMsg::StreamDenied {
                    streamer: s,
                    reason: "You left the stream's channel".into(),
                },
            );
        }
    }

    fn cleanup_temp(&mut self, channel: u32) {
        let Some(ch) = self.channels.get(&channel) else {
            return;
        };
        if ch.info.permanent || channel == self.default_channel {
            return;
        }
        let occupied = self.clients.values().any(|c| c.info.channel_id == channel);
        let has_children = self
            .channels
            .values()
            .any(|c| c.info.parent == Some(channel));
        if !occupied && !has_children {
            let parent = ch.info.parent;
            self.channels.remove(&channel);
            self.community.drop_room(channel);
            self.broadcast(&ServerMsg::ChannelRemoved { id: channel });
            if let Some(p) = parent {
                self.cleanup_temp(p);
            }
        }
    }

    fn delete_channel_tree(&mut self, channel: u32) {
        let children: Vec<u32> = self
            .channels
            .values()
            .filter(|c| c.info.parent == Some(channel))
            .map(|c| c.info.id)
            .collect();
        for c in children {
            self.delete_channel_tree(c);
        }
        let inside: Vec<u32> = self
            .clients
            .values()
            .filter(|c| c.info.channel_id == channel)
            .map(|c| c.info.id)
            .collect();
        let def = self.default_channel;
        for cid in inside {
            if let Some(c) = self.clients.get_mut(&cid) {
                c.info.channel_id = def;
            }
            self.update_client(cid);
        }
        self.channels.remove(&channel);
        self.community.drop_room(channel);
        self.files.drop_room(channel);
        self.uploads.retain(|_, u| u.channel != channel);
        self.broadcast(&ServerMsg::ChannelRemoved { id: channel });
    }

    // ------------------------------------------------------------ streams
    fn stop_stream(&mut self, id: u32) {
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        let viewers: Vec<(u32, u64)> = c.viewers.drain().collect();
        let pending: Vec<u32> = c.pending.drain().collect();
        c.info.stream = None;
        for (v, session) in viewers {
            if let Some(vc) = self.clients.get_mut(&v) {
                vc.watching.remove(&id);
            }
            self.send_to(v, &ServerMsg::StreamPeerClosed { peer: id, session });
        }
        for v in pending {
            self.send_to(
                v,
                &ServerMsg::StreamDenied {
                    streamer: id,
                    reason: "Stream ended".into(),
                },
            );
        }
    }

    fn watch(&mut self, viewer: u32, streamer: u32) {
        if viewer == streamer {
            return;
        }
        let Some(s) = self.clients.get(&streamer) else {
            self.send_to(
                viewer,
                &ServerMsg::StreamDenied {
                    streamer,
                    reason: "User does not exist".into(),
                },
            );
            return;
        };
        let Some(info) = s.info.stream.clone() else {
            self.send_to(
                viewer,
                &ServerMsg::StreamDenied {
                    streamer,
                    reason: "Not streaming".into(),
                },
            );
            return;
        };
        if s.viewers.contains_key(&viewer) {
            return;
        }
        if info.viewer_limit > 0 && s.viewers.len() as u32 >= info.viewer_limit {
            self.send_to(
                viewer,
                &ServerMsg::StreamDenied {
                    streamer,
                    reason: "Viewer limit reached".into(),
                },
            );
            return;
        }
        let vch = self.clients.get(&viewer).map(|c| c.info.channel_id);
        match info.privacy {
            StreamPrivacy::Public => self.connect_peers(streamer, viewer),
            StreamPrivacy::Channel => {
                if vch == Some(s.info.channel_id) {
                    self.connect_peers(streamer, viewer)
                } else {
                    self.send_to(
                        viewer,
                        &ServerMsg::StreamDenied {
                            streamer,
                            reason: "Only for people in the same channel".into(),
                        },
                    );
                }
            }
            // friends: the streamer's app knows its friends and answers by itself
            StreamPrivacy::Private | StreamPrivacy::Friends => {
                let name = self
                    .clients
                    .get(&viewer)
                    .map(|c| c.info.nickname.clone())
                    .unwrap_or_default();
                self.clients
                    .get_mut(&streamer)
                    .unwrap()
                    .pending
                    .insert(viewer);
                self.send_to(
                    streamer,
                    &ServerMsg::StreamWatchRequest {
                        viewer,
                        viewer_name: name,
                    },
                );
            }
        }
    }

    fn connect_peers(&mut self, streamer: u32, viewer: u32) {
        if !self.clients.contains_key(&streamer) || !self.clients.contains_key(&viewer) {
            return;
        }
        let session: u64 = rand::thread_rng().gen();
        // the two apps encrypt the live with this; only they and the server know it
        let key = secure::random_key();
        let (s_pub, s_loc) = {
            let s = self.clients.get_mut(&streamer).unwrap();
            s.viewers.insert(viewer, session);
            (s.p2p_addr, s.p2p_local.clone())
        };
        let (v_pub, v_loc) = {
            let v = self.clients.get_mut(&viewer).unwrap();
            v.watching.insert(streamer, session);
            (v.p2p_addr, v.p2p_local.clone())
        };
        info!("P2P #{streamer} -> #{viewer}: {:?} <-> {:?}", s_pub, v_pub);
        self.send_to(
            streamer,
            &ServerMsg::StreamPeer {
                peer: viewer,
                session,
                role: PeerRole::Streamer,
                public_addr: v_pub,
                local_addrs: v_loc,
                key,
            },
        );
        self.send_to(
            viewer,
            &ServerMsg::StreamPeer {
                peer: streamer,
                session,
                role: PeerRole::Viewer,
                public_addr: s_pub,
                local_addrs: s_loc,
                key,
            },
        );
    }

    fn unwatch(&mut self, viewer: u32, streamer: u32) {
        let session = self
            .clients
            .get_mut(&viewer)
            .and_then(|c| c.watching.remove(&streamer));
        if let Some(s) = self.clients.get_mut(&streamer) {
            s.pending.remove(&viewer);
            if let Some(sess) = s.viewers.remove(&viewer).or(session) {
                self.send_to(
                    streamer,
                    &ServerMsg::StreamPeerClosed {
                        peer: viewer,
                        session: sess,
                    },
                );
            }
        }
    }
}

fn sanitize(s: &str, max: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Longest announcement or forum post.
const MAX_POST: usize = 8000;

fn short_text(t: &str, n: usize) -> String {
    let one = t
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim_start_matches(['#', ' ']);
    one.chars().take(n).collect()
}

/// Keeps room options within sane sizes.
fn clean_opts(mut o: RoomOptions) -> RoomOptions {
    o.guidelines = o.guidelines.chars().take(2000).collect();
    o.tags.truncate(24);
    let mut next = o.tags.iter().map(|t| t.id).max().unwrap_or(0);
    let mut seen = std::collections::HashSet::new();
    for t in &mut o.tags {
        t.name = sanitize(&t.name, 24);
        t.emoji = t.emoji.chars().take(2).collect();
        if t.id == 0 || !seen.insert(t.id) {
            next += 1;
            t.id = next;
            seen.insert(t.id);
        }
    }
    o.tags.retain(|t| !t.name.is_empty());
    o.post_to.truncate(32);
    o.reply_to.truncate(32);
    o.talk_to.truncate(32);
    o
}

/// Chat markup as plain words, for previews: `**b**`, `~~s~~`, `||spoiler||` and
/// backticks lose their marks, `[text](link)` keeps its text, `[[link | Button]]` its label.
fn plain_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        if rest.starts_with("[[") {
            if let Some(end) = rest.find("]]") {
                let inner = &rest[2..end];
                let label = inner.rsplit_once('|').map(|(_, l)| l).unwrap_or(inner);
                out.push_str(label.trim());
                i += end + 2;
                continue;
            }
        }
        if rest.starts_with('[') {
            if let Some(close) = rest.find("](") {
                if let Some(end) = rest[close..].find(')') {
                    out.push_str(&rest[1..close]);
                    i += close + end + 1;
                    continue;
                }
            }
        }
        if rest.starts_with("**")
            || rest.starts_with("~~")
            || rest.starts_with("||")
            || rest.starts_with("__")
        {
            i += 2;
            continue;
        }
        if b[i] == b'`' {
            i += 1;
            continue;
        }
        let ch = rest.chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[cfg(test)]
mod plain_tests {
    #[test]
    fn markup_goes_away_in_previews() {
        assert_eq!(
            super::plain_text("~~lag~~ not **anymore** ||x||"),
            "lag not anymore x"
        );
        assert_eq!(
            super::plain_text("see [the docs](https://x.y) and `code`"),
            "see the docs and code"
        );
        assert_eq!(
            super::plain_text("[[https://a.b | Download]] now"),
            "Download now"
        );
    }
}
