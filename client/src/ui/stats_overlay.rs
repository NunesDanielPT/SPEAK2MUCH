//! The performance overlay: a thin see-through bar (or a small box) over the game
//! with FPS, frame times, CPU, GPU and RAM. Like the overlay of who is talking it's
//! its own click-through window, never injected into the game.

use super::app::*;
use crate::config::StatsCfg;
use crate::stats::Stats;
use eframe::egui::{self, pos2, vec2, Color32, FontId, Rect, Rounding, Stroke};

const LABEL_FPS: Color32 = Color32::from_rgb(120, 220, 120);
const LABEL_CPU: Color32 = Color32::from_rgb(110, 180, 255);
const LABEL_GPU: Color32 = Color32::from_rgb(130, 230, 160);
const LABEL_RAM: Color32 = Color32::from_rgb(210, 150, 255);
const UNIT: Color32 = Color32::from_rgb(200, 200, 200);

/// One piece of the bar: a coloured label, then values with small units.
struct Part {
    label: (&'static str, Color32),
    values: Vec<(String, &'static str)>,
    graph: Option<Vec<f32>>,
}

fn parts(s: &Stats, c: &StatsCfg) -> Vec<Part> {
    let mut v = vec![];
    if c.fps {
        let fps = s
            .fps
            .map(|f| format!("{f:.0}"))
            .unwrap_or_else(|| "—".into());
        let mut values = vec![(fps, "")];
        if let Some(ms) = s.frame_ms {
            values.push((format!("{ms:.1}"), "ms"));
        }
        v.push(Part {
            label: ("FPS", LABEL_FPS),
            values,
            graph: (c.frame_graph && s.frame_graph.len() > 2).then(|| s.frame_graph.clone()),
        });
    }
    if c.cpu {
        let mut values = vec![(format!("{:.0}", s.cpu_pct), "%")];
        if c.cpu_clock && s.cpu_ghz > 0.0 {
            values.push((format!("{:.2}", s.cpu_ghz), "GHz"));
        }
        v.push(Part {
            label: ("CPU", LABEL_CPU),
            values,
            graph: None,
        });
    }
    if c.gpu && (s.gpu_pct.is_some() || s.gpu_temp.is_some() || s.vram_used_gb.is_some()) {
        let mut values = vec![];
        if let Some(p) = s.gpu_pct {
            values.push((format!("{p:.0}"), "%"));
        }
        if c.gpu_temp {
            if let Some(t) = s.gpu_temp {
                values.push((format!("{t:.0}"), "°C"));
            }
        }
        if c.vram {
            if let Some(u) = s.vram_used_gb {
                let total = s
                    .vram_total_gb
                    .map(|t| format!("/{t:.1}"))
                    .unwrap_or_default();
                values.push((format!("{u:.1}{total}"), "GB"));
            }
        }
        v.push(Part {
            label: ("GPU", LABEL_GPU),
            values,
            graph: None,
        });
    }
    if c.ram && s.ram_total_gb > 0.0 {
        v.push(Part {
            label: ("RAM", LABEL_RAM),
            values: vec![(format!("{:.1}/{:.1}", s.ram_used_gb, s.ram_total_gb), "GB")],
            graph: None,
        });
    }
    v
}

/// Width the content needs (for the small box).
pub fn content_width(ctx: &egui::Context, s: &Stats, c: &StatsCfg) -> f32 {
    let k = c.scale.clamp(0.6, 2.0);
    let mut w = 12.0 * k;
    for p in parts(s, c) {
        w += measure(ctx, p.label.0, 13.0 * k, true) + 6.0 * k;
        for (val, unit) in &p.values {
            w += measure(ctx, val, 14.0 * k, true) + measure(ctx, unit, 10.0 * k, false) + 8.0 * k;
        }
        if p.graph.is_some() {
            w += 56.0 * k;
        }
        w += 14.0 * k;
    }
    w
}

fn measure(ctx: &egui::Context, t: &str, size: f32, bold: bool) -> f32 {
    let font = if bold {
        super::markup::bold_font(size)
    } else {
        FontId::proportional(size)
    };
    ctx.fonts(|f| {
        f.layout_no_wrap(t.to_string(), font, Color32::WHITE)
            .size()
            .x
    })
}

pub fn bar_height(c: &StatsCfg) -> f32 {
    24.0 * c.scale.clamp(0.6, 2.0)
}

/// Draws the overlay in `r`.
pub fn draw(p: &egui::Painter, ctx: &egui::Context, s: &Stats, c: &StatsCfg, r: Rect) {
    let k = c.scale.clamp(0.6, 2.0);
    p.rect_filled(
        r,
        Rounding::same(if c.layout == 0 { 0.0 } else { 6.0 * k }),
        Color32::from_black_alpha((c.background.clamp(0.0, 1.0) * 255.0) as u8),
    );
    let parts = parts(s, c);
    let total = content_width(ctx, s, c);
    // the bar is centred on its line, the box starts at its edge
    let mut x = if c.layout == 0 {
        (r.center().x - total / 2.0).max(r.left()) + 6.0 * k
    } else {
        r.left() + 6.0 * k
    };
    let y = r.center().y;
    let shadow = Color32::from_black_alpha(160);
    let text = |p: &egui::Painter, x: f32, t: &str, size: f32, col: Color32, bold: bool| -> f32 {
        let font = if bold {
            super::markup::bold_font(size)
        } else {
            FontId::proportional(size)
        };
        p.text(
            pos2(x + 1.0, y + 1.0),
            egui::Align2::LEFT_CENTER,
            t,
            font.clone(),
            shadow,
        );
        p.text(pos2(x, y), egui::Align2::LEFT_CENTER, t, font, col)
            .width()
    };
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            p.line_segment(
                [
                    pos2(x - 7.0 * k, r.top() + 5.0 * k),
                    pos2(x - 7.0 * k, r.bottom() - 5.0 * k),
                ],
                Stroke::new(1.0_f32, Color32::from_white_alpha(70)),
            );
        }
        x += text(p, x, part.label.0, 13.0 * k, part.label.1, true) + 6.0 * k;
        for (val, unit) in &part.values {
            x += text(p, x, val, 14.0 * k, Color32::WHITE, true);
            x += text(p, x + 1.0, unit, 10.0 * k, UNIT, false) + 8.0 * k;
        }
        if let Some(g) = &part.graph {
            let gr = Rect::from_min_size(
                pos2(x, r.top() + 5.0 * k),
                vec2(48.0 * k, r.height() - 10.0 * k),
            );
            let max = g.iter().cloned().fold(1.0f32, f32::max).max(8.0);
            let pts: Vec<egui::Pos2> = g
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    pos2(
                        gr.left() + gr.width() * i as f32 / (g.len() - 1).max(1) as f32,
                        gr.bottom() - gr.height() * (v / max).min(1.0),
                    )
                })
                .collect();
            p.add(egui::Shape::line(
                pts,
                Stroke::new(1.2_f32, Color32::from_rgb(230, 230, 230)),
            ));
            x += 56.0 * k;
        }
        x += 14.0 * k;
    }
}

