//! Server directory for the home page: public query (no login), ping, and the
//! server's logo / animated banner, downloaded once and cached on disk by hash.

use crate::config::Bookmark;
use crossbeam_channel::{unbounded, Receiver, Sender};
use eframe::egui;
use s2m_proto::*;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const REFRESH: Duration = Duration::from_secs(30);
const BANNER_MAX_W: u32 = 640;
const BANNER_MAX_FRAMES: usize = 150;

pub struct Banner {
    frames: Vec<(egui::TextureHandle, f64)>,
    total: f64,
}

impl Banner {
    /// Frame to show at time `t` (seconds).
    pub fn frame(&self, t: f64) -> &egui::TextureHandle {
        if self.frames.len() == 1 || self.total <= 0.0 {
            return &self.frames[0].0;
        }
        let mut x = t % self.total;
        for (tex, d) in &self.frames {
            if x < *d {
                return tex;
            }
            x -= d;
        }
        &self.frames[0].0
    }
    pub fn animated(&self) -> bool {
        self.frames.len() > 1
    }
}

#[derive(Default)]
pub struct Entry {
    pub info: Option<ServerQuery>,
    pub ping: Option<u32>,
    pub offline: bool,
    pub logo: Option<egui::TextureHandle>,
    pub banner: Option<Banner>,
    last_query: Option<Instant>,
    querying: bool,
    logo_hash: Option<String>,
    banner_hash: Option<String>,
}

enum Msg {
    Info(String, Result<(ServerQuery, u32), String>),
    Image(String, bool, String, Vec<(egui::ColorImage, f64)>),
}

pub struct Directory {
    pub entries: HashMap<String, Entry>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

pub fn key_of(b: &Bookmark) -> String {
    format!("{}:{}", b.host.trim(), b.port)
}

impl Directory {
    pub fn new() -> Self {
        let (tx, rx) = unbounded();
        Self { entries: HashMap::new(), tx, rx }
    }

    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.entries.get(key)
    }

    /// Forces a fresh query next frame (after editing a bookmark).
    pub fn invalidate(&mut self, key: &str) {
        if let Some(e) = self.entries.get_mut(key) {
            e.last_query = None;
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context, bookmarks: &[Bookmark], active: bool) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Info(key, res) => {
                    let e = self.entries.entry(key.clone()).or_default();
                    e.querying = false;
                    match res {
                        Ok((info, ping)) => {
                            e.offline = false;
                            e.ping = Some(ping);
                            let host_port = key.clone();
                            if info.logo != e.logo_hash {
                                e.logo_hash = info.logo.clone();
                                e.logo = None;
                                if let Some(h) = &info.logo {
                                    spawn_image(self.tx.clone(), host_port.clone(), false, h.clone(), ctx.clone());
                                }
                            }
                            if info.banner != e.banner_hash {
                                e.banner_hash = info.banner.clone();
                                e.banner = None;
                                if let Some(h) = &info.banner {
                                    spawn_image(self.tx.clone(), host_port, true, h.clone(), ctx.clone());
                                }
                            }
                            e.info = Some(info);
                        }
                        Err(_) => {
                            e.offline = true;
                            e.ping = None;
                        }
                    }
                }
                Msg::Image(key, is_banner, hash, frames) => {
                    let Some(e) = self.entries.get_mut(&key) else { continue };
                    if frames.is_empty() {
                        continue;
                    }
                    let textures: Vec<(egui::TextureHandle, f64)> = frames
                        .into_iter()
                        .enumerate()
                        .map(|(i, (img, d))| {
                            (ctx.load_texture(format!("{hash}-{i}"), img, egui::TextureOptions::LINEAR), d)
                        })
                        .collect();
                    if is_banner {
                        let total = textures.iter().map(|(_, d)| d).sum();
                        e.banner = Some(Banner { frames: textures, total });
                    } else {
                        e.logo = textures.into_iter().next().map(|(t, _)| t);
                    }
                }
            }
        }
        if !active {
            return;
        }
        for b in bookmarks {
            let key = key_of(b);
            let e = self.entries.entry(key.clone()).or_default();
            let due = e.last_query.map(|t| t.elapsed() > REFRESH).unwrap_or(true);
            if due && !e.querying && !b.host.trim().is_empty() {
                e.querying = true;
                e.last_query = Some(Instant::now());
                let tx = self.tx.clone();
                let (host, port) = (b.host.trim().to_string(), b.port);
                let ctx = ctx.clone();
                std::thread::Builder::new()
                    .name("s2m-query".into())
                    .spawn(move || {
                        let _ = tx.send(Msg::Info(key, query(&host, port)));
                        ctx.request_repaint();
                    })
                    .ok();
            }
        }
    }
}

