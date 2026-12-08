use super::app::*;
use super::settings_view::stream_settings_ui;
use super::theme::{self, *};
use crate::stream::CaptureSource;
use eframe::egui::{self, Color32, RichText, Rounding, Stroke};
use s2m_proto::StreamKind;

fn modal<R>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    width: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    // dimmed backdrop
    egui::Area::new(egui::Id::new((id, "dim")))
        .order(egui::Order::Middle)
        .fixed_pos(egui::pos2(0.0, 0.0))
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
                .fill(CARD),
        )
        .show(ctx, |ui| {
            ui.label(RichText::new(title).size(20.0).strong());
            ui.add_space(12.0);
            add(ui)
        })
        .and_then(|r| r.inner)
}

fn field(ui: &mut egui::Ui, label: &str) {
    ui.label(RichText::new(label).small().color(DIM));
}

impl App {
    pub fn dialogs(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        let accent = self.pal.accent;
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));

        // ------------------------------------------------ connect
        if self.connect_form.is_some() {
            let mut close = esc;
            let mut go = false;
            let bookmarks = self.s.bookmarks.clone();
            let connecting = self.connecting.clone();
            modal(
                ctx,
                "connect",
                crate::i18n::t("Connect to a server"),
                440.0,
                |ui| {
                    let f = self.connect_form.as_mut().unwrap();
                    if !bookmarks.is_empty() {
                        field(ui, crate::i18n::t("BOOKMARKS"));
                        ui.horizontal_wrapped(|ui| {
                            for b in &bookmarks {
                                let l = if b.label.is_empty() {
                                    format!("{}:{}", b.host, b.port)
                                } else {
                                    b.label.clone()
                                };
                                if ui.button(l.clone()).clicked() {
                                    f.bm = b.clone();
                                }
                            }
                        });
                        ui.add_space(8.0);
                    }
                    field(ui, crate::i18n::t("ADDRESS (IP or domain)"));
                    ui.horizontal(|ui| {
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut f.bm.host)
                                .hint_text("ex. 192.168.1.10 ou voz.exemplo.pt")
                                .desired_width(300.0),
                        );
                        if f.bm.host.is_empty() {
                            r.request_focus();
                        }
                        ui.add(
                            egui::DragValue::new(&mut f.bm.port)
                                .range(1..=65535)
                                .prefix(":"),
                        );
                    });
                    ui.add_space(6.0);
                    field(ui, crate::i18n::t("NICKNAME"));
                    ui.add(
                        egui::TextEdit::singleline(&mut f.bm.nickname)
                            .desired_width(f32::INFINITY)
                            .char_limit(32),
                    );
                    ui.add_space(6.0);
                    field(ui, crate::i18n::t("SERVER PASSWORD (if any)"));
                    ui.add(
                        egui::TextEdit::singleline(&mut f.bm.server_password)
                            .password(true)
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(4.0);
                    ui.checkbox(&mut f.show_admin, crate::i18n::t("Join as admin"));
                    if f.show_admin {
                        ui.add(
                            egui::TextEdit::singleline(&mut f.bm.admin_password)
                                .password(true)
                                .hint_text("Password de admin")
                                .desired_width(f32::INFINITY),
                        );
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut f.save, crate::i18n::t("Save to bookmarks"));
                        if f.save {
                            ui.add(
                                egui::TextEdit::singleline(&mut f.bm.label)
                                    .hint_text("Nome (opcional)")
                                    .desired_width(160.0),
                            );
                        }
                    });
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        let ok = !f.bm.host.trim().is_empty() && !f.bm.nickname.trim().is_empty();
                        let b = egui::Button::new(
                            RichText::new(if connecting.is_some() {
                                crate::i18n::t("Connecting…")
                            } else {
                                crate::i18n::t("Connect")
                            })
                            .color(Color32::WHITE),
                        )
                        .fill(accent)
                        .min_size(egui::vec2(120.0, 34.0));
                        if ui.add_enabled(ok && connecting.is_none(), b).clicked()
                            || (ok && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                        {
                            go = true;
                        }
                        if ui
                            .add(
                                egui::Button::new(crate::i18n::t("Cancel"))
                                    .min_size(egui::vec2(100.0, 34.0)),
                            )
                            .clicked()
                        {
                            close = true;
                        }
                        if connecting.is_some() {
                            ui.spinner();
                        }
                    });
                },
            );
            if go {
                let bm = self.connect_form.as_ref().unwrap().bm.clone();
                acts.push(Action::Connect(bm));
            }
            if close {
                self.connect_form = None;
            }
        }

        // ------------------------------------------------ channel
        if self.channel_form.is_some() {
            let mut close = esc;
            let mut submit = false;
            let is_admin = self.sess.as_ref().map(|s| s.is_admin).unwrap_or(false);
            let parent_name = self
                .channel_form
                .as_ref()
                .and_then(|f| f.parent)
                .and_then(|p| {
                    self.sess
                        .as_ref()
                        .and_then(|s| s.channels.get(&p).map(|c| c.name.clone()))
                });
            let editing = self.channel_form.as_ref().unwrap().edit.is_some();
            modal(
                ctx,
                "chan",
                if editing {
                    crate::i18n::t("Edit channel")
                } else {
                    crate::i18n::t("Create channel")
                },
                400.0,
                |ui| {
                    let f = self.channel_form.as_mut().unwrap();
                    if let Some(p) = parent_name {
                        ui.label(RichText::new(crate::tr!("Subchannel of #{}", p)).color(DIM));
                    }
                    field(ui, crate::i18n::t("NAME"));
                    ui.add(
                        egui::TextEdit::singleline(&mut f.name)
                            .desired_width(f32::INFINITY)
                            .char_limit(40),
                    )
                    .request_focus();
                    field(ui, crate::i18n::t("TOPIC"));
                    ui.add(egui::TextEdit::singleline(&mut f.topic).desired_width(f32::INFINITY));
                    if editing {
                        ui.checkbox(&mut f.change_password, crate::i18n::t("Change password"));
                    }
                    if !editing || f.change_password {
                        field(ui, crate::i18n::t("PASSWORD (empty = none)"));
                        ui.add(
                            egui::TextEdit::singleline(&mut f.password)
                                .password(true)
                                .desired_width(f32::INFINITY),
                        );
                    }
                    ui.horizontal(|ui| {
                        field(ui, crate::i18n::t("MAX USERS (0 = unlimited)"));
                        ui.add(egui::DragValue::new(&mut f.max_clients).range(0..=500));
                    });
                    if !editing {
                        ui.add_enabled_ui(is_admin, |ui| {
                            ui.checkbox(
                                &mut f.permanent,
                                crate::i18n::t(
                                    "Permanent (admins only) — otherwise it is deleted when empty",
                                ),
                            );
                        });
                    }
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let b = egui::Button::new(
                            RichText::new(if editing {
                                crate::i18n::t("Save")
                            } else {
                                crate::i18n::t("Create and join")
                            })
                            .color(Color32::WHITE),
                        )
                        .fill(accent);
                        if ui.add_enabled(!f.name.trim().is_empty(), b).clicked() {
                            submit = true;
                        }
                        if ui.button(crate::i18n::t("Cancel")).clicked() {
                            close = true;
                        }
                    });
                },
            );
            if submit {
                acts.push(Action::SubmitChannel);
            } else if close {
                self.channel_form = None;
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
                        .fill(CARD_HI)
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
                                    .fill(GREEN.linear_multiply(0.7)),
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
                                    .color(DIM),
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
                                            RichText::new(&u.notes).small().color(DIM),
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
                                .color(DIM),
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
        let title = if step2 {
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
                                ui.label(RichText::new(crate::i18n::t("Searching…")).color(DIM));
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
                                            CARD_HI
                                        })
                                        .rounding(Rounding::same(12.0))
                                        .stroke(Stroke::new(
                                            if sel { 2.0_f32 } else { 1.0 },
                                            if sel { accent } else { LINE },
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
                                                    RichText::new(&src.subtitle).small().color(DIM),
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
                                .color(DIM),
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
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(crate::i18n::t("Start stream")).color(Color32::WHITE),
                            )
                            .fill(RED.linear_multiply(0.85))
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
                acts.push(Action::StartStream);
            }
        } else if close {
            self.picker = None;
        }
    }
}
