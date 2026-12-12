//! A backup on standby answers with the main server's key, so apps that try it
//! never see "this server's identity changed".

use s2m_proto::*;
use std::net::TcpStream;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

struct Srv(Child);
impl Drop for Srv {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}

fn server_key(port: u16) -> Option<Vec<u8>> {
    let s = TcpStream::connect(("127.0.0.1", port)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    secure::SyncChannel::client(s).ok().map(|(_, k)| k)
}

#[test]
fn backup_on_standby_shows_the_main_servers_key() {
    let base = std::env::temp_dir().join(format!("s2m-mirror-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (main_dir, backup_dir) = (base.join("main"), base.join("backup"));
    std::fs::create_dir_all(&main_dir).unwrap();
    std::fs::create_dir_all(&backup_dir).unwrap();
    let (main_port, backup_port) = (19984u16, 19986u16);
    let bin = env!("CARGO_BIN_EXE_speak2much-server");
    let _main = Srv(Command::new(bin)
        .env("S2M_PORT", main_port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &main_dir)
        .env("S2M_MIRROR_KEY", "test-mirror-key")
        .env("S2M_MIRROR_BACKUP", format!("127.0.0.1:{backup_port}"))
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(500));
    let _backup = Srv(Command::new(bin)
        .env("S2M_PORT", backup_port.to_string())
        .env("S2M_BIND", "127.0.0.1")
        .env("S2M_DATA", &backup_dir)
        .env("S2M_MIRROR_KEY", "test-mirror-key")
        .env("S2M_MIRROR_OF", format!("127.0.0.1:{main_port}"))
        .spawn()
        .unwrap());

    let main_key = server_key(main_port).expect("main answers");
    // the backup starts with its own key and switches once it has copied the main's
    let start = Instant::now();
    loop {
        if let Some(k) = server_key(backup_port) {
            if k == main_key {
                break;
            }
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "the backup still shows its own key"
        );
        std::thread::sleep(Duration::from_millis(300));
    }
    // each machine keeps its own local-tools password (the web panel's way in):
    // copying it would lock the panel out of the other server
    std::thread::sleep(Duration::from_secs(3));
    let tok = |d: &std::path::Path| std::fs::read_to_string(d.join("local-admin-token")).unwrap_or_default();
    assert!(!tok(&main_dir).is_empty() && !tok(&backup_dir).is_empty());
    assert_ne!(tok(&main_dir), tok(&backup_dir), "the backup copied the main's local-admin-token");
    let _ = std::fs::remove_dir_all(&base);
}
