//! DRM/KMS backend: libseat session, udev, libinput, one DrmCompositor on the first connected connector.
use std::time::{Duration, Instant};

use smithay::{
    backend::{
        allocator::{
            format::FormatSet,
            gbm::{GbmAllocator, GbmBufferFlags, GbmDevice},
            Fourcc, Modifier,
        },
        drm::{
            compositor::{DrmCompositor, FrameFlags, PrimaryPlaneElement},
            exporter::gbm::GbmFramebufferExporter,
            DrmDevice, DrmDeviceFd, DrmDeviceNotifier, DrmEvent, DrmNode,
        },
        egl::{EGLContext, EGLDevice, EGLDisplay},
        input::{
            AbsolutePositionEvent, Axis, ButtonState, InputEvent as LiEvent, KeyState, KeyboardKeyEvent,
            PointerAxisEvent, PointerButtonEvent, PointerMotionEvent,
        },
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        renderer::{
            damage::OutputDamageTracker,
            gles::{GlesRenderbuffer, GlesRenderer},
            Bind, ExportMem, ImportAll, ImportDma, ImportMem, Offscreen,
        },
        session::{
            libseat::{LibSeatSession, LibSeatSessionNotifier},
            Event as SessionEvent, Session,
        },
        udev::{all_gpus, primary_gpu, UdevBackend, UdevEvent},
    },
    desktop::utils::OutputPresentationFeedback,
    output::{Mode as WlMode, Output, OutputModeSource, PhysicalProperties, Scale, Subpixel},
    reexports::{
        wayland_server::backend::GlobalId,
        calloop::{
            timer::{TimeoutAction, Timer},
            LoopHandle,
        },
        drm::control::{connector, crtc, Device as ControlDevice, Mode as DrmMode, ModeTypeFlags},
        input::Libinput,
        rustix::fs::OFlags,
        wayland_protocols::wp::presentation_time::server::wp_presentation_feedback,
    },
    render_elements,
    utils::{DeviceFd, Rectangle, Transform},
    wayland::{dmabuf::DmabufFeedbackBuilder, presentation::Refresh},
};
use tracing::{debug, error, info, warn};

use crate::{
    render::{scene_elements, Risc95Element},
    state::Risc95,
};

type Compositor = DrmCompositor<
    GbmAllocator<DrmDeviceFd>,
    GbmFramebufferExporter<DrmDeviceFd>,
    Option<OutputPresentationFeedback>,
    DrmDeviceFd,
>;

render_elements! {
    pub DrmElement<R> where R: ImportAll + ImportMem;
    Scene=Risc95Element<R>,
}

// Formats tried in order for the scanout swapchain.
const COLOR_FORMATS: [Fourcc; 4] = [Fourcc::Xrgb8888, Fourcc::Argb8888, Fourcc::Xbgr8888, Fourcc::Abgr8888];

struct Surface {
    compositor: Compositor,
    crtc: crtc::Handle,
    pending: bool,
    refresh: Refresh,
    last_cursor_plane: Option<bool>,
    last_direct: Option<(bool, usize)>,
    mode_key: ModeKey,
}

/// Enough of a mode to notice that the connector now drives something different.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct ModeKey {
    connector: connector::Handle,
    size: (u16, u16),
    vrefresh: u32,
}

impl ModeKey {
    fn of(pick: &Pick) -> ModeKey {
        ModeKey { connector: pick.info.handle(), size: pick.mode.size(), vrefresh: pick.mode.vrefresh() }
    }
}

pub struct DrmBackend {
    pub renderer: GlesRenderer,
    session: LibSeatSession,
    libinput: Libinput,
    device: DrmDevice,
    gbm: GbmDevice<DrmDeviceFd>,
    render_node: Option<DrmNode>,
    surface: Option<Surface>,
    output_global: Option<GlobalId>,
    /// Stands in for the output so frame callbacks keep flowing while no connector is up.
    placeholder: Output,
    active: bool,
    path: String,
}

/// Everything opened before the RISC-95 state exists, so the output size is known first.
pub struct Setup {
    backend: DrmBackend,
    session_notifier: LibSeatSessionNotifier,
    drm_notifier: DrmDeviceNotifier,
    main_device: libc::dev_t,
    size: (i32, i32),
}

