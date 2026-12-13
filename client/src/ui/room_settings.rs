//! Room settings: name and type, look (icon, banner, description), access
//! (password, slots, who can see it) and spacer options. Used to create and edit.
#![allow(deprecated)]

use super::app::*;
use super::icons::Icon;
use super::shell::{self, footer, heading, label};
use super::theme::{self, *};
use eframe::egui::{self, vec2, Color32, RichText};
use s2m_proto::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RoomTab {
    General,
    Look,
    Access,
    Spacer,
    Posting,
}

pub struct RoomForm {
    pub edit: Option<u32>,
    pub parent: Option<u32>,
    pub name: String,
    pub topic: String,
    pub description: String,
    pub icon: String,
    pub kind: RoomKind,
    pub password: String,
    pub change_password: bool,
    pub has_password: bool,
    pub max_clients: u32,
    pub permanent: bool,
    pub banner: Option<String>,
    pub visible_to: Vec<u32>,
    pub upload_to: Vec<u32>,
    pub opts: RoomOptions,
    pub rotate_secs: u16,
    pub tab: RoomTab,
    pub confirm_delete: bool,
}

const ICONS: [&str; 24] = [
    "🎮", "🔫", "🏆", "🎧", "🎤", "📢", "📌", "📜", "💬", "🔥", "⭐", "🛡", "⚔", "🎲", "🚗", "⚽",
    "🎵", "🎬", "💤", "🍕", "🧠", "💀", "👑", "🔒",
];

impl RoomForm {
    pub fn new_room(parent: Option<u32>) -> Self {
        Self {
            edit: None,
            parent,
            name: String::new(),
            topic: String::new(),
            description: String::new(),
            icon: String::new(),
            kind: RoomKind::Voice,
            password: String::new(),
            change_password: true,
            has_password: false,
            max_clients: 0,
            permanent: true,
            banner: None,
            visible_to: vec![],
            upload_to: vec![],
            opts: RoomOptions::default(),
            rotate_secs: 8,
            tab: RoomTab::General,
            confirm_delete: false,
        }
    }

    pub fn edit(c: &ChannelInfo) -> Self {
        Self {
            edit: Some(c.id),
            parent: c.parent,
            name: c.name.clone(),
            topic: c.topic.clone(),
            description: c.description.clone(),
            icon: c.icon.clone(),
            kind: c.kind,
            password: String::new(),
            change_password: false,
            has_password: c.has_password,
            max_clients: c.max_clients,
            permanent: c.permanent,
            banner: c.banner.clone(),
            visible_to: c.visible_to.clone(),
            upload_to: c.upload_to.clone(),
            opts: c.opts.clone(),
            rotate_secs: c.rotate_secs.max(1),
            tab: if spacer_kind(&c.name).is_some() {
                RoomTab::Spacer
            } else {
                RoomTab::General
            },
            confirm_delete: false,
        }
    }

    pub fn into_messages(self, can_hide: bool) -> Vec<ClientMsg> {
        match self.edit {
            None => vec![ClientMsg::CreateChannel {
                name: self.name,
                parent: self.parent,
                topic: self.topic,
                password: self.password,
                permanent: self.permanent,
                max_clients: self.max_clients,
                kind: self.kind,
                description: self.description,
                icon: self.icon,
                banner: self.banner,
                visible_to: self.visible_to,
                rotate_secs: self.rotate_secs,
                upload_to: self.upload_to,
                opts: self.opts,
            }],
            Some(id) => vec![ClientMsg::EditChannel {
                channel_id: id,
                name: self.name,
                topic: self.topic,
                password: self.change_password.then_some(self.password),
                max_clients: self.max_clients,
                kind: self.kind,
                description: self.description,
                icon: self.icon,
                banner: Some(self.banner),
                parent: None,
                order: None,
                visible_to: can_hide.then_some(self.visible_to),
                rotate_secs: self.rotate_secs,
                upload_to: Some(self.upload_to),
                opts: Some(self.opts),
            }],
        }
    }
}

