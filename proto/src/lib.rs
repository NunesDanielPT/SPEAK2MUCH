//! SPEAK2MUCH protocol shared by the server and the client.
//!
//! * Control: TCP, `bincode` messages with a length prefix (u32 LE).
//! * Voice: UDP to the server (which forwards it to the channel).
//! * Screen stream: direct client↔client UDP (P2P); the server only does
//!   signalling and tells each side the other's public address.

use serde::{Deserialize, Serialize};
use std::net::SocketAddr;

pub mod secure;

pub const PROTOCOL_VERSION: u32 = 24;
/// The oldest protocol this one talks to. From 24 on, messages are MessagePack with
/// field names: a side ignores fields and messages it doesn't know, and fills in the
/// ones it misses, so newer and older apps and servers keep working together.
/// Rules for every change from here: only ever add fields (with `#[serde(default)]`)
/// and add enum variants; never rename or remove them.
pub const MIN_PROTOCOL: u32 = 24;

/// Messenger links (friend messages without joining the server) use their own ids, above these.
pub const MESSENGER_ID_BASE: u32 = 0x8000_0000;
pub const DEFAULT_PORT: u16 = 9987;
pub const MAX_FRAME: usize = 8 * 1024 * 1024;
pub const MAX_NICK: usize = 32;
pub const MAX_CHAT: usize = 2000;

// ---------------------------------------------------------------- UDP (server)
/// client → server: `[UDP_VOICE_HELLO][token u64 LE]` (from the voice socket)
pub const UDP_VOICE_HELLO: u8 = 0x01;
/// client → server: `[UDP_P2P_HELLO][token u64 LE]` (from the P2P socket)
pub const UDP_P2P_HELLO: u8 = 0x02;
/// keepalive in either direction: `[UDP_PING][token u64]` → `[UDP_PING]`
pub const UDP_PING: u8 = 0x03;
/// voice client→server: `[UDP_VOICE][token u64][ctr u64]` + sealed(`[seq u16][flags u8][opus]`)
/// voice server→client: `[UDP_VOICE][sender u32][ctr u64]` + sealed(`[seq u16][flags u8][opus]`)
/// (sealed = ChaCha20-Poly1305 with the client's voice key; the header is authenticated too)
pub const UDP_VOICE: u8 = 0x10;
/// public query, no login: `[UDP_QUERY][nonce u32]` → `[UDP_QUERY][nonce u32][bincode ServerQuery]`
pub const UDP_QUERY: u8 = 0x04;
/// stream relay through the server when P2P fails:
/// client → server `[UDP_RELAY][token u64][inner P2P packet]`; server → peer: the inner packet unchanged
pub const UDP_RELAY: u8 = 0x20;
pub const VOICE_FLAG_END: u8 = 0x01;

// ---------------------------------------------------------------- UDP (P2P)
/// `[P2P_PUNCH][session u64][from u32]`
pub const P2P_PUNCH: u8 = 0x50;
/// `[P2P_VIDEO][session u64][frame u32][idx u16][count u16][flags u8][payload]`
pub const P2P_VIDEO: u8 = 0x51;
/// `[P2P_AUDIO][session u64][seq u16][opus]` (stereo 48 kHz)
pub const P2P_AUDIO: u8 = 0x52;
/// `[P2P_KEYFRAME][session u64]` keyframe request from the viewer
pub const P2P_KEYFRAME: u8 = 0x53;
/// `[P2P_BYE][session u64]`
pub const P2P_BYE: u8 = 0x54;
pub const P2P_KEEPALIVE: u8 = 0x55;
pub const VIDEO_FLAG_KEY: u8 = 0x01;
pub fn is_p2p_packet(b: u8) -> bool {
    (P2P_PUNCH..=P2P_KEEPALIVE).contains(&b)
}
pub const P2P_MAX_PAYLOAD: usize = 1150;

// ---------------------------------------------------------------- tipos
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ChannelInfo {
    pub id: u32,
    pub parent: Option<u32>,
    pub name: String,
    pub topic: String,
    pub has_password: bool,
    pub permanent: bool,
    pub order: i32,
    pub max_clients: u32, // 0 = unlimited
    #[serde(default)]
    pub kind: RoomKind,
    /// longer text shown at the top of the room (rules, links…)
    #[serde(default)]
    pub description: String,
    /// short emoji or symbol shown before the name
    #[serde(default)]
    pub icon: String,
    /// content hash of the room banner (fetch with `FetchAsset`)
    #[serde(default)]
    pub banner: Option<String>,
    /// group ids that can see the room; empty = everyone
    #[serde(default)]
    pub visible_to: Vec<u32>,
    /// seconds between `{rotate:a|b|c}` messages in spacer names
    #[serde(default)]
    pub rotate_secs: u16,
    /// the name as shown: spacer variables resolved by the server (empty = use `name`)
    #[serde(default)]
    pub display: String,
    /// file rooms: groups that may upload (empty = everyone who sees the room)
    #[serde(default)]
    pub upload_to: Vec<u32>,
    /// forum and announcement settings
    #[serde(default)]
    pub opts: RoomOptions,
}

impl ChannelInfo {
    /// Name to draw (variables already resolved by the server).
    pub fn shown(&self) -> &str {
        if self.display.is_empty() {
            &self.name
        } else {
            &self.display
        }
    }
}

/// What a room is for.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RoomKind {
    /// talk and stream
    #[default]
    Voice,
    /// announcements: everyone reads, only admins write
    Info,
    /// text only, no voice: open it to read and write
    Text,
    /// posts with a title and replies
    Forum,
    /// a shared folder: upload and download files
    Files,
}

impl RoomKind {
    /// rooms you open to read instead of joining with your voice
    pub fn is_text(self) -> bool {
        !matches!(self, RoomKind::Voice)
    }
}

