//! Inside a server: room column on the left (header, room tree with spacers,
//! voice panel at the bottom) and, on the right, the live stage on top with a
//! drag bar, and the chat as message bubbles below.
#![allow(deprecated)]

use super::app::*;
use super::icons::{self, Icon};
use super::theme::{self, *};
use eframe::egui::{
    self, pos2, vec2, Align, Color32, Layout, Rect, RichText, Rounding, Sense, Stroke,
};
use s2m_proto::*;
use std::sync::atomic::Ordering;

const ROW: f32 = 36.0;
const INDENT: f32 = 16.0;
const TRANSITION: f32 = 0.4;

impl App {
    pub fn draw(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        self.back_closes_windows();
        // phones: keep the part under the on-screen keyboard free, so what you type stays visible
        #[cfg(target_os = "android")]
        {
            let kb = crate::android::keyboard_height() / ctx.pixels_per_point();
            if kb > 1.0 {
                egui::TopBottomPanel::bottom("keyboard_space")
                    .exact_height(kb)
                    .frame(egui::Frame::none().fill(PANEL_SOLID()))
                    .show(ctx, |_| {});
            }
        }
        if self.fullscreen && self.stage_tiles().is_empty() {
            // the last live ended while in fullscreen
            self.fullscreen = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
        if self.fullscreen && self.sess.is_some() {
            egui::CentralPanel::default()
                .frame(egui::Frame::none().fill(Color32::BLACK))
                .show(ctx, |ui| {
                    self.stage_view(ui, acts, true);
                });
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.fullscreen = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            }
            self.overlays(ctx, acts);
            return;
        }
        if self.reconnect.is_some() && self.sess.is_none() {
            self.reconnect_screen(ctx);
            self.overlays(ctx, acts);
            return;
        }
        match self.page {
            Page::Onboarding(step) => self.onboarding(ctx, step, acts),
            Page::Server if self.sess.is_some() => {
                // Ctrl+K opens search even while typing in the message box
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K)) {
                    self.search = if self.search.is_some() {
                        None
                    } else {
                        Some((String::new(), None))
                    };
                }
                self.server_view(ctx, acts)
            }
            _ => self.home(ctx, acts),
        }
        self.transition_overlay(ctx);
        self.options_window(ctx);
        self.overlays(ctx, acts);
    }

    fn overlays(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        self.dialogs(ctx, acts);
        self.room_window(ctx, acts);
        self.admin_window(ctx, acts);
        self.bot_token_ui(ctx);
        self.draft_window(ctx, acts);
        self.profile_card(ctx, acts);
        self.lightbox_window(ctx);
        self.details_window(ctx);
        self.alerts_ui(ctx);
        // computers in a server: friends' conversations are in the chat dock
        if self.sess.is_none() || pages_in_list(ctx) {
            self.popups_ui(ctx);
        }
        self.backup_notice_ui(ctx);
        self.confirm_clear_ui(ctx);
        self.status_editor(ctx);
        self.search_ui(ctx, acts);
        self.key_changed_ui(ctx);
        self.profile_dialogs(ctx);
        self.enter_anim_ui(ctx);
        self.draw_toasts(ctx);
    }

    /// Phones: "back" closes the window on top before it goes back a page.
    fn back_closes_windows(&mut self) {
        if !self.back || self.options.is_some() {
            return; // nothing pressed, or Options handles it itself
        }
        let closed = if self.lightbox.take().is_some()
            || self.profile.take().is_some()
            || self.search.take().is_some()
            || self.status_edit.take().is_some()
            || self.bot_token.take().is_some()
            || self.invite_ask.take().is_some()
            || self.ban_form.take().is_some()
            || self.key_form.take().is_some()
            || self.draft.take().is_some()
            || self.room_form.take().is_some()
            || self.admin.take().is_some()
            || self.connect_form.take().is_some()
        {
            true
        } else if self.fullscreen {
            self.fullscreen = false;
            true
        } else {
            false
        };
        if closed {
            self.back = false;
        }
    }

    /// Search rooms, people and old messages (Ctrl+K).
    fn search_ui(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        let Some((mut q, results)) = self.search.clone() else {
            return;
        };
        let Some(s) = self.sess.as_ref() else {
            self.search = None;
            return;
        };
        let ql = q.trim().to_lowercase();
        // rooms and people are found here; messages come from the server
        let rooms: Vec<(u32, String, RoomKind)> = if ql.is_empty() {
            vec![]
        } else {
            let mut v: Vec<_> = s
                .channels
                .values()
                .filter(|c| {
                    spacer_kind(&c.name).is_none() && c.shown().to_lowercase().contains(&ql)
                })
                .map(|c| (c.id, c.shown().to_string(), c.kind))
                .collect();
            v.sort_by(|a, b| a.1.cmp(&b.1));
            v.truncate(6);
            v
        };
        let people: Vec<(u32, String, u32)> = if ql.is_empty() {
            vec![]
        } else {
            s.clients
                .values()
                .filter(|c| c.nickname.to_lowercase().contains(&ql))
                .take(6)
                .map(|c| (c.id, c.nickname.clone(), c.channel_id))
                .collect()
        };
        let room_name = |id: u32| {
            s.channels
                .get(&id)
                .map(|c| c.shown().to_string())
                .unwrap_or_default()
        };
        let msgs: Vec<(ChatScope, ChatMessage)> = match &results {
            Some((rq, hits)) if rq.trim().to_lowercase() == ql => hits.clone(),
            _ => vec![],
        };
        let names: Vec<String> = msgs
            .iter()
            .map(|(sc, _)| match sc {
                ChatScope::Channel(c) => room_name(*c),
                _ => crate::i18n::t("Server chat").to_string(),
            })
            .collect();
        let accent = self.pal.accent;
        let mut close = false;
        let mut pick: Option<Action> = None;
        let mut profile: Option<u32> = None;
        let mut to_server = false;
        egui::Area::new(egui::Id::new("search_dim"))
            .order(egui::Order::Middle)
            .fixed_pos(pos2(0.0, 0.0))
            .show(ctx, |ui| {
                let r = ctx.screen_rect();
                if ui.allocate_rect(r, Sense::click()).clicked() {
                    close = true;
                }
                ui.painter()
                    .rect_filled(r, Rounding::ZERO, Color32::from_black_alpha(110));
            });
        egui::Area::new(egui::Id::new("search"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_TOP, vec2(0.0, 70.0))
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(PANEL_SOLID())
                    .stroke(Stroke::new(1.0_f32, LINE()))
                    .rounding(Rounding::same(10.0))
                    .inner_margin(egui::Margin::same(14.0))
                    .shadow(egui::epaint::Shadow {
                        offset: vec2(0.0, 8.0),
                        blur: 24.0,
                        spread: 0.0,
                        color: Color32::from_black_alpha(100),
                    })
                    .show(ui, |ui| {
                        ui.set_width(560.0);
                        ui.horizontal(|ui| {
                            icons::icon(ui, Icon::Search, 18.0, DIM());
                            let te = ui.add(
                                egui::TextEdit::singleline(&mut q)
                                    .hint_text(crate::i18n::t("Search rooms, people and messages…"))
                                    .font(egui::FontId::proportional(16.0))
                                    .frame(false)
                                    .desired_width(f32::INFINITY),
                            );
                            te.request_focus();
                        });
                        ui.separator();
                        let section = |ui: &mut egui::Ui, t: &str| {
                            ui.add_space(4.0);
                            ui.label(RichText::new(t).size(11.0).strong().color(FAINT()));
                        };
                        // the list's height, so the box opens at the right size straight away
                        let est = rooms.len() as f32 * 30.0
                            + people.len() as f32 * 30.0
                            + msgs.len().max(1) as f32 * 52.0
                            + 3.0 * 26.0;
                        egui::ScrollArea::vertical()
                            .max_height(420.0)
                            .min_scrolled_height(est.min(420.0))
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                if !rooms.is_empty() {
                                    section(ui, crate::i18n::t("ROOMS"));
                                    for (id, name, kind) in &rooms {
                                        if menu_item(ui, kind_icon(*kind), name, TEXT()) {
                                            pick = Some(
                                                if kind.is_text()
                                                    || matches!(
                                                        kind,
                                                        RoomKind::Forum
                                                            | RoomKind::Files
                                                            | RoomKind::Info
                                                    )
                                                {
                                                    Action::ViewRoom(*id)
                                                } else {
                                                    Action::Join(*id)
                                                },
                                            );
                                        }
                                    }
                                }
                                if !people.is_empty() {
                                    section(ui, crate::i18n::t("PEOPLE"));
                                    for (id, name, ch) in &people {
                                        if menu_item(
                                            ui,
                                            Icon::User,
                                            &format!("{name}  ·  {}", room_name(*ch)),
                                            TEXT(),
                                        ) {
                                            profile = Some(*id);
                                        }
                                    }
                                }
                                if ql.chars().count() >= 2 {
                                    section(ui, crate::i18n::t("MESSAGES"));
                                    if msgs.is_empty() {
                                        let waiting = self.search_sent.trim().to_lowercase() == ql
                                            && results
                                                .as_ref()
                                                .map(|r| r.0.trim().to_lowercase() != ql)
                                                .unwrap_or(true);
                                        ui.label(
                                            RichText::new(if waiting {
                                                crate::i18n::t("Searching…")
                                            } else {
                                                crate::i18n::t("No messages found")
                                            })
                                            .size(12.5)
                                            .color(DIM()),
                                        );
                                    }
                                    for ((sc, m), place) in msgs.iter().zip(&names) {
                                        let r = egui::Frame::none()
                                            .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                                            .show(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(&m.from_name)
                                                            .size(12.5)
                                                            .strong()
                                                            .color(accent),
                                                    );
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "· {place} · {}",
                                                            super::chat::local(m.ts)
                                                                .format("%d/%m %H:%M")
                                                        ))
                                                        .size(11.5)
                                                        .color(FAINT()),
                                                    );
                                                });
                                                ui.label(
                                                    RichText::new(short(&m.text, 140))
                                                        .size(13.0)
                                                        .color(TEXT()),
                                                );
                                            });
                                        let resp = ui.interact(
                                            r.response.rect,
                                            ui.id().with(("hit", m.id)),
                                            Sense::click(),
                                        );
                                        if resp.hovered() {
                                            ui.painter().rect_stroke(
                                                r.response.rect,
                                                Rounding::same(6.0),
                                                Stroke::new(1.0_f32, accent),
                                            );
                                        }
                                        if resp.clicked() {
                                            match sc {
                                                ChatScope::Channel(c) => {
                                                    pick = Some(Action::ViewRoom(*c))
                                                }
                                                _ => to_server = true,
                                            }
                                        }
                                    }
                                }
                            });
                    });
            });
        // ask the server once the typing pauses
        let now = ctx.input(|i| i.time);
        let typed_id = egui::Id::new("search_typed");
        let prev: Option<(String, f64)> = ctx.data(|d| d.get_temp(typed_id));
        let since = match prev {
            Some((pq, t)) if pq == q => t,
            _ => {
                ctx.data_mut(|d| d.insert_temp(typed_id, (q.clone(), now)));
                now
            }
        };
        if q.trim().chars().count() >= 2 && self.search_sent != q {
            let idle = now - since > 0.35;
            if idle {
                self.search_sent = q.clone();
                self.send(ClientMsg::Search {
                    query: q.trim().to_string(),
                });
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(400));
            }
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if let Some(a) = pick {
            acts.push(a);
            close = true;
        }
        if to_server {
            self.open_server_chat();
            close = true;
        }
        if let Some(id) = profile {
            self.profile = Some((id, ctx.screen_rect().center() - vec2(150.0, 150.0)));
            close = true;
        }
        self.search = if close { None } else { Some((q, results)) };
    }

    /// "Set a status": a line of text, a few ready ones, and how long it stays.
    fn status_editor(&mut self, ctx: &egui::Context) {
        let Some((mut text, mut minutes)) = self.status_edit.clone() else {
            return;
        };
        let accent = self.pal.accent;
        let mut done: Option<bool> = None;
        egui::Area::new(egui::Id::new("status_edit"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::LEFT_BOTTOM, vec2(14.0, -150.0))
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(PANEL_SOLID())
                    .stroke(Stroke::new(1.0_f32, LINE()))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::same(14.0))
                    .shadow(egui::epaint::Shadow {
                        offset: vec2(0.0, 6.0),
                        blur: 18.0,
                        spread: 0.0,
                        color: Color32::from_black_alpha(90),
                    })
                    .show(ui, |ui| {
                        ui.set_width(300.0);
                        ui.label(
                            RichText::new(crate::i18n::t("Set a status"))
                                .size(15.0)
                                .strong()
                                .color(TEXT()),
                        );
                        ui.add_space(6.0);
                        let te = ui.add(
                            egui::TextEdit::singleline(&mut text)
                                .hint_text(crate::i18n::t("What are you up to?"))
                                .desired_width(f32::INFINITY)
                                .char_limit(60),
                        );
                        te.request_focus();
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            for p in ["In a meeting", "Busy", "Back soon", "Streaming", "Studying"]
                            {
                                if ui.small_button(crate::i18n::t(p)).clicked() {
                                    text = crate::i18n::t(p).to_string();
                                }
                            }
                        });
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(crate::i18n::t("Clear after"))
                                .size(12.0)
                                .color(DIM()),
                        );
                        theme::pills(
                            ui,
                            &mut minutes,
                            &[
                                (30, "30 min"),
                                (60, "1 h"),
                                (240, "4 h"),
                                (0, crate::i18n::t("Never")),
                            ],
                            accent,
                        );
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(crate::i18n::t("Save")).color(Color32::WHITE),
                                    )
                                    .fill(accent),
                                )
                                .clicked()
                                || ui.input(|i| i.key_pressed(egui::Key::Enter))
                            {
                                done = Some(true);
                            }
                            if ui.button(crate::i18n::t("Clear status")).clicked() {
                                text.clear();
                                done = Some(true);
                            }
                            if ui.button(crate::i18n::t("Cancel")).clicked() {
                                done = Some(false);
                            }
                        });
                    });
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            done = Some(false);
        }
        match done {
            Some(true) => {
                self.status_edit = None;
                self.set_status(text, minutes);
            }
            Some(false) => self.status_edit = None,
            None => self.status_edit = Some((text, minutes)),
        }
    }

    /// The server's identity changed: say so plainly and let the person decide.
    fn key_changed_ui(&mut self, ctx: &egui::Context) {
        let Some((bm, hex)) = self.key_changed.clone() else {
            return;
        };
        let fp = {
            let b: Vec<u8> = (0..hex.len() / 2)
                .filter_map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok())
                .collect();
            s2m_proto::secure::fingerprint(&b)
        };
        let mut close = false;
        let mut trust = false;
        egui::Area::new(egui::Id::new("key_changed"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(PANEL_SOLID())
                    .stroke(Stroke::new(1.5_f32, AMBER()))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::same(18.0))
                    .show(ui, |ui| {
                        ui.set_max_width(420.0);
                        ui.horizontal(|ui| {
                            icons::icon(ui, Icon::Lock, 18.0, AMBER());
                            ui.label(RichText::new(crate::i18n::t("This server's identity changed")).size(15.5).strong().color(TEXT()));
                        });
                        ui.add_space(4.0);
                        ui.label(RichText::new(crate::tr!("{}:{} answered with a different security key than before. That's normal if the server was reinstalled or moved; otherwise someone may be pretending to be it.", bm.host, bm.port)).size(12.5).color(DIM()));
                        ui.add_space(4.0);
                        ui.label(RichText::new(crate::tr!("New key: {}", fp)).size(12.0).monospace().color(FAINT()));
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            if ui.add(egui::Button::new(RichText::new(crate::i18n::t("Connect anyway")).color(Color32::WHITE)).fill(AMBER())).clicked() {
                                trust = true;
                            }
                            if ui.button(crate::i18n::t("Cancel")).clicked() {
                                close = true;
                            }
                        });
                    });
            });
        if trust {
            self.trust_new_key();
        } else if close {
            self.key_changed = None;
        }
    }

    /// "Clear the whole chat?" — it can't be undone.
    fn confirm_clear_ui(&mut self, ctx: &egui::Context) {
        let Some(scope) = self.confirm_clear else {
            return;
        };
        let name = match scope {
            ChatScope::Server => crate::i18n::t("the server chat").to_string(),
            ChatScope::Channel(c) => self
                .sess
                .as_ref()
                .and_then(|s| s.channels.get(&c))
                .map(|r| r.shown().to_string())
                .unwrap_or_default(),
            ChatScope::Private(_) => String::new(),
        };
        let mut close = false;
        egui::Area::new(egui::Id::new("confirm_clear_dim"))
            .order(egui::Order::Middle)
            .fixed_pos(pos2(0.0, 0.0))
            .show(ctx, |ui| {
                let r = ctx.screen_rect();
                if ui.allocate_rect(r, Sense::click()).clicked() {
                    close = true;
                }
                ui.painter()
                    .rect_filled(r, Rounding::ZERO, Color32::from_black_alpha(110));
            });
        egui::Area::new(egui::Id::new("confirm_clear"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(PANEL_SOLID())
                    .stroke(Stroke::new(1.0_f32, LINE()))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::same(18.0))
                    .show(ui, |ui| {
                        ui.set_max_width(360.0);
                        ui.label(
                            RichText::new(crate::tr!("Clear all messages in {}?", name))
                                .size(15.0)
                                .strong()
                                .color(TEXT()),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(crate::i18n::t(
                                "Everyone loses the history of this chat. This can't be undone.",
                            ))
                            .size(12.0)
                            .color(DIM()),
                        );
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(crate::i18n::t("Clear chat"))
                                            .color(Color32::WHITE),
                                    )
                                    .fill(RED()),
                                )
                                .clicked()
                            {
                                self.send(ClientMsg::ClearChat { scope });
                                close = true;
                            }
                            if ui.button(crate::i18n::t("Cancel")).clicked() {
                                close = true;
                            }
                        });
                    });
            });
        if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.confirm_clear = None;
        }
    }

    /// Entering a server: the server's logo and name rise and fade while the view appears.
    fn enter_anim_ui(&mut self, ctx: &egui::Context) {
        let Some((start, key)) = self.enter_anim.clone() else {
            return;
        };
        const DUR: f32 = 1.1;
        let t = start.elapsed().as_secs_f32() / DUR;
        if t >= 1.0 {
            self.enter_anim = None;
            return;
        }
        let ease = |x: f32| 1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(3);
        let r = ctx.screen_rect();
        let p = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("enter_anim"),
        ));
        // the curtain lifts after a short hold
        let curtain = 1.0 - ease((t - 0.35) / 0.65);
        p.rect_filled(r, Rounding::ZERO, BG_SOLID().linear_multiply(curtain));
        // glow ring that grows
        let c = r.center() - vec2(0.0, 20.0);
        let g = ease(t / 0.8);
        let accent = self.pal.accent;
        p.circle_stroke(
            c,
            60.0 + 160.0 * g,
            Stroke::new(2.0_f32, accent.linear_multiply((1.0 - g) * 0.6)),
        );
        p.circle_filled(c, 70.0 + 30.0 * g, accent.linear_multiply(0.10 * (1.0 - g)));
        // logo: grows in, then fades with the curtain
        let appear = ease(t / 0.3);
        let fade = (1.0 - ease((t - 0.45) / 0.5)) * appear;
        let size = 84.0 * (0.8 + 0.25 * ease(t / 0.6));
        let logo = self
            .dir
            .get(&key)
            .and_then(|e| e.logo.as_ref())
            .map(|t| t.id())
            .or(self.server_logo.as_ref().map(|t| t.id()));
        if let Some(id) = logo {
            let lr = Rect::from_center_size(c, vec2(size, size));
            let mut shape = super::shell::textured(
                lr,
                Rounding::same(size * 0.18),
                id,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            );
            shape.fill = Color32::WHITE.linear_multiply(fade);
            p.add(shape);
        }
        let name = self
            .sess
            .as_ref()
            .map(|s| s.server_name.clone())
            .unwrap_or_default();
        p.text(
            c + vec2(0.0, size / 2.0 + 34.0 - 10.0 * ease(t / 0.6)),
            egui::Align2::CENTER_CENTER,
            name,
            super::markup::bold_font(22.0),
            TEXT().linear_multiply(fade),
        );
        ctx.request_repaint();
    }

    /// While reconnecting: a calm screen instead of the server list.
    fn reconnect_screen(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG()))
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.4);
                    ui.spinner();
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(crate::i18n::t("Reconnecting…"))
                            .size(16.0)
                            .color(TEXT()),
                    );
                    ui.label(
                        RichText::new(crate::i18n::t("You'll be back in your room in a moment"))
                            .size(12.0)
                            .color(DIM()),
                    );
                });
            });
    }

    /// "You were moved to the backup server" (only shown when it happens).
    fn backup_notice_ui(&mut self, ctx: &egui::Context) {
        if !self.backup_notice {
            return;
        }
        let accent = self.pal.accent;
        egui::Area::new(egui::Id::new("backup_notice"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_TOP, vec2(0.0, 70.0))
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(PANEL_SOLID())
                    .stroke(Stroke::new(1.0_f32, AMBER()))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::symmetric(18.0, 14.0))
                    .shadow(egui::epaint::Shadow { offset: vec2(0.0, 6.0), blur: 18.0, spread: 0.0, color: Color32::from_black_alpha(90) })
                    .show(ui, |ui| {
                        ui.set_max_width(380.0);
                        ui.horizontal(|ui| {
                            icons::icon(ui, Icon::Info, 18.0, AMBER());
                            ui.label(RichText::new(crate::i18n::t("You were redirected to the backup server")).size(14.5).strong().color(TEXT()));
                        });
                        ui.label(RichText::new(crate::i18n::t("The main server is down for now. Everything works as usual; you'll be moved back by yourself.")).size(12.0).color(DIM()));
                        ui.add_space(6.0);
                        if ui.add(egui::Button::new(RichText::new("OK").color(Color32::WHITE)).fill(accent)).clicked() {
                            self.backup_notice = false;
                        }
                    });
            });
    }

    /// The clicked server row grows until it fills the window, then fades out.
    fn transition_overlay(&mut self, ctx: &egui::Context) {
        let Some(tr) = &self.transition else { return };
        let t = tr.start.elapsed().as_secs_f32();
        let grow = (t / TRANSITION).min(1.0);
        let connected = self.page == Page::Server;
        // connection failed or is taking long: drop the overlay
        if (grow >= 1.0 && self.connecting.is_none() && !connected) || t > 8.0 {
            self.transition = None;
            return;
        }
        let fade = if connected && grow >= 1.0 {
            let since = t - TRANSITION;
            1.0 - (since / 0.25).clamp(0.0, 1.0)
        } else {
            1.0
        };
        if fade <= 0.0 {
            self.transition = None;
            return;
        }
        let e = 1.0 - (1.0 - grow).powi(3);
        let screen = ctx.screen_rect();
        let lerp = |a: f32, b: f32| a + (b - a) * e;
        let r = Rect::from_min_max(
            pos2(
                lerp(tr.from.min.x, screen.min.x),
                lerp(tr.from.min.y, screen.min.y),
            ),
            pos2(
                lerp(tr.from.max.x, screen.max.x),
                lerp(tr.from.max.y, screen.max.y),
            ),
        );
        let entry = self.dir.get(&tr.key);
        let banner = entry
            .and_then(|e| e.banner.as_ref())
            .map(|b| b.frame(ctx.input(|i| i.time)).id());
        let name = entry
            .and_then(|e| e.info.as_ref())
            .map(|i| i.name.clone())
            .unwrap_or_default();
        let p = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("dive"),
        ));
        let alpha = |c: Color32| c.linear_multiply(fade);
        p.rect_filled(r, Rounding::same(6.0 * (1.0 - e)), alpha(PANEL()));
        if let Some(tex) = banner {
            p.image(
                tex,
                r,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                alpha(Color32::from_white_alpha(90)),
            );
        }
        p.text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            &name,
            egui::FontId::proportional(14.0 + 14.0 * e),
            alpha(TEXT()),
        );
        if grow >= 1.0 && !connected {
            p.text(
                r.center() + vec2(0.0, 30.0),
                egui::Align2::CENTER_CENTER,
                crate::i18n::t("Connecting…"),
                egui::FontId::proportional(13.0),
                alpha(DIM()),
            );
        }
        ctx.request_repaint();
    }

    // ================================================================ server view
    fn server_view(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        let w = ctx.screen_rect().width();
        if crate::mobile() || w < 640.0 {
            return self.server_view_mobile(ctx, acts);
        }
        egui::SidePanel::left("rooms")
            .resizable(true)
            .default_width(280.0)
            .width_range(220.0..=(w * 0.45).max(240.0))
            .frame(
                egui::Frame::none()
                    .fill(PANEL())
                    .stroke(Stroke::new(1.0_f32, LINE())),
            )
            .show(ctx, |ui| {
                egui::TopBottomPanel::top("srv_head")
                    .frame(
                        egui::Frame::none()
                            .inner_margin(egui::Margin::same(12.0))
                            .stroke(Stroke::new(1.0_f32, LINE())),
                    )
                    .show_inside(ui, |ui| self.server_header(ui, acts));
                egui::TopBottomPanel::bottom("voice")
                    .frame(
                        // my corner: its own raised card, apart from the server's rooms
                        egui::Frame::none()
                            .fill(CARD_HI())
                            .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                            .outer_margin(egui::Margin::same(6.0))
                            .rounding(Rounding::same(10.0))
                            .stroke(Stroke::new(1.0_f32, LINE()))
                            .shadow(egui::epaint::Shadow {
                                offset: vec2(0.0, -2.0),
                                blur: 12.0,
                                spread: 0.0,
                                color: Color32::from_black_alpha(50),
                            }),
                    )
                    .show_inside(ui, |ui| self.voice_panel(ui, acts));
                egui::CentralPanel::default()
                    .frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(6.0, 8.0)))
                    .show_inside(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.tree(ui, acts));
                    });
            });
        // computers: the community's pages, next to the voice rooms
        if !pages_in_list(ctx) {
            egui::SidePanel::left("pages")
                .resizable(true)
                .default_width(220.0)
                .width_range(170.0..=320.0)
                .frame(
                    egui::Frame::none()
                        .fill(BG())
                        .inner_margin(egui::Margin::symmetric(10.0, 10.0))
                        .stroke(Stroke::new(1.0_f32, LINE())),
                )
                .show(ctx, |ui| self.pages_column(ui, acts));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG()))
            .show(ctx, |ui| self.server_main(ui, acts));
    }

    /// Phones: one page at a time (rooms or chat), a bar of big buttons at the
    /// bottom, and a push-to-talk button when talking needs one.
    fn server_view_mobile(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        // the phone's back button: chat → rooms → server list (still connected)
        if self.options.is_none() && self.take_back(ctx) {
            if self.m_chat {
                self.m_chat = false;
            } else {
                acts.push(Action::GoHome);
            }
        }
        let accent = self.pal.accent;
        egui::TopBottomPanel::bottom("m_bar")
            .frame(egui::Frame::none())
            .show_separator_line(false)
            .show(ctx, |ui| {
                // a free band above the bar for the top half of the round button,
                // so it never covers the chat box or the list
                let band = 34.0;
                let top = ui.max_rect().min;
                ui.painter().rect_filled(
                    Rect::from_min_size(top, vec2(ui.max_rect().width(), band)),
                    Rounding::ZERO,
                    BG(),
                );
                ui.add_space(band);
                egui::Frame::none()
                    .fill(PANEL_SOLID())
                    .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                    .stroke(Stroke::new(1.0_f32, LINE()))
                    .show(ui, |ui| self.mobile_bar(ui, acts, accent));
            });
        if !self.m_chat {
            egui::TopBottomPanel::top("m_head")
                .frame(
                    egui::Frame::none()
                        .fill(PANEL())
                        .inner_margin(egui::Margin::same(10.0))
                        .stroke(Stroke::new(1.0_f32, LINE())),
                )
                .show(ctx, |ui| self.server_header(ui, acts));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG()))
            .show(ctx, |ui| {
                if self.m_chat {
                    ui.horizontal(|ui| {
                        ui.add_space(4.0);
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(format!("‹  {}", crate::i18n::t("Rooms")))
                                        .size(15.0),
                                )
                                .frame(false),
                            )
                            .clicked()
                        {
                            self.m_chat = false;
                        }
                    });
                    self.server_main(ui, acts);
                } else {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.add_space(6.0);
                            self.tree(ui, acts);
                            ui.add_space(20.0);
                        });
                }
            });
    }

    /// Phones: mic, sound, chat and options, big enough for thumbs, with a big round
    /// push-to-talk button in the middle that stands out above the bar. With voice
    /// activation (changed in the options) the round button mutes the mic instead.
    fn mobile_bar(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>, accent: Color32) {
        let ptt = self.s.ptt || self.room_wants_ptt();
        const ROUND: f32 = 84.0;
        let gap = ROUND + 16.0;
        let n = 4.0;
        let w = ((ui.available_width() - gap - (n - 1.0) * 8.0) / n).max(40.0);
        let bar = ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let big =
                    |ui: &mut egui::Ui, icon: Icon, on: bool, warn: bool, tip: &str| -> bool {
                        let (r, resp) = ui.allocate_exact_size(vec2(w, 52.0), Sense::click());
                        let fill = if warn {
                            RED().gamma_multiply(0.85)
                        } else if on {
                            accent.gamma_multiply(0.25)
                        } else {
                            CARD()
                        };
                        ui.painter().rect_filled(r, Rounding::same(12.0), fill);
                        icons::paint(
                            ui.painter(),
                            Rect::from_center_size(r.center(), vec2(24.0, 24.0)),
                            icon,
                            if warn { Color32::WHITE } else { TEXT() },
                        );
                        resp.on_hover_text(tip).clicked()
                    };
                let mic_off = self.mic_muted;
                if big(
                    ui,
                    if mic_off { Icon::MicOff } else { Icon::Mic },
                    false,
                    mic_off,
                    crate::i18n::t("Microphone"),
                ) {
                    acts.push(Action::ToggleMic);
                }
                let spk_off = self.speaker_muted;
                if big(
                    ui,
                    if spk_off {
                        Icon::SpeakerOff
                    } else {
                        Icon::Speaker
                    },
                    false,
                    spk_off,
                    crate::i18n::t("Sound"),
                ) {
                    acts.push(Action::ToggleSpeaker);
                }
                ui.add_space(gap - 8.0);
                let chat = self.m_chat;
                if big(
                    ui,
                    if chat { Icon::List } else { Icon::Chat },
                    chat,
                    false,
                    crate::i18n::t("Chat"),
                ) {
                    self.m_chat = !self.m_chat;
                }
                if big(ui, Icon::Gear, false, false, crate::i18n::t("Options")) {
                    self.open_options(SettingsTab::Grid);
                }
            })
            .response
            .rect;
        // the round button: half over the bar, half above it
        let c = pos2(bar.center().x, bar.top() - 6.0);
        let round = Rect::from_center_size(c, vec2(ROUND, ROUND));
        egui::Area::new(egui::Id::new("m_ptt"))
            .order(egui::Order::Foreground)
            .fixed_pos(round.min)
            .show(ui.ctx(), |ui| {
                let (r, resp) = ui.allocate_exact_size(vec2(ROUND, ROUND), Sense::click_and_drag());
                let p = ui.painter();
                let talking = self
                    .audio
                    .shared
                    .self_talking
                    .load(std::sync::atomic::Ordering::Relaxed);
                if ptt {
                    let down = resp.is_pointer_button_down_on() || resp.dragged();
                    self.audio
                        .shared
                        .ptt_down
                        .store(down, std::sync::atomic::Ordering::Relaxed);
                    // a ring of the panel colour makes it stand out from the bar
                    p.circle_filled(r.center(), ROUND / 2.0, PANEL_SOLID());
                    p.circle_filled(
                        r.center(),
                        ROUND / 2.0 - 5.0,
                        if down { GREEN() } else { accent },
                    );
                    if down || talking {
                        p.circle_stroke(
                            r.center(),
                            ROUND / 2.0 - 1.5,
                            Stroke::new(3.0_f32, GREEN().gamma_multiply(0.7)),
                        );
                    }
                    icons::paint(
                        p,
                        Rect::from_center_size(r.center() - vec2(0.0, 8.0), vec2(30.0, 30.0)),
                        Icon::Mic,
                        Color32::WHITE,
                    );
                    p.text(
                        r.center() + vec2(0.0, 20.0),
                        egui::Align2::CENTER_CENTER,
                        if down {
                            crate::i18n::t("TALKING")
                        } else {
                            crate::i18n::t("HOLD")
                        },
                        egui::FontId::proportional(11.0),
                        Color32::WHITE,
                    );
                    if down {
                        ui.ctx().request_repaint();
                    }
                } else {
                    // voice activation: the round button mutes and unmutes the mic
                    let off = self.mic_muted;
                    p.circle_filled(r.center(), ROUND / 2.0, PANEL_SOLID());
                    p.circle_filled(
                        r.center(),
                        ROUND / 2.0 - 5.0,
                        if off {
                            RED()
                        } else if talking {
                            GREEN()
                        } else {
                            accent
                        },
                    );
                    icons::paint(
                        p,
                        Rect::from_center_size(r.center() - vec2(0.0, 8.0), vec2(30.0, 30.0)),
                        if off { Icon::MicOff } else { Icon::Mic },
                        Color32::WHITE,
                    );
                    p.text(
                        r.center() + vec2(0.0, 20.0),
                        egui::Align2::CENTER_CENTER,
                        if off {
                            crate::i18n::t("MUTED")
                        } else {
                            crate::i18n::t("OPEN MIC")
                        },
                        egui::FontId::proportional(10.0),
                        Color32::WHITE,
                    );
                    if resp.clicked() {
                        acts.push(Action::ToggleMic);
                    }
                }
            });
    }

    /// The chat side of a server: room header, live stage, chat.
    fn server_main(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        // computers: pages next to the rooms, chats in the dock
        if !pages_in_list(ui.ctx()) {
            return self.server_desktop(ui, acts);
        }
        self.room_bar(ui, acts);
        if !crate::mobile() {
            self.live_area(ui, acts);
        }
        let r = ui.available_rect_before_wrap().shrink2(vec2(12.0, 8.0));
        let mut c = ui.child_ui(r, Layout::top_down(Align::Min), None);
        self.chat_view(&mut c, acts);
    }

    /// The lives I'm watching, above the chat (with a bar to change its height).
    pub fn live_area(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let watching = self
            .sess
            .as_ref()
            .map(|s| !s.watching.is_empty())
            .unwrap_or(false);
        let on_stage = !self.stage_tiles().is_empty();
        if watching && self.live_popout {
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                icons::icon(ui, Icon::Live, 14.0, RED());
                ui.label(
                    RichText::new(crate::i18n::t("Watching in its own window"))
                        .size(12.5)
                        .color(DIM()),
                );
                if ui.button(crate::i18n::t("Bring it back here")).clicked() {
                    self.live_popout = false;
                }
            });
        }
        if on_stage && !self.live_popout {
            let max = (ui.available_height() - 250.0).max(140.0);
            self.live_max = max;
            self.live_h = self.live_h.clamp(120.0, max);
            let (r, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), self.live_h), Sense::hover());
            let mut c = ui.child_ui(
                r.shrink2(vec2(10.0, 6.0)),
                Layout::top_down(Align::Min),
                None,
            );
            self.stage_view(&mut c, acts, false);
            // drag bar
            let (bar, resp) =
                ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::drag());
            let col = if resp.hovered() || resp.dragged() {
                ACCENT()
            } else {
                LINE()
            };
            ui.painter().rect_filled(
                Rect::from_center_size(bar.center(), vec2(44.0, 3.0)),
                Rounding::same(2.0),
                col,
            );
            ui.painter()
                .hline(bar.x_range(), bar.center().y, Stroke::new(1.0_f32, LINE()));
            if resp.hovered() || resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            }
            if resp.dragged() {
                self.live_h = (self.live_h + resp.drag_delta().y).clamp(120.0, max);
            }
        }
    }

    fn server_header(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let Some(s) = &self.sess else { return };
        let key = s.key.clone();
        let logo_hash = s.settings.logo.clone();
        let name = s.server_name.clone();
        let online = s.clients.len();
        let max = s.settings.max_clients;
        let ping = s.ping;
        let perms = s.perms();
        let logo = logo_hash
            .as_ref()
            .and_then(|h| self.dir.tex(ui.ctx(), &key, h))
            .map(|t| t.0)
            .or(self.server_logo.as_ref().map(|t| t.id()));
        // the server's banner behind the header, darkened so the name stays readable
        let time = ui.input(|i| i.time);
        let banner = self
            .dir
            .get(&key)
            .and_then(|e| e.banner.as_ref())
            .map(|b| (b.frame(time).id(), b.frame(time).size_vec2()));
        let on_banner = banner.is_some();
        if let Some((id, sz)) = banner {
            let r = ui.max_rect().expand(12.0);
            let p = ui.painter();
            p.add(super::shell::textured(
                r,
                Rounding::ZERO,
                id,
                super::shell::cover_uv(sz, r.size()),
            ));
            let mut m = egui::Mesh::default();
            let top = Color32::from_black_alpha(90);
            let bottom = Color32::from_black_alpha(200);
            m.colored_vertex(r.left_top(), top);
            m.colored_vertex(r.right_top(), top);
            m.colored_vertex(r.right_bottom(), bottom);
            m.colored_vertex(r.left_bottom(), bottom);
            m.add_triangle(0, 1, 2);
            m.add_triangle(0, 2, 3);
            p.add(m);
        }
        let head_text = if on_banner { Color32::WHITE } else { TEXT() };
        let head_dim = if on_banner {
            Color32::from_gray(215)
        } else {
            DIM()
        };
        ui.horizontal(|ui| {
            if theme::back_button(
                ui,
                crate::i18n::t("Back to your servers (you stay connected)"),
            )
            .clicked()
            {
                acts.push(Action::GoHome);
            }
            // phones: leaving lives up here (the bar below is for talking)
            if crate::mobile() {
                let full = ui.max_rect();
                let lr = Rect::from_center_size(
                    pos2(full.right() - 22.0, full.top() + 22.0),
                    vec2(40.0, 40.0),
                );
                let resp = ui.interact(lr, ui.id().with("m_leave"), Sense::click());
                ui.painter()
                    .rect_filled(lr, Rounding::same(10.0), RED().gamma_multiply(0.85));
                icons::paint(
                    ui.painter(),
                    lr.shrink(9.0),
                    Icon::Disconnect,
                    Color32::WHITE,
                );
                if resp.on_hover_text(crate::i18n::t("Leave server")).clicked() {
                    acts.push(Action::Disconnect);
                }
            }
            // a big logo: it's the server's face
            // (on computers it also opens the server's home page)
            if let Some(id) = logo {
                let r = ui.add(
                    egui::Image::new((id, vec2(52.0, 52.0)))
                        .rounding(Rounding::same(10.0))
                        .sense(Sense::click()),
                );
                if !pages_in_list(ui.ctx()) {
                    let r = r
                        .on_hover_text(crate::i18n::t("The server's home page"))
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if r.clicked() {
                        acts.push(Action::ServerHome);
                    }
                }
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                // the server name opens the server menu (admins find their settings here)
                {
                    let hover = if on_banner {
                        Color32::from_white_alpha(28)
                    } else {
                        CARD_HI()
                    };
                    let w = &mut ui.visuals_mut().widgets;
                    w.inactive.weak_bg_fill = Color32::TRANSPARENT;
                    w.inactive.bg_stroke = Stroke::NONE;
                    w.hovered.weak_bg_fill = hover;
                    w.open.weak_bg_fill = hover;
                }
                let mb = ui.menu_button(
                    RichText::new(format!("{}  ⏷", short(&name, 16)))
                        .font(super::markup::bold_font(16.5))
                        .color(head_text),
                    |ui| {
                        ui.set_min_width(240.0);
                        self.server_menu(ui, perms, acts);
                    },
                );
                mb.response.on_hover_text(crate::i18n::t("Server menu"));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 3.5, GREEN());
                    ui.label(
                        RichText::new(crate::tr!("{}/{} online", online, max))
                            .size(12.5)
                            .color(head_dim),
                    );
                    let col = if ping < 60 {
                        GREEN()
                    } else if ping < 150 {
                        AMBER()
                    } else {
                        RED()
                    };
                    ui.label(RichText::new(format!("· {ping} ms")).size(12.5).color(col));
                });
            });
        });
    }

    fn server_menu(&mut self, ui: &mut egui::Ui, perms: u32, acts: &mut Vec<Action>) {
        use super::server_admin::AdminTab;
        let has = |f: u32| perms & f != 0;
        if has(PERM_SERVER) && menu_item(ui, Icon::Gear, crate::i18n::t("Server settings…"), TEXT())
        {
            acts.push(Action::OpenAdmin(AdminTab::Overview));
            ui.close_menu();
        }
        if has(PERM_SERVER) && menu_item(ui, Icon::Check, crate::i18n::t("Rules to enter…"), TEXT())
        {
            acts.push(Action::OpenAdmin(AdminTab::Rules));
            ui.close_menu();
        }
        if has(PERM_GROUPS)
            && menu_item(
                ui,
                Icon::Shield,
                crate::i18n::t("Groups and permissions…"),
                TEXT(),
            )
        {
            acts.push(Action::OpenAdmin(AdminTab::Groups));
            ui.close_menu();
        }
        if has(PERM_ASSIGN_GROUPS) && menu_item(ui, Icon::User, crate::i18n::t("Members…"), TEXT())
        {
            acts.push(Action::OpenAdmin(AdminTab::Members));
            ui.close_menu();
        }
        if has(PERM_BAN) && menu_item(ui, Icon::Lock, crate::i18n::t("Bans…"), TEXT()) {
            acts.push(Action::OpenAdmin(AdminTab::Bans));
            ui.close_menu();
        }
        if has(PERM_INVITE) && menu_item(ui, Icon::Link, crate::i18n::t("Invite people…"), TEXT())
        {
            acts.push(Action::OpenAdmin(AdminTab::Invites));
            ui.close_menu();
        }
        if has(PERM_AUDIT) && menu_item(ui, Icon::List, crate::i18n::t("Audit log…"), TEXT()) {
            acts.push(Action::OpenAdmin(AdminTab::Audit));
            ui.close_menu();
        }
        if has(PERM_BOTS) && menu_item(ui, Icon::Gamepad, crate::i18n::t("Bots…"), TEXT()) {
            acts.push(Action::OpenAdmin(AdminTab::Bots));
            ui.close_menu();
        }
        if (has(PERM_ROOMS) || has(PERM_TEMP_ROOMS) || has(PERM_FILE_ROOMS))
            && menu_item(ui, Icon::Plus, crate::i18n::t("New room…"), TEXT())
        {
            acts.push(Action::NewChannel(None));
            ui.close_menu();
        }
        if perms != 0 {
            ui.separator();
        }
        if menu_item(ui, Icon::Chat, crate::i18n::t("Server chat"), TEXT()) {
            self.open_server_chat();
            ui.close_menu();
        }
        if menu_item(
            ui,
            Icon::Copy,
            crate::i18n::t("Copy server address"),
            TEXT(),
        ) {
            let k = self
                .sess
                .as_ref()
                .map(|s| s.key.clone())
                .unwrap_or_default();
            ui.ctx().copy_text(k);
            ui.close_menu();
        }
        if menu_item(ui, Icon::Star, crate::i18n::t("Use privilege key…"), TEXT()) {
            acts.push(Action::PrivilegeKey);
            ui.close_menu();
        }
        ui.separator();
        if menu_item(ui, Icon::Disconnect, crate::i18n::t("Leave server"), RED()) {
            acts.push(Action::Disconnect);
            ui.close_menu();
        }
    }

    /// "Groups ▸" in someone's right-click menu: tick the groups they're in.
    fn groups_menu(
        &mut self,
        ui: &mut egui::Ui,
        uid: u32,
        ident: &str,
        me: bool,
        acts: &mut Vec<Action>,
    ) {
        let _ = &acts;
        let mut pending: Option<(Vec<u32>, bool)> = None;
        let gm_row = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(28.0);
            ui.menu_button(
                // the icon is painted in the space on the left, like the other items
                RichText::new(crate::i18n::t("Groups")).size(13.0),
                |ui| {
                    let (groups, my_power, current) = {
                        let s = self.sess.as_ref().unwrap();
                        let me = s.me().cloned().unwrap_or_else(|| s.clients[&uid].clone());
                        (
                            s.groups.clone(),
                            s.power_of(&me),
                            s.clients
                                .get(&uid)
                                .map(|c| c.groups.clone())
                                .unwrap_or_default(),
                        )
                    };
                    for g in groups.iter().filter(|g| g.id != GROUP_USER) {
                        let mut on = current.contains(&g.id);
                        // SUPERADMIN gives anything to themselves; to another
                        // SUPERADMIN, anything but SUPERADMIN
                        let allowed =
                            g.power < my_power || (my_power >= 100 && (me || g.power < 100));
                        if ui
                            .add_enabled(allowed, egui::Checkbox::new(&mut on, &g.name))
                            .changed()
                        {
                            let mut next: Vec<u32> = current
                                .iter()
                                .copied()
                                .filter(|x| *x != g.id && *x != GROUP_USER)
                                .collect();
                            if on {
                                next.push(g.id);
                            }
                            pending = Some((next, current.contains(&GROUP_SUPERADMIN)));
                        }
                    }
                },
            );
        });
        // same left edge as the other items: icon at 14 px, text at 30 px
        icons::paint(
            ui.painter(),
            Rect::from_center_size(
                pos2(
                    gm_row.response.rect.left() + 14.0,
                    gm_row.response.rect.center().y,
                ),
                vec2(14.0, 14.0),
            ),
            Icon::Shield,
            DIM(),
        );
        if let Some((next, was_super)) = pending {
            let name = self
                .sess
                .as_ref()
                .map(|s| s.name_of(uid))
                .unwrap_or_default();
            if !was_super && next.contains(&GROUP_SUPERADMIN) {
                ui.close_menu();
            }
            self.give_groups(ident.to_string(), name, next, was_super);
        }
    }

    fn voice_panel(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let accent = self.pal.accent;
        let Some(s) = &self.sess else { return };
        let me = s.me().cloned();
        let my_ch = s.my_channel();
        let room = s
            .channels
            .get(&my_ch)
            .map(|c| c.shown().to_string())
            .unwrap_or_default();
        let in_voice: Vec<ClientInfo> = s
            .clients
            .values()
            .filter(|c| c.channel_id == my_ch)
            .cloned()
            .collect();
        let talking = self.audio.shared.self_talking.load(Ordering::Relaxed) && !self.mic_muted;
        let streaming = s.my_stream.is_some();
        let my_id = s.my_id;
        let n_voice = in_voice.len();
        ui.horizontal(|ui| {
            if let Some(m) = &me {
                let r = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
                match self.avatar_tex(ui.ctx(), m) {
                    Some(t) => paint_round_image(ui.painter(), r.0, t),
                    None => {
                        ui.painter()
                            .circle_filled(r.0.center(), 17.0, hash_color(&m.identity));
                        ui.painter().text(
                            r.0.center(),
                            egui::Align2::CENTER_CENTER,
                            initials(&m.nickname),
                            egui::FontId::proportional(12.0),
                            Color32::WHITE,
                        );
                    }
                }
                if talking {
                    ui.painter()
                        .circle_stroke(r.0.center(), 15.5, Stroke::new(2.5_f32, accent));
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(80));
                }
                if r.1.on_hover_text(crate::i18n::t("Change photo")).clicked() {
                    acts.push(Action::PickImage(AssetPurpose::Avatar));
                }
                // status dot: green, amber when away, red when muted
                let dot = if self.mic_muted || self.speaker_muted {
                    RED()
                } else if self.away {
                    AMBER()
                } else {
                    GREEN()
                };
                let dc = r.0.right_bottom() - vec2(5.0, 5.0);
                ui.painter().circle_filled(dc, 6.0, CARD());
                ui.painter().circle_filled(dc, 4.0, dot);
                let block = ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(
                        RichText::new(short(&m.nickname, 12))
                            .font(super::markup::bold_font(14.0))
                            .color(TEXT()),
                    );
                    // my own status, or how I am right now
                    if !self.s.status_text.is_empty() {
                        ui.label(
                            RichText::new(short(&self.s.status_text, 18))
                                .size(11.5)
                                .italics()
                                .color(DIM()),
                        );
                    } else {
                        let st = if self.away {
                            crate::i18n::t("Away")
                        } else if self.mic_muted {
                            crate::i18n::t("Muted")
                        } else {
                            crate::i18n::t("Online")
                        };
                        ui.label(RichText::new(st).size(11.5).color(dot));
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    // who's in my room with me: little faces, newest on the right
                    // "N in voice" with the faces of who is here
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = -4.0;
                        for c in in_voice.iter().take(6) {
                            let (r, resp) =
                                ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                            let speaking = !c.input_muted
                                && if c.id == my_id {
                                    talking
                                } else {
                                    self.audio.shared.is_talking(c.id)
                                };
                            ui.painter().circle_filled(
                                r.center(),
                                11.5,
                                if speaking { accent } else { CARD() },
                            );
                            resp.on_hover_text(&c.nickname);
                            match self.avatar_tex(ui.ctx(), c) {
                                Some(t) => paint_round_image(ui.painter(), r.shrink(1.5), t),
                                None => {
                                    ui.painter().circle_filled(
                                        r.center(),
                                        9.5,
                                        hash_color(&c.identity),
                                    );
                                    ui.painter().text(
                                        r.center(),
                                        egui::Align2::CENTER_CENTER,
                                        initials(&c.nickname),
                                        egui::FontId::proportional(8.0),
                                        Color32::WHITE,
                                    );
                                }
                            }
                        }
                        ui.add_space(10.0);
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.label(
                            RichText::new(crate::tr!("{} in voice", in_voice.len()))
                                .size(12.0)
                                .strong()
                                .color(GREEN()),
                        );
                    });
                });
                let click = ui.interact(
                    block.response.rect,
                    ui.id().with("my_status"),
                    Sense::click(),
                );
                if click
                    .on_hover_text(crate::i18n::t("Set a status"))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.status_edit = Some((self.s.status_text.clone(), 60));
                }
            }
        });
        // second row: the room and who's in it on the left, my buttons on the right
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let left = ui.available_width() - 5.0 * 34.0;
            if left > 40.0 {
                ui.allocate_ui_with_layout(
                    vec2(left, 30.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_max_width(left);
                        icons::icon(ui, Icon::Channel, 12.0, GREEN());
                        ui.label(
                            RichText::new(short(&room, ((left - 60.0) / 6.5).max(4.0) as usize))
                                .size(11.5)
                                .color(DIM()),
                        )
                        .on_hover_text(crate::tr!("{} in voice", n_voice));
                    },
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if theme::icon_button(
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
                if theme::icon_button(
                    ui,
                    Icon::Gear,
                    false,
                    false,
                    accent,
                    crate::i18n::t("Options"),
                )
                .clicked()
                {
                    self.open_options(SettingsTab::Grid);
                }
                // share screen: an icon here; a red bar below while live
                if !streaming
                    && theme::icon_button(
                        ui,
                        Icon::Live,
                        false,
                        false,
                        accent,
                        crate::i18n::t("Share screen"),
                    )
                    .clicked()
                {
                    acts.push(Action::OpenPicker);
                }
                let spk = self.speaker_muted;
                if theme::icon_button(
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
                if theme::icon_button(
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
            });
        });
        if !streaming {
            return;
        }
        ui.add_space(6.0);
        // live: a red bar with Stop, and a gear to change the live without stopping it
        let (full, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
        let gear_r = Rect::from_min_max(pos2(full.right() - 30.0, full.top()), full.max);
        let r = Rect::from_min_max(full.min, pos2(gear_r.left() - 4.0, full.bottom()));
        let resp = ui.interact(r, ui.id().with("live_stop"), Sense::click());
        let gear = ui.interact(gear_r, ui.id().with("live_gear"), Sense::click());
        ui.painter().rect_filled(
            gear_r,
            Rounding::same(4.0),
            if gear.hovered() {
                RED().linear_multiply(0.85)
            } else {
                RED()
            },
        );
        icons::paint(ui.painter(), gear_r.shrink(7.0), Icon::Gear, Color32::WHITE);
        if gear
            .on_hover_text(crate::i18n::t("Live settings (without stopping)"))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            acts.push(Action::OpenLiveSettings);
        }
        let hov = resp.hovered();
        ui.painter().rect_filled(
            r,
            Rounding::same(4.0),
            if hov {
                RED().linear_multiply(0.85)
            } else {
                RED()
            },
        );
        let t = ui.input(|i| i.time) as f32;
        let a = ((t * 3.0).sin() * 0.5 + 0.5) * 0.6 + 0.4;
        ui.painter().circle_filled(
            pos2(r.left() + 14.0, r.center().y),
            4.5,
            Color32::WHITE.linear_multiply(a),
        );
        ui.painter().text(
            pos2(r.left() + 26.0, r.center().y),
            egui::Align2::LEFT_CENTER,
            crate::i18n::t("LIVE"),
            egui::FontId::proportional(12.5),
            Color32::WHITE,
        );
        ui.painter().text(
            pos2(r.right() - 12.0, r.center().y),
            egui::Align2::RIGHT_CENTER,
            crate::i18n::t("Stop sharing"),
            egui::FontId::proportional(12.5),
            Color32::WHITE,
        );
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(60));
        if resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            acts.push(Action::StopStream);
        }
    }

    /// Strip on top of the right side: the open room (banner, icon, name, topic) and quick actions.
    pub fn room_bar(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let accent = self.pal.accent;
        let Some(s) = &self.sess else { return };
        let key = s.key.clone();
        let room_id = match self.active_chat {
            ChatKey::Room(_) => Some(s.viewing.unwrap_or_else(|| s.my_channel())),
            _ => None,
        };
        let room = room_id.and_then(|r| s.channels.get(&r)).cloned();
        let viewing_text = s.viewing.is_some() && matches!(self.active_chat, ChatKey::Room(_));
        let in_room = room_id
            .map(|r| s.clients.values().filter(|c| c.channel_id == r).count())
            .unwrap_or(0);
        let rooms_perm = s.can(PERM_ROOMS);
        let title = match self.active_chat {
            ChatKey::Server => s.server_name.clone(),
            ChatKey::Private(p) => s.name_of(p),
            ChatKey::Room(_) => room
                .as_ref()
                .map(|r| r.shown().to_string())
                .unwrap_or_default(),
        };
        let banner = room
            .as_ref()
            .and_then(|r| r.banner.clone())
            .and_then(|h| self.dir.tex(ui.ctx(), &key, &h));
        // with a banner the header follows the picture's shape (up to 200 px tall;
        // a thin strip makes a thin header); the picture is shown whole, never cut
        let height = match banner {
            Some((_, sz)) if sz.x > 0.0 => (ui.available_width() * sz.y / sz.x).clamp(48.0, 200.0),
            Some(_) => 130.0,
            None => 48.0,
        };
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        if let Some((tex, size)) = banner {
            ui.painter()
                .rect_filled(r, Rounding::ZERO, Color32::from_rgb(14, 14, 16));
            let scale = (r.width() / size.x.max(1.0)).min(r.height() / size.y.max(1.0));
            let img = Rect::from_center_size(r.center(), size * scale);
            let shape = super::shell::textured(
                img,
                Rounding::ZERO,
                tex,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            );
            ui.painter().add(shape);
            let band = Rect::from_min_max(pos2(r.left(), r.bottom() - 48.0), r.max);
            ui.painter()
                .rect_filled(band, Rounding::ZERO, Color32::from_black_alpha(150));
        }
        ui.painter()
            .hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0_f32, LINE()));
        let line = Rect::from_min_max(pos2(r.left(), r.bottom() - 48.0), r.max);
        let on_banner = banner.is_some();
        let fg = if on_banner { Color32::WHITE } else { TEXT() };
        let dim = if on_banner {
            Color32::from_white_alpha(200)
        } else {
            DIM()
        };
        let mut c = ui.child_ui(
            line.shrink2(vec2(14.0, 8.0)),
            Layout::left_to_right(Align::Center),
            None,
        );
        // (phones only: there is no separate home page on computers any more)
        if false {
            let b = c
                .add(
                    egui::Button::new(
                        RichText::new(format!("‹  {}", crate::i18n::t("Home")))
                            .size(13.0)
                            .color(fg),
                    )
                    .frame(false),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if b.clicked() {
                acts.push(Action::ServerHome);
            }
            c.label(RichText::new("·").color(dim));
        }
        match (&room, self.active_chat) {
            (Some(rm), ChatKey::Room(_)) if !rm.icon.is_empty() => {
                c.label(RichText::new(&rm.icon).size(16.0).color(fg));
            }
            (Some(rm), ChatKey::Room(_)) => {
                icons::icon(&mut c, kind_icon(rm.kind), 16.0, dim);
            }
            (_, ChatKey::Server) => {
                icons::icon(&mut c, Icon::Server, 16.0, dim);
            }
            _ => {
                icons::icon(&mut c, Icon::User, 16.0, dim);
            }
        }
        c.label(RichText::new(&title).size(15.0).strong().color(fg));
        if let Some(rm) = &room {
            if !rm.topic.is_empty() && matches!(self.active_chat, ChatKey::Room(_)) {
                c.label(
                    RichText::new(format!("·  {}", short(&rm.topic, 60)))
                        .size(12.5)
                        .color(dim),
                );
            }
        }
        // push-to-talk rooms: say so, and which key
        if matches!(self.active_chat, ChatKey::Room(_)) && self.room_wants_ptt() {
            let key = self
                .s
                .hotkeys
                .get(&crate::config::HotkeyAction::PushToTalk)
                .filter(|b| !b.0.is_empty())
                .map(crate::hotkeys::binding_label)
                .unwrap_or_else(|| crate::i18n::t("no key set").to_string());
            egui::Frame::none()
                .fill(accent.gamma_multiply(0.18))
                .stroke(Stroke::new(1.0_f32, accent))
                .rounding(Rounding::same(10.0))
                .inner_margin(egui::Margin::symmetric(8.0, 2.0))
                .show(&mut c, |ui| {
                    ui.label(
                        RichText::new(crate::tr!("Push-to-talk room · hold {}", key))
                            .size(11.5)
                            .color(TEXT()),
                    );
                });
        }
        c.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::icon_button(
                ui,
                Icon::Search,
                false,
                false,
                accent,
                crate::i18n::t("Search (Ctrl+K)"),
            )
            .clicked()
            {
                self.search = Some((String::new(), None));
            }
            if viewing_text
                && pages_in_list(ui.ctx())
                && ui
                    .add(egui::Button::new(
                        RichText::new(crate::i18n::t("Back to my voice room")).size(12.0),
                    ))
                    .clicked()
            {
                acts.push(Action::CloseView);
            }
            if let (true, Some(rm)) = (rooms_perm, &room) {
                if matches!(self.active_chat, ChatKey::Room(_))
                    && theme::icon_button(
                        ui,
                        Icon::Gear,
                        false,
                        false,
                        accent,
                        crate::i18n::t("Room settings"),
                    )
                    .clicked()
                {
                    acts.push(Action::EditChannel(rm.id));
                }
            }
            if self.update.is_some() {
                let b = egui::Button::new(
                    RichText::new(crate::i18n::t("Update available"))
                        .size(12.0)
                        .color(Color32::WHITE),
                )
                .fill(accent);
                if ui.add(b).clicked() {
                    acts.push(Action::InstallUpdate);
                }
            }
            if let Some(rm) = &room {
                if !rm.kind.is_text() && matches!(self.active_chat, ChatKey::Room(_)) {
                    egui::Frame::none()
                        .fill(GREEN().linear_multiply(0.15))
                        .rounding(Rounding::same(3.0))
                        .inner_margin(egui::Margin::symmetric(8.0, 2.0))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(crate::tr!("{} in voice", in_room))
                                    .size(11.5)
                                    .color(GREEN()),
                            );
                        });
                }
            }
        });
    }

    fn tree(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let Some(s) = &self.sess else { return };
        // newcomers land in the rules room
        if s.gated() && !s.gate_shown {
            if let Some(r) = s.settings.gate.room {
                acts.push(Action::ViewRoom(r));
            }
            if let Some(s) = self.sess.as_mut() {
                s.gate_shown = true;
            }
        }
        let Some(s) = &self.sess else { return };
        ui.spacing_mut().item_spacing.y = 1.0;
        self.drop_target = None;
        // computers: the list holds the voice rooms; pages live on the home page.
        // Phones are for talking: voice rooms only (no pages at all)
        let all = pages_in_list(ui.ctx()) && !crate::mobile();
        let mut roots: Vec<(i32, String, u32)> = s
            .channels
            .values()
            .filter(|c| c.parent.is_none() && (all || c.kind == RoomKind::Voice))
            .map(|c| (c.order, c.name.clone(), c.id))
            .collect();
        roots.sort();
        for (_, _, id) in roots {
            self.channel_node(ui, id, 0, acts);
        }
        self.finish_room_drag(ui, acts);
        self.finish_user_drag(ui, acts);
        // right-click on empty space: create a room
        let rest = ui.available_rect_before_wrap();
        if rest.height() > 10.0 {
            let resp = ui.allocate_rect(rest, Sense::click());
            let can = self
                .sess
                .as_ref()
                .map(|s| s.can(PERM_ROOMS) || s.can(PERM_TEMP_ROOMS) || s.can(PERM_FILE_ROOMS))
                .unwrap_or(false);
            if can {
                resp.context_menu(|ui| {
                    ui.set_min_width(200.0);
                    if menu_item(ui, Icon::Plus, crate::i18n::t("New room…"), TEXT()) {
                        acts.push(Action::NewChannel(None));
                        ui.close_menu();
                    }
                });
            }
        }
    }

    /// Avatar texture for a player (None while loading or without photo).
    pub fn avatar_tex(&mut self, ctx: &egui::Context, c: &ClientInfo) -> Option<egui::TextureId> {
        let key = self.sess.as_ref()?.key.clone();
        let h = c.avatar.as_ref()?;
        self.dir.tex(ctx, &key, h).map(|(t, _)| t)
    }

    fn channel_node(&mut self, ui: &mut egui::Ui, id: u32, depth: usize, acts: &mut Vec<Action>) {
        let s = self.sess.as_ref().unwrap();
        let Some(ch) = s.channels.get(&id).cloned() else {
            return;
        };
        let accent = self.pal.accent;
        let here = s.my_channel() == id;
        let viewing = s.viewing == Some(id);
        let rooms = s.can(PERM_ROOMS);
        let temp_ok = s.can(PERM_TEMP_ROOMS) || s.can(PERM_FILE_ROOMS);
        let boss = s.can(PERM_MOVE);
        let reorder_ok = rooms || s.can(PERM_REORDER_ROOMS);
        let drag_sense = if reorder_ok {
            Sense::click_and_drag()
        } else {
            Sense::click()
        };
        let unread = s.room_unread.get(&id).copied().unwrap_or(0);
        let key = s.key.clone();
        let mut users: Vec<ClientInfo> = s
            .clients
            .values()
            .filter(|c| c.channel_id == id)
            .cloned()
            .collect();
        users.sort_by_key(|c| c.nickname.to_lowercase());
        let all = pages_in_list(ui.ctx()) && !crate::mobile();
        let mut kids: Vec<(i32, String, u32)> = s
            .channels
            .values()
            .filter(|c| c.parent == Some(id) && (all || c.kind == RoomKind::Voice))
            .map(|c| (c.order, c.name.clone(), c.id))
            .collect();
        kids.sort();

        // rules gate, "blurred" style: the room is there but locked
        if !s.gate_open(id) {
            let w = ui.available_width();
            let (rect, resp) = ui.allocate_exact_size(
                vec2(
                    w,
                    if spacer_kind(&ch.name).is_some() {
                        22.0
                    } else {
                        ROW
                    },
                ),
                Sense::click(),
            );
            let r = rect.shrink2(vec2(8.0 + depth as f32 * INDENT, 4.0));
            let p = ui.painter();
            if resp.hovered() {
                p.rect_filled(rect, Rounding::same(3.0), CARD_HI());
            }
            // "blurred" name: soft bars of the name's length
            let n = ch.shown().chars().count().clamp(4, 22) as f32;
            let seed = id as f32;
            let mut x = r.left()
                + if spacer_kind(&ch.name).is_some() {
                    (r.width() - n * 6.5) / 2.0
                } else {
                    22.0
                };
            for i in 0..((n / 4.0).ceil() as i32) {
                let bw = 14.0 + ((seed * 7.0 + i as f32 * 13.0) % 18.0);
                let bar = Rect::from_min_size(pos2(x, r.center().y - 4.0), vec2(bw, 8.0));
                p.rect_filled(bar, Rounding::same(4.0), FAINT().linear_multiply(0.35));
                p.rect_filled(
                    bar.expand(1.5),
                    Rounding::same(5.5),
                    FAINT().linear_multiply(0.12),
                );
                x += bw + 5.0;
            }
            if spacer_kind(&ch.name).is_none() {
                icons::paint(
                    p,
                    Rect::from_center_size(pos2(r.left() + 8.0, r.center().y), vec2(13.0, 13.0)),
                    Icon::Lock,
                    FAINT(),
                );
            }
            if resp
                .on_hover_text(crate::i18n::t("Accept the rules to see this room"))
                .clicked()
            {
                acts.push(Action::GateLocked);
            }
            for (_, _, k) in kids {
                self.channel_node(ui, k, depth + 1, acts);
            }
            return;
        }

        if let Some((kind, _)) = spacer_kind(&ch.name) {
            let text = spacer_kind(ch.shown())
                .map(|(_, t)| t.to_string())
                .unwrap_or_else(|| ch.shown().to_string());
            let resp = spacer_row(ui, kind, &text, drag_sense);
            self.room_drag(ui, &resp, id, false);
            if rooms {
                resp.context_menu(|ui| {
                    ui.set_min_width(200.0);
                    if menu_item(ui, Icon::Gear, crate::i18n::t("Edit spacer…"), TEXT()) {
                        acts.push(Action::EditChannel(id));
                        ui.close_menu();
                    }
                    if menu_item(ui, Icon::Plus, crate::i18n::t("New room…"), TEXT()) {
                        acts.push(Action::NewChannel(ch.parent));
                        ui.close_menu();
                    }
                    if menu_item(ui, Icon::Close, crate::i18n::t("Delete spacer"), RED()) {
                        acts.push(Action::DeleteChannel(id));
                        ui.close_menu();
                    }
                });
            }
            for (_, _, k) in kids {
                self.channel_node(ui, k, depth, acts);
            }
            return;
        }
        let banner = ch
            .banner
            .as_ref()
            .and_then(|h| self.dir.tex(ui.ctx(), &key, h));
        let sel = self.selected == Sel::Channel(id) || viewing;
        let resp = if banner.is_some() {
            // game banner row: picture, name and occupancy on top
            let w = ui.available_width().max(200.0) - depth as f32 * INDENT;
            ui.add_space(2.0);
            // the height follows the picture: the whole banner, the same for everyone,
            // whatever the width of the list
            let h = banner
                .map(|(_, sz)| room_banner_height(w - 8.0, sz))
                .unwrap_or(ROOM_BANNER_H);
            let (rect, resp) =
                ui.allocate_exact_size(vec2(w + depth as f32 * INDENT, h), drag_sense);
            let r = Rect::from_min_max(
                pos2(rect.left() + depth as f32 * INDENT + 4.0, rect.top()),
                pos2(rect.right() - 4.0, rect.bottom()),
            );
            paint_room_preview(
                ui.painter(),
                r,
                banner,
                &ch.icon,
                ch.shown(),
                users.len(),
                ch.max_clients,
                ch.kind,
            );
            if here || sel {
                ui.painter()
                    .rect_stroke(r, Rounding::same(4.0), Stroke::new(2.0_f32, accent));
            } else if resp.hovered() {
                ui.painter()
                    .rect_stroke(r, Rounding::same(4.0), Stroke::new(1.0_f32, TEXT()));
            }
            if unread > 0 {
                new_badge(ui.painter(), pos2(r.right() - 6.0, r.top() + 12.0), unread);
            }
            ui.add_space(2.0);
            resp
        } else {
            let (rect, resp) = row_s(ui, sel, drag_sense);
            let p = ui.painter();
            let full = ch.max_clients > 0 && users.len() as u32 >= ch.max_clients;
            let col = if here {
                accent
            } else if full {
                RED()
            } else {
                DIM()
            };
            let ir = icon_rect(rect, depth);
            // a small coloured tile behind the room's icon
            let kc = if full { RED() } else { kind_color(ch.kind) };
            p.rect_filled(
                ir.expand(4.5),
                Rounding::same(6.0),
                kc.linear_multiply(if here { 0.45 } else { 0.18 }),
            );
            if !ch.icon.is_empty() {
                p.text(
                    ir.center(),
                    egui::Align2::CENTER_CENTER,
                    &ch.icon,
                    egui::FontId::proportional(13.0),
                    TEXT(),
                );
            } else {
                icons::paint(
                    p,
                    ir,
                    kind_icon(ch.kind),
                    if here { Color32::WHITE } else { kc },
                );
            }
            let _ = col;
            if here {
                // where I am: an accent bar on the left
                p.rect_filled(
                    Rect::from_min_size(
                        pos2(rect.left(), rect.top() + 6.0),
                        vec2(3.0, rect.height() - 12.0),
                    ),
                    Rounding::same(1.5),
                    accent,
                );
            }
            let name_font = if here || viewing {
                super::markup::bold_font(15.0)
            } else {
                egui::FontId::proportional(15.0)
            };
            let tr = p.text(
                text_pos(rect, depth),
                egui::Align2::LEFT_CENTER,
                ch.shown(),
                name_font,
                TEXT(),
            );
            if unread > 0 && ch.kind.is_text() {
                // white dot like Discord for unread text rooms
                p.circle_filled(pos2(rect.left() + 1.5, rect.center().y), 2.5, TEXT());
            }
            let mut rx = rect.right() - 8.0;
            if unread > 0 {
                rx = new_badge(p, pos2(rx, rect.center().y), unread) - 6.0;
            }
            if ch.has_password {
                icons::paint(
                    p,
                    Rect::from_center_size(pos2(rx - 7.0, rect.center().y), vec2(13.0, 13.0)),
                    Icon::Lock,
                    AMBER(),
                );
                rx -= 20.0;
            }
            if !ch.visible_to.is_empty() {
                icons::paint(
                    p,
                    Rect::from_center_size(pos2(rx - 7.0, rect.center().y), vec2(13.0, 13.0)),
                    Icon::Eye,
                    FAINT(),
                );
                rx -= 20.0;
            }
            // away room (muted inside) and closed room (nobody enters)
            for (on, ic) in [
                (ch.opts.afk, Icon::Clock),
                (ch.opts.no_entry, Icon::EyeOff),
                (ch.opts.no_talk, Icon::MicOff),
            ] {
                if on {
                    icons::paint(
                        p,
                        Rect::from_center_size(pos2(rx - 7.0, rect.center().y), vec2(13.0, 13.0)),
                        ic,
                        FAINT(),
                    );
                    rx -= 20.0;
                }
            }
            if ch.max_clients > 0 && rx > tr.right() + 30.0 {
                p.text(
                    pos2(rx, rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    format!("{}/{}", users.len(), ch.max_clients),
                    egui::FontId::proportional(11.0),
                    FAINT(),
                );
            }
            resp
        };
        self.room_drag(ui, &resp, id, true);
        // a person dragged over this voice room: it is where they would go
        if self.drag_user.is_some() && ch.kind == RoomKind::Voice {
            if let Some(pos) = ui.ctx().pointer_hover_pos() {
                if resp.rect.contains(pos) {
                    self.user_drop = Some(id);
                    ui.painter().rect_stroke(
                        resp.rect.shrink(1.0),
                        Rounding::same(6.0),
                        Stroke::new(2.0_f32, accent),
                    );
                }
            }
        }
        let resp = if ch.topic.is_empty() || self.drag_room.is_some() || self.drag_user.is_some() {
            resp
        } else {
            resp.on_hover_text(&ch.topic)
        };
        let text_room = ch.kind.is_text();
        let join = if ch.has_password && !boss {
            Action::AskPassword(id)
        } else {
            Action::Join(id)
        };
        let touch = crate::mobile() || ui.ctx().screen_rect().width() < 640.0;
        if resp.clicked() {
            self.selected = Sel::Channel(id);
            if text_room {
                acts.push(Action::ViewRoom(id));
                if touch {
                    self.m_chat = true;
                }
            } else if touch {
                if here {
                    self.m_chat = true;
                } else {
                    acts.push(if ch.has_password && !boss {
                        Action::AskPassword(id)
                    } else {
                        Action::Join(id)
                    });
                }
            }
        }
        if resp.double_clicked() && !here && !text_room {
            acts.push(if ch.has_password && !boss {
                Action::AskPassword(id)
            } else {
                Action::Join(id)
            });
        }
        resp.context_menu(|ui| {
            ui.set_min_width(220.0);
            menu_title(ui, ch.shown());
            if text_room {
                if menu_item(ui, Icon::Chat, crate::i18n::t("Open"), TEXT()) {
                    acts.push(Action::ViewRoom(id));
                    ui.close_menu();
                }
            } else {
                if !here && menu_item(ui, Icon::Mic, crate::i18n::t("Join with voice"), TEXT()) {
                    acts.push(join);
                    ui.close_menu();
                }
                if menu_item(ui, Icon::Chat, crate::i18n::t("Read the chat"), TEXT()) {
                    acts.push(Action::ViewRoom(id));
                    ui.close_menu();
                }
            }
            if unread > 0 && menu_item(ui, Icon::Eye, crate::i18n::t("Mark as read"), TEXT()) {
                if let Some(s) = self.sess.as_mut() {
                    s.room_unread.remove(&id);
                }
                ui.close_menu();
            }
            if menu_item(ui, Icon::Copy, crate::i18n::t("Copy room name"), TEXT()) {
                ui.ctx().copy_text(format!("#{}", ch.name));
                ui.close_menu();
            }
            if rooms || temp_ok {
                ui.separator();
                ui.label(
                    RichText::new(crate::i18n::t("ROOMS"))
                        .size(10.5)
                        .color(FAINT()),
                );
                if menu_item(ui, Icon::Plus, crate::i18n::t("New room inside…"), TEXT()) {
                    acts.push(Action::NewChannel(Some(id)));
                    ui.close_menu();
                }
                if rooms
                    && menu_item(
                        ui,
                        Icon::Plus,
                        crate::i18n::t("New room next to it…"),
                        TEXT(),
                    )
                {
                    acts.push(Action::NewChannel(ch.parent));
                    ui.close_menu();
                }
            }
            let files_admin = ch.kind == RoomKind::Files
                && self
                    .sess
                    .as_ref()
                    .map(|s| s.can(PERM_FILE_ROOMS))
                    .unwrap_or(false);
            if rooms || files_admin || (!ch.permanent && here) {
                if menu_item(ui, Icon::Gear, crate::i18n::t("Room settings…"), TEXT()) {
                    acts.push(Action::EditChannel(id));
                    ui.close_menu();
                }
            }
            if reorder_ok {
                ui.horizontal(|ui| {
                    let s = self.sess.as_ref().unwrap();
                    if ui
                        .button("⏶")
                        .on_hover_text(crate::i18n::t("Move up"))
                        .clicked()
                    {
                        if let Some(m) = step(s, id, -1) {
                            acts.push(Action::Send(m));
                        }
                    }
                    if ui
                        .button("⏷")
                        .on_hover_text(crate::i18n::t("Move down"))
                        .clicked()
                    {
                        if let Some(m) = step(s, id, 1) {
                            acts.push(Action::Send(m));
                        }
                    }
                    ui.label(
                        RichText::new(crate::i18n::t("or drag the room"))
                            .size(11.0)
                            .color(FAINT()),
                    );
                });
            }
            if (rooms || files_admin || !ch.permanent)
                && menu_item(ui, Icon::Close, crate::i18n::t("Delete room"), RED())
            {
                acts.push(Action::DeleteChannel(id));
                ui.close_menu();
            }
        });

        for u in users {
            self.user_row(ui, &u, depth + 1, acts);
        }
        for (_, _, k) in kids {
            self.channel_node(ui, k, depth + 1, acts);
        }
    }

    fn user_row(
        &mut self,
        ui: &mut egui::Ui,
        u: &ClientInfo,
        depth: usize,
        acts: &mut Vec<Action>,
    ) {
        let accent = self.pal.accent;
        let avatar = self.avatar_tex(ui.ctx(), u);
        let group_icons: Vec<(Option<egui::TextureId>, String, u32)> = {
            let gs: Vec<GroupInfo> = self
                .sess
                .as_ref()
                .map(|s| {
                    s.groups
                        .iter()
                        .filter(|g| u.groups.contains(&g.id) && g.id != GROUP_USER)
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            gs.iter()
                .take(6)
                .map(|g| (self.group_tex(ui.ctx(), g), g.name.clone(), g.id))
                .collect()
        };
        let s = self.sess.as_ref().unwrap();
        let me = u.id == s.my_id;
        let my_perms = s.perms();
        let outranks = s.outranks(u);
        let s_power = s.me().map(|m| s.power_of(m)).unwrap_or(0);
        let in_other_room = u.channel_id != s.default_channel();
        let watching = s.watching.contains(&u.id);
        let talking = (if me {
            self.audio.shared.self_talking.load(Ordering::Relaxed)
        } else {
            self.audio.shared.is_talking(u.id)
        }) && !u.input_muted;
        let sel = self.selected == Sel::Client(u.id);
        // an admin who can move this person drags them onto another room
        let can_drag = !me && outranks && my_perms & PERM_MOVE != 0;
        let (rect, resp) = if can_drag {
            row_with(ui, Sense::click_and_drag())
        } else {
            row(ui, sel)
        };
        if can_drag && resp.drag_started() {
            self.drag_user = Some(u.id);
        }
        let p = ui.painter();
        let ir = Rect::from_center_size(
            pos2(rect.left() + 18.0 + depth as f32 * INDENT, rect.center().y),
            vec2(24.0, 24.0),
        );
        // avatar with a green ring while talking
        if talking {
            let t = ui.input(|i| i.time) as f32;
            let pulse = (t * 7.0).sin() * 0.5 + 0.5;
            let acc = self.pal.accent;
            p.circle_filled(ir.center(), 14.0 + pulse, acc.linear_multiply(0.18));
            p.circle_stroke(ir.center(), 11.5 + pulse, Stroke::new(2.0_f32, acc));
            ui.ctx().request_repaint();
        }
        match avatar {
            Some(t) => paint_round_image(p, ir, t),
            None => {
                p.circle_filled(ir.center(), 10.0, hash_color(&u.identity));
                p.text(
                    ir.center(),
                    egui::Align2::CENTER_CENTER,
                    initials(&u.nickname),
                    egui::FontId::proportional(8.5),
                    Color32::WHITE,
                );
            }
        }
        // status badge on the avatar corner
        let badge = Rect::from_center_size(ir.right_bottom() - vec2(2.0, 2.0), vec2(10.0, 10.0));
        let status = if u.output_muted {
            Some((Icon::SpeakerOff, RED()))
        } else if u.input_muted {
            Some((Icon::MicOff, RED()))
        } else if u.away {
            Some((Icon::Away, AMBER()))
        } else {
            None
        };
        if let Some((ic, col)) = status {
            p.circle_filled(badge.center(), 6.0, PANEL());
            icons::paint(p, badge.shrink(1.0), ic, col);
        }
        let mut name = u.nickname.clone();
        if u.away && !u.away_message.is_empty() {
            name = format!("{name}  [{}]", u.away_message);
        }
        let name_col = if u.away {
            FAINT()
        } else if talking {
            self.pal.accent
        } else {
            s.groups
                .iter()
                .filter(|g| u.groups.contains(&g.id))
                .find_map(|g| g.color)
                .map(|c| Color32::from_rgb(c[0], c[1], c[2]))
                .unwrap_or(TEXT())
        };
        let tx = rect.left() + 38.0 + depth as f32 * INDENT;
        let tw = p
            .text(
                pos2(tx, rect.center().y),
                egui::Align2::LEFT_CENTER,
                &name,
                egui::FontId::proportional(14.0),
                name_col,
            )
            .width();
        let mut bx = tx + tw + 6.0;
        if u.bot {
            bx += bot_tag(p, pos2(bx, rect.center().y), self.pal.accent) + 4.0;
        }
        // group icons against the right edge, in the order the groups are arranged
        let icons_w: f32 = group_icons
            .iter()
            .map(|(tex, _, gid)| {
                if *gid == GROUP_NEWCOMER && tex.is_none() {
                    p.layout_no_wrap(
                        crate::i18n::t("NEW").to_string(),
                        egui::FontId::proportional(9.5),
                        GREEN(),
                    )
                    .size()
                    .x + 12.0
                } else {
                    17.0
                }
            })
            .sum();
        let right_edge = rect.right() - 8.0 - icons_w;
        {
            let mut bx = right_edge;
            for (tex, gname, gid) in &group_icons {
                let r = Rect::from_center_size(pos2(bx + 7.0, rect.center().y), vec2(14.0, 14.0));
                if *gid == GROUP_NEWCOMER && tex.is_none() {
                    // hasn't accepted the rules yet
                    let g = p.layout_no_wrap(
                        crate::i18n::t("NEW").to_string(),
                        egui::FontId::proportional(9.5),
                        GREEN(),
                    );
                    let pill = Rect::from_min_size(
                        pos2(bx, rect.center().y - 7.0),
                        vec2(g.size().x + 8.0, 14.0),
                    );
                    p.rect_stroke(pill, Rounding::same(7.0), Stroke::new(1.0_f32, GREEN()));
                    p.galley(
                        pos2(pill.left() + 4.0, pill.center().y - g.size().y / 2.0),
                        g,
                        GREEN(),
                    );
                    bx += pill.width() + 4.0;
                    continue;
                }
                match tex {
                    Some(t) => {
                        p.image(
                            *t,
                            r,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                    None => {
                        let col = if gname == "SUPERADMIN" || gname == "ADMIN" {
                            AMBER()
                        } else {
                            FAINT()
                        };
                        icons::paint(
                            p,
                            r.shrink(1.0),
                            if gname == "SUPERADMIN" || gname == "ADMIN" {
                                Icon::Star
                            } else {
                                Icon::Shield
                            },
                            col,
                        );
                    }
                }
                bx += 17.0;
            }
        }
        let rect = Rect::from_min_max(rect.min, pos2(right_edge - 4.0, rect.max.y));
        // their own status, when they aren't playing something
        if u.game.is_empty() && !u.status.is_empty() && rect.right() - bx > 70.0 {
            let room_for = ((rect.right() - bx - 50.0) / 6.0).max(4.0) as usize;
            p.text(
                pos2(bx + 2.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                short(&u.status, room_for),
                egui::FontId::new(11.5, egui::FontFamily::Proportional),
                DIM(),
            );
        }
        // what they're playing
        if !u.game.is_empty() && rect.right() - bx > 60.0 {
            let gr = Rect::from_center_size(pos2(bx + 8.0, rect.center().y), vec2(13.0, 13.0));
            icons::paint(p, gr, Icon::Gamepad, GREEN().linear_multiply(0.85));
            let room_for = ((rect.right() - bx - 90.0) / 6.5).max(4.0) as usize;
            p.text(
                pos2(bx + 18.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                short(&u.game, room_for),
                egui::FontId::proportional(11.0),
                GREEN().linear_multiply(0.85),
            );
        }
        let mut live_rect = None;
        if u.stream.is_some() {
            let label = if watching {
                crate::i18n::t("WATCHING")
            } else {
                crate::i18n::t("LIVE")
            };
            let lw = p
                .layout_no_wrap(
                    label.to_string(),
                    egui::FontId::proportional(10.5),
                    Color32::WHITE,
                )
                .size()
                .x;
            let r =
                Rect::from_min_size(pos2(bx + 2.0, rect.center().y - 8.0), vec2(lw + 14.0, 16.0));
            p.rect_filled(
                r,
                Rounding::same(3.0),
                if watching { accent } else { RED() },
            );
            p.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(10.5),
                Color32::WHITE,
            );
            live_rect = Some(r);
        }
        let resp = resp.on_hover_text(
            group_icons
                .iter()
                .map(|(_, n, _)| n.as_str())
                .collect::<Vec<_>>()
                .join(" · "),
        );
        if resp.clicked() {
            let on_live = live_rect
                .zip(resp.interact_pointer_pos())
                .map(|(r, p)| r.contains(p))
                .unwrap_or(false);
            if on_live && !me {
                acts.push(if watching {
                    Action::Unwatch(u.id)
                } else {
                    Action::Watch(u.id)
                });
            } else if let Some(p) = resp.interact_pointer_pos() {
                acts.push(Action::Profile(u.id, p));
            }
            self.selected = Sel::Client(u.id);
        }
        if resp.double_clicked() && !me {
            acts.push(Action::OpenPrivate(u.id));
        }
        let uid = u.id;
        let ident = u.identity.clone();
        let has_stream = u.stream.is_some();
        let nick = u.nickname.clone();
        let can = |f: u32| my_perms & f != 0;
        resp.context_menu(|ui| {
            ui.set_min_width(230.0);
            menu_title(ui, &nick);
            if me {
                if menu_item(ui, Icon::User, crate::i18n::t("Change photo…"), TEXT()) {
                    acts.push(Action::PickImage(AssetPurpose::Avatar));
                    ui.close_menu();
                }
                if menu_item(ui, Icon::Gear, crate::i18n::t("Profile options…"), TEXT()) {
                    self.open_options(SettingsTab::Account);
                    ui.close_menu();
                }
                let away = self.away;
                if menu_item(
                    ui,
                    Icon::Away,
                    if away {
                        crate::i18n::t("I'm back")
                    } else {
                        crate::i18n::t("Set away")
                    },
                    TEXT(),
                ) {
                    acts.push(Action::ToggleAway);
                    ui.close_menu();
                }
                if can(PERM_PLAYER_DETAILS)
                    && menu_item(
                        ui,
                        Icon::Info,
                        crate::i18n::t("My connection details"),
                        TEXT(),
                    )
                {
                    acts.push(Action::Inspect(uid));
                    ui.close_menu();
                }
                if s_power >= 100 && can(PERM_ASSIGN_GROUPS) {
                    self.groups_menu(ui, uid, &ident, true, acts);
                }
                return;
            }
            if menu_item(ui, Icon::Chat, crate::i18n::t("Message"), TEXT()) {
                acts.push(Action::OpenPrivate(uid));
                ui.close_menu();
            }
            if menu_item(ui, Icon::Bell, crate::i18n::t("Nudge…"), TEXT()) {
                acts.push(Action::Poke(uid));
                ui.close_menu();
            }
            if has_stream {
                let label = if watching {
                    crate::i18n::t("Stop watching")
                } else {
                    crate::i18n::t("Watch live")
                };
                if menu_item(ui, Icon::Live, label, TEXT()) {
                    acts.push(if watching {
                        Action::Unwatch(uid)
                    } else {
                        Action::Watch(uid)
                    });
                    ui.close_menu();
                }
            }
            ui.separator();
            let mut v = self.s.user_volumes.get(&ident).copied().unwrap_or(1.0);
            let silenced = v <= 0.0;
            let label = if silenced {
                crate::i18n::t("Hear again")
            } else {
                crate::i18n::t("Silence for me")
            };
            if menu_item(
                ui,
                if silenced {
                    Icon::Speaker
                } else {
                    Icon::SpeakerOff
                },
                label,
                TEXT(),
            ) {
                self.s
                    .user_volumes
                    .insert(ident.clone(), if silenced { 1.0 } else { 0.0 });
                ui.close_menu();
            }
            ui.label(
                RichText::new(crate::i18n::t("Their volume (only for you)"))
                    .size(11.5)
                    .color(DIM()),
            );
            if ui
                .add(
                    egui::Slider::new(&mut v, 0.0..=2.0)
                        .custom_formatter(|x, _| format!("{:.0}%", x * 100.0)),
                )
                .changed()
            {
                self.s.user_volumes.insert(ident.clone(), v);
            }
            if menu_item(ui, Icon::Copy, crate::i18n::t("Copy name"), TEXT()) {
                ui.ctx().copy_text(nick.clone());
                ui.close_menu();
            }
            let moderation = outranks
                && (can(PERM_MOVE) || can(PERM_KICK) || can(PERM_BAN) || can(PERM_ASSIGN_GROUPS))
                || can(PERM_PLAYER_DETAILS);
            if moderation {
                ui.separator();
                ui.label(
                    RichText::new(crate::i18n::t("MODERATION"))
                        .size(10.5)
                        .color(FAINT()),
                );
            }
            if outranks
                && can(PERM_MOVE)
                && menu_item(ui, Icon::Move, crate::i18n::t("Bring to my room"), TEXT())
            {
                acts.push(Action::MoveHere(uid));
                ui.close_menu();
            }
            if outranks
                && can(PERM_KICK)
                && in_other_room
                && menu_item(
                    ui,
                    Icon::Disconnect,
                    crate::i18n::t("Kick from the room"),
                    TEXT(),
                )
            {
                acts.push(Action::KickFromRoom(uid));
                ui.close_menu();
            }
            let top = s_power >= 100;
            if (outranks || top) && can(PERM_ASSIGN_GROUPS) {
                self.groups_menu(ui, uid, &ident, me, acts);
            }
            // device, IP and network data: SUPERADMIN and ADMIN only
            if can(PERM_PLAYER_DETAILS)
                && menu_item(ui, Icon::Info, crate::i18n::t("Player details"), TEXT())
            {
                acts.push(Action::Inspect(uid));
                ui.close_menu();
            }
            if outranks
                && can(PERM_KICK)
                && menu_item(
                    ui,
                    Icon::Disconnect,
                    crate::i18n::t("Kick from the server"),
                    RED(),
                )
            {
                acts.push(Action::Kick(uid));
                ui.close_menu();
            }
            if outranks && can(PERM_BAN) && menu_item(ui, Icon::Lock, crate::i18n::t("Ban…"), RED())
            {
                acts.push(Action::Ban(uid));
                ui.close_menu();
            }
        });
    }

    /// The lives on stage: mine (a preview of what I send) and the ones I watch.
    pub fn stage_tiles(&self) -> Vec<u32> {
        let Some(s) = &self.sess else { return vec![] };
        let mut t = Vec::new();
        if s.my_stream.is_some() && !self.preview_hidden {
            t.push(s.my_id);
        }
        let mut w: Vec<u32> = s.watching.iter().copied().collect();
        w.sort_unstable();
        t.extend(w);
        t
    }

    fn stage_view(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>, fullscreen: bool) {
        let accent = self.pal.accent;
        let tiles = self.stage_tiles();
        let Some(s) = &self.sess else { return };
        if tiles.is_empty() {
            return;
        }
        let my_id = s.my_id;
        if self.live_focus.is_some_and(|f| !tiles.contains(&f)) {
            self.live_focus = None;
        }
        // the live the header and the footer talk about
        let cur = self
            .live_focus
            .or(self.stage.filter(|c| tiles.contains(c)))
            .unwrap_or(tiles[0]);
        self.stage = Some(cur);
        let mine = cur == my_id;
        let name = if mine {
            crate::i18n::t("You").to_string()
        } else {
            s.name_of(cur)
        };
        let info = if mine {
            s.my_stream.clone().unwrap_or_default()
        } else {
            s.clients
                .get(&cur)
                .and_then(|c| c.stream.clone())
                .unwrap_or_default()
        };
        let names: Vec<(u32, String)> = tiles
            .iter()
            .map(|id| {
                (
                    *id,
                    if *id == my_id {
                        crate::i18n::t("You (preview)").to_string()
                    } else {
                        s.name_of(*id)
                    },
                )
            })
            .collect();
        let view = self.p2p.as_ref().and_then(|p| p.view(cur));
        let connected = view
            .as_ref()
            .map(|v| v.connected.load(Ordering::Relaxed))
            .unwrap_or(false);
        let kbps = view
            .as_ref()
            .map(|v| v.kbps.load(Ordering::Relaxed))
            .unwrap_or(0);
        let relay = view
            .as_ref()
            .map(|v| v.relay.load(Ordering::Relaxed))
            .unwrap_or(false);
        let viewers = self.p2p.as_ref().map(|p| p.viewer_count()).unwrap_or(0);
        let fps_out = self.p2p.as_ref().map(|p| p.fps_out()).unwrap_or(0);
        let multi = tiles.len() > 1;

        if !fullscreen {
            ui.horizontal(|ui| {
                icons::icon(ui, Icon::Live, 18.0, RED());
                let title = if multi && self.live_focus.is_none() {
                    crate::tr!("{} lives · double-click one to make it bigger", tiles.len())
                } else if mine {
                    crate::tr!("Your live — {} (what the others see)", info.title)
                } else {
                    format!("{name} — {}", info.title)
                };
                ui.label(RichText::new(title).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !multi || self.live_focus.is_some() {
                        let tip = if mine {
                            crate::i18n::t("Hide the preview (you stay live)")
                        } else {
                            crate::i18n::t("Stop watching")
                        };
                        if theme::icon_button(ui, Icon::Close, false, false, accent, tip).clicked()
                        {
                            if mine {
                                self.preview_hidden = true;
                            } else {
                                acts.push(Action::Unwatch(cur));
                            }
                        }
                    }
                    let max = self.live_max;
                    if ui
                        .add(egui::Button::new(RichText::new("+").size(15.0)).frame(false))
                        .on_hover_text(crate::i18n::t("Larger"))
                        .clicked()
                    {
                        self.live_h = (self.live_h + 120.0).min(max);
                    }
                    if ui
                        .add(egui::Button::new(RichText::new("-").size(15.0)).frame(false))
                        .on_hover_text(crate::i18n::t("Smaller"))
                        .clicked()
                    {
                        self.live_h = (self.live_h - 120.0).max(120.0);
                    }
                    if mine
                        && theme::icon_button(
                            ui,
                            Icon::Gear,
                            false,
                            false,
                            accent,
                            crate::i18n::t("Live settings (without stopping)"),
                        )
                        .clicked()
                    {
                        acts.push(Action::OpenLiveSettings);
                    }
                    if !mine
                        && theme::icon_button(
                            ui,
                            Icon::Window,
                            false,
                            false,
                            accent,
                            crate::i18n::t("Open in its own window (e.g. on your other screen)"),
                        )
                        .clicked()
                    {
                        self.live_popout = true;
                    }
                    if theme::icon_button(
                        ui,
                        Icon::Fullscreen,
                        false,
                        false,
                        accent,
                        crate::i18n::t("Fullscreen (Esc to exit)"),
                    )
                    .clicked()
                    {
                        self.fullscreen = true;
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
                    }
                    if multi
                        && self.live_focus.is_some()
                        && ui.button(crate::i18n::t("Side by side")).clicked()
                    {
                        self.live_focus = None;
                    }
                });
            });
        }
        let full = ui.available_rect_before_wrap();
        let footer = if fullscreen { 0.0 } else { 26.0 };
        let vid = Rect::from_min_max(full.min, pos2(full.max.x, full.max.y - footer));
        ui.allocate_rect(full, Sense::hover());
        ui.painter().rect_filled(
            vid,
            Rounding::same(if fullscreen { 0.0 } else { 8.0 }),
            Color32::from_rgb(4, 5, 8),
        );
        let waiting = if connected {
            crate::i18n::t("Waiting for the first frame…")
        } else {
            crate::i18n::t("Setting up a direct P2P connection…")
        };
        // where each live goes: side by side, or one big with the others small in a corner
        let mut places: Vec<(u32, Rect, bool)> = Vec::new();
        match self.live_focus.filter(|_| multi) {
            Some(f) => {
                places.push((f, vid, false));
                let others: Vec<u32> = tiles.iter().copied().filter(|t| *t != f).collect();
                let w = (vid.width() * 0.22).clamp(120.0, 320.0);
                let h = w * 9.0 / 16.0;
                let mut y = vid.bottom() - 10.0 - h;
                for o in others {
                    let r = Rect::from_min_size(pos2(vid.right() - 10.0 - w, y), vec2(w, h));
                    if r.top() < vid.top() + 40.0 {
                        break;
                    }
                    places.push((o, r, true));
                    y -= h + 8.0;
                }
            }
            None => {
                let n = tiles.len();
                // the grid with the biggest pictures (16:9) for this many lives
                let mut best = (1usize, 0.0f32);
                for cols in 1..=n {
                    let rows = n.div_ceil(cols);
                    let cw = vid.width() / cols as f32;
                    let ch = vid.height() / rows as f32;
                    let pw = cw.min(ch * 16.0 / 9.0);
                    if pw > best.1 {
                        best = (cols, pw);
                    }
                }
                let cols = best.0;
                let rows = n.div_ceil(cols);
                let cw = vid.width() / cols as f32;
                let ch = vid.height() / rows as f32;
                for (i, id) in tiles.iter().enumerate() {
                    let (cx, cy) = ((i % cols) as f32, (i / cols) as f32);
                    let r = Rect::from_min_size(
                        pos2(vid.left() + cx * cw, vid.top() + cy * ch),
                        vec2(cw, ch),
                    )
                    .shrink(if n > 1 { 3.0 } else { 0.0 });
                    places.push((*id, r, false));
                }
            }
        }
        let mut focus_to: Option<Option<u32>> = None;
        let mut close: Option<u32> = None;
        for (id, r, small) in places {
            let resp = ui.interact(r, ui.id().with(("live_tile", id)), Sense::click());
            let p = ui.painter();
            if multi {
                p.rect_filled(r, Rounding::same(6.0), Color32::from_rgb(10, 11, 15));
            }
            match self.textures.get(&id) {
                Some((tex, _)) => {
                    let sz = tex.size_vec2();
                    let scale = (r.width() / sz.x).min(r.height() / sz.y);
                    p.image(
                        tex.id(),
                        Rect::from_center_size(r.center(), sz * scale),
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                None => {
                    p.text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        if id == my_id {
                            crate::i18n::t("Starting your preview…")
                        } else {
                            waiting
                        },
                        egui::FontId::proportional(if small { 11.0 } else { 15.0 }),
                        DIM(),
                    );
                }
            }
            if small {
                p.rect_stroke(
                    r,
                    Rounding::same(6.0),
                    Stroke::new(1.5_f32, Color32::from_white_alpha(90)),
                );
            }
            // my own live: a gear on hover to change it without stopping
            if id == my_id && ui.rect_contains_pointer(r) {
                let off = if multi { 56.0 } else { 34.0 };
                let gr = Rect::from_min_size(r.right_top() + vec2(-off, 6.0), vec2(22.0, 22.0));
                let gresp = ui.interact(gr, ui.id().with(("live_gear", id)), Sense::click());
                let p = ui.painter();
                p.circle_filled(
                    gr.center(),
                    11.0,
                    Color32::from_black_alpha(if gresp.hovered() { 220 } else { 150 }),
                );
                icons::paint(p, gr.shrink(4.0), Icon::Gear, Color32::WHITE);
                if gresp
                    .on_hover_text(crate::i18n::t("Live settings (without stopping)"))
                    .clicked()
                {
                    acts.push(Action::OpenLiveSettings);
                }
            }
            if multi {
                // who it is, and (on hover) a cross to close it
                let label = names
                    .iter()
                    .find(|(i, _)| *i == id)
                    .map(|(_, n)| n.clone())
                    .unwrap_or_default();
                let g = p.layout_no_wrap(label, egui::FontId::proportional(11.5), Color32::WHITE);
                let lr = Rect::from_min_size(
                    r.left_bottom() + vec2(6.0, -g.size().y - 10.0),
                    g.size() + vec2(10.0, 4.0),
                );
                p.rect_filled(lr, Rounding::same(4.0), Color32::from_black_alpha(160));
                p.galley(lr.min + vec2(5.0, 2.0), g, Color32::WHITE);
                if id == my_id {
                    icons::paint(
                        p,
                        Rect::from_center_size(
                            lr.right_center() + vec2(10.0, 0.0),
                            vec2(12.0, 12.0),
                        ),
                        Icon::Live,
                        RED(),
                    );
                }
                if ui.rect_contains_pointer(r) {
                    let xr =
                        Rect::from_min_size(r.right_top() + vec2(-28.0, 6.0), vec2(22.0, 22.0));
                    let xresp = ui.interact(xr, ui.id().with(("live_x", id)), Sense::click());
                    let p = ui.painter();
                    p.circle_filled(
                        xr.center(),
                        11.0,
                        Color32::from_black_alpha(if xresp.hovered() { 220 } else { 150 }),
                    );
                    icons::paint(p, xr.shrink(5.0), Icon::Close, Color32::WHITE);
                    if xresp.clicked() {
                        close = Some(id);
                    }
                    xresp.on_hover_text(if id == my_id {
                        crate::i18n::t("Hide the preview (you stay live)")
                    } else {
                        crate::i18n::t("Stop watching")
                    });
                }
                if close != Some(id) {
                    if resp.double_clicked() {
                        focus_to = Some(if self.live_focus == Some(id) {
                            None
                        } else {
                            Some(id)
                        });
                    } else if small && resp.clicked() {
                        focus_to = Some(Some(id));
                    } else if resp.clicked() {
                        self.stage = Some(id);
                    }
                }
                let tip = if small {
                    crate::i18n::t("Click: put this one big")
                } else if self.live_focus == Some(id) {
                    crate::i18n::t("Double-click: back to side by side")
                } else {
                    crate::i18n::t("Double-click: make it bigger")
                };
                resp.on_hover_text(tip);
            }
        }
        if let Some(f) = focus_to {
            self.live_focus = f;
            if let Some(id) = f {
                self.stage = Some(id);
            }
        }
        if let Some(id) = close {
            if id == my_id {
                self.preview_hidden = true;
            } else {
                acts.push(Action::Unwatch(id));
            }
        }
        if !fullscreen {
            let f = Rect::from_min_max(pos2(full.min.x, vid.max.y + 4.0), full.max);
            let mut c = ui.child_ui(f, Layout::left_to_right(Align::Center), None);
            let line = if mine {
                crate::tr!(
                    "{}×{} · {} fps sent · {} watching",
                    info.width,
                    info.height,
                    fps_out,
                    viewers
                )
            } else if relay {
                crate::tr!(
                    "{}×{} · {} fps · {} kbps · through the server",
                    info.width,
                    info.height,
                    info.fps,
                    kbps
                )
            } else {
                crate::tr!(
                    "{}×{} · {} fps · {} kbps · direct P2P",
                    info.width,
                    info.height,
                    info.fps,
                    kbps
                )
            };
            c.label(RichText::new(line).small().color(DIM()));
            if !mine && info.has_audio {
                c.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut g = *self.audio.shared.stream_gain.read();
                    ui.add(egui::Slider::new(&mut g, 0.0..=1.5).show_value(false));
                    ui.label(RichText::new(crate::i18n::t("Volume")).small().color(DIM()));
                    *self.audio.shared.stream_gain.write() = g;
                });
            }
        } else {
            let bar =
                Rect::from_min_size(full.min + vec2(12.0, 12.0), vec2(full.width() - 24.0, 36.0));
            let mut c = ui.child_ui(bar, Layout::left_to_right(Align::Center), None);
            egui::Frame::none()
                .fill(Color32::from_black_alpha(170))
                .rounding(Rounding::same(8.0))
                .inner_margin(egui::Margin::symmetric(10.0, 4.0))
                .show(&mut c, |ui| {
                    ui.label(
                        RichText::new(crate::tr!("{} — {}   ·   Esc to exit", name, info.title))
                            .strong(),
                    );
                    if theme::icon_button(
                        ui,
                        Icon::Close,
                        false,
                        false,
                        accent,
                        crate::i18n::t("Exit fullscreen"),
                    )
                    .clicked()
                    {
                        self.fullscreen = false;
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                    }
                });
        }
    }

    /// The live in its own window (second screen): just the picture, sized to fit.
    pub fn live_window(&mut self, ctx: &egui::Context) {
        let Some(s) = &self.sess else {
            self.live_popout = false;
            return;
        };
        if !self.live_popout || s.watching.is_empty() {
            return;
        }
        let watching: Vec<u32> = s.watching.iter().copied().collect();
        let cur = self
            .stage
            .filter(|c| watching.contains(c))
            .unwrap_or(watching[0]);
        let name = s.name_of(cur);
        let info = s
            .clients
            .get(&cur)
            .and_then(|c| c.stream.clone())
            .unwrap_or_default();
        let names: Vec<(u32, String)> = watching.iter().map(|id| (*id, s.name_of(*id))).collect();
        let title = format!("{name} — {} · SPEAK2MUCH", info.title);
        let builder = egui::ViewportBuilder::default()
            .with_title(&title)
            .with_inner_size([960.0, 580.0])
            .with_min_inner_size([320.0, 200.0]);
        let mut close = false;
        let mut pick = None;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("s2m_live"),
            builder,
            |ctx, _class| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::none().fill(Color32::BLACK))
                    .show(ctx, |ui| {
                        let full = ui.max_rect();
                        match self.textures.get(&cur) {
                            Some((tex, _)) => {
                                let sz = tex.size_vec2();
                                let scale = (full.width() / sz.x).min(full.height() / sz.y);
                                ui.painter().image(
                                    tex.id(),
                                    Rect::from_center_size(full.center(), sz * scale),
                                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                            }
                            None => {
                                ui.painter().text(
                                    full.center(),
                                    egui::Align2::CENTER_CENTER,
                                    crate::i18n::t("Waiting for the first frame…"),
                                    egui::FontId::proportional(15.0),
                                    DIM(),
                                );
                            }
                        }
                        // when the mouse is over the window: who, other lives, back to the main window
                        if ui.rect_contains_pointer(full) {
                            let bar = Rect::from_min_size(
                                full.min + vec2(10.0, 10.0),
                                vec2(full.width() - 20.0, 34.0),
                            );
                            let mut c =
                                ui.child_ui(bar, Layout::left_to_right(Align::Center), None);
                            egui::Frame::none()
                                .fill(Color32::from_black_alpha(170))
                                .rounding(Rounding::same(6.0))
                                .inner_margin(egui::Margin::symmetric(10.0, 4.0))
                                .show(&mut c, |ui| {
                                    icons::icon(ui, Icon::Live, 14.0, RED());
                                    ui.label(
                                        RichText::new(format!("{name} — {}", info.title))
                                            .color(Color32::WHITE),
                                    );
                                    if names.len() > 1 {
                                        for (id, n) in &names {
                                            if ui.selectable_label(*id == cur, n).clicked() {
                                                pick = Some(*id);
                                            }
                                        }
                                    }
                                    if ui
                                        .button(crate::i18n::t("Back to the main window"))
                                        .clicked()
                                    {
                                        close = true;
                                    }
                                });
                        }
                        if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
                            let fs = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fs));
                        }
                    });
                if ctx.input(|i| i.viewport().close_requested()) {
                    close = true;
                }
            },
        );
        if let Some(p) = pick {
            self.stage = Some(p);
        }
        if close {
            self.live_popout = false;
        }
    }

    fn draw_toasts(&mut self, ctx: &egui::Context) {
        if self.toasts.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::new("toasts"))
            .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-16.0, -40.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.vertical(|ui| {
                    for t in self.toasts.iter() {
                        let col = match t.kind {
                            ToastKind::Info => self.pal.accent,
                            ToastKind::Ok => GREEN(),
                            ToastKind::Warn => AMBER(),
                            ToastKind::Poke => CYAN(),
                        };
                        egui::Frame::none()
                            .fill(CARD_HI())
                            .rounding(Rounding::same(4.0))
                            .stroke(Stroke::new(1.0_f32, col.linear_multiply(0.7)))
                            .inner_margin(egui::Margin::symmetric(12.0, 9.0))
                            .shadow(egui::epaint::Shadow {
                                offset: vec2(0.0, 6.0),
                                blur: 18.0,
                                spread: 0.0,
                                color: Color32::from_black_alpha(120),
                            })
                            .show(ui, |ui| {
                                ui.set_max_width(360.0);
                                ui.horizontal(|ui| {
                                    let (r, _) =
                                        ui.allocate_exact_size(vec2(4.0, 18.0), Sense::hover());
                                    ui.painter().rect_filled(r, Rounding::same(2.0), col);
                                    ui.add(egui::Label::new(&t.text).wrap());
                                });
                            });
                        ui.add_space(6.0);
                    }
                });
            });
    }
}

