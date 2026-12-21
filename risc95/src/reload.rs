//! Live config: `risc95 ctl reload-config` re-reads the file and applies what changed.

use serde_json::{json, Value};
use smithay::input::keyboard::XkbConfig;
use tracing::{info, warn};

use crate::{
    config::{parse_color, Config, KeyboardSettings},
    state::Risc95,
};

impl Risc95 {
    pub fn reload_config(&mut self) -> Value {
        match self.apply_new_config() {
            Ok(changed) => {
                info!(?changed, "config reloaded");
                json!({"ok": true, "changed": changed})
            }
            Err(error) => {
                warn!(%error, "config reload failed, keeping the old config");
                json!({"error": error})
            }
        }
    }

    fn apply_new_config(&mut self) -> Result<Vec<&'static str>, String> {
        let new = Config::try_load(self.config_path.as_deref())?;
        let old = self.config.clone();
        let mut changed = Vec::new();

        // The keyboard goes first: it is the only step that can still fail after parsing.
        let keys = new.keyboard_settings();
        if keys != old.keyboard_settings() {
            self.apply_keyboard(&keys)?;
            changed.push("keyboard");
        }
        if new.theme.desktop != old.theme.desktop {
            let color = parse_color(&new.theme.desktop).ok_or("bad theme.desktop")?;
            self.shell.set_desktop_color(color);
            changed.push("theme.desktop");
        }
        if new.theme.wallpaper != old.theme.wallpaper {
            changed.push("theme.wallpaper");
        }
        if new.theme.wallpaper_mode != old.theme.wallpaper_mode {
            changed.push("theme.wallpaper_mode");
        }
        self.shell.wallpaper.set(&new.theme.wallpaper, new.theme.wallpaper_mode, self.output_size);
        if new.clock.h24 != old.clock.h24 {
            changed.push("clock.h24");
        }
        if new.clock.show_date != old.clock.show_date {
            changed.push("clock.show_date");
        }
        self.shell.tray.set_clock_format(new.clock.h24, new.clock.show_date);
        if new.terminal != old.terminal {
            changed.push("terminal");
        }
        self.config = new;
        self.needs_redraw = true;
        Ok(changed)
    }

    fn apply_keyboard(&mut self, k: &KeyboardSettings) -> Result<(), String> {
        let keyboard = self.seat.get_keyboard().ok_or("no keyboard")?;
        let xkb = XkbConfig { rules: "", model: &k.model, layout: &k.layout, variant: &k.variant, options: k.options.clone() };
        keyboard.set_xkb_config(self, xkb).map_err(|e| format!("keyboard layout rejected: {e:?}"))?;
        info!(layout = %k.layout, variant = %k.variant, options = ?k.options, model = %k.model, "keyboard layout");
        Ok(())
    }
}
