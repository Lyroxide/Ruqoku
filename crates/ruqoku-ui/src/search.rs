use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::input::{Enter, Input, InputEvent, InputState};
use gpui_kit::component::{
    Disableable, Icon, IconName, Selectable, Sizable, VirtualListScrollHandle, v_virtual_list,
};
use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, HighlightStyle,
    InteractiveElement, IntoElement, ParentElement, Pixels, Render, Role, ScrollStrategy, SharedString, Size,
    StatefulInteractiveElement, Styled, StyledText, Subscription, Task, Window, div, prelude::*, px, size,
};

use ruqoku_core::collections::{self, CollectionKind};
use ruqoku_core::doc::Pos;
use ruqoku_core::i18n;
use ruqoku_core::project::{ItemId, PageTextCache, Project, display_title};
use ruqoku_core::search::{
    BATCH, Field, Hit, ItemResult, Matcher, PARALLEL, Query, QueryOptions, TextSource, candidates, encode_breaks,
    search_batch_limited,
};
use ruqoku_editor::Translate;

use crate::popup::{ContextMenuExt, DropdownMenu, PopupMenuItem};
use crate::project::{ProjectEvent, ProjectModel};
use crate::scale::{self, TypeScale};
use crate::theme::{Chrome, chrome};
use crate::viewer_find::bar_field;
use crate::web_view::rendered_page_text;
use crate::widgets::{self, IconButton, Named};

/// Past this many matches the search stops, and says so.
pub const MAX_HITS: usize = 10_000;

/// The row of an item, that of a match in it, and the space between items.
const ROW: f32 = widgets::LIST_ROW;
const HIT: f32 = 27.0;
const GAP: f32 = 8.0;

const LEAD: usize = 8;

#[derive(Default)]
pub(crate) struct History {
    queries: Vec<String>,
    replacements: Vec<String>,
}

pub(crate) fn remember(project: &Entity<ProjectModel>, input: &Entity<InputState>, replace: bool, cx: &mut App) {
    let value = input.read(cx).value();
    if value.is_empty() {
        return;
    }
    project.update(cx, |model, _| {
        let history = &mut model.search_history;
        let list = if replace { &mut history.replacements } else { &mut history.queries };
        list.retain(|v| v != value.as_ref());
        list.insert(0, value.to_string());
        list.truncate(15);
    });
}

pub(crate) fn track_history<T: 'static>(
    project: &Entity<ProjectModel>,
    input: &Entity<InputState>,
    replace: bool,
    cx: &mut Context<T>,
) -> Subscription {
    let project = project.clone();
    cx.subscribe(input, move |_, input, event: &InputEvent, cx| {
        if matches!(event, InputEvent::PressEnter { .. }) {
            remember(&project, &input, replace, cx);
        }
    })
}

/// Bound automatic fills, not passages the writer explicitly pastes.
pub(crate) fn selection_query<'a>(lines: impl IntoIterator<Item = &'a str>) -> Option<String> {
    const LIMIT: usize = 1024;
    let mut text = String::new();
    let mut remaining = LIMIT;
    for (i, line) in lines.into_iter().enumerate() {
        if i > 0 {
            remaining = remaining.checked_sub(1)?;
            text.push('\n');
        }
        remaining = remaining.checked_sub(line.chars().take(remaining + 1).count())?;
        text.push_str(line);
    }
    (!text.is_empty()).then(|| encode_breaks(&text))
}

pub(crate) enum HistoryField {
    Query { regex: bool },
    Replacement,
}

pub(crate) fn history_input(
    project: &Entity<ProjectModel>,
    input: &Entity<InputState>,
    kind: HistoryField,
    field: Input,
    cx: &App,
) -> impl IntoElement + use<> {
    use gpui_kit::EntityInputHandler;
    let replace = matches!(kind, HistoryField::Replacement);
    let regex = matches!(kind, HistoryField::Query { regex: true });
    let id = if replace { "find.replace_history" } else { "find.history" };
    let tip = cx.t(id);
    let project = project.clone();
    let target = input.clone();
    let menu = widgets::mini_icon(id)
        .debug_selector(move || id.into())
        .with_size(px(16.0 / 0.75))
        .text_color(chrome(cx).muted)
        .icon(IconName::ChevronDown)
        .accessibility_label(tip.clone())
        .dropdown_menu(move |mut menu, _, cx| {
            let history = &project.read(cx).search_history;
            let list = if replace { &history.replacements } else { &history.queries };
            if list.is_empty() {
                return menu.item(PopupMenuItem::new(cx.t("find.no_history")).disabled(true));
            }
            for text in list {
                let input = target.clone();
                let value = text.clone();
                let label = if text.chars().count() > 48 {
                    format!("{}…", text.chars().take(47).collect::<String>())
                } else {
                    text.clone()
                };
                menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    input.update(cx, |s, cx| {
                        s.focus(window, cx);
                        s.select_all(window, cx);
                        s.replace_text_in_range(None, &value, window, cx);
                    });
                }));
            }
            menu
        });
    div().capture_action(paste_passage(input, regex)).child(field.small().suffix(widgets::tip(id, menu, tip)))
}

pub(crate) fn paste_passage(
    input: &Entity<InputState>,
    regex: bool,
) -> impl Fn(&gpui_kit::component::input::Paste, &mut Window, &mut App) + use<> {
    use gpui_kit::EntityInputHandler;
    let input = input.clone();
    move |_, window, cx| {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text())
            && (text.contains(['\n', '\r']) || (!regex && text.contains('\\')))
        {
            cx.stop_propagation();
            let value = if regex {
                text.replace("\r\n", "\n").replace(['\r', '\n'], "\\n")
            } else {
                encode_breaks(&text)
            };
            input.update(cx, |s, cx| s.replace_text_in_range(None, &value, window, cx));
        } else {
            cx.propagate();
        }
    }
}

