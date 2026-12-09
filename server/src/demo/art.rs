//! Pictures for the demo server, drawn here so nothing has to be downloaded:
//! banners, cards, group icons and profile photos.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use image::{imageops, Rgba, RgbaImage};

const FONT: &[u8] = include_bytes!("../../assets/demo/Poppins-Bold.ttf");
const MASCOT: &[u8] = include_bytes!("../../assets/demo/mascot.png");

pub type Rgb = [u8; 3];

fn font() -> FontRef<'static> {
    FontRef::try_from_slice(FONT).expect("demo font")
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8)
}

/// Paints `c` over the pixel with coverage `a` (0..1).
fn blend(img: &mut RgbaImage, x: i32, y: i32, c: Rgb, a: f32) {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 || a <= 0.0 {
        return;
    }
    let p = img.get_pixel_mut(x as u32, y as u32);
    let a = a.min(1.0);
    for i in 0..3 {
        p.0[i] = (p.0[i] as f32 * (1.0 - a) + c[i] as f32 * a).round() as u8;
    }
    p.0[3] = p.0[3].max((a * 255.0) as u8);
}

/// A diagonal gradient with soft light spots and a fine diagonal line pattern.
fn backdrop(w: u32, h: u32, c1: Rgb, c2: Rgb, seed: u32) -> RgbaImage {
    let mut img = RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let t = (x as f32 / w as f32) * 0.65 + (y as f32 / h as f32) * 0.35;
            let mut c = mix(c1, c2, t);
            // thin diagonal stripes, very faint
            if (x + y) % 26 < 2 {
                c = mix(c, [255, 255, 255], 0.035);
            }
            img.put_pixel(x, y, Rgba([c[0], c[1], c[2], 255]));
        }
    }
    // soft "bokeh" circles
    let mut r = seed.wrapping_mul(2654435761).max(1);
    let mut next = || {
        r ^= r << 13;
        r ^= r >> 17;
        r ^= r << 5;
        r
    };
    let spots = 7;
    for _ in 0..spots {
        let cx = (next() % w) as f32;
        let cy = (next() % h) as f32;
        let rad = (h as f32) * (0.25 + (next() % 100) as f32 / 140.0);
        let strength = 0.06 + (next() % 100) as f32 / 1200.0;
        let (x0, x1) = ((cx - rad).max(0.0) as i32, (cx + rad).min(w as f32) as i32);
        let (y0, y1) = ((cy - rad).max(0.0) as i32, (cy + rad).min(h as f32) as i32);
        for y in y0..y1 {
            for x in x0..x1 {
                let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt() / rad;
                if d < 1.0 {
                    blend(&mut img, x, y, [255, 255, 255], strength * (1.0 - d * d));
                }
            }
        }
    }
    // darker towards the bottom so text stays readable
    for y in 0..h {
        let a = (y as f32 / h as f32).powi(2) * 0.35;
        for x in 0..w {
            blend(&mut img, x as i32, y as i32, [0, 0, 0], a);
        }
    }
    img
}

/// Width of a line of text at `size` px.
fn text_width(f: &FontRef, size: f32, s: &str) -> f32 {
    let sf = f.as_scaled(PxScale::from(size));
    let mut w = 0.0;
    let mut prev = None;
    for ch in s.chars() {
        let g = sf.glyph_id(ch);
        if let Some(p) = prev {
            w += sf.kern(p, g);
        }
        w += sf.h_advance(g);
        prev = Some(g);
    }
    w
}

/// Draws one line of text with its top-left at (x, y).
fn text(img: &mut RgbaImage, f: &FontRef, size: f32, x: f32, y: f32, c: Rgb, alpha: f32, s: &str) {
    let sf = f.as_scaled(PxScale::from(size));
    let mut pen = x;
    let mut prev = None;
    for ch in s.chars() {
        let gid = sf.glyph_id(ch);
        if let Some(p) = prev {
            pen += sf.kern(p, gid);
        }
        let g = gid.with_scale_and_position(size, ab_glyph::point(pen, y + sf.ascent()));
        if let Some(o) = f.outline_glyph(g) {
            let b = o.px_bounds();
            o.draw(|gx, gy, cov| {
                blend(
                    img,
                    b.min.x as i32 + gx as i32,
                    b.min.y as i32 + gy as i32,
                    c,
                    cov * alpha,
                )
            });
        }
        pen += sf.h_advance(gid);
        prev = Some(gid);
    }
}

