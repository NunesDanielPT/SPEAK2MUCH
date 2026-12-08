//! Tema "Aurora": grafite profundo, cartões flutuantes, acento violeta→ciano.

use eframe::egui::{self, Color32, FontFamily, FontId, Rounding, Stroke, TextStyle, Visuals};

pub const BG: Color32 = Color32::from_rgb(11, 12, 18);
pub const PANEL: Color32 = Color32::from_rgb(17, 19, 28);
pub const CARD: Color32 = Color32::from_rgb(24, 27, 39);
pub const CARD_HI: Color32 = Color32::from_rgb(32, 36, 52);
pub const LINE: Color32 = Color32::from_rgb(38, 42, 60);
pub const TEXT: Color32 = Color32::from_rgb(230, 232, 240);
pub const DIM: Color32 = Color32::from_rgb(138, 144, 168);
pub const FAINT: Color32 = Color32::from_rgb(88, 94, 118);
pub const GREEN: Color32 = Color32::from_rgb(52, 211, 153);
pub const CYAN: Color32 = Color32::from_rgb(34, 211, 238);
pub const RED: Color32 = Color32::from_rgb(248, 92, 112);
pub const AMBER: Color32 = Color32::from_rgb(251, 191, 36);

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub struct Palette {
    pub accent: Color32,
    pub accent_soft: Color32,
}

impl Palette {
    pub fn new(rgb: [u8; 3]) -> Self {
        let a = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
        Self {
            accent: a,
            accent_soft: Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], 40),
        }
    }
}

pub const ACCENTS: [([u8; 3], &str); 6] = [
    ([124, 92, 255], "Violeta"),
    ([34, 211, 238], "Ciano"),
    ([52, 211, 153], "Esmeralda"),
    ([251, 146, 60], "Laranja"),
    ([244, 114, 182], "Rosa"),
    ([96, 165, 250], "Azul"),
];

pub fn apply(ctx: &egui::Context, accent: [u8; 3], scale: f32, compact: bool) {
    let p = Palette::new(accent);
    ctx.set_pixels_per_point(scale.clamp(0.75, 2.0) * native_ppp(ctx));
    let mut v = Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = CARD;
    v.extreme_bg_color = Color32::from_rgb(14, 15, 22);
    v.faint_bg_color = CARD;
    v.window_stroke = Stroke::new(1.0_f32, LINE);
    v.window_rounding = Rounding::same(14.0);
    v.menu_rounding = Rounding::same(10.0);
    v.window_shadow = egui::epaint::Shadow {
        offset: egui::vec2(0.0, 12.0),
        blur: 40.0,
        spread: 0.0,
        color: Color32::from_black_alpha(160),
    };
    v.popup_shadow = egui::epaint::Shadow {
        offset: egui::vec2(0.0, 6.0),
        blur: 20.0,
        spread: 0.0,
        color: Color32::from_black_alpha(140),
    };
    v.selection.bg_fill = p.accent.linear_multiply(0.55);
    v.selection.stroke = Stroke::new(1.0_f32, p.accent);
    v.hyperlink_color = CYAN;
    v.override_text_color = Some(TEXT);
    let r = Rounding::same(9.0);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.rounding = r;
    }
    v.widgets.noninteractive.bg_fill = CARD;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, DIM);
    v.widgets.inactive.bg_fill = CARD_HI;
    v.widgets.inactive.weak_bg_fill = CARD_HI;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.hovered.bg_fill = Color32::from_rgb(44, 49, 70);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(44, 49, 70);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.accent.linear_multiply(0.6));
    v.widgets.active.bg_fill = p.accent.linear_multiply(0.7);
    v.widgets.active.weak_bg_fill = p.accent.linear_multiply(0.7);
    v.widgets.open.weak_bg_fill = CARD_HI;
    ctx.set_visuals(v);

    let mut style = (*ctx.style()).clone();
    let base = if compact { 13.0 } else { 14.0 };
    style.text_styles = [
        (
            TextStyle::Heading,
            FontId::new(base + 6.0, FontFamily::Proportional),
        ),
        (TextStyle::Body, FontId::new(base, FontFamily::Proportional)),
        (
            TextStyle::Button,
            FontId::new(base, FontFamily::Proportional),
        ),
        (
            TextStyle::Small,
            FontId::new(base - 3.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Monospace,
            FontId::new(base - 1.0, FontFamily::Monospace),
        ),
    ]
    .into();
    style.spacing.item_spacing = if compact {
        egui::vec2(6.0, 4.0)
    } else {
        egui::vec2(8.0, 6.0)
    };
    style.spacing.button_padding = egui::vec2(10.0, if compact { 4.0 } else { 6.0 });
    style.spacing.interact_size.y = if compact { 24.0 } else { 28.0 };
    style.spacing.slider_width = 220.0;
    ctx.set_style(style);
}

