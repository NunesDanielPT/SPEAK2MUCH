//! Screen / application sharing over P2P.
//!
//! The server only tells each side the other's public address (as seen by the
//! server) and LAN addresses. Both sides fire "punch" packets until the NAT
//! opens; then H.264 video (OpenH264) and Opus audio flow directly.

use crate::audio::{AudioShared, Source, RATE};
use crossbeam_channel::{bounded, unbounded, Receiver, Sender};
use openh264::formats::{YUVBuffer, YUVSource};
use parking_lot::Mutex;
use s2m_proto::*;
use std::collections::{BTreeMap, HashMap};
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub enum StreamEvent {
    PeerConnected {
        peer: u32,
        role: PeerRole,
        addr: SocketAddr,
        relay: bool,
    },
    PeerFailed {
        peer: u32,
        role: PeerRole,
    },
    CaptureError(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureSource {
    Monitor(u32),
    Window(u32),
}

#[derive(Clone, Debug)]
pub struct CaptureParams {
    pub source: CaptureSource,
    pub target_height: Option<u32>,
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub system_audio: bool,
    pub audio_kbps: u32,
}

struct Peer {
    id: u32,
    role: PeerRole,
    candidates: Vec<SocketAddr>,
    addr: Option<SocketAddr>,
    created: Instant,
    last_seen: Instant,
    last_reply: Instant,
    failed: bool,
    /// packets go through the server (P2P did not connect in time)
    relay: bool,
}

pub struct VideoFrame {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
    pub seq: u64,
}

pub struct View {
    pub streamer: u32,
    pub session: u64,
    pub frame: Mutex<Option<VideoFrame>>,
    pub connected: AtomicBool,
    pub relay: AtomicBool,
    pub kbps: AtomicU32,
    bytes: AtomicU64,
    asm: Mutex<Assembler>,
    dec_tx: Sender<Vec<u8>>,
    want_key: AtomicBool,
    audio_dec: Mutex<Option<opus::Decoder>>,
}

struct Shared {
    sock: Arc<UdpSocket>,
    server: SocketAddr,
    token: u64,
    alive: AtomicBool,
    relay_allowed: bool,
    peers: Mutex<HashMap<u64, Peer>>,
    /// live encryption per session: (key, my direction, packets sent)
    crypt: Mutex<HashMap<u64, ([u8; 32], u8, u64)>>,
    views: Mutex<HashMap<u32, Arc<View>>>,
    force_key: AtomicBool,
    capturing: Mutex<Option<Arc<AtomicBool>>>,
    pub fps_out: AtomicU32,
    /// a small copy of what I'm sending, for my own preview
    preview: Mutex<Option<VideoFrame>>,
    audio: Arc<AudioShared>,
    events: Sender<StreamEvent>,
    wake: Box<dyn Fn() + Send + Sync>,
}

pub struct P2p {
    sh: Arc<Shared>,
    pub local_addrs: Vec<SocketAddr>,
}

impl Drop for P2p {
    fn drop(&mut self) {
        self.stop_capture();
        let sessions: Vec<u64> = self.sh.peers.lock().keys().copied().collect();
        for s in sessions {
            self.remove_peer(s);
        }
        self.sh.alive.store(false, Ordering::SeqCst);
    }
}

impl P2p {
    pub fn start(
        server: SocketAddr,
        token: u64,
        relay_allowed: bool,
        audio: Arc<AudioShared>,
        events: Sender<StreamEvent>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let sock = Arc::new(crate::net::bind_udp(server)?);
        let port = sock.local_addr()?.port();
        let mut local_addrs = vec![];
        if let Some(ip) = crate::net::local_ip_towards(server) {
            local_addrs.push(SocketAddr::new(ip, port));
        }
        let sh = Arc::new(Shared {
            sock,
            server,
            token,
            alive: AtomicBool::new(true),
            relay_allowed,
            peers: Mutex::new(HashMap::new()),
            crypt: Mutex::new(HashMap::new()),
            views: Mutex::new(HashMap::new()),
            force_key: AtomicBool::new(false),
            capturing: Mutex::new(None),
            fps_out: AtomicU32::new(0),
            preview: Mutex::new(None),
            audio,
            events,
            wake: Box::new(wake),
        });
        register(&sh);
        let s1 = sh.clone();
        std::thread::Builder::new()
            .name("s2m-p2p-rx".into())
            .spawn(move || recv_loop(s1))?;
        let s2 = sh.clone();
        std::thread::Builder::new()
            .name("s2m-p2p-tick".into())
            .spawn(move || tick_loop(s2))?;
        Ok(Self { sh, local_addrs })
    }

    pub fn add_peer(
        &self,
        peer: u32,
        session: u64,
        role: PeerRole,
        public: Option<SocketAddr>,
        local: Vec<SocketAddr>,
        key: [u8; 32],
    ) {
        // the streamer sends "down", the viewer "up": the two never share a nonce
        let dir = if role == PeerRole::Streamer {
            s2m_proto::secure::DIR_DOWN
        } else {
            s2m_proto::secure::DIR_UP
        };
        self.sh.crypt.lock().insert(session, (key, dir, 0));
        let mut candidates: Vec<SocketAddr> = public.into_iter().collect();
        for l in local {
            if !candidates.contains(&l) {
                candidates.push(l);
            }
        }
        if role == PeerRole::Viewer {
            // I'm the viewer: set up the view
            let (tx, rx) = unbounded::<Vec<u8>>();
            let view = Arc::new(View {
                streamer: peer,
                session,
                frame: Mutex::new(None),
                connected: AtomicBool::new(false),
                relay: AtomicBool::new(false),
                kbps: AtomicU32::new(0),
                bytes: AtomicU64::new(0),
                asm: Mutex::new(Assembler::default()),
                dec_tx: tx,
                want_key: AtomicBool::new(true),
                audio_dec: Mutex::new(opus::Decoder::new(RATE, opus::Channels::Stereo).ok()),
            });
            self.sh.views.lock().insert(peer, view.clone());
            let sh = self.sh.clone();
            std::thread::Builder::new()
                .name("s2m-h264-dec".into())
                .spawn(move || decode_loop(rx, view, sh))
                .ok();
        } else {
            self.sh.force_key.store(true, Ordering::SeqCst);
        }
        // register the peer only after the view exists (avoids a race with recv)
        let now = Instant::now();
        self.sh.peers.lock().insert(
            session,
            Peer {
                id: peer,
                role,
                candidates,
                addr: None,
                created: now,
                last_seen: now,
                last_reply: now - Duration::from_secs(1),
                failed: false,
                relay: false,
            },
        );
        punch(&self.sh, session);
    }

    pub fn remove_peer(&self, session: u64) {
        self.sh.crypt.lock().remove(&session);
        if let Some(p) = self.sh.peers.lock().remove(&session) {
            if let Some(a) = p.addr {
                let mut b = vec![P2P_BYE];
                put_u64(&mut b, session);
                send_peer(&self.sh, a, p.relay, &b);
            }
            if p.role == PeerRole::Viewer {
                let mut v = self.sh.views.lock();
                if v.get(&p.id).map(|v| v.session) == Some(session) {
                    v.remove(&p.id);
                }
                self.sh.audio.mixer.lock().clear(Source::Stream(p.id));
            }
        }
    }

    pub fn remove_peer_by_id(&self, peer: u32, role: PeerRole) {
        let s: Vec<u64> = self
            .sh
            .peers
            .lock()
            .iter()
            .filter(|(_, p)| p.id == peer && p.role == role)
            .map(|(s, _)| *s)
            .collect();
        for s in s {
            self.remove_peer(s);
        }
    }

    pub fn view(&self, streamer: u32) -> Option<Arc<View>> {
        self.sh.views.lock().get(&streamer).cloned()
    }

    #[allow(dead_code)]
    pub fn viewer_count(&self) -> usize {
        self.sh
            .peers
            .lock()
            .values()
            .filter(|p| p.role == PeerRole::Streamer && p.addr.is_some())
            .count()
    }

    #[allow(dead_code)]
    pub fn pending_viewers(&self) -> usize {
        self.sh
            .peers
            .lock()
            .values()
            .filter(|p| p.role == PeerRole::Streamer && p.addr.is_none() && !p.failed)
            .count()
    }

    #[allow(dead_code)]
    pub fn fps_out(&self) -> u32 {
        self.sh.fps_out.load(Ordering::Relaxed)
    }

    pub fn start_capture(&self, params: CaptureParams) {
        self.stop_capture();
        let stop = Arc::new(AtomicBool::new(false));
        *self.sh.capturing.lock() = Some(stop.clone());
        let (sh, st) = (self.sh.clone(), stop.clone());
        let p = params.clone();
        std::thread::Builder::new()
            .name("s2m-capture".into())
            .spawn(move || capture_loop(sh, st, p))
            .ok();
        if params.system_audio {
            let (sh, st) = (self.sh.clone(), stop);
            std::thread::Builder::new()
                .name("s2m-capture-audio".into())
                .spawn(move || audio_capture_loop(sh, st, params.audio_kbps))
                .ok();
        }
    }

    pub fn stop_capture(&self) {
        if let Some(s) = self.sh.capturing.lock().take() {
            s.store(true, Ordering::SeqCst);
        }
        self.sh.fps_out.store(0, Ordering::Relaxed);
        *self.sh.preview.lock() = None;
    }

    /// My own live, small (what the others see), if it changed since `seq`.
    pub fn preview_if_new(&self, seq: u64) -> Option<(usize, usize, Vec<u8>, u64)> {
        let g = self.sh.preview.lock();
        let f = g.as_ref()?;
        (f.seq != seq).then(|| (f.w, f.h, f.rgba.clone(), f.seq))
    }
}

fn register(sh: &Shared) {
    let mut p = vec![UDP_P2P_HELLO];
    put_u64(&mut p, sh.token);
    let _ = sh.sock.send_to(&p, sh.server);
}

/// Sends a P2P packet directly, or wrapped through the server when relaying.
/// Picture, sound and keyframe requests are encrypted; the rest is just signalling.
fn sealed_kind(k: u8) -> bool {
    matches!(k, P2P_VIDEO | P2P_AUDIO | P2P_KEYFRAME)
}

/// `[type][session]` + payload  →  `[type][session][counter]` + sealed payload
fn seal_peer(sh: &Shared, pkt: &[u8]) -> Option<Vec<u8>> {
    let session = get_u64(pkt, 1)?;
    let mut c = sh.crypt.lock();
    let (key, dir, n) = c.get_mut(&session)?;
    *n += 1;
    let mut out = Vec::with_capacity(pkt.len() + 8 + s2m_proto::secure::TAG);
    out.extend_from_slice(&pkt[..9]);
    out.extend_from_slice(&n.to_le_bytes());
    let sealed = s2m_proto::secure::seal(key, *dir, *n, &out, &pkt[9..]);
    out.extend_from_slice(&sealed);
    Some(out)
}

/// The reverse of `seal_peer`; `None` if it doesn't check out.
fn open_peer(sh: &Shared, pkt: &[u8]) -> Option<Vec<u8>> {
    let session = get_u64(pkt, 1)?;
    let ctr = get_u64(pkt, 9)?;
    let (key, dir) = sh.crypt.lock().get(&session).map(|(k, d, _)| (*k, *d))?;
    let theirs = if dir == s2m_proto::secure::DIR_DOWN {
        s2m_proto::secure::DIR_UP
    } else {
        s2m_proto::secure::DIR_DOWN
    };
    let plain = s2m_proto::secure::open(&key, theirs, ctr, pkt.get(..17)?, pkt.get(17..)?)?;
    let mut out = pkt[..9].to_vec();
    out.extend_from_slice(&plain);
    Some(out)
}

fn send_peer(sh: &Shared, addr: SocketAddr, relay: bool, pkt: &[u8]) {
    let sealed;
    let pkt: &[u8] = if sealed_kind(pkt[0]) {
        match seal_peer(sh, pkt) {
            Some(p) => {
                sealed = p;
                &sealed
            }
            None => return,
        }
    } else {
        pkt
    };
    if relay {
        let mut w = Vec::with_capacity(pkt.len() + 9);
        w.push(UDP_RELAY);
        put_u64(&mut w, sh.token);
        w.extend_from_slice(pkt);
        let _ = sh.sock.send_to(&w, sh.server);
    } else {
        let _ = sh.sock.send_to(pkt, addr);
    }
}

fn punch(sh: &Shared, session: u64) {
    let peers = sh.peers.lock();
    let Some(p) = peers.get(&session) else { return };
    let mut pkt = vec![P2P_PUNCH];
    put_u64(&mut pkt, session);
    let relay = p.relay;
    let targets: Vec<SocketAddr> = match p.addr {
        Some(a) => vec![a],
        None => p.candidates.clone(),
    };
    drop(peers);
    if relay {
        send_peer(sh, sh.server, true, &pkt);
        return;
    }
    for t in targets {
        let _ = sh.sock.send_to(&pkt, t);
    }
}

fn tick_loop(sh: Arc<Shared>) {
    let mut last_reg = Instant::now();
    let mut last_keepalive = Instant::now();
    let mut last_rate = Instant::now();
    while sh.alive.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(100));
        if last_reg.elapsed() > Duration::from_secs(15) {
            register(&sh);
            last_reg = Instant::now();
        }
        let mut to_punch = vec![];
        let mut failed = vec![];
        let keepalive = last_keepalive.elapsed() > Duration::from_secs(1);
        {
            let mut peers = sh.peers.lock();
            for (s, p) in peers.iter_mut() {
                if p.failed {
                    continue;
                }
                if p.addr.is_none() {
                    // P2P did not answer in 3 s: go through the server
                    if !p.relay && sh.relay_allowed && p.created.elapsed() > Duration::from_secs(3)
                    {
                        p.relay = true;
                    }
                    if p.created.elapsed() > Duration::from_secs(15) {
                        p.failed = true;
                        failed.push((p.id, p.role));
                    } else {
                        to_punch.push(*s);
                    }
                } else if p.last_seen.elapsed() > Duration::from_secs(12) {
                    p.failed = true;
                    failed.push((p.id, p.role));
                } else if keepalive {
                    to_punch.push(*s);
                }
            }
        }
        if keepalive {
            last_keepalive = Instant::now();
        }
        for s in to_punch {
            punch(&sh, s);
        }
        for (id, role) in failed {
            let _ = sh.events.send(StreamEvent::PeerFailed { peer: id, role });
            (sh.wake)();
        }
        // keyframe requests from viewers
        let views: Vec<Arc<View>> = sh.views.lock().values().cloned().collect();
        let rate = last_rate.elapsed() >= Duration::from_secs(1);
        for v in views {
            if v.want_key.swap(false, Ordering::SeqCst) {
                let target = sh
                    .peers
                    .lock()
                    .get(&v.session)
                    .and_then(|p| p.addr.map(|a| (a, p.relay)));
                if let Some((a, relay)) = target {
                    let mut k = vec![P2P_KEYFRAME];
                    put_u64(&mut k, v.session);
                    send_peer(&sh, a, relay, &k);
                } else {
                    v.want_key.store(true, Ordering::SeqCst);
                }
            }
            if rate {
                let b = v.bytes.swap(0, Ordering::Relaxed);
                v.kbps.store((b * 8 / 1000) as u32, Ordering::Relaxed);
            }
        }
        if rate {
            last_rate = Instant::now();
        }
    }
}

