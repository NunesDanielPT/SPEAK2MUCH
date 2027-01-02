//! The right-hand conversation: tabs, room description, message bubbles with
//! avatars, date separators, reactions, link previews and pictures;
//! announcement rooms drawn as cards; forum rooms as a list of posts.
#![allow(deprecated)]

use super::app::*;
use super::icons::{self, Icon};
use super::main_view::{paint_round_image, short};
use super::theme::*;
use chrono::TimeZone;
use eframe::egui::{
    self, pos2, vec2, Align, Color32, Layout, Rect, RichText, Rounding, Sense, Stroke,
};
use s2m_proto::*;

const GROUP_GAP: u64 = 5 * 60;

pub fn local(ts: u64) -> chrono::DateTime<chrono::Local> {
    chrono::Local
        .timestamp_opt(ts as i64, 0)
        .single()
        .unwrap_or_else(chrono::Local::now)
}

fn day_label(ts: u64) -> String {
    let d = local(ts).date_naive();
    let today = chrono::Local::now().date_naive();
    if d == today {
        crate::i18n::t("Today").to_string()
    } else if today.pred_opt() == Some(d) {
        crate::i18n::t("Yesterday").to_string()
    } else {
        d.format("%d/%m/%Y").to_string()
    }
}

/// Colour of a file badge, by kind of file.
fn ext_color(ext: &str) -> Color32 {
    match ext {
        "PNG" | "JPG" | "JPEG" | "GIF" | "WEBP" | "BMP" => Color32::from_rgb(46, 150, 100),
        "MP4" | "MKV" | "MOV" | "AVI" | "WEBM" => Color32::from_rgb(190, 70, 70),
        "MP3" | "WAV" | "OGG" | "FLAC" => Color32::from_rgb(150, 90, 200),
        "ZIP" | "RAR" | "7Z" | "GZ" => Color32::from_rgb(200, 140, 40),
        "PDF" => Color32::from_rgb(210, 60, 50),
        "TXT" | "CFG" | "INI" | "JSON" | "MD" => Color32::from_rgb(90, 110, 140),
        "EXE" | "MSI" => Color32::from_rgb(60, 110, 200),
        _ => Color32::from_rgb(110, 120, 135),
    }
}

fn file_action(ui: &mut egui::Ui, icon: Icon, tip: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, Rounding::same(4.0), LINE());
    }
    icons::paint(
        ui.painter(),
        r.shrink(7.0),
        icon,
        if icon == Icon::Trash { RED() } else { DIM() },
    );
    resp.on_hover_text(tip)
}

pub fn ago(ts: u64) -> String {
    let d = unix_now().saturating_sub(ts);
    match d {
        0..=59 => crate::i18n::t("now").to_string(),
        60..=3599 => format!("{} min", d / 60),
        3600..=86399 => format!("{} h", d / 3600),
        _ => format!("{} d", d / 86400),
    }
}

impl App {
    fn name_color(&self, identity: &str, name: &str) -> Color32 {
        let Some(s) = &self.sess else {
            return hash_color(name);
        };
        s.clients
            .values()
            .find(|c| c.identity == identity)
            .and_then(|c| {
                s.groups
                    .iter()
                    .filter(|g| c.groups.contains(&g.id))
                    .find_map(|g| g.color)
            })
            .map(|c| Color32::from_rgb(c[0], c[1], c[2]))
            .unwrap_or_else(|| hash_color(identity))
    }

    fn face(&mut self, ui: &mut egui::Ui, identity: &str, name: &str, size: f32) {
        let client = self
            .sess
            .as_ref()
            .and_then(|s| s.clients.values().find(|c| c.identity == identity).cloned());
        let (r, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
        match client.as_ref().and_then(|c| self.avatar_tex(ui.ctx(), c)) {
            Some(t) => paint_round_image(ui.painter(), r, t),
            None => {
                ui.painter()
                    .circle_filled(r.center(), size / 2.0, hash_color(identity));
                ui.painter().text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    initials(name),
                    egui::FontId::proportional(size * 0.38),
                    Color32::WHITE,
                );
            }
        }
    }

    /// Formatted text (see markup.rs).
    fn rich_text(
        &mut self,
        ui: &mut egui::Ui,
        text: &str,
        size: f32,
        info_room: bool,
        acts: &mut Vec<Action>,
    ) {
        self.markup(ui, text, size, info_room, acts);
    }

    fn picture(&mut self, ui: &mut egui::Ui, hash: &str, max_w: f32, max_h: f32) {
        let key = self
            .sess
            .as_ref()
            .map(|s| s.key.clone())
            .unwrap_or_default();
        match self.dir.tex(ui.ctx(), &key, hash) {
            Some((t, size)) => {
                let scale = (max_w / size.x).min(max_h / size.y).min(1.0);
                ui.add(egui::Image::new((t, size * scale)).rounding(Rounding::same(4.0)));
            }
            None => {
                let (r, _) = ui.allocate_exact_size(vec2(max_w.min(240.0), 80.0), Sense::hover());
                ui.painter().rect_filled(r, Rounding::same(4.0), CARD_HI());
            }
        }
    }

    fn preview_card(&mut self, ui: &mut egui::Ui, p: &LinkPreview, max_w: f32) {
        let bar = p
            .color
            .map(|c| Color32::from_rgb(c[0], c[1], c[2]))
            .unwrap_or(ACCENT());
        let resp = egui::Frame::none()
            .fill(CARD_HI())
            .rounding(Rounding::same(4.0))
            .inner_margin(egui::Margin {
                left: 12.0,
                right: 10.0,
                top: 8.0,
                bottom: 8.0,
            })
            .show(ui, |ui| {
                ui.set_max_width(max_w);
                ui.spacing_mut().item_spacing.y = 3.0;
                if !p.site.is_empty() {
                    ui.label(RichText::new(&p.site).size(11.0).color(DIM()));
                }
                if !p.title.is_empty() {
                    ui.hyperlink_to(
                        RichText::new(&p.title).size(13.5).strong().color(ACCENT()),
                        &p.url,
                    );
                }
                if !p.description.is_empty() {
                    ui.add(
                        egui::Label::new(
                            RichText::new(short(&p.description, 220))
                                .size(12.0)
                                .color(TEXT()),
                        )
                        .wrap(),
                    );
                }
                if let Some(h) = &p.image {
                    self.picture(ui, h, max_w - 22.0, 200.0);
                }
            })
            .response;
        ui.painter().rect_filled(
            Rect::from_min_size(resp.rect.min, vec2(3.0, resp.rect.height())),
            Rounding {
                nw: 4.0,
                sw: 4.0,
                ne: 0.0,
                se: 0.0,
            },
            bar,
        );
    }

