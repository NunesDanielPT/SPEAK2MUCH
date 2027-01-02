//! Application state and event handling.

use super::theme::{self, Palette};
use crate::audio::{self, AudioCfg, AudioEngine, Tone};
use crate::config::{Bookmark, HotkeyAction, Settings};
use crate::hotkeys::Hotkeys;
use crate::net::{self, Connection, NetEvent};
use crate::stream::{CaptureParams, CaptureSource, P2p, SourceInfo, StreamEvent};
use crossbeam_channel::{unbounded, Receiver, Sender};
use eframe::egui;
use s2m_proto::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// What the chat dock shows: a chat of this server, or a conversation with a friend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DockKey {
    Chat(ChatKey),
    Friend(super::friends_chat::Popup),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChatKey {
    /// a room's chat (voice room you are in, or a text/announcement/forum room you opened)
    Room(u32),
    Server,
    Private(u32),
}

impl ChatKey {
    pub fn scope(self) -> ChatScope {
        match self {
            ChatKey::Room(c) => ChatScope::Channel(c),
            ChatKey::Server => ChatScope::Server,
            ChatKey::Private(p) => ChatScope::Private(p),
        }
    }
}

/// Quiet reconnection after the connection dropped (or the server moved to its backup).
pub struct Reconnect {
    pub bm: crate::config::Bookmark,
    pub room: u32,
    pub since: Instant,
    pub next_try: Instant,
}

pub enum ChatLine {
    Msg(ChatMessage),
    /// local notice (joined, left…), unix seconds
    System {
        ts: u64,
        text: String,
    },
}

impl ChatLine {
    pub fn ts(&self) -> u64 {
        match self {
            ChatLine::Msg(m) => m.ts,
            ChatLine::System { ts, .. } => *ts,
        }
    }
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Forum room on screen.
pub struct ForumView {
    pub channel: u32,
    pub posts: Vec<ForumPost>,
    /// open post and its replies
    pub open: Option<(ForumPost, Vec<ChatMessage>)>,
}

/// The open file room.
pub struct FilesView {
    pub channel: u32,
    pub files: Vec<FileEntry>,
    pub used: u64,
    pub quota: u64,
}

/// A file going up to a file room.
pub struct FileUp {
    pub upload: u32,
    pub channel: u32,
    pub name: String,
    pub total: u64,
    pub sent: u64,
    pub acked: u64,
    pub started: bool,
    pub file: std::fs::File,
    pub rate: Rate,
}

/// How fast a transfer goes: bytes over the last few seconds.
#[derive(Default)]
pub struct Rate {
    hist: std::collections::VecDeque<(std::time::Instant, u64)>,
}

impl Rate {
    /// `done`: bytes done so far.
    pub fn note(&mut self, done: u64) {
        let now = std::time::Instant::now();
        self.hist.push_back((now, done));
        while self.hist.len() > 2
            && now.duration_since(self.hist[0].0) > std::time::Duration::from_secs(3)
        {
            self.hist.pop_front();
        }
    }

