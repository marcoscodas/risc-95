//! The two-panel window: state, layout, keys, mouse and drawing. No Wayland here.

use crate::ops::{self, Job, Kind};
use crate::panel::{Panel, Row};
use risc95_client::keys as k;
use risc95_client::{Event, KeyEvent, BTN_LEFT};
use risc95_ui::text::{draw, draw_bold, fit, line_height, measure, measure_bold};
use risc95_ui::theme::*;
use risc95_ui::widgets::*;
use risc95_ui::Pixmap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The size the window asks for.
pub fn start_size() -> (i32, i32) {
    (dp(820), dp(480))
}

const PAD: i32 = 6;
const ROW_H: i32 = 18;
const HEAD_H: i32 = 22;
const COLS_H: i32 = 18;
const BAR_W: i32 = 14;
const STATUS_H: i32 = 22;
const KEYS_H: i32 = 26;
const SIZE_W: i32 = 66;
const DATE_W: i32 = 122;
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
const MARK: Rgb = Rgb::hex(0xa8281c);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmd {
    Rename,
    Open,
    Edit,
    Copy,
    Move,
    NewFolder,
    Delete,
    Quit,
}

/// The function keys, in the order of the key bar: number, keysym, label.
pub const KEYS: [(u8, u32, &str, Cmd); 8] = [
    (2, 0xffbf, "Rename", Cmd::Rename),
    (3, 0xffc0, "Open", Cmd::Open),
    (4, 0xffc1, "Edit", Cmd::Edit),
    (5, 0xffc2, "Copy", Cmd::Copy),
    (6, 0xffc3, "Move", Cmd::Move),
    (7, 0xffc4, "Folder", Cmd::NewFolder),
    (8, 0xffc5, "Delete", Cmd::Delete),
    (10, 0xffc7, "Quit", Cmd::Quit),
];
const INSERT: u32 = 0xff63;

/// What the window loop must do on the app's behalf.
#[derive(Clone, PartialEq, Debug)]
pub enum Effect {
    /// Open with the default application.
    Open(PathBuf),
    /// Open in RISC-95 Write.
    Edit(PathBuf),
}

/// A name being typed in place. `fresh`: the first typed character replaces it.
struct Edit {
    text: String,
    fresh: bool,
}

pub struct App {
    pub panels: [Panel; 2],
    pub active: usize,
    pub status: String,
    pub quit: bool,
    pub dirty: bool,
    w: i32,
    h: i32,
    hidden: bool,
    edit: Option<Edit>,
    job: Option<Job>,
    quit_asked: bool,
    pressed: Option<usize>,
    sliding: Option<usize>,
    last_click: Option<(usize, usize, Instant)>,
}

pub struct PanelLayout {
    pub head: Rect,
    cols: Rect,
    pub list: Rect,
    track: Rect,
    size_w: i32,
    date_w: i32,
}

fn panel_layout(w: i32, h: i32, side: usize) -> PanelLayout {
    let (pad, bar) = (dp(PAD), dp(BAR_W));
    let pw = (w - 3 * pad) / 2;
    let x = pad + side as i32 * (pw + pad);
    let head = Rect::new(x, pad, pw, dp(HEAD_H));
    let cols = Rect::new(x, head.bottom() + 1, pw, dp(COLS_H));
    let bottom = status_rect(w, h).y - pad;
    let list = Rect::new(x, cols.bottom(), pw, (bottom - cols.bottom()).max(dp(ROW_H) + 4));
    let inner = list.inset(2);
    let track = Rect::new(inner.right() - bar, inner.y, bar, inner.h);
    let size_w = if pw >= dp(230) { dp(SIZE_W) } else { 0 };
    let date_w = if pw >= dp(330) { dp(DATE_W) } else { 0 };
    PanelLayout { head, cols, list, track, size_w, date_w }
}

pub fn key_rect(w: i32, h: i32, i: usize) -> Rect {
    let n = KEYS.len() as i32;
    let (pad, gap) = (dp(PAD), dp(4));
    let step = (w - 2 * pad + gap) / n;
    Rect::new(pad + i as i32 * step, h - pad - dp(KEYS_H), step - gap, dp(KEYS_H))
}