/// Text with a soft shadow under it.
fn text_shadowed(img: &mut RgbaImage, f: &FontRef, size: f32, x: f32, y: f32, s: &str) {
    let o = (size / 18.0).max(1.5);
    text(img, f, size, x + o, y + o, [0, 0, 0], 0.35, s);
    text(img, f, size, x, y, [255, 255, 255], 1.0, s);
}

/// Text made to fit `max_w`: the size shrinks until it does.
fn fit(f: &FontRef, mut size: f32, max_w: f32, s: &str) -> f32 {
    while size > 10.0 && text_width(f, size, s) > max_w {
        size -= 2.0;
    }
    size
}

fn mascot(size: u32) -> RgbaImage {
    let m = image::load_from_memory(MASCOT).expect("mascot").to_rgba8();
    imageops::resize(&m, size, size, imageops::FilterType::Lanczos3)
}

fn jpeg(img: &RgbaImage) -> Vec<u8> {
    let rgb = image::DynamicImage::ImageRgba8(img.clone()).to_rgb8();
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88);
    enc.encode_image(&rgb).expect("jpeg");
    out
}

fn png(img: &RgbaImage) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .expect("png");
    out.into_inner()
}

/// Soft flowing lines across the picture (banners without text).
fn waves(img: &mut RgbaImage, seed: u32) {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let phase = (seed % 628) as f32 / 100.0;
    for k in 0..9 {
        let base = h * (0.15 + k as f32 * 0.1);
        let amp = h * (0.06 + (k % 3) as f32 * 0.03);
        let freq = 1.5 + (k % 4) as f32 * 0.6;
        let alpha = 0.05 + (k % 3) as f32 * 0.035;
        for x in 0..w as i32 {
            let t = x as f32 / w;
            let y = base + amp * (std::f32::consts::TAU * freq * t + phase + k as f32).sin();
            for dy in -2i32..=2 {
                let a = alpha * (1.0 - dy.abs() as f32 / 3.0);
                blend(img, x, y as i32 + dy, [255, 255, 255], a);
            }
        }
    }
}

/// A wide banner: title, a line under it and (optionally) the monkey on the right.
pub fn banner(
    w: u32,
    h: u32,
    title: &str,
    subtitle: &str,
    c1: Rgb,
    c2: Rgb,
    monkey: bool,
) -> Vec<u8> {
    let seed = title
        .bytes()
        .fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    let mut img = backdrop(w, h, c1, c2, seed);
    let f = font();
    let pad = h as f32 * 0.14;
    let mut text_w = w as f32 - pad * 2.0;
    if monkey {
        let ms = (h as f32 * 0.86) as u32;
        let mut m = mascot(ms);
        // a little see-through so it sits in the picture
        for p in m.pixels_mut() {
            p.0[3] = (p.0[3] as f32 * 0.92) as u8;
        }
        let x = w as i64 - ms as i64 - (pad * 0.6) as i64;
        imageops::overlay(&mut img, &m, x, ((h - ms) / 2) as i64);
        text_w -= ms as f32;
    }
    if title.is_empty() {
        waves(&mut img, seed);
        return jpeg(&img);
    }
    let ts = fit(&f, h as f32 * 0.28, text_w, title);
    let ss = fit(&f, h as f32 * 0.11, text_w, subtitle);
    let total = ts * 1.1 + if subtitle.is_empty() { 0.0 } else { ss * 1.5 };
    let y = (h as f32 - total) / 2.0;
    text_shadowed(&mut img, &f, ts, pad, y, title);
    // accent line
    let ly = (y + ts * 1.12) as i32;
    for yy in ly..ly + (h as i32 / 60).max(3) {
        for xx in pad as i32..(pad + ts * 1.6) as i32 {
            blend(&mut img, xx, yy, [255, 255, 255], 0.85);
        }
    }
    if !subtitle.is_empty() {
        text(
            &mut img,
            &f,
            ss,
            pad,
            y + ts * 1.1 + ss * 0.45,
            [255, 255, 255],
            0.88,
            subtitle,
        );
    }
    jpeg(&img)
}

/// A 16:9 picture for announcements, forum posts and chat.
pub fn card(title: &str, subtitle: &str, c1: Rgb, c2: Rgb) -> Vec<u8> {
    banner(960, 540, title, subtitle, c1, c2, true)
}