fn native_ppp(ctx: &egui::Context) -> f32 {
    ctx.input(|i| i.viewport().native_pixels_per_point)
        .unwrap_or(1.0)
}

/// Cor estável a partir de um texto (avatar).
pub fn hash_color(s: &str) -> Color32 {
    let mut h: u32 = 2166136261;
    for b in s.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    let hue = (h % 360) as f32 / 360.0;
    let c = egui::ecolor::Hsva::new(hue, 0.55, 0.85, 1.0);
    c.into()
}

pub fn initials(name: &str) -> String {
    let mut it = name.split_whitespace();
    let a = it.next().and_then(|w| w.chars().next());
    let b = it.next().and_then(|w| w.chars().next());
    match (a, b) {
        (Some(a), Some(b)) => format!("{}{}", a, b).to_uppercase(),
        (Some(a), None) => {
            let mut s: String = name
                .chars()
                .filter(|c| c.is_alphanumeric())
                .take(2)
                .collect();
            if s.is_empty() {
                s.push(a);
            }
            s.to_uppercase()
        }
        _ => "?".into(),
    }
}

/// Avatar circular com anel animado quando fala.
pub fn avatar(
    ui: &mut egui::Ui,
    name: &str,
    seed: &str,
    size: f32,
    talking: bool,
    accent: Color32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let p = ui.painter();
    let c = rect.center();
    let r = size * 0.5;
    if talking {
        let t = ui.input(|i| i.time) as f32;
        let pulse = (t * 6.0).sin() * 0.5 + 0.5;
        p.circle_filled(
            c,
            r + 1.0 + pulse * 2.5,
            GREEN.linear_multiply(0.18 + 0.12 * pulse),
        );
        p.circle_stroke(c, r, Stroke::new(2.0_f32, GREEN));
        ui.ctx().request_repaint();
    }
    let col = hash_color(seed);
    p.circle_filled(
        c,
        r - if talking { 2.5 } else { 0.0 },
        col.linear_multiply(0.35),
    );
    p.text(
        c,
        egui::Align2::CENTER_CENTER,
        initials(name),
        FontId::proportional(size * 0.38),
        col,
    );
    let _ = accent;
    resp
}

/// Botão de ícone (barra de ferramentas).
pub fn icon_button(
    ui: &mut egui::Ui,
    icon: super::icons::Icon,
    active: bool,
    danger: bool,
    accent: Color32,
    tip: &str,
) -> egui::Response {
    let size = egui::vec2(34.0, 34.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let hovered = resp.hovered();
    let fill = if danger {
        RED.linear_multiply(if hovered { 0.35 } else { 0.22 })
    } else if active {
        accent.linear_multiply(if hovered { 0.55 } else { 0.4 })
    } else if hovered {
        CARD_HI
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, Rounding::same(8.0), fill);
    let col = if danger {
        RED
    } else if active || hovered {
        Color32::WHITE
    } else {
        DIM
    };
    super::icons::paint(ui.painter(), rect.shrink(8.0), icon, col);
    resp.on_hover_text(tip)
}

/// Grupo de opções estilo "pílula" (como o seletor de resolução), com largura exata.
pub fn pills<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    value: &mut T,
    options: &[(T, &str)],
    accent: Color32,
) -> bool {
    let font = FontId::proportional(13.5);
    let widths: Vec<f32> = options
        .iter()
        .map(|(_, l)| {
            ui.painter()
                .layout_no_wrap(l.to_string(), font.clone(), TEXT)
                .size()
                .x
                + 22.0
        })
        .collect();
    let total: f32 =
        widths.iter().sum::<f32>() + 6.0 + 2.0 * (options.len().saturating_sub(1)) as f32;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(total, 32.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, Rounding::same(9.0), Color32::from_rgb(14, 15, 22));
    let mut x = rect.left() + 3.0;
    let mut changed = false;
    for (i, ((v, label), w)) in options.iter().zip(widths).enumerate() {
        let r = egui::Rect::from_min_size(egui::pos2(x, rect.top() + 3.0), egui::vec2(w, 26.0));
        let resp = ui.interact(
            r,
            egui::Id::new(("pill", r.min.x as i32, r.min.y as i32, i)),
            egui::Sense::click(),
        );
        let sel = *value == *v;
        if sel {
            ui.painter()
                .rect_filled(r, Rounding::same(7.0), accent.linear_multiply(0.8));
        } else if resp.hovered() {
            ui.painter().rect_filled(r, Rounding::same(7.0), CARD_HI);
        }
        ui.painter().text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            *label,
            font.clone(),
            if sel { Color32::WHITE } else { DIM },
        );
        if resp.clicked() && !sel {
            *value = *v;
            changed = true;
        }
        x += w + 2.0;
    }
    changed
}

