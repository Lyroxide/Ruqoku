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

use ruqoku_core::export::Profile;
use ruqoku_core::fsx;
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::project::{ItemId, ItemKind, Project, WritingMode, display_title};
use ruqoku_core::save_queue::{Failure, SaveQueue, SaveStatus};
use ruqoku_core::workspace::{PaneState, WindowState, WorkspaceState};
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::context::WORKSPACE;

use crate::actions::*;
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

/// The pane area holds one to four panes (PN-1).
pub const MAX_PANES: usize = 4;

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
    /// Left to right; never empty.
    panes: Vec<Slot>,
    active: usize,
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
                ProjectEvent::TextChanged(_) | ProjectEvent::Counted => cx.notify(),
            }),
            cx.observe_window_bounds(window, |ws: &mut Self, window, cx| ws.window_moved(window, cx)),
        ];
        let mut ws = Workspace {
            project,
            state,
            focus: cx.focus_handle(),
            tree,
            panes: Vec::new(),
            active: 0,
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
        // SH-4: the panes as they were, each with its document.
        let mut layout = ws.state.panes.clone();
        layout.truncate(MAX_PANES);
        if layout.is_empty() {
            layout.push(PaneState::default());
        }
        for s in &layout {
            let slot = ws.new_pane(s, window, cx);
            ws.panes.push(slot);
        }
        ws.active = ws.state.active_pane.min(ws.panes.len() - 1);
        for (i, s) in layout.iter().enumerate() {
            if let Some(id) = &s.item {
                ws.open_in(i, id, false, window, cx);
            }
        }
        ws.activated(cx);
        ws.restore_focus(window, cx);
        // After the panes, so that the documents they read are in it too.
        ws.load_report(cx);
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

    /// The panes, left to right.
    pub fn panes(&self) -> Vec<Entity<Pane>> {
        self.panes.iter().map(|s| s.pane.clone()).collect()
    }

    /// The pane that tree clicks and commands act on (PN-4).
    pub fn active_pane(&self) -> &Entity<Pane> {
        &self.panes[self.active].pane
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

    fn new_pane(&mut self, state: &PaneState, window: &mut Window, cx: &mut Context<Self>) -> Slot {
        let (project, notices) = (self.project.clone(), self.notices.clone());
        let pane = cx.new(|cx| Pane::new(project, notices, state, window, cx));
        let subs = vec![cx.subscribe_in(&pane, window, Self::on_pane_event)];
        Slot { pane, _subs: subs }
    }

    fn on_pane_event(&mut self, pane: &Entity<Pane>, ev: &PaneEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.panes.iter().position(|s| s.pane == *pane) else { return };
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
            PaneEvent::SplitRight => self.split(i, window, cx),
            PaneEvent::Close => self.close_pane(i, window, cx),
        }
    }

    /// Marks the active pane, when there are several, and has the tree follow it.
    fn activated(&mut self, cx: &mut Context<Self>) {
        let (n, active) = (self.panes.len(), self.active);
        for (k, s) in self.panes.iter().enumerate() {
            s.pane.update(cx, |p, cx| p.arrange(n > 1 && k == active, n < MAX_PANES, n > 1, cx));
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
        let pane = self.panes[i].pane.clone();
        if pane.read(cx).item() != Some(id) && !pane.update(cx, |p, cx| p.open(id, window, cx)) {
            return;
        }
        if focus {
            pane.update(cx, |p, cx| p.focus(window, cx));
        }
    }

    /// PN-1, PN-2: a new pane to the right showing the same document at the
    /// same place. A fifth pane is refused.
    fn split(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.panes.len() >= MAX_PANES {
            return;
        }
        let state = self.panes[i].pane.read(cx).state(cx);
        let slot = self.new_pane(&state, window, cx);
        let pane = slot.pane.clone();
        self.panes.insert(i + 1, slot);
        if let Some(id) = &state.item {
            pane.update(cx, |p, cx| p.open(id, window, cx));
        }
        self.active = i + 1;
        self.activated(cx);
        pane.update(cx, |p, cx| p.focus(window, cx));
        self.save_state(cx);
    }

    /// PN-7: closes a pane; the last one stays. Its text is already saved.
    fn close_pane(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.panes.len() <= 1 {
            return;
        }
        let pane = self.panes[i].pane.clone();
        pane.update(cx, |p, cx| p.commit_composition(window, cx));
        self.panes.remove(i);
        if i < self.active {
            self.active -= 1;
        } else {
            self.active = self.active.min(self.panes.len() - 1);
        }
        self.activated(cx);
        self.restore_focus(window, cx);
        self.save_state(cx);
    }

    pub fn commit_compositions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for s in &self.panes {
            s.pane.update(cx, |p, cx| p.commit_composition(window, cx));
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
        self.state.panes = self.panes.iter().map(|s| s.pane.read(cx).state(cx)).collect();
        self.state.active_pane = self.active;
        self.state.expanded = self.tree.read(cx).expanded();
        self.project.read(cx).project().save_workspace_state(&self.state);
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

    fn render_panes(&self, c: &Chrome) -> AnyElement {
        let mut row = div().flex_1().min_w_0().h_full().flex();
        for (i, s) in self.panes.iter().enumerate() {
            if i > 0 {
                row = row.child(div().w(px(1.0)).h_full().flex_none().bg(c.border));
            }
            row = row.child(s.pane.clone());
        }
        row.into_any_element()
    }

    fn render_status_bar(&mut self, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let (save_text, save_color, failing) = match self.project.read(cx).queue().status() {
            SaveStatus::Saved => (lang.t("save.saved"), c.muted, false),
            SaveStatus::Saving => (lang.t("save.saving"), c.muted, false),
            SaveStatus::Failed(f) => (lang.t_args("save.failed", &[("error", &f.error.message(lang))]), c.danger, true),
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
        let panes = self.render_panes(&c);
        let status = self.render_status_bar(&c, cx);
        let chooser = self.chooser.as_ref().map(|(ch, _)| ch.clone());
        div()
            .key_context(WORKSPACE)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::save_now))
            .on_action(cx.listener(Self::toggle_tree))
            // PN-1, PN-7: on the active pane, wherever focus is (PN-4).
            .on_action(cx.listener(|ws, _: &SplitRight, window, cx| ws.split(ws.active, window, cx)))
            .on_action(cx.listener(|ws, _: &ClosePane, window, cx| ws.close_pane(ws.active, window, cx)))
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
    }
}

fn hash(b: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.hash(&mut h);
    h.finish()
}
