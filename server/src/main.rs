//! SPEAK2MUCH voice server (TCP control + UDP voice + P2P signalling).

mod backup;
mod bots;
mod demo;
mod limits;
mod mirror;
mod panel;
mod preview;
mod state;
mod store;
mod traffic;

use anyhow::Result;
use s2m_proto::*;
use state::{Config, Shared, State};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::mpsc;
use tracing::{info, warn};

/// Encrypted halves of a connection.
pub type SRead = secure::SecureRead<OwnedReadHalf>;
pub type SWrite = secure::SecureWrite<OwnedWriteHalf>;

/// The server's long-term key (private). A backup reloads it when it takes over,
/// so apps see the main server's key and nothing looks different to them.
pub static SERVER_KEY: std::sync::RwLock<Vec<u8>> = std::sync::RwLock::new(Vec::new());

/// Abuse limits (per address).
static LIMITS: std::sync::OnceLock<limits::Limits> = std::sync::OnceLock::new();

/// Load the server's key from the data folder, or make one the first time.
pub fn load_server_key(dir: &std::path::Path) -> Vec<u8> {
    let p = dir.join("server_key");
    if let Ok(h) = std::fs::read_to_string(&p) {
        let b: Vec<u8> = (0..h.trim().len() / 2)
            .filter_map(|i| u8::from_str_radix(&h.trim()[i * 2..i * 2 + 2], 16).ok())
            .collect();
        if b.len() == 32 {
            return b;
        }
    }
    let (private, _) = secure::server_keypair();
    let hex: String = private.iter().map(|b| format!("{b:02x}")).collect();
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(&p, hex);
    private
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        // plain text when NO_COLOR is set (the Windows manager shows the log itself)
        .with_ansi(std::env::var_os("NO_COLOR").is_none())
        .init();

    let mut cfg = Config::from_env();
    // `speak2much-server seed-demo`: fill the running server with a showcase, then stop
    if std::env::args().nth(1).as_deref() == Some("seed-demo") {
        return demo::run(&cfg);
    }
    // `speak2much-server privilege-key`: a fresh one-time key (lost the first one, or
    // someone else got SUPERADMIN). Whoever uses it becomes the owner.
    // `speak2much-server panel`: a web page that runs several servers in this container
    if std::env::args().nth(1).as_deref() == Some("panel") {
        return panel::run(cfg.data_dir.clone()).await;
    }
    if std::env::args().nth(1).as_deref() == Some("privilege-key") {
        std::fs::create_dir_all(&cfg.data_dir)?;
        let key = store::new_privilege_key();
        std::fs::write(cfg.data_dir.join(store::NEW_KEY_FILE), &key)?;
        println!();
        println!("  New privilege key:  {key}");
        println!();
        println!("  In the app: click the server name > Use privilege key.");
        println!("  It works once. Whoever uses it becomes the server's owner:");
        println!("  SUPERADMIN and above every other SUPERADMIN.");
        println!();
        return Ok(());
    }
    cfg.local_admin = demo::make_local_token(&cfg.data_dir);
    info!(
        "SPEAK2MUCH server v{} — '{}' on port {} (TCP+UDP), max {} clients",
        env!("CARGO_PKG_VERSION"),
        cfg.name,
        cfg.port,
        cfg.max_clients
    );
    let bind: SocketAddr = format!("{}:{}", cfg.bind, cfg.port).parse()?;
    let tcp = TcpListener::bind(bind).await?;
    let udp = Arc::new(UdpSocket::bind(bind).await?);
    let key = load_server_key(&cfg.data_dir);
    info!(
        "server key fingerprint {}",
        secure::fingerprint(&secure::public_of(&key))
    );
    *SERVER_KEY.write().unwrap() = key;
    let _ = LIMITS.set(limits::Limits::from_env());
    traffic::limits_from_env();
    tokio::spawn(traffic::run(cfg.data_dir.clone()));
    tokio::spawn(async {
        let mut t = tokio::time::interval(Duration::from_secs(60));
        loop {
            t.tick().await;
            LIMITS.get().unwrap().sweep();
        }
    });
    let mcfg = mirror::MirrorCfg::from_env();
    let ctx = Arc::new((cfg.clone(), mcfg.clone()));
    let state: Shared = Arc::new(std::sync::Mutex::new(State::new(cfg.clone())));
    // a main server tells the apps where its backup is (the backup keeps what it copied)
    if let Some(m) = mcfg.as_ref().filter(|m| m.of.is_none()) {
        state.lock().unwrap().set_backup_addr(&m.backup);
        // the backup copies this folder: it needs the same passwords to let people in
        mirror::write_main_config(&cfg);
    }
    if let Some(m) = mcfg.clone() {
        if m.of.is_some() {
            tokio::spawn(mirror::run_backup(state.clone(), cfg.clone(), m));
        } else {
            info!("backup servers may link here (S2M_MIRROR_KEY is set)");
        }
    }

    // automatic backups of the data folder (not on a backup server waiting its turn)
    {
        let bcfg = backup::BackupCfg::from_env(&cfg.data_dir);
        if bcfg.every_hours > 0 {
            let data = cfg.data_dir.clone();
            let st = state.clone();
            info!(
                "backups every {} h into {} (keeping {})",
                bcfg.every_hours,
                bcfg.dir.display(),
                bcfg.keep
            );
            tokio::spawn(async move {
                let mut iv = tokio::time::interval(Duration::from_secs(bcfg.every_hours * 3600));
                iv.tick().await; // not right at start
                loop {
                    iv.tick().await;
                    if mirror::role() == mirror::STANDBY {
                        continue;
                    }
                    let (d, c) = (data.clone(), bcfg.clone());
                    match tokio::task::spawn_blocking(move || backup::make(&d, &c)).await {
                        Ok(Ok((name, bytes))) => {
                            info!("backup {name} ({} KB)", bytes / 1024);
                            st.lock()
                                .unwrap()
                                .audit_system(AuditKind::Backup, &name, "automatic");
                        }
                        Ok(Err(e)) => warn!("backup failed: {e}"),
                        Err(e) => warn!("backup failed: {e}"),
                    }
                }
            });
        }
    }
    tokio::spawn(udp_loop(udp.clone(), state.clone()));
    if let Some(b) = bots::BotCfg::from_env() {
        tokio::spawn(bots::serve(b, state.clone(), udp.clone()));
    }
    // live spacer values ({online}, {time}, rotating messages)
    {
        let st = state.clone();
        tokio::spawn(async move {
            let mut iv = tokio::time::interval(Duration::from_secs(1));
            loop {
                iv.tick().await;
                st.lock().unwrap().tick();
            }
        });
    }

    let accept = async {
        loop {
            match tcp.accept().await {
                Ok((sock, addr)) => {
                    let lim = LIMITS.get().unwrap();
                    if let Err(why) = lim.open(addr.ip()) {
                        tracing::debug!("{addr}: refused ({why})");
                        drop(sock);
                        continue;
                    }
                    let st = state.clone();
                    let ctx = ctx.clone();
                    tokio::spawn(async move {
                        if let Err(e) = handle_conn(sock, addr, st, ctx).await {
                            tracing::debug!("{addr}: {e}");
                        }
                        LIMITS.get().unwrap().closed(addr.ip());
                    });
                }
                Err(e) => warn!("accept: {e}"),
            }
        }
    };
    tokio::select! {
        _ = accept => {}
        _ = shutdown_signal() => info!("shutting down"),
    }
    Ok(())
}

