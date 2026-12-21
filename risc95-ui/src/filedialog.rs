//! The file dialog the apps share: a folder list with a name field. Drawn inside the app's window.

use crate::text::{draw, draw_bold, fit, line_height, measure, measure_bold};
use crate::theme::*;
use crate::widgets::{bevel_rect, button, fill_rect, gradient_h, sunken_field, Bevel, Rect};
use crate::Pixmap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Purpose {
    Open,
    SaveAs,
    ExportText,
    ExportHtml,
    Picture,
}

impl Purpose {
    pub fn title(self) -> &'static str {
        match self {
            Purpose::Open => "Open",
            Purpose::SaveAs => "Save As",
            Purpose::ExportText => "Export as Text",
            Purpose::ExportHtml => "Export as HTML",
            Purpose::Picture => "Choose a Picture",
        }
    }

    pub fn exts(self) -> &'static [&'static str] {
        match self {
            Purpose::Open | Purpose::SaveAs => &["md", "markdown", "txt"],
            Purpose::ExportText => &["txt"],
            Purpose::ExportHtml => &["html"],
            Purpose::Picture => &["png", "jpg", "jpeg"],
        }
    }

    pub fn ok_label(self) -> &'static str {
        if self.is_open() { "Open" } else { "Save" }
    }

    /// Picks an existing file, rather than naming one to write.
    pub fn is_open(self) -> bool {
        matches!(self, Purpose::Open | Purpose::Picture)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
}

pub struct FileDialog {
    pub purpose: Purpose,
    pub dir: PathBuf,
    pub entries: Vec<Entry>,
    pub scroll: usize,
    pub sel: Option<usize>,
    pub name: String,
    /// The name is a suggestion: the first typed character replaces it.
    pub fresh: bool,
}

