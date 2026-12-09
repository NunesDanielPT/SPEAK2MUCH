//! The little formatting language of chat, announcements and forum posts.
//!
//! Blocks (one per line):
//!   `# Title`, `## Subtitle`, `### Small title`, `- item`, `1. item`, `> quote`,
//!   `---` (divider), three backticks (code block), `[[#12|Join the room]]` (room card
//!   with a button), `[[https://… | Open]]` (link button).
//! Inline:
//!   `**bold**`, `*italic*`, `__underline__`, `~~strike~~`, `` `code` ``, `||spoiler||`,
//!   `[text](https://…)`, `[text](#12)`, `<#12>` (room chip), `#room-name`, `@name`, bare links.
#![allow(deprecated)]

use super::app::*;
use super::icons::{self, Icon};
use super::main_view::{kind_icon, short};
use super::theme::*;
use eframe::egui::{
    self, vec2, Align, Color32, FontFamily, FontId, Layout, RichText, Rounding, Sense, Stroke,
};
use s2m_proto::*;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct St {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub under: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Span {
    Text(String, St),
    Code(String),
    Link {
        label: String,
        url: String,
    },
    /// room by id, with an optional label
    Room(u32, Option<String>),
    /// room by name (`#general`)
    RoomName(String),
    Mention(String),
    Spoiler(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(u8, Vec<Span>),
    Para(Vec<Span>),
    Bullet(Vec<Span>),
    Numbered(String, Vec<Span>),
    Quote(Vec<Span>),
    Divider,
    Code(String),
    RoomButton(u32, String),
    LinkButton(String, String),
    Blank,
}

fn is_word_start(prev: Option<char>) -> bool {
    prev.map(|c| c.is_whitespace() || "([{\"'".contains(c))
        .unwrap_or(true)
}

/// Parses the inline part of a line.
pub fn inline(s: &str) -> Vec<Span> {
    let mut out = vec![];
    let mut buf = String::new();
    let mut st = St::default();
    let flush = |buf: &mut String, out: &mut Vec<Span>, st: St| {
        if !buf.is_empty() {
            out.push(Span::Text(std::mem::take(buf), st));
        }
    };
    let mut i = 0;
    let b = s.as_bytes();
    let mut prev: Option<char> = None;
    while i < s.len() {
        let rest = &s[i..];
        let c = rest.chars().next().unwrap();
        // escapes
        if c == '\\' && rest.len() > 1 {
            let n = rest[1..].chars().next().unwrap();
            buf.push(n);
            i += 1 + n.len_utf8();
            prev = Some(n);
            continue;
        }
        let toggle = |tok: &str| rest.starts_with(tok);
        if toggle("**") {
            flush(&mut buf, &mut out, st);
            st.bold = !st.bold;
            i += 2;
            continue;
        }
        if toggle("__") {
            flush(&mut buf, &mut out, st);
            st.under = !st.under;
            i += 2;
            continue;
        }
        if toggle("~~") {
            flush(&mut buf, &mut out, st);
            st.strike = !st.strike;
            i += 2;
            continue;
        }
        if toggle("||") {
            if let Some(end) = rest[2..].find("||") {
                flush(&mut buf, &mut out, st);
                out.push(Span::Spoiler(rest[2..2 + end].to_string()));
                i += 4 + end;
                prev = Some('|');
                continue;
            }
        }
        if c == '`' {
            if let Some(end) = rest[1..].find('`') {
                flush(&mut buf, &mut out, st);
                out.push(Span::Code(rest[1..1 + end].to_string()));
                i += 2 + end;
                prev = Some('`');
                continue;
            }
        }
        if c == '*' {
            // an italic mark must touch a word: "a * b" stays a star
            let next = rest[1..].chars().next();
            let opening = !st.italic && next.map(|n| !n.is_whitespace()).unwrap_or(false);
            let closing = st.italic && prev.map(|p| !p.is_whitespace()).unwrap_or(false);
            if opening || closing {
                flush(&mut buf, &mut out, st);
                st.italic = !st.italic;
                i += 1;
                continue;
            }
        }
        if rest.starts_with("<#") {
            if let Some(end) = rest.find('>') {
                if let Ok(id) = rest[2..end].parse::<u32>() {
                    flush(&mut buf, &mut out, st);
                    out.push(Span::Room(id, None));
                    i += end + 1;
                    prev = Some('>');
                    continue;
                }
            }
        }
        if c == '[' {
            if let Some(mid) = rest.find("](") {
                if let Some(close) = rest[mid + 2..].find(')') {
                    let label = &rest[1..mid];
                    let url = rest[mid + 2..mid + 2 + close].trim();
                    let room = url
                        .strip_prefix("#")
                        .or_else(|| url.strip_prefix("<#").and_then(|u| u.strip_suffix('>')))
                        .and_then(|n| n.parse::<u32>().ok());
                    if !label.contains('\n')
                        && (room.is_some()
                            || url.starts_with("https://")
                            || url.starts_with("http://"))
                    {
                        flush(&mut buf, &mut out, st);
                        out.push(match room {
                            Some(id) => Span::Room(id, Some(label.to_string())),
                            None => Span::Link {
                                label: label.to_string(),
                                url: url.to_string(),
                            },
                        });
                        i += mid + 3 + close;
                        prev = Some(')');
                        continue;
                    }
                }
            }
        }
        if is_word_start(prev)
            && (rest.starts_with("https://")
                || rest.starts_with("http://")
                || rest.starts_with("speak2much://"))
        {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let mut url = &rest[..end];
            // a full stop or comma after a link belongs to the sentence
            while url.ends_with(['.', ',', ')', '!', '?', ';', ':']) {
                url = &url[..url.len() - 1];
            }
            flush(&mut buf, &mut out, st);
            out.push(Span::Link {
                label: url.to_string(),
                url: url.to_string(),
            });
            i += url.len();
            prev = url.chars().last();
            continue;
        }
        if (c == '#' || c == '@') && is_word_start(prev) {
            let word: String = rest[1..]
                .chars()
                .take_while(|ch| ch.is_alphanumeric() || *ch == '-' || *ch == '_')
                .collect();
            if !word.is_empty()
                && !(c == '#'
                    && word.chars().all(|ch| ch.is_ascii_digit())
                    && b.get(i + 1 + word.len()) == Some(&b'>'))
            {
                flush(&mut buf, &mut out, st);
                out.push(if c == '#' {
                    Span::RoomName(word.clone())
                } else {
                    Span::Mention(word.clone())
                });
                i += 1 + word.len();
                prev = word.chars().last();
                continue;
            }
        }
        buf.push(c);
        i += c.len_utf8();
        prev = Some(c);
    }
    flush(&mut buf, &mut out, st);
    out
}

/// Parses a whole text into blocks.
pub fn parse(text: &str) -> Vec<Block> {
    let mut out = vec![];
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        let l = line.trim_end();
        let t = l.trim_start();
        if t.starts_with("```") {
            let mut code = vec![];
            for nl in lines.by_ref() {
                if nl.trim_start().starts_with("```") {
                    break;
                }
                code.push(nl);
            }
            out.push(Block::Code(code.join("\n")));
        } else if let Some(h) = t.strip_prefix("### ") {
            out.push(Block::Heading(3, inline(h)));
        } else if let Some(h) = t.strip_prefix("## ") {
            out.push(Block::Heading(2, inline(h)));
        } else if let Some(h) = t.strip_prefix("# ") {
            out.push(Block::Heading(1, inline(h)));
        } else if let Some(x) = t
            .strip_prefix("- ")
            .or_else(|| t.strip_prefix("* "))
            .or_else(|| t.strip_prefix("• "))
        {
            out.push(Block::Bullet(inline(x)));
        } else if let Some(x) = t.strip_prefix("> ").or_else(|| (t == ">").then_some("")) {
            out.push(Block::Quote(inline(x)));
        } else if t == "---" || t == "***" || t == "___" {
            out.push(Block::Divider);
        } else if t.starts_with("[[") && t.ends_with("]]") {
            let inner = &t[2..t.len() - 2];
            let (target, label) = inner
                .split_once('|')
                .map(|(a, b)| (a.trim(), b.trim()))
                .unwrap_or((inner.trim(), ""));
            let room = target
                .strip_prefix('#')
                .or_else(|| target.strip_prefix("<#").and_then(|x| x.strip_suffix('>')))
                .and_then(|n| n.parse::<u32>().ok());
            match room {
                Some(id) => out.push(Block::RoomButton(id, label.to_string())),
                None if target.starts_with("https://") || target.starts_with("http://") => out
                    .push(Block::LinkButton(
                        target.to_string(),
                        if label.is_empty() {
                            target.to_string()
                        } else {
                            label.to_string()
                        },
                    )),
                None => out.push(Block::Para(inline(t))),
            }
        } else if let Some((num, rest)) = numbered(t) {
            out.push(Block::Numbered(num, inline(rest)));
        } else if t.is_empty() {
            out.push(Block::Blank);
        } else {
            out.push(Block::Para(inline(t)));
        }
    }
    out
}

fn numbered(t: &str) -> Option<(String, &str)> {
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() || digits.len() > 3 {
        return None;
    }
    t[digits.len()..].strip_prefix(". ").map(|r| (digits, r))
}

/// Text without the formatting marks, for previews in lists.
#[allow(dead_code)]
pub fn plain(text: &str) -> String {
    plain_with(text, &|_| None)
}

/// Like `plain`, with room names filled in by `room`.
pub fn plain_with(text: &str, room: &dyn Fn(u32) -> Option<String>) -> String {
    let mut out = String::new();
    for b in parse(text) {
        let spans = match b {
            Block::Heading(_, s)
            | Block::Para(s)
            | Block::Bullet(s)
            | Block::Numbered(_, s)
            | Block::Quote(s) => s,
            Block::RoomButton(_, l) | Block::LinkButton(_, l) => vec![Span::Text(l, St::default())],
            Block::Code(c) => vec![Span::Text(c, St::default())],
            _ => continue,
        };
        for s in spans {
            match s {
                Span::Text(t, _) | Span::Code(t) | Span::Mention(t) => out.push_str(&t),
                Span::Link { label, .. } => out.push_str(&label),
                Span::Room(id, l) => out.push_str(
                    &l.or_else(|| room(id).map(|n| format!("#{n}")))
                        .unwrap_or_else(|| "#room".into()),
                ),
                Span::RoomName(n) => {
                    out.push('#');
                    out.push_str(&n);
                }
                Span::Spoiler(_) => out.push_str("▒▒▒"),
            }
        }
        out.push(' ');
    }
    out.trim().to_string()
}

/// Fonts: a real bold face when the system has one (see theme::install_system_font).
pub fn bold_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

impl App {
    /// Resolves a room by name, for `#general`.
    fn room_by_name(&self, name: &str) -> Option<u32> {
        let s = self.sess.as_ref()?;
        s.channels
            .values()
            .filter(|c| spacer_kind(&c.name).is_none())
            .find(|c| {
                c.name.eq_ignore_ascii_case(name)
                    || c.name.replace(' ', "-").eq_ignore_ascii_case(name)
            })
            .map(|c| c.id)
    }

    /// Draws formatted text. `strict_rooms`: unknown `#names` become "No access" chips
    /// (announcements), otherwise they stay plain text.
    pub fn markup(
        &mut self,
        ui: &mut egui::Ui,
        text: &str,
        size: f32,
        strict_rooms: bool,
        acts: &mut Vec<Action>,
    ) {
        let blocks = parse(text);
        ui.spacing_mut().item_spacing.y = 3.0;
        for (bi, b) in blocks.iter().enumerate() {
            match b {
                Block::Heading(level, spans) => {
                    if bi > 0 {
                        ui.add_space(if *level == 1 { 6.0 } else { 3.0 });
                    }
                    let (sz, col) = match level {
                        1 => (size + 7.0, TEXT()),
                        2 => (size + 3.5, TEXT()),
                        _ => (size + 1.0, DIM()),
                    };
                    let spans: Vec<Span> = spans
                        .iter()
                        .map(|s| match s {
                            Span::Text(t, st) => Span::Text(t.clone(), St { bold: true, ..*st }),
                            o => o.clone(),
                        })
                        .collect();
                    self.spans(ui, &spans, sz, col, strict_rooms, acts, bi);
                }
                Block::Para(spans) => self.spans(ui, spans, size, TEXT(), strict_rooms, acts, bi),
                Block::Bullet(spans) | Block::Numbered(_, spans) => {
                    let mark = match b {
                        Block::Numbered(n, _) => format!("{n}."),
                        _ => "•".into(),
                    };
                    ui.horizontal_top(|ui| {
                        ui.add_space(6.0);
                        ui.add_sized(
                            vec2(14.0, size + 4.0),
                            egui::Label::new(RichText::new(mark).size(size).color(DIM())),
                        );
                        ui.vertical(|ui| {
                            self.spans(ui, spans, size, TEXT(), strict_rooms, acts, bi)
                        });
                    });
                }
                Block::Quote(spans) => {
                    let r = ui
                        .horizontal(|ui| {
                            ui.add_space(12.0);
                            ui.vertical(|ui| {
                                self.spans(ui, spans, size, DIM(), strict_rooms, acts, bi)
                            });
                        })
                        .response
                        .rect;
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(r.min + vec2(2.0, 0.0), vec2(3.0, r.height())),
                        Rounding::same(1.5),
                        LINE(),
                    );
                }
                Block::Divider => {
                    ui.add_space(4.0);
                    let (r, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 2.0), Sense::hover());
                    ui.painter()
                        .hline(r.x_range(), r.center().y, Stroke::new(1.0_f32, LINE()));
                    ui.add_space(4.0);
                }
                Block::Code(code) => {
                    egui::Frame::none()
                        .fill(CARD_HI())
                        .rounding(Rounding::same(4.0))
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(code)
                                        .monospace()
                                        .size(size - 1.0)
                                        .color(TEXT()),
                                )
                                .wrap(),
                            );
                        });
                }
                Block::RoomButton(id, label) => self.room_card(ui, *id, label, size, acts),
                Block::LinkButton(url, label) => {
                    let b = egui::Button::new(
                        RichText::new(format!("{label}  ↗"))
                            .size(size)
                            .color(Color32::WHITE),
                    )
                    .fill(ACCENT())
                    .min_size(vec2(140.0, 32.0));
                    if ui.add(b).on_hover_text(url).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                    }
                }
                Block::Blank => ui.add_space(size * 0.45),
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn spans(
        &mut self,
        ui: &mut egui::Ui,
        spans: &[Span],
        size: f32,
        col: Color32,
        strict_rooms: bool,
        acts: &mut Vec<Action>,
        line: usize,
    ) {
        let me = self
            .sess
            .as_ref()
            .and_then(|s| s.me().map(|c| c.nickname.to_lowercase()))
            .unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
            for (si, sp) in spans.iter().enumerate() {
                match sp {
                    Span::Text(t, st) => {
                        for w in t.split_inclusive(' ') {
                            let mut rt = RichText::new(w).color(col);
                            rt = if st.bold {
                                rt.font(bold_font(size)).color(if col == DIM() {
                                    col
                                } else {
                                    TEXT()
                                })
                            } else {
                                rt.size(size)
                            };
                            if st.italic {
                                rt = rt.italics();
                            }
                            if st.strike {
                                rt = rt.strikethrough();
                            }
                            if st.under {
                                rt = rt.underline();
                            }
                            ui.label(rt);
                        }
                    }
                    Span::Code(c) => {
                        egui::Frame::none()
                            .fill(CARD_HI())
                            .rounding(Rounding::same(3.0))
                            .inner_margin(egui::Margin::symmetric(4.0, 0.0))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(c).monospace().size(size - 1.0).color(TEXT()),
                                );
                            });
                    }
                    Span::Link { label, url } if url.starts_with("speak2much://") => {
                        // an invite: join here, don't hand it to the browser
                        let r = ui
                            .add(
                                egui::Label::new(
                                    RichText::new(short(label, 60))
                                        .size(size)
                                        .color(ACCENT())
                                        .underline(),
                                )
                                .sense(Sense::click()),
                            )
                            .on_hover_text(crate::i18n::t("Invite link: click to join"))
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if r.clicked() {
                            acts.push(Action::Invite(url.clone()));
                        }
                    }
                    Span::Link { label, url } => {
                        ui.hyperlink_to(
                            RichText::new(short(label, 70)).size(size).color(ACCENT()),
                            url,
                        )
                        .on_hover_text(url);
                    }
                    Span::Room(id, label) => {
                        self.room_chip(ui, Some(*id), label.as_deref(), "", size, acts)
                    }
                    Span::RoomName(n) => match self.room_by_name(n) {
                        Some(id) => self.room_chip(ui, Some(id), None, n, size, acts),
                        None if strict_rooms => self.room_chip(ui, None, None, n, size, acts),
                        None => {
                            ui.label(RichText::new(format!("#{n}")).size(size).color(col));
                        }
                    },
                    Span::Mention(n) => {
                        let mine = n.to_lowercase() == me;
                        egui::Frame::none()
                            .fill(if mine {
                                AMBER().linear_multiply(0.22)
                            } else {
                                ACCENT_BG()
                            })
                            .rounding(Rounding::same(3.0))
                            .inner_margin(egui::Margin::symmetric(3.0, 0.0))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("@{n}")).size(size).color(if mine {
                                            AMBER()
                                        } else {
                                            ACCENT()
                                        }),
                                    )
                                    .extend(),
                                );
                            });
                    }
                    Span::Spoiler(t) => {
                        let id = ui.id().with(("spoiler", line, si, t));
                        let open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
                        let resp = egui::Frame::none()
                            .fill(if open { CARD_HI() } else { DIM() })
                            .rounding(Rounding::same(3.0))
                            .inner_margin(egui::Margin::symmetric(3.0, 0.0))
                            .show(ui, |ui| {
                                ui.label(RichText::new(t).size(size).color(if open {
                                    TEXT()
                                } else {
                                    Color32::TRANSPARENT
                                }));
                            })
                            .response
                            .interact(Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(if open {
                                ""
                            } else {
                                crate::i18n::t("Spoiler: click to show")
                            });
                        if resp.clicked() {
                            ui.data_mut(|d| d.insert_temp(id, !open));
                        }
                    }
                }
            }
        });
    }

    /// `# name` chip: opens text rooms, joins voice rooms; "No access" when hidden.
    fn room_chip(
        &mut self,
        ui: &mut egui::Ui,
        id: Option<u32>,
        label: Option<&str>,
        fallback: &str,
        size: f32,
        acts: &mut Vec<Action>,
    ) {
        let ch = id.and_then(|i| self.sess.as_ref().and_then(|s| s.channels.get(&i).cloned()));
        let Some(ch) = ch else {
            egui::Frame::none()
                .fill(CARD_HI())
                .rounding(Rounding::same(3.0))
                .inner_margin(egui::Margin::symmetric(4.0, 0.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        icons::icon(ui, Icon::Lock, size - 3.0, DIM());
                        let n = if fallback.is_empty() {
                            crate::i18n::t("room").to_string()
                        } else {
                            fallback.to_string()
                        };
                        ui.label(
                            RichText::new(format!("{n} · {}", crate::i18n::t("No access")))
                                .size(size - 1.0)
                                .color(DIM()),
                        );
                    });
                });
            return;
        };
        let text = label
            .map(|l| l.to_string())
            .unwrap_or_else(|| ch.shown().to_string());
        // rules gate: the room exists but is locked until the rules are accepted
        if !self
            .sess
            .as_ref()
            .map(|s| s.gate_open(ch.id))
            .unwrap_or(true)
        {
            let resp = egui::Frame::none()
                .fill(CARD_HI())
                .rounding(Rounding::same(3.0))
                .inner_margin(egui::Margin::symmetric(4.0, 0.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        icons::icon(ui, Icon::Lock, size - 3.0, DIM());
                        ui.label(RichText::new(text).size(size).color(DIM()));
                    });
                })
                .response
                .interact(Sense::click())
                .on_hover_text(crate::i18n::t("Accept the rules to see this room"));
            if resp.clicked() {
                acts.push(Action::GateLocked);
            }
            return;
        }
        let resp = egui::Frame::none()
            .fill(ACCENT_BG())
            .rounding(Rounding::same(3.0))
            .inner_margin(egui::Margin::symmetric(4.0, 0.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    icons::icon(ui, kind_icon(ch.kind), size - 2.0, ACCENT());
                    ui.label(RichText::new(text).size(size).color(ACCENT()));
                });
            })
            .response
            .interact(Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(if ch.kind == RoomKind::Voice {
                crate::i18n::t("Click to join this room")
            } else {
                crate::i18n::t("Click to open this room")
            });
        if resp.clicked() {
            acts.push(if ch.kind == RoomKind::Voice {
                Action::Join(ch.id)
            } else {
                Action::ViewRoom(ch.id)
            });
        }
    }

    /// `[[#id|Label]]`: a card with the room's banner, who is there and a button.
    fn room_card(
        &mut self,
        ui: &mut egui::Ui,
        id: u32,
        label: &str,
        size: f32,
        acts: &mut Vec<Action>,
    ) {
        let Some(s) = self.sess.as_ref() else { return };
        let Some(ch) = s.channels.get(&id).cloned() else {
            self.room_chip(ui, None, None, label, size, acts);
            return;
        };
        if !s.gate_open(id) {
            self.room_chip(ui, Some(id), None, "", size + 1.0, acts);
            return;
        }
        let inside = s.clients.values().filter(|c| c.channel_id == id).count();
        let here = s.my_channel() == id;
        let key = s.key.clone();
        let w = ui.available_width().min(460.0);
        egui::Frame::none()
            .fill(CARD_HI())
            .stroke(Stroke::new(1.0_f32, LINE()))
            .rounding(Rounding::same(6.0))
            .show(ui, |ui| {
                ui.set_width(w);
                if let Some(h) = &ch.banner {
                    if let Some((t, sz)) = self.dir.tex(ui.ctx(), &key, h) {
                        let (r, _) = ui.allocate_exact_size(vec2(w, 70.0), Sense::hover());
                        ui.painter().add(super::shell::textured(
                            r,
                            Rounding {
                                nw: 6.0,
                                ne: 6.0,
                                sw: 0.0,
                                se: 0.0,
                            },
                            t,
                            super::shell::cover_uv(sz, r.size()),
                        ));
                    }
                }
                egui::Frame::none()
                    .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            icons::icon(ui, kind_icon(ch.kind), 16.0, ACCENT());
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.label(
                                    RichText::new(ch.shown())
                                        .font(bold_font(size + 1.0))
                                        .color(TEXT()),
                                );
                                let sub = match ch.kind {
                                    RoomKind::Voice => crate::tr!("{} in voice", inside),
                                    RoomKind::Text => crate::i18n::t("Text room").to_string(),
                                    RoomKind::Info => crate::i18n::t("Announcements").to_string(),
                                    RoomKind::Forum => crate::i18n::t("Forum").to_string(),
                                    RoomKind::Files => crate::i18n::t("Files").to_string(),
                                };
                                ui.label(RichText::new(sub).size(11.5).color(DIM()));
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let text = if !label.is_empty() {
                                    label.to_string()
                                } else if ch.kind == RoomKind::Voice {
                                    crate::i18n::t("Join").to_string()
                                } else {
                                    crate::i18n::t("Open").to_string()
                                };
                                let enabled = !(here && ch.kind == RoomKind::Voice);
                                let b = egui::Button::new(
                                    RichText::new(if enabled {
                                        text
                                    } else {
                                        crate::i18n::t("You are here").to_string()
                                    })
                                    .color(Color32::WHITE),
                                )
                                .fill(if ch.kind == RoomKind::Voice {
                                    GREEN()
                                } else {
                                    ACCENT()
                                })
                                .min_size(vec2(90.0, 30.0));
                                if ui.add_enabled(enabled, b).clicked() {
                                    acts.push(if ch.kind == RoomKind::Voice {
                                        Action::Join(id)
                                    } else {
                                        Action::ViewRoom(id)
                                    });
                                }
                            });
                        });
                    });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_styles() {
        let v = inline("a **b** *c* ~~d~~ `e` ||f|| <#7> [go](#8) [x](https://x.y) @Ana #general");
        assert!(v.contains(&Span::Text(
            "b".into(),
            St {
                bold: true,
                ..Default::default()
            }
        )));
        assert!(v.contains(&Span::Text(
            "c".into(),
            St {
                italic: true,
                ..Default::default()
            }
        )));
        assert!(v.contains(&Span::Text(
            "d".into(),
            St {
                strike: true,
                ..Default::default()
            }
        )));
        assert!(v.contains(&Span::Code("e".into())));
        assert!(v.contains(&Span::Spoiler("f".into())));
        assert!(v.contains(&Span::Room(7, None)));
        assert!(v.contains(&Span::Room(8, Some("go".into()))));
        assert!(v.contains(&Span::Link {
            label: "x".into(),
            url: "https://x.y".into()
        }));
        assert!(v.contains(&Span::Mention("Ana".into())));
        assert!(v.contains(&Span::RoomName("general".into())));
    }

    #[test]
    fn stars_and_links() {
        assert_eq!(
            inline("2 * 3"),
            vec![Span::Text("2 * 3".into(), St::default())]
        );
        let v = inline("see https://a.b/c.");
        assert_eq!(
            v[1],
            Span::Link {
                label: "https://a.b/c".into(),
                url: "https://a.b/c".into()
            }
        );
    }

    #[test]
    fn blocks() {
        let b =
            parse("# T\n- a\n2. b\n> q\n---\n[[#3|Join us]]\n[[https://x.y|Site]]\n```\ncode\n```");
        assert!(matches!(b[0], Block::Heading(1, _)));
        assert!(matches!(b[1], Block::Bullet(_)));
        assert!(matches!(&b[2], Block::Numbered(n, _) if n == "2"));
        assert!(matches!(b[3], Block::Quote(_)));
        assert_eq!(b[4], Block::Divider);
        assert_eq!(b[5], Block::RoomButton(3, "Join us".into()));
        assert_eq!(b[6], Block::LinkButton("https://x.y".into(), "Site".into()));
        assert_eq!(b[7], Block::Code("code".into()));
        assert_eq!(plain("# Hi **there**\n- one"), "Hi there one");
    }
}
