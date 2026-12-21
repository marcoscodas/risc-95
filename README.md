<img src="assets/logo/risc95-256.png" alt="" width="128">

# RISC-95

A small Wayland desktop for RISC-V boards, written in Rust and styled after Windows 95. The compositor, taskbar, Start menu and window frames are one program. It boots straight to the desktop with no login screen.

It was built for the SiFive HiFive Premier P550 (ESWIN EIC7700, PowerVR GPU), which is the only board it has been tested on.

![Desktop with the Start menu open](docs/screenshots/desktop.png)

| | |
|---|---|
| ![RISC-95 Write](docs/screenshots/write.png) | ![RISC-95 File Commander](docs/screenshots/commander.png) |
| Write, a Markdown editor | File Commander, two panels |

![Volume popup](docs/screenshots/volume.png)

## Requirements

- A P550 running ESWIN's Debian image, with its PowerVR driver packages
- A current stable Rust toolchain ([rustup](https://rustup.rs))
- About 10 minutes for the first build on the board

```sh
sudo apt install build-essential pkg-config libseat-dev libinput-dev libudev-dev \
  libgbm-dev libdrm-dev libegl-dev libgles-dev libxkbcommon-dev libwayland-dev \
  libvulkan-dev foot xdg-utils
```

## Install

On the board, as your normal user:

```sh
git clone https://github.com/marcoscodas/risc-95.git
cd risc-95
cargo build --release
dist/install.sh
```

The script asks for sudo. It installs to `/usr/local/bin`, disables lightdm and enables `risc95.service`, so RISC-95 starts at the next boot. Use `dist/install.sh --now` to switch right away; that ends your current session.

If RISC-95 fails three times in a minute, systemd starts lightdm instead. To go back for good, run `dist/uninstall.sh`.

## Keys

| Key | Action |
|---|---|
| Super | Start menu |
| Alt+Tab | Switch windows |
| Alt+F4 | Close window |
| Super+Left / Right | Fill half the screen |
| Super+Up / Down | Maximise / restore, then minimise |
| Ctrl+Alt+T | Terminal |
| Ctrl+Alt+Backspace | Restart RISC-95 |

File Commander uses the usual function keys, shown along the bottom of its window.

## Configuration

Settings covers the wallpaper, clock, keyboard layout and default browser. Everything else is in `~/.config/risc95/risc95.toml`; see [the commented example](dist/risc95.toml.example). Apply an edit without restarting:

```sh
risc95 ctl reload-config
```

The interface scales with screen height: 125% from 900 lines, 150% from 1080, 200% from 1440.

## Known problems

- X11 programs don't run. Xwayland's glamor crashes on this GPU driver, so there is no Xwayland support.
- Only ESWIN's Chromium 129 and mpv decode video in hardware. Firefox does not.
- Most testing was done over ssh with the HDMI output forced on. Real monitors have had little testing, so reports are welcome.
- Full-screen video is still composited instead of going straight to a display plane.

## Development

`BOARD=user@host scripts/bb.sh --release` copies the tree to a board and builds it there. The apps and `risc95-ui` also build and test on an ordinary Linux PC:

```sh
cargo test -p risc95-ui -p risc95-write -p risc95-commander -p risc95-settings -p webroute
```

- [Code layout](docs/architecture.md)
- [P550 hardware notes](docs/hardware.md): what the GPU driver can and can't do
- [Benchmarks against XFCE](docs/benchmarks.md)

## License

[MIT](LICENSE). The DejaVu fonts in `risc95-ui/assets` and the protocol file in `risc95/protocols` keep their own licenses.

Not affiliated with RISC-V International or Microsoft.
