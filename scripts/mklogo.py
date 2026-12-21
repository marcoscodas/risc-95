#!/usr/bin/env python3
"""mklogo.py: draw the RISC-95 logo as pixel art and write every form of it.

A waving flag that breaks up into pixels on its left, cut by a V into panes.
Usage: scripts/mklogo.py [--preview FILE]
Writes assets/logo/risc95-SIZE.png and dist/fastfetch/logo.ans (half blocks, 24-bit colour).
"""
import math, os, sys
from PIL import Image

NAVY, GOLD, BLUE, TEAL, RED = (40, 50, 114), (253, 181, 21), (58, 110, 165), (0, 128, 128), (196, 62, 48)
INK = (16, 16, 24)


class Shape:
    """Where the flag sits in the unit square, and how its trail breaks up."""
    def __init__(self, x0, top, bottom, wave, gap, rows, cols, block, shrink):
        self.x0, self.top, self.bottom, self.wave, self.gap = x0, top, bottom, wave, gap
        self.rows, self.cols, self.block, self.shrink = rows, cols, block, shrink

    def lift(self, x):
        """How far the flag is raised at x (one gentle wave)."""
        return self.wave * math.sin((x - self.x0) / (1 - self.x0) * 2 * math.pi)


def shape_for(n):
    if n <= 32:  # small: a bigger flag, thin lines and a short trail, to stay readable
        return Shape(0.17, 0.09, 0.91, 0.07, 0.5 / (n * 0.8), 5, 2, 0.09, 0.03)
    return Shape(0.27, 0.17, 0.83, 0.065, max(0.028, 0.75 / (n * 0.7)), 7, 4, 0.062, 0.011)


def pane(u, v, gap):
    """Colour at flag coordinates u, v (0..1), or None on a gap between panes."""
    arm = 0.5 - abs(u - 0.5)          # 0 at the sides, .5 in the middle
    start, end = 0.12, 0.5            # the V's arms: where they are at the top and bottom
    edge = start + (end - start) * v
    d = arm - edge
    if abs(d) < gap * 1.15:
        return None
    if d > 0:
        return GOLD
    if abs(v - 0.5) < gap * 0.62:
        return None
    if u < 0.5:
        return RED if v < 0.5 else NAVY
    return BLUE if v < 0.5 else TEAL


def flag(n, s):
    """The flag on an n x n grid, without its outline."""
    im = Image.new("RGBA", (n, n))
    for py in range(n):
        for px in range(n):
            x, y = (px + 0.5) / n, (py + 0.5) / n
            if x < s.x0 or x > 0.965:
                continue
            u, v = (x - s.x0) / (0.965 - s.x0), (y + s.lift(x) - s.top) / (s.bottom - s.top)
            if 0 <= v <= 1:
                im.putpixel((px, py), (pane(u, v, s.gap) or INK) + (255,))
    return im


def trail(im, n, s):
    """Blocks that come loose from the left edge, smaller and sparser further out."""
    for r in range(s.rows):
        v = (r + 0.5) / s.rows
        colour = INK if r % 3 == 0 else (RED if v < 0.5 else NAVY)
        for c in range(s.cols):
            if (r + c) % 2 and c > 0:
                continue
            size = max(1, round(n * (s.block - s.shrink * c)))
            x = s.x0 - 0.035 - 0.068 * c
            y = s.top + v * (s.bottom - s.top) - s.lift(x)
            left, top = round(x * n - size / 2), round(y * n - size / 2)
            for yy in range(top, top + size):
                for xx in range(left, left + size):
                    if 0 <= xx < n and 0 <= yy < n and im.getpixel((xx, yy))[3] == 0:
                        im.putpixel((xx, yy), colour + (255,))

def border(im, n):
    """Dark edge around the flag, on the flag's own outer pixels."""
    src = im.copy()
    for y in range(n):
        for x in range(n):
            if src.getpixel((x, y))[3] == 0:
                continue
            near = [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
            if any(not (0 <= a < n and 0 <= b < n) or src.getpixel((a, b))[3] == 0 for a, b in near):
                im.putpixel((x, y), INK + (255,))


def draw(n):
    s = shape_for(n)
    im = flag(n, s)
    if n >= 24:
        border(im, n)
    trail(im, n, s)
    return im


def ansi(im):
    """Two pixels per character cell. Dark pixels turn light, to show on a dark terminal."""
    def tone(p):
        return None if p[3] == 0 else ((232, 228, 216) if p[:3] == INK else ((74, 92, 190) if p[:3] == NAVY else p[:3]))
    out = []
    for y in range(0, im.height, 2):
        line, w = "", im.width
        for x in range(w):
            a = tone(im.getpixel((x, y)))
            b = tone(im.getpixel((x, y + 1))) if y + 1 < im.height else None
            if a is None and b is None:
                line += "\x1b[0m "
            elif b is None:
                line += "\x1b[0;38;2;%d;%d;%dm▀" % a
            elif a is None:
                line += "\x1b[0;38;2;%d;%d;%dm▄" % b
            else:
                line += "\x1b[38;2;%d;%d;%d;48;2;%d;%d;%dm▀" % (a + b)
        out.append(line + "\x1b[0m")
    return "\n".join(out) + "\n"


def main():
    if len(sys.argv) > 2 and sys.argv[1] == "--preview":
        sheet, x = Image.new("RGB", (1180, 420), (200, 196, 188)), 10
        for n, k in ((72, 4), (32, 6), (24, 8), (20, 8), (16, 9)):
            im = draw(n).resize((n * k, n * k), Image.NEAREST)
            sheet.paste(im, (x, 10), im)
            x += n * k + 10
        sheet.save(sys.argv[2])
        return
    root = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
    logo, fetch = os.path.join(root, "assets", "logo"), os.path.join(root, "dist", "fastfetch")
    os.makedirs(logo, exist_ok=True)
    os.makedirs(fetch, exist_ok=True)
    for n in (16, 20, 24, 32, 48, 60, 64, 72, 96):
        draw(n).save(os.path.join(logo, "risc95-%d.png" % n))
    for k in (2, 4, 8):
        draw(64).resize((64 * k, 64 * k), Image.NEAREST).save(os.path.join(logo, "risc95-%d.png" % (64 * k)))
    with open(os.path.join(fetch, "logo.ans"), "w", encoding="utf-8") as f:
        f.write(ansi(draw(40)))


if __name__ == "__main__":
    main()