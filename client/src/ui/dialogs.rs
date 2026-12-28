use super::app::*;
use super::icons::{self, Icon};
use super::settings_view::stream_settings_ui;
use super::theme::{self, *};
use crate::stream::CaptureSource;
use eframe::egui::{self, Color32, RichText, Rounding, Stroke};
use s2m_proto::StreamKind;
use s2m_proto::*;

pub fn modal<R>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    width: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    // never wider than the screen (phones)
    let width = width.min(ctx.screen_rect().width() - 24.0);
    // dimmed backdrop
    egui::Area::new(egui::Id::new((id, "dim")))
        .order(egui::Order::Middle)
        .fixed_pos(ctx.screen_rect().min)
        .show(ctx, |ui| {
            let r = ctx.screen_rect();
            ui.allocate_rect(r, egui::Sense::click());
            ui.painter()
                .rect_filled(r, Rounding::ZERO, Color32::from_black_alpha(150));
        });
    egui::Window::new(title)
        .id(egui::Id::new(id))
        .collapsible(false)
        .resizable(false)
        .title_bar(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .min_width(width)
        .max_width(width)
        .order(egui::Order::Foreground)
        .frame(
            egui::Frame::window(&ctx.style())
                .inner_margin(egui::Margin::same(22.0))
                .fill(CARD()),
        )
        .show(ctx, |ui| {
            ui.label(RichText::new(title).size(20.0).strong());
            ui.add_space(12.0);
            add(ui)
        })
        .and_then(|r| r.inner)
}

fn field(ui: &mut egui::Ui, label: &str) {
    ui.label(RichText::new(label).small().color(DIM()));
}