    fn reactions_row(
        &mut self,
        ui: &mut egui::Ui,
        key: ChatKey,
        m: &ChatMessage,
        acts: &mut Vec<Action>,
    ) {
        if m.reactions.is_empty() {
            return;
        }
        let me = self
            .sess
            .as_ref()
            .and_then(|s| s.me().map(|c| c.identity.clone()))
            .unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for r in &m.reactions {
                let mine = r.by.contains(&me);
                let resp = egui::Frame::none()
                    .fill(if mine { ACCENT_BG() } else { CARD_HI() })
                    .stroke(Stroke::new(1.0_f32, if mine { ACCENT() } else { LINE() }))
                    .rounding(Rounding::same(9.0))
                    .inner_margin(egui::Margin::symmetric(7.0, 1.0))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("{} {}", r.emoji, r.by.len()))
                                .size(12.5)
                                .color(if mine { ACCENT() } else { TEXT() }),
                        );
                    })
                    .response
                    .interact(Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.clicked() {
                    acts.push(Action::React(key, m.id, r.emoji.clone()));
                }
            }
        });
    }

    fn message_menu(
        &self,
        resp: &egui::Response,
        key: ChatKey,
        m: &ChatMessage,
        acts: &mut Vec<Action>,
    ) {
        let mine = self
            .sess
            .as_ref()
            .and_then(|s| s.me().map(|c| c.identity == m.from_identity))
            .unwrap_or(false);
        let moderate = self
            .sess
            .as_ref()
            .map(|s| s.can(PERM_MODERATE_POSTS))
            .unwrap_or(false);
        // forum replies
        if key == ChatKey::Private(u32::MAX) {
            let ctx = self
                .sess
                .as_ref()
                .and_then(|s| s.forum.as_ref())
                .and_then(|f| f.open.as_ref().map(|(p, _)| (f.channel, p.id)));
            let m = m.clone();
            super::theme::rect_context_menu(resp, |ui| {
                if super::main_view::menu_item(ui, Icon::Copy, crate::i18n::t("Copy text"), TEXT())
                {
                    ui.ctx().copy_text(m.text.clone());
                    ui.close_menu();
                }
                if let Some((channel, post)) = ctx {
                    if (mine || moderate)
                        && super::main_view::menu_item(
                            ui,
                            Icon::Trash,
                            crate::i18n::t("Delete reply"),
                            RED(),
                        )
                    {
                        acts.push(Action::Send(ClientMsg::ForumDeleteReply {
                            channel,
                            post,
                            reply: m.id,
                        }));
                        ui.close_menu();
                    }
                }
            });
            return;
        }
        let can_react = !matches!(key, ChatKey::Private(_));
        super::theme::rect_context_menu(resp, |ui| {
            if can_react {
                ui.horizontal(|ui| {
                    for e in REACTIONS {
                        if ui
                            .add(egui::Button::new(RichText::new(e).size(16.0)).frame(false))
                            .clicked()
                        {
                            acts.push(Action::React(key, m.id, e.to_string()));
                            ui.close_menu();
                        }
                    }
                });
                ui.separator();
            }
            if super::main_view::menu_item(ui, Icon::Chat, crate::i18n::t("Reply"), TEXT()) {
                let snippet: String = super::markup::plain(&m.text).chars().take(80).collect();
                acts.push(Action::ReplyTo(
                    m.from_name.clone(),
                    if snippet.is_empty() && m.image.is_some() {
                        crate::i18n::t("picture").to_string()
                    } else {
                        snippet
                    },
                ));
                ui.close_menu();
            }
            if mine
                && can_react
                && super::main_view::menu_item(
                    ui,
                    Icon::Pencil,
                    crate::i18n::t("Edit message"),
                    TEXT(),
                )
            {
                acts.push(Action::EditMessage(
                    key,
                    m.id,
                    m.text.clone(),
                    m.image.clone(),
                ));
                ui.close_menu();
            }
            if super::main_view::menu_item(ui, Icon::Copy, crate::i18n::t("Copy text"), TEXT()) {
                ui.ctx().copy_text(m.text.clone());
                ui.close_menu();
            }
            if (mine || moderate)
                && can_react
                && ui
                    .button(RichText::new(crate::i18n::t("Delete message")).color(RED()))
                    .clicked()
            {
                acts.push(Action::Send(ClientMsg::DeleteMessage {
                    scope: key.scope(),
                    id: m.id,
                }));
                ui.close_menu();
            }
        });
    }

    // ------------------------------------------------------------ chat
    pub fn chat_view(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let Some(s) = &self.sess else { return };
        // tabs: the room (voice room, or the text room you opened), the server, private chats
        let room_key = s.room_key();
        let room = match room_key {
            ChatKey::Room(r) => s.channels.get(&r).cloned(),
            _ => None,
        };
        let mut tabs: Vec<(ChatKey, String, Icon, u32)> = vec![(
            ChatKey::Room(0),
            room.as_ref()
                .map(|r| r.shown().to_string())
                .unwrap_or_else(|| crate::i18n::t("Room").into()),
            room.as_ref()
                .map(|r| match r.kind {
                    RoomKind::Voice => Icon::Channel,
                    RoomKind::Info => Icon::Bell,
                    RoomKind::Forum => Icon::Copy,
                    RoomKind::Text => Icon::Chat,
                    RoomKind::Files => Icon::Folder,
                })
                .unwrap_or(Icon::Channel),
            0,
        )];
        tabs.push((
            ChatKey::Server,
            crate::i18n::t("Server").into(),
            Icon::Server,
            s.unread.get(&ChatKey::Server).copied().unwrap_or(0),
        ));
        for k in &s.chat_order {
            if let ChatKey::Private(p) = k {
                tabs.push((
                    *k,
                    s.name_of(*p),
                    Icon::User,
                    s.unread.get(k).copied().unwrap_or(0),
                ));
            }
        }
        let show_tabs = self.chat_tabs;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (k, n, ic, unread) in tabs.iter().filter(|_| show_tabs) {
                let sel = match (k, self.active_chat) {
                    (ChatKey::Room(_), ChatKey::Room(_)) => true,
                    (a, b) => *a == b,
                };
                let (resp, close) = super::main_view::tab(
                    ui,
                    *ic,
                    n,
                    *unread,
                    sel,
                    ACCENT(),
                    matches!(k, ChatKey::Private(_)),
                );
                if close {
                    acts.push(Action::CloseChat(*k));
                } else if resp.clicked() {
                    self.active_chat = *k;
                    self.home_open = false;
                }
            }
            // clear the whole chat (rooms and the server chat), for those allowed
            let scope = match self.active_chat {
                ChatKey::Server => Some(ChatScope::Server),
                ChatKey::Room(_) => match (room_key, &room) {
                    (ChatKey::Room(r), Some(rm))
                        if !matches!(rm.kind, RoomKind::Forum | RoomKind::Files) =>
                    {
                        Some(ChatScope::Channel(r))
                    }
                    _ => None,
                },
                _ => None,
            };
            let allowed = self
                .sess
                .as_ref()
                .map(|s| s.can(PERM_CLEAR_CHAT))
                .unwrap_or(false);
            if let (Some(sc), true) = (scope, allowed) {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme_icon(ui, Icon::Trash, crate::i18n::t("Clear this whole chat"))
                        .clicked()
                    {
                        self.confirm_clear = Some(sc);
                    }
                });
            }
        });
        let key = match self.active_chat {
            ChatKey::Room(_) => room_key,
            k => k,
        };
        if let Some(s) = self.sess.as_mut() {
            s.unread.remove(&key);
            if let ChatKey::Room(r) = key {
                s.room_unread.remove(&r);
            }
        }
        // forum and file rooms have their own views
        if let (ChatKey::Room(_), Some(r)) = (self.active_chat, &room) {
            if r.kind == RoomKind::Forum {
                self.forum_view(ui, r.id, acts);
                return;
            }
            if r.kind == RoomKind::Files {
                self.files_view(ui, r, acts);
                return;
            }
        }
        let info_room = matches!(self.active_chat, ChatKey::Room(_))
            && room
                .as_ref()
                .map(|r| r.kind == RoomKind::Info)
                .unwrap_or(false);
        let server_locked = key == ChatKey::Server
            && !self
                .sess
                .as_ref()
                .map(|s| s.can(PERM_SERVER_CHAT))
                .unwrap_or(false);
        let can_post = !server_locked
            && (!info_room
                || match (self.sess.as_ref(), room.as_ref()) {
                    (Some(s), Some(r)) => s.may_announce(r),
                    _ => false,
                });
        let font = self.s.chat_font;
        let gated_here = self
            .sess
            .as_ref()
            .map(|s| {
                s.gated()
                    && room
                        .as_ref()
                        .map(|r| Some(r.id) == s.settings.gate.room)
                        .unwrap_or(false)
            })
            .unwrap_or(false);
        let input_h = if gated_here && matches!(self.active_chat, ChatKey::Room(_)) {
            62.0
        } else if info_room {
            44.0
        } else if can_post {
            46.0 + (if self.chat_image.is_some() { 28.0 } else { 0.0 })
        } else {
            30.0
        };
        let input_h = input_h
            + if !info_room && (self.chat_edit.is_some() || self.chat_reply.is_some()) {
                24.0
            } else {
                0.0
            };
        let guidelines = if info_room {
            room.as_ref()
                .map(|r| r.opts.guidelines.clone())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let no_reactions = room.as_ref().map(|r| r.opts.no_reactions).unwrap_or(false) && info_room;
        let log_h = (ui.available_height() - input_h - 10.0).max(60.0);
        let width = ui.available_width();
        let my_id = self.sess.as_ref().unwrap().my_id;
        let description = if matches!(self.active_chat, ChatKey::Room(_)) {
            room.as_ref()
                .map(|r| r.description.clone())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let welcome = if key == ChatKey::Server {
            self.welcome.clone()
        } else {
            String::new()
        };
        // take the lines out while drawing (we need &mut self for images)
        let lines = self
            .sess
            .as_mut()
            .and_then(|s| s.chats.remove(&key))
            .unwrap_or_default();
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .id_source(("chatlog", key))
            .max_height(log_h)
            .min_scrolled_height(log_h)
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(width - 10.0);
                ui.spacing_mut().item_spacing.y = 3.0;
                // room description / welcome on top, like a pinned card
                let top = if !description.is_empty() {
                    description.clone()
                } else {
                    welcome.clone()
                };
                if !top.is_empty() {
                    egui::Frame::none()
                        .fill(CARD())
                        .stroke(Stroke::new(1.0_f32, LINE()))
                        .rounding(Rounding::same(5.0))
                        .inner_margin(egui::Margin::same(12.0))
                        .show(ui, |ui| {
                            ui.set_width(width - 36.0);
                            ui.horizontal(|ui| {
                                icons::icon(ui, Icon::Info, 13.0, ACCENT());
                                ui.label(
                                    RichText::new(if description.is_empty() {
                                        crate::i18n::t("Welcome")
                                    } else {
                                        crate::i18n::t("About this room")
                                    })
                                    .size(11.5)
                                    .strong()
                                    .color(ACCENT()),
                                );
                            });
                            self.rich_text(ui, &top, font, true, acts);
                        });
                    ui.add_space(8.0);
                }
                if !guidelines.trim().is_empty() {
                    egui::Frame::none()
                        .fill(ACCENT_BG())
                        .rounding(Rounding::same(5.0))
                        .inner_margin(egui::Margin::same(12.0))
                        .show(ui, |ui| {
                            ui.set_width(width - 36.0);
                            ui.horizontal(|ui| {
                                icons::icon(ui, Icon::Pin, 13.0, ACCENT());
                                ui.label(
                                    RichText::new(crate::i18n::t("Pinned note"))
                                        .size(11.5)
                                        .strong()
                                        .color(ACCENT()),
                                );
                            });
                            self.rich_text(ui, &guidelines, font, true, acts);
                        });
                    ui.add_space(8.0);
                }
                // pinned cards first
                if info_room {
                    let pinned: Vec<ChatMessage> = lines
                        .iter()
                        .filter_map(|l| match l {
                            ChatLine::Msg(m) if m.pinned => Some(m.clone()),
                            _ => None,
                        })
                        .collect();
                    if !pinned.is_empty() {
                        ui.horizontal(|ui| {
                            icons::icon(ui, Icon::Pin, 12.0, AMBER());
                            ui.label(
                                RichText::new(crate::i18n::t("PINNED"))
                                    .size(11.0)
                                    .strong()
                                    .color(AMBER()),
                            );
                        });
                        for m in pinned.iter().rev() {
                            self.announcement_card(
                                ui,
                                key,
                                m,
                                width - 24.0,
                                font,
                                no_reactions,
                                acts,
                            );
                        }
                        ui.add_space(10.0);
                    }
                }
                if lines.is_empty() {
                    ui.add_space(log_h * 0.25);
                    ui.vertical_centered(|ui| {
                        if let Some(t) = &self.mascot {
                            ui.add(
                                egui::Image::new((t.id(), vec2(64.0, 64.0)))
                                    .tint(Color32::from_white_alpha(120)),
                            );
                        }
                        ui.label(
                            RichText::new(if info_room {
                                crate::i18n::t("No announcements yet.")
                            } else {
                                crate::i18n::t("No messages yet. Say hi!")
                            })
                            .color(FAINT()),
                        );
                    });
                    return;
                }
                let max_w = (width * 0.72).clamp(220.0, 620.0);
                let mut prev: Option<(String, u64)> = None;
                let mut last_day = String::new();
                for l in &lines {
                    let day = day_label(l.ts());
                    if day != last_day {
                        ui.add_space(6.0);
                        date_separator(ui, &day);
                        last_day = day;
                        prev = None;
                    }
                    match l {
                        ChatLine::System { text, .. } => {
                            let g = ui.painter().layout_no_wrap(
                                text.clone(),
                                egui::FontId::proportional(font - 2.0),
                                DIM(),
                            );
                            let (r, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), g.size().y + 8.0),
                                Sense::hover(),
                            );
                            let pill =
                                Rect::from_center_size(r.center(), g.size() + vec2(20.0, 6.0));
                            ui.painter().rect_filled(pill, Rounding::same(4.0), CARD());
                            ui.painter()
                                .galley(pill.center() - g.size() / 2.0, g, DIM());
                            prev = None;
                        }
                        ChatLine::Msg(m) if info_room => {
                            if !m.pinned {
                                self.announcement_card(
                                    ui,
                                    key,
                                    m,
                                    width - 24.0,
                                    font,
                                    no_reactions,
                                    acts,
                                );
                            }
                            prev = None;
                        }
                        ChatLine::Msg(m) => {
                            let mine = m.from == my_id
                                && self
                                    .sess
                                    .as_ref()
                                    .and_then(|s| s.me().map(|c| c.identity == m.from_identity))
                                    .unwrap_or(false);
                            let first = prev
                                .as_ref()
                                .map(|(who, ts)| {
                                    *who != m.from_identity || m.ts.saturating_sub(*ts) > GROUP_GAP
                                })
                                .unwrap_or(true);
                            prev = Some((m.from_identity.clone(), m.ts));
                            if first {
                                ui.add_space(5.0);
                            }
                            self.bubble(ui, key, m, mine, first, max_w, font, acts);
                        }
                    }
                }
            });
        if let Some(s) = self.sess.as_mut() {
            // new lines may have arrived meanwhile through other paths; keep both
            let newer = s.chats.remove(&key).unwrap_or_default();
            let mut all = lines;
            all.extend(newer);
            s.chats.insert(key, all);
        }
        ui.add_space(6.0);
        let gate = self
            .sess
            .as_ref()
            .filter(|s| s.gated())
            .map(|s| (s.settings.gate.room, s.settings.gate.button.clone()));
        if let Some((Some(rules), button)) = gate {
            if room.as_ref().map(|r| r.id) == Some(rules)
                && matches!(self.active_chat, ChatKey::Room(_))
            {
                egui::Frame::none()
                    .fill(ACCENT_BG())
                    .stroke(Stroke::new(1.0_f32, ACCENT()))
                    .rounding(Rounding::same(6.0))
                    .inner_margin(egui::Margin::symmetric(14.0, 8.0))
                    .show(ui, |ui| {
                        ui.set_width(width - 36.0);
                        ui.horizontal(|ui| {
                            icons::icon(ui, Icon::Check, 18.0, ACCENT());
                            ui.label(
                                RichText::new(crate::i18n::t(
                                    "Read the rules above. Accept them to see the whole server.",
                                ))
                                .size(13.0)
                                .color(TEXT()),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let text = if button.trim().is_empty() {
                                    crate::i18n::t("I accept the rules").to_string()
                                } else {
                                    button.clone()
                                };
                                let b = egui::Button::new(
                                    RichText::new(text).color(Color32::WHITE).size(14.0),
                                )
                                .fill(GREEN())
                                .min_size(vec2(170.0, 34.0));
                                if ui.add(b).clicked() {
                                    acts.push(Action::Send(ClientMsg::AcceptRules));
                                }
                            });
                        });
                    });
                return;
            }
        }
        if info_room {
            ui.horizontal(|ui| {
                if can_post {
                    let b = egui::Button::new(RichText::new(crate::i18n::t("New announcement")).color(Color32::WHITE)).fill(ACCENT()).min_size(vec2(180.0, 34.0));
                    if ui.add(b).clicked() {
                        if let Some(r) = &room {
                            self.draft = Some(super::editor::Draft::new(super::editor::DraftKind::Announcement, r.id));
                        }
                    }
                    ui.label(RichText::new(crate::i18n::t("Title, text with formatting, room links, pictures, colour, pin and notify.")).size(11.5).color(FAINT()));
                } else {
                    icons::icon(ui, Icon::Lock, 13.0, FAINT());
                    let t = if no_reactions { crate::i18n::t("Only some people post in this room.") } else { crate::i18n::t("Only some people post in this room. You can react to the cards.") };
                    ui.label(RichText::new(t).size(12.0).color(FAINT()));
                }
            });
            return;
        }
        if !can_post {
            if server_locked {
                ui.horizontal(|ui| {
                    icons::icon(ui, Icon::Lock, 13.0, FAINT());
                    ui.label(
                        RichText::new(crate::i18n::t(
                            "Only some groups can write in the server chat.",
                        ))
                        .size(12.0)
                        .color(FAINT()),
                    );
                });
            }
            return;
        }
        self.composer(
            ui,
            key,
            room.as_ref().map(|r| r.shown().to_string()),
            info_room,
            acts,
        );
    }

    fn composer(
        &mut self,
        ui: &mut egui::Ui,
        key: ChatKey,
        room_name: Option<String>,
        info_room: bool,
        acts: &mut Vec<Action>,
    ) {
        // editing or replying: a strip above the box
        let editing = self.chat_edit.as_ref().filter(|e| e.0 == key).map(|e| e.1);
        if self.chat_edit.is_some() && editing.is_none() {
            self.chat_edit = None;
        }
        if editing.is_some() || self.chat_reply.is_some() {
            ui.horizontal(|ui| {
                icons::icon(
                    ui,
                    if editing.is_some() {
                        Icon::Pencil
                    } else {
                        Icon::Chat
                    },
                    13.0,
                    ACCENT(),
                );
                let t = match (&editing, &self.chat_reply) {
                    (Some(_), _) => {
                        crate::i18n::t("Editing your message · Esc to cancel").to_string()
                    }
                    (None, Some((n, txt))) => crate::tr!("Replying to {}: {}", n, short(txt, 60)),
                    _ => String::new(),
                };
                ui.label(RichText::new(t).size(12.0).color(ACCENT()));
                if ui
                    .add(egui::Button::new(RichText::new("×").color(FAINT())).frame(false))
                    .clicked()
                {
                    if editing.is_some() {
                        self.chat_input.clear();
                    }
                    self.chat_edit = None;
                    self.chat_reply = None;
                }
            });
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                if editing.is_some() {
                    self.chat_input.clear();
                }
                self.chat_edit = None;
                self.chat_reply = None;
            }
        }
        if let Some(h) = self.chat_image.clone() {
            ui.horizontal(|ui| {
                icons::icon(ui, Icon::Copy, 13.0, ACCENT());
                ui.label(
                    RichText::new(crate::i18n::t("Picture attached"))
                        .size(12.0)
                        .color(ACCENT()),
                );
                let _ = h;
                if ui.small_button(crate::i18n::t("Remove")).clicked() {
                    self.chat_image = None;
                }
            });
        }
        let hint = match key {
            ChatKey::Room(_) if info_room => {
                crate::tr!("New card… (# Title, - items, links, #rooms)")
            }
            ChatKey::Room(_) => crate::tr!("Message {}…", room_name.unwrap_or_default()),
            ChatKey::Server => crate::i18n::t("Message the whole server…").to_string(),
            ChatKey::Private(_) => crate::i18n::t("Private message…").to_string(),
        };
        let can_attach = !matches!(key, ChatKey::Private(_));
        ui.horizontal(|ui| {
            if can_attach {
                let busy =
                    self.uploading == Some(AssetPurpose::ChatImage) || self.pick_rx.is_some();
                if busy {
                    ui.spinner();
                } else if theme_icon(ui, Icon::Image, crate::i18n::t("Attach a picture")).clicked()
                {
                    acts.push(Action::PickImage(AssetPurpose::ChatImage));
                }
            }
            let multiline = info_room;
            let ctrl_enter = ui.input(|i| {
                i.key_pressed(egui::Key::Enter) && (i.modifiers.ctrl || i.modifiers.command)
            });
            // read Up before the text box (it takes the key)
            let edit_id = egui::Id::new(("composer", format!("{key:?}")));
            let up = ui.input(|i| i.key_pressed(egui::Key::ArrowUp))
                && ui.memory(|m| m.has_focus(edit_id));
            // Tab picks the first @name suggestion; take it before the text box sees it
            let tab_pick = ui.memory(|m| m.has_focus(edit_id))
                && !self.mention_names().is_empty()
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab));
            let edit = if multiline {
                egui::TextEdit::multiline(&mut self.chat_input).desired_rows(2)
            } else {
                egui::TextEdit::singleline(&mut self.chat_input)
            };
            let r = ui.add(
                edit.id(edit_id)
                    .hint_text(hint)
                    .desired_width(ui.available_width() - 74.0)
                    .margin(vec2(10.0, 9.0)),
            );
            if can_attach && editing.is_none() {
                self.check_paste_image(ui.ctx(), r.has_focus());
            }
            // typing @name: offer the people who match
            if r.has_focus() || tab_pick {
                self.mention_picker(ui, &r, edit_id, tab_pick);
            }
            // Up in an empty box: edit my last message
            if up && self.chat_input.is_empty() && editing.is_none() && can_attach {
                acts.push(Action::EditLast(key));
            }
            let can = !self.chat_input.trim().is_empty() || self.chat_image.is_some();
            let send_click = send_button(ui, can)
                .on_hover_text(crate::i18n::t("Send"))
                .clicked();
            let enter = multiline && ctrl_enter && (r.has_focus() || r.lost_focus());
            let enter_lost =
                !multiline && r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if send_click || enter || enter_lost {
                let t = std::mem::take(&mut self.chat_input);
                if let Some(id) = editing {
                    let image = self.chat_edit.take().and_then(|e| e.2);
                    if !t.trim().is_empty() {
                        acts.push(Action::Send(ClientMsg::EditMessage {
                            scope: key.scope(),
                            id,
                            title: String::new(),
                            text: t.trim().to_string(),
                            image,
                            images: vec![],
                            color: None,
                        }));
                    }
                } else if !t.trim().is_empty() || self.chat_image.is_some() {
                    let text = match self.chat_reply.take() {
                        Some((n, snip)) => {
                            format!("> **{n}**: {}\n{}", snip.replace('\n', " "), t.trim())
                        }
                        None => t.trim().to_string(),
                    };
                    acts.push(Action::SendChat(key, text));
                }
                r.request_focus();
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    /// The names that fit the "@…" being typed at the end of the message box.
    fn mention_names(&self) -> Vec<String> {
        let Some(at) = self.chat_input.rfind('@') else {
            return vec![];
        };
        let word = &self.chat_input[at + 1..];
        if word.contains(char::is_whitespace)
            || (at > 0 && !self.chat_input[..at].ends_with(char::is_whitespace))
        {
            return vec![];
        }
        let w = word.to_lowercase();
        let Some(s) = self.sess.as_ref() else {
            return vec![];
        };
        let mut names: Vec<String> = s
            .clients
            .values()
            .filter(|c| {
                c.id != s.my_id
                    && c.id < s2m_proto::MESSENGER_ID_BASE
                    && c.nickname.to_lowercase().starts_with(&w)
            })
            .map(|c| c.nickname.clone())
            .collect();
        names.sort();
        names.dedup();
        names.truncate(6);
        if s.can(s2m_proto::PERM_ANNOUNCE) && "everyone".starts_with(&w) {
            names.push("everyone".into());
        }
        names
    }

    /// After "@", list matching people; Tab or a click fills in the name.
    fn mention_picker(
        &mut self,
        ui: &mut egui::Ui,
        r: &egui::Response,
        edit_id: egui::Id,
        tab: bool,
    ) {
        let names = self.mention_names();
        if names.is_empty() {
            return;
        }
        let Some(at) = self.chat_input.rfind('@') else {
            return;
        };
        let mut chosen: Option<String> = if tab { names.first().cloned() } else { None };
        let accent = self.pal.accent;
        egui::Area::new(egui::Id::new("mention_pick"))
            .order(egui::Order::Foreground)
            .fixed_pos(r.rect.left_top() + vec2(0.0, -(names.len() as f32 * 26.0 + 14.0)))
            .show(ui.ctx(), |ui| {
                egui::Frame::none()
                    .fill(PANEL_SOLID())
                    .stroke(Stroke::new(1.0_f32, LINE()))
                    .rounding(Rounding::same(6.0))
                    .inner_margin(egui::Margin::same(5.0))
                    .show(ui, |ui| {
                        ui.set_min_width(200.0);
                        for (i, n) in names.iter().enumerate() {
                            let b =
                                ui.add(
                                    egui::Button::new(
                                        RichText::new(format!("@{n}"))
                                            .size(13.0)
                                            .color(if i == 0 { accent } else { TEXT() }),
                                    )
                                    .frame(false)
                                    .min_size(vec2(190.0, 22.0)),
                                );
                            if b.clicked() {
                                chosen = Some(n.clone());
                            }
                        }
                    });
            });
        if let Some(n) = chosen {
            self.chat_input.truncate(at);
            self.chat_input.push('@');
            self.chat_input.push_str(&n);
            self.chat_input.push(' ');
            let len = self.chat_input.chars().count();
            if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), edit_id) {
                st.cursor.set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(len),
                )));
                st.store(ui.ctx(), edit_id);
            }
            ui.memory_mut(|m| m.request_focus(edit_id));
        }
    }

    fn bubble(
        &mut self,
        ui: &mut egui::Ui,
        key: ChatKey,
        m: &ChatMessage,
        mine: bool,
        first: bool,
        max_w: f32,
        font: f32,
        acts: &mut Vec<Action>,
    ) {
        let ts = self.s.chat_timestamps;
        let name_col = self.name_color(&m.from_identity, &m.from_name);
        // a message that calls me (@my name, @everyone) stands out
        let calls_me = !mine && {
            let low = m.text.to_lowercase();
            let nick = self
                .sess
                .as_ref()
                .and_then(|s| s.me())
                .map(|c| c.nickname.to_lowercase())
                .unwrap_or_default();
            (!nick.is_empty() && low.contains(&format!("@{nick}")))
                || low.contains("@everyone")
                || low.contains("@todos")
        };
        let accent = self.pal.accent;
        let layout = if mine {
            Layout::right_to_left(Align::Min)
        } else {
            Layout::left_to_right(Align::Min)
        };
        ui.with_layout(layout, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if !mine {
                if first {
                    self.face(ui, &m.from_identity, &m.from_name, 30.0);
                } else {
                    ui.add_space(30.0);
                }
            }
            ui.with_layout(
                Layout::top_down(if mine { Align::Max } else { Align::Min }),
                |ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    let resp = ui
                        .scope_builder(egui::UiBuilder::new().sense(Sense::click()), |ui| {
                            // the whole card takes clicks, behind the links and buttons inside it
                            egui::Frame::none()
                                .fill(if mine {
                                    ME_BUBBLE()
                                } else if calls_me {
                                    {
                                        let c = CARD();
                                        let f = |a: u8, b: u8| {
                                            (a as f32 * 0.84 + b as f32 * 0.16) as u8
                                        };
                                        Color32::from_rgba_unmultiplied(
                                            f(c.r(), accent.r()),
                                            f(c.g(), accent.g()),
                                            f(c.b(), accent.b()),
                                            c.a().max(200),
                                        )
                                    }
                                } else {
                                    CARD()
                                })
                                .stroke(Stroke::new(
                                    if calls_me { 1.5_f32 } else { 1.0_f32 },
                                    if mine {
                                        Color32::TRANSPARENT
                                    } else if calls_me {
                                        accent
                                    } else {
                                        LINE()
                                    },
                                ))
                                .rounding(Rounding {
                                    nw: if !mine && first { 2.0 } else { 8.0 },
                                    ne: if mine && first { 2.0 } else { 8.0 },
                                    sw: 8.0,
                                    se: 8.0,
                                })
                                .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                                .show(ui, |ui| {
                                    let fid = egui::FontId::proportional(font);
                                    let tw = ui
                                        .painter()
                                        .layout(m.text.clone(), fid, TEXT(), max_w)
                                        .size()
                                        .x;
                                    let nw = if first && !mine {
                                        ui.painter()
                                            .layout_no_wrap(
                                                m.from_name.clone(),
                                                egui::FontId::proportional(font - 1.5),
                                                TEXT(),
                                            )
                                            .size()
                                            .x
                                    } else {
                                        0.0
                                    };
                                    let has_media = m.image.is_some() || m.preview.is_some();
                                    let bw = if has_media {
                                        max_w
                                    } else {
                                        tw.max(nw).max(if ts { 34.0 } else { 0.0 }).min(max_w) + 1.0
                                    };
                                    ui.set_width(bw);
                                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                        ui.spacing_mut().item_spacing.y = 3.0;
                                        if first && !mine {
                                            ui.label(
                                                RichText::new(&m.from_name)
                                                    .size(font - 1.5)
                                                    .strong()
                                                    .color(name_col),
                                            );
                                        }
                                        if !m.text.is_empty() {
                                            self.rich_text(ui, &m.text, font, false, acts);
                                        }
                                        if let Some(h) = &m.image {
                                            self.picture(ui, h, max_w - 4.0, 320.0);
                                        }
                                        if let Some(p) = &m.preview {
                                            self.preview_card(ui, p, max_w - 8.0);
                                        }
                                        if ts || m.edited > 0 {
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Min),
                                                |ui| {
                                                    let mut t = if ts {
                                                        local(m.ts).format("%H:%M").to_string()
                                                    } else {
                                                        String::new()
                                                    };
                                                    if m.edited > 0 {
                                                        t = format!(
                                                            "{} {t}",
                                                            crate::i18n::t("(edited)")
                                                        );
                                                    }
                                                    ui.label(
                                                        RichText::new(t.trim())
                                                            .size(10.5)
                                                            .color(FAINT()),
                                                    );
                                                },
                                            );
                                        }
                                    });
                                });
                        })
                        .response;
                    self.message_menu(&resp, key, m, acts);
                    if resp.hovered() && !matches!(key, ChatKey::Private(_)) {
                        // quick react button on hover
                        let at = if mine {
                            resp.rect.left_top() + vec2(-26.0, 2.0)
                        } else {
                            resp.rect.right_top() + vec2(4.0, 2.0)
                        };
                        let r = Rect::from_min_size(at, vec2(22.0, 22.0));
                        let hit = ui.interact(r, egui::Id::new(("react", m.id)), Sense::click());
                        ui.painter().rect(
                            r,
                            Rounding::same(11.0),
                            CARD_HI(),
                            Stroke::new(1.0_f32, LINE()),
                        );
                        icons::paint(ui.painter(), r.shrink(4.0), Icon::Smile, DIM());
                        if hit.clicked() {
                            self.react_for = Some((key, m.id));
                        }
                    }
                    if self.react_for == Some((key, m.id)) {
                        ui.horizontal(|ui| {
                            for e in REACTIONS {
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new(e).size(17.0)).frame(false),
                                    )
                                    .clicked()
                                {
                                    acts.push(Action::React(key, m.id, e.to_string()));
                                }
                            }
                            if ui.small_button(crate::i18n::t("Close")).clicked() {
                                self.react_for = None;
                            }
                        });
                    }
                    self.reactions_row(ui, key, m, acts);
                },
            );
        });
    }

    /// Announcement rooms: each post is a card (cover, title, formatted text, pictures).
    #[allow(clippy::too_many_arguments)]
    fn announcement_card(
        &mut self,
        ui: &mut egui::Ui,
        key: ChatKey,
        m: &ChatMessage,
        w: f32,
        font: f32,
        no_reactions: bool,
        acts: &mut Vec<Action>,
    ) {
        ui.add_space(6.0);
        // a post that is only a picture works as a section banner
        if m.text.trim().is_empty() && m.title.trim().is_empty() && m.images.is_empty() {
            if let Some(h) = &m.image {
                let key2 = self
                    .sess
                    .as_ref()
                    .map(|s| s.key.clone())
                    .unwrap_or_default();
                if let Some((t, size)) = self.dir.tex(ui.ctx(), &key2, h) {
                    let hgt = (w * size.y / size.x).min(220.0);
                    let (r, resp) = ui.allocate_exact_size(vec2(w, hgt), Sense::click());
                    let shape = super::shell::textured(
                        r,
                        Rounding::same(6.0),
                        t,
                        super::shell::cover_uv(size, r.size()),
                    );
                    ui.painter().add(shape);
                    self.card_menu(&resp, key, m, no_reactions, acts);
                }
                if !no_reactions {
                    self.reactions_row(ui, key, m, acts);
                }
                return;
            }
        }
        let bar = m
            .color
            .map(|c| Color32::from_rgb(c[0], c[1], c[2]))
            .unwrap_or(ACCENT());
        let resp = ui
            .scope_builder(egui::UiBuilder::new().sense(Sense::click()), |ui| {
                // the whole card takes clicks, behind the links and buttons inside it
                ui.style_mut().interaction.selectable_labels = false;
                egui::Frame::none()
                    .fill(CARD())
                    .stroke(Stroke::new(
                        1.0_f32,
                        if m.pinned {
                            AMBER().linear_multiply(0.6)
                        } else {
                            LINE()
                        },
                    ))
                    .rounding(Rounding::same(6.0))
                    .inner_margin(egui::Margin {
                        left: 16.0,
                        right: 14.0,
                        top: 12.0,
                        bottom: 10.0,
                    })
                    .show(ui, |ui| {
                        ui.set_width(w - 30.0);
                        if let Some(h) = &m.image {
                            self.cover(ui, h, w - 30.0, 240.0);
                            ui.add_space(6.0);
                        }
                        if !m.title.is_empty() {
                            ui.label(
                                RichText::new(&m.title)
                                    .font(super::markup::bold_font(font + 6.0))
                                    .color(TEXT()),
                            );
                            ui.add_space(2.0);
                        }
                        self.rich_text(ui, &m.text, font, true, acts);
                        self.gallery(ui, &m.images, w - 30.0);
                        if let Some(p) = &m.preview {
                            ui.add_space(4.0);
                            self.preview_card(ui, p, (w - 40.0).min(520.0));
                        }
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            self.face(ui, &m.from_identity, &m.from_name, 16.0);
                            let c = self.name_color(&m.from_identity, &m.from_name);
                            ui.label(RichText::new(&m.from_name).size(11.0).color(c));
                            ui.label(
                                RichText::new(format!("· {}", local(m.ts).format("%d/%m %H:%M")))
                                    .size(11.0)
                                    .color(FAINT()),
                            );
                            if m.edited > 0 {
                                ui.label(
                                    RichText::new(crate::i18n::t("(edited)"))
                                        .size(11.0)
                                        .color(FAINT()),
                                )
                                .on_hover_text(local(m.edited).format("%d/%m %H:%M").to_string());
                            }
                            if m.pinned {
                                icons::icon(ui, Icon::Pin, 11.0, AMBER());
                            }
                        });
                    });
            })
            .response;
        let outer = resp.rect;
        ui.painter().rect_filled(
            Rect::from_min_size(outer.min, vec2(4.0, outer.height())),
            Rounding {
                nw: 6.0,
                sw: 6.0,
                ne: 0.0,
                se: 0.0,
            },
            bar,
        );
        self.card_menu(&resp, key, m, no_reactions, acts);
        if !no_reactions {
            self.reactions_row(ui, key, m, acts);
        }
    }

    /// Right-click on an announcement card.
    fn card_menu(
        &self,
        resp: &egui::Response,
        key: ChatKey,
        m: &ChatMessage,
        no_reactions: bool,
        acts: &mut Vec<Action>,
    ) {
        let ChatKey::Room(ch) = key else { return };
        let Some(s) = self.sess.as_ref() else { return };
        let Some(room) = s.channels.get(&ch) else {
            return;
        };
        let poster = s.may_announce(room);
        let mine = s
            .me()
            .map(|c| c.identity == m.from_identity)
            .unwrap_or(false);
        let moderate = s.can(PERM_MODERATE_POSTS);
        let m = m.clone();
        super::theme::rect_context_menu(resp, |ui| {
            if !no_reactions {
                ui.horizontal(|ui| {
                    for e in REACTIONS {
                        if ui
                            .add(egui::Button::new(RichText::new(e).size(16.0)).frame(false))
                            .clicked()
                        {
                            acts.push(Action::React(key, m.id, e.to_string()));
                            ui.close_menu();
                        }
                    }
                });
                ui.separator();
            }
            if poster
                && super::main_view::menu_item(
                    ui,
                    Icon::Pencil,
                    crate::i18n::t("Edit announcement"),
                    TEXT(),
                )
            {
                acts.push(Action::EditCard(ch, m.id));
                ui.close_menu();
            }
            if (poster || moderate)
                && super::main_view::menu_item(
                    ui,
                    Icon::Pin,
                    if m.pinned {
                        crate::i18n::t("Unpin")
                    } else {
                        crate::i18n::t("Pin to the top")
                    },
                    TEXT(),
                )
            {
                acts.push(Action::Send(ClientMsg::PinMessage {
                    scope: key.scope(),
                    id: m.id,
                    pinned: !m.pinned,
                }));
                ui.close_menu();
            }
            if super::main_view::menu_item(ui, Icon::Copy, crate::i18n::t("Copy text"), TEXT()) {
                ui.ctx().copy_text(if m.title.is_empty() {
                    m.text.clone()
                } else {
                    format!("{}\n{}", m.title, m.text)
                });
                ui.close_menu();
            }
            if (poster || mine || moderate)
                && super::main_view::menu_item(ui, Icon::Trash, crate::i18n::t("Delete"), RED())
            {
                acts.push(Action::Send(ClientMsg::DeleteMessage {
                    scope: key.scope(),
                    id: m.id,
                }));
                ui.close_menu();
            }
        });
    }

    // ------------------------------------------------------------ forum
    /// A shared folder: upload (button or drag and drop), download, rename, delete.
    fn files_view(&mut self, ui: &mut egui::Ui, room: &ChannelInfo, acts: &mut Vec<Action>) {
        let channel = room.id;
        let Some(s) = &self.sess else { return };
        let Some(view) = s.files.as_ref().filter(|f| f.channel == channel) else {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| ui.spinner());
            return;
        };
        let (files, used, quota) = (view.files.clone(), view.used, view.quota);
        let me = s.me().map(|c| c.identity.clone()).unwrap_or_default();
        let manage = s.can(PERM_MODERATE_POSTS) || s.can(PERM_FILE_ROOMS);
        let can_up = s.can_upload(room);
        let upload_groups: Vec<String> = s
            .groups
            .iter()
            .filter(|g| room.upload_to.contains(&g.id))
            .map(|g| g.name.clone())
            .collect();
        let hovering = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        let w = ui.available_width();
        let fmt = crate::servers::human_size;
        ui.add_space(8.0);
        // top: usage, search, upload
        ui.horizontal(|ui| {
            icons::icon(ui, Icon::Folder, 16.0, DIM());
            let total: u64 = files.iter().map(|f| f.size).sum();
            ui.label(
                RichText::new(crate::tr!("{} files · {}", files.len(), fmt(total)))
                    .size(12.5)
                    .color(DIM()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if can_up {
                    let busy = self.files_pick.is_some();
                    let b = egui::Button::new(
                        RichText::new(format!("      {}", crate::i18n::t("Upload files")))
                            .color(Color32::WHITE),
                    )
                    .fill(ACCENT())
                    .min_size(vec2(130.0, 30.0));
                    let r = ui.add_enabled(!busy, b);
                    icons::paint(
                        ui.painter(),
                        Rect::from_center_size(
                            pos2(r.rect.left() + 18.0, r.rect.center().y),
                            vec2(14.0, 14.0),
                        ),
                        Icon::Upload,
                        Color32::WHITE,
                    );
                    if r.clicked() {
                        acts.push(Action::PickFiles(channel));
                    }
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.file_filter)
                        .hint_text(crate::i18n::t("Search files"))
                        .desired_width(180.0)
                        .margin(vec2(8.0, 6.0)),
                );
            });
        });
        // space bar for the whole server
        if quota > 0 {
            let (r, _) = ui.allocate_exact_size(vec2(w - 8.0, 4.0), Sense::hover());
            ui.painter().rect_filled(r, Rounding::same(2.0), LINE());
            let frac = (used as f32 / quota as f32).clamp(0.0, 1.0);
            let col = if frac > 0.9 { RED() } else { ACCENT() };
            ui.painter().rect_filled(
                Rect::from_min_size(r.min, vec2(r.width() * frac, 4.0)),
                Rounding::same(2.0),
                col,
            );
            ui.label(
                RichText::new(crate::tr!(
                    "Server space: {} of {} used",
                    fmt(used),
                    fmt(quota)
                ))
                .size(10.5)
                .color(FAINT()),
            );
        }
        ui.add_space(4.0);
        // uploads and downloads in progress
        // (name, done, total, speed, which one: upload id or file id)
        let ups: Vec<(String, u64, u64, f64, u64)> = self
            .file_ups
            .iter()
            .filter(|u| u.channel == channel)
            .map(|u| {
                (
                    u.name.clone(),
                    u.acked,
                    u.total,
                    u.rate.per_sec(),
                    u.upload as u64,
                )
            })
            .collect();
        let downs: Vec<(String, u64, u64, f64, u64)> = self
            .file_downs
            .iter()
            .filter(|(k, _)| k.0 == channel)
            .map(|(k, d)| (d.name.clone(), d.received, d.total, d.rate.per_sec(), k.1))
            .collect();
        let mut cancel: Option<(bool, u64)> = None;
        for (up, (name, done, total, speed, which)) in ups
            .iter()
            .map(|x| (true, x))
            .chain(downs.iter().map(|x| (false, x)))
        {
            egui::Frame::none()
                .fill(ACCENT_BG())
                .rounding(Rounding::same(5.0))
                .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                .show(ui, |ui| {
                    ui.set_width(w - 30.0);
                    ui.horizontal(|ui| {
                        icons::icon(
                            ui,
                            if up { Icon::Upload } else { Icon::Download },
                            14.0,
                            ACCENT(),
                        );
                        ui.label(RichText::new(short(name, 50)).size(12.5).color(TEXT()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(egui::Button::new(RichText::new("✕").size(12.0)).frame(false))
                                .on_hover_text(if up {
                                    crate::i18n::t("Stop this upload")
                                } else {
                                    crate::i18n::t("Stop this download")
                                })
                                .clicked()
                            {
                                cancel = Some((up, *which));
                            }
                            ui.label(
                                RichText::new(format!("{} / {}", fmt(*done), fmt(*total)))
                                    .size(11.0)
                                    .color(DIM()),
                            );
                            if *speed > 0.0 {
                                // speed (and in Mbit/s, like Task Manager), and time left
                                let left = total.saturating_sub(*done) as f64 / speed;
                                let left = if left >= 3600.0 {
                                    format!(
                                        "{}:{:02}:{:02}",
                                        left as u64 / 3600,
                                        left as u64 / 60 % 60,
                                        left as u64 % 60
                                    )
                                } else {
                                    format!("{}:{:02}", left as u64 / 60, left as u64 % 60)
                                };
                                ui.label(
                                    RichText::new(crate::tr!(
                                        "{}/s ({} Mbit/s) · {} left",
                                        fmt(*speed as u64),
                                        format!("{:.0}", speed * 8.0 / 1e6),
                                        left
                                    ))
                                    .size(11.0)
                                    .color(ACCENT()),
                                );
                            }
                        });
                    });
                    let frac = if *total == 0 {
                        1.0
                    } else {
                        *done as f32 / *total as f32
                    };
                    ui.add(egui::ProgressBar::new(frac).desired_height(5.0));
                });
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        if let Some((up, which)) = cancel {
            if up {
                self.cancel_upload(which as u32);
            } else {
                self.cancel_download(channel, which);
            }
        }
        if let Some(path) = self.last_download.clone() {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(crate::tr!(
                        "Saved: {}",
                        path.file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default()
                    ))
                    .size(11.5)
                    .color(GREEN()),
                );
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(crate::i18n::t("Show in folder")).size(11.5),
                        )
                        .frame(false),
                    )
                    .clicked()
                {
                    crate::servers::show_in_folder(&path);
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new("×").size(12.0).color(FAINT()))
                            .frame(false),
                    )
                    .clicked()
                {
                    self.last_download = None;
                }
            });
        }
        let filter = self.file_filter.to_lowercase();
        let shown: Vec<&FileEntry> = files
            .iter()
            .filter(|f| {
                filter.is_empty()
                    || f.name.to_lowercase().contains(&filter)
                    || f.uploader.to_lowercase().contains(&filter)
            })
            .collect();
        let footer_h = 24.0;
        egui::ScrollArea::vertical().id_source(("files", channel)).max_height(ui.available_height() - footer_h).auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(w - 10.0);
            if hovering && can_up {
                let (r, _) = ui.allocate_exact_size(vec2(w - 14.0, 90.0), Sense::hover());
                ui.painter().rect(r, Rounding::same(8.0), ACCENT_BG(), Stroke::new(2.0_f32, ACCENT()));
                icons::paint(ui.painter(), Rect::from_center_size(r.center() - vec2(0.0, 12.0), vec2(22.0, 22.0)), Icon::Upload, ACCENT());
                ui.painter().text(r.center() + vec2(0.0, 18.0), egui::Align2::CENTER_CENTER, crate::i18n::t("Drop to upload here"), egui::FontId::proportional(13.0), ACCENT());
                ui.ctx().request_repaint();
            }
            if shown.is_empty() {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| {
                    icons::icon(ui, Icon::Folder, 40.0, FAINT());
                    ui.add_space(6.0);
                    ui.label(RichText::new(if files.is_empty() { crate::i18n::t("This folder is empty") } else { crate::i18n::t("No files match") }).size(14.0).color(DIM()));
                    if files.is_empty() && can_up {
                        ui.label(RichText::new(crate::i18n::t("Click Upload files, or drag files from your PC onto this window.")).size(12.0).color(FAINT()));
                    }
                });
                return;
            }
            // header
            let cols = |w: f32| (w - 330.0).max(140.0);
            let (hr, _) = ui.allocate_exact_size(vec2(w - 14.0, 18.0), Sense::hover());
            let hx = hr.left() + 42.0;
            for (x, t) in [(hx, "NAME"), (hx + cols(w) + 6.0, "SIZE"), (hx + cols(w) + 82.0, "BY")] {
                ui.painter().text(pos2(x, hr.center().y), egui::Align2::LEFT_CENTER, crate::i18n::t(t), egui::FontId::proportional(10.5), FAINT());
            }
            for f in shown {
                let mine = f.uploader_identity == me;
                let (row, resp) = ui.allocate_exact_size(vec2(w - 14.0, 44.0), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(row, Rounding::same(5.0), CARD());
                }
                let p = ui.painter();
                // file badge with its extension
                let ext = f.name.rsplit_once('.').map(|(_, e)| e.to_uppercase()).filter(|e| e.len() <= 4).unwrap_or_default();
                let badge = Rect::from_center_size(pos2(row.left() + 20.0, row.center().y), vec2(26.0, 30.0));
                p.rect_filled(badge, Rounding::same(4.0), ext_color(&ext));
                if ext.is_empty() {
                    icons::paint(p, badge.shrink(6.0), Icon::File, Color32::WHITE);
                } else {
                    p.text(badge.center(), egui::Align2::CENTER_CENTER, &ext, egui::FontId::proportional(if ext.len() > 3 { 8.0 } else { 9.5 }), Color32::WHITE);
                }
                let x = row.left() + 42.0;
                let renaming = self.file_rename.as_ref().filter(|r| r.0 == channel && r.1 == f.id).is_some();
                if !renaming {
                    p.text(pos2(x, row.center().y - 7.0), egui::Align2::LEFT_CENTER, short(&f.name, ((cols(w) / 7.0) as usize).max(12)), egui::FontId::proportional(13.5), TEXT());
                    let sub = if f.downloads > 0 { crate::tr!("{} · {} downloads", ago(f.ts), f.downloads) } else { ago(f.ts) };
                    p.text(pos2(x, row.center().y + 9.0), egui::Align2::LEFT_CENTER, sub, egui::FontId::proportional(10.5), FAINT());
                }
                p.text(pos2(x + cols(w) + 6.0, row.center().y), egui::Align2::LEFT_CENTER, fmt(f.size), egui::FontId::proportional(12.0), DIM());
                p.text(pos2(x + cols(w) + 82.0, row.center().y), egui::Align2::LEFT_CENTER, short(&f.uploader, 14), egui::FontId::proportional(12.0), self.name_color(&f.uploader_identity, &f.uploader));
                if renaming {
                    let mut c = ui.child_ui(Rect::from_min_size(pos2(x, row.top() + 8.0), vec2(cols(w), 28.0)), Layout::left_to_right(Align::Center), None);
                    let r = self.file_rename.as_mut().unwrap();
                    let te = c.add(egui::TextEdit::singleline(&mut r.2).desired_width(cols(w) - 10.0));
                    te.request_focus();
                    if c.input(|i| i.key_pressed(egui::Key::Escape)) {
                        self.file_rename = None;
                    } else if te.lost_focus() {
                        let (ch, id, name) = self.file_rename.take().unwrap();
                        if !name.trim().is_empty() {
                            acts.push(Action::Send(ClientMsg::FileRename { channel: ch, file: id, name }));
                        }
                    }
                }
                // actions on the right
                let mut c = ui.child_ui(Rect::from_min_max(pos2(row.right() - 112.0, row.top()), row.max), Layout::right_to_left(Align::Center), None);
                let downloading = self.file_downs.contains_key(&(channel, f.id));
                if c.add_enabled(!downloading, egui::Button::new("")
                    .min_size(vec2(30.0, 28.0)))
                    .on_hover_text(crate::i18n::t("Download"))
                    .clicked()
                {
                    acts.push(Action::Send(ClientMsg::FileDownload { channel, file: f.id }));
                }
                let br = c.min_rect();
                icons::paint(c.painter(), Rect::from_center_size(pos2(br.left() + 15.0, br.center().y), vec2(14.0, 14.0)), Icon::Download, ACCENT());
                if mine || manage {
                    if file_action(&mut c, Icon::Trash, crate::i18n::t("Delete")).clicked() {
                        acts.push(Action::Send(ClientMsg::FileDelete { channel, file: f.id }));
                    }
                    if file_action(&mut c, Icon::Pencil, crate::i18n::t("Rename")).clicked() {
                        self.file_rename = Some((channel, f.id, f.name.clone()));
                    }
                }
                if resp.double_clicked() && !downloading {
                    acts.push(Action::Send(ClientMsg::FileDownload { channel, file: f.id }));
                }
                resp.on_hover_text(format!("{}\n{} · {}", f.name, fmt(f.size), local(f.ts).format("%d/%m/%Y %H:%M")));
            }
        });
        let note = if !can_up {
            crate::tr!(
                "Only {} can upload here. You can download.",
                if upload_groups.is_empty() {
                    crate::i18n::t("some groups").to_string()
                } else {
                    upload_groups.join(", ")
                }
            )
        } else if upload_groups.is_empty() {
            crate::i18n::t(
                "Everyone who sees this room can upload. Files go to your Downloads folder.",
            )
            .to_string()
        } else {
            crate::tr!(
                "Upload: {}. Files go to your Downloads folder.",
                upload_groups.join(", ")
            )
        };
        ui.horizontal(|ui| {
            icons::icon(ui, Icon::Info, 11.0, FAINT());
            ui.label(RichText::new(note).size(11.0).color(FAINT()));
        });
    }

    fn forum_view(&mut self, ui: &mut egui::Ui, channel: u32, acts: &mut Vec<Action>) {
        let Some(s) = &self.sess else { return };
        let Some(room) = s.channels.get(&channel).cloned() else {
            return;
        };
        let Some(f) = s.forum.as_ref().filter(|f| f.channel == channel) else {
            ui.add_space(20.0);
            ui.spinner();
            return;
        };
        let mut posts = f.posts.clone();
        let open = f.open.clone();
        let me = s.me().map(|c| c.identity.clone()).unwrap_or_default();
        let moderate = s.can(PERM_MODERATE_POSTS);
        let can_start = s.may_start_post(&room);
        let can_reply = s.may_reply(&room);
        let tags = room.opts.tags.clone();
        let font = self.s.chat_font;
        let w = ui.available_width();
        ui.add_space(6.0);
        if let Some((post, replies)) = open {
            self.forum_thread(ui, &room, post, replies, &me, moderate, can_reply, acts);
            return;
        }
        // top bar: count, search, sort, new post
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(crate::tr!("{} posts", posts.len()))
                    .size(12.0)
                    .color(DIM()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if can_start {
                    let b = egui::Button::new(
                        RichText::new(format!("+  {}", crate::i18n::t("New post")))
                            .color(Color32::WHITE),
                    )
                    .fill(ACCENT())
                    .min_size(vec2(120.0, 30.0));
                    if ui.add(b).clicked() {
                        let mut d =
                            super::editor::Draft::new(super::editor::DraftKind::ForumPost, channel);
                        if let Some(t) = self.forum_tag {
                            d.tags.push(t);
                        }
                        self.draft = Some(d);
                    }
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.forum_search)
                        .hint_text(crate::i18n::t("Search posts"))
                        .desired_width(170.0)
                        .margin(vec2(8.0, 6.0)),
                );
            });
        });
        // guidelines
        if !room.opts.guidelines.trim().is_empty() {
            let g = room.opts.guidelines.clone();
            egui::CollapsingHeader::new(
                RichText::new(crate::i18n::t("Guidelines"))
                    .size(12.5)
                    .strong()
                    .color(ACCENT()),
            )
            .id_source(("guidelines", channel))
            .default_open(posts.is_empty())
            .show(ui, |ui| {
                egui::Frame::none()
                    .fill(ACCENT_BG())
                    .rounding(Rounding::same(5.0))
                    .inner_margin(egui::Margin::same(10.0))
                    .show(ui, |ui| {
                        ui.set_width(w - 50.0);
                        self.rich_text(ui, &g, font - 0.5, false, acts);
                    });
            });
        }
        // tag filter
        if !tags.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                let all = ForumTag {
                    id: 0,
                    name: crate::i18n::t("All").into(),
                    emoji: String::new(),
                    color: None,
                };
                if super::editor::tag_chip(ui, &all, self.forum_tag.is_none()).clicked() {
                    self.forum_tag = None;
                }
                for t in &tags {
                    let on = self.forum_tag == Some(t.id);
                    if super::editor::tag_chip(ui, t, on).clicked() {
                        self.forum_tag = if on { None } else { Some(t.id) };
                    }
                }
            });
        }
        // filter and order
        let q = self.forum_search.to_lowercase();
        posts.retain(|p| {
            self.forum_tag.map(|t| p.tags.contains(&t)).unwrap_or(true)
                && (q.is_empty()
                    || p.title.to_lowercase().contains(&q)
                    || p.text.to_lowercase().contains(&q)
                    || p.author.to_lowercase().contains(&q))
        });
        posts.sort_by(|a, b| {
            b.pinned.cmp(&a.pinned).then(match room.opts.sort {
                ForumSort::Activity => b.last_activity.cmp(&a.last_activity),
                ForumSort::Newest => b.ts.cmp(&a.ts),
                ForumSort::MostReplies => b
                    .replies
                    .cmp(&a.replies)
                    .then(b.last_activity.cmp(&a.last_activity)),
            })
        });
        ui.add_space(6.0);
        egui::ScrollArea::vertical()
            .id_source(("forum", channel))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(w - 10.0);
                if posts.is_empty() {
                    ui.add_space(40.0);
                    ui.vertical_centered(|ui| {
                        let t = if self.forum_tag.is_some() || !q.is_empty() {
                            crate::i18n::t("No posts match.")
                        } else {
                            crate::i18n::t("No posts yet. Start the first one!")
                        };
                        ui.label(RichText::new(t).color(FAINT()));
                    });
                }
                for p in &posts {
                    let thumb = p
                        .image
                        .clone()
                        .or_else(|| p.images.first().cloned())
                        .or_else(|| p.preview.as_ref().and_then(|x| x.image.clone()));
                    let bar = p.color.map(|c| Color32::from_rgb(c[0], c[1], c[2]));
                    let resp = ui
                        .scope_builder(egui::UiBuilder::new().sense(Sense::click()), |ui| {
                            // the whole card takes clicks, behind the links and buttons inside it
                            ui.style_mut().interaction.selectable_labels = false;
                            egui::Frame::none()
                                .fill(CARD())
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if p.pinned {
                                        AMBER().linear_multiply(0.6)
                                    } else {
                                        LINE()
                                    },
                                ))
                                .rounding(Rounding::same(6.0))
                                .inner_margin(egui::Margin::same(12.0))
                                .show(ui, |ui| {
                                    ui.set_width(w - 36.0);
                                    ui.horizontal_top(|ui| {
                                        ui.vertical(|ui| {
                                            ui.set_width(
                                                w - 36.0
                                                    - if thumb.is_some() { 110.0 } else { 0.0 },
                                            );
                                            ui.horizontal_wrapped(|ui| {
                                                if p.pinned {
                                                    icons::icon(ui, Icon::Pin, 13.0, AMBER());
                                                }
                                                if p.locked {
                                                    icons::icon(ui, Icon::Lock, 13.0, DIM());
                                                }
                                                ui.label(
                                                    RichText::new(&p.title)
                                                        .font(super::markup::bold_font(15.0))
                                                        .color(TEXT()),
                                                );
                                            });
                                            if !p.tags.is_empty() {
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 4.0;
                                                    for t in tags
                                                        .iter()
                                                        .filter(|t| p.tags.contains(&t.id))
                                                    {
                                                        super::editor::tag_chip(ui, t, true);
                                                    }
                                                });
                                            }
                                            ui.horizontal(|ui| {
                                                let c =
                                                    self.name_color(&p.author_identity, &p.author);
                                                ui.label(
                                                    RichText::new(&p.author)
                                                        .size(12.0)
                                                        .strong()
                                                        .color(c),
                                                );
                                                let names = |id: u32| {
                                                    self.sess
                                                        .as_ref()
                                                        .and_then(|s| s.channels.get(&id))
                                                        .map(|c| c.shown().to_string())
                                                };
                                                ui.label(
                                                    RichText::new(short(
                                                        &super::markup::plain_with(&p.text, &names),
                                                        90,
                                                    ))
                                                    .size(12.0)
                                                    .color(DIM()),
                                                );
                                            });
                                            ui.horizontal(|ui| {
                                                icons::icon(ui, Icon::Chat, 12.0, FAINT());
                                                ui.label(
                                                    RichText::new(p.replies.to_string())
                                                        .size(11.5)
                                                        .color(FAINT()),
                                                );
                                                ui.label(
                                                    RichText::new(format!(
                                                        "·  {}",
                                                        ago(p.last_activity)
                                                    ))
                                                    .size(11.5)
                                                    .color(FAINT()),
                                                );
                                                if p.locked {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "·  {}",
                                                            crate::i18n::t("closed")
                                                        ))
                                                        .size(11.5)
                                                        .color(FAINT()),
                                                    );
                                                }
                                            });
                                        });
                                        if let Some(h) = &thumb {
                                            let key = self
                                                .sess
                                                .as_ref()
                                                .map(|s| s.key.clone())
                                                .unwrap_or_default();
                                            let (r, _) = ui.allocate_exact_size(
                                                vec2(96.0, 64.0),
                                                Sense::hover(),
                                            );
                                            match self.dir.tex(ui.ctx(), &key, h) {
                                                Some((t, size)) => {
                                                    let shape = super::shell::textured(
                                                        r,
                                                        Rounding::same(4.0),
                                                        t,
                                                        super::shell::cover_uv(size, r.size()),
                                                    );
                                                    ui.painter().add(shape);
                                                }
                                                None => {
                                                    ui.painter().rect_filled(
                                                        r,
                                                        Rounding::same(4.0),
                                                        CARD_HI(),
                                                    );
                                                }
                                            }
                                        }
                                    });
                                });
                        })
                        .response
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if let Some(bar) = bar {
                        ui.painter().rect_filled(
                            Rect::from_min_size(resp.rect.min, vec2(4.0, resp.rect.height())),
                            Rounding {
                                nw: 6.0,
                                sw: 6.0,
                                ne: 0.0,
                                se: 0.0,
                            },
                            bar,
                        );
                    }
                    if resp.hovered() {
                        ui.painter().rect_stroke(
                            resp.rect,
                            Rounding::same(6.0),
                            Stroke::new(1.0_f32, ACCENT()),
                        );
                    }
                    self.post_menu(&resp, channel, p, &me, moderate, acts);
                    if resp.clicked() {
                        if let Some(f) = self.sess.as_mut().and_then(|s| s.forum.as_mut()) {
                            f.open = Some((p.clone(), vec![]));
                        }
                        acts.push(Action::Send(ClientMsg::ForumOpenPost {
                            channel,
                            post: p.id,
                        }));
                    }
                    ui.add_space(6.0);
                }
            });
    }

    /// Right-click on a post: edit, pin, close, delete.
    fn post_menu(
        &self,
        resp: &egui::Response,
        channel: u32,
        p: &ForumPost,
        me: &str,
        moderate: bool,
        acts: &mut Vec<Action>,
    ) {
        let own = p.author_identity == me;
        if !own && !moderate {
            return;
        }
        let p = p.clone();
        super::theme::rect_context_menu(resp, |ui| {
            if super::main_view::menu_item(ui, Icon::Pencil, crate::i18n::t("Edit post"), TEXT()) {
                acts.push(Action::EditPost(channel, p.id));
                ui.close_menu();
            }
            if moderate {
                if super::main_view::menu_item(
                    ui,
                    Icon::Pin,
                    if p.pinned {
                        crate::i18n::t("Unpin")
                    } else {
                        crate::i18n::t("Pin to the top")
                    },
                    TEXT(),
                ) {
                    acts.push(Action::Send(ClientMsg::ForumModerate {
                        channel,
                        post: p.id,
                        pinned: Some(!p.pinned),
                        locked: None,
                    }));
                    ui.close_menu();
                }
                if super::main_view::menu_item(
                    ui,
                    Icon::Lock,
                    if p.locked {
                        crate::i18n::t("Open for replies")
                    } else {
                        crate::i18n::t("Close (no more replies)")
                    },
                    TEXT(),
                ) {
                    acts.push(Action::Send(ClientMsg::ForumModerate {
                        channel,
                        post: p.id,
                        pinned: None,
                        locked: Some(!p.locked),
                    }));
                    ui.close_menu();
                }
            }
            if super::main_view::menu_item(ui, Icon::Trash, crate::i18n::t("Delete post"), RED()) {
                acts.push(Action::Send(ClientMsg::ForumDelete {
                    channel,
                    post: p.id,
                }));
                ui.close_menu();
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn forum_thread(
        &mut self,
        ui: &mut egui::Ui,
        room: &ChannelInfo,
        post: ForumPost,
        replies: Vec<ChatMessage>,
        me: &str,
        moderate: bool,
        can_reply: bool,
        acts: &mut Vec<Action>,
    ) {
        let channel = room.id;
        let w = ui.available_width();
        let font = self.s.chat_font;
        let own = post.author_identity == me;
        ui.horizontal(|ui| {
            if super::theme::back_button(ui, crate::i18n::t("All posts")).clicked() {
                if let Some(f) = self.sess.as_mut().and_then(|s| s.forum.as_mut()) {
                    f.open = None;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if own || moderate {
                    if ui
                        .add(
                            egui::Button::new(RichText::new(crate::i18n::t("Delete")).color(RED()))
                                .frame(false),
                        )
                        .clicked()
                    {
                        acts.push(Action::Send(ClientMsg::ForumDelete {
                            channel,
                            post: post.id,
                        }));
                        if let Some(f) = self.sess.as_mut().and_then(|s| s.forum.as_mut()) {
                            f.open = None;
                        }
                    }
                }
                if moderate {
                    if ui
                        .button(if post.locked {
                            crate::i18n::t("Open for replies")
                        } else {
                            crate::i18n::t("Close")
                        })
                        .clicked()
                    {
                        acts.push(Action::Send(ClientMsg::ForumModerate {
                            channel,
                            post: post.id,
                            pinned: None,
                            locked: Some(!post.locked),
                        }));
                    }
                    if ui
                        .button(if post.pinned {
                            crate::i18n::t("Unpin")
                        } else {
                            crate::i18n::t("Pin")
                        })
                        .clicked()
                    {
                        acts.push(Action::Send(ClientMsg::ForumModerate {
                            channel,
                            post: post.id,
                            pinned: Some(!post.pinned),
                            locked: None,
                        }));
                    }
                }
                if (own || moderate) && ui.button(crate::i18n::t("Edit")).clicked() {
                    self.draft = Some(super::editor::Draft::from_post(channel, &post));
                }
            });
        });
        let closed = post.locked && !moderate;
        let input_h = if closed || !can_reply { 28.0 } else { 116.0 };
        egui::ScrollArea::vertical()
            .id_source(("thread", post.id))
            .max_height(ui.available_height() - input_h)
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.set_width(w - 10.0);
                let bar = post
                    .color
                    .map(|c| Color32::from_rgb(c[0], c[1], c[2]))
                    .unwrap_or(ACCENT());
                let r = egui::Frame::none()
                    .fill(CARD())
                    .stroke(Stroke::new(1.0_f32, LINE()))
                    .rounding(Rounding::same(6.0))
                    .inner_margin(egui::Margin {
                        left: 18.0,
                        right: 14.0,
                        top: 14.0,
                        bottom: 14.0,
                    })
                    .show(ui, |ui| {
                        ui.set_width(w - 44.0);
                        if let Some(h) = &post.image {
                            self.cover(ui, h, w - 44.0, 260.0);
                            ui.add_space(6.0);
                        }
                        ui.horizontal_wrapped(|ui| {
                            if post.pinned {
                                icons::icon(ui, Icon::Pin, 15.0, AMBER());
                            }
                            if post.locked {
                                icons::icon(ui, Icon::Lock, 15.0, DIM());
                            }
                            ui.label(
                                RichText::new(&post.title)
                                    .font(super::markup::bold_font(20.0))
                                    .color(TEXT()),
                            );
                        });
                        if !post.tags.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                for t in room.opts.tags.iter().filter(|t| post.tags.contains(&t.id))
                                {
                                    super::editor::tag_chip(ui, t, true);
                                }
                            });
                        }
                        ui.horizontal(|ui| {
                            self.face(ui, &post.author_identity, &post.author, 22.0);
                            let c = self.name_color(&post.author_identity, &post.author);
                            ui.label(RichText::new(&post.author).strong().color(c));
                            ui.label(
                                RichText::new(format!(
                                    "· {}",
                                    local(post.ts).format("%d/%m/%Y %H:%M")
                                ))
                                .size(11.5)
                                .color(FAINT()),
                            );
                            if post.edited > 0 {
                                ui.label(
                                    RichText::new(crate::i18n::t("(edited)"))
                                        .size(11.5)
                                        .color(FAINT()),
                                );
                            }
                        });
                        ui.add_space(6.0);
                        self.rich_text(ui, &post.text, font, false, acts);
                        self.gallery(ui, &post.images, w - 44.0);
                        if let Some(p) = &post.preview {
                            self.preview_card(ui, p, (w - 60.0).min(520.0));
                        }
                    })
                    .response;
                ui.painter().rect_filled(
                    Rect::from_min_size(r.rect.min, vec2(4.0, r.rect.height())),
                    Rounding {
                        nw: 6.0,
                        sw: 6.0,
                        ne: 0.0,
                        se: 0.0,
                    },
                    bar,
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new(crate::tr!("{} replies", replies.len()))
                        .size(11.5)
                        .strong()
                        .color(DIM()),
                );
                let max_w = (w * 0.72).clamp(220.0, 620.0);
                let mut prev: Option<String> = None;
                for r in &replies {
                    let first = prev.as_deref() != Some(r.from_identity.as_str());
                    prev = Some(r.from_identity.clone());
                    let mine = r.from_identity == me;
                    if first {
                        ui.add_space(4.0);
                    }
                    self.bubble(
                        ui,
                        ChatKey::Private(u32::MAX),
                        r,
                        mine,
                        first,
                        max_w,
                        font,
                        acts,
                    );
                }
            });
        if closed {
            ui.horizontal(|ui| {
                icons::icon(ui, Icon::Lock, 13.0, FAINT());
                ui.label(
                    RichText::new(crate::i18n::t("This post is closed: no more replies."))
                        .size(12.0)
                        .color(FAINT()),
                );
            });
            return;
        }
        if !can_reply {
            ui.horizontal(|ui| {
                icons::icon(ui, Icon::Lock, 13.0, FAINT());
                ui.label(
                    RichText::new(crate::i18n::t("Only some groups can reply here."))
                        .size(12.0)
                        .color(FAINT()),
                );
            });
            return;
        }
        let id = egui::Id::new(("reply", post.id));
        let mut text = std::mem::take(&mut self.reply_input);
        self.format_bar(ui, id, &mut text, false);
        ui.horizontal(|ui| {
            let ctrl_enter = ui.input(|i| {
                i.key_pressed(egui::Key::Enter) && (i.modifiers.ctrl || i.modifiers.command)
            });
            let r = ui.add(
                egui::TextEdit::multiline(&mut text)
                    .id(id)
                    .desired_rows(2)
                    .hint_text(crate::i18n::t("Reply… (Ctrl+Enter sends)"))
                    .desired_width(ui.available_width() - 50.0)
                    .margin(vec2(10.0, 8.0)),
            );
            let go = send_button(ui, !text.trim().is_empty()).clicked()
                || (ctrl_enter && (r.has_focus() || r.lost_focus()));
            if go && !text.trim().is_empty() {
                let t = std::mem::take(&mut text);
                acts.push(Action::Send(ClientMsg::ForumReply {
                    channel,
                    post: post.id,
                    text: t.trim_end().to_string(),
                }));
                r.request_focus();
            }
        });
        self.reply_input = text;
    }
}

