//! The project window (§4.1): title bar, tree, panes, status bar and notices.
//!
//! The workspace lays these out and connects them: the tree opens documents
//! in the active pane, a notice's "Show" link moves a pane's caret, and the
//! layout is kept for the next open (SH-2, SH-4). Project data lives in the
//! project entity and each pane's view state in the pane, so the workspace
//! owns only the layout.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::resizable::{HandleEdge, resize_handle};
use gpui_kit::component::{IconName, InteractiveElementExt, Selectable, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, Axis, ClipboardItem, Context, DragMoveEvent, Empty, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, MouseButton, MouseUpEvent, ParentElement, Render,
    StatefulInteractiveElement, StyleRefinement, Styled, Subscription, Task, Window, div, prelude::*, px,
};

use ruqoku_core::doc::Document;
use ruqoku_core::export::Profile;
use ruqoku_core::fsx;
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::project::{
    ItemId, ItemKind, MergeInput, Project, SnapshotKind, StoreError, TextKind, WritingMode, display_title,
    title_from_selection,
};
use ruqoku_core::save_queue::{Failure, SaveQueue, SaveStatus};
use ruqoku_core::layout::{self, Layout, Node};
use ruqoku_core::recovery::{self, RecoveredText};
use ruqoku_core::workspace::{PaneState, WindowState, WorkspaceState};
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::context::WORKSPACE;

use crate::actions::*;
use crate::finder::{Finder, FinderEvent, FinderKind};
use crate::notices::{Jump, NoticeEvent, Notices};
use crate::pane::{Pane, PaneEvent};
use crate::placement;
use crate::posting::{self, Chooser, ChooserEvent, Purpose};
use crate::project::{ProjectEvent, ProjectModel};
use crate::theme::{Chrome, chrome};
use crate::tree::{TreeEvent, TreeView};

#[derive(Clone, Debug)]
pub enum WorkspaceEvent {
    OpenSettings,
    /// The writer asked to close the project.
    Close,
}

pub use ruqoku_core::layout::MAX_PANES;

/// The widths the tree can be dragged to (SH-2).
pub const TREE_WIDTHS: (f32, f32) = (160.0, 480.0);

/// The drag of the tree's edge (SH-2). It shows nothing while it moves.
#[derive(Clone)]
struct ResizeTree;

