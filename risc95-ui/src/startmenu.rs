//! The start menu: pinned items, category submenus that open to the right, and system actions.
//! Coordinates are screen coordinates; the menu sits at the bottom-left above the taskbar.

use crate::desktop_entry::DesktopEntry;
use crate::icons::IconCache;
use crate::text;
use crate::theme::*;
use crate::widgets::*;
use tiny_skia::Pixmap;

const ROW_H: i32 = 24;
const SEP_H: i32 = 6;
const STRIP_W: i32 = 28;
const BEVEL: i32 = 2;
const MIN_MAIN_W: i32 = 206;
const MIN_SUB_W: i32 = 170;
const MAX_NAME_W: i32 = 300;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Category {
    Internet,
    Multimedia,
    Office,
    Graphics,
    Development,
    System,
    Settings,
    Accessories,
    Other,
}

impl Category {
    pub const ALL: [Category; 9] = [
        Category::Internet,
        Category::Multimedia,
        Category::Office,
        Category::Graphics,
        Category::Development,
        Category::System,
        Category::Settings,
        Category::Accessories,
        Category::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Internet => "Internet",
            Category::Multimedia => "Multimedia",
            Category::Office => "Office",
            Category::Graphics => "Graphics",
            Category::Development => "Development",
            Category::System => "System",
            Category::Settings => "Settings",
            Category::Accessories => "Accessories",
            Category::Other => "Other",
        }
    }

    /// Picks a category from freedesktop Categories values. Settings wins over System,
    /// and System over Utility, because entries often list several.
    pub fn of(cats: &[String]) -> Category {
        let has = |names: &[&str]| cats.iter().any(|c| names.contains(&c.as_str()));
        if has(&["Settings", "DesktopSettings", "HardwareSettings"]) {
            Category::Settings
        } else if has(&["Development"]) {
            Category::Development
        } else if has(&["Graphics"]) {
            Category::Graphics
        } else if has(&["Office"]) {
            Category::Office
        } else if has(&["Network", "WebBrowser", "Email", "Chat", "InstantMessaging", "FileTransfer"]) {
            Category::Internet
        } else if has(&["AudioVideo", "Audio", "Video", "Player", "Music"]) {
            Category::Multimedia
        } else if has(&["System", "Monitor", "TerminalEmulator", "Security"]) {
            Category::System
        } else if has(&["Utility", "Accessibility", "TextEditor", "Archiving"]) {
            Category::Accessories
        } else {
            Category::Other
        }
    }
}

