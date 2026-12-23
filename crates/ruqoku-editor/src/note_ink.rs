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

/// What a kind of note is told apart by where there are no colours, as in
/// print.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Texture {
    Flat,
    Hatched,
    Dotted,
}

/// How a kind of note's colour lies under the words it is about.
pub fn texture(kind: &Kind, c: &Colors) -> Texture {
    match kind {
        Kind::Foreshadowing { .. } if c.eink => Texture::Hatched,
        Kind::Link(_) | Kind::Illustration(_) if c.eink => Texture::Dotted,
        _ => Texture::Flat,
    }
}
