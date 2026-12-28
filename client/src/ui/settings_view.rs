use super::app::*;
use super::icons::{self, Icon};
use super::theme::{self, *};
use crate::config::{HotkeyAction, Resolution, StreamPreset, ThemeKind};
use eframe::egui::{self, Color32, RichText, Rounding};
use s2m_proto::{ClientMsg, StreamPrivacy};
use std::sync::atomic::Ordering;

/// Option tiles: (section, icon, title, one-line description)
const TILES: [(SettingsTab, Icon, &str, &str); 11] = [
    (
        SettingsTab::Account,
        Icon::User,
        "Profile",
        "Nickname and identity key",
    ),
    (
        SettingsTab::Appearance,
        Icon::Palette,
        "Appearance",
        "Theme, language, size",
    ),
    (
        SettingsTab::Audio,
        Icon::Mic,
        "Voice",
        "Microphone, activation, noise suppression",
    ),
    (
        SettingsTab::Video,
        Icon::Live,
        "Live",
        "Screen sharing quality and privacy",
    ),
    (
        SettingsTab::Hotkeys,
        Icon::Keyboard,
        "Hotkeys",
        "Push-to-talk and shortcuts",
    ),
    (SettingsTab::Chat, Icon::Chat, "Chat", "Font, timestamps"),
    (
        SettingsTab::Notifications,
        Icon::Bell,
        "Notifications",
        "Sounds and alerts",
    ),
    (
        SettingsTab::Privacy,
        Icon::Shield,
        "Privacy",
        "Who can poke, message or watch you",
    ),
    (
        SettingsTab::Overlay,
        Icon::Overlay,
        "Game overlay",
        "Who is talking, on top of your game",
    ),
    (
        SettingsTab::Os,
        Icon::Window,
        "System",
        "Start-up, tray, updates",
    ),
    (
        SettingsTab::About,
        Icon::Info,
        "About",
        "Version and project",
    ),
];

/// Sections that only make sense on a PC (keys, overlay, Windows, sharing the screen).
fn pc_only(t: SettingsTab) -> bool {
    cfg!(target_os = "android")
        && matches!(
            t,
            SettingsTab::Hotkeys | SettingsTab::Overlay | SettingsTab::Os | SettingsTab::Video
        )
}

