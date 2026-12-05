use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, IconName, Sizable};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, Role, Styled, Subscription, Task, Window, div, prelude::*,
};

use ruqoku_core::compare::{self, Marked};
use ruqoku_core::count;
use ruqoku_core::doc::Pos;
use ruqoku_core::history::Sequence;
use ruqoku_core::project::{ItemId, ReadError, SnapshotInfo, WritingMode, display_title};
use ruqoku_editor::keymap::context::COMPARE;
use ruqoku_editor::{DocConfig, DocModel, DocPos, EditorEvent, EditorView, Translate};

use crate::actions::{NextChange, PreviousChange};
use crate::inspector::snapshot_title;
use crate::project::ProjectModel;
use crate::theme::chrome;
use crate::widgets::{self, IconButton};

#[derive(Clone, Debug)]
pub enum CompareEvent {
    Editor(EditorEvent),
    Restore,
    Close,
}

/// A snapshot of a document against its current text, as one read-only
/// text with what changed marked (§9).
pub struct CompareView {
    snapshot: SnapshotInfo,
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
    editor: Entity<EditorView>,
    anchors: Vec<Pos>,
    net: i64,
    current: Option<usize>,
    _sub: Subscription,
}

impl EventEmitter<CompareEvent> for CompareView {}

impl Focusable for CompareView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.ready().map_or_else(|| self.focus.clone(), |r| r.editor.read(cx).focus_handle(cx))
    }
}

impl CompareView {
    /// Compares `snapshot` with the text of `item` as it is now (SN-6). The
    /// files are read and compared in the background.
    pub fn new(
        project: &Entity<ProjectModel>,
        item: ItemId,
        snapshot: SnapshotInfo,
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
        let id = snapshot.id.clone();
        let work = cx.background_spawn(async move {
            let current = match open {
                Some(d) => d,
                None => file.read()?.doc,
            };
            let older = snaps.read(&id)?;
            let chars = count::count_document(&current).primary(basis);
            Ok::<_, ReadError>((compare::diff(&older, &current).inline().clone(), chars))
        });
        let task = cx.spawn_in(window, async move |this, cx| {
            let r = work.await;
            let _ = this.update_in(cx, |this: &mut Self, window, cx| match r {
                Ok((Marked { doc, marks, anchors }, chars)) => {
                    let config = DocConfig { warn_closing: Vec::new(), ..DocConfig::default() };
                    let model = cx.new(|_| DocModel::new(item, title, doc, true, config, Sequence::new()));
                    let editor = cx.new(|cx| {
                        let mut e = EditorView::with_sources(vec![model], mode, window, cx).with_zoom(zoom);
                        e.set_change_marks(marks, cx);
                        e
                    });
                    this.show(editor, anchors, chars, window, cx);
                }
                Err(e) => {
                    this.shown = Shown::Failed(e.message(cx.lang()));
                    cx.notify();
                }
            });
        });
        CompareView { snapshot, focus: cx.focus_handle(), shown: Shown::Comparing, _compare: task }
    }

    fn show(
        &mut self,
        editor: Entity<EditorView>,
        anchors: Vec<Pos>,
        chars: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sub = cx.subscribe(&editor, |_, _, ev: &EditorEvent, cx| cx.emit(CompareEvent::Editor(ev.clone())));
        let focused = self.focus.is_focused(window);
        self.shown = Shown::Ready(Ready {
            editor: editor.clone(),
            anchors,
            net: chars as i64 - self.snapshot.chars as i64,
            current: None,
            _sub: sub,
        });
        self.go_to(0, cx);
        if focused {
            editor.read(cx).focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    fn ready(&self) -> Option<&Ready> {
        match &self.shown {
            Shown::Ready(r) => Some(r),
            Shown::Comparing | Shown::Failed(_) => None,
        }
    }

    /// The read-only text, once compared.
    pub fn editor(&self) -> Option<&Entity<EditorView>> {
        self.ready().map(|r| &r.editor)
    }

    /// How many changes there are, once compared (SN-9).
    pub fn changes(&self) -> Option<usize> {
        self.ready().map(|r| r.anchors.len())
    }

    /// The change last stepped to, drawn stronger than the others.
    pub fn current_change(&self) -> Option<usize> {
        self.ready().and_then(|r| r.current)
    }

    /// Characters the current text has more than the snapshot, counted as
    /// the snapshot list counts them (SN-9).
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

    /// F7 and Shift+F7 (SN-9): the next or previous change from the caret,
    /// round past either end as find goes.
    pub fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Shown::Ready(r) = &self.shown else { return };
        let n = r.anchors.len();
        if n == 0 {
            return;
        }
        let sel = r.editor.read(cx).selection();
        let k = if forward {
            let i = r.anchors.partition_point(|a| *a <= sel.end().pos);
            if i < n { i } else { 0 }
        } else {
            let i = r.anchors.partition_point(|a| *a < sel.start().pos);
            if i > 0 { i - 1 } else { n - 1 }
        };
        self.go_to(k, cx);
    }

    fn go_to(&mut self, k: usize, cx: &mut Context<Self>) {
        let Shown::Ready(r) = &mut self.shown else { return };
        let Some(&at) = r.anchors.get(k) else { return };
        r.current = Some(k);
        r.editor.update(cx, |e, cx| {
            e.set_current_change(Some(k), cx);
            e.jump_to(DocPos::new(0, at), cx);
        });
        cx.notify();
    }

    pub fn restore(&mut self, cx: &mut Context<Self>) {
        cx.emit(CompareEvent::Restore);
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        cx.emit(CompareEvent::Close);
    }
}

impl Render for CompareView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let when = self.snapshot.taken.map(|t| lang.format_timestamp(t)).unwrap_or_default();
        let what = lang.t_args(
            "compare.against",
            &[("snapshot", &snapshot_title(&self.snapshot, lang)), ("when", &when)],
        );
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
        let n = r.anchors.len();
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
        let header = header
            .child(div().flex_none().text_color(c.muted).child(widgets::readout("compare-status", status, false)))
            .child(
                div()
                    .flex_none()
                    .text_color(c.muted)
                    .child(widgets::readout("compare-net", net, false).aria_description(lang.t("compare.net"))),
            )
            .child(nav("compare-prev", IconName::ArrowUp, "cmd.previous_change", "ruqoku::PreviousChange", false, cx))
            .child(nav("compare-next", IconName::ArrowDown, "cmd.next_change", "ruqoku::NextChange", true, cx))
            .child(
                Button::new("compare-restore")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Undo2)
                    .label(lang.t("compare.restore"))
                    .tooltip(lang.t("compare.restore_detail"))
                    .on_click(cx.listener(|this, _, _, cx| this.restore(cx))),
            )
            .child(close);
        root.child(header).child(div().flex_1().min_h_0().child(r.editor.clone()))
    }
}
