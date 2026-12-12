//! An integration test makes `cargo test --workspace` link the app at
//! `target/debug/ruqoku` with the GPUI build the tests already compiled, so
//! agents can try the app without a second build (AGENTS.md, "Trying the app").

#[test]
fn app_binary_is_linked() {
    let exe = std::path::Path::new(env!("CARGO_BIN_EXE_ruqoku"));
    assert!(exe.is_file(), "{} is missing", exe.display());
}

#[test]
fn packaged_app_can_check_its_version_and_fonts_without_a_display() {
    let binary = env!("CARGO_BIN_EXE_ruqoku");
    let version = std::process::Command::new(binary).arg("--version").output().unwrap();
    assert!(version.status.success());
    assert_eq!(String::from_utf8(version.stdout).unwrap().trim(), concat!("Ruqoku ", env!("CARGO_PKG_VERSION")));
    let assets = std::process::Command::new(binary).arg("--check-assets").status().unwrap();
    assert!(assets.success());
    let missing = std::process::Command::new(binary)
        .env("RUQOKU_ASSETS", "nonexistent-assets")
        .arg("--check-assets").output().unwrap();
    assert!(!missing.status.success());
}
