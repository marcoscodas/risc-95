use std::{
    collections::VecDeque,
    ffi::OsString,
    sync::Arc,
    time::{Duration, Instant},
};

use smithay::{
    backend::{allocator::dmabuf::Dmabuf, renderer::utils::on_commit_buffer_handler},
    delegate_compositor, delegate_cursor_shape, delegate_data_device, delegate_dmabuf,
    delegate_fractional_scale, delegate_output, delegate_presentation, delegate_primary_selection,
    delegate_seat, delegate_shm, delegate_single_pixel_buffer, delegate_viewporter,
    delegate_xdg_activation, delegate_xdg_decoration, delegate_xdg_shell,
    desktop::{PopupKind, PopupManager, Space, Window},
    input::{keyboard::XkbConfig, pointer::CursorImageStatus, Seat, SeatHandler, SeatState},
    output::Output,
    reexports::{
        calloop::{generic::Generic, EventLoop, Interest, LoopHandle, LoopSignal, Mode, PostAction},
        wayland_protocols::xdg::{
            decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as DecoMode,
            shell::server::xdg_toplevel,
        },
        wayland_server::{
            backend::{ClientData, ClientId, DisconnectReason},
            protocol::{wl_buffer, wl_output, wl_seat, wl_surface::WlSurface},
            Client, Display, DisplayHandle, Resource,
        },
    },
    utils::{Clock, Monotonic, Serial},
    wayland::{
        buffer::BufferHandler,
        compositor::{get_parent, is_sync_subsurface, CompositorClientState, CompositorHandler, CompositorState},
        cursor_shape::CursorShapeManagerState,
        dmabuf::{DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier},
        fractional_scale::{with_fractional_scale, FractionalScaleHandler, FractionalScaleManagerState},
        output::{OutputHandler, OutputManagerState},
        presentation::PresentationState,
        selection::{
            data_device::{
                set_data_device_focus, ClientDndGrabHandler, DataDeviceHandler, DataDeviceState,
                ServerDndGrabHandler,
            },
            primary_selection::{set_primary_focus, PrimarySelectionHandler, PrimarySelectionState},
            SelectionHandler,
        },
        shell::xdg::{
            decoration::{XdgDecorationHandler, XdgDecorationState},
            PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
        },
        shm::{ShmHandler, ShmState},
        single_pixel_buffer::SinglePixelBufferState,
        socket::ListeningSocketSource,
        viewporter::ViewporterState,
        xdg_activation::{XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData},
    },
};
use tracing::{debug, info, warn};

use crate::{backend::{drm::DrmBackend, headless::Headless}, config::Config, launch::Launcher, shell::Shell, wm::Wm};

#[derive(Default)]
pub struct ClientState {
    pub compositor: CompositorClientState,
}

impl ClientData for ClientState {
    fn initialized(&self, _client_id: ClientId) {}
    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {}
}

// The protocol states are never read after creation, but dropping them removes their globals.
#[allow(dead_code)]
pub struct Risc95 {
    pub display_handle: DisplayHandle,
    pub loop_handle: LoopHandle<'static, Risc95>,
    pub loop_signal: LoopSignal,
    pub socket_name: OsString,
    pub config: Config,
    pub config_path: Option<String>,
    pub clock: Clock<Monotonic>,
    pub start: Instant,

    pub space: Space<Window>,
    pub popups: PopupManager,
    pub wm: Wm,
    pub launcher: Launcher,
    pub shell: Shell,
    pub backend: Option<Headless>,
    pub drm: Option<DrmBackend>,
    pub output: Option<Output>,
    pub output_size: (i32, i32),

    pub seat: Seat<Risc95>,
    pub pointer_location: (f64, f64),
    pub cursor_status: CursorImageStatus,
    pub menu_open: bool,

    pub needs_redraw: bool,
    pub frames_rendered: u64,
    pub frame_times: VecDeque<Instant>,

