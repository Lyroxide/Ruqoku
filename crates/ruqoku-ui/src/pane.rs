//! A pane (§3.4, §4.4, §4.5): one subject in one view, with its own caret,
//! selection, scroll position, writing mode and zoom. Panes showing the same
//! document share its buffer through the project, so an edit in one appears
//! in the other at once while each keeps its own caret.
//!
//! The Editor view shows one document. The Continuous view (§6.1) shows the
//! documents of a container or a multi-selection as one text, through the
//! same editor over several sources; it follows the tree, so a move, a split
//! or a trash changes it in place (CV-10).
//!
//! Each pane keeps a navigation history (PN-6) and can be locked against
//! requests from the tree (PN-5). Its header names the subject, whose
//! title can be edited there (§4.5).

mod find;

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{self as text_input, Escape, Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, Icon, IconName, Selectable, Sizable};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, Render, StatefulInteractiveElement, Styled, Subscription, Window, div, prelude::*,
    px,
};

use ruqoku_core::count::{self, Counts};
use ruqoku_core::doc::Pos;
use ruqoku_core::i18n;
use ruqoku_core::nav::{NavEntry, NavHistory};
use ruqoku_core::project::{ItemId, ItemKind, Project, WritingMode, display_title};
use ruqoku_core::workspace::{CaretState, PaneState, ViewKind};
use ruqoku_editor::{DocModel, DocPos, EditorEvent, EditorView, Translate, ViewSelection};

use crate::actions::CloseFind;
use crate::notices::Notices;
use crate::project::{DocState, ProjectEvent, ProjectModel};
use crate::theme::chrome;
use crate::tree::DraggedItems;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaneEvent {
    /// The pane was clicked or took focus: it becomes the active pane (PN-4).
    Activated,
    /// What it shows, its view, the document holding the caret, its writing
    /// mode or its zoom changed: the layout is saved (SH-4).
    Changed,
    /// The writer asked to split it (PN-1).
    SplitRight,
    SplitDown,
    /// The writer asked to close it (PN-7).
    Close,
    /// Items were dragged from the tree and dropped here (TR-7).
    Dropped(Vec<ItemId>),
    /// A boundary title was clicked: its document is selected in the tree (CV-8).
    SelectInTree(ItemId),
    /// A boundary title was double-clicked: that document alone (CV-8).
    OpenAlone(ItemId),
    /// The find bar, opened from project search, went past the last match
    /// or before the first: the next or previous result goes on (SR-4).
    FindBeyond { forward: bool },
}

pub struct Pane {
    project: Entity<ProjectModel>,
    notices: Entity<Notices>,
    focus: FocusHandle,
    /// The document shown, or in the Continuous view the one holding the caret.
    item: Option<ItemId>,
    /// The items the Continuous view stitches together; empty in the Editor view.
    continuous: Vec<ItemId>,
    /// The documents the Continuous view shows or is about to, as last found.
    members: Vec<ItemId>,
    /// The project revision `members` were found at.
    members_at: Option<u64>,
    editor: Option<Entity<EditorView>>,
    /// Documents being read to be shown here (SH-8).
    pending: HashSet<ItemId>,
    /// Members that could not be read, left out of the view.
    unreadable: HashSet<ItemId>,
    /// What to select once the documents arrive (EX-3, SR-4).
    pending_jump: Option<(ItemId, Range<Pos>)>,
    /// The Continuous view's caret and scroll, put back once its documents
    /// arrive (SH-4).
    pending_caret: Option<(ItemId, CaretState)>,
    /// The writing mode chosen in this pane; the project's default until then.
    mode: Option<WritingMode>,
    zoom: f32,
    /// Where this pane left each document it showed in the Editor view (ED-22).
    carets: HashMap<ItemId, CaretState>,
    /// Shows the active-pane accent (PN-4).
    marked: bool,
    /// Whether the layout has room for another pane (PN-2) and more panes
    /// than this one (PN-7).
    can_split: bool,
    can_close: bool,
    /// The find bar (ED-32), while it is open.
    find: Option<find::FindBar>,
    /// Where the pane was before, and where it went back from (PN-6).
    history: NavHistory,
    /// Requests from the tree to open something go to another pane (PN-5).
    locked: bool,
    /// The header's title field, while the subject is renamed there (§4.5).
    title_edit: Option<TitleEdit>,
    editor_subs: Vec<Subscription>,
    _subs: Vec<Subscription>,
}

