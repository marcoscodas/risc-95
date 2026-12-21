use std::time::{Duration, Instant};

use risc95_ui::{
    frame::{Edge, FrameSize},
    theme::{taskbar_height, Scale},
};
use smithay::{
    desktop::Window,
    input::pointer::MotionEvent,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, Rectangle, Size, SERIAL_COUNTER},
    wayland::{
        compositor::with_states,
        shell::xdg::{SurfaceCachedState, ToplevelSurface, XdgToplevelSurfaceData},
    },
};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::ResizeEdge;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State as ToplevelState;
use tracing::info;

use crate::{shell::FrameCache, state::{server_side, Risc95}};

pub const DESKTOP_COLOR: [f32; 4] = rgb(0x2f, 0x5d, 0x62);

const fn rgb(r: u8, g: u8, b: u8) -> [f32; 4] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0]
}

/// At least this much of a title bar stays inside the work area while moving.
const KEEP_VISIBLE: i32 = 24;
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
const DRAG_THRESHOLD: f64 = 3.0;
/// Smallest client size when the client sets no minimum.
const MIN_CLIENT: (i32, i32) = (60, 30);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Left,
    Right,
}

pub enum DragKind {
    /// `off` is the pointer position minus the client location.
    Move { off: Point<f64, Logical>, moved: bool },
    /// `start` and `rect` are outer rectangles; `rect` follows the pointer.
    Resize { edge: Edge, start: Rectangle<i32, Logical>, rect: Rectangle<i32, Logical> },
}

pub struct Drag {
    pub id: u32,
    pub kind: DragKind,
    pub origin: (f64, f64),
}

pub struct Switcher {
    pub order: Vec<u32>,
    pub idx: usize,
}

pub struct WinEntry {
    pub id: u32,
    pub window: Window,
    pub placed: bool,
    pub frame: FrameCache,
    pub minimized: bool,
    pub maximized: bool,
    pub fullscreen: bool,
    /// Client location and size before going fullscreen.
    pub fs_prev: Option<Rectangle<i32, Logical>>,
    pub snap: Option<Side>,
    /// Client location and size before maximising or snapping.
    pub restore: Option<Rectangle<i32, Logical>>,
    /// Client location while minimised (the window is unmapped from the space).
    pub min_loc: Point<i32, Logical>,
}

pub struct Wm {
    pub entries: Vec<WinEntry>,
    pub focused: Option<u32>,
    pub work: Rectangle<i32, Logical>,
    /// Border and title bar sizes on this screen.
    pub frame: FrameSize,
    pub drag: Option<Drag>,
    pub snap_preview: Option<(Side, Rectangle<i32, Logical>)>,
    pub outline: Option<Rectangle<i32, Logical>>,
    /// Window ids, most recently focused first.
    pub mru: Vec<u32>,
    pub switcher: Option<Switcher>,
    pub alt_down: bool,
    pub shift_down: bool,
    pub left_down: bool,
    pub tab_swallowed: bool,
    pub last_title_click: Option<(u32, Instant)>,
    next_id: u32,
    placed_count: i32,
}

impl Wm {
    pub fn new(output: (i32, i32)) -> Self {
        Wm {
            entries: Vec::new(),
            focused: None,
            work: Rectangle::new((0, 0).into(), (output.0, output.1 - taskbar_height(output.1)).into()),
            frame: FrameSize::new(Scale::for_screen(output.1)),
            drag: None,
            snap_preview: None,
            outline: None,
            mru: Vec::new(),
            switcher: None,
            alt_down: false,
            shift_down: false,
            left_down: false,
            tab_swallowed: false,
            last_title_click: None,
            next_id: 1,
            placed_count: 0,
        }
    }

    pub fn entry_for(&self, window: &Window) -> Option<&WinEntry> {
        self.entries.iter().find(|e| &e.window == window)
    }

    fn by_surface(&self, surface: &WlSurface) -> Option<&WinEntry> {
        self.entries.iter().find(|e| e.window.toplevel().is_some_and(|t| t.wl_surface() == surface))
    }

    pub fn by_id(&self, id: u32) -> Option<&WinEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    fn next_cascade(&mut self) -> Point<i32, Logical> {
        let at = 40 + self.placed_count % 8 * (self.frame.title + 8);
        self.placed_count += 1;
        (self.work.loc.x + at, self.work.loc.y + at).into()
    }
}

