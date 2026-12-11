//! Font family identities, shared by the settings and the text engine (§18).
//!
//! The settings store a [`FamilyId`] for each writing mode; the font registry
//! in the text engine resolves it to faces.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::project::WritingMode;

/// A font family the editor can use, named by where it comes from (§18.1).
///
/// In `settings.toml` it is one string: the id of a bundled family
/// (`noto-serif-jp`), `imported:` followed by a family name, or `system:`
/// followed by a family name and optionally `::<style>` (FN-13).
/// Any other string reads as the id of a bundled family. An id the registry
/// does not know falls back to the default, and the string is written back
/// unchanged, so a value from a later version survives a save (FN-16).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum FamilyId {
    /// A family that ships with the application, by its id (§18.2).
    Bundled(String),
    /// A family the user imported, by its family name (§18.3).
    Imported(String),
    /// A family installed on the computer, by its family and optional style name (FN-13).
    System { family: String, style: Option<String> },
}

const IMPORTED: &str = "imported:";
const SYSTEM: &str = "system:";
const STYLE_SEP: &str = "::";

impl FamilyId {
    /// The bundled default for a writing mode (§5.13), and the fallback when
    /// the chosen family is missing (FN-16). Both modes start in Mincho, the
    /// face a novel is printed in, so switching direction keeps the prose's
    /// look; each can still be given its own face (ED-11).
    pub fn default_for(_mode: WritingMode) -> FamilyId {
        FamilyId::Bundled("noto-serif-jp".into())
    }

    /// Constructs a [`FamilyId::System`], treating an empty style as `None`.
    pub fn system(family: impl Into<String>, style: Option<impl Into<String>>) -> FamilyId {
        let style = style.map(Into::into).filter(|s| !s.is_empty());
        FamilyId::System { family: family.into(), style }
    }

    /// The `(family, style)` pair when this is a system font (FN-13).
    pub fn system_family(&self) -> Option<(&str, Option<&str>)> {
        match self {
            FamilyId::System { family, style } => Some((family.as_str(), style.as_deref())),
            _ => None,
        }
    }
}

impl fmt::Display for FamilyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FamilyId::Bundled(id) => f.write_str(id),
            FamilyId::Imported(name) => write!(f, "{IMPORTED}{name}"),
            FamilyId::System { family, style: Some(style) } if !style.is_empty() => {
                write!(f, "{SYSTEM}{family}{STYLE_SEP}{style}")
            }
            FamilyId::System { family, .. } => write!(f, "{SYSTEM}{family}"),
        }
    }
}

impl From<String> for FamilyId {
    fn from(s: String) -> Self {
        if let Some(name) = s.strip_prefix(IMPORTED) {
            FamilyId::Imported(name.into())
        } else if let Some(rest) = s.strip_prefix(SYSTEM) {
            match rest.rsplit_once(STYLE_SEP) {
                Some((family, style)) if !style.is_empty() => {
                    FamilyId::System { family: family.into(), style: Some(style.into()) }
                }
                _ => FamilyId::System { family: rest.into(), style: None },
            }
        } else {
            FamilyId::Bundled(s)
        }
    }
}

impl From<FamilyId> for String {
    fn from(id: FamilyId) -> Self {
        id.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_forms_round_trip() {
        for (s, id) in [
            ("noto-serif-jp", FamilyId::Bundled("noto-serif-jp".into())),
            ("imported:Source Han Serif", FamilyId::Imported("Source Han Serif".into())),
            ("system:ヒラギノ明朝 ProN", FamilyId::System { family: "ヒラギノ明朝 ProN".into(), style: None }),
            (
                "system:ヒラギノ明朝 ProN::W3",
                FamilyId::System { family: "ヒラギノ明朝 ProN".into(), style: Some("W3".into()) },
            ),
            ("system:A: B", FamilyId::System { family: "A: B".into(), style: None }),
            (
                "system:A: B::Bold Italic",
                FamilyId::System { family: "A: B".into(), style: Some("Bold Italic".into()) },
            ),
            ("download:X", FamilyId::Bundled("download:X".into())),
            ("", FamilyId::Bundled(String::new())),
        ] {
            assert_eq!(FamilyId::from(s.to_string()), id, "{s}");
            assert_eq!(id.to_string(), s);
        }
        assert_eq!(FamilyId::system("Yu Mincho", Some("")), FamilyId::System { family: "Yu Mincho".into(), style: None });
        assert_eq!(
            FamilyId::system("Yu Mincho", Some("Demibold")).system_family(),
            Some(("Yu Mincho", Some("Demibold")))
        );
        assert_eq!(FamilyId::Bundled("noto-serif-jp".into()).system_family(), None);
    }

    #[test]
    fn defaults_per_mode() {
        assert_eq!(FamilyId::default_for(WritingMode::Vertical).to_string(), "noto-serif-jp");
        assert_eq!(FamilyId::default_for(WritingMode::Horizontal).to_string(), "noto-serif-jp");
    }
}
