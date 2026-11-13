//! Small shared helpers: time stamps and identifiers.

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// The current UTC time as RFC 3339 with second precision (`2026-11-11T09:00:00Z`).
pub fn now_rfc3339() -> String {
    let now = OffsetDateTime::now_utc().replace_nanosecond(0).unwrap();
    now.format(&Rfc3339).unwrap_or_default()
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
        assert!(now_rfc3339().ends_with('Z'));
    }
}
