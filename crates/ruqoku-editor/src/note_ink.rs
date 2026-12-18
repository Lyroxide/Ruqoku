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
        (Kind::Illustration(_), false) => 0x126DB2,
        (Kind::Illustration(_), true) => 0x71B8FA,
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
        (Kind::Link(_) | Kind::Illustration(_), _) => return None,
    };
    Some(rgb(hex).into())
}