impl App {
    /// A bot's new token, shown once, above every other window.
    pub fn bot_token_ui(&mut self, ctx: &egui::Context) {
        let accent = self.pal.accent;
        if let Some((name, token)) = self.bot_token.clone() {
            let mut close = false;
            modal(ctx, "bot_token", crate::i18n::t("Bot token"), 540.0, |ui| {
                ui.label(
                    RichText::new(crate::tr!(
                        "The token for {}. Copy it now: it won't be shown again.",
                        name
                    ))
                    .color(TEXT()),
                );
                ui.add_space(8.0);
                egui::Frame::none()
                    .fill(CARD_HI())
                    .rounding(Rounding::same(4.0))
                    .inner_margin(egui::Margin::same(8.0))
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(&token).monospace().size(12.5))
                                .selectable(true),
                        );
                    });
                ui.add_space(6.0);
                ui.label(
                    RichText::new(crate::i18n::t(
                        "Give it to the bot program (the examples read S2M_BOT_TOKEN). Anyone with it can act as this bot, so keep it secret.",
                    ))
                    .size(11.5)
                    .color(DIM()),
                );
                ui.add_space(12.0);
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(crate::i18n::t("Copy and close")).color(Color32::WHITE),
                        )
                        .fill(accent)
                        .min_size(egui::vec2(140.0, 32.0)),
                    )
                    .clicked()
                {
                    ui.ctx().copy_text(token.clone());
                    close = true;
                }
            });
            if close {
                self.bot_token = None;
                self.toast(crate::i18n::t("Token copied"), ToastKind::Ok);
            }
        }
    }

    pub fn dialogs(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        let accent = self.pal.accent;
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));

        // ------------------------------------------------ join by invite link
        if let Some((addr, code, mut nick)) = self.invite_ask.clone() {
            let mut answer: Option<bool> = if esc { Some(false) } else { None };
            modal(
                ctx,
                "invite_ask",
                crate::i18n::t("Join this server?"),
                420.0,
                |ui| {
                    ui.label(
                        RichText::new(crate::tr!("You were invited to {}.", addr)).color(TEXT()),
                    );
                    ui.add_space(8.0);
                    field(ui, crate::i18n::t("NICKNAME ON THIS SERVER"));
                    ui.add(
                        egui::TextEdit::singleline(&mut nick)
                            .desired_width(f32::INFINITY)
                            .char_limit(32),
                    );
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        let b = egui::Button::new(
                            RichText::new(crate::i18n::t("Join")).color(Color32::WHITE),
                        )
                        .fill(accent)
                        .min_size(egui::vec2(120.0, 34.0));
                        if ui.add_enabled(!nick.trim().is_empty(), b).clicked() {
                            answer = Some(true);
                        }
                        if ui
                            .add(
                                egui::Button::new(crate::i18n::t("Cancel"))
                                    .min_size(egui::vec2(80.0, 34.0)),
                            )
                            .clicked()
                        {
                            answer = Some(false);
                        }
                    });
                },
            );
            match answer {
                Some(true) => {
                    self.invite_ask = None;
                    self.join_by_invite(&addr, &code, &nick);
                }
                Some(false) => self.invite_ask = None,
                None => self.invite_ask = Some((addr, code, nick)),
            }
        }

        // ------------------------------------------------ add / edit server
        if self.connect_form.is_some() {
            let mut close = esc;
            let mut save = false;
            let mut connect = false;
            let mut delete = false;
            let editing = self.connect_form.as_ref().unwrap().edit.is_some();
            let title = if editing {
                crate::i18n::t("Edit server")
            } else {
                crate::i18n::t("Add server")
            };
            modal(ctx, "server_form", title, 460.0, |ui| {
                let f = self.connect_form.as_mut().unwrap();
                field(ui, crate::i18n::t("ADDRESS (IP or domain)"));
                ui.horizontal(|ui| {
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut f.bm.host)
                            .hint_text("voice.example.com")
                            .desired_width(ui.available_width() - 90.0),
                    );
                    if f.bm.host.is_empty() && !editing {
                        r.request_focus();
                    }
                    // an invite link pasted here: address, port and the invite in one go
                    if let Some((addr, code)) = parse_invite_link(&f.bm.host) {
                        let (h, p) = super::app::split_addr(&addr);
                        f.bm.host = h;
                        f.bm.port = p;
                        f.bm.server_password = format!("{INVITE_PREFIX}{code}");
                    }
                    ui.add(
                        egui::DragValue::new(&mut f.bm.port)
                            .range(1..=65535)
                            .prefix(":"),
                    );
                });
                ui.add_space(6.0);
                field(ui, crate::i18n::t("NAME ON YOUR LIST (optional)"));
                ui.add(
                    egui::TextEdit::singleline(&mut f.bm.label)
                        .hint_text(crate::i18n::t("Uses the server's own name if empty"))
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(6.0);
                field(ui, crate::i18n::t("NICKNAME ON THIS SERVER"));
                ui.add(
                    egui::TextEdit::singleline(&mut f.bm.nickname)
                        .desired_width(f32::INFINITY)
                        .char_limit(32),
                );
                ui.add_space(6.0);
                if f.bm.server_password.starts_with(INVITE_PREFIX) {
                    ui.label(
                        RichText::new(crate::i18n::t(
                            "Invite link: you'll get in without the server password.",
                        ))
                        .size(12.5)
                        .color(GREEN()),
                    );
                } else {
                    field(ui, crate::i18n::t("SERVER PASSWORD (if any)"));
                    ui.add(
                        egui::TextEdit::singleline(&mut f.bm.server_password)
                            .password(true)
                            .desired_width(f32::INFINITY),
                    );
                }
                ui.add_space(4.0);
                ui.checkbox(
                    &mut f.show_admin,
                    crate::i18n::t("I have an admin password"),
                );
                if f.show_admin {
                    ui.add(
                        egui::TextEdit::singleline(&mut f.bm.admin_password)
                            .password(true)
                            .desired_width(f32::INFINITY),
                    );
                }
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    let ok = !f.bm.host.trim().is_empty();
                    let b = egui::Button::new(
                        RichText::new(crate::i18n::t("Save and connect")).color(Color32::WHITE),
                    )
                    .fill(accent)
                    .min_size(egui::vec2(140.0, 34.0));
                    if ui.add_enabled(ok, b).clicked() {
                        save = true;
                        connect = true;
                    }
                    if ui
                        .add_enabled(
                            ok,
                            egui::Button::new(crate::i18n::t("Save"))
                                .min_size(egui::vec2(80.0, 34.0)),
                        )
                        .clicked()
                        || (ok && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    {
                        save = true;
                    }
                    if ui
                        .add(
                            egui::Button::new(crate::i18n::t("Cancel"))
                                .min_size(egui::vec2(80.0, 34.0)),
                        )
                        .clicked()
                    {
                        close = true;
                    }
                    if editing {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(crate::i18n::t("Remove")).color(RED()),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                delete = true;
                            }
                        });
                    }
                });
            });
            if save || delete {
                let f = self.connect_form.take().unwrap();
                let mut bm = f.bm;
                bm.host = bm.host.trim().to_string();
                if !f.show_admin {
                    bm.admin_password.clear();
                }
                match (f.edit, delete) {
                    (Some(i), true) if i < self.s.bookmarks.len() => {
                        self.s.bookmarks.remove(i);
                    }
                    (Some(i), false) if i < self.s.bookmarks.len() => {
                        // another address is another server: forget the remembered key
                        let old = &self.s.bookmarks[i];
                        if !old.host.trim().eq_ignore_ascii_case(&bm.host) || old.port != bm.port {
                            bm.server_key.clear();
                        }
                        self.s.bookmarks[i] = bm.clone()
                    }
                    _ if !delete => self.s.bookmarks.push(bm.clone()),
                    _ => {}
                }
                self.dir.invalidate(&crate::servers::key_of(&bm));
                if connect {
                    if bm.nickname.trim().is_empty() {
                        bm.nickname = self.s.nickname.clone();
                    }
                    acts.push(Action::Connect(bm));
                }
            } else if close {
                self.connect_form = None;
            }
        }

        // ------------------------------------------------ ban
        if let Some((target, mut reason, mut minutes)) = self.ban_form.take() {
            let name = self
                .sess
                .as_ref()
                .map(|s| s.name_of(target))
                .unwrap_or_default();
            let mut keep = !esc;
            modal(ctx, "ban", &crate::tr!("Ban {}", name), 380.0, |ui| {
                field(ui, crate::i18n::t("HOW LONG"));
                ui.horizontal_wrapped(|ui| {
                    for (m, label) in [
                        (10, "10 min"),
                        (60, "1 hour"),
                        (1440, "1 day"),
                        (10080, "1 week"),
                        (0, "Forever"),
                    ] {
                        if ui
                            .selectable_label(minutes == m, crate::i18n::t(label))
                            .clicked()
                        {
                            minutes = m;
                        }
                    }
                });
                ui.add_space(6.0);
                field(ui, crate::i18n::t("BAN BY"));
                ui.horizontal_wrapped(|ui| {
                    let (mut ip, mut id, mut mac) = self.ban_by;
                    let mut all = ip && id && mac;
                    if ui.checkbox(&mut all, crate::i18n::t("Everything")).changed() {
                        ip = all;
                        id = all;
                        mac = all;
                    }
                    ui.checkbox(&mut ip, "IP").on_hover_text(crate::i18n::t("Their internet address: everyone on the same connection (every profile on that PC too)"));
                    ui.checkbox(&mut id, "ID").on_hover_text(crate::i18n::t("Their identity key: this profile, from any connection"));
                    ui.checkbox(&mut mac, "MAC").on_hover_text(crate::i18n::t("Their PC's network card: every profile on that PC, even on another connection (it can be changed by people who know how)"));
                    self.ban_by = (ip, id, mac);
                });
                if !(self.ban_by.0 || self.ban_by.1 || self.ban_by.2) {
                    ui.label(
                        RichText::new(crate::i18n::t("Choose at least one"))
                            .size(11.5)
                            .color(RED()),
                    );
                }
                ui.add_space(6.0);
                field(ui, crate::i18n::t("REASON (they will see it)"));
                ui.add(
                    egui::TextEdit::singleline(&mut reason)
                        .char_limit(120)
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let b = egui::Button::new(
                        RichText::new(crate::i18n::t("Ban")).color(Color32::WHITE),
                    )
                    .fill(RED());
                    if ui.add(b).clicked() {
                        let (by_ip, by_id, by_mac) = self.ban_by;
                        acts.push(Action::Send(ClientMsg::Ban {
                            client_id: target,
                            minutes,
                            reason: reason.clone(),
                            by_ip,
                            by_id,
                            by_mac,
                        }));
                        keep = false;
                    }
                    if ui.button(crate::i18n::t("Cancel")).clicked() {
                        keep = false;
                    }
                });
            });
            if keep {
                self.ban_form = Some((target, reason, minutes));
            }
        }

        // ------------------------------------------------ privilege key
        if let Some(mut key) = self.key_form.take() {
            let mut keep = !esc;
            modal(
                ctx,
                "privkey",
                crate::i18n::t("Use privilege key"),
                420.0,
                |ui| {
                    ui.label(
                    RichText::new(crate::i18n::t(
                        "The server prints a one-time key in its log on the first start. Paste it here to become SUPERADMIN.",
                    ))
                    .color(DIM()),
                );
                    ui.add_space(8.0);
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut key)
                            .hint_text("XXXXX-XXXXX-XXXXX-XXXXX")
                            .desired_width(f32::INFINITY),
                    );
                    r.request_focus();
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        let b = egui::Button::new(
                            RichText::new(crate::i18n::t("Use key")).color(Color32::WHITE),
                        )
                        .fill(accent);
                        if ui.add_enabled(!key.trim().is_empty(), b).clicked()
                            || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                        {
                            acts.push(Action::Send(ClientMsg::UsePrivilegeKey {
                                key: key.trim().to_string(),
                            }));
                            keep = false;
                        }
                        if ui.button(crate::i18n::t("Cancel")).clicked() {
                            keep = false;
                        }
                    });
                },
            );
            if keep {
                self.key_form = Some(key);
            }
        }

        // ------------------------------------------------ new forum post
        if let Some((mut title, mut text)) = self.post_form.take() {
            let channel = self
                .sess
                .as_ref()
                .and_then(|s| s.forum.as_ref().map(|f| f.channel));
            let mut keep = !esc && channel.is_some();
            let busy = self.uploading == Some(AssetPurpose::ChatImage) || self.pick_rx.is_some();
            let has_image = self.chat_image.is_some();
            modal(ctx, "newpost", crate::i18n::t("New post"), 520.0, |ui| {
                field(ui, crate::i18n::t("TITLE"));
                let r = ui.add(
                    egui::TextEdit::singleline(&mut title)
                        .char_limit(120)
                        .desired_width(f32::INFINITY),
                );
                if title.is_empty() {
                    r.request_focus();
                }
                ui.add_space(6.0);
                field(ui, crate::i18n::t("TEXT (links get a preview)"));
                ui.add(
                    egui::TextEdit::multiline(&mut text)
                        .desired_rows(6)
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if busy {
                        ui.spinner();
                    } else if ui
                        .button(if has_image {
                            crate::i18n::t("Change picture")
                        } else {
                            crate::i18n::t("Add a picture…")
                        })
                        .clicked()
                    {
                        acts.push(Action::PickImage(AssetPurpose::ChatImage));
                    }
                    if has_image {
                        ui.label(RichText::new(crate::i18n::t("Picture attached")).color(ACCENT()));
                    }
                });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let b = egui::Button::new(
                        RichText::new(crate::i18n::t("Post")).color(Color32::WHITE),
                    )
                    .fill(accent);
                    if ui
                        .add_enabled(!title.trim().is_empty() && !busy, b)
                        .clicked()
                    {
                        if let Some(ch) = channel {
                            acts.push(Action::Send(ClientMsg::ForumNewPost {
                                channel: ch,
                                title: title.clone(),
                                text: text.clone(),
                                image: self.chat_image.take(),
                            }));
                        }
                        keep = false;
                    }
                    if ui.button(crate::i18n::t("Cancel")).clicked() {
                        keep = false;
                    }
                });
            });
            if keep {
                self.post_form = Some((title, text));
            }
        }

        // ------------------------------------------------ channel password
        if let Some((id, mut pw)) = self.password_prompt.take() {
            let mut keep = !esc;
            modal(
                ctx,
                "chpw",
                crate::i18n::t("Protected channel"),
                340.0,
                |ui| {
                    field(ui, crate::i18n::t("PASSWORD"));
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut pw)
                            .password(true)
                            .desired_width(f32::INFINITY),
                    );
                    r.request_focus();
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(crate::i18n::t("Join")).color(Color32::WHITE),
                                )
                                .fill(accent),
                            )
                            .clicked()
                            || ui.input(|i| i.key_pressed(egui::Key::Enter))
                        {
                            acts.push(Action::JoinWithPassword(id, pw.clone()));
                            keep = false;
                        }
                        if ui.button(crate::i18n::t("Cancel")).clicked() {
                            keep = false;
                        }
                    });
                },
            );
            if keep {
                self.password_prompt = Some((id, pw));
            }
        }

        // ------------------------------------------------ poke
        if let Some((id, mut text)) = self.poke_form.take() {
            let name = self
                .sess
                .as_ref()
                .map(|s| s.name_of(id))
                .unwrap_or_default();
            let mut keep = !esc;
            modal(ctx, "poke", &crate::tr!("Poke {}", name), 360.0, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut text)
                        .hint_text("Mensagem (opcional)")
                        .desired_width(f32::INFINITY),
                )
                .request_focus();
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(crate::i18n::t("Poke")).color(Color32::WHITE),
                            )
                            .fill(accent),
                        )
                        .clicked()
                        || ui.input(|i| i.key_pressed(egui::Key::Enter))
                    {
                        acts.push(Action::SendPoke(id, text.clone()));
                        keep = false;
                    }
                    if ui.button(crate::i18n::t("Cancel")).clicked() {
                        keep = false;
                    }
                });
            });
            if keep {
                self.poke_form = Some((id, text));
            }
        }

        // ------------------------------------------------ private stream requests
        if !self.stream_requests.is_empty() {
            egui::Window::new(crate::i18n::t("Watch requests"))
                .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-16.0, 16.0))
                .collapsible(false)
                .resizable(false)
                .title_bar(false)
                .frame(
                    egui::Frame::window(&ctx.style())
                        .fill(CARD_HI())
                        .stroke(Stroke::new(1.0_f32, accent)),
                )
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new(crate::i18n::t("Requests to watch your stream")).strong(),
                    );
                    for (v, name) in self.stream_requests.clone() {
                        ui.horizontal(|ui| {
                            ui.label(&name);
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(crate::i18n::t("Accept"))
                                            .color(Color32::WHITE),
                                    )
                                    .fill(GREEN().linear_multiply(0.7)),
                                )
                                .clicked()
                            {
                                acts.push(Action::StreamDecision(v, true));
                            }
                            if ui.button(crate::i18n::t("Decline")).clicked() {
                                acts.push(Action::StreamDecision(v, false));
                            }
                        });
                    }
                });
        }

        // ------------------------------------------------ update
        if self.update_dialog || self.update_progress.is_some() {
            if let Some(u) = self.update.clone() {
                let mut later = false;
                let progress = self.update_progress;
                let mascot = self.mascot.as_ref().map(|t| t.id());
                modal(
                    ctx,
                    "update",
                    crate::i18n::t("A new version is out!"),
                    440.0,
                    |ui| {
                        ui.horizontal(|ui| {
                            if let Some(t) = mascot {
                                ui.image((t, egui::vec2(72.0, 72.0)));
                            }
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(format!("SPEAK2MUCH {}", u.version))
                                        .size(17.0)
                                        .strong(),
                                );
                                ui.label(
                                    RichText::new(crate::tr!(
                                        "You have {}",
                                        env!("CARGO_PKG_VERSION")
                                    ))
                                    .color(DIM()),
                                );
                            });
                        });
                        if !u.notes.trim().is_empty() {
                            ui.add_space(8.0);
                            egui::ScrollArea::vertical()
                                .max_height(140.0)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&u.notes).small().color(DIM()),
                                        )
                                        .wrap(),
                                    );
                                });
                        }
                        ui.add_space(12.0);
                        match progress {
                            Some(p) => {
                                ui.add(egui::ProgressBar::new(p).show_percentage().fill(accent));
                                ui.label(
                                RichText::new(
                                    crate::i18n::t("Downloading… the installer opens by itself and the app restarts."),
                                )
                                .small()
                                .color(DIM()),
                            );
                            }
                            None => {
                                ui.horizontal(|ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(crate::i18n::t("Update now"))
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(accent)
                                            .min_size(egui::vec2(150.0, 34.0)),
                                        )
                                        .clicked()
                                    {
                                        acts.push(Action::InstallUpdate);
                                    }
                                    if ui.button(crate::i18n::t("Later")).clicked() {
                                        later = true;
                                    }
                                });
                            }
                        }
                    },
                );
                if later || (esc && progress.is_none()) {
                    self.update_dialog = false;
                }
            }
        }

        self.picker_dialog(ctx, acts, esc);
    }

    fn picker_dialog(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>, esc: bool) {
        let accent = self.pal.accent;
        let Some(p) = self.picker.as_mut() else {
            return;
        };
        // new sources from the enumeration thread
        while let Ok(src) = p.rx.try_recv() {
            let tex = src.thumb.as_ref().map(|(w, h, px)| {
                ctx.load_texture(
                    format!("thumb-{:?}", src.source),
                    egui::ColorImage::from_rgba_unmultiplied([*w, *h], px),
                    egui::TextureOptions::LINEAR,
                )
            });
            p.sources.push((src, tex));
        }
        let mut close = esc;
        let mut start = false;
        let step2 = p.step2;
        let live = p.live;
        let current = self.live_src.clone();
        let title = if live {
            crate::i18n::t("Live settings")
        } else if step2 {
            crate::i18n::t("Stream")
        } else {
            crate::i18n::t("Share screen or application")
        };
        modal(ctx, "picker", title, 760.0, |ui| {
            let p = self.picker.as_mut().unwrap();
            if !p.step2 {
                ui.horizontal(|ui| {
                    let mut tab = p.tab_screens;
                    theme::pills(
                        ui,
                        &mut tab,
                        &[
                            (false, crate::i18n::t("Applications")),
                            (true, crate::i18n::t("Screens")),
                        ],
                        accent,
                    );
                    if tab != p.tab_screens {
                        p.tab_screens = tab;
                        p.selected = None;
                    }
                });
                ui.add_space(10.0);
                let items: Vec<usize> = p
                    .sources
                    .iter()
                    .enumerate()
                    .filter(|(_, (s, _))| {
                        matches!(s.source, CaptureSource::Monitor(_)) == p.tab_screens
                    })
                    .map(|(i, _)| i)
                    .collect();
                egui::ScrollArea::vertical()
                    .max_height(420.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if items.is_empty() {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(RichText::new(crate::i18n::t("Searching…")).color(DIM()));
                            });
                        }
                        let cols = 3;
                        let w = (ui.available_width() - 20.0) / cols as f32;
                        for row in items.chunks(cols) {
                            ui.horizontal(|ui| {
                                for &i in row {
                                    let (src, tex) = &p.sources[i];
                                    let sel = p.selected == Some(i);
                                    let resp = egui::Frame::none()
                                        .fill(if sel {
                                            accent.linear_multiply(0.25)
                                        } else {
                                            CARD_HI()
                                        })
                                        .rounding(Rounding::same(12.0))
                                        .stroke(Stroke::new(
                                            if sel { 2.0_f32 } else { 1.0 },
                                            if sel { accent } else { LINE() },
                                        ))
                                        .inner_margin(egui::Margin::same(8.0))
                                        .show(ui, |ui| {
                                            ui.vertical(|ui| {
                                                ui.set_width(w - 16.0);
                                                let th = (w - 16.0) * 9.0 / 16.0;
                                                let (r, _) = ui.allocate_exact_size(
                                                    egui::vec2(w - 16.0, th),
                                                    egui::Sense::hover(),
                                                );
                                                ui.painter().rect_filled(
                                                    r,
                                                    Rounding::same(8.0),
                                                    Color32::from_rgb(8, 9, 12),
                                                );
                                                if let Some(t) = tex {
                                                    let sz = t.size_vec2();
                                                    let sc =
                                                        (r.width() / sz.x).min(r.height() / sz.y);
                                                    let ir = egui::Rect::from_center_size(
                                                        r.center(),
                                                        sz * sc,
                                                    );
                                                    ui.painter().image(
                                                        t.id(),
                                                        ir,
                                                        egui::Rect::from_min_max(
                                                            egui::pos2(0.0, 0.0),
                                                            egui::pos2(1.0, 1.0),
                                                        ),
                                                        Color32::WHITE,
                                                    );
                                                }
                                                ui.label(
                                                    RichText::new(super::main_view::short(
                                                        &src.title, 34,
                                                    ))
                                                    .strong(),
                                                );
                                                ui.label(
                                                    RichText::new(&src.subtitle)
                                                        .small()
                                                        .color(DIM()),
                                                );
                                            })
                                        })
                                        .response
                                        .interact(egui::Sense::click());
                                    if resp.clicked() {
                                        p.selected = Some(i);
                                    }
                                    if resp.double_clicked() {
                                        p.selected = Some(i);
                                        p.step2 = true;
                                    }
                                }
                            });
                            ui.add_space(6.0);
                        }
                    });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            p.selected.is_some(),
                            egui::Button::new(
                                RichText::new(crate::i18n::t("Next")).color(Color32::WHITE),
                            )
                            .fill(accent)
                            .min_size(egui::vec2(130.0, 34.0)),
                        )
                        .clicked()
                    {
                        p.step2 = true;
                    }
                    if ui.button(crate::i18n::t("Cancel")).clicked() {
                        close = true;
                    }
                });
            } else {
                if crate::os::nvidia_needs_admin() {
                    // NVIDIA: without this the app flickers black while live
                    egui::Frame::none()
                        .fill(Color32::from_rgb(240, 180, 40).gamma_multiply(0.14))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::same(10.0))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(crate::i18n::t("NVIDIA card: one driver setting keeps SPEAK2MUCH from flickering black while you are live. Windows asks for permission once; then open SPEAK2MUCH again."))
                                    .small(),
                            );
                            if ui.button(crate::i18n::t("Fix it")).clicked() {
                                if let Err(e) = crate::os::nvidia_profile_elevated() {
                                    log::warn!("NVIDIA profile: {e}");
                                }
                            }
                        });
                    ui.add_space(10.0);
                }
                if p.selected.is_none() {
                    // changing a live: what it shows now
                    if let Some((_, title, _, w, h)) = &current {
                        ui.horizontal(|ui| {
                            icons::icon(ui, Icon::Live, 18.0, RED());
                            ui.vertical(|ui| {
                                ui.label(RichText::new(title).strong());
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {w}×{h}",
                                        crate::i18n::t("Showing now")
                                    ))
                                    .small()
                                    .color(DIM()),
                                );
                            });
                        });
                        ui.add_space(10.0);
                    }
                }
                if let Some((src, tex)) = p.selected.and_then(|i| p.sources.get(i)) {
                    ui.horizontal(|ui| {
                        if let Some(t) = tex {
                            let sz = t.size_vec2();
                            let h = 90.0;
                            ui.image((t.id(), egui::vec2(sz.x * h / sz.y, h)));
                        }
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&src.title).strong());
                            ui.label(
                                RichText::new(if src.subtitle.contains('×') {
                                    src.subtitle.clone()
                                } else {
                                    format!("{} · {}×{}", src.subtitle, src.width, src.height)
                                })
                                .small()
                                .color(DIM()),
                            );
                        });
                    });
                    ui.add_space(10.0);
                }
                let max_h = (ctx.screen_rect().height() - 300.0).max(200.0);
                egui::ScrollArea::vertical()
                    .max_height(max_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        stream_settings_ui(ui, &mut self.s.stream, accent, true);
                    });
                ui.add_space(14.0);
                let p = self.picker.as_mut().unwrap();
                ui.horizontal(|ui| {
                    let (label, fill) = if live {
                        (crate::i18n::t("Apply (viewers stay)"), accent)
                    } else {
                        (crate::i18n::t("Start stream"), RED().linear_multiply(0.85))
                    };
                    if ui
                        .add(
                            egui::Button::new(RichText::new(label).color(Color32::WHITE))
                                .fill(fill)
                                .min_size(egui::vec2(180.0, 34.0)),
                        )
                        .clicked()
                    {
                        start = true;
                    }
                    if ui.button(crate::i18n::t("Change source")).clicked() {
                        p.step2 = false;
                    }
                    if ui.button(crate::i18n::t("Cancel")).clicked() {
                        close = true;
                    }
                });
            }
        });
        if start {
            let p = self.picker.take().unwrap();
            if let Some((src, _)) = p.selected.and_then(|i| p.sources.into_iter().nth(i)) {
                let kind = if matches!(src.source, CaptureSource::Monitor(_)) {
                    StreamKind::Screen
                } else {
                    StreamKind::Application
                };
                self.picked = Some((src.source, src.title, kind, src.width, src.height));
                acts.push(if p.live {
                    Action::ApplyLive
                } else {
                    Action::StartStream
                });
            } else if p.live {
                // same source, new settings
                self.picked = current;
                acts.push(Action::ApplyLive);
            }
        } else if close {
            self.picker = None;
        }
    }
}
