//! The inspector (§4.6): the synopsis and notes, the metadata and the
//! snapshots of the inspected item. The workspace decides what is
//! inspected: the document holding the caret in the active pane, or what
//! is selected in the tree when the tree was used last (SH-9).
//!
//! Synopsis and notes are plain text saved like document text (SH-8).
//! Metadata changes are tree commands, undone from the tree (TR-11).
//! Files are read on the background executor (AR-21).

use std::ops::Range;
use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{IconName, InteractiveElementExt, Selectable, Sizable};
use gpui_kit::{
    AnyElement, AppContext, Context, DragMoveEvent, Empty, Entity, EventEmitter, FocusHandle, InteractiveElement,
    IntoElement,
    MouseButton, MouseUpEvent, ParentElement, PromptLevel, Render, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Task, Window, div, prelude::*, px,
};

use ruqoku_core::i18n;
use ruqoku_core::project::{
    ItemId, ItemKind, MetaChange, SnapshotId, SnapshotInfo, SnapshotKind, StoreError, TextKind, ValueKind,
    display_title,
};
use ruqoku_core::timestamp::Timestamp;
use ruqoku_core::workspace::InspectorTab;
use ruqoku_editor::Translate;

use crate::notices::Notices;
use crate::project::{ProjectEvent, ProjectModel};
use crate::theme::chrome;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InspectorEvent {
    /// The tab or the synopsis's share of its tab changed: saved with the
    /// layout (SH-2).
    Changed,
}

/// The drag of the divider between the synopsis and the notes.
#[derive(Clone)]
struct ResizeShare;

impl Render for ResizeShare {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// Colours keywords are given in turn (MD-4).
const KEYWORD_COLORS: [&str; 8] =
    ["#5B8DEF", "#4FA36B", "#D9534F", "#E8893A", "#8E6FD8", "#D4B23A", "#3AA7B8", "#C2649A"];

pub struct Inspector {
    project: Entity<ProjectModel>,
    notices: Entity<Notices>,
    /// The items inspected; several only from a multi-selection (SH-9).
    items: Vec<ItemId>,
    tab: InspectorTab,
    /// The synopsis's share of the Synopsis tab's height.
    share: f32,
    resizing: bool,
    synopsis: Entity<TextareaState>,
    notes: Entity<TextareaState>,
    /// The item whose synopsis and notes the boxes hold, once read.
    texts_of: Option<ItemId>,
    /// A search match to select in the synopsis or notes once they are
    /// read (SR-3): the item, the text, its line, the range in it, and the
    /// focus that keeps the selection shown.
    reveal: Option<(ItemId, TextKind, usize, Range<usize>, FocusHandle)>,
    /// The match selected last, to select again once its text is laid out.
    revealed: Option<(TextKind, Range<usize>)>,
    reading: Option<Task<()>>,
    keyword: Entity<InputState>,
    snapshot_title: Entity<InputState>,
    /// The inspected document's snapshots, newest first (SN-2), and whose they are.
    snapshots: Vec<SnapshotInfo>,
    snapshots_of: Option<ItemId>,
    listing: Option<Task<()>>,
    /// The project revision the snapshots were listed at.
    listed_at: Option<u64>,
    /// When the inspected item's files last changed (MD-10).
    modified: Option<(ItemId, Option<Timestamp>)>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<InspectorEvent> for Inspector {}

impl Inspector {
    pub fn new(
        project: Entity<ProjectModel>,
        notices: Entity<Notices>,
        tab: InspectorTab,
        share: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let lang = cx.lang();
        let synopsis = cx.new(|cx| TextareaState::new(window, cx).placeholder(lang.t("inspector.synopsis_hint")));
        let notes = cx.new(|cx| TextareaState::new(window, cx).placeholder(lang.t("inspector.notes_hint")));
        let keyword = cx.new(|cx| InputState::new(window, cx).placeholder(lang.t("inspector.add_keyword")));
        let snapshot_title = cx.new(|cx| InputState::new(window, cx).placeholder(lang.t("inspector.snapshot_title")));
        let subs = vec![
            cx.subscribe(&synopsis, |this: &mut Self, input, ev: &InputEvent, cx| match ev {
                InputEvent::Change => this.save_plain(TextKind::Synopsis, cx),
                // Its own focus shows the selection from here on.
                InputEvent::Focus => input.update(cx, |s, cx| s.set_selection_focus(None, cx)),
                _ => {}
            }),
            cx.subscribe(&notes, |this: &mut Self, input, ev: &InputEvent, cx| match ev {
                InputEvent::Change => this.save_plain(TextKind::Notes, cx),
                InputEvent::Focus => input.update(cx, |s, cx| s.set_selection_focus(None, cx)),
                _ => {}
            }),
            cx.subscribe_in(&keyword, window, |this: &mut Self, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { .. } => this.add_typed_keyword(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
            cx.subscribe_in(&snapshot_title, window, |this: &mut Self, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.take_snapshot(window, cx);
                }
            }),
            cx.subscribe_in(&project, window, Self::on_project_event),
            cx.observe_in(&project, window, |this: &mut Self, _, window, cx| {
                // Snapshots taken by a split, a merge or a restore show up (SN-3).
                if this.tab == InspectorTab::Snapshots
                    && this.listed_at.is_some()
                    && this.listed_at != Some(this.project.read(cx).project().revision())
                {
                    this.list_snapshots(window, cx);
                }
                cx.notify();
            }),
        ];
        Inspector {
            project,
            notices,
            items: Vec::new(),
            tab,
            share: if share.is_finite() { share.clamp(0.15, 0.85) } else { 0.4 },
            resizing: false,
            synopsis,
            notes,
            texts_of: None,
            reveal: None,
            revealed: None,
            reading: None,
            keyword,
            snapshot_title,
            snapshots: Vec::new(),
            snapshots_of: None,
            listing: None,
            listed_at: None,
            modified: None,
            _subs: subs,
        }
    }

