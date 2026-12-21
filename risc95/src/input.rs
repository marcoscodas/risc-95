use smithay::{
    backend::input::{Axis, AxisSource, ButtonState, KeyState},
    desktop::WindowSurfaceType,
    input::{
        keyboard::{FilterResult, Keycode, Keysym, ModifiersState},
        pointer::{AxisFrame, ButtonEvent, MotionEvent},
    },
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, SERIAL_COUNTER},
};
use tracing::{info, warn};

use crate::{state::Risc95, wm::Side};

pub const BTN_LEFT: u32 = 0x110;
pub const BTN_RIGHT: u32 = 0x111;
pub const BTN_MIDDLE: u32 = 0x112;

/// One input path for libinput (later) and injected control events.
pub enum InputEvent {
    PointerMotion { x: f64, y: f64 },
    PointerButton { button: u32, pressed: bool },
    Key { code: u32, pressed: bool },
    /// Scroll in wl_pointer units (10 per wheel step); `v120` is the high-resolution wheel steps.
    Axis { dx: f64, dy: f64, v120: (i32, i32) },
}

enum Action {
    Terminal,
    CloseFocused,
    Quit,
    SnapLeft,
    SnapRight,
    Maximize,
    RestoreOrMinimize,
}

fn shortcut(mods: &ModifiersState, sym: Keysym) -> Option<Action> {
    if mods.ctrl && mods.alt && (sym == Keysym::t || sym == Keysym::T) {
        return Some(Action::Terminal);
    }
    if mods.ctrl && mods.alt && sym == Keysym::BackSpace {
        return Some(Action::Quit);
    }
    if mods.alt && sym == Keysym::F4 {
        return Some(Action::CloseFocused);
    }
    if mods.logo && !mods.alt && !mods.ctrl {
        return match sym {
            Keysym::Left => Some(Action::SnapLeft),
            Keysym::Right => Some(Action::SnapRight),
            Keysym::Up => Some(Action::Maximize),
            Keysym::Down => Some(Action::RestoreOrMinimize),
            _ => None,
        };
    }
    None
}

impl Risc95 {
    pub fn handle_input(&mut self, event: InputEvent) {
        match event {
            InputEvent::PointerMotion { x, y } => self.pointer_motion(x, y),
            InputEvent::PointerButton { button, pressed } => self.pointer_button(button, pressed),
            InputEvent::Key { code, pressed } => self.key(code, pressed),
            InputEvent::Axis { dx, dy, v120 } => self.pointer_axis(dx, dy, v120),
        }
        self.needs_redraw = true;
    }

    pub fn surface_under(&self, pos: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        let (window, _) = self.space.element_under(pos)?;
        let origin = self.space.element_location(window)? - window.geometry().loc;
        window
            .surface_under(pos - origin.to_f64(), WindowSurfaceType::ALL)
            .map(|(s, p)| (s, (p + origin).to_f64()))
    }

    pub(crate) fn pointer_motion(&mut self, x: f64, y: f64) {
        let (w, h) = self.output_size;
        let x = x.clamp(0.0, (w - 1) as f64);
        let y = y.clamp(0.0, (h - 1) as f64);
        self.pointer_location = (x, y);
        let Some(pointer) = self.seat.get_pointer() else { return };
        self.drag_motion(x, y);
        self.shell_pointer_motion(x, y);
        let under = if self.wm.drag.is_some() || self.shell_blocks(y) { None } else { self.surface_under((x, y).into()) };
        let event = MotionEvent { location: (x, y).into(), serial: SERIAL_COUNTER.next_serial(), time: self.now_ms() };
        pointer.motion(self, under, &event);
        pointer.frame(self);
    }

    fn pointer_axis(&mut self, dx: f64, dy: f64, v120: (i32, i32)) {
        if self.tray_axis(dy, v120.1) {
            return;
        }
        let Some(pointer) = self.seat.get_pointer() else { return };
        let source = if v120 == (0, 0) { AxisSource::Finger } else { AxisSource::Wheel };
        let mut frame = AxisFrame::new(self.now_ms()).source(source);
        for (axis, value, steps) in [(Axis::Horizontal, dx, v120.0), (Axis::Vertical, dy, v120.1)] {
            if value != 0.0 {
                frame = frame.value(axis, value);
            }
            if steps != 0 {
                frame = frame.v120(axis, steps);
            }
        }
        pointer.axis(self, frame);
        pointer.frame(self);
    }

    fn pointer_button(&mut self, button: u32, pressed: bool) {
        if button == BTN_LEFT {
            self.wm.left_down = pressed;
        }
        if self.shell_pointer_button(button, pressed) {
            return;
        }
        let Some(pointer) = self.seat.get_pointer() else { return };
        if pressed {
            let at = self.pointer_location.into();
            if let Some(id) = self.window_id_at(at) {
                self.focus_window(Some(id));
            }
        }
        let state = if pressed { ButtonState::Pressed } else { ButtonState::Released };
        let event = ButtonEvent { button, state, serial: SERIAL_COUNTER.next_serial(), time: self.now_ms() };
        pointer.button(self, &event);
        pointer.frame(self);
    }

