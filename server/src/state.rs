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
            relay: !matches!(env("S2M_RELAY", "true").to_lowercase().as_str(), "false" | "0" | "no" | "off"),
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
}

struct Channel {
    info: ChannelInfo,
    password: String,
}

struct Client {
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
    cfg: Config,
    assets: HashMap<String, Asset>,
    logo: Option<String>,
    banner: Option<String>,
    clients: HashMap<u32, Client>,
    channels: BTreeMap<u32, Channel>,
    tokens: HashMap<u64, u32>,
    default_channel: u32,
    next_client: u32,
    next_channel: u32,
}

impl State {
    pub fn new(cfg: Config) -> Self {
        let mut s = Self {
            cfg,
            assets: HashMap::new(),
            logo: None,
            banner: None,
            clients: HashMap::new(),
            channels: BTreeMap::new(),
            tokens: HashMap::new(),
            default_channel: 1,
            next_client: 1,
            next_channel: 1,
        };
        s.load_channels();
        s.logo = s.load_asset(s.cfg.logo.clone(), "logo", &["png", "webp", "jpg", "gif"], 1024 * 1024);
        s.banner = s.load_asset(s.cfg.banner.clone(), "banner", &["gif", "webp", "png", "jpg"], 3 * 1024 * 1024);
        s
    }

    /// Loads an image from an explicit path or from `<data>/<stem>.<ext>`.
    fn load_asset(&mut self, explicit: Option<PathBuf>, stem: &str, exts: &[&str], max: usize) -> Option<String> {
        let path = explicit.or_else(|| {
            exts.iter().map(|e| self.cfg.data_dir.join(format!("{stem}.{e}"))).find(|p| p.exists())
        })?;
        let data = match std::fs::read(&path) {
            Ok(d) => d,
            Err(e) => {
                tracing::warn!("could not read {}: {e}", path.display());
                return None;
            }
        };
        if data.len() > max {
            tracing::warn!("{} is larger than {} KB, ignoring it", path.display(), max / 1024);
            return None;
        }
        let mime = match path.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref() {
            Some("gif") => "image/gif",
            Some("webp") => "image/webp",
            Some("jpg") | Some("jpeg") => "image/jpeg",
            _ => "image/png",
        };
        let hash = content_hash(&data);
        info!("{stem}: {} ({} KB)", path.display(), data.len() / 1024);
        self.assets.insert(hash.clone(), Asset { mime: mime.into(), data: Arc::new(data) });
        Some(hash)
    }

    pub fn asset(&self, hash: &str) -> Option<(String, Arc<Vec<u8>>)> {
        self.assets.get(hash).map(|a| (a.mime.clone(), a.data.clone()))
    }

    pub fn query(&self) -> ServerQuery {
        ServerQuery {
            name: self.cfg.name.clone(),
            description: self.cfg.description.clone(),
            tags: self.cfg.tags.clone(),
            online: self.clients.len() as u32,
            max: self.cfg.max_clients as u32,
            has_password: !self.cfg.password.is_empty(),
            logo: self.logo.clone(),
            banner: self.banner.clone(),
            version: env!("CARGO_PKG_VERSION").into(),
            protocol: PROTOCOL_VERSION,
            relay: self.cfg.relay,
        }
    }

