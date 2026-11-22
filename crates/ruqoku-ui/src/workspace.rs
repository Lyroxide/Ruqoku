//! The project window (§4.1): title bar, tree, panes, status bar and notices.
//!
//! The workspace lays these out and connects them: the tree opens documents
//! in the active pane, a notice's "Show" link moves a pane's caret, and the
//! layout is kept for the next open (SH-2, SH-4). Project data lives in the
//! project entity and each pane's view state in the pane, so the workspace
//! owns only the layout.

mod conflicts;
mod documents;
mod find;
mod render;
mod transfer;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::input as text_input;
use gpui_kit::{
    App, AppContext, Context, DragMoveEvent, Empty, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    MouseUpEvent, Render, Subscription, Task, Window,
};

use ruqoku_core::fsx;
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::project::{ItemId, ItemKind, Project, Repair, display_title};
use ruqoku_core::search::{Field, ItemText, Matcher};
use ruqoku_core::save_queue::{Failure, SaveQueue};
use ruqoku_core::layout::{self, Layout, MAX_PANES};
use ruqoku_core::recovery::{self, RecoveredText};
use ruqoku_core::keymap::{Scope, command};
use ruqoku_core::workspace::{INSPECTOR_WIDTHS, PaneState, ViewKind, WindowState, WorkspaceState};
use ruqoku_editor::{EditorConfig, Translate};

use crate::actions::*;
use crate::compare::{Aligned, Comparison};
use crate::finder::{Finder, FinderEvent, FinderKind};
use crate::export_dialog::ExportDialog;
use crate::import_dialog::ImportDialog;
use crate::inspector::{Inspector, InspectorEvent};
use crate::notices::{Jump, NoticeAction, NoticeEvent, Notices};
use crate::pane::{Pane, PaneEvent};
use crate::placement;
use crate::posting::Chooser;
use crate::project::{ProjectEvent, ProjectModel};
use crate::replace_preview::ReplacePreview;
use crate::search::{SearchPanel, SidebarTab};
use crate::snapshot_prompt::SnapshotPrompt;
use crate::tree::{TreeCommand, TreeEvent, TreeView};

#[derive(Clone, Debug)]
pub enum WorkspaceEvent {
    OpenSettings,
    /// The writer asked to close the project.
    Close,
}

/// The widths the tree can be dragged to (SH-2).
pub const TREE_WIDTHS: (f32, f32) = (160.0, 480.0);

/// The drag of the inspector's edge (SH-2).
#[derive(Clone)]
struct ResizeInspector;

