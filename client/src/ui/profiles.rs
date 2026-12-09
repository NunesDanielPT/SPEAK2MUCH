//! Several people on one PC: the profile button, the profile list in Options,
//! "New profile" and "Who's using SPEAK2MUCH?" at start.

use super::app::*;
use super::icons::{self, Icon};
use super::theme::{self, *};
use crate::config::Profiles;
use eframe::egui::{self, vec2, Color32, RichText, Rounding, Sense};

impl App {
    /// The profile button (home screen, top left): who is using the app, and a menu to change.
    pub fn profile_button(&mut self, ui: &mut egui::Ui) {
        let ps = Profiles::load();
        let cur = ps
            .list
            .iter()
            .find(|e| e.id == ps.active)
            .cloned()
            .unwrap_or_default();
        let label = cur.label();
        let mut pick: Option<String> = None;
        let mut new = false;
        ui.menu_button(
            RichText::new(short_name(&label)).size(13.5).strong(),
            |ui| {
                ui.set_min_width(220.0);
                for e in &ps.list {
                    let me = e.id == ps.active;
                    let t = RichText::new(e.label()).size(14.0);
                    let t = if me {
                        t.strong().color(self.pal.accent)
                    } else {
                        t.color(TEXT())
                    };
                    if ui.add(egui::Button::new(t).frame(false)).clicked() {
                        if !me {
                            pick = Some(e.id.clone());
                        }
                        ui.close_menu();
                    }
                }
                ui.separator();
                if ui
                    .add(
                        egui::Button::new(RichText::new(crate::i18n::t("New profile…")).size(14.0))
                            .frame(false),
                    )
                    .clicked()
                {
                    new = true;
                    ui.close_menu();
                }
            },
        )
        .response
        .on_hover_text(crate::i18n::t("Profiles on this PC"));
        if new {
            self.new_profile = Some(String::new());
        }
        if let Some(id) = pick {
            self.switch_profile(&id);
        }
    }

