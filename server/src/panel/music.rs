//! Music for panel bots: a queue of songs played into the bot's voice room.
//!
//! Links go through yt-dlp (YouTube, playlists, SoundCloud, `ytsearch:` …); radio
//! streams and plain audio links go straight to ffmpeg. ffmpeg makes Ogg Opus
//! (48 kHz, mono, 20 ms); the Opus packets are taken out of the Ogg pages and sent
//! one per binary WebSocket frame, one every 20 ms.

use std::collections::VecDeque;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::process::Command;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Song {
    pub title: String,
    pub link: String,
    /// a radio or audio link that ffmpeg opens itself (no yt-dlp, no seeking)
    #[serde(default)]
    pub direct: bool,
    /// seconds, when known (radios have none)
    #[serde(default)]
    pub duration: Option<f64>,
}

pub struct Player {
    pub queue: Mutex<VecDeque<Song>>,
    pub now: Mutex<Option<Song>>,
    pub volume: AtomicU32,
    pub repeat: AtomicBool,
    /// bumped by skip and stop: the song playing ends
    gen: AtomicU64,
    /// the volume changed: the song starts again where it was
    reload: AtomicBool,
    /// paused from the panel (the song stops and goes on from the same place)
    pub paused: AtomicBool,
    /// jump to this second (from the panel's timeline)
    seek_to: Mutex<Option<f64>>,
    /// where the song is, in milliseconds
    pos_ms: AtomicU64,
    wake: tokio::sync::Notify,
}

impl Default for Player {
    fn default() -> Self {
        Player {
            queue: Mutex::new(VecDeque::new()),
            now: Mutex::new(None),
            volume: AtomicU32::new(30),
            repeat: AtomicBool::new(false),
            gen: AtomicU64::new(0),
            reload: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            seek_to: Mutex::new(None),
            pos_ms: AtomicU64::new(0),
            wake: tokio::sync::Notify::new(),
        }
    }
}

impl Player {
    pub fn add(&self, songs: Vec<Song>, now: bool) {
        {
            let mut q = self.queue.lock().unwrap();
            if now {
                q.clear();
            }
            q.extend(songs);
        }
        if now {
            self.gen.fetch_add(1, Ordering::SeqCst);
        }
        self.wake.notify_one();
    }
    pub fn skip(&self) {
        self.gen.fetch_add(1, Ordering::SeqCst);
        self.wake.notify_one();
    }
    pub fn stop(&self) {
        self.queue.lock().unwrap().clear();
        self.paused.store(false, Ordering::SeqCst);
        self.gen.fetch_add(1, Ordering::SeqCst);
        self.wake.notify_one();
    }
    pub fn pause(&self, on: bool) {
        self.paused.store(on, Ordering::SeqCst);
        self.wake.notify_one();
    }
    pub fn seek(&self, secs: f64) {
        *self.seek_to.lock().unwrap() = Some(secs.max(0.0));
    }
    /// Plays the song at this place in the queue now (the ones before it are dropped).
    pub fn jump(&self, i: usize) {
        {
            let mut q = self.queue.lock().unwrap();
            if i >= q.len() {
                return;
            }
            q.drain(..i);
        }
        self.paused.store(false, Ordering::SeqCst);
        self.skip();
    }
    pub fn remove(&self, i: usize) {
        let mut q = self.queue.lock().unwrap();
        if i < q.len() {
            q.remove(i);
        }
    }
    pub fn move_item(&self, from: usize, to: usize) {
        let mut q = self.queue.lock().unwrap();
        if from < q.len() && to < q.len() {
            if let Some(it) = q.remove(from) {
                q.insert(to, it);
            }
        }
    }
    pub fn clear(&self) {
        self.queue.lock().unwrap().clear();
    }
    /// Everything the panel shows.
    pub fn snapshot(&self) -> serde_json::Value {
        let now = self.now.lock().unwrap().clone();
        let q: Vec<Song> = self.queue.lock().unwrap().iter().cloned().collect();
        serde_json::json!({
            "now": now,
            "pos": self.pos_ms.load(Ordering::SeqCst) as f64 / 1000.0,
            "paused": self.paused.load(Ordering::SeqCst),
            "queue": q,
            "volume": self.volume.load(Ordering::SeqCst),
            "repeat": self.repeat.load(Ordering::SeqCst),
        })
    }
    pub fn set_volume(&self, v: u32) {
        self.volume.store(v.min(100), Ordering::SeqCst);
        self.reload.store(true, Ordering::SeqCst);
    }
    pub fn playing(&self) -> Option<String> {
        self.now.lock().unwrap().as_ref().map(|s| s.title.clone())
    }
    pub fn queued(&self) -> usize {
        self.queue.lock().unwrap().len()
    }
}

