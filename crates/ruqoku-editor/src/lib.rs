//! The editor: documents in a pane — one in the Editor view, several in the
//! Continuous view — typeset by `ruqoku-text` and painted through GPUI (§5, §20).

pub mod actions;
pub mod config;
pub mod ime;
pub mod keymap;
pub mod model;
pub mod ruby;
pub mod view;

pub use config::EditorConfig;
pub use model::{DocEvent, DocModel};
pub use view::{DocPos, EditorEvent, EditorView, ViewSelection};
