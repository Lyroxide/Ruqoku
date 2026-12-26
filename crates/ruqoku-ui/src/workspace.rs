pub(crate) mod band;
mod conflicts;
pub(crate) mod deferred;
mod detached;
mod documents;
mod find;
mod focus_mode;
mod layouts;
mod links;
mod names;
mod proofread;
mod render;
mod slips;
mod spine;
mod thread;
mod tiling;
mod transfer;
mod writing;

pub(crate) use spine::SPINE;
use deferred::Deferred;
use find::SearchScope;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{
    App, AppContext, Context, DragMoveEvent, Empty, Entity, EventEmitter, FocusHandle, Focusable, FutureExt,
    IntoElement, MouseUpEvent, Render, Subscription, Task, Window,
};

use ruqoku_core::collections::{CollectionRef, Subject};
use ruqoku_core::fsx;
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::project::backup::Schedule;
use ruqoku_core::project::{ItemId, ItemKind, Project, Repair, StoreError, WritingMode, display_title};
use ruqoku_core::search::{Field, ItemText, Matcher};
use ruqoku_core::save_queue::{Failure, SaveQueue, WriteError};
use ruqoku_core::layout::{self, Layout, MAX_PANES};
use ruqoku_core::recovery::RecoveredText;
use ruqoku_core::timestamp::Timestamp;
use ruqoku_core::keymap::{Scope, command};
use ruqoku_core::workspace::{INSPECTOR_WIDTHS, InspectorTab, PaneState, ViewKind, WindowState, WorkspaceState};
use ruqoku_editor::{EditorConfig, Translate};

use crate::actions::*;
use crate::collections::{CollectionForm, CollectionsEvent, CollectionsPanel};
use crate::compare_view::Versions;
use crate::diff_view::DiffView;
use crate::finder::{Finder, FinderEvent, FinderKind};
use crate::export_dialog::ExportDialog;
use crate::history_dialog::{HistoryDialog, HistoryEvent};
use crate::import_dialog::ImportDialog;
use crate::inspector::{Inspector, InspectorEvent};
use crate::notices::{Jump, NoticeAction, NoticeEvent, NoticeKind, Notices};
use crate::pane::{Pane, PaneEvent, collection_name, is_container};
use crate::placement;
use crate::posting::{Chooser, Taken};
use crate::project::{ProjectEvent, ProjectModel, ReachedTarget};
use crate::replace_preview::ReplacePreview;
use crate::search::{SearchPanel, SidebarTab};
use crate::settings_page::AppFiles;
use crate::snapshot_prompt::SnapshotPrompt;
use crate::web_prompt::WebPrompt;
use crate::stats_popover::{StatsEvent, StatsPopover};
use crate::tree::{TreeCommand, TreeEvent, TreeView};

#[derive(Clone, Debug)]
pub enum WorkspaceEvent {
    OpenSettings,
    OpenTargets,
    OpenFocusPresets,
    OpenEditorSettings,
    OpenLook,
    BackupDue,
    Close,
    Quit,
}

pub const TREE_WIDTHS: (f32, f32) = (160.0, 480.0);

const CLOSE_STEP_TIMEOUT: Duration = Duration::from_secs(5);

enum Flushed {
    Saved,
    HeldByConflict,
}

#[derive(Clone)]
struct ResizeInspector {
    tree_width_at_grab: Option<f32>,
}