/// Moves a client rectangle (frame included) so the whole window lies inside `work` when it fits.
fn clamp_client(work: Rectangle<i32, Logical>, f: FrameSize, loc: Point<i32, Logical>, size: Size<i32, Logical>) -> Point<i32, Logical> {
    let (ow, oh) = (size.w + 2 * f.border, size.h + 2 * f.border + f.title);
    let min_x = work.loc.x + f.border;
    let min_y = work.loc.y + f.border + f.title;
    let max_x = (work.loc.x + work.size.w - ow + f.border).max(min_x);
    let max_y = (work.loc.y + work.size.h - oh + f.border + f.title).max(min_y);
    (loc.x.clamp(min_x, max_x), loc.y.clamp(min_y, max_y)).into()
}

/// Outer rectangle of a window snapped to one half of the work area.
fn half_rect(work: Rectangle<i32, Logical>, side: Side) -> Rectangle<i32, Logical> {
    let half = work.size.w / 2;
    match side {
        Side::Left => Rectangle::new(work.loc, (half, work.size.h).into()),
        Side::Right => Rectangle::new((work.loc.x + half, work.loc.y).into(), (work.size.w - half, work.size.h).into()),
    }
}

/// Client location and size inside an outer rectangle.
fn client_geometry(f: FrameSize, outer: Rectangle<i32, Logical>) -> (Point<i32, Logical>, Size<i32, Logical>) {
    let loc = (outer.loc.x + f.border, outer.loc.y + f.border + f.title).into();
    let size = (outer.size.w - 2 * f.border, outer.size.h - 2 * f.border - f.title).into();
    (loc, size)
}

fn resize_flags(edge: Edge) -> (bool, bool, bool, bool) {
    use Edge::*;
    let left = matches!(edge, Left | TopLeft | BottomLeft);
    let right = matches!(edge, Right | TopRight | BottomRight);
    let top = matches!(edge, Top | TopLeft | TopRight);
    let bottom = matches!(edge, Bottom | BottomLeft | BottomRight);
    (left, right, top, bottom)
}

fn edge_from_xdg(edges: ResizeEdge) -> Option<Edge> {
    Some(match edges {
        ResizeEdge::Top => Edge::Top,
        ResizeEdge::Bottom => Edge::Bottom,
        ResizeEdge::Left => Edge::Left,
        ResizeEdge::Right => Edge::Right,
        ResizeEdge::TopLeft => Edge::TopLeft,
        ResizeEdge::TopRight => Edge::TopRight,
        ResizeEdge::BottomLeft => Edge::BottomLeft,
        ResizeEdge::BottomRight => Edge::BottomRight,
        _ => return None,
    })
}

/// Keeps KEEP_VISIBLE pixels of the title bar inside the work area. `loc` is the client location.
fn clamp_visible(work: Rectangle<i32, Logical>, loc: Point<i32, Logical>, size: Size<i32, Logical>, b: i32, title: i32) -> Point<i32, Logical> {
    let outer_w = size.w + 2 * b;
    let min_x = work.loc.x + KEEP_VISIBLE - outer_w + b;
    let max_x = work.loc.x + work.size.w - KEEP_VISIBLE + b;
    let min_y = work.loc.y + b + title;
    let max_y = (work.loc.y + work.size.h).max(min_y);
    (loc.x.clamp(min_x, max_x), loc.y.clamp(min_y, max_y)).into()
}

pub fn title_and_app_id(window: &Window) -> (String, String) {
    let Some(top) = window.toplevel() else { return Default::default() };
    with_states(top.wl_surface(), |states| {
        states
            .data_map
            .get::<XdgToplevelSurfaceData>()
            .and_then(|d| d.lock().ok().map(|d| (d.title.clone().unwrap_or_default(), d.app_id.clone().unwrap_or_default())))
            .unwrap_or_default()
    })
}

impl Risc95 {
    fn default_client_size(&self) -> Size<i32, Logical> {
        let f = self.wm.frame;
        let work = self.wm.work.size;
        (work.w * 2 / 3 - 2 * f.border, work.h * 2 / 3 - 2 * f.border - f.title).into()
    }

