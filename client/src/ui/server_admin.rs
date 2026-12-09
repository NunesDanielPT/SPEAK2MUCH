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
            PERM_INVITE,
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
    (
        "SERVER",
        &[PERM_SERVER, PERM_SLOTS, PERM_GROUPS, PERM_AUDIT, PERM_BOTS],
    ),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AdminTab {
    Overview,
    Rules,
    Groups,
    Members,
    Bans,
    Invites,
    Audit,
    Bots,
}

pub struct AdminView {
    pub tab: AdminTab,
    pub draft: ServerSettings,
    pub tags: String,
    pub group: Option<GroupInfo>,
    pub filter: String,
    pub member: Option<String>,
    /// new invite: hours (0 = never), uses (0 = no limit), room, group
    pub inv: (u32, u32, Option<u32>, Option<u32>),
    pub audit_filter: String,
    /// new bot: name and group
    pub bot: (String, Option<u32>),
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
            inv: (24, 0, None, None),
            audit_filter: String::new(),
            bot: (String::new(), None),
        }
    }
}

fn audit_label(k: AuditKind) -> &'static str {
    use AuditKind::*;
    crate::i18n::t(match k {
        Kick => "removed from the server",
        KickFromRoom => "kicked from a room",
        Ban => "banned",
        Unban => "lifted a ban",
        Move => "moved",
        RoomCreated => "created a room",
        RoomEdited => "changed a room",
        RoomDeleted => "deleted a room",
        ChatCleared => "cleared a chat",
        MessageDeleted => "deleted a message",
        GroupsGiven => "changed groups of",
        GroupSaved => "edited a group",
        GroupDeleted => "deleted a group",
        BotCreated => "created a bot",
        BotDeleted => "removed a bot",
        SettingsChanged => "changed the server settings",
        InviteCreated => "created an invite link",
        InviteRevoked => "removed an invite link",
        JoinedByInvite => "joined with an invite",
        Backup => "made a backup",
        PrivilegeKey => "used the privilege key",
    })
}

fn audit_colour(k: AuditKind) -> Color32 {
    use AuditKind::*;
    match k {
        Kick | KickFromRoom | Ban | RoomDeleted | ChatCleared | MessageDeleted | GroupDeleted => {
            RED()
        }
        Unban | JoinedByInvite | Backup | InviteCreated => GREEN(),
        _ => ACCENT(),
    }
}

