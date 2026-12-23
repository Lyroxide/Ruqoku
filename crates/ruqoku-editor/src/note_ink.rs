use ruqoku_core::comments::Kind;
use ruqoku_core::theme::{Colors, NoteColors};

/// The colours of a kind of note.
pub fn of<'a>(kind: &Kind, c: &'a Colors) -> &'a NoteColors {
    match kind {
        Kind::Revision { .. } => &c.revision,
        Kind::Foreshadowing { .. } => &c.foreshadowing,
        Kind::Link(_) => &c.link,
        Kind::Illustration(_) => &c.illustration,
    }
}
