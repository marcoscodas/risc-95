//! Window frames: title bar plus borders. The client area is left to the application.

use crate::text;
use crate::theme::*;
use crate::widgets::*;
use tiny_skia::Pixmap;

const BUTTON_SIZE: i32 = 18;

/// Border width and title bar height.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FrameSize {
    pub border: i32,
    pub title: i32,
}

impl FrameSize {
    pub const fn new(s: Scale) -> FrameSize {
        FrameSize { border: s.px(BORDER), title: s.px(TITLE_HEIGHT) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FrameButton {
    Minimize,
    Maximize,
    Close,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FrameHit {
    Title,
    Close,
    Maximize,
    Minimize,
    Border(Edge),
    Client,
}

/// Which title button is pressed or hovered, if any.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ButtonsState {
    pub hover: Option<FrameButton>,
    pub pressed: Option<FrameButton>,
}

/// All rectangles of a frame, in frame-local coordinates (0,0 is the outer top-left).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FrameLayout {
    pub w: i32,
    pub h: i32,
    pub border: i32,
    pub maximized: bool,
    pub scale: Scale,
    pub title: Rect,
    pub minimize: Rect,
    pub maximize: Rect,
    pub close: Rect,
    pub client: Rect,
}

impl FrameLayout {
    pub fn new(w: i32, h: i32, maximized: bool, scale: Scale) -> FrameLayout {
        let size = FrameSize::new(scale);
        let (b, th, n) = (if maximized { 0 } else { size.border }, size.title, scale.px(BUTTON_SIZE));
        let title = Rect::new(b, b, w - 2 * b, th);
        let by = title.y + (th - n) / 2;
        let close = Rect::new(title.right() - scale.px(2) - n, by, n, n);
        let maximize = Rect::new(close.x - scale.px(3) - n, by, n, n);
        let minimize = Rect::new(maximize.x - n, by, n, n);
        let client = Rect::new(b, b + th, w - 2 * b, h - 2 * b - th);
        FrameLayout { w, h, border: b, maximized, scale, title, minimize, maximize, close, client }
    }

    /// Frame layout around a client of the given size.
    pub fn for_client(cw: i32, ch: i32, maximized: bool, scale: Scale) -> FrameLayout {
        let size = FrameSize::new(scale);
        let b = if maximized { 0 } else { size.border };
        FrameLayout::new(cw + 2 * b, ch + 2 * b + size.title, maximized, scale)
    }

    pub fn hit_test(&self, x: i32, y: i32) -> Option<FrameHit> {
        if !Rect::new(0, 0, self.w, self.h).contains(x, y) {
            return None;
        }
        if self.client.contains(x, y) {
            return Some(FrameHit::Client);
        }
        for (r, hit) in [
            (self.close, FrameHit::Close),
            (self.maximize, FrameHit::Maximize),
            (self.minimize, FrameHit::Minimize),
        ] {
            if r.contains(x, y) {
                return Some(hit);
            }
        }
        if self.maximized {
            return Some(FrameHit::Title);
        }
        Some(self.border_or_title(x, y))
    }

    fn border_or_title(&self, x: i32, y: i32) -> FrameHit {
        let b = self.border;
        let left = x < b;
        let right = x >= self.w - b;
        let top = y < b;
        let bottom = y >= self.h - b;
        let corner = 2 * b;
        let near_l = x < corner;
        let near_r = x >= self.w - corner;
        let near_t = y < corner;
        let near_b = y >= self.h - corner;
        let edge = if (top && near_l) || (left && near_t) {
            Edge::TopLeft
        } else if (top && near_r) || (right && near_t) {
            Edge::TopRight
        } else if (bottom && near_l) || (left && near_b) {
            Edge::BottomLeft
        } else if (bottom && near_r) || (right && near_b) {
            Edge::BottomRight
        } else if top {
            Edge::Top
        } else if bottom {
            Edge::Bottom
        } else if left {
            Edge::Left
        } else if right {
            Edge::Right
        } else {
            return FrameHit::Title;
        };
        FrameHit::Border(edge)
    }
}

/// One piece of a frame and where it goes, relative to the frame's top-left.
pub struct FramePiece {
    pub x: i32,
    pub y: i32,
    pub pixmap: Pixmap,
}

/// The frame as separate strips, so a big window does not need a big pixmap.
/// The client area is not covered. Maximised frames only have the title bar piece.
pub fn draw_frame(l: &FrameLayout, title: &str, active: bool, buttons: &ButtonsState) -> Vec<FramePiece> {
    let (w, h, b, maximized) = (l.w, l.h, l.border, l.maximized);
    let top_h = b + l.title.h;
    let mut pieces = vec![FramePiece { x: 0, y: 0, pixmap: new_pixmap(w, top_h) }];
    if !maximized {
        let side_h = h - top_h - b;
        pieces.push(FramePiece { x: 0, y: top_h, pixmap: new_pixmap(b, side_h) });
        pieces.push(FramePiece { x: w - b, y: top_h, pixmap: new_pixmap(b, side_h) });
        pieces.push(FramePiece { x: 0, y: h - b, pixmap: new_pixmap(w, b) });
    }
    for p in pieces.iter_mut() {
        if !maximized {
            fill_rect(&mut p.pixmap, Rect::new(0, 0, w, h), FACE);
            bevel_rect(&mut p.pixmap, Rect::new(-p.x, -p.y, w, h), Bevel::Raised);
        }
    }
    draw_title(&mut pieces[0].pixmap, l, title, active, buttons);
    pieces
}

fn draw_title(pm: &mut Pixmap, l: &FrameLayout, title: &str, active: bool, bs: &ButtonsState) {
    if active {
        gradient_h(pm, l.title, TITLE_FROM, TITLE_TO);
    } else {
        fill_rect(pm, l.title, TITLE_INACTIVE);
    }
    let color = if active { TITLE_TEXT } else { TITLE_TEXT_INACTIVE };
    let (s, size) = (l.scale, l.scale.font());
    let max_w = l.minimize.x - l.title.x - s.px(12);
    let shown = text::fit(title, size, true, max_w);
    let ty = l.title.y + (l.title.h - text::line_height(size)) / 2;
    text::draw_bold(pm, l.title.x + s.px(6), ty, &shown, size, color);

    let max_glyph = if l.maximized { Glyph::Restore } else { Glyph::Maximize };
    for (r, which, glyph) in [
        (l.minimize, FrameButton::Minimize, Glyph::Minimize),
        (l.maximize, FrameButton::Maximize, max_glyph),
        (l.close, FrameButton::Close, Glyph::Close),
    ] {
        let pressed = bs.pressed == Some(which);
        button(pm, r, pressed);
        if bs.hover == Some(which) && !pressed {
            fill_rect(pm, r.inset(2), HILITE);
        }
        let shift = if pressed { 1 } else { 0 };
        draw_glyph(pm, r.translate(shift, shift), glyph, s, TEXT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_test_matches_layout() {
        for s in [Scale::ONE, Scale::for_screen(1080)] {
            let l = FrameLayout::new(300, 200, false, s);
            for (r, hit) in [(l.close, FrameHit::Close), (l.maximize, FrameHit::Maximize), (l.minimize, FrameHit::Minimize)] {
                assert_eq!(l.hit_test(r.x + r.w / 2, r.y + r.h / 2), Some(hit));
            }
            assert_eq!(l.hit_test(20, l.title.bottom() - 1), Some(FrameHit::Title));
            assert_eq!(l.hit_test(20, l.title.bottom()), Some(FrameHit::Client));
        }
        let l = FrameLayout::new(300, 200, false, Scale::ONE);
        let c = |r: Rect| (r.x + r.w / 2, r.y + r.h / 2);
        assert_eq!(l.hit_test(c(l.close).0, c(l.close).1), Some(FrameHit::Close));
        assert_eq!(l.hit_test(c(l.maximize).0, c(l.maximize).1), Some(FrameHit::Maximize));
        assert_eq!(l.hit_test(c(l.minimize).0, c(l.minimize).1), Some(FrameHit::Minimize));
        assert_eq!(l.hit_test(20, 14), Some(FrameHit::Title));
        assert_eq!(l.hit_test(150, 100), Some(FrameHit::Client));
        assert_eq!(l.hit_test(150, 1), Some(FrameHit::Border(Edge::Top)));
        assert_eq!(l.hit_test(1, 100), Some(FrameHit::Border(Edge::Left)));
        assert_eq!(l.hit_test(298, 198), Some(FrameHit::Border(Edge::BottomRight)));
        assert_eq!(l.hit_test(1, 1), Some(FrameHit::Border(Edge::TopLeft)));
        assert_eq!(l.hit_test(300, 100), None);
    }

    #[test]
    fn client_rect_round_trip() {
        let l = FrameLayout::for_client(200, 100, false, Scale::ONE);
        assert_eq!((l.client.w, l.client.h), (200, 100));
        let m = FrameLayout::for_client(200, 100, true, Scale::ONE);
        assert_eq!((m.client.x, m.client.y, m.w, m.h), (0, TITLE_HEIGHT, 200, 122));
    }

    #[test]
    fn maximized_has_no_resize_edges() {
        let l = FrameLayout::new(300, 200, true, Scale::ONE);
        assert_eq!(l.hit_test(0, 0), Some(FrameHit::Title));
        assert_eq!(l.hit_test(299, 199), Some(FrameHit::Client));
    }

    #[test]
    fn pieces_cover_border_only() {
        let p = draw_frame(&FrameLayout::new(120, 80, false, Scale::ONE), "t", true, &ButtonsState::default());
        assert_eq!(p.len(), 4);
        assert_eq!((p[0].pixmap.width(), p[0].pixmap.height()), (120, 26));
    }
}
