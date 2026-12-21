//! Snapshot tests: write PNGs to target-snapshots/ for eyeballing, and check basic facts.

use risc95_ui::desktop_entry::{self, parse};
use risc95_ui::frame::{draw_frame, ButtonsState, FrameButton, FrameLayout};
use risc95_ui::icons::IconCache;
use risc95_ui::startmenu::{MenuModel, MenuState, RowId};
use risc95_ui::taskbar::{self, TaskButton, TaskbarModel};
use risc95_ui::theme::*;
use risc95_ui::widgets::*;
use risc95_ui::Pixmap;
use std::path::PathBuf;

fn out(name: &str) -> PathBuf {
    let dir = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/target-snapshots"));
    std::fs::create_dir_all(&dir).expect("snapshot dir");
    dir.join(name)
}

fn save(pm: &Pixmap, name: &str) -> PathBuf {
    let p = out(name);
    pm.save_png(&p).expect("save png");
    p
}

fn desktop(w: i32, h: i32) -> Pixmap {
    let mut pm = new_pixmap(w, h);
    fill_rect(&mut pm, Rect::new(0, 0, w, h), DESKTOP);
    pm
}

fn window(canvas: &mut Pixmap, x: i32, y: i32, cw: i32, ch: i32, title: &str, active: bool, bs: &ButtonsState) {
    let l = FrameLayout::for_client(cw, ch, false, Scale::ONE);
    for p in draw_frame(&l, title, active, bs) {
        blit(canvas, x + p.x, y + p.y, &p.pixmap);
    }
    let c = l.client.translate(x, y);
    fill_rect(canvas, c, FIELD);
    risc95_ui::text::draw(canvas, c.x + 8, c.y + 8, "Client area: hello, world", FONT_SIZE, TEXT);
}

#[test]
fn frame_snapshots() {
    let title = "Terminal - foot: ~/src/risc-95";
    let mut a = desktop(380, 190);
    window(&mut a, 10, 10, 360, 150, title, true, &ButtonsState::default());
    println!("{}", save(&a, "frame_active.png").display());
    let mut i = desktop(380, 190);
    window(&mut i, 10, 10, 360, 150, title, false, &ButtonsState::default());
    println!("{}", save(&i, "frame_inactive.png").display());
    let mut b = desktop(380, 190);
    let bs = ButtonsState { hover: Some(FrameButton::Maximize), pressed: Some(FrameButton::Close) };
    window(&mut b, 10, 10, 360, 150, "Buttons: hover and pressed", true, &bs);
    save(&b, "frame_buttons.png");
}

fn task(id: u64, title: &str) -> TaskButton {
    TaskButton { id, title: title.into(), active: false, minimized: false, starting: false }
}

#[test]
fn taskbar_snapshot() {
    let mut m = TaskbarModel {
        start_pressed: false,
        buttons: vec![
            TaskButton { active: true, ..task(1, "Terminal - foot") },
            TaskButton { starting: true, ..task(2, "Chromium") },
            TaskButton { minimized: true, ..task(3, "notes.txt - Editor with a long name") },
        ],
        clock_text: "14:07".into(),
        date_text: "Mon 21 Dec".into(),
        net_connected: true,
        volume: 60,
        muted: false,
    };
    let mut pm = new_pixmap(640, TASKBAR_HEIGHT + 4);
    blit(&mut pm, 0, 0, &taskbar::render(&m, 640, Scale::ONE));
    m.start_pressed = true;
    let mut both = new_pixmap(640, 2 * TASKBAR_HEIGHT + 4);
    blit(&mut both, 0, 0, &taskbar::render(&TaskbarModel { start_pressed: false, ..m.clone() }, 640, Scale::ONE));
    blit(&mut both, 0, TASKBAR_HEIGHT + 4, &taskbar::render(&m, 640, Scale::ONE));
    println!("{}", save(&both, "taskbar.png").display());
}

