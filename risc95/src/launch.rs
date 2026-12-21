use std::{
    fs::OpenOptions,
    os::unix::process::CommandExt,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use smithay::reexports::calloop::{
    timer::{TimeoutAction, Timer},
    LoopHandle,
};
use tracing::{info, warn};

use crate::state::Risc95;

const FEEDBACK_TIMEOUT: Duration = Duration::from_secs(20);
const REAP_INTERVAL: Duration = Duration::from_secs(1);

/// Toolkit and session variables that make apps pick Wayland. There is no XWayland.
pub const SESSION_ENV: &[(&str, &str)] = &[
    ("XDG_SESSION_TYPE", "wayland"),
    ("XDG_CURRENT_DESKTOP", "RISC-95"),
    ("GDK_BACKEND", "wayland"),
    ("QT_QPA_PLATFORM", "wayland"),
    ("MOZ_ENABLE_WAYLAND", "1"),
    ("SDL_VIDEODRIVER", "wayland"),
    ("CLUTTER_BACKEND", "wayland"),
    ("_JAVA_AWT_WM_NONREPARENTING", "1"),
];

/// Makes D-Bus-activated and systemd-user-started apps see the compositor.
/// Runs the two tools detached; a missing tool is logged and skipped.
pub fn export_session_env(wayland_display: &str) {
    std::env::set_var("WAYLAND_DISPLAY", wayland_display);
    let mut names = vec!["WAYLAND_DISPLAY"];
    for (key, value) in SESSION_ENV {
        std::env::set_var(key, value);
        names.push(key);
    }
    let runs: [(&str, Vec<&str>); 2] = [
        ("systemctl", [vec!["--user", "import-environment"], names.clone()].concat()),
        ("dbus-update-activation-environment", [vec!["--systemd"], names.clone()].concat()),
    ];
    for (prog, args) in runs {
        match Command::new(prog).args(&args).stdin(Stdio::null()).status() {
            Ok(s) if s.success() => info!(prog, "session environment exported"),
            Ok(s) => warn!(prog, status = %s, "session environment export failed"),
            Err(err) => warn!(prog, %err, "session environment export failed"),
        }
    }
}

pub struct LaunchRecord {
    pub name: String,
    pub pid: u32,
    pub started: Instant,
}

pub struct Launcher {
    wayland_display: String,
    pub records: Vec<LaunchRecord>,
    children: Vec<Child>,
}

impl Launcher {
    pub fn new(wayland_display: String) -> Self {
        Launcher { wayland_display, records: Vec::new(), children: Vec::new() }
    }

    /// Reaps only the children we launched, so Command::output elsewhere still gets its status.
    pub fn reap(&mut self) {
        self.children.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
    }

    pub fn spawn(&mut self, argv: &[String]) -> Result<u32, String> {
        let (prog, rest) = argv.split_first().ok_or("launch needs a command")?;
        let runtime = std::env::var("XDG_RUNTIME_DIR").map_err(|_| "XDG_RUNTIME_DIR not set")?;
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(format!("{runtime}/risc95-apps.log"))
            .map_err(|e| format!("app log: {e}"))?;
        let log_err = log.try_clone().map_err(|e| e.to_string())?;
        let mut cmd = Command::new(prog);
        cmd.args(rest)
            .env("WAYLAND_DISPLAY", &self.wayland_display)
            .envs(SESSION_ENV.iter().copied())
            .env_remove("DISPLAY")
            .stdin(Stdio::null())
            .stdout(log)
            .stderr(log_err);
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        let child = cmd.spawn().map_err(|e| format!("{prog}: {e}"))?;
        let pid = child.id();
        info!(%prog, pid, "launched");
        self.records.push(LaunchRecord { name: prog.clone(), pid, started: Instant::now() });
        self.children.push(child);
        Ok(pid)
    }

    /// Drops stale records; returns true when any was dropped.
    pub fn expire(&mut self) -> bool {
        let before = self.records.len();
        self.records.retain(|r| r.started.elapsed() < FEEDBACK_TIMEOUT);
        self.records.len() != before
    }

    pub fn toplevel_mapped(&mut self, pid: Option<u32>) {
        match pid {
            Some(pid) => self.records.retain(|r| r.pid != pid),
            None if !self.records.is_empty() => {
                self.records.remove(0);
            }
            None => warn!("toplevel mapped with no launch record"),
        }
    }
}

pub fn init_reaper(handle: &LoopHandle<'static, Risc95>) -> Result<(), String> {
    handle
        .insert_source(Timer::from_duration(REAP_INTERVAL), |_, _, state| {
            state.launcher.reap();
            TimeoutAction::ToDuration(REAP_INTERVAL)
        })
        .map(|_| ())
        .map_err(|e| format!("reaper timer: {e}"))
}
