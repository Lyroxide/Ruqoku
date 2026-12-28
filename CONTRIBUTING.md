# Contributing to Ruqoku

Thank you for helping. Bug reports, translations, and fixes are all welcome.

## Reporting a problem

Open an issue with your Ruqoku version (Help > About Ruqoku), your operating system, and, for typing problems, your input method. Replace your own writing with a short invented example, and remove titles, paths and URLs from screenshots and logs. The log is `ruqoku.log` in `~/.local/state/ruqoku/logs` on Linux, `~/Library/Logs/Ruqoku` on macOS and `%LOCALAPPDATA%\Ruqoku\logs` on Windows. It never contains your text, item titles or URLs, but it can contain paths, and a project's folder is named after its title.

## Building

See "Build from source" in the [README](README.md). The workspace has six crates:

| Crate | Holds |
|---|---|
| `ruqoku-core` | the document model, project storage, search, snapshots; no GUI |
| `ruqoku-proofread` | Japanese prose analysis on document snapshots; no GUI |
| `ruqoku-text` | fonts, shaping, segmentation and line breaking; no GUI |
| `ruqoku-editor` | the editor view, on GPUI |
| `ruqoku-ui` | the workspace, panes, dialogs and settings |
| `ruqoku` | the app binary |

The proofreader bundles the [Vaporetto BCCWJ short-unit model](https://github.com/daac-tools/vaporetto-models/releases/download/v0.5.0/bccwj-suw_c1.0.tar.xz).
Its copyright notice and MIT licence are in [data/segmenter](crates/ruqoku-proofread/data/segmenter/).

A first build compiles GPUI and takes long; later builds only recompile the workspace. Cargo builds GPUI once for each set of features, so stick to these commands, which share builds:

```sh
cargo test -p ruqoku-core            # GUI-free logic, quick even from scratch
cargo test -p ruqoku-text
cargo test --workspace               # everything, and links target/debug/ruqoku
cargo build --release --locked       # the app, optimised
```

Run `cargo bench -p ruqoku-core --bench search --bench compare` for search and comparison, `cargo bench -p ruqoku-text --bench budgets` for layout and typing, and `cargo bench --workspace --bench continuous` for scrolling the Continuous view.

The `stress` benches in core and text and the `publish` bench in text need the sample project made by `scripts/stress-project.py --corpus /path/to/aozora-epubs`. The default output is `/tmp/ruqoku-stress/project`. To use another directory, pass a new or empty folder with `--out` and set `RUQOKU_STRESS_PROJECT` to that folder when running the benches.

[AGENTS.md](AGENTS.md) has more on builds and on trying the app with `scripts/app`.

## Changes

- The code is the specification. A change a user can see updates the [user guide](https://lyroxide.github.io/Ruqoku/) page that describes it, in English and Japanese.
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

Every page except `install.md` is also a topic in the app's help (F1), in the order `crates/ruqoku-ui/src/guide.rs` lists them, which is the order of the sidebar in `docs/astro.config.mjs`. A new page goes in both lists, and `cargo test --workspace` checks that none is missing. The app renders headings, lists, tables, code and links, so pages are plain Markdown, without HTML, MDX components or images. Link between pages with a relative path such as `../snapshots/`, which works on the site and switches topics in the app. A change to a page needs `cargo test --workspace` and a look in the app too.

The Docs workflow publishes the site when a push to `main` changes `docs/`.

## Making a release

1. Set the version in `Cargo.toml` and add its section to `CHANGELOG.md`.
2. Commit, then tag and push: `git tag -a v<version> -m "Ruqoku <version>" && git push origin main v<version>`.
3. The Release workflow builds every package and attaches them to a draft release. Check it, then publish it.
4. On Arch Linux, run `packaging/aur/update.sh <version>` and push both AUR packages.
