//! Minimal freedesktop .desktop parser for the start menu.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

const SHELL_NAME: &str = "RISC-95";

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DesktopEntry {
    pub id: String,
    pub name: String,
    /// Exec with the field codes (%f, %U and so on) removed.
    pub exec: String,
    pub icon: Option<String>,
    pub categories: Vec<String>,
    pub terminal: bool,
}

impl DesktopEntry {
    /// The command line to run. Terminal applications are wrapped as "terminal -e exec".
    pub fn command(&self, terminal: &str) -> String {
        if self.terminal {
            format!("{} -e {}", terminal, self.exec)
        } else {
            self.exec.clone()
        }
    }
}

/// Removes field codes from an Exec value; %% becomes %.
pub fn strip_field_codes(exec: &str) -> String {
    let mut out = String::new();
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        if chars.next() == Some('%') {
            out.push('%');
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Locale candidates from the environment, most specific first: pt_BR.UTF-8 gives pt_BR, pt.
pub fn locales_from_env() -> Vec<String> {
    let raw = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.is_empty())
        .unwrap_or_default();
    let base = raw.split(['.', '@']).next().unwrap_or("").to_string();
    if base.is_empty() || base == "C" || base == "POSIX" {
        return Vec::new();
    }
    let mut out = vec![base.clone()];
    if let Some((lang, _)) = base.split_once('_') {
        out.push(lang.to_string());
    }
    out
}

fn is_true(v: Option<&String>) -> bool {
    v.is_some_and(|s| s == "true")
}

fn list(v: Option<&String>) -> Vec<String> {
    v.map(|s| s.split(';').filter(|p| !p.is_empty()).map(str::to_string).collect()).unwrap_or_default()
}

/// Parses one file. Returns None when the entry should not appear in the menu.
pub fn parse(id: &str, content: &str, locales: &[String]) -> Option<DesktopEntry> {
    let mut keys: HashMap<String, String> = HashMap::new();
    let mut in_main = false;
    for line in content.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_main = line == "[Desktop Entry]";
            continue;
        }
        if !in_main || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            keys.entry(k.trim().to_string()).or_insert_with(|| v.trim().to_string());
        }
    }
    if keys.get("Type").map(String::as_str) != Some("Application") {
        return None;
    }
    if is_true(keys.get("NoDisplay")) || is_true(keys.get("Hidden")) {
        return None;
    }
    let only = list(keys.get("OnlyShowIn"));
    if !only.is_empty() && !only.iter().any(|s| s == SHELL_NAME) {
        return None;
    }
    if list(keys.get("NotShowIn")).iter().any(|s| s == SHELL_NAME) {
        return None;
    }
    let name = locales
        .iter()
        .find_map(|l| keys.get(&format!("Name[{l}]")))
        .or_else(|| keys.get("Name"))?
        .clone();
    let exec = strip_field_codes(keys.get("Exec")?);
    if name.is_empty() || exec.is_empty() {
        return None;
    }
    Some(DesktopEntry {
        id: id.to_string(),
        name,
        exec,
        icon: keys.get("Icon").filter(|s| !s.is_empty()).cloned(),
        categories: list(keys.get("Categories")),
        terminal: is_true(keys.get("Terminal")),
    })
}

/// Applications directories, user first so a user entry overrides a system one of the same id.
pub fn default_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        dirs.push(Path::new(&home).join(".local/share/applications"));
    }
    dirs.push(PathBuf::from("/usr/local/share/applications"));
    dirs.push(PathBuf::from("/usr/share/applications"));
    dirs
}

/// Loads every entry in the given directories, deduplicated by id, sorted by name.
pub fn load_all(dirs: &[PathBuf], locales: &[String]) -> Vec<DesktopEntry> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for dir in dirs {
        let Ok(rd) = fs::read_dir(dir) else { continue };
        let mut files: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
        files.sort();
        for path in files {
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Some(id) = path.file_name().and_then(|n| n.to_str()).map(str::to_string) else { continue };
            if !seen.insert(id.clone()) {
                continue;
            }
            let Ok(content) = fs::read_to_string(&path) else { continue };
            if let Some(entry) = parse(&id, &content, locales) {
                out.push(entry);
            }
        }
    }
    out.sort_by_key(|e| e.name.to_lowercase());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "[Desktop Entry]\nType=Application\nName=Files\nName[pt_BR]=Arquivos\nExec=thunar %U --flag 100%%\nIcon=thunar\nCategories=System;FileManager;\nTerminal=true\n\n[Desktop Action x]\nName=Other\nExec=nope\n";

    #[test]
    fn parses_fields() {
        let e = parse("files.desktop", SAMPLE, &[]).expect("entry");
        assert_eq!(e.name, "Files");
        assert_eq!(e.exec, "thunar --flag 100%");
        assert_eq!(e.icon.as_deref(), Some("thunar"));
        assert_eq!(e.categories, vec!["System", "FileManager"]);
        assert_eq!(e.command("foot"), "foot -e thunar --flag 100%");
    }

    #[test]
    fn localised_name() {
        let e = parse("f", SAMPLE, &["pt_BR".into(), "pt".into()]).expect("entry");
        assert_eq!(e.name, "Arquivos");
    }

    #[test]
    fn filters() {
        let hidden = "[Desktop Entry]\nType=Application\nName=A\nExec=a\nNoDisplay=true\n";
        assert!(parse("a", hidden, &[]).is_none());
        let only = "[Desktop Entry]\nType=Application\nName=A\nExec=a\nOnlyShowIn=GNOME;\n";
        assert!(parse("a", only, &[]).is_none());
        let ours = "[Desktop Entry]\nType=Application\nName=A\nExec=a\nOnlyShowIn=GNOME;RISC-95;\n";
        assert!(parse("a", ours, &[]).is_some());
        let link = "[Desktop Entry]\nType=Link\nName=A\nExec=a\n";
        assert!(parse("a", link, &[]).is_none());
    }
}