#[derive(Clone, Debug)]
pub struct MenuEntry {
    pub name: String,
    pub command: String,
    pub icon: Pixmap,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum MenuTarget {
    Launch(String),
    Run,
    Restart,
    ShutDown,
    LogOut,
}

enum Row {
    Item(MenuEntry),
    Category { label: &'static str, items: Vec<MenuEntry> },
    Separator,
    Action { label: &'static str, target: MenuTarget },
}

pub struct MenuModel {
    rows: Vec<Row>,
    folder: Pixmap,
}

/// Row identity: an index into the top-level rows, or into the open submenu's items.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RowId {
    Top(usize),
    Sub(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct MenuState {
    /// Highlighted top-level row.
    pub sel_top: Option<usize>,
    /// Top-level row whose submenu is open.
    pub open_cat: Option<usize>,
    /// Highlighted submenu item.
    pub sel_sub: Option<usize>,
    /// First visible submenu item, when the submenu is taller than the screen.
    pub scroll: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MenuHit {
    Row(RowId),
    /// Inside the menu but not on a row (strip, separator, border).
    Inside,
    Outside,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MenuKey {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Escape,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum MenuEvent {
    None,
    Activate(MenuTarget),
    Close,
}

pub struct SubLayout {
    pub rect: Rect,
    pub category: usize,
    /// Index of the first visible item.
    pub first: usize,
    pub total: usize,
    /// Rows of the visible items, in order.
    pub rows: Vec<Rect>,
}

pub struct MenuLayout {
    /// Union of the menu and the open submenu.
    pub bounds: Rect,
    pub menu: Rect,
    /// One rectangle per top-level row, same order as the model.
    pub top: Vec<Rect>,
    pub sub: Option<SubLayout>,
}

impl MenuModel {
    /// Builds the menu. pinned lists desktop ids (with or without the .desktop suffix).
    pub fn build(entries: &[DesktopEntry], pinned: &[&str], icons: &mut IconCache, terminal: &str) -> MenuModel {
        let mut make = |e: &DesktopEntry| MenuEntry {
            name: e.name.clone(),
            command: e.command(terminal),
            icon: match &e.icon {
                Some(n) => icons.lookup(n),
                None => icons.generic(),
            },
        };
        let mut rows = Vec::new();
        for p in pinned {
            let want = p.trim_end_matches(".desktop");
            if let Some(e) = entries.iter().find(|e| e.id.trim_end_matches(".desktop") == want) {
                rows.push(Row::Item(make(e)));
            } else if !p.trim().is_empty() {
                // Not a desktop-file id: treat it as a command line.
                let name = p.split_whitespace().next().and_then(|c| c.rsplit('/').next()).unwrap_or(p);
                let synthetic = DesktopEntry {
                    id: p.to_string(),
                    name: name.to_string(),
                    exec: p.to_string(),
                    icon: None,
                    categories: Vec::new(),
                    terminal: false,
                };
                rows.push(Row::Item(make(&synthetic)));
            }
        }
        if !rows.is_empty() {
            rows.push(Row::Separator);
        }
        for cat in Category::ALL {
            let items: Vec<MenuEntry> =
                entries.iter().filter(|e| Category::of(&e.categories) == cat).map(&mut make).collect();
            if !items.is_empty() {
                rows.push(Row::Category { label: cat.label(), items });
            }
        }
        rows.push(Row::Separator);
        for (label, target) in [
            ("Run…", MenuTarget::Run),
            ("Restart", MenuTarget::Restart),
            ("Shut Down", MenuTarget::ShutDown),
            ("Log Out", MenuTarget::LogOut),
        ] {
            rows.push(Row::Action { label, target });
        }
        let n = icons.size();
        MenuModel { rows, folder: scaled(&folder_icon(), n, n) }
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// Category names and item counts, in menu order.
    pub fn categories(&self) -> Vec<(&'static str, usize)> {
        self.rows
            .iter()
            .filter_map(|r| match r {
                Row::Category { label, items } => Some((*label, items.len())),
                _ => None,
            })
            .collect()
    }

    fn sub_items(&self, cat: usize) -> &[MenuEntry] {
        match self.rows.get(cat) {
            Some(Row::Category { items, .. }) => items,
            _ => &[],
        }
    }

    /// What activating a row does. None for categories.
    pub fn target(&self, id: RowId, state: &MenuState) -> Option<MenuTarget> {
        match id {
            RowId::Top(i) => match self.rows.get(i)? {
                Row::Item(e) => Some(MenuTarget::Launch(e.command.clone())),
                Row::Action { target, .. } => Some(target.clone()),
                _ => None,
            },
            RowId::Sub(j) => {
                let e = self.sub_items(state.open_cat?).get(j)?;
                Some(MenuTarget::Launch(e.command.clone()))
            }
        }
    }

    fn row_height(row: &Row, s: Scale) -> i32 {
        s.px(if matches!(row, Row::Separator) { SEP_H } else { ROW_H })
    }

    fn main_width(&self, s: Scale) -> i32 {
        let widest = self
            .rows
            .iter()
            .map(|r| match r {
                Row::Item(e) => text::measure(&e.name, s.font()) + s.px(26),
                Row::Category { label, .. } => text::measure(label, s.font()) + s.px(26 + 16),
                Row::Action { label, .. } => text::measure(label, s.font()) + s.px(26),
                Row::Separator => 0,
            })
            .max()
            .unwrap_or(0);
        (s.px(STRIP_W + 8) + 2 * BEVEL + widest).max(s.px(MIN_MAIN_W))
    }

    pub fn layout(&self, state: &MenuState, screen_w: i32, screen_h: i32) -> MenuLayout {
        let s = Scale::for_screen(screen_h);
        let avail_h = screen_h - taskbar_height(screen_h);
        let strip = s.px(STRIP_W);
        let h = self.rows.iter().map(|r| Self::row_height(r, s)).sum::<i32>() + 2 * BEVEL;
        let menu = Rect::new(0, (avail_h - h).max(0), self.main_width(s), h);
        let mut y = menu.y + BEVEL;
        let top: Vec<Rect> = self
            .rows
            .iter()
            .map(|r| {
                let rect = Rect::new(menu.x + BEVEL + strip, y, menu.w - 2 * BEVEL - strip, Self::row_height(r, s));
                y += rect.h;
                rect
            })
            .collect();
        let sub = state.open_cat.and_then(|c| self.sub_layout(state, c, &top, &menu, (screen_w, avail_h), s));
        let bounds = sub.as_ref().map_or(menu, |s| menu.union(&s.rect));
        MenuLayout { bounds, menu, top, sub }
    }

    fn sub_layout(&self, state: &MenuState, cat: usize, top: &[Rect], menu: &Rect, (screen_w, avail_h): (i32, i32), s: Scale) -> Option<SubLayout> {
        let row_h = s.px(ROW_H);
        let items = self.sub_items(cat);
        if items.is_empty() {
            return None;
        }
        let widest = items.iter().map(|e| text::measure(&e.name, s.font()).min(s.px(MAX_NAME_W))).max().unwrap_or(0);
        let w = (widest + s.px(4 + 16 + 6 + 12) + 2 * BEVEL).max(s.px(MIN_SUB_W));
        let max_rows = (((avail_h - 2 * BEVEL) / row_h).max(1)) as usize;
        let visible = items.len().min(max_rows);
        let h = visible as i32 * row_h + 2 * BEVEL;
        let want_y = top.get(cat)?.y - BEVEL;
        let y = want_y.min(avail_h - h).max(0);
        let x = if menu.right() - BEVEL + w <= screen_w { menu.right() - BEVEL } else { menu.x - w + BEVEL };
        let mut first = state.scroll.min(items.len() - visible);
        if let Some(sel) = state.sel_sub {
            if sel < first {
                first = sel;
            } else if sel >= first + visible {
                first = sel + 1 - visible;
            }
        }
        let rect = Rect::new(x, y, w, h);
        let rows = (0..visible)
            .map(|k| Rect::new(x + BEVEL, y + BEVEL + k as i32 * row_h, w - 2 * BEVEL, row_h))
            .collect();
        Some(SubLayout { rect, category: cat, first, total: items.len(), rows })
    }

    pub fn hit_test(&self, state: &MenuState, screen: (i32, i32), x: i32, y: i32) -> MenuHit {
        let l = self.layout(state, screen.0, screen.1);
        if let Some(s) = &l.sub {
            if s.rect.contains(x, y) {
                return match s.rows.iter().position(|r| r.contains(x, y)) {
                    Some(k) => MenuHit::Row(RowId::Sub(s.first + k)),
                    None => MenuHit::Inside,
                };
            }
        }
        if !l.menu.contains(x, y) {
            return MenuHit::Outside;
        }
        match l.top.iter().position(|r| r.contains(x, y)) {
            Some(i) if !matches!(self.rows[i], Row::Separator) => MenuHit::Row(RowId::Top(i)),
            _ => MenuHit::Inside,
        }
    }

    /// Updates the state for a pointer hover. Hovering a category opens its submenu.
    pub fn hover(&self, state: &mut MenuState, hit: MenuHit) {
        match hit {
            MenuHit::Row(RowId::Top(i)) => {
                state.sel_top = Some(i);
                state.sel_sub = None;
                let is_cat = matches!(self.rows[i], Row::Category { .. });
                let new_open = if is_cat { Some(i) } else { None };
                if state.open_cat != new_open {
                    state.scroll = 0;
                }
                state.open_cat = new_open;
            }
            MenuHit::Row(RowId::Sub(j)) => state.sel_sub = Some(j),
            _ => {}
        }
    }

    /// Mouse wheel over the submenu: positive scrolls down.
    pub fn scroll(&self, state: &mut MenuState, delta: i32) {
        let Some(c) = state.open_cat else { return };
        let max = self.sub_items(c).len().saturating_sub(1);
        state.scroll = (state.scroll as i32 + delta).clamp(0, max as i32) as usize;
    }

    fn step_top(&self, from: Option<usize>, dir: i32) -> Option<usize> {
        let n = self.rows.len() as i32;
        let mut i = from.map_or(if dir > 0 { -1 } else { n }, |v| v as i32);
        for _ in 0..n {
            i = (i + dir).rem_euclid(n);
            if !matches!(self.rows[i as usize], Row::Separator) {
                return Some(i as usize);
            }
        }
        None
    }

    fn open_sub_from_key(&self, state: &mut MenuState) {
        let Some(i) = state.sel_top else { return };
        if matches!(self.rows.get(i), Some(Row::Category { .. })) {
            state.open_cat = Some(i);
            state.sel_sub = Some(0);
            state.scroll = 0;
        }
    }

    pub fn key(&self, state: &mut MenuState, key: MenuKey) -> MenuEvent {
        match key {
            MenuKey::Up | MenuKey::Down => {
                let dir = if key == MenuKey::Down { 1 } else { -1 };
                match (state.open_cat, state.sel_sub) {
                    (Some(c), Some(j)) => {
                        let n = self.sub_items(c).len() as i32;
                        state.sel_sub = Some((j as i32 + dir).rem_euclid(n.max(1)) as usize);
                    }
                    _ => {
                        state.sel_top = self.step_top(state.sel_top, dir);
                        state.open_cat = None;
                        state.sel_sub = None;
                    }
                }
                MenuEvent::None
            }
            MenuKey::Right => {
                if state.sel_sub.is_none() {
                    self.open_sub_from_key(state);
                }
                MenuEvent::None
            }
            MenuKey::Left => {
                state.open_cat = None;
                state.sel_sub = None;
                MenuEvent::None
            }
            MenuKey::Enter => {
                if let Some(j) = state.sel_sub {
                    return self.activate(RowId::Sub(j), state);
                }
                match state.sel_top {
                    Some(i) if matches!(self.rows[i], Row::Category { .. }) => {
                        self.open_sub_from_key(state);
                        MenuEvent::None
                    }
                    Some(i) => self.activate(RowId::Top(i), state),
                    None => MenuEvent::None,
                }
            }
            MenuKey::Escape => {
                if state.open_cat.is_some() {
                    state.open_cat = None;
                    state.sel_sub = None;
                    MenuEvent::None
                } else {
                    MenuEvent::Close
                }
            }
        }
    }

    fn activate(&self, id: RowId, state: &MenuState) -> MenuEvent {
        self.target(id, state).map_or(MenuEvent::None, MenuEvent::Activate)
    }

    /// Draws the menu (and the open submenu). The pixmap covers layout.bounds; the returned
    /// position is where its top-left goes on screen. Areas outside the menus are transparent.
    pub fn render(&self, state: &MenuState, screen: (i32, i32)) -> (Pixmap, (i32, i32)) {
        let l = self.layout(state, screen.0, screen.1);
        let s = Scale::for_screen(screen.1);
        let (ox, oy) = (-l.bounds.x, -l.bounds.y);
        let mut pm = new_pixmap(l.bounds.w, l.bounds.h);
        let menu = l.menu.translate(ox, oy);
        fill_rect(&mut pm, menu, FACE);
        bevel_rect(&mut pm, menu, Bevel::Raised);
        let strip = Rect::new(menu.x + BEVEL, menu.y + BEVEL, s.px(STRIP_W), menu.h - 2 * BEVEL);
        draw_banner(&mut pm, strip, s);
        for (i, row) in self.rows.iter().enumerate() {
            let r = l.top[i].translate(ox, oy);
            let selected = state.sel_top == Some(i);
            match row {
                Row::Separator => separator_h(&mut pm, r.x + 3, r.y + (r.h - 2) / 2, r.w - 6),
                Row::Item(e) => draw_row(&mut pm, r, Some(&e.icon), &e.name, selected, false, s),
                Row::Category { label, .. } => draw_row(&mut pm, r, Some(&self.folder), label, selected, true, s),
                Row::Action { label, .. } => draw_row(&mut pm, r, None, label, selected, false, s),
            }
        }
        if let Some(sub) = &l.sub {
            self.draw_sub(&mut pm, sub, state, (ox, oy), s);
        }
        (pm, (l.bounds.x, l.bounds.y))
    }

    fn draw_sub(&self, pm: &mut Pixmap, sub: &SubLayout, state: &MenuState, (ox, oy): (i32, i32), s: Scale) {
        let rect = sub.rect.translate(ox, oy);
        fill_rect(pm, rect, FACE);
        bevel_rect(pm, rect, Bevel::Raised);
        let items = self.sub_items(sub.category);
        for (k, r) in sub.rows.iter().enumerate() {
            let e = &items[sub.first + k];
            let selected = state.sel_sub == Some(sub.first + k);
            draw_row(pm, r.translate(ox, oy), Some(&e.icon), &e.name, selected, false, s);
        }
        if sub.total > sub.rows.len() {
            let track = rect.h - 2 * BEVEL;
            let thumb = (track * sub.rows.len() as i32 / sub.total as i32).max(8);
            let ty = rect.y + BEVEL + (track - thumb) * sub.first as i32 / (sub.total - sub.rows.len()) as i32;
            fill_rect(pm, Rect::new(rect.right() - BEVEL - s.px(3) - 1, ty, s.px(3), thumb), SHADOW);
        }
    }
}

/// The strip down the menu's side, with the name reading from the bottom up.
fn draw_banner(pm: &mut Pixmap, r: Rect, s: Scale) {
    // Drawn lying down, bottom end at the left, then stood up.
    let mut flat = new_pixmap(r.h, r.w);
    gradient_h(&mut flat, Rect::new(0, 0, r.h, r.w), TITLE_TO, TITLE_FROM);
    let size = 1.6 * s.font();
    let (x, y) = (s.px(8), (r.w - text::line_height(size)) / 2);
    text::draw_bold(&mut flat, x, y, "RISC", size, SELECT_TEXT);
    text::draw(&mut flat, x + text::measure_bold("RISC", size), y, "-95", size, HILITE);
    for (i, px) in flat.data().chunks_exact(4).enumerate() {
        let (along, across) = (i as i32 % r.h, i as i32 / r.h);
        put_px(pm, r.x + across, r.bottom() - 1 - along, Rgb(px[0], px[1], px[2]));
    }
}

fn draw_row(pm: &mut Pixmap, r: Rect, icon: Option<&Pixmap>, label: &str, selected: bool, arrow: bool, s: Scale) {
    let (fg, bg) = if selected { (SELECT_TEXT, SELECT) } else { (TEXT, FACE) };
    fill_rect(pm, r, bg);
    if let Some(icon) = icon {
        blit(pm, r.x + s.px(4), r.y + (r.h - icon.height() as i32) / 2, icon);
    }
    let tx = r.x + s.px(4 + ICON_SIZE + 6);
    let right_pad = s.px(if arrow { 18 } else { 10 });
    let shown = text::fit(label, s.font(), false, (r.right() - right_pad - tx).min(s.px(MAX_NAME_W)));
    let ty = r.y + (r.h - text::line_height(s.font())) / 2;
    text::draw(pm, tx, ty, &shown, s.font(), fg);
    if arrow {
        let n = s.px(4);
        arrow_right(pm, r.right() - s.px(12), r.y + (r.h - 2 * n + 1) / 2, n, fg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_entry::parse;

    fn entry(name: &str, cats: &str) -> DesktopEntry {
        let src = format!("[Desktop Entry]\nType=Application\nName={name}\nExec=run-{name}\nCategories={cats}\n");
        parse(&format!("{name}.desktop"), &src, &[]).expect("entry")
    }

    fn model() -> MenuModel {
        let entries = vec![
            entry("Web", "Network;WebBrowser;"),
            entry("Mail", "Network;Email;"),
            entry("Player", "AudioVideo;Player;"),
            entry("Term", "System;Utility;"),
        ];
        MenuModel::build(&entries, &["Term"], &mut IconCache::with_dirs(vec![], vec![]), "foot")
    }

    #[test]
    fn categories_are_grouped() {
        let m = model();
        assert_eq!(m.categories(), vec![("Internet", 2), ("Multimedia", 1), ("System", 1)]);
    }

    #[test]
    fn hit_test_matches_layout() {
        let m = model();
        for screen in [(800, 600), (1920, 1080)] {
            check_hits(&m, screen);
        }
    }

    fn check_hits(m: &MenuModel, screen: (i32, i32)) {
        let mut st = MenuState::default();
        let l = m.layout(&st, screen.0, screen.1);
        // pinned item is row 0, first category row is 2
        let r = l.top[2];
        let hit = m.hit_test(&st, screen, r.x + 5, r.y + 5);
        assert_eq!(hit, MenuHit::Row(RowId::Top(2)));
        m.hover(&mut st, hit);
        assert_eq!(st.open_cat, Some(2));
        let l = m.layout(&st, screen.0, screen.1);
        let sub = l.sub.as_ref().expect("submenu");
        let r = sub.rows[1];
        assert_eq!(m.hit_test(&st, screen, r.x + 3, r.y + 3), MenuHit::Row(RowId::Sub(1)));
        assert_eq!(m.hit_test(&st, screen, screen.0 - 1, 0), MenuHit::Outside);
    }

    #[test]
    fn keyboard_navigation() {
        let m = model();
        let mut st = MenuState::default();
        assert_eq!(m.key(&mut st, MenuKey::Down), MenuEvent::None);
        assert_eq!(st.sel_top, Some(0));
        m.key(&mut st, MenuKey::Down);
        assert_eq!(st.sel_top, Some(2)); // skips the separator
        m.key(&mut st, MenuKey::Right);
        assert_eq!((st.open_cat, st.sel_sub), (Some(2), Some(0)));
        m.key(&mut st, MenuKey::Down);
        assert_eq!(m.key(&mut st, MenuKey::Enter), MenuEvent::Activate(MenuTarget::Launch("run-Mail".into())));
        m.key(&mut st, MenuKey::Left);
        assert_eq!(st.open_cat, None);
        assert_eq!(m.key(&mut st, MenuKey::Escape), MenuEvent::Close);
    }

    #[test]
    fn actions_activate() {
        let m = model();
        let mut st = MenuState::default();
        m.key(&mut st, MenuKey::Up); // wraps to the last row
        assert_eq!(m.key(&mut st, MenuKey::Enter), MenuEvent::Activate(MenuTarget::LogOut));
    }

    #[test]
    fn long_submenu_scrolls() {
        let entries: Vec<_> = (0..60).map(|i| entry(&format!("App{i:02}"), "Utility;")).collect();
        let m = MenuModel::build(&entries, &[], &mut IconCache::with_dirs(vec![], vec![]), "foot");
        let st = MenuState { open_cat: Some(0), sel_sub: Some(59), ..Default::default() };
        let l = m.layout(&st, 800, 400);
        let s = l.sub.expect("sub");
        assert!(s.rect.bottom() <= 400 - TASKBAR_HEIGHT);
        assert_eq!(s.first + s.rows.len(), 60);
    }
}
