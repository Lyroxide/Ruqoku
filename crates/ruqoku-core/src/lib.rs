//! Ruqoku core: the document model, canonical notation, editing engine,
//! typing assists, counting, export, project storage and settings.
//! Nothing here depends on the UI framework.

pub mod assists;
pub mod buffer;
pub mod cards;
pub mod collections;
pub mod compare;
pub mod count;
pub mod doc;
pub mod edit;
pub mod export;
pub mod focus;
pub mod font;
pub mod fsx;
pub mod fuzzy;
pub mod history;
pub mod i18n;
pub mod images;
pub mod memos;
pub mod import;
pub mod journal;
pub mod keymap;
pub mod layout;
pub mod lock;
pub mod log_file;
pub mod nav;
pub mod notation;
pub mod order;
pub mod outline;
pub mod project;
pub mod recent;
pub mod recovery;
pub mod save_queue;
pub mod search;
pub mod settings;
pub mod system;
pub mod targets;
pub mod text;
pub mod timestamp;
pub mod updates;
pub mod util;
pub mod warnings;
pub mod watch;
pub mod web;
pub mod workspace;
pub mod writing_history;
