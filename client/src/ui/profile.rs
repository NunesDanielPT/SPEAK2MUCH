//! Profile card (click someone's name) and friends.
//! Friends live only on this PC: a list of identities. Where they are comes from the
//! public query of the servers in your list, so nothing needs a central server.

use super::app::*;
use super::icons::{self, Icon};
use super::main_view::{paint_round_image, short};
use super::markup::bold_font;
use super::theme::*;
use crate::config::{Friend, FriendOut, FriendStatus};
use eframe::egui::{self, pos2, vec2, Color32, Rect, RichText, Rounding, Sense, Stroke};
use s2m_proto::*;

/// A friend seen on one of your servers.
#[derive(Clone, Debug)]
pub struct FriendSeen {
    pub name: String,
    pub server: String,
    pub host: String,
    pub port: u16,
    pub room: Option<String>,
    pub game: String,
}

impl App {
    /// Where I stand with this person.
    pub fn friend_status(&self, identity: &str) -> Option<FriendStatus> {
        let code = friend_code(identity);
        self.s
            .friends
            .iter()
            .find(|f| f.code() == code)
            .map(|f| f.status)
    }

    pub fn is_friend(&self, identity: &str) -> bool {
        self.friend_status(identity) == Some(FriendStatus::Friends)
    }

    /// My own friend ID, to give to others.
    pub fn my_friend_code(&self) -> String {
        friend_code(&self.s.public_id())
    }

    /// Queue a note for this person (replacing an older one); it goes out when we share a server.
    fn friend_note(&mut self, code: &str, note: FriendNote) {
        self.s.friend_outbox.retain(|o| o.code != code);
        self.s.friend_outbox.push(FriendOut {
            code: code.to_string(),
            note,
        });
        self.deliver_friend_notes();
    }

    /// Hand over queued notes to whoever is on the server I'm in.
    pub fn deliver_friend_notes(&mut self) {
        let pending = self.s.friend_outbox.clone();
        let mut sent = vec![];
        for o in pending {
            // the server I'm in, or a light link to one of my servers where they are
            if self.send_to_friend(
                &o.code,
                ClientMsg::Friend {
                    to_code: o.code.clone(),
                    note: o.note,
                },
            ) {
                sent.push(o.code.clone());
            }
        }
        if !sent.is_empty() {
            self.s.friend_outbox.retain(|o| !sent.contains(&o.code));
            self.s.save();
        }
    }

    /// Ask to be friends (or say yes if they already asked).
    fn request_friend(&mut self, code: String, identity: String, name: String) {
        if let Some(f) = self.s.friends.iter().find(|f| f.code() == code) {
            match f.status {
                FriendStatus::Received => self.accept_friend(&code),
                FriendStatus::Sent => {
                    self.toast(crate::i18n::t("Request already sent"), ToastKind::Info)
                }
                FriendStatus::Friends => {
                    self.toast(crate::i18n::t("Already in your friends"), ToastKind::Info)
                }
            }
            return;
        }
        self.s.friends.push(Friend {
            identity,
            name: name.clone(),
            code: code.clone(),
            status: FriendStatus::Sent,
        });
        self.friend_note(&code, FriendNote::Request);
        let who = if name.is_empty() {
            format!("#{code}")
        } else {
            name
        };
        let here = self.s.friend_outbox.iter().all(|o| o.code != code);
        self.toast(
            if here {
                crate::tr!("Friend request sent to {}", who)
            } else {
                crate::tr!(
                    "Friend request for {}: it is delivered as soon as they are on one of your servers",
                    who
                )
            },
            ToastKind::Ok,
        );
        self.s.save();
    }

    pub fn accept_friend(&mut self, code: &str) {
        let mut name = String::new();
        if let Some(f) = self.s.friends.iter_mut().find(|f| f.code() == code) {
            f.status = FriendStatus::Friends;
            name = f.label();
        }
        self.friend_note(code, FriendNote::Accept);
        self.toast(
            crate::tr!("You and {} are now friends", name),
            ToastKind::Ok,
        );
        self.s.save();
    }

    pub fn decline_friend(&mut self, code: &str) {
        self.s.friends.retain(|f| f.code() != code);
        self.friend_note(code, FriendNote::Decline);
        self.s.save();
    }

    /// Unfriend, or take back a request.
    pub fn remove_friend(&mut self, code: &str) {
        let name = self
            .s
            .friends
            .iter()
            .find(|f| f.code() == code)
            .map(|f| f.label())
            .unwrap_or_default();
        self.s.friends.retain(|f| f.code() != code);
        self.friend_note(code, FriendNote::Remove);
        self.toast(
            crate::tr!("{} is no longer a friend", name),
            ToastKind::Info,
        );
        self.s.save();
    }