impl App {
    pub fn room_window(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        let Some(mut f) = self.room_form.take() else {
            return;
        };
        let Some(sess) = self.sess.as_ref() else {
            return;
        };
        let rooms = sess.can(PERM_ROOMS);
        let files_ok = sess.can(PERM_FILE_ROOMS);
        let can_hide = sess.can(PERM_ROOM_VISIBILITY);
        let groups = sess.groups.clone();
        let parent_name = f
            .parent
            .and_then(|p| sess.channels.get(&p))
            .map(|c| c.shown().to_string());
        let in_room = f
            .edit
            .map(|id| sess.clients.values().filter(|c| c.channel_id == id).count())
            .unwrap_or(0);
        let creating = f.edit.is_none();
        let is_spacer = spacer_kind(&f.name).is_some();
        let title = if creating {
            crate::i18n::t("New room")
        } else {
            crate::i18n::t("Room settings")
        };
        let sub = if creating {
            parent_name
                .map(|p| crate::tr!("inside {}", p))
                .unwrap_or_default()
        } else {
            f.name.clone()
        };
        let mut nav: Vec<(RoomTab, Icon, &str)> = vec![
            (RoomTab::General, Icon::Channel, crate::i18n::t("General")),
            (RoomTab::Look, Icon::Palette, crate::i18n::t("Look")),
            (RoomTab::Access, Icon::Lock, crate::i18n::t("Access")),
        ];
        if f.kind == RoomKind::Forum {
            nav.push((RoomTab::Posting, Icon::Copy, crate::i18n::t("Forum")));
        } else if f.kind == RoomKind::Info {
            nav.push((
                RoomTab::Posting,
                Icon::Bell,
                crate::i18n::t("Announcements"),
            ));
        }
        if rooms {
            nav.push((RoomTab::Spacer, Icon::Window, crate::i18n::t("Spacer")));
        }
        let mut save = false;
        let mut cancel = false;
        let mut tab = f.tab;
        let out = shell::shell(
            ctx,
            "room_settings",
            title,
            &sub,
            &nav,
            &mut tab,
            |ui, tab| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 60.0).show(ui, |ui| {
                ui.set_width(ui.available_width() - 8.0);
                match tab {
                    RoomTab::General => {
                        heading(ui, crate::i18n::t("General"), crate::i18n::t("What the room is called and what it is for."));
                        label(ui, crate::i18n::t("NAME"));
                        let r = ui.add(egui::TextEdit::singleline(&mut f.name).char_limit(60).desired_width(f32::INFINITY).margin(vec2(8.0, 7.0)));
                        if creating && f.name.is_empty() {
                            r.request_focus();
                        }
                        label(ui, crate::i18n::t("TYPE"));
                        if rooms || files_ok {
                            let kinds: Vec<_> = [
                                (RoomKind::Voice, Icon::Mic, "Voice", "Talk and share your screen"),
                                (RoomKind::Info, Icon::Bell, "Announcements", "Everyone reads, admins post cards"),
                                (RoomKind::Forum, Icon::Copy, "Forum", "Posts with a title and replies"),
                                (RoomKind::Files, Icon::Folder, "Files", "A shared folder to upload and download"),
                            ]
                            .into_iter()
                            .filter(|(k, ..)| if *k == RoomKind::Files { files_ok } else { rooms })
                            .collect();
                            if !rooms && creating {
                                f.kind = RoomKind::Files;
                            }
                            let n = kinds.len() as f32;
                            let w = ((ui.available_width() - 8.0 * (n - 1.0)) / n).min(170.0);
                            ui.horizontal(|ui| {
                                for (k, ic, name, desc) in kinds {
                                    let sel = f.kind == k;
                                    let (r, resp) = ui.allocate_exact_size(vec2(w, 86.0), egui::Sense::click());
                                    let p = ui.painter();
                                    p.rect(
                                        r,
                                        egui::Rounding::same(5.0),
                                        if sel { ACCENT_BG() } else { CARD() },
                                        egui::Stroke::new(if sel { 2.0_f32 } else { 1.0_f32 }, if sel { ACCENT() } else { LINE() }),
                                    );
                                    super::icons::paint(p, egui::Rect::from_min_size(r.min + vec2(10.0, 10.0), vec2(18.0, 18.0)), ic, if sel { ACCENT() } else { DIM() });
                                    p.text(r.min + vec2(10.0, 40.0), egui::Align2::LEFT_CENTER, crate::i18n::t(name), egui::FontId::proportional(13.5), TEXT());
                                    let g = p.layout(crate::i18n::t(desc).to_string(), egui::FontId::proportional(11.0), DIM(), w - 20.0);
                                    p.galley(r.min + vec2(10.0, 52.0), g, DIM());
                                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                        f.kind = k;
                                    }
                                }
                            });
                        } else {
                            ui.label(RichText::new(crate::i18n::t("Voice room")).color(DIM()));
                        }
                        label(ui, crate::i18n::t("TOPIC (one line, shown next to the name)"));
                        ui.add(egui::TextEdit::singleline(&mut f.topic).char_limit(200).desired_width(f32::INFINITY).margin(vec2(8.0, 7.0)));
                        if rooms && f.kind != RoomKind::Files {
                            label(ui, crate::i18n::t("KEEP THE ROOM"));
                            ui.add_enabled_ui(creating, |ui| {
                                ui.horizontal(|ui| {
                                    theme::toggle(ui, &mut f.permanent, ACCENT());
                                    ui.label(if f.permanent {
                                        crate::i18n::t("Permanent: stays when empty")
                                    } else {
                                        crate::i18n::t("Temporary: removed when the last person leaves")
                                    });
                                });
                            });
                        }
                    }
                    RoomTab::Look => {
                        heading(ui, crate::i18n::t("Look"), crate::i18n::t("Icon, banner and the text people see when they open the room."));
                        // preview of the room row
                        label(ui, crate::i18n::t("PREVIEW"));
                        let key = self.sess.as_ref().map(|s| s.key.clone()).unwrap_or_default();
                        let tex = f.banner.as_ref().and_then(|h| self.dir.tex(ui.ctx(), &key, h));
                        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().min(268.0), if f.banner.is_some() { super::main_view::ROOM_BANNER_H } else { 26.0 }), egui::Sense::hover());
                        super::main_view::paint_room_preview(ui.painter(), r, tex, &f.icon, if f.name.is_empty() { "…" } else { &f.name }, in_room, f.max_clients, f.kind);
                        label(ui, crate::i18n::t("ICON"));
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                            let none = f.icon.is_empty();
                            if ui.selectable_label(none, crate::i18n::t("None")).clicked() {
                                f.icon.clear();
                            }
                            for ic in ICONS {
                                if ui.selectable_label(f.icon == ic, RichText::new(ic).size(16.0)).clicked() {
                                    f.icon = ic.to_string();
                                }
                            }
                        });
                        if rooms || files_ok {
                            label(ui, crate::i18n::t("BANNER (shown in the room list and on top of the chat)"));
                            let mut b = f.banner.clone();
                            self.image_field(ui, AssetPurpose::RoomBanner, &mut b, vec2(300.0, 100.0), crate::i18n::t("No banner"));
                            f.banner = b;
                            ui.label(RichText::new(crate::i18n::t("Best size: 1500 × 500 px (3:1), keep text in the middle. JPG, PNG, GIF or WebP, up to 2 MB.")).size(11.0).color(FAINT()));
                        }
                        label(ui, crate::i18n::t("DESCRIPTION (rules, links… shown on top of the room)"));
                        ui.add(egui::TextEdit::multiline(&mut f.description).desired_rows(5).desired_width(f32::INFINITY));
                        ui.label(RichText::new(crate::i18n::t("Tip: write #RoomName to link to another room.")).size(11.0).color(FAINT()));
                    }
                    RoomTab::Access => {
                        heading(ui, crate::i18n::t("Access"), crate::i18n::t("Who can come in, and how many."));
                        let is_files = f.kind == RoomKind::Files;
                        if f.kind == RoomKind::Voice {
                            label(ui, crate::i18n::t("ENTRY"));
                            ui.checkbox(&mut f.opts.no_entry, crate::i18n::t("Nobody can enter (a title or divider; admins can still move people in)"));
                            ui.checkbox(&mut f.opts.afk, crate::i18n::t("Away room: mic and sound are muted while someone is in it"));
                            ui.checkbox(&mut f.opts.ptt_only, crate::i18n::t("Push-to-talk only: everyone here talks with their PTT key"));
                            label(ui, crate::i18n::t("WHO CAN TALK"));
                            ui.horizontal(|ui| {
                                ui.radio_value(&mut f.opts.no_talk, false, crate::i18n::t("Everyone"));
                                ui.radio_value(&mut f.opts.no_talk, true, crate::i18n::t("Only some groups (a room to listen in)"));
                            });
                            if f.opts.no_talk {
                                ui.label(RichText::new(crate::i18n::t("Tick who can still talk. Everyone else only listens; SUPERADMIN and bots can always talk.")).size(11.5).color(DIM()));
                                group_boxes(ui, &mut f.opts.talk_to, &groups);
                            }
                        }
                        if !is_files {
                        label(ui, crate::i18n::t("PASSWORD"));
                        if !creating && f.has_password {
                            ui.checkbox(&mut f.change_password, crate::i18n::t("Change the password (empty = remove it)"));
                        }
                        ui.add_enabled(
                            creating || f.change_password || !f.has_password,
                            egui::TextEdit::singleline(&mut f.password).password(true).desired_width(280.0).hint_text(crate::i18n::t("No password")),
                        );
                        if !creating && !f.has_password && !f.password.is_empty() {
                            f.change_password = true;
                        }
                        label(ui, crate::i18n::t("SLOTS"));
                        ui.horizontal(|ui| {
                            let mut unlimited = f.max_clients == 0;
                            if ui.checkbox(&mut unlimited, crate::i18n::t("Unlimited")).changed() {
                                f.max_clients = if unlimited { 0 } else { 10 };
                            }
                            if !unlimited {
                                ui.add(egui::DragValue::new(&mut f.max_clients).range(1..=512).suffix(crate::i18n::t(" people")));
                            }
                        });
                        }
                        label(ui, crate::i18n::t("WHO CAN SEE THIS ROOM"));
                        if can_hide {
                            ui.label(
                                RichText::new(crate::i18n::t("Nobody ticked = everyone. People outside these groups don't see the room at all."))
                                    .size(12.0)
                                    .color(DIM()),
                            );
                            for g in &groups {
                                let mut on = f.visible_to.contains(&g.id);
                                if ui.checkbox(&mut on, &g.name).changed() {
                                    if on {
                                        f.visible_to.push(g.id);
                                    } else {
                                        f.visible_to.retain(|x| *x != g.id);
                                    }
                                }
                            }
                        } else {
                            ui.label(RichText::new(crate::i18n::t("Only SUPERADMIN can hide rooms from groups.")).color(DIM()));
                        }
                        if f.kind == RoomKind::Files {
                            label(ui, crate::i18n::t("WHO CAN UPLOAD FILES"));
                            ui.label(
                                RichText::new(crate::i18n::t("Nobody ticked = everyone who sees the room. Everyone who sees it can download. Groups with \"Upload to every file room\" can always upload."))
                                    .size(12.0)
                                    .color(DIM()),
                            );
                            for g in &groups {
                                let mut on = f.upload_to.contains(&g.id);
                                if ui.checkbox(&mut on, &g.name).changed() {
                                    if on {
                                        f.upload_to.push(g.id);
                                    } else {
                                        f.upload_to.retain(|x| *x != g.id);
                                    }
                                }
                            }
                        }
                    }
                    RoomTab::Posting => posting_tab(ui, &mut f, &groups),
                    RoomTab::Spacer => {
                        heading(ui, crate::i18n::t("Spacer"), crate::i18n::t("A line of text between rooms. Nobody can join it."));
                        ui.horizontal(|ui| {
                            for (pre, name) in [("[cspacer]", "Centre"), ("[lspacer]", "Left"), ("[rspacer]", "Right"), ("[*spacer]", "Repeat")] {
                                if ui.button(crate::i18n::t(name)).clicked() {
                                    let text = spacer_kind(&f.name).map(|(_, t)| t.to_string()).unwrap_or_else(|| f.name.clone());
                                    f.name = format!("{pre}{text}");
                                    f.kind = RoomKind::Voice;
                                }
                            }
                        });
                        label(ui, crate::i18n::t("VARIABLES (the server fills them in)"));
                        egui::Grid::new("vars").num_columns(2).spacing(vec2(14.0, 3.0)).show(ui, |ui| {
                            for (v, d) in [
                                ("{online}", "people online"),
                                ("{max}", "slots"),
                                ("{name}", "server name"),
                                ("{ip}", "server address"),
                                ("{uptime}", "time since start"),
                                ("{time}", "server clock"),
                                ("{rotate:A|B|C}", "messages that take turns"),
                            ] {
                                if ui.add(egui::Button::new(RichText::new(v).monospace()).frame(false)).on_hover_text(crate::i18n::t("Add")).clicked() {
                                    if spacer_kind(&f.name).is_none() {
                                        f.name = format!("[cspacer]{}", f.name);
                                    }
                                    f.name.push_str(v);
                                }
                                ui.label(RichText::new(crate::i18n::t(d)).color(DIM()));
                                ui.end_row();
                            }
                        });
                        label(ui, crate::i18n::t("ROTATING MESSAGES CHANGE EVERY"));
                        ui.add(egui::DragValue::new(&mut f.rotate_secs).range(1..=3600).suffix(" s"));
                        if is_spacer {
                            label(ui, crate::i18n::t("EXAMPLE"));
                            ui.label(RichText::new("[cspacer]{rotate:Welcome!|Rules in #info|{online}/{max} online}").monospace().size(11.5).color(DIM()));
                        }
                    }
                }
            });
                let (ok, no) = footer(
                    ui,
                    if creating {
                        crate::i18n::t("Create room")
                    } else {
                        crate::i18n::t("Save")
                    },
                    crate::i18n::t("Cancel"),
                    !f.name.trim().is_empty(),
                );
                save = ok;
                cancel = no;
                if let Some(id) = f.edit {
                    if rooms {
                        ui.add_space(-32.0);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Max), |ui| {
                            if f.confirm_delete {
                                let b = egui::Button::new(
                                    RichText::new(crate::i18n::t("Yes, delete"))
                                        .color(Color32::WHITE),
                                )
                                .fill(RED());
                                if ui.add(b).clicked() {
                                    acts.push(Action::DeleteChannel(id));
                                    cancel = true;
                                }
                                ui.label(
                                    RichText::new(crate::i18n::t(
                                        "Delete the room and everything inside?",
                                    ))
                                    .color(RED()),
                                );
                            } else if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(crate::i18n::t("Delete room")).color(RED()),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                f.confirm_delete = true;
                            }
                        });
                    }
                }
            },
        );
        f.tab = tab;
        if save {
            self.room_form = Some(f);
            acts.push(Action::SubmitChannel);
        } else if !(out.close || cancel) {
            self.room_form = Some(f);
        }
    }
}

