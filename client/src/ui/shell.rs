//! Shared pieces for the big settings windows (server, room): a dimmed
//! backdrop, a panel with a section list on the left, and image pickers.
#![allow(deprecated)]

use super::app::*;
use super::icons::{self, Icon};
use super::theme::*;
use eframe::egui::{
    self, pos2, vec2, Align, Color32, Layout, Rect, RichText, Rounding, Sense, Stroke,
};
use s2m_proto::AssetPurpose;

pub struct ShellOut {
    /// backdrop click, close button or Esc
    pub close: bool,
}

/// Draws the window frame. `nav` = (value, icon, label); `body` fills the right side.
pub fn shell<T: PartialEq + Copy>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    subtitle: &str,
    nav: &[(T, Icon, &str)],
    current: &mut T,
    body: impl FnOnce(&mut egui::Ui, T),
) -> ShellOut {
    let mut close = false;
    let screen = ctx.screen_rect();
    if crate::mobile() || screen.width() < 700.0 {
        return shell_narrow(ctx, id, title, nav, current, body);
    }
    egui::Area::new(egui::Id::new((id, "dim")))
        .order(egui::Order::Middle)
        .fixed_pos(ctx.screen_rect().min)
        .show(ctx, |ui| {
            if ui.allocate_rect(screen, Sense::click()).clicked() {
                close = true;
            }
            ui.painter()
                .rect_filled(screen, Rounding::ZERO, Color32::from_black_alpha(130));
        });
    let size = vec2(
        (screen.width() - 60.0).clamp(620.0, 980.0),
        (screen.height() - 60.0).clamp(440.0, 720.0),
    );
    // Middle (above the dimmed backdrop, which is created first) so that menus and
    // pop-ups opened inside, which live in Foreground, always show on top
    egui::Area::new(egui::Id::new(id))
        .order(egui::Order::Middle)
        .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let p = ui.painter();
            p.rect(
                rect,
                Rounding::same(6.0),
                PANEL_SOLID(),
                Stroke::new(1.0_f32, LINE()),
            );
            // left column
            let nav_w = 210.0;
            let nav_r = Rect::from_min_size(rect.min, vec2(nav_w, rect.height()));
            p.rect_filled(
                nav_r,
                Rounding {
                    nw: 6.0,
                    sw: 6.0,
                    ne: 0.0,
                    se: 0.0,
                },
                CARD(),
            );
            p.vline(nav_r.right(), rect.y_range(), Stroke::new(1.0_f32, LINE()));
            let mut nav_ui = ui.child_ui(
                nav_r.shrink2(vec2(10.0, 16.0)),
                Layout::top_down(Align::Min),
                None,
            );
            nav_ui.label(RichText::new(title).size(15.0).strong().color(TEXT()));
            if !subtitle.is_empty() {
                nav_ui.label(RichText::new(subtitle).size(11.5).color(DIM()));
            }
            nav_ui.add_space(14.0);
            for (val, ic, label) in nav {
                let sel = *current == *val;
                let (r, resp) =
                    nav_ui.allocate_exact_size(vec2(nav_w - 20.0, 32.0), Sense::click());
                let pp = nav_ui.painter();
                if sel {
                    pp.rect_filled(r, Rounding::same(3.0), ACCENT_BG());
                    pp.rect_filled(
                        Rect::from_min_size(r.min, vec2(2.0, r.height())),
                        Rounding::ZERO,
                        ACCENT(),
                    );
                } else if resp.hovered() {
                    pp.rect_filled(r, Rounding::same(3.0), CARD_HI());
                }
                let col = if sel { ACCENT() } else { DIM() };
                icons::paint(
                    pp,
                    Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), vec2(15.0, 15.0)),
                    *ic,
                    col,
                );
                pp.text(
                    pos2(r.left() + 34.0, r.center().y),
                    egui::Align2::LEFT_CENTER,
                    *label,
                    egui::FontId::proportional(13.5),
                    if sel { TEXT() } else { DIM() },
                );
                if resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    *current = *val;
                }
            }
            // close button
            let cb = Rect::from_min_size(
                pos2(rect.right() - 40.0, rect.top() + 10.0),
                vec2(28.0, 28.0),
            );
            let cr = ui.interact(cb, egui::Id::new((id, "close")), Sense::click());
            if cr.hovered() {
                ui.painter().rect_filled(cb, Rounding::same(4.0), CARD_HI());
            }
            icons::paint(ui.painter(), cb.shrink(7.0), Icon::Close, DIM());
            if cr.clicked() {
                close = true;
            }
            // body
            let body_r = Rect::from_min_max(
                pos2(nav_r.right() + 24.0, rect.top() + 20.0),
                pos2(rect.right() - 50.0, rect.bottom() - 16.0),
            );
            let mut b = ui.child_ui(body_r, Layout::top_down(Align::Min), None);
            let cur = *current;
            body(&mut b, cur);
        });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close = true;
    }
    ShellOut { close }
}

