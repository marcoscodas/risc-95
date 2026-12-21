mod backend;
mod config;
mod ctl;
mod input;
mod launch;
mod preload;
mod render;
mod shell;
mod state;
mod tray;
mod reload;
mod wallpaper;
mod wl_drm;
mod wm;

use std::time::Duration;

use smithay::reexports::{calloop::EventLoop, wayland_server::Display};
use tracing::{error, info};

use crate::state::Risc95;

struct Args {
    backend: Option<String>,
    size: (i32, i32),
    config: Option<String>,
    socket: Option<String>,
}

fn parse_size(text: &str) -> Option<(i32, i32)> {
    let (w, h) = text.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut out = Args { backend: None, size: (1920, 1080), config: None, socket: None };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().cloned().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--backend" => out.backend = Some(value("--backend")?),
            "--size" => {
                let v = value("--size")?;
                out.size = parse_size(&v).ok_or(format!("bad size: {v}"))?;
            }
            "--config" => out.config = Some(value("--config")?),
            "--socket" => out.socket = Some(value("--socket")?),
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(out)
}

fn init_logging() {
    let filter = std::env::var("RISC95_LOG").unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new(filter))
        .with_writer(std::io::stderr)
        .init();
}

/// None means headless. Explicit "drm" must work; the default falls back to headless.
fn open_drm(choice: Option<&str>, size: (i32, i32)) -> Result<Option<backend::drm::Setup>, String> {
    match choice {
        Some("headless") => Ok(None),
        Some("drm") => backend::drm::Setup::open(size).map(Some),
        Some(other) => Err(format!("unknown backend: {other}")),
        None if backend::drm::connector_connected() => match backend::drm::Setup::open(size) {
            Ok(setup) => Ok(Some(setup)),
            Err(err) => {
                tracing::warn!(%err, "drm backend unavailable, using headless");
                Ok(None)
            }
        },
        None => Ok(None),
    }
}

fn run(args: Args) -> Result<(), String> {
    let config = config::Config::load(args.config.as_deref());
    preload::start(config.preload.paths.clone());
    let mut event_loop: EventLoop<'static, Risc95> = EventLoop::try_new().map_err(|e| e.to_string())?;
    let display: Display<Risc95> = Display::new().map_err(|e| e.to_string())?;
    let drm = open_drm(args.backend.as_deref(), args.size)?;
    let size = drm.as_ref().map_or(args.size, backend::drm::Setup::size);
    let mut state = Risc95::new(&mut event_loop, display, config, size, args.socket.as_deref())?;
    state.config_path = args.config.clone();
    tray::init(&mut state, &event_loop.handle())?;
    wallpaper::init(&mut state, &event_loop.handle())?;
    launch::init_reaper(&event_loop.handle())?;
    let kind = if drm.is_some() { "drm" } else { "headless" };
    match drm {
        Some(setup) => setup.install(&mut state, &event_loop.handle())?,
        None => backend::headless::init(&mut state, &event_loop.handle(), size)?,
    }
    ctl::init(args.socket.as_deref(), &event_loop.handle())?;
    // A dry-power run is a test instance: do not touch the real user session environment.
    if std::env::var_os("RISC95_DRY_POWER").is_none() {
        launch::export_session_env(&state.socket_name.to_string_lossy());
    }
    info!(socket = ?state.socket_name, "risc95 running ({kind})");
    event_loop
        .run(Some(Duration::from_millis(16)), &mut state, |state| {
            if let Err(err) = state.display_handle.flush_clients() {
                error!(?err, "flush_clients failed");
            }
        })
        .map_err(|e| e.to_string())?;
    ctl::cleanup(args.socket.as_deref());
    Ok(())
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.first().map(String::as_str) == Some("ctl") {
        std::process::exit(ctl::client(&argv[1..]));
    }
    let args = match parse_args(&argv) {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("risc95: {msg}");
            std::process::exit(2);
        }
    };
    init_logging();
    if let Err(msg) = run(args) {
        error!("{msg}");
        std::process::exit(1);
    }
}
