#!/usr/bin/env python3
"""The start screen's ink circle and the flecks thrown by the seal.
Run alongside logo.py, or pass a folder to preview the assets (including
the original paths). Like icons.sh, needs rsvg-convert and Pillow only to
regenerate the assets, not to build or run Ruqoku.

The two edges describe the changing pressure of one counterclockwise stroke.
The brush starts wet, fans out on the turn and lifts a few hairs at a time.
Keep the gap at one-thirty: that's where the animated sweep starts and ends.
"""
import base64
import gzip
import io
import math
import random
import subprocess
import sys
from pathlib import Path

from PIL import Image

from logo import ROOT, VERMILION, bezier

OUTER = [
    (786, 194), (632, 33), (153, 41), (75, 437),
    (20, 716), (235, 962), (515, 918),
    (761, 879), (962, 730), (919, 487),
    (902, 391), (821, 305), (741, 292),
]
INNER = [
    (634, 258), (484, 185), (237, 259), (234, 473),
    (231, 656), (372, 743), (521, 750),
    (701, 758), (860, 650), (847, 489),
    (842, 424), (769, 349), (717, 324),
]


def edge(points, t):
    i = min(int(t), 3)
    return bezier(points[3 * i:3 * i + 4], t - i)


def circle():
    rng = random.Random(384)
    rand = rng.uniform
    ink = ['<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000">']

    def bristle(offset, width, start, end, opacity, rough):
        # Taper each ribbon separately. A stray hair runs away from its
        # neighbours as the brush leaves the page.
        count = math.ceil((17 + width * 820) * (end - start))
        drift = rand(-0.28, 0.28)
        left, right = [], []
        for i in range(count + 1):
            u = i / count
            t = start + (end - start) * u
            x, y = edge(OUTER, t)
            dx, dy = edge(INNER, t)
            spread = offset + drift * u ** 5 + rand(-rough, rough)
            tip = min(1, (1 - u) * 6, 0.35 + u * 32)
            w = (width + rand(-rough, rough)) * tip
            for side, v in ((left, spread - w), (right, spread + w)):
                side.append(f"{round(x + v * (dx - x))},{round(y + v * (dy - y))}")
        ink.append(f'<path fill-opacity="{opacity:.2f}" d="M{" ".join(left + right[::-1])}Z"/>')

    # Broad swath of ink, then split bundles, then the scratches left by
    # individual hairs. The middle of the brush holds on to the most ink.
    for n, width, rough in [(8, 0.097, 0.008), (26, 0.024, 0.006), (64, 0.005, 0.003)]:
        for i in range(n):
            offset = (i + 0.5) / n + rand(-0.03, 0.03)
            wet = 1 - abs(2 * offset - 1)
            start = max(0, 0.09 * (1 - wet) ** 2 + rand(-0.035, 0.045))
            end = rand(1.5, 2.35) + 0.70 * wet if n == 8 else rand(2.3, 4.0)
            bristle(offset, width * rand(0.65, 1.05), start, end, rand(0.35, 0.98), rough)

    for _ in range(44):
        edge_offset = rng.choice([rand(-0.14, 0), rand(0.99, 1.11)])
        start = rand(0, 2.5)
        bristle(edge_offset, rand(0.002, 0.012), start, start + rand(0.35, 1.4), rand(0.24, 0.8), 0.002)

    # Drops thrown from the two changes of direction.
    for x, y, sx, sy, radius in [(760, 133, 59, 40, 10), (139, 787, 56, 55, 16), (887, 326, 42, 64, 7)]:
        for i in range(65):
            a, b = round(rng.gauss(x, sx)), round(rng.gauss(y, sy))
            if min(a, b, 1000 - a, 1000 - b) < 30 or abs(a + b - 1000) < 12:
                continue
            r = radius / (1 + i * 0.25)
            ink.append(
                f'<ellipse cx="{a}" cy="{b}" rx="{r:.1f}" ry="{r * rand(0.7, 1.2):.1f}" '
                f'fill-opacity="{rand(0.38, 1):.2f}"/>'
            )
    return "\n".join(ink + ["</svg>", ""])


def mask(svg):
    # Flatten the overlapping hairs once, not on the UI thread at launch.
    # GPUI tints SVG masks, so one byte per pixel serves both themes.
    png = subprocess.run(["rsvg-convert"], input=svg, stdout=subprocess.PIPE, check=True)
    alpha = Image.open(io.BytesIO(png.stdout)).getchannel("A")
    alpha.putpalette(bytes(256 * 3))
    buf = io.BytesIO()
    alpha.save(buf, "PNG", transparency=bytes(range(256)), optimize=True)
    data = base64.b64encode(buf.getvalue()).decode()
    mask_svg = (
        '<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 1000 1000">'
        f'<image width="1000" height="1000" xlink:href="data:image/png;base64,{data}"/></svg>'
    )
    return gzip.compress(mask_svg.encode(), mtime=0)


def spray():
    # Two small fans of vermilion, just clear of diagonally opposite corners.
    rng = random.Random(911)
    drops = []
    for x, y, dx, dy in [(304, 80, 1, -1), (96, 513, -1, 1)]:
        for i in range(24):
            a = x + dx * rng.randrange(18, 88)
            b = y + dy * rng.randrange(-28, 74)
            r = 7 / (1 + i * 0.48)
            drops.append(f'<ellipse cx="{a}" cy="{b}" rx="{r:.1f}" ry="{r * 0.86:.1f}"/>')
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 600" fill="{VERMILION}">\n'
        + "\n".join(drops) + "\n</svg>\n"
    )


if __name__ == "__main__":
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "assets/icons"
    out.mkdir(parents=True, exist_ok=True)
    svg = circle().encode()
    if len(sys.argv) > 1:
        (out / "enso.svg").write_bytes(svg)
    (out / "enso.svgz").write_bytes(mask(svg))
    (out / "seal-spray.svg").write_text(spray(), encoding="utf-8")
    print(out)