    /// Where to forward a relayed P2P packet: the other side of `session`.
    pub fn relay_target(&mut self, token: u64, from: SocketAddr, session: u64, len: usize) -> Option<SocketAddr> {
        if !self.cfg.relay {
            return None;
        }
        let id = *self.tokens.get(&token)?;
        let me = self.clients.get_mut(&id)?;
        me.p2p_addr = Some(from); // follow NAT rebinding
        me.stats.relay_bytes.fetch_add(len as u64, Ordering::Relaxed);
        let other = me
            .viewers
            .iter()
            .find(|(_, s)| **s == session)
            .map(|(v, _)| *v)
            .or_else(|| me.watching.iter().find(|(_, s)| **s == session).map(|(st, _)| *st))?;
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
        if version != PROTOCOL_VERSION {
            return Err(format!(
                "Incompatible version (server {PROTOCOL_VERSION}, client {version}). Please update the client."
            ));
        }
        if !self.cfg.password.is_empty() && server_password != self.cfg.password {
            return Err("Wrong server password".into());
        }
        if self.clients.len() >= self.cfg.max_clients {
            return Err("Server is full".into());
        }
        let is_admin =
            !self.cfg.admin_password.is_empty() && admin_password == self.cfg.admin_password;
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
            identity: identity.chars().take(128).collect(),
            channel_id: self.default_channel,
            input_muted: false,
            output_muted: false,
            away: false,
            away_message: String::new(),
            is_admin,
            stream: None,
        };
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
            },
        );
        let welcome = ServerMsg::Welcome {
            client_id: id,
            udp_token: token,
            info: self.query(),
            server_name: self.cfg.name.clone(),
            welcome_message: self.cfg.welcome.clone(),
            is_admin,
            default_channel: self.default_channel,
            channels: self.channels.values().map(|c| c.info.clone()).collect(),
            clients: self.clients.values().map(|c| c.info.clone()).collect(),
        };
        self.send_to(id, &welcome);
        let joined = ServerMsg::ClientJoined(info);
        let f = Arc::new(encode(&joined));
        for (cid, c) in &self.clients {
            if *cid != id {
                let _ = c.tx.send(f.clone());
            }
        }
        Ok(id)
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
            loss_out_pct: if sent + lost > 0 { lost as f32 * 100.0 / (sent + lost) as f32 } else { 0.0 },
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
        if let Some(c) = self.clients.remove(&id) {
            self.tokens.remove(&c.token);
            self.broadcast(&ServerMsg::ClientLeft {
                id,
                reason: reason.to_string(),
            });
            self.cleanup_temp(c.info.channel_id);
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

    pub fn voice_targets(
        &self,
        token: u64,
        from: SocketAddr,
        seq: u16,
        len: usize,
        out: &mut Vec<SocketAddr>,
    ) -> Option<u32> {
        let id = *self.tokens.get(&token)?;
        let me = self.clients.get(&id)?;
        if me.voice_addr != Some(from) || me.info.input_muted {
            return None;
        }
        // counters: packet = [kind][token u64][seq u16][flags][opus]
        let st = &me.stats;
        st.sent_pkts.fetch_add(1, Ordering::Relaxed);
        st.sent_bytes.fetch_add(len as u64, Ordering::Relaxed);
        st.last_talk_ms.store(me.connected.elapsed().as_millis().max(1) as u64, Ordering::Relaxed);
        let next = st.next_seq.swap(seq as u32 + 1, Ordering::Relaxed);
        if next != 0 {
            let gap = (seq as u32 + 0x10000 - (next & 0xFFFF)) & 0xFFFF;
            if (1..64).contains(&gap) {
                st.lost.fetch_add(gap as u64, Ordering::Relaxed);
            }
        }
        let ch = me.info.channel_id;
        for c in self.clients.values() {
            if c.info.id != id && c.info.channel_id == ch && !c.info.output_muted {
                if let Some(a) = c.voice_addr {
                    out.push(a);
                    c.stats.recv_pkts.fetch_add(1, Ordering::Relaxed);
                    c.stats.recv_bytes.fetch_add(len as u64 - 5, Ordering::Relaxed);
                }
            }
        }
        Some(id)
    }

    // ------------------------------------------------------------ comandos
    /// returns false to disconnect the client
    pub fn handle(&mut self, id: u32, msg: ClientMsg) -> bool {
        let is_admin = self
            .clients
            .get(&id)
            .map(|c| c.info.is_admin)
            .unwrap_or(false);
        match msg {
            ClientMsg::Hello { .. } | ClientMsg::FetchAsset { .. } => {}
            ClientMsg::Ping { t } => self.send_to(id, &ServerMsg::Pong { t }),
            ClientMsg::Device(mut d) => {
                let cut = |x: &mut String| *x = x.chars().take(80).collect();
                cut(&mut d.os);
                cut(&mut d.client);
                cut(&mut d.kind);
                cut(&mut d.arch);
                if let Some(c) = self.clients.get_mut(&id) {
                    c.device = Some(d);
                }
            }
            ClientMsg::NetStats { rtt_ms, voice_loss_pct } => {
                if let Some(c) = self.clients.get_mut(&id) {
                    c.rtt_ms = Some(rtt_ms.min(60_000));
                    c.loss_in_pct = voice_loss_pct.is_finite().then_some(voice_loss_pct.clamp(0.0, 100.0));
                }
            }
            ClientMsg::Inspect { id: target } => {
                // device, IP and network data are private: admins only
                // (with groups: SUPERADMIN and ADMIN, never MOD or below)
                if !is_admin {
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
                let Some(ch) = self.channels.get(&channel_id) else {
                    self.err(id, "Channel does not exist");
                    return true;
                };
                if spacer_kind(&ch.info.name).is_some() {
                    return true;
                }
                if !is_admin && !ch.password.is_empty() && ch.password != password {
                    self.err(id, "Wrong channel password");
                    return true;
                }
                if ch.info.max_clients > 0 && !is_admin {
                    let n = self
                        .clients
                        .values()
                        .filter(|c| c.info.channel_id == channel_id)
                        .count();
                    if n as u32 >= ch.info.max_clients {
                        self.err(id, "Channel is full");
                        return true;
                    }
                }
                self.move_client(id, channel_id);
            }
            ClientMsg::CreateChannel {
                name,
                parent,
                topic,
                password,
                permanent,
                max_clients,
            } => {
                let name = sanitize(&name, 40);
                if name.is_empty() {
                    self.err(id, "Invalid name");
                    return true;
                }
                if spacer_kind(&name).is_some() && !is_admin {
                    self.err(id, "No permission");
                    return true;
                }
                if permanent && !is_admin {
                    self.err(id, "Only admins can create permanent channels");
                    return true;
                }
                if let Some(p) = parent {
                    if !self.channels.contains_key(&p) {
                        self.err(id, "Parent channel does not exist");
                        return true;
                    }
                }
                if self
                    .channels
                    .values()
                    .any(|c| c.info.parent == parent && c.info.name.eq_ignore_ascii_case(&name))
                {
                    self.err(id, "A channel with that name already exists");
                    return true;
                }
                let cid = self.alloc_channel();
                let order = self
                    .channels
                    .values()
                    .filter(|c| c.info.parent == parent)
                    .count() as i32;
                let info = ChannelInfo {
                    id: cid,
                    parent,
                    name,
                    topic: sanitize(&topic, 200),
                    has_password: !password.is_empty(),
                    permanent,
                    order,
                    max_clients,
                };
                self.channels.insert(
                    cid,
                    Channel {
                        info: info.clone(),
                        password,
                    },
                );
                self.broadcast(&ServerMsg::ChannelAdded(info));
                if permanent {
                    self.save_channels();
                }
                self.move_client(id, cid);
            }
            ClientMsg::EditChannel {
                channel_id,
                name,
                topic,
                password,
                max_clients,
            } => {
                let Some(ch) = self.channels.get_mut(&channel_id) else {
                    return true;
                };
                let in_it = self
                    .clients
                    .get(&id)
                    .map(|c| c.info.channel_id == channel_id)
                    .unwrap_or(false);
                if !is_admin && (ch.info.permanent || !in_it) {
                    self.err(id, "No permission");
                    return true;
                }
                let n = sanitize(&name, 40);
                if !n.is_empty() {
                    ch.info.name = n;
                }
                ch.info.topic = sanitize(&topic, 200);
                ch.info.max_clients = max_clients;
                if let Some(p) = password {
                    ch.info.has_password = !p.is_empty();
                    ch.password = p;
                }
                let info = ch.info.clone();
                self.broadcast(&ServerMsg::ChannelUpdated(info.clone()));
                if info.permanent {
                    self.save_channels();
                }
            }
            ClientMsg::DeleteChannel { channel_id } => {
                let Some(ch) = self.channels.get(&channel_id) else {
                    return true;
                };
                if channel_id == self.default_channel {
                    self.err(id, "You can't delete the default channel");
                    return true;
                }
                if !is_admin && ch.info.permanent {
                    self.err(id, "No permission");
                    return true;
                }
                let permanent = ch.info.permanent;
                self.delete_channel_tree(channel_id);
                if permanent {
                    self.save_channels();
                }
            }
            ClientMsg::Chat { scope, text } => {
                let text = text.chars().take(MAX_CHAT).collect::<String>();
                if text.trim().is_empty() {
                    return true;
                }
                let me = &self.clients[&id].info;
                let from_name = me.nickname.clone();
                match scope {
                    ChatScope::Server => self.broadcast(&ServerMsg::Chat {
                        scope,
                        from: id,
                        from_name,
                        text,
                    }),
                    ChatScope::Channel(_) => {
                        let ch = me.channel_id;
                        let m = ServerMsg::Chat {
                            scope: ChatScope::Channel(ch),
                            from: id,
                            from_name,
                            text,
                        };
                        let f = Arc::new(encode(&m));
                        for c in self.clients.values().filter(|c| c.info.channel_id == ch) {
                            let _ = c.tx.send(f.clone());
                        }
                    }
                    ChatScope::Private(to) => {
                        if !self.clients.contains_key(&to) {
                            self.err(id, "User is not connected");
                            return true;
                        }
                        self.send_to(
                            to,
                            &ServerMsg::Chat {
                                scope: ChatScope::Private(id),
                                from: id,
                                from_name: from_name.clone(),
                                text: text.clone(),
                            },
                        );
                        if to != id {
                            self.send_to(
                                id,
                                &ServerMsg::Chat {
                                    scope: ChatScope::Private(to),
                                    from: id,
                                    from_name,
                                    text,
                                },
                            );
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
            ClientMsg::SetNickname { nickname } => {
                let n = self.unique_nick(&sanitize(&nickname, MAX_NICK), Some(id));
                if n.is_empty() {
                    return true;
                }
                self.clients.get_mut(&id).unwrap().info.nickname = n;
                self.update_client(id);
            }
            ClientMsg::Kick { client_id, reason } => {
                if !is_admin {
                    self.err(id, "No permission");
                    return true;
                }
                self.send_to(
                    client_id,
                    &ServerMsg::Disconnect {
                        reason: format!("Kicked: {reason}"),
                    },
                );
                // the socket closes when the writer finishes; remove from state now
                self.remove_client(client_id, &format!("kicked ({reason})"));
            }
            ClientMsg::Move {
                client_id,
                channel_id,
            } => {
                if !is_admin {
                    self.err(id, "No permission");
                    return true;
                }
                if self.channels.contains_key(&channel_id) && self.clients.contains_key(&client_id)
                {
                    self.move_client(client_id, channel_id);
                }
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
            StreamPrivacy::Private => {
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
