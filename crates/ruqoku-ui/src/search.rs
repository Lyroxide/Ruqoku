//! Project search (§8.2): the sidebar's Search tab. Results appear as the
//! query is typed (SR-1), grouped by item, in tree order. The search runs on
//! a background thread in batches, so the first results show while the rest
//! of the project is still searched (SR-7), and the results of the query
//! before stay until the first batch of the new one arrives.
//!
//! The results follow the project: an item whose text changes is searched
//! again on its own, and a change to the items (a rename, a move, a new
//! keyword) searches the project again, so that a result opens at the text
//! as it is now.
//!
//! Opening a result and replacing in project are the workspace's: the panel
//! says which result or which items, with the query they were found by.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Enter, Input, InputEvent, InputState};
use gpui_kit::component::{Disableable, IconName, Selectable, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, HighlightStyle,
    InteractiveElement, IntoElement, ParentElement, Render, ScrollStrategy, SharedString, StatefulInteractiveElement,
    Styled, StyledText, Subscription, Task, UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};

use ruqoku_core::doc::{Document, Pos};
use ruqoku_core::i18n;
use ruqoku_core::project::{BodyFile, ItemId, ItemKind, PlainFile, Project, TextKind, display_title};
use ruqoku_core::search::{self, Field, Hit, ItemTexts, Matcher, Query};
use ruqoku_editor::Translate;

use crate::project::{ProjectEvent, ProjectModel};
use crate::theme::chrome;

/// Items searched in one background batch.
const BATCH: usize = 32;

/// Batches searched at once, at most (SR-7). The results still arrive in
/// tree order. `cargo bench -p ruqoku-core --bench search` measures the same.
const PARALLEL: usize = 4;

/// Past this many matches the search stops, and says so.
pub const MAX_HITS: usize = 10_000;

/// The height of a result row.
const ROW: f32 = 24.0;

/// Characters of context kept before a match in a result row, so that the
/// match shows in a narrow sidebar.
const LEAD: usize = 8;

/// The sidebar's tabs (§4.3). Collections come with M4.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SidebarTab {
    #[default]
    Tree,
    Search,
}

/// The tab strip at the head of the sidebar; `other` switches to the tab
/// not shown.
pub fn sidebar_tabs<T: 'static>(
    current: SidebarTab,
    other: fn(&mut T, &mut Window, &mut Context<T>),
    cx: &mut Context<T>,
) -> Div {
    let lang = cx.lang();
    let tab = |id: &'static str, label: String, which: SidebarTab, cx: &mut Context<T>| {
        Button::new(id).ghost().xsmall().label(label).selected(which == current).on_click(cx.listener(
            move |this, _, window, cx| {
                if which != current {
                    other(this, window, cx);
                }
            },
        ))
    };
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(tab("sidebar-tree", lang.t("tree.title"), SidebarTab::Tree, cx))
        .child(tab("sidebar-search", lang.t("search.title"), SidebarTab::Search, cx))
}

// ------------------------------------------------------------ reading texts

enum Body {
    None,
    Open(Document),
    File(BodyFile),
}

/// The texts of an item that a search or a replace needs: open documents
/// as they are now, the rest to be read from their files, or from what the
/// save queue is about to write there, on a background thread (AR-21).
pub struct TextSource {
    id: ItemId,
    title: String,
    keywords: Vec<String>,
    body: Body,
    synopsis: Option<PlainFile>,
    notes: Option<PlainFile>,
}

/// An item's texts once read.
#[derive(Clone, Debug)]
pub struct ItemText {
    pub id: ItemId,
    pub title: String,
    pub keywords: Vec<String>,
    pub body: Option<Document>,
    pub synopsis: String,
    pub notes: String,
}

impl ItemText {
    pub fn texts(&self) -> ItemTexts<'_> {
        ItemTexts {
            title: &self.title,
            body: self.body.as_ref(),
            synopsis: &self.synopsis,
            notes: &self.notes,
            keywords: self.keywords.iter().map(String::as_str).collect(),
        }
    }
}

