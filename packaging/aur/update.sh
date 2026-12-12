#!/usr/bin/env bash
# Prepares the AUR packages for a published release, on Arch Linux:
#
#   packaging/aur/update.sh 0.1.0
#
# Sets pkgver, takes the binary tarball's checksum from the release's
# SHA256SUMS.txt, and writes each .SRCINFO. Then copy each folder into its AUR
# git checkout (ssh://aur@aur.archlinux.org/ruqoku.git and ruqoku-bin.git),
# commit and push.
set -euo pipefail
version=${1:?usage: packaging/aur/update.sh VERSION}
here=$(cd "$(dirname "$0")" && pwd)
sums=$(curl -fsSL --proto '=https' "https://github.com/Lyroxide/Ruqoku/releases/download/v$version/SHA256SUMS.txt")
sum=$(awk -v f="ruqoku-$version-linux-x86_64.tar.gz" '$2 == f { print $1 }' <<<"$sums")
[[ -n $sum ]] || { echo "the release has no Linux tarball checksum" >&2; exit 1; }
for pkg in ruqoku ruqoku-bin; do
    sed -i -e "s/^pkgver=.*/pkgver=$version/" -e "s/^pkgrel=.*/pkgrel=1/" "$here/$pkg/PKGBUILD"
done
sed -i "s/^sha256sums=.*/sha256sums=('$sum')/" "$here/ruqoku-bin/PKGBUILD"
for pkg in ruqoku ruqoku-bin; do
    (cd "$here/$pkg" && makepkg --printsrcinfo > .SRCINFO)
done
echo "Updated both packages to $version. Try one with: cd $here/ruqoku-bin && makepkg -si"
