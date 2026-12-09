//! `speak2much://` invite links opened from Windows (browser, Discord, a shortcut).
//! Windows starts a new copy of the app with the link; if one is already running,
//! the new copy hands the link over on a local port and quits.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::Mutex;
use std::time::Duration;

const PORT: u16 = 47231;
static INBOX: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The invite link the app was started with, if any.
pub fn from_args() -> Option<String> {
    std::env::args()
        .skip(1)
        .find(|a| a.starts_with("speak2much://"))
}

/// Gives the link to the copy that is already running. True = it took it.
pub fn forward(link: &str) -> bool {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, PORT));
    match TcpStream::connect_timeout(&addr, Duration::from_millis(400)) {
        Ok(mut s) => {
            let _ = s.set_read_timeout(Some(Duration::from_millis(800)));
            if s.write_all(format!("S2M {link}\n").as_bytes()).is_err() {
                return false;
            }
            let mut ok = String::new();
            let _ = BufReader::new(s).read_line(&mut ok);
            ok.trim() == "OK"
        }
        Err(_) => false,
    }
}

/// Starts listening for links from later copies.
pub fn listen(ctx: eframe::egui::Context) {
    let Ok(l) = TcpListener::bind((Ipv4Addr::LOCALHOST, PORT)) else {
        return; // another copy already listens
    };
    std::thread::Builder::new()
        .name("links".into())
        .spawn(move || {
            for s in l.incoming().flatten() {
                let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                let mut line = String::new();
                let mut rd = BufReader::new(&s);
                if rd.read_line(&mut line).is_err() {
                    continue;
                }
                let Some(link) = line.trim().strip_prefix("S2M ") else {
                    continue;
                };
                // only real invite links get through; the app still asks before joining
                if s2m_proto::parse_invite_link(link).is_none() {
                    continue;
                }
                push(link.to_string());
                let _ = (&s).write_all(b"OK\n");
                ctx.request_repaint();
            }
        })
        .ok();
}

pub fn push(link: String) {
    if let Ok(mut v) = INBOX.lock() {
        if v.len() < 8 {
            v.push(link);
        }
    }
}

pub fn take() -> Vec<String> {
    INBOX
        .lock()
        .map(|mut v| std::mem::take(&mut *v))
        .unwrap_or_default()
}
