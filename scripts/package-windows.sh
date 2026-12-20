#!/usr/bin/env bash
# Packages a release build for Windows into target/dist:
#
#   ruqoku-<version>-windows-x86_64.zip         portable, runs where it is unpacked
#   ruqoku-<version>-windows-x86_64-setup.exe   per-user installer, no administrator rights
#
# Run from Git Bash after `cargo build --release --locked`. The installer
# needs Inno Setup 6 (iscc); without it only the zip is made.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
name=ruqoku-$version-windows-x86_64
dist=target/dist
stage=$dist/$name
exe=target/release/ruqoku.exe

[[ -f $exe ]] || { echo "$exe is missing; run cargo build --release --locked" >&2; exit 1; }
rm -rf "$stage" "$dist/$name.zip" "$dist/$name-setup.exe"
mkdir -p "$stage/assets/fonts"

cp "$exe" "$stage/ruqoku.exe"
# The binary finds its assets in the assets folder beside it.
for dir in assets/fonts/*/; do
    family=$(basename "$dir")
    mkdir -p "$stage/assets/fonts/$family"
    find "$dir" -maxdepth 1 \( -name '*.otf' -o -name '*.ttf' -o -name 'OFL.txt' \) -exec cp {} "$stage/assets/fonts/$family/" \;
done
mkdir -p "$stage/assets/focus"
cp assets/focus/*.jpg "$stage/assets/focus/"
# Notepad shows LF files fine since Windows 10 1809.
cp LICENSE "$stage/LICENSE.txt"
cp README.md CHANGELOG.md "$stage/"
python3 -I scripts/licenses.py --check --target x86_64-pc-windows-msvc --output "$stage/THIRD-PARTY-NOTICES.txt"

# A release build has no console, so check through the exit status alone.
# Outside target/, so the build tree's assets can't stand in.
check=$(mktemp -d)
cp -r "$stage" "$check/"
env -u RUQOKU_ASSETS "$check/$name/ruqoku.exe" --check-assets
rm -rf "$check"

(cd "$dist" && 7z a -tzip -mx=9 "$name.zip" "$name" >/dev/null)
echo "$dist/$name.zip"

iscc=$(command -v iscc || true)
for candidate in "/c/Program Files (x86)/Inno Setup 6/ISCC.exe" "/c/Program Files/Inno Setup 6/ISCC.exe"; do
    [[ -z $iscc && -f $candidate ]] && iscc=$candidate
done
if [[ -z $iscc ]]; then
    echo "Inno Setup is not installed; skipped the installer" >&2
    exit 0
fi
"$iscc" -Q "-DVersion=$version" "-DSource=$(cygpath -w "$root/$stage")" "-DOutputDir=$(cygpath -w "$root/$dist")" \
    "$(cygpath -w "$root/packaging/windows/ruqoku.iss")"
echo "$dist/$name-setup.exe"
