//! Tray popups: volume, network and calendar. Classic raised boxes that open above the
//! taskbar. One layout per popup is used for both drawing and hit-testing.

use crate::text;
use crate::theme::*;
use crate::tray::{self, MONTHS, WEEKDAYS_SHORT};
use crate::widgets::*;
use tiny_skia::Pixmap;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct VolumeModel {
    pub level: u8,
    pub muted: bool,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct NetDevice {
    pub name: String,
    pub kind: String,
    pub state: String,
    pub connection: String,
    pub ip: String,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct NetModel {
    pub devices: Vec<NetDevice>,
}

/// The month shown, and today's date when it is known.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CalendarModel {
    pub year: i32,
    pub month: u32,
    pub today: Option<(i32, u32, u32)>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum PopupModel {
    Volume(VolumeModel),
    Network(NetModel),
    Calendar(CalendarModel),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PopupHit {
    Outside,
    Inside,
    Slider(u8),
    Mute,
    Mixer,
    Settings,
    PrevMonth,
    NextMonth,
}

// Sizes at the base scale.
const PAD: i32 = 8;
const BTN_H: i32 = 22;
const VOL_W: i32 = 76;
const VOL_H: i32 = 146 + BTN_H + PAD;
const NET_LINE: i32 = 16;
const SETTINGS_TEXT: &str = "Network settings...";

struct VolumeLayout {
    w: i32,
    h: i32,
    label: Rect,
    track: Rect,
    slider: Rect,
    mute: Rect,
    mixer: Rect,
}

fn volume_layout(s: Scale) -> VolumeLayout {
    let (w, pad) = (s.px(VOL_W), s.px(PAD));
    let row = |y: i32, h: i32| Rect::new(pad, s.px(y), w - 2 * pad, s.px(h));
    let groove = s.px(3);
    VolumeLayout {
        w,
        h: s.px(VOL_H),
        label: Rect::new(0, s.px(6), w, s.px(18)),
        track: Rect::new(w / 2 - groove, s.px(32), 2 * groove, s.px(80)),
        slider: row(26, 92),
        mute: row(124, 18),
        mixer: row(146, BTN_H),
    }
}

struct CalendarLayout {
    w: i32,
    h: i32,
    prev: Rect,
    next: Rect,
    title: Rect,
    /// Top-left day cell; the others follow in steps of its size.
    first: Rect,
}

fn calendar_layout(s: Scale) -> CalendarLayout {
    let (pad, cell_w, cell_h, btn_w, btn_h) = (s.px(PAD), s.px(26), s.px(20), s.px(24), s.px(BTN_H));
    let w = 7 * cell_w + 2 * pad;
    let prev = Rect::new(pad, pad, btn_w, btn_h);
    let next = Rect::new(w - pad - btn_w, pad, btn_w, btn_h);
    let title = Rect::new(prev.right(), pad, next.x - prev.right(), btn_h);
    let first = Rect::new(pad, prev.bottom() + s.px(4) + cell_h + 2, cell_w, cell_h);
    CalendarLayout { w, h: first.y + 6 * cell_h + pad, prev, next, title, first }
}

fn net_lines(d: &NetDevice) -> [String; 3] {
    let kind = if d.kind.is_empty() { String::new() } else { format!(" ({})", d.kind) };
    let conn = if d.connection.is_empty() { String::new() } else { format!(", {}", d.connection) };
    let ip = if d.ip.is_empty() { "none".to_string() } else { d.ip.clone() };
    [format!("{}{}", d.name, kind), format!("{}{}", d.state, conn), format!("IPv4: {ip}")]
}

fn net_width(m: &NetModel, s: Scale) -> i32 {
    let widest = m.devices.iter().flat_map(net_lines).map(|l| text::measure(&l, s.font())).max().unwrap_or(0);
    let button = text::measure(SETTINGS_TEXT, s.font()) + s.px(24);
    (widest + s.px(2 * PAD + 8)).max(button + s.px(2 * PAD)).max(s.px(200))
}

/// Height of one device's three lines and the space after them.
fn net_block(s: Scale) -> i32 {
    3 * s.px(NET_LINE) + s.px(8)
}

fn net_list_height(m: &NetModel, s: Scale) -> i32 {
    if m.devices.is_empty() { s.px(NET_LINE + 8) } else { net_block(s) * m.devices.len() as i32 }
}

fn net_button(m: &NetModel, s: Scale) -> Rect {
    let pad = s.px(PAD);
    Rect::new(pad, 2 * pad + net_list_height(m, s), net_width(m, s) - 2 * pad, s.px(BTN_H))
}

impl VolumeModel {
    /// Level for a pointer y (popup coordinates), clamped to the track.
    pub fn level_at(y: i32, s: Scale) -> u8 {
        let track = volume_layout(s).track;
        let from_bottom = (track.bottom() - y).clamp(0, track.h);
        ((from_bottom * 100 + track.h / 2) / track.h) as u8
    }
}

impl PopupModel {
    pub fn size(&self, s: Scale) -> (i32, i32) {
        match self {
            PopupModel::Volume(_) => {
                let l = volume_layout(s);
                (l.w, l.h)
            }
            PopupModel::Network(m) => (net_width(m, s), net_button(m, s).bottom() + s.px(PAD)),
            PopupModel::Calendar(_) => {
                let l = calendar_layout(s);
                (l.w, l.h)
            }
        }
    }

    /// Popup-local coordinates. Outside means outside the box.
    pub fn hit_test(&self, x: i32, y: i32, s: Scale) -> PopupHit {
        let (w, h) = self.size(s);
        if !Rect::new(0, 0, w, h).contains(x, y) {
            return PopupHit::Outside;
        }
        let (vol, cal) = (volume_layout(s), calendar_layout(s));
        match self {
            PopupModel::Volume(_) if vol.slider.contains(x, y) => PopupHit::Slider(VolumeModel::level_at(y, s)),
            PopupModel::Volume(_) if vol.mute.contains(x, y) => PopupHit::Mute,
            PopupModel::Volume(_) if vol.mixer.contains(x, y) => PopupHit::Mixer,
            PopupModel::Network(m) if net_button(m, s).contains(x, y) => PopupHit::Settings,
            PopupModel::Calendar(_) if cal.prev.contains(x, y) => PopupHit::PrevMonth,
            PopupModel::Calendar(_) if cal.next.contains(x, y) => PopupHit::NextMonth,
            _ => PopupHit::Inside,
        }
    }

    pub fn render(&self, s: Scale) -> Pixmap {
        let (w, h) = self.size(s);
        let mut pm = new_pixmap(w, h);
        button(&mut pm, Rect::new(0, 0, w, h), false);
        match self {
            PopupModel::Volume(m) => draw_volume(&mut pm, m, s),
            PopupModel::Network(m) => draw_network(&mut pm, m, s),
            PopupModel::Calendar(m) => draw_calendar(&mut pm, m, s),
        }
        pm
    }
}

/// Top-left of a popup of the given size: centred on anchor_x, sitting on the taskbar,
/// kept inside the screen.
pub fn place(anchor_x: i32, size: (i32, i32), screen: (i32, i32)) -> (i32, i32) {
    let x = (anchor_x - size.0 / 2).clamp(0, (screen.0 - size.0).max(0));
    (x, screen.1 - taskbar_height(screen.1) - size.1)
}

fn centered(pm: &mut Pixmap, r: Rect, label: &str, bold: bool, color: Rgb, s: Scale) {
    let size = s.font();
    let tw = if bold { text::measure_bold(label, size) } else { text::measure(label, size) };
    let x = r.x + (r.w - tw) / 2;
    let y = r.y + (r.h - text::line_height(size)) / 2;
    if bold {
        text::draw_bold(pm, x, y, label, size, color);
    } else {
        text::draw(pm, x, y, label, size, color);
    }
}

fn push_button(pm: &mut Pixmap, r: Rect, label: &str, s: Scale) {
    button(pm, r, false);
    centered(pm, r, label, false, TEXT, s);
}

fn tick(pm: &mut Pixmap) {
    for (x, y) in [(3, 5), (4, 6), (5, 7), (6, 6), (7, 5), (8, 4), (9, 3)] {
        put_px(pm, x, y, TEXT);
        put_px(pm, x, y + 1, TEXT);
    }
}

fn checkbox(pm: &mut Pixmap, row: Rect, label: &str, on: bool, s: Scale) {
    let size = s.px(13);
    let b = Rect::new(row.x, row.y + (row.h - size) / 2, size, size);
    sunken_field(pm, b, FIELD);
    if on {
        draw_scaled(pm, (b.x, b.y), (13, 13), s, tick);
    }
    let ty = row.y + (row.h - text::line_height(s.font())) / 2;
    text::draw(pm, b.right() + s.px(6), ty, label, s.font(), TEXT);
}

fn draw_volume(pm: &mut Pixmap, m: &VolumeModel, s: Scale) {
    let l = volume_layout(s);
    let label = if m.muted { "Muted".to_string() } else { format!("{}%", m.level) };
    centered(pm, l.label, &label, true, TEXT, s);
    sunken_field(pm, l.track, DARKEST);
    let y = l.track.bottom() - (m.level as i32 * l.track.h + 50) / 100;
    let (half_w, half_h, line) = (s.px(11), s.px(5), s.px(6));
    let cx = l.w / 2;
    button(pm, Rect::new(cx - half_w, y - half_h, 2 * half_w, 2 * half_h), false);
    hline(pm, cx - line, y, 2 * line, DARKEST);
    checkbox(pm, l.mute, "Mute", m.muted, s);
    push_button(pm, l.mixer, "Mixer...", s);
}

fn draw_network(pm: &mut Pixmap, m: &NetModel, s: Scale) {
    let (pad, x, line) = (s.px(PAD), s.px(PAD + 4), s.px(NET_LINE));
    if m.devices.is_empty() {
        text::draw(pm, x, x, "No network devices", s.font(), TEXT_DIM);
    }
    for (i, d) in m.devices.iter().enumerate() {
        let top = pad + i as i32 * net_block(s);
        if i > 0 {
            separator_h(pm, pad, top - s.px(3), net_width(m, s) - 2 * pad);
        }
        let lines = net_lines(d);
        text::draw_bold(pm, x, top, &lines[0], s.font(), TEXT);
        text::draw(pm, x, top + line, &lines[1], s.font(), TEXT);
        text::draw(pm, x, top + 2 * line, &lines[2], s.font(), TEXT);
    }
    push_button(pm, net_button(m, s), SETTINGS_TEXT, s);
}

fn draw_calendar(pm: &mut Pixmap, m: &CalendarModel, s: Scale) {
    let l = calendar_layout(s);
    push_button(pm, l.prev, "<", s);
    push_button(pm, l.next, ">", s);
    let title = format!("{} {}", MONTHS[m.month as usize - 1], m.year);
    centered(pm, l.title, &title, true, TEXT, s);
    let head = l.first.translate(0, -l.first.h - 2);
    for (i, d) in WEEKDAYS_SHORT.iter().enumerate() {
        centered(pm, head.translate(i as i32 * head.w, 0), &d[..2], false, TEXT_DIM, s);
    }
    hline(pm, head.x, head.bottom(), 7 * head.w, SHADOW);
    let first = tray::weekday(m.year, m.month, 1) as i32;
    for day in 1..=tray::days_in_month(m.year, m.month) {
        let slot = first + day as i32 - 1;
        let r = l.first.translate((slot % 7) * l.first.w, (slot / 7) * l.first.h);
        let is_today = m.today == Some((m.year, m.month, day));
        if is_today {
            fill_rect(pm, r.inset(1), SELECT);
        }
        centered(pm, r, &day.to_string(), is_today, if is_today { SELECT_TEXT } else { TEXT }, s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCALES: [Scale; 3] = [Scale::ONE, Scale::for_screen(1080), Scale::for_screen(1440)];

    #[test]
    fn slider_levels_follow_the_track() {
        for s in SCALES {
            let track = volume_layout(s).track;
            assert_eq!(VolumeModel::level_at(track.bottom(), s), 0);
            assert_eq!(VolumeModel::level_at(track.y, s), 100);
            assert_eq!(VolumeModel::level_at(track.y + track.h / 2, s), 50);
            assert_eq!(VolumeModel::level_at(-20, s), 100);
        }
    }

    #[test]
    fn volume_hits_match_layout() {
        let v = PopupModel::Volume(VolumeModel { level: 40, muted: false });
        for s in SCALES {
            let l = volume_layout(s);
            assert_eq!(v.hit_test(l.w / 2, l.track.y + l.track.h / 2, s), PopupHit::Slider(50));
            assert_eq!(v.hit_test(20, l.mute.y + 4, s), PopupHit::Mute);
            assert_eq!(v.hit_test(20, l.mixer.y + 4, s), PopupHit::Mixer);
            assert_eq!(v.hit_test(-1, 5, s), PopupHit::Outside);
            assert_eq!(v.hit_test(5, 5, s), PopupHit::Inside);
        }
    }

    #[test]
    fn network_and_calendar_hits() {
        let net = NetModel { devices: vec![NetDevice { name: "end0".into(), ..Default::default() }] };
        let c = PopupModel::Calendar(CalendarModel { year: 2026, month: 12, today: Some((2026, 12, 20)) });
        for s in SCALES {
            let b = net_button(&net, s);
            assert_eq!(PopupModel::Network(net.clone()).hit_test(b.x + 3, b.y + 3, s), PopupHit::Settings);
            let l = calendar_layout(s);
            assert_eq!(c.hit_test(l.prev.x + 2, l.prev.y + 2, s), PopupHit::PrevMonth);
            assert_eq!(c.hit_test(l.next.x + 2, l.next.y + 2, s), PopupHit::NextMonth);
            assert_eq!(c.hit_test(l.w + 1, 3, s), PopupHit::Outside);
        }
    }

    #[test]
    fn placement_stays_on_screen() {
        assert_eq!(place(10, (100, 50), (800, 600)), (0, 600 - TASKBAR_HEIGHT - 50));
        assert_eq!(place(790, (100, 50), (800, 600)).0, 700);
    }
}
