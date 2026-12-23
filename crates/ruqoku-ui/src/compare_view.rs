use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::{Disableable, IconName};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, Role, Stateful, Styled, Subscription, Task, Window, div, prelude::*, px,
};

use std::sync::Arc;

use ruqoku_core::compare::{self, Comparison};
use ruqoku_core::count;
use ruqoku_core::i18n::Lang;
use ruqoku_core::project::{Body, ItemId, ReadError, SnapshotId, SnapshotInfo, WritingMode, display_title};
use ruqoku_core::save_queue::Timing;
use ruqoku_core::workspace::ComparePresentation;
use ruqoku_editor::keymap::context::COMPARE;
use ruqoku_editor::{EditorEvent, EditorView, Translate};

use crate::actions::{NextChange, OtherVersion, PreviousChange, RestoreChange, ToggleSideBySide};
use crate::diff_view::{DiffView, Labels, Side};
use crate::inspector::snapshot_title;
use crate::project::{DocState, ProjectEvent, ProjectModel};
use crate::scale::TypeScale;
use crate::theme::chrome;
use crate::widgets::{self, IconButton, Named};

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

pub struct CompareView {
    project: Entity<ProjectModel>,
    item: ItemId,
    versions: Versions,
    presentation: ComparePresentation,
    mode: WritingMode,
    zoom: f32,
    focus: FocusHandle,
    shown: Shown,
    _compare: Task<()>,
    _subs: Vec<Subscription>,
}

enum Shown {
    Comparing,
    Failed(String),
    Ready(Ready),
}

struct Compared {
    comparison: Arc<Comparison>,
    newer_chars: usize,
    restore: Restore,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Restore {
    ReadOnly,
    Available,
    Opening(usize),
    Stale,
    Applied,
}

struct Ready {
    diff: Entity<DiffView>,
    net: i64,
    restore: Restore,
    _sub: Subscription,
}

impl EventEmitter<CompareEvent> for CompareView {}

impl Focusable for CompareView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.keyboard_editor(cx).map_or_else(|| self.focus.clone(), |e| e.read(cx).focus_handle(cx))
    }
}

impl CompareView {
    /// Compares two versions of `item`. The files are read and
    /// compared in the background. Against the current text, the
    /// comparison is made again each time that text changes and then stays
    /// still for as long as saving waits for.
    pub fn new(
        project: &Entity<ProjectModel>,
        item: ItemId,
        versions: Versions,
        mode: WritingMode,
        zoom: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut subs = Vec::new();
        if versions.newer == Newer::CurrentText {
            subs.push(cx.subscribe_in(project, window, Self::draft_event));
        }
        let mut view = CompareView {
            project: project.clone(),
            item,
            versions,
            presentation: ComparePresentation::default(),
            mode,
            zoom,
            focus: cx.focus_handle(),
            shown: Shown::Comparing,
            _compare: Task::ready(()),
            _subs: subs,
        };
        view.compare_after(Task::ready(()), window, cx);
        view
    }

    pub fn with_presentation(mut self, presentation: ComparePresentation) -> Self {
        self.presentation = presentation;
        self
    }

    fn draft_event(
        &mut self,
        _: &Entity<ProjectModel>,
        ev: &ProjectEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(ev, ProjectEvent::TextChanged(id) if *id == self.item) {
            self.compare_after(cx.background_executor().timer(Timing::default().idle), window, cx);
            return;
        }
        let Shown::Ready(r) = &mut self.shown else { return };
        let Restore::Opening(k) = r.restore else { return };
        let error = match ev {
            ProjectEvent::Loaded(id, error) if *id == self.item => error,
            ProjectEvent::BatchLoaded(items) => {
                let Some((_, error)) = items.iter().find(|(id, _)| *id == self.item) else { return };
                error
            }
            _ => return,
        };
        r.restore = Restore::Available;
        if error.is_some() {
            self.compare_after(Task::ready(()), window, cx);
        } else if r.diff.read(cx).current_change() == Some(k) {
            self.restore_change(window, cx);
        }
        cx.notify();
    }

