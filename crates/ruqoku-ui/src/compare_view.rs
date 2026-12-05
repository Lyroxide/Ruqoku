use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, IconName, Sizable};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, Role, Styled, Subscription, Task, Window, div, prelude::*,
};

use ruqoku_core::compare::{self, Comparison, Marked, Row};
use ruqoku_core::count;
use ruqoku_core::history::Sequence;
use ruqoku_core::project::{ItemId, ReadError, SnapshotId, SnapshotInfo, WritingMode, display_title};
use ruqoku_core::workspace::ComparePresentation;
use ruqoku_editor::keymap::context::COMPARE;
use ruqoku_editor::{DocConfig, DocModel, DocPos, EditorEvent, EditorView, ScrollPos, Translate};

use crate::actions::{NextChange, OtherVersion, PreviousChange, ToggleSideBySide};
use crate::inspector::snapshot_title;
use crate::project::ProjectModel;
use crate::theme::chrome;
use crate::widgets::{self, IconButton};

#[derive(Clone, Debug, PartialEq)]
pub struct Versions {
    older: SnapshotInfo,
    newer: Newer,
}

#[derive(Clone, Debug, PartialEq)]
enum Newer {
    CurrentText,
    Snapshot(SnapshotInfo),
}

impl Versions {
    pub fn against_current(snapshot: SnapshotInfo) -> Versions {
        Versions { older: snapshot, newer: Newer::CurrentText }
    }

    /// Two snapshots, whichever order they come in: the one the snapshot
    /// list shows lower, taken earlier, is the older.
    pub fn between(a: SnapshotInfo, b: SnapshotInfo) -> Versions {
        let (older, newer) = if a.id <= b.id { (a, b) } else { (b, a) };
        Versions { older, newer: Newer::Snapshot(newer) }
    }

    /// The snapshot shown as `side`; None for the newer side when that is
    /// the current text.
    pub fn snapshot(&self, side: Side) -> Option<&SnapshotInfo> {
        match side {
            Side::Older => Some(&self.older),
            Side::Newer => match &self.newer {
                Newer::Snapshot(s) => Some(s),
                Newer::CurrentText => None,
            },
        }
    }
}

#[derive(Clone, Debug)]
pub enum CompareEvent {
    Editor(EditorEvent),
    Presented(ComparePresentation),
    Restore(SnapshotId),
    Close,
}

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

/// Two versions of a document, as one read-only text with what changed
/// marked, or side by side (§9).
pub struct CompareView {
    versions: Versions,
    presentation: ComparePresentation,
    focus: FocusHandle,
    shown: Shown,
    _compare: Task<()>,
}

enum Shown {
    Comparing,
    Failed(String),
    Ready(Ready),
}

struct Ready {
    comparison: Comparison,
    inline: Entity<EditorView>,
    older: Entity<EditorView>,
    newer: Entity<EditorView>,
    side: Side,
    net: i64,
    current: Option<usize>,
    _subs: Vec<Subscription>,
}

impl Ready {
    fn side(&self, side: Side) -> &Entity<EditorView> {
        match side {
            Side::Older => &self.older,
            Side::Newer => &self.newer,
        }
    }

    fn texts(&self) -> [(&Entity<EditorView>, &Marked); 3] {
        let c = &self.comparison;
        [(&self.inline, c.inline()), (&self.older, c.old()), (&self.newer, c.new())]
    }

    fn keyboard(&self, presentation: ComparePresentation) -> (&Entity<EditorView>, &Marked) {
        let [inline, older, newer] = self.texts();
        match (presentation, self.side) {
            (ComparePresentation::Inline, _) => inline,
            (ComparePresentation::SideBySide, Side::Older) => older,
            (ComparePresentation::SideBySide, Side::Newer) => newer,
        }
    }
}

impl EventEmitter<CompareEvent> for CompareView {}

impl Focusable for CompareView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.keyboard_editor().map_or_else(|| self.focus.clone(), |e| e.read(cx).focus_handle(cx))
    }
}

