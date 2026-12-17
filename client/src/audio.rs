//! Audio engine: capture → (gain, RNNoise, AGC, gate) → VAD/PTT → Opus → UDP
//! and UDP receive → Opus → per-user jitter buffer → stereo mix → output.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SizedSample};
use crossbeam_channel::{bounded, Receiver, Sender};
use parking_lot::{Mutex, RwLock};
use s2m_proto::*;
use std::collections::{HashMap, VecDeque};
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const RATE: u32 = 48_000;
const FRAME_10MS: usize = 480;
const FRAME_20MS: usize = 960;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Source {
    Voice(u32),
    Stream(u32),
    Fx,
    Loopback,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioCfg {
    pub ptt: bool,
    pub vad: bool,
    pub vad_auto: bool,
    pub vad_threshold_db: f32,
    pub output_volume: f32,
    pub input_gain: f32,
    pub noise_reduction: u8,
    pub agc: bool,
    pub echo_cancel: bool,
    pub voice_kbps: u32,
    pub fx_volume: f32,
}

impl From<&crate::config::Settings> for AudioCfg {
    fn from(s: &crate::config::Settings) -> Self {
        Self {
            ptt: s.ptt,
            vad: s.vad,
            vad_auto: s.vad_auto,
            vad_threshold_db: s.vad_threshold_db,
            output_volume: s.output_volume,
            input_gain: s.input_gain,
            noise_reduction: s.noise_reduction,
            agc: s.agc,
            echo_cancel: s.echo_cancel,
            voice_kbps: s.voice_kbps,
            fx_volume: s.sound_volume,
        }
    }
}

struct SourceBuf {
    buf: VecDeque<f32>, // interleaved stereo
    playing: bool,
    gain: f32,
}

#[derive(Default)]
pub struct Mixer {
    sources: HashMap<Source, SourceBuf>,
}

impl Mixer {
    fn prebuffer(src: Source) -> usize {
        match src {
            Source::Voice(_) => FRAME_20MS * 2 * 3, // 60 ms
            Source::Stream(_) => FRAME_20MS * 2 * 5,
            _ => 0,
        }
    }
    fn max_len(src: Source) -> usize {
        match src {
            Source::Voice(_) => FRAME_20MS * 2 * 15, // 300 ms
            Source::Stream(_) => FRAME_20MS * 2 * 25,
            _ => RATE as usize * 2 * 5,
        }
    }
    pub fn push_mono(&mut self, src: Source, pcm: &[f32], gain: f32) {
        let e = self.sources.entry(src).or_insert_with(|| SourceBuf {
            buf: VecDeque::new(),
            playing: false,
            gain,
        });
        e.gain = gain;
        for &s in pcm {
            e.buf.push_back(s);
            e.buf.push_back(s);
        }
        Self::trim(src, e);
    }
    pub fn push_stereo(&mut self, src: Source, pcm: &[f32], gain: f32) {
        let e = self.sources.entry(src).or_insert_with(|| SourceBuf {
            buf: VecDeque::new(),
            playing: false,
            gain,
        });
        e.gain = gain;
        e.buf.extend(pcm.iter().copied());
        Self::trim(src, e);
    }
    fn trim(src: Source, e: &mut SourceBuf) {
        let max = Self::max_len(src);
        if e.buf.len() > max {
            // latency growing: drop down to the prebuffer
            let keep = Self::prebuffer(src).max(FRAME_20MS * 2) * 2;
            let drop = e.buf.len() - keep.min(e.buf.len());
            e.buf.drain(..drop & !1);
        }
        if !e.playing && e.buf.len() >= Self::prebuffer(src) {
            e.playing = true;
        }
    }
    pub fn clear(&mut self, src: Source) {
        self.sources.remove(&src);
    }
    fn next_frame(&mut self) -> (f32, f32) {
        let (mut l, mut r) = (0.0, 0.0);
        for (src, s) in self.sources.iter_mut() {
            if !s.playing {
                continue;
            }
            match (s.buf.pop_front(), s.buf.pop_front()) {
                (Some(a), Some(b)) => {
                    l += a * s.gain;
                    r += b * s.gain;
                }
                _ => {
                    // underrun: prebuffer again
                    s.playing = Self::prebuffer(*src) == 0 && !s.buf.is_empty();
                }
            }
        }
        (l, r)
    }
}

struct VoiceNet {
    sock: Arc<UdpSocket>,
    server: SocketAddr,
    token: u64,
}

pub struct AudioShared {
    /// my own sounds for events (48 kHz mono), by Tone::key()
    pub custom: Mutex<std::collections::HashMap<&'static str, Vec<f32>>>,
    /// what goes to the speakers (48 kHz mono), for the echo canceller
    pub render_ref: Mutex<VecDeque<f32>>,
    /// voice encryption key from the server (None until it arrives)
    pub voice_key: Mutex<Option<[u8; 32]>>,
    /// counter for my voice packets
    pub voice_ctr: AtomicU64,
    pub cfg: RwLock<AudioCfg>,
    pub connected: AtomicBool,
    pub mic_muted: AtomicBool,
    pub speaker_muted: AtomicBool,
    pub ptt_down: AtomicBool,
    pub push_to_mute: AtomicBool,
    pub loopback: AtomicBool,
    level_db: AtomicU32,
    pub self_talking: AtomicBool,
    /// incoming voice packets received / missing (for the loss % sent to the server)
    pub rx_packets: AtomicU64,
    pub rx_lost: AtomicU64,
    pub talking: Mutex<HashMap<u32, Instant>>,
    pub user_gain: RwLock<HashMap<u32, f32>>,
    pub stream_gain: RwLock<f32>,
    pub mixer: Mutex<Mixer>,
    net: Mutex<Option<VoiceNet>>,
    seq: AtomicU16,
    pub input_error: Mutex<Option<String>>,
    pub output_error: Mutex<Option<String>>,
    repaint: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    /// a device went away (unplugged): reopen
    pub stream_lost: AtomicBool,
}

impl AudioShared {
    pub fn level_db(&self) -> f32 {
        f32::from_bits(self.level_db.load(Ordering::Relaxed))
    }
    pub fn is_talking(&self, id: u32) -> bool {
        self.talking
            .lock()
            .get(&id)
            .map(|t| t.elapsed() < Duration::from_millis(250))
            .unwrap_or(false)
    }
}

pub struct AudioEngine {
    pub shared: Arc<AudioShared>,
    input: Option<cpal::Stream>,
    output: Option<cpal::Stream>,
    proc_tx: Option<Sender<Vec<f32>>>,
    /// devices asked for (None = follow the system default)
    wanted: (Option<String>, Option<String>),
    /// devices actually opened
    opened: (Option<String>, Option<String>),
    last_watch: Option<std::time::Instant>,
}

pub fn list_devices() -> (Vec<String>, Vec<String>) {
    let host = cpal::default_host();
    let ins = host
        .input_devices()
        .map(|d| d.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default();
    let outs = host
        .output_devices()
        .map(|d| d.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default();
    (ins, outs)
}

pub fn default_device_names() -> (String, String) {
    let host = cpal::default_host();
    (
        host.default_input_device()
            .and_then(|d| d.name().ok())
            .unwrap_or_default(),
        host.default_output_device()
            .and_then(|d| d.name().ok())
            .unwrap_or_default(),
    )
}

impl AudioEngine {
    pub fn new(cfg: AudioCfg) -> Self {
        let shared = Arc::new(AudioShared {
            cfg: RwLock::new(cfg),
            connected: AtomicBool::new(false),
            mic_muted: AtomicBool::new(false),
            speaker_muted: AtomicBool::new(false),
            ptt_down: AtomicBool::new(false),
            push_to_mute: AtomicBool::new(false),
            loopback: AtomicBool::new(false),
            level_db: AtomicU32::new((-90f32).to_bits()),
            self_talking: AtomicBool::new(false),
            rx_packets: AtomicU64::new(0),
            rx_lost: AtomicU64::new(0),
            talking: Mutex::new(HashMap::new()),
            user_gain: RwLock::new(HashMap::new()),
            stream_gain: RwLock::new(1.0),
            mixer: Mutex::new(Mixer::default()),
            net: Mutex::new(None),
            seq: AtomicU16::new(0),
            voice_key: Mutex::new(None),
            custom: Mutex::new(Default::default()),
            render_ref: Mutex::new(VecDeque::with_capacity(48_000)),
            voice_ctr: AtomicU64::new(0),
            input_error: Mutex::new(None),
            output_error: Mutex::new(None),
            repaint: Mutex::new(None),
            stream_lost: AtomicBool::new(false),
        });
        Self {
            shared,
            input: None,
            output: None,
            proc_tx: None,
            wanted: (None, None),
            opened: (None, None),
            last_watch: None,
        }
    }

    pub fn set_repaint(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.shared.repaint.lock() = Some(Box::new(f));
    }

    /// (Re)opens the devices.
    pub fn start(&mut self, input_dev: Option<&str>, output_dev: Option<&str>) {
        self.input = None;
        self.output = None;
        self.proc_tx = None;
        self.wanted = (input_dev.map(str::to_owned), output_dev.map(str::to_owned));
        self.opened = (None, None);
        self.shared.stream_lost.store(false, Ordering::Relaxed);
        self.last_watch = Some(std::time::Instant::now());
        let host = cpal::default_host();

        // ---------- output
        let out = match output_dev {
            Some(n) => host
                .output_devices()
                .ok()
                .and_then(|mut d| d.find(|d| d.name().ok().as_deref() == Some(n))),
            None => None,
        }
        .or_else(|| host.default_output_device());
        *self.shared.output_error.lock() = None;
        // what we tried, even if it failed: so a broken device isn't retried
        // every second, only when something changes
        self.opened.1 = out.as_ref().and_then(|d| d.name().ok());
        match out.map(|d| build_output(&d, self.shared.clone())) {
            Some(Ok(s)) => {
                let _ = s.play();
                self.output = Some(s);
            }
            Some(Err(e)) => *self.shared.output_error.lock() = Some(e),
            None => *self.shared.output_error.lock() = Some("No output device".into()),
        }

        // ---------- processing + input
        let (tx, rx) = bounded::<Vec<f32>>(64);
        let sh = self.shared.clone();
        std::thread::Builder::new()
            .name("s2m-voice-proc".into())
            .spawn(move || process_thread(rx, sh))
            .ok();
        let inp = match input_dev {
            Some(n) => host
                .input_devices()
                .ok()
                .and_then(|mut d| d.find(|d| d.name().ok().as_deref() == Some(n))),
            None => None,
        }
        .or_else(|| host.default_input_device());
        *self.shared.input_error.lock() = None;
        self.opened.0 = inp.as_ref().and_then(|d| d.name().ok());
        let lost = self.shared.clone();
        match inp.map(|d| build_input(&d, tx.clone(), lost)) {
            Some(Ok(s)) => {
                let _ = s.play();
                self.input = Some(s);
            }
            Some(Err(e)) => *self.shared.input_error.lock() = Some(e),
            None => *self.shared.input_error.lock() = Some("No microphone".into()),
        }
        self.proc_tx = Some(tx);
    }

    /// Call often (it only looks every ~1.5 s). Reopens the devices when one was
    /// unplugged, when the system default changed (and we follow it), or when the
    /// chosen device came back. Returns true when it reopened them.
    pub fn watch(&mut self) -> bool {
        let now = std::time::Instant::now();
        if self
            .last_watch
            .is_some_and(|t| now.duration_since(t).as_millis() < 1500)
        {
            return false;
        }
        self.last_watch = Some(now);
        let why = self.needs_restart();
        if let Some(why) = why {
            log::info!("audio devices changed ({why}): reopening");
            let w = self.wanted.clone();
            self.start(w.0.as_deref(), w.1.as_deref());
            if let Some(f) = self.shared.repaint.lock().as_ref() {
                f();
            }
            return true;
        }
        false
    }

    fn needs_restart(&self) -> Option<&'static str> {
        if self.shared.stream_lost.load(Ordering::Relaxed) {
            return Some("device lost");
        }
        let host = cpal::default_host();
        let wants_list = (self.wanted.0.is_some() && self.opened.0 != self.wanted.0)
            || (self.wanted.1.is_some() && self.opened.1 != self.wanted.1);
        if wants_list {
            // the chosen device was missing and we fell back: is it back?
            let (ins, outs) = list_devices();
            if self
                .wanted
                .0
                .as_ref()
                .is_some_and(|n| self.opened.0.as_ref() != Some(n) && ins.contains(n))
                || self
                    .wanted
                    .1
                    .as_ref()
                    .is_some_and(|n| self.opened.1.as_ref() != Some(n) && outs.contains(n))
            {
                return Some("chosen device is back");
            }
        }
        // following the default (or fell back to it): did it change?
        let follows_in = self.wanted.0.is_none() || self.opened.0 != self.wanted.0;
        let follows_out = self.wanted.1.is_none() || self.opened.1 != self.wanted.1;
        if follows_out {
            let d = host.default_output_device().and_then(|d| d.name().ok());
            if d.is_some() && d != self.opened.1 {
                return Some("default output changed");
            }
        }
        if follows_in {
            let d = host.default_input_device().and_then(|d| d.name().ok());
            if d.is_some() && d != self.opened.0 {
                return Some("default input changed");
            }
        }
        None
    }

    /// Attaches voice to the server (after Welcome).
    pub fn attach(&self, server: SocketAddr, token: u64) -> std::io::Result<()> {
        let sock = Arc::new(crate::net::bind_udp(server)?);
        let mut hello = vec![UDP_VOICE_HELLO];
        put_u64(&mut hello, token);
        sock.send_to(&hello, server)?;
        *self.shared.net.lock() = Some(VoiceNet {
            sock: sock.clone(),
            server,
            token,
        });
        self.shared.connected.store(true, Ordering::SeqCst);
        let sh = self.shared.clone();
        std::thread::Builder::new()
            .name("s2m-voice-rx".into())
            .spawn(move || recv_thread(sock, sh, server, token))?;
        Ok(())
    }

    pub fn detach(&self) {
        self.shared.connected.store(false, Ordering::SeqCst);
        *self.shared.net.lock() = None;
        let mut m = self.shared.mixer.lock();
        m.sources
            .retain(|k, _| matches!(k, Source::Fx | Source::Loopback));
        self.shared.talking.lock().clear();
    }

    pub fn set_cfg(&self, cfg: AudioCfg) {
        *self.shared.cfg.write() = cfg;
    }

    // ------------------------------------------------ notification sounds
    pub fn play_tone(&self, kind: Tone) {
        let vol = self.shared.cfg.read().fx_volume;
        if vol <= 0.0 {
            return;
        }
        if let Some(pcm) = self.shared.custom.lock().get(kind.key()) {
            self.shared.mixer.lock().push_mono(Source::Fx, pcm, vol);
            return;
        }
        let notes: &[(f32, f32)] = match kind {
            Tone::Join => &[(660.0, 0.07), (880.0, 0.09)],
            Tone::Leave => &[(880.0, 0.07), (587.0, 0.09)],
            Tone::Message => &[(1046.0, 0.06)],
            Tone::Poke => &[
                (988.0, 0.08),
                (0.0, 0.04),
                (988.0, 0.08),
                (0.0, 0.04),
                (1318.0, 0.12),
            ],
            Tone::Connected => &[(523.0, 0.07), (659.0, 0.07), (784.0, 0.12)],
            // a soft rising chime
            Tone::Viewer => &[(659.0, 0.06), (880.0, 0.06), (1175.0, 0.14)],
            Tone::Mention => &[(988.0, 0.07), (1319.0, 0.12)],
            Tone::Disconnected => &[(784.0, 0.07), (523.0, 0.14)],
            Tone::MicOn => &[(740.0, 0.05)],
            Tone::MicOff => &[(440.0, 0.05)],
            // a bright "on air" fanfare, and its fall
            Tone::LiveOn => &[(523.0, 0.06), (784.0, 0.06), (1046.0, 0.06), (1568.0, 0.18)],
            Tone::LiveOff => &[(1046.0, 0.06), (784.0, 0.06), (523.0, 0.14)],
        };
        let mut pcm = Vec::new();
        for &(f, d) in notes {
            let n = (d * RATE as f32) as usize;
            for i in 0..n {
                let t = i as f32 / RATE as f32;
                let env = (1.0 - i as f32 / n as f32).powf(1.5) * (i as f32 / 200.0).min(1.0);
                let s = if f > 0.0 {
                    (t * f * std::f32::consts::TAU).sin() * 0.25 * env
                } else {
                    0.0
                };
                pcm.push(s);
            }
        }
        self.shared.mixer.lock().push_mono(Source::Fx, &pcm, vol);
    }
}

impl AudioEngine {
    /// Use a WAV file for this event (None = back to the built-in sound).
    pub fn set_custom_sound(&self, kind: Tone, path: Option<&str>) -> Result<(), String> {
        let mut map = self.shared.custom.lock();
        match path {
            None => {
                map.remove(kind.key());
                Ok(())
            }
            Some(p) => {
                let pcm = load_wav(p)?;
                map.insert(kind.key(), pcm);
                Ok(())
            }
        }
    }
}

/// A WAV file as 48 kHz mono, at most 4 seconds.
pub fn load_wav(path: &str) -> Result<Vec<f32>, String> {
    let mut r = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = r.spec();
    let ch = spec.channels.max(1) as usize;
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().filter_map(Result::ok).collect(),
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample.max(1) - 1)) as f32;
            r.samples::<i32>()
                .filter_map(Result::ok)
                .map(|v| v as f32 * scale)
                .collect()
        }
    };
    let mono: Vec<f32> = raw
        .chunks(ch)
        .map(|f| f.iter().sum::<f32>() / f.len() as f32)
        .collect();
    if mono.is_empty() {
        return Err("empty sound".into());
    }
    let step = spec.sample_rate as f64 / RATE as f64;
    let n = ((mono.len() as f64 / step) as usize).min(RATE as usize * 4);
    let out = (0..n)
        .map(|i| {
            let x = i as f64 * step;
            let a = x as usize;
            let t = (x - a as f64) as f32;
            let s0 = mono[a.min(mono.len() - 1)];
            let s1 = mono[(a + 1).min(mono.len() - 1)];
            (s0 + (s1 - s0) * t).clamp(-1.0, 1.0)
        })
        .collect();
    Ok(out)
}

