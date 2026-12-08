//! The right-hand conversation: tabs, room description, message bubbles with
//! avatars, date separators, reactions, link previews and pictures;
//! announcement rooms drawn as cards; forum rooms as a list of posts.
#![allow(deprecated)]

use super::app::*;
use super::icons::{self, Icon};
use super::main_view::{paint_round_image, short};
use super::theme::*;
use chrono::TimeZone;
use eframe::egui::{self, pos2, vec2, Align, Color32, Layout, Rect, RichText, Rounding, Sense, Stroke};
use s2m_proto::*;

const GROUP_GAP: u64 = 5 * 60;

fn local(ts: u64) -> chrono::DateTime<chrono::Local> {
    chrono::Local.timestamp_opt(ts as i64, 0).single().unwrap_or_else(chrono::Local::now)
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
    icons::paint(ui.painter(), r.shrink(7.0), icon, if icon == Icon::Trash { RED() } else { DIM() });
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

/// One piece of a message line.
enum Tok<'a> {
    Text(&'a str),
    Link(&'a str),
    Room(u32, String),
    Locked(&'a str),
}

impl App {
    fn name_color(&self, identity: &str, name: &str) -> Color32 {
        let Some(s) = &self.sess else { return hash_color(name) };
        s.clients
            .values()
            .find(|c| c.identity == identity)
            .and_then(|c| s.groups.iter().filter(|g| c.groups.contains(&g.id)).find_map(|g| g.color))
            .map(|c| Color32::from_rgb(c[0], c[1], c[2]))
            .unwrap_or_else(|| hash_color(identity))
    }

    fn face(&mut self, ui: &mut egui::Ui, identity: &str, name: &str, size: f32) {
        let client = self.sess.as_ref().and_then(|s| s.clients.values().find(|c| c.identity == identity).cloned());
        let (r, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
        match client.as_ref().and_then(|c| self.avatar_tex(ui.ctx(), c)) {
            Some(t) => paint_round_image(ui.painter(), r, t),
            None => {
                ui.painter().circle_filled(r.center(), size / 2.0, hash_color(identity));
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, initials(name), egui::FontId::proportional(size * 0.38), Color32::WHITE);
            }
        }
    }

    /// Splits text into words, links and #room mentions.
    fn tokens<'a>(&self, text: &'a str, info_room: bool) -> Vec<Tok<'a>> {
        let rooms: Vec<(u32, String)> =
            self.sess.as_ref().map(|s| s.channels.values().filter(|c| spacer_kind(&c.name).is_none()).map(|c| (c.id, c.name.clone())).collect()).unwrap_or_default();
        let mut out = vec![];
        for w in text.split_inclusive(' ') {
            let t = w.trim_end();
            if t.starts_with("https://") || t.starts_with("http://") {
                out.push(Tok::Link(t));
                if w.len() > t.len() {
                    out.push(Tok::Text(" "));
                }
            } else if let Some(name) = t.strip_prefix('#').filter(|n| n.len() > 1) {
                let clean = name.trim_end_matches(|c: char| !c.is_alphanumeric());
                match rooms.iter().find(|(_, n)| n.eq_ignore_ascii_case(clean) || n.replace(' ', "-").eq_ignore_ascii_case(clean)) {
                    Some((id, n)) => out.push(Tok::Room(*id, n.clone())),
                    None if info_room => out.push(Tok::Locked(clean)),
                    None => out.push(Tok::Text(w)),
                }
                if w.len() > t.len() {
                    out.push(Tok::Text(" "));
                }
            } else {
                out.push(Tok::Text(w));
            }
        }
        out
    }

    /// Draws a line of text with clickable links and room chips.
    fn rich_line(&self, ui: &mut egui::Ui, text: &str, size: f32, col: Color32, info_room: bool, acts: &mut Vec<Action>) {
        if !text.contains("http") && !text.contains('#') {
            ui.add(egui::Label::new(RichText::new(text).size(size).color(col)).wrap());
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
            for tok in self.tokens(text, info_room) {
                match tok {
                    Tok::Text(t) => {
                        ui.label(RichText::new(t).size(size).color(col));
                    }
                    Tok::Link(u) => {
                        ui.hyperlink_to(RichText::new(short(u, 60)).size(size).color(ACCENT()), u);
                    }
                    Tok::Room(id, n) => {
                        let resp = egui::Frame::none()
                            .fill(ACCENT_BG())
                            .rounding(Rounding::same(3.0))
                            .inner_margin(egui::Margin::symmetric(4.0, 0.0))
                            .show(ui, |ui| {
                                ui.label(RichText::new(format!("# {n}")).size(size).color(ACCENT()));
                            })
                            .response
                            .interact(Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if resp.clicked() {
                            let kind = self.sess.as_ref().and_then(|s| s.channels.get(&id)).map(|c| c.kind).unwrap_or_default();
                            acts.push(if kind.is_text() { Action::ViewRoom(id) } else { Action::Join(id) });
                        }
                    }
                    Tok::Locked(n) => {
                        egui::Frame::none().fill(CARD_HI()).rounding(Rounding::same(3.0)).inner_margin(egui::Margin::symmetric(4.0, 0.0)).show(ui, |ui| {
                            ui.label(RichText::new(format!("🔒 {n} · {}", crate::i18n::t("No access"))).size(size - 1.0).color(DIM()));
                        });
                    }
                }
            }
        });
    }

    /// Multi-line text with a tiny markdown: `# title`, `## subtitle`, `- item`, `> quote`.
    fn rich_text(&self, ui: &mut egui::Ui, text: &str, size: f32, info_room: bool, acts: &mut Vec<Action>) {
        for line in text.lines() {
            let l = line.trim_end();
            if let Some(t) = l.strip_prefix("# ") {
                ui.add_space(2.0);
                ui.label(RichText::new(t).size(size + 5.0).strong().color(TEXT()));
            } else if let Some(t) = l.strip_prefix("## ") {
                ui.label(RichText::new(t).size(size + 2.0).strong().color(TEXT()));
            } else if let Some(t) = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")) {
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new("  •").size(size).color(DIM()));
                    ui.vertical(|ui| self.rich_line(ui, t, size, TEXT(), info_room, acts));
                });
            } else if let Some(t) = l.strip_prefix("> ") {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(3.0, size + 4.0), Sense::hover());
                    ui.painter().rect_filled(r, Rounding::ZERO, LINE());
                    self.rich_line(ui, t, size, DIM(), info_room, acts);
                });
            } else if l.is_empty() {
                ui.add_space(size * 0.5);
            } else {
                self.rich_line(ui, l, size, TEXT(), info_room, acts);
            }
        }
    }

    fn picture(&mut self, ui: &mut egui::Ui, hash: &str, max_w: f32, max_h: f32) {
        let key = self.sess.as_ref().map(|s| s.key.clone()).unwrap_or_default();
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
        let bar = p.color.map(|c| Color32::from_rgb(c[0], c[1], c[2])).unwrap_or(ACCENT());
        let resp = egui::Frame::none()
            .fill(CARD_HI())
            .rounding(Rounding::same(4.0))
            .inner_margin(egui::Margin { left: 12.0, right: 10.0, top: 8.0, bottom: 8.0 })
            .show(ui, |ui| {
                ui.set_max_width(max_w);
                ui.spacing_mut().item_spacing.y = 3.0;
                if !p.site.is_empty() {
                    ui.label(RichText::new(&p.site).size(11.0).color(DIM()));
                }
                if !p.title.is_empty() {
                    ui.hyperlink_to(RichText::new(&p.title).size(13.5).strong().color(ACCENT()), &p.url);
                }
                if !p.description.is_empty() {
                    ui.add(egui::Label::new(RichText::new(short(&p.description, 220)).size(12.0).color(TEXT())).wrap());
                }
                if let Some(h) = &p.image {
                    self.picture(ui, h, max_w - 22.0, 200.0);
                }
            })
            .response;
        ui.painter().rect_filled(Rect::from_min_size(resp.rect.min, vec2(3.0, resp.rect.height())), Rounding { nw: 4.0, sw: 4.0, ne: 0.0, se: 0.0 }, bar);
    }

    fn reactions_row(&mut self, ui: &mut egui::Ui, key: ChatKey, m: &ChatMessage, acts: &mut Vec<Action>) {
        if m.reactions.is_empty() {
            return;
        }
        let me = self.sess.as_ref().and_then(|s| s.me().map(|c| c.identity.clone())).unwrap_or_default();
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
                        ui.label(RichText::new(format!("{} {}", r.emoji, r.by.len())).size(12.5).color(if mine { ACCENT() } else { TEXT() }));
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

    fn message_menu(&self, resp: &egui::Response, key: ChatKey, m: &ChatMessage, acts: &mut Vec<Action>) {
        let mine = self.sess.as_ref().and_then(|s| s.me().map(|c| c.identity == m.from_identity)).unwrap_or(false);
        let moderate = self.sess.as_ref().map(|s| s.can(PERM_MODERATE_POSTS)).unwrap_or(false);
        let can_react = !matches!(key, ChatKey::Private(_));
        resp.context_menu(|ui| {
            if can_react {
                ui.horizontal(|ui| {
                    for e in REACTIONS {
                        if ui.add(egui::Button::new(RichText::new(e).size(16.0)).frame(false)).clicked() {
                            acts.push(Action::React(key, m.id, e.to_string()));
                            ui.close_menu();
                        }
                    }
                });
                ui.separator();
            }
            if ui.button(crate::i18n::t("Copy text")).clicked() {
                ui.ctx().copy_text(m.text.clone());
                ui.close_menu();
            }
            if (mine || moderate) && can_react && ui.button(RichText::new(crate::i18n::t("Delete message")).color(RED())).clicked() {
                acts.push(Action::Send(ClientMsg::DeleteMessage { scope: key.scope(), id: m.id }));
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
            room.as_ref().map(|r| r.shown().to_string()).unwrap_or_else(|| crate::i18n::t("Room").into()),
            room.as_ref().map(|r| match r.kind {
                RoomKind::Voice => Icon::Channel,
                RoomKind::Info => Icon::Bell,
                RoomKind::Forum => Icon::Copy,
                RoomKind::Text => Icon::Chat,
                RoomKind::Files => Icon::Folder,
            }).unwrap_or(Icon::Channel),
            0,
        )];
        tabs.push((ChatKey::Server, crate::i18n::t("Server").into(), Icon::Server, s.unread.get(&ChatKey::Server).copied().unwrap_or(0)));
        for k in &s.chat_order {
            if let ChatKey::Private(p) = k {
                tabs.push((*k, s.name_of(*p), Icon::User, s.unread.get(k).copied().unwrap_or(0)));
            }
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (k, n, ic, unread) in &tabs {
                let sel = match (k, self.active_chat) {
                    (ChatKey::Room(_), ChatKey::Room(_)) => true,
                    (a, b) => *a == b,
                };
                let (resp, close) = super::main_view::tab(ui, *ic, n, *unread, sel, ACCENT(), matches!(k, ChatKey::Private(_)));
                if close {
                    acts.push(Action::CloseChat(*k));
                } else if resp.clicked() {
                    self.active_chat = *k;
                }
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
        let info_room = matches!(self.active_chat, ChatKey::Room(_)) && room.as_ref().map(|r| r.kind == RoomKind::Info).unwrap_or(false);
        let can_post = !info_room || self.sess.as_ref().map(|s| s.can(PERM_ANNOUNCE)).unwrap_or(false);
        let font = self.s.chat_font;
        let input_h = if can_post { (if info_room { 74.0 } else { 46.0 }) + (if self.chat_image.is_some() { 28.0 } else { 0.0 }) } else { 30.0 };
        let log_h = (ui.available_height() - input_h - 10.0).max(60.0);
        let width = ui.available_width();
        let my_id = self.sess.as_ref().unwrap().my_id;
        let description = if matches!(self.active_chat, ChatKey::Room(_)) { room.as_ref().map(|r| r.description.clone()).unwrap_or_default() } else { String::new() };
        let welcome = if key == ChatKey::Server { self.welcome.clone() } else { String::new() };
        // take the lines out while drawing (we need &mut self for images)
        let lines = self.sess.as_mut().and_then(|s| s.chats.remove(&key)).unwrap_or_default();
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
                let top = if !description.is_empty() { description.clone() } else { welcome.clone() };
                if !top.is_empty() {
                    egui::Frame::none().fill(CARD()).stroke(Stroke::new(1.0_f32, LINE())).rounding(Rounding::same(5.0)).inner_margin(egui::Margin::same(12.0)).show(ui, |ui| {
                        ui.set_width(width - 36.0);
                        ui.horizontal(|ui| {
                            icons::icon(ui, Icon::Info, 13.0, ACCENT());
                            ui.label(RichText::new(if description.is_empty() { crate::i18n::t("Welcome") } else { crate::i18n::t("About this room") }).size(11.5).strong().color(ACCENT()));
                        });
                        self.rich_text(ui, &top, font, true, acts);
                    });
                    ui.add_space(8.0);
                }
                if lines.is_empty() {
                    ui.add_space(log_h * 0.25);
                    ui.vertical_centered(|ui| {
                        if let Some(t) = &self.mascot {
                            ui.add(egui::Image::new((t.id(), vec2(64.0, 64.0))).tint(Color32::from_white_alpha(120)));
                        }
                        ui.label(RichText::new(if info_room { crate::i18n::t("No announcements yet.") } else { crate::i18n::t("No messages yet. Say hi!") }).color(FAINT()));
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
                            let g = ui.painter().layout_no_wrap(text.clone(), egui::FontId::proportional(font - 2.0), DIM());
                            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y + 8.0), Sense::hover());
                            let pill = Rect::from_center_size(r.center(), g.size() + vec2(20.0, 6.0));
                            ui.painter().rect_filled(pill, Rounding::same(4.0), CARD());
                            ui.painter().galley(pill.center() - g.size() / 2.0, g, DIM());
                            prev = None;
                        }
                        ChatLine::Msg(m) if info_room => {
                            self.announcement_card(ui, key, m, width - 24.0, font, acts);
                            prev = None;
                        }
                        ChatLine::Msg(m) => {
                            let mine = m.from == my_id && self.sess.as_ref().and_then(|s| s.me().map(|c| c.identity == m.from_identity)).unwrap_or(false);
                            let first = prev.as_ref().map(|(who, ts)| *who != m.from_identity || m.ts.saturating_sub(*ts) > GROUP_GAP).unwrap_or(true);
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
        if !can_post {
            ui.horizontal(|ui| {
                icons::icon(ui, Icon::Lock, 13.0, FAINT());
                ui.label(RichText::new(crate::i18n::t("Only admins post in this room. You can react to the cards.")).size(12.0).color(FAINT()));
            });
            return;
        }
        self.composer(ui, key, room.as_ref().map(|r| r.shown().to_string()), info_room, acts);
    }

    fn composer(&mut self, ui: &mut egui::Ui, key: ChatKey, room_name: Option<String>, info_room: bool, acts: &mut Vec<Action>) {
        if let Some(h) = self.chat_image.clone() {
            ui.horizontal(|ui| {
                icons::icon(ui, Icon::Copy, 13.0, ACCENT());
                ui.label(RichText::new(crate::i18n::t("Picture attached")).size(12.0).color(ACCENT()));
                let _ = h;
                if ui.small_button(crate::i18n::t("Remove")).clicked() {
                    self.chat_image = None;
                }
            });
        }
        let hint = match key {
            ChatKey::Room(_) if info_room => crate::tr!("New card… (# Title, - items, links, #rooms)"),
            ChatKey::Room(_) => crate::tr!("Message {}…", room_name.unwrap_or_default()),
            ChatKey::Server => crate::i18n::t("Message the whole server…").to_string(),
            ChatKey::Private(_) => crate::i18n::t("Private message…").to_string(),
        };
        let can_attach = !matches!(key, ChatKey::Private(_));
        ui.horizontal(|ui| {
            if can_attach {
                let busy = self.uploading == Some(AssetPurpose::ChatImage) || self.pick_rx.is_some();
                if busy {
                    ui.spinner();
                } else if theme_icon(ui, Icon::Image, crate::i18n::t("Attach a picture")).clicked() {
                    acts.push(Action::PickImage(AssetPurpose::ChatImage));
                }
            }
            let multiline = info_room;
            let ctrl_enter = ui.input(|i| i.key_pressed(egui::Key::Enter) && (i.modifiers.ctrl || i.modifiers.command));
            let edit = if multiline {
                egui::TextEdit::multiline(&mut self.chat_input).desired_rows(2)
            } else {
                egui::TextEdit::singleline(&mut self.chat_input)
            };
            let r = ui.add(edit.hint_text(hint).desired_width(ui.available_width() - 74.0).margin(vec2(10.0, 9.0)));
            let can = !self.chat_input.trim().is_empty() || self.chat_image.is_some();
            let send_click = send_button(ui, can).on_hover_text(crate::i18n::t("Send")).clicked();
            let enter = multiline && ctrl_enter && (r.has_focus() || r.lost_focus());
            let enter_lost = !multiline && r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if send_click || enter || enter_lost {
                let t = std::mem::take(&mut self.chat_input);
                if !t.trim().is_empty() || self.chat_image.is_some() {
                    acts.push(Action::SendChat(key, t.trim().to_string()));
                }
                r.request_focus();
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn bubble(&mut self, ui: &mut egui::Ui, key: ChatKey, m: &ChatMessage, mine: bool, first: bool, max_w: f32, font: f32, acts: &mut Vec<Action>) {
        let ts = self.s.chat_timestamps;
        let name_col = self.name_color(&m.from_identity, &m.from_name);
        let layout = if mine { Layout::right_to_left(Align::Min) } else { Layout::left_to_right(Align::Min) };
        ui.with_layout(layout, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if !mine {
                if first {
                    self.face(ui, &m.from_identity, &m.from_name, 30.0);
                } else {
                    ui.add_space(30.0);
                }
            }
            ui.with_layout(Layout::top_down(if mine { Align::Max } else { Align::Min }), |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                let resp = egui::Frame::none()
                    .fill(if mine { ME_BUBBLE() } else { CARD() })
                    .stroke(Stroke::new(1.0_f32, if mine { Color32::TRANSPARENT } else { LINE() }))
                    .rounding(Rounding { nw: if !mine && first { 2.0 } else { 8.0 }, ne: if mine && first { 2.0 } else { 8.0 }, sw: 8.0, se: 8.0 })
                    .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                    .show(ui, |ui| {
                        let fid = egui::FontId::proportional(font);
                        let tw = ui.painter().layout(m.text.clone(), fid, TEXT(), max_w).size().x;
                        let nw = if first && !mine {
                            ui.painter().layout_no_wrap(m.from_name.clone(), egui::FontId::proportional(font - 1.5), TEXT()).size().x
                        } else {
                            0.0
                        };
                        let has_media = m.image.is_some() || m.preview.is_some();
                        let bw = if has_media { max_w } else { tw.max(nw).max(if ts { 34.0 } else { 0.0 }).min(max_w) + 1.0 };
                        ui.set_width(bw);
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            if first && !mine {
                                ui.label(RichText::new(&m.from_name).size(font - 1.5).strong().color(name_col));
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
                            if ts {
                                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                    ui.label(RichText::new(local(m.ts).format("%H:%M").to_string()).size(10.5).color(FAINT()));
                                });
                            }
                        });
                    })
                    .response
                    .interact(Sense::click());
                self.message_menu(&resp, key, m, acts);
                if resp.hovered() && !matches!(key, ChatKey::Private(_)) {
                    // quick react button on hover
                    let at = if mine { resp.rect.left_top() + vec2(-26.0, 2.0) } else { resp.rect.right_top() + vec2(4.0, 2.0) };
                    let r = Rect::from_min_size(at, vec2(22.0, 22.0));
                    let hit = ui.interact(r, egui::Id::new(("react", m.id)), Sense::click());
                    ui.painter().rect(r, Rounding::same(11.0), CARD_HI(), Stroke::new(1.0_f32, LINE()));
                    icons::paint(ui.painter(), r.shrink(4.0), Icon::Smile, DIM());
                    if hit.clicked() {
                        self.react_for = Some((key, m.id));
                    }
                }
                if self.react_for == Some((key, m.id)) {
                    ui.horizontal(|ui| {
                        for e in REACTIONS {
                            if ui.add(egui::Button::new(RichText::new(e).size(17.0)).frame(false)).clicked() {
                                acts.push(Action::React(key, m.id, e.to_string()));
                            }
                        }
                        if ui.small_button(crate::i18n::t("Close")).clicked() {
                            self.react_for = None;
                        }
                    });
                }
                self.reactions_row(ui, key, m, acts);
            });
        });
    }

    /// Announcement rooms: each post is a card (title, lists, links, room chips, picture).
    fn announcement_card(&mut self, ui: &mut egui::Ui, key: ChatKey, m: &ChatMessage, w: f32, font: f32, acts: &mut Vec<Action>) {
        ui.add_space(6.0);
        // a post that is only a picture works as a section banner
        if m.text.trim().is_empty() {
            if let Some(h) = &m.image {
                let key2 = self.sess.as_ref().map(|s| s.key.clone()).unwrap_or_default();
                if let Some((t, size)) = self.dir.tex(ui.ctx(), &key2, h) {
                    let hgt = (w * size.y / size.x).min(220.0);
                    let (r, resp) = ui.allocate_exact_size(vec2(w, hgt), Sense::click());
                    let shape = super::shell::textured(r, Rounding::same(6.0), t, super::shell::cover_uv(size, r.size()));
                    ui.painter().add(shape);
                    self.message_menu(&resp, key, m, acts);
                }
                self.reactions_row(ui, key, m, acts);
                return;
            }
        }
        let resp = egui::Frame::none()
            .fill(CARD())
            .stroke(Stroke::new(1.0_f32, LINE()))
            .rounding(Rounding::same(6.0))
            .inner_margin(egui::Margin { left: 16.0, right: 14.0, top: 12.0, bottom: 10.0 })
            .show(ui, |ui| {
                ui.set_width(w - 30.0);
                if let Some(h) = &m.image {
                    self.picture(ui, h, w - 30.0, 260.0);
                    ui.add_space(6.0);
                }
                self.rich_text(ui, &m.text, font, true, acts);
                if let Some(p) = &m.preview {
                    ui.add_space(4.0);
                    self.preview_card(ui, p, (w - 40.0).min(520.0));
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    self.face(ui, &m.from_identity, &m.from_name, 16.0);
                    let c = self.name_color(&m.from_identity, &m.from_name);
                    ui.label(RichText::new(&m.from_name).size(11.0).color(c));
                    ui.label(RichText::new(format!("· {}", local(m.ts).format("%d/%m %H:%M"))).size(11.0).color(FAINT()));
                });
            })
            .response
            .interact(Sense::click());
        ui.painter().rect_filled(Rect::from_min_size(resp.rect.min, vec2(4.0, resp.rect.height())), Rounding { nw: 6.0, sw: 6.0, ne: 0.0, se: 0.0 }, ACCENT());
        self.message_menu(&resp, key, m, acts);
        self.reactions_row(ui, key, m, acts);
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
        let upload_groups: Vec<String> = s.groups.iter().filter(|g| room.upload_to.contains(&g.id)).map(|g| g.name.clone()).collect();
        let hovering = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        let w = ui.available_width();
        let fmt = crate::servers::human_size;
        ui.add_space(8.0);
        // top: usage, search, upload
        ui.horizontal(|ui| {
            icons::icon(ui, Icon::Folder, 16.0, DIM());
            let total: u64 = files.iter().map(|f| f.size).sum();
            ui.label(RichText::new(crate::tr!("{} files · {}", files.len(), fmt(total))).size(12.5).color(DIM()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if can_up {
                    let busy = self.files_pick.is_some();
                    let b = egui::Button::new(RichText::new(format!("      {}", crate::i18n::t("Upload files"))).color(Color32::WHITE)).fill(ACCENT()).min_size(vec2(130.0, 30.0));
                    let r = ui.add_enabled(!busy, b);
                    icons::paint(ui.painter(), Rect::from_center_size(pos2(r.rect.left() + 18.0, r.rect.center().y), vec2(14.0, 14.0)), Icon::Upload, Color32::WHITE);
                    if r.clicked() {
                        acts.push(Action::PickFiles(channel));
                    }
                }
                ui.add(egui::TextEdit::singleline(&mut self.file_filter).hint_text(crate::i18n::t("Search files")).desired_width(180.0).margin(vec2(8.0, 6.0)));
            });
        });
        // space bar for the whole server
        if quota > 0 {
            let (r, _) = ui.allocate_exact_size(vec2(w - 8.0, 4.0), Sense::hover());
            ui.painter().rect_filled(r, Rounding::same(2.0), LINE());
            let frac = (used as f32 / quota as f32).clamp(0.0, 1.0);
            let col = if frac > 0.9 { RED() } else { ACCENT() };
            ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(r.width() * frac, 4.0)), Rounding::same(2.0), col);
            ui.label(RichText::new(crate::tr!("Server space: {} of {} used", fmt(used), fmt(quota))).size(10.5).color(FAINT()));
        }
        ui.add_space(4.0);
        // uploads and downloads in progress
        let ups: Vec<(String, u64, u64)> = self.file_ups.iter().filter(|u| u.channel == channel).map(|u| (u.name.clone(), u.acked, u.total)).collect();
        let downs: Vec<(String, u64, u64)> = self.file_downs.iter().filter(|(k, _)| k.0 == channel).map(|(_, d)| (d.name.clone(), d.received, d.total)).collect();
        for (up, (name, done, total)) in ups.iter().map(|x| (true, x)).chain(downs.iter().map(|x| (false, x))) {
            egui::Frame::none().fill(ACCENT_BG()).rounding(Rounding::same(5.0)).inner_margin(egui::Margin::symmetric(10.0, 6.0)).show(ui, |ui| {
                ui.set_width(w - 30.0);
                ui.horizontal(|ui| {
                    icons::icon(ui, if up { Icon::Upload } else { Icon::Download }, 14.0, ACCENT());
                    ui.label(RichText::new(short(name, 50)).size(12.5).color(TEXT()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(format!("{} / {}", fmt(*done), fmt(*total))).size(11.0).color(DIM()));
                    });
                });
                let frac = if *total == 0 { 1.0 } else { *done as f32 / *total as f32 };
                ui.add(egui::ProgressBar::new(frac).desired_height(5.0));
            });
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        if let Some(path) = self.last_download.clone() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(crate::tr!("Saved: {}", path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())).size(11.5).color(GREEN()));
                if ui.add(egui::Button::new(RichText::new(crate::i18n::t("Show in folder")).size(11.5)).frame(false)).clicked() {
                    crate::servers::show_in_folder(&path);
                }
                if ui.add(egui::Button::new(RichText::new("×").size(12.0).color(FAINT())).frame(false)).clicked() {
                    self.last_download = None;
                }
            });
        }
        let filter = self.file_filter.to_lowercase();
        let shown: Vec<&FileEntry> = files.iter().filter(|f| filter.is_empty() || f.name.to_lowercase().contains(&filter) || f.uploader.to_lowercase().contains(&filter)).collect();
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
            crate::tr!("Only {} can upload here. You can download.", if upload_groups.is_empty() { crate::i18n::t("some groups").to_string() } else { upload_groups.join(", ") })
        } else if upload_groups.is_empty() {
            crate::i18n::t("Everyone who sees this room can upload. Files go to your Downloads folder.").to_string()
        } else {
            crate::tr!("Upload: {}. Files go to your Downloads folder.", upload_groups.join(", "))
        };
        ui.horizontal(|ui| {
            icons::icon(ui, Icon::Info, 11.0, FAINT());
            ui.label(RichText::new(note).size(11.0).color(FAINT()));
        });
    }

    fn forum_view(&mut self, ui: &mut egui::Ui, channel: u32, acts: &mut Vec<Action>) {
        let Some(s) = &self.sess else { return };
        let Some(f) = s.forum.as_ref().filter(|f| f.channel == channel) else {
            ui.add_space(20.0);
            ui.spinner();
            return;
        };
        let posts = f.posts.clone();
        let open = f.open.clone();
        let me = s.me().map(|c| c.identity.clone()).unwrap_or_default();
        let moderate = s.can(PERM_MODERATE_POSTS);
        let w = ui.available_width();
        ui.add_space(6.0);
        if let Some((post, replies)) = open {
            ui.horizontal(|ui| {
                if super::theme::back_button(ui, crate::i18n::t("All posts")).clicked() {
                    if let Some(f) = self.sess.as_mut().and_then(|s| s.forum.as_mut()) {
                        f.open = None;
                    }
                }
                ui.label(RichText::new(&post.title).size(17.0).strong().color(TEXT()));
                if post.author_identity == me || moderate {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new(crate::i18n::t("Delete post")).color(RED())).frame(false)).clicked() {
                            acts.push(Action::Send(ClientMsg::ForumDelete { channel, post: post.id }));
                            if let Some(f) = self.sess.as_mut().and_then(|s| s.forum.as_mut()) {
                                f.open = None;
                            }
                        }
                    });
                }
            });
            let input_h = 50.0;
            egui::ScrollArea::vertical().id_source(("thread", post.id)).max_height(ui.available_height() - input_h).auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                ui.set_width(w - 10.0);
                egui::Frame::none().fill(CARD()).stroke(Stroke::new(1.0_f32, LINE())).rounding(Rounding::same(6.0)).inner_margin(egui::Margin::same(14.0)).show(ui, |ui| {
                    ui.set_width(w - 40.0);
                    ui.horizontal(|ui| {
                        self.face(ui, &post.author_identity, &post.author, 26.0);
                        let c = self.name_color(&post.author_identity, &post.author);
                        ui.label(RichText::new(&post.author).strong().color(c));
                        ui.label(RichText::new(format!("· {}", local(post.ts).format("%d/%m/%Y %H:%M"))).size(11.5).color(FAINT()));
                    });
                    ui.add_space(4.0);
                    self.rich_text(ui, &post.text, self.s.chat_font, false, acts);
                    if let Some(h) = &post.image {
                        self.picture(ui, h, w - 60.0, 360.0);
                    }
                    if let Some(p) = &post.preview {
                        self.preview_card(ui, p, (w - 60.0).min(520.0));
                    }
                });
                ui.add_space(8.0);
                ui.label(RichText::new(crate::tr!("{} replies", replies.len())).size(11.5).strong().color(DIM()));
                let max_w = (w * 0.72).clamp(220.0, 620.0);
                let mut prev: Option<String> = None;
                for r in &replies {
                    let first = prev.as_deref() != Some(r.from_identity.as_str());
                    prev = Some(r.from_identity.clone());
                    let mine = r.from_identity == me;
                    if first {
                        ui.add_space(4.0);
                    }
                    self.bubble(ui, ChatKey::Private(u32::MAX), r, mine, first, max_w, self.s.chat_font, acts);
                }
            });
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut self.reply_input).hint_text(crate::i18n::t("Reply…")).desired_width(ui.available_width() - 74.0).margin(vec2(10.0, 9.0)));
                let go = send_button(ui, !self.reply_input.trim().is_empty()).clicked()
                    || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                if go && !self.reply_input.trim().is_empty() {
                    let text = std::mem::take(&mut self.reply_input);
                    acts.push(Action::Send(ClientMsg::ForumReply { channel, post: post.id, text }));
                    r.request_focus();
                }
            });
            return;
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(crate::tr!("{} posts", posts.len())).size(12.0).color(DIM()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let b = egui::Button::new(RichText::new(format!("+  {}", crate::i18n::t("New post"))).color(Color32::WHITE)).fill(ACCENT()).min_size(vec2(110.0, 30.0));
                if ui.add(b).clicked() {
                    self.post_form = Some((String::new(), String::new()));
                    self.chat_image = None;
                }
            });
        });
        ui.add_space(6.0);
        egui::ScrollArea::vertical().id_source(("forum", channel)).auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(w - 10.0);
            if posts.is_empty() {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(crate::i18n::t("No posts yet. Start the first one!")).color(FAINT()));
                });
            }
            for p in &posts {
                let thumb = p.image.clone().or_else(|| p.preview.as_ref().and_then(|x| x.image.clone()));
                let resp = egui::Frame::none()
                    .fill(CARD())
                    .stroke(Stroke::new(1.0_f32, LINE()))
                    .rounding(Rounding::same(6.0))
                    .inner_margin(egui::Margin::same(12.0))
                    .show(ui, |ui| {
                        ui.set_width(w - 36.0);
                        ui.horizontal_top(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(w - 36.0 - if thumb.is_some() { 110.0 } else { 0.0 });
                                ui.label(RichText::new(&p.title).size(15.0).strong().color(TEXT()));
                                ui.horizontal(|ui| {
                                    let c = self.name_color(&p.author_identity, &p.author);
                                    ui.label(RichText::new(&p.author).size(12.0).strong().color(c));
                                    ui.label(RichText::new(short(&p.text.replace('\n', " "), 90)).size(12.0).color(DIM()));
                                });
                                ui.horizontal(|ui| {
                                    icons::icon(ui, Icon::Chat, 12.0, FAINT());
                                    ui.label(RichText::new(p.replies.to_string()).size(11.5).color(FAINT()));
                                    ui.label(RichText::new(format!("·  {}", ago(p.last_activity))).size(11.5).color(FAINT()));
                                });
                            });
                            if let Some(h) = &thumb {
                                let key = self.sess.as_ref().map(|s| s.key.clone()).unwrap_or_default();
                                let (r, _) = ui.allocate_exact_size(vec2(96.0, 64.0), Sense::hover());
                                match self.dir.tex(ui.ctx(), &key, h) {
                                    Some((t, size)) => {
                                        let shape = super::shell::textured(r, Rounding::same(4.0), t, super::shell::cover_uv(size, r.size()));
                                        ui.painter().add(shape);
                                    }
                                    None => {
                                        ui.painter().rect_filled(r, Rounding::same(4.0), CARD_HI());
                                    }
                                }
                            }
                        });
                    })
                    .response
                    .interact(Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.hovered() {
                    ui.painter().rect_stroke(resp.rect, Rounding::same(6.0), Stroke::new(1.0_f32, ACCENT()));
                }
                if resp.clicked() {
                    if let Some(f) = self.sess.as_mut().and_then(|s| s.forum.as_mut()) {
                        f.open = Some((p.clone(), vec![]));
                    }
                    acts.push(Action::Send(ClientMsg::ForumOpenPost { channel, post: p.id }));
                }
                ui.add_space(6.0);
            }
        });
    }
}