    /// Bytes per second (0 until there is enough to tell).
    pub fn per_sec(&self) -> f64 {
        let (Some(a), Some(b)) = (self.hist.front(), self.hist.back()) else {
            return 0.0;
        };
        let dt = b.0.duration_since(a.0).as_secs_f64();
        if dt < 0.3 {
            return 0.0;
        }
        b.1.saturating_sub(a.1) as f64 / dt
    }
}

/// A file coming down from a file room.
pub struct FileDown {
    pub name: String,
    pub total: u64,
    pub received: u64,
    pub out: Option<std::fs::File>,
    pub tmp: std::path::PathBuf,
    pub path: std::path::PathBuf,
    pub rate: Rate,
}

pub struct Session {
    pub my_id: u32,
    pub server_name: String,
    pub channels: BTreeMap<u32, ChannelInfo>,
    pub clients: BTreeMap<u32, ClientInfo>,
    pub chats: HashMap<ChatKey, Vec<ChatLine>>,
    /// private conversations open as tabs
    pub chat_order: Vec<ChatKey>,
    pub unread: HashMap<ChatKey, u32>,
    /// new messages in rooms you are not reading ("N NEW" in the tree)
    pub room_unread: HashMap<u32, u32>,
    /// text/announcement/forum room open on the right
    pub viewing: Option<u32>,
    pub forum: Option<ForumView>,
    pub files: Option<FilesView>,
    pub default_channel: u32,
    /// the rules room was opened for a newcomer
    pub gate_shown: bool,
    pub groups: Vec<GroupInfo>,
    pub settings: ServerSettings,
    pub members: Vec<MemberInfo>,
    pub bans: Vec<BanInfo>,
    pub invites: Vec<InviteInfo>,
    pub audit: Vec<AuditEntry>,
    pub bots: Vec<BotInfo>,
    /// the server's home page and what its cards show
    pub home: HomeLayout,
    pub previews: HashMap<u32, PagePreview>,
    pub ping: u32,
    pub watching: BTreeSet<u32>,
    pub my_stream: Option<StreamInfo>,
    pub relay: bool,
    pub info: ServerQuery,
    /// `host:port` of the bookmark used, to find its logo/banner in the directory
    pub key: String,
}

impl Session {
    pub fn me(&self) -> Option<&ClientInfo> {
        self.clients.get(&self.my_id)
    }
    pub fn default_channel(&self) -> u32 {
        self.default_channel
    }
    /// Must still accept the rules (rules gate).
    pub fn gated(&self) -> bool {
        self.settings.gate.enabled
            && self
                .me()
                .map(|c| c.groups.contains(&GROUP_NEWCOMER))
                .unwrap_or(false)
            && !self.can(PERM_ROOM_VISIBILITY)
    }
    /// Rooms open to someone who hasn't accepted yet.
    pub fn gate_open(&self, id: u32) -> bool {
        !self.gated() || Some(id) == self.settings.gate.room || id == self.default_channel
    }
    /// may I talk in this room? (listen-only rooms let only some groups talk)
    pub fn may_talk(&self, ch: &ChannelInfo) -> bool {
        !ch.opts.no_talk
            || self.me().map(|c| c.is_admin).unwrap_or(false)
            || self.in_groups(&ch.opts.talk_to)
    }
    fn in_groups(&self, groups: &[u32]) -> bool {
        let mine = self.me().map(|c| c.groups.clone()).unwrap_or_default();
        groups.iter().any(|g| mine.contains(g))
    }
    /// may I post in this announcement room?
    pub fn may_announce(&self, ch: &ChannelInfo) -> bool {
        self.can(PERM_ANNOUNCE) || self.in_groups(&ch.opts.post_to)
    }
    /// may I start a post in this forum?
    pub fn may_start_post(&self, ch: &ChannelInfo) -> bool {
        self.can(PERM_MODERATE_POSTS)
            || ch.opts.post_to.is_empty()
            || self.in_groups(&ch.opts.post_to)
    }
    /// may I reply in this forum?
    pub fn may_reply(&self, ch: &ChannelInfo) -> bool {
        self.can(PERM_MODERATE_POSTS)
            || ch.opts.reply_to.is_empty()
            || self.in_groups(&ch.opts.reply_to)
    }
    /// may I upload to this file room?
    pub fn can_upload(&self, ch: &ChannelInfo) -> bool {
        let mine = self.me().map(|c| c.groups.clone()).unwrap_or_default();
        self.can(PERM_FILES_ANYWHERE)
            || ch.upload_to.is_empty()
            || ch.upload_to.iter().any(|g| mine.contains(g))
    }
    pub fn my_channel(&self) -> u32 {
        self.me().map(|c| c.channel_id).unwrap_or(0)
    }
    /// my permission bits (from my groups)
    pub fn perms(&self) -> u32 {
        let Some(me) = self.me() else { return 0 };
        self.groups
            .iter()
            .filter(|g| me.groups.contains(&g.id))
            .fold(0, |a, g| a | g.perms)
    }
    pub fn can(&self, flag: u32) -> bool {
        self.perms() & flag != 0
    }
    pub fn power_of(&self, c: &ClientInfo) -> u8 {
        // the owner (whoever used the privilege key) is above every SUPERADMIN
        if c.owner {
            return 101;
        }
        self.groups
            .iter()
            .filter(|g| c.groups.contains(&g.id))
            .map(|g| g.power)
            .max()
            .unwrap_or(0)
    }
    /// I may kick/move/ban/regroup this person
    pub fn outranks(&self, other: &ClientInfo) -> bool {
        self.me()
            .map(|m| self.power_of(m) > self.power_of(other))
            .unwrap_or(false)
    }
    /// the room whose chat the room tab shows: the opened text room, else my voice room
    pub fn room_key(&self) -> ChatKey {
        ChatKey::Room(self.viewing.unwrap_or_else(|| self.my_channel()))
    }
    pub fn name_of(&self, id: u32) -> String {
        self.clients
            .get(&id)
            .map(|c| c.nickname.clone())
            .unwrap_or_else(|| format!("#{id}"))
    }
    fn push_line(&mut self, key: ChatKey, line: ChatLine, active: ChatKey) {
        self.chats.entry(key).or_default().push(line);
        let v = self.chats.get_mut(&key).unwrap();
        if v.len() > 600 {
            v.drain(..100);
        }
        if matches!(key, ChatKey::Private(_)) && !self.chat_order.contains(&key) {
            self.chat_order.push(key);
        }
        let system = matches!(
            self.chats.get(&key).and_then(|v| v.last()),
            Some(ChatLine::System { .. })
        );
        if key != active && !system {
            *self.unread.entry(key).or_default() += 1;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SettingsTab {
    /// tile overview
    Grid,
    Account,
    Privacy,
    Appearance,
    Audio,
    Video,
    Hotkeys,
    Chat,
    Notifications,
    Os,
    Overlay,
    About,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sel {
    Server,
    Channel(u32),
    Client(u32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    /// first-run walkthrough, step index
    Onboarding(u8),
    /// server list
    Home,
    /// inside the connected server
    Server,
}

#[derive(Default)]
pub struct ConnectForm {
    pub bm: Bookmark,
    pub show_admin: bool,
    /// `Some(i)` = editing bookmark `i`; `None` = adding a new server
    pub edit: Option<usize>,
}

/// "Dive into the server" animation, from the clicked row to the whole window.
pub struct Transition {
    pub start: Instant,
    pub from: egui::Rect,
    pub key: String,
}

pub struct Picker {
    pub tab_screens: bool,
    pub sources: Vec<(SourceInfo, Option<egui::TextureHandle>)>,
    pub rx: Receiver<SourceInfo>,
    pub selected: Option<usize>,
    pub step2: bool,
    /// changing a live that is on (Apply instead of Start)
    pub live: bool,
}

pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    pub until: Instant,
}
#[derive(Clone, Copy, PartialEq)]
pub enum ToastKind {
    Info,
    Ok,
    Warn,
    Poke,
}

pub enum Action {
    Join(u32),
    JoinWithPassword(u32, String),
    AskPassword(u32),
    NewChannel(Option<u32>),
    EditChannel(u32),
    DeleteChannel(u32),
    /// send a message to the server as is
    Send(ClientMsg),
    /// open a text, announcement or forum room on the right
    ViewRoom(u32),
    /// computers: back to the server's home page
    ServerHome,
    CloseView,
    OpenAdmin(super::server_admin::AdminTab),
    /// a speak2much:// invite link was clicked
    Invite(String),
    Ban(u32),
    PrivilegeKey,
    PickImage(AssetPurpose),
    React(ChatKey, u64, String),
    OpenPrivate(u32),
    Poke(u32),
    SendPoke(u32, String),
    Watch(u32),
    Unwatch(u32),
    Kick(u32),
    KickFromRoom(u32),
    PickFiles(u32),
    ToggleFriend(String, String),
    Profile(u32, egui::Pos2),
    ReplyTo(String, String),
    /// edit one of my messages: chat, id, text, picture
    EditMessage(ChatKey, u64, String, Option<String>),
    EditLast(ChatKey),
    /// open the editor on an announcement (room, message)
    EditCard(u32, u64),
    /// open the editor on a forum post (room, post)
    EditPost(u32, u64),
    /// a locked room was clicked (rules gate)
    GateLocked,
    /// open "Player details" (admins only)
    Inspect(u32),
    MoveHere(u32),
    ToggleMic,
    ToggleSpeaker,
    ToggleAway,
    OpenPicker,
    /// the live's settings while it's on (the gear)
    OpenLiveSettings,
    ApplyLive,
    StopStream,
    StartStream,
    Disconnect,
    /// back to the server list, staying connected
    GoHome,
    /// back into the server you're connected to
    OpenServer,
    Toast(String),
    OpenConnect,
    Connect(Bookmark),
    SendChat(ChatKey, String),
    CloseChat(ChatKey),
    StreamDecision(u32, bool),
    SubmitChannel,
    CheckUpdates,
    InstallUpdate,
}

pub struct App {
    pub s: Settings,
    saved: Settings,
    last_save: Instant,
    pub pal: Palette,
    pub audio: AudioEngine,
    devices_applied: (Option<String>, Option<String>),
    pub devices: (Vec<String>, Vec<String>),
    pub default_devices: (String, String),
    pub hotkeys: Hotkeys,
    hk_rx: Receiver<HotkeyAction>,
    net_rx: Receiver<NetEvent>,
    net_tx: Sender<NetEvent>,
    st_rx: Receiver<StreamEvent>,
    st_tx: Sender<StreamEvent>,
    conn: Option<Connection>,
    pending_addr: Option<SocketAddr>,
    pub sess: Option<Session>,
    pub p2p: Option<P2p>,
    pub connecting: Option<String>,
    pub mic_muted: bool,
    pub speaker_muted: bool,
    pub away: bool,
    mic_muted_by_lock: bool,
    last_lock_check: Instant,
    pub page: Page,
    pub options: Option<SettingsTab>,
    pub dir: crate::servers::Directory,
    pub transition: Option<Transition>,
    pub live_h: f32,
    pub live_max: f32,
    net_prev: (u64, u64),
    /// "Player details" window: target id, latest data, last request
    pub inspect: Option<(u32, Option<ClientDetails>, Instant)>,
    pub firewall: Option<crate::os::Firewall>,
    firewall_checked: bool,
    pub firewall_rx: Option<crossbeam_channel::Receiver<crate::os::Firewall>>,
    pub connect_form: Option<ConnectForm>,
    pub onboard_server: Option<Bookmark>,
    pub password_prompt: Option<(u32, String)>,
    pub poke_form: Option<(u32, String)>,
    pub picker: Option<Picker>,
    pub picked: Option<(CaptureSource, String, StreamKind, u32, u32)>,
    pub toasts: Vec<Toast>,
    pub stream_requests: Vec<(u32, String)>,
    pub chat_input: String,
    /// computers: each chat keeps what you were typing (the page and the dock both write)
    pub chat_inputs: HashMap<ChatKey, String>,
    pub active_chat: ChatKey,
    /// server welcome message, shown on top of the server chat
    pub welcome: String,
    /// finished uploads waiting for the form that asked for them
    pub uploads: Vec<(AssetPurpose, String)>,
    /// purpose of the upload in progress (shows a spinner)
    pub uploading: Option<AssetPurpose>,
    pub pick_rx: Option<(AssetPurpose, Receiver<Result<Vec<u8>, String>>)>,
    pub file_ups: Vec<FileUp>,
    pub file_downs: HashMap<(u32, u64), FileDown>,
    next_upload: u32,
    pub files_pick: Option<(u32, Receiver<Result<Vec<std::path::PathBuf>, String>>)>,
    pub last_download: Option<std::path::PathBuf>,
    /// file room: (channel, file, new name) being renamed
    pub file_rename: Option<(u32, u64, String)>,
    /// file room: search box
    pub file_filter: String,
    /// room being dragged in the room list, and where it would land
    pub drag_room: Option<u32>,
    /// frames the window's place/fullscreen was checked at start
    pub window_checks: u32,
    /// what my live shows (source, title, kind, size), to change its settings while on
    pub live_src: Option<(CaptureSource, String, StreamKind, u32, u32)>,
    /// lives side by side; double-click one: it fills the stage, the others go small
    pub live_focus: Option<u32>,
    /// my own live's preview closed (until the next live)
    pub preview_hidden: bool,
    /// a person being dragged to another room (admins), and the room under the mouse
    pub drag_user: Option<u32>,
    pub user_drop: Option<u32>,
    pub drop_target: Option<super::main_view::DropAt>,
    pub chat_image: Option<String>,
    pub room_form: Option<super::room_settings::RoomForm>,
    pub admin: Option<super::server_admin::AdminView>,
    pub ban_form: Option<(u32, String, u32)>,
    /// what a ban holds on to: IP, ID, MAC
    pub ban_by: (bool, bool, bool),
    pub key_form: Option<String>,
    pub post_form: Option<(String, String)>,
    pub reply_input: String,
    pub draft: Option<super::editor::Draft>,
    pub lightbox: Option<String>,
    /// forum: filter by tag, search
    pub forum_tag: Option<u32>,
    pub forum_search: String,
    pub react_for: Option<(ChatKey, u64)>,
    pub avatar_preview: Option<egui::TextureHandle>,
    pub textures: HashMap<u32, (egui::TextureHandle, u64)>,
    pub stage: Option<u32>,
    pub fullscreen: bool,
    /// the live is shown in its own window
    pub live_popout: bool,
    /// computers: the server's home page is on the right (not a chat)
    pub home_open: bool,
    /// the home page being arranged by an admin (draft), and the card being dragged
    pub home_edit: Option<HomeLayout>,
    pub home_drag: Option<u32>,
    /// chat_view draws its own tabs (off where the chat dock or a page draws them)
    pub chat_tabs: bool,
    /// computers: the chat dock under the page — open or folded, its height, and
    /// which chat it shows (Room(0) = the voice room I'm in)
    pub dock_open: bool,
    pub dock_h: f32,
    pub dock_key: DockKey,
    /// how the server was last noted on screen (see remember_view)
    view_saved: crate::config::ServerView,
    view_check: f64,
    /// admins' alerts that I haven't closed yet, the one popping up now, and the
    /// form to send one
    pub alerts: Vec<(String, String, u64)>,
    pub alert_popup: Option<(String, String)>,
    pub alert_form: Option<String>,
    /// "delete this page?" (its channel id)
    pub page_delete: Option<u32>,
    /// "make them SUPERADMIN?": identity, name, the groups to send
    pub super_confirm: Option<(String, String, Vec<u32>)>,
    /// "remove from your friends?": identity, name
    pub unfriend_confirm: Option<(String, String)>,
    /// chat: editing one of my messages (chat, message id, its picture)
    pub chat_edit: Option<(ChatKey, u64, Option<String>)>,
    /// chat: replying to (name, a bit of the text)
    pub chat_reply: Option<(String, String)>,
    paste_down: bool,
    ctx_time: f64,
    /// profile card: who, where it was opened
    pub profile: Option<(u32, egui::Pos2)>,
    pub profile_opened_at: f64,
    /// key of the server I'm connected to (stays set while I look at the home screen)
    pub live_key: Option<String>,
    /// last section open in Options
    pub options_last: SettingsTab,
    friend_check: f64,
    /// light links to my servers for talking to friends (server key → link)
    pub links: HashMap<String, super::friends_chat::FriendLink>,
    /// friend conversations (friend ID → lines), this session
    pub dms: HashMap<String, Vec<super::friends_chat::DmLine>>,
    /// private and friend chats kept on this computer
    pub chatlog: crate::chatlog::ChatLog,
    /// chat pop-ups, newest first
    pub popups: Vec<super::friends_chat::Popup>,
    pub popup_min: std::collections::HashSet<super::friends_chat::Popup>,
    pub popup_unread: HashMap<super::friends_chat::Popup, u32>,
    pub popup_input: HashMap<super::friends_chat::Popup, String>,
    pub popup_focus: Option<super::friends_chat::Popup>,
    /// how each friend's last message reached me: None = the server I'm in, Some(link key)
    pub dm_route: HashMap<String, Option<String>>,
    /// lost the server: reconnecting quietly to the same room
    pub reconnect: Option<Reconnect>,
    /// show "you were moved to the backup server"
    pub backup_notice: bool,
    /// asking "clear this whole chat?"
    pub confirm_clear: Option<ChatScope>,
    /// in an away room: (mic, sound) as they were before, to put back on leaving
    pub afk_saved: Option<(bool, bool)>,
    /// my mic before a listen-only room muted it
    pub listen_saved: Option<bool>,
    /// a server we know showed a different key: (bookmark, new key hex)
    pub key_changed: Option<(crate::config::Bookmark, String)>,
    status_check: f64,
    /// phones: the back button was pressed and nobody used it yet
    pub back: bool,
    /// phones: the chat page is open (else the room list)
    pub m_chat: bool,
    /// "New profile" name being typed
    pub new_profile: Option<String>,
    /// "Remove profile?" for this profile id
    pub confirm_remove_profile: Option<String>,
    /// "Who's using SPEAK2MUCH?" at start
    pub ask_profile: bool,
    /// phones: a section of Options is open (else the list of sections)
    pub m_opts_open: bool,
    /// phones: the friends tab of the home page
    pub m_friends: bool,
    /// phones: last permission/link check, microphone allowed, call notification shown
    android_check: f64,
    mic_ok: bool,
    in_call_shown: bool,
    /// "Join this server?" for an invite link: (address, code, nickname)
    pub invite_ask: Option<(String, String, String)>,
    /// the bookmark (key) connected with an invite; its invite is dropped once in
    pub invite_used: Option<String>,
    /// a bot's new token, shown once: (bot name, token)
    pub bot_token: Option<(String, String)>,
    /// the status editor is open
    pub status_edit: Option<(String, u64)>,
    /// search box: (query, results from the server for that query)
    pub search: Option<(String, Option<(String, Vec<(ChatScope, ChatMessage)>)>)>,
    pub search_sent: String,
    /// a game is in front (for the overlay)
    pub game_front: bool,
    pub game_front_check: f64,
    /// when a game was last seen in front (the overlays wait a bit before hiding)
    pub game_seen_at: f64,
    /// when the overlay windows were last put back on top
    pub overlay_kept: f64,
    pub overlay_status: super::overlay::OverlayStatus,
    pub overlay_size: egui::Vec2,
    /// the program in front, as the overlays see it (for Options)
    pub front_name: String,
    /// when the overlays last showed or hid, and what was in front
    pub overlay_log: std::collections::VecDeque<String>,
    /// a game was in exclusive full screen at the last look / we said so already
    pub exclusive_seen: bool,
    pub exclusive_warned: bool,
    /// entering a server: logo splash (start, server key)
    pub enter_anim: Option<(Instant, String)>,
    /// friend ID typed on the home screen
    pub friend_input: String,
    /// game status: last game seen in front, and what the server knows
    game_seen: Option<(String, std::time::Instant)>,
    game_sent: String,
    game_check: Option<std::time::Instant>,
    pub capturing_hotkey: Option<HotkeyAction>,
    pub ctx: egui::Context,
    pub selected: Sel,
    pub mascot: Option<egui::TextureHandle>,
    /// grain tile of the SPEAK2MUCH theme
    pub brand_grain: Option<egui::TextureHandle>,
    /// shown for servers without their own logo
    pub server_logo: Option<egui::TextureHandle>,
    /// [for light theme, for dark theme]
    pub wordmark: [Option<egui::TextureHandle>; 2],
    pub update: Option<crate::updater::UpdateInfo>,
    pub update_progress: Option<f32>,
    pub update_dialog: bool,
    upd_rx: Receiver<crate::updater::UpdateEvent>,
    upd_tx: Sender<crate::updater::UpdateEvent>,
    manual_check: bool,
    first_frame: bool,
    pub tray: crate::tray::Tray,
    hwnd: Option<isize>,
    /// the user chose Quit (tray) or closing really closes
    quitting: bool,
    tray_tried: bool,
    /// overlay hidden with its hotkey (until shown again)
    pub overlay_hidden: bool,
    /// performance overlay: the numbers, and whether anyone needs them now
    #[cfg(not(target_os = "android"))]
    pub stats: Option<crate::stats::SharedStats>,
    #[cfg(not(target_os = "android"))]
    pub stats_wanted: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub overlay_data: super::overlay::SharedOverlay,
    start_minimized: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, start_minimized: bool) -> Self {
        // which profile (several people can share this PC)
        let profiles = crate::config::Profiles::load();
        crate::config::set_profile(&profiles.active);
        let s = Settings::load();
        crate::i18n::set_language(&s.language);
        let ctx = cc.egui_ctx.clone();
        crate::links::listen(ctx.clone());
        theme::install_system_font(&ctx);
        theme::apply(&ctx, s.theme_kind(), s.ui_scale, s.compact);
        let app_onboarded = s.onboarded;

        let mut audio = AudioEngine::new(AudioCfg::from(&s));
        for (tone, _) in crate::audio::Tone::CUSTOM {
            if let Some(p) = s.custom_sounds.get(tone.key()) {
                if let Err(e) = audio.set_custom_sound(tone, Some(p)) {
                    log::warn!("sound {p}: {e}");
                }
            }
        }
        let c2 = ctx.clone();
        audio.set_repaint(move || c2.request_repaint());
        audio.start(s.input_device.as_deref(), s.output_device.as_deref());

        #[cfg(windows)]
        let hwnd = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            cc.window_handle().ok().and_then(|h| match h.as_raw() {
                RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
                _ => None,
            })
        };
        #[cfg(not(windows))]
        let hwnd: Option<isize> = None;
        let tray = if s.tray_icon {
            let c4 = ctx.clone();
            crate::tray::Tray::new(hwnd, move || c4.request_repaint())
        } else {
            crate::tray::Tray::new(None, || {})
        };
        let (hk_tx, hk_rx) = unbounded();
        let c3 = ctx.clone();
        let hotkeys = Hotkeys::start(audio.shared.clone(), hk_tx, move || c3.request_repaint());
        hotkeys.set(s.hotkeys.clone(), s.exact_hotkeys);

        let (net_tx, net_rx) = unbounded();
        let (st_tx, st_rx) = unbounded();
        let devices_applied = (s.input_device.clone(), s.output_device.clone());
        let (upd_tx, upd_rx) = unbounded();
        let load = |name: &str, bytes: &[u8]| {
            image::load_from_memory(bytes).ok().map(|i| {
                let i = i.to_rgba8();
                ctx.load_texture(
                    name,
                    egui::ColorImage::from_rgba_unmultiplied(
                        [i.width() as usize, i.height() as usize],
                        i.as_raw(),
                    ),
                    egui::TextureOptions::LINEAR,
                )
            })
        };
        let mascot = load("mascot", include_bytes!("../../assets/mascot.png"));
        let wordmark = [
            load(
                "wordmark-light",
                include_bytes!("../../assets/wordmark-light-ui.png"),
            ),
            load(
                "wordmark-dark",
                include_bytes!("../../assets/wordmark-dark-ui.png"),
            ),
        ];
        let server_logo = load(
            "server-default",
            include_bytes!("../../assets/server-default.png"),
        );
        let mut app = Self {
            pal: Palette::current(),
            saved: s.clone(),
            s,
            last_save: Instant::now(),
            audio,
            devices_applied,
            devices: audio::list_devices(),
            default_devices: audio::default_device_names(),
            hotkeys,
            hk_rx,
            net_rx,
            net_tx,
            st_rx,
            st_tx,
            conn: None,
            pending_addr: None,
            sess: None,
            p2p: None,
            connecting: None,
            mic_muted: false,
            speaker_muted: false,
            away: false,
            mic_muted_by_lock: false,
            last_lock_check: Instant::now(),
            page: if app_onboarded {
                Page::Home
            } else {
                Page::Onboarding(0)
            },
            options: None,
            dir: crate::servers::Directory::new(),
            transition: None,
            live_h: 260.0,
            live_max: 600.0,
            net_prev: (0, 0),
            inspect: None,
            firewall: None,
            firewall_rx: None,
            firewall_checked: false,
            connect_form: None,
            onboard_server: None,
            password_prompt: None,
            poke_form: None,
            picker: None,
            picked: None,
            toasts: vec![],
            stream_requests: vec![],
            chat_input: String::new(),
            chat_inputs: HashMap::new(),
            active_chat: ChatKey::Room(0),
            welcome: String::new(),
            uploads: vec![],
            uploading: None,
            pick_rx: None,
            file_ups: vec![],
            file_downs: HashMap::new(),
            next_upload: 1,
            files_pick: None,
            last_download: None,
            file_rename: None,
            file_filter: String::new(),
            drag_room: None,
            window_checks: 0,
            live_src: None,
            live_focus: None,
            preview_hidden: false,
            drag_user: None,
            user_drop: None,
            drop_target: None,
            chat_image: None,
            room_form: None,
            admin: None,
            ban_form: None,
            ban_by: (true, true, false),
            key_form: None,
            post_form: None,
            reply_input: String::new(),
            draft: None,
            lightbox: None,
            forum_tag: None,
            forum_search: String::new(),
            react_for: None,
            avatar_preview: None,
            textures: HashMap::new(),
            stage: None,
            fullscreen: false,
            live_popout: false,
            home_open: true,
            home_edit: None,
            home_drag: None,
            chat_tabs: true,
            dock_open: false,
            dock_h: 300.0,
            dock_key: DockKey::Chat(ChatKey::Room(0)),
            view_saved: Default::default(),
            view_check: 0.0,
            alerts: vec![],
            alert_popup: None,
            alert_form: None,
            page_delete: None,
            super_confirm: None,
            unfriend_confirm: None,
            chat_edit: None,
            chat_reply: None,
            paste_down: false,
            ctx_time: 0.0,
            profile: None,
            profile_opened_at: 0.0,
            live_key: None,
            options_last: SettingsTab::Account,
            friend_check: 0.0,
            links: HashMap::new(),
            dms: HashMap::new(),
            chatlog: crate::chatlog::ChatLog::default(),
            popups: vec![],
            popup_min: Default::default(),
            popup_unread: HashMap::new(),
            popup_input: HashMap::new(),
            popup_focus: None,
            dm_route: HashMap::new(),
            reconnect: None,
            backup_notice: false,
            confirm_clear: None,
            afk_saved: None,
            listen_saved: None,
            key_changed: None,
            status_check: 0.0,
            m_chat: false,
            back: false,
            m_friends: false,
            m_opts_open: false,
            new_profile: None,
            confirm_remove_profile: None,
            ask_profile: profiles.ask_on_start && profiles.list.len() > 1,
            android_check: 0.0,
            mic_ok: false,
            in_call_shown: false,
            invite_ask: None,
            invite_used: None,
            bot_token: None,
            status_edit: None,
            search: None,
            search_sent: String::new(),
            game_front: false,
            game_front_check: 0.0,
            game_seen_at: -100.0,
            overlay_kept: 0.0,
            overlay_status: Default::default(),
            overlay_size: egui::Vec2::ZERO,
            front_name: String::new(),
            overlay_log: Default::default(),
            exclusive_seen: false,
            exclusive_warned: false,
            enter_anim: None,
            friend_input: String::new(),
            game_seen: None,
            game_sent: String::new(),
            game_check: None,
            capturing_hotkey: None,
            ctx,
            selected: Sel::Server,
            mascot,
            brand_grain: None,
            server_logo,
            wordmark,
            update: None,
            update_progress: None,
            update_dialog: false,
            upd_rx,
            upd_tx,
            manual_check: false,
            first_frame: true,
            tray,
            hwnd,
            quitting: false,
            tray_tried: true,
            overlay_hidden: false,
            #[cfg(not(target_os = "android"))]
            stats: None,
            #[cfg(not(target_os = "android"))]
            stats_wanted: None,
            overlay_data: Default::default(),
            start_minimized,
        };
        app.load_chatlog();
        if app.s.check_updates {
            crate::updater::check(app.upd_tx.clone(), app.wake());
        }
        if app.s.auto_connect {
            if let Some(bm) = app.s.last_connection.clone() {
                app.connect(bm);
            }
        }
        app
    }

    pub fn toast(&mut self, text: impl Into<String>, kind: ToastKind) {
        self.toasts.push(Toast {
            text: text.into(),
            kind,
            until: Instant::now() + Duration::from_secs(5),
        });
        if self.toasts.len() > 5 {
            self.toasts.remove(0);
        }
    }

    pub fn wake(&self) -> impl Fn() + Send + Sync + 'static {
        let c = self.ctx.clone();
        move || c.request_repaint()
    }

    pub fn flash(&self) {
        if !self.ctx.input(|i| i.viewport().focused.unwrap_or(true)) {
            self.ctx
                .send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                    egui::UserAttentionType::Critical,
                ));
        }
    }

