use risc95_client::keys::{self as k, Mods};
use risc95_client::{Event, KeyEvent};
use risc95_write::app::{App, Effect};
use risc95_write::chrome::{Cmd, Purpose};
use risc95_write::layout::Mode;
use std::path::PathBuf;
use std::time::Instant;

const SAMPLE: &str = "# The Long Road\n\nIt was a **quiet** morning when the *first* letter arrived, tucked under the door with a [map](http://example.org/map) and a line of `code` that nobody could explain. The kettle was already on, and the window looked over a garden that had seen better years.\n\n## Second thoughts\n\n- tea, then toast\n- write a page\n- walk to the harbour\n\n> A page a day is a book a year.\n\n```\nlet x = 1;\n```\n\nThe end of the draft, or perhaps only the start of it.\n";

fn out_dir() -> PathBuf {
    let d = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/target-snapshots"));
    std::fs::create_dir_all(&d).expect("snapshot dir");
    d
}

fn key(sym: u32, text: &str, ctrl: bool, shift: bool) -> Event {
    Event::Key(KeyEvent { sym, text: text.into(), mods: Mods { ctrl, shift, alt: false }, repeat: false })
}

fn type_str(app: &mut App, s: &str) {
    for c in s.chars() {
        let ev = if c == '\n' { key(k::RETURN, "\n", false, false) } else { key(c as u32, &c.to_string(), false, false) };
        app.event(ev);
    }
}

fn chord(app: &mut App, c: char) -> Vec<Effect> {
    app.event(key(c as u32, "", true, false))
}

fn app_with(text: &str) -> App {
    let mut app = App::new(900, 640, None);
    app.insert_text(text);
    app.doc.move_to(0, false);
    app.idle();
    app
}

fn snapshot(app: &mut App, name: &str) {
    app.render();
    app.pixmap().save_png(out_dir().join(name)).expect("png");
}

#[test]
fn snapshots_of_each_view() {
    let mut app = app_with(SAMPLE);
    app.doc.move_to(60, false);
    app.doc.move_to(75, true);
    snapshot(&mut app, "writer.png");
    app.exec(Cmd::ViewMarkdown, &mut vec![]);
    snapshot(&mut app, "markdown.png");
    app.exec(Cmd::ViewWriter, &mut vec![]);
    app.event(Event::PointerMove { x: 100, y: 5 });
    app.event(Event::Button { x: 100, y: 5, button: 0x110, down: true });
    app.event(Event::PointerMove { x: 120, y: 50 });
    snapshot(&mut app, "menu.png");
    app.event(Event::Button { x: 900, y: 600, button: 0x110, down: true });
    app.doc.mark_saved();
    chord(&mut app, 'o');
    snapshot(&mut app, "dialog.png");
}

#[test]
fn typing_editing_and_shortcuts() {
    let mut app = App::new(900, 640, None);
    chord(&mut app, '1');
    type_str(&mut app, "Title\n\nHello ");
    chord(&mut app, 'b');
    type_str(&mut app, "world");
    assert_eq!(app.doc.text(), "# Title\n\nHello **world**");
    app.event(key(k::DOWN, "", false, false));
    app.event(key(k::HOME, "", true, false));
    assert_eq!(app.doc.head, 0);
    app.event(key(k::END, "", true, true));
    assert_eq!(app.doc.selection(), (0, app.doc.len()));
    chord(&mut app, 'z');
    assert_eq!(app.doc.text(), "# Title\n\nHello ****", "the typing run goes as one step");
    app.event(key('Z' as u32, "", true, true));
    assert_eq!(app.doc.text(), "# Title\n\nHello **world**");
    chord(&mut app, 'a');
    let fx = chord(&mut app, 'c');
    assert_eq!(fx, vec![Effect::Clipboard(app.doc.text())]);
    let fx = chord(&mut app, 'x');
    assert!(matches!(fx[0], Effect::Clipboard(_)));
    assert_eq!(app.doc.text(), "");
    assert_eq!(chord(&mut app, 'v'), vec![Effect::Paste]);
    app.insert_text("pasted\r\ntext");
    assert_eq!(app.doc.text(), "pasted\ntext");
}

