use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{self as text_input, Escape, Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, Bounds, ClickEvent, Context, DragMoveEvent, Empty, Entity, EntityId, EventEmitter,
    FocusHandle, Focusable, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseUpEvent, ParentElement,
    Pixels, Point, Render, Role, ScrollHandle, ScrollStrategy, SharedString, StatefulInteractiveElement, Styled,
    Subscription, UniformListScrollHandle, WeakEntity, Window, anchored, canvas, deferred, div, point, prelude::*, px,
    uniform_list,
};

use ruqoku_core::collections::{self, CollectionKind, CollectionRef, Subject};
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::outline::{
    ColumnSpec, OutlineColumn, OutlineConfig, OutlineProjection, OutlineRow, OutlineSort, OutlineTotals, RowMetrics,
    SortDirection, build_flat_projection, build_projection, filtered_rows,
};
use ruqoku_core::project::{
    CustomFieldKind, CustomFieldType, CustomValue, DropAt, ItemId, ItemKind, Manifest, MetaChange, Place, Project,
    StoreError, TextKind, display_title,
};
use ruqoku_core::search::BoardFilter;
use ruqoku_core::targets::{DocumentTarget, TargetStatus};
use ruqoku_core::timestamp::{self, Day, Timestamp};
use ruqoku_editor::keymap::context::OUTLINE;
use ruqoku_editor::{EditorConfig, Translate};

use crate::actions::*;
use crate::notices::{NoticeAction, Notices};
use crate::project::{ProjectEvent, ProjectModel};
use crate::scale::TypeScale;
use crate::theme::{Chrome, chrome, parse_hex};
use crate::tree::DraggedItems;
use crate::widgets::{self, act};

// Each of these ends in a hairline, and is odd so the space inside it is
// even: the middle then falls on a whole pixel, where icons and text snap
// level (widgets::BAND). A row of one line is a list row and its hairline,
// as tall as the header over it.
const ROW_HEIGHT_COMPACT: f32 = widgets::LIST_ROW + 1.0;
const ROW_HEIGHT_SYNOPSIS: f32 = 49.0;
const HEADER_HEIGHT: f32 = 29.0;
const FOOTER_HEIGHT: f32 = 29.0;
// The title's line and the synopsis's under it: whole pixels, and even
// together, so centred in a row they start on a whole pixel.
const TITLE_LINE: f32 = 20.0;
const SYNOPSIS_LINE: f32 = 16.0;
// The title column's start, as far in as the pane header's tools above it,
// so the table and its header share one left edge.
const TITLE_INSET: f32 = 12.0;
const MAX_KEYWORD_CHIPS: usize = 3;
const SYNOPSIS_MAX_CHARS: usize = 160;

#[derive(Clone, Debug, PartialEq)]
pub enum OutlineEvent {
    SelectionChanged,
    OpenItem(ItemId),
    OpenInOther(ItemId),
    ConfigChanged(OutlineConfig),
}

enum CellEdit {
    Field {
        targets: Vec<ItemId>,
        anchor: ItemId,
        input: Entity<InputState>,
        initial: String,
        kind: EditKind,
        _sub: Subscription,
    },
    Synopsis {
        anchor: ItemId,
        input: Entity<TextareaState>,
        show_synopses: bool,
        _sub: Subscription,
    },
}