/// The subject's title being edited in the header (§4.5).
struct TitleEdit {
    item: ItemId,
    input: Entity<InputState>,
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
    /// is given by [`Self::restore`], [`Self::open`] or [`Self::open_continuous`].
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
            // Breadcrumbs and the read-only mark follow the project, and the
            // Continuous view its members (CV-10).
            cx.observe_in(&project, window, |this: &mut Self, _, window, cx| {
                this.project_changed(window, cx);
                cx.notify();
            }),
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
            continuous: Vec::new(),
            members: Vec::new(),
            members_at: None,
            editor: None,
            pending: HashSet::new(),
            unreadable: HashSet::new(),
            pending_jump: None,
            pending_caret: None,
            mode: state.mode,
            zoom: if state.zoom > 0.0 { state.zoom.clamp(0.5, 3.0) } else { 1.0 },
            carets: state.carets.clone(),
            marked: false,
            can_split: true,
            can_close: false,
            find: None,
            history: NavHistory::default(),
            locked: state.locked,
            title_edit: None,
            editor_subs: Vec::new(),
            _subs: subs,
        }
    }

    /// The document shown, or in the Continuous view the one holding the
    /// caret (CV-8).
    pub fn item(&self) -> Option<&ItemId> {
        self.item.as_ref()
    }

    /// The items a Continuous view stitches; empty in the Editor view.
    pub fn continuous(&self) -> &[ItemId] {
        &self.continuous
    }

    pub fn is_continuous(&self) -> bool {
        !self.continuous.is_empty()
    }

    /// The pane's subject when it is one item, and the view it is shown in
    /// (§6): a document in the Editor view, or an item in the Continuous view.
    pub fn subject_view(&self) -> Option<(ItemId, ViewKind)> {
        match self.continuous.as_slice() {
            [] => self.item.clone().map(|id| (id, ViewKind::Editor)),
            [one] => Some((one.clone(), ViewKind::Continuous)),
            _ => None,
        }
    }

    /// The documents the pane shows or is reading to show, which the project
    /// keeps open (§20.6).
    pub fn shown_items(&self) -> Vec<ItemId> {
        if self.is_continuous() { self.members.clone() } else { self.item.iter().cloned().collect() }
    }

    /// Whether the pane shows a document, in either view.
    pub fn shows(&self, id: &ItemId) -> bool {
        if self.is_continuous() { self.members.contains(id) } else { self.item.as_ref() == Some(id) }
    }

    pub fn editor(&self) -> Option<&Entity<EditorView>> {
        self.editor.as_ref()
    }

    /// What the layout saves of the pane (SH-4), and what a split copies
    /// (PN-2). In the Continuous view the caret is kept with its document.
    pub fn state(&self, cx: &App) -> PaneState {
        let mut carets = self.carets.clone();
        carets.extend(self.caret(cx));
        PaneState {
            item: self.item.clone(),
            continuous: self.continuous.clone(),
            mode: self.mode,
            zoom: self.zoom,
            carets,
            locked: self.locked,
        }
    }

    /// Shows what a saved pane showed, in the view it was in (SH-4, PN-2).
    pub fn restore(&mut self, state: &PaneState, window: &mut Window, cx: &mut Context<Self>) {
        if state.continuous.is_empty() {
            if let Some(id) = &state.item {
                self.open(id, window, cx);
            }
            return;
        }
        // That caret belongs to the Continuous view, not to the document alone.
        let caret = state.item.as_ref().and_then(|id| Some((id.clone(), *state.carets.get(id)?)));
        if let Some((id, _)) = &caret {
            self.carets.remove(id);
        }
        self.open_continuous(state.continuous.clone(), window, cx);
        self.caret_once_shown(caret, cx);
    }

    /// Puts the Continuous view's caret back now, or once its documents are read.
    fn caret_once_shown(&mut self, caret: Option<(ItemId, CaretState)>, cx: &mut Context<Self>) {
        match caret {
            Some((id, c)) if self.editor.is_some() => self.place_caret(&id, c, cx),
            c => self.pending_caret = c,
        }
    }

    /// The writing mode of the text shown.
    pub fn mode(&self, cx: &App) -> Option<WritingMode> {
        self.editor.as_ref().map(|e| e.read(cx).mode())
    }

    /// Where the caret and scroll position are, with the document holding
    /// the caret (ED-22).
    pub fn caret(&self, cx: &App) -> Option<(ItemId, CaretState)> {
        let e = self.editor.as_ref()?.read(cx);
        let s = e.selection();
        let id = e.source(s.head.src).read(cx).item().clone();
        Some((id, CaretState { para: s.head.pos.para, off: s.head.pos.off, scroll: e.scroll() }))
    }

    /// Keeps the Editor view's caret for the next time its document is shown here.
    fn remember_caret(&mut self, cx: &App) {
        if !self.is_continuous() {
            let here = self.caret(cx);
            self.carets.extend(here);
        }
    }

    /// Clears what the pane shows, before it shows something else.
    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition(window, cx);
        self.remember_caret(cx);
        self.continuous.clear();
        self.members.clear();
        self.members_at = None;
        self.pending.clear();
        self.unreadable.clear();
        self.pending_jump = None;
        self.pending_caret = None;
        // Leaving keeps a title being typed, as clicking away does.
        self.commit_title(false, window, cx);
        self.project.read(cx).queue().flush_soon();
    }

    /// Shows a document in the Editor view (TR-1) with the caret where the
    /// writer left it in this pane. A document not open yet is read in the
    /// background and shown when it arrives; one that cannot be read leaves
    /// a notice.
    pub fn open(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.leave(|e| e.continuous.is_empty() && e.item.as_ref() == Some(id), cx);
        self.reset(window, cx);
        self.load(id, window, cx);
        true
    }

    /// Shows a document in the Editor view once it is read.
    fn load(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        match self.project.update(cx, |p, cx| p.load_doc(id, cx)) {
            DocState::Ready(model) => self.show(vec![model], window, cx),
            DocState::Loading => {
                self.pending.insert(id.clone());
                self.item = Some(id.clone());
                self.editor = None;
                self.editor_subs.clear();
                cx.emit(PaneEvent::Changed);
                cx.notify();
            }
        }
    }

    /// Shows the documents of a container or a multi-selection as one text
    /// (§6.1), once all of them are read.
    pub fn open_continuous(&mut self, subject: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        self.leave(|e| e.continuous == subject, cx);
        self.reset(window, cx);
        self.show_continuous(subject, window, cx);
    }

    fn show_continuous(&mut self, subject: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        self.continuous = subject;
        self.item = None;
        self.editor = None;
        self.editor_subs.clear();
        self.refresh_members(window, cx);
        cx.emit(PaneEvent::Changed);
        cx.notify();
    }

    /// `Mod+1` (§6): the Editor view of a document becomes the Continuous
    /// view of it and its descendants; the Continuous view becomes the
    /// Editor view of the document holding the caret. The caret stays.
    pub fn toggle_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.item.clone() else { return };
        let at = self.selection(cx).map(|s| s.head.pos);
        if self.is_continuous() {
            self.open(&id, window, cx);
        } else {
            self.open_continuous(vec![id.clone()], window, cx);
        }
        if let Some(p) = at {
            self.jump_to(&id, p, cx);
        }
        self.focus(window, cx);
    }

    // ------------------------------------------------------------ history (PN-6)

    /// Where the pane is: its subject, view, writing mode, caret and
    /// scroll. None when it shows nothing.
    fn here(&self, cx: &App) -> Option<NavEntry> {
        if self.item.is_none() && self.continuous.is_empty() {
            return None;
        }
        let (item, caret) = match self.caret(cx) {
            Some((id, c)) => (Some(id), Some(c)),
            None if self.is_continuous() => {
                let pending = self.pending_caret.clone();
                (pending.as_ref().map(|(id, _)| id.clone()).or(self.item.clone()), pending.map(|(_, c)| c))
            }
            None => (self.item.clone(), self.item.as_ref().and_then(|id| self.carets.get(id).copied())),
        };
        Some(NavEntry { item, continuous: self.continuous.clone(), mode: self.mode, caret })
    }

    /// The pane is about to show something else: where it is now can be
    /// gone back to, unless `same` says it is what is coming.
    fn leave(&mut self, same: impl Fn(&NavEntry) -> bool, cx: &App) {
        if let Some(here) = self.here(cx).filter(|h| !same(h)) {
            self.history.push(here);
        }
    }

    pub fn can_go_back(&self) -> bool {
        self.history.can_go_back()
    }

    pub fn can_go_forward(&self) -> bool {
        self.history.can_go_forward()
    }

    /// `Alt+Left` and `Alt+Right` (PN-6): the place before or after this one
    /// in the pane's history, as it was left. Places whose items are gone
    /// are passed over.
    pub fn go(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.here(cx);
        let p = self.project.read(cx).project();
        self.history.retain(|e| still_there(e, p));
        let to = if forward { self.history.forward(here) } else { self.history.back(here) };
        let Some(to) = to else {
            cx.notify();
            return;
        };
        let focused = self.focus.contains_focused(window, cx);
        self.reset(window, cx);
        self.mode = to.mode;
        if to.continuous.is_empty() {
            let Some(id) = to.item else { return };
            if let Some(c) = to.caret {
                self.carets.insert(id.clone(), c);
            }
            self.load(&id, window, cx);
        } else {
            self.show_continuous(to.continuous, window, cx);
            self.caret_once_shown(to.item.zip(to.caret), cx);
        }
        if focused {
            self.focus(window, cx);
        }
        cx.notify();
    }

    /// `Alt+PageUp` and `Alt+PageDown` (§16.2): the Continuous view's caret
    /// goes to the start of the document before or after the one holding
    /// it; the Editor view shows the document before or after its own in
    /// tree order, under the same root.
    pub fn step_document(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.item.clone() else { return };
        if self.is_continuous() {
            let shown = self.source_items(cx);
            let Some(i) = shown.iter().position(|s| *s == id) else { return };
            let to = if forward { shown.get(i + 1) } else { i.checked_sub(1).and_then(|j| shown.get(j)) };
            if let Some(to) = to.cloned() {
                self.reveal(&to, cx);
            }
            return;
        }
        let Some(to) = self.project.read(cx).project().adjacent_document(&id, forward) else { return };
        let focused = self.focus.contains_focused(window, cx);
        self.open(&to, window, cx);
        if focused {
            self.focus(window, cx);
        }
    }

    // ------------------------------------------------------------ lock (PN-5)

    pub fn is_locked(&self) -> bool {
        self.locked
    }

    pub fn set_locked(&mut self, locked: bool, cx: &mut Context<Self>) {
        if self.locked != locked {
            self.locked = locked;
            cx.emit(PaneEvent::Changed);
            cx.notify();
        }
    }

    // ------------------------------------------------------------ title (§4.5)

    /// The item whose title the header can edit: the document shown, or
    /// the one item the Continuous view stitches. A fixed root keeps its name.
    pub fn titled_item(&self, cx: &App) -> Option<ItemId> {
        let id = match self.continuous.as_slice() {
            [] => self.item.clone()?,
            [one] => one.clone(),
            _ => return None,
        };
        let p = self.project.read(cx).project();
        (p.item(&id).is_some() && !p.is_fixed_root(&id)).then_some(id)
    }

    /// The header's title field, while the title is edited.
    pub fn title_input(&self) -> Option<&Entity<InputState>> {
        self.title_edit.as_ref().map(|t| &t.input)
    }

    /// Turns the last segment of the breadcrumb into a field holding the title.
    pub fn edit_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.titled_item(cx) else { return };
        let Some(title) = self.project.read(cx).project().item(&id).map(|it| it.title.clone()) else { return };
        let placeholder = cx.t("item.untitled");
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(title));
        let subs = vec![cx.subscribe_in(&input, window, |this: &mut Self, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } => this.commit_title(true, window, cx),
            InputEvent::Blur => this.commit_title(false, window, cx),
            _ => {}
        })];
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.title_edit = Some(TitleEdit { item: id, input, _subs: subs });
        cx.notify();
    }

    /// Renames the item to what the field holds; Enter goes back to the text.
    fn commit_title(&mut self, refocus: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.title_edit.take() else { return };
        let new = t.input.read(cx).value().trim().to_string();
        let old = self.project.read(cx).project().item(&t.item).map(|i| i.title.clone());
        if old.is_some_and(|o| o != new)
            && let Err(e) = self.project.update(cx, |p, cx| p.command(cx, |s| s.rename(&t.item, &new)))
        {
            self.notices.update(cx, |n, cx| n.text(cx.t(e.key()), cx));
        }
        if refocus {
            self.focus(window, cx);
        }
        cx.notify();
    }

    fn cancel_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.title_edit.take().is_some() {
            self.focus(window, cx);
            cx.notify();
        }
    }

    fn project_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        if self.is_continuous() {
            if self.members_at != Some(p.revision()) {
                self.refresh_members(window, cx);
            }
        } else if self.item.as_ref().is_some_and(|id| p.item(id).is_none()) {
            // Deleted for good with the trash.
            self.item = None;
            self.editor = None;
            self.editor_subs.clear();
            cx.emit(PaneEvent::Changed);
        }
    }

    /// Brings the Continuous view up to date with its subject: its members
    /// with text, in tree order (CV-1). Once every one is read, the view
    /// changes in place and keeps the caret on its text (CV-10). A folder
    /// with no text of its own is left out, unless it is shown already.
    fn refresh_members(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_continuous() {
            return;
        }
        let (revision, wanted) = {
            let p = self.project.read(cx).project();
            let wanted: Vec<ItemId> =
                p.text_members(&self.continuous).into_iter().filter(|id| !self.unreadable.contains(id)).collect();
            (p.revision(), wanted)
        };
        self.members_at = Some(revision);
        self.members = wanted.clone();
        let mut ready: Vec<(ItemId, Entity<DocModel>)> = Vec::new();
        for id in &wanted {
            match self.project.update(cx, |m, cx| m.load_doc(id, cx)) {
                DocState::Ready(m) => ready.push((id.clone(), m)),
                DocState::Loading => {
                    self.pending.insert(id.clone());
                }
            }
        }
        if !self.pending.is_empty() {
            cx.notify();
            return;
        }
        let shown: HashSet<ItemId> = self.source_items(cx).into_iter().collect();
        let p = self.project.read(cx).project();
        let keep = |id: &ItemId, m: &Entity<DocModel>| {
            p.item(id).is_some_and(|it| it.kind != ItemKind::Folder) || shown.contains(id) || !m.read(cx).doc().is_empty()
        };
        let mut models: Vec<Entity<DocModel>> =
            ready.iter().filter(|(id, m)| keep(id, m)).map(|(_, m)| m.clone()).collect();
        if models.is_empty() {
            // An empty folder alone still takes text (CV-6).
            models.extend(ready.iter().find(|(id, _)| self.continuous.contains(id)).map(|(_, m)| m.clone()));
        }
        if models.is_empty() {
            self.editor = None;
            self.editor_subs.clear();
            if self.item.take().is_some() {
                cx.emit(PaneEvent::Changed);
            }
            cx.notify();
            return;
        }
        match self.editor.clone() {
            Some(e) => {
                let same = {
                    let v = e.read(cx);
                    v.source_count() == models.len()
                        && models.iter().enumerate().all(|(i, m)| v.source(i).entity_id() == m.entity_id())
                };
                if !same {
                    e.update(cx, |e, cx| e.set_sources(models, cx));
                    self.caret_moved(cx);
                }
                if let Some((id, range)) = self.pending_jump.take() {
                    self.select_in(&id, range, cx);
                }
            }
            None => self.show(models, window, cx),
        }
        cx.notify();
    }

    /// The documents the editor shows.
    fn source_items(&self, cx: &App) -> Vec<ItemId> {
        let Some(e) = &self.editor else { return Vec::new() };
        let e = e.read(cx);
        (0..e.source_count()).map(|i| e.source(i).read(cx).item().clone()).collect()
    }

    fn loaded(&mut self, id: &ItemId, error: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.pending.remove(id) {
            return;
        }
        if let Some(e) = error {
            let title = self.project.read(cx).project().item(id).map(|it| display_title(it, cx.lang()));
            let msg = cx.t_args("doc.read_failed", &[("error", e)]);
            let msg = match title {
                Some(t) if self.is_continuous() => format!("{t}: {msg}"),
                _ => msg,
            };
            self.notices.update(cx, |n, cx| n.error(msg, cx));
            if !self.is_continuous() {
                self.pending_jump = None;
                self.item = None;
                cx.emit(PaneEvent::Changed);
                cx.notify();
                return;
            }
            self.unreadable.insert(id.clone());
        }
        let focused = self.focus.contains_focused(window, cx);
        if self.is_continuous() {
            if self.pending.is_empty() {
                self.refresh_members(window, cx);
            }
        } else if let DocState::Ready(model) = self.project.update(cx, |p, cx| p.load_doc(id, cx)) {
            self.show(vec![model], window, cx);
        }
        if focused && self.editor.is_some() {
            self.focus(window, cx);
        }
    }

    /// Shows documents in a new editor: one in the Editor view, at the caret
    /// the writer left in it here, or several in the Continuous view.
    fn show(&mut self, models: Vec<Entity<DocModel>>, window: &mut Window, cx: &mut Context<Self>) {
        self.pending.clear();
        let first = models[0].read(cx).item().clone();
        let caret = if self.is_continuous() { None } else { self.carets.get(&first).copied() };
        let mode = self.mode.unwrap_or(self.project.read(cx).project().manifest().default_mode);
        let zoom = self.zoom;
        let editor = cx.new(|cx| {
            let mut e = EditorView::with_sources(models, mode, window, cx).with_zoom(zoom);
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
                EditorEvent::SelectionChanged => this.caret_moved(cx),
                EditorEvent::HeadingClicked(id) => cx.emit(PaneEvent::SelectInTree(id.clone())),
                EditorEvent::OpenAlone(id) => cx.emit(PaneEvent::OpenAlone(id.clone())),
                // SN-3: Format paragraph indentation over a whole document.
                EditorEvent::Snapshot { item, before, reason } => {
                    this.project.update(cx, |p, cx| p.auto_snapshot(item, before, *reason, cx));
                }
                EditorEvent::Blurred => {}
            }),
            // The header and footer show the caret's document, the count and the selection.
            cx.observe(&editor, |_, _, cx| cx.notify()),
        ];
        self.editor = Some(editor);
        self.item = Some(first);
        self.caret_moved(cx);
        if let Some((id, c)) = self.pending_caret.take() {
            self.place_caret(&id, c, cx);
        }
        // An open find bar searches the new text, but not within a
        // selection of the old one.
        if let Some(bar) = &mut self.find {
            bar.forget_scope();
            self.find_changed(false, cx);
        }
        if let Some((id, range)) = self.pending_jump.take() {
            self.select_in(&id, range, cx);
        }
        cx.emit(PaneEvent::Changed);
        cx.notify();
    }

    /// The tree and the inspector follow the document holding the caret (CV-8).
    fn caret_moved(&mut self, cx: &mut Context<Self>) {
        let Some(e) = &self.editor else { return };
        let id = e.read(cx).caret_source().read(cx).item().clone();
        if self.item.as_ref() != Some(&id) {
            self.item = Some(id);
            cx.emit(PaneEvent::Changed);
        }
    }

    /// The source showing a document.
    fn source_of(&self, id: &ItemId, cx: &App) -> Option<usize> {
        let e = self.editor.as_ref()?.read(cx);
        (0..e.source_count()).find(|&i| e.source(i).read(cx).item() == id)
    }

    /// Puts the Continuous view's caret and scroll back (SH-4).
    fn place_caret(&mut self, id: &ItemId, c: CaretState, cx: &mut Context<Self>) {
        let (Some(src), Some(e)) = (self.source_of(id, cx), self.editor.clone()) else { return };
        e.update(cx, |e, cx| {
            e.set_selection(ViewSelection::caret(DocPos::new(src, Pos::new(c.para, c.off))), cx);
            e.set_scroll(c.scroll);
        });
        self.caret_moved(cx);
    }

    /// The caret's place in the document shown, and the selection.
    pub fn selection(&self, cx: &App) -> Option<ViewSelection> {
        self.editor.as_ref().map(|e| e.read(cx).selection())
    }

    /// Commits a composition in progress and queues the result at once, for
    /// a flush or a switch that follows (AS-8).
    pub fn commit_composition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.editor.clone() else { return };
        if !e.read(cx).is_composing() {
            return;
        }
        let id = e.read(cx).caret_source().read(cx).item().clone();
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

    /// Moves the caret to a place in a document the pane shows, now or once
    /// it is read. False when the pane does not show it.
    pub fn jump_to(&mut self, id: &ItemId, pos: Pos, cx: &mut Context<Self>) -> bool {
        self.select_in(id, pos..pos, cx)
    }

    /// Selects a range of a document the pane shows, now or once it is
    /// read, and scrolls it into view (SR-4). False when the pane does not
    /// show it.
    pub fn select_in(&mut self, id: &ItemId, range: Range<Pos>, cx: &mut Context<Self>) -> bool {
        if let (Some(src), Some(e)) = (self.source_of(id, cx), self.editor.clone()) {
            e.update(cx, |e, cx| {
                if range.is_empty() {
                    e.jump_to(DocPos::new(src, range.start), cx);
                } else {
                    e.select_range(src, range, cx);
                }
            });
            return true;
        }
        if !self.pending.is_empty() && self.shows(id) {
            self.pending_jump = Some((id.clone(), range));
            return true;
        }
        false
    }

    /// CV-9: the caret goes to the start of a document the Continuous view
    /// shows, which scrolls it into view.
    pub fn reveal(&mut self, id: &ItemId, cx: &mut Context<Self>) -> bool {
        self.jump_to(id, Pos::default(), cx)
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

    /// The subject's count, or the selection's (§4.5).
    fn footer_count(&self, cx: &mut Context<Self>) -> String {
        let Some(editor) = self.editor.clone() else { return String::new() };
        let basis = self.project.read(cx).project().manifest().primary_count;
        let lang = cx.lang();
        if editor.read(cx).selection().is_empty() {
            let mut total = 0;
            for id in self.source_items(cx) {
                total += self.project.update(cx, |p, cx| p.counts(&id, cx)).unwrap_or_default().primary(basis);
            }
            return lang.format_chars(total);
        }
        let e = editor.read(cx);
        let mut c = Counts::default();
        for (src, r) in e.selected_ranges(cx) {
            c.add(&count::count_range(e.source(src).read(cx).doc(), r.start, r.end));
        }
        lang.t_args("count.selection_of", &[("n", &lang.format_chars(c.primary(basis)))])
    }

    /// The breadcrumb (§4.5): the path to the document, or to the
    /// Continuous view's subject, as the segments before the last and the last.
    fn crumbs(&self, cx: &App) -> (String, String) {
        let lang = cx.lang();
        let p = self.project.read(cx).project();
        let mut path = match self.continuous.as_slice() {
            [] => self.item.as_ref().map(|id| p.path_titles(id, lang)).unwrap_or_default(),
            [one] => p.path_titles(one, lang),
            many => return (String::new(), lang.t_args("pane.n_items", &[("n", &i18n::format_int(many.len()))])),
        };
        let last = path.pop().unwrap_or_default();
        let before = path.iter().map(|t| format!("{t} / ")).collect();
        (before, last)
    }

    /// The header's left side (§4.5): back and forward, the subject's icon
    /// and breadcrumb, whose last segment is the title to edit, and marks.
    fn render_title(&self, read_only: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let c = chrome(cx);
        let nav = |id: &'static str, icon: IconName, tip: String, enabled: bool, forward: bool, cx: &mut Context<Self>| {
            Button::new(id).ghost().xsmall().icon(icon).disabled(!enabled).tooltip(tip).on_click(cx.listener(
                move |this, _, window, cx| {
                    // Buttons don't take focus, so the pane takes it (PN-4).
                    this.focus(window, cx);
                    this.go(forward, window, cx);
                },
            ))
        };
        let back = nav("pane-back", IconName::ArrowLeft, lang.t("pane.back"), self.can_go_back(), false, cx);
        let forward = nav("pane-forward", IconName::ArrowRight, lang.t("pane.forward"), self.can_go_forward(), true, cx);
        let p = self.project.read(cx).project();
        let text_kind = |id: &ItemId| p.item(id).is_some_and(|it| it.kind == ItemKind::Text);
        let icon = match self.continuous.as_slice() {
            [] if self.item.is_none() => None,
            [] => Some(IconName::FileText),
            [one] if text_kind(one) => Some(IconName::FileText),
            _ => Some(IconName::Folder),
        };
        let (before, last) = self.crumbs(cx);
        let title = match &self.title_edit {
            Some(t) => div()
                .w(px(200.0))
                .min_w(px(60.0))
                // Enter and Esc end the edit, and go no further.
                .on_action(|_: &text_input::Enter, _, _| {})
                .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_title(window, cx)))
                .child(Input::new(&t.input).xsmall())
                .into_any_element(),
            None => {
                let editable = self.titled_item(cx).is_some();
                div()
                    .id("pane-title")
                    .min_w(px(40.0))
                    .max_w(px(320.0))
                    .truncate()
                    .text_color(c.fg)
                    .child(last)
                    .when(editable, |d| {
                        d.cursor_text().on_click(cx.listener(|this, _, window, cx| this.edit_title(window, cx)))
                    })
                    .into_any_element()
            }
        };
        div()
            .flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .text_sm()
            .child(back)
            .child(forward)
            .when_some(icon, |d, icon| d.child(Icon::new(icon).xsmall().text_color(c.muted)))
            .child(div().min_w_0().truncate().text_color(c.muted).child(before))
            .child(title)
            .when(read_only, |d| d.child(div().text_xs().text_color(c.warning).child(lang.t("doc.read_only"))))
            .when(self.locked, |d| d.child(div().text_xs().text_color(c.accent).child(lang.t("pane.locked"))))
    }

    /// The pane menu (§4.5): split right, split down, lock, close.
    fn pane_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let weak = cx.entity().downgrade();
        let (can_split, can_close, locked) = (self.can_split, self.can_close, self.locked);
        let labels =
            [lang.t("pane.split_right"), lang.t("pane.split_down"), lang.t("pane.lock"), lang.t("pane.close")];
        Button::new("pane-menu").ghost().xsmall().icon(IconName::Ellipsis).tooltip(lang.t("pane.menu")).dropdown_menu(
            move |menu, _, _| {
                let emit = |ev: PaneEvent| {
                    let w = weak.clone();
                    move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
                        let _ = w.update(cx, |_, cx| cx.emit(ev.clone()));
                    }
                };
                let w = weak.clone();
                menu.item(PopupMenuItem::new(labels[0].clone()).disabled(!can_split).on_click(emit(PaneEvent::SplitRight)))
                    .item(PopupMenuItem::new(labels[1].clone()).disabled(!can_split).on_click(emit(PaneEvent::SplitDown)))
                    .item(PopupMenuItem::new(labels[2].clone()).checked(locked).on_click(move |_, window, cx| {
                        let _ = w.update(cx, |p, cx| {
                            p.set_locked(!p.locked, cx);
                            p.focus(window, cx);
                        });
                    }))
                    .separator()
                    .item(PopupMenuItem::new(labels[3].clone()).disabled(!can_close).on_click(emit(PaneEvent::Close)))
            },
        )
    }

    /// The view switch (§4.5): Editor and Continuous.
    fn view_switch(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let lang = cx.lang();
        let continuous = self.is_continuous();
        let button = |id: &'static str, label: String, wants: bool, cx: &mut Context<Self>| {
            Button::new(id).ghost().xsmall().label(label).selected(wants == continuous).on_click(cx.listener(
                move |this, _, window, cx| {
                    if this.is_continuous() == wants {
                        this.focus(window, cx);
                    } else {
                        this.toggle_view(window, cx);
                    }
                },
            ))
        };
        div()
            .flex()
            .items_center()
            .child(button("pane-view-editor", lang.t("pane.view_editor"), false, cx))
            .child(button("pane-view-continuous", lang.t("pane.view_continuous"), true, cx))
    }
}