impl Render for ResizeInspector {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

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

/// A file another program changed while this window had changes for it,
/// shown beside the version here (AS-12).
struct ConflictCompare {
    path: PathBuf,
    title: String,
    view: Comparison,
}

/// A replace in project waiting for the writer to confirm its preview (SR-5).
struct PendingReplace {
    preview: Entity<ReplacePreview>,
    matcher: Matcher,
    fields: Vec<Field>,
    with: String,
    /// The texts the preview was made from.
    texts: Vec<ItemText>,
    _sub: Subscription,
}

pub struct Workspace {
    project: Entity<ProjectModel>,
    /// The layout as last saved (SH-4).
    state: WorkspaceState,
    focus: FocusHandle,
    tree: Entity<TreeView>,
    /// Project search (§8.2), the sidebar's other tab.
    search: Entity<SearchPanel>,
    /// The title bar's search field (SH-5), and the text last acted on:
    /// the field reports changes also when its text stays the same.
    title_search: Entity<text_input::InputState>,
    title_text: String,
    sidebar: SidebarTab,
    replace: Option<PendingReplace>,
    inspector: Entity<Inspector>,
    /// The tree was used last, so the inspector shows its selection rather
    /// than the active pane's document (SH-9, CV-8).
    inspect_tree: bool,
    /// A project search result matched in its synopsis or notes, which the
    /// inspector shows until the writer moves on, even when the pane shows
    /// a folder's children (SR-4).
    inspect_result: Option<ItemId>,
    /// The panes and their splits (PN-1).
    layout: Layout<Slot>,
    /// The active pane's number in reading order (PN-4).
    active: usize,
    /// Texts a crash left for recovery, each beside the text on disk,
    /// offered until settled (AS-10).
    recovery: Vec<(RecoveredText, Comparison)>,
    /// "Compare" on a file changed outside Ruqoku, while open (AS-12).
    compare: Option<ConflictCompare>,
    finder: Option<(Entity<Finder>, Subscription)>,
    /// "Take snapshot with title" asking for the title (SN-1).
    snapshot_prompt: Option<(Entity<SnapshotPrompt>, Subscription)>,
    /// "Import text files…" asking how to read the files chosen (§13.5),
    /// with the document being edited when it was asked for, which the
    /// documents go after.
    import: Option<(Entity<ImportDialog>, Option<ItemId>, Subscription)>,
    /// "Export…" (§13.3).
    export: Option<(Entity<ExportDialog>, Subscription)>,
    notices: Entity<Notices>,
    chooser: Option<(Entity<Chooser>, Subscription)>,
    save_seen: u64,
    /// Repair kinds the load report has shown (PF-15).
    reported: HashSet<&'static str>,
    /// Failing files saved elsewhere, with a hash of the content saved (AS-6).
    rescued: HashMap<PathBuf, u64>,
    /// An edge or a divider is being dragged; the layout is saved when it is let go.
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
        let tree = cx.new(|cx| TreeView::new(project.clone(), notices.clone(), &state.expanded, window, cx));
        // "Open in ▸" offers the panes as they are when the menu opens (§4.3).
        let this = cx.weak_entity();
        tree.update(cx, |t, _| {
            t.set_panes(Rc::new(move |cx: &App| this.upgrade().map(|ws| ws.read(cx).pane_titles(cx)).unwrap_or_default()))
        });
        let (tab, share) = (state.inspector_tab.unwrap_or_default(), state.synopsis_share);
        let inspector = cx.new(|cx| Inspector::new(project.clone(), notices.clone(), tab, share, window, cx));
        let search = cx.new(|cx| SearchPanel::new(project.clone(), window, cx));
        let hint = cx.t("search.title_hint");
        let title_search = cx.new(|cx| text_input::InputState::new(window, cx).placeholder(hint));
        let tree_focus = tree.read(cx).focus_handle(cx);
        let subs = vec![
            cx.subscribe_in(&title_search, window, |ws: &mut Self, _, ev: &text_input::InputEvent, window, cx| {
                match ev {
                    text_input::InputEvent::Change => ws.title_typed(window, cx),
                    text_input::InputEvent::PressEnter { shift, .. } => {
                        let forward = !*shift;
                        ws.search.update(cx, |s, cx| s.step(forward, cx));
                    }
                    _ => {}
                }
            }),
            cx.subscribe_in(&tree, window, Self::on_tree_event),
            cx.subscribe_in(&search, window, Self::on_search_event),
            cx.on_focus_in(&tree_focus, window, |ws: &mut Self, window, cx| {
                if !ws.inspect_tree {
                    ws.inspect_tree = true;
                    ws.update_inspector(window, cx);
                }
            }),
            cx.subscribe(&inspector, |ws: &mut Self, _, ev: &InspectorEvent, cx| match ev {
                InspectorEvent::Changed => ws.save_state(cx),
            }),
            cx.subscribe_in(&notices, window, |ws: &mut Self, _, ev: &NoticeEvent, window, cx| match ev {
                NoticeEvent::Show(j) => ws.jump(j.clone(), window, cx),
                NoticeEvent::Action(NoticeAction::SaveRepairs) => ws.save_repairs(cx),
                NoticeEvent::Action(NoticeAction::OpenFolder(dir)) => cx.open_with_system(dir),
            }),
            // The title bar shows the project title, the status bar the manuscript count.
            cx.observe(&project, |_, _, cx| cx.notify()),
            cx.subscribe(&project, |ws: &mut Self, _, ev: &ProjectEvent, cx| match ev {
                ProjectEvent::Repaired => ws.load_report(cx),
                ProjectEvent::TextChanged(_) | ProjectEvent::Counted | ProjectEvent::Loaded(..) => cx.notify(),
                ProjectEvent::PlainChanged(..) | ProjectEvent::PlainSaved(_) | ProjectEvent::SnapshotTaken(..) => {}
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
            search,
            title_search,
            title_text: String::new(),
            sidebar: SidebarTab::Tree,
            replace: None,
            inspector,
            inspect_tree: false,
            inspect_result: None,
            layout,
            active: 0,
            recovery: Vec::new(),
            compare: None,
            finder: None,
            snapshot_prompt: None,
            import: None,
            export: None,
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
            if let Some(pane) = ws.pane_at(i) {
                pane.update(cx, |p, cx| p.restore(s, window, cx));
            }
        }
        ws.activated(window, cx);
        ws.restore_focus(window, cx);
        // After the panes, so that the documents they read are in it too.
        ws.load_report(cx);
        // AS-10: texts a crash left, found and set beside the text on disk in the background (AR-21).
        let root = ws.project.read(cx).project().root().to_path_buf();
        let found = cx.background_spawn(async move {
            recovery::pending(&root)
                .into_iter()
                .map(|r| {
                    let aligned = Aligned::new(&r.text, &r.on_disk);
                    (r, aligned)
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |ws, cx| {
            let found = found.await;
            let _ = ws.update(cx, |ws, cx| {
                ws.recovery = found.into_iter().map(|(r, a)| (r, Comparison::new(a))).collect();
                cx.notify();
            });
        })
        .detach();
        ws
    }

    /// The load report (§19.8): repairs exist in memory only (AS-20). It
    /// is posted at open, and again for kinds found later, when documents
    /// read in the background turn out to need them. While a repair is
    /// unsaved it offers "Save repairs".
    fn load_report(&mut self, cx: &mut Context<Self>) {
        let reported = &mut self.reported;
        let kinds: Vec<&'static str> = self
            .project
            .read(cx)
            .project()
            .repairs()
            .iter()
            .map(|r| r.kind.key())
            .filter(|k| reported.insert(*k))
            .collect();
        self.post_repairs("load.repaired", kinds, cx);
    }

    /// The report of what changes made outside Ruqoku needed repaired (AS-20, PF-15).
    fn rescan_report(&mut self, repairs: &[Repair], cx: &mut Context<Self>) {
        let mut kinds: Vec<&'static str> = repairs.iter().map(|r| r.kind.key()).collect();
        kinds.sort();
        kinds.dedup();
        // A later load report does not repeat them.
        self.reported.extend(kinds.iter().copied());
        self.post_repairs("rescan.repaired", kinds, cx);
    }

    fn post_repairs(&mut self, title: &str, kinds: Vec<&'static str>, cx: &mut Context<Self>) {
        if kinds.is_empty() {
            return;
        }
        let lang = cx.lang();
        let detail: Vec<(String, Option<Jump>)> = kinds.into_iter().map(|k| (lang.t(k), None)).collect();
        let action = self.project.read(cx).has_unsaved_repairs().then_some(NoticeAction::SaveRepairs);
        self.notices.update(cx, |n, cx| n.post_with(lang.t(title), detail, false, true, action, cx));
    }

    /// "Save repairs" (AS-20): what was repaired in memory is written.
    fn save_repairs(&mut self, cx: &mut Context<Self>) {
        let n = self.project.update(cx, |m, cx| m.save_repairs(cx));
        if n > 0 {
            let text = cx.t("load.repairs_saved");
            self.notices.update(cx, |no, cx| no.text(text, cx));
        }
    }

    /// Re-renders when the save state changes (AS-6), and takes the changes
    /// made outside Ruqoku that the folder watcher gathered (AS-11).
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
                    ws.check_outside(cx);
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

    pub fn search(&self) -> &Entity<SearchPanel> {
        &self.search
    }

    pub fn title_search(&self) -> &Entity<text_input::InputState> {
        &self.title_search
    }

    /// Quick open or the command palette, while open.
    pub fn finder(&self) -> Option<&Entity<Finder>> {
        self.finder.as_ref().map(|(f, _)| f)
    }

    pub fn import_dialog(&self) -> Option<&Entity<ImportDialog>> {
        self.import.as_ref().map(|(d, ..)| d)
    }

    pub fn export_dialog(&self) -> Option<&Entity<ExportDialog>> {
        self.export.as_ref().map(|(d, _)| d)
    }

    /// What the import dialog was last left at in this project.
    pub fn last_import(&self) -> Option<&ruqoku_core::import::Choice> {
        self.state.last_import.as_ref()
    }

    pub fn snapshot_prompt(&self) -> Option<&Entity<SnapshotPrompt>> {
        self.snapshot_prompt.as_ref().map(|(p, _)| p)
    }

    /// The sidebar tab shown (§4.3).
    pub fn sidebar(&self) -> SidebarTab {
        self.sidebar
    }

    /// The preview of a replace in project, while it waits (SR-5).
    pub fn replace_preview(&self) -> Option<&Entity<ReplacePreview>> {
        self.replace.as_ref().map(|r| &r.preview)
    }

    pub fn inspector(&self) -> &Entity<Inspector> {
        &self.inspector
    }

    /// The panes, in reading order.
    pub fn panes(&self) -> Vec<Entity<Pane>> {
        self.layout.panes().iter().map(|s| s.pane.clone()).collect()
    }

    /// What each pane shows, in reading order, for "Open in ▸" (§4.3).
    pub fn pane_titles(&self, cx: &App) -> Vec<String> {
        let lang = cx.lang();
        let p = self.project.read(cx).project();
        let title = |id: &ItemId| p.item(id).map(|it| display_title(it, lang));
        self.layout
            .panes()
            .iter()
            .map(|s| {
                let pane = s.pane.read(cx);
                match pane.continuous() {
                    [] => pane.item().and_then(title),
                    [one] => title(one),
                    many => Some(lang.t_args("pane.n_items", &[("n", &i18n::format_int(many.len()))])),
                }
                .unwrap_or_else(|| lang.t("tree.pane_empty"))
            })
            .collect()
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
                self.inspect_tree = false;
                self.inspect_result = None;
                if self.active != i {
                    self.active = i;
                    self.save_state(cx);
                }
                self.activated(window, cx);
            }
            PaneEvent::Changed => {
                if i == self.active {
                    // Not another pane being restored or following its caret.
                    self.remember_view(pane, cx);
                    self.activated(window, cx);
                }
                self.save_state(cx);
            }
            PaneEvent::SplitRight => self.split(i, layout::Axis::Row, window, cx),
            PaneEvent::SplitDown => self.split(i, layout::Axis::Column, window, cx),
            PaneEvent::Close => self.close_pane(i, window, cx),
            // TR-7: one document opens alone; a container or several items
            // open in the Continuous view.
            PaneEvent::Dropped(items) => {
                self.active = i;
                match items.as_slice() {
                    [one] => self.open_in(i, one, true, window, cx),
                    many => {
                        pane.update(cx, |p, cx| p.open_continuous(many.to_vec(), window, cx));
                        pane.update(cx, |p, cx| p.focus(window, cx));
                    }
                }
                self.activated(window, cx);
            }
            // CV-8: a boundary title clicked, then double-clicked.
            PaneEvent::SelectInTree(id) => self.tree.update(cx, |t, cx| t.select_and_show(id, cx)),
            PaneEvent::OpenAlone(id) => {
                pane.update(cx, |p, cx| {
                    p.open(id, window, cx);
                    p.focus(window, cx);
                });
            }
            PaneEvent::FindBeyond { forward } => self.find_beyond(i, *forward, window, cx),
        }
    }

    /// Marks the active pane, when there are several, and has the tree and
    /// the inspector follow it (CV-8).
    fn activated(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (n, active) = (self.layout.count(), self.active);
        for (k, pane) in self.panes().into_iter().enumerate() {
            pane.update(cx, |p, cx| p.arrange(n > 1 && k == active, n < MAX_PANES, n > 1, cx));
        }
        let item = self.active_pane().read(cx).item().cloned();
        self.tree.update(cx, |t, cx| t.set_current(item, cx));
        self.update_inspector(window, cx);
        cx.notify();
    }

    /// The inspector shows the tree's selection when the tree was used
    /// last, a search result matched in its synopsis or notes after it is
    /// opened, otherwise the document holding the active pane's caret (SH-9).
    fn update_inspector(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = if self.inspect_tree {
            self.tree.read(cx).selection(cx)
        } else if let Some(id) = &self.inspect_result {
            vec![id.clone()]
        } else {
            self.active_pane().read(cx).item().cloned().into_iter().collect()
        };
        self.inspector.update(cx, |i, cx| i.set_items(items, window, cx));
    }

    /// Shows an item in a pane (TR-1) in the view it opens in (§6): the
    /// Editor view at the caret the writer left in it in that pane (ED-22),
    /// or the Continuous view (§6.1). A document the pane's Continuous view
    /// already shows is scrolled to instead (CV-9).
    pub fn open_in(&mut self, i: usize, id: &ItemId, focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open_item(i, id, focus, true, window, cx);
    }

    /// A click in the tree: as [`Self::open_in`], but a document the pane's
    /// Continuous view shows is scrolled to only while the writer leaves
    /// that on (CV-9).
    fn open_from_tree(&mut self, i: usize, id: &ItemId, focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        let scrolls = cx.global::<EditorConfig>().settings().tree_click_scrolls;
        self.open_item(i, id, focus, scrolls, window, cx);
    }

    fn open_item(
        &mut self,
        i: usize,
        id: &ItemId,
        focus: bool,
        scrolls: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inspect_result = None;
        if !self.project.read(cx).project().opens_in_pane(id) {
            return;
        }
        let view = self.view_for(id, cx);
        let Some(pane) = self.pane_at(i) else { return };
        let (continuous, shows, subject) = {
            let pn = pane.read(cx);
            (pn.is_continuous(), pn.shows(id), pn.continuous() == std::slice::from_ref(id))
        };
        if continuous && (subject || (scrolls && shows)) {
            pane.update(cx, |p, cx| p.reveal(id, cx));
        } else if view == ViewKind::Editor {
            if continuous || pane.read(cx).item() != Some(id) {
                pane.update(cx, |p, cx| p.open(id, window, cx));
            }
        } else {
            pane.update(cx, |p, cx| p.open_continuous(vec![id.clone()], window, cx));
        }
        if focus {
            pane.update(cx, |p, cx| p.focus(window, cx));
        }
    }

    /// The view an item opens in (§6): a container in the view last used
    /// for it; otherwise a document in the Editor view, and a folder or a
    /// root in the Continuous view. A root has no text to show alone.
    fn view_for(&self, id: &ItemId, cx: &App) -> ViewKind {
        let p = self.project.read(cx).project();
        match p.item(id).map(|it| it.kind) {
            Some(ItemKind::Text) if !is_container(p, id) => ViewKind::Editor,
            Some(ItemKind::Text) => self.state.views.get(id).copied().unwrap_or(ViewKind::Editor),
            Some(ItemKind::Folder) => self.state.views.get(id).copied().unwrap_or(ViewKind::Continuous),
            _ => ViewKind::Continuous,
        }
    }

    /// §6: the view a pane shows a container in is the one it opens in next time.
    fn remember_view(&mut self, pane: &Entity<Pane>, cx: &App) {
        let Some((id, view)) = pane.read(cx).subject_view() else { return };
        if is_container(self.project.read(cx).project(), &id) {
            self.state.views.insert(id, view);
        }
    }

    /// TR-1: `Alt`-click and middle click open in the next pane, splitting
    /// when there is only one. Locked panes are passed over (PN-5).
    fn open_in_next(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(next) = self.next_unlocked(window, cx) else { return };
        self.open_from_tree(next, id, false, window, cx);
        self.active = next;
        self.activated(window, cx);
        self.save_state(cx);
    }

    fn is_locked(&self, i: usize, cx: &App) -> bool {
        self.pane_at(i).is_some_and(|p| p.read(cx).is_locked())
    }

    /// PN-5: the pane a request from the tree to open something goes to:
    /// the active pane, or the next one after it that is not locked, which
    /// becomes active; the caller has the tree and the inspector follow it
    /// with [`Self::follow`] once it opens there. With every pane locked, a
    /// new pane takes it, or with no room for one the request is refused.
    fn unlocked_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        let n = self.layout.count();
        match (0..n).map(|k| (self.active + k) % n).find(|&i| !self.is_locked(i, cx)) {
            Some(i) => {
                self.active = i;
                Some(i)
            }
            None if n < MAX_PANES => Some(self.split_keeping_focus(window, cx)),
            None => {
                let msg = cx.t("pane.all_locked");
                self.notices.update(cx, |n, cx| n.text(msg, cx));
                None
            }
        }
    }

    /// "The other pane" (TR-1, §4.8): the next pane after the active one
    /// that is not locked (PN-5); a new one when there is none and there
    /// is room, otherwise as [`Self::unlocked_pane`].
    fn next_unlocked(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        let n = self.layout.count();
        match (1..n).map(|k| (self.active + k) % n).find(|&i| !self.is_locked(i, cx)) {
            Some(i) => Some(i),
            None if n < MAX_PANES => Some(self.split_keeping_focus(window, cx)),
            None => self.unlocked_pane(window, cx),
        }
    }

    /// After something opened in a pane [`Self::unlocked_pane`] chose
    /// instead of the active one: the tree and the inspector follow it.
    fn follow(&mut self, was: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.active != was {
            self.activated(window, cx);
            self.save_state(cx);
        }
    }

    /// A new pane to the right of the active one. Focus stays where it
    /// was, as for a click in the tree or on a search result. Its number.
    fn split_keeping_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) -> usize {
        let before = window.focused(cx);
        self.split(self.active, layout::Axis::Row, window, cx);
        if let Some(f) = before {
            f.focus(window, cx);
        }
        self.active
    }

