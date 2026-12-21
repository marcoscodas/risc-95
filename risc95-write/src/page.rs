//! The page: lays out and draws only the visible paragraphs, scrolls, and maps pixels to text positions.

use crate::doc::Doc;
use crate::fonts::Fonts;
use crate::gfx::{self, Clip};
use crate::layout::{self, Mode, Para};
use crate::md::{CODE, LINK, MARK};
use risc95_ui::theme::{app_font, dp, Rgb, FONT_SIZE};
use risc95_ui::Pixmap;
use std::collections::HashMap;
use std::rc::Rc;

pub const OUTSIDE: Rgb = Rgb::hex(0xd9d6cf);
pub const PAGE: Rgb = Rgb::hex(0xfbfaf7);
pub const EDGE: Rgb = Rgb::hex(0xbdb9b0);
const INK: Rgb = Rgb::hex(0x24242a);
const DIM: Rgb = Rgb::hex(0xaaa69e);
const HEAD: Rgb = Rgb::hex(0x1f3a68);
const LINK_INK: Rgb = Rgb::hex(0x1f5aa0);
const CODE_BG: Rgb = Rgb::hex(0xeeeae2);
const SELECTION: Rgb = Rgb::hex(0xb9cbe6);
const COLUMNS: i32 = 70;
pub const ZOOMS: [u32; 12] = [60, 70, 80, 90, 100, 115, 130, 150, 175, 200, 250, 300];

fn pad() -> i32 {
    dp(32)
}

/// Space above the first line, as a negative scroll offset.
fn origin() -> i32 {
    dp(16)
}

pub struct Page {
    pub fonts: Fonts,
    pub mode: Mode,
    pub zoom: u32,
    /// The window region the page occupies: x, y, w, h.
    pub area: (i32, i32, i32, i32),
    /// First visible paragraph and how many pixels of it are scrolled off.
    pub top: usize,
    pub off: i32,
    pub want_x: Option<i32>,
    cache: HashMap<usize, Rc<Para>>,
    /// Per line: inside a fenced code block. Rebuilt after any edit.
    fenced: Vec<bool>,
    fences_dirty: bool,
}

impl Page {
    pub fn new(mode: Mode, zoom: u32) -> Page {
        Page { fonts: Fonts::load(), mode, zoom, area: (0, 0, 900, 600), top: 0, off: -origin(), want_x: None, cache: HashMap::new(), fenced: Vec::new(), fences_dirty: true }
    }

    pub fn base_px(&self) -> i32 {
        let base = if self.mode == Mode::Writer { 18.0 } else { 15.0 };
        (base / FONT_SIZE * app_font() * self.zoom as f32 / 100.0).round() as i32
    }

    fn metrics(&self) -> layout::Metrics {
        let face = if self.mode == Mode::Writer { crate::fonts::SERIF } else { crate::fonts::MONO };
        let col = COLUMNS * self.fonts.advance('0', face, self.base_px());
        layout::Metrics { mode: self.mode, size: self.base_px(), width: col.min(self.area.2 - 2 * pad()).max(dp(60)) }
    }

    /// Left edge and width of the page sheet.
    pub fn sheet(&self) -> (i32, i32) {
        let w = self.metrics().width + 2 * pad();
        (self.area.0 + (self.area.2 - w) / 2, w)
    }

    pub fn set_area(&mut self, area: (i32, i32, i32, i32)) {
        if area.2 != self.area.2 {
            self.cache.clear();
        }
        self.area = area;
    }

    pub fn invalidate_all(&mut self) {
        self.cache.clear();
        self.fences_dirty = true;
    }

    pub fn invalidate(&mut self, p: usize) {
        self.cache.remove(&p);
        self.fences_dirty = true;
    }

    /// Recomputes which lines are fenced and drops cached lines whose state changed.
    fn refresh_fences(&mut self, doc: &Doc) {
        let mut open = false;
        let mut now = Vec::with_capacity(doc.rope.len_lines());
        for line in doc.rope.lines() {
            let chars: Vec<char> = line.chars().take(3).collect();
            let fence = crate::md::is_fence(&chars);
            now.push(open && !fence);
            if fence {
                open = !open;
            }
        }
        for (i, &state) in now.iter().enumerate() {
            if self.fenced.get(i) != Some(&state) {
                self.cache.remove(&i);
            }
        }
        self.fenced = now;
        self.fences_dirty = false;
    }

