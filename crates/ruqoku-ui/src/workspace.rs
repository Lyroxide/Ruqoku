//! The project window: title bar, tree, one pane and the status bar (§4).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{IconName, Selectable, Sizable};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Pixels, Point, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window, anchored, deferred, div, point, prelude::*, px,
};

use ruqoku_core::count::{self, Counts};
use ruqoku_core::doc::{Document, Paragraph, Pos};
use ruqoku_core::export::{self, Problem, ProblemKind, Profile};
use ruqoku_core::fsx;
use ruqoku_core::i18n;
use ruqoku_core::notation;
use ruqoku_core::project::{ItemKind, Project, WritingMode, display_title};
use ruqoku_core::save_queue::{Failure, SaveQueue, SaveStatus};
use ruqoku_core::warnings;
use ruqoku_core::workspace::{CaretState, WorkspaceState};
use ruqoku_editor::{DocEvent, DocModel, DocPos, EditorConfig, EditorEvent, EditorView, ViewSelection};

use crate::actions::*;
use crate::theme::{Chrome, chrome};
use crate::tree::TreeState;

pub type ItemId = String;

#[derive(Clone, Debug)]
pub enum WorkspaceEvent {
    OpenSettings,
    /// The writer asked to close the project.
    Close,
}

/// A place in a document, for "Show" links (EX-3).
#[derive(Clone, Debug)]
pub struct Jump {
    pub item: ItemId,
    pub pos: Pos,
}

pub struct Notice {
    pub id: u64,
    pub text: String,
    pub detail: Vec<(String, Option<Jump>)>,
    pub error: bool,
    pub sticky: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Copy,
    Export,
}

pub struct Chooser {
    pub purpose: Purpose,
    pub profiles: Vec<Profile>,
    pub index: usize,
    pub subject: Vec<ItemId>,
    pub focus: FocusHandle,
    pub anchor: Option<Point<Pixels>>,
}

struct DocStats {
    item: ItemId,
    version: u64,
    counts: Counts,
    warnings: usize,
}

