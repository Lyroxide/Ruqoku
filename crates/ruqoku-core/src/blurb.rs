//! The copy on a book's obi: what is true of it now, said the way an obi says
//! things. What is printed there is Japanese in every language, as the book is.
//! The line under the button is the interface's, and follows its language.

use std::num::NonZeroUsize;

use crate::doc::Document;
use crate::i18n::{Lang, format_int};
use crate::targets::ProjectTargets;
use crate::text::{grapheme_boundaries, grapheme_count};
use crate::timestamp::Day;

/// The longest last line that is quoted whole, and how much of a longer one is.
const QUOTED: usize = 44;
const KEPT: usize = 42;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Second {
    Words(&'static str),
    /// Characters, the figure set large.
    Chars(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blurb {
    /// The two lines in the bubble.
    pub first: &'static str,
    pub second: Second,
    /// Under the button that opens the book. None when there is nothing to say
    /// that the bubble doesn't.
    pub line: Option<String>,
}

pub fn blurb(chars: usize, targets: &ProjectTargets, today: Day, lang: Lang) -> Blurb {
    let target = targets.manuscript.map(NonZeroUsize::get);
    let (first, second) = match target {
        _ if chars == 0 => ("一行目、", Second::Words("募集中。")),
        Some(t) if chars >= t => ("目標、", Second::Words("達成！")),
        Some(t) => (if chars as f64 / t as f64 > 0.9 { "もう一息！" } else { "あと" }, Second::Chars(t - chars)),
        None => ("ここまで", Second::Chars(chars)),
    };
    let line = match target {
        _ if chars == 0 => Some(lang.t("cover.title_waits")),
        Some(t) if chars >= t => Some(lang.t("cover.finished")),
        _ => pace(chars, targets, today, lang),
    };
    Blurb { first, second, line }
}

/// The days left, and what each has to bring. None without a target and a
/// deadline, or when there is no day left to write on.
fn pace(chars: usize, targets: &ProjectTargets, today: Day, lang: Lang) -> Option<String> {
    let daily = targets.daily_needed(chars, today)?;
    let deadline = targets.deadline?;
    if deadline == today {
        return Some(lang.t("cover.due_today"));
    }
    let days = targets.remaining_writing_days(today)?;
    let every_day = i64::from(deadline.to_julian_day()) - i64::from(today.to_julian_day()) + 1;
    let left = if days as i64 == every_day { "cover.days_left" } else { "cover.writing_days_left" };
    let left = lang.t_args(left, &[("n", &format_int(days))]);
    Some(format!("{left}\n{}", lang.t_args("cover.pace", &[("n", &format_int(daily))])))
}

/// What the price on the label is plus: a finished book has its afterword.
pub fn extra(chars: usize, targets: &ProjectTargets) -> &'static str {
    if targets.manuscript.is_some_and(|t| chars >= t.get()) { "あとがき" } else { "続き" }
}

/// The last line of a scene as it stands between 「 and 」, shortened from its
/// start. A line of speech gives up its own brackets for those; brackets left
/// inside become 『』.
pub fn last_line(doc: &Document) -> String {
    let Some(line) = doc.paragraphs().iter().rev().map(|p| p.text.trim()).find(|t| !t.is_empty()) else {
        return String::new();
    };
    let line = match line.strip_prefix('「').and_then(|l| l.strip_suffix('」')) {
        Some(speech) => speech.to_owned(),
        None => line.replace('「', "『").replace('」', "』"),
    };
    if grapheme_count(&line) <= QUOTED { line } else { shortened(&line, KEPT) }
}

/// The end of a line, `keep` characters of it, after an ellipsis; a line no
/// longer than that as it is.
pub fn shortened(line: &str, keep: usize) -> String {
    let bounds = grapheme_boundaries(line);
    match (bounds.len() - 1).checked_sub(keep) {
        None | Some(0) => line.to_owned(),
        Some(cut) => format!("…{}", &line[bounds[cut]..]),
    }
}

/// A title in its two columns: one that ends in a subtitle, as 本題　〜副題〜,
/// has that in a smaller column of its own.
pub fn title_parts(title: &str) -> (&str, Option<&str>) {
    let mark = |c: char| matches!(c, '〜' | '～' | '~' | '―' | '—' | '–');
    let start = title
        .char_indices()
        .enumerate()
        .find(|&(n, (at, c))| n >= 4 && mark(c) && at + c.len_utf8() < title.len())
        .map(|(_, (at, _))| at);
    match start {
        Some(at) => (title[..at].trim_end(), Some(&title[at..])),
        None => (title, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation::read_document;
    use crate::targets::WeekdaySet;
    use crate::timestamp::parse_day;

    fn day(s: &str) -> Day {
        parse_day(s).unwrap()
    }

    fn targets(chars: usize, deadline: Option<&str>) -> ProjectTargets {
        ProjectTargets { manuscript: NonZeroUsize::new(chars), deadline: deadline.map(day), ..Default::default() }
    }

    fn say(chars: usize, t: &ProjectTargets) -> (&'static str, Second, Option<String>) {
        let b = blurb(chars, t, day("2026-12-22"), Lang::Ja);
        (b.first, b.second, b.line)
    }

    #[test]
    fn an_obi_says_what_is_true_of_the_book() {
        let line = |s: &str| Some(s.to_owned());
        let none = targets(0, None);
        assert_eq!(
            say(0, &targets(3000, Some("2026-12-31"))),
            ("一行目、", Second::Words("募集中。"), line("題名はあとからでも大丈夫です。"))
        );
        assert_eq!(say(1783, &none), ("ここまで", Second::Chars(1783), None));
        assert_eq!(say(1783, &targets(60_000, None)), ("あと", Second::Chars(58_217), None));
        assert_eq!(
            say(1783, &targets(60_000, Some("2027-03-31"))),
            ("あと", Second::Chars(58_217), line("締切まで100日。\n一日583字で間に合います。"))
        );
        assert_eq!(say(2701, &targets(3000, None)).0, "もう一息！");
        assert_eq!(say(2700, &targets(3000, None)).0, "あと");
        for written in [3000, 4000] {
            assert_eq!(
                say(written, &targets(3000, Some("2026-01-01"))),
                ("目標、", Second::Words("達成！"), line("最後まで書いた人だけが、直せます。"))
            );
        }
        assert_eq!(say(10, &targets(3000, Some("2026-12-21"))).2, None, "a deadline gone by is not brought up");
        assert_eq!(say(10, &targets(3000, Some("2026-12-22"))).2, line("締切は今日です。"));
        // 2026-12-22 is a Tuesday, so a week from it holds one Saturday.
        let mut saturdays = targets(3000, Some("2026-12-28"));
        saturdays.writing_days = WeekdaySet::from_toml_names(["sat"]);
        assert_eq!(say(1000, &saturdays).2, line("締切まで執筆日はあと1日。\n一日2,000字で間に合います。"));
        saturdays.writing_days = WeekdaySet::EMPTY;
        assert_eq!(say(1000, &saturdays).2, None);
        let english = blurb(1783, &targets(60_000, Some("2027-03-31")), day("2026-12-22"), Lang::En);
        assert_eq!((english.first, english.line), ("あと", line("100 days left.\n583 characters a day will do.")));
        assert_eq!((extra(2999, &targets(3000, None)), extra(3000, &targets(3000, None))), ("続き", "あとがき"));
        assert_eq!(extra(3000, &none), "続き");
    }

    #[test]
    fn the_last_line_is_quoted_within_brackets_of_its_own() {
        let last = |s: &str| last_line(&read_document(s));
        assert_eq!(last(""), "");
        assert_eq!(last("　朝。\n　霧が出た。\n\n　\n"), "霧が出た。");
        assert_eq!(last("「もう行くよ」"), "もう行くよ");
        assert_eq!(last("「もう」と彼は言った。"), "『もう』と彼は言った。");
        assert_eq!(last("｜霧《きり》が出た。"), "霧が出た。", "a reading isn't part of the line");
        let whole = "霧".repeat(44);
        assert_eq!(last(&whole), whole);
        let cut = last(&format!("朝{}か\u{3099}", "霧".repeat(50)));
        assert_eq!((cut.chars().count(), cut.starts_with("…霧"), cut.ends_with("か\u{3099}")), (44, true, true));
        assert_eq!((shortened("霧が出た。", 3), shortened("霧が出た。", 5)), ("…出た。".into(), "霧が出た。".into()));
    }

    #[test]
    fn a_subtitle_stands_in_a_column_of_its_own() {
        assert_eq!(title_parts("鷺坂の白地図"), ("鷺坂の白地図", None));
        assert_eq!(title_parts("鷺坂の白地図　〜ある測量士の手記〜"), ("鷺坂の白地図", Some("〜ある測量士の手記〜")));
        assert_eq!(title_parts("雨宿り―図書室―"), ("雨宿り―図書室―", None), "too short a title to leave alone");
        assert_eq!(title_parts("灯台守の手紙〜"), ("灯台守の手紙〜", None), "a mark at the end begins nothing");
        assert_eq!(title_parts(""), ("", None));
    }
}
