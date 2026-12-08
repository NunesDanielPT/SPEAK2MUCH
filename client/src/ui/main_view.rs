//! Main layout inspired by TeamSpeak 3:
//! menu + toolbar | server tree  ‖ info / stream panel
//!                             | chat (tabs) at the bottom | status bar
#![allow(deprecated)]

use super::app::*;
use super::icons::{self, Icon};
use super::theme::{self, *};
use eframe::egui::{
    self, pos2, vec2, Align, Color32, Layout, Rect, RichText, Rounding, Sense, Stroke,
};
use s2m_proto::*;
use std::sync::atomic::Ordering;

const ROW: f32 = 24.0;
const INDENT: f32 = 18.0;

impl App {
    pub fn draw(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        if self.fullscreen && self.stage.is_some() {
            egui::CentralPanel::default()
                .frame(egui::Frame::none().fill(Color32::BLACK))
                .show(ctx, |ui| {
                    self.stage_view(ui, acts, true);
                });
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.fullscreen = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            }
            self.overlays(ctx, acts);
            return;
        }

        self.menu_bar(ctx, acts);
        self.toolbar(ctx, acts);
        self.status_bar(ctx);

        egui::TopBottomPanel::bottom("chat")
            .resizable(true)
            .default_height(230.0)
            .height_range(120.0..=600.0)
            .frame(
                egui::Frame::none()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                    .stroke(Stroke::new(1.0_f32, LINE)),
            )
            .show(ctx, |ui| self.chat_view(ui, acts));