fn recv_loop(sh: Arc<Shared>) {
    let _ = sh.sock.set_read_timeout(Some(Duration::from_millis(300)));
    let mut buf = vec![0u8; 2048];
    let mut pcm = vec![0f32; 960 * 2 * 6];
    while sh.alive.load(Ordering::SeqCst) {
        let (n, from) = match sh.sock.recv_from(&mut buf) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if n < 9 {
            continue;
        }
        // packets from the server address are either registration acks or relayed P2P packets
        let relayed = from == sh.server;
        if relayed && !is_p2p_packet(buf[0]) {
            continue;
        }
        let pkt = &buf[..n];
        let session = get_u64(pkt, 1).unwrap();
        // validate the session and confirm the address
        let (peer_id, role, newly, relay) = {
            let mut peers = sh.peers.lock();
            let Some(p) = peers.get_mut(&session) else {
                continue;
            };
            p.last_seen = Instant::now();
            if relayed && p.addr.is_none() {
                p.relay = true;
            }
            let newly = p.addr.is_none();
            if newly {
                p.addr = Some(from);
                p.failed = false;
            }
            (p.id, p.role, newly, p.relay)
        };
        if newly {
            if role == PeerRole::Streamer {
                sh.force_key.store(true, Ordering::SeqCst);
            } else if let Some(v) = sh.views.lock().get(&peer_id) {
                v.connected.store(true, Ordering::SeqCst);
                v.relay.store(relay, Ordering::SeqCst);
                v.want_key.store(true, Ordering::SeqCst);
            }
            let _ = sh.events.send(StreamEvent::PeerConnected {
                peer: peer_id,
                role,
                addr: from,
                relay,
            });
            (sh.wake)();
        }
        // open sealed packets; anything that doesn't check out is dropped
        let opened;
        let pkt: &[u8] = if sealed_kind(pkt[0]) {
            match open_peer(&sh, pkt) {
                Some(p) => {
                    opened = p;
                    &opened
                }
                None => continue,
            }
        } else {
            pkt
        };
        let n = pkt.len();
        match pkt[0] {
            P2P_PUNCH => {
                // reply (at most every 200 ms)
                let reply = {
                    let mut peers = sh.peers.lock();
                    let p = peers.get_mut(&session).unwrap();
                    if p.last_reply.elapsed() > Duration::from_millis(200) {
                        p.last_reply = Instant::now();
                        true
                    } else {
                        false
                    }
                };
                if reply {
                    let mut r = vec![P2P_PUNCH];
                    put_u64(&mut r, session);
                    send_peer(&sh, from, relay, &r);
                }
            }
            P2P_KEYFRAME if role == PeerRole::Streamer => {
                sh.force_key.store(true, Ordering::SeqCst)
            }
            P2P_BYE => {
                if let Some(p) = sh.peers.lock().get_mut(&session) {
                    p.failed = true;
                }
            }
            P2P_VIDEO if role == PeerRole::Viewer && n > 18 => {
                let frame = get_u32(pkt, 9).unwrap();
                let idx = get_u16(pkt, 13).unwrap();
                let count = get_u16(pkt, 15).unwrap();
                let key = pkt[17] & VIDEO_FLAG_KEY != 0;
                let Some(view) = sh.views.lock().get(&peer_id).cloned() else {
                    continue;
                };
                view.bytes.fetch_add(n as u64, Ordering::Relaxed);
                let (done, need_key) = view.asm.lock().push(frame, idx, count, key, &pkt[18..]);
                if need_key {
                    view.want_key.store(true, Ordering::SeqCst);
                }
                for f in done {
                    let _ = view.dec_tx.send(f);
                }
            }
            P2P_AUDIO if role == PeerRole::Viewer && n > 11 => {
                let Some(view) = sh.views.lock().get(&peer_id).cloned() else {
                    continue;
                };
                let mut dec = view.audio_dec.lock();
                if let Some(d) = dec.as_mut() {
                    if let Ok(k) = d.decode_float(&pkt[11..], &mut pcm, false) {
                        let g = *sh.audio.stream_gain.read();
                        sh.audio.mixer.lock().push_stereo(
                            Source::Stream(peer_id),
                            &pcm[..k * 2],
                            g,
                        );
                    }
                }
            }
            _ => {}
        }
    }
}

