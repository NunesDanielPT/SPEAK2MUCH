//! `speak2much-server seed-demo`: turns a running server into a showcase.
//!
//! It runs next to the server (in Docker: `docker exec <container> speak2much-server
//! seed-demo`), logs in as an admin with the token the server writes at every start
//! (`<data>/local-admin-token`) and builds everything the way an admin would in the
//! app: groups with icons, rooms of every kind with banners, announcements, a forum
//! with tags and replies, files, chat with links and reactions, an invite link and
//! bot accounts. A few demo people ("Ana", "Leo"…) write and react so it looks alive.
//!
//! Rooms that already exist (same name) are kept as they are. It runs once; run it
//! again with `--again`.

mod art;

use crate::state::Config;
use anyhow::{bail, Context, Result};
use s2m_proto::*;
use std::net::TcpStream;
use std::path::Path;
use std::time::{Duration, Instant};

const TOKEN_FILE: &str = "local-admin-token";
const DONE_FILE: &str = "demo-seeded";
const SEED_FILE: &str = "demo-identities";
const BOTS_FILE: &str = "demo-bots.yml";
/// Room banners: a strip about a quarter of the old height (16:1.2).
const BANNER_W: u32 = 1600;
const BANNER_H: u32 = 120;
static REFRESH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Makes the local admin token for this run of the server (only readable by the
/// server's own user); tools next to the server log in with it.
pub fn make_local_token(dir: &Path) -> String {
    use rand::Rng;
    let t: String = (0..40)
        .map(|_| {
            char::from(b"abcdefghijklmnopqrstuvwxyz0123456789"[rand::thread_rng().gen_range(0..36)])
        })
        .collect();
    let t = format!("local-{t}");
    let _ = std::fs::create_dir_all(dir);
    let p = dir.join(TOKEN_FILE);
    if std::fs::write(&p, &t).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
        }
    }
    t
}

type Tcp = secure::SyncChannel<TcpStream>;

/// One logged-in connection (the builder or a demo person).
struct Conn {
    s: Tcp,
    id: u32,
    nick: String,
    channels: Vec<ChannelInfo>,
    groups: Vec<GroupInfo>,
    settings: ServerSettings,
    ping: u64,
}

impl Conn {
    fn connect(
        port: u16,
        secret: &str,
        nick: &str,
        server_pw: &str,
        admin_pw: &str,
    ) -> Result<Self> {
        let st = TcpStream::connect(("127.0.0.1", port))
            .with_context(|| format!("no server on 127.0.0.1:{port}"))?;
        st.set_read_timeout(Some(Duration::from_secs(20)))?;
        let key = secure::identity_key(secret);
        let (mut s, _) = secure::SyncChannel::client_as(st, Some(&key))?;
        s.write_frame(&encode(&ClientMsg::Hello {
            version: PROTOCOL_VERSION,
            nickname: nick.into(),
            identity: String::new(),
            server_password: server_pw.into(),
            admin_password: admin_pw.into(),
        }))?;
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            match decode::<ServerMsg>(&s.read_frame()?).context("bad message")? {
                ServerMsg::Welcome {
                    client_id,
                    channels,
                    groups,
                    settings,
                    clients,
                    ..
                } => {
                    let nick = clients
                        .iter()
                        .find(|c| c.id == client_id)
                        .map(|c| c.nickname.clone())
                        .unwrap_or_else(|| nick.into());
                    return Ok(Self {
                        s,
                        id: client_id,
                        nick,
                        channels,
                        groups,
                        settings,
                        ping: 1,
                    });
                }
                ServerMsg::Disconnect { reason } => bail!("{nick}: the server said no: {reason}"),
                _ => {}
            }
        }
        bail!("{nick}: no welcome from the server")
    }

    fn send(&mut self, m: ClientMsg) -> Result<()> {
        self.s.write_frame(&encode(&m))?;
        Ok(())
    }

    /// Next message, keeping the room and group lists up to date.
    fn recv(&mut self) -> Result<ServerMsg> {
        let m: ServerMsg = decode(&self.s.read_frame()?).context("bad message")?;
        match &m {
            ServerMsg::ChannelAdded(c) | ServerMsg::ChannelUpdated(c) => {
                self.channels.retain(|x| x.id != c.id);
                self.channels.push(c.clone());
            }
            ServerMsg::ChannelRemoved { id } => self.channels.retain(|x| x.id != *id),
            ServerMsg::Channels(list) => self.channels = list.clone(),
            ServerMsg::Groups(g) => self.groups = g.clone(),
            ServerMsg::ServerUpdated { settings } => self.settings = settings.clone(),
            ServerMsg::Disconnect { reason } => bail!("{}: disconnected: {reason}", self.nick),
            _ => {}
        }
        Ok(m)
    }

    /// Reads until `f` picks a message; a server error ends the wait with that error.
    fn wait<T>(&mut self, what: &str, mut f: impl FnMut(&ServerMsg) -> Option<T>) -> Result<T> {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            let m = self.recv()?;
            if let ServerMsg::Error { message } = &m {
                bail!("{what}: {message}");
            }
            if let Some(t) = f(&m) {
                return Ok(t);
            }
        }
        bail!("{what}: no answer")
    }

    /// Waits until the server has handled everything sent so far.
    fn sync(&mut self) -> Result<()> {
        self.ping += 1;
        let t = self.ping;
        self.send(ClientMsg::Ping { t })?;
        let mut err = None;
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            match self.recv()? {
                ServerMsg::Pong { t: x } if x == t => {
                    return match err {
                        Some(e) => bail!("{e}"),
                        None => Ok(()),
                    }
                }
                ServerMsg::Error { message } => err = Some(message),
                _ => {}
            }
        }
        bail!("the server stopped answering")
    }

    fn upload(&mut self, purpose: AssetPurpose, data: Vec<u8>) -> Result<String> {
        self.send(ClientMsg::UploadAsset { purpose, data })?;
        self.wait("upload", |m| match m {
            ServerMsg::AssetStored { purpose: p, hash } if *p == purpose => Some(hash.clone()),
            _ => None,
        })
    }

    fn room_id(&self, name: &str) -> Option<u32> {
        self.channels
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(name))
            .map(|c| c.id)
    }

    fn group_id(&self, name: &str) -> Option<u32> {
        self.groups
            .iter()
            .find(|g| g.name.eq_ignore_ascii_case(name))
            .map(|g| g.id)
    }

    fn view(&mut self, room: u32) -> Result<()> {
        self.send(ClientMsg::ViewRoom {
            channel: Some(room),
        })?;
        self.sync()
    }

    /// Writes in a chat and returns the message id.
    fn say(&mut self, scope: ChatScope, text: &str, image: Option<String>) -> Result<u64> {
        let me = self.id;
        self.send(ClientMsg::Chat {
            scope,
            text: text.into(),
            image,
        })?;
        let want: String = text.chars().take(MAX_CHAT).collect();
        let r = self.wait("chat", |m| match m {
            ServerMsg::Chat { scope: s, msg }
                if *s == scope && msg.from == me && msg.text == want =>
            {
                Some(msg.id)
            }
            _ => None,
        });
        std::thread::sleep(Duration::from_millis(120));
        r
    }

    fn react(&mut self, scope: ChatScope, id: u64, emoji: &str) -> Result<()> {
        self.send(ClientMsg::React {
            scope,
            id,
            emoji: emoji.into(),
        })?;
        self.sync()
    }
}

