use risc95_client::keys;
use risc95_client::{Client, Damage, Event, BTN_LEFT};
use risc95_settings::config::{self, Settings};
use risc95_settings::scan;
use risc95_settings::ui::{self, Action, App, Key};
use risc95_ui::theme::{set_app_scale, Scale};
use std::path::PathBuf;
use std::process::Command;

struct State {
    app: App,
    config: PathBuf,
    dirty: bool,
    closed: bool,
}

/// The risc95 next to this binary first, then PATH, then the installed one.
fn risc95_candidates() -> Vec<std::path::PathBuf> {
    let sibling = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("risc95")));
    let mut list: Vec<_> = sibling.filter(|p| p.exists()).into_iter().collect();
    list.push("risc95".into());
    list.push("/usr/local/bin/risc95".into());
    list
}

fn reload_message() -> String {
    let run = |bin: &std::path::Path| Command::new(bin).args(["ctl", "reload-config"]).output();
    let out = risc95_candidates().iter().find_map(|bin| run(bin).ok());
    match out {
        Some(o) if o.status.success() => "Applied.".into(),
        Some(_) => "Saved. RISC-95 did not reload (not running?).".into(),
        None => "Saved. Could not run risc95 ctl.".into(),
    }
}

impl State {
    fn apply(&mut self) {
        self.app.status = match config::save(&self.config, &self.app.result()) {
            Ok(()) => reload_message(),
            Err(e) => format!("Not saved: {e}"),
        };
        self.dirty = true;
    }

    fn act(&mut self, a: Action) {
        match a {
            Action::None => {}
            Action::Redraw => self.dirty = true,
            Action::Apply => self.apply(),
            Action::Ok => {
                self.apply();
                self.closed = true;
            }
            Action::Cancel => self.closed = true,
        }
    }

    fn event(&mut self, ev: Event) {
        match ev {
            Event::Close => self.closed = true,
            Event::Resize { .. } => self.dirty = true,
                        Event::Button { x, y, button: BTN_LEFT, down } => {
                let a = self.app.pointer_button(x, y, down);
                self.act(a);
            }
            Event::Scroll { dy } => {
                let a = self.app.scroll_by(if dy > 0.0 { 1 } else { -1 });
                self.act(a);
            }
            Event::Key(k) => {
                if let Some(key) = key_from_sym(k.sym, k.mods.shift) {
                    let a = self.app.key(key);
                    self.act(a);
                }
            }
            _ => {}
        }
    }
}

fn key_from_sym(sym: u32, shift: bool) -> Option<Key> {
    Some(match sym {
        keys::TAB if shift => Key::ShiftTab,
        // Shift+Tab arrives as ISO_Left_Tab.
        0xfe20 => Key::ShiftTab,
        keys::TAB => Key::Tab,
        0x20 => Key::Space,
        keys::RETURN | keys::KP_ENTER => Key::Enter,
        keys::UP => Key::Up,
        keys::DOWN => Key::Down,
        keys::ESCAPE => Key::Esc,
        _ => return None,
    })
}

fn config_arg() -> PathBuf {
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--config" {
            if let Some(p) = args.next() {
                return PathBuf::from(p);
            }
        }
    }
    config::config_path()
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    set_app_scale(Scale::for_screen(risc95_client::screen_height().unwrap_or(0)));
    let (w, h) = ui::size();
    let config = config_arg();
    let settings: Settings = config::load(&config);
    let files = scan::find_wallpapers(&scan::wallpaper_dirs());
    let app = App::new(settings, files, scan::system_layout());
    let mut client = Client::connect("Settings", "risc95-settings", w, h, true)?;
    let mut state = State { app, config, dirty: false, closed: false };
    while !state.closed {
        for ev in client.poll(1000)? {
            state.event(ev);
        }
        if state.dirty && client.ready() {
            state.dirty = false;
            let pm = state.app.render();
            client.present(pm.data(), w, h, Damage { x: 0, y: 0, w, h });
        }
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("risc95-settings: {e}");
        std::process::exit(1);
    }
}
