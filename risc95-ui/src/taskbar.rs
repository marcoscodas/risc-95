//! The taskbar: start button, task buttons, tray and clock.

use crate::logo::logo;
use crate::text;
use crate::theme::*;
use crate::tray::{draw_network_icon, draw_volume_icon};
use crate::widgets::*;
use tiny_skia::Pixmap;

const BTN_Y: i32 = 3;
const BTN_MAX_W: i32 = 160;
const BTN_MIN_W: i32 = 40;
const GAP: i32 = 2;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TaskButton {
    pub id: u64,
    pub title: String,
    pub active: bool,
    pub minimized: bool,
    pub starting: bool,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct TaskbarModel {
    pub start_pressed: bool,
    pub buttons: Vec<TaskButton>,
    pub clock_text: String,
    pub date_text: String,
    pub net_connected: bool,
    pub volume: u8,
    pub muted: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TaskbarHit {
    Start,
    Button(u64),
    Network,
    Volume,
    Date,
    Clock,
    Background,
}

pub struct TaskbarLayout {
    pub width: i32,
    pub start: Rect,
    pub separator_x: i32,
    pub buttons: Vec<(u64, Rect)>,
    pub field: Rect,
    pub network: Rect,
    pub volume: Rect,
    pub date: Rect,
    pub clock: Rect,
}

const TRAY_ICON_W: i32 = 22;
/// Where the Start button's text begins, after its mark.
const START_TEXT_X: i32 = 26;

impl TaskbarLayout {
    pub fn compute(model: &TaskbarModel, width: i32, s: Scale) -> TaskbarLayout {
        let btn_y = s.px(BTN_Y);
        let btn_h = s.px(TASKBAR_HEIGHT) - 2 * btn_y;
        let (gap, icon_w, edge) = (s.px(GAP), s.px(TRAY_ICON_W), s.px(3));
        let start_w = s.px(START_TEXT_X) + text::measure_bold("Start", s.font()) + s.px(8);
        let start = Rect::new(edge, btn_y, start_w, btn_h);
        let separator_x = start.right() + s.px(4);

        let date_w = if model.date_text.is_empty() { 0 } else { text::measure(&model.date_text, s.font()) + s.px(12) };
        let clock_w = text::measure(&model.clock_text, s.font()) + s.px(12);
        let field_w = 4 + 2 * icon_w + date_w + clock_w;
        let field = Rect::new(width - edge - field_w, btn_y + 1, field_w, btn_h - 2);
        let (y, h) = (field.y + 2, field.h - 4);
        let network = Rect::new(field.x + 2, y, icon_w, h);
        let volume = Rect::new(network.right(), y, icon_w, h);
        let date = Rect::new(volume.right(), y, date_w, h);
        let clock = Rect::new(date.right(), y, clock_w, h);

        let first = separator_x + 2 + s.px(4);
        let end = field.x - s.px(6);
        let n = model.buttons.len() as i32;
        let mut buttons = Vec::new();
        if n > 0 {
            let bw = ((end - first - (n - 1) * gap) / n).clamp(s.px(BTN_MIN_W), s.px(BTN_MAX_W));
            let mut bx = first;
            for b in &model.buttons {
                if bx + bw > end {
                    break;
                }
                buttons.push((b.id, Rect::new(bx, btn_y, bw, btn_h)));
                bx += bw + gap;
            }
        }
        TaskbarLayout { width, start, separator_x, buttons, field, network, volume, date, clock }
    }

    pub fn hit_test(&self, x: i32, y: i32) -> TaskbarHit {
        if self.start.contains(x, y) {
            return TaskbarHit::Start;
        }
        if let Some((id, _)) = self.buttons.iter().find(|(_, r)| r.contains(x, y)) {
            return TaskbarHit::Button(*id);
        }
        let tray = [
            (self.network, TaskbarHit::Network),
            (self.volume, TaskbarHit::Volume),
            (self.date, TaskbarHit::Date),
            (self.clock, TaskbarHit::Clock),
        ];
        tray.into_iter().find(|(r, _)| r.contains(x, y)).map_or(TaskbarHit::Background, |(_, hit)| hit)
    }
}

pub fn render(model: &TaskbarModel, width: i32, s: Scale) -> Pixmap {
    let l = TaskbarLayout::compute(model, width, s);
    let height = s.px(TASKBAR_HEIGHT);
    let mut pm = new_pixmap(width, height);
    fill_rect(&mut pm, Rect::new(0, 0, width, height), FACE);
    hline(&mut pm, 0, 0, width, LIGHT);
    hline(&mut pm, 0, 1, width, HILITE);

    draw_start(&mut pm, l.start, model.start_pressed, s);
    separator_v(&mut pm, l.separator_x, l.start.y + 1, l.start.h - 2);
    for (b, (_, r)) in model.buttons.iter().zip(&l.buttons) {
        draw_task_button(&mut pm, *r, b, s);
    }

    sunken_field(&mut pm, l.field, FACE);
    let ty = l.clock.y + (l.clock.h - text::line_height(s.font())) / 2;
    let icon = s.px(ICON_SIZE);
    let at = |r: Rect| (r.x + (r.w - icon) / 2, r.y + (r.h - icon) / 2);
    let base = (ICON_SIZE, ICON_SIZE);
    draw_scaled(&mut pm, at(l.network), base, s, |p| draw_network_icon(p, 0, 0, model.net_connected));
    draw_scaled(&mut pm, at(l.volume), base, s, |p| draw_volume_icon(p, 0, 0, model.volume, model.muted));
    text::draw(&mut pm, l.date.x + s.px(6), ty, &model.date_text, s.font(), TEXT);
    text::draw(&mut pm, l.clock.x + s.px(6), ty, &model.clock_text, s.font(), TEXT);
    pm
}

fn draw_start(pm: &mut Pixmap, r: Rect, pressed: bool, s: Scale) {
    button(pm, r, pressed);
    let down = i32::from(pressed);
    let size = s.px(ICON_SIZE);
    if let Some(mark) = logo(size) {
        blit(pm, r.x + s.px(5) + down, r.y + (r.h - size) / 2 + down, &mark);
    }
    let ty = r.y + (r.h - text::line_height(s.font())) / 2 + down;
    text::draw_bold(pm, r.x + s.px(START_TEXT_X) + down, ty, "Start", s.font(), TEXT);
}

fn draw_task_button(pm: &mut Pixmap, r: Rect, b: &TaskButton, s: Scale) {
    if b.active {
        fill_rect(pm, r, FACE);
        dither(pm, r.inset(2), HILITE, FACE);
        bevel_rect(pm, r, Bevel::Pressed);
    } else {
        button(pm, r, false);
    }
    let down = i32::from(b.active);
    let mut tx = r.x + s.px(8) + down;
    if b.starting {
        draw_scaled(pm, (tx, r.y + (r.h - s.px(12)) / 2), (10, 12), s, |p| draw_hourglass(p, 0, 0));
        tx += s.px(16);
    }
    let color = if b.minimized { TEXT_DIM } else { TEXT };
    let shown = text::fit(&b.title, s.font(), b.active, r.right() - s.px(6) - tx);
    let ty = r.y + (r.h - text::line_height(s.font())) / 2 + down;
    if b.active {
        text::draw_bold(pm, tx, ty, &shown, s.font(), color);
    } else {
        text::draw(pm, tx, ty, &shown, s.font(), color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> TaskbarModel {
        let b = |id, title: &str| TaskButton {
            id,
            title: title.into(),
            active: false,
            minimized: false,
            starting: false,
        };
        TaskbarModel {
            start_pressed: false,
            buttons: vec![b(1, "One"), b(2, "Two"), b(3, "Three")],
            clock_text: "12:34".into(),
            date_text: "Mon 21 Dec".into(),
            net_connected: true,
            volume: 50,
            muted: false,
        }
    }

    #[test]
    fn hit_test_matches_layout() {
        let m = model();
        for (width, s) in [(900, Scale::ONE), (1920, Scale::for_screen(1080))] {
            check_hits(&m, &TaskbarLayout::compute(&m, width, s));
        }
    }

    fn check_hits(m: &TaskbarModel, l: &TaskbarLayout) {
        let mid = |r: Rect| (r.x + r.w / 2, r.y + r.h / 2);
        assert_eq!(l.buttons.len(), m.buttons.len());
        assert_eq!(l.hit_test(mid(l.start).0, mid(l.start).1), TaskbarHit::Start);
        for (id, r) in &l.buttons {
            assert_eq!(l.hit_test(mid(*r).0, mid(*r).1), TaskbarHit::Button(*id));
        }
        assert_eq!(l.hit_test(mid(l.network).0, 15), TaskbarHit::Network);
        assert_eq!(l.hit_test(mid(l.volume).0, 15), TaskbarHit::Volume);
        assert_eq!(l.hit_test(mid(l.date).0, 15), TaskbarHit::Date);
        assert_eq!(l.hit_test(mid(l.clock).0, 15), TaskbarHit::Clock);
        assert_eq!(l.hit_test(l.buttons[2].1.right() + 20, 15), TaskbarHit::Background);
    }

    #[test]
    fn many_buttons_do_not_overlap_tray() {
        let mut m = model();
        for i in 10..40 {
            m.buttons.push(TaskButton { id: i, title: "x".into(), active: false, minimized: false, starting: false });
        }
        let l = TaskbarLayout::compute(&m, 640, Scale::ONE);
        assert!(l.buttons.iter().all(|(_, r)| r.right() < l.field.x));
    }
}