    pub fn items(&self) -> &[ItemId] {
        &self.items
    }

    pub fn tab(&self) -> InspectorTab {
        self.tab
    }

    pub fn share(&self) -> f32 {
        self.share
    }

    /// The synopsis box, which tests type into.
    pub fn synopsis_input(&self) -> &Entity<TextareaState> {
        &self.synopsis
    }

    /// The one item inspected, when there is one.
    fn one(&self) -> Option<&ItemId> {
        match self.items.as_slice() {
            [one] => Some(one),
            _ => None,
        }
    }

    /// Inspects other items. Their texts, snapshots and dates are read in
    /// the background.
    pub fn set_items(&mut self, items: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        if items == self.items {
            return;
        }
        self.reveal.take_if(|(id, ..)| !items.contains(id));
        self.unreveal(cx);
        self.items = items;
        self.texts_of = None;
        self.reading = None;
        self.modified = None;
        self.snapshots.clear();
        self.snapshots_of = None;
        self.listed_at = None;
        self.load_texts(window, cx);
        self.load_details(window, cx);
        cx.notify();
    }

    pub fn set_tab(&mut self, tab: InspectorTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            self.load_details(window, cx);
            cx.emit(InspectorEvent::Changed);
            cx.notify();
        }
    }

    /// What the tab shown needs: the counts and dates for Metadata, the list
    /// for Snapshots.
    fn load_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.tab {
            InspectorTab::Synopsis => {}
            InspectorTab::Metadata => {
                let members = self.project.read(cx).project().members(&self.items);
                self.project.update(cx, |m, cx| m.ensure_counted(&members, cx));
                self.load_modified(cx);
            }
            InspectorTab::Snapshots => {
                if self.snapshots_of.as_ref() != self.one() {
                    self.list_snapshots(window, cx);
                }
            }
        }
    }