    /// A request or answer arrived through the server.
    pub fn on_friend_note(&mut self, from_identity: String, from_name: String, note: FriendNote) {
        let code = friend_code(&from_identity);
        let pos = self.s.friends.iter().position(|f| f.code() == code);
        if let Some(i) = pos {
            let f = &mut self.s.friends[i];
            f.identity = from_identity.clone();
            f.name = from_name.clone();
        }
        match note {
            FriendNote::Request => match pos.map(|i| self.s.friends[i].status) {
                // we both asked: that's a yes
                Some(FriendStatus::Sent) => self.accept_friend(&code),
                Some(FriendStatus::Friends) => self.friend_note(&code, FriendNote::Accept),
                Some(FriendStatus::Received) => {}
                None => {
                    self.s.friends.push(Friend {
                        identity: from_identity,
                        name: from_name.clone(),
                        code: code.clone(),
                        status: FriendStatus::Received,
                    });
                    self.audio.play_tone(crate::audio::Tone::Poke);
                    self.toast(crate::tr!("{} wants to be your friend: accept on their card or on the home screen", from_name), ToastKind::Info);
                }
            },
            FriendNote::Accept => {
                if let Some(i) = pos {
                    if self.s.friends[i].status != FriendStatus::Friends {
                        self.s.friends[i].status = FriendStatus::Friends;
                        self.toast(
                            crate::tr!("{} accepted your friend request", from_name),
                            ToastKind::Ok,
                        );
                    }
                }
            }
            FriendNote::Decline => {
                if pos.map(|i| self.s.friends[i].status) == Some(FriendStatus::Sent) {
                    self.s.friends.retain(|f| f.code() != code);
                    self.toast(
                        crate::tr!("{} declined your friend request", from_name),
                        ToastKind::Info,
                    );
                }
            }
            FriendNote::Remove => {
                self.s.friends.retain(|f| f.code() != code);
            }
        }
        self.s.save();
    }

    /// Add someone by the ID they gave you ("#12345678").
    pub fn add_friend_by_code(&mut self, input: &str) -> bool {
        let Some(code) = parse_friend_code(input) else {
            self.toast(
                crate::i18n::t("An ID has 8 digits, like #12345678"),
                ToastKind::Warn,
            );
            return false;
        };
        if code == self.my_friend_code() {
            self.toast(crate::i18n::t("That's your own ID"), ToastKind::Warn);
            return false;
        }
        // if they're right here, I know who it is
        let known = self.sess.as_ref().and_then(|s| {
            s.clients
                .values()
                .find(|c| friend_code(&c.identity) == code)
                .map(|c| (c.identity.clone(), c.nickname.clone()))
        });
        let (identity, name) = known.unwrap_or_default();
        self.request_friend(code, identity, name);
        true
    }

    /// Fill in the name (and identity) of friends added by ID once they are seen.
    pub fn learn_friends(&mut self, list: &[(Friend, Option<FriendSeen>)]) {
        let mut changed = false;
        let ids: Vec<(String, String)> = self
            .sess
            .as_ref()
            .map(|s| {
                s.clients
                    .values()
                    .map(|c| (friend_code(&c.identity), c.identity.clone()))
                    .collect()
            })
            .unwrap_or_default();
        for f in self.s.friends.iter_mut() {
            let code = f.code();
            if let Some((_, Some(seen))) = list.iter().find(|(g, _)| g.code() == code) {
                if !seen.name.is_empty() && f.name != seen.name {
                    f.name = seen.name.clone();
                    changed = true;
                }
            }
            if f.identity.is_empty() {
                if let Some((_, id)) = ids.iter().find(|(c, _)| *c == code) {
                    f.identity = id.clone();
                    changed = true;
                }
            }
        }
        if changed {
            self.s.save();
        }
    }

    /// The friend button on someone's card.
    pub fn toggle_friend(&mut self, identity: &str, name: &str) {
        let code = friend_code(identity);
        match self.friend_status(identity) {
            None => self.request_friend(code, identity.to_string(), name.to_string()),
            Some(FriendStatus::Received) => self.accept_friend(&code),
            Some(_) => self.remove_friend(&code),
        }
    }

