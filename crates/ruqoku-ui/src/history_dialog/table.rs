//! The table of days, the newest first.

use std::ops::Range;

use gpui_kit::{
    Context, Div, Hsla, InteractiveElement, IntoElement, ParentElement, Role, Stateful, StatefulInteractiveElement,
    Styled, div, prelude::*, px, relative, uniform_list,
};

use ruqoku_core::i18n;
use ruqoku_editor::Translate;

use super::HistoryDialog;
use super::words::{gained, row_date};
use crate::scale::TypeScale;
use crate::theme::{Chrome, chrome};
use crate::widgets;

const ROW: f32 = 34.0;

/// How high the table is where the window has the room, and what it keeps
/// where it hasn't.
const TALL: f32 = 262.0;
const SHORT: f32 = 160.0;

/// The table's columns and the share of its width each takes.
const COLUMNS: [(&str, f32); 7] = [
    ("history.col_date", 160.0),
    ("root.manuscript", 106.0),
    ("history.col_outside", 102.0),
    ("history.col_added", 87.0),
    ("history.col_deleted", 87.0),
    ("history.col_active", 144.0),
    ("history.col_target", 172.0),
];

/// A row of the table with what each of its columns says, the last of them in
/// an ink of its own.
fn row(cells: [String; COLUMNS.len()], last: Hsla, c: &Chrome) -> Div {
    let whole: f32 = COLUMNS.iter().map(|(_, share)| share).sum();
    let cells = COLUMNS.iter().zip(cells).enumerate().map(|(k, ((_, share), text))| {
        div()
            .flex_none()
            .w(relative(share / whole))
            .px(px(6.0))
            .truncate()
            .when(k > 0, |d| d.text_right())
            .when(k + 1 == COLUMNS.len(), |d| d.text_color(last))
            .child(text)
    });
    div()
        .w_full()
        .h(px(ROW))
        .flex()
        .items_center()
        .line_height(px(20.0))
        .border_b_1()
        .border_color(c.border_faint)
        .children(cells)
}

impl HistoryDialog {
    pub(super) fn table(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let c = chrome(cx);
        let whole = 1.0 + ROW * (self.days.len() + 1) as f32;
        let list = uniform_list(
            "history-days",
            self.days.len(),
            cx.processor(|this, range: Range<usize>, _, cx| this.day_rows(range, cx)),
        );
        div()
            .id("history-table")
            .debug_selector(|| "history-table".into())
            .role(Role::Table)
            .aria_label(lang.t("cmd.open_writing_history"))
            .mt(px(14.0))
            .h(px(whole.min(TALL)))
            .min_h(px(whole.min(SHORT)))
            .flex_shrink_1()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(c.border)
            .child(row(COLUMNS.map(|(key, _)| lang.t(key)), c.muted, &c).flex_none().ui_small().text_color(c.muted))
            .child(list.track_scroll(&self.rows).flex_1().min_h_0())
    }

    fn day_rows(&self, range: Range<usize>, cx: &Context<Self>) -> Vec<Stateful<Div>> {
        let lang = cx.lang();
        let c = chrome(cx);
        let signed = |n: i64| gained(n, widgets::format_signed_int(n));
        let mut out = Vec::with_capacity(range.len());
        for i in range {
            let Some(&(day, t)) = self.days.get(i) else { break };
            let met = t.target_met(self.basis) == Some(true);
            let target = match t.target.filter(|&n| n > 0) {
                Some(n) if met => lang.t_args("history.target_met", &[("n", &i18n::format_int(n))]),
                Some(n) => lang.t_args("history.target_missed", &[("n", &i18n::format_int(n))]),
                None => lang.t("history.no_target"),
            };
            let cells = [
                row_date(day, self.today, lang),
                signed(t.manuscript_net.primary(self.basis)),
                signed(t.other_net.primary(self.basis)),
                i18n::format_int(t.added.primary(self.basis)),
                i18n::format_int(t.deleted.primary(self.basis)),
                widgets::format_active_time(t.active_secs, lang),
                target,
            ];
            let name = COLUMNS.iter().zip(&cells).map(|((key, _), text)| format!("{} {text}", lang.t(key)));
            let name = name.collect::<Vec<_>>().join(&lang.t("common.list_sep"));
            let last = if met { c.fg } else { c.muted };
            out.push(row(cells, last, &c).ui_body().id(("history-row", i)).role(Role::Row).aria_label(name));
        }
        out
    }
}
