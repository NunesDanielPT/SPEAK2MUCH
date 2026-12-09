//! Home page: "Your servers" — one row per saved server with its logo,
//! animated banner, description, tags, players online and ping.
#![allow(deprecated)]

use super::app::*;
use super::icons::{self, Icon};
use super::main_view::short;
use super::theme::*;
use crate::config::{Bookmark, Friend, FriendStatus};
use crate::servers::key_of;
use eframe::egui::{
    self, pos2, vec2, Align, Color32, Layout, Rect, RichText, Rounding, Sense, Stroke,
};
use std::time::Instant;

const ROW_H: f32 = 104.0;

impl App {
    pub fn home(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        egui::TopBottomPanel::top("home_top")
            .frame(
                egui::Frame::none()
                    .fill(PANEL())
                    .inner_margin(egui::Margin::symmetric(18.0, 10.0))
                    .stroke(Stroke::new(1.0_f32, LINE())),
            )
            .show(ctx, |ui| {
                // the brand, big and in the middle: the monkey and the SPEAK2MUCH name
                let row = ui.available_rect_before_wrap();
                let big = if crate::mobile() || row.width() < 700.0 {
                    40.0
                } else {
                    58.0
                };
                let wm = &self.wordmark[super::theme::is_dark() as usize];
                let wm_size = wm
                    .as_ref()
                    .map(|t| vec2(big * 0.78 * t.size_vec2().x / t.size_vec2().y, big * 0.78))
                    .unwrap_or(vec2(big * 5.0, big * 0.7));
                let gap = 12.0;
                let total = big + gap + wm_size.x;
                let top = row.top();
                let mid = egui::pos2(row.center().x, top + big / 2.0);
                let m_rect =
                    egui::Rect::from_min_size(egui::pos2(mid.x - total / 2.0, top), vec2(big, big));
                if let Some(t) = &self.mascot {
                    ui.painter().image(
                        t.id(),
                        m_rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                let w_rect = egui::Rect::from_center_size(
                    egui::pos2(m_rect.right() + gap + wm_size.x / 2.0, mid.y),
                    wm_size,
                );
                match wm {
                    Some(t) => {
                        ui.painter().image(
                            t.id(),
                            w_rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                    None => {
                        ui.painter().text(
                            w_rect.left_center(),
                            egui::Align2::LEFT_CENTER,
                            "SPEAK2MUCH",
                            egui::FontId::proportional(big * 0.6),
                            TEXT(),
                        );
                    }
                }
                ui.allocate_ui_with_layout(
                    vec2(row.width(), big),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        // who is using the app (several profiles on one PC)
                        self.profile_button(ui);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if super::theme::icon_button(
                                ui,
                                Icon::Gear,
                                false,
                                false,
                                self.pal.accent,
                                crate::i18n::t("Options"),
                            )
                            .clicked()
                            {
                                self.open_options(SettingsTab::Grid);
                            }
                            if self.update.is_some() {
                                let b = egui::Button::new(
                                    RichText::new(crate::i18n::t("Update available"))
                                        .size(12.0)
                                        .color(Color32::WHITE),
                                )
                                .fill(ACCENT());
                                if ui.add(b).clicked() {
                                    acts.push(Action::InstallUpdate);
                                }
                            }
                        });
                    },
                );
            });
        if self.sess.is_some() {
            self.home_live_bar(ctx, acts);
        }
        let narrow = ctx.screen_rect().width() <= 900.0;
        if narrow {
            // phones and small windows: servers and friends take turns
            if crate::mobile() && self.options.is_none() && self.take_back(ctx) && self.m_friends {
                self.m_friends = false;
            }
            let accent = self.pal.accent;
            egui::TopBottomPanel::top("home_tabs")
                .frame(
                    egui::Frame::none()
                        .fill(PANEL())
                        .inner_margin(egui::Margin::symmetric(12.0, 6.0)),
                )
                .show(ctx, |ui| {
                    let mut f = self.m_friends;
                    super::theme::pills(
                        ui,
                        &mut f,
                        &[
                            (false, crate::i18n::t("Servers")),
                            (true, crate::i18n::t("Friends")),
                        ],
                        accent,
                    );
                    self.m_friends = f;
                });
            if self.m_friends {
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::none()
                            .fill(BG())
                            .inner_margin(egui::Margin::symmetric(14.0, 12.0)),
                    )
                    .show(ctx, |ui| {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.friends_panel(ui, acts));
                    });
                return;
            }
        }
        if !narrow {
            egui::SidePanel::right("home_friends")
                .exact_width(270.0)
                .resizable(false)
                .frame(
                    egui::Frame::none()
                        .fill(PANEL())
                        .inner_margin(egui::Margin::symmetric(14.0, 16.0))
                        .stroke(Stroke::new(1.0_f32, LINE())),
                )
                .show(ctx, |ui| self.friends_panel(ui, acts));
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG())
                    .inner_margin(egui::Margin::symmetric(
                        if crate::mobile() { 12.0 } else { 24.0 },
                        if crate::mobile() { 12.0 } else { 18.0 },
                    )),
            )
            .show(ctx, |ui| {
                let w = ui.available_width().min(1000.0);
                ui.vertical_centered(|ui| {
                    ui.set_max_width(w);
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(crate::i18n::t("Your servers"))
                                    .size(22.0)
                                    .strong()
                                    .color(TEXT()),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let b = egui::Button::new(
                                    RichText::new(format!("+  {}", crate::i18n::t("Add server")))
                                        .color(Color32::WHITE),
                                )
                                .fill(ACCENT())
                                .min_size(vec2(130.0, 32.0));
                                if ui.add(b).clicked() {
                                    acts.push(Action::OpenConnect);
                                }
                                ui.add_space(8.0);
                                // list or grid (narrow screens always use cards)
                                let a = self.pal.accent;
                                if ui.ctx().screen_rect().width() >= 560.0
                                    && super::theme::icon_button(
                                        ui,
                                        Icon::Grid,
                                        self.s.home_grid,
                                        false,
                                        a,
                                        crate::i18n::t("Grid"),
                                    )
                                    .clicked()
                                {
                                    self.s.home_grid = true;
                                }
                                if ui.ctx().screen_rect().width() >= 560.0
                                    && super::theme::icon_button(
                                        ui,
                                        Icon::List,
                                        !self.s.home_grid,
                                        false,
                                        a,
                                        crate::i18n::t("List"),
                                    )
                                    .clicked()
                                {
                                    self.s.home_grid = false;
                                }
                            });
                        });
                        ui.add_space(12.0);
                        let bms = self.s.bookmarks.clone();
                        if bms.is_empty() {
                            self.empty_home(ui, acts);
                            return;
                        }
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                if self.s.home_grid || ui.available_width() < 560.0 {
                                    // cards, as many per row as fit
                                    let gap = 16.0;
                                    // room for the lift on hover
                                    ui.add_space(8.0);
                                    let cols =
                                        ((w + gap) / (300.0 + gap)).floor().max(1.0) as usize;
                                    let cw = (w - gap * (cols as f32 - 1.0)) / cols as f32;
                                    for (row, chunk) in bms.chunks(cols).enumerate() {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = gap;
                                            for (j, b) in chunk.iter().enumerate() {
                                                self.server_card(ui, row * cols + j, b, cw, acts);
                                            }
                                        });
                                        ui.add_space(gap);
                                    }
                                } else {
                                    for (i, b) in bms.iter().enumerate() {
                                        self.server_row(ui, i, b, w, acts);
                                        ui.add_space(8.0);
                                    }
                                }
                                let mic = self.audio.shared.input_error.lock().clone();
                                let out = self.audio.shared.output_error.lock().clone();
                                for e in [mic, out].into_iter().flatten() {
                                    ui.label(
                                        RichText::new(crate::tr!("Warning: {}", e)).color(AMBER()),
                                    );
                                }
                            });
                    });
                });
            });
    }

    fn empty_home(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.12);
            if let Some(t) = &self.mascot {
                ui.add(egui::Image::new((t.id(), vec2(120.0, 120.0))));
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new(crate::i18n::t("No servers yet"))
                    .size(17.0)
                    .strong()
                    .color(TEXT()),
            );
            ui.label(
                RichText::new(crate::i18n::t(
                    "Add the address a friend gave you, or your own server.",
                ))
                .color(DIM()),
            );
            ui.add_space(12.0);
            let b = egui::Button::new(
                RichText::new(crate::i18n::t("Add server")).color(Color32::WHITE),
            )
            .fill(ACCENT())
            .min_size(vec2(180.0, 34.0));
            if ui.add(b).clicked() {
                acts.push(Action::OpenConnect);
            }
        });
    }

    /// A server as a card: banner on top, big logo over it, name, text, players and a button.
    /// Hovering lifts the card and lights its border.
    fn server_card(
        &mut self,
        ui: &mut egui::Ui,
        idx: usize,
        b: &Bookmark,
        w: f32,
        acts: &mut Vec<Action>,
    ) {
        let key = key_of(b);
        let time = ui.input(|i| i.time);
        let h = 326.0;
        let (slot, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
        let entry = self.dir.get(&key);
        let info = entry.and_then(|e| e.info.clone());
        let offline = entry.map(|e| e.offline).unwrap_or(false);
        let ping = entry.and_then(|e| e.ping);
        let logo = entry
            .and_then(|e| e.logo.as_ref())
            .map(|t| t.id())
            .or(self.server_logo.as_ref().map(|t| t.id()));
        let banner = entry.and_then(|e| e.banner.as_ref()).map(|bn| {
            (
                bn.frame(time).id(),
                bn.frame(time).size_vec2(),
                bn.animated(),
            )
        });
        let live = self.sess.is_some() && self.live_key.as_deref() == Some(key.as_str());
        // hover: 0 → 1, smoothly
        let k = ui.ctx().animate_bool_with_time(
            ui.id().with(("card_hover", &key)),
            resp.hovered(),
            0.18,
        );
        let rect = slot.translate(vec2(0.0, -5.0 * k));
        let p = ui.painter().clone();
        // shadow grows with the lift
        p.rect_filled(
            rect.translate(vec2(0.0, 4.0 + 6.0 * k)).expand(2.0 * k),
            Rounding::same(12.0),
            Color32::from_black_alpha((30.0 + 60.0 * k) as u8),
        );
        let border = if live {
            GREEN()
        } else if k > 0.01 {
            ACCENT().linear_multiply(0.4 + 0.6 * k)
        } else {
            LINE()
        };
        p.rect(
            rect,
            Rounding::same(10.0),
            PANEL_SOLID(),
            Stroke::new(if live { 2.0_f32 } else { 1.0 + k }, border),
        );
        // banner (zooms a little on hover)
        let br = Rect::from_min_size(rect.min, vec2(rect.width(), 118.0));
        p.rect_filled(
            br,
            Rounding {
                nw: 10.0,
                ne: 10.0,
                sw: 0.0,
                se: 0.0,
            },
            CARD(),
        );
        if let Some((id, sz, animated)) = banner {
            let mut uv = super::shell::cover_uv(sz, br.size());
            let z = 0.04 * k;
            uv = uv.shrink2(vec2(uv.width() * z, uv.height() * z));
            p.add(super::shell::textured(
                br,
                Rounding {
                    nw: 10.0,
                    ne: 10.0,
                    sw: 0.0,
                    se: 0.0,
                },
                id,
                uv,
            ));
            if animated {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(40));
            }
        }
        // logo over the banner's edge
        let ls = 76.0;
        let lr = Rect::from_min_size(
            pos2(rect.left() + 16.0, br.bottom() - ls * 0.55),
            vec2(ls, ls),
        );
        p.rect_filled(lr.expand(3.0), Rounding::same(14.0), PANEL_SOLID());
        if let Some(id) = logo {
            let mut s = super::shell::textured(
                lr,
                Rounding::same(12.0),
                id,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            );
            if offline {
                s.fill = Color32::from_white_alpha(110);
            }
            p.add(s);
        }
        // status at the right of the logo
        let sy = br.bottom() + 16.0;
        let mut sx = rect.right() - 14.0;
        if live {
            p.text(
                pos2(sx, sy),
                egui::Align2::RIGHT_CENTER,
                crate::i18n::t("Connected"),
                egui::FontId::proportional(12.5),
                GREEN(),
            );
        } else if offline {
            p.text(
                pos2(sx, sy),
                egui::Align2::RIGHT_CENTER,
                crate::i18n::t("offline"),
                egui::FontId::proportional(12.5),
                RED(),
            );
        } else {
            if let Some(ms) = ping {
                let col = if ms < 60 {
                    GREEN()
                } else if ms < 150 {
                    AMBER()
                } else {
                    RED()
                };
                sx = p
                    .text(
                        pos2(sx, sy),
                        egui::Align2::RIGHT_CENTER,
                        format!("{ms} ms"),
                        egui::FontId::proportional(12.5),
                        col,
                    )
                    .left()
                    - 12.0;
            }
            if let Some(i) = &info {
                let r = p.text(
                    pos2(sx, sy),
                    egui::Align2::RIGHT_CENTER,
                    format!("{}/{}", i.online, i.max),
                    egui::FontId::proportional(12.5),
                    TEXT(),
                );
                icons::paint(
                    &p,
                    Rect::from_center_size(pos2(r.left() - 10.0, sy), vec2(13.0, 13.0)),
                    Icon::User,
                    DIM(),
                );
            }
        }
        // name and description
        let name = if !b.label.is_empty() {
            b.label.clone()
        } else {
            info.as_ref()
                .map(|i| i.name.clone())
                .unwrap_or_else(|| key.clone())
        };
        let tx = rect.left() + 16.0;
        p.text(
            pos2(tx, lr.bottom() + 20.0),
            egui::Align2::LEFT_CENTER,
            super::main_view::short(&name, 30),
            super::markup::bold_font(17.0),
            TEXT(),
        );
        let desc = match (&info, offline) {
            (_, true) => crate::i18n::t("Offline or unreachable").to_string(),
            (Some(i), _) if !i.description.is_empty() => i.description.clone(),
            (Some(_), _) => key.clone(),
            (None, _) => crate::i18n::t("Checking…").to_string(),
        };
        let g = p.layout(
            desc,
            egui::FontId::proportional(13.0),
            DIM(),
            rect.width() - 32.0,
        );
        let dy = lr.bottom() + 34.0;
        p.with_clip_rect(Rect::from_min_size(
            pos2(tx, dy),
            vec2(rect.width() - 32.0, 36.0),
        ))
        .galley(pos2(tx, dy), g, DIM());
        // tags
        let mut x = tx;
        if let Some(i) = &info {
            for t in i.tags.iter().take(4) {
                let gal = p.layout_no_wrap(t.clone(), egui::FontId::proportional(11.0), DIM());
                let r = Rect::from_min_size(
                    pos2(x, rect.bottom() - 82.0),
                    vec2(gal.size().x + 14.0, 18.0),
                );
                if r.right() > rect.right() - 12.0 {
                    break;
                }
                p.rect(r, Rounding::same(3.0), CARD(), Stroke::new(1.0_f32, LINE()));
                p.galley(
                    pos2(r.left() + 7.0, r.center().y - gal.size().y / 2.0),
                    gal,
                    DIM(),
                );
                x = r.right() + 5.0;
            }
        }
        // buttons along the bottom
        let by = rect.bottom() - 14.0 - 34.0;
        let edit_r = Rect::from_min_size(pos2(rect.left() + 14.0, by), vec2(84.0, 34.0));
        let main_r = Rect::from_min_max(
            pos2(edit_r.right() + 8.0, by),
            pos2(rect.right() - 14.0, by + 34.0),
        );
        let mut btn_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        if live {
            if btn_ui
                .put(
                    edit_r,
                    egui::Button::new(RichText::new(crate::i18n::t("Leave")).color(RED())),
                )
                .clicked()
            {
                acts.push(Action::Disconnect);
            }
            if btn_ui
                .put(
                    main_r,
                    egui::Button::new(RichText::new(crate::i18n::t("Open")).color(Color32::WHITE))
                        .fill(GREEN())
                        .stroke(Stroke::new(1.0_f32, GREEN())),
                )
                .clicked()
                || resp.double_clicked()
            {
                acts.push(Action::OpenServer);
            }
            return;
        }
        if btn_ui
            .put(edit_r, egui::Button::new(crate::i18n::t("Edit")))
            .clicked()
        {
            self.edit_server(idx);
        }
        let busy = self.connecting.is_some();
        let go = btn_ui
            .add_enabled_ui(!busy, |ui| {
                ui.put(
                    main_r,
                    egui::Button::new(
                        RichText::new(crate::i18n::t("Connect")).color(Color32::WHITE),
                    )
                    .fill(ACCENT())
                    .stroke(Stroke::new(1.0_f32, ACCENT())),
                )
            })
            .inner
            .clicked();
        if go || (resp.double_clicked() && !busy) {
            if !self.s.reduce_motion {
                self.transition = Some(Transition {
                    start: Instant::now(),
                    from: rect,
                    key: key.clone(),
                });
            }
            let mut bm = b.clone();
            if bm.nickname.trim().is_empty() {
                bm.nickname = self.s.nickname.clone();
            }
            acts.push(Action::Connect(bm));
        }
    }

    fn server_row(
        &mut self,
        ui: &mut egui::Ui,
        idx: usize,
        b: &Bookmark,
        w: f32,
        acts: &mut Vec<Action>,
    ) {
        let key = key_of(b);
        let time = ui.input(|i| i.time);
        let (rect, resp) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::click());
        let entry = self.dir.get(&key);
        let info = entry.and_then(|e| e.info.clone());
        let offline = entry.map(|e| e.offline).unwrap_or(false);
        let ping = entry.and_then(|e| e.ping);
        let logo = entry
            .and_then(|e| e.logo.as_ref())
            .map(|t| t.id())
            .or(self.server_logo.as_ref().map(|t| t.id()));
        let banner = entry.and_then(|e| e.banner.as_ref()).map(|bn| {
            (
                bn.frame(time).id(),
                bn.frame(time).size_vec2(),
                bn.animated(),
            )
        });
        let hov = resp.hovered();
        let live = self.sess.is_some() && self.live_key.as_deref() == Some(key.as_str());
        let p = ui.painter().clone();
        p.rect(
            rect,
            Rounding::same(6.0),
            if hov { CARD_HI() } else { PANEL() },
            Stroke::new(
                if live { 2.0_f32 } else { 1.0_f32 },
                if live {
                    GREEN()
                } else if hov {
                    ACCENT()
                } else {
                    LINE()
                },
            ),
        );

        // logo
        let lr = Rect::from_min_size(rect.min + vec2(14.0, 16.0), vec2(72.0, 72.0));
        p.rect_filled(lr, Rounding::same(5.0), CARD());
        if let Some(id) = logo {
            p.image(
                id,
                lr.shrink(2.0),
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                if offline {
                    Color32::from_white_alpha(110)
                } else {
                    Color32::WHITE
                },
            );
        }

        // right-hand block: buttons + stats
        let btn_w = 92.0;
        let right = rect.right() - 14.0;
        let connect_r = Rect::from_min_size(
            pos2(right - btn_w, rect.bottom() - 16.0 - 30.0),
            vec2(btn_w, 30.0),
        );
        let edit_r = Rect::from_min_size(
            pos2(connect_r.left() - 8.0 - 70.0, connect_r.top()),
            vec2(70.0, 30.0),
        );
        // banner
        let show_banner = w > 720.0;
        let banner_w = if show_banner { 220.0 } else { 0.0 };
        let br = Rect::from_min_size(
            pos2(edit_r.left() - 16.0 - banner_w, rect.top() + 12.0),
            vec2(banner_w, ROW_H - 24.0),
        );
        if show_banner {
            p.rect_filled(br, Rounding::same(4.0), CARD());
            if let Some((id, sz, animated)) = banner {
                // cover-fit the banner in its box
                let ar = sz.x / sz.y.max(1.0);
                let box_ar = br.width() / br.height();
                let uv = if ar > box_ar {
                    let f = box_ar / ar;
                    Rect::from_min_max(pos2((1.0 - f) / 2.0, 0.0), pos2((1.0 + f) / 2.0, 1.0))
                } else {
                    let f = ar / box_ar;
                    Rect::from_min_max(pos2(0.0, (1.0 - f) / 2.0), pos2(1.0, (1.0 + f) / 2.0))
                };
                p.image(id, br, uv, Color32::WHITE);
                if animated {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(40));
                }
            } else {
                p.text(
                    br.center(),
                    egui::Align2::CENTER_CENTER,
                    crate::i18n::t("no banner"),
                    egui::FontId::proportional(11.0),
                    FAINT(),
                );
            }
        }

        // text block
        let tx = lr.right() + 16.0;
        let text_w = (if show_banner {
            br.left()
        } else {
            edit_r.left()
        }) - tx
            - 12.0;
        let name = if !b.label.is_empty() {
            b.label.clone()
        } else {
            info.as_ref()
                .map(|i| i.name.clone())
                .unwrap_or_else(|| key.clone())
        };
        p.text(
            pos2(tx, rect.top() + 24.0),
            egui::Align2::LEFT_CENTER,
            super::main_view::short(&name, 40),
            egui::FontId::proportional(16.0),
            TEXT(),
        );
        let desc = match (&info, offline) {
            (_, true) => crate::i18n::t("Offline or unreachable").to_string(),
            (Some(i), _) if !i.description.is_empty() => i.description.clone(),
            (Some(_), _) => key.clone(),
            (None, _) => crate::i18n::t("Checking…").to_string(),
        };
        let g = p.layout(
            desc,
            egui::FontId::proportional(12.5),
            DIM(),
            text_w.max(60.0),
        );
        let g_h = g.size().y.min(34.0);
        p.with_clip_rect(Rect::from_min_size(
            pos2(tx, rect.top() + 36.0),
            vec2(text_w.max(60.0), g_h),
        ))
        .galley(pos2(tx, rect.top() + 36.0), g, DIM());
        // tags
        let mut x = tx;
        if let Some(i) = &info {
            for t in i.tags.iter().take(4) {
                let gal = p.layout_no_wrap(t.clone(), egui::FontId::proportional(11.0), DIM());
                let r = Rect::from_min_size(
                    pos2(x, rect.bottom() - 26.0),
                    vec2(gal.size().x + 14.0, 18.0),
                );
                if r.right() > tx + text_w {
                    break;
                }
                p.rect(r, Rounding::same(3.0), CARD(), Stroke::new(1.0_f32, LINE()));
                p.galley(
                    pos2(r.left() + 7.0, r.center().y - gal.size().y / 2.0),
                    gal,
                    DIM(),
                );
                x = r.right() + 6.0;
            }
        }

        // stats above the buttons
        let stats_y = rect.top() + 24.0;
        let mut sx = right;
        if let Some(ms) = ping {
            let col = if ms < 60 {
                GREEN()
            } else if ms < 150 {
                AMBER()
            } else {
                RED()
            };
            let r = p.text(
                pos2(sx, stats_y),
                egui::Align2::RIGHT_CENTER,
                format!("{ms} ms"),
                egui::FontId::proportional(12.0),
                col,
            );
            sx = r.left() - 12.0;
        }
        if let Some(i) = &info {
            let r = p.text(
                pos2(sx, stats_y),
                egui::Align2::RIGHT_CENTER,
                format!("{}/{}", i.online, i.max),
                egui::FontId::proportional(12.0),
                TEXT(),
            );
            icons::paint(
                &p,
                Rect::from_center_size(pos2(r.left() - 10.0, stats_y), vec2(13.0, 13.0)),
                Icon::User,
                DIM(),
            );
            if i.has_password {
                icons::paint(
                    &p,
                    Rect::from_center_size(pos2(r.left() - 30.0, stats_y), vec2(12.0, 12.0)),
                    Icon::Lock,
                    AMBER(),
                );
            }
        } else if offline {
            p.text(
                pos2(sx, stats_y),
                egui::Align2::RIGHT_CENTER,
                crate::i18n::t("offline"),
                egui::FontId::proportional(12.0),
                RED(),
            );
        }

        // buttons live in their own child Ui so placing them doesn't move the list's cursor
        let mut btn_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        // buttons (while connected here: Leave and Open)
        if live {
            p.circle_filled(pos2(edit_r.left() + 4.0, stats_y), 4.0, GREEN());
            p.text(
                pos2(edit_r.left() + 13.0, stats_y),
                egui::Align2::LEFT_CENTER,
                crate::i18n::t("Connected"),
                egui::FontId::proportional(12.0),
                GREEN(),
            );
            if btn_ui
                .put(
                    edit_r,
                    egui::Button::new(RichText::new(crate::i18n::t("Leave")).color(RED())),
                )
                .clicked()
            {
                acts.push(Action::Disconnect);
            }
            let open = btn_ui
                .put(
                    connect_r,
                    egui::Button::new(RichText::new(crate::i18n::t("Open")).color(Color32::WHITE))
                        .fill(GREEN())
                        .stroke(Stroke::new(1.0_f32, GREEN())),
                )
                .clicked();
            if open || resp.double_clicked() {
                acts.push(Action::OpenServer);
            }
            return;
        }
        if btn_ui
            .put(edit_r, egui::Button::new(crate::i18n::t("Edit")))
            .clicked()
        {
            self.edit_server(idx);
        }
        let busy = self.connecting.is_some();
        let go = btn_ui
            .add_enabled_ui(!busy, |ui| {
                ui.put(
                    connect_r,
                    egui::Button::new(
                        RichText::new(crate::i18n::t("Connect")).color(Color32::WHITE),
                    )
                    .fill(ACCENT())
                    .stroke(Stroke::new(1.0_f32, ACCENT())),
                )
            })
            .inner
            .clicked();
        if go || (resp.double_clicked() && !busy) {
            if !self.s.reduce_motion {
                self.transition = Some(Transition {
                    start: Instant::now(),
                    from: rect,
                    key: key.clone(),
                });
            }
            let mut bm = b.clone();
            if bm.nickname.trim().is_empty() {
                bm.nickname = self.s.nickname.clone();
            }
            acts.push(Action::Connect(bm));
        }
    }

    pub fn edit_server(&mut self, idx: usize) {
        if let Some(b) = self.s.bookmarks.get(idx) {
            self.connect_form = Some(ConnectForm {
                bm: b.clone(),
                show_admin: !b.admin_password.is_empty(),
                edit: Some(idx),
            });
        }
    }
}