    pub fn para(&mut self, doc: &Doc, p: usize) -> Rc<Para> {
        if self.fences_dirty && self.mode == Mode::Writer {
            self.refresh_fences(doc);
        }
        if let Some(c) = self.cache.get(&p) {
            return c.clone();
        }
        let text = doc.rope.line(p).to_string();
        let fenced = self.fenced.get(p).copied().unwrap_or(false);
        let para = Rc::new(layout::layout_in(&self.fonts, text.trim_end_matches(['\n', '\r']), &self.metrics(), fenced));
        self.cache.insert(p, para.clone());
        para
    }

    fn line_count(doc: &Doc) -> usize {
        doc.rope.len_lines()
    }

    fn height(&mut self, doc: &Doc, p: usize) -> i32 {
        self.para(doc, p).height
    }

    pub fn scroll_by(&mut self, doc: &Doc, dy: i32) {
        self.off += dy;
        while self.off < 0 && self.top > 0 {
            self.top -= 1;
            self.off += self.height(doc, self.top);
        }
        if self.top == 0 {
            self.off = self.off.max(-origin());
        }
        loop {
            let h = self.height(doc, self.top);
            if self.off < h {
                break;
            }
            if self.top + 1 >= Self::line_count(doc) {
                self.off = h - 1;
                break;
            }
            self.off -= h;
            self.top += 1;
        }
    }

    pub fn set_top(&mut self, p: usize) {
        self.top = p;
        self.off = if p == 0 { -origin() } else { 0 };
    }

    /// Paragraph index and caret offset inside it.
    fn locate(doc: &Doc, pos: usize) -> (usize, usize) {
        let p = doc.rope.char_to_line(pos.min(doc.len()));
        (p, pos.min(doc.len()) - doc.rope.line_to_char(p))
    }

    /// Y of the top of paragraph p relative to the area, valid when p is near the top paragraph.
    fn para_y(&mut self, doc: &Doc, p: usize) -> i32 {
        let mut y = -self.off;
        for q in self.top..p {
            y += self.height(doc, q);
        }
        y
    }

    /// Scrolls so the caret row is on screen.
    pub fn ensure_visible(&mut self, doc: &Doc) {
        let (p, k) = Self::locate(doc, doc.head);
        if p < self.top {
            self.set_top(p);
        } else if p > self.top + 300 {
            self.set_top(p.saturating_sub(4));
        }
        let para = self.para(doc, p);
        let y = self.para_y(doc, p) + para.caret(k).0 as i32 * para.line_h;
        let h = self.area.3;
        if y < 0 {
            self.scroll_by(doc, y);
        } else if y + para.line_h > h {
            self.scroll_by(doc, y + para.line_h - h);
        }
    }

    /// Screen position of a caret: x, top of its row, row height.
    pub fn caret_xy(&mut self, doc: &Doc, pos: usize) -> (i32, i32, i32) {
        let (p, k) = Self::locate(doc, pos);
        let para = self.para(doc, p);
        let (r, x) = para.caret(k);
        let (sx, _) = self.sheet();
        (sx + pad() + x, self.area.1 + self.para_y(doc, p) + r as i32 * para.line_h, para.line_h)
    }

    /// Y range (in window coordinates) of the paragraph holding pos.
    pub fn para_band(&mut self, doc: &Doc, pos: usize) -> (i32, i32) {
        let (p, _) = Self::locate(doc, pos);
        let h = self.height(doc, p);
        let y = self.area.1 + self.para_y(doc, p);
        (y, y + h)
    }

