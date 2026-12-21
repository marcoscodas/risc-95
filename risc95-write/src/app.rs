//! The writer: documents, menus, dialogs, keys and mouse, and what to redraw.

use crate::chrome::*;
use crate::config::{self, Prefs};
use crate::doc::{Doc, Prefix};
use crate::layout::Mode;
use crate::md;
use crate::page::{Page, ZOOMS};
use crate::toolbar::{self, bar_h};
use risc95_client::keys as k;
use risc95_client::{Damage, Event, KeyEvent, BTN_LEFT};
use risc95_ui::theme::dp;
use risc95_ui::widgets::new_pixmap;
use risc95_ui::Pixmap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MULTI_CLICK: Duration = Duration::from_millis(400);

/// What the window loop must do on the app's behalf.
#[derive(Clone, PartialEq, Debug)]
pub enum Effect {
    Clipboard(String),
    Paste,
    Fullscreen(bool),
    Quit,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Then {
    Quit,
    New,
    Open,
}

enum Modal {
    None,
    File(FileDialog, Option<(usize, Instant)>),
    Ask(Message, Ask),
}

enum Ask {
    Unsaved(Then),
    Overwrite(Purpose, PathBuf),
    Notice,
}

#[derive(Default)]
struct Dirty {
    full: bool,
    text: Option<(i32, i32)>,
    menu: bool,
    status: bool,
}

#[derive(Default, PartialEq)]
struct BarShown {
    states: Vec<toolbar::State>,
    look: toolbar::Look,
}

pub struct App {
    pub doc: Doc,
    pub page: Page,
    pub w: i32,
    pub h: i32,
    pub fullscreen: bool,
    pm: Pixmap,
    dirty: Dirty,
    menu: Option<usize>,
    hover: Option<usize>,
    peek: bool,
    look: toolbar::Look,
    tip: Option<(usize, Instant, bool)>,
    bar_shown: BarShown,
    modal: Modal,
    after_save: Option<Then>,
    drag: bool,
    click: Option<(Instant, (i32, i32), u8)>,
    pos: (i32, i32),
    words: usize,
    words_rev: u64,
    prefs_path: Option<PathBuf>,
    recovery_dir: Option<PathBuf>,
    docs_dir: PathBuf,
    quit: bool,
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

impl App {
    /// prefs_path None keeps preferences in memory only (tests).
    pub fn new(w: i32, h: i32, prefs_path: Option<PathBuf>) -> App {
        let prefs = prefs_path.as_deref().map(config::load).unwrap_or_default();
        let docs_dir = home().join("Documents");
        let mut app = App {
            doc: Doc::new(),
            page: Page::new(prefs.mode, prefs.zoom),
            w,
            h,
            fullscreen: false,
            pm: new_pixmap(w, h),
            dirty: Dirty { full: true, ..Dirty::default() },
            menu: None,
            hover: None,
            peek: false,
            look: toolbar::Look::default(),
            tip: None,
            bar_shown: BarShown::default(),
            modal: Modal::None,
            after_save: None,
            drag: false,
            click: None,
            pos: (0, 0),
            words: 0,
            words_rev: 0,
            recovery_dir: prefs_path.as_ref().map(|_| home().join(".local/state/risc95-write")),
            prefs_path,
            docs_dir,
            quit: false,
        };
        app.layout_area();
        app
    }

    pub fn pixmap(&self) -> &Pixmap {
        &self.pm
    }

    pub fn file_name(&self) -> String {
        match &self.doc.path {
            Some(p) => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            None => "Untitled".into(),
        }
    }

    pub fn title(&self) -> String {
        format!("{}{} - RISC-95 Write", self.file_name(), if self.doc.is_modified() { " *" } else { "" })
    }

    fn menu_visible(&self) -> bool {
        !self.fullscreen || self.peek || self.menu.is_some()
    }

    fn layout_area(&mut self) {
        let top = if self.fullscreen { 0 } else { bar_h() };
        self.page.set_area((0, top, self.w, self.h - top - status_h()));
        self.page.ensure_visible(&self.doc);
    }

    fn full(&mut self) {
        self.dirty.full = true;
    }

    fn mark_text(&mut self, band: (i32, i32)) {
        self.dirty.text = Some(match self.dirty.text {
            Some(t) => (t.0.min(band.0), t.1.max(band.1)),
            None => band,
        });
    }

