//! The classic parts around the page: menu bar, status line and the dialogs.

pub use risc95_ui::filedialog::*;
use risc95_ui::text::{draw, draw_bold, fit, line_height, measure};
use risc95_ui::theme::*;
use risc95_ui::widgets::{bevel_rect, button, draw_scaled, fill_rect, hline, sunken_field, Bevel, Rect};
use risc95_ui::Pixmap;

const ITEM_H: i32 = 20;
const SEP_H: i32 = 7;

pub fn menu_h() -> i32 {
    dp(22)
}

pub fn status_h() -> i32 {
    dp(24)
}

/// Where text goes to sit in the middle of r.
fn text_y(r: Rect) -> i32 {
    r.y + (r.h - line_height(app_font())) / 2
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmd {
    New,
    Open,
    Save,
    SaveAs,
    ExportText,
    ExportHtml,
    Quit,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    ViewWriter,
    ViewMarkdown,
    ZoomIn,
    ZoomOut,
    ZoomDefault,
    FullScreen,
    Bold,
    Italic,
    Code,
    Heading(u8),
    Link,
    Bullets,
    Numbers,
    Quote,
    ToggleView,
}

pub struct Item {
    pub label: &'static str,
    pub keys: &'static str,
    pub cmd: Option<Cmd>,
}

const fn it(label: &'static str, keys: &'static str, cmd: Cmd) -> Item {
    Item { label, keys, cmd: Some(cmd) }
}

const SEP: Item = Item { label: "", keys: "", cmd: None };

pub static MENUS: [(&str, &[Item]); 4] = [
    (
        "File",
        &[
            it("New", "Ctrl+N", Cmd::New),
            it("Open...", "Ctrl+O", Cmd::Open),
            it("Save", "Ctrl+S", Cmd::Save),
            it("Save As...", "Ctrl+Shift+S", Cmd::SaveAs),
            SEP,
            it("Export as Text...", "", Cmd::ExportText),
            it("Export as HTML...", "", Cmd::ExportHtml),
            SEP,
            it("Quit", "Ctrl+Q", Cmd::Quit),
        ],
    ),
    (
        "Edit",
        &[
            it("Undo", "Ctrl+Z", Cmd::Undo),
            it("Redo", "Ctrl+Shift+Z", Cmd::Redo),
            SEP,
            it("Cut", "Ctrl+X", Cmd::Cut),
            it("Copy", "Ctrl+C", Cmd::Copy),
            it("Paste", "Ctrl+V", Cmd::Paste),
            SEP,
            it("Select All", "Ctrl+A", Cmd::SelectAll),
        ],
    ),
    (
        "View",
        &[
            it("Writer", "", Cmd::ViewWriter),
            it("Markdown", "", Cmd::ViewMarkdown),
            SEP,
            it("Zoom In", "Ctrl+=", Cmd::ZoomIn),
            it("Zoom Out", "Ctrl+-", Cmd::ZoomOut),
            it("Zoom Default", "Ctrl+0", Cmd::ZoomDefault),
            SEP,
            it("Full Screen", "F11", Cmd::FullScreen),
        ],
    ),
    (
        "Format",
        &[
            it("Bold", "Ctrl+B", Cmd::Bold),
            it("Italic", "Ctrl+I", Cmd::Italic),
            it("Code", "Ctrl+L", Cmd::Code),
            SEP,
            it("Heading 1", "Ctrl+1", Cmd::Heading(1)),
            it("Heading 2", "Ctrl+2", Cmd::Heading(2)),
            it("Heading 3", "Ctrl+3", Cmd::Heading(3)),
            SEP,
            it("Link", "Ctrl+K", Cmd::Link),
        ],
    ),
];

fn title_x(menu: usize) -> i32 {
    dp(8) + MENUS[..menu].iter().map(|m| measure(m.0, app_font()) + dp(20)).sum::<i32>()
}

pub fn title_rect(menu: usize) -> Rect {
    Rect::new(title_x(menu) - dp(6), 1, measure(MENUS[menu].0, app_font()) + dp(12), menu_h() - 2)
}

fn item_h(i: &Item) -> i32 {
    dp(if i.cmd.is_some() { ITEM_H } else { SEP_H })
}

pub fn drop_rect(menu: usize) -> Rect {
    let items = MENUS[menu].1;
    let size = app_font();
    let w = items.iter().map(|i| measure(i.label, size) + if i.keys.is_empty() { 0 } else { measure(i.keys, size) + dp(28) }).max().unwrap_or(0) + dp(36);
    let h = items.iter().map(item_h).sum::<i32>() + 6;
    Rect::new(title_rect(menu).x, menu_h() - 1, w, h)
}

/// Which menu title is at the point.
pub fn title_at(x: i32, y: i32) -> Option<usize> {
    (0..MENUS.len()).find(|&m| title_rect(m).contains(x, y))
}

/// Which item of the open menu is at the point (separators do not count).
pub fn item_at(menu: usize, x: i32, y: i32) -> Option<usize> {
    let r = drop_rect(menu);
    if !r.inset(2).contains(x, y) {
        return None;
    }
    let mut top = r.y + 3;
    for (n, i) in MENUS[menu].1.iter().enumerate() {
        let h = item_h(i);
        if y >= top && y < top + h {
            return i.cmd.map(|_| n);
        }
        top += h;
    }
    None
}

pub fn draw_menu_bar(pm: &mut Pixmap, w: i32, open: Option<usize>) {
    fill_rect(pm, Rect::new(0, 0, w, menu_h()), FACE);
    hline(pm, 0, menu_h() - 1, w, SHADOW);
    for (m, (name, _)) in MENUS.iter().enumerate() {
        let r = title_rect(m);
        let on = open == Some(m);
        if on {
            fill_rect(pm, r, SELECT);
        }
        draw(pm, title_x(m), text_y(r), name, app_font(), if on { SELECT_TEXT } else { TEXT });
    }
}

pub struct MenuState {
    pub checked: Vec<Cmd>,
    pub enabled: Box<dyn Fn(Cmd) -> bool>,
}

pub fn draw_dropdown(pm: &mut Pixmap, menu: usize, hover: Option<usize>, st: &MenuState) {
    let (r, size) = (drop_rect(menu), app_font());
    fill_rect(pm, r, FACE);
    bevel_rect(pm, r, Bevel::Raised);
    let mut y = r.y + 3;
    for (n, i) in MENUS[menu].1.iter().enumerate() {
        let h = item_h(i);
        let Some(cmd) = i.cmd else {
            hline(pm, r.x + 4, y + h / 2, r.w - 8, SHADOW);
            hline(pm, r.x + 4, y + h / 2 + 1, r.w - 8, LIGHT);
            y += h;
            continue;
        };
        let live = (st.enabled)(cmd);
        let on = hover == Some(n) && live;
        let row = Rect::new(r.x + 2, y, r.w - 4, h);
        if on {
            fill_rect(pm, row, SELECT);
        }
        let fg = if on { SELECT_TEXT } else if live { TEXT } else { SHADOW };
        if st.checked.contains(&cmd) {
            draw_bold(pm, r.x + dp(8), text_y(row), "•", size, fg);
        }
        draw(pm, r.x + dp(22), text_y(row), i.label, size, fg);
        if !i.keys.is_empty() {
            draw(pm, r.right() - dp(10) - measure(i.keys, size), text_y(row), i.keys, size, fg);
        }
        y += h;
    }
}

pub struct Status<'a> {
    pub name: &'a str,
    pub modified: bool,
    pub words: usize,
    pub view: &'a str,
    pub zoom: u32,
}