impl TextSource {
    /// What of an item the fields look in; None for a root, which is never
    /// a result.
    pub fn new(m: &ProjectModel, id: &ItemId, fields: &[Field], cx: &App) -> Option<TextSource> {
        let p = m.project();
        let it = p.item(id)?;
        if it.kind == ItemKind::Root {
            return None;
        }
        let wants = |f: Field| fields.contains(&f);
        let body = match m.open_doc(id) {
            _ if !wants(Field::Text) || !p.is_document(id) => Body::None,
            Some(d) => Body::Open(d.read(cx).doc().clone()),
            None => Body::File(p.body_file(id)),
        };
        let keywords = match wants(Field::Keywords) {
            true => it.keywords.iter().filter_map(|k| p.manifest().keyword(k)).map(|k| k.name.clone()).collect(),
            false => Vec::new(),
        };
        Some(TextSource {
            id: id.clone(),
            title: it.title.clone(),
            keywords,
            body,
            synopsis: wants(Field::Synopsis).then(|| p.plain_file(id, TextKind::Synopsis)),
            notes: wants(Field::Notes).then(|| p.plain_file(id, TextKind::Notes)),
        })
    }

    /// Reads what is not in memory. A text that cannot be read is left out,
    /// and the answer says so.
    pub fn read(self) -> (ItemText, bool) {
        let mut failed = false;
        let body = match self.body {
            Body::None => None,
            Body::Open(d) => Some(d),
            Body::File(f) => match f.read() {
                Ok(b) => Some(b.doc),
                Err(_) => {
                    failed = true;
                    None
                }
            },
        };
        let mut plain = |f: Option<PlainFile>| match f.map(|f| f.read()) {
            Some(Ok(s)) => s,
            Some(Err(_)) => {
                failed = true;
                String::new()
            }
            None => String::new(),
        };
        let synopsis = plain(self.synopsis);
        let notes = plain(self.notes);
        (ItemText { id: self.id, title: self.title, keywords: self.keywords, body, synopsis, notes }, failed)
    }
}

/// Reads and searches a batch of items; also says how many could not be read.
fn search_batch(batch: Vec<TextSource>, m: &Matcher, fields: &[Field]) -> (Vec<ItemResult>, usize) {
    let mut out = Vec::new();
    let mut failed = 0;
    for s in batch {
        let (t, bad) = s.read();
        failed += usize::from(bad);
        let hits = search::search_item(m, &t.texts(), fields);
        if !hits.is_empty() {
            out.push(ItemResult { id: t.id, hits });
        }
    }
    (out, failed)
}

/// The items searched, in tree order: those under the roots not left out
/// (SR-2).
fn candidates(p: &Project, skip: &HashSet<ItemId>) -> Vec<ItemId> {
    p.roots().into_iter().filter(|r| !skip.contains(r)).flat_map(|r| p.subtree(&r).into_iter().skip(1)).collect()
}

// ------------------------------------------------------------ the panel

/// An item's matches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemResult {
    pub id: ItemId,
    pub hits: Vec<Hit>,
}

