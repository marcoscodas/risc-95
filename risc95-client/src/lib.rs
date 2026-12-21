//! A small Wayland client toolkit for RISC-95 apps: one xdg-toplevel window drawn with wl_shm,
//! pointer and keyboard input (xkbcommon, key repeat) and a UTF-8 text clipboard.
//!
//! Pixels come from the app as RGBA bytes (premultiplied, as tiny-skia makes them).

pub mod keys;
mod screen;
mod shm;

pub use screen::screen_height;

use keys::{Mods, Xkb};
use shm::Buffers;
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::fs::FileExt;
use std::os::fd::{AsFd, OwnedFd};
use std::time::{Duration, Instant};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source,
    wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{event_created_child, Connection, Dispatch, EventQueue, QueueHandle, WEnum};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

pub const BTN_LEFT: u32 = 0x110;
const TEXT_MIMES: [&str; 3] = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"];
const STALE_FRAME: Duration = Duration::from_millis(100);

pub type Error = Box<dyn std::error::Error>;

fn ignore_would_block<T: Default>(r: Result<T, wayland_client::backend::WaylandError>) -> Result<T, wayland_client::backend::WaylandError> {
    match r {
        Err(wayland_client::backend::WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(T::default()),
        other => other,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Damage {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Damage {
    pub fn union(self, o: Damage) -> Damage {
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        Damage { x, y, w: (self.x + self.w).max(o.x + o.w) - x, h: (self.y + self.h).max(o.y + o.h) - y }
    }

    pub fn clip(self, w: i32, h: i32) -> Option<Damage> {
        let x0 = self.x.max(0);
        let y0 = self.y.max(0);
        let x1 = (self.x + self.w).min(w);
        let y1 = (self.y + self.h).min(h);
        (x1 > x0 && y1 > y0).then_some(Damage { x: x0, y: y0, w: x1 - x0, h: y1 - y0 })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct KeyEvent {
    pub sym: u32,
    /// UTF-8 the key produces; empty for keys that do not type text.
    pub text: String,
    pub mods: Mods,
    pub repeat: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The window size changed (or was first decided).
    Resize { w: i32, h: i32, fullscreen: bool },
    Close,
    PointerMove { x: i32, y: i32 },
    PointerLeave,
    Button { x: i32, y: i32, button: u32, down: bool },
    Scroll { dy: f64 },
    Key(KeyEvent),
}

struct Repeat {
    code: u32,
    next: Instant,
}

struct OfferMimes(std::sync::Mutex<Vec<String>>);

struct Inner {
    events: Vec<Event>,
    shm: wl_shm::WlShm,
    surface: wl_surface::WlSurface,
    manager: Option<wl_data_device_manager::WlDataDeviceManager>,
    device: Option<wl_data_device::WlDataDevice>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    xkb: Option<Xkb>,
    pos: (i32, i32),
    last_serial: u32,
    size: (i32, i32),
    fullscreen: bool,
    pending: Option<(i32, i32, bool)>,
    configured: bool,
    closed: bool,
    frame_sent: Option<Instant>,
    buffers: Option<Buffers>,
    repeat: Option<Repeat>,
    repeat_rate: i32,
    repeat_delay: i32,
    selection: Option<wl_data_offer::WlDataOffer>,
    source: Option<wl_data_source::WlDataSource>,
    own_text: Option<String>,
}

pub struct Client {
    conn: Connection,
    queue: EventQueue<Inner>,
    inner: Inner,
    _wm: xdg_wm_base::XdgWmBase,
    xdg_surface: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
}

impl Client {
    /// Connects and creates the window. A fixed window gets min = max = (w, h).
    pub fn connect(title: &str, app_id: &str, w: i32, h: i32, fixed: bool) -> Result<Client, Error> {
        let conn = Connection::connect_to_env()?;
        let (globals, queue) = registry_queue_init::<Inner>(&conn)?;
        let qh = queue.handle();
        let compositor: wl_compositor::WlCompositor = globals.bind(&qh, 1..=4, ())?;
        let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ())?;
        let wm: xdg_wm_base::XdgWmBase = globals.bind(&qh, 1..=3, ())?;
        let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=5, ())?;
        let manager = globals.bind::<wl_data_device_manager::WlDataDeviceManager, _, _>(&qh, 1..=3, ()).ok();
        let device = manager.as_ref().map(|m| m.get_data_device(&seat, &qh, ()));
        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = wm.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_title(title.into());
        toplevel.set_app_id(app_id.into());
        if fixed {
            toplevel.set_min_size(w, h);
            toplevel.set_max_size(w, h);
        } else {
            toplevel.set_min_size(320, 240);
        }
        surface.commit();
        let inner = Inner {
            events: Vec::new(),
            shm,
            surface,
            manager,
            device,
            pointer: None,
            keyboard: None,
            xkb: Xkb::new(),
            pos: (0, 0),
            last_serial: 0,
            size: (w, h),
            fullscreen: false,
            pending: None,
            configured: false,
            closed: false,
            frame_sent: None,
            buffers: None,
            repeat: None,
            repeat_rate: 25,
            repeat_delay: 400,
            selection: None,
            source: None,
            own_text: None,
        };
        let mut c = Client { conn, queue, inner, _wm: wm, xdg_surface, toplevel };
        c.queue.roundtrip(&mut c.inner)?;
        Ok(c)
    }

    pub fn size(&self) -> (i32, i32) {
        self.inner.size
    }

    pub fn is_configured(&self) -> bool {
        self.inner.configured
    }

    pub fn set_title(&self, title: &str) {
        self.toplevel.set_title(title.into());
    }

    pub fn set_fullscreen(&self, on: bool) {
        if on {
            self.toplevel.set_fullscreen(None);
        } else {
            self.toplevel.unset_fullscreen();
        }
    }

    /// True when a new frame may be sent: a free buffer and no frame still waiting.
    pub fn ready(&self) -> bool {
        let i = &self.inner;
        if !i.configured {
            return false;
        }
        let waiting = i.frame_sent.is_some_and(|t| t.elapsed() < STALE_FRAME);
        !waiting && i.buffers.as_ref().is_none_or(|b| b.has_free())
    }

    /// Sends the damaged part of an RGBA pixel buffer of size w x h.
    pub fn present(&mut self, rgba: &[u8], w: i32, h: i32, damage: Damage) {
        let qh = self.queue.handle();
        let i = &mut self.inner;
        if i.buffers.as_ref().is_none_or(|b| b.size() != (w, h)) {
            i.buffers = Buffers::new(&i.shm, w, h, &qh);
        }
        let Some(bufs) = i.buffers.as_mut() else { return };
        let Some(d) = damage.clip(w, h) else { return };
        let Some(buf) = bufs.take_free(d, rgba) else { return };
        i.surface.frame(&qh, ());
        i.frame_sent = Some(Instant::now());
        i.surface.attach(Some(&buf), 0, 0);
        i.surface.damage_buffer(d.x, d.y, d.w, d.h);
        i.surface.commit();
        let _ = self.conn.flush();
    }

    /// Waits up to timeout_ms for input and returns what arrived (empty on timeout).
    pub fn poll(&mut self, timeout_ms: i64) -> Result<Vec<Event>, Error> {
        self.queue.dispatch_pending(&mut self.inner)?;
        if self.inner.events.is_empty() {
            self.wait_for_socket(timeout_ms)?;
        }
        self.inner.apply_pending_size();
        self.inner.make_repeats();
        if self.inner.closed {
            self.inner.events.push(Event::Close);
            self.inner.closed = false;
        }
        Ok(std::mem::take(&mut self.inner.events))
    }

    fn wait_for_socket(&mut self, timeout_ms: i64) -> Result<(), Error> {
        // A full socket buffer or a spurious wake-up is not an error.
        ignore_would_block(self.queue.flush())?;
        let wait = match self.inner.repeat_in() {
            Some(ms) => timeout_ms.min(ms),
            None => timeout_ms,
        }
        .max(0);
        let Some(guard) = self.queue.prepare_read() else {
            self.queue.dispatch_pending(&mut self.inner)?;
            return Ok(());
        };
        let ts = rustix::event::Timespec { tv_sec: wait / 1000, tv_nsec: (wait % 1000) * 1_000_000 };
        let ready = {
            let fd = guard.connection_fd();
            let mut fds = [rustix::event::PollFd::new(&fd, rustix::event::PollFlags::IN)];
            rustix::event::poll(&mut fds, Some(&ts)).unwrap_or(0) > 0
        };
        if ready {
            ignore_would_block(guard.read())?;
            self.queue.dispatch_pending(&mut self.inner)?;
        }
        Ok(())
    }

    /// Takes the clipboard (this app becomes the owner).
    pub fn set_clipboard(&mut self, text: &str) {
        let qh = self.queue.handle();
        let i = &mut self.inner;
        let (Some(m), Some(dev)) = (i.manager.as_ref(), i.device.as_ref()) else { return };
        let src = m.create_data_source(&qh, ());
        for mime in TEXT_MIMES {
            src.offer(mime.to_string());
        }
        dev.set_selection(Some(&src), i.last_serial);
        if let Some(old) = i.source.replace(src) {
            old.destroy();
        }
        i.own_text = Some(text.to_string());
        let _ = self.conn.flush();
    }

    /// Reads the clipboard text, from ourselves or from the owning client.
    pub fn clipboard(&mut self) -> Option<String> {
        if let Some(t) = &self.inner.own_text {
            return Some(t.clone());
        }
        let offer = self.inner.selection.clone()?;
        let mime = {
            let data = offer.data::<OfferMimes>()?;
            let have = data.0.lock().ok()?;
            TEXT_MIMES.iter().find(|m| have.iter().any(|h| h == *m))?.to_string()
        };
        let (rd, wr) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC).ok()?;
        offer.receive(mime, wr.as_fd());
        drop(wr);
        self.conn.flush().ok()?;
        read_pipe(rd)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.toplevel.destroy();
        self.xdg_surface.destroy();
        let _ = self.conn.flush();
    }
}

fn read_pipe(rd: OwnedFd) -> Option<String> {
    let mut file = File::from(rd);
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let left = deadline.checked_duration_since(Instant::now())?;
        let ts = rustix::event::Timespec { tv_sec: left.as_secs() as i64, tv_nsec: left.subsec_nanos() as i64 };
        let ready = {
            let mut fds = [rustix::event::PollFd::new(&file, rustix::event::PollFlags::IN)];
            rustix::event::poll(&mut fds, Some(&ts)).ok()? > 0
        };
        if !ready {
            return None;
        }
        match file.read(&mut chunk).ok()? {
            0 => break,
            n => out.extend_from_slice(&chunk[..n]),
        }
        if out.len() > 64 << 20 {
            return None;
        }
    }
    String::from_utf8(out).ok()
}

impl Inner {
    fn apply_pending_size(&mut self) {
        if let Some((w, h, fs)) = self.pending.take() {
            self.size = (w, h);
            self.fullscreen = fs;
            self.events.push(Event::Resize { w, h, fullscreen: fs });
        }
    }

    fn repeat_in(&self) -> Option<i64> {
        let r = self.repeat.as_ref()?;
        Some(r.next.saturating_duration_since(Instant::now()).as_millis() as i64)
    }

    fn make_repeats(&mut self) {
        let Some(r) = self.repeat.as_mut() else { return };
        let Some(xkb) = self.xkb.as_ref() else { return };
        let step = Duration::from_millis((1000 / self.repeat_rate.max(1)) as u64);
        let now = Instant::now();
        let mut n = 0;
        while r.next <= now && n < 8 {
            let (sym, text) = xkb.sym_and_text(r.code);
            self.events.push(Event::Key(KeyEvent { sym, text, mods: xkb.mods(), repeat: true }));
            r.next += step;
            n += 1;
        }
        if r.next <= now {
            r.next = now + step;
        }
    }

    fn key(&mut self, code: u32, pressed: bool) {
        let Some(xkb) = self.xkb.as_ref() else { return };
        if !pressed {
            if self.repeat.as_ref().is_some_and(|r| r.code == code) {
                self.repeat = None;
            }
            return;
        }
        let (sym, text) = xkb.sym_and_text(code);
        let mods = xkb.mods();
        self.events.push(Event::Key(KeyEvent { sym, text, mods, repeat: false }));
        self.repeat = xkb.repeats(code).then(|| Repeat {
            code,
            next: Instant::now() + Duration::from_millis(self.repeat_delay.max(0) as u64),
        });
    }
}

macro_rules! ignore_events {
    ($($t:ty),* $(,)?) => {$(
        impl Dispatch<$t, ()> for Inner {
            fn event(_: &mut Self, _: &$t, _: <$t as wayland_client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}

ignore_events!(wl_compositor::WlCompositor, wl_shm::WlShm, wl_shm_pool::WlShmPool, wl_surface::WlSurface);
ignore_events!(wl_data_device_manager::WlDataDeviceManager);

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Inner {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<wl_buffer::WlBuffer, shm::BufferId> for Inner {
    fn event(s: &mut Self, _: &wl_buffer::WlBuffer, event: wl_buffer::Event, id: &shm::BufferId, _: &Connection, _: &QueueHandle<Self>) {
        if let (wl_buffer::Event::Release, Some(b)) = (event, s.buffers.as_mut()) {
            b.release(*id);
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for Inner {
    fn event(s: &mut Self, _: &wl_callback::WlCallback, event: wl_callback::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_callback::Event::Done { .. } = event {
            s.frame_sent = None;
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Inner {
    fn event(_: &mut Self, wm: &xdg_wm_base::XdgWmBase, event: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for Inner {
    fn event(s: &mut Self, xs: &xdg_surface::XdgSurface, event: xdg_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = event {
            xs.ack_configure(serial);
            if !s.configured {
                s.configured = true;
                s.pending.get_or_insert((s.size.0, s.size.1, s.fullscreen));
            }
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Inner {
    fn event(s: &mut Self, _: &xdg_toplevel::XdgToplevel, event: xdg_toplevel::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            xdg_toplevel::Event::Configure { width, height, states } => {
                let fs = states.chunks_exact(4).any(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]]) == xdg_toplevel::State::Fullscreen as u32);
                let w = if width > 0 { width } else { s.size.0 };
                let h = if height > 0 { height } else { s.size.1 };
                if (w, h, fs) != (s.size.0, s.size.1, s.fullscreen) || !s.configured {
                    s.pending = Some((w, h, fs));
                }
            }
            xdg_toplevel::Event::Close => s.closed = true,
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Inner {
    fn event(s: &mut Self, seat: &wl_seat::WlSeat, event: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        let wl_seat::Event::Capabilities { capabilities: WEnum::Value(caps) } = event else { return };
        if caps.contains(wl_seat::Capability::Pointer) && s.pointer.is_none() {
            s.pointer = Some(seat.get_pointer(qh, ()));
        }
        if caps.contains(wl_seat::Capability::Keyboard) && s.keyboard.is_none() {
            s.keyboard = Some(seat.get_keyboard(qh, ()));
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Inner {
    fn event(s: &mut Self, _: &wl_pointer::WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use wl_pointer::Event as E;
        match event {
            E::Enter { serial, surface_x, surface_y, .. } => {
                s.last_serial = serial;
                s.pos = (surface_x as i32, surface_y as i32);
                s.events.push(Event::PointerMove { x: s.pos.0, y: s.pos.1 });
            }
            E::Motion { surface_x, surface_y, .. } => {
                s.pos = (surface_x as i32, surface_y as i32);
                s.events.push(Event::PointerMove { x: s.pos.0, y: s.pos.1 });
            }
            E::Leave { .. } => s.events.push(Event::PointerLeave),
            E::Button { serial, button, state: WEnum::Value(st), .. } => {
                let down = st == wl_pointer::ButtonState::Pressed;
                if down {
                    s.last_serial = serial;
                }
                s.events.push(Event::Button { x: s.pos.0, y: s.pos.1, button, down });
            }
            E::Axis { axis: WEnum::Value(wl_pointer::Axis::VerticalScroll), value, .. } => {
                s.events.push(Event::Scroll { dy: value });
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Inner {
    fn event(s: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use wl_keyboard::Event as E;
        match event {
            E::Keymap { fd, size, .. } => {
                // Read at offset 0: the file offset is shared with the compositor, which just wrote it.
                let mut bytes = vec![0u8; size as usize];
                let text = match File::from(fd).read_exact_at(&mut bytes, 0) {
                    Ok(()) => String::from_utf8_lossy(&bytes).into_owned(),
                    Err(_) => String::new(),
                };
                if let Some(x) = s.xkb.as_mut() {
                    x.set_keymap(&text);
                }
            }
            E::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => {
                if let Some(x) = s.xkb.as_mut() {
                    x.update_mask(mods_depressed, mods_latched, mods_locked, group);
                }
            }
            E::Key { serial, key, state: WEnum::Value(st), .. } => {
                s.last_serial = serial;
                s.key(key, st == wl_keyboard::KeyState::Pressed);
            }
            E::Enter { serial, .. } => s.last_serial = serial,
            E::Leave { .. } => s.repeat = None,
            E::RepeatInfo { rate, delay } => {
                s.repeat_rate = rate;
                s.repeat_delay = delay;
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for Inner {
    fn event(s: &mut Self, _: &wl_data_device::WlDataDevice, event: wl_data_device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_data_device::Event::Selection { id } = event {
            s.selection = id;
        }
    }

    event_created_child!(Inner, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, OfferMimes(Default::default())),
    ]);
}

impl Dispatch<wl_data_offer::WlDataOffer, OfferMimes> for Inner {
    fn event(_: &mut Self, _: &wl_data_offer::WlDataOffer, event: wl_data_offer::Event, data: &OfferMimes, _: &Connection, _: &QueueHandle<Self>) {
        if let (wl_data_offer::Event::Offer { mime_type }, Ok(mut v)) = (event, data.0.lock()) {
            v.push(mime_type);
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, ()> for Inner {
    fn event(s: &mut Self, src: &wl_data_source::WlDataSource, event: wl_data_source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_source::Event::Send { fd, .. } => {
                if let Some(text) = s.own_text.clone() {
                    // A thread, so a slow reader cannot stall the window.
                    std::thread::spawn(move || {
                        let _ = File::from(fd).write_all(text.as_bytes());
                    });
                }
            }
            wl_data_source::Event::Cancelled => {
                src.destroy();
                if s.source.as_ref().is_some_and(|c| c.id() == src.id()) {
                    s.source = None;
                    s.own_text = None;
                }
            }
            _ => {}
        }
    }
}

use wayland_client::Proxy;
