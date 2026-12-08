//! Protocolo SPEAK2MUCH partilhado entre servidor e cliente.
//!
//! * Controlo: TCP, mensagens `bincode` com prefixo de tamanho (u32 LE).
//! * Voz: UDP para o servidor (que reencaminha para o canal).
//! * Stream de ecrã: UDP directo cliente↔cliente (P2P), o servidor só faz
//!   a sinalização e indica a cada lado o endereço público do outro.

use serde::{Deserialize, Serialize};
use std::net::SocketAddr;

pub const PROTOCOL_VERSION: u32 = 1;
pub const DEFAULT_PORT: u16 = 9987;
pub const MAX_FRAME: usize = 1024 * 1024;
pub const MAX_NICK: usize = 32;
pub const MAX_CHAT: usize = 2000;

// ---------------------------------------------------------------- UDP (servidor)
/// cliente → servidor: `[UDP_VOICE_HELLO][token u64 LE]` (a partir do socket de voz)
pub const UDP_VOICE_HELLO: u8 = 0x01;
/// cliente → servidor: `[UDP_P2P_HELLO][token u64 LE]` (a partir do socket P2P)
pub const UDP_P2P_HELLO: u8 = 0x02;
/// keepalive em qualquer direcção: `[UDP_PING][token u64]` → `[UDP_PING]`
pub const UDP_PING: u8 = 0x03;
/// voz cliente→servidor: `[UDP_VOICE][token u64][seq u16][flags u8][opus]`
/// voz servidor→cliente: `[UDP_VOICE][sender u32][seq u16][flags u8][opus]`
pub const UDP_VOICE: u8 = 0x10;
pub const VOICE_FLAG_END: u8 = 0x01;

// ---------------------------------------------------------------- UDP (P2P)
/// `[P2P_PUNCH][session u64][from u32]`
pub const P2P_PUNCH: u8 = 0x50;
/// `[P2P_VIDEO][session u64][frame u32][idx u16][count u16][flags u8][payload]`
pub const P2P_VIDEO: u8 = 0x51;
/// `[P2P_AUDIO][session u64][seq u16][opus]` (estéreo 48 kHz)
pub const P2P_AUDIO: u8 = 0x52;
/// `[P2P_KEYFRAME][session u64]` pedido de keyframe do espectador
pub const P2P_KEYFRAME: u8 = 0x53;
/// `[P2P_BYE][session u64]`
pub const P2P_BYE: u8 = 0x54;
pub const P2P_KEEPALIVE: u8 = 0x55;
pub const VIDEO_FLAG_KEY: u8 = 0x01;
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
    pub max_clients: u32, // 0 = ilimitado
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
    pub viewer_limit: u32, // 0 = ilimitado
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

// ---------------------------------------------------------------- mensagens TCP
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
    /// endereços locais (LAN) do socket P2P, para ligações na mesma rede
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
    /// para quem transmite em modo privado: alguém pediu para ver
    StreamWatchRequest {
        viewer: u32,
        viewer_name: String,
    },
    /// liga-te a este par (hole punching)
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
}

// ---------------------------------------------------------------- framing
pub fn encode<T: Serialize>(msg: &T) -> Vec<u8> {
    let body = bincode::serialize(msg).expect("serialize");
    let mut out = Vec::with_capacity(body.len() + 4);
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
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
    fn roundtrip() {
        let m = ClientMsg::Hello {
            version: 1,
            nickname: "Nunes".into(),
            identity: "abc".into(),
            server_password: String::new(),
            admin_password: String::new(),
        };
        let f = encode(&m);
        let len = u32::from_le_bytes(f[..4].try_into().unwrap()) as usize;
        let back: ClientMsg = decode(&f[4..4 + len]).unwrap();
        assert!(matches!(back, ClientMsg::Hello { nickname, .. } if nickname == "Nunes"));
    }
}
