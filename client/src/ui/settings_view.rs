use super::app::*;
use super::icons::{self, Icon};
use super::theme::{self, *};
use crate::config::{HotkeyAction, Resolution, StreamPreset};
use eframe::egui::{self, Color32, RichText, Rounding};
use s2m_proto::{ClientMsg, StreamPrivacy};
use std::sync::atomic::Ordering;

const TABS: [(SettingsTab, Icon, &str); 10] = [
    (SettingsTab::Account, Icon::User, "Conta e identidade"),
    (SettingsTab::Privacy, Icon::Shield, "Privacidade"),
    (SettingsTab::Appearance, Icon::Palette, "Aparência"),
    (SettingsTab::Audio, Icon::Mic, "Áudio"),
    (SettingsTab::Video, Icon::Screen, "Vídeo / transmissão"),
    (
        SettingsTab::Hotkeys,
        Icon::Keyboard,
        "Combinações de teclas",
    ),
    (SettingsTab::Chat, Icon::Chat, "Conversas"),
    (SettingsTab::Notifications, Icon::Bell, "Notificações"),
    (SettingsTab::Os, Icon::Window, "Específico do SO"),
    (SettingsTab::About, Icon::Info, "Sobre"),
];

impl App {
    /// Janela "Opções" (como no TeamSpeak 3): categorias à esquerda, página à direita.
    pub fn options_window(&mut self, ctx: &egui::Context) {
        let Page::Settings(tab) = self.page else {
            return;
        };
        let accent = self.pal.accent;
        let screen = ctx.screen_rect();
        let size = egui::vec2(
            (screen.width() - 80.0).clamp(640.0, 980.0),
            (screen.height() - 80.0).clamp(420.0, 700.0),
        );
        let mut open = true;
        // fundo escurecido
        egui::Area::new(egui::Id::new("opts_dim"))
            .order(egui::Order::Middle)
            .fixed_pos(egui::pos2(0.0, 0.0))
            .show(ctx, |ui| {
                let r = ctx.screen_rect();
                ui.allocate_rect(r, egui::Sense::click());
                ui.painter()
                    .rect_filled(r, Rounding::ZERO, Color32::from_black_alpha(140));
            });
        egui::Window::new("Opções")
            .id(egui::Id::new("options"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(size)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .order(egui::Order::Foreground)
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(PANEL)
                    .inner_margin(egui::Margin::same(0.0)),
            )
            .show(ctx, |ui| {
                ui.set_min_size(size);
                ui.horizontal_top(|ui| {
                    // ---- categorias (vertical)
                    ui.allocate_ui_with_layout(
                        egui::vec2(220.0, size.y),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(220.0);
                            ui.set_min_height(size.y);
                            egui::Frame::none()
                                .fill(BG)
                                .inner_margin(egui::Margin::same(10.0))
                                .show(ui, |ui| {
                                    ui.set_width(200.0);
                                    ui.set_min_height(size.y - 20.0);
                                    for (t, ic, label) in TABS {
                                        let sel = t == tab;
                                        let (r, resp) = ui.allocate_exact_size(
                                            egui::vec2(200.0, 32.0),
                                            egui::Sense::click(),
                                        );
                                        let p = ui.painter();
                                        if sel {
                                            p.rect_filled(
                                                r,
                                                Rounding::same(6.0),
                                                accent.linear_multiply(0.45),
                                            );
                                        } else if resp.hovered() {
                                            p.rect_filled(r, Rounding::same(6.0), CARD);
                                        }
                                        icons::paint(
                                            p,
                                            egui::Rect::from_center_size(
                                                egui::pos2(r.left() + 18.0, r.center().y),
                                                egui::vec2(16.0, 16.0),
                                            ),
                                            ic,
                                            if sel { Color32::WHITE } else { DIM },
                                        );
                                        p.text(
                                            egui::pos2(r.left() + 36.0, r.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            label,
                                            egui::FontId::proportional(14.0),
                                            if sel { Color32::WHITE } else { TEXT },
                                        );
                                        if resp.clicked() {
                                            self.open_options(t);
                                        }
                                    }
                                });
                        },
                    );
                    // ---- página
                    let w = ui.available_width();
                    ui.allocate_ui_with_layout(
                        egui::vec2(w, size.y),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            egui::Frame::none()
                                .inner_margin(egui::Margin::same(16.0))
                                .show(ui, |ui| {
                                    ui.set_width(w - 32.0);
                                    egui::ScrollArea::vertical()
                                        .auto_shrink([false, false])
                                        .max_height(size.y - 32.0)
                                        .show(ui, |ui| {
                                            ui.set_width(w - 44.0);
                                            match tab {
                                                SettingsTab::Account => self.tab_account(ui),
                                                SettingsTab::Privacy => self.tab_privacy(ui),
                                                SettingsTab::Appearance => self.tab_appearance(ui),
                                                SettingsTab::Audio => self.tab_audio(ui),
                                                SettingsTab::Video => self.tab_video(ui),
                                                SettingsTab::Hotkeys => self.tab_hotkeys(ui),
                                                SettingsTab::Chat => self.tab_chat(ui),
                                                SettingsTab::Notifications => {
                                                    self.tab_notifications(ui)
                                                }
                                                SettingsTab::Os => self.tab_os(ui),
                                                SettingsTab::About => self.tab_about(ui),
                                            }
                                        });
                                });
                        },
                    );
                });
            });
        if !open
            || (ctx.input(|i| i.key_pressed(egui::Key::Escape)) && self.capturing_hotkey.is_none())
        {
            self.page = Page::Home;
            self.audio.shared.loopback.store(false, Ordering::Relaxed);
            self.audio
                .shared
                .mixer
                .lock()
                .clear(crate::audio::Source::Loopback);
        }
    }

