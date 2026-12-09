//! The post editor: announcements and forum posts. A formatting bar, live
//! preview, pictures, colour, tags, pin and notify.
#![allow(deprecated)]

use super::app::*;
use super::icons::{self, Icon};
use super::markup::bold_font;
use super::room_settings::swatches;
use super::shell::{self, footer, heading, label};
use super::theme::*;
use eframe::egui::{
    self, pos2, text::CCursor, text::CCursorRange, vec2, Color32, Rect, RichText, Rounding, Sense,
    Stroke,
};
use s2m_proto::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DraftKind {
    Announcement,
    ForumPost,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DraftTab {
    Write,
    Look,
    Publish,
}

pub struct Draft {
    pub kind: DraftKind,
    pub channel: u32,
    /// message or post being changed
    pub edit: Option<u64>,
    pub title: String,
    pub text: String,
    pub image: Option<String>,
    pub images: Vec<String>,
    pub color: Option<[u8; 3]>,
    pub tags: Vec<u32>,
    pub pin: bool,
    pub was_pinned: bool,
    pub notify: bool,
    pub tab: DraftTab,
    /// which picture slot is waiting for an upload: true = cover
    pub cover_pending: bool,
    pub confirm_close: bool,
}

impl Draft {
    pub fn new(kind: DraftKind, channel: u32) -> Self {
        Self {
            kind,
            channel,
            edit: None,
            title: String::new(),
            text: String::new(),
            image: None,
            images: vec![],
            color: None,
            tags: vec![],
            pin: false,
            was_pinned: false,
            notify: false,
            tab: DraftTab::Write,
            cover_pending: true,
            confirm_close: false,
        }
    }

    pub fn from_message(channel: u32, m: &ChatMessage) -> Self {
        Self {
            edit: Some(m.id),
            title: m.title.clone(),
            text: m.text.clone(),
            image: m.image.clone(),
            images: m.images.clone(),
            color: m.color,
            pin: m.pinned,
            was_pinned: m.pinned,
            ..Self::new(DraftKind::Announcement, channel)
        }
    }

    pub fn from_post(channel: u32, p: &ForumPost) -> Self {
        Self {
            edit: Some(p.id),
            title: p.title.clone(),
            text: p.text.clone(),
            image: p.image.clone(),
            images: p.images.clone(),
            color: p.color,
            tags: p.tags.clone(),
            pin: p.pinned,
            was_pinned: p.pinned,
            ..Self::new(DraftKind::ForumPost, channel)
        }
    }

    fn empty(&self) -> bool {
        self.title.trim().is_empty()
            && self.text.trim().is_empty()
            && self.image.is_none()
            && self.images.is_empty()
    }

    /// The messages that publish (or save) this draft.
    fn messages(&self) -> Vec<ClientMsg> {
        let mut out = vec![];
        let ch = self.channel;
        match (self.kind, self.edit) {
            (DraftKind::Announcement, None) => out.push(ClientMsg::Announce {
                channel: ch,
                title: self.title.trim().into(),
                text: self.text.trim_end().into(),
                image: self.image.clone(),
                images: self.images.clone(),
                color: self.color,
                pin: self.pin,
                notify: self.notify,
            }),
            (DraftKind::Announcement, Some(id)) => {
                out.push(ClientMsg::EditMessage {
                    scope: ChatScope::Channel(ch),
                    id,
                    title: self.title.trim().into(),
                    text: self.text.trim_end().into(),
                    image: self.image.clone(),
                    images: self.images.clone(),
                    color: self.color,
                });
                if self.pin != self.was_pinned {
                    out.push(ClientMsg::PinMessage {
                        scope: ChatScope::Channel(ch),
                        id,
                        pinned: self.pin,
                    });
                }
            }
            (DraftKind::ForumPost, post) => {
                out.push(ClientMsg::ForumSave {
                    channel: ch,
                    post,
                    title: self.title.trim().into(),
                    text: self.text.trim_end().into(),
                    image: self.image.clone(),
                    images: self.images.clone(),
                    tags: self.tags.clone(),
                    color: self.color,
                });
                if let Some(id) = post {
                    if self.pin != self.was_pinned {
                        out.push(ClientMsg::ForumModerate {
                            channel: ch,
                            post: id,
                            pinned: Some(self.pin),
                            locked: None,
                        });
                    }
                }
            }
        }
        out
    }
}

// ---------------------------------------------------------------- text helpers

fn byte_at(s: &str, ci: usize) -> usize {
    s.char_indices().nth(ci).map(|(b, _)| b).unwrap_or(s.len())
}

/// The selection (in chars) of a text box, from its last frame.
fn selection(ctx: &egui::Context, id: egui::Id, text: &str) -> (usize, usize) {
    let n = text.chars().count();
    egui::TextEdit::load_state(ctx, id)
        .and_then(|s| s.cursor.char_range())
        .map(|r| {
            let (a, b) = (
                r.primary.index.min(r.secondary.index),
                r.primary.index.max(r.secondary.index),
            );
            (a.min(n), b.min(n))
        })
        .unwrap_or((n, n))
}

fn select(ctx: &egui::Context, id: egui::Id, a: usize, b: usize) {
    let mut st = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    st.cursor
        .set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
    st.store(ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
    // menus take the focus back when they close: ask again next frame
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("editor_refocus"), id));
}

