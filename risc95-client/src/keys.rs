//! Keyboard maps through libxkbcommon, loaded at run time so nothing links at build time.

use std::ffi::c_char;
use std::ptr;
use xkbcommon_dl::{
    xkb_context, xkb_context_flags, xkb_keymap, xkb_keymap_compile_flags, xkb_keymap_format, xkb_state,
    xkb_state_component, xkbcommon_option, XkbCommon, XKB_MOD_NAME_ALT, XKB_MOD_NAME_CTRL, XKB_MOD_NAME_SHIFT,
};

pub const BACKSPACE: u32 = 0xff08;
pub const TAB: u32 = 0xff09;
pub const RETURN: u32 = 0xff0d;
pub const ESCAPE: u32 = 0xff1b;
pub const HOME: u32 = 0xff50;
pub const LEFT: u32 = 0xff51;
pub const UP: u32 = 0xff52;
pub const RIGHT: u32 = 0xff53;
pub const DOWN: u32 = 0xff54;
pub const PAGE_UP: u32 = 0xff55;
pub const PAGE_DOWN: u32 = 0xff56;
pub const END: u32 = 0xff57;
pub const KP_ENTER: u32 = 0xff8d;
pub const F11: u32 = 0xffc8;
pub const DELETE: u32 = 0xffff;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

pub struct Xkb {
    lib: &'static XkbCommon,
    ctx: *mut xkb_context,
    keymap: *mut xkb_keymap,
    state: *mut xkb_state,
}

impl Xkb {
    /// None when libxkbcommon is not installed.
    pub fn new() -> Option<Xkb> {
        let lib = xkbcommon_option()?;
        // SAFETY: plain constructor call on the loaded library.
        let ctx = unsafe { (lib.xkb_context_new)(xkb_context_flags::XKB_CONTEXT_NO_FLAGS) };
        if ctx.is_null() {
            return None;
        }
        Some(Xkb { lib, ctx, keymap: ptr::null_mut(), state: ptr::null_mut() })
    }

    /// Replaces the keymap with one given as text (the compositor's wl_keyboard keymap).
    pub fn set_keymap(&mut self, text: &str) -> bool {
        let Ok(c) = std::ffi::CString::new(text.trim_end_matches('\0')) else { return false };
        // SAFETY: ctx is valid; c is NUL terminated; old objects are released once.
        unsafe {
            let km = (self.lib.xkb_keymap_new_from_string)(
                self.ctx,
                c.as_ptr(),
                xkb_keymap_format::XKB_KEYMAP_FORMAT_TEXT_V1,
                xkb_keymap_compile_flags::XKB_KEYMAP_COMPILE_NO_FLAGS,
            );
            if km.is_null() {
                return false;
            }
            let st = (self.lib.xkb_state_new)(km);
            if st.is_null() {
                (self.lib.xkb_keymap_unref)(km);
                return false;
            }
            self.release();
            self.keymap = km;
            self.state = st;
        }
        true
    }

    fn release(&mut self) {
        // SAFETY: each pointer is either null or owned by us.
        unsafe {
            if !self.state.is_null() {
                (self.lib.xkb_state_unref)(self.state);
            }
            if !self.keymap.is_null() {
                (self.lib.xkb_keymap_unref)(self.keymap);
            }
        }
        self.state = ptr::null_mut();
        self.keymap = ptr::null_mut();
    }

    pub fn has_keymap(&self) -> bool {
        !self.state.is_null()
    }

    pub fn update_mask(&mut self, depressed: u32, latched: u32, locked: u32, group: u32) {
        if self.state.is_null() {
            return;
        }
        // SAFETY: state is valid.
        unsafe { (self.lib.xkb_state_update_mask)(self.state, depressed, latched, locked, 0, 0, group) };
    }

    /// Keycode is the evdev code plus 8, as xkb expects.
    pub fn sym_and_text(&self, evdev: u32) -> (u32, String) {
        if self.state.is_null() {
            return (0, String::new());
        }
        let code = evdev + 8;
        let mut buf = [0 as c_char; 16];
        // SAFETY: state is valid; buf length is passed.
        unsafe {
            let sym = (self.lib.xkb_state_key_get_one_sym)(self.state, code);
            let n = (self.lib.xkb_state_key_get_utf8)(self.state, code, buf.as_mut_ptr(), buf.len());
            let bytes: Vec<u8> = buf[..(n.max(0) as usize).min(15)].iter().map(|&c| c as u8).collect();
            (sym, String::from_utf8_lossy(&bytes).into_owned())
        }
    }

    pub fn repeats(&self, evdev: u32) -> bool {
        // SAFETY: keymap is valid when non-null.
        !self.keymap.is_null() && unsafe { (self.lib.xkb_keymap_key_repeats)(self.keymap, evdev + 8) != 0 }
    }

    pub fn mods(&self) -> Mods {
        if self.state.is_null() {
            return Mods::default();
        }
        let on = |name: &[u8]| {
            // SAFETY: name is NUL terminated; state is valid.
            unsafe {
                (self.lib.xkb_state_mod_name_is_active)(
                    self.state,
                    name.as_ptr() as *const c_char,
                    xkb_state_component::XKB_STATE_MODS_EFFECTIVE,
                ) > 0
            }
        };
        Mods { ctrl: on(XKB_MOD_NAME_CTRL), shift: on(XKB_MOD_NAME_SHIFT), alt: on(XKB_MOD_NAME_ALT) }
    }
}

impl Drop for Xkb {
    fn drop(&mut self) {
        self.release();
        // SAFETY: ctx is owned by us.
        unsafe { (self.lib.xkb_context_unref)(self.ctx) };
    }
}
