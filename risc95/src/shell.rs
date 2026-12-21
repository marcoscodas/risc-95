//! Glue between risc95-ui (pixmaps and layout) and the compositor: taskbar, start menu,
//! window frames, cursor and the clock. Pixmaps become MemoryRenderBuffers and are only
//! redrawn when their inputs change.

use std::{process::Command, sync::Mutex, time::Duration};

use risc95_ui::{
    cursor::{self, ResizeShape},
    desktop_entry::{self, DesktopEntry},
    frame::{draw_frame, ButtonsState, Edge, FrameButton, FrameHit, FrameLayout},
    icons::IconCache,
    switcher,
    startmenu::{MenuEvent, MenuHit, MenuKey, MenuModel, MenuState, MenuTarget},
    taskbar::{self, TaskButton, TaskbarHit, TaskbarLayout, TaskbarModel},
    theme::{taskbar_height, Scale, ICON_SIZE},
    Pixmap,
};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            element::{
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
                solid::{SolidColorBuffer, SolidColorRenderElement},
                surface::render_elements_from_surface_tree,
                Kind,
            },
            gles::GlesRenderer,
        },
    },
    desktop::{utils::send_frames_surface_tree, Window},
    input::pointer::{CursorIcon, CursorImageAttributes, CursorImageStatus},
    utils::{Physical, Point, Transform},
    wayland::compositor::with_states,
};
use tracing::{info, warn};

use crate::{
    config::{parse_color, Config},
    input::BTN_LEFT,
    render::Elem,
    state::Risc95,
    tray::Tray,
    wallpaper::Wallpaper,
    wm::{title_and_app_id, Drag, DragKind},
};

/// Task button ids at or above this are launches that have not mapped a window yet.
const STARTING_BASE: u64 = 1 << 40;

pub struct FrameKey {
    w: i32,
    h: i32,
    scale: Scale,
    title: String,
    active: bool,
    maximized: bool,
    buttons: ButtonsState,
}

impl PartialEq for FrameKey {
    fn eq(&self, o: &Self) -> bool {
        (self.w, self.h, self.scale, self.active, self.maximized, self.buttons) == (o.w, o.h, o.scale, o.active, o.maximized, o.buttons)
            && self.title == o.title
    }
}

#[derive(Default)]
pub struct FrameCache {
    key: Option<FrameKey>,
    pieces: Vec<(MemoryRenderBuffer, i32, i32)>,
}

/// What the start menu is built from, kept to build it again when icons need another size.
struct MenuSource {
    entries: Vec<DesktopEntry>,
    pinned: Vec<String>,
    terminal: String,
}

impl MenuSource {
    fn build(&self, s: Scale) -> MenuModel {
        let pinned: Vec<&str> = self.pinned.iter().map(String::as_str).collect();
        MenuModel::build(&self.entries, &pinned, &mut IconCache::new().sized(s.px(ICON_SIZE)), &self.terminal)
    }
}

pub struct Shell {
    menu_source: MenuSource,
    menu_scale: Scale,
    pub menu: MenuModel,
    pub menu_state: MenuState,
    menu_cache: Option<(MenuState, MemoryRenderBuffer, (i32, i32))>,
    taskbar_cache: Option<(TaskbarModel, MemoryRenderBuffer)>,
    pub tray: Tray,
    arrow: MemoryRenderBuffer,
    busy: MemoryRenderBuffer,
    background: SolidColorBuffer,
    desktop: [f32; 4],
    pub wallpaper: Wallpaper,
    super_alone: bool,
    pub swallow_release: bool,
    resize_cursors: Vec<(ResizeShape, MemoryRenderBuffer)>,
    outline: Vec<SolidColorBuffer>,
    preview: SolidColorBuffer,
    switcher_cache: Option<(Vec<String>, usize, MemoryRenderBuffer, (i32, i32))>,
    pub frame_hover: Option<(u32, FrameButton)>,
    frame_pressed: Option<(u32, FrameButton)>,
}

