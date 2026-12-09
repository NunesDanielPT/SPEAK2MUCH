//! Server settings for admins: look of the server card, groups and their
//! permissions, members and their groups, bans.
#![allow(deprecated)]

use super::app::*;
use super::icons::{self, Icon};
use super::shell::{self, footer, heading, label};
use super::theme::{self, *};
use eframe::egui::{self, pos2, vec2, Color32, Rect, RichText, Rounding, Sense, Stroke};
use s2m_proto::*;

/// Permissions shown in sections in the group editor.
const PERM_SECTIONS: [(&str, &[u32]); 4] = [
    (
        "ROOMS",
        &[
            PERM_TEMP_ROOMS,
            PERM_ROOMS,
            PERM_REORDER_ROOMS,
            PERM_ROOM_VISIBILITY,
            PERM_FILE_ROOMS,
            PERM_FILES_ANYWHERE,
        ],
    ),
    (
        "PEOPLE",
        &[
            PERM_MOVE,
            PERM_KICK,
            PERM_BAN,
            PERM_ASSIGN_GROUPS,
            PERM_PLAYER_DETAILS,
            PERM_SEE_JOINS,
        ],
    ),
    (
        "CHAT AND POSTS",
        &[
            PERM_SERVER_CHAT,
            PERM_ANNOUNCE,
            PERM_MODERATE_POSTS,
            PERM_CLEAR_CHAT,
        ],
    ),
    ("SERVER", &[PERM_SERVER, PERM_SLOTS, PERM_GROUPS]),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AdminTab {
    Overview,
    Rules,
    Groups,
    Members,
    Bans,
}

pub struct AdminView {
    pub tab: AdminTab,
    pub draft: ServerSettings,
    pub tags: String,
    pub group: Option<GroupInfo>,
    pub filter: String,
    pub member: Option<String>,
}

impl AdminView {
    pub fn new(tab: AdminTab, s: Option<&Session>) -> Self {
        let draft = s.map(|s| s.settings.clone()).unwrap_or_default();
        Self {
            tab,
            tags: draft.tags.join(", "),
            draft,
            group: None,
            filter: String::new(),
            member: None,
        }
    }
}

fn ago(ts: u64) -> String {
    let d = unix_now().saturating_sub(ts);
    match d {
        0..=59 => crate::i18n::t("just now").to_string(),
        60..=3599 => crate::tr!("{} min ago", d / 60),
        3600..=86399 => crate::tr!("{} h ago", d / 3600),
        _ => crate::tr!("{} days ago", d / 86400),
    }
}

/// Small group badge: icon (if any) + name in the group's colour.
pub fn group_chip(ui: &mut egui::Ui, app_tex: Option<egui::TextureId>, g: &GroupInfo) {
    let col = g
        .color
        .map(|c| Color32::from_rgb(c[0], c[1], c[2]))
        .unwrap_or(DIM());
    egui::Frame::none()
        .stroke(Stroke::new(1.0_f32, col.linear_multiply(0.6)))
        .rounding(Rounding::same(3.0))
        .inner_margin(egui::Margin::symmetric(5.0, 1.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                if let Some(t) = app_tex {
                    ui.add(egui::Image::new((t, vec2(12.0, 12.0))));
                }
                ui.label(RichText::new(&g.name).size(10.5).color(col));
            });
        });
}

impl App {
    pub fn group_tex(&mut self, ctx: &egui::Context, g: &GroupInfo) -> Option<egui::TextureId> {
        let key = self.sess.as_ref()?.key.clone();
        g.icon
            .as_ref()
            .and_then(|h| self.dir.tex(ctx, &key, h))
            .map(|(t, _)| t)
    }