    pub fn wm_new_toplevel(&mut self, surface: ToplevelSurface) {
        let size = self.default_client_size();
        surface.with_pending_state(|s| s.size = Some(size));
        server_side(&surface);
        let window = Window::new_wayland_window(surface);
        let id = self.wm.next_id;
        self.wm.next_id += 1;
        self.wm.entries.push(WinEntry { id, window, placed: false,
            frame: FrameCache::default(),
            minimized: false,
            maximized: false,
            fullscreen: false,
            fs_prev: None,
            snap: None,
            restore: None,
            min_loc: (0, 0).into(),
        });
    }

    pub fn wm_remove(&mut self, surface: &WlSurface) {
        let Some(pos) = self.wm.entries.iter().position(|e| e.window.toplevel().is_some_and(|t| t.wl_surface() == surface)) else {
            return;
        };
        let entry = self.wm.entries.remove(pos);
        self.wm.mru.retain(|&i| i != entry.id);
        if self.wm.drag.as_ref().is_some_and(|d| d.id == entry.id) {
            self.wm.drag = None;
            self.wm.outline = None;
            self.wm.snap_preview = None;
        }
        self.space.unmap_elem(&entry.window);
        if self.wm.focused == Some(entry.id) {
            self.wm.focused = None;
            let next = self.space.elements().next_back().and_then(|w| self.wm.entry_for(w)).map(|e| e.id);
            self.focus_window(next);
        }
        self.needs_redraw = true;
    }

    pub fn wm_commit(&mut self, root: &WlSurface) {
        let f = self.wm.frame;
        let Some(entry) = self.wm.by_surface(root) else { return };
        let window = entry.window.clone();
        window.on_commit();
        let Some(top) = window.toplevel() else { return };
        if !top.is_initial_configure_sent() {
            top.send_configure();
            return;
        }
        let placed = entry.placed;
        let id = entry.id;
        let geo = window.geometry();
        if !placed && geo.size.w > 0 && geo.size.h > 0 {
            let outer = self.wm.next_cascade();
            let client = outer + Point::from((f.border, f.border + f.title));
            let fullscreen = self.wm.by_id(id).is_some_and(|e| e.fullscreen);
            let loc = if fullscreen { Point::from((0, 0)) } else { client };
            self.space.map_element(window, loc, false);
            let default_size = self.default_client_size();
            if let Some(e) = self.wm.entries.iter_mut().find(|e| e.id == id) {
                e.placed = true;
                if fullscreen {
                    e.fs_prev = Some(Rectangle::new(client, default_size));
                }
            }
            self.launcher.toplevel_mapped(None);
            info!(id, "window mapped");
            self.focus_window(Some(id));
        }
    }

    pub fn wm_activate_surface(&mut self, surface: &WlSurface) {
        if let Some(id) = self.wm.by_surface(surface).map(|e| e.id) {
            self.focus_window(Some(id));
        }
    }

    pub fn focus_window(&mut self, id: Option<u32>) {
        self.needs_redraw = true;
        let Some(id) = id else {
            self.wm.focused = None;
            if let Some(kb) = self.seat.get_keyboard() {
                kb.set_focus(self, None, SERIAL_COUNTER.next_serial());
            }
            return;
        };
        let Some(window) = self.wm.by_id(id).map(|e| e.window.clone()) else { return };
        self.restore_window(id);
        self.wm.focused = Some(id);
        self.wm.mru.retain(|&i| i != id);
        self.wm.mru.insert(0, id);
        self.space.raise_element(&window, true);
        let surface = window.toplevel().map(|t| t.wl_surface().clone());
        if let Some(kb) = self.seat.get_keyboard() {
            kb.set_focus(self, surface, SERIAL_COUNTER.next_serial());
        }
    }

    /// Outer rectangle (border and title bar included) of a mapped window.
    pub fn outer_rect(&self, window: &Window) -> Option<Rectangle<i32, Logical>> {
        let f = self.wm.frame;
        let loc = self.space.element_location(window)?;
        if self.wm.entry_for(window).is_some_and(|e| e.fullscreen) {
            return Some(Rectangle::from_size(self.output_size.into()));
        }
        let size = window.geometry().size;
        let b = if self.wm.entry_for(window).is_some_and(|e| e.maximized) { 0 } else { f.border };
        Some(Rectangle::new((loc.x - b, loc.y - b - f.title).into(), (size.w + 2 * b, size.h + 2 * b + f.title).into()))
    }