pub(crate) fn buffer_from(pm: &Pixmap) -> MemoryRenderBuffer {
    let size = (pm.width() as i32, pm.height() as i32);
    MemoryRenderBuffer::from_slice(pm.data(), Fourcc::Abgr8888, size, 1, Transform::Normal, None)
}

/// The cursor plane only takes buffers in its own format (ARGB8888), so cursors swap R and B.
fn cursor_buffer_from(pm: &Pixmap) -> MemoryRenderBuffer {
    let size = (pm.width() as i32, pm.height() as i32);
    let mut data = pm.data().to_vec();
    for px in data.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    MemoryRenderBuffer::from_slice(&data, Fourcc::Argb8888, size, 1, Transform::Normal, None)
}

pub(crate) fn memory_element(renderer: &mut GlesRenderer, buf: &MemoryRenderBuffer, x: i32, y: i32, kind: Kind) -> Option<Elem> {
    let loc: Point<f64, Physical> = (x as f64, y as f64).into();
    match MemoryRenderBufferRenderElement::from_buffer(renderer, loc, buf, None, None, None, kind) {
        Ok(e) => Some(Elem::from(e)),
        Err(err) => {
            warn!(?err, "memory buffer upload failed");
            None
        }
    }
}

/// Splits a desktop entry command line into arguments, honouring quotes and backslashes.
pub fn split_command(cmd: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut has = false;
    let mut chars = cmd.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None, '"' | '\'') => {
                quote = Some(c);
                has = true;
            }
            (Some(q), c) if c == q => quote = None,
            (_, '\\') => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                    has = true;
                }
            }
            (None, c) if c.is_whitespace() => {
                if has {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            (_, c) => {
                cur.push(c);
                has = true;
            }
        }
    }
    if has {
        out.push(cur);
    }
    out
}

fn power(action: &str) {
    if std::env::var("RISC95_DRY_POWER").as_deref() == Ok("1") {
        info!(action, "RISC95_DRY_POWER set: not running systemctl");
        return;
    }
    info!(action, "running systemctl");
    if let Err(err) = Command::new("systemctl").arg(action).spawn() {
        warn!(%err, action, "systemctl failed");
    }
}

impl Shell {
    pub fn new(config: &Config, size: (i32, i32)) -> Shell {
        let started = std::time::Instant::now();
        let mut entries = desktop_entry::load_all(&desktop_entry::default_dirs(), &desktop_entry::locales_from_env());
        config.adjust_entries(&mut entries);
        let menu_source = MenuSource { entries, pinned: config.taskbar.pinned.clone(), terminal: config.terminal.clone() };
        let menu_scale = Scale::for_screen(size.1);
        let menu = menu_source.build(menu_scale);
        info!(entries = menu_source.entries.len(), ms = started.elapsed().as_millis() as u64, "start menu loaded");
        let desktop = parse_color(&config.theme.desktop).unwrap_or(crate::wm::DESKTOP_COLOR);
        Shell {
            desktop,
            wallpaper: Wallpaper::default(),
            menu_source,
            menu_scale,
            menu,
            menu_state: MenuState::default(),
            menu_cache: None,
            taskbar_cache: None,
            tray: Tray::default(),
            arrow: cursor_buffer_from(&cursor::arrow()),
            busy: cursor_buffer_from(&cursor::busy()),
            background: SolidColorBuffer::new(size, desktop),
            super_alone: false,
            swallow_release: false,
            resize_cursors: [ResizeShape::Horizontal, ResizeShape::Vertical, ResizeShape::DiagDown, ResizeShape::DiagUp]
                .into_iter()
                .map(|s| (s, cursor_buffer_from(&cursor::resize(s))))
                .collect(),
            outline: (0..4).map(|_| SolidColorBuffer::default()).collect(),
            preview: SolidColorBuffer::default(),
            switcher_cache: None,
            frame_hover: None,
            frame_pressed: None,
        }
    }
}

