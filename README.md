<p align="center"><img src="docs/src/assets/logo.svg" width="80" alt="The seal of Ruqoku, 鏤刻"></p>

<h1 align="center">Ruqoku 鏤刻</h1>

<p align="center">A desktop editor for writing Japanese stories.<br><a href="https://lyroxide.github.io/Ruqoku/">User guide</a> · <a href="README.ja.md">日本語</a></p>

<p align="center">
  <a href="https://github.com/Lyroxide/Ruqoku/releases/latest"><img src="https://img.shields.io/github/v/release/Lyroxide/Ruqoku?style=flat-square&amp;labelColor=343434&amp;color=c8372d" alt="Latest release"></a>
  <a href="#install"><img src="https://img.shields.io/badge/OS-Windows%20%C2%B7%20macOS%20%C2%B7%20Linux-546579?style=flat-square&amp;labelColor=343434" alt="Install on Windows, macOS or Linux"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-GPL--3.0--or--later-586e63?style=flat-square&amp;labelColor=343434" alt="Licence: GPL-3.0-or-later"></a>
  <a href="https://github.com/Lyroxide/Ruqoku/releases"><img src="https://img.shields.io/github/downloads/Lyroxide/Ruqoku/total?style=flat-square&amp;labelColor=343434&amp;color=63616a" alt="Total downloads across all releases"></a>
</p>

Ruqoku sets Japanese manuscripts vertically (縦書き) or horizontally (横書き) with Japanese line-breaking rules, live ruby (`｜漢字《かんじ》`) and emphasis dots (`《《傍点》》`). Projects are plain UTF-8 `.txt` files and folders on disk in カクヨム / 小説家になろう notation, readable without Ruqoku. No account, telemetry or automatic updates.

<table>
  <tr>
    <td colspan="2"><img src="docs/src/assets/screenshot.png" alt="The editor: vertical Japanese text with ruby and head notes, the project tree and spine on the right, and a manuscript band along the bottom"></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/src/assets/screenshot-start.png" alt="The start screen: a book jacket printed with blue waves, the seal of Ruqoku, and the current story on its paper band"></td>
    <td width="50%"><img src="docs/src/assets/screenshot-cards.png" alt="Freeform cards in a dark theme: scenes and a hand-drawn map joined by labelled arrows"></td>
  </tr>
</table>

## Features

- **Typesetting:** Vertical and horizontal writing, ruby, emphasis dots, 縦中横, kinsoku line breaking, IME composition, up to 300% zoom, 8 bundled Japanese fonts plus system/imported fonts.
- **Structure:** Drag-and-drop project tree, Continuous view, Cards (grid, lanes, freeform with arrows), Outline, up to 4 panes (including detached windows), named layouts and Focus mode.
- **Planning & research:** Synopses, floating memo slips, labels, statuses, keywords, custom fields, rule-based collections, character/place name tracking, images, PDFs and offline web captures.
- **Revision:** Snapshots with inline/side-by-side compare, regex & kana-insensitive project search/replace, and local proofreading (spelling variants, repeats, sentence endings, narration/dialogue kanji ratio).
- **Progress:** Manuscript/document/session targets, deadlines, statistics, writing history with CSV export, optional Discord Rich Presence.
- **Import & export:** Import `.txt` (カクヨム / なろう, auto-split). Print preview and export to PDF, EPUB 3, DOCX, plain text, or copy formatted for 9 Japanese posting sites.

## Install

Download from [Releases](https://github.com/Lyroxide/Ruqoku/releases) (checksums in `SHA256SUMS.txt`):

| System | Package |
|---|---|
| Windows 10/11 (x64) | `ruqoku-<version>-windows-x86_64-setup.exe` (per-user, no admin) or portable `.zip` |
| macOS 11+ (Universal) | `ruqoku-<version>-macos-universal.dmg` (drag to Applications) |
| Linux (x86-64) | `ruqoku-<version>-linux-x86_64.AppImage` or `.tar.gz` (`install.sh` installs to `~/.local`) |

Unsigned builds trigger OS warnings on first launch:
- **Windows:** **More info** > **Run anyway**.
- **macOS:** **Done**, then **System Settings > Privacy & Security > Open Anyway**.

**Linux requirements:** Wayland or X11, a working Vulkan driver, `libxkbcommon-x11`, and `xdg-desktop-portal` with a file-chooser backend (e.g. `xdg-desktop-portal-gtk`). Without FUSE, run the AppImage with `--appimage-extract-and-run`.

Press **F1** in the app for the offline guide (EN/JA), or choose **Try the sample** on the start screen to experiment on the sample story *鷺坂の白地図*.

## Build from source

Requires Rust 1.100+, Python 3, and on Linux development libraries for xcb, xkbcommon, Wayland and fontconfig (Debian/Ubuntu: `libxcb1-dev libxcb-xkb-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libfontconfig-dev`).

```sh
scripts/fetch-fonts.sh          # bundled fonts, verified by checksum
cargo build --release --locked  # target/release/ruqoku
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for crate layout, tests and packaging scripts.

## Licence

GPL-3.0-or-later ([LICENSE](LICENSE)). Bundled fonts are SIL OFL 1.1 (`assets/fonts/`). Crate notices are generated into `THIRD-PARTY-NOTICES.txt` by `scripts/licenses.py`.