/// What the player tells the bot.
pub enum Event {
    Opus(Vec<u8>),
    Playing(Option<String>),
    Log(String),
}

pub fn tools_missing() -> Option<&'static str> {
    if which("ffmpeg").is_none() {
        Some("ffmpeg")
    } else {
        None
    }
}

fn which(cmd: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(cmd))
        .find(|p| p.is_file())
}

/// Extra yt-dlp options: a cookies file (S2M_YTDLP_COOKIES) for when YouTube asks
/// to "confirm you're not a bot".
fn ytdlp_extra() -> Vec<String> {
    match std::env::var("S2M_YTDLP_COOKIES") {
        Ok(f) if !f.trim().is_empty() && std::path::Path::new(f.trim()).is_file() => {
            vec!["--cookies".into(), f.trim().into()]
        }
        _ => vec![],
    }
}

/// Keeps the last lines a tool wrote to stderr, to say why it failed.
fn tail_of(r: Option<impl tokio::io::AsyncRead + Unpin + Send + 'static>) -> Arc<Mutex<Vec<String>>> {
    let keep = Arc::new(Mutex::new(Vec::new()));
    if let Some(r) = r {
        let k = keep.clone();
        tokio::spawn(async move {
            use tokio::io::AsyncBufReadExt;
            let mut lines = tokio::io::BufReader::new(r).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                let l = l.trim().to_string();
                if l.is_empty() || l.starts_with("[download]") {
                    continue;
                }
                let mut v = k.lock().unwrap();
                if v.len() >= 4 {
                    v.remove(0);
                }
                v.push(l.chars().take(300).collect());
            }
        });
    }
    keep
}

fn why(t: &Arc<Mutex<Vec<String>>>) -> String {
    let v = t.lock().unwrap();
    // the most telling line: an ERROR, else the last one
    v.iter()
        .rev()
        .find(|l| l.contains("ERROR") || l.contains("rror"))
        .or(v.last())
        .cloned()
        .unwrap_or_default()
}

/// Runs yt-dlp: the lines it printed, and its last error line (if any).
async fn ytdlp_full(args: &[&str]) -> (Vec<String>, String) {
    let Ok(child) = Command::new("yt-dlp")
        .args(ytdlp_extra())
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
    else {
        return (vec![], "yt-dlp isn't installed".into());
    };
    match tokio::time::timeout(Duration::from_secs(90), child.wait_with_output()).await {
        Ok(Ok(o)) => {
            let lines = String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect();
            let err = String::from_utf8_lossy(&o.stderr)
                .lines()
                .rev()
                .find(|l| l.contains("ERROR"))
                .map(|l| l.trim().chars().take(300).collect())
                .unwrap_or_default();
            (lines, err)
        }
        _ => (vec![], "yt-dlp took too long".into()),
    }
}

async fn ytdlp(args: &[&str]) -> Vec<String> {
    ytdlp_full(args).await.0
}

/// How long an audio file is (ffprobe), if it says.
async fn probe_duration(link: &str) -> Option<f64> {
    let child = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", "--", link])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let out = tokio::time::timeout(Duration::from_secs(15), child.wait_with_output()).await.ok()?.ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok().filter(|d: &f64| *d > 0.0)
}

/// The host of a link, lower case, without "www.".
fn host_of(link: &str) -> String {
    link.split("://")
        .nth(1)
        .unwrap_or("")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .trim_start_matches("www.")
        .to_lowercase()
}