#[derive(Clone, Debug)]
pub enum SearchEvent {
    /// Open the item at the match (SR-4).
    Open {
        item: ItemId,
        hit: Hit,
        query: Query,
    },
    /// Replace the matches of these items (SR-5), after a preview.
    Replace {
        query: Query,
        fields: Vec<Field>,
        items: Vec<ItemId>,
        with: String,
    },
    ShowTree,
    /// A search for this text started, wherever it was typed.
    Searched(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Item(usize),
    Hit(usize, usize),
}

pub struct SearchPanel {
    project: Entity<ProjectModel>,
    focus: FocusHandle,
    query: Entity<InputState>,
    with: Entity<InputState>,
    replacing: bool,
    /// The options (SR-3); its text is unused.
    opts: Query,
    /// The fields searched, in the order of [`Field::ALL`] (SR-2).
    fields: Vec<Field>,
    /// The roots left out; the trash at first (SR-2).
    skip: HashSet<ItemId>,
    results: Vec<ItemResult>,
    rows: Vec<Row>,
    /// The query and fields the results are of.
    searched: Option<(Query, Vec<Field>)>,
    /// The result last opened.
    current: Option<(usize, usize)>,
    /// The item and match of the result last opened, kept while the same
    /// query is searched again.
    keep: Option<(ItemId, usize)>,
    /// The project's revision the results are of.
    revision: u64,
    /// Items whose texts changed since they were searched.
    dirty: HashSet<ItemId>,
    /// Those items being searched again.
    updating: Option<Task<()>>,
    searching: bool,
    /// The next batch replaces the results, which are of the query before.
    fresh: bool,
    /// Items whose texts could not be read.
    unreadable: usize,
    /// The search stopped at [`MAX_HITS`].
    truncated: bool,
    error: Option<String>,
    task: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    _subs: Vec<Subscription>,
}

impl EventEmitter<SearchEvent> for SearchPanel {}

impl Focusable for SearchPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SearchPanel {
    pub fn new(project: Entity<ProjectModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let lang = cx.lang();
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(lang.t("search.placeholder")));
        let with = cx.new(|cx| InputState::new(window, cx).placeholder(lang.t("find.with")));
        let subs = vec![
            cx.subscribe_in(&query, window, |this: &mut Self, _, ev: &InputEvent, _, cx| match ev {
                InputEvent::Change => this.query_changed(cx),
                InputEvent::PressEnter { shift, .. } => this.step(!*shift, cx),
                _ => {}
            }),
            cx.subscribe_in(&with, window, |this: &mut Self, _, ev: &InputEvent, _, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.replace(cx);
                }
            }),
            cx.subscribe(&project, |this: &mut Self, _, ev: &ProjectEvent, cx| match ev {
                ProjectEvent::TextChanged(id) | ProjectEvent::PlainChanged(id, ..) | ProjectEvent::PlainSaved(id) => {
                    this.item_changed(id.clone(), cx)
                }
                _ => {}
            }),
            cx.observe(&project, |this: &mut Self, project, cx| {
                if project.read(cx).project().revision() != this.revision {
                    this.refresh(cx);
                }
            }),
        ];
        let trash = project.read(cx).project().manifest().trash.clone();
        SearchPanel {
            project,
            focus: cx.focus_handle(),
            query,
            with,
            replacing: false,
            opts: Query::default(),
            fields: Field::ALL.to_vec(),
            skip: HashSet::from([trash]),
            results: Vec::new(),
            rows: Vec::new(),
            searched: None,
            current: None,
            keep: None,
            revision: 0,
            dirty: HashSet::new(),
            updating: None,
            searching: false,
            fresh: false,
            unreadable: 0,
            truncated: false,
            error: None,
            task: None,
            scroll: UniformListScrollHandle::new(),
            _subs: subs,
        }
    }

    pub fn query_input(&self) -> &Entity<InputState> {
        &self.query
    }

    pub fn replace_input(&self) -> &Entity<InputState> {
        &self.with
    }

    pub fn results(&self) -> &[ItemResult] {
        &self.results
    }

    /// The search is still running.
    pub fn is_searching(&self) -> bool {
        self.searching
    }

    /// The query the results are of.
    pub fn searched(&self) -> Option<&Query> {
        self.searched.as_ref().map(|(q, _)| q)
    }

    /// `Mod+Shift+F` (SR-1): the query field takes focus with its text
    /// selected, or with the text given, and the search runs again, as the
    /// project may have changed since.
    pub fn open(&mut self, text: Option<String>, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.replacing |= replace;
        if let Some(t) = text {
            self.query.update(cx, |q, cx| q.set_value(t, window, cx));
        }
        self.query.update(cx, |q, cx| {
            q.focus(window, cx);
            q.select_all(window, cx);
        });
        self.search(cx);
    }

    /// The title bar's field (SH-5): the query is what it holds, searched
    /// as it is typed there.
    pub fn set_query(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.query.read(cx).value().as_ref() != text {
            self.query.update(cx, |q, cx| q.set_value(text.to_string(), window, cx));
        }
        self.query_changed(cx);
    }

    /// Searches again: after a replace in project, or once the project
    /// changed.
    /// The result last opened stays the current one.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.searched.is_some() {
            let keep = self.current.and_then(|(i, k)| self.results.get(i).map(|r| (r.id.clone(), k)));
            self.search(cx);
            self.keep = keep;
        }
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.task = None;
        self.updating = None;
        self.dirty.clear();
        self.keep = None;
        self.searching = false;
        self.results.clear();
        self.rows.clear();
        self.searched = None;
        self.current = None;
        self.unreadable = 0;
        self.truncated = false;
        cx.notify();
    }

    /// The field reports a change also when its text stays the same (on
    /// Enter, or as a composition ends), which must not start the search
    /// again and lose the result last opened.
    fn query_changed(&mut self, cx: &mut Context<Self>) {
        let text = self.query.read(cx).value();
        if self.searched.as_ref().is_none_or(|(q, _)| q.text != text.as_ref()) {
            self.search(cx);
        }
    }

    /// Starts the search for what the field holds (SR-1). The results of
    /// the search before stay until the first batch of this one arrives.
    fn search(&mut self, cx: &mut Context<Self>) {
        let text = self.query.read(cx).value().to_string();
        cx.emit(SearchEvent::Searched(text.clone()));
        self.error = None;
        let query = Query { text, ..self.opts.clone() };
        let matcher = match Matcher::new(&query) {
            Ok(m) => m,
            Err(e) => {
                if !query.text.is_empty() {
                    self.error = Some(cx.t(e.key()));
                }
                return self.clear(cx);
            }
        };
        if self.fields.is_empty() {
            return self.clear(cx);
        }
        let fields = self.fields.clone();
        let mut jobs: VecDeque<TextSource> = {
            let app: &App = cx;
            let m = self.project.read(app);
            candidates(m.project(), &self.skip).iter().filter_map(|id| TextSource::new(m, id, &fields, app)).collect()
        };
        self.searched = Some((query, fields.clone()));
        self.revision = self.project.read(cx).project().revision();
        self.dirty.clear();
        self.updating = None;
        self.keep = None;
        self.searching = true;
        self.fresh = true;
        let width = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, PARALLEL);
        self.task = Some(cx.spawn(async move |this, cx| {
            // Batches under way, oldest first; one even when there is nothing
            // to search, so that the results of the query before go.
            let mut running = VecDeque::new();
            let mut started = false;
            loop {
                while running.len() < width && (!jobs.is_empty() || !started) {
                    started = true;
                    let batch: Vec<TextSource> = jobs.drain(..jobs.len().min(BATCH)).collect();
                    let (m, f) = (matcher.clone(), fields.clone());
                    running.push_back(cx.background_executor().spawn(async move { search_batch(batch, &m, &f) }));
                }
                let Some(next) = running.pop_front() else { break };
                let found = next.await;
                let last = jobs.is_empty() && running.is_empty();
                let go_on = this.update(cx, |this, cx| this.add_results(found, last, cx)).unwrap_or(false);
                if last || !go_on {
                    break;
                }
            }
        }));
        cx.notify();
    }

    /// A batch of results; false once the search should stop.
    fn add_results(&mut self, (found, failed): (Vec<ItemResult>, usize), last: bool, cx: &mut Context<Self>) -> bool {
        if std::mem::take(&mut self.fresh) {
            self.results.clear();
            self.current = None;
            self.unreadable = 0;
            self.truncated = false;
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        self.unreadable += failed;
        let mut total: usize = self.results.iter().map(|r| r.hits.len()).sum();
        for mut r in found {
            if total + r.hits.len() > MAX_HITS {
                r.hits.truncate(MAX_HITS - total);
                self.truncated = true;
            }
            total += r.hits.len();
            if !r.hits.is_empty() {
                self.results.push(r);
            }
            if self.truncated {
                break;
            }
        }
        if let Some((id, k)) = &self.keep
            && let Some(i) = self.results.iter().position(|r| r.id == *id)
        {
            self.current = Some((i, (*k).min(self.results[i].hits.len() - 1)));
            self.keep = None;
        }
        self.rebuild_rows();
        self.searching = !last && !self.truncated;
        if !self.searching {
            self.task = None;
            self.keep = None;
            self.update_dirty(cx);
        }
        cx.notify();
        self.searching
    }

    /// An item's text changed: it is searched again on its own, after the
    /// search under way.
    fn item_changed(&mut self, id: ItemId, cx: &mut Context<Self>) {
        if self.searched.is_some() {
            self.dirty.insert(id);
            self.update_dirty(cx);
        }
    }

    /// Searches the items whose texts changed, one lot at a time, in the
    /// background (AR-21); what changes meanwhile waits for the next lot.
    fn update_dirty(&mut self, cx: &mut Context<Self>) {
        if self.searching || self.updating.is_some() || self.dirty.is_empty() {
            return;
        }
        let Some((query, fields)) = self.searched.clone() else { return };
        let Ok(matcher) = Matcher::new(&query) else { return };
        let jobs: Vec<(ItemId, Option<TextSource>)> = {
            let app: &App = cx;
            let m = self.project.read(app);
            let searched: HashSet<ItemId> = candidates(m.project(), &self.skip).into_iter().collect();
            let source = |id: &ItemId| searched.contains(id).then(|| TextSource::new(m, id, &fields, app)).flatten();
            self.dirty
                .drain()
                .map(|id| {
                    let s = source(&id);
                    (id, s)
                })
                .collect()
        };
        self.updating = Some(cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move {
                    let search = |s: TextSource| search::search_item(&matcher, &s.read().0.texts(), &fields);
                    jobs.into_iter().map(|(id, s)| (id, s.map(search).unwrap_or_default())).collect()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.updating = None;
                this.replace_results(found, cx);
                this.update_dirty(cx);
            });
        }));
    }

    /// Puts items' new matches in place of their old, in tree order. Past
    /// [`MAX_HITS`], only the items shown are.
    fn replace_results(&mut self, found: Vec<(ItemId, Vec<Hit>)>, cx: &mut Context<Self>) {
        let keep = self.current.and_then(|(i, k)| self.results.get(i).map(|r| (r.id.clone(), k)));
        let order: HashMap<ItemId, usize> = {
            let p = self.project.read(cx).project();
            candidates(p, &self.skip).into_iter().enumerate().map(|(i, id)| (id, i)).collect()
        };
        for (id, hits) in found {
            let shown = self.results.iter().any(|r| r.id == id);
            self.results.retain(|r| r.id != id);
            let Some(&at) = order.get(&id) else { continue };
            if hits.is_empty() || (self.truncated && !shown) {
                continue;
            }
            let i = self.results.partition_point(|r| order.get(&r.id).is_some_and(|&o| o < at));
            self.results.insert(i, ItemResult { id, hits });
        }
        self.current = keep.and_then(|(id, k)| {
            let i = self.results.iter().position(|r| r.id == id)?;
            Some((i, k.min(self.results[i].hits.len() - 1)))
        });
        self.rebuild_rows();
        cx.notify();
    }

    fn rebuild_rows(&mut self) {
        self.rows.clear();
        for (i, r) in self.results.iter().enumerate() {
            self.rows.push(Row::Item(i));
            self.rows.extend((0..r.hits.len()).map(|k| Row::Hit(i, k)));
        }
    }

    /// Opens a result (SR-4): an item row opens at its first match.
    fn open_result(&mut self, i: usize, k: usize, cx: &mut Context<Self>) {
        let (Some(r), Some((query, _))) = (self.results.get(i), &self.searched) else { return };
        let Some(hit) = r.hits.get(k) else { return };
        self.current = Some((i, k));
        cx.emit(SearchEvent::Open { item: r.id.clone(), hit: hit.clone(), query: query.clone() });
        cx.notify();
    }

    /// `Enter` and `Shift+Enter` in the query, or in the title bar's field
    /// (SH-5): the next or previous match in the results.
    pub fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let hits: Vec<(usize, usize)> =
            self.rows.iter().filter_map(|r| if let Row::Hit(i, k) = *r { Some((i, k)) } else { None }).collect();
        if hits.is_empty() {
            return;
        }
        let at = self.current.and_then(|c| hits.iter().position(|h| *h == c));
        let n = hits.len();
        let next = match (at, forward) {
            (None, true) => 0,
            (None, false) => n - 1,
            (Some(a), true) => (a + 1) % n,
            (Some(a), false) => (a + n - 1) % n,
        };
        let (i, k) = hits[next];
        if let Some(row) = self.rows.iter().position(|r| *r == Row::Hit(i, k)) {
            self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
        self.open_result(i, k, cx);
    }

    /// F3 past the last match of an item (SR-4): the next item with
    /// results, at its first match in the text, or going back, the item
    /// before at its last, round past the end. An item matched only in
    /// another field is visited at that match. It becomes the current
    /// result. `from` is the document the pane shows; when it is not a
    /// result (a folder opened in the Continuous view shows its children),
    /// the steps go on from the current result.
    pub fn next_item(&mut self, from: Option<&ItemId>, forward: bool, cx: &mut Context<Self>) -> Option<(ItemId, Hit)> {
        let n = self.results.len();
        if n == 0 {
            return None;
        }
        let at = from.and_then(|id| self.results.iter().position(|r| r.id == *id)).or(self.current.map(|(i, _)| i));
        let i = match (at, forward) {
            (Some(a), true) => (a + 1) % n,
            (Some(a), false) => (a + n - 1) % n,
            (None, true) => 0,
            (None, false) => n - 1,
        };
        let hits = &self.results[i].hits;
        let mut text = (0..hits.len()).filter(|&k| hits[k].field == Field::Text);
        let k = if forward { text.next().unwrap_or(0) } else { text.next_back().unwrap_or(hits.len() - 1) };
        self.current = Some((i, k));
        if let Some(row) = self.rows.iter().position(|r| *r == Row::Hit(i, k)) {
            self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
        cx.notify();
        Some((self.results[i].id.clone(), self.results[i].hits[k].clone()))
    }

    /// "Replace all" (SR-5): asks for the preview of replacing every result.
    /// Not while the results are incomplete: still coming, or cut short
    /// at [`MAX_HITS`], which would leave matches out unseen.
    fn replace(&mut self, cx: &mut Context<Self>) {
        if self.searching || self.truncated || self.results.is_empty() {
            return;
        }
        let Some((query, fields)) = self.searched.clone() else { return };
        let with = self.with.read(cx).value().to_string();
        let items = self.results.iter().map(|r| r.id.clone()).collect();
        cx.emit(SearchEvent::Replace { query, fields, items, with });
    }

    fn toggle_option(&mut self, f: fn(&mut Query), cx: &mut Context<Self>) {
        f(&mut self.opts);
        self.search(cx);
    }

    fn toggle_field(&mut self, f: Field, cx: &mut Context<Self>) {
        if self.fields.contains(&f) {
            self.fields.retain(|x| *x != f);
        } else {
            self.fields = Field::ALL.into_iter().filter(|x| *x == f || self.fields.contains(x)).collect();
        }
        self.search(cx);
    }

    fn toggle_root(&mut self, root: ItemId, cx: &mut Context<Self>) {
        if !self.skip.remove(&root) {
            self.skip.insert(root);
        }
        self.search(cx);
    }

    // ------------------------------------------------------------ rendering

    fn status(&self, cx: &App) -> Option<(String, bool)> {
        let lang = cx.lang();
        if let Some(e) = &self.error {
            return Some((e.clone(), true));
        }
        self.searched.as_ref()?;
        let hits: usize = self.results.iter().map(|r| r.hits.len()).sum();
        if hits == 0 && !self.searching {
            return Some((lang.t("find.none"), true));
        }
        let (n, items) = (i18n::format_int(hits), i18n::format_int(self.results.len()));
        let mut s = lang.t_args("search.summary", &[("n", &n), ("items", &items)]);
        if self.searching {
            s = format!("{s}　{}", lang.t("search.searching"));
        }
        if self.truncated {
            s = format!("{s}　{}", lang.t("search.truncated"));
        }
        if self.unreadable > 0 {
            s = format!("{s}　{}", lang.t_args("search.unreadable", &[("n", &i18n::format_int(self.unreadable))]));
        }
        Some((s, false))
    }

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let c = chrome(cx);
        let p = self.project.read(cx).project();
        let mark = HighlightStyle { background_color: Some(c.warning.opacity(0.35)), ..Default::default() };
        let mut out = Vec::with_capacity(range.len());
        for j in range {
            let Some(&row) = self.rows.get(j) else { break };
            let el = div()
                .id(SharedString::from(format!("search-row-{j}")))
                .h(px(ROW))
                .flex()
                .items_center()
                .gap_1()
                .cursor_pointer()
                .text_sm()
                .hover(|d| d.bg(c.hover));
            let el = match row {
                Row::Item(i) => {
                    let r = &self.results[i];
                    let title = p.item(&r.id).map(|it| display_title(it, lang)).unwrap_or_default();
                    el.px_2()
                        .justify_between()
                        .child(div().min_w_0().truncate().child(title))
                        .child(div().flex_none().text_xs().text_color(c.muted).child(i18n::format_int(r.hits.len())))
                        .on_click(cx.listener(move |this, _, _, cx| this.open_result(i, 0, cx)))
                }
                Row::Hit(i, k) => {
                    let hit = &self.results[i].hits[k];
                    let (text, hl) = trim_lead(&hit.excerpt, hit.highlight.clone(), LEAD);
                    el.pl(px(20.0))
                        .pr_2()
                        .when(self.current == Some((i, k)), |d| d.bg(c.selected))
                        .when(hit.field != Field::Text, |d| {
                            d.child(div().flex_none().text_xs().text_color(c.muted).child(lang.t(hit.field.key())))
                        })
                        .child(div().min_w_0().truncate().child(StyledText::new(text).with_highlights([(hl, mark)])))
                        .on_click(cx.listener(move |this, _, _, cx| this.open_result(i, k, cx)))
                }
            };
            out.push(el.into_any_element());
        }
        out
    }
}