impl Shell {
    /// Pixmaps depend on the output size, so drop them; the next frame redraws.
    pub fn output_resized(&mut self, size: (i32, i32)) {
        let scale = Scale::for_screen(size.1);
        if scale != self.menu_scale {
            self.menu_scale = scale;
            self.menu = self.menu_source.build(scale);
        }
        self.tray.drop_popup();
        self.switcher_cache = None;
        self.taskbar_cache = None;
        self.menu_cache = None;
        self.background.update(size, self.desktop);
        self.wallpaper.resize(size);
    }

    pub fn set_desktop_color(&mut self, color: [f32; 4]) {
        self.desktop = color;
    }
}

impl Risc95 {
    pub(crate) fn taskbar_top(&self) -> i32 {
        self.output_size.1 - taskbar_height(self.output_size.1)
    }

    /// How big the taskbar, menu and tray popups are on this screen.
    pub(crate) fn scale(&self) -> Scale {
        Scale::for_screen(self.output_size.1)
    }

    /// True where the shell (menu or taskbar) covers client windows.
    pub fn shell_blocks(&self, y: f64) -> bool {
        self.menu_open || (y >= self.taskbar_top() as f64 && self.taskbar_visible())
    }

    /// A focused fullscreen window hides the taskbar, except while the menu or Alt+Tab is up.
    pub fn taskbar_visible(&self) -> bool {
        self.menu_open || self.wm.switcher.is_some() || !self.focused_fullscreen()
    }

    pub fn set_menu(&mut self, open: bool) {
        if open != self.menu_open {
            self.shell.menu_state = MenuState::default();
        }
        if open {
            self.close_popup();
        }
        self.menu_open = open;
        self.needs_redraw = true;
    }

    pub fn background_element(&mut self) -> Elem {
        let (w, h) = self.output_size;
        let color = self.shell.desktop;
        self.shell.background.update((w, h), color);
        let loc: Point<i32, Physical> = (0, 0).into();
        Elem::from(SolidColorRenderElement::from_buffer(&self.shell.background, loc, 1.0, 1.0, Kind::Unspecified))
    }

    pub fn wallpaper_element(&mut self, renderer: &mut GlesRenderer) -> Option<Elem> {
        let (buf, x, y) = self.shell.wallpaper.current()?;
        memory_element(renderer, buf, x, y, Kind::Unspecified)
    }

    pub fn frame_elements(&mut self, renderer: &mut GlesRenderer, window: &Window) -> Vec<Elem> {
        let Some(loc) = self.space.element_location(window) else { return Vec::new() };
        let size = window.geometry().size;
        if self.wm.entry_for(window).is_some_and(|e| e.fullscreen) {
            return Vec::new();
        }
        let (title, _) = title_and_app_id(window);
        let scale = self.scale();
        let (focused, hover, pressed) = (self.wm.focused, self.shell.frame_hover, self.shell.frame_pressed);
        let Some(entry) = self.wm.entries.iter_mut().find(|e| &e.window == window) else { return Vec::new() };
        let layout = FrameLayout::for_client(size.w, size.h, entry.maximized, scale);
        let id = entry.id;
        let hovered = hover.filter(|h| h.0 == id).map(|h| h.1);
        let key = FrameKey {
            w: layout.w,
            h: layout.h,
            scale,
            title,
            active: focused == Some(id),
            maximized: entry.maximized,
            buttons: ButtonsState { hover: hovered, pressed: pressed.filter(|p| p.0 == id && hovered == Some(p.1)).map(|p| p.1) },
        };
        if entry.frame.key.as_ref() != Some(&key) {
            let pieces = draw_frame(&layout, &key.title, key.active, &key.buttons);
            entry.frame.pieces = pieces.iter().map(|p| (buffer_from(&p.pixmap), p.x, p.y)).collect();
            entry.frame.key = Some(key);
        }
        let origin = (loc.x - layout.client.x, loc.y - layout.client.y);
        entry
            .frame
            .pieces
            .iter()
            .filter_map(|(buf, x, y)| memory_element(renderer, buf, origin.0 + x, origin.1 + y, Kind::Unspecified))
            .collect()
    }