/// True when a KMS connector reports "connected" in sysfs. Needs no session.
pub fn connector_connected() -> bool {
    let Ok(dir) = std::fs::read_dir("/sys/class/drm") else { return false };
    dir.flatten().any(|entry| {
        let status = entry.path().join("status");
        std::fs::read_to_string(status).is_ok_and(|s| s.trim() == "connected")
    })
}

fn pick_mode(modes: &[DrmMode]) -> Option<DrmMode> {
    let preferred = modes.iter().find(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED));
    let largest = || modes.iter().max_by_key(|m| m.size().0 as u32 * m.size().1 as u32);
    preferred.or_else(largest).copied()
}

fn crtc_for(device: &DrmDevice, info: &connector::Info) -> Option<crtc::Handle> {
    let res = device.resource_handles().ok()?;
    if let Some(enc) = info.current_encoder().and_then(|e| device.get_encoder(e).ok()) {
        if let Some(crtc) = enc.crtc() {
            return Some(crtc);
        }
    }
    for enc in info.encoders() {
        let Ok(enc) = device.get_encoder(*enc) else { continue };
        if let Some(crtc) = res.filter_crtcs(enc.possible_crtcs()).first() {
            return Some(*crtc);
        }
    }
    None
}

struct Pick {
    info: connector::Info,
    crtc: crtc::Handle,
    mode: DrmMode,
}

fn find_connected(device: &DrmDevice) -> Option<Pick> {
    let res = device.resource_handles().ok()?;
    for handle in res.connectors() {
        let Ok(info) = device.get_connector(*handle, true) else { continue };
        if info.state() != connector::State::Connected {
            continue;
        }
        let (Some(mode), Some(crtc)) = (pick_mode(info.modes()), crtc_for(device, &info)) else { continue };
        return Some(Pick { info, crtc, mode });
    }
    None
}

fn open_device(session: &mut LibSeatSession, path: &std::path::Path) -> Result<DrmDeviceFd, String> {
    let flags = OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK;
    let fd = session.open(path, flags).map_err(|e| format!("open {}: {e:?}", path.display()))?;
    Ok(DrmDeviceFd::new(DeviceFd::from(fd)))
}

fn candidate_paths(seat: &str) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(var) = std::env::var("RISC95_DRM_DEVICE") {
        out.push(var.into());
    }
    if let Ok(Some(path)) = primary_gpu(seat) {
        out.push(path);
    }
    out.extend(all_gpus(seat).unwrap_or_default());
    out.dedup();
    out
}

fn make_renderer(gbm: &GbmDevice<DrmDeviceFd>) -> Result<(GlesRenderer, Option<DrmNode>, libc::dev_t), String> {
    let display = unsafe { EGLDisplay::new(gbm.clone()) }.map_err(|e| format!("egl display: {e}"))?;
    let egl_device = EGLDevice::device_for_display(&display).map_err(|e| format!("egl device: {e}"))?;
    let node = egl_device.try_get_render_node().ok().flatten();
    let main_device = super::client_render_device(node.map(|n| n.dev_id()))
        .ok_or("no render node for dmabuf feedback")?;
    let context = EGLContext::new(&display).map_err(|e| format!("egl context: {e}"))?;
    let renderer = unsafe { GlesRenderer::new(context) }.map_err(|e| format!("gles: {e}"))?;
    Ok((renderer, node, main_device))
}

impl Setup {
    /// `fallback` is the output size to assume while no connector is connected.
    pub fn open(fallback: (i32, i32)) -> Result<Setup, String> {
        let (mut session, session_notifier) = LibSeatSession::new().map_err(|e| format!("libseat: {e:?}"))?;
        let seat = session.seat();
        let mut last = String::from("no drm device");
        for path in candidate_paths(&seat) {
            match Self::try_device(&mut session, &path) {
                Ok((device, drm_notifier, pick)) => {
                    let size = pick.map_or(fallback, |p| (p.mode.size().0 as i32, p.mode.size().1 as i32));
                    return Self::finish(session, session_notifier, device, drm_notifier, size, &path);
                }
                Err(err) => {
                    warn!(path = %path.display(), %err, "drm device skipped");
                    last = err;
                }
            }
        }
        Err(last)
    }

