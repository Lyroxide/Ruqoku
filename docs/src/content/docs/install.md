---
title: Install
description: Download Ruqoku for Windows, macOS or Linux, or build it from source.
---

Download the file for your system from the [releases page](https://github.com/Lyroxide/Ruqoku/releases).

| System | File |
|---|---|
| Windows 10 or 11, x64 | `ruqoku-<version>-windows-x86_64-setup.exe` installs for your user only and needs no administrator rights. The `.zip` runs from wherever you unpack it. |
| macOS 11 or later, Apple silicon or Intel | `ruqoku-<version>-macos-universal.dmg`. Drag Ruqoku to Applications. |
| Linux, x86-64 | `ruqoku-<version>-linux-x86_64.AppImage`: make it executable and run it. The `.tar.gz` holds an `install.sh` that installs into `~/.local`. On Arch Linux, install [`ruqoku`](https://aur.archlinux.org/packages/ruqoku) or [`ruqoku-bin`](https://aur.archlinux.org/packages/ruqoku-bin) from the AUR. |

Each release lists SHA-256 checksums in `SHA256SUMS.txt`.

## First launch of an unsigned build

Releases may not carry a paid code-signing identity yet.

- Windows shows "Windows protected your PC". Choose **More info**, then **Run anyway**.
- macOS says it cannot check Ruqoku for malicious software. Choose **Done**, then open **System Settings ▸ Privacy & Security** and choose **Open Anyway** next to Ruqoku.

## What Linux needs

A Wayland or X11 session, a working Vulkan driver, and `libxkbcommon-x11` (installed on almost every desktop). The AppImage needs FUSE; without it, run it with `--appimage-extract-and-run`.

## Getting started

Choose **Try the sample** on the start screen to get your own copy of a short story, *Shiomachi Station*, with ruby, emphasis, synopses and notes to try things on. Press **F1** at any time for the [user guide](/guide/), which is built into the app.

Changes save automatically into the project folder. To back up or move a project, close it and copy the whole folder.

## Build from source

You need Rust 1.100 or later, Python 3, and on Linux the development files for xcb, xkbcommon, Wayland and fontconfig (on Debian or Ubuntu: `libxcb1-dev libxcb-xkb-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libfontconfig-dev`).

```sh
scripts/fetch-fonts.sh          # the bundled fonts, pinned by checksum
cargo build --release --locked  # target/release/ruqoku
```

The first build compiles the GPUI framework and takes a while. `scripts/package-linux.sh`, `scripts/package-macos.sh` and `scripts/package-windows.sh` make the release packages; CI runs them from a version tag (`.github/workflows/release.yml`). [CONTRIBUTING.md](https://github.com/Lyroxide/Ruqoku/blob/main/CONTRIBUTING.md) has the rest, and the [design](/design/) describes how Ruqoku is meant to work.
