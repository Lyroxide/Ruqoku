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
/// (`noto-serif-jp`), or `imported:` or `system:` followed by a family name.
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
    /// A family installed on the computer, by its family name (FN-13).
    System(String),
}

const IMPORTED: &str = "imported:";
const SYSTEM: &str = "system:";

impl FamilyId {
    /// The bundled default for a writing mode (§5.13), and the fallback when
    /// the chosen family is missing (FN-16).
    pub fn default_for(mode: WritingMode) -> FamilyId {
        FamilyId::Bundled(
            match mode {
                WritingMode::Vertical => "noto-serif-jp",
                WritingMode::Horizontal => "noto-sans-jp",
            }
            .into(),
        )
    }

    /// The bundled id, or the family name.
    pub fn name(&self) -> &str {
        match self {
            FamilyId::Bundled(s) | FamilyId::Imported(s) | FamilyId::System(s) => s,
        }
    }
}

impl fmt::Display for FamilyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FamilyId::Bundled(id) => f.write_str(id),
            FamilyId::Imported(name) => write!(f, "{IMPORTED}{name}"),
            FamilyId::System(name) => write!(f, "{SYSTEM}{name}"),
        }
    }
}

impl From<String> for FamilyId {
    fn from(s: String) -> Self {
        if let Some(name) = s.strip_prefix(IMPORTED) {
            FamilyId::Imported(name.into())
        } else if let Some(name) = s.strip_prefix(SYSTEM) {
            FamilyId::System(name.into())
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
            ("system:ヒラギノ明朝 ProN", FamilyId::System("ヒラギノ明朝 ProN".into())),
            // Only the first colon separates.
            ("system:A: B", FamilyId::System("A: B".into())),
            // Unknown prefixes are kept as they are.
            ("download:X", FamilyId::Bundled("download:X".into())),
            ("", FamilyId::Bundled(String::new())),
        ] {
            assert_eq!(FamilyId::from(s.to_string()), id, "{s}");
            assert_eq!(id.to_string(), s);
        }
        assert_eq!(FamilyId::System("A: B".into()).name(), "A: B");
    }

    #[test]
    fn defaults_per_mode() {
        assert_eq!(FamilyId::default_for(WritingMode::Vertical).to_string(), "noto-serif-jp");
        assert_eq!(FamilyId::default_for(WritingMode::Horizontal).to_string(), "noto-sans-jp");
    }
}