/// Interruptor tipo iOS.
pub fn toggle(ui: &mut egui::Ui, on: &mut bool, accent: Color32) -> egui::Response {
    let size = egui::vec2(40.0, 22.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let bg = egui::lerp(egui::Rgba::from(CARD_HI)..=egui::Rgba::from(accent), t);
    ui.painter()
        .rect_filled(rect, Rounding::same(11.0), Color32::from(bg));
    let x = egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, t);
    ui.painter()
        .circle_filled(egui::pos2(x, rect.center().y), 8.0, Color32::WHITE);
    resp
}

/// Linha de definição: título + descrição à esquerda, controlo à direita.
pub fn setting_row(ui: &mut egui::Ui, title: &str, desc: &str, add: impl FnOnce(&mut egui::Ui)) {
    let w = ui.available_width();
    let left = (w * 0.5).max(180.0);
    ui.allocate_ui_with_layout(
        egui::vec2(w, 0.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(left, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(left);
                    ui.add(egui::Label::new(egui::RichText::new(title).color(TEXT)).wrap());
                    if !desc.is_empty() {
                        ui.add(
                            egui::Label::new(egui::RichText::new(desc).small().color(DIM)).wrap(),
                        );
                    }
                },
            );
            let rest = ui.available_width();
            ui.allocate_ui_with_layout(
                egui::vec2(rest, 0.0),
                egui::Layout::right_to_left(egui::Align::Center),
                add,
            );
        },
    );
    ui.add_space(8.0);
}

pub fn card<R>(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::none()
        .fill(CARD)
        .rounding(Rounding::same(14.0))
        .stroke(Stroke::new(1.0_f32, LINE))
        .inner_margin(egui::Margin::symmetric(18.0, 14.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical(|ui| {
                if !title.is_empty() {
                    ui.label(egui::RichText::new(title).strong().size(15.0));
                    ui.add_space(8.0);
                }
                add(ui)
            })
            .inner
        })
        .inner
}

/// Medidor de nível com marcador de limiar.
pub fn level_meter(
    ui: &mut egui::Ui,
    db: f32,
    threshold: Option<f32>,
    active: bool,
    accent: Color32,
    width: f32,
) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 8.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(4.0), Color32::from_rgb(14, 15, 22));
    let norm = |d: f32| ((d + 70.0) / 70.0).clamp(0.0, 1.0);
    let mut fill = rect;
    fill.set_width(rect.width() * norm(db));
    p.rect_filled(
        fill,
        Rounding::same(4.0),
        if active {
            GREEN
        } else {
            accent.linear_multiply(0.6)
        },
    );
    if let Some(t) = threshold {
        let x = rect.left() + rect.width() * norm(t);
        p.line_segment(
            [
                egui::pos2(x, rect.top() - 3.0),
                egui::pos2(x, rect.bottom() + 3.0),
            ],
            Stroke::new(2.0_f32, AMBER),
        );
    }
}
