#!/usr/bin/env python3
"""Measure how centred the text sits in each key cap of a screenshot.

    scripts/cap_margins.py shot.png [x0 y0 x1 y1]

A cap is a box whose border is lighter than both its fill and what lies
around it. For every cap found, the script prints the empty rows over and
under the text inside the border, and the empty columns left and right of
it. A row counts as text when one of its pixels stands well clear of the
fill, so antialiasing that barely tints a row leaves it empty, as the eye
reads it. Centred text has equal counts, or one more under than over.
"""

import sys

from PIL import Image


def lum(px):
    r, g, b = px[:3]
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def caps(img, box):
    x0, y0, x1, y1 = box
    L = [[lum(img.getpixel((x, y))) for x in range(x0, x1)] for y in range(y0, y1)]
    h, w = len(L), len(L[0])
    found = []
    seen = set()
    for y in range(1, h - 10):
        x = 0
        while x < w:
            # A cap's top border: a run lighter than the row over it and the
            # fill under it, with the fill lighter than what lies outside.
            start = x
            while x < w and L[y][x] > L[y + 1][x] + 8 and L[y + 1][x] > L[y - 1][x] + 4:
                x += 1
            if x - start < 6 or (start, y) in seen:
                x += 1
                continue
            fill, col = L[y + 1][start], start + 1
            bottom = y + 1
            while bottom + 1 < h and abs(L[bottom + 1][col] - fill) < 6:
                bottom += 1
            if bottom + 1 >= h or bottom - y < 8 or not L[bottom + 1][col] > fill + 8:
                continue
            mid = (y + 1 + bottom) // 2
            left = start
            while left - 1 >= 0 and not L[mid][left - 1] > fill + 8:
                left -= 1
            right = x - 1
            while right + 1 < w and not L[mid][right + 1] > fill + 8:
                right += 1
            if left == 0 or right + 1 >= w:
                continue
            seen.add((start, y))
            top = y + 1
            ink = lambda v: v > fill + 40
            rows = [r for r in range(top, bottom + 1) if any(ink(L[r][c]) for c in range(left, right + 1))]
            cols = [c for c in range(left, right + 1) if any(ink(L[r][c]) for r in range(top, bottom + 1))]
            if not rows:
                continue
            found.append(
                {
                    "at": (x0 + left, y0 + top),
                    "inner": (right - left + 1, bottom - top + 1),
                    "over": rows[0] - top,
                    "under": bottom - rows[-1],
                    "left": cols[0] - left,
                    "right": right - cols[-1],
                }
            )
    return found


def main():
    img = Image.open(sys.argv[1]).convert("RGB")
    box = tuple(int(v) for v in sys.argv[2:6]) if len(sys.argv) >= 6 else (0, 0, *img.size)
    for c in caps(img, box):
        verdict = "centred" if c["under"] - c["over"] in (0, 1) else "OFF"
        print(
            f"{c['at'][0]:5d},{c['at'][1]:<5d} inner {c['inner'][0]:3d}x{c['inner'][1]:<3d}"
            f" over {c['over']} under {c['under']}  left {c['left']} right {c['right']}  {verdict}"
        )


if __name__ == "__main__":
    main()
