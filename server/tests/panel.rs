//! The web panel: password, a new server that starts, its log, a clean stop.

use std::process::{Child, Command};
use std::time::Duration;

struct Srv(Child);
impl Drop for Srv {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}

fn post(
    url: &str,
    cookie: &str,
    body: serde_json::Value,
) -> Result<ureq::Response, Box<ureq::Error>> {
    ureq::post(url)
        .set("x-s2m", "1")
        .set("cookie", cookie)
        .set("content-type", "application/json")
        .send_string(&body.to_string())
        .map_err(Box::new)
}

#[test]
fn panel_runs_servers() {
    let dir = std::env::temp_dir().join(format!("s2m-panel-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _p = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .arg("panel")
        .env("S2M_DATA", &dir)
        .env("S2M_PANEL_PORT", "18391")
        .env("S2M_PANEL_PORTS", "19940-19949")
        .env("S2M_PANEL_PASSWORD", "a-long-password")
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(800));
    let base = "http://127.0.0.1:18391";
    // no cookie: no servers
    assert!(ureq::get(&format!("{base}/api/servers"))
        .set("x-s2m", "1")
        .call()
        .is_err());
    // wrong password, then the right one
    assert!(post(
        &format!("{base}/api/login"),
        "",
        serde_json::json!({"password": "nope"})
    )
    .is_err());
    let r = post(
        &format!("{base}/api/login"),
        "",
        serde_json::json!({"password": "a-long-password"}),
    )
    .unwrap();
    let cookie = r
        .header("set-cookie")
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    // a new server starts by itself
    let r: serde_json::Value = post(
        &format!("{base}/api/servers"),
        &cookie,
        serde_json::json!({"name": "Test", "port": 19940, "bot_port": 0, "admin_password": "x",
            "server_password": "", "max_clients": 8, "auto_start": true, "settings": {"S2M_WELCOME": "hi"}}),
    )
    .unwrap()
    .into_string()
    .map(|t| serde_json::from_str(&t).unwrap())
    .unwrap();
    let id = r["id"].as_u64().unwrap();
    // the same port twice is refused
    assert!(post(
        &format!("{base}/api/servers"),
        &cookie,
        serde_json::json!({"name": "Two", "port": 19940, "bot_port": 0, "admin_password": "",
            "server_password": "", "max_clients": 8, "auto_start": false}),
    )
    .is_err());
    let mut seen = false;
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(150));
        let log: serde_json::Value = ureq::get(&format!("{base}/api/servers/{id}/log"))
            .set("x-s2m", "1")
            .set("cookie", &cookie)
            .call()
            .unwrap()
            .into_string()
            .map(|t| serde_json::from_str(&t).unwrap())
            .unwrap();
        if log["lines"].to_string().contains("on port 19940") {
            seen = true;
            break;
        }
    }
    assert!(seen, "the server's log shows it running");
    assert!(std::net::TcpStream::connect("127.0.0.1:19940").is_ok());
    // a privilege key for it, then a clean stop
    let k: serde_json::Value = post(
        &format!("{base}/api/servers/{id}/privilege-key"),
        &cookie,
        serde_json::json!({}),
    )
    .unwrap()
    .into_string()
    .map(|t| serde_json::from_str(&t).unwrap())
    .unwrap();
    assert!(k["key"].as_str().unwrap().len() > 10);
    post(
        &format!("{base}/api/servers/{id}/stop"),
        &cookie,
        serde_json::json!({}),
    )
    .unwrap();
    let mut stopped = false;
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(200));
        let s: serde_json::Value = ureq::get(&format!("{base}/api/servers"))
            .set("x-s2m", "1")
            .set("cookie", &cookie)
            .call()
            .unwrap()
            .into_string()
            .map(|t| serde_json::from_str(&t).unwrap())
            .unwrap();
        if s["servers"][0]["running"] == false {
            stopped = true;
            break;
        }
    }
    assert!(stopped);
    assert!(dir.join("servers/test/server_key").exists() || dir.join("servers/test").exists());
}
