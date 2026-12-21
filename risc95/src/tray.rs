//! Tray widgets next to the taskbar clock: volume (PulseAudio via pactl), network
//! (NetworkManager via nmcli), the date and time, and the popups they open.
//!
//! State changes arrive from long-running `pactl subscribe` and `nmcli monitor` children whose
//! stdout is a calloop source; the actual reads happen on worker threads and come back
//! through a channel, so the event loop never waits on a child.

use std::{
    io::Read,
    os::unix::process::CommandExt,
    process::{Child, ChildStdout, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use risc95_ui::{
    popup::{self, CalendarModel, NetDevice, NetModel, PopupHit, PopupModel, VolumeModel},
    taskbar::{TaskbarHit, TaskbarLayout},
    tray as tray_ui,
};
use smithay::{
    backend::renderer::{element::{memory::MemoryRenderBuffer, Kind}, gles::GlesRenderer},
    reexports::calloop::{
        channel::{self, Event},
        generic::Generic,
        timer::{TimeoutAction, Timer},
        Interest, LoopHandle, Mode, PostAction,
    },
};
use tracing::{info, warn};

use crate::{
    input::{BTN_LEFT, BTN_MIDDLE},
    render::Elem,
    shell::{buffer_from, memory_element},
    state::Risc95,
};

const SINK: &str = "@DEFAULT_SINK@";
const VOLUME_STEP: i32 = 5;
const RESTART_DELAY: Duration = Duration::from_secs(5);

pub enum Msg {
    Audio { volume: u8, muted: bool },
    Net { connected: bool, devices: Vec<NetDevice> },
}

enum Job {
    Read,
    Pactl(Vec<String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Watch {
    Audio,
    Net,
}

impl Watch {
    fn index(self) -> usize {
        self as usize
    }
    fn command(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Watch::Audio => ("pactl", &["subscribe"]),
            Watch::Net => ("nmcli", &["monitor"]),
        }
    }
    /// Does this output line mean the state we show may have changed?
    fn relevant(self, line: &str) -> bool {
        match self {
            Watch::Audio => line.contains(" sink #") || line.contains(" server"),
            Watch::Net => !line.trim().is_empty(),
        }
    }
}

/// Kills and reaps the child when dropped, so nothing outlives RISC-95.
struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PopupKind {
    Volume,
    Network,
    Calendar,
}

fn kind_of(model: &PopupModel) -> PopupKind {
    match model {
        PopupModel::Volume(_) => PopupKind::Volume,
        PopupModel::Network(_) => PopupKind::Network,
        PopupModel::Calendar(_) => PopupKind::Calendar,
    }
}

pub struct Tray {
    pub volume: u8,
    pub muted: bool,
    pub net_connected: bool,
    pub devices: Vec<NetDevice>,
    pub time_text: String,
    pub date_text: String,
    h24: bool,
    show_date: bool,
    today: (i32, u32, u32),
    audio_jobs: Option<mpsc::Sender<Job>>,
    net_jobs: Option<mpsc::Sender<Job>>,
    children: [Option<ChildGuard>; 2],
    popup: Option<PopupModel>,
    anchor_x: i32,
    slider_drag: bool,
    popup_cache: Option<(PopupModel, MemoryRenderBuffer)>,
}

impl Default for Tray {
    fn default() -> Tray {
        let now = LocalNow::get();
        Tray {
            volume: 0,
            muted: false,
            net_connected: false,
            devices: Vec::new(),
            time_text: now.time_text(true),
            date_text: now.date_text(true),
            h24: true,
            show_date: true,
            today: now.date(),
            audio_jobs: None,
            net_jobs: None,
            children: [None, None],
            popup: None,
            anchor_x: 0,
            slider_drag: false,
            popup_cache: None,
        }
    }
}

struct LocalNow {
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
}

impl LocalNow {
    fn get() -> LocalNow {
        // Safety: localtime_r fills the struct we own; time(NULL) is always valid.
        unsafe {
            let now = libc::time(std::ptr::null_mut());
            let mut tm: libc::tm = std::mem::zeroed();
            libc::localtime_r(&now, &mut tm);
            LocalNow {
                year: tm.tm_year + 1900,
                month: tm.tm_mon as u32 + 1,
                day: tm.tm_mday as u32,
                hour: tm.tm_hour as u32,
                minute: tm.tm_min as u32,
            }
        }
    }
    fn time_text(&self, h24: bool) -> String {
        if h24 {
            return format!("{:02}:{:02}", self.hour, self.minute);
        }
        let hour = if self.hour % 12 == 0 { 12 } else { self.hour % 12 };
        let suffix = if self.hour < 12 { "AM" } else { "PM" };
        format!("{hour}:{:02} {suffix}", self.minute)
    }
    fn date_text(&self, show: bool) -> String {
        if show { tray_ui::date_label(self.year, self.month, self.day) } else { String::new() }
    }
    fn date(&self) -> (i32, u32, u32) {
        (self.year, self.month, self.day)
    }
}

fn until_next_minute() -> Duration {
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    Duration::from_millis(60_000 - ms % 60_000 + 1)
}

impl Tray {
    pub fn set_clock_format(&mut self, h24: bool, show_date: bool) {
        self.h24 = h24;
        self.show_date = show_date;
        self.update_clock();
    }

    fn update_clock(&mut self) {
        let now = LocalNow::get();
        self.time_text = now.time_text(self.h24);
        self.date_text = now.date_text(self.show_date);
        self.today = now.date();
        if let Some(PopupModel::Calendar(c)) = &mut self.popup {
            c.today = Some(self.today);
        }
    }
}

pub fn init(state: &mut Risc95, handle: &LoopHandle<'static, Risc95>) -> Result<(), String> {
    // Safety: tzset only reads the TZ variable and /etc/localtime.
    unsafe { libc::tzset() };
    state.shell.tray.set_clock_format(state.config.clock.h24, state.config.clock.show_date);
    handle
        .insert_source(Timer::from_duration(until_next_minute()), |_, _, state| {
            state.shell.tray.update_clock();
            state.needs_redraw = true;
            TimeoutAction::ToDuration(until_next_minute())
        })
        .map_err(|e| e.to_string())?;

    let (tx, rx) = channel::channel::<Msg>();
    handle
        .insert_source(rx, |event, _, state| {
            if let Event::Msg(msg) = event {
                state.tray_message(msg);
            }
        })
        .map_err(|e| e.to_string())?;
    let tray = &mut state.shell.tray;
    let audio = spawn_worker(tx.clone(), read_audio);
    let net = spawn_worker(tx, read_net);
    let _ = audio.send(Job::Read);
    let _ = net.send(Job::Read);
    tray.audio_jobs = Some(audio);
    tray.net_jobs = Some(net);
    spawn_watch(state, Watch::Audio);
    spawn_watch(state, Watch::Net);
    Ok(())
}

fn spawn_worker(tx: channel::Sender<Msg>, read: fn() -> Option<Msg>) -> mpsc::Sender<Job> {
    let (jobs_tx, jobs_rx) = mpsc::channel::<Job>();
    thread::spawn(move || {
        while let Ok(first) = jobs_rx.recv() {
            let mut batch = vec![first];
            batch.extend(jobs_rx.try_iter());
            let mut want_read = false;
            for job in batch {
                match job {
                    Job::Pactl(args) => run_quiet("pactl", &args),
                    Job::Read => want_read = true,
                }
            }
            if want_read {
                if let Some(msg) = read() {
                    if tx.send(msg).is_err() {
                        return;
                    }
                }
            }
        }
    });
    jobs_tx
}

fn run_quiet(prog: &str, args: &[String]) {
    match Command::new(prog).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        Ok(mut child) => {
            let _ = child.wait();
        }
        Err(err) => warn!(prog, %err, "tray command did not start"),
    }
}

fn spawn_watch(state: &mut Risc95, which: Watch) {
    let (prog, args) = which.command();
    let mut cmd = Command::new(prog);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    // Safety: prctl in the forked child, before exec; no allocation.
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    let started = cmd.spawn().map_err(|e| e.to_string()).and_then(|mut child| match child.stdout.take() {
        Some(out) => Ok((ChildGuard(child), out)),
        None => Err("no stdout".to_string()),
    });
    match started {
        Ok((guard, out)) => watch_stdout(state, which, guard, out),
        Err(err) => {
            warn!(prog, %err, "tray watcher did not start, retrying");
            schedule_restart(state, which);
        }
    }
}

fn watch_stdout(state: &mut Risc95, which: Watch, guard: ChildGuard, out: ChildStdout) {
    // Safety: plain fcntl on a pipe fd we own.
    unsafe {
        let fd = std::os::fd::AsRawFd::as_raw_fd(&out);
        let flags = libc::fcntl(fd, libc::F_GETFL);
        libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
    }
    info!(pid = guard.0.id(), prog = which.command().0, "tray watcher started");
    let file = std::fs::File::from(std::os::fd::OwnedFd::from(out));
    state.shell.tray.children[which.index()] = Some(guard);
    let mut pending: Vec<u8> = Vec::new();
    let inserted = state.loop_handle.insert_source(Generic::new(file, Interest::READ, Mode::Level), move |_, out, state| {
        let mut reader: &std::fs::File = out;
        let mut chunk = [0u8; 1024];
        loop {
            match Read::read(&mut reader, &mut chunk) {
                Ok(0) => return Ok(watcher_died(state, which)),
                Ok(n) => pending.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    warn!(%e, "tray watcher read failed");
                    return Ok(watcher_died(state, which));
                }
            }
        }
        let mut changed = false;
        while let Some(end) = pending.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = pending.drain(..=end).collect();
            changed |= which.relevant(&String::from_utf8_lossy(&line));
        }
        if changed {
            state.shell.tray.request_read(which);
        }
        Ok(PostAction::Continue)
    });
    if let Err(err) = inserted {
        warn!(%err, "tray watcher source not registered");
        state.shell.tray.children[which.index()] = None;
        schedule_restart(state, which);
    }
}

