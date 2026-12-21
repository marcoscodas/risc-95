//! Tray icons (16 px, drawn in code) and the calendar arithmetic the date popup needs.

use crate::theme::*;
use crate::widgets::*;
use tiny_skia::Pixmap;

pub const RED: Rgb = Rgb::hex(0xcc1a1a);
const GREEN: Rgb = Rgb::hex(0x2e8b3d);

pub const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
    "November", "December",
];
pub const MONTHS_SHORT: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
pub const WEEKDAYS_SHORT: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

pub fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Day of the week with Monday = 0 (Sakamoto's method).
pub fn weekday(year: i32, month: u32, day: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    let sunday0 = (y + y / 4 - y / 100 + y / 400 + T[month as usize - 1] + day as i32).rem_euclid(7);
    ((sunday0 + 6) % 7) as u32
}

/// "Mon 21 Dec"
pub fn date_label(year: i32, month: u32, day: u32) -> String {
    format!("{} {} {}", WEEKDAYS_SHORT[weekday(year, month, day) as usize], day, MONTHS_SHORT[month as usize - 1])
}

/// Month before or after (year, month); delta is -1 or 1.
pub fn shift_month(year: i32, month: u32, delta: i32) -> (i32, u32) {
    let index = year * 12 + month as i32 - 1 + delta;
    (index.div_euclid(12), index.rem_euclid(12) as u32 + 1)
}

/// Number of sound waves drawn next to the speaker for a volume level in percent.
pub fn waves_for(level: u8) -> i32 {
    match level {
        0 => 0,
        1..=33 => 1,
        34..=66 => 2,
        _ => 3,
    }
}

fn red_cross(pm: &mut Pixmap, x: i32, y: i32, size: i32) {
    for i in 0..size {
        for dx in 0..2 {
            put_px(pm, x + i + dx, y + i, RED);
            put_px(pm, x + size - 1 - i - dx, y + i, RED);
        }
    }
}

fn monitor(pm: &mut Pixmap, x: i32, y: i32, screen: Rgb) {
    fill_rect(pm, Rect::new(x, y, 8, 6), DARKEST);
    fill_rect(pm, Rect::new(x + 1, y + 1, 6, 4), screen);
    fill_rect(pm, Rect::new(x + 3, y + 6, 2, 1), DARKEST);
    fill_rect(pm, Rect::new(x + 2, y + 7, 4, 1), DARKEST);
}

/// Two little monitors joined by a link. Greyed and crossed out when there is no connection.
pub fn draw_network_icon(pm: &mut Pixmap, x: i32, y: i32, connected: bool) {
    let screen = if connected { TITLE_TO } else { SHADOW };
    monitor(pm, x, y, screen);
    monitor(pm, x + 8, y + 8, screen);
    if connected {
        put_px(pm, x + 8, y + 3, GREEN);
        put_px(pm, x + 9, y + 4, GREEN);
        put_px(pm, x + 9, y + 5, GREEN);
        put_px(pm, x + 10, y + 6, GREEN);
        put_px(pm, x + 10, y + 7, GREEN);
    } else {
        red_cross(pm, x + 1, y + 1, 14);
    }
}

/// A speaker with 0 to 3 waves by level, and a red cross when muted.
pub fn draw_volume_icon(pm: &mut Pixmap, x: i32, y: i32, level: u8, muted: bool) {
    let c = if muted { TEXT_DIM } else { DARKEST };
    fill_rect(pm, Rect::new(x + 1, y + 5, 3, 6), c);
    for i in 0..4 {
        fill_rect(pm, Rect::new(x + 4 + i, y + 4 - i, 1, 8 + 2 * i), c);
    }
    if muted {
        red_cross(pm, x + 9, y + 4, 6);
        return;
    }
    for k in 1..=waves_for(level) {
        let wx = x + 7 + 2 * k;
        let half = 1 + k;
        vline(pm, wx, y + 8 - half, 2 * half, c);
        put_px(pm, wx - 1, y + 8 - half - 1, c);
        put_px(pm, wx - 1, y + 8 + half, c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weekdays_known_dates() {
        assert_eq!(weekday(2026, 12, 21), 0); // Monday
        assert_eq!(weekday(2024, 2, 29), 3); // Thursday
        assert_eq!(weekday(2000, 1, 1), 5); // Saturday
    }

    #[test]
    fn month_lengths_and_shift() {
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(1900, 2), 28);
        assert_eq!(shift_month(2026, 12, 1), (2027, 1));
        assert_eq!(shift_month(2026, 1, -1), (2025, 12));
    }

    #[test]
    fn label_and_waves() {
        assert_eq!(date_label(2026, 12, 21), "Mon 21 Dec");
        assert_eq!([0, 10, 50, 100].map(waves_for), [0, 1, 2, 3]);
    }
}
