# P550 hardware notes

Measured on ESWIN's Debian image with the IMG 24.2 driver, December 2026.

## GPU (PowerVR AXM-8-256)

- EGL renders only into buffers without an explicit modifier. A swapchain allocated as `LINEAR` or with the vendor modifiers fails, so `backend/drm.rs` keeps the implicit ones only. Client buffers can be sampled with any modifier.
- `card0` is the display controller, `renderD128` is the GPU. EGL works on a GBM device made from `card0`.
- Xwayland's glamor aborts with "GLSL compile failure".
- Vulkan can import, sample and render to `LINEAR` dmabufs. It has no linear filtering for them, which is why wlroots refuses the driver.

## Vulkan windows

The driver needs three things before `vkcube-wayland` runs:

1. The compositor has to offer `wl_drm`. Without it every surface query returns `VK_ERROR_SURFACE_LOST_KHR`.
2. `wl_drm` has to name `card0`. The driver allocates swapchain images as dumb buffers there, and with `renderD128` it returns `VK_ERROR_UNKNOWN`.
3. The driver mistakes the Vulkan loader's surface record for its own, larger one. It reads uninitialised memory and writes up to 160 bytes past the end. `dist/vulkan/pvr_surface_room.c` is a small layer that hands it a padded copy.

`vkcube-wayland` ran cleanly 12 times out of 12 with the layer and crashed 8 out of 8 without it. Set `RISC95_DISABLE_SURFACE_ROOM=1` to turn the layer off, for example to check a newer driver. `scripts/vkwin.c` is a minimal test program.

## Video

The decoder is reached through ESWIN's `esmpp`. mpv (`--hwdec=esmpp`) and Chromium 129 from ESWIN's packages use it. Firefox 137 has the code, but its decoder check fails at startup and it falls back to software.

The community build of Chromium 156 has no H.264 and took about 30 seconds to load a page here. Its GPU path logs SharedImage errors, so the example config starts it with `--disable-gpu`.

## Testing without a monitor

```sh
echo on | sudo tee /sys/class/drm/card0-HDMI-A-1/status      # pretend a monitor is there
echo detect | sudo tee /sys/class/drm/card0-HDMI-A-1/status  # back to normal
```

That gives 1024x768. For another size, write an EDID from `scripts/mkedid.py` to `/sys/kernel/debug/dri/0/HDMI-A-1/edid_override` first, and `printf reset` to the same file afterwards. A real monitor is misread until you do.
