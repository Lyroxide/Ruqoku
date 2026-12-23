use gpui_kit::{
    App, AppContext, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, Role, Stateful, Styled, Subscription, Window, canvas, div, prelude::*, px,
};

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use ruqoku_core::compare::{Comparison, Marked, Row};
use ruqoku_core::doc::{Document, Pos};
use ruqoku_core::history::Sequence;
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::project::{ItemId, WritingMode};
use ruqoku_core::workspace::ComparePresentation;
use ruqoku_editor::keymap::context::COMPARE;
use ruqoku_editor::{DocConfig, DocModel, DocPos, EditorEvent, EditorPaper, EditorView, ScrollPos, Translate};

use crate::actions::{NextChange, OtherVersion, PreviousChange};
use crate::scale::TypeScale;
use crate::theme::{Chrome, chrome};

pub(crate) mod numbers;

use numbers::Numbered;

/// The narrowest a version stands beside the other. With less room than two
/// of these, the older stands over the newer.
const VERSION: f32 = 240.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Older,
    Newer,
}

impl Side {
    fn other(self) -> Side {
        match self {
            Side::Older => Side::Newer,
            Side::Newer => Side::Older,
        }
    }

    fn para(self, row: &Row) -> Option<usize> {
        match (self, row) {
            (Side::Older, Row::Same { old, .. } | Row::Changed { old, .. } | Row::Removed { old }) => Some(*old),
            (Side::Newer, Row::Same { new, .. } | Row::Changed { new, .. } | Row::Added { new }) => Some(*new),
            _ => None,
        }
    }
}

pub struct Labels {
    pub older: String,
    pub newer: String,
    /// Whether the one was written after the other. Of two texts in conflict
    /// neither is said to be the newer.
    pub by_age: bool,
}

/// Two texts compared: one read-only text with what changed marked,
/// or the two side by side with their scrolling linked. The texts
/// belong to no item, so nothing saves, counts or recovers them.
pub struct DiffView {
    comparison: Arc<Comparison>,
    labels: Box<dyn Fn(Lang) -> Labels>,
    presentation: ComparePresentation,
    inline: Entity<EditorView>,
    older: Entity<EditorView>,
    newer: Entity<EditorView>,
    /// The changes of the inline, the older and the newer text, for their
    /// numbers.
    numbered: [Arc<Numbered>; 3],
    side: Side,
    current: Option<usize>,
    /// How wide the comparison was when last drawn.
    width: Rc<Cell<Option<Pixels>>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<EditorEvent> for DiffView {}

impl Focusable for DiffView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.keyboard_editor().read(cx).focus_handle(cx)
    }
}

impl DiffView {
    /// Opens on the first change, with the keyboard in the newer text when
    /// side by side. `labels` names the two versions in the language shown.
    /// Each text is headed by `title`, unless that is empty.
    pub fn new(
        comparison: Arc<Comparison>,
        title: &str,
        labels: impl Fn(Lang) -> Labels + 'static,
        presentation: ComparePresentation,
        mode: WritingMode,
        zoom: f32,
        paper: Entity<EditorPaper>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let [inline, older, newer] = [comparison.inline(), comparison.old(), comparison.new()]
            .map(|text| text_view(text, title, mode, zoom, paper.clone(), window, cx));
        let mut subs: Vec<Subscription> = [(None, &inline), (Some(Side::Older), &older), (Some(Side::Newer), &newer)]
            .into_iter()
            .map(|(from, e)| cx.subscribe(e, move |this, _, ev: &EditorEvent, cx| this.editor_event(from, ev, cx)))
            .collect();
        for (side, e) in [(Side::Older, &older), (Side::Newer, &newer)] {
            let focus = e.read(cx).focus_handle(cx);
            subs.push(cx.on_focus(&focus, window, move |this: &mut Self, _, _| this.side = side));
        }
        let mut view = DiffView {
            numbered: numbered(&comparison),
            comparison,
            labels: Box::new(labels),
            presentation,
            inline,
            older,
            newer,
            side: Side::Newer,
            current: None,
            width: Rc::default(),
            _subs: subs,
        };
        view.go_to(0, cx);
        view
    }

