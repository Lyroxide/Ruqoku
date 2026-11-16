//! A pane (§3.4, §4.4, §4.5): one subject in one view, with its own caret,
//! selection, scroll position, writing mode and zoom. Panes showing the same
//! document share its buffer through the project, so an edit in one appears
//! in the other at once while each keeps its own caret.

use std::collections::HashMap;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, IconName, Sizable};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, Render, StatefulInteractiveElement, Styled, Subscription, Window, div, prelude::*,
    px,
};

use ruqoku_core::count::{self, Counts};
use ruqoku_core::doc::Pos;
use ruqoku_core::project::{ItemId, WritingMode};
use ruqoku_core::workspace::{CaretState, PaneState};
use ruqoku_editor::{DocModel, DocPos, EditorEvent, EditorView, Translate, ViewSelection};

use crate::notices::Notices;
use crate::project::{DocState, ProjectEvent, ProjectModel};
use crate::theme::chrome;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneEvent {
    /// The pane was clicked or took focus: it becomes the active pane (PN-4).
    Activated,
    /// What it shows, its writing mode or its zoom changed: the layout is
    /// saved (SH-4).
    Changed,
    /// The writer asked to split it (PN-1).
    SplitRight,
    SplitDown,
    /// The writer asked to close it (PN-7).
    Close,
}

pub struct Pane {
    project: Entity<ProjectModel>,
    notices: Entity<Notices>,
    focus: FocusHandle,
    item: Option<ItemId>,
    editor: Option<Entity<EditorView>>,
    /// The document being read to be shown here (SH-8).
    pending: Option<ItemId>,
    /// Where to put the caret once the pending document arrives (EX-3).
    pending_jump: Option<Pos>,
    /// The writing mode chosen in this pane; the project's default until then.
    mode: Option<WritingMode>,
    zoom: f32,
    /// Where this pane left each document it showed before (ED-22).
    carets: HashMap<ItemId, CaretState>,
    /// Shows the active-pane accent (PN-4).
    marked: bool,
    /// Whether the layout has room for another pane (PN-2) and more panes
    /// than this one (PN-7).
    can_split: bool,
    can_close: bool,
    editor_subs: Vec<Subscription>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<PaneEvent> for Pane {}

impl Focusable for Pane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Pane {
    /// An empty pane with the writing mode and zoom of `state`. What it shows
    /// is given by [`Self::open`].
    pub fn new(
        project: Entity<ProjectModel>,
        notices: Entity<Notices>,
        state: &PaneState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let subs = vec![
            cx.on_focus_in(&focus, window, |_, _, cx| cx.emit(PaneEvent::Activated)),
            // Focus on the pane itself (a click on its header) goes on to its text.
            cx.on_focus(&focus, window, |this: &mut Self, window, cx| {
                if let Some(e) = &this.editor {
                    e.read(cx).focus_handle(cx).focus(window, cx);
                }
            }),
            // Breadcrumbs and the read-only mark follow the project.
            cx.observe(&project, |_, _, cx| cx.notify()),
            cx.subscribe_in(&project, window, |this: &mut Self, _, ev: &ProjectEvent, window, cx| {
                if let ProjectEvent::Loaded(id, error) = ev {
                    this.loaded(id, error.as_deref(), window, cx);
                }
            }),
        ];
        Pane {
            project,
            notices,
            focus,
            item: None,
            editor: None,
            pending: None,
            pending_jump: None,
            mode: state.mode,
            zoom: if state.zoom > 0.0 { state.zoom.clamp(0.5, 3.0) } else { 1.0 },
            carets: state.carets.clone(),
            marked: false,
            can_split: true,
            can_close: false,
            editor_subs: Vec::new(),
            _subs: subs,
        }
    }

    /// The document shown.
    pub fn item(&self) -> Option<&ItemId> {
        self.item.as_ref()
    }

    pub fn editor(&self) -> Option<&Entity<EditorView>> {
        self.editor.as_ref()
    }

    /// What the layout saves of the pane (SH-4), and what a split copies (PN-2).
    pub fn state(&self, cx: &App) -> PaneState {
        let mut carets = self.carets.clone();
        carets.extend(self.caret(cx));
        PaneState { item: self.item.clone(), mode: self.mode, zoom: self.zoom, carets }
    }

    /// The writing mode of the text shown.
    pub fn mode(&self, cx: &App) -> Option<WritingMode> {
        self.editor.as_ref().map(|e| e.read(cx).mode())
    }

    /// Where the caret and scroll position are in the document shown (ED-22).
    pub fn caret(&self, cx: &App) -> Option<(ItemId, CaretState)> {
        let (id, e) = (self.item.clone()?, self.editor.as_ref()?.read(cx));
        let s = e.selection();
        Some((id, CaretState { para: s.head.pos.para, off: s.head.pos.off, scroll: e.scroll() }))
    }