impl CompareView {
    /// Compares two versions of `item` (SN-6). The files are read and
    /// compared in the background.
    pub fn new(
        project: &Entity<ProjectModel>,
        item: ItemId,
        versions: Versions,
        mode: WritingMode,
        zoom: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let m = project.read(cx);
        let p = m.project();
        let open = m.open_doc(&item).map(|d| d.read(cx).doc().clone());
        let (file, snaps) = (p.body_file(&item), p.snapshots(&item));
        let basis = p.manifest().primary_count;
        let title = p.item(&item).map(|it| display_title(it, cx.lang())).unwrap_or_default();
        let older = versions.older.id.clone();
        let newer = versions.newer.clone();
        let work = cx.background_spawn(async move {
            let older = snaps.read(&older)?;
            let (newer, chars) = match newer {
                Newer::Snapshot(s) => (snaps.read(&s.id)?, s.chars),
                Newer::CurrentText => {
                    let current = match open {
                        Some(d) => d,
                        None => file.read()?.doc,
                    };
                    let chars = count::count_document(&current).primary(basis);
                    (current, chars)
                }
            };
            Ok::<_, ReadError>((compare::diff(&older, &newer), chars))
        });
        let task = cx.spawn_in(window, async move |this, cx| {
            let r = work.await;
            let _ = this.update_in(cx, |this: &mut Self, window, cx| match r {
                Ok((comparison, chars)) => {
                    let texts = [comparison.inline(), comparison.old(), comparison.new()]
                        .map(|text| text_view(&item, &title, text, mode, zoom, window, cx));
                    this.show(comparison, texts, chars, window, cx);
                }
                Err(e) => {
                    this.shown = Shown::Failed(e.message(cx.lang()));
                    cx.notify();
                }
            });
        });
        CompareView {
            versions,
            presentation: ComparePresentation::default(),
            focus: cx.focus_handle(),
            shown: Shown::Comparing,
            _compare: task,
        }
    }

    pub fn with_presentation(mut self, presentation: ComparePresentation) -> Self {
        self.presentation = presentation;
        self
    }

