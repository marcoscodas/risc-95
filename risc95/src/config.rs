use std::collections::HashMap;

use risc95_ui::desktop_entry::DesktopEntry;
use serde::Deserialize;
use tracing::warn;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct TaskbarConfig {
    /// Desktop-file ids or commands, shown at the top of the start menu.
    pub pinned: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct PreloadConfig {
    pub paths: Vec<String>,
}

impl Default for PreloadConfig {
    fn default() -> Self {
        PreloadConfig { paths: vec!["/usr/lib/chromium".into(), "/opt/chromium.org/chromium".into()] }
    }
}

/// The `[keyboard]` table. Anything set here wins over /etc/default/keyboard.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct KeyboardConfig {
    pub layout: Option<String>,
    pub variant: Option<String>,
    pub options: Option<String>,
    pub model: Option<String>,
}

/// The `[menu]` table.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct MenuConfig {
    /// Desktop-file ids left out of the start menu (apps that cannot run without X11).
    pub hide: Vec<String>,
}

/// Entries that do not work without X11.
const DEFAULT_HIDE: &[&str] = &["gimp.desktop", "xsane.desktop", "xfce-display-settings.desktop", "xfce-mouse-settings.desktop", "xfce-keyboard-settings.desktop", "xfce-backdrop-settings.desktop", "xfce-workspaces-settings.desktop", "blueman-adapters.desktop"];

impl Default for MenuConfig {
    fn default() -> Self {
        MenuConfig { hide: DEFAULT_HIDE.iter().map(|s| s.to_string()).collect() }
    }
}

/// The `[apps]` table.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct AppsConfig {
    /// Desktop-file id to replacement Exec line (field codes already stripped).
    #[serde(rename = "override")]
    pub overrides: HashMap<String, String>,
}

impl Default for AppsConfig {
    fn default() -> Self {
        let chromium156 = "/usr/bin/chromium-browser-stable --ozone-platform=wayland --disable-gpu";
        AppsConfig {
            overrides: ["chromium-browser.desktop", "org.chromium.Chromium.desktop"]
                .into_iter()
                .map(|id| (id.to_string(), chromium156.to_string()))
                .collect(),
        }
    }
}

/// How the wallpaper picture is placed. fit and center leave the desktop colour around it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WallpaperMode {
    #[default]
    Fill,
    Fit,
    Center,
}

/// The `[theme]` table.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct ThemeConfig {
    /// Desktop colour, "#rrggbb".
    pub desktop: String,
    /// PNG or JPEG path; empty means colour only.
    pub wallpaper: String,
    pub wallpaper_mode: WallpaperMode,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        ThemeConfig { desktop: "#2f5d62".into(), wallpaper: String::new(), wallpaper_mode: WallpaperMode::Fill }
    }
}

/// The `[clock]` table.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct ClockConfig {
    pub h24: bool,
    pub show_date: bool,
}

impl Default for ClockConfig {
    fn default() -> Self {
        ClockConfig { h24: true, show_date: true }
    }
}

/// "#rrggbb" to a linear-less RGBA float colour as the renderer takes it.
pub fn parse_color(text: &str) -> Option<[f32; 4]> {
    let hex = text.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok().map(|v| v as f32 / 255.0);
    Some([channel(0)?, channel(2)?, channel(4)?, 1.0])
}

/// Replaces a leading "~/" with $HOME.
pub fn expand_home(path: &str) -> String {
    match (path.strip_prefix("~/"), std::env::var("HOME")) {
        (Some(rest), Ok(home)) => format!("{home}/{rest}"),
        _ => path.to_string(),
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub terminal: String,
    pub theme: ThemeConfig,
    pub clock: ClockConfig,
    pub menu: MenuConfig,
    pub apps: AppsConfig,
    pub taskbar: TaskbarConfig,
    pub preload: PreloadConfig,
    pub keyboard: KeyboardConfig,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            terminal: "foot".into(),
            theme: ThemeConfig::default(),
            clock: ClockConfig::default(),
            menu: MenuConfig::default(),
            apps: AppsConfig::default(),
            taskbar: TaskbarConfig::default(),
            preload: PreloadConfig::default(),
            keyboard: KeyboardConfig::default(),
        }
    }
}

