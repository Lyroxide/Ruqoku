//! An integration test makes `cargo test --workspace` link the app at
//! `target/debug/ruqoku` with the GPUI build the tests already compiled, so
//! agents can try the app without a second build (AGENTS.md, "Trying the app").

#[test]
fn app_binary_is_linked() {
    let exe = std::path::Path::new(env!("CARGO_BIN_EXE_ruqoku"));
    assert!(exe.is_file(), "{} is missing", exe.display());
}