/// Sites whose pages only yt-dlp can turn into audio (never handed to ffmpeg).
fn site_link(link: &str) -> bool {
    let h = host_of(link);
    [
        "youtube.com", "youtu.be", "youtube-nocookie.com", "soundcloud.com", "twitch.tv",
        "vimeo.com", "bandcamp.com", "mixcloud.com", "dailymotion.com", "spotify.com",
        "deezer.com", "audiomack.com", "kick.com", "tiktok.com", "facebook.com", "x.com",
        "twitter.com", "instagram.com",
    ]
    .iter()
    .any(|d| h == *d || h.ends_with(&format!(".{d}")))
}

/// A radio or an audio file ffmpeg opens itself. Only the address and path count, never
/// what comes after "?" (a YouTube mix ends in "&start_radio=1").
fn looks_direct(link: &str) -> bool {
    if site_link(link) {
        return false;
    }
    let l = link.to_lowercase();
    let no_query = l.split(['?', '#']).next().unwrap_or("");
    let path = no_query.split("://").nth(1).unwrap_or(no_query);
    [".mp3", ".aac", ".ogg", ".opus", ".m3u8", ".m3u", ".pls", ".flac", ".wav", ".m4a"]
        .iter()
        .any(|e| no_query.ends_with(e))
        || path.contains("icecast")
        || path.contains("shoutcast")
        || path.contains("/stream")
        || path.contains("/live")
        || path.contains("radio")
}

/// A link to an audio file (it ends), not a radio (it goes on).
fn audio_file(link: &str) -> bool {
    let l = link.to_lowercase();
    let path = l.split(['?', '#']).next().unwrap_or("");
    [".mp3", ".aac", ".ogg", ".opus", ".flac", ".wav", ".m4a"]
        .iter()
        .any(|e| path.ends_with(e))
}

fn host_title(link: &str) -> String {
    // an audio file: its name; a radio: the host
    let path = link.split(['?', '#']).next().unwrap_or(link);
    if let Some(last) = path.rsplit('/').next() {
        if !path.ends_with('/') && last.contains('.') && path.matches('/').count() > 2 {
            return last.replace("%20", " ");
        }
    }
    link.split("://")
        .nth(1)
        .unwrap_or(link)
        .split(['/', '?'])
        .next()
        .unwrap_or(link)
        .to_string()
}

/// The songs for a link, a playlist, a radio stream or words to search on YouTube.
pub async fn songs_for(src: &str) -> Result<Vec<Song>, String> {
    let src = src.trim();
    if src.is_empty() {
        return Err("nothing to play".into());
    }
    let is_url = src.contains("://");
    let have_ytdlp = which("yt-dlp").is_some();
    if is_url && site_link(src) && !have_ytdlp {
        return Err("yt-dlp isn't installed: YouTube and similar sites need it (the Docker image has it)".into());
    }
    if is_url && (looks_direct(src) || !have_ytdlp) {
        // an audio file has a length (a radio doesn't)
        let duration = if audio_file(src) { probe_duration(src).await } else { None };
        return Ok(vec![Song {
            title: host_title(src),
            link: src.into(),
            direct: true,
            duration,
        }]);
    }
    if !have_ytdlp {
        return Err("yt-dlp isn't installed: only radio and audio links work".into());
    }
    // words: the first YouTube result
    let target = if is_url || src.contains("search") && src.contains(':') {
        src.to_string()
    } else {
        format!("ytsearch1:{src}")
    };
    if is_url && (src.contains("list=") || src.contains("/playlist") || src.contains("/sets/")) {
        let lines = ytdlp(&[
            "--flat-playlist",
            "--playlist-end",
            "300",
            "--print",
            "%(title)s\t%(url)s\t%(duration)s",
            &target,
        ])
        .await;
        let songs: Vec<Song> = lines
            .iter()
            .filter_map(|l| {
                let mut p = l.split('\t');
                Some((p.next()?, p.next()?, p.next().unwrap_or("")))
            })
            .filter(|(_, u, _)| u.contains("://"))
            .map(|(t, u, d)| Song {
                title: t.into(),
                link: u.into(),
                direct: false,
                duration: d.parse().ok(),
            })
            .collect();
        if !songs.is_empty() {
            return Ok(songs);
        }
    }
    let (lines, why) = ytdlp_full(&[
        "--no-playlist",
        "--print",
        "%(title)s\t%(webpage_url)s\t%(duration)s",
        &target,
    ])
    .await;
    if let Some((t, rest)) = lines.first().and_then(|l| l.split_once('\t')) {
        let (u, d) = rest.split_once('\t').unwrap_or((rest, ""));
        return Ok(vec![Song {
            title: t.into(),
            link: if u.contains("://") { u.into() } else { target },
            direct: false,
            duration: d.parse().ok(),
        }]);
    }
    if is_url && site_link(src) {
        // a YouTube (etc.) page ffmpeg can't open: say why yt-dlp couldn't
        let why = if why.is_empty() { "nothing found".to_string() } else { why };
        return Err(format!("yt-dlp: {why}{}", hint(&why)));
    }
    if is_url {
        // yt-dlp didn't know it: maybe a stream ffmpeg can open
        return Ok(vec![Song {
            title: host_title(src),
            link: src.into(),
            direct: true,
            duration: None,
        }]);
    }
    Err(format!("nothing found for \"{src}\""))
}