    fn mark_all_text(&mut self) {
        let (_, y, _, h) = self.page.area;
        self.mark_text((y, y + h));
    }

    /// Redraws what changed and returns the damaged rectangle.
    pub fn render(&mut self) -> Option<Damage> {
        let d = std::mem::take(&mut self.dirty);
        let overlay = !matches!(self.modal, Modal::None) || self.menu.is_some();
        let full = d.full || overlay;
        let (_, ay, _, ah) = self.page.area;
        let mut band = if full { Some((ay, ay + ah)) } else { d.text };
        if full || d.menu {
            band = band.or(Some((0, 0)));
        }
        let mut dmg: Option<Damage> = None;
        let mut add = |y0: i32, y1: i32, w: i32| {
            let r = Damage { x: 0, y: y0, w, h: y1 - y0 };
            dmg = Some(dmg.map_or(r, |o| o.union(r)));
        };
        if let Some((y0, y1)) = band.filter(|b| b.1 > b.0) {
            self.page.draw(&mut self.pm, &self.doc, (y0, y1), true);
            add(y0, y1, self.w);
        }
        let bar_hit = d.menu || band.is_some_and(|b| b.0 < bar_h() && b.1 > 0);
        let shown = self.bar_now();
        let bar_changed = self.menu_visible() && shown != self.bar_shown;
        if self.menu_visible() && (full || bar_hit || bar_changed) {
            draw_menu_bar(&mut self.pm, self.w, self.menu);
            toolbar::draw_toolbar(&mut self.pm, self.w, &shown.states, shown.look);
            add(0, bar_h(), self.w);
            self.bar_shown = shown;
        }
        if let Some((i, _, true)) = self.tip.filter(|_| self.menu.is_none() && matches!(self.modal, Modal::None)) {
            toolbar::draw_tip(&mut self.pm, i);
            let r = toolbar::tip_rect(i);
            add(r.y, r.bottom(), self.w);
        }
        if full || d.status {
            let name = self.file_name();
            let view = if self.page.mode == Mode::Writer { "Writer" } else { "Markdown" };
            let s = Status { name: &name, modified: self.doc.is_modified(), words: self.words, view, zoom: self.page.zoom };
            draw_status(&mut self.pm, self.w, self.h - status_h(), &s);
            add(self.h - status_h(), self.h, self.w);
        }
        if let Some(m) = self.menu {
            let st = self.menu_state();
            draw_dropdown(&mut self.pm, m, self.hover, &st);
        }
        match &self.modal {
            Modal::File(fd, _) => draw_file_dialog(&mut self.pm, fd, self.w, self.h),
            Modal::Ask(msg, _) => draw_message(&mut self.pm, msg, self.w, self.h),
            Modal::None => {}
        }
        dmg
    }

    fn bar_now(&self) -> BarShown {
        BarShown { states: toolbar::states(&self.doc, self.page.mode).to_vec(), look: self.look }
    }

    /// Time left before the tooltip shows, if the pointer is waiting on a button.
    pub fn tip_wait(&self) -> Option<Duration> {
        let (_, since, shown) = self.tip?;
        if shown {
            return None;
        }
        Some(Duration::from_millis(toolbar::TIP_DELAY_MS).saturating_sub(since.elapsed()))
    }

    /// Shows the tooltip once the pointer has rested long enough. Returns true when it did.
    pub fn tick(&mut self) -> bool {
        match self.tip {
            Some((i, since, false)) if since.elapsed() >= Duration::from_millis(toolbar::TIP_DELAY_MS) => {
                self.tip = Some((i, since, true));
                true
            }
            _ => false,
        }
    }

    fn hide_tip(&mut self) {
        if let Some((i, _, true)) = self.tip.take() {
            let r = toolbar::tip_rect(i);
            self.mark_text((r.y, r.bottom()));
        }
        self.tip = None;
    }

    fn tool_look(&mut self, hover: Option<usize>) {
        let hover = hover.filter(|&i| self.menu_visible() && toolbar::states(&self.doc, self.page.mode)[i].enabled);
        if hover == self.look.hover {
            return;
        }
        self.look.hover = hover;
        self.hide_tip();
        self.tip = hover.map(|i| (i, Instant::now(), false));
    }

