#!/usr/bin/env python3
"""mkedid.py OUT [wide]: a plain 1920x1080@60 (or 2560x1080@60) monitor description, for tests without a monitor.

Load it with: cat OUT > /sys/kernel/debug/dri/0/HDMI-A-1/edid_override
Remove it with: printf reset > the same file (no newline), or a real monitor will be misread."""
import sys
e = bytearray(128)
e[0:8] = bytes([0, 255, 255, 255, 255, 255, 255, 0])
e[8:10] = bytes([0x4A, 0x6F]); e[16], e[17] = 1, 36          # maker, week, year
e[18], e[19] = 1, 3                                           # EDID 1.3
e[20:25] = bytes([0x80, 52, 29, 120, 0x0A])                   # digital, 52x29 cm, gamma 2.2
e[25:35] = bytes([0xEE, 0x91, 0xA3, 0x54, 0x4C, 0x99, 0x26, 0x0F, 0x50, 0x54])
e[38:54] = bytes([1, 1] * 8)
def dtd(clk, ha, hb, hf, hs, va, vb, vf, vs):
    d = bytearray(18); d[0], d[1] = clk & 255, clk >> 8
    d[2], d[3], d[4] = ha & 255, hb & 255, (ha >> 8) << 4 | hb >> 8
    d[5], d[6], d[7] = va & 255, vb & 255, (va >> 8) << 4 | vb >> 8
    d[8], d[9], d[10] = hf & 255, hs & 255, (vf & 15) << 4 | vs & 15
    d[11] = (hf >> 8) << 6 | (hs >> 8) << 4 | (vf >> 4) << 2 | vs >> 4
    d[12], d[13], d[14] = 520 & 255, 290 & 255, (520 >> 8) << 4 | 290 >> 8
    d[17] = 0x1E
    return d
wide = "wide" in sys.argv[2:]
e[54:72] = dtd(18125, 2560, 160, 48, 32, 1080, 31, 3, 10) if wide else dtd(14850, 1920, 280, 88, 44, 1080, 45, 4, 5)
e[72:90] = bytes([0, 0, 0, 0xFC, 0]) + b"R95 TEST\n    "
e[90:108] = bytes([0, 0, 0, 0xFD, 0, 50, 75, 30, 83, 20, 0, 10]) + b"      "
e[108:126] = bytes([0, 0, 0, 0x10, 0]) + bytes(13)
e[127] = -sum(e[:127]) & 255
open(sys.argv[1], "wb").write(e)