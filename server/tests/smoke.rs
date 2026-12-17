//! End-to-end test: starts the server, connects two clients,
//! checks chat, UDP voice forwarding and P2P signalling.

use s2m_proto::*;
use std::net::{TcpStream, UdpSocket};

/// An encrypted test connection.
type Tcp = secure::SyncChannel<TcpStream>;

fn dial(port: u16) -> Tcp {
    let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    secure::SyncChannel::client(s).unwrap().0
}
use std::process::{Child, Command};
use std::time::Duration;

/// voice keys handed out by the server, by client id
static KEYS: std::sync::Mutex<std::collections::BTreeMap<u32, [u8; 32]>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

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
fn recv_until<F: Fn(&ServerMsg) -> bool>(s: &mut Tcp, f: F) -> ServerMsg {
    for _ in 0..50 {
        let m = recv(s);
        if f(&m) {
            return m;
        }
    }
    panic!("expected message never arrived");
}

fn connect(port: u16, nick: &str) -> (Tcp, u32, u64) {
    connect_as(port, nick, "")
}

fn connect_as(port: u16, nick: &str, admin: &str) -> (Tcp, u32, u64) {
    let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let k = secure::identity_key(&format!("id-{nick}"));
    let mut s = secure::SyncChannel::client_as(s, Some(&k)).unwrap().0;
    send(
        &mut s,
        &ClientMsg::Hello {
            version: PROTOCOL_VERSION,
            nickname: nick.into(),
            identity: format!("id-{nick}"),
            server_password: "pw".into(),
            admin_password: admin.into(),
        },
    );
    match recv(&mut s) {
        ServerMsg::Welcome {
            client_id,
            udp_token,
            ..
        } => {
            // the voice key comes right after
            let ServerMsg::VoiceKey { key } = recv(&mut s) else {
                panic!("expected VoiceKey")
            };
            KEYS.lock().unwrap().insert(client_id, key);
            (s, client_id, udp_token)
        }
        m => panic!("esperava Welcome, veio {m:?}"),
    }
}