// ================================================================ helpers
/// Phones and narrow windows list every room; computers only the voice rooms.
pub fn pages_in_list(ctx: &egui::Context) -> bool {
    crate::mobile() || ctx.screen_rect().width() < 640.0
}

/// A person's row: plain (no shade, no fill when picked), a faint hover only.
fn row(ui: &mut egui::Ui, _selected: bool) -> (Rect, egui::Response) {
    let w = ui.available_width().max(200.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, ROW), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, Rounding::same(6.0), TEXT().gamma_multiply(0.05));
    }
    (rect, resp)
}

fn row_with(ui: &mut egui::Ui, sense: Sense) -> (Rect, egui::Response) {
    let w = ui.available_width().max(200.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, ROW), sense);
    if resp.hovered() || resp.dragged() {
        ui.painter()
            .rect_filled(rect, Rounding::same(6.0), TEXT().gamma_multiply(0.05));
    }
    (rect, resp)
}

fn row_s(ui: &mut egui::Ui, selected: bool, sense: Sense) -> (Rect, egui::Response) {
    let w = ui.available_width().max(200.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, ROW), sense);
    if selected {
        ui.painter()
            .rect_filled(rect, Rounding::same(6.0), ACCENT_BG());
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(rect, Rounding::same(6.0), CARD_HI());
    } else {
        // a very light shade on every room, so each one stands apart at a glance
        ui.painter().rect_filled(
            rect.shrink2(vec2(0.0, 1.0)),
            Rounding::same(6.0),
            TEXT().gamma_multiply(0.04),
        );
    }
    (rect, resp)
}