    pub compositor_state: CompositorState,
    pub xdg_shell_state: XdgShellState,
    pub xdg_decoration_state: XdgDecorationState,
    pub shm_state: ShmState,
    pub dmabuf_state: DmabufState,
    pub dmabuf_global: Option<DmabufGlobal>,
    pub output_manager_state: OutputManagerState,
    pub seat_state: SeatState<Risc95>,
    pub data_device_state: DataDeviceState,
    pub primary_selection_state: PrimarySelectionState,
    pub presentation_state: PresentationState,
    pub viewporter_state: ViewporterState,
    pub activation_state: XdgActivationState,
    pub single_pixel_state: SinglePixelBufferState,
    pub cursor_shape_state: CursorShapeManagerState,
    pub fractional_scale_state: FractionalScaleManagerState,
}

impl Risc95 {
    pub fn new(
        event_loop: &mut EventLoop<'static, Risc95>,
        display: Display<Risc95>,
        config: Config,
        size: (i32, i32),
        socket: Option<&str>,
    ) -> Result<Self, String> {
        let dh = display.handle();
        let loop_handle = event_loop.handle();
        let socket_name = init_socket(display, &loop_handle, socket)?;
        let shell = Shell::new(&config, size);

        let clock = Clock::<Monotonic>::new();
        let mut seat_state = SeatState::new();
        let mut seat = seat_state.new_wl_seat(&dh, "seat0");
        add_keyboard(&mut seat, &config)?;
        seat.add_pointer();

        let launcher = Launcher::new(socket_name.to_string_lossy().into_owned());
        Ok(Risc95 {
            display_handle: dh.clone(),
            loop_handle,
            loop_signal: event_loop.get_signal(),
            socket_name,
            config,
            config_path: None,
            start: Instant::now(),
            space: Space::default(),
            popups: PopupManager::default(),
            wm: Wm::new(size),
            launcher,
            shell,
            backend: None,
            drm: None,
            output: None,
            output_size: size,
            seat,
            pointer_location: (size.0 as f64 / 2.0, size.1 as f64 / 2.0),
            cursor_status: CursorImageStatus::default_named(),
            menu_open: false,
            needs_redraw: true,
            frames_rendered: 0,
            frame_times: VecDeque::new(),
            compositor_state: CompositorState::new::<Self>(&dh),
            xdg_shell_state: XdgShellState::new::<Self>(&dh),
            xdg_decoration_state: XdgDecorationState::new::<Self>(&dh),
            shm_state: ShmState::new::<Self>(&dh, vec![]),
            dmabuf_state: DmabufState::new(),
            dmabuf_global: None,
            output_manager_state: OutputManagerState::new_with_xdg_output::<Self>(&dh),
            seat_state,
            data_device_state: DataDeviceState::new::<Self>(&dh),
            primary_selection_state: PrimarySelectionState::new::<Self>(&dh),
            presentation_state: PresentationState::new::<Self>(&dh, clock.id() as u32),
            viewporter_state: ViewporterState::new::<Self>(&dh),
            activation_state: XdgActivationState::new::<Self>(&dh),
            single_pixel_state: SinglePixelBufferState::new::<Self>(&dh),
            cursor_shape_state: CursorShapeManagerState::new::<Self>(&dh),
            fractional_scale_state: FractionalScaleManagerState::new::<Self>(&dh),
            clock,
        })
    }

    /// Whether the running backend's renderer can show this buffer.
    pub fn can_import(&mut self, dmabuf: &Dmabuf) -> bool {
        use smithay::backend::renderer::ImportDma;
        self.backend.as_mut().is_some_and(|b| b.renderer.import_dmabuf(dmabuf, None).is_ok())
            || crate::backend::drm::can_import(self, dmabuf)
    }

    pub fn now_ms(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }

    pub fn fps(&mut self) -> usize {
        let cutoff = Instant::now() - Duration::from_secs(1);
        while self.frame_times.front().is_some_and(|t| *t < cutoff) {
            self.frame_times.pop_front();
        }
        self.frame_times.len()
    }
}