fn watcher_died(state: &mut Risc95, which: Watch) -> PostAction {
    warn!(prog = which.command().0, "tray watcher exited, restarting");
    state.shell.tray.children[which.index()] = None;
    schedule_restart(state, which);
    PostAction::Remove
}

fn schedule_restart(state: &mut Risc95, which: Watch) {
    let timer = Timer::from_duration(RESTART_DELAY);
    let result = state.loop_handle.insert_source(timer, move |_, _, state| {
        spawn_watch(state, which);
        // Things may have changed while nothing was listening.
        state.shell.tray.request_read(which);
        TimeoutAction::Drop
    });
    if let Err(err) = result {
        warn!(%err, "tray restart timer not registered");
    }
}

fn command_output(prog: &str, args: &[&str]) -> Option<String> {
    let mut child = Command::new(prog).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut text = String::new();
    child.stdout.take()?.read_to_string(&mut text).ok()?;
    let _ = child.wait();
    (!text.is_empty()).then_some(text)
}

fn read_audio() -> Option<Msg> {
    let volume = parse_volume(&command_output("pactl", &["get-sink-volume", SINK])?)?;
    let muted = parse_mute(&command_output("pactl", &["get-sink-mute", SINK])?);
    Some(Msg::Audio { volume, muted })
}