impl App {
    /// Phones: the list of sections, then the chosen one full screen.
    fn options_mobile(&mut self, ctx: &egui::Context, tab: SettingsTab) {
        let accent = self.pal.accent;
        let back = self.take_back(ctx);
        let mut close = false;
        if back {
            if self.m_opts_open {
                self.m_opts_open = false;
            } else {
                close = true;
            }
        }
        egui::Area::new(egui::Id::new("options_m"))
            .order(egui::Order::Foreground)
            .fixed_pos(ctx.screen_rect().min)
            .show(ctx, |ui| {
                let r = ctx.screen_rect();
                ui.set_min_size(r.size());
                ui.set_max_size(r.size());
                ui.painter().rect_filled(r, Rounding::ZERO, PANEL_SOLID());
                egui::Frame::none()
                    .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                    .show(ui, |ui| {
                        ui.set_width(r.width() - 28.0);
                        ui.horizontal(|ui| {
                            let label = if self.m_opts_open {
                                format!("‹  {}", crate::i18n::t("Options"))
                            } else {
                                "‹".to_string()
                            };
                            if ui
                                .add(
                                    egui::Button::new(RichText::new(label).size(16.0)).frame(false),
                                )
                                .clicked()
                            {
                                if self.m_opts_open {
                                    self.m_opts_open = false;
                                } else {
                                    close = true;
                                }
                            }
                            if !self.m_opts_open {
                                ui.label(
                                    RichText::new(crate::i18n::t("Options"))
                                        .size(20.0)
                                        .strong()
                                        .color(TEXT()),
                                );
                            }
                        });
                        ui.add_space(6.0);
                        if !self.m_opts_open {
                            egui::ScrollArea::vertical()
                                .id_salt("opts_m_nav")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    for (t, ic, title, desc) in
                                        TILES.iter().filter(|t| !pc_only(t.0))
                                    {
                                        let (r, resp) = ui.allocate_exact_size(
                                            egui::vec2(ui.available_width(), 58.0),
                                            egui::Sense::click(),
                                        );
                                        ui.painter().rect_filled(r, Rounding::same(8.0), CARD());
                                        icons::paint(
                                            ui.painter(),
                                            egui::Rect::from_center_size(
                                                egui::pos2(r.left() + 26.0, r.center().y),
                                                egui::vec2(20.0, 20.0),
                                            ),
                                            *ic,
                                            accent,
                                        );
                                        ui.painter().text(
                                            egui::pos2(r.left() + 52.0, r.center().y - 9.0),
                                            egui::Align2::LEFT_CENTER,
                                            crate::i18n::t(title),
                                            egui::FontId::proportional(16.0),
                                            TEXT(),
                                        );
                                        ui.painter().text(
                                            egui::pos2(r.left() + 52.0, r.center().y + 11.0),
                                            egui::Align2::LEFT_CENTER,
                                            crate::i18n::t(desc),
                                            egui::FontId::proportional(12.5),
                                            DIM(),
                                        );
                                        if resp.clicked() {
                                            self.options = Some(*t);
                                            self.m_opts_open = true;
                                        }
                                        ui.add_space(4.0);
                                    }
                                });
                            return;
                        }
                        let title = TILES
                            .iter()
                            .find(|t| t.0 == tab)
                            .map(|t| crate::i18n::t(t.2))
                            .unwrap_or("");
                        ui.label(RichText::new(title).size(20.0).strong().color(TEXT()));
                        ui.add_space(8.0);
                        let w = ui.available_width();
                        egui::ScrollArea::vertical()
                            .id_salt(("opts_m_body", tab as u8))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.set_width(w);
                                match tab {
                                    SettingsTab::Account => self.tab_account(ui),
                                    SettingsTab::Privacy => self.tab_privacy(ui),
                                    SettingsTab::Appearance => self.tab_appearance(ui),
                                    SettingsTab::Audio => self.tab_audio(ui),
                                    SettingsTab::Video => self.tab_video(ui),
                                    SettingsTab::Hotkeys => self.tab_hotkeys(ui),
                                    SettingsTab::Chat => self.tab_chat(ui),
                                    SettingsTab::Notifications => self.tab_notifications(ui),
                                    SettingsTab::Os => self.tab_os(ui),
                                    SettingsTab::Overlay => self.tab_overlay(ui),
                                    SettingsTab::About => self.tab_about(ui),
                                    SettingsTab::Grid => {}
                                }
                                ui.add_space(30.0);
                            });
                    });
            });
        if close {
            self.options = None;
            self.m_opts_open = false;
        }
    }

    pub fn open_options(&mut self, tab: SettingsTab) {
        // "Grid" means: where I was last time (Voice the first time)
        let tab = if tab == SettingsTab::Grid {
            self.options_last
        } else {
            tab
        };
        self.options = Some(tab);
    }

    /// Options: the sections on the left, the chosen one on the right.
    pub fn options_window(&mut self, ctx: &egui::Context) {
        let Some(mut tab) = self.options else {
            return;
        };
        if tab == SettingsTab::Grid {
            tab = self.options_last;
            self.options = Some(tab);
        }
        self.options_last = tab;
        if crate::mobile() || ctx.screen_rect().width() < 700.0 {
            return self.options_mobile(ctx, tab);
        }
        let accent = self.pal.accent;
        let screen = ctx.screen_rect();
        let size = egui::vec2(
            (screen.width() - 80.0).clamp(640.0, 980.0),
            (screen.height() - 80.0).clamp(420.0, 700.0),
        );
        let mut close = false;
        egui::Area::new(egui::Id::new("opts_dim"))
            .order(egui::Order::Middle)
            .fixed_pos(ctx.screen_rect().min)
            .show(ctx, |ui| {
                let r = ctx.screen_rect();
                if ui.allocate_rect(r, egui::Sense::click()).clicked() {
                    close = true;
                }
                ui.painter()
                    .rect_filled(r, Rounding::ZERO, Color32::from_black_alpha(110));
            });
        egui::Area::new(egui::Id::new("options"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(PANEL_SOLID())
                    .stroke(egui::Stroke::new(1.0_f32, LINE()))
                    .rounding(Rounding::same(6.0))
                    .show(ui, |ui| {
                        ui.set_min_size(size);
                        ui.set_max_size(size);
                        let full = ui.max_rect();
                        let nav_w = 210.0;
                        // ---- left: the sections
                        let nav =
                            egui::Rect::from_min_size(full.min, egui::vec2(nav_w, full.height()));
                        ui.painter().rect_filled(
                            nav,
                            Rounding {
                                nw: 6.0,
                                sw: 6.0,
                                ne: 0.0,
                                se: 0.0,
                            },
                            CARD(),
                        );
                        ui.painter().vline(
                            nav.right(),
                            nav.y_range(),
                            egui::Stroke::new(1.0_f32, LINE()),
                        );
                        let mut nav_ui = ui.child_ui(
                            nav.shrink2(egui::vec2(10.0, 14.0)),
                            egui::Layout::top_down(egui::Align::Min),
                            None,
                        );
                        nav_ui.label(
                            RichText::new(crate::i18n::t("Options"))
                                .size(18.0)
                                .strong()
                                .color(TEXT()),
                        );
                        nav_ui.add_space(10.0);
                        egui::ScrollArea::vertical()
                            .id_salt("opts_nav")
                            .auto_shrink([false, false])
                            .show(&mut nav_ui, |ui| {
                                for (t, ic, title, _) in TILES.iter() {
                                    let on = *t == tab;
                                    let (r, resp) = ui.allocate_exact_size(
                                        egui::vec2(ui.available_width(), 34.0),
                                        egui::Sense::click(),
                                    );
                                    let hov = resp.hovered();
                                    if on || hov {
                                        ui.painter().rect_filled(
                                            r,
                                            Rounding::same(5.0),
                                            if on { ACCENT_BG() } else { CARD_HI() },
                                        );
                                    }
                                    if on {
                                        ui.painter().rect_filled(
                                            egui::Rect::from_min_size(
                                                r.min + egui::vec2(0.0, 7.0),
                                                egui::vec2(3.0, 20.0),
                                            ),
                                            Rounding::same(1.5),
                                            accent,
                                        );
                                    }
                                    let col = if on { accent } else { DIM() };
                                    icons::paint(
                                        ui.painter(),
                                        egui::Rect::from_center_size(
                                            egui::pos2(r.left() + 20.0, r.center().y),
                                            egui::vec2(16.0, 16.0),
                                        ),
                                        *ic,
                                        col,
                                    );
                                    ui.painter().text(
                                        egui::pos2(r.left() + 38.0, r.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        crate::i18n::t(title),
                                        egui::FontId::proportional(13.5),
                                        if on {
                                            TEXT()
                                        } else {
                                            TEXT().linear_multiply(0.85)
                                        },
                                    );
                                    if resp
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        self.options = Some(*t);
                                    }
                                    ui.add_space(2.0);
                                }
                            });
                        // ---- right: the chosen section
                        let body = egui::Rect::from_min_max(
                            egui::pos2(nav.right() + 22.0, full.top() + 16.0),
                            full.max - egui::vec2(16.0, 14.0),
                        );
                        let mut body_ui =
                            ui.child_ui(body, egui::Layout::top_down(egui::Align::Min), None);
                        let ui = &mut body_ui;
                        ui.horizontal(|ui| {
                            let (title, desc) = TILES
                                .iter()
                                .find(|t| t.0 == tab)
                                .map(|t| (crate::i18n::t(t.2), crate::i18n::t(t.3)))
                                .unwrap_or((crate::i18n::t("Options"), ""));
                            ui.vertical(|ui| {
                                ui.label(RichText::new(title).size(19.0).strong().color(TEXT()));
                                ui.label(RichText::new(desc).size(12.0).color(DIM()));
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                if theme::icon_button(
                                    ui,
                                    Icon::Close,
                                    false,
                                    false,
                                    accent,
                                    crate::i18n::t("Close"),
                                )
                                .clicked()
                                {
                                    close = true;
                                }
                            });
                        });
                        ui.add_space(10.0);
                        let w = ui.available_width();
                        egui::ScrollArea::vertical()
                            .id_salt(("opts_body", tab as u8))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.set_width(w - 12.0);
                                match tab {
                                    SettingsTab::Account => self.tab_account(ui),
                                    SettingsTab::Privacy => self.tab_privacy(ui),
                                    SettingsTab::Appearance => self.tab_appearance(ui),
                                    SettingsTab::Audio => self.tab_audio(ui),
                                    SettingsTab::Video => self.tab_video(ui),
                                    SettingsTab::Hotkeys => self.tab_hotkeys(ui),
                                    SettingsTab::Chat => self.tab_chat(ui),
                                    SettingsTab::Notifications => self.tab_notifications(ui),
                                    SettingsTab::Os => self.tab_os(ui),
                                    SettingsTab::Overlay => self.tab_overlay(ui),
                                    SettingsTab::About => self.tab_about(ui),
                                    SettingsTab::Grid => {}
                                }
                            });
                    });
            });
        let esc =
            ctx.input(|i| i.key_pressed(egui::Key::Escape)) && self.capturing_hotkey.is_none();
        if close || esc {
            self.options = None;
        }
        if self.options != Some(SettingsTab::Audio) {
            self.audio.shared.loopback.store(false, Ordering::Relaxed);
            self.audio
                .shared
                .mixer
                .lock()
                .clear(crate::audio::Source::Loopback);
        }
    }

    pub fn my_avatar(&mut self, ctx: &egui::Context) -> Option<egui::TextureId> {
        if self.avatar_preview.is_none() {
            let png = crate::servers::load_avatar()?;
            let img = image::load_from_memory(&png).ok()?.to_rgba8();
            self.avatar_preview = Some(ctx.load_texture(
                "my-avatar",
                egui::ColorImage::from_rgba_unmultiplied(
                    [img.width() as usize, img.height() as usize],
                    img.as_raw(),
                ),
                egui::TextureOptions::LINEAR,
            ));
        }
        self.avatar_preview.as_ref().map(|t| t.id())
    }

    pub fn photo_editor(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(72.0, 72.0), egui::Sense::hover());
            match self.my_avatar(ui.ctx()) {
                Some(t) => super::main_view::paint_round_image(ui.painter(), r, t),
                None => {
                    ui.painter().circle_filled(
                        r.center(),
                        36.0,
                        theme::hash_color(&self.s.nickname),
                    );
                    ui.painter().text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        theme::initials(&self.s.nickname),
                        egui::FontId::proportional(24.0),
                        Color32::WHITE,
                    );
                }
            }
            ui.add_space(10.0);
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(crate::i18n::t("Profile photo"))
                        .strong()
                        .color(TEXT()),
                );
                ui.label(
                    RichText::new(crate::i18n::t(
                        "Shown next to your name and messages on every server.",
                    ))
                    .size(12.0)
                    .color(DIM()),
                );
                ui.horizontal(|ui| {
                    if self.pick_rx.is_some() {
                        ui.spinner();
                    } else if ui.button(crate::i18n::t("Choose photo…")).clicked() {
                        self.do_action(Action::PickImage(s2m_proto::AssetPurpose::Avatar));
                    }
                    if crate::servers::load_avatar().is_some()
                        && ui
                            .button(RichText::new(crate::i18n::t("Remove")).color(RED()))
                            .clicked()
                    {
                        crate::servers::remove_avatar();
                        self.avatar_preview = None;
                        if self.sess.is_some() {
                            self.send(ClientMsg::SetAvatar { data: vec![] });
                        }
                    }
                });
            });
        });
    }

    fn tab_account(&mut self, ui: &mut egui::Ui) {
        let a = self.pal.accent;
        self.profiles_card(ui);
        ui.add_space(10.0);
        theme::card(ui, crate::i18n::t("Photo"), |ui| self.photo_editor(ui));
        ui.add_space(10.0);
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
                    "Your identity tells you apart from everyone else (groups, per-user volumes, friends). It comes from a key that never leaves this PC, so nobody can pretend to be you.",
                ))
                .small()
                .color(DIM()),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let shown = self.s.public_id();
                ui.monospace(&shown);
                if ui.button(crate::i18n::t("Copy")).clicked() {
                    ui.ctx().copy_text(shown);
                }
                if ui
                    .button(RichText::new(crate::i18n::t("Generate new")).color(AMBER()))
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
                    RichText::new(crate::i18n::t("No servers yet. Add one on the home page."))
                        .color(DIM()),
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
                        RichText::new(format!("{}:{} · {}", b.host, b.port, b.nickname))
                            .color(DIM()),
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
        let (game0, pres0) = (self.s.share_game, self.s.show_presence);
        theme::card(ui, crate::i18n::t("Game and friends"), |ui| {
            theme::setting_row(
                ui,
                crate::i18n::t("Show the game I'm playing"),
                crate::i18n::t("\"Playing Valorant\" next to your name, for known games. Only the game's name is sent."),
                |ui| {
                    theme::toggle(ui, &mut self.s.share_game, a);
                },
            );
            theme::setting_row(
                ui,
                crate::i18n::t("Friends can see where I am"),
                crate::i18n::t("Servers tell their visitors' home screens who is online. Turn off to stay out of that list."),
                |ui| {
                    theme::toggle(ui, &mut self.s.show_presence, a);
                },
            );
        });
        if self.s.show_presence != pres0 && self.sess.is_some() {
            let hidden = !self.s.show_presence;
            self.send(ClientMsg::SetPresence { hidden });
        }
        if self.s.share_game != game0 {
            self.game_check_reset();
        }
        ui.add_space(8.0);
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
            theme::setting_row(ui, crate::i18n::t("Theme"), "", |ui| {
                let mut t = self.s.theme_kind();
                let opts = [
                    (ThemeKind::Light, crate::i18n::t("Light")),
                    (ThemeKind::Dark, crate::i18n::t("Dark")),
                    (ThemeKind::Midnight, crate::i18n::t("Midnight")),
                    (ThemeKind::Speak2much, "SPEAK2MUCH"),
                    (ThemeKind::BabyLady, "Baby Lady"),
                ];
                if theme::pills(ui, &mut t, &opts, a) {
                    self.s.set_theme(t);
                }
            });
            theme::setting_row(
                ui,
                crate::i18n::t("Reduce motion"),
                crate::i18n::t("Skip the dive-in animation"),
                |ui| {
                    theme::toggle(ui, &mut self.s.reduce_motion, a);
                },
            );
            theme::setting_row(ui, crate::i18n::t("Interface scale"), "", |ui| {
                // fixed steps: a slider would resize the window under the mouse while dragging
                let mut pick = [0.8f32, 0.9, 1.0, 1.1, 1.25, 1.5]
                    .into_iter()
                    .min_by(|a, b| {
                        (a - self.s.ui_scale)
                            .abs()
                            .total_cmp(&(b - self.s.ui_scale).abs())
                    })
                    .unwrap_or(1.0);
                let before = pick;
                theme::pills(
                    ui,
                    &mut pick,
                    &[
                        (0.8, "80%"),
                        (0.9, "90%"),
                        (1.0, "100%"),
                        (1.1, "110%"),
                        (1.25, "125%"),
                        (1.5, "150%"),
                    ],
                    a,
                );
                if pick != before {
                    self.s.ui_scale = pick;
                }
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
            ui.label(RichText::new(crate::i18n::t("Capture device")).color(DIM()));
            device_combo(ui, "in_dev", &mut self.s.input_device, &ins, &def_in);
            if let Some(e) = self.audio.shared.input_error.lock().clone() {
                ui.label(RichText::new(crate::tr!("Warning: {}", e)).color(AMBER()));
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
                        .color(AMBER()),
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
                        .color(DIM()),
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
                    .color(DIM()),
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
            ui.label(RichText::new(crate::i18n::t("Playback device")).color(DIM()));
            device_combo(ui, "out_dev", &mut self.s.output_device, &outs, &def_out);
            if let Some(e) = self.audio.shared.output_error.lock().clone() {
                ui.label(RichText::new(crate::tr!("Warning: {}", e)).color(AMBER()));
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
                        RED()
                    }))
                    .fill(if lb {
                        RED().linear_multiply(0.6)
                    } else {
                        CARD_HI()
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
                crate::i18n::t("Echo cancellation"),
                crate::i18n::t("For speakers instead of a headset: others won't hear themselves through your mic"),
                |ui| {
                    theme::toggle(ui, &mut self.s.echo_cancel, a);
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
            ui.label(RichText::new(crate::i18n::t("Streams are P2P: the video goes straight from your PC to the viewer, without going through the server. The server only introduces both sides (UDP hole punching).")).color(DIM()));
            ui.label(RichText::new(crate::i18n::t("Each viewer gets their own stream — your upload is multiplied by the number of viewers.")).small().color(FAINT()));
        });
    }

    /// Button that records a key combination for `action` (also used by the walkthrough).
    pub fn hotkey_binder(&mut self, ui: &mut egui::Ui, action: HotkeyAction) {
        let capturing = self.capturing_hotkey == Some(action);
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
            TEXT()
        }))
        .fill(if capturing { ACCENT() } else { CARD_HI() })
        .min_size(egui::vec2(180.0, 30.0));
        if ui.add(b).clicked() {
            if capturing {
                self.hotkeys.cancel_capture();
                self.capturing_hotkey = None;
            } else {
                self.hotkeys.begin_capture();
                self.capturing_hotkey = Some(action);
            }
        }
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
            ui.label(RichText::new(crate::i18n::t("They work in any window (e.g. in game). Mouse side buttons are supported. Esc cancels.")).small().color(DIM()));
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
                    if has
                        && ui
                            .small_button("x")
                            .on_hover_text(crate::i18n::t("Remove"))
                            .clicked()
                    {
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
                        TEXT()
                    }))
                    .fill(if capturing { a } else { CARD_HI() })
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
                    .color(AMBER()),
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
        ui.add_space(10.0);
        theme::card(ui, crate::i18n::t("My own sounds"), |ui| {
            ui.label(
                RichText::new(crate::i18n::t("Pick a WAV file for any event (up to 4 seconds). Reset goes back to the built-in sound."))
                    .size(11.5)
                    .color(DIM()),
            );
            ui.add_space(4.0);
            for (tone, label) in crate::audio::Tone::CUSTOM {
                let key = tone.key();
                let cur = self.s.custom_sounds.get(key).cloned();
                theme::setting_row(
                    ui,
                    crate::i18n::t(label),
                    &cur.as_deref()
                        .map(|p| {
                            std::path::Path::new(p)
                                .file_name()
                                .map(|f| f.to_string_lossy().to_string())
                                .unwrap_or_default()
                        })
                        .unwrap_or_else(|| crate::i18n::t("Built-in").to_string()),
                    |ui| {
                        if cur.is_some() && ui.small_button(crate::i18n::t("Reset")).clicked() {
                            self.s.custom_sounds.remove(key);
                            let _ = self.audio.set_custom_sound(tone, None);
                            self.s.save();
                        }
                        if ui.small_button(crate::i18n::t("Choose…")).clicked() {
                            if let Ok(p) = crate::servers::pick_file() {
                                let p = p.to_string_lossy().to_string();
                                match self.audio.set_custom_sound(tone, Some(&p)) {
                                    Ok(()) => {
                                        self.s.custom_sounds.insert(key.to_string(), p);
                                        self.s.save();
                                        self.audio.play_tone(tone);
                                    }
                                    Err(e) => self.toast(
                                        crate::tr!("That sound can't be used: {}", e),
                                        ToastKind::Warn,
                                    ),
                                }
                            }
                        }
                        if ui.small_button(crate::i18n::t("Test")).clicked() {
                            self.audio.play_tone(tone);
                        }
                    },
                );
            }
        });
    }

    fn tab_overlay(&mut self, ui: &mut egui::Ui) {
        #[cfg(not(target_os = "android"))]
        {
            self.stats_card(ui);
            ui.add_space(14.0);
        }
        let a = self.pal.accent;
        let before = self.s.overlay.clone();
        theme::card(ui, crate::i18n::t("Game overlay"), |ui| {
            theme::setting_row(
                ui,
                crate::i18n::t("Show the overlay"),
                crate::i18n::t("A small list over your game with who is in your room; whoever talks lights up blue"),
                |ui| {
                    theme::toggle(ui, &mut self.s.overlay.enabled, a);
                },
            );
            ui.label(
                RichText::new(crate::i18n::t(
                    "It's a see-through window on top of the game, not a hook into it: safe with anti-cheats. It shows over games in windowed or borderless full screen (not exclusive full screen). The mouse goes through it.",
                ))
                .size(11.5)
                .color(FAINT()),
            );
        });
        ui.add_space(8.0);
        theme::card(ui, crate::i18n::t("Look and place"), |ui| {
            theme::setting_row(ui, crate::i18n::t("Corner of the screen"), "", |ui| {
                ui.horizontal(|ui| {
                    // the row is laid out from the right: list them backwards
                    for (i, t) in [
                        (3u8, "Bottom right"),
                        (2, "Bottom left"),
                        (1, "Top right"),
                        (0, "Top left"),
                    ] {
                        let on = self.s.overlay.corner == i;
                        let txt = RichText::new(crate::i18n::t(t)).color(if on {
                            Color32::WHITE
                        } else {
                            TEXT()
                        });
                        let b = egui::Button::new(txt)
                            .fill(if on { a } else { Color32::TRANSPARENT })
                            .stroke(egui::Stroke::NONE);
                        if ui.add(b).clicked() {
                            self.s.overlay.corner = i;
                        }
                    }
                });
            });
            theme::setting_row(ui, crate::i18n::t("Size"), "", |ui| {
                slider(ui, &mut self.s.overlay.scale, 0.7..=1.8, "");
            });
            theme::setting_row(
                ui,
                crate::i18n::t("Background"),
                crate::i18n::t("How see-through the box is"),
                |ui| {
                    slider(ui, &mut self.s.overlay.opacity, 0.15..=1.0, "");
                },
            );
            theme::setting_row(ui, crate::i18n::t("Distance from the edge"), "", |ui| {
                slider(ui, &mut self.s.overlay.margin, 0.0..=200.0, " px");
            });
            theme::setting_row(
                ui,
                crate::i18n::t("Only over games"),
                crate::i18n::t(
                    "Hidden on the desktop and in other programs; shows when a game is in front",
                ),
                |ui| {
                    theme::toggle(ui, &mut self.s.overlay.only_in_games, a);
                },
            );
            if self.s.overlay.only_in_games {
                let log: Vec<String> = self.overlay_log.iter().cloned().collect();
                ui.label(
                    egui::RichText::new(crate::i18n::t(
                        "Last times it showed or hid (and what was in front):",
                    ))
                    .size(11.5)
                    .color(theme::DIM()),
                );
                if log.is_empty() {
                    ui.label(
                        egui::RichText::new(crate::i18n::t(
                            "nothing yet: play a little, then come back here",
                        ))
                        .size(11.5)
                        .color(theme::DIM()),
                    );
                }
                for l in log {
                    ui.label(egui::RichText::new(l).size(11.5).monospace());
                }
            }
            theme::setting_row(
                ui,
                crate::i18n::t("Only who is talking"),
                crate::i18n::t("Empty when nobody talks"),
                |ui| {
                    theme::toggle(ui, &mut self.s.overlay.only_talking, a);
                },
            );
            theme::setting_row(ui, crate::i18n::t("Show the room's name"), "", |ui| {
                theme::toggle(ui, &mut self.s.overlay.show_room, a);
            });
            theme::setting_row(
                ui,
                crate::i18n::t("Show / hide with a key"),
                crate::i18n::t("Set \"Game overlay — show/hide\" in Hotkeys"),
                |ui| {
                    if ui.button(crate::i18n::t("Hotkeys…")).clicked() {
                        self.options = Some(SettingsTab::Hotkeys);
                    }
                },
            );
        });
        ui.add_space(8.0);
        // preview with made-up people
        theme::card(ui, crate::i18n::t("Preview"), |ui| {
            let mut d = super::overlay::OverlayData {
                room: "Gaming".into(),
                cfg: self.s.overlay.clone(),
                accent: a,
                ..Default::default()
            };
            d.cfg.only_talking = false;
            for (i, (n, muted)) in [("Carla", false), ("Alex", false), ("Bruno", true)]
                .iter()
                .enumerate()
            {
                d.people.push(super::overlay::OvPerson {
                    id: u32::MAX - i as u32,
                    name: n.to_string(),
                    me: i == 0,
                    muted: *muted,
                    initials: theme::initials(n),
                    bg: theme::hash_color(n),
                    ..Default::default()
                });
            }
            let sz = super::overlay::size(&d.cfg, d.people.len());
            let (r, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), sz.y + 30.0),
                egui::Sense::hover(),
            );
            ui.painter()
                .rect_filled(r, Rounding::same(6.0), Color32::from_rgb(58, 66, 48));
            ui.painter().rect_filled(
                egui::Rect::from_min_max(egui::pos2(r.left(), r.bottom() - 30.0), r.max),
                Rounding::same(6.0),
                Color32::from_rgb(42, 46, 34),
            );
            let x = if d.cfg.corner % 2 == 1 {
                r.right() - sz.x - 12.0
            } else {
                r.left() + 12.0
            };
            let y = if d.cfg.corner >= 2 {
                r.bottom() - sz.y - 12.0
            } else {
                r.top() + 12.0
            };
            // "Carla" talks in the preview
            let t = ui.input(|i| i.time);
            let talking = (t * 1.3).sin() > -0.2;
            super::overlay::draw(
                ui,
                &d,
                &self.audio.shared,
                talking,
                egui::Rect::from_min_size(egui::pos2(x, y), sz),
            );
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        });
        if self.s.overlay != before {
            self.s.save();
        }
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
                crate::i18n::t("Always opens minimised (to the tray when the icon is on)"),
                |ui| {
                    theme::toggle(ui, &mut self.s.start_minimized, a);
                },
            );
            theme::setting_row(
                ui,
                crate::i18n::t("Icon next to the clock"),
                crate::i18n::t("The monkey in the tray: blue while you talk, crossed out when muted. Right-click to mute or quit."),
                |ui| {
                    theme::toggle(ui, &mut self.s.tray_icon, a);
                },
            );
            if self.s.tray_icon {
                theme::setting_row(
                    ui,
                    crate::i18n::t("Closing the window keeps it in the tray"),
                    crate::i18n::t(
                        "Voice keeps working; click the tray icon to open the window again",
                    ),
                    |ui| {
                        theme::toggle(ui, &mut self.s.close_to_tray, a);
                    },
                );
            }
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
        ui.add_space(10.0);
        theme::card(ui, crate::i18n::t("Network"), |ui| {
            use crate::os::Firewall;
            let (text, col) = match self.firewall {
                None => (crate::i18n::t("Checking…"), DIM()),
                Some(Firewall::Allowed) => (
                    crate::i18n::t("Allowed — direct lives can reach you"),
                    GREEN(),
                ),
                Some(Firewall::Missing) => (
                    crate::i18n::t("No rule — Windows may block direct lives"),
                    AMBER(),
                ),
                Some(Firewall::Blocked) => (
                    crate::i18n::t("Blocked — direct lives can't reach you"),
                    RED(),
                ),
                Some(Firewall::Unknown) => (crate::i18n::t("Couldn't check"), DIM()),
            };
            theme::setting_row(ui, crate::i18n::t("Windows Firewall"), "", |ui| {
                let bad = matches!(self.firewall, Some(Firewall::Missing | Firewall::Blocked));
                if bad {
                    let b = egui::Button::new(
                        RichText::new(crate::i18n::t("Fix")).color(Color32::WHITE),
                    )
                    .fill(a);
                    if ui
                        .add(b)
                        .on_hover_text(crate::i18n::t(
                            "Windows will ask for administrator permission",
                        ))
                        .clicked()
                    {
                        self.fix_firewall();
                    }
                }
                if ui
                    .add_enabled(
                        self.firewall_rx.is_none(),
                        egui::Button::new(crate::i18n::t("Check again")),
                    )
                    .clicked()
                {
                    self.check_firewall();
                }
            });
            ui.label(RichText::new(text).size(12.0).color(col));
        });
    }

    /// Runs the firewall check in the background (PowerShell takes about a second).
    pub fn check_firewall(&mut self) {
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.firewall = None;
        self.firewall_rx = Some(rx);
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(crate::os::firewall_status());
            ctx.request_repaint();
        });
    }

    fn fix_firewall(&mut self) {
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.firewall = None;
        self.firewall_rx = Some(rx);
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = crate::os::repair_firewall();
            let _ = tx.send(crate::os::firewall_status());
            ctx.request_repaint();
        });
    }

    /// Collects the result of a background firewall check.
    pub fn poll_firewall(&mut self) {
        let Some(rx) = &self.firewall_rx else { return };
        if let Ok(st) = rx.try_recv() {
            self.firewall_rx = None;
            let first = self.firewall.is_none();
            self.firewall = Some(st);
            if first && matches!(st, crate::os::Firewall::Blocked) {
                self.toast(
                    crate::i18n::t(
                        "Windows Firewall is blocking SPEAK2MUCH. Fix it in Options → System.",
                    )
                    .to_string(),
                    ToastKind::Warn,
                );
            }
        }
    }

    fn tab_about(&mut self, ui: &mut egui::Ui) {
        let a = self.pal.accent;
        if self.sess.is_none()
            && ui
                .button(crate::i18n::t("Show the introduction again"))
                .clicked()
        {
            self.options = None;
            self.page = Page::Onboarding(0);
        }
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
            ui.label(
                RichText::new(crate::tr!("Client v{}", env!("CARGO_PKG_VERSION"))).color(DIM()),
            );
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
                .color(FAINT()),
            );
        });
        if check {
            self.do_action(Action::CheckUpdates);
        }
    }
}

