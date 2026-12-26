mod options;
mod results;
mod view;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent, ScrollHandle, ScrollStrategy,
    Subscription, Task, UniformListScrollHandle, Window,
};
use ruqoku_core::doc::Pos;
use ruqoku_core::names::NameIndex;
use ruqoku_core::project::{ItemId, TextKind, display_title};
use ruqoku_editor::Translate;
use ruqoku_proofread::{Book, Hit, Report, ScanError, Settings, analyze_cancellable};

use super::{SidebarTab, Workspace};
use crate::pane::Pane;
use crate::project::{ExportText, ProjectEvent, ProjectModel};
use options::{Options, ReviewSettings};
use results::{Detail, Filter, Index, Row, Spellings, Topic};

const ROW_INSET: f32 = 8.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Document,
    Manuscript,
}

struct Sources {
    items: Vec<ItemId>,
    revision: u64,
    names: u64,
}

impl Sources {
    fn current(&mut self, scope: Scope, model: &ProjectModel) -> bool {
        let p = model.project();
        if self.names != model.names().stamp() {
            return false;
        }
        if self.revision == p.revision() {
            return true;
        }
        self.revision = p.revision();
        match scope {
            Scope::Document => p.is_document(&self.items[0]) && !p.in_trash(&self.items[0]),
            Scope::Manuscript => self.items == p.manuscript_documents(),
        }
    }
}

