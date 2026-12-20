#!/usr/bin/env bash
# Packages release builds for macOS into a universal app bundle
# inside target/dist/ruqoku-<version>-macos-universal.dmg. Run on a Mac after
#
#   cargo build --release --locked --target aarch64-apple-darwin
#   cargo build --release --locked --target x86_64-apple-darwin
#
# Signing and notarisation happen only when these are set; otherwise the app
# is signed ad hoc, which Apple silicon requires to run at all:
#
#   MACOS_SIGNING_IDENTITY   "Developer ID Application: Name (TEAMID)", in the keychain
#   APPLE_ID, APPLE_TEAM_ID, APPLE_APP_PASSWORD   for notarytool
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
name=ruqoku-$version-macos-universal
dist=target/dist
app=$dist/Ruqoku.app
contents=$app/Contents

rm -rf "$app" "$dist/dmg" "$dist/$name.dmg"
mkdir -p "$contents/MacOS" "$contents/Resources"

lipo -create -output "$contents/MacOS/ruqoku" \
    target/aarch64-apple-darwin/release/ruqoku target/x86_64-apple-darwin/release/ruqoku
strip -x "$contents/MacOS/ruqoku"
# Stripping breaks the linker's signature, and Apple silicon kills unsigned code.
codesign --force --sign - "$contents/MacOS/ruqoku"
lipo -info "$contents/MacOS/ruqoku"
[[ $("$contents/MacOS/ruqoku" --version) == "Ruqoku $version" ]] || { echo "the binary is not version $version" >&2; exit 1; }

sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$contents/Info.plist"
plutil -lint "$contents/Info.plist"
printf 'APPL????' > "$contents/PkgInfo"
cp packaging/icons/ruqoku.icns "$contents/Resources/ruqoku.icns"

# The binary finds its assets at ../Resources/assets.
assets=$contents/Resources/assets
for dir in assets/fonts/*/; do
    family=$(basename "$dir")
    mkdir -p "$assets/fonts/$family"
    find "$dir" -maxdepth 1 \( -name '*.otf' -o -name '*.ttf' -o -name 'OFL.txt' \) -exec cp {} "$assets/fonts/$family/" \;
done
mkdir -p "$assets/focus"
cp assets/focus/*.jpg "$assets/focus/"
cp LICENSE README.md CHANGELOG.md "$contents/Resources/"
python3 -I scripts/licenses.py --check --target aarch64-apple-darwin --target x86_64-apple-darwin \
    --output "$contents/Resources/THIRD-PARTY-NOTICES.txt"

# Every font the app expects, with its licence, found the way the bundle finds
# them. Outside target/, so the build tree's assets can't stand in.
check=$(mktemp -d)
cp -R "$app" "$check/"
env -u RUQOKU_ASSETS "$check/Ruqoku.app/Contents/MacOS/ruqoku" --check-assets
rm -rf "$check"

if [[ -n ${MACOS_SIGNING_IDENTITY:-} ]]; then
    codesign --force --options runtime --timestamp --sign "$MACOS_SIGNING_IDENTITY" "$app"
else
    codesign --force --sign - "$app"
fi
codesign --verify --strict --verbose=2 "$app"

mkdir -p "$dist/dmg"
cp -R "$app" "$dist/dmg/"
ln -s /Applications "$dist/dmg/Applications"
hdiutil create -volname "Ruqoku $version" -srcfolder "$dist/dmg" -ov -format UDZO "$dist/$name.dmg"
rm -rf "$dist/dmg"

if [[ -n ${MACOS_SIGNING_IDENTITY:-} ]]; then
    codesign --force --timestamp --sign "$MACOS_SIGNING_IDENTITY" "$dist/$name.dmg"
    if [[ -n ${APPLE_ID:-} && -n ${APPLE_TEAM_ID:-} && -n ${APPLE_APP_PASSWORD:-} ]]; then
        xcrun notarytool submit "$dist/$name.dmg" --wait \
            --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" --password "$APPLE_APP_PASSWORD"
        xcrun stapler staple "$dist/$name.dmg"
    fi
fi
echo "$dist/$name.dmg"