#[derive(Clone, Copy)]
pub enum Tone {
    Join,
    Leave,
    Message,
    Poke,
    Connected,
    Disconnected,
    MicOn,
    MicOff,
    /// someone started watching my live
    Viewer,
    /// someone wrote @me
    Mention,
    /// my live started / ended
    LiveOn,
    LiveOff,
}

impl Tone {
    /// the events people can give their own sound
    pub const CUSTOM: [(Tone, &'static str); 8] = [
        (Tone::Join, "Someone joins my room"),
        (Tone::Leave, "Someone leaves my room"),
        (Tone::Message, "New message"),
        (Tone::Mention, "Someone mentions me"),
        (Tone::Poke, "Poke"),
        (Tone::Viewer, "Someone watches my live"),
        (Tone::LiveOn, "My live starts"),
        (Tone::Connected, "Connected"),
    ];
    pub fn key(self) -> &'static str {
        match self {
            Tone::Join => "join",
            Tone::Leave => "leave",
            Tone::Message => "message",
            Tone::Poke => "poke",
            Tone::Connected => "connected",
            Tone::Disconnected => "disconnected",
            Tone::MicOn => "mic_on",
            Tone::MicOff => "mic_off",
            Tone::Viewer => "viewer",
            Tone::Mention => "mention",
            Tone::LiveOn => "live_on",
            Tone::LiveOff => "live_off",
        }
    }
}