/// What a new room looks like (everything not given stays at the default).
#[derive(Default)]
struct Room {
    name: &'static str,
    icon: &'static str,
    kind: RoomKind,
    parent: Option<u32>,
    topic: String,
    description: String,
    password: &'static str,
    max: u32,
    banner: Option<(&'static str, &'static str, art::Rgb, art::Rgb)>,
    visible_to: Vec<u32>,
    upload_to: Vec<u32>,
    rotate: u16,
    opts: RoomOptions,
}

/// Only some banners get the monkey, so the list doesn't look the same everywhere.
fn monkey_for(name: &str) -> bool {
    matches!(name, "Announcements" | "Game Lobby" | "Music")
}

/// Creates the room (or finds the one with that name) and returns its id.
fn room(a: &mut Conn, r: Room) -> Result<u32> {
    // a thin strip, like a divider in the room list (the app keeps its proportions)
    let draw = |a: &mut Conn, (t, s, c1, c2): (&str, &str, art::Rgb, art::Rgb)| {
        a.upload(
            AssetPurpose::RoomBanner,
            art::banner(BANNER_W, BANNER_H, t, s, c1, c2, monkey_for(r.name)),
        )
    };
    if let Some(id) = a.room_id(r.name) {
        // --banners: only give the demo rooms their banners again
        if REFRESH.load(std::sync::atomic::Ordering::Relaxed) {
            if let (Some(b), Some(c)) = (r.banner, a.channels.iter().find(|c| c.id == id).cloned())
            {
                let hash = draw(a, b)?;
                a.send(ClientMsg::EditChannel {
                    channel_id: id,
                    name: c.name.clone(),
                    topic: c.topic.clone(),
                    password: None,
                    max_clients: c.max_clients,
                    kind: c.kind,
                    description: c.description.clone(),
                    icon: c.icon.clone(),
                    banner: Some(Some(hash)),
                    parent: None,
                    order: None,
                    visible_to: None,
                    rotate_secs: c.rotate_secs,
                    upload_to: None,
                    opts: None,
                })?;
                a.sync()?;
                println!("  ~ {} (new banner)", r.name);
            }
            return Ok(id);
        }
        println!("  = {} (already there, kept)", r.name);
        return Ok(id);
    }
    if REFRESH.load(std::sync::atomic::Ordering::Relaxed) {
        bail!("not on this server");
    }
    let banner = match r.banner {
        Some(b) => Some(draw(a, b)?),
        None => None,
    };
    a.send(ClientMsg::CreateChannel {
        name: r.name.into(),
        parent: r.parent,
        topic: r.topic,
        password: r.password.into(),
        permanent: true,
        max_clients: r.max,
        kind: r.kind,
        description: r.description,
        icon: r.icon.into(),
        banner,
        visible_to: r.visible_to,
        rotate_secs: r.rotate,
        upload_to: r.upload_to,
        opts: r.opts,
    })?;
    let name = r.name;
    let id = a.wait(&format!("room {name}"), |m| match m {
        // the server may tidy the name up: the next new room is this one
        ServerMsg::ChannelAdded(c) => Some(c.id),
        _ => None,
    })?;
    println!("  + {name}");
    Ok(id)
}

type Ids = std::collections::HashMap<&'static str, u32>;

fn add(a: &mut Conn, ids: &mut Ids, key: &'static str, r: Room) {
    match room(a, r) {
        Ok(id) => {
            ids.insert(key, id);
        }
        Err(e) => println!("  ✗ {key}: {e:#}"),
    }
}

/// Prints a failed step and carries on with the next one.
fn step(what: &str, r: Result<()>) {
    match r {
        Ok(()) => println!("✓ {what}"),
        Err(e) => println!("✗ {what}: {e:#}"),
    }
}

struct Person {
    nick: &'static str,
    initials: &'static str,
    colors: (art::Rgb, art::Rgb),
    status: &'static str,
    game: &'static str,
    groups: &'static [&'static str],
}

const PEOPLE: [Person; 5] = [
    Person {
        nick: "Ana",
        initials: "AN",
        colors: ([255, 94, 140], [130, 60, 230]),
        status: "ranked tonight?",
        game: "Valorant",
        groups: &["VIP", "Gamer"],
    },
    Person {
        nick: "Leo",
        initials: "LE",
        colors: ([30, 160, 255], [20, 60, 180]),
        status: "",
        game: "Counter-Strike 2",
        groups: &["Gamer"],
    },
    Person {
        nick: "Maya",
        initials: "MA",
        colors: ([160, 90, 255], [255, 80, 160]),
        status: "live at 9 pm 🔴",
        game: "",
        groups: &["Streamer", "VIP"],
    },
    Person {
        nick: "Kai",
        initials: "KA",
        colors: ([20, 200, 140], [10, 110, 120]),
        status: "",
        game: "Minecraft",
        groups: &["Gamer"],
    },
    Person {
        nick: "Nina",
        initials: "NI",
        colors: ([255, 170, 30], [230, 80, 30]),
        status: "helping out 🙂",
        game: "",
        groups: &["MOD"],
    },
];

