<p align="center"><img src="docs/src/assets/logo.svg" width="80" alt="The seal of Ruqoku, 鏤刻"></p>

<h1 align="center">Ruqoku 鏤刻</h1>

<p align="center">A place to write Japanese stories.<br><a href="https://lyroxide.github.io/Ruqoku/">Documentation</a> · <a href="README.ja.md">日本語</a></p>

Ruqoku is a desktop editor for novels written in Japanese. It sets your text vertically (縦書き) or horizontally (横書き) with Japanese line-breaking rules, shows ruby and emphasis dots as you write them, and keeps a long manuscript in order: chapters and scenes in a tree, cards, an outline, targets and snapshots.

Chapter folders and UTF-8 text files mirror the project tree on disk. Your story stays on your computer in the same notation as カクヨム and 小説家になろう, so you can read it without Ruqoku.

![The sample story in the Japanese interface: a page of vertical Japanese text with notes in the margin above it, a spine at the right with the book's title and tabs, and a band along the foot that shows the whole manuscript](docs/src/assets/screenshot.png)

## What it does

- **Japanese typesetting.** Vertical and horizontal writing, ruby (`｜漢字《かんじ》`), emphasis dots (`《《傍点》》`), Japanese line breaking and your input method. Text zooms to 300%.
- **Structure.** Documents of any size in a tree you rearrange by dragging. Read a chapter as one continuous text, plan it on cards (grid, lanes or freeform) or check it in an outline. Up to four panes side by side.
- **Planning.** A synopsis and notes for each scene, labels, statuses, keywords and fields of your own, and collections that gather scenes without moving them.
- **Revision.** Snapshots you can compare with today's draft, find and replace, and project search that can ignore the difference between hiragana and katakana or match readings.
- **Proofreading.** Compare spellings such as なぜか and 何故か, find repeated phrases and sentence endings, and check kanji use in narration and dialogue. The scan runs locally and never rewrites your draft.
- **Progress.** Character targets for the manuscript, a document and a writing session, a deadline, statistics, a daily writing history and a focus mode. You can share manuscript progress on Discord.
- **Research.** Text notes, images, PDFs and web pages saved for offline reading. Search or copy text while you write in the next pane.
- **Export and posting.** Preview vertical pages and export a PDF, EPUB, DOCX or plain text. Copy or export text for nine Japanese publishing sites, including カクヨム, 小説家になろう and pixiv小説.
- **Private and offline.** No account, no telemetry and no automatic updates. Saving web pages, checking for updates and sharing progress are optional.
- English and Japanese interface, eight bundled Japanese fonts, and your system's or your own fonts.

## Install

Download the file for your system from the [releases page](https://github.com/Lyroxide/Ruqoku/releases).

| System | File |
|---|---|
| Windows 10 or 11, x64 | `ruqoku-<version>-windows-x86_64-setup.exe` installs for your user only and needs no administrator rights. The `.zip` runs from wherever you unpack it. |
| macOS 11 or later, Apple silicon or Intel | `ruqoku-<version>-macos-universal.dmg`. Drag Ruqoku to Applications. |
| Linux, x86-64 | `ruqoku-<version>-linux-x86_64.AppImage`: make it executable and run it. The `.tar.gz` holds an `install.sh` that installs into `~/.local`. On Arch Linux, install [`ruqoku`](https://aur.archlinux.org/packages/ruqoku) or [`ruqoku-bin`](https://aur.archlinux.org/packages/ruqoku-bin) from the AUR. |

**First launch of an unsigned build.** Releases may not carry a paid code-signing identity yet.
- Windows shows "Windows protected your PC". Choose **More info**, then **Run anyway**.
- macOS says it cannot check Ruqoku for malicious software. Choose **Done**, then open **System Settings ▸ Privacy & Security** and choose **Open Anyway** next to Ruqoku.

**Linux needs** a Wayland or X11 session, a working Vulkan driver, and `libxkbcommon-x11` (installed on almost every desktop). The AppImage needs FUSE; without it, run it with `--appimage-extract-and-run`.

Each release lists SHA-256 checksums in `SHA256SUMS.txt`.

## Getting started

Choose **Try the sample** on the start screen to get your own copy of a Japanese short story, *鷺坂の白地図*, with ruby, emphasis, synopses and notes to try things on. Press **F1** at any time for the user guide, which is also online in [English](https://lyroxide.github.io/Ruqoku/getting-started/) and [Japanese](https://lyroxide.github.io/Ruqoku/ja/getting-started/).

Changes save automatically into the project folder. For automatic ZIP backups, open the project and go to **Settings > General > Backups for this project**. To move a project, close it and copy the whole folder.

Please report problems on the [issue tracker](https://github.com/Lyroxide/Ruqoku/issues). Include your Ruqoku version, operating system and input method, and replace your own text with a short invented example.

## Build from source

You need Rust 1.100 or later, Python 3, and on Linux the development files for xcb, xkbcommon, Wayland and fontconfig (on Debian or Ubuntu: `libxcb1-dev libxcb-xkb-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libfontconfig-dev`).

```sh
scripts/fetch-fonts.sh          # the bundled fonts, pinned by checksum
cargo build --release --locked  # target/release/ruqoku
```

The first build compiles the GPUI framework and takes a while. `scripts/package-linux.sh`, `scripts/package-macos.sh` and `scripts/package-windows.sh` make the release packages; CI runs them from a version tag (`.github/workflows/release.yml`). [CONTRIBUTING.md](CONTRIBUTING.md) has the rest.

## Licence

Ruqoku is free software: you can redistribute it and change it under the terms of the [GNU General Public License, version 3](LICENSE) or (at your option) any later version.

The bundled fonts are under the SIL Open Font License 1.1; each font's licence is beside it in `assets/fonts`. The licences of the Rust crates Ruqoku is built from are collected in `THIRD-PARTY-NOTICES.txt` in every package, written by `scripts/licenses.py`.
