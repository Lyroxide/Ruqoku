#!/usr/bin/env bash
# Renders the app icon in assets/icons/ruqoku.svg (drawn by scripts/logo.py)
# into the files the packages need: a PNG for Linux, an .icns for macOS and an
# .ico for Windows. Needs rsvg-convert and Python with Pillow. The outputs are
# kept in the repository, so a release never depends on these tools.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
svg=$root/assets/icons/ruqoku.svg
out=$root/packaging/icons
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

for size in 16 24 32 48 64 128 256 512 1024; do
    rsvg-convert -w "$size" -h "$size" -o "$tmp/$size.png" "$svg"
done
cp "$tmp/512.png" "$out/ruqoku.png"
python3 -I - "$tmp" "$out" <<'PY'
import sys
from PIL import Image
tmp, out = sys.argv[1], sys.argv[2]
big = Image.open(f"{tmp}/1024.png")
big.save(f"{out}/ruqoku.icns", sizes=[(s, s) for s in (16, 32, 64, 128, 256, 512, 1024)])
icons = [Image.open(f"{tmp}/{s}.png") for s in (16, 24, 32, 48, 64, 128, 256)]
icons[-1].save(f"{out}/ruqoku.ico", sizes=[i.size for i in icons], append_images=icons[:-1])
PY
ls -l "$out"