    fn menu_state(&self) -> MenuState {
        let mut checked = vec![if self.page.mode == Mode::Writer { Cmd::ViewWriter } else { Cmd::ViewMarkdown }];
        if self.fullscreen {
            checked.push(Cmd::FullScreen);
        }
        let (sel, writer) = (self.doc.has_selection(), self.page.mode == Mode::Writer);
        let enabled = move |c: Cmd| match c {
            Cmd::Cut | Cmd::Copy => sel,
            Cmd::Bold | Cmd::Italic | Cmd::Code | Cmd::Heading(_) | Cmd::Link => writer || true,
            _ => true,
        };
        MenuState { checked, enabled: Box::new(enabled) }
    }

    /// Recounts words when the text changed. Called when typing pauses.
    pub fn idle(&mut self) -> bool {
        if self.words_rev == self.doc.rev() {
            return false;
        }
        self.words = self.doc.word_count();
        self.words_rev = self.doc.rev();
        self.dirty.status = true;
        true
    }

    pub fn words_stale(&self) -> bool {
        self.words_rev != self.doc.rev()
    }

    pub fn event(&mut self, ev: Event) -> Vec<Effect> {
        let mut fx = Vec::new();
        match ev {
            Event::Resize { w, h, fullscreen } => {
                self.w = w;
                self.h = h;
                self.fullscreen = fullscreen;
                self.pm = new_pixmap(w, h);
                self.page.invalidate_all();
                self.layout_area();
                self.full();
            }
            Event::Close => self.exec(Cmd::Quit, &mut fx),
            Event::Key(key) => self.key(key, &mut fx),
            Event::PointerMove { x, y } => self.pointer_move(x, y),
            Event::PointerLeave => self.tool_look(None),
            Event::Button { x, y, button: BTN_LEFT, down } => self.button(x, y, down, &mut fx),
            Event::Button { .. } => {}
            Event::Scroll { dy } => self.scroll(dy),
        }
        fx
    }

    fn scroll(&mut self, dy: f64) {
        if let Modal::File(fd, _) = &mut self.modal {
            fd.scroll_by(if dy > 0.0 { 3 } else { -3 });
            self.full();
            return;
        }
        self.page.scroll_by(&self.doc, dp((dy * 3.0) as i32));
        self.mark_all_text();
    }

    fn pointer_move(&mut self, x: i32, y: i32) {
        self.pos = (x, y);
        if self.fullscreen {
            let peek = y <= 1 || (self.peek && y < bar_h());
            if peek != self.peek {
                self.peek = peek;
                self.full();
            }
        }
        if !matches!(self.modal, Modal::None) {
            return;
        }
        if self.menu.is_none() {
            self.tool_look(toolbar::hit(x, y).filter(|_| self.menu_visible()));
        }
        if let Some(m) = self.menu {
            let over = title_at(x, y).filter(|&t| t != m);
            if let Some(t) = over {
                self.menu = Some(t);
                self.hover = None;
                self.full();
                return;
            }
            let hover = item_at(m, x, y);
            if hover != self.hover {
                self.hover = hover;
                self.full();
            }
            return;
        }
        if self.drag {
            self.drag_to(x, y);
        }
    }

    fn drag_to(&mut self, x: i32, y: i32) {
        let (_, ay, _, ah) = self.page.area;
        if y < ay {
            self.page.scroll_by(&self.doc, (y - ay) / 2 - 4);
        } else if y > ay + ah {
            self.page.scroll_by(&self.doc, (y - ay - ah) / 2 + 4);
        }
        let pos = self.page.hit(&self.doc, x, y.clamp(ay, ay + ah - 1));
        if pos != self.doc.head {
            self.doc.head = pos;
            self.mark_all_text();
        }
    }

    fn button(&mut self, x: i32, y: i32, down: bool, fx: &mut Vec<Effect>) {
        if !down {
            self.drag = false;
            if let Some(i) = self.look.down.take() {
                if self.look.hover == Some(i) && matches!(self.modal, Modal::None) {
                    self.exec(toolbar::TOOLS[i].cmd, fx);
                }
            }
            return;
        }
        if !matches!(self.modal, Modal::None) {
            return self.modal_click(x, y, fx);
        }
        if let Some(m) = self.menu {
            self.menu = None;
            self.hover = None;
            self.full();
            if let Some(n) = item_at(m, x, y) {
                if let Some(cmd) = MENUS[m].1[n].cmd {
                    self.exec(cmd, fx);
                }
            } else if let Some(t) = title_at(x, y).filter(|&t| t != m) {
                self.menu = Some(t);
            }
            return;
        }
        if self.menu_visible() && y < bar_h() {
            if let Some(t) = title_at(x, y) {
                self.menu = Some(t);
                self.hover = None;
                self.hide_tip();
                self.full();
            } else if let Some(i) = toolbar::hit(x, y).filter(|&i| toolbar::states(&self.doc, self.page.mode)[i].enabled) {
                self.hide_tip();
                self.look = toolbar::Look { hover: Some(i), down: Some(i) };
            }
            return;
        }
        let (_, ay, _, ah) = self.page.area;
        if y < ay || y >= ay + ah {
            return;
        }
        self.text_click(x, y);
    }