impl App {
    /// Keeps the performance overlay window up to date (call every frame).
    pub fn stats_overlay(&mut self, ctx: &egui::Context) {
        let cfg = self.s.stats.clone();
        let preview = self.options == Some(SettingsTab::Overlay);
        let wanted = cfg.enabled || preview;
        if let Some(w) = &self.stats_wanted {
            w.store(wanted, std::sync::atomic::Ordering::Relaxed);
        }
        if !wanted {
            return;
        }
        if self.stats.is_none() {
            let w = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
            self.stats = Some(crate::stats::start(w.clone()));
            self.stats_wanted = Some(w);
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
        if !cfg.enabled {
            return; // Options shows its own preview
        }
        if cfg.only_in_games {
            let now = ctx.input(|i| i.time);
            if now - self.game_front_check > 1.0 {
                self.game_front_check = now;
                self.game_front = crate::os::game_in_front();
            }
            if !self.game_front {
                return;
            }
        }
        let stats = self.stats.clone().unwrap();
        let s = stats.lock().clone();
        let screen = crate::os::primary_screen_points(ctx).unwrap_or_else(|| {
            ctx.input(|i| i.viewport().monitor_size.unwrap_or(vec2(1920.0, 1080.0)))
        });
        let h = bar_height(&cfg);
        let w = if cfg.layout == 0 {
            screen.x
        } else {
            content_width(ctx, &s, &cfg)
        };
        let m = if cfg.layout == 0 { 0.0 } else { 12.0 };
        let x = match cfg.position % 3 {
            0 => m,
            1 => (screen.x - w) / 2.0,
            _ => screen.x - w - m,
        };
        let y = if cfg.position < 3 {
            m
        } else {
            screen.y - h - m
        };
        let builder = egui::ViewportBuilder::default()
            .with_title("SPEAK2MUCH performance")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_mouse_passthrough(true)
            .with_taskbar(false)
            .with_resizable(false)
            .with_active(false)
            .with_position(pos2(x, y))
            .with_inner_size(vec2(w, h));
        let shared = stats.clone();
        ctx.show_viewport_deferred(
            egui::ViewportId::from_hash_of("s2m_stats"),
            builder,
            move |ctx, _| {
                let s = shared.lock().clone();
                egui::CentralPanel::default()
                    .frame(egui::Frame::none().fill(Color32::TRANSPARENT))
                    .show(ctx, |ui| {
                        draw(ui.painter(), ctx, &s, &cfg, ui.max_rect());
                    });
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
            },
        );
    }
}

impl App {
    /// Options → Game overlay: the performance overlay's choices and a live preview.
    pub fn stats_card(&mut self, ui: &mut egui::Ui) {
        use super::theme::{self, *};
        use egui::RichText;
        let a = self.pal.accent;
        theme::card(ui, crate::i18n::t("Performance overlay"), |ui| {
            ui.label(
                RichText::new(crate::i18n::t("FPS, CPU, GPU and RAM in a thin bar over your game, like Steam's or Afterburner's. Not injected into the game: safe with anti-cheats."))
                    .size(11.5)
                    .color(DIM()),
            );
            ui.add_space(6.0);
            let c = &mut self.s.stats;
            theme::setting_row(
                ui,
                crate::i18n::t("Show the performance overlay"),
                "",
                |ui| {
                    theme::toggle(ui, &mut c.enabled, a);
                },
            );
            theme::setting_row(
                ui,
                crate::i18n::t("Only over games"),
                crate::i18n::t("Hidden on the desktop and in other programs"),
                |ui| {
                    theme::toggle(ui, &mut c.only_in_games, a);
                },
            );
            theme::setting_row(ui, crate::i18n::t("Look"), "", |ui| {
                theme::pills(
                    ui,
                    &mut c.layout,
                    &[(0, crate::i18n::t("Bar")), (1, crate::i18n::t("Box"))],
                    a,
                );
            });
            theme::setting_row(ui, crate::i18n::t("Place"), "", |ui| {
                egui::ComboBox::from_id_salt("stats_pos")
                    .selected_text(crate::i18n::t(POSITIONS[c.position as usize % 6]))
                    .show_ui(ui, |ui| {
                        for (i, n) in POSITIONS.iter().enumerate() {
                            ui.selectable_value(&mut c.position, i as u8, crate::i18n::t(n));
                        }
                    });
            });
            theme::setting_row(ui, crate::i18n::t("Size"), "", |ui| {
                ui.add(
                    egui::Slider::new(&mut c.scale, 0.6..=2.0)
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                );
            });
            theme::setting_row(
                ui,
                crate::i18n::t("Background"),
                crate::i18n::t("How see-through it is"),
                |ui| {
                    ui.add(
                        egui::Slider::new(&mut c.background, 0.0..=1.0)
                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                    );
                },
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(crate::i18n::t("SHOW"))
                    .size(11.0)
                    .strong()
                    .color(FAINT()),
            );
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut c.fps, "FPS");
                ui.checkbox(&mut c.frame_graph, crate::i18n::t("Frame times"));
                ui.checkbox(&mut c.cpu, "CPU");
                ui.checkbox(&mut c.cpu_clock, crate::i18n::t("CPU clock"));
                ui.checkbox(&mut c.gpu, "GPU");
                ui.checkbox(&mut c.gpu_temp, crate::i18n::t("GPU temperature"));
                ui.checkbox(&mut c.vram, crate::i18n::t("GPU memory"));
                ui.checkbox(&mut c.ram, "RAM");
            });
        });
        // the preview, over a pretend game, with the real numbers
        let s = self
            .stats
            .as_ref()
            .map(|s| s.lock().clone())
            .unwrap_or_default();
        let cfg = self.s.stats.clone();
        ui.add_space(8.0);
        super::theme::card(ui, crate::i18n::t("Preview"), |ui| {
            let w = ui.available_width();
            let (r, _) =
                ui.allocate_exact_size(vec2(w, w * 9.0 / 16.0 * 0.55), egui::Sense::hover());
            // a pretend game: a dusk sky and a horizon
            let mut m = egui::Mesh::default();
            let top = Color32::from_rgb(40, 22, 60);
            let bottom = Color32::from_rgb(200, 90, 60);
            m.colored_vertex(r.left_top(), top);
            m.colored_vertex(r.right_top(), top);
            m.colored_vertex(r.right_bottom(), bottom);
            m.colored_vertex(r.left_bottom(), bottom);
            m.add_triangle(0, 1, 2);
            m.add_triangle(0, 2, 3);
            ui.painter().add(m);
            ui.painter().rect_filled(
                Rect::from_min_max(pos2(r.left(), r.bottom() - r.height() * 0.3), r.max),
                Rounding::ZERO,
                Color32::from_rgb(30, 24, 28),
            );
            let h = bar_height(&cfg);
            let bw = if cfg.layout == 0 {
                r.width()
            } else {
                content_width(ui.ctx(), &s, &cfg).min(r.width())
            };
            let m = if cfg.layout == 0 { 0.0 } else { 8.0 };
            let x = match cfg.position % 3 {
                0 => r.left() + m,
                1 => r.center().x - bw / 2.0,
                _ => r.right() - bw - m,
            };
            let y = if cfg.position < 3 {
                r.top() + m
            } else {
                r.bottom() - h - m
            };
            let painter = ui.painter().with_clip_rect(r);
            draw(
                &painter,
                ui.ctx(),
                &s,
                &cfg,
                Rect::from_min_size(pos2(x, y), vec2(bw, h)),
            );
            if !s.fps_note.is_empty() && cfg.fps {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(crate::i18n::t_dyn(&s.fps_note))
                        .size(11.5)
                        .color(AMBER()),
                );
            }
        });
    }
}

const POSITIONS: [&str; 6] = [
    "Top left",
    "Top middle",
    "Top right",
    "Bottom left",
    "Bottom middle",
    "Bottom right",
];