    pub fn minimize_window(&mut self, id: u32) {
        let Some(entry) = self.wm.entries.iter_mut().find(|e| e.id == id) else { return };
        if entry.minimized || !entry.placed {
            return;
        }
        let Some(loc) = self.space.element_location(&entry.window) else { return };
        entry.min_loc = loc;
        entry.minimized = true;
        let window = entry.window.clone();
        self.space.unmap_elem(&window);
        if self.wm.focused == Some(id) {
            self.wm.focused = None;
            let next = self.space.elements().next_back().and_then(|w| self.wm.entry_for(w)).map(|e| e.id);
            self.focus_window(next);
        }
        self.needs_redraw = true;
    }

    /// Maps a minimised window again; focus is up to the caller.
    fn restore_window(&mut self, id: u32) {
        let Some(entry) = self.wm.entries.iter_mut().find(|e| e.id == id) else { return };
        if !entry.minimized {
            return;
        }
        entry.minimized = false;
        let loc = if entry.fullscreen { (0, 0).into() } else { entry.min_loc };
        self.space.map_element(entry.window.clone(), loc, false);
    }

    pub fn set_fullscreen(&mut self, id: u32, on: bool) {
        let f = self.wm.frame;
        let output = self.output_size;
        let work = self.wm.work;
        let Some(entry) = self.wm.entries.iter_mut().find(|e| e.id == id) else { return };
        let Some(top) = entry.window.toplevel().cloned() else { return };
        if entry.fullscreen == on {
            top.send_pending_configure();
            return;
        }
        let window = entry.window.clone();
        let mapped = entry.placed && !entry.minimized;
        let current = if !entry.placed {
            None
        } else if entry.minimized {
            Some(entry.min_loc)
        } else {
            self.space.element_location(&window)
        };
        entry.fullscreen = on;
        let (loc, size) = if on {
            if let Some(loc) = current {
                entry.fs_prev = Some(Rectangle::new(loc, window.geometry().size));
            }
            ((0, 0).into(), output.into())
        } else if entry.maximized {
            (Point::from((work.loc.x, work.loc.y + f.title)), (work.size.w, work.size.h - f.title).into())
        } else {
            match entry.fs_prev.take() {
                Some(r) => (r.loc, r.size),
                None => (current.unwrap_or_default(), window.geometry().size),
            }
        };
        top.with_pending_state(|s| {
            if on {
                s.states.set(ToplevelState::Fullscreen);
            } else {
                s.states.unset(ToplevelState::Fullscreen);
            }
            s.size = Some(size);
        });
        // The first configure goes out on the first commit.
        if top.is_initial_configure_sent() {
            top.send_pending_configure();
        }
        if mapped {
            self.space.map_element(window, loc, false);
        } else if entry.placed {
            entry.min_loc = loc;
        }
        self.needs_redraw = true;
    }

    pub fn set_fullscreen_surface(&mut self, surface: &ToplevelSurface, on: bool) {
        let id = self.wm.entries.iter().find(|e| e.window.toplevel() == Some(surface)).map(|e| e.id);
        match id {
            Some(id) => self.set_fullscreen(id, on),
            None => {
                surface.send_pending_configure();
            }
        }
    }

    /// The topmost window is fullscreen and its surface fills the output.
    pub fn fullscreen_covers_output(&self) -> bool {
        let Some(window) = self.space.elements().next_back() else { return false };
        let (w, h) = self.output_size;
        self.wm.entry_for(window).is_some_and(|e| e.fullscreen && !e.minimized)
            && window.geometry().size.w >= w
            && window.geometry().size.h >= h
    }

    pub fn focused_fullscreen(&self) -> bool {
        self.wm.focused.and_then(|id| self.wm.by_id(id)).is_some_and(|e| e.fullscreen && !e.minimized)
    }

