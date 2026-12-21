//! The settings this applet edits, and reading/writing them in risc95.toml without
//! losing comments or keys it does not know.

use std::path::{Path, PathBuf};
use toml_edit::{Array, DocumentMut, Item, Value};

pub const DEFAULT_DESKTOP: &str = "#2f5d62";

/// The two fixed commands the applet offers for normal web pages.
pub const BROWSERS: [&[&str]; 2] = [
    &["/usr/bin/chromium", "--ozone-platform=wayland"],
    &["/usr/bin/chromium-browser-stable", "--ozone-platform=wayland", "--disable-gpu"],
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Fill,
    Fit,
    Center,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Fill, Mode::Fit, Mode::Center];

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Fill => "fill",
            Mode::Fit => "fit",
            Mode::Center => "center",
        }
    }

    pub fn parse(s: &str) -> Mode {
        match s {
            "fit" => Mode::Fit,
            "center" => Mode::Center,
            _ => Mode::Fill,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Settings {
    pub desktop: String,
    /// Empty means no picture.
    pub wallpaper: String,
    pub mode: Mode,
    pub h24: bool,
    pub show_date: bool,
    /// None means the system default.
    pub layout: Option<String>,
    /// Index into BROWSERS.
    pub browser: usize,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            desktop: DEFAULT_DESKTOP.into(),
            wallpaper: String::new(),
            mode: Mode::Fill,
            h24: true,
            show_date: true,
            layout: None,
            browser: 0,
        }
    }
}

pub fn config_path() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir).join("risc95/risc95.toml");
    }
    let home = std::env::var_os("HOME").unwrap_or_default();
    PathBuf::from(home).join(".config/risc95/risc95.toml")
}

fn get_str(doc: &DocumentMut, table: &str, key: &str) -> Option<String> {
    doc.get(table)?.get(key)?.as_str().map(str::to_string)
}

fn get_bool(doc: &DocumentMut, table: &str, key: &str) -> Option<bool> {
    doc.get(table)?.get(key)?.as_bool()
}

fn browser_index(doc: &DocumentMut) -> usize {
    let first = doc
        .get("web")
        .and_then(|t| t.get("default_browser"))
        .and_then(Item::as_array)
        .and_then(|a| a.get(0))
        .and_then(Value::as_str);
    usize::from(first.is_some_and(|f| f.contains("chromium-browser-stable")))
}

pub fn parse(text: &str) -> Settings {
    let doc: DocumentMut = text.parse().unwrap_or_default();
    let d = Settings::default();
    Settings {
        desktop: get_str(&doc, "theme", "desktop").unwrap_or(d.desktop),
        wallpaper: get_str(&doc, "theme", "wallpaper").unwrap_or(d.wallpaper),
        mode: get_str(&doc, "theme", "wallpaper_mode").map_or(d.mode, |m| Mode::parse(&m)),
        h24: get_bool(&doc, "clock", "h24").unwrap_or(d.h24),
        show_date: get_bool(&doc, "clock", "show_date").unwrap_or(d.show_date),
        layout: get_str(&doc, "keyboard", "layout").filter(|l| !l.is_empty()),
        browser: browser_index(&doc),
    }
}

pub fn load(path: &Path) -> Settings {
    parse(&std::fs::read_to_string(path).unwrap_or_default())
}

/// Sets table.key, keeping the comments around an existing value.
fn set(doc: &mut DocumentMut, table: &str, key: &str, mut new: Value) {
    let item = doc.as_table_mut().entry(table).or_insert_with(toml_edit::table);
    let Some(t) = item.as_table_like_mut() else { return };
    if let Some(old) = t.get_mut(key).and_then(Item::as_value_mut) {
        *new.decor_mut() = old.decor().clone();
        *old = new;
    } else {
        t.insert(key, Item::Value(new));
    }
}

fn remove(doc: &mut DocumentMut, table: &str, key: &str) {
    if let Some(t) = doc.get_mut(table).and_then(Item::as_table_like_mut) {
        t.remove(key);
    }
}

/// Returns the new file text: `old` with this applet's keys updated.
pub fn render(old: &str, s: &Settings) -> Result<String, String> {
    let mut doc: DocumentMut = old.parse().map_err(|e| format!("risc95.toml: {e}"))?;
    set(&mut doc, "theme", "desktop", s.desktop.as_str().into());
    set(&mut doc, "theme", "wallpaper", s.wallpaper.as_str().into());
    set(&mut doc, "theme", "wallpaper_mode", s.mode.as_str().into());
    set(&mut doc, "clock", "h24", s.h24.into());
    set(&mut doc, "clock", "show_date", s.show_date.into());
    match &s.layout {
        Some(l) => set(&mut doc, "keyboard", "layout", l.as_str().into()),
        None => remove(&mut doc, "keyboard", "layout"),
    }
    let cmd: Array = BROWSERS[s.browser.min(1)].iter().copied().collect();
    set(&mut doc, "web", "default_browser", Value::Array(cmd));
    Ok(doc.to_string())
}

/// Writes the file through a temporary file so a crash cannot leave half a config.
pub fn save(path: &Path, s: &Settings) -> Result<(), String> {
    let old = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let text = render(&old, s)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = "# my config\nterminal = \"foot\"\n\n[theme]\n# the colour\ndesktop = \"#112233\" # trailing\nfuture_key = 5\n\n[web]\nvideo_sites = [\"youtube.com\"]\n";

    #[test]
    fn round_trip_keeps_comments_and_unknown_keys() {
        let mut s = parse(OLD);
        assert_eq!(s.desktop, "#112233");
        assert_eq!(s.layout, None);
        s.desktop = "#445566".into();
        s.wallpaper = "/p/a.png".into();
        s.mode = Mode::Center;
        s.h24 = false;
        s.layout = Some("fr".into());
        s.browser = 1;
        let text = render(OLD, &s).expect("render");
        for keep in ["# my config", "terminal = \"foot\"", "# the colour", "# trailing", "future_key = 5", "video_sites"] {
            assert!(text.contains(keep), "lost {keep}: {text}");
        }
        assert_eq!(parse(&text), s);
        s.layout = None;
        let text = render(&text, &s).expect("render again");
        assert_eq!(parse(&text), s);
        assert!(!text.contains("layout"));
    }

    #[test]
    fn missing_file_gives_defaults_and_save_creates_it() {
        assert_eq!(parse(""), Settings::default());
        let dir = std::env::temp_dir().join(format!("risc95-settings-test-{}", std::process::id()));
        let path = dir.join("sub/risc95.toml");
        let s = Settings { h24: false, ..Settings::default() };
        save(&path, &s).expect("save");
        assert_eq!(load(&path), s);
        let _ = std::fs::remove_dir_all(dir);
    }
}