    fn try_device(
        session: &mut LibSeatSession,
        path: &std::path::Path,
    ) -> Result<(DrmDevice, DrmDeviceNotifier, Option<Pick>), String> {
        let fd = open_device(session, path)?;
        let (device, notifier) = DrmDevice::new(fd, true).map_err(|e| format!("drm device: {e}"))?;
        let pick = find_connected(&device);
        Ok((device, notifier, pick))
    }

    fn finish(
        session: LibSeatSession,
        session_notifier: LibSeatSessionNotifier,
        device: DrmDevice,
        drm_notifier: DrmDeviceNotifier,
        size: (i32, i32),
        path: &std::path::Path,
    ) -> Result<Setup, String> {
        let gbm = GbmDevice::new(device.device_fd().clone()).map_err(|e| format!("gbm: {e}"))?;
        let (renderer, render_node, main_device) = make_renderer(&gbm)?;
        let libinput = make_libinput(&session)?;
        info!(path = %path.display(), ?render_node, "drm device ready");
        let backend = DrmBackend {
            renderer,
            session,
            libinput,
            device,
            gbm,
            render_node,
            surface: None,
            output_global: None,
            placeholder: Output::new("none".into(), PhysicalProperties { size: (0, 0).into(), subpixel: Subpixel::Unknown, make: "RISC-95".into(), model: "none".into() }),
            active: true,
            path: path.display().to_string(),
        };
        Ok(Setup { backend, session_notifier, drm_notifier, main_device, size })
    }

    pub fn size(&self) -> (i32, i32) {
        self.size
    }

