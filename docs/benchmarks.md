# Benchmarks against XFCE

P550, HDMI output forced on at 1920x1080@60, no monitor attached. Same user and programs on both. XFCE ran xfwm4 with compositing, started by lightdm with autologin. Two rounds each, December 2026.

CPU is percent of one core out of four. "Desktop" means Xorg plus xfwm4 for XFCE, and the `risc95` process for RISC-95.

| | XFCE | RISC-95 |
|---|---|---|
| Start with a cold disk cache | 8.1 to 9.5 s | 2.0 to 2.1 s |
| Memory used by the desktop | 370 to 415 MB | 87 to 88 MB |
| Open xfce4-terminal, not the first time | 0.90 to 0.95 s | 0.73 to 0.76 s |
| Desktop CPU, dragging a window | 16% | 7.5 to 7.8% |
| Desktop CPU, idle | 0.0% | 0.2 to 0.3% |
| Desktop CPU, 1080p30 in an mpv window | 4.1% | 2.8% |
| Desktop CPU, 1080p30 in Chromium 129 | 10% | 4.6% |
| Whole system CPU, 1080p30 in Chromium 129 | 59 to 62% | 61 to 64% |

No frames were dropped in either player on either desktop.

Start time ends when the panel and desktop are mapped (XFCE) or the first frame is drawn (RISC-95). Memory is the drop in `MemAvailable`. The whole-system figure includes 6 to 8% from the measuring script.