fn init_socket(
    display: Display<Risc95>,
    handle: &LoopHandle<'static, Risc95>,
    name: Option<&str>,
) -> Result<OsString, String> {
    let source = match name {
        Some(name) => ListeningSocketSource::with_name(name),
        None => ListeningSocketSource::new_auto(),
    }
    .map_err(|e| format!("wayland socket: {e}"))?;
    let name = source.socket_name().to_os_string();
    handle
        .insert_source(source, |stream, _, state| {
            if let Err(err) = state
                .display_handle
                .insert_client(stream, Arc::new(ClientState::default()))
            {
                warn!(?err, "could not add wayland client");
            }
        })
        .map_err(|e| e.to_string())?;
    handle
        .insert_source(Generic::new(display, Interest::READ, Mode::Level), |_, display, state| {
            // Safety: the display is never dropped while the source lives.
            if let Err(err) = unsafe { display.get_mut().dispatch_clients(state) } {
                warn!(?err, "dispatch_clients failed");
            }
            Ok(PostAction::Continue)
        })
        .map_err(|e| e.to_string())?;
    Ok(name)
}

impl CompositorHandler for Risc95 {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client
            .get_data::<ClientState>()
            .expect("every client is inserted with ClientState")
            .compositor
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        self.needs_redraw = true;
        if is_sync_subsurface(surface) {
            return;
        }
        let mut root = surface.clone();
        while let Some(parent) = get_parent(&root) {
            root = parent;
        }
        self.wm_commit(&root);
        self.popups.commit(surface);
        if let Some(PopupKind::Xdg(popup)) = self.popups.find_popup(surface) {
            if !popup.is_initial_configure_sent() {
                if let Err(err) = popup.send_configure() {
                    debug!(?err, "popup configure");
                }
            }
        }
    }
}
delegate_compositor!(Risc95);

impl BufferHandler for Risc95 {
    fn buffer_destroyed(&mut self, _buffer: &wl_buffer::WlBuffer) {}
}

impl ShmHandler for Risc95 {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}
delegate_shm!(Risc95);

impl DmabufHandler for Risc95 {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf_state
    }

    fn dmabuf_imported(
        &mut self,
        _global: &DmabufGlobal,
        dmabuf: Dmabuf,
        notifier: ImportNotifier,
    ) {
        if self.can_import(&dmabuf) {
            let _ = notifier.successful::<Risc95>();
        } else {
            notifier.failed();
        }
    }
}
delegate_dmabuf!(Risc95);

impl XdgShellHandler for Risc95 {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        self.wm_new_toplevel(surface);
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        self.wm_remove(surface.wl_surface());
    }

    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        surface.with_pending_state(|s| s.geometry = positioner.get_geometry());
        if let Err(err) = self.popups.track_popup(PopupKind::Xdg(surface)) {
            warn!(?err, "track_popup");
        }
    }

    fn reposition_request(&mut self, surface: PopupSurface, positioner: PositionerState, token: u32) {
        surface.with_pending_state(|s| {
            s.geometry = positioner.get_geometry();
            s.positioner = positioner;
        });
        surface.send_repositioned(token);
    }

    fn grab(&mut self, _surface: PopupSurface, _seat: wl_seat::WlSeat, _serial: Serial) {}

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        self.set_maximized_surface(&surface, true);
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        self.set_maximized_surface(&surface, false);
    }

    fn fullscreen_request(&mut self, surface: ToplevelSurface, _output: Option<wl_output::WlOutput>) {
        self.set_fullscreen_surface(&surface, true);
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        self.set_fullscreen_surface(&surface, false);
    }

    fn move_request(&mut self, surface: ToplevelSurface, _seat: wl_seat::WlSeat, _serial: Serial) {
        self.wm_move_request(&surface);
    }

    fn resize_request(
        &mut self,
        surface: ToplevelSurface,
        _seat: wl_seat::WlSeat,
        _serial: Serial,
        edges: xdg_toplevel::ResizeEdge,
    ) {
        self.wm_resize_request(&surface, edges);
    }

    fn title_changed(&mut self, _surface: ToplevelSurface) {
        self.needs_redraw = true;
    }

    fn app_id_changed(&mut self, _surface: ToplevelSurface) {}
}
delegate_xdg_shell!(Risc95);

