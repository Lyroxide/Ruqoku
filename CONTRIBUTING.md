# Contributing to Ruqoku

Thank you for helping. Bug reports, translations, and fixes are all welcome.

## Reporting a problem

Open an issue with your Ruqoku version (Help ▸ About), your operating system, and, for typing problems, your input method. Replace your own writing with a short invented example, and remove titles, paths and URLs from screenshots and logs. The log is `ruqoku.log` in `~/.local/state/ruqoku/logs` on Linux, `~/Library/Logs/Ruqoku` on macOS and `%LOCALAPPDATA%\Ruqoku\logs` on Windows. It never contains your text, titles or URLs.

## Building

See "Build from source" in the [README](README.md). The workspace has five crates:

| Crate | Holds |
|---|---|
| `ruqoku-core` | the document model, project storage, search, snapshots; no GUI |
| `ruqoku-text` | fonts, shaping, segmentation and line breaking; no GUI |
| `ruqoku-editor` | the editor view, on GPUI |
| `ruqoku-ui` | the workspace, panes, dialogs and settings |
| `ruqoku` | the app binary |

A first build compiles GPUI and takes long; later builds only recompile the workspace. Cargo builds GPUI once for each set of features, so stick to these commands, which share builds:

```sh
cargo test -p ruqoku-core            # GUI-free logic, quick even from scratch
cargo test -p ruqoku-text
cargo test --workspace               # everything, and links target/debug/ruqoku
cargo build --release --locked       # the app, optimised
```

`cargo bench -p ruqoku-core` and `cargo bench -p ruqoku-text` check the performance budgets of SPEC §20.11 that need no window, and `cargo bench --workspace --bench continuous` the editor's.

[AGENTS.md](AGENTS.md) has more on builds and on trying the app with `scripts/app`.

## Changes

- [SPEC.md](SPEC.md) is the design. Requirement IDs such as `TY-15` point into it; a change in behaviour updates the spec too.
- Interface text lives in `assets/locales/ruqoku.yaml`, in English and Japanese. Add both.
- `cargo test --workspace` must pass. Changes a user can see deserve a try in the app.
- New dependencies need a licence that GPL-3.0-or-later can take; `python3 -I scripts/licenses.py --check` tells you.
- By contributing you agree that your work is distributed under GPL-3.0-or-later.

## Making a release

1. Set the version in `Cargo.toml` and add its section to `CHANGELOG.md`.
2. Commit, then tag and push: `git tag -a v0.1.0 -m "Ruqoku 0.1.0" && git push origin main v0.1.0`.
3. The Release workflow builds every package and attaches them to a draft release. Check it, then publish it.
4. On Arch Linux, run `packaging/aur/update.sh <version>` and push both AUR packages.