/// First percentage in "Volume: front-left: 42000 /  64% / -11.9 dB, ...".
pub fn parse_volume(text: &str) -> Option<u8> {
    let token = text.split_whitespace().find(|t| t.ends_with('%'))?;
    let value: u32 = token.trim_end_matches('%').parse().ok()?;
    Some(value.min(150) as u8)
}

pub fn parse_mute(text: &str) -> bool {
    text.lines().any(|l| l.trim().starts_with("Mute:") && l.contains("yes"))
}

/// Splits a line of `nmcli -t` output on unescaped colons.
pub fn split_terse(line: &str) -> Vec<String> {
    let mut fields = vec![String::new()];
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(next) = chars.next() {
                    fields.last_mut().map(|f| f.push(next));
                }
            }
            ':' => fields.push(String::new()),
            c => fields.last_mut().map(|f| f.push(c)).unwrap_or(()),
        }
    }
    fields
}

pub fn parse_devices(text: &str) -> Vec<NetDevice> {
    text.lines()
        .map(split_terse)
        .filter(|f| f.len() >= 4)
        .filter(|f| !matches!(f[1].as_str(), "loopback" | "wifi-p2p" | "bridge" | "tun" | "dummy"))
        .map(|f| NetDevice { name: f[0].clone(), kind: f[1].clone(), state: f[2].clone(), connection: f[3].clone(), ip: String::new() })
        .collect()
}