    // ------------------------------------------------------------------ connection
    pub fn connect(&mut self, bm: Bookmark) {
        self.disconnect(false);
        if bm.nickname.trim().is_empty() {
            self.toast(crate::i18n::t("Choose a nickname"), ToastKind::Warn);
            return;
        }
        let hello = ClientMsg::Hello {
            version: PROTOCOL_VERSION,
            nickname: bm.nickname.clone(),
            identity: self.s.identity.clone(),
            server_password: bm.server_password.clone(),
            admin_password: bm.admin_password.clone(),
        };
        self.connecting = Some(format!("{}:{}", bm.host, bm.port));
        self.live_key = Some(crate::servers::key_of(&bm));
        // a fresh channel: late events from the previous connection can't reach this one
        let (tx, rx) = unbounded();
        self.net_tx = tx;
        self.net_rx = rx;
        self.conn = Some(net::connect(
            bm.host.trim().to_string(),
            bm.port,
            Some(bm.backup.clone()).filter(|b| !b.trim().is_empty()),
            hello,
            self.net_tx.clone(),
            self.wake(),
        ));
        self.s.nickname = bm.nickname.clone();
        self.s.last_connection = Some(bm);
    }

    pub fn disconnect(&mut self, notify: bool) {
        if let Some(c) = self.conn.take() {
            c.close();
        }
        let was = self.sess.is_some();
        self.teardown();
        if notify && was {
            self.audio.play_tone(Tone::Disconnected);
        }
    }

    /// Remember a server's key the first time; if it ever changes, stop and ask.
    /// Returns false when the connection was dropped.
    fn check_server_key(&mut self, key: &[u8]) -> bool {
        let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
        let Some(bm) = self.s.last_connection.clone() else {
            return true;
        };
        let same = |b: &crate::config::Bookmark| {
            b.host.trim().eq_ignore_ascii_case(bm.host.trim()) && b.port == bm.port
        };
        let known = self
            .s
            .bookmarks
            .iter()
            .find(|b| same(b) && !b.server_key.is_empty())
            .map(|b| b.server_key.clone());
        match known {
            Some(k) if k != hex => {
                // someone else answers at this address — or the server was reinstalled
                self.key_changed = Some((bm, hex));
                self.reconnect = None;
                self.disconnect(false);
                false
            }
            Some(_) => true,
            None => {
                for b in self.s.bookmarks.iter_mut().filter(|b| same(b)) {
                    b.server_key = hex.clone();
                }
                self.s.save();
                true
            }
        }
    }

    /// Trust the new key shown in the warning and connect.
    pub fn trust_new_key(&mut self) {
        if let Some((bm, hex)) = self.key_changed.take() {
            for b in
                self.s.bookmarks.iter_mut().filter(|b| {
                    b.host.trim().eq_ignore_ascii_case(bm.host.trim()) && b.port == bm.port
                })
            {
                b.server_key = hex.clone();
            }
            self.s.save();
            self.connect(bm);
        }
    }

    fn teardown(&mut self) {
        *self.audio.shared.voice_key.lock() = None;
        self.audio.set_cfg(AudioCfg::from(&self.s));
        // leaving the server from an away room: mic and sound as they were
        if let Some((mic, spk)) = self.afk_saved.take() {
            self.mic_muted = mic;
            self.speaker_muted = spk;
            self.sync_audio_flags();
        }
        if self.page == Page::Server {
            self.page = Page::Home;
        }
        self.transition = None;
        self.audio.detach();
        self.p2p = None;
        self.sess = None;
        self.live_key = None;
        self.connecting = None;
        self.pending_addr = None;
        self.textures.clear();
        self.stage = None;
        self.fullscreen = false;
        self.stream_requests.clear();
        self.picked = None;
    }

