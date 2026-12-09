//! Computers, inside a server: the voice rooms on the left, then a column with the
//! community's pages (announcements, chats, forums, file rooms — cards the admins
//! arrange), the server's cover across the top, the open page, and at the bottom a
//! dock with every chat: the voice room I'm in, the server chat, private chats and
//! friends. Admins can also send everyone an alert with a sound.

use super::app::*;
use super::icons::{self, Icon};
use super::main_view::{kind_color, kind_icon, short};
use super::theme::*;
use eframe::egui::{
    self, pos2, vec2, Align, Color32, Layout, Rect, RichText, Rounding, Sense, Stroke,
};
use s2m_proto::*;

const CARD_H: f32 = 66.0;
const DOCK_BAR: f32 = 40.0;
/// the server cover: best size, shown whole
pub const HEADER_W: u32 = 1200;
pub const HEADER_H: u32 = 150;

/// The pages as shown: saved sections (only pages that exist), then every page not
/// placed yet, so a new page shows up without anyone arranging it.
pub fn effective(s: &Session) -> HomeLayout {
    let mut h = s.home.clone();
    let is_page = |id: u32| {
        s.channels
            .get(&id)
            .map(|c| c.kind != RoomKind::Voice)
            .unwrap_or(false)
    };
    for sec in &mut h.sections {
        sec.cards.retain(|c| is_page(c.channel));
    }
    let placed: std::collections::HashSet<u32> = h
        .sections
        .iter()
        .flat_map(|s| s.cards.iter().map(|c| c.channel))
        .chain(h.hidden.iter().copied())
        .collect();
    let mut rest: Vec<(i32, String, u32)> = s
        .channels
        .values()
        .filter(|c| c.kind != RoomKind::Voice && !placed.contains(&c.id))
        .map(|c| (c.order, c.name.clone(), c.id))
        .collect();
    rest.sort();
    if !rest.is_empty() {
        if h.sections.is_empty() {
            h.sections.push(HomeSection::default());
        }
        let last = h.sections.last_mut().unwrap();
        for (_, _, id) in rest {
            last.cards.push(HomeCard {
                channel: id,
                size: CardSize::Small,
            });
        }
    }
    h
}

/// The page that opens by itself: the server's choice, else the first card.
fn start_page(s: &Session) -> Option<u32> {
    let h = effective(s);
    h.start_page
        .filter(|p| s.channels.contains_key(p))
        .or_else(|| {
            h.sections
                .iter()
                .flat_map(|x| x.cards.iter())
                .map(|c| c.channel)
                .next()
        })
}

fn count_label(kind: RoomKind, n: u32) -> String {
    match kind {
        RoomKind::Forum => crate::tr!("{} posts", n),
        RoomKind::Files => crate::tr!("{} files", n),
        RoomKind::Info => crate::tr!("{} announcements", n),
        _ => crate::tr!("{} messages", n),
    }
}