    /// Shows a document (TR-1) with the caret where the writer left it in
    /// this pane. A document not open yet is read in the background and
    /// shown when it arrives; one that cannot be read leaves a notice.
    pub fn open(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.commit_composition(window, cx);
        let here = self.caret(cx);
        self.carets.extend(here);
        self.pending_jump = None;
        let state = self.project.update(cx, |p, cx| {
            p.queue().flush_soon();
            p.load_doc(id, cx)
        });
        match state {
            DocState::Ready(model) => self.show(id, model, window, cx),
            DocState::Loading => {
                self.pending = Some(id.clone());
                self.item = Some(id.clone());
                self.editor = None;
                self.editor_subs.clear();
                cx.emit(PaneEvent::Changed);
                cx.notify();
            }
        }
        true
    }

    fn loaded(&mut self, id: &ItemId, error: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending.as_ref() != Some(id) {
            return;
        }
        self.pending = None;
        if let Some(e) = error {
            self.pending_jump = None;
            let msg = cx.t_args("doc.read_failed", &[("error", e)]);
            self.notices.update(cx, |n, cx| n.error(msg, cx));
            self.item = None;
            cx.emit(PaneEvent::Changed);
            cx.notify();
            return;
        }
        if let DocState::Ready(model) = self.project.update(cx, |p, cx| p.load_doc(id, cx)) {
            let focused = self.focus.contains_focused(window, cx);
            self.show(id, model, window, cx);
            if focused {
                self.focus(window, cx);
            }
        }
    }

    fn show(&mut self, id: &ItemId, model: Entity<DocModel>, window: &mut Window, cx: &mut Context<Self>) {
        self.pending = None;
        let caret = self.carets.get(id).copied();
        let mode = self.mode.unwrap_or(self.project.read(cx).project().manifest().default_mode);
        let zoom = self.zoom;
        let editor = cx.new(|cx| {
            let mut e = EditorView::new(model, mode, window, cx).with_zoom(zoom);
            if let Some(c) = caret {
                e.set_selection(ViewSelection::caret(DocPos::new(0, Pos::new(c.para, c.off))), cx);
                e.set_scroll(c.scroll);
            }
            e
        });
        self.editor_subs = vec![
            cx.subscribe(&editor, |this: &mut Self, _, ev: &EditorEvent, cx| match ev {
                EditorEvent::Hint(s) => this.notices.update(cx, |n, cx| n.text(s.clone(), cx)),
                EditorEvent::ModeChanged(m) => {
                    this.mode = Some(*m);
                    cx.emit(PaneEvent::Changed);
                }
                EditorEvent::ZoomChanged(z) => {
                    this.zoom = *z;
                    cx.emit(PaneEvent::Changed);
                }
                EditorEvent::SelectionChanged | EditorEvent::Blurred => {}
            }),
            // The header and footer show the caret's document, the count and the selection.
            cx.observe(&editor, |_, _, cx| cx.notify()),
        ];
        self.editor = Some(editor);
        self.item = Some(id.clone());
        if let Some(pos) = self.pending_jump.take() {
            self.jump(pos, cx);
        }
        cx.emit(PaneEvent::Changed);
        cx.notify();
    }

    /// The caret's place in the document shown, and the selection.
    pub fn selection(&self, cx: &App) -> Option<ViewSelection> {
        self.editor.as_ref().map(|e| e.read(cx).selection())
    }

