//! Server directory for the home page: public query (no login), ping, and the
//! server's logo / animated banner, downloaded once and cached on disk by hash.

use crate::config::Bookmark;
use crossbeam_channel::{unbounded, Receiver, Sender};
use eframe::egui;
use s2m_proto::*;
use std::collections::HashMap;

use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const REFRESH: Duration = Duration::from_secs(30);
const BANNER_MAX_W: u32 = 1200;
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
    /// any server image by hash (avatars, room banners, chat pictures, group icons)
    Asset(String, Vec<(egui::ColorImage, f64)>),
}

pub enum Slot {
    Loading,
    Ready(Banner),
    Missing,
}

pub struct Directory {
    pub entries: HashMap<String, Entry>,
    pub assets: HashMap<String, Slot>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

pub fn key_of(b: &Bookmark) -> String {
    format!("{}:{}", b.host.trim(), b.port)
}

impl Directory {
    pub fn new() -> Self {
        let (tx, rx) = unbounded();
        Self {
            entries: HashMap::new(),
            assets: HashMap::new(),
            tx,
            rx,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.entries.get(key)
    }

    /// A server image by content hash: cached on disk, downloaded once, animated if GIF/WebP.
    pub fn image(&mut self, ctx: &egui::Context, server: &str, hash: &str) -> Option<&Banner> {
        if !self.assets.contains_key(hash) {
            self.assets.insert(hash.to_string(), Slot::Loading);
            let (tx, ctx, server, hash) = (
                self.tx.clone(),
                ctx.clone(),
                server.to_string(),
                hash.to_string(),
            );
            std::thread::Builder::new()
                .name("s2m-img".into())
                .spawn(move || {
                    let path = cache_dir().join(&hash);
                    let bytes = std::fs::read(&path)
                        .ok()
                        .filter(|b| content_hash(b) == hash)
                        .or_else(|| {
                            let (host, port) = server.rsplit_once(':')?;
                            let data = fetch_asset(host, port.parse().ok()?, &hash).ok()?;
                            let _ = std::fs::create_dir_all(cache_dir());
                            let _ = std::fs::write(&path, &data);
                            Some(data)
                        });
                    let frames = bytes.map(|b| decode_image(&b, true)).unwrap_or_default();
                    let _ = tx.send(Msg::Asset(hash, frames));
                    ctx.request_repaint();
                })
                .ok();
        }
        match self.assets.get(hash) {
            Some(Slot::Ready(b)) => Some(b),
            _ => None,
        }
    }

    /// Texture of the current frame of an image (None while loading).
    pub fn tex(
        &mut self,
        ctx: &egui::Context,
        server: &str,
        hash: &str,
    ) -> Option<(egui::TextureId, egui::Vec2)> {
        let t = ctx.input(|i| i.time);
        let b = self.image(ctx, server, hash)?;
        let f = b.frame(t);
        if b.animated() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        Some((f.id(), f.size_vec2()))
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
                                    spawn_image(
                                        self.tx.clone(),
                                        host_port.clone(),
                                        false,
                                        h.clone(),
                                        ctx.clone(),
                                    );
                                }
                            }
                            if info.banner != e.banner_hash {
                                e.banner_hash = info.banner.clone();
                                e.banner = None;
                                if let Some(h) = &info.banner {
                                    spawn_image(
                                        self.tx.clone(),
                                        host_port,
                                        true,
                                        h.clone(),
                                        ctx.clone(),
                                    );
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
                Msg::Asset(hash, frames) => {
                    if frames.is_empty() {
                        self.assets.insert(hash, Slot::Missing);
                        continue;
                    }
                    let textures: Vec<(egui::TextureHandle, f64)> = frames
                        .into_iter()
                        .enumerate()
                        .map(|(i, (img, d))| {
                            (
                                ctx.load_texture(
                                    format!("a{hash}-{i}"),
                                    img,
                                    egui::TextureOptions::LINEAR,
                                ),
                                d,
                            )
                        })
                        .collect();
                    let total = textures.iter().map(|(_, d)| d).sum();
                    self.assets.insert(
                        hash,
                        Slot::Ready(Banner {
                            frames: textures,
                            total,
                        }),
                    );
                }
                Msg::Image(key, is_banner, hash, frames) => {
                    let Some(e) = self.entries.get_mut(&key) else {
                        continue;
                    };
                    if frames.is_empty() {
                        continue;
                    }
                    let textures: Vec<(egui::TextureHandle, f64)> = frames
                        .into_iter()
                        .enumerate()
                        .map(|(i, (img, d))| {
                            (
                                ctx.load_texture(
                                    format!("{hash}-{i}"),
                                    img,
                                    egui::TextureOptions::LINEAR,
                                ),
                                d,
                            )
                        })
                        .collect();
                    if is_banner {
                        let total = textures.iter().map(|(_, d)| d).sum();
                        e.banner = Some(Banner {
                            frames: textures,
                            total,
                        });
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
    let addr = (host, port)
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .find(|a| a.is_ipv4())
        .ok_or("no address")?;
    let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    sock.set_read_timeout(Some(Duration::from_millis(700)))
        .map_err(|e| e.to_string())?;
    let nonce: u32 = rand::random();
    let mut req = vec![UDP_QUERY];
    req.extend_from_slice(&nonce.to_le_bytes());
    // ask for the current format (older servers ignore this and answer in theirs)
    req.push(WIRE);
    let mut buf = vec![0u8; 4096];
    for _ in 0..3 {
        let t0 = Instant::now();
        sock.send_to(&req, addr).map_err(|e| e.to_string())?;
        while let Ok((n, from)) = sock.recv_from(&mut buf) {
            if from == addr && n > 5 && buf[0] == UDP_QUERY && get_u32(&buf, 1) == Some(nonce) {
                let info = ServerQuery::decode_any(&buf[5..n]).ok_or("bad reply")?;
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
    let addrs: Vec<_> = (host, port)
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .filter(|a| a.is_ipv4())
        .collect();
    let mut last = String::from("no address");
    // a name may lead to a main server and its backup: whichever is serving answers
    for addr in addrs {
        let s = match TcpStream::connect_timeout(&addr, Duration::from_secs(4)) {
            Ok(s) => s,
            Err(e) => {
                last = e.to_string();
                continue;
            }
        };
        s.set_read_timeout(Some(Duration::from_secs(10))).ok();
        let (mut ch, _) = match s2m_proto::secure::SyncChannel::client(s) {
            Ok(v) => v,
            Err(e) => {
                last = e.to_string();
                continue;
            }
        };
        // asked in the old format, which every server reads (and answers in kind)
        if let Err(e) = ch.write_frame(&encode_legacy(&ClientMsg::FetchAsset {
            hash: hash.to_string(),
        })) {
            last = e.to_string();
            continue;
        }
        let body = match ch.read_frame() {
            Ok(b) => b,
            Err(e) => {
                last = e.to_string();
                continue;
            }
        };
        match decode::<ServerMsg>(&body) {
            Some(ServerMsg::Asset { data, .. }) if content_hash(&data) == hash => return Ok(data),
            Some(ServerMsg::Standby) => continue,
            _ => return Err("asset missing".into()),
        }
    }
    Err(last)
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
        egui::ColorImage::from_rgba_unmultiplied(
            [img.width() as usize, img.height() as usize],
            img.as_raw(),
        )
    };
    let cursor = std::io::Cursor::new(bytes);
    let animated: Option<Vec<image::Frame>> = match image::guess_format(bytes) {
        Ok(image::ImageFormat::Gif) if banner => image::codecs::gif::GifDecoder::new(cursor)
            .ok()
            .and_then(|d| {
                d.into_frames()
                    .take(BANNER_MAX_FRAMES)
                    .collect::<Result<Vec<_>, _>>()
                    .ok()
            }),
        Ok(image::ImageFormat::WebP) if banner => image::codecs::webp::WebPDecoder::new(cursor)
            .ok()
            .and_then(|d| {
                if d.has_animation() {
                    d.into_frames()
                        .take(BANNER_MAX_FRAMES)
                        .collect::<Result<Vec<_>, _>>()
                        .ok()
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
        image::RgbaImage::from_pixel(1600, 400, image::Rgba([10, 20, 30, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let frames = decode_image(&png, true);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].0.size, [1200, 300]); // scaled down to the banner width
    }
}

// ---------------------------------------------------------------- local images

/// Opens the system file dialog. Err("") = cancelled.
pub fn pick_file() -> Result<PathBuf, String> {
    // test hook: lets automated UI tests pick a file without a dialog
    if let Ok(p) = std::env::var("S2M_PICK_FILE") {
        return Ok(PathBuf::from(p));
    }
    #[cfg(windows)]
    {
        rfd::FileDialog::new()
            .add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"])
            .pick_file()
            .ok_or_else(String::new)
    }
    #[cfg(not(windows))]
    {
        let out = std::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--file-filter=Images | *.png *.jpg *.jpeg *.gif *.webp",
            ])
            .output()
            .map_err(|_| "No file dialog available".to_string())?;
        let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if p.is_empty() {
            Err(String::new())
        } else {
            Ok(PathBuf::from(p))
        }
    }
}

// ---------------------------------------------------------------- shared files

/// Opens the system dialog to pick one or more files of any type. Err("") = cancelled.
pub fn pick_any_files() -> Result<Vec<PathBuf>, String> {
    // test hook: "a.txt|b.zip"
    if let Ok(p) = std::env::var("S2M_PICK_FILES") {
        return Ok(p
            .split('|')
            .filter(|x| !x.is_empty())
            .map(PathBuf::from)
            .collect());
    }
    #[cfg(windows)]
    {
        rfd::FileDialog::new()
            .pick_files()
            .filter(|v| !v.is_empty())
            .ok_or_else(String::new)
    }
    #[cfg(not(windows))]
    {
        let out = std::process::Command::new("zenity")
            .args(["--file-selection", "--multiple", "--separator=|"])
            .output()
            .map_err(|_| "No file dialog available".to_string())?;
        let v: Vec<PathBuf> = String::from_utf8_lossy(&out.stdout)
            .trim()
            .split('|')
            .filter(|x| !x.is_empty())
            .map(PathBuf::from)
            .collect();
        if v.is_empty() {
            Err(String::new())
        } else {
            Ok(v)
        }
    }
}

/// Where downloads from file rooms go: the user's Downloads folder.
pub fn downloads_dir() -> PathBuf {
    if let Ok(p) = std::env::var("S2M_DOWNLOADS") {
        return PathBuf::from(p);
    }
    directories::UserDirs::new()
        .and_then(|u| {
            u.download_dir()
                .map(|d| d.to_path_buf())
                .or_else(|| Some(u.home_dir().to_path_buf()))
        })
        .unwrap_or_else(|| PathBuf::from("."))
}

/// `dir/name`, or `dir/name (2).ext` when that already exists.
pub fn free_path(dir: &std::path::Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.to_string(), String::new()),
    };
    (2..10_000)
        .map(|i| dir.join(format!("{stem} ({i}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// Shows a file in the system file manager.
pub fn show_in_folder(path: &std::path::Path) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn();
    }
    #[cfg(not(windows))]
    {
        if let Some(dir) = path.parent() {
            let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
        }
    }
}

/// "1.4 MB"
pub fn human_size(b: u64) -> String {
    let f = b as f64;
    if b < 1024 {
        format!("{b} B")
    } else if f < 1024.0 * 1024.0 {
        format!("{:.0} KB", f / 1024.0)
    } else if f < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", f / 1024.0 / 1024.0)
    } else {
        format!("{:.2} GB", f / 1024.0 / 1024.0 / 1024.0)
    }
}

fn encode_png(img: &image::RgbaImage) -> Vec<u8> {
    let mut out = vec![];
    let _ = img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png);
    out
}

fn encode_jpeg(img: &image::DynamicImage, quality: u8) -> Vec<u8> {
    let mut out = vec![];
    let rgb = img.to_rgb8();
    let _ =
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality).encode_image(&rgb);
    out
}

fn square(img: &image::DynamicImage, size: u32) -> image::RgbaImage {
    let s = img.width().min(img.height());
    let x = (img.width() - s) / 2;
    let y = (img.height() - s) / 2;
    image::imageops::resize(
        &img.crop_imm(x, y, s, s).to_rgba8(),
        size,
        size,
        image::imageops::FilterType::Lanczos3,
    )
}

/// Shrinks a picked image to what the server accepts for `purpose`.
/// Animated GIF/WebP banners are kept as they are when they fit.
pub fn prepare_image(bytes: &[u8], purpose: AssetPurpose) -> Result<Vec<u8>, String> {
    let max = purpose.max_bytes();
    let animated = matches!(image_mime(bytes), Some("image/gif") | Some("image/webp"));
    if animated
        && bytes.len() <= max
        && matches!(
            purpose,
            AssetPurpose::ServerBanner | AssetPurpose::RoomBanner | AssetPurpose::ChatImage
        )
    {
        return Ok(bytes.to_vec());
    }
    let img = image::load_from_memory(bytes)
        .map_err(|_| "This file is not an image SPEAK2MUCH can read".to_string())?;
    let out = match purpose {
        AssetPurpose::Avatar => encode_png(&square(&img, 128)),
        AssetPurpose::ServerLogo => encode_png(&square(&img, 256)),
        AssetPurpose::GroupIcon => encode_png(&square(&img, 32)),
        AssetPurpose::ServerBanner | AssetPurpose::RoomBanner => {
            let img = if img.width() > 1500 {
                img.resize(1500, 750, image::imageops::FilterType::Lanczos3)
            } else {
                img
            };
            encode_jpeg(&img, 85)
        }
        AssetPurpose::ChatImage => {
            let img = if img.width() > 1280 || img.height() > 1280 {
                img.resize(1280, 1280, image::imageops::FilterType::Lanczos3)
            } else {
                img
            };
            encode_jpeg(&img, 85)
        }
    };
    if out.len() > max {
        return Err("The image is still too large after shrinking it".into());
    }
    Ok(out)
}

fn avatar_path() -> PathBuf {
    crate::config::profile_dir().join("avatar.png")
}

pub fn save_avatar(png: &[u8]) {
    let _ = std::fs::create_dir_all(crate::config::profile_dir());
    let _ = std::fs::write(avatar_path(), png);
}

pub fn load_avatar() -> Option<Vec<u8>> {
    std::fs::read(avatar_path()).ok().filter(|b| !b.is_empty())
}

pub fn remove_avatar() {
    let _ = std::fs::remove_file(avatar_path());
}
