#!/usr/bin/env bash
# Undo install.sh: remove RISC-95, its unit and desktop entry, and re-enable lightdm.
# Usage: dist/uninstall.sh [--now]
#   --now  stop risc95 and start lightdm now (default: switch at next boot)
# Keeps ~/.config/risc95/risc95.toml (your settings).
set -euo pipefail

NOW=0
for arg in "$@"; do
  case "$arg" in
    --now) NOW=1 ;;
    *) printf 'error: unknown argument %s\n' "$arg" >&2; exit 1 ;;
  esac
done

say() { printf '==> %s\n' "$*"; }

if systemctl is-active --quiet risc95; then
  if [[ "$NOW" == 1 ]]; then
    say "stopping risc95"
    sudo systemctl stop risc95
  else
    say "risc95 is running; it stops at next boot (rerun with --now to stop it now)"
  fi
fi

if systemctl cat risc95.service >/dev/null 2>&1; then
  say "disable risc95"
  sudo systemctl disable risc95
fi

say "enable lightdm"
sudo systemctl enable lightdm
if [[ "$NOW" == 1 ]]; then
  say "starting lightdm"
  sudo systemctl start lightdm
fi

say "remove unit and binaries"
sudo rm -f /etc/systemd/system/risc95.service /etc/systemd/system/risc95-vt.service
sudo systemctl daemon-reload
sudo rm -f /usr/local/bin/risc95 /usr/local/bin/webroute /usr/local/bin/risc95-settings /usr/local/bin/risc95-write /usr/local/bin/risc95-commander

say "remove vulkan workaround"
sudo rm -f /usr/local/lib/libVkLayer_risc95_pvr_surface_room.so /etc/vulkan/implicit_layer.d/VkLayer_RISC95_pvr_surface_room.json

say "remove logo"
if [[ -f "$HOME/.config/neofetch/config.conf" ]]; then
  sed -i 's|^image_source="/usr/local/share/risc95/logo.ans"$|image_source="auto"|' "$HOME/.config/neofetch/config.conf"
fi
sudo rm -rf /usr/local/share/risc95

say "remove chromium flags"
sudo rm -f /etc/chromium.d/risc95-wayland

say "remove desktop entry"
rm -f "$HOME/.local/share/applications/webroute.desktop" "$HOME/.local/share/applications/risc95-settings.desktop" "$HOME/.local/share/applications/risc95-write.desktop" "$HOME/.local/share/applications/risc95-commander.desktop"
if command -v update-desktop-database >/dev/null; then
  update-desktop-database "$HOME/.local/share/applications"
fi

say "remove webroute lines from ~/.config/mimeapps.list"
MIMEAPPS="$HOME/.config/mimeapps.list"
if [[ -f "$MIMEAPPS" ]]; then
  sed -i -E '/^(x-scheme-handler\/https?|text\/html)=webroute\.desktop;?$/d; /^inode\/directory=risc95-commander\.desktop;?$/d' "$MIMEAPPS"
fi
say "note: the previous default browser is not restored; set it with xdg-mime if needed"
say "kept ~/.config/risc95/risc95.toml"
say "done"