    fn text_click(&mut self, x: i32, y: i32) {
        let now = Instant::now();
        let count = match self.click {
            Some((t, p, n)) if now.duration_since(t) < MULTI_CLICK && (p.0 - x).abs() < 4 && (p.1 - y).abs() < 4 => n % 3 + 1,
            _ => 1,
        };
        self.click = Some((now, (x, y), count));
        let pos = self.page.hit(&self.doc, x, y);
        self.page.want_x = None;
        match count {
            2 => {
                let on_word = |p: usize| p < self.doc.len() && crate::doc::is_word(self.doc.rope.char(p));
                let p = if on_word(pos) || pos == 0 || !on_word(pos - 1) { pos } else { pos - 1 };
                let (a, b) = if on_word(p) { (self.doc.word_left(p + 1), self.doc.word_right(p)) } else { (pos, pos) };
                self.doc.move_to(a, false);
                self.doc.move_to(b, true);
            }
            3 => {
                let (a, b) = self.doc.line_bounds(pos);
                self.doc.move_to(a, false);
                self.doc.move_to(b, true);
            }
            _ => {
                let extend = false;
                self.doc.move_to(pos, extend);
                self.drag = true;
            }
        }
        self.mark_all_text();
    }

    fn modal_click(&mut self, x: i32, y: i32, fx: &mut Vec<Effect>) {
        let (w, h) = (self.w, self.h);
        match &mut self.modal {
            Modal::File(fd, last) => match dialog_hit(fd, w, h, x, y) {
                DialogHit::Entry(i) => {
                    let again = last.is_some_and(|(j, t)| j == i && t.elapsed() < MULTI_CLICK);
                    fd.sel = Some(i);
                    if !fd.entries[i].dir {
                        fd.name = fd.entries[i].name.clone();
                        fd.fresh = false;
                    }
                    *last = Some((i, Instant::now()));
                    if again {
                        if fd.activate(i) {
                            self.file_dialog_ok(fx);
                            return;
                        }
                        *last = None;
                    }
                }
                DialogHit::Up => fd.go_up(),
                DialogHit::Ok => return self.file_dialog_ok(fx),
                DialogHit::Cancel => {
                    self.after_save = None;
                    self.modal = Modal::None;
                }
                _ => {}
            },
            Modal::Ask(msg, _) => {
                if let Some(i) = message_hit(msg, w, h, x, y) {
                    self.answer(i, fx);
                }
            }
            Modal::None => {}
        }
        self.full();
    }

    fn key(&mut self, key: KeyEvent, fx: &mut Vec<Effect>) {
        if !matches!(self.modal, Modal::None) {
            self.modal_key(&key, fx);
            self.full();
            return;
        }
        if key.sym == k::ESCAPE && self.menu.is_some() {
            self.menu = None;
            self.full();
            return;
        }
        let m = key.mods;
        if m.ctrl && !m.alt {
            if let Some(cmd) = ctrl_command(key.sym, m.shift) {
                if !key.repeat || matches!(cmd, Cmd::Undo | Cmd::Redo | Cmd::ZoomIn | Cmd::ZoomOut) {
                    self.exec(cmd, fx);
                }
                return;
            }
        }
        if key.sym == k::F11 {
            return self.exec(Cmd::FullScreen, fx);
        }
        if self.menu.is_some() {
            self.menu = None;
            self.full();
        }
        if self.navigate(&key) {
            return;
        }
        self.edit_key(&key);
    }