#[test]
fn fenced_block_lines_render_as_code() {
    use risc95_write::md::{CODE, MARK};
    let mut app = app_with("text **b**\n```\nlet **x** = 1;\n```\nafter **b**\n");
    let styles = |app: &mut App, p: usize| app.page.para(&app.doc, p).styles.clone();
    assert!(styles(&mut app, 2).iter().all(|&s| s == CODE), "inside the fence: code, no markup");
    assert!(styles(&mut app, 1).iter().all(|&s| s == CODE | MARK), "the fence line is dim code");
    assert!(styles(&mut app, 4).iter().any(|&s| s & 1 != 0), "after the fence: bold again");
    // Removing the closing fence turns the later lines into code.
    app.doc.move_to(app.doc.rope.line_to_char(3), false);
    app.event(key(k::DELETE, "", false, false));
    app.page.invalidate(3);
    assert!(styles(&mut app, 4).iter().all(|&s| s == CODE));
}

#[test]
fn zoom_view_and_fullscreen_commands() {
    let mut app = app_with("hello");
    chord(&mut app, '=');
    assert_eq!(app.page.zoom, 115);
    chord(&mut app, '-');
    chord(&mut app, '-');
    assert_eq!(app.page.zoom, 90);
    chord(&mut app, '0');
    assert_eq!(app.page.zoom, 100);
    let fx = app.event(key(k::F11, "", false, false));
    assert_eq!(fx, vec![Effect::Fullscreen(true)]);
    app.event(Event::Resize { w: 1000, h: 700, fullscreen: true });
    assert_eq!(app.page.area.1, 0);
    app.event(Event::PointerMove { x: 5, y: 0 });
    assert!(app.render().is_some());
    app.exec(Cmd::ViewMarkdown, &mut vec![]);
    assert_eq!(app.page.mode, Mode::Markdown);
}

#[test]
fn mouse_selection_and_word_click() {
    let mut app = app_with("alpha beta gamma\n\nsecond paragraph");
    app.render();
    let (x, y, lh) = app.page.caret_xy(&app.doc, 6);
    app.event(Event::Button { x: x + 1, y: y + lh / 2, button: 0x110, down: true });
    assert_eq!(app.doc.head, 6);
    let (x2, y2, _) = app.page.caret_xy(&app.doc, 10);
    app.event(Event::PointerMove { x: x2, y: y2 + lh / 2 });
    app.event(Event::Button { x: x2, y: y2, button: 0x110, down: false });
    assert_eq!(app.doc.selected_text(), "beta");
    let click = |app: &mut App| {
        app.event(Event::Button { x: x2 - 3, y: y2 + lh / 2, button: 0x110, down: true });
        app.event(Event::Button { x: x2 - 3, y: y2 + lh / 2, button: 0x110, down: false });
    };
    click(&mut app);
    click(&mut app);
    assert_eq!(app.doc.selected_text(), "beta");
    click(&mut app);
    assert_eq!(app.doc.selected_text(), "alpha beta gamma");
}

