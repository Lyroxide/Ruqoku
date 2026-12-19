use std::ops::Range;

use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, HighlightStyle, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StrikethroughStyle, Styled, StyledText, UniformListScrollHandle, Window, div,
    prelude::*, px, uniform_list,
};

use ruqoku_core::i18n;
use ruqoku_core::project::ItemId;
use ruqoku_core::search::{Field, ReplaceLine};
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::context::CHOOSER;

use crate::actions::*;
use crate::scale::TypeScale;
use crate::theme::chrome;
use crate::widgets;

const ROW: f32 = 24.0;

pub struct PreviewItem {
    pub id: ItemId,
    pub title: String,
    pub lines: Vec<PreviewLine>,
    pub checked: bool,
}

impl PreviewItem {
    /// An item whose changes are taken or left together.
    pub fn whole(id: ItemId, title: String, lines: Vec<ReplaceLine>) -> Self {
        let lines = lines
            .into_iter()
            .map(|l| {
                let (excerpt, old) = crate::search::single_row(l.excerpt, l.highlight);
                let with = if l.with.contains('\n') { l.with.replace('\n', "↵") } else { l.with };
                PreviewLine { field: l.field, excerpt, old, with, tick: Tick::Item }
            })
            .collect();
        PreviewItem { id, title, lines, checked: true }
    }

    /// The changes ticked.
    pub fn count(&self) -> usize {
        if !self.checked {
            return 0;
        }
        self.lines.iter().filter(|l| matches!(l.tick, Tick::Item | Tick::Own(true))).count()
    }

    fn changes(&self) -> usize {
        self.lines.iter().filter(|l| !matches!(l.tick, Tick::Listed(_))).count()
    }
}

/// One change in an item, or a place listed that nothing changes.
pub struct PreviewLine {
    pub field: Field,
    pub excerpt: String,
    /// What goes, struck through; empty where nothing does.
    pub old: Range<usize>,
    /// What comes, after `old`.
    pub with: String,
    pub tick: Tick,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tick {
    /// Taken with its item.
    Item,
    /// Ticked on its own.
    Own(bool),
    /// Listed only, with why nothing changes.
    Listed(String),
}

pub enum PreviewEvent {
    Confirm,
    Cancel,
}

#[derive(Clone, Copy)]
enum Row {
    Item(usize),
    Line(usize, usize),
}

pub struct ReplacePreview {
    focus: FocusHandle,
    items: Vec<PreviewItem>,
    rows: Vec<Row>,
    scroll: UniformListScrollHandle,
    wording: Wording,
}

/// The locale keys of the preview's title, its summary of `{n}` changes
/// in `{items}` items, and its button.
#[derive(Clone, Copy)]
pub struct Wording {
    pub title: &'static str,
    pub summary: &'static str,
    pub confirm: &'static str,
}

const REPLACE: Wording = Wording { title: "replace.title", summary: "replace.summary", confirm: "replace.confirm" };

impl EventEmitter<PreviewEvent> for ReplacePreview {}

impl Focusable for ReplacePreview {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ReplacePreview {
    pub fn new(items: Vec<PreviewItem>, cx: &mut Context<Self>) -> Self {
        let mut rows = Vec::new();
        for (i, it) in items.iter().enumerate() {
            rows.push(Row::Item(i));
            rows.extend((0..it.lines.len()).map(|k| Row::Line(i, k)));
        }
        ReplacePreview { focus: cx.focus_handle(), items, rows, scroll: UniformListScrollHandle::new(), wording: REPLACE }
    }

    pub fn worded(mut self, wording: Wording) -> Self {
        self.wording = wording;
        self
    }

    pub fn items(&self) -> &[PreviewItem] {
        &self.items
    }

    pub fn chosen(&self) -> Vec<&PreviewItem> {
        self.items.iter().filter(|it| it.count() > 0).collect()
    }

    /// Ticks an item, with each of its lines ticked on its own.
    pub fn set_checked(&mut self, i: usize, on: bool, cx: &mut Context<Self>) {
        if let Some(it) = self.items.get_mut(i) {
            it.checked = on;
            for l in &mut it.lines {
                if let Tick::Own(t) = &mut l.tick {
                    *t = on;
                }
            }
            cx.notify();
        }
    }

