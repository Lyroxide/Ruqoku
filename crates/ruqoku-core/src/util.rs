use serde::Serialize;
use serde::de::DeserializeOwned;

pub(crate) fn set_opt(table: &mut toml_edit::Table, key: &str, value: Option<toml_edit::Item>) {
    if let Some(value) = value {
        table[key] = value;
    } else {
        table.remove(key);
    }
}

/// `base`, or the first of "`base` 2", "`base` 3", ... that is not taken.
pub fn fresh(base: &str, taken: impl Fn(&str) -> bool) -> String {
    (1..)
        .map(|n| if n == 1 { base.to_string() } else { format!("{base} {n}") })
        .find(|name| !taken(name))
        .expect("a free name")
}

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
        rest = &rest[i + 1..];
        if let Some((key, value)) =
            vars.iter().find(|(key, _)| rest.strip_prefix(*key).is_some_and(|s| s.starts_with('}')))
        {
            out.push_str(value);
            rest = &rest[key.len() + 1..];
        } else {
            out.push('{');
        }
    }
    out.push_str(rest);
    out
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
    // Windows reserves device names even with a file extension.
    let stem = s.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    if s.is_empty() || RESERVED.contains(&stem.as_str()) {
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
        assert_eq!(sanitize_folder_name("Aux.txt"), "_Aux.txt");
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