impl Config {
    pub fn load(path: Option<&str>) -> Config {
        Config::try_load(path).unwrap_or_else(|err| {
            warn!(%err, "bad config, using defaults");
            Config::default()
        })
    }

    /// A missing file gives the defaults; a file that does not parse is an error.
    pub fn try_load(path: Option<&str>) -> Result<Config, String> {
        let path = match path {
            Some(p) => p.to_string(),
            None => match std::env::var("HOME") {
                Ok(home) => format!("{home}/.config/risc95/risc95.toml"),
                Err(_) => return Ok(Config::default()),
            },
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Ok(Config::default());
        };
        let cfg: Config = toml::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
        if parse_color(&cfg.theme.desktop).is_none() {
            return Err(format!("{path}: theme.desktop must look like \"#rrggbb\", got {:?}", cfg.theme.desktop));
        }
        Ok(cfg)
    }
}

/// Keyboard layout settings in the form xkb wants them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyboardSettings {
    pub layout: String,
    pub variant: String,
    pub options: Option<String>,
    pub model: String,
}

impl Default for KeyboardSettings {
    fn default() -> Self {
        KeyboardSettings { layout: "us".into(), variant: String::new(), options: None, model: String::new() }
    }
}

fn unquote(v: &str) -> &str {
    v.trim().trim_matches(|c| c == '"' || c == '\'')
}

/// Reads XKBLAYOUT, XKBVARIANT, XKBOPTIONS and XKBMODEL lines (/etc/default/keyboard format).
pub fn parse_default_keyboard(text: &str) -> KeyboardConfig {
    let mut out = KeyboardConfig::default();
    for line in text.lines().map(str::trim).filter(|l| !l.starts_with('#')) {
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = unquote(value);
        if value.is_empty() {
            continue;
        }
        let slot = match key.trim() {
            "XKBLAYOUT" => &mut out.layout,
            "XKBVARIANT" => &mut out.variant,
            "XKBOPTIONS" => &mut out.options,
            "XKBMODEL" => &mut out.model,
            _ => continue,
        };
        *slot = Some(value.to_string());
    }
    out
}

impl Config {
    /// Drops hidden entries and swaps in overridden Exec lines.
    pub fn adjust_entries(&self, entries: &mut Vec<DesktopEntry>) {
        entries.retain(|e| !self.menu.hide.contains(&e.id));
        for e in entries.iter_mut() {
            if let Some(exec) = self.apps.overrides.get(&e.id) {
                e.exec = exec.clone();
            }
        }
    }

    pub fn keyboard_settings(&self) -> KeyboardSettings {
        let system = std::fs::read_to_string("/etc/default/keyboard").map(|t| parse_default_keyboard(&t)).unwrap_or_default();
        let pick = |own: &Option<String>, sys: Option<String>| own.clone().or(sys).filter(|s| !s.is_empty());
        KeyboardSettings {
            layout: pick(&self.keyboard.layout, system.layout).unwrap_or_else(|| "us".into()),
            variant: pick(&self.keyboard.variant, system.variant).unwrap_or_default(),
            options: pick(&self.keyboard.options, system.options),
            model: pick(&self.keyboard.model, system.model).unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> DesktopEntry {
        DesktopEntry { id: id.into(), name: id.into(), exec: "orig".into(), icon: None, categories: vec![], terminal: false }
    }

    #[test]
    fn hides_and_overrides_entries() {
        let cfg: Config = toml::from_str("[menu]\nhide = [\"a.desktop\"]\n[apps.override]\n\"b.desktop\" = \"new --x\"\n").unwrap();
        let mut list = vec![entry("a.desktop"), entry("b.desktop"), entry("c.desktop")];
        cfg.adjust_entries(&mut list);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].exec, "new --x");
        assert_eq!(list[1].exec, "orig");
    }

    #[test]
    fn reads_default_keyboard() {
        let k = parse_default_keyboard("# c\nXKBMODEL=\"pc105\"\nXKBLAYOUT=\"de\"\nXKBVARIANT=\"\"\nXKBOPTIONS=\"caps:escape\"\n");
        assert_eq!(k.layout.as_deref(), Some("de"));
        assert_eq!(k.model.as_deref(), Some("pc105"));
        assert_eq!(k.variant, None);
        assert_eq!(k.options.as_deref(), Some("caps:escape"));
    }
}
