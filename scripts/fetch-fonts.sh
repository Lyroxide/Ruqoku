#!/usr/bin/env bash
# Pin the font files, including cached copies, to the versions the layout
# goldens use. All licences and notices are already in the source tree.
set -euo pipefail
root=$(cd "$(dirname "$0")/../assets/fonts" && pwd)
dest=${1:-$root}
if command -v sha256sum >/dev/null; then
    hash=(sha256sum)
else
    hash=(shasum -a 256)
fi
matches() {
    [[ -s $1 ]] && [[ $("${hash[@]}" < "$1" | cut -d' ' -f1) == "$2" ]]
}

while read -r digest file source; do
    [[ -f $root/${file%/*}/OFL.txt ]] || { echo "Missing OFL.txt for $file" >&2; exit 1; }
    target="$dest/$file"
    if matches "$target" "$digest"; then continue; fi
    mkdir -p "${target%/*}"
    echo "Fetching $file"
    curl -fsSL --proto '=https' --retry 3 -o "$target.part" "https://raw.githubusercontent.com/$source"
    matches "$target.part" "$digest" || { echo "SHA-256 mismatch for $file" >&2; exit 1; }
    mv "$target.part" "$target"
done < "$root/sources.txt"
