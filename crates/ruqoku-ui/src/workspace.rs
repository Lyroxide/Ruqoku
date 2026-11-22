//! The project window (§4.1): title bar, tree, panes, status bar and notices.
//!
//! The workspace lays these out and connects them: the tree opens documents
//! in the active pane, a notice's "Show" link moves a pane's caret, and the
//! layout is kept for the next open (SH-2, SH-4). Project data lives in the
//! project entity and each pane's view state in the pane, so the workspace
//! owns only the layout.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input as text_input;
use gpui_kit::component::resizable::{HandleEdge, resize_handle};
use gpui_kit::component::{IconName, InteractiveElementExt, Selectable, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, Axis, ClipboardItem, Context, DragMoveEvent, Empty, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement, MouseButton, MouseUpEvent, ParentElement,
    PathPromptOptions, PromptLevel, Render,
    StatefulInteractiveElement, StyleRefinement, Styled, Subscription, Task, Window, div, prelude::*, px,
};

use ruqoku_core::doc::Document;
use ruqoku_core::export::{self, Files, Profile, Split, Titles};
use ruqoku_core::fsx;
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::project::{
    ItemId, ItemKind, MANIFEST, MergeInput, Project, Repair, Replacement, Scan, SnapshotKind, StoreError, Text, TextKind,
    WritingMode, display_title, title_from_selection,
};
use ruqoku_core::search::{self as rsearch, Field, Hit, Matcher, Query};
use ruqoku_core::save_queue::{Failure, SaveQueue, SaveStatus};
use ruqoku_core::layout::{self, Layout, Node};
use ruqoku_core::recovery::{self, RecoveredText};
use ruqoku_core::keymap::{Platform, Scope, command};
use ruqoku_core::workspace::{INSPECTOR_WIDTHS, InspectorTab, PaneState, ViewKind, WindowState, WorkspaceState};
use ruqoku_editor::{EditorConfig, Translate};
use ruqoku_editor::keymap::{self, context::WORKSPACE};

use crate::actions::*;
use crate::compare::{Aligned, Comparison};
use crate::finder::{Finder, FinderEvent, FinderKind};
use crate::export_dialog::{self, ExportDialog, ExportEvent, Pending, ScopeMember};
use crate::import_dialog::{ImportDialog, ImportEvent};
use crate::inspector::{Inspector, InspectorEvent};
use crate::notices::{Jump, NoticeAction, NoticeEvent, Notices};
use crate::pane::{Pane, PaneEvent};
use crate::placement;
use crate::posting::{self, Chooser, ChooserEvent};
use crate::project::{ProjectEvent, ProjectModel};
use crate::replace_preview::{PreviewEvent, PreviewItem, ReplacePreview};
use crate::search::{ItemText, SearchEvent, SearchPanel, SidebarTab, TextSource, text_range};
use crate::snapshot_prompt::{SnapshotPrompt, SnapshotPromptEvent};
use crate::theme::{Chrome, chrome};
use crate::tree::{TreeCommand, TreeEvent, TreeView};

#[derive(Clone, Debug)]
pub enum WorkspaceEvent {
    OpenSettings,
    /// The writer asked to close the project.
    Close,
}

pub use ruqoku_core::layout::MAX_PANES;

/// The widths the tree can be dragged to (SH-2).
pub const TREE_WIDTHS: (f32, f32) = (160.0, 480.0);

