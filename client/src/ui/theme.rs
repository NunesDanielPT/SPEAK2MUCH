//! Theme: Adobe-style greys (light and dark) with blue as the only accent.

use eframe::egui::{self, Color32, FontFamily, FontId, Rounding, Stroke, TextStyle, Visuals};
use std::sync::atomic::{AtomicU8, Ordering};

pub use crate::config::ThemeKind;

static THEME: AtomicU8 = AtomicU8::new(1);

pub fn kind() -> ThemeKind {
    match THEME.load(Ordering::Relaxed) {
        0 => ThemeKind::Light,
        2 => ThemeKind::Midnight,
        3 => ThemeKind::Speak2much,
        4 => ThemeKind::BabyLady,
        _ => ThemeKind::Dark,
    }
}

pub fn is_dark() -> bool {
    !matches!(kind(), ThemeKind::Light | ThemeKind::BabyLady)
}

/// A colour with one value per theme: light, dark, midnight, SPEAK2MUCH, Baby Lady.
macro_rules! colour4 {
    ($name:ident, $light:expr, $dark:expr, $mid:expr, $brand:expr, $baby:expr) => {
        #[allow(non_snake_case)]
        #[inline]
        pub fn $name() -> Color32 {
            let c = match kind() {
                ThemeKind::Light => $light,
                ThemeKind::Dark => $dark,
                ThemeKind::Midnight => $mid,
                ThemeKind::Speak2much => $brand,
                ThemeKind::BabyLady => $baby,
            };
            Color32::from_rgb(c.0, c.1, c.2)
        }
    };
}

/// A colour that only changes between light and the dark themes.
macro_rules! colour {
    ($name:ident, $dark:expr, $light:expr) => {
        colour4!($name, $light, $dark, $dark, $dark, $light);
    };
}

// window background · panels · raised surfaces · hover · hairlines
// (light is a soft grey, not white; midnight is near black; SPEAK2MUCH is warm dark brown)
colour4!(
    BG_SOLID,
    (226, 228, 232),
    (30, 30, 30),
    (8, 8, 10),
    (16, 11, 10),
    (252, 238, 244)
);
colour4!(
    PANEL_SOLID,
    (238, 239, 242),
    (37, 37, 38),
    (14, 14, 16),
    (24, 16, 14),
    (255, 245, 249)
);

/// Window background; see-through in the SPEAK2MUCH theme so its backdrop shows.
#[allow(non_snake_case)]
pub fn BG() -> Color32 {
    let c = BG_SOLID();
    if kind() == ThemeKind::Speak2much {
        Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 150)
    } else {
        c
    }
}

/// Panels; slightly see-through in the SPEAK2MUCH theme.
#[allow(non_snake_case)]
pub fn PANEL() -> Color32 {
    let c = PANEL_SOLID();
    if kind() == ThemeKind::Speak2much {
        Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 190)
    } else {
        c
    }
}
colour4!(
    CARD,
    (230, 232, 236),
    (45, 45, 45),
    (21, 21, 24),
    (36, 24, 20),
    (253, 234, 242)
);
colour4!(
    CARD_HI,
    (217, 220, 226),
    (56, 56, 56),
    (31, 31, 35),
    (52, 34, 27),
    (248, 220, 233)
);
colour4!(
    LINE,
    (200, 203, 210),
    (58, 58, 58),
    (36, 36, 41),
    (68, 44, 34),
    (238, 196, 214)
);
// text
colour4!(
    TEXT,
    (30, 32, 36),
    (227, 227, 227),
    (222, 222, 226),
    (244, 234, 222),
    (88, 42, 64)
);
colour4!(
    DIM,
    (88, 92, 100),
    (172, 172, 172),
    (160, 160, 168),
    (200, 172, 146),
    (146, 96, 120)
);
colour4!(
    FAINT,
    (128, 132, 140),
    (130, 130, 130),
    (114, 114, 122),
    (148, 120, 98),
    (186, 146, 166)
);
// accent (selection, focus, primary buttons) and states
colour4!(
    ACCENT,
    (20, 108, 220),
    (55, 142, 240),
    (70, 150, 255),
    (226, 62, 56),
    (231, 103, 157)
);
colour!(GREEN, (51, 171, 132), (45, 157, 120));
colour!(RED, (227, 72, 80), (215, 55, 63));
colour4!(
    AMBER,
    (199, 122, 10),
    (232, 163, 61),
    (232, 163, 61),
    (236, 178, 104),
    (214, 140, 70)
);
colour4!(
    CYAN,
    (20, 108, 220),
    (55, 142, 240),
    (70, 150, 255),
    (236, 178, 104),
    (160, 120, 220)
);
colour4!(
    ME_BUBBLE,
    (212, 228, 250),
    (29, 63, 102),
    (16, 44, 82),
    (96, 30, 26),
    (251, 214, 231)
);
colour4!(
    ACCENT_BG,
    (214, 229, 250),
    (34, 52, 74),
    (17, 32, 54),
    (72, 28, 24),
    (252, 224, 238)
);