    pub(crate) fn taskbar_model(&self) -> TaskbarModel {
        let mut buttons = Vec::new();
        for entry in self.wm.entries.iter().filter(|e| e.placed) {
            let (title, app_id) = title_and_app_id(&entry.window);
            buttons.push(TaskButton {
                id: entry.id as u64,
                title: if title.is_empty() { app_id } else { title },
                active: self.wm.focused == Some(entry.id) && !entry.minimized,
                minimized: entry.minimized,
                starting: false,
            });
        }
        for rec in &self.launcher.records {
            buttons.push(TaskButton {
                id: STARTING_BASE + rec.pid as u64,
                title: rec.name.clone(),
                active: false,
                minimized: false,
                starting: true,
            });
        }
        TaskbarModel {
            start_pressed: self.menu_open,
            buttons,
            clock_text: self.shell.tray.time_text.clone(),
            date_text: self.shell.tray.date_text.clone(),
            net_connected: self.shell.tray.net_connected,
            volume: self.shell.tray.volume,
            muted: self.shell.tray.muted,
        }
    }

    pub fn taskbar_element(&mut self, renderer: &mut GlesRenderer) -> Option<Elem> {
        let model = self.taskbar_model();
        let stale = self.shell.taskbar_cache.as_ref().is_none_or(|(m, _)| *m != model);
        if stale {
            let buf = buffer_from(&taskbar::render(&model, self.output_size.0, self.scale()));
            self.shell.taskbar_cache = Some((model, buf));
        }
        let (_, buf) = self.shell.taskbar_cache.as_ref()?;
        memory_element(renderer, buf, 0, self.taskbar_top(), Kind::Unspecified)
    }

    pub fn menu_element(&mut self, renderer: &mut GlesRenderer) -> Option<Elem> {
        if !self.menu_open {
            return None;
        }
        let state = self.shell.menu_state;
        let stale = self.shell.menu_cache.as_ref().is_none_or(|(s, _, _)| *s != state);
        if stale {
            let (pm, pos) = self.shell.menu.render(&state, self.output_size);
            self.shell.menu_cache = Some((state, buffer_from(&pm), pos));
        }
        let (_, buf, pos) = self.shell.menu_cache.as_ref()?;
        memory_element(renderer, buf, pos.0, pos.1, Kind::Unspecified)
    }

    pub fn cursor_elements(&mut self, renderer: &mut GlesRenderer) -> Vec<Elem> {
        let (fx, fy) = self.pointer_location;
        let (px, py) = (fx as i32, fy as i32);
        let over_client = !self.shell_blocks(fy) && self.surface_under(self.pointer_location.into()).is_some();
        let status = if over_client { self.cursor_status.clone() } else { CursorImageStatus::default_named() };
        let pending = !self.launcher.records.is_empty();
        if let Some(shape) = self.resize_cursor_shape() {
            let Some((_, buf)) = self.shell.resize_cursors.iter().find(|(s, _)| *s == shape) else { return Vec::new() };
            let (hx, hy) = cursor::RESIZE_HOT;
            return memory_element(renderer, buf, px - hx, py - hy, Kind::Cursor).into_iter().collect();
        }
        match status {
            CursorImageStatus::Hidden => Vec::new(),
            CursorImageStatus::Surface(surface) => {
                let hot = with_states(&surface, |s| {
                    s.data_map
                        .get::<Mutex<CursorImageAttributes>>()
                        .and_then(|m| m.lock().ok().map(|a| a.hotspot))
                        .unwrap_or_default()
                });
                let loc: Point<i32, Physical> = (px - hot.x, py - hot.y).into();
                render_elements_from_surface_tree(renderer, &surface, loc, 1.0, 1.0, Kind::Cursor)
            }
            CursorImageStatus::Named(icon) => {
                let busy = pending || matches!(icon, CursorIcon::Wait | CursorIcon::Progress);
                let buf = if busy { &self.shell.busy } else { &self.shell.arrow };
                memory_element(renderer, buf, px, py, Kind::Cursor).into_iter().collect()
            }
        }
    }