impl Render for ResizeInspector {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

#[derive(Clone)]
struct ResizeTree {
    details_width_at_grab: Option<f32>,
}

impl Render for ResizeTree {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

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

struct ConflictCompare {
    path: PathBuf,
    title: String,
    view: Entity<DiffView>,
}

struct PendingReplace {
    preview: Entity<ReplacePreview>,
    matcher: Matcher,
    fields: Vec<Field>,
    with: String,
    texts: Vec<ItemText>,
    _sub: Subscription,
}

struct PendingImport {
    dialog: Entity<ImportDialog>,
    beside: Option<ItemId>,
    _sub: Subscription,
}

/// Where the keyboard was when the finder opened.
#[derive(Clone, Default)]
struct FinderFrom {
    tree: bool,
    chosen: Vec<ItemId>,
    reveal: Option<ItemId>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum InspectSource {
    #[default]
    Pane,
    Tree,
    Collections,
}

pub struct Workspace {
    project: Entity<ProjectModel>,
    state: WorkspaceState,
    focus: FocusHandle,
    tree: Entity<TreeView>,
    collections: Entity<CollectionsPanel>,
    collection_form: Entity<CollectionForm>,
    search: Entity<SearchPanel>,
    proofread: Entity<proofread::Panel>,
    sidebar: SidebarTab,
    replace: Option<PendingReplace>,
    ruby_review: Option<names::RubyReview>,
    new_name: Option<(String, Option<String>)>,
    new_link: Option<links::NewLink>,
    inspector: Entity<Inspector>,
    inspect_source: InspectSource,
    inspect_result: Option<ItemId>,
    layout: Layout<Slot>,
    detached: Vec<detached::Detached>,
    tile_preview: Option<tiling::Tile>,
    pressed_in_panes: bool,
    toolbar_takes_drop: bool,
    active: usize,
    recovery: Vec<(RecoveredText, Entity<DiffView>)>,
    recovery_focus: FocusHandle,
    compare: Option<ConflictCompare>,
    compare_focus: FocusHandle,
    finder: Option<(Entity<Finder>, Subscription)>,
    finder_from: FinderFrom,
    snapshot_prompt: Option<(Entity<SnapshotPrompt>, Subscription)>,
    snapshots: Deferred,
    merging: Deferred,
    web_prompt: Option<(Entity<WebPrompt>, Subscription)>,
    templates: Option<(Entity<crate::templates::Dialog>, Subscription)>,
    import: Option<PendingImport>,
    export: Option<(Entity<ExportDialog>, Subscription)>,
    print_layout: ruqoku_core::book::Layout,
    notices: Entity<Notices>,
    chooser: Option<(Entity<Chooser>, Subscription)>,
    stats: Option<(Entity<StatsPopover>, Subscription)>,
    history: Option<(Entity<HistoryDialog>, Subscription)>,
    save_seen: u64,
    reported: HashSet<&'static str>,
    rescued: HashMap<PathBuf, u64>,
    resizing: bool,
    restoring: bool,
    window_save: Option<Task<()>>,
    copying: Option<Task<()>>,
    focus_mode: Option<focus_mode::FocusMode>,
    /// The document focus mode was asked for while it was being read: it
    /// is entered once the active pane shows it.
    focus_on_open: Option<ItemId>,
    spine: spine::Spine,
    slips: slips::Slips,
    band: Entity<band::Band>,
    thread: Option<thread::Following>,
    writing: writing::Writing,
    before_search: Option<SidebarTab>,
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
        let mut state = WorkspaceState::load(&project.workspace_path());
        let first = if state == WorkspaceState::default() { first_document(&project) } else { None };
        state.card_face.prune(project.manifest());
        let project = cx.new(|cx| ProjectModel::new(project, cx));
        let notices = cx.new(|_| Notices::default());
        let tree = cx.new(|cx| TreeView::new(project.clone(), notices.clone(), &state.expanded, state.tree_root.clone(), window, cx));
        let this = cx.weak_entity();
        tree.update(cx, |t, _| {
            t.set_panes(Rc::new(move |cx: &App| {
                let Some(ws) = this.upgrade() else { return Default::default() };
                let ws = ws.read(cx);
                (ws.pane_titles(cx), ws.can_add_pane())
            }))
        });
        let tab = state.inspector_tab.unwrap_or_default();
        let inspector = cx.new(|cx| Inspector::new(project.clone(), notices.clone(), tab, window, cx));
        let collections = cx.new(|cx| CollectionsPanel::new(project.clone(), notices.clone(), cx));
        let collection_form = cx.new(|cx| CollectionForm::new(collections.clone(), cx));
        let search = cx.new(|cx| SearchPanel::new(project.clone(), window, cx));
        let proofread = cx.new(|cx| proofread::Panel::new(project.clone(), state.last_proofread.as_ref(), window, cx));
        let tree_focus = tree.read(cx).focus_handle(cx);
        let collections_focus = collections.read(cx).focus_handle(cx);
        let mut backup_warning = None;
        let subs = vec![
            Self::watch_windows(window, cx),
            cx.subscribe_in(&tree, window, Self::on_tree_event),
            cx.subscribe_in(&collections, window, Self::on_collections_event),
            cx.subscribe_in(&search, window, Self::on_search_event),
            cx.subscribe_in(&proofread, window, Self::on_proofread),
            cx.on_focus_in(&tree_focus, window, |ws: &mut Self, window, cx| {
                if ws.inspect_source != InspectSource::Tree {
                    ws.inspect_source = InspectSource::Tree;
                    ws.update_inspector(window, cx);
                }
            }),
            cx.on_focus_in(&collections_focus, window, |ws: &mut Self, window, cx| {
                if ws.inspect_source != InspectSource::Collections {
                    ws.inspect_source = InspectSource::Collections;
                    ws.update_inspector(window, cx);
                }
            }),
            cx.subscribe_in(&inspector, window, |ws: &mut Self, _, ev: &InspectorEvent, window, cx| match ev {
                InspectorEvent::Changed => ws.save_state(cx),
                InspectorEvent::Memo(memo, act) => ws.do_memo(memo, *act, window, cx),
                InspectorEvent::MemosChanged => ws.memos_changed(window, cx),
                InspectorEvent::Compare { item, versions } => ws.compare_versions(item, versions, window, cx),
                InspectorEvent::JumpComment { item, comment_id, range } => {
                    ws.jump_comment(item, comment_id.clone(), range.clone(), window, cx);
                }
                InspectorEvent::AddComment(item) => ws.add_comment_for(item, window, cx),
                InspectorEvent::OpenInOther { item, range } => ws.open_beside(item, range.clone(), window, cx),
                InspectorEvent::Select { item, range } => ws.select_text(item, range.clone(), window, cx),
                InspectorEvent::Follow(target) => ws.follow_link(Some(ws.active), target, window, cx),
                InspectorEvent::Thread(id) => ws.open_thread(id, window, cx),
            }),
            cx.subscribe_in(&notices, window, |ws: &mut Self, _, ev: &NoticeEvent, window, cx| match ev {
                NoticeEvent::Show(j) => ws.jump(j.clone(), window, cx),
                NoticeEvent::Action(NoticeAction::SaveRepairs) => ws.save_repairs(cx),
                NoticeEvent::Action(NoticeAction::OpenFolder(dir)) => cx.open_with_system(dir),
                NoticeEvent::Action(NoticeAction::OpenPage(id)) => ws.open_beside(id, None, window, cx),
                NoticeEvent::Action(NoticeAction::OpenSettings) => cx.emit(WorkspaceEvent::OpenSettings),
                NoticeEvent::Action(NoticeAction::UndoMemo(key)) => ws.undo_memo(*key, window, cx),
                NoticeEvent::KeysLeft => ws.restore_focus(window, cx),
                NoticeEvent::Action(NoticeAction::UndoTree(step)) => {
                    if ws.project.read(cx).project().next_undo() != Some(*step) {
                        return ws.refused(StoreError::Changed, cx);
                    }
                    if let Some(Err(e)) = ws.project.update(cx, |p, cx| p.undo_tree(false, cx)) {
                        ws.refused(e, cx);
                    }
                    ws.inspector.update(cx, |i, cx| i.snapshots_changed(window, cx));
                    cx.notify();
                }
            }),
            cx.observe(&project, |ws: &mut Self, project, cx| {
                if ws.state.card_face.prune(project.read(cx).project().manifest()) {
                    ws.sync_card_face(cx);
                }
                let step = project.read(cx).project().next_undo();
                ws.notices.update(cx, |n, cx| n.keep_undo(step, cx));
                cx.notify();
            }),
            cx.subscribe(&project, move |ws: &mut Self, _, ev: &ProjectEvent, cx| match ev {
                ProjectEvent::Repaired => ws.load_report(cx),
                ProjectEvent::TextChanged(id, _) => {
                    ws.notices.update(cx, |n, cx| n.hover(false, cx));
                    if ws.active_pane().read(cx).item() == Some(id) {
                        ws.typed(cx);
                    }
                    cx.notify();
                }
                ProjectEvent::Counted | ProjectEvent::Loaded(..) | ProjectEvent::BatchLoaded(..) => cx.notify(),
                ProjectEvent::TargetReached(which) => ws.on_target_reached(which, cx),
                ProjectEvent::HistoryFailed(e) => {
                    let lang = cx.lang();
                    let msg = lang.t_args("history.write_failed", &[("error", &e.message(lang))]);
                    ws.notices.update(cx, |n, cx| n.error(msg, cx));
                }
                ProjectEvent::BackupWarning(message) => {
                    // One notice until the drive is available again, even
                    // if the writer dismisses it and keeps typing.
                    if backup_warning.as_ref().map(|(_, text)| text) == message.as_ref() {
                        return;
                    }
                    ws.notices.update(cx, |n, cx| {
                        if let Some((id, _)) = backup_warning.take() {
                            n.dismiss(id, cx);
                        }
                        if let Some(text) = message {
                            n.error(text.clone(), cx);
                            backup_warning = n.list().last().map(|notice| (notice.id, text.clone()));
                        }
                    });
                }
                ProjectEvent::Captured(id, outcome) => ws.captured(id, *outcome, cx),
                ProjectEvent::PlainChanged(..)
                | ProjectEvent::PlainSaved(_)
                | ProjectEvent::CommentsChanged(_)
                | ProjectEvent::SnapshotTaken(..)
                | ProjectEvent::PictureChanged(_)
                | ProjectEvent::PageChanged(_)
                | ProjectEvent::Capturing(_)
                | ProjectEvent::ThumbnailDone(_) => {}
            }),
            cx.observe_self(Self::sync_band),
            cx.observe_window_bounds(window, |ws: &mut Self, window, cx| ws.window_moved(window, cx)),
            cx.observe_global_in::<EditorConfig>(window, |ws: &mut Self, window, cx| {
                if ws.focus_mode.is_some() {
                    ws.sync_focus_look(window, cx);
                }
            }),
            cx.observe_global_in::<crate::focus::Presets>(window, |ws: &mut Self, window, cx| {
                if ws.focus_mode.is_some() {
                    ws.sync_focus_look(window, cx);
                }
            }),
        ];
        let band = {
            let (this, project) = (cx.weak_entity(), project.clone());
            cx.new(|cx| band::Band::new(this, project, cx))
        };
        let saved = state.layout().unwrap_or_else(|| {
            let view = first.is_some().then_some(ViewKind::Editor);
            let subject = first.iter().cloned().collect();
            Layout::single(PaneState { item: first, view, subject, ..PaneState::default() })
        });
        let layout = saved.map_ref(|s| make_slot(&project, &notices, s, &state, window, cx));
        if let Some(e) = cx.try_global::<crate::app::EmergencyWriter>() {
            e.0.register(project.read(cx).project().root(), project.read(cx).queue());
        }
        let mut ws = Workspace {
            project,
            state,
            focus: cx.focus_handle(),
            tree,
            collections,
            collection_form,
            search,
            proofread,
            sidebar: SidebarTab::Tree,
            replace: None,
            ruby_review: None,
            new_name: None,
            new_link: None,
            inspector,
            inspect_source: InspectSource::Pane,
            inspect_result: None,
            layout,
            detached: Vec::new(),
            tile_preview: None,
            pressed_in_panes: false,
            toolbar_takes_drop: false,
            active: 0,
            recovery: Vec::new(),
            recovery_focus: cx.focus_handle(),
            compare: None,
            compare_focus: cx.focus_handle(),
            finder: None,
            finder_from: FinderFrom::default(),
            snapshot_prompt: None,
            snapshots: Deferred::default(),
            merging: Deferred::default(),
            web_prompt: None,
            templates: None,
            import: None,
            export: None,
            print_layout: Default::default(),
            notices,
            chooser: None,
            stats: None,
            history: None,
            save_seen: u64::MAX,
            reported: HashSet::new(),
            rescued: HashMap::new(),
            resizing: false,
            restoring: false,
            window_save: None,
            copying: None,
            focus_mode: None,
            focus_on_open: None,
            spine: Default::default(),
            slips: Default::default(),
            band,
            thread: None,
            writing: Default::default(),
            before_search: None,
            _subs: subs,
        };
        ws.poll_background_state(cx);
        ws.restore_panes(&saved, ws.state.active_pane, window, cx);
        let detached = std::mem::take(&mut ws.state.detached);
        ws.restore_detached(detached, window, cx);
        ws.tell_memos(window, cx);
        ws.activated(window, cx);
        ws.restore_focus(window, cx);
        ws.load_report(cx);
        ws.settings_report(cx);
        ws.offer_recovered(window, cx);
        ws
    }

    fn restore_panes(&mut self, saved: &Layout<PaneState>, active: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.restoring = true;
        self.active = active.min(self.layout.count() - 1);
        for (slot, state) in self.layout.panes().into_iter().zip(saved.panes()) {
            slot.pane.update(cx, |p, cx| p.restore(state, window, cx));
        }
        self.restoring = false;
    }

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

    /// Settings that could not be read may have held this project's backup
    /// schedule. Nothing else would show that it no longer runs.
    fn settings_report(&mut self, cx: &mut Context<Self>) {
        if !cx.try_global::<AppFiles>().is_some_and(AppFiles::settings_unreadable) {
            return;
        }
        let project = self.project.read(cx).backups.key();
        let backups = &cx.global::<EditorConfig>().settings().backups;
        let backed_up = backups.get(project).is_some_and(|b| b.schedule != Schedule::Off);
        let text = cx.t(if backed_up { "settings.unreadable_notice" } else { "settings.unreadable_no_backup" });
        let action = Some(NoticeAction::OpenSettings);
        self.notices.update(cx, |n, cx| n.post_with(text, Vec::new(), NoticeKind::Error, true, action, cx));
    }

    fn rescan_report(&mut self, repairs: &[Repair], cx: &mut Context<Self>) {
        let mut kinds: Vec<&'static str> = repairs.iter().map(|r| r.kind.key()).collect();
        kinds.sort();
        kinds.dedup();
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
        let kind = NoticeKind::Information;
        self.notices.update(cx, |n, cx| n.post_with(lang.t(title), detail, kind, true, action, cx));
    }

    fn save_repairs(&mut self, cx: &mut Context<Self>) {
        let n = self.project.update(cx, |m, cx| m.save_repairs(cx));
        if n > 0 {
            let text = cx.t("load.repairs_saved");
            self.notices.update(cx, |no, cx| no.done(text, cx));
        }
    }

