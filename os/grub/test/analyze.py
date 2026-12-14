#!/usr/bin/env python3
"""Screen checks on a QEMU screendump of the GRUB menu.

analyze.py FILE.png background|menu|coral|rows|font
Prints a result line; exit 0 means the check holds. `coral` prints
"<first_row> <last_row>" of the selected bar."""
import sys
from PIL import Image

INK = (0x0B, 0x15, 0x20)
CORAL = (0xFF, 0x8A, 0x66)
MIST = (0xEA, 0xF0, 0xF5)


def near(p, c, t=24):
    return all(abs(p[i] - c[i]) <= t for i in range(3))


def load(path):
    im = Image.open(path).convert("RGB")
    return im, im.load()


def menu_box(im):
    w, h = im.size
    # theme.txt: boot_menu left 30%, width 40%, top 35%, height 40%
    return int(w * 0.30), int(h * 0.35), int(w * 0.70), int(h * 0.75)


def coral_rows(im, px):
    x0, y0, x1, y1 = menu_box(im)
    rows = []
    for y in range(y0, y1):
        n = sum(1 for x in range(x0, x1) if near(px[x, y], CORAL))
        rows.append(n > (x1 - x0) * 0.5)
    runs, start = [], None
    for i, on in enumerate(rows + [False]):
        if on and start is None:
            start = i
        if not on and start is not None:
            runs.append((y0 + start, y0 + i - 1))
            start = None
    return runs


def bands(im, px):
    """Row bands in the menu column that hold something other than ink."""
    x0, y0, x1, y1 = menu_box(im)
    cols = []
    for y in range(y0, y1):
        cols.append(any(not near(px[x, y], INK, 40) for x in range(x0, x1)))
    out, start, gap = [], None, 0
    for i, on in enumerate(cols + [False] * 4):
        if on:
            if start is None:
                start = i
            gap = 0
        elif start is not None:
            gap += 1
            if gap >= 3:
                out.append((y0 + start, y0 + i - gap))
                start = None
    return out


def text_extent(im, px, band, light):
    """(left, right, top, bottom) of text-coloured pixels inside a band."""
    x0, _, x1, _ = menu_box(im)
    # Skip the icon column: item_padding 12 + icon 32 + item_icon_space 14.
    x0 += 12 + 32 + 14
    xs, ys = [], []
    for y in range(band[0], band[1] + 1):
        for x in range(x0, x1):
            p = px[x, y]
            if (light and near(p, MIST, 40)) or (not light and near(p, INK, 24)):
                xs.append(x)
                ys.append(y)
    if not xs:
        return None
    return min(xs), max(xs), min(ys), max(ys)


def main():
    path, what = sys.argv[1], sys.argv[2]
    im, px = load(path)
    if what == "background":
        p = px[5, 5]
        print("pixel(5,5)=%02X%02X%02X size=%dx%d" % (*p, *im.size))
        sys.exit(0 if p == INK else 1)
    if what == "coral":
        runs = coral_rows(im, px)
        print("%d %d" % runs[0] if runs else "none")
        sys.exit(0 if runs else 1)
    if what == "rows":
        b = bands(im, px)
        print("bands=%s" % b)
        sys.exit(0 if len(b) == 3 else 1)
    if what == "font":
        b = bands(im, px)
        if len(b) != 3:
            print("bands=%s" % b)
            sys.exit(1)
        # Entries top to bottom: Pikko OS (selected), Windows, Plutos recovery.
        win = text_extent(im, px, b[1], True)
        rec = text_extent(im, px, b[2], True)
        if not win or not rec:
            print("no text-coloured pixels in rows 2 and 3")
            sys.exit(1)
        ww, rw = win[1] - win[0] + 1, rec[1] - rec[0] + 1
        height = rec[3] - rec[2] + 1
        ratio = rw / ww
        mono = 14 / 7  # a fixed-width fallback font gives exactly the char ratio
        print("windows_w=%d recovery_w=%d ratio=%.2f glyph_h=%d" % (ww, rw, ratio, height))
        # Inter is proportional (ratio far from 2.0) and 16 px text is 10..20 rows tall.
        ok = abs(ratio - mono) > 0.12 and 10 <= height <= 20 and 40 <= ww <= 130
        sys.exit(0 if ok else 1)
    sys.exit("unknown check")


main()
