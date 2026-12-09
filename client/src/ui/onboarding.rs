//! First-run walkthrough: what the app is, how it works, look & language,
//! nickname + microphone, and the first server.
#![allow(deprecated)]

use super::app::*;
use super::icons::{self, Icon};
use super::settings_view::device_combo;
use super::theme::{self, *};
use crate::config::Bookmark;
use eframe::egui::{
    self, pos2, vec2, Align, Color32, Layout, Rect, RichText, Rounding, Sense, Stroke,
};
use s2m_proto::DEFAULT_PORT;
use std::sync::atomic::Ordering;

const STEPS: u8 = 6;

impl App {
    pub fn onboarding(&mut self, ctx: &egui::Context, step: u8, _acts: &mut Vec<Action>) {
        if self.onboard_server.is_none() {
            self.onboard_server = Some(Bookmark {
                port: DEFAULT_PORT,
                ..Default::default()
            });
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG()))
            .show(ctx, |ui| {
                let full = ui.available_rect_before_wrap();
                let card_w = full.width().min(620.0) - 40.0;
                let card_h = full.height().min(520.0) - 40.0;
                let card = Rect::from_center_size(full.center(), vec2(card_w, card_h));
                ui.painter().rect(
                    card,
                    Rounding::same(8.0),
                    PANEL(),
                    Stroke::new(1.0_f32, LINE()),
                );
                let inner = card.shrink(28.0);
                let foot_h = 40.0;
                let body =
                    Rect::from_min_max(inner.min, pos2(inner.max.x, inner.max.y - foot_h - 10.0));
                let mut b = ui.child_ui(body, Layout::top_down(Align::Min), None);
                match step {
                    0 => self.ob_welcome(&mut b),
                    1 => self.ob_how(&mut b),
                    2 => self.ob_look(&mut b),
                    3 => self.ob_you(&mut b),
                    4 => self.ob_keys(&mut b),
                    _ => self.ob_server(&mut b),
                }
                // footer: step dots + back / next
                let foot = Rect::from_min_max(pos2(inner.min.x, inner.max.y - foot_h), inner.max);
                let p = ui.painter();
                for i in 0..STEPS {
                    let c = pos2(foot.left() + 9.0 + i as f32 * 22.0, foot.center().y);
                    if i == step {
                        p.rect_filled(
                            Rect::from_center_size(c, vec2(18.0, 6.0)),
                            Rounding::same(3.0),
                            ACCENT(),
                        );
                    } else {
                        p.circle_filled(c, 3.0, if i < step { ACCENT() } else { LINE() });
                    }
                }
                let mut f = ui.child_ui(foot, Layout::right_to_left(Align::Center), None);
                let last = step + 1 >= STEPS;
                let can_next = step != 3 || !self.s.nickname.trim().is_empty();
                let next_label = if last {
                    let has = self
                        .onboard_server
                        .as_ref()
                        .map(|b| !b.host.trim().is_empty())
                        .unwrap_or(false);
                    if has {
                        crate::i18n::t("Finish")
                    } else {
                        crate::i18n::t("Skip for now")
                    }
                } else if step == 0 {
                    crate::i18n::t("Get started")
                } else {
                    crate::i18n::t("Next")
                };
                let next = f.add_enabled(
                    can_next,
                    egui::Button::new(RichText::new(next_label).color(Color32::WHITE))
                        .fill(ACCENT())
                        .min_size(vec2(130.0, 34.0)),
                );
                if step > 0
                    && f.add(egui::Button::new(crate::i18n::t("Back")).min_size(vec2(90.0, 34.0)))
                        .clicked()
                {
                    self.page = Page::Onboarding(step - 1);
                }
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter))
                    && can_next
                    && step != 5
                    && self.capturing_hotkey.is_none();
                if next.clicked() || enter {
                    if last {
                        self.finish_onboarding();
                    } else {
                        self.page = Page::Onboarding(step + 1);
                    }
                }
            });
    }

    fn finish_onboarding(&mut self) {
        if let Some(mut b) = self.onboard_server.take() {
            if !b.host.trim().is_empty() {
                b.host = b.host.trim().to_string();
                b.nickname = self.s.nickname.clone();
                self.s.bookmarks.push(b);
            }
        }
        self.s.onboarded = true;
        self.page = Page::Home;
    }

    fn ob_title(ui: &mut egui::Ui, title: &str, sub: &str) {
        ui.label(RichText::new(title).size(24.0).strong().color(TEXT()));
        ui.add_space(4.0);
        ui.label(RichText::new(sub).size(14.0).color(DIM()));
        ui.add_space(18.0);
    }

    fn ob_welcome(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(10.0);
            if let Some(t) = &self.mascot {
                ui.add(egui::Image::new((t.id(), vec2(140.0, 140.0))));
            }
            ui.add_space(12.0);
            if let Some(t) = &self.wordmark[theme::is_dark() as usize] {
                let w = 300.0;
                ui.add(egui::Image::new((t.id(), vec2(w, w * t.size_vec2().y / t.size_vec2().x))));
            } else {
                ui.label(RichText::new("SPEAK2MUCH").size(26.0).strong().color(TEXT()));
            }
            ui.add_space(6.0);
            ui.label(
                RichText::new(crate::i18n::t("Voice chat for gaming groups: light on your PC, rooms on your own server, and screen sharing built in."))
                    .size(14.0)
                    .color(DIM()),
            );
        });
    }

    fn ob_how(&mut self, ui: &mut egui::Ui) {
        Self::ob_title(
            ui,
            crate::i18n::t("How it works"),
            crate::i18n::t("Three things to know."),
        );
        let items = [
            (Icon::Server, "Servers hold the rooms", "A friend (or you) runs a server. Add its address and you see its rooms."),
            (Icon::Mic, "Talk your way", "Voice activation or push-to-talk, with noise suppression."),
            (Icon::Live, "Share your screen", "Go live in a room; friends watch directly from your PC, or through the server when that fails."),
        ];
        for (ic, t, d) in items {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                ui.painter()
                    .rect_filled(r, Rounding::same(5.0), ACCENT_BG());
                icons::paint(ui.painter(), r.shrink(10.0), ic, ACCENT());
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(crate::i18n::t(t))
                            .size(15.0)
                            .strong()
                            .color(TEXT()),
                    );
                    ui.add(
                        egui::Label::new(RichText::new(crate::i18n::t(d)).size(13.0).color(DIM()))
                            .wrap(),
                    );
                });
            });
            ui.add_space(14.0);
        }
    }

    fn ob_look(&mut self, ui: &mut egui::Ui) {
        Self::ob_title(
            ui,
            crate::i18n::t("Pick your look"),
            crate::i18n::t("You can change this later in Options."),
        );
        let w = (ui.available_width() - 16.0) / 2.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            for dark in [false, true] {
                let (r, resp) = ui.allocate_exact_size(vec2(w, 150.0), Sense::click());
                let (bg, panel, card, text) = if dark {
                    (
                        Color32::from_rgb(0x1E, 0x1E, 0x1E),
                        Color32::from_rgb(0x25, 0x25, 0x26),
                        Color32::from_rgb(0x3A, 0x3A, 0x3A),
                        Color32::from_rgb(0xE3, 0xE3, 0xE3),
                    )
                } else {
                    (
                        Color32::from_rgb(0xF0, 0xF0, 0xF0),
                        Color32::WHITE,
                        Color32::from_rgb(0xD6, 0xD6, 0xD6),
                        Color32::from_rgb(0x1F, 0x1F, 0x1F),
                    )
                };
                let sel = self.s.dark_theme == dark;
                let p = ui.painter();
                p.rect(
                    r,
                    Rounding::same(6.0),
                    bg,
                    Stroke::new(
                        if sel { 2.0_f32 } else { 1.0_f32 },
                        if sel { ACCENT() } else { LINE() },
                    ),
                );
                // tiny preview of the server view
                let pv = r.shrink(12.0);
                let side = Rect::from_min_size(pv.min, vec2(pv.width() * 0.32, pv.height() - 26.0));
                p.rect_filled(side, Rounding::same(3.0), panel);
                for i in 0..4 {
                    p.rect_filled(
                        Rect::from_min_size(
                            side.min + vec2(6.0, 8.0 + i as f32 * 14.0),
                            vec2(side.width() - 20.0 - (i % 2) as f32 * 14.0, 6.0),
                        ),
                        Rounding::same(2.0),
                        card,
                    );
                }
                let chat_x = side.right() + 8.0;
                p.rect_filled(
                    Rect::from_min_size(pos2(chat_x, pv.top() + 8.0), vec2(70.0, 16.0)),
                    Rounding::same(4.0),
                    card,
                );
                p.rect_filled(
                    Rect::from_min_size(pos2(pv.right() - 76.0, pv.top() + 32.0), vec2(76.0, 16.0)),
                    Rounding::same(4.0),
                    if dark {
                        Color32::from_rgb(0x37, 0x8E, 0xF0)
                    } else {
                        Color32::from_rgb(0x14, 0x73, 0xE6)
                    },
                );
                p.rect_filled(
                    Rect::from_min_size(pos2(chat_x, pv.top() + 56.0), vec2(90.0, 16.0)),
                    Rounding::same(4.0),
                    card,
                );
                p.text(
                    pos2(pv.left(), pv.bottom() - 8.0),
                    egui::Align2::LEFT_CENTER,
                    if dark {
                        crate::i18n::t("Dark")
                    } else {
                        crate::i18n::t("Light")
                    },
                    egui::FontId::proportional(14.0),
                    text,
                );
                if resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.s.set_theme(if dark {
                        crate::config::ThemeKind::Dark
                    } else {
                        crate::config::ThemeKind::Light
                    });
                }
            }
        });
        ui.add_space(20.0);
        ui.label(
            RichText::new(crate::i18n::t("Language"))
                .size(13.0)
                .color(DIM()),
        );
        ui.add_space(4.0);
        let opts: Vec<(&str, &str)> = crate::i18n::LOCALES
            .iter()
            .map(|l| (l.code, l.name))
            .collect();
        let mut sel = opts
            .iter()
            .find(|(c, _)| *c == self.s.language)
            .map(|(c, _)| *c)
            .unwrap_or("en");
        if theme::pills(ui, &mut sel, &opts, self.pal.accent) {
            self.s.language = sel.to_string();
        }
    }

    fn ob_you(&mut self, ui: &mut egui::Ui) {
        Self::ob_title(
            ui,
            crate::i18n::t("About you"),
            crate::i18n::t("How others see and hear you."),
        );
        self.photo_editor(ui);
        ui.add_space(10.0);
        ui.label(
            RichText::new(crate::i18n::t("Nickname"))
                .size(13.0)
                .color(DIM()),
        );
        let r = ui.add(
            egui::TextEdit::singleline(&mut self.s.nickname)
                .char_limit(32)
                .desired_width(f32::INFINITY)
                .margin(vec2(8.0, 7.0)),
        );
        if self.s.nickname.is_empty() {
            r.request_focus();
        }
        ui.add_space(16.0);
        ui.label(
            RichText::new(crate::i18n::t("Microphone"))
                .size(13.0)
                .color(DIM()),
        );
        let (ins, _) = self.devices.clone();
        let (def_in, _) = self.default_devices.clone();
        device_combo(ui, "ob_in", &mut self.s.input_device, &ins, &def_in);
        ui.add_space(8.0);
        ui.label(
            RichText::new(crate::i18n::t("Say something — the bar should move."))
                .size(12.0)
                .color(FAINT()),
        );
        let talking = self.audio.shared.self_talking.load(Ordering::Relaxed);
        theme::level_meter(
            ui,
            self.audio.shared.level_db(),
            None,
            talking,
            self.pal.accent,
            ui.available_width() - 4.0,
        );
        if let Some(e) = self.audio.shared.input_error.lock().clone() {
            ui.label(RichText::new(crate::tr!("Warning: {}", e)).color(AMBER()));
        }
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(50));
    }

    fn ob_keys(&mut self, ui: &mut egui::Ui) {
        Self::ob_title(
            ui,
            crate::i18n::t("How do you talk?"),
            crate::i18n::t("Pick one; you can change it in Options → Voice."),
        );
        let w = (ui.available_width() - 16.0) / 2.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            for (ptt, ic, title, desc) in [
                (
                    false,
                    Icon::Mic,
                    "Voice activation",
                    "The mic opens when you speak. Easiest.",
                ),
                (
                    true,
                    Icon::Keyboard,
                    "Push to talk",
                    "Hold a key to speak. Quiet rooms, no surprises.",
                ),
            ] {
                let sel = self.s.ptt == ptt;
                let (r, resp) = ui.allocate_exact_size(vec2(w, 110.0), Sense::click());
                let p = ui.painter();
                p.rect(
                    r,
                    Rounding::same(6.0),
                    if sel { ACCENT_BG() } else { CARD() },
                    Stroke::new(
                        if sel { 2.0_f32 } else { 1.0_f32 },
                        if sel { ACCENT() } else { LINE() },
                    ),
                );
                icons::paint(
                    p,
                    Rect::from_min_size(r.min + vec2(14.0, 14.0), vec2(22.0, 22.0)),
                    ic,
                    if sel { ACCENT() } else { DIM() },
                );
                p.text(
                    r.min + vec2(14.0, 52.0),
                    egui::Align2::LEFT_CENTER,
                    crate::i18n::t(title),
                    egui::FontId::proportional(15.0),
                    TEXT(),
                );
                let g = p.layout(
                    crate::i18n::t(desc).to_string(),
                    egui::FontId::proportional(12.0),
                    DIM(),
                    w - 28.0,
                );
                p.galley(r.min + vec2(14.0, 66.0), g, DIM());
                if resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.s.ptt = ptt;
                    self.s.vad = !ptt;
                }
            }
        });
        ui.add_space(16.0);
        if self.s.ptt {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(crate::i18n::t("Push-to-talk key"))
                        .size(13.0)
                        .color(DIM()),
                );
                self.hotkey_binder(ui, crate::config::HotkeyAction::PushToTalk);
            });
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(crate::i18n::t("Key to mute/unmute the mic"))
                    .size(13.0)
                    .color(DIM()),
            );
            self.hotkey_binder(ui, crate::config::HotkeyAction::ToggleMic);
        });
        ui.add_space(8.0);
        ui.label(
            RichText::new(crate::i18n::t(
                "Keys work in any window, also in game. Mouse side buttons too.",
            ))
            .size(12.0)
            .color(FAINT()),
        );
    }

    fn ob_server(&mut self, ui: &mut egui::Ui) {
        Self::ob_title(
            ui,
            crate::i18n::t("Add your first server"),
            crate::i18n::t(
                "Got an address from a friend? Put it here. You can also do this later.",
            ),
        );
        let b = self.onboard_server.as_mut().unwrap();
        ui.label(
            RichText::new(crate::i18n::t("Address (IP or domain)"))
                .size(13.0)
                .color(DIM()),
        );
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut b.host)
                    .hint_text("voice.example.com")
                    .desired_width(ui.available_width() - 90.0)
                    .margin(vec2(8.0, 7.0)),
            );
            ui.add(
                egui::DragValue::new(&mut b.port)
                    .range(1..=65535)
                    .prefix(":"),
            );
        });
        ui.add_space(10.0);
        ui.label(
            RichText::new(crate::i18n::t("Name (optional)"))
                .size(13.0)
                .color(DIM()),
        );
        ui.add(
            egui::TextEdit::singleline(&mut b.label)
                .desired_width(f32::INFINITY)
                .margin(vec2(8.0, 7.0)),
        );
        ui.add_space(10.0);
        ui.label(
            RichText::new(crate::i18n::t("Server password (if any)"))
                .size(13.0)
                .color(DIM()),
        );
        ui.add(
            egui::TextEdit::singleline(&mut b.server_password)
                .password(true)
                .desired_width(f32::INFINITY)
                .margin(vec2(8.0, 7.0)),
        );
    }
}