/// Puts `pre`/`post` around the selection (or around `placeholder`, selected).
pub fn wrap(
    ctx: &egui::Context,
    id: egui::Id,
    text: &mut String,
    pre: &str,
    post: &str,
    placeholder: &str,
) {
    let (a, b) = selection(ctx, id, text);
    let (ba, bb) = (byte_at(text, a), byte_at(text, b));
    let inner: String = if a == b {
        placeholder.to_string()
    } else {
        text[ba..bb].to_string()
    };
    // already wrapped: take the marks off
    if a != b && text[..ba].ends_with(pre) && text[bb..].starts_with(post) {
        text.replace_range(bb..bb + post.len(), "");
        text.replace_range(ba - pre.len()..ba, "");
        let pa = a - pre.chars().count();
        select(ctx, id, pa, pa + inner.chars().count());
        return;
    }
    text.replace_range(ba..bb, &format!("{pre}{inner}{post}"));
    let start = a + pre.chars().count();
    select(ctx, id, start, start + inner.chars().count());
}

/// Adds (or removes) `prefix` at the start of every selected line.
pub fn line_prefix(ctx: &egui::Context, id: egui::Id, text: &mut String, prefix: &str) {
    let (a, b) = selection(ctx, id, text);
    let (ba, bb) = (byte_at(text, a), byte_at(text, b));
    let start = text[..ba].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let end = text[bb..].find('\n').map(|i| bb + i).unwrap_or(text.len());
    let block = text[start..end].to_string();
    let numbered = prefix == "1. ";
    let all_have = block.lines().all(|l| {
        if numbered {
            l.split_once(". ")
                .map(|(n, _)| n.chars().all(|c| c.is_ascii_digit()))
                .unwrap_or(false)
        } else {
            l.starts_with(prefix)
        }
    });
    let new: Vec<String> = block
        .split('\n')
        .enumerate()
        .map(|(i, l)| {
            if all_have {
                if numbered {
                    l.split_once(". ")
                        .map(|(_, r)| r.to_string())
                        .unwrap_or_else(|| l.to_string())
                } else {
                    l[prefix.len()..].to_string()
                }
            } else if numbered {
                format!("{}. {l}", i + 1)
            } else {
                format!("{prefix}{l}")
            }
        })
        .collect();
    let new = new.join("\n");
    text.replace_range(start..end, &new);
    let ca = text[..start].chars().count();
    select(ctx, id, ca + new.chars().count(), ca + new.chars().count());
}

/// Inserts `s` where the cursor is.
pub fn insert(ctx: &egui::Context, id: egui::Id, text: &mut String, s: &str) {
    let (a, b) = selection(ctx, id, text);
    let (ba, bb) = (byte_at(text, a), byte_at(text, b));
    text.replace_range(ba..bb, s);
    let at = a + s.chars().count();
    select(ctx, id, at, at);
}

/// Inserts a whole line (room cards, dividers) on its own.
fn insert_line(ctx: &egui::Context, id: egui::Id, text: &mut String, line: &str) {
    let (a, _) = selection(ctx, id, text);
    let ba = byte_at(text, a);
    let before = if ba == 0 || text[..ba].ends_with('\n') {
        ""
    } else {
        "\n"
    };
    let after = if text[ba..].starts_with('\n') || ba == text.len() {
        ""
    } else {
        "\n"
    };
    insert(ctx, id, text, &format!("{before}{line}{after}"));
}

const EMOJI: [&str; 40] = [
    "😀", "😂", "😍", "😎", "🤔", "😭", "😡", "🥳", "👍", "👎", "👏", "🙏", "💪", "🔥", "⭐", "✅",
    "❌", "⚠", "❗", "❓", "🎮", "🏆", "🎯", "🎧", "🎤", "📢", "📌", "📅", "⏰", "🎉", "🎁", "💀",
    "👑", "🚀", "💬", "🔒", "🔗", "📷", "🎬", "❤",
];