pub fn draw_status(pm: &mut Pixmap, w: i32, y: i32, s: &Status) {
    let (size, field_h) = (app_font(), status_h() - 6);
    fill_rect(pm, Rect::new(0, y, w, status_h()), FACE);
    hline(pm, 0, y, w, LIGHT);
    let words = format!("{} words", s.words);
    let zoom = format!("{}%", s.zoom);
    let right = [(zoom, 56), (s.view.to_string(), 84), (words, 100)];
    let mut x = w - 4;
    for (txt, fw) in &right {
        x -= dp(*fw);
        let r = Rect::new(x, y + 3, dp(*fw), field_h);
        sunken_field(pm, r, FACE);
        draw(pm, r.x + dp(8), text_y(r), txt, size, TEXT);
        x -= 3;
    }
    let name_r = Rect::new(4, y + 3, x - 4, field_h);
    sunken_field(pm, name_r, FACE);
    let mut tx = name_r.x + dp(8);
    if s.modified {
        draw_scaled(pm, (tx, name_r.y + (field_h - dp(7)) / 2), (7, 7), app_scale(), |p| {
            for (dy, inset) in [2, 1, 0, 0, 0, 1, 2].into_iter().enumerate() {
                fill_rect(p, Rect::new(inset, dy as i32, 7 - 2 * inset, 1), SELECT);
            }
        });
        tx += dp(14);
    }
    draw(pm, tx, text_y(name_r), &fit(s.name, size, false, name_r.right() - tx - dp(6)), size, TEXT);
}

