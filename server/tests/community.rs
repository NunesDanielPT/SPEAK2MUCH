//! Groups, privilege key, hidden rooms, announcement rooms, history,
//! reactions, forums and bans, against a real server process.

use s2m_proto::*;
use std::net::TcpStream;

/// An encrypted test connection.
type Tcp = secure::SyncChannel<TcpStream>;

fn dial(port: u16) -> Tcp {
    let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    secure::SyncChannel::client(s).unwrap().0
}
/// connect as someone (their key comes from their secret, like the app)
fn dial_as(port: u16, secret: &str) -> Tcp {
    let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let k = secure::identity_key(secret);
    secure::SyncChannel::client_as(s, Some(&k)).unwrap().0
}
/// the identity others see for a secret
fn id(secret: &str) -> String {
    secure::identity_of_secret(secret)
}
use std::process::{Child, Command};
use std::time::Duration;

struct Srv(Child);
impl Drop for Srv {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}

fn send(s: &mut Tcp, m: &ClientMsg) {
    s.write_frame(&encode(m)).unwrap();
}
fn recv(s: &mut Tcp) -> ServerMsg {
    decode(&s.read_frame().unwrap()).unwrap()
}
fn until<F: Fn(&ServerMsg) -> bool>(s: &mut Tcp, f: F) -> ServerMsg {
    for _ in 0..80 {
        let m = recv(s);
        if f(&m) {
            return m;
        }
    }
    panic!("expected message never arrived");
}

struct Conn {
    s: Tcp,
    id: u32,
    channels: Vec<ChannelInfo>,
}

fn connect(port: u16, nick: &str) -> Result<Conn, String> {
    let mut s = dial_as(port, &format!("key-{nick}"));
    send(
        &mut s,
        &ClientMsg::Hello {
            version: PROTOCOL_VERSION,
            nickname: nick.into(),
            identity: format!("key-{nick}"),
            server_password: String::new(),
            admin_password: String::new(),
        },
    );
    match recv(&mut s) {
        ServerMsg::Welcome {
            client_id,
            channels,
            ..
        } => Ok(Conn {
            s,
            id: client_id,
            channels,
        }),
        ServerMsg::Disconnect { reason } => Err(reason),
        m => panic!("unexpected {m:?}"),
    }
}

#[test]
fn community() {
    let port = 19960;
    let dir = std::env::temp_dir().join("s2m-community");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _srv = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &dir)
        .env("S2M_LINK_PREVIEWS", "false")
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(400));

    // the one-time key is in perms.json (and in the log)
    let perms: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("perms.json")).unwrap()).unwrap();
    let key = perms["privilege_key"].as_str().unwrap().to_string();

    let mut owner = connect(port, "Owner").unwrap();
    let mut pleb = connect(port, "Pleb").unwrap();

    // a USER can't create rooms or use a wrong key
    send(
        &mut pleb.s,
        &ClientMsg::UsePrivilegeKey {
            key: "WRONG".into(),
        },
    );
    until(&mut pleb.s, |m| matches!(m, ServerMsg::Error { .. }));

    send(
        &mut owner.s,
        &ClientMsg::UsePrivilegeKey { key: key.clone() },
    );
    until(&mut owner.s, |m| matches!(m, ServerMsg::Notice { .. }));
    // the key works only once
    send(&mut pleb.s, &ClientMsg::UsePrivilegeKey { key });
    until(&mut pleb.s, |m| matches!(m, ServerMsg::Error { .. }));

    // announcement room: everyone reads, only admins post
    send(
        &mut owner.s,
        &ClientMsg::CreateChannel {
            name: "news".into(),
            parent: None,
            topic: String::new(),
            password: String::new(),
            permanent: true,
            max_clients: 0,
            kind: RoomKind::Info,
            description: String::new(),
            icon: String::new(),
            banner: None,
            visible_to: vec![],
            rotate_secs: 0,
            upload_to: vec![],
            opts: RoomOptions::default(),
        },
    );
    let ServerMsg::ChannelAdded(news) =
        until(&mut pleb.s, |m| matches!(m, ServerMsg::ChannelAdded(_)))
    else {
        unreachable!()
    };
    assert_eq!(news.kind, RoomKind::Info);
    send(
        &mut owner.s,
        &ClientMsg::ViewRoom {
            channel: Some(news.id),
        },
    );
    send(
        &mut pleb.s,
        &ClientMsg::ViewRoom {
            channel: Some(news.id),
        },
    );
    until(&mut pleb.s, |m| matches!(m, ServerMsg::History { .. }));
    send(
        &mut pleb.s,
        &ClientMsg::Chat {
            scope: ChatScope::Channel(news.id),
            text: "spam".into(),
            image: None,
        },
    );
    until(&mut pleb.s, |m| matches!(m, ServerMsg::Error { .. }));
    send(
        &mut owner.s,
        &ClientMsg::Chat {
            scope: ChatScope::Channel(news.id),
            text: "# Rules\n- be nice".into(),
            image: None,
        },
    );
    let ServerMsg::Chat { msg, .. } = until(&mut pleb.s, |m| matches!(m, ServerMsg::Chat { .. }))
    else {
        unreachable!()
    };
    assert!(msg.text.starts_with("# Rules"));

    // reactions toggle and count
    send(
        &mut pleb.s,
        &ClientMsg::React {
            scope: ChatScope::Channel(news.id),
            id: msg.id,
            emoji: "🔥".into(),
        },
    );
    let ServerMsg::ChatUpdated { msg: up, .. } =
        until(&mut owner.s, |m| matches!(m, ServerMsg::ChatUpdated { .. }))
    else {
        unreachable!()
    };
    assert_eq!(up.reactions[0].by.len(), 1);

    // history survives for a newcomer
    let mut late = connect(port, "Late").unwrap();
    send(
        &mut late.s,
        &ClientMsg::ViewRoom {
            channel: Some(news.id),
        },
    );
    let ServerMsg::History { messages, .. } = until(
        &mut late.s,
        |m| matches!(m, ServerMsg::History { scope: ChatScope::Channel(c), .. } if *c == news.id),
    ) else {
        unreachable!()
    };
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].reactions.len(), 1);

    // hidden room: only the VIP group sees it
    send(
        &mut owner.s,
        &ClientMsg::SaveGroup(GroupInfo {
            id: 0,
            name: "VIP".into(),
            power: 20,
            perms: 0,
            ..Default::default()
        }),
    );
    let ServerMsg::Groups(groups) = until(&mut owner.s, |m| matches!(m, ServerMsg::Groups(_)))
    else {
        unreachable!()
    };
    let vip = groups.iter().find(|g| g.name == "VIP").unwrap().id;
    let lobby = owner
        .channels
        .iter()
        .find(|c| c.name == "Lobby")
        .unwrap()
        .clone();
    send(
        &mut owner.s,
        &ClientMsg::EditChannel {
            channel_id: lobby.id,
            name: lobby.name.clone(),
            topic: lobby.topic.clone(),
            password: None,
            max_clients: 0,
            kind: RoomKind::Voice,
            description: "Welcome!".into(),
            icon: "🏠".into(),
            banner: None,
            parent: None,
            order: None,
            visible_to: Some(vec![vip]),
            rotate_secs: 0,
            upload_to: None,
            opts: None,
        },
    );
    until(
        &mut pleb.s,
        |m| matches!(m, ServerMsg::ChannelRemoved { id } if *id == lobby.id),
    );
    send(
        &mut owner.s,
        &ClientMsg::SetGroups {
            identity: id("key-Pleb"),
            groups: vec![vip],
        },
    );
    let ServerMsg::Channels(list) = until(&mut pleb.s, |m| matches!(m, ServerMsg::Channels(_)))
    else {
        unreachable!()
    };
    assert!(list.iter().any(|c| c.id == lobby.id && c.icon == "🏠"));

    // forum: post, reply, list
    send(
        &mut owner.s,
        &ClientMsg::CreateChannel {
            name: "clips".into(),
            parent: None,
            topic: String::new(),
            password: String::new(),
            permanent: true,
            max_clients: 0,
            kind: RoomKind::Forum,
            description: String::new(),
            icon: String::new(),
            banner: None,
            visible_to: vec![],
            rotate_secs: 0,
            upload_to: vec![],
            opts: RoomOptions::default(),
        },
    );
    let ServerMsg::ChannelAdded(forum) = until(
        &mut pleb.s,
        |m| matches!(m, ServerMsg::ChannelAdded(c) if c.kind == RoomKind::Forum),
    ) else {
        unreachable!()
    };
    send(&mut pleb.s, &ClientMsg::ForumOpen { channel: forum.id });
    until(&mut pleb.s, |m| matches!(m, ServerMsg::ForumList { .. }));
    send(
        &mut pleb.s,
        &ClientMsg::ForumNewPost {
            channel: forum.id,
            title: "My ace".into(),
            text: "watch this".into(),
            image: None,
        },
    );
    let ServerMsg::ForumList { posts, .. } = until(
        &mut pleb.s,
        |m| matches!(m, ServerMsg::ForumList { posts, .. } if !posts.is_empty()),
    ) else {
        unreachable!()
    };
    send(
        &mut pleb.s,
        &ClientMsg::ForumReply {
            channel: forum.id,
            post: posts[0].id,
            text: "gg".into(),
        },
    );
    let ServerMsg::ForumThread { post, replies, .. } =
        until(&mut pleb.s, |m| matches!(m, ServerMsg::ForumThread { .. }))
    else {
        unreachable!()
    };
    assert_eq!((post.replies, replies.len()), (1, 1));

    // spacer variables are filled in by the server
    send(
        &mut owner.s,
        &ClientMsg::CreateChannel {
            name: "[cspacer]{online} online · {rotate:A|B}".into(),
            parent: None,
            topic: String::new(),
            password: String::new(),
            permanent: true,
            max_clients: 0,
            kind: RoomKind::Voice,
            description: String::new(),
            icon: String::new(),
            banner: None,
            visible_to: vec![],
            rotate_secs: 60,
            upload_to: vec![],
            opts: RoomOptions::default(),
        },
    );
    let ServerMsg::ChannelAdded(sp) = until(
        &mut late.s,
        |m| matches!(m, ServerMsg::ChannelAdded(c) if c.name.starts_with("[cspacer]")),
    ) else {
        unreachable!()
    };
    assert_eq!(sp.shown(), "[cspacer]3 online · A");

    // a VIP can't ban; the owner can, and the ban sticks
    send(
        &mut pleb.s,
        &ClientMsg::Ban {
            client_id: late.id,
            minutes: 0,
            reason: "x".into(),
            by_ip: true,
            by_id: true,
            by_mac: false,
        },
    );
    until(&mut pleb.s, |m| matches!(m, ServerMsg::Error { .. }));
    send(
        &mut owner.s,
        &ClientMsg::Ban {
            client_id: late.id,
            minutes: 10,
            reason: "testing".into(),
            by_ip: true,
            by_id: true,
            by_mac: false,
        },
    );
    until(&mut late.s, |m| matches!(m, ServerMsg::Disconnect { .. }));
    let again = connect(port, "Late");
    assert!(again.is_err_and(|r| r.contains("banned")));
    let _ = owner.id;
}