    /// Reads and compares the versions once more, after that failed.
    pub fn compare_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = Shown::Comparing;
        self.compare_after(Task::ready(()), window, cx);
        cx.notify();
    }

    fn compare_after(&mut self, wait: Task<()>, window: &mut Window, cx: &mut Context<Self>) {
        if let Shown::Ready(r) = &mut self.shown && r.restore != Restore::Applied {
            r.restore = Restore::Stale;
            cx.notify();
        }
        self._compare = cx.spawn_in(window, async move |this, cx| {
            wait.await;
            let Ok(work) = this.update(cx, |this: &mut Self, cx| this.compare_in_background(cx)) else { return };
            let r = work.await;
            let _ = this.update_in(cx, |this: &mut Self, window, cx| match r {
                Ok(compared) => match this.shown {
                    Shown::Ready(_) => this.replace_keeping_place(compared, cx),
                    Shown::Comparing | Shown::Failed(_) => this.show(compared, window, cx),
                },
                Err(e) => {
                    let focused = this.contains_focused(window, cx);
                    this.shown = Shown::Failed(e.message(cx.lang()));
                    if focused {
                        this.focus.focus(window, cx);
                    }
                    cx.notify();
                }
            });
        });
    }

    fn compare_in_background(&self, cx: &App) -> Task<Result<Compared, ReadError>> {
        let m = self.project.read(cx);
        let p = m.project();
        let open = m.open_doc(&self.item).map(|d| {
            let buffer = d.read(cx).buffer();
            Body { doc: buffer.doc().clone(), invalid_utf8: buffer.is_read_only() }
        });
        let (file, snaps) = (p.body_file(&self.item), p.snapshots(&self.item));
        let basis = p.manifest().primary_count;
        let last = self.diff().map(|d| d.read(cx).comparison().clone());
        let older = self.versions.older.id.clone();
        let newer = self.versions.newer.clone();
        cx.background_spawn(async move {
            let older = match last {
                Some(last) => last.old().doc.clone(),
                None => snaps.read(&older)?,
            };
            let (newer, chars, restore) = match newer {
                Newer::Snapshot(s) => (snaps.read(&s.id)?, s.chars, Restore::ReadOnly),
                Newer::CurrentText => {
                    let current = match open {
                        Some(d) => d,
                        None => file.read()?,
                    };
                    let chars = count::count_document(&current.doc).primary(basis);
                    let restore = if current.invalid_utf8 { Restore::ReadOnly } else { Restore::Available };
                    (current.doc, chars, restore)
                }
            };
            Ok(Compared { comparison: Arc::new(compare::diff(&older, &newer)), newer_chars: chars, restore })
        })
    }

    fn show(&mut self, compared: Compared, window: &mut Window, cx: &mut Context<Self>) {
        let Compared { comparison, newer_chars, restore } = compared;
        let versions = self.versions.clone();
        let labels = move |lang: Lang| Labels {
            older: named(&versions.older, lang),
            newer: versions.snapshot(Side::Newer).map_or_else(|| lang.t("compare.current"), |s| named(s, lang)),
            by_age: true,
        };
        let (presentation, mode, zoom) = (self.presentation, self.mode, self.zoom);
        let title = self.project.read(cx).project().item(&self.item).map(|it| display_title(it, cx.lang()));
        let title = title.unwrap_or_default();
        let paper = self.project.read(cx).paper.clone();
        let diff = cx.new(|cx| DiffView::new(comparison, &title, labels, presentation, mode, zoom, paper, window, cx));
        let sub = cx.subscribe(&diff, |this, _, ev: &EditorEvent, cx| this.editor_event(ev, cx));
        let focused = self.focus.is_focused(window);
        self.shown = Shown::Ready(Ready { diff, net: self.net_against_older(newer_chars), restore, _sub: sub });
        if focused {
            self.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    fn net_against_older(&self, newer_chars: usize) -> i64 {
        newer_chars as i64 - self.versions.older.chars as i64
    }

    fn replace_keeping_place(&mut self, compared: Compared, cx: &mut Context<Self>) {
        let Compared { comparison, newer_chars, restore } = compared;
        let net = self.net_against_older(newer_chars);
        let Shown::Ready(r) = &mut self.shown else { return };
        r.net = net;
        let reveal = r.restore == Restore::Applied;
        r.restore = restore;
        r.diff.update(cx, |d, cx| d.replace(comparison, reveal, cx));
        cx.notify();
    }

    fn editor_event(&mut self, ev: &EditorEvent, cx: &mut Context<Self>) {
        match ev {
            EditorEvent::ModeChanged(m) => {
                self.mode = *m;
                cx.notify();
            }
            EditorEvent::ZoomChanged(z) => self.zoom = *z,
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

    /// The comparison, once the versions are compared.
    pub fn diff(&self) -> Option<&Entity<DiffView>> {
        self.ready().map(|r| &r.diff)
    }

    pub fn keyboard_editor<'a>(&'a self, cx: &'a App) -> Option<&'a Entity<EditorView>> {
        self.diff().map(|d| d.read(cx).keyboard_editor())
    }

    /// Characters the newer version has more than the older, counted as the
    /// snapshot list counts them.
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

    /// Shows the comparison inline or side by side, at the current
    /// change.
    pub fn present(&mut self, presentation: ComparePresentation, window: &mut Window, cx: &mut Context<Self>) {
        if self.presentation == presentation {
            return;
        }
        let focused = self.contains_focused(window, cx);
        self.presentation = presentation;
        if let Some(diff) = self.diff() {
            diff.update(cx, |d, cx| d.present(presentation, cx));
        }
        if focused {
            self.focus_handle(cx).focus(window, cx);
        }
        cx.emit(CompareEvent::Presented(presentation));
        cx.notify();
    }

    fn focus_other_version(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(diff) = self.diff() {
            diff.update(cx, |d, cx| d.focus_other_version(window, cx));
        }
    }

    fn step(&self, forward: bool, cx: &mut Context<Self>) {
        if let Some(diff) = self.diff() {
            diff.update(cx, |d, cx| d.step(forward, cx));
        }
    }

    fn restorable_change(&self, cx: &App) -> Option<usize> {
        let ready = self.ready()?;
        let k = ready.diff.read(cx).current_change()?;
        let m = self.project.read(cx);
        let p = m.project();
        (ready.restore == Restore::Available
            && p.is_document(&self.item)
            && !p.is_locked(&self.item)
            && !p.queue().conflicts().contains(&p.text_path(&self.item))
            && m.open_doc(&self.item).is_none_or(|doc| doc.read(cx).buffer().is_editable()))
            .then_some(k)
    }

    fn restore_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(k) = self.restorable_change(cx) else { return };
        let Shown::Ready(r) = &mut self.shown else { return };
        match self.project.update(cx, |m, cx| m.load_doc(&self.item, cx)) {
            DocState::Loading => r.restore = Restore::Opening(k),
            DocState::Ready(doc) => {
                let comparison = r.diff.read(cx).comparison().clone();
                let restored = doc.update(cx, |d, cx| {
                    d.item() == &self.item && d.edit(cx, |buffer| comparison.restore_change(k, buffer)).0
                });
                if restored {
                    // The ordinary edit event schedules the next comparison.
                    r.restore = Restore::Applied;
                } else {
                    self.compare_after(Task::ready(()), window, cx);
                }
            }
        }
        cx.notify();
    }

    /// Restores the snapshot shown as `side`; nothing when that is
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

fn named(s: &SnapshotInfo, lang: Lang) -> String {
    let title = snapshot_title(s, lang);
    // Some are named by the time they were taken.
    let Some(taken) = s.taken.filter(|t| !title.contains(&lang.format_timestamp(*t))) else { return title };
    lang.t_args("compare.snapshot", &[("snapshot", &title), ("when", &lang.format_timestamp_short(taken))])
}

/// How the newer version's length differs from the older's, in characters.
fn net_text(lang: Lang, net: i64) -> String {
    match net {
        0 => lang.t("compare.same_length"),
        n if n > 0 => format!("+{}", lang.format_chars(n as usize)),
        n => widgets::format_signed_chars(lang, n),
    }
}

impl CompareView {
    fn close_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        widgets::bar_icon("compare-close")
            .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
            .icon_tip(IconName::Close, cx.t("compare.close"))
    }

    /// The bar over the comparison: how it is shown and what it comes to, the
    /// way through the changes, and the ways back to an older text.
    fn render_bar(&self, r: &Ready, bar: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let (lang, c) = (cx.lang(), chrome(cx));
        let changes = r.diff.read(cx).changes();
        let status = match r.restore {
            Restore::Applied => lang.t("compare.comparing"),
            _ => r.diff.read(cx).status(lang),
        };
        // The arrows point the way the text runs: a later change is to the
        // left in vertical writing, and further down in horizontal.
        let (back, on) = match self.mode {
            WritingMode::Horizontal => (IconName::ChevronUp, IconName::ChevronDown),
            WritingMode::Vertical => (IconName::ChevronRight, IconName::ChevronLeft),
        };
        let step = |id: &'static str, icon: IconName, tip: &str, command: &str, forward: bool, cx: &mut Context<Self>| {
            widgets::bar_icon(id)
                .debug_selector(move || id.into())
                .disabled(changes == 0)
                .on_click(cx.listener(move |this, _, _, cx| this.step(forward, cx)))
                .icon_key_tip(icon, cx.t(tip), command, cx)
        };
        let presentations = [
            (ComparePresentation::Inline, lang.t("compare.inline"), true),
            (ComparePresentation::SideBySide, lang.t("compare.side_by_side"), true),
        ];
        let switch = widgets::choices("compare-presentation", presentations, self.presentation, cx, |this, p, w, cx| {
            this.present(p, w, cx)
        });
        let net = widgets::readout("compare-net", net_text(lang, r.net), false)
            .debug_selector(|| "compare-net".into())
            .aria_description(lang.t("compare.net"))
            .ui_small()
            .text_color(c.muted);
        let through = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(step("compare-prev", back, "cmd.previous_change", "ruqoku::PreviousChange", false, cx))
            .child(widgets::readout("compare-status", status, false).min_w(px(76.0)).text_center())
            .child(step("compare-next", on, "cmd.next_change", "ruqoku::NextChange", true, cx));
        bar.child(switch.flex_none().aria_label(lang.t("compare.presentation")))
            .child(widgets::tip("compare-net", net, lang.t("compare.net")).flex_none().ml_1())
            .child(div().flex_1())
            .child(through)
            .child(div().flex_1())
            .children(self.restore_buttons(cx))
            .child(self.close_button(cx))
    }

    /// Against the current text, the older version whole or the current
    /// change alone. Between two snapshots, either of them whole.
    fn restore_buttons(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let whole = |id: &'static str, label: &str, tip: String, side: Side, cx: &mut Context<Self>| {
            widgets::tool(id)
                .debug_selector(move || id.into())
                .named(lang.t(label))
                .on_click(cx.listener(move |this, _, _, cx| this.restore(side, cx)))
                .tip(tip)
                .into_any_element()
        };
        let Some(newer) = self.versions.snapshot(Side::Newer) else {
            let change = widgets::button("compare-restore-change")
                .debug_selector(|| "compare-restore-change".into())
                .primary()
                .named(lang.t("cmd.restore_change"))
                .disabled(self.restorable_change(cx).is_none())
                .on_click(cx.listener(|this, _, window, cx| this.restore_change(window, cx)))
                .key_tip(lang.t("compare.restore_change_detail"), "ruqoku::RestoreChange", cx)
                .into_any_element();
            let detail = lang.t("compare.restore_detail");
            return vec![whole("compare-restore", "compare.restore", detail, Side::Older, cx), change];
        };
        let named_tip = |s: &SnapshotInfo| lang.t_args("compare.restore_named", &[("version", &named(s, lang))]);
        let (older, newer) = (named_tip(&self.versions.older), named_tip(newer));
        vec![
            whole("compare-restore-older", "compare.restore_older", older, Side::Older, cx),
            whole("compare-restore-newer", "compare.restore_newer", newer, Side::Newer, cx),
        ]
    }

    fn render_failed(&self, error: &str, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (lang, c) = (cx.lang(), chrome(cx));
        let again = widgets::button("compare-again")
            .debug_selector(|| "compare-again".into())
            .named(lang.t("compare.again"))
            .on_click(cx.listener(|this, _, window, cx| this.compare_again(window, cx)));
        let back = widgets::button("compare-back")
            .debug_selector(|| "compare-back".into())
            .named(lang.t("compare.back"))
            .on_click(cx.listener(|this, _, _, cx| this.close(cx)));
        let why = widgets::readout("compare-message", error.to_string(), true);
        let ways = [again, back].map(IntoElement::into_any_element);
        widgets::standstill("compare-failed", lang.t("compare.failed"), why, ways, &c, cx)
    }
}

