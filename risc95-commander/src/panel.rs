//! One panel: a folder's rows, the cursor and the marked files.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub path: PathBuf,
    pub name: String,
    pub dir: bool,
    /// The ".." row.
    pub up: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

pub struct Panel {
    pub dir: PathBuf,
    pub rows: Vec<Row>,
    pub cur: usize,
    pub top: usize,
    pub marked: HashSet<PathBuf>,
    seen: Option<SystemTime>,
}

fn folder_time(dir: &Path) -> Option<SystemTime> {
    std::fs::metadata(dir).and_then(|m| m.modified()).ok()
}

/// The ".." row, then folders, then files, each by name.
fn read_rows(dir: &Path, hidden: bool) -> std::io::Result<Vec<Row>> {
    let mut rows = Vec::new();
    for e in std::fs::read_dir(dir)?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') && !hidden {
            continue;
        }
        let path = e.path();
        let meta = std::fs::metadata(&path).ok();
        rows.push(Row {
            dir: meta.as_ref().is_some_and(|m| m.is_dir()),
            size: meta.as_ref().map_or(0, |m| m.len()),
            modified: meta.and_then(|m| m.modified().ok()),
            up: false,
            name,
            path,
        });
    }
    rows.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    if let Some(p) = dir.parent() {
        rows.insert(0, Row { path: p.to_path_buf(), name: "..".into(), dir: true, up: true, size: 0, modified: None });
    }
    Ok(rows)
}

impl Panel {
    /// Opens the folder, or the nearest one above it that can be read.
    pub fn new(dir: &Path, hidden: bool) -> Panel {
        let mut p = Panel { dir: "/".into(), rows: Vec::new(), cur: 0, top: 0, marked: HashSet::new(), seen: None };
        for d in dir.ancestors() {
            if p.enter(d, hidden).is_ok() {
                break;
            }
        }
        p
    }

    /// Shows another folder. On error the panel stays where it is.
    pub fn enter(&mut self, dir: &Path, hidden: bool) -> std::io::Result<()> {
        let rows = read_rows(dir, hidden)?;
        let came_from = std::mem::replace(&mut self.dir, dir.to_path_buf());
        self.rows = rows;
        self.seen = folder_time(dir);
        self.marked.clear();
        self.top = 0;
        self.cur = 0;
        self.point_at(&came_from);
        Ok(())
    }

    /// Reads the folder again, keeping the cursor and marks on the files that are still there.
    pub fn refresh(&mut self, hidden: bool) {
        let at = self.row().map(|r| r.path.clone());
        self.seen = folder_time(&self.dir);
        self.rows = read_rows(&self.dir, hidden).unwrap_or_default();
        let rows = &self.rows;
        self.marked.retain(|m| rows.iter().any(|r| r.path == *m));
        self.cur = self.cur.min(self.rows.len().saturating_sub(1));
        if let Some(p) = at {
            self.point_at(&p);
        }
    }

    pub fn changed_on_disk(&self) -> bool {
        folder_time(&self.dir) != self.seen
    }

    pub fn row(&self) -> Option<&Row> {
        self.rows.get(self.cur)
    }

    pub fn point_at(&mut self, path: &Path) {
        if let Some(i) = self.rows.iter().position(|r| !r.up && r.path == path) {
            self.cur = i;
        }
    }

    pub fn step(&mut self, delta: isize) {
        let last = self.rows.len().saturating_sub(1) as isize;
        self.cur = (self.cur as isize + delta).clamp(0, last) as usize;
    }

    /// Scrolls just enough to show the cursor.
    pub fn reveal(&mut self, visible: usize) {
        let visible = visible.max(1);
        self.top = self.top.clamp((self.cur + 1).saturating_sub(visible), self.cur);
        self.top = self.top.min(self.rows.len().saturating_sub(visible));
    }

    pub fn scroll(&mut self, delta: isize, visible: usize) {
        let max = self.rows.len().saturating_sub(visible) as isize;
        self.top = (self.top as isize + delta).clamp(0, max) as usize;
    }

    pub fn toggle_mark(&mut self) {
        if let Some(r) = self.rows.get(self.cur).filter(|r| !r.up) {
            let p = r.path.clone();
            if !self.marked.remove(&p) {
                self.marked.insert(p);
            }
        }
    }

    /// What a command works on: the marked files in list order, else the one under the cursor.
    pub fn targets(&self) -> Vec<PathBuf> {
        let marked: Vec<_> = self.rows.iter().filter(|r| self.marked.contains(&r.path)).map(|r| r.path.clone()).collect();
        if !marked.is_empty() {
            return marked;
        }
        self.row().filter(|r| !r.up).map(|r| r.path.clone()).into_iter().collect()
    }
}