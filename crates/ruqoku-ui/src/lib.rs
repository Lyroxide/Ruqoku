//! The application shell (§4): start screen, project window, tree, pane,
//! status bar, settings and copy for posting.

pub mod actions;
pub mod app;
pub mod settings_page;
pub mod start;
pub mod theme;
pub mod tree;
pub mod workspace;

pub use app::run;
