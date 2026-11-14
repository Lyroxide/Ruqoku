//! Ruqoku (鏤刻): a desktop editor for writing Japanese stories.

use std::sync::Mutex;

use ruqoku_core::log_file::LogFile;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt;
use tracing_subscriber::prelude::*;

/// Logs to standard error and to a file in the log folder (§20.9), which is
/// rotated at 5 MB with five files kept (AR-31). Log lines never contain
/// document text (SP-4).
fn init_logging() {
    let filter = EnvFilter::try_from_env("RUQOKU_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    let file = LogFile::open(&ruqoku_core::settings::paths::log_dir(), "ruqoku.log").ok();
    let stderr = fmt::layer().with_writer(std::io::stderr).with_target(false);
    let registry = tracing_subscriber::registry().with(filter).with(stderr);
    match file {
        Some(f) => registry.with(fmt::layer().with_ansi(false).with_writer(Mutex::new(f))).init(),
        None => registry.init(),
    }
}

fn main() {
    init_logging();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting");
    ruqoku_ui::run();
}
