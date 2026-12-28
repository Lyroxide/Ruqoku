//! The translation catalogue. One YAML file holds every key with all
//! languages side by side.
//!
//! Nothing here holds a current language: whoever shows text says which
//! language it is in. The interface takes it from the application settings,
//! and a project names what it creates in the language it is given.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::timestamp::Timestamp;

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

    /// Looks up `key`, falling back to English, then to the key itself.
    pub fn t(self, key: &str) -> String {
        match catalogue().get(key) {
            Some(m) => m.get(self.code()).or_else(|| m.get("en")).cloned().unwrap_or_else(|| key.to_string()),
            None => key.to_string(),
        }
    }

    /// Looks up `key` and substitutes `{name}` placeholders. When `{n}` is
    /// 1 and the catalogue has `key.one`, that singular is used instead.
    pub fn t_args(self, key: &str, args: &[(&str, &str)]) -> String {
        let one = format!("{key}.one");
        let singular = args.iter().any(|&(k, v)| k == "n" && v == "1") && catalogue().contains_key(&one);
        crate::util::fill(&self.t(if singular { &one } else { key }), args)
    }

    /// "48,220字" / "48,220 chars".
    pub fn format_chars(self, n: usize) -> String {
        self.t_args("unit.chars", &[("n", &format_int(n))])
    }

    pub fn format_date(self, year: i32, month: u8, day: u8) -> String {
        match self {
            Lang::Ja => format!("{year}年{month}月{day}日"),
            Lang::En => format!("{} {day}, {year}", month_name(month)),
        }
    }

    /// "November 2026" / "2026年11月".
    pub fn format_year_month(self, year: i32, month: u8) -> String {
        match self {
            Lang::Ja => format!("{year}年{month}月"),
            Lang::En => format!("{} {year}", month_name(month)),
        }
    }

    /// "Nov" / "11月", for a chart's axis.
    pub fn format_month_short(self, month: u8) -> String {
        match self {
            Lang::Ja => format!("{month}月"),
            Lang::En => month_name(month)[..3].to_string(),
        }
    }

    /// A moment as a local date and time.
    pub fn format_timestamp(self, t: Timestamp) -> String {
        let t = t.to_local();
        format!("{} {:02}:{:02}", self.format_date(t.year(), t.month() as u8, t.day()), t.hour(), t.minute())
    }

    /// The same for a narrow place: without the year while it is this one.
    pub fn format_timestamp_short(self, t: Timestamp) -> String {
        self.moment(t.to_local(), Timestamp::now().to_local().year())
    }

    fn moment(self, t: time::OffsetDateTime, this_year: i32) -> String {
        let (year, month, day) = (t.year(), t.month() as u8, t.day());
        let date = match self {
            Lang::Ja if year == this_year => format!("{month}月{day}日"),
            Lang::Ja => self.format_date(year, month, day),
            Lang::En if year == this_year => format!("{} {day},", self.format_month_short(month)),
            Lang::En => format!("{} {day}, {year}", self.format_month_short(month)),
        };
        format!("{date} {:02}:{:02}", t.hour(), t.minute())
    }
}

fn month_name(month: u8) -> String {
    time::Month::try_from(month.clamp(1, 12)).unwrap().to_string()
}

type Catalogue = BTreeMap<String, BTreeMap<String, String>>;

fn catalogue() -> &'static Catalogue {
    static C: OnceLock<Catalogue> = OnceLock::new();
    C.get_or_init(|| serde_norway::from_str(CATALOGUE).expect("translation catalogue is valid YAML"))
}

/// Prefer Japanese anywhere in the system's list of UI languages.
pub fn system_lang() -> Lang {
    preferred_lang(sys_locale::get_locales())
}

fn preferred_lang(locales: impl IntoIterator<Item = impl AsRef<str>>) -> Lang {
    for locale in locales {
        let tag = locale.as_ref();
        let language = tag.split_once('-').map_or(tag, |(language, _)| language);
        if language.eq_ignore_ascii_case("ja") {
            return Lang::Ja;
        }
    }
    Lang::En
}