    fn resize_cursor_shape(&self) -> Option<ResizeShape> {
        let shape = |edge| match edge {
            Edge::Top | Edge::Bottom => ResizeShape::Vertical,
            Edge::Left | Edge::Right => ResizeShape::Horizontal,
            Edge::TopLeft | Edge::BottomRight => ResizeShape::DiagDown,
            Edge::TopRight | Edge::BottomLeft => ResizeShape::DiagUp,
        };
        if let Some(Drag { kind: DragKind::Resize { edge, .. }, .. }) = &self.wm.drag {
            return Some(shape(*edge));
        }
        let (x, y) = self.pointer_location;
        if self.wm.drag.is_some() || self.shell_blocks(y) {
            return None;
        }
        match self.frame_hit_at(x as i32, y as i32) {
            Some((_, FrameHit::Border(edge))) => Some(shape(edge)),
            _ => None,
        }
    }

    /// The resize outline: four 2 px bars around the rectangle being dragged.
    pub fn outline_elements(&mut self) -> Vec<Elem> {
        let Some(r) = self.wm.outline else { return Vec::new() };
        const T: i32 = 2;
        const DARK: [f32; 4] = [0.05, 0.05, 0.07, 1.0];
        let bars = [
            ((r.loc.x, r.loc.y), (r.size.w, T)),
            ((r.loc.x, r.loc.y + r.size.h - T), (r.size.w, T)),
            ((r.loc.x, r.loc.y), (T, r.size.h)),
            ((r.loc.x + r.size.w - T, r.loc.y), (T, r.size.h)),
        ];
        let mut out = Vec::new();
        for (buf, (at, size)) in self.shell.outline.iter_mut().zip(bars) {
            buf.update(size, DARK);
            let loc: Point<i32, Physical> = at.into();
            out.push(Elem::from(SolidColorRenderElement::from_buffer(buf, loc, 1.0, 1.0, Kind::Unspecified)));
        }
        out
    }

    /// The translucent edge-snap preview.
    pub fn preview_elements(&mut self) -> Vec<Elem> {
        let Some((_, r)) = self.wm.snap_preview else { return Vec::new() };
        const A: f32 = 0.35;
        self.shell.preview.update(r.size, [0.23 * A, 0.43 * A, 0.65 * A, A]);
        let loc: Point<i32, Physical> = (r.loc.x, r.loc.y).into();
        vec![Elem::from(SolidColorRenderElement::from_buffer(&self.shell.preview, loc, 1.0, 1.0, Kind::Unspecified))]
    }

    /// The Alt+Tab box, centred on the output.
    pub fn switcher_element(&mut self, renderer: &mut GlesRenderer) -> Option<Elem> {
        let (order, idx) = self.wm.switcher.as_ref().map(|s| (s.order.clone(), s.idx))?;
        let titles: Vec<String> = order
            .iter()
            .map(|&id| {
                let (title, app_id) = self.wm.by_id(id).map(|e| title_and_app_id(&e.window)).unwrap_or_default();
                if title.is_empty() { app_id } else { title }
            })
            .collect();
        let stale = self.shell.switcher_cache.as_ref().is_none_or(|(t, i, _, _)| *t != titles || *i != idx);
        if stale {
            let pm = switcher::render(&titles, idx, self.scale());
            let size = (pm.width() as i32, pm.height() as i32);
            self.shell.switcher_cache = Some((titles, idx, buffer_from(&pm), size));
        }
        let (_, _, buf, size) = self.shell.switcher_cache.as_ref()?;
        let x = (self.output_size.0 - size.0) / 2;
        let y = (self.wm.work.size.h - size.1) / 2;
        memory_element(renderer, buf, x, y, Kind::Unspecified)
    }