impl CellEdit {
    fn anchor(&self) -> &ItemId {
        match self {
            Self::Field { anchor, .. } | Self::Synopsis { anchor, .. } => anchor,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TargetPart {
    Goal,
    UpperLimit,
}

impl TargetPart {
    fn value(self, target: DocumentTarget) -> Option<usize> {
        match self {
            Self::Goal => Some(target.chars()),
            Self::UpperLimit => target.max_chars(),
        }
    }
}

#[derive(Clone)]
enum EditKind {
    Title,
    Target(TargetPart),
    Keywords,
    CustomText(String),
    CustomNumber(String),
    /// A custom date field, with the month its calendar shows.
    CustomDate {
        field: String,
        month: (i32, widgets::Month),
    },
}

impl EditKind {
    /// The custom field edited, and the type of its values.
    fn custom(&self) -> Option<(&str, CustomFieldType)> {
        match self {
            EditKind::CustomText(f) => Some((f, CustomFieldType::Text)),
            EditKind::CustomNumber(f) => Some((f, CustomFieldType::Number)),
            EditKind::CustomDate { field, .. } => Some((field, CustomFieldType::Date)),
            EditKind::Title | EditKind::Target(_) | EditKind::Keywords => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum OutlineDrop {
    OnRow(ItemId, DropAt),
    ListEnd,
}

#[derive(Clone)]
struct DragOutlineColumn {
    view: EntityId,
    column: OutlineColumn,
    label: SharedString,
}

impl Render for DragOutlineColumn {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        div()
            .px_2()
            .py_1()
            .rounded(px(6.0))
            .bg(c.bg)
            .border_1()
            .border_color(c.border)
            .ui_small()
            .text_color(c.fg)
            .shadow_md()
            .child(self.label.clone())
    }
}

#[derive(Clone)]
struct ResizeOutlineColumn {
    view: EntityId,
    column: OutlineColumn,
    start_width: f32,
}

struct RowRenderCtx<'a> {
    visible: &'a [ColumnSpec],
    show_synopsis: bool,
    row_h: f32,
    dragging: bool,
    can_reorder: bool,
    multi: Option<&'a [ItemId]>,
    manifest: &'a Manifest,
    weak: &'a WeakEntity<OutlineView>,
    c: &'a Chrome,
    lang: Lang,
}

struct RowSnapshot {
    title_text: String,
    title_empty: bool,
    kind: ItemKind,
    label_id: Option<String>,
    status_id: Option<String>,
    keyword_ids: Vec<String>,
    target: Option<DocumentTarget>,
    include_in_export: bool,
    created: Option<Timestamp>,
    custom: HashMap<String, CustomValue>,
    drag_label: String,
}

impl Render for ResizeOutlineColumn {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

pub(crate) fn column_title(col: &OutlineColumn, manifest: &Manifest, lang: Lang) -> String {
    match col {
        OutlineColumn::Label if !manifest.label_title.trim().is_empty() => manifest.label_title.clone(),
        OutlineColumn::Status if !manifest.status_title.trim().is_empty() => manifest.status_title.clone(),
        OutlineColumn::Custom(id) => manifest.custom_field(id).map(|f| f.name.clone()).unwrap_or_default(),
        _ => lang.t(col.label_key()),
    }
}

fn col_key(col: &OutlineColumn) -> String {
    match col {
        OutlineColumn::Title => "title".into(),
        OutlineColumn::Label => "label".into(),
        OutlineColumn::Status => "status".into(),
        OutlineColumn::Keywords => "keywords".into(),
        OutlineColumn::Chars => "chars".into(),
        OutlineColumn::TotalChars => "total_chars".into(),
        OutlineColumn::Target => "target".into(),
        OutlineColumn::UpperLimit => "upper_limit".into(),
        OutlineColumn::Progress => "progress".into(),
        OutlineColumn::IncludeInExport => "include_in_export".into(),
        OutlineColumn::Created => "created".into(),
        OutlineColumn::Modified => "modified".into(),
        OutlineColumn::Custom(id) => format!("custom-{id}"),
    }
}

fn single_line_synopsis(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_space = true;
    let mut count = 0;
    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !prev_space && count < SYNOPSIS_MAX_CHARS {
                out.push(' ');
                count += 1;
                prev_space = true;
            }
        } else {
            if count >= SYNOPSIS_MAX_CHARS {
                out.push('…');
                break;
            }
            out.push(ch);
            count += 1;
            prev_space = false;
        }
    }
    out.trim_end().to_string()
}

/// The room left after the last column when the pane is wide enough.
const END_GUTTER: f32 = 12.0;

/// The widest the title column grows to fill the pane: room for a
/// synopsis line of a sentence or two, and no more, so the values stay
/// near the rows they're on.
const TITLE_MEASURE: f32 = 720.0;

struct FilteredOutline {
    query: BoardFilter,
    // Don't recount or sort the subject on every keystroke.
    expanded: Vec<OutlineRow>,
    hits: HashSet<ItemId>,
}

pub struct OutlineView {
    project: Entity<ProjectModel>,
    notices: Entity<Notices>,
    focus: FocusHandle,
    subject: Subject,
    config: OutlineConfig,
    collapsed: HashSet<ItemId>,
    filter: Option<FilteredOutline>,
    sort: Option<OutlineSort>,
    projection: OutlineProjection,
    projection_rev: Option<u64>,
    projection_dirty: bool,
    last_collection_members: Vec<ItemId>,
    selection: Vec<ItemId>,
    cursor: Option<ItemId>,
    anchor: Option<ItemId>,
    editing: Option<CellEdit>,
    synopses: HashMap<ItemId, String>,
    loading_synopses: HashSet<ItemId>,
    modified: HashMap<ItemId, Option<Timestamp>>,
    loading_modified: HashSet<ItemId>,
    drop: Option<OutlineDrop>,
    resize_start_x: Option<f32>,
    scroll: UniformListScrollHandle,
    h_scroll: ScrollHandle,
    /// The view's drawn width, for the title column to fill what the
    /// others leave.
    width: Rc<Cell<f32>>,
    pending_scroll: Option<f32>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<OutlineEvent> for OutlineView {}

impl Focusable for OutlineView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl OutlineView {
    pub fn new(
        project: Entity<ProjectModel>,
        notices: Entity<Notices>,
        subject: Subject,
        config: OutlineConfig,
        initial_selection: Option<ItemId>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subs = vec![
            cx.observe(&project, |this: &mut Self, _, cx| {
                this.projection_dirty = true;
                this.rebuild_projection(cx);
                cx.notify();
            }),
            cx.subscribe(&project, |this: &mut Self, _, ev: &ProjectEvent, cx| {
                this.on_project_event(ev, cx);
            }),
            cx.observe_global::<EditorConfig>(|this: &mut Self, cx| {
                this.projection_dirty = true;
                cx.notify();
            }),
        ];
        let initial_config = config.sanitized_for(&project.read(cx).project().manifest().custom_fields);
        let mut view = OutlineView {
            project,
            notices,
            focus: cx.focus_handle(),
            subject,
            config: initial_config,
            collapsed: HashSet::new(),
            filter: None,
            sort: None,
            projection: OutlineProjection::default(),
            projection_rev: None,
            projection_dirty: true,
            last_collection_members: Vec::new(),
            selection: Vec::new(),
            cursor: None,
            anchor: None,
            editing: None,
            synopses: HashMap::new(),
            loading_synopses: HashSet::new(),
            modified: HashMap::new(),
            loading_modified: HashSet::new(),
            drop: None,
            resize_start_x: None,
            scroll: UniformListScrollHandle::new(),
            h_scroll: ScrollHandle::new(),
            width: Rc::new(Cell::new(0.0)),
            pending_scroll: None,
            _subs: subs,
        };
        view.rebuild_projection(cx);
        if let Some(id) = initial_selection
            && view.projection.rows.iter().any(|r| r.id == id)
        {
            view.selection = vec![id.clone()];
            view.cursor = Some(id.clone());
            view.anchor = Some(id);
        }
        view
    }

    pub fn subject(&self) -> &Subject {
        &self.subject
    }

    pub fn set_subject(&mut self, subject: Subject, cx: &mut Context<Self>) {
        if self.subject != subject {
            self.subject = subject;
            self.filter = None;
            self.last_collection_members.clear();
            self.projection_dirty = true;
            self.rebuild_projection(cx);
            cx.notify();
        }
    }

    fn manual_collection_id(&self, cx: &App) -> Option<String> {
        let Subject::Collection(CollectionRef::User(id)) = &self.subject else {
            return None;
        };
        let col = self.project.read(cx).project().collection(id)?;
        matches!(col.kind, CollectionKind::Manual { .. }).then(|| id.clone())
    }

    fn can_reorder_rows(&self, cx: &App) -> bool {
        if self.sort.is_some() || self.filter.is_some() {
            return false;
        }
        match &self.subject {
            Subject::Items(_) => true,
            Subject::Collection(_) => self.manual_collection_id(cx).is_some(),
        }
    }

    fn sanitized_config(&self, cfg: &OutlineConfig, cx: &App) -> OutlineConfig {
        cfg.sanitized_for(&self.project.read(cx).project().manifest().custom_fields)
    }

    /// The visible columns as drawn: the title column takes the width the
    /// others leave, so synopses aren't cut short beside empty space.
    fn laid_out_columns(&self, manifest: &Manifest) -> Vec<ColumnSpec> {
        let mut cols = self.config.visible_columns_for(&manifest.custom_fields);
        // The table keeps a gutter at its end as wide as the start's, so the
        // last figures don't run to the pane's edge.
        let mut spare = (self.width.get() - END_GUTTER - cols.iter().map(|s| s.width).sum::<f32>()).floor();
        if spare <= 0.0 {
            return cols;
        }
        // The title takes the spare width, but only up to a line's measure:
        // wider, the values drift away from the rows they're on. The other
        // columns share what's left, so no empty column trails the table.
        if let Some(title) = cols.iter_mut().find(|s| s.column == OutlineColumn::Title) {
            let grown = (title.width + spare).min(title.width.max(TITLE_MEASURE));
            spare -= grown - title.width;
            title.width = grown;
        }
        let others = cols.iter().filter(|s| s.column != OutlineColumn::Title).count();
        if others > 0 {
            let share = (spare / others as f32).floor();
            for s in cols.iter_mut().filter(|s| s.column != OutlineColumn::Title) {
                s.width += share;
            }
        }
        cols
    }

    pub fn config(&self) -> &OutlineConfig {
        &self.config
    }

    pub fn set_config(&mut self, config: OutlineConfig, cx: &mut Context<Self>) {
        let clean = self.sanitized_config(&config, cx);
        if self.config != clean {
            self.config = clean;
            cx.notify();
        }
    }

    fn mutate_config(&mut self, f: impl FnOnce(&mut OutlineConfig), cx: &mut Context<Self>) {
        let mut next = self.sanitized_config(&self.config, cx);
        f(&mut next);
        next = self.sanitized_config(&next, cx);
        if next != self.config {
            self.config = next.clone();
            cx.emit(OutlineEvent::ConfigChanged(next));
            cx.notify();
        }
    }

    pub fn toggle_column(&mut self, col: OutlineColumn, cx: &mut Context<Self>) {
        self.mutate_config(|c| c.toggle_column(col), cx);
    }

    pub fn set_column_width(&mut self, col: OutlineColumn, width: f32, cx: &mut Context<Self>) {
        self.mutate_config(|c| c.set_width(col, width), cx);
    }

    pub fn move_column(&mut self, from: OutlineColumn, to: OutlineColumn, cx: &mut Context<Self>) {
        self.mutate_config(|c| c.move_column(from, to), cx);
    }

    pub fn set_show_synopsis(&mut self, show: bool, cx: &mut Context<Self>) {
        self.mutate_config(|c| c.set_show_synopsis(show), cx);
        self.load_all_synopses(cx);
    }

    /// Whether the rows make room for a synopsis line: only once one is
    /// written, so a project with none keeps rows of one line rather than
    /// a blank line under every title.
    fn shows_synopses(&self) -> bool {
        // Starting the first synopsis (or emptying the last) must not
        // change every row's height underneath the active editor.
        if let Some(CellEdit::Synopsis { show_synopses, .. }) = self.editing {
            return show_synopses;
        }
        self.config.show_synopsis && self.synopses.values().any(|s| !s.trim().is_empty())
    }

    fn row_height(&self) -> f32 {
        if self.shows_synopses() { ROW_HEIGHT_SYNOPSIS } else { ROW_HEIGHT_COMPACT }
    }

    /// Every row's synopsis, not only those in view, as whether any is
    /// written sets every row's height.
    fn load_all_synopses(&mut self, cx: &mut Context<Self>) {
        let all = self.projection.all_items.clone();
        self.load_synopses_for(&all, cx);
    }

    pub fn reset_columns(&mut self, cx: &mut Context<Self>) {
        self.mutate_config(|c| c.reset(), cx);
    }

    pub fn rows(&self) -> &[OutlineRow] {
        &self.projection.rows
    }

    pub(crate) fn filter_counts(&self) -> Option<(usize, usize)> {
        self.filter.as_ref().map(|f| (f.hits.len(), f.expanded.len()))
    }

    pub(crate) fn set_filter(&mut self, filter: Option<BoardFilter>, cx: &mut Context<Self>) {
        self.drop = None;
        match (&mut self.filter, filter) {
            (None, None) => return,
            (Some(active), Some(query)) => {
                active.query = query;
                self.apply_filter(cx);
            }
            (_, next) => {
                self.filter = next.map(|query| FilteredOutline { query, expanded: Vec::new(), hits: HashSet::new() });
                self.projection_dirty = true;
                self.rebuild_projection(cx);
            }
        }
        cx.notify();
    }

    pub fn totals(&self) -> OutlineTotals {
        self.projection.totals.clone()
    }

    pub fn sort(&self) -> Option<OutlineSort> {
        self.sort.clone()
    }

    pub fn cycle_sort(&mut self, col: OutlineColumn, cx: &mut Context<Self>) {
        self.sort = OutlineSort::cycle(self.sort.take(), col);
        self.drop = None;
        self.projection_dirty = true;
        self.rebuild_projection(cx);
        cx.notify();
    }

    pub fn clear_sort(&mut self, cx: &mut Context<Self>) {
        if self.sort.take().is_some() {
            self.projection_dirty = true;
            self.rebuild_projection(cx);
            cx.notify();
        }
    }

    pub fn selection(&self) -> Vec<ItemId> {
        let selected: HashSet<&ItemId> = self.selection.iter().collect();
        self.projection.rows.iter().filter(|r| selected.contains(&r.id)).map(|r| r.id.clone()).collect()
    }

    pub fn is_expanded(&self, id: &ItemId) -> bool {
        self.filter.is_some() || !self.collapsed.contains(id)
    }

    pub fn toggle_expanded(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        if self.filter.is_some() {
            return;
        }
        let collapsing = !self.collapsed.contains(id);
        if collapsing {
            self.collapsed.insert(id.clone());
        } else {
            self.collapsed.remove(id);
        }
        self.projection_dirty = true;
        self.rebuild_projection(cx);
        if collapsing && self.selection.is_empty() && self.projection.rows.iter().any(|r| r.id == *id) {
            self.select_only(id, cx);
        }
        cx.notify();
    }

    pub fn expand_all(&mut self, cx: &mut Context<Self>) {
        if self.filter.is_none() && !self.collapsed.is_empty() {
            self.collapsed.clear();
            self.projection_dirty = true;
            self.rebuild_projection(cx);
            cx.notify();
        }
    }

    pub fn collapse_all(&mut self, cx: &mut Context<Self>) {
        if self.filter.is_some() {
            return;
        }
        let before = self.collapsed.len();
        for id in &self.projection.containers {
            self.collapsed.insert(id.clone());
        }
        if self.collapsed.len() != before {
            self.projection_dirty = true;
            self.rebuild_projection(cx);
            cx.notify();
        }
    }

    pub fn scroll_y(&self) -> f32 {
        self.scroll.0.borrow().base_handle.offset().y.as_f32()
    }

    pub fn restore_scroll(&mut self, y: f32, cx: &mut Context<Self>) {
        self.pending_scroll = Some(y);
        self.scroll.0.borrow().base_handle.set_offset(point(px(0.0), px(y)));
        cx.notify();
    }

    fn field_editor(&self) -> Option<(&EditKind, &Entity<InputState>)> {
        let CellEdit::Field { kind, input, .. } = self.editing.as_ref()? else { return None };
        Some((kind, input))
    }

    pub fn title_input(&self) -> Option<&Entity<InputState>> {
        let (EditKind::Title, input) = self.field_editor()? else { return None };
        Some(input)
    }

    pub fn target_input(&self) -> Option<&Entity<InputState>> {
        let (EditKind::Target(_), input) = self.field_editor()? else { return None };
        Some(input)
    }

    pub fn keywords_input(&self) -> Option<&Entity<InputState>> {
        let (EditKind::Keywords, input) = self.field_editor()? else { return None };
        Some(input)
    }

    pub fn custom_input(&self) -> Option<(&str, &Entity<InputState>)> {
        let (kind, input) = self.field_editor()?;
        Some((kind.custom()?.0, input))
    }

    pub fn custom_date_month(&self) -> Option<(i32, widgets::Month)> {
        match &self.editing {
            Some(CellEdit::Field { kind: EditKind::CustomDate { month, .. }, .. }) => Some(*month),
            _ => None,
        }
    }

    fn rebuild_projection(&mut self, cx: &mut Context<Self>) {
        let rev = self.project.read(cx).project().revision();
        // Live synopsis saves can change a collection or the Modified sort.
        // Keep the row in place until close, unless the tree itself changed.
        if matches!(self.editing, Some(CellEdit::Synopsis { .. })) && self.projection_rev == Some(rev) {
            return;
        }
        let resolved_collection = match &self.subject {
            Subject::Collection(col) => {
                let col = col.clone();
                let items = self.project.update(cx, |m, cx| m.collection_members(&col, cx));
                if !self.projection_dirty && self.projection_rev == Some(rev) && self.last_collection_members == items {
                    return;
                }
                Some(items)
            }
            Subject::Items(_) => {
                if !self.projection_dirty && self.projection_rev == Some(rev) {
                    return;
                }
                None
            }
        };
        {
            let m = self.project.read(cx).project().manifest();
            if let Some(s) = &self.sort
                && let OutlineColumn::Custom(id) = &s.column
                && m.custom_field(id).is_none()
            {
                self.sort = None;
            }
            let editing_deleted_custom = self.custom_input().is_some_and(|(f, _)| m.custom_field(f).is_none());
            if editing_deleted_custom {
                self.editing = None;
            }
        }

        let projection = match resolved_collection {
            Some(items) => {
                let (counts, missing_docs) = self.project.update(cx, |m, cx| {
                    let mut counts = HashMap::new();
                    let mut missing = Vec::new();
                    let mut seen = HashSet::new();
                    for id in &items {
                        if m.project().in_trash(id) || !seen.insert(id.clone()) {
                            continue;
                        }
                        if m.project().is_document(id) {
                            match m.counts(id, cx) {
                                Some(c) => {
                                    counts.insert(id.clone(), c.no_whitespace);
                                }
                                None => missing.push(id.clone()),
                            }
                        }
                    }
                    (counts, missing)
                });
                if !missing_docs.is_empty() {
                    self.project.update(cx, |m, cx| m.ensure_counted(&missing_docs, cx));
                }
                let metrics: HashMap<ItemId, RowMetrics> = items
                    .iter()
                    .map(|id| {
                        (
                            id.clone(),
                            RowMetrics {
                                chars: counts.get(id).copied().unwrap_or(0),
                                modified: self.modified.get(id).copied().flatten(),
                            },
                        )
                    })
                    .collect();
                let projection = {
                    let p = self.project.read(cx).project();
                    build_flat_projection(p, &items, &metrics, self.sort.as_ref())
                };
                self.last_collection_members = items;
                projection
            }
            None => {
                let Subject::Items(subject_items) = &self.subject else { unreachable!() };
                let (counts, missing_docs) = self.project.update(cx, |m, cx| {
                    let mut counts = HashMap::new();
                    let mut missing = Vec::new();
                    let mut stack = subject_items.clone();
                    let mut seen = HashSet::new();
                    let trash = m.project().manifest().trash.clone();
                    while let Some(id) = stack.pop() {
                        if id == trash || m.project().in_trash(&id) || !seen.insert(id.clone()) {
                            continue;
                        }
                        if m.project().is_document(&id) {
                            match m.counts(&id, cx) {
                                Some(c) => {
                                    counts.insert(id.clone(), c.no_whitespace);
                                }
                                None => missing.push(id.clone()),
                            }
                        }
                        for child in m.project().children(&id) {
                            if *child != trash {
                                stack.push(child.clone());
                            }
                        }
                    }
                    (counts, missing)
                });
                if !missing_docs.is_empty() {
                    self.project.update(cx, |m, cx| m.ensure_counted(&missing_docs, cx));
                }
                let p = self.project.read(cx).project();
                let metrics = |id: &ItemId| RowMetrics {
                    chars: counts.get(id).copied().unwrap_or(0),
                    modified: self.modified.get(id).copied().flatten(),
                };
                let expanded = HashSet::new();
                let collapsed = if self.filter.is_some() { &expanded } else { &self.collapsed };
                build_projection(p, subject_items, collapsed, self.sort.clone(), &metrics)
            }
        };

        self.projection = projection;
        self.projection_rev = Some(rev);
        self.projection_dirty = false;

        let all_set: HashSet<&ItemId> = self.projection.all_items.iter().collect();
        self.collapsed.retain(|id| all_set.contains(id));
        self.synopses.retain(|id, _| all_set.contains(id));
        self.loading_synopses.retain(|id| all_set.contains(id));
        self.modified.retain(|id, _| all_set.contains(id));
        self.loading_modified.retain(|id| all_set.contains(id));
        self.load_all_synopses(cx);
        if let Some(filter) = &mut self.filter {
            filter.expanded = std::mem::take(&mut self.projection.rows);
        }
        self.apply_filter(cx);

        if self.sort.as_ref().is_some_and(|s| s.column == OutlineColumn::Modified) {
            let all = self.projection.all_items.clone();
            self.load_modified_for(&all, cx);
        }
    }

    fn apply_filter(&mut self, cx: &mut Context<Self>) {
        if let Some(filter) = &mut self.filter {
            let project = self.project.read(cx).project();
            let lang = cx.lang();
            (self.projection.rows, filter.hits) = filtered_rows(&filter.expanded, |id| {
                matches!(&self.editing, Some(CellEdit::Synopsis { anchor, .. }) if anchor == id)
                    || filter.query.matches(project, id, self.synopses.get(id).map(String::as_str), lang)
            });
        }
        let visible_set: HashSet<&ItemId> = self.projection.rows.iter().map(|r| &r.id).collect();
        let before = self.selection.len();
        self.selection.retain(|id| visible_set.contains(id));
        if self.cursor.as_ref().is_some_and(|id| !visible_set.contains(id)) {
            self.cursor = self.selection.first().cloned();
        }
        if self.anchor.as_ref().is_some_and(|id| !visible_set.contains(id)) {
            self.anchor = self.cursor.clone();
        }
        if self.selection.len() != before {
            cx.emit(OutlineEvent::SelectionChanged);
        }
    }

    fn load_synopses_for(&mut self, ids: &[ItemId], cx: &mut Context<Self>) {
        if !self.config.show_synopsis && self.filter.is_none() {
            return;
        }
        let mut jobs = Vec::new();
        {
            let p = self.project.read(cx).project();
            for id in ids {
                if self.synopses.contains_key(id) || self.loading_synopses.contains(id) {
                    continue;
                }
                if p.item(id).is_some_and(|it| it.kind != ItemKind::Root) {
                    jobs.push((id.clone(), p.plain_file(id, TextKind::Synopsis)));
                }
            }
        }
        if jobs.is_empty() {
            return;
        }
        for (id, _) in &jobs {
            self.loading_synopses.insert(id.clone());
        }
        let read = cx.background_spawn(async move {
            jobs.into_iter().map(|(id, file)| (id, file.read().ok())).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let loaded = read.await;
            let _ = this.update(cx, |this: &mut OutlineView, cx| {
                let mut changed = false;
                let known: HashSet<ItemId> = this.projection.all_items.iter().cloned().collect();
                for (id, syn) in loaded {
                    this.loading_synopses.remove(&id);
                    if let Some(syn) = syn && known.contains(&id) {
                        this.synopses.entry(id).or_insert(syn);
                        changed = true;
                    }
                }
                if changed {
                    if this.filter.is_some() {
                        this.apply_filter(cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn load_modified_for(&mut self, ids: &[ItemId], cx: &mut Context<Self>) {
        let mut jobs = Vec::new();
        {
            let p = self.project.read(cx).project();
            for id in ids {
                if self.modified.contains_key(id) || self.loading_modified.contains(id) {
                    continue;
                }
                if p.item(id).is_some() {
                    jobs.push((id.clone(), p.item_dir(id)));
                }
            }
        }
        if jobs.is_empty() {
            return;
        }
        for (id, _) in &jobs {
            self.loading_modified.insert(id.clone());
        }
        let read = cx.background_spawn(async move {
            jobs.into_iter().map(|(id, dir)| (id, Project::latest_change(&dir))).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let loaded = read.await;
            let _ = this.update(cx, |this: &mut OutlineView, cx| {
                let mut changed = false;
                for (id, ts) in loaded {
                    this.loading_modified.remove(&id);
                    if this.projection.all_items.contains(&id) {
                        this.modified.insert(id, ts);
                        changed = true;
                    }
                }
                if changed {
                    if this.sort.as_ref().is_some_and(|s| s.column == OutlineColumn::Modified) {
                        this.projection_dirty = true;
                        this.rebuild_projection(cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn on_project_event(&mut self, ev: &ProjectEvent, cx: &mut Context<Self>) {
        let is_collection = matches!(self.subject, Subject::Collection(_));
        match ev {
            ProjectEvent::PlainChanged(id, TextKind::Synopsis, text) if self.projection.all_items.contains(id) => {
                self.synopses.insert(id.clone(), text.clone());
                if matches!(&self.editing, Some(CellEdit::Synopsis { anchor, .. }) if anchor == id) {
                    self.projection_dirty = true;
                } else if self.filter.is_some() {
                    self.apply_filter(cx);
                }
                if is_collection {
                    self.projection_dirty = true;
                }
                cx.notify();
            }
            ProjectEvent::PlainSaved(id) => {
                let mut changed = false;
                if self.projection.all_items.contains(id) {
                    self.modified.insert(id.clone(), Some(Timestamp::now()));
                    if self.sort.as_ref().is_some_and(|s| s.column == OutlineColumn::Modified) {
                        self.projection_dirty = true;
                    }
                    changed = true;
                }
                if is_collection {
                    self.projection_dirty = true;
                    changed = true;
                }
                if changed {
                    cx.notify();
                }
            }
            ProjectEvent::TextChanged(id) => {
                if is_collection
                    || self.projection.all_items.contains(id)
                    || self.projection.reorder_parent.as_ref() == Some(id)
                {
                    if self.projection.all_items.contains(id) {
                        self.modified.insert(id.clone(), Some(Timestamp::now()));
                    }
                    self.projection_dirty = true;
                    cx.notify();
                }
            }
            ProjectEvent::Counted => {
                self.projection_dirty = true;
                cx.notify();
            }
            _ => {}
        }
    }

    fn refused(&mut self, e: StoreError, cx: &mut Context<Self>) {
        self.notices.update(cx, |n, cx| n.text(cx.t(e.key()), cx));
    }

    fn row_index(&self, id: &ItemId) -> Option<usize> {
        self.projection.rows.iter().position(|r| r.id == *id)
    }

    fn scroll_to_row(&self, id: &ItemId) {
        if let Some(i) = self.row_index(id) {
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
    }

    pub fn select_only(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        if self.row_index(id).is_none() {
            return;
        }
        let changed = self.selection.as_slice() != std::slice::from_ref(id);
        self.selection = vec![id.clone()];
        self.cursor = Some(id.clone());
        self.anchor = Some(id.clone());
        if changed {
            cx.emit(OutlineEvent::SelectionChanged);
        }
        cx.notify();
    }

    pub fn toggle_selected(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        if self.row_index(id).is_none() {
            return;
        }
        match self.selection.iter().position(|s| s == id) {
            Some(i) => {
                self.selection.remove(i);
            }
            None => self.selection.push(id.clone()),
        }
        self.cursor = Some(id.clone());
        self.anchor = Some(id.clone());
        cx.emit(OutlineEvent::SelectionChanged);
        cx.notify();
    }

    pub fn select_range(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        let anchor = self.anchor.clone().unwrap_or_else(|| id.clone());
        let (Some(a), Some(b)) = (self.row_index(&anchor), self.row_index(id)) else {
            return self.select_only(id, cx);
        };
        let (lo, hi) = (a.min(b), a.max(b));
        let next: Vec<ItemId> = self.projection.rows[lo..=hi].iter()
            .filter(|r| r.id == anchor || r.id == *id || self.filter.as_ref().is_none_or(|f| f.hits.contains(&r.id)))
            .map(|r| r.id.clone()).collect();
        let changed = self.selection != next;
        self.selection = next;
        self.cursor = Some(id.clone());
        if changed {
            cx.emit(OutlineEvent::SelectionChanged);
        }
        cx.notify();
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        if self.projection.rows.is_empty() {
            return;
        }
        let all: Vec<ItemId> = self.projection.rows.iter()
            .filter(|r| self.filter.as_ref().is_none_or(|f| f.hits.contains(&r.id)))
            .map(|r| r.id.clone()).collect();
        let changed = self.selection != all;
        self.selection = all;
        if self.cursor.as_ref().is_none_or(|id| !self.selection.contains(id)) {
            self.cursor = self.selection.first().cloned();
        }
        if self.anchor.as_ref().is_none_or(|id| !self.selection.contains(id)) {
            self.anchor = self.cursor.clone();
        }
        if changed {
            cx.emit(OutlineEvent::SelectionChanged);
        }
        cx.notify();
    }

    fn clear_selection(&mut self, cx: &mut Context<Self>) {
        if !self.selection.is_empty() {
            self.selection.clear();
            self.cursor = None;
            self.anchor = None;
            cx.emit(OutlineEvent::SelectionChanged);
            cx.notify();
        }
    }

    fn targets_for(&self, id: &ItemId) -> Vec<ItemId> {
        if self.selection.contains(id) && self.selection.len() > 1 {
            self.selection()
        } else {
            vec![id.clone()]
        }
    }

    fn batch_targets(&mut self, id: &ItemId, cx: &mut Context<Self>) -> Vec<ItemId> {
        if self.selection.contains(id) && self.selection.len() > 1 {
            self.selection()
        } else {
            self.select_only(id, cx);
            vec![id.clone()]
        }
    }

    fn active_row(&self) -> Option<ItemId> {
        self.cursor
            .clone()
            .filter(|id| self.selection.contains(id))
            .or_else(|| self.selection().into_iter().next())
    }

    fn step(&mut self, delta: isize, extend: bool, cx: &mut Context<Self>) {
        if self.projection.rows.is_empty() {
            return;
        }
        let cur = self.cursor.as_ref().and_then(|c| self.row_index(c));
        let next_idx = match cur {
            Some(i) => (i as isize + delta).clamp(0, self.projection.rows.len() as isize - 1) as usize,
            None => 0,
        };
        let id = self.projection.rows[next_idx].id.clone();
        self.scroll.scroll_to_item(next_idx, ScrollStrategy::Nearest);
        if extend {
            self.select_range(&id, cx);
        } else {
            self.select_only(&id, cx);
        }
    }

    fn expand_action(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.cursor.clone() else { return };
        let Some(idx) = self.row_index(&s) else { return };
        let row = &self.projection.rows[idx];
        if !row.has_children {
            return;
        }
        if !row.expanded {
            self.collapsed.remove(&s);
            self.projection_dirty = true;
            self.rebuild_projection(cx);
            cx.notify();
        } else if let Some(first_child) = self.projection.rows.get(idx + 1).map(|r| r.id.clone()) {
            self.select_only(&first_child, cx);
            self.scroll_to_row(&first_child);
        }
    }

    fn collapse_action(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.cursor.clone() else { return };
        let Some(idx) = self.row_index(&s) else { return };
        let row = &self.projection.rows[idx];
        if row.has_children && row.expanded && self.filter.is_none() {
            self.collapsed.insert(s.clone());
            self.projection_dirty = true;
            self.rebuild_projection(cx);
            if !self.selection.contains(&s) {
                self.select_only(&s, cx);
            }
            cx.notify();
        } else if let Some(parent) = self.project.read(cx).project().item(&s).and_then(|i| i.parent.clone())
            && self.row_index(&parent).is_some()
        {
            self.select_only(&parent, cx);
            self.scroll_to_row(&parent);
        }
    }

    fn open_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.active_row() {
            cx.emit(OutlineEvent::OpenItem(id));
        }
    }

    pub fn apply_meta(&mut self, anchor: &ItemId, change: MetaChange, cx: &mut Context<Self>) {
        let targets = self.batch_targets(anchor, cx);
        self.apply_meta_to(&targets, change, cx);
    }

    fn apply_meta_to(&mut self, targets: &[ItemId], change: MetaChange, cx: &mut Context<Self>) {
        let ids: Vec<ItemId> = {
            let p = self.project.read(cx).project();
            targets.iter().filter(|id| p.item(id).is_some_and(|i| i.kind != ItemKind::Root)).cloned().collect()
        };
        if ids.is_empty() {
            return;
        }
        match self.project.update(cx, |m, cx| m.command(cx, |p| p.set_meta(&ids, change))) {
            Ok(()) => {
                let now = Some(Timestamp::now());
                for id in &ids {
                    self.modified.insert(id.clone(), now);
                }
                self.projection_dirty = true;
                self.rebuild_projection(cx);
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    pub fn start_title_edit(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(false, window, cx);
        let targets = self.batch_targets(id, cx);
        let p = self.project.read(cx).project();
        let editable: Vec<ItemId> = targets.into_iter().filter(|t| !p.is_fixed_root(t) && !p.in_trash(t)).collect();
        let title = p.item(id).map(|it| it.title.clone()).unwrap_or_default();
        self.begin_edit(id, editable, EditKind::Title, title, window, cx);
    }

    pub fn start_target_edit(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_target(id, TargetPart::Goal, window, cx);
    }

    fn edit_target(&mut self, id: &ItemId, part: TargetPart, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(false, window, cx);
        let mut editable = self.batch_non_roots(id, cx);
        let p = self.project.read(cx).project();
        if part == TargetPart::UpperLimit {
            editable.retain(|t| p.item(t).is_some_and(|it| it.target.is_some()));
        }
        let current = p.item(id).and_then(|it| part.value(it.target?)).map(|n| n.to_string()).unwrap_or_default();
        self.begin_edit(id, editable, EditKind::Target(part), current, window, cx);
    }

    fn edit_synopsis(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(false, window, cx);
        let p = self.project.read(cx).project();
        if p.item(id).is_none_or(|it| it.kind == ItemKind::Root) || p.in_trash(id) {
            return;
        }
        let Some(initial) = self.synopses.get(id).cloned().or_else(|| p.plain_file(id, TextKind::Synopsis).read().ok())
        else {
            return;
        };
        self.select_only(id, cx);
        self.scroll_to_row(id);
        let hint = cx.t("inspector.synopsis_hint");
        let input =
            cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 12).placeholder(hint).default_value(initial));
        let item = id.clone();
        let sub = cx.subscribe_in(&input, window, move |this, input, ev: &InputEvent, window, cx| match ev {
            InputEvent::Change => {
                let text = input.read(cx).value().to_string();
                if this.project.read(cx).project().item(&item).is_some() {
                    this.project.update(cx, |p, cx| p.save_plain(&item, TextKind::Synopsis, &text, cx));
                }
            }
            InputEvent::Blur if !input.read(cx).focus_handle(cx).is_focused(window) => {
                this.commit_edit(false, window, cx);
            }
            _ => {}
        });
        input.update(cx, |s, cx| s.focus(window, cx));
        self.editing =
            Some(CellEdit::Synopsis { anchor: id.clone(), input, show_synopses: self.shows_synopses(), _sub: sub });
        cx.notify();
    }

    pub fn start_keywords_edit(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(false, window, cx);
        let editable = self.batch_non_roots(id, cx);
        self.begin_edit(id, editable, EditKind::Keywords, String::new(), window, cx);
    }

    fn batch_non_roots(&mut self, id: &ItemId, cx: &mut Context<Self>) -> Vec<ItemId> {
        let targets = self.batch_targets(id, cx);
        let p = self.project.read(cx).project();
        targets.into_iter().filter(|t| p.item(t).is_some_and(|i| i.kind != ItemKind::Root)).collect()
    }

    /// Starts editing a cell of row `id` for `targets`, in an input that
    /// holds `initial`, focused. Nothing starts when there are no targets.
    fn begin_edit(
        &mut self,
        id: &ItemId,
        targets: Vec<ItemId>,
        kind: EditKind,
        initial: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if targets.is_empty() {
            return;
        }
        self.scroll_to_row(id);
        let placeholder = match kind {
            EditKind::Title => Some(cx.t("item.untitled")),
            EditKind::Target(_) => Some(cx.t("target.chars_placeholder")),
            EditKind::Keywords => Some(cx.t("outline.add_keyword")),
            EditKind::CustomDate { .. } => Some(cx.t("date.placeholder")),
            EditKind::CustomText(_) | EditKind::CustomNumber(_) => None,
        };
        // A keyword is typed afresh, to add; a date is committed by Enter or
        // its calendar, and its calendar follows the month typed.
        let keywords = matches!(kind, EditKind::Keywords);
        let date = matches!(kind, EditKind::CustomDate { .. });
        let input = cx.new(|cx| {
            let mut s = InputState::new(window, cx);
            if let Some(p) = placeholder {
                s = s.placeholder(p);
            }
            if keywords { s } else { s.default_value(initial.clone()) }
        });
        let sub = cx.subscribe_in(&input, window, move |this: &mut Self, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } if keywords => this.add_typed_keyword(window, cx),
            InputEvent::PressEnter { .. } => this.commit_edit(true, window, cx),
            InputEvent::Blur if !keywords && !date => this.commit_edit(false, window, cx),
            InputEvent::Change if date => this.sync_custom_date_month_from_input(cx),
            _ => {}
        });
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            if !keywords {
                s.select_all(window, cx);
            }
        });
        self.editing = Some(CellEdit::Field { targets, anchor: id.clone(), input, initial, kind, _sub: sub });
        cx.notify();
    }

    fn step_edit(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(CellEdit::Field { anchor, kind, input, .. }) = &self.editing else { return };
        if matches!(kind, EditKind::Keywords | EditKind::CustomDate { .. }) || input.read(cx).is_composing() {
            return;
        }
        cx.stop_propagation();
        // Committing can move the current row in a sorted column. Follow the
        // neighbour the writer saw before the sort, not its old row number.
        let Some(mut index) = self.row_index(anchor) else { return };
        let p = self.project.read(cx).project();
        let next = loop {
            let Some(i) = index.checked_add_signed(delta) else { return };
            let Some(row) = self.projection.rows.get(i) else { return };
            index = i;
            if let Some(item) = p.item(&row.id)
                && item.kind != ItemKind::Root
                && (!matches!(kind, EditKind::Target(TargetPart::UpperLimit)) || item.target.is_some())
            {
                break row.id.clone();
            }
        };
        let kind = kind.clone();
        self.commit_edit(false, window, cx);
        if self.row_index(&next).is_none() {
            self.focus.focus(window, cx);
            return;
        }
        self.select_only(&next, cx);
        match kind {
            EditKind::Title => self.start_title_edit(&next, window, cx),
            EditKind::Target(part) => self.edit_target(&next, part, window, cx),
            EditKind::CustomText(f) => self.start_custom_text_edit(&next, &f, window, cx),
            EditKind::CustomNumber(f) => self.start_custom_number_edit(&next, &f, window, cx),
            EditKind::Keywords | EditKind::CustomDate { .. } => {}
        }
    }

    pub fn toggle_keyword_in_editor(&mut self, kw_id: &str, cx: &mut Context<Self>) {
        let targets = match &self.editing {
            Some(CellEdit::Field { kind: EditKind::Keywords, targets, .. }) => targets.clone(),
            _ => return,
        };
        let all_have = {
            let p = self.project.read(cx).project();
            !targets.is_empty()
                && targets.iter().all(|id| p.item(id).is_some_and(|it| it.keywords.iter().any(|k| k == kw_id)))
        };
        let change = if all_have {
            MetaChange::RemoveKeyword(kw_id.to_string())
        } else {
            MetaChange::AddKeyword(kw_id.to_string())
        };
        self.apply_meta_to(&targets, change, cx);
    }

    pub fn add_typed_keyword(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (targets, input) = match &self.editing {
            Some(CellEdit::Field { kind: EditKind::Keywords, targets, input, .. }) => (targets.clone(), input.clone()),
            _ => return,
        };
        let name = input.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let kw_id = self.project.update(cx, |m, cx| m.keyword_named(&name, cx));
        self.apply_meta_to(&targets, MetaChange::AddKeyword(kw_id), cx);
        input.update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    pub fn start_custom_text_edit(
        &mut self,
        id: &ItemId,
        field_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_custom_edit(id, field_id, CustomFieldType::Text, window, cx);
    }

    pub fn start_custom_number_edit(
        &mut self,
        id: &ItemId,
        field_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_custom_edit(id, field_id, CustomFieldType::Number, window, cx);
    }

    pub fn start_custom_date_edit(
        &mut self,
        id: &ItemId,
        field_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_custom_edit(id, field_id, CustomFieldType::Date, window, cx);
    }

    /// Edits custom field `field_id` of row `id`, when it is a text, number
    /// or date field of type `t`.
    fn start_custom_edit(
        &mut self,
        id: &ItemId,
        field_id: &str,
        t: CustomFieldType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_edit(false, window, cx);
        let editable = self.batch_non_roots(id, cx);
        let p = self.project.read(cx).project();
        let Some(field) = p.manifest().custom_field(field_id).filter(|f| f.kind.field_type() == t) else { return };
        let value = p.item(id).and_then(|it| it.custom_value(field));
        let (current, day) = match value {
            Some(CustomValue::Text(s)) => (s, None),
            Some(CustomValue::Number(n)) => (n.format_plain(), None),
            Some(CustomValue::Date(d)) => (timestamp::format_day(d), Some(d)),
            _ => (String::new(), None),
        };
        let field = field_id.to_string();
        let kind = match t {
            CustomFieldType::Text => EditKind::CustomText(field),
            CustomFieldType::Number => EditKind::CustomNumber(field),
            _ => {
                let shown = day.unwrap_or_else(|| Timestamp::local_day().0);
                EditKind::CustomDate { field, month: (shown.year(), shown.month()) }
            }
        };
        self.begin_edit(id, editable, kind, current, window, cx);
    }

    fn sync_custom_date_month_from_input(&mut self, cx: &mut Context<Self>) {
        let Some(CellEdit::Field { kind: EditKind::CustomDate { month, .. }, input, .. }) = &mut self.editing else { return };
        let raw = input.read(cx).value().trim().to_string();
        if let Some(day) = timestamp::parse_day(&raw) {
            let next = (day.year(), day.month());
            if *month != next {
                *month = next;
                cx.notify();
            }
        }
    }

    pub fn shift_custom_date_month(&mut self, delta: i32, cx: &mut Context<Self>) {
        if let Some(CellEdit::Field { kind: EditKind::CustomDate { month: (year, month), .. }, .. }) = &mut self.editing {
            let (y, m) = widgets::shift_month(*year, *month, delta);
            *year = y;
            *month = m;
            cx.notify();
        }
    }

    pub fn pick_custom_date(&mut self, day: Option<Day>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(CellEdit::Field { kind: EditKind::CustomDate { field, .. }, targets, .. }) = self.editing.take() else {
            return;
        };
        self.set_custom_if_changed(&targets, field, day.map(CustomValue::Date), cx);
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn commit_edit(&mut self, enter: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.editing.take() {
            Some(CellEdit::Synopsis { anchor, .. }) => {
                self.rebuild_projection(cx);
                if enter {
                    self.scroll_to_row(&anchor);
                }
            }
            Some(CellEdit::Field { targets, input, initial, kind, .. }) => {
                self.commit_field(&targets, kind, &initial, &input.read(cx).value().to_string(), enter, cx);
            }
            None => return,
        }
        if enter {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn commit_field(
        &mut self,
        targets: &[ItemId],
        kind: EditKind,
        initial: &str,
        raw: &str,
        enter: bool,
        cx: &mut Context<Self>,
    ) {
        match (&kind, kind.custom()) {
            (_, Some((field, t))) => {
                let typed = if t == CustomFieldType::Text { raw } else { raw.trim() };
                if let Some(value) = widgets::parse_custom_input(t, raw).filter(|_| enter || typed != initial) {
                    self.set_custom_if_changed(targets, field.to_string(), value, cx);
                }
            }
            (EditKind::Title, _) => {
                let new = raw.trim();
                let differs = (enter || new != initial.trim()) && {
                    let p = self.project.read(cx).project();
                    targets.iter().any(|id| p.item(id).is_some_and(|it| it.title != new))
                };
                if differs {
                    self.apply_meta_to(targets, MetaChange::Title(new.to_string()), cx);
                }
            }
            (EditKind::Target(part), _) => {
                let raw = raw.trim();
                let parsed = if raw.is_empty() { Some(0) } else { widgets::parse_count(raw) };
                if let Some(n) = parsed.filter(|_| enter || raw != initial) {
                    let p = self.project.read(cx).project();
                    let max = (n != 0).then_some(n);
                    let differs = targets.iter().any(|id| {
                        let target = p.item(id).and_then(|it| it.target);
                        target != match part {
                            TargetPart::Goal => DocumentTarget::new(n, target.and_then(DocumentTarget::max_chars)),
                            TargetPart::UpperLimit => target.and_then(|t| DocumentTarget::new(t.chars(), max)),
                        }
                    });
                    let change = match part {
                        TargetPart::Goal => MetaChange::TargetChars(n),
                        TargetPart::UpperLimit => MetaChange::TargetMax(max),
                    };
                    if differs {
                        self.apply_meta_to(targets, change, cx);
                    }
                }
            }
            // Keywords are applied as they are added or toggled.
            _ => {}
        }
    }

    /// Sets custom field `field` of `targets` to `value`, unless every one
    /// already holds it.
    fn set_custom_if_changed(
        &mut self,
        targets: &[ItemId],
        field: String,
        value: Option<CustomValue>,
        cx: &mut Context<Self>,
    ) {
        let differs = {
            let p = self.project.read(cx).project();
            p.manifest()
                .custom_field(&field)
                .is_some_and(|f| targets.iter().any(|id| p.item(id).is_some_and(|it| it.custom_value(f) != value)))
        };
        if differs {
            self.apply_meta_to(targets, MetaChange::Custom { field, value }, cx);
        }
    }

    pub fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    pub fn trash_selected(&mut self, cx: &mut Context<Self>) {
        let ids = self.selection();
        self.trash(&ids, cx);
    }

    fn trash(&mut self, ids: &[ItemId], cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        let ids: Vec<ItemId> = ids.iter().filter(|id| p.is_collectible(id)).cloned().collect();
        if ids.is_empty() {
            return;
        }
        let first_idx = self.projection.rows.iter().position(|r| ids.contains(&r.id));
        match self.project.update(cx, |p, cx| p.command(cx, |s| s.move_to_trash(&ids))) {
            Ok(()) => {
                self.projection_dirty = true;
                self.rebuild_projection(cx);
                self.select_at_or_clear(first_idx, cx);
                self.notices.update(cx, |n, cx| {
                    n.post_with(cx.t("tree.trashed"), Vec::new(), false, false, Some(NoticeAction::UndoTree), cx)
                });
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    fn undo(&mut self, redo: bool, cx: &mut Context<Self>) {
        match self.project.update(cx, |p, cx| p.undo_tree(redo, cx)) {
            None => {}
            Some(Ok(o)) => {
                self.projection_dirty = true;
                self.rebuild_projection(cx);
                if let Some(s) = o.subject.filter(|s| self.row_index(s).is_some()) {
                    self.select_only(&s, cx);
                }
                cx.notify();
            }
            Some(Err(e)) => self.refused(e, cx),
        }
    }

    pub fn remove_from_collection(&mut self, ids: &[ItemId], cx: &mut Context<Self>) {
        let Some(col_id) = self.manual_collection_id(cx) else { return };
        if ids.is_empty() {
            return;
        }
        let first_idx = self.projection.rows.iter().position(|r| ids.contains(&r.id));
        match self.project.update(cx, |p, cx| p.remove_from_collection(&col_id, ids, cx)) {
            Ok(_) => {
                self.projection_dirty = true;
                self.rebuild_projection(cx);
                self.select_at_or_clear(first_idx, cx);
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    /// Selects the row now at `idx`, or the last row when fewer are left,
    /// and clears the selection when there is none.
    fn select_at_or_clear(&mut self, idx: Option<usize>, cx: &mut Context<Self>) {
        let rows = &self.projection.rows;
        let next = idx.and_then(|i| rows.get(i.min(rows.len().saturating_sub(1)))).map(|r| r.id.clone());
        match next {
            Some(n) => self.select_only(&n, cx),
            None => self.clear_selection(cx),
        }
    }

    /// Reorders or reparents `items` when the view is in manuscript order, or
    /// reorders/adds them inside a manual collection without changing the
    /// manuscript.
    pub fn drop_items(&mut self, target: Option<(&ItemId, DropAt)>, items: &[ItemId], cx: &mut Context<Self>) {
        self.drop = None;
        if !self.can_reorder_rows(cx) || items.is_empty() {
            cx.notify();
            return;
        }
        let moved = if matches!(self.subject, Subject::Collection(_)) {
            let Some(col_id) = self.manual_collection_id(cx) else {
                cx.notify();
                return;
            };
            let current = self.project.read(cx).project().manual_collection_members(&col_id);
            let order = collections::drop_order(&current, items, |rest| match target {
                Some((target_id, at)) => {
                    let pos = rest.iter().position(|id| id == target_id)?;
                    Some(match at {
                        DropAt::Before => pos,
                        DropAt::After | DropAt::Into => pos + 1,
                    })
                }
                None => Some(rest.len()),
            });
            self.project
                .update(cx, |p, cx| p.command(cx, |s| s.place_in_collection(&col_id, items, &order, &[])))
                .map(|_| ())
        } else {
            let place = match target {
                Some((target_id, at)) => {
                    if items.contains(target_id) {
                        cx.notify();
                        return;
                    }
                    let expanded =
                        self.projection.rows.iter().any(|r| r.id == *target_id && r.has_children && r.expanded);
                    let p = self.project.read(cx).project();
                    match p.drop_place(target_id, at, expanded) {
                        Some(place) => place,
                        None => {
                            self.refused(StoreError::CannotHold, cx);
                            cx.notify();
                            return;
                        }
                    }
                }
                None => {
                    let Some(parent) = self.projection.reorder_parent.clone() else {
                        cx.notify();
                        return;
                    };
                    Place::LastIn(parent)
                }
            };
            self.project.update(cx, |p, cx| p.command(cx, |s| s.move_items(items, place)))
        };
        match moved {
            Ok(()) => {
                self.projection_dirty = true;
                self.rebuild_projection(cx);
                let kept: Vec<ItemId> =
                    self.projection.rows.iter().filter(|r| items.contains(&r.id)).map(|r| r.id.clone()).collect();
                if !kept.is_empty() {
                    let changed = self.selection != kept;
                    self.cursor = kept.first().cloned();
                    self.anchor = self.cursor.clone();
                    self.selection = kept;
                    if changed {
                        cx.emit(OutlineEvent::SelectionChanged);
                    }
                }
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    fn drag_over_row(&mut self, id: &ItemId, pos: Point<Pixels>, b: Bounds<Pixels>, cx: &mut Context<Self>) {
        if !self.can_reorder_rows(cx) || !b.contains(&pos) {
            return;
        }
        let fraction = (pos.y - b.top()).as_f32() / b.size.height.as_f32().max(1.0);
        let manual_col = self.manual_collection_id(cx).is_some();
        let can_hold =
            !manual_col && self.project.read(cx).project().item(id).is_some_and(|it| it.kind.can_have_children());
        let at = DropAt::at(fraction, can_hold, false);
        let next = Some(OutlineDrop::OnRow(id.clone(), at));
        if self.drop != next {
            self.drop = next;
            cx.notify();
        }
    }

    fn row_click(&mut self, id: &ItemId, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.is_some() {
            self.commit_edit(false, window, cx);
        }
        self.focus.focus(window, cx);
        let m = ev.modifiers();
        if ev.click_count() >= 2 && !m.modified() {
            self.select_only(id, cx);
            cx.emit(OutlineEvent::OpenItem(id.clone()));
            return;
        }
        if m.secondary(cx) {
            self.toggle_selected(id, cx);
        } else if m.shift {
            self.select_range(id, cx);
        } else {
            self.select_only(id, cx);
        }
    }

    fn render_header(&self, visible: &[ColumnSpec], c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let manifest = self.project.read(cx).project().manifest().clone();
        let view_id = cx.entity_id();
        let accent = c.accent;
        // Bold through the CJK face, the one weight the system UI font
        // can't draw, so the column titles read as a header over the rows.
        // On the page's own tone over its rule: the sidebar's tone marks
        // the chapter rows, and a header in it would read as one more.
        let mut row = widgets::strong(
            div()
                .id("outline-header")
                .h(px(HEADER_HEIGHT))
                .flex_none()
                .w_full()
                .flex()
                .items_center()
                .border_b_1()
                .border_color(c.border)
                .bg(c.bg)
                .ui_small()
                .text_color(c.muted),
        );

        for (i, spec) in visible.iter().enumerate() {
            let col = &spec.column;
            let key = col_key(col);
            let width = spec.width;
            // The last column ends at the window's edge, which is its rule.
            let last = i + 1 == visible.len();
            let title = column_title(col, &manifest, lang);
            let sort_icon = self.sort.as_ref().filter(|s| &s.column == col).map(|s| match s.direction {
                SortDirection::Ascending => IconName::ArrowUp,
                SortDirection::Descending => IconName::ArrowDown,
            });
            let right = col.is_right_aligned_for(&manifest.custom_fields);
            let drag_label: SharedString = title.clone().into();
            let col_dbl = col.clone();
            let col_resize = col.clone();
            let col_click = col.clone();
            let col_drag = col.clone();
            let col_drop = col.clone();
            let resize_handle = div()
                .id(SharedString::from(format!("ol-col-resize-{key}")))
                .absolute()
                .top_0()
                .bottom_0()
                .right_0()
                .w(px(6.0))
                .cursor_col_resize()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.resize_start_x = Some(ev.position.x.as_f32());
                    }),
                )
                .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    if ev.click_count() >= 2 {
                        let def_w = col_dbl.default_width_for(&this.project.read(cx).project().manifest().custom_fields);
                        this.set_column_width(col_dbl.clone(), def_w, cx);
                    }
                }))
                .on_drag(
                    ResizeOutlineColumn { view: view_id, column: col_resize, start_width: width },
                    |d: &ResizeOutlineColumn, _, _, cx| cx.new(|_| d.clone()),
                );

            let cell = div()
                .id(SharedString::from(format!("ol-col-{key}")))
                .role(Role::Button)
                .aria_label(title.clone())
                .relative()
                .w(px(width))
                .flex_none()
                .h_full()
                .px_2()
                .when(*col == OutlineColumn::Title, |d| d.pl(px(TITLE_INSET)))
                .when(*col == OutlineColumn::Progress, |d| d.pl_6())
                .when(!last, |d| d.border_r_1())
                .border_color(c.border.opacity(0.5))
                .flex()
                .items_center()
                .when(right, |d| d.justify_end())
                .gap_1()
                .cursor_pointer()
                .hover(|d| d.bg(c.hover).text_color(c.fg))
                .child(div().min_w_0().truncate().child(title))
                .when_some(sort_icon, |d, icon| d.child(Icon::new(icon).small().text_color(c.accent_text)))
                .child(resize_handle)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.focus.focus(window, cx);
                    this.cycle_sort(col_click.clone(), cx);
                }))
                .on_drag(
                    DragOutlineColumn { view: view_id, column: col_drag, label: drag_label },
                    |d: &DragOutlineColumn, _, _, cx| cx.new(|_| d.clone()),
                )
                .drag_over::<DragOutlineColumn>(move |s, _, _, _| s.border_l_2().border_color(accent))
                .on_drop(cx.listener(move |this, drag: &DragOutlineColumn, _, cx| {
                    cx.stop_propagation();
                    if drag.view == cx.entity_id() {
                        this.move_column(drag.column.clone(), col_drop.clone(), cx);
                    }
                }));

            row = row.child(cell);
        }

        row.into_any_element()
    }

    fn render_footer(&self, visible: &[ColumnSpec], c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let manifest = self.project.read(cx).project().manifest().clone();
        let totals = &self.projection.totals;
        let selected_count = self.selection().len();
        let total = |figure: String| widgets::strong(div().text_color(c.fg)).child(figure);

        let mut row = div()
            .id("outline-footer")
            .h(px(FOOTER_HEIGHT))
            .flex_none()
            .w_full()
            .flex()
            .items_center()
            // On the page's tone under a firmer rule than the rows', as a
            // table's foot: in the sidebar's tone it would read as one more
            // chapter's band.
            .border_t_1()
            .border_color(c.muted.opacity(0.45))
            .bg(c.bg)
            .ui_small()
            .text_color(c.muted);

        for spec in visible {
            let col = &spec.column;
            let right = col.is_right_aligned_for(&manifest.custom_fields);
            let mut cell = div()
                .w(px(spec.width))
                .flex_none()
                .h_full()
                .px_2()
                .when(*col == OutlineColumn::Title, |d| d.pl(px(TITLE_INSET)))
                .when(*col == OutlineColumn::Progress, |d| d.pl_6())
                .flex()
                .items_center()
                .when(right, |d| d.justify_end())
                .overflow_hidden();

            match col {
                OutlineColumn::Title => {
                    let count_str = lang.t_args("outline.n_items", &[("n", &i18n::format_int(totals.item_count))]);
                    cell = cell.gap_3().child(div().flex_none().child(count_str));
                    if selected_count > 1 {
                        let sel_str = lang.t_args("outline.n_selected", &[("n", &i18n::format_int(selected_count))]);
                        cell = cell.child(div().min_w_0().truncate().child(sel_str));
                    }
                }
                // The whole's figures as the chapters' sums are set, bold in
                // the text's ink, so the total never reads as weaker than
                // its parts above it.
                OutlineColumn::Chars | OutlineColumn::TotalChars => {
                    cell = cell.child(total(i18n::format_int(totals.total_chars)));
                }
                OutlineColumn::Target => {
                    if totals.total_target > 0 {
                        cell = cell.child(total(i18n::format_int(totals.total_target)));
                    }
                }
                OutlineColumn::Progress => {
                    if totals.total_target > 0 {
                        let status = TargetStatus::progress(totals.total_chars, totals.total_target, None);
                        let (pct, tone) = (status.percent(), widgets::target_tone(status, c));
                        cell = cell
                            .gap_1p5()
                            .child(div().flex_1().min_w(px(16.0)).max_w(px(64.0)).child(widgets::target_bar(status, None, 5.0, c)))
                            .child(widgets::strong(share_slot().text_color(tone)).child(format!("{pct}%")));
                    }
                }
                OutlineColumn::Custom(id) => {
                    if let Some(sum) = totals.custom_sums.get(id.as_ref()) {
                        cell = cell.child(total(sum.format_grouped()));
                    }
                }
                _ => {}
            }

            row = row.child(cell);
        }

        row.into_any_element()
    }

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let c = chrome(cx);
        let manifest = self.project.read(cx).project().manifest().clone();
        let visible = self.laid_out_columns(&manifest);
        let show_synopsis = self.shows_synopses();
        let row_h = self.row_height();
        let rows: Vec<OutlineRow> = self.projection.rows.get(range).unwrap_or_default().to_vec();
        let visible_ids: Vec<ItemId> = rows.iter().map(|r| r.id.clone()).collect();

        self.load_synopses_for(&visible_ids, cx);
        if visible.iter().any(|v| v.column == OutlineColumn::Modified) {
            self.load_modified_for(&visible_ids, cx);
        }

        let dragging = cx.has_active_drag();
        let can_reorder = self.can_reorder_rows(cx);
        let weak = cx.entity().downgrade();
        let multi = (self.selection.len() > 1).then(|| self.selection());
        let ctx = RowRenderCtx {
            visible: &visible,
            show_synopsis,
            row_h,
            dragging,
            can_reorder,
            multi: multi.as_deref(),
            manifest: &manifest,
            weak: &weak,
            c: &c,
            lang,
        };

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            if let Some(el) = self.render_row(&row, &ctx, cx) {
                out.push(el);
            }
        }
        out
    }

    fn render_row(&self, row: &OutlineRow, ctx: &RowRenderCtx<'_>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = &row.id;
        let selected = self.selection.contains(id);
        let dragged = match ctx.multi {
            Some(all) if selected => all.to_vec(),
            _ => vec![id.clone()],
        };
        let snap = {
            let p = self.project.read(cx).project();
            let it = p.item(id)?;
            let drag_label = match dragged.as_slice() {
                [one] => p.item(one).map(|i| display_title(i, ctx.lang)).unwrap_or_default(),
                many => ctx.lang.t_args("tree.n_items", &[("n", &i18n::format_int(many.len()))]),
            };
            let custom = ctx
                .manifest
                .custom_fields
                .iter()
                .filter_map(|f| it.custom_value(f).map(|v| (f.id.clone(), v)))
                .collect();
            RowSnapshot {
                title_text: display_title(it, ctx.lang),
                title_empty: it.title.trim().is_empty(),
                kind: it.kind,
                label_id: it.label.clone(),
                status_id: it.status.clone(),
                keyword_ids: it.keywords.clone(),
                target: it.target,
                include_in_export: it.include_in_export,
                created: it.created,
                custom,
                drag_label,
            }
        };

        let drop_at = match &self.drop {
            Some(OutlineDrop::OnRow(t, at)) if ctx.dragging && ctx.can_reorder && t == id => Some(*at),
            _ => None,
        };
        let is_editing_this = self.editing.as_ref().is_some_and(|e| e.anchor() == id);

        let mut row_div = div()
            .id(SharedString::from(format!("ol-row-{id}")))
            .role(Role::TreeItem)
            .aria_label(snap.title_text.clone())
            .aria_selected(selected)
            .aria_level(row.depth + 1)
            .when(row.has_children, |d| d.aria_expanded(row.expanded))
            .relative()
            .h(px(ctx.row_h))
            .w_full()
            .flex()
            .items_center()
            // A hairline under each row, firm enough to lead the eye across
            // the gap a short synopsis leaves before the figures.
            .border_b_1()
            .border_color(ctx.c.border.opacity(0.75))
            .ui_body()
            .when(selected, |d| d.bg(ctx.c.selected))
            // A folder's row is a heading over the rows it holds, on a band
            // a shade deeper than the sidebar's, so it parts the rows.
            .when(!selected && snap.kind != ItemKind::Text && row.has_children, |d| d.bg(ctx.c.surround))
            .when(!selected, |d| d.hover(|d| d.bg(ctx.c.hover)))
            .when(drop_at == Some(DropAt::Into), |d| d.border_1().border_color(ctx.c.accent));

        for spec in ctx.visible {
            row_div = row_div.child(self.render_cell(spec, row, &snap, ctx, cx));
        }

        if let Some(at @ (DropAt::Before | DropAt::After)) = drop_at {
            let line = div().absolute().left_0().right_0().h(px(2.0)).bg(ctx.c.accent);
            row_div = row_div.child(if at == DropAt::Before { line.top_0() } else { line.bottom_0() });
        }

        let (id_click, id_right, id_move, id_drop, id_menu) =
            (id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
        row_div = row_div
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| this.row_click(&id_click, ev, window, cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    this.focus.focus(window, cx);
                    if !this.selection.contains(&id_right) {
                        this.select_only(&id_right, cx);
                    }
                }),
            );

        if !is_editing_this && self.filter.is_none() {
            row_div = row_div
                .on_drag(DraggedItems::new(dragged, snap.drag_label), |d: &DraggedItems, _, _, cx| cx.new(|_| d.clone()));
            if ctx.can_reorder {
                row_div = row_div
                    .on_drag_move(cx.listener(move |this, ev: &DragMoveEvent<DraggedItems>, _, cx| {
                        this.drag_over_row(&id_move, ev.event.position, ev.bounds, cx);
                    }))
                    .on_drop(cx.listener(move |this, d: &DraggedItems, _, cx| {
                        cx.stop_propagation();
                        match this.drop.clone() {
                            Some(OutlineDrop::OnRow(t, at)) if t == id_drop => {
                                this.drop_items(Some((&id_drop, at)), &d.items, cx);
                            }
                            _ => cx.notify(),
                        }
                    }));
            }
        }

        let weak_menu = ctx.weak.clone();
        Some(
            row_div
                .context_menu(move |menu, window, cx| row_context_menu(&weak_menu, &id_menu, menu, window, cx))
                .into_any_element(),
        )
    }

    fn synopsis_editor(&self, id: &ItemId, width: f32, c: &Chrome, cx: &mut Context<Self>) -> Option<AnyElement> {
        let CellEdit::Synopsis { anchor, input, .. } = self.editing.as_ref()? else { return None };
        if anchor != id {
            return None;
        }
        let editor = widgets::synopsis_card(Textarea::new(input), true, c, cx)
            .id("outline-synopsis-editor")
            .debug_selector(|| "outline-synopsis-editor".into())
            .occlude()
            .w(px(width.clamp(224.0, 520.0)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .capture_action(cx.listener(|this, action: &text_input::Enter, window, cx| {
                if action.secondary {
                    cx.stop_propagation();
                    this.commit_edit(true, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.commit_edit(true, window, cx)));
        Some(
            div()
                .absolute()
                .left_0()
                .top(px(TITLE_LINE))
                .child(deferred(anchored().snap_to_window_with_margin(px(8.0)).child(editor)).with_priority(2))
                .into_any_element(),
        )
    }

    fn render_cell(
        &self,
        spec: &ColumnSpec,
        row: &OutlineRow,
        snap: &RowSnapshot,
        ctx: &RowRenderCtx<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = &row.id;
        let col = &spec.column;
        let c = ctx.c;
        let lang = ctx.lang;
        let manifest = ctx.manifest;
        let weak = ctx.weak;
        // A row is two lines where it has a synopsis to show; one without
        // sets its title alone in the row's middle, with the figures.
        let show_synopsis = ctx.show_synopsis && self.synopses.get(id).is_some_and(|s| !s.trim().is_empty());
        let title_text = snap.title_text.as_str();
        let title_empty = snap.title_empty;
        let kind = snap.kind;
        let label_id = snap.label_id.as_deref();
        let status_id = snap.status_id.as_deref();
        let keyword_ids = snap.keyword_ids.as_slice();
        let target = snap.target;
        let include_in_export = snap.include_in_export;
        let created = snap.created;
        let right = col.is_right_aligned_for(&manifest.custom_fields);
        // An unset value's dash only marks the cell as clickable; it stays
        // out of the way of the values around it. A folder's row shows none,
        // so its totals stand alone and read as a heading over its items.
        let folder = matches!(kind, ItemKind::Folder | ItemKind::Root);
        let unset = if folder { gpui_kit::transparent_black() } else { c.muted.opacity(0.45) };
        // A folder has no text of its own; its count, and the target and
        // progress beside it, are those of what it holds.
        let rolled = kind != ItemKind::Text && row.has_children;
        let base = div()
            .w(px(spec.width))
            .flex_none()
            .h_full()
            .px_2()
            // Away from the right-aligned target before it.
            .when(*col == OutlineColumn::Progress, |d| d.pl_6())
            .flex()
            .items_center()
            .when(right, |d| d.justify_end())
            .overflow_hidden()
            // A row with its synopsis is two lines, centred together: the
            // figures centre on the title's line, the first, and not between
            // it and the synopsis under it. Synopses show in rows of that
            // height only.
            .when(show_synopsis && *col != OutlineColumn::Title, |d| {
                d.self_start().h(px(ROW_HEIGHT_SYNOPSIS - 1.0 - SYNOPSIS_LINE))
            });
        // A cell that's a menu button gives the button its whole width, so
        // the button's own inset sets the value on the header's line, where
        // the cell's would add to it.

        match col {
            OutlineColumn::Title => {
                let indent = row.depth as f32 * widgets::INDENT;
                let chevron: AnyElement = if row.has_children && self.filter.is_none() {
                    let id_tw = id.clone();
                    div()
                        .id(SharedString::from(format!("ol-tw-{id}")))
                        .w(px(16.0))
                        .flex_none()
                        .flex()
                        .justify_center()
                        .cursor_pointer()
                        .child(
                            Icon::new(if row.expanded { IconName::ChevronDown } else { IconName::ChevronRight })
                                .small()
                                .text_color(c.muted),
                        )
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.toggle_expanded(&id_tw, cx);
                        }))
                        .into_any_element()
                } else {
                    div().w(px(16.0)).flex_none().into_any_element()
                };
                let icon: Icon = match kind {
                    ItemKind::Text => IconName::FileText.into(),
                    ItemKind::Image => gpui_kit::assets::IconName::Image.into(),
                    ItemKind::Pdf => gpui_kit::assets::IconName::FileStack.into(),
                    ItemKind::Webpage => gpui_kit::assets::IconName::Globe.into(),
                    _ if row.has_children && row.expanded => IconName::FolderOpen.into(),
                    _ => IconName::Folder.into(),
                };
                let editing_title = match &self.editing {
                    Some(CellEdit::Field { kind: EditKind::Title, anchor, input, .. }) if anchor == id => Some(input.clone()),
                    _ => None,
                };
                let title_line: AnyElement = match editing_title {
                    Some(input) => div()
                        .flex_1()
                        .min_w_0()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_action(|_: &text_input::Enter, _, _| {})
                        .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_edit(window, cx)))
                        .child(Input::new(&input).small().aria_label(lang.t("cmd.outline_rename")))
                        .into_any_element(),
                    None => div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .line_height(px(TITLE_LINE))
                        .text_color(if title_empty { c.muted } else { c.fg })
                        // In bold, as on a card, so the titles lead the eye
                        // down the column and the synopses under them read as
                        // what they are about; a folder's row is set apart by
                        // its band.
                        .when(!title_empty, widgets::strong)
                        .child(title_text.to_string())
                        .into_any_element(),
                };
                let synopsis_line = show_synopsis.then(|| {
                    let syn = single_line_synopsis(&self.synopses[id]);
                    let item = id.clone();
                    div()
                        .id(SharedString::from(format!("ol-synopsis-{id}")))
                        .debug_selector(|| "outline-synopsis".into())
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .ui_small()
                        .line_height(px(SYNOPSIS_LINE))
                        // Content, a shade under the title, as on a card: not
                        // the muted grey of headings and hints.
                        .text_color(c.fg.opacity(0.8))
                        .cursor_text()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                            if !ev.modifiers().modified() {
                                cx.stop_propagation();
                                this.edit_synopsis(&item, window, cx);
                            }
                        }))
                        .child(syn)
                });
                // The chevron and the icon sit on the title's line, not
                // between it and the synopsis under it.
                let marks = div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(TITLE_LINE))
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(chevron)
                            .child(icon.small().flex_none().text_color(c.muted)),
                    )
                    .when(synopsis_line.is_some(), |d| d.child(div().h(px(SYNOPSIS_LINE))));
                base.pl(px(TITLE_INSET + indent))
                    .gap_1()
                    .child(marks)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .relative()
                            .child(title_line)
                            .children(synopsis_line)
                            .children(self.synopsis_editor(id, spec.width - indent - 64.0, c, cx)),
                    )
                    .into_any_element()
            }
            OutlineColumn::Label => {
                let label = label_id.and_then(|l| manifest.label(l));
                let dot = label.and_then(|l| parse_hex(&l.color));
                let text = label.map(|l| l.name.clone()).unwrap_or_else(|| "—".into());
                let weak_m = weak.clone();
                let id_m = id.clone();
                let labels: Vec<(String, String, Option<gpui_kit::Hsla>)> = manifest
                    .labels
                    .iter()
                    .map(|l| (l.id.clone(), l.name.clone(), parse_hex(&l.color)))
                    .collect();
                let none_text = lang.t("outline.none");
                base.px_0().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        widgets::button(SharedString::from(format!("ol-lbl-{id}")))
                            .ghost()
                            .small()
                            .w_full()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .when_some(dot, |d, col| d.child(div().size(px(8.0)).flex_none().rounded_full().bg(col)))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .ui_small()
                                            .text_color(if label.is_some() { c.fg } else { unset })
                                            .child(text),
                                    ),
                            )
                            .dropdown_menu(move |menu, _, cx| {
                                let Some(v) = weak_m.upgrade() else { return menu };
                                let targets = v.read(cx).targets_for(&id_m);
                                let p = v.read(cx).project.read(cx).project();
                                let shared = widgets::common_value(&targets, |t| p.item(t).and_then(|i| i.label.clone()));
                                let check = widgets::MenuCheck::from_shared(shared.as_ref());
                                let w_none = weak_m.clone();
                                let id_none = id_m.clone();
                                let mut menu = menu.item(
                                    PopupMenuItem::new(none_text.clone())
                                        .checked(check == widgets::MenuCheck::Selected(None))
                                        .on_click(move |_, _, cx| {
                                            let _ = w_none.update(cx, |v, cx| {
                                                v.apply_meta(&id_none, MetaChange::Label(None), cx)
                                            });
                                        }),
                                );
                                for (lid, lname, lcol) in &labels {
                                    let (w_pick, id_pick, val, name_el, col_el) =
                                        (weak_m.clone(), id_m.clone(), lid.clone(), lname.clone(), *lcol);
                                    let is_checked = check == widgets::MenuCheck::Selected(Some(lid.as_str()));
                                    menu = menu.item(
                                        PopupMenuItem::element(move |_, _| {
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .when_some(col_el, |d, col| {
                                                    d.child(div().size(px(8.0)).flex_none().rounded_full().bg(col))
                                                })
                                                .child(name_el.clone())
                                        })
                                        .checked(is_checked)
                                        .on_click(move |_, _, cx| {
                                            let _ = w_pick.update(cx, |v, cx| {
                                                v.apply_meta(&id_pick, MetaChange::Label(Some(val.clone())), cx)
                                            });
                                        }),
                                    );
                                }
                                menu
                            }),
                    )
                    .into_any_element()
            }
            OutlineColumn::Status => {
                let status = status_id.and_then(|s| manifest.status(s));
                let rank = status_id.and_then(|s| manifest.statuses.iter().position(|st| st.id == s));
                let count = manifest.statuses.len();
                let text = status.map(|s| s.name.clone()).unwrap_or_else(|| "—".into());
                let weak_m = weak.clone();
                let id_m = id.clone();
                let statuses: Vec<(String, String)> =
                    manifest.statuses.iter().map(|s| (s.id.clone(), s.name.clone())).collect();
                let none_text = lang.t("outline.none");
                base.px_0().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        widgets::button(SharedString::from(format!("ol-st-{id}")))
                            .ghost()
                            .small()
                            .w_full()
                            .child(
                                // A set status by its stage's figure and name, as on the cards.
                                div().flex_1().min_w_0().flex().child(match rank {
                                    Some(rank) => {
                                        widgets::status_pill(c, text, rank, count, px(12.0)).min_w_0().truncate()
                                    }
                                    None => div().min_w_0().truncate().ui_small().text_color(unset).child(text),
                                }),
                            )
                            .dropdown_menu(move |menu, _, cx| {
                                let Some(v) = weak_m.upgrade() else { return menu };
                                let targets = v.read(cx).targets_for(&id_m);
                                let p = v.read(cx).project.read(cx).project();
                                let shared =
                                    widgets::common_value(&targets, |t| p.item(t).and_then(|i| i.status.clone()));
                                let w_pick = weak_m.clone();
                                let id_pick = id_m.clone();
                                widgets::value_menu(
                                    menu,
                                    &none_text,
                                    &statuses,
                                    widgets::MenuCheck::from_shared(shared.as_ref()),
                                    MetaChange::Status,
                                    move |change, cx| {
                                        let _ = w_pick.update(cx, |v, cx| v.apply_meta(&id_pick, change, cx));
                                    },
                                )
                            }),
                    )
                    .into_any_element()
            }
            OutlineColumn::Keywords => {
                let kws: Vec<(String, gpui_kit::Hsla)> = keyword_ids
                    .iter()
                    .filter_map(|k| {
                        let kw = manifest.keyword(k)?;
                        Some((kw.name.clone(), parse_hex(&kw.color).unwrap_or(c.accent)))
                    })
                    .collect();
                let extra = kws.len().saturating_sub(MAX_KEYWORD_CHIPS);
                let id_kw = id.clone();
                let mut chips = div()
                    .id(SharedString::from(format!("ol-kw-{id}")))
                    .role(Role::Button)
                    .aria_label(lang.t("outline.edit_keywords"))
                    .flex_1()
                    .min_w_0()
                    .h(px(22.0))
                    .px_1()
                    .rounded(px(4.0))
                    .flex()
                    .items_center()
                    .gap_1()
                    .overflow_hidden()
                    .cursor_pointer()
                    .hover(|d| d.bg(c.hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.start_keywords_edit(&id_kw, window, cx);
                    }));
                if kws.is_empty() {
                    chips = chips.child(div().ui_small().text_color(c.muted).child("—"));
                } else {
                    for (ki, (name, col)) in kws.into_iter().take(MAX_KEYWORD_CHIPS).enumerate() {
                        let tip = name.clone();
                        chips = chips.child(
                            div()
                                .id(SharedString::from(format!("ol-kw-chip-{id}-{ki}")))
                                .flex_none()
                                .max_w(px(64.0))
                                .truncate()
                                .px_1p5()
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(col)
                                .bg(col.opacity(0.14))
                                .ui_small()
                                .text_color(c.fg)
                                .tooltip(move |window, cx| widgets::tooltip(tip.clone(), cx).build(window, cx))
                                .child(name),
                        );
                    }
                    if extra > 0 {
                        chips =
                            chips.child(div().flex_none().ui_small().text_color(c.muted).child(format!("+{extra}")));
                    }
                }
                base.child(chips).into_any_element()
            }
            // A folder has no text of its own; it shows what it holds.
            OutlineColumn::Chars if rolled => {
                widgets::strong(base.ui_small().text_color(c.fg))
                    .child(i18n::format_int(row.total_chars))
                    .into_any_element()
            }
            OutlineColumn::Chars => {
                base.ui_small().text_color(c.fg).child(i18n::format_int(row.own_chars)).into_any_element()
            }
            OutlineColumn::TotalChars => {
                base.ui_small().text_color(c.fg).child(i18n::format_int(row.total_chars)).into_any_element()
            }
            OutlineColumn::Target | OutlineColumn::UpperLimit => {
                let part = if *col == OutlineColumn::UpperLimit {
                    if target.is_none() {
                        return base.into_any_element();
                    }
                    TargetPart::UpperLimit
                } else {
                    TargetPart::Goal
                };
                let editing_target = match &self.editing {
                    Some(CellEdit::Field { kind: EditKind::Target(field), anchor, input, .. })
                        if anchor == id && *field == part => Some(input.clone()),
                    _ => None,
                };
                match editing_target {
                    Some(input) => base
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_action(|_: &text_input::Enter, _, _| {})
                        .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_edit(window, cx)))
                        .child(div().w_full().child(Input::new(&input).small().aria_label(lang.t(col.label_key()))))
                        .into_any_element(),
                    None => {
                        let id_t = id.clone();
                        // Without a target of its own, a folder shows its
                        // items' together, in the bold of its count.
                        let summed = (target.is_none() && rolled && row.total_target > 0).then_some(row.total_target);
                        let value = target.and_then(|t| part.value(t)).or(summed);
                        let label = value.map(i18n::format_int).unwrap_or_else(|| "—".into());
                        let key = if part == TargetPart::Goal { "tgt" } else { "limit" };
                        base.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .id(SharedString::from(format!("ol-{key}-{id}")))
                                    .debug_selector(move || format!("outline-{key}").into())
                                    .when(summed.is_some(), widgets::strong)
                                    .role(Role::Button)
                                    .aria_label(label.clone())
                                    .w_full()
                                    // Padded rather than set to a height, so its
                                    // line sits where the cells' beside it do.
                                    .py(px(2.0))
                                    .px_1()
                                    // Moved out by its inset, so the figure
                                    // ends on its header's edge as the counts
                                    // beside it do, and the hover reaches past.
                                    .relative()
                                    .left(px(3.0))
                                    .rounded(px(4.0))
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .cursor_pointer()
                                    .ui_small()
                                    .text_color(if value.is_some() { c.fg } else { unset })
                                    .hover(|d| d.bg(c.hover))
                                    .child(label)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.edit_target(&id_t, part, window, cx);
                                    })),
                            )
                            .into_any_element()
                    }
                }
            }
            OutlineColumn::Progress => {
                let measured = if rolled {
                    target.map(|t| (row.total_chars, t.chars(), t.max_chars())).or_else(|| {
                        (row.total_target > 0).then_some((row.total_chars, row.total_target, None))
                    })
                } else {
                    target.map(|t| (row.own_chars, t.chars(), t.max_chars()))
                };
                if let Some((chars, goal, max)) = measured {
                    let status = TargetStatus::progress(chars, goal, max);
                    let (pct, tone) = (status.percent(), widgets::target_tone(status, c));
                    // A chapter's share is set in weight like its counts.
                    let share = share_slot().ui_small().text_color(tone).child(format!("{pct}%"));
                    // The bar gives way in a narrow column, so the figure
                    // after it always shows whole.
                    base.gap_1p5()
                        .child(div().flex_1().min_w(px(16.0)).max_w(px(64.0)).child(widgets::target_bar(status, None, 5.0, c)))
                        .child(if rolled { widgets::strong(share) } else { share })
                        .into_any_element()
                } else {
                    // Nothing to measure against: the dash the unset cells
                    // beside it show, where the bar would start.
                    base.child(div().ui_small().text_color(unset).child("—")).into_any_element()
                }
            }
            OutlineColumn::IncludeInExport => {
                let id_exp = id.clone();
                base.justify_center()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        Checkbox::new(SharedString::from(format!("ol-exp-{id}")))
                            .checked(include_in_export)
                            .accessibility_label(lang.t("outline.col.include_in_export"))
                            .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                cx.stop_propagation();
                                this.apply_meta(&id_exp, MetaChange::IncludeInExport(*checked), cx);
                            })),
                    )
                    .into_any_element()
            }
            OutlineColumn::Created => {
                let text = created.map(|t| lang.format_timestamp(t)).unwrap_or_default();
                base.child(div().min_w_0().truncate().ui_small().text_color(c.muted).child(text))
                    .into_any_element()
            }
            OutlineColumn::Modified => {
                let text = self.modified.get(id).and_then(|t| *t).map(|t| lang.format_timestamp(t)).unwrap_or_default();
                base.child(div().min_w_0().truncate().ui_small().text_color(c.muted).child(text))
                    .into_any_element()
            }
            OutlineColumn::Custom(field_id) => {
                let Some(field) = manifest.custom_field(field_id) else {
                    return base.into_any_element();
                };
                let val = snap.custom.get(field.id.as_str());
                match &field.kind {
                    CustomFieldKind::Text => {
                        let editing = match &self.editing {
                            Some(CellEdit::Field { kind: EditKind::CustomText(f), anchor, input, .. })
                                if f == &field.id && anchor == id =>
                            {
                                Some(input.clone())
                            }
                            _ => None,
                        };
                        match editing {
                            Some(input) => base
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_action(|_: &text_input::Enter, _, _| {})
                                .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_edit(window, cx)))
                                .child(div().w_full().child(Input::new(&input).small().aria_label(field.name.clone())))
                                .into_any_element(),
                            None => {
                                let (id_c, f_id) = (id.clone(), field.id.clone());
                                let text = match val {
                                    Some(CustomValue::Text(s)) => s.clone(),
                                    _ => "—".into(),
                                };
                                base.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("ol-cf-txt-{}-{id}", field.id)))
                                            .role(Role::Button)
                                            .aria_label(field.name.clone())
                                            .w_full()
                                            .h(px(22.0))
                                            .px_1()
                                            .rounded(px(4.0))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .hover(|d| d.bg(c.hover))
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .truncate()
                                                    .ui_small()
                                                    .text_color(if val.is_some() { c.fg } else { c.muted })
                                                    .child(text),
                                            )
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                this.start_custom_text_edit(&id_c, &f_id, window, cx);
                                            })),
                                    )
                                    .into_any_element()
                            }
                        }
                    }
                    CustomFieldKind::Number => {
                        let editing = match &self.editing {
                            Some(CellEdit::Field { kind: EditKind::CustomNumber(f), anchor, input, .. })
                                if f == &field.id && anchor == id =>
                            {
                                Some(input.clone())
                            }
                            _ => None,
                        };
                        match editing {
                            Some(input) => base
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_action(|_: &text_input::Enter, _, _| {})
                                .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_edit(window, cx)))
                                .child(div().w_full().child(Input::new(&input).small().aria_label(field.name.clone())))
                                .into_any_element(),
                            None => {
                                let (id_c, f_id) = (id.clone(), field.id.clone());
                                let text = match val {
                                    Some(CustomValue::Number(n)) => n.format_grouped(),
                                    _ => "—".into(),
                                };
                                base.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("ol-cf-num-{}-{id}", field.id)))
                                            .role(Role::Button)
                                            .aria_label(field.name.clone())
                                            .w_full()
                                            .h(px(22.0))
                                            .px_1()
                                            .rounded(px(4.0))
                                            .flex()
                                            .items_center()
                                            .justify_end()
                                            .cursor_pointer()
                                            .ui_small()
                                            .text_color(if val.is_some() { c.fg } else { c.muted })
                                            .hover(|d| d.bg(c.hover))
                                            .child(text)
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                this.start_custom_number_edit(&id_c, &f_id, window, cx);
                                            })),
                                    )
                                    .into_any_element()
                            }
                        }
                    }
                    CustomFieldKind::Date => {
                        let (id_c, f_id) = (id.clone(), field.id.clone());
                        let text = match val {
                            Some(CustomValue::Date(d)) => timestamp::format_day(*d),
                            _ => "—".into(),
                        };
                        base.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .id(SharedString::from(format!("ol-cf-date-{}-{id}", field.id)))
                                    .role(Role::Button)
                                    .aria_label(field.name.clone())
                                    .w_full()
                                    .h(px(22.0))
                                    .px_1()
                                    .rounded(px(4.0))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .ui_small()
                                    .text_color(if val.is_some() { c.fg } else { c.muted })
                                    .hover(|d| d.bg(c.hover))
                                    .child(div().min_w_0().truncate().child(text))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.start_custom_date_edit(&id_c, &f_id, window, cx);
                                    })),
                            )
                            .into_any_element()
                    }
                    CustomFieldKind::Checkbox => {
                        let checked = matches!(val, Some(CustomValue::Checkbox(true)));
                        let (id_cb, f_id) = (id.clone(), field.id.clone());
                        base.justify_center()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                Checkbox::new(SharedString::from(format!("ol-cf-cb-{}-{id}", field.id)))
                                    .checked(checked)
                                    .accessibility_label(field.name.clone())
                                    .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                        cx.stop_propagation();
                                        this.apply_meta(
                                            &id_cb,
                                            MetaChange::Custom {
                                                field: f_id.clone(),
                                                value: Some(CustomValue::Checkbox(*checked)),
                                            },
                                            cx,
                                        );
                                    })),
                            )
                            .into_any_element()
                    }
                    CustomFieldKind::Choice(options) => {
                        let chosen = match val {
                            Some(CustomValue::Choice(opt_id)) => field.option(opt_id),
                            _ => None,
                        };
                        let dot = chosen.and_then(|o| o.color.as_deref()).and_then(parse_hex);
                        let text = chosen.map(|o| o.name.clone()).unwrap_or_else(|| "—".into());
                        let weak_m = weak.clone();
                        let id_m = id.clone();
                        let f_id = field.id.clone();
                        let opts: Vec<(String, String, Option<gpui_kit::Hsla>)> = options
                            .iter()
                            .map(|o| (o.id.clone(), o.name.clone(), o.color.as_deref().and_then(parse_hex)))
                            .collect();
                        let none_text = lang.t("outline.none");
                        base.px_0().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                widgets::button(SharedString::from(format!("ol-cf-ch-{}-{id}", field.id)))
                                    .ghost()
                                    .small()
                                    .w_full()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .when_some(dot, |d, col| {
                                                d.child(div().size(px(8.0)).flex_none().rounded_full().bg(col))
                                            })
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .truncate()
                                                    .ui_small()
                                                    .text_color(if chosen.is_some() { c.fg } else { c.muted })
                                                    .child(text),
                                            ),
                                    )
                                    .dropdown_menu(move |menu, _, cx| {
                                        let Some(v) = weak_m.upgrade() else { return menu };
                                        let targets = v.read(cx).targets_for(&id_m);
                                        let p = v.read(cx).project.read(cx).project();
                                        let shared = p.manifest().custom_field(&f_id).and_then(|f| {
                                            widgets::common_value(&targets, |t| {
                                                match p.item(t).and_then(|i| i.custom_value(f)) {
                                                    Some(CustomValue::Choice(opt)) => Some(opt),
                                                    _ => None,
                                                }
                                            })
                                        });
                                        let w_pick = weak_m.clone();
                                        let id_pick = id_m.clone();
                                        let f_pick = f_id.clone();
                                        widgets::choice_menu(
                                            menu,
                                            &none_text,
                                            &opts,
                                            widgets::MenuCheck::from_shared(shared.as_ref()),
                                            move |opt_id, cx| {
                                                let _ = w_pick.update(cx, |v, cx| {
                                                    v.apply_meta(
                                                        &id_pick,
                                                        MetaChange::Custom {
                                                            field: f_pick.clone(),
                                                            value: opt_id.map(CustomValue::Choice),
                                                        },
                                                        cx,
                                                    )
                                                });
                                            },
                                        )
                                    }),
                            )
                            .into_any_element()
                    }
                }
            }
        }
    }

    fn render_keywords_popover(&self, c: &Chrome, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Some(CellEdit::Field { kind: EditKind::Keywords, targets, anchor, input, .. }) = &self.editing else {
            return None;
        };
        let lang = cx.lang();
        let p = self.project.read(cx).project();
        let manifest = p.manifest().clone();
        let heading = if targets.len() > 1 {
            format!(
                "{} ({})",
                lang.t("outline.edit_keywords"),
                lang.t_args("outline.n_selected", &[("n", &i18n::format_int(targets.len()))])
            )
        } else {
            let title = p.item(anchor).map(|it| display_title(it, lang)).unwrap_or_default();
            format!("{} — {title}", lang.t("outline.edit_keywords"))
        };

        let mut list = div().id("outline-kw-list").flex().flex_col().gap_0p5().max_h(px(220.0)).overflow_y_scroll();
        if manifest.keywords.is_empty() {
            list = list.child(div().px_2().py_1().ui_body().text_color(c.muted).child(lang.t("outline.none")));
        } else {
            for kw in &manifest.keywords {
                let have = targets
                    .iter()
                    .filter(|id| p.item(id).is_some_and(|it| it.keywords.iter().any(|k| k == &kw.id)))
                    .count();
                let all_have = !targets.is_empty() && have == targets.len();
                let mixed = have > 0 && have < targets.len();
                let color = parse_hex(&kw.color).unwrap_or(c.accent);
                let kw_id = kw.id.clone();
                let mark = if all_have {
                    Some(Icon::new(IconName::Check).small().text_color(c.accent_text))
                } else if mixed {
                    Some(Icon::new(IconName::Minus).small().text_color(c.muted))
                } else {
                    None
                };
                list = list.child(
                    div()
                        .id(SharedString::from(format!("ol-kw-opt-{}", kw.id)))
                        .role(Role::Button)
                        .aria_label(kw.name.clone())
                        .px_2()
                        .py_1()
                        .rounded(px(4.0))
                        .flex()
                        .items_center()
                        .gap_2()
                        .ui_body()
                        .cursor_pointer()
                        .hover(|d| d.bg(c.hover))
                        .child(
                            div()
                                .size(px(14.0))
                                .flex_none()
                                .rounded(px(3.0))
                                .border_1()
                                .border_color(if all_have || mixed { c.accent } else { c.border })
                                .flex()
                                .items_center()
                                .justify_center()
                                .children(mark),
                        )
                        .child(widgets::keyword_mark(color, px(8.0)))
                        .child(div().flex_1().min_w_0().truncate().child(kw.name.clone()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_keyword_in_editor(&kw_id, cx);
                        })),
                );
            }
        }

        let panel = div()
            .id("outline-keywords-popover")
            .w(px(280.0))
            .rounded(px(8.0))
            .bg(c.bg)
            .border_1()
            .border_color(c.border)
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_action(|_: &text_input::Enter, _, _| {})
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_edit(window, cx)))
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(c.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div().min_w_0().truncate().ui_small().font_weight(gpui_kit::FontWeight::MEDIUM).child(heading),
                    )
                    .child(
                        widgets::button("ol-kw-close")
                            .ghost()
                            .small()
                            .icon(IconName::Close)
                            .on_click(cx.listener(|this, _, window, cx| this.cancel_edit(window, cx))),
                    ),
            )
            .child(div().p_2().child(list))
            .child(
                div()
                    .p_2()
                    .border_t_1()
                    .border_color(c.border)
                    .child(Input::new(input).small().aria_label(lang.t("outline.add_keyword"))),
            );

        let weak = cx.entity().downgrade();
        Some(
            widgets::modal(
                "outline-kw-backdrop",
                56.0,
                true,
                false,
                move |_, window, cx| {
                    let _ = weak.update(cx, |v, cx| v.cancel_edit(window, cx));
                },
                panel,
            )
            .into_any_element(),
        )
    }

    fn render_date_popover(&self, c: &Chrome, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Some(CellEdit::Field {
            kind: EditKind::CustomDate { field, month: (year, month) }, targets, anchor, input, ..
        }) = &self.editing
        else {
            return None;
        };
        let lang = cx.lang();
        let p = self.project.read(cx).project();
        let cf = p.manifest().custom_field(field)?;
        let heading = if targets.len() > 1 {
            format!(
                "{} ({})",
                cf.name,
                lang.t_args("outline.n_selected", &[("n", &i18n::format_int(targets.len()))])
            )
        } else {
            let title = p.item(anchor).map(|it| display_title(it, lang)).unwrap_or_default();
            format!("{} — {title}", cf.name)
        };
        let selected_day = widgets::common_value(targets, |t| match p.item(t).and_then(|it| it.custom_value(cf)) {
            Some(CustomValue::Date(d)) => Some(d),
            _ => None,
        })
        .flatten();
        let today = Timestamp::local_day().0;
        let weak_shift = cx.entity().downgrade();
        let weak_pick = cx.entity().downgrade();
        let weak_clear = cx.entity().downgrade();
        let calendar = widgets::date_picker_panel(
            format!("ol-cf-dp-{field}"),
            widgets::DatePickerView {
                year: *year,
                month: *month,
                selected: selected_day,
                today,
            },
            lang,
            c,
            move |delta, _, cx| {
                let _ = weak_shift.update(cx, |v, cx| v.shift_custom_date_month(delta, cx));
            },
            move |day, window, cx| {
                let _ = weak_pick.update(cx, |v, cx| v.pick_custom_date(Some(day), window, cx));
            },
            move |window, cx| {
                let _ = weak_clear.update(cx, |v, cx| v.pick_custom_date(None, window, cx));
            },
        );
        let panel = div()
            .id("outline-date-popover")
            .w(px(260.0))
            .rounded(px(8.0))
            .bg(c.bg)
            .border_1()
            .border_color(c.border)
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_action(|_: &text_input::Enter, _, _| {})
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_edit(window, cx)))
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(c.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div().min_w_0().truncate().ui_small().font_weight(gpui_kit::FontWeight::MEDIUM).child(heading),
                    )
                    .child(
                        widgets::button("ol-date-close")
                            .ghost()
                            .small()
                            .icon(IconName::Close)
                            .on_click(cx.listener(|this, _, window, cx| this.cancel_edit(window, cx))),
                    ),
            )
            .child(div().p_2().pb_0().child(Input::new(input).small().aria_label(cf.name.clone())))
            .child(div().p_2().child(calendar));

        let weak = cx.entity().downgrade();
        Some(
            widgets::modal(
                "outline-date-backdrop",
                56.0,
                true,
                false,
                move |_, window, cx| {
                    let _ = weak.update(cx, |v, cx| v.cancel_edit(window, cx));
                },
                panel,
            )
            .into_any_element(),
        )
    }
}

