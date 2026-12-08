use super::app::*;
use super::icons::{self, Icon};
use super::theme::{self, *};
use crate::config::{HotkeyAction, Resolution, StreamPreset};
use eframe::egui::{self, Color32, RichText, Rounding};
use s2m_proto::{ClientMsg, StreamPrivacy};
use std::sync::atomic::Ordering;

const TABS: [(SettingsTab, Icon, &str); 10] = [
    (SettingsTab::Account, Icon::User, "Account and identity"),
    (SettingsTab::Privacy, Icon::Shield, "Privacy"),
    (SettingsTab::Appearance, Icon::Palette, "Appearance"),
    (SettingsTab::Audio, Icon::Mic, "Audio"),
    (SettingsTab::Video, Icon::Screen, "Video / streaming"),
    (SettingsTab::Hotkeys, Icon::Keyboard, "Hotkeys"),
    (SettingsTab::Chat, Icon::Chat, "Chat"),
    (SettingsTab::Notifications, Icon::Bell, "Notifications"),
    (SettingsTab::Os, Icon::Window, "OS specific"),
    (SettingsTab::About, Icon::Info, "About"),
];

impl App {
    /// Options window (like TeamSpeak 3): categories on the left, page on the right.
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
        // dimmed backdrop
        egui::Area::new(egui::Id::new("opts_dim"))
            .order(egui::Order::Middle)
            .fixed_pos(egui::pos2(0.0, 0.0))
            .show(ctx, |ui| {
                let r = ctx.screen_rect();
                ui.allocate_rect(r, egui::Sense::click());
                ui.painter()
                    .rect_filled(r, Rounding::ZERO, Color32::from_black_alpha(140));
            });
        egui::Window::new(crate::i18n::t("Options"))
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
                    // ---- categories (vertical)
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
                    // ---- page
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
        theme::card(ui, crate::i18n::t("Account"), |ui| {
            theme::setting_row(
                ui,
                crate::i18n::t("Nickname"),
                crate::i18n::t("The name others see on servers"),
                |ui| {
                    let connected = self.sess.is_some();
                    if connected && ui.button(crate::i18n::t("Apply now")).clicked() {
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
                crate::i18n::t("Away message"),
                crate::i18n::t("Shown when you go away"),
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
                crate::i18n::t("Connect automatically"),
                crate::i18n::t("On start, connect to the last server"),
                |ui| {
                    theme::toggle(ui, &mut self.s.auto_connect, a);
                },
            );
        });
        ui.add_space(10.0);
        theme::card(ui, crate::i18n::t("Identity"), |ui| {
            ui.label(
                RichText::new(crate::i18n::t(
                    "Your identity tells you apart from everyone else (per-user volumes, etc.).",
                ))
                .small()
                .color(DIM),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.monospace(&self.s.identity);
                if ui.button(crate::i18n::t("Copy")).clicked() {
                    ui.ctx().copy_text(self.s.identity.clone());
                }
                if ui
                    .button(RichText::new(crate::i18n::t("Generate new")).color(AMBER))
                    .clicked()
                {
                    self.s.identity = crate::config::new_identity();
                }
            });
        });
        ui.add_space(10.0);
        theme::card(ui, crate::i18n::t("Bookmarks"), |ui| {
            if self.s.bookmarks.is_empty() {
                ui.label(
                    RichText::new(crate::i18n::t(
                        "No bookmarks yet. Tick \"Save to bookmarks\" when connecting.",
                    ))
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
                    if ui.button(crate::i18n::t("Remove")).clicked() {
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
        theme::card(ui, crate::i18n::t("Privacy"), |ui| {
            theme::setting_row(
                ui,
                crate::i18n::t("Accept private messages"),
                crate::i18n::t("Turn off to ignore private messages"),
                |ui| {
                    theme::toggle(ui, &mut self.s.allow_private_messages, a);
                },
            );
            theme::setting_row(
                ui,
                crate::i18n::t("Accept pokes"),
                crate::i18n::t("Turn off to ignore pokes"),
                |ui| {
                    theme::toggle(ui, &mut self.s.allow_pokes, a);
                },
            );
            theme::setting_row(
                ui,
                crate::i18n::t("Stream privacy"),
                crate::i18n::t("Who can watch your screen by default"),
                |ui| {
                    privacy_pills(ui, &mut self.s.stream.privacy, a);
                },
            );
        });
    }

    fn tab_appearance(&mut self, ui: &mut egui::Ui) {
        let a = self.pal.accent;
        theme::card(ui, crate::i18n::t("Appearance"), |ui| {
            theme::setting_row(
                ui,
                crate::i18n::t("Language"),
                crate::i18n::t("The app's language"),
                |ui| {
                    let opts: Vec<(&str, &str)> = crate::i18n::LOCALES
                        .iter()
                        .map(|l| (l.code, l.name))
                        .collect();
                    let mut cur: &str = &self.s.language;
                    let mut sel = opts
                        .iter()
                        .find(|(c, _)| *c == cur)
                        .map(|(c, _)| *c)
                        .unwrap_or("en");
                    if theme::pills(ui, &mut sel, &opts, a) {
                        cur = sel;
                        self.s.language = cur.to_string();
                    }
                },
            );
            theme::setting_row(ui, crate::i18n::t("Accent colour"), "", |ui| {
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
            theme::setting_row(ui, crate::i18n::t("Interface scale"), "", |ui| {
                ui.add(
                    egui::Slider::new(&mut self.s.ui_scale, 0.8..=1.6)
                        .step_by(0.05)
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                );
            });
            theme::setting_row(
                ui,
                crate::i18n::t("Compact mode"),
                crate::i18n::t("Less spacing, more content"),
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
        theme::card(ui, crate::i18n::t("Microphone"), |ui| {
            ui.label(RichText::new(crate::i18n::t("Capture device")).color(DIM));
            device_combo(ui, "in_dev", &mut self.s.input_device, &ins, &def_in);
            if let Some(e) = self.audio.shared.input_error.lock().clone() {
                ui.label(RichText::new(crate::tr!("Warning: {}", e)).color(AMBER));
            }
            ui.add_space(8.0);
            // transmission mode
            let mut ptt = self.s.ptt;
            theme::setting_row(
                ui,
                crate::i18n::t("Push to talk (PTT)"),
                crate::i18n::t(
                    "Only opens the microphone while you hold the key (set it in Hotkeys)",
                ),
                |ui| {
                    if theme::toggle(ui, &mut ptt, a).changed() && ptt {
                        self.s.vad = false;
                    }
                },
            );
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
                    RichText::new(crate::i18n::t("You haven't set a PTT key yet (Hotkeys)"))
                        .small()
                        .color(AMBER),
                );
            }
            let mut vad = self.s.vad;
            theme::setting_row(
                ui,
                crate::i18n::t("Voice activity detection (VAD)"),
                crate::i18n::t("Transmits automatically when you speak"),
                |ui| {
                    if theme::toggle(ui, &mut vad, a).changed() && vad {
                        self.s.ptt = false;
                    }
                },
            );
            self.s.vad = vad;
            if !self.s.ptt && !self.s.vad {
                ui.label(
                    RichText::new(crate::i18n::t("Continuous transmission (always open)"))
                        .small()
                        .color(DIM),
                );
            }
            if self.s.vad {
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::t("     Mode"));
                    egui::ComboBox::from_id_salt("vadmode")
                        .selected_text(if self.s.vad_auto {
                            crate::i18n::t("Automatic (AI)")
                        } else {
                            crate::i18n::t("Manual (threshold)")
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.s.vad_auto,
                                true,
                                crate::i18n::t("Automatic (AI)"),
                            );
                            ui.selectable_value(
                                &mut self.s.vad_auto,
                                false,
                                crate::i18n::t("Manual (threshold)"),
                            );
                        });
                });
                if !self.s.vad_auto {
                    ui.horizontal(|ui| {
                        ui.label(crate::i18n::t("     Threshold"));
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
                    RichText::new(crate::tr!(
                        "Level {} dB",
                        format!("{:>5.0}", self.audio.shared.level_db())
                    ))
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
            theme::setting_row(ui, crate::i18n::t("Microphone volume"), "", |ui| {
                ui.add(
                    egui::Slider::new(&mut self.s.input_gain, 0.0..=3.0)
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                );
            });
            theme::setting_row(
                ui,
                crate::i18n::t("Unmute microphone when connecting"),
                crate::i18n::t("When you join a server, the microphone is on"),
                |ui| {
                    theme::toggle(ui, &mut self.s.auto_unmute_on_connect, a);
                },
            );
            theme::setting_row(
                ui,
                crate::i18n::t("Restore the microphone automatically"),
                crate::i18n::t("After you unlock the PC, the microphone goes back to how it was"),
                |ui| {
                    theme::toggle(ui, &mut self.s.restore_mic_after, a);
                },
            );
        });
        ui.add_space(10.0);
        theme::card(ui, crate::i18n::t("Speakers / headphones"), |ui| {
            ui.label(RichText::new(crate::i18n::t("Playback device")).color(DIM));
            device_combo(ui, "out_dev", &mut self.s.output_device, &outs, &def_out);
            if let Some(e) = self.audio.shared.output_error.lock().clone() {
                ui.label(RichText::new(crate::tr!("Warning: {}", e)).color(AMBER));
            }
            ui.add_space(6.0);
            theme::setting_row(
                ui,
                crate::i18n::t("Output volume"),
                crate::i18n::t("Overall volume of other people's voices"),
                |ui| {
                    ui.add(
                        egui::Slider::new(&mut self.s.output_volume, 0.0..=1.5)
                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                    );
                },
            );
        });
        ui.add_space(10.0);
        theme::card(ui, crate::i18n::t("Audio processing"), |ui| {
            let mut lb = self.audio.shared.loopback.load(Ordering::Relaxed);
            theme::setting_row(
                ui,
                crate::i18n::t("Test microphone"),
                crate::i18n::t("Hear yourself in real time, with all processing applied"),
                |ui| {
                    let label = if lb {
                        crate::i18n::t("Stop test")
                    } else {
                        crate::i18n::t("Test microphone")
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
                crate::i18n::t("Noise reduction"),
                crate::i18n::t("RNNoise (neural network) + gate. Higher = more aggressive"),
                |ui| {
                    let mut lvl = self.s.noise_reduction;
                    theme::pills(
                        ui,
                        &mut lvl,
                        &[
                            (0u8, crate::i18n::t("Off")),
                            (1, crate::i18n::t("Low")),
                            (2, crate::i18n::t("Medium")),
                            (3, crate::i18n::t("High")),
                        ],
                        a,
                    );
                    self.s.noise_reduction = lvl;
                },
            );
            theme::setting_row(
                ui,
                crate::i18n::t("Automatic gain control"),
                crate::i18n::t("Keeps your voice at a steady volume"),
                |ui| {
                    theme::toggle(ui, &mut self.s.agc, a);
                },
            );
            theme::setting_row(
                ui,
                crate::i18n::t("Voice quality (Opus)"),
                crate::i18n::t("More kbps = better quality, more data"),
                |ui| {
                    ui.add(egui::Slider::new(&mut self.s.voice_kbps, 16..=128).suffix(" kbps"));
                },
            );
        });
    }

    fn tab_video(&mut self, ui: &mut egui::Ui) {
        let a = self.pal.accent;
        theme::card(ui, crate::i18n::t("Stream presets"), |ui| {
            stream_settings_ui(ui, &mut self.s.stream, a, true);
        });
        ui.add_space(10.0);
        theme::card(ui, crate::i18n::t("How it works"), |ui| {
            ui.label(RichText::new(crate::i18n::t("Streams are P2P: the video goes straight from your PC to the viewer, without going through the server. The server only introduces both sides (UDP hole punching).")).color(DIM));
            ui.label(RichText::new(crate::i18n::t("Each viewer gets their own stream — your upload is multiplied by the number of viewers.")).small().color(FAINT));
        });
    }

    fn tab_hotkeys(&mut self, ui: &mut egui::Ui) {
        let a = self.pal.accent;
        theme::card(ui, "", |ui| {
            theme::setting_row(
                ui,
                crate::i18n::t("Require exact match"),
                crate::i18n::t("Hotkeys only fire when no other keys are held"),
                |ui| {
                    theme::toggle(ui, &mut self.s.exact_hotkeys, a);
                },
            );
        });
        ui.add_space(10.0);
        theme::card(ui, crate::i18n::t("Bindings"), |ui| {
            ui.label(RichText::new(crate::i18n::t("They work in any window (e.g. in game). Mouse side buttons are supported. Esc cancels.")).small().color(DIM));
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
                        crate::i18n::t("Press the combination…").to_string()
                    } else {
                        self.s
                            .hotkeys
                            .get(&action)
                            .map(crate::hotkeys::binding_label)
                            .unwrap_or_else(|| crate::i18n::t("Set").into())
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
                    RichText::new(crate::i18n::t(
                        "Global hotkeys are only available on Windows.",
                    ))
                    .color(AMBER),
                );
            }
        });
    }

    fn tab_chat(&mut self, ui: &mut egui::Ui) {
        let a = self.pal.accent;
        theme::card(ui, crate::i18n::t("Chat"), |ui| {
            theme::setting_row(
                ui,
                crate::i18n::t("Show time"),
                crate::i18n::t("Time on every message"),
                |ui| {
                    theme::toggle(ui, &mut self.s.chat_timestamps, a);
                },
            );
            theme::setting_row(ui, crate::i18n::t("Text size"), "", |ui| {
                ui.add(egui::Slider::new(&mut self.s.chat_font, 11.0..=22.0).suffix(" px"));
            });
        });
    }

    fn tab_notifications(&mut self, ui: &mut egui::Ui) {
        let a = self.pal.accent;
        theme::card(ui, crate::i18n::t("Sounds"), |ui| {
            theme::setting_row(ui, crate::i18n::t("Sound volume"), "", |ui| {
                ui.add(
                    egui::Slider::new(&mut self.s.sound_volume, 0.0..=1.0)
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                );
            });
            theme::setting_row(ui, crate::i18n::t("Channel joins / leaves"), "", |ui| {
                theme::toggle(ui, &mut self.s.sound_join_leave, a);
            });
            theme::setting_row(ui, crate::i18n::t("Messages"), "", |ui| {
                theme::toggle(ui, &mut self.s.sound_message, a);
            });
            theme::setting_row(ui, crate::i18n::t("Pokes"), "", |ui| {
                theme::toggle(ui, &mut self.s.sound_poke, a);
            });
            if ui.button(crate::i18n::t("Test sound")).clicked() {
                self.audio.play_tone(crate::audio::Tone::Poke);
            }
        });
    }

    fn tab_os(&mut self, ui: &mut egui::Ui) {
        let a = self.pal.accent;
        theme::card(ui, crate::i18n::t("Application"), |ui| {
            theme::setting_row(
                ui,
                crate::i18n::t("Start with Windows"),
                crate::i18n::t("Opens SPEAK2MUCH (minimised) when you sign in"),
                |ui| {
                    theme::toggle(ui, &mut self.s.start_with_windows, a);
                },
            );
            theme::setting_row(
                ui,
                crate::i18n::t("Start minimised"),
                crate::i18n::t("Always opens minimised to the taskbar"),
                |ui| {
                    theme::toggle(ui, &mut self.s.start_minimized, a);
                },
            );
            theme::setting_row(ui, crate::i18n::t("Flash the taskbar on pokes"), "", |ui| {
                theme::toggle(ui, &mut self.s.flash_on_poke, a);
            });
            theme::setting_row(
                ui,
                crate::i18n::t("Flash the taskbar on new messages"),
                "",
                |ui| {
                    theme::toggle(ui, &mut self.s.flash_on_message, a);
                },
            );
            theme::setting_row(
                ui,
                crate::i18n::t("Mute microphone on lock"),
                crate::i18n::t("Mutes the microphone when the computer is locked (Win+L)"),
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
            if ui.button(crate::i18n::t("Check for updates")).clicked() {
                check = true;
            }
            ui.label(RichText::new(crate::tr!("Client v{}", env!("CARGO_PKG_VERSION"))).color(DIM));
            ui.add_space(8.0);
            ui.label(crate::i18n::t("Lightweight voice in Rust: Opus 48 kHz, RNNoise noise suppression, VAD/PTT, global hotkeys."));
            ui.label(crate::i18n::t(
                "P2P screen/application sharing (H.264 OpenH264 + stereo Opus).",
            ));
            ui.add_space(8.0);
            if let Some(url) = crate::updater::project_url() {
                ui.hyperlink_to(url.trim_start_matches("https://"), &url);
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new(crate::tr!(
                    "Settings: {}",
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
        None => crate::tr!("Default device  ·  {}", default_name),
        Some(n) => n.clone(),
    };
    egui::ComboBox::from_id_salt(id)
        .width(ui.available_width() - 10.0)
        .selected_text(text)
        .show_ui(ui, |ui| {
            ui.selectable_value(
                value,
                None,
                crate::tr!("Default device  ·  {}", default_name),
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
            (StreamPrivacy::Public, crate::i18n::t("Public")),
            (StreamPrivacy::Channel, crate::i18n::t("Channel")),
            (StreamPrivacy::Private, crate::i18n::t("Private")),
        ],
        a,
    )
}

/// UI shared by Settings → Video and the stream dialog.
pub fn stream_settings_ui(
    ui: &mut egui::Ui,
    st: &mut crate::config::StreamSettings,
    a: Color32,
    full: bool,
) {
    ui.label(RichText::new(crate::i18n::t("Basic settings")).color(DIM));
    ui.add_space(4.0);
    theme::setting_row(ui, crate::i18n::t("Preset"), "", |ui| {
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
        crate::i18n::t("System audio"),
        crate::i18n::t("Sends your PC sound (loopback) to viewers"),
        |ui| {
            theme::toggle(ui, &mut st.system_audio, a);
        },
    );
    theme::setting_row(
        ui,
        crate::i18n::t("Privacy"),
        crate::i18n::t(
            "Public: everyone · Channel: your channel only · Private: you approve each request",
        ),
        |ui| {
            privacy_pills(ui, &mut st.privacy, a);
        },
    );
    if !full {
        return;
    }
    ui.add_space(8.0);
    ui.label(RichText::new(crate::i18n::t("Advanced settings")).color(a));
    ui.add_space(4.0);
    let before = (st.resolution, st.fps, st.bitrate_kbps);
    theme::setting_row(ui, crate::i18n::t("Resolution"), "", |ui| {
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
    theme::setting_row(ui, crate::i18n::t("Bitrate"), "", |ui| {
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
    theme::setting_row(ui, crate::i18n::t("Audio bitrate"), "", |ui| {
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
    theme::setting_row(
        ui,
        crate::i18n::t("Viewer limit"),
        crate::i18n::t("0 = no limit"),
        |ui| {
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
        },
    );
    theme::setting_row(
        ui,
        crate::i18n::t("Connection mode"),
        crate::i18n::t("Video never goes through the server"),
        |ui| {
            ui.add_enabled(false, egui::Button::new(crate::i18n::t("Server")));
            ui.add(egui::Button::new(RichText::new("P2P").color(Color32::WHITE)).fill(a));
        },
    );
    if before != (st.resolution, st.fps, st.bitrate_kbps) {
        st.preset = StreamPreset::Custom;
    }
}
