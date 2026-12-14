//! TCP control connection to the server (own thread with a tokio runtime).

use crossbeam_channel::Sender;
use s2m_proto::*;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Disconnect reason meaning "the server moved; reconnect quietly".
pub const RECONNECT: &str = "\u{1}reconnect";

pub enum NetEvent {
    /// connected; `server_key` is the server's long-term public key (remembered per server)
    Connected {
        server_addr: SocketAddr,
        server_key: Vec<u8>,
    },
    Msg(ServerMsg),
    Ping(u32),
    Disconnected(String),
}

pub struct Connection {
    tx: mpsc::UnboundedSender<Option<ClientMsg>>,
}

impl Connection {
    pub fn send(&self, m: ClientMsg) {
        let _ = self.tx.send(Some(m));
    }
    pub fn close(&self) {
        let _ = self.tx.send(None);
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.close();
    }
}

pub fn connect(
    host: String,
    port: u16,
    backup: Option<String>,
    hello: ClientMsg,
    events: Sender<NetEvent>,
    wake: impl Fn() + Send + Sync + 'static,
) -> Connection {
    let (tx, rx) = mpsc::unbounded_channel();
    std::thread::Builder::new()
        .name("s2m-net".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let reason = rt.block_on(run(host, port, backup, hello, rx, &events, &wake));
            let _ = events.send(NetEvent::Disconnected(reason));
            wake();
        })
        .expect("thread");
    Connection { tx }
}

async fn run(
    host: String,
    port: u16,
    backup: Option<String>,
    mut hello: ClientMsg,
    mut rx: mpsc::UnboundedReceiver<Option<ClientMsg>>,
    events: &Sender<NetEvent>,
    wake: &(impl Fn() + Send + Sync),
) -> String {
    // my secret makes my key for the handshake, and is never sent: the server
    // knows me by the key I prove I have
    let my_key: Option<[u8; 32]> = match &mut hello {
        ClientMsg::Hello { identity, .. } | ClientMsg::Messenger { identity, .. }
            if !identity.is_empty() =>
        {
            let k = s2m_proto::secure::identity_key(identity);
            identity.clear();
            Some(k)
        }
        _ => None,
    };
    let mut addrs: Vec<SocketAddr> = match tokio::net::lookup_host((host.as_str(), port)).await {
        Ok(a) => a.collect(),
        Err(e) if backup.is_none() => return format!("Could not resolve '{host}': {e}"),
        Err(_) => Vec::new(),
    };
    // prefer IPv4 (simpler for NAT/P2P)
    addrs.sort_by_key(|a| !a.is_ipv4());
    // then the backup server the main one told us about (it answers `Standby`
    // while the main server is up, so trying it costs nothing)
    if let Some(b) = backup.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
        let (bh, bp) = match b.rsplit_once(':') {
            Some((h, p)) if p.parse::<u16>().is_ok() => {
                (h.trim_matches(['[', ']']).to_string(), p.parse().unwrap())
            }
            _ => (b.to_string(), port),
        };
        let found: Vec<SocketAddr> = match tokio::net::lookup_host((bh.as_str(), bp)).await {
            Ok(list) => list.collect(),
            Err(_) => Vec::new(),
        };
        for a in found {
            if !addrs.contains(&a) {
                addrs.push(a);
            }
        }
    }
    if addrs.is_empty() {
        return "Invalid address".into();
    }
    // A name can point at more than one machine (a main server and its backup).
    // Try each in turn; a backup on standby answers `Standby` and we move on.
    let mut last_err = String::new();
    let mut found = None;
    // with somewhere else to go, don't wait long on a machine that's gone
    let wait = Duration::from_secs(if addrs.len() > 1 { 2 } else { 4 });
    for addr in addrs.iter().copied() {
        let sock = match tokio::time::timeout(wait, tokio::net::TcpStream::connect(addr)).await {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => {
                last_err = format!("Could not connect to {host}: {e}");
                continue;
            }
            Err(_) => {
                last_err = format!("Timed out connecting to {host}");
                continue;
            }
        };
        let _ = sock.set_nodelay(true);
        let (rd, wr) = sock.into_split();
        // every connection is encrypted (Noise); we learn the server's key here
        let (mut rd, mut wr, server_key) = match tokio::time::timeout(
            Duration::from_secs(6),
            s2m_proto::secure::client_handshake(rd, wr, my_key.as_ref().map(|k| &k[..])),
        )
        .await
        {
            Ok(Ok(v)) => v,
            _ => {
                last_err = format!("Could not connect to {host} (an older server?)");
                continue;
            }
        };
        if wr.write_frame(&encode(&hello)).await.is_err() {
            last_err = "Connection lost".into();
            continue;
        }
        // the first answer tells us whether this machine is the one serving
        let first = tokio::time::timeout(Duration::from_secs(8), rd.read_frame())
            .await
            .ok()
            .and_then(|r| r.ok())
            .and_then(|b| decode::<ServerMsg>(&b));
        match first {
            Some(ServerMsg::Standby) => {
                last_err = format!("Could not connect to {host}");
                continue;
            }
            None => {
                // no answer at all: a server of protocol 23 or older can't read us
                last_err = match crate::servers::query(&host, addr.port()) {
                    Ok((q, _)) if q.protocol > 0 && q.protocol < MIN_PROTOCOL => crate::i18n::t(
                        "This server runs an older SPEAK2MUCH (0.30 or before). Ask its admin to update the server.",
                    )
                    .to_string(),
                    _ => format!("Could not connect to {host}"),
                };
                continue;
            }
            Some(m) => {
                found = Some((addr, rd, wr, m, server_key));
                break;
            }
        }
    }
    let Some((addr, mut rd, mut wr, first, server_key)) = found else {
        return last_err;
    };
    let _ = events.send(NetEvent::Connected {
        server_addr: addr,
        server_key,
    });
    match first {
        ServerMsg::Disconnect { reason } => return reason,
        m => {
            let _ = events.send(NetEvent::Msg(m));
        }
    }
    wake();

    // reading runs on its own, so a message is never cut in half by the select below
    let (in_tx, mut in_rx) = mpsc::unbounded_channel::<Option<ServerMsg>>();
    let reader = tokio::spawn(async move {
        loop {
            match rd.read_frame().await {
                Ok(b) => {
                    if let Some(m) = decode::<ServerMsg>(&b) {
                        if in_tx.send(Some(m)).is_err() {
                            break;
                        }
                    }
                }
                Err(_) => {
                    let _ = in_tx.send(None);
                    break;
                }
            }
        }
    });
    let start = Instant::now();
    let mut ping = tokio::time::interval(Duration::from_secs(5));
    let reason = loop {
        tokio::select! {
            m = in_rx.recv() => {
                let Some(Some(msg)) = m else { break "Connection to the server lost".to_string() };
                match msg {
                    ServerMsg::Pong { t } => {
                        let now = start.elapsed().as_millis() as u64;
                        let _ = events.send(NetEvent::Ping(now.saturating_sub(t) as u32));
                    }
                    ServerMsg::Disconnect { reason } => break reason,
                    // the backup is handing back to the main server: reconnect
                    ServerMsg::Standby => break RECONNECT.into(),
                    m => { let _ = events.send(NetEvent::Msg(m)); }
                }
                wake();
            }
            cmd = rx.recv() => {
                match cmd {
                    Some(Some(m)) => { if wr.write_frame(&encode(&m)).await.is_err() { break "Connection lost".into(); } }
                    _ => { let _ = wr.shutdown().await; break "Disconnected".into(); }
                }
            }
            _ = ping.tick() => {
                let t = start.elapsed().as_millis() as u64;
                if wr.write_frame(&encode(&ClientMsg::Ping { t })).await.is_err() { break "Connection lost".into(); }
            }
        }
    };
    reader.abort();
    reason
}

