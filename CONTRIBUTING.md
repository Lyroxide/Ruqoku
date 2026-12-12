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

`cargo bench -p ruqoku-core` and `cargo bench -p ruqoku-text` check the performance budgets of the design's [§20.11](https://lyroxide.github.io/Ruqoku/design/20-technical-architecture/#2011-performance-budgets) that need no window, and `cargo bench --workspace --bench continuous` the editor's.

[AGENTS.md](AGENTS.md) has more on builds and on trying the app with `scripts/app`.

## Changes

- The [design](https://lyroxide.github.io/Ruqoku/design/) is in `docs/src/content/docs/design/`, one page per section: §5.8 is in `05-editor.md`. Requirement IDs such as `TY-15` point into it; a change in behaviour updates the design too.
- Interface text lives in `assets/locales/ruqoku.yaml`, in English and Japanese. Add both.
- `cargo test --workspace` must pass. Changes a user can see deserve a try in the app.
- New dependencies need a licence that GPL-3.0-or-later can take; `python3 -I scripts/licenses.py --check` tells you.
- By contributing you agree that your work is distributed under GPL-3.0-or-later.

## Documentation

The [documentation site](https://lyroxide.github.io/Ruqoku/) is an Astro Starlight project in `docs/`, with its pages in `docs/src/content/docs/` and the Japanese ones under `ja/`. It needs Node 22.23 or later:

```sh
cd docs
npm ci
npm run dev                          # http://localhost:4321/Ruqoku/, reloading as you edit
npm run build                        # docs/dist, as GitHub Pages serves it
```

In the design, `§5.2`, `ED-48` and `Appendix A` become links to their section or requirement by themselves (`docs/src/plugins/spec-links.mjs`). Write other links between pages from the site's root, such as `/design/` or `/ja/guide/`.

The app shows the user guide, `guide.md` and `ja/guide.md`, when you press F1. Each `##` heading there is a topic in the app, so a change to the guide needs `cargo test --workspace` and a look in the app too.

The Docs workflow publishes the site when a push to `main` changes `docs/`.

## Making a release

1. Set the version in `Cargo.toml` and add its section to `CHANGELOG.md`.
2. Commit, then tag and push: `git tag -a v0.1.0 -m "Ruqoku 0.1.0" && git push origin main v0.1.0`.
3. The Release workflow builds every package and attaches them to a draft release. Check it, then publish it.
4. On Arch Linux, run `packaging/aur/update.sh <version>` and push both AUR packages.