fn read_net() -> Option<Msg> {
    let list = command_output("nmcli", &["-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "device"])?;
    let mut devices = parse_devices(&list);
    for d in devices.iter_mut().filter(|d| d.state.starts_with("connected")) {
        let shown = command_output("nmcli", &["-t", "-f", "IP4.ADDRESS", "device", "show", &d.name]);
        d.ip = shown.as_deref().and_then(parse_ip).unwrap_or_default();
    }
    let general = command_output("nmcli", &["-t", "-f", "STATE,CONNECTIVITY", "general"])?;
    let connected = general.lines().next().is_some_and(|l| l.starts_with("connected"));
    Some(Msg::Net { connected, devices })
}

pub fn parse_ip(text: &str) -> Option<String> {
    let line = text.lines().find(|l| l.starts_with("IP4.ADDRESS"))?;
    let (_, value) = line.split_once(':')?;
    Some(value.trim().to_string())
}

impl Tray {
    fn request_read(&self, which: Watch) {
        let jobs = if which == Watch::Audio { &self.audio_jobs } else { &self.net_jobs };
        if let Some(jobs) = jobs {
            let _ = jobs.send(Job::Read);
        }
    }

    fn pactl(&self, args: &[&str]) {
        if let Some(jobs) = &self.audio_jobs {
            let _ = jobs.send(Job::Pactl(args.iter().map(|s| s.to_string()).collect()));
        }
    }

    /// Closes the popup and forgets its picture, which was drawn for the old screen.
    pub fn drop_popup(&mut self) {
        self.slider_drag = false;
        self.popup = None;
        self.popup_cache = None;
    }

    fn sync_volume_popup(&mut self) {
        if let Some(PopupModel::Volume(m)) = &mut self.popup {
            *m = VolumeModel { level: self.volume.min(100), muted: self.muted };
        }
    }

    fn set_volume(&mut self, level: u8) {
        let level = level.min(100);
        if level == self.volume {
            return;
        }
        self.volume = level;
        self.pactl(&["set-sink-volume", SINK, &format!("{level}%")]);
        self.sync_volume_popup();
    }

    fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        self.pactl(&["set-sink-mute", SINK, "toggle"]);
        self.sync_volume_popup();
    }
}

impl Risc95 {
    fn tray_message(&mut self, msg: Msg) {
        let tray = &mut self.shell.tray;
        match msg {
            // A read can be stale while the slider is being dragged.
            Msg::Audio { volume, muted } if !tray.slider_drag => {
                tray.volume = volume;
                tray.muted = muted;
                tray.sync_volume_popup();
            }
            Msg::Audio { .. } => {}
            Msg::Net { connected, devices } => {
                tray.net_connected = connected;
                tray.devices = devices;
                if let Some(PopupModel::Network(m)) = &mut tray.popup {
                    m.devices = tray.devices.clone();
                }
            }
        }
        self.needs_redraw = true;
    }

    fn popup_origin(&self, model: &PopupModel) -> (i32, i32) {
        popup::place(self.shell.tray.anchor_x, model.size(self.scale()), self.output_size)
    }

    pub fn close_popup(&mut self) {
        let tray = &mut self.shell.tray;
        tray.slider_drag = false;
        if tray.popup.take().is_some() {
            self.needs_redraw = true;
        }
    }

    fn open_popup(&mut self, kind: PopupKind, anchor_x: i32) {
        if self.menu_open {
            self.set_menu(false);
        }
        let tray = &mut self.shell.tray;
        tray.anchor_x = anchor_x;
        tray.popup = Some(match kind {
            PopupKind::Volume => PopupModel::Volume(VolumeModel { level: tray.volume.min(100), muted: tray.muted }),
            PopupKind::Network => {
                tray.request_read(Watch::Net);
                PopupModel::Network(NetModel { devices: tray.devices.clone() })
            }
            PopupKind::Calendar => {
                let (year, month, _) = tray.today;
                PopupModel::Calendar(CalendarModel { year, month, today: Some(tray.today) })
            }
        });
        self.needs_redraw = true;
    }

    pub fn popup_open(&self) -> bool {
        self.shell.tray.popup.is_some()
    }

    fn tray_target(&self, x: i32, y: i32) -> Option<(PopupKind, i32, TaskbarHit)> {
        let layout = TaskbarLayout::compute(&self.taskbar_model(), self.output_size.0, self.scale());
        let hit = layout.hit_test(x, y - self.taskbar_top());
        let (kind, rect) = match hit {
            TaskbarHit::Network => (PopupKind::Network, layout.network),
            TaskbarHit::Volume => (PopupKind::Volume, layout.volume),
            TaskbarHit::Date => (PopupKind::Calendar, layout.date),
            TaskbarHit::Clock => (PopupKind::Calendar, layout.clock),
            _ => return None,
        };
        Some((kind, rect.x + rect.w / 2, hit))
    }

    /// Handles a press for the tray and its popups. Returns true when the press was used.
    pub fn tray_press(&mut self, button: u32, x: i32, y: i32) -> bool {
        let left = button == BTN_LEFT;
        let mut closed = None;
        if let Some(model) = self.shell.tray.popup.clone() {
            let (px, py) = self.popup_origin(&model);
            match model.hit_test(x - px, y - py, self.scale()) {
                PopupHit::Outside => {
                    closed = Some(kind_of(&model));
                    self.close_popup();
                    if y < self.taskbar_top() {
                        return true;
                    }
                }
                hit => {
                    if left {
                        self.popup_click(hit);
                    }
                    return true;
                }
            }
        }
        if y < self.taskbar_top() {
            return false;
        }
        let Some((kind, anchor, hit)) = self.tray_target(x, y) else { return false };
        if closed == Some(kind) {
            return true;
        }
        if hit == TaskbarHit::Volume && button == BTN_MIDDLE {
            self.shell.tray.toggle_mute();
        } else if left {
            self.open_popup(kind, anchor);
        }
        self.needs_redraw = true;
        true
    }

    fn popup_click(&mut self, hit: PopupHit) {
        match hit {
            PopupHit::Slider(level) => {
                self.shell.tray.slider_drag = true;
                self.shell.tray.set_volume(level);
            }
            PopupHit::Mute => self.shell.tray.toggle_mute(),
            PopupHit::Mixer => self.launch_from_tray("pavucontrol"),
            PopupHit::Settings => self.launch_from_tray("nm-connection-editor"),
            PopupHit::PrevMonth => self.shift_calendar(-1),
            PopupHit::NextMonth => self.shift_calendar(1),
            PopupHit::Inside | PopupHit::Outside => {}
        }
        self.needs_redraw = true;
    }

    fn launch_from_tray(&mut self, prog: &str) {
        self.close_popup();
        if let Err(err) = self.launcher.spawn(&[prog.to_string()]) {
            warn!(%err, prog, "tray launch failed");
        }
    }

    fn shift_calendar(&mut self, delta: i32) {
        if let Some(PopupModel::Calendar(c)) = &mut self.shell.tray.popup {
            (c.year, c.month) = tray_ui::shift_month(c.year, c.month, delta);
        }
    }

    pub fn tray_release(&mut self) {
        self.shell.tray.slider_drag = false;
    }

    pub fn tray_motion(&mut self, y: i32) {
        if !self.shell.tray.slider_drag {
            return;
        }
        let Some(model) = self.shell.tray.popup.clone() else { return };
        let (_, py) = self.popup_origin(&model);
        let level = VolumeModel::level_at(y - py, self.scale());
        self.shell.tray.set_volume(level);
        self.needs_redraw = true;
    }

    /// Escape closes an open popup. Returns true when the key was used.
    pub fn tray_key(&mut self, evdev: u32, pressed: bool) -> bool {
        const ESCAPE: u32 = 1;
        if evdev != ESCAPE || !self.popup_open() {
            return false;
        }
        if pressed {
            self.close_popup();
        }
        true
    }

    /// Wheel over the volume icon changes the volume. Returns true when used.
    pub fn tray_axis(&mut self, dy: f64, v120_y: i32) -> bool {
        let (x, y) = (self.pointer_location.0 as i32, self.pointer_location.1 as i32);
        if y < self.taskbar_top() || !matches!(self.tray_target(x, y), Some((PopupKind::Volume, ..))) {
            return false;
        }
        let steps = (v120_y.abs() / 120).max(1);
        let delta = if dy > 0.0 || v120_y > 0 { -VOLUME_STEP } else { VOLUME_STEP } * steps;
        let tray = &mut self.shell.tray;
        tray.set_volume((tray.volume as i32 + delta).clamp(0, 100) as u8);
        self.needs_redraw = true;
        true
    }

    pub fn popup_element(&mut self, renderer: &mut GlesRenderer) -> Option<Elem> {
        let model = self.shell.tray.popup.clone()?;
        let stale = self.shell.tray.popup_cache.as_ref().is_none_or(|(m, _)| *m != model);
        if stale {
            let buf = buffer_from(&model.render(self.scale()));
            self.shell.tray.popup_cache = Some((model.clone(), buf));
        }
        let (_, buf) = self.shell.tray.popup_cache.as_ref()?;
        let (x, y) = self.popup_origin(&model);
        memory_element(renderer, buf, x, y, Kind::Unspecified)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_and_mute() {
        let v = "Volume: front-left: 42000 /  64% / -11.90 dB,   front-right: 42000 /  64% / -11.90 dB\n        balance 0.00";
        assert_eq!(parse_volume(v), Some(64));
        assert!(parse_mute("Mute: yes"));
        assert!(!parse_mute("Mute: no"));
    }

    #[test]
    fn terse_fields_and_devices() {
        assert_eq!(split_terse("end0:ethernet:connected:Wired\\: 1"), vec!["end0", "ethernet", "connected", "Wired: 1"]);
        let d = parse_devices("end0:ethernet:connected:Wired connection 1\nlo:loopback:unmanaged:\n");
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].connection, "Wired connection 1");
        assert_eq!(parse_ip("IP4.ADDRESS[1]:192.168.1.20/24\n").as_deref(), Some("192.168.1.20/24"));
    }
}