    /// Ticks line `k` of item `i`, where it is ticked on its own.
    pub fn set_line(&mut self, i: usize, k: usize, on: bool, cx: &mut Context<Self>) {
        let Some(it) = self.items.get_mut(i) else { return };
        if let Some(Tick::Own(t)) = it.lines.get_mut(k).map(|l| &mut l.tick) {
            *t = on;
            it.checked = it.lines.iter().any(|l| l.tick == Tick::Own(true));
            cx.notify();
        }
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if !self.chosen().is_empty() {
            cx.emit(PreviewEvent::Confirm);
        }
    }

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let c = chrome(cx);
        let old = HighlightStyle {
            background_color: Some(c.danger.opacity(0.2)),
            strikethrough: Some(StrikethroughStyle { thickness: px(1.0), color: None }),
            ..Default::default()
        };
        let new = HighlightStyle { background_color: Some(c.accent.opacity(0.25)), ..Default::default() };
        let mut out = Vec::with_capacity(range.len());
        for j in range {
            let Some(&row) = self.rows.get(j) else { break };
            let el = match row {
                Row::Item(i) => {
                    let it = &self.items[i];
                    let label = format!("{}（{}）", it.title, i18n::format_int(it.changes()));
                    let partly = it.checked && it.count() < it.changes();
                    div().h(px(ROW)).px_2().flex().items_center().child(
                        Checkbox::new(SharedString::from(format!("replace-item-{i}")))
                            .debug_selector(move || format!("replace-item-{i}").into())
                            .checked(it.checked)
                            .indeterminate(partly)
                            .disabled(it.changes() == 0)
                            .label(label)
                            .on_click(cx.listener(move |this, on: &bool, _, cx| this.set_checked(i, *on, cx))),
                    )
                }
                Row::Line(i, k) => {
                    let it = &self.items[i];
                    let l = &it.lines[k];
                    let (h, w) = (l.old.clone(), &l.with);
                    let text = format!("{}{}{}", &l.excerpt[..h.end], w, &l.excerpt[h.end..]);
                    let added = h.end..h.end + w.len();
                    let taken = match &l.tick {
                        Tick::Item => it.checked,
                        Tick::Own(t) => *t,
                        Tick::Listed(_) => false,
                    };
                    let marks = match l.tick {
                        Tick::Listed(_) => Vec::new(),
                        _ => [(h, old), (added, new)].into_iter().filter(|(r, _)| !r.is_empty()).collect(),
                    };
                    let shown = div()
                        .min_w_0()
                        .truncate()
                        .when(!taken, |d| d.text_color(c.muted))
                        .child(StyledText::new(text.clone()).with_highlights(marks));
                    let row = div().h(px(ROW)).pl(px(32.0)).pr_2().flex().items_center().gap_1().ui_body();
                    let row = match &l.tick {
                        Tick::Listed(why) => {
                            row.child(div().flex_none().ui_small().text_color(c.muted).child(why.clone()))
                        }
                        _ => row.when(l.field != Field::Text, |d| {
                            d.child(div().flex_none().ui_small().text_color(c.muted).child(lang.t(l.field.key())))
                        }),
                    };
                    match l.tick {
                        Tick::Own(t) => row.child(
                            Checkbox::new(SharedString::from(format!("replace-line-{i}-{k}")))
                                .debug_selector(move || format!("replace-line-{i}-{k}").into())
                                .checked(t)
                                .accessibility_label(text)
                                .min_w_0()
                                .child(shown)
                                .on_click(cx.listener(move |this, on: &bool, _, cx| this.set_line(i, k, *on, cx))),
                        ),
                        _ => row.child(shown),
                    }
                }
            };
            out.push(el.into_any_element());
        }
        out
    }
}

impl Render for ReplacePreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let w = self.wording;
        let chosen = self.chosen();
        let (n, items) = (chosen.iter().map(|it| it.count()).sum::<usize>(), chosen.len());
        let summary = lang.t_args(w.summary, &[("n", &i18n::format_int(n)), ("items", &i18n::format_int(items))]);
        let list = uniform_list(
            "replace-rows",
            self.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| this.render_rows(range, cx)),
        )
        .track_scroll(&self.scroll)
        .h(px(360.0))
        .py_1();
        let panel = div()
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ChooserConfirm, _, cx| this.confirm(cx)))
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(PreviewEvent::Cancel)))
            .occlude()
            .w(px(600.0))
            .max_w(gpui_kit::relative(0.9))
            .flex()
            .flex_col()
            .bg(c.bg)
            .border_1()
            .border_color(c.border)
            .rounded(px(8.0))
            .shadow_lg()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(c.border)
                    .flex()
                    .flex_col()
                    .child(div().ui_body().child(lang.t(w.title)))
                    .child(div().ui_small().text_color(c.muted).child(summary)),
            )
            .child(list)
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(c.border)
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        widgets::button("replace-cancel")
                            .small()
                            .label(lang.t("replace.cancel"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Cancel))),
                    )
                    .child(
                        widgets::button("replace-confirm")
                            .debug_selector(|| "replace-confirm".into())
                            .primary()
                            .small()
                            .disabled(n == 0)
                            .label(lang.t(w.confirm))
                            .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
                    ),
            );
        widgets::modal(
            "replace-backdrop",
            widgets::MODAL_TOP,
            false,
            true,
            cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Cancel)),
            panel,
        )
    }
}