/// Colours for tags and cards.
pub const SWATCHES: [[u8; 3]; 10] = [
    [55, 142, 240],
    [51, 171, 132],
    [232, 163, 61],
    [227, 72, 80],
    [155, 95, 220],
    [230, 110, 180],
    [40, 180, 200],
    [130, 170, 60],
    [120, 130, 145],
    [200, 120, 70],
];

/// A row of colour dots; `None` = no colour.
pub fn swatches(ui: &mut egui::Ui, value: &mut Option<[u8; 3]>, allow_none: bool) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        if allow_none {
            let (r, resp) = ui.allocate_exact_size(vec2(20.0, 20.0), egui::Sense::click());
            ui.painter()
                .circle_stroke(r.center(), 8.0, egui::Stroke::new(1.5_f32, DIM()));
            ui.painter().line_segment(
                [r.center() + vec2(-5.0, 5.0), r.center() + vec2(5.0, -5.0)],
                egui::Stroke::new(1.5_f32, DIM()),
            );
            if value.is_none() {
                ui.painter()
                    .circle_stroke(r.center(), 10.0, egui::Stroke::new(2.0_f32, TEXT()));
            }
            if resp.on_hover_text(crate::i18n::t("No colour")).clicked() {
                *value = None;
            }
        }
        for c in SWATCHES {
            let (r, resp) = ui.allocate_exact_size(vec2(20.0, 20.0), egui::Sense::click());
            ui.painter()
                .circle_filled(r.center(), 8.0, Color32::from_rgb(c[0], c[1], c[2]));
            if *value == Some(c) {
                ui.painter()
                    .circle_stroke(r.center(), 10.0, egui::Stroke::new(2.0_f32, TEXT()));
            }
            if resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                *value = Some(c);
            }
        }
    });
}