// ---------------------------------------------------------------- groups and permissions
pub const PERM_TEMP_ROOMS: u32 = 1 << 0;
/// create, edit and delete permanent rooms, spacers, banners, room icons
pub const PERM_ROOMS: u32 = 1 << 1;
/// move people to other rooms
pub const PERM_MOVE: u32 = 1 << 2;
pub const PERM_BAN: u32 = 1 << 3;
/// post in announcement rooms (cards, section banners)
pub const PERM_ANNOUNCE: u32 = 1 << 4;
/// name, logo, banner, description, welcome message
pub const PERM_SERVER: u32 = 1 << 5;
pub const PERM_ASSIGN_GROUPS: u32 = 1 << 6;
/// create and edit groups, their icons and permissions
pub const PERM_GROUPS: u32 = 1 << 7;
pub const PERM_SLOTS: u32 = 1 << 8;
/// choose which groups see a room
pub const PERM_ROOM_VISIBILITY: u32 = 1 << 9;
/// device, IP and network data of players
pub const PERM_PLAYER_DETAILS: u32 = 1 << 10;
/// delete forum posts and chat messages of others
pub const PERM_MODERATE_POSTS: u32 = 1 << 11;
/// remove people from the server (and kick them out of a room)
pub const PERM_KICK: u32 = 1 << 12;
/// drag rooms up and down, in and out of other rooms
pub const PERM_REORDER_ROOMS: u32 = 1 << 13;
/// create file rooms (shared folders)
pub const PERM_FILE_ROOMS: u32 = 1 << 14;
/// upload to every file room, whatever its upload groups
pub const PERM_FILES_ANYWHERE: u32 = 1 << 15;
/// write in the server chat (everyone reads it)
pub const PERM_SERVER_CHAT: u32 = 1 << 16;
/// empty a room's whole chat (keeps the server light)
pub const PERM_CLEAR_CHAT: u32 = 1 << 17;
/// see who joins and leaves the server
pub const PERM_SEE_JOINS: u32 = 1 << 18;
/// see the audit log (who kicked, banned, changed rooms…) and make backups
pub const PERM_AUDIT: u32 = 1 << 19;
/// create invite links
pub const PERM_INVITE: u32 = 1 << 20;
/// create and remove bot accounts
pub const PERM_BOTS: u32 = 1 << 21;
pub const PERM_ALL: u32 = (1 << 22) - 1;

/// (permission, short English label) for settings screens
pub const PERM_LABELS: [(u32, &str); 22] = [
    (PERM_TEMP_ROOMS, "Create temporary rooms"),
    (PERM_ROOMS, "Create, edit and delete permanent rooms"),
    (PERM_REORDER_ROOMS, "Drag rooms to change their order"),
    (PERM_FILE_ROOMS, "Create file rooms (shared folders)"),
    (PERM_FILES_ANYWHERE, "Upload to every file room"),
    (PERM_MOVE, "Move people to other rooms"),
    (PERM_KICK, "Kick people (from a room or the server)"),
    (PERM_BAN, "Ban from the server"),
    (PERM_ANNOUNCE, "Post announcements and cards"),
    (PERM_SERVER, "Change name, logo, banner and description"),
    (PERM_ASSIGN_GROUPS, "Give groups to people"),
    (PERM_GROUPS, "Create and edit groups"),
    (PERM_SLOTS, "Change the number of slots"),
    (PERM_ROOM_VISIBILITY, "Hide rooms from groups"),
    (
        PERM_PLAYER_DETAILS,
        "See player details (device, IP, network)",
    ),
    (
        PERM_MODERATE_POSTS,
        "Delete other people's messages and posts",
    ),
    (PERM_SERVER_CHAT, "Write in the server chat"),
    (PERM_CLEAR_CHAT, "Clear a room's whole chat"),
    (PERM_SEE_JOINS, "See who joins and leaves the server"),
    (PERM_INVITE, "Create invite links"),
    (PERM_AUDIT, "See the audit log and make backups"),
    (PERM_BOTS, "Create and remove bots"),
];

/// Built-in group ids (they always exist).
pub const GROUP_SUPERADMIN: u32 = 1;
pub const GROUP_ADMIN: u32 = 2;
pub const GROUP_MOD: u32 = 3;
pub const GROUP_SUPERUSER: u32 = 4;
pub const GROUP_USER: u32 = 5;
/// new people while the rules gate is on: no permissions, only the rules room
pub const GROUP_NEWCOMER: u32 = 6;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct GroupInfo {
    pub id: u32,
    pub name: String,
    /// higher = more power; nobody acts on someone with equal or higher power
    pub power: u8,
    pub perms: u32,
    /// content hash of the icon (shown next to names)
    pub icon: Option<String>,
    /// colour of the name in chat (RGB), optional
    pub color: Option<[u8; 3]>,
    pub builtin: bool,
}

/// Someone the server has seen, with their groups.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct MemberInfo {
    pub identity: String,
    pub nickname: String,
    pub groups: Vec<u32>,
    pub first_seen: u64,
    pub last_seen: u64,
    pub online: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct BanInfo {
    pub id: u32,
    pub nickname: String,
    pub identity: String,
    pub ip: String,
    pub reason: String,
    pub by: String,
    pub created: u64,
    /// unix seconds; None = permanent
    pub until: Option<u64>,
    /// fingerprint of the network card (empty = not banned by it)
    #[serde(default)]
    pub mac: String,
}

