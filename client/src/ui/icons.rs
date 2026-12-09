//! Vector icons (no dependency on system emoji fonts).

use eframe::egui::{self, pos2, vec2, Color32, Painter, Pos2, Rect, Shape, Stroke};
use std::f32::consts::PI;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)]
pub enum Icon {
    Mic,
    MicOff,
    Speaker,
    SpeakerOff,
    Screen,
    Away,
    Gear,
    Connect,
    Disconnect,
    Chat,
    Info,
    Star,
    Lock,
    Channel,
    Server,
    Close,
    Fullscreen,
    Plus,
    Eye,
    User,
    Bell,
    Keyboard,
    Palette,
    Shield,
    Window,
    Live,
    Copy,
    Move,
    Send,
    ChevronDown,
    Image,
    Smile,
    Folder,
    File,
    Download,
    Upload,
    Trash,
    Grip,
    Pencil,
    Pin,
    Tag,
    EyeOff,
    List,
    Grid,
    Search,
    ListNum,
    Quote,
    Link,
    Check,
    Overlay,
    Gamepad,
    Clock,
    Calendar,
}

fn arc(c: Pos2, r: f32, a0: f32, a1: f32) -> Vec<Pos2> {
    let n = 24;
    (0..=n)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f32 / n as f32;
            pos2(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect()
}

pub fn paint(p: &Painter, rect: Rect, icon: Icon, col: Color32) {
    let s = rect.width().min(rect.height());
    let c = rect.center();
    let u = s / 16.0; // unidade
    let w = (1.6 * u).max(1.2);
    let st = Stroke::new(w, col);
    let line = |a: Pos2, b: Pos2| p.line_segment([a, b], st);
    let at = |x: f32, y: f32| pos2(c.x + x * u, c.y + y * u);
    match icon {
        Icon::Mic | Icon::MicOff => {
            let cap = Rect::from_center_size(at(0.0, -2.0), vec2(5.0 * u, 9.0 * u));
            p.rect_filled(cap, 2.5 * u, col);
            p.add(Shape::line(arc(at(0.0, -1.0), 5.0 * u, 0.0, PI), st));
            line(at(0.0, 4.0), at(0.0, 6.5));
            line(at(-3.0, 6.5), at(3.0, 6.5));
            if icon == Icon::MicOff {
                p.line_segment([at(-6.0, -6.5), at(6.0, 6.5)], Stroke::new(w * 1.4, col));
            }
        }
        Icon::Speaker | Icon::SpeakerOff => {
            let pts = vec![
                at(-6.5, -2.0),
                at(-3.5, -2.0),
                at(0.5, -5.5),
                at(0.5, 5.5),
                at(-3.5, 2.0),
                at(-6.5, 2.0),
            ];
            p.add(Shape::convex_polygon(
                vec![pts[0], pts[1], pts[4], pts[5]],
                col,
                Stroke::NONE,
            ));
            p.add(Shape::convex_polygon(
                vec![pts[1], pts[2], pts[3], pts[4]],
                col,
                Stroke::NONE,
            ));
            if icon == Icon::Speaker {
                p.add(Shape::line(arc(at(0.5, 0.0), 3.5 * u, -0.9, 0.9), st));
                p.add(Shape::line(arc(at(0.5, 0.0), 6.5 * u, -0.9, 0.9), st));
            } else {
                line(at(3.0, -3.0), at(7.0, 3.0));
                line(at(7.0, -3.0), at(3.0, 3.0));
            }
        }
        Icon::Screen | Icon::Live => {
            let r = Rect::from_center_size(at(0.0, -1.0), vec2(14.0 * u, 9.5 * u));
            p.rect_stroke(r, 1.5 * u, st);
            line(at(0.0, 3.8), at(0.0, 6.0));
            line(at(-3.5, 6.2), at(3.5, 6.2));
            if icon == Icon::Live {
                p.circle_filled(at(0.0, -1.0), 2.2 * u, col);
            } else {
                p.add(Shape::convex_polygon(
                    vec![at(-1.5, -3.5), at(2.5, -1.0), at(-1.5, 1.5)],
                    col,
                    Stroke::NONE,
                ));
            }
        }
        Icon::Away => {
            // lua crescente preenchida (faixa entre dois arcos)
            let n = 20;
            let (a0, a1) = (PI * 0.30, PI * 1.70);
            let mut mesh = egui::Mesh::default();
            let oc = at(0.0, 0.0);
            let ic = at(3.2, -0.6);
            let (ro, ri) = (6.5 * u, 5.0 * u);
            let p0 = pos2(oc.x + ro * a0.cos(), oc.y + ro * a0.sin());
            let p1 = pos2(oc.x + ro * a1.cos(), oc.y + ro * a1.sin());
            let ang = |p: Pos2| (p.y - ic.y).atan2(p.x - ic.x);
            let (b0, mut b1) = (ang(p0), ang(p1));
            if b1 < b0 {
                b1 += 2.0 * PI;
            }
            for i in 0..=n {
                let t = i as f32 / n as f32;
                let ao = a0 + (a1 - a0) * t;
                let ai = b0 + (b1 - b0) * t;
                let po = pos2(oc.x + ro * ao.cos(), oc.y + ro * ao.sin());
                let rr = ri * (1.0 - (1.0 - (2.0 * t - 1.0).abs()) * 0.0);
                let pi = if i == 0 {
                    p0
                } else if i == n {
                    p1
                } else {
                    pos2(ic.x + rr * ai.cos(), ic.y + rr * ai.sin())
                };
                mesh.colored_vertex(po, col);
                mesh.colored_vertex(pi, col);
                if i > 0 {
                    let k = (i * 2) as u32;
                    mesh.add_triangle(k - 2, k - 1, k);
                    mesh.add_triangle(k - 1, k + 1, k);
                }
            }
            p.add(Shape::mesh(mesh));
        }
        Icon::Gear => {
            for i in 0..8 {
                let a = i as f32 * PI / 4.0;
                let (a1, a2) = (
                    pos2(c.x + 4.5 * u * a.cos(), c.y + 4.5 * u * a.sin()),
                    pos2(c.x + 7.0 * u * a.cos(), c.y + 7.0 * u * a.sin()),
                );
                p.line_segment([a1, a2], Stroke::new(w * 1.6, col));
            }
            p.circle_stroke(c, 4.8 * u, st);
            p.circle_stroke(c, 2.0 * u, st);
        }
        Icon::Connect | Icon::Disconnect => {
            p.add(Shape::line(
                arc(c, 6.0 * u, -PI / 2.0 + 0.6, PI * 1.5 - 0.6),
                st,
            ));
            line(at(0.0, -7.5), at(0.0, -1.0));
        }
        Icon::Chat => {
            let r = Rect::from_center_size(at(0.0, -1.0), vec2(13.0 * u, 9.5 * u));
            p.rect_stroke(r, 2.5 * u, st);
            p.add(Shape::line(
                vec![at(-3.0, 3.8), at(-4.5, 7.0), at(0.0, 3.8)],
                st,
            ));
        }
        Icon::Info => {
            p.circle_stroke(c, 6.8 * u, st);
            p.circle_filled(at(0.0, -3.2), 1.1 * u, col);
            line(at(0.0, -0.8), at(0.0, 4.0));
        }
        Icon::Star => {
            let pts: Vec<Pos2> = (0..11)
                .map(|i| {
                    let r = if i % 2 == 0 { 7.0 } else { 3.0 } * u;
                    let a = -PI / 2.0 + i as f32 * PI / 5.0;
                    pos2(c.x + r * a.cos(), c.y + r * a.sin())
                })
                .collect();
            p.add(Shape::line(pts, st));
        }
        Icon::Lock => {
            p.rect_filled(
                Rect::from_center_size(at(0.0, 2.0), vec2(11.0 * u, 8.0 * u)),
                1.5 * u,
                col,
            );
            p.add(Shape::line(arc(at(0.0, -2.0), 3.5 * u, PI, 2.0 * PI), st));
            line(at(-3.5, -2.0), at(-3.5, -1.0));
            line(at(3.5, -2.0), at(3.5, -1.0));
        }
        Icon::Channel => {
            p.circle_stroke(c, 6.0 * u, st);
            p.circle_filled(c, 2.2 * u, col);
        }
        Icon::Server => {
            for y in [-4.0, 1.5] {
                let r = Rect::from_center_size(at(0.0, y), vec2(14.0 * u, 4.5 * u));
                p.rect_stroke(r, 1.2 * u, st);
                p.circle_filled(at(4.5, y), 0.9 * u, col);
            }
            line(at(0.0, 4.0), at(0.0, 6.5));
            line(at(-5.0, 6.5), at(5.0, 6.5));
        }
        Icon::Close => {
            line(at(-5.0, -5.0), at(5.0, 5.0));
            line(at(5.0, -5.0), at(-5.0, 5.0));
        }
        Icon::Fullscreen => {
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                p.add(Shape::line(
                    vec![
                        at(6.0 * sx, 2.5 * sy),
                        at(6.0 * sx, 6.0 * sy),
                        at(2.5 * sx, 6.0 * sy),
                    ],
                    st,
                ));
            }
        }
        Icon::Send => {
            let pts = vec![at(-6.5, -6.0), at(7.0, 0.0), at(-6.5, 6.0), at(-4.0, 0.0)];
            p.add(Shape::convex_polygon(pts, col, Stroke::NONE));
        }
        Icon::ChevronDown => {
            line(at(-4.5, -2.0), at(0.0, 2.5));
            line(at(0.0, 2.5), at(4.5, -2.0));
        }
        Icon::Image => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(14.0 * u, 11.0 * u)),
                1.5 * u,
                st,
            );
            p.circle_filled(at(-3.0, -1.5), 1.5 * u, col);
            line(at(-6.0, 4.5), at(-1.0, 0.5));
            line(at(-1.0, 0.5), at(2.0, 3.0));
            line(at(2.0, 3.0), at(4.0, 1.0));
            line(at(4.0, 1.0), at(6.5, 3.5));
        }
        Icon::Smile => {
            p.circle_stroke(c, 6.5 * u, st);
            p.circle_filled(at(-2.3, -1.8), 1.0 * u, col);
            p.circle_filled(at(2.3, -1.8), 1.0 * u, col);
            p.add(Shape::line(arc(at(0.0, 0.5), 3.5 * u, 0.3, PI - 0.3), st));
        }
        Icon::Folder => {
            p.add(Shape::closed_line(
                vec![
                    at(-7.0, -5.0),
                    at(-2.5, -5.0),
                    at(-1.0, -3.0),
                    at(7.0, -3.0),
                    at(7.0, 5.5),
                    at(-7.0, 5.5),
                ],
                st,
            ));
            line(at(-7.0, -0.5), at(7.0, -0.5));
        }
        Icon::File => {
            p.add(Shape::closed_line(
                vec![
                    at(-5.0, -7.0),
                    at(2.0, -7.0),
                    at(5.5, -3.5),
                    at(5.5, 7.0),
                    at(-5.0, 7.0),
                ],
                st,
            ));
            line(at(2.0, -7.0), at(2.0, -3.5));
            line(at(2.0, -3.5), at(5.5, -3.5));
        }
        Icon::Download | Icon::Upload => {
            let (tip, tail) = if icon == Icon::Download {
                (2.5, -7.0)
            } else {
                (-7.0, 2.5)
            };
            line(at(0.0, tail), at(0.0, tip));
            let d = if icon == Icon::Download { -1.0 } else { 1.0 };
            line(at(-4.0, tip + 4.0 * d), at(0.0, tip));
            line(at(4.0, tip + 4.0 * d), at(0.0, tip));
            line(at(-7.0, 4.0), at(-7.0, 7.0));
            line(at(-7.0, 7.0), at(7.0, 7.0));
            line(at(7.0, 7.0), at(7.0, 4.0));
        }
        Icon::Trash => {
            line(at(-7.0, -4.5), at(7.0, -4.5));
            line(at(-2.5, -4.5), at(-2.0, -7.0));
            line(at(-2.0, -7.0), at(2.0, -7.0));
            line(at(2.0, -7.0), at(2.5, -4.5));
            p.add(Shape::line(
                vec![at(-5.5, -4.5), at(-4.5, 7.0), at(4.5, 7.0), at(5.5, -4.5)],
                st,
            ));
            line(at(-1.5, -1.5), at(-1.5, 4.5));
            line(at(1.5, -1.5), at(1.5, 4.5));
        }
        Icon::Pencil => {
            p.add(Shape::closed_line(
                vec![
                    at(-6.5, 6.5),
                    at(-6.0, 3.0),
                    at(3.5, -6.5),
                    at(6.5, -3.5),
                    at(-3.0, 6.0),
                ],
                st,
            ));
            line(at(1.5, -4.5), at(4.5, -1.5));
        }
        Icon::Pin => {
            // a push pin
            p.add(Shape::closed_line(
                vec![
                    at(-4.0, -7.0),
                    at(4.0, -7.0),
                    at(3.0, -1.0),
                    at(6.0, 2.0),
                    at(-6.0, 2.0),
                    at(-3.0, -1.0),
                ],
                st,
            ));
            line(at(0.0, 2.0), at(0.0, 7.5));
        }
        Icon::EyeOff => {
            p.add(Shape::closed_line(
                vec![
                    at(-7.5, 0.0),
                    at(-4.0, -3.5),
                    at(0.0, -4.5),
                    at(4.0, -3.5),
                    at(7.5, 0.0),
                    at(4.0, 3.5),
                    at(0.0, 4.5),
                    at(-4.0, 3.5),
                ],
                st,
            ));
            p.circle_filled(at(0.0, 0.0), 1.8 * u, col);
            line(at(-6.5, 6.5), at(6.5, -6.5));
        }
        Icon::Search => {
            p.circle_stroke(at(-1.5, -1.5), 5.0 * u, st);
            line(at(2.2, 2.2), at(6.5, 6.5));
        }
        Icon::Grid => {
            for (x, y) in [(-3.8, -3.8), (3.8, -3.8), (-3.8, 3.8), (3.8, 3.8)] {
                p.rect_stroke(
                    Rect::from_center_size(at(x, y), vec2(5.2 * u, 5.2 * u)),
                    1.2 * u,
                    st,
                );
            }
        }
        Icon::List | Icon::ListNum => {
            for y in [-5.0, 0.0, 5.0] {
                if icon == Icon::List {
                    p.circle_filled(at(-5.5, y), 1.3 * u, col);
                } else {
                    line(at(-6.5, y - 1.5), at(-5.0, y - 1.5));
                    line(at(-5.0, y - 1.5), at(-5.0, y + 1.5));
                }
                line(at(-2.0, y), at(7.0, y));
            }
        }
        Icon::Quote => {
            line(at(-6.5, -6.0), at(-6.5, 6.0));
            line(at(-2.5, -4.0), at(7.0, -4.0));
            line(at(-2.5, 0.0), at(7.0, 0.0));
            line(at(-2.5, 4.0), at(4.0, 4.0));
        }
        Icon::Link => {
            p.add(Shape::closed_line(
                vec![
                    at(-7.0, -1.0),
                    at(-3.5, -4.5),
                    at(-0.5, -4.5),
                    at(1.0, -3.0),
                    at(-2.5, 0.5),
                    at(-4.0, 0.5),
                ],
                st,
            ));
            p.add(Shape::closed_line(
                vec![
                    at(7.0, 1.0),
                    at(3.5, 4.5),
                    at(0.5, 4.5),
                    at(-1.0, 3.0),
                    at(2.5, -0.5),
                    at(4.0, -0.5),
                ],
                st,
            ));
            line(at(-2.0, 2.0), at(2.0, -2.0));
        }
        Icon::Gamepad => {
            p.add(Shape::closed_line(
                vec![
                    at(-7.5, -2.0),
                    at(-5.0, -5.0),
                    at(5.0, -5.0),
                    at(7.5, -2.0),
                    at(7.5, 3.5),
                    at(5.0, 5.5),
                    at(3.0, 3.0),
                    at(-3.0, 3.0),
                    at(-5.0, 5.5),
                    at(-7.5, 3.5),
                ],
                st,
            ));
            line(at(-4.5, -1.0), at(-1.5, -1.0));
            line(at(-3.0, -2.5), at(-3.0, 0.5));
            p.circle_filled(at(3.0, -1.5), 1.0 * u, col);
            p.circle_filled(at(4.8, 0.3), 1.0 * u, col);
        }
        Icon::Clock => {
            p.circle_stroke(at(0.0, 0.0), 7.0 * u, st);
            line(at(0.0, 0.0), at(0.0, -4.5));
            line(at(0.0, 0.0), at(3.0, 2.0));
        }
        Icon::Calendar => {
            p.add(Shape::closed_line(
                vec![at(-7.0, -5.0), at(7.0, -5.0), at(7.0, 7.0), at(-7.0, 7.0)],
                st,
            ));
            line(at(-7.0, -1.5), at(7.0, -1.5));
            line(at(-3.5, -7.5), at(-3.5, -3.5));
            line(at(3.5, -7.5), at(3.5, -3.5));
        }
        Icon::Overlay => {
            // a screen with a little list in its corner
            p.add(Shape::closed_line(
                vec![at(-7.5, -6.0), at(7.5, -6.0), at(7.5, 4.0), at(-7.5, 4.0)],
                st,
            ));
            line(at(-3.0, 7.0), at(3.0, 7.0));
            p.circle_filled(at(-4.5, -3.0), 1.2 * u, col);
            line(at(-2.5, -3.0), at(1.0, -3.0));
            p.circle_filled(at(-4.5, 0.0), 1.2 * u, col);
            line(at(-2.5, 0.0), at(0.0, 0.0));
        }
        Icon::Check => {
            p.add(Shape::closed_line(
                vec![at(-7.0, -7.0), at(7.0, -7.0), at(7.0, 7.0), at(-7.0, 7.0)],
                st,
            ));
            line(at(-4.0, 0.0), at(-1.0, 3.5));
            line(at(-1.0, 3.5), at(4.5, -3.5));
        }
        Icon::Tag => {
            p.add(Shape::closed_line(
                vec![
                    at(-7.0, -7.0),
                    at(0.5, -7.0),
                    at(7.0, -0.5),
                    at(-0.5, 7.0),
                    at(-7.0, 0.5),
                ],
                st,
            ));
            p.circle_filled(at(-3.5, -3.5), 1.4 * u, col);
        }
        Icon::Grip => {
            for x in [-2.5, 2.5] {
                for y in [-5.0, 0.0, 5.0] {
                    p.circle_filled(at(x, y), 1.3 * u, col);
                }
            }
        }
        Icon::Copy => {
            p.rect_stroke(
                Rect::from_min_max(at(-6.0, -3.0), at(3.0, 7.0)),
                1.5 * u,
                st,
            );
            line(at(-3.0, -6.0), at(6.0, -6.0));
            line(at(6.0, -6.0), at(6.0, 4.0));
        }
        Icon::Move => {
            line(at(-7.0, 0.0), at(6.0, 0.0));
            line(at(2.0, -4.0), at(6.0, 0.0));
            line(at(2.0, 4.0), at(6.0, 0.0));
            line(at(-7.0, -6.0), at(-7.0, 6.0));
        }
        Icon::Plus => {
            line(at(-6.0, 0.0), at(6.0, 0.0));
            line(at(0.0, -6.0), at(0.0, 6.0));
        }
        Icon::Eye => {
            p.add(Shape::line(
                arc(at(0.0, 5.0), 8.5 * u, PI * 1.2, PI * 1.8),
                st,
            ));
            p.add(Shape::line(
                arc(at(0.0, -5.0), 8.5 * u, PI * 0.2, PI * 0.8),
                st,
            ));
            p.circle_filled(c, 2.3 * u, col);
        }
        Icon::User => {
            p.circle_stroke(at(0.0, -3.0), 3.2 * u, st);
            p.add(Shape::line(
                arc(at(0.0, 7.0), 6.5 * u, PI * 1.1, PI * 1.9),
                st,
            ));
        }
        Icon::Bell => {
            p.add(Shape::line(arc(at(0.0, -1.0), 4.5 * u, PI, 2.0 * PI), st));
            line(at(-4.5, -1.0), at(-5.5, 4.0));
            line(at(4.5, -1.0), at(5.5, 4.0));
            line(at(-6.5, 4.0), at(6.5, 4.0));
            p.circle_filled(at(0.0, 6.0), 1.2 * u, col);
        }
        Icon::Keyboard => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(14.0 * u, 9.0 * u)),
                1.5 * u,
                st,
            );
            for y in [-2.0, 0.5] {
                for x in [-4.0, -1.3, 1.3, 4.0] {
                    p.circle_filled(at(x, y), 0.8 * u, col);
                }
            }
            line(at(-3.0, 3.0), at(3.0, 3.0));
        }
        Icon::Palette => {
            p.circle_stroke(c, 6.5 * u, st);
            for (x, y) in [(-2.5, -2.5), (1.5, -3.5), (3.5, 0.5), (-3.5, 1.5)] {
                p.circle_filled(at(x, y), 1.2 * u, col);
            }
        }
        Icon::Shield => {
            p.add(Shape::line(
                vec![
                    at(0.0, -7.0),
                    at(6.0, -4.5),
                    at(5.0, 2.0),
                    at(0.0, 7.0),
                    at(-5.0, 2.0),
                    at(-6.0, -4.5),
                    at(0.0, -7.0),
                ],
                st,
            ));
        }
        Icon::Window => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(14.0 * u, 12.0 * u)),
                1.5 * u,
                st,
            );
            line(at(-7.0, -2.5), at(7.0, -2.5));
        }
    }
}

/// Allocates a square and paints the icon.
pub fn icon(ui: &mut egui::Ui, icon: Icon, size: f32, col: Color32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    paint(ui.painter(), r, icon, col);
    resp
}