    /// Text position under a window point.
    pub fn hit(&mut self, doc: &Doc, x: i32, y: i32) -> usize {
        let rel = y - self.area.1;
        let mut p = self.top;
        let mut top = -self.off;
        if rel < top {
            return 0;
        }
        loop {
            let h = self.height(doc, p);
            if rel < top + h || p + 1 >= Self::line_count(doc) {
                let para = self.para(doc, p);
                let r = (((rel - top) / para.line_h.max(1)).max(0) as usize).min(para.rows.len() - 1);
                let (sx, _) = self.sheet();
                return doc.rope.line_to_char(p) + para.pos_at(r, x - sx - pad());
            }
            top += h;
            p += 1;
        }
    }

    /// Moves a position up or down by visual rows, keeping the wanted x.
    pub fn move_rows(&mut self, doc: &Doc, pos: usize, rows: isize) -> usize {
        let (p, k) = Self::locate(doc, pos);
        let para = self.para(doc, p);
        let (mut r, x) = para.caret(k);
        let want = *self.want_x.get_or_insert(x);
        let mut p = p;
        let last = Self::line_count(doc) - 1;
        let mut left = rows.abs();
        while left > 0 {
            if rows < 0 {
                if r > 0 {
                    r -= 1;
                } else if p > 0 {
                    p -= 1;
                    r = self.para(doc, p).rows.len() - 1;
                } else {
                    return 0;
                }
            } else {
                let n = self.para(doc, p).rows.len();
                if r + 1 < n {
                    r += 1;
                } else if p < last {
                    p += 1;
                    r = 0;
                } else {
                    return doc.len();
                }
            }
            left -= 1;
        }
        let para = self.para(doc, p);
        doc.rope.line_to_char(p) + para.pos_at(r, want)
    }

    /// Start or end of the visual row holding pos.
    pub fn row_edge(&mut self, doc: &Doc, pos: usize, end: bool) -> usize {
        let (p, k) = Self::locate(doc, pos);
        let para = self.para(doc, p);
        let row = &para.rows[para.row_of(k)];
        let last = para.row_of(k) + 1 == para.rows.len();
        let at = if !end {
            row.start
        } else if last || !para.chars[row.end - 1].is_whitespace() {
            row.end
        } else {
            row.end - 1
        };
        doc.rope.line_to_char(p) + at
    }

    pub fn visible_rows(&mut self, doc: &Doc) -> isize {
        let lh = self.para(doc, Self::locate(doc, doc.head).0).line_h.max(1);
        (self.area.3 / lh).max(1) as isize
    }

    /// Draws the rows that fall in the window band y0..y1.
    pub fn draw(&mut self, pm: &mut Pixmap, doc: &Doc, band: (i32, i32), caret: bool) {
        let (ax, ay, aw, ah) = self.area;
        let clip = Clip { x0: ax, y0: band.0.max(ay), x1: ax + aw, y1: band.1.min(ay + ah) };
        if clip.y1 <= clip.y0 {
            return;
        }
        let (sx, sw) = self.sheet();
        gfx::fill(pm, clip, ax, ay, aw, ah, OUTSIDE);
        gfx::fill(pm, clip, sx, ay, sw, ah, PAGE);
        gfx::fill(pm, clip, sx - 1, ay, 1, ah, EDGE);
        gfx::fill(pm, clip, sx + sw, ay, 1, ah, EDGE);
        let (sel_a, sel_b) = doc.selection();
        let mut y = ay - self.off;
        let mut p = self.top;
        while y < clip.y1 && p < Self::line_count(doc) {
            let para = self.para(doc, p);
            if y + para.height > clip.y0 {
                let start = doc.rope.line_to_char(p);
                self.draw_para(pm, clip, &para, sx + pad(), y, (sel_a.saturating_sub(start), sel_b.saturating_sub(start), sel_a < start + para.chars.len() + 1 && sel_b > start));
            }
            y += para.height;
            p += 1;
        }
        if caret {
            let (cx, cy, lh) = self.caret_xy(doc, doc.head);
            gfx::fill(pm, clip, cx, cy + 2, dp(2), lh - 4, INK);
        }
    }