/// A big wallpaper (for the file room).
pub fn wallpaper() -> Vec<u8> {
    let (w, h) = (1920, 1080);
    let mut img = backdrop(w, h, [255, 122, 0], [120, 20, 60], 99);
    let f = font();
    let m = mascot(520);
    imageops::overlay(&mut img, &m, ((w - 520) / 2) as i64, 170);
    let t = "SPEAK2MUCH";
    let s = 150.0;
    let tw = text_width(&f, s, t);
    text_shadowed(&mut img, &f, s, (w as f32 - tw) / 2.0, 720.0, t);
    let sub = "talk more · lag less";
    let tw = text_width(&f, 48.0, sub);
    text(
        &mut img,
        &f,
        48.0,
        (w as f32 - tw) / 2.0,
        920.0,
        [255, 255, 255],
        0.85,
        sub,
    );
    jpeg(&img)
}

/// A round badge with a letter (group icons; small PNG).
pub fn badge(letter: &str, c: Rgb, size: u32) -> Vec<u8> {
    let mut img = RgbaImage::new(size, size);
    let r = size as f32 / 2.0;
    let light = mix(c, [255, 255, 255], 0.35);
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = (x as f32 + 0.5 - r, y as f32 + 0.5 - r);
            let d = (dx * dx + dy * dy).sqrt();
            let cov = (r - d).clamp(0.0, 1.0);
            if cov > 0.0 {
                let t = (y as f32 / size as f32) * 0.9;
                let col = mix(light, c, t);
                img.put_pixel(x, y, Rgba([col[0], col[1], col[2], (cov * 255.0) as u8]));
            }
        }
    }
    let f = font();
    let s = size as f32
        * if letter.chars().count() > 1 {
            0.42
        } else {
            0.58
        };
    let tw = text_width(&f, s, letter);
    let sf = f.as_scaled(PxScale::from(s));
    let th = sf.ascent() - sf.descent();
    text(
        &mut img,
        &f,
        s,
        (size as f32 - tw) / 2.0,
        (size as f32 - th) / 2.0 - s * 0.04,
        [255, 255, 255],
        1.0,
        letter,
    );
    png(&img)
}

/// A profile photo: initials on a gradient.
pub fn avatar(initials: &str, c1: Rgb, c2: Rgb) -> Vec<u8> {
    let size = 160;
    let seed = initials.bytes().map(|b| b as u32).sum::<u32>();
    let mut img = backdrop(size, size, c1, c2, seed);
    let f = font();
    let s = 70.0;
    let tw = text_width(&f, s, initials);
    let sf = f.as_scaled(PxScale::from(s));
    let th = sf.ascent() - sf.descent();
    text_shadowed(
        &mut img,
        &f,
        s,
        (size as f32 - tw) / 2.0,
        (size as f32 - th) / 2.0,
        initials,
    );
    jpeg(&img)
}

/// The demo builder's profile photo (the monkey, small).
pub fn logo_small() -> Vec<u8> {
    let mut img = backdrop(160, 160, [255, 140, 0], [200, 40, 60], 3);
    let m = mascot(136);
    imageops::overlay(&mut img, &m, 12, 14);
    jpeg(&img)
}

/// The server logo: the monkey on a warm round background.
pub fn logo() -> Vec<u8> {
    let size = 512;
    let mut img = backdrop(size, size, [255, 140, 0], [200, 40, 60], 3);
    let m = mascot(430);
    imageops::overlay(&mut img, &m, 41, 50);
    png(&img)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_fit_the_limits() {
        let b = banner(
            1200,
            400,
            "Gaming",
            "Squads, ranked and chill",
            [30, 90, 220],
            [140, 40, 200],
            true,
        );
        assert!(b.len() < 2 * 1024 * 1024);
        assert!(badge("V", [230, 170, 20], 64).len() < 64 * 1024);
        assert!(avatar("AN", [255, 90, 120], [120, 60, 220]).len() < 128 * 1024);
        assert!(logo().len() < 1024 * 1024);
        assert!(wallpaper().len() < 3 * 1024 * 1024);
        assert!(
            image::load_from_memory(&card("Patch notes", "v0.19", [0, 0, 0], [9, 9, 9])).is_ok()
        );
    }
}
