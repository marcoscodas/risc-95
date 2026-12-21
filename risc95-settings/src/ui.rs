//! The settings window: state, layout, hit testing, keyboard handling and drawing.
//! Pure (no Wayland), so it can be tested and rendered to a PNG on any host.

use crate::config::{Mode, Settings, BROWSERS};
use crate::scan::{self, Thumb};
use risc95_ui::filedialog::{dialog_hit, draw_file_dialog, DialogHit, FileDialog, Purpose};
use risc95_ui::logo::logo;
use risc95_ui::text;
use risc95_ui::theme::*;
use risc95_ui::widgets::*;
use risc95_ui::Pixmap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const W: i32 = 520;
/// Height of the logo strip above the settings groups.
pub const HEADER: i32 = 68;
pub const H: i32 = 440 + HEADER;

/// The window's size on this screen.
pub fn size() -> (i32, i32) {
    (dp(W), dp(H))
}

const ROW_H: i32 = 16;
const VISIBLE_ROWS: usize = 5;
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

pub const SWATCHES: [u32; 12] = [
    0x2f5d62, 0x1f3a68, 0x3a6ea5, 0x4a6b3a, 0x6b4a3a, 0x5a3a6b, 0x7a2f3a, 0x3a3a3a, 0x008080, 0x808000, 0x6a6a7a, 0x000000,
];
pub const LAYOUTS: [&str; 7] = ["us", "gb", "es", "pt", "fr", "de", "it"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Id {
    BgColour,
    BgPicture,
    Swatch(usize),
    List,
    ListRow(usize),
    Browse,
    Mode(usize),
    H24,
    ShowDate,
    /// 0 = system default, 1.. = LAYOUTS
    Kb(usize),
    Web(usize),
    Ok,
    Cancel,
    Apply,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Tab,
    ShiftTab,
    Space,
    Enter,
    Up,
    Down,
    Esc,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    None,
    Redraw,
    Apply,
    Ok,
    Cancel,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Radio,
    Check,
    Button,
    Swatch,
    List,
}

struct Item {
    id: Id,
    rect: Rect,
    kind: Kind,
    label: String,
}

pub struct App {
    pub s: Settings,
    pub files: Vec<PathBuf>,
    pub sel: Option<usize>,
    pub scroll: usize,
    pub picture: bool,
    pub focus: Id,
    pub status: String,
    /// The board's model name, shown under the logo's title.
    pub machine: String,
    thumb: Option<Thumb>,
    pressed: Option<Id>,
    /// The open Browse dialog and its last clicked row, for double clicks.
    browse: Option<(FileDialog, Option<(usize, Instant)>)>,
    items: Vec<Item>,
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect::new(x, y, w, h)
}

fn build_items() -> Vec<Item> {
    let mut v = Vec::new();
    let mut add = |id, r: Rect, kind, label: &str| v.push(Item { id, rect: dp_rect(r.translate(0, HEADER)), kind, label: label.to_string() });
    add(Id::BgColour, rect(20, 28, 80, 18), Kind::Radio, "Colour");
    for i in 0..12 {
        let (col, row) = ((i % 6) as i32, (i / 6) as i32);
        add(Id::Swatch(i), rect(40 + col * 28, 50 + row * 26, 24, 22), Kind::Swatch, "");
    }
    add(Id::BgPicture, rect(20, 104, 80, 18), Kind::Radio, "Picture");
    add(Id::List, rect(40, 124, 220, ROW_H * VISIBLE_ROWS as i32 + 4), Kind::List, "");
    for (i, m) in ["Fill", "Fit", "Center"].iter().enumerate() {
        add(Id::Mode(i), rect(290 + i as i32 * 66, 144, 64, 18), Kind::Radio, m);
    }
    add(Id::Browse, rect(290, 186, 90, 24), Kind::Button, "Browse…");
    add(Id::H24, rect(20, 240, 200, 18), Kind::Check, "24-hour clock");
    add(Id::ShowDate, rect(240, 240, 200, 18), Kind::Check, "Show the date");
    let names = ["System default", "us", "gb", "es", "pt", "fr", "de", "it"];
    for (i, n) in names.iter().enumerate() {
        let (col, row) = ((i % 4) as i32, (i / 4) as i32);
        add(Id::Kb(i), rect(20 + col * 122, 286 + row * 22, 118, 18), Kind::Radio, n);
    }
    add(Id::Web(0), rect(20, 352, 340, 18), Kind::Radio, "Chromium 129 (fast, hardware video)");
    add(Id::Web(1), rect(20, 372, 340, 18), Kind::Radio, "Chromium 156 (newer, slower here)");
    add(Id::Ok, rect(260, 404, 80, 26), Kind::Button, "OK");
    add(Id::Cancel, rect(346, 404, 80, 26), Kind::Button, "Cancel");
    add(Id::Apply, rect(432, 404, 80, 26), Kind::Button, "Apply");
    v
}

const GROUPS: [(i32, i32, i32, i32, &str); 4] = [
    (8, 8, 504, 208, "Desktop"),
    (8, 222, 504, 40, "Clock"),
    (8, 268, 504, 60, "Keyboard layout"),
    (8, 334, 504, 62, "Web browser"),
];
const PREVIEW: Rect = Rect::new(290, 28 + HEADER, 164, 104);

impl App {
    pub fn new(s: Settings, mut files: Vec<PathBuf>, system_layout: Option<String>) -> App {
        let want = PathBuf::from(&s.wallpaper);
        let picture = !s.wallpaper.is_empty();
        if picture && !files.contains(&want) {
            files.insert(0, want.clone());
        }
        let sel = if picture { files.iter().position(|f| *f == want) } else { None };
        let mut app = App {
            s,
            files,
            sel,
            scroll: 0,
            picture,
            focus: Id::BgColour,
            status: String::new(),
            machine: scan::machine_name(),
            thumb: None,
            pressed: None,
            browse: None,
            items: build_items(),
        };
        if let Some(l) = system_layout {
            app.items[Self::kb_item()].label = format!("System ({l})");
        }
        app.show_selection();
        app
    }

    fn kb_item() -> usize {
        build_items().iter().position(|i| i.id == Id::Kb(0)).unwrap_or(0)
    }

    /// The settings as the user has set them now.
    pub fn result(&self) -> Settings {
        let mut s = self.s.clone();
        s.wallpaper = match (self.picture, self.sel) {
            (true, Some(i)) => self.files[i].to_string_lossy().into_owned(),
            _ => String::new(),
        };
        s
    }

    fn show_selection(&mut self) {
        self.thumb = self.sel.and_then(|i| scan::thumbnail(&self.files[i]));
        if let Some(i) = self.sel {
            if i < self.scroll {
                self.scroll = i;
            } else if i >= self.scroll + VISIBLE_ROWS {
                self.scroll = i + 1 - VISIBLE_ROWS;
            }
        }
    }

    fn select(&mut self, i: usize) {
        if i < self.files.len() && self.sel != Some(i) {
            self.sel = Some(i);
            self.show_selection();
        }
        self.picture = true;
    }

    fn checked(&self, id: Id) -> bool {
        match id {
            Id::BgColour => !self.picture,
            Id::BgPicture => self.picture,
            Id::Swatch(i) => self.s.desktop.eq_ignore_ascii_case(&format!("#{:06x}", SWATCHES[i])),
            Id::Mode(i) => self.s.mode == Mode::ALL[i],
            Id::H24 => self.s.h24,
            Id::ShowDate => self.s.show_date,
            Id::Kb(0) => self.s.layout.is_none(),
            Id::Kb(i) => self.s.layout.as_deref() == Some(LAYOUTS[i - 1]),
            Id::Web(i) => self.s.browser == i,
            _ => false,
        }
    }

    fn activate(&mut self, id: Id) -> Action {
        match id {
            Id::BgColour => self.picture = false,
            Id::BgPicture => {
                self.picture = true;
                if self.sel.is_none() && !self.files.is_empty() {
                    self.select(0);
                }
            }
            Id::Swatch(i) => {
                self.s.desktop = format!("#{:06x}", SWATCHES[i]);
                self.picture = false;
            }
            Id::ListRow(r) => self.select(self.scroll + r),
            Id::Browse => self.browse = Some((FileDialog::new(Purpose::Picture, self.browse_dir(), String::new()), None)),
            Id::Mode(i) => self.s.mode = Mode::ALL[i],
            Id::H24 => self.s.h24 = !self.s.h24,
            Id::ShowDate => self.s.show_date = !self.s.show_date,
            Id::Kb(i) => self.s.layout = (i > 0).then(|| LAYOUTS[i - 1].to_string()),
            Id::Web(i) => self.s.browser = i.min(BROWSERS.len() - 1),
            Id::Ok => return Action::Ok,
            Id::Cancel => return Action::Cancel,
            Id::Apply => return Action::Apply,
            Id::List => {}
        }
        Action::Redraw
    }

    fn hit(&self, x: i32, y: i32) -> Option<Id> {
        let it = self.items.iter().find(|it| it.rect.contains(x, y))?;
        if it.id != Id::List {
            return Some(it.id);
        }
        let row = ((y - it.rect.y - 2) / dp(ROW_H)) as usize;
        let row = row.min(VISIBLE_ROWS - 1);
        Some(if self.scroll + row < self.files.len() { Id::ListRow(row) } else { Id::List })
    }

    fn focus_id(id: Id) -> Id {
        if let Id::ListRow(_) = id { Id::List } else { id }
    }

    /// Where Browse starts: beside the chosen picture, else ~/Pictures, else home.
    fn browse_dir(&self) -> PathBuf {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/".into()));
        let beside = self.sel.and_then(|i| self.files[i].parent()).map(Path::to_path_buf);
        [beside, Some(home.join("Pictures"))].into_iter().flatten().find(|d| d.is_dir()).unwrap_or(home)
    }

    fn browse_click(&mut self, x: i32, y: i32) {
        let Some((d, last)) = &mut self.browse else { return };
        let (w, h) = size();
        match dialog_hit(d, w, h, x, y) {
            DialogHit::Entry(i) => {
                let again = last.is_some_and(|(j, t)| j == i && t.elapsed() < DOUBLE_CLICK);
                *last = Some((i, Instant::now()));
                d.sel = Some(i);
                d.name = if d.entries[i].dir { String::new() } else { d.entries[i].name.clone() };
                if again {
                    self.browse_ok();
                }
            }
            DialogHit::Up => {
                d.go_up();
                d.name.clear();
                *last = None;
            }
            DialogHit::Ok => self.browse_ok(),
            DialogHit::Cancel => self.browse = None,
            _ => {}
        }
    }

    /// Opens the selected folder, or takes the selected picture.
    fn browse_ok(&mut self) {
        let Some((d, last)) = &mut self.browse else { return };
        let Some(i) = d.sel else { return };
        *last = None;
        if !d.activate(i) {
            d.name.clear();
            return;
        }
        let Some(path) = d.target() else { return };
        self.browse = None;
        self.choose(path);
    }

    /// Selects a picture, adding it to the list when it is new there.
    fn choose(&mut self, path: PathBuf) {
        let at = self.files.iter().position(|f| *f == path).unwrap_or_else(|| {
            self.files.insert(0, path);
            0
        });
        self.sel = Some(at);
        self.picture = true;
        self.show_selection();
        self.status = if self.thumb.is_none() { "Cannot read that picture.".into() } else { String::new() };
    }

    fn browse_key(&mut self, key: Key) -> Action {
        let Some((d, _)) = &mut self.browse else { return Action::None };
        match key {
            Key::Up => d.step(-1),
            Key::Down => d.step(1),
            Key::Enter => self.browse_ok(),
            Key::Esc => self.browse = None,
            _ => return Action::None,
        }
        Action::Redraw
    }

    pub fn pointer_button(&mut self, x: i32, y: i32, down: bool) -> Action {
        if self.browse.is_some() {
            if down {
                self.browse_click(x, y);
            }
            return Action::Redraw;
        }
        let hit = self.hit(x, y);
        if down {
            let Some(id) = hit else { return Action::None };
            self.focus = Self::focus_id(id);
            let is_button = matches!(id, Id::Ok | Id::Cancel | Id::Apply | Id::Browse);
            if is_button {
                self.pressed = Some(id);
                return Action::Redraw;
            }
            return self.activate(id);
        }
        let was = self.pressed.take();
        match (was, hit) {
            (Some(a), Some(b)) if a == b => self.activate(a),
            (Some(_), _) => Action::Redraw,
            _ => Action::None,
        }
    }

    pub fn scroll_by(&mut self, rows: i32) -> Action {
        if let Some((d, _)) = &mut self.browse {
            d.scroll_by(rows as isize);
            return Action::Redraw;
        }
        let max = self.files.len().saturating_sub(VISIBLE_ROWS) as i32;
        let new = (self.scroll as i32 + rows).clamp(0, max.max(0)) as usize;
        if new == self.scroll {
            return Action::None;
        }
        self.scroll = new;
        Action::Redraw
    }

    fn tab_order(&self) -> Vec<Id> {
        self.items.iter().map(|it| it.id).collect()
    }

    fn move_focus(&mut self, back: bool) {
        let order = self.tab_order();
        let at = order.iter().position(|i| *i == self.focus).unwrap_or(0);
        let n = order.len();
        self.focus = order[if back { (at + n - 1) % n } else { (at + 1) % n }];
    }

    fn move_selection(&mut self, delta: i32) {
        if self.files.is_empty() {
            return;
        }
        let at = self.sel.map_or(-1, |i| i as i32);
        let to = (at + delta).clamp(0, self.files.len() as i32 - 1) as usize;
        self.select(to);
    }

    pub fn key(&mut self, key: Key) -> Action {
        if self.browse.is_some() {
            return self.browse_key(key);
        }
        match key {
            Key::Tab | Key::ShiftTab => {
                self.move_focus(key == Key::ShiftTab);
                Action::Redraw
            }
            Key::Space | Key::Enter => self.activate(self.focus),
            Key::Up | Key::Down if self.focus == Id::List => {
                self.move_selection(if key == Key::Up { -1 } else { 1 });
                Action::Redraw
            }
            Key::Esc => Action::Cancel,
            _ => Action::None,
        }
    }

    pub fn render(&self) -> Pixmap {
        let (w, h) = size();
        let mut pm = new_pixmap(w, h);
        fill_rect(&mut pm, Rect::new(0, 0, w, h), FACE);
        for (x, y, w, h, title) in GROUPS {
            group(&mut pm, dp_rect(rect(x, y + HEADER, w, h)), title);
        }
        self.draw_header(&mut pm);
        for it in &self.items {
            self.draw_item(&mut pm, it);
        }
        self.draw_preview(&mut pm);
        self.draw_captions(&mut pm);
        if let Some((d, _)) = &self.browse {
            draw_file_dialog(&mut pm, d, w, h);
        }
        pm
    }

    fn draw_header(&self, pm: &mut Pixmap) {
        let r = dp_rect(rect(8, 8, W - 16, 58));
        sunken_field(pm, r, FIELD);
        if let Some(mark) = logo(dp(48)) {
            blit(pm, r.x + dp(12), r.y + dp(5), &mark);
        }
        let x = r.x + dp(12 + 48 + 14);
        text::draw_bold(pm, x, r.y + dp(7), "RISC-95", 24.0 / FONT_SIZE * app_font(), TEXT);
        let about = format!("Version {}   {}", env!("CARGO_PKG_VERSION"), self.machine);
        text::draw(pm, x, r.y + dp(36), &text::fit(about.trim_end(), app_font(), false, r.right() - x - dp(8)), app_font(), TEXT);
    }

    fn draw_captions(&self, pm: &mut Pixmap) {
        let name = match (self.picture, self.sel) {
            (true, Some(i)) => self.files[i].file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            (true, None) => "No pictures found".to_string(),
            _ => self.s.desktop.clone(),
        };
        let size = app_font();
        text::draw(pm, dp(290), dp(170 + HEADER), &text::fit(&name, size, false, dp(210)), size, TEXT);
        text::draw(pm, dp(12), dp(410 + HEADER), &text::fit(&self.status, size, false, dp(240)), size, TEXT);
    }

    fn draw_item(&self, pm: &mut Pixmap, it: &Item) {
        let r = it.rect;
        let focused = self.focus == it.id;
        match it.kind {
            Kind::Radio => {
                radio(pm, r.x, r.y + dp(2), self.checked(it.id));
                label(pm, r, dp(20), &it.label, focused);
            }
            Kind::Check => {
                check(pm, r.x, r.y + dp(2), self.checked(it.id));
                label(pm, r, dp(20), &it.label, focused);
            }
            Kind::Swatch => {
                let c = Rgb::hex(SWATCHES[match it.id { Id::Swatch(i) => i, _ => 0 }]);
                fill_rect(pm, r, c);
                bevel_rect(pm, r, Bevel::Sunken);
                if self.checked(it.id) {
                    ring(pm, r.inset(dp(3)), LIGHT);
                    ring(pm, r.inset(dp(3) + 1), DARKEST);
                }
                if focused {
                    dotted(pm, r.inset(-2));
                }
            }
            Kind::Button => {
                let down = self.pressed == Some(it.id);
                button(pm, r, down);
                let (tw, lh) = (text::measure(&it.label, app_font()), text::line_height(app_font()));
                let d = i32::from(down);
                text::draw(pm, r.x + (r.w - tw) / 2 + d, r.y + (r.h - lh) / 2 + d, &it.label, app_font(), TEXT);
                if focused {
                    dotted(pm, r.inset(4));
                }
            }
            Kind::List => self.draw_list(pm, r, focused),
        }
    }

    fn draw_list(&self, pm: &mut Pixmap, r: Rect, focused: bool) {
        sunken_field(pm, r, FIELD);
        let inner = r.inset(2);
        let (bar_w, row_h, size) = (dp(14), dp(ROW_H), app_font());
        let text_w = inner.w - bar_w - dp(6);
        for row in 0..VISIBLE_ROWS {
            let Some(path) = self.files.get(self.scroll + row) else { break };
            let y = inner.y + row as i32 * row_h;
            let on = self.sel == Some(self.scroll + row);
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if on {
                fill_rect(pm, rect(inner.x, y, inner.w - bar_w, row_h), SELECT);
            }
            let color = if on { SELECT_TEXT } else { TEXT };
            text::draw(pm, inner.x + dp(3), y + (row_h - text::line_height(size)) / 2, &text::fit(&name, size, false, text_w), size, color);
        }
        let track = rect(inner.right() - bar_w, inner.y, bar_w, inner.h);
        fill_rect(pm, track, HILITE);
        let total = self.files.len().max(VISIBLE_ROWS);
        let thumb_h = (track.h * VISIBLE_ROWS as i32 / total as i32).max(dp(12));
        let span = (track.h - thumb_h).max(0);
        let max_scroll = (total - VISIBLE_ROWS).max(1) as i32;
        let y = track.y + span * self.scroll as i32 / max_scroll;
        button(pm, rect(track.x, y, bar_w, thumb_h), false);
        if focused {
            dotted(pm, rect(inner.x + 1, inner.y + 1, inner.w - bar_w - 2, inner.h - 2));
        }
    }

    fn draw_preview(&self, pm: &mut Pixmap) {
        let frame = dp_rect(PREVIEW);
        sunken_field(pm, frame, Rgb::hex(0));
        let area = frame.inset(2);
        let desk = parse_hex(&self.s.desktop).unwrap_or(DESKTOP);
        fill_rect(pm, area, desk);
        if !self.picture {
            return;
        }
        let Some(t) = &self.thumb else { return };
        let (iw, ih) = (t.img.width() as f32, t.img.height() as f32);
        let (bw, bh) = (area.w as f32, area.h as f32);
        let scale = match self.s.mode {
            Mode::Fill => (bw / iw).max(bh / ih),
            Mode::Fit => (bw / iw).min(bh / ih),
            Mode::Center => bw / 1920.0 * t.orig_w as f32 / iw,
        };
        for dy in 0..area.h {
            for dx in 0..area.w {
                let sx = iw / 2.0 + (dx as f32 + 0.5 - bw / 2.0) / scale;
                let sy = ih / 2.0 + (dy as f32 + 0.5 - bh / 2.0) / scale;
                if sx < 0.0 || sy < 0.0 || sx >= iw || sy >= ih {
                    continue;
                }
                let p = t.img.get_pixel(sx as u32, sy as u32).0;
                let a = p[3] as u32;
                let mix = |s: u8, d: u8| ((s as u32 * a + d as u32 * (255 - a)) / 255) as u8;
                put_px(pm, area.x + dx, area.y + dy, Rgb(mix(p[0], desk.0), mix(p[1], desk.1), mix(p[2], desk.2)));
            }
        }
    }
}

fn parse_hex(s: &str) -> Option<Rgb> {
    let h = s.strip_prefix('#')?;
    (h.len() == 6).then(|| u32::from_str_radix(h, 16).ok()).flatten().map(Rgb::hex)
}

fn ring(pm: &mut Pixmap, r: Rect, c: Rgb) {
    hline(pm, r.x, r.y, r.w, c);
    hline(pm, r.x, r.bottom() - 1, r.w, c);
    vline(pm, r.x, r.y, r.h, c);
    vline(pm, r.right() - 1, r.y, r.h, c);
}

fn dotted(pm: &mut Pixmap, r: Rect) {
    for x in r.x..r.right() {
        if (x - r.x) % 2 == 0 {
            put_px(pm, x, r.y, DARKEST);
            put_px(pm, x, r.bottom() - 1, DARKEST);
        }
    }
    for y in r.y..r.bottom() {
        if (y - r.y) % 2 == 0 {
            put_px(pm, r.x, y, DARKEST);
            put_px(pm, r.right() - 1, y, DARKEST);
        }
    }
}

/// An etched frame with the title in the top edge.
fn group(pm: &mut Pixmap, r: Rect, title: &str) {
    let size = app_font();
    let top = r.y + dp(7);
    let f = rect(r.x, top, r.w, r.bottom() - top);
    ring(pm, f, SHADOW);
    ring(pm, f.translate(1, 1), LIGHT);
    let tw = text::measure_bold(title, size);
    fill_rect(pm, rect(r.x + dp(8), r.y, tw + dp(8), dp(15)), FACE);
    text::draw_bold(pm, r.x + dp(12), r.y, title, size, TEXT);
}

fn label(pm: &mut Pixmap, r: Rect, dx: i32, s: &str, focused: bool) {
    let size = app_font();
    let lh = text::line_height(size);
    let w = text::measure(s, size);
    text::draw(pm, r.x + dx, r.y + (r.h - lh) / 2, s, size, TEXT);
    if focused {
        dotted(pm, rect(r.x + dx - 2, r.y + 1, w + 4, r.h - 2));
    }
}

fn check(pm: &mut Pixmap, x: i32, y: i32, on: bool) {
    sunken_field(pm, rect(x, y, dp(13), dp(13)), FIELD);
    if on {
        draw_scaled(pm, (x, y), (13, 13), app_scale(), |p| {
            for (dx, dy) in [(3, 6), (4, 7), (5, 8), (6, 7), (7, 6), (8, 5), (9, 4)] {
                put_px(p, dx, dy, TEXT);
                put_px(p, dx, dy + 1, TEXT);
            }
        });
    }
}

fn radio(pm: &mut Pixmap, x: i32, y: i32, on: bool) {
    let n = dp(13);
    let (c, unit) = ((n - 1) as f32 / 2.0, n as f32 / 13.0);
    for py in 0..n {
        for px in 0..n {
            let (dx, dy) = ((px as f32 - c) / unit, (py as f32 - c) / unit);
            let d = (dx * dx + dy * dy).sqrt();
            if d > 6.5 {
                continue;
            }
            let col = if d > 5.2 {
                if dx + dy < 0.0 { SHADOW } else { LIGHT }
            } else if d > 4.2 {
                if dx + dy < 0.0 { DARKEST } else { HILITE }
            } else if on && d < 2.6 {
                TEXT
            } else {
                FIELD
            };
            put_px(pm, x + px, y + py, col);
        }
    }
}