    pub fn send_cursor_frame(&self) {
        let (Some(output), CursorImageStatus::Surface(surface)) = (self.output.clone(), &self.cursor_status) else { return };
        send_frames_surface_tree(surface, &output, self.start.elapsed(), Some(Duration::ZERO), |_, _| Some(output.clone()));
    }

    fn frame_hit_at(&self, x: i32, y: i32) -> Option<(u32, FrameHit)> {
        let id = self.window_id_at((x as f64, y as f64).into())?;
        let entry = self.wm.by_id(id)?;
        if entry.fullscreen {
            return Some((id, FrameHit::Client));
        }
        let outer = self.outer_rect(&entry.window)?;
        let size = entry.window.geometry().size;
        let layout = FrameLayout::for_client(size.w, size.h, entry.maximized, self.scale());
        Some((id, layout.hit_test(x - outer.loc.x, y - outer.loc.y)?))
    }

    fn frame_button_at(&self, x: i32, y: i32) -> Option<(u32, FrameButton)> {
        match self.frame_hit_at(x, y)? {
            (id, FrameHit::Close) => Some((id, FrameButton::Close)),
            (id, FrameHit::Maximize) => Some((id, FrameButton::Maximize)),
            (id, FrameHit::Minimize) => Some((id, FrameButton::Minimize)),
            _ => None,
        }
    }

    pub fn shell_pointer_motion(&mut self, x: f64, y: f64) {
        if self.menu_open {
            let hit = self.shell.menu.hit_test(&self.shell.menu_state, self.output_size, x as i32, y as i32);
            self.shell.menu.hover(&mut self.shell.menu_state, hit);
        }
        if self.taskbar_visible() {
            self.tray_motion(y as i32);
        }
        self.shell.frame_hover = if self.shell_blocks(y) { None } else { self.frame_button_at(x as i32, y as i32) };
    }

    /// Returns true when the shell used the event and clients must not see it.
    pub fn shell_pointer_button(&mut self, button: u32, pressed: bool) -> bool {
        let (x, y) = (self.pointer_location.0 as i32, self.pointer_location.1 as i32);
        if !pressed {
            return self.shell_release(x, y);
        }
        self.shell.super_alone = false;
        let consumed = self.shell_press(button, x, y);
        self.shell.swallow_release = consumed;
        consumed
    }

    fn shell_release(&mut self, x: i32, y: i32) -> bool {
        self.tray_release();
        self.end_drag();
        let consumed = std::mem::take(&mut self.shell.swallow_release);
        if let Some(pressed) = self.shell.frame_pressed.take() {
            if self.frame_button_at(x, y) == Some(pressed) {
                self.frame_action(pressed.0, pressed.1);
            }
        }
        self.needs_redraw = true;
        consumed
    }

    fn shell_press(&mut self, button: u32, x: i32, y: i32) -> bool {
        let left = button == BTN_LEFT;
        if self.wm.drag.is_some() {
            return true;
        }
        if self.taskbar_visible() && self.tray_press(button, x, y) {
            return true;
        }
        if self.menu_open {
            self.menu_press(left, x, y);
            return true;
        }
        if y >= self.taskbar_top() && self.taskbar_visible() {
            if left {
                self.taskbar_press(x, y - self.taskbar_top());
            }
            return true;
        }
        let Some((id, hit)) = self.frame_hit_at(x, y) else { return false };
        match hit {
            FrameHit::Client => return false,
            FrameHit::Close | FrameHit::Maximize | FrameHit::Minimize if left => {
                self.shell.frame_pressed = self.frame_button_at(x, y);
            }
            _ => {}
        }
        self.focus_window(Some(id));
        match hit {
            FrameHit::Title if left => self.title_press(id),
            FrameHit::Border(edge) if left => self.start_resize(id, edge),
            _ => {}
        }
        true
    }