/// Takes whole Opus packets out of an Ogg stream (as it arrives).
fn ogg_packets(data: &mut Vec<u8>, out: &mut Vec<Vec<u8>>, partial: &mut Vec<u8>) {
    loop {
        if data.len() < 27 {
            return;
        }
        if &data[..4] != b"OggS" {
            match data[1..].windows(4).position(|w| w == b"OggS") {
                Some(i) => {
                    data.drain(..i + 1);
                }
                None => {
                    data.clear();
                    return;
                }
            }
            continue;
        }
        let nseg = data[26] as usize;
        if data.len() < 27 + nseg {
            return;
        }
        let body: usize = data[27..27 + nseg].iter().map(|&b| b as usize).sum();
        if data.len() < 27 + nseg + body {
            return;
        }
        let mut pos = 27 + nseg;
        for i in 0..nseg {
            let l = data[27 + i] as usize;
            partial.extend_from_slice(&data[pos..pos + l]);
            pos += l;
            if l < 255 {
                out.push(std::mem::take(partial));
            }
        }
        data.drain(..27 + nseg + body);
    }
}

enum Ended {
    End,
    Cancel,
    Reload(f64),
    /// paused at this second
    Pause(f64),
}

/// Plays the queue, for as long as the bot is connected.
pub async fn run(player: Arc<Player>, ev: tokio::sync::mpsc::Sender<Event>) {
    loop {
        let next = player.queue.lock().unwrap().pop_front();
        let Some(song) = next else {
            if player.now.lock().unwrap().take().is_some() {
                let _ = ev.send(Event::Playing(None)).await;
            }
            player.wake.notified().await;
            continue;
        };
        let gen = player.gen.load(Ordering::SeqCst);
        player.pos_ms.store(0, Ordering::SeqCst);
        *player.seek_to.lock().unwrap() = None;
        *player.now.lock().unwrap() = Some(song.clone());
        let _ = ev.send(Event::Playing(Some(song.title.clone()))).await;
        let live = song.direct && !audio_file(&song.link);
        let mut at = 0.0;
        let mut fails = 0;
        loop {
            player.reload.store(false, Ordering::SeqCst);
            match play_one(&player, &ev, &song, at, gen, live).await {
                Ok(Ended::Reload(pos)) => at = if live { 0.0 } else { pos },
                Ok(Ended::Pause(pos)) => {
                    // wait for "play" (or stop / next song)
                    while player.paused.load(Ordering::SeqCst)
                        && player.gen.load(Ordering::SeqCst) == gen
                    {
                        let _ = tokio::time::timeout(Duration::from_millis(500), player.wake.notified()).await;
                    }
                    if player.gen.load(Ordering::SeqCst) != gen {
                        break;
                    }
                    // a radio comes back live; a song goes on from where it was
                    at = if live { 0.0 } else { pos };
                }
                Ok(_) => break,
                Err(e) => {
                    fails += 1;
                    let _ = ev.send(Event::Log(format!("✖ music: {e}"))).await;
                    // a radio that dropped comes back; anything else moves on
                    if !live || fails > 5 || player.gen.load(Ordering::SeqCst) != gen {
                        break;
                    }
                    tokio::time::sleep(Duration::from_secs(3)).await;
                }
            }
        }
        if player.repeat.load(Ordering::SeqCst) && player.gen.load(Ordering::SeqCst) == gen {
            player.queue.lock().unwrap().push_back(song);
        }
    }
}