#[test]
fn end_to_end() {
    let port = 19950;
    let dir = std::env::temp_dir().join("s2m-smoke");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("logo.png"), b"fake-png-bytes").unwrap();
    let _srv = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_PASSWORD", "pw")
        .env("S2M_ADMIN_PASSWORD", "boss")
        .env("S2M_DATA", &dir)
        .env("S2M_DESCRIPTION", "Test server")
        .env("S2M_TAGS", "PT, Gaming")
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(400));

    // wrong password is rejected
    {
        let mut s = dial(port);
        send(
            &mut s,
            &ClientMsg::Hello {
                version: PROTOCOL_VERSION,
                nickname: "x".into(),
                identity: "x".into(),
                server_password: "no".into(),
                admin_password: String::new(),
            },
        );
        assert!(matches!(recv(&mut s), ServerMsg::Disconnect { .. }));
    }

    let (mut a, a_id, a_tok) = connect(port, "Alice");
    let (mut b, b_id, b_tok) = connect(port, "Bob");
    recv_until(
        &mut a,
        |m| matches!(m, ServerMsg::ClientJoined(c) if c.id == b_id),
    );

    // player details: private data, admins only
    send(
        &mut b,
        &ClientMsg::Device(DeviceInfo {
            os: "Windows 11 Pro".into(),
            client: "SPEAK2MUCH test".into(),
            kind: "desktop".into(),
            arch: "x86_64".into(),
            mac: String::new(),
        }),
    );
    send(
        &mut b,
        &ClientMsg::NetStats {
            rtt_ms: 23,
            voice_loss_pct: 1.5,
        },
    );
    send(&mut a, &ClientMsg::Inspect { id: b_id });
    let m = recv_until(&mut a, |m| {
        matches!(m, ServerMsg::Error { .. } | ServerMsg::Details(_))
    });
    assert!(
        matches!(m, ServerMsg::Error { .. }),
        "a regular player must not see details: {m:?}"
    );
    let boss_id = {
        let (mut boss, boss_id, _) = connect_as(port, "Boss", "boss");
        // Bob's Device/NetStats travel on another connection: ask until they have arrived
        let mut d = ClientDetails::default();
        for _ in 0..20 {
            send(&mut boss, &ClientMsg::Inspect { id: b_id });
            let m = recv_until(&mut boss, |m| {
                matches!(m, ServerMsg::Details(_) | ServerMsg::Error { .. })
            });
            let ServerMsg::Details(x) = m else {
                panic!("admin should get details: {m:?}")
            };
            d = x;
            if d.rtt_ms.is_some() && d.device.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(d.nickname, "Bob");
        assert!(d.address.starts_with("127.0.0.1:"));
        assert_eq!(d.device.unwrap().os, "Windows 11 Pro");
        assert_eq!(d.rtt_ms, Some(23));
        boss_id
    };
    recv_until(
        &mut a,
        |m| matches!(m, ServerMsg::ClientLeft { id, .. } if *id == boss_id),
    );

    // public UDP query (no login)
    let q = UdpSocket::bind("127.0.0.1:0").unwrap();
    q.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    q.send_to(&[UDP_QUERY, 7, 0, 0, 0], ("127.0.0.1", port))
        .unwrap();
    let mut qb = [0u8; 2048];
    let (n, _) = q.recv_from(&mut qb).unwrap();
    assert_eq!(qb[0], UDP_QUERY);
    assert_eq!(get_u32(&qb, 1), Some(7));
    let info: ServerQuery = decode(&qb[5..n]).unwrap();
    assert_eq!(info.online, 2);
    assert_eq!(info.description, "Test server");
    assert_eq!(info.tags, vec!["PT".to_string(), "Gaming".to_string()]);
    let logo_hash = info.logo.clone().expect("logo hash");

    // asset download before login
    {
        let mut s = dial(port);
        send(
            &mut s,
            &ClientMsg::FetchAsset {
                hash: logo_hash.clone(),
            },
        );
        match recv(&mut s) {
            ServerMsg::Asset { hash, data, .. } => {
                assert_eq!(hash, logo_hash);
                assert_eq!(data, b"fake-png-bytes");
            }
            m => panic!("expected Asset, got {m:?}"),
        }
    }

    // channel chat
    send(
        &mut a,
        &ClientMsg::Chat {
            scope: ChatScope::Channel(1),
            text: "hello".into(),
            image: None,
        },
    );
    let m = recv_until(&mut b, |m| matches!(m, ServerMsg::Chat { .. }));
    assert!(matches!(m, ServerMsg::Chat { msg, .. } if msg.text == "hello" && msg.from == a_id));

    // UDP: register voice and check forwarding
    let ua = UdpSocket::bind("127.0.0.1:0").unwrap();
    let ub = UdpSocket::bind("127.0.0.1:0").unwrap();
    ub.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    ua.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let srv = format!("127.0.0.1:{port}");
    let mut buf = [0u8; 1500];
    for (u, t) in [(&ua, a_tok), (&ub, b_tok)] {
        let mut p = vec![UDP_VOICE_HELLO];
        put_u64(&mut p, t);
        u.send_to(&p, &srv).unwrap();
        let (n, _) = u.recv_from(&mut buf).unwrap();
        assert_eq!(&buf[..n], &[UDP_VOICE_HELLO]);
    }
    // voice is sealed with Alice's key going up and Bob's key coming down
    let (ka, kb) = {
        let k = KEYS.lock().unwrap();
        (k[&a_id], k[&b_id])
    };
    let mut plain = 7u16.to_le_bytes().to_vec();
    plain.push(0);
    plain.extend_from_slice(b"OPUSDATA");
    let mut v = vec![UDP_VOICE];
    put_u64(&mut v, a_tok);
    put_u64(&mut v, 1);
    let sealed = secure::seal(&ka, secure::DIR_UP, 1, &v, &plain);
    v.extend_from_slice(&sealed);
    ua.send_to(&v, &srv).unwrap();
    let (n, _) = ub.recv_from(&mut buf).unwrap();
    assert_eq!(buf[0], UDP_VOICE);
    assert_eq!(get_u32(&buf, 1), Some(a_id));
    let ctr = get_u64(&buf, 5).unwrap();
    let got =
        secure::open(&kb, secure::DIR_DOWN, ctr, &buf[..13], &buf[13..n]).expect("Bob opens it");
    assert_eq!(got, plain);
    // the same packet again (a replay) is dropped; a forged one too
    ua.send_to(&v, &srv).unwrap();
    let mut bad = v.clone();
    *bad.last_mut().unwrap() ^= 1;
    bad[9] = 2;
    ua.send_to(&bad, &srv).unwrap();
    ub.set_read_timeout(Some(Duration::from_millis(400)))
        .unwrap();
    assert!(
        ub.recv_from(&mut buf).is_err(),
        "replayed or forged voice must not get through"
    );
    ub.set_read_timeout(Some(Duration::from_secs(2))).unwrap();

    // a room to listen in: Alice (no group named) isn't heard any more
    {
        let (mut boss, _, _) = connect_as(port, "Boss", "boss");
        send(
            &mut boss,
            &ClientMsg::EditChannel {
                channel_id: 1,
                name: "Lobby".into(),
                topic: String::new(),
                password: None,
                max_clients: 0,
                kind: RoomKind::Voice,
                description: String::new(),
                icon: String::new(),
                banner: None,
                parent: None,
                order: None,
                visible_to: None,
                rotate_secs: 0,
                upload_to: None,
                opts: Some(RoomOptions {
                    no_talk: true,
                    ..Default::default()
                }),
            },
        );
        recv_until(
            &mut a,
            |m| matches!(m, ServerMsg::ChannelUpdated(c) if c.opts.no_talk),
        );
        let mut v = vec![UDP_VOICE];
        put_u64(&mut v, a_tok);
        put_u64(&mut v, 5);
        let sealed = secure::seal(&ka, secure::DIR_UP, 5, &v, &plain);
        v.extend_from_slice(&sealed);
        ua.send_to(&v, &srv).unwrap();
        ub.set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        assert!(
            ub.recv_from(&mut buf).is_err(),
            "someone who may not talk was heard"
        );
        // talking again once the room is open
        send(
            &mut boss,
            &ClientMsg::EditChannel {
                channel_id: 1,
                name: "Lobby".into(),
                topic: String::new(),
                password: None,
                max_clients: 0,
                kind: RoomKind::Voice,
                description: String::new(),
                icon: String::new(),
                banner: None,
                parent: None,
                order: None,
                visible_to: None,
                rotate_secs: 0,
                upload_to: None,
                opts: Some(RoomOptions::default()),
            },
        );
        recv_until(
            &mut a,
            |m| matches!(m, ServerMsg::ChannelUpdated(c) if !c.opts.no_talk),
        );
        let mut v = vec![UDP_VOICE];
        put_u64(&mut v, a_tok);
        put_u64(&mut v, 6);
        let sealed = secure::seal(&ka, secure::DIR_UP, 6, &v, &plain);
        v.extend_from_slice(&sealed);
        ua.send_to(&v, &srv).unwrap();
        ub.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        assert!(
            ub.recv_from(&mut buf).is_ok(),
            "an open room carries voice again"
        );
    }

    // P2P stream: Bob registers a P2P endpoint, Alice streams, Bob asks to watch
    let pb = UdpSocket::bind("127.0.0.1:0").unwrap();
    pb.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut p = vec![UDP_P2P_HELLO];
    put_u64(&mut p, b_tok);
    pb.send_to(&p, &srv).unwrap();
    pb.recv_from(&mut buf).unwrap();

    send(
        &mut a,
        &ClientMsg::StreamStart {
            info: StreamInfo {
                title: "Screen".into(),
                width: 1920,
                height: 1080,
                fps: 30,
                ..Default::default()
            },
        },
    );
    recv_until(
        &mut b,
        |m| matches!(m, ServerMsg::ClientUpdated(c) if c.id == a_id && c.stream.is_some()),
    );
    send(&mut b, &ClientMsg::StreamWatch { streamer: a_id });
    // lives are private by default: the streamer says yes
    let ServerMsg::StreamWatchRequest { viewer, .. } = recv_until(&mut a, |m| {
        matches!(m, ServerMsg::StreamWatchRequest { .. })
    }) else {
        unreachable!()
    };
    send(
        &mut a,
        &ClientMsg::StreamDecision {
            viewer,
            accept: true,
        },
    );
    let m = recv_until(&mut a, |m| matches!(m, ServerMsg::StreamPeer { .. }));
    let ServerMsg::StreamPeer {
        peer,
        role,
        public_addr,
        session,
        ..
    } = m
    else {
        unreachable!()
    };
    assert_eq!(peer, b_id);
    assert_eq!(role, PeerRole::Streamer);
    assert_eq!(public_addr, Some(pb.local_addr().unwrap()));
    let m = recv_until(&mut b, |m| matches!(m, ServerMsg::StreamPeer { .. }));
    assert!(
        matches!(m, ServerMsg::StreamPeer { session: s, role: PeerRole::Viewer, .. } if s == session)
    );

    // relay through the server: Alice wraps a P2P packet, Bob's P2P socket gets the inner packet
    let pa = UdpSocket::bind("127.0.0.1:0").unwrap();
    pa.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut h = vec![UDP_P2P_HELLO];
    put_u64(&mut h, a_tok);
    pa.send_to(&h, &srv).unwrap();
    pa.recv_from(&mut buf).unwrap();
    let mut inner = vec![P2P_PUNCH];
    put_u64(&mut inner, session);
    inner.extend_from_slice(&a_id.to_le_bytes());
    let mut wrapped = vec![UDP_RELAY];
    put_u64(&mut wrapped, a_tok);
    wrapped.extend_from_slice(&inner);
    pa.send_to(&wrapped, &srv).unwrap();
    let (n, from) = pb.recv_from(&mut buf).unwrap();
    assert_eq!(from, srv.parse::<std::net::SocketAddr>().unwrap());
    assert_eq!(&buf[..n], &inner[..]);

    // new live settings while it's on: Bob sees them, and is still a viewer (no StreamEnded)
    send(
        &mut a,
        &ClientMsg::StreamUpdate {
            info: StreamInfo {
                title: "Game".into(),
                width: 1280,
                height: 720,
                fps: 60,
                ..Default::default()
            },
        },
    );
    let m = recv_until(&mut b, |m| {
        matches!(m, ServerMsg::ClientUpdated(c) if c.id == a_id)
            || matches!(m, ServerMsg::StreamPeerClosed { .. })
    });
    let ServerMsg::ClientUpdated(c) = m else {
        panic!("the live must go on: {m:?}")
    };
    let st = c.stream.unwrap();
    assert_eq!((st.title.as_str(), st.width, st.fps), ("Game", 1280, 60));

    // a plain USER can't create rooms (SUPER-USER and above can)
    send(
        &mut b,
        &ClientMsg::CreateChannel {
            name: "Temp".into(),
            parent: None,
            topic: String::new(),
            password: String::new(),
            permanent: false,
            max_clients: 0,
            kind: RoomKind::Voice,
            description: String::new(),
            icon: String::new(),
            banner: None,
            visible_to: vec![],
            rotate_secs: 0,
            upload_to: vec![],
            opts: RoomOptions::default(),
        },
    );
    recv_until(&mut b, |m| matches!(m, ServerMsg::Error { .. }));

    // disconnecting Alice ends the stream for Bob
    drop(a);
    recv_until(&mut b, |m| matches!(m, ServerMsg::StreamPeerClosed { .. }));
    recv_until(
        &mut b,
        |m| matches!(m, ServerMsg::ClientLeft { id, .. } if *id == a_id),
    );
}