    fn texts(&self) -> [(&Entity<EditorView>, &Marked); 3] {
        let c = &self.comparison;
        [(&self.inline, c.inline()), (&self.older, c.old()), (&self.newer, c.new())]
    }

    fn keyboard(&self) -> (&Entity<EditorView>, &Marked) {
        let [inline, older, newer] = self.texts();
        match (self.presentation, self.side) {
            (ComparePresentation::Inline, _) => inline,
            (ComparePresentation::SideBySide, Side::Older) => older,
            (ComparePresentation::SideBySide, Side::Newer) => newer,
        }
    }

    pub fn comparison(&self) -> &Arc<Comparison> {
        &self.comparison
    }

    /// The text the keyboard is in: the inline text, or side by side the
    /// version last focused.
    pub fn keyboard_editor(&self) -> &Entity<EditorView> {
        self.keyboard().0
    }

    pub fn side(&self, side: Side) -> &Entity<EditorView> {
        match side {
            Side::Older => &self.older,
            Side::Newer => &self.newer,
        }
    }

    pub fn changes(&self) -> usize {
        self.comparison.changes()
    }

    /// The change last stepped to, drawn stronger than the others.
    pub fn current_change(&self) -> Option<usize> {
        self.current
    }

    /// Which change is current and how many there are, as the header says it.
    pub fn status(&self, lang: Lang) -> String {
        let n = self.changes();
        match self.current {
            Some(k) if n > 0 => {
                lang.t_args("compare.change_of", &[("n", &i18n::format_int(k + 1)), ("total", &i18n::format_int(n))])
            }
            _ => lang.t("compare.no_changes"),
        }
    }

    /// How many changes there are in all.
    fn total(&self, lang: Lang) -> String {
        match self.changes() {
            0 => lang.t("compare.no_changes"),
            n => lang.t_args("compare.total", &[("n", &i18n::format_int(n))]),
        }
    }

    /// Shows the comparison inline or side by side, at the current
    /// change.
    pub fn present(&mut self, presentation: ComparePresentation, cx: &mut Context<Self>) {
        self.presentation = presentation;
        if let Some(k) = self.current {
            self.go_to(k, cx);
        }
        cx.notify();
    }

    /// Side by side, moves the keyboard to the other version.
    pub fn focus_other_version(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.presentation == ComparePresentation::SideBySide {
            self.side(self.side.other()).read(cx).focus_handle(cx).focus(window, cx);
        }
    }

    /// F7 and Shift+F7: the next or previous change from the caret,
    /// round past either end as find goes.
    pub fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let (editor, text) = self.keyboard();
        let n = text.anchors.len();
        if n == 0 {
            return;
        }
        let sel = editor.read(cx).selection();
        let k = if forward {
            let i = text.anchors.partition_point(|a| *a <= sel.end().pos);
            if i < n { i } else { 0 }
        } else {
            let i = text.anchors.partition_point(|a| *a < sel.start().pos);
            if i > 0 { i - 1 } else { n - 1 }
        };
        self.go_to(k, cx);
    }

    fn go_to(&mut self, k: usize, cx: &mut Context<Self>) {
        if k >= self.changes() {
            return;
        }
        self.current = Some(k);
        for (e, text) in self.texts() {
            let at = text.anchors[k];
            e.update(cx, |e, cx| {
                e.set_current_change(Some(k), cx);
                e.jump_to(DocPos::new(0, at), cx);
            });
        }
        cx.notify();
    }

    /// Shows `comparison` in place of the one shown, at the change nearest
    /// the current one, each text where it was scrolled to.
    pub fn replace(&mut self, comparison: Arc<Comparison>, reveal: bool, cx: &mut Context<Self>) {
        let current = match self.current {
            Some(k) => nearest_change(&comparison.old().anchors, self.comparison.old().anchors[k]),
            None => (comparison.changes() > 0).then_some(0),
        };
        self.numbered = numbered(&comparison);
        (self.comparison, self.current) = (comparison, current);
        for (editor, text) in self.texts() {
            replace_text_keeping_scroll(editor, text, cx);
            editor.update(cx, |e, cx| e.set_current_change(current, cx));
        }
        if reveal && let Some(k) = current {
            self.go_to(k, cx);
        }
        cx.notify();
    }

    fn editor_event(&mut self, from: Option<Side>, ev: &EditorEvent, cx: &mut Context<Self>) {
        match ev {
            EditorEvent::Scrolled => {
                if let Some(side) = from {
                    let there = across(self.comparison.rows(), side, self.side(side).read(cx).scroll_pos());
                    self.side(side.other()).update(cx, |e, cx| e.scroll_to(there, cx));
                }
                return;
            }
            EditorEvent::ModeChanged(m) => {
                for (e, _) in self.texts() {
                    e.update(cx, |e, cx| e.set_mode(*m, cx));
                }
                cx.notify();
            }
            EditorEvent::ZoomChanged(z) => {
                for (e, _) in self.texts() {
                    if e.read(cx).zoom() != *z {
                        e.update(cx, |e, cx| e.set_zoom(*z, cx));
                    }
                }
            }
            _ => {}
        }
        cx.emit(ev.clone());
    }
}