pub fn kind_icon(k: RoomKind) -> Icon {
    match k {
        RoomKind::Voice => Icon::Channel,
        RoomKind::Text => Icon::Chat,
        RoomKind::Info => Icon::Bell,
        RoomKind::Forum => Icon::Copy,
        RoomKind::Files => Icon::Folder,
    }
}

/// "N NEW" pill ending at `right`; returns its left edge.
pub fn new_badge_pub(p: &egui::Painter, right: egui::Pos2, n: u32) -> f32 {
    new_badge(p, right, n)
}

fn new_badge(p: &egui::Painter, right: egui::Pos2, n: u32) -> f32 {
    let t = if n > 99 {
        "99+".to_string()
    } else {
        n.to_string()
    };
    let g = p.layout_no_wrap(t, egui::FontId::proportional(10.5), Color32::WHITE);
    let r = Rect::from_min_max(
        pos2(right.x - g.size().x - 12.0, right.y - 8.0),
        pos2(right.x, right.y + 8.0),
    );
    p.rect_filled(r, Rounding::same(8.0), RED());
    p.galley(r.center() - g.size() / 2.0, g, Color32::WHITE);
    r.left()
}

/// Where a dragged room would land.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DropAt {
    Before(u32),
    After(u32),
    Inside(u32),
}