    /// `Mod+1`: the active pane switches between the Editor and the
    /// Continuous view (§6).
    fn toggle_continuous(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane().clone();
        pane.update(cx, |p, cx| p.toggle_view(window, cx));
    }

    /// PN-1, PN-2: a new pane to the right or below, showing the same
    /// document at the same place. A fifth pane is refused.
    fn split(&mut self, i: usize, axis: layout::Axis, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout.count() >= MAX_PANES {
            return;
        }
        let Some(from) = self.pane_at(i) else { return };
        // The new pane takes requests from the tree (PN-5).
        let state = PaneState { locked: false, ..from.read(cx).state(cx) };
        let slot = make_slot(&self.project, &self.notices, &state, window, cx);
        let pane = slot.pane.clone();
        let Ok(j) = self.layout.split(i, axis, slot) else { return };
        pane.update(cx, |p, cx| p.restore(&state, window, cx));
        self.active = j;
        self.activated(window, cx);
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
        self.activated(window, cx);
        self.restore_focus(window, cx);
        self.save_state(cx);
    }

    /// Runs a pane command on the active pane, wherever focus is (PN-4).
    fn with_active(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Pane, &mut Window, &mut Context<Pane>),
    ) {
        let pane = self.active_pane().clone();
        pane.update(cx, |p, cx| f(p, window, cx));
    }