fn ago(ts: u64) -> String {
    if ts == 0 {
        // never came in (a bot that hasn't connected yet)
        return crate::i18n::t("never").to_string();
    }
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
        if has(PERM_INVITE) {
            nav.push((
                AdminTab::Invites,
                Icon::Link,
                crate::i18n::t("Invite links"),
            ));
        }
        if has(PERM_AUDIT) {
            nav.push((AdminTab::Audit, Icon::List, crate::i18n::t("Audit log")));
        }
        if has(PERM_BOTS) {
            nav.push((AdminTab::Bots, Icon::Gamepad, crate::i18n::t("Bots")));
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
                AdminTab::Invites => self.admin_invites(ui, &mut v),
                AdminTab::Audit => self.admin_audit(ui, &mut v),
                AdminTab::Bots => self.admin_bots(ui, &mut v),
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
                self.default_room_field(ui);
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

    /// Which voice room people land in when they connect (saved at once).
    fn default_room_field(&mut self, ui: &mut egui::Ui) {
        let Some(s) = self.sess.as_ref() else {
            return;
        };
        let current = s.default_channel();
        let mut rooms: Vec<(u32, String, String)> = s
            .channels
            .values()
            .filter(|c| {
                c.kind == RoomKind::Voice
                    && !c.has_password
                    && c.visible_to.is_empty()
                    && !c.opts.no_entry
                    && !c.opts.afk
                    && spacer_kind(&c.name).is_none()
            })
            .map(|c| {
                let name = if c.icon.is_empty() {
                    c.shown().to_string()
                } else {
                    format!("{}  {}", c.icon, c.shown())
                };
                (c.id, name, c.shown().to_lowercase())
            })
            .collect();
        rooms.sort_by(|a, b| a.2.cmp(&b.2));
        let shown = s
            .channels
            .get(&current)
            .map(|c| c.shown().to_string())
            .unwrap_or_else(|| "?".into());
        label(ui, crate::i18n::t("ROOM PEOPLE START IN"));
        let mut pick = current;
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_source("default_room")
                .selected_text(shown)
                .width(260.0)
                .show_ui(ui, |ui| {
                    for (id, name, _) in &rooms {
                        ui.selectable_value(&mut pick, *id, name);
                    }
                });
            ui.label(
                RichText::new(crate::i18n::t(
                    "Everyone lands here when they connect. Saved right away.",
                ))
                .size(11.0)
                .color(FAINT()),
            );
        });
        if pick != current {
            self.send(ClientMsg::SetDefaultRoom { channel_id: pick });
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
                        // drag a group up or down to change the order (also the order of
                        // the icons next to people's names)
                        let did = egui::Id::new("group_drag");
                        let mut dragging: Option<usize> = ui.data(|d| d.get_temp(did));
                        let pointer = ui.input(|i| i.pointer.interact_pos());
                        let released = ui.input(|i| i.pointer.any_released());
                        let mut rows: Vec<Rect> = Vec::new();
                        for (gi, g) in groups.iter().enumerate() {
                            let sel = v.group.as_ref().map(|x| x.id == g.id).unwrap_or(false);
                            let (r, resp) =
                                ui.allocate_exact_size(vec2(210.0, 34.0), Sense::click_and_drag());
                            rows.push(r);
                            if resp.drag_started() {
                                dragging = Some(gi);
                            }
                            if resp.hovered() || dragging == Some(gi) {
                                ui.ctx().set_cursor_icon(if dragging.is_some() {
                                    egui::CursorIcon::Grabbing
                                } else {
                                    egui::CursorIcon::Grab
                                });
                            }
                            if dragging == Some(gi) {
                                ui.painter().rect_stroke(
                                    r,
                                    Rounding::same(3.0),
                                    Stroke::new(1.0_f32, self.pal.accent),
                                );
                            }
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
                        // where it would land: a line between rows
                        if let (Some(from), Some(p)) = (dragging, pointer) {
                            let to = rows
                                .iter()
                                .position(|r| p.y < r.center().y)
                                .unwrap_or(rows.len());
                            let y = if to < rows.len() {
                                rows[to].top()
                            } else {
                                rows.last().map(|r| r.bottom()).unwrap_or(0.0)
                            };
                            if let Some(first) = rows.first() {
                                ui.painter().hline(
                                    first.x_range(),
                                    y,
                                    Stroke::new(2.0_f32, self.pal.accent),
                                );
                            }
                            if released {
                                let mut ids: Vec<u32> = groups.iter().map(|g| g.id).collect();
                                let id = ids.remove(from);
                                let to = if to > from { to - 1 } else { to };
                                if to != from {
                                    ids.insert(to.min(ids.len()), id);
                                    self.send(ClientMsg::OrderGroups { ids });
                                }
                                dragging = None;
                            }
                        } else if released {
                            dragging = None;
                        }
                        ui.data_mut(|d| match dragging {
                            Some(x) => d.insert_temp(did, x),
                            None => d.remove::<usize>(did),
                        });
                    });
                ui.label(
                    RichText::new(crate::i18n::t("Drag to change the order"))
                        .size(11.0)
                        .color(FAINT()),
                );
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
                let members = self
                    .sess
                    .as_ref()
                    .map(|s| s.members.clone())
                    .unwrap_or_default();
                let can_assign = self
                    .sess
                    .as_ref()
                    .map(|s| s.can(PERM_ASSIGN_GROUPS))
                    .unwrap_or(false);
                let mut change: Option<(String, String, Vec<u32>, bool)> = None;
                egui::ScrollArea::vertical()
                    .id_source("gedit")
                    .max_height(h - 50.0)
                    .show(ui, |ui| {
                        // who has this group (everyone is USER, so not for that one)
                        if g.id != 0 && g.id != GROUP_USER {
                            let gid = g.id;
                            let mut inside: Vec<&MemberInfo> =
                                members.iter().filter(|m| m.groups.contains(&gid)).collect();
                            inside.sort_by_key(|m| m.nickname.to_lowercase());
                            label(ui, &crate::tr!("PEOPLE IN THIS GROUP ({})", inside.len()));
                            if inside.is_empty() {
                                ui.label(
                                    RichText::new(crate::i18n::t("Nobody yet."))
                                        .size(12.0)
                                        .color(FAINT()),
                                );
                            }
                            ui.horizontal_wrapped(|ui| {
                                for m in &inside {
                                    egui::Frame::none()
                                        .fill(CARD_HI())
                                        .rounding(Rounding::same(10.0))
                                        .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                let (r, _) = ui.allocate_exact_size(
                                                    vec2(8.0, 8.0),
                                                    Sense::hover(),
                                                );
                                                ui.painter().circle_filled(
                                                    r.center(),
                                                    3.5,
                                                    if m.online { GREEN() } else { FAINT() },
                                                );
                                                ui.label(RichText::new(&m.nickname).size(12.5).color(TEXT()));
                                                if can_assign
                                                    && ui
                                                        .add(egui::Button::new(RichText::new("×").size(13.0).color(DIM())).frame(false))
                                                        .on_hover_text(crate::i18n::t("Take this group away"))
                                                        .clicked()
                                                {
                                                    let next: Vec<u32> = m
                                                        .groups
                                                        .iter()
                                                        .copied()
                                                        .filter(|x| *x != gid && *x != GROUP_USER)
                                                        .collect();
                                                    change = Some((
                                                        m.identity.clone(),
                                                        m.nickname.clone(),
                                                        next,
                                                        m.groups.contains(&GROUP_SUPERADMIN),
                                                    ));
                                                }
                                            });
                                        });
                                }
                            });
                            if can_assign {
                                let mut out: Vec<&MemberInfo> =
                                    members.iter().filter(|m| !m.groups.contains(&gid)).collect();
                                out.sort_by_key(|m| m.nickname.to_lowercase());
                                if !out.is_empty() {
                                    egui::ComboBox::from_id_source(("gadd", gid))
                                        .selected_text(format!("+  {}", crate::i18n::t("Add someone")))
                                        .width(220.0)
                                        .show_ui(ui, |ui| {
                                            for m in out {
                                                if ui.selectable_label(false, &m.nickname).clicked() {
                                                    let mut next: Vec<u32> = m
                                                        .groups
                                                        .iter()
                                                        .copied()
                                                        .filter(|x| *x != GROUP_USER)
                                                        .collect();
                                                    next.push(gid);
                                                    change = Some((
                                                        m.identity.clone(),
                                                        m.nickname.clone(),
                                                        next,
                                                        m.groups.contains(&GROUP_SUPERADMIN),
                                                    ));
                                                }
                                            }
                                        });
                                }
                            }
                            ui.add_space(6.0);
                            ui.separator();
                        }
                        label(ui, crate::i18n::t("NAME"));
                        ui.add(egui::TextEdit::singleline(&mut g.name).char_limit(24));
                        label(
                            ui,
                            crate::i18n::t("ICON (shown next to names · best 35 × 35 px, PNG with transparency)"),
                        );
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
                if let Some((identity, name, groups, was_super)) = change {
                    self.give_groups(identity, name, groups, was_super);
                    self.send(ClientMsg::ListMembers);
                }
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
                    // only the name line opens and closes the row (the group boxes
                    // below must get their own clicks)
                    let mut head = Rect::NOTHING;
                    egui::Frame::none()
                        .fill(if open { CARD_HI() } else { CARD() })
                        .rounding(Rounding::same(4.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            head = ui
                                .horizontal(|ui| {
                                    let (r, _) =
                                        ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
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
                                })
                                .response
                                .rect
                                .expand2(vec2(10.0, 6.0));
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
                                            self.give_groups(
                                                m.identity.clone(),
                                                m.nickname.clone(),
                                                next,
                                                m.groups.contains(&GROUP_SUPERADMIN),
                                            );
                                        }
                                    }
                                });
                            }
                        });
                    let row = ui
                        .interact(
                            head,
                            ui.id().with(("member_row", &m.identity)),
                            Sense::click(),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if row.clicked() {
                        v.member = if open { None } else { Some(m.identity.clone()) };
                    }
                    ui.add_space(4.0);
                }
                if members.is_empty() {
                    ui.spinner();
                }
            });
    }

    /// Links that let people in (without the password), maybe into a room and a group.
    fn admin_invites(&mut self, ui: &mut egui::Ui, v: &mut AdminView) {
        let Some(s) = self.sess.as_ref() else { return };
        let addr = s.key.clone();
        let invites = s.invites.clone();
        let can_groups = s.can(PERM_ASSIGN_GROUPS);
        let my_power = s
            .me()
            .map(|m| {
                s.groups
                    .iter()
                    .filter(|g| m.groups.contains(&g.id))
                    .map(|g| g.power)
                    .max()
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        let mut rooms: Vec<(u32, String)> = s
            .channels
            .values()
            .filter(|c| {
                c.kind == RoomKind::Voice
                    && !c.opts.no_entry
                    && c.id != s.default_channel()
                    && spacer_kind(&c.name).is_none()
            })
            .map(|c| (c.id, c.shown().to_string()))
            .collect();
        rooms.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
        let groups: Vec<(u32, String)> = s
            .groups
            .iter()
            .filter(|g| {
                g.id != GROUP_USER
                    && g.id != GROUP_NEWCOMER
                    && (g.power < my_power || my_power >= 100)
            })
            .map(|g| (g.id, g.name.clone()))
            .collect();
        let room_name = |id: u32| {
            rooms
                .iter()
                .find(|r| r.0 == id)
                .map(|r| r.1.clone())
                .unwrap_or_else(|| "?".into())
        };
        let group_name = |id: u32| {
            s.groups
                .iter()
                .find(|g| g.id == id)
                .map(|g| g.name.clone())
                .unwrap_or_else(|| "?".into())
        };
        heading(
            ui,
            crate::i18n::t("Invite links"),
            crate::i18n::t("Share a link: it adds this server to their app and lets them in, even without the server password."),
        );
        let accent = self.pal.accent;
        egui::Frame::none()
            .fill(CARD())
            .rounding(Rounding::same(6.0))
            .inner_margin(egui::Margin::same(12.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(crate::i18n::t("New link"))
                        .strong()
                        .color(TEXT()),
                );
                ui.add_space(4.0);
                egui::Grid::new("inv_form")
                    .num_columns(2)
                    .spacing(vec2(12.0, 8.0))
                    .show(ui, |ui| {
                        ui.label(RichText::new(crate::i18n::t("Valid for")).color(DIM()));
                        theme::pills(
                            ui,
                            &mut v.inv.0,
                            &[
                                (1, "1 h"),
                                (24, crate::i18n::t("1 day")),
                                (168, crate::i18n::t("7 days")),
                                (0, crate::i18n::t("Forever")),
                            ],
                            accent,
                        );
                        ui.end_row();
                        ui.label(RichText::new(crate::i18n::t("How many people")).color(DIM()));
                        theme::pills(
                            ui,
                            &mut v.inv.1,
                            &[
                                (1, "1"),
                                (5, "5"),
                                (25, "25"),
                                (0, crate::i18n::t("No limit")),
                            ],
                            accent,
                        );
                        ui.end_row();
                        ui.label(RichText::new(crate::i18n::t("Start in")).color(DIM()));
                        egui::ComboBox::from_id_salt("inv_room")
                            .selected_text(
                                v.inv
                                    .2
                                    .map(&room_name)
                                    .unwrap_or_else(|| crate::i18n::t("The lobby").to_string()),
                            )
                            .width(220.0)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut v.inv.2,
                                    None,
                                    crate::i18n::t("The lobby"),
                                );
                                for (id, n) in &rooms {
                                    ui.selectable_value(&mut v.inv.2, Some(*id), n);
                                }
                            });
                        ui.end_row();
                        if can_groups {
                            ui.label(RichText::new(crate::i18n::t("Give the group")).color(DIM()));
                            egui::ComboBox::from_id_salt("inv_group")
                                .selected_text(
                                    v.inv
                                        .3
                                        .map(&group_name)
                                        .unwrap_or_else(|| crate::i18n::t("None").to_string()),
                                )
                                .width(220.0)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut v.inv.3, None, crate::i18n::t("None"));
                                    for (id, n) in &groups {
                                        ui.selectable_value(&mut v.inv.3, Some(*id), n);
                                    }
                                });
                            ui.end_row();
                        }
                    });
                ui.add_space(6.0);
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(crate::i18n::t("Create and copy link"))
                                .color(Color32::WHITE),
                        )
                        .fill(accent),
                    )
                    .clicked()
                {
                    self.send(ClientMsg::CreateInvite {
                        hours: v.inv.0,
                        max_uses: v.inv.1,
                        room: v.inv.2,
                        group: v.inv.3,
                    });
                }
            });
        ui.add_space(10.0);
        if invites.is_empty() {
            ui.label(RichText::new(crate::i18n::t("No invite links yet.")).color(DIM()));
            return;
        }
        let mut revoke: Option<String> = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for i in &invites {
                    egui::Frame::none()
                        .fill(CARD())
                        .rounding(Rounding::same(4.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(i.link(&addr))
                                            .monospace()
                                            .size(12.0)
                                            .color(TEXT()),
                                    );
                                    let uses = if i.max_uses == 0 {
                                        crate::tr!("{} used", i.uses)
                                    } else {
                                        crate::tr!("{} of {} used", i.uses, i.max_uses)
                                    };
                                    let ends = if i.expires == 0 {
                                        crate::i18n::t("never expires").to_string()
                                    } else {
                                        crate::tr!(
                                            "until {}",
                                            chrono::DateTime::from_timestamp(i.expires as i64, 0)
                                                .map(|d| d
                                                    .with_timezone(&chrono::Local)
                                                    .format("%d/%m %H:%M")
                                                    .to_string())
                                                .unwrap_or_default()
                                        )
                                    };
                                    let mut extra = vec![uses, ends, crate::tr!("by {}", i.by)];
                                    if let Some(r) = i.room {
                                        extra.push(room_name(r));
                                    }
                                    if let Some(g) = i.group {
                                        extra.push(group_name(g));
                                    }
                                    ui.label(
                                        RichText::new(extra.join(" · ")).size(11.5).color(DIM()),
                                    );
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button(crate::i18n::t("Remove")).clicked() {
                                            revoke = Some(i.code.clone());
                                        }
                                        if ui.button(crate::i18n::t("Copy")).clicked() {
                                            ui.ctx().copy_text(i.link(&addr));
                                        }
                                    },
                                );
                            });
                        });
                    ui.add_space(4.0);
                }
            });
        if let Some(code) = revoke {
            self.send(ClientMsg::RevokeInvite { code });
        }
    }

    /// Who did what: kicks, bans, rooms, groups, settings, invites, backups.
    fn admin_audit(&mut self, ui: &mut egui::Ui, v: &mut AdminView) {
        let Some(s) = self.sess.as_ref() else { return };
        let log = s.audit.clone();
        heading(
            ui,
            crate::i18n::t("Audit log"),
            crate::i18n::t("Everything admins and moderators did, newest first. Only people with this permission see it."),
        );
        let mut backup = false;
        let mut refresh = false;
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut v.audit_filter).hint_text(crate::i18n::t("Filter by name or action…")).desired_width(260.0));
            if ui.button(crate::i18n::t("Refresh")).clicked() {
                refresh = true;
            }
            if ui.button(crate::i18n::t("Back up now")).on_hover_text(crate::i18n::t("Zips everything the server keeps (rooms, groups, chats, files) into its backups folder")).clicked() {
                backup = true;
            }
        });
        ui.add_space(6.0);
        let f = v.audit_filter.trim().to_lowercase();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("audit")
                    .num_columns(4)
                    .striped(true)
                    .spacing(vec2(14.0, 6.0))
                    .show(ui, |ui| {
                        for e in &log {
                            let what = audit_label(e.kind);
                            if !f.is_empty() {
                                let hay = format!("{} {} {} {}", e.who, what, e.target, e.detail)
                                    .to_lowercase();
                                if !hay.contains(&f) {
                                    continue;
                                }
                            }
                            let when = chrono::DateTime::from_timestamp(e.ts as i64, 0)
                                .map(|d| {
                                    d.with_timezone(&chrono::Local)
                                        .format("%d/%m %H:%M")
                                        .to_string()
                                })
                                .unwrap_or_default();
                            ui.label(RichText::new(when).size(11.5).color(FAINT()));
                            ui.label(RichText::new(&e.who).size(12.5).strong().color(TEXT()));
                            ui.label(RichText::new(what).size(12.5).color(audit_colour(e.kind)));
                            let mut t = e.target.clone();
                            if !e.detail.trim().is_empty() {
                                t = format!("{t}  ·  {}", e.detail.trim());
                            }
                            ui.label(RichText::new(t).size(12.0).color(DIM()));
                            ui.end_row();
                        }
                    });
                if log.is_empty() {
                    ui.label(RichText::new(crate::i18n::t("Nothing yet.")).color(DIM()));
                }
            });
        if refresh {
            self.send(ClientMsg::GetAudit);
        }
        if backup {
            self.send(ClientMsg::BackupNow);
            self.toast(crate::i18n::t("Making a backup…"), ToastKind::Info);
        }
    }

    /// Bot accounts: programs that join with a token (music, news, welcomes…).
    fn admin_bots(&mut self, ui: &mut egui::Ui, v: &mut AdminView) {
        let Some(s) = self.sess.as_ref() else { return };
        let bots = s.bots.clone();
        let my_power = s
            .me()
            .map(|m| {
                s.groups
                    .iter()
                    .filter(|g| m.groups.contains(&g.id))
                    .map(|g| g.power)
                    .max()
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        let groups: Vec<(u32, String)> = s
            .groups
            .iter()
            .filter(|g| {
                g.id != GROUP_NEWCOMER
                    && g.id != GROUP_USER
                    && (g.power < my_power || my_power >= 100)
            })
            .map(|g| (g.id, g.name.clone()))
            .collect();
        let all_groups = s.groups.clone();
        let group_name = |id: u32| {
            all_groups
                .iter()
                .find(|g| g.id == id)
                .map(|g| g.name.clone())
                .unwrap_or_default()
        };
        heading(
            ui,
            crate::i18n::t("Bots"),
            crate::i18n::t("Programs that join your server with a token: music, game news, welcomes, anything. They can do what their group allows."),
        );
        let accent = self.pal.accent;
        let mut create = false;
        egui::Frame::none()
            .fill(CARD())
            .rounding(Rounding::same(6.0))
            .inner_margin(egui::Margin::same(12.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut v.bot.0)
                            .hint_text(crate::i18n::t("Bot name, e.g. DJ Monkey"))
                            .desired_width(220.0)
                            .char_limit(32),
                    );
                    egui::ComboBox::from_id_salt("bot_group")
                        .selected_text(v.bot.1.map(&group_name).unwrap_or_else(|| "USER".to_string()))
                        .width(150.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut v.bot.1, None, "USER");
                            for (id, n) in &groups {
                                ui.selectable_value(&mut v.bot.1, Some(*id), n);
                            }
                        });
                    let b = egui::Button::new(RichText::new(crate::i18n::t("Create bot")).color(Color32::WHITE)).fill(accent);
                    if ui.add_enabled(!v.bot.0.trim().is_empty(), b).clicked() {
                        create = true;
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(crate::i18n::t(
                        "The server needs the bot API on (S2M_BOT_PORT). The examples folder of the SPEAK2MUCH repository has a music bot, a game news bot and a welcome bot.",
                    ))
                    .size(11.5)
                    .color(DIM()),
                );
            });
        if create {
            self.send(ClientMsg::CreateBot {
                name: v.bot.0.trim().to_string(),
                group: v.bot.1,
            });
            v.bot.0.clear();
        }
        ui.add_space(10.0);
        if bots.is_empty() {
            ui.label(RichText::new(crate::i18n::t("No bots yet.")).color(DIM()));
            return;
        }
        let mut act: Option<ClientMsg> = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for b in &bots {
                    egui::Frame::none()
                        .fill(CARD())
                        .rounding(Rounding::same(4.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let (r, _) =
                                    ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                                ui.painter().circle_filled(
                                    r.center(),
                                    4.5,
                                    if b.online { GREEN() } else { FAINT() },
                                );
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&b.name).strong().color(TEXT()));
                                    let g: Vec<String> =
                                        b.groups.iter().map(|g| group_name(*g)).collect();
                                    ui.label(
                                        RichText::new(format!(
                                            "{} · {} · {}",
                                            if b.online {
                                                crate::i18n::t("online")
                                            } else {
                                                crate::i18n::t("offline")
                                            },
                                            g.join(", "),
                                            crate::tr!("by {}", b.by)
                                        ))
                                        .size(11.5)
                                        .color(DIM()),
                                    );
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .button(
                                                RichText::new(crate::i18n::t("Remove"))
                                                    .color(RED()),
                                            )
                                            .clicked()
                                        {
                                            act = Some(ClientMsg::DeleteBot { id: b.id });
                                        }
                                        if ui
                                            .button(crate::i18n::t("New token"))
                                            .on_hover_text(crate::i18n::t(
                                                "The old token stops working",
                                            ))
                                            .clicked()
                                        {
                                            act = Some(ClientMsg::ResetBotToken { id: b.id });
                                        }
                                    },
                                );
                            });
                        });
                    ui.add_space(4.0);
                }
            });
        if let Some(m) = act {
            self.send(m);
        }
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

#[cfg(test)]
mod perm_tests {
    use super::*;
    /// every permission has a place in the group editor
    #[test]
    fn sections_cover_all() {
        let all = PERM_SECTIONS
            .iter()
            .flat_map(|(_, f)| f.iter())
            .fold(0u32, |a, f| a | f);
        assert_eq!(all, PERM_ALL);
    }
}