fn room(name: &str, kind: RoomKind, upload_to: Vec<u32>) -> ClientMsg {
    ClientMsg::CreateChannel {
        name: name.into(),
        parent: None,
        topic: String::new(),
        password: String::new(),
        permanent: true,
        max_clients: 0,
        kind,
        description: String::new(),
        icon: String::new(),
        banner: None,
        visible_to: vec![],
        rotate_secs: 0,
        upload_to,
        opts: RoomOptions::default(),
    }
}

#[test]
fn files_order_and_kicks() {
    let port = 19961;
    let dir = std::env::temp_dir().join("s2m-files");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _srv = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &dir)
        .env("S2M_MAX_FILE_MB", "2")
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(400));
    let perms: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("perms.json")).unwrap()).unwrap();
    let key = perms["privilege_key"].as_str().unwrap().to_string();
    let mut owner = connect(port, "Owner").unwrap();
    let mut user = connect(port, "User").unwrap();
    send(&mut owner.s, &ClientMsg::UsePrivilegeKey { key });
    until(&mut owner.s, |m| matches!(m, ServerMsg::Notice { .. }));

    // a USER may not make a file room
    send(&mut user.s, &room("loot", RoomKind::Files, vec![]));
    until(&mut user.s, |m| matches!(m, ServerMsg::Error { .. }));

    // a file room where only SUPER-USERs upload
    send(
        &mut owner.s,
        &room("configs", RoomKind::Files, vec![GROUP_SUPERUSER]),
    );
    let ServerMsg::ChannelAdded(files) =
        until(&mut user.s, |m| matches!(m, ServerMsg::ChannelAdded(_)))
    else {
        unreachable!()
    };
    assert_eq!(
        (files.kind, files.upload_to.clone()),
        (RoomKind::Files, vec![GROUP_SUPERUSER])
    );
    send(
        &mut user.s,
        &ClientMsg::ViewRoom {
            channel: Some(files.id),
        },
    );
    send(&mut user.s, &ClientMsg::FilesOpen { channel: files.id });
    until(
        &mut user.s,
        |m| matches!(m, ServerMsg::FileList { files, .. } if files.is_empty()),
    );
    let up = |s: &mut Tcp, upload: u32, data: &[u8]| {
        let total = data.len() as u64;
        for (i, piece) in data.chunks(FILE_CHUNK).enumerate() {
            send(
                s,
                &ClientMsg::FileUpload {
                    channel: files.id,
                    upload,
                    name: "../cfg/autoexec.cfg".into(),
                    total,
                    offset: (i * FILE_CHUNK) as u64,
                    data: piece.to_vec(),
                },
            );
        }
    };
    up(&mut user.s, 1, b"bind f +use");
    until(&mut user.s, |m| matches!(m, ServerMsg::Error { .. }));

    // the owner gives them SUPER-USER as well (several groups: the strongest wins)
    send(
        &mut owner.s,
        &ClientMsg::SetGroups {
            identity: id("key-User"),
            groups: vec![GROUP_USER, GROUP_SUPERUSER],
        },
    );
    std::thread::sleep(Duration::from_millis(200));
    let big: Vec<u8> = (0..1_300_000u32).map(|i| (i % 251) as u8).collect();
    up(&mut user.s, 2, &big);
    until(&mut user.s, |m| {
        matches!(
            m,
            ServerMsg::FileUploadAck {
                upload: 2,
                done: true,
                ..
            }
        )
    });
    let ServerMsg::FileList { files: list, .. } = until(
        &mut user.s,
        |m| matches!(m, ServerMsg::FileList { files, .. } if !files.is_empty()),
    ) else {
        unreachable!()
    };
    assert_eq!(
        (list[0].name.as_str(), list[0].size),
        ("autoexec.cfg", big.len() as u64)
    );
    // too big
    up(&mut user.s, 3, &vec![0u8; 3 * 1024 * 1024]);
    until(
        &mut user.s,
        |m| matches!(m, ServerMsg::Error { message } if message.contains("MB")),
    );

    // download comes back in pieces, identical
    send(
        &mut owner.s,
        &ClientMsg::FileDownload {
            channel: files.id,
            file: list[0].id,
        },
    );
    let mut got = vec![];
    while got.len() < big.len() {
        if let ServerMsg::FileData { offset, data, .. } = recv(&mut owner.s) {
            assert_eq!(offset as usize, got.len());
            got.extend(data);
        }
    }
    assert_eq!(got, big);

    // drag and drop: put "configs" first
    let lobby = owner
        .channels
        .iter()
        .filter(|c| c.parent.is_none())
        .min_by_key(|c| c.order)
        .unwrap()
        .id;
    send(
        &mut user.s,
        &ClientMsg::MoveRoom {
            channel_id: files.id,
            parent: None,
            before: Some(lobby),
        },
    );
    until(&mut user.s, |m| matches!(m, ServerMsg::Error { .. }));
    send(
        &mut owner.s,
        &ClientMsg::MoveRoom {
            channel_id: files.id,
            parent: None,
            before: Some(lobby),
        },
    );
    let ServerMsg::ChannelUpdated(c) = until(
        &mut user.s,
        |m| matches!(m, ServerMsg::ChannelUpdated(c) if c.id == files.id),
    ) else {
        unreachable!()
    };
    assert_eq!(c.order, 0);
    // ...and inside another room
    send(
        &mut owner.s,
        &ClientMsg::MoveRoom {
            channel_id: files.id,
            parent: Some(lobby),
            before: None,
        },
    );
    until(
        &mut user.s,
        |m| matches!(m, ServerMsg::ChannelUpdated(c) if c.id == files.id && c.parent == Some(lobby)),
    );

    // kick from a room sends them back to the default room
    let gaming = owner
        .channels
        .iter()
        .find(|c| c.name == "Gaming")
        .unwrap()
        .id;
    send(
        &mut user.s,
        &ClientMsg::JoinChannel {
            channel_id: gaming,
            password: String::new(),
        },
    );
    until(
        &mut owner.s,
        |m| matches!(m, ServerMsg::ClientUpdated(c) if c.id == user.id && c.channel_id == gaming),
    );
    send(
        &mut owner.s,
        &ClientMsg::KickFromRoom {
            client_id: user.id,
            reason: "afk".into(),
        },
    );
    until(
        &mut user.s,
        |m| matches!(m, ServerMsg::Notice { text } if text.contains("afk")),
    );
}