#[derive(Clone, Copy)]
pub struct Palette {
    pub accent: Color32,
}

impl Palette {
    pub fn current() -> Self {
        Self { accent: ACCENT() }
    }
}

pub fn apply(ctx: &egui::Context, theme: ThemeKind, scale: f32, compact: bool) {
    THEME.store(theme as u8, Ordering::Relaxed);
    let dark = is_dark();
    ctx.set_pixels_per_point(scale.clamp(0.75, 2.0) * native_ppp(ctx));
    let mut v = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    v.panel_fill = PANEL();
    v.window_fill = PANEL_SOLID();
    v.extreme_bg_color = if dark {
        Color32::from_rgb(26, 26, 26)
    } else {
        Color32::WHITE
    };
    v.faint_bg_color = CARD();
    v.window_stroke = Stroke::new(1.0_f32, LINE());
    v.window_rounding = Rounding::same(8.0);
    v.menu_rounding = Rounding::same(6.0);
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
    let touch = crate::mobile();
    let base = if touch {
        15.5
    } else if compact {
        13.0
    } else {
        14.5
    };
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
    // text can be selected and copied; right-click menus are opened by rect (see rect_context_menu)
    style.interaction.selectable_labels = true;
    if touch {
        // fingers, not a mouse: bigger targets, and dragging scrolls instead of selecting text
        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
        style.spacing.button_padding = egui::vec2(14.0, 9.0);
        style.spacing.interact_size = egui::vec2(44.0, 40.0);
        style.spacing.icon_width = 22.0;
        style.spacing.slider_width = 160.0;
        style.spacing.scroll.bar_width = 6.0;
        style.interaction.selectable_labels = false;
    }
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
    let size = egui::vec2(44.0, 24.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let p = ui.painter();
    let r = rect.height() / 2.0;
    // the track: a soft pill, a touch darker at the top (sunk in)
    let off = if is_dark() { CARD_HI() } else { LINE() };
    let bg = Color32::from(egui::lerp(
        egui::Rgba::from(off)..=egui::Rgba::from(accent),
        t,
    ));
    p.rect_filled(rect, Rounding::same(r), bg);
    p.rect_filled(
        egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), rect.top() + 3.0))
            .shrink2(egui::vec2(r * 0.6, 0.0)),
        Rounding::same(1.5),
        Color32::from_black_alpha(18),
    );
    if resp.hovered() {
        p.rect_stroke(
            rect.expand(1.5),
            Rounding::same(r + 1.5),
            Stroke::new(1.5_f32, accent.gamma_multiply(0.35)),
        );
    }
    // the knob, lifted by a small shadow
    let x = egui::lerp(rect.left() + r..=rect.right() - r, t);
    let c = egui::pos2(x, rect.center().y);
    p.circle_filled(
        c + egui::vec2(0.0, 1.5),
        r - 2.0,
        Color32::from_black_alpha(45),
    );
    p.circle_filled(
        c + egui::vec2(0.0, 0.7),
        r - 2.4,
        Color32::from_black_alpha(30),
    );
    p.circle_filled(c, r - 3.0, Color32::WHITE);
    resp
}

/// Settings row: title + description on the left, control on the right.
pub fn setting_row(ui: &mut egui::Ui, title: &str, desc: &str, add: impl FnOnce(&mut egui::Ui)) {
    let w = ui.available_width();
    // narrow (phones): the text above, the control under it
    if w < 460.0 {
        ui.add(egui::Label::new(egui::RichText::new(title).color(TEXT())).wrap());
        if !desc.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(desc).small().color(DIM())).wrap());
        }
        ui.horizontal_wrapped(add);
        ui.add_space(12.0);
        return;
    }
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
        .rounding(Rounding::same(8.0))
        .stroke(Stroke::new(1.0_f32, LINE()))
        .shadow(card_shadow())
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

