//! Theme: Adobe-style greys (light and dark) with blue as the only accent.

use eframe::egui::{self, Color32, FontFamily, FontId, Rounding, Stroke, TextStyle, Visuals};
use std::sync::atomic::{AtomicBool, Ordering};

static DARK: AtomicBool = AtomicBool::new(true);

pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

macro_rules! colour {
    ($name:ident, $dark:expr, $light:expr) => {
        #[allow(non_snake_case)]
        #[inline]
        pub fn $name() -> Color32 {
            if is_dark() {
                Color32::from_rgb($dark.0, $dark.1, $dark.2)
            } else {
                Color32::from_rgb($light.0, $light.1, $light.2)
            }
        }
    };
}

// window background · panels · raised surfaces · hover · hairlines
colour!(BG, (30, 30, 30), (240, 240, 240));
colour!(PANEL, (37, 37, 38), (255, 255, 255));
colour!(CARD, (45, 45, 45), (247, 247, 247));
colour!(CARD_HI, (56, 56, 56), (232, 232, 232));
colour!(LINE, (58, 58, 58), (214, 214, 214));
// text
colour!(TEXT, (227, 227, 227), (31, 31, 31));
colour!(DIM, (154, 154, 154), (107, 107, 107));
colour!(FAINT, (112, 112, 112), (150, 150, 150));
// accent (selection, focus, primary buttons) and states
colour!(ACCENT, (55, 142, 240), (20, 115, 230));
colour!(GREEN, (51, 171, 132), (45, 157, 120));
colour!(RED, (227, 72, 80), (215, 55, 63));
colour!(AMBER, (232, 163, 61), (199, 122, 10));
colour!(CYAN, (55, 142, 240), (20, 115, 230));
colour!(ME_BUBBLE, (29, 63, 102), (220, 235, 252));
colour!(ACCENT_BG, (34, 52, 74), (225, 238, 253));

#[derive(Clone, Copy)]
pub struct Palette {
    pub accent: Color32,
}

impl Palette {
    pub fn current() -> Self {
        Self { accent: ACCENT() }
    }
}