fn text_view(
    text: &Marked,
    title: &str,
    mode: WritingMode,
    zoom: f32,
    paper: Entity<EditorPaper>,
    window: &mut Window,
    cx: &mut Context<DiffView>,
) -> Entity<EditorView> {
    let config = DocConfig { checks: Default::default(), ..DocConfig::default() };
    let doc = text.doc.clone();
    let model = cx.new(|_| DocModel::new(ItemId::generate(), title, doc, true, config, Sequence::new()));
    cx.new(|cx| {
        let mut e = EditorView::with_sources(vec![model], mode, window, cx).with_zoom(zoom).with_paper(paper, cx);
        e.set_change_marks(text.marks.clone(), cx);
        e
    })
}

fn replace_text_keeping_scroll(editor: &Entity<EditorView>, text: &Marked, cx: &mut App) {
    let model = editor.read(cx).source(0).clone();
    let shown = model.read(cx).doc();
    let next = reusing_unchanged_paragraphs(shown, &text.doc);
    let at = editor.read(cx).scroll_pos();
    let now_at = |reading: &Arc<_>| next.paragraphs().iter().position(|p| Arc::ptr_eq(reading, p));
    let moved_to = shown.paragraphs().get(at.para).and_then(now_at).filter(|para| *para != at.para);
    model.update(cx, |m, cx| m.reset(next, cx));
    editor.update(cx, |e, cx| {
        if let Some(para) = moved_to {
            e.scroll_to(ScrollPos { para, ..at }, cx);
        }
        e.set_change_marks(text.marks.clone(), cx);
    });
}

fn nearest_change(anchors: &[Pos], at: Pos) -> Option<usize> {
    let after = anchors.partition_point(|a| *a < at);
    let paragraphs_then_bytes_apart = |k: &usize| {
        let a = anchors[*k];
        (a.para.abs_diff(at.para), if a.para == at.para { a.off.abs_diff(at.off) } else { 0 })
    };
    let either_side = [(after < anchors.len()).then_some(after), after.checked_sub(1)];
    either_side.into_iter().flatten().min_by_key(paragraphs_then_bytes_apart)
}

fn reusing_unchanged_paragraphs(shown: &Document, next: &Document) -> Document {
    let (was, now) = (shown.paragraphs(), next.paragraphs());
    let same = |(a, b): &(&Arc<_>, &Arc<_>)| Arc::ptr_eq(a, b) || a == b;
    let head = was.iter().zip(now).take_while(same).count();
    let tail = was[head..].iter().rev().zip(now[head..].iter().rev()).take_while(same).count();
    let mut paras = was[..head].to_vec();
    paras.extend_from_slice(&now[head..now.len() - tail]);
    paras.extend_from_slice(&was[was.len() - tail..]);
    Document::from_arcs(paras)
}

