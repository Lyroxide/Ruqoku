# Agent notes for Ruqoku

Ruqoku is a desktop editor for writing Japanese stories, written in Rust on GPUI. The code is its only specification. There is no design document, and comments never cite requirement IDs or section numbers.

The documentation site in `docs/` is the user guide, an Astro Starlight project in English and Japanese. CONTRIBUTING.md says how to build it; npm is not cargo, so the build rules below don't apply to it. A change a user can see updates the guide page that describes it, in both languages. The app embeds the guide's pages for F1 (`crates/ruqoku-ui/src/guide.rs` lists them) and `docs/src/assets/logo.svg` for the start screen.

## Workspace

| Crate | Uses GPUI | Holds |
|---|---|---|
| `ruqoku-core` | no | the document model (buffer, edits, undo) and the publication model with EPUB and DOCX export |
| `ruqoku-proofread` | no | Japanese prose analysis on document snapshots |
| `ruqoku-text` | no | fonts, shaping, segmentation, print layout, pagination and PDF export |
| `ruqoku-editor` | yes, with test-support in tests | the editor model and view |
| `ruqoku-ui` | yes | the workspace, panes, print preview and export controls |
| `ruqoku` | yes, through `ruqoku-ui` | the app binary |

## Building and testing

A cold GPUI build takes more than 15 minutes and saturates the machine. It also outlasts the 5-minute prompt cache, so the agent that started it then pays to reload its context. Two things cause one: a command that selects packages differently from the commands below, and an empty target dir. Avoid both and run one cargo at a time. A warm rebuild only recompiles the workspace crates and takes seconds, so test and relaunch the app as often as the task needs.

1. **Test GPUI-free logic with `cargo test -p ruqoku-core` and `cargo test -p ruqoku-text`.** They never touch GPUI and are cheap even from cold.
2. **Test everything else with `cargo test --workspace`.** To run fewer tests, filter after `--`, as in `cargo test --workspace -- another_pane`. The filter doesn't change what gets built. The same run links the app at `target/debug/ruqoku`, so trying the app needs no other build.
3. **Use only these commands.** The target dir keeps one GPUI build for each of them:

   | Command | GPUI build it reuses |
   |---|---|
   | `cargo test --workspace` | with test-support |
   | `cargo check --workspace --all-targets` or `cargo clippy --workspace --all-targets` (rust-analyzer runs the same check) | with test-support, metadata only |
   | `cargo build` or `cargo run` | without test-support |

   Any other selection compiles GPUI again from scratch. That includes `cargo test -p ruqoku-editor` and a plain `cargo check`. Cargo builds a dependency once per feature set, and the feature set depends on which packages the command selects. The app crate adds `tracing-subscriber` features that reach GPUI's dependencies, and tests add GPUI's test-support. Don't run check or clippy unless the user asks, because the tests already type-check everything. Don't run `cargo build` or `cargo run` unless the user asks either. Nothing else keeps their GPUI build warm, so the first one after a dependency change recompiles much of GPUI.
4. **Run one cargo at a time.** Never start a cargo while another one is running, whether to wait for it or in another directory. If yours is running in the background, wait for its notification.
5. **Never build from an empty target dir.** Don't set `CARGO_TARGET_DIR`, `--target-dir` or `build.target-dir`. Don't build in a git worktree, a clone or a copy of the repo either. This rule covers building an old commit to show that a new test used to fail: reason it out from the code, or ask the user. Builds that select only `-p ruqoku-core` or `-p ruqoku-text` are exempt, because they are cheap even from cold.
6. **Ask before anything cold or long.** Never run `cargo clean` or delete `target/` without asking.
7. **"Don't build" means no cargo at all** for that task, and that includes check. The rule binds reviewers and delegates too. They don't build unless their brief tells them to.

In Claude Code, `.claude/hooks/cargo-guard.py` enforces rules 4 and 5. Other agents follow them by hand.

## Trying the app

Tests can't show layout, vertical text or how an interaction feels. Finish any change a user can see by trying it in the app: launch it, use the path you changed, and read a screenshot of the result. If you couldn't, say why in your report. "The tests pass" doesn't mean the change works.

`scripts/app` runs `target/debug/ruqoku` with its settings and state in a scratch folder. It opens the window silently at 1520 by 990 on Hyprland's hidden `special:ruqoku-test` workspace. Both drivers pin the window to the widest monitor after rotation and scaling, regardless of focus. Never switch monitor focus or shrink the window to work around a clipped capture. Leave that workspace hidden and use the PID-targeted keys and window-only screenshots below. `scripts/bench-app.py` uses the same launch and capture path. Both refuse to launch on a visible workspace, including when overriding `RUQOKU_TRY_WORKSPACE`. The app driver refuses a binary older than the sources, so run `cargo test --workspace` first.

```sh
scripts/app start                # the sample project: an episode with ruby and emphasis, and a 100,000-character 長編
scripts/app key ctrl+p           # keys, one or more, like ctrl+shift+t, Return, End, a
scripts/app key Return
scripts/app shot                 # prints the PNG's path; read it
scripts/app log                  # the end of the app's log
scripts/app stop                 # ctrl+q, as a user would quit
```

Hyprland workspaces share the user's clipboard. Avoid clipboard actions unless the user explicitly agrees. Only then use `RUQOKU_TRY_CLIPBOARD=1 scripts/app paste 第一話` or enable clipboard shortcuts. Paste temporarily replaces clipboard text and doesn't simulate IME composition.

`start --fresh` throws away the sample project, settings and state from earlier runs. `start <folder>` opens another project instead. The binary has GPUI's test-support, which only adds test APIs. Use the app itself, not `cargo run`, which would also start the second GPUI build that rule 3 avoids.
