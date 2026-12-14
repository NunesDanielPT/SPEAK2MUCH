//! Client settings (stored in the user's config folder as settings.json).

use rand::Rng;
use s2m_proto::StreamPrivacy;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Bookmark {
    pub label: String,
    pub host: String,
    pub port: u16,
    pub nickname: String,
    pub server_password: String,
    pub admin_password: String,
    /// the server's public key, remembered on first connect (hex); a change is flagged
    #[serde(default)]
    pub server_key: String,
    /// where this server's backup answers (the server tells us): tried when it doesn't
    #[serde(default)]
    pub backup: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    R360,
    R480,
    R720,
    R1080,
    R1440,
    Origin,
}

impl Resolution {
    pub const ALL: [Resolution; 6] = [
        Self::R360,
        Self::R480,
        Self::R720,
        Self::R1080,
        Self::R1440,
        Self::Origin,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::R360 => "360",
            Self::R480 => "480",
            Self::R720 => "720",
            Self::R1080 => "1080",
            Self::R1440 => "1440",
            Self::Origin => crate::i18n::t("Original"),
        }
    }
    pub fn height(self) -> Option<u32> {
        match self {
            Self::R360 => Some(360),
            Self::R480 => Some(480),
            Self::R720 => Some(720),
            Self::R1080 => Some(1080),
            Self::R1440 => Some(1440),
            Self::Origin => None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamPreset {
    P360,
    P480,
    P720,
    P1080,
    P1440,
    Origin,
    Presentation,
    Custom,
}

impl StreamPreset {
    pub const ALL: [StreamPreset; 7] = [
        Self::P360,
        Self::P480,
        Self::P720,
        Self::P1080,
        Self::P1440,
        Self::Origin,
        Self::Presentation,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::P360 => "360",
            Self::P480 => "480",
            Self::P720 => "720",
            Self::P1080 => "1080",
            Self::P1440 => "1440",
            Self::Origin => crate::i18n::t("Original"),
            Self::Presentation => crate::i18n::t("Presentation"),
            Self::Custom => crate::i18n::t("Custom"),
        }
    }
    /// (resolution, fps, kbps)
    pub fn values(self) -> Option<(Resolution, u32, u32)> {
        Some(match self {
            Self::P360 => (Resolution::R360, 30, 900),
            Self::P480 => (Resolution::R480, 30, 1500),
            Self::P720 => (Resolution::R720, 30, 3000),
            Self::P1080 => (Resolution::R1080, 30, 5000),
            Self::P1440 => (Resolution::R1440, 30, 8000),
            Self::Origin => (Resolution::Origin, 30, 6000),
            Self::Presentation => (Resolution::Origin, 5, 2500),
            Self::Custom => return None,
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct StreamSettings {
    pub preset: StreamPreset,
    pub resolution: Resolution,
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub audio_kbps: u32,
    pub viewer_limit: u32,
    pub privacy: StreamPrivacy,
    pub system_audio: bool,
}

impl Default for StreamSettings {
    fn default() -> Self {
        Self {
            preset: StreamPreset::P1080,
            resolution: Resolution::R1080,
            fps: 30,
            bitrate_kbps: 5000,
            audio_kbps: 128,
            viewer_limit: 0,
            privacy: StreamPrivacy::Private,
            system_audio: false,
        }
    }
}

/// Key combination (Windows virtual-key codes).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Binding(pub Vec<u16>);

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HotkeyAction {
    PushToTalk,
    PushToMute,
    ToggleMic,
    ToggleSpeaker,
    ToggleAway,
    ToggleStream,
    ToggleOverlay,
}

impl HotkeyAction {
    pub const ALL: [HotkeyAction; 7] = [
        Self::PushToTalk,
        Self::PushToMute,
        Self::ToggleMic,
        Self::ToggleSpeaker,
        Self::ToggleAway,
        Self::ToggleStream,
        Self::ToggleOverlay,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::PushToTalk => crate::i18n::t("Push to talk (PTT)"),
            Self::PushToMute => crate::i18n::t("Push to mute"),
            Self::ToggleMic => crate::i18n::t("Microphone — toggle"),
            Self::ToggleSpeaker => crate::i18n::t("Speaker — toggle"),
            Self::ToggleAway => crate::i18n::t("Away — toggle"),
            Self::ToggleStream => crate::i18n::t("Stream — stop"),
            Self::ToggleOverlay => crate::i18n::t("Game overlay — show/hide"),
        }
    }
}

/// How a server was left on screen, to open it the same way next time.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct ServerView {
    /// the page open on the right (text, announcements, forum, files…)
    pub viewing: Option<u32>,
    /// the server's home page was open
    pub home: bool,
    /// the chat dock under the page: open, its height, and the room it shows
    pub dock_open: bool,
    pub dock_h: f32,
    pub dock_room: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    // Account / identity
    pub nickname: String,
    pub identity: String,
    /// per server (host:port): how it was left on screen
    pub views: std::collections::BTreeMap<String, ServerView>,
    pub bookmarks: Vec<Bookmark>,
    pub last_connection: Option<Bookmark>,
    pub auto_connect: bool,
    pub away_message: String,

    // Privacy
    pub allow_private_messages: bool,
    pub allow_pokes: bool,

    // Appearance
    pub ui_scale: f32,
    pub compact: bool,

    // Audio
    pub input_device: Option<String>,
    pub output_device: Option<String>,
    pub ptt: bool,
    pub vad: bool,
    pub vad_auto: bool,
    pub vad_threshold_db: f32,
    pub auto_unmute_on_connect: bool,
    pub restore_mic_after: bool,
    pub output_volume: f32,
    pub input_gain: f32,
    pub noise_reduction: u8,
    pub agc: bool,
    /// remove the sound of my speakers from my microphone
    #[serde(default = "yes")]
    pub echo_cancel: bool,
    pub voice_kbps: u32,
    pub user_volumes: HashMap<String, f32>,

    // Video / streaming
    pub stream: StreamSettings,

    // Hotkeys
    pub exact_hotkeys: bool,
    pub hotkeys: HashMap<HotkeyAction, Binding>,

    // Chat
    pub chat_timestamps: bool,
    pub chat_font: f32,

    // Notifications
    pub sound_join_leave: bool,
    pub sound_message: bool,
    pub sound_poke: bool,
    pub sound_volume: f32,

    // OS specific
    pub start_with_windows: bool,
    pub start_minimized: bool,
    /// icon next to the clock (Windows)
    pub tray_icon: bool,
    /// the window's X keeps SPEAK2MUCH running in the tray
    pub close_to_tray: bool,
    /// close_to_tray was on by default before 0.11; switched off once for everyone
    /// (field-level default: missing in old settings = false)
    #[serde(default)]
    pub close_tray_reset: bool,
    /// friends and volumes moved to the new identities (key fingerprints)
    #[serde(default)]
    pub ids_v2: bool,
    pub tray_hint_shown: bool,
    pub overlay: OverlayCfg,
    /// show the game you're playing to others
    pub share_game: bool,
    /// friends can see on their home screen where I am
    pub show_presence: bool,
    /// friends and friend requests (kept only on this PC)
    pub friends: Vec<Friend>,
    /// friend requests/answers waiting until we share a server with that person
    pub friend_outbox: Vec<FriendOut>,
    /// home screen: servers as a grid of cards (otherwise a list)
    pub home_grid: bool,
    /// the performance overlay
    #[serde(default)]
    pub stats: StatsCfg,
    /// my short status ("In a meeting") and when it ends (unix seconds, 0 = never)
    #[serde(default)]
    pub status_text: String,
    #[serde(default)]
    pub status_until: u64,
    /// my own sound files (WAV) for events; empty = the built-in sound
    #[serde(default)]
    pub custom_sounds: std::collections::HashMap<String, String>,
    pub flash_on_poke: bool,
    pub flash_on_message: bool,
    pub mute_on_lock: bool,
    pub check_updates: bool,
    /// UI language code (see `i18n::LOCALES`).
    pub language: String,
    pub dark_theme: bool,
    /// colour theme (older settings only had dark_theme)
    pub theme: Option<ThemeKind>,
    /// the first-run walkthrough was completed
    pub onboarded: bool,
    /// skip animations (dive-in transition, pulsing rings)
    pub reduce_motion: bool,
}

/// The in-game overlay: a see-through window always on top that shows who talks.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct OverlayCfg {
    pub enabled: bool,
    /// 0 top left, 1 top right, 2 bottom left, 3 bottom right
    pub corner: u8,
    pub scale: f32,
    pub opacity: f32,
    pub only_talking: bool,
    pub show_room: bool,
    /// distance from the screen edges
    pub margin: f32,
    /// show only while a game is in front (not on the desktop)
    #[serde(default = "yes")]
    pub only_in_games: bool,
}

/// The performance overlay (FPS, CPU, GPU, RAM), like Steam's or Afterburner's.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct StatsCfg {
    pub enabled: bool,
    /// show only while a game is in front
    pub only_in_games: bool,
    /// 0 a bar across the screen, 1 a small box
    pub layout: u8,
    /// 0 top left, 1 top middle, 2 top right, 3 bottom left, 4 bottom middle, 5 bottom right
    pub position: u8,
    pub scale: f32,
    /// how see-through the background is (0 clear .. 1 solid)
    pub background: f32,
    pub fps: bool,
    pub frame_graph: bool,
    pub cpu: bool,
    pub cpu_clock: bool,
    pub gpu: bool,
    pub gpu_temp: bool,
    pub vram: bool,
    pub ram: bool,
}

impl Default for StatsCfg {
    fn default() -> Self {
        Self {
            enabled: false,
            only_in_games: true,
            layout: 0,
            position: 1,
            scale: 1.0,
            background: 0.45,
            fps: true,
            frame_graph: true,
            cpu: true,
            cpu_clock: true,
            gpu: true,
            gpu_temp: true,
            vram: true,
            ram: true,
        }
    }
}

impl Default for OverlayCfg {
    fn default() -> Self {
        Self {
            enabled: false,
            corner: 0,
            scale: 1.0,
            opacity: 0.8,
            only_talking: false,
            show_room: true,
            margin: 24.0,
            only_in_games: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeKind {
    Light = 0,
    Dark = 1,
    /// almost black
    Midnight = 2,
    /// the logo's colours, with the monkey in the background
    Speak2much = 3,
    /// soft pinks, light and feminine
    BabyLady = 4,
}

impl Settings {
    pub fn theme_kind(&self) -> ThemeKind {
        self.theme.unwrap_or(if self.dark_theme {
            ThemeKind::Dark
        } else {
            ThemeKind::Light
        })
    }
    pub fn set_theme(&mut self, t: ThemeKind) {
        self.theme = Some(t);
        self.dark_theme = !matches!(t, ThemeKind::Light | ThemeKind::BabyLady);
    }
}

/// Someone you marked as a friend (kept only on this PC).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Friend {
    /// full identity; empty for someone added by ID who hasn't been seen yet
    pub identity: String,
    pub name: String,
    /// friend ID ("12345678"), for someone added by ID
    pub code: String,
    pub status: FriendStatus,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FriendStatus {
    /// both said yes
    #[default]
    Friends,
    /// I asked, waiting for them
    Sent,
    /// they asked, waiting for me
    Received,
}

/// A friend note to hand over the next time that person is on the same server.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FriendOut {
    pub code: String,
    pub note: s2m_proto::FriendNote,
}

impl Friend {
    pub fn code(&self) -> String {
        if self.identity.is_empty() {
            self.code.clone()
        } else {
            s2m_proto::friend_code(&self.identity)
        }
    }
    pub fn label(&self) -> String {
        if self.name.is_empty() {
            format!("#{}", self.code())
        } else {
            self.name.clone()
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            nickname: whoami(),
            identity: new_identity(),
            views: Default::default(),
            bookmarks: vec![],
            last_connection: None,
            auto_connect: false,
            away_message: "Be right back".into(),
            allow_private_messages: true,
            allow_pokes: true,
            ui_scale: 1.0,
            compact: false,
            input_device: None,
            output_device: None,
            // phones: push-to-talk by default (the big round button); options change it
            ptt: cfg!(target_os = "android"),
            vad: true,
            vad_auto: true,
            vad_threshold_db: -45.0,
            auto_unmute_on_connect: false,
            restore_mic_after: true,
            output_volume: 1.0,
            input_gain: 1.0,
            noise_reduction: 2,
            agc: true,
            echo_cancel: true,
            voice_kbps: 48,
            user_volumes: HashMap::new(),
            stream: StreamSettings::default(),
            exact_hotkeys: false,
            hotkeys: HashMap::new(),
            chat_timestamps: true,
            chat_font: 14.0,
            sound_join_leave: true,
            sound_message: true,
            sound_poke: true,
            sound_volume: 0.5,
            start_with_windows: false,
            start_minimized: false,
            tray_icon: true,
            close_to_tray: false,
            close_tray_reset: true,
            ids_v2: true,
            tray_hint_shown: false,
            overlay: OverlayCfg::default(),
            share_game: true,
            show_presence: true,
            friends: vec![],
            friend_outbox: vec![],
            home_grid: false,
            stats: StatsCfg::default(),
            status_text: String::new(),
            status_until: 0,
            custom_sounds: Default::default(),
            flash_on_poke: true,
            flash_on_message: true,
            mute_on_lock: true,
            check_updates: true,
            language: "en".into(),
            dark_theme: true,
            theme: None,
            onboarded: false,
            reduce_motion: false,
        }
    }
}

pub fn new_identity() -> String {
    let b: [u8; 20] = rand::thread_rng().gen();
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn whoami() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| crate::i18n::t("User").into())
}

pub fn config_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        return crate::android::data_dir();
    }
    #[allow(unreachable_code)]
    directories::ProjectDirs::from("", "SPEAK2MUCH", "SPEAK2MUCH")
        .map(|d| d.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

// ------------------------------------------------------------------ profiles
// Several people on one PC: each profile has its own settings, identity (so its
// own friend ID and groups on servers), servers, friends and photo. The first
// profile lives where settings always did; the others in profiles/<id>/.

static PROFILE: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct ProfileEntry {
    /// folder name under profiles/ ("" = the first profile)
    pub id: String,
    pub name: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Profiles {
    pub active: String,
    pub list: Vec<ProfileEntry>,
    /// ask who is using the app when it starts
    pub ask_on_start: bool,
}

impl Profiles {
    pub fn load() -> Self {
        let mut p: Profiles = std::fs::read_to_string(config_dir().join("profiles.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if !p.list.iter().any(|e| e.id.is_empty()) {
            p.list.insert(
                0,
                ProfileEntry {
                    id: String::new(),
                    name: String::new(),
                },
            );
        }
        if !p.list.iter().any(|e| e.id == p.active) {
            p.active.clear();
        }
        p
    }
    pub fn save(&self) {
        let d = config_dir();
        let _ = std::fs::create_dir_all(&d);
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(d.join("profiles.json"), s);
        }
    }
    /// A new, empty profile (its own identity is made when its settings are first saved).
    pub fn add(&mut self, name: &str) -> String {
        let base: String = name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(16)
            .collect::<String>()
            .to_lowercase();
        let base = if base.is_empty() {
            "profile".to_string()
        } else {
            base
        };
        let mut id = base.clone();
        let mut n = 2;
        while self.list.iter().any(|e| e.id == id) {
            id = format!("{base}{n}");
            n += 1;
        }
        self.list.push(ProfileEntry {
            id: id.clone(),
            name: name.trim().chars().take(32).collect(),
        });
        id
    }
}

impl ProfileEntry {
    /// The name to show: the one given, else the nickname saved in it.
    pub fn label(&self) -> String {
        if !self.name.trim().is_empty() {
            return self.name.clone();
        }
        let dir = if self.id.is_empty() {
            config_dir()
        } else {
            config_dir().join("profiles").join(&self.id)
        };
        std::fs::read_to_string(dir.join("settings.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|v| v.get("nickname").and_then(|n| n.as_str()).map(String::from))
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| crate::i18n::t("Profile").to_string())
    }
}

/// The profile in use from now on (its folder is created when needed).
pub fn set_profile(id: &str) {
    if let Ok(mut p) = PROFILE.write() {
        *p = id.to_string();
    }
}

pub fn profile() -> String {
    PROFILE.read().map(|p| p.clone()).unwrap_or_default()
}

/// The folder of the profile in use.
pub fn profile_dir() -> PathBuf {
    let p = profile();
    if p.is_empty() {
        config_dir()
    } else {
        config_dir().join("profiles").join(p)
    }
}

impl Settings {
    pub fn load() -> Self {
        let p = profile_dir().join("settings.json");
        let mut s: Settings = std::fs::read_to_string(p)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        // the X button closes the app (the old default hid it in the tray)
        if !s.close_tray_reset {
            s.close_to_tray = false;
            s.close_tray_reset = true;
        }
        // lives are never public any more
        if s.stream.privacy == StreamPrivacy::Public {
            s.stream.privacy = StreamPrivacy::Private;
        }
        // identities used to be secrets everyone could see; now they are fingerprints
        // of a key. Friends and per-person volumes saved the old ones: convert them.
        if !s.ids_v2 {
            let conv = |x: &str| s2m_proto::secure::identity_of_secret(x);
            for f in &mut s.friends {
                if !f.identity.is_empty() {
                    f.identity = conv(&f.identity);
                    f.code = s2m_proto::friend_code(&f.identity);
                }
            }
            s.user_volumes = s.user_volumes.drain().map(|(k, v)| (conv(&k), v)).collect();
            // requests sent by friend ID can't be matched any more
            s.friend_outbox.clear();
            s.ids_v2 = true;
        }
        s
    }

    /// What others see as my identity (the secret itself never leaves this PC).
    pub fn public_id(&self) -> String {
        s2m_proto::secure::identity_of_secret(&self.identity)
    }
    pub fn save(&self) {
        let d = profile_dir();
        let _ = std::fs::create_dir_all(&d);
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let tmp = d.join("settings.json.tmp");
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(tmp, d.join("settings.json"));
            }
        }
    }
}

fn yes() -> bool {
    true
}
