//! The server's home page (computers): on the right of the voice rooms, a page of
//! cards for everything the community made — announcements, chats, forums, file
//! rooms — in sections, on the community's own background. Admins arrange it:
//! drag cards, change their size, add sections, pick a background.

use super::app::*;
use super::icons::{self, Icon};
use super::main_view::{kind_color, kind_icon};
use super::theme::{self, *};
use eframe::egui::{
    self, pos2, vec2, Align, Color32, Layout, Rect, RichText, Rounding, Sense, Stroke,
};
use s2m_proto::*;

const GAP: f32 = 12.0;
const CARD_H: f32 = 128.0;
const BIG_H: f32 = 190.0;
const MAX_W: f32 = 1120.0;

/// The page as shown: saved sections (only pages that exist), then every page not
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

fn count_label(kind: RoomKind, n: u32) -> String {
    match kind {
        RoomKind::Forum => crate::tr!("{} posts", n),
        RoomKind::Files => crate::tr!("{} files", n),
        RoomKind::Info => crate::tr!("{} announcements", n),
        _ => crate::tr!("{} messages", n),
    }
}

fn ago(ts: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let d = now.saturating_sub(ts);
    if ts == 0 {
        String::new()
    } else if d < 60 {
        crate::i18n::t("now").to_string()
    } else if d < 3600 {
        crate::tr!("{} min", d / 60)
    } else if d < 86400 {
        crate::tr!("{} h", d / 3600)
    } else {
        crate::tr!("{} d", d / 86400)
    }
}

