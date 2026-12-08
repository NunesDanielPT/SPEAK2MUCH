//! Teste ponta-a-ponta: arranca o servidor, liga dois clientes,
//! testa chat, reencaminhamento de voz UDP e sinalização P2P.

use s2m_proto::*;
use std::io::{Read, Write};
use std::net::{TcpStream, UdpSocket};
use std::process::{Child, Command};
use std::time::Duration;

struct Srv(Child);
impl Drop for Srv {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}

fn send(s: &mut TcpStream, m: &ClientMsg) {
    s.write_all(&encode(m)).unwrap();
}
fn recv(s: &mut TcpStream) -> ServerMsg {
    let mut l = [0u8; 4];
    s.read_exact(&mut l).unwrap();
    let mut b = vec![0u8; u32::from_le_bytes(l) as usize];
    s.read_exact(&mut b).unwrap();
    decode(&b).unwrap()
}
fn recv_until<F: Fn(&ServerMsg) -> bool>(s: &mut TcpStream, f: F) -> ServerMsg {
    for _ in 0..50 {
        let m = recv(s);
        if f(&m) {
            return m;
        }
    }
    panic!("mensagem esperada não chegou");
}

fn connect(port: u16, nick: &str) -> (TcpStream, u32, u64) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    send(
        &mut s,
        &ClientMsg::Hello {
            version: PROTOCOL_VERSION,
            nickname: nick.into(),
            identity: format!("id-{nick}"),
            server_password: "pw".into(),
            admin_password: String::new(),
        },
    );
    match recv(&mut s) {
        ServerMsg::Welcome {
            client_id,
            udp_token,
            ..
        } => (s, client_id, udp_token),
        m => panic!("esperava Welcome, veio {m:?}"),
    }
}

#[test]
fn end_to_end() {
    let port = 19987;
    let dir = std::env::temp_dir().join("s2m-smoke");
    let _ = std::fs::remove_dir_all(&dir);
    let _srv = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_PASSWORD", "pw")
        .env("S2M_DATA", &dir)
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(400));

    // password errada é recusada
    {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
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

    // chat de canal
    send(
        &mut a,
        &ClientMsg::Chat {
            scope: ChatScope::Channel(0),
            text: "olá".into(),
        },
    );
    let m = recv_until(&mut b, |m| matches!(m, ServerMsg::Chat { .. }));
    assert!(matches!(m, ServerMsg::Chat { text, from, .. } if text == "olá" && from == a_id));

    // UDP: registar voz e verificar reencaminhamento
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
    let mut v = vec![UDP_VOICE];
    put_u64(&mut v, a_tok);
    v.extend_from_slice(&7u16.to_le_bytes());
    v.push(0);
    v.extend_from_slice(b"OPUSDATA");
    ua.send_to(&v, &srv).unwrap();
    let (n, _) = ub.recv_from(&mut buf).unwrap();
    assert_eq!(buf[0], UDP_VOICE);
    assert_eq!(get_u32(&buf, 1), Some(a_id));
    assert_eq!(get_u16(&buf, 5), Some(7));
    assert_eq!(&buf[8..n], b"OPUSDATA");

    // stream P2P: Bob regista endpoint P2P, Alice transmite, Bob pede para ver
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
                title: "Ecrã".into(),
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

    // canal temporário criado e apagado quando fica vazio
    send(
        &mut b,
        &ClientMsg::CreateChannel {
            name: "Temp".into(),
            parent: None,
            topic: String::new(),
            password: String::new(),
            permanent: false,
            max_clients: 0,
        },
    );
    let m = recv_until(&mut a, |m| matches!(m, ServerMsg::ChannelAdded(_)));
    let ServerMsg::ChannelAdded(ch) = m else {
        unreachable!()
    };
    send(
        &mut b,
        &ClientMsg::JoinChannel {
            channel_id: 1,
            password: String::new(),
        },
    );
    recv_until(
        &mut a,
        |m| matches!(m, ServerMsg::ChannelRemoved { id } if *id == ch.id),
    );

    // desligar Alice termina a stream para Bob
    drop(a);
    recv_until(&mut b, |m| matches!(m, ServerMsg::StreamPeerClosed { .. }));
    recv_until(
        &mut b,
        |m| matches!(m, ServerMsg::ClientLeft { id, .. } if *id == a_id),
    );
}
