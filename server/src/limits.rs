//! Protection against abuse: too many connections from one address, connection
//! floods, and guessing passwords.
//!
//! * at most `S2M_MAX_PER_IP` open connections per address (default 10: enough for a
//!   LAN party behind one router)
//! * at most 30 new connections per address per minute
//! * 5 wrong passwords (server or admin) within 10 minutes: that address waits 10 minutes

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Default)]
struct Ip {
    open: u32,
    recent: Vec<Instant>,
    fails: Vec<Instant>,
    blocked_until: Option<Instant>,
    admin_fails: Vec<Instant>,
    admin_blocked_until: Option<Instant>,
}

pub struct Limits {
    per_ip: u32,
    ips: Mutex<HashMap<IpAddr, Ip>>,
}

const WINDOW: Duration = Duration::from_secs(60);
const NEW_PER_MIN: usize = 30;
const FAIL_WINDOW: Duration = Duration::from_secs(600);
const MAX_FAILS: usize = 5;
const BLOCK: Duration = Duration::from_secs(600);

impl Limits {
    pub fn from_env() -> Self {
        let per_ip = std::env::var("S2M_MAX_PER_IP")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(10);
        Self {
            per_ip,
            ips: Mutex::new(HashMap::new()),
        }
    }

    /// A new connection from `ip`: may it go on? (If yes, call `closed` when it ends.)
    pub fn open(&self, ip: IpAddr) -> Result<(), &'static str> {
        // the machine itself (tests, a local bot) is never limited
        if ip.is_loopback() {
            return Ok(());
        }
        let now = Instant::now();
        let mut m = self.ips.lock().unwrap();
        let e = m.entry(ip).or_default();
        if e.blocked_until.is_some_and(|t| t > now) {
            return Err("too many wrong passwords");
        }
        e.recent.retain(|t| now.duration_since(*t) < WINDOW);
        if e.recent.len() >= NEW_PER_MIN {
            return Err("too many new connections");
        }
        if self.per_ip > 0 && e.open >= self.per_ip {
            return Err("too many connections from this address");
        }
        e.recent.push(now);
        e.open += 1;
        Ok(())
    }

    pub fn closed(&self, ip: IpAddr) {
        if ip.is_loopback() {
            return;
        }
        let mut m = self.ips.lock().unwrap();
        if let Some(e) = m.get_mut(&ip) {
            e.open = e.open.saturating_sub(1);
            // forget quiet addresses
            if e.open == 0
                && e.fails.is_empty()
                && e.blocked_until.is_none()
                && e.recent.is_empty()
                && e.admin_fails.is_empty()
                && e.admin_blocked_until.is_none()
            {
                m.remove(&ip);
            }
        }
    }

    /// A wrong password from `ip`. Returns true when the address is now blocked.
    pub fn failed(&self, ip: IpAddr) -> bool {
        let now = Instant::now();
        let mut m = self.ips.lock().unwrap();
        let e = m.entry(ip).or_default();
        e.fails.retain(|t| now.duration_since(*t) < FAIL_WINDOW);
        e.fails.push(now);
        if e.fails.len() >= MAX_FAILS && !ip.is_loopback() {
            e.blocked_until = Some(now + BLOCK);
            e.fails.clear();
            return true;
        }
        false
    }

    /// A wrong admin password from `ip` on a login that is otherwise fine. After
    /// MAX_FAILS of them, admin passwords from there are ignored for a while (the
    /// person still joins). Returns true when that starts.
    pub fn admin_failed(&self, ip: IpAddr) -> bool {
        if ip.is_loopback() {
            return false;
        }
        let now = Instant::now();
        let mut m = self.ips.lock().unwrap();
        let e = m.entry(ip).or_default();
        e.admin_fails
            .retain(|t| now.duration_since(*t) < FAIL_WINDOW);
        e.admin_fails.push(now);
        if e.admin_fails.len() >= MAX_FAILS {
            e.admin_blocked_until = Some(now + BLOCK);
            e.admin_fails.clear();
            return true;
        }
        false
    }

    /// Are admin passwords from `ip` ignored right now?
    pub fn admin_blocked(&self, ip: IpAddr) -> bool {
        let now = Instant::now();
        self.ips
            .lock()
            .unwrap()
            .get(&ip)
            .and_then(|e| e.admin_blocked_until)
            .is_some_and(|t| t > now)
    }

    /// Housekeeping, once a minute.
    pub fn sweep(&self) {
        let now = Instant::now();
        self.ips.lock().unwrap().retain(|_, e| {
            e.recent.retain(|t| now.duration_since(*t) < WINDOW);
            e.fails.retain(|t| now.duration_since(*t) < FAIL_WINDOW);
            e.admin_fails
                .retain(|t| now.duration_since(*t) < FAIL_WINDOW);
            if e.blocked_until.is_some_and(|t| t <= now) {
                e.blocked_until = None;
            }
            if e.admin_blocked_until.is_some_and(|t| t <= now) {
                e.admin_blocked_until = None;
            }
            e.open > 0
                || !e.recent.is_empty()
                || !e.fails.is_empty()
                || e.blocked_until.is_some()
                || !e.admin_fails.is_empty()
                || e.admin_blocked_until.is_some()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits() {
        let l = Limits {
            per_ip: 2,
            ips: Mutex::new(HashMap::new()),
        };
        let ip: IpAddr = "203.0.113.5".parse().unwrap();
        assert!(l.open(ip).is_ok());
        assert!(l.open(ip).is_ok());
        assert!(l.open(ip).is_err(), "third at once is refused");
        l.closed(ip);
        assert!(l.open(ip).is_ok());
        for _ in 0..4 {
            assert!(!l.failed(ip));
        }
        assert!(l.failed(ip), "fifth wrong password blocks");
        assert_eq!(l.open(ip), Err("too many wrong passwords"));
        // wrong admin passwords never block joining
        let other: IpAddr = "203.0.113.9".parse().unwrap();
        for _ in 0..4 {
            assert!(!l.admin_failed(other));
        }
        assert!(l.admin_failed(other));
        assert!(l.admin_blocked(other));
        assert!(l.open(other).is_ok());
        let home: IpAddr = "127.0.0.1".parse().unwrap();
        for _ in 0..50 {
            assert!(l.open(home).is_ok());
        }
    }
}