// ------------------------------------------------------------------ frame assembly
#[derive(Default)]
struct Assembler {
    frames: BTreeMap<u32, Partial>,
    last: Option<u32>,
    need_key: bool,
    last_kf_req: Option<Instant>,
}

struct Partial {
    parts: Vec<Option<Vec<u8>>>,
    got: usize,
    key: bool,
    first: Instant,
}

impl Partial {
    fn complete(&self) -> bool {
        self.got == self.parts.len()
    }
    fn join(self) -> Vec<u8> {
        let mut v = Vec::with_capacity(self.parts.len() * P2P_MAX_PAYLOAD);
        for p in self.parts.into_iter().flatten() {
            v.extend_from_slice(&p);
        }
        v
    }
}

fn newer(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) > 0
}

impl Assembler {
    /// returns (complete frames in order, request a keyframe?)
    fn push(
        &mut self,
        frame: u32,
        idx: u16,
        count: u16,
        key: bool,
        data: &[u8],
    ) -> (Vec<Vec<u8>>, bool) {
        let mut out = vec![];
        if count == 0 || idx >= count || count > 4096 {
            return (out, false);
        }
        if let Some(l) = self.last {
            if !newer(frame, l) {
                return (out, false);
            }
        }
        let p = self.frames.entry(frame).or_insert_with(|| Partial {
            parts: vec![None; count as usize],
            got: 0,
            key,
            first: Instant::now(),
        });
        if p.parts.len() == count as usize && p.parts[idx as usize].is_none() {
            p.parts[idx as usize] = Some(data.to_vec());
            p.got += 1;
        }

        loop {
            // waiting for a keyframe (start or after loss)
            if self.need_key || self.last.is_none() {
                let k = self
                    .frames
                    .iter()
                    .find(|(_, p)| p.key && p.complete())
                    .map(|(f, _)| *f);
                match k {
                    Some(f) => {
                        let older: Vec<u32> = self
                            .frames
                            .keys()
                            .copied()
                            .filter(|x| !newer(*x, f) && *x != f)
                            .collect();
                        for o in older {
                            self.frames.remove(&o);
                        }
                        out.push(self.frames.remove(&f).unwrap().join());
                        self.last = Some(f);
                        self.need_key = false;
                        continue;
                    }
                    None => break,
                }
            }
            let next = self.last.unwrap().wrapping_add(1);
            match self.frames.get(&next) {
                Some(p) if p.complete() => {
                    out.push(self.frames.remove(&next).unwrap().join());
                    self.last = Some(next);
                }
                _ => break,
            }
        }

        // loss detection: next frame missing for too long
        if !self.need_key && self.last.is_some() {
            let stale = self
                .frames
                .values()
                .next()
                .map(|p| p.first.elapsed() > Duration::from_millis(150))
                .unwrap_or(false);
            if stale || self.frames.len() > 20 {
                self.need_key = true;
            }
        }
        if self.frames.len() > 60 {
            let first = *self.frames.keys().next().unwrap();
            self.frames.remove(&first);
        }
        let mut req = false;
        if self.need_key || self.last.is_none() {
            let due = self
                .last_kf_req
                .map(|t| t.elapsed() > Duration::from_millis(300))
                .unwrap_or(true);
            if due {
                self.last_kf_req = Some(Instant::now());
                req = true;
            }
        }
        (out, req)
    }
}

