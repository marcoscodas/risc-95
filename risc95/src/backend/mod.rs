pub mod drm;
pub mod headless;

use std::os::unix::fs::MetadataExt;

/// Device id that clients should render on. The KMS card (es_drm) has no render
/// node, so Mesa clients pointed at it fall back to software; the PowerVR render
/// node is what weston advertises and what gives them the GPU driver.
pub fn client_render_device(egl_node: Option<libc::dev_t>) -> Option<libc::dev_t> {
    let mut nodes: Vec<_> = std::fs::read_dir("/dev/dri")
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("renderD"))
        .collect();
    nodes.sort_by_key(|e| e.file_name());
    nodes.first().and_then(|e| e.metadata().ok()).map(|m| m.rdev()).or(egl_node)
}
