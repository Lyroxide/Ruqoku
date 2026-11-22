//! The application shell (§4): start screen, project window, tree, panes,
//! status bar, settings, copy for posting, import and export.

pub mod actions;
pub mod app;
pub mod compare;
pub mod export_dialog;
pub mod finder;
pub mod import_dialog;
pub mod inspector;
pub mod notices;
pub mod pane;
pub mod placement;
pub mod posting;
pub mod project;
pub mod replace_preview;
pub mod search;
pub mod settings_page;
pub mod shortcuts;
pub mod snapshot_prompt;
pub mod start;
pub mod theme;
pub mod tree;
pub mod value_settings;
pub mod widgets;
pub mod workspace;

pub use app::run;