    fn navigate(&mut self, key: &KeyEvent) -> bool {
        let (ctrl, shift) = (key.mods.ctrl, key.mods.shift);
        let head = self.doc.head;
        let had_sel = self.doc.has_selection();
        let (a, b) = self.doc.selection();
        let mut vertical = false;
        let target = match key.sym {
            k::LEFT if had_sel && !shift => a,
            k::RIGHT if had_sel && !shift => b,
            k::LEFT if ctrl => self.doc.word_left(head),
            k::RIGHT if ctrl => self.doc.word_right(head),
            k::LEFT => head.saturating_sub(1),
            k::RIGHT => (head + 1).min(self.doc.len()),
            k::UP | k::DOWN | k::PAGE_UP | k::PAGE_DOWN => {
                vertical = true;
                let rows = match key.sym {
                    k::UP => -1,
                    k::DOWN => 1,
                    k::PAGE_UP => -self.page.visible_rows(&self.doc).max(2) + 1,
                    _ => self.page.visible_rows(&self.doc).max(2) - 1,
                };
                self.page.move_rows(&self.doc, head, rows)
            }
            k::HOME if ctrl => 0,
            k::END if ctrl => self.doc.len(),
            k::HOME => self.page.row_edge(&self.doc, head, false),
            k::END => self.page.row_edge(&self.doc, head, true),
            _ => return false,
        };
        if !vertical {
            self.page.want_x = None;
        }
        self.doc.move_to(target, shift);
        self.after_move(head, had_sel);
        true
    }

    /// Scrolls to the caret and marks only the rows that changed when nothing else moved.
    fn after_move(&mut self, old_head: usize, had_sel: bool) {
        let before = (self.page.top, self.page.off);
        self.page.ensure_visible(&self.doc);
        if before != (self.page.top, self.page.off) || had_sel || self.doc.has_selection() {
            return self.mark_all_text();
        }
        let a = self.page.para_band(&self.doc, old_head);
        let b = self.page.para_band(&self.doc, self.doc.head);
        self.mark_text((a.0.min(b.0), a.1.max(b.1)));
    }

    fn edit_key(&mut self, key: &KeyEvent) {
        let ctrl = key.mods.ctrl;
        let local = !self.doc.has_selection();
        let line = self.doc.rope.char_to_line(self.doc.head);
        let (lines, height) = (self.doc.rope.len_lines(), self.page.para(&self.doc, line).height);
        let before = (self.page.top, self.page.off);
        match key.sym {
            k::BACKSPACE if ctrl && local => {
                let from = self.doc.word_left(self.doc.head);
                self.doc.move_to(from, true);
                self.doc.delete_selection();
            }
            k::BACKSPACE => self.doc.backspace(),
            k::DELETE => self.doc.delete_forward(),
            k::RETURN | k::KP_ENTER => self.doc.insert("\n"),
            k::TAB => self.doc.insert("    "),
            _ if !ctrl && !key.mods.alt && key.text.chars().next().is_some_and(|c| !c.is_control()) => self.doc.insert(&key.text),
            _ => return,
        }
        self.page.want_x = None;
        self.after_edit(local, line, lines, height, before);
    }

    fn after_edit(&mut self, local: bool, line: usize, lines: usize, height: i32, before: (usize, i32)) {
        if local && lines == self.doc.rope.len_lines() {
            self.page.invalidate(line);
            let now = self.doc.rope.char_to_line(self.doc.head);
            if now != line {
                self.page.invalidate(now);
            }
            self.page.ensure_visible(&self.doc);
            let same_h = self.page.para(&self.doc, line).height == height;
            if now == line && same_h && before == (self.page.top, self.page.off) {
                let band = self.page.para_band(&self.doc, self.doc.head);
                self.mark_text(band);
                self.dirty.status = true;
                return;
            }
        }
        self.page.invalidate_all();
        self.page.ensure_visible(&self.doc);
        self.mark_all_text();
        self.dirty.status = true;
    }

    /// Runs a text change that may touch many paragraphs.
    fn edit_wide(&mut self, f: impl FnOnce(&mut Doc)) {
        f(&mut self.doc);
        self.page.want_x = None;
        self.page.invalidate_all();
        self.page.ensure_visible(&self.doc);
        self.mark_all_text();
        self.dirty.status = true;
    }

    pub fn insert_text(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n");
        self.edit_wide(|d| d.insert(&text));
    }

