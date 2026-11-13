//! The translation catalogue (§17). One YAML file holds every key with all
//! languages side by side (IN-6); further languages need no code change (IN-8).

use std::collections::BTreeMap;
use std::sync::{OnceLock, RwLock};

const CATALOGUE: &str = include_str!("../../../assets/locales/ruqoku.yaml");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum Lang {
    #[default]
    #[serde(rename = "en")]
    En,
    #[serde(rename = "ja")]
    Ja,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ja => "ja",
        }
    }
    pub const ALL: [Lang; 2] = [Lang::En, Lang::Ja];
    /// The native name, shown in the language switch.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Ja => "日本語",
        }
    }
}

type Catalogue = BTreeMap<String, BTreeMap<String, String>>;

fn catalogue() -> &'static Catalogue {
    static C: OnceLock<Catalogue> = OnceLock::new();
    C.get_or_init(|| serde_norway::from_str(CATALOGUE).expect("translation catalogue is valid YAML"))
}

static CURRENT: RwLock<Lang> = RwLock::new(Lang::En);

pub fn set_lang(l: Lang) {
    *CURRENT.write().unwrap() = l;
}

pub fn lang() -> Lang {
    *CURRENT.read().unwrap()
}

/// The initial language: Japanese when the system prefers it (IN-2).
pub fn system_lang() -> Lang {
    for var in ["LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"] {
        if let Ok(v) = std::env::var(var) {
            if v.is_empty() {
                continue;
            }
            return if v.to_ascii_lowercase().starts_with("ja") { Lang::Ja } else { Lang::En };
        }
    }
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    if let Some(l) = sys_locale() {
        if l.to_ascii_lowercase().starts_with("ja") {
            return Lang::Ja;
        }
    }
    Lang::En
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code, reason = "GetUserDefaultLocaleName has no safe wrapper")]
fn sys_locale() -> Option<String> {
    use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
    let mut buf = [0u16; 85];
    // SAFETY: `buf` is writable for `buf.len()` UTF-16 units, the length passed in.
    let n = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    (n > 1).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
}

#[cfg(target_os = "macos")]
fn sys_locale() -> Option<String> {
    let out = std::process::Command::new("defaults").args(["read", "-g", "AppleLanguages"]).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    s.split(['"', ',', '(', ')', '\n', ' '])
        .find(|t| t.len() >= 2 && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        .map(str::to_string)
}

/// Looks up `key` in `lang`, falling back to English, then to the key itself.
pub fn tr_in(lang: Lang, key: &str) -> String {
    let c = catalogue();
    match c.get(key) {
        Some(m) => m.get(lang.code()).or_else(|| m.get("en")).cloned().unwrap_or_else(|| key.to_string()),
        None => key.to_string(),
    }
}

/// Looks up `key` in the current language.
pub fn t(key: &str) -> String {
    tr_in(lang(), key)
}

/// Looks up `key` and substitutes `{name}` placeholders.
pub fn t_args(key: &str, args: &[(&str, &str)]) -> String {
    let mut s = t(key);
    for (k, v) in args {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

/// All keys, for tests and the command palette.
pub fn keys() -> impl Iterator<Item = &'static String> {
    catalogue().keys()
}

/// Formats an integer with thousands separators (IN-4).
pub fn format_int(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "48,220字" / "48,220 chars" (IN-4).
pub fn format_chars(n: usize) -> String {
    t_args("unit.chars", &[("n", &format_int(n))])
}

/// Formats a date for the interface language (IN-4).
pub fn format_date(year: i32, month: u8, day: u8) -> String {
    match lang() {
        Lang::Ja => format!("{year}年{month}月{day}日"),
        Lang::En => {
            const M: [&str; 12] = [
                "January",
                "February",
                "March",
                "April",
                "May",
                "June",
                "July",
                "August",
                "September",
                "October",
                "November",
                "December",
            ];
            format!("{} {day}, {year}", M[(month as usize).saturating_sub(1).min(11)])
        }
    }
}

/// Formats an RFC 3339 timestamp as a local date and time.
pub fn format_timestamp(rfc3339: &str) -> String {
    use time::format_description::well_known::Rfc3339;
    let Ok(t) = time::OffsetDateTime::parse(rfc3339, &Rfc3339) else { return rfc3339.to_string() };
    let t = time::UtcOffset::current_local_offset().map(|o| t.to_offset(o)).unwrap_or(t);
    format!("{} {:02}:{:02}", format_date(t.year(), t.month() as u8, t.day()), t.hour(), t.minute())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// IN-6: every key has every language.
    #[test]
    fn every_key_has_both_languages() {
        let mut missing = Vec::new();
        for (k, m) in catalogue() {
            for l in Lang::ALL {
                if m.get(l.code()).is_none_or(|s| s.is_empty()) {
                    missing.push(format!("{k} ({})", l.code()));
                }
            }
        }
        assert!(missing.is_empty(), "missing translations: {missing:?}");
    }

    /// A translation names the same placeholders as the others, so that
    /// `t_args` fills in every language alike.
    #[test]
    fn placeholders_agree_between_languages() {
        fn placeholders(s: &str) -> std::collections::BTreeSet<&str> {
            s.split('{').skip(1).filter_map(|p| p.split_once('}').map(|(name, _)| name)).collect()
        }
        let mut differ = Vec::new();
        for (k, m) in catalogue() {
            let en = placeholders(&m["en"]);
            for (lang, s) in m {
                if placeholders(s) != en {
                    differ.push(format!("{k} ({lang}): {:?} against {en:?}", placeholders(s)));
                }
            }
        }
        assert!(differ.is_empty(), "{differ:#?}");
    }

    #[test]
    fn formatting() {
        assert_eq!(format_int(48220), "48,220");
        assert_eq!(format_int(100), "100");
        assert_eq!(format_int(1_000_000), "1,000,000");
        assert_eq!(tr_in(Lang::Ja, "unit.chars").replace("{n}", "48,220"), "48,220字");
        assert_eq!(tr_in(Lang::En, "unit.chars").replace("{n}", "48,220"), "48,220 chars");
    }
}
