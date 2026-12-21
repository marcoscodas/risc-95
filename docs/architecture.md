# Code layout

| Crate | What it is |
|---|---|
| `risc95` | compositor and shell, built on Smithay 0.7.1 |
| `risc95-ui` | drawing and layout on the CPU (tiny-skia, fontdue); no Wayland or GL |
| `risc95-client` | the small Wayland client library the apps share |
| `risc95-settings`, `risc95-write`, `risc95-commander` | the apps |
| `webroute` | default browser handler: sends video sites to one browser and other links to another |

## risc95

- `state.rs`: the main state struct and the Smithay protocol handlers.
- `wm.rs`: windows, focus, move, resize, snap and Alt+Tab. Moving a window is live. Resizing draws an outline and applies on release, so slow programs relayout once.
- `shell.rs`: connects the taskbar, Start menu and popups from `risc95-ui` to the scene. A piece is redrawn only when its inputs change.
- `tray.rs`: clock, volume and network.
- `render.rs`: builds the element list, top to bottom.
- `backend/drm.rs`: the real display, through libseat, libinput and Smithay's `DrmCompositor`.
- `backend/headless.rs`: the same scene in an offscreen buffer, for tests over ssh.
- `launch.rs`: starts programs and shows the busy pointer until their window opens.
- `preload.rs`: reads the browser into the page cache at idle priority.
- `wl_drm.rs`: an old protocol the PowerVR Vulkan driver still needs.

Window decorations are always drawn by the server.

## Control socket

`risc95 ctl` talks to `$XDG_RUNTIME_DIR/risc95.sock`. One request per line, one line of JSON back. It is enough to script the whole desktop:

```sh
risc95 --backend headless --size 1280x800 --socket test &
export RISC95_CTL=$XDG_RUNTIME_DIR/test.sock
risc95 ctl launch foot
risc95 ctl windows
risc95 ctl keycombo super+left
risc95 ctl screenshot /tmp/desktop.png
risc95 ctl quit
```

Other commands: `state`, `focus ID`, `close ID`, `menu open|close`, `click X Y`, `dblclick X Y`, `pointer-move X Y`, `pointer-button left press`, `key NAME press`, `type TEXT`, `reload-config`.

Set `RISC95_DRY_POWER=1` on a test instance, so its Shut Down entry does nothing and it leaves the session environment alone.
