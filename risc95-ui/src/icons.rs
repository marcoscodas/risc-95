//! Icon lookup: PNGs from the hicolor theme and pixmaps, scaled to the size the menu needs.

use crate::theme::ICON_SIZE;
use crate::widgets::{app_icon, scaled};
use std::collections::HashMap;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use tiny_skia::Pixmap;

const SIZES: [i32; 5] = [16, 22, 24, 32, 48];

pub struct IconCache {
    size: i32,
    theme_roots: Vec<PathBuf>,
    pixmap_dirs: Vec<PathBuf>,
    cache: HashMap<String, Pixmap>,
    generic: Pixmap,
}

impl Default for IconCache {
    fn default() -> Self {
        let mut roots = vec![PathBuf::from("/usr/share/icons")];
        if let Ok(home) = std::env::var("HOME") {
            roots.insert(0, Path::new(&home).join(".local/share/icons"));
        }
        IconCache::with_dirs(roots, vec![PathBuf::from("/usr/share/pixmaps")])
    }
}

impl IconCache {
    pub fn new() -> IconCache {
        IconCache::default()
    }

    pub fn with_dirs(theme_roots: Vec<PathBuf>, pixmap_dirs: Vec<PathBuf>) -> IconCache {
        IconCache { size: ICON_SIZE, theme_roots, pixmap_dirs, cache: HashMap::new(), generic: app_icon() }
    }

    /// Icons of this many pixels instead of 16.
    pub fn sized(mut self, size: i32) -> IconCache {
        self.size = size;
        self.generic = scaled(&app_icon(), size, size);
        self.cache.clear();
        self
    }

    pub fn size(&self) -> i32 {
        self.size
    }

    pub fn generic(&self) -> Pixmap {
        self.generic.clone()
    }

    /// An icon for the name (or absolute path); the generic icon when none is found.
    pub fn lookup(&mut self, name: &str) -> Pixmap {
        if let Some(p) = self.cache.get(name) {
            return p.clone();
        }
        let icon = self.find(name).and_then(|p| load_scaled(&p, self.size)).unwrap_or_else(|| self.generic.clone());
        self.cache.insert(name.to_string(), icon.clone());
        icon
    }

    fn find(&self, name: &str) -> Option<PathBuf> {
        if name.starts_with('/') {
            let p = PathBuf::from(name);
            return (p.extension().is_some_and(|e| e == "png") && p.is_file()).then_some(p);
        }
        let stem = name.strip_suffix(".png").unwrap_or(name);
        // The smallest size that is big enough, else the biggest there is.
        let bigger = SIZES.iter().filter(|s| **s >= self.size);
        let smaller = SIZES.iter().rev().filter(|s| **s < self.size);
        for size in bigger.chain(smaller) {
            for root in &self.theme_roots {
                let p = root.join("hicolor").join(format!("{size}x{size}")).join("apps").join(format!("{stem}.png"));
                if p.is_file() {
                    return Some(p);
                }
            }
        }
        self.pixmap_dirs.iter().map(|d| d.join(format!("{stem}.png"))).find(|p| p.is_file())
    }
}

/// Decodes a PNG file and scales it to size x size. None if it cannot be decoded.
pub fn load_scaled(path: &Path, size: i32) -> Option<Pixmap> {
    Some(scaled(&decode_png(&fs::read(path).ok()?)?, size, size))
}

/// Decodes PNG bytes at their own size. None if they cannot be decoded.
pub fn decode_png(bytes: &[u8]) -> Option<Pixmap> {
    let (rgba, w, h) = decode(bytes)?;
    Pixmap::from_vec(rgba, tiny_skia::IntSize::from_wh(w as u32, h as u32)?)
}

/// Premultiplied RGBA pixels, width and height.
fn decode(bytes: &[u8]) -> Option<(Vec<u8>, usize, usize)> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let rgba = to_premultiplied_rgba(&buf[..info.buffer_size()], info.color_type, w * h)?;
    Some((rgba, w, h))
}

fn to_premultiplied_rgba(data: &[u8], color: png::ColorType, pixels: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(pixels * 4);
    for i in 0..pixels {
        let (r, g, b, a) = match color {
            png::ColorType::Rgba => (*data.get(i * 4)?, data[i * 4 + 1], data[i * 4 + 2], data[i * 4 + 3]),
            png::ColorType::Rgb => (*data.get(i * 3)?, data[i * 3 + 1], data[i * 3 + 2], 255),
            png::ColorType::GrayscaleAlpha => (*data.get(i * 2)?, data[i * 2], data[i * 2], data[i * 2 + 1]),
            png::ColorType::Grayscale => (*data.get(i)?, data[i], data[i], 255),
            png::ColorType::Indexed => return None,
        };
        let m = |c: u8| ((c as u32 * a as u32 + 127) / 255) as u8;
        out.extend_from_slice(&[m(r), m(g), m(b), a]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_icon_is_generic() {
        let mut c = IconCache::with_dirs(vec![], vec![]);
        let p = c.lookup("no-such-icon");
        assert_eq!((p.width(), p.height()), (16, 16));
        assert_eq!(p.data(), c.generic().data());
    }

    #[test]
    fn scale_keeps_solid_colour() {
        let mut src = crate::widgets::new_pixmap(48, 48);
        src.data_mut().fill(200);
        for n in [16, 24, 32, 64] {
            let p = scaled(&src, n, n);
            assert_eq!(p.width() as i32, n);
            assert!(p.data().iter().all(|&b| b == 200));
        }
    }
}
