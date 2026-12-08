//! SPEAK2MUCH protocol shared by the server and the client.
//!
//! * Control: TCP, `bincode` messages with a length prefix (u32 LE).
//! * Voice: UDP to the server (which forwards it to the channel).
//! * Screen stream: direct client↔client UDP (P2P); the server only does
//!   signalling and tells each side the other's public address.

use serde::{Deserialize, Serialize};
use std::net::SocketAddr;

pub const PROTOCOL_VERSION: u32 = 2;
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
/// voice client→server: `[UDP_VOICE][token u64][seq u16][flags u8][opus]`
/// voice server→client: `[UDP_VOICE][sender u32][seq u16][flags u8][opus]`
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
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StreamPrivacy {
    #[default]
    Public,
    Channel,
    Private,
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
    },
    EditChannel {
        channel_id: u32,
        name: String,
        topic: String,
        password: Option<String>,
        max_clients: u32,
    },
    DeleteChannel {
        channel_id: u32,
    },
    Chat {
        scope: ChatScope,
        text: String,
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
    NetStats { rtt_ms: u32, voice_loss_pct: f32 },
    /// Ask for a player's details (device, addresses, network). Admins only.
    Inspect { id: u32 },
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
        from: u32,
        from_name: String,
        text: String,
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
        data: Vec<u8>,
    },
    AssetMissing {
        hash: String,
    },
    // ---- added in 0.3.1
    Details(ClientDetails),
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

pub fn encode<T: Serialize>(msg: &T) -> Vec<u8> {
    let body = bincode::serialize(msg).expect("serialize");
    let mut out = Vec::with_capacity(body.len() + 4);
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

/// Plain bincode body (no length prefix), for UDP payloads.
pub fn bincode_bytes<T: Serialize>(msg: &T) -> Vec<u8> {
    bincode::serialize(msg).expect("serialize")
}

pub fn decode<'a, T: Deserialize<'a>>(body: &'a [u8]) -> Option<T> {
    bincode::deserialize(body).ok()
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