    fn on_project_event(&mut self, _: &Entity<ProjectModel>, ev: &ProjectEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            ProjectEvent::PlainChanged(id, kind, text) if self.texts_of.as_ref() == Some(id) => {
                let input = if *kind == TextKind::Synopsis { &self.synopsis } else { &self.notes };
                if input.read(cx).value().as_ref() != text.as_str() {
                    let t = text.clone();
                    input.update(cx, |s, cx| s.set_value(t, window, cx));
                }
            }
            ProjectEvent::TextChanged(id) if self.one() == Some(id) => {
                self.modified = Some((id.clone(), Some(Timestamp::now())));
                if self.tab != InspectorTab::Synopsis {
                    cx.notify();
                }
            }
            ProjectEvent::Counted => cx.notify(),
            _ => {}
        }
    }

    // ------------------------------------------------------------ synopsis and notes (SH-8)

    /// Reads the synopsis and notes of the one item inspected.
    fn load_texts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        let Some(id) = self.one().filter(|id| p.item(id).is_some_and(|it| it.kind != ItemKind::Root)).cloned() else {
            for input in [self.synopsis.clone(), self.notes.clone()] {
                input.update(cx, |s, cx| s.set_value("", window, cx));
            }
            return;
        };
        let (syn, notes) = (p.plain_file(&id, TextKind::Synopsis), p.plain_file(&id, TextKind::Notes));
        let read = cx.background_spawn(async move { (syn.read(), notes.read()) });
        self.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let (syn, notes) = read.await;
            let _ = this.update_in(cx, |this: &mut Inspector, window, cx| {
                if this.one() != Some(&id) {
                    return;
                }
                match (syn, notes) {
                    (Ok(s), Ok(n)) => {
                        this.synopsis.update(cx, |st, cx| st.set_value(s, window, cx));
                        this.notes.update(cx, |st, cx| st.set_value(n, window, cx));
                        this.texts_of = Some(id);
                        this.apply_reveal(window, cx);
                    }
                    (Err(e), _) | (_, Err(e)) => {
                        let msg = cx.t_args("doc.read_failed", &[("error", &e.message(cx.lang()))]);
                        this.notices.update(cx, |n, cx| n.error(msg, cx));
                    }
                }
                cx.notify();
            });
        }));
    }

    /// Selects a project search match in the synopsis or notes of `id`,
    /// now or once they are read (SR-3). The keyboard focus stays where it
    /// is, so Enter in the search field and F3 go on from there; the
    /// selection is shown while `shown_while` holds the focus.
    pub fn reveal(
        &mut self,
        id: ItemId,
        kind: TextKind,
        line: usize,
        range: Range<usize>,
        shown_while: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reveal = Some((id, kind, line, range, shown_while));
        self.apply_reveal(window, cx);
    }

    fn apply_reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reveal.as_ref().is_none_or(|(id, ..)| self.texts_of.as_ref() != Some(id)) {
            return;
        }
        let Some((_, kind, line, range, shown_while)) = self.reveal.take() else { return };
        self.unreveal(cx);
        let input = if kind == TextKind::Synopsis { &self.synopsis } else { &self.notes };
        let range = input.update(cx, |st, cx| {
            let text = st.value().to_string();
            let at: usize = text.split('\n').take(line).map(|l| l.len() + 1).sum();
            st.set_selected_range(at + range.start..at + range.end, cx);
            st.set_selection_focus(Some(shown_while), cx);
            st.selected_range()
        });
        // A text just read is laid out in the next frame; until then the
        // field scrolls within the text before. The frame after, the match
        // is selected again, which scrolls it into view.
        self.revealed = Some((kind, range));
        cx.on_next_frame(window, |_, window, cx| cx.on_next_frame(window, |this, _, cx| this.settle_reveal(cx)));
    }

    /// Brings the match selected last into view, now that its text is laid
    /// out, unless the writer moved the selection meanwhile. Runs two frames
    /// after the match is selected.
    pub fn settle_reveal(&mut self, cx: &mut Context<Self>) {
        let Some((kind, range)) = self.revealed.take() else { return };
        let input = if kind == TextKind::Synopsis { &self.synopsis } else { &self.notes };
        input.update(cx, |st, cx| {
            if st.selected_range() == range {
                st.set_selected_range(range, cx);
            }
        });
    }

    /// Stops showing a revealed match without the inputs' own focus.
    fn unreveal(&self, cx: &mut Context<Self>) {
        for input in [&self.synopsis, &self.notes] {
            input.update(cx, |s, cx| s.set_selection_focus(None, cx));
        }
    }

    /// Typing in the synopsis or notes is saved like document text (SH-8).
    fn save_plain(&mut self, kind: TextKind, cx: &mut Context<Self>) {
        let Some(id) = self.texts_of.clone() else { return };
        let input = if kind == TextKind::Synopsis { &self.synopsis } else { &self.notes };
        let text = input.read(cx).value().to_string();
        self.project.update(cx, |m, cx| m.save_plain(&id, kind, &text, cx));
        self.modified = Some((id, Some(Timestamp::now())));
    }

    // ------------------------------------------------------------ metadata (§7, SH-9)

    fn set_meta(&mut self, change: MetaChange, cx: &mut Context<Self>) {
        let ids = self.items.clone();
        if ids.is_empty() {
            return;
        }
        match self.project.update(cx, |m, cx| m.command(cx, |p| p.set_meta(&ids, change))) {
            Ok(()) => {
                if let Some(id) = self.one().cloned() {
                    self.modified = Some((id, Some(Timestamp::now())));
                }
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    fn refused(&mut self, e: StoreError, cx: &mut Context<Self>) {
        let msg = cx.t(e.key());
        self.notices.update(cx, |n, cx| n.text(msg, cx));
    }

    /// MD-4: Enter adds the keyword typed, creating it when the project
    /// has none of that name.
    fn add_typed_keyword(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.keyword.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let existing = self.project.read(cx).project().manifest().keywords.iter().find(|k| k.name == name).map(|k| k.id.clone());
        let id = match existing {
            Some(id) => id,
            None => {
                let n = self.project.read(cx).project().manifest().keywords.len();
                let color = KEYWORD_COLORS[n % KEYWORD_COLORS.len()];
                self.project.update(cx, |m, cx| m.add_value(ValueKind::Keyword, &name, color, cx))
            }
        };
        self.add_keyword(id, window, cx);
    }

    fn add_keyword(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.set_meta(MetaChange::AddKeyword(id), cx);
        self.keyword.update(cx, |s, cx| s.set_value("", window, cx));
    }

    /// MD-10: the latest change to any of the item's files.
    fn load_modified(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.one().cloned() else { return };
        if self.modified.as_ref().is_some_and(|(m, _)| *m == id) {
            return;
        }
        let dir = self.project.read(cx).project().item_dir(&id);
        let read = cx.background_spawn(async move { latest_change(&dir) });
        cx.spawn(async move |this, cx| {
            let t = read.await;
            let _ = this.update(cx, |this: &mut Inspector, cx| {
                if this.one() == Some(&id) && this.modified.is_none() {
                    this.modified = Some((id, t));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ snapshots (SN-1 to SN-5)

    /// Lists the snapshots once the writes queued so far are done, so that
    /// one just taken is among them.
    fn list_snapshots(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        self.listed_at = Some(p.revision());
        let Some(id) = self.one().filter(|id| p.is_document(id)).cloned() else {
            self.snapshots.clear();
            self.snapshots_of = None;
            return;
        };
        let (queue, snaps) = (p.queue().clone(), p.snapshots(&id));
        let read = cx.background_spawn(async move {
            let _ = queue.flush(Duration::from_secs(3));
            snaps.list()
        });
        self.listing = Some(cx.spawn_in(window, async move |this, cx| {
            let list = read.await;
            let _ = this.update(cx, |this: &mut Inspector, cx| {
                if this.one() == Some(&id) {
                    this.snapshots = list;
                    this.snapshots_of = Some(id);
                    cx.notify();
                }
            });
        }));
    }

    /// SN-1: a snapshot of the document as it is now, with the title typed, if any.
    fn take_snapshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.one().cloned() else { return };
        if !self.project.read(cx).project().is_document(&id) {
            return;
        }
        let title = self.snapshot_title.read(cx).value().trim().to_string();
        self.snapshot_title.update(cx, |s, cx| s.set_value("", window, cx));
        let open = self.project.read(cx).open_doc(&id).map(|d| d.read(cx).doc().clone());
        let file = self.project.read(cx).project().body_file(&id);
        let read = cx.background_spawn(async move {
            match open {
                Some(d) => Ok(d),
                None => file.read().map(|b| b.doc),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let doc = read.await;
            let _ = this.update_in(cx, |this: &mut Inspector, window, cx| match doc {
                Ok(doc) => {
                    let info =
                        this.project.read(cx).project().take_snapshot(&id, &doc, SnapshotKind::Manual, &title, None);
                    if this.snapshots_of.as_ref() == Some(&id) {
                        this.snapshots.insert(0, info);
                    } else {
                        this.list_snapshots(window, cx);
                    }
                    this.notices.update(cx, |n, cx| n.text(cx.t("snapshot.taken"), cx));
                    cx.notify();
                }
                Err(e) => {
                    let msg = cx.t_args("doc.read_failed", &[("error", &e.message(cx.lang()))]);
                    this.notices.update(cx, |n, cx| n.error(msg, cx));
                }
            });
        })
        .detach();
    }

    /// Lists the snapshots again after a command that took some without
    /// changing any item, such as a replace in project (SN-3).
    pub fn snapshots_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab == InspectorTab::Snapshots && self.listed_at.is_some() {
            self.list_snapshots(window, cx);
        }
    }

    /// A snapshot taken elsewhere (the tree, a key): listed if it is of the
    /// document shown.
    pub fn snapshot_taken(&mut self, id: &ItemId, info: SnapshotInfo, cx: &mut Context<Self>) {
        if self.snapshots_of.as_ref() == Some(id) {
            self.snapshots.insert(0, info);
            cx.notify();
        }
    }

    /// SN-5: the snapshot's text replaces the document's, after an automatic
    /// snapshot of the text now. Undoable from the tree.
    fn restore_snapshot(&mut self, snap: SnapshotId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.one().cloned() else { return };
        let p = self.project.read(cx).project();
        let snaps = p.snapshots(&id);
        let open = self.project.read(cx).open_doc(&id).map(|d| d.read(cx).doc().clone());
        let file = p.body_file(&id);
        let read = cx.background_spawn(async move {
            let current = match open {
                Some(d) => d,
                None => file.read()?.doc,
            };
            Ok::<_, ruqoku_core::project::ReadError>((current, snaps.read(&snap)?))
        });
        cx.spawn_in(window, async move |this, cx| {
            let r = read.await;
            let _ = this.update_in(cx, |this: &mut Inspector, window, cx| {
                let (current, snapshot) = match r {
                    Ok(t) => t,
                    Err(e) => {
                        let msg = cx.t_args("doc.read_failed", &[("error", &e.message(cx.lang()))]);
                        this.notices.update(cx, |n, cx| n.error(msg, cx));
                        return;
                    }
                };
                // The open text may have changed during the read: that one is kept.
                let current = this.project.read(cx).open_doc(&id).map(|d| d.read(cx).doc().clone()).unwrap_or(current);
                let r = this.project.update(cx, |m, cx| {
                    let r = m.command(cx, |p| p.restore_snapshot(&id, &current, snapshot));
                    if let Ok(o) = &r {
                        m.apply_texts(&o.texts, cx);
                    }
                    r
                });
                match r {
                    Ok(_) => {
                        this.notices.update(cx, |n, cx| n.text(cx.t("snapshot.restored"), cx));
                        this.list_snapshots(window, cx);
                    }
                    Err(e) => this.refused(e, cx),
                }
            });
        })
        .detach();
    }

    /// Deletes a snapshot after the writer confirms.
    fn delete_snapshot(&mut self, snap: SnapshotId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.one().cloned() else { return };
        let lang = cx.lang();
        let answers = [lang.t("inspector.delete"), lang.t("common.cancel")];
        let answers: Vec<&str> = answers.iter().map(String::as_str).collect();
        let rx = window.prompt(PromptLevel::Warning, &lang.t("inspector.delete_snapshot"), None, &answers, cx);
        cx.spawn(async move |this, cx| {
            if let Ok(0) = rx.await {
                let _ = this.update(cx, |this: &mut Inspector, cx| {
                    this.project.read(cx).project().delete_snapshot(&id, &snap);
                    this.snapshots.retain(|s| s.id != snap);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    // ------------------------------------------------------------ rendering

    fn drag_divider(&mut self, ev: &DragMoveEvent<ResizeShare>, _: &mut Window, cx: &mut Context<Self>) {
        let b = ev.bounds;
        let r = (ev.event.position.y - b.top()).as_f32() / b.size.height.as_f32().max(1.0);
        self.share = r.clamp(0.15, 0.85);
        self.resizing = true;
        cx.notify();
    }

    fn end_divider(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.resizing) {
            cx.emit(InspectorEvent::Changed);
        }
    }

    fn render_synopsis(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let p = self.project.read(cx).project();
        let usable = self.one().and_then(|id| p.item(id)).is_some_and(|it| it.kind != ItemKind::Root);
        if !usable {
            let msg = if self.items.len() > 1 { lang.t("inspector.several") } else { lang.t("inspector.nothing") };
            return note(msg, &c);
        }
        let ready = self.texts_of.is_some();
        let label = |s: String| div().text_xs().text_color(c.muted).child(s);
        div()
            .id("inspector-synopsis")
            .size_full()
            .flex()
            .flex_col()
            .p_2()
            .gap_1()
            .on_drag_move(cx.listener(Self::drag_divider))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::end_divider))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::end_divider))
            .child(label(lang.t("inspector.synopsis")))
            .child(
                div()
                    .h(gpui_kit::relative(self.share))
                    .min_h(px(60.0))
                    .child(Textarea::new(&self.synopsis).h_full().readonly(!ready)),
            )
            .child(
                div()
                    .id("inspector-divider")
                    .h(px(8.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .cursor_row_resize()
                    .child(div().h(px(1.0)).w_full().bg(c.border))
                    .on_drag(ResizeShare, |d, _, _, cx| cx.new(|_| d.clone()))
                    .on_double_click(cx.listener(|this, _, _, cx| {
                        this.share = 0.4;
                        cx.emit(InspectorEvent::Changed);
                        cx.notify();
                    })),
            )
            .child(label(lang.t("inspector.notes")))
            .child(div().flex_1().min_h(px(60.0)).child(Textarea::new(&self.notes).h_full().readonly(!ready)))
            .into_any_element()
    }

    fn render_metadata(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let c = chrome(cx);
        if self.items.is_empty() {
            return note(lang.t("inspector.nothing"), &c);
        }
        let model = self.project.read(cx);
        let p = model.project();
        let items: Vec<_> = self.items.iter().filter_map(|id| p.item(id)).cloned().collect();
        if items.is_empty() || items.iter().any(|it| it.kind == ItemKind::Root) {
            return note(lang.t("inspector.no_metadata"), &c);
        }
        let m = p.manifest().clone();
        let mixed = lang.t("meta.mixed");
        let none = lang.t("meta.none");
        // Shared values, or None when they differ (SH-9).
        let shared = |f: &dyn Fn(&ruqoku_core::project::Item) -> Option<String>| {
            let first = f(&items[0]);
            items.iter().all(|it| f(it) == first).then_some(first)
        };
        let label_now = shared(&|it| it.label.clone());
        let status_now = shared(&|it| it.status.clone());
        let label_text = match &label_now {
            None => mixed.clone(),
            Some(None) => none.clone(),
            Some(Some(l)) => m.label(l).map(|l| l.name.clone()).unwrap_or_else(|| none.clone()),
        };
        let status_text = match &status_now {
            None => mixed.clone(),
            Some(None) => none.clone(),
            Some(Some(s)) => m.status(s).map(|s| s.name.clone()).unwrap_or_else(|| none.clone()),
        };
        let weak = cx.entity().downgrade();
        let (w1, labels, none1) = (weak.clone(), m.labels.clone(), none.clone());
        let label_menu = Button::new("insp-label").ghost().small().label(label_text).dropdown_menu(move |menu, _, _| {
            let w = w1.clone();
            let mut menu = menu.item(PopupMenuItem::new(none1.clone()).on_click(move |_, _, cx| {
                let _ = w.update(cx, |i, cx| i.set_meta(MetaChange::Label(None), cx));
            }));
            for l in &labels {
                let (w, id) = (w1.clone(), l.id.clone());
                menu = menu.item(PopupMenuItem::new(l.name.clone()).on_click(move |_, _, cx| {
                    let _ = w.update(cx, |i, cx| i.set_meta(MetaChange::Label(Some(id.clone())), cx));
                }));
            }
            menu
        });
        let (w2, statuses, none2) = (weak.clone(), m.statuses.clone(), none.clone());
        let status_menu = Button::new("insp-status").ghost().small().label(status_text).dropdown_menu(move |menu, _, _| {
            let w = w2.clone();
            let mut menu = menu.item(PopupMenuItem::new(none2.clone()).on_click(move |_, _, cx| {
                let _ = w.update(cx, |i, cx| i.set_meta(MetaChange::Status(None), cx));
            }));
            for s in &statuses {
                let (w, id) = (w2.clone(), s.id.clone());
                menu = menu.item(PopupMenuItem::new(s.name.clone()).on_click(move |_, _, cx| {
                    let _ = w.update(cx, |i, cx| i.set_meta(MetaChange::Status(Some(id.clone())), cx));
                }));
            }
            menu
        });
        // Keywords every item has; a note when some have others (SH-9).
        let common: Vec<String> =
            items[0].keywords.iter().filter(|k| items.iter().all(|it| it.keywords.contains(k))).cloned().collect();
        let some_differ = items.iter().any(|it| it.keywords.iter().any(|k| !common.contains(k)));
        let mut chips = div().flex().flex_wrap().gap_1();
        for k in &common {
            let Some(kw) = m.keyword(k) else { continue };
            let color = parse_hex(&kw.color).unwrap_or(c.muted);
            let id = k.clone();
            chips = chips.child(
                div()
                    .id(SharedString::from(format!("kw-{k}")))
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .rounded(px(10.0))
                    .border_1()
                    .border_color(color)
                    .text_xs()
                    .child(kw.name.clone())
                    .child(
                        Button::new(SharedString::from(format!("kw-x-{k}")))
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .tooltip(lang.t("inspector.remove_keyword"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_meta(MetaChange::RemoveKeyword(id.clone()), cx)
                            })),
                    ),
            );
        }
        if some_differ {
            chips = chips.child(div().text_xs().text_color(c.muted).child(mixed.clone()));
        }
        // MD-4: typing suggests the project's keywords.
        let typed = self.keyword.read(cx).value().trim().to_lowercase();
        let suggestions: Vec<(String, String)> = if typed.is_empty() {
            Vec::new()
        } else {
            m.keywords
                .iter()
                .filter(|k| !common.contains(&k.id) && k.name.to_lowercase().contains(&typed))
                .take(6)
                .map(|k| (k.id.clone(), k.name.clone()))
                .collect()
        };
        let mut suggest = div().flex().flex_wrap().gap_1();
        for (id, name) in suggestions {
            suggest = suggest.child(
                Button::new(SharedString::from(format!("kw-s-{id}")))
                    .ghost()
                    .xsmall()
                    .label(name)
                    .on_click(cx.listener(move |this, _, window, cx| this.add_keyword(id.clone(), window, cx))),
            );
        }
        let include = shared(&|it| Some(it.include_in_export.to_string()));
        let include_on = include.as_ref().is_some_and(|v| v.as_deref() == Some("true"));
        // Counts: the item's own and with its descendants (§4.6).
        let basis = m.primary_count;
        let ids: Vec<ItemId> = self.items.clone();
        let members = p.members(&ids);
        let created = self.one().and_then(|_| items[0].created);
        let modified = self.modified.as_ref().filter(|(id, _)| Some(id) == self.one()).and_then(|(_, t)| *t);
        let mut own = Some(0);
        let mut all = Some(0);
        self.project.update(cx, |model, cx| {
            for id in &ids {
                if model.project().is_document(id) {
                    own = own.zip(model.counts(id, cx)).map(|(a, c)| a + c.primary(basis));
                }
            }
            for id in &members {
                if model.project().is_document(id) {
                    all = all.zip(model.counts(id, cx)).map(|(a, c)| a + c.primary(basis));
                }
            }
        });
        let count = |n: Option<usize>| n.map(|n| lang.format_chars(n)).unwrap_or_else(|| "—".into());
        let row = |name: String, value: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_h(px(28.0))
                .child(div().w(px(96.0)).flex_none().text_xs().text_color(c.muted).child(name))
                .child(div().flex_1().min_w_0().child(value))
        };
        let text = |s: String| div().text_sm().child(s).into_any_element();
        div()
            .id("inspector-metadata")
            .size_full()
            .overflow_y_scroll()
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .child(row(m.label_title.clone(), label_menu.into_any_element()))
            .child(row(m.status_title.clone(), status_menu.into_any_element()))
            .child(row(
                lang.t("inspector.keywords"),
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(chips)
                    .child(Input::new(&self.keyword).xsmall())
                    .child(suggest)
                    .into_any_element(),
            ))
            .child(row(
                lang.t("inspector.include"),
                Checkbox::new("insp-include")
                    .checked(include_on)
                    .when(include.is_none(), |c| c.label(mixed.clone()))
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.set_meta(MetaChange::IncludeInExport(*checked), cx)
                    }))
                    .into_any_element(),
            ))
            .when_some(created, |d, t| d.child(row(lang.t("inspector.created"), text(lang.format_timestamp(t)))))
            .when_some(modified, |d, t| d.child(row(lang.t("inspector.modified"), text(lang.format_timestamp(t)))))
            .child(row(lang.t("inspector.chars_own"), text(count(own))))
            .child(row(lang.t("inspector.chars_all"), text(count(all))))
            .into_any_element()
    }

    fn render_snapshots(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let Some(id) = self.one().filter(|id| self.project.read(cx).project().is_document(id)).cloned() else {
            let msg = if self.items.len() > 1 { lang.t("inspector.several") } else { lang.t("inspector.no_snapshots_here") };
            return note(msg, &c);
        };
        let basis = self.project.read(cx).project().manifest().primary_count;
        let now = self.project.update(cx, |m, cx| m.counts(&id, cx)).map(|c| c.primary(basis));
        let mut list = div().flex().flex_col().gap_1();
        if self.snapshots_of.as_ref() == Some(&id) && self.snapshots.is_empty() {
            list = list.child(div().text_xs().text_color(c.muted).child(lang.t("inspector.no_snapshots")));
        }
        for s in &self.snapshots {
            let title = if !s.title.is_empty() {
                s.title.clone()
            } else if let Some(r) = s.reason {
                lang.t(r.key())
            } else {
                lang.t("inspector.manual_snapshot")
            };
            let when = s.taken.map(|t| lang.format_timestamp(t)).unwrap_or_default();
            let diff = now.map(|n| {
                let d = n as i64 - s.chars as i64;
                match d {
                    0 => lang.t("inspector.same"),
                    d if d > 0 => format!("+{}", i18n::format_int(d as usize)),
                    d => format!("−{}", i18n::format_int(d.unsigned_abs() as usize)),
                }
            });
            let (r_id, d_id) = (s.id.clone(), s.id.clone());
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .p_1()
                    .rounded(px(6.0))
                    .hover(|d| d.bg(c.hover))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(div().text_sm().truncate().child(title))
                            .child(
                                div().text_xs().text_color(c.muted).child(format!(
                                    "{when}　{}{}",
                                    lang.format_chars(s.chars),
                                    diff.map(|d| format!("（{d}）")).unwrap_or_default()
                                )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .child(
                                Button::new(SharedString::from(format!("snap-r-{}", s.id.as_str())))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Undo2)
                                    .tooltip(lang.t("inspector.restore"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.restore_snapshot(r_id.clone(), window, cx)
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("snap-d-{}", s.id.as_str())))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Delete)
                                    .tooltip(lang.t("inspector.delete"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.delete_snapshot(d_id.clone(), window, cx)
                                    })),
                            ),
                    ),
            );
        }
        div()
            .id("inspector-snapshots")
            .size_full()
            .overflow_y_scroll()
            .p_2()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div().flex().gap_1().child(div().flex_1().child(Input::new(&self.snapshot_title).xsmall())).child(
                    Button::new("snap-take")
                        .small()
                        .label(lang.t("cmd.take_snapshot"))
                        .on_click(cx.listener(|this, _, window, cx| this.take_snapshot(window, cx))),
                ),
            )
            .child(list)
            .into_any_element()
    }
}

/// A short message in place of a tab's content.
fn note(msg: String, c: &crate::theme::Chrome) -> AnyElement {
    div().p_3().text_sm().text_color(c.muted).child(msg).into_any_element()
}

/// `#RRGGBB` as a colour.
fn parse_hex(s: &str) -> Option<gpui_kit::Hsla> {
    let v = u32::from_str_radix(s.strip_prefix('#')?, 16).ok()?;
    (s.len() == 7).then(|| gpui_kit::rgb(v).into())
}

/// The latest modification time among an item's files (MD-10).
fn latest_change(dir: &std::path::Path) -> Option<Timestamp> {
    let names = ["item.toml", "text.txt", "synopsis.txt", "notes.txt"];
    names
        .iter()
        .map(|n| PathBuf::from(dir).join(n))
        .filter_map(|p| std::fs::metadata(p).ok()?.modified().ok())
        .max()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| Timestamp::from_unix(d.as_secs() as i64))
}

