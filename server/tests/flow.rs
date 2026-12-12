//! Panel bots, end to end: a flow with Switch, For each, Calculate, If, List,
//! "Not used recently?" and who may use a command, talked to by a real client.

use s2m_proto::*;
use serde_json::json;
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

fn post(base: &str, path: &str, cookie: &str, body: serde_json::Value) -> serde_json::Value {
    let r = ureq::post(&format!("{base}{path}"))
        .set("x-s2m", "1")
        .set("cookie", cookie)
        .set("content-type", "application/json")
        .send_string(&body.to_string())
        .unwrap_or_else(|e| panic!("{path}: {e}"));
    serde_json::from_str(&r.into_string().unwrap()).unwrap()
}

fn get(base: &str, path: &str, cookie: &str) -> serde_json::Value {
    let r = ureq::get(&format!("{base}{path}"))
        .set("x-s2m", "1")
        .set("cookie", cookie)
        .call()
        .unwrap();
    serde_json::from_str(&r.into_string().unwrap()).unwrap()
}

fn node(id: &str, kind: &str, props: serde_json::Value) -> serde_json::Value {
    json!({"id": id, "kind": kind, "x": 0, "y": 0, "props": props})
}
fn edge(from: &str, port: &str, to: &str) -> serde_json::Value {
    json!({"from": from, "port": port, "to": to})
}
fn say(id: &str, text: &str) -> serde_json::Value {
    node(id, "act.send", json!({"to": "same", "text": text}))
}
fn cmd(id: &str, c: &str) -> serde_json::Value {
    node(id, "trigger.command", json!({"command": c}))
}

/// Sends a private message to the bot and waits for its private answer.
fn ask(s: &mut Tcp, bot: u32, text: &str) -> String {
    s.write_frame(&encode(&ClientMsg::Chat {
        scope: ChatScope::Private(bot),
        text: text.into(),
        image: None,
    }))
    .unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        let Ok(f) = s.read_frame() else { continue };
        if let Some(ServerMsg::Chat { msg, .. }) = decode::<ServerMsg>(&f) {
            if msg.from == bot {
                return msg.text;
            }
        }
    }
    panic!("no answer to {text}");
}

