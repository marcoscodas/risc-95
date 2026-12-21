mod config;
mod route;

use std::io;
use std::os::unix::process::CommandExt;
use std::process::{self, Command};

fn main() {
    let cfg = config::load_default();
    let url = std::env::args().nth(1).filter(|arg| route::host_of(arg).is_some());
    let command = match &url {
        Some(url) => route::browser_for(url, &cfg),
        None => cfg.default_browser.as_slice(),
    };
    let err = exec(command, url.as_deref());
    eprintln!("webroute: cannot start {:?}: {err}", command.first());
    process::exit(1);
}

// Replaces this process with the browser. Returns only on failure.
fn exec(command: &[String], url: Option<&str>) -> io::Error {
    let Some((program, args)) = command.split_first() else {
        return io::Error::new(io::ErrorKind::InvalidInput, "empty browser command");
    };
    let mut cmd = Command::new(program);
    cmd.args(args);
    if let Some(url) = url {
        cmd.arg(url);
    }
    cmd.exec()
}
