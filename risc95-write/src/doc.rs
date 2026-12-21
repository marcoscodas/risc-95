//! The text being edited: a rope, a selection and an undo history.

use ropey::Rope;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Typing,
    Deleting,
    Other,
}

#[derive(Clone, Debug)]
struct Edit {
    at: usize,
    removed: String,
    inserted: String,
}

#[derive(Clone, Debug)]
struct Group {
    edits: Vec<Edit>,
    kind: Kind,
    before: (usize, usize),
    after: (usize, usize),
}

pub struct Doc {
    pub rope: Rope,
    /// The fixed end of the selection; the caret is at head.
    pub anchor: usize,
    pub head: usize,
    pub path: Option<PathBuf>,
    undo: Vec<Group>,
    redo: Vec<Group>,
    open_run: bool,
    rev: u64,
    clean: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Prefix {
    Bullet,
    Number,
    Quote,
}

/// Bytes taken by the line's prefix of this kind (0 when it has none).
pub fn prefix_len(line: &str, kind: Prefix) -> usize {
    match kind {
        Prefix::Bullet => ["- ", "* ", "+ "].iter().find(|p| line.starts_with(**p)).map_or(0, |p| p.len()),
        Prefix::Quote => if line.starts_with("> ") { 2 } else { 0 },
        Prefix::Number => {
            let digits = line.bytes().take_while(u8::is_ascii_digit).count();
            if digits > 0 && line[digits..].starts_with(". ") { digits + 2 } else { 0 }
        }
    }
}

pub fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Doc {
    pub fn new() -> Doc {
        Doc::from_text("")
    }

    pub fn from_text(text: &str) -> Doc {
        Doc { rope: Rope::from_str(text), anchor: 0, head: 0, path: None, undo: vec![], redo: vec![], open_run: false, rev: 0, clean: 0 }
    }

    pub fn len(&self) -> usize {
        self.rope.len_chars()
    }

    pub fn is_empty(&self) -> bool {
        self.rope.len_chars() == 0
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    pub fn is_modified(&self) -> bool {
        self.rev != self.clean
    }

    pub fn mark_saved(&mut self) {
        self.clean = self.rev;
    }

    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    pub fn selection(&self) -> (usize, usize) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }

    pub fn has_selection(&self) -> bool {
        self.anchor != self.head
    }

    pub fn selected_text(&self) -> String {
        let (a, b) = self.selection();
        self.rope.slice(a..b).to_string()
    }

    /// Ends the current typing run so the next edit starts a new undo step.
    pub fn seal(&mut self) {
        self.open_run = false;
    }

    pub fn move_to(&mut self, pos: usize, extend: bool) {
        self.head = pos.min(self.len());
        if !extend {
            self.anchor = self.head;
        }
        self.seal();
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.head = self.len();
        self.seal();
    }

    fn apply(&mut self, at: usize, remove: usize, insert: &str) -> Edit {
        let removed = self.rope.slice(at..at + remove).to_string();
        if remove > 0 {
            self.rope.remove(at..at + remove);
        }
        if !insert.is_empty() {
            self.rope.insert(at, insert);
        }
        self.rev += 1;
        Edit { at, removed, inserted: insert.to_string() }
    }

    fn record(&mut self, edit: Edit, kind: Kind, before: (usize, usize)) {
        self.redo.clear();
        let after = (self.anchor, self.head);
        match self.undo.last_mut() {
            Some(g) if self.open_run && g.kind == kind && kind != Kind::Other => {
                g.edits.push(edit);
                g.after = after;
            }
            _ => self.undo.push(Group { edits: vec![edit], kind, before, after }),
        }
        self.open_run = kind != Kind::Other;
    }

    fn replace(&mut self, from: usize, to: usize, text: &str, kind: Kind) {
        let before = (self.anchor, self.head);
        let edit = self.apply(from, to - from, text);
        self.head = from + text.chars().count();
        self.anchor = self.head;
        self.record(edit, kind, before);
    }

    /// Typed or pasted text replaces the selection.
    pub fn insert(&mut self, text: &str) {
        let (a, b) = self.selection();
        let kind = if text.chars().count() == 1 && text != "\n" && a == b { Kind::Typing } else { Kind::Other };
        if kind == Kind::Typing && a != self.head {
            self.seal();
        }
        self.replace(a, b, text, kind);
    }

    pub fn backspace(&mut self) {
        let (a, b) = self.selection();
        if a != b {
            return self.replace(a, b, "", Kind::Other);
        }
        if a > 0 {
            self.replace(a - 1, a, "", Kind::Deleting);
        }
    }

    pub fn delete_forward(&mut self) {
        let (a, b) = self.selection();
        if a != b {
            return self.replace(a, b, "", Kind::Other);
        }
        if a < self.len() {
            self.replace(a, a + 1, "", Kind::Other);
        }
    }

    pub fn delete_selection(&mut self) {
        let (a, b) = self.selection();
        if a != b {
            self.replace(a, b, "", Kind::Other);
        }
    }

    /// Wraps the selection in a marker pair (bold, italic, code). With no selection the caret ends between them.
    pub fn wrap(&mut self, open: &str, close: &str) {
        let (a, b) = self.selection();
        let inner = self.rope.slice(a..b).to_string();
        self.replace(a, b, &format!("{open}{inner}{close}"), Kind::Other);
        if a == b {
            self.head -= close.chars().count();
        } else {
            self.anchor = a + open.chars().count();
            self.head = self.anchor + inner.chars().count();
        }
        if a == b {
            self.anchor = self.head;
        }
    }

    /// Sets the heading level of the caret's line (0 removes it).
    pub fn set_heading(&mut self, level: usize) {
        let line = self.rope.char_to_line(self.head);
        let start = self.rope.line_to_char(line);
        let text: Vec<char> = self.rope.line(line).chars().collect();
        let hashes = text.iter().take_while(|&&c| c == '#').count();
        let old = if hashes > 0 && text.get(hashes) == Some(&' ') { hashes + 1 } else { 0 };
        let same = old > 0 && old - 1 == level;
        let new = if level == 0 || same { String::new() } else { format!("{} ", "#".repeat(level)) };
        let (anchor, head) = (self.anchor as isize, self.head as isize);
        let delta = new.chars().count() as isize - old as isize;
        self.replace(start, start + old, &new, Kind::Other);
        let fix = |p: isize| (if p >= start as isize { (p + delta).max(start as isize) } else { p }) as usize;
        self.anchor = fix(anchor);
        self.head = fix(head);
    }

pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Adds the list or quote prefix to every selected line (the caret's line with no selection),
    /// or removes it when all of them already have it.
    pub fn toggle_prefix(&mut self, kind: Prefix) {
        let (a, b) = self.selection();
        let first = self.rope.char_to_line(a);
        let mut last = self.rope.char_to_line(b);
        if b > a && last > first && self.rope.line_to_char(last) == b {
            last -= 1;
        }
        let start = self.rope.line_to_char(first);
        let end = self.line_bounds(self.rope.line_to_char(last)).1;
        let old = self.rope.slice(start..end).to_string();
        let lines: Vec<&str> = old.split('\n').collect();
        let several = lines.len() > 1;
        let live = |l: &str| !several || !l.trim().is_empty();
        let all_have = lines.iter().filter(|l| live(l)).all(|l| prefix_len(l, kind) > 0);
        let mut n = 0;
        let new: Vec<String> = lines
            .iter()
            .map(|l| {
                let body = &l[prefix_len(l, kind)..];
                if !live(l) || all_have {
                    return if all_have { body.to_string() } else { l.to_string() };
                }
                n += 1;
                match kind {
                    Prefix::Bullet => format!("- {body}"),
                    Prefix::Number => format!("{n}. {body}"),
                    Prefix::Quote => format!("> {body}"),
                }
            })
            .collect();
        let new = new.join("\n");
        let delta = new.chars().count() as isize - old.chars().count() as isize;
        let head = self.head as isize;
        self.replace(start, end, &new, Kind::Other);
        if a == b {
            self.head = (head + delta).max(start as isize) as usize;
            self.anchor = self.head;
        } else {
            self.anchor = start;
            self.head = start + new.chars().count();
        }
    }

    fn restore(&mut self, edits: &[Edit], reverse: bool) {
        let list: Vec<&Edit> = if reverse { edits.iter().rev().collect() } else { edits.iter().collect() };
        for e in list {
            if reverse {
                let n = e.inserted.chars().count();
                self.apply(e.at, n, &e.removed);
            } else {
                let n = e.removed.chars().count();
                self.apply(e.at, n, &e.inserted);
            }
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(g) = self.undo.pop() else { return false };
        self.restore(&g.edits, true);
        (self.anchor, self.head) = g.before;
        self.redo.push(g);
        self.open_run = false;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(g) = self.redo.pop() else { return false };
        self.restore(&g.edits, false);
        (self.anchor, self.head) = g.after;
        self.undo.push(g);
        self.open_run = false;
        true
    }

    pub fn word_left(&self, mut p: usize) -> usize {
        while p > 0 && !is_word(self.rope.char(p - 1)) {
            p -= 1;
        }
        while p > 0 && is_word(self.rope.char(p - 1)) {
            p -= 1;
        }
        p
    }

    pub fn word_right(&self, mut p: usize) -> usize {
        let n = self.len();
        while p < n && !is_word(self.rope.char(p)) {
            p += 1;
        }
        while p < n && is_word(self.rope.char(p)) {
            p += 1;
        }
        p
    }

    /// Paragraph (line) start and end, without the newline.
    pub fn line_bounds(&self, p: usize) -> (usize, usize) {
        let l = self.rope.char_to_line(p.min(self.len()));
        let s = self.rope.line_to_char(l);
        let mut e = s + self.rope.line(l).len_chars();
        if e > s && self.rope.char(e - 1) == '\n' {
            e -= 1;
        }
        (s, e)
    }

    pub fn word_count(&self) -> usize {
        let mut n = 0;
        let mut inside = false;
        for c in self.rope.chars() {
            let w = !c.is_whitespace();
            n += (w && !inside) as usize;
            inside = w;
        }
        n
    }
}

impl Default for Doc {
    fn default() -> Self {
        Doc::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(d: &mut Doc, s: &str) {
        for c in s.chars() {
            d.insert(&c.to_string());
        }
    }

    #[test]
    fn typing_is_one_undo_step() {
        let mut d = Doc::new();
        typed(&mut d, "hello");
        d.seal();
        typed(&mut d, " world");
        assert_eq!(d.text(), "hello world");
        assert!(d.undo());
        assert_eq!(d.text(), "hello");
        assert!(d.undo());
        assert_eq!(d.text(), "");
        assert!(!d.undo());
        assert!(d.redo() && d.redo());
        assert_eq!(d.text(), "hello world");
        assert_eq!(d.head, 11);
    }

    #[test]
    fn newline_and_replace_selection() {
        let mut d = Doc::from_text("abc def");
        d.move_to(0, false);
        d.move_to(3, true);
        d.insert("X");
        assert_eq!(d.text(), "X def");
        d.undo();
        assert_eq!(d.text(), "abc def");
        assert_eq!(d.selection(), (0, 3));
    }

    #[test]
    fn backspace_run_undoes_together() {
        let mut d = Doc::from_text("abcd");
        d.move_to(4, false);
        d.backspace();
        d.backspace();
        assert_eq!(d.text(), "ab");
        d.undo();
        assert_eq!(d.text(), "abcd");
        d.redo();
        d.delete_forward();
        d.move_to(0, false);
        d.delete_forward();
        assert_eq!(d.text(), "b");
    }

    #[test]
    fn modified_flag_and_redo_clears_on_edit() {
        let mut d = Doc::new();
        assert!(!d.is_modified());
        d.insert("a");
        assert!(d.is_modified());
        d.mark_saved();
        assert!(!d.is_modified());
        d.undo();
        assert!(d.is_modified());
        d.insert("b");
        assert!(!d.redo());
    }

    #[test]
    fn words_and_counts() {
        let mut d = Doc::from_text("one two_x  three, four");
        assert_eq!(d.word_right(0), 3);
        assert_eq!(d.word_right(3), 9);
        assert_eq!(d.word_left(22), 18);
        assert_eq!(d.word_left(18), 11);
        assert_eq!(d.word_count(), 4);
        d.move_to(5, false);
        assert_eq!(d.line_bounds(5), (0, 22));
    }

    #[test]
    fn wrap_and_heading() {
        let mut d = Doc::from_text("hello world");
        d.move_to(6, false);
        d.move_to(11, true);
        d.wrap("**", "**");
        assert_eq!(d.text(), "hello **world**");
        assert_eq!(d.selected_text(), "world");
        d.move_to(0, false);
        d.set_heading(2);
        assert_eq!(d.text(), "## hello **world**");
        d.set_heading(1);
        assert_eq!(d.text(), "# hello **world**");
        d.set_heading(1);
        assert_eq!(d.text(), "hello **world**");
        let mut e = Doc::new();
        e.wrap("*", "*");
        assert_eq!((e.text().as_str(), e.head), ("**", 1));
    }

    #[test]
    fn prefix_toggles_on_one_and_many_lines() {
        let mut d = Doc::from_text("one\ntwo\n\nthree");
        d.move_to(1, false);
        d.toggle_prefix(Prefix::Bullet);
        assert_eq!(d.text(), "- one\ntwo\n\nthree");
        assert_eq!(d.head, 3);
        d.toggle_prefix(Prefix::Bullet);
        assert_eq!(d.text(), "one\ntwo\n\nthree");
        d.select_all();
        d.toggle_prefix(Prefix::Number);
        assert_eq!(d.text(), "1. one\n2. two\n\n3. three");
        d.toggle_prefix(Prefix::Number);
        assert_eq!(d.text(), "one\ntwo\n\nthree");
        d.move_to(0, false);
        d.move_to(8, true);
        d.toggle_prefix(Prefix::Quote);
        assert_eq!(d.text(), "> one\n> two\n\nthree");
        d.undo();
        assert_eq!(d.text(), "one\ntwo\n\nthree");
    }

    #[test]
    fn prefix_skips_line_the_selection_only_touches_at_its_start() {
        let mut d = Doc::from_text("a\nb\nc");
        d.move_to(0, false);
        d.move_to(4, true);
        d.toggle_prefix(Prefix::Bullet);
        assert_eq!(d.text(), "- a\n- b\nc");
    }
}