    pub fn admin_window(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        let Some(mut v) = self.admin.take() else {
            return;
        };
        let Some(sess) = self.sess.as_ref() else {
            return;
        };
        let perms = sess.perms();
        let has = |f: u32| perms & f != 0;
        let mut nav: Vec<(AdminTab, Icon, &str)> = vec![];
        if has(PERM_SERVER) {
            nav.push((AdminTab::Overview, Icon::Server, crate::i18n::t("Server")));
            nav.push((
                AdminTab::Rules,
                Icon::Check,
                crate::i18n::t("Rules to enter"),
            ));
        }
        if has(PERM_GROUPS) {
            nav.push((AdminTab::Groups, Icon::Shield, crate::i18n::t("Groups")));
        }
        if has(PERM_ASSIGN_GROUPS) {
            nav.push((AdminTab::Members, Icon::User, crate::i18n::t("Members")));
        }
        if has(PERM_BAN) {
            nav.push((AdminTab::Bans, Icon::Lock, crate::i18n::t("Bans")));
        }
        if nav.is_empty() {
            return;
        }
        if !nav.iter().any(|n| n.0 == v.tab) {
            v.tab = nav[0].0;
        }
        let name = sess.server_name.clone();
        let mut tab = v.tab;
        let mut close = false;
        let out = shell::shell(
            ctx,
            "server_admin",
            &name,
            crate::i18n::t("Server settings"),
            &nav,
            &mut tab,
            |ui, tab| match tab {
                AdminTab::Overview => self.admin_overview(ui, &mut v, &mut close),
                AdminTab::Rules => self.admin_rules(ui, &mut v, &mut close),
                AdminTab::Groups => self.admin_groups(ui, &mut v),
                AdminTab::Members => self.admin_members(ui, &mut v),
                AdminTab::Bans => self.admin_bans(ui, acts),
            },
        );
        v.tab = tab;
        if !(out.close || close) {
            self.admin = Some(v);
        }
    }

