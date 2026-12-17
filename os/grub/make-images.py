#!/usr/bin/env python3
"""Regenerates the PNGs in os/grub/pikko (except logo.png and icons/pikko.png, the brand mark) with the standard library only.
Not run at build time: the PNGs are committed. Usage: make-images.py <pikko-dir>
Needs the Plutos mark (os/plymouth/pikko/mark.png) copied as logo.png first."""
import os
import struct
import sys
import zlib

INK = (0x16, 0x14, 0x1A)  # boot black
CORAL = (0xC9, 0x8E, 0x62)  # light rust
MIST = (0xF4, 0xE6, 0xD2)  # heart ice
SKY = (0x8C, 0xCB, 0xEA)  # haze
PEACH = (0xF4, 0xE6, 0xD2)


def png(path, w, h, rows):
    raw = b"".join(b"\x00" + bytes(v for px in row for v in px) for row in rows)

    def chunk(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

    data = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))
    with open(path, "wb") as f:
        f.write(data)


def solid(path, w, h, rgb, a=255):
    png(path, w, h, [[rgb + (a,)] * w for _ in range(h)])


def icon(path, fn):
    n = 32
    rows = []
    for y in range(n):
        row = []
        for x in range(n):
            c = fn(x + 0.5, y + 0.5)
            row.append(c + (255,) if c else (0, 0, 0, 0))
        rows.append(row)
    png(path, n, n, rows)


def disc(x, y, cx, cy, r):
    return (x - cx) ** 2 + (y - cy) ** 2 <= r * r


def main():
    out = sys.argv[1]
    solid(os.path.join(out, "background.png"), 64, 64, INK)
    # Selection bar: 9-slice, coral with rounded ends (w/c/e).
    h, w = 36, 18
    for name, left, right in (("select_w", True, False), ("select_c", False, False), ("select_e", False, True)):
        rows = []
        for y in range(h):
            row = []
            for x in range(w):
                ok = True
                if left and x < 8:
                    ok = disc(x + 0.5, y + 0.5, 8, h / 2, h / 2) or x + 0.5 >= 8
                if right and x >= w - 8:
                    ok = disc(x + 0.5, y + 0.5, w - 8, h / 2, h / 2) or x + 0.5 <= w - 8
                row.append(CORAL + (255,) if ok else (0, 0, 0, 0))
            rows.append(row)
        png(os.path.join(out, name + ".png"), w, h, rows)
    ic = os.path.join(out, "icons")
    # pikko.png (the Heart p in ice, with its haze moon) is the brand mark rendered at 32 px,
    # not drawn here: see brand/ and brand-gen in the PR that introduced it.
    # ubuntu: sky ring with three dots.
    def ubuntu(x, y):
        if 9 <= ((x - 16) ** 2 + (y - 16) ** 2) ** 0.5 <= 13:
            return SKY
        for cx, cy in ((16, 5), (7, 21), (25, 21)):
            if disc(x, y, cx, cy, 3.2):
                return SKY
        return None
    icon(os.path.join(ic, "ubuntu.png"), ubuntu)
    # windows: four panes.
    icon(os.path.join(ic, "windows.png"), lambda x, y: SKY if (
        (4 <= x <= 15 or 17 <= x <= 28) and (5 <= y <= 15 or 17 <= y <= 27)) else None)
    # gnu-linux: a peach penguin-ish blob (body + head).
    icon(os.path.join(ic, "gnu-linux.png"), lambda x, y: PEACH if (
        disc(x, y, 16, 9, 6) or (((x - 16) / 10) ** 2 + ((y - 20) / 10) ** 2 <= 1)) else None)
    # recovery: mist ring with an arrow-ish gap and a centre dot.
    def recovery(x, y):
        d = ((x - 16) ** 2 + (y - 16) ** 2) ** 0.5
        if 10 <= d <= 13 and not (x > 16 and 6 < y < 14):
            return MIST
        if disc(x, y, 16, 16, 3):
            return CORAL
        return None
    icon(os.path.join(ic, "recovery.png"), recovery)


main()