async fn play_one(
    player: &Player,
    ev: &tokio::sync::mpsc::Sender<Event>,
    song: &Song,
    start_at: f64,
    gen: u64,
    live: bool,
) -> Result<Ended, String> {
    let vol = player.volume.load(Ordering::SeqCst) as f64 / 100.0;
    // YouTube & co.: yt-dlp downloads (with the right headers, in chunks, as fast as
    // it's played) and hands the audio to ffmpeg; a radio or audio link goes straight
    // to ffmpeg
    let mut yt = None;
    let mut yt_err = Arc::new(Mutex::new(Vec::new()));
    let input: Stdio = if song.direct {
        Stdio::null()
    } else {
        let mut c = Command::new("yt-dlp");
        c.args(ytdlp_extra())
            .args(["-f", "bestaudio/best", "--no-playlist", "--no-part", "--quiet", "--no-warnings"])
            .args(["--http-chunk-size", "10M", "-o", "-", "--", &song.link])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = c.spawn().map_err(|e| format!("can't start yt-dlp: {e}"))?;
        yt_err = tail_of(child.stderr.take());
        let out = child.stdout.take().ok_or("no output from yt-dlp")?;
        yt = Some(child);
        out.try_into().map_err(|e| format!("yt-dlp output: {e}"))?
    };
    let src = if song.direct { song.link.as_str() } else { "pipe:0" };
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-nostdin", "-loglevel", "error"]);
    if song.direct && src.contains("://") {
        cmd.args(["-reconnect", "1", "-reconnect_streamed", "1", "-reconnect_delay_max", "5"]);
    }
    if start_at > 0.0 {
        cmd.args(["-ss", &format!("{start_at:.2}")]);
    }
    cmd.args(["-i", src, "-vn", "-af", &format!("volume={vol:.2}")])
        .args(["-ac", "1", "-ar", "48000", "-c:a", "libopus", "-b:a", "64k"])
        .args(["-frame_duration", "20", "-application", "audio", "-f", "ogg", "pipe:1"])
        .stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if song.direct {
        cmd.stdin(Stdio::null());
    }
    let mut ff = cmd.spawn().map_err(|e| format!("can't start ffmpeg: {e}"))?;
    let ff_err = tail_of(ff.stderr.take());
    let _yt = yt; // killed when this returns
    let mut out = ff.stdout.take().ok_or("no output")?;
    let mut buf = Vec::with_capacity(16384);
    let mut chunk = vec![0u8; 8192];
    let mut packets = Vec::new();
    let mut partial = Vec::new();
    let mut headers = 2; // OpusHead and OpusTags
    let mut sent: u64 = 0;
    let start = tokio::time::Instant::now();
    loop {
        if player.gen.load(Ordering::SeqCst) != gen {
            return Ok(Ended::Cancel);
        }
        let here = start_at + sent as f64 * 0.02;
        if player.reload.load(Ordering::SeqCst) {
            return Ok(Ended::Reload(here));
        }
        if player.paused.load(Ordering::SeqCst) {
            return Ok(Ended::Pause(here));
        }
        if let Some(t) = player.seek_to.lock().unwrap().take() {
            if !live {
                player.pos_ms.store((t * 1000.0) as u64, Ordering::SeqCst);
                return Ok(Ended::Reload(t));
            }
        }
        let n = match tokio::time::timeout(Duration::from_secs(20), out.read(&mut chunk)).await {
            Ok(Ok(n)) => n,
            Ok(Err(e)) => return Err(e.to_string()),
            Err(_) => return Err("the stream stopped sending".into()),
        };
        if n == 0 {
            return if sent == 0 {
                // let the tools finish writing why
                tokio::time::sleep(Duration::from_millis(300)).await;
                let (y, f) = (why(&yt_err), why(&ff_err));
                Err(match (y.is_empty(), f.is_empty()) {
                    (false, _) => format!("yt-dlp: {y}{}", hint(&y)),
                    (true, false) => format!("ffmpeg: {f}"),
                    _ => "couldn't play it".into(),
                })
            } else if live {
                Err("the stream ended".into())
            } else {
                Ok(Ended::End)
            };
        }
        buf.extend_from_slice(&chunk[..n]);
        ogg_packets(&mut buf, &mut packets, &mut partial);
        for p in packets.drain(..) {
            if headers > 0 {
                headers -= 1;
                continue;
            }
            tokio::time::sleep_until(start + Duration::from_millis(sent * 20)).await;
            if player.gen.load(Ordering::SeqCst) != gen
                || player.reload.load(Ordering::SeqCst)
                || player.paused.load(Ordering::SeqCst)
                || player.seek_to.lock().unwrap().is_some()
            {
                break;
            }
            if ev.send(Event::Opus(p)).await.is_err() {
                return Ok(Ended::Cancel);
            }
            sent += 1;
            player
                .pos_ms
                .store(((start_at + sent as f64 * 0.02) * 1000.0) as u64, Ordering::SeqCst);
        }
    }
}