fn across(rows: &[Row], from: Side, at: ScrollPos) -> ScrollPos {
    let mut next = 0;
    for row in rows {
        let there = from.other().para(row);
        if from.para(row) == Some(at.para) {
            return match there {
                Some(para) => ScrollPos { para, ..at },
                None => ScrollPos { para: next, into: 0.0, ..at },
            };
        }
        next += usize::from(there.is_some());
    }
    ScrollPos { para: next, into: 0.0, ..at }
}

/// Whether the versions stand one over the other, for want of room beside
/// each other.
fn stacked(width: Option<Pixels>) -> bool {
    width.is_some_and(|w| w < px(2.0 * VERSION))
}

fn numbered(comparison: &Comparison) -> [Arc<Numbered>; 3] {
    [comparison.inline(), comparison.old(), comparison.new()].map(Numbered::new)
}

/// A text under the name of its version, and a line that says how to read it.
struct Version<'a> {
    id: &'static str,
    editor: &'a Entity<EditorView>,
    text: &'a Arc<Numbered>,
    name: String,
    detail: String,
}

impl Version<'_> {
    fn render(self, current: Option<usize>, c: &Chrome, cx: &App) -> Stateful<Div> {
        let heading = div()
            .flex_none()
            .pt(px(12.0))
            .px(px(20.0))
            .child(div().truncate().ui_body().text_color(c.fg).child(self.name.clone()))
            .child(div().ui_small().line_height(px(20.0)).text_color(c.muted).child(self.detail.clone()));
        let page = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(self.editor.clone())
            .child(numbers::laid_over(self.editor, self.text, current, c, cx));
        div()
            .id(self.id)
            .debug_selector(|| self.id.into())
            .role(Role::Group)
            .aria_label(self.name)
            .aria_description(self.detail)
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(c.bg)
            .child(heading)
            .child(page)
    }
}

impl DiffView {
    fn render_texts(&self, cx: &App) -> Div {
        let (lang, c) = (cx.lang(), chrome(cx));
        let Labels { older, newer, by_age } = (self.labels)(lang);
        let [inline_text, older_text, newer_text] = &self.numbered;
        let body = div().flex_1().min_h_0().flex();
        if self.presentation == ComparePresentation::Inline {
            let both = Version {
                id: "compare-inline-text",
                editor: &self.inline,
                text: inline_text,
                name: lang.t_args("compare.between", &[("older", &older), ("newer", &newer)]),
                detail: self.total(lang),
            };
            return body.child(both.render(self.current, &c, cx));
        }
        let older = Version {
            id: "compare-older",
            editor: &self.older,
            text: older_text,
            name: older,
            detail: lang.t(if by_age { "compare.older_detail" } else { "compare.removed_detail" }),
        };
        let newer = Version {
            id: "compare-newer",
            editor: &self.newer,
            text: newer_text,
            name: newer,
            detail: lang.t(if by_age { "compare.newer_detail" } else { "compare.added_detail" }),
        };
        // The older version is where reading begins: at the right in
        // vertical writing, at the left in horizontal.
        let vertical = self.newer.read(cx).mode() == WritingMode::Vertical;
        body.map(|d| match (stacked(self.width.get()), vertical) {
            (true, _) => d.flex_col(),
            (false, true) => d.flex_row_reverse(),
            (false, false) => d,
        })
        .gap_px()
        .bg(c.border)
        .child(older.render(self.current, &c, cx))
        .child(newer.render(self.current, &c, cx))
    }
}

impl Render for DiffView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (width, weak) = (self.width.clone(), cx.weak_entity());
        let probe = canvas(
            move |bounds, window, _| {
                let was = stacked(width.replace(Some(bounds.size.width)));
                if was != stacked(width.get()) {
                    window.on_next_frame(move |_, cx| {
                        let _ = weak.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        div()
            .key_context(COMPARE)
            .on_action(cx.listener(|this, _: &NextChange, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousChange, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &OtherVersion, window, cx| this.focus_other_version(window, cx)))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(probe)
            .child(self.render_texts(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_stand_beside_each_other_only_with_the_room_for_it() {
        assert!(!stacked(None), "before the first frame");
        assert!(!stacked(Some(px(480.0))));
        assert!(stacked(Some(px(479.0))));
    }
}