/// Apps of other versions: a newer one gets in, an old one (protocol 23, bincode)
/// is told to update in a message it can read, and the card query answers both.
#[test]
fn other_versions() {
    let dir = std::env::temp_dir().join(format!("s2m-versions-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let port = 19994u16;
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &dir)
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(600));
    let hello = |version: u32| ClientMsg::Hello {
        version,
        nickname: format!("v{version}"),
        identity: format!("id-v{version}"),
        server_password: String::new(),
        admin_password: String::new(),
    };
    let open = |id: &str| {
        let s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let k = secure::identity_key(id);
        secure::SyncChannel::client_as(s, Some(&k)).unwrap().0
    };
    // a newer app (protocol + 5) is welcome
    let mut c = open("id-new");
    c.write_frame(&encode(&hello(PROTOCOL_VERSION + 5)))
        .unwrap();
    let mut welcomed = false;
    for _ in 0..10 {
        let Ok(f) = c.read_frame() else { break };
        if let Some(ServerMsg::Welcome { .. }) = decode::<ServerMsg>(&f) {
            welcomed = true;
            break;
        }
    }
    assert!(welcomed, "a newer app was refused");
    // an old app (protocol 23, bincode) reads "please update" in its own format
    let mut o = open("id-old");
    o.write_frame(&encode_legacy(&hello(23))).unwrap();
    let f = o.read_frame().unwrap();
    assert!(
        !is_wire(&f),
        "the old app was answered in a format it can't read"
    );
    match decode::<ServerMsg>(&f) {
        Some(ServerMsg::Disconnect { reason }) => assert!(reason.contains("too old"), "{reason}"),
        other => panic!("old app got {other:?}"),
    }
    // the card query: old apps get bincode, new ones the current format
    let u = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    u.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut buf = [0u8; 4096];
    for (flag, wire) in [(None, false), (Some(WIRE), true)] {
        let mut req = vec![UDP_QUERY, 1, 2, 3, 4];
        req.extend(flag);
        u.send_to(&req, ("127.0.0.1", port)).unwrap();
        let (n, _) = u.recv_from(&mut buf).unwrap();
        assert_eq!(is_wire(&buf[5..n]), wire);
        let q = ServerQuery::decode_any(&buf[5..n]).unwrap();
        assert_eq!(q.protocol, PROTOCOL_VERSION);
    }
    let _ = child.kill();
    let _ = std::fs::remove_dir_all(&dir);
}
