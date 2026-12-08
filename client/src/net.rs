//! Ligação TCP de controlo ao servidor (thread própria com runtime tokio).

use crossbeam_channel::Sender;
use s2m_proto::*;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

pub enum NetEvent {
    Connected { server_addr: SocketAddr },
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
            let reason = rt.block_on(run(host, port, hello, rx, &events, &wake));
            let _ = events.send(NetEvent::Disconnected(reason));
            wake();
        })
        .expect("thread");
    Connection { tx }
}

async fn run(
    host: String,
    port: u16,
    hello: ClientMsg,
    mut rx: mpsc::UnboundedReceiver<Option<ClientMsg>>,
    events: &Sender<NetEvent>,
    wake: &(impl Fn() + Send + Sync),
) -> String {
    let addrs: Vec<SocketAddr> = match tokio::net::lookup_host((host.as_str(), port)).await {
        Ok(a) => a.collect(),
        Err(e) => return format!("Não encontrei '{host}': {e}"),
    };
    // preferir IPv4 (mais simples para NAT/P2P)
    let mut addrs = addrs;
    addrs.sort_by_key(|a| !a.is_ipv4());
    let Some(addr) = addrs.first().copied() else {
        return "Endereço inválido".into();
    };
    let sock =
        match tokio::time::timeout(Duration::from_secs(6), tokio::net::TcpStream::connect(addr))
            .await
        {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => return format!("Não foi possível ligar a {addr}: {e}"),
            Err(_) => return format!("Tempo esgotado a ligar a {addr}"),
        };
    let _ = sock.set_nodelay(true);
    let (mut rd, mut wr) = sock.into_split();
    if wr.write_all(&encode(&hello)).await.is_err() {
        return "Ligação perdida".into();
    }
    let _ = events.send(NetEvent::Connected { server_addr: addr });
    wake();

    let start = Instant::now();
    let mut ping = tokio::time::interval(Duration::from_secs(5));
    let mut len = [0u8; 4];
    loop {
        tokio::select! {
            r = rd.read_exact(&mut len) => {
                if r.is_err() { return "Ligação ao servidor perdida".into(); }
                let n = u32::from_le_bytes(len) as usize;
                if n > MAX_FRAME { return "Protocolo inválido".into(); }
                let mut body = vec![0u8; n];
                if rd.read_exact(&mut body).await.is_err() { return "Ligação ao servidor perdida".into(); }
                let Some(msg) = decode::<ServerMsg>(&body) else { continue };
                match msg {
                    ServerMsg::Pong { t } => {
                        let now = start.elapsed().as_millis() as u64;
                        let _ = events.send(NetEvent::Ping(now.saturating_sub(t) as u32));
                    }
                    ServerMsg::Disconnect { reason } => return reason,
                    m => { let _ = events.send(NetEvent::Msg(m)); }
                }
                wake();
            }
            cmd = rx.recv() => {
                match cmd {
                    Some(Some(m)) => { if wr.write_all(&encode(&m)).await.is_err() { return "Ligação perdida".into(); } }
                    _ => { let _ = wr.shutdown().await; return "Desligado".into(); }
                }
            }
            _ = ping.tick() => {
                let t = start.elapsed().as_millis() as u64;
                if wr.write_all(&encode(&ClientMsg::Ping { t })).await.is_err() { return "Ligação perdida".into(); }
            }
        }
    }
}

/// Socket UDP com buffers grandes (vídeo P2P e voz).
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

/// No Windows um ICMP "port unreachable" faz o próximo recv falhar com WSAECONNRESET.
#[cfg(windows)]
fn disable_connreset(s: &UdpSocket) {
    use std::os::windows::io::AsRawSocket;
    const SIO_UDP_CONNRESET: u32 = 0x9800000C;
    let mut flag: u32 = 0;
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

/// IP local usado para chegar ao servidor (candidato LAN para P2P).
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
