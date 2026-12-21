//! The Alt+Tab window switcher: a small classic box listing window titles.

use crate::text;
use crate::theme::*;
use crate::widgets::*;
use tiny_skia::Pixmap;

const ROW_H: i32 = 22;
const PAD: i32 = 8;
const MIN_W: i32 = 220;
const MAX_W: i32 = 480;
const MAX_ROWS: usize = 12;

fn label(title: &str) -> &str {
    if title.is_empty() {
        "(untitled)"
    } else {
        title
    }
}

/// Index of the first listed row, so the selected row is always shown.
fn first_row(len: usize, selected: usize) -> usize {
    if selected < MAX_ROWS {
        0
    } else {
        (selected + 1 - MAX_ROWS).min(len.saturating_sub(MAX_ROWS))
    }
}

pub fn render(titles: &[String], selected: usize, s: Scale) -> Pixmap {
    let (row_h, pad, size) = (s.px(ROW_H), s.px(PAD), s.font());
    let first = first_row(titles.len(), selected);
    let shown: Vec<&str> = titles.iter().skip(first).take(MAX_ROWS).map(|t| label(t)).collect();
    let widest = shown.iter().map(|t| text::measure(t, size)).max().unwrap_or(0);
    let w = (widest + 2 * pad + s.px(8 + 2 * BORDER)).clamp(s.px(MIN_W), s.px(MAX_W));
    let h = shown.len() as i32 * row_h + 2 * pad + 4;
    let mut pm = new_pixmap(w, h);
    fill_rect(&mut pm, Rect::new(0, 0, w, h), FACE);
    bevel_rect(&mut pm, Rect::new(0, 0, w, h), Bevel::Raised);
    for (i, t) in shown.iter().enumerate() {
        let row = Rect::new(pad, pad + 2 + i as i32 * row_h, w - 2 * pad, row_h);
        let on = first + i == selected;
        if on {
            fill_rect(&mut pm, row, SELECT);
        }
        let ty = row.y + (row_h - text::line_height(size)) / 2;
        let fitted = text::fit(t, size, false, row.w - s.px(12));
        text::draw(&mut pm, row.x + s.px(6), ty, &fitted, size, if on { SELECT_TEXT } else { TEXT });
    }
    pm
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_row_is_highlighted() {
        let titles: Vec<String> = ["one", "two", ""].iter().map(|s| s.to_string()).collect();
        let pm = render(&titles, 1, Scale::ONE);
        let at = ((PAD + 2 + ROW_H + 2) as usize * pm.width() as usize + PAD as usize + 1) * 4;
        assert_eq!(&pm.data()[at..at + 3], &[SELECT.0, SELECT.1, SELECT.2]);
    }

    #[test]
    fn scrolls_to_selection() {
        assert_eq!(first_row(30, 2), 0);
        assert_eq!(first_row(30, 20), 9);
        assert_eq!(first_row(30, 29), 18);
    }
}
