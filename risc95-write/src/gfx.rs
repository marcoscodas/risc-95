//! Pixel fills and glyph blits straight into a pixmap, clipped to a band.

use crate::fonts::Glyph;
use risc95_ui::theme::Rgb;
use risc95_ui::Pixmap;

#[derive(Clone, Copy, Debug)]
pub struct Clip {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Clip {
    pub fn all(pm: &Pixmap) -> Clip {
        Clip { x0: 0, y0: 0, x1: pm.width() as i32, y1: pm.height() as i32 }
    }

    pub fn rows(self, y0: i32, y1: i32) -> Clip {
        Clip { y0: self.y0.max(y0), y1: self.y1.min(y1), ..self }
    }
}

pub fn fill(pm: &mut Pixmap, clip: Clip, x: i32, y: i32, w: i32, h: i32, c: Rgb) {
    let width = pm.width() as i32;
    let x0 = x.max(clip.x0).max(0);
    let x1 = (x + w).min(clip.x1).min(width);
    let y0 = y.max(clip.y0).max(0);
    let y1 = (y + h).min(clip.y1).min(pm.height() as i32);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let data = pm.data_mut();
    for row in y0..y1 {
        let base = (row * width) as usize * 4;
        for px in data[base + x0 as usize * 4..base + x1 as usize * 4].chunks_exact_mut(4) {
            px.copy_from_slice(&[c.0, c.1, c.2, 255]);
        }
    }
}

pub fn glyph(pm: &mut Pixmap, clip: Clip, g: &Glyph, x: i32, y: i32, c: Rgb) {
    let width = pm.width() as i32;
    let (gw, gh) = (g.w as i32, g.h as i32);
    let y_from = (clip.y0.max(0) - y).max(0);
    let y_to = (clip.y1.min(pm.height() as i32) - y).min(gh);
    let x_from = (clip.x0.max(0) - x).max(0);
    let x_to = (clip.x1.min(width) - x).min(gw);
    if x_to <= x_from || y_to <= y_from {
        return;
    }
    let data = pm.data_mut();
    let (cr, cg, cb) = (c.0 as u32, c.1 as u32, c.2 as u32);
    for gy in y_from..y_to {
        let src = &g.cov[(gy * gw) as usize..((gy + 1) * gw) as usize];
        let base = (((y + gy) * width + x) as usize) * 4;
        for gx in x_from..x_to {
            let a = src[gx as usize] as u32;
            if a == 0 {
                continue;
            }
            let d = &mut data[base + gx as usize * 4..base + gx as usize * 4 + 4];
            let inv = 255 - a;
            d[0] = ((d[0] as u32 * inv + cr * a + 127) / 255) as u8;
            d[1] = ((d[1] as u32 * inv + cg * a + 127) / 255) as u8;
            d[2] = ((d[2] as u32 * inv + cb * a + 127) / 255) as u8;
        }
    }
}
