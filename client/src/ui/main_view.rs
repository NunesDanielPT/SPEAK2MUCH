#![allow(deprecated)]
use super::app::*;
use super::theme::{self, *};
use eframe::egui::{self, Align, Color32, Layout, RichText, Rounding, Stroke};
use s2m_proto::*;
use std::sync::atomic::Ordering;

impl App {
    pub fn draw(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        let accent = self.pal.accent;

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

        // ---------------- barra lateral (rail)
        egui::SidePanel::left("rail")
            .exact_width(64.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(10.0, 14.0)),
            )
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    logo(ui, accent);
                    ui.add_space(18.0);
                    let home = self.page == Page::Home;
                    if theme::icon_button(ui, "💬", home, false, accent, "Conversa").clicked() {
                        self.page = Page::Home;
                    }
                    ui.add_space(6.0);
                    let set = matches!(self.page, Page::Settings(_));
                    if theme::icon_button(ui, "⚙", set, false, accent, "Definições").clicked() {
                        self.page = if set {
                            Page::Home
                        } else {
                            Page::Settings(SettingsTab::Audio)
                        };
                        self.devices = crate::audio::list_devices();
                    }
                    ui.add_space(6.0);
                    let connected = self.sess.is_some() || self.connecting.is_some();
                    if theme::icon_button(
                        ui,
                        "⏻",
                        connected,
                        false,
                        accent,
                        if connected {
                            "Desligar"
                        } else {
                            "Ligar a um servidor"
                        },
                    )
                    .clicked()
                    {
                        acts.push(if connected {
                            Action::Disconnect
                        } else {
                            Action::OpenConnect
                        });
                    }
                    ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                        if theme::icon_button(
                            ui,
                            "ℹ",
                            self.page == Page::Settings(SettingsTab::About),
                            false,
                            accent,
                            "Sobre",
                        )
                        .clicked()
                        {
                            self.page = Page::Settings(SettingsTab::About);
                        }
                    });
                });
            });

        // ---------------- canais + dock
        egui::SidePanel::left("channels")
            .default_width(290.0)
            .width_range(230.0..=420.0)
            .frame(
                egui::Frame::none()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::same(12.0)),
            )
            .show(ctx, |ui| {
                self.server_header(ui, acts);
                ui.add_space(8.0);
                let dock_h = 118.0;
                let avail = ui.available_height() - dock_h;
                egui::ScrollArea::vertical()
                    .max_height(avail.max(80.0))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.channel_tree(ui, acts);
                    });
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    self.voice_dock(ui, acts);
                });
            });

        // ---------------- área central
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG)
                    .inner_margin(egui::Margin::same(14.0)),
            )
            .show(ctx, |ui| match self.page {
                Page::Settings(tab) => self.settings_page(ui, tab),
                Page::Home => {
                    let watching = self
                        .sess
                        .as_ref()
                        .map(|s| !s.watching.is_empty())
                        .unwrap_or(false);
                    if watching && self.stage.is_some() {
                        let h = (ui.available_height() * 0.66).max(220.0);
                        ui.allocate_ui(egui::vec2(ui.available_width(), h), |ui| {
                            self.stage_view(ui, acts, false)
                        });
                        ui.add_space(10.0);
                    }
                    self.chat_view(ui, acts);
                }
            });

        self.overlays(ctx, acts);
    }

    fn overlays(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        self.dialogs(ctx, acts);
        self.draw_toasts(ctx);
    }

    // =================================================================== cabeçalho
    fn server_header(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let accent = self.pal.accent;
        egui::Frame::none()
            .fill(CARD)
            .rounding(Rounding::same(14.0))
            .inner_margin(egui::Margin::symmetric(14.0, 12.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                match (&self.sess, &self.connecting) {
                    (Some(s), _) => {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&s.server_name).strong().size(16.0));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let col = if s.ping < 60 {
                                    GREEN
                                } else if s.ping < 150 {
                                    AMBER
                                } else {
                                    RED
                                };
                                ui.label(
                                    RichText::new(format!("{} ms", s.ping)).small().color(col),
                                );
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("● {}", s.host_label))
                                    .small()
                                    .color(GREEN),
                            );
                            ui.label(
                                RichText::new(format!("· {} online", s.clients.len()))
                                    .small()
                                    .color(DIM),
                            );
                            if s.is_admin {
                                ui.label(RichText::new("ADMIN").small().color(AMBER));
                            }
                        });
                    }
                    (None, Some(t)) => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new(format!("A ligar a {t}…")).color(DIM));
                        });
                    }
                    (None, None) => {
                        ui.label(RichText::new("Sem ligação").strong().size(16.0));
                        ui.label(
                            RichText::new("Liga-te a um servidor SPEAK2MUCH")
                                .small()
                                .color(DIM),
                        );
                        ui.add_space(6.0);
                        let b = egui::Button::new(RichText::new("⏻  Ligar").color(Color32::WHITE))
                            .fill(accent)
                            .min_size(egui::vec2(ui.available_width(), 32.0));
                        if ui.add(b).clicked() {
                            acts.push(Action::OpenConnect);
                        }
                        let bms = self.s.bookmarks.clone();
                        if !bms.is_empty() {
                            ui.add_space(6.0);
                            ui.label(RichText::new("FAVORITOS").small().color(FAINT));
                            for bm in bms {
                                let label = if bm.label.is_empty() {
                                    format!("{}:{}", bm.host, bm.port)
                                } else {
                                    bm.label.clone()
                                };
                                if ui
                                    .add(
                                        egui::Button::new(format!("★ {label}"))
                                            .fill(Color32::TRANSPARENT),
                                    )
                                    .clicked()
                                {
                                    acts.push(Action::Connect(bm));
                                }
                            }
                        }
                    }
                }
            });
    }

    // =================================================================== árvore de canais
    fn channel_tree(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let Some(s) = &self.sess else {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("🎧").size(42.0));
                ui.label(RichText::new("Os canais aparecem aqui").color(FAINT));
            });
            return;
        };
        let mut roots: Vec<&ChannelInfo> =
            s.channels.values().filter(|c| c.parent.is_none()).collect();
        roots.sort_by(|a, b| a.order.cmp(&b.order).then(a.name.cmp(&b.name)));
        let header = ui.horizontal(|ui| {
            ui.label(RichText::new("CANAIS").small().color(FAINT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new("+").color(DIM))
                            .fill(Color32::TRANSPARENT)
                            .small(),
                    )
                    .on_hover_text("Criar canal")
                    .clicked()
                {
                    acts.push(Action::NewChannel(None));
                }
            });
        });
        let _ = header;
        let ids: Vec<u32> = roots.iter().map(|c| c.id).collect();
        for id in ids {
            self.channel_node(ui, id, 0, acts);
        }
    }

    fn channel_node(&self, ui: &mut egui::Ui, id: u32, depth: usize, acts: &mut Vec<Action>) {
        let s = self.sess.as_ref().unwrap();
        let Some(ch) = s.channels.get(&id) else {
            return;
        };
        let accent = self.pal.accent;
        let my_ch = s.my_channel();
        let here = my_ch == id;
        let users: Vec<&ClientInfo> = {
            let mut u: Vec<&ClientInfo> =
                s.clients.values().filter(|c| c.channel_id == id).collect();
            u.sort_by_key(|c| c.nickname.to_lowercase());
            u
        };
        let indent = depth as f32 * 14.0;

        // linha do canal
        let (rect, resp) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), egui::Sense::click());
        if ui.is_rect_visible(rect) {
            let p = ui.painter();
            if here {
                p.rect_filled(rect, Rounding::same(8.0), self.pal.accent_soft);
            } else if resp.hovered() {
                p.rect_filled(rect, Rounding::same(8.0), CARD);
            }
            let icon = if ch.has_password {
                "🔒"
            } else if ch.permanent {
                "#"
            } else {
                "⏳"
            };
            p.text(
                egui::pos2(rect.left() + 10.0 + indent, rect.center().y),
                egui::Align2::LEFT_CENTER,
                icon,
                egui::FontId::proportional(14.0),
                if here { accent } else { FAINT },
            );
            p.text(
                egui::pos2(rect.left() + 30.0 + indent, rect.center().y),
                egui::Align2::LEFT_CENTER,
                &ch.name,
                egui::FontId::proportional(14.0),
                if here { TEXT } else { DIM },
            );
            if !users.is_empty() {
                let lim = if ch.max_clients > 0 {
                    format!("{}/{}", users.len(), ch.max_clients)
                } else {
                    users.len().to_string()
                };
                p.text(
                    egui::pos2(rect.right() - 8.0, rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    lim,
                    egui::FontId::proportional(11.0),
                    FAINT,
                );
            }
        }
        let resp = if ch.topic.is_empty() {
            resp
        } else {
            resp.on_hover_text(&ch.topic)
        };
        if resp.double_clicked() && !here {
            acts.push(if ch.has_password && !s.is_admin {
                Action::AskPassword(id)
            } else {
                Action::Join(id)
            });
        }
        resp.context_menu(|ui| {
            if !here && ui.button("➡  Entrar").clicked() {
                acts.push(if ch.has_password && !s.is_admin {
                    Action::AskPassword(id)
                } else {
                    Action::Join(id)
                });
                ui.close_menu();
            }
            if ui.button("➕  Criar subcanal").clicked() {
                acts.push(Action::NewChannel(Some(id)));
                ui.close_menu();
            }
            if s.is_admin || (!ch.permanent && here) {
                if ui.button("✏  Editar canal").clicked() {
                    acts.push(Action::EditChannel(id));
                    ui.close_menu();
                }
            }
            if s.is_admin || !ch.permanent {
                if ui
                    .button(RichText::new("🗑  Apagar canal").color(RED))
                    .clicked()
                {
                    acts.push(Action::DeleteChannel(id));
                    ui.close_menu();
                }
            }
        });

        // utilizadores
        for u in users {
            self.user_row(ui, u, depth, acts);
        }
        // subcanais
        let mut kids: Vec<&ChannelInfo> = s
            .channels
            .values()
            .filter(|c| c.parent == Some(id))
            .collect();
        kids.sort_by(|a, b| a.order.cmp(&b.order).then(a.name.cmp(&b.name)));
        for k in kids {
            self.channel_node(ui, k.id, depth + 1, acts);
        }
    }

    fn user_row(&self, ui: &mut egui::Ui, u: &ClientInfo, depth: usize, acts: &mut Vec<Action>) {
        let s = self.sess.as_ref().unwrap();
        let accent = self.pal.accent;
        let me = u.id == s.my_id;
        let talking = if me {
            self.audio.shared.self_talking.load(Ordering::Relaxed)
        } else {
            self.audio.shared.is_talking(u.id)
        };
        let resp = ui
            .horizontal(|ui| {
                ui.add_space(26.0 + depth as f32 * 14.0);
                theme::avatar(
                    ui,
                    &u.nickname,
                    &u.identity,
                    24.0,
                    talking && !u.input_muted,
                    accent,
                );
                let mut name = RichText::new(&u.nickname).color(if me {
                    TEXT
                } else {
                    Color32::from_rgb(200, 204, 220)
                });
                if me {
                    name = name.strong();
                }
                if u.away {
                    name = name.color(FAINT);
                }
                ui.label(name);
                if u.is_admin {
                    ui.label(RichText::new("★").small().color(AMBER))
                        .on_hover_text("Admin");
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if let Some(st) = &u.stream {
                        let watching = s.watching.contains(&u.id);
                        let b = egui::Button::new(
                            RichText::new(if watching {
                                "🖥 A ver"
                            } else {
                                "🖥 AO VIVO"
                            })
                            .small()
                            .color(Color32::WHITE),
                        )
                        .fill(if watching {
                            accent.linear_multiply(0.6)
                        } else {
                            RED.linear_multiply(0.75)
                        })
                        .rounding(Rounding::same(6.0));
                        let r = ui.add(b).on_hover_text(format!(
                            "{} · {}×{} @ {} fps",
                            st.title, st.width, st.height, st.fps
                        ));
                        if r.clicked() && !me {
                            acts.push(if watching {
                                Action::Unwatch(u.id)
                            } else {
                                Action::Watch(u.id)
                            });
                        }
                    }
                    if u.output_muted {
                        ui.label(RichText::new("🔈").color(RED))
                            .on_hover_text("Som desligado");
                    }
                    if u.input_muted {
                        ui.label(RichText::new("🔇").color(RED))
                            .on_hover_text("Microfone desligado");
                    }
                    if u.away {
                        ui.label(RichText::new("💤").color(FAINT)).on_hover_text(
                            if u.away_message.is_empty() {
                                "Ausente"
                            } else {
                                &u.away_message
                            },
                        );
                    }
                });
            })
            .response;
        let resp = resp.interact(egui::Sense::click());
        if resp.double_clicked() && !me {
            acts.push(Action::OpenPrivate(u.id));
        }
        resp.context_menu(|ui| {
            ui.label(RichText::new(&u.nickname).strong());
            ui.separator();
            if !me {
                if ui.button("💬  Mensagem privada").clicked() {
                    acts.push(Action::OpenPrivate(u.id));
                    ui.close_menu();
                }
                if ui.button("👉  Cutucar").clicked() {
                    acts.push(Action::Poke(u.id));
                    ui.close_menu();
                }
                if u.stream.is_some() {
                    let w = s.watching.contains(&u.id);
                    if ui
                        .button(if w {
                            "⏹  Deixar de ver"
                        } else {
                            "🖥  Ver transmissão"
                        })
                        .clicked()
                    {
                        acts.push(if w {
                            Action::Unwatch(u.id)
                        } else {
                            Action::Watch(u.id)
                        });
                        ui.close_menu();
                    }
                }
                ui.separator();
                ui.label(RichText::new("Volume").small().color(DIM));
                let mut v = self.s.user_volumes.get(&u.identity).copied().unwrap_or(1.0);
                if ui
                    .add(
                        egui::Slider::new(&mut v, 0.0..=2.0)
                            .custom_formatter(|x, _| format!("{:.0}%", x * 100.0)),
                    )
                    .changed()
                {
                    // aplicado via apply_settings
                    unsafe_set_volume(self, &u.identity, v);
                }
                if s.is_admin {
                    ui.separator();
                    if ui.button("⤵  Mover para o meu canal").clicked() {
                        acts.push(Action::MoveHere(u.id));
                        ui.close_menu();
                    }
                    if ui
                        .button(RichText::new("⛔  Expulsar").color(RED))
                        .clicked()
                    {
                        acts.push(Action::Kick(u.id));
                        ui.close_menu();
                    }
                }
            } else {
                ui.label(RichText::new("Tu").color(DIM));
            }
        });
    }

    // =================================================================== dock de voz
    fn voice_dock(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let accent = self.pal.accent;
        egui::Frame::none()
            .fill(CARD)
            .rounding(Rounding::same(16.0))
            .stroke(Stroke::new(1.0_f32, LINE))
            .inner_margin(egui::Margin::symmetric(12.0, 10.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let talking = self.audio.shared.self_talking.load(Ordering::Relaxed);
                ui.horizontal(|ui| {
                    let nick = self
                        .sess
                        .as_ref()
                        .and_then(|s| s.me().map(|m| m.nickname.clone()))
                        .unwrap_or_else(|| self.s.nickname.clone());
                    theme::avatar(ui, &nick, &self.s.identity, 34.0, talking, accent);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&nick).strong());
                        let status = if self.sess.is_none() {
                            ("offline", FAINT)
                        } else if self.mic_muted {
                            ("microfone desligado", RED)
                        } else if self.away {
                            ("ausente", AMBER)
                        } else if self.s.ptt {
                            (
                                if self.audio.shared.ptt_down.load(Ordering::Relaxed) {
                                    "a transmitir (PTT)"
                                } else {
                                    "carregar para falar"
                                },
                                DIM,
                            )
                        } else if talking {
                            ("a falar", GREEN)
                        } else {
                            ("em linha", GREEN)
                        };
                        ui.label(RichText::new(status.0).small().color(status.1));
                    });
                });
                ui.add_space(4.0);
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
                    ui.available_width(),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if theme::icon_button(
                        ui,
                        if self.mic_muted { "🔇" } else { "🎤" },
                        false,
                        self.mic_muted,
                        accent,
                        "Microfone",
                    )
                    .clicked()
                    {
                        acts.push(Action::ToggleMic);
                    }
                    if theme::icon_button(
                        ui,
                        if self.speaker_muted { "🔈" } else { "🔊" },
                        false,
                        self.speaker_muted,
                        accent,
                        "Som",
                    )
                    .clicked()
                    {
                        acts.push(Action::ToggleSpeaker);
                    }
                    let streaming = self
                        .sess
                        .as_ref()
                        .map(|s| s.my_stream.is_some())
                        .unwrap_or(false);
                    if theme::icon_button(
                        ui,
                        "🖥",
                        streaming,
                        false,
                        accent,
                        if streaming {
                            "Parar transmissão"
                        } else {
                            "Partilhar ecrã / aplicação (P2P)"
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
                    if theme::icon_button(ui, "💤", self.away, false, accent, "Ausente").clicked()
                    {
                        acts.push(Action::ToggleAway);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::icon_button(ui, "⚙", false, false, accent, "Definições de áudio")
                            .clicked()
                        {
                            self.page = Page::Settings(SettingsTab::Audio);
                            self.devices = crate::audio::list_devices();
                        }
                    });
                });
                if let Some(st) = self.sess.as_ref().and_then(|s| s.my_stream.clone()) {
                    let (n, pend, fps) = self
                        .p2p
                        .as_ref()
                        .map(|p| (p.viewer_count(), p.pending_viewers(), p.fps_out()))
                        .unwrap_or((0, 0, 0));
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("● AO VIVO").small().strong().color(RED));
                        ui.label(
                            RichText::new(format!(
                                "{} · 👁 {n}{} · {fps} fps",
                                short(&st.title, 18),
                                if pend > 0 {
                                    format!(" (+{pend})")
                                } else {
                                    String::new()
                                }
                            ))
                            .small()
                            .color(DIM),
                        );
                    });
                }
            });
    }

    // =================================================================== palco (stream)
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
        let view = self.p2p.as_ref().and_then(|p| p.view(cur));
        let connected = view
            .as_ref()
            .map(|v| v.connected.load(Ordering::Relaxed))
            .unwrap_or(false);
        let kbps = view
            .as_ref()
            .map(|v| v.kbps.load(Ordering::Relaxed))
            .unwrap_or(0);

        let frame = egui::Frame::none()
            .fill(Color32::from_rgb(6, 7, 10))
            .rounding(Rounding::same(if fullscreen { 0.0 } else { 16.0 }))
            .stroke(if fullscreen {
                Stroke::NONE
            } else {
                Stroke::new(1.0_f32, LINE)
            });
        frame.show(ui, |ui| {
            let full = ui.available_rect_before_wrap();
            ui.allocate_rect(full, egui::Sense::hover());
            // vídeo
            if let Some((tex, _)) = self.textures.get(&cur) {
                let sz = tex.size_vec2();
                let scale = (full.width() / sz.x).min(full.height() / sz.y);
                let r = egui::Rect::from_center_size(full.center(), sz * scale);
                ui.painter().image(
                    tex.id(),
                    r,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            } else {
                let msg = if connected {
                    "À espera do primeiro frame…"
                } else {
                    "A estabelecer ligação P2P directa…"
                };
                ui.painter().text(
                    full.center(),
                    egui::Align2::CENTER_CENTER,
                    msg,
                    egui::FontId::proportional(15.0),
                    DIM,
                );
            }
            // barra superior
            let bar = egui::Rect::from_min_size(
                full.min + egui::vec2(10.0, 10.0),
                egui::vec2(full.width() - 20.0, 34.0),
            );
            let mut child = ui.child_ui(bar, Layout::left_to_right(Align::Center), None);
            egui::Frame::none()
                .fill(Color32::from_black_alpha(170))
                .rounding(Rounding::same(10.0))
                .inner_margin(egui::Margin::symmetric(10.0, 4.0))
                .show(&mut child, |ui| {
                    ui.label(RichText::new("● LIVE").small().strong().color(RED));
                    ui.label(RichText::new(format!("{name} — {}", info.title)).strong());
                    ui.label(
                        RichText::new(format!(
                            "{}×{} · {} fps · {} kbps · P2P",
                            info.width, info.height, info.fps, kbps
                        ))
                        .small()
                        .color(DIM),
                    );
                });
            let btns = egui::Rect::from_min_size(
                egui::pos2(full.right() - 210.0, full.top() + 10.0),
                egui::vec2(200.0, 34.0),
            );
            let mut bc = ui.child_ui(btns, Layout::right_to_left(Align::Center), None);
            if theme::icon_button(&mut bc, "✕", false, false, accent, "Deixar de ver").clicked() {
                acts.push(Action::Unwatch(cur));
            }
            if theme::icon_button(
                &mut bc,
                "⛶",
                self.fullscreen,
                false,
                accent,
                "Ecrã inteiro (Esc para sair)",
            )
            .clicked()
            {
                self.fullscreen = !self.fullscreen;
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
            }
            if info.has_audio {
                let mut g = *self.audio.shared.stream_gain.read();
                bc.add(egui::Slider::new(&mut g, 0.0..=1.5).show_value(false))
                    .on_hover_text("Volume da transmissão");
                *self.audio.shared.stream_gain.write() = g;
            }
            // separadores se houver várias
            if watching.len() > 1 {
                let tabs = egui::Rect::from_min_size(
                    egui::pos2(full.left() + 10.0, full.bottom() - 44.0),
                    egui::vec2(full.width() - 20.0, 34.0),
                );
                let mut tc = ui.child_ui(tabs, Layout::left_to_right(Align::Center), None);
                for id in &watching {
                    let sel = *id == cur;
                    let n = self.sess.as_ref().unwrap().name_of(*id);
                    if tc
                        .add(egui::Button::new(n).fill(if sel {
                            accent
                        } else {
                            Color32::from_black_alpha(170)
                        }))
                        .clicked()
                    {
                        self.stage = Some(*id);
                    }
                }
            }
        });
    }

    // =================================================================== chat
    fn chat_view(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let accent = self.pal.accent;
        let Some(s) = &self.sess else {
            self.empty_home(ui, acts);
            return;
        };
        let order = s.chat_order.clone();
        let names: Vec<(ChatKey, String, u32)> = order
            .iter()
            .map(|k| {
                let n = match k {
                    ChatKey::Channel => format!(
                        "# {}",
                        s.channels
                            .get(&s.my_channel())
                            .map(|c| c.name.as_str())
                            .unwrap_or("canal")
                    ),
                    ChatKey::Server => "🌐 Servidor".to_string(),
                    ChatKey::Private(id) => format!("@ {}", s.name_of(*id)),
                };
                (*k, n, s.unread.get(k).copied().unwrap_or(0))
            })
            .collect();
        let topic = s
            .channels
            .get(&s.my_channel())
            .map(|c| c.topic.clone())
            .unwrap_or_default();

        egui::Frame::none()
            .fill(PANEL)
            .rounding(Rounding::same(16.0))
            .stroke(Stroke::new(1.0_f32, LINE))
            .inner_margin(egui::Margin::same(12.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.set_height(ui.available_height());
                // separadores
                ui.horizontal_wrapped(|ui| {
                    for (k, n, unread) in &names {
                        let sel = *k == self.active_chat;
                        let mut txt = n.clone();
                        if *unread > 0 {
                            txt = format!("{txt}  {unread}");
                        }
                        let b = egui::Button::new(RichText::new(txt).color(if sel {
                            Color32::WHITE
                        } else if *unread > 0 {
                            TEXT
                        } else {
                            DIM
                        }))
                        .fill(if sel {
                            accent.linear_multiply(0.7)
                        } else {
                            CARD
                        })
                        .rounding(Rounding::same(9.0));
                        let r = ui.add(b);
                        if r.clicked() {
                            self.active_chat = *k;
                        }
                        if let ChatKey::Private(_) = k {
                            if r.secondary_clicked() || r.middle_clicked() {
                                acts.push(Action::CloseChat(*k));
                            }
                        }
                    }
                    if let ChatKey::Private(_) = self.active_chat {
                        if ui
                            .small_button("✕")
                            .on_hover_text("Fechar conversa")
                            .clicked()
                        {
                            acts.push(Action::CloseChat(self.active_chat));
                        }
                    }
                });
                if self.active_chat == ChatKey::Channel && !topic.is_empty() {
                    ui.label(RichText::new(&topic).small().color(FAINT));
                }
                ui.separator();
                if let Some(s) = self.sess.as_mut() {
                    s.unread.remove(&self.active_chat);
                }
                let input_h = 44.0;
                let s = self.sess.as_ref().unwrap();
                let lines = s.chats.get(&self.active_chat);
                let font = self.s.chat_font;
                egui::ScrollArea::vertical()
                    .max_height(ui.available_height() - input_h)
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let Some(lines) = lines else {
                            ui.add_space(20.0);
                            ui.label(RichText::new("Ainda sem mensagens. Diz olá 👋").color(FAINT));
                            return;
                        };
                        let mut last_from = u32::MAX;
                        for l in lines {
                            if l.system {
                                ui.horizontal(|ui| {
                                    if self.s.chat_timestamps {
                                        ui.label(RichText::new(&l.time).small().color(FAINT));
                                    }
                                    ui.label(
                                        RichText::new(&l.text)
                                            .italics()
                                            .size(font - 1.0)
                                            .color(FAINT),
                                    );
                                });
                                last_from = u32::MAX;
                                continue;
                            }
                            if l.from_id != last_from {
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(&l.from)
                                            .strong()
                                            .color(theme::hash_color(&l.from)),
                                    );
                                    if self.s.chat_timestamps {
                                        ui.label(RichText::new(&l.time).small().color(FAINT));
                                    }
                                });
                            }
                            last_from = l.from_id;
                            ui.add(egui::Label::new(RichText::new(&l.text).size(font)).wrap());
                        }
                    });
                ui.add_space(4.0);
                let hint = match self.active_chat {
                    ChatKey::Channel => "Mensagem para o canal…",
                    ChatKey::Server => "Mensagem para todo o servidor…",
                    ChatKey::Private(_) => "Mensagem privada…",
                };
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.chat_input)
                        .hint_text(hint)
                        .desired_width(f32::INFINITY)
                        .margin(egui::vec2(10.0, 8.0)),
                );
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    let t = std::mem::take(&mut self.chat_input);
                    if !t.trim().is_empty() {
                        acts.push(Action::SendChat(self.active_chat, t));
                    }
                    r.request_focus();
                }
            });
    }

    fn empty_home(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let accent = self.pal.accent;
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.2);
            ui.label(RichText::new("SPEAK2MUCH").size(42.0).strong().color(accent));
            ui.label(RichText::new("voz leve · partilha de ecrã P2P").size(16.0).color(DIM));
            ui.add_space(24.0);
            let b = egui::Button::new(RichText::new("⏻   Ligar a um servidor").size(16.0).color(Color32::WHITE)).fill(accent).min_size(egui::vec2(260.0, 44.0)).rounding(Rounding::same(12.0));
            if ui.add(b).clicked() {
                acts.push(Action::OpenConnect);
            }
            ui.add_space(14.0);
            let mic = self.audio.shared.input_error.lock().clone();
            let out = self.audio.shared.output_error.lock().clone();
            for e in [mic, out].into_iter().flatten() {
                ui.label(RichText::new(format!("⚠ {e}")).color(AMBER));
            }
            ui.add_space(10.0);
            ui.label(RichText::new("Dica: configura o microfone em ⚙ Definições → Áudio e usa \"Testar microfone\".").small().color(FAINT));
        });
    }

    fn draw_toasts(&mut self, ctx: &egui::Context) {
        if self.toasts.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::new("toasts"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -16.0))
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
                            .rounding(Rounding::same(12.0))
                            .stroke(Stroke::new(1.0_f32, col.linear_multiply(0.6)))
                            .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                            .shadow(egui::epaint::Shadow {
                                offset: egui::vec2(0.0, 6.0),
                                blur: 18.0,
                                spread: 0.0,
                                color: Color32::from_black_alpha(120),
                            })
                            .show(ui, |ui| {
                                ui.set_max_width(360.0);
                                ui.horizontal(|ui| {
                                    let (r, _) = ui.allocate_exact_size(
                                        egui::vec2(4.0, 18.0),
                                        egui::Sense::hover(),
                                    );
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

fn unsafe_set_volume(app: &App, identity: &str, v: f32) {
    // o contexto do menu só tem &App; guarda o pedido em memória temporária do egui
    app.ctx
        .data_mut(|d| d.insert_temp(egui::Id::new(("vol", identity.to_string())), v));
    app.ctx.data_mut(|d| {
        let mut pending: Vec<(String, f32)> =
            d.get_temp(egui::Id::new("vol_pending")).unwrap_or_default();
        pending.retain(|(i, _)| i != identity);
        pending.push((identity.to_string(), v));
        d.insert_temp(egui::Id::new("vol_pending"), pending);
    });
}

fn logo(ui: &mut egui::Ui, accent: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(42.0, 42.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(13.0), accent.linear_multiply(0.9));
    let inner = rect.shrink(3.0);
    p.rect_filled(
        egui::Rect::from_min_max(inner.center(), inner.max),
        Rounding {
            nw: 0.0,
            ne: 0.0,
            sw: 0.0,
            se: 10.0,
        },
        CYAN.linear_multiply(0.55),
    );
    p.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        "S2",
        egui::FontId::proportional(18.0),
        Color32::WHITE,
    );
}

pub fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}