impl App {
    /// The formatting bar above a text box. `id` is the text box's id.
    pub fn format_bar(&mut self, ui: &mut egui::Ui, id: egui::Id, text: &mut String, full: bool) {
        let ctx = ui.ctx().clone();
        let refocus = egui::Id::new("editor_refocus");
        if ctx.data(|d| d.get_temp::<egui::Id>(refocus)) == Some(id)
            && !ctx.memory(|m| m.any_popup_open())
        {
            ctx.data_mut(|d| d.remove::<egui::Id>(refocus));
            ctx.memory_mut(|m| m.request_focus(id));
        }
        let btn = |ui: &mut egui::Ui, t: RichText, tip: &str| {
            ui.add(egui::Button::new(t).min_size(vec2(28.0, 26.0)).frame(false))
                .on_hover_text(tip)
                .clicked()
        };
        let ibtn = |ui: &mut egui::Ui, ic: Icon, tip: &str| {
            let (r, resp) = ui.allocate_exact_size(vec2(28.0, 26.0), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(r, Rounding::same(3.0), CARD_HI());
            }
            icons::paint(
                ui.painter(),
                Rect::from_center_size(r.center(), vec2(15.0, 15.0)),
                ic,
                if resp.hovered() { TEXT() } else { DIM() },
            );
            resp.on_hover_text(tip).clicked()
        };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if btn(ui, RichText::new("B").font(bold_font(14.0)), crate::i18n::t("Bold (Ctrl+B)")) {
                wrap(&ctx, id, text, "**", "**", crate::i18n::t("bold text"));
            }
            if btn(ui, RichText::new("I").italics().size(14.0), crate::i18n::t("Italic (Ctrl+I)")) {
                wrap(&ctx, id, text, "*", "*", crate::i18n::t("italic text"));
            }
            if btn(ui, RichText::new("U").underline().size(14.0), crate::i18n::t("Underline (Ctrl+U)")) {
                wrap(&ctx, id, text, "__", "__", crate::i18n::t("underlined"));
            }
            if btn(ui, RichText::new("S").strikethrough().size(14.0), crate::i18n::t("Strikethrough")) {
                wrap(&ctx, id, text, "~~", "~~", crate::i18n::t("struck out"));
            }
            if btn(ui, RichText::new("</>").monospace().size(12.0), crate::i18n::t("Code")) {
                wrap(&ctx, id, text, "`", "`", "code");
            }
            if ibtn(ui, Icon::EyeOff, crate::i18n::t("Spoiler: hidden until clicked")) {
                wrap(&ctx, id, text, "||", "||", crate::i18n::t("secret"));
            }
            ui.separator();
            if full {
                if btn(ui, RichText::new("H1").font(bold_font(13.0)), crate::i18n::t("Big title")) {
                    line_prefix(&ctx, id, text, "# ");
                }
                if btn(ui, RichText::new("H2").font(bold_font(12.0)), crate::i18n::t("Title")) {
                    line_prefix(&ctx, id, text, "## ");
                }
                if btn(ui, RichText::new("H3").size(12.0), crate::i18n::t("Small title")) {
                    line_prefix(&ctx, id, text, "### ");
                }
            }
            if ibtn(ui, Icon::List, crate::i18n::t("List")) {
                line_prefix(&ctx, id, text, "- ");
            }
            if ibtn(ui, Icon::ListNum, crate::i18n::t("Numbered list")) {
                line_prefix(&ctx, id, text, "1. ");
            }
            if ibtn(ui, Icon::Quote, crate::i18n::t("Quote")) {
                line_prefix(&ctx, id, text, "> ");
            }
            if full && btn(ui, RichText::new("—").size(14.0), crate::i18n::t("Divider line")) {
                insert_line(&ctx, id, text, "---");
            }
            ui.separator();
            // link
            ui.menu_button(RichText::new(crate::i18n::t("Link")).size(12.5), |ui| {
                ui.set_min_width(260.0);
                ui.label(RichText::new(crate::i18n::t("Link")).strong());
                let mut st: (String, String, bool) = ui.data(|d| d.get_temp(id.with("link"))).unwrap_or_default();
                ui.add(egui::TextEdit::singleline(&mut st.0).hint_text("https://…").desired_width(240.0));
                ui.add(egui::TextEdit::singleline(&mut st.1).hint_text(crate::i18n::t("Text to show (optional)")).desired_width(240.0));
                if full {
                    ui.checkbox(&mut st.2, crate::i18n::t("As a button"));
                }
                let ok = st.0.starts_with("http://") || st.0.starts_with("https://");
                if ui.add_enabled(ok, egui::Button::new(crate::i18n::t("Insert"))).clicked() {
                    let url = st.0.trim().to_string();
                    let shown = if st.1.trim().is_empty() { url.clone() } else { st.1.trim().to_string() };
                    if st.2 {
                        insert_line(&ctx, id, text, &format!("[[{url}|{shown}]]"));
                    } else if st.1.trim().is_empty() {
                        insert(&ctx, id, text, &format!("{url} "));
                    } else {
                        insert(&ctx, id, text, &format!("[{shown}]({url}) "));
                    }
                    st = Default::default();
                    ui.close_menu();
                }
                ui.data_mut(|d| d.insert_temp(id.with("link"), st));
            })
            .response
            .on_hover_text(crate::i18n::t("Link"));
            // rooms
            let rooms: Vec<(u32, String, RoomKind)> = self
                .sess
                .as_ref()
                .map(|s| {
                    let mut v: Vec<_> = s.channels.values().filter(|c| spacer_kind(&c.name).is_none()).map(|c| (c.id, c.shown().to_string(), c.kind)).collect();
                    v.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
                    v
                })
                .unwrap_or_default();
            ui.menu_button(RichText::new("#").font(bold_font(14.0)), |ui| {
                ui.set_min_width(250.0);
                ui.label(RichText::new(crate::i18n::t("Link a room")).strong());
                ui.label(RichText::new(crate::i18n::t("Readers click it to open the room (text, forum, files) or join it (voice).")).size(11.0).color(DIM()));
                let mut as_card: bool = ui.data(|d| d.get_temp(id.with("card"))).unwrap_or(false);
                if full {
                    ui.checkbox(&mut as_card, crate::i18n::t("As a card with a Join/Open button"));
                    ui.data_mut(|d| d.insert_temp(id.with("card"), as_card));
                }
                ui.separator();
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    for (rid, name, kind) in &rooms {
                        let r = ui.horizontal(|ui| {
                            icons::icon(ui, super::main_view::kind_icon(*kind), 13.0, DIM());
                            ui.add(egui::Button::new(name.as_str()).frame(false))
                        });
                        if r.inner.clicked() {
                            if as_card {
                                insert_line(&ctx, id, text, &format!("[[#{rid}|]]"));
                            } else {
                                insert(&ctx, id, text, &format!("<#{rid}> "));
                            }
                            ui.close_menu();
                        }
                    }
                });
            })
            .response
            .on_hover_text(crate::i18n::t("Link a room"));
            // people
            let people: Vec<String> = self.sess.as_ref().map(|s| {
                let mut v: Vec<String> = s.clients.values().map(|c| c.nickname.clone()).collect();
                v.sort_by_key(|n| n.to_lowercase());
                v
            }).unwrap_or_default();
            ui.menu_button(RichText::new("@").size(14.0), |ui| {
                ui.label(RichText::new(crate::i18n::t("Mention someone")).strong());
                for n in &people {
                    if ui.button(n).clicked() {
                        let word: String = n.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
                        insert(&ctx, id, text, &format!("@{word} "));
                        ui.close_menu();
                    }
                }
            })
            .response
            .on_hover_text(crate::i18n::t("Mention someone"));
            ui.menu_button(RichText::new(":)").size(13.0), |ui| {
                egui::Grid::new(id.with("emoji")).spacing(vec2(2.0, 2.0)).show(ui, |ui| {
                    for (i, e) in EMOJI.iter().enumerate() {
                        if ui.add(egui::Button::new(RichText::new(*e).size(18.0)).frame(false)).clicked() {
                            insert(&ctx, id, text, e);
                            ui.close_menu();
                        }
                        if i % 10 == 9 {
                            ui.end_row();
                        }
                    }
                });
            })
            .response
            .on_hover_text(crate::i18n::t("Emoji"));
            ui.menu_button(RichText::new("?").size(13.0).color(DIM()), |ui| {
                ui.set_min_width(330.0);
                ui.label(RichText::new(crate::i18n::t("You can also type the marks yourself:")).strong());
                egui::Grid::new(id.with("help")).num_columns(2).spacing(vec2(12.0, 2.0)).show(ui, |ui| {
                    for (k, v) in [
                        ("**bold**", "bold"),
                        ("*italic*", "italic"),
                        ("__underline__", "underline"),
                        ("~~strike~~", "strikethrough"),
                        ("`code`", "code"),
                        ("||secret||", "spoiler"),
                        ("# / ## / ###", "titles"),
                        ("- item   1. item", "lists"),
                        ("> text", "quote"),
                        ("---", "divider"),
                        ("<#12>  or  #name", "room link"),
                        ("[[#12|Join]]", "room card with button"),
                        ("[text](https://…)", "link with text"),
                        ("@name", "mention"),
                    ] {
                        ui.label(RichText::new(k).monospace().size(11.5));
                        ui.label(RichText::new(crate::i18n::t(v)).size(11.5).color(DIM()));
                        ui.end_row();
                    }
                });
            });
        });
        // keyboard shortcuts while the box has focus
        if ctx.memory(|m| m.has_focus(id)) {
            let (b, i, u) = ctx.input_mut(|inp| {
                (
                    inp.consume_key(egui::Modifiers::COMMAND, egui::Key::B),
                    inp.consume_key(egui::Modifiers::COMMAND, egui::Key::I),
                    inp.consume_key(egui::Modifiers::COMMAND, egui::Key::U),
                )
            });
            if b {
                wrap(&ctx, id, text, "**", "**", crate::i18n::t("bold text"));
            }
            if i {
                wrap(&ctx, id, text, "*", "*", crate::i18n::t("italic text"));
            }
            if u {
                wrap(&ctx, id, text, "__", "__", crate::i18n::t("underlined"));
            }
        }
    }

    /// Shows the editor window when a draft is open.
    pub fn draft_window(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        let Some(mut d) = self.draft.take() else {
            return;
        };
        let Some(s) = self.sess.as_ref() else { return };
        let Some(room) = s.channels.get(&d.channel).cloned() else {
            return;
        };
        let moderator = s.can(PERM_MODERATE_POSTS);
        // finished uploads go to the slot that asked for them
        if let Some(h) = self.take_upload(AssetPurpose::ChatImage) {
            if d.cover_pending {
                d.image = Some(h);
            } else if d.images.len() < 8 {
                d.images.push(h);
            }
        }
        let forum = d.kind == DraftKind::ForumPost;
        let title = match (forum, d.edit.is_some()) {
            (false, false) => crate::i18n::t("New announcement"),
            (false, true) => crate::i18n::t("Edit announcement"),
            (true, false) => crate::i18n::t("New post"),
            (true, true) => crate::i18n::t("Edit post"),
        };
        let sub = format!("# {}", room.shown());
        let nav = [
            (DraftTab::Write, Icon::Chat, crate::i18n::t("Write")),
            (
                DraftTab::Look,
                Icon::Image,
                crate::i18n::t("Pictures and colour"),
            ),
            (
                DraftTab::Publish,
                Icon::Send,
                if d.edit.is_some() {
                    crate::i18n::t("Save")
                } else {
                    crate::i18n::t("Publish")
                },
            ),
        ];
        let mut tab = d.tab;
        let mut publish = false;
        let mut cancel = false;
        let can_publish = if forum {
            !d.title.trim().is_empty()
                && (!room.opts.require_tag || room.opts.tags.is_empty() || !d.tags.is_empty())
        } else {
            !d.empty()
        };
        let out = shell::shell(
            ctx,
            "post_editor",
            title,
            &sub,
            &nav,
            &mut tab,
            |ui, tab| {
                let body_h = ui.available_height() - 60.0;
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .max_height(body_h)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width() - 8.0);
                        match tab {
                            DraftTab::Write => self.draft_write(ui, &mut d, &room),
                            DraftTab::Look => self.draft_look(ui, &mut d),
                            DraftTab::Publish => self.draft_publish(ui, &mut d, &room, moderator),
                        }
                    });
                let primary = if d.edit.is_some() {
                    crate::i18n::t("Save changes")
                } else if forum {
                    crate::i18n::t("Publish post")
                } else {
                    crate::i18n::t("Publish announcement")
                };
                let (ok, no) = footer(ui, primary, crate::i18n::t("Cancel"), can_publish);
                publish = ok;
                cancel = no;
                if !can_publish {
                    ui.label(
                        RichText::new(if forum && d.title.trim().is_empty() {
                            crate::i18n::t("A post needs a title.")
                        } else if forum {
                            crate::i18n::t("Pick at least one tag (in Publish).")
                        } else {
                            crate::i18n::t("Write something or add a picture.")
                        })
                        .size(11.5)
                        .color(FAINT()),
                    );
                }
            },
        );
        d.tab = tab;
        if publish {
            for m in d.messages() {
                acts.push(Action::Send(m));
            }
            return;
        }
        if out.close || cancel {
            // don't lose a long text by accident
            if d.edit.is_none() && d.text.chars().count() > 40 && !d.confirm_close {
                d.confirm_close = true;
                self.toast(
                    crate::i18n::t("Press Cancel again to throw the draft away"),
                    ToastKind::Warn,
                );
            } else {
                return;
            }
        }
        self.draft = Some(d);
    }

    fn draft_write(&mut self, ui: &mut egui::Ui, d: &mut Draft, room: &ChannelInfo) {
        let forum = d.kind == DraftKind::ForumPost;
        heading(
            ui,
            crate::i18n::t("Write"),
            if forum {
                crate::i18n::t(
                    "A title, then your post. The preview shows it as everyone will see it.",
                )
            } else {
                crate::i18n::t(
                    "Title and text of the card. The preview shows it as everyone will see it.",
                )
            },
        );
        label(
            ui,
            if forum {
                crate::i18n::t("TITLE")
            } else {
                crate::i18n::t("TITLE (optional)")
            },
        );
        ui.add(
            egui::TextEdit::singleline(&mut d.title)
                .desired_width(f32::INFINITY)
                .font(bold_font(16.0))
                .hint_text(if forum {
                    crate::i18n::t("What is it about?")
                } else {
                    crate::i18n::t("e.g. Tournament this Saturday")
                }),
        );
        label(ui, crate::i18n::t("TEXT"));
        let id = egui::Id::new(("draft_text", d.channel));
        egui::Frame::none()
            .fill(CARD())
            .stroke(Stroke::new(1.0_f32, LINE()))
            .rounding(Rounding::same(4.0))
            .inner_margin(egui::Margin::symmetric(6.0, 2.0))
            .show(ui, |ui| {
                self.format_bar(ui, id, &mut d.text, true);
            });
        ui.add(
            egui::TextEdit::multiline(&mut d.text)
                .id(id)
                .desired_rows(9)
                .desired_width(f32::INFINITY)
                .hint_text(crate::i18n::t("Write here. Select text and use the bar above, or type **bold**, - lists, <#room>…")),
        );
        if !room.opts.guidelines.trim().is_empty() && forum {
            ui.add_space(4.0);
            ui.collapsing(crate::i18n::t("Forum guidelines"), |ui| {
                let g = room.opts.guidelines.clone();
                let mut sink = vec![];
                self.markup(ui, &g, 12.5, false, &mut sink);
            });
        }
        label(ui, crate::i18n::t("PREVIEW"));
        self.draft_preview(ui, d, room);
    }

    /// The draft drawn as the real thing.
    fn draft_preview(&mut self, ui: &mut egui::Ui, d: &Draft, room: &ChannelInfo) {
        let mut sink = vec![];
        let w = ui.available_width();
        let bar = d
            .color
            .map(|c| Color32::from_rgb(c[0], c[1], c[2]))
            .unwrap_or(ACCENT());
        let r = egui::Frame::none()
            .fill(CARD())
            .stroke(Stroke::new(1.0_f32, LINE()))
            .rounding(Rounding::same(6.0))
            .inner_margin(egui::Margin {
                left: 16.0,
                right: 14.0,
                top: 12.0,
                bottom: 12.0,
            })
            .show(ui, |ui| {
                ui.set_width(w - 32.0);
                if let Some(h) = &d.image {
                    self.cover(ui, h, w - 32.0, 200.0);
                    ui.add_space(6.0);
                }
                if d.kind == DraftKind::ForumPost && !d.tags.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        for t in room.opts.tags.iter().filter(|t| d.tags.contains(&t.id)) {
                            tag_chip(ui, t, true);
                        }
                    });
                }
                if !d.title.trim().is_empty() {
                    ui.label(
                        RichText::new(d.title.trim())
                            .font(bold_font(19.0))
                            .color(TEXT()),
                    );
                }
                if d.text.trim().is_empty() && d.title.trim().is_empty() && d.image.is_none() {
                    ui.label(
                        RichText::new(crate::i18n::t("Your post shows up here.")).color(FAINT()),
                    );
                }
                let t = d.text.clone();
                self.markup(
                    ui,
                    &t,
                    self.s.chat_font,
                    d.kind == DraftKind::Announcement,
                    &mut sink,
                );
                self.gallery(ui, &d.images, w - 32.0);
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
        // clicks in the preview don't do anything (no joining rooms from the editor)
        let _ = sink;
    }

    fn draft_look(&mut self, ui: &mut egui::Ui, d: &mut Draft) {
        heading(ui, crate::i18n::t("Pictures and colour"), crate::i18n::t("A cover picture on top, more pictures below the text, and the colour of the card's edge."));
        let busy = self.uploading == Some(AssetPurpose::ChatImage) || self.pick_rx.is_some();
        label(ui, crate::i18n::t("COVER PICTURE"));
        let key = self
            .sess
            .as_ref()
            .map(|s| s.key.clone())
            .unwrap_or_default();
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(300.0, 100.0), Sense::hover());
            ui.painter()
                .rect(r, Rounding::same(4.0), CARD(), Stroke::new(1.0_f32, LINE()));
            match d
                .image
                .as_ref()
                .and_then(|h| self.dir.tex(ui.ctx(), &key, h))
            {
                Some((t, sz)) => {
                    ui.painter().image(
                        t,
                        r.shrink(1.0),
                        shell::cover_uv(sz, r.size()),
                        Color32::WHITE,
                    );
                }
                None => {
                    ui.painter().text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        crate::i18n::t("No cover"),
                        egui::FontId::proportional(12.0),
                        FAINT(),
                    );
                }
            }
            ui.vertical(|ui| {
                if busy && d.cover_pending {
                    ui.spinner();
                } else if ui.button(crate::i18n::t("Upload…")).clicked() {
                    d.cover_pending = true;
                    self.do_action(Action::PickImage(AssetPurpose::ChatImage));
                }
                if d.image.is_some()
                    && ui
                        .button(RichText::new(crate::i18n::t("Remove")).color(RED()))
                        .clicked()
                {
                    d.image = None;
                }
                ui.label(
                    RichText::new(crate::i18n::t(
                        "Wide pictures work best. Only a cover and no text = a section banner.",
                    ))
                    .size(11.0)
                    .color(FAINT()),
                );
            });
        });
        label(ui, &crate::tr!("MORE PICTURES ({} of 8)", d.images.len()));
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            for (i, h) in d.images.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(110.0, 74.0), Sense::click());
                match self.dir.tex(ui.ctx(), &key, h) {
                    Some((t, sz)) => {
                        ui.painter().add(shell::textured(
                            r,
                            Rounding::same(4.0),
                            t,
                            shell::cover_uv(sz, r.size()),
                        ));
                    }
                    None => {
                        ui.painter().rect_filled(r, Rounding::same(4.0), CARD_HI());
                    }
                }
                if resp.hovered() {
                    ui.painter().rect_filled(
                        r,
                        Rounding::same(4.0),
                        Color32::from_black_alpha(120),
                    );
                    icons::paint(
                        ui.painter(),
                        Rect::from_center_size(r.center(), vec2(18.0, 18.0)),
                        Icon::Trash,
                        Color32::WHITE,
                    );
                }
                if resp.on_hover_text(crate::i18n::t("Remove")).clicked() {
                    remove = Some(i);
                }
            }
            if d.images.len() < 8 {
                if busy && !d.cover_pending {
                    ui.spinner();
                } else if ui
                    .add(
                        egui::Button::new(format!("+ {}", crate::i18n::t("Add picture")))
                            .min_size(vec2(110.0, 74.0)),
                    )
                    .clicked()
                {
                    d.cover_pending = false;
                    self.do_action(Action::PickImage(AssetPurpose::ChatImage));
                }
            }
        });
        if let Some(i) = remove {
            d.images.remove(i);
        }
        label(ui, crate::i18n::t("COLOUR OF THE CARD"));
        swatches(ui, &mut d.color, true);
    }

    fn draft_publish(
        &mut self,
        ui: &mut egui::Ui,
        d: &mut Draft,
        room: &ChannelInfo,
        moderator: bool,
    ) {
        let forum = d.kind == DraftKind::ForumPost;
        heading(
            ui,
            if d.edit.is_some() {
                crate::i18n::t("Save")
            } else {
                crate::i18n::t("Publish")
            },
            crate::i18n::t("Last touches before everyone sees it."),
        );
        if forum {
            label(
                ui,
                if room.opts.require_tag {
                    crate::i18n::t("TAGS (at least one)")
                } else {
                    crate::i18n::t("TAGS")
                },
            );
            if room.opts.tags.is_empty() {
                ui.label(RichText::new(crate::i18n::t("This forum has no tags yet. Admins add them in the room settings, Forum tab.")).size(12.0).color(DIM()));
            }
            ui.horizontal_wrapped(|ui| {
                for t in &room.opts.tags {
                    let on = d.tags.contains(&t.id);
                    if tag_chip(ui, t, on).clicked() {
                        if on {
                            d.tags.retain(|x| *x != t.id);
                        } else if d.tags.len() < 5 {
                            d.tags.push(t.id);
                        }
                    }
                }
            });
            if moderator && d.edit.is_some() {
                label(ui, crate::i18n::t("MODERATION"));
                ui.checkbox(&mut d.pin, crate::i18n::t("Pin to the top of the forum"));
            }
        } else {
            label(ui, crate::i18n::t("OPTIONS"));
            ui.checkbox(&mut d.pin, crate::i18n::t("Pin to the top of the room"));
            if d.edit.is_none() {
                ui.checkbox(
                    &mut d.notify,
                    crate::i18n::t("Notify everyone who can see this room (sound and pop-up)"),
                );
            }
        }
        label(ui, crate::i18n::t("PREVIEW"));
        self.draft_preview(ui, d, room);
    }

    /// A picture cropped to a band (covers).
    pub fn cover(&mut self, ui: &mut egui::Ui, hash: &str, w: f32, max_h: f32) {
        let key = self
            .sess
            .as_ref()
            .map(|s| s.key.clone())
            .unwrap_or_default();
        match self.dir.tex(ui.ctx(), &key, hash) {
            Some((t, sz)) => {
                let h = (w * sz.y / sz.x).min(max_h);
                let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                ui.painter().add(shell::textured(
                    r,
                    Rounding::same(5.0),
                    t,
                    shell::cover_uv(sz, r.size()),
                ));
            }
            None => {
                let (r, _) = ui.allocate_exact_size(vec2(w, 80.0), Sense::hover());
                ui.painter().rect_filled(r, Rounding::same(5.0), CARD_HI());
            }
        }
    }

    /// Extra pictures in a row of tiles; click one to see it big.
    pub fn gallery(&mut self, ui: &mut egui::Ui, images: &[String], w: f32) {
        if images.is_empty() {
            return;
        }
        let key = self
            .sess
            .as_ref()
            .map(|s| s.key.clone())
            .unwrap_or_default();
        let n = images.len().min(4) as f32;
        let tile = ((w - (n - 1.0) * 6.0) / n).min(220.0);
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for h in images {
                let (r, resp) = ui.allocate_exact_size(vec2(tile, tile * 0.66), Sense::click());
                match self.dir.tex(ui.ctx(), &key, h) {
                    Some((t, sz)) => {
                        ui.painter().add(shell::textured(
                            r,
                            Rounding::same(4.0),
                            t,
                            shell::cover_uv(sz, r.size()),
                        ));
                    }
                    None => {
                        ui.painter().rect_filled(r, Rounding::same(4.0), CARD_HI());
                    }
                }
                if resp.on_hover_cursor(egui::CursorIcon::ZoomIn).clicked() {
                    self.lightbox = Some(h.clone());
                }
            }
        });
    }

    /// A picture shown big over everything; click anywhere to close.
    pub fn lightbox_window(&mut self, ctx: &egui::Context) {
        let Some(h) = self.lightbox.clone() else {
            return;
        };
        let key = self
            .sess
            .as_ref()
            .map(|s| s.key.clone())
            .unwrap_or_default();
        let screen = ctx.screen_rect();
        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        egui::Area::new(egui::Id::new("lightbox"))
            .order(egui::Order::Foreground)
            .fixed_pos(ctx.screen_rect().min)
            .show(ctx, |ui| {
                let resp = ui.allocate_rect(screen, Sense::click());
                ui.painter()
                    .rect_filled(screen, Rounding::ZERO, Color32::from_black_alpha(210));
                if let Some((t, sz)) = self.dir.tex(ctx, &key, &h) {
                    let scale = ((screen.width() - 80.0) / sz.x)
                        .min((screen.height() - 80.0) / sz.y)
                        .min(2.0);
                    let r = Rect::from_center_size(screen.center(), sz * scale);
                    ui.painter().image(
                        t,
                        r,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                if resp.clicked() {
                    close = true;
                }
            });
        if close {
            self.lightbox = None;
        }
    }
}

/// A forum tag as a little pill. Returns the click.
/// The tag colour made light enough to read on dark and light themes alike.
fn readable(c: Color32) -> Color32 {
    let lum = 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32;
    if super::theme::is_dark() {
        if lum > 170.0 {
            return c;
        }
        let t = (170.0 - lum) / 255.0 + 0.2;
        let up = |v: u8| (v as f32 + (255.0 - v as f32) * t).round() as u8;
        Color32::from_rgb(up(c.r()), up(c.g()), up(c.b()))
    } else {
        if lum < 110.0 {
            return c;
        }
        let t = 1.0 - ((lum - 110.0) / 255.0 + 0.15).min(0.7);
        let down = |v: u8| (v as f32 * t).round() as u8;
        Color32::from_rgb(down(c.r()), down(c.g()), down(c.b()))
    }
}

pub fn tag_chip(ui: &mut egui::Ui, t: &ForumTag, on: bool) -> egui::Response {
    let col = t
        .color
        .map(|c| Color32::from_rgb(c[0], c[1], c[2]))
        .unwrap_or(ACCENT());
    let text = if t.emoji.is_empty() {
        t.name.clone()
    } else {
        format!("{} {}", t.emoji, t.name)
    };
    egui::Frame::none()
        // a light tint of the tag colour, so its name stays readable on top
        .fill(if on {
            Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 40)
        } else {
            Color32::TRANSPARENT
        })
        .stroke(Stroke::new(1.0_f32, if on { col } else { LINE() }))
        .rounding(Rounding::same(10.0))
        .inner_margin(egui::Margin::symmetric(8.0, 2.0))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .size(12.0)
                    .color(if on { readable(col) } else { DIM() }),
            );
        })
        .response
        .interact(Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}
