pub mod actions;
pub mod backdrop;
pub mod colors;
pub mod comment;
pub mod config;
mod fenwick;
pub mod ime;
pub mod keymap;
pub mod look;
pub mod model;
pub mod note_ink;
pub mod ruby;
pub mod scale;
pub mod view;

pub use backdrop::EditorPaper;
pub use config::{EditorConfig, Translate};
pub use look::Look;
pub use model::{DocConfig, DocEvent, DocModel, FirstEditWatch};
pub use view::{
    DocPos, EditorEvent, EditorView, FindMatch, FindQuery, InvisibleKind, InvisibleMark, LinkAt, Meant, NameAt,
    NameMark, ScrollPos, ViewSelection,
};