    /// Friends online right now, from the servers' public replies (and the server you're in).
    pub fn friends_online(&self) -> Vec<(Friend, Option<FriendSeen>)> {
        let mut out = vec![];
        for f in &self.s.friends {
            let code = f.code();
            let mut seen = None;
            if f.status != FriendStatus::Friends {
                out.push((f.clone(), None));
                continue;
            }
            // the server I'm in knows best
            if let Some(s) = &self.sess {
                if let Some(c) = s
                    .clients
                    .values()
                    .find(|c| friend_code(&c.identity) == code)
                {
                    let room = s
                        .channels
                        .get(&c.channel_id)
                        .map(|ch| ch.shown().to_string());
                    seen = Some(FriendSeen {
                        name: c.nickname.clone(),
                        server: s.server_name.clone(),
                        host: String::new(),
                        port: 0,
                        room,
                        game: c.game.clone(),
                    });
                }
            }
            if seen.is_none() {
                for b in &self.s.bookmarks {
                    let Some(info) = self
                        .dir
                        .entries
                        .get(&crate::servers::key_of(b))
                        .and_then(|e| e.info.as_ref())
                    else {
                        continue;
                    };
                    if let Some(p) = info.people.iter().find(|p| friend_code(&p.id) == code) {
                        seen = Some(FriendSeen {
                            name: p.name.clone(),
                            server: info.name.clone(),
                            host: b.host.clone(),
                            port: b.port,
                            room: p.room.clone(),
                            game: p.game.clone(),
                        });
                        break;
                    }
                }
            }
            out.push((f.clone(), seen));
        }
        // online first
        out.sort_by_key(|(f, s)| (s.is_none(), f.label().to_lowercase()));
        out
    }

