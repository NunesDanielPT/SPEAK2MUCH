//! The bot API: a WebSocket on its own port (`S2M_BOT_PORT`, off by default).
//!
//! A bot connects, sends `{"token": "s2mbot_…"}` and from then on:
//! - receives every server message as JSON (the same messages the app gets);
//! - sends app messages as JSON, e.g. `{"Chat":{"scope":{"Channel":3},"text":"hi","image":null}}`,
//!   limited by the groups the bot has, like a person;
//! - may send **binary** frames: one Opus packet each (48 kHz mono, 20 ms), played
//!   to everyone in the bot's room — that's how music bots talk.

use crate::state::Shared;
use futures_util::{SinkExt, StreamExt};
use s2m_proto::*;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tracing::{info, warn};

pub struct BotCfg {
    pub port: u16,
    pub bind: String,
}

impl BotCfg {
    pub fn from_env() -> Option<Self> {
        let port: u16 = std::env::var("S2M_BOT_PORT").ok()?.trim().parse().ok()?;
        (port > 0).then(|| Self {
            port,
            bind: std::env::var("S2M_BOT_BIND").unwrap_or_else(|_| "0.0.0.0".into()),
        })
    }
}

pub async fn serve(cfg: BotCfg, state: Shared, udp: Arc<UdpSocket>) {
    let l = match TcpListener::bind((cfg.bind.as_str(), cfg.port)).await {
        Ok(l) => l,
        Err(e) => {
            warn!("bot API: can't listen on {}:{}: {e}", cfg.bind, cfg.port);
            return;
        }
    };
    info!("bot API on ws://{}:{}", cfg.bind, cfg.port);
    loop {
        let Ok((sock, addr)) = l.accept().await else {
            continue;
        };
        let lim = crate::LIMITS.get().unwrap();
        if lim.open(addr.ip()).is_err() {
            continue;
        }
        let (st, u) = (state.clone(), udp.clone());
        tokio::spawn(async move {
            if let Err(e) = conn(sock, addr, st, u).await {
                tracing::debug!("bot {addr}: {e}");
            }
            crate::LIMITS.get().unwrap().closed(addr.ip());
        });
    }
}

/// App messages a bot may not send (logins, server-to-server, its own account, lives).
fn allowed(kind: &str) -> bool {
    !(matches!(
        kind,
        "Hello"
            | "Messenger"
            | "UsePrivilegeKey"
            | "ListBots"
            | "CreateBot"
            | "DeleteBot"
            | "ResetBotToken"
            | "Device"
            | "FetchAsset"
    ) || kind.starts_with("Mirror")
        || kind.starts_with("Stream")
        || kind.starts_with("P2p")
        || kind.starts_with("Relay"))
}

/// Server messages bots don't need.
fn skip(m: &ServerMsg) -> bool {
    matches!(m, ServerMsg::VoiceKey { .. } | ServerMsg::Pong { .. })
}

fn err_json(e: &str) -> Message {
    Message::Text(serde_json::json!({ "error": e }).to_string())
}

async fn conn(
    sock: TcpStream,
    addr: SocketAddr,
    state: Shared,
    udp: Arc<UdpSocket>,
) -> anyhow::Result<()> {
    let _ = sock.set_nodelay(true);
    let ws = tokio::time::timeout(
        Duration::from_secs(10),
        tokio_tungstenite::accept_async(sock),
    )
    .await??;
    let (mut sink, mut src) = ws.split();
    // the token first
    let first = tokio::time::timeout(Duration::from_secs(10), src.next()).await?;
    let token = match first {
        Some(Ok(Message::Text(t))) => serde_json::from_str::<serde_json::Value>(&t)
            .ok()
            .and_then(|v| v.get("token").and_then(|t| t.as_str()).map(String::from))
            .unwrap_or_default(),
        _ => String::new(),
    };
    let bot = state.lock().unwrap().bot_for_token(&token);
    let Some(bot) = bot else {
        if crate::LIMITS.get().unwrap().failed(addr.ip()) {
            warn!("{addr}: blocked for 10 minutes after wrong bot tokens");
        }
        tokio::time::sleep(Duration::from_millis(800)).await;
        let _ = sink.send(err_json("Wrong token")).await;
        return Ok(());
    };
    let (tx, mut rx) = mpsc::unbounded_channel::<Arc<Vec<u8>>>();
    let admitted = state.lock().unwrap().admit_bot(bot, tx, addr);
    let id = match admitted {
        Ok(id) => id,
        Err(e) => {
            let _ = sink.send(err_json(&e)).await;
            return Ok(());
        }
    };
    info!("{addr} bot #{bot} connected as #{id}");
    let mut seq: u16 = 0;
    let mut window = (Instant::now(), 0u32);
    let mut out = Vec::new();
    let result: anyhow::Result<()> = async {
        let mut idle = tokio::time::interval(Duration::from_secs(30));
        idle.tick().await; // the first tick is right away
        loop {
            tokio::select! {
                m = rx.recv() => {
                    let Some(frame) = m else { break };
                    let Some(msg) = decode::<ServerMsg>(&frame[4.min(frame.len())..]) else { continue };
                    if skip(&msg) {
                        continue;
                    }
                    let last = matches!(msg, ServerMsg::Disconnect { .. });
                    sink.send(Message::Text(serde_json::to_string(&msg)?)).await?;
                    if last {
                        break;
                    }
                }
                f = src.next() => {
                    let Some(f) = f else { break };
                    match f? {
                        Message::Text(t) => {
                            let v: serde_json::Value = match serde_json::from_str(&t) {
                                Ok(v) => v,
                                Err(e) => { sink.send(err_json(&format!("not JSON: {e}"))).await?; continue; }
                            };
                            let kind = match &v {
                                serde_json::Value::String(s) => s.clone(),
                                serde_json::Value::Object(o) if o.len() == 1 => o.keys().next().cloned().unwrap_or_default(),
                                _ => String::new(),
                            };
                            if !allowed(&kind) {
                                sink.send(err_json(&format!("bots can't send {kind}"))).await?;
                                continue;
                            }
                            let msg: ClientMsg = match serde_json::from_value(v) {
                                Ok(m) => m,
                                Err(e) => { sink.send(err_json(&format!("unknown message: {e}"))).await?; continue; }
                            };
                            let jobs = {
                                let mut st = state.lock().unwrap();
                                let keep = st.handle(id, msg);
                                if !keep { break; }
                                st.take_jobs()
                            };
                            crate::run_jobs(jobs, state.clone());
                        }
                        Message::Binary(opus) => {
                            // at most ~60 packets a second (3 s of sound per second would flood)
                            if window.0.elapsed() >= Duration::from_secs(1) {
                                window = (Instant::now(), 0);
                            }
                            window.1 += 1;
                            if window.1 > 60 {
                                continue;
                            }
                            seq = seq.wrapping_add(1);
                            out.clear();
                            state.lock().unwrap().bot_voice(id, seq, &opus, &mut out);
                            for (a, p) in out.drain(..) {
                                let _ = udp.send_to(&p, a).await;
                            }
                        }
                        Message::Close(_) => break,
                        _ => {}
                    }
                }
                _ = idle.tick() => {
                    sink.send(Message::Ping(vec![])).await?;
                }
            }
        }
        Ok(())
    }
    .await;
    state.lock().unwrap().remove_client(id, "bot disconnected");
    let _ = sink.close().await;
    info!(
        "bot #{bot} left ({})",
        result
            .err()
            .map(|e| e.to_string())
            .unwrap_or_else(|| "closed".into())
    );
    Ok(())
}