/// A small square button with an icon (card corners in arrange mode).
fn mini_button(ui: &mut egui::Ui, r: Rect, ic: Icon, id: (&str, u32)) -> egui::Response {
    let resp = ui.interact(r, ui.id().with(id), Sense::click());
    let p = ui.painter();
    p.rect_filled(
        r,
        Rounding::same(6.0),
        if resp.hovered() { CARD_HI() } else { BG() },
    );
    p.rect_stroke(r, Rounding::same(6.0), Stroke::new(1.0_f32, LINE()));
    icons::paint(
        p,
        r.shrink(5.0),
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
    pub fn server_home(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let Some(s) = self.sess.as_ref() else { return };
        let accent = self.pal.accent;
        let key = s.key.clone();
        let can_edit = s.can(PERM_SERVER);
        let editing = self.home_edit.is_some();
        let layout = self.home_edit.clone().unwrap_or_else(|| effective(s));
        let full = ui.available_rect_before_wrap();

        // ------------------------------------------------ background
        let bg = layout
            .background
            .as_ref()
            .and_then(|h| self.dir.tex(ui.ctx(), &key, h));
        let p = ui.painter().clone();
        p.rect_filled(full, Rounding::ZERO, BG());
        if let Some((tex, sz)) = bg {
            p.add(super::shell::textured(
                full,
                Rounding::ZERO,
                tex,
                super::shell::cover_uv(sz, full.size()),
            ));
            // a veil, so cards and text stay readable on any picture
            let mut m = egui::Mesh::default();
            let top = BG().gamma_multiply(0.45);
            let bottom = BG().gamma_multiply(0.9);
            m.colored_vertex(full.left_top(), top);
            m.colored_vertex(full.right_top(), top);
            m.colored_vertex(full.right_bottom(), bottom);
            m.colored_vertex(full.left_bottom(), bottom);
            m.add_triangle(0, 1, 2);
            m.add_triangle(0, 2, 3);
            p.add(m);
        } else if let Some(c) = layout.color {
            let col = Color32::from_rgb(c[0], c[1], c[2]);
            let mut m = egui::Mesh::default();
            let top = col.gamma_multiply(0.55);
            let bottom = Color32::TRANSPARENT;
            let mid = pos2(full.right(), full.top() + full.height() * 0.6);
            m.colored_vertex(full.left_top(), top);
            m.colored_vertex(full.right_top(), top);
            m.colored_vertex(mid, bottom);
            m.colored_vertex(pos2(full.left(), mid.y), bottom);
            m.add_triangle(0, 1, 2);
            m.add_triangle(0, 2, 3);
            p.add(m);
        }

        // ------------------------------------------------ top right: search, edit
        let top = Rect::from_min_size(full.min, vec2(full.width(), 52.0));
        let mut bar = ui.child_ui(
            top.shrink2(vec2(16.0, 10.0)),
            Layout::right_to_left(Align::Center),
            None,
        );
        if theme::icon_button(
            &mut bar,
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
        if can_edit && !editing && bar.button(crate::i18n::t("Arrange home page")).clicked() {
            self.home_edit = Some(layout.clone());
        }
        if self.update.is_some() {
            let b = egui::Button::new(
                RichText::new(crate::i18n::t("Update available"))
                    .size(12.0)
                    .color(Color32::WHITE),
            )
            .fill(accent);
            if bar.add(b).clicked() {
                acts.push(Action::InstallUpdate);
            }
        }

        // ------------------------------------------------ the page
        let body = Rect::from_min_max(pos2(full.left(), top.bottom()), full.max);
        let mut c = ui.child_ui(body, Layout::top_down(Align::Min), None);
        let mut draft = layout.clone();
        let mut save = false;
        let mut cancel = false;
        egui::ScrollArea::vertical()
            .id_salt("server_home")
            .auto_shrink([false, false])
            .show(&mut c, |ui| {
                let w = ui.available_width().min(MAX_W);
                let pad = ((ui.available_width() - w) / 2.0).max(0.0) + 20.0;
                let w = w - 40.0;
                ui.horizontal(|ui| {
                    ui.add_space(pad);
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        if editing {
                            self.home_editor_bar(ui, &mut draft, &mut save, &mut cancel);
                            ui.add_space(10.0);
                        }
                        // arranging: no big banner, the cards come first
                        if !editing {
                            self.home_hero(ui, &draft, w);
                        }
                        ui.add_space(16.0);
                        self.home_sections(ui, &mut draft, w, editing, acts);
                        ui.add_space(30.0);
                    });
                });
            });
        if editing {
            if cancel {
                self.home_edit = None;
                self.home_drag = None;
            } else if save {
                self.send(ClientMsg::SetHome(draft));
                self.home_edit = None;
                self.home_drag = None;
                self.toast(crate::i18n::t("Home page saved"), ToastKind::Ok);
            } else {
                self.home_edit = Some(draft);
            }
        }
    }

    /// The server's banner (whole, never cut), its name and the welcome line.
    fn home_hero(&mut self, ui: &mut egui::Ui, h: &HomeLayout, w: f32) {
        let Some(s) = self.sess.as_ref() else { return };
        let key = s.key.clone();
        let name = if h.title.trim().is_empty() {
            s.server_name.clone()
        } else {
            h.title.clone()
        };
        let sub = if h.subtitle.trim().is_empty() {
            s.settings.description.clone()
        } else {
            h.subtitle.clone()
        };
        let online = s.clients.len();
        let in_voice = s
            .clients
            .values()
            .filter(|c| c.channel_id != s.default_channel)
            .count();
        let time = ui.input(|i| i.time);
        let banner = self
            .dir
            .get(&key)
            .and_then(|e| e.banner.as_ref())
            .map(|b| (b.frame(time).id(), b.frame(time).size_vec2()));
        if let Some((tex, sz)) = banner {
            let bh = (w * sz.y / sz.x.max(1.0)).clamp(90.0, 280.0);
            let (r, _) = ui.allocate_exact_size(vec2(w, bh), Sense::hover());
            let scale = (r.width() / sz.x.max(1.0)).min(r.height() / sz.y.max(1.0));
            let img = Rect::from_center_size(r.center(), sz * scale);
            ui.painter().add(super::shell::textured(
                img,
                Rounding::same(14.0),
                tex,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            ));
            ui.add_space(12.0);
        }
        ui.label(RichText::new(name).size(28.0).strong().color(TEXT()));
        if !sub.trim().is_empty() {
            ui.label(RichText::new(sub).size(14.5).color(DIM()));
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let (d, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
            ui.painter().circle_filled(d.center(), 4.0, GREEN());
            ui.label(
                RichText::new(crate::tr!(
                    "{} online · {} in voice rooms",
                    online,
                    in_voice
                ))
                .size(12.5)
                .color(DIM()),
            );
        });
    }

    /// Sections of cards; in edit mode cards can be dragged, resized and hidden.
    fn home_sections(
        &mut self,
        ui: &mut egui::Ui,
        h: &mut HomeLayout,
        w: f32,
        editing: bool,
        acts: &mut Vec<Action>,
    ) {
        let Some(s) = self.sess.as_ref() else { return };
        let accent = self.pal.accent;
        let key = s.key.clone();
        let cols = ((w + GAP) / (240.0 + GAP)).floor().clamp(1.0, 4.0) as usize;
        let col_w = (w - GAP * (cols as f32 - 1.0)) / cols as f32;
        let my_room = s.my_channel();
        let my_room_name = s
            .channels
            .get(&my_room)
            .map(|c| c.shown().to_string())
            .unwrap_or_default();
        let in_my_room = s
            .clients
            .values()
            .filter(|c| c.channel_id == my_room)
            .count();

        // my voice room's chat, always first
        if !editing && my_room != 0 {
            let (r, resp) = ui.allocate_exact_size(vec2(w, 54.0), Sense::click());
            let hov = resp.hovered();
            ui.painter().rect_filled(
                r,
                Rounding::same(12.0),
                if hov { CARD_HI() } else { CARD() },
            );
            ui.painter().rect_stroke(
                r,
                Rounding::same(12.0),
                Stroke::new(1.0_f32, if hov { accent } else { LINE() }),
            );
            let ic = Rect::from_center_size(pos2(r.left() + 28.0, r.center().y), vec2(20.0, 20.0));
            icons::paint(ui.painter(), ic, Icon::Chat, accent);
            ui.painter().text(
                pos2(r.left() + 50.0, r.center().y - 8.0),
                egui::Align2::LEFT_CENTER,
                crate::tr!("Chat of {}", my_room_name),
                egui::FontId::proportional(14.5),
                TEXT(),
            );
            ui.painter().text(
                pos2(r.left() + 50.0, r.center().y + 10.0),
                egui::Align2::LEFT_CENTER,
                crate::tr!("The room you're in · {} here", in_my_room),
                egui::FontId::proportional(12.0),
                DIM(),
            );
            if resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                acts.push(Action::CloseView);
            }
            ui.add_space(18.0);
        }

        let dragging = self.home_drag;
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let released = ui.input(|i| i.pointer.any_released());
        let mut drop: Option<Drop> = None;
        let mut size_change: Option<(usize, usize)> = None;
        let mut hide: Option<(usize, usize)> = None;
        let mut sec_del: Option<usize> = None;
        let mut sec_up: Option<usize> = None;
        let nsec = h.sections.len();

        for si in 0..nsec {
            // section title
            if editing {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut h.sections[si].title)
                            .hint_text(crate::i18n::t("Section title (optional)"))
                            .desired_width(260.0)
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
                    if nsec > 1
                        && ui
                            .small_button(
                                RichText::new(crate::i18n::t("Remove section")).color(RED()),
                            )
                            .clicked()
                    {
                        sec_del = Some(si);
                    }
                });
                ui.add_space(6.0);
            } else if !h.sections[si].title.trim().is_empty() {
                ui.label(
                    RichText::new(h.sections[si].title.to_uppercase())
                        .size(12.0)
                        .strong()
                        .color(DIM()),
                );
                ui.add_space(6.0);
            }
            // cards, row by row
            let cards = h.sections[si].cards.clone();
            let start = ui.cursor().min;
            let (mut x, mut y, mut row_h) = (0usize, 0.0f32, 0.0f32);
            let mut bottom = start.y;
            for (ci, card) in cards.iter().enumerate() {
                let Some(ch) = s.channels.get(&card.channel) else {
                    continue;
                };
                let span = match card.size {
                    CardSize::Small => 1,
                    CardSize::Wide => 2.min(cols),
                    CardSize::Big => cols,
                };
                if x + span > cols {
                    x = 0;
                    y += row_h + GAP;
                    row_h = 0.0;
                }
                let ch_h = if card.size == CardSize::Big {
                    BIG_H
                } else {
                    CARD_H
                };
                let r = Rect::from_min_size(
                    pos2(start.x + x as f32 * (col_w + GAP), start.y + y),
                    vec2(col_w * span as f32 + GAP * (span as f32 - 1.0), ch_h),
                );
                x += span;
                row_h = row_h.max(ch_h);
                bottom = bottom.max(r.bottom());
                let sense = if editing {
                    Sense::click_and_drag()
                } else {
                    Sense::click()
                };
                let resp = ui.interact(r, ui.id().with(("home_card", card.channel)), sense);
                let hov = resp.hovered() && dragging.is_none();
                let unread = s.room_unread.get(&card.channel).copied().unwrap_or(0);
                let prev = s.previews.get(&card.channel).cloned().unwrap_or_default();
                let banner = ch
                    .banner
                    .as_ref()
                    .and_then(|b| self.dir.tex(ui.ctx(), &key, b));
                let p = ui.painter();
                let lifted = dragging == Some(card.channel);
                let fill = if hov { CARD_HI() } else { CARD() };
                p.rect_filled(
                    r,
                    Rounding::same(14.0),
                    if lifted {
                        fill.gamma_multiply(0.4)
                    } else {
                        fill
                    },
                );
                // the page's banner across the top of the card, whole
                let col = kind_color(ch.kind);
                let mut text_top = r.top() + 16.0;
                if let Some((tex, sz)) = banner {
                    let bw = r.width();
                    let bh = (bw * sz.y / sz.x.max(1.0)).clamp(24.0, r.height() * 0.45);
                    let strip = Rect::from_min_size(r.min, vec2(bw, bh));
                    let scale = (strip.width() / sz.x.max(1.0)).max(strip.height() / sz.y.max(1.0));
                    let uv = super::shell::cover_uv(sz, strip.size());
                    let _ = scale;
                    p.add(super::shell::textured(
                        strip,
                        Rounding {
                            nw: 14.0,
                            ne: 14.0,
                            sw: 0.0,
                            se: 0.0,
                        },
                        tex,
                        uv,
                    ));
                    text_top = strip.bottom() + 10.0;
                } else {
                    p.rect_filled(
                        Rect::from_min_size(r.min + vec2(16.0, 0.0), vec2(36.0, 3.0)),
                        Rounding::same(2.0),
                        col,
                    );
                }
                p.rect_stroke(
                    r,
                    Rounding::same(14.0),
                    Stroke::new(
                        if hov { 1.5_f32 } else { 1.0_f32 },
                        if hov { col } else { LINE() },
                    ),
                );
                // icon + name
                let ic = Rect::from_min_size(pos2(r.left() + 16.0, text_top), vec2(18.0, 18.0));
                icons::paint(p, ic, kind_icon(ch.kind), col);
                let name_size = if card.size == CardSize::Big {
                    19.0
                } else {
                    15.5
                };
                p.text(
                    pos2(ic.right() + 8.0, ic.center().y),
                    egui::Align2::LEFT_CENTER,
                    super::main_view::short(ch.shown(), 40),
                    egui::FontId::proportional(name_size),
                    TEXT(),
                );
                if unread > 0 && !editing {
                    super::main_view::new_badge_pub(
                        p,
                        pos2(r.right() - 12.0, ic.center().y),
                        unread,
                    );
                }
                // what's inside
                let max_chars = ((r.width() - 32.0) / 6.6) as usize;
                let line = if prev.line.is_empty() {
                    if ch.topic.is_empty() {
                        ch.description.lines().next().unwrap_or("").to_string()
                    } else {
                        ch.topic.clone()
                    }
                } else {
                    prev.line.clone()
                };
                if !line.is_empty() {
                    p.text(
                        pos2(r.left() + 16.0, ic.bottom() + 14.0),
                        egui::Align2::LEFT_CENTER,
                        super::main_view::short(&line, max_chars.max(10)),
                        egui::FontId::proportional(12.5),
                        DIM(),
                    );
                }
                let foot = format!(
                    "{}{}",
                    count_label(ch.kind, prev.count),
                    if prev.ts > 0 {
                        format!("  ·  {}", ago(prev.ts))
                    } else {
                        String::new()
                    }
                );
                p.text(
                    pos2(r.left() + 16.0, r.bottom() - 16.0),
                    egui::Align2::LEFT_CENTER,
                    foot,
                    egui::FontId::proportional(11.5),
                    FAINT(),
                );
                if editing {
                    // size and hide buttons in the corner
                    let sz_r = Rect::from_min_size(
                        pos2(r.right() - 64.0, r.bottom() - 30.0),
                        vec2(26.0, 22.0),
                    );
                    let hd_r = Rect::from_min_size(
                        pos2(r.right() - 34.0, r.bottom() - 30.0),
                        vec2(26.0, 22.0),
                    );
                    let tip = match card.size {
                        CardSize::Small => crate::i18n::t("Small card: click for wide"),
                        CardSize::Wide => crate::i18n::t("Wide card: click for big"),
                        CardSize::Big => crate::i18n::t("Big card: click for small"),
                    };
                    if mini_button(ui, sz_r, Icon::Fullscreen, ("home_sz", card.channel))
                        .on_hover_text(tip)
                        .clicked()
                    {
                        size_change = Some((si, ci));
                    }
                    if mini_button(ui, hd_r, Icon::EyeOff, ("home_hide", card.channel))
                        .on_hover_text(crate::i18n::t("Hide from the home page"))
                        .clicked()
                    {
                        hide = Some((si, ci));
                    }
                    let grip = Rect::from_min_size(
                        pos2(r.right() - 26.0, r.top() + 8.0),
                        vec2(16.0, 16.0),
                    );
                    icons::paint(ui.painter(), grip, Icon::Grip, FAINT());
                    if resp.drag_started() {
                        self.home_drag = Some(card.channel);
                    }
                    if dragging.is_some() && dragging != Some(card.channel) {
                        if let Some(pt) = pointer {
                            if r.contains(pt) {
                                let left = pt.x < r.center().x;
                                let at = if left { ci } else { ci + 1 };
                                let x0 = if left {
                                    r.left() - GAP / 2.0
                                } else {
                                    r.right() + GAP / 2.0
                                };
                                ui.painter()
                                    .vline(x0, r.y_range(), Stroke::new(3.0_f32, accent));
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
                } else if resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    acts.push(Action::ViewRoom(card.channel));
                }
            }
            // room for the cards, then a drop zone at the end of the section
            let used = (bottom - start.y).max(0.0);
            ui.allocate_space(vec2(w, used));
            if editing {
                let (zone, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
                let over = dragging.is_some() && pointer.map(|p| zone.contains(p)).unwrap_or(false);
                ui.painter().rect_stroke(
                    zone,
                    Rounding::same(10.0),
                    Stroke::new(1.0_f32, if over { accent } else { LINE() }),
                );
                ui.painter().text(
                    zone.center(),
                    egui::Align2::CENTER_CENTER,
                    crate::i18n::t("Drop a card here"),
                    egui::FontId::proportional(11.5),
                    FAINT(),
                );
                if over && released {
                    drop = Some(Drop::End(si));
                }
            }
            ui.add_space(22.0);
        }

        // what was dragged where
        if let (Some(ch), Some(d)) = (dragging, drop) {
            let mut moved = None;
            let mut from = (usize::MAX, usize::MAX);
            for (si, sec) in h.sections.iter().enumerate() {
                if let Some(ci) = sec.cards.iter().position(|c| c.channel == ch) {
                    from = (si, ci);
                }
            }
            if from.0 != usize::MAX {
                moved = Some(h.sections[from.0].cards.remove(from.1));
            }
            if let Some(card) = moved {
                match d {
                    Drop::Before(si, mut ci) => {
                        if from.0 == si && from.1 < ci {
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
            // the card follows the pointer
            if let Some(c) = s.channels.get(&ch) {
                let g = Rect::from_min_size(pt + vec2(10.0, 10.0), vec2(180.0, 34.0));
                let p = ui.ctx().layer_painter(egui::LayerId::new(
                    egui::Order::Tooltip,
                    egui::Id::new("home_drag"),
                ));
                p.rect_filled(g, Rounding::same(10.0), CARD_HI());
                p.rect_stroke(g, Rounding::same(10.0), Stroke::new(1.0_f32, accent));
                p.text(
                    g.left_center() + vec2(12.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    super::main_view::short(c.shown(), 22),
                    egui::FontId::proportional(13.0),
                    TEXT(),
                );
            }
        }
        if let Some((si, ci)) = size_change {
            let c = &mut h.sections[si].cards[ci];
            c.size = match c.size {
                CardSize::Small => CardSize::Wide,
                CardSize::Wide => CardSize::Big,
                CardSize::Big => CardSize::Small,
            };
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
            ui.horizontal(|ui| {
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
            });
            // hidden pages: bring them back
            let hidden: Vec<u32> = h
                .hidden
                .iter()
                .copied()
                .filter(|id| s.channels.contains_key(id))
                .collect();
            if !hidden.is_empty() {
                ui.add_space(12.0);
                ui.label(
                    RichText::new(crate::i18n::t("Hidden from the home page"))
                        .size(12.0)
                        .color(DIM()),
                );
                ui.horizontal_wrapped(|ui| {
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
                });
            }
        }
    }

    /// Title, welcome line and background, with Save and Cancel.
    fn home_editor_bar(
        &mut self,
        ui: &mut egui::Ui,
        h: &mut HomeLayout,
        save: &mut bool,
        cancel: &mut bool,
    ) {
        let accent = self.pal.accent;
        egui::Frame::none()
            .fill(CARD())
            .stroke(Stroke::new(1.0_f32, accent))
            .rounding(Rounding::same(12.0))
            .inner_margin(egui::Margin::same(14.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    icons::icon(ui, Icon::Pencil, 15.0, accent);
                    ui.label(
                        RichText::new(crate::i18n::t("Arranging the home page"))
                            .strong()
                            .color(TEXT()),
                    );
                    ui.label(
                        RichText::new(crate::i18n::t(
                            "Drag the cards, change their size, group them in sections.",
                        ))
                        .size(12.0)
                        .color(DIM()),
                    );
                });
                ui.add_space(8.0);
                ui.columns(2, |c| {
                    super::shell::label(
                        &mut c[0],
                        crate::i18n::t("TITLE (empty = the server's name)"),
                    );
                    c[0].add(
                        egui::TextEdit::singleline(&mut h.title)
                            .char_limit(80)
                            .desired_width(f32::INFINITY),
                    );
                    super::shell::label(
                        &mut c[0],
                        crate::i18n::t("WELCOME LINE (empty = the description)"),
                    );
                    c[0].add(
                        egui::TextEdit::singleline(&mut h.subtitle)
                            .char_limit(200)
                            .desired_width(f32::INFINITY),
                    );
                    super::shell::label(&mut c[1], crate::i18n::t("BACKGROUND PICTURE"));
                    let mut bg = h.background.clone();
                    self.image_field(
                        &mut c[1],
                        AssetPurpose::ServerBanner,
                        &mut bg,
                        vec2(160.0, 70.0),
                        crate::i18n::t("No picture"),
                    );
                    h.background = bg;
                    super::shell::label(&mut c[1], crate::i18n::t("OR A COLOUR"));
                    c[1].horizontal(|ui| {
                        let mut on = h.color.is_some();
                        theme::toggle(ui, &mut on, accent);
                        let mut rgb = h.color.unwrap_or([255, 122, 0]);
                        if on {
                            egui::color_picker::color_edit_button_srgb(ui, &mut rgb);
                            h.color = Some(rgb);
                        } else {
                            h.color = None;
                        }
                    });
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let b = egui::Button::new(
                        RichText::new(crate::i18n::t("Save")).color(Color32::WHITE),
                    )
                    .fill(accent)
                    .min_size(vec2(110.0, 30.0));
                    if ui.add(b).clicked() {
                        *save = true;
                    }
                    if ui
                        .add(egui::Button::new(crate::i18n::t("Cancel")).min_size(vec2(90.0, 30.0)))
                        .clicked()
                    {
                        *cancel = true;
                    }
                });
            });
    }
}
