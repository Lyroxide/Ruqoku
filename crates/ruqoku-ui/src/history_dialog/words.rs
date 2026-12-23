//! What a bar, a square or a row says about its days.

use gpui_kit::accesskit::Node;
use gpui_kit::{
    A11ySubtreeBuilder, Anchor, InteractiveElement, IntoElement, ParentElement, Role, Styled, anchored, deferred, div,
    point, prelude::*, px,
};

use ruqoku_core::i18n::Lang;
use ruqoku_core::targets::Weekday;
use ruqoku_core::timestamp::Day;
use ruqoku_core::writing_history::{Bucket, Period};

use crate::scale::TypeScale;
use crate::theme::Chrome;
use crate::widgets;

/// What was written on a day, or in a week or month: beside it while it is
/// pointed at, and as its name for assistive technology.
pub(super) struct Words {
    when: String,
    much: String,
    more: Vec<String>,
    met: bool,
}

impl Words {
    pub(super) fn of(bucket: &Bucket, period: Period, today: Day, lang: Lang) -> Words {
        let start = bucket.start;
        let month = u8::from(start.month());
        let when = match period {
            Period::Day => {
                let (weekday, date) = (weekday(start, lang), date(start, today, lang));
                lang.t_args("history.day_name", &[("weekday", &weekday), ("date", &date)])
            }
            Period::Week => lang.t_args("history.week_of", &[("date", &date(start, today, lang))]),
            Period::Month if start.year() == today.year() => lang.format_month_short(month),
            Period::Month => lang.format_year_month(start.year(), month),
        };
        if bucket.days == 0 {
            return Words { when, much: lang.t("history.none"), more: Vec::new(), met: false };
        }
        let net = bucket.manuscript_net;
        let of = match period {
            Period::Day => bucket.target.map(|n| lang.t_args("history.target_of", &[("n", &lang.format_chars(n))])),
            _ => Some(lang.t_args("history.days", &[("n", &bucket.days.to_string())])),
        };
        Words {
            when,
            much: gained(net, widgets::format_signed_chars(lang, net)),
            more: of.into_iter().chain([widgets::format_active_time(bucket.active_secs, lang)]).collect(),
            met: bucket.met_all(),
        }
    }

    pub(super) fn name(&self, lang: Lang) -> String {
        let met = self.met.then(|| lang.t("history.met"));
        let parts = [&self.when, &self.much].into_iter().chain(&self.more).chain(&met);
        parts.map(String::as_str).collect::<Vec<_>>().join(&lang.t("common.list_sep"))
    }

    /// The words over the place it is drawn in, in reverse on the light paper
    /// so they stand out from the dialog.
    pub(super) fn tip(self, c: &Chrome) -> impl IntoElement + use<> {
        let (ground, ink) = if c.dark { (c.bg, c.fg) } else { (c.fg, c.bg) };
        let edge = if c.eink { c.fg } else { c.border };
        let panel = div()
            .debug_selector(|| "history-tip".into())
            .px(px(10.0))
            .py(px(6.0))
            .rounded(px(if c.eink { 2.0 } else { 6.0 }))
            .bg(ground)
            .text_color(ink)
            .when(c.dark, |d| d.border_1().border_color(edge))
            .when(!c.eink, |d| d.shadow_md())
            .flex()
            .flex_col()
            .whitespace_nowrap()
            .ui_count()
            .line_height(px(20.0))
            .child(self.when)
            .child(div().ui_body().child(self.much))
            .when(!self.more.is_empty(), |d| {
                d.child(div().flex().gap(px(13.0)).opacity(0.8).children(self.more))
            });
        let over = anchored().anchor(Anchor::BottomCenter).offset(point(px(0.0), px(-6.0)));
        deferred(over.snap_to_window_with_margin(px(8.0)).child(panel)).with_priority(200)
    }
}

/// Adds a bar or a square, which is only drawn, to what assistive technology
/// can go through.
pub(super) fn push_option(b: &mut A11ySubtreeBuilder, key: usize, name: String) {
    let id = b.synthetic_node_id(key);
    let mut node = Node::new(Role::ListBoxOption);
    node.set_label(name);
    b.push_child(id, node);
}

