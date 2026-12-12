//! Main and backup, end to end: the backup links (even from an address other than
//! S2M_MIRROR_BACKUP, as behind a VPN or NAT), copies everything, shows the main's
//! key, takes over when the main dies and steps back when it returns.

use s2m_proto::*;
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

struct Srv(Child);
impl Drop for Srv {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn server_key(port: u16) -> Option<Vec<u8>> {
    let s = TcpStream::connect(("127.0.0.1", port)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    secure::SyncChannel::client(s).ok().map(|(_, k)| k)
}

/// What a person gets from the server: its name if it lets them in, None on standby.
fn greeting(port: u16) -> Option<Option<String>> {
    let s = TcpStream::connect(("127.0.0.1", port)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    let k = secure::identity_key("id-mirror-person");
    let mut s = secure::SyncChannel::client_as(s, Some(&k)).ok()?.0;
    s.write_frame(&encode(&ClientMsg::Hello {
        version: PROTOCOL_VERSION,
        nickname: "Ana".into(),
        identity: "id-mirror-person".into(),
        server_password: "pw".into(),
        admin_password: String::new(),
    }))
    .ok()?;
    for _ in 0..20 {
        let f = s.read_frame().ok()?;
        match decode::<ServerMsg>(&f) {
            Some(ServerMsg::Welcome { server_name, .. }) => return Some(Some(server_name)),
            Some(ServerMsg::Standby) => return Some(None),
            Some(ServerMsg::Disconnect { .. }) => return Some(None),
            _ => {}
        }
    }
    None
}

fn status(dir: &Path) -> serde_json::Value {
    std::fs::read_to_string(dir.join("mirror-status.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn wait_for(what: &str, secs: u64, mut ok: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ok() {
        assert!(start.elapsed() < Duration::from_secs(secs), "{what}");
        std::thread::sleep(Duration::from_millis(300));
    }
}

fn main_server(dir: &Path, port: u16) -> Srv {
    Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", dir)
        .env("S2M_NAME", "Umad")
        .env("S2M_PASSWORD", "pw")
        .env("S2M_MIRROR_KEY", "test-mirror-key")
        // where apps reach the backup — not where it links from (VPN / NAT)
        .env("S2M_MIRROR_BACKUP", "203.0.113.9:1")
        .spawn()
        .unwrap())
}

#[test]
fn backup_follows_takes_over_and_hands_back() {
    let base = std::env::temp_dir().join(format!("s2m-mirror-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (main_dir, backup_dir) = (base.join("main"), base.join("backup"));
    std::fs::create_dir_all(&main_dir).unwrap();
    std::fs::create_dir_all(&backup_dir).unwrap();
    let (main_port, backup_port) = (19984u16, 19986u16);
    let mut main = Some(main_server(&main_dir, main_port));
    std::thread::sleep(Duration::from_millis(500));
    let _backup = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", backup_port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &backup_dir)
        .env("S2M_NAME", "Backup")
        .env("S2M_MIRROR_KEY", "test-mirror-key")
        .env("S2M_MIRROR_OF", format!("127.0.0.1:{main_port}"))
        .spawn()
        .unwrap());

    // linked and copying, with the main's key
    let main_key = server_key(main_port).expect("main answers");
    wait_for("the backup never linked", 15, || status(&main_dir)["backup_linked"] == true);
    wait_for("the backup copied nothing", 15, || status(&backup_dir)["copied_at"].is_u64());
    wait_for("the backup still shows its own key", 15, || {
        server_key(backup_port).as_deref() == Some(main_key.as_slice())
    });
    assert_eq!(status(&backup_dir)["role"], "standby");
    assert_eq!(greeting(backup_port), Some(None), "a backup on standby lets nobody in");
    // each machine keeps its own local-tools password
    let tok = |d: &Path| std::fs::read_to_string(d.join("local-admin-token")).unwrap_or_default();
    assert_ne!(tok(&main_dir), tok(&backup_dir));

    // the main goes down: the backup takes over, as the main (name, password, key)
    main = None;
    wait_for("the backup didn't take over", 20, || status(&backup_dir)["role"] == "serving");
    assert_eq!(greeting(backup_port), Some(Some("Umad".into())));
    assert_eq!(server_key(backup_port).as_deref(), Some(main_key.as_slice()));

    // the main comes back: the backup hands back and steps aside
    main = Some(main_server(&main_dir, main_port));
    wait_for("the backup never handed back", 30, || status(&backup_dir)["role"] == "standby");
    assert_eq!(greeting(main_port), Some(Some("Umad".into())));
    assert_eq!(greeting(backup_port), Some(None));
    assert_eq!(server_key(main_port).as_deref(), Some(main_key.as_slice()));
    drop(main);
    let _ = std::fs::remove_dir_all(&base);
}

/// A backup that served people with data of its own (never a copy of this main) must
/// not overwrite the main server when it returns.
#[test]
fn a_backup_with_its_own_data_never_overwrites_the_main() {
    let base = std::env::temp_dir().join(format!("s2m-mirror2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (main_dir, backup_dir) = (base.join("main"), base.join("backup"));
    std::fs::create_dir_all(&main_dir).unwrap();
    std::fs::create_dir_all(&backup_dir).unwrap();
    let (main_port, backup_port) = (19990u16, 19992u16);
    // the main runs once (its data and key), then stops
    {
        let _m = main_server(&main_dir, main_port);
        wait_for("main never started", 10, || greeting(main_port).is_some());
    }
    // a backup that believes it has a copy (as older versions did) takes over alone
    std::fs::write(backup_dir.join("mirror-status.json"), r#"{"copied_at":1}"#).unwrap();
    let _backup = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .env("S2M_PORT", backup_port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &backup_dir)
        .env("S2M_NAME", "Backup")
        .env("S2M_MIRROR_KEY", "test-mirror-key")
        .env("S2M_MIRROR_OF", format!("127.0.0.1:{main_port}"))
        .spawn()
        .unwrap());
    wait_for("the backup didn't take over", 20, || status(&backup_dir)["role"] == "serving");
    // the main returns: it keeps its own data, the backup steps back
    let _main = main_server(&main_dir, main_port);
    wait_for("the backup never stepped back", 30, || status(&backup_dir)["role"] == "standby");
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(greeting(main_port), Some(Some("Umad".into())), "the main lost its data");
    let _ = std::fs::remove_dir_all(&base);
}
