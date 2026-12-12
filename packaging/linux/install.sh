#!/usr/bin/env bash
# Installs Ruqoku from this folder for the current user, into ~/.local, or
# into PREFIX if set (as root for a prefix such as /usr/local):
#
#   ./install.sh               install
#   ./install.sh --uninstall   remove what install put there
#
# Your projects, settings and writing history are never touched.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
prefix=${PREFIX:-$HOME/.local}

files=(
    bin/ruqoku
    share/applications/ruqoku.desktop
    share/mime/packages/ruqoku.xml
    share/icons/hicolor/scalable/apps/ruqoku.svg
    share/icons/hicolor/512x512/apps/ruqoku.png
)

refresh() {
    if command -v update-mime-database >/dev/null; then update-mime-database "$prefix/share/mime" || true; fi
    if command -v update-desktop-database >/dev/null; then update-desktop-database "$prefix/share/applications" || true; fi
    if command -v gtk-update-icon-cache >/dev/null; then gtk-update-icon-cache -q -t "$prefix/share/icons/hicolor" || true; fi
}

case ${1:-} in
    --uninstall)
        for f in "${files[@]}"; do rm -f "$prefix/$f"; done
        rm -rf "$prefix/share/ruqoku" "$prefix/share/doc/ruqoku"
        refresh
        echo "Removed Ruqoku from $prefix"
        ;;
    "")
        for f in "${files[@]}"; do install -Dm"$([[ $f == bin/* ]] && echo 755 || echo 644)" "$here/$f" "$prefix/$f"; done
        rm -rf "$prefix/share/ruqoku" "$prefix/share/doc/ruqoku"
        mkdir -p "$prefix/share/doc"
        cp -r "$here/share/ruqoku" "$prefix/share/ruqoku"
        cp -r "$here/share/doc/ruqoku" "$prefix/share/doc/ruqoku"
        refresh
        echo "Installed Ruqoku in $prefix"
        case ":$PATH:" in
            *":$prefix/bin:"*) ;;
            *) echo "$prefix/bin is not on your PATH; start Ruqoku from your application menu, or add it" ;;
        esac
        ;;
    *)
        echo "usage: ./install.sh [--uninstall]" >&2
        exit 2
        ;;
esac