fn status_rect(w: i32, h: i32) -> Rect {
    let pad = dp(PAD);
    Rect::new(pad, h - 2 * pad - dp(KEYS_H) - dp(STATUS_H), w - 2 * pad, dp(STATUS_H))
}

/// Where text goes to sit in the middle of r.
fn text_y(r: Rect) -> i32 {
    r.y + (r.h - line_height(app_font())) / 2
}

fn visible_rows(l: &PanelLayout) -> usize {
    ((l.list.h - 4) / dp(ROW_H)).max(1) as usize
}

pub fn size_text(n: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if n < 1024 {
        return format!("{n} B");
    }
    let (mut v, mut u) = (n as f64 / 1024.0, 0);
    while v >= 999.5 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if v < 9.95 { format!("{v:.1} {}", UNITS[u]) } else { format!("{v:.0} {}", UNITS[u]) }
}

/// "2026-12-21 14:07" in local time.
fn date_text(t: SystemTime) -> String {
    let Ok(d) = t.duration_since(UNIX_EPOCH) else { return String::new() };
    let secs = d.as_secs() as libc::time_t;
    // Safety: localtime_r only fills the struct we own; a null return is checked.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&secs, &mut tm).is_null() {
            return String::new();
        }
        tm
    };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min)
}

impl App {
    pub fn new(left: &Path, right: &Path) -> App {
        let (w, h) = start_size();
        App {
            panels: [Panel::new(left, false), Panel::new(right, false)],
            active: 0,
            status: String::new(),
            quit: false,
            dirty: true,
            w,
            h,
            hidden: false,
            edit: None,
            job: None,
            quit_asked: false,
            pressed: None,
            sliding: None,
            last_click: None,
        }
    }

    pub fn size(&self) -> (i32, i32) {
        (self.w, self.h)
    }

    pub fn layout(&self, side: usize) -> PanelLayout {
        panel_layout(self.w, self.h, side)
    }

    fn visible(&self) -> usize {
        visible_rows(&self.layout(self.active))
    }

    fn panel(&mut self) -> &mut Panel {
        &mut self.panels[self.active]
    }

