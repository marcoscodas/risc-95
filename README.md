# RISC-95

![Desktop with the Start menu open](docs/screenshots/desktop.png)

A hardware-accelerated, lightweight desktop environment for RISC-V processors, written in Rust and styled after Windows 95. The GPU draws the desktop, and it uses about 90 MB of RAM, against roughly 400 MB for XFCE on the same board ([benchmarks](docs/benchmarks.md)). It boots straight to the desktop with no login screen.

It was built for the SiFive HiFive Premier P550 (ESWIN EIC7700, PowerVR GPU), which is the only board it has been tested on.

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

## Known problems

- X11 programs don't run. Xwayland's glamor crashes on this GPU driver, so there is no Xwayland support.
- Full-screen video is still composited instead of going straight to a display plane.

## License

[MIT](LICENSE). The DejaVu fonts in `risc95-ui/assets` and the protocol file in `risc95/protocols` keep their own licenses.

Not affiliated with RISC-V International or Microsoft.
