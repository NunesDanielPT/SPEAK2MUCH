//! How much network the server uses, and limits for file transfers.
//!
//! Counters for everything the server sends and receives (TCP and UDP) and, inside
//! that, file uploads and downloads. Every 5 s the rates and a daily table are written
//! to `traffic.json` in the data folder, which the panel shows.
//!
//! `S2M_FILES_DOWN_MBPS` / `S2M_FILES_UP_MBPS` (Mbit/s, 0 = no limit) cap all file
//! downloads / uploads of the server together, so someone downloading a big file
//! doesn't use the whole home connection the server runs on.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Default)]
pub struct Counters {
    pub net_in: AtomicU64,
    pub net_out: AtomicU64,
    pub files_in: AtomicU64,
    pub files_out: AtomicU64,
}

pub static T: Counters = Counters {
    net_in: AtomicU64::new(0),
    net_out: AtomicU64::new(0),
    files_in: AtomicU64::new(0),
    files_out: AtomicU64::new(0),
};

#[inline]
pub fn add(c: &AtomicU64, n: usize) {
    c.fetch_add(n as u64, Ordering::Relaxed);
}

// ---------------------------------------------------------------- file limits

/// A shared pace for one direction: bytes/s, 0 = free.
pub struct Pace {
    rate: AtomicU64,
    next: Mutex<Option<Instant>>,
}

impl Pace {
    const fn new() -> Self {
        Pace {
            rate: AtomicU64::new(0),
            next: Mutex::new(None),
        }
    }

    pub fn set_mbps(&self, mbps: f64) {
        self.rate
            .store((mbps.max(0.0) * 1e6 / 8.0) as u64, Ordering::Relaxed);
    }

    /// How long to wait before `n` more bytes may go (and books them).
    pub fn reserve(&self, n: usize) -> Duration {
        let rate = self.rate.load(Ordering::Relaxed);
        if rate == 0 {
            return Duration::ZERO;
        }
        let now = Instant::now();
        let mut next = self.next.lock().unwrap();
        // idle time isn't saved up beyond a short burst
        let start = match *next {
            Some(t) if t > now => t,
            _ => now,
        };
        let end = start + Duration::from_secs_f64(n as f64 / rate as f64);
        *next = Some(end);
        start.saturating_duration_since(now)
    }
}

pub static DOWN: Pace = Pace::new();
pub static UP: Pace = Pace::new();

pub fn limits_from_env() {
    let mbps = |k: &str| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.trim().replace(',', ".").parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    DOWN.set_mbps(mbps("S2M_FILES_DOWN_MBPS"));
    UP.set_mbps(mbps("S2M_FILES_UP_MBPS"));
}

// ---------------------------------------------------------------- the report

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Day {
    pub day: String,
    #[serde(default)]
    pub net_in: u64,
    #[serde(default)]
    pub net_out: u64,
    #[serde(default)]
    pub files_in: u64,
    #[serde(default)]
    pub files_out: u64,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Report {
    /// bytes per second over the last 5 s
    #[serde(default)]
    pub in_bps: u64,
    #[serde(default)]
    pub out_bps: u64,
    #[serde(default)]
    pub files_in_bps: u64,
    #[serde(default)]
    pub files_out_bps: u64,
    /// the limits (Mbit/s, 0 = none)
    #[serde(default)]
    pub down_limit_mbps: f64,
    #[serde(default)]
    pub up_limit_mbps: f64,
    /// unix seconds of this report
    #[serde(default)]
    pub at: u64,
    /// one line per day (UTC), newest last, 90 days
    #[serde(default)]
    pub days: Vec<Day>,
}

const KEEP_DAYS: usize = 90;

/// YYYY-MM-DD (UTC) for unix seconds.
pub fn day_of(secs: u64) -> String {
    // days to civil date (Howard Hinnant)
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Adds what happened since the last look to today's line.
fn fold(days: &mut Vec<Day>, today: &str, d: [u64; 4]) {
    if days.last().map(|x| x.day != today).unwrap_or(true) {
        days.push(Day {
            day: today.to_string(),
            ..Default::default()
        });
    }
    let t = days.last_mut().unwrap();
    t.net_in += d[0];
    t.net_out += d[1];
    t.files_in += d[2];
    t.files_out += d[3];
    if days.len() > KEEP_DAYS {
        let extra = days.len() - KEEP_DAYS;
        days.drain(..extra);
    }
}

pub fn file(dir: &std::path::Path) -> PathBuf {
    dir.join("traffic.json")
}

/// Every 5 s: rates and the daily table into traffic.json.
pub async fn run(dir: PathBuf) {
    let path = file(&dir);
    let mut days = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Report>(&s).ok())
        .map(|r| r.days)
        .unwrap_or_default();
    let read = || {
        [
            T.net_in.load(Ordering::Relaxed),
            T.net_out.load(Ordering::Relaxed),
            T.files_in.load(Ordering::Relaxed),
            T.files_out.load(Ordering::Relaxed),
        ]
    };
    let mut last = read();
    let mut last_t = Instant::now();
    let mut tick = tokio::time::interval(Duration::from_secs(5));
    tick.tick().await;
    loop {
        tick.tick().await;
        let now = read();
        let dt = last_t.elapsed().as_secs_f64().max(0.001);
        let d = [
            now[0] - last[0],
            now[1] - last[1],
            now[2] - last[2],
            now[3] - last[3],
        ];
        last = now;
        last_t = Instant::now();
        let secs = now_secs();
        fold(&mut days, &day_of(secs), d);
        let rate = |x: u64| (x as f64 / dt) as u64;
        let r = Report {
            in_bps: rate(d[0]),
            out_bps: rate(d[1]),
            files_in_bps: rate(d[2]),
            files_out_bps: rate(d[3]),
            down_limit_mbps: DOWN.rate.load(Ordering::Relaxed) as f64 * 8.0 / 1e6,
            up_limit_mbps: UP.rate.load(Ordering::Relaxed) as f64 * 8.0 / 1e6,
            at: secs,
            days: days.clone(),
        };
        if let Ok(j) = serde_json::to_string(&r) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, j).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(day_of(0), "1970-01-01");
        assert_eq!(day_of(1_798_848_000), "2027-01-02");
        assert_eq!(day_of(951_782_400), "2000-02-29");
    }

    #[test]
    fn days_add_up_and_roll() {
        let mut d = vec![];
        fold(&mut d, "2027-01-01", [1, 2, 3, 4]);
        fold(&mut d, "2027-01-01", [1, 1, 1, 1]);
        fold(&mut d, "2027-01-02", [5, 0, 0, 0]);
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].net_in, d[0].net_out, d[0].files_out), (2, 3, 5));
        assert_eq!(d[1].net_in, 5);
        for i in 0..100 {
            fold(&mut d, &format!("day{i:03}"), [0; 4]);
        }
        assert_eq!(d.len(), KEEP_DAYS);
    }

    #[test]
    fn pace_spaces_out() {
        let p = Pace::new();
        assert_eq!(p.reserve(1_000_000), Duration::ZERO);
        p.set_mbps(8.0); // 1 MB/s
        assert_eq!(p.reserve(500_000), Duration::ZERO);
        let w = p.reserve(500_000);
        assert!(
            w > Duration::from_millis(400) && w <= Duration::from_millis(500),
            "{w:?}"
        );
    }
}
