---
name: try-ruqoku
description: Launch Ruqoku and drive it to see a change working in the real app, with keys, pasted text and screenshots. Use to run, start or screenshot the app, or to check a UI change by hand.
---

# Try Ruqoku

Follow "Trying the app" in `AGENTS.md`. In short:

1. Run `cargo test --workspace`. It links `target/debug/ruqoku` with the GPUI build the tests use. Don't use `cargo run` or `cargo build`.
2. Run `scripts/app start`, or `scripts/app start --fresh` for a clean sample project.
3. Leave the test workspace hidden. Use `scripts/app key ...` and avoid clipboard actions (including `paste`) unless the user explicitly agrees to share their clipboard.
4. Take `scripts/app shot` and read the PNG it prints. Check `scripts/app log` for warnings and panics.
5. Run `scripts/app stop`.

`scripts/app help` lists every command.
