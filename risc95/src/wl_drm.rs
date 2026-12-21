//! The old wl_drm protocol, for the PowerVR Vulkan driver. It loses the window without it, and it
//! allocates swapchain images as dumb buffers on the device named here. That must be the display
//! card: with the GPU's render node vkCreateSwapchainKHR fails with VK_ERROR_UNKNOWN.
//! EGL clients take their device from linux-dmabuf feedback instead.

use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use smithay::{
    backend::allocator::{
        dmabuf::{Dmabuf, DmabufFlags},
        Fourcc, Modifier,
    },
    reexports::wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource},
};
use tracing::{debug, info};

use crate::state::Risc95;
use protocol::wl_drm::{self, WlDrm};

#[allow(non_snake_case, non_upper_case_globals, non_camel_case_types, unused, clippy::all)]
mod protocol {
    use smithay::reexports::wayland_server::{self, protocol::*};

    pub mod __interfaces {
        use smithay::reexports::wayland_server::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/wayland-drm.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_server_code!("protocols/wayland-drm.xml");
}

const VERSION: u32 = 2;

pub struct DrmGlobal {
    /// The display card, /dev/dri/card0 on this board.
    device: PathBuf,
    formats: Vec<Fourcc>,
}

/// Offers wl_drm for the display card, with the formats the renderer can show.
pub fn create_global(dh: &DisplayHandle, card: &Path, formats: impl IntoIterator<Item = Fourcc>) {
    let device = card.to_path_buf();
    let mut formats: Vec<Fourcc> = formats.into_iter().collect();
    formats.sort_by_key(|f| *f as u32);
    formats.dedup();
    info!(device = %device.display(), formats = formats.len(), "wl_drm offered");
    dh.create_global::<Risc95, WlDrm, _>(VERSION, DrmGlobal { device, formats });
}

impl GlobalDispatch<WlDrm, DrmGlobal> for Risc95 {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, new: New<WlDrm>, global: &DrmGlobal, init: &mut DataInit<'_, Self>) {
        let drm = init.init(new, ());
        drm.device(global.device.to_string_lossy().into_owned());
        for f in &global.formats {
            drm.format(*f as u32);
        }
        if drm.version() >= 2 {
            drm.capabilities(wl_drm::Capability::Prime as u32);
        }
    }
}

struct Plane {
    offset: i32,
    stride: i32,
}

/// The layout is whatever the driver chose, which is what an invalid modifier means.
fn dmabuf(fd: OwnedFd, size: (i32, i32), format: u32, planes: [Plane; 3]) -> Option<Dmabuf> {
    let format = Fourcc::try_from(format).ok()?;
    if size.0 <= 0 || size.1 <= 0 {
        return None;
    }
    let mut builder = Dmabuf::builder(size, format, Modifier::Invalid, DmabufFlags::empty());
    for (i, p) in planes.iter().enumerate().filter(|(i, p)| *i == 0 || p.stride > 0) {
        let (offset, stride) = (u32::try_from(p.offset).ok()?, u32::try_from(p.stride).ok()?);
        builder.add_plane(fd.try_clone().ok()?, i as u32, offset, stride);
    }
    builder.build()
}

impl Dispatch<WlDrm, ()> for Risc95 {
    fn request(
        state: &mut Self,
        _: &Client,
        drm: &WlDrm,
        request: wl_drm::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        use wl_drm::Request as R;
        match request {
            // Dumb buffers and sharing them need no authentication.
            R::Authenticate { .. } => drm.authenticated(),
            R::CreatePrimeBuffer { id, name, width, height, format, offset0, stride0, offset1, stride1, offset2, stride2 } => {
                let planes = [(offset0, stride0), (offset1, stride1), (offset2, stride2)].map(|(offset, stride)| Plane { offset, stride });
                match dmabuf(name, (width, height), format, planes).filter(|b| state.can_import(b)) {
                    Some(buf) => {
                        debug!(width, height, format, "wl_drm buffer");
                        init.init(id, buf);
                    }
                    None => drm.post_error(wl_drm::Error::InvalidFormat, format!("cannot use a {width}x{height} buffer of format {format:#x}")),
                }
            }
            // Buffers by global name only work on the display's own card node.
            R::CreateBuffer { .. } | R::CreatePlanarBuffer { .. } => {
                drm.post_error(wl_drm::Error::InvalidName, "buffers by name are not supported".to_string());
            }
        }
    }
}