#[test]
fn flow_logic_end_to_end() {
    let dir = std::env::temp_dir().join(format!("s2m-flow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _p = Srv(Command::new(env!("CARGO_BIN_EXE_speak2much-server"))
        .arg("panel")
        .env("S2M_DATA", &dir)
        .env("S2M_PANEL_PORT", "18392")
        .env("S2M_PANEL_PORTS", "19930-19939")
        .env("S2M_PANEL_PASSWORD", "a-long-password")
        .spawn()
        .unwrap());
    std::thread::sleep(Duration::from_millis(800));
    let base = "http://127.0.0.1:18392";
    let r = ureq::post(&format!("{base}/api/login"))
        .set("x-s2m", "1")
        .set("content-type", "application/json")
        .send_string(&json!({"user": "admin", "password": "a-long-password"}).to_string())
        .unwrap();
    let cookie = r.header("set-cookie").unwrap().split(';').next().unwrap().to_string();
    let c = cookie.as_str();
    let sid = post(base, "/api/servers", c, json!({"name": "Flow", "port": 19930, "bot_port": 19931,
        "admin_password": "boss", "server_password": "", "max_clients": 8, "auto_start": true}))["id"]
        .as_u64()
        .unwrap();
    std::thread::sleep(Duration::from_secs(2));
    let bid = post(base, "/api/bots", c, json!({"name": "Logic", "server": sid, "template": ""}))["id"]
        .as_u64()
        .unwrap();

    let flow = json!({
        "nodes": [
            // Switch on the first word
            cmd("t1", "!rps"),
            node("sw", "logic.switch", json!({"value": "{args[0]}", "cases": "rock, pedra\npaper\nsci*"})),
            say("r", "R"), say("p", "P"), say("s", "S"), say("d", "?{args[0]}"),
            // For each + Calculate: a running total
            cmd("t2", "!sum"),
            node("z", "act.set", json!({"name": "total", "value": "0"})),
            node("fe", "logic.foreach", json!({"list": "{args}", "name": "n"})),
            node("ad", "act.calc", json!({"name": "total", "expr": "{total} + {n}"})),
            say("sd", "sum={total} of {count}"),
            // If with and, quotes and a list index
            cmd("t3", "!if"),
            node("if", "cond.if", json!({"expr": "{args.count} >= 2 and {args[0]} = \"go\""})),
            say("iy", "yes {args[1]}"), say("in", "no"),
            // List
            cmd("t4", "!add"),
            node("li", "act.list", json!({"name": "q", "op": "add", "value": "{args}"})),
            say("ls", "{q.count}:{q[-1]}"),
            // Not used recently?
            cmd("t5", "!c"),
            node("cd", "cond.cooldown", json!({"seconds": 30, "per": "person"})),
            say("ok", "go"), say("wt", "wait {wait}"),
            // only SUPERADMIN
            node("t6", "trigger.command", json!({"command": "!secret", "who": "groups", "groups": "SUPERADMIN"})),
            say("se", "secret"),
            // Text tools + Repeat
            cmd("t7", "!shout"),
            node("tx", "act.textop", json!({"name": "loud", "op": "upper", "text": "{args}"})),
            node("rp", "logic.repeat", json!({"times": "3"})),
            node("ac", "act.calc", json!({"name": "acc", "expr": "\"{acc}\" + \"{loud}\""})),
            say("sh", "{acc}"),
        ],
        "edges": [
            edge("t1", "out", "sw"), edge("sw", "c0", "r"), edge("sw", "c1", "p"), edge("sw", "c2", "s"), edge("sw", "default", "d"),
            edge("t2", "out", "z"), edge("z", "out", "fe"), edge("fe", "each", "ad"), edge("fe", "done", "sd"),
            edge("t3", "out", "if"), edge("if", "yes", "iy"), edge("if", "no", "in"),
            edge("t4", "out", "li"), edge("li", "out", "ls"),
            edge("t5", "out", "cd"), edge("cd", "yes", "ok"), edge("cd", "no", "wt"),
            edge("t6", "out", "se"),
            edge("t7", "out", "tx"), edge("tx", "out", "rp"), edge("rp", "each", "ac"), edge("rp", "done", "sh"),
        ]
    });
    post(base, &format!("/api/bots/{bid}"), c, json!({"flow": flow, "deny_text": "nope"}));
    // saving restarts the bot: let it come back first
    std::thread::sleep(Duration::from_secs(2));

    // a person
    let s = TcpStream::connect(("127.0.0.1", 19930)).unwrap();
    s.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
    let k = secure::identity_key("id-flow-user");
    let mut s = secure::SyncChannel::client_as(s, Some(&k)).unwrap().0;
    s.write_frame(&encode(&ClientMsg::Hello {
        version: PROTOCOL_VERSION,
        nickname: "Rita".into(),
        identity: "id-flow-user".into(),
        server_password: String::new(),
        admin_password: String::new(),
    }))
    .unwrap();
    // find the bot (it may connect a moment later)
    let mut bot = 0u32;
    let end = Instant::now() + Duration::from_secs(10);
    while bot == 0 && Instant::now() < end {
        let Ok(f) = s.read_frame() else { continue };
        match decode::<ServerMsg>(&f) {
            Some(ServerMsg::Welcome { clients, .. }) => {
                if let Some(b) = clients.iter().find(|c| c.bot && c.nickname == "Logic") {
                    bot = b.id;
                }
            }
            Some(ServerMsg::ClientJoined(c)) | Some(ServerMsg::ClientUpdated(c)) if c.bot && c.nickname == "Logic" => bot = c.id,
            _ => {}
        }
    }
    assert!(bot != 0, "the bot never showed up");
    std::thread::sleep(Duration::from_millis(500));

    let first = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ask(&mut s, bot, "!rps pedra")));
    if first.is_err() {
        panic!("bot log: {}", get(base, &format!("/api/bots/{bid}/log"), c));
    }
    assert_eq!(first.unwrap(), "R");
    assert_eq!(ask(&mut s, bot, "!rps PAPER"), "P");
    assert_eq!(ask(&mut s, bot, "!rps scissors"), "S");
    assert_eq!(ask(&mut s, bot, "!rps lizard"), "?lizard");
    assert_eq!(ask(&mut s, bot, "!sum 1 2 3.5 4"), "sum=10.5 of 4");
    assert_eq!(ask(&mut s, bot, "!if go Ana"), "yes Ana");
    assert_eq!(ask(&mut s, bot, "!if stop Ana"), "no");
    assert_eq!(ask(&mut s, bot, "!if go"), "no");
    assert_eq!(ask(&mut s, bot, "!add first song"), "1:first song");
    assert_eq!(ask(&mut s, bot, "!add second"), "2:second");
    assert_eq!(ask(&mut s, bot, "!c"), "go");
    assert!(ask(&mut s, bot, "!c").starts_with("wait "));
    assert_eq!(ask(&mut s, bot, "!secret"), "nope");
    assert_eq!(ask(&mut s, bot, "!shout hey"), "HEYHEYHEY");

    // the bot's settings: nobody may use it now
    post(base, &format!("/api/bots/{bid}"), c, json!({"access": "none"}));
    std::thread::sleep(Duration::from_secs(2));
    let mut s2 = {
        let t = TcpStream::connect(("127.0.0.1", 19930)).unwrap();
        t.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        let k = secure::identity_key("id-flow-user2");
        let mut t = secure::SyncChannel::client_as(t, Some(&k)).unwrap().0;
        t.write_frame(&encode(&ClientMsg::Hello {
            version: PROTOCOL_VERSION,
            nickname: "Rui".into(),
            identity: "id-flow-user2".into(),
            server_password: String::new(),
            admin_password: String::new(),
        }))
        .unwrap();
        t
    };
    // the bot came back with a new id after the restart
    let bots = get(base, "/api/bots", c);
    assert_eq!(bots["bots"][0]["access"], "none");
    let mut bot2 = 0u32;
    let end = Instant::now() + Duration::from_secs(10);
    while bot2 == 0 && Instant::now() < end {
        let Ok(f) = s2.read_frame() else { continue };
        if let Some(ServerMsg::Welcome { clients, .. }) = decode::<ServerMsg>(&f) {
            bot2 = clients.iter().find(|c| c.bot).map(|c| c.id).unwrap_or(0);
        }
    }
    assert!(bot2 != 0);
    assert_eq!(ask(&mut s2, bot2, "!rps rock"), "nope");
    let _ = std::fs::remove_dir_all(&dir);
}