    /// Options → Profile: the profiles on this PC.
    pub fn profiles_card(&mut self, ui: &mut egui::Ui) {
        let accent = self.pal.accent;
        let mut ps = Profiles::load();
        let mut changed = false;
        let mut pick: Option<String> = None;
        let mut remove: Option<String> = None;
        theme::card(ui, crate::i18n::t("Profiles on this PC"), |ui| {
            ui.label(
                RichText::new(crate::i18n::t(
                    "Each profile is like its own PC: its own identity and friend ID, servers, friends, photo and settings. A ban by IP or MAC still holds every profile on this PC.",
                ))
                .size(11.5)
                .color(DIM()),
            );
            ui.add_space(6.0);
            for e in ps.list.clone() {
                let me = e.id == ps.active;
                egui::Frame::none()
                    .fill(if me { ACCENT_BG() } else { CARD_HI() })
                    .rounding(Rounding::same(6.0))
                    .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            icons::icon(ui, Icon::User, 16.0, if me { accent } else { DIM() });
                            ui.label(RichText::new(e.label()).size(14.0).color(TEXT()));
                            if me {
                                ui.label(
                                    RichText::new(crate::i18n::t("in use"))
                                        .size(11.5)
                                        .color(accent),
                                );
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if !me
                                        && !e.id.is_empty()
                                        && ui
                                            .small_button(
                                                RichText::new(crate::i18n::t("Remove"))
                                                    .color(RED()),
                                            )
                                            .clicked()
                                    {
                                        remove = Some(e.id.clone());
                                    }
                                    if !me && ui.small_button(crate::i18n::t("Use")).clicked() {
                                        pick = Some(e.id.clone());
                                    }
                                },
                            );
                        });
                    });
                ui.add_space(3.0);
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button(crate::i18n::t("New profile…")).clicked() {
                    self.new_profile = Some(String::new());
                }
            });
            ui.add_space(4.0);
            theme::setting_row(
                ui,
                crate::i18n::t("Ask who is using SPEAK2MUCH at start"),
                "",
                |ui| {
                    if theme::toggle(ui, &mut ps.ask_on_start, accent).changed() {
                        changed = true;
                    }
                },
            );
        });
        if let Some(id) = remove {
            self.confirm_remove_profile = Some(id);
        }
        if changed {
            ps.save();
        }
        if let Some(id) = pick {
            self.switch_profile(&id);
        }
    }

    /// The small windows: new profile, remove profile, who's using the app.
    pub fn profile_dialogs(&mut self, ctx: &egui::Context) {
        let accent = self.pal.accent;
        if let Some(mut name) = self.new_profile.clone() {
            let mut done: Option<bool> = None;
            small_window(ctx, "new_profile", crate::i18n::t("New profile"), |ui| {
                ui.label(
                    RichText::new(crate::i18n::t(
                        "A fresh start, like a new PC: new identity, no servers or friends yet.",
                    ))
                    .size(12.5)
                    .color(DIM()),
                );
                ui.add_space(6.0);
                let r = ui.add(
                    egui::TextEdit::singleline(&mut name)
                        .hint_text(crate::i18n::t("Name, e.g. Ana"))
                        .char_limit(32)
                        .desired_width(f32::INFINITY),
                );
                r.request_focus();
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let ok = !name.trim().is_empty();
                    if ui
                        .add_enabled(
                            ok,
                            egui::Button::new(
                                RichText::new(crate::i18n::t("Create and use"))
                                    .color(Color32::WHITE),
                            )
                            .fill(accent),
                        )
                        .clicked()
                        || (ok && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    {
                        done = Some(true);
                    }
                    if ui.button(crate::i18n::t("Cancel")).clicked() {
                        done = Some(false);
                    }
                });
            });
            match done {
                Some(true) => {
                    self.new_profile = None;
                    let mut ps = Profiles::load();
                    let id = ps.add(&name);
                    ps.save();
                    self.switch_profile(&id);
                    // the new profile starts with the name it was given
                    self.s.nickname = name.trim().to_string();
                }
                Some(false) => self.new_profile = None,
                None => self.new_profile = Some(name),
            }
        }
        if let Some(id) = self.confirm_remove_profile.clone() {
            let mut done: Option<bool> = None;
            let label = Profiles::load()
                .list
                .iter()
                .find(|e| e.id == id)
                .map(|e| e.label())
                .unwrap_or_default();
            small_window(
                ctx,
                "remove_profile",
                crate::i18n::t("Remove profile"),
                |ui| {
                    ui.label(RichText::new(crate::tr!("Remove {} from this PC? Its settings, servers and friends list are deleted.", label)).color(TEXT()));
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(crate::i18n::t("Remove")).color(Color32::WHITE),
                                )
                                .fill(RED()),
                            )
                            .clicked()
                        {
                            done = Some(true);
                        }
                        if ui.button(crate::i18n::t("Cancel")).clicked() {
                            done = Some(false);
                        }
                    });
                },
            );
            match done {
                Some(true) => {
                    self.confirm_remove_profile = None;
                    let mut ps = Profiles::load();
                    ps.list.retain(|e| e.id != id);
                    ps.save();
                    if !id.is_empty() && !id.contains(['/', '\\', '.']) {
                        let _ = std::fs::remove_dir_all(
                            crate::config::config_dir().join("profiles").join(&id),
                        );
                    }
                }
                Some(false) => self.confirm_remove_profile = None,
                None => {}
            }
        }
        if self.ask_profile {
            let ps = Profiles::load();
            let mut pick: Option<String> = None;
            small_window(
                ctx,
                "who",
                crate::i18n::t("Who's using SPEAK2MUCH?"),
                |ui| {
                    for e in &ps.list {
                        let (r, resp) = ui
                            .allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
                        ui.painter().rect_filled(
                            r,
                            Rounding::same(8.0),
                            if resp.hovered() { CARD_HI() } else { CARD() },
                        );
                        icons::paint(
                            ui.painter(),
                            egui::Rect::from_center_size(
                                r.left_center() + vec2(22.0, 0.0),
                                vec2(18.0, 18.0),
                            ),
                            Icon::User,
                            accent,
                        );
                        ui.painter().text(
                            r.left_center() + vec2(44.0, 0.0),
                            egui::Align2::LEFT_CENTER,
                            e.label(),
                            egui::FontId::proportional(16.0),
                            TEXT(),
                        );
                        if resp.clicked() {
                            pick = Some(e.id.clone());
                        }
                        ui.add_space(4.0);
                    }
                    if ui.button(crate::i18n::t("New profile…")).clicked() {
                        self.new_profile = Some(String::new());
                        pick = Some(ps.active.clone());
                    }
                },
            );
            if let Some(id) = pick {
                self.ask_profile = false;
                self.switch_profile(&id);
            }
        }
    }
}

fn short_name(s: &str) -> String {
    if s.chars().count() > 16 {
        format!("{}…", s.chars().take(15).collect::<String>())
    } else {
        s.to_string()
    }
}

fn small_window(ctx: &egui::Context, id: &str, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Area::new(egui::Id::new((id, "dim")))
        .order(egui::Order::Middle)
        .fixed_pos(ctx.screen_rect().min)
        .show(ctx, |ui| {
            let r = ctx.screen_rect();
            ui.allocate_rect(r, Sense::click());
            ui.painter()
                .rect_filled(r, Rounding::ZERO, Color32::from_black_alpha(140));
        });
    let w = (ctx.screen_rect().width() - 24.0).min(380.0);
    egui::Area::new(egui::Id::new(id))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(PANEL_SOLID())
                .stroke(egui::Stroke::new(1.0_f32, LINE()))
                .rounding(Rounding::same(10.0))
                .shadow(theme::card_shadow())
                .inner_margin(egui::Margin::same(18.0))
                .show(ui, |ui| {
                    ui.set_width(w);
                    ui.label(RichText::new(title).size(18.0).strong().color(TEXT()));
                    ui.add_space(8.0);
                    add(ui);
                });
        });
}