/// A small square button with an icon.
fn mini_button(ui: &mut egui::Ui, r: Rect, ic: Icon, id: impl std::hash::Hash) -> egui::Response {
    let resp = ui.interact(r, ui.id().with(id), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r, Rounding::same(6.0), CARD_HI());
    }
    icons::paint(
        p,
        r.shrink(4.0),
        ic,
        if resp.hovered() { TEXT() } else { DIM() },
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Where a dragged card lands: before a card, or at the end of a section.
#[derive(Clone, Copy, PartialEq)]
enum Drop {
    Before(usize, usize),
    End(usize),
}

impl App {
    /// The server chat: in the dock on computers.
    pub fn open_server_chat(&mut self) {
        if super::main_view::pages_in_list(&self.ctx) {
            self.active_chat = ChatKey::Server;
        } else {
            self.dock_key = DockKey::Chat(ChatKey::Server);
            self.dock_open = true;
        }
    }

    // ------------------------------------------------------------ pages column

    pub fn pages_column(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let Some(s) = self.sess.as_ref() else { return };
        let accent = self.pal.accent;
        let can_edit = s.can(PERM_SERVER);
        let can_rooms = s.can(PERM_ROOMS);
        let editing = self.home_edit.is_some();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(crate::i18n::t("PAGES"))
                    .size(11.5)
                    .strong()
                    .color(DIM()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if can_edit && !editing {
                    let r = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover()).0;
                    if mini_button(ui, r, Icon::Pencil, "pages_edit")
                        .on_hover_text(crate::i18n::t("Arrange the pages"))
                        .clicked()
                    {
                        self.home_edit = self.sess.as_ref().map(effective);
                    }
                }
            });
        });
        ui.add_space(4.0);
        let Some(s) = self.sess.as_ref() else { return };
        let mut h = self.home_edit.clone().unwrap_or_else(|| effective(s));
        let key = s.key.clone();
        let viewing = s.viewing;
        let dragging = self.home_drag;
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let released = ui.input(|i| i.pointer.any_released());
        let mut drop: Option<Drop> = None;
        let mut hide: Option<(usize, usize)> = None;
        let mut sec_del: Option<usize> = None;
        let mut sec_up: Option<usize> = None;
        egui::ScrollArea::vertical()
            .id_salt("pages_col")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let w = ui.available_width();
                let nsec = h.sections.len();
                for si in 0..nsec {
                    if editing {
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut h.sections[si].title)
                                    .hint_text(crate::i18n::t("Section title"))
                                    .desired_width((w - 64.0).max(60.0))
                                    .char_limit(40),
                            );
                            if si > 0
                                && ui
                                    .small_button("↑")
                                    .on_hover_text(crate::i18n::t("Move section up"))
                                    .clicked()
                            {
                                sec_up = Some(si);
                            }
                            if nsec > 1 {
                                let r = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover()).0;
                                if mini_button(ui, r, Icon::Trash, ("sec_del", si))
                                    .on_hover_text(crate::i18n::t("Remove section"))
                                    .clicked()
                                {
                                    sec_del = Some(si);
                                }
                            }
                        });
                        ui.add_space(4.0);
                    } else if !h.sections[si].title.trim().is_empty() {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(h.sections[si].title.to_uppercase())
                                .size(10.5)
                                .strong()
                                .color(FAINT()),
                        );
                    }
                    let cards = h.sections[si].cards.clone();
                    for (ci, card) in cards.iter().enumerate() {
                        let Some(ch) = s.channels.get(&card.channel) else {
                            continue;
                        };
                        let sense = if editing {
                            Sense::click_and_drag()
                        } else {
                            Sense::click()
                        };
                        let (r, resp) = ui.allocate_exact_size(vec2(w, CARD_H), sense);
                        let hov = resp.hovered() && dragging.is_none();
                        let open = viewing == Some(card.channel) && !editing;
                        let col = kind_color(ch.kind);
                        let unread = s.room_unread.get(&card.channel).copied().unwrap_or(0);
                        let prev = s.previews.get(&card.channel).cloned().unwrap_or_default();
                        let banner = ch
                            .banner
                            .as_ref()
                            .and_then(|b| self.dir.tex(ui.ctx(), &key, b));
                        let p = ui.painter().with_clip_rect(r);
                        let p = &p;
                        let lifted = dragging == Some(card.channel);
                        let fill = if open {
                            ACCENT_BG()
                        } else if hov {
                            CARD_HI()
                        } else {
                            CARD()
                        };
                        p.rect_filled(
                            r,
                            Rounding::same(10.0),
                            if lifted {
                                fill.gamma_multiply(0.4)
                            } else {
                                fill
                            },
                        );
                        // the page's banner as a thin strip on top (or a line of its colour)
                        if let Some((tex, sz)) = banner {
                            let strip = Rect::from_min_size(r.min, vec2(r.width(), 12.0));
                            p.add(super::shell::textured(
                                strip,
                                Rounding {
                                    nw: 10.0,
                                    ne: 10.0,
                                    sw: 0.0,
                                    se: 0.0,
                                },
                                tex,
                                super::shell::cover_uv(sz, strip.size()),
                            ));
                        } else {
                            p.rect_filled(
                                Rect::from_min_size(r.min + vec2(12.0, 0.0), vec2(28.0, 3.0)),
                                Rounding::same(2.0),
                                col,
                            );
                        }
                        p.rect_stroke(
                            r,
                            Rounding::same(10.0),
                            Stroke::new(
                                1.0_f32,
                                if open {
                                    accent
                                } else if hov {
                                    col
                                } else {
                                    LINE()
                                },
                            ),
                        );
                        let ic = Rect::from_min_size(
                            pos2(r.left() + 10.0, r.top() + 20.0),
                            vec2(15.0, 15.0),
                        );
                        icons::paint(p, ic, kind_icon(ch.kind), col);
                        // leave room for the buttons while arranging
                        let room_for = if editing { 120.0 } else { 50.0 };
                        let max = ((r.width() - room_for) / 7.0) as usize;
                        p.text(
                            pos2(ic.right() + 7.0, ic.center().y),
                            egui::Align2::LEFT_CENTER,
                            short(ch.shown(), max.max(6)),
                            egui::FontId::proportional(13.5),
                            TEXT(),
                        );
                        let line = if prev.line.is_empty() {
                            count_label(ch.kind, prev.count)
                        } else {
                            prev.line.clone()
                        };
                        p.text(
                            pos2(r.left() + 10.0, r.bottom() - 15.0),
                            egui::Align2::LEFT_CENTER,
                            short(&line, ((r.width() - 20.0) / 6.4).max(6.0) as usize),
                            egui::FontId::proportional(11.5),
                            DIM(),
                        );
                        if unread > 0 && !editing {
                            super::main_view::new_badge_pub(
                                p,
                                pos2(r.right() - 8.0, ic.center().y),
                                unread,
                            );
                        }
                        if editing {
                            // change the page, hide it from the column, or delete it
                            let at = |i: f32| {
                                Rect::from_min_size(
                                    pos2(r.right() - 28.0 - i * 24.0, r.top() + 16.0),
                                    vec2(22.0, 22.0),
                                )
                            };
                            if can_rooms
                                && mini_button(ui, at(2.0), Icon::Gear, ("pg_edit", card.channel))
                                    .on_hover_text(crate::i18n::t(
                                        "Page settings (name, icon, banner…)",
                                    ))
                                    .clicked()
                            {
                                acts.push(Action::EditChannel(card.channel));
                            }
                            if mini_button(ui, at(1.0), Icon::EyeOff, ("pg_hide", card.channel))
                                .on_hover_text(crate::i18n::t("Hide from the pages"))
                                .clicked()
                            {
                                hide = Some((si, ci));
                            }
                            if can_rooms
                                && mini_button(ui, at(0.0), Icon::Trash, ("pg_del", card.channel))
                                    .on_hover_text(crate::i18n::t("Delete the page"))
                                    .clicked()
                            {
                                self.page_delete = Some(card.channel);
                            }
                            if resp.drag_started() {
                                self.home_drag = Some(card.channel);
                            }
                            if dragging.is_some() && dragging != Some(card.channel) {
                                if let Some(pt) = pointer {
                                    if r.contains(pt) {
                                        let top = pt.y < r.center().y;
                                        let at = if top { ci } else { ci + 1 };
                                        let y = if top { r.top() - 3.0 } else { r.bottom() + 3.0 };
                                        ui.painter().hline(
                                            r.x_range(),
                                            y,
                                            Stroke::new(3.0_f32, accent),
                                        );
                                        if released {
                                            drop = Some(if at >= cards.len() {
                                                Drop::End(si)
                                            } else {
                                                Drop::Before(si, at)
                                            });
                                        }
                                    }
                                }
                            }
                        } else {
                            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                            if resp.clicked() {
                                acts.push(Action::ViewRoom(card.channel));
                            }
                            // right click: change or delete the page
                            if can_rooms {
                                resp.context_menu(|ui| {
                                    ui.set_min_width(200.0);
                                    if super::main_view::menu_item(
                                        ui,
                                        Icon::Gear,
                                        crate::i18n::t("Page settings…"),
                                        TEXT(),
                                    ) {
                                        acts.push(Action::EditChannel(card.channel));
                                        ui.close_menu();
                                    }
                                    if super::main_view::menu_item(
                                        ui,
                                        Icon::Trash,
                                        crate::i18n::t("Delete the page…"),
                                        RED(),
                                    ) {
                                        self.page_delete = Some(card.channel);
                                        ui.close_menu();
                                    }
                                });
                            }
                        }
                        ui.add_space(6.0);
                    }
                    if editing {
                        let (zone, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
                        let over = dragging.is_some()
                            && pointer.map(|p| zone.contains(p)).unwrap_or(false);
                        ui.painter().rect_stroke(
                            zone,
                            Rounding::same(8.0),
                            Stroke::new(1.0_f32, if over { accent } else { LINE() }),
                        );
                        ui.painter().text(
                            zone.center(),
                            egui::Align2::CENTER_CENTER,
                            crate::i18n::t("Drop here"),
                            egui::FontId::proportional(11.0),
                            FAINT(),
                        );
                        if over && released {
                            drop = Some(Drop::End(si));
                        }
                        ui.add_space(10.0);
                    }
                }
                if h.sections.iter().all(|x| x.cards.is_empty()) && !editing {
                    ui.label(
                        RichText::new(crate::i18n::t("No pages yet."))
                            .size(12.0)
                            .color(FAINT()),
                    );
                }
                if editing {
                    if ui
                        .button(format!("+  {}", crate::i18n::t("New section")))
                        .clicked()
                    {
                        h.sections.push(HomeSection::default());
                    }
                    if ui
                        .button(format!("+  {}", crate::i18n::t("New page…")))
                        .clicked()
                    {
                        acts.push(Action::NewChannel(None));
                    }
                    let hidden: Vec<u32> = h
                        .hidden
                        .iter()
                        .copied()
                        .filter(|id| s.channels.contains_key(id))
                        .collect();
                    if !hidden.is_empty() {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(crate::i18n::t("Hidden"))
                                .size(11.0)
                                .color(DIM()),
                        );
                        for id in hidden {
                            let name = s
                                .channels
                                .get(&id)
                                .map(|c| c.shown().to_string())
                                .unwrap_or_default();
                            if ui
                                .button(format!("+  {name}"))
                                .on_hover_text(crate::i18n::t("Show it again"))
                                .clicked()
                            {
                                h.hidden.retain(|x| *x != id);
                                if h.sections.is_empty() {
                                    h.sections.push(HomeSection::default());
                                }
                                h.sections.last_mut().unwrap().cards.push(HomeCard {
                                    channel: id,
                                    size: CardSize::Small,
                                });
                            }
                        }
                    }
                }
            });

        // what was dragged where
        if let (Some(ch), Some(d)) = (dragging, drop) {
            let mut from = None;
            for (si, sec) in h.sections.iter().enumerate() {
                if let Some(ci) = sec.cards.iter().position(|c| c.channel == ch) {
                    from = Some((si, ci));
                }
            }
            if let Some((fs, fc)) = from {
                let card = h.sections[fs].cards.remove(fc);
                match d {
                    Drop::Before(si, mut ci) => {
                        if fs == si && fc < ci {
                            ci -= 1;
                        }
                        let ci = ci.min(h.sections[si].cards.len());
                        h.sections[si].cards.insert(ci, card);
                    }
                    Drop::End(si) => h.sections[si].cards.push(card),
                }
            }
        }
        if released {
            self.home_drag = None;
        } else if let (Some(ch), Some(pt)) = (self.home_drag, pointer) {
            if let Some(name) = self
                .sess
                .as_ref()
                .and_then(|s| s.channels.get(&ch))
                .map(|c| c.shown().to_string())
            {
                let g = Rect::from_min_size(pt + vec2(10.0, 10.0), vec2(170.0, 30.0));
                let p = ui.ctx().layer_painter(egui::LayerId::new(
                    egui::Order::Tooltip,
                    egui::Id::new("page_drag"),
                ));
                p.rect_filled(g, Rounding::same(8.0), CARD_HI());
                p.rect_stroke(g, Rounding::same(8.0), Stroke::new(1.0_f32, accent));
                p.text(
                    g.left_center() + vec2(10.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    short(&name, 20),
                    egui::FontId::proportional(12.5),
                    TEXT(),
                );
            }
        }
        if let Some((si, ci)) = hide {
            let c = h.sections[si].cards.remove(ci);
            h.hidden.push(c.channel);
        }
        if let Some(si) = sec_up {
            h.sections.swap(si, si - 1);
        }
        if let Some(si) = sec_del {
            let cards = std::mem::take(&mut h.sections[si].cards);
            h.sections.remove(si);
            let to = si.saturating_sub(1).min(h.sections.len() - 1);
            h.sections[to].cards.extend(cards);
        }
        if editing {
            self.home_edit = Some(h);
        }
    }

    // ------------------------------------------------------------ the right side

    pub fn server_desktop(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let Some(s) = self.sess.as_ref() else { return };
        // a page is always open: the server's start page, else the first card
        if s.viewing.is_none() && self.home_edit.is_none() {
            if let Some(p) = start_page(s) {
                acts.push(Action::ViewRoom(p));
            }
        }
        let full = ui.available_rect_before_wrap();
        let dock_top = self.dock(ui, full, acts);
        let top = Rect::from_min_max(full.min, pos2(full.right(), dock_top));
        let mut ui = ui.child_ui(top, Layout::top_down(Align::Min), None);
        ui.set_clip_rect(top);
        let ui = &mut ui;
        // the server's cover, whole, across the top
        let Some(s) = self.sess.as_ref() else { return };
        let key = s.key.clone();
        let header = s
            .home
            .header
            .as_ref()
            .and_then(|h| self.dir.tex(ui.ctx(), &key, h));
        if let Some((tex, sz)) = header {
            let w = ui.available_width();
            let hgt = (w * sz.y / sz.x.max(1.0)).clamp(30.0, HEADER_H as f32);
            let (r, _) = ui.allocate_exact_size(vec2(w, hgt), Sense::hover());
            let scale = (r.width() / sz.x.max(1.0)).min(r.height() / sz.y.max(1.0));
            let img = Rect::from_center_size(r.center(), sz * scale);
            ui.painter().add(super::shell::textured(
                img,
                Rounding::ZERO,
                tex,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            ));
        }
        if self.home_edit.is_some() {
            return self.pages_editor(ui);
        }
        self.live_area(ui, acts);
        let page = self.sess.as_ref().and_then(|s| s.viewing);
        let Some(page) = page else {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(crate::i18n::t("This server has no pages yet."))
                        .size(15.0)
                        .color(DIM()),
                );
                let admin = self
                    .sess
                    .as_ref()
                    .map(|s| s.can(PERM_SERVER))
                    .unwrap_or(false);
                if admin
                    && ui
                        .button(format!("+  {}", crate::i18n::t("New page…")))
                        .clicked()
                {
                    acts.push(Action::NewChannel(None));
                }
            });
            return;
        };
        // the open page: its bar, then its contents (the chat tabs are in the dock)
        self.active_chat = ChatKey::Room(page);
        self.room_bar(ui, acts);
        let r = ui.available_rect_before_wrap().shrink2(vec2(12.0, 8.0));
        let mut c = ui.child_ui(r, Layout::top_down(Align::Min), None);
        self.chat_in(&mut c, ChatKey::Room(page), false, acts);
    }

    /// chat_view for one chat, with its own message box contents.
    fn chat_in(&mut self, ui: &mut egui::Ui, key: ChatKey, dock: bool, acts: &mut Vec<Action>) {
        let saved_active = self.active_chat;
        let saved_view = self.sess.as_ref().and_then(|s| s.viewing);
        if dock {
            // the dock shows my voice room's chat (not the page), or the server/private chats
            if let Some(s) = self.sess.as_mut() {
                s.viewing = None;
            }
            self.active_chat = key;
        }
        let input_key = match key {
            ChatKey::Room(0) => {
                ChatKey::Room(self.sess.as_ref().map(|s| s.my_channel()).unwrap_or(0))
            }
            k => k,
        };
        self.chat_input = self.chat_inputs.remove(&input_key).unwrap_or_default();
        self.chat_tabs = false;
        self.chat_view(ui, acts);
        self.chat_tabs = true;
        self.chat_inputs
            .insert(input_key, std::mem::take(&mut self.chat_input));
        if dock {
            if let Some(s) = self.sess.as_mut() {
                s.viewing = saved_view;
            }
            self.active_chat = saved_active;
        }
    }

    /// While arranging: the cover, the welcome page and the start page, Save and Cancel.
    fn pages_editor(&mut self, ui: &mut egui::Ui) {
        let Some(s) = self.sess.as_ref() else { return };
        let accent = self.pal.accent;
        let Some(mut h) = self.home_edit.clone() else {
            return;
        };
        let mut pages: Vec<(u32, String)> = Vec::new();
        for c in h.sections.iter().flat_map(|x| x.cards.iter()) {
            if let Some(ch) = s.channels.get(&c.channel) {
                if !pages.iter().any(|p| p.0 == ch.id) {
                    pages.push((ch.id, ch.shown().to_string()));
                }
            }
        }
        let name_of = |id: Option<u32>, none: &str| {
            id.and_then(|i| pages.iter().find(|p| p.0 == i).map(|p| p.1.clone()))
                .unwrap_or_else(|| none.to_string())
        };
        let mut save = false;
        let mut cancel = false;
        egui::ScrollArea::vertical()
            .id_salt("pages_editor")
            .show(ui, |ui| {
                egui::Frame::none()
                    .inner_margin(egui::Margin::same(20.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            icons::icon(ui, Icon::Pencil, 16.0, accent);
                            ui.label(
                                RichText::new(crate::i18n::t("Arranging the pages"))
                                    .size(18.0)
                                    .strong()
                                    .color(TEXT()),
                            );
                        });
                        ui.label(
                            RichText::new(crate::i18n::t(
                                "In the column of pages: drag the cards to change the order, group them in sections, hide the ones you don't want there.",
                            ))
                            .size(12.5)
                            .color(DIM()),
                        );
                        ui.add_space(14.0);
                        super::shell::label(
                            ui,
                            &crate::tr!(
                                "SERVER COVER (top of the page · best {} × {} px, shown whole · GIF works)",
                                HEADER_W,
                                HEADER_H
                            ),
                        );
                        let mut cover = h.header.clone();
                        self.image_field(
                            ui,
                            AssetPurpose::ServerBanner,
                            &mut cover,
                            vec2(320.0, 40.0),
                            crate::i18n::t("No cover"),
                        );
                        h.header = cover;
                        ui.add_space(10.0);
                        super::shell::label(
                            ui,
                            crate::i18n::t("WHAT SOMEONE SEES THE FIRST TIME THEY COME"),
                        );
                        egui::ComboBox::from_id_salt("welcome_page")
                            .selected_text(name_of(h.welcome_page, crate::i18n::t("The start page")))
                            .width(300.0)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut h.welcome_page,
                                    None,
                                    crate::i18n::t("The start page"),
                                );
                                for (id, n) in &pages {
                                    ui.selectable_value(&mut h.welcome_page, Some(*id), n);
                                }
                            });
                        ui.label(
                            RichText::new(crate::i18n::t(
                                "For example a \"Welcome\" announcement room with the rules and how the server works.",
                            ))
                            .size(11.5)
                            .color(FAINT()),
                        );
                        ui.add_space(10.0);
                        super::shell::label(ui, crate::i18n::t("WHAT OPENS WHEN PEOPLE COME BACK"));
                        egui::ComboBox::from_id_salt("start_page")
                            .selected_text(name_of(h.start_page, crate::i18n::t("The first card")))
                            .width(300.0)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut h.start_page,
                                    None,
                                    crate::i18n::t("The first card"),
                                );
                                for (id, n) in &pages {
                                    ui.selectable_value(&mut h.start_page, Some(*id), n);
                                }
                            });
                        ui.add_space(18.0);
                        ui.horizontal(|ui| {
                            let b = egui::Button::new(
                                RichText::new(crate::i18n::t("Save")).color(Color32::WHITE),
                            )
                            .fill(accent)
                            .min_size(vec2(110.0, 32.0));
                            if ui.add(b).clicked() {
                                save = true;
                            }
                            if ui
                                .add(egui::Button::new(crate::i18n::t("Cancel")).min_size(vec2(90.0, 32.0)))
                                .clicked()
                            {
                                cancel = true;
                            }
                        });
                    });
            });
        if cancel {
            self.home_edit = None;
            self.home_drag = None;
        } else if save {
            self.send(ClientMsg::SetHome(h));
            self.home_edit = None;
            self.home_drag = None;
            self.toast(crate::i18n::t("Pages saved"), ToastKind::Ok);
        } else {
            self.home_edit = Some(h);
        }
    }

    // ------------------------------------------------------------ the chat dock

    /// The dock at the bottom of `full`; returns where its top edge is.
    fn dock(&mut self, ui: &mut egui::Ui, full: Rect, acts: &mut Vec<Action>) -> f32 {
        let Some(s) = self.sess.as_ref() else {
            return full.bottom();
        };
        let accent = self.pal.accent;
        let room = s.my_channel();
        let room_name = s
            .channels
            .get(&room)
            .map(|c| c.shown().to_string())
            .unwrap_or_default();
        // the chats: my voice room, the server, private chats, friends
        let mut tabs: Vec<(DockKey, String, Icon, u32, bool)> = vec![
            (
                DockKey::Chat(ChatKey::Room(0)),
                room_name,
                Icon::Channel,
                s.unread.get(&ChatKey::Room(room)).copied().unwrap_or(0),
                false,
            ),
            (
                DockKey::Chat(ChatKey::Server),
                crate::i18n::t("Server").to_string(),
                Icon::Server,
                s.unread.get(&ChatKey::Server).copied().unwrap_or(0),
                false,
            ),
        ];
        for k in &s.chat_order {
            if let ChatKey::Private(p) = k {
                tabs.push((
                    DockKey::Chat(*k),
                    s.name_of(*p),
                    Icon::User,
                    s.unread.get(k).copied().unwrap_or(0),
                    true,
                ));
            }
        }
        for p in self.popups.clone() {
            let (title, _, _) = self.popup_title(&p);
            let unread = self.popup_unread.get(&p).copied().unwrap_or(0);
            tabs.push((DockKey::Friend(p), title, Icon::Star, unread, true));
        }
        if !tabs.iter().any(|t| t.0 == self.dock_key) {
            self.dock_key = DockKey::Chat(ChatKey::Room(0));
        }
        let target = if self.dock_open {
            self.dock_h.min((full.height() - 120.0).max(DOCK_BAR))
        } else {
            DOCK_BAR
        };
        let alerts_h = self.alerts.len().min(3) as f32 * 34.0;
        let h = ui
            .ctx()
            .animate_value_with_time(egui::Id::new("dock_h"), target, 0.22)
            + alerts_h;
        let r = Rect::from_min_max(pos2(full.left(), full.bottom() - h), full.max);
        let p = ui.painter().clone();
        p.rect_filled(r, Rounding::ZERO, PANEL_SOLID());
        p.hline(r.x_range(), r.top(), Stroke::new(1.0_f32, LINE()));
        let mut d = ui.child_ui(r, Layout::top_down(Align::Min), None);
        d.set_clip_rect(r);
        // drag the top edge to make it taller or shorter
        if self.dock_open {
            let edge = Rect::from_min_size(r.min - vec2(0.0, 3.0), vec2(r.width(), 7.0));
            let er = d.interact(edge, egui::Id::new("dock_edge"), Sense::drag());
            if er.hovered() || er.dragged() {
                d.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            }
            if er.dragged() {
                self.dock_h = (self.dock_h - er.drag_delta().y)
                    .clamp(140.0, (full.height() - 120.0).max(160.0));
            }
        }
        // alerts from the admins, until closed
        let mut close_alert = None;
        let n = self.alerts.len();
        for i in (n.saturating_sub(3)..n).rev() {
            let (from, text, _) = self.alerts[i].clone();
            let (ar, _) = d.allocate_exact_size(vec2(r.width(), 34.0), Sense::hover());
            d.painter().rect_filled(
                ar.shrink2(vec2(8.0, 3.0)),
                Rounding::same(8.0),
                AMBER().gamma_multiply(0.22),
            );
            let ic =
                Rect::from_center_size(pos2(ar.left() + 24.0, ar.center().y), vec2(15.0, 15.0));
            icons::paint(d.painter(), ic, Icon::Bell, AMBER());
            d.painter().text(
                pos2(ar.left() + 40.0, ar.center().y),
                egui::Align2::LEFT_CENTER,
                format!(
                    "{from}: {}",
                    short(&text, ((ar.width() - 120.0) / 7.0).max(10.0) as usize)
                ),
                egui::FontId::proportional(13.0),
                TEXT(),
            );
            let xr =
                Rect::from_center_size(pos2(ar.right() - 24.0, ar.center().y), vec2(22.0, 22.0));
            if mini_button(&mut d, xr, Icon::Close, ("alert_x", i))
                .on_hover_text(crate::i18n::t("Close"))
                .clicked()
            {
                close_alert = Some(i);
            }
        }
        if let Some(i) = close_alert {
            self.alerts.remove(i);
        }
        // the bar: a tab per chat, and fold/unfold
        let (bar, _) = d.allocate_exact_size(vec2(r.width(), DOCK_BAR), Sense::hover());
        let mut b = d.child_ui(
            bar.shrink2(vec2(8.0, 5.0)),
            Layout::left_to_right(Align::Center),
            None,
        );
        b.spacing_mut().item_spacing.x = 4.0;
        let mut pick: Option<DockKey> = None;
        let mut close: Option<DockKey> = None;
        let mut fold = false;
        let mut alert = false;
        let admin = self
            .sess
            .as_ref()
            .map(|s| s.can(PERM_ANNOUNCE))
            .unwrap_or(false);
        let open = self.dock_open;
        b.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let r = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover()).0;
            let (ic, tip) = if open {
                (Icon::ChevronDown, crate::i18n::t("Minimise the chat"))
            } else {
                (Icon::Chat, crate::i18n::t("Open the chat"))
            };
            if mini_button(ui, r, ic, "dock_fold")
                .on_hover_text(tip)
                .clicked()
            {
                fold = true;
            }
            if admin {
                let r = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover()).0;
                if mini_button(ui, r, Icon::Bell, "dock_alert")
                    .on_hover_text(crate::i18n::t(
                        "Send an alert to everyone (pop-up with a sound)",
                    ))
                    .clicked()
                {
                    alert = true;
                }
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                for (k, name, ic, unread, closable) in &tabs {
                    let sel = *k == self.dock_key && open;
                    let (resp, x) = super::main_view::tab(
                        ui,
                        *ic,
                        &short(name, 18),
                        *unread,
                        sel,
                        accent,
                        *closable,
                    );
                    if x {
                        close = Some(k.clone());
                    } else if resp.clicked() {
                        pick = Some(k.clone());
                    }
                }
            });
        });
        if fold {
            self.dock_open = !self.dock_open;
        }
        if alert {
            self.alert_form = Some(String::new());
        }
        if let Some(k) = pick {
            if k == self.dock_key && self.dock_open {
                self.dock_open = false;
            } else {
                if let DockKey::Friend(p) = &k {
                    self.popup_unread.remove(p);
                }
                self.dock_key = k;
                self.dock_open = true;
            }
        }
        if let Some(k) = close {
            match k {
                DockKey::Chat(c) => acts.push(Action::CloseChat(c)),
                DockKey::Friend(p) => {
                    self.popups.retain(|x| *x != p);
                    self.popup_unread.remove(&p);
                }
            }
            self.dock_key = DockKey::Chat(ChatKey::Room(0));
        }
        // the open chat
        let body_top = d.cursor().top();
        if self.dock_open && r.bottom() - body_top > 60.0 {
            let body = Rect::from_min_max(
                pos2(r.left() + 12.0, body_top),
                pos2(r.right() - 12.0, r.bottom() - 6.0),
            );
            let mut c = d.child_ui(body, Layout::top_down(Align::Min), None);
            c.set_clip_rect(body);
            match self.dock_key.clone() {
                DockKey::Chat(k) => self.chat_in(&mut c, k, true, acts),
                DockKey::Friend(p) => {
                    self.popup_unread.remove(&p);
                    let w = c.available_width();
                    let lh = (body.height() - 52.0).max(40.0);
                    self.dm_body(&mut c, &p, w, lh);
                }
            }
        }
        r.top()
    }

    /// The alert pop-up everyone gets, and the form to send one (and "delete this page?").
    pub fn alerts_ui(&mut self, ctx: &egui::Context) {
        let accent = self.pal.accent;
        if let Some(id) = self.page_delete {
            let name = self
                .sess
                .as_ref()
                .and_then(|s| s.channels.get(&id))
                .map(|c| c.shown().to_string());
            match name {
                None => self.page_delete = None,
                Some(name) => {
                    let mut answer = None;
                    super::dialogs::modal(
                        ctx,
                        "page_delete",
                        crate::i18n::t("Delete the page"),
                        440.0,
                        |ui| {
                            ui.label(
                                RichText::new(crate::tr!("Delete \"{}\"?", name))
                                    .size(16.0)
                                    .strong()
                                    .color(TEXT()),
                            );
                            ui.add_space(6.0);
                            ui.label(
                            RichText::new(crate::i18n::t(
                                "Everything in it goes too (messages, posts, files). This can't be undone. To only take it off the column, hide it instead.",
                            ))
                            .size(12.5)
                            .color(DIM()),
                        );
                            ui.add_space(14.0);
                            ui.horizontal(|ui| {
                                let b = egui::Button::new(
                                    RichText::new(crate::i18n::t("Delete")).color(Color32::WHITE),
                                )
                                .fill(RED())
                                .min_size(vec2(110.0, 32.0));
                                if ui.add(b).clicked() {
                                    answer = Some(true);
                                }
                                if ui.button(crate::i18n::t("Cancel")).clicked() {
                                    answer = Some(false);
                                }
                            });
                        },
                    );
                    match answer {
                        Some(true) => {
                            self.send(ClientMsg::DeleteChannel { channel_id: id });
                            if let Some(h) = self.home_edit.as_mut() {
                                for sec in &mut h.sections {
                                    sec.cards.retain(|c| c.channel != id);
                                }
                            }
                            self.page_delete = None;
                        }
                        Some(false) => self.page_delete = None,
                        None => {}
                    }
                }
            }
        }
        if let Some((from, text)) = self.alert_popup.clone() {
            let mut ok = false;
            super::dialogs::modal(ctx, "alert_popup", crate::i18n::t("Alert"), 460.0, |ui| {
                ui.horizontal(|ui| {
                    icons::icon(ui, Icon::Bell, 18.0, AMBER());
                    ui.label(
                        RichText::new(crate::tr!("Alert from {}", from))
                            .size(13.0)
                            .color(DIM()),
                    );
                });
                ui.add_space(8.0);
                ui.label(RichText::new(&text).size(16.0).color(TEXT()));
                ui.add_space(14.0);
                if ui
                    .add(
                        egui::Button::new(RichText::new("OK").color(Color32::WHITE))
                            .fill(accent)
                            .min_size(vec2(100.0, 32.0)),
                    )
                    .clicked()
                {
                    ok = true;
                }
            });
            if ok {
                self.alert_popup = None;
            }
        }
        if let Some(mut text) = self.alert_form.clone() {
            let mut send = false;
            let mut cancel = false;
            super::dialogs::modal(
                ctx,
                "alert_form",
                crate::i18n::t("Alert everyone"),
                480.0,
                |ui| {
                    ui.label(
                    RichText::new(crate::i18n::t(
                        "Everyone online gets it right away, with a sound, and it stays at the top of their chat until they close it.",
                    ))
                    .size(12.5)
                    .color(DIM()),
                );
                    ui.add_space(8.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut text)
                            .hint_text(crate::i18n::t("e.g. The server restarts in 5 minutes"))
                            .char_limit(500)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        let b = egui::Button::new(
                            RichText::new(crate::i18n::t("Send to everyone")).color(Color32::WHITE),
                        )
                        .fill(accent)
                        .min_size(vec2(150.0, 32.0));
                        if ui.add_enabled(!text.trim().is_empty(), b).clicked() {
                            send = true;
                        }
                        if ui.button(crate::i18n::t("Cancel")).clicked() {
                            cancel = true;
                        }
                    });
                },
            );
            if send {
                self.send(ClientMsg::Alert {
                    text: text.trim().to_string(),
                });
                self.alert_form = None;
            } else if cancel {
                self.alert_form = None;
            } else {
                self.alert_form = Some(text);
            }
        }
    }
}