pub fn keys() -> impl Iterator<Item = &'static String> {
    catalogue().keys()
}

/// Quote a note's passage, including an anchor on an empty line.
pub fn quoted(text: &str, lang: Lang) -> String {
    if text.is_empty() {
        return lang.t("inspector.comment_empty_line");
    }
    match lang {
        Lang::Ja => format!("「{text}」"),
        Lang::En => format!("“{text}”"),
    }
}

/// Formats an integer with thousands separators.
pub fn format_int(n: usize) -> String {
    format_total(n as u128)
}

pub fn format_total(n: u128) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    push_grouped(&mut out, &digits);
    out
}

pub(crate) fn push_grouped(out: &mut String, digits: &str) {
    for (i, c) in digits.bytes().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c as char);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn totals_keep_all_their_digits() {
        assert_eq!(format_total(3 * 7_777_777_777_777_777_777), "23,333,333,333,333,333,331");
    }

    #[test]
    fn placeholders_in_a_title_are_literal() {
        let args = [("title", "Part {n}"), ("n", "2")];
        assert_eq!(Lang::En.t_args("import.numbered_title", &args), "Part {n} 2");
        assert_eq!(Lang::Ja.t_args("import.numbered_title", &args), "Part {n}（2）");
    }

    #[test]
    fn a_count_of_one_takes_the_singular() {
        assert_eq!(Lang::En.t_args("status.warnings", &[("n", "1")]), "1 warning");
        assert_eq!(Lang::En.t_args("status.warnings", &[("n", "12")]), "12 warnings");
        let items = Lang::En.t_args("tree.n_items", &[("n", "1")]);
        assert_eq!(Lang::En.t_args("search.summary", &[("n", "3"), ("items", &items)]), "3 results in 1 item");
        assert_eq!(Lang::Ja.t_args("status.warnings", &[("n", "1")]), "警告 1件");
        assert_eq!(Lang::En.format_chars(1), "1 char");
        for key in keys().filter_map(|k| k.strip_suffix(".one")) {
            assert!(catalogue().contains_key(key), "{key}.one has no plural");
        }
    }

    #[test]
    fn japanese_wins_anywhere_in_the_preferred_languages() {
        assert_eq!(preferred_lang(["en-US", "JA-JP"]), Lang::Ja);
        assert_eq!(preferred_lang(["ja"]), Lang::Ja);
        assert_eq!(preferred_lang(["fr", "jam", "en-JP"]), Lang::En);
        assert_eq!(preferred_lang(std::iter::empty::<&str>()), Lang::En);
    }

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

    #[test]
    fn japanese_names_the_app_in_japanese() {
        let latin: Vec<&String> = catalogue()
            .iter()
            .filter(|(k, m)| *k != "app.name_full" && m["ja"].contains("Ruqoku"))
            .map(|(k, _)| k)
            .collect();
        assert!(latin.is_empty(), "Japanese says 鏤刻: {latin:?}");
    }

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
        assert_eq!(Lang::Ja.format_chars(48220), "48,220字");
        assert_eq!(Lang::En.format_chars(48220), "48,220 chars");
        assert_eq!(Lang::En.t("no.such.key"), "no.such.key");
        assert_eq!(Lang::Ja.format_date(2026, 11, 13), "2026年11月13日");
        assert_eq!(Lang::En.format_date(2026, 11, 13), "November 13, 2026");
    }

    #[test]
    fn a_short_time_names_the_year_only_when_it_is_another_one() {
        let t = Timestamp::parse("2026-12-02T09:05:00Z").unwrap().datetime();
        assert_eq!(Lang::Ja.moment(t, 2026), "12月2日 09:05");
        assert_eq!(Lang::Ja.moment(t, 2027), "2026年12月2日 09:05");
        assert_eq!(Lang::En.moment(t, 2026), "Dec 2, 09:05");
        assert_eq!(Lang::En.moment(t, 2027), "Dec 2, 2026 09:05");
    }
}