pub fn list_dir(dir: &Path, exts: &[&str]) -> Vec<Entry> {
    let mut out: Vec<Entry> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let is_dir = e.path().is_dir();
            let ext_ok = Path::new(&name).extension().and_then(|x| x.to_str()).is_some_and(|x| exts.contains(&x.to_lowercase().as_str()));
            (!name.starts_with('.') && (is_dir || ext_ok)).then_some(Entry { name, dir: is_dir })
        })
        .collect();
    out.sort_by(|a, b| b.dir.cmp(&a.dir).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

impl FileDialog {
    pub fn new(purpose: Purpose, dir: PathBuf, name: String) -> FileDialog {
        let entries = list_dir(&dir, purpose.exts());
        let fresh = !name.is_empty();
        FileDialog { purpose, dir, entries, scroll: 0, sel: None, name, fresh }
    }

    pub fn go(&mut self, dir: PathBuf) {
        self.entries = list_dir(&dir, self.purpose.exts());
        self.dir = dir;
        self.scroll = 0;
        self.sel = None;
    }

    pub fn go_up(&mut self) {
        if let Some(p) = self.dir.parent() {
            self.go(p.to_path_buf());
        }
    }

    /// Opens the entry if it is a folder; a file fills the name field. Returns true for a file.
    pub fn activate(&mut self, i: usize) -> bool {
        let Some(e) = self.entries.get(i).cloned() else { return false };
        if e.dir {
            self.go(self.dir.join(e.name));
            false
        } else {
            self.name = e.name;
            self.fresh = false;
            self.sel = Some(i);
            true
        }
    }

    pub fn step(&mut self, delta: isize) {
        if self.entries.is_empty() {
            return;
        }
        let n = self.entries.len() as isize;
        let i = (self.sel.map_or(if delta > 0 { -1 } else { n }, |s| s as isize) + delta).clamp(0, n - 1) as usize;
        self.sel = Some(i);
        if !self.entries[i].dir {
            self.name = self.entries[i].name.clone();
            self.fresh = false;
        }
        let rows = list_rows();
        if i < self.scroll {
            self.scroll = i;
        } else if i >= self.scroll + rows {
            self.scroll = i + 1 - rows;
        }
    }

    pub fn scroll_by(&mut self, d: isize) {
        let max = self.entries.len().saturating_sub(list_rows());
        self.scroll = (self.scroll as isize + d).clamp(0, max as isize) as usize;
    }

    /// The path the name field points at, with the default extension added when it has none.
    pub fn target(&self) -> Option<PathBuf> {
        let name = self.name.trim();
        if name.is_empty() || name.contains('/') {
            return None;
        }
        let mut path = self.dir.join(name);
        if path.extension().is_none() && !self.purpose.is_open() {
            path.set_extension(self.purpose.exts()[0]);
        }
        Some(path)
    }
}

const ROW_H: i32 = 18;
const LIST_ROWS: usize = 12;

pub fn list_rows() -> usize {
    LIST_ROWS
}

pub struct DialogLayout {
    pub frame: Rect,
    pub title: Rect,
    pub path: Rect,
    pub up: Rect,
    pub list: Rect,
    pub name: Rect,
    pub ok: Rect,
    pub cancel: Rect,
}

pub fn dialog_layout(w: i32, h: i32) -> DialogLayout {
    let row = dp(24);
    let list_h = LIST_ROWS as i32 * dp(ROW_H) + 4;
    let (fw, fh) = (dp(480), dp(TITLE_HEIGHT + 8 + 6 + 10 + 12) + 2 * row + list_h);
    let frame = Rect::new((w - fw) / 2, ((h - fh) / 2).max(0), fw, fh);
    let inner = frame.inset(dp(6));
    let title = Rect::new(inner.x, inner.y, inner.w, dp(TITLE_HEIGHT));
    let path = Rect::new(inner.x + dp(34), title.bottom() + dp(8), inner.w - dp(34), row);
    let up = Rect::new(inner.x, path.y, dp(30), row);
    let list = Rect::new(inner.x, path.bottom() + dp(6), inner.w, list_h);
    let name = Rect::new(inner.x, list.bottom() + dp(10), inner.w - dp(180), row);
    let cancel = Rect::new(inner.right() - dp(84), name.y, dp(84), row);
    let ok = Rect::new(cancel.x - dp(90), name.y, dp(84), row);
    DialogLayout { frame, title, path, up, list, name, ok, cancel }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DialogHit {
    Entry(usize),
    Up,
    Name,
    Ok,
    Cancel,
    Inside,
    Outside,
}

pub fn dialog_hit(d: &FileDialog, w: i32, h: i32, x: i32, y: i32) -> DialogHit {
    let l = dialog_layout(w, h);
    if !l.frame.contains(x, y) {
        return DialogHit::Outside;
    }
    if l.up.contains(x, y) {
        return DialogHit::Up;
    }
    if l.ok.contains(x, y) {
        return DialogHit::Ok;
    }
    if l.cancel.contains(x, y) {
        return DialogHit::Cancel;
    }
    if l.name.contains(x, y) {
        return DialogHit::Name;
    }
    if l.list.inset(2).contains(x, y) {
        let i = d.scroll + ((y - l.list.y - 2) / dp(ROW_H)) as usize;
        if i < d.entries.len() {
            return DialogHit::Entry(i);
        }
    }
    DialogHit::Inside
}

/// Where text goes to sit in the middle of r.
fn text_y(r: Rect) -> i32 {
    r.y + (r.h - line_height(app_font())) / 2
}

pub fn title_bar(pm: &mut Pixmap, r: Rect, text: &str) {
    gradient_h(pm, r, TITLE_FROM, TITLE_TO);
    draw_bold(pm, r.x + dp(8), text_y(r), text, app_font(), TITLE_TEXT);
}

pub fn draw_file_dialog(pm: &mut Pixmap, d: &FileDialog, w: i32, h: i32) {
    let l = dialog_layout(w, h);
    let size = app_font();
    fill_rect(pm, l.frame, FACE);
    bevel_rect(pm, l.frame, Bevel::Raised);
    title_bar(pm, l.title, d.purpose.title());
    button(pm, l.up, false);
    draw_bold(pm, l.up.x + (l.up.w - measure_bold("..", size)) / 2, text_y(l.up), "..", size, TEXT);
    sunken_field(pm, l.path, FIELD);
    let dir = d.dir.to_string_lossy();
    draw(pm, l.path.x + dp(6), text_y(l.path), &fit(&dir, size, false, l.path.w - dp(12)), size, TEXT);
    sunken_field(pm, l.list, FIELD);
    for (n, e) in d.entries.iter().enumerate().skip(d.scroll).take(LIST_ROWS) {
        let row = Rect::new(l.list.x + 2, l.list.y + 2 + (n - d.scroll) as i32 * dp(ROW_H), l.list.w - 4, dp(ROW_H));
        let on = d.sel == Some(n);
        if on {
            fill_rect(pm, row, SELECT);
        }
        let fg = if on { SELECT_TEXT } else { TEXT };
        let label = if e.dir { format!("{}/", e.name) } else { e.name.clone() };
        let shown = fit(&label, size, e.dir, l.list.w - dp(24));
        let put = if e.dir { draw_bold } else { draw };
        put(pm, row.x + dp(6), text_y(row), &shown, size, fg);
    }
    if d.entries.is_empty() {
        draw(pm, l.list.x + dp(8), l.list.y + dp(6), "(nothing here)", size, TEXT_DIM);
    }
    draw_name(pm, d, l.name);
    for (r, label) in [(l.ok, d.purpose.ok_label()), (l.cancel, "Cancel")] {
        button(pm, r, false);
        draw(pm, r.x + (r.w - measure(label, size)) / 2, text_y(r), label, size, TEXT);
    }
}

fn draw_name(pm: &mut Pixmap, d: &FileDialog, r: Rect) {
    let size = app_font();
    sunken_field(pm, r, FIELD);
    let shown = fit(&d.name, size, false, r.w - dp(20));
    let tw = measure(&shown, size);
    let (x, mark) = (r.x + dp(6), Rect::new(r.x + dp(6), r.y + dp(4), dp(1), r.h - dp(8)));
    if d.fresh {
        fill_rect(pm, Rect::new(x - 1, mark.y, tw + 2, mark.h), SELECT);
    }
    draw(pm, x, text_y(r), &shown, size, if d.fresh { SELECT_TEXT } else { TEXT });
    // Pictures are picked from the list, not typed, so no caret there.
    if !d.fresh && d.purpose != Purpose::Picture {
        fill_rect(pm, mark.translate(tw, 0), TEXT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_hit_testing_and_navigation() {
        let dir = std::env::temp_dir().join(format!("bw-dialog-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).expect("dir");
        std::fs::write(dir.join("a.md"), "x").expect("file");
        std::fs::write(dir.join("b.txt"), "x").expect("file");
        std::fs::write(dir.join("c.png"), "x").expect("file");
        let mut d = FileDialog::new(Purpose::Open, dir.clone(), String::new());
        let names: Vec<_> = d.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["sub", "a.md", "b.txt"]);
        let l = dialog_layout(900, 640);
        assert_eq!(dialog_hit(&d, 900, 640, l.list.x + 20, l.list.y + 4), DialogHit::Entry(0));
        assert_eq!(dialog_hit(&d, 900, 640, l.list.x + 20, l.list.y + 4 + 18 * 2), DialogHit::Entry(2));
        assert_eq!(dialog_hit(&d, 900, 640, l.list.x + 20, l.list.y + 4 + 18 * 5), DialogHit::Inside);
        assert_eq!(dialog_hit(&d, 900, 640, l.ok.x + 5, l.ok.y + 5), DialogHit::Ok);
        assert_eq!(dialog_hit(&d, 900, 640, l.cancel.x + 5, l.cancel.y + 5), DialogHit::Cancel);
        assert_eq!(dialog_hit(&d, 900, 640, l.up.x + 5, l.up.y + 5), DialogHit::Up);
        assert_eq!(dialog_hit(&d, 900, 640, l.name.x + 5, l.name.y + 5), DialogHit::Name);
        assert_eq!(dialog_hit(&d, 900, 640, 2, 2), DialogHit::Outside);
        assert!(d.activate(1));
        assert_eq!(d.target(), Some(dir.join("a.md")));
        assert!(!d.activate(0));
        assert_eq!(d.dir, dir.join("sub"));
        d.go_up();
        assert_eq!(d.dir, dir);
        let mut save = FileDialog::new(Purpose::ExportHtml, dir.clone(), "note".into());
        assert_eq!(save.target(), Some(dir.join("note.html")));
        save.name = "a/b".into();
        assert_eq!(save.target(), None);
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn picture_dialog_lists_pictures_only() {
        let dir = std::env::temp_dir().join(format!("r95-pictures-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        for f in ["a.PNG", "b.jpeg", "c.md"] {
            std::fs::write(dir.join(f), "x").expect("file");
        }
        let mut d = FileDialog::new(Purpose::Picture, dir.clone(), String::new());
        assert_eq!(d.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["a.PNG", "b.jpeg"]);
        assert!(d.activate(1));
        assert_eq!(d.target(), Some(dir.join("b.jpeg")));
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }
}