    pub fn set_maximized(&mut self, id: u32, on: bool) {
        let f = self.wm.frame;
        let Some(entry) = self.wm.entries.iter_mut().find(|e| e.id == id) else { return };
        if entry.maximized == on || !entry.placed || entry.minimized || entry.fullscreen {
            return;
        }
        let Some(top) = entry.window.toplevel().cloned() else { return };
        let window = entry.window.clone();
        let work = self.wm.work;
        let (loc, size) = if on {
            let Some(loc) = self.space.element_location(&window) else { return };
            if entry.restore.is_none() {
                entry.restore = Some(Rectangle::new(loc, window.geometry().size));
            }
            (Point::from((work.loc.x, work.loc.y + f.title)), (work.size.w, work.size.h - f.title).into())
        } else {
            match entry.restore.take() {
                Some(r) => (r.loc, r.size),
                None => return,
            }
        };
        entry.maximized = on;
        entry.snap = None;
        top.with_pending_state(|s| {
            if on {
                s.states.set(ToplevelState::Maximized);
            } else {
                s.states.unset(ToplevelState::Maximized);
            }
            s.size = Some(size);
        });
        top.send_pending_configure();
        self.space.map_element(window, loc, false);
        self.needs_redraw = true;
    }

    pub fn set_maximized_surface(&mut self, surface: &ToplevelSurface, on: bool) {
        let id = self.wm.entries.iter().find(|e| e.window.toplevel() == Some(surface)).map(|e| e.id);
        match id {
            Some(id) => self.set_maximized(id, on),
            None => {
                surface.send_pending_configure();
            }
        }
    }

    pub fn window_id_at(&self, point: Point<f64, Logical>) -> Option<u32> {
        self.space
            .elements()
            .rev()
            .find(|w| self.outer_rect(w).is_some_and(|r| r.to_f64().contains(point)))
            .and_then(|w| self.wm.entry_for(w))
            .map(|e| e.id)
    }

    /// Adopts a new output size: work area, shell pixmaps, and every window pulled inside.
    pub fn apply_output_size(&mut self, size: (i32, i32)) {
        if size == self.output_size {
            return;
        }
        info!(?size, old = ?self.output_size, "output size changed");
        self.output_size = size;
        self.wm.work = Rectangle::new((0, 0).into(), (size.0, size.1 - taskbar_height(size.1)).into());
        self.wm.frame = FrameSize::new(Scale::for_screen(size.1));
        self.shell.output_resized(size);
        let work = self.wm.work;
        let ids: Vec<u32> = self.wm.entries.iter().map(|e| e.id).collect();
        for id in ids {
            self.fit_window(id, work);
        }
        self.needs_redraw = true;
    }

    fn fit_window(&mut self, id: u32, work: Rectangle<i32, Logical>) {
        let f = self.wm.frame;
        let Some(entry) = self.wm.entries.iter_mut().find(|e| e.id == id) else { return };
        let window = entry.window.clone();
        if entry.fullscreen && !entry.minimized {
            let Some(top) = window.toplevel().cloned() else { return };
            top.with_pending_state(|s| s.size = Some(self.output_size.into()));
            top.send_pending_configure();
            self.space.map_element(window, (0, 0), false);
            return;
        }
        if entry.maximized && !entry.minimized {
            let Some(top) = window.toplevel().cloned() else { return };
            top.with_pending_state(|s| s.size = Some((work.size.w, work.size.h - f.title).into()));
            top.send_pending_configure();
            self.space.map_element(window, (work.loc.x, work.loc.y + f.title), false);
            return;
        }
        if let Some(side) = entry.snap.filter(|_| !entry.minimized) {
            let Some(top) = window.toplevel().cloned() else { return };
            let (loc, size) = client_geometry(f, half_rect(work, side));
            top.with_pending_state(|s| s.size = Some(size));
            top.send_pending_configure();
            self.space.map_element(window, loc, false);
            return;
        }
        let mut size = window.geometry().size;
        let (max_w, max_h) = (work.size.w - 2 * f.border, work.size.h - 2 * f.border - f.title);
        if size.w > max_w || size.h > max_h {
            size = (size.w.min(max_w), size.h.min(max_h)).into();
            if let Some(top) = window.toplevel() {
                top.with_pending_state(|s| s.size = Some(size));
                top.send_pending_configure();
            }
        }
        if let Some(r) = entry.restore.as_mut() {
            r.loc = clamp_client(work, f, r.loc, r.size);
        }
        if entry.minimized {
            entry.min_loc = clamp_client(work, f, entry.min_loc, size);
            return;
        }
        if let Some(loc) = self.space.element_location(&window) {
            self.space.map_element(window, clamp_client(work, f, loc, size), false);
        }
    }

    pub fn close_window(&mut self, id: u32) -> bool {
        match self.wm.by_id(id).and_then(|e| e.window.toplevel().cloned()) {
            Some(top) => {
                top.send_close();
                true
            }
            None => false,
        }
    }
}

