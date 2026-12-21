//! RISC-95 UI: pure drawing and layout for the taskbar, start menu and window frames.
//!
//! Every render function returns a tiny_skia Pixmap: 8 bits per channel, bytes in memory
//! ordered R, G, B, A, with premultiplied alpha. Read as a little-endian 32-bit word that is
//! DRM fourcc ABGR8888 (Wayland wl_shm format Abgr8888), so the compositor can upload the
//! bytes as they are, treating them as premultiplied.
//!
//! All geometry is in whole pixels. Each widget computes one layout struct that both the
//! drawing code and the hit-test code use, so what is drawn is what is clicked.

pub mod cursor;
pub mod desktop_entry;
pub mod filedialog;
pub mod frame;
pub mod icons;
pub mod logo;
pub mod popup;
pub mod startmenu;
pub mod switcher;
pub mod taskbar;
pub mod text;
pub mod theme;
pub mod tray;
pub mod widgets;

pub use tiny_skia::Pixmap;