fn room_opts(name: &str, kind: RoomKind, opts: RoomOptions) -> ClientMsg {
    ClientMsg::CreateChannel {
        name: name.into(),
        parent: None,
        topic: String::new(),
        password: String::new(),
        permanent: true,
        max_clients: 0,
        kind,
        description: String::new(),
        icon: String::new(),
        banner: None,
        visible_to: vec![],
        rotate_secs: 0,
        upload_to: vec![],
        opts,
    }
}

#[test]
fn announcements_and_forum_editing() {
    let port = 19962;
    let dir = std::env::temp_dir().join("s2m-editing");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _srv = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &dir)
        .env("S2M_LINK_PREVIEWS", "false")
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(400));
    let perms: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("perms.json")).unwrap()).unwrap();
    let key = perms["privilege_key"].as_str().unwrap().to_string();
    let mut owner = connect(port, "Owner").unwrap();
    let mut user = connect(port, "User").unwrap();
    send(&mut owner.s, &ClientMsg::UsePrivilegeKey { key });
    until(&mut owner.s, |m| matches!(m, ServerMsg::Notice { .. }));

    // announcements where SUPER-USERs post too, no reactions
    send(
        &mut owner.s,
        &room_opts(
            "events",
            RoomKind::Info,
            RoomOptions {
                post_to: vec![GROUP_SUPERUSER],
                no_reactions: true,
                ..Default::default()
            },
        ),
    );
    let ServerMsg::ChannelAdded(ev) =
        until(&mut user.s, |m| matches!(m, ServerMsg::ChannelAdded(_)))
    else {
        unreachable!()
    };
    send(
        &mut user.s,
        &ClientMsg::ViewRoom {
            channel: Some(ev.id),
        },
    );
    let announce = |title: &str| ClientMsg::Announce {
        channel: ev.id,
        title: title.into(),
        text: "**Saturday** 21h in <#1>".into(),
        image: None,
        images: vec![],
        color: Some([227, 72, 80]),
        pin: true,
        notify: true,
    };
    send(&mut user.s, &announce("nope"));
    until(&mut user.s, |m| matches!(m, ServerMsg::Error { .. }));
    send(
        &mut owner.s,
        &ClientMsg::SetGroups {
            identity: id("key-User"),
            groups: vec![GROUP_USER, GROUP_SUPERUSER],
        },
    );
    std::thread::sleep(Duration::from_millis(200));
    send(&mut user.s, &announce("Tournament"));
    let ServerMsg::Chat { msg, .. } = until(
        &mut user.s,
        |m| matches!(m, ServerMsg::Chat { msg, .. } if msg.title == "Tournament"),
    ) else {
        unreachable!()
    };
    assert!(msg.pinned && msg.color == Some([227, 72, 80]));
    // the owner can see it but isn't reading the room: gets the ping
    until(
        &mut owner.s,
        |m| matches!(m, ServerMsg::Announcement { title, .. } if title == "Tournament"),
    );
    // reactions are off here
    send(
        &mut user.s,
        &ClientMsg::React {
            scope: ChatScope::Channel(ev.id),
            id: msg.id,
            emoji: "👍".into(),
        },
    );
    until(
        &mut user.s,
        |m| matches!(m, ServerMsg::Error { message } if message.contains("Reactions")),
    );
    // edit and unpin
    send(
        &mut user.s,
        &ClientMsg::EditMessage {
            scope: ChatScope::Channel(ev.id),
            id: msg.id,
            title: "Tournament (moved)".into(),
            text: "Sunday".into(),
            image: None,
            images: vec![],
            color: None,
        },
    );
    until(
        &mut user.s,
        |m| matches!(m, ServerMsg::ChatUpdated { msg, .. } if msg.title == "Tournament (moved)" && msg.edited > 0),
    );
    send(
        &mut user.s,
        &ClientMsg::PinMessage {
            scope: ChatScope::Channel(ev.id),
            id: msg.id,
            pinned: false,
        },
    );
    until(
        &mut user.s,
        |m| matches!(m, ServerMsg::ChatUpdated { msg, .. } if !msg.pinned),
    );

    // forum with tags that must be used, replies only for SUPER-USERs
    let tags = vec![
        ForumTag {
            id: 0,
            name: "Bug".into(),
            emoji: "🐞".into(),
            color: None,
        },
        ForumTag {
            id: 0,
            name: "Idea".into(),
            emoji: String::new(),
            color: None,
        },
    ];
    send(
        &mut owner.s,
        &room_opts(
            "ideas",
            RoomKind::Forum,
            RoomOptions {
                tags,
                require_tag: true,
                reply_to: vec![GROUP_ADMIN],
                ..Default::default()
            },
        ),
    );
    let ServerMsg::ChannelAdded(fo) = until(
        &mut user.s,
        |m| matches!(m, ServerMsg::ChannelAdded(c) if c.name == "ideas"),
    ) else {
        unreachable!()
    };
    assert_eq!(
        fo.opts.tags.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![1, 2]
    );
    send(&mut user.s, &ClientMsg::ForumOpen { channel: fo.id });
    let save = |post: Option<u64>, tags: Vec<u32>| ClientMsg::ForumSave {
        channel: fo.id,
        post,
        title: "Map pool".into(),
        text: "- add Anubis".into(),
        image: None,
        images: vec![],
        tags,
        color: None,
    };
    send(&mut user.s, &save(None, vec![]));
    until(
        &mut user.s,
        |m| matches!(m, ServerMsg::Error { message } if message.contains("tag")),
    );
    send(&mut user.s, &save(None, vec![2, 99]));
    let ServerMsg::ForumList { posts, .. } = until(
        &mut user.s,
        |m| matches!(m, ServerMsg::ForumList { posts, .. } if !posts.is_empty()),
    ) else {
        unreachable!()
    };
    assert_eq!(posts[0].tags, vec![2]);
    let pid = posts[0].id;
    // only admins reply here
    send(
        &mut user.s,
        &ClientMsg::ForumReply {
            channel: fo.id,
            post: pid,
            text: "me?".into(),
        },
    );
    until(
        &mut user.s,
        |m| matches!(m, ServerMsg::Error { message } if message.contains("reply")),
    );
    // the author edits; the owner pins and closes
    send(
        &mut user.s,
        &ClientMsg::ForumOpenPost {
            channel: fo.id,
            post: pid,
        },
    );
    send(&mut user.s, &save(Some(pid), vec![1]));
    until(
        &mut user.s,
        |m| matches!(m, ServerMsg::ForumThread { post, .. } if post.tags == vec![1] && post.edited > 0),
    );
    send(&mut owner.s, &ClientMsg::ForumOpen { channel: fo.id });
    send(
        &mut owner.s,
        &ClientMsg::ForumReply {
            channel: fo.id,
            post: pid,
            text: "ok".into(),
        },
    );
    send(
        &mut owner.s,
        &ClientMsg::ForumModerate {
            channel: fo.id,
            post: pid,
            pinned: Some(true),
            locked: Some(true),
        },
    );
    let ServerMsg::ForumThread { post, replies, .. } = until(
        &mut user.s,
        |m| matches!(m, ServerMsg::ForumThread { post, .. } if post.locked),
    ) else {
        unreachable!()
    };
    assert!(post.pinned && replies.len() == 1);
    send(
        &mut owner.s,
        &ClientMsg::ForumDeleteReply {
            channel: fo.id,
            post: pid,
            reply: replies[0].id,
        },
    );
    until(
        &mut user.s,
        |m| matches!(m, ServerMsg::ForumThread { replies, .. } if replies.is_empty()),
    );
}

