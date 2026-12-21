//! Palette and metrics.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const fn hex(v: u32) -> Rgb {
        Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
    }
}

pub const FACE: Rgb = Rgb::hex(0xc8c4bc);
pub const LIGHT: Rgb = Rgb::hex(0xf8f6f2);
pub const HILITE: Rgb = Rgb::hex(0xe2dfd8);
pub const SHADOW: Rgb = Rgb::hex(0x8a867e);
pub const DARKEST: Rgb = Rgb::hex(0x34322e);
pub const FIELD: Rgb = Rgb::hex(0xffffff);

pub const TEXT: Rgb = Rgb::hex(0x16161a);
pub const TEXT_DIM: Rgb = Rgb::hex(0x5c5a54);
pub const SELECT: Rgb = Rgb::hex(0x1f3a68);
pub const SELECT_TEXT: Rgb = Rgb::hex(0xffffff);

pub const TITLE_FROM: Rgb = Rgb::hex(0x1f3a68);
pub const TITLE_TO: Rgb = Rgb::hex(0x3a6ea5);
pub const TITLE_INACTIVE: Rgb = Rgb::hex(0x8a8a8a);
pub const TITLE_TEXT: Rgb = Rgb::hex(0xffffff);
pub const TITLE_TEXT_INACTIVE: Rgb = Rgb::hex(0xf0f0f0);

pub const DESKTOP: Rgb = Rgb::hex(0x2f5d62);

pub const TASKBAR_HEIGHT: i32 = 30;
pub const TITLE_HEIGHT: i32 = 22;
pub const BORDER: i32 = 4;
pub const FONT_SIZE: f32 = 13.0;
pub const ICON_SIZE: i32 = 16;

/// How much bigger than its base size the taskbar, its menu and its popups are drawn, in percent.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Scale(i32);

impl Scale {
    pub const ONE: Scale = Scale(100);

    /// The base sizes suit a 768-line screen; taller screens get bigger ones.
    pub const fn for_screen(height: i32) -> Scale {
        Scale(match height {
            i32::MIN..=899 => 100,
            900..=1079 => 125,
            1080..=1439 => 150,
            _ => 200,
        })
    }

    pub const fn px(self, base: i32) -> i32 {
        (base * self.0 + 50) / 100
    }

    pub fn font(self) -> f32 {
        FONT_SIZE * self.0 as f32 / 100.0
    }
}

thread_local! {
    static APP_SCALE: std::cell::Cell<Scale> = const { std::cell::Cell::new(Scale::ONE) };
}

/// The scale of an app's own window. An app sets it once, before it lays anything out.
pub fn set_app_scale(s: Scale) {
    APP_SCALE.set(s);
}

pub fn app_scale() -> Scale {
    APP_SCALE.get()
}

/// A base size in this app's pixels.
pub fn dp(base: i32) -> i32 {
    app_scale().px(base)
}

pub fn app_font() -> f32 {
    app_scale().font()
}

/// Height of the taskbar on a screen this tall.
pub const fn taskbar_height(screen_h: i32) -> i32 {
    Scale::for_screen(screen_h).px(TASKBAR_HEIGHT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taskbar_grows_with_the_screen() {
        let heights = [600, 768, 900, 1080, 1440, 2160].map(taskbar_height);
        assert_eq!(heights, [30, 30, 38, 45, 60, 60]);
    }
}