/// Rooms next to each other, in list order.
fn siblings(s: &Session, parent: Option<u32>) -> Vec<u32> {
    let mut v: Vec<(i32, String, u32)> = s
        .channels
        .values()
        .filter(|c| c.parent == parent)
        .map(|c| (c.order, c.name.clone(), c.id))
        .collect();
    v.sort();
    v.into_iter().map(|x| x.2).collect()
}

/// `true` when `node` is `root` or inside it.
fn inside(s: &Session, node: u32, root: u32) -> bool {
    let mut cur = Some(node);
    for _ in 0..64 {
        match cur {
            Some(c) if c == root => return true,
            Some(c) => cur = s.channels.get(&c).and_then(|x| x.parent),
            None => return false,
        }
    }
    false
}

/// The message that puts `dragged` at `at`.
fn drop_message(s: &Session, dragged: u32, at: DropAt) -> Option<ClientMsg> {
    let parent_of = |id: u32| s.channels.get(&id).map(|c| c.parent);
    let (parent, before) = match at {
        DropAt::Before(t) => (parent_of(t)?, Some(t)),
        DropAt::After(t) => {
            let p = parent_of(t)?;
            let sib: Vec<u32> = siblings(s, p)
                .into_iter()
                .filter(|x| *x != dragged)
                .collect();
            let i = sib.iter().position(|x| *x == t)?;
            (p, sib.get(i + 1).copied())
        }
        DropAt::Inside(t) => (Some(t), None),
    };
    if let Some(p) = parent {
        if inside(s, p, dragged) {
            return None;
        }
    }
    Some(ClientMsg::MoveRoom {
        channel_id: dragged,
        parent,
        before,
    })
}