#[test]
fn rules_gate() {
    let port = 19963;
    let dir = std::env::temp_dir().join("s2m-gate");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _srv = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &dir)
        .env("S2M_LINK_PREVIEWS", "false")
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(400));
    let perms: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("perms.json")).unwrap()).unwrap();
    let key = perms["privilege_key"].as_str().unwrap().to_string();
    let mut owner = connect(port, "Owner").unwrap();
    // someone who was here before the gate keeps their place
    let old = connect(port, "Old").unwrap();
    send(&mut owner.s, &ClientMsg::UsePrivilegeKey { key });
    until(&mut owner.s, |m| matches!(m, ServerMsg::Notice { .. }));
    send(
        &mut owner.s,
        &room_opts("rules", RoomKind::Info, RoomOptions::default()),
    );
    let ServerMsg::ChannelAdded(rules) = until(
        &mut owner.s,
        |m| matches!(m, ServerMsg::ChannelAdded(c) if c.name == "rules"),
    ) else {
        unreachable!()
    };
    let gaming = owner
        .channels
        .iter()
        .find(|c| c.name == "Gaming")
        .unwrap()
        .id;
    let mut st = ServerSettings {
        name: "Gate test".into(),
        max_clients: 32,
        relay: true,
        ..Default::default()
    };
    st.gate = RulesGate {
        enabled: true,
        room: Some(rules.id),
        accept_group: GROUP_SUPERUSER,
        style: GateStyle::Hide,
        button: "I agree".into(),
    };
    send(&mut owner.s, &ClientMsg::UpdateServer(st.clone()));
    until(
        &mut owner.s,
        |m| matches!(m, ServerMsg::Notice { text } if text == "Server saved"),
    );
    drop(old);

    // a new person sees only the lobby and the rules
    let mut new = connect(port, "New").unwrap();
    let names: Vec<String> = new.channels.iter().map(|c| c.name.clone()).collect();
    assert!(
        names.contains(&"rules".to_string()) && !names.contains(&"Gaming".to_string()),
        "{names:?}"
    );
    send(
        &mut new.s,
        &ClientMsg::JoinChannel {
            channel_id: gaming,
            password: String::new(),
        },
    );
    send(
        &mut new.s,
        &ClientMsg::Chat {
            scope: ChatScope::Server,
            text: "hi".into(),
            image: None,
        },
    );
    until(
        &mut new.s,
        |m| matches!(m, ServerMsg::Error { message } if message.contains("rules")),
    );

    // blur style: every room is listed, still locked
    st.gate.style = GateStyle::Blur;
    send(&mut owner.s, &ClientMsg::UpdateServer(st.clone()));
    let ServerMsg::Channels(list) = until(&mut new.s, |m| matches!(m, ServerMsg::Channels(_)))
    else {
        unreachable!()
    };
    assert!(list.iter().any(|c| c.id == gaming));
    send(
        &mut new.s,
        &ClientMsg::JoinChannel {
            channel_id: gaming,
            password: String::new(),
        },
    );

    // accepting gives the chosen group and the whole server
    send(&mut new.s, &ClientMsg::AcceptRules);
    let ServerMsg::ClientUpdated(me) = until(
        &mut new.s,
        |m| matches!(m, ServerMsg::ClientUpdated(c) if c.id == new.id && c.groups.contains(&GROUP_SUPERUSER)),
    ) else {
        unreachable!()
    };
    assert!(!me.groups.contains(&GROUP_NEWCOMER));
    until(&mut new.s, |m| matches!(m, ServerMsg::Channels(_)));
    send(
        &mut new.s,
        &ClientMsg::JoinChannel {
            channel_id: gaming,
            password: String::new(),
        },
    );
    until(
        &mut new.s,
        |m| matches!(m, ServerMsg::ClientUpdated(c) if c.id == new.id && c.channel_id == gaming),
    );
    // and the old member never had to
    let old = connect(port, "Old").unwrap();
    assert!(old.channels.iter().any(|c| c.id == gaming));
}

#[test]
fn game_and_presence() {
    let port = 19964;
    let dir = std::env::temp_dir().join("s2m-presence");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _srv = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &dir)
        .env("S2M_LINK_PREVIEWS", "false")
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(400));
    let mut a = connect(port, "Ana").unwrap();
    let mut b = connect(port, "Rui").unwrap();
    // the game shows to others, trimmed
    send(
        &mut a.s,
        &ClientMsg::SetGame {
            game: format!("VALORANT{}", "x".repeat(80)),
        },
    );
    let ServerMsg::ClientUpdated(c) = until(
        &mut b.s,
        |m| matches!(m, ServerMsg::ClientUpdated(c) if c.id == a.id && !c.game.is_empty()),
    ) else {
        unreachable!()
    };
    assert!(c.game.starts_with("VALORANT") && c.game.chars().count() <= 40);

    let query = || {
        let q = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        q.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        q.send_to(&[UDP_QUERY, 9, 0, 0, 0], ("127.0.0.1", port))
            .unwrap();
        let mut qb = [0u8; 4096];
        let (n, _) = q.recv_from(&mut qb).unwrap();
        ServerQuery::decode_any(&qb[5..n]).unwrap()
    };
    let info = query();
    assert_eq!(info.people.len(), 2);
    let ana = info.people.iter().find(|p| p.name == "Ana").unwrap();
    assert!(ana.id.len() <= PRESENCE_ID_LEN && id("key-Ana").starts_with(&ana.id));
    assert!(ana.game.starts_with("VALORANT"));
    // hiding takes Ana out of the public list
    send(&mut a.s, &ClientMsg::SetPresence { hidden: true });
    std::thread::sleep(Duration::from_millis(200));
    let info = query();
    assert!(info.people.iter().all(|p| p.name != "Ana"));
    assert_eq!(info.online, 2);
    // friend requests go to whoever here has that friend ID, and nowhere else
    send(
        &mut a.s,
        &ClientMsg::Friend {
            to_code: friend_code(&id("key-Rui")),
            note: FriendNote::Request,
        },
    );
    let ServerMsg::Friend {
        from_identity,
        from_name,
        note,
    } = until(&mut b.s, |m| matches!(m, ServerMsg::Friend { .. }))
    else {
        unreachable!()
    };
    assert_eq!(
        (from_identity.as_str(), from_name.as_str(), note),
        (id("key-Ana").as_str(), "Ana", FriendNote::Request)
    );
    send(
        &mut b.s,
        &ClientMsg::Friend {
            to_code: friend_code(&id("key-Ana")),
            note: FriendNote::Accept,
        },
    );
    until(&mut a.s, |m| {
        matches!(
            m,
            ServerMsg::Friend {
                note: FriendNote::Accept,
                ..
            }
        )
    });
    // a messenger link (not in the server) talks to Rui and gets the answer back
    let mut m = dial_as(port, "key-Eva");
    send(
        &mut m,
        &ClientMsg::Messenger {
            version: PROTOCOL_VERSION,
            identity: "key-Eva".into(),
            nickname: "Eva".into(),
            server_password: String::new(),
        },
    );
    assert!(matches!(recv(&mut m), ServerMsg::MessengerReady));
    send(
        &mut m,
        &ClientMsg::FriendChat {
            to_code: friend_code(&id("key-Rui")),
            text: "hi from outside".into(),
            poke: false,
        },
    );
    let ServerMsg::FriendChat {
        from_name, text, ..
    } = until(&mut b.s, |m| matches!(m, ServerMsg::FriendChat { .. }))
    else {
        unreachable!()
    };
    assert_eq!(
        (from_name.as_str(), text.as_str()),
        ("Eva", "hi from outside")
    );
    send(
        &mut b.s,
        &ClientMsg::FriendChat {
            to_code: friend_code(&id("key-Eva")),
            text: "hey".into(),
            poke: false,
        },
    );
    until(
        &mut m,
        |x| matches!(x, ServerMsg::FriendChat { text, .. } if text == "hey"),
    );
    // the link is invisible: still two people online
    send(&mut a.s, &ClientMsg::SetPresence { hidden: false });
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(query().online, 2);
    // plain users read the server chat but can't write in it, nor clear chats
    send(
        &mut a.s,
        &ClientMsg::Chat {
            scope: ChatScope::Server,
            text: "hello all".into(),
            image: None,
        },
    );
    until(
        &mut a.s,
        |m| matches!(m, ServerMsg::Error { message } if message.contains("server chat")),
    );
    send(
        &mut a.s,
        &ClientMsg::ClearChat {
            scope: ChatScope::Server,
        },
    );
    until(
        &mut a.s,
        |m| matches!(m, ServerMsg::Error { message } if message.contains("clear")),
    );
    let _ = (&mut b.channels, &mut a.channels);
}

#[test]
fn mentions_status_and_search() {
    let port = 19965;
    let dir = std::env::temp_dir().join("s2m-mentions");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _srv = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &dir)
        .env("S2M_LINK_PREVIEWS", "false")
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(400));
    let mut a = connect(port, "Ana").unwrap();
    let mut b = connect(port, "Rui").unwrap();
    let lobby = a
        .channels
        .iter()
        .find(|c| c.name == "Lobby")
        .map(|c| c.id)
        .expect("lobby");
    // a message with @Rui reaches Rui as a mention, not Ana
    send(
        &mut a.s,
        &ClientMsg::Chat {
            scope: ChatScope::Channel(lobby),
            text: "@Rui ranked tonight?".into(),
            image: None,
        },
    );
    let ServerMsg::Mentioned { scope, msg } =
        until(&mut b.s, |m| matches!(m, ServerMsg::Mentioned { .. }))
    else {
        unreachable!()
    };
    assert_eq!(scope, ChatScope::Channel(lobby));
    assert_eq!(msg.from_name, "Ana");
    // a status shows to others, trimmed to 60 characters
    send(
        &mut b.s,
        &ClientMsg::SetStatus {
            text: "x".repeat(90),
        },
    );
    until(&mut a.s, |m| match m {
        ServerMsg::ClientUpdated(c) => c.id == b.id && c.status.chars().count() == 60,
        _ => false,
    });
    // search finds the message by any of its words
    send(
        &mut b.s,
        &ClientMsg::Search {
            query: "TONIGHT ranked".into(),
        },
    );
    let ServerMsg::SearchResults { hits, .. } =
        until(&mut b.s, |m| matches!(m, ServerMsg::SearchResults { .. }))
    else {
        unreachable!()
    };
    assert_eq!(hits.len(), 1);
    send(
        &mut b.s,
        &ClientMsg::Search {
            query: "nothing here".into(),
        },
    );
    let ServerMsg::SearchResults { hits, .. } =
        until(&mut b.s, |m| matches!(m, ServerMsg::SearchResults { .. }))
    else {
        unreachable!()
    };
    assert!(hits.is_empty());
}