// ------------------------------------------------------------------ decoding
fn decode_loop(rx: Receiver<Vec<u8>>, view: Arc<View>, sh: Arc<Shared>) {
    let api = openh264::OpenH264API::from_source();
    let Ok(mut dec) =
        openh264::decoder::Decoder::with_api_config(api, openh264::decoder::DecoderConfig::new())
    else {
        return;
    };
    let mut seq = 0u64;
    while let Ok(mut data) = rx.recv() {
        // if we're behind, jump towards the newest frame that can still be decoded
        while let Ok(d) = rx.try_recv() {
            // P-frames can't be skipped; decode all of them but only draw the last
            if let Ok(Some(_)) = dec.decode(&data) {}
            data = d;
        }
        match dec.decode(&data) {
            Ok(Some(yuv)) => {
                let (w, h) = yuv.dimensions();
                let mut rgba = vec![0u8; w * h * 4];
                yuv.write_rgba8(&mut rgba);
                seq += 1;
                *view.frame.lock() = Some(VideoFrame { w, h, rgba, seq });
                (sh.wake)();
            }
            Ok(None) => {}
            Err(_) => view.want_key.store(true, Ordering::SeqCst),
        }
        if !sh
            .views
            .lock()
            .get(&view.streamer)
            .map(|v| Arc::ptr_eq(v, &view))
            .unwrap_or(false)
        {
            return;
        }
    }
}

// ------------------------------------------------------------------ capture + encoding
/// A grabbed picture, rows packed tight: RGBA, or BGRA straight from the GPU.
struct Frame {
    w: usize,
    h: usize,
    px: Vec<u8>,
    bgra: bool,
}

#[cfg(not(target_os = "android"))]
enum Grabber {
    /// Windows: the GPU's copy of the screen (DXGI desktop duplication): fast,
    /// and it also sees games in fullscreen
    #[cfg(windows)]
    Gpu(dup::Dup),
    Monitor(xcap::Monitor),
    Window(xcap::Window),
}

/// Phones don't share their screen (yet): nothing to grab.
#[cfg(target_os = "android")]
enum Grabber {}

#[cfg(target_os = "android")]
impl Grabber {
    fn open(_src: CaptureSource) -> Result<Self, String> {
        Err("Screen sharing isn't available on phones".into())
    }
    fn grab(&mut self, _wait: Duration) -> Option<Frame> {
        match *self {}
    }
}

