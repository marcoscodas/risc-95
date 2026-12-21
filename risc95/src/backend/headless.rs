use std::{fs::File, time::Duration};

use smithay::{
    backend::{
        allocator::{gbm::GbmDevice, Fourcc},
        egl::{EGLContext, EGLDevice, EGLDisplay},
        renderer::{
            damage::OutputDamageTracker,
            gles::{GlesRenderbuffer, GlesRenderer},
            ImportDma, Offscreen,
        },
    },
    output::{Mode, Output, PhysicalProperties, Scale, Subpixel},
    reexports::calloop::{
        timer::{TimeoutAction, Timer},
        LoopHandle,
    },
    utils::{Physical, Size, Transform},
    wayland::dmabuf::DmabufFeedbackBuilder,
};
use tracing::{info, warn};

use crate::state::Risc95;

pub struct Headless {
    pub renderer: GlesRenderer,
    pub buffer: GlesRenderbuffer,
    pub tracker: OutputDamageTracker,
    pub size: Size<i32, Physical>,
    pub age: usize,
}

struct Gpu {
    renderer: GlesRenderer,
    /// The device EGL runs on; the display card when it can.
    path: String,
    main_device: libc::dev_t,
}

fn open_gpu(path: &str) -> Result<Gpu, String> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| format!("{path}: {e}"))?;
    let gbm: GbmDevice<File> = GbmDevice::new(file).map_err(|e| format!("gbm: {e}"))?;
    let display = unsafe { EGLDisplay::new(gbm) }.map_err(|e| format!("egl display: {e}"))?;
    let device = EGLDevice::device_for_display(&display).map_err(|e| format!("egl device: {e}"))?;
    let node = device.try_get_render_node().ok().flatten();
    let main_device = super::client_render_device(node.map(|n| n.dev_id()))
        .ok_or("no device id for dmabuf feedback")?;
    let context = EGLContext::new(&display).map_err(|e| format!("egl context: {e}"))?;
    let renderer = unsafe { GlesRenderer::new(context) }.map_err(|e| format!("gles: {e}"))?;
    Ok(Gpu { renderer, main_device, path: path.to_string() })
}

fn make_gpu() -> Result<Gpu, String> {
    let mut last = String::new();
    for path in ["/dev/dri/card0", "/dev/dri/renderD128"] {
        match open_gpu(path) {
            Ok(gpu) => {
                info!(%path, "renderer ready");
                return Ok(gpu);
            }
            Err(err) => {
                warn!(%path, %err, "gpu init failed");
                last = err;
            }
        }
    }
    Err(last)
}

pub fn init(
    state: &mut Risc95,
    handle: &LoopHandle<'static, Risc95>,
    size: (i32, i32),
) -> Result<(), String> {
    let mut gpu = make_gpu()?;
    let phys: Size<i32, Physical> = size.into();
    let buffer = gpu
        .renderer
        .create_buffer(Fourcc::Abgr8888, (size.0, size.1).into())
        .map_err(|e| format!("renderbuffer: {e:?}"))?;

    let formats = gpu.renderer.dmabuf_formats();
    let feedback = DmabufFeedbackBuilder::new(gpu.main_device, formats)
        .build()
        .map_err(|e| format!("dmabuf feedback: {e}"))?;
    let global = state
        .dmabuf_state
        .create_global_with_default_feedback::<Risc95>(&state.display_handle, &feedback);
    state.dmabuf_global = Some(global);
    crate::wl_drm::create_global(&state.display_handle, gpu.path.as_ref(), gpu.renderer.dmabuf_formats().iter().map(|f| f.code));

    let output = Output::new(
        "HEADLESS-1".into(),
        PhysicalProperties { size: (0, 0).into(), subpixel: Subpixel::Unknown, make: "RISC-95".into(), model: "Headless".into() },
    );
    let mode = Mode { size: size.into(), refresh: 60_000 };
    output.create_global::<Risc95>(&state.display_handle);
    output.change_current_state(Some(mode), Some(Transform::Normal), Some(Scale::Integer(1)), Some((0, 0).into()));
    output.set_preferred(mode);
    state.space.map_output(&output, (0, 0));
    state.output = Some(output);

    state.backend = Some(Headless {
        renderer: gpu.renderer,
        buffer,
        tracker: OutputDamageTracker::new(phys, 1.0, Transform::Normal),
        size: phys,
        age: 0,
    });

    let period = Duration::from_millis(16);
    handle
        .insert_source(Timer::from_duration(period), move |_, _, state| {
            crate::render::tick(state);
            TimeoutAction::ToDuration(period)
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}
