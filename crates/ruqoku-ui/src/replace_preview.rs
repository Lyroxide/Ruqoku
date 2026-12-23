use std::ops::Range;

use gpui_kit::component::Disableable;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, HighlightStyle, InteractiveElement, IntoElement,
    ListAlignment, ListState, ParentElement, Render, SharedString, StrikethroughStyle, Styled, StyledText,
    UnderlineStyle, Window, div, list, prelude::*, px,
};

use ruqoku_core::i18n;
use ruqoku_core::project::ItemId;
use ruqoku_core::search::{Field, ReplaceLine};
use ruqoku_editor::keymap::context::CHOOSER;
use ruqoku_editor::{Translate, Typeface, Typeset};

use crate::actions::*;
use crate::scale::{self, TypeScale};
use crate::theme::{Chrome, chrome};
use crate::widgets;
use crate::widgets::Named;

/// The heights of an item's row and of a line of an excerpt, and the space
/// above the first row and under the last.
const ITEM: f32 = 40.0;
const LINE: f32 = 40.0;
const MARGIN: f32 = 6.0;
/// How far an excerpt stands in from its item's box.
const INDENT: f32 = 26.0;
/// The tallest the rows grow before they scroll.
const TALL: f32 = 560.0;
/// The room an excerpt is sure to have along its line.
const ROOM: f32 = 760.0;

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
    scroll: ListState,
    tall: f32,
    wording: Wording,
}

/// The locale keys of the preview's title, its summary of `{n}` changes in
/// `{items}`, how those items are counted, and its button.
#[derive(Clone, Copy)]
pub struct Wording {
    pub title: &'static str,
    pub summary: &'static str,
    pub items: &'static str,
    pub confirm: &'static str,
}

const REPLACE: Wording = Wording {
    title: "replace.title",
    summary: "replace.summary",
    items: "tree.n_items",
    confirm: "replace.confirm",
};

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
        let scroll = ListState::new(rows.len(), ListAlignment::Top, px(200.0)).with_uniform_item_height(px(LINE));
        let tall = tall(&items);
        ReplacePreview { focus: cx.focus_handle(), items, rows, scroll, tall, wording: REPLACE }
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

    fn render_row(&self, j: usize, cx: &mut Context<Self>) -> AnyElement {
        let c = chrome(cx);
        match self.rows.get(j) {
            Some(&Row::Item(i)) => self.render_item(i, &c, cx),
            Some(&Row::Line(i, k)) => self.render_line(i, k, &c, cx),
            None => div().into_any_element(),
        }
    }

    fn render_item(&self, i: usize, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let it = &self.items[i];
        let changes = it.changes();
        let partly = it.checked && it.count() < changes;
        let count = cx.t_args("replace.count", &[("n", &i18n::format_int(changes))]);
        div()
            .h(px(ITEM))
            .mx(px(20.0))
            .when(i > 0, |d| d.border_t_1().border_color(c.border_faint))
            .flex()
            .items_center()
            .gap(px(12.0))
            .ui_body()
            .child(
                Checkbox::new(SharedString::from(format!("replace-item-{i}")))
                    .debug_selector(move || format!("replace-item-{i}"))
                    .checked(it.checked)
                    .indeterminate(partly)
                    .disabled(changes == 0)
                    .accessibility_label(format!("{}（{count}）", it.title))
                    .flex_1()
                    .min_w_0()
                    .ui_body()
                    .child(div().truncate().child(it.title.clone()))
                    .on_click(cx.listener(move |this, on: &bool, _, cx| this.set_checked(i, *on, cx))),
            )
            .child(div().flex_none().text_color(c.muted).child(count))
            .into_any_element()
    }

    fn render_line(&self, i: usize, k: usize, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let it = &self.items[i];
        let l = &it.lines[k];
        let gone = HighlightStyle {
            background_color: Some(c.danger.opacity(0.1)),
            strikethrough: Some(StrikethroughStyle { thickness: px(1.5), color: Some(c.danger) }),
            ..Default::default()
        };
        let come = HighlightStyle {
            background_color: Some(c.link.line.opacity(0.14)),
            underline: Some(UnderlineStyle { thickness: px(2.0), color: Some(c.link.line), wavy: false }),
            ..Default::default()
        };
        let old = l.old.clone();
        let text = format!("{}{}{}", &l.excerpt[..old.end], l.with, &l.excerpt[old.end..]);
        let new = old.end..old.end + l.with.len();
        let (taken, marks) = match l.tick {
            Tick::Item => (it.checked, vec![(old, gone), (new, come)]),
            Tick::Own(on) => (on, vec![(old, gone), (new, come)]),
            Tick::Listed(_) => (false, Vec::new()),
        };
        let marks = marks.into_iter().filter(|(r, _)| !r.is_empty());
        // Beside the first line of an excerpt that goes on to a second.
        let beside = || div().flex_none().h(px(LINE)).flex().items_center().ui_small().text_color(c.muted);
        let said = match &l.tick {
            Tick::Listed(why) => Some(why.clone()),
            _ => (l.field != Field::Text).then(|| cx.t(l.field.key())),
        };
        let own = match l.tick {
            Tick::Own(on) => Some(on),
            _ => None,
        };
        let tick = own.map(|on| {
            beside().child(
                Checkbox::new(SharedString::from(format!("replace-line-{i}-{k}")))
                    .debug_selector(move || format!("replace-line-{i}-{k}"))
                    .checked(on)
                    .accessibility_label(text.clone())
                    .on_click(cx.listener(move |this, on: &bool, _, cx| this.set_line(i, k, *on, cx))),
            )
        });
        let excerpt = div()
            .id(SharedString::from(format!("replace-text-{i}-{k}")))
            .flex_1()
            .min_w_0()
            .ui_heading()
            .line_height(px(LINE))
            .face(Typeface::Serif, cx)
            .when(!taken, |d| d.text_color(c.muted))
            .when_some(own, |d, on| d.on_click(cx.listener(move |this, _, _, cx| this.set_line(i, k, !on, cx))))
            .child(StyledText::new(text).with_highlights(marks));
        div()
            .pl(px(20.0 + INDENT))
            .pr(px(20.0))
            .flex()
            .items_start()
            .gap(px(10.0))
            .children(tick)
            .children(said.map(|s| beside().child(s)))
            .child(excerpt)
            .into_any_element()
    }
}