    pub fn title(&self) -> String {
        format!("RISC-95 File Commander - {}", self.panels[self.active].dir.display())
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    fn say(&mut self, msg: impl Into<String>) {
        self.status = msg.into();
        self.dirty = true;
    }

    /// Finishes file work and picks up changes made by other programs.
    pub fn tick(&mut self) {
        if let Some(msg) = self.job.as_ref().and_then(Job::finished) {
            self.job = None;
            self.quit_asked = false;
            self.say(msg);
            self.refresh_all();
        }
        if self.edit.is_none() && self.job.is_none() && self.panels.iter().any(Panel::changed_on_disk) {
            self.refresh_all();
        }
    }

    fn refresh_all(&mut self) {
        let hidden = self.hidden;
        for (side, p) in self.panels.iter_mut().enumerate() {
            p.refresh(hidden);
            p.scroll(0, visible_rows(&panel_layout(self.w, self.h, side)));
        }
        self.dirty = true;
    }

    pub fn event(&mut self, ev: Event) -> Option<Effect> {
        match ev {
            Event::Close => self.ask_quit(),
            Event::Resize { w, h, .. } => {
                (self.w, self.h) = (w.max(1), h.max(1));
                let n = self.visible();
                self.panels.iter_mut().for_each(|p| p.reveal(n));
                self.dirty = true;
            }
            Event::PointerMove { y, .. } => {
                if let Some(side) = self.sliding {
                    self.slide(side, y);
                }
            }
            Event::Button { x, y, button: BTN_LEFT, down: true } => return self.press(x, y),
            Event::Button { x, y, button: BTN_LEFT, down: false } => return self.release(x, y),
            Event::Scroll { dy } => {
                let (n, step) = (self.visible(), if dy > 0.0 { 3 } else { -3 });
                self.panel().scroll(step, n);
                self.dirty = true;
            }
            Event::Key(key) => return self.key(&key),
            _ => {}
        }
        None
    }

    fn ask_quit(&mut self) {
        if self.job.is_some() && !self.quit_asked {
            self.quit_asked = true;
            self.say("Still working on files. Quit again to stop here.");
        } else {
            self.quit = true;
        }
    }

    fn slide(&mut self, side: usize, y: i32) {
        let l = self.layout(side);
        let n = visible_rows(&l);
        let p = &mut self.panels[side];
        let max = p.rows.len().saturating_sub(n) as i32;
        let thumb = thumb_height(&l.track, n, p.rows.len());
        let span = (l.track.h - thumb).max(1);
        p.top = ((y - l.track.y - thumb / 2).clamp(0, span) * max / span) as usize;
        self.dirty = true;
    }

    fn press(&mut self, x: i32, y: i32) -> Option<Effect> {
        self.dirty = true;
        self.commit_edit();
        if let Some(i) = (0..KEYS.len()).find(|&i| key_rect(self.w, self.h, i).contains(x, y)) {
            self.pressed = Some(i);
            return None;
        }
        for side in 0..2 {
            let l = self.layout(side);
            if l.track.contains(x, y) {
                self.active = side;
                self.sliding = Some(side);
                self.slide(side, y);
            } else if l.list.inset(2).contains(x, y) {
                self.active = side;
                let i = self.panels[side].top + ((y - l.list.y - 2) / dp(ROW_H)) as usize;
                return self.click_row(side, i);
            } else if l.head.contains(x, y) {
                self.active = side;
            }
        }
        None
    }

    fn click_row(&mut self, side: usize, i: usize) -> Option<Effect> {
        if i >= self.panels[side].rows.len() {
            return None;
        }
        self.panels[side].cur = i;
        let twice = self.last_click.is_some_and(|(s, r, t)| (s, r) == (side, i) && t.elapsed() < DOUBLE_CLICK);
        self.last_click = (!twice).then(|| (side, i, Instant::now()));
        if twice { self.run(Cmd::Open) } else { None }
    }

    fn release(&mut self, x: i32, y: i32) -> Option<Effect> {
        self.sliding = None;
        let i = self.pressed.take()?;
        self.dirty = true;
        if key_rect(self.w, self.h, i).contains(x, y) { self.run(KEYS[i].3) } else { None }
    }

    fn key(&mut self, key: &KeyEvent) -> Option<Effect> {
        self.dirty = true;
        if self.edit.is_some() {
            self.edit_key(key);
            return None;
        }
        if let Some((_, _, _, cmd)) = KEYS.iter().find(|(_, sym, _, _)| *sym == key.sym) {
            return self.run(*cmd);
        }
        let page = self.visible() as isize;
        match key.sym {
            k::TAB => self.active = 1 - self.active,
            k::UP => self.panel().step(-1),
            k::DOWN => self.panel().step(1),
            k::PAGE_UP => self.panel().step(-page),
            k::PAGE_DOWN => self.panel().step(page),
            k::HOME => self.panel().step(isize::MIN / 2),
            k::END => self.panel().step(isize::MAX / 2),
            k::RETURN | k::KP_ENTER => return self.run(Cmd::Open),
            k::BACKSPACE => self.go_up(),
            k::DELETE => return self.run(Cmd::Delete),
            INSERT => self.mark_and_step(),
            _ if key.text == " " => self.mark_and_step(),
            _ if key.mods.ctrl && key.sym == u32::from(b'h') => {
                self.hidden = !self.hidden;
                self.refresh_all();
                self.say(if self.hidden { "Showing hidden files." } else { "Hidden files are not shown." });
            }
            _ if !key.mods.ctrl => self.jump_to(&key.text),
            _ => {}
        }
        let n = self.visible();
        self.panel().reveal(n);
        None
    }

    fn mark_and_step(&mut self) {
        self.panel().toggle_mark();
        self.panel().step(1);
    }

    /// The next row that starts with the typed letter.
    fn jump_to(&mut self, text: &str) {
        let want = text.to_lowercase();
        if want.trim().is_empty() || want.chars().any(char::is_control) {
            return;
        }
        let p = self.panel();
        let n = p.rows.len();
        if let Some(i) = (1..=n).map(|d| (p.cur + d) % n).find(|&i| p.rows[i].name.to_lowercase().starts_with(&want)) {
            p.cur = i;
        }
    }

    fn go_up(&mut self) {
        if let Some(up) = self.panel().dir.parent().map(Path::to_path_buf) {
            self.enter(&up);
        }
    }

    fn enter(&mut self, dir: &Path) {
        let (hidden, n) = (self.hidden, self.visible());
        match self.panel().enter(dir, hidden) {
            Ok(()) => self.say(""),
            Err(e) => self.say(format!("Cannot open {}: {e}", dir.display())),
        }
        self.panel().reveal(n);
    }

    pub fn run(&mut self, cmd: Cmd) -> Option<Effect> {
        self.dirty = true;
        let row = self.panels[self.active].row().cloned();
        match cmd {
            Cmd::Open => {
                let r = row?;
                if !r.dir {
                    self.say(format!("Opening {}", r.name));
                    return Some(Effect::Open(r.path));
                }
                self.enter(&r.path);
            }
            Cmd::Edit => {
                if let Some(r) = row.filter(|r| !r.dir) {
                    return Some(Effect::Edit(r.path));
                }
                self.say("Choose a text file to edit.");
            }
            Cmd::Rename => {
                if let Some(r) = row.filter(|r| !r.up) {
                    self.edit = Some(Edit { text: r.name, fresh: false });
                }
            }
            Cmd::NewFolder => self.new_folder(),
            Cmd::Copy => self.start(Kind::Copy),
            Cmd::Move => self.start(Kind::Move),
            Cmd::Delete => self.start(Kind::Trash),
            Cmd::Quit => self.ask_quit(),
        }
        None
    }

    /// Copy and move go from the active panel to the other one.
    fn start(&mut self, kind: Kind) {
        if self.job.is_some() {
            return self.say("Still working on the last files.");
        }
        let files = self.panels[self.active].targets();
        if files.is_empty() {
            return self.say("Choose a file first.");
        }
        let to = self.panels[1 - self.active].dir.clone();
        if kind == Kind::Move && to == self.panels[self.active].dir {
            return self.say("Both panels show the same folder.");
        }
        self.say(format!("{} {}...", kind.doing(), if files.len() == 1 { "1 item".into() } else { format!("{} items", files.len()) }));
        self.panel().marked.clear();
        self.job = Some(Job::start(kind, files, to));
    }

    fn new_folder(&mut self) {
        match ops::new_folder(&self.panels[self.active].dir) {
            Ok(path) => {
                self.refresh_all();
                let n = self.visible();
                self.panel().point_at(&path);
                self.panel().reveal(n);
                let text = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                self.edit = Some(Edit { text, fresh: true });
            }
            Err(e) => self.say(format!("No folder made: {e}")),
        }
    }

    fn edit_key(&mut self, key: &KeyEvent) {
        let Some(ed) = &mut self.edit else { return };
        match key.sym {
            k::ESCAPE => self.edit = None,
            k::RETURN | k::KP_ENTER => self.commit_edit(),
            k::BACKSPACE => {
                if ed.fresh {
                    ed.text.clear();
                }
                ed.text.pop();
                ed.fresh = false;
            }
            _ if !key.text.is_empty() && !key.mods.ctrl && !key.text.chars().any(char::is_control) => {
                if std::mem::take(&mut ed.fresh) {
                    ed.text.clear();
                }
                ed.text.push_str(&key.text);
            }
            _ => {}
        }
    }

    fn commit_edit(&mut self) {
        let Some(ed) = self.edit.take() else { return };
        let Some(old) = self.panels[self.active].row().map(|r| r.path.clone()) else { return };
        // A name that is not valid Unicode is shown approximately; leave it alone unless edited.
        if old.file_name().is_some_and(|n| n.to_string_lossy() == ed.text) {
            return;
        }
        match ops::rename(&old, &ed.text) {
            Ok(new) => {
                self.refresh_all();
                let n = self.visible();
                self.panel().point_at(&new);
                self.panel().reveal(n);
                self.say("");
            }
            Err(e) => self.say(e),
        }
    }

    pub fn render(&self) -> Pixmap {
        let mut pm = new_pixmap(self.w, self.h);
        fill_rect(&mut pm, Rect::new(0, 0, self.w, self.h), FACE);
        for side in 0..2 {
            self.draw_panel(&mut pm, side);
        }
        self.draw_status(&mut pm);
        for (i, (n, _, label, _)) in KEYS.iter().enumerate() {
            draw_key(&mut pm, key_rect(self.w, self.h, i), &format!("F{n}"), label, self.pressed == Some(i));
        }
        pm
    }

    fn draw_panel(&self, pm: &mut Pixmap, side: usize) {
        let (l, p) = (self.layout(side), &self.panels[side]);
        let active = side == self.active;
        if active {
            gradient_h(pm, l.head, TITLE_FROM, TITLE_TO);
        } else {
            fill_rect(pm, l.head, TITLE_INACTIVE);
        }
        let ink = if active { TITLE_TEXT } else { TITLE_TEXT_INACTIVE };
        let size = app_font();
        draw_bold(pm, l.head.x + dp(8), text_y(l.head), &fit(&p.dir.to_string_lossy(), size, true, l.head.w - dp(16)), size, ink);

        let (edge, cols_y) = (l.track.x, text_y(l.cols));
        draw(pm, l.cols.x + dp(26), cols_y, "Name", size, TEXT_DIM);
        if l.size_w > 0 {
            let x = edge - l.date_w - dp(8) - measure("Size", size);
            draw(pm, x, cols_y, "Size", size, TEXT_DIM);
        }
        if l.date_w > 0 {
            draw(pm, edge - l.date_w + dp(4), cols_y, "Modified", size, TEXT_DIM);
        }

        sunken_field(pm, l.list, FIELD);
        let n = visible_rows(&l);
        for (i, row) in p.rows.iter().enumerate().skip(p.top).take(n) {
            let y = l.list.y + 2 + (i - p.top) as i32 * dp(ROW_H);
            self.draw_row(pm, &l, y, row, active && i == p.cur, p.marked.contains(&row.path) && !row.up);
        }
        if !active {
            if let Some(i) = p.cur.checked_sub(p.top).filter(|i| *i < n && !p.rows.is_empty()) {
                let r = Rect::new(l.list.x + 2, l.list.y + 2 + i as i32 * dp(ROW_H), l.track.x - l.list.x - 2, dp(ROW_H));
                hline(pm, r.x, r.y, r.w, SHADOW);
                hline(pm, r.x, r.bottom() - 1, r.w, SHADOW);
            }
        }
        fill_rect(pm, l.track, HILITE);
        let thumb = thumb_height(&l.track, n, p.rows.len());
        let max = p.rows.len().saturating_sub(n).max(1) as i32;
        let y = l.track.y + (l.track.h - thumb) * (p.top as i32).min(max) / max;
        button(pm, Rect::new(l.track.x, y, l.track.w, thumb), false);
    }

    fn draw_row(&self, pm: &mut Pixmap, l: &PanelLayout, y: i32, row: &Row, cursor: bool, marked: bool) {
        let r = Rect::new(l.list.x + 2, y, l.track.x - l.list.x - 2, dp(ROW_H));
        let (size, ty, icon) = (app_font(), text_y(r), dp(ICON_SIZE));
        if cursor {
            fill_rect(pm, r, SELECT);
        }
        let ink = if cursor { SELECT_TEXT } else if marked { MARK } else { TEXT };
        let picture = if row.dir { folder_icon() } else { page_icon() };
        blit(pm, r.x + dp(3), y + (r.h - icon) / 2, &scaled(&picture, icon, icon));
        let name_x = r.x + dp(24);
        let name_w = r.right() - l.date_w - l.size_w - name_x - dp(4);
        if let Some(ed) = self.edit.as_ref().filter(|_| cursor) {
            return draw_edit(pm, Rect::new(name_x - dp(3), y, name_w + dp(3), r.h), ed);
        }
        if marked {
            draw_bold(pm, name_x, ty, &fit(&row.name, size, true, name_w), size, ink);
        } else {
            draw(pm, name_x, ty, &fit(&row.name, size, false, name_w), size, ink);
        }
        if l.size_w > 0 {
            let s = if row.up { String::new() } else if row.dir { "<DIR>".into() } else { size_text(row.size) };
            draw(pm, r.right() - l.date_w - dp(8) - measure(&s, size), ty, &s, size, ink);
        }
        if let Some(t) = row.modified.filter(|_| l.date_w > 0) {
            draw(pm, r.right() - l.date_w + dp(4), ty, &date_text(t), size, ink);
        }
    }

    fn draw_status(&self, pm: &mut Pixmap) {
        let r = status_rect(self.w, self.h);
        sunken_field(pm, r, FACE);
        let msg = if self.status.is_empty() { self.summary() } else { self.status.clone() };
        draw(pm, r.x + dp(8), text_y(r), &fit(&msg, app_font(), false, r.w - dp(16)), app_font(), TEXT);
    }

    /// "12 items", or the count and size of what is marked.
    fn summary(&self) -> String {
        let p = &self.panels[self.active];
        if p.marked.is_empty() {
            let n = p.rows.iter().filter(|r| !r.up).count();
            return if n == 1 { "1 item".into() } else { format!("{n} items") };
        }
        let bytes = p.rows.iter().filter(|r| !r.dir && p.marked.contains(&r.path)).map(|r| r.size).sum();
        format!("{} marked, {} in files", p.marked.len(), size_text(bytes))
    }
}

fn thumb_height(track: &Rect, visible: usize, total: usize) -> i32 {
    (track.h * visible as i32 / total.max(visible).max(1) as i32).max(dp(16)).min(track.h)
}

fn draw_edit(pm: &mut Pixmap, r: Rect, ed: &Edit) {
    fill_rect(pm, r, FIELD);
    for y in [r.y, r.bottom() - 1] {
        hline(pm, r.x, y, r.w, DARKEST);
    }
    vline(pm, r.x, r.y, r.h, DARKEST);
    vline(pm, r.right() - 1, r.y, r.h, DARKEST);
    let (size, x) = (app_font(), r.x + dp(3));
    let shown = fit(&ed.text, size, false, r.w - dp(8));
    let w = measure(&shown, size);
    if ed.fresh {
        fill_rect(pm, Rect::new(x - 1, r.y + 2, w + 2, r.h - 4), SELECT);
    }
    draw(pm, x, text_y(r), &shown, size, if ed.fresh { SELECT_TEXT } else { TEXT });
    if !ed.fresh {
        fill_rect(pm, Rect::new(x + w, r.y + 3, dp(1), r.h - 6), TEXT);
    }
}

/// A key bar button: the key in blue, then what it does.
fn draw_key(pm: &mut Pixmap, r: Rect, key: &str, label: &str, down: bool) {
    button(pm, r, down);
    let (d, size) = (i32::from(down), app_font());
    let kw = measure_bold(key, size) + dp(6);
    let x = r.x + ((r.w - kw - measure(label, size)) / 2).max(dp(4)) + d;
    draw_bold(pm, x, text_y(r) + d, key, size, TITLE_TO);
    draw(pm, x + kw, text_y(r) + d, &fit(label, size, false, r.right() - x - kw - 2), size, TEXT);
}

/// A sheet of paper with a folded corner.
fn page_icon() -> Pixmap {
    let mut pm = new_pixmap(16, 16);
    fill_rect(&mut pm, Rect::new(3, 1, 10, 14), SHADOW);
    fill_rect(&mut pm, Rect::new(4, 2, 8, 12), FIELD);
    for i in 0..3 {
        for x in 10 + i..13 {
            pm.data_mut()[((1 + i) * 16 + x) as usize * 4..][..4].fill(0);
        }
        put_px(&mut pm, 9 + i, 1 + i, SHADOW);
        put_px(&mut pm, 10 + i, 2 + i, SHADOW);
    }
    for y in [6, 8, 10, 12] {
        hline(&mut pm, 5, y, 6, TITLE_TO);
    }
    pm
}