pub fn apply(ctx: &egui::Context, dark: bool, scale: f32, compact: bool) {
    DARK.store(dark, Ordering::Relaxed);
    ctx.set_pixels_per_point(scale.clamp(0.75, 2.0) * native_ppp(ctx));
    let mut v = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    v.panel_fill = PANEL();
    v.window_fill = PANEL();
    v.extreme_bg_color = if dark {
        Color32::from_rgb(26, 26, 26)
    } else {
        Color32::WHITE
    };
    v.faint_bg_color = CARD();
    v.window_stroke = Stroke::new(1.0_f32, LINE());
    v.window_rounding = Rounding::same(4.0);
    v.menu_rounding = Rounding::same(3.0);
    v.window_shadow = egui::epaint::Shadow {
        offset: egui::vec2(0.0, 4.0),
        blur: 16.0,
        spread: 0.0,
        color: Color32::from_black_alpha(if dark { 120 } else { 40 }),
    };
    v.popup_shadow = egui::epaint::Shadow {
        offset: egui::vec2(0.0, 2.0),
        blur: 8.0,
        spread: 0.0,
        color: Color32::from_black_alpha(if dark { 100 } else { 30 }),
    };
    v.selection.bg_fill = ACCENT().linear_multiply(0.45);
    v.slider_trailing_fill = true;
    // selected text sits on the accent tint: in dark mode a lighter blue keeps it readable
    v.selection.stroke = Stroke::new(
        1.0_f32,
        if dark {
            Color32::from_rgb(170, 210, 255)
        } else {
            ACCENT()
        },
    );
    v.hyperlink_color = ACCENT();
    v.override_text_color = None;
    let r = Rounding::same(3.0);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.rounding = r;
    }
    v.widgets.noninteractive.bg_fill = PANEL();
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE());
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT());
    v.widgets.noninteractive.weak_bg_fill = PANEL();
    // bg_fill is the slider rail and checkbox box (buttons use weak_bg_fill): keep it visible on cards
    v.widgets.inactive.bg_fill = LINE();
    v.widgets.inactive.weak_bg_fill = CARD();
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, LINE());
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT());
    v.widgets.hovered.bg_fill = LINE();
    v.widgets.hovered.weak_bg_fill = CARD_HI();
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT());
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT());
    v.widgets.active.bg_fill = ACCENT();
    v.widgets.active.weak_bg_fill = ACCENT();
    // `strong()` text uses the active colour, so it must be readable on panels
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT());
    v.widgets.open.weak_bg_fill = CARD_HI();
    ctx.set_visuals(v);

    let mut style = (*ctx.style()).clone();
    let base = if compact { 12.5 } else { 13.5 };
    style.text_styles = [
        (
            TextStyle::Heading,
            FontId::new(base + 5.0, FontFamily::Proportional),
        ),
        (TextStyle::Body, FontId::new(base, FontFamily::Proportional)),
        (
            TextStyle::Button,
            FontId::new(base, FontFamily::Proportional),
        ),
        (
            TextStyle::Small,
            FontId::new(base - 2.0, FontFamily::Proportional),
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
    style.spacing.button_padding = egui::vec2(10.0, if compact { 3.0 } else { 5.0 });
    style.spacing.interact_size.y = if compact { 22.0 } else { 26.0 };
    style.spacing.slider_width = 200.0;
    // text isn't selectable: clicks (and right-clicks) go to the message or card under it;
    // "Copy text" is in their menus
    style.interaction.selectable_labels = false;
    ctx.set_style(style);
}

/// Uses Segoe UI from Windows itself when available: native look, zero bytes in the binary.
/// Also sets up a "bold" family (Segoe UI Bold, or the system's bold sans) for formatted text.
pub fn install_system_font(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let read = |p: &std::path::Path| std::fs::read(p).ok();
    #[cfg(windows)]
    let bold = {
        let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        let f = std::path::Path::new(&dir).join("Fonts");
        if let Some(bytes) = read(&f.join("segoeui.ttf")) {
            fonts
                .font_data
                .insert("segoe".into(), egui::FontData::from_owned(bytes));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "segoe".into());
            // symbols and emoji (arrows, reactions) as fallbacks
            for (name, file) in [
                ("segoe-sym", "seguisym.ttf"),
                ("segoe-emoji", "seguiemj.ttf"),
            ] {
                if let Some(b) = read(&f.join(file)) {
                    fonts
                        .font_data
                        .insert(name.into(), egui::FontData::from_owned(b));
                    fonts
                        .families
                        .entry(FontFamily::Proportional)
                        .or_default()
                        .push(name.into());
                }
            }
        }
        read(&f.join("segoeuib.ttf"))
    };
    #[cfg(not(windows))]
    let bold = [
        "/usr/share/fonts/truetype/ubuntu/Ubuntu-B.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
    ]
    .iter()
    .find_map(|p| read(std::path::Path::new(p)));
    let mut fam: Vec<String> = vec![];
    if let Some(b) = bold {
        fonts
            .font_data
            .insert("bold".into(), egui::FontData::from_owned(b));
        fam.push("bold".into());
    }
    // fall back to the normal face (and its emoji) for anything the bold face lacks
    fam.extend(
        fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default(),
    );
    fonts.families.insert(FontFamily::Name("bold".into()), fam);
    ctx.set_fonts(fonts);
}

fn native_ppp(ctx: &egui::Context) -> f32 {
    ctx.input(|i| i.viewport().native_pixels_per_point)
        .unwrap_or(1.0)
}

/// Stable colour derived from a string (avatar).
pub fn hash_color(s: &str) -> Color32 {
    let mut h: u32 = 2166136261;
    for b in s.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    let hue = (h % 360) as f32 / 360.0;
    let c = egui::ecolor::Hsva::new(hue, 0.55, if is_dark() { 0.85 } else { 0.62 }, 1.0);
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

/// Round avatar with an animated ring while talking.
#[allow(dead_code)]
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
            GREEN().linear_multiply(0.18 + 0.12 * pulse),
        );
        p.circle_stroke(c, r, Stroke::new(2.0_f32, GREEN()));
        ui.ctx().request_repaint();
    }
    let col = hash_color(seed);
    p.circle_filled(c, r - if talking { 2.5 } else { 0.0 }, col);
    p.text(
        c,
        egui::Align2::CENTER_CENTER,
        initials(name),
        FontId::proportional(size * 0.38),
        Color32::WHITE,
    );
    let _ = accent;
    resp
}