    pub fn exec(&mut self, cmd: Cmd, fx: &mut Vec<Effect>) {
        self.menu = None;
        self.hover = None;
        self.full();
        match cmd {
            Cmd::New => self.guard(Then::New),
            Cmd::Open => self.guard(Then::Open),
            Cmd::Quit => self.guard(Then::Quit),
            Cmd::Save => self.save_or_ask(),
            Cmd::SaveAs => self.open_dialog(Purpose::SaveAs),
            Cmd::ExportText => self.open_dialog(Purpose::ExportText),
            Cmd::ExportHtml => self.open_dialog(Purpose::ExportHtml),
            Cmd::Undo => self.edit_wide(|d| {
                d.undo();
            }),
            Cmd::Redo => self.edit_wide(|d| {
                d.redo();
            }),
            Cmd::Cut | Cmd::Copy => {
                if self.doc.has_selection() {
                    fx.push(Effect::Clipboard(self.doc.selected_text()));
                    if cmd == Cmd::Cut {
                        self.edit_wide(|d| d.delete_selection());
                    }
                }
            }
            Cmd::Paste => fx.push(Effect::Paste),
            Cmd::SelectAll => {
                self.doc.select_all();
                self.mark_all_text();
            }
            Cmd::ViewWriter => self.set_view(Mode::Writer),
            Cmd::ViewMarkdown => self.set_view(Mode::Markdown),
            Cmd::ZoomIn => self.zoom_step(1),
            Cmd::ZoomOut => self.zoom_step(-1),
            Cmd::ZoomDefault => self.set_zoom(100),
            Cmd::FullScreen => fx.push(Effect::Fullscreen(!self.fullscreen)),
            Cmd::Bold => self.edit_wide(|d| d.wrap("**", "**")),
            Cmd::Italic => self.edit_wide(|d| d.wrap("*", "*")),
            Cmd::Code => self.edit_wide(|d| d.wrap("`", "`")),
            Cmd::Heading(n) => self.edit_wide(|d| d.set_heading(n as usize)),
            Cmd::Bullets => self.edit_wide(|d| d.toggle_prefix(Prefix::Bullet)),
            Cmd::Numbers => self.edit_wide(|d| d.toggle_prefix(Prefix::Number)),
            Cmd::Quote => self.edit_wide(|d| d.toggle_prefix(Prefix::Quote)),
            Cmd::ToggleView => self.set_view(if self.page.mode == Mode::Writer { Mode::Markdown } else { Mode::Writer }),
            Cmd::Link => self.edit_wide(|d| {
                let had = d.has_selection();
                d.wrap("[", "](url)");
                if had {
                    let end = d.selection().1;
                    d.move_to(end + 2, false);
                    d.move_to(end + 5, true);
                }
            }),
        }
    }

    fn set_view(&mut self, mode: Mode) {
        self.page.mode = mode;
        self.page.invalidate_all();
        self.page.ensure_visible(&self.doc);
        self.mark_all_text();
        self.save_prefs();
    }

    fn zoom_step(&mut self, d: isize) {
        let i = ZOOMS.iter().rposition(|&z| z <= self.page.zoom).unwrap_or(4) as isize;
        let next = if ZOOMS[i as usize] < self.page.zoom && d > 0 { i + 1 } else { i + d };
        self.set_zoom(ZOOMS[next.clamp(0, ZOOMS.len() as isize - 1) as usize]);
    }

    fn set_zoom(&mut self, z: u32) {
        self.page.zoom = z;
        self.page.invalidate_all();
        self.page.ensure_visible(&self.doc);
        self.mark_all_text();
        self.dirty.status = true;
        self.save_prefs();
    }

    fn save_prefs(&self) {
        if let Some(p) = &self.prefs_path {
            config::save(p, Prefs { mode: self.page.mode, zoom: self.page.zoom });
        }
    }

    fn guard(&mut self, then: Then) {
        if !self.doc.is_modified() {
            return self.proceed(then);
        }
        let msg = Message {
            title: "RISC-95 Write".into(),
            text: format!("Save changes to {}?", self.file_name()),
            buttons: vec!["Save", "Discard", "Cancel"],
        };
        self.modal = Modal::Ask(msg, Ask::Unsaved(then));
    }

    fn proceed(&mut self, then: Then) {
        match then {
            Then::Quit => self.quit = true,
            Then::New => self.replace_doc(Doc::new()),
            Then::Open => self.open_dialog(Purpose::Open),
        }
    }

    fn replace_doc(&mut self, doc: Doc) {
        self.remove_recovery();
        self.doc = doc;
        self.page.set_top(0);
        self.page.invalidate_all();
        self.words_rev = u64::MAX;
        self.idle();
        self.full();
    }