    /// PN-4: `Mod+Alt+Arrow` moves to the pane next to the active one.
    fn focus_neighbour(&mut self, d: layout::Dir, window: &mut Window, cx: &mut Context<Self>) {
        let Some(j) = self.layout.neighbour(self.active, d) else { return };
        self.active = j;
        self.activated(window, cx);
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

    /// After an overlay was taken down: if it was open, focus goes back
    /// where the writer works and the window is drawn again.
    fn overlay_closed(&mut self, was_open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if was_open {
            self.restore_focus(window, cx);
            cx.notify();
        }
    }

    /// A "Show" link: the place in the active pane, in the Continuous view
    /// when that view shows the document.
    pub fn jump(&mut self, j: Jump, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane().clone();
        if !pane.read(cx).shows(&j.item) {
            if !self.project.read(cx).project().is_document(&j.item) {
                return;
            }
            pane.update(cx, |p, cx| p.open(&j.item, window, cx));
        }
        pane.update(cx, |p, cx| {
            p.jump_to(&j.item, j.pos, cx);
            p.focus(window, cx);
        });
    }

    fn on_tree_event(&mut self, _: &Entity<TreeView>, ev: &TreeEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            TreeEvent::Open { item, focus } => {
                if !self.project.read(cx).project().opens_in_pane(item) {
                    return;
                }
                // A locked pane still takes the writer back to what it shows.
                let pane = self.active_pane().clone();
                let here = {
                    let p = pane.read(cx);
                    p.is_locked()
                        && (p.continuous() == std::slice::from_ref(item) || !p.is_continuous() && p.item() == Some(item))
                };
                if here {
                    if *focus {
                        pane.update(cx, |p, cx| p.focus(window, cx));
                    }
                    return;
                }
                let was = self.active;
                let Some(i) = self.unlocked_pane(window, cx) else { return };
                self.open_from_tree(i, item, *focus, window, cx);
                self.follow(was, window, cx);
            }
            TreeEvent::OpenInNext(item) => self.open_in_next(item, window, cx),
            TreeEvent::OpenIn { items, pane } => self.open_in_pane(items.clone(), *pane, window, cx),
            TreeEvent::OpenContinuous(items) => {
                let was = self.active;
                let Some(i) = self.unlocked_pane(window, cx) else { return };
                let Some(pane) = self.pane_at(i) else { return };
                pane.update(cx, |p, cx| p.open_continuous(items.clone(), window, cx));
                self.follow(was, window, cx);
            }
            TreeEvent::SelectionChanged => {
                if self.inspect_tree {
                    self.update_inspector(window, cx);
                }
            }
            TreeEvent::Run(command, items) => self.run_tree_command(*command, items.clone(), window, cx),
            TreeEvent::Changed => self.save_state(cx),
            TreeEvent::ShowSearch => self.show_sidebar(SidebarTab::Search, window, cx),
        }
    }