// Drags: move, resize, snap.
impl Risc95 {
    fn drop_pointer_focus(&mut self) {
        let Some(pointer) = self.seat.get_pointer() else { return };
        let (x, y) = self.pointer_location;
        let event = MotionEvent { location: (x, y).into(), serial: SERIAL_COUNTER.next_serial(), time: self.now_ms() };
        pointer.motion(self, None, &event);
        pointer.frame(self);
    }

    pub fn start_move(&mut self, id: u32) {
        let Some(window) = self.wm.by_id(id).map(|e| e.window.clone()) else { return };
        let Some(loc) = self.space.element_location(&window) else { return };
        let origin = self.pointer_location;
        let off = (origin.0 - loc.x as f64, origin.1 - loc.y as f64).into();
        self.wm.drag = Some(Drag { id, kind: DragKind::Move { off, moved: false }, origin });
        self.drop_pointer_focus();
    }

    pub fn start_resize(&mut self, id: u32, edge: Edge) {
        let Some(window) = self.wm.by_id(id).map(|e| e.window.clone()) else { return };
        let Some(outer) = self.outer_rect(&window) else { return };
        let origin = self.pointer_location;
        self.wm.drag = Some(Drag { id, kind: DragKind::Resize { edge, start: outer, rect: outer }, origin });
        self.drop_pointer_focus();
    }

    pub fn wm_move_request(&mut self, surface: &ToplevelSurface) {
        let id = self.wm.entries.iter().find(|e| e.window.toplevel() == Some(surface) && e.placed && !e.fullscreen).map(|e| e.id);
        if let (Some(id), true, true) = (id, self.wm.left_down, self.wm.drag.is_none()) {
            self.focus_window(Some(id));
            self.start_move(id);
            self.shell.swallow_release = true;
        }
    }

    pub fn wm_resize_request(&mut self, surface: &ToplevelSurface, edges: ResizeEdge) {
        let id = self.wm.entries.iter().find(|e| e.window.toplevel() == Some(surface) && e.placed && !e.maximized && !e.fullscreen).map(|e| e.id);
        let (Some(id), Some(edge)) = (id, edge_from_xdg(edges)) else { return };
        if self.wm.left_down && self.wm.drag.is_none() {
            self.focus_window(Some(id));
            self.start_resize(id, edge);
            self.shell.swallow_release = true;
        }
    }

    /// Title bar press: a second press within the double-click time toggles maximise, else a move starts.
    pub fn title_press(&mut self, id: u32) {
        let now = Instant::now();
        let again = self.wm.last_title_click.take().is_some_and(|(last, at)| last == id && now.duration_since(at) < DOUBLE_CLICK);
        if again {
            let on = !self.wm.by_id(id).is_some_and(|e| e.maximized);
            self.set_maximized(id, on);
            return;
        }
        self.wm.last_title_click = Some((id, now));
        self.start_move(id);
    }

    pub fn drag_motion(&mut self, x: f64, y: f64) {
        let Some(mut drag) = self.wm.drag.take() else { return };
        let alive = self.wm.by_id(drag.id).map(|e| e.window.clone());
        if let Some(window) = alive {
            match &mut drag.kind {
                DragKind::Move { off, moved } => self.move_step(&window, drag.id, drag.origin, (x, y), off, moved),
                DragKind::Resize { edge, start, rect } => *rect = self.resize_step(&window, *edge, *start, drag.origin, (x, y)),
            }
            if let DragKind::Resize { rect, .. } = &drag.kind {
                self.wm.outline = Some(*rect);
            }
            self.wm.drag = Some(drag);
        }
        self.needs_redraw = true;
    }