    pub fn install(self, state: &mut Risc95, handle: &LoopHandle<'static, Risc95>) -> Result<(), String> {
        let Setup { mut backend, session_notifier, drm_notifier, main_device, .. } = self;
        let formats = backend.renderer.dmabuf_formats();
        let feedback = DmabufFeedbackBuilder::new(main_device, formats)
            .build()
            .map_err(|e| format!("dmabuf feedback: {e}"))?;
        let global = state
            .dmabuf_state
            .create_global_with_default_feedback::<Risc95>(&state.display_handle, &feedback);
        state.dmabuf_global = Some(global);
        crate::wl_drm::create_global(&state.display_handle, backend.path.as_ref(), backend.renderer.dmabuf_formats().iter().map(|f| f.code));

        backend.connect(state);
        let seat = backend.session.seat();
        let libinput_source = LibinputInputBackend::new(backend.libinput.clone());
        state.drm = Some(backend);

        handle
            .insert_source(libinput_source, |event, _, state| handle_libinput(state, event))
            .map_err(|e| e.to_string())?;
        handle
            .insert_source(session_notifier, |event, _, state| session_event(state, event))
            .map_err(|e| e.to_string())?;
        handle
            .insert_source(drm_notifier, |event, _, state| match event {
                DrmEvent::VBlank(crtc) => vblank(state, crtc),
                DrmEvent::Error(err) => error!(?err, "drm event error"),
            })
            .map_err(|e| e.to_string())?;
        match UdevBackend::new(&seat) {
            Ok(udev) => {
                handle
                    .insert_source(udev, |event, _, state| {
                        if let UdevEvent::Changed { .. } = event {
                            rescan(state);
                        }
                    })
                    .map_err(|e| e.to_string())?;
            }
            Err(err) => warn!(%err, "udev monitor unavailable, no connector hotplug"),
        }
        let period = Duration::from_millis(8);
        handle
            .insert_source(Timer::from_duration(period), move |_, _, state| {
                tick(state);
                TimeoutAction::ToDuration(period)
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn make_libinput(session: &LibSeatSession) -> Result<Libinput, String> {
    let mut ctx = Libinput::new_with_udev::<LibinputSessionInterface<LibSeatSession>>(session.clone().into());
    ctx.udev_assign_seat(&session.seat()).map_err(|_| "libinput: cannot assign seat".to_string())?;
    Ok(ctx)
}

impl DrmBackend {
    /// Creates the output and compositor on the first connected connector, if there is one.
    fn connect(&mut self, state: &mut Risc95) {
        if self.surface.is_some() {
            return;
        }
        let Some(pick) = find_connected(&self.device) else {
            info!("no connected connector");
            return;
        };
        match self.make_surface(&pick) {
            Ok(surface) => self.attach(state, surface, &pick),
            Err(err) => warn!(%err, "output setup failed"),
        }
    }

    fn make_surface(&mut self, pick: &Pick) -> Result<Surface, String> {
        let drm_surface = self
            .device
            .create_surface(pick.crtc, pick.mode, &[pick.info.handle()])
            .map_err(|e| format!("create_surface: {e}"))?;
        let planes = self.device.planes(&pick.crtc).map_err(|e| format!("planes: {e}"))?;
        info!(
            primary = ?planes.primary.first().map(|p| p.handle),
            cursor = ?planes.cursor.first().map(|p| p.handle),
            overlays = planes.overlay.len(),
            "crtc planes"
        );
        let allocator = GbmAllocator::new(self.gbm.clone(), GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT);
        let exporter = GbmFramebufferExporter::new(self.gbm.clone(), self.render_node);
        // The PVR EGL only renders into implicit-modifier buffers.
        let render_formats = self
            .renderer
            .egl_context()
            .dmabuf_render_formats()
            .iter()
            .filter(|f| f.modifier == Modifier::Invalid)
            .copied()
            .collect::<FormatSet>();
        debug!(formats = ?render_formats, "implicit render formats");
        let wl_mode = WlMode::from(pick.mode);
        let compositor = DrmCompositor::new(
            OutputModeSource::Static { size: wl_mode.size, scale: smithay::utils::Scale::from(1.0), transform: Transform::Normal },
            drm_surface,
            Some(planes),
            allocator,
            exporter,
            COLOR_FORMATS,
            render_formats,
            self.device.cursor_size(),
            Some(self.gbm.clone()),
        )
        .map_err(|e| format!("DrmCompositor::new: {e}"))?;
        info!(format = ?compositor.format(), "scanout swapchain format (implicit modifier)");
        let refresh = Refresh::fixed(Duration::from_secs_f64(1000.0 / wl_mode.refresh.max(1) as f64));
        Ok(Surface { compositor, crtc: pick.crtc, pending: false, refresh, last_cursor_plane: None, last_direct: None, mode_key: ModeKey::of(pick) })
    }

    fn attach(&mut self, state: &mut Risc95, surface: Surface, pick: &Pick) {
        let name = format!("{}-{}", pick.info.interface().as_str(), pick.info.interface_id());
        let (phys_w, phys_h) = pick.info.size().unwrap_or((0, 0));
        let output = Output::new(
            name.clone(),
            PhysicalProperties {
                size: (phys_w as i32, phys_h as i32).into(),
                subpixel: Subpixel::Unknown,
                make: "RISC-95".into(),
                model: "KMS".into(),
            },
        );
        let mode = WlMode::from(pick.mode);
        self.output_global = Some(output.create_global::<Risc95>(&state.display_handle));
        output.change_current_state(Some(mode), Some(Transform::Normal), Some(Scale::Integer(1)), Some((0, 0).into()));
        output.set_preferred(mode);
        state.space.map_output(&output, (0, 0));
        state.output = Some(output);
        let size = (mode.size.w, mode.size.h);
        state.apply_output_size(size);
        info!(%name, ?size, refresh_mhz = mode.refresh, path = %self.path, "connector up");
        self.surface = Some(surface);
        state.needs_redraw = true;
    }

    fn disconnect(&mut self, state: &mut Risc95) {
        self.surface = None;
        if let Some(id) = self.output_global.take() {
            state.display_handle.remove_global::<Risc95>(id);
        }
        if let Some(output) = state.output.take() {
            state.space.unmap_output(&output);
        }
        info!("connector down");
    }

    /// True when the connected connector and mode still match the running surface.
    fn surface_is_current(&self) -> bool {
        let Some(surface) = &self.surface else { return false };
        find_connected(&self.device).is_some_and(|pick| ModeKey::of(&pick) == surface.mode_key)
    }

    fn render_once(&mut self, state: &mut Risc95) {
        if !self.active || self.surface.as_ref().is_none_or(|s| s.pending) {
            return;
        }
        state.needs_redraw = false;
        let elements: Vec<_> = scene_elements(state, &mut self.renderer).into_iter().map(DrmElement::Scene).collect();
        let Some(surface) = self.surface.as_mut() else { return };
        let result = surface.compositor.render_frame(&mut self.renderer, &elements, [0.0, 0.0, 0.0, 1.0], FrameFlags::DEFAULT);
        let (empty, on_cursor_plane, overlays, direct) = match result {
            Ok(frame) => (
                frame.is_empty,
                frame.cursor_element.is_some(),
                frame.overlay_elements.len(),
                matches!(frame.primary_element, PrimaryPlaneElement::Element(_)),
            ),
            Err(err) => {
                warn!(?err, "render_frame failed");
                state.needs_redraw = true;
                return;
            }
        };
        if surface.last_cursor_plane != Some(on_cursor_plane) {
            info!(on_cursor_plane, overlays, "cursor plane use");
            surface.last_cursor_plane = Some(on_cursor_plane);
        }
        if surface.last_direct != Some((direct, overlays)) {
            info!(direct, overlays, "primary plane scanout of a client buffer, overlay planes in use");
            surface.last_direct = Some((direct, overlays));
        }
        if empty {
            return;
        }
        let feedback = presentation_feedback(state);
        match surface.compositor.queue_frame(Some(feedback)) {
            Ok(()) => {
                surface.pending = true;
                debug!("frame queued");
                state.frames_rendered += 1;
                state.frame_times.push_back(Instant::now());
            }
            Err(err) => {
                warn!(?err, "queue_frame failed");
                state.needs_redraw = true;
            }
        }
    }

    fn capture(&mut self, state: &mut Risc95) -> Result<(u32, u32, Vec<u8>), String> {
        let (w, h) = state.output_size;
        let mut buffer: GlesRenderbuffer = self
            .renderer
            .create_buffer(Fourcc::Abgr8888, (w, h).into())
            .map_err(|e| format!("renderbuffer: {e:?}"))?;
        let elements = scene_elements(state, &mut self.renderer);
        let mut tracker = OutputDamageTracker::new((w, h), 1.0, Transform::Normal);
        let mut fb = self.renderer.bind(&mut buffer).map_err(|e| format!("bind: {e:?}"))?;
        let rendered = tracker
            .render_output(&mut self.renderer, &mut fb, 0, &elements, [0.0, 0.0, 0.0, 1.0])
            .map_err(|e| format!("render_output: {e:?}"))?;
        let _ = rendered.sync.wait();
        let region = Rectangle::from_size((w, h).into());
        let mapping = self
            .renderer
            .copy_framebuffer(&fb, region, Fourcc::Abgr8888)
            .map_err(|e| format!("copy_framebuffer: {e:?}"))?;
        let bytes = self.renderer.map_texture(&mapping).map_err(|e| format!("map_texture: {e:?}"))?;
        Ok((w as u32, h as u32, bytes.to_vec()))
    }
}

fn presentation_feedback(state: &Risc95) -> OutputPresentationFeedback {
    let output = state.output.clone().expect("output exists while a surface exists");
    let mut feedback = OutputPresentationFeedback::new(&output);
    for window in state.space.elements() {
        window.take_presentation_feedback(
            &mut feedback,
            |_, _| Some(output.clone()),
            |_, _| wp_presentation_feedback::Kind::Vsync,
        );
    }
    feedback
}

fn send_frame_callbacks(state: &Risc95) {
    let Some(output) = state.output.clone().or_else(|| state.drm.as_ref().map(|b| b.placeholder.clone())) else { return };
    let time = state.start.elapsed();
    for window in state.space.elements() {
        window.send_frame(&output, time, Some(Duration::ZERO), |_, _| Some(output.clone()));
    }
}

fn with_backend(state: &mut Risc95, f: impl FnOnce(&mut DrmBackend, &mut Risc95)) {
    let Some(mut be) = state.drm.take() else { return };
    f(&mut be, state);
    state.drm = Some(be);
}

/// Renders if something changed and no frame is waiting for its vblank.
pub fn render(state: &mut Risc95) {
    with_backend(state, |be, state| be.render_once(state));
}

fn tick(state: &mut Risc95) {
    state.launcher.expire();
    if state.needs_redraw {
        render(state);
    }
    let idle = state.drm.as_ref().is_some_and(|b| b.surface.as_ref().is_none_or(|s| !s.pending));
    if idle {
        send_frame_callbacks(state);
    }
}

fn vblank(state: &mut Risc95, crtc: crtc::Handle) {
    let now = state.clock.now();
    let seq = state.frames_rendered;
    with_backend(state, |be, _| {
        let Some(surface) = be.surface.as_mut().filter(|s| s.crtc == crtc) else { return };
        surface.pending = false;
        debug!("frame presented");
        match surface.compositor.frame_submitted() {
            Ok(Some(Some(mut feedback))) => feedback.presented(now, surface.refresh, seq, wp_presentation_feedback::Kind::Vsync),
            Ok(_) => {}
            Err(err) => warn!(?err, "frame_submitted failed"),
        }
    });
    send_frame_callbacks(state);
    if state.needs_redraw {
        render(state);
    }
}

fn session_event(state: &mut Risc95, event: SessionEvent) {
    with_backend(state, |be, state| match event {
        SessionEvent::PauseSession => {
            info!("session paused");
            be.libinput.suspend();
            be.device.pause();
            be.active = false;
        }
        SessionEvent::ActivateSession => {
            info!("session resumed");
            if be.libinput.resume().is_err() {
                error!("libinput resume failed");
            }
            if let Err(err) = be.device.activate(false) {
                error!(?err, "drm activate failed");
            }
            be.active = true;
            if let Some(surface) = be.surface.as_mut() {
                surface.pending = false;
                if let Err(err) = surface.compositor.reset_state() {
                    warn!(?err, "compositor reset_state failed");
                }
                surface.compositor.reset_buffers();
            }
            state.needs_redraw = true;
        }
    });
}

fn rescan(state: &mut Risc95) {
    with_backend(state, |be, state| {
        if be.surface.is_some() && !be.surface_is_current() {
            be.disconnect(state);
        }
        be.connect(state);
    });
}

fn handle_libinput(state: &mut Risc95, event: LiEvent<LibinputInputBackend>) {
    use crate::input::InputEvent as In;
    match event {
        LiEvent::Keyboard { event } => {
            let code = event.key_code().raw().saturating_sub(8);
            state.handle_input(In::Key { code, pressed: event.state() == KeyState::Pressed });
        }
        LiEvent::PointerMotion { event } => {
            let (x, y) = state.pointer_location;
            state.handle_input(In::PointerMotion { x: x + event.delta_x(), y: y + event.delta_y() });
        }
        LiEvent::PointerMotionAbsolute { event } => {
            let (w, h) = state.output_size;
            state.handle_input(In::PointerMotion { x: event.x_transformed(w), y: event.y_transformed(h) });
        }
        LiEvent::PointerButton { event } => {
            let pressed = event.state() == ButtonState::Pressed;
            state.handle_input(In::PointerButton { button: event.button_code(), pressed });
        }
        LiEvent::PointerAxis { event } => {
            let step = |axis| event.amount_v120(axis).map_or(0, |v| v as i32);
            let v120 = (step(Axis::Horizontal), step(Axis::Vertical));
            let value = |axis, steps: i32| event.amount(axis).unwrap_or(steps as f64 / 120.0 * 15.0);
            let (dx, dy) = (value(Axis::Horizontal, v120.0), value(Axis::Vertical, v120.1));
            state.handle_input(In::Axis { dx, dy, v120 });
        }
        LiEvent::DeviceAdded { device } => debug!(name = device.name(), "input device added"),
        LiEvent::DeviceRemoved { device } => debug!(name = device.name(), "input device removed"),
        _ => {}
    }
}

/// PNG source for ctl screenshot: the scene rendered once more offscreen.
pub fn screenshot(state: &mut Risc95, path: &str) -> Result<(), String> {
    let mut be = state.drm.take().ok_or("no drm backend")?;
    let result = be.capture(state);
    state.drm = Some(be);
    let (w, h, rgba) = result?;
    crate::render::write_png(path, w, h, &rgba)
}

/// Import check used by the dmabuf handler.
pub fn can_import(state: &mut Risc95, dmabuf: &smithay::backend::allocator::dmabuf::Dmabuf) -> bool {
    state.drm.as_mut().is_some_and(|b| b.renderer.import_dmabuf(dmabuf, None).is_ok())
}