/// Icon button (toolbar).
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
    // muted mic / speakers: a solid red button, impossible to miss
    let solid = danger && active;
    let fill = if solid {
        if hovered {
            RED().linear_multiply(0.85)
        } else {
            RED()
        }
    } else if danger {
        RED().linear_multiply(if hovered { 0.35 } else { 0.22 })
    } else if active {
        accent.linear_multiply(if hovered { 0.55 } else { 0.4 })
    } else if hovered {
        CARD_HI()
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, Rounding::same(3.0), fill);
    let col = if solid {
        Color32::WHITE
    } else if danger {
        RED()
    } else if active || hovered {
        Color32::WHITE
    } else {
        DIM()
    };
    super::icons::paint(ui.painter(), rect.shrink(8.0), icon, col);
    resp.on_hover_text(tip)
}

/// Segmented "pill" options (like the resolution picker), sized to fit.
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
                .layout_no_wrap(l.to_string(), font.clone(), TEXT())
                .size()
                .x
                + 22.0
        })
        .collect();
    let total: f32 =
        widths.iter().sum::<f32>() + 6.0 + 2.0 * (options.len().saturating_sub(1)) as f32;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(total, 32.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, Rounding::same(4.0), CARD());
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
            ui.painter().rect_filled(r, Rounding::same(3.0), accent);
        } else if resp.hovered() {
            ui.painter().rect_filled(r, Rounding::same(3.0), CARD_HI());
        }
        ui.painter().text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            *label,
            font.clone(),
            if sel { Color32::WHITE } else { DIM() },
        );
        if resp.clicked() && !sel {
            *value = *v;
            changed = true;
        }
        x += w + 2.0;
    }
    changed
}

/// iOS-style toggle switch.
pub fn toggle(ui: &mut egui::Ui, on: &mut bool, accent: Color32) -> egui::Response {
    let size = egui::vec2(40.0, 22.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let bg = egui::lerp(egui::Rgba::from(CARD_HI())..=egui::Rgba::from(accent), t);
    ui.painter()
        .rect_filled(rect, Rounding::same(4.0), Color32::from(bg));
    let x = egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, t);
    ui.painter()
        .circle_filled(egui::pos2(x, rect.center().y), 8.0, Color32::WHITE);
    resp
}

/// Settings row: title + description on the left, control on the right.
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
                    ui.add(egui::Label::new(egui::RichText::new(title).color(TEXT())).wrap());
                    if !desc.is_empty() {
                        ui.add(
                            egui::Label::new(egui::RichText::new(desc).small().color(DIM())).wrap(),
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
        .fill(CARD())
        .rounding(Rounding::same(4.0))
        .stroke(Stroke::new(1.0_f32, LINE()))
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

/// Level meter with a threshold marker.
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
    p.rect_filled(rect, Rounding::same(4.0), CARD());
    let norm = |d: f32| ((d + 70.0) / 70.0).clamp(0.0, 1.0);
    let mut fill = rect;
    fill.set_width(rect.width() * norm(db));
    p.rect_filled(
        fill,
        Rounding::same(4.0),
        if active {
            GREEN()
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
            Stroke::new(2.0_f32, AMBER()),
        );
    }
}

/// Small "back" chevron button (drawn, so it does not depend on the font having arrows).
pub fn back_button(ui: &mut egui::Ui, tip: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(r, egui::Rounding::same(4.0), CARD_HI());
    }
    let c = r.center();
    let col = if resp.hovered() { TEXT() } else { DIM() };
    let s = egui::Stroke::new(2.0_f32, col);
    ui.painter()
        .line_segment([c + egui::vec2(3.0, -6.0), c + egui::vec2(-3.0, 0.0)], s);
    ui.painter()
        .line_segment([c + egui::vec2(-3.0, 0.0), c + egui::vec2(3.0, 6.0)], s);
    resp.on_hover_text(tip)
}