/// Move one place up (-1) or down (+1) among its siblings.
fn step(s: &Session, id: u32, delta: i32) -> Option<ClientMsg> {
    let parent = s.channels.get(&id)?.parent;
    let sib = siblings(s, parent);
    let i = sib.iter().position(|x| *x == id)? as i32;
    let j = i + delta;
    if j < 0 || j >= sib.len() as i32 {
        return None;
    }
    let target = sib[j as usize];
    drop_message(
        s,
        id,
        if delta < 0 {
            DropAt::Before(target)
        } else {
            DropAt::After(target)
        },
    )
}

impl App {
    /// Drag a room: start on drag, show where it would land while over another room.
    fn room_drag(&mut self, ui: &egui::Ui, resp: &egui::Response, id: u32, can_hold: bool) {
        if resp.drag_started() {
            self.drag_room = Some(id);
        }
        let Some(dragged) = self.drag_room else {
            return;
        };
        let Some(pos) = ui.ctx().pointer_hover_pos() else {
            return;
        };
        let r = resp.rect;
        if !r.contains(pos) || dragged == id {
            return;
        }
        let Some(s) = self.sess.as_ref() else { return };
        if inside(s, id, dragged) {
            return; // not into itself
        }
        let y = (pos.y - r.top()) / r.height().max(1.0);
        let at = if can_hold {
            if y < 0.28 {
                DropAt::Before(id)
            } else if y > 0.72 {
                DropAt::After(id)
            } else {
                DropAt::Inside(id)
            }
        } else if y < 0.5 {
            DropAt::Before(id)
        } else {
            DropAt::After(id)
        };
        self.drop_target = Some(at);
        let p = ui.painter();
        let col = self.pal.accent;
        match at {
            DropAt::Before(_) => {
                p.hline(r.x_range(), r.top(), Stroke::new(3.0_f32, col));
                p.circle_filled(pos2(r.left() + 3.0, r.top()), 4.0, col);
            }
            DropAt::After(_) => {
                p.hline(r.x_range(), r.bottom(), Stroke::new(3.0_f32, col));
                p.circle_filled(pos2(r.left() + 3.0, r.bottom()), 4.0, col);
            }
            DropAt::Inside(_) => {
                p.rect_stroke(
                    r.shrink(1.0),
                    Rounding::same(4.0),
                    Stroke::new(2.0_f32, col),
                );
            }
        }
    }

