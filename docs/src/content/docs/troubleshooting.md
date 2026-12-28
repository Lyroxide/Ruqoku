---
title: Troubleshooting
description: Japanese IME on Linux, Vulkan/FUSE startup issues, project open errors, corrupt config files, logs and bug reports.
---

## Japanese input on Linux

Verify your IME works in other apps first.

- **Wayland:** Uses Wayland's text-input protocol; run fcitx5 or IBus as your desktop's Wayland input method.
- **X11:** Connects via XIM using `XMODIFIERS`, e.g. `XMODIFIERS=@im=fcitx` or `XMODIFIERS=@im=ibus`.

## Startup and rendering

- **Unsigned first-launch warning:** Windows: **More info** > **Run anyway**. macOS: **Done**, then **System Settings > Privacy & Security > Open Anyway**.
- **Blank, slow or missing window on Linux:** Requires a working Vulkan driver (software drivers are slow; missing drivers log `could not open a project window`). Install your GPU's Vulkan driver package.
- **AppImage fails to launch:** Needs FUSE; without it, run with `--appimage-extract-and-run`.
- **File dialogs don't open on Linux:** Install `xdg-desktop-portal-gtk` (or another file-chooser portal backend) and sign out and back in.
- **Exits immediately on launch:** Keep the `assets` folder beside the `ruqoku` binary (terminal prints `the bundled fonts could not be found` if moved apart).

## Project won't open

| Message | Fix |
|---|---|
| **This is not a Ruqoku project** | Open the folder containing `project.toml`, or `project.toml` itself. |
| **Folder not found** (recent list) | Click the book > **Find the folder…** to relink, or right-click **Remove from list**. |
| **Saved by a newer version of Ruqoku** | Update Ruqoku to the version named. |
| **The project file could not be read** | Fix the line reported in `project.toml`, or restore a backup. |
| **Another file or folder is in the way** | Move the named destination outside the project, keep the source and `.ruqoku/` intact, and reopen. |
| **Could not finish saving** | Close other apps locking the path, check permissions, and reopen without deleting `.ruqoku/`. |
| **Already open on this computer / another computer** | Switch to the open window, or close on the other computer and let sync finish. If a stale local lock survives a restart, quit Ruqoku and delete `.ruqoku/lock`. |
| **Could not open the project:** (permission / read-only) | Ruqoku needs write access; copy the project to a writable folder. |

For save failures, frequent external-edit conflicts, or read-only non-UTF-8 documents, see [Saving and recovery](../saving/) and [The project folder](../project-files/).

## Corrupt settings, keymap, presets or fonts

When `settings.toml`, `keymap.toml`, `focus/presets.toml` or `fonts/imported.toml` cannot be read, Ruqoku refuses to overwrite it so your file isn't lost. Fix or delete the file in Ruqoku's config folder (see [The project folder](../project-files/)) and restart. For `Skipped unreadable font file`, delete that file from `<config>/fonts/` and re-import.

## Logs and reporting problems

| System | Log folder |
|---|---|
| Linux | `~/.local/state/ruqoku/logs` (or `$XDG_STATE_HOME/ruqoku/logs`) |
| macOS | `~/Library/Logs/Ruqoku` |
| Windows | `%LOCALAPPDATA%\Ruqoku\logs` |

The active log is `ruqoku.log` (rotated to `.1`–`.4` at 5 MB). Run with `RUQOKU_LOG=debug` for verbose output.

Report bugs on [GitHub Issues](https://github.com/Lyroxide/Ruqoku/issues) with:

- Ruqoku version (**Help > About Ruqoku**), OS version, and IME (for typing issues)
- Minimal reproduction steps using invented text (not your manuscript), expected vs actual result
- Logs or screenshots scrubbed of titles, URLs and file paths (project folder paths include the project title)
