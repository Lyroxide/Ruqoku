#!/usr/bin/env python3
"""Paints the Mist preset's backdrop (FM-5): ridges fading into fog.

Focus mode blurs it further, so it is drawn soft and small. The same seed
gives the same picture. Run it from anywhere to rewrite
assets/focus/mist.jpg; pass a path to write it there instead. Needs Pillow.
"""
import math
import random
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
W, H = 1600, 1000

SKY_TOP = (196, 207, 217)
SKY_LOW = (233, 236, 238)
FOG = (238, 240, 241)
# Far to near: the base height as a share of the picture, the colour, and
# how rough the ridge is.
RIDGES = [
    (0.50, (178, 190, 200), 70),
    (0.60, (150, 164, 176), 90),
    (0.70, (118, 133, 146), 110),
    (0.80, (86, 101, 114), 120),
    (0.91, (58, 70, 81), 90),
]


def ridge(rng, base, rough):
    """Heights along the width: a few long waves with smaller ones on top."""
    waves = [(rng.uniform(0.6, 1.4) * 2 ** k, rng.uniform(0, math.tau), rough / 1.9 ** k) for k in range(6)]
    ys = []
    for x in range(W + 1):
        t = x / W * math.tau
        ys.append(base * H - sum(a * (0.5 + 0.5 * math.sin(f * t + p)) for f, p, a in waves))
    return ys


def gradient(top, low):
    img = Image.new("RGB", (1, H))
    for y in range(H):
        t = y / (H - 1)
        img.putpixel((0, y), tuple(round(a + (b - a) * t) for a, b in zip(top, low)))
    return img.resize((W, H))


def main():
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "assets" / "focus" / "mist.jpg"
    rng = random.Random(1103)
    img = gradient(SKY_TOP, SKY_LOW)
    fog = Image.new("RGB", (W, H), FOG)
    for base, colour, rough in RIDGES:
        ys = ridge(rng, base, rough)
        layer = Image.new("L", (W, H), 0)
        ImageDraw.Draw(layer).polygon([(x, y) for x, y in enumerate(ys)] + [(W, H), (0, H)], fill=255)
        img.paste(colour, mask=layer)
        # Fog lies in the valley below each ridge's foot, thinning upwards.
        top = int(base * H - rough * 0.6)
        mask = Image.new("L", (1, H), 0)
        for y in range(top, H):
            mask.putpixel((0, y), round(150 * min(1.0, (y - top) / (H * 0.16))))
        img = Image.composite(fog, img, mask.resize((W, H)))
    img = img.filter(ImageFilter.GaussianBlur(2))
    out.parent.mkdir(parents=True, exist_ok=True)
    img.save(out, quality=80, optimize=True, progressive=True)
    print(f"{out}: {out.stat().st_size} bytes")


if __name__ == "__main__":
    main()