impl App {
    /// Home screen: friends online and where (from your servers' public replies).
    /// Bottom bar on the home screen while still connected to a server.
    fn home_live_bar(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        let Some(s) = &self.sess else { return };
        let server = s.server_name.clone();
        let room = s
            .me()
            .and_then(|m| s.channels.get(&m.channel_id))
            .map(|c| c.shown().to_string())
            .unwrap_or_default();
        let accent = self.pal.accent;
        egui::TopBottomPanel::bottom("home_live")
            .frame(
                egui::Frame::none()
                    .fill(PANEL())
                    .inner_margin(egui::Margin::symmetric(16.0, 8.0))
                    .stroke(Stroke::new(1.0_f32, LINE())),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.5, GREEN());
                    ui.label(
                        RichText::new(crate::i18n::t("Connected"))
                            .size(12.0)
                            .color(GREEN()),
                    );
                    ui.label(
                        RichText::new(short(&server, 32))
                            .size(13.5)
                            .strong()
                            .color(TEXT()),
                    );
                    if !room.is_empty() {
                        icons::icon(ui, Icon::Channel, 12.0, DIM());
                        ui.label(RichText::new(short(&room, 28)).size(12.5).color(DIM()));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let b = egui::Button::new(
                            RichText::new(crate::i18n::t("Open")).color(Color32::WHITE),
                        )
                        .fill(GREEN())
                        .min_size(vec2(80.0, 30.0));
                        if ui.add(b).clicked() {
                            acts.push(Action::OpenServer);
                        }
                        if super::theme::icon_button(
                            ui,
                            Icon::Disconnect,
                            false,
                            true,
                            RED(),
                            crate::i18n::t("Leave the server"),
                        )
                        .clicked()
                        {
                            acts.push(Action::Disconnect);
                        }
                        let spk = self.speaker_muted;
                        if super::theme::icon_button(
                            ui,
                            if spk { Icon::SpeakerOff } else { Icon::Speaker },
                            spk,
                            spk,
                            RED(),
                            crate::i18n::t("Speakers (mute/unmute)"),
                        )
                        .clicked()
                        {
                            acts.push(Action::ToggleSpeaker);
                        }
                        let mic = self.mic_muted;
                        if super::theme::icon_button(
                            ui,
                            if mic { Icon::MicOff } else { Icon::Mic },
                            mic,
                            mic,
                            RED(),
                            crate::i18n::t("Microphone (mute/unmute)"),
                        )
                        .clicked()
                        {
                            acts.push(Action::ToggleMic);
                        }
                        let _ = accent;
                    });
                });
            });
    }

    /// Your friend ID and the box to add someone by theirs.
    fn friend_id_box(&mut self, ui: &mut egui::Ui) {
        let mine = format!("#{}", self.my_friend_code());
        egui::Frame::none()
            .fill(CARD())
            .rounding(Rounding::same(6.0))
            .inner_margin(egui::Margin::same(10.0))
            .show(ui, |ui| {
                // the frame's margins sit outside this width
                let w = ui.available_width();
                ui.set_width(w);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(crate::i18n::t("Your ID"))
                            .size(12.0)
                            .color(DIM()),
                    );
                    let r = ui.add(
                        egui::Label::new(RichText::new(&mine).size(15.0).strong().color(TEXT()))
                            .sense(Sense::click()),
                    );
                    if r.on_hover_text(crate::i18n::t("Click to copy, then send it to a friend"))
                        .clicked()
                    {
                        ui.ctx().copy_text(mine.clone());
                        self.toast(crate::i18n::t("ID copied"), ToastKind::Ok);
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let te = ui.add(
                        egui::TextEdit::singleline(&mut self.friend_input)
                            .hint_text(crate::i18n::t("Friend's ID"))
                            .desired_width(ui.available_width() - 112.0),
                    );
                    let enter = te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let add = ui
                        .add_enabled(
                            !self.friend_input.trim().is_empty(),
                            egui::Button::new(
                                RichText::new(crate::i18n::t("Add")).color(Color32::WHITE),
                            )
                            .fill(ACCENT())
                            .min_size(vec2(86.0, 0.0)),
                        )
                        .clicked();
                    if (add || enter) && !self.friend_input.trim().is_empty() {
                        let input = self.friend_input.clone();
                        if self.add_friend_by_code(&input) {
                            self.friend_input.clear();
                        }
                    }
                });
            });
        ui.add_space(10.0);
    }

    fn friends_panel(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let mut list = self.friends_online();
        self.learn_friends(&list);
        let received: Vec<Friend> = list
            .iter()
            .filter(|(f, _)| f.status == FriendStatus::Received)
            .map(|(f, _)| f.clone())
            .collect();
        list.retain(|(f, _)| f.status != FriendStatus::Received);
        let online = list.iter().filter(|(_, s)| s.is_some()).count();
        let _ = &received;
        ui.horizontal(|ui| {
            icons::icon(ui, Icon::User, 16.0, TEXT());
            ui.label(
                RichText::new(crate::i18n::t("Friends"))
                    .size(16.0)
                    .strong()
                    .color(TEXT()),
            );
            if !list.is_empty() {
                ui.label(
                    RichText::new(crate::tr!("{} online", online))
                        .size(12.0)
                        .color(GREEN()),
                );
            }
        });
        ui.add_space(8.0);
        self.friend_id_box(ui);
        if !received.is_empty() {
            ui.label(
                RichText::new(crate::i18n::t("Friend requests"))
                    .size(12.5)
                    .strong()
                    .color(TEXT()),
            );
            ui.add_space(4.0);
            for f in &received {
                egui::Frame::none()
                    .fill(ACCENT_BG())
                    .rounding(Rounding::same(6.0))
                    .inner_margin(egui::Margin::same(8.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width() - 16.0);
                        ui.label(
                            RichText::new(short(&f.label(), 24))
                                .size(13.5)
                                .color(TEXT()),
                        );
                        ui.label(
                            RichText::new(format!(
                                "#{} · {}",
                                f.code(),
                                crate::i18n::t("wants to be your friend")
                            ))
                            .size(11.0)
                            .color(DIM()),
                        );
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(crate::i18n::t("Accept"))
                                            .color(Color32::WHITE),
                                    )
                                    .fill(ACCENT()),
                                )
                                .clicked()
                            {
                                self.accept_friend(&f.code());
                            }
                            if ui.button(crate::i18n::t("Decline")).clicked() {
                                self.decline_friend(&f.code());
                            }
                        });
                    });
                ui.add_space(6.0);
            }
            ui.add_space(4.0);
        }
        if list.is_empty() {
            ui.label(
                RichText::new(crate::i18n::t(
                    "No friends yet. Add one with their ID, or click someone's name in a server and choose Add friend.",
                ))
                .size(12.5)
                .color(DIM()),
            );
            ui.add_space(6.0);
            ui.label(RichText::new(crate::i18n::t("Your friends list stays on this PC. Where they are comes from the servers in your list.")).size(11.5).color(FAINT()));
            return;
        }
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut remove: Option<String> = None;
                let mut pick: Option<(String, FriendPick)> = None;
                let mut friend_hosts: Vec<(String, Option<(String, u16)>)> = vec![];
                for (f, seen) in &list {
                    let (r, resp) = ui.allocate_exact_size(
                        vec2(
                            ui.available_width(),
                            if seen.is_some() { 54.0 } else { 34.0 },
                        ),
                        Sense::click(),
                    );
                    if resp.hovered() {
                        ui.painter().rect_filled(r, Rounding::same(5.0), CARD_HI());
                    }
                    let p = ui.painter();
                    let c = pos2(r.left() + 18.0, r.top() + 17.0);
                    p.circle_filled(
                        c,
                        13.0,
                        if seen.is_some() {
                            hash_color(&f.code())
                        } else {
                            hash_color(&f.code()).linear_multiply(0.35)
                        },
                    );
                    p.text(
                        c,
                        egui::Align2::CENTER_CENTER,
                        initials(&f.label()),
                        egui::FontId::proportional(10.0),
                        Color32::WHITE,
                    );
                    p.circle_filled(c + vec2(9.5, 9.5), 4.5, PANEL());
                    p.circle_filled(
                        c + vec2(9.5, 9.5),
                        3.2,
                        if seen.is_some() { GREEN() } else { FAINT() },
                    );
                    let name = seen
                        .as_ref()
                        .map(|s| s.name.clone())
                        .unwrap_or_else(|| f.label());
                    p.text(
                        pos2(r.left() + 40.0, r.top() + 11.0),
                        egui::Align2::LEFT_CENTER,
                        short(&name, 22),
                        egui::FontId::proportional(13.5),
                        if seen.is_some() { TEXT() } else { FAINT() },
                    );
                    match seen {
                        Some(s) => {
                            let where_ = match &s.room {
                                Some(room) => format!("{} · {}", room, s.server),
                                None => s.server.clone(),
                            };
                            p.text(
                                pos2(r.left() + 40.0, r.top() + 27.0),
                                egui::Align2::LEFT_CENTER,
                                short(&where_, 30),
                                egui::FontId::proportional(11.5),
                                DIM(),
                            );
                            if !s.game.is_empty() {
                                icons::paint(
                                    p,
                                    Rect::from_center_size(
                                        pos2(r.left() + 46.0, r.top() + 43.0),
                                        vec2(12.0, 12.0),
                                    ),
                                    Icon::Gamepad,
                                    GREEN(),
                                );
                                p.text(
                                    pos2(r.left() + 56.0, r.top() + 43.0),
                                    egui::Align2::LEFT_CENTER,
                                    short(&s.game, 26),
                                    egui::FontId::proportional(11.5),
                                    GREEN(),
                                );
                            }
                        }
                        None => {
                            p.text(
                                pos2(r.right() - 6.0, r.top() + 11.0),
                                egui::Align2::RIGHT_CENTER,
                                if f.status == FriendStatus::Sent {
                                    crate::i18n::t("request sent")
                                } else {
                                    crate::i18n::t("offline")
                                },
                                egui::FontId::proportional(11.0),
                                FAINT(),
                            );
                        }
                    }
                    let host = seen.as_ref().map(|s| (s.host.clone(), s.port));
                    let code = f.code();
                    let sent = f.status == FriendStatus::Sent;
                    let is_friend = f.status == FriendStatus::Friends;
                    let online = seen.is_some();
                    // the same menu on left and right click
                    let menu = |ui: &mut egui::Ui, pick: &mut Option<(String, FriendPick)>| {
                        ui.set_min_width(190.0);
                        if is_friend {
                            if super::main_view::menu_item(
                                ui,
                                Icon::Chat,
                                crate::i18n::t("Send message"),
                                TEXT(),
                            ) {
                                *pick = Some((code.clone(), FriendPick::Message));
                                ui.close_menu();
                            }
                            if online
                                && super::main_view::menu_item(
                                    ui,
                                    Icon::Channel,
                                    crate::i18n::t("Join their server"),
                                    TEXT(),
                                )
                            {
                                *pick = Some((code.clone(), FriendPick::Join));
                                ui.close_menu();
                            }
                            if online
                                && super::main_view::menu_item(
                                    ui,
                                    Icon::Bell,
                                    crate::i18n::t("Poke"),
                                    TEXT(),
                                )
                            {
                                *pick = Some((code.clone(), FriendPick::Poke));
                                ui.close_menu();
                            }
                            ui.separator();
                        }
                        let label = if sent {
                            crate::i18n::t("Take back request")
                        } else {
                            crate::i18n::t("Remove friend")
                        };
                        if super::main_view::menu_item(ui, Icon::Trash, label, RED()) {
                            *pick = Some((code.clone(), FriendPick::Remove));
                            ui.close_menu();
                        }
                    };
                    let pid = ui.id().with(("friend_menu", &code));
                    if resp.clicked() {
                        ui.memory_mut(|m| m.toggle_popup(pid));
                    }
                    egui::popup::popup_below_widget(
                        ui,
                        pid,
                        &resp,
                        egui::PopupCloseBehavior::CloseOnClickOutside,
                        |ui| {
                            menu(ui, &mut pick);
                            if pick.is_some() {
                                ui.memory_mut(|m| m.close_popup());
                            }
                        },
                    );
                    resp.context_menu(|ui| menu(ui, &mut pick));
                    let _ = (&host, &mut remove);
                    friend_hosts.push((code.clone(), host));
                }
                if let Some((code, what)) = pick.take() {
                    match what {
                        FriendPick::Message => {
                            self.open_popup(super::friends_chat::Popup::Friend(code))
                        }
                        FriendPick::Poke => self.chat_friend(&code, String::new(), true),
                        FriendPick::Remove => self.remove_friend(&code),
                        FriendPick::Join => match friend_hosts
                            .iter()
                            .find(|(c, _)| *c == code)
                            .and_then(|(_, h)| h.clone())
                        {
                            Some((h, _)) if h.is_empty() => acts.push(Action::OpenServer),
                            Some((h, port)) => {
                                if let Some(b) = self
                                    .s
                                    .bookmarks
                                    .iter()
                                    .find(|b| b.host == h && b.port == port)
                                {
                                    acts.push(Action::Connect(b.clone()));
                                }
                            }
                            None => {}
                        },
                    }
                }
                if let Some(code) = remove {
                    self.remove_friend(&code);
                }
            });
    }
}

/// What was picked in a friend's menu.
enum FriendPick {
    Message,
    Join,
    Poke,
    Remove,
}
