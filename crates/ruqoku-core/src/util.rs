//! Small shared helpers: identifiers and the names of stored enums.

use serde::Serialize;
use serde::de::DeserializeOwned;

/// The name a unit variant is stored under. Enums kept in files derive
/// serde, which is then the one place their names are spelled; this reads
/// it for files written by hand (`toml_edit`).
///
/// # Panics
/// If `v` does not serialise as a string (a variant with data).
pub fn name_of<T: Serialize>(v: &T) -> String {
    match serde_json::to_value(v) {
        Ok(serde_json::Value::String(s)) => s,
        other => panic!("not a unit variant: {other:?}"),
    }
}

/// The unit variant stored under `name` ([`name_of`]).
pub fn from_name<T: DeserializeOwned>(name: &str) -> Option<T> {
    T::deserialize(serde::de::value::StrDeserializer::<serde::de::value::Error>::new(name)).ok()
}

/// A new ULID (PF-4).
pub fn new_ulid() -> String {
    ulid::Ulid::new().to_string()
}

/// The creation time encoded in a ULID, as Unix milliseconds.
pub fn ulid_millis(id: &str) -> Option<u64> {
    ulid::Ulid::from_string(id).ok().map(|u| u.timestamp_ms())
}

pub fn is_ulid(s: &str) -> bool {
    s.len() == 26 && ulid::Ulid::from_string(s).is_ok()
}

/// A folder name for a project title: characters illegal in file names
/// replaced (SH-15).
pub fn sanitize_folder_name(title: &str) -> String {
    let mut s: String =
        title
            .chars()
            .map(|c| {
                if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                    '_'
                } else {
                    c
                }
            })
            .collect();
    s = s.trim().trim_end_matches(['.', ' ']).to_string();
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1",
        "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if s.is_empty() || RESERVED.contains(&s.to_ascii_uppercase().as_str()) {
        s.insert(0, '_');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_names() {
        assert_eq!(sanitize_folder_name("鏤刻の街"), "鏤刻の街");
        assert_eq!(sanitize_folder_name("a/b:c?"), "a_b_c_");
        assert_eq!(sanitize_folder_name("con"), "_con");
        assert_eq!(sanitize_folder_name("  "), "_");
    }

    #[test]
    fn ulids() {
        let a = new_ulid();
        assert!(is_ulid(&a));
        assert!(ulid_millis(&a).is_some());
    }

    #[test]
    fn stored_names() {
        use crate::project::WritingMode;
        assert_eq!(name_of(&WritingMode::Horizontal), "horizontal");
        assert_eq!(from_name::<WritingMode>("vertical"), Some(WritingMode::Vertical));
        assert_eq!(from_name::<WritingMode>("diagonal"), None);
    }
}