    fn start_dir(&self) -> PathBuf {
        let dir = match &self.doc.path {
            Some(p) => p.parent().map(Path::to_path_buf).unwrap_or_default(),
            None => self.docs_dir.clone(),
        };
        if dir.is_dir() {
            return dir;
        }
        let _ = std::fs::create_dir_all(&self.docs_dir);
        self.docs_dir.clone()
    }

    fn open_dialog(&mut self, purpose: Purpose) {
        let stem = self.doc.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned());
        let name = match (purpose, stem) {
            (Purpose::Open, _) => String::new(),
            (Purpose::SaveAs, _) if self.doc.path.is_some() => self.file_name(),
            (Purpose::SaveAs, _) => "untitled.md".into(),
            (p, s) => format!("{}.{}", s.unwrap_or_else(|| "untitled".into()), p.exts()[0]),
        };
        self.modal = Modal::File(FileDialog::new(purpose, self.start_dir(), name), None);
    }

    fn save_or_ask(&mut self) {
        match self.doc.path.clone() {
            Some(p) => {
                if let Err(e) = self.write_doc(&p) {
                    self.notice(&format!("Could not save: {e}"));
                }
            }
            None => self.open_dialog(Purpose::SaveAs),
        }
    }

    pub fn write_doc(&mut self, path: &Path) -> std::io::Result<()> {
        std::fs::write(path, self.doc.text())?;
        self.remove_recovery();
        self.doc.path = Some(path.to_path_buf());
        self.doc.mark_saved();
        self.remove_recovery();
        self.dirty.status = true;
        Ok(())
    }

    pub fn load(&mut self, path: &Path) -> std::io::Result<()> {
        let text = std::fs::read_to_string(path)?.replace("\r\n", "\n");
        let mut doc = Doc::from_text(&text);
        doc.path = Some(path.to_path_buf());
        self.replace_doc(doc);
        Ok(())
    }

    pub fn export(&self, purpose: Purpose, path: &Path) -> std::io::Result<()> {
        let md_text = self.doc.text();
        let out = match purpose {
            Purpose::ExportText => md::to_text(&md_text),
            _ => md::to_html(&md_text, &self.file_name()),
        };
        std::fs::write(path, out)
    }

    fn notice(&mut self, text: &str) {
        let msg = Message { title: "RISC-95 Write".into(), text: text.into(), buttons: vec!["OK"] };
        self.modal = Modal::Ask(msg, Ask::Notice);
    }

    fn file_dialog_ok(&mut self, fx: &mut Vec<Effect>) {
        let Modal::File(fd, _) = &mut self.modal else { return };
        let purpose = fd.purpose;
        if fd.name.trim().is_empty() {
            if let Some(i) = fd.sel.filter(|&i| fd.entries[i].dir) {
                fd.activate(i);
            }
            return;
        }
        let Some(path) = fd.target() else { return };
        if path.is_dir() {
            fd.go(path);
            fd.name.clear();
            return;
        }
        let same_file = purpose == Purpose::SaveAs && self.doc.path.as_deref() == Some(&path);
        if purpose != Purpose::Open && path.exists() && !same_file {
            let msg = Message { title: purpose.title().into(), text: format!("Replace {}?", path.file_name().unwrap_or_default().to_string_lossy()), buttons: vec!["Replace", "Cancel"] };
            self.modal = Modal::Ask(msg, Ask::Overwrite(purpose, path));
            return;
        }
        self.finish_file(purpose, &path, fx);
    }

    fn finish_file(&mut self, purpose: Purpose, path: &Path, fx: &mut Vec<Effect>) {
        self.modal = Modal::None;
        let result = match purpose {
            Purpose::Open => self.load(path),
            Purpose::SaveAs => self.write_doc(path),
            _ => self.export(purpose, path),
        };
        if let Err(e) = result {
            self.after_save = None;
            return self.notice(&format!("{}: {e}", purpose.title()));
        }
        if purpose == Purpose::SaveAs {
            if let Some(then) = self.after_save.take() {
                self.proceed(then);
            }
        }
        let _ = fx;
    }