    /// Use another profile: leave the server, save this one, load the other one
    /// (a new profile starts with its own new identity and the first-start steps).
    pub fn switch_profile(&mut self, id: &str) {
        if id == crate::config::profile() {
            return;
        }
        self.disconnect(false);
        self.s.save();
        self.last_save = Instant::now() + Duration::from_secs(7200); // nothing pending for the old one
        let mut ps = crate::config::Profiles::load();
        ps.active = id.to_string();
        ps.save();
        crate::config::set_profile(id);
        let new = Settings::load();
        new.save();
        // `saved` keeps the old settings, so the next frame applies every difference
        // (theme, language, devices, hotkeys…)
        self.s = new;
        self.links.clear();
        self.dms.clear();
        self.load_chatlog();
        self.popups.clear();
        self.options = None;
        self.page = if self.s.onboarded {
            Page::Home
        } else {
            Page::Onboarding(0)
        };
        let name = ps
            .list
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.name.clone())
            .unwrap_or_default();
        let shown = if name.is_empty() {
            self.s.nickname.clone()
        } else {
            name
        };
        self.toast(crate::tr!("Profile: {}", shown), ToastKind::Info);
    }

    /// Phones: microphone permission, links the app was opened with, and the
    /// "in a voice room" notification that keeps voice going in the background.
    #[cfg(target_os = "android")]
    fn android_tick(&mut self, ctx: &egui::Context) {
        if crate::android::take_back() {
            self.back = true;
        }
        let now = ctx.input(|i| i.time);
        if now - self.android_check > 1.0 {
            self.android_check = now;
            if !self.mic_ok && crate::android::has_mic_permission() {
                // granted after start: open the microphone now
                self.mic_ok = true;
                let d = self.devices_applied.clone();
                self.audio.start(d.0.as_deref(), d.1.as_deref());
            }
            if let Some(l) = crate::android::take_link() {
                self.open_invite(&l);
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        let in_call = self.sess.is_some() || self.reconnect.is_some();
        if in_call != self.in_call_shown {
            self.in_call_shown = in_call;
            crate::android::set_in_call(in_call);
        }
    }

    /// The phone's back button (Escape when trying the phone layout on a PC).
    pub fn take_back(&mut self, ctx: &egui::Context) -> bool {
        if std::mem::take(&mut self.back) {
            return true;
        }
        !cfg!(target_os = "android")
            && crate::mobile()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    }

    /// An invite link (from Windows, the chat or pasted): ask before joining.
    pub fn open_invite(&mut self, link: &str) {
        match parse_invite_link(link) {
            Some((addr, code)) => {
                self.invite_ask = Some((addr, code, self.s.nickname.clone()));
                self.ctx
                    .send_viewport_cmd(egui::ViewportCommand::Visible(true));
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            None => self.toast(
                crate::i18n::t("That isn't a SPEAK2MUCH invite link"),
                ToastKind::Warn,
            ),
        }
    }

    /// Joins with an invite: the server goes on my list (if it isn't there) and
    /// the invite stands in for the password this one time.
    pub fn join_by_invite(&mut self, addr: &str, code: &str, nickname: &str) {
        let (host, port) = split_addr(addr);
        let key = format!("{host}:{port}");
        let idx = self
            .s
            .bookmarks
            .iter()
            .position(|b| crate::servers::key_of(b) == key);
        let mut bm = match idx {
            Some(i) => self.s.bookmarks[i].clone(),
            None => {
                let b = Bookmark {
                    label: String::new(),
                    host: host.clone(),
                    port,
                    nickname: nickname.to_string(),
                    server_password: String::new(),
                    admin_password: String::new(),
                    server_key: String::new(),
                    backup: String::new(),
                };
                self.s.bookmarks.push(b.clone());
                self.s.save();
                b
            }
        };
        if !nickname.trim().is_empty() {
            bm.nickname = nickname.trim().to_string();
        }
        bm.server_password = format!("{INVITE_PREFIX}{code}");
        self.invite_used = Some(key);
        self.connect(bm);
    }

    /// Audio settings, plus what the room I'm in asks for (push-to-talk rooms).
    pub fn sync_audio_cfg(&mut self) {
        let mut cfg = AudioCfg::from(&self.s);
        if self.room_wants_ptt() {
            cfg.ptt = true;
        }
        self.audio.set_cfg(cfg);
    }

    /// Does the room I'm in require push-to-talk?
    pub fn room_wants_ptt(&self) -> bool {
        self.sess
            .as_ref()
            .and_then(|s| s.channels.get(&s.my_channel()))
            .map(|c| c.opts.ptt_only)
            .unwrap_or(false)
    }

    /// My status: send it, and clear it when its time is up.
    pub fn update_status(&mut self, now_unix: u64) {
        if self.s.status_until > 0
            && now_unix >= self.s.status_until
            && !self.s.status_text.is_empty()
        {
            self.s.status_text.clear();
            self.s.status_until = 0;
            self.s.save();
            self.send(ClientMsg::SetStatus {
                text: String::new(),
            });
        }
    }

    pub fn set_status(&mut self, text: String, minutes: u64) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.s.status_text = text.trim().chars().take(60).collect();
        self.s.status_until = if minutes == 0 || self.s.status_text.is_empty() {
            0
        } else {
            now + minutes * 60
        };
        self.s.save();
        let t = self.s.status_text.clone();
        self.send(ClientMsg::SetStatus { text: t });
    }

    /// Away rooms mute mic and sound while I'm in them; leaving puts them back.
    /// Listen-only rooms mute the mic of those who may not talk there.
    pub fn apply_afk_room(&mut self) {
        self.sync_audio_cfg();
        let listen_only = self
            .sess
            .as_ref()
            .and_then(|s| s.channels.get(&s.my_channel()).map(|c| !s.may_talk(c)))
            .unwrap_or(false);
        match (listen_only, self.listen_saved) {
            (true, None) => {
                self.listen_saved = Some(self.mic_muted);
                self.mic_muted = true;
                self.sync_audio_flags();
                self.send_state();
                self.toast(
                    crate::i18n::t("In this room you can only listen: your mic is off"),
                    ToastKind::Info,
                );
            }
            (false, Some(mic)) => {
                self.listen_saved = None;
                self.mic_muted = mic;
                self.sync_audio_flags();
                self.send_state();
            }
            _ => {}
        }
        let afk = self
            .sess
            .as_ref()
            .and_then(|s| s.channels.get(&s.my_channel()))
            .map(|c| c.opts.afk)
            .unwrap_or(false);
        match (afk, self.afk_saved) {
            (true, None) => {
                self.afk_saved = Some((self.mic_muted, self.speaker_muted));
                self.mic_muted = true;
                self.speaker_muted = true;
                self.sync_audio_flags();
                self.send_state();
                self.toast(
                    crate::i18n::t("Away room: your mic and sound are muted"),
                    ToastKind::Info,
                );
            }
            (false, Some((mic, spk))) => {
                self.afk_saved = None;
                self.mic_muted = mic;
                self.speaker_muted = spk;
                self.sync_audio_flags();
                self.send_state();
            }
            _ => {}
        }
    }

    pub fn send(&self, m: ClientMsg) {
        if let Some(c) = &self.conn {
            c.send(m);
        }
    }

    fn send_state(&self) {
        self.send(ClientMsg::SetState {
            input_muted: self.mic_muted,
            output_muted: self.speaker_muted,
            away: self.away,
            away_message: if self.away {
                self.s.away_message.clone()
            } else {
                String::new()
            },
        });
    }

    fn sync_audio_flags(&self) {
        let sh = &self.audio.shared;
        sh.mic_muted.store(self.mic_muted, Ordering::Relaxed);
        sh.speaker_muted
            .store(self.speaker_muted, Ordering::Relaxed);
    }

    fn refresh_user_gains(&self) {
        let Some(sess) = &self.sess else { return };
        let mut g = self.audio.shared.user_gain.write();
        g.clear();
        for c in sess.clients.values() {
            if let Some(v) = self.s.user_volumes.get(&c.identity) {
                g.insert(c.id, *v);
            }
        }
    }

    fn sys_line(&mut self, key: ChatKey, text: impl Into<String>) {
        let active = self.active_chat;
        if let Some(s) = self.sess.as_mut() {
            s.push_line(
                key,
                ChatLine::System {
                    ts: unix_now(),
                    text: text.into(),
                },
                active,
            );
        }
    }

    // ------------------------------------------------------------------ events
    fn poll_events(&mut self) {
        while let Ok(ev) = self.net_rx.try_recv() {
            match ev {
                NetEvent::Connected {
                    server_addr,
                    server_key,
                } => {
                    self.pending_addr = Some(server_addr);
                    if !self.check_server_key(&server_key) {
                        continue;
                    }
                }
                NetEvent::Ping(ms) => {
                    if let Some(s) = self.sess.as_mut() {
                        s.ping = ms;
                    }
                    // report the round trip and incoming voice loss (shown to admins)
                    let sh = &self.audio.shared;
                    let (got, lost) = (
                        sh.rx_packets.load(Ordering::Relaxed),
                        sh.rx_lost.load(Ordering::Relaxed),
                    );
                    let (pg, pl) = self.net_prev;
                    self.net_prev = (got, lost);
                    let (dg, dl) = (got.saturating_sub(pg), lost.saturating_sub(pl));
                    let pct = if dg + dl > 0 {
                        dl as f32 * 100.0 / (dg + dl) as f32
                    } else {
                        0.0
                    };
                    self.send(ClientMsg::NetStats {
                        rtt_ms: ms,
                        voice_loss_pct: pct,
                    });
                }
                NetEvent::Disconnected(reason) => {
                    // connection lost (not a kick or a ban): reconnect quietly to the same room
                    let transport = reason == crate::net::RECONNECT
                        || reason.starts_with("Connection")
                        || reason.starts_with("Could not connect")
                        || reason.starts_with("Timed out");
                    let mine = self.conn.is_none();
                    if transport && !mine && (self.sess.is_some() || self.reconnect.is_some()) {
                        let room = self
                            .sess
                            .as_ref()
                            .and_then(|s| s.me().map(|m| m.channel_id));
                        let bm = self.s.last_connection.clone();
                        if self.reconnect.is_none() {
                            if let Some(bm) = bm {
                                self.reconnect = Some(Reconnect {
                                    bm,
                                    room: room.unwrap_or(0),
                                    since: Instant::now(),
                                    next_try: Instant::now() + Duration::from_millis(300),
                                });
                            }
                        }
                        if self.reconnect.is_some() {
                            self.conn = None;
                            self.teardown();
                            continue;
                        }
                    }
                    let had = self.sess.is_some() || self.connecting.is_some();
                    if self.conn.is_some() && had {
                        if self.sess.is_some() {
                            self.audio.play_tone(Tone::Disconnected);
                        }
                        self.toast(crate::i18n::t_dyn(&reason), ToastKind::Warn);
                    }
                    self.conn = None;
                    self.teardown();
                }
                NetEvent::Msg(m) => self.on_server(m),
            }
        }
        while let Ok(ev) = self.st_rx.try_recv() {
            match ev {
                StreamEvent::PeerConnected {
                    peer,
                    role,
                    addr,
                    relay,
                } => {
                    let name = self
                        .sess
                        .as_ref()
                        .map(|s| s.name_of(peer))
                        .unwrap_or_default();
                    match role {
                        PeerRole::Viewer => self.toast(
                            if relay {
                                crate::tr!("Watching {} through the server (no direct path)", name)
                            } else {
                                crate::tr!("Direct P2P connection to {} ({})", name, addr)
                            },
                            ToastKind::Ok,
                        ),
                        PeerRole::Streamer => {
                            self.audio.play_tone(Tone::Viewer);
                            self.toast(
                                crate::tr!("{} is watching your stream", name),
                                ToastKind::Info,
                            )
                        }
                    }
                }
                StreamEvent::PeerFailed { peer, role } => {
                    let name = self
                        .sess
                        .as_ref()
                        .map(|s| s.name_of(peer))
                        .unwrap_or_default();
                    if let Some(p) = &self.p2p {
                        p.remove_peer_by_id(peer, role);
                    }
                    if role == PeerRole::Viewer {
                        self.toast(crate::tr!("No P2P connection to {}. A NAT or firewall on one side is blocking direct UDP.", name), ToastKind::Warn);
                        self.send(ClientMsg::StreamUnwatch { streamer: peer });
                        if let Some(s) = self.sess.as_mut() {
                            s.watching.remove(&peer);
                        }
                        self.textures.remove(&peer);
                    }
                }
                StreamEvent::CaptureError(e) => {
                    self.toast(crate::tr!("Stream: {}", e), ToastKind::Warn);
                    if e.contains("Screen") || e.contains("Window") || e.contains("Encoder") {
                        self.stop_stream();
                    }
                }
            }
        }
        while let Ok(ev) = self.upd_rx.try_recv() {
            use crate::updater::UpdateEvent;
            match ev {
                UpdateEvent::Available(u) => {
                    self.toast(
                        crate::tr!("New version {} available", u.version),
                        ToastKind::Info,
                    );
                    self.update = Some(u);
                    self.update_dialog = true;
                }
                UpdateEvent::UpToDate => {
                    if self.manual_check {
                        self.toast(
                            crate::tr!(
                                "You're on the latest version ({})",
                                env!("CARGO_PKG_VERSION")
                            ),
                            ToastKind::Ok,
                        );
                    }
                }
                UpdateEvent::Progress(p) => self.update_progress = Some(p),
                UpdateEvent::Ready(path) => match crate::updater::run_installer(&path) {
                    Ok(()) => {
                        // really quit, even with "close to tray" on
                        self.quitting = true;
                        self.disconnect(false);
                        self.saved = self.s.clone();
                        self.saved.save();
                        self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    Err(e) => {
                        self.update_progress = None;
                        self.toast(e, ToastKind::Warn);
                    }
                },
                UpdateEvent::Error(e) => {
                    self.update_progress = None;
                    if self.manual_check {
                        self.toast(e, ToastKind::Warn);
                    }
                }
            }
            self.manual_check = false;
        }
        while let Ok(a) = self.hk_rx.try_recv() {
            match a {
                HotkeyAction::ToggleMic => self.do_action(Action::ToggleMic),
                HotkeyAction::ToggleSpeaker => self.do_action(Action::ToggleSpeaker),
                HotkeyAction::ToggleAway => self.do_action(Action::ToggleAway),
                HotkeyAction::ToggleStream => self.stop_stream(),
                HotkeyAction::ToggleOverlay => {
                    if !self.s.overlay.enabled {
                        self.s.overlay.enabled = true;
                        self.overlay_hidden = false;
                        self.s.save();
                    } else {
                        self.overlay_hidden = !self.overlay_hidden;
                    }
                }
                _ => {}
            }
        }
    }

    fn on_server(&mut self, m: ServerMsg) {
        let active = self.active_chat;
        match m {
            ServerMsg::Welcome {
                client_id,
                udp_token,
                server_name,
                welcome_message,
                is_admin,
                channels,
                clients,
                info,
                settings,
                groups,
                default_channel,
                ..
            } => {
                let addr = self
                    .pending_addr
                    .unwrap_or_else(|| "127.0.0.1:9987".parse().unwrap());
                self.connecting = None;
                // computers open on the server's home page
                self.home_open = true;
                self.home_edit = None;
                self.sess = Some(Session {
                    my_id: client_id,
                    server_name: server_name.clone(),
                    channels: channels.into_iter().map(|c| (c.id, c)).collect(),
                    clients: clients.into_iter().map(|c| (c.id, c)).collect(),
                    chats: HashMap::new(),
                    chat_order: vec![],
                    unread: HashMap::new(),
                    room_unread: HashMap::new(),
                    viewing: None,
                    forum: None,
                    files: None,
                    default_channel,
                    gate_shown: false,
                    groups,
                    settings,
                    members: vec![],
                    bans: vec![],
                    invites: vec![],
                    audit: vec![],
                    bots: vec![],
                    home: HomeLayout::default(),
                    previews: HashMap::new(),
                    ping: 0,
                    watching: BTreeSet::new(),
                    my_stream: None,
                    relay: info.relay,
                    info,
                    key: self
                        .s
                        .last_connection
                        .as_ref()
                        .map(|b| format!("{}:{}", b.host.trim(), b.port))
                        .unwrap_or_default(),
                });
                let relay = self.sess.as_ref().map(|s| s.relay).unwrap_or(false);
                self.active_chat = ChatKey::Room(0);
                self.restore_view();
                if let Err(e) = self.audio.attach(addr, udp_token) {
                    self.toast(crate::tr!("UDP voice: {}", e), ToastKind::Warn);
                }
                match P2p::start(
                    addr,
                    udp_token,
                    relay,
                    self.audio.shared.clone(),
                    self.st_tx.clone(),
                    self.wake(),
                ) {
                    Ok(p) => {
                        self.send(ClientMsg::P2pLocal {
                            addrs: p.local_addrs.clone(),
                        });
                        self.p2p = Some(p);
                    }
                    Err(e) => self.toast(crate::tr!("P2P unavailable: {}", e), ToastKind::Warn),
                }
                if self.s.auto_unmute_on_connect {
                    self.mic_muted = false;
                }
                self.sync_audio_flags();
                if self.mic_muted || self.speaker_muted || self.away {
                    self.send_state();
                }
                self.refresh_user_gains();
                self.audio.play_tone(Tone::Connected);
                self.sys_line(
                    ChatKey::Server,
                    crate::tr!(
                        "Connected to {}{}",
                        server_name,
                        if is_admin {
                            crate::i18n::t(" (admin)")
                        } else {
                            ""
                        }
                    ),
                );
                self.welcome = welcome_message;
                self.connect_form = None;
                self.page = Page::Server;
                // the backup sends OnBackup right after this; the main server doesn't
                self.backup_notice = false;
                // in with an invite: from now on the server knows me, no password needed
                if let Some(k) = self.invite_used.take() {
                    for b in &mut self.s.bookmarks {
                        if crate::servers::key_of(b) == k
                            && b.server_password.starts_with(INVITE_PREFIX)
                        {
                            b.server_password.clear();
                        }
                    }
                    self.s.save();
                }
                if !self.s.status_text.is_empty() {
                    let t = self.s.status_text.clone();
                    self.send(ClientMsg::SetStatus { text: t });
                }
                // a soft entrance (not after a quiet reconnect)
                if self.reconnect.is_none() && !self.s.reduce_motion {
                    self.enter_anim = self.live_key.clone().map(|k| (Instant::now(), k));
                    self.transition = None;
                }
                // back after a drop: same room as before
                if let Some(r) = self.reconnect.take() {
                    if r.room != 0 {
                        self.send(ClientMsg::JoinChannel {
                            channel_id: r.room,
                            password: String::new(),
                        });
                    }
                }
                self.send(ClientMsg::Device(crate::os::device_info()));
                self.net_prev = (0, 0);
                if let Some(png) = crate::servers::load_avatar() {
                    self.send(ClientMsg::SetAvatar { data: png });
                }
                if !self.s.show_presence {
                    self.send(ClientMsg::SetPresence { hidden: true });
                }
                // the game status goes again to this server
                self.game_sent.clear();
                self.game_check = None;
            }
            ServerMsg::Error { message } => {
                self.toast(crate::i18n::t_dyn(&message), ToastKind::Warn)
            }
            ServerMsg::Disconnect { reason } => {
                self.toast(crate::i18n::t_dyn(&reason), ToastKind::Warn)
            }
            ServerMsg::ChannelAdded(c) | ServerMsg::ChannelUpdated(c) => {
                if let Some(s) = self.sess.as_mut() {
                    s.channels.insert(c.id, c);
                }
                // the room I'm in may have become (or stopped being) listen-only
                self.apply_afk_room();
            }
            ServerMsg::ChannelRemoved { id } => {
                if let Some(s) = self.sess.as_mut() {
                    s.channels.remove(&id);
                }
            }
            ServerMsg::ClientJoined(c) => {
                let mine = self
                    .sess
                    .as_ref()
                    .map(|s| s.my_channel() == c.channel_id)
                    .unwrap_or(false);
                if mine && self.s.sound_join_leave {
                    self.audio.play_tone(Tone::Join);
                }
                let name = c.nickname.clone();
                if let Some(s) = self.sess.as_mut() {
                    s.clients.insert(c.id, c);
                }
                // only those allowed see who comes and goes
                if self
                    .sess
                    .as_ref()
                    .map(|s| s.can(PERM_SEE_JOINS))
                    .unwrap_or(false)
                {
                    self.sys_line(ChatKey::Server, crate::tr!("{} joined the server", name));
                }
                self.refresh_user_gains();
            }
            ServerMsg::ClientUpdated(c) => {
                let Some(s) = self.sess.as_mut() else { return };
                let old = s.clients.insert(c.id, c.clone());
                let my = s.my_id;
                let my_ch = s.clients.get(&my).map(|m| m.channel_id).unwrap_or(0);
                if let Some(o) = old {
                    if o.channel_id != c.channel_id {
                        if c.id == my {
                            // the new room's chat opens; the old room's closes
                            s.chats.remove(&ChatKey::Room(o.channel_id));
                            self.active_chat = ChatKey::Room(0);
                            let s = self.sess.as_mut().unwrap();
                            let ch = s
                                .channels
                                .get(&c.channel_id)
                                .map(|c| c.name.clone())
                                .unwrap_or_default();
                            self.sys_line(
                                ChatKey::Room(c.channel_id),
                                crate::tr!("You joined {}", ch),
                            );
                            if let Some(s) = self.sess.as_mut() {
                                s.room_unread.remove(&c.channel_id);
                            }
                            if self.s.sound_join_leave {
                                self.audio.play_tone(Tone::Join);
                            }
                            self.apply_afk_room();
                        } else if self.s.sound_join_leave {
                            if c.channel_id == my_ch {
                                self.audio.play_tone(Tone::Join);
                            } else if o.channel_id == my_ch {
                                self.audio.play_tone(Tone::Leave);
                            }
                        }
                    }
                    if o.stream.is_some() && c.stream.is_none() {
                        self.textures.remove(&c.id);
                        if let Some(s) = self.sess.as_mut() {
                            s.watching.remove(&c.id);
                        }
                    }
                    if o.stream.is_none() && c.stream.is_some() && c.id != my {
                        self.toast(
                            crate::tr!("{} started streaming — click LIVE to watch", c.nickname),
                            ToastKind::Info,
                        );
                    }
                }
                if self
                    .stage
                    .map(|st| {
                        !self
                            .sess
                            .as_ref()
                            .map(|s| s.watching.contains(&st))
                            .unwrap_or(false)
                    })
                    .unwrap_or(false)
                {
                    self.stage = self
                        .sess
                        .as_ref()
                        .and_then(|s| s.watching.iter().next().copied());
                }
            }
            ServerMsg::ClientLeft { id, reason } => {
                let Some(s) = self.sess.as_mut() else { return };
                let mine = s.clients.get(&id).map(|c| c.channel_id) == Some(s.my_channel());
                let name = s.name_of(id);
                s.clients.remove(&id);
                s.watching.remove(&id);
                self.textures.remove(&id);
                if mine && self.s.sound_join_leave {
                    self.audio.play_tone(Tone::Leave);
                }
                if self
                    .sess
                    .as_ref()
                    .map(|s| s.can(PERM_SEE_JOINS))
                    .unwrap_or(false)
                {
                    self.sys_line(ChatKey::Server, crate::tr!("{} left ({})", name, reason));
                }
                if let Some(p) = &self.p2p {
                    p.remove_peer_by_id(id, PeerRole::Viewer);
                    p.remove_peer_by_id(id, PeerRole::Streamer);
                }
                self.audio
                    .shared
                    .mixer
                    .lock()
                    .clear(audio::Source::Voice(id));
            }
            ServerMsg::Chat { scope, msg } => {
                let Some(s) = self.sess.as_mut() else { return };
                let key = match scope {
                    ChatScope::Server => ChatKey::Server,
                    ChatScope::Channel(c) => ChatKey::Room(c),
                    ChatScope::Private(o) => ChatKey::Private(o),
                };
                let mine = msg.from == s.my_id;
                if matches!(key, ChatKey::Private(_)) && !mine && !self.s.allow_private_messages {
                    return;
                }
                // the room tab counts as "active" for whichever room it shows
                let active = if matches!(active, ChatKey::Room(_)) {
                    s.room_key()
                } else {
                    active
                };
                let from = msg.from;
                if let ChatKey::Private(o) = key {
                    // keep it on this computer, with whom (by identity) and where
                    let who = s
                        .clients
                        .get(&o)
                        .map(|c| c.identity.clone())
                        .unwrap_or_default();
                    let (server, saved) = (s.key.clone(), msg.clone());
                    if !s.chats.contains_key(&key) {
                        self.restore_private(o);
                    }
                    self.chatlog.add_private(
                        &server,
                        &who,
                        crate::chatlog::SavedMsg { mine, msg: saved },
                    );
                }
                let Some(s) = self.sess.as_mut() else { return };
                s.push_line(key, ChatLine::Msg(msg), active);
                // a private message I'm not looking at: pop it up
                if !mine && matches!(key, ChatKey::Private(_)) {
                    let looking = self.page == Page::Server && self.active_chat == key;
                    let p = super::friends_chat::Popup::Server(from);
                    if !looking {
                        if !self.popups.contains(&p) {
                            self.open_popup(p.clone());
                        }
                        *self.popup_unread.entry(p).or_default() += 1;
                    }
                }
                if !mine {
                    if self.s.sound_message {
                        self.audio.play_tone(Tone::Message);
                    }
                    if self.s.flash_on_message {
                        self.flash();
                    }
                }
            }
            ServerMsg::ChatUpdated { scope, msg } => {
                let Some(s) = self.sess.as_mut() else { return };
                let key = match scope {
                    ChatScope::Server => ChatKey::Server,
                    ChatScope::Channel(c) => ChatKey::Room(c),
                    ChatScope::Private(o) => ChatKey::Private(o),
                };
                if let Some(v) = s.chats.get_mut(&key) {
                    for l in v.iter_mut() {
                        if let ChatLine::Msg(m) = l {
                            if m.id == msg.id {
                                *m = msg.clone();
                            }
                        }
                    }
                }
            }
            ServerMsg::ChatDeleted { scope, id } => {
                let Some(s) = self.sess.as_mut() else { return };
                let key = match scope {
                    ChatScope::Channel(c) => ChatKey::Room(c),
                    ChatScope::Server => ChatKey::Server,
                    ChatScope::Private(o) => ChatKey::Private(o),
                };
                if let Some(v) = s.chats.get_mut(&key) {
                    v.retain(|l| !matches!(l, ChatLine::Msg(m) if m.id == id));
                }
            }
            ServerMsg::History { scope, messages } => {
                let Some(s) = self.sess.as_mut() else { return };
                let key = match scope {
                    ChatScope::Channel(c) => ChatKey::Room(c),
                    ChatScope::Server => ChatKey::Server,
                    ChatScope::Private(o) => ChatKey::Private(o),
                };
                // keep local notices, replace messages with the server's copy
                let notices: Vec<ChatLine> = s
                    .chats
                    .remove(&key)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|l| matches!(l, ChatLine::System { .. }))
                    .collect();
                let mut v: Vec<ChatLine> = messages.into_iter().map(ChatLine::Msg).collect();
                v.extend(notices);
                v.sort_by_key(|l| l.ts());
                s.chats.insert(key, v);
            }
            ServerMsg::RoomActivity { channel } => {
                if let Some(s) = self.sess.as_mut() {
                    *s.room_unread.entry(channel).or_default() += 1;
                }
            }
            ServerMsg::Groups(g) => {
                if let Some(s) = self.sess.as_mut() {
                    s.groups = g;
                }
            }
            ServerMsg::Channels(list) => {
                if let Some(s) = self.sess.as_mut() {
                    s.channels = list.into_iter().map(|c| (c.id, c)).collect();
                    if s.viewing
                        .map(|v| !s.channels.contains_key(&v))
                        .unwrap_or(false)
                    {
                        s.viewing = None;
                        s.forum = None;
                    }
                }
            }
            ServerMsg::Members(m) => {
                if let Some(s) = self.sess.as_mut() {
                    s.members = m;
                }
            }
            ServerMsg::Bans(b) => {
                if let Some(s) = self.sess.as_mut() {
                    s.bans = b;
                }
            }
            ServerMsg::Invites(list) => {
                if let Some(s) = self.sess.as_mut() {
                    s.invites = list;
                }
            }
            ServerMsg::InviteCreated(i) => {
                if let Some(s) = self.sess.as_ref() {
                    let link = i.link(&s.key);
                    self.ctx.copy_text(link);
                    self.toast(
                        crate::i18n::t("Invite link copied: paste it to your friends"),
                        ToastKind::Ok,
                    );
                }
            }
            ServerMsg::Bots(list) => {
                if let Some(s) = self.sess.as_mut() {
                    s.bots = list;
                }
            }
            ServerMsg::BotToken { id, token } => {
                let name = self
                    .sess
                    .as_ref()
                    .and_then(|s| s.bots.iter().find(|b| b.id == id).map(|b| b.name.clone()))
                    .unwrap_or_default();
                self.bot_token = Some((name, token));
            }
            ServerMsg::Audit(list) => {
                if let Some(s) = self.sess.as_mut() {
                    s.audit = list;
                }
            }
            ServerMsg::BackupDone { name, bytes } => {
                self.toast(
                    crate::tr!("Backup saved: {} ({} KB)", name, bytes / 1024),
                    ToastKind::Ok,
                );
                self.send(ClientMsg::GetAudit);
            }
            ServerMsg::ForumList { channel, posts } => {
                if let Some(s) = self.sess.as_mut() {
                    match s.forum.as_mut() {
                        Some(f) if f.channel == channel => f.posts = posts,
                        _ => {
                            s.forum = Some(ForumView {
                                channel,
                                posts,
                                open: None,
                            })
                        }
                    }
                }
            }
            ServerMsg::ForumThread {
                channel,
                post,
                replies,
            } => {
                if let Some(s) = self.sess.as_mut() {
                    if let Some(f) = s.forum.as_mut().filter(|f| f.channel == channel) {
                        if f.open
                            .as_ref()
                            .map(|(p, _)| p.id == post.id)
                            .unwrap_or(false)
                        {
                            f.open = Some((post, replies));
                        }
                    }
                }
            }
            ServerMsg::Notice { text } => self.toast(crate::i18n::t_dyn(&text), ToastKind::Ok),
            ServerMsg::Friend {
                from_identity,
                from_name,
                note,
            } => {
                self.on_friend_note(from_identity, from_name, note);
            }
            ServerMsg::FriendChat {
                from_identity,
                from_name,
                text,
                poke,
            } => {
                self.dm_route.insert(friend_code(&from_identity), None);
                self.on_friend_chat(from_identity, from_name, text, poke);
            }
            ServerMsg::MessengerReady
            | ServerMsg::Standby
            | ServerMsg::MirrorFile { .. }
            | ServerMsg::MirrorRemove { .. }
            | ServerMsg::MirrorPull
            | ServerMsg::MirrorPing => {}
            ServerMsg::SearchResults { query, hits } => {
                if let Some((_, res)) = self.search.as_mut() {
                    *res = Some((query, hits));
                }
            }
            ServerMsg::Mentioned { scope, msg } => {
                let key = match scope {
                    ChatScope::Server => ChatKey::Server,
                    ChatScope::Channel(c) => ChatKey::Room(c),
                    ChatScope::Private(o) => ChatKey::Private(o),
                };
                let reading = self.page == Page::Server
                    && (self.active_chat == key
                        || self
                            .sess
                            .as_ref()
                            .map(|s| s.room_key() == key)
                            .unwrap_or(false));
                if !reading || !self.ctx.input(|i| i.focused) {
                    let place = match scope {
                        ChatScope::Channel(c) => self
                            .sess
                            .as_ref()
                            .and_then(|s| s.channels.get(&c))
                            .map(|r| r.shown().to_string())
                            .unwrap_or_default(),
                        _ => crate::i18n::t("the server chat").to_string(),
                    };
                    self.audio.play_tone(Tone::Mention);
                    let snippet: String = msg.text.chars().take(60).collect();
                    self.toast(
                        crate::tr!("{} mentioned you in {}: {}", msg.from_name, place, snippet),
                        ToastKind::Info,
                    );
                    self.flash();
                }
            }
            ServerMsg::VoiceKey { key } => {
                *self.audio.shared.voice_key.lock() = Some(key);
                self.audio.shared.voice_ctr.store(0, Ordering::Relaxed);
            }
            ServerMsg::ChatCleared { scope, by } => {
                let key = match scope {
                    ChatScope::Server => ChatKey::Server,
                    ChatScope::Channel(c) => ChatKey::Room(c),
                    ChatScope::Private(o) => ChatKey::Private(o),
                };
                if let Some(s) = self.sess.as_mut() {
                    s.chats.remove(&key);
                    s.unread.remove(&key);
                }
                self.sys_line(key, crate::tr!("{} cleared the chat", by));
            }
            ServerMsg::OnBackup => {
                self.backup_notice = true;
            }
            ServerMsg::Announcement {
                channel,
                title,
                from_name,
            } => {
                let room = self
                    .sess
                    .as_ref()
                    .and_then(|s| s.channels.get(&channel))
                    .map(|c| c.shown().to_string())
                    .unwrap_or_default();
                self.toast(
                    crate::tr!("📢 {} in #{}: {}", from_name, room, title),
                    ToastKind::Poke,
                );
                if self.s.sound_poke {
                    self.audio.play_tone(Tone::Poke);
                }
                if self.s.flash_on_poke {
                    self.flash();
                }
            }
            ServerMsg::FileList {
                channel,
                files,
                used,
                quota,
            } => {
                if let Some(s) = self.sess.as_mut() {
                    s.files = Some(FilesView {
                        channel,
                        files,
                        used,
                        quota,
                    });
                }
            }
            ServerMsg::FileUploadAck {
                upload,
                received,
                done,
            } => {
                let Some(i) = self.file_ups.iter().position(|u| u.upload == upload) else {
                    return;
                };
                if done {
                    let u = self.file_ups.remove(i);
                    if received == u.total && received > 0 || (u.total == 0 && u.started) {
                        self.toast(crate::tr!("Uploaded {}", u.name), ToastKind::Ok);
                    }
                } else {
                    let u = &mut self.file_ups[i];
                    u.acked = received;
                    u.rate.note(received);
                }
            }
            ServerMsg::FileData {
                channel,
                file,
                name,
                total,
                offset,
                data,
            } => self.file_piece(channel, file, name, total, offset, data),
            ServerMsg::BackupAddress { addr } => {
                // remember where this server's backup is, for when it doesn't answer
                if let Some(key) = self.live_key.clone() {
                    let mut changed = false;
                    for b in self.s.bookmarks.iter_mut() {
                        if crate::servers::key_of(b) == key && b.backup != addr {
                            b.backup = addr.clone();
                            changed = true;
                        }
                    }
                    if let Some(b) = self.s.last_connection.as_mut() {
                        if crate::servers::key_of(b) == key {
                            b.backup = addr.clone();
                        }
                    }
                    if changed {
                        self.s.save();
                    }
                }
            }
            ServerMsg::OpenPage { channel } => {
                // a newcomer's welcome page (computers show pages next to the rooms;
                // phones have no pages)
                if !super::main_view::pages_in_list(&self.ctx) && !crate::mobile() {
                    self.do_action(Action::ViewRoom(channel));
                }
            }
            ServerMsg::Alert {
                from_name,
                text,
                ts,
            } => {
                self.audio.play_tone(Tone::Poke);
                self.alerts.push((from_name.clone(), text.clone(), ts));
                self.alert_popup = Some((from_name, text));
                self.ctx
                    .send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                        egui::UserAttentionType::Critical,
                    ));
            }
            ServerMsg::Home(h) => {
                if let Some(s) = self.sess.as_mut() {
                    s.home = h;
                }
            }
            ServerMsg::Previews(list) => {
                if let Some(s) = self.sess.as_mut() {
                    for p in list {
                        s.previews.insert(p.channel, p);
                    }
                }
            }
            ServerMsg::DefaultRoom { channel } => {
                if let Some(s) = self.sess.as_mut() {
                    s.default_channel = channel;
                }
            }
            ServerMsg::ServerUpdated { settings } => {
                if let Some(s) = self.sess.as_mut() {
                    s.server_name = settings.name.clone();
                    s.info.name = settings.name.clone();
                    s.info.logo = settings.logo.clone();
                    s.info.banner = settings.banner.clone();
                    s.settings = settings;
                }
            }
            ServerMsg::AssetStored { purpose, hash } => {
                self.uploads.retain(|(p, _)| *p != purpose);
                self.uploads.push((purpose, hash));
                self.uploading = None;
            }
            ServerMsg::Poke {
                from_name, text, ..
            } => {
                if !self.s.allow_pokes {
                    return;
                }
                self.toast(
                    crate::tr!(
                        "{} poked you{}",
                        from_name,
                        if text.is_empty() {
                            String::new()
                        } else {
                            format!(": {text}")
                        }
                    ),
                    ToastKind::Poke,
                );
                if self.s.sound_poke {
                    self.audio.play_tone(Tone::Poke);
                }
                if self.s.flash_on_poke {
                    self.flash();
                }
            }
            ServerMsg::StreamWatchRequest {
                viewer,
                viewer_name,
            } => {
                // friends-only live: let friends in, turn the rest away, no questions
                let friends_only = self
                    .sess
                    .as_ref()
                    .and_then(|s| s.my_stream.as_ref())
                    .map(|i| i.privacy == StreamPrivacy::Friends)
                    .unwrap_or(false);
                if friends_only {
                    let ident = self
                        .sess
                        .as_ref()
                        .and_then(|s| s.clients.get(&viewer))
                        .map(|c| c.identity.clone())
                        .unwrap_or_default();
                    let ok = self.is_friend(&ident);
                    self.send(ClientMsg::StreamDecision { viewer, accept: ok });
                    return;
                }
                self.stream_requests.retain(|(v, _)| *v != viewer);
                self.stream_requests.push((viewer, viewer_name));
                self.audio.play_tone(Tone::Message);
                self.flash();
            }
            ServerMsg::StreamPeer {
                peer,
                session,
                role,
                public_addr,
                local_addrs,
                key,
            } => {
                if let Some(p) = &self.p2p {
                    p.add_peer(peer, session, role, public_addr, local_addrs, key);
                }
            }
            ServerMsg::StreamPeerClosed { peer, session } => {
                if let Some(p) = &self.p2p {
                    p.remove_peer(session);
                }
                if let Some(s) = self.sess.as_mut() {
                    if s.watching.remove(&peer) {
                        self.textures.remove(&peer);
                    }
                }
            }
            ServerMsg::StreamDenied { streamer, reason } => {
                let name = self
                    .sess
                    .as_ref()
                    .map(|s| s.name_of(streamer))
                    .unwrap_or_default();
                self.toast(format!("{name}: {reason}"), ToastKind::Warn);
                if let Some(s) = self.sess.as_mut() {
                    s.watching.remove(&streamer);
                }
                if let Some(p) = &self.p2p {
                    p.remove_peer_by_id(streamer, PeerRole::Viewer);
                }
                self.textures.remove(&streamer);
            }
            ServerMsg::Pong { .. } | ServerMsg::Asset { .. } | ServerMsg::AssetMissing { .. } => {}
            ServerMsg::Details(d) => {
                if let Some((id, data, _)) = self.inspect.as_mut() {
                    if *id == d.id {
                        *data = Some(d);
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------ actions
    /// Opens a server the way it was left: the same page, the chat dock as it was.
    fn restore_view(&mut self) {
        let Some(key) = self.sess.as_ref().map(|s| s.key.clone()) else {
            return;
        };
        let Some(v) = self.s.views.get(&key).cloned() else {
            return;
        };
        let ids: std::collections::HashSet<u32> = self
            .sess
            .as_ref()
            .map(|s| s.channels.keys().copied().collect())
            .unwrap_or_default();
        let exists = |id: u32| ids.contains(&id);
        match v.viewing.filter(|id| exists(*id)) {
            Some(id) => self.do_action(Action::ViewRoom(id)),
            None if !v.home => self.home_open = false,
            None => {}
        }
        if v.dock_h >= 120.0 {
            self.dock_h = v.dock_h;
        }
        if let Some(r) = v.dock_room.filter(|r| *r == 0 || exists(*r)) {
            self.dock_key = DockKey::Chat(ChatKey::Room(r));
        }
        // after ViewRoom, which folds the dock
        self.dock_open = v.dock_open;
        self.view_saved = v;
    }

    /// Notes how the server is on screen (about once a second), for next time.
    fn remember_view(&mut self, now: f64) {
        if now - self.view_check < 1.0 {
            return;
        }
        self.view_check = now;
        let Some(s) = self.sess.as_ref() else { return };
        if s.key.is_empty() {
            return;
        }
        let v = crate::config::ServerView {
            viewing: s.viewing,
            home: self.home_open,
            dock_open: self.dock_open,
            dock_h: self.dock_h,
            dock_room: match self.dock_key {
                DockKey::Chat(ChatKey::Room(r)) => Some(r),
                _ => None,
            },
        };
        if v != self.view_saved {
            self.view_saved = v.clone();
            self.s.views.insert(s.key.clone(), v);
            self.s.save();
        }
    }

    pub fn do_action(&mut self, a: Action) {
        match a {
            Action::Join(id) => self.send(ClientMsg::JoinChannel {
                channel_id: id,
                password: String::new(),
            }),
            Action::JoinWithPassword(id, pw) => self.send(ClientMsg::JoinChannel {
                channel_id: id,
                password: pw,
            }),
            Action::AskPassword(id) => self.password_prompt = Some((id, String::new())),
            Action::NewChannel(parent) => {
                self.room_form = Some(super::room_settings::RoomForm::new_room(parent));
            }
            Action::EditChannel(id) => {
                if let Some(c) = self.sess.as_ref().and_then(|s| s.channels.get(&id)) {
                    self.room_form = Some(super::room_settings::RoomForm::edit(c));
                }
            }
            Action::SubmitChannel => {
                if let Some(f) = self.room_form.take() {
                    let can_hide = self
                        .sess
                        .as_ref()
                        .map(|s| s.can(PERM_ROOM_VISIBILITY))
                        .unwrap_or(false);
                    for m in f.into_messages(can_hide) {
                        self.send(m);
                    }
                }
            }
            Action::Send(m) => self.send(m),
            Action::ServerHome => {
                self.home_open = true;
                if let Some(s) = self.sess.as_mut() {
                    s.viewing = None;
                    s.forum = None;
                }
                self.send(ClientMsg::ViewRoom { channel: None });
            }
            Action::ViewRoom(id) => {
                self.home_open = false;
                // a page takes the right side back from an open chat
                self.dock_open = false;
                let Some(s) = self.sess.as_mut() else { return };
                let kind = s.channels.get(&id).map(|c| c.kind).unwrap_or_default();
                s.viewing = Some(id);
                s.room_unread.remove(&id);
                if kind != RoomKind::Forum {
                    s.forum = None;
                }
                if s.files.as_ref().map(|f| f.channel != id).unwrap_or(false) {
                    s.files = None;
                }
                self.file_filter.clear();
                self.active_chat = ChatKey::Room(id);
                self.options = None;
                self.send(if kind == RoomKind::Forum {
                    ClientMsg::ForumOpen { channel: id }
                } else {
                    ClientMsg::ViewRoom { channel: Some(id) }
                });
                if kind == RoomKind::Files {
                    self.send(ClientMsg::FilesOpen { channel: id });
                }
            }
            Action::CloseView => {
                self.home_open = false;
                if let Some(s) = self.sess.as_mut() {
                    s.viewing = None;
                    s.forum = None;
                }
                self.active_chat = ChatKey::Room(0);
                self.send(ClientMsg::ViewRoom { channel: None });
            }
            Action::Invite(link) => self.open_invite(&link),
            Action::OpenAdmin(tab) => {
                self.admin = Some(super::server_admin::AdminView::new(tab, self.sess.as_ref()));
                self.send(ClientMsg::ListMembers);
                self.send(ClientMsg::ListBans);
                if self
                    .sess
                    .as_ref()
                    .map(|s| s.can(PERM_INVITE))
                    .unwrap_or(false)
                {
                    self.send(ClientMsg::ListInvites);
                }
                if self
                    .sess
                    .as_ref()
                    .map(|s| s.can(PERM_AUDIT))
                    .unwrap_or(false)
                {
                    self.send(ClientMsg::GetAudit);
                }
                if self
                    .sess
                    .as_ref()
                    .map(|s| s.can(PERM_BOTS))
                    .unwrap_or(false)
                {
                    self.send(ClientMsg::ListBots);
                }
            }
            Action::Ban(id) => self.ban_form = Some((id, String::new(), 60)),
            Action::PrivilegeKey => self.key_form = Some(String::new()),
            Action::PickImage(purpose) => self.pick_image(purpose),
            Action::React(key, id, emoji) => {
                self.react_for = None;
                self.send(ClientMsg::React {
                    scope: key.scope(),
                    id,
                    emoji,
                });
            }
            Action::DeleteChannel(id) => self.send(ClientMsg::DeleteChannel { channel_id: id }),
            Action::OpenPrivate(id) => {
                self.restore_private(id);
                let key = ChatKey::Private(id);
                if let Some(s) = self.sess.as_mut() {
                    if !s.chat_order.contains(&key) {
                        s.chat_order.push(key);
                    }
                    s.unread.remove(&key);
                }
                // computers: private chats and the server chat live in the dock
                if !super::main_view::pages_in_list(&self.ctx) {
                    self.dock_key = DockKey::Chat(key);
                    self.dock_open = true;
                } else {
                    self.active_chat = key;
                }
                self.options = None;
            }
            Action::Poke(id) => self.poke_form = Some((id, String::new())),
            Action::SendPoke(id, text) => self.send(ClientMsg::Poke { to: id, text }),
            Action::Watch(id) => {
                if let Some(s) = self.sess.as_mut() {
                    if s.watching.insert(id) {
                        self.send(ClientMsg::StreamWatch { streamer: id });
                    }
                }
                self.stage = Some(id);
                self.options = None;
            }
            Action::Unwatch(id) => {
                self.send(ClientMsg::StreamUnwatch { streamer: id });
                if let Some(p) = &self.p2p {
                    p.remove_peer_by_id(id, PeerRole::Viewer);
                }
                if let Some(s) = self.sess.as_mut() {
                    s.watching.remove(&id);
                }
                self.textures.remove(&id);
                if self.stage == Some(id) {
                    self.stage = self
                        .sess
                        .as_ref()
                        .and_then(|s| s.watching.iter().next().copied());
                    if self.stage.is_none() {
                        self.fullscreen = false;
                        self.ctx
                            .send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                    }
                }
            }
            Action::Inspect(id) => {
                self.inspect = Some((id, None, Instant::now()));
                self.send(ClientMsg::Inspect { id });
            }
            Action::PickFiles(ch) => self.pick_files(ch),
            Action::ToggleFriend(id, name) => self.toggle_friend(&id, &name),
            Action::Profile(id, at) => {
                self.profile = if self.profile.map(|p| p.0) == Some(id) {
                    None
                } else {
                    Some((id, at))
                };
                self.profile_opened_at = self.ctx_time;
            }
            Action::ReplyTo(n, t) => {
                self.chat_edit = None;
                self.chat_reply = Some((n, t));
            }
            Action::EditMessage(k, id, text, image) => {
                self.chat_reply = None;
                self.chat_input = text;
                self.chat_edit = Some((k, id, image));
            }
            Action::EditLast(k) => {
                let last = self.sess.as_ref().and_then(|s| {
                    let me = s.me().map(|c| c.identity.clone())?;
                    s.chats.get(&k)?.iter().rev().find_map(|l| match l {
                        ChatLine::Msg(m) if m.from_identity == me => Some(m.clone()),
                        _ => None,
                    })
                });
                if let Some(m) = last {
                    self.chat_input = m.text.clone();
                    self.chat_edit = Some((k, m.id, m.image.clone()));
                }
            }
            Action::GateLocked => {
                self.toast(
                    crate::i18n::t("Accept the rules to see this room"),
                    ToastKind::Warn,
                );
                if let Some(r) = self.sess.as_ref().and_then(|s| s.settings.gate.room) {
                    self.do_action(Action::ViewRoom(r));
                }
            }
            Action::EditPost(ch, id) => {
                let p = self
                    .sess
                    .as_ref()
                    .and_then(|s| s.forum.as_ref())
                    .filter(|f| f.channel == ch)
                    .and_then(|f| f.posts.iter().find(|p| p.id == id).cloned());
                if let Some(p) = p {
                    self.draft = Some(super::editor::Draft::from_post(ch, &p));
                }
            }
            Action::EditCard(ch, id) => {
                let m = self
                    .sess
                    .as_ref()
                    .and_then(|s| s.chats.get(&ChatKey::Room(ch)))
                    .and_then(|v| {
                        v.iter().find_map(|l| match l {
                            ChatLine::Msg(m) if m.id == id => Some(m.clone()),
                            _ => None,
                        })
                    });
                if let Some(m) = m {
                    self.draft = Some(super::editor::Draft::from_message(ch, &m));
                }
            }
            Action::KickFromRoom(id) => self.send(ClientMsg::KickFromRoom {
                client_id: id,
                reason: String::new(),
            }),
            Action::Kick(id) => self.send(ClientMsg::Kick {
                client_id: id,
                reason: crate::i18n::t("by an admin").into(),
            }),
            Action::MoveHere(id) => {
                let ch = self.sess.as_ref().map(|s| s.my_channel()).unwrap_or(0);
                self.send(ClientMsg::Move {
                    client_id: id,
                    channel_id: ch,
                });
            }
            Action::ToggleMic => {
                self.mic_muted = !self.mic_muted;
                self.mic_muted_by_lock = false;
                self.audio.play_tone(if self.mic_muted {
                    Tone::MicOff
                } else {
                    Tone::MicOn
                });
                self.sync_audio_flags();
                self.send_state();
            }
            Action::ToggleSpeaker => {
                self.speaker_muted = !self.speaker_muted;
                self.sync_audio_flags();
                self.send_state();
            }
            Action::ToggleAway => {
                self.away = !self.away;
                self.send_state();
            }
            Action::OpenPicker => {
                if self.sess.is_none() {
                    self.toast(crate::i18n::t("Connect to a server first"), ToastKind::Warn);
                    return;
                }
                let (tx, rx) = unbounded();
                crate::stream::enumerate_sources(tx, self.wake());
                self.picker = Some(Picker {
                    tab_screens: false,
                    sources: vec![],
                    rx,
                    selected: None,
                    step2: false,
                    live: false,
                });
            }
            Action::OpenLiveSettings => {
                if self.live_src.is_none() {
                    return;
                }
                let (tx, rx) = unbounded();
                crate::stream::enumerate_sources(tx, self.wake());
                self.picker = Some(Picker {
                    tab_screens: matches!(
                        self.live_src.as_ref().map(|l| l.0),
                        Some(CaptureSource::Monitor(_))
                    ),
                    sources: vec![],
                    rx,
                    selected: None,
                    step2: true,
                    live: true,
                });
            }
            Action::ApplyLive => self.apply_live(),
            Action::StartStream => self.start_stream(),
            Action::StopStream => self.stop_stream(),
            Action::Disconnect => self.disconnect(true),
            Action::GoHome => {
                self.page = Page::Home;
                self.profile = None;
            }
            Action::OpenServer => {
                if self.sess.is_some() {
                    self.page = Page::Server;
                }
            }
            Action::Toast(t) => self.toast(t, ToastKind::Ok),
            Action::OpenConnect => {
                let bm = self.s.last_connection.clone().unwrap_or(Bookmark {
                    label: String::new(),
                    host: String::new(),
                    port: DEFAULT_PORT,
                    nickname: self.s.nickname.clone(),
                    server_password: String::new(),
                    admin_password: String::new(),
                    server_key: String::new(),
                    backup: String::new(),
                });
                let _ = bm;
                self.connect_form = Some(ConnectForm {
                    bm: Bookmark {
                        port: DEFAULT_PORT,
                        nickname: self.s.nickname.clone(),
                        ..Default::default()
                    },
                    show_admin: false,
                    edit: None,
                });
            }
            Action::Connect(bm) => self.connect(bm),
            Action::SendChat(key, text) => {
                // the chat box already names its room; only the bare "room tab" key is
                // resolved here (looking it up later could pick the page open on the
                // right instead of the room whose chat you typed in)
                let key = match key {
                    ChatKey::Room(0) => self.sess.as_ref().map(|s| s.room_key()).unwrap_or(key),
                    k => k,
                };
                let image = self.chat_image.take();
                self.send(ClientMsg::Chat {
                    scope: key.scope(),
                    text,
                    image,
                });
            }
            Action::CloseChat(key) => {
                if let Some(s) = self.sess.as_mut() {
                    s.chat_order.retain(|k| *k != key);
                }
                if self.active_chat == key {
                    self.active_chat = ChatKey::Room(0);
                }
            }
            Action::CheckUpdates => {
                self.manual_check = true;
                crate::updater::check(self.upd_tx.clone(), self.wake());
            }
            Action::InstallUpdate => {
                // phones: the browser downloads the new APK and Android installs it
                #[cfg(target_os = "android")]
                if let Some(u) = self.update.clone() {
                    crate::android::open_url(&u.url);
                    return;
                }
                if let Some(u) = self.update.clone() {
                    if self.update_progress.is_none() {
                        self.update_progress = Some(0.0);
                        crate::updater::download(u, self.upd_tx.clone(), self.wake());
                    }
                }
            }
            Action::StreamDecision(viewer, accept) => {
                self.stream_requests.retain(|(v, _)| *v != viewer);
                self.send(ClientMsg::StreamDecision { viewer, accept });
            }
        }
    }

    /// Opens a file dialog (in the background), prepares the image for its purpose and uploads it.
    fn pick_image(&mut self, purpose: AssetPurpose) {
        let (tx, rx) = unbounded();
        let wake = self.wake();
        std::thread::spawn(move || {
            let res = crate::servers::pick_file().and_then(|path| {
                let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
                crate::servers::prepare_image(&bytes, purpose)
            });
            let _ = tx.send(res);
            wake();
        });
        self.pick_rx = Some((purpose, rx));
    }

    pub fn game_check_reset(&mut self) {
        self.game_check = None;
        self.game_seen = None;
    }

    /// "Playing X": what's in front, if it's a game we know (checked every few seconds).
    fn update_game(&mut self) {
        let now = std::time::Instant::now();
        if self
            .game_check
            .map(|t| now.duration_since(t).as_secs() < 3)
            .unwrap_or(false)
        {
            return;
        }
        self.game_check = Some(now);
        if self.s.share_game {
            if let Some(g) = crate::os::foreground_game() {
                self.game_seen = Some((g.to_string(), now));
            }
        }
        // still "playing" for 2 minutes after the game was last in front (alt-tab)
        let current = if self.s.share_game {
            self.game_seen
                .as_ref()
                .filter(|(_, t)| now.duration_since(*t).as_secs() < 120)
                .map(|(g, _)| g.clone())
                .unwrap_or_default()
        } else {
            String::new()
        };
        if self.sess.is_some() && current != self.game_sent {
            self.game_sent = current.clone();
            self.send(ClientMsg::SetGame { game: current });
        }
    }

    /// Ctrl+V with a picture in the clipboard: attach it to the message.
    pub fn check_paste_image(&mut self, ctx: &egui::Context, composer_focused: bool) {
        let keys = crate::os::paste_keys_down();
        let pasted_text =
            ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))));
        let rising = keys && !self.paste_down;
        self.paste_down = keys;
        if !composer_focused
            || !(rising || pasted_text)
            || self.pick_rx.is_some()
            || self.sess.is_none()
        {
            return;
        }
        let (tx, rx) = unbounded();
        let wake = self.wake();
        std::thread::spawn(move || {
            // nothing (or only text) in the clipboard: say nothing
            let res = match crate::os::clipboard_image_png() {
                Some(png) => crate::servers::prepare_image(&png, AssetPurpose::ChatImage),
                None => Err(String::new()),
            };
            let _ = tx.send(res);
            wake();
        });
        self.pick_rx = Some((AssetPurpose::ChatImage, rx));
    }

    // ------------------------------------------------------------ file rooms
    pub fn pick_files(&mut self, channel: u32) {
        let (tx, rx) = unbounded();
        let wake = self.wake();
        std::thread::spawn(move || {
            let _ = tx.send(crate::servers::pick_any_files());
            wake();
        });
        self.files_pick = Some((channel, rx));
    }

    fn poll_files_pick(&mut self) {
        let Some((channel, rx)) = &self.files_pick else {
            return;
        };
        let channel = *channel;
        let Ok(res) = rx.try_recv() else { return };
        self.files_pick = None;
        match res {
            Ok(paths) => {
                for p in paths {
                    self.start_upload(channel, &p);
                }
            }
            Err(e) if e.is_empty() => {}
            Err(e) => self.toast(crate::i18n::t_dyn(&e), ToastKind::Warn),
        }
    }

    /// Files dropped on the window go to the open file room.
    fn dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<std::path::PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if dropped.is_empty() {
            return;
        }
        let target = self.sess.as_ref().and_then(|s| {
            let ch = s.viewing.and_then(|v| s.channels.get(&v))?;
            (ch.kind == RoomKind::Files && matches!(self.active_chat, ChatKey::Room(_)))
                .then_some(ch.id)
        });
        match target {
            Some(ch) => {
                for p in dropped {
                    self.start_upload(ch, &p);
                }
            }
            None => self.toast(
                crate::i18n::t("Open a file room to drop files in it"),
                ToastKind::Warn,
            ),
        }
    }

    pub fn start_upload(&mut self, channel: u32, path: &std::path::Path) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".into());
        let file = match std::fs::File::open(path) {
            Ok(f) if path.is_file() => f,
            _ => {
                self.toast(crate::tr!("Can't read {}", name), ToastKind::Warn);
                return;
            }
        };
        let total = file.metadata().map(|m| m.len()).unwrap_or(0);
        let upload = self.next_upload;
        self.next_upload += 1;
        self.file_ups.push(FileUp {
            upload,
            channel,
            name,
            total,
            sent: 0,
            acked: 0,
            started: false,
            file,
            rate: Rate::default(),
        });
    }

    /// Stops an upload: nothing more goes, the server throws away what it got.
    pub fn cancel_upload(&mut self, upload: u32) {
        if let Some(i) = self.file_ups.iter().position(|u| u.upload == upload) {
            let u = self.file_ups.remove(i);
            self.send(ClientMsg::FileCancel { upload });
            self.toast(crate::tr!("Stopped {}", u.name), ToastKind::Info);
        }
    }

    /// Stops a download: the server stops sending, the part already here is deleted.
    pub fn cancel_download(&mut self, channel: u32, file: u64) {
        if let Some(d) = self.file_downs.remove(&(channel, file)) {
            drop(d.out);
            let _ = std::fs::remove_file(&d.tmp);
            self.send(ClientMsg::FileDownloadCancel { channel, file });
            self.toast(crate::tr!("Stopped {}", d.name), ToastKind::Info);
        }
    }

    /// Keeps enough of each upload on the way to fill the link: about 150 ms of it at the
    /// speed it goes (at least 2 MB, at most 32 MB), so a LAN upload isn't held back by
    /// waiting for the server's answers, and a slow link doesn't queue seconds of file
    /// in front of chat messages.
    fn pump_uploads(&mut self) {
        use std::io::Read;
        if self.sess.is_none() {
            self.file_ups.clear();
            return;
        }
        let mut out = vec![];
        for u in &mut self.file_ups {
            let chunk = FILE_CHUNK as u64;
            let window = ((u.rate.per_sec() * 0.15) as u64).clamp(4 * chunk, 64 * chunk);
            while (!u.started || u.sent < u.total) && u.sent - u.acked < window {
                let mut buf = vec![0u8; FILE_CHUNK.min((u.total - u.sent) as usize)];
                if u.file.read_exact(&mut buf).is_err() {
                    break;
                }
                let n = buf.len() as u64;
                out.push(ClientMsg::FileUpload {
                    channel: u.channel,
                    upload: u.upload,
                    name: u.name.clone(),
                    total: u.total,
                    offset: u.sent,
                    data: buf,
                });
                u.sent += n;
                u.started = true;
            }
        }
        for m in out {
            self.send(m);
        }
    }

    fn file_piece(
        &mut self,
        channel: u32,
        file: u64,
        name: String,
        total: u64,
        offset: u64,
        data: Vec<u8>,
    ) {
        use std::io::Write;
        let key = (channel, file);
        if offset == 0 {
            let dir = crate::servers::downloads_dir();
            let _ = std::fs::create_dir_all(&dir);
            let safe: String = name
                .chars()
                .filter(|c| !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
                .collect();
            let path = crate::servers::free_path(
                &dir,
                if safe.trim().is_empty() {
                    "file"
                } else {
                    safe.trim()
                },
            );
            let tmp = path.with_extension(format!(
                "{}part",
                path.extension()
                    .map(|e| format!("{}.", e.to_string_lossy()))
                    .unwrap_or_default()
            ));
            let out = std::fs::File::create(&tmp).ok();
            if out.is_none() {
                self.toast(
                    crate::tr!("Can't save to {}", dir.display()),
                    ToastKind::Warn,
                );
            }
            self.file_downs.insert(
                key,
                FileDown {
                    name,
                    total,
                    received: 0,
                    out,
                    tmp,
                    path,
                    rate: Rate::default(),
                },
            );
        }
        let Some(d) = self.file_downs.get_mut(&key) else {
            return;
        };
        if offset != d.received {
            return; // left over from a download that was stopped
        }
        let ok = d
            .out
            .as_mut()
            .map(|f| f.write_all(&data).is_ok())
            .unwrap_or(false);
        d.received += data.len() as u64;
        d.rate.note(d.received);
        if !ok {
            let d = self.file_downs.remove(&key).unwrap();
            let _ = std::fs::remove_file(&d.tmp);
            return;
        }
        if d.received >= d.total {
            let mut d = self.file_downs.remove(&key).unwrap();
            drop(d.out.take());
            if std::fs::rename(&d.tmp, &d.path).is_ok() {
                self.toast(crate::tr!("Saved {} in Downloads", d.name), ToastKind::Ok);
                self.last_download = Some(d.path);
            }
        }
    }

    // ------------------------------------------------------------ tray
    fn update_tray(&mut self, ctx: &egui::Context) {
        // turned on or off in Options
        if self.s.tray_icon && !self.tray.available() && self.hwnd.is_some() && !self.tray_tried {
            self.tray_tried = true;
            let c = ctx.clone();
            self.tray = crate::tray::Tray::new(self.hwnd, move || c.request_repaint());
        } else if !self.s.tray_icon && self.tray.available() {
            self.tray.remove();
            self.tray_tried = false;
        }
        for cmd in self.tray.poll() {
            match cmd {
                crate::tray::TrayCmd::Show => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                crate::tray::TrayCmd::ToggleMic => self.do_action(Action::ToggleMic),
                crate::tray::TrayCmd::ToggleSpeaker => self.do_action(Action::ToggleSpeaker),
                crate::tray::TrayCmd::Quit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        if !self.tray.available() {
            return;
        }
        // the window's X: stay in the tray
        if ctx.input(|i| i.viewport().close_requested()) && self.s.close_to_tray && !self.quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.tray.hide_window();
            if !self.s.tray_hint_shown {
                self.s.tray_hint_shown = true;
                self.s.save();
            }
        }
        let (state, tip) = match &self.sess {
            None => (
                crate::tray::TrayState::Off,
                format!("SPEAK2MUCH · {}", crate::i18n::t("not connected")),
            ),
            Some(s) => {
                let room = s
                    .channels
                    .get(&s.my_channel())
                    .map(|c| c.shown().to_string())
                    .unwrap_or_default();
                let talking = self
                    .audio
                    .shared
                    .self_talking
                    .load(std::sync::atomic::Ordering::Relaxed);
                let st = if self.mic_muted || self.speaker_muted {
                    crate::tray::TrayState::Muted
                } else if talking {
                    crate::tray::TrayState::Talking
                } else {
                    crate::tray::TrayState::Idle
                };
                (st, format!("SPEAK2MUCH · {} · {}", s.server_name, room))
            }
        };
        self.tray
            .set_state(state, self.mic_muted, self.speaker_muted, &tip);
        if self.sess.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
    }

    /// Picked image ready: avatars are saved locally and sent; the rest is uploaded.
    fn poll_pick(&mut self) {
        let Some((purpose, rx)) = &self.pick_rx else {
            return;
        };
        let purpose = *purpose;
        let Ok(res) = rx.try_recv() else { return };
        self.pick_rx = None;
        match res {
            Ok(data) if purpose == AssetPurpose::Avatar => {
                crate::servers::save_avatar(&data);
                self.avatar_preview = None;
                if self.sess.is_some() {
                    self.send(ClientMsg::SetAvatar { data });
                }
                self.toast(crate::i18n::t("Profile photo updated"), ToastKind::Ok);
            }
            Ok(data) => {
                if self.sess.is_some() {
                    self.uploading = Some(purpose);
                    self.send(ClientMsg::UploadAsset { purpose, data });
                }
            }
            Err(e) if e.is_empty() => {} // cancelled
            Err(e) => self.toast(crate::i18n::t_dyn(&e), ToastKind::Warn),
        }
    }

    /// Takes a finished upload for `purpose` (forms call this every frame).
    pub fn take_upload(&mut self, purpose: AssetPurpose) -> Option<String> {
        let i = self.uploads.iter().position(|(p, _)| *p == purpose)?;
        Some(self.uploads.remove(i).1)
    }

    /// Starts capturing what was picked, with the live settings; what the others are told.
    fn capture_picked(&mut self) -> Option<StreamInfo> {
        let (source, title, kind, w, h) = self.picked.take()?;
        let Some(p2p) = &self.p2p else {
            self.toast(crate::i18n::t("P2P unavailable"), ToastKind::Warn);
            return None;
        };
        self.live_src = Some((source, title.clone(), kind, w, h));
        let st = self.s.stream.clone();
        let th = st.resolution.height().map(|t| t.min(h)).unwrap_or(h);
        let tw = if h > 0 { w * th / h } else { w };
        p2p.start_capture(CaptureParams {
            source,
            target_height: st.resolution.height(),
            fps: st.fps,
            bitrate_kbps: st.bitrate_kbps,
            system_audio: st.system_audio,
            audio_kbps: st.audio_kbps,
        });
        let info = StreamInfo {
            title,
            kind,
            width: tw & !1,
            height: th & !1,
            fps: st.fps,
            privacy: st.privacy,
            viewer_limit: st.viewer_limit,
            has_audio: st.system_audio,
        };
        Some(info)
    }

    fn start_stream(&mut self) {
        let Some(info) = self.capture_picked() else {
            return;
        };
        self.send(ClientMsg::StreamStart { info: info.clone() });
        if let Some(s) = self.sess.as_mut() {
            s.my_stream = Some(info);
        }
        self.toast(crate::i18n::t("You are live"), ToastKind::Ok);
        self.audio.play_tone(Tone::LiveOn);
        self.preview_hidden = false;
        if let Some(me) = self.sess.as_ref().map(|s| s.my_id) {
            self.stage = Some(me);
        }
    }

    /// New settings (or a new source) for the live that is on: viewers keep watching.
    fn apply_live(&mut self) {
        if self.sess.as_ref().is_none_or(|s| s.my_stream.is_none()) {
            return self.start_stream();
        }
        let Some(info) = self.capture_picked() else {
            return;
        };
        self.send(ClientMsg::StreamUpdate { info: info.clone() });
        if let Some(s) = self.sess.as_mut() {
            s.my_stream = Some(info);
        }
        self.preview_hidden = false;
        self.toast(crate::i18n::t("Live settings changed"), ToastKind::Ok);
    }

    pub fn stop_stream(&mut self) {
        let Some(s) = self.sess.as_mut() else { return };
        if s.my_stream.take().is_none() {
            return;
        }
        if let Some(p) = &self.p2p {
            p.stop_capture();
            let ids: Vec<u32> = s.clients.keys().copied().collect();
            for id in ids {
                p.remove_peer_by_id(id, PeerRole::Streamer);
            }
        }
        self.stream_requests.clear();
        self.live_src = None;
        if self.picker.as_ref().is_some_and(|p| p.live) {
            self.picker = None;
        }
        self.send(ClientMsg::StreamStop);
        self.toast(crate::i18n::t("Stream ended"), ToastKind::Info);
        self.audio.play_tone(Tone::LiveOff);
        if let Some(me) = self.sess.as_ref().map(|s| s.my_id) {
            self.textures.remove(&me);
            if self.live_focus == Some(me) {
                self.live_focus = None;
            }
        }
    }

    // ------------------------------------------------------------------ settings
    fn apply_settings(&mut self) {
        if self.s == self.saved {
            return;
        }
        let old = std::mem::replace(&mut self.saved, self.s.clone());
        if old.theme_kind() != self.s.theme_kind()
            || old.ui_scale != self.s.ui_scale
            || old.compact != self.s.compact
        {
            theme::apply(
                &self.ctx,
                self.s.theme_kind(),
                self.s.ui_scale,
                self.s.compact,
            );
            self.pal = Palette::current();
        }
        self.sync_audio_cfg();
        let devs = (self.s.input_device.clone(), self.s.output_device.clone());
        if devs != self.devices_applied {
            self.devices_applied = devs.clone();
            self.audio.start(devs.0.as_deref(), devs.1.as_deref());
        }
        if old.hotkeys != self.s.hotkeys || old.exact_hotkeys != self.s.exact_hotkeys {
            self.hotkeys
                .set(self.s.hotkeys.clone(), self.s.exact_hotkeys);
        }
        if old.start_with_windows != self.s.start_with_windows {
            if let Err(e) = crate::os::set_start_with_windows(self.s.start_with_windows) {
                self.toast(crate::tr!("Start with Windows: {}", e), ToastKind::Warn);
            }
        }
        if old.language != self.s.language {
            crate::i18n::set_language(&self.s.language);
        }
        if old.user_volumes != self.s.user_volumes {
            self.refresh_user_gains();
        }
        self.last_save = Instant::now() - Duration::from_millis(500);
    }

    fn maybe_save(&mut self) {
        // write to disk at most once a second
        if self.last_save.elapsed() > Duration::from_millis(1000)
            && self.last_save.elapsed() < Duration::from_secs(3600)
        {
            self.saved.save();
            self.last_save = Instant::now() + Duration::from_secs(7200); // "nothing pending"
        }
    }

    fn check_lock(&mut self) {
        if self.last_lock_check.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.last_lock_check = Instant::now();
        if !self.s.mute_on_lock {
            return;
        }
        let locked = crate::os::is_session_locked();
        if locked && !self.mic_muted {
            self.mic_muted = true;
            self.mic_muted_by_lock = true;
            self.sync_audio_flags();
            self.send_state();
        } else if !locked && self.mic_muted_by_lock {
            self.mic_muted_by_lock = false;
            if self.s.restore_mic_after {
                self.mic_muted = false;
                self.sync_audio_flags();
                self.send_state();
            }
        }
    }

    /// The window remembers its size and place, and also whether it was fullscreen:
    /// closed during a fullscreen live, it came back fullscreen with no title bar
    /// and nothing to leave it. Never start fullscreen, keep the title bar on
    /// screen, and Esc/F11 always leave a fullscreen we didn't ask for.
    fn window_sanity(&mut self, ctx: &egui::Context) {
        if crate::mobile() {
            return;
        }
        let (fs, max, outer, monitor) = ctx.input(|i| {
            let v = i.viewport();
            (
                v.fullscreen.unwrap_or(false),
                v.maximized.unwrap_or(false),
                v.outer_rect,
                v.monitor_size,
            )
        });
        if self.window_checks < 60 {
            // the first second: the window's real state shows up after a few frames
            self.window_checks += 1;
            if fs && !self.fullscreen {
                // back to a normal window, of a normal size, with its title bar
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                let m = monitor.unwrap_or(egui::vec2(1600.0, 900.0));
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                    (m.x - 80.0).clamp(640.0, 1400.0),
                    (m.y - 120.0).clamp(480.0, 860.0),
                )));
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(60.0, 40.0)));
            } else if let Some(r) = outer.filter(|_| !fs && !max) {
                // (a maximized window sits a few pixels above the screen: that's normal)
                if r.top() < -20.0 || r.left() < -10_000.0 {
                    let x = if r.left() < -10_000.0 { 60.0 } else { r.left() };
                    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
                        x, 30.0,
                    )));
                }
            }
        } else if fs
            && !self.fullscreen
            && ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::F11))
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
    }

    /// Friend chats from this computer (start, profile change).
    pub fn load_chatlog(&mut self) {
        self.chatlog = crate::chatlog::ChatLog::load();
        self.dms = self
            .chatlog
            .friends
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    v.iter()
                        .map(|l| super::friends_chat::DmLine {
                            mine: l.mine,
                            text: l.text.clone(),
                            poke: l.poke,
                            ts: l.ts,
                            failed: false,
                        })
                        .collect(),
                )
            })
            .collect();
    }

    /// A private chat with someone on this server: bring back what we said
    /// before (kept on this computer), once per connection.
    pub fn restore_private(&mut self, id: u32) {
        let Some(s) = self.sess.as_mut() else { return };
        let key = ChatKey::Private(id);
        if s.chats.contains_key(&key) {
            return;
        }
        let Some(who) = s.clients.get(&id).map(|c| c.identity.clone()) else {
            return;
        };
        let saved = self.chatlog.private_with(&s.key, &who);
        if saved.is_empty() {
            return;
        }
        let me = s.my_id;
        let lines: Vec<ChatLine> = saved
            .iter()
            .map(|m| {
                let mut msg = m.msg.clone();
                msg.from = if m.mine { me } else { id };
                ChatLine::Msg(msg)
            })
            .collect();
        s.chats.insert(key, lines);
        if !s.chat_order.contains(&key) {
            s.chat_order.push(key);
        }
    }

    pub fn update_textures(&mut self) {
        let Some(p2p) = &self.p2p else { return };
        // my own live, as the others see it
        let me_live = self
            .sess
            .as_ref()
            .filter(|s| s.my_stream.is_some())
            .map(|s| s.my_id);
        if let Some(me) = me_live {
            let have = self.textures.get(&me).map(|(_, s)| *s).unwrap_or(0);
            if let Some((w, h, rgba, seq)) = p2p.preview_if_new(have) {
                let img = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                match self.textures.get_mut(&me) {
                    Some((t, s)) => {
                        t.set(img, egui::TextureOptions::LINEAR);
                        *s = seq;
                    }
                    None => {
                        let t = self.ctx.load_texture(
                            "stream-preview",
                            img,
                            egui::TextureOptions::LINEAR,
                        );
                        self.textures.insert(me, (t, seq));
                    }
                }
            }
        }
        let watching: Vec<u32> = self
            .sess
            .as_ref()
            .map(|s| s.watching.iter().copied().collect())
            .unwrap_or_default();
        for id in watching {
            let Some(view) = p2p.view(id) else { continue };
            let guard = view.frame.lock();
            let Some(f) = guard.as_ref() else { continue };
            let have = self.textures.get(&id).map(|(_, s)| *s).unwrap_or(0);
            if have == f.seq {
                continue;
            }
            let img = egui::ColorImage::from_rgba_unmultiplied([f.w, f.h], &f.rgba);
            let seq = f.seq;
            drop(guard);
            match self.textures.get_mut(&id) {
                Some((t, s)) => {
                    t.set(img, egui::TextureOptions::LINEAR);
                    *s = seq;
                }
                None => {
                    let t = self.ctx.load_texture(
                        format!("stream-{id}"),
                        img,
                        egui::TextureOptions::LINEAR,
                    );
                    self.textures.insert(id, (t, seq));
                }
            }
        }
    }
}