pub struct Message {
    pub title: String,
    pub text: String,
    pub buttons: Vec<&'static str>,
}

pub fn message_layout(m: &Message, w: i32, h: i32) -> (Rect, Vec<Rect>) {
    let (bw, step, fh) = (dp(88), dp(88 + 8), dp(130));
    let fw = (m.buttons.len() as i32 * step + dp(40)).max(dp(340));
    let frame = Rect::new((w - fw) / 2, (h - fh) / 2, fw, fh);
    let by = frame.bottom() - dp(40);
    let n = m.buttons.len() as i32;
    let rects = (0..n).map(|i| Rect::new(frame.right() - dp(6) - (n - i) * step, by, bw, dp(26))).collect();
    (frame, rects)
}

pub fn message_hit(m: &Message, w: i32, h: i32, x: i32, y: i32) -> Option<usize> {
    message_layout(m, w, h).1.iter().position(|r| r.contains(x, y))
}

pub fn draw_message(pm: &mut Pixmap, m: &Message, w: i32, h: i32) {
    let (frame, rects) = message_layout(m, w, h);
    let size = app_font();
    fill_rect(pm, frame, FACE);
    bevel_rect(pm, frame, Bevel::Raised);
    title_bar(pm, Rect::new(frame.x + dp(6), frame.y + dp(6), frame.w - 2 * dp(6), dp(TITLE_HEIGHT)), &m.title);
    draw(pm, frame.x + dp(18), frame.y + dp(44), &fit(&m.text, size, false, frame.w - dp(36)), size, TEXT);
    for (r, label) in rects.iter().zip(&m.buttons) {
        button(pm, *r, false);
        draw(pm, r.x + (r.w - measure(label, size)) / 2, text_y(*r), label, size, TEXT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menus_work_at_150_percent() {
        set_app_scale(Scale::for_screen(1080));
        let r = title_rect(1);
        assert_eq!(title_at(r.x + 3, r.y + r.h - 2), Some(1));
        let d = drop_rect(0);
        assert_eq!(item_at(0, d.x + 10, d.y + 3 + dp(ITEM_H) + 2), Some(1));
    }

    #[test]
    fn menu_hit_testing() {
        for m in 0..MENUS.len() {
            let r = title_rect(m);
            assert_eq!(title_at(r.x + 3, r.y + 3), Some(m));
        }
        assert_eq!(title_at(900, 5), None);
        let d = drop_rect(0);
        assert_eq!(item_at(0, d.x + 10, d.y + 3 + 2), Some(0));
        assert_eq!(item_at(0, d.x + 10, d.y + 3 + 20 * 4 + 2), None, "separator");
        assert_eq!(item_at(0, d.x + 10, d.y + 3 + 20 * 4 + 7 + 2), Some(5));
        assert_eq!(item_at(0, d.x + d.w + 5, d.y + 5), None);
    }

    #[test]
    fn message_buttons_hit() {
        let m = Message { title: "t".into(), text: "x".into(), buttons: vec!["Save", "Discard", "Cancel"] };
        let (_, rects) = message_layout(&m, 900, 640);
        for (i, r) in rects.iter().enumerate() {
            assert_eq!(message_hit(&m, 900, 640, r.x + 3, r.y + 3), Some(i));
        }
        assert_eq!(message_hit(&m, 900, 640, 1, 1), None);
    }
}