/// The slot a progress percentage is set in after its bar: right-aligned
/// and wide enough for "100%", so the column's digits line up.
fn share_slot() -> gpui_kit::Div {
    div().flex_none().min_w(px(32.0)).text_right()
}

fn row_context_menu(
    view: &WeakEntity<OutlineView>,
    id: &ItemId,
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(v) = view.upgrade() else { return menu };
    let lang = cx.lang();
    let targets = v.read(cx).targets_for(id);
    let row_info = v.read(cx).projection.rows.iter().find(|r| r.id == *id).cloned();
    let project = v.read(cx).project.clone();
    let p = project.read(cx).project();
    if p.item(id).is_none() {
        return menu;
    }
    let manifest = p.manifest().clone();
    let label_now = widgets::common_value(&targets, |t| p.item(t).and_then(|i| i.label.clone()));
    let status_now = widgets::common_value(&targets, |t| p.item(t).and_then(|i| i.status.clone()));
    let any_target = targets.iter().any(|t| p.item(t).is_some_and(|i| i.target.is_some()));

    let (id_open, id_other, id_rename, id_kw, id_clear) =
        (id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
    let mut menu = menu
        .item(widgets::menu_item(lang.t("cmd.outline_open"), "ruqoku::OutlineOpen", cx).on_click(act(
            view,
            move |_, _, cx| cx.emit(OutlineEvent::OpenItem(id_open.clone())),
        )))
        .item(
            PopupMenuItem::new(lang.t("outline.open_other_pane"))
                .on_click(act(view, move |_, _, cx| cx.emit(OutlineEvent::OpenInOther(id_other.clone())))),
        );

    if let Some(r) = row_info
        && r.has_children
        && v.read(cx).filter.is_none()
    {
        let id_tw = id.clone();
        let key = if r.expanded { "outline.collapse" } else { "outline.expand" };
        menu = menu.item(PopupMenuItem::new(lang.t(key)).on_click(act(view, move |v, _, cx| {
            v.toggle_expanded(&id_tw, cx);
        })));
    }

    menu = menu.separator();

    if !p.is_fixed_root(id) {
        let synopsis = id.clone();
        menu = menu.item(widgets::menu_item(lang.t("cmd.outline_rename"), "ruqoku::OutlineRename", cx).on_click(act(
            view,
            move |v, w, cx| v.start_title_edit(&id_rename, w, cx),
        )));
        menu = menu.item(
            widgets::menu_item(lang.t("cmd.outline_edit_synopsis"), "ruqoku::OutlineEditSynopsis", cx)
                .on_click(act(view, move |v, w, cx| v.edit_synopsis(&synopsis, w, cx))),
        );
    }

    let (view_meta, anchor_meta) = (view.clone(), id.clone());
    let pick = move |change: MetaChange, cx: &mut App| {
        let _ = view_meta.update(cx, |v, cx| v.apply_meta(&anchor_meta, change, cx));
    };
    let none = lang.t("outline.none");
    let (pick1, none1) = (pick.clone(), none.clone());
    let labels: Vec<_> = manifest.labels.iter().map(|l| (l.id.clone(), l.name.clone())).collect();
    menu = menu.submenu(column_title(&OutlineColumn::Label, &manifest, lang), window, cx, move |m, _, _| {
        widgets::value_menu(
            m,
            &none1,
            &labels,
            widgets::MenuCheck::from_shared(label_now.as_ref()),
            MetaChange::Label,
            pick1.clone(),
        )
    });
    let statuses: Vec<_> = manifest.statuses.iter().map(|s| (s.id.clone(), s.name.clone())).collect();
    menu = menu.submenu(column_title(&OutlineColumn::Status, &manifest, lang), window, cx, move |m, _, _| {
        widgets::value_menu(
            m,
            &none,
            &statuses,
            widgets::MenuCheck::from_shared(status_now.as_ref()),
            MetaChange::Status,
            pick.clone(),
        )
    });
    menu = menu.item(
        PopupMenuItem::new(lang.t("outline.edit_keywords"))
            .on_click(act(view, move |v, w, cx| v.start_keywords_edit(&id_kw, w, cx))),
    );
    if any_target {
        menu = menu.item(
            PopupMenuItem::new(lang.t("outline.clear_target"))
                .on_click(act(view, move |v, _, cx| v.apply_meta(&id_clear, MetaChange::Target(None), cx))),
        );
    }

    if v.read(cx).manual_collection_id(cx).is_some() {
        let ids_remove = targets.clone();
        menu = menu.separator().item(
            PopupMenuItem::new(lang.t("collection.remove_member"))
                .on_click(act(view, move |v, _, cx| v.remove_from_collection(&ids_remove, cx))),
        );
    }

    let ids_trash = targets;
    menu.separator().item(
        widgets::menu_item(lang.t("cmd.outline_trash"), "ruqoku::OutlineTrash", cx)
            .on_click(act(view, move |v, _, cx| v.trash(&ids_trash, cx))),
    )
}

impl Render for OutlineView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.rebuild_projection(cx);
        if self.scroll.0.borrow().base_handle.bounds().size.height.as_f32() > 0.0
            && let Some(y) = self.pending_scroll.take()
        {
            self.scroll.0.borrow().base_handle.set_offset(point(px(0.0), px(y)));
        }

        let lang = cx.lang();
        let c = chrome(cx);
        let visible = self.laid_out_columns(self.project.read(cx).project().manifest());
        let total_width = visible.iter().map(|s| s.width).sum::<f32>().max(1.0);
        let row_count = self.projection.rows.len();

        let sorted_banner = self.sort.as_ref().map(|s| {
            let manifest = self.project.read(cx).project().manifest();
            let col_name = column_title(&s.column, manifest, lang);
            let msg = lang.t_args("outline.sorted_banner", &[("col", &col_name)]);
            div()
                .id("outline-sorted-banner")
                .h(px(widgets::SLIM_BAND))
                .px_3()
                .flex_none()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .bg(c.accent.opacity(0.1))
                .border_b_1()
                .border_color(c.border)
                .ui_small()
                .text_color(c.fg)
                .child(div().min_w_0().truncate().child(msg))
                .child(
                    widgets::button("outline-restore-order")
                        .ghost()
                        .small()
                        .label(lang.t("outline.restore_order"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.clear_sort(cx);
                            this.focus.focus(window, cx);
                        })),
                )
        });

        let header = self.render_header(&visible, &c, cx);
        let footer = self.render_footer(&visible, &c, cx);

        let mut list = uniform_list(
            "outline-rows",
            row_count,
            cx.processor(|this, range: Range<usize>, _, cx| this.render_rows(range, cx)),
        )
        .track_scroll(&self.scroll)
        .size_full();
        list.style().restrict_scroll_to_axis = Some(true);

        let empty_hint = (row_count == 0).then(|| {
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .ui_body()
                .text_color(c.muted)
                .child(lang.t(if self.filter.is_some() { "board.filter_none" } else { "outline.empty" }))
        });

        let dragging = cx.has_active_drag();
        let can_drop_end = self.can_reorder_rows(cx)
            && (self.projection.reorder_parent.is_some() || self.manual_collection_id(cx).is_some());
        let list_end_bar = (dragging && self.drop == Some(OutlineDrop::ListEnd) && can_drop_end)
            .then(|| div().absolute().left_0().right_0().bottom_0().h(px(2.0)).bg(c.accent));

        // The rows take only their own height, so the totals sit under the
        // last of them as the table's foot, and stay in view at the pane's
        // foot once the rows outgrow it.
        let row_h = self.row_height();
        let body = div()
            .id("outline-body")
            .relative()
            .min_h_0()
            .w_full()
            .map(|d| if row_count == 0 { d.flex_1() } else { d.flex_initial().flex_basis(px(row_count as f32 * row_h)) })
            .child(list)
            .children(empty_hint)
            .children(list_end_bar);
        // The rows, their totals and the page below them, which takes drops
        // at the list's end as the space under the last row did.
        let mut rows_and_totals =
            div().id("outline-rows-and-totals").flex_1().min_h_0().w_full().flex().flex_col().child(body).child(footer);
        if row_count > 0 {
            rows_and_totals = rows_and_totals.child(div().flex_1());
        }

        if can_drop_end {
            rows_and_totals = rows_and_totals
                .on_drag_move(cx.listener(|this, ev: &DragMoveEvent<DraggedItems>, _, cx| {
                    if !ev.bounds.contains(&ev.event.position) {
                        return;
                    }
                    let content_h = this.projection.rows.len() as f32 * this.row_height();
                    let scroll_y = -this.scroll_y();
                    let rel_y = (ev.event.position.y - ev.bounds.top()).as_f32() + scroll_y;
                    if rel_y >= content_h {
                        let next = Some(OutlineDrop::ListEnd);
                        if this.drop != next {
                            this.drop = next;
                            cx.notify();
                        }
                    }
                }))
                .on_drop(cx.listener(|this, d: &DraggedItems, _, cx| {
                    cx.stop_propagation();
                    match this.drop.clone() {
                        Some(OutlineDrop::ListEnd) => this.drop_items(None, &d.items, cx),
                        Some(OutlineDrop::OnRow(t, at)) => this.drop_items(Some((&t, at)), &d.items, cx),
                        None => cx.notify(),
                    }
                }));
        }

        let table = div()
            .min_w_full()
            .w(px(total_width))
            .h_full()
            .flex()
            .flex_col()
            .on_drag_move(cx.listener(|this, ev: &DragMoveEvent<ResizeOutlineColumn>, _, cx| {
                let drag = ev.drag(cx);
                if drag.view != cx.entity_id() {
                    return;
                }
                let start_x = *this.resize_start_x.get_or_insert(ev.event.position.x.as_f32());
                let delta = ev.event.position.x.as_f32() - start_x;
                this.set_column_width(drag.column.clone(), (drag.start_width + delta).round(), cx);
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, _| {
                this.resize_start_x = None;
            }))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, _| {
                this.resize_start_x = None;
            }))
            .child(header)
            .child(rows_and_totals);

        let popover = self.render_keywords_popover(&c, cx).or_else(|| self.render_date_popover(&c, cx));
        let is_editing = self.editing.is_some();

        div()
            .id("outline-view")
            .role(Role::Tree)
            .aria_label(lang.t("pane.view_outline"))
            .when(!is_editing, |d| d.key_context(OUTLINE))
            .track_focus(&self.focus)
            .capture_action(cx.listener(|this, _: &text_input::MoveUp, w, cx| this.step_edit(-1, w, cx)))
            .capture_action(cx.listener(|this, _: &text_input::MoveDown, w, cx| this.step_edit(1, w, cx)))
            .on_action(cx.listener(|this, _: &OutlineUp, _, cx| this.step(-1, false, cx)))
            .on_action(cx.listener(|this, _: &OutlineDown, _, cx| this.step(1, false, cx)))
            .on_action(cx.listener(|this, _: &OutlineSelectUp, _, cx| this.step(-1, true, cx)))
            .on_action(cx.listener(|this, _: &OutlineSelectDown, _, cx| this.step(1, true, cx)))
            .on_action(cx.listener(|this, _: &OutlineExpand, _, cx| this.expand_action(cx)))
            .on_action(cx.listener(|this, _: &OutlineCollapse, _, cx| this.collapse_action(cx)))
            .on_action(cx.listener(|this, _: &OutlineOpen, _, cx| this.open_selected(cx)))
            .on_action(cx.listener(|this, _: &OutlineRename, window, cx| {
                if let Some(id) = this.active_row() {
                    this.start_title_edit(&id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OutlineEditSynopsis, window, cx| {
                if let Some(id) = this.active_row() {
                    this.edit_synopsis(&id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OutlineTrash, _, cx| this.trash_selected(cx)))
            .on_action(cx.listener(|this, _: &OutlineUndo, _, cx| this.undo(false, cx)))
            .on_action(cx.listener(|this, _: &OutlineRedo, _, cx| this.undo(true, cx)))
            .on_action(cx.listener(|this, _: &OutlineSelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &OutlineExpandAll, _, cx| this.expand_all(cx)))
            .on_action(cx.listener(|this, _: &OutlineCollapseAll, _, cx| this.collapse_all(cx)))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(c.bg)
            .child({
                let (width, view) = (self.width.clone(), cx.entity_id());
                canvas(
                    move |bounds, window, _| {
                        let w = bounds.size.width.as_f32();
                        if (w - width.get()).abs() >= 1.0 {
                            width.set(w);
                            // Measured mid-draw: the header and footer were
                            // already laid out with the old width.
                            window.on_next_frame(move |_, cx| cx.notify(view));
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
            })
            .children(sorted_banner)
            .child(
                div()
                    .id("outline-hscroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .track_scroll(&self.h_scroll)
                    .child(table),
            )
            .children(popover)
    }
}