fn date_separator(ui: &mut egui::Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
    let g = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(11.0), DIM());
    let y = r.center().y;
    let gap = g.size().x / 2.0 + 10.0;
    ui.painter().hline(r.left()..=(r.center().x - gap), y, Stroke::new(1.0_f32, LINE()));
    ui.painter().hline((r.center().x + gap)..=r.right(), y, Stroke::new(1.0_f32, LINE()));
    ui.painter().galley(pos2(r.center().x - g.size().x / 2.0, y - g.size().y / 2.0), g, DIM());
}

fn theme_icon(ui: &mut egui::Ui, ic: Icon, tip: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, Rounding::same(4.0), CARD_HI());
    }
    icons::paint(ui.painter(), r.shrink(8.0), ic, if resp.hovered() { ACCENT() } else { DIM() });
    resp.on_hover_text(tip)
}

fn send_button(ui: &mut egui::Ui, enabled: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(38.0, 34.0), if enabled { Sense::click() } else { Sense::hover() });
    let fill = if !enabled { CARD_HI() } else if resp.hovered() { ACCENT().linear_multiply(0.85) } else { ACCENT() };
    ui.painter().rect_filled(r, Rounding::same(4.0), fill);
    icons::paint(ui.painter(), r.shrink(9.0), Icon::Send, if enabled { Color32::WHITE } else { FAINT() });
    resp
}