// ======================================================================= input
fn build_input(
    dev: &cpal::Device,
    tx: Sender<Vec<f32>>,
    sh: Arc<AudioShared>,
) -> Result<cpal::Stream, String> {
    let cfg = dev
        .default_input_config()
        .map_err(|e| format!("Microphone: {e}"))?;
    let fmt = cfg.sample_format();
    let cfg: cpal::StreamConfig = cfg.into();
    match fmt {
        cpal::SampleFormat::F32 => input_stream::<f32>(dev, &cfg, tx, sh),
        cpal::SampleFormat::I16 => input_stream::<i16>(dev, &cfg, tx, sh),
        cpal::SampleFormat::U16 => input_stream::<u16>(dev, &cfg, tx, sh),
        cpal::SampleFormat::I32 => input_stream::<i32>(dev, &cfg, tx, sh),
        f => Err(format!("Unsupported microphone format: {f:?}")),
    }
}

fn input_stream<T>(
    dev: &cpal::Device,
    cfg: &cpal::StreamConfig,
    tx: Sender<Vec<f32>>,
    sh: Arc<AudioShared>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let ch = cfg.channels as usize;
    let mut rs = Resampler::new(cfg.sample_rate.0, RATE, 1);
    let mut mono = Vec::with_capacity(4096);
    dev.build_input_stream(
        cfg,
        move |data: &[T], _| {
            mono.clear();
            for f in data.chunks(ch) {
                let s: f32 = f.iter().map(|x| f32::from_sample(*x)).sum::<f32>() / ch as f32;
                mono.push(s);
            }
            let out = rs.process(&mono);
            let _ = tx.try_send(out);
        },
        move |e| {
            log::warn!("input: {e}");
            if matches!(e, cpal::StreamError::DeviceNotAvailable) {
                sh.stream_lost.store(true, Ordering::Relaxed);
            }
        },
        None,
    )
    .map_err(|e| format!("Microphone: {e}"))
}