    fn move_step(&mut self, window: &Window, id: u32, origin: (f64, f64), ptr: (f64, f64), off: &mut Point<f64, Logical>, moved: &mut bool) {
        let f = self.wm.frame;
        if !*moved {
            if (ptr.0 - origin.0).abs() < DRAG_THRESHOLD && (ptr.1 - origin.1).abs() < DRAG_THRESHOLD {
                return;
            }
            *moved = true;
            if self.wm.by_id(id).is_some_and(|e| e.maximized || e.snap.is_some()) {
                if let Some(new_off) = self.unsnap_under_pointer(id, origin) {
                    *off = new_off;
                }
            }
        }
        let want = Point::from(((ptr.0 - off.x).round() as i32, (ptr.1 - off.y).round() as i32));
        let b = if self.wm.by_id(id).is_some_and(|e| e.maximized) { 0 } else { f.border };
        let loc = clamp_visible(self.wm.work, want, window.geometry().size, b, f.title);
        self.space.map_element(window.clone(), loc, false);
        let work = self.wm.work;
        let side = if ptr.0 <= 0.0 {
            Some(Side::Left)
        } else if ptr.0 >= (self.output_size.0 - 1) as f64 {
            Some(Side::Right)
        } else {
            None
        };
        self.wm.snap_preview = side.map(|s| (s, half_rect(work, s)));
    }

    /// Restores a maximised or snapped window at its old size with the pointer on its title bar.
    /// Returns the new pointer offset inside the client.
    fn unsnap_under_pointer(&mut self, id: u32, ptr: (f64, f64)) -> Option<Point<f64, Logical>> {
        let f = self.wm.frame;
        let window = self.wm.by_id(id)?.window.clone();
        let outer = self.outer_rect(&window)?;
        let restore = self.wm.by_id(id)?.restore?;
        let frac = ((ptr.0 - outer.loc.x as f64) / outer.size.w.max(1) as f64).clamp(0.0, 1.0);
        let outer_x = ptr.0 - frac * (restore.size.w + 2 * f.border) as f64;
        let outer_y = ptr.1 - (ptr.1 - outer.loc.y as f64).min((f.border + f.title / 2) as f64);
        let loc: Point<i32, Logical> = ((outer_x.round() as i32) + f.border, (outer_y.round() as i32) + f.border + f.title).into();
        let entry = self.wm.entries.iter_mut().find(|e| e.id == id)?;
        entry.maximized = false;
        entry.snap = None;
        entry.restore = None;
        let top = window.toplevel()?.clone();
        top.with_pending_state(|s| {
            s.states.unset(ToplevelState::Maximized);
            s.size = Some(restore.size);
        });
        top.send_pending_configure();
        self.space.map_element(window, loc, false);
        Some((ptr.0 - loc.x as f64, ptr.1 - loc.y as f64).into())
    }

    fn size_limits(&self, window: &Window) -> ((i32, i32), (i32, i32)) {
        let Some(top) = window.toplevel() else { return (MIN_CLIENT, (i32::MAX, i32::MAX)) };
        let (min, max) = with_states(top.wl_surface(), |s| {
            let mut cached = s.cached_state.get::<SurfaceCachedState>();
            let c = cached.current();
            (c.min_size, c.max_size)
        });
        let lim = |v: i32, none: i32| if v > 0 { v } else { none };
        ((lim(min.w, MIN_CLIENT.0), lim(min.h, MIN_CLIENT.1)), (lim(max.w, i32::MAX), lim(max.h, i32::MAX)))
    }

    fn resize_step(&self, window: &Window, edge: Edge, start: Rectangle<i32, Logical>, origin: (f64, f64), ptr: (f64, f64)) -> Rectangle<i32, Logical> {
        let f = self.wm.frame;
        let (dx, dy) = ((ptr.0 - origin.0).round() as i32, (ptr.1 - origin.1).round() as i32);
        let (left, right, top, bottom) = resize_flags(edge);
        let (min, max) = self.size_limits(window);
        let grow = |len: i32, delta: i32, lo: i32, hi: i32, extra: i32| (len + delta).clamp(lo + extra, hi.saturating_add(extra));
        let w = if right { grow(start.size.w, dx, min.0, max.0, 2 * f.border) } else if left { grow(start.size.w, -dx, min.0, max.0, 2 * f.border) } else { start.size.w };
        let h = if bottom { grow(start.size.h, dy, min.1, max.1, 2 * f.border + f.title) } else if top { grow(start.size.h, -dy, min.1, max.1, 2 * f.border + f.title) } else { start.size.h };
        let x = if left { start.loc.x + start.size.w - w } else { start.loc.x };
        let y = if top { start.loc.y + start.size.h - h } else { start.loc.y };
        Rectangle::new((x, y).into(), (w, h).into())
    }

