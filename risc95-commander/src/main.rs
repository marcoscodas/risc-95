//! risc95-commander: a two-panel file browser for the RISC-95 desktop.

use risc95_client::{Client, Damage};
use risc95_commander::app::{App, Effect};
use risc95_ui::theme::{set_app_scale, Scale};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

/// Starts a program for a file; it outlives this window.
fn launch(program: &str, args: &[&str], file: &PathBuf) -> std::io::Result<Child> {
    Command::new(program).args(args).arg(file).stdin(Stdio::null()).spawn()
}

fn start_dirs() -> (PathBuf, PathBuf) {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/".into()));
    let left = std::env::args_os().nth(1).and_then(|a| PathBuf::from(a).canonicalize().ok());
    (left.unwrap_or_else(|| home.clone()), home)
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    set_app_scale(Scale::for_screen(risc95_client::screen_height().unwrap_or(0)));
    let (left, right) = start_dirs();
    let mut app = App::new(&left, &right);
    let mut client = Client::connect("RISC-95 File Commander", "risc95-commander", app.size().0, app.size().1, false)?;
    let mut children: Vec<Child> = Vec::new();
    let mut title = String::new();
    while !app.quit {
        let wait = if !client.ready() { 30 } else if app.busy() { 100 } else { 1000 };
        for ev in client.poll(wait)? {
            let started = match app.event(ev) {
                Some(Effect::Open(f)) => launch("gio", &["open"], &f),
                Some(Effect::Edit(f)) => launch("risc95-write", &[], &f),
                None => continue,
            };
            match started {
                Ok(c) => children.push(c),
                Err(e) => app.status = format!("Could not open it: {e}"),
            }
        }
        children.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
        app.tick();
        if app.title() != title {
            title = app.title();
            client.set_title(&title);
        }
        if app.dirty && client.ready() {
            app.dirty = false;
            let ((w, h), pm) = (app.size(), app.render());
            client.present(pm.data(), w, h, Damage { x: 0, y: 0, w, h });
        }
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("risc95-commander: {e}");
        std::process::exit(1);
    }
}