async fn shutdown_signal() {
    // started by the Windows server manager: "stop" on stdin (or the manager going
    // away) ends the server cleanly — Windows has no SIGTERM for a window-less process
    if std::env::var("S2M_STOP_ON_STDIN")
        .map(|v| v == "1")
        .unwrap_or(false)
    {
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        std::thread::spawn(move || {
            let mut line = String::new();
            loop {
                line.clear();
                match std::io::stdin().read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) if line.trim().eq_ignore_ascii_case("stop") => break,
                    Ok(_) => {}
                }
            }
            let _ = tx.send(());
        });
        tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = rx => {} }
        return;
    }
    #[cfg(unix)]
    {
        let mut term =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
        tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = term.recv() => {} }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

async fn handle_conn(
    sock: TcpStream,
    addr: SocketAddr,
    state: Shared,
    ctx: Arc<(Config, Option<mirror::MirrorCfg>)>,
) -> Result<()> {
    sock.set_nodelay(true)?;
    let (mut rd, mut wr) = sock.into_split();
    // every connection is encrypted; an older app gets a clear message instead
    let mut magic = [0u8; 4];
    tokio::time::timeout(Duration::from_secs(10), rd.read_exact(&mut magic)).await??;
    if &magic != secure::MAGIC {
        let _ = wr
            .write_all(&encode(&ServerMsg::Disconnect {
                reason: "This server needs a newer SPEAK2MUCH: please update the app.".into(),
            }))
            .await;
        return Ok(());
    }
    let key = SERVER_KEY.read().unwrap().clone();
    let (mut rd, mut wr, client_pub) = tokio::time::timeout(
        Duration::from_secs(10),
        secure::server_handshake(rd, wr, &key),
    )
    .await??;
    // who this is, proven by the handshake (what the app writes in Hello is ignored)
    let proven = secure::public_identity(&client_pub);

    // Hello with a timeout
    let body = tokio::time::timeout(Duration::from_secs(10), rd.read_frame()).await??;
    // apps of protocol 23 and older talk bincode: answer them in it (a banner, or
    // "please update"); everything else is the current format
    let legacy = !s2m_proto::is_wire(&body);
    let reply_enc = move |m: &ServerMsg| if legacy { encode_legacy(m) } else { encode(m) };
    if let Some(ClientMsg::FetchAsset { hash }) = decode::<ClientMsg>(&body) {
        let found = state.lock().unwrap().asset(&hash);
        let reply = match found {
            Some((mime, data)) => ServerMsg::Asset {
                hash,
                mime,
                data: data.to_vec(),
            },
            None => ServerMsg::AssetMissing { hash },
        };
        wr.write_frame(&reply_enc(&reply)).await?;
        let _ = wr.shutdown().await;
        return Ok(());
    }
    // a backup server linking to us
    if let Some(ClientMsg::MirrorHello {
        version,
        key,
        active,
    }) = decode::<ClientMsg>(&body)
    {
        // say exactly what's wrong, on both sides
        // only the machine the main server names as its backup may link
        let from_backup = match &ctx.1 {
            Some(m) if !m.backup.is_empty() => {
                let host = m
                    .backup
                    .rsplit_once(':')
                    .map(|(h, _)| h)
                    .unwrap_or(&m.backup);
                let host = host.trim_matches(['[', ']']);
                match tokio::net::lookup_host((host, 0)).await {
                    Ok(list) => list.map(|a| a.ip()).any(|ip| ip == addr.ip()),
                    Err(_) => false,
                }
            }
            _ => false,
        };
        // The key is what lets a backup in. Its address (S2M_MIRROR_BACKUP) is where
        // apps reach it, which behind a VPN or NAT is often not where it links from,
        // so a different address is only noted.
        let wrong_key = matches!(&ctx.1, Some(m) if m.key.trim() != key.trim());
        if let Some(m) = &ctx.1 {
            if m.of.is_none() && !wrong_key && !from_backup {
                info!(
                    "{addr}: backup linking with the right key from an address other than S2M_MIRROR_BACKUP ({}): accepted",
                    if m.backup.is_empty() { "not set" } else { m.backup.as_str() }
                );
            }
        }
        let why = match &ctx.1 {
            None => Some("this server has no S2M_MIRROR_KEY, so it doesn't take backups".to_string()),
            Some(m) if m.of.is_some() => Some(
                "this server is itself a backup (S2M_MIRROR_OF is set): only the main server takes backups"
                    .to_string(),
            ),
            Some(m) if m.key.trim() != key.trim() => {
                Some("the keys differ: S2M_MIRROR_KEY must be exactly the same on both".to_string())
            }
            // newer and older servers copy each other fine from protocol 24 on
            _ if version < MIN_PROTOCOL => Some(format!(
                "the backup is too old (protocol {version}, this server needs {MIN_PROTOCOL} or newer): update it"
            )),
            _ => None,
        };
        if let Some(why) = why {
            warn!("{addr}: backup link refused: {why}");
            mirror::note(&ctx.0.data_dir, |s| {
                s.insert(
                    "refused".into(),
                    serde_json::json!(format!("{}: {why}", addr.ip())),
                );
                s.insert("refused_at".into(), serde_json::json!(mirror::now()));
            });
            // a wrong key counts like a wrong password (never the right machine's tries)
            if wrong_key && !from_backup && LIMITS.get().unwrap().failed(addr.ip()) {
                warn!("{addr}: blocked for 10 minutes after refused backup links");
            }
            wr.write_frame(&encode(&ServerMsg::Disconnect {
                reason: format!("Backup link refused: {why}"),
            }))
            .await?;
            return Ok(());
        }
        let dir = ctx.0.data_dir.clone();
        mirror::note(&dir, |s| {
            s.insert("role".into(), serde_json::json!("main"));
            s.insert("backup_linked".into(), serde_json::json!(true));
            s.insert(
                "backup_from".into(),
                serde_json::json!(addr.ip().to_string()),
            );
            s.insert("backup_since".into(), serde_json::json!(mirror::now()));
            s.remove("refused");
        });
        let r = mirror::serve_backup(rd, wr, state, ctx.0.clone(), active).await;
        mirror::note(&dir, |s| {
            s.insert("backup_linked".into(), serde_json::json!(false));
            s.insert("backup_left".into(), serde_json::json!(mirror::now()));
        });
        return r;
    }
    // a backup on standby sends people on (their app tries the same address again)
    if mirror::role() == mirror::STANDBY {
        wr.write_frame(&encode(&ServerMsg::Standby)).await?;
        let _ = wr.shutdown().await;
        return Ok(());
    }
    if let Some(ClientMsg::Messenger {
        version,
        identity: _,
        nickname,
        server_password,
    }) = decode::<ClientMsg>(&body)
    {
        let identity = proven.clone();
        return messenger_conn(
            rd,
            wr,
            addr,
            state,
            version,
            identity,
            nickname,
            server_password,
        )
        .await;
    }
    let Some(ClientMsg::Hello {
        version,
        nickname,
        identity: _,
        server_password,
        admin_password,
    }) = decode::<ClientMsg>(&body)
    else {
        anyhow::bail!("expected Hello");
    };
    let identity = proven;

    let (tx, mut rx) = mpsc::unbounded_channel::<Arc<Vec<u8>>>();
    let writer = tokio::spawn(async move {
        while let Some(frame) = rx.recv().await {
            traffic::add(&traffic::T.net_out, frame.len() + 18);
            if wr.write_frame(&frame).await.is_err() {
                break;
            }
        }
        let _ = wr.shutdown().await;
    });

    let reject = |msg: String| reply_enc(&ServerMsg::Disconnect { reason: msg });
    // an address that keeps sending wrong admin passwords loses the admin password,
    // not the server: it still joins like anyone else
    let admin_password =
        if !admin_password.is_empty() && LIMITS.get().unwrap().admin_blocked(addr.ip()) {
            String::new()
        } else {
            admin_password
        };
    let admitted = {
        let mut st = state.lock().unwrap();
        st.admit(
            version,
            &nickname,
            &identity,
            &server_password,
            &admin_password,
            tx.clone(),
            addr,
        )
    };
    // wrong admin password (often an old one an app still remembers): counted, but it
    // only ever blocks admin passwords from that address, never joining the server
    if !admin_password.is_empty() && !ctx.0.is_admin_password(&admin_password) {
        if LIMITS.get().unwrap().admin_failed(addr.ip()) {
            warn!("{addr}: admin passwords ignored for 10 minutes after wrong ones");
        }
    }
    let id = match admitted {
        Ok(id) => id,
        Err(reason) => {
            if reason.contains("password") || reason.contains("invite") {
                if LIMITS.get().unwrap().failed(addr.ip()) {
                    warn!("{addr}: blocked for 10 minutes after wrong passwords");
                }
                // slow down guessing
                tokio::time::sleep(Duration::from_millis(800)).await;
            }
            let _ = tx.send(Arc::new(reject(reason.clone())));
            drop(tx);
            let _ = writer.await;
            info!("{addr} rejected: {reason}");
            return Ok(());
        }
    };
    info!("{addr} connected as #{id} '{nickname}'");
    if mirror::role() == mirror::ACTIVE {
        let _ = tx.send(Arc::new(encode(&ServerMsg::OnBackup)));
    }

    let result: Result<()> = async {
        loop {
            let body = tokio::time::timeout(Duration::from_secs(40), rd.read_frame()).await??;
            traffic::add(&traffic::T.net_in, body.len() + 18);
            let Some(msg) = decode::<ClientMsg>(&body) else {
                continue;
            };
            let (keep, jobs) = {
                let mut st = state.lock().unwrap();
                let keep = st.handle(id, msg);
                (keep, st.take_jobs())
            };
            run_jobs(jobs, state.clone());
            if !keep {
                break;
            }
        }
        Ok(())
    }
    .await;

    {
        let mut st = state.lock().unwrap();
        st.remove_client(id, "disconnected");
    }
    drop(tx);
    writer.abort();
    info!(
        "#{id} left ({})",
        result
            .err()
            .map(|e| e.to_string())
            .unwrap_or_else(|| "ok".into())
    );
    Ok(())
}