        let watching = self
            .sess
            .as_ref()
            .map(|s| !s.watching.is_empty())
            .unwrap_or(false);
        let w = ctx.screen_rect().width();
        egui::SidePanel::right(if watching { "stage" } else { "info" })
            .resizable(true)
            .default_width(if watching { w * 0.55 } else { 360.0 })
            .width_range(280.0..=w * 0.75)
            .frame(
                egui::Frame::none()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::same(10.0))
                    .stroke(Stroke::new(1.0_f32, LINE)),
            )
            .show(ctx, |ui| {
                if watching && self.stage.is_some() {
                    self.stage_view(ui, acts, false);
                } else {
                    self.info_panel(ui, acts);
                }
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(6.0, 6.0)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::both()
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.tree(ui, acts));
            });

        self.options_window(ctx);
        self.overlays(ctx, acts);
    }

    fn overlays(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        self.dialogs(ctx, acts);
        self.draw_toasts(ctx);
    }

    // ================================================================ menu
    fn menu_bar(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        egui::TopBottomPanel::top("menubar")
            .frame(
                egui::Frame::none()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(8.0, 3.0)),
            )
            .show(ctx, |ui| {
                egui::menu::bar(ui, |ui| {
                    let connected = self.sess.is_some() || self.connecting.is_some();
                    ui.menu_button(crate::i18n::t("Connections"), |ui| {
                        if ui.button(crate::i18n::t("Connect…")).clicked() {
                            acts.push(Action::OpenConnect);
                            ui.close_menu();
                        }
                        if ui
                            .add_enabled(connected, egui::Button::new(crate::i18n::t("Disconnect")))
                            .clicked()
                        {
                            acts.push(Action::Disconnect);
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button(crate::i18n::t("Quit")).clicked() {
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                    ui.menu_button(crate::i18n::t("Bookmarks"), |ui| {
                        let bms = self.s.bookmarks.clone();
                        if bms.is_empty() {
                            ui.label(RichText::new(crate::i18n::t("No bookmarks")).color(DIM));
                        }
                        for bm in bms {
                            let l = if bm.label.is_empty() {
                                format!("{}:{}", bm.host, bm.port)
                            } else {
                                bm.label.clone()
                            };
                            if ui.button(l).clicked() {
                                acts.push(Action::Connect(bm));
                                ui.close_menu();
                            }
                        }
                        ui.separator();
                        if ui.button(crate::i18n::t("Manage bookmarks…")).clicked() {
                            self.open_options(SettingsTab::Account);
                            ui.close_menu();
                        }
                    });
                    ui.menu_button(crate::i18n::t("Me"), |ui| {
                        if ui
                            .button(if self.mic_muted {
                                crate::i18n::t("Unmute microphone")
                            } else {
                                crate::i18n::t("Mute microphone")
                            })
                            .clicked()
                        {
                            acts.push(Action::ToggleMic);
                            ui.close_menu();
                        }
                        if ui
                            .button(if self.speaker_muted {
                                crate::i18n::t("Unmute sound")
                            } else {
                                crate::i18n::t("Mute sound")
                            })
                            .clicked()
                        {
                            acts.push(Action::ToggleSpeaker);
                            ui.close_menu();
                        }
                        if ui
                            .button(if self.away {
                                crate::i18n::t("I'm back (clear away)")
                            } else {
                                crate::i18n::t("Go away")
                            })
                            .clicked()
                        {
                            acts.push(Action::ToggleAway);
                            ui.close_menu();
                        }
                        ui.separator();
                        let streaming = self
                            .sess
                            .as_ref()
                            .map(|s| s.my_stream.is_some())
                            .unwrap_or(false);
                        if ui
                            .add_enabled(
                                self.sess.is_some(),
                                egui::Button::new(if streaming {
                                    crate::i18n::t("Stop stream")
                                } else {
                                    crate::i18n::t("Share screen / application…")
                                }),
                            )
                            .clicked()
                        {
                            acts.push(if streaming {
                                Action::StopStream
                            } else {
                                Action::OpenPicker
                            });
                            ui.close_menu();
                        }
                    });
                    ui.menu_button(crate::i18n::t("Tools"), |ui| {
                        if ui.button(crate::i18n::t("Options…")).clicked() {
                            self.open_options(SettingsTab::Audio);
                            ui.close_menu();
                        }
                        if ui.button(crate::i18n::t("Hotkeys…")).clicked() {
                            self.open_options(SettingsTab::Hotkeys);
                            ui.close_menu();
                        }
                        if ui.button(crate::i18n::t("Check for updates")).clicked() {
                            acts.push(Action::CheckUpdates);
                            ui.close_menu();
                        }
                    });
                    ui.menu_button(crate::i18n::t("Help"), |ui| {
                        if ui.button(crate::i18n::t("About SPEAK2MUCH")).clicked() {
                            self.open_options(SettingsTab::About);
                            ui.close_menu();
                        }
                        if let Some(url) = crate::updater::project_url() {
                            ui.hyperlink_to("GitHub", url);
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(u) = &self.update {
                            let b = egui::Button::new(
                                RichText::new(crate::tr!("Update {} available", u.version))
                                    .small()
                                    .color(Color32::WHITE),
                            )
                            .fill(GREEN.linear_multiply(0.6));
                            if ui.add(b).clicked() {
                                acts.push(Action::InstallUpdate);
                            }
                        }
                    });
                });
            });
    }

    pub fn open_options(&mut self, tab: SettingsTab) {
        self.page = Page::Settings(tab);
        self.devices = crate::audio::list_devices();
        self.default_devices = crate::audio::default_device_names();
    }

    // ================================================================ toolbar
    fn toolbar(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        let accent = self.pal.accent;
        egui::TopBottomPanel::top("toolbar")
            .frame(
                egui::Frame::none()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                    .stroke(Stroke::new(1.0_f32, LINE)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let connected = self.sess.is_some() || self.connecting.is_some();
                    if theme::icon_button(
                        ui,
                        Icon::Connect,
                        false,
                        false,
                        accent,
                        crate::i18n::t("Connect to a server"),
                    )
                    .clicked()
                    {
                        acts.push(Action::OpenConnect);
                    }
                    if theme::icon_button(
                        ui,
                        Icon::Disconnect,
                        false,
                        connected,
                        accent,
                        crate::i18n::t("Disconnect"),
                    )
                    .clicked()
                        && connected
                    {
                        acts.push(Action::Disconnect);
                    }
                    sep(ui);
                    if theme::icon_button(
                        ui,
                        if self.mic_muted {
                            Icon::MicOff
                        } else {
                            Icon::Mic
                        },
                        false,
                        self.mic_muted,
                        accent,
                        crate::i18n::t("Microphone (mute/unmute)"),
                    )
                    .clicked()
                    {
                        acts.push(Action::ToggleMic);
                    }
                    if theme::icon_button(
                        ui,
                        if self.speaker_muted {
                            Icon::SpeakerOff
                        } else {
                            Icon::Speaker
                        },
                        false,
                        self.speaker_muted,
                        accent,
                        crate::i18n::t("Speakers (mute/unmute)"),
                    )
                    .clicked()
                    {
                        acts.push(Action::ToggleSpeaker);
                    }
                    if theme::icon_button(
                        ui,
                        Icon::Away,
                        self.away,
                        false,
                        accent,
                        crate::i18n::t("Away"),
                    )
                    .clicked()
                    {
                        acts.push(Action::ToggleAway);
                    }
                    sep(ui);
                    let streaming = self
                        .sess
                        .as_ref()
                        .map(|s| s.my_stream.is_some())
                        .unwrap_or(false);
                    if theme::icon_button(
                        ui,
                        if streaming { Icon::Live } else { Icon::Screen },
                        streaming,
                        false,
                        accent,
                        if streaming {
                            crate::i18n::t("Stop stream")
                        } else {
                            crate::i18n::t("Share screen / application (P2P)")
                        },
                    )
                    .clicked()
                    {
                        acts.push(if streaming {
                            Action::StopStream
                        } else {
                            Action::OpenPicker
                        });
                    }
                    sep(ui);
                    if theme::icon_button(
                        ui,
                        Icon::Star,
                        false,
                        false,
                        accent,
                        crate::i18n::t("Bookmarks / connect"),
                    )
                    .clicked()
                    {
                        acts.push(Action::OpenConnect);
                    }
                    if theme::icon_button(
                        ui,
                        Icon::Gear,
                        matches!(self.page, Page::Settings(_)),
                        false,
                        accent,
                        crate::i18n::t("Options"),
                    )
                    .clicked()
                    {
                        self.open_options(SettingsTab::Audio);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new("SPEAK2MUCH").strong().color(TEXT));
                        if let Some(t) = &self.mascot {
                            ui.image((t.id(), vec2(30.0, 30.0)));
                        }
                    });
                });
            });
    }

    // ================================================================ status bar
    fn status_bar(&mut self, ctx: &egui::Context) {
        let accent = self.pal.accent;
        egui::TopBottomPanel::bottom("status")
            .exact_height(26.0)
            .frame(
                egui::Frame::none()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(10.0, 3.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    match (&self.sess, &self.connecting) {
                        (Some(s), _) => {
                            dot(ui, GREEN);
                            let me = s.me().map(|m| m.nickname.clone()).unwrap_or_default();
                            ui.label(
                                RichText::new(crate::tr!(
                                    "Connected to {} as {}",
                                    s.server_name,
                                    me
                                ))
                                .small(),
                            );
                            let col = if s.ping < 60 {
                                GREEN
                            } else if s.ping < 150 {
                                AMBER
                            } else {
                                RED
                            };
                            ui.label(RichText::new(format!("  {} ms", s.ping)).small().color(col));
                            if let Some(st) = &s.my_stream {
                                let (n, fps) = self
                                    .p2p
                                    .as_ref()
                                    .map(|p| (p.viewer_count(), p.fps_out()))
                                    .unwrap_or((0, 0));
                                ui.label(
                                    RichText::new(crate::tr!(
                                        "   LIVE: {} — {} watching, {} fps",
                                        short(&st.title, 24),
                                        n,
                                        fps
                                    ))
                                    .small()
                                    .color(RED),
                                );
                            }
                        }
                        (None, Some(t)) => {
                            ui.spinner();
                            ui.label(
                                RichText::new(crate::tr!("Connecting to {}…", t))
                                    .small()
                                    .color(DIM),
                            );
                        }
                        (None, None) => {
                            dot(ui, FAINT);
                            ui.label(
                                RichText::new(crate::i18n::t("Disconnected"))
                                    .small()
                                    .color(DIM),
                            );
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let talking = self.audio.shared.self_talking.load(Ordering::Relaxed);
                        let thr = if self.s.vad && !self.s.vad_auto && !self.s.ptt {
                            Some(self.s.vad_threshold_db)
                        } else {
                            None
                        };
                        theme::level_meter(
                            ui,
                            self.audio.shared.level_db(),
                            thr,
                            talking,
                            accent,
                            120.0,
                        );
                        let mode = if self.mic_muted {
                            crate::i18n::t("mic muted")
                        } else if self.s.ptt {
                            "PTT"
                        } else if self.s.vad {
                            crate::i18n::t("voice activation")
                        } else {
                            crate::i18n::t("continuous")
                        };
                        icons::icon(
                            ui,
                            if self.mic_muted {
                                Icon::MicOff
                            } else {
                                Icon::Mic
                            },
                            14.0,
                            if self.mic_muted {
                                RED
                            } else if talking {
                                GREEN
                            } else {
                                DIM
                            },
                        );
                        ui.label(RichText::new(mode).small().color(DIM));
                    });
                });
            });
    }

    // ================================================================ server tree
    fn tree(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let Some(s) = &self.sess else {
            self.welcome_screen(ui, acts);
            return;
        };
        ui.spacing_mut().item_spacing.y = 0.0;
        let sel = self.selected == Sel::Server;
        let name = s.server_name.clone();
        let (rect, resp) = row(ui, sel);
        icons::paint(
            ui.painter(),
            icon_rect(rect, 0),
            Icon::Server,
            self.pal.accent,
        );
        ui.painter().text(
            text_pos(rect, 0),
            egui::Align2::LEFT_CENTER,
            &name,
            egui::FontId::proportional(14.5),
            TEXT,
        );
        if resp.clicked() {
            self.selected = Sel::Server;
        }
        resp.context_menu(|ui| {
            if ui.button(crate::i18n::t("Create channel…")).clicked() {
                acts.push(Action::NewChannel(None));
                ui.close_menu();
            }
        });
        let mut roots: Vec<(i32, String, u32)> = s
            .channels
            .values()
            .filter(|c| c.parent.is_none())
            .map(|c| (c.order, c.name.clone(), c.id))
            .collect();
        roots.sort();
        for (_, _, id) in roots {
            self.channel_node(ui, id, 1, acts);
        }
    }

    fn channel_node(&mut self, ui: &mut egui::Ui, id: u32, depth: usize, acts: &mut Vec<Action>) {
        let s = self.sess.as_ref().unwrap();
        let Some(ch) = s.channels.get(&id).cloned() else {
            return;
        };
        let accent = self.pal.accent;
        let here = s.my_channel() == id;
        let is_admin = s.is_admin;
        let mut users: Vec<ClientInfo> = s
            .clients
            .values()
            .filter(|c| c.channel_id == id)
            .cloned()
            .collect();
        users.sort_by_key(|c| c.nickname.to_lowercase());
        let mut kids: Vec<(i32, String, u32)> = s
            .channels
            .values()
            .filter(|c| c.parent == Some(id))
            .map(|c| (c.order, c.name.clone(), c.id))
            .collect();
        kids.sort();

        let sel = self.selected == Sel::Channel(id);
        let (rect, resp) = row(ui, sel);
        let p = ui.painter();
        let full = ch.max_clients > 0 && users.len() as u32 >= ch.max_clients;
        let col = if here {
            accent
        } else if full {
            RED
        } else {
            DIM
        };
        icons::paint(p, icon_rect(rect, depth), Icon::Channel, col);
        p.text(
            text_pos(rect, depth),
            egui::Align2::LEFT_CENTER,
            &ch.name,
            egui::FontId::proportional(14.0),
            if here {
                TEXT
            } else {
                Color32::from_rgb(196, 200, 216)
            },
        );
        let mut rx = rect.right() - 8.0;
        if ch.has_password {
            icons::paint(
                p,
                Rect::from_center_size(pos2(rx - 7.0, rect.center().y), vec2(13.0, 13.0)),
                Icon::Lock,
                AMBER,
            );
            rx -= 20.0;
        }
        if ch.max_clients > 0 {
            p.text(
                pos2(rx, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                format!("{}/{}", users.len(), ch.max_clients),
                egui::FontId::proportional(11.0),
                FAINT,
            );
        }
        let resp = if ch.topic.is_empty() {
            resp
        } else {
            resp.on_hover_text(&ch.topic)
        };
        if resp.clicked() {
            self.selected = Sel::Channel(id);
        }
        if resp.double_clicked() && !here {
            acts.push(if ch.has_password && !is_admin {
                Action::AskPassword(id)
            } else {
                Action::Join(id)
            });
        }
        resp.context_menu(|ui| {
            if !here && ui.button(crate::i18n::t("Join channel")).clicked() {
                acts.push(if ch.has_password && !is_admin {
                    Action::AskPassword(id)
                } else {
                    Action::Join(id)
                });
                ui.close_menu();
            }
            if ui.button(crate::i18n::t("Create subchannel…")).clicked() {
                acts.push(Action::NewChannel(Some(id)));
                ui.close_menu();
            }
            if (is_admin || (!ch.permanent && here))
                && ui.button(crate::i18n::t("Edit channel…")).clicked()
            {
                acts.push(Action::EditChannel(id));
                ui.close_menu();
            }
            if (is_admin || !ch.permanent)
                && ui
                    .button(RichText::new(crate::i18n::t("Delete channel")).color(RED))
                    .clicked()
            {
                acts.push(Action::DeleteChannel(id));
                ui.close_menu();
            }
        });

        for u in users {
            self.user_row(ui, &u, depth + 1, acts);
        }
        for (_, _, k) in kids {
            self.channel_node(ui, k, depth + 1, acts);
        }
    }

    fn user_row(
        &mut self,
        ui: &mut egui::Ui,
        u: &ClientInfo,
        depth: usize,
        acts: &mut Vec<Action>,
    ) {
        let s = self.sess.as_ref().unwrap();
        let accent = self.pal.accent;
        let me = u.id == s.my_id;
        let is_admin = s.is_admin;
        let watching = s.watching.contains(&u.id);
        let talking = (if me {
            self.audio.shared.self_talking.load(Ordering::Relaxed)
        } else {
            self.audio.shared.is_talking(u.id)
        }) && !u.input_muted;
        let sel = self.selected == Sel::Client(u.id);
        let (rect, resp) = row(ui, sel);
        let p = ui.painter();
        let ir = icon_rect(rect, depth);
        if u.output_muted {
            icons::paint(p, ir, Icon::SpeakerOff, RED);
        } else if u.input_muted {
            icons::paint(p, ir, Icon::MicOff, RED);
        } else if u.away {
            icons::paint(p, ir, Icon::Away, AMBER);
        } else if talking {
            let t = ui.input(|i| i.time) as f32;
            let pulse = (t * 7.0).sin() * 0.5 + 0.5;
            p.circle_filled(ir.center(), 7.5 + pulse * 1.5, GREEN.linear_multiply(0.25));
            p.circle_filled(ir.center(), 5.5, GREEN);
            ui.ctx().request_repaint();
        } else {
            p.circle_filled(ir.center(), 5.5, Color32::from_rgb(70, 110, 190));
            p.circle_stroke(
                ir.center(),
                5.5,
                Stroke::new(1.0_f32, Color32::from_rgb(120, 160, 235)),
            );
        }
        let mut name = u.nickname.clone();
        if u.away && !u.away_message.is_empty() {
            name = format!("{name}  [{}]", u.away_message);
        }
        let name_col = if u.away {
            FAINT
        } else if me {
            Color32::WHITE
        } else {
            Color32::from_rgb(214, 218, 232)
        };
        let tw = p
            .text(
                text_pos(rect, depth),
                egui::Align2::LEFT_CENTER,
                &name,
                egui::FontId::proportional(14.0),
                name_col,
            )
            .width();
        let mut bx = text_pos(rect, depth).x + tw + 8.0;
        if u.is_admin {
            icons::paint(
                p,
                Rect::from_center_size(pos2(bx + 6.0, rect.center().y), vec2(12.0, 12.0)),
                Icon::Star,
                AMBER,
            );
            bx += 18.0;
        }
        let mut live_rect = None;
        if u.stream.is_some() {
            let label = if watching {
                crate::i18n::t("WATCHING")
            } else {
                crate::i18n::t("LIVE")
            };
            let r = Rect::from_min_size(pos2(bx, rect.center().y - 8.0), vec2(58.0, 16.0));
            p.rect_filled(r, Rounding::same(4.0), if watching { accent } else { RED });
            p.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(10.5),
                Color32::WHITE,
            );
            live_rect = Some(r);
        }
        if resp.clicked() {
            let on_live = live_rect
                .zip(resp.interact_pointer_pos())
                .map(|(r, p)| r.contains(p))
                .unwrap_or(false);
            if on_live && !me {
                acts.push(if watching {
                    Action::Unwatch(u.id)
                } else {
                    Action::Watch(u.id)
                });
            }
            self.selected = Sel::Client(u.id);
        }
        if resp.double_clicked() && !me {
            acts.push(Action::OpenPrivate(u.id));
        }
        let uid = u.id;
        let ident = u.identity.clone();
        let has_stream = u.stream.is_some();
        resp.context_menu(|ui| {
            if me {
                ui.label(RichText::new(crate::i18n::t("You")).color(DIM));
                return;
            }
            if ui.button(crate::i18n::t("Send private message")).clicked() {
                acts.push(Action::OpenPrivate(uid));
                ui.close_menu();
            }
            if ui.button(crate::i18n::t("Poke…")).clicked() {
                acts.push(Action::Poke(uid));
                ui.close_menu();
            }
            if has_stream
                && ui
                    .button(if watching {
                        crate::i18n::t("Stop watching the stream")
                    } else {
                        crate::i18n::t("Watch stream")
                    })
                    .clicked()
            {
                acts.push(if watching {
                    Action::Unwatch(uid)
                } else {
                    Action::Watch(uid)
                });
                ui.close_menu();
            }
            ui.separator();
            ui.label(
                RichText::new(crate::i18n::t("Volume for this user"))
                    .small()
                    .color(DIM),
            );
            let mut v = self.s.user_volumes.get(&ident).copied().unwrap_or(1.0);
            if ui
                .add(
                    egui::Slider::new(&mut v, 0.0..=2.0)
                        .custom_formatter(|x, _| format!("{:.0}%", x * 100.0)),
                )
                .changed()
            {
                self.s.user_volumes.insert(ident.clone(), v);
            }
            if is_admin {
                ui.separator();
                if ui.button(crate::i18n::t("Move to my channel")).clicked() {
                    acts.push(Action::MoveHere(uid));
                    ui.close_menu();
                }
                if ui
                    .button(RichText::new(crate::i18n::t("Kick from server")).color(RED))
                    .clicked()
                {
                    acts.push(Action::Kick(uid));
                    ui.close_menu();
                }
            }
        });
    }

    fn welcome_screen(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let accent = self.pal.accent;
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.10).max(10.0));
            if let Some(t) = &self.mascot {
                let bob = ((ui.input(|i| i.time) * 9.0).sin() * 2.5) as f32;
                ui.add_space(6.0 + bob);
                ui.image((t.id(), vec2(170.0, 170.0)));
                ui.add_space(6.0 - bob);
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(33));
            }
            ui.label(RichText::new("SPEAK2MUCH").size(30.0).strong());
            ui.label(
                RichText::new(crate::i18n::t(
                    "Talk freely. Share your screen without going through servers.",
                ))
                .color(DIM),
            );
            ui.add_space(14.0);
            let b = egui::Button::new(
                RichText::new(crate::i18n::t("Connect to a server"))
                    .size(15.0)
                    .color(Color32::WHITE),
            )
            .fill(accent)
            .min_size(vec2(240.0, 38.0))
            .rounding(Rounding::same(8.0));
            if ui.add(b).clicked() {
                acts.push(Action::OpenConnect);
            }
            let bms = self.s.bookmarks.clone();
            if !bms.is_empty() {
                ui.add_space(12.0);
                ui.label(
                    RichText::new(crate::i18n::t("BOOKMARKS"))
                        .small()
                        .color(FAINT),
                );
                for bm in bms {
                    let l = if bm.label.is_empty() {
                        format!("{}:{}", bm.host, bm.port)
                    } else {
                        bm.label.clone()
                    };
                    if ui
                        .add(egui::Button::new(l).min_size(vec2(240.0, 30.0)))
                        .clicked()
                    {
                        acts.push(Action::Connect(bm));
                    }
                }
            }
            ui.add_space(14.0);
            let mic = self.audio.shared.input_error.lock().clone();
            let out = self.audio.shared.output_error.lock().clone();
            for e in [mic, out].into_iter().flatten() {
                ui.label(RichText::new(crate::tr!("Warning: {}", e)).color(AMBER));
            }
        });
    }

    // ================================================================ info panel
    fn info_panel(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let accent = self.pal.accent;
        let Some(s) = &self.sess else {
            ui.vertical_centered(|ui| {
                ui.add_space(30.0);
                icons::icon(ui, Icon::Info, 36.0, FAINT);
                ui.add_space(6.0);
                ui.label(RichText::new(crate::i18n::t("Not connected")).size(18.0).strong());
                ui.add(egui::Label::new(RichText::new(crate::i18n::t("Connect to a server to see the channels, who is talking and the live streams.")).color(DIM)).wrap());
            });
            return;
        };
        let mut new_sel = None;
        let mut vol_change = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| match self.selected {
                Sel::Server => {
                    header(ui, Icon::Server, &s.server_name, accent);
                    kv(ui, crate::i18n::t("Address"), &s.host_label);
                    kv(ui, "Ping", &format!("{} ms", s.ping));
                    kv(ui, crate::i18n::t("Users"), &s.clients.len().to_string());
                    kv(
                        ui,
                        crate::i18n::t("Channels"),
                        &s.channels.len().to_string(),
                    );
                    kv(
                        ui,
                        crate::i18n::t("Permissions"),
                        if s.is_admin {
                            crate::i18n::t("Administrator")
                        } else {
                            crate::i18n::t("User")
                        },
                    );
                    let streams: Vec<(u32, String, String)> = s
                        .clients
                        .values()
                        .filter_map(|c| {
                            c.stream
                                .as_ref()
                                .map(|st| (c.id, c.nickname.clone(), st.title.clone()))
                        })
                        .collect();
                    if !streams.is_empty() {
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(crate::i18n::t("LIVE STREAMS"))
                                .small()
                                .color(FAINT),
                        );
                        for (id, n, t) in streams {
                            if id != s.my_id
                                && ui
                                    .add(
                                        egui::Button::new(format!("{n} — {}", short(&t, 28)))
                                            .min_size(vec2(ui.available_width(), 28.0)),
                                    )
                                    .clicked()
                            {
                                acts.push(Action::Watch(id));
                            }
                        }
                    }
                }
                Sel::Channel(id) => {
                    let Some(ch) = s.channels.get(&id) else {
                        new_sel = Some(Sel::Server);
                        return;
                    };
                    let here = s.my_channel() == id;
                    header(ui, Icon::Channel, &ch.name, accent);
                    if !ch.topic.is_empty() {
                        ui.add(egui::Label::new(RichText::new(&ch.topic).color(DIM)).wrap());
                        ui.add_space(6.0);
                    }
                    let n = s.clients.values().filter(|c| c.channel_id == id).count();
                    kv(
                        ui,
                        crate::i18n::t("Users"),
                        &if ch.max_clients > 0 {
                            format!("{n} / {}", ch.max_clients)
                        } else {
                            n.to_string()
                        },
                    );
                    kv(
                        ui,
                        crate::i18n::t("Type"),
                        if ch.permanent {
                            crate::i18n::t("Permanent")
                        } else {
                            crate::i18n::t("Temporary")
                        },
                    );
                    kv(
                        ui,
                        crate::i18n::t("Password"),
                        if ch.has_password {
                            crate::i18n::t("Yes")
                        } else {
                            crate::i18n::t("No")
                        },
                    );
                    ui.add_space(10.0);
                    if !here {
                        let b = egui::Button::new(
                            RichText::new(crate::i18n::t("Join channel")).color(Color32::WHITE),
                        )
                        .fill(accent)
                        .min_size(vec2(ui.available_width(), 32.0));
                        if ui.add(b).clicked() {
                            acts.push(if ch.has_password && !s.is_admin {
                                Action::AskPassword(id)
                            } else {
                                Action::Join(id)
                            });
                        }
                    } else {
                        ui.label(
                            RichText::new(crate::i18n::t("You are in this channel")).color(GREEN),
                        );
                    }
                }
                Sel::Client(id) => {
                    let Some(u) = s.clients.get(&id) else {
                        new_sel = Some(Sel::Server);
                        return;
                    };
                    let me = id == s.my_id;
                    let talking = if me {
                        self.audio.shared.self_talking.load(Ordering::Relaxed)
                    } else {
                        self.audio.shared.is_talking(id)
                    };
                    ui.horizontal(|ui| {
                        theme::avatar(
                            ui,
                            &u.nickname,
                            &u.identity,
                            52.0,
                            talking && !u.input_muted,
                            accent,
                        );
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&u.nickname).size(19.0).strong());
                            let st = if u.away {
                                crate::i18n::t("Away")
                            } else if u.input_muted {
                                crate::i18n::t("Microphone muted")
                            } else if talking {
                                crate::i18n::t("Talking")
                            } else {
                                crate::i18n::t("Online")
                            };
                            ui.label(RichText::new(st).color(if talking { GREEN } else { DIM }));
                        });
                    });
                    ui.add_space(8.0);
                    kv(
                        ui,
                        crate::i18n::t("Channel"),
                        &s.channels
                            .get(&u.channel_id)
                            .map(|c| c.name.clone())
                            .unwrap_or_default(),
                    );
                    kv(
                        ui,
                        crate::i18n::t("Microphone"),
                        if u.input_muted {
                            crate::i18n::t("Muted")
                        } else {
                            crate::i18n::t("On")
                        },
                    );
                    kv(
                        ui,
                        crate::i18n::t("Sound"),
                        if u.output_muted {
                            crate::i18n::t("Muted")
                        } else {
                            crate::i18n::t("On")
                        },
                    );
                    if u.is_admin {
                        kv(
                            ui,
                            crate::i18n::t("Permissions"),
                            crate::i18n::t("Administrator"),
                        );
                    }
                    if let Some(st) = &u.stream {
                        ui.add_space(10.0);
                        egui::Frame::none()
                            .fill(CARD)
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::same(10.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    icons::icon(ui, Icon::Live, 18.0, RED);
                                    ui.label(
                                        RichText::new(crate::i18n::t("LIVE")).strong().color(RED),
                                    );
                                });
                                ui.label(RichText::new(&st.title).strong());
                                ui.label(
                                    RichText::new(format!(
                                        "{}×{} · {} fps{}",
                                        st.width,
                                        st.height,
                                        st.fps,
                                        if st.has_audio {
                                            crate::i18n::t(" · with audio")
                                        } else {
                                            ""
                                        }
                                    ))
                                    .small()
                                    .color(DIM),
                                );
                                if !me {
                                    let w = s.watching.contains(&id);
                                    let b = egui::Button::new(
                                        RichText::new(if w {
                                            crate::i18n::t("Stop watching")
                                        } else {
                                            crate::i18n::t("Watch stream")
                                        })
                                        .color(Color32::WHITE),
                                    )
                                    .fill(if w {
                                        CARD_HI
                                    } else {
                                        RED.linear_multiply(0.85)
                                    })
                                    .min_size(vec2(ui.available_width(), 30.0));
                                    if ui.add(b).clicked() {
                                        acts.push(if w {
                                            Action::Unwatch(id)
                                        } else {
                                            Action::Watch(id)
                                        });
                                    }
                                }
                            });
                    }
                    if !me {
                        ui.add_space(10.0);
                        ui.label(RichText::new(crate::i18n::t("Volume")).small().color(DIM));
                        let mut v = self.s.user_volumes.get(&u.identity).copied().unwrap_or(1.0);
                        if ui
                            .add(
                                egui::Slider::new(&mut v, 0.0..=2.0)
                                    .custom_formatter(|x, _| format!("{:.0}%", x * 100.0)),
                            )
                            .changed()
                        {
                            vol_change = Some((u.identity.clone(), v));
                        }
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui.button(crate::i18n::t("Private message")).clicked() {
                                acts.push(Action::OpenPrivate(id));
                            }
                            if ui.button(crate::i18n::t("Poke")).clicked() {
                                acts.push(Action::Poke(id));
                            }
                        });
                    }
                }
            });
        if let Some(s) = new_sel {
            self.selected = s;
        }
        if let Some((i, v)) = vol_change {
            self.s.user_volumes.insert(i, v);
        }
    }

    // ================================================================ stage (stream)
    fn stage_view(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>, fullscreen: bool) {
        let accent = self.pal.accent;
        let Some(s) = &self.sess else { return };
        let watching: Vec<u32> = s.watching.iter().copied().collect();
        let Some(cur) = self
            .stage
            .filter(|c| watching.contains(c))
            .or(watching.first().copied())
        else {
            return;
        };
        self.stage = Some(cur);
        let name = s.name_of(cur);
        let info = s
            .clients
            .get(&cur)
            .and_then(|c| c.stream.clone())
            .unwrap_or_default();
        let names: Vec<(u32, String)> = watching.iter().map(|id| (*id, s.name_of(*id))).collect();
        let view = self.p2p.as_ref().and_then(|p| p.view(cur));
        let connected = view
            .as_ref()
            .map(|v| v.connected.load(Ordering::Relaxed))
            .unwrap_or(false);
        let kbps = view
            .as_ref()
            .map(|v| v.kbps.load(Ordering::Relaxed))
            .unwrap_or(0);

        if !fullscreen {
            ui.horizontal(|ui| {
                icons::icon(ui, Icon::Live, 18.0, RED);
                ui.label(RichText::new(format!("{name} — {}", info.title)).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::icon_button(
                        ui,
                        Icon::Close,
                        false,
                        false,
                        accent,
                        crate::i18n::t("Stop watching"),
                    )
                    .clicked()
                    {
                        acts.push(Action::Unwatch(cur));
                    }
                    if theme::icon_button(
                        ui,
                        Icon::Fullscreen,
                        false,
                        false,
                        accent,
                        crate::i18n::t("Fullscreen (Esc to exit)"),
                    )
                    .clicked()
                    {
                        self.fullscreen = true;
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
                    }
                });
            });
            if names.len() > 1 {
                ui.horizontal(|ui| {
                    for (id, n) in &names {
                        if ui.selectable_label(*id == cur, n).clicked() {
                            self.stage = Some(*id);
                        }
                    }
                });
            }
        }
        let full = ui.available_rect_before_wrap();
        let footer = if fullscreen { 0.0 } else { 26.0 };
        let vid = Rect::from_min_max(full.min, pos2(full.max.x, full.max.y - footer));
        ui.allocate_rect(full, Sense::hover());
        ui.painter().rect_filled(
            vid,
            Rounding::same(if fullscreen { 0.0 } else { 8.0 }),
            Color32::from_rgb(4, 5, 8),
        );
        if let Some((tex, _)) = self.textures.get(&cur) {
            let sz = tex.size_vec2();
            let scale = (vid.width() / sz.x).min(vid.height() / sz.y);
            let r = Rect::from_center_size(vid.center(), sz * scale);
            ui.painter().image(
                tex.id(),
                r,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            let msg = if connected {
                crate::i18n::t("Waiting for the first frame…")
            } else {
                crate::i18n::t("Setting up a direct P2P connection…")
            };
            ui.painter().text(
                vid.center(),
                egui::Align2::CENTER_CENTER,
                msg,
                egui::FontId::proportional(15.0),
                DIM,
            );
        }
        if !fullscreen {
            let f = Rect::from_min_max(pos2(full.min.x, vid.max.y + 4.0), full.max);
            let mut c = ui.child_ui(f, Layout::left_to_right(Align::Center), None);
            c.label(
                RichText::new(crate::tr!(
                    "{}×{} · {} fps · {} kbps · direct P2P",
                    info.width,
                    info.height,
                    info.fps,
                    kbps
                ))
                .small()
                .color(DIM),
            );
            if info.has_audio {
                c.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut g = *self.audio.shared.stream_gain.read();
                    ui.add(egui::Slider::new(&mut g, 0.0..=1.5).show_value(false));
                    ui.label(RichText::new(crate::i18n::t("Volume")).small().color(DIM));
                    *self.audio.shared.stream_gain.write() = g;
                });
            }
        } else {
            let bar =
                Rect::from_min_size(full.min + vec2(12.0, 12.0), vec2(full.width() - 24.0, 36.0));
            let mut c = ui.child_ui(bar, Layout::left_to_right(Align::Center), None);
            egui::Frame::none()
                .fill(Color32::from_black_alpha(170))
                .rounding(Rounding::same(8.0))
                .inner_margin(egui::Margin::symmetric(10.0, 4.0))
                .show(&mut c, |ui| {
                    ui.label(
                        RichText::new(crate::tr!("{} — {}   ·   Esc to exit", name, info.title))
                            .strong(),
                    );
                    if theme::icon_button(
                        ui,
                        Icon::Close,
                        false,
                        false,
                        accent,
                        crate::i18n::t("Exit fullscreen"),
                    )
                    .clicked()
                    {
                        self.fullscreen = false;
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                    }
                });
        }
    }

    // ================================================================ chat
    fn chat_view(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let accent = self.pal.accent;
        let Some(s) = &self.sess else {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.4);
                ui.label(
                    RichText::new(crate::i18n::t(
                        "The chat shows up here once you're connected.",
                    ))
                    .color(FAINT),
                );
            });
            return;
        };
        let names: Vec<(ChatKey, String, u32)> = s
            .chat_order
            .iter()
            .map(|k| {
                let n = match k {
                    ChatKey::Server => s.server_name.clone(),
                    ChatKey::Channel => s
                        .channels
                        .get(&s.my_channel())
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| crate::i18n::t("Channel").into()),
                    ChatKey::Private(id) => s.name_of(*id),
                };
                (*k, n, s.unread.get(k).copied().unwrap_or(0))
            })
            .collect();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (k, n, unread) in &names {
                let sel = *k == self.active_chat;
                let ic = match k {
                    ChatKey::Server => Icon::Server,
                    ChatKey::Channel => Icon::Channel,
                    ChatKey::Private(_) => Icon::User,
                };
                let (resp, close) = tab(
                    ui,
                    ic,
                    n,
                    *unread,
                    sel,
                    accent,
                    matches!(k, ChatKey::Private(_)),
                );
                if close {
                    acts.push(Action::CloseChat(*k));
                } else if resp.clicked() {
                    self.active_chat = *k;
                }
            }
        });
        if let Some(s) = self.sess.as_mut() {
            s.unread.remove(&self.active_chat);
        }
        let s = self.sess.as_ref().unwrap();
        let lines = s.chats.get(&self.active_chat);
        let font = self.s.chat_font;
        let ts = self.s.chat_timestamps;
        let input_h = 36.0;
        let log_h = (ui.available_height() - input_h - 18.0).max(40.0);
        egui::Frame::none()
            .fill(BG)
            .rounding(Rounding::same(6.0))
            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .max_height(log_h)
                    .min_scrolled_height(log_h)
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let Some(lines) = lines else {
                            ui.label(
                                RichText::new(crate::i18n::t("No messages yet.")).color(FAINT),
                            );
                            return;
                        };
                        for l in lines {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if ts {
                                    ui.label(
                                        RichText::new(format!("<{}>", l.time))
                                            .size(font - 1.0)
                                            .color(FAINT),
                                    );
                                }
                                if l.system {
                                    ui.label(
                                        RichText::new(&l.text)
                                            .italics()
                                            .size(font)
                                            .color(Color32::from_rgb(130, 170, 240)),
                                    );
                                } else {
                                    ui.label(
                                        RichText::new(format!("\"{}\":", l.from))
                                            .strong()
                                            .size(font)
                                            .color(theme::hash_color(&l.from)),
                                    );
                                    ui.label(RichText::new(&l.text).size(font));
                                }
                            });
                        }
                    });
            });
        ui.add_space(4.0);
        let hint = match self.active_chat {
            ChatKey::Channel => crate::i18n::t("Type to the channel and press Enter…"),
            ChatKey::Server => crate::i18n::t("Type to the whole server and press Enter…"),
            ChatKey::Private(_) => crate::i18n::t("Private message…"),
        };
        let r = ui.add(
            egui::TextEdit::singleline(&mut self.chat_input)
                .hint_text(hint)
                .desired_width(f32::INFINITY)
                .margin(vec2(8.0, 7.0)),
        );
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            let t = std::mem::take(&mut self.chat_input);
            if !t.trim().is_empty() {
                acts.push(Action::SendChat(self.active_chat, t));
            }
            r.request_focus();
        }
    }

    fn draw_toasts(&mut self, ctx: &egui::Context) {
        if self.toasts.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::new("toasts"))
            .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-16.0, -40.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.with_layout(Layout::bottom_up(Align::Max), |ui| {
                    for t in self.toasts.iter().rev() {
                        let col = match t.kind {
                            ToastKind::Info => self.pal.accent,
                            ToastKind::Ok => GREEN,
                            ToastKind::Warn => AMBER,
                            ToastKind::Poke => CYAN,
                        };
                        egui::Frame::none()
                            .fill(CARD_HI)
                            .rounding(Rounding::same(8.0))
                            .stroke(Stroke::new(1.0_f32, col.linear_multiply(0.7)))
                            .inner_margin(egui::Margin::symmetric(12.0, 9.0))
                            .shadow(egui::epaint::Shadow {
                                offset: vec2(0.0, 6.0),
                                blur: 18.0,
                                spread: 0.0,
                                color: Color32::from_black_alpha(120),
                            })
                            .show(ui, |ui| {
                                ui.set_max_width(360.0);
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    let (r, _) =
                                        ui.allocate_exact_size(vec2(4.0, 18.0), Sense::hover());
                                    ui.painter().rect_filled(r, Rounding::same(2.0), col);
                                    ui.add(egui::Label::new(&t.text).wrap());
                                });
                            });
                        ui.add_space(6.0);
                    }
                });
            });
    }
}