/// The soft shadow under cards and panels (deeper on dark themes).
pub fn card_shadow() -> egui::epaint::Shadow {
    egui::epaint::Shadow {
        offset: egui::vec2(0.0, 3.0),
        blur: 12.0,
        spread: 0.0,
        color: Color32::from_black_alpha(if is_dark() { 90 } else { 22 }),
    }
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

/// SPEAK2MUCH theme: a warm gradient, a fine grain and the monkey, big and faint,
/// painted over the panels (under windows and pop-ups).
pub fn paint_backdrop(
    ctx: &egui::Context,
    mascot: Option<&egui::TextureHandle>,
    grain: &mut Option<egui::TextureHandle>,
) {
    if kind() != ThemeKind::Speak2much {
        return;
    }
    let r = ctx.screen_rect();
    // on the background layer, before the panels: they're see-through in this theme
    let p = ctx.layer_painter(egui::LayerId::background());
    p.rect_filled(r, 0.0, BG_SOLID());
    // diagonal glow: red from the top left, tan from the bottom right
    let mut m = egui::Mesh::default();
    let red = Color32::from_rgba_unmultiplied(226, 62, 56, 70);
    let tan = Color32::from_rgba_unmultiplied(232, 170, 104, 40);
    let none = Color32::TRANSPARENT;
    m.colored_vertex(r.left_top(), red);
    m.colored_vertex(r.right_top(), none);
    m.colored_vertex(r.right_bottom(), tan);
    m.colored_vertex(r.left_bottom(), none);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(m);
    // the monkey, large and faint, coming in from the bottom right
    if let Some(t) = mascot {
        let h = r.height() * 0.95;
        let sz = t.size_vec2();
        let w = h * sz.x / sz.y.max(1.0);
        let rect = egui::Rect::from_min_size(
            egui::pos2(r.right() - w * 0.78, r.bottom() - h * 0.86),
            egui::vec2(w, h),
        );
        p.image(
            t.id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::from_white_alpha(32),
        );
    }
    // fine grain (a small noise tile repeated over the window)
    let g = grain.get_or_insert_with(|| {
        let n = 96usize;
        let mut seed: u32 = 0x5eed_1234;
        let mut px = Vec::with_capacity(n * n);
        for _ in 0..n * n {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let a = (seed % 26) as u8;
            px.push(Color32::from_rgba_unmultiplied(255, 236, 220, a));
        }
        let img = egui::ColorImage {
            size: [n, n],
            pixels: px,
        };
        let opts = egui::TextureOptions {
            wrap_mode: egui::TextureWrapMode::Repeat,
            ..egui::TextureOptions::NEAREST
        };
        ctx.load_texture("s2m_grain", img, opts)
    });
    let tile = 96.0;
    p.image(
        g.id(),
        r,
        egui::Rect::from_min_max(
            egui::pos2(0.0, 0.0),
            egui::pos2(r.width() / tile, r.height() / tile),
        ),
        Color32::from_white_alpha(70),
    );
}

/// A right-click menu for an area, opened even when the click lands on selectable
/// text inside it (egui's own context menu only listens to the area's response).
pub fn rect_context_menu(resp: &egui::Response, add: impl FnOnce(&mut egui::Ui)) {
    let ctx = &resp.ctx;
    let id = resp.id.with("rect_ctx_menu");
    let pos_id = id.with("pos");
    let pass = ctx.cumulative_pass_nr();
    let pointer = ctx.input(|i| i.pointer.interact_pos());
    let over_me = pointer
        .map(|p| resp.rect.contains(p) && ctx.layer_id_at(p) == Some(resp.layer_id))
        .unwrap_or(false);
    // a long press on touch screens is the right click
    if over_me && (ctx.input(|i| i.pointer.secondary_clicked()) || resp.long_touched()) {
        let p = pointer.unwrap_or(resp.rect.center());
        ctx.data_mut(|d| d.insert_temp(pos_id, (p, pass)));
        ctx.memory_mut(|m| m.open_popup(id));
    }
    if !ctx.memory(|m| m.is_popup_open(id)) {
        return;
    }
    let (at, opened) = ctx
        .data(|d| d.get_temp::<(egui::Pos2, u64)>(pos_id))
        .unwrap_or((resp.rect.center(), 0));
    let area = egui::Area::new(id.with("area"))
        .order(egui::Order::Foreground)
        .fixed_pos(at)
        .constrain(true)
        .show(ctx, |ui| {
            egui::Frame::menu(ui.style()).show(ui, |ui| {
                ui.set_min_width(190.0);
                add(ui);
            });
        })
        .response;
    if pass == opened {
        return;
    }
    let inside = pointer.map(|p| area.rect.contains(p)).unwrap_or(false);
    let clicked = ctx.input(|i| i.pointer.any_click());
    let pressed = ctx.input(|i| i.pointer.any_pressed());
    if ctx.input(|i| i.key_pressed(egui::Key::Escape))
        || (clicked && inside)
        || (pressed && !inside)
    {
        ctx.memory_mut(|m| m.close_popup());
    }
}