const FAKE: &[(&str, &str, &str)] = &[
    ("Chromium", "Network;WebBrowser;", "web-browser"),
    ("Mail", "Network;Email;", ""),
    ("Chat", "Network;Chat;", ""),
    ("mpv Media Player", "AudioVideo;Player;", ""),
    ("Audio Mixer", "AudioVideo;Mixer;", ""),
    ("Writer", "Office;WordProcessor;", ""),
    ("Image Viewer", "Graphics;Viewer;", ""),
    ("Terminal", "System;TerminalEmulator;", ""),
    ("File Manager", "System;FileManager;Utility;", ""),
    ("Network Settings", "Settings;Network;", ""),
    ("Calculator", "Utility;Calculator;", ""),
    ("Text Editor", "Utility;TextEditor;", ""),
    ("Code Editor", "Development;IDE;", ""),
];

fn fake_entries() -> Vec<desktop_entry::DesktopEntry> {
    FAKE.iter()
        .map(|(name, cats, icon)| {
            let src = format!("[Desktop Entry]\nType=Application\nName={name}\nExec=run-{name}\nIcon={icon}\nCategories={cats}\n");
            parse(&format!("{name}.desktop"), &src, &[]).expect("fake entry")
        })
        .collect()
}

fn menu_snapshot(model: &MenuModel, name: &str, open: usize) {
    let screen = (640, 400);
    let mut st = MenuState::default();
    st.sel_top = Some(open);
    st.open_cat = Some(open);
    st.sel_sub = Some(1);
    let (pm, (x, y)) = model.render(&st, screen);
    let mut canvas = desktop(screen.0, screen.1);
    blit(&mut canvas, x, y, &pm);
    let bar = taskbar::render(&TaskbarModel { start_pressed: true, clock_text: "14:07".into(), ..Default::default() }, screen.0, Scale::ONE);
    blit(&mut canvas, 0, screen.1 - TASKBAR_HEIGHT, &bar);
    println!("{}", save(&canvas, name).display());
}

#[test]
fn startmenu_snapshot_fake() {
    let model = MenuModel::build(&fake_entries(), &["Terminal", "Chromium"], &mut IconCache::with_dirs(vec![], vec![]), "foot");
    // rows: Terminal, Chromium, separator, Internet, Multimedia ...
    menu_snapshot(&model, "startmenu.png", 3);
    let st = MenuState { open_cat: Some(3), ..Default::default() };
    assert!(matches!(
        model.hit_test(&st, (640, 400), 5, 5),
        risc95_ui::startmenu::MenuHit::Outside | risc95_ui::startmenu::MenuHit::Inside | risc95_ui::startmenu::MenuHit::Row(RowId::Sub(_)) | risc95_ui::startmenu::MenuHit::Row(RowId::Top(_))
    ));
}

#[test]
fn real_applications() {
    let entries = desktop_entry::load_all(&desktop_entry::default_dirs(), &desktop_entry::locales_from_env());
    let mut icons = IconCache::new();
    let model = MenuModel::build(&entries, &[], &mut icons, "foot");
    println!("{} entries", entries.len());
    for (label, n) in model.categories() {
        println!("  {label}: {n}");
    }
    let first_cat = model.categories().iter().position(|_| true);
    if first_cat.is_some() {
        menu_snapshot(&model, "startmenu_real.png", 0);
    }
}

