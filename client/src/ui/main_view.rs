//! Inside a server: room column on the left (header, room tree with spacers,
//! voice panel at the bottom) and, on the right, the live stage on top with a
//! drag bar, and the chat as message bubbles below.
#![allow(deprecated)]

use super::app::*;
use super::icons::{self, Icon};
use super::theme::{self, *};
use eframe::egui::{
    self, pos2, vec2, Align, Color32, Layout, Rect, RichText, Rounding, Sense, Stroke,
};
use s2m_proto::*;
use std::sync::atomic::Ordering;

const ROW: f32 = 26.0;
const INDENT: f32 = 16.0;
const TRANSITION: f32 = 0.4;

impl App {
    pub fn draw(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        if self.fullscreen && self.stage.is_some() && self.sess.is_some() {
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
        match self.page {
            Page::Onboarding(step) => self.onboarding(ctx, step, acts),
            Page::Server if self.sess.is_some() => self.server_view(ctx, acts),
            _ => self.home(ctx, acts),
        }
        self.transition_overlay(ctx);
        self.options_window(ctx);
        self.overlays(ctx, acts);
    }

    fn overlays(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        self.dialogs(ctx, acts);
        self.details_window(ctx);
        self.draw_toasts(ctx);
    }

    /// The clicked server row grows until it fills the window, then fades out.
    fn transition_overlay(&mut self, ctx: &egui::Context) {
        let Some(tr) = &self.transition else { return };
        let t = tr.start.elapsed().as_secs_f32();
        let grow = (t / TRANSITION).min(1.0);
        let connected = self.page == Page::Server;
        // connection failed or is taking long: drop the overlay
        if (grow >= 1.0 && self.connecting.is_none() && !connected) || t > 8.0 {
            self.transition = None;
            return;
        }
        let fade = if connected && grow >= 1.0 {
            let since = t - TRANSITION;
            1.0 - (since / 0.25).clamp(0.0, 1.0)
        } else {
            1.0
        };
        if fade <= 0.0 {
            self.transition = None;
            return;
        }
        let e = 1.0 - (1.0 - grow).powi(3);
        let screen = ctx.screen_rect();
        let lerp = |a: f32, b: f32| a + (b - a) * e;
        let r = Rect::from_min_max(
            pos2(lerp(tr.from.min.x, screen.min.x), lerp(tr.from.min.y, screen.min.y)),
            pos2(lerp(tr.from.max.x, screen.max.x), lerp(tr.from.max.y, screen.max.y)),
        );
        let entry = self.dir.get(&tr.key);
        let banner = entry.and_then(|e| e.banner.as_ref()).map(|b| b.frame(ctx.input(|i| i.time)).id());
        let name = entry
            .and_then(|e| e.info.as_ref())
            .map(|i| i.name.clone())
            .unwrap_or_default();
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("dive")));
        let alpha = |c: Color32| c.linear_multiply(fade);
        p.rect_filled(r, Rounding::same(6.0 * (1.0 - e)), alpha(PANEL()));
        if let Some(tex) = banner {
            p.image(tex, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), alpha(Color32::from_white_alpha(90)));
        }
        p.text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            &name,
            egui::FontId::proportional(14.0 + 14.0 * e),
            alpha(TEXT()),
        );
        if grow >= 1.0 && !connected {
            p.text(
                r.center() + vec2(0.0, 30.0),
                egui::Align2::CENTER_CENTER,
                crate::i18n::t("Connecting…"),
                egui::FontId::proportional(13.0),
                alpha(DIM()),
            );
        }
        ctx.request_repaint();
    }

    // ================================================================ server view
    fn server_view(&mut self, ctx: &egui::Context, acts: &mut Vec<Action>) {
        let w = ctx.screen_rect().width();
        egui::SidePanel::left("rooms")
            .resizable(true)
            .default_width(280.0)
            .width_range(220.0..=(w * 0.45).max(240.0))
            .frame(egui::Frame::none().fill(PANEL()).stroke(Stroke::new(1.0_f32, LINE())))
            .show(ctx, |ui| {
                egui::TopBottomPanel::top("srv_head")
                    .frame(egui::Frame::none().inner_margin(egui::Margin::same(12.0)).stroke(Stroke::new(1.0_f32, LINE())))
                    .show_inside(ui, |ui| self.server_header(ui, acts));
                egui::TopBottomPanel::bottom("voice")
                    .frame(egui::Frame::none().fill(CARD()).inner_margin(egui::Margin::same(10.0)).stroke(Stroke::new(1.0_f32, LINE())))
                    .show_inside(ui, |ui| self.voice_panel(ui, acts));
                egui::CentralPanel::default()
                    .frame(egui::Frame::none().inner_margin(egui::Margin::symmetric(6.0, 8.0)))
                    .show_inside(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.tree(ui, acts));
                    });
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG()))
            .show(ctx, |ui| {
                self.room_bar(ui, acts);
                let watching = self.sess.as_ref().map(|s| !s.watching.is_empty()).unwrap_or(false);
                if watching {
                    let max = (ui.available_height() - 250.0).max(140.0);
                    self.live_max = max;
                    self.live_h = self.live_h.clamp(120.0, max);
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), self.live_h), Sense::hover());
                    let mut c = ui.child_ui(r.shrink2(vec2(10.0, 6.0)), Layout::top_down(Align::Min), None);
                    self.stage_view(&mut c, acts, false);
                    // drag bar
                    let (bar, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::drag());
                    let col = if resp.hovered() || resp.dragged() { ACCENT() } else { LINE() };
                    ui.painter().rect_filled(Rect::from_center_size(bar.center(), vec2(44.0, 3.0)), Rounding::same(2.0), col);
                    ui.painter().hline(bar.x_range(), bar.center().y, Stroke::new(1.0_f32, LINE()));
                    if resp.hovered() || resp.dragged() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
                    }
                    if resp.dragged() {
                        self.live_h = (self.live_h + resp.drag_delta().y).clamp(120.0, max);
                    }
                }
                let r = ui.available_rect_before_wrap().shrink2(vec2(12.0, 8.0));
                let mut c = ui.child_ui(r, Layout::top_down(Align::Min), None);
                self.chat_view(&mut c, acts);
            });
    }

    fn server_header(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let Some(s) = &self.sess else { return };
        let entry = self.dir.get(&s.key);
        let logo = entry.and_then(|e| e.logo.as_ref()).map(|t| t.id()).or(self.server_logo.as_ref().map(|t| t.id()));
        let name = s.server_name.clone();
        let online = s.clients.len();
        let max = s.info.max;
        let ping = s.ping;
        ui.horizontal(|ui| {
            if theme::back_button(ui, crate::i18n::t("Back to your servers (disconnect)")).clicked()
            {
                acts.push(Action::Disconnect);
            }
            if let Some(id) = logo {
                ui.add(egui::Image::new((id, vec2(36.0, 36.0))).rounding(Rounding::same(4.0)));
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(RichText::new(short(&name, 26)).size(15.0).strong().color(TEXT()));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 3.5, GREEN());
                    ui.label(RichText::new(crate::tr!("{}/{} online", online, max)).size(11.5).color(DIM()));
                    let col = if ping < 60 { GREEN() } else if ping < 150 { AMBER() } else { RED() };
                    ui.label(RichText::new(format!("· {ping} ms")).size(11.5).color(col));
                });
            });
        });
    }

    fn voice_panel(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let accent = self.pal.accent;
        let Some(s) = &self.sess else { return };
        let me = s.me().cloned();
        let room = s.channels.get(&s.my_channel()).map(|c| c.name.clone()).unwrap_or_default();
        let talking = self.audio.shared.self_talking.load(Ordering::Relaxed) && !self.mic_muted;
        let streaming = s.my_stream.is_some();
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 3.5, GREEN());
            ui.label(RichText::new(crate::i18n::t("Connected to voice")).size(12.0).strong().color(GREEN()));
        });
        ui.label(RichText::new(short(&room, 30)).size(11.5).color(DIM()));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if let Some(m) = &me {
                theme::avatar(ui, &m.nickname, &m.identity, 30.0, talking, accent);
                ui.label(RichText::new(short(&m.nickname, 14)).size(13.0).color(TEXT()));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if theme::icon_button(ui, Icon::Disconnect, false, true, RED(), crate::i18n::t("Disconnect")).clicked() {
                    acts.push(Action::Disconnect);
                }
                if theme::icon_button(ui, Icon::Gear, false, false, accent, crate::i18n::t("Options")).clicked() {
                    self.open_options(SettingsTab::Grid);
                }
                let spk = self.speaker_muted;
                if theme::icon_button(ui, if spk { Icon::SpeakerOff } else { Icon::Speaker }, spk, spk, RED(), crate::i18n::t("Speakers (mute/unmute)")).clicked() {
                    acts.push(Action::ToggleSpeaker);
                }
                let mic = self.mic_muted;
                if theme::icon_button(ui, if mic { Icon::MicOff } else { Icon::Mic }, mic, mic, RED(), crate::i18n::t("Microphone (mute/unmute)")).clicked() {
                    acts.push(Action::ToggleMic);
                }
            });
        });
        ui.add_space(6.0);
        let label = if streaming { crate::i18n::t("Stop sharing") } else { crate::i18n::t("Share screen") };
        let b = egui::Button::new(RichText::new(label).color(if streaming { Color32::WHITE } else { TEXT() }))
            .fill(if streaming { RED() } else { CARD_HI() })
            .min_size(vec2(ui.available_width(), 28.0));
        if ui.add(b).clicked() {
            acts.push(if streaming { Action::StopStream } else { Action::OpenPicker });
        }
    }

    /// Strip on top of the right side: current room and quick actions.
    fn room_bar(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let accent = self.pal.accent;
        let Some(s) = &self.sess else { return };
        let room = s.channels.get(&s.my_channel()).cloned();
        let in_room = s.clients.values().filter(|c| c.channel_id == s.my_channel()).count();
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
        ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0_f32, LINE()));
        let mut c = ui.child_ui(r.shrink2(vec2(14.0, 8.0)), Layout::left_to_right(Align::Center), None);
        icons::icon(&mut c, Icon::Channel, 16.0, DIM());
        if let Some(room) = &room {
            c.label(RichText::new(&room.name).size(15.0).strong().color(TEXT()));
            if !room.topic.is_empty() {
                c.label(RichText::new(format!("·  {}", short(&room.topic, 60))).size(12.5).color(DIM()));
            }
        }
        c.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if self.update.is_some() {
                let b = egui::Button::new(RichText::new(crate::i18n::t("Update available")).size(12.0).color(Color32::WHITE)).fill(accent);
                if ui.add(b).clicked() {
                    acts.push(Action::InstallUpdate);
                }
            }
            egui::Frame::none().fill(GREEN().linear_multiply(0.12)).rounding(Rounding::same(3.0)).inner_margin(egui::Margin::symmetric(8.0, 2.0)).show(ui, |ui| {
                ui.label(RichText::new(crate::tr!("{} in voice", in_room)).size(11.5).color(GREEN()));
            });
        });
    }

    // ================================================================ server tree
    fn tree(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let Some(s) = &self.sess else { return };
        ui.spacing_mut().item_spacing.y = 1.0;
        let mut roots: Vec<(i32, String, u32)> = s
            .channels
            .values()
            .filter(|c| c.parent.is_none())
            .map(|c| (c.order, c.name.clone(), c.id))
            .collect();
        roots.sort();
        for (_, _, id) in roots {
            self.channel_node(ui, id, 0, acts);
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

        if let Some((kind, text)) = spacer_kind(&ch.name) {
            spacer_row(ui, kind, text);
            for (_, _, k) in kids {
                self.channel_node(ui, k, depth, acts);
            }
            return;
        }
        let sel = self.selected == Sel::Channel(id);
        let (rect, resp) = row(ui, sel);
        let p = ui.painter();
        let full = ch.max_clients > 0 && users.len() as u32 >= ch.max_clients;
        let col = if here {
            accent
        } else if full {
            RED()
        } else {
            DIM()
        };
        icons::paint(p, icon_rect(rect, depth), Icon::Channel, col);
        p.text(
            text_pos(rect, depth),
            egui::Align2::LEFT_CENTER,
            &ch.name,
            egui::FontId::proportional(14.0),
            if here { TEXT() } else { DIM() },
        );
        let mut rx = rect.right() - 8.0;
        if ch.has_password {
            icons::paint(
                p,
                Rect::from_center_size(pos2(rx - 7.0, rect.center().y), vec2(13.0, 13.0)),
                Icon::Lock,
                AMBER(),
            );
            rx -= 20.0;
        }
        if ch.max_clients > 0 {
            p.text(
                pos2(rx, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                format!("{}/{}", users.len(), ch.max_clients),
                egui::FontId::proportional(11.0),
                FAINT(),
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
                    .button(RichText::new(crate::i18n::t("Delete channel")).color(RED()))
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
            icons::paint(p, ir, Icon::SpeakerOff, RED());
        } else if u.input_muted {
            icons::paint(p, ir, Icon::MicOff, RED());
        } else if u.away {
            icons::paint(p, ir, Icon::Away, AMBER());
        } else if talking {
            let t = ui.input(|i| i.time) as f32;
            let pulse = (t * 7.0).sin() * 0.5 + 0.5;
            p.circle_filled(ir.center(), 7.5 + pulse * 1.5, GREEN().linear_multiply(0.25));
            p.circle_filled(ir.center(), 5.5, GREEN());
            ui.ctx().request_repaint();
        } else {
            p.circle_filled(ir.center(), 5.0, FAINT());
        }
        let mut name = u.nickname.clone();
        if u.away && !u.away_message.is_empty() {
            name = format!("{name}  [{}]", u.away_message);
        }
        let name_col = if u.away {
            FAINT()
        } else {
            TEXT()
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
                AMBER(),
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
            let lw = p.layout_no_wrap(label.to_string(), egui::FontId::proportional(10.5), Color32::WHITE).size().x;
            let r = Rect::from_min_size(pos2(bx, rect.center().y - 8.0), vec2(lw + 14.0, 16.0));
            p.rect_filled(r, Rounding::same(4.0), if watching { accent } else { RED() });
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
        let nick = u.nickname.clone();
        resp.context_menu(|ui| {
            ui.set_min_width(220.0);
            menu_title(ui, &nick);
            if me {
                ui.label(RichText::new(crate::i18n::t("This is you")).size(12.0).color(DIM()));
                return;
            }
            if menu_item(ui, Icon::Chat, crate::i18n::t("Message"), TEXT()) {
                acts.push(Action::OpenPrivate(uid));
                ui.close_menu();
            }
            if menu_item(ui, Icon::Bell, crate::i18n::t("Nudge…"), TEXT()) {
                acts.push(Action::Poke(uid));
                ui.close_menu();
            }
            if has_stream {
                let label = if watching { crate::i18n::t("Stop watching") } else { crate::i18n::t("Watch live") };
                if menu_item(ui, Icon::Live, label, TEXT()) {
                    acts.push(if watching { Action::Unwatch(uid) } else { Action::Watch(uid) });
                    ui.close_menu();
                }
            }
            ui.separator();
            let mut v = self.s.user_volumes.get(&ident).copied().unwrap_or(1.0);
            let silenced = v <= 0.0;
            let label = if silenced { crate::i18n::t("Hear again") } else { crate::i18n::t("Silence for me") };
            if menu_item(ui, if silenced { Icon::Speaker } else { Icon::SpeakerOff }, label, TEXT()) {
                self.s.user_volumes.insert(ident.clone(), if silenced { 1.0 } else { 0.0 });
                ui.close_menu();
            }
            ui.label(RichText::new(crate::i18n::t("Their volume (only for you)")).size(11.5).color(DIM()));
            if ui
                .add(egui::Slider::new(&mut v, 0.0..=2.0).custom_formatter(|x, _| format!("{:.0}%", x * 100.0)))
                .changed()
            {
                self.s.user_volumes.insert(ident.clone(), v);
            }
            if menu_item(ui, Icon::Copy, crate::i18n::t("Copy name"), TEXT()) {
                ui.ctx().copy_text(nick.clone());
                ui.close_menu();
            }
            if is_admin {
                ui.separator();
                ui.label(RichText::new(crate::i18n::t("MODERATION")).size(10.5).color(FAINT()));
                if menu_item(ui, Icon::Move, crate::i18n::t("Bring to my room"), TEXT()) {
                    acts.push(Action::MoveHere(uid));
                    ui.close_menu();
                }
                // device, IP and network data: admins only (never moderators or below)
                if menu_item(ui, Icon::Info, crate::i18n::t("Player details"), TEXT()) {
                    acts.push(Action::Inspect(uid));
                    ui.close_menu();
                }
                if menu_item(ui, Icon::Disconnect, crate::i18n::t("Remove from server"), RED()) {
                    acts.push(Action::Kick(uid));
                    ui.close_menu();
                }
            }
        });
    }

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
        let relay = view.as_ref().map(|v| v.relay.load(Ordering::Relaxed)).unwrap_or(false);

        if !fullscreen {
            ui.horizontal(|ui| {
                icons::icon(ui, Icon::Live, 18.0, RED());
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
                    let max = self.live_max;
                    if ui.add(egui::Button::new(RichText::new("+").size(15.0)).frame(false)).on_hover_text(crate::i18n::t("Larger")).clicked() {
                        self.live_h = (self.live_h + 120.0).min(max);
                    }
                    if ui.add(egui::Button::new(RichText::new("-").size(15.0)).frame(false)).on_hover_text(crate::i18n::t("Smaller")).clicked() {
                        self.live_h = (self.live_h - 120.0).max(120.0);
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
                DIM(),
            );
        }
        if !fullscreen {
            let f = Rect::from_min_max(pos2(full.min.x, vid.max.y + 4.0), full.max);
            let mut c = ui.child_ui(f, Layout::left_to_right(Align::Center), None);
            c.label(
                RichText::new(if relay {
                    crate::tr!("{}×{} · {} fps · {} kbps · through the server", info.width, info.height, info.fps, kbps)
                } else {
                    crate::tr!("{}×{} · {} fps · {} kbps · direct P2P", info.width, info.height, info.fps, kbps)
                })
                .small()
                .color(DIM()),
            );
            if info.has_audio {
                c.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut g = *self.audio.shared.stream_gain.read();
                    ui.add(egui::Slider::new(&mut g, 0.0..=1.5).show_value(false));
                    ui.label(RichText::new(crate::i18n::t("Volume")).small().color(DIM()));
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
    /// WhatsApp-like chat: tabs (room, server, private), bubbles, input at the bottom.
    fn chat_view(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Action>) {
        let accent = self.pal.accent;
        let Some(s) = &self.sess else { return };
        let my_id = s.my_id;
        let names: Vec<(ChatKey, String, u32)> = s
            .chat_order
            .iter()
            .map(|k| {
                let n = match k {
                    ChatKey::Server => crate::i18n::t("Server").to_string(),
                    ChatKey::Channel => s
                        .channels
                        .get(&s.my_channel())
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| crate::i18n::t("Room").into()),
                    ChatKey::Private(id) => s.name_of(*id),
                };
                (*k, n, s.unread.get(k).copied().unwrap_or(0))
            })
            .collect();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (k, n, unread) in &names {
                let sel = *k == self.active_chat;
                let ic = match k {
                    ChatKey::Server => Icon::Server,
                    ChatKey::Channel => Icon::Channel,
                    ChatKey::Private(_) => Icon::User,
                };
                let (resp, close) = tab(ui, ic, n, *unread, sel, accent, matches!(k, ChatKey::Private(_)));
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
        let input_h = 40.0;
        let log_h = (ui.available_height() - input_h - 14.0).max(60.0);
        ui.add_space(4.0);
        let width = ui.available_width();
        egui::ScrollArea::vertical()
            .id_source(("chatlog", self.active_chat))
            .max_height(log_h)
            .min_scrolled_height(log_h)
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(width - 8.0);
                ui.spacing_mut().item_spacing.y = 4.0;
                let Some(lines) = lines else {
                    ui.add_space(log_h * 0.35);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(crate::i18n::t("No messages yet. Say hi!")).color(FAINT()));
                    });
                    return;
                };
                let max_w = (width * 0.7).clamp(200.0, 560.0);
                let mut prev: Option<u32> = None;
                for l in lines {
                    if l.system {
                        let g = ui.painter().layout_no_wrap(l.text.clone(), egui::FontId::proportional(font - 2.0), DIM());
                        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y + 8.0), Sense::hover());
                        let pill = Rect::from_center_size(r.center(), g.size() + vec2(20.0, 6.0));
                        ui.painter().rect_filled(pill, Rounding::same(4.0), CARD());
                        ui.painter().galley(pill.center() - g.size() / 2.0, g, DIM());
                        prev = None;
                        continue;
                    }
                    let mine = l.from_id == my_id;
                    let first = prev != Some(l.from_id);
                    prev = Some(l.from_id);
                    if first {
                        ui.add_space(4.0);
                    }
                    let layout = if mine { Layout::right_to_left(Align::Min) } else { Layout::left_to_right(Align::Min) };
                    ui.with_layout(layout, |ui| {
                        egui::Frame::none()
                            .fill(if mine { ME_BUBBLE() } else { CARD() })
                            .stroke(Stroke::new(1.0_f32, if mine { Color32::TRANSPARENT } else { LINE() }))
                            .rounding(Rounding {
                                nw: if !mine && first { 2.0 } else { 8.0 },
                                ne: if mine && first { 2.0 } else { 8.0 },
                                sw: 8.0,
                                se: 8.0,
                            })
                            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                            .show(ui, |ui| {
                                // shrink the bubble to its content
                                let fid = egui::FontId::proportional(font);
                                let tw = ui.painter().layout(l.text.clone(), fid, TEXT(), max_w).size().x;
                                let nw = if first && !mine {
                                    ui.painter().layout_no_wrap(l.from.clone(), egui::FontId::proportional(font - 1.5), TEXT()).size().x
                                } else {
                                    0.0
                                };
                                let bw = tw.max(nw).max(if ts { 34.0 } else { 0.0 }).min(max_w) + 1.0;
                                ui.set_width(bw);
                                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    if first && !mine {
                                        ui.label(RichText::new(&l.from).size(font - 1.5).strong().color(theme::hash_color(&l.from)));
                                    }
                                    ui.add(egui::Label::new(RichText::new(&l.text).size(font).color(TEXT())).wrap());
                                    if ts {
                                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                            ui.label(RichText::new(&l.time).size(10.5).color(FAINT()));
                                        });
                                    }
                                });
                            });
                    });
                }
            });
        ui.add_space(6.0);
        let hint = match self.active_chat {
            ChatKey::Channel => crate::i18n::t("Message the room…"),
            ChatKey::Server => crate::i18n::t("Message the whole server…"),
            ChatKey::Private(_) => crate::i18n::t("Private message…"),
        };
        let r = ui.add(
            egui::TextEdit::singleline(&mut self.chat_input)
                .hint_text(hint)
                .desired_width(f32::INFINITY)
                .margin(vec2(10.0, 9.0)),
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
                            ToastKind::Ok => GREEN(),
                            ToastKind::Warn => AMBER(),
                            ToastKind::Poke => CYAN(),
                        };
                        egui::Frame::none()
                            .fill(CARD_HI())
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
    let w = ui.available_width().max(200.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, ROW), Sense::click());
    if selected {
        ui.painter()
            .rect_filled(rect, Rounding::same(3.0), ACCENT_BG());
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, Rounding::same(4.0), CARD());
    }
    (rect, resp)
}