pub fn device_combo(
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
            (StreamPrivacy::Private, crate::i18n::t("Private")),
            (StreamPrivacy::Friends, crate::i18n::t("Friends")),
            (StreamPrivacy::Channel, crate::i18n::t("Channel")),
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
    ui.label(RichText::new(crate::i18n::t("Basic settings")).color(DIM()));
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
            .add(egui::Button::new(RichText::new("+").color(GREEN())))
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
            .add(egui::Button::new(RichText::new("−").color(RED())))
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
                .add(egui::Button::new(RichText::new("+").color(GREEN())))
                .clicked()
            {
                st.viewer_limit += 1;
            }
            ui.add(egui::DragValue::new(&mut st.viewer_limit).range(0..=100));
            if ui
                .add(egui::Button::new(RichText::new("−").color(RED())))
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

/// A slider with a visible rail, 200 px wide.
pub fn slider(ui: &mut egui::Ui, v: &mut f32, range: std::ops::RangeInclusive<f32>, suffix: &str) {
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = if suffix.is_empty() { 170.0 } else { 200.0 };
        let vis = ui.visuals_mut();
        vis.widgets.inactive.bg_fill = LINE();
        vis.widgets.hovered.bg_fill = LINE();
        vis.widgets.active.bg_fill = LINE();
        vis.selection.bg_fill = ACCENT();
        let mut sl = egui::Slider::new(v, range).trailing_fill(true);
        sl = if suffix.is_empty() {
            sl.show_value(false)
        } else {
            sl.suffix(suffix).fixed_decimals(0)
        };
        ui.add(sl);
    });
}