/// Public UDP query: returns the server info and the round-trip time in ms.
pub fn query(host: &str, port: u16) -> Result<(ServerQuery, u32), String> {
    let addr = (host, port).to_socket_addrs().map_err(|e| e.to_string())?.find(|a| a.is_ipv4()).ok_or("no address")?;
    let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    sock.set_read_timeout(Some(Duration::from_millis(700))).map_err(|e| e.to_string())?;
    let nonce: u32 = rand::random();
    let mut req = vec![UDP_QUERY];
    req.extend_from_slice(&nonce.to_le_bytes());
    let mut buf = vec![0u8; 4096];
    for _ in 0..3 {
        let t0 = Instant::now();
        sock.send_to(&req, addr).map_err(|e| e.to_string())?;
        while let Ok((n, from)) = sock.recv_from(&mut buf) {
            if from == addr && n > 5 && buf[0] == UDP_QUERY && get_u32(&buf, 1) == Some(nonce) {
                let info: ServerQuery = decode(&buf[5..n]).ok_or("bad reply")?;
                return Ok((info, t0.elapsed().as_millis() as u32));
            }
        }
    }
    Err("timeout".into())
}

fn cache_dir() -> PathBuf {
    crate::config::config_dir().join("cache")
}

fn spawn_image(tx: Sender<Msg>, key: String, banner: bool, hash: String, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("s2m-asset".into())
        .spawn(move || {
            let path = cache_dir().join(&hash);
            let bytes = std::fs::read(&path).ok().or_else(|| {
                let (host, port) = key.rsplit_once(':')?;
                let data = fetch_asset(host, port.parse().ok()?, &hash).ok()?;
                let _ = std::fs::create_dir_all(cache_dir());
                let _ = std::fs::write(&path, &data);
                Some(data)
            });
            let frames = bytes.map(|b| decode_image(&b, banner)).unwrap_or_default();
            let _ = tx.send(Msg::Image(key, banner, hash, frames));
            ctx.request_repaint();
        })
        .ok();
}

/// Downloads an asset by hash (pre-login request on the control port).
pub fn fetch_asset(host: &str, port: u16, hash: &str) -> Result<Vec<u8>, String> {
    let addr = (host, port).to_socket_addrs().map_err(|e| e.to_string())?.find(|a| a.is_ipv4()).ok_or("no address")?;
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(4)).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(10))).ok();
    s.write_all(&encode(&ClientMsg::FetchAsset { hash: hash.to_string() })).map_err(|e| e.to_string())?;
    let mut len = [0u8; 4];
    s.read_exact(&mut len).map_err(|e| e.to_string())?;
    let n = u32::from_le_bytes(len) as usize;
    if n > MAX_FRAME {
        return Err("asset too large".into());
    }
    let mut body = vec![0u8; n];
    s.read_exact(&mut body).map_err(|e| e.to_string())?;
    match decode::<ServerMsg>(&body) {
        Some(ServerMsg::Asset { data, .. }) if content_hash(&data) == hash => Ok(data),
        _ => Err("asset missing".into()),
    }
}

/// Decodes PNG/JPEG/GIF/WebP; animated GIF/WebP become several frames (with delays in seconds).
pub fn decode_image(bytes: &[u8], banner: bool) -> Vec<(egui::ColorImage, f64)> {
    use image::AnimationDecoder;
    let max_w = if banner { BANNER_MAX_W } else { 128 };
    let to_color = |img: image::RgbaImage| {
        let img = if img.width() > max_w {
            let h = (img.height() as u64 * max_w as u64 / img.width() as u64).max(1) as u32;
            image::imageops::resize(&img, max_w, h, image::imageops::FilterType::Triangle)
        } else {
            img
        };
        egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
    };
    let cursor = std::io::Cursor::new(bytes);
    let animated: Option<Vec<image::Frame>> = match image::guess_format(bytes) {
        Ok(image::ImageFormat::Gif) if banner => image::codecs::gif::GifDecoder::new(cursor)
            .ok()
            .and_then(|d| d.into_frames().take(BANNER_MAX_FRAMES).collect::<Result<Vec<_>, _>>().ok()),
        Ok(image::ImageFormat::WebP) if banner => image::codecs::webp::WebPDecoder::new(cursor).ok().and_then(|d| {
            if d.has_animation() {
                d.into_frames().take(BANNER_MAX_FRAMES).collect::<Result<Vec<_>, _>>().ok()
            } else {
                None
            }
        }),
        _ => None,
    };
    if let Some(frames) = animated.filter(|f| !f.is_empty()) {
        return frames
            .into_iter()
            .map(|f| {
                let (num, den) = f.delay().numer_denom_ms();
                let secs = (num as f64 / den.max(1) as f64 / 1000.0).max(0.02);
                (to_color(f.into_buffer()), secs)
            })
            .collect();
    }
    match image::load_from_memory(bytes) {
        Ok(img) => vec![(to_color(img.to_rgba8()), 0.0)],
        Err(_) => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decode_static_png() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(800, 200, image::Rgba([10, 20, 30, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let frames = decode_image(&png, true);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].0.size, [640, 160]); // scaled down to the banner width
    }
}