enum Problem {
    Changed,
    Document(ItemId, &'static str),
    Message(&'static str),
}

enum Pass {
    Setup(Option<Problem>),
    Running { sources: Sources, _scan: ScanTask },
    Ready(Box<Review>),
}

impl Pass {
    fn has_problem(&self) -> bool {
        matches!(self, Self::Setup(Some(_)))
    }
}

struct ScanTask {
    cancelled: Arc<AtomicBool>,
    _delivery: Task<()>,
}

impl Drop for ScanTask {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Overview,
    Documents,
    Rows(Topic),
    Hits { topic: Topic, row: usize, variant: Variant },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Variant {
    All,
    Form(usize),
    SameContext,
    Unassigned,
}

struct Review {
    sources: Sources,
    report: Arc<Report>,
    filter: Filter,
    index: Index,
    page: Page,
    cursor: usize,
    overview: ScrollHandle,
    filtering: Option<Task<()>>,
    pending_jump: Option<Subscription>,
}

impl Review {
    fn hits(&self) -> &[Hit] {
        let Page::Hits { topic, row, variant } = self.page else { return &[] };
        let row = &self.index.rows(topic)[row];
        match (&row.detail, variant) {
            (_, Variant::Form(i)) => &row.forms()[i].hits,
            (Detail::Spelling { same_context, .. }, Variant::SameContext) => same_context,
            (Detail::Spelling { uncertain, .. }, Variant::Unassigned) => uncertain,
            _ => &row.hits,
        }
    }

    fn len(&self) -> usize {
        match self.page {
            Page::Overview => Topic::ALL.len() + usize::from(self.sources.items.len() > 1),
            Page::Documents => self.sources.items.len(),
            Page::Rows(topic) => self.index.rows(topic).len(),
            Page::Hits { .. } => self.hits().len(),
        }
    }

    fn open(&mut self, page: Page, cursor: usize, scroll: &UniformListScrollHandle) {
        self.pending_jump = None;
        self.page = page;
        self.cursor = cursor;
        if page == Page::Overview {
            self.overview.scroll_to_item(if cursor == 0 { 0 } else { cursor + 1 });
        } else {
            scroll.scroll_to_item(cursor, if cursor == 0 { ScrollStrategy::Top } else { ScrollStrategy::Nearest });
        }
    }
}

pub(super) enum Request {
    Scan,
    Remember(Settings),
    Visit { hit: Hit, edit: bool },
    Leave,
}

pub(super) struct Panel {
    project: Entity<ProjectModel>,
    focus: FocusHandle,
    here: Option<ItemId>,
    columns: usize,
    scope: Scope,
    options: Options,
    pass: Pass,
    setup_scroll: ScrollHandle,
    scroll: UniformListScrollHandle,
    _subs: [Subscription; 2],
}

impl EventEmitter<Request> for Panel {}

impl Focusable for Panel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Panel {
    pub(super) fn new(
        project: Entity<ProjectModel>,
        saved: Option<&Settings>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subs = [
            cx.subscribe(&project, |this: &mut Self, _, event: &ProjectEvent, cx| {
                let changed = |r: &Review, id: &ItemId| {
                    r.sources.items.iter().position(|item| item == id).is_some_and(|scene| {
                        let doc = this.project.read(cx).open_doc(id);
                        doc.is_none_or(|m| m.read(cx).doc() != &r.report.scenes[scene].doc)
                    })
                };
                let affected = match (&this.pass, event) {
                    (Pass::Running { sources, .. }, ProjectEvent::TextChanged(id, TextKind::Body)) => {
                        sources.items.contains(id)
                    }
                    (Pass::Ready(r), ProjectEvent::TextChanged(id, TextKind::Body) | ProjectEvent::Loaded(id, _)) => {
                        changed(r, id)
                    }
                    (Pass::Ready(r), ProjectEvent::BatchLoaded(items)) => items.iter().any(|(id, _)| changed(r, id)),
                    _ => false,
                };
                if affected {
                    this.stale(cx);
                }
            }),
            cx.observe(&project, |this: &mut Self, model, cx| {
                let sources = match &mut this.pass {
                    Pass::Running { sources, .. } => sources,
                    Pass::Ready(r) => &mut r.sources,
                    Pass::Setup(_) => return cx.notify(),
                };
                if !sources.current(this.scope, model.read(cx)) {
                    this.stale(cx);
                } else {
                    cx.notify();
                }
            }),
        ];
        Self {
            project,
            focus: cx.focus_handle().tab_stop(true),
            here: None,
            columns: 0,
            scope: Scope::Document,
            options: Options::new(saved.unwrap_or(&Settings::default()), window, cx),
            pass: Pass::Setup(None),
            setup_scroll: ScrollHandle::new(),
            scroll: UniformListScrollHandle::new(),
            _subs: subs,
        }
    }

    pub(super) fn set_place(&mut self, here: Option<ItemId>, width: f32, cx: &mut Context<Self>) {
        let columns = ((width - 4. * ROW_INSET - 1.) / crate::scale::LIST.as_f32()) as usize;
        if self.columns != columns {
            self.columns = columns;
            cx.notify();
        }
        let p = self.project.read(cx).project();
        let here = here.filter(|id| p.is_document(id) && !p.in_trash(id));
        if self.here != here {
            if self.scope == Scope::Document && here.is_some() && here.as_ref() != self.scanned_document() {
                self.pass = Pass::Setup(None);
            }
            self.here = here;
            cx.notify();
        }
    }

    fn scanned_document(&self) -> Option<&ItemId> {
        match &self.pass {
            Pass::Setup(_) => None,
            Pass::Running { sources, .. } => sources.items.first(),
            Pass::Ready(r) => r.sources.items.first(),
        }
    }

    fn title(&self, id: &ItemId, cx: &App) -> String {
        self.project.read(cx).project().item(id).map(|item| display_title(item, cx.lang())).unwrap_or_default()
    }

    fn stale(&mut self, cx: &mut Context<Self>) {
        self.pass = Pass::Setup(Some(Problem::Changed));
        cx.notify();
    }

    fn rescan_after_problem(&self, cx: &mut Context<Self>) {
        if self.pass.has_problem() {
            cx.emit(Request::Scan);
        }
    }

    fn scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.options.loading() || matches!(self.pass, Pass::Running { .. }) {
            return;
        }
        self.setup_scroll.scroll_to_item(0);
        let settings = match self.options.settings(cx) {
            Ok(s) => s,
            Err(key) => {
                self.pass = Pass::Setup(Some(Problem::Message(key)));
                cx.notify();
                return;
            }
        };
        let model = self.project.read(cx);
        let p = model.project();
        let items: Vec<_> = match self.scope {
            Scope::Document => self.here.as_ref().or_else(|| self.scanned_document()).cloned().into_iter().collect(),
            Scope::Manuscript => p.manuscript_documents(),
        };
        if items.is_empty() {
            self.pass = Pass::Setup(Some(Problem::Message("proofread.no_documents")));
            cx.notify();
            return;
        }
        let bodies: Vec<_> = items
            .iter()
            .map(|id| {
                let text = match model.open_doc(id) {
                    Some(m) => ExportText::Open(m.read(cx).doc().clone()),
                    None => ExportText::File(p.body_file(id)),
                };
                (id.clone(), text)
            })
            .collect();
        let names = model.names().clone();
        let sources = Sources { items, revision: p.revision(), names: names.stamp() };
        let pack = self.options.pack();
        cx.emit(Request::Remember(settings.clone().into_saved()));
        let cancelled = Arc::new(AtomicBool::new(false));
        let signal = cancelled.clone();
        let work = cx.background_spawn(async move {
            check(&bodies, &names, settings, pack.as_deref().unwrap_or(""), || signal.load(Ordering::Relaxed))
        });
        let delivery = cx.spawn_in(window, async move |panel, cx| {
            let checked = work.fallible().await.unwrap_or(Err(Problem::Message("proofread.failed")));
            let _ = panel.update_in(cx, |panel, window, cx| {
                let Pass::Running { mut sources, .. } = std::mem::replace(&mut panel.pass, Pass::Setup(None)) else {
                    return;
                };
                if panel.focus.contains_focused(window, cx) {
                    panel.focus.focus(window, cx);
                }
                if !sources.current(panel.scope, panel.project.read(cx)) {
                    return panel.stale(cx);
                }
                panel.pass = match checked {
                    Ok((report, index)) => {
                        panel.scroll.scroll_to_item(0, ScrollStrategy::Top);
                        Pass::Ready(Box::new(Review {
                            sources,
                            report: Arc::new(report),
                            filter: Filter::default(),
                            index,
                            page: Page::Overview,
                            cursor: 0,
                            overview: ScrollHandle::new(),
                            filtering: None,
                            pending_jump: None,
                        }))
                    }
                    Err(problem) => Pass::Setup(Some(problem)),
                };
                cx.notify();
            });
        });
        self.pass = Pass::Running { sources, _scan: ScanTask { cancelled, _delivery: delivery } };
        cx.notify();
    }

    fn refilter(&mut self, filter: Filter, page: Page, cx: &mut Context<Self>) {
        let Pass::Ready(r) = &mut self.pass else { return };
        let report = r.report.clone();
        let ignored = self.options.ignored(cx);
        let work = cx.background_spawn(async move { Index::new(&report, filter, &ignored) });
        r.filter = filter;
        let cursor = if let Page::Hits { row, .. } = r.page { row } else { 0 };
        r.open(page, cursor, &self.scroll);
        r.filtering = Some(cx.spawn(async move |panel, cx| {
            let index = work.await;
            let _ = panel.update(cx, |panel, cx| {
                let Pass::Ready(r) = &mut panel.pass else { return };
                r.index = index;
                r.filtering = None;
                if r.cursor != 0 && r.cursor >= r.len() {
                    r.open(r.page, r.len().saturating_sub(1), &panel.scroll);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        if let Pass::Ready(r) = &mut self.pass {
            match r.page {
                Page::Overview if r.filter.scene.is_some() => {
                    let filter = Filter { scene: None, ..r.filter };
                    return self.refilter(filter, Page::Overview, cx);
                }
                Page::Overview => self.pass = Pass::Setup(None),
                Page::Documents => r.open(Page::Overview, Topic::ALL.len(), &self.scroll),
                Page::Rows(topic) => {
                    let i = Topic::ALL.iter().position(|&t| t == topic).unwrap();
                    r.open(Page::Overview, i, &self.scroll);
                }
                Page::Hits { topic, row, .. } => r.open(Page::Rows(topic), row, &self.scroll),
            }
        } else if matches!(self.pass, Pass::Running { .. }) {
            self.pass = Pass::Setup(None);
        } else {
            cx.emit(Request::Leave);
        }
        cx.notify();
    }

    fn choose(&mut self, at: usize, edit: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Pass::Ready(r) = &mut self.pass else { return };
        if r.filtering.is_some() || at >= r.len() {
            return;
        }
        self.focus.focus(window, cx);
        match r.page {
            Page::Overview => {
                let page = Topic::ALL.get(at).map_or(Page::Documents, |&topic| Page::Rows(topic));
                r.open(page, 0, &self.scroll);
            }
            Page::Documents => {
                let filter = Filter { scene: Some(at), ..r.filter };
                return self.refilter(filter, Page::Overview, cx);
            }
            Page::Rows(topic) => {
                let row = &r.index.rows(topic)[at];
                let variant = if topic == Topic::Spelling && r.filter.spellings == Spellings::SameContext {
                    Variant::SameContext
                } else if row.hits.is_empty() {
                    Variant::Unassigned
                } else {
                    row.rare_form().map_or(Variant::All, Variant::Form)
                };
                r.open(Page::Hits { topic, row: at, variant }, 0, &self.scroll);
                if let Some(&hit) = r.hits().first() {
                    cx.emit(Request::Visit { hit, edit: false });
                }
            }
            Page::Hits { .. } => {
                r.cursor = at;
                self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
                cx.emit(Request::Visit { hit: r.hits()[at], edit });
            }
        }
        cx.notify();
    }

    fn variant(&mut self, variant: Variant, window: &mut Window, cx: &mut Context<Self>) {
        let Pass::Ready(r) = &mut self.pass else { return };
        let Page::Hits { topic, row, .. } = r.page else { return };
        r.open(Page::Hits { topic, row, variant }, 0, &self.scroll);
        self.choose(0, false, window, cx);
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) || event.keystroke.modifiers.modified() {
            return;
        }
        match (&mut self.pass, event.keystroke.key.as_str()) {
            (_, "escape" | "backspace") | (Pass::Ready(_), "left") => self.back(cx),
            (Pass::Setup(_), "left" | "right") => {
                self.scope = if event.keystroke.key == "left" { Scope::Document } else { Scope::Manuscript };
                self.pass = Pass::Setup(None);
                cx.notify();
            }
            (Pass::Setup(_), "enter") => cx.emit(Request::Scan),
            (Pass::Ready(r), "enter" | "right") => {
                let at = r.cursor;
                self.choose(at, true, window, cx);
            }
            (Pass::Ready(r), "up" | "down" | "home" | "end") if r.filtering.is_none() && r.len() > 0 => {
                let last = r.len() - 1;
                let at = match event.keystroke.key.as_str() {
                    "home" => 0,
                    "end" => last,
                    "up" => r.cursor.saturating_sub(1),
                    _ => (r.cursor + 1).min(last),
                };
                if matches!(r.page, Page::Hits { .. }) {
                    self.choose(at, false, window, cx);
                } else {
                    r.cursor = at;
                    if r.page == Page::Overview {
                        r.overview.scroll_to_item(at + 1);
                    } else {
                        self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
                    }
                    cx.notify();
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

fn check(
    bodies: &[(ItemId, ExportText)],
    names: &NameIndex,
    settings: ReviewSettings,
    pack: &str,
    cancelled: impl Fn() -> bool,
) -> Result<(Report, Index), Problem> {
    let mut scenes = Vec::with_capacity(bodies.len());
    let mut versions = Vec::new();
    for (id, body) in bodies {
        if cancelled() {
            return Err(Problem::Changed);
        }
        scenes.push(match body {
            ExportText::Open(doc) => doc.clone(),
            ExportText::File(file) => {
                let (body, version) =
                    file.read_version().map_err(|_| Problem::Document(id.clone(), "proofread.unreadable"))?;
                versions.push(version);
                body.doc
            }
        });
    }
    let names = names.names().iter().map(|name| name.text.clone()).collect();
    let report = analyze_cancellable(Book { names, scenes }, &settings.scan, pack, cancelled).map_err(|e| match e {
        ScanError::Nul(i) => Problem::Document(bodies[i].0.clone(), "proofread.nul"),
        ScanError::TooLarge(i) => Problem::Document(bodies[i].0.clone(), "proofread.too_large"),
        ScanError::Cancelled => Problem::Changed,
        ScanError::Settings(_) | ScanError::InvalidInput(_) => Problem::Message("proofread.failed"),
    })?;
    let index = Index::new(&report, Filter::default(), &settings.ignored);
    if versions.iter().any(|v| !v.is_current()) {
        return Err(Problem::Changed);
    }
    Ok((report, index))
}

impl Workspace {
    pub(super) fn show_proofread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_sidebar(SidebarTab::Proofread, window, cx);
        self.proofread.update(cx, |panel, cx| panel.rescan_after_problem(cx));
    }

    pub(super) fn on_proofread(
        &mut self,
        panel: &Entity<Panel>,
        request: &Request,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match *request {
            Request::Remember(ref settings) => {
                let saved = (settings != &Settings::default()).then_some(settings);
                if self.state.last_proofread.as_ref() != saved {
                    self.state.last_proofread = saved.cloned();
                    self.save_state(cx);
                }
            }
            Request::Scan => {
                self.commit_compositions(window, cx);
                panel.read(cx).focus_handle(cx).focus(window, cx);
                let panel = panel.downgrade();
                // Let the IME commit's edit events run before starting the new pass.
                cx.spawn_in(window, async move |_, cx| {
                    let _ = panel.update_in(cx, |panel, window, cx| panel.scan(window, cx));
                })
                .detach();
            }
            Request::Visit { hit, edit } => {
                let Pass::Ready(r) = &panel.read(cx).pass else { return };
                let id = r.sources.items[hit.scene as usize].clone();
                if !self.project.read(cx).project().is_document(&id) {
                    return panel.update(cx, |p, cx| p.stale(cx));
                }
                if !self.active_pane().read(cx).shows(&id) {
                    let Some(i) = self.unlocked_pane(window, cx) else { return };
                    self.open_text(i, &id, window, cx);
                    self.activate_pane(i, window, cx);
                }
                self.visit_when_loaded(hit, edit, window, cx);
            }
            Request::Leave => self.restore_focus(window, cx),
        }
    }

    fn visit_when_loaded(&mut self, hit: Hit, edit: bool, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane().clone();
        if !pane.read(cx).is_loading() {
            return self.select_if_snapshot_matches(&pane, hit, edit, window, cx);
        }
        let after_load = cx.observe_in(&pane, window, move |ws, pane, window, cx| {
            if !pane.read(cx).is_loading() {
                ws.select_if_snapshot_matches(&pane, hit, edit, window, cx);
            }
        });
        self.proofread.update(cx, |panel, _| {
            if let Pass::Ready(r) = &mut panel.pass {
                r.pending_jump = Some(after_load);
            }
        });
    }

    fn select_if_snapshot_matches(
        &mut self,
        pane: &Entity<Pane>,
        hit: Hit,
        edit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self.state.tree_visible && self.sidebar == SidebarTab::Proofread && pane == self.active_pane();
        self.proofread.update(cx, |panel, cx| {
            let Pass::Ready(r) = &mut panel.pass else { return };
            r.pending_jump = None;
            let i = hit.scene as usize;
            let model = panel.project.read(cx);
            if !r.sources.current(panel.scope, model) {
                return panel.stale(cx);
            }
            let id = &r.sources.items[i];
            if !shown || !panel.focus.is_focused(window) || !pane.read(cx).shows(id) {
                return;
            }
            let live = model.open_doc(id).map(|m| m.read(cx).doc());
            if live != Some(&r.report.scenes[i].doc) {
                return panel.stale(cx);
            }
            let at = |byte: u32| Pos::new(hit.paragraph as usize, byte as usize);
            pane.update(cx, |pane, cx| {
                pane.select_in(id, at(hit.start)..at(hit.end), cx);
                if edit {
                    pane.focus(window, cx);
                }
            });
        });
    }
}
