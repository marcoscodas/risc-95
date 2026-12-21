//! Turns one paragraph (a line of the document) into styled, wrapped rows.

use crate::fonts::*;
use crate::md::{self, BOLD, CODE, ITALIC};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Writer,
    Markdown,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Metrics {
    pub mode: Mode,
    /// Body text size in pixels.
    pub size: i32,
    /// Width available to text in pixels.
    pub width: i32,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub start: usize,
    pub end: usize,
    /// Width of the row's text.
    pub w: i32,
}

pub struct Para {
    pub chars: Vec<char>,
    pub styles: Vec<u8>,
    /// X of each character from the start of its row; one extra entry for the end of the text.
    pub xs: Vec<i32>,
    pub rows: Vec<Row>,
    pub level: u8,
    pub line_h: i32,
    pub baseline: i32,
    pub height: i32,
}

const HEADING_SCALE: [f32; 7] = [1.0, 1.7, 1.45, 1.25, 1.1, 1.0, 1.0];

/// Font face and pixel size for one character.
pub fn face_for(style: u8, level: u8, m: &Metrics) -> (usize, i32) {
    if m.mode == Mode::Markdown {
        return (MONO, m.size);
    }
    let bold = style & BOLD != 0 || level > 0;
    if style & CODE != 0 {
        return (if bold { MONO_BOLD } else { MONO }, (m.size as f32 * 0.88).round() as i32);
    }
    let size = (m.size as f32 * HEADING_SCALE[level as usize]).round() as i32;
    let face = match (bold, style & ITALIC != 0) {
        (false, false) => SERIF,
        (true, false) => SERIF_BOLD,
        (false, true) => SERIF_ITALIC,
        (true, true) => SERIF_BOLD_ITALIC,
    };
    (face, size)
}

pub fn layout(fonts: &Fonts, text: &str, m: &Metrics) -> Para {
    layout_in(fonts, text, m, false)
}

/// `fenced`: the line sits inside a fenced code block.
pub fn layout_in(fonts: &Fonts, text: &str, m: &Metrics, fenced: bool) -> Para {
    let chars: Vec<char> = text.chars().collect();
    let (level, styles) = match m.mode {
        Mode::Writer if fenced => (0, md::style_line_in(&chars, true)),
        Mode::Writer => (md::heading_level(&chars), md::style_line(&chars)),
        Mode::Markdown => (0, vec![0; chars.len()]),
    };
    let n = chars.len();
    let adv: Vec<i32> = (0..n)
        .map(|i| {
            let (face, size) = face_for(styles[i], level, m);
            if chars[i] == '\t' { 4 * fonts.advance(' ', face, size) } else { fonts.advance(chars[i], face, size) }
        })
        .collect();
    let mut xs = vec![0; n + 1];
    let mut rows = Vec::new();
    let (mut x, mut start, mut last_break) = (0, 0, None);
    for i in 0..n {
        if x + adv[i] > m.width && i > start && !chars[i].is_whitespace() {
            let b = last_break.filter(|&b| b > start).unwrap_or(i);
            rows.push(Row { start, end: b, w: row_width(&xs, &adv, start, b) });
            start = b;
            x = 0;
            for k in b..i {
                xs[k] = x;
                x += adv[k];
            }
            last_break = None;
        }
        xs[i] = x;
        x += adv[i];
        if chars[i] == ' ' {
            last_break = Some(i + 1);
        }
    }
    xs[n] = x;
    rows.push(Row { start, end: n, w: x });
    let (face, size) = face_for(0, level, m);
    let (asc, desc) = fonts.vmetrics(face, size);
    let line_h = (size as f32 * 1.5).round() as i32;
    let baseline = (line_h - (asc + desc)) / 2 + asc;
    let blank = m.mode == Mode::Writer && n == 0;
    let height = if blank { line_h * 6 / 10 } else { line_h * rows.len() as i32 };
    Para { chars, styles, xs, rows, level, line_h, baseline, height }
}

fn row_width(xs: &[i32], adv: &[i32], start: usize, end: usize) -> i32 {
    if end > start { xs[end - 1] + adv[end - 1] } else { 0 }
}