impl Render for Pane {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let accent = c.accent;
        let root = div()
            .track_focus(&self.focus)
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .relative()
            // ED-32: Esc in the text closes the find bar.
            .on_action(cx.listener(|this, _: &CloseFind, window, cx| {
                if this.find_open() {
                    this.close_find(window, cx);
                } else {
                    cx.propagate();
                }
            }))
            // TR-7: items dragged from the tree open here.
            .on_drop(cx.listener(|this, d: &DraggedItems, window, cx| {
                this.focus(window, cx);
                cx.emit(PaneEvent::Dropped(d.items.clone()));
            }))
            .drag_over::<DraggedItems>(move |s, _, _, _| s.border_2().border_color(accent));
        let menu = self.pane_menu(cx);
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
            let message = if !self.pending.is_empty() {
                lang.t("pane.loading")
            } else if self.is_continuous() {
                lang.t("pane.no_text")
            } else {
                lang.t("pane.no_document")
            };
            let title = self.render_title(false, cx);
            return root
                .child(header.child(title).child(div().flex().items_center().gap_1().child(menu)))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(c.surround)
                        .text_color(c.muted)
                        .text_sm()
                        .child(message),
                );
        };
        let (mode, zoom, read_only) = {
            let e = editor.read(cx);
            (e.mode(), e.zoom(), e.caret_source().read(cx).buffer().is_read_only())
        };
        let find = self.render_find(cx);
        let mode_label = match mode {
            WritingMode::Vertical => lang.t("mode.toggle_v"),
            WritingMode::Horizontal => lang.t("mode.toggle_h"),
        };
        let view_switch = self.view_switch(cx);
        let title = self.render_title(read_only, cx);
        let header = header
            .child(title)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(view_switch)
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
                    .child(menu),
            );
        // §4.5: in the Continuous view, how many documents and which holds the caret.
        let where_ = self.is_continuous().then(|| {
            let n = editor.read(cx).source_count();
            let p = self.project.read(cx).project();
            let title = self.item.as_ref().and_then(|id| p.item(id)).map(|it| display_title(it, lang)).unwrap_or_default();
            format!(
                "{}　{}",
                lang.t_args("pane.n_documents", &[("n", &i18n::format_int(n))]),
                lang.t_args("pane.in_document", &[("title", &title)])
            )
        });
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
            .child(
                div()
                    .flex()
                    .gap_4()
                    .min_w_0()
                    .child(div().child(self.footer_count(cx)))
                    .when_some(where_, |d, w| d.child(div().truncate().child(w))),
            )
            .child(
                div().id("pane-zoom").cursor_pointer().child(format!("{}%", (zoom * 100.0).round() as i32)).on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(e) = &this.editor {
                            e.update(cx, |e, cx| e.set_zoom(1.0, cx));
                        }
                    }),
                ),
            );
        root.child(header).children(find).child(div().flex_1().min_h_0().child(editor)).child(footer)
    }
}

/// Whether a place in a pane's history can still be shown (PN-6): its
/// document is still there, or some of what its Continuous view stitched,
/// which is all the place keeps.
fn still_there(e: &mut NavEntry, p: &Project) -> bool {
    if e.continuous.is_empty() {
        return e.item.as_ref().is_some_and(|id| p.item(id).is_some());
    }
    e.continuous.retain(|id| p.item(id).is_some());
    if e.item.as_ref().is_some_and(|id| p.item(id).is_none()) {
        e.item = None;
        e.caret = None;
    }
    !e.continuous.is_empty()
}
