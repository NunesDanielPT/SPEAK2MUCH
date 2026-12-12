//! The local tools (web panel, Windows manager) connect with the local-admin-token:
//! nobody sees them join, leave or in the list.

use s2m_proto::*;
use std::net::TcpStream;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

type Tcp = secure::SyncChannel<TcpStream>;

struct Srv(Child);
impl Drop for Srv {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}

fn join(port: u16, nick: &str, admin: &str) -> (Tcp, Vec<ClientInfo>) {
    let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
    let k = secure::identity_key(&format!("id-{nick}"));
    let mut s = secure::SyncChannel::client_as(s, Some(&k)).unwrap().0;
    s.write_frame(&encode(&ClientMsg::Hello {
        version: PROTOCOL_VERSION,
        nickname: nick.into(),
        identity: format!("id-{nick}"),
        server_password: String::new(),
        admin_password: admin.into(),
    }))
    .unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        if let Ok(f) = s.read_frame() {
            if let Some(ServerMsg::Welcome { clients, .. }) = decode::<ServerMsg>(&f) {
                return (s, clients);
            }
        }
    }
    panic!("no welcome for {nick}");
}

/// Everything `s` receives for a while.
fn drain(s: &mut Tcp, ms: u64) -> Vec<ServerMsg> {
    let mut v = vec![];
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        if let Ok(f) = s.read_frame() {
            if let Some(m) = decode::<ServerMsg>(&f) {
                v.push(m);
            }
        }
    }
    v
}

#[test]
fn local_tools_are_invisible() {
    let dir = std::env::temp_dir().join(format!("s2m-service-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let port = 19988;
    let _s = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &dir)
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(600));
    let token = std::fs::read_to_string(dir.join("local-admin-token")).unwrap();

    let (mut ana, _) = join(port, "Ana", "");
    drain(&mut ana, 300);
    // the panel comes and goes
    let (panel, list) = join(port, "SPEAK2MUCH Panel", token.trim());
    assert!(list.iter().any(|c| c.nickname == "Ana"), "the panel still sees people");
    let seen = drain(&mut ana, 600);
    assert!(
        !seen.iter().any(|m| matches!(m, ServerMsg::ClientJoined(c) if c.nickname.contains("Panel"))
            || matches!(m, ServerMsg::ClientUpdated(c) if c.nickname.contains("Panel"))),
        "Ana saw the panel arrive"
    );
    // someone joining meanwhile doesn't see it in the list
    let (_rui, list) = join(port, "Rui", "");
    assert!(!list.iter().any(|c| c.nickname.contains("Panel")), "the panel is in the list");
    drop(panel);
    let seen = drain(&mut ana, 800);
    assert!(
        !seen.iter().any(|m| matches!(m, ServerMsg::ClientLeft { .. })),
        "Ana saw the panel leave"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
