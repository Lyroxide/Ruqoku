#!/usr/bin/env bash
# Downloads the bundled fonts of SPEC §18.2 into assets/fonts/.
# All are SIL Open Font License 1.1; each family's licence is saved beside it.
set -euo pipefail
cd "$(dirname "$0")/../assets/fonts"
NOTO=https://github.com/notofonts/noto-cjk/raw/main
GF=https://github.com/google/fonts/raw/main/ofl
fetch() { # url dest
  if [ ! -s "$2" ]; then curl -fsSL --retry 3 -o "$2.part" "$1" && mv "$2.part" "$2"; fi
}
mkdir -p noto-serif-jp noto-sans-jp shippori-mincho zen-old-mincho biz-udmincho biz-udgothic zen-maru-gothic klee-one
fetch "$NOTO/Serif/SubsetOTF/JP/NotoSerifJP-Regular.otf" noto-serif-jp/NotoSerifJP-Regular.otf
fetch "$NOTO/Serif/SubsetOTF/JP/NotoSerifJP-Bold.otf"    noto-serif-jp/NotoSerifJP-Bold.otf
fetch "$NOTO/Serif/LICENSE"                               noto-serif-jp/OFL.txt
fetch "$NOTO/Sans/SubsetOTF/JP/NotoSansJP-Regular.otf"    noto-sans-jp/NotoSansJP-Regular.otf
fetch "$NOTO/Sans/SubsetOTF/JP/NotoSansJP-Bold.otf"       noto-sans-jp/NotoSansJP-Bold.otf
fetch "$NOTO/Sans/LICENSE"                                noto-sans-jp/OFL.txt
fetch "$GF/shipporimincho/ShipporiMincho-Regular.ttf"     shippori-mincho/ShipporiMincho-Regular.ttf
fetch "$GF/shipporimincho/OFL.txt"                        shippori-mincho/OFL.txt
fetch "$GF/zenoldmincho/ZenOldMincho-Regular.ttf"         zen-old-mincho/ZenOldMincho-Regular.ttf
fetch "$GF/zenoldmincho/OFL.txt"                          zen-old-mincho/OFL.txt
fetch "$GF/bizudmincho/BIZUDMincho-Regular.ttf"           biz-udmincho/BIZUDMincho-Regular.ttf
fetch "$GF/bizudmincho/OFL.txt"                           biz-udmincho/OFL.txt
fetch "$GF/bizudgothic/BIZUDGothic-Regular.ttf"           biz-udgothic/BIZUDGothic-Regular.ttf
fetch "$GF/bizudgothic/OFL.txt"                           biz-udgothic/OFL.txt
fetch "$GF/zenmarugothic/ZenMaruGothic-Regular.ttf"       zen-maru-gothic/ZenMaruGothic-Regular.ttf
fetch "$GF/zenmarugothic/OFL.txt"                         zen-maru-gothic/OFL.txt
fetch "$GF/kleeone/KleeOne-Regular.ttf"                   klee-one/KleeOne-Regular.ttf
fetch "$GF/kleeone/OFL.txt"                               klee-one/OFL.txt
du -ch */*.otf */*.ttf | tail -1