/// A light link that only carries friend messages (see `ClientMsg::Messenger`).
#[allow(clippy::too_many_arguments)]
async fn messenger_conn(
    mut rd: SRead,
    mut wr: SWrite,
    addr: SocketAddr,
    state: Shared,
    version: u32,
    identity: String,
    nickname: String,
    server_password: String,
) -> Result<()> {
    let (tx, mut rx) = mpsc::unbounded_channel::<Arc<Vec<u8>>>();
    let writer = tokio::spawn(async move {
        while let Some(frame) = rx.recv().await {
            traffic::add(&traffic::T.net_out, frame.len() + 18);
            if wr.write_frame(&frame).await.is_err() {
                break;
            }
        }
        let _ = wr.shutdown().await;
    });
    let admitted = state.lock().unwrap().admit_messenger(
        version,
        &identity,
        &nickname,
        &server_password,
        tx.clone(),
        addr,
    );
    let id = match admitted {
        Ok(id) => id,
        Err(reason) => {
            let _ = tx.send(Arc::new(encode(&ServerMsg::Disconnect { reason })));
            drop(tx);
            let _ = writer.await;
            return Ok(());
        }
    };
    drop(tx);
    let _ = async {
        loop {
            let body = tokio::time::timeout(Duration::from_secs(40), rd.read_frame()).await??;
            traffic::add(&traffic::T.net_in, body.len() + 18);
            if let Some(msg) = decode::<ClientMsg>(&body) {
                state.lock().unwrap().handle_messenger(id, msg);
            }
        }
        #[allow(unreachable_code)]
        Ok::<(), anyhow::Error>(())
    }
    .await;
    state.lock().unwrap().remove_messenger(id);
    writer.abort();
    Ok(())
}

