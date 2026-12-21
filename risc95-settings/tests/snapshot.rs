use risc95_settings::config::{Mode, Settings};
use risc95_settings::ui::{size, Action, App, Id, Key, H, HEADER, W};
use risc95_ui::filedialog::dialog_layout;
use risc95_ui::theme::{dp, set_app_scale, Scale};
use std::path::PathBuf;

fn make_pictures(tag: &str) -> Vec<PathBuf> {
    let dir = std::env::temp_dir().join(format!("risc95-settings-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let mut files = Vec::new();
    for (i, name) in ["aurora.png", "dunes.png", "harbour.jpg", "meadow.png", "night-sky.png", "ridge.png", "snow.png"].iter().enumerate() {
        let img = image::RgbImage::from_fn(640, 360, |x, y| image::Rgb([(x * 255 / 640) as u8, (y * 255 / 360) as u8, (i * 35) as u8]));
        let p = dir.join(name);
        img.save(&p).expect("save picture");
        files.push(p);
    }
    files
}

#[test]
fn renders_window_and_reacts() {
    let files = make_pictures("pics");
    let s = Settings { wallpaper: files[1].to_string_lossy().into_owned(), mode: Mode::Fit, ..Settings::default() };
    let mut app = App::new(s, files.clone(), Some("us".into()));
    app.machine = "SiFive HiFive Premier P550".into();
    let pm = app.render();
    assert_eq!((pm.width() as i32, pm.height() as i32), (W, H));
    let out = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/target-snapshots"));
    std::fs::create_dir_all(&out).expect("snapshot dir");
    pm.save_png(out.join("settings.png")).expect("png");

    // mouse: swatch 2 (x=40+2*28.., y=50) selects colour and leaves picture mode
    assert_eq!(app.pointer_button(100, 55 + HEADER, true), Action::Redraw);
    assert_eq!(app.result().desktop, "#3a6ea5");
    assert_eq!(app.result().wallpaper, "");
    // keyboard: Tab to a checkbox and toggle it
    app.focus = Id::ShowDate;
    assert_eq!(app.key(Key::Space), Action::Redraw);
    assert!(!app.result().show_date);
    // Apply button needs press and release on it
    assert_eq!(app.pointer_button(470, 415 + HEADER, true), Action::Redraw);
    assert_eq!(app.pointer_button(470, 415 + HEADER, false), Action::Apply);
    assert_eq!(app.key(Key::Esc), Action::Cancel);
}

#[test]
fn browse_adds_and_selects_a_picture() {
    let dir = std::env::temp_dir().join(format!("risc95-settings-browse-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("holiday")).expect("dir");
    let known = dir.join("known.png");
    let wanted = dir.join("holiday/beach.png");
    for p in [&known, &wanted] {
        image::RgbImage::from_pixel(64, 36, image::Rgb([200, 120, 40])).save(p).expect("picture");
    }
    let s = Settings { wallpaper: known.to_string_lossy().into_owned(), ..Settings::default() };
    let mut app = App::new(s, vec![known], None);

    // The button opens the dialog beside the chosen picture: holiday/, known.png
    app.pointer_button(300, 196 + HEADER, true);
    app.pointer_button(300, 196 + HEADER, false);
    let l = dialog_layout(W, H);
    let out = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/target-snapshots"));
    std::fs::create_dir_all(&out).expect("snapshot dir");
    app.render().save_png(out.join("browse.png")).expect("png");

    let row = (l.list.x + 20, l.list.y + 6);
    // Double-click opens the folder, then one click and Open takes the picture.
    app.pointer_button(row.0, row.1, true);
    app.pointer_button(row.0, row.1, true);
    app.pointer_button(row.0, row.1, true);
    app.pointer_button(l.ok.x + 5, l.ok.y + 5, true);
    assert_eq!(app.result().wallpaper, wanted.to_string_lossy());
    assert_eq!(app.files.len(), 2);

    // Esc closes only the dialog.
    app.focus = Id::Browse;
    app.key(Key::Enter);
    assert_eq!(app.key(Key::Esc), Action::Redraw);
    assert_eq!(app.key(Key::Esc), Action::Cancel);
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn full_hd_window_and_clicks() {
    set_app_scale(Scale::for_screen(1080));
    let files = make_pictures("hd");
    let mut app = App::new(Settings::default(), files.clone(), Some("us".into()));
    app.machine = "SiFive HiFive Premier P550".into();
    let click = |app: &mut App, x, y| app.pointer_button(dp(x), dp(y + HEADER), true);
    click(&mut app, 100, 124 + 2 + 16 + 8);
    assert_eq!(app.result().wallpaper, files[1].to_string_lossy());
    click(&mut app, 100, 28 + 212 + 9);
    assert!(!app.result().h24);
    let pm = app.render();
    assert_eq!((pm.width() as i32, pm.height() as i32), size());
    let out = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/target-snapshots"));
    std::fs::create_dir_all(&out).expect("snapshot dir");
    pm.save_png(out.join("settings-hd.png")).expect("png");
}
