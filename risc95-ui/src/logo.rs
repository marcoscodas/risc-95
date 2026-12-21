//! The RISC-95 logo (assets/logo, drawn by scripts/mklogo.py).

use crate::icons::decode_png;
use crate::widgets::scaled;
use tiny_skia::Pixmap;

/// Drawn pixel by pixel at each size the desktop uses, smallest first.
const SIZES: [(i32, &[u8]); 8] = [
    (16, include_bytes!("../../assets/logo/risc95-16.png")),
    (20, include_bytes!("../../assets/logo/risc95-20.png")),
    (24, include_bytes!("../../assets/logo/risc95-24.png")),
    (32, include_bytes!("../../assets/logo/risc95-32.png")),
    (48, include_bytes!("../../assets/logo/risc95-48.png")),
    (60, include_bytes!("../../assets/logo/risc95-60.png")),
    (72, include_bytes!("../../assets/logo/risc95-72.png")),
    (96, include_bytes!("../../assets/logo/risc95-96.png")),
];

/// The logo at size x size. None only if an embedded PNG cannot be decoded.
pub fn logo(size: i32) -> Option<Pixmap> {
    let (_, png) = SIZES.iter().find(|(n, _)| *n >= size).unwrap_or(&SIZES[SIZES.len() - 1]);
    Some(scaled(&decode_png(png)?, size, size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logo_decodes_at_every_size() {
        for size in [16, 20, 24, 32, 40, 48, 60, 72, 96, 128] {
            let pm = logo(size).expect("embedded logo");
            assert_eq!((pm.width() as i32, pm.height() as i32), (size, size));
            assert!(pm.pixels().iter().any(|p| p.alpha() == 0) && pm.pixels().iter().any(|p| p.alpha() == 255));
        }
    }
}