/// System sound captured for a live.
pub enum Loopback {
    Cpal(cpal::Stream),
    /// Windows: everything except SPEAK2MUCH itself
    #[cfg(windows)]
    Process(process_loopback::Capture),
}

impl Loopback {
    pub fn play(&self) {
        use cpal::traits::StreamTrait;
        if let Loopback::Cpal(s) = self {
            let _ = s.play();
        }
    }
}

/// Windows 10 2004+ can record every program but one: we leave ourselves out, so the
/// people watching a live don't hear the call (their own voices) coming back.
#[cfg(windows)]
mod process_loopback {
    use crossbeam_channel::Sender;
    use std::ffi::c_void;

    type Cb = extern "C" fn(*const f32, u32, *mut c_void);
    extern "C" {
        fn s2m_ploop_start(cb: Cb, user: *mut c_void, result: *mut i32) -> *mut c_void;
        fn s2m_ploop_stop(handle: *mut c_void);
    }

    extern "C" fn on_audio(data: *const f32, frames: u32, user: *mut c_void) {
        // SAFETY: user is the Box<Sender> kept alive by Capture until it stops
        let tx = unsafe { &*(user as *const Sender<Vec<f32>>) };
        let s = unsafe { std::slice::from_raw_parts(data, frames as usize * 2) };
        let _ = tx.try_send(s.to_vec());
    }