/// `[cspacer]TEXT` (centre), `[lspacer]` (left), `[rspacer]` (right), `[*spacer]-` (repeat).
fn spacer_row(ui: &mut egui::Ui, kind: char, text: &str) {
    let w = ui.available_width().max(200.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
    let p = ui.painter();
    let font = egui::FontId::proportional(11.0);
    let y = rect.center().y;
    match kind {
        '*' => {
            if !text.is_empty() {
                let unit = p.layout_no_wrap(text.to_string(), font.clone(), FAINT()).size().x.max(4.0);
                let n = ((rect.width() - 16.0) / unit) as usize;
                p.text(pos2(rect.left() + 8.0, y), egui::Align2::LEFT_CENTER, text.repeat(n.min(400)), font, FAINT());
            }
        }
        _ => {
            let (anchor, x) = match kind {
                'l' => (egui::Align2::LEFT_CENTER, rect.left() + 8.0),
                'r' => (egui::Align2::RIGHT_CENTER, rect.right() - 8.0),
                _ => (egui::Align2::CENTER_CENTER, rect.center().x),
            };
            let tr = p.text(pos2(x, y), anchor, text, font, FAINT());
            if kind == 'c' && !text.is_empty() {
                let s = Stroke::new(1.0_f32, LINE());
                p.hline((rect.left() + 8.0)..=(tr.left() - 8.0), y, s);
                p.hline((tr.right() + 8.0)..=(rect.right() - 8.0), y, s);
            }
        }
    }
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
        .layout_no_wrap(label.to_string(), font.clone(), TEXT())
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
            BG()
        } else if resp.hovered() {
            CARD_HI()
        } else {
            CARD()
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
        if sel { accent } else { DIM() },
    );
    p.text(
        pos2(rect.left() + 26.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font,
        if sel { TEXT() } else { DIM() },
    );
    let mut x = rect.left() + 30.0 + tw;
    if unread > 0 {
        let b = Rect::from_min_size(pos2(x, rect.center().y - 8.0), vec2(20.0, 16.0));
        p.rect_filled(b, Rounding::same(8.0), RED());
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
        icons::paint(p, cr, Icon::Close, if hover { RED() } else { FAINT() });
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

fn menu_title(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(short(text, 28)).size(13.0).strong().color(TEXT()));
    ui.add_space(2.0);
}

/// One row of a right-click menu: icon + label, full width, highlighted on hover.
fn menu_item(ui: &mut egui::Ui, ic: Icon, label: &str, col: Color32) -> bool {
    let w = ui.available_width().max(200.0);
    let (r, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, Rounding::same(3.0), ACCENT_BG());
    }
    icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), vec2(14.0, 14.0)), ic, if col == TEXT() { DIM() } else { col });
    ui.painter().text(pos2(r.left() + 30.0, r.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(13.0), col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