pub use ruqoku_core::workspace::SidebarTab;

/// What of an item the fields look in ([`TextSource::new`]), with an open
/// document as it is now.
pub fn text_source(m: &ProjectModel, id: &ItemId, fields: &[Field], cx: &App) -> Option<TextSource> {
    TextSource::new(m.project(), id, fields, || m.open_doc(id).map(|d| d.read(cx).doc().clone()))
}

/// The texts a search of the project looks in, by which a pane that goes
/// through the results knows whether a match in its own text is one of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TextScope {
    /// Whether texts are looked in at all, beside titles, memos and the rest.
    texts: bool,
    /// The top-level folders left out.
    skip: HashSet<ItemId>,
}

impl TextScope {
    pub(crate) fn holds(&self, id: &ItemId, p: &Project) -> bool {
        self.texts && p.root_of(id).is_some_and(|root| !self.skip.contains(&root))
    }
}

#[derive(Clone, Debug)]
pub enum SearchEvent {
    Reveal(ItemId),
    Open {
        item: ItemId,
        hit: Hit,
        query: Query,
    },
    Replace {
        query: Query,
        fields: Vec<Field>,
        items: Vec<ItemId>,
        with: String,
    },
    /// The results are of this query now; one that can't be looked for has
    /// none.
    Searched(Query),
    /// The words are to be looked for in the text shown instead.
    LookInText(String),
    OpenCollection(String),
    ResultsChanged(Vec<ItemId>),
    SavedCollection {
        id: String,
        root_scope_omitted: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Item(usize),
    Hit(usize, usize),
}

/// Only the header row of each item needs an index. Its hits immediately
/// follow it, so a batch can append rows without revisiting earlier hits.
#[derive(Default)]
struct Rows {
    headers: Vec<usize>,
    len: usize,
    /// How tall each row is, with the space over it.
    heights: Rc<Vec<Size<Pixels>>>,
}

impl Rows {
    fn append(&mut self, hits: &mut Vec<Hit>) -> bool {
        let remaining = MAX_HITS - self.hits();
        let overflow = hits.len() > remaining;
        hits.truncate(remaining);
        if !hits.is_empty() {
            let tall = |height: f32| size(px(0.0), px(height));
            let item = tall(ROW + Self::gap_over(self.len));
            let heights = Rc::make_mut(&mut self.heights);
            heights.push(item);
            heights.extend(std::iter::repeat_n(tall(HIT), hits.len()));
            self.headers.push(self.len);
            self.len += 1 + hits.len();
        }
        overflow
    }

    /// The space over an item's row.
    fn gap_over(row: usize) -> f32 {
        if row == 0 { 0.0 } else { GAP }
    }

    fn hits(&self) -> usize {
        self.len - self.headers.len()
    }

    fn hits_before(&self, item: usize) -> usize {
        self.headers.get(item).copied().unwrap_or(self.len) - item
    }

    fn at(&self, row: usize) -> Option<Row> {
        if row >= self.len {
            return None;
        }
        let i = self.headers.partition_point(|&start| start <= row) - 1;
        let k = row - self.headers[i];
        Some(if k == 0 { Row::Item(i) } else { Row::Hit(i, k - 1) })
    }

