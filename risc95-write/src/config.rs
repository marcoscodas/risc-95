//! The remembered view and zoom, in ~/.config/risc95/write.toml.

use crate::layout::Mode;
use std::path::{Path, PathBuf};
use toml_edit::{value, DocumentMut};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Prefs {
    pub mode: Mode,
    pub zoom: u32,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { mode: Mode::Writer, zoom: 100 }
    }
}

pub fn path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("risc95").join("write.toml")
}

pub fn load(path: &Path) -> Prefs {
    let doc = std::fs::read_to_string(path).ok().and_then(|t| t.parse::<DocumentMut>().ok());
    let mut p = Prefs::default();
    let Some(doc) = doc else { return p };
    if doc.get("view").and_then(|v| v.as_str()) == Some("markdown") {
        p.mode = Mode::Markdown;
    }
    if let Some(z) = doc.get("zoom").and_then(|v| v.as_integer()) {
        p.zoom = (z.clamp(50, 400)) as u32;
    }
    p
}

pub fn save(path: &Path, p: Prefs) {
    let mut doc = std::fs::read_to_string(path).ok().and_then(|t| t.parse::<DocumentMut>().ok()).unwrap_or_default();
    doc["view"] = value(if p.mode == Mode::Writer { "writer" } else { "markdown" });
    doc["zoom"] = value(p.zoom as i64);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = std::fs::write(path, doc.to_string()) {
        eprintln!("risc95-write: cannot save {}: {e}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_keeps_other_keys() {
        let p = std::env::temp_dir().join(format!("bw-cfg-{}.toml", std::process::id()));
        std::fs::write(&p, "# mine\nother = 1\n").expect("write");
        assert_eq!(load(&p), Prefs::default());
        save(&p, Prefs { mode: Mode::Markdown, zoom: 130 });
        assert_eq!(load(&p), Prefs { mode: Mode::Markdown, zoom: 130 });
        let text = std::fs::read_to_string(&p).expect("read");
        assert!(text.contains("# mine") && text.contains("other = 1"));
        std::fs::remove_file(&p).expect("cleanup");
    }
}
