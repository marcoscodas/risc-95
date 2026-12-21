//! The writer's fonts: DejaVu Serif and Mono from the system, risc95-ui's embedded sans as the fallback.

use fontdue::{Font, FontSettings};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub const SERIF: usize = 0;
pub const SERIF_BOLD: usize = 1;
pub const SERIF_ITALIC: usize = 2;
pub const SERIF_BOLD_ITALIC: usize = 3;
pub const MONO: usize = 4;
pub const MONO_BOLD: usize = 5;

const DIR: &str = "/usr/share/fonts/truetype/dejavu/";
const FILES: [&str; 6] = [
    "DejaVuSerif.ttf",
    "DejaVuSerif-Bold.ttf",
    "DejaVuSerif-Italic.ttf",
    "DejaVuSerif-BoldItalic.ttf",
    "DejaVuSansMono.ttf",
    "DejaVuSansMono-Bold.ttf",
];
static SANS: &[u8] = include_bytes!("../../risc95-ui/assets/DejaVuSans.ttf");
static SANS_BOLD: &[u8] = include_bytes!("../../risc95-ui/assets/DejaVuSans-Bold.ttf");

pub struct Glyph {
    pub xmin: i32,
    pub ymin: i32,
    pub w: usize,
    pub h: usize,
    pub advance: i32,
    pub cov: Vec<u8>,
}

pub struct Fonts {
    faces: Vec<Font>,
    cache: RefCell<HashMap<(char, u8, i32), Rc<Glyph>>>,
}

fn parse(bytes: &[u8]) -> Option<Font> {
    Font::from_bytes(bytes, FontSettings::default()).ok()
}

fn is_bold(face: usize) -> bool {
    matches!(face, SERIF_BOLD | SERIF_BOLD_ITALIC | MONO_BOLD)
}

impl Fonts {
    pub fn load() -> Fonts {
        let faces = FILES
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let from_disk = std::fs::read(format!("{DIR}{name}")).ok().and_then(|b| parse(&b));
                from_disk.or_else(|| parse(if is_bold(i) { SANS_BOLD } else { SANS })).expect("embedded font")
            })
            .collect();
        Fonts { faces, cache: RefCell::new(HashMap::new()) }
    }

    /// A glyph at an integer pixel size. Coverage gets a mild curve so small text reads darker.
    pub fn glyph(&self, c: char, face: usize, size: i32) -> Rc<Glyph> {
        let key = (c, face as u8, size);
        if let Some(g) = self.cache.borrow().get(&key) {
            return g.clone();
        }
        let (m, mut cov) = self.faces[face].rasterize(c, size as f32);
        for v in &mut cov {
            *v = ((*v as f32 / 255.0).powf(0.78) * 255.0 + 0.5) as u8;
        }
        let g = Rc::new(Glyph { xmin: m.xmin, ymin: m.ymin, w: m.width, h: m.height, advance: m.advance_width.round() as i32, cov });
        self.cache.borrow_mut().insert(key, g.clone());
        g
    }

    pub fn advance(&self, c: char, face: usize, size: i32) -> i32 {
        self.glyph(c, face, size).advance
    }

    /// (ascent, descent as a positive number) in pixels.
    pub fn vmetrics(&self, face: usize, size: i32) -> (i32, i32) {
        match self.faces[face].horizontal_line_metrics(size as f32) {
            Some(m) => (m.ascent.round() as i32, (-m.descent).round() as i32),
            None => (size, size / 4),
        }
    }
}
