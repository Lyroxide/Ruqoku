//! Gives the Windows executable its icon and version information. GPUI takes
//! the window's icon from icon resource 1 of the executable, and Explorer and
//! the Start menu show the same one. GPUI embeds the manifest itself (its
//! `windows-manifest` feature), so this adds no manifest. Builds for other
//! systems do nothing here.
#![allow(clippy::print_stdout, reason = "cargo reads build-script instructions from stdout")]

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let packaging = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging");
    let icon = packaging.join("icons/ruqoku.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-env-changed=RC");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        println!("cargo:warning=the executable gets no icon: only MSVC builds compile Windows resources");
        return;
    }
    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe was not found, so the executable gets no icon. Install the Windows SDK");
        return;
    };
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let script = out.join("ruqoku.rc");
    let res = out.join("ruqoku.res");
    std::fs::write(&script, resource_script(&icon)).expect("write ruqoku.rc");
    let status = Command::new(&rc)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res)
        .arg(&script)
        .status()
        .unwrap_or_else(|e| panic!("could not run {}: {e}", rc.display()));
    assert!(status.success(), "{} failed on {}", rc.display(), script.display());
    // The linker takes a compiled resource file as one more input.
    println!("cargo:rustc-link-arg-bins={}", res.display());
}

fn resource_script(icon: &Path) -> String {
    let number = |name: &str| env::var(name).ok().and_then(|v| v.parse::<u16>().ok()).unwrap_or(0);
    let (major, minor, patch) =
        (number("CARGO_PKG_VERSION_MAJOR"), number("CARGO_PKG_VERSION_MINOR"), number("CARGO_PKG_VERSION_PATCH"));
    let version = env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let icon = icon.display().to_string().replace('\\', "\\\\");
    format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "FileDescription", "Ruqoku"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "ruqoku"
      VALUE "LegalCopyright", "GPL-3.0-or-later"
      VALUE "OriginalFilename", "ruqoku.exe"
      VALUE "ProductName", "Ruqoku"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    )
}

/// `RC` if set, else the newest Windows 10/11 SDK's resource compiler for
/// this machine.
fn find_rc() -> Option<PathBuf> {
    if let Some(rc) = env::var_os("RC") {
        return Some(rc.into());
    }
    let host = match env::var("HOST").ok()?.split('-').next()? {
        "aarch64" => "arm64",
        "i686" => "x86",
        _ => "x64",
    };
    let base = env::var_os("ProgramFiles(x86)").map_or_else(|| PathBuf::from(r"C:\Program Files (x86)"), PathBuf::from);
    let bin = base.join(r"Windows Kits\10\bin");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(&bin)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join(host).join("rc.exe").is_file())
        .collect();
    // Folders are named like 10.0.22621.0; compare them number by number.
    versions.sort_by_key(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.split('.').map(|part| part.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>())
            .unwrap_or_default()
    });
    versions.pop().map(|p| p.join(host).join("rc.exe"))
}