fn group_boxes(ui: &mut egui::Ui, list: &mut Vec<u32>, groups: &[GroupInfo]) {
    ui.horizontal_wrapped(|ui| {
        for g in groups {
            let mut on = list.contains(&g.id);
            if ui.checkbox(&mut on, &g.name).changed() {
                if on {
                    list.push(g.id);
                } else {
                    list.retain(|x| *x != g.id);
                }
            }
        }
    });
}

/// Forum / announcement settings.
fn posting_tab(ui: &mut egui::Ui, f: &mut RoomForm, groups: &[GroupInfo]) {
    let forum = f.kind == RoomKind::Forum;
    if forum {
        heading(
            ui,
            crate::i18n::t("Forum"),
            crate::i18n::t("Rules on top, tags, order of posts and who may post or reply."),
        );
    } else {
        heading(
            ui,
            crate::i18n::t("Announcements"),
            crate::i18n::t("Who posts here and what readers can do."),
        );
    }
    let o = &mut f.opts;
    label(
        ui,
        if forum {
            crate::i18n::t("GUIDELINES (shown above the posts)")
        } else {
            crate::i18n::t("PINNED NOTE (shown above the cards)")
        },
    );
    ui.add(
        egui::TextEdit::multiline(&mut o.guidelines)
            .desired_rows(4)
            .desired_width(f32::INFINITY)
            .hint_text(crate::i18n::t(
                "**Bold**, *italic*, - lists, <#room> links… same as in posts",
            )),
    );
    if forum {
        label(ui, crate::i18n::t("TAGS"));
        let mut remove = None;
        for (i, t) in o.tags.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut t.emoji)
                        .desired_width(28.0)
                        .hint_text("🏷"),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut t.name)
                        .desired_width(150.0)
                        .hint_text(crate::i18n::t("Tag name")),
                );
                swatches(ui, &mut t.color, true);
                if ui
                    .add(egui::Button::new(RichText::new("×").color(RED())).frame(false))
                    .on_hover_text(crate::i18n::t("Remove"))
                    .clicked()
                {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            o.tags.remove(i);
        }
        ui.horizontal(|ui| {
            if o.tags.len() < 24
                && ui
                    .button(format!("+ {}", crate::i18n::t("Add tag")))
                    .clicked()
            {
                o.tags.push(ForumTag {
                    id: 0,
                    name: String::new(),
                    emoji: String::new(),
                    color: Some(SWATCHES[o.tags.len() % SWATCHES.len()]),
                });
            }
            for (e, n) in [
                ("❓", "Question"),
                ("💡", "Idea"),
                ("🐞", "Bug"),
                ("🎬", "Clip"),
                ("📢", "News"),
                ("🏆", "Highlight"),
                ("🛠", "Guide"),
            ] {
                if o.tags.iter().any(|t| t.name == crate::i18n::t(n)) || o.tags.len() >= 24 {
                    continue;
                }
                {
                    if ui
                        .small_button(format!("{e} {}", crate::i18n::t(n)))
                        .on_hover_text(crate::i18n::t("Add this tag"))
                        .clicked()
                    {
                        o.tags.push(ForumTag {
                            id: 0,
                            name: crate::i18n::t(n).to_string(),
                            emoji: e.into(),
                            color: Some(SWATCHES[o.tags.len() % SWATCHES.len()]),
                        });
                    }
                }
            }
        });
        ui.checkbox(
            &mut o.require_tag,
            crate::i18n::t("A post needs at least one tag"),
        );
        label(ui, crate::i18n::t("SHOW POSTS BY"));
        ui.horizontal(|ui| {
            ui.radio_value(
                &mut o.sort,
                ForumSort::Activity,
                crate::i18n::t("Latest activity"),
            );
            ui.radio_value(&mut o.sort, ForumSort::Newest, crate::i18n::t("Newest"));
            ui.radio_value(
                &mut o.sort,
                ForumSort::MostReplies,
                crate::i18n::t("Most replies"),
            );
        });
        label(
            ui,
            crate::i18n::t("WHO CAN START POSTS (none ticked = everyone)"),
        );
        group_boxes(ui, &mut o.post_to, groups);
        label(ui, crate::i18n::t("WHO CAN REPLY (none ticked = everyone)"));
        group_boxes(ui, &mut o.reply_to, groups);
        ui.label(
            RichText::new(crate::i18n::t(
                "Moderators can always post, reply, pin and close posts.",
            ))
            .size(11.5)
            .color(FAINT()),
        );
    } else {
        label(ui, crate::i18n::t("WHO CAN POST"));
        ui.label(RichText::new(crate::i18n::t("Groups with \"Post announcements\" can always post. Tick more groups to let them post here too.")).size(11.5).color(DIM()));
        group_boxes(ui, &mut o.post_to, groups);
        label(ui, crate::i18n::t("READERS"));
        let mut reactions = !o.no_reactions;
        if ui
            .checkbox(&mut reactions, crate::i18n::t("Readers can react to cards"))
            .changed()
        {
            o.no_reactions = !reactions;
        }
    }
}
