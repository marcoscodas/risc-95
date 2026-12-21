use risc95_client::keys as k;
use risc95_client::keys::Mods;
use risc95_client::{Event, KeyEvent, BTN_LEFT};
use risc95_commander::app::{key_rect, size_text, App, Effect, KEYS};
use risc95_commander::ops::{copy_name, rename, run_all, Kind};
use risc95_ui::theme::{dp, set_app_scale, Scale};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct Tmp(PathBuf);

impl Tmp {
    /// left/{docs/, a.txt, b.md, song.ogg}, right/{b.md}
    fn new(tag: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("risc95-commander-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("left/docs/inner")).expect("dirs");
        fs::create_dir_all(d.join("right")).expect("dirs");
        for (f, text) in [("left/a.txt", "a"), ("left/b.md", "new"), ("left/song.ogg", "la"), ("left/.secret", "s"), ("right/b.md", "old")] {
            fs::write(d.join(f), text).expect("file");
        }
        Tmp(d)
    }
    fn app(&self) -> App {
        App::new(&self.0.join("left"), &self.0.join("right"))
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn press(app: &mut App, sym: u32, text: &str) -> Option<Effect> {
    app.event(Event::Key(KeyEvent { sym, text: text.into(), mods: Mods::default(), repeat: false }))
}

fn f(app: &mut App, n: u8) -> Option<Effect> {
    let sym = KEYS.iter().find(|(num, ..)| *num == n).expect("key").1;
    press(app, sym, "")
}

fn finish(app: &mut App) {
    let t = Instant::now();
    while app.busy() {
        assert!(t.elapsed() < Duration::from_secs(10), "file work hangs");
        std::thread::sleep(Duration::from_millis(5));
        app.tick();
    }
}

fn names(app: &App, side: usize) -> Vec<&str> {
    app.panels[side].rows.iter().map(|r| r.name.as_str()).collect()
}

fn text(p: &Path) -> String {
    fs::read_to_string(p).expect("read")
}

#[test]
fn walks_folders_and_returns_to_where_it_was() {
    let t = Tmp::new("walk");
    let mut app = t.app();
    assert_eq!(names(&app, 0), ["..", "docs", "a.txt", "b.md", "song.ogg"]);
    press(&mut app, k::DOWN, "");
    assert_eq!(press(&mut app, k::RETURN, ""), None);
    assert_eq!(app.panels[0].dir, t.0.join("left/docs"));
    press(&mut app, k::BACKSPACE, "");
    assert_eq!(app.panels[0].row().map(|r| r.name.as_str()), Some("docs"));
    press(&mut app, u32::from(b's'), "s");
    assert_eq!(press(&mut app, k::RETURN, ""), Some(Effect::Open(t.0.join("left/song.ogg"))));
}

#[test]
fn copies_marked_files_and_never_overwrites() {
    let t = Tmp::new("copy");
    let mut app = t.app();
    app.panels[0].cur = 1;
    for _ in 0..3 {
        press(&mut app, 0x20, " ");
    }
    f(&mut app, 5);
    finish(&mut app);
    assert_eq!(text(&t.0.join("right/b.md")), "old");
    assert_eq!(names(&app, 1), ["..", "docs", "a.txt", "b.md"]);
    assert!(t.0.join("right/docs/inner").is_dir());
    assert_eq!(app.status, "Copied 2 items, skipped 1: b.md is already there.");
}

#[test]
fn moves_to_the_other_panel_but_not_into_itself() {
    let t = Tmp::new("move");
    let mut app = t.app();
    app.panels[0].cur = 2;
    f(&mut app, 6);
    finish(&mut app);
    assert!(!t.0.join("left/a.txt").exists());
    assert_eq!(text(&t.0.join("right/a.txt")), "a");
    let docs = t.0.join("left/docs");
    let msg = run_all(Kind::Move, &[docs.clone()], &docs.join("inner"));
    assert_eq!(msg, "Not done: docs cannot go inside itself.");
    assert!(docs.join("inner").is_dir());
}

#[test]
fn new_folder_and_rename_are_typed_in_place() {
    let t = Tmp::new("edit");
    let mut app = t.app();
    f(&mut app, 7);
    for c in ["m", "u", "s"] {
        press(&mut app, 0, c);
    }
    press(&mut app, k::RETURN, "");
    assert!(t.0.join("left/mus").is_dir());
    assert_eq!(app.panels[0].row().map(|r| r.name.as_str()), Some("mus"));
    f(&mut app, 2);
    press(&mut app, 0, "ic");
    press(&mut app, k::RETURN, "");
    assert!(t.0.join("left/music").is_dir());
    assert!(rename(&t.0.join("left/a.txt"), "b.md").is_err());
    assert!(rename(&t.0.join("left/a.txt"), "../x").is_err());
    assert_eq!(text(&t.0.join("left/b.md")), "new");
}

#[test]
fn copies_in_the_same_folder_get_a_new_name() {
    let t = Tmp::new("same");
    let a = t.0.join("left/a.txt");
    run_all(Kind::Copy, &[a.clone()], &t.0.join("left"));
    assert_eq!(text(&t.0.join("left/a (copy).txt")), "a");
    assert_eq!(copy_name(&a), t.0.join("left/a (copy 2).txt"));
}

#[test]
fn mouse_double_click_opens_and_key_bar_works() {
    let t = Tmp::new("mouse");
    let mut app = t.app();
    let l = app.layout(0).list;
    let click = |app: &mut App, x, y| {
        let e = app.event(Event::Button { x, y, button: BTN_LEFT, down: true });
        e.or(app.event(Event::Button { x, y, button: BTN_LEFT, down: false }))
    };
    let row = |i: i32| l.y + 2 + i * 18 + 9;
    assert_eq!(click(&mut app, l.x + 30, row(3)), None);
    assert_eq!(click(&mut app, l.x + 30, row(3)), Some(Effect::Open(t.0.join("left/b.md"))));
    let (w, h) = app.size();
    let edit = key_rect(w, h, 2);
    assert_eq!(click(&mut app, edit.x + 5, edit.y + 5), Some(Effect::Edit(t.0.join("left/b.md"))));
    let right = app.layout(1).list;
    click(&mut app, right.x + 30, right.y + 5);
    assert_eq!(app.active, 1);
}

#[test]
fn sizes_read_well() {
    let cases = [(0, "0 B"), (1023, "1023 B"), (1536, "1.5 KB"), (20 << 10, "20 KB"), (1023 << 10, "1.0 MB"), (5 << 30, "5.0 GB")];
    for (n, want) in cases {
        assert_eq!(size_text(n), want);
    }
}

#[test]
fn rows_and_keys_are_hit_at_every_scale() {
    let t = Tmp::new("scale");
    for height in [768, 1080, 1440] {
        set_app_scale(Scale::for_screen(height));
        let mut app = t.app();
        let l = app.layout(0).list;
        let y = l.y + 2 + 3 * dp(18) + dp(9);
        app.event(Event::Button { x: l.x + 30, y, button: BTN_LEFT, down: true });
        assert_eq!(app.panels[0].row().map(|r| r.name.as_str()), Some("b.md"));
        let (w, h) = app.size();
        assert!((0..KEYS.len()).all(|i| key_rect(w, h, i).right() <= w && key_rect(w, h, i).bottom() <= h));
        let out = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/target-snapshots"));
        fs::create_dir_all(&out).expect("dir");
        app.render().save_png(out.join(format!("files-{height}.png"))).expect("png");
    }
}

#[test]
fn snapshot() {
    let t = Tmp::new("snap");
    for i in 0..30 {
        fs::write(t.0.join(format!("right/photo-{i:02}.jpg")), vec![0; 40_000 * (i + 1)]).expect("file");
    }
    let mut app = t.app();
    app.panels[0].cur = 2;
    press(&mut app, 0x20, " ");
    press(&mut app, 0x20, " ");
    let out = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/target-snapshots"));
    fs::create_dir_all(&out).expect("dir");
    app.render().save_png(out.join("files.png")).expect("png");
    f(&mut app, 7);
    app.render().save_png(out.join("files-new-folder.png")).expect("png");
}