    /// Commits a composition in progress and queues the result at once, for
    /// a flush or a switch that follows (AS-8).
    pub fn commit_composition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(e), Some(id)) = (self.editor.clone(), self.item.clone()) else { return };
        if !e.read(cx).is_composing() {
            return;
        }
        e.update(cx, |e, cx| e.commit_composition(window, cx));
        self.project.read(cx).queue_text(&id, cx);
    }

    /// Focuses the text, or the pane when it shows nothing.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        match &self.editor {
            Some(e) => e.read(cx).focus_handle(cx).focus(window, cx),
            None => self.focus.focus(window, cx),
        }
    }

    /// Whether the text has focus.
    pub fn editor_focused(&self, window: &Window, cx: &App) -> bool {
        self.editor.as_ref().is_some_and(|e| e.read(cx).focus_handle(cx).contains_focused(window, cx))
    }

    /// The pane's place in the layout: whether it is marked as the active
    /// pane, and whether it can be split or closed.
    pub fn arrange(&mut self, marked: bool, can_split: bool, can_close: bool, cx: &mut Context<Self>) {
        if (self.marked, self.can_split, self.can_close) != (marked, can_split, can_close) {
            (self.marked, self.can_split, self.can_close) = (marked, can_split, can_close);
            cx.notify();
        }
    }

    pub fn toggle_mode(&mut self, cx: &mut Context<Self>) {
        if let Some(e) = &self.editor {
            e.update(cx, |e, cx| {
                let m = e.mode().toggled();
                e.set_mode(m, cx);
            });
        }
    }

    /// Moves the caret to a place in the document shown.
    pub fn jump(&mut self, pos: Pos, cx: &mut Context<Self>) {
        if let Some(e) = &self.editor {
            e.update(cx, |e, cx| e.jump_to(DocPos::new(0, pos), cx));
        } else if self.pending.is_some() {
            self.pending_jump = Some(pos);
        }
    }

    /// Moves to the next convention warning (TA-13, §4.7).
    pub fn next_warning(&mut self, cx: &mut Context<Self>) {
        if let Some(e) = &self.editor {
            e.update(cx, |e, cx| e.goto_next_warning(cx));
        }
    }

    /// The caret's position in the window, for popovers.
    pub fn caret_anchor(&mut self, cx: &mut Context<Self>) -> Option<Point<Pixels>> {
        self.editor.as_ref()?.update(cx, |e, cx| e.caret_anchor(cx))
    }

    // ------------------------------------------------------------ rendering (§4.5)

    fn footer_count(&self, cx: &mut Context<Self>) -> String {
        let (Some(id), Some(editor)) = (self.item.clone(), self.editor.clone()) else { return String::new() };
        let basis = self.project.read(cx).project().manifest().primary_count;
        if editor.read(cx).selection().is_empty() {
            let c = self.project.update(cx, |p, cx| p.counts(&id, cx)).unwrap_or_default();
            return cx.lang().format_chars(c.primary(basis));
        }
        let e = editor.read(cx);
        let mut c = Counts::default();
        for (src, r) in e.selected_ranges(cx) {
            c.add(&count::count_range(e.source(src).read(cx).doc(), r.start, r.end));
        }
        let lang = cx.lang();
        lang.t_args("count.selection_of", &[("n", &lang.format_chars(c.primary(basis)))])
    }
}

impl Render for Pane {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let root = div().track_focus(&self.focus).flex_1().min_w_0().h_full().flex().flex_col();
        let split = Button::new("pane-split")
            .ghost()
            .xsmall()
            .icon(IconName::PanelRight)
            .disabled(!self.can_split)
            .tooltip(lang.t("pane.split_right"))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(PaneEvent::SplitRight)));
        let split_down = Button::new("pane-split-down")
            .ghost()
            .xsmall()
            .icon(IconName::PanelBottom)
            .disabled(!self.can_split)
            .tooltip(lang.t("pane.split_down"))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(PaneEvent::SplitDown)));
        let close = Button::new("pane-close")
            .ghost()
            .xsmall()
            .icon(IconName::Close)
            .disabled(!self.can_close)
            .tooltip(lang.t("pane.close"))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(PaneEvent::Close)));
        let header = div()
            .h(px(34.0))
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .border_b_1()
            .border_color(c.border)
            .bg(c.bg);
        // PN-4: the active pane's header carries an accent line.
        let root = root.child(div().h(px(2.0)).flex_none().bg(if self.marked { c.accent } else { c.bg }));
        let Some(editor) = self.editor.clone() else {
            return root
                .child(
                    header
                        .child(div())
                        .child(div().flex().items_center().gap_1().child(split).child(split_down).child(close)),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(c.surround)
                        .text_color(c.muted)
                        .text_sm()
                        .child(if self.pending.is_some() { lang.t("pane.loading") } else { lang.t("pane.no_document") }),
                );
        };
        let project = self.project.read(cx).project();
        let crumbs = self.item.as_ref().map(|id| project.path_titles(id, lang).join(" / ")).unwrap_or_default();
        let (mode, zoom, read_only) = {
            let e = editor.read(cx);
            (e.mode(), e.zoom(), e.caret_source().read(cx).buffer().is_read_only())
        };
        let mode_label = match mode {
            WritingMode::Vertical => lang.t("mode.toggle_v"),
            WritingMode::Horizontal => lang.t("mode.toggle_h"),
        };
        let header = header
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(div().text_sm().text_color(c.muted).truncate().child(crumbs))
                    .when(read_only, |d| {
                        d.child(div().text_xs().text_color(c.warning).child(lang.t("doc.read_only")))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new("pane-mode")
                            .ghost()
                            .small()
                            .label(mode_label)
                            .tooltip(lang.t("mode.toggle"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                // Buttons don't take focus, so the pane takes it (PN-4).
                                this.focus(window, cx);
                                this.toggle_mode(cx);
                            })),
                    )
                    .child(split)
                    .child(split_down)
                    .child(close),
            );
        let footer = div()
            .h(px(26.0))
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .border_t_1()
            .border_color(c.border)
            .bg(c.bg)
            .text_xs()
            .text_color(c.muted)
            .child(div().child(self.footer_count(cx)))
            .child(
                div().id("pane-zoom").cursor_pointer().child(format!("{}%", (zoom * 100.0).round() as i32)).on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(e) = &this.editor {
                            e.update(cx, |e, cx| e.set_zoom(1.0, cx));
                        }
                    }),
                ),
            );
        root.child(header).child(div().flex_1().min_h_0().child(editor)).child(footer)
    }
}