/// Keeps at most `keep` characters before the highlight, after an
/// ellipsis, so that the match shows at the start of a narrow row.
fn trim_lead(excerpt: &str, hl: Range<usize>, keep: usize) -> (String, Range<usize>) {
    let lead = &excerpt[..hl.start];
    let n = lead.chars().count();
    if n <= keep {
        return (excerpt.to_string(), hl);
    }
    let cut = lead.char_indices().nth(n - keep).map_or(0, |(b, _)| b);
    let text = format!("…{}", &excerpt[cut..]);
    let shift = "…".len() as isize - cut as isize;
    let at = |x: usize| (x as isize + shift) as usize;
    (text, at(hl.start)..at(hl.end))
}

impl Render for SearchPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let toolbar = div()
            .h(px(34.0))
            .flex_none()
            .px_2()
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(c.border)
            .child(sidebar_tabs(SidebarTab::Search, |_, _, cx: &mut Context<Self>| cx.emit(SearchEvent::ShowTree), cx));
        let replacing = self.replacing;
        let o = &self.opts;
        let toggle =
            |id: &'static str, label: &'static str, tip: &str, on: bool, f: fn(&mut Query), cx: &mut Context<Self>| {
                Button::new(id)
                    .ghost()
                    .xsmall()
                    .label(label)
                    .selected(on)
                    .tooltip(lang.t(tip))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_option(f, cx)))
            };
        let options = div()
            .flex()
            .flex_wrap()
            .items_center()
            .child(toggle("search-case", "Aa", "find.match_case", o.match_case, |q| q.match_case = !q.match_case, cx))
            .child(toggle("search-width", "Ａa", "find.fold_width", o.fold_width, |q| q.fold_width = !q.fold_width, cx))
            .child(toggle("search-kana", "あア", "find.fold_kana", o.fold_kana, |q| q.fold_kana = !q.fold_kana, cx))
            .child(toggle("search-regex", ".*", "find.regex", o.regex, |q| q.regex = !q.regex, cx))
            .child(toggle(
                "search-ruby",
                "《》",
                "find.include_ruby",
                o.include_ruby,
                |q| q.include_ruby = !q.include_ruby,
                cx,
            ));
        let mut fields = div().flex().flex_wrap().items_center().gap_1();
        for f in Field::ALL {
            fields = fields.child(
                Button::new(SharedString::from(format!("search-field-{}", f.key())))
                    .ghost()
                    .xsmall()
                    .label(lang.t(f.key()))
                    .selected(self.fields.contains(&f))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_field(f, cx))),
            );
        }
        let mut roots = div().flex().flex_wrap().items_center().gap_1();
        {
            let p = self.project.read(cx).project();
            let list: Vec<(ItemId, String)> =
                p.roots().into_iter().filter_map(|r| Some((r.clone(), display_title(p.item(&r)?, lang)))).collect();
            for (k, (r, title)) in list.into_iter().enumerate() {
                let on = !self.skip.contains(&r);
                roots = roots.child(
                    Button::new(SharedString::from(format!("search-root-{k}")))
                        .ghost()
                        .xsmall()
                        .label(title)
                        .selected(on)
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_root(r.clone(), cx))),
                );
            }
        }
        let can_replace = !self.searching && !self.truncated && !self.results.is_empty();
        let form = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .border_b_1()
            .border_color(c.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new("search-toggle-replace")
                            .ghost()
                            .xsmall()
                            .icon(if replacing { IconName::ChevronDown } else { IconName::ChevronRight })
                            .tooltip(lang.t("find.show_replace"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.replacing = !this.replacing;
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1().min_w_0().child(Input::new(&self.query).xsmall())),
            )
            .when(replacing, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .pl(px(26.0))
                        .child(div().flex_1().min_w_0().child(Input::new(&self.with).xsmall()))
                        .child(
                            Button::new("search-replace-all")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Replace)
                                .tooltip(lang.t("search.replace_all"))
                                .disabled(!can_replace)
                                .on_click(cx.listener(|this, _, _, cx| this.replace(cx))),
                        ),
                )
            })
            .child(options)
            .child(fields)
            .child(roots)
            .when_some(self.status(cx), |d, (s, bad)| {
                d.child(div().text_xs().text_color(if bad { c.danger } else { c.muted }).child(s))
            });
        let list = uniform_list(
            "search-rows",
            self.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| this.render_rows(range, cx)),
        )
        .track_scroll(&self.scroll)
        .flex_1()
        .min_h_0()
        .py_1();
        div()
            .track_focus(&self.focus)
            // The fields report Enter and pass it on; taken here, so that it
            // is not typed as text over a selected query.
            .on_action(|_: &Enter, _, _| {})
            .size_full()
            .flex()
            .flex_col()
            .bg(c.sidebar)
            .child(toolbar)
            .child(form)
            .child(list)
    }
}

/// Where a match is in its item, for the pane to select (SR-4): a range of
/// the text, or None for a match in another field.
pub fn text_range(hit: &Hit) -> Option<Range<Pos>> {
    (hit.field == Field::Text).then(|| Pos::new(hit.para, hit.range.start)..Pos::new(hit.para, hit.range.end))
}

#[cfg(test)]
mod tests {
    use super::trim_lead;

    #[test]
    fn a_long_lead_is_cut_before_the_match() {
        let s = "一二三四五六七八九十猫";
        let hl = s.find('猫').unwrap()..s.len();
        let (t, h) = trim_lead(s, hl, 3);
        assert_eq!(t, "…八九十猫");
        assert_eq!(&t[h], "猫");
        let (t, h) = trim_lead("ab猫", 2..5, 3);
        assert_eq!((t.as_str(), h), ("ab猫", 2..5));
    }
}