#[cfg(not(target_os = "android"))]
impl Grabber {
    fn open(src: CaptureSource) -> Result<Self, String> {
        match src {
            CaptureSource::Monitor(id) => {
                #[cfg(windows)]
                match dup::Dup::open(id) {
                    Ok(d) => return Ok(Grabber::Gpu(d)),
                    Err(e) => log::warn!("GPU screen capture unavailable ({e}), using GDI"),
                }
                xcap::Monitor::all()
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .find(|m| m.id() == id)
                    .map(Grabber::Monitor)
                    .ok_or_else(|| "Screen not found".into())
            }
            CaptureSource::Window(id) => xcap::Window::all()
                .map_err(|e| e.to_string())?
                .into_iter()
                .find(|w| w.id() == id)
                .map(Grabber::Window)
                .ok_or_else(|| "Window not found (closed?)".into()),
        }
    }

    /// The next picture; `wait` is how long the GPU path may wait for the screen to change.
    fn grab(&mut self, wait: Duration) -> Option<Frame> {
        let rgba = |img: image::RgbaImage| Frame {
            w: img.width() as usize,
            h: img.height() as usize,
            px: img.into_raw(),
            bgra: false,
        };
        match self {
            #[cfg(windows)]
            Grabber::Gpu(d) => match d.grab(wait) {
                Ok(f) => f,
                Err(e) => {
                    // the GPU path can't do this screen: carry on the old way
                    log::warn!("GPU screen capture: {e}; using GDI");
                    let id = d.monitor;
                    *self = xcap::Monitor::all()
                        .ok()?
                        .into_iter()
                        .find(|m| m.id() == id)
                        .map(Grabber::Monitor)?;
                    None
                }
            },
            Grabber::Monitor(m) => {
                let _ = wait;
                m.capture_image().ok().map(rgba)
            }
            Grabber::Window(w) => {
                if w.is_minimized() {
                    None
                } else {
                    w.capture_image().ok().map(rgba)
                }
            }
        }
    }
}

/// DXGI desktop duplication (win_dup.cpp).
#[cfg(windows)]
mod dup {
    use super::Frame;
    use std::ffi::c_void;
    use std::time::{Duration, Instant};

    extern "C" {
        fn s2m_dup_open(hmonitor: *mut c_void, err: *mut i32) -> *mut c_void;
        fn s2m_dup_grab(
            h: *mut c_void,
            dst: *mut u8,
            cap: usize,
            w: *mut u32,
            hgt: *mut u32,
            timeout_ms: u32,
        ) -> i32;
        fn s2m_dup_close(h: *mut c_void);
    }

    pub struct Dup {
        h: *mut c_void,
        pub monitor: u32,
        buf: Vec<u8>,
        size: (usize, usize),
        have: bool,
        last: Instant,
    }
    // only used from the capture thread that made it
    unsafe impl Send for Dup {}

    impl Dup {
        pub fn open(monitor: u32) -> Result<Self, String> {
            let mut err = 0;
            // xcap's monitor id is the HMONITOR
            let h = unsafe { s2m_dup_open(monitor as usize as *mut c_void, &mut err) };
            if h.is_null() {
                return Err(format!("error {err:#x}"));
            }
            Ok(Dup {
                h,
                monitor,
                buf: Vec::new(),
                size: (0, 0),
                have: false,
                last: Instant::now(),
            })
        }

        /// Ok(Some) a picture, Ok(None) nothing new yet, Err: use another way.
        pub fn grab(&mut self, wait: Duration) -> Result<Option<Frame>, String> {
            for _ in 0..3 {
                let (mut w, mut hgt) = (0u32, 0u32);
                let r = unsafe {
                    s2m_dup_grab(
                        self.h,
                        self.buf.as_mut_ptr(),
                        self.buf.len(),
                        &mut w,
                        &mut hgt,
                        wait.as_millis().min(1000) as u32,
                    )
                };
                match r {
                    1 => {
                        self.size = (w as usize, hgt as usize);
                        self.have = true;
                        self.last = Instant::now();
                        return Ok(Some(self.frame()));
                    }
                    0 => {
                        // the screen didn't change: send the same picture now and then,
                        // so someone who just started watching gets it
                        if self.have && self.last.elapsed() >= Duration::from_millis(250) {
                            self.last = Instant::now();
                            return Ok(Some(self.frame()));
                        }
                        return Ok(None);
                    }
                    -2 => {
                        self.buf.resize(w as usize * hgt as usize * 4, 0);
                        continue;
                    }
                    -3 => return Err("unsupported screen format (HDR?)".into()),
                    _ => {
                        // lost (mode change, UAC, another fullscreen app): open again
                        unsafe { s2m_dup_close(self.h) };
                        std::thread::sleep(Duration::from_millis(100));
                        let mut err = 0;
                        self.h =
                            unsafe { s2m_dup_open(self.monitor as usize as *mut c_void, &mut err) };
                        if self.h.is_null() {
                            return Err(format!("reopen failed {err:#x}"));
                        }
                        return Ok(None);
                    }
                }
            }
            Ok(None)
        }

        fn frame(&self) -> Frame {
            let (w, h) = self.size;
            Frame {
                w,
                h,
                px: self.buf[..w * h * 4].to_vec(),
                bgra: true,
            }
        }
    }

    impl Drop for Dup {
        fn drop(&mut self) {
            if !self.h.is_null() {
                unsafe { s2m_dup_close(self.h) };
            }
        }
    }
}

fn viewer_targets(sh: &Shared) -> Vec<(u64, SocketAddr, bool)> {
    sh.peers
        .lock()
        .iter()
        .filter(|(_, p)| p.role == PeerRole::Streamer && !p.failed)
        .filter_map(|(s, p)| p.addr.map(|a| (*s, a, p.relay)))
        .collect()
}

