use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    time::Duration,
};

use serde_json::{json, Value};
use smithay::reexports::calloop::{generic::Generic, Interest, LoopHandle, Mode, PostAction};
use tracing::{info, warn};

use crate::{
    input::{key_for_name, InputEvent, BTN_LEFT, BTN_MIDDLE, BTN_RIGHT},
    state::Risc95,
    wm::title_and_app_id,
};

/// RISC95_CTL wins; otherwise $XDG_RUNTIME_DIR/NAME.sock, with NAME from `--socket` (default "risc95").
fn socket_path(name: Option<&str>) -> Result<String, String> {
    if let Ok(path) = std::env::var("RISC95_CTL") {
        return Ok(path);
    }
    let dir = std::env::var("XDG_RUNTIME_DIR").map_err(|_| "XDG_RUNTIME_DIR not set".to_string())?;
    Ok(format!("{dir}/{}.sock", name.unwrap_or("risc95")))
}

pub fn cleanup(name: Option<&str>) {
    if let Ok(path) = socket_path(name) {
        let _ = std::fs::remove_file(path);
    }
}

pub fn init(name: Option<&str>, handle: &LoopHandle<'static, Risc95>) -> Result<(), String> {
    let path = socket_path(name)?;
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).map_err(|e| format!("{path}: {e}"))?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    handle
        .insert_source(Generic::new(listener, Interest::READ, Mode::Level), |_, listener, state| {
            loop {
                match listener.accept() {
                    Ok((stream, _)) => serve(state, stream),
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(err) => {
                        warn!(%err, "ctl accept");
                        break;
                    }
                }
            }
            Ok(PostAction::Continue)
        })
        .map_err(|e| e.to_string())?;
    info!(%path, "control socket ready");
    Ok(())
}

fn serve(state: &mut Risc95, stream: UnixStream) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut line = String::new();
    if BufReader::new(&stream).read_line(&mut line).is_err() {
        return;
    }
    let reply = state.run_command(line.trim_end_matches(['\r', '\n']));
    let mut stream = stream;
    let _ = writeln!(stream, "{reply}");
}

/// Client side of `risc95 ctl ...`. Returns the process exit code.
pub fn client(args: &[String]) -> i32 {
    let path = match socket_path(None) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("risc95 ctl: {err}");
            return 1;
        }
    };
    let mut stream = match UnixStream::connect(&path) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("risc95 ctl: cannot connect to {path}: {err}");
            return 1;
        }
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    if writeln!(stream, "{}", args.join(" ")).is_err() {
        eprintln!("risc95 ctl: write failed");
        return 1;
    }
    let mut reply = String::new();
    if stream.read_to_string(&mut reply).is_err() {
        eprintln!("risc95 ctl: read failed");
        return 1;
    }
    print!("{reply}");
    let failed = serde_json::from_str::<Value>(reply.trim()).ok().and_then(|v| v.get("error").cloned()).is_some();
    i32::from(failed)
}

fn ok() -> Value {
    json!({"ok": true})
}

fn err(msg: impl ToString) -> Value {
    json!({"error": msg.to_string()})
}

impl Risc95 {
    pub fn run_command(&mut self, line: &str) -> String {
        let words: Vec<&str> = line.split_whitespace().collect();
        let line = line.trim_start();
        let Some((cmd, args)) = words.split_first() else { return err("empty command").to_string() };
        self.needs_redraw = true;
        let value = match *cmd {
            "state" => self.cmd_state(),
            "windows" => json!(self.window_list()),
            "screenshot" => match args.first() {
                Some(path) => match crate::render::screenshot(self, path) {
                    Ok(()) => json!({"ok": true, "path": path}),
                    Err(e) => err(e),
                },
                None => err("screenshot PATH"),
            },
            "launch" => {
                let argv: Vec<String> = args.iter().map(|s| s.to_string()).collect();
                match self.launcher.spawn(&argv) {
                    Ok(pid) => json!({"ok": true, "pid": pid}),
                    Err(e) => err(e),
                }
            }
            "pointer-move" => self.cmd_pointer_move(args),
            "pointer-button" => self.cmd_pointer_button(args),
            "scroll" => self.cmd_scroll(args),
            "click" => self.cmd_click(args, 1),
            "dblclick" => self.cmd_click(args, 2),
            "key" => self.cmd_key(args),
            "type" => self.cmd_type(line["type".len()..].strip_prefix(' ').unwrap_or("")),
            "keycombo" => self.cmd_keycombo(args),
            "focus" => match parse_id(args) {
                Some(id) if self.wm.by_id(id).is_some() => {
                    self.focus_window(Some(id));
                    ok()
                }
                _ => err("focus ID: no such window"),
            },
            "close" => match parse_id(args) {
                Some(id) if self.close_window(id) => ok(),
                _ => err("close ID: no such window"),
            },
            "menu" => match args.first().copied() {
                Some("open") => self.cmd_menu(true),
                Some("close") => self.cmd_menu(false),
                _ => err("menu open|close"),
            },
            "reload-config" => self.reload_config(),
            "quit" => {
                self.loop_signal.stop();
                ok()
            }
            other => err(format!("unknown command: {other}")),
        };
        value.to_string()
    }