    /// A person being dragged: their name follows the mouse; dropped on a voice
    /// room, the server moves them there.
    fn finish_user_drag(&mut self, ui: &egui::Ui, acts: &mut Vec<Action>) {
        let Some(uid) = self.drag_user else {
            return;
        };
        let target = self.user_drop.take();
        let ctx = ui.ctx().clone();
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        if let (Some(pos), Some(s)) = (ctx.pointer_hover_pos(), self.sess.as_ref()) {
            let name = s
                .clients
                .get(&uid)
                .map(|c| c.nickname.clone())
                .unwrap_or_default();
            let text = match target.and_then(|t| s.channels.get(&t)) {
                Some(c) => format!("{name}  →  {}", c.shown()),
                None => name,
            };
            let p = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Tooltip,
                egui::Id::new("user_drag"),
            ));
            let g = p.layout_no_wrap(text, egui::FontId::proportional(12.5), Color32::WHITE);
            let r = Rect::from_min_size(pos + vec2(14.0, 6.0), g.size() + vec2(16.0, 8.0));
            p.rect_filled(r, Rounding::same(4.0), self.pal.accent);
            p.galley(r.min + vec2(8.0, 4.0), g, Color32::WHITE);
        }
        if ctx.input(|i| i.pointer.any_released() || !i.pointer.any_down()) {
            if let (Some(t), Some(s)) = (target, self.sess.as_ref()) {
                if s.clients.get(&uid).is_some_and(|c| c.channel_id != t) {
                    acts.push(Action::Send(ClientMsg::Move {
                        client_id: uid,
                        channel_id: t,
                    }));
                }
            }
            self.drag_user = None;
        }
        ctx.request_repaint();
    }

    /// While dragging: a label follows the mouse; on release, ask the server.
    fn finish_room_drag(&mut self, ui: &egui::Ui, acts: &mut Vec<Action>) {
        let Some(dragged) = self.drag_room else {
            return;
        };
        let ctx = ui.ctx().clone();
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        if let (Some(pos), Some(s)) = (ctx.pointer_hover_pos(), self.sess.as_ref()) {
            let name = s
                .channels
                .get(&dragged)
                .map(|c| c.shown().to_string())
                .unwrap_or_default();
            let tip = match self.drop_target {
                Some(DropAt::Inside(t)) => crate::tr!(
                    "into {}",
                    s.channels.get(&t).map(|c| c.shown()).unwrap_or("")
                ),
                Some(_) => crate::i18n::t("move here").to_string(),
                None => String::new(),
            };
            let p = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Tooltip,
                egui::Id::new("room_drag"),
            ));
            let g = p.layout_no_wrap(
                format!("{name}   {tip}"),
                egui::FontId::proportional(12.5),
                Color32::WHITE,
            );
            let r = Rect::from_min_size(pos + vec2(14.0, 6.0), g.size() + vec2(16.0, 8.0));
            p.rect_filled(r, Rounding::same(4.0), self.pal.accent);
            p.galley(r.min + vec2(8.0, 4.0), g, Color32::WHITE);
        }
        if ctx.input(|i| i.pointer.any_released() || !i.pointer.any_down()) {
            if let (Some(at), Some(s)) = (self.drop_target, self.sess.as_ref()) {
                if let Some(m) = drop_message(s, dragged, at) {
                    acts.push(Action::Send(m));
                }
            }
            self.drag_room = None;
            self.drop_target = None;
        }
        ctx.request_repaint();
    }
}

