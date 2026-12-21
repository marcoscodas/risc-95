//! Looking around the file system: wallpaper files, the system keyboard layout, previews.

use image::RgbaImage;
use std::path::{Path, PathBuf};

const MAX_FILES: usize = 300;
const MAX_DEPTH: usize = 3;

pub fn wallpaper_dirs() -> Vec<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    vec![
        home.join("Pictures"),
        home.join("Pictures/Wallpapers"),
        "/usr/share/backgrounds".into(),
        "/usr/share/wallpapers".into(),
    ]
}

fn is_picture(p: &Path) -> bool {
    let ext = p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    matches!(ext.as_deref(), Some("png" | "jpg" | "jpeg"))
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        if out.len() >= MAX_FILES {
            return;
        }
        if p.is_dir() {
            if depth < MAX_DEPTH {
                walk(&p, depth + 1, out);
            }
        } else if is_picture(&p) && !out.contains(&p) {
            out.push(p);
        }
    }
}

/// Picture files in the usual places, sorted by file name.
pub fn find_wallpapers(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for d in dirs {
        walk(d, 0, &mut out);
    }
    out.sort_by_key(|p| p.file_name().map(|n| n.to_ascii_lowercase()));
    out
}

/// XKBLAYOUT from /etc/default/keyboard, if any.
pub fn system_layout() -> Option<String> {
    let text = std::fs::read_to_string("/etc/default/keyboard").ok()?;
    text.lines().find_map(|l| {
        let v = l.trim().strip_prefix("XKBLAYOUT=")?;
        Some(v.trim_matches(|c| c == '"' || c == '\'').to_string()).filter(|v| !v.is_empty())
    })
}

pub struct Thumb {
    pub img: RgbaImage,
    pub orig_w: u32,
    pub orig_h: u32,
}

/// Decodes a picture at reduced size for the preview.
pub fn thumbnail(path: &Path) -> Option<Thumb> {
    let img = image::open(path).ok()?;
    let (orig_w, orig_h) = (img.width(), img.height());
    Some(Thumb { img: img.thumbnail(320, 200).to_rgba8(), orig_w, orig_h })
}

/// The board's name from the device tree; empty on machines without one.
pub fn machine_name() -> String {
    let raw = std::fs::read_to_string("/proc/device-tree/model").unwrap_or_default();
    raw.trim_end_matches('\0').trim().to_string()
}