    pub struct Capture {
        handle: *mut c_void,
        user: *mut Sender<Vec<f32>>,
    }
    // the handle is only touched to stop it
    unsafe impl Send for Capture {}

    impl Capture {
        pub fn start(tx: Sender<Vec<f32>>) -> Result<Self, String> {
            let user = Box::into_raw(Box::new(tx));
            let mut hr = 0i32;
            let handle = unsafe { s2m_ploop_start(on_audio, user as *mut c_void, &mut hr) };
            if handle.is_null() {
                drop(unsafe { Box::from_raw(user) });
                return Err(format!(
                    "process loopback unavailable (0x{:08x})",
                    hr as u32
                ));
            }
            Ok(Self { handle, user })
        }
    }

    impl Drop for Capture {
        fn drop(&mut self) {
            unsafe {
                s2m_ploop_stop(self.handle);
                drop(Box::from_raw(self.user));
            }
        }
    }
}

/// System sound for a live → stereo 48 kHz. On Windows without SPEAK2MUCH's own sound
/// when the system allows it (otherwise, and elsewhere, the whole output).
pub fn build_loopback(tx: Sender<Vec<f32>>) -> Result<Loopback, String> {
    #[cfg(windows)]
    match process_loopback::Capture::start(tx.clone()) {
        Ok(c) => return Ok(Loopback::Process(c)),
        Err(e) => log::warn!("live sound: {e}; recording everything instead"),
    }
    build_output_loopback(tx).map(Loopback::Cpal)
}