    fn poll_background_state(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(250)).await;
                let Ok(()) = this.update(cx, |ws: &mut Workspace, cx| {
                    let v = ws.project.read(cx).queue().version();
                    if v != ws.save_seen {
                        ws.save_seen = v;
                        ws.refresh_window_status(cx);
                        cx.notify();
                    }
                    ws.check_outside(cx);
                    ws.project.update(cx, |p, cx| {
                        p.check_day_rollover(Timestamp::now(), cx);
                    });
                    if ws.project.read(cx).daily_due(false, cx).is_some() {
                        cx.emit(WorkspaceEvent::BackupDue);
                    }
                }) else {
                    break;
                };
            }
        })
        .detach();
    }

    pub fn project(&self) -> &Entity<ProjectModel> {
        &self.project
    }

    pub fn tree(&self) -> &Entity<TreeView> {
        &self.tree
    }

    pub fn collections(&self) -> &Entity<CollectionsPanel> {
        &self.collections
    }

    pub fn notices(&self) -> &Entity<Notices> {
        &self.notices
    }

    pub fn search(&self) -> &Entity<SearchPanel> {
        &self.search
    }

    pub fn finder(&self) -> Option<&Entity<Finder>> {
        self.finder.as_ref().map(|(f, _)| f)
    }

    pub fn import_dialog(&self) -> Option<&Entity<ImportDialog>> {
        self.import.as_ref().map(|p| &p.dialog)
    }

    pub fn export_dialog(&self) -> Option<&Entity<ExportDialog>> {
        self.export.as_ref().map(|(d, _)| d)
    }

    pub fn last_import(&self) -> Option<&ruqoku_core::import::Choice> {
        self.state.last_import.as_ref()
    }

    pub fn chooser(&self) -> Option<&Entity<Chooser>> {
        self.chooser.as_ref().map(|(c, _)| c)
    }

    pub fn snapshot_prompt(&self) -> Option<&Entity<SnapshotPrompt>> {
        self.snapshot_prompt.as_ref().map(|(p, _)| p)
    }

    pub fn web_prompt(&self) -> Option<&Entity<WebPrompt>> {
        self.web_prompt.as_ref().map(|(p, _)| p)
    }

    pub fn stats_popover(&self) -> Option<&Entity<StatsPopover>> {
        self.stats.as_ref().map(|(s, _)| s)
    }

    pub fn writing_history(&self) -> Option<&Entity<HistoryDialog>> {
        self.history.as_ref().map(|(h, _)| h)
    }

    pub fn sidebar(&self) -> SidebarTab {
        self.sidebar
    }

    pub fn replace_preview(&self) -> Option<&Entity<ReplacePreview>> {
        self.replace.as_ref().map(|r| &r.preview)
    }

    /// The places listed to add ruby to names, while they are shown.
    pub fn ruby_review(&self) -> Option<&Entity<ReplacePreview>> {
        self.ruby_review.as_ref().map(|r| &r.preview)
    }

    pub fn inspector(&self) -> &Entity<Inspector> {
        &self.inspector
    }

    pub fn panes(&self) -> Vec<Entity<Pane>> {
        self.layout.panes().iter().map(|s| s.pane.clone()).collect()
    }

    fn can_add_pane(&self) -> bool {
        self.layout.count() + self.detached.len() < MAX_PANES
    }

    pub fn pane_titles(&self, cx: &App) -> Vec<String> {
        let p = self.project.read(cx).project();
        self.layout.panes().iter().map(|s| Self::pane_title(s.pane.read(cx), p, cx)).collect()
    }

    fn pane_title(pane: &Pane, p: &Project, cx: &App) -> String {
        let lang = cx.lang();
        match pane.pane_subject() {
            None => None,
            Some(Subject::Collection(col)) => collection_name(&col, p, lang),
            Some(Subject::Items(items)) => match items.as_slice() {
                [] => None,
                [one] => p.item(one).map(|it| display_title(it, lang)),
                many => Some(lang.t_args("pane.n_gathered", &[("n", &i18n::format_int(many.len()))])),
            },
        }
        .unwrap_or_else(|| lang.t("tree.pane_empty"))
    }

    fn pane_at(&self, i: usize) -> Option<Entity<Pane>> {
        self.layout.get(i).map(|s| s.pane.clone())
    }

    pub fn active_pane(&self) -> &Entity<Pane> {
        &self.layout.panes()[self.active.min(self.layout.count() - 1)].pane
    }

    pub fn root(&self, cx: &App) -> PathBuf {
        self.project.read(cx).project().root().to_path_buf()
    }

    pub fn title(&self, cx: &App) -> String {
        self.project.read(cx).project().manifest().title.clone()
    }

    pub fn queue(&self, cx: &App) -> Arc<SaveQueue> {
        self.project.read(cx).queue().clone()
    }

    pub fn manuscript_chars(&mut self, cx: &mut App) -> Option<usize> {
        self.project.update(cx, |p, cx| p.manuscript_count(cx))
    }

    fn on_pane_event(&mut self, pane: &Entity<Pane>, ev: &PaneEvent, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.layout.panes().iter().position(|s| s.pane == *pane);
        if index.is_none() {
            let Some(handle) = self.pane_window(pane, cx) else { return };
            match ev {
                PaneEvent::Changed if pane.read(cx).view_kind().is_none() => {
                    return self.close_pane_window(handle, window, cx);
                }
                PaneEvent::Changed => return self.save_state(cx),
                PaneEvent::ToggleWindow => return self.return_pane(handle, window, cx),
                PaneEvent::Close => return self.close_pane_window(handle, window, cx),
                PaneEvent::OpenAlone(id) | PaneEvent::OpenInOther(id) => {
                    return self.open_from_sidebar(id, false, true, window, cx);
                }
                PaneEvent::Follow(target) => return self.follow_link(None, target, window, cx),
                PaneEvent::SearchProject(words, opts) => {
                    window.activate_window();
                    return self.search_in(SearchScope::Project, Some(words.clone()), *opts, window, cx);
                }
                PaneEvent::Run(command, item) => {
                    return self.run_tree_command(*command, vec![item.clone()], window, cx);
                }
                PaneEvent::OpenEditorSettings => {
                    window.activate_window();
                    return cx.emit(WorkspaceEvent::OpenEditorSettings);
                }
                PaneEvent::Trace(_) | PaneEvent::TakeMemo(_) | PaneEvent::NoteOpened { .. }
                | PaneEvent::Reveal(_) | PaneEvent::ShowCollections | PaneEvent::ShowProofread => {
                    window.activate_window()
                }
                PaneEvent::Looked | PaneEvent::Traced(_) => {}
                // Only project-wide settings and explicit tree selections
                // cross windows. Focus and navigation stay local.
                PaneEvent::CardsLayoutChanged(_) | PaneEvent::ToggleCardField(_)
                | PaneEvent::OutlineConfigChanged(_) | PaneEvent::SelectInTree(_) | PaneEvent::Trash(_) => {}
                _ => return,
            }
        }
        let i = index.unwrap_or(self.active);
        match ev {
            PaneEvent::Activated => {
                self.inspect_source = InspectSource::Pane;
                self.inspect_result = None;
                if self.active != i {
                    self.active = i;
                    self.save_state(cx);
                }
                self.activated(window, cx);
            }
            PaneEvent::Changed => {
                if i == self.active {
                    self.remember_view(pane, cx);
                    self.activated(window, cx);
                }
                if !self.restoring {
                    self.save_state(cx);
                }
            }
            PaneEvent::SelectionChanged => {
                if i == self.active {
                    self.inspect_source = InspectSource::Pane;
                    self.inspect_result = None;
                    self.mark_picked(cx);
                    self.update_inspector(window, cx);
                }
            }
            PaneEvent::ActiveCommentChanged(cid) => {
                if i == self.active {
                    let cid = cid.clone();
                    self.inspector.update(cx, |ins, cx| ins.set_active_comment(cid, cx));
                }
            }
            PaneEvent::SplitRight => self.split(i, layout::Dir::Right, window, cx),
            PaneEvent::SplitDown => self.split(i, layout::Dir::Down, window, cx),
            PaneEvent::ToggleWindow => self.move_to_window(i, window, cx),
            PaneEvent::Close => self.close_pane(i, window, cx),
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
                self.save_state(cx);
            }
            PaneEvent::DroppedFiles(paths) => self.drop_references(pane, paths.clone(), window, cx),
            PaneEvent::SelectInTree(id) => self.tree.update(cx, |t, cx| t.select_and_show(id, cx)),
            PaneEvent::Reveal(id) => self.reveal_in_tree(id, window, cx),
            PaneEvent::ShowCollections => self.show_sidebar(SidebarTab::Collections, window, cx),
            PaneEvent::ShowProofread => self.show_proofread(window, cx),
            PaneEvent::OpenAlone(id) => {
                pane.update(cx, |p, cx| {
                    p.open(id, window, cx);
                    p.focus(window, cx);
                });
            }
            PaneEvent::OpenInOther(id) => {
                self.open_in_other_pane(i, id, false, window, cx);
            }
            PaneEvent::Follow(target) => self.follow_link(Some(i), target, window, cx),
            PaneEvent::CardsLayoutChanged(layout) => {
                let clamped = layout.clamped();
                self.state.cards = clamped;
                for p in self.all_panes(cx) {
                    p.update(cx, |p, cx| p.set_cards_layout(clamped, cx));
                }
                self.save_state(cx);
            }
            PaneEvent::ToggleCardField(field) => {
                self.state.card_face.toggle(field.clone());
                self.sync_card_face(cx);
            }
            PaneEvent::OutlineConfigChanged(config) => {
                let clean = config.sanitized_for(&self.project.read(cx).project().manifest().custom_fields);
                self.state.outline = clean.clone();
                for p in self.all_panes(cx) {
                    p.update(cx, |p, cx| p.set_outline_config(clean.clone(), cx));
                }
                self.save_state(cx);
            }
            PaneEvent::FindBeyond { forward } => self.find_beyond(i, *forward, window, cx),
            PaneEvent::SearchProject(words, opts) => {
                self.activate_pane(i, window, cx);
                self.search_in(SearchScope::Project, Some(words.clone()), *opts, window, cx);
            }
            PaneEvent::Run(command, item) => self.run_tree_command(*command, vec![item.clone()], window, cx),
            PaneEvent::Trash(id) => self.tree.update(cx, |t, cx| t.trash(std::slice::from_ref(id), cx)),
            PaneEvent::OpenEditorSettings => cx.emit(WorkspaceEvent::OpenEditorSettings),
            PaneEvent::RestoreSnapshot { item, snapshot } => {
                let (item, snapshot) = (item.clone(), snapshot.clone());
                self.inspector.update(cx, |i, cx| i.restore_snapshot(item, snapshot, window, cx));
            }
            PaneEvent::ComparePresented(p) => {
                self.state.compare = Some(*p);
                self.save_state(cx);
            }
            PaneEvent::Looked => {
                if i == self.active {
                    self.slips_looked(cx);
                }
                self.band_looked(cx);
            }
            PaneEvent::Traced(at) => self.trace_held(at.as_ref(), cx),
            PaneEvent::Trace(page) => self.toggle_kept_trace(Some(page.clone()), cx),
            PaneEvent::TakeMemo(memo) => self.take_memo(memo, cx),
            PaneEvent::NoteOpened { item, comments } => self.open_note(i, item, comments, window, cx),
        }
    }

    fn compare_versions(&mut self, item: &ItemId, versions: &Versions, window: &mut Window, cx: &mut Context<Self>) {
        let shown_here = self.active_pane().read(cx).item() == Some(item);
        let Some(i) = (if shown_here { Some(self.active) } else { self.unlocked_pane(window, cx) }) else { return };
        let Some(pane) = self.pane_at(i) else { return };
        let presentation = self.state.compare.unwrap_or_default();
        pane.update(cx, |p, cx| {
            p.compare_versions(item.clone(), versions.clone(), presentation, window, cx);
            p.focus(window, cx);
        });
        self.activate_pane(i, window, cx);
    }

    fn activated(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (n, active) = (self.layout.count(), self.active);
        let can_split = self.can_add_pane();
        for (k, pane) in self.panes().into_iter().enumerate() {
            pane.update(cx, |p, cx| p.arrange(n > 1 && k == active, can_split, n > 1, cx));
        }
        self.sync_focus_look(window, cx);
        let item = self.active_pane().read(cx).item().cloned();
        self.tree.update(cx, |t, cx| t.set_current(item, cx));
        // A view restored with nothing chosen in the tree has its subject
        // chosen there, as if it had just been opened from the tree: its
        // item, or each item of the multi-selection it was opened on, so a
        // header counting the items matches the rows chosen. A
        // continuous view leaves the tree be, as its tree mark and inspector
        // follow the caret's document; a chosen row would hold the
        // inspector on it.
        let pane = self.active_pane().read(cx);
        let mut subject = if pane.is_continuous() { Vec::new() } else { pane.subject() };
        let (p, listed) = (self.project.read(cx).project(), self.tree.read(cx).root());
        subject.retain(|id| p.root_of(id).as_ref() == Some(listed));
        self.tree.update(cx, |t, cx| {
            if t.selection(cx).is_empty() && !subject.is_empty() {
                t.select_items(&subject, cx);
            }
        });
        self.mark_picked(cx);
        self.update_inspector(window, cx);
        cx.notify();
    }

    /// Marks in the tree what the active pane shows: the container
    /// it lays out and the cards or rows chosen in it.
    fn mark_picked(&mut self, cx: &mut Context<Self>) {
        let marked = self.active_pane().read(cx).marked(cx);
        self.tree.update(cx, |t, cx| t.set_shown(marked, cx));
    }

    fn update_inspector(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = match self.inspect_source {
            InspectSource::Tree => self.tree.read(cx).selection(cx),
            InspectSource::Collections => self.collections.read(cx).selection(),
            InspectSource::Pane => {
                if let Some(id) = &self.inspect_result {
                    vec![id.clone()]
                } else {
                    self.active_pane().read(cx).inspected_items(cx)
                }
            }
        };
        let one = match items.as_slice() {
            [one] => Some(one.clone()),
            _ => None,
        };
        self.tree.update(cx, |t, cx| t.set_inspected(one, cx));
        self.inspector.update(cx, |i, cx| i.set_items(items, window, cx));
    }

    pub fn open_in(&mut self, i: usize, id: &ItemId, focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open_item(i, id, focus, true, window, cx);
    }

    fn open_text(&mut self, i: usize, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.pane_at(i) else { return };
        let shows = pane.read(cx).shows(id);
        let stays = shows && pane.read(cx).view_kind() == Some(ViewKind::Editor);
        if !stays && !matches!(self.view_for(id, cx), ViewKind::Cards | ViewKind::Outline) {
            return self.open_in(i, id, false, window, cx);
        }
        self.inspect_result = None;
        self.leave_thread(window, cx);
        if !shows {
            pane.update(cx, |p, cx| p.open(id, window, cx));
        }
    }

    fn open_from_sidebar(
        &mut self,
        item: &ItemId,
        focus: bool,
        scrolls: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.project.read(cx).project().opens_in_pane(item) {
            return;
        }
        self.leave_thread(window, cx);
        let pane = self.active_pane().clone();
        let here = {
            let p = pane.read(cx);
            p.is_locked() && p.subject() == std::slice::from_ref(item)
        };
        if here {
            if focus {
                pane.update(cx, |p, cx| p.focus(window, cx));
            }
            return;
        }
        let Some(i) = self.unlocked_pane(window, cx) else { return };
        self.open_item(i, item, focus, scrolls, window, cx);
        self.activate_pane(i, window, cx);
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
        self.leave_thread(window, cx);
        let view = self.view_for(id, cx);
        let Some(pane) = self.pane_at(i) else { return };
        let (view_kind, shows, same_subject) = {
            let pn = pane.read(cx);
            (pn.view_kind(), pn.shows(id), pn.subject() == std::slice::from_ref(id))
        };
        if view_kind == Some(ViewKind::Continuous) && (same_subject || (scrolls && shows)) {
            pane.update(cx, |p, cx| p.reveal(id, cx));
        } else {
            match view {
                ViewKind::Editor => {
                    if view_kind != Some(ViewKind::Editor) || !shows {
                        pane.update(cx, |p, cx| p.open(id, window, cx));
                    }
                }
                ViewKind::Continuous => {
                    pane.update(cx, |p, cx| p.open_continuous(vec![id.clone()], window, cx));
                }
                ViewKind::Cards => {
                    if view_kind != Some(ViewKind::Cards) || !same_subject {
                        pane.update(cx, |p, cx| p.open_cards(vec![id.clone()], window, cx));
                    }
                }
                ViewKind::Outline => {
                    if view_kind != Some(ViewKind::Outline) || !same_subject {
                        pane.update(cx, |p, cx| p.open_outline(vec![id.clone()], window, cx));
                    }
                }
            }
        }
        if focus {
            pane.update(cx, |p, cx| p.focus(window, cx));
        }
    }

    fn open_in_other_pane(
        &mut self,
        source: usize,
        id: &ItemId,
        text: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        if !self.project.read(cx).project().opens_in_pane(id) {
            return None;
        }
        let n = self.layout.count();
        let target = (1..n).map(|k| (source + k) % n).find(|&i| !self.is_locked(i, cx)).or_else(|| {
            match self.insert_pane(source, layout::Dir::Right, &PaneState::default(), false, window, cx) {
                Some(created) => {
                    if created <= self.active {
                        self.active += 1;
                    }
                    self.activated(window, cx);
                    Some(created)
                }
                None => {
                    let msg = cx.t("pane.all_locked");
                    self.notices.update(cx, |n, cx| n.text(msg, cx));
                    None
                }
            }
        });
        let target = target?;
        if text {
            self.open_text(target, id, window, cx);
        } else {
            self.open_in(target, id, false, window, cx);
        }
        self.save_state(cx);
        Some(target)
    }

    fn open_beside(
        &mut self,
        item: &ItemId,
        range: Option<std::ops::Range<ruqoku_core::doc::Pos>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(i) = self.open_in_other_pane(self.active, item, range.is_some(), window, cx) else { return };
        if let (Some(range), Some(pane)) = (range, self.pane_at(i)) {
            pane.update(cx, |p, cx| p.select_in(item, range, cx));
        }
    }

    fn view_for(&self, id: &ItemId, cx: &App) -> ViewKind {
        let p = self.project.read(cx).project();
        match p.item(id).map(|it| it.kind) {
            Some(ItemKind::Text) if !is_container(p, id) => ViewKind::Editor,
            Some(ItemKind::Text) => self.state.views.get(id).copied().unwrap_or(ViewKind::Editor),
            Some(ItemKind::Folder | ItemKind::Root) => self.state.views.get(id).copied().unwrap_or(ViewKind::Continuous),
            Some(kind) if kind.is_reference() => ViewKind::Editor,
            _ => ViewKind::Continuous,
        }
    }

    fn remember_view(&mut self, pane: &Entity<Pane>, cx: &App) {
        let Some((id, view)) = pane.read(cx).subject_view() else { return };
        if is_container(self.project.read(cx).project(), &id) {
            self.state.views.insert(id, view);
        }
    }

    fn open_in_next(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(next) = self.next_unlocked(window, cx) else { return };
        let scrolls = cx.global::<EditorConfig>().settings().tree_click_scrolls;
        self.open_item(next, id, false, scrolls, window, cx);
        self.active = next;
        self.activated(window, cx);
        self.save_state(cx);
    }

    fn is_locked(&self, i: usize, cx: &App) -> bool {
        self.pane_at(i).is_some_and(|p| p.read(cx).is_locked())
    }

    fn unlocked_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        let n = self.layout.count();
        match (0..n).map(|k| (self.active + k) % n).find(|&i| !self.is_locked(i, cx)) {
            Some(i) => Some(i),
            None if self.can_add_pane() => Some(self.split_keeping_focus(window, cx)),
            None => {
                let msg = cx.t("pane.all_locked");
                self.notices.update(cx, |n, cx| n.text(msg, cx));
                None
            }
        }
    }

    fn next_unlocked(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        let n = self.layout.count();
        match (1..n).map(|k| (self.active + k) % n).find(|&i| !self.is_locked(i, cx)) {
            Some(i) => Some(i),
            None if self.can_add_pane() => Some(self.split_keeping_focus(window, cx)),
            None => self.unlocked_pane(window, cx),
        }
    }

    fn activate_pane(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.active != i {
            self.active = i;
            self.activated(window, cx);
            self.save_state(cx);
        }
    }

    fn split_keeping_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) -> usize {
        let before = window.focused(cx);
        self.split(self.active, layout::Dir::Right, window, cx);
        if let Some(f) = before {
            f.focus(window, cx);
        }
        self.active
    }

    fn toggle_continuous(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane().clone();
        pane.update(cx, |p, cx| p.toggle_view(window, cx));
    }

    /// `Mod+2` or `Mod+3`: the active pane in Cards or Outline, as `kind`
    /// says. An empty pane shows the tree's selection, or the manuscript.
    fn view_board(&mut self, kind: ViewKind, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane().clone();
        if pane.read(cx).view_kind().is_some() {
            pane.update(cx, |p, cx| p.view_board(kind, window, cx));
            return;
        }
        let selected = self.tree.read(cx).selection(cx);
        let subject = if selected.is_empty() {
            vec![self.project.read(cx).project().manifest().manuscript.clone()]
        } else {
            selected
        };
        pane.update(cx, |p, cx| {
            p.open_board(kind, subject, None, window, cx);
            p.focus(window, cx);
        });
    }

    fn insert_pane(
        &mut self,
        i: usize,
        edge: layout::Dir,
        state: &PaneState,
        restore: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        if !self.can_add_pane() {
            return None;
        }
        let slot = make_slot(&self.project, &self.notices, state, &self.state, window, cx);
        let pane = slot.pane.clone();
        let j = self.layout.split_at(i, edge, slot).ok()?;
        if restore {
            pane.update(cx, |p, cx| p.restore(state, window, cx));
        }
        Some(j)
    }

    fn split(&mut self, i: usize, edge: layout::Dir, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_add_pane() {
            self.notices.update(cx, |n, cx| n.text(cx.t("pane.full_split"), cx));
            return;
        }
        let Some(from) = self.pane_at(i) else { return };
        let state = PaneState { locked: false, ..from.read(cx).state(cx) };
        let Some(j) = self.insert_pane(i, edge, &state, true, window, cx) else { return };
        self.focus_tile(j, window, cx);
    }

    fn focus_tile(&mut self, j: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.active = j;
        self.activated(window, cx);
        if let Some(pane) = self.pane_at(j) {
            pane.update(cx, |p, cx| p.focus(window, cx));
        }
        self.save_state(cx);
    }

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

    fn with_active(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Pane, &mut Window, &mut Context<Pane>),
    ) {
        let pane = self.active_pane().clone();
        pane.update(cx, |p, cx| f(p, window, cx));
    }

    fn focus_neighbour(&mut self, d: layout::Dir, window: &mut Window, cx: &mut Context<Self>) {
        let Some(j) = self.layout.neighbour(self.active, d) else { return };
        self.active = j;
        self.activated(window, cx);
        self.restore_focus(window, cx);
        self.save_state(cx);
    }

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

    /// Takes in what is typed but not saved yet: compositions, and the fields
    /// that otherwise save once they are left, as leaving them does.
    pub fn commit_compositions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for pane in self.panes() {
            pane.update(cx, |p, cx| p.commit_composition(window, cx));
        }
        self.commit_detached(cx);
        self.tree.update(cx, |t, cx| t.finish_rename(window, cx));
        self.finish_folder_rename(window, cx);
        self.inspector.update(cx, |i, cx| i.commit_fields(window, cx));
    }

    /// Turns the active pane's picture a quarter turn.
    fn rotate_image(&mut self, clockwise: bool, cx: &mut Context<Self>) {
        if let Some(view) = self.active_pane().read(cx).image().cloned() {
            view.update(cx, |v, cx| v.rotate(clockwise, cx));
        }
    }

    pub fn restore_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_zoom(window, cx) || self.focus_thread(window, cx) {
            return;
        }
        let pane = self.active_pane().clone();
        let p = pane.read(cx);
        let shows = p.editor().is_some() || p.is_cards() || p.is_outline() || p.compare().is_some() || p.image().is_some();
        let tree = self.state.tree_visible && self.sidebar == SidebarTab::Tree;
        if shows || !tree {
            pane.update(cx, |p, cx| p.focus(window, cx));
        } else {
            self.tree.read(cx).focus_handle(cx).focus(window, cx);
        }
    }

    fn overlay_closed(&mut self, was_open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if was_open {
            self.restore_focus(window, cx);
            cx.notify();
        }
    }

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

    pub fn jump_comment(
        &mut self,
        item: &ItemId,
        comment_id: String,
        range: std::ops::Range<ruqoku_core::doc::Pos>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.active_pane().clone();
        if !pane.read(cx).shows(item) {
            if !self.project.read(cx).project().is_document(item) {
                return;
            }
            pane.update(cx, |p, cx| p.open(item, window, cx));
        }
        pane.update(cx, |p, cx| {
            p.jump_to_comment(item, comment_id, range, cx);
            p.focus(window, cx);
        });
    }

    fn select_text(
        &mut self,
        item: &ItemId,
        range: std::ops::Range<ruqoku_core::doc::Pos>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.active_pane().clone();
        if !pane.read(cx).shows(item) {
            if !self.project.read(cx).project().is_document(item) {
                return;
            }
            pane.update(cx, |p, cx| p.open(item, window, cx));
        }
        pane.update(cx, |p, cx| {
            p.select_in(item, range, cx);
            p.focus(window, cx);
        });
    }

    fn add_comment_for(&mut self, item: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane().clone();
        if !pane.read(cx).shows(item) {
            if !self.project.read(cx).project().is_document(item) {
                return;
            }
            pane.update(cx, |p, cx| p.open(item, window, cx));
        }
        pane.update(cx, |p, cx| {
            p.focus(window, cx);
            p.open_comment_popover(window, cx);
        });
    }

    fn on_tree_event(&mut self, _: &Entity<TreeView>, ev: &TreeEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            TreeEvent::Open { item, focus } => {
                let scrolls = cx.global::<EditorConfig>().settings().tree_click_scrolls;
                self.open_from_sidebar(item, *focus, scrolls, window, cx);
            }
            TreeEvent::OpenInNext(item) => self.open_in_next(item, window, cx),
            TreeEvent::OpenIn { items, target } => self.open_in_pane(items.clone(), *target, window, cx),
            TreeEvent::OpenContinuous(items) => {
                let Some(i) = self.unlocked_pane(window, cx) else { return };
                let Some(pane) = self.pane_at(i) else { return };
                pane.update(cx, |p, cx| p.open_continuous(items.clone(), window, cx));
                self.activate_pane(i, window, cx);
            }
            TreeEvent::OpenCards(items) => {
                let Some(i) = self.unlocked_pane(window, cx) else { return };
                let Some(pane) = self.pane_at(i) else { return };
                pane.update(cx, |p, cx| {
                    p.open_cards(items.clone(), window, cx);
                    p.focus(window, cx);
                });
                self.activate_pane(i, window, cx);
            }
            TreeEvent::OpenOutline(items) => {
                let Some(i) = self.unlocked_pane(window, cx) else { return };
                let Some(pane) = self.pane_at(i) else { return };
                pane.update(cx, |p, cx| {
                    p.open_outline(items.clone(), window, cx);
                    p.focus(window, cx);
                });
                self.activate_pane(i, window, cx);
            }
            TreeEvent::SelectionChanged => {
                if self.inspect_source == InspectSource::Tree {
                    self.update_inspector(window, cx);
                }
            }
            TreeEvent::Run(command, items) => self.run_tree_command(*command, items.clone(), window, cx),
            TreeEvent::ExpansionChanged => self.save_state(cx),
            TreeEvent::PickIcon(items) => self.pick_icon(items.clone(), window, cx),
            TreeEvent::TakeMemo(at) => self.take_memo(at, cx),
            TreeEvent::CreatedCollection(id) => {
                self.collections.update(cx, |c, cx| c.select_collection(CollectionRef::User(id.clone()), cx));
                self.show_sidebar(SidebarTab::Collections, window, cx);
            }
        }
    }

    fn on_collections_event(
        &mut self,
        _: &Entity<CollectionsPanel>,
        ev: &CollectionsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev {
            CollectionsEvent::Reveal(id) => self.reveal_in_tree(id, window, cx),
            CollectionsEvent::OpenItem { item, focus } => self.open_from_sidebar(item, *focus, true, window, cx),
            CollectionsEvent::OpenInNext(item) => self.open_in_next(item, window, cx),
            CollectionsEvent::OpenCollection { collection, view } => {
                let Some(i) = self.unlocked_pane(window, cx) else { return };
                let Some(pane) = self.pane_at(i) else { return };
                pane.update(cx, |p, cx| {
                    p.open_collection(collection.clone(), view.unwrap_or(ViewKind::Continuous), window, cx);
                    p.focus(window, cx);
                });
                self.activate_pane(i, window, cx);
            }
            CollectionsEvent::FormClosed => {
                if self.state.tree_visible && self.sidebar == SidebarTab::Collections {
                    self.collections.read(cx).focus_handle(cx).focus(window, cx);
                } else {
                    self.restore_focus(window, cx);
                }
            }
            CollectionsEvent::SelectionChanged => {
                self.inspect_source = InspectSource::Collections;
                self.inspect_result = None;
                self.update_inspector(window, cx);
            }
        }
    }

    fn run_tree_command(&mut self, command: TreeCommand, items: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            TreeCommand::Snapshot => self.take_snapshots(items, "", window, cx),
            TreeCommand::SnapshotTitled => self.ask_snapshot_title(items, window, cx),
            TreeCommand::SnapshotAllEpisodes => {
                let p = self.project.read(cx).project();
                let batch = crate::tree::episode_folder(p, &items).and_then(|folder| {
                    let mut ids = p.subtree(&folder.id);
                    ids.retain(|id| p.item(id).is_some_and(|it| it.kind == ItemKind::Text));
                    (!ids.is_empty()).then(|| (ids, display_title(folder, cx.lang())))
                });
                let Some((ids, name)) = batch else {
                    self.notices.update(cx, |n, cx| n.text(cx.t("snapshot.choose_folder"), cx));
                    return;
                };
                let time = cx.lang().format_timestamp(Timestamp::now());
                let title = cx.t_args("snapshot.milestone", &[("folder", &name), ("time", &time)]);
                self.take_snapshots(ids, &title, window, cx);
            }
            TreeCommand::Merge => self.merge_items(items, window, cx),
            TreeCommand::CopyForPosting => self.open_chooser_for(Taken::All(Subject::Items(items)), window, cx),
            TreeCommand::Export => self.open_export(Some(items), window, cx),
            TreeCommand::EmptyTrash => self.delete_for_good(None, window, cx),
            TreeCommand::Duplicate => self.duplicate_items(items, window, cx),
            TreeCommand::DeletePermanently => self.delete_for_good(Some(items), window, cx),
        }
    }

    fn open_in_pane(
        &mut self,
        items: Vec<ItemId>,
        target: crate::tree::PaneTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let i = match target {
            crate::tree::PaneTarget::Existing(i) if i < self.layout.count() => i,
            crate::tree::PaneTarget::Existing(_) => return,
            crate::tree::PaneTarget::NewWindow => return self.open_in_window(items, window, cx),
            crate::tree::PaneTarget::New => {
                if !self.can_add_pane() {
                    return;
                }
                self.split(self.active, layout::Dir::Right, window, cx);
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
        if self.state.tree_visible && self.sidebar == SidebarTab::Tree {
            self.tree.read(cx).focus_handle(cx).focus(window, cx);
        } else {
            self.restore_focus(window, cx);
        }
        self.save_state(cx);
    }

    fn sync_card_face(&mut self, cx: &mut Context<Self>) {
        for pane in self.all_panes(cx) {
            pane.update(cx, |p, cx| p.set_card_face(&self.state.card_face, cx));
        }
        self.save_state(cx);
    }

    pub fn save_state(&mut self, cx: &mut Context<Self>) {
        let app: &App = cx;
        self.state.layout = Some(self.layout.map_ref(|s| s.pane.read(app).state(app)));
        self.state.detached = self.detached_layouts(cx, false);
        self.state.active_pane = self.active;
        self.state.expanded = self.tree.read(cx).expanded();
        self.state.tree_root = Some(self.tree.read(cx).root().clone());
        self.state.inspector_tab = Some(self.inspector.read(cx).tab());
        let p = self.project.read(cx).project();
        self.state.views.retain(|id, _| p.item(id).is_some());
        self.state.memos.retain(|o| p.item(&o.memo.item).is_some());
        self.project.read(cx).project().save_workspace_state(&self.state);
        // Don't evict a pane's documents between removing its old view and
        // the OS giving us its new window. Attachment calls save_state again.
        if self.detached.iter().any(detached::Detached::opening) {
            return;
        }
        let shown: HashSet<ItemId> = self.all_panes(cx).iter().flat_map(|p| p.read(cx).shown_items()).collect();
        self.project.update(cx, |p, cx| p.retain_docs(&shown, cx));
    }

    pub fn window_state(&self) -> Option<WindowState> {
        self.state.window
    }

    fn window_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Focus mode's full screen is not where the window belongs.
        if self.focus_mode.is_some() {
            return;
        }
        let now = placement::state_of(window);
        if self.state.window == Some(now) {
            return;
        }
        self.state.window = Some(now);
        self.schedule_window_save(cx);
    }

    fn schedule_window_save(&mut self, cx: &mut Context<Self>) {
        self.window_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            let _ = this.update(cx, |ws: &mut Workspace, cx| ws.save_state(cx));
        }));
    }

    pub fn tree_width(&self) -> f32 {
        self.state.tree_width.clamp(TREE_WIDTHS.0, TREE_WIDTHS.1)
    }

    fn drag_tree_edge(&mut self, ev: &DragMoveEvent<ResizeTree>, window: &mut Window, cx: &mut Context<Self>) {
        let x = ev.event.position.x;
        let w = if self.binding(cx) == WritingMode::Vertical { ev.bounds.right() - x } else { x - ev.bounds.left() };
        let (w, room) = (w.as_f32().round(), window.viewport_size().width.as_f32());
        let (side, details) = match ev.drag(cx).details_width_at_grab {
            Some(details) => render::pulled_widths(room, w, details, TREE_WIDTHS, INSPECTOR_WIDTHS),
            None => (w.clamp(TREE_WIDTHS.0, TREE_WIDTHS.1), self.state.inspector_width),
        };
        self.size_panels(side, details, cx);
    }

    fn size_panels(&mut self, side: f32, details: f32, cx: &mut Context<Self>) {
        if (side, details) != (self.state.tree_width, self.state.inspector_width) {
            self.state.tree_width = side;
            self.state.inspector_width = details;
            self.resizing = true;
            cx.notify();
        }
    }

    fn end_resize_drag(&mut self, _: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.resizing) {
            self.save_state(cx);
        }
        self.let_go_of_memo(window, cx);
    }

    fn reset_tree_width(&mut self, cx: &mut Context<Self>) {
        self.state.tree_width = WorkspaceState::default().tree_width;
        self.save_state(cx);
        cx.notify();
    }

    fn toggle_tree(&mut self, _: &ToggleTree, window: &mut Window, cx: &mut Context<Self>) {
        self.state.tree_visible = self.leave_for_chrome(window, cx) || !self.state.tree_visible;
        if !self.state.tree_visible {
            let pane = self.active_pane().clone();
            pane.update(cx, |p, cx| p.focus(window, cx));
        }
        self.save_state(cx);
        cx.notify();
    }

    fn editing(&self, window: &Window, cx: &App) -> Option<ItemId> {
        let pane = self.active_pane().read(cx);
        if pane.editor_focused(window, cx) { pane.item().cloned() } else { None }
    }

    fn reference_for_new_item(&self, window: &Window, cx: &App) -> Option<ItemId> {
        let tree = self.tree.read(cx);
        let in_list = || tree.focus_handle(cx).contains_focused(window, cx).then(|| tree.anchor_here(cx));
        self.editing(window, cx).or_else(in_list)
    }

    fn create(&mut self, kind: ItemKind, window: &mut Window, cx: &mut Context<Self>) {
        let reference = self.reference_for_new_item(window, cx);
        self.show_sidebar(SidebarTab::Tree, window, cx);
        self.tree.update(cx, |t, cx| t.create(kind, reference, window, cx));
        self.save_state(cx);
        cx.notify();
    }

    fn templates(&mut self, mode: crate::templates::Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.templates.is_some() {
            return;
        }
        let place = self.tree.read(cx).new_item_place(self.reference_for_new_item(window, cx), cx);
        let item = self
            .editing(window, cx)
            .or_else(|| self.tree.read(cx).selection(cx).into_iter().next())
            .or_else(|| self.active_pane().read(cx).item().cloned());
        let dialog = cx.new(|cx| crate::templates::Dialog::new(mode, self.project.clone(), item, &place, window, cx));
        let sub = cx.subscribe_in(&dialog, window, move |ws, _, ev: &crate::templates::Closed, window, cx| {
            let open = ws.templates.take().is_some();
            ws.overlay_closed(open, window, cx);
            if let Some(key) = &ev.0 {
                ws.show_sidebar(SidebarTab::Tree, window, cx);
                ws.tree.update(cx, |t, cx| t.create_placed(ItemKind::Text, place.clone(), Some(key), window, cx));
                ws.save_state(cx);
            }
        });
        self.templates = Some((dialog, sub));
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

    fn toggle_inspector(&mut self, _: &ToggleInspector, window: &mut Window, cx: &mut Context<Self>) {
        self.state.inspector_visible = self.leave_for_chrome(window, cx) || !self.state.inspector_visible;
        if !self.state.inspector_visible && self.inspector_focused(window, cx) {
            self.restore_focus(window, cx);
        }
        self.save_state(cx);
        cx.notify();
    }

    fn open_comments(&mut self, _: &OpenComments, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_for_chrome(window, cx);
        self.state.inspector_visible = true;
        self.inspector.update(cx, |i, cx| {
            i.set_tab(InspectorTab::Comments, window, cx);
            i.focus_comments(window, cx);
        });
        self.save_state(cx);
        cx.notify();
    }

    fn open_note(&mut self, i: usize, item: &ItemId, comments: &[String], window: &mut Window, cx: &mut Context<Self>) {
        self.activate_pane(i, window, cx);
        if let [note] = comments {
            let planted = self.project.update(cx, |m, cx| m.foreshadowing(cx));
            if planted.iter().any(|p| p.doc == *item && p.note.id == *note) {
                return self.open_thread(note, window, cx);
            }
        }
        self.state.inspector_visible = true;
        let tab = if comments.is_empty() { InspectorTab::Details } else { InspectorTab::Comments };
        self.inspect_source = InspectSource::Pane;
        self.inspect_result = Some(item.clone());
        self.update_inspector(window, cx);
        let first = comments.first().cloned();
        self.inspector.update(cx, |ins, cx| {
            ins.set_tab(tab, window, cx);
            if let Some(note) = first {
                ins.show_comment(note, cx);
            }
        });
        self.save_state(cx);
        cx.notify();
    }

    fn open_snapshots(&mut self, _: &OpenSnapshots, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_for_chrome(window, cx);
        self.state.inspector_visible = true;
        self.inspector.update(cx, |i, cx| {
            i.set_tab(InspectorTab::Snapshots, window, cx);
            i.focus_snapshots(window, cx);
        });
        self.save_state(cx);
        cx.notify();
    }

    fn open_related(&mut self, _: &OpenRelated, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_for_chrome(window, cx);
        self.state.inspector_visible = true;
        self.inspector.update(cx, |i, cx| {
            i.set_tab(InspectorTab::Related, window, cx);
            i.focus_related(window, cx);
        });
        self.save_state(cx);
        cx.notify();
    }

    fn show_foreshadowing(&mut self, _: &ShowForeshadowing, window: &mut Window, cx: &mut Context<Self>) {
        let manuscript = self.project.read(cx).project().manifest().manuscript.clone();
        self.leave_for_chrome(window, cx);
        self.inspect_source = InspectSource::Tree;
        self.tree.update(cx, |t, cx| t.select_and_show(&manuscript, cx));
        self.state.inspector_visible = true;
        self.inspector.update(cx, |i, cx| i.set_tab(InspectorTab::Related, window, cx));
        self.update_inspector(window, cx);
        let inspector = self.inspector.read(cx).focus_handle(cx);
        inspector.focus(window, cx);
        self.save_state(cx);
        cx.notify();
    }

    fn toggle_typewriter(&mut self, _: &ToggleTypewriterScrolling, _: &mut Window, cx: &mut Context<Self>) {
        crate::settings_page::update_settings(cx, |s| s.typewriter_scrolling = !s.typewriter_scrolling);
        crate::menus::install(cx);
    }

    fn toggle_invisibles(&mut self, _: &ToggleInvisibleCharacters, _: &mut Window, cx: &mut Context<Self>) {
        crate::settings_page::update_settings(cx, |s| s.show_invisibles = !s.show_invisibles);
        crate::menus::install(cx);
    }

    fn toggle_name_underlines(&mut self, _: &ToggleNameUnderlines, _: &mut Window, cx: &mut Context<Self>) {
        crate::settings_page::update_settings(cx, |s| s.underline_names = !s.underline_names);
        crate::menus::install(cx);
    }

    fn inspector_focused(&self, window: &Window, cx: &App) -> bool {
        let pane_or_sidebar = self.active_pane().read(cx).pane_focused(window, cx)
            || self.tree.read(cx).focus_handle(cx).contains_focused(window, cx)
            || self.proofread.read(cx).focus_handle(cx).contains_focused(window, cx)
            || self.collections.read(cx).focus_handle(cx).contains_focused(window, cx);
        !pane_or_sidebar && self.focus.contains_focused(window, cx)
    }

    pub fn inspector_width(&self) -> f32 {
        self.state.inspector_width.clamp(INSPECTOR_WIDTHS.0, INSPECTOR_WIDTHS.1)
    }

    fn drag_inspector_edge(
        &mut self,
        ev: &DragMoveEvent<ResizeInspector>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let x = ev.event.position.x;
        let w = if self.binding(cx) == WritingMode::Vertical { x - ev.bounds.left() } else { ev.bounds.right() - x };
        let (w, room) = (w.as_f32().round(), window.viewport_size().width.as_f32());
        let (details, side) = match ev.drag(cx).tree_width_at_grab {
            Some(side) => render::pulled_widths(room, w, side, INSPECTOR_WIDTHS, TREE_WIDTHS),
            None => (w.clamp(INSPECTOR_WIDTHS.0, INSPECTOR_WIDTHS.1), self.state.tree_width),
        };
        self.size_panels(side, details, cx);
    }

    fn reveal_target(&self, window: &Window, cx: &App) -> Option<ItemId> {
        if self.sidebar == SidebarTab::Collections
            && self.collections.read(cx).focus_handle(cx).contains_focused(window, cx)
            && let Some(id) = self.collections.read(cx).selection().into_iter().next()
        {
            return Some(id);
        }
        if self.sidebar == SidebarTab::Search
            && self.search.read(cx).focus_handle(cx).contains_focused(window, cx)
            && let Some(id) = self.search.read(cx).current_item()
        {
            return Some(id);
        }
        self.active_pane().read(cx).inspected_items(cx).into_iter().next()
    }

    /// The items chosen where the keyboard is, and none if that is nowhere
    /// items are chosen.
    fn chosen_items(&self, window: &Window, cx: &App) -> Vec<ItemId> {
        let (collections, search) = (self.collections.read(cx), self.search.read(cx));
        let (inspector, pane) = (self.inspector.read(cx), self.active_pane().read(cx));
        if collections.focus_handle(cx).contains_focused(window, cx) {
            collections.selection()
        } else if search.focus_handle(cx).contains_focused(window, cx) {
            search.chosen_item().into_iter().collect()
        } else if inspector.focus_handle(cx).contains_focused(window, cx) {
            inspector.items().to_vec()
        } else if pane.focus_handle(cx).contains_focused(window, cx) {
            pane.chosen_items(cx)
        } else {
            self.focused_folder_tab(window).into_iter().collect()
        }
    }

    fn reveal_in_tree(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.read(cx).project().item(id).is_none() {
            return;
        }
        self.show_sidebar(SidebarTab::Tree, window, cx);
        self.tree.update(cx, |tree, cx| tree.show_item(id, window, cx));
        self.tree.read(cx).focus_handle(cx).focus(window, cx);
    }

    fn open_finder(&mut self, kind: FinderKind, window: &mut Window, cx: &mut Context<Self>) {
        if kind.is_layout() && self.project.read(cx).saved_layouts().is_none() {
            self.notices.update(cx, |n, cx| n.error(cx.t("layout.unreadable"), cx));
            return;
        }
        self.drop_new_link(cx);
        let project = self.project.clone();
        let tree = self.tree.read(cx).focus_handle(cx);
        if self.finder.is_none() {
            self.finder_from = FinderFrom {
                tree: tree.contains_focused(window, cx),
                chosen: self.chosen_items(window, cx),
                reveal: self.reveal_target(window, cx),
            };
        }
        let FinderFrom { tree: from_tree, chosen, reveal } = self.finder_from.clone();
        let finder = cx.new(|cx| Finder::new(kind, &project, window, cx));
        let sub = cx.subscribe_in(&finder, window, move |ws: &mut Self, _, ev: &FinderEvent, window, cx| {
            ws.close_finder(window, cx);
            match ev {
                FinderEvent::Open { item, other_pane } => {
                    let i = if *other_pane { ws.next_unlocked(window, cx) } else { ws.unlocked_pane(window, cx) };
                    let Some(i) = i else { return };
                    ws.open_in(i, item, true, window, cx);
                    ws.activate_pane(i, window, cx);
                }
                FinderEvent::Reveal(folder) => ws.reveal_in_tree(folder, window, cx),
                FinderEvent::Search(words) => ws.search_in(SearchScope::Project, Some(words.clone()), None, window, cx),
                FinderEvent::Run("ruqoku::RevealInTree") => {
                    if let Some(id) = &reveal {
                        ws.reveal_in_tree(id, window, cx);
                    }
                }
                FinderEvent::Run(id) => {
                    let scope = command(id).map(|c| c.scope);
                    let pane_scope = matches!(
                        scope,
                        Some(
                            Scope::Editor
                                | Scope::EditorHorizontal
                                | Scope::EditorVertical
                                | Scope::Cards
                                | Scope::Outline
                                | Scope::Compare
                        )
                    );
                    let tree_scope = scope == Some(Scope::Tree);
                    let on_items = tree_scope && !matches!(*id, "ruqoku::TreeUndo" | "ruqoku::TreeRedo");
                    if on_items && !from_tree {
                        if !chosen.is_empty() {
                            ws.tree.update(cx, |t, cx| t.show_items(&chosen, window, cx));
                        }
                        if chosen.is_empty() || *id == "ruqoku::TreeTrash" {
                            ws.show_sidebar(SidebarTab::Tree, window, cx);
                            tree.focus(window, cx);
                            // The tree itself can choose only items under one top-level folder.
                            return ws.tree.update(cx, |t, cx| t.trash(&chosen, cx));
                        }
                    }
                    let left_focus_mode = tree_scope && ws.leave_for_chrome(window, cx);
                    let revealed_tree =
                        tree_scope && (left_focus_mode || !ws.state.tree_visible || ws.sidebar != SidebarTab::Tree);
                    if revealed_tree {
                        ws.state.tree_visible = true;
                        ws.sidebar = SidebarTab::Tree;
                        ws.save_state(cx);
                        cx.notify();
                    }
                    if scope == Some(Scope::Tree) || (from_tree && !pane_scope) {
                        tree.focus(window, cx);
                    }
                    if let Ok(a) = cx.build_action(id, None) {
                        if revealed_tree {
                            let tree = tree.clone();
                            // Frame 1 draws the newly revealed TreeView into the
                            // dispatch tree; frame 2 dispatches the action to it.
                            window.on_next_frame(move |window, _| {
                                window.on_next_frame(move |window, cx| {
                                    tree.focus(window, cx);
                                    window.dispatch_action(a, cx);
                                });
                            });
                        } else {
                            window.dispatch_action(a, cx);
                        }
                    }
                }
                FinderEvent::Layout(name) => ws.layout_chosen(kind, name, window, cx),
                FinderEvent::DeleteLayout(name) => {
                    ws.layout_chosen(FinderKind::DeleteLayout, name, window, cx)
                }
                FinderEvent::Insert(name) => ws.insert_name(name, window, cx),
                FinderEvent::Chosen(id) if kind == FinderKind::Illustrations => ws.insert_illustration(id, cx),
                FinderEvent::Chosen(folder) => ws.make_name_page(folder, window, cx),
                FinderEvent::Link(target) => ws.make_link(target, cx),
                FinderEvent::Dismissed => ws.drop_new_link(cx),
            }
        });
        self.finder = Some((finder, sub));
        cx.notify();
    }

    fn close_finder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.finder.take().is_some();
        self.overlay_closed(open, window, cx);
    }

    fn toggle_statistics(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.stats.take().is_some() {
            self.overlay_closed(true, window, cx);
            return;
        }
        let project = self.project.clone();
        let pane = self.active_pane().clone();
        let popover = cx.new(|cx| StatsPopover::new(project, pane, window, cx));
        let sub = cx.subscribe_in(&popover, window, |ws: &mut Self, _, ev: &StatsEvent, window, cx| match ev {
            StatsEvent::Close => ws.close_statistics(window, cx),
            StatsEvent::ResetSession => ws.reset_session(cx),
            StatsEvent::ConfigureTargets => {
                ws.close_statistics(window, cx);
                cx.emit(WorkspaceEvent::OpenTargets);
            }
            StatsEvent::OpenHistory => {
                ws.close_statistics(window, cx);
                ws.open_writing_history(window, cx);
            }
        });
        self.stats = Some((popover, sub));
        cx.notify();
    }

    fn close_statistics(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.stats.take().is_some();
        self.overlay_closed(open, window, cx);
    }

    pub(crate) fn open_writing_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.history.is_some() {
            return;
        }
        let project = self.project.clone();
        let dialog = cx.new(|cx| HistoryDialog::new(&project, cx));
        let sub = cx.subscribe_in(&dialog, window, |ws: &mut Self, _, ev: &HistoryEvent, window, cx| match ev {
            HistoryEvent::Close => {
                let open = ws.history.take().is_some();
                ws.overlay_closed(open, window, cx);
            }
        });
        dialog.read(cx).focus_handle(cx).focus(window, cx);
        self.history = Some((dialog, sub));
        cx.notify();
    }

    fn reset_session(&mut self, cx: &mut Context<Self>) {
        self.project.update(cx, |p, cx| p.reset_session(cx));
        self.notices.update(cx, |n, cx| n.done(cx.t("target.session_reset"), cx));
        cx.notify();
    }

    fn on_target_reached(&mut self, which: &ReachedTarget, cx: &mut Context<Self>) {
        let lang = cx.lang();
        let msg = match which {
            ReachedTarget::Manuscript(t) => lang.t_args("target.reached_manuscript", &[("n", &lang.format_chars(*t))]),
            ReachedTarget::Session(t) => lang.t_args("target.reached_session", &[("n", &lang.format_chars(*t))]),
            ReachedTarget::Document { item, target } => {
                let title = self
                    .project
                    .read(cx)
                    .project()
                    .item(item)
                    .map(|it| display_title(it, lang))
                    .unwrap_or_default();
                lang.t_args("target.reached_document", &[("title", &title), ("n", &lang.format_chars(*target))])
            }
        };
        self.notices.update(cx, |n, cx| n.done(msg, cx));
    }

    fn flush(&self, timeout: Duration, cx: &App) -> Task<Result<Flushed, Vec<Failure>>> {
        let queue = self.queue(cx);
        cx.background_spawn(async move {
            queue.flush(timeout)?;
            Ok(if queue.conflicts().is_empty() { Flushed::Saved } else { Flushed::HeldByConflict })
        })
    }

    fn save_now(&mut self, _: &SaveNow, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_compositions(window, cx);
        self.save_state(cx);
        self.confirm_save(cx.t("save.saved"), cx);
    }

    fn confirm_save(&self, saved: String, cx: &mut Context<Self>) {
        let flush = self.flush(Duration::from_secs(3), cx);
        cx.spawn(async move |this, cx| {
            let r = flush.await;
            let _ = this.update(cx, |ws: &mut Workspace, cx| {
                ws.notices.update(cx, |n, cx| match r {
                    Ok(Flushed::HeldByConflict) => {
                        n.post_with(cx.t("save.conflict"), Vec::new(), NoticeKind::Error, false, None, cx)
                    }
                    Ok(Flushed::Saved) => n.done(saved, cx),
                    Err(f) => n.error(failure_text(&f, cx.lang()), cx),
                })
            });
        })
        .detach();
    }

    pub(crate) fn has_deferred_writes(&self, cx: &App) -> bool {
        self.window_save.as_ref().is_some_and(|task| !task.is_ready())
            || self.deferred(cx).iter().any(|d| d.under_way().next().is_some())
    }

    fn deferred<'a>(&'a self, cx: &'a App) -> [&'a Deferred; 4] {
        [&self.snapshots, &self.merging, self.inspector.read(cx).imports(), &self.slips.restoring]
    }

    fn lost_if_closed_now(&self, cx: &App) -> Vec<Failure> {
        let reading = self.deferred(cx).into_iter().flat_map(Deferred::under_way);
        let unread = reading.map(|path| Failure { path: path.to_owned(), error: WriteError::NotRead });
        let memos = self.not_restored(cx).into_iter();
        unread.chain(memos.map(|(_, path)| Failure { path, error: WriteError::NotRestored })).collect()
    }

    pub fn prepare_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<Result<(), Vec<Failure>>> {
        for (memo, _) in self.not_restored(cx) {
            self.undo_memo(memo, window, cx);
        }
        self.window_save = None;
        self.commit_compositions(window, cx);
        // A capture would write after the last flush.
        self.project.update(cx, |p, cx| {
            p.cancel_captures();
            cx.notify();
        });
        self.state.window = Some(placement::state_of(window));
        self.remember_export(cx);
        self.save_state(cx);
        let reading: Vec<_> = self.deferred(cx).into_iter().flat_map(Deferred::waits).collect();
        let queue = self.queue(cx);
        let project = self.project.clone();
        // After this update, so that the session has counted the compositions committed above.
        cx.spawn(async move |ws, cx| {
            let history = project.update(cx, |p, cx| p.finish_history(cx));
            let read = async move {
                for work in reading {
                    work.wait().await;
                }
            };
            let _ = read.with_timeout(CLOSE_STEP_TIMEOUT, cx.background_executor()).await;
            let flush = cx.background_spawn(async move { queue.flush(CLOSE_STEP_TIMEOUT) });
            history.await;
            let saved = flush.await;
            let lost = ws.update(cx, |ws, cx| ws.lost_if_closed_now(cx)).unwrap_or_default();
            if lost.is_empty() {
                return saved;
            }
            Err(saved.err().into_iter().flatten().chain(lost).collect())
        })
    }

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
                        Ok(()) => n.done(lang.t_args("save.copy_saved", &[("path", &p.display().to_string())]), cx),
                        Err(e) => n.error(lang.t_args("save.copy_failed", &[("error", &e.to_string())]), cx),
                    });
                });
            }
        })
        .detach();
    }

}

fn make_slot(
    project: &Entity<ProjectModel>,
    notices: &Entity<Notices>,
    state: &PaneState,
    workspace: &WorkspaceState,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Slot {
    let (project, notices) = (project.clone(), notices.clone());
    let pane = cx.new(|cx| Pane::new(project, notices, state, workspace, window, cx));
    let subs = vec![cx.subscribe_in(&pane, window, Workspace::on_pane_event), cx.observe(&pane, |_, _, cx| cx.notify())];
    Slot { pane, _subs: subs }
}

fn first_document(p: &Project) -> Option<ItemId> {
    let m = p.manifest();
    let others = p.roots().into_iter().filter(|r| *r != m.manuscript && *r != m.trash);
    let is_text = |id: &ItemId| p.item(id).is_some_and(|it| it.kind == ItemKind::Text);
    std::iter::once(m.manuscript.clone()).chain(others).flat_map(|root| p.subtree(&root)).find(is_text)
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