/// UDP socket with large buffers (P2P video and voice).
pub fn bind_udp(peer_hint: SocketAddr) -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let domain = if peer_hint.is_ipv4() {
        Domain::IPV4
    } else {
        Domain::IPV6
    };
    let s = Socket::new(domain, Type::DGRAM, Some(Protocol::UDP))?;
    let _ = s.set_recv_buffer_size(4 * 1024 * 1024);
    let _ = s.set_send_buffer_size(4 * 1024 * 1024);
    let any: SocketAddr = if peer_hint.is_ipv4() {
        "0.0.0.0:0".parse().unwrap()
    } else {
        "[::]:0".parse().unwrap()
    };
    s.bind(&any.into())?;
    let u: UdpSocket = s.into();
    disable_connreset(&u);
    Ok(u)
}

/// On Windows an ICMP "port unreachable" makes the next recv fail with WSAECONNRESET.
#[cfg(windows)]
fn disable_connreset(s: &UdpSocket) {
    use std::os::windows::io::AsRawSocket;
    const SIO_UDP_CONNRESET: u32 = 0x9800000C;
    let flag: u32 = 0;
    let mut ret: u32 = 0;
    unsafe {
        windows_sys::Win32::Networking::WinSock::WSAIoctl(
            s.as_raw_socket() as usize,
            SIO_UDP_CONNRESET,
            &flag as *const u32 as *const _,
            4,
            std::ptr::null_mut(),
            0,
            &mut ret,
            std::ptr::null_mut(),
            None,
        );
    }
}
#[cfg(not(windows))]
fn disable_connreset(_: &UdpSocket) {}

/// Local IP used to reach the server (LAN candidate for P2P).
pub fn local_ip_towards(server: SocketAddr) -> Option<std::net::IpAddr> {
    let s = UdpSocket::bind(if server.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    })
    .ok()?;
    s.connect(server).ok()?;
    s.local_addr().ok().map(|a| a.ip())
}
