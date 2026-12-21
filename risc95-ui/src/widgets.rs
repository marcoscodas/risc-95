//! Pixel primitives: rectangles, bevels, buttons, glyphs and small drawn icons.
//! All drawing clips to the pixmap, so callers may pass rectangles that stick out.

use crate::theme::*;
use tiny_skia::Pixmap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    pub const fn right(&self) -> i32 {
        self.x + self.w
    }
    pub const fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub const fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
    pub const fn inset(&self, d: i32) -> Rect {
        Rect::new(self.x + d, self.y + d, self.w - 2 * d, self.h - 2 * d)
    }
    pub const fn translate(&self, dx: i32, dy: i32) -> Rect {
        Rect::new(self.x + dx, self.y + dy, self.w, self.h)
    }
    pub fn union(&self, o: &Rect) -> Rect {
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        Rect::new(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }
}

pub fn new_pixmap(w: i32, h: i32) -> Pixmap {
    Pixmap::new(w.max(1) as u32, h.max(1) as u32).expect("pixmap size")
}

fn offset(pm: &Pixmap, x: i32, y: i32) -> Option<usize> {
    if x < 0 || y < 0 || x >= pm.width() as i32 || y >= pm.height() as i32 {
        return None;
    }
    Some((y as usize * pm.width() as usize + x as usize) * 4)
}

pub fn put_px(pm: &mut Pixmap, x: i32, y: i32, c: Rgb) {
    if let Some(i) = offset(pm, x, y) {
        pm.data_mut()[i..i + 4].copy_from_slice(&[c.0, c.1, c.2, 255]);
    }
}

fn div255(v: u32) -> u8 {
    ((v + 127) / 255) as u8
}

/// Blends a colour with the given coverage over a premultiplied pixel.
pub fn blend_px(pm: &mut Pixmap, x: i32, y: i32, c: Rgb, cov: u8) {
    let Some(i) = offset(pm, x, y) else { return };
    let cov = cov as u32;
    let inv = 255 - cov;
    let d = &mut pm.data_mut()[i..i + 4];
    d[0] = div255(c.0 as u32 * cov + d[0] as u32 * inv);
    d[1] = div255(c.1 as u32 * cov + d[1] as u32 * inv);
    d[2] = div255(c.2 as u32 * cov + d[2] as u32 * inv);
    d[3] = div255(255 * cov + d[3] as u32 * inv);
}

pub fn fill_rect(pm: &mut Pixmap, r: Rect, c: Rgb) {
    let x0 = r.x.max(0);
    let y0 = r.y.max(0);
    let x1 = r.right().min(pm.width() as i32);
    let y1 = r.bottom().min(pm.height() as i32);
    for y in y0..y1 {
        for x in x0..x1 {
            put_px(pm, x, y, c);
        }
    }
}

pub fn hline(pm: &mut Pixmap, x: i32, y: i32, len: i32, c: Rgb) {
    fill_rect(pm, Rect::new(x, y, len, 1), c);
}

pub fn vline(pm: &mut Pixmap, x: i32, y: i32, len: i32, c: Rgb) {
    fill_rect(pm, Rect::new(x, y, 1, len), c);
}

fn lerp(a: u8, b: u8, num: i32, den: i32) -> u8 {
    (a as i32 + (b as i32 - a as i32) * num / den.max(1)) as u8
}

fn mix(a: Rgb, b: Rgb, num: i32, den: i32) -> Rgb {
    Rgb(lerp(a.0, b.0, num, den), lerp(a.1, b.1, num, den), lerp(a.2, b.2, num, den))
}

/// Left-to-right gradient; the span is the rectangle width.
pub fn gradient_h(pm: &mut Pixmap, r: Rect, from: Rgb, to: Rgb) {
    for i in 0..r.w {
        vline(pm, r.x + i, r.y, r.h, mix(from, to, i, r.w - 1));
    }
}

/// Top-to-bottom gradient.
pub fn gradient_v(pm: &mut Pixmap, r: Rect, from: Rgb, to: Rgb) {
    for i in 0..r.h {
        hline(pm, r.x, r.y + i, r.w, mix(from, to, i, r.h - 1));
    }
}

