# Agent notes for Ruqoku

Ruqoku is a desktop editor for writing Japanese stories, written in Rust on GPUI. The design lives in `SPEC.md`. References such as §3.4 or TG-10 point into it.

## Workspace

| Crate | Uses GPUI | Holds |
|---|---|---|
| `ruqoku-core` | no | the document model: buffer, edits, undo |
| `ruqoku-text` | no | fonts, shaping and segmentation |
| `ruqoku-editor` | yes, with test-support in tests | the editor model and view |
| `ruqoku-ui` | yes | the workspace and panes |
| `ruqoku` | yes, through `ruqoku-ui` | the app binary |

## Building and testing

A cold GPUI build takes more than 15 minutes and saturates the machine. It also outlasts the 5-minute prompt cache, so the agent that started it then pays to reload its context. Keep builds rare, warm and one at a time.

1. **Test GPUI-free logic cheaply.** `cargo test -p ruqoku-core` and `cargo test -p ruqoku-text` never touch GPUI, so run them as often as you need.
2. **Make one GPUI build per task, at the end.** Use `cargo test --workspace`. To run fewer tests, filter after `--`, as in `cargo test --workspace -- another_pane`. The filter doesn't change what gets built. Re-running after a fix is fine, because only the workspace crates recompile.
3. **Use only these commands.** The target dir keeps one GPUI build for each of them:

   | Command | GPUI build it reuses |
   |---|---|
   | `cargo test --workspace` | with test-support |
   | `cargo check --workspace --all-targets` or `cargo clippy --workspace --all-targets` (rust-analyzer runs the same check) | with test-support, metadata only |
   | `cargo build` or `cargo run` | without test-support |

   Any other selection compiles GPUI again from scratch. That includes `cargo test -p ruqoku-editor` and a plain `cargo check`. Cargo builds a dependency once per feature set, and the feature set depends on which packages the command selects. The app crate adds `tracing-subscriber` features that reach GPUI's dependencies, and tests add GPUI's test-support. Don't run check or clippy unless the user asks, because the tests already type-check everything.
4. **Run one cargo at a time.** Never start a cargo while another one is running, whether to wait for it or in another directory. If yours is running in the background, wait for its notification.
5. **Never build from an empty target dir.** Don't set `CARGO_TARGET_DIR`, `--target-dir` or `build.target-dir`. Don't build in a git worktree, a clone or a copy of the repo either. This rule covers building an old commit to show that a new test used to fail: reason it out from the code, or ask the user. Builds that select only `-p ruqoku-core` or `-p ruqoku-text` are exempt, because they are cheap even from cold.
6. **Ask before anything cold or long.** Never run `cargo clean` or delete `target/` without asking.
7. **"Don't build" means no cargo at all** for that task, and that includes check. The rule binds reviewers and delegates too. They don't build unless their brief tells them to.

In Claude Code, `.claude/hooks/cargo-guard.py` enforces rules 4 and 5. Other agents follow them by hand.
