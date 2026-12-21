//! Wallpaper: decode and scale on a background thread, upload once as a MemoryRenderBuffer.
//! Nothing here runs per frame; the buffer only changes when the file, mode or output size does.

use std::{sync::Arc, thread};

use image::{imageops, imageops::FilterType, ImageReader, RgbaImage};
use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    reexports::calloop::{channel, LoopHandle},
    utils::Transform,
};
use tracing::{info, warn};

use crate::{
    config::{expand_home, WallpaperMode},
    state::Risc95,
};

/// Which part of the source to use and where the scaled result lands on the output.
#[derive(Debug, PartialEq, Eq)]
struct Plan {
    crop: (u32, u32, u32, u32),
    dest: (i32, i32, u32, u32),
}

fn plan(mode: WallpaperMode, src: (u32, u32), out: (u32, u32)) -> Plan {
    let (sw, sh) = (src.0 as f64, src.1 as f64);
    let (ow, oh) = (out.0 as f64, out.1 as f64);
    match mode {
        WallpaperMode::Fill => {
            let scale = (ow / sw).max(oh / sh);
            let cw = ((ow / scale).round() as u32).clamp(1, src.0);
            let ch = ((oh / scale).round() as u32).clamp(1, src.1);
            Plan { crop: ((src.0 - cw) / 2, (src.1 - ch) / 2, cw, ch), dest: (0, 0, out.0, out.1) }
        }
        WallpaperMode::Fit => {
            let scale = (ow / sw).min(oh / sh);
            let dw = ((sw * scale).round() as u32).clamp(1, out.0);
            let dh = ((sh * scale).round() as u32).clamp(1, out.1);
            Plan { crop: (0, 0, src.0, src.1), dest: (((out.0 - dw) / 2) as i32, ((out.1 - dh) / 2) as i32, dw, dh) }
        }
        WallpaperMode::Center => {
            let (w, h) = (src.0.min(out.0), src.1.min(out.1));
            Plan { crop: ((src.0 - w) / 2, (src.1 - h) / 2, w, h), dest: (((out.0 - w) / 2) as i32, ((out.1 - h) / 2) as i32, w, h) }
        }
    }
}

fn decode(path: &str) -> Result<RgbaImage, String> {
    let reader = ImageReader::open(path).map_err(|e| format!("{path}: {e}"))?;
    let img = reader.with_guessed_format().map_err(|e| format!("{path}: {e}"))?.decode().map_err(|e| format!("{path}: {e}"))?;
    Ok(img.to_rgba8())
}

fn scale(source: &RgbaImage, mode: WallpaperMode, size: (u32, u32)) -> (RgbaImage, i32, i32) {
    let p = plan(mode, source.dimensions(), size);
    let (cx, cy, cw, ch) = p.crop;
    let cropped = imageops::crop_imm(source, cx, cy, cw, ch).to_image();
    let (dx, dy, dw, dh) = p.dest;
    let scaled = if (cw, ch) == (dw, dh) { cropped } else { imageops::resize(&cropped, dw, dh, FilterType::Lanczos3) };
    (scaled, dx, dy)
}

pub struct Ready {
    gen: u64,
    path: String,
    source: Arc<RgbaImage>,
    image: RgbaImage,
    x: i32,
    y: i32,
}

pub enum Msg {
    Ready(Ready),
    Failed { gen: u64, error: String },
}

#[derive(Default)]
pub struct Wallpaper {
    path: String,
    mode: WallpaperMode,
    size: (i32, i32),
    gen: u64,
    source: Option<(String, Arc<RgbaImage>)>,
    shown: Option<(MemoryRenderBuffer, i32, i32)>,
    tx: Option<channel::Sender<Msg>>,
}

impl Wallpaper {
    /// Applies new settings. Starts a job only when something that affects the picture changed.
    pub fn set(&mut self, path: &str, mode: WallpaperMode, size: (i32, i32)) {
        let path = expand_home(path);
        if path == self.path && mode == self.mode && size == self.size {
            return;
        }
        self.path = path;
        self.mode = mode;
        self.size = size;
        self.request();
    }

    pub fn resize(&mut self, size: (i32, i32)) {
        if size != self.size {
            self.size = size;
            self.request();
        }
    }

    pub fn current(&self) -> Option<(&MemoryRenderBuffer, i32, i32)> {
        self.shown.as_ref().map(|(b, x, y)| (b, *x, *y))
    }

    fn request(&mut self) {
        self.gen += 1;
        if self.path.is_empty() {
            self.source = None;
            self.shown = None;
            return;
        }
        let Some(tx) = self.tx.clone() else { return };
        let cached = self.source.as_ref().filter(|(p, _)| *p == self.path).map(|(_, s)| s.clone());
        let (gen, path, mode) = (self.gen, self.path.clone(), self.mode);
        let size = (self.size.0.max(1) as u32, self.size.1.max(1) as u32);
        thread::spawn(move || {
            let source = match cached {
                Some(s) => s,
                None => match decode(&path) {
                    Ok(img) => Arc::new(img),
                    Err(error) => {
                        let _ = tx.send(Msg::Failed { gen, error });
                        return;
                    }
                },
            };
            let (image, x, y) = scale(&source, mode, size);
            let _ = tx.send(Msg::Ready(Ready { gen, path, source, image, x, y }));
        });
    }

    /// Returns true when the picture on screen changed.
    fn accept(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::Ready(r) if r.gen == self.gen => {
                let (w, h) = r.image.dimensions();
                info!(path = %r.path, w, h, mode = ?self.mode, "wallpaper ready");
                let buf = MemoryRenderBuffer::from_slice(r.image.as_raw(), Fourcc::Abgr8888, (w as i32, h as i32), 1, Transform::Normal, None);
                self.shown = Some((buf, r.x, r.y));
                self.source = Some((r.path, r.source));
                true
            }
            Msg::Failed { gen, error } if gen == self.gen => {
                warn!(%error, "wallpaper failed, using the desktop colour");
                self.source = None;
                self.shown = None;
                true
            }
            _ => false,
        }
    }
}

pub fn init(state: &mut Risc95, handle: &LoopHandle<'static, Risc95>) -> Result<(), String> {
    let (tx, rx) = channel::channel::<Msg>();
    handle
        .insert_source(rx, |event, _, state| {
            if let channel::Event::Msg(msg) = event {
                if state.shell.wallpaper.accept(msg) {
                    state.needs_redraw = true;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    state.shell.wallpaper.tx = Some(tx);
    let theme = state.config.theme.clone();
    state.shell.wallpaper.set(&theme.wallpaper, theme.wallpaper_mode, state.output_size);
    Ok(())
}