async fn udp_loop(udp: Arc<UdpSocket>, state: Shared) {
    let mut buf = vec![0u8; 2048];
    let mut out = Vec::with_capacity(2048);
    let mut targets: Vec<SocketAddr> = Vec::with_capacity(64);
    let mut voice_out: Vec<(SocketAddr, Vec<u8>)> = Vec::with_capacity(64);
    loop {
        let (n, from) = match udp.recv_from(&mut buf).await {
            Ok(v) => v,
            Err(e) => {
                // on Windows an ICMP port unreachable shows up as an error; ignore it
                tracing::trace!("udp recv: {e}");
                continue;
            }
        };
        // a backup on standby stays quiet
        if mirror::role() == mirror::STANDBY {
            continue;
        }
        traffic::add(&traffic::T.net_in, n + 28);
        let pkt = &buf[..n];
        if pkt.is_empty() {
            continue;
        }
        targets.clear();
        out.clear();
        match pkt[0] {
            UDP_VOICE_HELLO | UDP_P2P_HELLO | UDP_PING => {
                let Some(token) = get_u64(pkt, 1) else {
                    continue;
                };
                let ok = state.lock().unwrap().udp_hello(pkt[0], token, from);
                if ok {
                    out.push(pkt[0]);
                    targets.push(from);
                }
            }
            UDP_QUERY => {
                let Some(nonce) = get_u32(pkt, 1) else {
                    continue;
                };
                let q = state.lock().unwrap().query();
                out.push(UDP_QUERY);
                out.extend_from_slice(&nonce.to_le_bytes());
                // new apps ask for the current format (a WIRE byte after the nonce)
                if pkt.get(5) == Some(&s2m_proto::WIRE) {
                    out.extend_from_slice(&s2m_proto::wire_bytes(&q));
                } else {
                    out.extend_from_slice(&s2m_proto::legacy_bytes(&q));
                }
                targets.push(from);
            }
            UDP_RELAY => {
                if pkt.len() < 18 || !is_p2p_packet(pkt[9]) {
                    continue;
                }
                let token = get_u64(pkt, 1).unwrap();
                let session = get_u64(pkt, 10).unwrap_or(0);
                if let Some(t) = state.lock().unwrap().relay_target(token, from, session, n) {
                    out.extend_from_slice(&pkt[9..]);
                    targets.push(t);
                }
            }
            UDP_VOICE => {
                // each listener gets its own sealed copy
                state.lock().unwrap().voice_route(pkt, from, &mut voice_out);
                for (t, p) in voice_out.drain(..) {
                    traffic::add(&traffic::T.net_out, p.len() + 28);
                    let _ = udp.send_to(&p, t).await;
                }
            }
            _ => {}
        }
        for t in &targets {
            traffic::add(&traffic::T.net_out, out.len() + 28);
            let _ = udp.send_to(&out, t).await;
        }
    }
}