/// A plain-words hint for the usual YouTube refusals.
fn hint(e: &str) -> &'static str {
    let l = e.to_lowercase();
    if l.contains("not a bot") || l.contains("sign in") {
        " — YouTube wants a login from this address: export your YouTube cookies to a file and set S2M_YTDLP_COOKIES to its path"
    } else if l.contains("403") || l.contains("signature") || l.contains("challenge") || l.contains("javascript") {
        " — yt-dlp may be out of date: it updates itself daily; restart the panel to update it (about 2 minutes after it starts)"
    } else {
        ""
    }
}

/// YouTube changes often and old yt-dlp versions stop working: where the tools live
/// in a folder we may write to (the Docker image's /opt/s2m-tools), update yt-dlp
/// once a day. S2M_MUSIC_UPDATE=0 turns this off.
pub async fn keep_updated() {
    if std::env::var("S2M_MUSIC_UPDATE").as_deref() == Ok("0") {
        return;
    }
    let pip = std::path::Path::new("/opt/s2m-tools/bin/pip");
    if !pip.is_file() {
        return;
    }
    loop {
        tokio::time::sleep(Duration::from_secs(120)).await;
        let r = Command::new(pip)
            .args(["install", "-q", "--no-cache-dir", "-U", "yt-dlp[default]"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status();
        match tokio::time::timeout(Duration::from_secs(600), r).await {
            Ok(Ok(s)) if s.success() => tracing::info!("music: yt-dlp is up to date"),
            _ => tracing::warn!("music: couldn't update yt-dlp (no internet?)"),
        }
        tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ogg_pages_split_into_packets() {
        // one page: two packets, 3 bytes and 300 bytes (255 + 45)
        let mut page = b"OggS".to_vec();
        page.extend_from_slice(&[0; 22]);
        page.push(3); // segments
        page.extend_from_slice(&[3, 255, 45]);
        page.extend_from_slice(&[1, 2, 3]);
        page.extend(std::iter::repeat(7).take(300));
        let mut data = b"junk".to_vec();
        data.extend_from_slice(&page);
        let (mut out, mut partial) = (vec![], vec![]);
        ogg_packets(&mut data, &mut out, &mut partial);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], vec![1, 2, 3]);
        assert_eq!(out[1].len(), 300);
        assert!(data.is_empty());
    }

    #[test]
    fn radio_links_are_direct() {
        assert!(looks_direct("https://stream.example.com/radio.mp3"));
        assert!(looks_direct("http://ice1.example.com/live/groovesalad"));
        assert!(!looks_direct("https://www.youtube.com/watch?v=abc"));
        // a YouTube mix: "radio" only in the query
        assert!(!looks_direct("https://www.youtube.com/watch?v=fTKqtvXjkvo&list=RDfTKqtvXjkvo&start_radio=1"));
        assert!(!looks_direct("https://music.youtube.com/watch?v=x&list=RDAMVM"));
        assert!(!looks_direct("https://soundcloud.com/radio-x/live-set"));
        assert!(looks_direct("https://radio.example.com/"));
        assert!(!looks_direct("https://example.com/page?radio=1"));
        assert_eq!(host_of("https://user@www.YouTube.com:443/watch"), "youtube.com");
    }
}