    fn key(&mut self, evdev: u32, pressed: bool) {
        if self.shell_key(evdev, pressed) {
            return;
        }
        if self.switcher_key(evdev, pressed) {
            return;
        }
        let Some(keyboard) = self.seat.get_keyboard() else { return };
        let state = if pressed { KeyState::Pressed } else { KeyState::Released };
        let serial = SERIAL_COUNTER.next_serial();
        let time = self.now_ms();
        // evdev codes are offset by 8 in xkb.
        let action = keyboard.input::<Action, _>(self, Keycode::new(evdev + 8), state, serial, time, |_, mods, handle| {
            if pressed {
                if let Some(action) = shortcut(mods, handle.modified_sym()) {
                    return FilterResult::Intercept(action);
                }
            }
            FilterResult::Forward
        });
        if let Some(action) = action {
            self.run_action(action);
        }
    }

    /// Tracks Alt and Shift for the window switcher. Returns true when the key was used up.
    fn switcher_key(&mut self, evdev: u32, pressed: bool) -> bool {
        const TAB: u32 = 15;
        match evdev {
            56 | 100 => {
                self.wm.alt_down = pressed;
                if !pressed {
                    self.switcher_commit();
                }
            }
            42 | 54 => self.wm.shift_down = pressed,
            TAB if pressed && self.wm.alt_down => {
                self.switcher_step(self.wm.shift_down);
                self.wm.tab_swallowed = true;
                return true;
            }
            TAB if !pressed && std::mem::take(&mut self.wm.tab_swallowed) => return true,
            1 if pressed && self.wm.switcher.is_some() => {
                self.switcher_cancel();
                return true;
            }
            _ => {}
        }
        false
    }

    fn run_action(&mut self, action: Action) {
        match action {
            Action::SnapLeft => self.snap_focused(Side::Left),
            Action::SnapRight => self.snap_focused(Side::Right),
            Action::Maximize => self.maximize_focused(),
            Action::RestoreOrMinimize => self.restore_or_minimize_focused(),
            Action::Terminal => {
                let cmd = vec![self.config.terminal.clone()];
                if let Err(err) = self.launcher.spawn(&cmd) {
                    warn!(%err, "terminal launch failed");
                }
            }
            Action::CloseFocused => {
                if let Some(id) = self.wm.focused {
                    self.close_window(id);
                }
            }
            Action::Quit => {
                info!("quit requested");
                self.loop_signal.stop();
            }
        }
    }
}

/// US layout: key name or single character to (evdev code, needs shift).
pub fn key_for_name(name: &str) -> Option<(u32, bool)> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return key_for_char(c);
    }
    let code = match name.to_ascii_lowercase().as_str() {
        "escape" | "esc" => 1,
        "backspace" => 14,
        "tab" => 15,
        "return" | "enter" => 28,
        "space" => 57,
        "control_l" | "ctrl" | "control" => 29,
        "shift_l" | "shift" => 42,
        "alt_l" | "alt" => 56,
        "super_l" | "super" | "logo" => 125,
        "up" => 103,
        "left" => 105,
        "right" => 106,
        "down" => 108,
        "home" => 102,
        "end" => 107,
        "page_up" | "pageup" => 104,
        "page_down" | "pagedown" => 109,
        "delete" => 111,
        n if n.starts_with('f') => match n[1..].parse::<u32>().ok()? {
            f @ 1..=10 => 58 + f,
            11 => 87,
            12 => 88,
            _ => return None,
        },
        _ => return None,
    };
    Some((code, false))
}

fn key_for_char(c: char) -> Option<(u32, bool)> {
    const LETTERS: &str = "qwertyuiop";
    const HOME: &str = "asdfghjkl";
    const BOTTOM: &str = "zxcvbnm";
    let lower = c.to_ascii_lowercase();
    let shift = c.is_ascii_uppercase();
    if let Some(i) = LETTERS.find(lower) {
        return Some((16 + i as u32, shift));
    }
    if let Some(i) = HOME.find(lower) {
        return Some((30 + i as u32, shift));
    }
    if let Some(i) = BOTTOM.find(lower) {
        return Some((44 + i as u32, shift));
    }
    let plain = |code| Some((code, false));
    let shifted = |code| Some((code, true));
    match c {
        '1'..='9' => plain(2 + (c as u32 - '1' as u32)),
        '0' => plain(11),
        '!' => shifted(2),
        '@' => shifted(3),
        '#' => shifted(4),
        '$' => shifted(5),
        '%' => shifted(6),
        '^' => shifted(7),
        '&' => shifted(8),
        '*' => shifted(9),
        '(' => shifted(10),
        ')' => shifted(11),
        '-' => plain(12),
        '_' => shifted(12),
        '=' => plain(13),
        '+' => shifted(13),
        '[' => plain(26),
        '{' => shifted(26),
        ']' => plain(27),
        '}' => shifted(27),
        ';' => plain(39),
        ':' => shifted(39),
        '\'' => plain(40),
        '"' => shifted(40),
        '`' => plain(41),
        '~' => shifted(41),
        '\\' => plain(43),
        '|' => shifted(43),
        ',' => plain(51),
        '<' => shifted(51),
        '.' => plain(52),
        '>' => shifted(52),
        '/' => plain(53),
        '?' => shifted(53),
        ' ' => plain(57),
        '\n' => plain(28),
        '\t' => plain(15),
        _ => None,
    }
}