/// Below this window width the inspector overlays the panes (SH-3).
const INSPECTOR_OVERLAY_BELOW: f32 = 1100.0;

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

    // ------------------------------------------------------------ changes made outside Ruqoku (§14.3)

    /// Scans a batch of outside changes on the background executor (AR-21)
    /// and takes what it found.
    fn check_outside(&mut self, cx: &mut Context<Self>) {
        let Some((scanner, batch)) = self.project.update(cx, |m, _| m.take_batch()) else { return };
        let scan = cx.background_spawn(async move { scanner.scan(&batch) });
        cx.spawn(async move |ws, cx| {
            let scan = scan.await;
            let _ = ws.update(cx, |ws, cx| ws.outside_changed(scan, cx));
        })
        .detach();
    }

    /// AS-13, AS-18: the tree follows, open documents with nothing pending
    /// reload, and what needed repairing is reported.
    pub fn outside_changed(&mut self, scan: Scan, cx: &mut Context<Self>) {
        let composing = self.composing(cx);
        let repairs = self.project.update(cx, |m, cx| m.apply_scan(scan, &composing, cx));
        self.rescan_report(&repairs, cx);
        cx.notify();
    }

    /// The documents with a composition in progress in some pane: they
    /// count as having pending changes (IM-10).
    fn composing(&self, cx: &App) -> HashSet<ItemId> {
        self.layout
            .panes()
            .iter()
            .filter_map(|s| {
                let e = s.pane.read(cx).editor()?.read(cx);
                e.is_composing().then(|| e.caret_source().read(cx).item().clone())
            })
            .collect()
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
        if !opens_in_pane(self.project.read(cx).project(), id) {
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
                if !opens_in_pane(self.project.read(cx).project(), item) {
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

    // ------------------------------------------------------------ find and search (§5.12, §8.2)

    /// `Mod+F` and `Mod+H` (ED-32, ED-33): the active pane's find bar.
    fn find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane().clone();
        if pane.read(cx).editor().is_some() {
            pane.update(cx, |p, cx| p.open_find(replace, window, cx));
        }
    }

    /// `F3` and `Shift+F3` (ED-32): the next or previous match in the active pane.
    fn find_step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane().clone();
        if pane.read(cx).editor().is_some() {
            pane.update(cx, |p, cx| p.find_step(forward, window, cx));
        }
    }

    /// `Mod+Shift+F` (SR-1): the Search tab, with the selection as its query
    /// when it lies within one paragraph.
    fn find_in_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.active_pane().read(cx).selected_phrase(cx);
        self.show_sidebar(SidebarTab::Search, window, cx);
        self.search.update(cx, |s, cx| s.open(text, false, window, cx));
    }

    /// Shows a tab of the sidebar, and the sidebar if it is hidden (§4.3).
    fn show_sidebar(&mut self, tab: SidebarTab, window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.tree_visible {
            self.state.tree_visible = true;
            self.save_state(cx);
        }
        if self.sidebar != tab {
            self.sidebar = tab;
            match tab {
                SidebarTab::Tree => self.tree.read(cx).focus_handle(cx).focus(window, cx),
                SidebarTab::Search => self.search.update(cx, |s, cx| s.open(None, false, window, cx)),
            }
        }
        cx.notify();
    }

    /// SH-5: what is typed in the title bar's field is searched for in the
    /// sidebar's Search tab as it is typed, the focus staying in the field,
    /// where `Enter` opens the results in turn. A leading `>` opens the
    /// command palette with what follows, once no composition is under way.
    fn title_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.title_search.clone();
        let (text, composing) =
            input.update(cx, |s, cx| (s.value().to_string(), s.marked_text_range(window, cx).is_some()));
        if text == self.title_text {
            return;
        }
        if let Some(rest) = text.strip_prefix('>').or_else(|| text.strip_prefix('＞')) {
            if !composing {
                self.title_text.clear();
                input.update(cx, |s, cx| s.set_value("", window, cx));
                self.open_finder(FinderKind::Commands, window, cx);
                if let Some((f, _)) = &self.finder {
                    f.update(cx, |f, cx| f.set_query(rest, window, cx));
                }
            }
            return;
        }
        self.title_text = text.clone();
        if !self.state.tree_visible {
            self.state.tree_visible = true;
            self.save_state(cx);
        }
        self.sidebar = SidebarTab::Search;
        self.search.update(cx, |s, cx| s.set_query(&text, window, cx));
        cx.notify();
    }

    fn on_search_event(&mut self, _: &Entity<SearchPanel>, ev: &SearchEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            SearchEvent::Open { item, hit, query } => {
                let was = self.active;
                let Some(i) = self.unlocked_pane(window, cx) else { return };
                self.open_result(i, item, hit, query, window, cx);
                self.follow(was, window, cx);
            }
            SearchEvent::Replace { query, fields, items, with } => {
                self.preview_replace(query, fields.clone(), items, with.clone(), window, cx)
            }
            SearchEvent::ShowTree => self.show_sidebar(SidebarTab::Tree, window, cx),
            // SH-5: the title bar's field shows the query searched, so that
            // Enter there goes through the results shown.
            SearchEvent::Searched(text) => {
                if self.title_search.read(cx).value().as_ref() != text.as_str() {
                    self.title_search.update(cx, |s, cx| s.set_value(text.clone(), window, cx));
                }
                self.title_text = text.clone();
            }
        }
    }

    /// SR-4: a result opens in a pane with every match of the query
    /// highlighted and the one chosen selected. A match in the synopsis or
    /// the notes shows in the inspector.
    fn open_result(&mut self, i: usize, item: &ItemId, hit: &Hit, query: &Query, window: &mut Window, cx: &mut Context<Self>) {
        self.open_in(i, item, false, window, cx);
        let Some(pane) = self.pane_at(i) else { return };
        if pane.read(cx).shows(item) {
            pane.update(cx, |p, cx| {
                p.find_linked(query, window, cx);
                if let Some(r) = text_range(hit) {
                    p.select_in(item, r, cx);
                }
            });
        }
        let kind = match hit.field {
            Field::Synopsis => Some(TextKind::Synopsis),
            Field::Notes => Some(TextKind::Notes),
            _ => None,
        };
        if kind.is_some() {
            self.inspect_tree = false;
            self.inspect_result = Some(item.clone());
            if !self.state.inspector_visible {
                self.state.inspector_visible = true;
                self.save_state(cx);
            }
            self.inspector.update(cx, |ins, cx| ins.set_tab(InspectorTab::Synopsis, window, cx));
        }
        self.activated(window, cx);
        if let Some(kind) = kind {
            let (id, line, range, focus) = (item.clone(), hit.para, hit.range.clone(), self.focus.clone());
            self.inspector.update(cx, |ins, cx| ins.reveal(id, kind, line, range, focus, window, cx));
        }
    }

    /// SR-4: F3 past the last match of a result goes on into the next item
    /// with results.
    fn find_beyond(&mut self, i: usize, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.pane_at(i) else { return };
        let from = pane.read(cx).item().cloned();
        let Some(query) = self.search.read(cx).searched().cloned() else { return };
        let next = self.search.update(cx, |s, cx| s.next_item(from.as_ref(), forward, cx));
        if let Some((item, hit)) = next {
            self.open_result(i, &item, &hit, &query, window, cx);
        }
    }

    /// SR-5: the texts of the items are read in the background (AR-21),
    /// and the changes shown for the writer to confirm.
    fn preview_replace(
        &mut self,
        query: &Query,
        fields: Vec<Field>,
        items: &[ItemId],
        with: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(matcher) = Matcher::new(query) else { return };
        self.commit_compositions(window, cx);
        let sources: Vec<TextSource> = {
            let app: &App = cx;
            let m = self.project.read(app);
            items.iter().filter_map(|id| TextSource::new(m, id, &fields, app)).collect()
        };
        let read = cx.background_spawn(async move { sources.into_iter().map(TextSource::read).collect::<Vec<_>>() });
        cx.spawn_in(window, async move |ws, cx| {
            let read = read.await;
            let _ = ws.update_in(cx, |ws: &mut Workspace, window, cx| {
                ws.show_replace_preview(matcher, fields, with, read, window, cx)
            });
        })
        .detach();
    }

    fn show_replace_preview(
        &mut self,
        matcher: Matcher,
        fields: Vec<Field>,
        with: String,
        read: Vec<(ItemText, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lang = cx.lang();
        let failed = read.iter().filter(|(_, bad)| *bad).count();
        let texts: Vec<ItemText> = read.into_iter().map(|(t, _)| t).collect();
        let items: Vec<PreviewItem> = {
            let p = self.project.read(cx).project();
            texts
                .iter()
                .filter_map(|t| {
                    let plan = rsearch::plan_replace(&matcher, &t.texts(), &fields, &with);
                    let title = p.item(&t.id).map(|it| display_title(it, lang))?;
                    (!plan.lines.is_empty()).then(|| PreviewItem { id: t.id.clone(), title, plan, checked: true })
                })
                .collect()
        };
        if failed > 0 {
            let msg = lang.t_args("search.unreadable", &[("n", &i18n::format_int(failed))]);
            self.notices.update(cx, |n, cx| n.error(msg, cx));
        }
        if items.is_empty() {
            self.notices.update(cx, |n, cx| n.text(lang.t("replace.nothing"), cx));
            return;
        }
        let preview = cx.new(|cx| ReplacePreview::new(items, cx));
        let sub = cx.subscribe_in(&preview, window, |ws: &mut Self, _, ev: &PreviewEvent, window, cx| match ev {
            PreviewEvent::Confirm => ws.confirm_replace(window, cx),
            PreviewEvent::Cancel => ws.close_replace(window, cx),
        });
        preview.read(cx).focus_handle(cx).focus(window, cx);
        self.replace = Some(PendingReplace { preview, matcher, fields, with, texts, _sub: sub });
        cx.notify();
    }

    fn close_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.replace.take().is_some() {
            self.search.read(cx).query_input().read(cx).focus_handle(cx).focus(window, cx);
            cx.notify();
        }
    }

    /// SR-5: replaces in the items chosen, after an automatic snapshot of
    /// every document it changes; one step on the tree's undo stack. An open
    /// document is replaced in as it is now, typing since the preview
    /// included.
    fn confirm_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.replace.take() else { return };
        self.commit_compositions(window, cx);
        let chosen: HashSet<ItemId> = r.preview.read(cx).chosen().iter().map(|it| it.id.clone()).collect();
        let (mut reps, mut n) = (Vec::new(), 0);
        for t in r.texts.iter().filter(|t| chosen.contains(&t.id)) {
            let mut t = t.clone();
            if t.body.is_some()
                && let Some(d) = self.project.read(cx).open_doc(&t.id)
            {
                t.body = Some(d.read(cx).doc().clone());
            }
            let plan = rsearch::plan_replace(&r.matcher, &t.texts(), &r.fields, &r.with);
            n += plan.lines.len();
            let mut texts = Vec::new();
            if let (Some(before), Some(after)) = (t.body, plan.body) {
                texts.push((TextKind::Body, Text::Body(before), Text::Body(after)));
            }
            if let Some(after) = plan.synopsis {
                texts.push((TextKind::Synopsis, Text::Plain(t.synopsis.clone()), Text::Plain(after)));
            }
            if let Some(after) = plan.notes {
                texts.push((TextKind::Notes, Text::Plain(t.notes.clone()), Text::Plain(after)));
            }
            if plan.title.is_some() || !texts.is_empty() {
                reps.push(Replacement { id: t.id.clone(), title: plan.title, texts });
            }
        }
        if !reps.is_empty() {
            let result = self.project.update(cx, |m, cx| {
                let r = m.command(cx, |p| p.replace_in_project(&reps));
                if let Ok(o) = &r {
                    m.apply_texts(&o.texts, cx);
                }
                r
            });
            match result {
                Ok(_) => {
                    let (n, items) = (i18n::format_int(n), i18n::format_int(reps.len()));
                    let msg = cx.t_args("replace.done", &[("n", &n), ("items", &items)]);
                    self.notices.update(cx, |nt, cx| nt.text(msg, cx));
                    self.inspector.update(cx, |i, cx| i.snapshots_changed(window, cx));
                    self.search.update(cx, |s, cx| s.refresh(cx));
                }
                Err(e) => self.refused(e, cx),
            }
        }
        self.search.read(cx).query_input().read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    // ------------------------------------------------------------ layout state (SH-2, SH-4)

    pub fn save_state(&mut self, cx: &mut Context<Self>) {
        let app: &App = cx;
        self.state.layout = Some(self.layout.map_ref(|s| s.pane.read(app).state(app)));
        self.state.panes.clear();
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
            // In the Continuous view a selection may cross documents (CV-5).
            if sel.anchor.src != sel.head.src {
                self.notices.update(cx, |n, cx| n.text(lang.t("split.one_document"), cx));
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
                    // Once the panes have seen the new document, so that a
                    // Continuous view shows it in place (CV-10).
                    let (active, shown) = (self.active, new.clone());
                    cx.defer_in(window, move |ws, window, cx| ws.open_in(active, &shown, false, window, cx));
                    self.state.tree_visible = true;
                    self.tree.update(cx, |t, cx| t.rename_new(&new, window, cx));
                }
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    /// ED-45: merges the documents selected in the tree, or the document
    /// holding the active pane's caret with the next one, into the first.
    fn merge_documents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let subject = self.subject(false, window, cx);
        self.merge_items(subject, window, cx);
    }

    /// Merges `subject`; the texts are read in the background (AR-21).
    fn merge_items(&mut self, subject: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_compositions(window, cx);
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

    /// SN-1: "Take snapshot with title" asks for the title first, then
    /// snapshots the documents "Take snapshot" would have, chosen when asked.
    fn ask_snapshot_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = self.subject(false, window, cx);
        if !items.iter().any(|id| self.project.read(cx).project().is_document(id)) {
            return;
        }
        self.commit_compositions(window, cx);
        let prompt = cx.new(|cx| SnapshotPrompt::new(window, cx));
        let sub = cx.subscribe_in(&prompt, window, move |ws: &mut Self, _, ev: &SnapshotPromptEvent, window, cx| {
            if ws.snapshot_prompt.take().is_some() {
                ws.restore_focus(window, cx);
                cx.notify();
            }
            if let SnapshotPromptEvent::Take(title) = ev {
                ws.take_snapshots(items.clone(), title, window, cx);
            }
        });
        self.snapshot_prompt = Some((prompt, sub));
        cx.notify();
    }

    /// SN-1: a snapshot of each document, written at once, with `title`:
    /// the documents selected in the tree, or the one holding the active
    /// pane's caret. Documents not open are read in the background first
    /// (AR-21).
    fn take_snapshots(&mut self, items: Vec<ItemId>, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_compositions(window, cx);
        let m = self.project.read(cx);
        let p = m.project();
        let (mut open, mut files) = (Vec::new(), Vec::new());
        for id in items.into_iter().filter(|id| p.is_document(id)) {
            match m.open_doc(&id) {
                Some(d) => open.push((id, d.read(cx).doc().clone())),
                None => files.push((id.clone(), p.body_file(&id))),
            }
        }
        if open.is_empty() && files.is_empty() {
            return;
        }
        let title = title.to_string();
        let read = cx.background_spawn(async move {
            files.into_iter().map(|(id, f)| (id, f.read().map(|b| b.doc))).collect::<Vec<_>>()
        });
        cx.spawn(async move |ws, cx| {
            let read = read.await;
            let _ = ws.update(cx, |ws: &mut Workspace, cx| {
                let lang = cx.lang();
                let mut failed = None;
                for (id, doc) in read {
                    match doc {
                        Ok(d) => open.push((id, d)),
                        Err(e) => failed = Some(e.message(lang)),
                    }
                }
                let n = open.len();
                for (id, doc) in open {
                    let info =
                        ws.project.read(cx).project().take_snapshot(&id, &doc, SnapshotKind::Manual, &title, None);
                    ws.inspector.update(cx, |i, cx| i.snapshot_taken(&id, info, cx));
                }
                ws.notices.update(cx, |nt, cx| match (n, failed) {
                    (_, Some(e)) => nt.error(lang.t_args("doc.read_failed", &[("error", &e)]), cx),
                    (1, None) => nt.text(lang.t("snapshot.taken"), cx),
                    (n, None) => nt.text(lang.t_args("snapshot.taken_n", &[("n", &i18n::format_int(n))]), cx),
                });
            });
        })
        .detach();
    }

    /// TR-10, §4.3: deletes items in the trash for good once the writer
    /// confirms, stating how many items and characters go: `items` with
    /// their descendants, or with `None` everything in the trash. Texts not
    /// open are counted in the background (AR-21).
    fn delete_for_good(&mut self, items: Option<Vec<ItemId>>, window: &mut Window, cx: &mut Context<Self>) {
        let (all, open, files, basis) = {
            let m = self.project.read(cx);
            let p = m.project();
            let trash = p.manifest().trash.clone();
            if items.as_ref().is_some_and(|ids| ids.iter().any(|id| *id == trash || !p.in_trash(id))) {
                return self.refused(StoreError::NotInTrash, cx);
            }
            let tops = items.clone().unwrap_or_else(|| p.children(&trash).to_vec());
            let mut seen = HashSet::new();
            let all: Vec<ItemId> = tops.iter().flat_map(|t| p.subtree(t)).filter(|id| seen.insert(id.clone())).collect();
            let (open, closed): (Vec<ItemId>, Vec<ItemId>) =
                all.iter().filter(|id| p.is_document(id)).cloned().partition(|id| m.open_doc(id).is_some());
            let files: Vec<_> = closed.iter().map(|id| p.body_file(id)).collect();
            (all, open, files, p.manifest().primary_count)
        };
        let open_chars: usize = self
            .project
            .update(cx, |m, cx| open.iter().map(|id| m.counts(id, cx).map_or(0, |c| c.primary(basis))).sum());
        if all.is_empty() {
            self.notices.update(cx, |n, cx| n.text(cx.t("trash.already_empty"), cx));
            return;
        }
        let read = cx.background_spawn(async move {
            files
                .iter()
                .filter_map(|f| Some(ruqoku_core::count::count_document(&f.read().ok()?.doc).primary(basis)))
                .sum::<usize>()
        });
        cx.spawn_in(window, async move |ws, cx| {
            let chars = open_chars + read.await;
            let _ = ws.update_in(cx, |ws: &mut Workspace, window, cx| {
                ws.confirm_delete(items, all.len(), chars, window, cx)
            });
        })
        .detach();
    }

    fn confirm_delete(
        &mut self,
        items: Option<Vec<ItemId>>,
        n: usize,
        chars: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lang = cx.lang();
        let msg = lang.t_args("trash.confirm", &[("n", &i18n::format_int(n)), ("chars", &lang.format_chars(chars))]);
        let go = lang.t(if items.is_some() { "tree.delete_permanently" } else { "tree.empty_trash" });
        let answers = [go, lang.t("common.cancel")];
        let answers: Vec<&str> = answers.iter().map(String::as_str).collect();
        let rx = window.prompt(PromptLevel::Warning, &msg, Some(&lang.t("trash.confirm_detail")), &answers, cx);
        cx.spawn(async move |ws, cx| {
            if let Ok(0) = rx.await {
                let _ = ws.update(cx, |ws: &mut Workspace, cx| {
                    let removed = ws.project.update(cx, |m, cx| match &items {
                        None => Ok(m.empty_trash(cx)),
                        Some(ids) => m.delete_from_trash(ids, cx),
                    });
                    match removed {
                        Ok(removed) => {
                            let msg = lang.t_args("trash.emptied", &[("n", &i18n::format_int(removed))]);
                            ws.notices.update(cx, |nt, cx| nt.text(msg, cx));
                        }
                        Err(e) => ws.refused(e, cx),
                    }
                });
            }
        })
        .detach();
    }

    /// §4.3 Duplicate: a copy of each item with its descendants, after it.
    /// Texts of documents not open are read in the background (AR-21);
    /// open documents give theirs as they are when the copy is made.
    fn duplicate_items(&mut self, items: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_compositions(window, cx);
        let plan = match self.project.read(cx).project().duplicate_plan(&items) {
            Ok(p) => p,
            Err(e) => return self.refused(e, cx),
        };
        let m = self.project.read(cx);
        let p = m.project();
        let files: Vec<_> = plan
            .iter()
            .map(|id| {
                let body = m.open_doc(id).is_none().then(|| p.body_file(id));
                (id.clone(), body, p.plain_file(id, TextKind::Synopsis), p.plain_file(id, TextKind::Notes))
            })
            .collect();
        let read = cx.background_spawn(async move {
            let mut texts = Vec::new();
            for (id, body, synopsis, notes) in files {
                if let Some(f) = body {
                    texts.push((id.clone(), TextKind::Body, Text::Body(f.read().ok()?.doc)));
                }
                texts.push((id.clone(), TextKind::Synopsis, Text::Plain(synopsis.read().ok()?)));
                texts.push((id, TextKind::Notes, Text::Plain(notes.read().ok()?)));
            }
            Some(texts)
        });
        cx.spawn_in(window, async move |ws, cx| {
            let texts = read.await;
            let _ = ws.update_in(cx, |ws, window, cx| ws.finish_duplicate(items, plan, texts, window, cx));
        })
        .detach();
    }

    fn finish_duplicate(
        &mut self,
        items: Vec<ItemId>,
        plan: Vec<ItemId>,
        texts: Option<Vec<(ItemId, TextKind, Text)>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut texts) = texts else { return self.refused(StoreError::TextUnavailable, cx) };
        // Typing went on during the read: a composition begun meanwhile is part of the text.
        self.commit_compositions(window, cx);
        for id in &plan {
            if let Some(d) = self.project.read(cx).open_doc(id) {
                texts.push((id.clone(), TextKind::Body, Text::Body(d.read(cx).doc().clone())));
            }
        }
        // A document closed meanwhile was not read.
        let has_body = |id: &ItemId| texts.iter().any(|(t, k, _)| t == id && *k == TextKind::Body);
        if !plan.iter().all(has_body) {
            return self.refused(StoreError::TextUnavailable, cx);
        }
        let lang = cx.lang();
        let copy_title = |it: &ruqoku_core::project::Item| {
            lang.t_args("tree.copy_title", &[("title", &display_title(it, lang))])
        };
        let r = self.project.update(cx, |m, cx| m.command(cx, |p| p.duplicate(&items, &texts, copy_title)));
        match r {
            Ok(o) => {
                // The copies made directly, not those of their descendants.
                let tops: Vec<ItemId> = {
                    let p = self.project.read(cx).project();
                    let inside = |c: &ItemId| p.item(c).and_then(|i| i.parent.as_ref()).is_some_and(|x| o.items.contains(x));
                    o.items.iter().filter(|c| !inside(c)).cloned().collect()
                };
                self.tree.update(cx, |t, cx| {
                    t.select_items(&tops, cx);
                    cx.notify();
                });
                self.save_state(cx);
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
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
    pub fn resolve_conflict(&mut self, path: PathBuf, keep_mine: bool, cx: &mut Context<Self>) {
        if self.compare.as_ref().is_some_and(|c| c.path == path) {
            self.compare = None;
        }
        match self.text_of(&path, cx) {
            Some((id, kind)) => {
                self.project.update(cx, |m, cx| {
                    if let Some(t) = m.project().resolve_conflict(&id, kind, keep_mine) {
                        m.apply_texts(&[(id, kind, t)], cx);
                    }
                });
            }
            // Not a text: metadata keeps this version, or the tree takes theirs
            // with the next batch, which may have come and gone while it was held.
            None => {
                let q = self.queue(cx);
                if keep_mine {
                    q.keep_mine(&path)
                } else {
                    q.use_theirs(&path);
                    self.project.update(cx, |m, _| m.look_again(path));
                }
            }
        }
        cx.notify();
    }

    fn settle_recovery(&mut self, i: usize, use_it: bool, cx: &mut Context<Self>) {
        if i >= self.recovery.len() {
            return;
        }
        let (r, _) = self.recovery.remove(i);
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

    /// AS-10: texts a crash saved, each in full beside the text on disk.
    fn render_recovery(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.recovery.is_empty() {
            return None;
        }
        let lang = cx.lang();
        let mut list = div().flex().flex_col().gap_4();
        for (i, (r, view)) in self.recovery.iter().enumerate() {
            let p = self.project.read(cx).project();
            let title = p.item(&r.id).map(|it| display_title(it, lang)).unwrap_or_default();
            let labels = [lang.t("recovery.recovered"), lang.t("recovery.on_disk")];
            list = list.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().font_weight(gpui_kit::FontWeight::SEMIBOLD).child(title))
                    .child(view.render(labels, px(240.0), c))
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
        let body = div().text_lg().child(lang.t("recovery.title"));
        let explain = div().text_sm().text_color(c.muted).child(lang.t("recovery.explain"));
        Some(dialog("recovery", c, body, explain, list.into_any_element()))
    }

    /// "Compare" on a file changed outside Ruqoku (AS-12): mine beside
    /// theirs, both read and aligned in the background (AR-21).
    pub fn open_compare(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let mine = self.queue(cx).pending_bytes(&path).unwrap_or_default();
        let title = self.conflict_title(&path, cx);
        let p = path.clone();
        let aligned = cx.background_spawn(async move {
            let theirs = std::fs::read(&p).unwrap_or_default();
            Aligned::new(&String::from_utf8_lossy(&mine), &String::from_utf8_lossy(&theirs))
        });
        cx.spawn(async move |ws, cx| {
            let aligned = aligned.await;
            let _ = ws.update(cx, |ws, cx| {
                // Unless the conflict was settled while the versions were read.
                if ws.queue(cx).conflicts().contains(&path) {
                    ws.compare = Some(ConflictCompare { path, title, view: Comparison::new(aligned) });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// What a conflicting file belongs to: its item's title, or the project's.
    fn conflict_title(&self, path: &std::path::Path, cx: &App) -> String {
        let p = self.project.read(cx).project();
        if path == p.root().join(MANIFEST) {
            return p.manifest().title.clone();
        }
        let item = path.strip_prefix(p.root().join("items")).ok().and_then(|rel| rel.iter().next());
        item.and_then(|n| ItemId::parse(&n.to_string_lossy()))
            .and_then(|id| p.item(&id).map(|it| display_title(it, cx.lang())))
            .unwrap_or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
    }

    /// The file "Compare" shows, and how many of its rows differ (AS-12).
    pub fn compare(&self) -> Option<(&PathBuf, usize)> {
        self.compare.as_ref().map(|c| (&c.path, c.view.differences()))
    }

    /// The texts the recovery dialog offers, and how many of their rows
    /// differ from the text on disk (AS-10).
    pub fn recovery(&self) -> Vec<(ItemId, usize)> {
        self.recovery.iter().map(|(r, v)| (r.id.clone(), v.differences())).collect()
    }

    fn render_compare(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Option<AnyElement> {
        let cmp = self.compare.as_ref()?;
        let lang = cx.lang();
        let labels = [lang.t("conflict.mine"), lang.t("conflict.theirs")];
        let (mine, theirs) = (cmp.path.clone(), cmp.path.clone());
        let buttons = div()
            .flex()
            .gap_2()
            .child(
                Button::new("compare-mine")
                    .primary()
                    .small()
                    .label(lang.t("save.keep_mine"))
                    .on_click(cx.listener(move |ws, _, _, cx| ws.resolve_conflict(mine.clone(), true, cx))),
            )
            .child(
                Button::new("compare-theirs")
                    .small()
                    .label(lang.t("save.use_theirs"))
                    .on_click(cx.listener(move |ws, _, _, cx| ws.resolve_conflict(theirs.clone(), false, cx))),
            )
            .child(div().flex_1())
            .child(Button::new("compare-close").ghost().small().label(lang.t("conflict.close")).on_click(cx.listener(
                |ws, _, _, cx| {
                    ws.compare = None;
                    cx.notify();
                },
            )));
        let content = div().flex().flex_col().gap_3().child(cmp.view.render(labels, px(400.0), c)).child(buttons);
        let head = div().text_lg().child(lang.t_args("conflict.title", &[("title", &cmp.title)]));
        let explain = div().text_sm().text_color(c.muted).child(lang.t("conflict.explain"));
        Some(dialog("compare", c, head, explain, content.into_any_element()))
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

    // ------------------------------------------------------------ import (§13.5)

    /// EX-10: "Import text files…" asks for the files, then how to read them.
    fn import_text_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editing = self.editing(window, cx);
        let prompt = Some(cx.t("import.pick").into());
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt });
        cx.spawn_in(window, async move |ws, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = ws.update_in(cx, |ws: &mut Workspace, window, cx| ws.open_import(paths, editing, window, cx));
            }
        })
        .detach();
    }

    /// The import dialog for `paths`, set as this project's last import left
    /// it (EX-11, EX-12, EX-14). The documents go where a new document
    /// would (TR-3): after `editing` when it is set.
    pub fn open_import(&mut self, paths: Vec<PathBuf>, editing: Option<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        if !paths.iter().any(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt"))) {
            self.notices.update(cx, |n, cx| n.text(cx.t("tree.import_txt_only"), cx));
            return;
        }
        let choice = self.state.last_import.clone().unwrap_or_default();
        let basis = self.project.read(cx).project().manifest().primary_count;
        let dialog = cx.new(|cx| ImportDialog::new(paths, choice, basis, window, cx));
        let sub = cx.subscribe_in(&dialog, window, |ws: &mut Self, _, ev: &ImportEvent, window, cx| match ev {
            ImportEvent::Import { files, choice } => {
                let Some((_, editing, _)) = ws.import.take() else { return };
                ws.state.last_import = Some(choice.clone());
                let files = files.clone();
                ws.tree.update(cx, |t, cx| {
                    let place = t.new_item_place(editing, cx);
                    t.finish_import(files, place, cx);
                });
                // The new documents are selected in the tree, and Mod+Z there takes them back.
                ws.show_sidebar(SidebarTab::Tree, window, cx);
                ws.tree.read(cx).focus_handle(cx).focus(window, cx);
                ws.save_state(cx);
                cx.notify();
            }
            ImportEvent::Cancel => {
                if ws.import.take().is_some() {
                    ws.restore_focus(window, cx);
                    cx.notify();
                }
            }
        });
        dialog.read(cx).focus_handle(cx).focus(window, cx);
        self.import = Some((dialog, editing, sub));
        cx.notify();
    }

    // ------------------------------------------------------------ copy for posting and export (§13)

    /// What a command acts on (EX-1, ED-45, SN-1): the tree's selection
    /// when the tree has focus; otherwise the document holding the active
    /// pane's caret, or with `whole_view` all that its Continuous view shows.
    fn subject(&self, whole_view: bool, window: &Window, cx: &App) -> Vec<ItemId> {
        let tree = self.tree.read(cx);
        if tree.focus_handle(cx).contains_focused(window, cx) {
            let selected = tree.selection(cx);
            if !selected.is_empty() {
                return selected;
            }
        }
        let pane = self.active_pane().read(cx);
        if whole_view && pane.is_continuous() {
            return pane.continuous().to_vec();
        }
        pane.item().cloned().into_iter().collect()
    }

    fn open_chooser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let subject = self.subject(true, window, cx);
        self.open_chooser_for(subject, window, cx);
    }

    fn open_chooser_for(&mut self, subject: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        if subject.is_empty() {
            self.notices.update(cx, |n, cx| n.text(cx.t("copy.nothing"), cx));
            return;
        }
        let anchor = self.active_pane().update(cx, |p, cx| p.caret_anchor(cx));
        let manifest = self.project.read(cx).project().manifest().clone();
        let last = self.state.last_profile;
        let chooser = cx.new(|cx| Chooser::new(subject, &manifest, last, anchor, cx));
        let sub = cx.subscribe_in(&chooser, window, |ws: &mut Self, _, ev: &ChooserEvent, window, cx| match ev {
            ChooserEvent::Picked { profile, subject } => {
                let (profile, subject) = (*profile, subject.clone());
                ws.close_chooser(window, cx);
                ws.copy(profile, subject, window, cx);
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
        let subject = self.subject(true, window, cx);
        if subject.is_empty() {
            self.notices.update(cx, |n, cx| n.text(cx.t("copy.nothing"), cx));
            return;
        }
        self.copy(profile, subject, window, cx);
    }

    fn copy(&mut self, profile: Profile, subject: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        // AS-2: flush before copy and export. Open documents are converted
        // as they are in memory, so nothing here waits for the writes.
        let lang = cx.lang();
        self.commit_compositions(window, cx);
        let model = self.project.read(cx);
        model.queue().flush_soon();
        let converted = match model.documents_of(&subject, cx) {
            Ok(docs) => posting::convert(&docs, profile, model.project().manifest(), lang),
            Err((id, e)) => {
                let title = model.project().item(&id).map(|it| display_title(it, lang)).unwrap_or_default();
                let msg = lang.t_args("export.read_failed", &[("title", &title), ("error", &e.message(lang))]);
                self.notices.update(cx, |n, cx| n.error(msg, cx));
                return;
            }
        };
        self.state.last_profile = Some(profile);
        self.save_state(cx);
        let sticky = !converted.detail.is_empty();
        cx.write_to_clipboard(ClipboardItem::new_string(converted.text));
        let msg = lang.t_args(
            "copy.done",
            &[("n", &lang.format_chars(converted.chars)), ("profile", &lang.t(profile.key()))],
        );
        self.notices.update(cx, |n, cx| n.post(msg, converted.detail, false, sticky, cx));
    }

    /// EX-5: "Export…", set to the whole manuscript, or to `selection` when
    /// the tree's menu asked for it. The tree's selection and the active
    /// pane's document are the other scopes.
    fn open_export(&mut self, selection: Option<Vec<ItemId>>, window: &mut Window, cx: &mut Context<Self>) {
        let lang = cx.lang();
        // AS-2: flush before export. Open documents are exported as they are in memory.
        self.commit_compositions(window, cx);
        let initial = if selection.is_some() { export::Scope::Selection } else { export::Scope::Manuscript };
        let selection = selection.unwrap_or_else(|| self.tree.read(cx).selection(cx));
        let document = self.active_pane().read(cx).item().cloned();
        let model = self.project.read(cx);
        model.queue().flush_soon();
        let p = model.project();
        let m = p.manifest();
        let title = |id: &ItemId| match p.item(id) {
            _ if *id == m.manuscript => m.title.clone(),
            Some(it) => display_title(it, lang),
            None => String::new(),
        };
        let subjects = [
            (export::Scope::Manuscript, vec![m.manuscript.clone()]),
            (export::Scope::Selection, selection),
            (export::Scope::Document, Vec::from_iter(document)),
        ];
        let mut texts = HashMap::new();
        let mut scopes = Vec::new();
        for (scope, subject) in subjects {
            if subject.is_empty() {
                continue;
            }
            let mut members = Vec::new();
            // EX-6: research is never exported.
            for (id, depth) in p.members_at_depth(&subject).into_iter().filter(|(id, _)| p.in_manuscript(id)) {
                let Some(it) = p.item(&id) else { continue };
                let text = it.kind.has_text() && it.include_in_export;
                if text && !texts.contains_key(&id) {
                    texts.insert(id.clone(), model.export_text(&id, cx));
                }
                let parent = it.parent.as_ref().map(&title).unwrap_or_default();
                members.push(ScopeMember { title: title(&id), parent, depth, text, id });
            }
            scopes.push((scope, members));
        }
        let profiles = posting::ordered_profiles(m);
        let profile = self.state.last_profile.filter(|p| profiles.contains(p)).unwrap_or(profiles[0]);
        let mut opts = m.export_options();
        opts.crlf = cfg!(target_os = "windows");
        let files = Files { split: Split::TopLevel, template: export::DEFAULT_TEMPLATE.into(), titles: Titles::Omit };
        let choice = export_dialog::Choice { scope: initial, profile, files, opts };
        let basis = m.primary_count;
        let texts: Vec<_> = texts.into_iter().collect();
        let dialog = cx.new(|cx| ExportDialog::new(scopes, texts, choice, profiles, basis, window, cx));
        let sub = cx.subscribe_in(&dialog, window, |ws: &mut Self, dialog, ev: &ExportEvent, window, cx| match ev {
            ExportEvent::Choose(pending) => ws.choose_export_folder(dialog.clone(), pending.clone(), window, cx),
            ExportEvent::Cancel => ws.close_export(window, cx),
        });
        dialog.read(cx).focus_handle(cx).focus(window, cx);
        self.export = Some((dialog, sub));
        cx.notify();
    }

    fn close_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.export.take().is_some() {
            self.restore_focus(window, cx);
            cx.notify();
        }
    }

    /// Whether `dialog` is still the export dialog open: an answer to a
    /// question it asked is dropped once it was cancelled.
    fn is_export(&self, dialog: &Entity<ExportDialog>) -> bool {
        self.export.as_ref().is_some_and(|(d, _)| d == dialog)
    }

    fn choose_export_folder(
        &mut self,
        dialog: Entity<ExportDialog>,
        pending: Pending,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompt = Some(cx.t("export.pick").into());
        let rx = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt });
        cx.spawn_in(window, async move |ws, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(dir) = paths.into_iter().next()
            {
                let _ = ws.update_in(cx, |ws: &mut Workspace, window, cx| ws.export_to(dialog, dir, pending, window, cx));
            }
        })
        .detach();
    }

    /// Writes the files `dialog` showed into `dir`, asking first when that
    /// replaces files there (EX-7). The project's own folder is refused, so
    /// that export cannot write over the project (EX-9).
    fn export_to(
        &mut self,
        dialog: Entity<ExportDialog>,
        dir: PathBuf,
        pending: Pending,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_export(&dialog) {
            return;
        }
        let root = self.project.read(cx).project().root().to_path_buf();
        let paths: Vec<PathBuf> = pending.files.iter().map(|f| dir.join(&f.name)).collect();
        let target = dir.clone();
        let check = cx.background_spawn(async move {
            let inside = target.canonicalize().ok().zip(root.canonicalize().ok()).is_some_and(|(d, r)| d.starts_with(r));
            // A link is replaced too, even one to nothing.
            (inside, paths.iter().filter(|p| std::fs::symlink_metadata(p).is_ok()).count())
        });
        cx.spawn_in(window, async move |ws, cx| {
            let (inside, existing) = check.await;
            let _ = ws.update_in(cx, |ws: &mut Workspace, window, cx| {
                let lang = cx.lang();
                if !ws.is_export(&dialog) {
                    return;
                }
                if inside {
                    ws.notices.update(cx, |n, cx| n.error(lang.t("export.inside_project"), cx));
                    return;
                }
                if existing == 0 {
                    ws.write_export(dir, pending, window, cx);
                    return;
                }
                let msg = lang.t_args(
                    "export.overwrite",
                    &[("n", &i18n::format_int(existing)), ("path", &dir.display().to_string())],
                );
                let answers = [lang.t("export.overwrite_go"), lang.t("common.cancel")];
                let answers: Vec<&str> = answers.iter().map(String::as_str).collect();
                let rx = window.prompt(PromptLevel::Warning, &msg, None, &answers, cx);
                cx.spawn_in(window, async move |ws, cx| {
                    if let Ok(0) = rx.await {
                        let _ = ws.update_in(cx, |ws: &mut Workspace, window, cx| {
                            if ws.is_export(&dialog) {
                                ws.write_export(dir, pending, window, cx);
                            }
                        });
                    }
                })
                .detach();
            });
        })
        .detach();
    }

    fn write_export(&mut self, dir: PathBuf, pending: Pending, window: &mut Window, cx: &mut Context<Self>) {
        let lang = cx.lang();
        self.close_export(window, cx);
        self.state.last_profile = Some(pending.profile);
        self.save_state(cx);
        let (files, to) = (pending.files.clone(), dir.clone());
        let write = cx.background_spawn(async move {
            for f in files.iter() {
                // EX-9: export never changes the project; each file is written atomically.
                fsx::write_atomic(&to.join(&f.name), f.text.as_bytes()).map_err(|e| format!("{}: {e}", f.name))?;
            }
            Ok::<(), String>(())
        });
        cx.spawn(async move |ws, cx| {
            let r = write.await;
            let _ = ws.update(cx, |ws: &mut Workspace, cx| {
                ws.notices.update(cx, |n, cx| match r {
                    Ok(()) => {
                        let msg = lang.t_args(
                            "export.done",
                            &[
                                ("n", &i18n::format_int(pending.files.len())),
                                ("path", &dir.display().to_string()),
                                ("profile", &lang.t(pending.profile.key())),
                            ],
                        );
                        n.post_with(msg, pending.detail, false, true, Some(NoticeAction::OpenFolder(dir)), cx)
                    }
                    Err(e) => n.error(lang.t_args("export.failed", &[("error", &e)]), cx),
                })
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ rendering

    fn render_title_bar(&mut self, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let title = self.title(cx);
        let tree_visible = self.state.tree_visible;
        let inspector_visible = self.state.inspector_visible;
        // SH-5: centred, between two sides of equal width. A press in it
        // edits the text rather than moving the window.
        let search = div()
            .flex_none()
            .w(px(320.0))
            .max_w(gpui_kit::relative(0.4))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            // The field reports Enter and passes it on; taken here, so that
            // it is not typed as text over a selection.
            .on_action(|_: &text_input::Enter, _, _| {})
            .child(text_input::Input::new(&self.title_search).small());
        gpui_kit::component::TitleBar::new()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .overflow_hidden()
                    .child(div().text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).child(lang.t("app.name")))
                    .child(div().text_sm().text_color(c.muted).truncate().child(title)),
            )
            .child(search)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .justify_end()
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
                        Button::new("tb-inspector")
                            .ghost()
                            .small()
                            .icon(IconName::PanelRight)
                            .selected(inspector_visible)
                            .tooltip(lang.t("inspector.toggle"))
                            .on_click(
                                cx.listener(|ws, _, window, cx| ws.toggle_inspector(&ToggleInspector, window, cx)),
                            ),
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
            let (theirs, compare) = (path.clone(), path.clone());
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
                )
                .child(
                    div()
                        .id("conflict-compare")
                        .cursor_pointer()
                        .text_color(c.accent)
                        .child(lang.t("save.compare"))
                        .on_click(cx.listener(move |ws, _, _, cx| ws.open_compare(compare.clone(), cx))),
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

/// Whether a pane can show an item: one with text or children, not the trash.
fn opens_in_pane(p: &Project, id: &ItemId) -> bool {
    *id != p.manifest().trash && p.item(id).is_some_and(|it| it.kind.can_have_children())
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

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        let title_bar = self.render_title_bar(&c, cx);
        // SH-3: a narrow window has the inspector over the panes.
        let overlay = window.viewport_size().width.as_f32() < INSPECTOR_OVERLAY_BELOW;
        let inspector = self.state.inspector_visible.then(|| {
            div()
                .w(px(self.inspector_width()))
                .flex_none()
                .h_full()
                .when(overlay, |d| d.absolute().top_0().right_0().shadow_lg().occlude())
                .when(!overlay, |d| d.relative())
                // Like the tree, it re-renders only when it is notified.
                .child(self.inspector.clone().cached(StyleRefinement::default().size_full()))
                .child(
                    resize_handle::<ResizeInspector, ResizeInspector>("inspector-edge", Axis::Horizontal)
                        .inside(HandleEdge::Leading)
                        .on_drag(ResizeInspector, |drag, _, _, cx| cx.new(|_| drag.clone()))
                        .on_double_click(cx.listener(|ws, _, _, cx| {
                            ws.state.inspector_width = WorkspaceState::default().inspector_width;
                            ws.save_state(cx);
                            cx.notify();
                        })),
                )
        });
        let tree = self.state.tree_visible.then(|| {
            div()
                .relative()
                .w(px(self.tree_width()))
                .flex_none()
                .h_full()
                .on_drag_move(cx.listener(Self::drag_tree_edge))
                // The sidebar re-renders only when it is notified, not on every frame of the text.
                .child(match self.sidebar {
                    SidebarTab::Tree => self.tree.clone().cached(StyleRefinement::default().size_full()).into_any_element(),
                    SidebarTab::Search => {
                        self.search.clone().cached(StyleRefinement::default().size_full()).into_any_element()
                    }
                })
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
        let compare = self.render_compare(&c, cx);
        let finder = self.finder.as_ref().map(|(f, _)| f.clone());
        let snapshot_prompt = self.snapshot_prompt.as_ref().map(|(p, _)| p.clone());
        let import = self.import.as_ref().map(|(d, ..)| d.clone());
        let export = self.export.as_ref().map(|(d, _)| d.clone());
        let status = self.render_status_bar(&c, cx);
        let chooser = self.chooser.as_ref().map(|(ch, _)| ch.clone());
        let replace = self.replace.as_ref().map(|r| r.preview.clone());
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
            .on_action(cx.listener(|ws, _: &ToggleLockPane, w, cx| {
                ws.with_active(w, cx, |p, _, cx| {
                    let locked = !p.is_locked();
                    p.set_locked(locked, cx);
                })
            }))
            .on_action(cx.listener(|ws, _: &GoBack, w, cx| ws.with_active(w, cx, |p, w, cx| p.go(false, w, cx))))
            .on_action(cx.listener(|ws, _: &GoForward, w, cx| ws.with_active(w, cx, |p, w, cx| p.go(true, w, cx))))
            .on_action(cx.listener(|ws, _: &PreviousDocument, w, cx| {
                ws.with_active(w, cx, |p, w, cx| p.step_document(false, w, cx))
            }))
            .on_action(cx.listener(|ws, _: &NextDocument, w, cx| {
                ws.with_active(w, cx, |p, w, cx| p.step_document(true, w, cx))
            }))
            .on_action(cx.listener(|ws, _: &SplitAtCaret, w, cx| ws.split_document(false, w, cx)))
            .on_action(cx.listener(|ws, _: &SplitWithTitle, w, cx| ws.split_document(true, w, cx)))
            .on_action(cx.listener(|ws, _: &Merge, w, cx| ws.merge_documents(w, cx)))
            .on_action(cx.listener(|ws, _: &TakeSnapshot, w, cx| {
                let items = ws.subject(false, w, cx);
                ws.take_snapshots(items, "", w, cx)
            }))
            .on_action(cx.listener(|ws, _: &TakeSnapshotTitled, w, cx| ws.ask_snapshot_title(w, cx)))
            .on_action(cx.listener(Self::toggle_inspector))
            .on_action(cx.listener(|ws, _: &ToggleContinuous, w, cx| ws.toggle_continuous(w, cx)))
            .on_action(cx.listener(|ws, _: &QuickOpen, w, cx| ws.open_finder(FinderKind::Items, w, cx)))
            .on_action(cx.listener(|ws, _: &CommandPalette, w, cx| ws.open_finder(FinderKind::Commands, w, cx)))
            .on_action(cx.listener(|ws, _: &Find, w, cx| ws.find(false, w, cx)))
            .on_action(cx.listener(|ws, _: &Replace, w, cx| ws.find(true, w, cx)))
            .on_action(cx.listener(|ws, _: &FindNext, w, cx| ws.find_step(true, w, cx)))
            .on_action(cx.listener(|ws, _: &FindPrevious, w, cx| ws.find_step(false, w, cx)))
            .on_action(cx.listener(|ws, _: &FindInProject, w, cx| ws.find_in_project(w, cx)))
            // A text field takes these keys first, and hands them on when it
            // does not search itself: Mod+F, and Ctrl+H, or Cmd+Shift+F on macOS.
            .on_action(cx.listener(|ws, _: &text_input::Search, w, cx| ws.find(false, w, cx)))
            .on_action(cx.listener(|ws, _: &text_input::Replace, w, cx| match keymap::platform(cx) {
                Platform::Mac => ws.find_in_project(w, cx),
                Platform::Other => ws.find(true, w, cx),
            }))
            .on_action(cx.listener(|ws, _: &CopyForPosting, window, cx| ws.open_chooser(window, cx)))
            .on_action(cx.listener(|ws, _: &Export, window, cx| ws.open_export(None, window, cx)))
            .on_action(cx.listener(|ws, _: &ImportTextFiles, window, cx| ws.import_text_files(window, cx)))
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
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .relative()
                    .on_drag_move(cx.listener(Self::drag_inspector_edge))
                    .when_some(tree, |d, t| d.child(t))
                    .child(panes)
                    .when_some(inspector, |d, i| d.child(i)),
            )
            .child(status)
            .child(self.notices.clone())
            .when_some(chooser, |d, ch| d.child(ch))
            .when_some(replace, |d, r| d.child(r))
            .when_some(finder, |d, f| d.child(f))
            .when_some(snapshot_prompt, |d, p| d.child(p))
            .when_some(import, |d, p| d.child(p))
            .when_some(export, |d, p| d.child(p))
            .when_some(compare, |d, r| d.child(r))
            .when_some(recovery, |d, r| d.child(r))
    }
}

/// A dialog over the window: a heading, an explanation and its content.
fn dialog(id: &'static str, c: &Chrome, head: gpui_kit::Div, explain: gpui_kit::Div, content: AnyElement) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::black().opacity(0.3))
        .child(
            div()
                .id(id)
                .w(px(880.0))
                .max_w(gpui_kit::relative(0.94))
                .max_h(gpui_kit::relative(0.9))
                .overflow_y_scroll()
                .p_4()
                .rounded_lg()
                .bg(c.bg)
                .border_1()
                .border_color(c.border)
                .flex()
                .flex_col()
                .gap_3()
                .child(head)
                .child(explain)
                .child(content),
        )
        .into_any_element()
}

fn hash(b: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.hash(&mut h);
    h.finish()
}
