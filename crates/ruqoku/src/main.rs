#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Mutex;

use ruqoku_core::log_file::LogFile;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt;
use tracing_subscriber::prelude::*;

fn init_logging() {
    let filter = EnvFilter::try_from_env("RUQOKU_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    // The HTTP and TLS libraries would log addresses and headers.
    let filter = ["ureq=warn", "rustls=warn"].into_iter().filter_map(|d| d.parse().ok()).fold(filter, EnvFilter::add_directive);
    let file = LogFile::open(&ruqoku_core::settings::paths::log_dir(), "ruqoku.log").ok();
    let stderr = fmt::layer().with_writer(std::io::stderr).with_target(false);
    let registry = tracing_subscriber::registry().with(filter).with(stderr);
    match file {
        Some(f) => registry.with(fmt::layer().with_ansi(false).with_writer(Mutex::new(f))).init(),
        None => registry.init(),
    }
}

/// Exercise the same lookup and face loader as the editor, without a display,
/// a network connection or access to the writer's settings. Used on the
/// unpacked artefacts, not just the build tree.
fn check_assets() -> Result<(), String> {
    use ruqoku_text::FontRegistry;
    let fonts = FontRegistry::bundled().ok_or("missing assets/fonts")?;
    let assets = ruqoku_text::fonts::assets_dir().ok_or("missing assets")?;
    for preset in ruqoku_core::focus::BUILT_IN.iter() {
        if let ruqoku_core::focus::Backdrop::Image { file, .. } = &preset.backdrop {
            if !assets.join("focus").join(file).is_file() {
                return Err(format!("missing focus backdrop: {file}"));
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        let emoji = assets.join(ruqoku_text::fonts::EMOJI_FILE);
        if !emoji.is_file() || !emoji.with_file_name("OFL.txt").is_file() {
            return Err("missing emoji font or licence".into());
        }
    }
    for family in fonts.families() {
        for face in &family.faces {
            fonts.load(&family.id, face.weight).map_err(|e| format!("{}: {e}", face.path.display()))?;
            if !face.path.with_file_name("OFL.txt").is_file() {
                return Err(format!("{}: missing OFL.txt", family.name));
            }
        }
    }
    Ok(())
}

#[allow(clippy::print_stdout, clippy::print_stderr, reason = "command-line requests before the GUI starts")]
fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let arg = args.next();
    let path = match arg.as_deref().and_then(|s| s.to_str()) {
        Some("--version" | "-V") => {
            println!("Ruqoku {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some("--check-assets") => {
            return match check_assets() {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("Ruqoku: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        Some("--help" | "-h") => {
            println!("{}", ruqoku_core::i18n::system_lang().t("app.usage"));
            return ExitCode::SUCCESS;
        }
        Some("--") => args.next(),
        Some(s) if cfg!(target_os = "macos") && s.starts_with("-psn_") => None,
        _ => arg,
    };
    let projects = path.into_iter().chain(args).map(PathBuf::from).map(|p| std::path::absolute(&p).unwrap_or(p));
    init_logging();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting");
    ruqoku_ui::run(projects);
    ExitCode::SUCCESS
}
