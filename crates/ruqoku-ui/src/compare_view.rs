use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, IconName, Sizable};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, Role, Styled, Subscription, Task, Window, div, prelude::*,
};

use std::sync::Arc;

use ruqoku_core::compare::{self, Comparison};
use ruqoku_core::count;
use ruqoku_core::i18n::Lang;
use ruqoku_core::project::{ItemId, ReadError, SnapshotId, SnapshotInfo, WritingMode, display_title};
use ruqoku_core::save_queue::Timing;
use ruqoku_core::workspace::ComparePresentation;
use ruqoku_editor::keymap::context::COMPARE;
use ruqoku_editor::{EditorEvent, EditorView, Translate};

use crate::actions::{NextChange, OtherVersion, PreviousChange, ToggleSideBySide};
use crate::diff_view::{DiffView, Labels, Side};
use crate::inspector::snapshot_title;
use crate::project::{ProjectEvent, ProjectModel};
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
}

struct Ready {
    diff: Entity<DiffView>,
    net: i64,
    _sub: Subscription,
}

impl EventEmitter<CompareEvent> for CompareView {}

impl Focusable for CompareView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.keyboard_editor(cx).map_or_else(|| self.focus.clone(), |e| e.read(cx).focus_handle(cx))
    }
}

impl CompareView {
    /// Compares two versions of `item` (SN-6). The files are read and
    /// compared in the background. Against the current text, the
    /// comparison is made again each time that text changes and then stays
    /// still for as long as saving waits for (AS-2).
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
            subs.push(cx.subscribe_in(project, window, |this: &mut Self, _, ev: &ProjectEvent, window, cx| {
                if matches!(ev, ProjectEvent::TextChanged(id) if *id == this.item) {
                    let as_long_as_saving_waits = Timing::default().idle;
                    this.compare_after(cx.background_executor().timer(as_long_as_saving_waits), window, cx);
                }
            }));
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

    fn compare_after(&mut self, wait: Task<()>, window: &mut Window, cx: &mut Context<Self>) {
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
        let open = m.open_doc(&self.item).map(|d| d.read(cx).doc().clone());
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
            Ok(Compared { comparison: Arc::new(compare::diff(&older, &newer)), newer_chars: chars })
        })
    }

    fn show(&mut self, compared: Compared, window: &mut Window, cx: &mut Context<Self>) {
        let Compared { comparison, newer_chars } = compared;
        let versions = self.versions.clone();
        let labels = move |lang: Lang| Labels {
            older: named(&versions.older, lang),
            newer: versions.snapshot(Side::Newer).map_or_else(|| lang.t("compare.current"), |s| named(s, lang)),
        };
        let (presentation, mode, zoom) = (self.presentation, self.mode, self.zoom);
        let title = self.project.read(cx).project().item(&self.item).map(|it| display_title(it, cx.lang()));
        let title = title.unwrap_or_default();
        let diff = cx.new(|cx| DiffView::new(comparison, &title, labels, presentation, mode, zoom, window, cx));
        let sub = cx.subscribe(&diff, |this, _, ev: &EditorEvent, cx| this.editor_event(ev, cx));
        let focused = self.focus.is_focused(window);
        self.shown = Shown::Ready(Ready { diff, net: self.net_against_older(newer_chars), _sub: sub });
        if focused {
            self.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    fn net_against_older(&self, newer_chars: usize) -> i64 {
        newer_chars as i64 - self.versions.older.chars as i64
    }

    fn replace_keeping_place(&mut self, compared: Compared, cx: &mut Context<Self>) {
        let Compared { comparison, newer_chars } = compared;
        let net = self.net_against_older(newer_chars);
        let Shown::Ready(r) = &mut self.shown else { return };
        r.net = net;
        r.diff.update(cx, |d, cx| d.replace(comparison, cx));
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

fn named(s: &SnapshotInfo, lang: Lang) -> String {
    let when = s.taken.map(|t| lang.format_timestamp(t)).unwrap_or_default();
    lang.t_args("compare.snapshot", &[("snapshot", &snapshot_title(s, lang)), ("when", &when)])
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
        let (n, status) = (r.diff.read(cx).changes(), r.diff.read(cx).status(lang));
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
        let body = div().flex_1().min_h_0().child(r.diff.clone());
        root.child(header).child(body)
    }
}