/// How tall the rows of `items` come to, or the tallest they may be: about as
/// tall, as nothing is laid out yet.
fn tall(items: &[PreviewItem]) -> f32 {
    let mut sum = 2.0 * MARGIN;
    for it in items {
        sum += ITEM;
        for l in &it.lines {
            let text = l.excerpt.chars().chain(l.with.chars());
            let ems: f32 = text.map(|c| if c.is_ascii() { 0.55 } else { 1.0 }).sum();
            sum += LINE * (ems * f32::from(scale::HEADING) / ROOM).ceil().max(1.0);
        }
        if sum >= TALL {
            return TALL;
        }
    }
    sum
}

impl Render for ReplacePreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let w = self.wording;
        let chosen = self.chosen();
        let (n, items) = (chosen.iter().map(|it| it.count()).sum::<usize>(), chosen.len());
        let items = lang.t_args(w.items, &[("n", &i18n::format_int(items))]);
        let summary = lang.t_args(w.summary, &[("n", &i18n::format_int(n)), ("items", &items)]);
        let title = lang.t(w.title);
        let rows = list(self.scroll.clone(), cx.processor(|this, j: usize, _, cx| this.render_row(j, cx)));
        let panel = widgets::dialog("replace-dialog", title.clone(), widgets::DIALOG_WIDE, &c)
            .key_context(CHOOSER)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ChooserConfirm, window, cx| {
                // A button that has the keyboard answers Enter itself.
                if this.focus.is_focused(window) { this.confirm(cx) } else { cx.propagate() }
            }))
            .on_action(cx.listener(|_, _: &ChooserCancel, _, cx| cx.emit(PreviewEvent::Cancel)))
            .child(widgets::header(
                &c,
                title,
                widgets::close_button("replace-close", cx, cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Cancel))),
                cx,
            ))
            .child(
                div()
                    .relative()
                    .h(px(self.tall))
                    .min_h_0()
                    // Enter replaces from a tick that has the keyboard, too.
                    .on_action(cx.listener(|this, _: &ChooserConfirm, _, cx| this.confirm(cx)))
                    .child(rows.size_full().py(px(MARGIN)))
                    .vertical_scrollbar(&self.scroll),
            )
            .child(widgets::footer(
                &c,
                summary,
                false,
                widgets::button("replace-cancel")
                    .debug_selector(|| "replace-cancel".into())
                    .named(lang.t("replace.cancel"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Cancel))),
                widgets::button("replace-confirm")
                    .debug_selector(|| "replace-confirm".into())
                    .primary()
                    .disabled(n == 0)
                    .named(lang.t(w.confirm))
                    .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
            ));
        widgets::centred_modal(
            "replace-backdrop",
            cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Cancel)),
            panel,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(lines: &[(&str, &str)]) -> PreviewItem {
        let line = |&(excerpt, with): &(&str, &str)| ReplaceLine {
            field: Field::Text,
            para: 0,
            excerpt: excerpt.into(),
            highlight: 0..0,
            with: with.into(),
        };
        PreviewItem::whole(ItemId::generate(), "一".into(), lines.iter().map(line).collect())
    }

    #[test]
    fn the_rows_make_room_for_what_they_hold_and_scroll_when_there_is_too_much() {
        let short = item(&[("猫が鳴いた。", "犬")]);
        assert_eq!(tall(std::slice::from_ref(&short)), 2.0 * MARGIN + ITEM + LINE);
        let long = "あ".repeat(45);
        assert_eq!(tall(&[item(&[(long.as_str(), "犬")])]), 2.0 * MARGIN + ITEM + 2.0 * LINE, "a second line");
        let many: Vec<PreviewItem> = (0..100).map(|_| item(&[("猫", "犬")])).collect();
        assert_eq!(tall(&many), TALL);
    }
}