impl Render for ResizeTree {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// The drag of a divider between panes (PN-3), addressed by the split's path.
#[derive(Clone)]
struct ResizeSplit {
    path: layout::Path,
}

impl Render for ResizeSplit {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

struct Slot {
    pane: Entity<Pane>,
    _subs: Vec<Subscription>,
}

pub struct Workspace {
    project: Entity<ProjectModel>,
    /// The layout as last saved (SH-4).
    state: WorkspaceState,
    focus: FocusHandle,
    tree: Entity<TreeView>,
    /// The panes and their splits (PN-1).
    layout: Layout<Slot>,
    /// The active pane's number in reading order (PN-4).
    active: usize,
    /// Texts a crash left for recovery, offered until settled (AS-10).
    recovery: Vec<RecoveredText>,
    finder: Option<(Entity<Finder>, Subscription)>,
    notices: Entity<Notices>,
    chooser: Option<(Entity<Chooser>, Subscription)>,
    save_seen: u64,
    /// Repair kinds the load report has shown (PF-15).
    reported: HashSet<&'static str>,
    /// Failing files saved elsewhere, with a hash of the content saved (AS-6).
    rescued: HashMap<PathBuf, u64>,
    /// The tree's edge is being dragged; its width is saved when it is let go.
    resizing: bool,
    /// Saves the window's place once it has stopped moving.
    window_save: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<WorkspaceEvent> for Workspace {}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Workspace {
    pub fn new(project: Project, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = WorkspaceState::load(&project.workspace_path());
        let project = cx.new(|cx| ProjectModel::new(project, cx));
        let notices = cx.new(|_| Notices::default());
        let tree = cx.new(|cx| TreeView::new(project.clone(), notices.clone(), &state.expanded, cx));
        let subs = vec![
            cx.subscribe_in(&tree, window, Self::on_tree_event),
            cx.subscribe_in(&notices, window, |ws: &mut Self, _, ev: &NoticeEvent, window, cx| match ev {
                NoticeEvent::Show(j) => ws.jump(j.clone(), window, cx),
            }),
            // The title bar shows the project title, the status bar the manuscript count.
            cx.observe(&project, |_, _, cx| cx.notify()),
            cx.subscribe(&project, |ws: &mut Self, _, ev: &ProjectEvent, cx| match ev {
                ProjectEvent::Repaired => ws.load_report(cx),
                ProjectEvent::TextChanged(_) | ProjectEvent::Counted | ProjectEvent::Loaded(..) => cx.notify(),
            }),
            cx.observe_window_bounds(window, |ws: &mut Self, window, cx| ws.window_moved(window, cx)),
        ];
        // SH-4: the panes as they were, each with its document.
        let saved = state.layout().unwrap_or_else(|| Layout::single(PaneState::default()));
        let layout = saved.map_ref(|s| make_slot(&project, &notices, s, window, cx));
        if let Some(e) = cx.try_global::<crate::app::EmergencyWriter>() {
            e.0.register(project.read(cx).project().root(), project.read(cx).queue());
        }
        let mut ws = Workspace {
            project,
            state,
            focus: cx.focus_handle(),
            tree,
            layout,
            active: 0,
            recovery: Vec::new(),
            finder: None,
            notices,
            chooser: None,
            save_seen: u64::MAX,
            reported: HashSet::new(),
            rescued: HashMap::new(),
            resizing: false,
            window_save: None,
            _subs: subs,
        };
        ws.poll_save_state(cx);
        ws.active = ws.state.active_pane.min(ws.layout.count() - 1);
        for (i, s) in saved.panes().iter().enumerate() {
            if let Some(id) = &s.item {
                ws.open_in(i, id, false, window, cx);
            }
        }
        ws.activated(cx);
        ws.restore_focus(window, cx);
        // After the panes, so that the documents they read are in it too.
        ws.load_report(cx);
        // AS-10: texts a crash left, found in the background (AR-21).
        let root = ws.project.read(cx).project().root().to_path_buf();
        let found = cx.background_spawn(async move { recovery::pending(&root) });
        cx.spawn(async move |ws, cx| {
            let found = found.await;
            let _ = ws.update(cx, |ws, cx| {
                ws.recovery = found;
                cx.notify();
            });
        })
        .detach();
        ws
    }

    /// The load report (§19.8): repairs exist in memory only (AS-20). It
    /// is posted at open, and again for kinds found later, when documents
    /// read in the background turn out to need them.
    fn load_report(&mut self, cx: &mut Context<Self>) {
        let lang = cx.lang();
        let reported = &mut self.reported;
        let detail: Vec<(String, Option<Jump>)> = self
            .project
            .read(cx)
            .project()
            .repairs()
            .iter()
            .filter(|r| reported.insert(r.kind.key()))
            .map(|r| (lang.t(r.kind.key()), None))
            .collect();
        if !detail.is_empty() {
            self.notices.update(cx, |n, cx| n.post(lang.t("load.repaired"), detail, false, true, cx));
        }
    }

    /// Re-renders when the save state changes (AS-6).
    fn poll_save_state(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(250)).await;
                let Ok(()) = this.update(cx, |ws: &mut Workspace, cx| {
                    let v = ws.project.read(cx).queue().version();
                    if v != ws.save_seen {
                        ws.save_seen = v;
                        cx.notify();
                    }
                }) else {
                    break;
                };
            }
        })
        .detach();
    }

    // ------------------------------------------------------------ accessors

    pub fn project(&self) -> &Entity<ProjectModel> {
        &self.project
    }

    pub fn tree(&self) -> &Entity<TreeView> {
        &self.tree
    }

    pub fn notices(&self) -> &Entity<Notices> {
        &self.notices
    }

    /// The panes, in reading order.
    pub fn panes(&self) -> Vec<Entity<Pane>> {
        self.layout.panes().iter().map(|s| s.pane.clone()).collect()
    }

    fn pane_at(&self, i: usize) -> Option<Entity<Pane>> {
        self.layout.get(i).map(|s| s.pane.clone())
    }

    /// The pane that tree clicks and commands act on (PN-4).
    pub fn active_pane(&self) -> &Entity<Pane> {
        &self.layout.panes()[self.active.min(self.layout.count() - 1)].pane
    }

    /// The project folder.
    pub fn root(&self, cx: &App) -> PathBuf {
        self.project.read(cx).project().root().to_path_buf()
    }

    pub fn title(&self, cx: &App) -> String {
        self.project.read(cx).project().manifest().title.clone()
    }

    pub fn queue(&self, cx: &App) -> Arc<SaveQueue> {
        self.project.read(cx).queue().clone()
    }

    /// The manuscript count; None while the first count is still running.
    pub fn manuscript_chars(&mut self, cx: &mut App) -> Option<usize> {
        self.project.update(cx, |p, cx| p.manuscript_count(cx))
    }

    // ------------------------------------------------------------ panes (§4.4)

    fn on_pane_event(&mut self, pane: &Entity<Pane>, ev: &PaneEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.layout.panes().iter().position(|s| s.pane == *pane) else { return };
        match ev {
            PaneEvent::Activated => {
                if self.active != i {
                    self.active = i;
                    self.save_state(cx);
                }
                self.activated(cx);
            }
            PaneEvent::Changed => {
                if i == self.active {
                    self.activated(cx);
                }
                self.save_state(cx);
            }
            PaneEvent::SplitRight => self.split(i, layout::Axis::Row, window, cx),
            PaneEvent::SplitDown => self.split(i, layout::Axis::Column, window, cx),
            PaneEvent::Close => self.close_pane(i, window, cx),
        }
    }

    /// Marks the active pane, when there are several, and has the tree follow it.
    fn activated(&mut self, cx: &mut Context<Self>) {
        let (n, active) = (self.layout.count(), self.active);
        for (k, pane) in self.panes().into_iter().enumerate() {
            pane.update(cx, |p, cx| p.arrange(n > 1 && k == active, n < MAX_PANES, n > 1, cx));
        }
        let item = self.active_pane().read(cx).item().cloned();
        self.tree.update(cx, |t, cx| t.set_current(item, cx));
        cx.notify();
    }

    /// Shows a document in a pane (TR-1), at the caret the writer left in it
    /// in that pane (ED-22).
    pub fn open_in(&mut self, i: usize, id: &ItemId, focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.project.read(cx).project().is_document(id) {
            return;
        }
        let Some(pane) = self.pane_at(i) else { return };
        if pane.read(cx).item() != Some(id) && !pane.update(cx, |p, cx| p.open(id, window, cx)) {
            return;
        }
        if focus {
            pane.update(cx, |p, cx| p.focus(window, cx));
        }
    }

    /// PN-1, PN-2: a new pane to the right or below, showing the same
    /// document at the same place. A fifth pane is refused.
    fn split(&mut self, i: usize, axis: layout::Axis, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout.count() >= MAX_PANES {
            return;
        }
        let Some(from) = self.pane_at(i) else { return };
        let state = from.read(cx).state(cx);
        let slot = make_slot(&self.project, &self.notices, &state, window, cx);
        let pane = slot.pane.clone();
        let Ok(j) = self.layout.split(i, axis, slot) else { return };
        if let Some(id) = &state.item {
            pane.update(cx, |p, cx| p.open(id, window, cx));
        }
        self.active = j;
        self.activated(cx);
        pane.update(cx, |p, cx| p.focus(window, cx));
        self.save_state(cx);
    }

    /// PN-7: closes a pane; the last one stays. Its text is already saved.
    fn close_pane(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout.count() <= 1 {
            return;
        }
        let Some(pane) = self.pane_at(i) else { return };
        pane.update(cx, |p, cx| p.commit_composition(window, cx));
        self.layout.remove(i);
        if i < self.active {
            self.active -= 1;
        } else {
            self.active = self.active.min(self.layout.count() - 1);
        }
        self.activated(cx);
        self.restore_focus(window, cx);
        self.save_state(cx);
    }

    /// PN-4: `Mod+Alt+Arrow` moves to the pane next to the active one.
    fn focus_neighbour(&mut self, d: layout::Dir, window: &mut Window, cx: &mut Context<Self>) {
        let Some(j) = self.layout.neighbour(self.active, d) else { return };
        self.active = j;
        self.activated(cx);
        self.restore_focus(window, cx);
        self.save_state(cx);
    }

    /// PN-3: a divider follows the pointer.
    fn drag_divider(
        &mut self,
        path: &layout::Path,
        axis: layout::Axis,
        ev: &DragMoveEvent<ResizeSplit>,
        cx: &mut Context<Self>,
    ) {
        if ev.drag(cx).path != *path {
            return;
        }
        let b = ev.bounds;
        let ratio = match axis {
            layout::Axis::Row => (ev.event.position.x - b.left()).as_f32() / b.size.width.as_f32().max(1.0),
            layout::Axis::Column => (ev.event.position.y - b.top()).as_f32() / b.size.height.as_f32().max(1.0),
        };
        self.layout.set_ratio(path, ratio);
        self.resizing = true;
        cx.notify();
    }

    pub fn commit_compositions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for pane in self.panes() {
            pane.update(cx, |p, cx| p.commit_composition(window, cx));
        }
    }

    /// Focus back where the writer works: the active pane's text, or the tree.
    pub fn restore_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane().clone();
        if pane.read(cx).editor().is_some() {
            pane.update(cx, |p, cx| p.focus(window, cx));
        } else {
            self.tree.read(cx).focus_handle(cx).focus(window, cx);
        }
    }

    pub fn jump(&mut self, j: Jump, window: &mut Window, cx: &mut Context<Self>) {
        self.open_in(self.active, &j.item, true, window, cx);
        let pane = self.active_pane().clone();
        if pane.read(cx).item() == Some(&j.item) {
            pane.update(cx, |p, cx| p.jump(j.pos, cx));
        }
    }

    fn on_tree_event(&mut self, _: &Entity<TreeView>, ev: &TreeEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            TreeEvent::Open { item, focus } => self.open_in(self.active, item, *focus, window, cx),
            TreeEvent::Changed => self.save_state(cx),
        }
    }

    // ------------------------------------------------------------ layout state (SH-2, SH-4)

    pub fn save_state(&mut self, cx: &mut Context<Self>) {
        let app: &App = cx;
        self.state.layout = Some(self.layout.map_ref(|s| s.pane.read(app).state(app)));
        self.state.panes.clear();
        self.state.active_pane = self.active;
        self.state.expanded = self.tree.read(cx).expanded();
        self.project.read(cx).project().save_workspace_state(&self.state);
        // Documents no pane shows are closed, beyond a few (§20.6).
        let shown: HashSet<ItemId> = self.panes().iter().filter_map(|p| p.read(cx).item().cloned()).collect();
        self.project.update(cx, |p, cx| p.retain_docs(&shown, cx));
    }

    /// The window's place as the project left it, or as it is since it
    /// moved (SH-4).
    pub fn window_state(&self) -> Option<WindowState> {
        self.state.window
    }

    /// The window moved, was resized or was maximised. Moving it sends a
    /// stream of these, so its place is saved once it rests.
    fn window_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = placement::state_of(window);
        if self.state.window == Some(now) {
            return;
        }
        self.state.window = Some(now);
        self.window_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            let _ = this.update(cx, |ws: &mut Workspace, cx| ws.save_state(cx));
        }));
    }

    /// The tree's width, as shown (SH-2).
    pub fn tree_width(&self) -> f32 {
        self.state.tree_width.clamp(TREE_WIDTHS.0, TREE_WIDTHS.1)
    }

    /// SH-2: the tree follows its edge while the edge is dragged.
    fn drag_tree_edge(&mut self, ev: &DragMoveEvent<ResizeTree>, _: &mut Window, cx: &mut Context<Self>) {
        let w = (ev.event.position.x - ev.bounds.left()).as_f32().round().clamp(TREE_WIDTHS.0, TREE_WIDTHS.1);
        if w != self.state.tree_width {
            self.state.tree_width = w;
            self.resizing = true;
            cx.notify();
        }
    }

    /// The edge was let go: its width is kept for the next open (SH-2).
    fn end_tree_drag(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.resizing) {
            self.save_state(cx);
        }
    }

    /// A double click on the edge: the width the tree had at first.
    fn reset_tree_width(&mut self, cx: &mut Context<Self>) {
        self.state.tree_width = WorkspaceState::default().tree_width;
        self.save_state(cx);
        cx.notify();
    }

    fn toggle_tree(&mut self, _: &ToggleTree, window: &mut Window, cx: &mut Context<Self>) {
        self.state.tree_visible = !self.state.tree_visible;
        if !self.state.tree_visible {
            let pane = self.active_pane().clone();
            pane.update(cx, |p, cx| p.focus(window, cx));
        }
        self.save_state(cx);
        cx.notify();
    }

    /// TR-3: a new item from anywhere in the window; the tree shows it.
    fn create(&mut self, kind: ItemKind, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane().read(cx);
        let editing = if pane.editor_focused(window, cx) { pane.item().cloned() } else { None };
        self.state.tree_visible = true;
        self.tree.update(cx, |t, cx| t.create(kind, editing, window, cx));
        self.save_state(cx);
        cx.notify();
    }

    fn next_warning(&mut self, _: &NextWarning, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane().clone();
        if pane.read(cx).editor().is_some() {
            pane.update(cx, |p, cx| {
                p.next_warning(cx);
                p.focus(window, cx);
            });
        }
    }

    // ------------------------------------------------------------ documents (§6.6, §9)

    fn refused(&mut self, e: StoreError, cx: &mut Context<Self>) {
        let msg = cx.t(e.key());
        self.notices.update(cx, |n, cx| n.error(msg, cx));
    }

    /// ED-43, ED-44: splits the active pane's document at the caret, or at
    /// the start of the selection using it as the new title. The new
    /// document opens here with the caret at its start, and its title is
    /// ready to rename.
    fn split_document(&mut self, with_title: bool, window: &mut Window, cx: &mut Context<Self>) {
        let lang = cx.lang();
        let pane = self.active_pane().clone();
        pane.update(cx, |p, cx| p.commit_composition(window, cx));
        let (Some(id), Some(sel)) = (pane.read(cx).item().cloned(), pane.read(cx).selection(cx)) else { return };
        let Ok(current) = self.project.read(cx).current_body(&id, cx) else { return };
        let (at, title) = if with_title {
            if sel.is_empty() {
                self.notices.update(cx, |n, cx| n.text(lang.t("split.need_selection"), cx));
                return;
            }
            let (a, b) = (sel.start().pos, sel.end().pos);
            let text: Vec<String> = current.fragment(a..b).into_iter().map(|p| p.text).collect();
            (a, title_from_selection(&text.join("\n")))
        } else {
            let p = self.project.read(cx).project();
            let original = p.item(&id).map(|it| display_title(it, lang)).unwrap_or_default();
            (sel.head.pos, lang.t_args("split.new_title", &[("title", &original)]))
        };
        let r = self.project.update(cx, |m, cx| {
            let r = m.command(cx, |p| p.split(&id, &current, at, &title));
            if let Ok(o) = &r {
                m.apply_texts(&o.texts, cx);
            }
            r
        });
        match r {
            Ok(o) => {
                if let Some(new) = o.subject {
                    self.open_in(self.active, &new, false, window, cx);
                    self.state.tree_visible = true;
                    self.tree.update(cx, |t, cx| t.rename_new(&new, window, cx));
                }
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    /// ED-45: merges the documents selected in the tree, or the active
    /// pane's document with the next one, into the first. The texts are
    /// read in the background (AR-21).
    fn merge_documents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_compositions(window, cx);
        let subject = self.subject(window, cx);
        let plan = match self.project.read(cx).project().merge_plan(&subject) {
            Ok(p) => p,
            Err(e) => return self.refused(e, cx),
        };
        let m = self.project.read(cx);
        let p = m.project();
        let files: Vec<_> = plan
            .iter()
            .map(|id| {
                let body = m.open_doc(id).is_none().then(|| p.body_file(id));
                (body, p.plain_file(id, TextKind::Synopsis), p.plain_file(id, TextKind::Notes))
            })
            .collect();
        let read = cx.background_spawn(async move {
            let mut texts = Vec::new();
            for (body, synopsis, notes) in files {
                let body = match body {
                    Some(f) => Some(f.read().ok()?.doc),
                    None => None,
                };
                texts.push((body, synopsis.read().ok()?, notes.read().ok()?));
            }
            Some(texts)
        });
        cx.spawn_in(window, async move |ws, cx| {
            let texts = read.await;
            let _ = ws.update_in(cx, |ws, window, cx| ws.finish_merge(plan, texts, window, cx));
        })
        .detach();
    }

    /// Merges once the texts are read; open documents give theirs as they
    /// are now.
    fn finish_merge(
        &mut self,
        plan: Vec<ItemId>,
        texts: Option<Vec<(Option<Document>, String, String)>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(texts) = texts else { return self.refused(StoreError::TextUnavailable, cx) };
        // Typing went on during the read: a composition begun meanwhile is part of the text.
        self.commit_compositions(window, cx);
        let mut input = MergeInput::default();
        for (id, (body, synopsis, notes)) in plan.iter().zip(texts) {
            let open = self.project.read(cx).open_doc(id).map(|d| d.read(cx).doc().clone());
            // A document closed meanwhile was not read.
            let Some(body) = open.or(body) else { return self.refused(StoreError::TextUnavailable, cx) };
            input.bodies.push(body);
            input.synopses.push(synopsis);
            input.notes.push(notes);
        }
        let r = self.project.update(cx, |m, cx| {
            let r = m.command(cx, |p| p.merge(&plan, input));
            if let Ok(o) = &r {
                m.apply_texts(&o.texts, cx);
            }
            r
        });
        match r {
            Ok(o) => {
                if let Some(s) = o.subject {
                    self.open_in(self.active, &s, true, window, cx);
                }
                let n = i18n::format_int(plan.len());
                self.notices.update(cx, |nt, cx| nt.text(cx.t_args("merge.done", &[("n", &n)]), cx));
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    /// SN-1: a snapshot of the active pane's document, written at once.
    fn take_snapshot(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.active_pane().read(cx).item().cloned() else { return };
        let m = self.project.read(cx);
        // A document still loading has nothing to keep yet.
        let Some(doc) = m.open_doc(&id).map(|d| d.read(cx).doc().clone()) else { return };
        let title = String::new();
        m.project().take_snapshot(&id, &doc, SnapshotKind::Manual, &title, None);
        self.notices.update(cx, |n, cx| n.text(cx.t("snapshot.taken"), cx));
    }

    // ------------------------------------------------------------ quick open and palette (§4.8)

    fn open_finder(&mut self, kind: FinderKind, window: &mut Window, cx: &mut Context<Self>) {
        let project = self.project.clone();
        let finder = cx.new(|cx| Finder::new(kind, &project, window, cx));
        let sub = cx.subscribe_in(&finder, window, |ws: &mut Self, _, ev: &FinderEvent, window, cx| {
            ws.close_finder(window, cx);
            match ev {
                FinderEvent::Open { item, other_pane } => {
                    let n = ws.layout.count();
                    let i = if *other_pane && n > 1 { (ws.active + 1) % n } else { ws.active };
                    ws.open_in(i, item, true, window, cx);
                }
                FinderEvent::Run(id) => {
                    if let Ok(a) = cx.build_action(id, None) {
                        window.dispatch_action(a, cx);
                    }
                }
                FinderEvent::Dismissed => {}
            }
        });
        self.finder = Some((finder, sub));
        cx.notify();
    }

    fn close_finder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.finder.take().is_some() {
            self.restore_focus(window, cx);
            cx.notify();
        }
    }

    // ------------------------------------------------------------ crash recovery (AS-10)

    /// The item and text a project file is, for a conflict on it.
    fn text_of(&self, path: &std::path::Path, cx: &App) -> Option<(ItemId, TextKind)> {
        let p = self.project.read(cx).project();
        let rel = path.strip_prefix(p.root().join("items")).ok()?;
        let mut parts = rel.iter();
        let id = ItemId::parse(&parts.next()?.to_string_lossy())?;
        let kind = match parts.next()?.to_str()? {
            "text.txt" => TextKind::Body,
            "synopsis.txt" => TextKind::Synopsis,
            "notes.txt" => TextKind::Notes,
            _ => return None,
        };
        Some((id, kind))
    }

    /// AS-12: keep this version of a file another program changed, or
    /// take the one on disk; the version given up becomes a snapshot.
    fn resolve_conflict(&mut self, path: PathBuf, keep_mine: bool, cx: &mut Context<Self>) {
        match self.text_of(&path, cx) {
            Some((id, kind)) => {
                self.project.update(cx, |m, cx| {
                    if let Some(t) = m.project().resolve_conflict(&id, kind, keep_mine) {
                        m.apply_texts(&[(id, kind, t)], cx);
                    }
                });
            }
            // Not a text: metadata keeps this version; the next open reads theirs.
            None => {
                let q = self.queue(cx);
                if keep_mine { q.keep_mine(&path) } else { q.use_theirs(&path) }
            }
        }
        cx.notify();
    }

    fn settle_recovery(&mut self, i: usize, use_it: bool, cx: &mut Context<Self>) {
        if i >= self.recovery.len() {
            return;
        }
        let r = self.recovery.remove(i);
        if use_it {
            self.project.update(cx, |m, cx| {
                let t = m.project().use_recovered(&r);
                m.apply_texts(&[(r.id.clone(), r.kind, t)], cx);
            });
        } else if let Err(e) = recovery::discard(&r) {
            tracing::warn!(error = %e, "could not remove a recovery file");
        }
        cx.notify();
    }

    /// AS-10: texts a crash saved, each with the text on disk beside it.
    fn render_recovery(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.recovery.is_empty() {
            return None;
        }
        let lang = cx.lang();
        let short = |s: &str| -> String {
            let one: String = s.chars().take(200).collect();
            if s.chars().count() > 200 { format!("{one}…") } else { one }
        };
        let mut list = div().flex().flex_col().gap_3();
        for (i, r) in self.recovery.iter().enumerate() {
            let p = self.project.read(cx).project();
            let title = p.item(&r.id).map(|it| display_title(it, lang)).unwrap_or_default();
            let side = |label: String, text: String| {
                div()
                    .flex_1()
                    .min_w_0()
                    .p_2()
                    .rounded_md()
                    .border_1()
                    .border_color(c.border)
                    .child(div().text_xs().text_color(c.muted).child(label))
                    .child(div().text_sm().child(text))
            };
            list = list.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().font_weight(gpui_kit::FontWeight::SEMIBOLD).child(title))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(side(lang.t("recovery.recovered"), short(&r.text)))
                            .child(side(lang.t("recovery.on_disk"), short(&r.on_disk))),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                Button::new(("recovery-use", i))
                                    .primary()
                                    .small()
                                    .label(lang.t("recovery.use"))
                                    .on_click(cx.listener(move |ws, _, _, cx| ws.settle_recovery(i, true, cx))),
                            )
                            .child(
                                Button::new(("recovery-discard", i))
                                    .ghost()
                                    .small()
                                    .label(lang.t("recovery.discard"))
                                    .on_click(cx.listener(move |ws, _, _, cx| ws.settle_recovery(i, false, cx))),
                            ),
                    ),
            );
        }
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui_kit::black().opacity(0.3))
                .child(
                    div()
                        .id("recovery")
                        .w(px(640.0))
                        .max_h(px(560.0))
                        .overflow_y_scroll()
                        .p_4()
                        .rounded_lg()
                        .bg(c.bg)
                        .border_1()
                        .border_color(c.border)
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(div().text_lg().child(lang.t("recovery.title")))
                        .child(div().text_sm().text_color(c.muted).child(lang.t("recovery.explain")))
                        .child(list),
                )
                .into_any_element(),
        )
    }

    // ------------------------------------------------------------ saving and closing

    /// Writes everything pending and waits for the writes on the background
    /// executor, never on the UI thread (AS-5, AR-21).
    fn flush(&self, timeout: Duration, cx: &App) -> Task<Result<(), Vec<Failure>>> {
        let queue = self.queue(cx);
        cx.background_spawn(async move { queue.flush(timeout) })
    }

    /// AS-5: flush now and show "Saved" once the writes are done.
    fn save_now(&mut self, _: &SaveNow, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_compositions(window, cx);
        self.save_state(cx);
        let flush = self.flush(Duration::from_secs(3), cx);
        cx.spawn(async move |this, cx| {
            let r = flush.await;
            let _ = this.update(cx, |ws: &mut Workspace, cx| {
                ws.notices.update(cx, |n, cx| match r {
                    Ok(()) => n.text(cx.t("save.saved"), cx),
                    Err(f) => n.error(failure_text(&f, cx.lang()), cx),
                })
            });
        })
        .detach();
    }

    /// Commits compositions and flushes every pending write (AS-2, AS-8).
    /// The task finishes once each write has been attempted.
    pub fn prepare_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<Result<(), Vec<Failure>>> {
        self.commit_compositions(window, cx);
        self.state.window = Some(placement::state_of(window));
        self.save_state(cx);
        self.flush(Duration::from_secs(5), cx)
    }

    /// AS-6: "Save a copy elsewhere…" for a failing file: documents first,
    /// each until its current text has been saved elsewhere.
    pub fn save_copy_elsewhere(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lang = cx.lang();
        let (path, bytes, name) = {
            let model = self.project.read(cx);
            let p = model.project();
            let queue = p.queue();
            let docs: Vec<(PathBuf, &ItemId)> = model.open_items().map(|id| (p.text_path(id), id)).collect();
            let is_doc = |path: &PathBuf| docs.iter().any(|(t, _)| t == path);
            let failing = queue.failing_paths();
            let ordered = failing.iter().filter(|p| is_doc(p)).chain(failing.iter().filter(|p| !is_doc(p)));
            let candidates: Vec<(PathBuf, Vec<u8>)> =
                ordered.filter_map(|p| queue.pending_bytes(p).map(|b| (p.clone(), b))).collect();
            let pick = candidates.iter().position(|(p, b)| self.rescued.get(p) != Some(&hash(b))).unwrap_or(0);
            let Some((path, bytes)) = candidates.into_iter().nth(pick) else { return };
            let name = docs
                .iter()
                .find(|(t, _)| *t == path)
                .and_then(|(_, id)| p.item(id).map(|it| display_title(it, lang)))
                .unwrap_or_else(|| "text".into());
            (path, bytes, name)
        };
        let dir = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from("."));
        let rx = cx.prompt_for_new_path(&dir, Some(&format!("{name}.txt")));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(p))) = rx.await {
                let r = fsx::write_atomic(&p, &bytes);
                let _ = this.update(cx, |ws: &mut Workspace, cx| {
                    if r.is_ok() {
                        ws.rescued.insert(path, hash(&bytes));
                    }
                    ws.notices.update(cx, |n, cx| match r {
                        Ok(()) => n.text(lang.t_args("save.copy_saved", &[("path", &p.display().to_string())]), cx),
                        Err(e) => n.error(lang.t_args("save.copy_failed", &[("error", &e.to_string())]), cx),
                    });
                });
            }
        })
        .detach();
    }

    // ------------------------------------------------------------ copy for posting and export (§13)

    /// The subject of copy and export (EX-1): the tree selection when the tree
    /// has focus, otherwise the active pane's document.
    fn subject(&self, window: &Window, cx: &App) -> Vec<ItemId> {
        let tree = self.tree.read(cx);
        if tree.focus_handle(cx).contains_focused(window, cx)
            && let Some(s) = tree.selected()
        {
            return vec![s.clone()];
        }
        self.active_pane().read(cx).item().cloned().into_iter().collect()
    }

    fn open_chooser(&mut self, purpose: Purpose, window: &mut Window, cx: &mut Context<Self>) {
        let subject = self.subject(window, cx);
        if subject.is_empty() {
            self.notices.update(cx, |n, cx| n.text(cx.t("copy.nothing"), cx));
            return;
        }
        let anchor = self.active_pane().update(cx, |p, cx| p.caret_anchor(cx));
        let manifest = self.project.read(cx).project().manifest().clone();
        let last = self.state.last_profile;
        let chooser = cx.new(|cx| Chooser::new(purpose, subject, &manifest, last, anchor, cx));
        let sub = cx.subscribe_in(&chooser, window, |ws: &mut Self, _, ev: &ChooserEvent, window, cx| match ev {
            ChooserEvent::Picked { profile, purpose, subject } => {
                let (profile, purpose, subject) = (*profile, *purpose, subject.clone());
                ws.close_chooser(window, cx);
                ws.run_profile(profile, purpose, subject, window, cx);
            }
            ChooserEvent::Dismissed => ws.close_chooser(window, cx),
        });
        chooser.read(cx).focus_handle(cx).focus(window, cx);
        self.chooser = Some((chooser, sub));
        cx.notify();
    }

    fn close_chooser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chooser.take().is_some() {
            self.restore_focus(window, cx);
            cx.notify();
        }
    }

    fn copy_direct(&mut self, profile: Profile, window: &mut Window, cx: &mut Context<Self>) {
        let subject = self.subject(window, cx);
        if subject.is_empty() {
            self.notices.update(cx, |n, cx| n.text(cx.t("copy.nothing"), cx));
            return;
        }
        self.run_profile(profile, Purpose::Copy, subject, window, cx);
    }

    fn run_profile(
        &mut self,
        profile: Profile,
        purpose: Purpose,
        subject: Vec<ItemId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // AS-2: flush before copy and export. Open documents are converted
        // as they are in memory, so nothing here waits for the writes.
        let lang = cx.lang();
        self.commit_compositions(window, cx);
        let model = self.project.read(cx);
        model.queue().flush_soon();
        let converted = match model.documents_of(&subject, cx) {
            Ok(docs) => posting::convert(&docs, profile, purpose, model.project().manifest(), lang),
            Err((id, e)) => {
                let title = model.project().item(&id).map(|it| display_title(it, lang)).unwrap_or_default();
                let msg = lang.t_args("export.read_failed", &[("title", &title), ("error", &e.message(lang))]);
                self.notices.update(cx, |n, cx| n.error(msg, cx));
                return;
            }
        };
        let export_name =
            subject.first().and_then(|s| model.project().item(s)).map(|it| display_title(it, lang)).unwrap_or_default();
        self.state.last_profile = Some(profile);
        self.save_state(cx);
        let pname = lang.t(profile.key());
        let sticky = !converted.detail.is_empty();
        match purpose {
            Purpose::Copy => {
                cx.write_to_clipboard(ClipboardItem::new_string(converted.text));
                let msg =
                    lang.t_args("copy.done", &[("n", &lang.format_chars(converted.chars)), ("profile", &pname)]);
                self.notices.update(cx, |n, cx| n.post(msg, converted.detail, false, sticky, cx));
            }
            Purpose::Export => {
                let name = format!("{}.txt", ruqoku_core::util::sanitize_folder_name(&export_name));
                let dir = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from("."));
                let rx = cx.prompt_for_new_path(&dir, Some(&name));
                let (text, detail) = (converted.text, converted.detail);
                cx.spawn_in(window, async move |this, cx| {
                    if let Ok(Ok(Some(path))) = rx.await {
                        // EX-9: export never changes the project; the file is written atomically.
                        let r = fsx::write_atomic(&path, text.as_bytes());
                        let _ = this.update(cx, |ws: &mut Workspace, cx| {
                            ws.notices.update(cx, |n, cx| match r {
                                Ok(()) => {
                                    let msg = lang.t_args(
                                        "export.done",
                                        &[("path", &path.display().to_string()), ("profile", &pname)],
                                    );
                                    n.post(msg, detail, false, sticky, cx)
                                }
                                Err(e) => n.error(lang.t_args("export.failed", &[("error", &e.to_string())]), cx),
                            })
                        });
                    }
                })
                .detach();
            }
        }
    }

    // ------------------------------------------------------------ rendering

    fn render_title_bar(&mut self, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let title = self.title(cx);
        let tree_visible = self.state.tree_visible;
        gpui_kit::component::TitleBar::new()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).child(lang.t("app.name")))
                    .child(div().text_sm().text_color(c.muted).child(title)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .pr_2()
                    .child(
                        Button::new("tb-tree")
                            .ghost()
                            .small()
                            .icon(IconName::PanelLeft)
                            .selected(tree_visible)
                            .tooltip(lang.t("tree.toggle"))
                            .on_click(cx.listener(|ws, _, window, cx| ws.toggle_tree(&ToggleTree, window, cx))),
                    )
                    .child(
                        Button::new("tb-settings")
                            .ghost()
                            .small()
                            .icon(IconName::Settings)
                            .tooltip(lang.t("settings.title"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkspaceEvent::OpenSettings))),
                    )
                    .child(
                        Button::new("tb-close")
                            .ghost()
                            .small()
                            .icon(IconName::FolderClosed)
                            .tooltip(lang.t("project.close"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkspaceEvent::Close))),
                    ),
            )
            .into_any_element()
    }

    fn render_panes(&self, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        div().flex_1().min_w_0().h_full().flex().child(self.render_node(self.layout.root(), Vec::new(), c, cx)).into_any_element()
    }

    /// A split's two sides with a draggable divider between them (PN-3).
    fn render_node(&self, node: &Node<Slot>, path: layout::Path, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let (axis, ratio, first, second) = match node {
            Node::Pane(s) => return s.pane.clone().into_any_element(),
            Node::Split { axis, ratio, first, second } => (*axis, *ratio, first, second),
        };
        let mut p1 = path.clone();
        p1.push(false);
        let mut p2 = path.clone();
        p2.push(true);
        let a = self.render_node(first, p1, c, cx);
        let b = self.render_node(second, p2, c, cx);
        let row = axis == layout::Axis::Row;
        let id = format!("divider-{}", path.iter().map(|s| if *s { '1' } else { '0' }).collect::<String>());
        let (drag_path, eq_path) = (path.clone(), path.clone());
        let divider = div()
            .id(gpui_kit::SharedString::from(id))
            .flex_none()
            .bg(c.border)
            .when(row, |d| d.w(px(4.0)).h_full().cursor_col_resize())
            .when(!row, |d| d.h(px(4.0)).w_full().cursor_row_resize())
            .on_drag(ResizeSplit { path: path.clone() }, |drag, _, _, cx| cx.new(|_| drag.clone()))
            .on_double_click(cx.listener(move |ws, _, _, cx| {
                ws.layout.set_ratio(&eq_path, 0.5);
                ws.save_state(cx);
                cx.notify();
            }));
        let first_cell = div()
            .flex()
            .flex_none()
            .min_w_0()
            .min_h_0()
            .when(row, |d| d.h_full().w(gpui_kit::relative(ratio)))
            .when(!row, |d| d.w_full().h(gpui_kit::relative(ratio)))
            .child(a);
        let second_cell = div().flex().flex_1().min_w_0().min_h_0().child(b);
        div()
            .size_full()
            .flex()
            .when(!row, |d| d.flex_col())
            .on_drag_move(cx.listener(move |ws, ev: &DragMoveEvent<ResizeSplit>, _, cx| {
                ws.drag_divider(&drag_path, axis, ev, cx)
            }))
            .child(first_cell)
            .child(divider)
            .child(second_cell)
            .into_any_element()
    }

    fn render_status_bar(&mut self, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let (save_text, save_color, failing) = match self.project.read(cx).queue().status() {
            SaveStatus::Saved => (lang.t("save.saved"), c.muted, false),
            SaveStatus::Saving => (lang.t("save.saving"), c.muted, false),
            SaveStatus::Failed(f) => (lang.t_args("save.failed", &[("error", &f.error.message(lang))]), c.danger, true),
            SaveStatus::Conflict(_) => (lang.t("save.conflict"), c.warning, false),
        };
        let conflict = match self.project.read(cx).queue().status() {
            SaveStatus::Conflict(p) => Some(p),
            _ => None,
        };
        let manuscript = match self.manuscript_chars(cx) {
            Some(n) => lang.t_args("status.manuscript", &[("n", &lang.format_chars(n))]),
            None => lang.t("status.counting"),
        };
        let pane = self.active_pane().clone();
        let (item, mode) = {
            let p = pane.read(cx);
            (p.item().cloned(), p.mode(cx))
        };
        let warnings = item.map_or(0, |id| self.project.update(cx, |p, cx| p.warnings(&id, cx)));
        let mut left = div().flex().items_center().gap_4().child(div().text_color(save_color).child(save_text));
        if failing {
            left = left.child(
                div()
                    .id("save-copy")
                    .cursor_pointer()
                    .text_color(c.accent)
                    .child(lang.t("save.copy_elsewhere"))
                    .on_click(cx.listener(|ws, _, window, cx| ws.save_copy_elsewhere(window, cx))),
            );
        }
        if let Some(path) = conflict {
            let theirs = path.clone();
            left = left
                .child(
                    div()
                        .id("conflict-mine")
                        .cursor_pointer()
                        .text_color(c.accent)
                        .child(lang.t("save.keep_mine"))
                        .on_click(cx.listener(move |ws, _, _, cx| ws.resolve_conflict(path.clone(), true, cx))),
                )
                .child(
                    div()
                        .id("conflict-theirs")
                        .cursor_pointer()
                        .text_color(c.accent)
                        .child(lang.t("save.use_theirs"))
                        .on_click(cx.listener(move |ws, _, _, cx| ws.resolve_conflict(theirs.clone(), false, cx))),
                );
        }
        left = left.child(div().child(manuscript));
        if warnings > 0 {
            left = left.child(
                div()
                    .id("status-warnings")
                    .cursor_pointer()
                    .text_color(c.warning)
                    .child(lang.t_args("status.warnings", &[("n", &i18n::format_int(warnings))]))
                    .on_click(cx.listener(|ws, _, window, cx| ws.next_warning(&NextWarning, window, cx))),
            );
        }
        let mut right = div().flex().items_center().gap_4().child(
            div()
                .id("status-lang")
                .cursor_pointer()
                .child(lang.native_name())
                .on_click(cx.listener(|_, _, _, cx| crate::app::toggle_language(cx))),
        );
        if let Some(m) = mode {
            right = right.child(
                div()
                    .id("status-mode")
                    .cursor_pointer()
                    .child(match m {
                        WritingMode::Vertical => lang.t("mode.vertical"),
                        WritingMode::Horizontal => lang.t("mode.horizontal"),
                    })
                    .on_click(cx.listener(move |_, _, _, cx| pane.update(cx, |p, cx| p.toggle_mode(cx)))),
            );
        }
        div()
            .h(px(26.0))
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .border_t_1()
            .border_color(c.border)
            .bg(c.sidebar)
            .text_xs()
            .text_color(c.muted)
            .child(left)
            .child(right)
            .into_any_element()
    }
}