/// Image clipped to a circle (approximated with a rounded rect).
pub fn paint_round_image(p: &egui::Painter, r: Rect, tex: egui::TextureId) {
    let shape = super::shell::textured(
        r,
        Rounding::same(r.width() / 2.0),
        tex,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
    );
    p.add(shape);
}

/// Height of a room row that has a banner when the picture isn't known yet.
pub const ROOM_BANNER_H: f32 = 84.0;

/// A banner row as tall as the picture needs to be shown whole at this width.
pub fn room_banner_height(width: f32, img: egui::Vec2) -> f32 {
    if img.x < 1.0 || img.y < 1.0 {
        return ROOM_BANNER_H;
    }
    (width * img.y / img.x).clamp(36.0, 360.0)
}

/// A room row with a banner picture behind it (also used as preview in room settings).
pub fn paint_room_preview(
    p: &egui::Painter,
    r: Rect,
    banner: Option<(egui::TextureId, egui::Vec2)>,
    icon: &str,
    name: &str,
    people: usize,
    max: u32,
    kind: RoomKind,
) {
    match banner {
        Some((tex, size)) => {
            let shape = super::shell::textured(
                r,
                Rounding::same(4.0),
                tex,
                super::shell::cover_uv(size, r.size()),
            );
            p.add(shape);
            // shade the lower half (clear on top, dark at the bottom) so the name stands out
            let band = Rect::from_min_max(pos2(r.left(), r.bottom() - 28.0), r.max);
            let top = r.top() + r.height() * 0.35;
            let mut m = egui::Mesh::default();
            let clear = Color32::from_black_alpha(0);
            let dark = Color32::from_black_alpha(215);
            m.colored_vertex(pos2(r.left(), top), clear);
            m.colored_vertex(pos2(r.right(), top), clear);
            m.colored_vertex(pos2(r.right(), r.bottom() - 4.0), dark);
            m.colored_vertex(pos2(r.left(), r.bottom() - 4.0), dark);
            m.add_triangle(0, 1, 2);
            m.add_triangle(0, 2, 3);
            p.add(m);
            p.rect_filled(
                Rect::from_min_max(pos2(r.left(), r.bottom() - 4.0), r.max),
                Rounding {
                    nw: 0.0,
                    ne: 0.0,
                    sw: 4.0,
                    se: 4.0,
                },
                dark,
            );
            let mut x = r.left() + 8.0;
            if !icon.is_empty() {
                x += p
                    .text(
                        pos2(x, band.center().y),
                        egui::Align2::LEFT_CENTER,
                        icon,
                        egui::FontId::proportional(13.0),
                        Color32::WHITE,
                    )
                    .width()
                    + 5.0;
            } else {
                icons::paint(
                    p,
                    Rect::from_center_size(pos2(x + 6.0, band.center().y), vec2(12.0, 12.0)),
                    kind_icon(kind),
                    Color32::WHITE,
                );
                x += 18.0;
            }
            // bold, with a soft shadow
            let f = super::markup::bold_font(15.0);
            p.text(
                pos2(x + 1.0, band.center().y + 1.0),
                egui::Align2::LEFT_CENTER,
                name,
                f.clone(),
                Color32::from_black_alpha(200),
            );
            p.text(
                pos2(x, band.center().y),
                egui::Align2::LEFT_CENTER,
                name,
                f,
                Color32::WHITE,
            );
            if !kind.is_text() {
                let occ = if max > 0 {
                    format!("{people}/{max}")
                } else {
                    people.to_string()
                };
                let g = p.layout_no_wrap(occ, egui::FontId::proportional(11.0), Color32::WHITE);
                let pill = Rect::from_min_size(
                    pos2(r.right() - g.size().x - 26.0, band.center().y - 8.0),
                    vec2(g.size().x + 20.0, 16.0),
                );
                p.rect_filled(
                    pill,
                    Rounding::same(8.0),
                    if people > 0 {
                        GREEN()
                    } else {
                        Color32::from_black_alpha(160)
                    },
                );
                icons::paint(
                    p,
                    Rect::from_center_size(
                        pos2(pill.left() + 8.0, pill.center().y),
                        vec2(9.0, 9.0),
                    ),
                    Icon::User,
                    Color32::WHITE,
                );
                p.galley(
                    pos2(pill.left() + 14.0, pill.center().y - g.size().y / 2.0),
                    g,
                    Color32::WHITE,
                );
            }
        }
        None => {
            p.rect_filled(r, Rounding::same(3.0), CARD());
            let ir = Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), vec2(14.0, 14.0));
            if icon.is_empty() {
                icons::paint(p, ir, kind_icon(kind), DIM());
            } else {
                p.text(
                    ir.center(),
                    egui::Align2::CENTER_CENTER,
                    icon,
                    egui::FontId::proportional(13.0),
                    TEXT(),
                );
            }
            p.text(
                pos2(r.left() + 28.0, r.center().y),
                egui::Align2::LEFT_CENTER,
                name,
                egui::FontId::proportional(14.0),
                TEXT(),
            );
        }
    }
}