    /// The card that opens when you click someone.
    pub fn profile_card(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        let Some((uid, at)) = self.profile else {
            return;
        };
        let Some(s) = &self.sess else {
            self.profile = None;
            return;
        };
        let Some(u) = s.clients.get(&uid).cloned() else {
            self.profile = None;
            return;
        };
        let me = uid == s.my_id;
        let groups: Vec<GroupInfo> = s
            .groups
            .iter()
            .filter(|g| u.groups.contains(&g.id) && g.id != GROUP_USER)
            .cloned()
            .collect();
        let color = groups
            .iter()
            .find_map(|g| g.color)
            .map(|c| Color32::from_rgb(c[0], c[1], c[2]))
            .unwrap_or(TEXT());
        let room = s
            .channels
            .get(&u.channel_id)
            .map(|c| c.shown().to_string())
            .unwrap_or_default();
        let talking = if me {
            self.audio
                .shared
                .self_talking
                .load(std::sync::atomic::Ordering::Relaxed)
        } else {
            self.audio.shared.is_talking(uid)
        } && !u.input_muted;
        let fstatus = self.friend_status(&u.identity);
        let friend = fstatus == Some(FriendStatus::Friends);
        // the band takes the group's colour, otherwise the theme's accent, toned down
        let band_color = groups
            .iter()
            .find_map(|g| g.color)
            .map(|c| Color32::from_rgb(c[0], c[1], c[2]))
            .unwrap_or_else(ACCENT)
            .linear_multiply(if is_dark() { 0.55 } else { 0.8 });
        let avatar = self.avatar_tex(ctx, &u);
        let accent = self.pal.accent;
        let w = 290.0;
        let screen = ctx.screen_rect();
        let pos = pos2(
            (at.x + 12.0).min(screen.right() - w - 8.0),
            (at.y - 40.0).clamp(8.0, screen.bottom() - 340.0),
        );
        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let area = egui::Area::new(egui::Id::new("profile_card"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(CARD())
                    .stroke(Stroke::new(1.0_f32, LINE()))
                    .rounding(Rounding::same(8.0))
                    .shadow(egui::epaint::Shadow {
                        offset: vec2(0.0, 6.0),
                        blur: 18.0,
                        spread: 0.0,
                        color: Color32::from_black_alpha(90),
                    })
                    .show(ui, |ui| {
                        ui.set_width(w);
                        // colour band and photo
                        let (band, _) = ui.allocate_exact_size(vec2(w, 54.0), Sense::hover());
                        ui.painter().rect_filled(
                            band,
                            Rounding {
                                nw: 8.0,
                                ne: 8.0,
                                sw: 0.0,
                                se: 0.0,
                            },
                            band_color,
                        );
                        let c = pos2(band.left() + 50.0, band.bottom());
                        ui.painter().circle_filled(c, 36.0, CARD());
                        if talking {
                            ui.painter()
                                .circle_stroke(c, 35.0, Stroke::new(3.0_f32, accent));
                        }
                        match avatar {
                            Some(t) => paint_round_image(
                                ui.painter(),
                                Rect::from_center_size(c, vec2(62.0, 62.0)),
                                t,
                            ),
                            None => {
                                ui.painter().circle_filled(c, 31.0, hash_color(&u.identity));
                                ui.painter().text(
                                    c,
                                    egui::Align2::CENTER_CENTER,
                                    initials(&u.nickname),
                                    egui::FontId::proportional(20.0),
                                    Color32::WHITE,
                                );
                            }
                        }
                        egui::Frame::none()
                            .inner_margin(egui::Margin {
                                left: 14.0,
                                right: 14.0,
                                top: 40.0,
                                bottom: 12.0,
                            })
                            .show(ui, |ui| {
                                ui.set_width(w - 28.0);
                                ui.spacing_mut().item_spacing.y = 5.0;
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(short(&u.nickname, 22))
                                            .font(bold_font(18.0))
                                            .color(color),
                                    );
                                    if friend {
                                        icons::icon(ui, Icon::Star, 13.0, AMBER());
                                    }
                                    if u.bot {
                                        let (r, _) = ui.allocate_exact_size(vec2(30.0, 16.0), Sense::hover());
                                        super::main_view::bot_tag(ui.painter(), r.left_center(), ACCENT());
                                    }
                                });
                                if !groups.is_empty() || u.owner {
                                    ui.horizontal_wrapped(|ui| {
                                        if u.owner {
                                            egui::Frame::none()
                                                .fill(AMBER())
                                                .rounding(Rounding::same(9.0))
                                                .inner_margin(egui::Margin::symmetric(7.0, 1.0))
                                                .show(ui, |ui| {
                                                    ui.label(
                                                        RichText::new(crate::i18n::t("OWNER"))
                                                            .size(11.0)
                                                            .strong()
                                                            .color(Color32::BLACK),
                                                    );
                                                })
                                                .response
                                                .on_hover_text(crate::i18n::t(
                                                    "Used the privilege key: above every SUPERADMIN",
                                                ));
                                        }
                                        for g in &groups {
                                            let col = g
                                                .color
                                                .map(|c| Color32::from_rgb(c[0], c[1], c[2]))
                                                .unwrap_or(DIM());
                                            egui::Frame::none()
                                                .stroke(Stroke::new(1.0_f32, col))
                                                .rounding(Rounding::same(9.0))
                                                .inner_margin(egui::Margin::symmetric(7.0, 1.0))
                                                .show(ui, |ui| {
                                                    ui.label(
                                                        RichText::new(&g.name)
                                                            .size(11.0)
                                                            .color(col),
                                                    );
                                                });
                                        }
                                    });
                                }
                                ui.separator();
                                if !u.game.is_empty() {
                                    ui.horizontal(|ui| {
                                        icons::icon(ui, Icon::Gamepad, 14.0, GREEN());
                                        ui.label(
                                            RichText::new(crate::tr!("Playing {}", u.game))
                                                .size(13.0)
                                                .color(GREEN()),
                                        );
                                    });
                                }
                                ui.horizontal(|ui| {
                                    icons::icon(ui, Icon::Channel, 13.0, DIM());
                                    ui.label(
                                        RichText::new(crate::tr!("In {}", room))
                                            .size(12.5)
                                            .color(DIM()),
                                    );
                                });
                                if u.away {
                                    ui.horizontal(|ui| {
                                        icons::icon(ui, Icon::Clock, 13.0, AMBER());
                                        let t = if u.away_message.is_empty() {
                                            crate::i18n::t("Away").to_string()
                                        } else {
                                            format!(
                                                "{} · {}",
                                                crate::i18n::t("Away"),
                                                u.away_message
                                            )
                                        };
                                        ui.label(RichText::new(t).size(12.5).color(AMBER()));
                                    });
                                }
                                if !u.status.is_empty() {
                                    ui.horizontal(|ui| {
                                        icons::icon(ui, Icon::Chat, 13.0, ACCENT());
                                        ui.label(RichText::new(&u.status).size(13.0).italics().color(TEXT()));
                                    });
                                }
                                if u.member_since > 0 {
                                    ui.horizontal(|ui| {
                                        icons::icon(ui, Icon::Calendar, 13.0, DIM());
                                        ui.label(
                                            RichText::new(crate::tr!(
                                                "Member since {}",
                                                super::chat::local(u.member_since)
                                                    .format("%d/%m/%Y")
                                            ))
                                            .size(12.5)
                                            .color(DIM()),
                                        );
                                    });
                                }
                                ui.horizontal(|ui| {
                                    icons::icon(ui, Icon::Tag, 13.0, DIM());
                                    let code = format!("#{}", friend_code(&u.identity));
                                    let r = ui.add(
                                        egui::Label::new(
                                            RichText::new(&code).size(12.5).color(DIM()),
                                        )
                                        .sense(Sense::click()),
                                    );
                                    if r.on_hover_text(crate::i18n::t("Friend ID · click to copy"))
                                        .clicked()
                                    {
                                        ui.ctx().copy_text(code);
                                        acts.push(Action::Toast(
                                            crate::i18n::t("ID copied").to_string(),
                                        ));
                                    }
                                });
                                if !me {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        let b = egui::Button::new(
                                            RichText::new(crate::i18n::t("Message"))
                                                .color(Color32::WHITE),
                                        )
                                        .fill(accent)
                                        .min_size(vec2(90.0, 30.0));
                                        if ui.add(b).clicked() {
                                            acts.push(Action::OpenPrivate(uid));
                                            close = true;
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(crate::i18n::t("Poke"))
                                                    .min_size(vec2(60.0, 30.0)),
                                            )
                                            .clicked()
                                        {
                                            acts.push(Action::Poke(uid));
                                            close = true;
                                        }
                                        let ft = match fstatus {
                                            Some(FriendStatus::Friends) => format!("      {}", crate::i18n::t("Friends")),
                                            Some(FriendStatus::Sent) => crate::i18n::t("Request sent").to_string(),
                                            Some(FriendStatus::Received) => crate::i18n::t("Accept request").to_string(),
                                            None => crate::i18n::t("Add friend").to_string(),
                                        };
                                        let fb = ui
                                            .add(egui::Button::new(ft).min_size(vec2(90.0, 30.0)));
                                        if friend {
                                            let r = egui::Rect::from_center_size(
                                                fb.rect.left_center() + vec2(18.0, 0.0),
                                                vec2(14.0, 14.0),
                                            );
                                            super::icons::paint(
                                                ui.painter(),
                                                r,
                                                super::icons::Icon::Check,
                                                super::theme::ACCENT(),
                                            );
                                        }
                                        if fb
                                            .on_hover_text(match fstatus {
                                                Some(FriendStatus::Friends) => crate::i18n::t("Click to remove from your friends"),
                                                Some(FriendStatus::Sent) => crate::i18n::t("Click to take the request back"),
                                                Some(FriendStatus::Received) => crate::i18n::t("They asked to be your friend"),
                                                None => crate::i18n::t("They get a request; once they accept you are friends on both sides"),
                                            })
                                            .clicked()
                                        {
                                            if matches!(fstatus, Some(FriendStatus::Friends)) {
                                                // removing a friend asks first
                                                self.unfriend_confirm =
                                                    Some((u.identity.clone(), u.nickname.clone()));
                                            } else {
                                                acts.push(Action::ToggleFriend(
                                                    u.identity.clone(),
                                                    u.nickname.clone(),
                                                ));
                                            }
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(crate::i18n::t("Volume"))
                                                .size(11.5)
                                                .color(DIM()),
                                        );
                                        let mut v = self
                                            .s
                                            .user_volumes
                                            .get(&u.identity)
                                            .copied()
                                            .unwrap_or(1.0);
                                        let before = v;
                                        super::settings_view::slider(ui, &mut v, 0.0..=2.0, "");
                                        ui.label(
                                            RichText::new(format!("{:.0}%", v * 100.0))
                                                .size(11.5)
                                                .color(DIM()),
                                        );
                                        if v != before {
                                            self.s.user_volumes.insert(u.identity.clone(), v);
                                        }
                                    });
                                } else {
                                    ui.label(
                                        RichText::new(crate::i18n::t(
                                            "This is how others see you.",
                                        ))
                                        .size(11.5)
                                        .color(FAINT()),
                                    );
                                }
                            });
                    });
            });
        // click elsewhere closes it (not the click that opened it)
        let clicked_out = ctx.input(|i| i.pointer.any_pressed())
            && !area
                .response
                .rect
                .contains(ctx.input(|i| i.pointer.interact_pos().unwrap_or_default()));
        if close || (clicked_out && self.profile_opened_at + 0.2 < ctx.input(|i| i.time)) {
            self.profile = None;
        }
    }
}
