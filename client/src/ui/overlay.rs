//! In-game overlay: a small see-through window, always on top, that the mouse
//! goes through. It shows who is in your voice room and who is talking.
//! It is a normal window over the game (no hooking into the game), so it is safe
//! with anti-cheats; it shows over games in windowed or borderless full screen.

use super::app::*;
use super::icons::{self, Icon};
use crate::audio::AudioShared;
use crate::config::OverlayCfg;
use eframe::egui::{self, pos2, vec2, Color32, Rect, Rounding, Stroke, Vec2};
use parking_lot::Mutex;
use s2m_proto::ClientInfo;
use std::sync::Arc;

#[derive(Clone, Default)]
pub struct OvPerson {
    pub id: u32,
    pub name: String,
    pub me: bool,
    pub muted: bool,
    pub deaf: bool,
    pub color: Option<Color32>,
    pub avatar: Option<egui::TextureId>,
    pub initials: String,
    pub bg: Color32,
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum OverlayStatus {
    #[default]
    Off,
    NoServer,
    NoGame,
    Shown,
}

#[derive(Clone, Default)]
pub struct OverlayData {
    pub room: String,
    pub people: Vec<OvPerson>,
    pub cfg: OverlayCfg,
    pub accent: Color32,
    pub my_muted: bool,
    /// not now (no game in front): the window stays, empty and see-through
    pub hidden: bool,
    /// drawn in the real overlay window, where black is see-through and nothing is
    /// half see-through (Windows colour key): the background is a fine dot pattern
    pub keyed: bool,
}

/// Row height and width at scale 1.
const ROW: f32 = 26.0;
const WIDTH: f32 = 210.0;

/// Size of the overlay window for `n` rows.
pub fn size(cfg: &OverlayCfg, n: usize) -> egui::Vec2 {
    let s = cfg.scale.clamp(0.6, 2.0);
    let head = if cfg.show_room { 22.0 } else { 0.0 };
    vec2(WIDTH * s, (head + ROW * n.max(1) as f32 + 12.0) * s)
}

/// Draws the overlay's content (also used for the preview in Options).
pub fn draw(ui: &mut egui::Ui, d: &OverlayData, audio: &AudioShared, my_talking: bool, area: Rect) {
    let s = d.cfg.scale.clamp(0.6, 2.0);
    let p = ui.painter_at(area);
    let talking = |o: &OvPerson| {
        !o.muted
            && if o.me {
                my_talking
            } else {
                audio.is_talking(o.id)
            }
    };
    let shown: Vec<&OvPerson> = d
        .people
        .iter()
        .filter(|o| !d.cfg.only_talking || talking(o))
        .collect();
    if shown.is_empty() && d.cfg.only_talking {
        return;
    }
    if d.keyed {
        keyed_background(ui, &p, area, 8.0 * s, d.cfg.opacity);
    } else {
        let a = (d.cfg.opacity.clamp(0.0, 1.0) * 255.0) as u8;
        p.rect_filled(
            area,
            Rounding::same(8.0 * s),
            Color32::from_rgba_unmultiplied(14, 14, 16, a),
        );
    }
    // over the game without a box the names need a shadow to read
    let shadow = d.keyed && d.cfg.opacity < 0.6;
    let text = |pos: egui::Pos2, align: egui::Align2, t: &str, font: egui::FontId, col: Color32| {
        if shadow {
            for (dx, dy) in [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
                // never pure black: that is the see-through colour
                p.text(
                    pos + vec2(dx, dy),
                    align,
                    t,
                    font.clone(),
                    Color32::from_rgb(8, 8, 10),
                );
            }
        }
        p.text(pos, align, t, font, col)
    };
    let mut y = area.top() + 6.0 * s;
    let x = area.left() + 8.0 * s;
    if d.cfg.show_room {
        text(
            pos2(x, y + 8.0 * s),
            egui::Align2::LEFT_CENTER,
            &d.room,
            egui::FontId::proportional(11.0 * s),
            Color32::from_gray(170),
        );
        y += 22.0 * s;
    }
    for o in shown {
        let c = pos2(x + 10.0 * s, y + ROW * s / 2.0);
        let r = 9.5 * s;
        let speaking = talking(o);
        if speaking {
            p.circle_filled(c, r + 4.0 * s, d.accent.linear_multiply(0.35));
            p.circle_stroke(c, r + 1.8 * s, Stroke::new(2.2 * s, d.accent));
        }
        match o.avatar {
            Some(t) => super::main_view::paint_round_image(
                &p,
                Rect::from_center_size(c, vec2(r * 2.0, r * 2.0)),
                t,
            ),
            None => {
                p.circle_filled(c, r, o.bg);
                p.text(
                    c,
                    egui::Align2::CENTER_CENTER,
                    &o.initials,
                    egui::FontId::proportional(8.5 * s),
                    Color32::WHITE,
                );
            }
        }
        let name_col = if speaking {
            Color32::WHITE
        } else {
            o.color.unwrap_or(Color32::from_gray(205))
        };
        let tw = text(
            pos2(c.x + r + 8.0 * s, c.y),
            egui::Align2::LEFT_CENTER,
            &o.name,
            egui::FontId::proportional(13.0 * s),
            if speaking {
                name_col
            } else {
                name_col.linear_multiply(0.85)
            },
        )
        .width();
        let ix = c.x + r + 12.0 * s + tw;
        if o.deaf || o.muted {
            icons::paint(
                &p,
                Rect::from_center_size(pos2(ix + 6.0 * s, c.y), vec2(12.0 * s, 12.0 * s)),
                if o.deaf {
                    Icon::SpeakerOff
                } else {
                    Icon::MicOff
                },
                Color32::from_rgb(240, 120, 120),
            );
        }
        y += ROW * s;
    }
}

/// The background in the real overlay: Windows shows black as see-through and can't
/// do half see-through pixels there, so "how transparent" is a fine dot pattern
/// (dark dots among see-through ones), like a screen door. Cached as a texture.
fn keyed_background(ui: &egui::Ui, p: &egui::Painter, area: Rect, round: f32, opacity: f32) {
    let o = opacity.clamp(0.0, 1.0);
    if o < 0.04 {
        return;
    }
    let ppp = ui.ctx().pixels_per_point();
    let (w, h) = (
        (area.width() * ppp).round() as usize,
        (area.height() * ppp).round() as usize,
    );
    if w == 0 || h == 0 {
        return;
    }
    let level = (o * 16.0).round() as usize; // 0..=16 dots of every 16
    let key = (w, h, level, (round * ppp) as usize);
    let id = egui::Id::new("s2m-overlay-dither");
    let cached: Option<((usize, usize, usize, usize), egui::TextureHandle)> =
        ui.ctx().data(|d| d.get_temp(id));
    let tex = match cached {
        Some((k, t)) if k == key => t,
        _ => {
            const BAYER: [[usize; 4]; 4] =
                [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
            let r = round * ppp;
            let fill = Color32::from_rgb(14, 14, 16);
            let mut px = vec![Color32::BLACK; w * h];
            for yy in 0..h {
                for xx in 0..w {
                    // rounded corners stay see-through
                    let (fx, fy) = (xx as f32 + 0.5, yy as f32 + 0.5);
                    let cx = fx.clamp(r, w as f32 - r);
                    let cy = fy.clamp(r, h as f32 - r);
                    if (fx - cx).powi(2) + (fy - cy).powi(2) > r * r {
                        continue;
                    }
                    if BAYER[yy % 4][xx % 4] < level {
                        px[yy * w + xx] = fill;
                    }
                }
            }
            let img = egui::ColorImage {
                size: [w, h],
                pixels: px,
            };
            let t = ui
                .ctx()
                .load_texture("overlay-dither", img, egui::TextureOptions::NEAREST);
            ui.ctx().data_mut(|d| d.insert_temp(id, (key, t.clone())));
            t
        }
    };
    p.image(
        tex.id(),
        area,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

impl App {
    /// Keeps the overlay window up to date (call every frame).
    pub fn overlay(&mut self, ctx: &egui::Context) {
        let cfg = self.s.overlay.clone();
        if !cfg.enabled || self.overlay_hidden {
            self.overlay_status = OverlayStatus::Off;
            return;
        }
        if self.sess.is_none() {
            self.overlay_status = OverlayStatus::NoServer;
            return;
        }
        // only over games (Options has its own preview: the real overlay never
        // shows on the desktop). Hiding keeps the window and draws nothing: closing
        // and opening it again is what made it get lost behind games.
        let hidden = cfg.only_in_games && !self.game_showing(ctx);
        self.overlay_status = if hidden {
            OverlayStatus::NoGame
        } else {
            OverlayStatus::Shown
        };
        let s = self.sess.as_ref().unwrap();
        let my = s.my_channel();
        let room = s
            .channels
            .get(&my)
            .map(|c| c.shown().to_string())
            .unwrap_or_default();
        let mut people: Vec<ClientInfo> = s
            .clients
            .values()
            .filter(|c| c.channel_id == my)
            .cloned()
            .collect();
        people.sort_by_key(|c| c.nickname.to_lowercase());
        let my_id = s.my_id;
        let colors: Vec<Option<Color32>> = people
            .iter()
            .map(|u| {
                s.groups
                    .iter()
                    .filter(|g| u.groups.contains(&g.id))
                    .find_map(|g| g.color)
                    .map(|c| Color32::from_rgb(c[0], c[1], c[2]))
            })
            .collect();
        let mut list = vec![];
        for (u, col) in people.iter().zip(colors) {
            let avatar = self.avatar_tex(ctx, u);
            list.push(OvPerson {
                id: u.id,
                name: u.nickname.clone(),
                me: u.id == my_id,
                muted: u.input_muted || (u.id == my_id && self.mic_muted),
                deaf: u.output_muted,
                color: col,
                avatar,
                initials: super::theme::initials(&u.nickname),
                bg: super::theme::hash_color(&u.identity),
            });
        }
        let n = list.len();
        let data = OverlayData {
            room,
            people: list,
            cfg: cfg.clone(),
            accent: self.pal.accent,
            my_muted: self.mic_muted,
            hidden,
            keyed: cfg!(windows),
        };
        *self.overlay_data.lock() = data;

        // where: a corner of the main screen
        let screen = crate::os::primary_screen_points(ctx).unwrap_or_else(|| {
            ctx.input(|i| i.viewport().monitor_size.unwrap_or(vec2(1920.0, 1080.0)))
        });
        // while hidden it keeps its size (no resizing back and forth)
        let sz = if hidden && self.overlay_size != Vec2::ZERO {
            self.overlay_size
        } else {
            size(&cfg, if cfg.only_talking { n.min(6) } else { n })
        };
        self.overlay_size = sz;
        let m = cfg.margin;
        let pos = match cfg.corner {
            1 => pos2(screen.x - sz.x - m, m),
            2 => pos2(m, screen.y - sz.y - m),
            3 => pos2(screen.x - sz.x - m, screen.y - sz.y - m),
            _ => pos2(m, m),
        };
        let builder = egui::ViewportBuilder::default()
            .with_title("SPEAK2MUCH overlay")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_mouse_passthrough(true)
            .with_taskbar(false)
            .with_resizable(false)
            .with_active(false)
            .with_position(pos)
            .with_inner_size(sz);
        let shared = self.overlay_data.clone();
        let audio = self.audio.shared.clone();
        ctx.show_viewport_deferred(
            egui::ViewportId::from_hash_of("s2m_overlay"),
            builder,
            move |ctx, _class| {
                let d = shared.lock().clone();
                let my_talking = audio
                    .self_talking
                    .load(std::sync::atomic::Ordering::Relaxed)
                    && !d.my_muted;
                egui::CentralPanel::default()
                    .frame(egui::Frame::none().fill(Color32::TRANSPARENT))
                    .show(ctx, |ui| {
                        if d.hidden {
                            return;
                        }
                        let area = ui.max_rect();
                        draw(ui, &d, &audio, my_talking, area);
                    });
                // talking changes all the time: keep drawing, gently
                ctx.request_repaint_after(std::time::Duration::from_millis(70));
            },
        );
        self.keep_overlays(ctx);
    }

    /// Why the overlay shows or not, for the line in Options.
    pub fn overlay_status_text(&self) -> String {
        let t = crate::i18n::t;
        match self.overlay_status {
            OverlayStatus::Off => t("Off").into(),
            OverlayStatus::NoServer => t("Waiting: not connected to a server").into(),
            OverlayStatus::NoGame => format!(
                "{} ({}: {})",
                t("Waiting for a game in front"),
                t("in front now"),
                if self.front_name.is_empty() {
                    "—"
                } else {
                    self.front_name.as_str()
                }
            ),
            OverlayStatus::Shown => format!(
                "{} ({})",
                t("Showing"),
                if self.front_name.is_empty() {
                    "—"
                } else {
                    self.front_name.as_str()
                }
            ),
        }
    }

    /// Is a game in front? Looked at once a second; once seen, the overlays stay for
    /// a few seconds (a notification or a loading screen doesn't make them blink).
    pub fn game_showing(&mut self, ctx: &egui::Context) -> bool {
        let now = ctx.input(|i| i.time);
        if now - self.game_front_check > 1.0 {
            self.game_front_check = now;
            if crate::os::game_in_front() {
                self.game_seen_at = now;
            }
            self.front_name = crate::os::front_window_name();
            // exclusive full screen: nothing can show over the game; say so once
            let exclusive = crate::os::exclusive_fullscreen();
            if exclusive && !self.exclusive_seen {
                let when = chrono::Local::now().format("%H:%M:%S");
                self.overlay_log.push_front(format!(
                    "{when}  ⚠ {}  ·  {}",
                    crate::i18n::t("exclusive full screen: overlays can't show"),
                    self.front_name
                ));
                self.overlay_log.truncate(6);
                if !self.exclusive_warned {
                    self.exclusive_warned = true;
                    self.toast(
                        crate::i18n::t("The game is in exclusive full screen, so the overlay can't show over it. In the game's video settings choose \"Fullscreen windowed\" (or borderless)."),
                        super::app::ToastKind::Info,
                    );
                }
            }
            self.exclusive_seen = exclusive;
            let showing = now - self.game_seen_at < 5.0;
            if showing != self.game_front {
                // a short history for Options: what was in front when it changed
                let when = chrono::Local::now().format("%H:%M:%S");
                let what = if self.front_name.is_empty() {
                    "—".to_string()
                } else {
                    self.front_name.clone()
                };
                let line = if showing {
                    format!("{when}  ▶ {}  ·  {what}", crate::i18n::t("shown"))
                } else {
                    format!(
                        "{when}  ■ {}  ·  {}: {what}",
                        crate::i18n::t("hidden"),
                        crate::i18n::t("in front")
                    )
                };
                self.overlay_log.push_front(line);
                self.overlay_log.truncate(6);
            }
            self.game_front = showing;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(1000));
        self.game_front
    }

    /// About once a second: both overlay windows visible, on top, at their opacity.
    pub fn keep_overlays(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        if now - self.overlay_kept < 1.0 {
            return;
        }
        self.overlay_kept = now;
        if self.s.overlay.enabled {
            // the text always at full strength: "Background" only changes the box
            crate::os::keep_overlay("SPEAK2MUCH overlay", 1.0);
        }
        if self.s.stats.enabled {
            crate::os::keep_overlay("SPEAK2MUCH performance", 1.0);
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(1000));
    }
}

pub type SharedOverlay = Arc<Mutex<OverlayData>>;
