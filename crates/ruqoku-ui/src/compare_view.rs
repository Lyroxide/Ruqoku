use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, Role, Styled, Subscription, Task, Window, div, prelude::*,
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
    let Some(when) = s.taken.map(|t| lang.format_timestamp(t)) else { return title };
    if title.contains(&when) {
        return title;
    }
    lang.t_args("compare.snapshot", &[("snapshot", &title), ("when", &when)])
}

impl Render for CompareView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let older = named(&self.versions.older, lang);
        let newer = self.versions.snapshot(Side::Newer).map(|s| named(s, lang));
        let what = match &newer {
            None => lang.t_args("compare.against", &[("older", &older)]),
            Some(newer) => lang.t_args("compare.between", &[("older", &older), ("newer", newer)]),
        };
        let close = widgets::button("compare-close")
            .ghost()
            .small()
            .icon(IconName::Close)
            .label(lang.t("compare.close"))
            .on_click(cx.listener(|this, _, _, cx| this.close(cx)));
        let header = div()
            .id("compare-header")
            .role(Role::Group)
            .aria_label(what.clone())
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(c.border)
            .bg(c.bg)
            .ui_small()
            .child(div().flex_1().min_w_0().truncate().text_color(c.fg).child(what));
        let root = div()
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
            .flex_col();
        let message = |text: String, alert: bool| {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .bg(c.surround)
                .ui_body()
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
        let n = r.diff.read(cx).changes();
        let status = match r.restore {
            Restore::Applied => lang.t("compare.comparing"),
            _ => r.diff.read(cx).status(lang),
        };
        let net = match r.net {
            0 => lang.t("compare.same_length"),
            d if d > 0 => format!("+{}", lang.format_chars(d as usize)),
            d => widgets::format_signed_chars(lang, d),
        };
        let nav = |id: &'static str, icon: IconName, tip: &str, cmd_id: &str, forward: bool, cx: &mut Context<Self>| {
            widgets::bar_icon(id)
                .disabled(n == 0)
                .on_click(cx.listener(move |this, _, _, cx| this.step(forward, cx)))
                .icon_key_tip(icon, cx.t(tip), cmd_id, cx)
        };
        let presentations = [
            (ComparePresentation::Inline, lang.t("compare.inline"), true),
            (ComparePresentation::SideBySide, lang.t("compare.side_by_side"), true),
        ];
        let switch = widgets::choices("compare-presentation", presentations, self.presentation, cx, |this, p, w, cx| {
            this.present(p, w, cx)
        });
        let restore_change = newer.is_none().then(|| {
            widgets::button("compare-restore-change")
                .debug_selector(|| "compare-restore-change".into())
                .ghost()
                .small()
                .icon(Icon::new(gpui_kit::assets::IconName::RotateCcw))
                .label(lang.t("cmd.restore_change"))
                .disabled(self.restorable_change(cx).is_none())
                .on_click(cx.listener(|this, _, window, cx| this.restore_change(window, cx)))
                .key_tip(lang.t("compare.restore_change_detail"), "ruqoku::RestoreChange", cx)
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
        let restores: Vec<widgets::KeyTip> = restores
            .into_iter()
            .map(|(id, label, tip, side)| {
                widgets::button(id)
                    .debug_selector(move || id.into())
                    .ghost()
                    .small()
                    .icon(IconName::Undo2)
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| this.restore(side, cx)))
                    .tip(tip)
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
            .children(restore_change)
            .children(restores)
            .child(close);
        let body = div().flex_1().min_h_0().child(r.diff.clone());
        root.child(header).child(body)
    }
}