pub struct Workspace {
    pub project: Project,
    pub queue: Arc<SaveQueue>,
    pub state: WorkspaceState,
    pub focus: FocusHandle,
    pub tree: TreeState,
    docs: HashMap<ItemId, Entity<DocModel>>,
    pub editor: Option<Entity<EditorView>>,
    pub current: Option<ItemId>,
    disk_counts: HashMap<ItemId, Counts>,
    para_counts: HashMap<ItemId, HashMap<usize, (Arc<Paragraph>, Counts)>>,
    doc_stats: Option<DocStats>,
    pub notices: Vec<Notice>,
    next_notice: u64,
    pub chooser: Option<Chooser>,
    save_seen: u64,
    /// Failing files saved elsewhere, with a hash of the content saved (AS-6).
    rescued: HashMap<PathBuf, u64>,
    editor_subs: Vec<Subscription>,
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
        let queue = Arc::new(SaveQueue::new());
        let state = WorkspaceState::load(&project.workspace_path());
        {
            let cfg = cx.global_mut::<EditorConfig>();
            cfg.sites = project.manifest.sites.clone();
        }
        let tree = TreeState::new(&project, &state, cx);
        let mut ws = Workspace {
            project,
            queue,
            state,
            focus: cx.focus_handle(),
            tree,
            docs: HashMap::new(),
            editor: None,
            current: None,
            disk_counts: HashMap::new(),
            para_counts: HashMap::new(),
            doc_stats: None,
            notices: Vec::new(),
            next_notice: 1,
            chooser: None,
            save_seen: u64::MAX,
            rescued: HashMap::new(),
            editor_subs: Vec::new(),
            _subs: Vec::new(),
        };
        ws.count_manuscript_on_disk();
        // The load report (§19.8): repairs exist in memory only (AS-20).
        if !ws.project.repairs.is_empty() {
            let mut seen = HashSet::new();
            let detail: Vec<(String, Option<Jump>)> = ws
                .project
                .repairs
                .iter()
                .filter(|r| seen.insert(r.kind.key()))
                .map(|r| (i18n::t(r.kind.key()), None))
                .collect();
            ws.notify_full(i18n::t("load.repaired"), detail, false, true, cx);
        }
        // Poll the save state (AS-6).
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(250)).await;
                let Ok(()) = this.update(cx, |ws: &mut Workspace, cx| {
                    let v = ws.queue.version();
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
        // Restore the open document (SH-4).
        if let Some(id) = ws.state.pane.item.clone() {
            if ws.project.is_document(&id) {
                ws.open_item(&id, true, window, cx);
            }
        }
        if ws.editor.is_none() {
            ws.tree.focus.focus(window, cx);
        }
        ws
    }

    pub fn title(&self) -> String {
        self.project.manifest.title.clone()
    }

    // ------------------------------------------------------------ notices

    pub fn notify_text(&mut self, text: String, cx: &mut Context<Self>) {
        self.notify_full(text, Vec::new(), false, false, cx);
    }

    pub fn notify_error(&mut self, text: String, cx: &mut Context<Self>) {
        self.notify_full(text, Vec::new(), true, true, cx);
    }

    pub fn notify_full(&mut self, text: String, detail: Vec<(String, Option<Jump>)>, error: bool, sticky: bool, cx: &mut Context<Self>) {
        let id = self.next_notice;
        self.next_notice += 1;
        self.notices.push(Notice { id, text, detail, error, sticky });
        if self.notices.len() > 4 {
            self.notices.remove(0);
        }
        if !sticky {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                let _ = this.update(cx, |ws: &mut Workspace, cx| {
                    ws.notices.retain(|n| n.id != id);
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) {
        self.notices.retain(|n| n.id != id);
        cx.notify();
    }

    // ------------------------------------------------------------ documents

    fn count_manuscript_on_disk(&mut self) {
        for id in self.project.manuscript_documents() {
            if let Ok(d) = self.project.read_text(&id) {
                self.disk_counts.insert(id, count::count_document(&d));
            }
        }
    }

    fn assist_for(&self, id: &str, cx: &App) -> (ruqoku_core::assists::AssistConfig, Vec<char>, bool) {
        let s = &cx.global::<EditorConfig>().settings.assists;
        let indent = self.project.indent_enabled(id, s.indent_manuscript, s.indent_elsewhere);
        let closing = if s.warn_period && self.project.manifest.warn_period { s.closing_watched() } else { Vec::new() };
        (s.config(indent), closing, s.indent_pasted)
    }

    /// Re-reads assist settings into every open document (after a settings change).
    pub fn refresh_assists(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<ItemId> = self.docs.keys().cloned().collect();
        for id in ids {
            let (a, closing, pasted) = self.assist_for(&id, cx);
            if let Some(m) = self.docs.get(&id) {
                m.update(cx, |m, cx| {
                    m.assist = a;
                    m.warn_closing = closing;
                    m.indent_pasted = pasted;
                    cx.notify();
                });
            }
        }
        self.doc_stats = None;
        cx.global_mut::<EditorConfig>().sites = self.project.manifest.sites.clone();
        cx.notify();
    }

    fn model_for(&mut self, id: &str, cx: &mut Context<Self>) -> Option<Entity<DocModel>> {
        if let Some(m) = self.docs.get(id) {
            return Some(m.clone());
        }
        let doc = match self.project.read_text(id) {
            Ok(d) => d,
            Err(e) => {
                self.notify_error(i18n::t_args("doc.read_failed", &[("error", &e.to_string())]), cx);
                return None;
            }
        };
        let read_only = self.project.read_only.contains(id);
        let (assist, closing, pasted) = self.assist_for(id, cx);
        let title = self.project.item(id).map(display_title).unwrap_or_default();
        let model = cx.new(|_| {
            let mut m = DocModel::new(id.to_string(), title, doc, read_only, assist);
            m.warn_closing = closing;
            m.indent_pasted = pasted;
            m
        });
        let path = self.project.text_path(id);
        let queue = self.queue.clone();
        let item = id.to_string();
        let sub = cx.subscribe(&model, move |ws: &mut Workspace, m, ev: &DocEvent, cx| match ev {
            DocEvent::Edited(_) => {
                let mm = m.read(cx);
                if !mm.buffer.read_only {
                    queue.text_changed(&path, mm.doc().clone(), mm.buffer.blank_on_save());
                }
                ws.on_text_changed(&item, cx);
            }
            DocEvent::Flush => {
                // AS-2: flush on focus loss without blocking the interface.
                let _ = queue.flush(Duration::ZERO);
            }
        });
        self._subs.push(sub);
        self.docs.insert(id.to_string(), model.clone());
        Some(model)
    }

    fn on_text_changed(&mut self, _item: &str, cx: &mut Context<Self>) {
        cx.notify();
    }

    fn stash_caret(&mut self, cx: &mut Context<Self>) {
        if let (Some(id), Some(e)) = (self.current.clone(), self.editor.clone()) {
            let e = e.read(cx);
            let s = e.selection();
            self.state.carets.insert(id, CaretState { para: s.head.pos.para, off: s.head.pos.off, scroll: e.scroll() });
        }
    }

    pub fn save_state(&mut self, cx: &mut Context<Self>) {
        self.stash_caret(cx);
        self.state.expanded = self.tree.expanded.iter().cloned().collect();
        self.state.expanded.sort();
        self.queue.write_now(&self.project.workspace_path(), self.state.to_bytes());
    }

    /// Opens a document in the pane (TR-1).
    pub fn open_item(&mut self, id: &str, focus_editor: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.project.is_document(id) {
            return;
        }
        if self.current.as_deref() == Some(id) {
            if focus_editor {
                self.focus_editor(window, cx);
            }
            return;
        }
        if let Some(e) = self.editor.clone() {
            e.update(cx, |e, cx| e.commit_composition(window, cx));
        }
        self.stash_caret(cx);
        let _ = self.queue.flush(Duration::ZERO);
        let Some(model) = self.model_for(id, cx) else { return };
        let mode = self.state.pane.mode.unwrap_or(self.project.manifest.default_mode);
        let zoom = self.state.pane.zoom;
        let caret = self.state.carets.get(id).cloned();
        let editor = cx.new(|cx| {
            let mut e = EditorView::new(model, mode, window, cx);
            e.zoom = if zoom > 0.0 { zoom.clamp(0.5, 3.0) } else { 1.0 };
            if let Some(c) = caret {
                e.set_selection(ViewSelection::caret(DocPos::new(0, Pos::new(c.para, c.off))), cx);
                e.set_scroll(c.scroll);
            }
            e
        });
        self.editor_subs.clear();
        self.editor_subs.push(cx.subscribe_in(&editor, window, |ws: &mut Workspace, _, ev: &EditorEvent, _window, cx| match ev {
            EditorEvent::Hint(s) => ws.notify_text(s.clone(), cx),
            EditorEvent::SelectionChanged => cx.notify(),
            EditorEvent::ModeChanged(m) => {
                ws.state.pane.mode = Some(*m);
                ws.save_state(cx);
                cx.notify();
            }
            EditorEvent::ZoomChanged(z) => {
                ws.state.pane.zoom = *z;
                ws.save_state(cx);
                cx.notify();
            }
            EditorEvent::Blurred => {}
        }));
        self.editor = Some(editor);
        self.current = Some(id.to_string());
        self.state.pane.item = Some(id.to_string());
        self.tree.selected = Some(id.to_string());
        self.doc_stats = None;
        self.save_state(cx);
        if focus_editor {
            self.focus_editor(window, cx);
        }
        cx.notify();
    }

    pub fn focus_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(e) = &self.editor {
            let f = e.read(cx).focus_handle(cx);
            f.focus(window, cx);
        }
    }

    /// Updates titles shown by open documents after a rename.
    pub fn title_changed(&mut self, id: &str, cx: &mut Context<Self>) {
        let title = self.project.item(id).map(display_title).unwrap_or_default();
        if let Some(m) = self.docs.get(id) {
            m.update(cx, |m, cx| {
                m.title = title;
                cx.notify();
            });
        }
    }

    pub fn jump(&mut self, j: Jump, window: &mut Window, cx: &mut Context<Self>) {
        self.open_item(&j.item, true, window, cx);
        if let Some(e) = self.editor.clone() {
            e.update(cx, |e, cx| {
                let src = (0..e.source_count()).find(|&s| e.source(s).read(cx).item == j.item).unwrap_or(0);
                e.jump_to(DocPos::new(src, j.pos), cx);
            });
        }
    }

    // ------------------------------------------------------------ counts

    fn counts_of(&mut self, id: &str, doc: &Document) -> Counts {
        let old = self.para_counts.remove(id).unwrap_or_default();
        let mut old = old;
        let mut next = HashMap::with_capacity(doc.len());
        let mut total = Counts::default();
        for p in doc.paragraphs() {
            let k = Arc::as_ptr(p) as usize;
            let c = match old.remove(&k) {
                Some((_, c)) => c,
                None => count::count_paragraph(p),
            };
            total.add(&c);
            next.insert(k, (p.clone(), c));
        }
        self.para_counts.insert(id.to_string(), next);
        total
    }

    fn current_stats(&mut self, cx: &App) -> Option<(Counts, usize)> {
        let id = self.current.clone()?;
        let m = self.docs.get(&id)?.clone();
        let m = m.read(cx);
        let v = m.buffer.version;
        if let Some(s) = &self.doc_stats {
            if s.item == id && s.version == v {
                return Some((s.counts, s.warnings));
            }
        }
        let doc = m.doc().clone();
        let closing = m.warn_closing.clone();
        let counts = self.counts_of(&id, &doc);
        let warnings = if closing.is_empty() { 0 } else { warnings::document_warnings(&doc, &closing).len() };
        self.doc_stats = Some(DocStats { item: id, version: v, counts, warnings });
        Some((counts, warnings))
    }

    fn manuscript_count(&mut self, cx: &App) -> usize {
        let basis = self.project.manifest.primary_count;
        let mut total = 0;
        for id in self.project.manuscript_documents() {
            let c = match self.docs.get(&id).cloned() {
                Some(m) => {
                    let doc = m.read(cx).doc().clone();
                    self.counts_of(&id, &doc)
                }
                None => match self.disk_counts.get(&id) {
                    Some(c) => *c,
                    None => {
                        let c = self.project.read_text(&id).map(|d| count::count_document(&d)).unwrap_or_default();
                        self.disk_counts.insert(id.clone(), c);
                        c
                    }
                },
            };
            total += c.primary(basis);
        }
        total
    }

    pub fn manuscript_chars(&mut self, cx: &App) -> usize {
        self.manuscript_count(cx)
    }

    // ------------------------------------------------------------ saving and closing

    /// AS-5: flush now and show "Saved".
    fn save_now(&mut self, _: &SaveNow, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition(window, cx);
        self.save_state(cx);
        match self.queue.flush(Duration::from_secs(3)) {
            Ok(()) => self.notify_text(i18n::t("save.saved"), cx),
            Err(f) => self.notify_error(failure_text(&f), cx),
        }
    }

    /// Commits compositions and flushes every pending write (AS-2, AS-8).
    pub fn prepare_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<(), Vec<Failure>> {
        self.commit_composition(window, cx);
        self.save_state(cx);
        self.queue.flush(Duration::from_secs(5))
    }

    /// Commits the editor's composition and queues the result at once: the
    /// editor's `Edited` event arrives only after this update, too late for a
    /// flush that follows (AS-8).
    fn commit_composition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.editor.clone() else { return };
        if !e.read(cx).is_composing() {
            return;
        }
        e.update(cx, |e, cx| e.commit_composition(window, cx));
        let Some(id) = self.current.clone() else { return };
        if let Some(m) = self.docs.get(&id) {
            let m = m.read(cx);
            if !m.buffer.read_only {
                self.queue.text_changed(&self.project.text_path(&id), m.doc().clone(), m.buffer.blank_on_save());
            }
        }
    }

    /// AS-6: "Save a copy elsewhere…" for a failing file: documents first,
    /// each until its current text has been saved elsewhere.
    pub fn save_copy_elsewhere(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let failing = self.queue.failing_paths();
        let is_doc = |p: &PathBuf| self.docs.keys().any(|id| &self.project.text_path(id) == p);
        let ordered: Vec<PathBuf> = failing.iter().filter(|p| is_doc(p)).chain(failing.iter().filter(|p| !is_doc(p))).cloned().collect();
        let candidates: Vec<(PathBuf, Vec<u8>)> = ordered.into_iter().filter_map(|p| self.queue.pending_bytes(&p).map(|b| (p, b))).collect();
        let pick = candidates.iter().position(|(p, b)| self.rescued.get(p) != Some(&hash(b))).unwrap_or(0);
        let Some((path, bytes)) = candidates.into_iter().nth(pick) else { return };
        let name = self
            .docs
            .iter()
            .find(|(id, _)| self.project.text_path(id) == path)
            .and_then(|(id, _)| self.project.item(id).map(display_title))
            .unwrap_or_else(|| "text".into());
        let dir = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from("."));
        let rx = cx.prompt_for_new_path(&dir, Some(&format!("{name}.txt")));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(p))) = rx.await {
                let r = fsx::write_atomic(&p, &bytes);
                let _ = this.update(cx, |ws: &mut Workspace, cx| match r {
                    Ok(()) => {
                        ws.rescued.insert(path, hash(&bytes));
                        ws.notify_text(i18n::t_args("save.copy_saved", &[("path", &p.display().to_string())]), cx)
                    }
                    Err(e) => ws.notify_error(i18n::t_args("save.copy_failed", &[("error", &e.to_string())]), cx),
                });
            }
        })
        .detach();
    }

    // ------------------------------------------------------------ copy for posting and export

    /// The subject of copy and export (EX-1): the tree selection when the tree
    /// has focus, otherwise the active pane's document.
    fn subject(&self, window: &Window, cx: &App) -> Vec<ItemId> {
        if self.tree.focus.contains_focused(window, cx) {
            if let Some(s) = &self.tree.selected {
                return vec![s.clone()];
            }
        }
        self.current.clone().into_iter().collect()
    }

    /// The documents to convert, in tree order. Fails on the first one that
    /// cannot be read: a partial manuscript must not pass for a complete one.
    fn subject_documents(&mut self, subject: &[ItemId], cx: &App) -> Result<Vec<(ItemId, Document)>, (ItemId, std::io::Error)> {
        let mut out = Vec::new();
        for s in subject {
            for id in self.project.subtree(s) {
                let Some(it) = self.project.item(&id) else { continue };
                if !it.kind.has_text() || (&id != s && !it.include_in_export) {
                    continue;
                }
                let doc = match self.docs.get(&id) {
                    Some(m) => {
                        let m = m.read(cx);
                        // TA-9: the unconfirmed indent is written blank.
                        let blank = m.buffer.blank_on_save();
                        let mut paras: Vec<Paragraph> = m.doc().paragraphs().iter().map(|p| (**p).clone()).collect();
                        for b in blank {
                            if let Some(p) = paras.get_mut(b) {
                                *p = Paragraph::default();
                            }
                        }
                        Document::from_paragraphs(paras)
                    }
                    None => match self.project.read_text(&id) {
                        Ok(d) => d,
                        Err(e) => return Err((id, e)),
                    },
                };
                out.push((id, doc));
            }
        }
        Ok(out)
    }

    fn ordered_profiles(&self) -> Vec<Profile> {
        let mut v: Vec<Profile> = self.project.manifest.sites.iter().map(|s| s.profile()).collect();
        for p in Profile::ALL {
            if !v.contains(&p) {
                v.push(p);
            }
        }
        v
    }

    fn open_chooser(&mut self, purpose: Purpose, window: &mut Window, cx: &mut Context<Self>) {
        let subject = self.subject(window, cx);
        if subject.is_empty() {
            self.notify_text(i18n::t("copy.nothing"), cx);
            return;
        }
        let profiles = self.ordered_profiles();
        let last = self.state.last_profile.as_deref().and_then(|k| Profile::ALL.into_iter().find(|p| p.key() == k));
        let index = last.and_then(|l| profiles.iter().position(|p| *p == l)).unwrap_or(0);
        let anchor = self.editor.clone().and_then(|e| e.update(cx, |e, cx| e.caret_anchor(cx)));
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.chooser = Some(Chooser { purpose, profiles, index, subject, focus, anchor });
        cx.notify();
    }

    fn copy_for_posting(&mut self, _: &CopyForPosting, window: &mut Window, cx: &mut Context<Self>) {
        self.open_chooser(Purpose::Copy, window, cx);
    }

    fn export(&mut self, _: &Export, window: &mut Window, cx: &mut Context<Self>) {
        self.open_chooser(Purpose::Export, window, cx);
    }

    fn copy_direct(&mut self, p: Profile, window: &mut Window, cx: &mut Context<Self>) {
        let subject = self.subject(window, cx);
        if subject.is_empty() {
            self.notify_text(i18n::t("copy.nothing"), cx);
            return;
        }
        self.run_profile(p, Purpose::Copy, subject, window, cx);
    }

    fn chooser_move(&mut self, d: isize, cx: &mut Context<Self>) {
        if let Some(c) = &mut self.chooser {
            let n = c.profiles.len() as isize;
            c.index = ((c.index as isize + d).rem_euclid(n)) as usize;
            cx.notify();
        }
    }

    pub fn chooser_pick(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.chooser.take() else { return };
        let p = c.profiles[index.min(c.profiles.len() - 1)];
        self.restore_focus(window, cx);
        self.run_profile(p, c.purpose, c.subject, window, cx);
        cx.notify();
    }

    fn chooser_cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chooser.take().is_some() {
            self.restore_focus(window, cx);
            cx.notify();
        }
    }

    fn restore_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_some() {
            self.focus_editor(window, cx);
        } else {
            self.tree.focus.focus(window, cx);
        }
    }

    fn problem_text(k: &ProblemKind) -> String {
        match k {
            ProblemKind::RubyBaseTooLong { max, .. } | ProblemKind::RubyTextTooLong { max, .. } | ProblemKind::TooLong { max, .. } => {
                i18n::t_args(k.key(), &[("max", &i18n::format_int(*max))])
            }
            ProblemKind::TooShort { min, .. } => i18n::t_args(k.key(), &[("min", &i18n::format_int(*min))]),
            _ => i18n::t(k.key()),
        }
    }

    fn run_profile(&mut self, profile: Profile, purpose: Purpose, subject: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        // AS-2: flush before copy and export.
        if let Some(e) = self.editor.clone() {
            e.update(cx, |e, cx| e.commit_composition(window, cx));
        }
        let _ = self.queue.flush(Duration::from_secs(2));
        let docs = match self.subject_documents(&subject, cx) {
            Ok(d) => d,
            Err((id, e)) => {
                let title = self.project.item(&id).map(display_title).unwrap_or_default();
                self.notify_error(i18n::t_args("export.read_failed", &[("title", &title), ("error", &e.to_string())]), cx);
                return;
            }
        };
        let mut opts = self.project.manifest.export_options();
        if purpose == Purpose::Export && cfg!(target_os = "windows") {
            opts.crlf = true;
        }
        let refs: Vec<&Document> = docs.iter().map(|(_, d)| d).collect();
        let (text, mut problems) = export::convert_documents(&refs, profile, &opts);
        let chars: usize = refs.iter().map(|d| count::count_document(d).primary(self.project.manifest.primary_count)).sum();
        if let Some(site) = profile.site() {
            if let Some(k) = export::length_problems(site, chars) {
                problems.push(Problem { doc: 0, para: 0, off: 0, kind: k });
            }
        }
        let detail: Vec<(String, Option<Jump>)> = problems
            .iter()
            .take(20)
            .map(|p| {
                let jump = docs.get(p.doc).map(|(id, _)| Jump { item: id.clone(), pos: Pos::new(p.para, p.off) });
                (Self::problem_text(&p.kind), jump)
            })
            .collect();
        self.state.last_profile = Some(profile.key().to_string());
        self.save_state(cx);
        let pname = i18n::t(profile.key());
        match purpose {
            Purpose::Copy => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                let msg = i18n::t_args("copy.done", &[("n", &i18n::format_chars(chars)), ("profile", &pname)]);
                self.notify_full(msg, detail, false, !problems.is_empty(), cx);
            }
            Purpose::Export => {
                let title = subject.first().and_then(|s| self.project.item(s)).map(display_title).unwrap_or_default();
                let name = format!("{}.txt", ruqoku_core::util::sanitize_folder_name(&title));
                let dir = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from("."));
                let rx = cx.prompt_for_new_path(&dir, Some(&name));
                cx.spawn_in(window, async move |this, cx| {
                    if let Ok(Ok(Some(path))) = rx.await {
                        // EX-9: export never changes the project; the file is written atomically.
                        let r = fsx::write_atomic(&path, text.as_bytes());
                        let _ = this.update(cx, |ws: &mut Workspace, cx| match r {
                            Ok(()) => {
                                let msg = i18n::t_args("export.done", &[("path", &path.display().to_string()), ("profile", &pname)]);
                                let sticky = !detail.is_empty();
                                ws.notify_full(msg, detail, false, sticky, cx);
                            }
                            Err(e) => ws.notify_error(i18n::t_args("export.failed", &[("error", &e.to_string())]), cx),
                        });
                    }
                })
                .detach();
            }
        }
    }

    // ------------------------------------------------------------ rendering

    fn render_title_bar(&mut self, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let title = self.project.manifest.title.clone();
        let tree_visible = self.state.tree_visible;
        gpui_kit::component::TitleBar::new()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_sm().font_weight(gpui_kit::FontWeight::SEMIBOLD).child(i18n::t("app.name")))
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
                            .tooltip(i18n::t("tree.toggle"))
                            .on_click(cx.listener(|ws, _, window, cx| ws.toggle_tree(&ToggleTree, window, cx))),
                    )
                    .child(
                        Button::new("tb-settings")
                            .ghost()
                            .small()
                            .icon(IconName::Settings)
                            .tooltip(i18n::t("settings.title"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkspaceEvent::OpenSettings))),
                    )
                    .child(
                        Button::new("tb-close")
                            .ghost()
                            .small()
                            .icon(IconName::FolderClosed)
                            .tooltip(i18n::t("project.close"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(WorkspaceEvent::Close))),
                    ),
            )
            .into_any_element()
    }

    fn toggle_tree(&mut self, _: &ToggleTree, window: &mut Window, cx: &mut Context<Self>) {
        self.state.tree_visible = !self.state.tree_visible;
        if !self.state.tree_visible {
            self.focus_editor(window, cx);
        }
        self.save_state(cx);
        cx.notify();
    }

    fn render_pane(&mut self, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let Some(editor) = self.editor.clone() else {
            return div()
                .flex_1()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(c.surround)
                .text_color(c.muted)
                .text_sm()
                .child(i18n::t("pane.no_document"))
                .into_any_element();
        };
        let id = self.current.clone().unwrap_or_default();
        let crumbs = self.project.path_titles(&id).join(" / ");
        let (mode, zoom, sel) = {
            let e = editor.read(cx);
            (e.mode, e.zoom, e.selection())
        };
        let basis = self.project.manifest.primary_count;
        let stats = self.current_stats(cx);
        let footer_count = if sel.is_empty() {
            stats.map(|(c, _)| i18n::format_chars(c.primary(basis))).unwrap_or_default()
        } else {
            let e = editor.read(cx);
            let mut c = Counts::default();
            for (src, r) in e.selected_ranges(cx) {
                c.add(&count::count_range(e.source(src).read(cx).doc(), r.start, r.end));
            }
            let n = c.primary(basis);
            i18n::t_args("count.selection_of", &[("n", &i18n::format_chars(n))])
        };
        let read_only = editor.read(cx).caret_source().read(cx).buffer.read_only;
        let mode_label = match mode {
            WritingMode::Vertical => i18n::t("mode.toggle_v"),
            WritingMode::Horizontal => i18n::t("mode.toggle_h"),
        };
        let header = div()
            .h(px(34.0))
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(c.border)
            .bg(c.bg)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(div().text_sm().text_color(c.muted).truncate().child(crumbs))
                    .when(read_only, |d| d.child(div().text_xs().text_color(c.warning).child(i18n::t("doc.read_only")))),
            )
            .child(
                Button::new("pane-mode")
                    .ghost()
                    .small()
                    .label(mode_label)
                    .tooltip(i18n::t("mode.toggle"))
                    .on_click(cx.listener(|ws, _, _, cx| {
                        if let Some(e) = ws.editor.clone() {
                            e.update(cx, |e, cx| {
                                let m = e.mode.toggled();
                                e.set_mode(m, cx);
                            });
                        }
                    })),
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
            .child(div().child(footer_count))
            .child(
                div()
                    .id("pane-zoom")
                    .cursor_pointer()
                    .child(format!("{}%", (zoom * 100.0).round() as i32))
                    .on_click(cx.listener(|ws, _, _, cx| {
                        if let Some(e) = ws.editor.clone() {
                            e.update(cx, |e, cx| e.set_zoom(1.0, cx));
                        }
                    })),
            );
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(div().flex_1().min_h_0().child(editor))
            .child(footer)
            .into_any_element()
    }

    fn render_status_bar(&mut self, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let status = self.queue.status();
        let (save_text, save_color, failing) = match &status {
            SaveStatus::Saved => (i18n::t("save.saved"), c.muted, false),
            SaveStatus::Saving => (i18n::t("save.saving"), c.muted, false),
            SaveStatus::Failed(f) => (i18n::t_args("save.failed", &[("error", &f.error)]), c.danger, true),
        };
        let basis_chars = self.manuscript_count(cx);
        let warnings = self.current_stats(cx).map(|(_, w)| w).unwrap_or(0);
        let mode = self.editor.as_ref().map(|e| e.read(cx).mode);
        let lang = i18n::lang();
        let mut left = div().flex().items_center().gap_4().child(div().text_color(save_color).child(save_text));
        if failing {
            left = left.child(
                div()
                    .id("save-copy")
                    .cursor_pointer()
                    .text_color(c.accent)
                    .child(i18n::t("save.copy_elsewhere"))
                    .on_click(cx.listener(|ws, _, window, cx| ws.save_copy_elsewhere(window, cx))),
            );
        }
        left = left.child(div().child(i18n::t_args("status.manuscript", &[("n", &i18n::format_chars(basis_chars))])));
        if warnings > 0 {
            left = left.child(
                div()
                    .id("status-warnings")
                    .cursor_pointer()
                    .text_color(c.warning)
                    .child(i18n::t_args("status.warnings", &[("n", &i18n::format_int(warnings))]))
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
                        WritingMode::Vertical => i18n::t("mode.vertical"),
                        WritingMode::Horizontal => i18n::t("mode.horizontal"),
                    })
                    .on_click(cx.listener(|ws, _, _, cx| {
                        if let Some(e) = ws.editor.clone() {
                            e.update(cx, |e, cx| {
                                let m = e.mode.toggled();
                                e.set_mode(m, cx);
                            });
                        }
                    })),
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

    fn next_warning(&mut self, _: &NextWarning, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(e) = self.editor.clone() {
            e.update(cx, |e, cx| e.goto_next_warning(cx));
            self.focus_editor(window, cx);
        }
    }

    fn render_notices(&mut self, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div().absolute().bottom(px(64.0)).right(px(16.0)).flex().flex_col().gap_2().w(px(360.0));
        for n in &self.notices {
            let id = n.id;
            let mut card = div()
                .p_3()
                .flex()
                .flex_col()
                .gap_1()
                .bg(c.bg)
                .border_1()
                .border_color(if n.error { c.danger } else { c.border })
                .rounded(px(8.0))
                .shadow_lg()
                .text_sm()
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .gap_2()
                        .child(div().text_color(if n.error { c.danger } else { c.fg }).child(n.text.clone()))
                        .child(
                            Button::new(SharedString::from(format!("notice-x-{id}")))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .on_click(cx.listener(move |ws, _, _, cx| ws.dismiss(id, cx))),
                        ),
                );
            for (k, (text, jump)) in n.detail.iter().enumerate() {
                let mut row = div().flex().gap_2().text_xs().text_color(c.muted).child(div().flex_1().child(text.clone()));
                if let Some(j) = jump.clone() {
                    row = row.child(
                        div()
                            .id(SharedString::from(format!("notice-{id}-{k}")))
                            .cursor_pointer()
                            .text_color(c.accent)
                            .child(i18n::t("notice.show"))
                            .on_click(cx.listener(move |ws, _, window, cx| ws.jump(j.clone(), window, cx))),
                    );
                }
                card = card.child(row);
            }
            col = col.child(card);
        }
        col.into_any_element()
    }

    fn render_chooser(&mut self, c: &Chrome, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ch = self.chooser.as_ref()?;
        let title = match ch.purpose {
            Purpose::Copy => i18n::t("copy.title"),
            Purpose::Export => i18n::t("export.title"),
        };
        let sites = &self.project.manifest.sites;
        let mut list = div()
            .key_context(CHOOSER)
            .track_focus(&ch.focus)
            .on_action(cx.listener(|ws, _: &ChooserUp, _, cx| ws.chooser_move(-1, cx)))
            .on_action(cx.listener(|ws, _: &ChooserDown, _, cx| ws.chooser_move(1, cx)))
            .on_action(cx.listener(|ws, _: &ChooserConfirm, window, cx| {
                let i = ws.chooser.as_ref().map(|c| c.index).unwrap_or(0);
                ws.chooser_pick(i, window, cx)
            }))
            .on_action(cx.listener(|ws, _: &ChooserCancel, window, cx| ws.chooser_cancel(window, cx)))
            .w(px(280.0))
            .p_1()
            .flex()
            .flex_col()
            .bg(c.bg)
            .border_1()
            .border_color(c.border)
            .rounded(px(8.0))
            .shadow_lg()
            .text_sm()
            .child(div().px_2().py_1().text_xs().text_color(c.muted).child(title));
        for (i, p) in ch.profiles.iter().enumerate() {
            let selected = i == ch.index;
            let is_site = p.site().is_some_and(|s| sites.contains(&s));
            list = list.child(
                div()
                    .id(SharedString::from(format!("chooser-{i}")))
                    .px_2()
                    .py_1()
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .when(selected, |d| d.bg(c.selected))
                    .hover(|d| d.bg(c.hover))
                    .flex()
                    .justify_between()
                    .child(i18n::t(p.key()))
                    .when(is_site, |d| d.child(div().text_xs().text_color(c.muted).child(i18n::t("copy.posting_site"))))
                    .on_click(cx.listener(move |ws, _, window, cx| ws.chooser_pick(i, window, cx))),
            );
        }
        let anchor = ch.anchor.unwrap_or_else(|| {
            let b = window.bounds();
            point(b.size.width / 2.0 - px(140.0), px(120.0))
        });
        // Clicking outside cancels.
        let backdrop = div()
            .id("chooser-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(|ws, _, window, cx| ws.chooser_cancel(window, cx)));
        Some(
            div()
                .absolute()
                .inset_0()
                .child(backdrop)
                .child(deferred(anchored().position(anchor).snap_to_window_with_margin(px(8.0)).child(list)).with_priority(2))
                .into_any_element(),
        )
    }
}