/// Loopback capture of the output device (system audio) → stereo 48 kHz.
fn build_output_loopback(tx: Sender<Vec<f32>>) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let dev = host
        .default_output_device()
        .ok_or("No output device for loopback")?;
    let cfg = dev.default_output_config().map_err(|e| e.to_string())?;
    let fmt = cfg.sample_format();
    let cfg: cpal::StreamConfig = cfg.into();
    fn mk<T>(
        dev: &cpal::Device,
        cfg: &cpal::StreamConfig,
        tx: Sender<Vec<f32>>,
    ) -> Result<cpal::Stream, String>
    where
        T: SizedSample,
        f32: FromSample<T>,
    {
        let ch = cfg.channels as usize;
        let mut rs = Resampler::new(cfg.sample_rate.0, RATE, 2);
        let mut st = Vec::with_capacity(8192);
        dev.build_input_stream(
            cfg,
            move |data: &[T], _| {
                st.clear();
                for f in data.chunks(ch) {
                    let l = f32::from_sample(f[0]);
                    let r = if ch > 1 { f32::from_sample(f[1]) } else { l };
                    st.push(l);
                    st.push(r);
                }
                let _ = tx.try_send(rs.process(&st));
            },
            |e| log::warn!("loopback: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
    }
    match fmt {
        cpal::SampleFormat::F32 => mk::<f32>(&dev, &cfg, tx),
        cpal::SampleFormat::I16 => mk::<i16>(&dev, &cfg, tx),
        cpal::SampleFormat::I32 => mk::<i32>(&dev, &cfg, tx),
        f => Err(format!("Unsupported format: {f:?}")),
    }
}

// ======================================================================= output
fn build_output(dev: &cpal::Device, sh: Arc<AudioShared>) -> Result<cpal::Stream, String> {
    let cfg = dev
        .default_output_config()
        .map_err(|e| format!("Output: {e}"))?;
    let fmt = cfg.sample_format();
    let cfg: cpal::StreamConfig = cfg.into();
    match fmt {
        cpal::SampleFormat::F32 => output_stream::<f32>(dev, &cfg, sh),
        cpal::SampleFormat::I16 => output_stream::<i16>(dev, &cfg, sh),
        cpal::SampleFormat::U16 => output_stream::<u16>(dev, &cfg, sh),
        cpal::SampleFormat::I32 => output_stream::<i32>(dev, &cfg, sh),
        f => Err(format!("Unsupported output format: {f:?}")),
    }
}

fn output_stream<T>(
    dev: &cpal::Device,
    cfg: &cpal::StreamConfig,
    sh: Arc<AudioShared>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let ch = cfg.channels as usize;
    let step = RATE as f64 / cfg.sample_rate.0 as f64;
    let mut pos = 1.0f64;
    let mut prev = (0.0f32, 0.0f32);
    let mut cur = (0.0f32, 0.0f32);
    let lost = sh.clone();
    dev.build_output_stream(
        cfg,
        move |data: &mut [T], _| {
            let vol = sh.cfg.read().output_volume;
            let muted = sh.speaker_muted.load(Ordering::Relaxed);
            let mut mixer = sh.mixer.lock();
            let mut echo = sh.render_ref.lock();
            for frame in data.chunks_mut(ch) {
                pos += step;
                while pos >= 1.0 {
                    prev = cur;
                    cur = mixer.next_frame();
                    pos -= 1.0;
                    // keep a copy of what we play (at 48 kHz) for the echo canceller
                    let m = if muted {
                        0.0
                    } else {
                        (cur.0 + cur.1) * 0.5 * vol
                    };
                    echo.push_back(m);
                }
                let t = pos as f32;
                let mut l = prev.0 + (cur.0 - prev.0) * t;
                let mut r = prev.1 + (cur.1 - prev.1) * t;
                if muted {
                    l = 0.0;
                    r = 0.0;
                }
                l = soft_clip(l * vol);
                r = soft_clip(r * vol);
                for (i, s) in frame.iter_mut().enumerate() {
                    let v = match i {
                        0 => l,
                        1 => r,
                        _ => 0.0,
                    };
                    *s = T::from_sample(v);
                }
                if ch == 1 {
                    frame[0] = T::from_sample((l + r) * 0.5);
                }
            }
            // never keep more than ~200 ms of it
            let extra = echo.len().saturating_sub(9_600);
            echo.drain(..extra);
        },
        move |e| {
            log::warn!("output: {e}");
            if matches!(e, cpal::StreamError::DeviceNotAvailable) {
                lost.stream_lost.store(true, Ordering::Relaxed);
            }
        },
        None,
    )
    .map_err(|e| format!("Output: {e}"))
}

fn soft_clip(x: f32) -> f32 {
    if x.abs() < 0.9 {
        x
    } else {
        x.signum() * (0.9 + 0.1 * ((x.abs() - 0.9) * 10.0).tanh())
    }
}

// ======================================================================= processing
fn process_thread(rx: Receiver<Vec<f32>>, sh: Arc<AudioShared>) {
    let mut denoise = nnnoiseless::DenoiseState::new();
    let mut enc = match opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Voip) {
        Ok(e) => e,
        Err(e) => {
            *sh.input_error.lock() = Some(format!("Opus: {e}"));
            return;
        }
    };
    let _ = enc.set_inband_fec(true);
    let _ = enc.set_packet_loss_perc(5);
    let mut cur_kbps = 0;
    let mut pending: Vec<f32> = Vec::with_capacity(4096);
    let mut frame_in = [0f32; FRAME_10MS];
    let mut frame_out = [0f32; FRAME_10MS];
    let mut enc_buf: Vec<f32> = Vec::with_capacity(FRAME_20MS * 2);
    let mut packet = [0u8; 1500];
    let mut agc_gain = 1.0f32;
    let mut gate = 1.0f32;
    let mut hang = 0u32; // remaining 10 ms frames of "speech"
    let mut transmitting = false;
    let mut level_smooth = -90f32;
    // echo canceller (built when switched on)
    let mut apm: Option<sonora::AudioProcessing> = None;
    let mut render = [0f32; FRAME_10MS];
    let mut render_out = [0f32; FRAME_10MS];
    let mut raw = [0f32; FRAME_10MS];
    let mut clean = [0f32; FRAME_10MS];

    while let Ok(chunk) = rx.recv() {
        pending.extend_from_slice(&chunk);
        let cfg = sh.cfg.read().clone();
        if cfg.voice_kbps != cur_kbps {
            cur_kbps = cfg.voice_kbps;
            let _ = enc.set_bitrate(opus::Bitrate::Bits((cur_kbps.clamp(8, 128) * 1000) as i32));
        }
        if cfg.echo_cancel && apm.is_none() {
            let config = sonora::Config {
                echo_canceller: Some(sonora::config::EchoCanceller::default()),
                ..Default::default()
            };
            apm = Some(
                sonora::AudioProcessing::builder()
                    .config(config)
                    .capture_config(sonora::StreamConfig::new(RATE, 1))
                    .render_config(sonora::StreamConfig::new(RATE, 1))
                    .build(),
            );
        } else if !cfg.echo_cancel {
            apm = None;
        }
        while pending.len() >= FRAME_10MS {
            for (i, s) in pending.drain(..FRAME_10MS).enumerate() {
                raw[i] = s * cfg.input_gain;
            }
            // take out what the speakers played, so others don't hear themselves
            let src_raw: &[f32; FRAME_10MS] = if let Some(a) = apm.as_mut() {
                {
                    let mut q = sh.render_ref.lock();
                    for r in render.iter_mut() {
                        *r = q.pop_front().unwrap_or(0.0);
                    }
                }
                let _ = a.process_render_f32(&[&render], &mut [&mut render_out]);
                if a.process_capture_f32(&[&raw], &mut [&mut clean]).is_ok() {
                    &clean
                } else {
                    &raw
                }
            } else {
                &raw
            };
            for (i, s) in src_raw.iter().enumerate() {
                frame_in[i] = s * 32767.0;
            }
            let vad_prob = denoise.process_frame(&mut frame_out, &frame_in);
            let src: &mut [f32; FRAME_10MS] = if cfg.noise_reduction > 0 {
                &mut frame_out
            } else {
                &mut frame_in
            };
            for s in src.iter_mut() {
                *s /= 32767.0;
            }
            // level (before AGC, so the manual threshold stays stable)
            let rms = (src.iter().map(|s| s * s).sum::<f32>() / FRAME_10MS as f32).sqrt();
            let db = 20.0 * (rms + 1e-9).log10();
            level_smooth = if db > level_smooth {
                db
            } else {
                level_smooth * 0.9 + db * 0.1
            };
            sh.level_db
                .store(level_smooth.max(-90.0).to_bits(), Ordering::Relaxed);

            // voice detection
            let speech_now = if cfg.vad_auto {
                vad_prob > 0.55 && db > -60.0
            } else {
                db > cfg.vad_threshold_db
            };
            if speech_now {
                hang = 35;
            } else {
                hang = hang.saturating_sub(1);
            }
            let voice_active = hang > 0;

            // simple AGC towards -20 dBFS
            if cfg.agc && voice_active && rms > 1e-4 {
                let target = 0.1 / rms;
                agc_gain += (target.clamp(0.5, 8.0) - agc_gain) * 0.02;
            }
            let g = if cfg.agc { agc_gain } else { 1.0 };

            // noise gate (aggressiveness = noise reduction level)
            let floor = match cfg.noise_reduction {
                0 => 1.0,
                1 => 0.5,
                2 => 0.18,
                _ => 0.03,
            };
            let target_gate = if voice_active { 1.0 } else { floor };
            for s in src.iter_mut() {
                gate += (target_gate - gate) * 0.005;
                *s = (*s * g * gate).clamp(-1.0, 1.0);
            }

            // transmit decision
            let connected = sh.connected.load(Ordering::Relaxed);
            let blocked =
                sh.mic_muted.load(Ordering::Relaxed) || sh.push_to_mute.load(Ordering::Relaxed);
            let want = if cfg.ptt {
                sh.ptt_down.load(Ordering::Relaxed)
            } else if cfg.vad {
                voice_active
            } else {
                true
            };
            let tx_now = !blocked && want;
            sh.self_talking.store(
                tx_now && (connected || sh.loopback.load(Ordering::Relaxed)),
                Ordering::Relaxed,
            );

            if sh.loopback.load(Ordering::Relaxed) {
                let pcm: Vec<f32> = if tx_now {
                    src.to_vec()
                } else {
                    vec![0.0; FRAME_10MS]
                };
                sh.mixer.lock().push_mono(Source::Loopback, &pcm, 1.0);
            }

            if connected && (tx_now || transmitting) {
                enc_buf.extend_from_slice(src);
                if enc_buf.len() >= FRAME_20MS {
                    let end = !tx_now;
                    if let Ok(n) = enc.encode_float(&enc_buf[..FRAME_20MS], &mut packet) {
                        send_voice(&sh, &packet[..n], if end { VOICE_FLAG_END } else { 0 });
                    }
                    enc_buf.clear();
                    transmitting = tx_now;
                }
            } else {
                enc_buf.clear();
                transmitting = false;
            }
        }
    }
}