/// The secrets of the demo people stay the same from one run to the next.
fn secret_base(dir: &Path) -> String {
    let p = dir.join(SEED_FILE);
    if let Ok(s) = std::fs::read_to_string(&p) {
        if !s.trim().is_empty() {
            return s.trim().to_string();
        }
    }
    use rand::Rng;
    let s: String = (0..32)
        .map(|_| char::from(b"0123456789abcdef"[rand::thread_rng().gen_range(0..16)]))
        .collect();
    let _ = std::fs::write(&p, &s);
    s
}

pub fn run(cfg: &Config) -> Result<()> {
    let args: Vec<String> = std::env::args().skip(2).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    let value = |f: &str| {
        args.iter()
            .position(|a| a == f)
            .and_then(|i| args.get(i + 1).cloned())
    };
    if flag("--help") || flag("-h") {
        println!(
            "speak2much-server seed-demo [--again] [--gate] [--name \"Server name\"] [--network docker-network]\n\n\
             Fills the running server with a demo: groups, rooms, announcements, forum,\n\
             files, chat, an invite link and bot accounts (tokens in <data>/{BOTS_FILE}).\n\
             --gate     new people must accept the rules first\n\
             --banners  only draw the demo rooms' banners again (after an update)\n\
             --name     also rename the server\n\
             --network  the Docker network of the server, for the bots file"
        );
        return Ok(());
    }
    let dir = &cfg.data_dir;
    let only_banners = flag("--banners");
    REFRESH.store(only_banners, std::sync::atomic::Ordering::Relaxed);
    if dir.join(DONE_FILE).exists() && !flag("--again") && !only_banners {
        bail!("this server already has the demo (run with --again to add it once more)");
    }
    let token = std::fs::read_to_string(dir.join(TOKEN_FILE))
        .context("no local-admin-token: is the server running with this data folder (S2M_DATA)?")?;
    let base = secret_base(dir);
    let port = cfg.port;
    let pw = cfg.password.clone();

    println!("Connecting to the server on port {port}…");
    let mut a = Conn::connect(
        port,
        &format!("{base}-builder"),
        "SPEAK2MUCH",
        &pw,
        token.trim(),
    )?;
    println!("Logged in as {} (admin).", a.nick);
    step(
        "profile photo",
        a.send(ClientMsg::SetAvatar {
            data: art::logo_small(),
        })
        .and_then(|_| a.sync()),
    );
    let _ = a.send(ClientMsg::SetStatus {
        text: "building the demo 🛠".into(),
    });

    // ---------------------------------------------------------------- groups
    let palette: [(&str, &str, art::Rgb, u8, u32); 4] = [
        (
            "VIP",
            "V",
            [235, 175, 20],
            30,
            PERM_TEMP_ROOMS | PERM_SERVER_CHAT,
        ),
        (
            "Streamer",
            "S",
            [150, 70, 255],
            25,
            PERM_TEMP_ROOMS | PERM_SERVER_CHAT,
        ),
        ("Gamer", "G", [30, 190, 110], 20, PERM_TEMP_ROOMS),
        (
            "Bot",
            "B",
            [110, 120, 140],
            15,
            PERM_SERVER_CHAT | PERM_ANNOUNCE,
        ),
    ];
    step(
        "groups with icons and colours",
        (|| {
            if only_banners {
                return Ok(());
            }
            for (name, letter, color, power, perms) in palette {
                if a.group_id(name).is_some() {
                    continue;
                }
                let icon = a.upload(AssetPurpose::GroupIcon, art::badge(letter, color, 64))?;
                a.send(ClientMsg::SaveGroup(GroupInfo {
                    id: 0,
                    name: name.into(),
                    power,
                    perms,
                    icon: Some(icon),
                    color: Some(color),
                    builtin: false,
                }))?;
                a.sync()?;
            }
            // icons for the built-in groups that have none
            let builtin: [(u32, &str, art::Rgb); 4] = [
                (GROUP_SUPERADMIN, "★", [230, 60, 60]),
                (GROUP_ADMIN, "A", [235, 90, 50]),
                (GROUP_MOD, "M", [40, 140, 255]),
                (GROUP_SUPERUSER, "+", [20, 170, 170]),
            ];
            for (id, letter, color) in builtin {
                let Some(mut g) = a.groups.iter().find(|g| g.id == id).cloned() else {
                    continue;
                };
                if g.icon.is_some() {
                    continue;
                }
                g.icon = Some(a.upload(AssetPurpose::GroupIcon, art::badge(letter, color, 64))?);
                if g.color.is_none() {
                    g.color = Some(color);
                }
                a.send(ClientMsg::SaveGroup(g))?;
                let _ = a.sync(); // the SUPERADMIN group may refuse changes: fine
            }
            Ok(())
        })(),
    );
    let gid = |a: &Conn, n: &str| a.group_id(n);
    let bot_group = gid(&a, "Bot");
    let staff = vec![GROUP_SUPERADMIN, GROUP_ADMIN, GROUP_MOD];

    // ---------------------------------------------------------------- rooms
    println!("Rooms:");
    let mut ids = Ids::new();
    let orange = ([255, 130, 0], [200, 40, 70]);
    let blue = ([40, 120, 255], [110, 40, 210]);
    let green = ([20, 190, 120], [10, 90, 140]);
    let purple = ([170, 70, 255], [255, 70, 150]);
    let red = ([235, 60, 60], [120, 20, 60]);
    let gold = ([250, 190, 30], [220, 90, 20]);
    let teal = ([0, 180, 200], [40, 60, 180]);

    add(
        &mut a,
        &mut ids,
        "title",
        Room {
            name: "[cspacer]★ SPEAK2MUCH DEMO ★",
            ..Default::default()
        },
    );
    add(
        &mut a,
        &mut ids,
        "online",
        Room {
            name: "[cspacer]{online}/{max} online · up {uptime}",
            ..Default::default()
        },
    );
    add(&mut a, &mut ids, "announcements", Room {
        name: "Announcements",
        icon: "📢",
        kind: RoomKind::Info,
        topic: "News about the server".into(),
        description: "Everything new on the server. Only the staff posts here; react to say you've seen it.".into(),
        banner: Some(("", "", orange.0, orange.1)),
        ..Default::default()
    });
    add(
        &mut a,
        &mut ids,
        "rules",
        Room {
            name: "Rules",
            icon: "📜",
            kind: RoomKind::Info,
            topic: "Read before you talk".into(),
            description: "Five short rules so everyone has a good time.".into(),
            banner: Some(("", "", red.0, red.1)),
            opts: RoomOptions {
                no_reactions: true,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    add(&mut a, &mut ids, "general", Room {
        name: "General",
        icon: "💬",
        kind: RoomKind::Text,
        topic: "Talk about anything".into(),
        description: "The main chat. Images, links, **bold**, *italic*, `code`, ||spoilers||, @mentions and #rooms all work here.".into(),
        banner: Some(("", "", blue.0, blue.1)),
        opts: RoomOptions {
            guidelines: "Keep it friendly. Memes welcome, spam isn't.".into(),
            ..Default::default()
        },
        ..Default::default()
    });
    add(
        &mut a,
        &mut ids,
        "news",
        Room {
            name: "Game News",
            icon: "📰",
            kind: RoomKind::Info,
            topic: "Posted by the news bot".into(),
            description: "The Game News bot posts the latest Steam news for a few games here."
                .into(),
            banner: Some(("", "", teal.0, teal.1)),
            opts: RoomOptions {
                post_to: bot_group.into_iter().collect(),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    add(
        &mut a,
        &mut ids,
        "forum",
        Room {
            name: "Forum",
            icon: "📌",
            kind: RoomKind::Forum,
            topic: "Questions, ideas and clips".into(),
            description: "Start a post with a title and a tag; everyone can reply.".into(),
            banner: Some(("", "", purple.0, purple.1)),
            opts: RoomOptions {
                guidelines:
                    "Pick a tag. Search before asking: your question may already have an answer."
                        .into(),
                tags: vec![
                    ForumTag {
                        id: 1,
                        name: "Help".into(),
                        emoji: "🆘".into(),
                        color: Some([235, 70, 70]),
                    },
                    ForumTag {
                        id: 2,
                        name: "Ideas".into(),
                        emoji: "💡".into(),
                        color: Some([250, 190, 30]),
                    },
                    ForumTag {
                        id: 3,
                        name: "Clips".into(),
                        emoji: "🎬".into(),
                        color: Some([160, 80, 255]),
                    },
                    ForumTag {
                        id: 4,
                        name: "Off-topic".into(),
                        emoji: "🍕".into(),
                        color: Some([40, 170, 120]),
                    },
                ],
                sort: ForumSort::Activity,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    add(
        &mut a,
        &mut ids,
        "files",
        Room {
            name: "Downloads",
            icon: "📁",
            kind: RoomKind::Files,
            topic: "Shared files".into(),
            description: "Wallpapers, guides and configs. Staff can upload; everyone can download."
                .into(),
            banner: Some(("", "", green.0, green.1)),
            upload_to: staff.clone(),
            ..Default::default()
        },
    );
    add(
        &mut a,
        &mut ids,
        "gaming",
        Room {
            name: "[cspacer]🎮 GAMING",
            ..Default::default()
        },
    );
    add(
        &mut a,
        &mut ids,
        "lobby",
        Room {
            name: "Game Lobby",
            icon: "🎮",
            topic: "Find a team".into(),
            description: "Hang out here and find people to play with.".into(),
            banner: Some(("", "", blue.0, blue.1)),
            ..Default::default()
        },
    );
    add(
        &mut a,
        &mut ids,
        "squad1",
        Room {
            name: "Squad 1",
            icon: "🎧",
            topic: "Max 5".into(),
            max: 5,
            ..Default::default()
        },
    );
    add(
        &mut a,
        &mut ids,
        "squad2",
        Room {
            name: "Squad 2",
            icon: "🎤",
            topic: "Max 5".into(),
            max: 5,
            ..Default::default()
        },
    );
    add(
        &mut a,
        &mut ids,
        "ranked",
        Room {
            name: "Competitive",
            icon: "⚔",
            topic: "Push-to-talk only: comms stay clean".into(),
            description: "Callouts only. Push-to-talk is required in this room.".into(),
            banner: Some(("", "", red.0, red.1)),
            opts: RoomOptions {
                ptt_only: true,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    add(
        &mut a,
        &mut ids,
        "tournaments",
        Room {
            name: "Tournaments",
            icon: "🏆",
            topic: "Weekend cups".into(),
            description: "The teams get their own rooms below.".into(),
            banner: Some(("", "", gold.0, gold.1)),
            ..Default::default()
        },
    );
    if let Some(t) = ids.get("tournaments").copied() {
        add(
            &mut a,
            &mut ids,
            "teama",
            Room {
                name: "Team Orange",
                icon: "🔥",
                parent: Some(t),
                max: 6,
                ..Default::default()
            },
        );
        add(
            &mut a,
            &mut ids,
            "teamb",
            Room {
                name: "Team Blue",
                icon: "⭐",
                parent: Some(t),
                max: 6,
                ..Default::default()
            },
        );
    }
    add(
        &mut a,
        &mut ids,
        "private",
        Room {
            name: "Private Room",
            icon: "🔒",
            topic: "Password: demo".into(),
            description: "A room with a password (it's demo).".into(),
            password: "demo",
            ..Default::default()
        },
    );
    add(
        &mut a,
        &mut ids,
        "chill",
        Room {
            name: "Chill Zone",
            icon: "🍕",
            topic: "No rush, no ranked".into(),
            banner: Some(("", "", teal.0, teal.1)),
            ..Default::default()
        },
    );
    add(
        &mut a,
        &mut ids,
        "music_title",
        Room {
            name: "[cspacer]🎵 MUSIC & LIVES",
            ..Default::default()
        },
    );
    add(&mut a, &mut ids, "music", Room {
        name: "Music",
        icon: "🎵",
        topic: "!play <link> with the music bot".into(),
        description: "The music bot lives here. Type !play followed by a link in the room chat; !skip, !queue, !stop and !volume work too.".into(),
        banner: Some(("", "", purple.0, purple.1)),
        ..Default::default()
    });
    add(
        &mut a,
        &mut ids,
        "lives",
        Room {
            name: "Lives",
            icon: "📺",
            topic: "Share your screen or game".into(),
            description:
                "Start a live from the bottom bar; others click your name to watch (peer-to-peer)."
                    .into(),
            banner: Some(("", "", orange.0, orange.1)),
            ..Default::default()
        },
    );
    add(
        &mut a,
        &mut ids,
        "line",
        Room {
            name: "[*spacer]─",
            ..Default::default()
        },
    );
    add(
        &mut a,
        &mut ids,
        "staff",
        Room {
            name: "Staff",
            icon: "🛡",
            kind: RoomKind::Text,
            topic: "Only the staff sees this room".into(),
            description: "Hidden from everyone except SUPERADMIN, ADMIN and MOD.".into(),
            visible_to: staff.clone(),
            ..Default::default()
        },
    );
    add(
        &mut a,
        &mut ids,
        "afk",
        Room {
            name: "AFK",
            icon: "💤",
            topic: "Mic and sound off while you're here".into(),
            opts: RoomOptions {
                afk: true,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    add(
        &mut a,
        &mut ids,
        "rotate",
        Room {
            name: "[cspacer]{rotate:Welcome 👋|Try the forum|Invite friends}",
            rotate: 6,
            ..Default::default()
        },
    );
    let id = |k: &str| ids.get(k).copied();
    if only_banners {
        println!("\nDone! The demo rooms have their new banners.");
        return Ok(());
    }

    // ---------------------------------------------------------------- server look
    step(
        "server banner, logo, description and welcome",
        (|| {
            let mut s = a.settings.clone();
            if let Some(n) = value("--name") {
                s.name = n;
            }
            s.description = "The SPEAK2MUCH demo server: voice rooms, forum, files, lives, bots and more. Look around!".into();
            s.tags = ["demo", "gaming", "voice", "community"]
                .map(String::from)
                .to_vec();
            s.welcome_message = "Welcome to the SPEAK2MUCH demo! 🐒 Check the Announcements and the Forum, then jump into a voice room.".into();
            s.banner = Some(a.upload(
                AssetPurpose::ServerBanner,
                art::banner(1800, 520, "", "", [255, 122, 0], [150, 25, 80], true),
            )?);
            if s.logo.is_none() {
                s.logo = Some(a.upload(AssetPurpose::ServerLogo, art::logo())?);
            }
            if flag("--gate") {
                if let Some(r) = id("rules") {
                    s.gate = RulesGate {
                        enabled: true,
                        room: Some(r),
                        accept_group: GROUP_USER,
                        style: GateStyle::Blur,
                        button: "I accept the rules".into(),
                    };
                }
            }
            a.send(ClientMsg::UpdateServer(s))?;
            a.sync()
        })(),
    );

    // ---------------------------------------------------------------- people
    let mut people: Vec<(Conn, &Person, String)> = Vec::new();
    for p in &PEOPLE {
        let secret = format!("{base}-{}", p.nick);
        match Conn::connect(port, &secret, p.nick, &pw, "") {
            Ok(mut c) => {
                let _ = c.send(ClientMsg::AcceptRules);
                let _ = c.send(ClientMsg::SetAvatar {
                    data: art::avatar(p.initials, p.colors.0, p.colors.1),
                });
                let _ = c.send(ClientMsg::SetStatus {
                    text: p.status.into(),
                });
                let _ = c.send(ClientMsg::SetGame {
                    game: p.game.into(),
                });
                let _ = c.sync();
                people.push((c, p, secure::identity_of_secret(&secret)));
            }
            Err(e) => println!("✗ demo person {}: {e:#}", p.nick),
        }
    }
    step(
        "demo people and their groups",
        (|| {
            for (_, p, identity) in &people {
                let mut groups: Vec<u32> = p.groups.iter().filter_map(|g| a.group_id(g)).collect();
                groups.push(GROUP_USER);
                a.send(ClientMsg::SetGroups {
                    identity: identity.clone(),
                    groups,
                })?;
            }
            a.sync()
        })(),
    );
    let who = |people: &mut Vec<(Conn, &Person, String)>, n: &str| {
        people.iter().position(|(_, p, _)| p.nick == n)
    };
    let chip = |k: &str| {
        id(k)
            .map(|i| format!("<#{i}>"))
            .unwrap_or_else(|| format!("#{k}"))
    };
    const REPO: &str = "https://github.com/NunesDanielPT/SPEAK2MUCH";

    // ---------------------------------------------------------------- announcements
    if let Some(ch) = id("announcements") {
        step(
            "announcements",
            (|| {
                a.view(ch)?;
                let cards = [
                    (
                        "Welcome to the SPEAK2MUCH demo 🎉",
                        format!(
                            "This server shows what SPEAK2MUCH can do:\n\
                             • voice rooms with push-to-talk, passwords and slots\n\
                             • {} for chat, {} for questions and clips, {} for files\n\
                             • lives (screen and game sharing), friends, invites and bots\n\n\
                             [[{REPO}/releases/latest | Download SPEAK2MUCH]]",
                            chip("general"),
                            chip("forum"),
                            chip("files")
                        ),
                        art::card("Welcome!", "The SPEAK2MUCH demo server", orange.0, orange.1),
                        [255, 130, 0],
                        true,
                    ),
                    (
                        "Version 0.19 is out 🚀",
                        "• **Android app** with push-to-talk and background voice\n\
                         • **Profiles**: several people on one PC\n\
                         • **Performance overlay**: FPS, CPU, GPU and RAM over your game\n\
                         • Bans by IP, ID or network card\n\
                         • New **Baby Lady** theme 🎀"
                            .to_string(),
                        art::card("v0.19", "Android · profiles · performance overlay", blue.0, blue.1),
                        [40, 120, 255],
                        false,
                    ),
                    (
                        "Weekend tournament 🏆",
                        format!(
                            "5v5, Saturday at 21:00. Sign up with a post in {}; the teams get their own rooms under {}.\nPrizes: eternal glory and a VIP badge.",
                            chip("forum"),
                            chip("tournaments")
                        ),
                        art::card("Weekend Cup", "Saturday 21:00 · 5v5", gold.0, gold.1),
                        [250, 190, 30],
                        false,
                    ),
                ];
                for (title, text, img, color, pin) in cards {
                    let image = Some(a.upload(AssetPurpose::ChatImage, img)?);
                    a.send(ClientMsg::Announce {
                        channel: ch,
                        title: title.into(),
                        text,
                        image,
                        images: vec![],
                        color: Some(color),
                        pin,
                        notify: false,
                    })?;
                    a.sync()?;
                    std::thread::sleep(Duration::from_millis(300));
                }
                Ok(())
            })(),
        );
        // the demo people open the room and react to the cards
        let r = (|| -> Result<()> {
            let scope = ChatScope::Channel(ch);
            for (n, (c, _, _)) in people.iter_mut().enumerate() {
                c.send(ClientMsg::ViewRoom { channel: Some(ch) })?;
                let hist = c.wait("history", |m| match m {
                    ServerMsg::History { scope: s, messages } if *s == scope => {
                        Some(messages.clone())
                    }
                    _ => None,
                })?;
                for (i, m) in hist.iter().rev().take(3).enumerate() {
                    if (n + i) % 2 == 0 || i == 0 {
                        c.react(scope, m.id, ["🎉", "🔥", "👍"][(n + i) % 3])?;
                    }
                }
            }
            Ok(())
        })();
        step("reactions on the announcements", r);
    }
    if let Some(ch) = id("rules") {
        step(
            "rules",
            (|| {
                a.view(ch)?;
                a.send(ClientMsg::Announce {
                    channel: ch,
                    title: "Server rules 📜".into(),
                    text: "1. **Be kind.** No insults, no hate.\n\
                           2. **No spam** or ads, in chat or voice.\n\
                           3. Use the right room: games in 🎮, music in 🎵.\n\
                           4. Keep ||spoilers|| hidden.\n\
                           5. Have fun. If something's wrong, write to a **MOD**."
                        .into(),
                    image: None,
                    images: vec![],
                    color: Some([235, 60, 60]),
                    pin: true,
                    notify: false,
                })?;
                a.sync()
            })(),
        );
    }

    // ---------------------------------------------------------------- general chat
    if let Some(ch) = id("general") {
        step(
            "chat with links, mentions, images and reactions",
            (|| {
                let scope = ChatScope::Channel(ch);
                a.view(ch)?;
                for (c, _, _) in people.iter_mut() {
                    c.view(ch)?;
                }
                let w = a.say(
                    scope,
                    &format!(
                        "Welcome to the **SPEAK2MUCH demo server**! 👋 News in {}, questions in {}, files in {}. Grab a voice room in 🎮 and say hi!",
                        chip("announcements"),
                        chip("forum"),
                        chip("files")
                    ),
                    None,
                )?;
                let mut by = |n: &str, text: &str, image: Option<Vec<u8>>| -> Result<u64> {
                    let i = who(&mut people, n).context("demo person missing")?;
                    let img = match image {
                        Some(d) => Some(people[i].0.upload(AssetPurpose::ChatImage, d)?),
                        None => None,
                    };
                    people[i].0.say(scope, text, img)
                };
                let m1 = by("Ana", "hey everyone! anyone up for ranked later? 🎮", None)?;
                let m2 = by(
                    "Leo",
                    &format!("@Ana I'm in after dinner, see you in {}", chip("squad1")),
                    None,
                )?;
                let m3 = by("Maya", "did you see the new performance overlay? FPS, CPU and GPU right over the game 🔥", None)?;
                let m4 = by(
                    "Kai",
                    "yes! and `Ctrl+K` searches every message. ||the monkey is always watching||",
                    None,
                )?;
                let m5 = by(
                    "Nina",
                    &format!("Everything about SPEAK2MUCH is here: [SPEAK2MUCH on GitHub]({REPO}) — downloads in [the releases]({REPO}/releases/latest)"),
                    None,
                )?;
                let m6 = by(
                    "Ana",
                    "GG last night 🏆",
                    Some(art::card("GG!", "Ranked night · 13-7", green.0, green.1)),
                )?;
                let m7 = by(
                    "Leo",
                    "~~lag~~ not anymore 😄 the **lives** are super smooth peer-to-peer",
                    None,
                )?;
                let reacts: [(&str, u64, &str); 9] = [
                    ("Ana", w, "👋"),
                    ("Leo", w, "👋"),
                    ("Kai", m1, "👍"),
                    ("Ana", m3, "🔥"),
                    ("Leo", m3, "🔥"),
                    ("Maya", m4, "😂"),
                    ("Kai", m5, "❤"),
                    ("Maya", m6, "🎉"),
                    ("Nina", m6, "🎉"),
                ];
                for (n, m, e) in reacts {
                    if let Some(i) = who(&mut people, n) {
                        people[i].0.react(scope, m, e)?;
                    }
                }
                let _ = (m2, m7);
                a.send(ClientMsg::PinMessage {
                    scope,
                    id: m5,
                    pinned: true,
                })?;
                a.sync()
            })(),
        );
    }
    step(
        "server chat",
        (|| {
            a.say(ChatScope::Server, "Hello from the server chat! Everyone reads this; VIPs, streamers and staff can write here. 🐒", None)?;
            if let Some(i) = who(&mut people, "Maya") {
                people[i].0.say(
                    ChatScope::Server,
                    "going live at 9 pm in 📺 Lives, come watch! 🔴",
                    None,
                )?;
            }
            Ok(())
        })(),
    );

    // ---------------------------------------------------------------- forum
    if let Some(ch) = id("forum") {
        step(
            "forum posts, tags and replies",
            (|| {
                for (c, _, _) in people.iter_mut() {
                    c.view(ch)?;
                }
                a.view(ch)?;
                // (author, title, text, tags, picture, replies)
                type Post = (
                    &'static str,
                    &'static str,
                    String,
                    Vec<u32>,
                    Option<Vec<u8>>,
                    Vec<(&'static str, &'static str)>,
                );
                let posts: Vec<Post> = vec![
                    (
                        "SPEAK2MUCH",
                        "How this forum works",
                        "Start a post with **New post**, pick a tag (🆘 Help, 💡 Ideas, 🎬 Clips, 🍕 Off-topic) and add pictures if you like. Moderators can pin and close posts.".into(),
                        vec![],
                        None,
                        vec![],
                    ),
                    (
                        "Ana",
                        "Best settings for noise suppression?",
                        "My keyboard is loud 😅 Which noise suppression level do you use?".into(),
                        vec![1],
                        None,
                        vec![
                            ("Kai", "Options › Voice › noise suppression on *strong*, and voice activation at about -45 dB. Silent keyboard 👌"),
                            ("Nina", "Or use push-to-talk, like in Competitive."),
                            ("Ana", "strong works great, thanks!! 🙏"),
                        ],
                    ),
                    (
                        "Leo",
                        "Idea: a soundboard room",
                        "A room where the music bot plays short sounds on command, like !airhorn 📯".into(),
                        vec![2],
                        None,
                        vec![("Maya", "yes please 😂"), ("SPEAK2MUCH", "Good one, it's on the list! 💡")],
                    ),
                    (
                        "Maya",
                        "My clutch from last night 🎬",
                        "1v4 with the pistol, no idea how 😱".into(),
                        vec![3],
                        Some(art::card("1v4 CLUTCH", "Maya · last round", purple.0, purple.1)),
                        vec![("Ana", "INSANE 🔥"), ("Leo", "clip of the week for sure")],
                    ),
                    (
                        "Kai",
                        "What are you playing this weekend?",
                        "I'm back on my survival world ⛏ you?".into(),
                        vec![4],
                        None,
                        vec![("Nina", "cozy games and tea 🍵"), ("Leo", "the weekend cup of course 🏆")],
                    ),
                ];
                for (author, title, text, tags, picture, replies) in posts {
                    let c: &mut Conn = if author == "SPEAK2MUCH" {
                        &mut a
                    } else {
                        let i = who(&mut people, author).context("demo person missing")?;
                        &mut people[i].0
                    };
                    let image = match picture {
                        Some(d) => Some(c.upload(AssetPurpose::ChatImage, d)?),
                        None => None,
                    };
                    c.send(ClientMsg::ForumSave {
                        channel: ch,
                        post: None,
                        title: title.into(),
                        text,
                        image,
                        images: vec![],
                        tags,
                        color: None,
                    })?;
                    let post = c.wait("forum post", |m| match m {
                        ServerMsg::ForumList { channel, posts } if *channel == ch => {
                            posts.iter().find(|p| p.title == title).map(|p| p.id)
                        }
                        _ => None,
                    })?;
                    for (n, reply) in replies {
                        let c: &mut Conn = if n == "SPEAK2MUCH" {
                            &mut a
                        } else {
                            let i = who(&mut people, n).context("demo person missing")?;
                            &mut people[i].0
                        };
                        c.send(ClientMsg::ForumReply {
                            channel: ch,
                            post,
                            text: reply.into(),
                        })?;
                        c.sync()?;
                        std::thread::sleep(Duration::from_millis(150));
                    }
                    if author == "SPEAK2MUCH" {
                        a.send(ClientMsg::ForumModerate {
                            channel: ch,
                            post,
                            pinned: Some(true),
                            locked: Some(true),
                        })?;
                        a.sync()?;
                    }
                }
                Ok(())
            })(),
        );
    }

    // ---------------------------------------------------------------- files
    if let Some(ch) = id("files") {
        step(
            "files",
            (|| {
                a.view(ch)?;
                a.send(ClientMsg::FilesOpen { channel: ch })?;
                a.sync()?;
                let files: [(&str, Vec<u8>); 3] = [
                    ("SPEAK2MUCH wallpaper 1920x1080.jpg", art::wallpaper()),
                    (
                        "Getting started.md",
                        format!(
                            "# Getting started with SPEAK2MUCH\n\n\
                             1. Download the app: {REPO}/releases/latest\n\
                             2. Add this server with its address and port.\n\
                             3. Pick your microphone in Options > Voice and try the voice test.\n\
                             4. Join a voice room and talk. Hold the key you chose if the room is push-to-talk.\n\n\
                             Tips: Ctrl+K searches messages, right-click someone for their profile,\n\
                             and the game overlay shows who's talking while you play.\n"
                        )
                        .into_bytes(),
                    ),
                    (
                        "Server rules.txt",
                        b"1. Be kind.\n2. No spam or ads.\n3. Use the right room.\n4. Hide spoilers.\n5. Have fun.\n".to_vec(),
                    ),
                ];
                for (n, (name, data)) in files.into_iter().enumerate() {
                    let upload = 900 + n as u32;
                    let total = data.len() as u64;
                    for (k, piece) in data.chunks(FILE_CHUNK).enumerate() {
                        a.send(ClientMsg::FileUpload {
                            channel: ch,
                            upload,
                            name: name.into(),
                            total,
                            offset: (k * FILE_CHUNK) as u64,
                            data: piece.to_vec(),
                        })?;
                        a.wait("file upload", |m| match m {
                            ServerMsg::FileUploadAck { upload: u, .. } if *u == upload => Some(()),
                            _ => None,
                        })?;
                    }
                }
                a.sync()
            })(),
        );
    }

    // ---------------------------------------------------------------- staff room
    if let Some(ch) = id("staff") {
        step(
            "staff room",
            (|| {
                a.view(ch)?;
                a.say(
                    ChatScope::Channel(ch),
                    "Staff notes 🛡 Only SUPERADMIN, ADMIN and MOD can see this room. The audit log (Server settings › Audit) shows who did what.",
                    None,
                )?;
                if let Some(i) = who(&mut people, "Nina") {
                    people[i].0.view(ch)?;
                    people[i].0.say(
                        ChatScope::Channel(ch),
                        "noted 👍 I'll keep an eye on the forum this weekend",
                        None,
                    )?;
                }
                Ok(())
            })(),
        );
    }
    let _ = a.send(ClientMsg::ViewRoom { channel: None });

    // ---------------------------------------------------------------- invite
    let mut invite = String::new();
    step(
        "invite link",
        (|| {
            a.send(ClientMsg::CreateInvite {
                hours: 0,
                max_uses: 0,
                room: id("lobby"),
                group: None,
            })?;
            let info = a.wait("invite", |m| match m {
                ServerMsg::InviteCreated(i) => Some(i.clone()),
                _ => None,
            })?;
            let fallback = if cfg.public_address.is_empty() {
                format!("your-server-address:{port}")
            } else {
                cfg.public_address.clone()
            };
            invite = info.link(&fallback);
            Ok(())
        })(),
    );

    // ---------------------------------------------------------------- bots
    let mut tokens: Vec<(&str, String)> = Vec::new();
    step(
        "bot accounts",
        (|| {
            for name in ["Welcome Bot", "DJ Monkey", "Game News"] {
                a.send(ClientMsg::CreateBot {
                    name: name.into(),
                    group: bot_group,
                })?;
                let token = a.wait("bot", |m| match m {
                    ServerMsg::BotToken { token, .. } => Some(token.clone()),
                    _ => None,
                })?;
                tokens.push((name, token));
            }
            Ok(())
        })(),
    );
    if !tokens.is_empty() {
        let tok = |n: &str| {
            tokens
                .iter()
                .find(|(x, _)| *x == n)
                .map(|(_, t)| t.clone())
                .unwrap_or_default()
        };
        let net = value("--network");
        let host = value("--server-host").unwrap_or_else(|| "speak2much".into());
        let bot_port = std::env::var("S2M_BOT_PORT").unwrap_or_else(|_| "9988".into());
        let mut y = format!(
            "# SPEAK2MUCH demo bots, made by `speak2much-server seed-demo`.\n\
             # Add this as a stack (Portainer) or run `docker compose -f {BOTS_FILE} up -d`.\n\
             # The bots must be on the same Docker network as the server ({host}).\n\
             # Keep this file private: the tokens log in as the bots.\n\
             x-bot: &bot\n  image: ghcr.io/nunesdanielpt/speak2much-bots:latest\n  restart: unless-stopped\n\n\
             services:\n"
        );
        let svc = |name: &str, script: &str, token: String, extra: &str| {
            format!(
                "  {name}:\n    <<: *bot\n    command: {script}\n    environment:\n      S2M_BOT_URL: ws://{host}:{bot_port}\n      S2M_BOT_TOKEN: {token}\n{extra}\n"
            )
        };
        y += &svc("s2m-welcome-bot", "welcome_bot.py", tok("Welcome Bot"), "");
        y += &svc(
            "s2m-music-bot",
            "music_bot.py",
            tok("DJ Monkey"),
            "      MUSIC_ROOM: Music\n",
        );
        y += &svc(
            "s2m-news-bot",
            "game_news_bot.py",
            tok("Game News"),
            "      NEWS_ROOM: Game News\n      NEWS_GAMES: \"730,570,1172470\"\n      NEWS_EVERY_MIN: \"60\"\n",
        );
        if let Some(n) = net {
            y += &format!("networks:\n  default:\n    name: {n}\n    external: true\n");
        }
        let p = dir.join(BOTS_FILE);
        match std::fs::write(&p, y) {
            Ok(()) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
                }
                println!("  bot tokens saved in {}", p.display());
            }
            Err(e) => println!("  ✗ could not save {}: {e}", p.display()),
        }
    }

    let _ = a.send(ClientMsg::SetStatus {
        text: String::new(),
    });
    let _ = a.sync();
    let _ = std::fs::write(dir.join(DONE_FILE), format!("{}\n", store_now()));
    println!("\nDone! The demo is ready.");
    if !invite.is_empty() {
        println!("Invite link (forever, no limit): {invite}");
    }
    if !tokens.is_empty() {
        println!(
            "Bots: start them with the stack in {} (data volume). Bot image: ghcr.io/nunesdanielpt/speak2much-bots",
            dir.join(BOTS_FILE).display()
        );
    }
    Ok(())
}

fn store_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// ------------------------------------------------------------------ for the web panel

/// Logs into the server running on `port` with this data folder's local admin token
/// (as "SPEAK2MUCH Panel") and runs `f`. Used by the panel to make bot accounts.
pub fn as_admin<T>(
    dir: &Path,
    port: u16,
    server_pw: &str,
    f: impl FnOnce(
        &mut dyn FnMut(ClientMsg, &str, &mut dyn FnMut(&ServerMsg) -> Option<T>) -> Result<T>,
    ) -> Result<T>,
) -> Result<T> {
    let token = std::fs::read_to_string(dir.join(TOKEN_FILE))
        .context("the server isn't running (no local admin token yet)")?;
    let base = secret_base(dir);
    let mut a = Conn::connect(
        port,
        &format!("{base}-panel"),
        "SPEAK2MUCH Panel",
        server_pw,
        token.trim(),
    )?;
    let mut ask =
        |m: ClientMsg, what: &str, wait: &mut dyn FnMut(&ServerMsg) -> Option<T>| -> Result<T> {
            a.send(m)?;
            a.wait(what, |x| wait(x))
        };
    f(&mut ask)
}

/// A new bot account on the server: (bot id, token).
pub fn create_bot(
    dir: &Path,
    port: u16,
    server_pw: &str,
    name: &str,
    group: Option<u32>,
) -> Result<(u32, String)> {
    as_admin(dir, port, server_pw, |ask| {
        ask(
            ClientMsg::CreateBot {
                name: name.into(),
                group,
            },
            "bot",
            &mut |m| match m {
                ServerMsg::BotToken { id, token } => Some((*id, token.clone())),
                _ => None,
            },
        )
    })
}

/// Removes a bot account (best effort).
pub fn delete_bot(dir: &Path, port: u16, server_pw: &str, id: u32) -> Result<()> {
    as_admin(dir, port, server_pw, |ask| {
        ask(
            ClientMsg::DeleteBot { id },
            "delete bot",
            &mut |m| match m {
                ServerMsg::Bots(_) => Some(()),
                _ => None,
            },
        )
    })
}