#[test]
fn save_export_and_unsaved_prompt() {
    let dir = std::env::temp_dir().join(format!("bw-files-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let mut app = app_with(SAMPLE);
    let md = dir.join("note.md");
    app.write_doc(&md).expect("save");
    assert_eq!(std::fs::read_to_string(&md).expect("read"), SAMPLE);
    assert!(!app.doc.is_modified());
    let txt = dir.join("note.txt");
    app.export(Purpose::ExportText, &txt).expect("txt");
    let text = std::fs::read_to_string(&txt).expect("read");
    assert!(text.starts_with("The Long Road\n\nIt was a quiet morning"));
    assert!(!text.contains("**") && !text.contains('#'));
    let html = dir.join("note.html");
    app.export(Purpose::ExportHtml, &html).expect("html");
    let h = std::fs::read_to_string(&html).expect("read");
    assert!(h.contains("<h1>The Long Road</h1>") && h.contains("<strong>quiet</strong>") && h.contains("<a href=\"http://example.org/map\">map</a>"));
    // a modified document asks before quitting; Escape cancels, Discard quits
    type_str(&mut app, "x");
    assert!(app.doc.is_modified());
    chord(&mut app, 'q');
    assert!(!app.wants_quit());
    app.event(key(k::ESCAPE, "", false, false));
    assert!(!app.wants_quit());
    chord(&mut app, 'q');
    app.event(key('d' as u32, "d", false, false));
    assert!(app.wants_quit());
    let mut other = App::new(900, 640, None);
    other.load(&md).expect("load");
    assert_eq!(other.doc.text(), SAMPLE);
    assert_eq!(other.file_name(), "note.md");
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn keystroke_latency_at_20k_words() {
    let para = "The quick brown fox jumps over the lazy dog while **bold words** and *slanted ones* wander through a [link](http://x.y) near `code` in the quiet town. ";
    let mut text = String::new();
    let mut words = 0;
    let mut i = 0;
    while words < 20_000 {
        if i % 12 == 0 {
            text.push_str("## A heading here\n\n");
        }
        text.push_str(&para.repeat(2));
        text.push_str("\n\n");
        words += para.split_whitespace().count() * 2;
        i += 1;
    }
    let mut app = app_with(&text);
    app.render();
    let mid = app.doc.len() / 2;
    app.doc.move_to(mid, false);
    app.event(key(k::LEFT, "", false, false));
    app.render();
    let n = 200;
    let start = Instant::now();
    let mut worst = std::time::Duration::ZERO;
    for j in 0..n {
        let t = Instant::now();
        let c = (b'a' + (j % 26) as u8) as char;
        app.event(key(c as u32, &c.to_string(), false, false));
        assert!(app.render().is_some());
        worst = worst.max(t.elapsed());
    }
    let avg = start.elapsed() / n;
    println!("20k words ({} chars): {avg:?} per keystroke (relayout + draw), worst {worst:?}", app.doc.len());
    let budget = if cfg!(debug_assertions) { 400 } else { 60 };
    assert!(avg.as_millis() < budget, "too slow: {avg:?}");
}

#[test]
fn save_dialog_suggestion_is_replaced_by_typing() {
    let mut app = app_with("text");
    type_str(&mut app, "x");
    chord(&mut app, 's');
    type_str(&mut app, "note");
    app.render();
    app.pixmap().save_png(out_dir().join("save-dialog.png")).expect("png");
    app.event(key(k::ESCAPE, "", false, false));
    assert!(app.doc.is_modified());
}

fn click(app: &mut App, x: i32, y: i32) {
    app.event(Event::PointerMove { x, y });
    app.event(Event::Button { x, y, button: 0x110, down: true });
    app.event(Event::Button { x, y, button: 0x110, down: false });
}

fn center(i: usize) -> (i32, i32) {
    let r = risc95_write::toolbar::slots()[i];
    (r.x + r.w / 2, r.y + r.h / 2)
}

#[test]
fn toolbar_buttons_run_menu_commands() {
    let mut app = app_with("one\ntwo\nthree");
    app.doc.move_to(0, false);
    app.doc.move_to(3, true);
    let (x, y) = center(2);
    click(&mut app, x, y);
    assert_eq!(app.doc.text(), "**one**\ntwo\nthree");
    let (x, y) = center(0);
    click(&mut app, x, y);
    assert_eq!(app.doc.text(), "one\ntwo\nthree");
    app.doc.select_all();
    let (x, y) = center(9);
    click(&mut app, x, y);
    assert_eq!(app.doc.text(), "- one\n- two\n- three");
    let (x, y) = center(11);
    click(&mut app, x, y);
    assert_eq!(app.doc.text(), "> - one\n> - two\n> - three");
    let (x, y) = center(12);
    click(&mut app, x, y);
    assert_eq!(app.page.mode, Mode::Markdown);
    let before = app.doc.text();
    click(&mut app, 600, 300);
    assert_eq!(app.doc.text(), before);
}

#[test]
fn toolbar_snapshot_and_tooltip_and_fullscreen() {
    let mut app = app_with(SAMPLE);
    app.doc.move_to(60, false);
    app.doc.move_to(75, true);
    app.exec(Cmd::Bold, &mut vec![]);
    snapshot(&mut app, "toolbar.png");
    let (x, y) = center(3);
    app.event(Event::PointerMove { x, y });
    assert!(app.tip_wait().is_some());
    assert!(!app.tick());
    std::thread::sleep(std::time::Duration::from_millis(650));
    assert!(app.tick());
    snapshot(&mut app, "tooltip.png");
    app.event(Event::PointerMove { x: 500, y: 300 });
    app.render();
    app.event(Event::Resize { w: 900, h: 640, fullscreen: true });
    assert_eq!(app.page.area.1, 0);
    app.event(Event::PointerMove { x: 300, y: 300 });
    snapshot(&mut app, "fullscreen_hidden.png");
    app.event(Event::PointerMove { x: 300, y: 0 });
    snapshot(&mut app, "fullscreen_peek.png");
}

#[test]
fn toolbar_and_page_at_150_percent() {
    use risc95_ui::theme::{dp, set_app_scale, Scale};
    set_app_scale(Scale::for_screen(1080));
    let mut app = App::new(dp(900), dp(640), None);
    app.insert_text(SAMPLE);
    app.doc.move_to(17, false);
    app.doc.move_to(19, true);
    let (x, y) = center(2);
    click(&mut app, x, y);
    assert!(app.doc.text().contains("**It** was"));
    snapshot(&mut app, "writer-hd.png");
}