#[test]
fn tray_and_popups_snapshot() {
    use risc95_ui::popup::*;
    let screen = (520, 300);
    let bar = |connected, volume, muted| TaskbarModel {
        clock_text: "14:07".into(),
        date_text: "Mon 21 Dec".into(),
        net_connected: connected,
        volume,
        muted,
        ..Default::default()
    };
    let mut canvas = desktop(screen.0, screen.1);
    let l = taskbar::TaskbarLayout::compute(&bar(true, 60, false), screen.0, Scale::ONE);
    blit(&mut canvas, 0, screen.1 - TASKBAR_HEIGHT, &taskbar::render(&bar(true, 60, false), screen.0, Scale::ONE));
    let popups = [
        (l.volume.x + l.volume.w / 2, PopupModel::Volume(VolumeModel { level: 60, muted: false })),
        (
            l.network.x + l.network.w / 2,
            PopupModel::Network(NetModel {
                devices: vec![NetDevice {
                    name: "end0".into(),
                    kind: "ethernet".into(),
                    state: "connected".into(),
                    connection: "Wired connection 1".into(),
                    ip: "192.168.1.20/24".into(),
                }],
            }),
        ),
        (l.clock.x + l.clock.w / 2, PopupModel::Calendar(CalendarModel { year: 2026, month: 12, today: Some((2026, 12, 21)) })),
    ];
    for (anchor, model) in &popups {
        let (x, y) = place(*anchor, model.size(Scale::ONE), screen);
        blit(&mut canvas, x, y, &model.render(Scale::ONE));
    }
    println!("{}", save(&canvas, "tray-popups.png").display());
    let mut icons = desktop(160, 40);
    for (i, (c, v, m)) in [(true, 0, false), (false, 20, false), (true, 50, false), (true, 100, true)].iter().enumerate() {
        let mut one = new_pixmap(40, 30);
        blit(&mut one, 0, 0, &taskbar::render(&bar(*c, *v, *m), 40, Scale::ONE));
        let l = taskbar::TaskbarLayout::compute(&bar(*c, *v, *m), 400, Scale::ONE);
        let mut wide = new_pixmap(400, TASKBAR_HEIGHT);
        blit(&mut wide, 0, 0, &taskbar::render(&bar(*c, *v, *m), 400, Scale::ONE));
        let mut crop = new_pixmap(44, 20);
        blit(&mut crop, -l.network.x, -l.network.y - 4, &wide);
        blit(&mut icons, i as i32 * 40, 10, &crop);
    }
    println!("{}", save(&icons, "tray-icons.png").display());
}

/// The bottom-left and bottom-right corners of a 1920x1080 screen: menu, taskbar and popups at 150 %.
#[test]
fn full_hd_snapshot() {
    use risc95_ui::popup::*;
    let screen = (1920, 1080);
    let s = Scale::for_screen(screen.1);
    let bar = TaskbarModel {
        start_pressed: true,
        buttons: vec![
            TaskButton { active: true, ..task(1, "Terminal") },
            TaskButton { starting: true, ..task(2, "Chromium") },
            TaskButton { minimized: true, ..task(3, "notes.txt - Editor with a long name") },
        ],
        clock_text: "14:07".into(),
        date_text: "Mon 21 Dec".into(),
        net_connected: true,
        volume: 60,
        muted: false,
    };
    let mut canvas = desktop(screen.0, screen.1);
    blit(&mut canvas, 0, screen.1 - taskbar_height(screen.1), &taskbar::render(&bar, screen.0, s));
    let icons = &mut IconCache::with_dirs(vec![], vec![]).sized(s.px(ICON_SIZE));
    let menu = MenuModel::build(&fake_entries(), &["Terminal", "Chromium"], icons, "foot");
    let st = MenuState { sel_top: Some(3), open_cat: Some(3), sel_sub: Some(1), ..Default::default() };
    let (pm, (x, y)) = menu.render(&st, screen);
    assert_eq!(y + pm.height() as i32, screen.1 - taskbar_height(screen.1));
    blit(&mut canvas, x, y, &pm);
    let popups = [
        (1300, PopupModel::Volume(VolumeModel { level: 60, muted: true })),
        (1800, PopupModel::Calendar(CalendarModel { year: 2026, month: 12, today: Some((2026, 12, 21)) })),
    ];
    for (anchor, model) in &popups {
        let (x, y) = place(*anchor, model.size(s), screen);
        blit(&mut canvas, x, y, &model.render(s));
    }
    let l = FrameLayout::for_client(500, 200, false, s);
    for p in draw_frame(&l, "A window at 150 %", true, &ButtonsState::default()) {
        blit(&mut canvas, 600 + p.x, 100 + p.y, &p.pixmap);
    }
    let l = FrameLayout::for_client(500, 200, true, s);
    for p in draw_frame(&l, "Maximised", false, &ButtonsState::default()) {
        blit(&mut canvas, 600 + p.x, 400 + p.y, &p.pixmap);
    }
    let titles = ["RISC-95 Write".to_string(), "Settings".to_string()];
    blit(&mut canvas, 1300, 100, &risc95_ui::switcher::render(&titles, 1, s));
    save(&canvas, "full-hd.png");
}