/// Grabbing and encoding run in two threads, so a slow grab doesn't eat into
/// the encoder's time (and the other way round).
fn capture_loop(sh: Arc<Shared>, stop: Arc<AtomicBool>, p: CaptureParams) {
    let fps = p.fps.clamp(1, 60);
    let (ftx, frx) = bounded::<Frame>(1);
    {
        let (sh, stop, source) = (sh.clone(), stop.clone(), p.source);
        std::thread::Builder::new()
            .name("s2m-grab".into())
            .spawn(move || grab_loop(sh, stop, source, fps, ftx))
            .ok();
    }
    let mut enc: Option<(openh264::encoder::Encoder, usize, usize)> = None;
    let mut yuv = Vec::new();
    let mut frame_no: u32 = 0;
    let mut last_key = Instant::now();
    let mut fps_count = 0u32;
    let mut fps_t = Instant::now();
    let mut pkt = Vec::with_capacity(P2P_MAX_PAYLOAD + 32);

    while !stop.load(Ordering::SeqCst) && sh.alive.load(Ordering::SeqCst) {
        if fps_t.elapsed() >= Duration::from_secs(1) {
            sh.fps_out.store(fps_count, Ordering::Relaxed);
            fps_count = 0;
            fps_t = Instant::now();
        }
        let img = match frx.recv_timeout(Duration::from_millis(300)) {
            Ok(f) => f,
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => continue,
            Err(_) => return, // the grabber stopped (error or end)
        };
        let targets = viewer_targets(&sh);
        if targets.is_empty() {
            continue;
        }
        let (sw, sh_) = (img.w, img.h);
        let th = p
            .target_height
            .map(|h| (h as usize).min(sh_))
            .unwrap_or(sh_);
        let tw = (sw * th / sh_) & !1;
        let th = th & !1;
        to_i420_scaled(&img.px, img.bgra, sw, sh_, tw, th, &mut yuv);
        drop(img);

        if enc
            .as_ref()
            .map(|(_, w, h)| (*w, *h) != (tw, th))
            .unwrap_or(true)
        {
            // games and video: the camera mode is much faster; the screen mode
            // keeps small text sharp for slow desktop/document shares
            let usage = if fps >= 30 {
                openh264::encoder::UsageType::CameraVideoRealTime
            } else {
                openh264::encoder::UsageType::ScreenContentRealTime
            };
            let cfg = openh264::encoder::EncoderConfig::new()
                .set_bitrate_bps(p.bitrate_kbps.clamp(200, 50_000) * 1000)
                .max_frame_rate(fps as f32)
                .usage_type(usage)
                .rate_control_mode(openh264::encoder::RateControlMode::Bitrate)
                .enable_skip_frame(false);
            match openh264::encoder::Encoder::with_api_config(
                openh264::OpenH264API::from_source(),
                cfg,
            ) {
                Ok(e) => enc = Some((e, tw, th)),
                Err(e) => {
                    let _ = sh
                        .events
                        .send(StreamEvent::CaptureError(format!("Encoder H.264: {e}")));
                    (sh.wake)();
                    return;
                }
            }
            sh.force_key.store(true, Ordering::SeqCst);
        }
        let (e, _, _) = enc.as_mut().unwrap();
        if sh.force_key.swap(false, Ordering::SeqCst) || last_key.elapsed() > Duration::from_secs(4)
        {
            e.force_intra_frame();
            last_key = Instant::now();
        }
        let buf = YUVBuffer::from_vec(std::mem::take(&mut yuv), tw, th); // yuv is reallocated on the next frame
        let (bits, key) = match e.encode(&buf) {
            Ok(bs) => {
                let key = matches!(
                    bs.frame_type(),
                    openh264::encoder::FrameType::IDR | openh264::encoder::FrameType::I
                );
                (bs.to_vec(), key)
            }
            Err(_) => continue,
        };
        if bits.is_empty() {
            continue;
        }
        frame_no = frame_no.wrapping_add(1);
        fps_count += 1;
        let count = bits.len().div_ceil(P2P_MAX_PAYLOAD) as u16;
        for (i, chunk) in bits.chunks(P2P_MAX_PAYLOAD).enumerate() {
            for (session, addr, relay) in &targets {
                pkt.clear();
                pkt.push(P2P_VIDEO);
                put_u64(&mut pkt, *session);
                pkt.extend_from_slice(&frame_no.to_le_bytes());
                pkt.extend_from_slice(&(i as u16).to_le_bytes());
                pkt.extend_from_slice(&count.to_le_bytes());
                pkt.push(if key { VIDEO_FLAG_KEY } else { 0 });
                pkt.extend_from_slice(chunk);
                send_peer(&sh, *addr, *relay, &pkt);
            }
            // light pacing on large keyframes
            if i % 48 == 47 {
                std::thread::sleep(Duration::from_micros(800));
            }
        }
    }
}

/// Grabs at the live's frame rate (slowly while nobody watches: only my preview)
/// and hands the newest picture to the encoder.
fn grab_loop(
    sh: Arc<Shared>,
    stop: Arc<AtomicBool>,
    source: CaptureSource,
    fps: u32,
    tx: Sender<Frame>,
) {
    let mut grabber = match Grabber::open(source) {
        Ok(g) => g,
        Err(e) => {
            let _ = sh.events.send(StreamEvent::CaptureError(e));
            (sh.wake)();
            return;
        }
    };
    let interval = Duration::from_secs_f64(1.0 / fps as f64);
    let mut next = Instant::now();
    let mut last_preview = Instant::now() - Duration::from_secs(1);
    let mut preview_seq = 0u64;
    while !stop.load(Ordering::SeqCst) && sh.alive.load(Ordering::SeqCst) {
        let watched = !viewer_targets(&sh).is_empty();
        let iv = if watched {
            interval
        } else {
            Duration::from_millis(150)
        };
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        }
        next += iv;
        if Instant::now() > next + iv * 3 {
            next = Instant::now() + iv; // far behind: don't pile up
        }
        let Some(f) = grabber.grab(iv) else { continue };
        if f.w < 16 || f.h < 16 {
            continue;
        }
        if last_preview.elapsed() >= Duration::from_millis(33) {
            last_preview = Instant::now();
            preview_seq += 1;
            *sh.preview.lock() = Some(small_copy(&f, preview_seq));
            if !watched {
                (sh.wake)();
            }
        }
        if watched {
            // the encoder still busy with the last one: this one is skipped
            let _ = tx.try_send(f);
        }
    }
}

/// A copy at most 540 pixels high, for the preview (nearest pixel; cheap).
fn small_copy(f: &Frame, seq: u64) -> VideoFrame {
    let (src, sw, sh) = (&f.px, f.w, f.h);
    let (ri, bi) = if f.bgra { (2, 0) } else { (0, 2) };
    let h = sh.min(540);
    let w = (sw * h / sh).max(1);
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let sy = y * sh / h;
        let row = &src[sy * sw * 4..(sy + 1) * sw * 4];
        let out = &mut rgba[y * w * 4..(y + 1) * w * 4];
        for x in 0..w {
            let o = (x * sw / w) * 4;
            out[x * 4] = row[o + ri];
            out[x * 4 + 1] = row[o + 1];
            out[x * 4 + 2] = row[o + bi];
            out[x * 4 + 3] = 255;
        }
    }
    VideoFrame { w, h, rgba, seq }
}

pub fn rgba_to_i420_scaled(
    src: &[u8],
    sw: usize,
    sh: usize,
    dw: usize,
    dh: usize,
    out: &mut Vec<u8>,
) {
    to_i420_scaled(src, false, sw, sh, dw, dh, out)
}