impl Para {
    /// Index of the row that holds the caret position k.
    pub fn row_of(&self, k: usize) -> usize {
        self.rows.iter().rposition(|r| r.start <= k).unwrap_or(0)
    }

    /// X offset within the row for a caret position, and its row.
    pub fn caret(&self, k: usize) -> (usize, i32) {
        let r = self.row_of(k);
        (r, if k >= self.chars.len() { self.xs[self.chars.len()] } else { self.xs[k] })
    }

    /// The caret position in row r closest to x.
    pub fn pos_at(&self, r: usize, x: i32) -> usize {
        let row = &self.rows[r.min(self.rows.len() - 1)];
        let last = r + 1 >= self.rows.len();
        let limit = if last { row.end } else { row.end.saturating_sub(1).max(row.start) };
        for i in row.start..limit {
            let mid = self.xs[i] + (if i + 1 < row.end { self.xs[i + 1] - self.xs[i] } else { row.w - self.xs[i] }) / 2;
            if x < mid {
                return i;
            }
        }
        limit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics(width: i32) -> Metrics {
        Metrics { mode: Mode::Writer, size: 18, width }
    }

    #[test]
    fn fenced_text_uses_mono_code_style() {
        let f = Fonts::load();
        let plain = layout_in(&f, "let x = 1;", &metrics(600), false);
        let code = layout_in(&f, "let x = 1;", &metrics(600), true);
        assert!(code.styles.iter().all(|&s| s == md::CODE));
        assert_ne!(plain.xs[5], code.xs[5], "mono advance differs from the serif one");
        assert_eq!(face_for(code.styles[0], 0, &metrics(600)).0, crate::fonts::MONO);
    }

    #[test]
    fn short_text_is_one_row() {
        let f = Fonts::load();
        let p = layout(&f, "hello", &metrics(600));
        assert_eq!(p.rows.len(), 1);
        assert_eq!(p.rows[0].end, 5);
        assert!(p.xs[5] > p.xs[1] && p.xs[0] == 0);
    }

    #[test]
    fn wraps_at_spaces_and_fits() {
        let f = Fonts::load();
        let text = "the quick brown fox jumps over the lazy dog ".repeat(5);
        let p = layout(&f, &text, &metrics(300));
        assert!(p.rows.len() > 3);
        for r in &p.rows[..p.rows.len() - 1] {
            assert_eq!(p.chars[r.end - 1], ' ', "rows break after a space");
            assert!(p.xs[r.end - 1] <= 300);
        }
        assert_eq!(p.rows.windows(2).filter(|w| w[0].end != w[1].start).count(), 0);
        assert_eq!(p.rows.last().map(|r| r.end), Some(text.chars().count()));
        assert_eq!(p.height, p.line_h * p.rows.len() as i32);
    }

    #[test]
    fn long_word_breaks_anywhere() {
        let f = Fonts::load();
        let p = layout(&f, &"w".repeat(120), &metrics(200));
        assert!(p.rows.len() >= 2);
        assert!(p.rows.iter().all(|r| r.w <= 200));
    }

    #[test]
    fn headings_are_taller_and_blank_lines_short() {
        let f = Fonts::load();
        let h = layout(&f, "# Title", &metrics(600));
        let t = layout(&f, "text", &metrics(600));
        assert_eq!(h.level, 1);
        assert!(h.line_h > t.line_h);
        let blank = layout(&f, "", &metrics(600));
        assert!(blank.height < t.height);
        let md = layout(&f, "# Title", &Metrics { mode: Mode::Markdown, ..metrics(600) });
        assert_eq!(md.line_h, t.line_h);
    }

    #[test]
    fn caret_and_hit_positions_agree() {
        let f = Fonts::load();
        let text = "alpha beta gamma delta epsilon zeta eta theta";
        let p = layout(&f, text, &metrics(200));
        for k in 0..text.chars().count() {
            let (r, x) = p.caret(k);
            assert_eq!(p.pos_at(r, x), k, "position {k}");
        }
    }
}
