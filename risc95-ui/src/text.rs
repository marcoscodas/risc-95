//! Text with fontdue: integer pen positions, cached glyphs, a mild coverage curve.

use crate::theme::Rgb;
use crate::widgets::blend_px;
use fontdue::{Font, FontSettings};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;
use tiny_skia::Pixmap;

static REGULAR: &[u8] = include_bytes!("../assets/DejaVuSans.ttf");
static BOLD: &[u8] = include_bytes!("../assets/DejaVuSans-Bold.ttf");

fn font(bold: bool) -> &'static Font {
    static R: OnceLock<Font> = OnceLock::new();
    static B: OnceLock<Font> = OnceLock::new();
    let (cell, data) = if bold { (&B, BOLD) } else { (&R, REGULAR) };
    cell.get_or_init(|| Font::from_bytes(data, FontSettings::default()).expect("embedded font"))
}

struct Glyph {
    xmin: i32,
    ymin: i32,
    w: usize,
    h: usize,
    advance: i32,
    cov: Vec<u8>,
}

type Key = (char, u32, bool);

thread_local! {
    static CACHE: RefCell<HashMap<Key, Rc<Glyph>>> = RefCell::new(HashMap::new());
}

// Boosts mid coverage a little so small text reads darker and crisper.
fn curve(c: u8) -> u8 {
    static LUT: OnceLock<[u8; 256]> = OnceLock::new();
    let lut = LUT.get_or_init(|| {
        let mut t = [0u8; 256];
        for (i, v) in t.iter_mut().enumerate() {
            let x = i as f32 / 255.0;
            *v = (x.powf(0.72) * 255.0 + 0.5).min(255.0) as u8;
        }
        t
    });
    lut[c as usize]
}

fn glyph(c: char, size: f32, bold: bool) -> Rc<Glyph> {
    CACHE.with(|cache| {
        let key = (c, size.to_bits(), bold);
        if let Some(g) = cache.borrow().get(&key) {
            return g.clone();
        }
        let (m, cov) = font(bold).rasterize(c, size);
        let g = Rc::new(Glyph {
            xmin: m.xmin,
            ymin: m.ymin,
            w: m.width,
            h: m.height,
            advance: m.advance_width.round() as i32,
            cov,
        });
        cache.borrow_mut().insert(key, g.clone());
        g
    })
}

fn ascent(size: f32, bold: bool) -> i32 {
    font(bold)
        .horizontal_line_metrics(size)
        .map_or(size.round() as i32, |m| m.ascent.round() as i32)
}

/// Height of one line of text in pixels.
pub fn line_height(size: f32) -> i32 {
    match font(false).horizontal_line_metrics(size) {
        Some(m) => (m.ascent.round() - m.descent.round()) as i32,
        None => size.round() as i32,
    }
}

fn measure_with(text: &str, size: f32, bold: bool) -> i32 {
    text.chars().filter(|c| !c.is_control()).map(|c| glyph(c, size, bold).advance).sum()
}

fn draw_with(pm: &mut Pixmap, x: i32, y: i32, text: &str, size: f32, bold: bool, color: Rgb) {
    let base = y + ascent(size, bold);
    let mut pen = x;
    for ch in text.chars().filter(|c| !c.is_control()) {
        let g = glyph(ch, size, bold);
        let top = base - g.ymin - g.h as i32;
        for row in 0..g.h {
            for col in 0..g.w {
                let c = g.cov[row * g.w + col];
                if c > 0 {
                    blend_px(pm, pen + g.xmin + col as i32, top + row as i32, color, curve(c));
                }
            }
        }
        pen += g.advance;
    }
}

pub fn measure(text: &str, size: f32) -> i32 {
    measure_with(text, size, false)
}

pub fn measure_bold(text: &str, size: f32) -> i32 {
    measure_with(text, size, true)
}

/// Draws text with its top at y.
pub fn draw(pm: &mut Pixmap, x: i32, y: i32, text: &str, size: f32, color: Rgb) {
    draw_with(pm, x, y, text, size, false, color);
}

pub fn draw_bold(pm: &mut Pixmap, x: i32, y: i32, text: &str, size: f32, color: Rgb) {
    draw_with(pm, x, y, text, size, true, color);
}

/// Shortens text with an ellipsis so it fits max_w pixels.
pub fn fit(text: &str, size: f32, bold: bool, max_w: i32) -> String {
    if measure_with(text, size, bold) <= max_w {
        return text.to_string();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let s: String = chars.iter().collect::<String>() + "…";
        if measure_with(&s, size, bold) <= max_w {
            return s;
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measure_grows_with_text() {
        assert!(measure("Hello", 13.0) > measure("Hel", 13.0));
        assert!(measure_bold("Hello", 13.0) >= measure("Hello", 13.0));
    }

    #[test]
    fn fit_truncates() {
        let s = fit("A very long window title indeed", 13.0, false, 80);
        assert!(s.ends_with('…'));
        assert!(measure(&s, 13.0) <= 80);
        assert_eq!(fit("ok", 13.0, false, 80), "ok");
    }
}
