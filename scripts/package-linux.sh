#!/usr/bin/env bash
# Packages a release build for Linux into target/dist:
#
#   ruqoku-<version>-linux-x86_64.tar.gz   a prefix tree with an install script
#   ruqoku-<version>-linux-x86_64.AppImage only with --appimage
#
# Run `cargo build --release --locked` first. The AppImage needs mksquashfs
# (squashfs-tools 4.5 or later) and the AppImage runtime, which is downloaded
# at a pinned version and checked against its SHA-256.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

appimage=0
for arg; do
    case $arg in
        --appimage) appimage=1 ;;
        *) echo "usage: scripts/package-linux.sh [--appimage]" >&2; exit 2 ;;
    esac
done

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
arch=x86_64
name=ruqoku-$version-linux-$arch
bin=target/release/ruqoku
dist=target/dist
stage=$dist/$name

[[ -x $bin ]] || { echo "$bin is missing; run cargo build --release --locked" >&2; exit 1; }
[[ $("$bin" --version) == "Ruqoku $version" ]] || { echo "$bin is not version $version" >&2; exit 1; }

rm -rf "$stage" "$dist/$name.tar.gz" "$dist/AppDir"
mkdir -p "$stage"

# The prefix tree: bin/ and share/, as under /usr or ~/.local. The binary finds
# its assets at ../share/ruqoku/assets.
install -Dm755 "$bin" "$stage/bin/ruqoku"
strip "$stage/bin/ruqoku"
share=$stage/share
shopt -s nullglob
for dir in assets/fonts/*/; do
    install -Dm644 -t "$share/ruqoku/assets/fonts/$(basename "$dir")" "$dir"*.otf "$dir"*.ttf "$dir"OFL.txt
done
shopt -u nullglob
install -Dm644 -t "$share/ruqoku/assets/focus" assets/focus/*.jpg
install -Dm644 packaging/linux/ruqoku.desktop "$share/applications/ruqoku.desktop"
install -Dm644 packaging/linux/ruqoku.xml "$share/mime/packages/ruqoku.xml"
install -Dm644 assets/icons/ruqoku.svg "$share/icons/hicolor/scalable/apps/ruqoku.svg"
install -Dm644 packaging/icons/ruqoku.png "$share/icons/hicolor/512x512/apps/ruqoku.png"
docs=$share/doc/ruqoku
install -Dm644 LICENSE "$docs/LICENSE"
install -Dm644 README.md "$docs/README.md"
install -Dm644 CHANGELOG.md "$docs/CHANGELOG.md"
python3 -I scripts/licenses.py --check --target x86_64-unknown-linux-gnu --output "$docs/THIRD-PARTY-NOTICES.txt"
install -m755 packaging/linux/install.sh "$stage/install.sh"
cp LICENSE README.md "$stage/"

# Every font the app expects, with its licence, found the way an installed
# copy finds them. Outside target/, so the build tree's assets can't stand in.
check=$(mktemp -d)
cp -r "$stage" "$check/"
env -u RUQOKU_ASSETS "$check/$name/bin/ruqoku" --check-assets
rm -rf "$check"

tar -C "$dist" --owner=0 --group=0 --numeric-owner -czf "$dist/$name.tar.gz" "$name"
echo "$dist/$name.tar.gz"

if ((appimage)); then
    command -v mksquashfs >/dev/null || { echo "mksquashfs is missing (squashfs-tools)" >&2; exit 1; }
    runtime=target/release-tools/appimage-runtime-$arch
    runtime_version=20251108
    runtime_sha=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
    if [[ ! -f $runtime ]] || [[ $(sha256sum "$runtime" | cut -d' ' -f1) != "$runtime_sha" ]]; then
        mkdir -p "${runtime%/*}"
        curl -fsSL --proto '=https' --retry 3 -o "$runtime.part" \
            "https://github.com/AppImage/type2-runtime/releases/download/$runtime_version/runtime-$arch"
        [[ $(sha256sum "$runtime.part" | cut -d' ' -f1) == "$runtime_sha" ]] \
            || { echo "SHA-256 mismatch for the AppImage runtime" >&2; exit 1; }
        mv "$runtime.part" "$runtime"
    fi

    appdir=$dist/AppDir
    mkdir -p "$appdir/usr"
    cp -r "$stage/bin" "$stage/share" "$appdir/usr/"
    # The runtime is part of the AppImage file, so its notices travel with it.
    install -Dm644 packaging/linux/appimage-runtime-notice.txt "$appdir/usr/share/doc/ruqoku/APPIMAGE-RUNTIME.txt"
    ln -s usr/bin/ruqoku "$appdir/AppRun"
    cp packaging/linux/ruqoku.desktop "$appdir/ruqoku.desktop"
    cp packaging/icons/ruqoku.png "$appdir/ruqoku.png"
    ln -s ruqoku.png "$appdir/.DirIcon"

    image=$dist/$name.AppImage
    rm -f "$image" "$dist/$name.squashfs"
    mksquashfs "$appdir" "$dist/$name.squashfs" -root-owned -noappend -comp zstd -b 1M -quiet
    cat "$runtime" "$dist/$name.squashfs" > "$image"
    chmod +x "$image"
    rm -f "$dist/$name.squashfs"
    echo "$image"
fi