fn make_slot(
    project: &Entity<ProjectModel>,
    notices: &Entity<Notices>,
    state: &PaneState,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Slot {
    let (project, notices) = (project.clone(), notices.clone());
    let pane = cx.new(|cx| Pane::new(project, notices, state, window, cx));
    let subs = vec![cx.subscribe_in(&pane, window, Workspace::on_pane_event)];
    Slot { pane, _subs: subs }
}

fn failure_text(f: &[Failure], lang: Lang) -> String {
    match f.first() {
        Some(x) => lang.t_args("save.failed", &[("error", &x.error.message(lang))]),
        None => lang.t("save.saved"),
    }
}

impl Render for Workspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        let title_bar = self.render_title_bar(&c, cx);
        let tree = self.state.tree_visible.then(|| {
            div()
                .relative()
                .w(px(self.tree_width()))
                .flex_none()
                .h_full()
                .on_drag_move(cx.listener(Self::drag_tree_edge))
                // The tree re-renders only when it is notified, not on every frame of the text.
                .child(self.tree.clone().cached(StyleRefinement::default().size_full()))
                // SH-2: its edge is dragged to resize it; a double click puts it back.
                .child(
                    resize_handle::<ResizeTree, ResizeTree>("tree-edge", Axis::Horizontal)
                        .inside(HandleEdge::Trailing)
                        .on_drag(ResizeTree, |drag, _, _, cx| cx.new(|_| drag.clone()))
                        .on_double_click(cx.listener(|ws, _, _, cx| ws.reset_tree_width(cx))),
                )
        });
        let panes = self.render_panes(&c, cx);
        let recovery = self.render_recovery(&c, cx);
        let finder = self.finder.as_ref().map(|(f, _)| f.clone());
        let status = self.render_status_bar(&c, cx);
        let chooser = self.chooser.as_ref().map(|(ch, _)| ch.clone());
        div()
            .key_context(WORKSPACE)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::save_now))
            .on_action(cx.listener(Self::toggle_tree))
            // PN-1, PN-7: on the active pane, wherever focus is (PN-4).
            .on_action(cx.listener(|ws, _: &SplitRight, window, cx| ws.split(ws.active, layout::Axis::Row, window, cx)))
            .on_action(cx.listener(|ws, _: &SplitDown, window, cx| ws.split(ws.active, layout::Axis::Column, window, cx)))
            .on_action(cx.listener(|ws, _: &ClosePane, window, cx| ws.close_pane(ws.active, window, cx)))
            .on_action(cx.listener(|ws, _: &FocusPaneLeft, w, cx| ws.focus_neighbour(layout::Dir::Left, w, cx)))
            .on_action(cx.listener(|ws, _: &FocusPaneRight, w, cx| ws.focus_neighbour(layout::Dir::Right, w, cx)))
            .on_action(cx.listener(|ws, _: &FocusPaneUp, w, cx| ws.focus_neighbour(layout::Dir::Up, w, cx)))
            .on_action(cx.listener(|ws, _: &FocusPaneDown, w, cx| ws.focus_neighbour(layout::Dir::Down, w, cx)))
            .on_action(cx.listener(|ws, _: &SplitAtCaret, w, cx| ws.split_document(false, w, cx)))
            .on_action(cx.listener(|ws, _: &SplitWithTitle, w, cx| ws.split_document(true, w, cx)))
            .on_action(cx.listener(|ws, _: &Merge, w, cx| ws.merge_documents(w, cx)))
            .on_action(cx.listener(|ws, _: &TakeSnapshot, _, cx| ws.take_snapshot(cx)))
            .on_action(cx.listener(|ws, _: &QuickOpen, w, cx| ws.open_finder(FinderKind::Items, w, cx)))
            .on_action(cx.listener(|ws, _: &CommandPalette, w, cx| ws.open_finder(FinderKind::Commands, w, cx)))
            .on_action(cx.listener(|ws, _: &CopyForPosting, window, cx| ws.open_chooser(Purpose::Copy, window, cx)))
            .on_action(cx.listener(|ws, _: &Export, window, cx| ws.open_chooser(Purpose::Export, window, cx)))
            .on_action(cx.listener(Self::next_warning))
            .on_action(cx.listener(|ws, _: &CopyKakuyomu, window, cx| ws.copy_direct(Profile::Kakuyomu, window, cx)))
            .on_action(cx.listener(|ws, _: &CopyNarou, window, cx| ws.copy_direct(Profile::Narou, window, cx)))
            .on_action(
                cx.listener(|ws, _: &CopyPlainReadings, window, cx| ws.copy_direct(Profile::PlainReadings, window, cx)),
            )
            .on_action(cx.listener(|ws, _: &CopyPlainText, window, cx| ws.copy_direct(Profile::PlainText, window, cx)))
            .on_action(cx.listener(|ws, _: &NewDocument, window, cx| ws.create(ItemKind::Text, window, cx)))
            .on_action(cx.listener(|ws, _: &NewFolder, window, cx| ws.create(ItemKind::Folder, window, cx)))
            .on_action(cx.listener(|ws, _: &DismissNotices, _, cx| ws.notices.update(cx, |n, cx| n.clear(cx))))
            // Wherever the pointer is let go after dragging the tree's edge.
            .on_mouse_up(MouseButton::Left, cx.listener(Self::end_tree_drag))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::end_tree_drag))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(c.bg)
            .text_color(c.fg)
            .child(title_bar)
            .child(div().flex_1().min_h_0().flex().when_some(tree, |d, t| d.child(t)).child(panes))
            .child(status)
            .child(self.notices.clone())
            .when_some(chooser, |d, ch| d.child(ch))
            .when_some(finder, |d, f| d.child(f))
            .when_some(recovery, |d, r| d.child(r))
    }
}

fn hash(b: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.hash(&mut h);
    h.finish()
}