    fn menu_press(&mut self, left: bool, x: i32, y: i32) {
        let hit = self.shell.menu.hit_test(&self.shell.menu_state, self.output_size, x, y);
        match hit {
            MenuHit::Outside => self.set_menu(false),
            MenuHit::Row(row) if left => {
                if let Some(target) = self.shell.menu.target(row, &self.shell.menu_state) {
                    self.menu_activate(target);
                }
            }
            _ => {}
        }
    }

    fn taskbar_press(&mut self, x: i32, y: i32) {
        let model = self.taskbar_model();
        let layout = TaskbarLayout::compute(&model, self.output_size.0, self.scale());
        match layout.hit_test(x, y) {
            TaskbarHit::Start => self.set_menu(!self.menu_open),
            TaskbarHit::Button(id) if id < STARTING_BASE => self.task_button_click(id as u32),
            _ => {}
        }
    }

    fn task_button_click(&mut self, id: u32) {
        let Some(entry) = self.wm.by_id(id) else { return };
        if !entry.minimized && self.wm.focused == Some(id) {
            self.minimize_window(id);
        } else {
            self.focus_window(Some(id));
        }
    }

    fn frame_action(&mut self, id: u32, button: FrameButton) {
        match button {
            FrameButton::Close => {
                self.close_window(id);
            }
            FrameButton::Minimize => self.minimize_window(id),
            FrameButton::Maximize => {
                let on = !self.wm.by_id(id).is_some_and(|e| e.maximized);
                self.set_maximized(id, on);
            }
        }
    }

    fn menu_activate(&mut self, target: MenuTarget) {
        self.set_menu(false);
        match target {
            MenuTarget::Launch(cmd) => {
                if let Err(err) = self.launcher.spawn(&split_command(&cmd)) {
                    warn!(%err, %cmd, "menu launch failed");
                }
            }
            MenuTarget::Run => {
                let cmd = vec![self.config.terminal.clone()];
                if let Err(err) = self.launcher.spawn(&cmd) {
                    warn!(%err, "terminal launch failed");
                }
            }
            MenuTarget::Restart => power("reboot"),
            MenuTarget::ShutDown => power("poweroff"),
            MenuTarget::LogOut => {
                info!("log out requested");
                self.loop_signal.stop();
            }
        }
    }

    /// Returns true when the key was used by the shell (menu navigation).
    pub fn shell_key(&mut self, evdev: u32, pressed: bool) -> bool {
        const SUPER_L: u32 = 125;
        const SUPER_R: u32 = 126;
        if evdev == SUPER_L || evdev == SUPER_R {
            if pressed {
                self.shell.super_alone = true;
            } else if std::mem::take(&mut self.shell.super_alone) {
                self.set_menu(!self.menu_open);
            }
            return false;
        }
        if pressed {
            self.shell.super_alone = false;
        }
        if self.tray_key(evdev, pressed) {
            return true;
        }
        if !self.menu_open {
            return false;
        }
        if pressed {
            if let Some(key) = menu_key(evdev) {
                self.menu_key(key);
            }
        }
        true
    }

    fn menu_key(&mut self, key: MenuKey) {
        match self.shell.menu.key(&mut self.shell.menu_state, key) {
            MenuEvent::None => {}
            MenuEvent::Close => self.set_menu(false),
            MenuEvent::Activate(target) => self.menu_activate(target),
        }
    }
}

fn menu_key(evdev: u32) -> Option<MenuKey> {
    Some(match evdev {
        1 => MenuKey::Escape,
        28 | 96 => MenuKey::Enter,
        103 => MenuKey::Up,
        108 => MenuKey::Down,
        105 => MenuKey::Left,
        106 => MenuKey::Right,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::split_command;

    #[test]
    fn splits_quotes() {
        assert_eq!(split_command("foot -e 'a b' \"c d\" e\\ f"), vec!["foot", "-e", "a b", "c d", "e f"]);
    }
}