    fn tab_account(&mut self, ui: &mut egui::Ui) {
        let a = self.pal.accent;
        theme::card(ui, "Conta", |ui| {
            theme::setting_row(
                ui,
                "Nickname",
                "Nome com que apareces nos servidores",
                |ui| {
                    let connected = self.sess.is_some();
                    if connected && ui.button("Aplicar agora").clicked() {
                        self.send(ClientMsg::SetNickname {
                            nickname: self.s.nickname.clone(),
                        });
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut self.s.nickname)
                            .desired_width(200.0)
                            .char_limit(32),
                    );
                },
            );
            theme::setting_row(
                ui,
                "Mensagem de ausência",
                "Mostrada quando ficas ausente",
                |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.s.away_message)
                            .desired_width(200.0)
                            .char_limit(80),
                    );
                },
            );
            theme::setting_row(
                ui,
                "Ligar automaticamente",
                "Ao abrir, liga ao último servidor",
                |ui| {
                    theme::toggle(ui, &mut self.s.auto_connect, a);
                },
            );
        });
        ui.add_space(10.0);
        theme::card(ui, "Identidade", |ui| {
            ui.label(
                RichText::new(
                    "A identidade identifica-te de forma única (volumes por utilizador, etc.).",
                )
                .small()
                .color(DIM),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.monospace(&self.s.identity);
                if ui.button("Copiar").clicked() {
                    ui.ctx().copy_text(self.s.identity.clone());
                }
                if ui
                    .button(RichText::new("Gerar nova").color(AMBER))
                    .clicked()
                {
                    self.s.identity = crate::config::new_identity();
                }
            });
        });
        ui.add_space(10.0);
        theme::card(ui, "Favoritos", |ui| {
            if self.s.bookmarks.is_empty() {
                ui.label(
                    RichText::new("Sem favoritos. Marca \"Guardar nos favoritos\" ao ligar.")
                        .color(DIM),
                );
            }
            let mut remove = None;
            for (i, b) in self.s.bookmarks.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut b.label)
                            .hint_text("Nome")
                            .desired_width(140.0),
                    );
                    ui.label(
                        RichText::new(format!("{}:{} · {}", b.host, b.port, b.nickname)).color(DIM),
                    );
                    if ui.button("Remover").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                self.s.bookmarks.remove(i);
            }
        });
    }

    fn tab_privacy(&mut self, ui: &mut egui::Ui) {
        let a = self.pal.accent;
        theme::card(ui, "Privacidade", |ui| {
            theme::setting_row(
                ui,
                "Aceitar mensagens privadas",
                "Desliga para ignorar mensagens privadas",
                |ui| {
                    theme::toggle(ui, &mut self.s.allow_private_messages, a);
                },
            );
            theme::setting_row(ui, "Aceitar cutucões", "Desliga para ignorar pokes", |ui| {
                theme::toggle(ui, &mut self.s.allow_pokes, a);
            });
            theme::setting_row(
                ui,
                "Privacidade das transmissões",
                "Quem pode ver o teu ecrã por defeito",
                |ui| {
                    privacy_pills(ui, &mut self.s.stream.privacy, a);
                },
            );
        });
    }

    fn tab_appearance(&mut self, ui: &mut egui::Ui) {
        let a = self.pal.accent;
        theme::card(ui, "Aparência", |ui| {
            theme::setting_row(ui, "Cor de destaque", "", |ui| {
                for (rgb, name) in theme::ACCENTS.iter().rev() {
                    let c = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                    let (r, resp) =
                        ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
                    ui.painter().circle_filled(r.center(), 10.0, c);
                    if self.s.accent == *rgb {
                        ui.painter().circle_stroke(
                            r.center(),
                            12.0,
                            egui::Stroke::new(2.0_f32, Color32::WHITE),
                        );
                    }
                    if resp.on_hover_text(*name).clicked() {
                        self.s.accent = *rgb;
                    }
                }
            });
            theme::setting_row(ui, "Escala da interface", "", |ui| {
                ui.add(
                    egui::Slider::new(&mut self.s.ui_scale, 0.8..=1.6)
                        .step_by(0.05)
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                );
            });
            theme::setting_row(
                ui,
                "Modo compacto",
                "Menos espaçamento, mais conteúdo",
                |ui| {
                    theme::toggle(ui, &mut self.s.compact, a);
                },
            );
        });
    }

    fn tab_audio(&mut self, ui: &mut egui::Ui) {
        let a = self.pal.accent;
        let (ins, outs) = self.devices.clone();
        let (def_in, def_out) = self.default_devices.clone();
        theme::card(ui, "Microfone", |ui| {
            ui.label(RichText::new("Dispositivo de captura").color(DIM));
            device_combo(ui, "in_dev", &mut self.s.input_device, &ins, &def_in);
            if let Some(e) = self.audio.shared.input_error.lock().clone() {
                ui.label(RichText::new(format!("Aviso: {e}")).color(AMBER));
            }
            ui.add_space(8.0);
            // modo de transmissão
            let mut ptt = self.s.ptt;
            theme::setting_row(ui, "Carregar para falar (PTT)", "Ativa o microfone apenas enquanto premes a tecla (definida em Combinações de teclas)", |ui| {
                if theme::toggle(ui, &mut ptt, a).changed() && ptt {
                    self.s.vad = false;
                }
            });
            self.s.ptt = ptt;
            if self.s.ptt
                && self
                    .s
                    .hotkeys
                    .get(&HotkeyAction::PushToTalk)
                    .map(|b| b.0.is_empty())
                    .unwrap_or(true)
            {
                ui.label(
                    RichText::new("Ainda não definiste a tecla de PTT (Combinações de teclas)")
                        .small()
                        .color(AMBER),
                );
            }
            let mut vad = self.s.vad;
            theme::setting_row(
                ui,
                "Deteção de atividade de voz (VAD)",
                "Transmite automaticamente quando falas",
                |ui| {
                    if theme::toggle(ui, &mut vad, a).changed() && vad {
                        self.s.ptt = false;
                    }
                },
            );
            self.s.vad = vad;
            if !self.s.ptt && !self.s.vad {
                ui.label(
                    RichText::new("Transmissão contínua (sempre aberto)")
                        .small()
                        .color(DIM),
                );
            }
            if self.s.vad {
                ui.horizontal(|ui| {
                    ui.label("     Modo");
                    egui::ComboBox::from_id_salt("vadmode")
                        .selected_text(if self.s.vad_auto {
                            "Automático (IA)"
                        } else {
                            "Manual (limiar)"
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.s.vad_auto, true, "Automático (IA)");
                            ui.selectable_value(&mut self.s.vad_auto, false, "Manual (limiar)");
                        });
                });
                if !self.s.vad_auto {
                    ui.horizontal(|ui| {
                        ui.label("     Limiar");
                        ui.add(
                            egui::Slider::new(&mut self.s.vad_threshold_db, -70.0..=-10.0)
                                .suffix(" dB"),
                        );
                    });
                }
            }
            ui.add_space(4.0);
            let talking = self.audio.shared.self_talking.load(Ordering::Relaxed);
            let thr = if self.s.vad && !self.s.vad_auto {
                Some(self.s.vad_threshold_db)
            } else {
                None
            };
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("Nível {:>5.0} dB", self.audio.shared.level_db()))
                        .small()
                        .color(DIM),
                );
                theme::level_meter(
                    ui,
                    self.audio.shared.level_db(),
                    thr,
                    talking,
                    a,
                    ui.available_width() - 10.0,
                );
            });
            ui.add_space(6.0);
            theme::setting_row(ui, "Volume do microfone", "", |ui| {
                ui.add(
                    egui::Slider::new(&mut self.s.input_gain, 0.0..=3.0)
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                );
            });
            theme::setting_row(
                ui,
                "Ativar microfone automaticamente ao ligar",
                "Ao entrar num servidor, o microfone fica ligado",
                |ui| {
                    theme::toggle(ui, &mut self.s.auto_unmute_on_connect, a);
                },
            );
            theme::setting_row(
                ui,
                "Reativar o microfone automaticamente",
                "Depois de desbloquear o PC, o microfone volta ao estado anterior",
                |ui| {
                    theme::toggle(ui, &mut self.s.restore_mic_after, a);
                },
            );
        });
        ui.add_space(10.0);
        theme::card(ui, "Altifalantes / auscultadores", |ui| {
            ui.label(RichText::new("Dispositivo de reprodução").color(DIM));
            device_combo(ui, "out_dev", &mut self.s.output_device, &outs, &def_out);
            if let Some(e) = self.audio.shared.output_error.lock().clone() {
                ui.label(RichText::new(format!("Aviso: {e}")).color(AMBER));
            }
            ui.add_space(6.0);
            theme::setting_row(
                ui,
                "Volume de saída",
                "Volume geral das vozes dos outros",
                |ui| {
                    ui.add(
                        egui::Slider::new(&mut self.s.output_volume, 0.0..=1.5)
                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                    );
                },
            );
        });
        ui.add_space(10.0);
        theme::card(ui, "Processamento de áudio", |ui| {
            let mut lb = self.audio.shared.loopback.load(Ordering::Relaxed);
            theme::setting_row(
                ui,
                "Testar microfone",
                "Ouve-te a ti próprio em tempo real, com todo o processamento aplicado",
                |ui| {
                    let label = if lb {
                        "Parar teste"
                    } else {
                        "Testar microfone"
                    };
                    let b = egui::Button::new(RichText::new(label).color(if lb {
                        Color32::WHITE
                    } else {
                        RED
                    }))
                    .fill(if lb {
                        RED.linear_multiply(0.6)
                    } else {
                        CARD_HI
                    });
                    if ui.add(b).clicked() {
                        lb = !lb;
                        self.audio.shared.loopback.store(lb, Ordering::Relaxed);
                        if !lb {
                            self.audio
                                .shared
                                .mixer
                                .lock()
                                .clear(crate::audio::Source::Loopback);
                        }
                    }
                },
            );
            theme::setting_row(
                ui,
                "Redução de ruído",
                "RNNoise (rede neuronal) + gate. Mais alto = mais agressivo",
                |ui| {
                    let mut lvl = self.s.noise_reduction;
                    theme::pills(
                        ui,
                        &mut lvl,
                        &[(0u8, "Desligado"), (1, "Baixa"), (2, "Média"), (3, "Alta")],
                        a,
                    );
                    self.s.noise_reduction = lvl;
                },
            );
            theme::setting_row(
                ui,
                "Controlo automático de ganho",
                "Mantém a tua voz num volume constante",
                |ui| {
                    theme::toggle(ui, &mut self.s.agc, a);
                },
            );
            theme::setting_row(
                ui,
                "Qualidade da voz (Opus)",
                "Mais kbps = melhor qualidade, mais dados",
                |ui| {
                    ui.add(egui::Slider::new(&mut self.s.voice_kbps, 16..=128).suffix(" kbps"));
                },
            );
        });
    }

    fn tab_video(&mut self, ui: &mut egui::Ui) {
        let a = self.pal.accent;
        theme::card(ui, "Predefinições de transmissão", |ui| {
            stream_settings_ui(ui, &mut self.s.stream, a, true);
        });
        ui.add_space(10.0);
        theme::card(ui, "Como funciona", |ui| {
            ui.label(RichText::new("As transmissões são sempre P2P: o vídeo vai directamente do teu PC para quem vê, sem passar pelo servidor. O servidor só apresenta os dois lados (hole punching UDP).").color(DIM));
            ui.label(RichText::new("Cada espectador recebe o seu próprio fluxo — o teu upload multiplica pelo nº de espectadores.").small().color(FAINT));
        });
    }

    fn tab_hotkeys(&mut self, ui: &mut egui::Ui) {
        let a = self.pal.accent;
        theme::card(ui, "", |ui| {
            theme::setting_row(
                ui,
                "Exige correspondência exata",
                "Os atalhos só disparam se não houver outras teclas premidas",
                |ui| {
                    theme::toggle(ui, &mut self.s.exact_hotkeys, a);
                },
            );
        });
        ui.add_space(10.0);
        theme::card(ui, "Vinculações", |ui| {
            ui.label(RichText::new("Funcionam em qualquer janela (ex. durante um jogo). Suporta botões laterais do rato. Esc cancela.").small().color(DIM));
            ui.add_space(6.0);
            for action in HotkeyAction::ALL {
                let capturing = self.capturing_hotkey == Some(action);
                theme::setting_row(ui, action.label(), "", |ui| {
                    let has = self
                        .s
                        .hotkeys
                        .get(&action)
                        .map(|b| !b.0.is_empty())
                        .unwrap_or(false);
                    if has && ui.small_button("x").on_hover_text("Remover").clicked() {
                        self.s.hotkeys.remove(&action);
                    }
                    let label = if capturing {
                        "Prime a combinação…".to_string()
                    } else {
                        self.s
                            .hotkeys
                            .get(&action)
                            .map(crate::hotkeys::binding_label)
                            .unwrap_or_else(|| "Definir".into())
                    };
                    let b = egui::Button::new(RichText::new(label).color(if capturing {
                        Color32::WHITE
                    } else {
                        TEXT
                    }))
                    .fill(if capturing { a } else { CARD_HI })
                    .min_size(egui::vec2(180.0, 28.0));
                    if ui.add(b).clicked() {
                        if capturing {
                            self.hotkeys.cancel_capture();
                            self.capturing_hotkey = None;
                        } else {
                            self.hotkeys.begin_capture();
                            self.capturing_hotkey = Some(action);
                        }
                    }
                });
            }
            if !cfg!(windows) {
                ui.label(
                    RichText::new("Teclas globais só estão disponíveis no Windows.").color(AMBER),
                );
            }
        });
    }

    fn tab_chat(&mut self, ui: &mut egui::Ui) {
        let a = self.pal.accent;
        theme::card(ui, "Conversas", |ui| {
            theme::setting_row(ui, "Mostrar hora", "Hora em cada mensagem", |ui| {
                theme::toggle(ui, &mut self.s.chat_timestamps, a);
            });
            theme::setting_row(ui, "Tamanho do texto", "", |ui| {
                ui.add(egui::Slider::new(&mut self.s.chat_font, 11.0..=22.0).suffix(" px"));
            });
        });
    }

    fn tab_notifications(&mut self, ui: &mut egui::Ui) {
        let a = self.pal.accent;
        theme::card(ui, "Sons", |ui| {
            theme::setting_row(ui, "Volume dos sons", "", |ui| {
                ui.add(
                    egui::Slider::new(&mut self.s.sound_volume, 0.0..=1.0)
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                );
            });
            theme::setting_row(ui, "Entradas / saídas do canal", "", |ui| {
                theme::toggle(ui, &mut self.s.sound_join_leave, a);
            });
            theme::setting_row(ui, "Mensagens", "", |ui| {
                theme::toggle(ui, &mut self.s.sound_message, a);
            });
            theme::setting_row(ui, "Cutucões", "", |ui| {
                theme::toggle(ui, &mut self.s.sound_poke, a);
            });
            if ui.button("Testar som").clicked() {
                self.audio.play_tone(crate::audio::Tone::Poke);
            }
        });
    }

    fn tab_os(&mut self, ui: &mut egui::Ui) {
        let a = self.pal.accent;
        theme::card(ui, "Aplicação", |ui| {
            theme::setting_row(
                ui,
                "Iniciar com o Windows",
                "Abre o SPEAK2MUCH (minimizado) ao iniciar sessão",
                |ui| {
                    theme::toggle(ui, &mut self.s.start_with_windows, a);
                },
            );
            theme::setting_row(
                ui,
                "Iniciar minimizado",
                "Abre sempre minimizado na barra de tarefas",
                |ui| {
                    theme::toggle(ui, &mut self.s.start_minimized, a);
                },
            );
            theme::setting_row(ui, "Piscar a barra de tarefas para cutucões", "", |ui| {
                theme::toggle(ui, &mut self.s.flash_on_poke, a);
            });
            theme::setting_row(
                ui,
                "Piscar a barra de tarefas ao receber mensagem",
                "",
                |ui| {
                    theme::toggle(ui, &mut self.s.flash_on_message, a);
                },
            );
            theme::setting_row(
                ui,
                "Silenciar microfone ao bloquear",
                "Desliga o microfone quando o computador é bloqueado (Win+L)",
                |ui| {
                    theme::toggle(ui, &mut self.s.mute_on_lock, a);
                },
            );
        });
    }

    fn tab_about(&mut self, ui: &mut egui::Ui) {
        let a = self.pal.accent;
        let mascot = self.mascot.as_ref().map(|t| t.id());
        let mut check = false;
        theme::card(ui, "", |ui| {
            if let Some(t) = mascot {
                ui.image((t, egui::vec2(120.0, 120.0)));
            }
            ui.label(RichText::new("SPEAK2MUCH").size(30.0).strong().color(a));
            if ui.button("Procurar atualizações").clicked() {
                check = true;
            }
            ui.label(RichText::new(format!("Cliente v{}", env!("CARGO_PKG_VERSION"))).color(DIM));
            ui.add_space(8.0);
            ui.label("Voz leve em Rust: Opus 48 kHz, supressão de ruído RNNoise, VAD/PTT, teclas globais.");
            ui.label("Partilha de ecrã/aplicação sempre P2P (H.264 OpenH264 + Opus estéreo).");
            ui.add_space(8.0);
            ui.hyperlink_to(
                "github.com/NunesDanielPT/SPEAK2MUCH",
                "https://github.com/NunesDanielPT/SPEAK2MUCH",
            );
            ui.add_space(8.0);
            ui.label(
                RichText::new(format!(
                    "Definições: {}",
                    crate::config::config_dir().display()
                ))
                .small()
                .color(FAINT),
            );
        });
        if check {
            self.do_action(Action::CheckUpdates);
        }
    }
}

