//! The size of the screen, asked for before an app has a window.

use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_output, wl_registry};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};

#[derive(Default)]
struct Screen {
    height: Option<i32>,
}

/// Height in pixels of the first screen. None without a compositor or a screen.
pub fn screen_height() -> Option<i32> {
    let conn = Connection::connect_to_env().ok()?;
    let (globals, mut queue) = registry_queue_init::<Screen>(&conn).ok()?;
    let _output: wl_output::WlOutput = globals.bind(&queue.handle(), 1..=2, ()).ok()?;
    let mut screen = Screen::default();
    queue.roundtrip(&mut screen).ok()?;
    screen.height
}

impl Dispatch<wl_output::WlOutput, ()> for Screen {
    fn event(s: &mut Self, _: &wl_output::WlOutput, event: wl_output::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_output::Event::Mode { flags: WEnum::Value(flags), height, .. } = event {
            if flags.contains(wl_output::Mode::Current) {
                s.height = Some(height);
            }
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Screen {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