    fn draw_para(&self, pm: &mut Pixmap, clip: Clip, para: &Para, x0: i32, y: i32, sel: (usize, usize, bool)) {
        let metrics = self.metrics();
        for (ri, row) in para.rows.iter().enumerate() {
            let ry = y + ri as i32 * para.line_h;
            if ry + para.line_h <= clip.y0 || ry >= clip.y1 {
                continue;
            }
            if sel.2 {
                let a = sel.0.clamp(row.start, row.end);
                let b = sel.1.clamp(row.start, row.end);
                let ends_here = sel.1 > para.chars.len() && ri + 1 == para.rows.len();
                if b > a || (ends_here && sel.0 <= row.end) {
                    let xa = para.xs[a.min(para.chars.len())] ;
                    let xb = if b >= row.end { row.w } else { para.xs[b] };
                    let extra = if ends_here { 6 } else { 0 };
                    gfx::fill(pm, clip, x0 + xa, ry, xb - xa + extra, para.line_h, SELECTION);
                }
            }
            for i in row.start..row.end {
                let c = para.chars[i];
                if c.is_whitespace() {
                    continue;
                }
                let st = para.styles[i];
                let (face, size) = layout::face_for(st, para.level, &metrics);
                let g = self.fonts.glyph(c, face, size);
                let x = x0 + para.xs[i];
                if st & CODE != 0 && st & MARK == 0 {
                    gfx::fill(pm, clip, x, ry + 1, g.advance, para.line_h - 2, CODE_BG);
                }
                let color = if st & MARK != 0 {
                    DIM
                } else if st & LINK != 0 {
                    LINK_INK
                } else if para.level > 0 {
                    HEAD
                } else {
                    INK
                };
                let top = ry + para.baseline - g.ymin - g.h as i32;
                gfx::glyph(pm, clip, &g, x + g.xmin, top, color);
                if st & LINK != 0 && st & MARK == 0 {
                    gfx::fill(pm, clip, x, ry + para.baseline + 2, g.advance, 1, LINK_INK);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fonts::Fonts;

    fn page_with(text: &str) -> (Page, Doc) {
        let mut p = Page::new(Mode::Writer, 100);
        p.set_area((0, 22, 900, 560));
        let _: &Fonts = &p.fonts;
        (p, Doc::from_text(text))
    }

    #[test]
    fn caret_hit_round_trip() {
        let (mut p, d) = page_with("first line of text\nsecond line here\n\nlast");
        for pos in [0, 5, 18, 19, 25, 36, 37, 41] {
            let (x, y, lh) = p.caret_xy(&d, pos);
            assert_eq!(p.hit(&d, x, y + lh / 2), pos, "pos {pos}");
        }
    }

    #[test]
    fn vertical_movement_keeps_column() {
        let (mut p, mut d) = page_with("abcdefgh\nab\nabcdefgh");
        d.move_to(6, false);
        let a = p.move_rows(&d, 6, 1);
        assert_eq!(a, 11, "short line clamps to its end");
        let b = p.move_rows(&d, a, 1);
        assert_eq!(b, 12 + 6, "wanted column comes back");
        assert_eq!(p.move_rows(&d, b, -2), 6);
        assert_eq!(p.move_rows(&d, 0, -1), 0);
    }

    #[test]
    fn scrolls_to_keep_caret_visible() {
        let text = "line\n".repeat(200);
        let (mut p, mut d) = page_with(&text);
        d.move_to(d.len(), false);
        p.ensure_visible(&d);
        assert!(p.top > 100);
        let (_, y, lh) = p.caret_xy(&d, d.head);
        assert!(y >= 22 && y + lh <= 22 + 560 + 1, "caret row at {y}");
        d.move_to(0, false);
        p.ensure_visible(&d);
        assert_eq!((p.top, p.off), (0, -origin()));
    }

    #[test]
    fn row_edges_on_wrapped_paragraph() {
        let text = "word ".repeat(80);
        let (mut p, d) = page_with(&text);
        let start = p.row_edge(&d, 100, false);
        let end = p.row_edge(&d, 100, true);
        assert!(start < 100 && end > 100 && start > 0);
        assert_eq!(d.rope.char(end), ' ');
    }
}
