use std::{fs::File, io::BufWriter, time::{Duration, Instant}};

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            element::{
                memory::MemoryRenderBufferRenderElement, render_elements, solid::SolidColorRenderElement,
                surface::WaylandSurfaceRenderElement, AsRenderElements,
            },
            gles::GlesRenderer,
            Bind, ExportMem, ImportAll, ImportMem,
        },
    },
    desktop::{utils::OutputPresentationFeedback, Window},
    reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback,
    utils::{Rectangle, Scale},
    wayland::presentation::Refresh,
};
use tracing::{debug, warn};

use crate::state::Risc95;

render_elements! {
    pub Risc95Element<R> where R: ImportAll + ImportMem;
    Surface=WaylandSurfaceRenderElement<R>,
    Solid=SolidColorRenderElement,
    Memory=MemoryRenderBufferRenderElement<R>,
}

pub type Elem = Risc95Element<GlesRenderer>;

/// The whole scene in output coordinates, top to bottom: cursor, start menu, taskbar, then
/// each window (surface elements above its frame), then the desktop background.
pub fn scene_elements(state: &mut Risc95, renderer: &mut GlesRenderer) -> Vec<Risc95Element<GlesRenderer>> {
    let mut out = state.cursor_elements(renderer);
    out.extend(state.outline_elements());
    out.extend(state.preview_elements());
    out.extend(state.popup_element(renderer));
    out.extend(state.menu_element(renderer));
    out.extend(state.switcher_element(renderer));
    if state.taskbar_visible() {
        out.extend(state.taskbar_element(renderer));
    }
    let covered = state.fullscreen_covers_output();
    let windows: Vec<Window> = state.space.elements().rev().cloned().collect();
    for window in windows {
        let Some(loc) = state.space.element_location(&window) else { continue };
        let render_loc = loc - window.geometry().loc;
        out.extend(window.render_elements::<Elem>(renderer, render_loc.to_physical(1), Scale::from(1.0), 1.0));
        out.extend(state.frame_elements(renderer, &window));
    }
    // Nothing shows behind a fullscreen window that fills the output; leaving the background out
    // lets the window's buffer go straight to the primary plane.
    if !covered {
        out.extend(state.wallpaper_element(renderer));
        out.push(state.background_element());
    }
    out
}

/// Renders one frame if anything changed. Returns true when pixels were produced.
pub fn render(state: &mut Risc95) -> bool {
    let Some(mut be) = state.backend.take() else { return false };
    let elements = scene_elements(state, &mut be.renderer);
    let rendered = {
        match be.renderer.bind(&mut be.buffer) {
            Ok(mut fb) => match be.tracker.render_output(&mut be.renderer, &mut fb, be.age, &elements, [0.0, 0.0, 0.0, 1.0]) {
                Ok(result) => {
                    let drawn = result.damage.is_some();
                    if drawn {
                        let _ = result.sync.wait();
                    }
                    drawn
                }
                Err(err) => {
                    warn!(?err, "render_output failed");
                    false
                }
            },
            Err(err) => {
                warn!(?err, "bind renderbuffer failed");
                false
            }
        }
    };
    if rendered {
        be.age = 1;
        state.frames_rendered += 1;
        state.frame_times.push_back(Instant::now());
    }
    state.backend = Some(be);
    if rendered {
        send_presentation(state);
    }
    rendered
}

fn send_presentation(state: &mut Risc95) {
    let Some(output) = state.output.clone() else { return };
    let mut feedback = OutputPresentationFeedback::new(&output);
    for window in state.space.elements() {
        window.take_presentation_feedback(
            &mut feedback,
            |_, _| Some(output.clone()),
            |_, _| wp_presentation_feedback::Kind::empty(),
        );
    }
    feedback.presented(
        state.clock.now(),
        Refresh::fixed(Duration::from_micros(16_667)),
        state.frames_rendered,
        wp_presentation_feedback::Kind::empty(),
    );
}

fn send_frame_callbacks(state: &Risc95) {
    let Some(output) = state.output.clone() else { return };
    let time = state.start.elapsed();
    for window in state.space.elements() {
        window.send_frame(&output, time, Some(Duration::ZERO), |_, _| Some(output.clone()));
    }
    state.send_cursor_frame();
}

pub fn tick(state: &mut Risc95) {
    if state.launcher.expire() {
        state.needs_redraw = true;
    }
    if state.needs_redraw {
        state.needs_redraw = false;
        render(state);
    }
    send_frame_callbacks(state);
}

pub fn screenshot(state: &mut Risc95, path: &str) -> Result<(), String> {
    if state.drm.is_some() {
        return crate::backend::drm::screenshot(state, path);
    }
    if state.needs_redraw {
        state.needs_redraw = false;
        render(state);
    }
    let be = state.backend.as_mut().ok_or("no backend")?;
    let (w, h) = (be.size.w, be.size.h);
    let fb = be.renderer.bind(&mut be.buffer).map_err(|e| format!("bind: {e:?}"))?;
    let region = Rectangle::from_size((w, h).into());
    let mapping = be
        .renderer
        .copy_framebuffer(&fb, region, Fourcc::Abgr8888)
        .map_err(|e| format!("copy_framebuffer: {e:?}"))?;
    let bytes = be.renderer.map_texture(&mapping).map_err(|e| format!("map_texture: {e:?}"))?;
    debug!(len = bytes.len(), "screenshot read back");
    write_png(path, w as u32, h as u32, bytes)
}

pub fn write_png(path: &str, w: u32, h: u32, rgba: &[u8]) -> Result<(), String> {
    let stride = w as usize * 4;
    if rgba.len() < stride * h as usize {
        return Err(format!("short read-back: {} bytes", rgba.len()));
    }
    // Smithay renders into offscreen targets y-flipped, so the read-back is already top-down.
    // Alpha is forced opaque.
    let mut data = rgba[..stride * h as usize].to_vec();
    for px in data.chunks_exact_mut(4) {
        px[3] = 255;
    }
    let file = File::create(path).map_err(|e| format!("{path}: {e}"))?;
    let mut enc = png::Encoder::new(BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&data).map_err(|e| e.to_string())
}