// ---------------------------------------------------------------- chat, forum
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct LinkPreview {
    pub url: String,
    pub site: String,
    pub title: String,
    pub description: String,
    /// content hash of a small thumbnail
    pub image: Option<String>,
    pub color: Option<[u8; 3]>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Reaction {
    pub emoji: String,
    /// identities of who reacted
    pub by: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ChatMessage {
    pub id: u64,
    /// unix seconds
    pub ts: u64,
    pub from: u32,
    pub from_name: String,
    pub from_identity: String,
    pub text: String,
    /// attached picture (content hash)
    pub image: Option<String>,
    pub reactions: Vec<Reaction>,
    pub preview: Option<LinkPreview>,
    /// announcements: card title, colour, more pictures
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub color: Option<[u8; 3]>,
    #[serde(default)]
    pub images: Vec<String>,
    #[serde(default)]
    pub pinned: bool,
    /// unix seconds of the last edit (0 = never)
    #[serde(default)]
    pub edited: u64,
}

/// A label people put on forum posts.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ForumTag {
    pub id: u32,
    pub name: String,
    pub emoji: String,
    pub color: Option<[u8; 3]>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ForumSort {
    /// last reply first
    #[default]
    Activity,
    Newest,
    MostReplies,
}

/// Settings of forum and announcement rooms.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct RoomOptions {
    /// shown at the top of the room ("read before posting")
    #[serde(default)]
    pub guidelines: String,
    /// forum: tags people can pick
    #[serde(default)]
    pub tags: Vec<ForumTag>,
    /// forum: a post needs at least one tag
    #[serde(default)]
    pub require_tag: bool,
    #[serde(default)]
    pub sort: ForumSort,
    /// who may post: forum (empty = everyone who sees it); announcements
    /// (these groups as well as everyone with "Post announcements")
    #[serde(default)]
    pub post_to: Vec<u32>,
    /// forum: who may reply (empty = everyone who sees it)
    #[serde(default)]
    pub reply_to: Vec<u32>,
    #[serde(default)]
    pub no_reactions: bool,
    /// nobody joins it by themselves (a title, a divider); admins can still move people in
    #[serde(default)]
    pub no_entry: bool,
    /// "away" room: mic and sound are muted while you're in it
    #[serde(default)]
    pub afk: bool,
    /// push-to-talk is required in this room
    #[serde(default)]
    pub ptt_only: bool,
    /// a room to listen in: people here can't talk…
    #[serde(default)]
    pub no_talk: bool,
    /// …except these groups (and SUPERADMIN sessions and bots)
    #[serde(default)]
    pub talk_to: Vec<u32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ForumPost {
    pub id: u64,
    pub title: String,
    pub author: String,
    pub author_identity: String,
    pub ts: u64,
    pub text: String,
    pub image: Option<String>,
    pub replies: u32,
    pub last_activity: u64,
    pub preview: Option<LinkPreview>,
    #[serde(default)]
    pub tags: Vec<u32>,
    #[serde(default)]
    pub pinned: bool,
    /// no new replies
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub edited: u64,
    #[serde(default)]
    pub images: Vec<String>,
    #[serde(default)]
    pub color: Option<[u8; 3]>,
}

/// A file in a file room.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct FileEntry {
    pub id: u64,
    pub name: String,
    pub size: u64,
    pub uploader: String,
    pub uploader_identity: String,
    pub ts: u64,
    pub downloads: u32,
}

/// Files travel in pieces of this size.
pub const FILE_CHUNK: usize = 512 * 1024;

pub const REACTIONS: [&str; 8] = ["👍", "❤", "😂", "😮", "😢", "🔥", "🎉", "👀"];

/// What an uploaded image is for (sets its size limit).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetPurpose {
    Avatar,
    ServerLogo,
    ServerBanner,
    RoomBanner,
    GroupIcon,
    /// picture in a chat message, card or forum post
    ChatImage,
}

impl AssetPurpose {
    pub fn max_bytes(self) -> usize {
        match self {
            AssetPurpose::Avatar => 128 * 1024,
            AssetPurpose::ServerLogo => 1024 * 1024,
            AssetPurpose::ServerBanner => 3 * 1024 * 1024,
            AssetPurpose::RoomBanner => 2 * 1024 * 1024,
            AssetPurpose::GroupIcon => 64 * 1024,
            AssetPurpose::ChatImage => 2 * 1024 * 1024,
        }
    }
}

/// Image type from its first bytes (PNG, JPEG, GIF, WebP), or None.
pub fn image_mime(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if data.len() > 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// The server's home page in the app: cards for its pages (announcement, text,
/// forum and file rooms), grouped in sections, on the community's own background.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct HomeLayout {
    /// big title ("" = the server's name)
    pub title: String,
    pub subtitle: String,
    /// picture behind the page (asset hash; uploaded as `ServerBanner`)
    pub background: Option<String>,
    /// colour behind the page when there is no picture
    pub color: Option<[u8; 3]>,
    pub sections: Vec<HomeSection>,
    /// pages left off the home page (the others not in a section go at the end)
    #[serde(default)]
    pub hidden: Vec<u32>,
    /// the server's cover across the top of the page area (asset hash, uploaded as
    /// `ServerBanner`; best 1200 × 150 px, shown whole)
    #[serde(default)]
    pub header: Option<String>,
    /// the page someone sees the very first time they come (a "welcome" page)
    #[serde(default)]
    pub welcome_page: Option<u32>,
    /// the page that opens when people come back (None = the first card)
    #[serde(default)]
    pub start_page: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct HomeSection {
    pub title: String,
    pub cards: Vec<HomeCard>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct HomeCard {
    pub channel: u32,
    pub size: CardSize,
}

/// How much room a card takes on the home page.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CardSize {
    /// one column
    #[default]
    Small,
    /// two columns
    Wide,
    /// the whole row, taller
    Big,
}

/// What a card shows of its page: the latest line, how many things it holds.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct PagePreview {
    pub channel: u32,
    pub line: String,
    pub count: u32,
    pub ts: u64,
}

/// Server settings an admin can change from the app.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ServerSettings {
    pub name: String,
    pub description: String,
    pub tags: Vec<String>,
    pub welcome_message: String,
    /// asset hashes; `None` = no image (default logo)
    pub logo: Option<String>,
    pub banner: Option<String>,
    /// slots (only with PERM_SLOTS)
    pub max_clients: u32,
    /// forward lives through the server when P2P fails
    pub relay: bool,
    /// new people must accept the rules before they see the server
    #[serde(default)]
    pub gate: RulesGate,
}

/// How rooms look to someone who hasn't accepted the rules yet.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GateStyle {
    /// only the rules room (and the lobby) are there
    #[default]
    Hide,
    /// every room is there, blurred and locked
    Blur,
}

/// "Read the rules and accept": new people start in NEWCOMER (no permissions),
/// see only the rules room, and get `accept_group` when they click Accept.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RulesGate {
    pub enabled: bool,
    /// the room with the rules (announcement or text room)
    pub room: Option<u32>,
    /// group given on accepting
    pub accept_group: u32,
    pub style: GateStyle,
    /// text of the button ("" = "I accept the rules")
    pub button: String,
}

