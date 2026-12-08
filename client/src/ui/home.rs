//! Home page: "Your servers" — one row per saved server with its logo,
//! animated banner, description, tags, players online and ping.
#![allow(deprecated)]

use super::app::*;
use super::icons::{self, Icon};
use super::theme::*;
use crate::config::Bookmark;
use crate::servers::key_of;
use eframe::egui::{self, pos2, vec2, Align, Color32, Layout, Rect, RichText, Rounding, Sense, Stroke};
use std::time::Instant;

const ROW_H: f32 = 104.0;

impl App {
    pub fn home(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        egui::TopBottomPanel::top("home_top")
            .frame(egui::Frame::none().fill(PANEL()).inner_margin(egui::Margin::symmetric(18.0, 10.0)).stroke(Stroke::new(1.0_f32, LINE())))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(t) = &self.mascot {
                        ui.add(egui::Image::new((t.id(), vec2(28.0, 28.0))));
                    }
                    let wm = &self.wordmark[super::theme::is_dark() as usize];
                    if let Some(t) = wm {
                        let h = 20.0;
                        let w = h * t.size_vec2().x / t.size_vec2().y;
                        ui.add(egui::Image::new((t.id(), vec2(w, h))));
                    } else {
                        ui.label(RichText::new("SPEAK2MUCH").size(16.0).strong().color(TEXT()));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if super::theme::icon_button(ui, Icon::Gear, false, false, self.pal.accent, crate::i18n::t("Options")).clicked() {
                            self.open_options(SettingsTab::Grid);
                        }
                        if self.update.is_some() {
                            let b = egui::Button::new(RichText::new(crate::i18n::t("Update available")).size(12.0).color(Color32::WHITE)).fill(ACCENT());
                            if ui.add(b).clicked() {
                                acts.push(Action::InstallUpdate);
                            }
                        }
                    });
                });
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG()).inner_margin(egui::Margin::symmetric(24.0, 18.0)))
            .show(ctx, |ui| {
                let w = ui.available_width().min(1000.0);
                ui.vertical_centered(|ui| {
                    ui.set_max_width(w);
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(crate::i18n::t("Your servers")).size(22.0).strong().color(TEXT()));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let b = egui::Button::new(RichText::new(format!("+  {}", crate::i18n::t("Add server"))).color(Color32::WHITE))
                                    .fill(ACCENT())
                                    .min_size(vec2(130.0, 32.0));
                                if ui.add(b).clicked() {
                                    acts.push(Action::OpenConnect);
                                }
                            });
                        });
                        ui.add_space(12.0);
                        let bms = self.s.bookmarks.clone();
                        if bms.is_empty() {
                            self.empty_home(ui, acts);
                            return;
                        }
                        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            for (i, b) in bms.iter().enumerate() {
                                self.server_row(ui, i, b, w, acts);
                                ui.add_space(8.0);
                            }
                            let mic = self.audio.shared.input_error.lock().clone();
                            let out = self.audio.shared.output_error.lock().clone();
                            for e in [mic, out].into_iter().flatten() {
                                ui.label(RichText::new(crate::tr!("Warning: {}", e)).color(AMBER()));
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
            ui.label(RichText::new(crate::i18n::t("No servers yet")).size(17.0).strong().color(TEXT()));
            ui.label(RichText::new(crate::i18n::t("Add the address a friend gave you, or your own server.")).color(DIM()));
            ui.add_space(12.0);
            let b = egui::Button::new(RichText::new(crate::i18n::t("Add server")).color(Color32::WHITE)).fill(ACCENT()).min_size(vec2(180.0, 34.0));
            if ui.add(b).clicked() {
                acts.push(Action::OpenConnect);
            }
        });
    }

    fn server_row(&mut self, ui: &mut egui::Ui, idx: usize, b: &Bookmark, w: f32, acts: &mut Vec<Action>) {
        let key = key_of(b);
        let time = ui.input(|i| i.time);
        let (rect, resp) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::click());
        let entry = self.dir.get(&key);
        let info = entry.and_then(|e| e.info.clone());
        let offline = entry.map(|e| e.offline).unwrap_or(false);
        let ping = entry.and_then(|e| e.ping);
        let logo = entry.and_then(|e| e.logo.as_ref()).map(|t| t.id()).or(self.server_logo.as_ref().map(|t| t.id()));
        let banner = entry.and_then(|e| e.banner.as_ref()).map(|bn| (bn.frame(time).id(), bn.frame(time).size_vec2(), bn.animated()));
        let hov = resp.hovered();
        let p = ui.painter().clone();
        p.rect(rect, Rounding::same(6.0), if hov { CARD_HI() } else { PANEL() }, Stroke::new(1.0_f32, if hov { ACCENT() } else { LINE() }));

        // logo
        let lr = Rect::from_min_size(rect.min + vec2(14.0, 16.0), vec2(72.0, 72.0));
        p.rect_filled(lr, Rounding::same(5.0), CARD());
        if let Some(id) = logo {
            p.image(id, lr.shrink(2.0), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), if offline { Color32::from_white_alpha(110) } else { Color32::WHITE });
        }

        // right-hand block: buttons + stats
        let btn_w = 92.0;
        let right = rect.right() - 14.0;
        let connect_r = Rect::from_min_size(pos2(right - btn_w, rect.bottom() - 16.0 - 30.0), vec2(btn_w, 30.0));
        let edit_r = Rect::from_min_size(pos2(connect_r.left() - 8.0 - 70.0, connect_r.top()), vec2(70.0, 30.0));
        // banner
        let show_banner = w > 720.0;
        let banner_w = if show_banner { 220.0 } else { 0.0 };
        let br = Rect::from_min_size(pos2(edit_r.left() - 16.0 - banner_w, rect.top() + 12.0), vec2(banner_w, ROW_H - 24.0));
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
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(40));
                }
            } else {
                p.text(br.center(), egui::Align2::CENTER_CENTER, crate::i18n::t("no banner"), egui::FontId::proportional(11.0), FAINT());
            }
        }

        // text block
        let tx = lr.right() + 16.0;
        let text_w = (if show_banner { br.left() } else { edit_r.left() }) - tx - 12.0;
        let name = if !b.label.is_empty() {
            b.label.clone()
        } else {
            info.as_ref().map(|i| i.name.clone()).unwrap_or_else(|| key.clone())
        };
        p.text(pos2(tx, rect.top() + 24.0), egui::Align2::LEFT_CENTER, super::main_view::short(&name, 40), egui::FontId::proportional(16.0), TEXT());
        let desc = match (&info, offline) {
            (_, true) => crate::i18n::t("Offline or unreachable").to_string(),
            (Some(i), _) if !i.description.is_empty() => i.description.clone(),
            (Some(_), _) => key.clone(),
            (None, _) => crate::i18n::t("Checking…").to_string(),
        };
        let g = p.layout(desc, egui::FontId::proportional(12.5), DIM(), text_w.max(60.0));
        let g_h = g.size().y.min(34.0);
        p.with_clip_rect(Rect::from_min_size(pos2(tx, rect.top() + 36.0), vec2(text_w.max(60.0), g_h)))
            .galley(pos2(tx, rect.top() + 36.0), g, DIM());
        // tags
        let mut x = tx;
        if let Some(i) = &info {
            for t in i.tags.iter().take(4) {
                let gal = p.layout_no_wrap(t.clone(), egui::FontId::proportional(11.0), DIM());
                let r = Rect::from_min_size(pos2(x, rect.bottom() - 26.0), vec2(gal.size().x + 14.0, 18.0));
                if r.right() > tx + text_w {
                    break;
                }
                p.rect(r, Rounding::same(3.0), CARD(), Stroke::new(1.0_f32, LINE()));
                p.galley(pos2(r.left() + 7.0, r.center().y - gal.size().y / 2.0), gal, DIM());
                x = r.right() + 6.0;
            }
        }

        // stats above the buttons
        let stats_y = rect.top() + 24.0;
        let mut sx = right;
        if let Some(ms) = ping {
            let col = if ms < 60 { GREEN() } else if ms < 150 { AMBER() } else { RED() };
            let r = p.text(pos2(sx, stats_y), egui::Align2::RIGHT_CENTER, format!("{ms} ms"), egui::FontId::proportional(12.0), col);
            sx = r.left() - 12.0;
        }
        if let Some(i) = &info {
            let r = p.text(pos2(sx, stats_y), egui::Align2::RIGHT_CENTER, format!("{}/{}", i.online, i.max), egui::FontId::proportional(12.0), TEXT());
            icons::paint(&p, Rect::from_center_size(pos2(r.left() - 10.0, stats_y), vec2(13.0, 13.0)), Icon::User, DIM());
            if i.has_password {
                icons::paint(&p, Rect::from_center_size(pos2(r.left() - 30.0, stats_y), vec2(12.0, 12.0)), Icon::Lock, AMBER());
            }
        } else if offline {
            p.text(pos2(sx, stats_y), egui::Align2::RIGHT_CENTER, crate::i18n::t("offline"), egui::FontId::proportional(12.0), RED());
        }

        // buttons
        let mut c = ui.child_ui(edit_r, Layout::left_to_right(Align::Center), None);
        if c.add(egui::Button::new(crate::i18n::t("Edit")).min_size(edit_r.size())).clicked() {
            self.edit_server(idx);
        }
        let mut c = ui.child_ui(connect_r, Layout::left_to_right(Align::Center), None);
        let busy = self.connecting.is_some();
        let go = c
            .add_enabled(!busy, egui::Button::new(RichText::new(crate::i18n::t("Connect")).color(Color32::WHITE)).fill(ACCENT()).min_size(connect_r.size()))
            .clicked();
        if go || (resp.double_clicked() && !busy) {
            if !self.s.reduce_motion {
                self.transition = Some(Transition { start: Instant::now(), from: rect, key: key.clone() });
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