    /// Button released: apply a snap, or send the one configure of a resize.
    pub fn end_drag(&mut self) {
        let Some(drag) = self.wm.drag.take() else { return };
        let preview = self.wm.snap_preview.take();
        self.wm.outline = None;
        match drag.kind {
            DragKind::Move { moved: true, .. } => {
                if let Some((side, _)) = preview {
                    self.snap_window(drag.id, side);
                }
            }
            DragKind::Resize { start, rect, .. } if rect != start => self.apply_resize(drag.id, rect),
            _ => {}
        }
        self.needs_redraw = true;
        let (x, y) = self.pointer_location;
        self.pointer_motion(x, y);
    }

    fn apply_resize(&mut self, id: u32, outer: Rectangle<i32, Logical>) {
        let f = self.wm.frame;
        let Some(entry) = self.wm.entries.iter_mut().find(|e| e.id == id) else { return };
        let window = entry.window.clone();
        entry.snap = None;
        entry.restore = None;
        let Some(top) = window.toplevel().cloned() else { return };
        let (loc, size) = client_geometry(f, outer);
        top.with_pending_state(|s| s.size = Some(size));
        top.send_pending_configure();
        self.space.map_element(window, loc, false);
        info!(id, w = size.w, h = size.h, "resize applied");
    }

    pub fn snap_window(&mut self, id: u32, side: Side) {
        let f = self.wm.frame;
        let work = self.wm.work;
        let Some(entry) = self.wm.entries.iter_mut().find(|e| e.id == id) else { return };
        if !entry.placed || entry.minimized || entry.fullscreen {
            return;
        }
        let window = entry.window.clone();
        let Some(top) = window.toplevel().cloned() else { return };
        let Some(old) = self.space.element_location(&window) else { return };
        if entry.restore.is_none() {
            entry.restore = Some(Rectangle::new(old, window.geometry().size));
        }
        entry.snap = Some(side);
        entry.maximized = false;
        let (loc, size) = client_geometry(f, half_rect(work, side));
        top.with_pending_state(|s| {
            s.states.unset(ToplevelState::Maximized);
            s.size = Some(size);
        });
        top.send_pending_configure();
        self.space.map_element(window, loc, false);
        self.needs_redraw = true;
    }

    /// Back to the size and place from before maximise or snap.
    pub fn restore_size(&mut self, id: u32) -> bool {
        if self.wm.by_id(id).is_some_and(|e| e.maximized) {
            self.set_maximized(id, false);
            return true;
        }
        let Some(entry) = self.wm.entries.iter_mut().find(|e| e.id == id) else { return false };
        let (Some(_), Some(r)) = (entry.snap.take(), entry.restore.take()) else { return false };
        let window = entry.window.clone();
        if let Some(top) = window.toplevel() {
            top.with_pending_state(|s| s.size = Some(r.size));
            top.send_pending_configure();
        }
        self.space.map_element(window, r.loc, false);
        self.needs_redraw = true;
        true
    }

    pub fn snap_focused(&mut self, side: Side) {
        if let Some(id) = self.wm.focused {
            self.snap_window(id, side);
        }
    }

    pub fn maximize_focused(&mut self) {
        if let Some(id) = self.wm.focused {
            self.set_maximized(id, true);
        }
    }

    pub fn restore_or_minimize_focused(&mut self) {
        let Some(id) = self.wm.focused else { return };
        if !self.restore_size(id) {
            self.minimize_window(id);
        }
    }
}

// Alt+Tab.
impl Risc95 {
    pub fn switcher_step(&mut self, back: bool) {
        if let Some(s) = self.wm.switcher.as_mut() {
            let n = s.order.len();
            s.idx = if back { (s.idx + n - 1) % n } else { (s.idx + 1) % n };
        } else {
            let order: Vec<u32> = self.wm.mru.iter().copied().filter(|&id| self.wm.by_id(id).is_some_and(|e| e.placed)).collect();
            if order.len() < 2 {
                return;
            }
            let idx = if back { order.len() - 1 } else { 1 };
            self.wm.switcher = Some(Switcher { order, idx });
        }
        self.needs_redraw = true;
    }

    pub fn switcher_commit(&mut self) {
        if let Some(s) = self.wm.switcher.take() {
            if let Some(&id) = s.order.get(s.idx) {
                self.focus_window(Some(id));
            }
        }
        self.needs_redraw = true;
    }

    pub fn switcher_cancel(&mut self) {
        self.wm.switcher = None;
        self.needs_redraw = true;
    }
}