impl Render for CompareView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (lang, c) = (cx.lang(), chrome(cx));
        let older = named(&self.versions.older, lang);
        let newer = self.versions.snapshot(Side::Newer).map(|s| named(s, lang));
        let what = match &newer {
            None => lang.t_args("compare.against", &[("older", &older)]),
            Some(newer) => lang.t_args("compare.between", &[("older", &older), ("newer", newer)]),
        };
        let bar = div()
            .id("compare-header")
            .debug_selector(|| "compare-header".into())
            .role(Role::Group)
            .aria_label(what)
            .flex_none()
            .flex()
            // A pane too narrow for the bar gives it another line rather than
            // hide a button.
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .px(px(12.0))
            .py(px(7.0))
            .border_b_1()
            .border_color(c.border)
            .bg(c.bg)
            .ui_body();
        let middle = || div().flex_1().min_h_0().flex().items_center().justify_center().bg(c.surround);
        let (bar, body) = match &self.shown {
            Shown::Comparing => {
                let comparing = widgets::readout("compare-message", lang.t("compare.comparing"), false);
                let bar = bar.child(div().flex_1()).child(self.close_button(cx));
                (bar, middle().ui_body().text_color(c.muted).child(comparing))
            }
            Shown::Failed(error) => {
                let bar = bar.child(div().flex_1()).child(self.close_button(cx));
                (bar, middle().child(self.render_failed(error, cx)))
            }
            Shown::Ready(r) => (self.render_bar(r, bar, cx), div().flex_1().min_h_0().child(r.diff.clone())),
        };
        div()
            .key_context(COMPARE)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &NextChange, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousChange, _, cx| this.step(false, cx)))
            .when(newer.is_none(), |d| {
                d.on_action(cx.listener(|this, _: &RestoreChange, window, cx| this.restore_change(window, cx)))
            })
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
            .flex_col()
            .child(bar)
            .child(body)
    }
}