/// Link previews run outside the lock (network), then report back.
/// Streams a stored file to one client in FILE_CHUNK pieces.
fn send_file(
    tx: &tokio::sync::mpsc::UnboundedSender<Arc<Vec<u8>>>,
    channel: u32,
    file: u64,
    name: &str,
    path: &std::path::Path,
    total: u64,
    stop: &std::sync::atomic::AtomicBool,
) {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return;
    };
    let mut offset = 0u64;
    let mut buf = vec![0u8; FILE_CHUNK];
    // flow control: at most 4 pieces waiting in the connection's queue. A piece the
    // writer has sent is dropped there, so its Arc count falls back to ours alone.
    let mut in_flight: std::collections::VecDeque<Arc<Vec<u8>>> = Default::default();
    loop {
        while in_flight.len() >= 4 {
            if Arc::strong_count(&in_flight[0]) == 1 {
                in_flight.pop_front();
            } else if tx.is_closed() {
                return; // they left
            } else {
                std::thread::sleep(std::time::Duration::from_millis(3));
            }
        }
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            return; // they cancelled
        }
        let n = match f.read(&mut buf) {
            Ok(n) => n,
            Err(_) => return,
        };
        // the server's download limit, shared by every download
        let wait = traffic::DOWN.reserve(n);
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
        traffic::add(&traffic::T.files_out, n);
        if n == 0 && offset > 0 {
            return;
        }
        let frame = Arc::new(encode(&ServerMsg::FileData {
            channel,
            file,
            name: name.to_string(),
            total,
            offset,
            data: buf[..n].to_vec(),
        }));
        if tx.send(frame.clone()).is_err() {
            return;
        }
        in_flight.push_back(frame);
        offset += n as u64;
        if n == 0 || offset >= total {
            return;
        }
    }
}

fn run_jobs(jobs: Vec<state::Job>, state: Shared) {
    for job in jobs {
        if let state::Job::Later { tx, frame, wait } = job {
            tokio::spawn(async move {
                tokio::time::sleep(wait).await;
                let _ = tx.send(frame);
            });
            continue;
        }
        let st = state.clone();
        tokio::task::spawn_blocking(move || match job {
            state::Job::Preview { ref url, .. } => {
                let res = preview::fetch(url);
                st.lock().unwrap().apply_preview(&job, res);
            }
            state::Job::SendFile {
                tx,
                channel,
                file,
                name,
                path,
                total,
                stop,
            } => {
                send_file(&tx, channel, file, &name, &path, total, &stop);
            }
            state::Job::Later { .. } => unreachable!(),
        });
    }
}