fn date_separator(ui: &mut egui::Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
    let g = ui
        .painter()
        .layout_no_wrap(text.to_string(), egui::FontId::proportional(11.0), DIM());
    let y = r.center().y;
    let gap = g.size().x / 2.0 + 10.0;
    ui.painter().hline(
        r.left()..=(r.center().x - gap),
        y,
        Stroke::new(1.0_f32, LINE()),
    );
    ui.painter().hline(
        (r.center().x + gap)..=r.right(),
        y,
        Stroke::new(1.0_f32, LINE()),
    );
    ui.painter().galley(
        pos2(r.center().x - g.size().x / 2.0, y - g.size().y / 2.0),
        g,
        DIM(),
    );
}

fn theme_icon(ui: &mut egui::Ui, ic: Icon, tip: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, Rounding::same(4.0), CARD_HI());
    }
    icons::paint(
        ui.painter(),
        r.shrink(8.0),
        ic,
        if resp.hovered() { ACCENT() } else { DIM() },
    );
    resp.on_hover_text(tip)
}

fn send_button(ui: &mut egui::Ui, enabled: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(
        vec2(38.0, 34.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let fill = if !enabled {
        CARD_HI()
    } else if resp.hovered() {
        ACCENT().linear_multiply(0.85)
    } else {
        ACCENT()
    };
    ui.painter().rect_filled(r, Rounding::same(4.0), fill);
    icons::paint(
        ui.painter(),
        r.shrink(9.0),
        Icon::Send,
        if enabled { Color32::WHITE } else { FAINT() },
    );
    resp
}
