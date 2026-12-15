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

/// `template` with each placeholder of `vars`, such as `{n}`, replaced by its
/// value. Values are not read for placeholders, and any other `{` is kept.
pub(crate) fn fill(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let (value, len) = match vars.iter().find(|(k, _)| rest.starts_with(*k)) {
            Some((k, v)) => (*v, k.len()),
            None => ("{", 1),
        };
        out.push_str(value);
        rest = &rest[len..];
    }
    out.push_str(rest);
    out
}

pub fn new_ulid() -> String {
    ulid::Ulid::new().to_string()
}

/// The creation time encoded in a ULID, as Unix milliseconds.
pub fn ulid_millis(id: &str) -> Option<u64> {
    ulid::Ulid::from_string(id).ok().map(|u| u.timestamp_ms())
}

pub fn is_ulid(s: &str) -> bool {
    ulid::Ulid::from_string(s).is_ok()
}

/// A folder name for a project title: characters illegal in file names
/// replaced.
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
    fn stored_names() {
        use crate::project::WritingMode;
        assert_eq!(name_of(&WritingMode::Horizontal), "horizontal");
        assert_eq!(from_name::<WritingMode>("vertical"), Some(WritingMode::Vertical));
        assert_eq!(from_name::<WritingMode>("diagonal"), None);
    }
}