    fn cmd_menu(&mut self, open: bool) -> Value {
        self.set_menu(open);
        ok()
    }

    fn window_list(&self) -> Vec<Value> {
        let mut out = Vec::new();
        for entry in &self.wm.entries {
            let (title, app_id) = title_and_app_id(&entry.window);
            let loc = self.space.element_location(&entry.window).or(entry.minimized.then_some(entry.min_loc));
            let rect = loc.map(|loc| (loc, entry.window.geometry().size));
            let (x, y, w, h) = rect.map_or((0, 0, 0, 0), |(l, s)| (l.x, l.y, s.w, s.h));
            out.push(json!({
                "id": entry.id, "app_id": app_id, "title": title,
                "x": x, "y": y, "w": w, "h": h,
                "focused": self.wm.focused == Some(entry.id),
                "minimized": entry.minimized, "maximized": entry.maximized, "fullscreen": entry.fullscreen, "mapped": entry.placed,
                "snap": entry.snap.map(|s| format!("{s:?}").to_lowercase()),
            }));
        }
        out
    }

    fn cmd_state(&mut self) -> Value {
        let (w, h) = self.output_size;
        let outputs: Vec<Value> = self.output.iter().map(|o| json!({"name": o.name(), "w": w, "h": h})).collect();
        let windows = self.window_list();
        let fps = self.fps();
        json!({
            "outputs": outputs,
            "windows": windows,
            "menu_open": self.menu_open,
            "fps": fps,
            "frames_rendered": self.frames_rendered,
        })
    }

    fn cmd_pointer_move(&mut self, args: &[&str]) -> Value {
        match parse_xy(args) {
            Some((x, y)) => {
                self.handle_input(InputEvent::PointerMotion { x, y });
                ok()
            }
            None => err("pointer-move X Y"),
        }
    }

    /// Wheel steps: positive DY scrolls down, positive DX scrolls right.
    fn cmd_scroll(&mut self, args: &[&str]) -> Value {
        let Some((sx, sy)) = parse_xy(args) else { return err("scroll DX DY") };
        let v120 = ((sx * 120.0).round() as i32, (sy * 120.0).round() as i32);
        self.handle_input(InputEvent::Axis { dx: sx * 15.0, dy: sy * 15.0, v120 });
        ok()
    }

    fn cmd_pointer_button(&mut self, args: &[&str]) -> Value {
        let button = match args.first().copied() {
            Some("left") => BTN_LEFT,
            Some("right") => BTN_RIGHT,
            Some("middle") => BTN_MIDDLE,
            _ => return err("pointer-button left|right|middle press|release"),
        };
        let pressed = match args.get(1).copied() {
            Some("press") => true,
            Some("release") => false,
            _ => return err("pointer-button left|right|middle press|release"),
        };
        self.handle_input(InputEvent::PointerButton { button, pressed });
        ok()
    }

    fn cmd_click(&mut self, args: &[&str], count: u32) -> Value {
        let Some((x, y)) = parse_xy(args) else { return err("click X Y") };
        self.handle_input(InputEvent::PointerMotion { x, y });
        for _ in 0..count {
            self.handle_input(InputEvent::PointerButton { button: BTN_LEFT, pressed: true });
            self.handle_input(InputEvent::PointerButton { button: BTN_LEFT, pressed: false });
        }
        ok()
    }

    fn cmd_key(&mut self, args: &[&str]) -> Value {
        let Some((code, _)) = args.first().and_then(|n| key_for_name(n)) else { return err("key NAME press|release") };
        let pressed = match args.get(1).copied() {
            Some("press") => true,
            Some("release") => false,
            _ => return err("key NAME press|release"),
        };
        self.handle_input(InputEvent::Key { code, pressed });
        ok()
    }

    fn cmd_type(&mut self, text: &str) -> Value {
        for c in text.chars() {
            let Some((code, shift)) = key_for_name(&c.to_string()) else { return err(format!("cannot type {c:?}")) };
            self.tap(code, shift);
        }
        ok()
    }

    fn tap(&mut self, code: u32, shift: bool) {
        const SHIFT: u32 = 42;
        if shift {
            self.handle_input(InputEvent::Key { code: SHIFT, pressed: true });
        }
        self.handle_input(InputEvent::Key { code, pressed: true });
        self.handle_input(InputEvent::Key { code, pressed: false });
        if shift {
            self.handle_input(InputEvent::Key { code: SHIFT, pressed: false });
        }
    }

    fn cmd_keycombo(&mut self, args: &[&str]) -> Value {
        let Some(combo) = args.first() else { return err("keycombo super+left") };
        let Some(codes) = combo.split('+').map(|n| key_for_name(n).map(|k| k.0)).collect::<Option<Vec<u32>>>() else {
            return err(format!("unknown key in {combo}"));
        };
        for &code in &codes {
            self.handle_input(InputEvent::Key { code, pressed: true });
        }
        for &code in codes.iter().rev() {
            self.handle_input(InputEvent::Key { code, pressed: false });
        }
        ok()
    }
}

fn parse_id(args: &[&str]) -> Option<u32> {
    args.first()?.parse().ok()
}

fn parse_xy(args: &[&str]) -> Option<(f64, f64)> {
    Some((args.first()?.parse().ok()?, args.get(1)?.parse().ok()?))
}
