use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;

use gpui_kit::component::button::{ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::input::{Enter, Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, Icon, IconName, Selectable, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, HighlightStyle,
    InteractiveElement, IntoElement, ParentElement, Render, Role, ScrollStrategy, SharedString,
    StatefulInteractiveElement, Styled, StyledText, Subscription, Task, UniformListScrollHandle, Window, div,
    prelude::*, px, uniform_list,
};

use ruqoku_core::collections::{self, CollectionKind};
use ruqoku_core::doc::Pos;
use ruqoku_core::i18n;
use ruqoku_core::project::{ItemId, display_title};
use ruqoku_core::search::{
    BATCH, Field, Hit, ItemResult, Matcher, PARALLEL, Query, QueryOptions, TextSource, candidates, encode_breaks, search_batch,
};
use ruqoku_editor::Translate;

use crate::project::{ProjectEvent, ProjectModel};
use crate::scale::TypeScale;
use crate::theme::{Chrome, chrome};
use crate::web_view::rendered_page_text;
use crate::widgets::{self, IconButton};

/// Past this many matches the search stops, and says so.
pub const MAX_HITS: usize = 10_000;

const ROW: f32 = widgets::LIST_ROW;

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
    let menu = widgets::button(id)
        .debug_selector(move || id.into())
        .ghost()
        .small()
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SidebarTab {
    #[default]
    Tree,
    Collections,
    Search,
}

/// What of an item the fields look in ([`TextSource::new`]), with an open
/// document as it is now.
pub fn text_source(m: &ProjectModel, id: &ItemId, fields: &[Field], cx: &App) -> Option<TextSource> {
    TextSource::new(m.project(), id, fields, || m.open_doc(id).map(|d| d.read(cx).doc().clone()))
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
    Searched(String),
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
    rows: Vec<Row>,
    searched: Option<(Query, Vec<Field>)>,
    pending: Option<(Query, Vec<Field>)>,
    current: Option<(usize, usize)>,
    keep: Option<(ItemId, usize)>,
    revision: u64,
    dirty: HashSet<ItemId>,
    updating: Option<Task<()>>,
    searching: bool,
    unreadable: usize,
    truncated: bool,
    error: Option<&'static str>,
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
                ProjectEvent::TextChanged(id)
                | ProjectEvent::PageChanged(id)
                | ProjectEvent::PlainChanged(id, ..)
                | ProjectEvent::PlainSaved(id) => this.item_changed(id.clone(), cx),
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
            rows: Vec::new(),
            searched: None,
            pending: None,
            current: None,
            keep: None,
            revision: 0,
            dirty: HashSet::new(),
            updating: None,
            searching: false,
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

    pub(crate) fn regex(&self) -> bool {
        self.opts.regex
    }

    /// The query the results are of.
    pub fn searched(&self) -> Option<&Query> {
        self.searched.as_ref().map(|(q, _)| q)
    }

    fn requested(&self) -> Option<&Query> {
        self.pending.as_ref().map(|(q, _)| q).or_else(|| self.searched())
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

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.task = None;
        self.updating = None;
        self.dirty.clear();
        self.keep = None;
        self.searching = false;
        self.results.clear();
        self.rows.clear();
        self.searched = None;
        self.pending = None;
        self.current = None;
        self.unreadable = 0;
        self.truncated = false;
        self.emit_results_changed(cx);
        cx.notify();
    }

    fn emit_results_changed(&self, cx: &mut Context<Self>) {
        let items: Vec<ItemId> = self.results.iter().map(|r| r.id.clone()).collect();
        cx.emit(SearchEvent::ResultsChanged(items));
    }

    /// Saves the current search results as a manual collection.
    pub fn save_as_manual_collection(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let (query, _) = self.searched.as_ref()?;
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
        let (query, fields) = self.searched.clone()?;
        let result = {
            let p = self.project.read(cx).project();
            collections::rules_from_search(&query, &fields, &self.skip, p)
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
        cx.emit(SearchEvent::Searched(text.clone()));
        self.error = None;
        let query = Query { text, opts: self.opts };
        let matcher = match Matcher::new(&query) {
            Ok(m) => m,
            Err(e) => {
                if !query.text.is_empty() {
                    self.error = Some(e.key());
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
            candidates(m.project(), &self.skip).iter().filter_map(|id| text_source(m, id, &fields, app)).collect()
        };
        self.pending = Some((query, fields.clone()));
        self.revision = self.project.read(cx).project().revision();
        self.dirty.clear();
        self.updating = None;
        self.keep = None;
        if jobs.is_empty() {
            self.add_results((Vec::new(), 0), true, cx);
            return;
        }
        self.searching = true;
        let width = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, PARALLEL);
        self.task = Some(cx.spawn(async move |this, cx| {
            let mut running = VecDeque::new();
            loop {
                while running.len() < width && !jobs.is_empty() {
                    let batch: Vec<TextSource> = jobs.drain(..jobs.len().min(BATCH)).collect();
                    let (m, f) = (matcher.clone(), fields.clone());
                    running.push_back(cx.background_executor().spawn(async move {
                        search_batch(batch, &m, &f, rendered_page_text)
                    }));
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

    fn add_results(&mut self, (found, failed): (Vec<ItemResult>, usize), last: bool, cx: &mut Context<Self>) -> bool {
        if let Some(request) = self.pending.take() {
            self.searched = Some(request);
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
            self.emit_results_changed(cx);
            self.update_dirty(cx);
        }
        cx.notify();
        self.searching
    }

    fn item_changed(&mut self, id: ItemId, cx: &mut Context<Self>) {
        if self.requested().is_some() {
            self.dirty.insert(id);
            self.update_dirty(cx);
        }
    }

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
            let source = |id: &ItemId| searched.contains(id).then(|| text_source(m, id, &fields, app)).flatten();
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
                    let search = |s: TextSource| s.search(&matcher, &fields, rendered_page_text).0.hits;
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
        self.emit_results_changed(cx);
        cx.notify();
    }

    fn rebuild_rows(&mut self) {
        self.rows.clear();
        for (i, r) in self.results.iter().enumerate() {
            self.rows.push(Row::Item(i));
            self.rows.extend((0..r.hits.len()).map(|k| Row::Hit(i, k)));
        }
    }

    pub fn current_item(&self) -> Option<ItemId> {
        self.results.get(self.current.map_or(0, |(i, _)| i)).map(|r| r.id.clone())
    }

    fn open_result(&mut self, i: usize, k: usize, cx: &mut Context<Self>) {
        let (Some(r), Some((query, _))) = (self.results.get(i), &self.searched) else { return };
        let Some(hit) = r.hits.get(k) else { return };
        self.current = Some((i, k));
        remember(&self.project, &self.query, false, cx);
        cx.emit(SearchEvent::Open { item: r.id.clone(), hit: hit.clone(), query: query.clone() });
        cx.notify();
    }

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

    /// F3 past the last match of an item: the next item with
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

    fn replace(&mut self, cx: &mut Context<Self>) {
        if self.searching || self.truncated || self.results.is_empty() {
            return;
        }
        let Some((query, fields)) = self.searched.clone() else { return };
        let with = self.with.read(cx).value().to_string();
        remember(&self.project, &self.query, false, cx);
        remember(&self.project, &self.with, true, cx);
        let items = self.results.iter().map(|r| r.id.clone()).collect();
        cx.emit(SearchEvent::Replace { query, fields, items, with });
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
        self.search(cx);
    }

    fn status(&self, cx: &App) -> Option<(String, bool)> {
        let lang = cx.lang();
        if let Some(e) = self.error {
            return Some((lang.t(e), true));
        }
        self.requested()?;
        let hits: usize = self.results.iter().map(|r| r.hits.len()).sum();
        if hits == 0 && !self.searching {
            return Some((lang.t("find.none"), false));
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
        let mut out = Vec::with_capacity(range.len());
        for j in range {
            let Some(&row) = self.rows.get(j) else { break };
            let id = match row {
                Row::Item(i) => format!("search-item-{}", self.results[i].id),
                Row::Hit(i, k) => format!("search-hit-{}-{k}", self.results[i].id),
            };
            let el = div()
                .id(SharedString::from(id))
                .h(px(ROW))
                .w_full()
                .rounded_md()
                .flex()
                .items_center()
                .gap_1()
                .cursor_pointer()
                .ui_body()
                .hover(|d| d.bg(c.hover));
            let el = match row {
                Row::Item(i) => {
                    let r = &self.results[i];
                    let title = p.item(&r.id).map(|it| display_title(it, lang)).unwrap_or_default();
                    let hits = i18n::format_int(r.hits.len());
                    el.role(Role::ListBoxOption)
                        .aria_label(title.clone())
                        .aria_description(lang.t_args("search.hits", &[("n", &hits)]))
                        .px_2()
                        .gap_2()
                        .bg(c.bg)
                        .child(Icon::new(IconName::FileText).small().text_color(c.accent_text))
                        .child(widgets::strong(div().flex_1().min_w_0().truncate()).child(title))
                        .child(widgets::count_badge(r.hits.len(), &c))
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
                    el.role(Role::ListBoxOption)
                        .aria_label(name)
                        .aria_description(title)
                        .aria_selected(self.current == Some((i, k)))
                        .ui_small()
                        .pl(px(16.0))
                        .pr_2()
                        .when(self.current == Some((i, k)), |d| d.bg(c.selected))
                        .when_some(field, |d, field| {
                            d.child(div().flex_none().ui_small().text_color(c.muted).child(field))
                        })
                        .child(div().min_w_0().truncate().child(marked(text, hl, &c)))
                        .on_click(cx.listener(move |this, _, _, cx| this.open_result(i, k, cx)))
                }
            };
            let (Row::Item(i) | Row::Hit(i, _)) = row;
            let target = self.results[i].id.clone();
            let weak = cx.weak_entity();
            out.push(
                el.context_menu(move |menu, _, cx| {
                    let (weak, target) = (weak.clone(), target.clone());
                    menu.item(PopupMenuItem::new(cx.t("cmd.reveal_in_tree")).on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |_, cx| cx.emit(SearchEvent::Reveal(target.clone())));
                    }))
                })
                .into_any_element(),
            );
        }
        out
    }
}

pub(crate) fn excerpt(hit: &Hit) -> (String, Range<usize>) {
    let (text, hl) = trim_lead(&hit.excerpt, hit.highlight.clone(), LEAD);
    let indent = (text.len() - text.trim_start().len()).min(hl.start);
    single_row(&text[indent..], hl.start - indent..hl.end - indent)
}

/// Results and replace previews have fixed-height rows. Keep the byte
/// offsets in sync with the visible paragraph marks.
pub(crate) fn single_row(text: &str, mark: Range<usize>) -> (String, Range<usize>) {
    let mut row = text[..mark.start].rsplit('\n').next().unwrap_or_default().to_owned();
    let start = row.len();
    row.push_str(&text[mark.clone()].replace('\n', "↵"));
    let end = row.len();
    row.push_str(text[mark.end..].split('\n').next().unwrap_or_default());
    (row, start..end)
}

pub(crate) fn marked(text: String, hl: Range<usize>, c: &Chrome) -> StyledText {
    let mark = HighlightStyle {
        background_color: Some(crate::theme::over(c.panel_wash(), c.sidebar)),
        color: Some(c.panel_ink()),
        font_weight: Some(gpui_kit::FontWeight::BOLD),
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

impl Render for SearchPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let replacing = self.replacing;
        let o = &self.opts;
        let toggle = |id: &'static str,
                      label: &'static str,
                      tip: &str,
                      on: bool,
                      f: fn(&mut QueryOptions),
                      cx: &mut Context<Self>| {
            widgets::button(id)
                .ghost()
                .small()
                // One width for all, the widest's (あア), so they stand
                // at an even pitch.
                .px_0()
                .w(px(36.0))
                .label(label)
                .selected(on)
                .toggled(on)
                // Inked when on and a step back when off, as segments are.
                .text_color(if on { c.panel_ink() } else { c.muted })
                .accessibility_label(lang.t(tip))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_option(f, cx)))
                .tip(lang.t(tip))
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
        let chip = |id: String, title: String, on: bool, cx: &App| {
            let fill = if on { c.accent.opacity(if c.dark { 0.16 } else { 0.1 }) } else { c.fg.opacity(0.04) };
            let ink = if on { c.panel_ink() } else { c.muted };
            widgets::button(SharedString::from(id))
                .small()
                .custom(
                    ButtonCustomVariant::new(cx)
                        .color(fill)
                        .foreground(ink)
                        .hover(c.hover)
                        .hover_foreground(c.fg)
                        .active(c.selected),
                )
                .border_1()
                .border_color(if on { c.accent.opacity(0.35) } else { c.border })
                .px_2()
                .max_w_full()
                .ui_small()
                .label(title)
                .selected(on)
                .toggled(on)
        };
        let mut fields = div().flex().flex_wrap().items_center().gap_1p5();
        for f in Field::ALL {
            fields = fields.child(
                chip(format!("search-field-{}", f.key()), lang.t(f.key()), self.fields.contains(&f), cx)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_field(f, cx))),
            );
        }
        let mut roots = div().flex().flex_wrap().items_center().gap_1p5().pt_2().border_t_1().border_color(c.border);
        let p = self.project.read(cx).project();
        for (k, r) in p.roots().into_iter().enumerate() {
            let Some(item) = p.item(&r) else { continue };
            roots = roots.child(
                chip(format!("search-root-{k}"), display_title(item, lang), !self.skip.contains(&r), cx)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_root(r.clone(), cx))),
            );
        }
        let can_replace = !self.searching && !self.truncated && !self.results.is_empty();
        // Rows a field's focus ring and more apart, so the ring stands clear
        // of the row under it.
        let form = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .border_b_1()
            .border_color(c.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        crate::widgets::bar_icon("search-toggle-replace")
                            .toggled(replacing)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.replacing = !this.replacing;
                                cx.notify();
                            }))
                            .icon_tip(
                                if replacing { IconName::ChevronDown } else { IconName::ChevronRight },
                                lang.t("find.show_replace"),
                            ),
                    )
                    .child(
                        div().flex_1().min_w_0().child(history_input(
                            &self.project,
                            &self.query,
                            HistoryField::Query { regex: o.regex },
                            Input::new(&self.query)
                                .cleanable(true)
                                .prefix(Icon::new(IconName::Search).small().text_color(c.muted)),
                            cx,
                        )),
                    ),
            )
            .when(replacing, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .pl(px(26.0))
                        .child(div().flex_1().min_w_0().child(history_input(
                            &self.project,
                            &self.with,
                            HistoryField::Replacement,
                            Input::new(&self.with),
                            cx,
                        )))
                        .child(
                            crate::widgets::bar_icon("search-replace-all")
                                .disabled(!can_replace)
                                .on_click(cx.listener(|this, _, _, cx| this.replace(cx)))
                                .icon_tip(IconName::Replace, lang.t("search.replace_all")),
                        ),
                )
            })
            .child(options)
            .child(fields)
            .child(roots)
            .when_some(self.status(cx), |d, (s, bad)| {
                let tone = if bad { c.danger } else { c.muted };
                let can_save = self.searched.is_some() && self.error.is_none() && !self.searching;
                let has_results = !self.results.is_empty();
                let weak = cx.entity().downgrade();
                let save_manual = lang.t("search.save_manual");
                let save_rules = lang.t("search.save_rules");
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .child(
                            widgets::readout("search-status", s, bad).min_w_0().truncate().ui_small().text_color(tone),
                        )
                        .when(can_save, |row| {
                            let tip = lang.t("search.save_as_collection");
                            row.child(widgets::tip(
                                "search-save-collection",
                                widgets::button("search-save-collection")
                                    .ghost()
                                    .small()
                                    .icon(gpui_kit::assets::IconName::Bookmark)
                                    .accessibility_label(tip.clone())
                                    .dropdown_menu(move |menu, _, _| {
                                        let w1 = weak.clone();
                                        let w2 = weak.clone();
                                        menu.item(
                                            PopupMenuItem::new(save_manual.clone()).disabled(!has_results).on_click(
                                                move |_, _, cx| {
                                                    let _ = w1.update(cx, |this, cx| {
                                                        this.save_as_manual_collection(cx);
                                                    });
                                                },
                                            ),
                                        )
                                        .item(
                                            PopupMenuItem::new(save_rules.clone()).on_click(move |_, _, cx| {
                                                let _ = w2.update(cx, |this, cx| {
                                                    this.save_as_rule_collection(cx);
                                                });
                                            }),
                                        )
                                    }),
                                tip,
                            ))
                        }),
                )
            });
        let mut saved = div().id("search-rules").flex_1().min_h_0().overflow_y_scroll().p_2();
        if self.requested().is_none() {
            let rules: Vec<_> = self
                .project
                .read(cx)
                .project()
                .collections()
                .iter()
                .filter(|col| matches!(col.kind, CollectionKind::Rules { .. }))
                .collect();
            if !rules.is_empty() {
                saved = saved.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .p_2()
                        .child(Icon::new(gpui_kit::assets::IconName::Bookmark).small().text_color(c.accent_text))
                        .child(
                            widgets::strong(div().flex_1().min_w_0().truncate().ui_body())
                                .child(lang.t("search.saved")),
                        )
                        .child(widgets::count_badge(rules.len(), &c)),
                );
            }
            for col in rules {
                let id = col.id.clone();
                saved = saved.child(
                    div()
                        .id(SharedString::from(format!("search-rule-{id}")))
                        .debug_selector(|| format!("search-rule-{id}"))
                        .role(Role::Button)
                        .aria_label(col.name.clone())
                        .h(px(32.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|d| d.bg(c.hover))
                        .child(Icon::new(IconName::Search).small().text_color(c.muted))
                        .child(div().flex_1().min_w_0().ui_body().truncate().child(col.name.clone()))
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(SearchEvent::OpenCollection(id.clone())))),
                );
            }
        }
        let list = uniform_list(
            "search-rows",
            self.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| this.render_rows(range, cx)),
        )
        .track_scroll(&self.scroll)
        .size_full()
        .p_2();
        div()
            .track_focus(&self.focus)
            // The fields report Enter and pass it on; taken here, so that it
            // is not typed as text over a selected query.
            .on_action(|_: &Enter, _, _| {})
            .size_full()
            .flex()
            .flex_col()
            .bg(c.sidebar)
            .child(div().id("search-controls").flex_none().max_h(gpui_kit::relative(0.8)).overflow_y_scroll().child(form))
            .when(self.requested().is_none(), |d| d.child(saved))
            .when(self.requested().is_some(), |d| {
                d.child(
                    div()
                        .id("search-results")
                        .role(Role::ListBox)
                        .aria_label(lang.t("search.title"))
                        .flex_1()
                        .min_h_0()
                        .child(list),
                )
            })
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