// ================================================================ helpers
fn row(ui: &mut egui::Ui, selected: bool) -> (Rect, egui::Response) {
    let w = ui.available_width().max(260.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, ROW), Sense::click());
    if selected {
        ui.painter()
            .rect_filled(rect, Rounding::same(4.0), Color32::from_rgb(44, 52, 86));
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, Rounding::same(4.0), CARD);
    }
    (rect, resp)
}

fn icon_rect(rect: Rect, depth: usize) -> Rect {
    Rect::from_center_size(
        pos2(rect.left() + 14.0 + depth as f32 * INDENT, rect.center().y),
        vec2(15.0, 15.0),
    )
}

fn text_pos(rect: Rect, depth: usize) -> egui::Pos2 {
    pos2(rect.left() + 28.0 + depth as f32 * INDENT, rect.center().y)
}

fn sep(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(9.0, 26.0), Sense::hover());
    ui.painter().line_segment(
        [
            pos2(r.center().x, r.top() + 4.0),
            pos2(r.center().x, r.bottom() - 4.0),
        ],
        Stroke::new(1.0_f32, LINE),
    );
}

fn dot(ui: &mut egui::Ui, col: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 4.0, col);
}

fn header(ui: &mut egui::Ui, ic: Icon, title: &str, accent: Color32) {
    ui.horizontal(|ui| {
        icons::icon(ui, ic, 22.0, accent);
        ui.label(RichText::new(title).size(19.0).strong());
    });
    ui.add_space(6.0);
}