pub fn failure_text(f: &[Failure]) -> String {
    match f.first() {
        Some(x) => i18n::t_args("save.failed", &[("error", &x.error)]),
        None => i18n::t("save.saved"),
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        let title_bar = self.render_title_bar(&c, cx);
        let tree = if self.state.tree_visible { Some(self.render_tree(&c, window, cx)) } else { None };
        let pane = self.render_pane(&c, cx);
        let status = self.render_status_bar(&c, cx);
        let notices = self.render_notices(&c, cx);
        let chooser = self.render_chooser(&c, window, cx);
        div()
            .key_context(WORKSPACE)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::save_now))
            .on_action(cx.listener(Self::toggle_tree))
            .on_action(cx.listener(Self::copy_for_posting))
            .on_action(cx.listener(Self::export))
            .on_action(cx.listener(Self::next_warning))
            .on_action(cx.listener(|ws, _: &CopyKakuyomu, window, cx| ws.copy_direct(Profile::Kakuyomu, window, cx)))
            .on_action(cx.listener(|ws, _: &CopyNarou, window, cx| ws.copy_direct(Profile::Narou, window, cx)))
            .on_action(cx.listener(|ws, _: &CopyPlainReadings, window, cx| ws.copy_direct(Profile::PlainReadings, window, cx)))
            .on_action(cx.listener(|ws, _: &CopyPlainText, window, cx| ws.copy_direct(Profile::PlainText, window, cx)))
            .on_action(cx.listener(Self::new_document))
            .on_action(cx.listener(Self::new_folder))
            .on_action(cx.listener(|ws, _: &DismissNotices, _, cx| {
                ws.notices.clear();
                cx.notify();
            }))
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
                    .when_some(tree, |d, t| d.child(t))
                    .child(pane),
            )
            .child(status)
            .child(notices)
            .when_some(chooser, |d, ch| d.child(ch))
    }
}

/// Text of a document with spans in canonical notation, for tests and debugging.
pub fn notation_of(doc: &Document) -> String {
    notation::write_document(doc)
}

#[allow(dead_code)]
fn kind_is_container(k: ItemKind) -> bool {
    k.can_have_children()
}

fn hash(b: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.hash(&mut h);
    h.finish()
}
