//! The formatting toolbar: one row of flat buttons under the menu bar.
//! Layout, hit-testing and drawing all start from `slots()`.

use crate::chrome::{menu_h, Cmd};
use crate::doc::Doc;
use crate::layout::Mode;
use risc95_ui::text::{draw, draw_bold, measure, line_height};
use risc95_ui::theme::*;
use risc95_ui::widgets::{bevel_rect, draw_scaled, fill_rect, hline, put_px, separator_v, vline, Bevel, Rect};
use risc95_ui::Pixmap;

const TOOL_H: i32 = 26;
const BTN_W: i32 = 24;
const BTN_H: i32 = 22;
const GAP: i32 = 8;
const LEFT: i32 = 4;
const GROUPS: [usize; 5] = [2, 3, 3, 4, 1];
pub const COUNT: usize = 13;
pub const TIP_DELAY_MS: u64 = 600;

/// Height of the menu bar and the toolbar together.
pub fn bar_h() -> i32 {
    menu_h() + dp(TOOL_H)
}

pub struct Tool {
    pub name: &'static str,
    pub keys: &'static str,
    pub cmd: Cmd,
}

const fn tool(name: &'static str, keys: &'static str, cmd: Cmd) -> Tool {
    Tool { name, keys, cmd }
}

pub static TOOLS: [Tool; COUNT] = [
    tool("Undo", "Ctrl+Z", Cmd::Undo),
    tool("Redo", "Ctrl+Shift+Z", Cmd::Redo),
    tool("Bold", "Ctrl+B", Cmd::Bold),
    tool("Italic", "Ctrl+I", Cmd::Italic),
    tool("Code", "Ctrl+L", Cmd::Code),
    tool("Heading 1", "Ctrl+1", Cmd::Heading(1)),
    tool("Heading 2", "Ctrl+2", Cmd::Heading(2)),
    tool("Heading 3", "Ctrl+3", Cmd::Heading(3)),
    tool("Link", "Ctrl+K", Cmd::Link),
    tool("Bulleted list", "", Cmd::Bullets),
    tool("Numbered list", "", Cmd::Numbers),
    tool("Quote", "", Cmd::Quote),
    tool("Writer / Markdown view", "", Cmd::ToggleView),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct State {
    pub enabled: bool,
    pub active: bool,
}

/// Button rectangles in window coordinates, in tool order.
pub fn slots() -> [Rect; COUNT] {
    let mut out = [Rect::new(0, 0, 0, 0); COUNT];
    let (mut x, mut n) = (dp(LEFT), 0);
    let (w, h) = (dp(BTN_W), dp(BTN_H));
    for (g, &size) in GROUPS.iter().enumerate() {
        if g > 0 {
            x += dp(GAP);
        }
        for _ in 0..size {
            out[n] = Rect::new(x, menu_h() + 2, w, h);
            x += w;
            n += 1;
        }
    }
    out
}

fn separators() -> Vec<i32> {
    let s = slots();
    let mut n = 0;
    let mut xs = Vec::new();
    for &size in &GROUPS[..GROUPS.len() - 1] {
        n += size;
        xs.push(s[n - 1].right() + dp(GAP) / 2 - 1);
    }
    xs
}

pub fn hit(x: i32, y: i32) -> Option<usize> {
    slots().iter().position(|r| r.contains(x, y))
}

pub fn tip_rect(i: usize) -> Rect {
    let text = tip_text(i);
    let b = slots()[i];
    Rect::new(b.x, b.bottom() + dp(6), measure(&text, app_font()) + dp(10), line_height(app_font()) + dp(4))
}

pub fn tip_text(i: usize) -> String {
    match TOOLS[i].keys {
        "" => TOOLS[i].name.to_string(),
        k => format!("{} ({k})", TOOLS[i].name),
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Span {
    Bold,
    Italic,
    Code,
}

/// Marker pairs on one line: (kind, first char inside, last char inside + 1).
fn spans(line: &[char]) -> Vec<(Span, usize, usize)> {
    let mut out = Vec::new();
    let (mut bold, mut italic) = (None, None);
    let mut i = 0;
    while i < line.len() {
        match line[i] {
            '`' => match line[i + 1..].iter().position(|&c| c == '`') {
                Some(n) => {
                    out.push((Span::Code, i + 1, i + 1 + n));
                    i += n + 2;
                    continue;
                }
                None => break,
            },
            '*' if line.get(i + 1) == Some(&'*') => {
                match bold.take() {
                    Some(s) => out.push((Span::Bold, s, i)),
                    None => bold = Some(i + 2),
                }
                i += 2;
                continue;
            }
            '*' => match italic.take() {
                Some(s) => out.push((Span::Italic, s, i)),
                None => italic = Some(i + 1),
            },
            _ => {}
        }
        i += 1;
    }
    out
}

fn inside(spans: &[(Span, usize, usize)], kind: Span, col: usize) -> bool {
    spans.iter().any(|&(k, a, b)| k == kind && col >= a && col <= b)
}

fn heading_level(line: &[char]) -> usize {
    let hashes = line.iter().take_while(|&&c| c == '#').count();
    if hashes > 0 && hashes <= 6 && line.get(hashes) == Some(&' ') { hashes } else { 0 }
}

/// What each button shows for the caret's place in the document.
pub fn states(doc: &Doc, mode: Mode) -> [State; COUNT] {
    let line_no = doc.rope.char_to_line(doc.head);
    let start = doc.rope.line_to_char(line_no);
    let line: Vec<char> = doc.rope.line(line_no).chars().filter(|&c| c != '\n').collect();
    let col = doc.head - start;
    let sp = spans(&line);
    let level = heading_level(&line);
    let mut s = [State { enabled: true, active: false }; COUNT];
    s[0].enabled = doc.can_undo();
    s[1].enabled = doc.can_redo();
    s[2].active = inside(&sp, Span::Bold, col);
    s[3].active = inside(&sp, Span::Italic, col);
    s[4].active = inside(&sp, Span::Code, col);
    for n in 1..=3 {
        s[4 + n].active = level == n;
    }
    s[12].active = mode == Mode::Markdown;
    s
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Look {
    pub hover: Option<usize>,
    pub down: Option<usize>,
}

pub fn draw_toolbar(pm: &mut Pixmap, w: i32, st: &[State], look: Look) {
    fill_rect(pm, Rect::new(0, menu_h(), w, dp(TOOL_H)), FACE);
    hline(pm, 0, menu_h(), w, LIGHT);
    hline(pm, 0, bar_h() - 1, w, SHADOW);
    for x in separators() {
        separator_v(pm, x, menu_h() + 4, dp(BTN_H) - 4);
    }
    for (i, r) in slots().iter().enumerate() {
        let s = st[i];
        let pressed = s.enabled && (s.active || look.down == Some(i) && look.hover == Some(i));
        if pressed {
            fill_rect(pm, r.inset(2), HILITE);
            bevel_rect(pm, *r, Bevel::Sunken);
        } else if s.enabled && (look.hover == Some(i) || look.down == Some(i)) {
            bevel_rect(pm, *r, Bevel::Raised);
        }
        let nudge = if pressed { 1 } else { 0 };
        let size = dp(ICON_SIZE);
        let (ix, iy) = (r.x + (r.w - size) / 2 + nudge, r.y + (r.h - size) / 2 + nudge);
        if s.enabled {
            icon(pm, i, ix, iy, TEXT);
        } else {
            icon(pm, i, ix + 1, iy + 1, LIGHT);
            icon(pm, i, ix, iy, SHADOW);
        }
    }
}

pub fn draw_tip(pm: &mut Pixmap, i: usize) {
    let r = tip_rect(i);
    fill_rect(pm, r, Rgb::hex(0xffffe1));
    hline(pm, r.x, r.y, r.w, DARKEST);
    hline(pm, r.x, r.bottom() - 1, r.w, DARKEST);
    vline(pm, r.x, r.y, r.h, DARKEST);
    vline(pm, r.right() - 1, r.y, r.h, DARKEST);
    draw(pm, r.x + dp(5), r.y + dp(2), &tip_text(i), app_font(), TEXT);
}

fn px(pm: &mut Pixmap, x: i32, y: i32, pts: &[(i32, i32)], c: Rgb) {
    for &(dx, dy) in pts {
        put_px(pm, x + dx, y + dy, c);
    }
}

fn box_(pm: &mut Pixmap, x: i32, y: i32, w: i32, h: i32, c: Rgb) {
    fill_rect(pm, Rect::new(x, y, w, h), c);
}

/// A tool's icon with its top-left at x, y. Letters are drawn at their real size, to stay sharp;
/// the shapes are drawn at 16 px and scaled.
fn icon(pm: &mut Pixmap, i: usize, x: i32, y: i32, c: Rgb) {
    let mut shape = |f: &dyn Fn(&mut Pixmap)| draw_scaled(pm, (x, y), (ICON_SIZE, ICON_SIZE), app_scale(), f);
    match i {
        0 => shape(&|p| arrow(p, 0, 0, c, false)),
        1 => shape(&|p| arrow(p, 0, 0, c, true)),
        3 => shape(&|p| italic_i(p, 0, 0, c)),
        4 => shape(&|p| code_mark(p, 0, 0, c)),
        8 => shape(&|p| link(p, 0, 0, c)),
        9 => shape(&|p| bullets(p, 0, 0, c)),
        10 => shape(&|p| number_lines(p, c)),
        11 => shape(&|p| quote(p, 0, 0, c)),
        12 => shape(&|p| page_outline(p, c)),
        _ => {}
    }
    let size = |base: f32| base / FONT_SIZE * app_font();
    match i {
        2 => draw_bold(pm, x + dp(3), y, "B", size(15.0), c),
        5..=7 => {
            draw_bold(pm, x, y + dp(1), "H", size(13.0), c);
            draw_bold(pm, x + dp(10), y + dp(3), &(i - 4).to_string(), size(11.0), c);
        }
        10 => {
            for row in 0..3 {
                draw(pm, x + dp(1), y + dp(row * 5) - dp(1), &(row + 1).to_string(), size(8.0), c);
            }
        }
        12 => draw_bold(pm, x + dp(4), y + dp(1), "M", size(10.0), c),
        _ => {}
    }
}

fn arrow(pm: &mut Pixmap, x: i32, y: i32, c: Rgb, flip: bool) {
    let mut part = |dx: i32, dy: i32, w: i32, h: i32| {
        box_(pm, x + if flip { 16 - dx - w } else { dx }, y + dy, w, h, c);
    };
    for k in 0..5 {
        part(1 + k, 6 - k, 1, 2 * k + 1);
    }
    part(6, 5, 7, 2);
    part(11, 5, 2, 6);
    part(6, 9, 7, 2);
}

fn italic_i(pm: &mut Pixmap, x: i32, y: i32, c: Rgb) {
    box_(pm, x + 6, y + 3, 5, 2, c);
    box_(pm, x + 4, y + 11, 5, 2, c);
    for row in 0..8 {
        box_(pm, x + 8 - row / 2, y + 4 + row, 2, 1, c);
    }
}

fn code_mark(pm: &mut Pixmap, x: i32, y: i32, c: Rgb) {
    for k in 0..4 {
        for t in 0..2 {
            px(pm, x, y, &[(4 - k + t, 4 + k), (1 + k + t, 8 + k), (11 + k - t, 4 + k), (14 - k - t, 8 + k)], c);
        }
    }
}

fn link(pm: &mut Pixmap, x: i32, y: i32, c: Rgb) {
    for (ox, oy) in [(1, 6), (8, 3)] {
        hline(pm, x + ox + 1, y + oy, 5, c);
        hline(pm, x + ox + 1, y + oy + 6, 5, c);
        vline(pm, x + ox, y + oy + 1, 5, c);
        vline(pm, x + ox + 6, y + oy + 1, 5, c);
    }
    box_(pm, x + 5, y + 9, 6, 2, c);
}

fn bullets(pm: &mut Pixmap, x: i32, y: i32, c: Rgb) {
    for row in 0..3 {
        let ly = y + 2 + row * 5;
        box_(pm, x + 1, ly, 3, 3, c);
        box_(pm, x + 6, ly + 1, 9, 2, c);
    }
}

fn number_lines(pm: &mut Pixmap, c: Rgb) {
    for row in 0..3 {
        box_(pm, 6, 3 + row * 5, 9, 2, c);
    }
}

fn quote(pm: &mut Pixmap, x: i32, y: i32, c: Rgb) {
    for ox in [1, 9] {
        box_(pm, x + ox, y + 3, 5, 5, c);
        box_(pm, x + ox + 3, y + 8, 2, 2, c);
        box_(pm, x + ox + 1, y + 8, 2, 2, c);
        px(pm, x, y, &[(ox + 1, 10), (ox, 11)], c);
    }
}

fn page_outline(pm: &mut Pixmap, c: Rgb) {
    let page = Rect::new(2, 1, 12, 14);
    hline(pm, page.x, page.y, page.w, c);
    hline(pm, page.x, page.bottom() - 1, page.w, c);
    vline(pm, page.x, page.y, page.h, c);
    vline(pm, page.right() - 1, page.y, page.h, c);
    hline(pm, 4, 11, 8, c);
    hline(pm, 4, 13, 5, c);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, pos: usize) -> Doc {
        let mut d = Doc::from_text(text);
        d.move_to(pos, false);
        d
    }

    #[test]
    fn hit_testing_matches_layout() {
        let slots = slots();
        for (i, r) in slots.iter().enumerate() {
            assert_eq!(hit(r.x + r.w / 2, r.y + r.h / 2), Some(i));
            assert_eq!(hit(r.x, r.y), Some(i));
        }
        let gap = slots[2].x - slots[1].right();
        assert_eq!(gap, GAP);
        assert_eq!(hit(slots[1].right() + 1, slots[1].y + 3), None);
        assert_eq!(hit(slots[0].x + 3, menu_h() - 2), None);
        assert_eq!(hit(slots[0].x + 3, bar_h()), None);
        assert!(slots[12].right() < 400);
    }

    #[test]
    fn span_buttons_follow_the_caret() {
        let t = "a **bold** and *it* and `co` x";
        let s = states(&at(t, 6), Mode::Writer);
        assert!(s[2].active && !s[3].active && !s[4].active);
        let s = states(&at(t, 17), Mode::Writer);
        assert!(s[3].active && !s[2].active);
        let s = states(&at(t, 26), Mode::Writer);
        assert!(s[4].active);
        let s = states(&at(t, 1), Mode::Writer);
        assert!(!s[2].active && !s[3].active && !s[4].active);
        let s = states(&at(t, 30), Mode::Writer);
        assert!(!s[4].active);
    }

    #[test]
    fn heading_and_history_state() {
        let mut d = at("## Two\ntext", 3);
        let s = states(&d, Mode::Markdown);
        assert!(s[6].active && !s[5].active && !s[7].active && s[12].active);
        assert!(!s[0].enabled && !s[1].enabled);
        d.move_to(8, false);
        assert!(!states(&d, Mode::Writer)[6].active);
        d.insert("x");
        assert!(states(&d, Mode::Writer)[0].enabled);
        d.undo();
        let s = states(&d, Mode::Writer);
        assert!(!s[0].enabled && s[1].enabled);
    }
}
