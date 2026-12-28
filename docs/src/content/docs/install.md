---
title: Install
description: Download Ruqoku for Windows, macOS or Linux, or build it from source.
---

Download a release from [GitHub Releases](https://github.com/Lyroxide/Ruqoku/releases). Each release includes SHA-256 checksums in `SHA256SUMS.txt`.

| System | Package |
|---|---|
| Windows 10/11 (x64) | `ruqoku-<version>-windows-x86_64-setup.exe` (installs per-user without admin rights) or portable `.zip` |
| macOS 11+ (Apple silicon / Intel) | `ruqoku-<version>-macos-universal.dmg` — drag Ruqoku to Applications |
| Linux (x86-64) | `ruqoku-<version>-linux-x86_64.AppImage` (make executable and run) or `.tar.gz` (`install.sh` installs to `~/.local` and adds a desktop entry) |

## Unsigned builds

Releases may not carry a paid code-signing certificate:

- **Windows:** In "Windows protected your PC", choose **More info** > **Run anyway**.
- **macOS:** Click **Done**, then open **System Settings > Privacy & Security** and click **Open Anyway** next to Ruqoku.

## Linux requirements

- Wayland or X11 session, a working Vulkan driver, and `libxkbcommon-x11`.
- FUSE for the AppImage. Without FUSE, run it with `--appimage-extract-and-run`.
- `xdg-desktop-portal` with a file-chooser backend for file dialogs. If file pickers fail to open, install `xdg-desktop-portal-gtk` and sign out and back in.

## Build from source

Requires Rust 1.100+, Python 3, and on Linux the development packages for xcb, xkbcommon, Wayland and fontconfig (Debian/Ubuntu: `libxcb1-dev libxcb-xkb-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libfontconfig-dev`).

```sh
scripts/fetch-fonts.sh          # bundled fonts, verified by checksum
cargo build --release --locked  # target/release/ruqoku
```

Release packaging scripts (`scripts/package-linux.sh`, `package-macos.sh`, `package-windows.sh`) and crate details are in [CONTRIBUTING.md](https://github.com/Lyroxide/Ruqoku/blob/main/CONTRIBUTING.md). Next: [Getting started](../getting-started/).