fn connect_pw(port: u16, nick: &str, pw: &str) -> Result<Conn, String> {
    let mut s = dial_as(port, &format!("key-{nick}"));
    send(
        &mut s,
        &ClientMsg::Hello {
            version: PROTOCOL_VERSION,
            nickname: nick.into(),
            identity: format!("key-{nick}"),
            server_password: pw.into(),
            admin_password: String::new(),
        },
    );
    match recv(&mut s) {
        ServerMsg::Welcome {
            client_id,
            channels,
            ..
        } => Ok(Conn {
            s,
            id: client_id,
            channels,
        }),
        ServerMsg::Disconnect { reason } => Err(reason),
        m => panic!("unexpected {m:?}"),
    }
}

#[test]
fn invites_audit_and_backup() {
    let port = 19966;
    let dir = std::env::temp_dir().join("s2m-invites");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _srv = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &dir)
        .env("S2M_PASSWORD", "secret")
        .env("S2M_LINK_PREVIEWS", "false")
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(400));
    let perms: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("perms.json")).unwrap()).unwrap();
    let key = perms["privilege_key"].as_str().unwrap().to_string();
    // the password is still needed without an invite
    assert!(connect_pw(port, "Nope", "")
        .err()
        .unwrap()
        .contains("password"));
    let mut owner = connect_pw(port, "Owner", "secret").unwrap();
    // a plain USER can't make invites or read the log
    send(
        &mut owner.s,
        &ClientMsg::CreateInvite {
            hours: 1,
            max_uses: 1,
            room: None,
            group: None,
        },
    );
    until(&mut owner.s, |m| matches!(m, ServerMsg::Error { .. }));
    send(&mut owner.s, &ClientMsg::UsePrivilegeKey { key });
    until(&mut owner.s, |m| matches!(m, ServerMsg::Notice { .. }));
    // a room to start in, given with the invite
    let room = owner
        .channels
        .iter()
        .find(|c| c.kind == RoomKind::Voice && c.name != "Lobby" && spacer_kind(&c.name).is_none())
        .map(|c| c.id);
    send(
        &mut owner.s,
        &ClientMsg::CreateInvite {
            hours: 24,
            max_uses: 1,
            room,
            group: Some(GROUP_SUPERUSER),
        },
    );
    let ServerMsg::InviteCreated(inv) =
        until(&mut owner.s, |m| matches!(m, ServerMsg::InviteCreated(_)))
    else {
        unreachable!()
    };
    assert_eq!(inv.code.len(), 10);
    // the invite works without the password, once
    let guest = connect_pw(port, "Guest", &format!("{INVITE_PREFIX}{}", inv.code)).unwrap();
    if let Some(r) = room {
        let me = until(
            &mut owner.s,
            |m| matches!(m, ServerMsg::ClientJoined(c) if c.nickname == "Guest"),
        );
        let ServerMsg::ClientJoined(c) = me else {
            unreachable!()
        };
        assert_eq!(c.channel_id, r);
        assert!(c.groups.contains(&GROUP_SUPERUSER));
    }
    drop(guest);
    // invited people come back without the password
    std::thread::sleep(Duration::from_millis(200));
    let back = connect_pw(port, "Guest", "");
    assert!(back.is_ok());
    drop(back);
    let used = connect_pw(port, "Guest2", &format!("{INVITE_PREFIX}{}", inv.code));
    assert!(used.err().unwrap().contains("invite"));
    // the log has the invite, its use and the privilege key, newest first
    send(&mut owner.s, &ClientMsg::GetAudit);
    let ServerMsg::Audit(log) = until(&mut owner.s, |m| matches!(m, ServerMsg::Audit(_))) else {
        unreachable!()
    };
    let kinds: Vec<AuditKind> = log.iter().map(|e| e.kind).collect();
    assert_eq!(kinds[0], AuditKind::JoinedByInvite);
    assert!(kinds.contains(&AuditKind::InviteCreated));
    assert!(kinds.contains(&AuditKind::PrivilegeKey));
    // revoking empties the list
    send(
        &mut owner.s,
        &ClientMsg::RevokeInvite {
            code: inv.code.clone(),
        },
    );
    let ServerMsg::Invites(list) = until(&mut owner.s, |m| matches!(m, ServerMsg::Invites(_)))
    else {
        unreachable!()
    };
    assert!(list.is_empty());
    // a backup by hand lands in data/backups
    send(&mut owner.s, &ClientMsg::BackupNow);
    let ServerMsg::BackupDone { name, bytes } =
        until(&mut owner.s, |m| matches!(m, ServerMsg::BackupDone { .. }))
    else {
        unreachable!()
    };
    assert!(bytes > 0);
    assert!(dir.join("backups").join(&name).exists());
}

#[test]
fn identity_is_proven_not_claimed() {
    let port = 19967;
    let dir = std::env::temp_dir().join("s2m-proven");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _srv = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &dir)
        .env("S2M_LINK_PREVIEWS", "false")
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(400));
    let mut ana = connect(port, "Ana").unwrap();
    // someone who copies Ana's identity into Hello is still themselves
    let mut s = dial(port);
    send(
        &mut s,
        &ClientMsg::Hello {
            version: PROTOCOL_VERSION,
            nickname: "Fake".into(),
            identity: id("key-Ana"),
            server_password: String::new(),
            admin_password: String::new(),
        },
    );
    let ServerMsg::Welcome {
        clients, client_id, ..
    } = recv(&mut s)
    else {
        panic!()
    };
    let me = clients.iter().find(|c| c.id == client_id).unwrap();
    assert_ne!(me.identity, id("key-Ana"));
    let a = clients.iter().find(|c| c.id == ana.id).unwrap();
    assert_eq!(a.identity, id("key-Ana"));
    // and nobody ever sees the secret
    assert!(!clients.iter().any(|c| c.identity.contains("key-")));
    send(&mut ana.s, &ClientMsg::Ping { t: 0 });
}

