<p align="center"><img src="docs/src/assets/logo.svg" width="80" alt="The seal of Ruqoku, 鏤刻"></p>

<h1 align="center">Ruqoku 鏤刻</h1>

<p align="center">A quiet place to write Japanese stories.<br><a href="https://lyroxide.github.io/Ruqoku/">Documentation</a> · <a href="README.ja.md">日本語</a></p>

Ruqoku is a desktop editor for novels written in Japanese. It sets your text vertically (縦書き) or horizontally (横書き) with Japanese line-breaking rules, shows ruby and emphasis dots as you write them, and keeps a long manuscript in order: chapters and scenes in a tree, cards, an outline, targets and snapshots.

A project is a folder of plain UTF-8 text files, written in the notation that カクヨム and 小説家になろう use. Your story stays readable without Ruqoku, and nothing leaves your computer.

![The sample story in vertical writing, in the Japanese interface, with the project tree on the left and the scene's synopsis and notes on the right](docs/src/assets/screenshot.png)

## What it does

- **Japanese typesetting.** Vertical and horizontal writing, ruby (`｜漢字《かんじ》`), emphasis dots (`《《傍点》》`), Japanese line breaking and your input method. Text zooms to 300%.
- **Structure.** Documents of any size in a tree you rearrange by dragging. Read a chapter as one continuous text, plan it on cards (grid, lanes or freeform) or check it in an outline. Up to four panes side by side.
- **Planning.** A synopsis and notes for each scene, labels, statuses, keywords and fields of your own, and collections that gather scenes without moving them.
- **Revision.** Snapshots you can compare with today's draft, find and replace, and project search that can ignore the difference between hiragana and katakana or match readings.
- **Progress.** Character targets for the manuscript, a document and a writing session, a deadline, statistics, a daily writing history and a focus mode.
- **Research.** Text notes, images, and web pages saved for offline reading.
- **Posting.** Copy a scene in the notation カクヨム or 小説家になろう expects, or export plain-text files.
- **Private and offline.** No account, no telemetry and no automatic updates. Ruqoku goes online only when you ask it to save a web page.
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

Choose **Try the sample** on the start screen to get your own copy of a short story, *Shiomachi Station*, with ruby, emphasis, synopses and notes to try things on. Press **F1** at any time for the user guide, which is also online in [English](https://lyroxide.github.io/Ruqoku/guide/) and [Japanese](https://lyroxide.github.io/Ruqoku/ja/guide/).

Changes save automatically into the project folder. To back up or move a project, close it and copy the whole folder.

## Known limitations of 0.1

- Plain text is the only export format. EPUB, PDF and DOCX are planned.
- A screen reader can read the interface and the text of a document, but not navigate vertical columns or speak ruby. [Accessibility](https://lyroxide.github.io/Ruqoku/accessibility/) has the details.
- macOS and Windows builds come from CI and have had less hands-on use than the Linux build.

Please report problems on the [issue tracker](https://github.com/Lyroxide/Ruqoku/issues). Include your Ruqoku version, operating system and input method, and replace your own text with a short invented example.

## Build from source

You need Rust 1.100 or later, Python 3, and on Linux the development files for xcb, xkbcommon, Wayland and fontconfig (on Debian or Ubuntu: `libxcb1-dev libxcb-xkb-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libfontconfig-dev`).

```sh
scripts/fetch-fonts.sh          # the bundled fonts, pinned by checksum
cargo build --release --locked  # target/release/ruqoku
```

The first build compiles the GPUI framework and takes a while. `scripts/package-linux.sh`, `scripts/package-macos.sh` and `scripts/package-windows.sh` make the release packages; CI runs them from a version tag (`.github/workflows/release.yml`). [CONTRIBUTING.md](CONTRIBUTING.md) has the rest, and the [design](https://lyroxide.github.io/Ruqoku/design/) is on the documentation site.

## Licence

Ruqoku is free software: you can redistribute it and change it under the terms of the [GNU General Public License, version 3](LICENSE) or (at your option) any later version.

The bundled fonts are under the SIL Open Font License 1.1; each font's licence is beside it in `assets/fonts`. The licences of the Rust crates Ruqoku is built from are collected in `THIRD-PARTY-NOTICES.txt` in every package, written by `scripts/licenses.py`.