impl eframe::App for App {
    /// Phones: note touches and keys in the log (to see that input arrives).
    #[cfg(target_os = "android")]
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        // keep clear of the status bar and the navigation bar
        let (top, bottom) = crate::android::system_bars();
        if let Some(r) = raw.screen_rect {
            let ppp = ctx.pixels_per_point();
            raw.screen_rect = Some(egui::Rect::from_min_max(
                egui::pos2(r.min.x, r.min.y + top / ppp),
                egui::pos2(
                    r.max.x,
                    (r.max.y - bottom / ppp).max(r.min.y + top / ppp + 100.0),
                ),
            ));
        }
        for e in &raw.events {
            if matches!(
                e,
                egui::Event::Touch { .. }
                    | egui::Event::PointerButton { .. }
                    | egui::Event::Key { .. }
                    | egui::Event::Text(_)
            ) {
                log::info!("input: {e:?}");
            }
        }
    }

    /// Black, the overlays' key colour (see-through there); the main window paints
    /// its own background over it.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // phones: the strips behind the status and navigation bars
        #[cfg(target_os = "android")]
        return _visuals.panel_fill.to_normalized_gamma_f32();
        #[cfg(not(target_os = "android"))]
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.remember_view(ctx.input(|i| i.time));
        self.window_sanity(ctx);
        // headphones unplugged/plugged, default device changed: follow it
        #[cfg(not(target_os = "android"))]
        if self.audio.watch() {
            self.devices = audio::list_devices();
        }
        if self.first_frame {
            self.first_frame = false;
            if self.start_minimized || self.s.start_minimized {
                if self.tray.available() && self.s.close_to_tray {
                    self.tray.hide_window();
                } else {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
            }
        }
        self.update_tray(ctx);
        self.overlay(ctx);
        #[cfg(not(target_os = "android"))]
        self.stats_overlay(ctx);
        self.ctx_time = ctx.input(|i| i.time);
        self.update_game();
        self.poll_links();
        for l in crate::links::take() {
            self.open_invite(&l);
        }
        #[cfg(target_os = "android")]
        self.android_tick(ctx);
        if ctx.input(|i| i.time) - self.status_check > 20.0 {
            self.status_check = ctx.input(|i| i.time);
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            self.update_status(now);
        }
        if let Some(r) = &mut self.reconnect {
            if r.since.elapsed() > Duration::from_secs(90) {
                self.reconnect = None;
                self.page = Page::Home;
                self.toast(
                    crate::i18n::t("Lost the connection to the server"),
                    ToastKind::Warn,
                );
            } else if self.conn.is_none() && Instant::now() >= r.next_try {
                r.next_try = Instant::now() + Duration::from_secs(2);
                let bm = r.bm.clone();
                let keep = self.reconnect.take();
                self.connect(bm);
                self.reconnect = keep;
                self.page = Page::Server;
            }
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        if !self.s.friend_outbox.is_empty() && ctx.input(|i| i.time) - self.friend_check > 2.0 {
            self.friend_check = ctx.input(|i| i.time);
            self.deliver_friend_notes();
        }
        self.live_window(ctx);
        // the window allows see-through (for the overlay), so paint our own background
        ctx.layer_painter(egui::LayerId::background()).rect_filled(
            ctx.screen_rect(),
            0.0,
            ctx.style().visuals.panel_fill,
        );
        theme::paint_backdrop(ctx, self.mascot.as_ref(), &mut self.brand_grain);
        self.poll_events();
        self.poll_firewall();
        self.poll_pick();
        self.poll_files_pick();
        self.pump_uploads();
        self.dropped_files(ctx);
        // the post editor takes its own pictures (draft_window)
        if self.draft.is_none() {
            if let Some(h) = self.take_upload(AssetPurpose::ChatImage) {
                self.chat_image = Some(h);
            }
        }
        if cfg!(windows)
            && self.firewall.is_none()
            && self.firewall_rx.is_none()
            && !self.firewall_checked
        {
            self.firewall_checked = true;
            self.check_firewall();
        }
        let on_home = self.page == Page::Home;
        self.dir.poll(ctx, &self.s.bookmarks, on_home);
        self.check_lock();
        self.update_textures();
        if let Some(a) = self.capturing_hotkey {
            if let Some(res) = self.hotkeys.take_capture() {
                if let Some(b) = res {
                    self.s.hotkeys.insert(a, b);
                }
                self.capturing_hotkey = None;
            }
        }

        let mut actions = Vec::new();
        self.draw(ctx, &mut actions);
        for a in actions {
            self.do_action(a);
        }
        self.apply_settings();
        self.maybe_save();
        self.toasts.retain(|t| t.until > Instant::now());

        let busy = self.sess.is_some()
            || self.audio.shared.loopback.load(Ordering::Relaxed)
            || self.picker.is_some();
        ctx.request_repaint_after(Duration::from_millis(if busy { 66 } else { 500 }));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.stop_stream();
        self.disconnect(false);
        self.saved = self.s.clone();
        self.saved.save();
    }
}

/// "host:port", "[::1]:port" or just "host" (default port).
pub fn split_addr(addr: &str) -> (String, u16) {
    let a = addr.trim();
    if let Some(rest) = a.strip_prefix('[') {
        if let Some((h, p)) = rest.split_once(']') {
            let port = p
                .strip_prefix(':')
                .and_then(|p| p.parse().ok())
                .unwrap_or(DEFAULT_PORT);
            return (h.to_string(), port);
        }
    }
    match a.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') => (h.to_string(), p.parse().unwrap_or(DEFAULT_PORT)),
        _ => (a.to_string(), DEFAULT_PORT),
    }
}

#[cfg(test)]
mod addr_tests {
    use super::*;
    #[test]
    fn addresses() {
        assert_eq!(split_addr("a.b:1234"), ("a.b".into(), 1234));
        assert_eq!(split_addr("a.b"), ("a.b".into(), DEFAULT_PORT));
        assert_eq!(split_addr("[::1]:9"), ("::1".into(), 9));
    }
}