    /// A command from the tree's context menu, on the items it was opened on.
    fn run_tree_command(&mut self, command: TreeCommand, items: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            TreeCommand::Snapshot => self.take_snapshots(items, "", window, cx),
            TreeCommand::Merge => self.merge_items(items, window, cx),
            TreeCommand::CopyForPosting => self.open_chooser_for(items, window, cx),
            TreeCommand::Export => self.open_export(Some(items), window, cx),
            TreeCommand::EmptyTrash => self.delete_for_good(None, window, cx),
            TreeCommand::Duplicate => self.duplicate_items(items, window, cx),
            TreeCommand::DeletePermanently => self.delete_for_good(Some(items), window, cx),
        }
    }

    /// "Open in ▸" (§4.3): items in a chosen pane, which becomes active, or
    /// in a new pane to the right of the active one. One item opens alone,
    /// several in the Continuous view. The tree keeps focus, as for a click.
    fn open_in_pane(&mut self, items: Vec<ItemId>, pane: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let i = match pane {
            Some(i) if i < self.layout.count() => i,
            Some(_) => return,
            None => {
                if self.layout.count() >= MAX_PANES {
                    return;
                }
                self.split(self.active, layout::Axis::Row, window, cx);
                self.active
            }
        };
        match items.as_slice() {
            [one] => self.open_in(i, one, false, window, cx),
            many => {
                let Some(p) = self.pane_at(i) else { return };
                p.update(cx, |p, cx| p.open_continuous(many.to_vec(), window, cx));
            }
        }
        self.active = i;
        self.activated(window, cx);
        self.tree.read(cx).focus_handle(cx).focus(window, cx);
        self.save_state(cx);
    }

    // ------------------------------------------------------------ layout state (SH-2, SH-4)

    pub fn save_state(&mut self, cx: &mut Context<Self>) {
        let app: &App = cx;
        self.state.layout = Some(self.layout.map_ref(|s| s.pane.read(app).state(app)));
        self.state.active_pane = self.active;
        self.state.expanded = self.tree.read(cx).expanded();
        let inspector = self.inspector.read(cx);
        self.state.inspector_tab = Some(inspector.tab());
        self.state.synopsis_share = inspector.share();
        let p = self.project.read(cx).project();
        self.state.views.retain(|id, _| p.item(id).is_some());
        self.project.read(cx).project().save_workspace_state(&self.state);
        // Documents no pane shows are closed, beyond a few (§20.6).
        let shown: HashSet<ItemId> = self.panes().iter().flat_map(|p| p.read(cx).shown_items()).collect();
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

    /// The document being edited, when an editor has focus: new items go after it (TR-3).
    fn editing(&self, window: &Window, cx: &App) -> Option<ItemId> {
        let pane = self.active_pane().read(cx);
        if pane.editor_focused(window, cx) { pane.item().cloned() } else { None }
    }

    /// TR-3: a new item from anywhere in the window; the tree shows it.
    fn create(&mut self, kind: ItemKind, window: &mut Window, cx: &mut Context<Self>) {
        let editing = self.editing(window, cx);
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

    /// SH-1: shows or hides the inspector.
    fn toggle_inspector(&mut self, _: &ToggleInspector, window: &mut Window, cx: &mut Context<Self>) {
        self.state.inspector_visible = !self.state.inspector_visible;
        if !self.state.inspector_visible && self.inspector_focused(window, cx) {
            self.restore_focus(window, cx);
        }
        self.save_state(cx);
        cx.notify();
    }

    fn inspector_focused(&self, window: &Window, cx: &App) -> bool {
        let pane_or_tree = self.active_pane().read(cx).editor_focused(window, cx)
            || self.tree.read(cx).focus_handle(cx).contains_focused(window, cx);
        !pane_or_tree && self.focus.contains_focused(window, cx)
    }

    /// The inspector's width, as shown (SH-2).
    pub fn inspector_width(&self) -> f32 {
        self.state.inspector_width.clamp(INSPECTOR_WIDTHS.0, INSPECTOR_WIDTHS.1)
    }

    /// SH-2: the inspector follows its edge while the edge is dragged.
    fn drag_inspector_edge(&mut self, ev: &DragMoveEvent<ResizeInspector>, _: &mut Window, cx: &mut Context<Self>) {
        let w = (ev.bounds.right() - ev.event.position.x).as_f32().round().clamp(INSPECTOR_WIDTHS.0, INSPECTOR_WIDTHS.1);
        if w != self.state.inspector_width {
            self.state.inspector_width = w;
            self.resizing = true;
            cx.notify();
        }
    }

    // ------------------------------------------------------------ quick open and palette (§4.8)

    fn open_finder(&mut self, kind: FinderKind, window: &mut Window, cx: &mut Context<Self>) {
        let project = self.project.clone();
        // A command run from the palette acts where the writer was: on the
        // tree's selection when the tree had focus (SN-1). Editor commands
        // still go to the active pane's text.
        let tree = self.tree.read(cx).focus_handle(cx);
        let from_tree = tree.contains_focused(window, cx);
        let finder = cx.new(|cx| Finder::new(kind, &project, window, cx));
        let sub = cx.subscribe_in(&finder, window, move |ws: &mut Self, _, ev: &FinderEvent, window, cx| {
            ws.close_finder(window, cx);
            match ev {
                FinderEvent::Open { item, other_pane } => {
                    let was = ws.active;
                    let i = if *other_pane {
                        ws.next_unlocked(window, cx)
                    } else {
                        ws.unlocked_pane(window, cx)
                    };
                    let Some(i) = i else { return };
                    ws.open_in(i, item, true, window, cx);
                    ws.active = i;
                    ws.follow(was, window, cx);
                }
                FinderEvent::Run(id) => {
                    let editor = matches!(
                        command(id).map(|c| c.scope),
                        Some(Scope::Editor | Scope::EditorHorizontal | Scope::EditorVertical)
                    );
                    if from_tree && !editor {
                        tree.focus(window, cx);
                    }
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
        let open = self.finder.take().is_some();
        self.overlay_closed(open, window, cx);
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
        let dir = ruqoku_core::settings::paths::documents_dir();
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

}

/// Whether an item is a container (§6): one with children, or a folder or
/// a root, which hold them.
fn is_container(p: &Project, id: &ItemId) -> bool {
    p.item(id).is_some_and(|it| it.kind != ItemKind::Text || !p.children(id).is_empty())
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

fn hash(b: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.hash(&mut h);
    h.finish()
}