fn device_combo(
    ui: &mut egui::Ui,
    id: &str,
    value: &mut Option<String>,
    list: &[String],
    default_name: &str,
) {
    let text = match value {
        None => format!("Dispositivo padrão  ·  {default_name}"),
        Some(n) => n.clone(),
    };
    egui::ComboBox::from_id_salt(id)
        .width(ui.available_width() - 10.0)
        .selected_text(text)
        .show_ui(ui, |ui| {
            ui.selectable_value(
                value,
                None,
                format!("Dispositivo padrão  ·  {default_name}"),
            );
            for d in list {
                ui.selectable_value(value, Some(d.clone()), d);
            }
        });
}

pub fn privacy_pills(ui: &mut egui::Ui, v: &mut StreamPrivacy, a: Color32) -> bool {
    theme::pills(
        ui,
        v,
        &[
            (StreamPrivacy::Public, "Público"),
            (StreamPrivacy::Channel, "Canal"),
            (StreamPrivacy::Private, "Privado"),
        ],
        a,
    )
}

/// UI partilhada entre Definições → Vídeo e o diálogo de transmissão.
pub fn stream_settings_ui(
    ui: &mut egui::Ui,
    st: &mut crate::config::StreamSettings,
    a: Color32,
    full: bool,
) {
    ui.label(RichText::new("Configurações básicas").color(DIM));
    ui.add_space(4.0);
    theme::setting_row(ui, "Predefinição", "", |ui| {
        let mut p = st.preset;
        let opts: Vec<(StreamPreset, &str)> =
            StreamPreset::ALL.iter().map(|p| (*p, p.label())).collect();
        if theme::pills(ui, &mut p, &opts, a) {
            st.preset = p;
            if let Some((r, f, b)) = p.values() {
                st.resolution = r;
                st.fps = f;
                st.bitrate_kbps = b;
            }
        }
    });
    theme::setting_row(
        ui,
        "Áudio do sistema",
        "Envia o som do PC (loopback) a quem vê",
        |ui| {
            theme::toggle(ui, &mut st.system_audio, a);
        },
    );
    theme::setting_row(
        ui,
        "Privacidade",
        "Público: todos · Canal: só o teu canal · Privado: aprovas cada pedido",
        |ui| {
            privacy_pills(ui, &mut st.privacy, a);
        },
    );
    if !full {
        return;
    }
    ui.add_space(8.0);
    ui.label(RichText::new("Configurações avançadas").color(a));
    ui.add_space(4.0);
    let before = (st.resolution, st.fps, st.bitrate_kbps);
    theme::setting_row(ui, "Resolução", "", |ui| {
        let opts: Vec<(Resolution, &str)> =
            Resolution::ALL.iter().map(|r| (*r, r.label())).collect();
        let mut r = st.resolution;
        theme::pills(ui, &mut r, &opts, a);
        st.resolution = r;
    });
    theme::setting_row(ui, "FPS", "", |ui| {
        let mut f = st.fps;
        theme::pills(
            ui,
            &mut f,
            &[(5u32, "5"), (15, "15"), (30, "30"), (60, "60")],
            a,
        );
        st.fps = f;
    });
    theme::setting_row(ui, "Taxa de bits", "", |ui| {
        if ui
            .add(egui::Button::new(RichText::new("+").color(GREEN)))
            .clicked()
        {
            st.bitrate_kbps = (st.bitrate_kbps + 500).min(50_000);
        }
        ui.add(
            egui::DragValue::new(&mut st.bitrate_kbps)
                .range(300..=50_000)
                .speed(50)
                .suffix(" kbps"),
        );
        if ui
            .add(egui::Button::new(RichText::new("−").color(RED)))
            .clicked()
        {
            st.bitrate_kbps = st.bitrate_kbps.saturating_sub(500).max(300);
        }
    });
    theme::setting_row(ui, "Taxa de bits de áudio", "", |ui| {
        let mut k = st.audio_kbps;
        theme::pills(
            ui,
            &mut k,
            &[
                (64u32, "64"),
                (96, "96"),
                (128, "128"),
                (192, "192"),
                (256, "256"),
                (320, "320"),
            ],
            a,
        );
        st.audio_kbps = k;
    });
    theme::setting_row(ui, "Limite de espectadores", "0 = sem limite", |ui| {
        if ui
            .add(egui::Button::new(RichText::new("+").color(GREEN)))
            .clicked()
        {
            st.viewer_limit += 1;
        }
        ui.add(egui::DragValue::new(&mut st.viewer_limit).range(0..=100));
        if ui
            .add(egui::Button::new(RichText::new("−").color(RED)))
            .clicked()
        {
            st.viewer_limit = st.viewer_limit.saturating_sub(1);
        }
    });
    theme::setting_row(
        ui,
        "Modo de conexão",
        "O vídeo nunca passa pelo servidor",
        |ui| {
            ui.add_enabled(false, egui::Button::new("Servidor"));
            ui.add(egui::Button::new(RichText::new("P2P").color(Color32::WHITE)).fill(a));
        },
    );
    if before != (st.resolution, st.fps, st.bitrate_kbps) {
        st.preset = StreamPreset::Custom;
    }
}
