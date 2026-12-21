#!/usr/bin/env bash
# Install RISC-95 on the board. Run as the desktop user; sudo is used for system paths.
# Usage: dist/install.sh [BIN_DIR] [--now]
#   BIN_DIR  where risc95 and webroute were built (default: target/release)
#   --now    switch now: stop lightdm and start risc95 (default: switch at next boot)
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN_DIR="$HERE/../target/release"
NOW=0
for arg in "$@"; do
  case "$arg" in
    --now) NOW=1 ;;
    *) BIN_DIR="$arg" ;;
  esac
done

say() { printf '==> %s\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

[[ -x "$BIN_DIR/risc95" ]] || die "no risc95 binary in $BIN_DIR"
[[ -x "$BIN_DIR/webroute" ]] || die "no webroute binary in $BIN_DIR"
[[ -x "$BIN_DIR/risc95-settings" ]] || die "no risc95-settings binary in $BIN_DIR"
[[ -x "$BIN_DIR/risc95-write" ]] || die "no risc95-write binary in $BIN_DIR"
[[ -x "$BIN_DIR/risc95-commander" ]] || die "no risc95-commander binary in $BIN_DIR"
command -v xdg-mime >/dev/null || die "xdg-mime not found (install xdg-utils)"

say "binaries: $BIN_DIR -> /usr/local/bin"
sudo install -m 0755 "$BIN_DIR/risc95" /usr/local/bin/risc95
sudo install -m 0755 "$BIN_DIR/webroute" /usr/local/bin/webroute
sudo install -m 0755 "$BIN_DIR/risc95-settings" /usr/local/bin/risc95-settings
sudo install -m 0755 "$BIN_DIR/risc95-write" /usr/local/bin/risc95-write
sudo install -m 0755 "$BIN_DIR/risc95-commander" /usr/local/bin/risc95-commander

say "chromium flags: /etc/chromium.d/risc95-wayland"
if [[ -d /etc/chromium.d ]]; then
  sudo install -m 0644 "$HERE/chromium.d/risc95-wayland" /etc/chromium.d/risc95-wayland
else
  say "  /etc/chromium.d not found, skipped"
fi

if ! command -v chvt >/dev/null; then
  say "installing kbd (provides chvt, used by risc95.service)"
  sudo apt-get install -y kbd
fi

say "systemd unit: /etc/systemd/system/risc95.service"
sed "s/^User=.*/User=$(id -un)/" "$HERE/risc95.service" | sudo tee /etc/systemd/system/risc95.service >/dev/null
sudo install -m 0644 "$HERE/risc95-vt.service" /etc/systemd/system/risc95-vt.service
sudo systemctl daemon-reload

say "config: ~/.config/risc95/risc95.toml"
mkdir -p "$HOME/.config/risc95"
if [[ -e "$HOME/.config/risc95/risc95.toml" ]]; then
  say "  exists, left unchanged"
else
  install -m 0644 "$HERE/risc95.toml.example" "$HOME/.config/risc95/risc95.toml"
  say "  created from risc95.toml.example"
fi

say "vulkan: workaround for the PowerVR window bug (see dist/vulkan/pvr_surface_room.c)"
if [[ -e /usr/include/vulkan/vk_layer.h ]] && command -v cc >/dev/null; then
  layer="$(mktemp)"
  cc -O2 -Wall -shared -fPIC -fvisibility=hidden -o "$layer" "$HERE/vulkan/pvr_surface_room.c" -lpthread
  sudo install -m 0644 "$layer" /usr/local/lib/libVkLayer_risc95_pvr_surface_room.so
  rm -f "$layer"
  sudo install -D -m 0644 "$HERE/vulkan/VkLayer_RISC95_pvr_surface_room.json" /etc/vulkan/implicit_layer.d/VkLayer_RISC95_pvr_surface_room.json
else
  say "  skipped: needs a C compiler and libvulkan-dev"
fi

say "logo: /usr/local/share/risc95"
sudo install -d /usr/local/share/risc95
sudo install -m 0644 "$HERE/fastfetch/logo.ans" /usr/local/share/risc95/logo.ans

say "fastfetch: ~/.config/fastfetch/config.jsonc"
command -v fastfetch >/dev/null || sudo apt-get install -y fastfetch
mkdir -p "$HOME/.config/fastfetch"
if [[ -e "$HOME/.config/fastfetch/config.jsonc" ]]; then
  say "  exists, left alone"
else
  install -m 0644 "$HERE/fastfetch/config.jsonc" "$HOME/.config/fastfetch/config.jsonc"
  say "  created from fastfetch/config.jsonc"
fi

say "terminal: ~/.config/foot/foot.ini"
mkdir -p "$HOME/.config/foot"
if [[ -e "$HOME/.config/foot/foot.ini" ]]; then
  say "  exists, left alone"
else
  install -m 0644 "$HERE/foot.ini" "$HOME/.config/foot/foot.ini"
  say "  created from foot.ini"
fi

NEOFETCH="$HOME/.config/neofetch/config.conf"
if grep -q '^image_source="auto"$' "$NEOFETCH" 2>/dev/null; then
  say "neofetch: RISC-95 logo in $NEOFETCH"
  sed -i 's|^image_source="auto"$|image_source="/usr/local/share/risc95/logo.ans"|' "$NEOFETCH"
fi

say "desktop entry: ~/.local/share/applications/webroute.desktop"
mkdir -p "$HOME/.local/share/applications"
say "mpv: ~/.config/mpv/mpv.conf"
mkdir -p "$HOME/.config/mpv"
if [[ -e "$HOME/.config/mpv/mpv.conf" ]]; then
  say "  exists, left alone"
else
  install -m 0644 "$HERE/mpv.conf" "$HOME/.config/mpv/mpv.conf"
  say "  created from mpv.conf"
fi

install -m 0644 "$HERE/webroute.desktop" "$HOME/.local/share/applications/webroute.desktop"
install -m 0644 "$HERE/risc95-settings.desktop" "$HOME/.local/share/applications/risc95-settings.desktop"
install -m 0644 "$HERE/risc95-write.desktop" "$HOME/.local/share/applications/risc95-write.desktop"
install -m 0644 "$HERE/risc95-commander.desktop" "$HOME/.local/share/applications/risc95-commander.desktop"
if command -v update-desktop-database >/dev/null; then
  update-desktop-database "$HOME/.local/share/applications"
fi

say "default handler for x-scheme-handler/http, x-scheme-handler/https, text/html: webroute.desktop"
for mime in x-scheme-handler/http x-scheme-handler/https text/html; do
  xdg-mime default webroute.desktop "$mime"
done
say "default file browser: risc95-commander.desktop"
xdg-mime default risc95-commander.desktop inode/directory

say "display manager: disable lightdm, enable risc95"
sudo systemctl disable lightdm
sudo systemctl enable risc95

if [[ "$NOW" == 1 ]]; then
  say "--now: stopping lightdm and starting risc95 (ends the current desktop session)"
  sudo systemctl stop lightdm
  sudo systemctl start risc95
else
  say "risc95 starts at next boot; rerun with --now to switch now"
fi
say "done"