/// Checkerboard of two colours, used for the active task button.
pub fn dither(pm: &mut Pixmap, r: Rect, a: Rgb, b: Rgb) {
    for y in r.y..r.bottom() {
        for x in r.x..r.right() {
            put_px(pm, x, y, if (x + y) & 1 == 0 { a } else { b });
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bevel {
    Raised,
    Sunken,
    Pressed,
}

fn ring(pm: &mut Pixmap, r: Rect, tl: Rgb, br: Rgb) {
    if r.w <= 0 || r.h <= 0 {
        return;
    }
    hline(pm, r.x, r.y, r.w, tl);
    vline(pm, r.x, r.y, r.h, tl);
    hline(pm, r.x, r.bottom() - 1, r.w, br);
    vline(pm, r.right() - 1, r.y, r.h, br);
}

/// Draws only the 2 px bevel outline of r; the inside is left alone.
pub fn bevel_rect(pm: &mut Pixmap, r: Rect, style: Bevel) {
    let (o_tl, o_br, i_tl, i_br) = match style {
        Bevel::Raised => (LIGHT, DARKEST, HILITE, SHADOW),
        Bevel::Sunken => (SHADOW, LIGHT, DARKEST, HILITE),
        Bevel::Pressed => (DARKEST, DARKEST, SHADOW, SHADOW),
    };
    ring(pm, r, o_tl, o_br);
    ring(pm, r.inset(1), i_tl, i_br);
}

pub fn button(pm: &mut Pixmap, r: Rect, pressed: bool) {
    fill_rect(pm, r, FACE);
    bevel_rect(pm, r, if pressed { Bevel::Pressed } else { Bevel::Raised });
}

pub fn sunken_field(pm: &mut Pixmap, r: Rect, fill: Rgb) {
    fill_rect(pm, r, fill);
    bevel_rect(pm, r, Bevel::Sunken);
}

/// Etched horizontal line, 2 px tall.
pub fn separator_h(pm: &mut Pixmap, x: i32, y: i32, w: i32) {
    hline(pm, x, y, w, SHADOW);
    hline(pm, x, y + 1, w, LIGHT);
}

/// Etched vertical line, 2 px wide.
pub fn separator_v(pm: &mut Pixmap, x: i32, y: i32, h: i32) {
    vline(pm, x, y, h, SHADOW);
    vline(pm, x + 1, y, h, LIGHT);
}

/// Composites a premultiplied pixmap over pm with its top-left at x, y.
pub fn blit(pm: &mut Pixmap, x: i32, y: i32, src: &Pixmap) {
    let sw = src.width() as i32;
    for sy in 0..src.height() as i32 {
        for sx in 0..sw {
            let s = &src.data()[((sy * sw + sx) * 4) as usize..][..4];
            if s[3] == 0 {
                continue;
            }
            let Some(i) = offset(pm, x + sx, y + sy) else { continue };
            let inv = 255 - s[3] as u32;
            let d = &mut pm.data_mut()[i..i + 4];
            for k in 0..4 {
                d[k] = (s[k] as u32 + div255(d[k] as u32 * inv) as u32).min(255) as u8;
            }
        }
    }
}

/// The picture at another size, each new pixel the average of the area it covers.
pub fn scaled(src: &Pixmap, w: i32, h: i32) -> Pixmap {
    let (sw, sh) = (src.width() as usize, src.height() as usize);
    let mut pm = new_pixmap(w, h);
    let (dw, dh) = (pm.width() as usize, pm.height() as usize);
    if (sw, sh) == (dw, dh) {
        return src.clone();
    }
    let span = |i: usize, from: usize, to: usize| (i as f32 * from as f32 / to as f32, (i + 1) as f32 * from as f32 / to as f32);
    for dy in 0..dh {
        let (y0, y1) = span(dy, sh, dh);
        for dx in 0..dw {
            let (x0, x1) = span(dx, sw, dw);
            let mut acc = [0f32; 4];
            let mut total = 0f32;
            for sy in y0.floor() as usize..(y1.ceil() as usize).min(sh) {
                for sx in x0.floor() as usize..(x1.ceil() as usize).min(sw) {
                    let wy = (sy as f32 + 1.0).min(y1) - (sy as f32).max(y0);
                    let wx = (sx as f32 + 1.0).min(x1) - (sx as f32).max(x0);
                    let wgt = wx * wy;
                    for (k, a) in acc.iter_mut().enumerate() {
                        *a += src.data()[(sy * sw + sx) * 4 + k] as f32 * wgt;
                    }
                    total += wgt;
                }
            }
            if total > 0.0 {
                let o = (dy * dw + dx) * 4;
                for k in 0..4 {
                    pm.data_mut()[o + k] = (acc[k] / total + 0.5).min(255.0) as u8;
                }
            }
        }
    }
    pm
}

/// Draws something made for w x h pixels at the scale, with its top-left at x, y.
pub fn draw_scaled(pm: &mut Pixmap, (x, y): (i32, i32), (w, h): (i32, i32), s: Scale, draw: impl Fn(&mut Pixmap)) {
    let mut base = new_pixmap(w, h);
    draw(&mut base);
    blit(pm, x, y, &scaled(&base, s.px(w), s.px(h)));
}

/// A filled triangle pointing right, n wide and 2n - 1 tall.
pub fn arrow_right(pm: &mut Pixmap, x: i32, y: i32, n: i32, c: Rgb) {
    for col in 0..n {
        vline(pm, x + col, y + col, 2 * (n - col) - 1, c);
    }
}

/// A rectangle given in base sizes, in this app's pixels. Edges that touch still touch.
pub fn dp_rect(r: Rect) -> Rect {
    let (x, y) = (dp(r.x), dp(r.y));
    Rect::new(x, y, dp(r.right()) - x, dp(r.bottom()) - y)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Glyph {
    Close,
    Maximize,
    Restore,
    Minimize,
}

/// Draws a title button's glyph centred in r.
pub fn draw_glyph(pm: &mut Pixmap, r: Rect, g: Glyph, s: Scale, c: Rgb) {
    let n = s.px(if matches!(g, Glyph::Maximize | Glyph::Restore) { 9 } else { 8 });
    let (x, y) = (r.x + (r.w - n) / 2, r.y + (r.h - n) / 2);
    let (line, thick) = (s.px(1), s.px(2));
    match g {
        Glyph::Close => {
            for i in 0..n {
                for dx in 0..thick {
                    for px in [i + dx, n - 1 - i - dx] {
                        if (0..n).contains(&px) {
                            put_px(pm, x + px, y + i, c);
                        }
                    }
                }
            }
        }
        Glyph::Maximize => outline_box(pm, Rect::new(x, y, n, n), line, thick, c),
        Glyph::Restore => {
            let m = n - thick;
            fill_rect(pm, Rect::new(x + thick, y, m, thick), c);
            fill_rect(pm, Rect::new(x + n - line, y, line, m), c);
            fill_rect(pm, Rect::new(x + m, y + m - line, thick, line), c);
            outline_box(pm, Rect::new(x, y + thick, m, m), line, thick, c);
        }
        Glyph::Minimize => fill_rect(pm, Rect::new(x, y + s.px(6), s.px(7), thick), c),
    }
}

// A box with a thicker top edge, like a tiny window.
fn outline_box(pm: &mut Pixmap, r: Rect, line: i32, top: i32, c: Rgb) {
    fill_rect(pm, Rect::new(r.x, r.y, r.w, top), c);
    fill_rect(pm, Rect::new(r.x, r.bottom() - line, r.w, line), c);
    fill_rect(pm, Rect::new(r.x, r.y, line, r.h), c);
    fill_rect(pm, Rect::new(r.right() - line, r.y, line, r.h), c);
}

/// Generic application icon: a small window.
pub fn app_icon() -> Pixmap {
    let mut pm = new_pixmap(16, 16);
    fill_rect(&mut pm, Rect::new(1, 2, 14, 12), DARKEST);
    fill_rect(&mut pm, Rect::new(2, 3, 12, 10), FIELD);
    gradient_h(&mut pm, Rect::new(2, 3, 12, 3), TITLE_FROM, TITLE_TO);
    hline(&mut pm, 2, 6, 12, SHADOW);
    fill_rect(&mut pm, Rect::new(4, 8, 8, 1), SHADOW);
    fill_rect(&mut pm, Rect::new(4, 10, 6, 1), SHADOW);
    pm
}

/// Folder icon for start menu categories.
pub fn folder_icon() -> Pixmap {
    let outline = Rgb::hex(0x6b4e0e);
    let body = Rgb::hex(0xe0b44c);
    let top = Rgb::hex(0xf4d880);
    let mut pm = new_pixmap(16, 16);
    fill_rect(&mut pm, Rect::new(1, 3, 6, 3), outline);
    fill_rect(&mut pm, Rect::new(1, 5, 14, 9, ), outline);
    fill_rect(&mut pm, Rect::new(2, 4, 4, 2), body);
    fill_rect(&mut pm, Rect::new(2, 6, 12, 7), body);
    hline(&mut pm, 2, 6, 12, top);
    pm
}

/// Small hourglass, 10x12, for buttons of applications that are still starting.
pub fn draw_hourglass(pm: &mut Pixmap, x: i32, y: i32) {
    let sand = Rgb::hex(0xe0b44c);
    hline(pm, x, y, 10, DARKEST);
    hline(pm, x, y + 11, 10, DARKEST);
    for r in 0..5 {
        for yy in [y + 1 + r, y + 10 - r] {
            fill_rect(pm, Rect::new(x + r, yy, 10 - 2 * r, 1), sand);
            put_px(pm, x + r, yy, DARKEST);
            put_px(pm, x + 9 - r, yy, DARKEST);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_clips() {
        let mut pm = new_pixmap(4, 4);
        fill_rect(&mut pm, Rect::new(-3, -3, 20, 20), FACE);
        assert_eq!(&pm.data()[0..4], &[FACE.0, FACE.1, FACE.2, 255]);
    }

    #[test]
    fn rect_contains() {
        let r = Rect::new(2, 2, 3, 3);
        assert!(r.contains(2, 2) && r.contains(4, 4));
        assert!(!r.contains(5, 4) && !r.contains(1, 2));
    }
}
