//! risc95-write: a distraction-free Markdown writer for the RISC-95 desktop.

use risc95_client::Client;
use risc95_ui::theme::{dp, set_app_scale, Scale};
use risc95_write::app::{App, Effect};
use risc95_write::config;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const AUTOSAVE: Duration = Duration::from_secs(30);

fn run() -> Result<(), Box<dyn std::error::Error>> {
    set_app_scale(Scale::for_screen(risc95_client::screen_height().unwrap_or(0)));
    let (w, h) = (dp(900), dp(640));
    let mut client = Client::connect("RISC-95 Write", "risc95-write", w, h, false)?;
    let mut app = App::new(w, h, Some(config::path()));
    if let Some(file) = std::env::args().nth(1) {
        if let Err(e) = app.load(&PathBuf::from(&file)) {
            eprintln!("risc95-write: cannot open {file}: {e}");
        }
    }
    let mut title = String::new();
    let mut next_autosave = Instant::now() + AUTOSAVE;
    while !app.wants_quit() {
        let mut wait = if !client.ready() { 30 } else if app.words_stale() { 150 } else { 1000 };
        if let Some(t) = app.tip_wait() {
            wait = wait.min(t.as_millis() as i64 + 5);
        }
        let events = client.poll(wait)?;
        let quiet = events.is_empty();
        for ev in events {
            for fx in app.event(ev) {
                match fx {
                    Effect::Clipboard(t) => client.set_clipboard(&t),
                    Effect::Paste => {
                        if let Some(t) = client.clipboard() {
                            app.insert_text(&t);
                        }
                    }
                    Effect::Fullscreen(on) => client.set_fullscreen(on),
                    Effect::Quit => {}
                }
            }
        }
        if quiet {
            app.idle();
        }
        app.tick();
        if Instant::now() >= next_autosave {
            next_autosave = Instant::now() + AUTOSAVE;
            if let Err(e) = app.autosave() {
                eprintln!("risc95-write: autosave failed: {e}");
            }
        }
        if app.title() != title {
            title = app.title();
            client.set_title(&title);
        }
        if client.ready() {
            if let Some(d) = app.render() {
                let pm = app.pixmap();
                client.present(pm.data(), pm.width() as i32, pm.height() as i32, d);
            }
        }
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("risc95-write: {e}");
        std::process::exit(1);
    }
}