    fn admin_overview(&mut self, ui: &mut egui::Ui, v: &mut AdminView, close: &mut bool) {
        let slots = self
            .sess
            .as_ref()
            .map(|s| s.can(PERM_SLOTS))
            .unwrap_or(false);
        heading(
            ui,
            crate::i18n::t("Server"),
            crate::i18n::t("What everyone sees on their server list and when they come in."),
        );
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height(ui.available_height() - 60.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width() - 8.0);
                ui.columns(2, |c| {
                    label(&mut c[0], crate::i18n::t("NAME"));
                    c[0].add(
                        egui::TextEdit::singleline(&mut v.draft.name)
                            .char_limit(60)
                            .desired_width(f32::INFINITY),
                    );
                    label(&mut c[0], crate::i18n::t("TAGS (comma separated, up to 6)"));
                    c[0].add(
                        egui::TextEdit::singleline(&mut v.tags)
                            .hint_text("EN, Gaming, CS2")
                            .desired_width(f32::INFINITY),
                    );
                    label(&mut c[1], crate::i18n::t("SLOTS"));
                    c[1].add_enabled(
                        slots,
                        egui::DragValue::new(&mut v.draft.max_clients).range(1..=1024),
                    );
                    if !slots {
                        c[1].label(
                            RichText::new(crate::i18n::t("Only SUPERADMIN changes slots"))
                                .size(11.0)
                                .color(FAINT()),
                        );
                    }
                    label(&mut c[1], crate::i18n::t("LIVE THROUGH THE SERVER"));
                    c[1].horizontal(|ui| {
                        theme::toggle(ui, &mut v.draft.relay, ACCENT());
                        ui.label(
                            RichText::new(crate::i18n::t("when a direct connection fails"))
                                .size(12.0)
                                .color(DIM()),
                        );
                    });
                });
                label(
                    ui,
                    crate::i18n::t("DESCRIPTION (2 lines on the server card)"),
                );
                ui.add(
                    egui::TextEdit::multiline(&mut v.draft.description)
                        .desired_rows(2)
                        .char_limit(300)
                        .desired_width(f32::INFINITY),
                );
                label(
                    ui,
                    crate::i18n::t("WELCOME MESSAGE (on top of the server chat)"),
                );
                ui.add(
                    egui::TextEdit::multiline(&mut v.draft.welcome_message)
                        .desired_rows(2)
                        .char_limit(500)
                        .desired_width(f32::INFINITY),
                );
                ui.columns(2, |c| {
                    label(&mut c[0], crate::i18n::t("LOGO"));
                    let mut logo = v.draft.logo.clone();
                    self.image_field(
                        &mut c[0],
                        AssetPurpose::ServerLogo,
                        &mut logo,
                        vec2(72.0, 72.0),
                        crate::i18n::t("Default"),
                    );
                    v.draft.logo = logo;
                    label(&mut c[1], crate::i18n::t("BANNER (animated GIF or WebP)"));
                    let mut banner = v.draft.banner.clone();
                    self.image_field(
                        &mut c[1],
                        AssetPurpose::ServerBanner,
                        &mut banner,
                        vec2(200.0, 67.0),
                        crate::i18n::t("No banner"),
                    );
                    v.draft.banner = banner;
                    c[1].label(
                        RichText::new(crate::i18n::t("Best size: 1500 × 500 px (3:1)."))
                            .size(11.0)
                            .color(FAINT()),
                    );
                });
            });
        let (save, cancel) = footer(
            ui,
            crate::i18n::t("Save"),
            crate::i18n::t("Close"),
            !v.draft.name.trim().is_empty(),
        );
        if save {
            v.draft.tags = v
                .tags
                .split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect();
            self.send(ClientMsg::UpdateServer(v.draft.clone()));
        }
        if cancel {
            *close = true;
        }
    }

    /// "Read the rules, then accept": the rules gate.
    fn admin_rules(&mut self, ui: &mut egui::Ui, v: &mut AdminView, close: &mut bool) {
        let Some(s) = self.sess.as_ref() else { return };
        let mut rooms: Vec<(u32, String, RoomKind)> = s
            .channels
            .values()
            .filter(|c| c.kind == RoomKind::Info || c.kind == RoomKind::Text)
            .map(|c| (c.id, c.shown().to_string(), c.kind))
            .collect();
        rooms.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
        let groups: Vec<GroupInfo> = s
            .groups
            .iter()
            .filter(|g| g.id != GROUP_NEWCOMER && g.id != GROUP_SUPERADMIN)
            .cloned()
            .collect();
        heading(ui, crate::i18n::t("Rules to enter"), crate::i18n::t("New people read the rules and click Accept before they see the rest of the server."));
        egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 60.0).show(ui, |ui| {
            ui.set_width(ui.available_width() - 8.0);
            let g = &mut v.draft.gate;
            ui.horizontal(|ui| {
                theme::toggle(ui, &mut g.enabled, ACCENT());
                ui.label(RichText::new(crate::i18n::t("Ask new people to accept the rules")).size(14.0).color(TEXT()));
            });
            ui.add_space(4.0);
            egui::Frame::none().fill(CARD()).rounding(Rounding::same(5.0)).inner_margin(egui::Margin::same(10.0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                for (i, t) in [
                    "Someone new joins: they get the NEWCOMER group, which can't do anything.",
                    "They see only the lobby and the rules room (or every room blurred and locked).",
                    "They read the rules and click the button: NEWCOMER goes, the group you pick below comes.",
                    "People who were already here are not asked. You can also give or take groups in Members.",
                ]
                .iter()
                .enumerate()
                {
                    ui.label(RichText::new(format!("{}. {}", i + 1, crate::i18n::t(t))).size(12.0).color(DIM()));
                }
            });
            label(ui, crate::i18n::t("RULES ROOM"));
            if rooms.is_empty() {
                ui.label(RichText::new(crate::i18n::t("Create an announcement room (for example \"rules\") and write the rules in it first.")).size(12.0).color(AMBER()));
            }
            let current = g.room.and_then(|r| rooms.iter().find(|x| x.0 == r)).map(|x| x.1.clone()).unwrap_or_else(|| crate::i18n::t("Pick a room").to_string());
            egui::ComboBox::from_id_source("gate_room").selected_text(current).width(260.0).show_ui(ui, |ui| {
                for (id, name, kind) in &rooms {
                    let tag = if *kind == RoomKind::Info { crate::i18n::t("announcements") } else { crate::i18n::t("text") };
                    ui.selectable_value(&mut g.room, Some(*id), format!("{name}  ·  {tag}"));
                }
            });
            label(ui, crate::i18n::t("WHEN THEY ACCEPT, THEY GET THE GROUP"));
            let cur = groups.iter().find(|x| x.id == g.accept_group).map(|x| x.name.clone()).unwrap_or_else(|| "USER".into());
            egui::ComboBox::from_id_source("gate_group").selected_text(cur).width(260.0).show_ui(ui, |ui| {
                for gr in &groups {
                    ui.selectable_value(&mut g.accept_group, gr.id, &gr.name);
                }
            });
            label(ui, crate::i18n::t("BEFORE ACCEPTING, THE OTHER ROOMS ARE"));
            ui.radio_value(&mut g.style, GateStyle::Hide, crate::i18n::t("Hidden: only the lobby and the rules room are there"));
            ui.radio_value(&mut g.style, GateStyle::Blur, crate::i18n::t("Blurred and locked: they see that there is more"));
            label(ui, crate::i18n::t("TEXT OF THE BUTTON"));
            ui.add(egui::TextEdit::singleline(&mut g.button).char_limit(40).hint_text(crate::i18n::t("I accept the rules")).desired_width(260.0));
        });
        let ok = !v.draft.gate.enabled || v.draft.gate.room.is_some();
        let (save, cancel) = footer(
            ui,
            crate::i18n::t("Save"),
            crate::i18n::t("Close"),
            ok && !v.draft.name.trim().is_empty(),
        );
        if !ok {
            ui.label(
                RichText::new(crate::i18n::t("Pick the rules room first."))
                    .size(11.5)
                    .color(FAINT()),
            );
        }
        if save {
            v.draft.tags = v
                .tags
                .split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect();
            self.send(ClientMsg::UpdateServer(v.draft.clone()));
        }
        if cancel {
            *close = true;
        }
    }

    fn admin_groups(&mut self, ui: &mut egui::Ui, v: &mut AdminView) {
        let groups = self
            .sess
            .as_ref()
            .map(|s| s.groups.clone())
            .unwrap_or_default();
        heading(
            ui,
            crate::i18n::t("Groups"),
            crate::i18n::t(
                "Who can do what. People can be in several groups: the highest level wins.",
            ),
        );
        let w = ui.available_width();
        let h = ui.available_height();
        ui.horizontal_top(|ui| {
            // list
            ui.vertical(|ui| {
                ui.set_width(220.0);
                egui::ScrollArea::vertical()
                    .id_source("glist")
                    .max_height(h - 50.0)
                    .show(ui, |ui| {
                        for g in &groups {
                            let sel = v.group.as_ref().map(|x| x.id == g.id).unwrap_or(false);
                            let (r, resp) =
                                ui.allocate_exact_size(vec2(210.0, 34.0), Sense::click());
                            if sel || resp.hovered() {
                                ui.painter().rect_filled(
                                    r,
                                    Rounding::same(3.0),
                                    if sel { ACCENT_BG() } else { CARD_HI() },
                                );
                            }
                            let tex = self.group_tex(ui.ctx(), g);
                            let ir = Rect::from_center_size(
                                pos2(r.left() + 16.0, r.center().y),
                                vec2(16.0, 16.0),
                            );
                            match tex {
                                Some(t) => {
                                    ui.painter().image(
                                        t,
                                        ir,
                                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                        Color32::WHITE,
                                    );
                                }
                                None => icons::paint(ui.painter(), ir, Icon::Shield, FAINT()),
                            }
                            let col = g
                                .color
                                .map(|c| Color32::from_rgb(c[0], c[1], c[2]))
                                .unwrap_or(TEXT());
                            ui.painter().text(
                                pos2(r.left() + 32.0, r.center().y),
                                egui::Align2::LEFT_CENTER,
                                &g.name,
                                egui::FontId::proportional(13.0),
                                col,
                            );
                            ui.painter().text(
                                pos2(r.right() - 8.0, r.center().y),
                                egui::Align2::RIGHT_CENTER,
                                crate::tr!("level {}", g.power),
                                egui::FontId::proportional(10.5),
                                FAINT(),
                            );
                            if resp.clicked() {
                                v.group = Some(g.clone());
                            }
                        }
                    });
                if ui
                    .button(format!("+ {}", crate::i18n::t("New group")))
                    .clicked()
                {
                    v.group = Some(GroupInfo {
                        id: 0,
                        name: crate::i18n::t("New group").into(),
                        power: 30,
                        perms: 0,
                        ..Default::default()
                    });
                }
            });
            ui.separator();
            // editor
            ui.vertical(|ui| {
                ui.set_width(w - 250.0);
                let Some(g) = v.group.as_mut() else {
                    ui.add_space(40.0);
                    ui.label(
                        RichText::new(crate::i18n::t("Pick a group to edit it.")).color(DIM()),
                    );
                    return;
                };
                let locked = g.id == GROUP_SUPERADMIN;
                egui::ScrollArea::vertical()
                    .id_source("gedit")
                    .max_height(h - 50.0)
                    .show(ui, |ui| {
                        label(ui, crate::i18n::t("NAME"));
                        ui.add(egui::TextEdit::singleline(&mut g.name).char_limit(24));
                        label(ui, crate::i18n::t("ICON (shown next to names)"));
                        let mut icon = g.icon.clone();
                        self.image_field(
                            ui,
                            AssetPurpose::GroupIcon,
                            &mut icon,
                            vec2(32.0, 32.0),
                            "",
                        );
                        g.icon = icon;
                        label(ui, crate::i18n::t("NAME COLOUR"));
                        ui.horizontal(|ui| {
                            let mut on = g.color.is_some();
                            if ui
                                .checkbox(&mut on, crate::i18n::t("Use a colour"))
                                .changed()
                            {
                                g.color = on.then_some([227, 72, 80]);
                            }
                            if let Some(c) = g.color.as_mut() {
                                ui.color_edit_button_srgb(c);
                            }
                        });
                        label(
                            ui,
                            crate::i18n::t("LEVEL (higher acts on lower, never the other way)"),
                        );
                        ui.add_enabled(!locked, egui::Slider::new(&mut g.power, 1..=99));
                        label(ui, crate::i18n::t("PERMISSIONS"));
                        for (section, flags) in PERM_SECTIONS {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(crate::i18n::t(section))
                                    .size(11.0)
                                    .strong()
                                    .color(DIM()),
                            );
                            for flag in flags {
                                let text = PERM_LABELS
                                    .iter()
                                    .find(|(f, _)| f == flag)
                                    .map(|(_, t)| *t)
                                    .unwrap_or("");
                                let mut on = g.perms & flag != 0 || locked;
                                if ui
                                    .add_enabled(
                                        !locked,
                                        egui::Checkbox::new(&mut on, crate::i18n::t(text)),
                                    )
                                    .changed()
                                {
                                    if on {
                                        g.perms |= flag;
                                    } else {
                                        g.perms &= !flag;
                                    }
                                }
                            }
                        }
                        if locked {
                            ui.label(
                                RichText::new(crate::i18n::t(
                                    "SUPERADMIN always has every permission.",
                                ))
                                .size(11.5)
                                .color(FAINT()),
                            );
                        }
                    });
                let builtin = g.builtin;
                let gid = g.id;
                let g2 = g.clone();
                ui.horizontal(|ui| {
                    let b = egui::Button::new(
                        RichText::new(crate::i18n::t("Save group")).color(Color32::WHITE),
                    )
                    .fill(ACCENT());
                    if ui.add(b).clicked() {
                        self.send(ClientMsg::SaveGroup(g2));
                        v.group = None;
                    }
                    if gid != 0
                        && !builtin
                        && ui
                            .add(
                                egui::Button::new(
                                    RichText::new(crate::i18n::t("Delete group")).color(RED()),
                                )
                                .frame(false),
                            )
                            .clicked()
                    {
                        self.send(ClientMsg::DeleteGroup { id: gid });
                        v.group = None;
                    }
                });
            });
        });
    }

    fn admin_members(&mut self, ui: &mut egui::Ui, v: &mut AdminView) {
        let Some(sess) = self.sess.as_ref() else {
            return;
        };
        let members = sess.members.clone();
        let groups = sess.groups.clone();
        let my_power = sess.me().map(|m| sess.power_of(m)).unwrap_or(0);
        heading(
            ui,
            crate::i18n::t("Members"),
            crate::i18n::t("Everyone who has been here. Click someone to change their groups."),
        );
        ui.label(
            RichText::new(crate::i18n::t("Someone can be in several groups: they get every permission of all of them, and the highest level counts."))
                .size(11.5)
                .color(FAINT()),
        );
        ui.add(
            egui::TextEdit::singleline(&mut v.filter)
                .hint_text(crate::i18n::t("Search by name"))
                .desired_width(260.0),
        );
        ui.add_space(6.0);
        let f = v.filter.to_lowercase();
        let h = ui.available_height();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height(h)
            .show(ui, |ui| {
                for m in members
                    .iter()
                    .filter(|m| f.is_empty() || m.nickname.to_lowercase().contains(&f))
                {
                    let open = v.member.as_deref() == Some(m.identity.as_str());
                    let resp = egui::Frame::none()
                        .fill(if open { CARD_HI() } else { CARD() })
                        .rounding(Rounding::same(4.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                                ui.painter().circle_filled(
                                    r.center(),
                                    3.5,
                                    if m.online { GREEN() } else { FAINT() },
                                );
                                ui.label(RichText::new(&m.nickname).strong().color(TEXT()));
                                for gid in &m.groups {
                                    if let Some(g) = groups.iter().find(|g| g.id == *gid) {
                                        let t = self.group_tex(ui.ctx(), g);
                                        group_chip(ui, t, g);
                                    }
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let when = if m.online {
                                            crate::i18n::t("online now").to_string()
                                        } else {
                                            ago(m.last_seen)
                                        };
                                        ui.label(RichText::new(when).size(11.0).color(FAINT()));
                                    },
                                );
                            });
                            if open {
                                ui.add_space(4.0);
                                let their = groups
                                    .iter()
                                    .filter(|g| m.groups.contains(&g.id))
                                    .map(|g| g.power)
                                    .max()
                                    .unwrap_or(0);
                                if their >= my_power && my_power < 100 {
                                    ui.label(
                                        RichText::new(crate::i18n::t(
                                            "This person is at your level or above.",
                                        ))
                                        .color(DIM()),
                                    );
                                    return;
                                }
                                ui.horizontal_wrapped(|ui| {
                                    for g in groups.iter().filter(|g| g.id != GROUP_USER) {
                                        let mut on = m.groups.contains(&g.id);
                                        let allowed = g.power < my_power || my_power >= 100;
                                        if ui
                                            .add_enabled(
                                                allowed,
                                                egui::Checkbox::new(&mut on, &g.name),
                                            )
                                            .changed()
                                        {
                                            let mut next: Vec<u32> = m
                                                .groups
                                                .iter()
                                                .copied()
                                                .filter(|x| *x != g.id && *x != GROUP_USER)
                                                .collect();
                                            if on {
                                                next.push(g.id);
                                            }
                                            self.send(ClientMsg::SetGroups {
                                                identity: m.identity.clone(),
                                                groups: next,
                                            });
                                        }
                                    }
                                });
                            }
                        })
                        .response;
                    if resp.interact(Sense::click()).clicked() {
                        v.member = if open { None } else { Some(m.identity.clone()) };
                    }
                    ui.add_space(4.0);
                }
                if members.is_empty() {
                    ui.spinner();
                }
            });
    }

    fn admin_bans(&mut self, ui: &mut egui::Ui, _acts: &mut Vec<Action>) {
        let bans = self
            .sess
            .as_ref()
            .map(|s| s.bans.clone())
            .unwrap_or_default();
        heading(
            ui,
            crate::i18n::t("Bans"),
            crate::i18n::t("Banned people can't come back until the ban ends or you lift it."),
        );
        if bans.is_empty() {
            ui.label(RichText::new(crate::i18n::t("Nobody is banned.")).color(DIM()));
            return;
        }
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for b in bans {
                    egui::Frame::none()
                        .fill(CARD())
                        .rounding(Rounding::same(4.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&b.nickname).strong().color(TEXT()));
                                    let until = match b.until {
                                        Some(u) => crate::tr!(
                                            "until {}",
                                            chrono::DateTime::from_timestamp(u as i64, 0)
                                                .map(|d| d
                                                    .with_timezone(&chrono::Local)
                                                    .format("%d/%m %H:%M")
                                                    .to_string())
                                                .unwrap_or_default()
                                        ),
                                        None => crate::i18n::t("permanent").to_string(),
                                    };
                                    ui.label(
                                        RichText::new(crate::tr!(
                                            "{} · by {} · {}",
                                            until,
                                            b.by,
                                            b.reason
                                        ))
                                        .size(11.5)
                                        .color(DIM()),
                                    );
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button(crate::i18n::t("Lift ban")).clicked() {
                                            self.send(ClientMsg::Unban { id: b.id });
                                        }
                                    },
                                );
                            });
                        });
                    ui.add_space(4.0);
                }
            });
    }
}