/// `[cspacer]TEXT` (centre), `[lspacer]` (left), `[rspacer]` (right), `[*spacer]-` (repeat).
fn spacer_row(ui: &mut egui::Ui, kind: char, text: &str, sense: Sense) -> egui::Response {
    let w = ui.available_width().max(200.0);
    ui.add_space(6.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 26.0), sense);
    let p = ui.painter();
    let font = super::markup::bold_font(12.0);
    let y = rect.center().y;
    match kind {
        '*' => {
            if !text.is_empty() {
                let unit = p
                    .layout_no_wrap(text.to_string(), font.clone(), FAINT())
                    .size()
                    .x
                    .max(4.0);
                let n = ((rect.width() - 16.0) / unit) as usize;
                p.text(
                    pos2(rect.left() + 8.0, y),
                    egui::Align2::LEFT_CENTER,
                    text.repeat(n.min(400)),
                    font,
                    FAINT(),
                );
            }
        }
        _ => {
            let (anchor, x) = match kind {
                'l' => (egui::Align2::LEFT_CENTER, rect.left() + 8.0),
                'r' => (egui::Align2::RIGHT_CENTER, rect.right() - 8.0),
                _ => (egui::Align2::CENTER_CENTER, rect.center().x),
            };
            // section titles: bold, tinted with the accent, with lines that fade out
            let col = ACCENT().linear_multiply(0.55).gamma_multiply(1.0);
            let tcol = if is_dark() {
                Color32::from_gray(205)
            } else {
                Color32::from_gray(70)
            };
            let tr = p.text(pos2(x, y), anchor, text, font, tcol);
            let line = |a: f32, b: f32, fade_right: bool| {
                if b - a < 4.0 {
                    return;
                }
                let mut m = egui::Mesh::default();
                let (ca, cb) = if fade_right {
                    (col, Color32::TRANSPARENT)
                } else {
                    (Color32::TRANSPARENT, col)
                };
                m.colored_vertex(pos2(a, y - 1.0), ca);
                m.colored_vertex(pos2(b, y - 1.0), cb);
                m.colored_vertex(pos2(b, y + 1.0), cb);
                m.colored_vertex(pos2(a, y + 1.0), ca);
                m.add_triangle(0, 1, 2);
                m.add_triangle(0, 2, 3);
                p.add(m);
            };
            if !text.is_empty() {
                match kind {
                    'c' => {
                        line(rect.left() + 8.0, tr.left() - 10.0, false);
                        line(tr.right() + 10.0, rect.right() - 8.0, true);
                    }
                    'l' => line(tr.right() + 10.0, rect.right() - 8.0, true),
                    'r' => line(rect.left() + 8.0, tr.left() - 10.0, false),
                    _ => {}
                }
            }
        }
    }
    resp
}

fn icon_rect(rect: Rect, depth: usize) -> Rect {
    Rect::from_center_size(
        pos2(rect.left() + 18.0 + depth as f32 * INDENT, rect.center().y),
        vec2(15.0, 15.0),
    )
}

fn text_pos(rect: Rect, depth: usize) -> egui::Pos2 {
    pos2(rect.left() + 36.0 + depth as f32 * INDENT, rect.center().y)
}

/// Each kind of room has its colour, so the list reads at a glance.
pub fn kind_color(k: RoomKind) -> Color32 {
    match k {
        RoomKind::Voice => ACCENT(),
        RoomKind::Text => CYAN(),
        RoomKind::Info => AMBER(),
        RoomKind::Forum => Color32::from_rgb(160, 115, 235),
        RoomKind::Files => GREEN(),
    }
}

pub fn tab(
    ui: &mut egui::Ui,
    ic: Icon,
    label: &str,
    unread: u32,
    sel: bool,
    accent: Color32,
    closable: bool,
) -> (egui::Response, bool) {
    let font = egui::FontId::proportional(13.0);
    let tw = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), TEXT())
        .size()
        .x;
    let extra = if unread > 0 { 24.0 } else { 0.0 } + if closable { 18.0 } else { 0.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(tw + 36.0 + extra, 26.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(
        rect,
        Rounding {
            nw: 6.0,
            ne: 6.0,
            sw: 0.0,
            se: 0.0,
        },
        if sel {
            BG()
        } else if resp.hovered() {
            CARD_HI()
        } else {
            CARD()
        },
    );
    if sel {
        p.line_segment(
            [
                rect.left_top() + vec2(4.0, 0.0),
                rect.right_top() - vec2(4.0, 0.0),
            ],
            Stroke::new(2.0_f32, accent),
        );
    }
    icons::paint(
        p,
        Rect::from_center_size(pos2(rect.left() + 14.0, rect.center().y), vec2(13.0, 13.0)),
        ic,
        if sel { accent } else { DIM() },
    );
    p.text(
        pos2(rect.left() + 26.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font,
        if sel { TEXT() } else { DIM() },
    );
    let mut x = rect.left() + 30.0 + tw;
    if unread > 0 {
        let b = Rect::from_min_size(pos2(x, rect.center().y - 8.0), vec2(20.0, 16.0));
        p.rect_filled(b, Rounding::same(8.0), RED());
        p.text(
            b.center(),
            egui::Align2::CENTER_CENTER,
            unread.min(99).to_string(),
            egui::FontId::proportional(10.0),
            Color32::WHITE,
        );
        x += 24.0;
    }
    let mut close = false;
    if closable {
        let cr = Rect::from_center_size(pos2(x + 7.0, rect.center().y), vec2(12.0, 12.0));
        let hover = resp
            .hover_pos()
            .map(|p| cr.expand(3.0).contains(p))
            .unwrap_or(false);
        icons::paint(p, cr, Icon::Close, if hover { RED() } else { FAINT() });
        close = resp.clicked() && hover;
    }
    (resp, close)
}

pub fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

fn menu_title(ui: &mut egui::Ui, text: &str) {
    ui.label(
        RichText::new(short(text, 28))
            .size(13.0)
            .strong()
            .color(TEXT()),
    );
    ui.add_space(2.0);
}

/// One row of a right-click menu: icon + label, full width, highlighted on hover.
pub fn menu_item(ui: &mut egui::Ui, ic: Icon, label: &str, col: Color32) -> bool {
    let w = ui.available_width().max(200.0);
    let (r, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(r, Rounding::same(3.0), ACCENT_BG());
    }
    icons::paint(
        ui.painter(),
        Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), vec2(14.0, 14.0)),
        ic,
        if col == TEXT() { DIM() } else { col },
    );
    ui.painter().text(
        pos2(r.left() + 30.0, r.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.0),
        col,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// The little "BOT" pill after a bot's name; returns its width.
pub fn bot_tag(p: &egui::Painter, left_center: egui::Pos2, accent: Color32) -> f32 {
    let g = p.layout_no_wrap(
        "BOT".to_string(),
        egui::FontId::proportional(9.5),
        Color32::WHITE,
    );
    let pill = Rect::from_min_size(
        pos2(left_center.x, left_center.y - 7.0),
        vec2(g.size().x + 8.0, 14.0),
    );
    p.rect_filled(pill, Rounding::same(4.0), accent);
    p.galley(
        pos2(pill.left() + 4.0, pill.center().y - g.size().y / 2.0),
        g,
        Color32::WHITE,
    );
    pill.width()
}