/// Phones: the whole screen; the sections as a row of tabs you can swipe.
fn shell_narrow<T: PartialEq + Copy>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    nav: &[(T, Icon, &str)],
    current: &mut T,
    body: impl FnOnce(&mut egui::Ui, T),
) -> ShellOut {
    let mut close = false;
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new(id))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::hover());
            ui.painter()
                .rect_filled(rect, Rounding::ZERO, PANEL_SOLID());
            let mut c = ui.child_ui(
                rect.shrink2(vec2(12.0, 8.0)),
                Layout::top_down(Align::Min),
                None,
            );
            c.horizontal(|ui| {
                if ui
                    .add(egui::Button::new(RichText::new("‹").size(22.0)).frame(false))
                    .clicked()
                {
                    close = true;
                }
                ui.label(RichText::new(title).size(17.0).strong().color(TEXT()));
            });
            egui::ScrollArea::horizontal()
                .id_salt((id, "tabs"))
                .show(&mut c, |ui| {
                    ui.horizontal(|ui| {
                        for (val, ic, label) in nav {
                            let sel = *current == *val;
                            let text = RichText::new(*label).size(14.0).color(if sel {
                                Color32::WHITE
                            } else {
                                TEXT()
                            });
                            let _ = ic;
                            let b = egui::Button::new(text)
                                .fill(if sel { ACCENT() } else { CARD() })
                                .rounding(Rounding::same(16.0));
                            let r = ui.add(b);
                            if r.clicked() {
                                *current = *val;
                            }
                            // show the chosen tab when the window opens
                            let seen = egui::Id::new((id, "tab_seen"));
                            if sel && !ui.ctx().data(|d| d.get_temp::<bool>(seen).unwrap_or(false))
                            {
                                r.scroll_to_me(Some(Align::Center));
                                ui.ctx().data_mut(|d| d.insert_temp(seen, true));
                            }
                        }
                    });
                });
            c.add_space(8.0);
            let rest = c.available_rect_before_wrap();
            let mut b = c.child_ui(rest, Layout::top_down(Align::Min), None);
            let cur = *current;
            body(&mut b, cur);
        });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close = true;
    }
    if close {
        ctx.data_mut(|d| d.remove::<bool>(egui::Id::new((id, "tab_seen"))));
    }
    ShellOut { close }
}

/// Section title inside a settings body.
pub fn heading(ui: &mut egui::Ui, title: &str, sub: &str) {
    ui.label(RichText::new(title).size(19.0).strong().color(TEXT()));
    if !sub.is_empty() {
        ui.label(RichText::new(sub).size(12.5).color(DIM()));
    }
    ui.add_space(12.0);
}

pub fn label(ui: &mut egui::Ui, t: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(t).size(11.0).strong().color(FAINT()));
    ui.add_space(2.0);
}

/// Primary + secondary buttons at the bottom of a form. Returns (primary, secondary).
pub fn footer(ui: &mut egui::Ui, primary: &str, secondary: &str, enabled: bool) -> (bool, bool) {
    let mut out = (false, false);
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        let b = egui::Button::new(RichText::new(primary).color(Color32::WHITE))
            .fill(ACCENT())
            .min_size(vec2(120.0, 32.0));
        out.0 = ui.add_enabled(enabled, b).clicked();
        if !secondary.is_empty() {
            out.1 = ui
                .add(egui::Button::new(secondary).min_size(vec2(90.0, 32.0)))
                .clicked();
        }
    });
    out
}

impl App {
    /// An image slot: preview (cover-fit), "Upload…" and "Remove". Changes `value` when an upload finishes.
    pub fn image_field(
        &mut self,
        ui: &mut egui::Ui,
        purpose: AssetPurpose,
        value: &mut Option<String>,
        size: egui::Vec2,
        hint: &str,
    ) {
        if let Some(h) = self.take_upload(purpose) {
            *value = Some(h);
        }
        let key = self
            .sess
            .as_ref()
            .map(|s| s.key.clone())
            .unwrap_or_default();
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(size, Sense::hover());
            ui.painter()
                .rect(r, Rounding::same(4.0), CARD(), Stroke::new(1.0_f32, LINE()));
            match value.as_ref().and_then(|h| self.dir.tex(ui.ctx(), &key, h)) {
                Some((tex, sz)) => {
                    ui.painter()
                        .image(tex, r.shrink(1.0), cover_uv(sz, r.size()), Color32::WHITE);
                }
                None => {
                    ui.painter().text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        hint,
                        egui::FontId::proportional(11.5),
                        FAINT(),
                    );
                }
            }
            ui.vertical(|ui| {
                let busy = self.uploading == Some(purpose)
                    || self
                        .pick_rx
                        .as_ref()
                        .map(|(p, _)| *p == purpose)
                        .unwrap_or(false);
                if busy {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new(crate::i18n::t("Uploading…")).color(DIM()));
                    });
                } else if ui.button(crate::i18n::t("Upload…")).clicked() {
                    self.do_action(Action::PickImage(purpose));
                }
                if value.is_some()
                    && ui
                        .button(RichText::new(crate::i18n::t("Remove")).color(RED()))
                        .clicked()
                {
                    *value = None;
                }
                ui.label(
                    RichText::new(crate::i18n::t("PNG, JPEG, GIF or WebP"))
                        .size(11.0)
                        .color(FAINT()),
                );
            });
        });
    }
}

/// UV rect that crops an image of `img` size to fill a box of `area` size.
pub fn cover_uv(img: egui::Vec2, area: egui::Vec2) -> Rect {
    let ar = img.x / img.y.max(1.0);
    let box_ar = area.x / area.y.max(1.0);
    if ar > box_ar {
        let f = box_ar / ar;
        Rect::from_min_max(pos2((1.0 - f) / 2.0, 0.0), pos2((1.0 + f) / 2.0, 1.0))
    } else {
        let f = ar / box_ar;
        Rect::from_min_max(pos2(0.0, (1.0 - f) / 2.0), pos2(1.0, (1.0 + f) / 2.0))
    }
}

/// A rectangle filled with (part of) a texture.
pub fn textured(
    r: Rect,
    rounding: Rounding,
    tex: egui::TextureId,
    uv: Rect,
) -> egui::epaint::RectShape {
    let mut s = egui::epaint::RectShape::filled(r, rounding, Color32::WHITE);
    s.fill_texture_id = tex;
    s.uv = uv;
    s
}