fn send_voice(sh: &AudioShared, opus: &[u8], flags: u8) {
    let net = sh.net.lock();
    let Some(n) = net.as_ref() else { return };
    // nothing goes out until the server gave us our voice key
    let Some(key) = *sh.voice_key.lock() else {
        return;
    };
    let seq = sh.seq.fetch_add(1, Ordering::Relaxed);
    let ctr = sh.voice_ctr.fetch_add(1, Ordering::Relaxed) + 1;
    let mut plain = Vec::with_capacity(opus.len() + 3);
    plain.extend_from_slice(&seq.to_le_bytes());
    plain.push(flags);
    plain.extend_from_slice(opus);
    let mut p = Vec::with_capacity(opus.len() + 40);
    p.push(UDP_VOICE);
    put_u64(&mut p, n.token);
    put_u64(&mut p, ctr);
    let sealed = s2m_proto::secure::seal(&key, s2m_proto::secure::DIR_UP, ctr, &p, &plain);
    p.extend_from_slice(&sealed);
    let _ = n.sock.send_to(&p, n.server);
}

fn recv_thread(sock: Arc<UdpSocket>, sh: Arc<AudioShared>, server: SocketAddr, token: u64) {
    let _ = sock.set_read_timeout(Some(Duration::from_millis(500)));
    let mut buf = [0u8; 2048];
    let mut decoders: HashMap<u32, (opus::Decoder, u16)> = HashMap::new();
    let mut pcm = vec![0f32; FRAME_20MS * 6];
    let mut last_ping = Instant::now();
    let mut last_ctr = 0u64;
    loop {
        // session ended?
        {
            let net = sh.net.lock();
            match net.as_ref() {
                Some(n) if Arc::ptr_eq(&n.sock, &sock) => {}
                _ => return,
            }
        }
        if last_ping.elapsed() > Duration::from_secs(10) {
            let mut p = vec![UDP_VOICE_HELLO];
            put_u64(&mut p, token);
            let _ = sock.send_to(&p, server);
            last_ping = Instant::now();
        }
        let n = match sock.recv_from(&mut buf) {
            Ok((n, _)) => n,
            Err(_) => continue,
        };
        // [UDP_VOICE][sender u32][ctr u64] + sealed([seq u16][flags][opus])
        if n < 13 + s2m_proto::secure::TAG + 3 || buf[0] != UDP_VOICE {
            continue;
        }
        let Some(key) = *sh.voice_key.lock() else {
            continue;
        };
        let sender = get_u32(&buf, 1).unwrap();
        let ctr = get_u64(&buf, 5).unwrap();
        if ctr <= last_ctr {
            continue; // replayed
        }
        let Some(plain) = s2m_proto::secure::open(
            &key,
            s2m_proto::secure::DIR_DOWN,
            ctr,
            &buf[..13],
            &buf[13..n],
        ) else {
            continue;
        };
        last_ctr = ctr;
        let seq = u16::from_le_bytes([plain[0], plain[1]]);
        let flags = plain[2];
        let payload = &plain[3..];
        if sh.speaker_muted.load(Ordering::Relaxed) {
            continue;
        }
        let gain = sh.user_gain.read().get(&sender).copied().unwrap_or(1.0);
        let entry = decoders.entry(sender).or_insert_with(|| {
            (
                opus::Decoder::new(RATE, opus::Channels::Mono).expect("opus decoder"),
                seq.wrapping_sub(1),
            )
        });
        let gap = seq.wrapping_sub(entry.1);
        if gap == 0 || gap > 30000 {
            continue; // duplicate or out of order
        }
        sh.rx_packets.fetch_add(1, Ordering::Relaxed);
        if (2..64).contains(&gap) {
            sh.rx_lost.fetch_add(gap as u64 - 1, Ordering::Relaxed);
        }
        let mut mixer_pcm: Vec<f32> = Vec::with_capacity(FRAME_20MS * 3);
        if (2..=4).contains(&gap) {
            // loss: FEC for the last missing packet + PLC for the rest
            for i in 1..gap {
                let fec = i == gap - 1;
                let r = if fec {
                    entry.0.decode_float(payload, &mut pcm[..FRAME_20MS], true)
                } else {
                    entry.0.decode_float(&[], &mut pcm[..FRAME_20MS], false)
                };
                if let Ok(k) = r {
                    mixer_pcm.extend_from_slice(&pcm[..k]);
                }
            }
        }
        entry.1 = seq;
        if let Ok(k) = entry.0.decode_float(payload, &mut pcm, false) {
            mixer_pcm.extend_from_slice(&pcm[..k]);
        }
        sh.mixer
            .lock()
            .push_mono(Source::Voice(sender), &mixer_pcm, gain);
        let mut t = sh.talking.lock();
        if flags & VOICE_FLAG_END != 0 {
            t.remove(&sender);
        } else {
            t.insert(sender, Instant::now());
        }
        drop(t);
        if let Some(r) = sh.repaint.lock().as_ref() {
            if seq % 10 == 0 {
                r();
            }
        }
    }
}

