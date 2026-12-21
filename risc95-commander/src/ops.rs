//! File work: copy, move, trash, rename and new folder. Nothing here overwrites or erases a file.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Copy,
    Move,
    Trash,
}

impl Kind {
    pub fn doing(self) -> &'static str {
        match self {
            Kind::Copy => "Copying",
            Kind::Move => "Moving",
            Kind::Trash => "Deleting",
        }
    }

    fn done(self) -> &'static str {
        match self {
            Kind::Copy => "Copied",
            Kind::Move => "Moved",
            Kind::Trash => "Moved to the Trash:",
        }
    }
}

/// There is something at the path, even a broken link.
pub fn taken(p: &Path) -> bool {
    p.symlink_metadata().is_ok()
}

/// "name (copy).ext", "name (copy 2).ext"... in the same folder.
pub fn copy_name(src: &Path) -> PathBuf {
    let stem = src.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let ext = src.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let named = |n: usize| {
        let tag = if n == 1 { "copy".to_string() } else { format!("copy {n}") };
        src.with_file_name(format!("{stem} ({tag}){ext}"))
    };
    (1..).map(named).find(|p| !taken(p)).unwrap_or_else(|| src.to_path_buf())
}

fn run(program: &str, args: &[&str], paths: &[&Path]) -> Result<(), String> {
    let out = Command::new(program).args(args).arg("--").args(paths).stdin(Stdio::null()).output().map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    Err(err.lines().next().unwrap_or("failed").to_string())
}

fn inside_itself(src: &Path, to: &Path) -> bool {
    match (src.canonicalize(), to.canonicalize()) {
        (Ok(s), Ok(t)) => t.starts_with(s),
        _ => false,
    }
}

fn one(kind: Kind, src: &Path, to: &Path) -> Result<(), String> {
    if kind == Kind::Trash {
        return run("gio", &["trash"], &[src]);
    }
    let name = src.file_name().ok_or("no file name")?;
    if inside_itself(src, to) {
        return Err(format!("{} cannot go inside itself", name.to_string_lossy()));
    }
    let mut dst = to.join(name);
    if kind == Kind::Copy && src.parent() == Some(to) {
        dst = copy_name(src);
    }
    if taken(&dst) {
        return Err(format!("{} is already there", name.to_string_lossy()));
    }
    match kind {
        Kind::Copy => run("cp", &["-a", "-n", "-T"], &[src, &dst]),
        _ => run("mv", &["-n", "-T"], &[src, &dst]),
    }
}

/// Works through the files and sums up: "Copied 3 items." or what went wrong first.
pub fn run_all(kind: Kind, files: &[PathBuf], to: &Path) -> String {
    let errors: Vec<String> = files.iter().filter_map(|f| one(kind, f, to).err()).collect();
    let ok = files.len() - errors.len();
    let items = |n: usize| if n == 1 { "1 item".to_string() } else { format!("{n} items") };
    match errors.first() {
        None => format!("{} {}.", kind.done(), items(ok)),
        Some(e) if ok == 0 && errors.len() == 1 => format!("Not done: {e}."),
        Some(e) => format!("{} {}, skipped {}: {e}.", kind.done(), items(ok), errors.len()),
    }
}

/// File work on its own thread, so the window keeps answering.
pub struct Job {
    pub kind: Kind,
    done: Receiver<String>,
}

impl Job {
    pub fn start(kind: Kind, files: Vec<PathBuf>, to: PathBuf) -> Job {
        let (tx, done) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(run_all(kind, &files, &to));
        });
        Job { kind, done }
    }

    /// The summary, once the work is over.
    pub fn finished(&self) -> Option<String> {
        match self.done.try_recv() {
            Ok(msg) => Some(msg),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some("The file work stopped early.".into()),
        }
    }
}

/// Makes "New Folder" (or "New Folder 2"...) and returns its path.
pub fn new_folder(dir: &Path) -> std::io::Result<PathBuf> {
    let named = |n: usize| dir.join(if n == 1 { "New Folder".to_string() } else { format!("New Folder {n}") });
    let path = (1..).map(named).find(|p| !taken(p)).unwrap_or_else(|| named(1));
    std::fs::create_dir(&path)?;
    Ok(path)
}

pub fn rename(path: &Path, name: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." || name.contains('/') {
        return Err("That name cannot be used.".into());
    }
    let to = path.with_file_name(name);
    if to == path {
        return Ok(to);
    }
    if taken(&to) {
        return Err(format!("{name} is already there."));
    }
    std::fs::rename(path, &to).map_err(|e| format!("Not renamed: {e}"))?;
    Ok(to)
}