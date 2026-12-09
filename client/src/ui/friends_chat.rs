//! Talking to friends without being on the same server, and chat pop-ups.
//!
//! A friend message goes through a server the friend is on: the one I'm in if
//! they're there, otherwise a light "messenger" link to one of my servers where
//! the presence list shows them. Nothing is stored on any server.

use super::app::*;
use super::icons::{self, Icon};
use super::main_view::short;
use super::theme::*;
use crate::config::Bookmark;
use crate::net::{self, NetEvent};
use crossbeam_channel::{unbounded, Receiver};
use eframe::egui::{self, pos2, vec2, Color32, Rect, RichText, Rounding, Sense, Stroke};
use s2m_proto::*;
use std::time::{Duration, Instant};

/// One line of a friend conversation.
#[derive(Clone, Debug)]
pub struct DmLine {
    pub mine: bool,
    pub text: String,
    pub poke: bool,
    /// unix seconds
    pub ts: u64,
    /// couldn't be delivered (friend not reachable)
    pub failed: bool,
}

/// A light link to one of my servers, only for friend traffic.
pub struct FriendLink {
    conn: net::Connection,
    rx: Receiver<NetEvent>,
    ready: bool,
    queue: Vec<ClientMsg>,
    last_used: Instant,
}

/// A chat pop-up: a friend (by friend ID) or someone in the server I'm in.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Popup {
    Friend(String),
    Server(u32),
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl App {
    /// Which of my servers shows this friend online (from the public presence lists).
    pub fn friend_server(&self, code: &str) -> Option<Bookmark> {
        self.s
            .bookmarks
            .iter()
            .find(|b| {
                self.dir
                    .entries
                    .get(&crate::servers::key_of(b))
                    .and_then(|e| e.info.as_ref())
                    .map(|i| i.people.iter().any(|p| friend_code(&p.id) == code))
                    .unwrap_or(false)
            })
            .cloned()
    }

    /// Is this friend on the server I'm connected to?
    fn friend_here(&self, code: &str) -> bool {
        self.sess
            .as_ref()
            .map(|s| {
                s.clients
                    .values()
                    .any(|c| c.id != s.my_id && friend_code(&c.identity) == code)
            })
            .unwrap_or(false)
    }

    /// Send something to a friend through whichever server reaches them.
    /// Returns false when they can't be reached right now.
    pub fn send_to_friend(&mut self, code: &str, msg: ClientMsg) -> bool {
        if self.friend_here(code) {
            self.send(msg);
            return true;
        }
        // answer the way their last message came in (they may only have a light link there)
        match self.dm_route.get(code).cloned() {
            Some(None) if self.sess.is_some() => {
                self.send(msg);
                return true;
            }
            Some(Some(key)) => {
                if let Some(l) = self.links.get_mut(&key) {
                    l.last_used = Instant::now();
                    if l.ready {
                        l.conn.send(msg);
                    } else {
                        l.queue.push(msg);
                    }
                    return true;
                }
            }
            _ => {}
        }
        let Some(bm) = self.friend_server(code) else {
            return false;
        };
        let key = crate::servers::key_of(&bm);
        if !self.links.contains_key(&key) {
            let (tx, rx) = unbounded();
            let hello = ClientMsg::Messenger {
                version: PROTOCOL_VERSION,
                identity: self.s.identity.clone(),
                nickname: self.s.nickname.clone(),
                server_password: bm.server_password.clone(),
            };
            let conn = net::connect(
                bm.host.trim().to_string(),
                bm.port,
                Some(bm.backup.clone()).filter(|b| !b.trim().is_empty()),
                hello,
                tx,
                self.wake(),
            );
            self.links.insert(
                key.clone(),
                FriendLink {
                    conn,
                    rx,
                    ready: false,
                    queue: vec![],
                    last_used: Instant::now(),
                },
            );
        }
        let l = self.links.get_mut(&key).unwrap();
        l.last_used = Instant::now();
        if l.ready {
            l.conn.send(msg);
        } else {
            l.queue.push(msg);
        }
        true
    }

    /// Write to a friend (or poke them); the line shows in their pop-up either way.
    pub fn chat_friend(&mut self, code: &str, text: String, poke: bool) {
        let ok = self.send_to_friend(
            code,
            ClientMsg::FriendChat {
                to_code: code.to_string(),
                text: text.clone(),
                poke,
            },
        );
        self.dms.entry(code.to_string()).or_default().push(DmLine {
            mine: true,
            text,
            poke,
            ts: now(),
            failed: !ok,
        });
        if !ok {
            self.toast(
                crate::i18n::t("Your friend isn't on any of your servers right now"),
                ToastKind::Warn,
            );
        } else if poke {
            self.toast(crate::i18n::t("Poke sent"), ToastKind::Ok);
        }
    }

    pub fn open_popup(&mut self, p: Popup) {
        self.popups.retain(|x| *x != p);
        self.popups.insert(0, p.clone());
        self.popups.truncate(3);
        self.popup_min.remove(&p);
        self.popup_focus = Some(p);
    }

    /// A friend wrote to me (through my server or a link).
    pub fn on_friend_chat(
        &mut self,
        from_identity: String,
        from_name: String,
        text: String,
        poke: bool,
    ) {
        let code = friend_code(&from_identity);
        // only friends can write to me this way
        if !self
            .s
            .friends
            .iter()
            .any(|f| f.code() == code && f.status == crate::config::FriendStatus::Friends)
        {
            return;
        }
        if let Some(f) = self.s.friends.iter_mut().find(|f| f.code() == code) {
            if f.name != from_name {
                f.name = from_name.clone();
            }
        }
        if poke {
            self.audio.play_tone(crate::audio::Tone::Poke);
            self.toast(crate::tr!("{} poked you", from_name), ToastKind::Info);
        } else if self.s.sound_message {
            self.audio.play_tone(crate::audio::Tone::Message);
        }
        self.dms.entry(code.clone()).or_default().push(DmLine {
            mine: false,
            text,
            poke,
            ts: now(),
            failed: false,
        });
        let p = Popup::Friend(code);
        if !self.popups.contains(&p) {
            self.open_popup(p.clone());
        }
        *self.popup_unread.entry(p).or_default() += 1;
        self.flash();
    }

    /// Read what the links brought in; close idle ones.
    pub fn poll_links(&mut self) {
        let mut events = vec![];
        let mut dead = vec![];
        for (key, l) in self.links.iter_mut() {
            while let Ok(ev) = l.rx.try_recv() {
                match ev {
                    NetEvent::Msg(ServerMsg::MessengerReady) => {
                        l.ready = true;
                        for m in l.queue.drain(..) {
                            l.conn.send(m);
                        }
                    }
                    NetEvent::Msg(m) => events.push((key.clone(), m)),
                    NetEvent::Disconnected(_) => dead.push(key.clone()),
                    _ => {}
                }
            }
            // keep a link a while after the last message; open pop-ups keep it too
            if l.last_used.elapsed() > Duration::from_secs(15 * 60) {
                dead.push(key.clone());
            }
        }
        for k in dead {
            if let Some(l) = self.links.remove(&k) {
                l.conn.close();
            }
            self.dm_route
                .retain(|_, r| r.as_deref() != Some(k.as_str()));
        }
        for (key, m) in events {
            match m {
                ServerMsg::FriendChat {
                    from_identity,
                    from_name,
                    text,
                    poke,
                } => {
                    self.dm_route.insert(friend_code(&from_identity), Some(key));
                    self.on_friend_chat(from_identity, from_name, text, poke)
                }
                ServerMsg::Friend {
                    from_identity,
                    from_name,
                    note,
                } => self.on_friend_note(from_identity, from_name, note),
                _ => {}
            }
        }
    }

    /// The chat pop-ups, bottom right.
    pub fn popups_ui(&mut self, ctx: &egui::Context) {
        let list = self.popups.clone();
        let mut close = vec![];
        let screen = ctx.screen_rect();
        let w = 300.0;
        let mut x = screen.right() - 12.0;
        for p in list {
            let minimized = self.popup_min.contains(&p);
            let h = if minimized { 40.0 } else { 340.0 };
            let rect = Rect::from_min_size(pos2(x - w, screen.bottom() - 12.0 - h), vec2(w, h));
            x -= w + 10.0;
            if rect.left() < screen.left() {
                break;
            }
            let (title, sub, online) = self.popup_title(&p);
            let accent = self.pal.accent;
            egui::Area::new(egui::Id::new(("dm_popup", format!("{p:?}"))))
                .order(egui::Order::Foreground)
                .fixed_pos(rect.min)
                .show(ctx, |ui| {
                    egui::Frame::none()
                        .fill(PANEL_SOLID())
                        .stroke(Stroke::new(1.0_f32, LINE()))
                        .rounding(Rounding::same(8.0))
                        .shadow(egui::epaint::Shadow {
                            offset: vec2(0.0, 6.0),
                            blur: 18.0,
                            spread: 0.0,
                            color: Color32::from_black_alpha(90),
                        })
                        .show(ui, |ui| {
                            ui.set_min_size(rect.size());
                            ui.set_max_size(rect.size());
                            // header: click to fold
                            let (hr, hresp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
                            let unread = self.popup_unread.get(&p).copied().unwrap_or(0);
                            ui.painter().rect_filled(
                                hr,
                                Rounding {
                                    nw: 8.0,
                                    ne: 8.0,
                                    sw: 0.0,
                                    se: 0.0,
                                },
                                if unread > 0 { ACCENT_BG() } else { CARD() },
                            );
                            let c = pos2(hr.left() + 22.0, hr.center().y);
                            ui.painter().circle_filled(c, 12.0, hash_color(&title));
                            ui.painter().text(
                                c,
                                egui::Align2::CENTER_CENTER,
                                initials(&title),
                                egui::FontId::proportional(10.0),
                                Color32::WHITE,
                            );
                            ui.painter().circle_filled(
                                c + vec2(8.5, 8.5),
                                4.0,
                                if online { GREEN() } else { FAINT() },
                            );
                            ui.painter().text(
                                pos2(
                                    hr.left() + 42.0,
                                    hr.center().y - (if sub.is_empty() { 0.0 } else { 7.0 }),
                                ),
                                egui::Align2::LEFT_CENTER,
                                short(&title, 22),
                                egui::FontId::proportional(13.5),
                                TEXT(),
                            );
                            if !sub.is_empty() {
                                ui.painter().text(
                                    pos2(hr.left() + 42.0, hr.center().y + 8.0),
                                    egui::Align2::LEFT_CENTER,
                                    short(&sub, 30),
                                    egui::FontId::proportional(10.5),
                                    DIM(),
                                );
                            }
                            let xr = Rect::from_center_size(
                                pos2(hr.right() - 18.0, hr.center().y),
                                vec2(22.0, 22.0),
                            );
                            let xresp = ui.interact(
                                xr,
                                ui.id().with(("dm_x", format!("{p:?}"))),
                                Sense::click(),
                            );
                            icons::paint(
                                ui.painter(),
                                xr.shrink(5.0),
                                Icon::Close,
                                if xresp.hovered() { TEXT() } else { DIM() },
                            );
                            if xresp.clicked() {
                                close.push(p.clone());
                            } else if hresp.clicked() {
                                if minimized {
                                    self.popup_min.remove(&p);
                                } else {
                                    self.popup_min.insert(p.clone());
                                }
                            }
                            if minimized {
                                return;
                            }
                            if hresp.hovered() || ui.rect_contains_pointer(ui.max_rect()) {
                                self.popup_unread.remove(&p);
                            }
                            // lines
                            let lines = self.popup_lines(&p);
                            egui::ScrollArea::vertical()
                                .id_salt(("dm_scroll", format!("{p:?}")))
                                .max_height(rect.height() - 40.0 - 52.0)
                                .stick_to_bottom(true)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.add_space(6.0);
                                    for l in &lines {
                                        let maxw = w * 0.72;
                                        let layout = if l.mine {
                                            egui::Layout::right_to_left(egui::Align::Min)
                                        } else {
                                            egui::Layout::left_to_right(egui::Align::Min)
                                        };
                                        ui.allocate_ui_with_layout(
                                            vec2(w - 16.0, 0.0),
                                            layout,
                                            |ui| {
                                                ui.add_space(8.0);
                                                let (fill, col) = if l.mine {
                                                    (accent, Color32::WHITE)
                                                } else {
                                                    (CARD(), TEXT())
                                                };
                                                egui::Frame::none()
                                                    .fill(if l.failed { CARD() } else { fill })
                                                    .rounding(Rounding::same(10.0))
                                                    .inner_margin(egui::Margin::symmetric(
                                                        10.0, 6.0,
                                                    ))
                                                    .show(ui, |ui| {
                                                        ui.set_max_width(maxw);
                                                        let text = if l.poke {
                                                            crate::i18n::t("👉 Poke!").to_string()
                                                        } else {
                                                            l.text.clone()
                                                        };
                                                        ui.label(
                                                            RichText::new(text).size(13.0).color(
                                                                if l.failed {
                                                                    FAINT()
                                                                } else {
                                                                    col
                                                                },
                                                            ),
                                                        );
                                                        if l.failed {
                                                            ui.label(
                                                                RichText::new(crate::i18n::t(
                                                                    "not delivered",
                                                                ))
                                                                .size(10.0)
                                                                .color(RED()),
                                                            );
                                                        }
                                                    });
                                            },
                                        );
                                        ui.add_space(4.0);
                                    }
                                });
                            // composer
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                let id = egui::Id::new(("dm_input", format!("{p:?}")));
                                let mut text =
                                    self.popup_input.get(&p).cloned().unwrap_or_default();
                                let te = ui.add(
                                    egui::TextEdit::singleline(&mut text)
                                        .id(id)
                                        .hint_text(crate::i18n::t("Write a message…"))
                                        .desired_width(w - 60.0),
                                );
                                if self.popup_focus.as_ref() == Some(&p) {
                                    te.request_focus();
                                    self.popup_focus = None;
                                }
                                let enter = te.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                let sb = ui.add(
                                    egui::Button::new("")
                                        .fill(accent)
                                        .min_size(vec2(34.0, 28.0)),
                                );
                                icons::paint(
                                    ui.painter(),
                                    Rect::from_center_size(sb.rect.center(), vec2(14.0, 14.0)),
                                    Icon::Send,
                                    Color32::WHITE,
                                );
                                let send = sb.clicked();
                                if (enter || send) && !text.trim().is_empty() {
                                    let t = text.trim().to_string();
                                    text.clear();
                                    self.popup_send(&p, t);
                                    ui.memory_mut(|m| m.request_focus(id));
                                }
                                self.popup_input.insert(p.clone(), text);
                            });
                        });
                });
        }
        for p in close {
            self.popups.retain(|x| *x != p);
            self.popup_unread.remove(&p);
        }
    }

    fn popup_title(&self, p: &Popup) -> (String, String, bool) {
        match p {
            Popup::Friend(code) => {
                let f = self.s.friends.iter().find(|f| f.code() == *code);
                let name = f.map(|f| f.label()).unwrap_or_else(|| format!("#{code}"));
                let here = self.friend_here(code);
                let srv = if here {
                    self.sess.as_ref().map(|s| s.server_name.clone())
                } else {
                    self.friend_server(code).map(|b| {
                        self.dir
                            .entries
                            .get(&crate::servers::key_of(&b))
                            .and_then(|e| e.info.as_ref())
                            .map(|i| i.name.clone())
                            .unwrap_or(b.host.clone())
                    })
                };
                // reachable the way they last wrote
                let srv = srv.or_else(|| match self.dm_route.get(code) {
                    Some(None) => self.sess.as_ref().map(|s| s.server_name.clone()),
                    Some(Some(k)) if self.links.contains_key(k) => Some(
                        self.dir
                            .entries
                            .get(k)
                            .and_then(|e| e.info.as_ref())
                            .map(|i| i.name.clone())
                            .unwrap_or_else(|| k.clone()),
                    ),
                    _ => None,
                });
                let online = srv.is_some();
                (
                    name,
                    srv.unwrap_or_else(|| crate::i18n::t("offline").to_string()),
                    online,
                )
            }
            Popup::Server(uid) => {
                let s = self.sess.as_ref();
                let name = s
                    .and_then(|s| s.clients.get(uid))
                    .map(|c| c.nickname.clone())
                    .unwrap_or_else(|| crate::i18n::t("Left the server").to_string());
                let online = s.map(|s| s.clients.contains_key(uid)).unwrap_or(false);
                (
                    name,
                    s.map(|s| s.server_name.clone()).unwrap_or_default(),
                    online,
                )
            }
        }
    }

    fn popup_lines(&self, p: &Popup) -> Vec<DmLine> {
        match p {
            Popup::Friend(code) => self.dms.get(code).cloned().unwrap_or_default(),
            Popup::Server(uid) => {
                let Some(s) = &self.sess else { return vec![] };
                s.chats
                    .get(&ChatKey::Private(*uid))
                    .map(|v| {
                        v.iter()
                            .filter_map(|l| match l {
                                ChatLine::Msg(m) => Some(DmLine {
                                    mine: m.from == s.my_id,
                                    text: m.text.clone(),
                                    poke: false,
                                    ts: m.ts,
                                    failed: false,
                                }),
                                _ => None,
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            }
        }
    }

    fn popup_send(&mut self, p: &Popup, text: String) {
        match p {
            Popup::Friend(code) => self.chat_friend(code, text, false),
            Popup::Server(uid) => self.send(ClientMsg::Chat {
                scope: ChatScope::Private(*uid),
                text,
                image: None,
            }),
        }
    }
}
