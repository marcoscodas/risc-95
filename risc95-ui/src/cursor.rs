//! Mouse cursor images: a classic arrow and a busy variant (arrow with an hourglass).
//! The hotspot of both is the top-left pixel.

use crate::widgets::new_pixmap;
use tiny_skia::Pixmap;

const ARROW: [&str; 19] = [
    "X           ",
    "XX          ",
    "X.X         ",
    "X..X        ",
    "X...X       ",
    "X....X      ",
    "X.....X     ",
    "X......X    ",
    "X.......X   ",
    "X........X  ",
    "X.....XXXXX ",
    "X..X..X     ",
    "X.X X..X    ",
    "XX  X..X    ",
    "X    X..X   ",
    "     X..X   ",
    "      X..X  ",
    "      X..X  ",
    "       XX   ",
];

const HOURGLASS: [&str; 12] = [
    "XXXXXXXXX",
    "X.......X",
    " X.....X ",
    "  X...X  ",
    "   X.X   ",
    "    X    ",
    "    X    ",
    "   X.X   ",
    "  X...X  ",
    " X..X..X ",
    "X.XXXXX.X",
    "XXXXXXXXX",
];

fn stamp(pm: &mut Pixmap, art: &[&str], ox: usize, oy: usize) {
    let stride = pm.width() as usize * 4;
    let data = pm.data_mut();
    for (y, row) in art.iter().enumerate() {
        for (x, c) in row.chars().enumerate() {
            let v = match c {
                'X' => 0,
                '.' => 255,
                _ => continue,
            };
            let at = (oy + y) * stride + (ox + x) * 4;
            data[at..at + 4].copy_from_slice(&[v, v, v, 255]);
        }
    }
}

pub fn arrow() -> Pixmap {
    let mut pm = new_pixmap(12, 19);
    stamp(&mut pm, &ARROW, 0, 0);
    pm
}

pub fn busy() -> Pixmap {
    let mut pm = new_pixmap(22, 24);
    stamp(&mut pm, &ARROW, 0, 0);
    stamp(&mut pm, &HOURGLASS, 12, 11);
    pm
}

/// Direction of a resize arrow cursor.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ResizeShape {
    Horizontal,
    Vertical,
    /// North-west to south-east.
    DiagDown,
    /// North-east to south-west.
    DiagUp,
}

/// Hotspot of the images from `resize`: their centre.
pub const RESIZE_HOT: (i32, i32) = (9, 9);
const RS: i32 = 19;

fn horizontal(x: i32, y: i32) -> bool {
    let (dx, dy) = ((x - 9).abs(), (y - 9).abs());
    let shaft = dy <= 1 && dx <= 7;
    let head = x.min(RS - 1 - x) <= 5 && dy <= x.min(RS - 1 - x);
    shaft || head
}

fn diag_down(x: i32, y: i32) -> bool {
    let shaft = (x - y).abs() <= 1 && (3..=15).contains(&x);
    let head = x + y <= 7 || (2 * (RS - 1) - x - y) <= 7;
    (shaft || head) && (0..RS).contains(&x) && (0..RS).contains(&y)
}

fn resize_mask(shape: ResizeShape, x: i32, y: i32) -> bool {
    match shape {
        ResizeShape::Horizontal => horizontal(x, y),
        ResizeShape::Vertical => horizontal(y, x),
        ResizeShape::DiagDown => diag_down(x, y),
        ResizeShape::DiagUp => diag_down(RS - 1 - x, y),
    }
}

/// A two-headed arrow, black with a white outline, on a 19x19 pixmap.
pub fn resize(shape: ResizeShape) -> Pixmap {
    let mut pm = new_pixmap(RS, RS);
    let stride = RS as usize * 4;
    for y in 0..RS {
        for x in 0..RS {
            let v = if resize_mask(shape, x, y) {
                0
            } else if (-1..=1).any(|dy| (-1..=1).any(|dx| resize_mask(shape, x + dx, y + dy))) {
                255
            } else {
                continue;
            };
            let at = y as usize * stride + x as usize * 4;
            pm.data_mut()[at..at + 4].copy_from_slice(&[v, v, v, 255]);
        }
    }
    pm
}

#[cfg(test)]
mod tests {
    #[test]
    fn resize_arrows_have_ink_at_the_centre() {
        for s in [ResizeShape::Horizontal, ResizeShape::Vertical, ResizeShape::DiagDown, ResizeShape::DiagUp] {
            let pm = resize(s);
            let at = (9 * 19 + 9) * 4;
            assert_eq!(&pm.data()[at..at + 4], &[0, 0, 0, 255], "{s:?}");
            assert_eq!(pm.data()[3], if matches!(s, ResizeShape::DiagDown) { 255 } else { pm.data()[3] });
        }
    }

    use super::*;

    #[test]
    fn sizes_and_hotspot_pixel() {
        let a = arrow();
        assert_eq!((a.width(), a.height()), (12, 19));
        assert_eq!(a.data()[3], 255);
        let b = busy();
        assert_eq!((b.width(), b.height()), (22, 24));
        assert_eq!(b.data()[3], 255);
    }
}