fn weekday(day: Day, lang: Lang) -> String {
    lang.t(Weekday::from_time(day.weekday()).key())
}

/// A day, with its year only when that isn't the current one.
fn date(day: Day, today: Day, lang: Lang) -> String {
    let month = lang.format_month_short(u8::from(day.month()));
    let date = lang.t_args("history.month_day", &[("month", &month), ("day", &day.day().to_string())]);
    if day.year() == today.year() {
        return date;
    }
    lang.t_args("history.with_year", &[("date", &date), ("year", &day.year().to_string())])
}

/// A day as the table lists it.
pub(super) fn row_date(day: Day, today: Day, lang: Lang) -> String {
    lang.t_args("history.day_row", &[("date", &date(day, today, lang)), ("weekday", &weekday(day, lang))])
}

/// `text`, which says how much `n` is, with a plus sign when that is a gain.
/// A loss has its sign already.
pub(super) fn gained(n: i64, text: String) -> String {
    if n > 0 { format!("+{text}") } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruqoku_core::count::CountBasis;
    use ruqoku_core::timestamp::parse_day;
    use ruqoku_core::writing_history::WritingHistory;

    fn day(s: &str) -> Day {
        parse_day(s).unwrap()
    }

    fn bucket(start: &str, net: i64, days: usize, target: Option<usize>) -> Bucket {
        let day = day(start);
        let met = usize::from(target.is_some_and(|t| net >= t as i64));
        Bucket {
            manuscript_net: net,
            active_secs: if days > 0 { 143 * 60 } else { 0 },
            days,
            targeted: usize::from(target.is_some()),
            met,
            target,
            ..WritingHistory::default().bucket(day, day, CountBasis::All)
        }
    }

    fn says(b: Bucket, period: Period, lang: Lang) -> String {
        Words::of(&b, period, day("2027-12-31"), lang).name(lang)
    }

    #[test]
    fn a_day_says_how_much_was_written_and_what_its_target_was() {
        let met = bucket("2027-12-24", 1634, 1, Some(1500));
        assert_eq!(says(met, Period::Day, Lang::Ja), "12月24日（金）、+1,634字、目標 1,500字、2時間23分、目標達成");
        assert_eq!(
            says(met, Period::Day, Lang::En),
            "Fri, Dec 24, +1,634 chars, Target 1,500 chars, 2h 23m, Target met"
        );
        let cut = bucket("2026-12-24", -340, 1, None);
        assert_eq!(says(cut, Period::Day, Lang::Ja), "2026年12月24日（木）、−340字、2時間23分");
        let empty = bucket("2027-12-25", 0, 0, None);
        assert_eq!(says(empty, Period::Day, Lang::Ja), "12月25日（土）、記録なし");
        assert_eq!(gained(0, "0".into()), "0");
    }

    #[test]
    fn a_week_or_a_month_says_how_many_days_it_has() {
        let some = |start| bucket(start, 7000, 7, Some(800));
        assert_eq!(says(some("2027-10-18"), Period::Week, Lang::Ja), "10月18日の週、+7,000字、7日、2時間23分、目標達成");
        assert_eq!(says(some("2027-10-01"), Period::Month, Lang::Ja), "10月、+7,000字、7日、2時間23分、目標達成");
        assert_eq!(says(some("2026-10-01"), Period::Month, Lang::Ja), "2026年10月、+7,000字、7日、2時間23分、目標達成");
        let one = Bucket { days: 1, ..some("2026-10-19") };
        assert!(says(one, Period::Week, Lang::En).starts_with("Week of Oct 19, 2026, +7,000 chars, 1 day, "));
    }

    #[test]
    fn the_table_names_the_year_only_where_it_is_another() {
        let today = day("2027-12-31");
        assert_eq!(row_date(day("2027-12-31"), today, Lang::Ja), "12月31日 金");
        assert_eq!(row_date(day("2026-12-31"), today, Lang::Ja), "2026年12月31日 木");
        assert_eq!(row_date(day("2027-12-31"), today, Lang::En), "Fri, Dec 31");
    }
}