fn kv(ui: &mut egui::Ui, k: &str, v: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(110.0, 18.0), Sense::hover());
        ui.painter().text(
            r.left_center(),
            egui::Align2::LEFT_CENTER,
            k,
            egui::FontId::proportional(13.0),
            DIM,
        );
        ui.label(v);
    });
}

/// chat tab; returns (response, close requested)
fn tab(
    ui: &mut egui::Ui,
    ic: Icon,
    label: &str,
    unread: u32,
    sel: bool,
    accent: Color32,
    closable: bool,
) -> (egui::Response, bool) {
    let font = egui::FontId::proportional(13.0);
    let tw = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), TEXT)
        .size()
        .x;
    let extra = if unread > 0 { 24.0 } else { 0.0 } + if closable { 18.0 } else { 0.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(tw + 36.0 + extra, 26.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(
        rect,
        Rounding {
            nw: 6.0,
            ne: 6.0,
            sw: 0.0,
            se: 0.0,
        },
        if sel {
            BG
        } else if resp.hovered() {
            CARD_HI
        } else {
            CARD
        },
    );
    if sel {
        p.line_segment(
            [
                rect.left_top() + vec2(4.0, 0.0),
                rect.right_top() - vec2(4.0, 0.0),
            ],
            Stroke::new(2.0_f32, accent),
        );
    }
    icons::paint(
        p,
        Rect::from_center_size(pos2(rect.left() + 14.0, rect.center().y), vec2(13.0, 13.0)),
        ic,
        if sel { accent } else { DIM },
    );
    p.text(
        pos2(rect.left() + 26.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font,
        if sel { TEXT } else { DIM },
    );
    let mut x = rect.left() + 30.0 + tw;
    if unread > 0 {
        let b = Rect::from_min_size(pos2(x, rect.center().y - 8.0), vec2(20.0, 16.0));
        p.rect_filled(b, Rounding::same(8.0), RED);
        p.text(
            b.center(),
            egui::Align2::CENTER_CENTER,
            unread.min(99).to_string(),
            egui::FontId::proportional(10.0),
            Color32::WHITE,
        );
        x += 24.0;
    }
    let mut close = false;
    if closable {
        let cr = Rect::from_center_size(pos2(x + 7.0, rect.center().y), vec2(12.0, 12.0));
        let hover = resp
            .hover_pos()
            .map(|p| cr.expand(3.0).contains(p))
            .unwrap_or(false);
        icons::paint(p, cr, Icon::Close, if hover { RED } else { FAINT });
        close = resp.clicked() && hover;
    }
    (resp, close)
}

pub fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}
