//! The colour each kind of note marks the text in, on light and on dark
//! paper. The editor's marks, the note box and the inspector take it from
//! here, so that a kind looks the same wherever it is shown.
//!
//! Revision notes are amber. Foreshadowing is violet, and links a
//! blue-green that is neither the slate blue of a name's dots nor the green
//! of inserted text; text being composed is underlined in the ink itself.

use gpui_kit::{Hsla, rgb};
use ruqoku_core::comments::Kind;

/// The colour of a note's underline, at full strength.
pub fn line(kind: &Kind, dark: bool) -> Hsla {
    rgb(match (kind, dark) {
        (Kind::Revision { .. }, false) => 0xC48A00,
        (Kind::Revision { .. }, true) => 0xE6B422,
        (Kind::Foreshadowing { .. }, false) => 0x8A4CC2,
        (Kind::Foreshadowing { .. }, true) => 0xC39BF0,
        (Kind::Link(_), false) => 0x0A7D74,
        (Kind::Link(_), true) => 0x46C6B8,
    })
    .into()
}

/// The colour a note washes its phrase in, at full strength. A link leaves
/// the phrase unwashed: it is underlined alone.
pub fn wash(kind: &Kind, dark: bool) -> Option<Hsla> {
    let hex = match (kind, dark) {
        (Kind::Revision { .. }, false) => 0xE8B931,
        (Kind::Revision { .. }, true) => 0xD4A017,
        (Kind::Foreshadowing { .. }, false) => 0xB487E3,
        (Kind::Foreshadowing { .. }, true) => 0x9C70D8,
        (Kind::Link(_), _) => return None,
    };
    Some(rgb(hex).into())
}