#[test]
fn bots_over_websocket() {
    let port = 19968;
    let bot_port = 19969;
    let dir = std::env::temp_dir().join("s2m-bots");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _srv = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_BOT_PORT", bot_port.to_string())
        .env("S2M_BOT_BIND", "127.0.0.1")
        .env("S2M_DATA", &dir)
        .env("S2M_LINK_PREVIEWS", "false")
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(500));
    let perms: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("perms.json")).unwrap()).unwrap();
    let key = perms["privilege_key"].as_str().unwrap().to_string();
    let mut owner = connect(port, "Owner").unwrap();
    send(&mut owner.s, &ClientMsg::UsePrivilegeKey { key });
    until(&mut owner.s, |m| matches!(m, ServerMsg::Notice { .. }));
    send(
        &mut owner.s,
        &ClientMsg::CreateBot {
            name: "DJ Monkey".into(),
            group: None,
        },
    );
    let ServerMsg::BotToken { token, .. } =
        until(&mut owner.s, |m| matches!(m, ServerMsg::BotToken { .. }))
    else {
        unreachable!()
    };
    assert!(token.starts_with("s2mbot_"));
    // the token isn't stored in plain text
    assert!(!std::fs::read_to_string(dir.join("admin.json"))
        .unwrap()
        .contains(&token));

    let ws_url = format!("ws://127.0.0.1:{bot_port}/");
    let open = || {
        let s = TcpStream::connect(("127.0.0.1", bot_port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        tungstenite::client(ws_url.as_str(), s).unwrap().0
    };
    use tungstenite::Message;
    // next JSON message (pings are answered by the library)
    fn next(ws: &mut tungstenite::WebSocket<TcpStream>) -> serde_json::Value {
        loop {
            if let tungstenite::Message::Text(t) = ws.read().unwrap() {
                return serde_json::from_str(&t).unwrap();
            }
        }
    }
    // a wrong token is refused
    let mut bad = open();
    bad.send(Message::Text(r#"{"token":"s2mbot_nope"}"#.into()))
        .unwrap();
    assert_eq!(next(&mut bad)["error"], "Wrong token");

    let mut ws = open();
    ws.send(Message::Text(
        serde_json::json!({ "token": token }).to_string(),
    ))
    .unwrap();
    let welcome = next(&mut ws);
    let lobby = welcome["Welcome"]["default_channel"]
        .as_u64()
        .expect("welcome");
    // others see a bot
    let joined = until(
        &mut owner.s,
        |m| matches!(m, ServerMsg::ClientJoined(c) if c.nickname == "DJ Monkey"),
    );
    let ServerMsg::ClientJoined(c) = joined else {
        unreachable!()
    };
    assert!(c.bot);
    // it talks in chat with JSON
    ws.send(Message::Text(
        serde_json::json!({"Chat": {"scope": {"Channel": lobby}, "text": "now playing: a song", "image": null}}).to_string(),
    ))
    .unwrap();
    let ServerMsg::Chat { msg, .. } = until(&mut owner.s, |m| matches!(m, ServerMsg::Chat { .. }))
    else {
        unreachable!()
    };
    assert_eq!(msg.text, "now playing: a song");
    // and hears chat as JSON
    send(
        &mut owner.s,
        &ClientMsg::Chat {
            scope: ChatScope::Channel(lobby as u32),
            text: "!play test".into(),
            image: None,
        },
    );
    loop {
        let v = next(&mut ws);
        if v["Chat"]["msg"]["text"] == "!play test" {
            break;
        }
    }
    // things bots can't do, and sound frames don't break anything
    ws.send(Message::Text(r#"{"UsePrivilegeKey":{"key":"x"}}"#.into()))
        .unwrap();
    ws.send(Message::Binary(vec![0xF8, 0xFF, 0xFE])).unwrap();
    loop {
        let v = next(&mut ws);
        if v.get("error").is_some() {
            assert!(v["error"].as_str().unwrap().contains("UsePrivilegeKey"));
            break;
        }
    }
    // removing the bot disconnects it
    send(&mut owner.s, &ClientMsg::ListBots);
    let ServerMsg::Bots(list) = until(&mut owner.s, |m| matches!(m, ServerMsg::Bots(_))) else {
        unreachable!()
    };
    assert!(list[0].online);
    send(&mut owner.s, &ClientMsg::DeleteBot { id: list[0].id });
    until(&mut owner.s, |m| matches!(m, ServerMsg::ClientLeft { .. }));
}

#[test]
fn ban_by_network_card() {
    let port = 19970;
    let dir = std::env::temp_dir().join("s2m-macban");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _srv = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &dir)
        .env("S2M_LINK_PREVIEWS", "false")
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(400));
    let perms: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("perms.json")).unwrap()).unwrap();
    let key = perms["privilege_key"].as_str().unwrap().to_string();
    let mut owner = connect(port, "Owner").unwrap();
    send(&mut owner.s, &ClientMsg::UsePrivilegeKey { key });
    until(&mut owner.s, |m| matches!(m, ServerMsg::Notice { .. }));
    let dev = |mac: &str| {
        ClientMsg::Device(DeviceInfo {
            os: "Windows".into(),
            client: "test".into(),
            kind: "desktop".into(),
            arch: "x86_64".into(),
            mac: mac.into(),
        })
    };
    let mut bad = connect(port, "Bad").unwrap();
    send(&mut bad.s, &dev("aabbccdd"));
    std::thread::sleep(Duration::from_millis(200));
    // nothing chosen: refused
    send(
        &mut owner.s,
        &ClientMsg::Ban {
            client_id: bad.id,
            minutes: 0,
            reason: "x".into(),
            by_ip: false,
            by_id: false,
            by_mac: false,
        },
    );
    until(&mut owner.s, |m| matches!(m, ServerMsg::Error { .. }));
    // by MAC only
    send(
        &mut owner.s,
        &ClientMsg::Ban {
            client_id: bad.id,
            minutes: 0,
            reason: "cheating".into(),
            by_ip: false,
            by_id: false,
            by_mac: true,
        },
    );
    until(&mut bad.s, |m| matches!(m, ServerMsg::Disconnect { .. }));
    // a new profile (another identity) on the same PC is let in, then thrown out when its card shows up
    let mut again = connect(port, "BadTwo").unwrap();
    send(&mut again.s, &dev("aabbccdd"));
    let ServerMsg::Disconnect { reason } =
        until(&mut again.s, |m| matches!(m, ServerMsg::Disconnect { .. }))
    else {
        unreachable!()
    };
    assert!(reason.contains("banned"));
    // another PC is fine
    let mut other = connect(port, "Other").unwrap();
    send(&mut other.s, &dev("11223344"));
    send(&mut other.s, &ClientMsg::Ping { t: 1 });
    until(&mut other.s, |m| matches!(m, ServerMsg::Pong { .. }));
}

/// `seed-demo` fills a fresh server with every kind of room, groups, posts and bots.
#[test]
fn seed_demo_builds_a_showcase() {
    let port = 19971;
    let dir = std::env::temp_dir().join(format!("s2m-demo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _srv = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &dir)
        .env("S2M_LINK_PREVIEWS", "false")
        .env("S2M_BOT_PORT", "0")
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(600));
    let seed = || {
        Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
            .arg("seed-demo")
            .env("S2M_PORT", port.to_string())
            .env("S2M_DATA", &dir)
            .output()
            .unwrap()
    };
    let out = seed();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(
        out.status.success(),
        "{text}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("Done!"), "{text}");
    assert!(!text.contains('✗'), "a step failed:\n{text}");
    assert!(dir.join("demo-bots.yml").exists());

    // a visitor sees the rooms, the groups and the forum posts
    let mut v = connect(port, "Visitor").unwrap();
    for name in [
        "Announcements",
        "General",
        "Forum",
        "Downloads",
        "Competitive",
        "Music",
    ] {
        assert!(v.channels.iter().any(|c| c.name == name), "no room {name}");
    }
    assert!(
        !v.channels.iter().any(|c| c.name == "Staff"),
        "the staff room is hidden"
    );
    let forum = v.channels.iter().find(|c| c.name == "Forum").unwrap().id;
    send(
        &mut v.s,
        &ClientMsg::ViewRoom {
            channel: Some(forum),
        },
    );
    let n = match until(&mut v.s, |m| matches!(m, ServerMsg::ForumList { .. })) {
        ServerMsg::ForumList { posts, .. } => posts.len(),
        _ => 0,
    };
    assert_eq!(n, 5);

    // only once, unless asked again
    let again = seed();
    assert!(!again.status.success());
    let _ = std::fs::remove_dir_all(&dir);
}

/// An admin picks the voice room people land in; only open voice rooms qualify.
#[test]
fn admin_picks_the_room_people_start_in() {
    let port = 19972;
    let dir = std::env::temp_dir().join(format!("s2m-defroom-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _srv = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &dir)
        .env("S2M_ADMIN_PASSWORD", "boss")
        .env("S2M_BOT_PORT", "0")
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(500));
    let mut a = dial_as(port, "admin-secret");
    send(
        &mut a,
        &ClientMsg::Hello {
            version: PROTOCOL_VERSION,
            nickname: "Admin".into(),
            identity: String::new(),
            server_password: String::new(),
            admin_password: "boss".into(),
        },
    );
    until(&mut a, |m| matches!(m, ServerMsg::Welcome { .. }));
    let make = |a: &mut Tcp, name: &str| -> u32 {
        send(a, &room(name, RoomKind::Voice, vec![]));
        match until(
            a,
            |m| matches!(m, ServerMsg::ChannelAdded(c) if c.name == name),
        ) {
            ServerMsg::ChannelAdded(c) => c.id,
            _ => unreachable!(),
        }
    };
    let hall = make(&mut a, "Hall");
    send(&mut a, &ClientMsg::SetDefaultRoom { channel_id: hall });
    until(
        &mut a,
        |m| matches!(m, ServerMsg::DefaultRoom { channel } if *channel == hall),
    );

    // newcomers land in the hall
    let mut w = dial_as(port, "w-secret");
    send(
        &mut w,
        &ClientMsg::Hello {
            version: PROTOCOL_VERSION,
            nickname: "Watcher".into(),
            identity: String::new(),
            server_password: String::new(),
            admin_password: String::new(),
        },
    );
    match until(&mut w, |m| matches!(m, ServerMsg::Welcome { .. })) {
        ServerMsg::Welcome {
            default_channel,
            clients,
            client_id,
            ..
        } => {
            assert_eq!(default_channel, hall);
            let mine = clients.iter().find(|c| c.id == client_id).unwrap();
            assert_eq!(mine.channel_id, hall);
        }
        _ => unreachable!(),
    }

    // a text room can't be the start
    send(&mut a, &room("chat", RoomKind::Text, vec![]));
    let chat = match until(
        &mut a,
        |m| matches!(m, ServerMsg::ChannelAdded(c) if c.name == "chat"),
    ) {
        ServerMsg::ChannelAdded(c) => c.id,
        _ => unreachable!(),
    };
    send(&mut a, &ClientMsg::SetDefaultRoom { channel_id: chat });
    until(&mut a, |m| matches!(m, ServerMsg::Error { .. }));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The home page: admins arrange it, everyone gets it with live previews of the pages.
#[test]
fn home_page_and_previews() {
    let port = 19973;
    let dir = std::env::temp_dir().join(format!("s2m-home-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _srv = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &dir)
        .env("S2M_ADMIN_PASSWORD", "boss")
        .env("S2M_BOT_PORT", "0")
        .env("S2M_LINK_PREVIEWS", "false")
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(500));
    let hello = |s: &mut Tcp, nick: &str, admin: &str| {
        send(
            s,
            &ClientMsg::Hello {
                version: PROTOCOL_VERSION,
                nickname: nick.into(),
                identity: String::new(),
                server_password: String::new(),
                admin_password: admin.into(),
            },
        );
    };
    let mut a = dial_as(port, "home-admin");
    hello(&mut a, "Admin", "boss");
    until(&mut a, |m| matches!(m, ServerMsg::Previews(_)));
    send(&mut a, &room("news", RoomKind::Text, vec![]));
    let news = match until(
        &mut a,
        |m| matches!(m, ServerMsg::ChannelAdded(c) if c.name == "news"),
    ) {
        ServerMsg::ChannelAdded(c) => c.id,
        _ => unreachable!(),
    };
    send(
        &mut a,
        &ClientMsg::ViewRoom {
            channel: Some(news),
        },
    );
    send(
        &mut a,
        &ClientMsg::Chat {
            scope: ChatScope::Channel(news),
            text: "**big** news".into(),
            image: None,
        },
    );
    // the card's preview follows the room, without the markup
    match until(
        &mut a,
        |m| matches!(m, ServerMsg::Previews(p) if p.iter().any(|p| p.channel == news)),
    ) {
        ServerMsg::Previews(p) => {
            let p = p.iter().find(|p| p.channel == news).unwrap();
            assert_eq!(p.line, "Admin: big news");
            assert_eq!(p.count, 1);
        }
        _ => unreachable!(),
    }
    send(
        &mut a,
        &ClientMsg::SetHome(HomeLayout {
            title: "Welcome".into(),
            sections: vec![HomeSection {
                title: "Community".into(),
                cards: vec![
                    HomeCard {
                        channel: news,
                        size: CardSize::Big,
                    },
                    HomeCard {
                        channel: 1,
                        size: CardSize::Small,
                    },
                ],
            }],
            ..Default::default()
        }),
    );
    until(&mut a, |m| matches!(m, ServerMsg::Home(_)));

    // someone new gets the page (voice rooms can't be cards) and the previews
    let mut v = dial_as(port, "home-visitor");
    hello(&mut v, "Visitor", "");
    match until(&mut v, |m| matches!(m, ServerMsg::Home(_))) {
        ServerMsg::Home(h) => {
            assert_eq!(h.title, "Welcome");
            assert_eq!(h.sections[0].cards.len(), 1);
            assert_eq!(h.sections[0].cards[0].size, CardSize::Big);
        }
        _ => unreachable!(),
    }
    match until(&mut v, |m| matches!(m, ServerMsg::Previews(_))) {
        ServerMsg::Previews(p) => assert!(p.iter().any(|p| p.channel == news)),
        _ => unreachable!(),
    }

    // only admins arrange it
    send(&mut v, &ClientMsg::SetHome(HomeLayout::default()));
    until(&mut v, |m| matches!(m, ServerMsg::Error { .. }));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Alerts reach everyone; a newcomer is sent to the welcome page.
#[test]
fn alerts_and_welcome_page() {
    let port = 19974;
    let dir = std::env::temp_dir().join(format!("s2m-alert-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _srv = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &dir)
        .env("S2M_ADMIN_PASSWORD", "boss")
        .env("S2M_BOT_PORT", "0")
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(500));
    let hello = |s: &mut Tcp, nick: &str, admin: &str| {
        send(
            s,
            &ClientMsg::Hello {
                version: PROTOCOL_VERSION,
                nickname: nick.into(),
                identity: String::new(),
                server_password: String::new(),
                admin_password: admin.into(),
            },
        );
    };
    let mut a = dial_as(port, "alert-admin");
    hello(&mut a, "Admin", "boss");
    until(&mut a, |m| matches!(m, ServerMsg::Previews(_)));
    send(&mut a, &room("welcome", RoomKind::Info, vec![]));
    let w = match until(
        &mut a,
        |m| matches!(m, ServerMsg::ChannelAdded(c) if c.name == "welcome"),
    ) {
        ServerMsg::ChannelAdded(c) => c.id,
        _ => unreachable!(),
    };
    send(
        &mut a,
        &ClientMsg::SetHome(HomeLayout {
            welcome_page: Some(w),
            start_page: Some(1), // a voice room: not allowed, dropped
            ..Default::default()
        }),
    );
    match until(&mut a, |m| matches!(m, ServerMsg::Home(_))) {
        ServerMsg::Home(h) => {
            assert_eq!(h.welcome_page, Some(w));
            assert_eq!(h.start_page, None);
        }
        _ => unreachable!(),
    }
    // someone new is sent to the welcome page
    let mut v = dial_as(port, "alert-visitor");
    hello(&mut v, "Visitor", "");
    match until(&mut v, |m| matches!(m, ServerMsg::OpenPage { .. })) {
        ServerMsg::OpenPage { channel } => assert_eq!(channel, w),
        _ => unreachable!(),
    }
    // an alert reaches everyone; people without the permission can't send one
    send(
        &mut a,
        &ClientMsg::Alert {
            text: "Restart in 5 minutes".into(),
        },
    );
    match until(&mut v, |m| matches!(m, ServerMsg::Alert { .. })) {
        ServerMsg::Alert {
            from_name, text, ..
        } => {
            assert_eq!(from_name, "Admin");
            assert_eq!(text, "Restart in 5 minutes");
        }
        _ => unreachable!(),
    }
    send(
        &mut v,
        &ClientMsg::Alert {
            text: "spam".into(),
        },
    );
    until(&mut v, |m| matches!(m, ServerMsg::Error { .. }));
    let _ = std::fs::remove_dir_all(&dir);
}

/// SUPERADMIN arranges the groups by dragging; the order sticks and new groups
/// slot in by level.
#[test]
fn groups_keep_the_order_people_choose() {
    let port = 19980;
    let dir = std::env::temp_dir().join(format!("s2m-gorder-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _srv = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &dir)
        .env("S2M_ADMIN_PASSWORD", "boss")
        .env("S2M_BOT_PORT", "0")
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(500));
    let mut a = dial_as(port, "admin-secret");
    send(
        &mut a,
        &ClientMsg::Hello {
            version: PROTOCOL_VERSION,
            nickname: "Admin".into(),
            identity: String::new(),
            server_password: String::new(),
            admin_password: "boss".into(),
        },
    );
    until(&mut a, |m| matches!(m, ServerMsg::Welcome { .. }));
    send(
        &mut a,
        &ClientMsg::SaveGroup(GroupInfo {
            id: 0,
            name: "Icons".into(),
            power: 1,
            ..Default::default()
        }),
    );
    let groups = match until(
        &mut a,
        |m| matches!(m, ServerMsg::Groups(g) if g.iter().any(|x| x.name == "Icons")),
    ) {
        ServerMsg::Groups(g) => g,
        _ => unreachable!(),
    };
    // a level-1 group lands at the bottom
    assert_eq!(groups.last().unwrap().name, "Icons");
    let icons = groups.last().unwrap().id;
    // move it to the top
    let mut ids: Vec<u32> = groups
        .iter()
        .map(|g| g.id)
        .filter(|g| *g != icons)
        .collect();
    ids.insert(0, icons);
    send(&mut a, &ClientMsg::OrderGroups { ids: ids.clone() });
    let got = match until(
        &mut a,
        |m| matches!(m, ServerMsg::Groups(g) if g.first().map(|x| x.id) == Some(icons)),
    ) {
        ServerMsg::Groups(g) => g,
        _ => unreachable!(),
    };
    assert_eq!(got.iter().map(|g| g.id).collect::<Vec<_>>(), ids);
}

/// A fresh privilege key from the console makes its user the owner: above every
/// SUPERADMIN, able to take SUPERADMIN back, and out of other SUPERADMINs' reach.
#[test]
fn privilege_key_makes_the_owner() {
    let port = 19982;
    let dir = std::env::temp_dir().join(format!("s2m-owner-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let bin = env!("CARGO_BIN_EXE_speak2much-server");
    let _srv = Srv(Command::new(bin)
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &dir)
        .env("S2M_BOT_PORT", "0")
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(500));
    // the console command, while the server runs
    let out = Command::new(bin)
        .arg("privilege-key")
        .env("S2M_DATA", &dir)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let key = text
        .lines()
        .find_map(|l| l.split("New privilege key:").nth(1))
        .unwrap()
        .trim()
        .to_string();
    let hello = |s: &mut Tcp, n: &str| {
        send(
            s,
            &ClientMsg::Hello {
                version: PROTOCOL_VERSION,
                nickname: n.into(),
                identity: String::new(),
                server_password: String::new(),
                admin_password: String::new(),
            },
        );
        until(s, |m| matches!(m, ServerMsg::Welcome { .. }));
    };
    let mut o = dial_as(port, "owner-secret");
    hello(&mut o, "Owner");
    send(&mut o, &ClientMsg::UsePrivilegeKey { key: key.clone() });
    until(
        &mut o,
        |m| matches!(m, ServerMsg::ClientUpdated(c) if c.owner),
    );
    let mut b = dial_as(port, "bob-secret");
    hello(&mut b, "Bob");
    // by mistake: Bob becomes SUPERADMIN
    send(
        &mut o,
        &ClientMsg::SetGroups {
            identity: id("bob-secret"),
            groups: vec![GROUP_SUPERADMIN],
        },
    );
    until(
        &mut b,
        |m| matches!(m, ServerMsg::ClientUpdated(c) if c.nickname == "Bob" && c.groups.contains(&GROUP_SUPERADMIN)),
    );
    // Bob can't touch the owner
    send(
        &mut b,
        &ClientMsg::SetGroups {
            identity: id("owner-secret"),
            groups: vec![],
        },
    );
    until(&mut b, |m| matches!(m, ServerMsg::Error { .. }));
    // the owner takes it back
    send(
        &mut o,
        &ClientMsg::SetGroups {
            identity: id("bob-secret"),
            groups: vec![],
        },
    );
    until(
        &mut b,
        |m| matches!(m, ServerMsg::ClientUpdated(c) if c.nickname == "Bob" && !c.groups.contains(&GROUP_SUPERADMIN)),
    );
    // the key worked once
    send(&mut b, &ClientMsg::UsePrivilegeKey { key });
    until(&mut b, |m| matches!(m, ServerMsg::Error { .. }));
}

/// Upload speed with the app's way of sending (run by hand:
/// cargo test -p speak2much-server --release --test community upload_speed -- --ignored --nocapture).
/// The app sends from its UI loop, so each round waits for a frame (~16 ms): the
/// amount kept in flight decides the speed.
#[test]
#[ignore]
fn upload_speed() {
    let port = 19957;
    let dir = std::env::temp_dir().join("s2m-upspeed");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _srv = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &dir)
        .env("S2M_MAX_FILE_MB", "4096")
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(400));
    let perms: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("perms.json")).unwrap()).unwrap();
    let key = perms["privilege_key"].as_str().unwrap().to_string();
    let mut owner = connect(port, "Owner").unwrap();
    send(&mut owner.s, &ClientMsg::UsePrivilegeKey { key });
    until(&mut owner.s, |m| matches!(m, ServerMsg::Notice { .. }));
    send(&mut owner.s, &room("up", RoomKind::Files, vec![]));
    let ServerMsg::ChannelAdded(files) =
        until(&mut owner.s, |m| matches!(m, ServerMsg::ChannelAdded(_)))
    else {
        unreachable!()
    };
    let total: u64 = 256 << 20;
    let piece = vec![7u8; FILE_CHUNK];
    for (upload, window_chunks) in [(1u32, 4u64), (2, 64)] {
        let window = window_chunks * FILE_CHUNK as u64;
        let t = std::time::Instant::now();
        let (mut sent, mut acked) = (0u64, 0u64);
        while acked < total {
            while sent < total && sent - acked < window {
                let n = (FILE_CHUNK as u64).min(total - sent) as usize;
                send(
                    &mut owner.s,
                    &ClientMsg::FileUpload {
                        channel: files.id,
                        upload,
                        name: format!("big{upload}.bin"),
                        total,
                        offset: sent,
                        data: piece[..n].to_vec(),
                    },
                );
                sent += n as u64;
            }
            // the app sees answers once per frame
            std::thread::sleep(Duration::from_millis(16));
            loop {
                match recv(&mut owner.s) {
                    ServerMsg::FileUploadAck {
                        upload: u,
                        received,
                        done,
                    } if u == upload => {
                        acked = if done { total } else { received };
                        if acked + FILE_CHUNK as u64 >= sent || done {
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
        let secs = t.elapsed().as_secs_f64();
        println!(
            "window {:>2} MB: {:.0} MB/s ({:.0} Mbit/s)",
            window >> 20,
            total as f64 / secs / 1e6,
            total as f64 * 8.0 / secs / 1e6
        );
    }
}

/// File downloads keep to S2M_FILES_DOWN_MBPS, a download can be stopped, an upload
/// can be thrown away, and traffic.json counts it all.
#[test]
fn files_limit_cancel_traffic() {
    let port = 19958;
    let dir = std::env::temp_dir().join("s2m-filelimit");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _srv = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &dir)
        .env("S2M_FILES_DOWN_MBPS", "40") // 5 MB/s
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(400));
    let perms: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("perms.json")).unwrap()).unwrap();
    let key = perms["privilege_key"].as_str().unwrap().to_string();
    let mut o = connect(port, "Owner").unwrap();
    send(&mut o.s, &ClientMsg::UsePrivilegeKey { key });
    until(&mut o.s, |m| matches!(m, ServerMsg::Notice { .. }));
    send(&mut o.s, &room("up", RoomKind::Files, vec![]));
    let ServerMsg::ChannelAdded(files) = until(&mut o.s, |m| matches!(m, ServerMsg::ChannelAdded(_)))
    else {
        unreachable!()
    };
    let ch = files.id;
    send(&mut o.s, &ClientMsg::FilesOpen { channel: ch });
    let up = |s: &mut Tcp, upload: u32, total: usize, pieces: usize| {
        for i in 0..pieces {
            let n = FILE_CHUNK.min(total - i * FILE_CHUNK);
            send(
                s,
                &ClientMsg::FileUpload {
                    channel: ch,
                    upload,
                    name: format!("f{upload}.bin"),
                    total: total as u64,
                    offset: (i * FILE_CHUNK) as u64,
                    data: vec![1u8; n],
                },
            );
        }
    };
    // an upload stopped halfway leaves nothing behind
    up(&mut o.s, 9, 4 * FILE_CHUNK, 2);
    send(&mut o.s, &ClientMsg::FileCancel { upload: 9 });
    std::thread::sleep(Duration::from_millis(300));
    let room_dir = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).find(|p| p.is_dir() && std::fs::read_dir(p).map(|mut r| r.any(|e| e.map(|e| e.file_name().to_string_lossy().starts_with(".up-")).unwrap_or(false))).unwrap_or(false));
    assert!(room_dir.is_none(), "the stopped upload's temp file is still there");

    // a 10 MB file (uploads are not limited here)
    let total = 20 * FILE_CHUNK;
    up(&mut o.s, 1, total, 20);
    until(&mut o.s, |m| matches!(m, ServerMsg::FileUploadAck { upload: 1, done: true, .. }));
    let ServerMsg::FileList { files: list, .. } =
        until(&mut o.s, |m| matches!(m, ServerMsg::FileList { files, .. } if !files.is_empty()))
    else {
        unreachable!()
    };
    let fid = list[0].id;

    // download: 10 MB at 5 MB/s takes about 2 s
    let t = std::time::Instant::now();
    send(&mut o.s, &ClientMsg::FileDownload { channel: ch, file: fid });
    let mut got = 0usize;
    while got < total {
        if let ServerMsg::FileData { data, .. } = recv(&mut o.s) {
            got += data.len();
        }
    }
    let secs = t.elapsed().as_secs_f64();
    assert!((1.5..3.5).contains(&secs), "10 MB at 5 MB/s took {secs:.2} s");

    // stop one: the pieces stop coming
    send(&mut o.s, &ClientMsg::FileDownload { channel: ch, file: fid });
    until(&mut o.s, |m| matches!(m, ServerMsg::FileData { .. }));
    send(&mut o.s, &ClientMsg::FileDownloadCancel { channel: ch, file: fid });
    std::thread::sleep(Duration::from_millis(700));
    // what was already on the way comes before the answer to this; after it, nothing
    let count_until_list = |s: &mut Tcp| {
        send(s, &ClientMsg::FilesOpen { channel: ch });
        let mut n = 0usize;
        loop {
            match recv(s) {
                ServerMsg::FileData { data, .. } => n += data.len(),
                ServerMsg::FileList { .. } => return n,
                _ => {}
            }
        }
    };
    let late = count_until_list(&mut o.s);
    assert!(late < total / 2, "{late} bytes after stopping");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(count_until_list(&mut o.s), 0, "still sending after stopping");

    // traffic.json: written every 5 s, with the files counted
    std::thread::sleep(Duration::from_secs(6));
    let r: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("traffic.json")).unwrap()).unwrap();
    let day = &r["days"][0];
    assert!(day["files_in"].as_u64().unwrap() >= total as u64);
    assert!(day["files_out"].as_u64().unwrap() >= total as u64);
    assert!(day["net_out"].as_u64().unwrap() >= total as u64);
    assert_eq!(r["down_limit_mbps"].as_f64().unwrap().round(), 40.0);
}