// ======================================================================= resampler
pub struct Resampler {
    step: f64,
    pos: f64,
    ch: usize,
    last: Vec<f32>,
}

impl Resampler {
    pub fn new(from: u32, to: u32, ch: usize) -> Self {
        Self {
            step: from as f64 / to as f64,
            pos: 0.0,
            ch,
            last: vec![0.0; ch],
        }
    }
    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        let ch = self.ch;
        let frames = input.len() / ch;
        if (self.step - 1.0).abs() < 1e-9 {
            return input.to_vec();
        }
        let mut out = Vec::with_capacity((frames as f64 / self.step) as usize * ch + ch * 2);
        // pos is relative to "last" (index -1)
        while self.pos < frames as f64 {
            let i = self.pos.floor();
            let t = (self.pos - i) as f32;
            let idx = i as isize - 1;
            for c in 0..ch {
                let a = if idx < 0 {
                    self.last[c]
                } else {
                    input[idx as usize * ch + c]
                };
                let b = input[(idx + 1) as usize * ch + c];
                out.push(a + (b - a) * t);
            }
            self.pos += self.step;
        }
        self.pos -= frames as f64;
        if frames > 0 {
            self.last
                .copy_from_slice(&input[(frames - 1) * ch..frames * ch]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resample_44_to_48() {
        let mut r = Resampler::new(44_100, 48_000, 1);
        let mut total = 0;
        for _ in 0..100 {
            total += r.process(&vec![0.5; 441]).len();
        }
        assert!((total as i32 - 48_000).abs() < 3, "{total}");
    }
    #[test]
    fn echo_canceller_removes_speaker_echo() {
        let config = sonora::Config {
            echo_canceller: Some(sonora::config::EchoCanceller::default()),
            ..Default::default()
        };
        let mut apm = sonora::AudioProcessing::builder()
            .config(config)
            .capture_config(sonora::StreamConfig::new(RATE, 1))
            .render_config(sonora::StreamConfig::new(RATE, 1))
            .build();
        // "music" on the speakers; the mic picks it up 30 ms later, quieter
        let mut seed = 12345u32;
        let mut noise = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed as f32 / u32::MAX as f32 - 0.5) * 0.4
        };
        let played: Vec<f32> = (0..RATE as usize * 6).map(|_| noise()).collect();
        let delay = 1440;
        let (mut e_in, mut e_out) = (0f64, 0f64);
        let mut out = [0f32; FRAME_10MS];
        let mut rout = [0f32; FRAME_10MS];
        for f in 0..played.len() / FRAME_10MS {
            let r = &played[f * FRAME_10MS..(f + 1) * FRAME_10MS];
            apm.process_render_f32(&[r], &mut [&mut rout]).unwrap();
            let mic: Vec<f32> = (0..FRAME_10MS)
                .map(|i| {
                    let k = (f * FRAME_10MS + i) as isize - delay as isize;
                    if k >= 0 {
                        played[k as usize] * 0.5
                    } else {
                        0.0
                    }
                })
                .collect();
            apm.process_capture_f32(&[&mic], &mut [&mut out]).unwrap();
            // measure the last 2 seconds, once it has adapted
            if f * FRAME_10MS > RATE as usize * 4 {
                e_in += mic.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
                e_out += out.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
            }
        }
        let erle = 10.0 * (e_in / e_out.max(1e-12)).log10();
        assert!(erle > 10.0, "echo only reduced by {erle:.1} dB");
    }

    #[test]
    fn mixer_prebuffers() {
        let mut m = Mixer::default();
        m.push_mono(Source::Voice(1), &[0.5; 960], 1.0);
        assert_eq!(m.next_frame(), (0.0, 0.0)); // still prebuffering
        m.push_mono(Source::Voice(1), &[0.5; 1920], 1.0);
        assert_eq!(m.next_frame(), (0.5, 0.5));
    }
}