    fn hit(&self, i: usize, k: usize) -> usize {
        self.headers[i] + 1 + k
    }
}

struct Request {
    query: Query,
    fields: Vec<Field>,
    skip: HashSet<ItemId>,
    matcher: Matcher,
    pages: Arc<PageTextCache>,
}

impl Request {
    fn run(&self, batch: Vec<TextSource>, limit: usize) -> (Vec<ItemResult>, usize) {
        search_batch_limited(batch, &self.matcher, &self.fields, &self.pages, limit)
    }
}

pub struct SearchPanel {
    project: Entity<ProjectModel>,
    focus: FocusHandle,
    query: Entity<InputState>,
    with: Entity<InputState>,
    replacing: bool,
    opts: QueryOptions,
    fields: Vec<Field>,
    skip: HashSet<ItemId>,
    results: Vec<ItemResult>,
    rows: Rows,
    searched: Option<Arc<Request>>,
    pending: Option<Arc<Request>>,
    current: Option<(usize, usize)>,
    /// The document that stayed in the pane when the current result, a memo,
    /// was shown.
    stayed: Option<ItemId>,
    keep: Option<(ItemId, usize)>,
    revision: u64,
    items: Vec<ItemId>,
    order: HashMap<ItemId, usize>,
    pages: Arc<PageTextCache>,
    dirty: HashSet<ItemId>,
    updating: Option<Task<()>>,
    searching: bool,
    unreadable: usize,
    truncated: bool,
    error: Option<&'static str>,
    task: Option<Task<()>>,
    scroll: VirtualListScrollHandle,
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
        let query = cx.new(|cx| InputState::new(window, cx));
        let with = cx.new(|cx| InputState::new(window, cx));
        let subs = vec![
            track_history(&project, &query, false, cx),
            track_history(&project, &with, true, cx),
            widgets::placeholder(&query, "search.placeholder", window, cx),
            widgets::placeholder(&with, "find.with", window, cx),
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
                ProjectEvent::PageChanged(id) => {
                    if let Some(source) = this.project.read(cx).project().pdf_source(id) {
                        this.pages.invalidate_pdf(&source);
                    }
                    this.item_changed(id.clone(), cx);
                }
                ProjectEvent::TextChanged(id) | ProjectEvent::PlainChanged(id, ..) | ProjectEvent::PlainSaved(id) => {
                    this.item_changed(id.clone(), cx)
                }
                _ => {}
            }),
            cx.observe(&project, |this: &mut Self, project, cx| {
                if project.read(cx).project().revision() != this.revision {
                    this.refresh(cx);
                    cx.notify();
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
            opts: QueryOptions::default(),
            fields: Field::ALL.to_vec(),
            skip: HashSet::from([trash]),
            results: Vec::new(),
            rows: Rows::default(),
            searched: None,
            pending: None,
            current: None,
            stayed: None,
            keep: None,
            revision: 0,
            items: Vec::new(),
            order: HashMap::new(),
            pages: Arc::new(PageTextCache::new(rendered_page_text)),
            dirty: HashSet::new(),
            updating: None,
            searching: false,
            unreadable: 0,
            truncated: false,
            error: None,
            task: None,
            scroll: VirtualListScrollHandle::new(),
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

    /// The query the results are of.
    pub fn searched(&self) -> Option<&Query> {
        self.searched.as_ref().map(|r| &r.query)
    }

    /// The texts the results are from. With nothing searched there are none.
    pub(crate) fn text_scope(&self) -> TextScope {
        let of = |r: &Arc<Request>| TextScope { texts: r.fields.contains(&Field::Text), skip: r.skip.clone() };
        self.searched.as_ref().map(of).unwrap_or_default()
    }

    /// How the words are looked for, as the switches in the panel stand.
    pub fn query_options(&self) -> QueryOptions {
        self.opts
    }

    /// Takes over how a bar looked for its words, for the next search.
    pub(crate) fn set_query_options(&mut self, opts: QueryOptions) {
        self.opts = opts;
    }

    fn requested(&self) -> Option<&Query> {
        self.pending.as_ref().or(self.searched.as_ref()).map(|r| &r.query)
    }

    /// `Mod+Shift+F`: the query field takes focus with its text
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
        if self.requested().is_some() {
            let keep = if self.pending.is_some() {
                self.keep.clone()
            } else {
                self.current.and_then(|(i, k)| self.results.get(i).map(|r| (r.id.clone(), k)))
            };
            self.search(cx);
            self.keep = keep;
        }
    }

    fn clear(&mut self, query: Query, cx: &mut Context<Self>) {
        self.task = None;
        self.updating = None;
        self.dirty.clear();
        self.keep = None;
        self.searching = false;
        self.results.clear();
        self.rows = Rows::default();
        self.items.clear();
        self.order.clear();
        self.searched = None;
        self.pending = None;
        self.current = None;
        self.unreadable = 0;
        self.truncated = false;
        cx.emit(SearchEvent::Searched(query));
        self.emit_results_changed(cx);
        cx.notify();
    }

    fn emit_results_changed(&self, cx: &mut Context<Self>) {
        let items: Vec<ItemId> = self.results.iter().map(|r| r.id.clone()).collect();
        cx.emit(SearchEvent::ResultsChanged(items));
    }

    /// Saves the current search results as a manual collection.
    pub fn save_as_manual_collection(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let query = self.searched()?;
        let items: Vec<ItemId> = self.results.iter().map(|r| r.id.clone()).collect();
        let name = collection_name_from_query(&query.text, cx.lang().t("collection.search_results"));
        let id = self
            .project
            .update(cx, |p, cx| p.create_collection(&name, None, CollectionKind::Manual { items }, cx))
            .ok()?;
        cx.emit(SearchEvent::SavedCollection { id: id.clone(), root_scope_omitted: false });
        Some(id)
    }

    /// Saves the current search query and scope as a rule-based collection.
    pub fn save_as_rule_collection(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let Request { query, fields, .. } = self.searched.as_deref()?;
        let result = {
            let p = self.project.read(cx).project();
            collections::rules_from_search(query, fields, &self.skip, p)
        };
        let name = collection_name_from_query(&query.text, cx.lang().t("collection.search_results"));
        let id = self
            .project
            .update(cx, |p, cx| {
                p.create_collection(
                    &name,
                    None,
                    CollectionKind::Rules { match_mode: result.match_mode, rules: result.rules },
                    cx,
                )
            })
            .ok()?;
        cx.emit(SearchEvent::SavedCollection { id: id.clone(), root_scope_omitted: result.root_scope_omitted });
        Some(id)
    }

    /// The field reports a change also when its text stays the same (on
    /// Enter, or as a composition ends), which must not start the search
    /// again and lose the result last opened.
    fn query_changed(&mut self, cx: &mut Context<Self>) {
        let text = self.query.read(cx).value();
        if self.requested().is_none_or(|q| q.text != text.as_ref()) {
            self.search(cx);
        }
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let text = self.query.read(cx).value().to_string();
        self.error = None;
        let query = Query { text, opts: self.opts };
        let matcher = match Matcher::new(&query) {
            Ok(m) => m,
            Err(e) => {
                if !query.text.is_empty() {
                    self.error = Some(e.key());
                }
                return self.clear(query, cx);
            }
        };
        if self.fields.is_empty() {
            return self.clear(query, cx);
        }
        let p = self.project.read(cx).project();
        if self.items.is_empty() || self.revision != p.revision() {
            self.items = candidates(p, &self.skip);
            self.order = self.items.iter().enumerate().map(|(i, id)| (id.clone(), i)).collect();
            self.revision = p.revision();
        }
        self.task = None;
        let request = Arc::new(Request {
            query,
            fields: self.fields.clone(),
            skip: self.skip.clone(),
            matcher,
            pages: self.pages.clone(),
        });
        self.pending = Some(request.clone());
        self.dirty.clear();
        self.updating = None;
        self.keep = None;
        let count = self.items.len();
        if count == 0 {
            self.add_results((Vec::new(), 0), true, cx);
            return;
        }
        self.searching = true;
        let width = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, PARALLEL);
        self.task = Some(cx.spawn(async move |this, cx| {
            let mut running = VecDeque::new();
            let (mut start, mut remaining) = (0, MAX_HITS + 1);
            loop {
                while running.len() < width && start < count {
                    let end = (start + BATCH).min(count);
                    let Ok(batch) = this.read_with(cx, |this, cx| {
                        let model = this.project.read(cx);
                        this.items[start..end]
                            .iter()
                            .filter_map(|id| text_source(model, id, &request.fields, cx))
                            .collect()
                    }) else {
                        return;
                    };
                    start = end;
                    let request = request.clone();
                    running.push_back(cx.background_executor().spawn(async move { request.run(batch, remaining) }));
                }
                let Some(next) = running.pop_front() else { break };
                let found = next.await;
                remaining = remaining.saturating_sub(found.0.iter().map(|r| r.hits.len()).sum());
                let last = start == count && running.is_empty();
                let go_on = this.update(cx, |this, cx| this.add_results(found, last, cx)).unwrap_or(false);
                if last || !go_on {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn add_results(&mut self, (found, failed): (Vec<ItemResult>, usize), last: bool, cx: &mut Context<Self>) -> bool {
        let changed = self.pending.is_some() || !found.is_empty() || failed > 0;
        if let Some(request) = self.pending.take() {
            cx.emit(SearchEvent::Searched(request.query.clone()));
            self.searched = Some(request);
            self.results.clear();
            self.rows = Rows::default();
            self.current = None;
            self.unreadable = 0;
            self.truncated = false;
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        self.unreadable += failed;
        let first = self.results.len();
        for mut r in found {
            self.truncated = self.rows.append(&mut r.hits);
            if !r.hits.is_empty() {
                self.results.push(r);
            }
            if self.truncated {
                break;
            }
        }
        if let Some((id, k)) = &self.keep
            && let Some((i, item)) = self.results.iter().enumerate().skip(first).find(|(_, r)| r.id == *id)
        {
            self.current = Some((i, (*k).min(item.hits.len() - 1)));
            self.keep = None;
        }
        let go_on = !last && !self.truncated;
        self.searching = go_on;
        if !go_on {
            self.task = None;
            self.keep = None;
            self.emit_results_changed(cx);
            self.update_dirty(cx);
        }
        if changed || !go_on {
            cx.notify();
        }
        // A dirty item may already have started a new search.
        go_on
    }

    fn item_changed(&mut self, id: ItemId, cx: &mut Context<Self>) {
        if self.order.contains_key(&id) {
            self.dirty.insert(id);
            self.update_dirty(cx);
        }
    }

    fn update_dirty(&mut self, cx: &mut Context<Self>) {
        if self.searching || self.updating.is_some() || self.dirty.is_empty() {
            return;
        }
        let Some(request) = &self.searched else { return };
        let mut dirty = std::mem::take(&mut self.dirty);
        if self.truncated
            && let Some(last) = self.results.last()
        {
            let cutoff = self.order[&last.id];
            dirty.retain(|id| self.order[id] <= cutoff);
        }
        if dirty.is_empty() {
            return;
        }
        if dirty.len() > BATCH {
            return self.refresh(cx);
        }
        let request = request.clone();
        let model = self.project.read(cx);
        let mut changed: Vec<_> = dirty.iter().collect();
        changed.sort_unstable_by_key(|id| self.order[*id]);
        let first = self.order[changed[0]];
        let prefix = self.results.partition_point(|r| self.order[&r.id] < first);
        let limit = MAX_HITS + 1 - self.rows.hits_before(prefix);
        let jobs = changed.into_iter().filter_map(|id| text_source(model, id, &request.fields, cx)).collect();
        self.updating = Some(cx.spawn(async move |this, cx| {
            let (found, _) = cx.background_spawn(async move { request.run(jobs, limit) }).await;
            let _ = this.update(cx, |this, cx| {
                this.updating = None;
                this.replace_results(&dirty, found, cx);
                this.update_dirty(cx);
            });
        }));
    }

    fn replace_results(&mut self, dirty: &HashSet<ItemId>, found: Vec<ItemResult>, cx: &mut Context<Self>) {
        // An edit can bring unseen hits into a truncated list, or remove
        // the only overflow hit. Otherwise only the changed items matter.
        if self.truncated {
            let old: usize = self.results.iter().filter(|r| dirty.contains(&r.id)).map(|r| r.hits.len()).sum();
            let new: usize = found.iter().map(|r| r.hits.len()).sum();
            if new < old || (new == old && self.results.last().is_some_and(|r| dirty.contains(&r.id))) {
                return self.refresh(cx);
            }
        }
        let keep = self.current.and_then(|(i, k)| self.results.get(i).map(|r| (r.id.clone(), k)));
        self.results.retain(|r| !dirty.contains(&r.id));
        for item in found {
            let at = self.order[&item.id];
            let i = self.results.partition_point(|r| self.order[&r.id] < at);
            self.results.insert(i, item);
        }
        self.rows = Rows::default();
        self.results.retain_mut(|r| {
            self.truncated |= self.rows.append(&mut r.hits);
            !r.hits.is_empty()
        });
        self.current = keep.and_then(|(id, k)| {
            let i = self.results.iter().position(|r| r.id == id)?;
            Some((i, k.min(self.results[i].hits.len() - 1)))
        });
        self.emit_results_changed(cx);
        cx.notify();
    }

    pub fn current_item(&self) -> Option<ItemId> {
        self.results.get(self.current.map_or(0, |(i, _)| i)).map(|r| r.id.clone())
    }

    fn open_result(&mut self, i: usize, k: usize, cx: &mut Context<Self>) {
        let (Some(r), Some(request)) = (self.results.get(i), &self.searched) else { return };
        let Some(hit) = r.hits.get(k) else { return };
        self.current = Some((i, k));
        self.stayed = None;
        remember(&self.project, &self.query, false, cx);
        cx.emit(SearchEvent::Open { item: r.id.clone(), hit: hit.clone(), query: request.query.clone() });
        cx.notify();
    }

    pub fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let n = self.results.len();
        if n == 0 {
            return;
        }
        let (i, k) = match (self.current, forward) {
            (Some((i, k)), true) if k + 1 < self.results[i].hits.len() => (i, k + 1),
            (Some((i, k)), false) if k > 0 => (i, k - 1),
            (current, true) => (current.map_or(0, |(i, _)| (i + 1) % n), 0),
            (current, false) => {
                let prev = (current.map_or(0, |(i, _)| i) + n - 1) % n;
                (prev, self.results[prev].hits.len() - 1)
            }
        };
        self.scroll.scroll_to_item(self.rows.hit(i, k), ScrollStrategy::Nearest);
        self.open_result(i, k, cx);
    }

    /// F3 past the last match of an item: the next item with
    /// results, at its first match in the text, or going back, the item
    /// before at its last, round past the end. An item matched only in
    /// another field is visited at that match. It becomes the current
    /// result. `from` is the document the pane shows; when it is not a
    /// result (a folder opened in the Continuous view shows its children),
    /// or stayed there while a memo was shown, the steps go on from the
    /// current result. Before any result was gone to, one of that document
    /// comes first if it isn't in the text, where the pane has looked.
    pub fn next_item(&mut self, from: Option<&ItemId>, forward: bool, cx: &mut Context<Self>) -> Option<(ItemId, Hit)> {
        let n = self.results.len();
        if n == 0 {
            return None;
        }
        let current = self.current.map(|(i, _)| i);
        let stayed = self.stayed.take();
        let from = from.filter(|id| current.is_none() || stayed.as_ref() != Some(*id));
        let at = from.and_then(|id| self.results.iter().position(|r| r.id == *id)).or(current);
        let in_text = |i: usize| self.results[i].hits.iter().any(|h| h.field == Field::Text);
        let i = match (at, forward) {
            (Some(a), _) if current.is_none() && !in_text(a) => a,
            (Some(a), true) => (a + 1) % n,
            (Some(a), false) => (a + n - 1) % n,
            (None, true) => 0,
            (None, false) => n - 1,
        };
        let hits = &self.results[i].hits;
        let mut text = (0..hits.len()).filter(|&k| hits[k].field == Field::Text);
        let k = if forward { text.next().unwrap_or(0) } else { text.next_back().unwrap_or(hits.len() - 1) };
        self.current = Some((i, k));
        self.scroll.scroll_to_item(self.rows.hit(i, k), ScrollStrategy::Nearest);
        cx.notify();
        Some((self.results[i].id.clone(), self.results[i].hits[k].clone()))
    }

    /// A memo was shown without opening its page: `shown` is still in the pane.
    pub(crate) fn stay_at(&mut self, shown: Option<ItemId>) {
        self.stayed = shown;
    }

    fn replace(&mut self, cx: &mut Context<Self>) {
        if self.searching || self.truncated || self.results.is_empty() {
            return;
        }
        let Some(request) = &self.searched else { return };
        let with = self.with.read(cx).value().to_string();
        remember(&self.project, &self.query, false, cx);
        remember(&self.project, &self.with, true, cx);
        let items = self.results.iter().map(|r| r.id.clone()).collect();
        cx.emit(SearchEvent::Replace { query: request.query.clone(), fields: request.fields.clone(), items, with });
    }

    fn toggle_option(&mut self, f: fn(&mut QueryOptions), cx: &mut Context<Self>) {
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
        self.items.clear();
        self.search(cx);
    }

    fn status(&self, cx: &App) -> Option<(String, bool)> {
        let lang = cx.lang();
        if let Some(e) = self.error {
            return Some((lang.t(e), true));
        }
        self.requested()?;
        let hits = self.rows.hits();
        if hits == 0 && !self.searching {
            return Some((lang.t("find.none"), false));
        }
        let n = i18n::format_int(hits);
        let items = lang.t_args("tree.n_items", &[("n", &i18n::format_int(self.results.len()))]);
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
        let mut out = Vec::with_capacity(range.len());
        for j in range {
            let Some(row) = self.rows.at(j) else { break };
            let id = match row {
                Row::Item(i) => format!("search-item-{}", self.results[i].id),
                Row::Hit(i, k) => format!("search-hit-{}-{k}", self.results[i].id),
            };
            let selector = id.clone();
            let el = div()
                .id(SharedString::from(id))
                .debug_selector(move || selector)
                .w_full()
                .rounded(px(widgets::CONTROL_RADIUS))
                .flex()
                .items_center()
                .cursor_pointer();
            let gap = if matches!(row, Row::Item(_)) { Rows::gap_over(j) } else { 0.0 };
            let el = match row {
                Row::Item(i) => {
                    let r = &self.results[i];
                    let item = p.item(&r.id);
                    let title = item.map(|it| display_title(it, lang)).unwrap_or_default();
                    let icon = match item {
                        Some(it) => Icon::new(widgets::item_icon(p, it, false)),
                        None => Icon::from(AssetIcon::FileText),
                    };
                    let hits = lang.t_args("search.hits", &[("n", &i18n::format_int(r.hits.len()))]);
                    el.role(Role::ListBoxOption)
                        .aria_label(title.clone())
                        .aria_description(hits.clone())
                        .h(px(ROW))
                        .px_1()
                        .gap_1p5()
                        .ui_list()
                        .hover(|d| d.bg(c.hover))
                        .child(icon.with_size(px(16.0)).text_color(c.muted))
                        .child(div().flex_1().min_w_0().truncate().child(title))
                        .child(div().flex_none().ui_small().text_color(c.muted).child(hits))
                        .on_click(cx.listener(move |this, _, _, cx| this.open_result(i, 0, cx)))
                }
                Row::Hit(i, k) => {
                    let r = &self.results[i];
                    let hit = &r.hits[k];
                    let (text, hl) = excerpt(hit);
                    let field = (hit.field != Field::Text).then(|| lang.t(hit.field.key()));
                    let name = match &field {
                        Some(field) => format!("{field} {text}"),
                        None => text.to_string(),
                    };
                    let title = p.item(&r.id).map(|it| display_title(it, lang)).unwrap_or_default();
                    let current = self.current == Some((i, k));
                    let on = if current { c.chosen() } else { c.clone() };
                    el.role(Role::ListBoxOption)
                        .aria_label(name)
                        .aria_description(title)
                        .aria_selected(current)
                        .h(px(HIT))
                        .pl(px(25.0))
                        .pr_1p5()
                        .gap_1p5()
                        .ui_small()
                        .text_color(on.muted)
                        .map(|d| if current { d.bg(c.selected) } else { d.hover(|d| d.bg(c.hover)) })
                        .children(field.map(|field| div().flex_none().text_color(on.fg).child(field)))
                        .child(div().min_w_0().truncate().child(marked(text, hl, &c)))
                        .on_click(cx.listener(move |this, _, _, cx| this.open_result(i, k, cx)))
                }
            };
            let (Row::Item(i) | Row::Hit(i, _)) = row;
            let target = self.results[i].id.clone();
            let weak = cx.weak_entity();
            let el = el.context_menu(move |menu, _, cx| {
                let (weak, target) = (weak.clone(), target.clone());
                menu.item(PopupMenuItem::new(cx.t("cmd.reveal_in_tree")).on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |_, cx| cx.emit(SearchEvent::Reveal(target.clone())));
                }))
            });
            out.push(div().w_full().pt(px(gap)).child(el).into_any_element());
        }
        out
    }
}

pub(crate) fn excerpt(hit: &Hit) -> (String, Range<usize>) {
    let (mut text, hl) = trim_lead(&hit.excerpt, hit.highlight.clone(), LEAD);
    let indent = (text.len() - text.trim_start().len()).min(hl.start);
    text.drain(..indent);
    single_row(text, hl.start - indent..hl.end - indent)
}

/// Results and replace previews have fixed-height rows. Keep the byte
/// offsets in sync with the visible paragraph marks.
pub(crate) fn single_row(text: String, mark: Range<usize>) -> (String, Range<usize>) {
    if !text.contains('\n') {
        return (text, mark);
    }
    let mut row = text[..mark.start].rsplit('\n').next().unwrap_or_default().to_owned();
    let start = row.len();
    row.push_str(&text[mark.clone()].replace('\n', "↵"));
    let end = row.len();
    row.push_str(text[mark.end..].split('\n').next().unwrap_or_default());
    (row, start..end)
}

pub(crate) fn marked(text: String, hl: Range<usize>, c: &Chrome) -> StyledText {
    let mark = HighlightStyle {
        background_color: Some(c.found_other.fill),
        color: Some(c.found_other.ink),
        ..Default::default()
    };
    StyledText::new(text).with_highlights([(hl, mark)])
}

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

/// A way to compare, on or off, in a row of such.
fn option(id: &'static str, label: &'static str, tip: String, on: bool, c: &Chrome) -> Button {
    // One width for all, the widest's (あア), so they stand at an even pitch.
    widgets::button(id)
        .ghost()
        .h(px(26.0))
        .w(px(36.0))
        .px_0()
        .named(label)
        .selected(on)
        .toggled(on)
        // Inked when on and a step back when off, as segments are.
        .text_color(if on { widgets::chosen_ink(c) } else { widgets::off_ink(c) })
        .accessibility_label(tip)
}

/// One of the places the search looks in: filled while it does, an outline
/// while it doesn't.
fn chip(
    id: String,
    title: String,
    on: bool,
    cx: &App,
    press: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let c = chrome(cx);
    // On e-paper black is for the one thing chosen of several, and here any
    // number are.
    let (fill, hover, ink) = match (on, c.eink) {
        (true, false) => (c.selected, c.selected_hover, c.selected_ink),
        (true, true) => (c.hover, c.hover, c.fg),
        (false, _) => (c.selected.opacity(0.0), c.hover, c.muted),
    };
    let edge = match (on, c.eink) {
        (true, true) => Some(c.fg),
        (true, false) => None,
        (false, _) => Some(c.border),
    };
    let look = ButtonCustomVariant::new(cx)
        .color(fill)
        .foreground(ink)
        .hover(hover)
        .hover_foreground(if on { ink } else { c.fg })
        .active(if on { fill } else { c.hover });
    let selector = id.clone();
    let button = widgets::button(SharedString::from(id))
        .debug_selector(move || selector)
        .custom(look)
        .h(px(if edge.is_some() { 23.0 } else { 25.0 }))
        .px_2()
        .max_w_full()
        .accessibility_label(title.clone())
        .child(div().min_w_0().truncate().ui_small().child(title))
        .selected(on)
        .toggled(on)
        .on_click(press);
    // A button takes its edge away under the pointer, so it has none itself.
    div()
        .max_w_full()
        .rounded(px(widgets::CONTROL_RADIUS))
        .when_some(edge, |d, edge| d.border_1().border_color(edge))
        .child(button)
}

fn chips() -> Div {
    div().flex().flex_wrap().items_center().gap(px(5.0))
}

impl SearchPanel {
    fn options(&self, cx: &mut Context<Self>) -> Div {
        type Flip = fn(&mut QueryOptions);
        let (lang, c, o) = (cx.lang(), chrome(cx), self.opts);
        let all: [(&'static str, &'static str, &str, bool, Flip); 5] = [
            ("search-case", "Aa", "find.match_case", o.match_case, |q| q.match_case = !q.match_case),
            ("search-width", "Ａa", "find.fold_width", o.fold_width, |q| q.fold_width = !q.fold_width),
            ("search-kana", "あア", "find.fold_kana", o.fold_kana, |q| q.fold_kana = !q.fold_kana),
            ("search-regex", ".*", "find.regex", o.regex, |q| q.regex = !q.regex),
            ("search-ruby", "《》", "find.include_ruby", o.include_ruby, |q| q.include_ruby = !q.include_ruby),
        ];
        div().flex().flex_wrap().items_center().gap(px(2.0)).children(all.map(|(id, label, tip, on, flip)| {
            option(id, label, lang.t(tip), on, &c)
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_option(flip, cx)))
                .tip(lang.t(tip))
        }))
    }

    /// The query, and under it what to put in its place.
    fn boxes(&self, cx: &mut Context<Self>) -> Div {
        let (lang, c, replacing) = (cx.lang(), chrome(cx), self.replacing);
        let can_replace = !self.searching && !self.truncated && !self.results.is_empty();
        let query = history_input(
            &self.project,
            &self.query,
            HistoryField::Query { regex: self.opts.regex },
            bar_field(&self.query, AssetIcon::Search, &c).cleanable(true),
            cx,
        );
        let with = replacing.then(|| {
            history_input(
                &self.project,
                &self.with,
                HistoryField::Replacement,
                bar_field(&self.with, AssetIcon::Replace, &c),
                cx,
            )
        });
        let twist = if replacing { IconName::ChevronDown } else { IconName::ChevronRight };
        div()
            .flex()
            .items_start()
            .gap(px(2.0))
            .child(
                // Level with the first field.
                div().flex_none().h(scale::CONTROL).flex().items_center().child(
                    widgets::mini_icon("search-toggle-replace")
                        .text_color(c.muted)
                        .toggled(replacing)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.replacing = !this.replacing;
                            cx.notify();
                        }))
                        .icon_tip(twist, lang.t("find.show_replace")),
                ),
            )
            .child(
                div().flex_1().min_w_0().flex().flex_col().gap(px(6.0)).child(query).children(with).when(
                    replacing,
                    |d| {
                        d.child(
                            widgets::button("search-replace-all")
                                .outline()
                                .w_full()
                                .named(lang.t("search.replace_all"))
                                .disabled(!can_replace)
                                .on_click(cx.listener(|this, _, _, cx| this.replace(cx))),
                        )
                    },
                ),
            )
    }

    /// How much was found, and what can be done with it.
    fn summary(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (text, bad) = self.status(cx)?;
        let (lang, c) = (cx.lang(), chrome(cx));
        let can_save = self.searched.is_some() && self.error.is_none() && !self.searching;
        let has_results = !self.results.is_empty();
        let save = can_save.then(|| {
            let weak = cx.entity().downgrade();
            let tip = lang.t("search.save_as_collection");
            let (as_items, as_rules) = (lang.t("search.save_manual"), lang.t("search.save_rules"));
            let button = widgets::mini_icon("search-save-collection")
                .text_color(c.muted)
                .icon(AssetIcon::BookmarkPlus)
                .accessibility_label(tip.clone())
                .dropdown_menu(move |menu, _, _| {
                    menu.item(PopupMenuItem::new(as_items.clone()).disabled(!has_results).on_click(widgets::act(
                        &weak,
                        |this: &mut Self, _, cx| {
                            this.save_as_manual_collection(cx);
                        },
                    )))
                    .item(PopupMenuItem::new(as_rules.clone()).on_click(widgets::act(
                        &weak,
                        |this: &mut Self, _, cx| {
                            this.save_as_rule_collection(cx);
                        },
                    )))
                });
            widgets::tip("search-save-collection", button, tip)
        });
        let ink = if bad { c.danger } else { c.fg };
        Some(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_1()
                .pt_1p5()
                .child(widgets::readout("search-status", text, bad).min_w_0().truncate().ui_list().text_color(ink))
                .children(save),
        )
    }

    /// Before anything is asked: the searches kept as collections.
    fn kept_searches(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let c = chrome(cx);
        let p = self.project.read(cx).project();
        let rules = p.collections().iter().filter(|col| matches!(col.kind, CollectionKind::Rules { .. }));
        let mut out: Vec<AnyElement> = rules
            .map(|col| {
                let id = col.id.clone();
                let ink = match col.color.as_deref().and_then(crate::theme::parse_hex) {
                    // Thin strokes need a lighter shade on dark surfaces.
                    Some(color) if c.dark => c.label(widgets::blend_hsla(color, c.fg, 0.3)),
                    Some(color) => c.label(color),
                    None => c.muted,
                };
                div()
                    .id(SharedString::from(format!("search-rule-{id}")))
                    .debug_selector(|| format!("search-rule-{id}"))
                    .role(Role::Button)
                    .aria_label(col.name.clone())
                    .tab_index(0)
                    .h(px(ROW))
                    .px(px(10.0))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .ui_list()
                    .rounded(px(widgets::CONTROL_RADIUS))
                    .cursor_pointer()
                    .hover(|d| d.bg(c.hover))
                    .focus_visible(|d| d.bg(c.hover))
                    .child(Icon::from(AssetIcon::ListFilter).with_size(scale::ICON).text_color(ink))
                    .child(div().flex_1().min_w_0().truncate().child(col.name.clone()))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(SearchEvent::OpenCollection(id.clone()))))
                    .into_any_element()
            })
            .collect();
        if !out.is_empty() {
            let heading = widgets::section_label(cx.t("search.saved"), &c).pt_1p5().pb_1().px_2();
            out.insert(0, heading.into_any_element());
        }
        out
    }
}