    fn show(
        &mut self,
        comparison: Comparison,
        [inline, older, newer]: [Entity<EditorView>; 3],
        chars: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut subs: Vec<Subscription> = [(None, &inline), (Some(Side::Older), &older), (Some(Side::Newer), &newer)]
            .into_iter()
            .map(|(from, e)| cx.subscribe(e, move |this, _, ev: &EditorEvent, cx| this.editor_event(from, ev, cx)))
            .collect();
        for (side, e) in [(Side::Older, &older), (Side::Newer, &newer)] {
            let focus = e.read(cx).focus_handle(cx);
            subs.push(cx.on_focus(&focus, window, move |this: &mut Self, _, _| {
                if let Shown::Ready(r) = &mut this.shown {
                    r.side = side;
                }
            }));
        }
        let focused = self.focus.is_focused(window);
        self.shown = Shown::Ready(Ready {
            comparison,
            inline,
            older,
            newer,
            side: Side::Newer,
            net: chars as i64 - self.versions.older.chars as i64,
            current: None,
            _subs: subs,
        });
        self.go_to(0, cx);
        if focused {
            self.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    fn editor_event(&mut self, from: Option<Side>, ev: &EditorEvent, cx: &mut Context<Self>) {
        let Shown::Ready(r) = &self.shown else { return };
        match ev {
            EditorEvent::Scrolled => {
                if let Some(side) = from {
                    let there = across(r.comparison.rows(), side, r.side(side).read(cx).scroll_pos());
                    r.side(side.other()).update(cx, |e, cx| e.scroll_to(there, cx));
                }
                return;
            }
            EditorEvent::ModeChanged(m) => {
                for (e, _) in r.texts() {
                    e.update(cx, |e, cx| e.set_mode(*m, cx));
                }
                cx.notify();
            }
            EditorEvent::ZoomChanged(z) => {
                for (e, _) in r.texts() {
                    if e.read(cx).zoom() != *z {
                        e.update(cx, |e, cx| e.set_zoom(*z, cx));
                    }
                }
            }
            _ => {}
        }
        cx.emit(CompareEvent::Editor(ev.clone()));
    }

    fn ready(&self) -> Option<&Ready> {
        match &self.shown {
            Shown::Ready(r) => Some(r),
            Shown::Comparing | Shown::Failed(_) => None,
        }
    }

    pub fn presentation(&self) -> ComparePresentation {
        self.presentation
    }

    /// The text the keyboard is in, once compared: the inline text, or side
    /// by side the version last focused.
    pub fn keyboard_editor(&self) -> Option<&Entity<EditorView>> {
        self.ready().map(|r| r.keyboard(self.presentation).0)
    }

    pub fn side(&self, side: Side) -> Option<&Entity<EditorView>> {
        self.ready().map(|r| r.side(side))
    }

    /// How many changes there are, once compared (SN-9).
    pub fn changes(&self) -> Option<usize> {
        self.ready().map(|r| r.comparison.changes())
    }

    /// The change last stepped to, drawn stronger than the others.
    pub fn current_change(&self) -> Option<usize> {
        self.ready().and_then(|r| r.current)
    }

    /// Characters the newer version has more than the older, counted as the
    /// snapshot list counts them (SN-9).
    pub fn net_chars(&self) -> Option<i64> {
        self.ready().map(|r| r.net)
    }

    /// Why the texts could not be compared.
    pub fn failure(&self) -> Option<&str> {
        match &self.shown {
            Shown::Failed(e) => Some(e),
            Shown::Comparing | Shown::Ready(_) => None,
        }
    }

    pub fn contains_focused(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    /// Shows the comparison inline or side by side (SN-8), at the current
    /// change.
    pub fn present(&mut self, presentation: ComparePresentation, window: &mut Window, cx: &mut Context<Self>) {
        if self.presentation == presentation {
            return;
        }
        let focused = self.contains_focused(window, cx);
        self.presentation = presentation;
        if let Some(k) = self.current_change() {
            self.go_to(k, cx);
        }
        if focused {
            self.focus_handle(cx).focus(window, cx);
        }
        cx.emit(CompareEvent::Presented(presentation));
        cx.notify();
    }

    /// Side by side, moves the keyboard to the other version.
    pub fn focus_other_version(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.ready().filter(|_| self.presentation == ComparePresentation::SideBySide) else { return };
        r.side(r.side.other()).read(cx).focus_handle(cx).focus(window, cx);
    }

    /// F7 and Shift+F7 (SN-9): the next or previous change from the caret,
    /// round past either end as find goes.
    pub fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(r) = self.ready() else { return };
        let (editor, text) = r.keyboard(self.presentation);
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
        let Shown::Ready(r) = &mut self.shown else { return };
        if k >= r.comparison.changes() {
            return;
        }
        r.current = Some(k);
        for (e, text) in r.texts() {
            let at = text.anchors[k];
            e.update(cx, |e, cx| {
                e.set_current_change(Some(k), cx);
                e.jump_to(DocPos::new(0, at), cx);
            });
        }
        cx.notify();
    }

    /// Restores the snapshot shown as `side` (SN-10); nothing when that is
    /// the current text.
    pub fn restore(&mut self, side: Side, cx: &mut Context<Self>) {
        if let Some(s) = self.versions.snapshot(side) {
            cx.emit(CompareEvent::Restore(s.id.clone()));
        }
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        cx.emit(CompareEvent::Close);
    }
}

fn text_view(
    item: &ItemId,
    title: &str,
    text: &Marked,
    mode: WritingMode,
    zoom: f32,
    window: &mut Window,
    cx: &mut Context<CompareView>,
) -> Entity<EditorView> {
    let config = DocConfig { warn_closing: Vec::new(), ..DocConfig::default() };
    let doc = text.doc.clone();
    let model = cx.new(|_| DocModel::new(item.clone(), title.to_string(), doc, true, config, Sequence::new()));
    cx.new(|cx| {
        let mut e = EditorView::with_sources(vec![model], mode, window, cx).with_zoom(zoom);
        e.set_change_marks(text.marks.clone(), cx);
        e
    })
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

impl Render for CompareView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let named = |side: Side| {
            self.versions.snapshot(side).map(|s| {
                let when = s.taken.map(|t| lang.format_timestamp(t)).unwrap_or_default();
                lang.t_args("compare.snapshot", &[("snapshot", &snapshot_title(s, lang)), ("when", &when)])
            })
        };
        let (older, newer) = (named(Side::Older).unwrap_or_default(), named(Side::Newer));
        let what = match &newer {
            None => lang.t_args("compare.against", &[("older", &older)]),
            Some(newer) => lang.t_args("compare.between", &[("older", &older), ("newer", newer)]),
        };
        let close = Button::new("compare-close")
            .ghost()
            .xsmall()
            .icon(IconName::Close)
            .label(lang.t("compare.close"))
            .on_click(cx.listener(|this, _, _, cx| this.close(cx)));
        let header = div()
            .id("compare-header")
            .role(Role::Group)
            .aria_label(what.clone())
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(c.border)
            .bg(c.bg)
            .text_xs()
            .child(div().flex_1().min_w_0().truncate().text_color(c.fg).child(what));
        let root = div()
            .key_context(COMPARE)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &NextChange, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousChange, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &OtherVersion, window, cx| this.focus_other_version(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleSideBySide, window, cx| {
                let next = match this.presentation {
                    ComparePresentation::Inline => ComparePresentation::SideBySide,
                    ComparePresentation::SideBySide => ComparePresentation::Inline,
                };
                this.present(next, window, cx);
            }))
            .size_full()
            .flex()
            .flex_col();
        let message = |text: String, alert: bool| {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .bg(c.surround)
                .text_sm()
                .text_color(if alert { c.danger } else { c.muted })
                .child(widgets::readout("compare-message", text, alert))
        };
        let r = match &self.shown {
            Shown::Comparing => {
                return root.child(header.child(close)).child(message(lang.t("compare.comparing"), false));
            }
            Shown::Failed(e) => {
                let text = lang.t_args("compare.failed", &[("error", e)]);
                return root.child(header.child(close)).child(message(text, true));
            }
            Shown::Ready(r) => r,
        };
        let n = r.comparison.changes();
        let status = match r.current {
            Some(k) if n > 0 => lang.t_args(
                "compare.change_of",
                &[("n", &ruqoku_core::i18n::format_int(k + 1)), ("total", &ruqoku_core::i18n::format_int(n))],
            ),
            _ => lang.t("compare.no_changes"),
        };
        let net = match r.net {
            0 => lang.t("compare.same_length"),
            d if d > 0 => format!("+{}", lang.format_chars(d as usize)),
            d => widgets::format_signed_chars(lang, d),
        };
        let nav = |id: &'static str, icon: IconName, tip: &str, cmd_id: &str, forward: bool, cx: &mut Context<Self>| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon_tip(icon, widgets::tip_with_key(cx, tip, cmd_id))
                .disabled(n == 0)
                .on_click(cx.listener(move |this, _, _, cx| this.step(forward, cx)))
        };
        let presentations = [
            (ComparePresentation::Inline, lang.t("compare.inline"), true),
            (ComparePresentation::SideBySide, lang.t("compare.side_by_side"), true),
        ];
        let switch = widgets::choices("compare-presentation", presentations, self.presentation, cx, |this, p, w, cx| {
            this.present(p, w, cx)
        });
        let restores = match &newer {
            None => vec![("compare-restore", lang.t("compare.restore"), lang.t("compare.restore_detail"), Side::Older)],
            Some(newer) => {
                let tip = |version: &str| lang.t_args("compare.restore_named", &[("version", version)]);
                vec![
                    ("compare-restore-older", lang.t("compare.restore_older"), tip(&older), Side::Older),
                    ("compare-restore-newer", lang.t("compare.restore_newer"), tip(newer), Side::Newer),
                ]
            }
        };
        let restores: Vec<Button> = restores
            .into_iter()
            .map(|(id, label, tip, side)| {
                Button::new(id)
                    .debug_selector(move || id.into())
                    .ghost()
                    .xsmall()
                    .icon(IconName::Undo2)
                    .label(label)
                    .tooltip(tip)
                    .on_click(cx.listener(move |this, _, _, cx| this.restore(side, cx)))
            })
            .collect();
        let header = header
            .child(switch.flex_none().aria_label(lang.t("compare.presentation")))
            .child(div().flex_none().text_color(c.muted).child(widgets::readout("compare-status", status, false)))
            .child(
                div()
                    .flex_none()
                    .text_color(c.muted)
                    .child(widgets::readout("compare-net", net, false).aria_description(lang.t("compare.net"))),
            )
            .child(nav("compare-prev", IconName::ArrowUp, "cmd.previous_change", "ruqoku::PreviousChange", false, cx))
            .child(nav("compare-next", IconName::ArrowDown, "cmd.next_change", "ruqoku::NextChange", true, cx))
            .children(restores)
            .child(close);
        let body = match self.presentation {
            ComparePresentation::Inline => div().flex_1().min_h_0().child(r.inline.clone()),
            ComparePresentation::SideBySide => {
                let stacked = r.newer.read(cx).mode() == WritingMode::Vertical;
                let version = |id: &'static str, editor: &Entity<EditorView>, label: String, detail: String| {
                    div()
                        .id(id)
                        .role(Role::Group)
                        .aria_label(label.clone())
                        .aria_description(detail)
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex_none()
                                .px_3()
                                .py_0p5()
                                .border_b_1()
                                .border_color(c.border)
                                .bg(c.bg)
                                .text_xs()
                                .text_color(c.muted)
                                .truncate()
                                .child(label),
                        )
                        .child(div().flex_1().min_h_0().child(editor.clone()))
                };
                let newer = newer.unwrap_or_else(|| lang.t("compare.current"));
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when(stacked, |d| d.flex_col())
                    .gap_px()
                    .bg(c.border)
                    .child(version("compare-older", &r.older, older, lang.t("compare.older_detail")))
                    .child(version("compare-newer", &r.newer, newer, lang.t("compare.newer_detail")))
            }
        };
        root.child(header).child(body)
    }
}
