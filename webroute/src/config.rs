use serde::Deserialize;
use std::io;
use std::path::{Path, PathBuf};

const DEFAULT_VIDEO_SITES: &[&str] = &["youtube.com", "youtu.be", "vimeo.com", "twitch.tv", "dailymotion.com"];

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct WebConfig {
    pub default_browser: Vec<String>,
    pub video_browser: Vec<String>,
    pub video_sites: Vec<String>,
}

impl Default for WebConfig {
    fn default() -> Self {
        Self {
            default_browser: chromium(),
            video_browser: chromium(),
            video_sites: DEFAULT_VIDEO_SITES.iter().map(|site| site.to_string()).collect(),
        }
    }
}

fn chromium() -> Vec<String> {
    vec!["/usr/bin/chromium".to_string(), "--ozone-platform=wayland".to_string()]
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct File {
    web: WebConfig,
}

// Browser command lists must not be empty; an empty list falls back to the default.
fn fill_empty_browsers(mut cfg: WebConfig) -> WebConfig {
    if cfg.default_browser.is_empty() {
        cfg.default_browser = chromium();
    }
    if cfg.video_browser.is_empty() {
        cfg.video_browser = chromium();
    }
    cfg
}

pub fn parse(text: &str) -> Result<WebConfig, toml::de::Error> {
    let file: File = toml::from_str(text)?;
    Ok(fill_empty_browsers(file.web))
}

pub fn load(path: &Path) -> WebConfig {
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text).unwrap_or_else(|err| {
            eprintln!("webroute: {}: {err}; using defaults", path.display());
            WebConfig::default()
        }),
        Err(err) => {
            if err.kind() != io::ErrorKind::NotFound {
                eprintln!("webroute: {}: {err}; using defaults", path.display());
            }
            WebConfig::default()
        }
    }
}

pub fn default_path() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config/risc95/risc95.toml"))
}

pub fn load_default() -> WebConfig {
    default_path().map_or_else(WebConfig::default, |path| load(&path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_web_section_gives_defaults() {
        let cfg = parse("terminal = \"foot\"\n").unwrap();
        assert_eq!(cfg, WebConfig::default());
    }

    #[test]
    fn partial_web_section_keeps_other_defaults() {
        let cfg = parse("[web]\nvideo_sites = [\"example.org\"]\n").unwrap();
        assert_eq!(cfg.video_sites, vec!["example.org".to_string()]);
        assert_eq!(cfg.default_browser, WebConfig::default().default_browser);
        assert_eq!(cfg.video_browser, WebConfig::default().video_browser);
    }

    #[test]
    fn full_web_section() {
        let text = "[web]\n\
            default_browser = [\"/usr/bin/firefox\"]\n\
            video_browser = [\"/usr/bin/mpv\", \"--fs\"]\n\
            video_sites = [\"vimeo.com\"]\n";
        let cfg = parse(text).unwrap();
        assert_eq!(cfg.default_browser, vec!["/usr/bin/firefox"]);
        assert_eq!(cfg.video_browser, vec!["/usr/bin/mpv", "--fs"]);
        assert_eq!(cfg.video_sites, vec!["vimeo.com"]);
    }

    #[test]
    fn other_sections_are_ignored() {
        let text = "terminal = \"foot\"\n[taskbar]\npinned = []\n[theme]\ndesktop = \"#2f5d62\"\n[web]\nvideo_sites = []\n";
        let cfg = parse(text).unwrap();
        assert!(cfg.video_sites.is_empty());
    }

    #[test]
    fn empty_browser_list_falls_back_to_default() {
        let cfg = parse("[web]\ndefault_browser = []\nvideo_browser = []\n").unwrap();
        assert_eq!(cfg.default_browser, WebConfig::default().default_browser);
        assert_eq!(cfg.video_browser, WebConfig::default().video_browser);
    }

    #[test]
    fn empty_video_sites_is_kept() {
        let cfg = parse("[web]\nvideo_sites = []\n").unwrap();
        assert!(cfg.video_sites.is_empty());
    }

    #[test]
    fn invalid_toml_is_an_error() {
        assert!(parse("[web\n").is_err());
    }

    #[test]
    fn missing_file_gives_defaults() {
        assert_eq!(load(Path::new("/nonexistent/webroute/risc95.toml")), WebConfig::default());
    }

    #[test]
    fn example_file_matches_defaults() {
        let cfg = parse(include_str!("../../dist/risc95.toml.example")).unwrap();
        assert_eq!(cfg, WebConfig::default());
    }
}