impl Render for SearchPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let asked = self.requested().is_some();
        let weak = cx.entity().downgrade();
        let scope = widgets::search_scope("search-scope", true, cx, move |project, _, cx| {
            if !project {
                let _ = weak.update(cx, |this, cx| {
                    let words = this.query.read(cx).value().to_string();
                    cx.emit(SearchEvent::LookInText(words));
                });
            }
        });
        let fields = Field::ALL.map(|f| {
            let press = cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| this.toggle_field(f, cx));
            chip(format!("search-field-{}", f.key()), lang.t(f.key()), self.fields.contains(&f), cx, press)
        });
        let p = self.project.read(cx).project();
        let roots: Vec<Div> = p
            .roots()
            .into_iter()
            .enumerate()
            .filter_map(|(k, root)| {
                let name = display_title(p.item(&root)?, lang);
                let on = !self.skip.contains(&root);
                let press = cx
                    .listener(move |this: &mut Self, _: &ClickEvent, _, cx| this.toggle_root(root.clone(), cx));
                Some(chip(format!("search-root-{k}"), name, on, cx, press))
            })
            .collect();
        let form = div()
            .flex()
            .flex_col()
            .gap_2()
            .px_2()
            .pt(px(10.0))
            .pb_2()
            .child(scope)
            .child(self.boxes(cx))
            .child(self.options(cx))
            .child(chips().children(fields))
            .child(chips().children(roots))
            .children(self.summary(cx));
        let below = if asked {
            let list = v_virtual_list(cx.entity(), "search-rows", self.rows.heights.clone(), |this, range, _, cx| {
                this.render_rows(range, cx)
            })
            .track_scroll(&self.scroll)
            .size_full()
            .px_2()
            .pb_6();
            div()
                .id("search-results")
                .role(Role::ListBox)
                .aria_label(lang.t("search.title"))
                .flex_1()
                .min_h_0()
                .child(list)
        } else {
            let kept = self.kept_searches(cx);
            div().id("search-rules").flex_1().min_h_0().overflow_y_scroll().px_2().pb_6().children(kept)
        };
        div()
            .track_focus(&self.focus)
            // The fields report Enter and pass it on; taken here, so that it
            // is not typed as text over a selected query.
            .on_action(|_: &Enter, _, _| {})
            .size_full()
            .flex()
            .flex_col()
            .bg(c.sidebar)
            .text_color(c.fg)
            .child(
                div()
                    .id("search-controls")
                    .flex_none()
                    .max_h(gpui_kit::relative(0.8))
                    .overflow_y_scroll()
                    .child(form),
            )
            .child(below)
    }
}