impl Default for RulesGate {
    fn default() -> Self {
        Self {
            enabled: false,
            room: None,
            accept_group: GROUP_USER,
            style: GateStyle::Hide,
            button: String::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StreamPrivacy {
    /// kept for old settings; the app no longer offers it
    Public,
    Channel,
    /// each viewer asks; the streamer approves
    #[default]
    Private,
    /// the streamer's friends get in; everyone else is turned away
    Friends,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StreamKind {
    #[default]
    Screen,
    Application,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct StreamInfo {
    pub title: String,
    pub kind: StreamKind,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub privacy: StreamPrivacy,
    pub viewer_limit: u32, // 0 = unlimited
    pub has_audio: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ClientInfo {
    pub id: u32,
    pub nickname: String,
    pub identity: String,
    pub channel_id: u32,
    pub input_muted: bool,
    pub output_muted: bool,
    pub away: bool,
    pub away_message: String,
    pub is_admin: bool,
    pub stream: Option<StreamInfo>,
    /// content hash of the profile photo
    pub avatar: Option<String>,
    pub groups: Vec<u32>,
    /// the game they're playing ("" = none / not shared)
    #[serde(default)]
    pub game: String,
    /// unix seconds of their first visit to this server
    #[serde(default)]
    pub member_since: u64,
    /// connection to the server: round trip in ms (0 = not known yet)
    #[serde(default)]
    pub rtt_ms: u16,
    /// voice packets lost, in tenths of a percent
    #[serde(default)]
    pub loss_permille: u16,
    /// a short status of their own ("In a meeting until 3pm")
    #[serde(default)]
    pub status: String,
    /// a bot (connected through the bot API), shown with a BOT tag
    pub bot: bool,
    /// the server's owner: whoever last used a privilege key; above every SUPERADMIN
    #[serde(default)]
    pub owner: bool,
}

/// Someone online, as the public query tells it (for friends lists).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Presence {
    /// the first characters of their identity
    pub id: String,
    pub name: String,
    /// their room, when everybody may see it
    pub room: Option<String>,
    pub game: String,
}

/// Length of `Presence::id`.
pub const PRESENCE_ID_LEN: usize = 16;

/// The short ID people type to add a friend ("#12345678"). It is made from the
/// first [`PRESENCE_ID_LEN`] characters of the identity, so it can be matched
/// against the presence list of any server without a central directory.
pub fn friend_code(identity: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for c in identity.chars().take(PRESENCE_ID_LEN) {
        let mut b = [0u8; 4];
        for x in c.encode_utf8(&mut b).bytes() {
            h ^= x as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{:08}", h % 100_000_000)
}

/// "#1234 5678", "12345678" or "1234-5678" → "12345678".
pub fn parse_friend_code(s: &str) -> Option<String> {
    let s = s.trim();
    if !s
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '#' | ' ' | '-'))
    {
        return None;
    }
    let d: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    (d.len() == 8).then_some(d)
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatScope {
    Server,
    Channel(u32),
    Private(u32),
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerRole {
    Streamer,
    Viewer,
}

/// Public information shown on the client's home page (no login needed).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ServerQuery {
    pub name: String,
    pub description: String,
    pub tags: Vec<String>,
    pub online: u32,
    pub max: u32,
    pub has_password: bool,
    /// content hashes of the assets, fetch them with `ClientMsg::FetchAsset`
    pub logo: Option<String>,
    pub banner: Option<String>,
    pub version: String,
    pub protocol: u32,
    pub relay: bool,
    /// who is online (servers can turn this off; people can hide)
    #[serde(default)]
    pub people: Vec<Presence>,
}

/// The query reply of servers before `people` existed.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ServerQueryV1 {
    pub name: String,
    pub description: String,
    pub tags: Vec<String>,
    pub online: u32,
    pub max: u32,
    pub has_password: bool,
    pub logo: Option<String>,
    pub banner: Option<String>,
    pub version: String,
    pub protocol: u32,
    pub relay: bool,
}

impl ServerQuery {
    /// Reads a query reply from any server version.
    pub fn decode_any(body: &[u8]) -> Option<ServerQuery> {
        if let Some(q) = decode::<ServerQuery>(body) {
            return Some(q);
        }
        let o: ServerQueryV1 = decode(body)?;
        Some(ServerQuery {
            name: o.name,
            description: o.description,
            tags: o.tags,
            online: o.online,
            max: o.max,
            has_password: o.has_password,
            logo: o.logo,
            banner: o.banner,
            version: o.version,
            protocol: o.protocol,
            relay: o.relay,
            people: vec![],
        })
    }
}

// ---------------------------------------------------------------- TCP messages
#[derive(Serialize, Deserialize, Clone, Debug)]
pub enum ClientMsg {
    Hello {
        version: u32,
        nickname: String,
        identity: String,
        server_password: String,
        admin_password: String,
    },
    JoinChannel {
        channel_id: u32,
        password: String,
    },
    CreateChannel {
        name: String,
        parent: Option<u32>,
        topic: String,
        password: String,
        permanent: bool,
        max_clients: u32,
        kind: RoomKind,
        description: String,
        icon: String,
        banner: Option<String>,
        visible_to: Vec<u32>,
        rotate_secs: u16,
        upload_to: Vec<u32>,
        opts: RoomOptions,
    },
    EditChannel {
        channel_id: u32,
        name: String,
        topic: String,
        password: Option<String>,
        max_clients: u32,
        kind: RoomKind,
        description: String,
        icon: String,
        /// `None` = keep, `Some(None)` = remove, `Some(Some(hash))` = set (upload first)
        banner: Option<Option<String>>,
        /// `None` = keep the current parent
        parent: Option<Option<u32>>,
        order: Option<i32>,
        visible_to: Option<Vec<u32>>,
        rotate_secs: u16,
        upload_to: Option<Vec<u32>>,
        opts: Option<RoomOptions>,
    },
    DeleteChannel {
        channel_id: u32,
    },
    Chat {
        scope: ChatScope,
        text: String,
        image: Option<String>,
    },
    Poke {
        to: u32,
        text: String,
    },
    SetState {
        input_muted: bool,
        output_muted: bool,
        away: bool,
        away_message: String,
    },
    SetNickname {
        nickname: String,
    },
    Kick {
        client_id: u32,
        reason: String,
    },
    Move {
        client_id: u32,
        channel_id: u32,
    },
    /// local (LAN) addresses of the P2P socket, for same-network connections
    P2pLocal {
        addrs: Vec<SocketAddr>,
    },
    StreamStart {
        info: StreamInfo,
    },
    StreamStop,
    StreamWatch {
        streamer: u32,
    },
    StreamUnwatch {
        streamer: u32,
    },
    StreamDecision {
        viewer: u32,
        accept: bool,
    },
    Ping {
        t: u64,
    },
    /// may be sent as the FIRST message instead of Hello: the server answers with
    /// `ServerMsg::Asset` (or `AssetMissing`) and closes the connection
    FetchAsset {
        hash: String,
    },
    // ---- added in 0.3.1; appended at the end so older peers stay compatible
    /// What the client runs on; sent once right after Hello.
    Device(DeviceInfo),
    /// Measured by the client every few seconds: round trip to the server and
    /// voice packets lost on the way in.
    NetStats {
        rtt_ms: u32,
        voice_loss_pct: f32,
    },
    /// Ask for a player's details (device, addresses, network). Admins only.
    Inspect {
        id: u32,
    },
    // ---- protocol 3
    /// profile photo (PNG/JPEG/WebP, max 128 KB); empty = remove
    SetAvatar {
        #[serde(with = "serde_bytes")]
        data: Vec<u8>,
    },
    /// store an image on the server; answered with `AssetStored` (admins, except avatars)
    UploadAsset {
        purpose: AssetPurpose,
        #[serde(with = "serde_bytes")]
        data: Vec<u8>,
    },
    /// change name, description, tags, welcome message, logo and banner (admins)
    UpdateServer(ServerSettings),
    /// open a text, announcement or forum room without moving your voice (None = close)
    ViewRoom {
        channel: Option<u32>,
    },
    React {
        scope: ChatScope,
        id: u64,
        emoji: String,
    },
    DeleteMessage {
        scope: ChatScope,
        id: u64,
    },
    /// one-time key printed in the server log on first start: makes you SUPERADMIN
    UsePrivilegeKey {
        key: String,
    },
    SetGroups {
        identity: String,
        groups: Vec<u32>,
    },
    /// id 0 = new group
    SaveGroup(GroupInfo),
    DeleteGroup {
        id: u32,
    },
    ListMembers,
    ListBans,
    /// minutes 0 = permanent
    Ban {
        client_id: u32,
        minutes: u32,
        reason: String,
        /// what the ban holds on to (at least one)
        by_ip: bool,
        by_id: bool,
        by_mac: bool,
    },
    Unban {
        id: u32,
    },
    ForumOpen {
        channel: u32,
    },
    ForumNewPost {
        channel: u32,
        title: String,
        text: String,
        image: Option<String>,
    },
    ForumOpenPost {
        channel: u32,
        post: u64,
    },
    ForumReply {
        channel: u32,
        post: u64,
        text: String,
    },
    ForumDelete {
        channel: u32,
        post: u64,
    },
    /// drag and drop in the room list: put `channel_id` inside `parent`, just before `before` (None = last)
    MoveRoom {
        channel_id: u32,
        parent: Option<u32>,
        before: Option<u32>,
    },
    /// send someone back to the default room
    KickFromRoom {
        client_id: u32,
        reason: String,
    },
    FilesOpen {
        channel: u32,
    },
    /// one piece of an upload; `upload` is picked by the client, `offset` 0 starts it
    FileUpload {
        channel: u32,
        upload: u32,
        name: String,
        total: u64,
        offset: u64,
        #[serde(with = "serde_bytes")]
        data: Vec<u8>,
    },
    FileDownload {
        channel: u32,
        file: u64,
    },
    FileDelete {
        channel: u32,
        file: u64,
    },
    FileRename {
        channel: u32,
        file: u64,
        name: String,
    },
    /// an announcement card; `notify` pings everyone who can see the room
    Announce {
        channel: u32,
        title: String,
        text: String,
        image: Option<String>,
        images: Vec<String>,
        color: Option<[u8; 3]>,
        pin: bool,
        notify: bool,
    },
    /// change a message (your own; announcements: anyone who may post there)
    EditMessage {
        scope: ChatScope,
        id: u64,
        title: String,
        text: String,
        image: Option<String>,
        images: Vec<String>,
        color: Option<[u8; 3]>,
    },
    PinMessage {
        scope: ChatScope,
        id: u64,
        pinned: bool,
    },
    /// new forum post (`post` None) or an edit of one
    ForumSave {
        channel: u32,
        post: Option<u64>,
        title: String,
        text: String,
        image: Option<String>,
        images: Vec<String>,
        tags: Vec<u32>,
        color: Option<[u8; 3]>,
    },
    ForumModerate {
        channel: u32,
        post: u64,
        pinned: Option<bool>,
        locked: Option<bool>,
    },
    ForumDeleteReply {
        channel: u32,
        post: u64,
        reply: u64,
    },
    /// "I accept the rules" (rules gate)
    AcceptRules,
    /// the game I'm playing ("" = none)
    SetGame {
        game: String,
    },
    /// leave me out of the public "who's online" list
    SetPresence {
        hidden: bool,
    },
    /// a friend request (or its answer) for whoever here has this friend ID
    Friend {
        to_code: String,
        note: FriendNote,
    },
    /// FIRST message instead of Hello: a light link only for talking to friends who are
    /// on this server — no room, not in the list, not counted as online
    Messenger {
        version: u32,
        identity: String,
        nickname: String,
        server_password: String,
    },
    /// a message (or a poke) for a friend who is on this server
    FriendChat {
        to_code: String,
        text: String,
        poke: bool,
    },
    /// FIRST message of a backup server linking to its main server
    /// (`active`: the backup has been serving people while the main one was down)
    MirrorHello {
        version: u32,
        key: String,
        active: bool,
    },
    /// backup → main, when handing back: a piece of one of its data files
    MirrorFile {
        path: String,
        offset: u64,
        total: u64,
        #[serde(with = "serde_bytes")]
        data: Vec<u8>,
    },
    /// backup → main: all files sent
    MirrorDone,
    /// empty a room's chat (or the server chat)
    ClearChat {
        scope: ChatScope,
    },
    /// my own short status ("" clears it)
    SetStatus {
        text: String,
    },
    /// find messages in the rooms I can see (and the server chat)
    Search {
        query: String,
    },
    /// the audit log (PERM_AUDIT)
    GetAudit,
    /// a new invite link: valid for `hours` (0 = forever), `max_uses` people (0 = no limit),
    /// optionally starting in a room and giving a group
    CreateInvite {
        hours: u32,
        max_uses: u32,
        room: Option<u32>,
        group: Option<u32>,
    },
    RevokeInvite {
        code: String,
    },
    ListInvites,
    /// zip the data folder now (PERM_AUDIT)
    BackupNow,
    ListBots,
    /// a new bot account; the answer carries its token (shown once)
    CreateBot {
        name: String,
        group: Option<u32>,
    },
    DeleteBot {
        id: u32,
    },
    /// a new token for a bot (the old one stops working)
    ResetBotToken {
        id: u32,
    },
    // ---- protocol 19
    /// the voice room people land in when they connect (PERM_SERVER)
    SetDefaultRoom {
        channel_id: u32,
    },
    /// the server's home page: sections, cards and background (PERM_SERVER)
    SetHome(HomeLayout),
    /// a message for everyone online: a pop-up with a sound (PERM_ANNOUNCE)
    Alert {
        text: String,
    },
    /// the order of the groups: lists, and the icons next to names (PERM_GROUPS)
    OrderGroups {
        ids: Vec<u32>,
    },
    // ---- 0.34
    /// new settings for my live while it's on (quality, source, privacy): viewers
    /// keep watching. Older servers ignore it.
    StreamUpdate {
        info: StreamInfo,
    },
    // ---- 0.35
    /// stop an upload of mine (the server throws away what it got)
    FileCancel {
        upload: u32,
    },
    /// stop a download of mine
    FileDownloadCancel {
        channel: u32,
        file: u64,
    },
}

/// A bot account (its token is never shown again after creation).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct BotInfo {
    pub id: u32,
    pub name: String,
    pub created: u64,
    pub by: String,
    pub groups: Vec<u32>,
    pub online: bool,
}

/// What happened, for the audit log.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditKind {
    Kick,
    KickFromRoom,
    Ban,
    Unban,
    Move,
    RoomCreated,
    RoomEdited,
    RoomDeleted,
    ChatCleared,
    MessageDeleted,
    GroupsGiven,
    GroupSaved,
    GroupDeleted,
    SettingsChanged,
    InviteCreated,
    InviteRevoked,
    JoinedByInvite,
    Backup,
    PrivilegeKey,
    BotCreated,
    BotDeleted,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AuditEntry {
    pub ts: u64,
    /// who did it (nickname at the time)
    pub who: String,
    pub kind: AuditKind,
    /// who or what it was done to
    pub target: String,
    /// reason, duration, room…
    pub detail: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct InviteInfo {
    pub code: String,
    pub by: String,
    pub created: u64,
    /// unix seconds; 0 = never
    pub expires: u64,
    /// 0 = no limit
    pub max_uses: u32,
    pub uses: u32,
    pub room: Option<u32>,
    pub group: Option<u32>,
    /// the server's public address (S2M_PUBLIC_ADDRESS), when it has one; links use it
    #[serde(default)]
    pub address: String,
}

impl InviteInfo {
    /// The link to share; `fallback` is the address I connected with.
    pub fn link(&self, fallback: &str) -> String {
        invite_link(
            if self.address.is_empty() {
                fallback
            } else {
                &self.address
            },
            &self.code,
        )
    }
    pub fn valid(&self, now: u64) -> bool {
        (self.expires == 0 || now < self.expires)
            && (self.max_uses == 0 || self.uses < self.max_uses)
    }
}

/// `speak2much://join/<host:port>/<code>`, the link people share.
pub fn invite_link(addr: &str, code: &str) -> String {
    format!("speak2much://join/{addr}/{code}")
}

/// Reads an invite link (also without the `speak2much://` part, or with `/` at the end).
/// Returns (address, code).
pub fn parse_invite_link(s: &str) -> Option<(String, String)> {
    let s = s.trim().trim_end_matches('/');
    let rest = s.strip_prefix("speak2much://").unwrap_or(s);
    let rest = rest.strip_prefix("join/")?;
    let (addr, code) = rest.rsplit_once('/')?;
    let ok_code =
        !code.is_empty() && code.len() <= 32 && code.chars().all(|c| c.is_ascii_alphanumeric());
    let ok_addr = !addr.is_empty()
        && addr.len() <= 255
        && !addr.contains(char::is_whitespace)
        && !addr.contains('/');
    (ok_code && ok_addr).then(|| (addr.to_string(), code.to_string()))
}

/// What the app puts in `server_password` when it joins with an invite.
pub const INVITE_PREFIX: &str = "invite:";

/// Friend requests travel through a server both people are on; nothing is kept there.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FriendNote {
    Request,
    Accept,
    Decline,
    /// unfriended, or a request taken back
    Remove,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct DeviceInfo {
    /// e.g. "Windows 11 Pro 24H2 (build 26100)"
    pub os: String,
    /// e.g. "SPEAK2MUCH 0.3.1"
    pub client: String,
    /// "desktop" or "mobile"
    pub kind: String,
    /// CPU architecture, e.g. "x86_64"
    pub arch: String,
    /// fingerprint of the network card's MAC address (not the address itself); empty if unknown
    pub mac: String,
}

/// Everything an admin sees in "Player details".
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct ClientDetails {
    pub id: u32,
    pub nickname: String,
    pub identity: String,
    pub is_admin: bool,
    pub device: Option<DeviceInfo>,
    /// control connection, as the server sees it (public IP:port)
    pub address: String,
    pub voice_address: Option<String>,
    pub p2p_public: Option<String>,
    pub p2p_local: Vec<String>,
    pub connected_secs: u64,
    /// seconds since the player last talked (None = never)
    pub last_talk_secs: Option<u64>,
    pub rtt_ms: Option<u32>,
    /// loss reported by the player's client (incoming voice)
    pub loss_in_pct: Option<f32>,
    /// loss the server sees on the player's outgoing voice
    pub loss_out_pct: f32,
    pub voice_sent_packets: u64,
    pub voice_sent_bytes: u64,
    pub voice_received_packets: u64,
    pub voice_received_bytes: u64,
    pub relay_bytes: u64,
    pub streaming: bool,
    pub viewers: u32,
    pub watching: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub enum ServerMsg {
    Welcome {
        client_id: u32,
        udp_token: u64,
        server_name: String,
        welcome_message: String,
        is_admin: bool,
        default_channel: u32,
        info: ServerQuery,
        settings: ServerSettings,
        groups: Vec<GroupInfo>,
        channels: Vec<ChannelInfo>,
        clients: Vec<ClientInfo>,
    },
    Error {
        message: String,
    },
    Disconnect {
        reason: String,
    },
    ChannelAdded(ChannelInfo),
    ChannelUpdated(ChannelInfo),
    ChannelRemoved {
        id: u32,
    },
    ClientJoined(ClientInfo),
    ClientUpdated(ClientInfo),
    ClientLeft {
        id: u32,
        reason: String,
    },
    Chat {
        scope: ChatScope,
        msg: ChatMessage,
    },
    Poke {
        from: u32,
        from_name: String,
        text: String,
    },
    /// for private streams: someone asked to watch
    StreamWatchRequest {
        viewer: u32,
        viewer_name: String,
    },
    /// connect to this peer (hole punching)
    StreamPeer {
        peer: u32,
        session: u64,
        role: PeerRole,
        public_addr: Option<SocketAddr>,
        local_addrs: Vec<SocketAddr>,
        /// encrypts the live between the two of us
        key: [u8; 32],
    },
    StreamPeerClosed {
        peer: u32,
        session: u64,
    },
    StreamDenied {
        streamer: u32,
        reason: String,
    },
    Pong {
        t: u64,
    },
    Asset {
        hash: String,
        mime: String,
        #[serde(with = "serde_bytes")]
        data: Vec<u8>,
    },
    AssetMissing {
        hash: String,
    },
    // ---- added in 0.3.1
    Details(ClientDetails),
    // ---- protocol 3
    AssetStored {
        purpose: AssetPurpose,
        hash: String,
    },
    /// the server's look changed (sent to everyone)
    ServerUpdated {
        settings: ServerSettings,
    },
    /// reactions or link preview changed
    ChatUpdated {
        scope: ChatScope,
        msg: ChatMessage,
    },
    ChatDeleted {
        scope: ChatScope,
        id: u64,
    },
    /// recent messages of a room or the server chat
    History {
        scope: ChatScope,
        messages: Vec<ChatMessage>,
    },
    /// someone wrote in a room you can see (for unread counters)
    RoomActivity {
        channel: u32,
    },
    Groups(Vec<GroupInfo>),
    /// the full room list again (after your groups changed what you can see)
    Channels(Vec<ChannelInfo>),
    Members(Vec<MemberInfo>),
    Bans(Vec<BanInfo>),
    ForumList {
        channel: u32,
        posts: Vec<ForumPost>,
    },
    ForumThread {
        channel: u32,
        post: ForumPost,
        replies: Vec<ChatMessage>,
    },
    /// a short confirmation to show (e.g. "You are now SUPERADMIN")
    Notice {
        text: String,
    },
    FileList {
        channel: u32,
        files: Vec<FileEntry>,
        used: u64,
        quota: u64,
    },
    /// the server took `received` bytes of upload `upload` (progress); `done` when finished
    FileUploadAck {
        upload: u32,
        received: u64,
        done: bool,
    },
    /// one piece of a download; offset + data.len() == total ends it
    FileData {
        channel: u32,
        file: u64,
        name: String,
        total: u64,
        offset: u64,
        #[serde(with = "serde_bytes")]
        data: Vec<u8>,
    },
    /// someone posted an announcement with "notify everyone"
    Announcement {
        channel: u32,
        title: String,
        from_name: String,
    },
    /// a friend request or answer from someone on this server
    Friend {
        from_identity: String,
        from_name: String,
        note: FriendNote,
    },
    /// the messenger link is open
    MessengerReady,
    /// a friend's message or poke
    FriendChat {
        from_identity: String,
        from_name: String,
        text: String,
        poke: bool,
    },
    /// this server is a backup on standby: try the same address again (another machine answers)
    Standby,
    /// you are on the backup server (the main one is down)
    OnBackup,
    /// main → backup: a piece of a data file
    MirrorFile {
        path: String,
        offset: u64,
        total: u64,
        #[serde(with = "serde_bytes")]
        data: Vec<u8>,
    },
    /// main → backup: a data file was deleted
    MirrorRemove {
        path: String,
    },
    /// main → backup: send me your files first (you were serving while I was down)
    MirrorPull,
    /// main → backup: still here
    MirrorPing,
    /// my key for voice packets (sent right after Welcome, over the encrypted link)
    VoiceKey {
        key: [u8; 32],
    },
    /// a room's chat (or the server chat) was emptied
    ChatCleared {
        scope: ChatScope,
        by: String,
    },
    /// answer to Search: newest first
    SearchResults {
        query: String,
        hits: Vec<(ChatScope, ChatMessage)>,
    },
    /// someone wrote @me somewhere I can see
    Mentioned {
        scope: ChatScope,
        msg: ChatMessage,
    },
    /// newest first
    Audit(Vec<AuditEntry>),
    Invites(Vec<InviteInfo>),
    InviteCreated(InviteInfo),
    BackupDone {
        name: String,
        bytes: u64,
    },
    Bots(Vec<BotInfo>),
    /// the token to give the bot program; it isn't kept anywhere in plain text
    BotToken {
        id: u32,
        token: String,
    },
    // ---- protocol 19
    /// people now land in this room when they connect
    DefaultRoom {
        channel: u32,
    },
    /// where this server's backup can be reached (`S2M_MIRROR_BACKUP` on the main
    /// server; "" = none): the app keeps it and tries it when this server doesn't answer
    BackupAddress {
        addr: String,
    },
    /// the server's home page (after Welcome, and whenever an admin changes it)
    Home(HomeLayout),
    /// latest line and counts of the pages I can see (all of them after Welcome,
    /// then one at a time as things are written)
    Previews(Vec<PagePreview>),
    /// open this page (a newcomer's welcome page)
    OpenPage {
        channel: u32,
    },
    /// an admin's message for everyone: show it with a sound, keep it until closed
    Alert {
        from_name: String,
        text: String,
        ts: u64,
    },
}

// ---------------------------------------------------------------- framing
/// Channel names that are decorations, not rooms (TeamSpeak-style spacers):
/// `[cspacer]Text`, `[lspacer]Text`, `[rspacer]Text`, `[*spacer]─`.
pub fn spacer_kind(name: &str) -> Option<(char, &str)> {
    let rest = name.strip_prefix('[')?;
    let end = rest.find("spacer]")?;
    let kind = match &rest[..end] {
        "c" => 'c',
        "l" | "" => 'l',
        "r" => 'r',
        "*" => '*',
        _ => return None,
    };
    Some((kind, &rest[end + "spacer]".len()..]))
}

/// Stable 64-bit FNV-1a hash in hex, used as the asset id.
pub fn content_hash(data: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// First byte of a message in the current format (MessagePack with field names).
/// 0xC1 is never used by MessagePack, and a bincode message (protocol 23 and older)
/// starts with its variant number, which never gets that high.
pub const WIRE: u8 = 0xC1;

/// A message in the current format, with its length prefix (for the TCP channel).
pub fn encode<T: Serialize>(msg: &T) -> Vec<u8> {
    with_len(wire_bytes(msg))
}

/// A message in the format of protocol 23 and older (bincode), for talking to old
/// apps and servers: telling them to update, asking them for a banner.
pub fn encode_legacy<T: Serialize>(msg: &T) -> Vec<u8> {
    with_len(legacy_bytes(msg))
}

fn with_len(body: Vec<u8>) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 4);
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

/// A message body in the current format (no length prefix), e.g. for UDP.
pub fn wire_bytes<T: Serialize>(msg: &T) -> Vec<u8> {
    let mut v = vec![WIRE];
    rmp_serde::encode::write_named(&mut v, msg).expect("serialize");
    v
}

/// A message body in the old format (no length prefix).
pub fn legacy_bytes<T: Serialize>(msg: &T) -> Vec<u8> {
    bincode::serialize(msg).expect("serialize")
}

/// Whether a body is in the current format (else it came from an old app or server).
pub fn is_wire(body: &[u8]) -> bool {
    body.first() == Some(&WIRE)
}

/// Reads a message in either format. None for what this version doesn't know (a
/// message added later): callers skip it.
pub fn decode<'a, T: Deserialize<'a>>(body: &'a [u8]) -> Option<T> {
    if is_wire(body) {
        rmp_serde::from_slice(&body[1..]).ok()
    } else {
        bincode::deserialize(body).ok()
    }
}

pub fn put_u64(buf: &mut Vec<u8>, v: u64) {
    buf.extend_from_slice(&v.to_le_bytes());
}
pub fn get_u64(b: &[u8], at: usize) -> Option<u64> {
    b.get(at..at + 8)
        .map(|s| u64::from_le_bytes(s.try_into().unwrap()))
}
pub fn get_u32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4)
        .map(|s| u32::from_le_bytes(s.try_into().unwrap()))
}
pub fn get_u16(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at + 2)
        .map(|s| u16::from_le_bytes(s.try_into().unwrap()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spacers() {
        assert_eq!(spacer_kind("[cspacer]WELCOME"), Some(('c', "WELCOME")));
        assert_eq!(spacer_kind("[*spacer]─"), Some(('*', "─")));
        assert_eq!(spacer_kind("Lobby"), None);
        assert_eq!(spacer_kind("[x]Lobby"), None);
    }

    #[test]
    fn friend_codes() {
        let a = friend_code("0123456789abcdef0011");
        assert_eq!(a.len(), 8);
        assert_eq!(a, friend_code("0123456789abcdef"));
        assert_ne!(a, friend_code("0123456789abcdee"));
        assert_eq!(
            parse_friend_code(&format!("#{} {}", &a[..4], &a[4..])),
            Some(a.clone())
        );
        assert_eq!(parse_friend_code("#1234"), None);
        assert_eq!(parse_friend_code("abc12345678"), None);
    }

    #[test]
    fn roundtrip() {
        let m = ClientMsg::Hello {
            version: 1,
            nickname: "Player".into(),
            identity: "abc".into(),
            server_password: String::new(),
            admin_password: String::new(),
        };
        let f = encode(&m);
        let len = u32::from_le_bytes(f[..4].try_into().unwrap()) as usize;
        let back: ClientMsg = decode(&f[4..4 + len]).unwrap();
        assert!(matches!(back, ClientMsg::Hello { nickname, .. } if nickname == "Player"));
    }
}

/// How good someone's connection is: 3 good, 2 fair, 1 poor, 0 not known.
pub fn link_quality(rtt_ms: u16, loss_permille: u16) -> u8 {
    if rtt_ms == 0 {
        return 0;
    }
    if rtt_ms > 250 || loss_permille > 80 {
        1
    } else if rtt_ms > 120 || loss_permille > 25 {
        2
    } else {
        3
    }
}

#[cfg(test)]
mod invite_tests {
    use super::*;
    #[test]
    fn invite_links_round_trip() {
        let l = invite_link("play.example.com:9987", "Ab12Cd34");
        assert_eq!(
            parse_invite_link(&l),
            Some(("play.example.com:9987".into(), "Ab12Cd34".into()))
        );
        assert_eq!(
            parse_invite_link("join/1.2.3.4:9987/XYZ/"),
            Some(("1.2.3.4:9987".into(), "XYZ".into()))
        );
        assert_eq!(parse_invite_link("speak2much://join/host/bad code"), None);
        assert_eq!(parse_invite_link("https://example.com"), None);
        let mut i = InviteInfo {
            max_uses: 2,
            uses: 1,
            ..Default::default()
        };
        assert!(i.valid(100));
        i.uses = 2;
        assert!(!i.valid(100));
        i.max_uses = 0;
        i.expires = 50;
        assert!(!i.valid(100));
    }
}

#[cfg(test)]
mod compat_tests {
    use super::*;
    use serde::{Deserialize, Serialize};

    // the same message in an older and a newer version
    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    enum OldMsg {
        Hi { name: String },
        Bye,
    }
    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    enum NewMsg {
        Hi {
            name: String,
            #[serde(default)]
            color: u32,
        },
        Bye,
        Wave { times: u8 },
    }

    #[test]
    fn newer_and_older_understand_each_other() {
        // newer → older: the field it doesn't know is skipped
        let b = encode(&NewMsg::Hi { name: "Ana".into(), color: 7 });
        assert_eq!(decode::<OldMsg>(&b[4..]), Some(OldMsg::Hi { name: "Ana".into() }));
        // older → newer: the missing field takes its default
        let b = encode(&OldMsg::Hi { name: "Rui".into() });
        assert_eq!(decode::<NewMsg>(&b[4..]), Some(NewMsg::Hi { name: "Rui".into(), color: 0 }));
        // a message the older one doesn't know: None (skipped), not a broken connection
        let b = encode(&NewMsg::Wave { times: 3 });
        assert_eq!(decode::<OldMsg>(&b[4..]), None);
        assert_eq!(decode::<OldMsg>(&encode(&NewMsg::Bye)[4..]), Some(OldMsg::Bye));
    }

    #[test]
    fn real_messages_round_trip_and_old_format_still_reads() {
        let m = ClientMsg::Hello {
            version: PROTOCOL_VERSION,
            nickname: "Ana".into(),
            identity: "id".into(),
            server_password: String::new(),
            admin_password: String::new(),
        };
        let b = encode(&m);
        assert!(is_wire(&b[4..]));
        assert!(matches!(decode::<ClientMsg>(&b[4..]), Some(ClientMsg::Hello { version, .. }) if version == PROTOCOL_VERSION));
        // an app of protocol 23 sends bincode: still read (to tell it to update)
        let old = encode_legacy(&m);
        assert!(!is_wire(&old[4..]));
        assert!(matches!(decode::<ClientMsg>(&old[4..]), Some(ClientMsg::Hello { .. })));
        // bytes stay compact
        let big = ClientMsg::SetAvatar { data: vec![200u8; 10_000] };
        assert!(wire_bytes(&big).len() < 10_100);
    }
}

#[cfg(test)]
mod json_tests {
    use super::*;
    /// bots talk JSON: bytes stay a list of numbers, both ways
    #[test]
    fn bytes_in_json_are_unchanged() {
        let m = ClientMsg::SetAvatar { data: vec![1, 2, 255] };
        let j = serde_json::to_string(&m).unwrap();
        assert_eq!(j, r#"{"SetAvatar":{"data":[1,2,255]}}"#);
        assert!(matches!(serde_json::from_str::<ClientMsg>(&j), Ok(ClientMsg::SetAvatar { data }) if data == vec![1, 2, 255]));
    }
}
