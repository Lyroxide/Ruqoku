#!/usr/bin/env python3
"""Draws Ruqoku's seal: 刻 as the app icon, 鏤刻 as the logo.

The glyphs are centre lines after the small seal script, kept as lines so
that fitting one into a seal face never changes how thick it is cut.
Run it from anywhere to rewrite the SVGs in the repo. Pass a folder to write
them there instead, which is how to look at a change before keeping it.
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

VERMILION = "#c8372d"
PAPER = "#f8f3ea"

# Centre lines on a 200-unit em. Only absolute M L H V C Q are used.
KOKU = [
    # 亥
    "M42,34 H98",
    "M30,56 H108",
    "M54,56 C50,73 37,93 36,106 C35,117 46,121 66,132",
    "M49,72 C62,73 83,82 83,100 C83,113 75,122 66,132 C57,146 48,163 40,180",
    "M67,79 C66,89 63,99 60,107",
    "M90,68 C101,79 118,95 118,111 C118,130 100,155 82,180",
    "M104,85 C101,99 95,115 89,127",
    # 刀
    "M152,20 C145,33 134,45 134,55 C134,65 145,69 155,76 C167,85 172,97 172,110 C172,132 156,158 142,180",
    "M150,73 C148,95 142,120 135,140",
]
RU = [
    # 金
    "M33,58 L62,10 L86,46",
    "M51,48 H73",
    "M82,71 H70 Q62,71 62,79 V172",
    "M36,97 H88",
    "M44,112 V159",
    "M80,112 V159",
    "M32,172 H92",
    # 婁
    "M136,10 V131 C136,142 158,150 158,162 C158,172 142,174 142,182 C142,189 156,192 166,197",
    "M168,28 H122 Q113,28 113,37 V69",
    "M158,28 V48 C158,60 132,65 102,71",
    "M104,45 H172",
    "M112,83 V96 Q112,109 125,109 H147 Q160,109 160,96 V83",
    "M112,93 H160",
    "M168,119 C144,121 107,125 107,137 C107,148 124,157 134,168",
    "M158,122 C158,145 120,145 113,170 C110,181 108,188 106,196",
]

def parse(d):
    """A path as [(command, [(x, y), ...])], with H and V turned into L."""
    out, x, y = [], 0.0, 0.0
    for cmd, args in re.findall(r"([MLHVCQ])([^MLHVCQ]*)", d):
        n = [float(v) for v in re.findall(r"-?[\d.]+", args)]
        if cmd == "H":
            cmd, n = "L", [n[0], y]
        elif cmd == "V":
            cmd, n = "L", [x, n[0]]
        pts = list(zip(n[0::2], n[1::2]))
        x, y = pts[-1]
        out.append((cmd, pts))
    return out


def bezier(p, t):
    while len(p) > 1:
        p = [((1 - t) * a[0] + t * b[0], (1 - t) * a[1] + t * b[1]) for a, b in zip(p, p[1:])]
    return p[0]


def bounds(strokes):
    xs, ys = [], []
    for d in strokes:
        at = None
        for cmd, pts in parse(d):
            if cmd in "CQ":
                pts = [bezier([at] + pts, i / 24) for i in range(25)]
            xs += [p[0] for p in pts]
            ys += [p[1] for p in pts]
            at = pts[-1]
    return min(xs), min(ys), max(xs), max(ys)


def fit(strokes, box, stretch=1.25):
    """The strokes as one path whose centre lines fill `box` = (x0, y0, x1, y1).

    The glyph takes the box's full height. It widens to the box's width, but
    by no more than `stretch` times its own proportions, and is then centred.
    """
    gx0, gy0, gx1, gy1 = bounds(strokes)
    x0, y0, x1, y1 = box
    sy = (y1 - y0) / (gy1 - gy0)
    sx = min((x1 - x0) / (gx1 - gx0), sy * stretch)
    dx = (x0 + x1) / 2 - sx * (gx0 + gx1) / 2
    dy = y0 - sy * gy0
    num = lambda v: f"{v:.2f}".rstrip("0").rstrip(".")
    return " ".join(
        cmd + " ".join(f"{num(sx * x + dx)},{num(sy * y + dy)}" for x, y in pts)
        for d in strokes
        for cmd, pts in parse(d)
    )


def lines(d, width, colour):
    return (
        f'<path d="{d}" fill="none" stroke="{colour}" stroke-width="{width}" '
        'stroke-linecap="round" stroke-linejoin="round"/>'
    )


def mark():
    """刻 alone, in the colour of the text around it."""
    d = fit(KOKU, (3.4, 2.4, 20.6, 21.6))
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">'
        f'{lines(d, 1.4, "currentColor")}</svg>\n'
    )


def icon():
    """刻 cut into a seal face: the app icon."""
    d = fit(KOKU, (52, 50, 204, 206))
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">'
        f'<rect x="8" y="8" width="240" height="240" rx="34" fill="{VERMILION}"/>'
        f'{lines(d, 11.5, PAPER)}</svg>\n'
    )


def logo():
    """鏤刻 as one tall seal: 鏤 left standing in relief, 刻 cut into the face.

    The filter is the stamp: it wavers every edge a little, the way a carved
    stone's do, and thins the ink where the face met the paper unevenly.
    """
    ru = fit(RU, (37, 32, 203, 214))
    koku = fit(KOKU, (40, 270, 200, 440))
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 480">'
        '<filter id="stamp" x="0" y="0" width="1" height="1">'
        '<feTurbulence type="fractalNoise" baseFrequency="0.035" numOctaves="3" seed="11" result="wave"/>'
        '<feDisplacementMap in="SourceGraphic" in2="wave" scale="3.2" xChannelSelector="R" yChannelSelector="G" result="cut"/>'
        '<feTurbulence type="fractalNoise" baseFrequency="0.011" numOctaves="2" seed="2"/>'
        '<feColorMatrix values="0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 12 -7.3" result="worn"/>'
        '<feTurbulence type="fractalNoise" baseFrequency="0.45" numOctaves="2" seed="4"/>'
        '<feColorMatrix values="0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 24 -13.4"/>'
        '<feComposite in2="worn" operator="in" result="flecks"/>'
        '<feComposite in="cut" in2="flecks" operator="out"/>'
        '</filter>'
        '<mask id="cut">'
        '<rect x="4" y="4" width="232" height="472" rx="14" fill="#fff"/>'
        '<path d="M14,240 V22 a8,8 0 0 1 8,-8 H218 a8,8 0 0 1 8,8 V240 Z" fill="#000"/>'
        f'{lines(ru, 8.5, "#fff")}{lines(koku, 10.5, "#000")}'
        '</mask>'
        f'<g filter="url(#stamp)"><rect width="240" height="480" fill="{VERMILION}" mask="url(#cut)"/></g>'
        '</svg>\n'
    )

OUT = {
    "assets/icons/ruqoku-mark.svg": mark,
    "assets/icons/ruqoku.svg": icon,
    "docs/public/favicon.svg": icon,
    "docs/src/assets/icon.svg": icon,
    "docs/src/assets/logo.svg": logo,
}

if __name__ == "__main__":
    root = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT
    for path, draw in OUT.items():
        (root / path).parent.mkdir(parents=True, exist_ok=True)
        (root / path).write_text(draw(), encoding="utf-8")
        print(path)