fn collection_name_from_query(query: &str, fallback: String) -> String {
    let trimmed = query.trim();
    if trimmed.is_empty() { fallback } else { trimmed.to_string() }
}

/// Where a match is in its item, for the pane to select: a range of
/// the text, or None for a match in another field.
pub fn text_range(hit: &Hit) -> Option<Range<Pos>> {
    (hit.field == Field::Text).then(|| hit.positions())
}

#[cfg(test)]
mod tests {
    use ruqoku_core::search::{Field, Hit};

    use super::{GAP, HIT, ROW, Row, Rows, trim_lead};

    #[test]
    fn every_row_of_the_results_has_its_height() {
        let hit = Hit { field: Field::Text, para: 0, range: 0..3, excerpt: "猫".into(), highlight: 0..3, ruby: false };
        let mut rows = Rows::default();
        for n in [2, 0, 1] {
            assert!(!rows.append(&mut vec![hit.clone(); n]));
        }
        let tall: Vec<f32> = rows.heights.iter().map(|size| size.height.as_f32()).collect();
        assert_eq!(tall, [ROW, HIT, HIT, ROW + GAP, HIT]);
        assert_eq!(rows.len, tall.len());
        assert_eq!((rows.at(3), rows.at(4)), (Some(Row::Item(1)), Some(Row::Hit(1, 0))));
    }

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