/// RGBA or BGRA to I420, scaled (nearest for Y, 2×2 average for colour).
pub fn to_i420_scaled(
    src: &[u8],
    bgra: bool,
    sw: usize,
    sh: usize,
    dw: usize,
    dh: usize,
    out: &mut Vec<u8>,
) {
    if bgra {
        i420::<2, 0>(src, sw, sh, dw, dh, out)
    } else {
        i420::<0, 2>(src, sw, sh, dw, dh, out)
    }
}

fn i420<const R: usize, const B: usize>(
    src: &[u8],
    sw: usize,
    sh: usize,
    dw: usize,
    dh: usize,
    out: &mut Vec<u8>,
) {
    let ysz = dw * dh;
    out.resize(ysz + ysz / 2, 0);
    let (yp, uv) = out.split_at_mut(ysz);
    let (up, vp) = uv.split_at_mut(ysz / 4);
    let xs: Vec<usize> = (0..dw).map(|x| (x * sw / dw).min(sw - 1) * 4).collect();
    for y in 0..dh {
        let sy = (y * sh / dh).min(sh - 1);
        let row = &src[sy * sw * 4..(sy + 1) * sw * 4];
        let yrow = &mut yp[y * dw..(y + 1) * dw];
        for x in 0..dw {
            let o = xs[x];
            let (r, g, b) = (row[o + R] as i32, row[o + 1] as i32, row[o + B] as i32);
            yrow[x] = (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8;
        }
    }
    let cw = dw / 2;
    for cy in 0..dh / 2 {
        let sy0 = ((cy * 2) * sh / dh).min(sh - 1);
        let sy1 = ((cy * 2 + 1) * sh / dh).min(sh - 1);
        let r0 = &src[sy0 * sw * 4..(sy0 + 1) * sw * 4];
        let r1 = &src[sy1 * sw * 4..(sy1 + 1) * sw * 4];
        for cx in 0..cw {
            let (o0, o1) = (xs[cx * 2], xs[cx * 2 + 1]);
            let r =
                (r0[o0 + R] as i32 + r0[o1 + R] as i32 + r1[o0 + R] as i32 + r1[o1 + R] as i32) / 4;
            let g =
                (r0[o0 + 1] as i32 + r0[o1 + 1] as i32 + r1[o0 + 1] as i32 + r1[o1 + 1] as i32) / 4;
            let b =
                (r0[o0 + B] as i32 + r0[o1 + B] as i32 + r1[o0 + B] as i32 + r1[o1 + B] as i32) / 4;
            up[cy * cw + cx] = (((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128) as u8;
            vp[cy * cw + cx] = (((112 * r - 94 * g - 18 * b + 128) >> 8) + 128) as u8;
        }
    }
}

fn audio_capture_loop(sh: Arc<Shared>, stop: Arc<AtomicBool>, kbps: u32) {
    let (tx, rx) = bounded::<Vec<f32>>(64);
    let stream = match crate::audio::build_loopback(tx) {
        Ok(s) => s,
        Err(e) => {
            let _ = sh
                .events
                .send(StreamEvent::CaptureError(format!("System audio: {e}")));
            (sh.wake)();
            return;
        }
    };
    stream.play();
    let Ok(mut enc) = opus::Encoder::new(RATE, opus::Channels::Stereo, opus::Application::Audio)
    else {
        return;
    };
    let _ = enc.set_bitrate(opus::Bitrate::Bits((kbps.clamp(32, 320) * 1000) as i32));
    let mut acc: Vec<f32> = Vec::with_capacity(8192);
    let mut out = [0u8; 4000];
    let mut seq: u16 = 0;
    let mut pkt = Vec::with_capacity(4100);
    while !stop.load(Ordering::SeqCst) && sh.alive.load(Ordering::SeqCst) {
        let Ok(chunk) = rx.recv_timeout(Duration::from_millis(200)) else {
            continue;
        };
        acc.extend_from_slice(&chunk);
        while acc.len() >= 960 * 2 {
            let frame: Vec<f32> = acc.drain(..960 * 2).collect();
            let targets = viewer_targets(&sh);
            if targets.is_empty() {
                continue;
            }
            if let Ok(n) = enc.encode_float(&frame, &mut out) {
                seq = seq.wrapping_add(1);
                for (session, addr, relay) in &targets {
                    pkt.clear();
                    pkt.push(P2P_AUDIO);
                    put_u64(&mut pkt, *session);
                    pkt.extend_from_slice(&seq.to_le_bytes());
                    pkt.extend_from_slice(&out[..n]);
                    send_peer(&sh, *addr, *relay, &pkt);
                }
            }
        }
    }
}

// ------------------------------------------------------------------ sources (picker)
pub struct SourceInfo {
    pub source: CaptureSource,
    pub title: String,
    pub subtitle: String,
    pub width: u32,
    pub height: u32,
    pub thumb: Option<(usize, usize, Vec<u8>)>,
}

fn thumb(img: &image::RgbaImage) -> (usize, usize, Vec<u8>) {
    let w = 320u32;
    let h = ((img.height() as u64 * w as u64 / img.width().max(1) as u64) as u32).clamp(1, 240);
    let t = image::imageops::thumbnail(img, w, h);
    (t.width() as usize, t.height() as usize, t.into_raw())
}

/// Lists screens and windows in the background (thumbnails take a while).
pub fn enumerate_sources(tx: Sender<SourceInfo>, wake: impl Fn() + Send + 'static) {
    std::thread::Builder::new()
        .name("s2m-sources".into())
        .spawn(move || {
            #[cfg(not(target_os = "android"))]
            if let Ok(ms) = xcap::Monitor::all() {
                for (i, m) in ms.into_iter().enumerate() {
                    let t = m.capture_image().ok().map(|i| thumb(&i));
                    let _ = tx.send(SourceInfo {
                        source: CaptureSource::Monitor(m.id()),
                        title: format!(
                            "Screen {}{}",
                            i + 1,
                            if m.is_primary() { " (primary)" } else { "" }
                        ),
                        subtitle: format!("{}×{}", m.width(), m.height()),
                        width: m.width(),
                        height: m.height(),
                        thumb: t,
                    });
                    wake();
                }
            }
            #[cfg(not(target_os = "android"))]
            if let Ok(ws) = xcap::Window::all() {
                for w in ws {
                    if w.title() == "SPEAK2MUCH"
                        || w.is_minimized()
                        || w.title().trim().is_empty()
                        || w.width() < 200
                        || w.height() < 120
                        || matches!(
                            w.title(),
                            "Program Manager"
                                | "Windows Input Experience"
                                // localised title of the same system window (Portuguese Windows)
                                | "Experiência de Entrada do Windows"
                        )
                    {
                        continue;
                    }
                    let t = w.capture_image().ok().map(|i| thumb(&i));
                    let _ = tx.send(SourceInfo {
                        source: CaptureSource::Window(w.id()),
                        title: w.title().to_string(),
                        subtitle: w.app_name().to_string(),
                        width: w.width(),
                        height: w.height(),
                        thumb: t,
                    });
                    wake();
                }
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bgra_converts_like_rgba() {
        let (w, h) = (64usize, 32usize);
        let rgba: Vec<u8> = (0..w * h * 4).map(|i| (i * 37 % 251) as u8).collect();
        let mut bgra = rgba.clone();
        for p in bgra.chunks_mut(4) {
            p.swap(0, 2);
        }
        let (mut a, mut b) = (Vec::new(), Vec::new());
        to_i420_scaled(&rgba, false, w, h, 48, 24, &mut a);
        to_i420_scaled(&bgra, true, w, h, 48, 24, &mut b);
        assert_eq!(a, b);
        let f = Frame {
            w,
            h,
            px: bgra,
            bgra: true,
        };
        let p = small_copy(&f, 1);
        assert_eq!(&p.rgba[..3], &rgba[..3]);
    }
    #[test]
    fn assembler_orders_and_detects_loss() {
        let mut a = Assembler::default();
        // frame 1 (key) in 2 parts, arriving out of order
        assert!(a.push(1, 1, 2, true, b"B").0.is_empty());
        let (out, _) = a.push(1, 0, 2, true, b"A");
        assert_eq!(out, vec![b"AB".to_vec()]);
        // frame 3 arrives before 2
        assert!(a.push(3, 0, 1, false, b"C").0.is_empty());
        let (out, _) = a.push(2, 0, 1, false, b"D");
        assert_eq!(out, vec![b"D".to_vec(), b"C".to_vec()]);
        // a non-key frame before the first key frame is ignored by a fresh assembler
        let mut b = Assembler::default();
        let (out, req) = b.push(5, 0, 1, false, b"X");
        assert!(out.is_empty() && req);
    }

    #[test]
    fn i420_sizes() {
        let src = vec![255u8; 100 * 50 * 4];
        let mut out = vec![];
        rgba_to_i420_scaled(&src, 100, 50, 64, 32, &mut out);
        assert_eq!(out.len(), 64 * 32 * 3 / 2);
        assert!(out[0] > 230); // branco → Y alto
    }

    #[test]
    fn h264_roundtrip() {
        let (w, h) = (320usize, 180usize);
        let mut src = vec![0u8; w * h * 4];
        for (i, p) in src.chunks_mut(4).enumerate() {
            p[0] = (i % 256) as u8;
            p[1] = 128;
            p[2] = 64;
            p[3] = 255;
        }
        let mut yuv = vec![];
        rgba_to_i420_scaled(&src, w, h, w, h, &mut yuv);
        let cfg = openh264::encoder::EncoderConfig::new()
            .set_bitrate_bps(1_000_000)
            .usage_type(openh264::encoder::UsageType::ScreenContentRealTime)
            .rate_control_mode(openh264::encoder::RateControlMode::Bitrate);
        let mut e =
            openh264::encoder::Encoder::with_api_config(openh264::OpenH264API::from_source(), cfg)
                .unwrap();
        let bits = e.encode(&YUVBuffer::from_vec(yuv, w, h)).unwrap().to_vec();
        // fragment + reassemble
        let mut a = Assembler::default();
        let count = bits.len().div_ceil(P2P_MAX_PAYLOAD) as u16;
        let mut got = vec![];
        for (i, c) in bits.chunks(P2P_MAX_PAYLOAD).enumerate().rev() {
            got.extend(a.push(1, i as u16, count, true, c).0);
        }
        assert_eq!(got.len(), 1);
        let mut d = openh264::decoder::Decoder::with_api_config(
            openh264::OpenH264API::from_source(),
            openh264::decoder::DecoderConfig::new(),
        )
        .unwrap();
        let f = d.decode(&got[0]).unwrap().expect("frame");
        assert_eq!(f.dimensions(), (w, h));
    }

    #[test]
    fn p2p_punch_localhost() {
        use crate::audio::{AudioCfg, AudioEngine};
        let fake_server = UdpSocket::bind("127.0.0.1:0").unwrap();
        let srv = fake_server.local_addr().unwrap();
        let cfg = AudioCfg {
            ptt: false,
            vad: true,
            vad_auto: true,
            vad_threshold_db: -40.0,
            output_volume: 1.0,
            input_gain: 1.0,
            noise_reduction: 0,
            agc: false,
            echo_cancel: false,
            voice_kbps: 32,
            fx_volume: 0.0,
        };
        let (ta, ra) = unbounded();
        let (tb, rb) = unbounded();
        let a = P2p::start(
            srv,
            1,
            true,
            AudioEngine::new(cfg.clone()).shared.clone(),
            ta,
            || {},
        )
        .unwrap();
        let b = P2p::start(
            srv,
            2,
            true,
            AudioEngine::new(cfg).shared.clone(),
            tb,
            || {},
        )
        .unwrap();
        // the server got both P2P hellos
        let mut buf = [0u8; 64];
        fake_server
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        assert_eq!(fake_server.recv_from(&mut buf).unwrap().0, 9);
        // invalid "public" candidate + correct LAN candidate
        let bogus: SocketAddr = "127.0.0.1:9".parse().unwrap();
        let key = [7u8; 32];
        a.add_peer(
            20,
            777,
            PeerRole::Streamer,
            Some(bogus),
            b.local_addrs.clone(),
            key,
        );
        b.add_peer(
            10,
            777,
            PeerRole::Viewer,
            Some(bogus),
            a.local_addrs.clone(),
            key,
        );
        let ok_a = matches!(
            ra.recv_timeout(Duration::from_secs(3)),
            Ok(StreamEvent::PeerConnected { peer: 20, .. })
        );
        let ok_b = matches!(
            rb.recv_timeout(Duration::from_secs(3)),
            Ok(StreamEvent::PeerConnected { peer: 10, .. })
        );
        assert!(ok_a && ok_b);
        assert_eq!(a.viewer_count(), 1);
        assert!(b.view(10).unwrap().connected.load(Ordering::SeqCst));
    }
}