impl Render for Inspector {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let p = self.project.read(cx).project();
        let heading = match self.items.as_slice() {
            [] => String::new(),
            [one] => p.item(one).map(|it| display_title(it, lang)).unwrap_or_default(),
            many => lang.t_args("pane.n_items", &[("n", &i18n::format_int(many.len()))]),
        };
        let mut tabs = div().flex().items_center().gap_1();
        for t in InspectorTab::ALL {
            tabs = tabs.child(
                Button::new(SharedString::from(format!("insp-tab-{}", t.key())))
                    .ghost()
                    .xsmall()
                    .label(lang.t(t.key()))
                    .selected(self.tab == t)
                    .on_click(cx.listener(move |this, _, window, cx| this.set_tab(t, window, cx))),
            );
        }
        let body = match self.tab {
            InspectorTab::Synopsis => self.render_synopsis(cx),
            InspectorTab::Metadata => self.render_metadata(cx),
            InspectorTab::Snapshots => self.render_snapshots(cx),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(c.sidebar)
            .border_l_1()
            .border_color(c.border)
            .child(
                div()
                    .h(px(34.0))
                    .px_2()
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(c.border)
                    .child(tabs),
            )
            .child(div().px_3().pt_2().text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).truncate().child(heading))
            .child(div().flex_1().min_h_0().child(body))
    }
}