    fn answer(&mut self, i: usize, fx: &mut Vec<Effect>) {
        let Modal::Ask(_, ask) = std::mem::replace(&mut self.modal, Modal::None) else { return };
        match (ask, i) {
            (Ask::Unsaved(then), 0) => {
                self.after_save = Some(then);
                if self.doc.path.is_some() {
                    self.save_or_ask();
                    if !self.doc.is_modified() {
                        self.after_save = None;
                        self.proceed(then);
                    }
                } else {
                    self.open_dialog(Purpose::SaveAs);
                }
            }
            (Ask::Unsaved(then), 1) => {
                self.doc.mark_saved();
                self.proceed(then);
            }
            (Ask::Overwrite(purpose, path), 0) => self.finish_file(purpose, &path, fx),
            (Ask::Overwrite(..), _) => self.after_save = None,
            _ => {}
        }
    }

    fn modal_key(&mut self, key: &KeyEvent, fx: &mut Vec<Effect>) {
        let sym = key.sym;
        match &mut self.modal {
            Modal::Ask(msg, ask) => {
                let ch = char::from_u32(sym).map(|c| c.to_ascii_lowercase());
                let n = msg.buttons.len();
                let pick = match (sym, ch) {
                    (k::RETURN | k::KP_ENTER, _) => Some(0),
                    (k::ESCAPE, _) => Some(n - 1),
                    (_, Some('s' | 'r' | 'o')) => Some(0),
                    (_, Some('d')) if matches!(ask, Ask::Unsaved(_)) => Some(1),
                    (_, Some('c')) => Some(n - 1),
                    _ => None,
                };
                if let Some(i) = pick {
                    self.answer(i, fx);
                }
            }
            Modal::File(fd, _) => match sym {
                k::ESCAPE => {
                    self.after_save = None;
                    self.modal = Modal::None;
                }
                k::RETURN | k::KP_ENTER => self.file_dialog_ok(fx),
                k::UP => fd.step(-1),
                k::DOWN => fd.step(1),
                k::PAGE_UP => fd.step(-(list_rows() as isize)),
                k::PAGE_DOWN => fd.step(list_rows() as isize),
                k::BACKSPACE => {
                    if std::mem::take(&mut fd.fresh) {
                        fd.name.clear();
                    }
                    fd.name.pop();
                }
                _ if !key.mods.ctrl && key.text.chars().next().is_some_and(|c| !c.is_control() && c != '/') => {
                    if std::mem::take(&mut fd.fresh) {
                        fd.name.clear();
                    }
                    fd.name.push_str(&key.text)
                }
                _ => {}
            },
            Modal::None => {}
        }
    }

    fn recovery_path(&self) -> Option<PathBuf> {
        let dir = self.recovery_dir.as_ref()?;
        let stem = self.doc.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "untitled".into());
        Some(dir.join(format!("{stem}.recovery.md")))
    }

    /// Writes a recovery copy next to the real file's state, not over it.
    pub fn autosave(&self) -> std::io::Result<Option<PathBuf>> {
        let Some(p) = self.recovery_path().filter(|_| self.doc.is_modified()) else { return Ok(None) };
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&p, self.doc.text())?;
        Ok(Some(p))
    }

    fn remove_recovery(&self) {
        if let Some(p) = self.recovery_path() {
            let _ = std::fs::remove_file(p);
        }
    }

    pub fn wants_quit(&self) -> bool {
        self.quit
    }
}

/// The menu command for Ctrl plus a key, if there is one.
pub fn ctrl_command(sym: u32, shift: bool) -> Option<Cmd> {
    let c = char::from_u32(sym)?.to_ascii_lowercase();
    Some(match c {
        'n' => Cmd::New,
        'o' => Cmd::Open,
        's' if shift => Cmd::SaveAs,
        's' => Cmd::Save,
        'q' => Cmd::Quit,
        'z' if shift => Cmd::Redo,
        'z' => Cmd::Undo,
        'y' => Cmd::Redo,
        'x' => Cmd::Cut,
        'c' => Cmd::Copy,
        'v' => Cmd::Paste,
        'a' => Cmd::SelectAll,
        'b' => Cmd::Bold,
        'i' => Cmd::Italic,
        'k' => Cmd::Link,
        'l' => Cmd::Code,
        '1' => Cmd::Heading(1),
        '2' => Cmd::Heading(2),
        '3' => Cmd::Heading(3),
        '=' | '+' => Cmd::ZoomIn,
        '-' => Cmd::ZoomOut,
        '0' => Cmd::ZoomDefault,
        _ => return None,
    })
}
