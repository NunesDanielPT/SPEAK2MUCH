//! "Player details": device, addresses and network numbers of one player.
//! Private data, so the server only answers admins.
#![allow(deprecated)]

use super::app::*;
use super::theme::*;
use eframe::egui::{self, vec2, Color32, RichText, Rounding};
use s2m_proto::*;
use std::time::{Duration, Instant};

const REFRESH: Duration = Duration::from_secs(2);

fn dur(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h} h {m:02} min")
    } else if m > 0 {
        format!("{m} min {s:02} s")
    } else {
        format!("{s} s")
    }
}

fn bytes(b: u64) -> String {
    match b {
        b if b >= 1 << 30 => format!("{:.2} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{:.0} KB", b as f64 / 1024.0),
        b => format!("{b} B"),
    }
}

fn quality(v: f32, warn: f32, bad: f32) -> Color32 {
    if v >= bad {
        RED()
    } else if v >= warn {
        AMBER()
    } else {
        GREEN()
    }
}

impl App {
    pub fn details_window(&mut self, ctx: &egui::Context) {
        let Some((id, data, asked)) = self.inspect.clone() else {
            return;
        };
        // the player left: close
        if self
            .sess
            .as_ref()
            .map(|s| !s.clients.contains_key(&id))
            .unwrap_or(true)
        {
            self.inspect = None;
            return;
        }
        if asked.elapsed() > REFRESH {
            self.send(ClientMsg::Inspect { id });
            if let Some(i) = self.inspect.as_mut() {
                i.2 = Instant::now();
            }
        }
        ctx.request_repaint_after(REFRESH);
        let name = self
            .sess
            .as_ref()
            .map(|s| s.name_of(id))
            .unwrap_or_default();
        let mut open = true;
        egui::Window::new(crate::tr!("Player details — {}", name))
            .id(egui::Id::new("player_details"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(PANEL_SOLID())
                    .rounding(Rounding::same(6.0))
                    .inner_margin(egui::Margin::same(16.0)),
            )
            .show(ctx, |ui| {
                ui.set_width(400.0);
                let Some(d) = data else {
                    ui.label(RichText::new(crate::i18n::t("Loading…")).color(DIM()));
                    return;
                };
                ui.label(
                    RichText::new(crate::i18n::t("Only admins can see this. Don't share it."))
                        .size(11.5)
                        .color(FAINT()),
                );
                ui.add_space(8.0);
                section(ui, crate::i18n::t("DEVICE"));
                grid(ui, "dev", |ui| {
                    match &d.device {
                        Some(dev) => {
                            row(ui, crate::i18n::t("System"), &dev.os, TEXT());
                            row(ui, crate::i18n::t("App"), &dev.client, TEXT());
                            row(
                                ui,
                                crate::i18n::t("Type"),
                                &format!("{} · {}", dev.kind, dev.arch),
                                TEXT(),
                            );
                        }
                        None => row(
                            ui,
                            crate::i18n::t("System"),
                            crate::i18n::t("unknown (older app)"),
                            DIM(),
                        ),
                    }
                    row(
                        ui,
                        crate::i18n::t("Identity key"),
                        &format!("{}…", d.identity),
                        DIM(),
                    );
                    row(
                        ui,
                        crate::i18n::t("Role"),
                        if d.is_admin {
                            crate::i18n::t("Admin")
                        } else {
                            crate::i18n::t("Player")
                        },
                        TEXT(),
                    );
                });
                section(ui, crate::i18n::t("CONNECTION"));
                grid(ui, "conn", |ui| {
                    row(ui, crate::i18n::t("Public address"), &d.address, TEXT());
                    row(
                        ui,
                        crate::i18n::t("Voice (UDP)"),
                        d.voice_address.as_deref().unwrap_or("—"),
                        TEXT(),
                    );
                    row(
                        ui,
                        crate::i18n::t("Live (P2P)"),
                        d.p2p_public.as_deref().unwrap_or("—"),
                        TEXT(),
                    );
                    if !d.p2p_local.is_empty() {
                        row(
                            ui,
                            crate::i18n::t("Local network"),
                            &d.p2p_local.join(", "),
                            DIM(),
                        );
                    }
                    row(
                        ui,
                        crate::i18n::t("Connected for"),
                        &dur(d.connected_secs),
                        TEXT(),
                    );
                    let talk = d
                        .last_talk_secs
                        .map(|s| crate::tr!("{} ago", dur(s)))
                        .unwrap_or_else(|| crate::i18n::t("hasn't talked yet").into());
                    row(ui, crate::i18n::t("Last talked"), &talk, TEXT());
                });
                section(ui, crate::i18n::t("NETWORK"));
                grid(ui, "net", |ui| {
                    match d.rtt_ms {
                        Some(ms) => row(
                            ui,
                            crate::i18n::t("Ping"),
                            &format!("{ms} ms"),
                            quality(ms as f32, 80.0, 150.0),
                        ),
                        None => row(ui, crate::i18n::t("Ping"), "—", DIM()),
                    }
                    let out = d.loss_out_pct;
                    row(
                        ui,
                        crate::i18n::t("Loss when they talk"),
                        &format!("{out:.1} %"),
                        quality(out, 1.0, 5.0),
                    );
                    match d.loss_in_pct {
                        Some(l) => row(
                            ui,
                            crate::i18n::t("Loss when they listen"),
                            &format!("{l:.1} %"),
                            quality(l, 1.0, 5.0),
                        ),
                        None => row(ui, crate::i18n::t("Loss when they listen"), "—", DIM()),
                    }
                    row(
                        ui,
                        crate::i18n::t("Voice sent"),
                        &format!(
                            "{} · {} {}",
                            bytes(d.voice_sent_bytes),
                            d.voice_sent_packets,
                            crate::i18n::t("packets")
                        ),
                        TEXT(),
                    );
                    row(
                        ui,
                        crate::i18n::t("Voice received"),
                        &format!(
                            "{} · {} {}",
                            bytes(d.voice_received_bytes),
                            d.voice_received_packets,
                            crate::i18n::t("packets")
                        ),
                        TEXT(),
                    );
                    row(
                        ui,
                        crate::i18n::t("Live through the server"),
                        &bytes(d.relay_bytes),
                        TEXT(),
                    );
                    let live = if d.streaming {
                        crate::tr!("live now, {} watching", d.viewers)
                    } else if d.watching > 0 {
                        crate::tr!("watching {} live(s)", d.watching)
                    } else {
                        crate::i18n::t("—").to_string()
                    };
                    row(ui, crate::i18n::t("Live"), &live, TEXT());
                });
                ui.add_space(6.0);
                ui.label(
                    RichText::new(crate::i18n::t("Updates every 2 seconds."))
                        .size(11.0)
                        .color(FAINT()),
                );
            });
        if !open {
            self.inspect = None;
        }
    }
}

fn section(ui: &mut egui::Ui, t: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(t).size(10.5).strong().color(FAINT()));
    ui.add_space(2.0);
}

fn grid(ui: &mut egui::Ui, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(id)
        .num_columns(2)
        .spacing(vec2(16.0, 2.0))
        .min_col_width(150.0)
        .show(ui, add);
}

fn row(ui: &mut egui::Ui, k: &str, v: &str, col: Color32) {
    ui.label(RichText::new(k).size(12.5).color(DIM()));
    ui.add(egui::Label::new(RichText::new(v).size(12.5).color(col)).selectable(true));
    ui.end_row();
}