impl XdgDecorationHandler for Risc95 {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        server_side(&toplevel);
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, _mode: DecoMode) {
        server_side(&toplevel);
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        server_side(&toplevel);
    }
}
delegate_xdg_decoration!(Risc95);

fn add_keyboard(seat: &mut Seat<Risc95>, config: &Config) -> Result<(), String> {
    let k = config.keyboard_settings();
    let xkb = XkbConfig { rules: "", model: &k.model, layout: &k.layout, variant: &k.variant, options: k.options.clone() };
    match seat.add_keyboard(xkb, 200, 25) {
        Ok(_) => {
            info!(layout = %k.layout, variant = %k.variant, options = ?k.options, model = %k.model, "keyboard layout");
            Ok(())
        }
        Err(err) => {
            warn!(?err, layout = %k.layout, "keyboard layout rejected, using us");
            seat.add_keyboard(XkbConfig { layout: "us", ..Default::default() }, 200, 25)
                .map(|_| ())
                .map_err(|e| format!("keyboard: {e:?}"))
        }
    }
}

pub fn server_side(toplevel: &ToplevelSurface) {
    toplevel.with_pending_state(|s| s.decoration_mode = Some(DecoMode::ServerSide));
    if toplevel.is_initial_configure_sent() {
        toplevel.send_pending_configure();
    }
}

impl SeatHandler for Risc95 {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Risc95> {
        &mut self.seat_state
    }

    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&WlSurface>) {
        let client = focused.and_then(|s| self.display_handle.get_client(s.id()).ok());
        set_data_device_focus(&self.display_handle, seat, client.clone());
        set_primary_focus(&self.display_handle, seat, client);
    }

    fn cursor_image(&mut self, _seat: &Seat<Self>, image: CursorImageStatus) {
        self.cursor_status = image;
    }
}
delegate_seat!(Risc95);

impl smithay::wayland::tablet_manager::TabletSeatHandler for Risc95 {
    fn tablet_tool_image(&mut self, _tool: &smithay::backend::input::TabletToolDescriptor, image: CursorImageStatus) {
        self.cursor_status = image;
    }
}
delegate_cursor_shape!(Risc95);

impl SelectionHandler for Risc95 {
    type SelectionUserData = ();
}

impl DataDeviceHandler for Risc95 {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device_state
    }
}
impl ClientDndGrabHandler for Risc95 {}
impl ServerDndGrabHandler for Risc95 {}
delegate_data_device!(Risc95);

impl PrimarySelectionHandler for Risc95 {
    fn primary_selection_state(&self) -> &PrimarySelectionState {
        &self.primary_selection_state
    }
}
delegate_primary_selection!(Risc95);

impl OutputHandler for Risc95 {}
delegate_output!(Risc95);

delegate_presentation!(Risc95);
delegate_viewporter!(Risc95);
delegate_single_pixel_buffer!(Risc95);

impl FractionalScaleHandler for Risc95 {
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        smithay::wayland::compositor::with_states(&surface, |states| {
            with_fractional_scale(states, |fs| fs.set_preferred_scale(1.0));
        });
    }
}
delegate_fractional_scale!(Risc95);

impl XdgActivationHandler for Risc95 {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.activation_state
    }

    fn token_created(&mut self, _token: XdgActivationToken, _data: XdgActivationTokenData) -> bool {
        true
    }

    fn request_activation(&mut self, _token: XdgActivationToken, data: XdgActivationTokenData, surface: WlSurface) {
        if data.timestamp.elapsed().as_secs() < 10 {
            self.wm_activate_surface(&surface);
        }
    }
}
delegate_xdg_activation!(Risc95);

#[allow(dead_code)]
fn _toplevel_state_marker(_: xdg_toplevel::State) {}
