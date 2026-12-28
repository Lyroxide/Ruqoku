use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{self as text_input, Escape, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, Bounds, ClickEvent, Context, Div, DragMoveEvent, Empty, Entity, EntityId, EventEmitter,
    FocusHandle, Focusable, Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement,
    Pixels, Point, Render, Role, ScrollHandle, ScrollStrategy, SharedString, Stateful, StatefulInteractiveElement,
    Styled, Subscription, UniformListScrollHandle, WeakEntity, Window, anchored, deferred, div, point,
    prelude::*, px, uniform_list,
};

use ruqoku_core::collections::{CollectionKind, CollectionRef, Subject};
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::outline::{
    ColumnSpec, OutlineColumn, OutlineConfig, OutlineProjection, OutlineRow, OutlineSort, OutlineTotals, RowMetrics,
    SortDirection, build_flat_projection, build_projection, filtered_rows,
};
use ruqoku_core::project::{
    CustomFieldKind, CustomFieldType, CustomValue, DropAt, Item, ItemId, ItemKind, Manifest, MetaChange, Place,
    Project, StoreError, TextKind, display_title,
};
use ruqoku_core::search::BoardFilter;
use ruqoku_core::targets::{DocumentTarget, TargetStatus};
use ruqoku_core::text::{graphemes, is_whitespace_cluster};
use ruqoku_core::timestamp::{self, Day, Timestamp};
use ruqoku_editor::keymap::context::OUTLINE;
use ruqoku_editor::{EditorConfig, Translate, Typeface, Typeset};

use crate::actions::*;
use crate::notices::Notices;
use crate::popup::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use crate::project::{ProjectEvent, ProjectModel};
use crate::scale::TypeScale;
use crate::theme::{Chrome, chrome, parse_hex};
use crate::toolbar::fit::Ruler;
use crate::tree::DraggedItems;
use crate::widgets::{self, HoverPill, act};

// Each of these ends in a hairline, and is odd so the space inside it is
// even: the middle then falls on a whole pixel, where icons and text snap
// level.
const ROW_HEIGHT_COMPACT: f32 = 39.0;
const ROW_HEIGHT_SYNOPSIS: f32 = 59.0;
const HEADER_HEIGHT: f32 = 35.0;
const FOOTER_HEIGHT: f32 = 39.0;
// The title's line and the synopsis's under it: whole pixels, and even
// together, so centred in a row they start on a whole pixel.
const TITLE_LINE: f32 = 22.0;
const SYNOPSIS_LINE: f32 = 20.0;
const CELL: f32 = 12.0;
const INDENT: f32 = 22.0;
const TWIST: f32 = 16.0;
const MAX_KEYWORDS: usize = 3;
const POPOVER: f32 = 320.0;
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
        original: ColumnValues,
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

#[derive(PartialEq)]
enum ColumnValues {
    Titles(Vec<String>),
    Targets(Vec<Option<DocumentTarget>>),
    Custom(Vec<Option<CustomValue>>),
    Keywords,
}

impl EditKind {
    fn values(&self, p: &Project, targets: &[ItemId]) -> Option<ColumnValues> {
        let items = targets.iter().filter_map(|id| p.item(id));
        Some(match self {
            Self::Title => {
                ColumnValues::Titles(items.filter(|it| !p.in_trash(&it.id)).map(|it| it.title.clone()).collect())
            }
            Self::Target(_) => ColumnValues::Targets(items.map(|it| it.target).collect()),
            Self::Keywords => ColumnValues::Keywords,
            _ => {
                let (id, t) = self.custom()?;
                let field = p.manifest().custom_field(id).filter(|f| f.kind.field_type() == t)?;
                ColumnValues::Custom(items.map(|it| it.custom_value(field)).collect())
            }
        })
    }

    fn change(&self, initial: &str, raw: &str, enter: bool) -> Option<MetaChange> {
        let typed = if matches!(self, Self::CustomText(_)) { raw } else { raw.trim() };
        let initial = if matches!(self, Self::Title) { initial.trim() } else { initial };
        if !enter && typed == initial {
            return None;
        }
        Some(match self {
            Self::Title => MetaChange::Title(typed.to_owned()),
            Self::Target(part) => {
                let n = widgets::typed_count(typed)?;
                match part {
                    TargetPart::Goal => MetaChange::TargetChars(n),
                    TargetPart::UpperLimit => MetaChange::TargetMax((n != 0).then_some(n)),
                }
            }
            Self::Keywords => return None,
            _ => {
                let (field, t) = self.custom()?;
                MetaChange::Custom { field: field.to_owned(), value: widgets::parse_custom_input(t, typed)? }
            }
        })
    }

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
            .px(px(CELL))
            .h(px(HEADER_HEIGHT - 5.0))
            .flex()
            .items_center()
            .ui_small()
            .map(|d| widgets::lifted(d, &c))
            .child(self.label.clone())
    }
}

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
    project: &'a Project,
    weak: &'a WeakEntity<OutlineView>,
    c: &'a Chrome,
    lang: Lang,
}

pub(crate) fn column_title(col: &OutlineColumn, manifest: &Manifest, lang: Lang) -> String {
    match col {
        OutlineColumn::Label => manifest.label_title.clone(),
        OutlineColumn::Status => manifest.status_title.clone(),
        OutlineColumn::Custom(id) => manifest.custom_field(id).map(|f| f.name.clone()).unwrap_or_default(),
        _ => lang.t(col.label_key()),
    }
}

fn single_line_synopsis(raw: &str) -> String {
    let mut after_space = false;
    let mut line = graphemes(raw.trim()).filter_map(|(_, g)| {
        let space = is_whitespace_cluster(g);
        let skip = space && after_space;
        after_space = space;
        (!skip).then_some(if space { " " } else { g })
    });
    let mut out = line.by_ref().take(SYNOPSIS_MAX_CHARS).collect::<String>();
    if line.next().is_some() {
        out.push('…');
    }
    out
}

#[test]
fn the_synopsis_preview_shortens_one_line_without_cutting_a_sound_mark() {
    assert_eq!(single_line_synopsis("  一\n\t　　二　"), "一 二");
    let end = "カ\u{3099}".repeat(SYNOPSIS_MAX_CHARS);
    assert_eq!(single_line_synopsis(&format!("{end}　")), end);
    assert_eq!(single_line_synopsis(&format!("{end}次")), format!("{end}…"));
}

const TITLE_SHARE: f32 = 0.46;

fn fit_columns(cols: &mut [ColumnSpec], room: f32, resized: Option<&OutlineColumn>) {
    let mut spare = (room - cols.iter().map(|s| s.width).sum::<f32>()).floor();
    if spare <= 0.0 {
        return;
    }
    let fixed = cols.iter().position(|s| Some(&s.column) == resized).map_or(0, |i| i + 1);
    let flexible = &mut cols[fixed..];
    if let Some(title) = flexible.iter_mut().find(|s| s.column == OutlineColumn::Title) {
        let share = (room * TITLE_SHARE).min(title.column.max_width()).floor();
        let grown = (title.width + spare).min(title.width.max(share));
        spare -= grown - title.width;
        title.width = grown;
    }
    let others = flexible.iter().filter(|s| s.column != OutlineColumn::Title).count();
    if others > 0 {
        let share = (spare / others as f32).floor();
        for s in flexible.iter_mut().filter(|s| s.column != OutlineColumn::Title) {
            s.width = (s.width + share).min(s.column.max_width());
        }
    }
}

#[test]
fn resizing_a_column_preserves_its_left_edge_and_drawn_width() {
    use OutlineColumn::*;
    let mut cols = [Title, Label, Status].map(ColumnSpec::default_for);
    fit_columns(&mut cols, 1100.0, None);
    let left = cols[0].width;
    let target = cols[1].width - 40.0;
    cols[1].width = target;
    fit_columns(&mut cols, 1100.0, Some(&Label));
    assert_eq!((cols[0].width, cols[1].width), (left, target));
    assert_eq!(cols.iter().map(|c| c.width).sum::<f32>(), 1100.0);
}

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
    selection: Vec<ItemId>,
    cursor: Option<ItemId>,
    anchor: Option<ItemId>,
    editing: Option<CellEdit>,
    synopses: HashMap<ItemId, String>,
    loading_synopses: HashSet<ItemId>,
    drop: Option<OutlineDrop>,
    resize_start_x: Option<f32>,
    resized: Option<OutlineColumn>,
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subs = vec![
            cx.observe(&project, |this: &mut Self, _, cx| {
                this.reproject(cx);
                cx.notify();
            }),
            cx.subscribe_in(&project, window, |this: &mut Self, _, ev: &ProjectEvent, window, cx| {
                this.on_project_event(ev, window, cx);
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
            selection: Vec::new(),
            cursor: None,
            anchor: None,
            editing: None,
            synopses: HashMap::new(),
            loading_synopses: HashSet::new(),
            drop: None,
            resize_start_x: None,
            resized: None,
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
            self.reproject(cx);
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

    fn laid_out_columns(&self, window: &Window, cx: &App) -> Vec<ColumnSpec> {
        let manifest = self.project.read(cx).project().manifest();
        let mut cols = self.config.visible_columns_for(&manifest.custom_fields);
        let totals = &self.projection.totals;
        let ruler = Ruler::new(window, cx);
        for spec in &mut cols {
            let value = match spec.column {
                OutlineColumn::Target => totals.total_target,
                OutlineColumn::UpperLimit => totals.largest_limit as u128,
                OutlineColumn::Chars | OutlineColumn::TotalChars => totals.total_chars as u128,
                _ => continue,
            };
            spec.width = spec.width.max(ruler.word(&i18n::format_total(value)) + 2.0 * CELL);
        }
        fit_columns(&mut cols, self.width.get(), self.resized.as_ref());
        cols
    }

    pub fn config(&self) -> &OutlineConfig {
        &self.config
    }

    pub fn set_config(&mut self, config: OutlineConfig, cx: &mut Context<Self>) {
        let clean = self.sanitized_config(&config, cx);
        if self.config != clean {
            self.resized = None;
            self.config = clean;
            self.load_all_synopses(cx);
            cx.notify();
        }
    }

    fn mutate_config(&mut self, f: impl FnOnce(&mut OutlineConfig), cx: &mut Context<Self>) {
        let mut next = self.sanitized_config(&self.config, cx);
        f(&mut next);
        next = self.sanitized_config(&next, cx);
        if next != self.config {
            let show_synopses = next.show_synopsis && !self.config.show_synopsis;
            self.config = next.clone();
            if show_synopses {
                self.load_all_synopses(cx);
            }
            cx.emit(OutlineEvent::ConfigChanged(next));
            cx.notify();
        }
    }

    pub fn toggle_column(&mut self, col: OutlineColumn, cx: &mut Context<Self>) {
        self.mutate_config(|c| c.toggle_column(col), cx);
    }

    pub fn set_column_width(&mut self, col: OutlineColumn, width: f32, window: &Window, cx: &mut Context<Self>) {
        let drawn = self.laid_out_columns(window, cx);
        self.resized = Some(col.clone());
        self.mutate_config(
            |c| {
                for preceding in drawn.into_iter().take_while(|s| s.column != col) {
                    c.set_width(preceding.column, preceding.width);
                }
                c.set_width(col, width);
            },
            cx,
        );
        cx.notify();
    }

    pub fn move_column(&mut self, from: OutlineColumn, to: OutlineColumn, cx: &mut Context<Self>) {
        self.mutate_config(|c| c.move_column(from, to), cx);
    }

    pub fn set_show_synopsis(&mut self, show: bool, cx: &mut Context<Self>) {
        self.mutate_config(|c| c.show_synopsis = show, cx);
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
        self.resized = None;
        self.mutate_config(|c| c.reset(), cx);
        cx.notify();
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
                self.reproject(cx);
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
        self.reproject(cx);
        cx.notify();
    }

    pub fn clear_sort(&mut self, cx: &mut Context<Self>) {
        if self.sort.take().is_some() {
            self.reproject(cx);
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
        self.reproject(cx);
        if collapsing && self.selection.is_empty() && self.projection.rows.iter().any(|r| r.id == *id) {
            self.select_only(id, cx);
        }
        cx.notify();
    }

    pub fn expand_all(&mut self, cx: &mut Context<Self>) {
        if self.filter.is_none() && !self.collapsed.is_empty() {
            self.collapsed.clear();
            self.reproject(cx);
            cx.notify();
        }
    }

    pub fn collapse_all(&mut self, cx: &mut Context<Self>) {
        if self.filter.is_some() {
            return;
        }
        let before = self.collapsed.len();
        self.collapsed.extend(self.projection.containers.iter().cloned());
        if self.collapsed.len() != before {
            self.reproject(cx);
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

    fn reproject(&mut self, cx: &mut Context<Self>) {
        self.projection_dirty = true;
        self.rebuild_projection(cx);
    }

    fn rebuild_projection(&mut self, cx: &mut Context<Self>) {
        let rev = self.project.read(cx).project().revision();
        // Live synopsis saves can change a collection or the Modified sort.
        // Keep the row in place until close, unless the tree itself changed.
        if matches!(self.editing, Some(CellEdit::Synopsis { .. })) && self.projection_rev == Some(rev) {
            return;
        }
        if !self.projection_dirty && self.projection_rev == Some(rev) {
            return;
        }
        let items = match &self.subject {
            Subject::Collection(col) => self.project.update(cx, |m, cx| m.collection_members(col, cx)),
            Subject::Items(ids) => crate::tree::with_descendants(self.project.read(cx).project(), ids),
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

        let counts = self.project.update(cx, |m, cx| {
            let basis = m.project().manifest().primary_count;
            let mut counts = HashMap::new();
            let mut missing = Vec::new();
            for id in &items {
                if m.project().is_document(id) && !m.project().in_trash(id) {
                    match m.counts(id, cx) {
                        Some(c) => {
                            counts.insert(id.clone(), c.primary(basis));
                        }
                        None => missing.push(id.clone()),
                    }
                }
            }
            m.ensure_counted(&missing, cx);
            counts
        });
        let p = self.project.read(cx).project();
        let metrics = |id: &ItemId| RowMetrics {
            chars: counts.get(id).copied().unwrap_or(0),
            modified: self.project.read(cx).modified_time(id),
        };
        self.projection = match &self.subject {
            Subject::Collection(_) => build_flat_projection(p, &items, &metrics, self.sort.as_ref()),
            Subject::Items(subject) => {
                let expanded = HashSet::new();
                let collapsed = if self.filter.is_some() { &expanded } else { &self.collapsed };
                build_projection(p, subject, collapsed, self.sort.clone(), &metrics)
            }
        };
        self.projection_rev = Some(rev);
        self.projection_dirty = false;

        let all_set: HashSet<&ItemId> = self.projection.all_items.iter().collect();
        self.collapsed.retain(|id| all_set.contains(id));
        self.synopses.retain(|id, _| all_set.contains(id));
        self.loading_synopses.retain(|id| all_set.contains(id));
        self.load_all_synopses(cx);
        if let Some(filter) = &mut self.filter {
            filter.expanded = std::mem::take(&mut self.projection.rows);
        }
        self.apply_filter(cx);

        if self.sort.as_ref().is_some_and(|s| s.column == OutlineColumn::Modified) {
            self.project.update(cx, |m, cx| m.load_modified(Some(&self.projection.all_items), cx));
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
        self.loading_synopses.extend(jobs.iter().map(|(id, _)| id.clone()));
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

    fn on_project_event(&mut self, ev: &ProjectEvent, window: &mut Window, cx: &mut Context<Self>) {
        let is_collection = matches!(self.subject, Subject::Collection(_));
        match ev {
            ProjectEvent::PlainChanged(id, TextKind::Synopsis, text) if self.projection.all_items.contains(id) => {
                self.synopses.insert(id.clone(), text.clone());
                if let Some(CellEdit::Synopsis { anchor, input, .. }) = &self.editing
                    && anchor == id
                {
                    if input.read(cx).value().as_ref() != text.as_str() {
                        input.update(cx, |s, cx| s.set_value(text.clone(), window, cx));
                    }
                    self.projection_dirty = true;
                } else if self.filter.is_some() {
                    self.apply_filter(cx);
                }
                cx.notify();
            }
            ProjectEvent::PlainSaved(id) | ProjectEvent::TextChanged(id, _) => {
                if is_collection
                    || self.projection.all_items.contains(id)
                    || self.projection.reorder_parent.as_ref() == Some(id)
                {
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
        widgets::toggle(&mut self.selection, id);
        self.cursor = Some(id.clone());
        self.anchor = Some(id.clone());
        cx.emit(OutlineEvent::SelectionChanged);
        cx.notify();
    }

    pub fn select_range(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        let anchor = self.anchor.get_or_insert_with(|| id.clone()).clone();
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
            self.toggle_expanded(&s, cx);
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
            self.reproject(cx);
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
            Ok(()) => self.reproject(cx),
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
                if this.synopses.get(&item) != Some(&text) && this.project.read(cx).project().item(&item).is_some() {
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
        let Some(original) = kind.values(self.project.read(cx).project(), &targets) else { return };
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
            s.default_value(initial.clone())
        });
        let sub = cx.subscribe_in(&input, window, move |this: &mut Self, input, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } if keywords => this.add_typed_keyword(window, cx),
            InputEvent::PressEnter { .. } => this.commit_edit(true, window, cx),
            InputEvent::Blur if !keywords && !date && !input.read(cx).focus_handle(cx).is_focused(window) => {
                this.commit_edit(false, window, cx);
            }
            InputEvent::Change if date => this.sync_custom_date_month_from_input(cx),
            _ => {}
        });
        widgets::focus_all(&input, window, cx);
        self.editing = Some(CellEdit::Field { targets, anchor: id.clone(), input, initial, original, kind, _sub: sub });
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
            EditKind::CustomText(f) | EditKind::CustomNumber(f) => self.start_custom_edit(&next, &f, window, cx),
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
            targets.iter().all(|id| p.item(id).is_some_and(|it| it.keywords.iter().any(|k| k == kw_id)))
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

    pub fn start_custom_edit(
        &mut self,
        id: &ItemId,
        field_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_edit(false, window, cx);
        let editable = self.batch_non_roots(id, cx);
        let p = self.project.read(cx).project();
        let Some(field) = p.manifest().custom_field(field_id) else { return };
        let value = p.item(id).and_then(|it| it.custom_value(field));
        let (current, day) = match value {
            Some(CustomValue::Text(s)) => (s, None),
            Some(CustomValue::Number(n)) => (n.format_plain(), None),
            Some(CustomValue::Date(d)) => (timestamp::format_day(d), Some(d)),
            _ => (String::new(), None),
        };
        let kind = match field.kind.field_type() {
            CustomFieldType::Text => EditKind::CustomText(field.id.clone()),
            CustomFieldType::Number => EditKind::CustomNumber(field.id.clone()),
            CustomFieldType::Checkbox | CustomFieldType::Choice => return,
            CustomFieldType::Date => {
                let shown = day.unwrap_or_else(|| Timestamp::local_day().0);
                EditKind::CustomDate { field: field.id.clone(), month: (shown.year(), shown.month()) }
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
        if let Some(CellEdit::Field { kind: EditKind::CustomDate { month: (year, month), .. }, .. }) = &mut self.editing
        {
            (*year, *month) = widgets::shift_month(*year, *month, delta);
            cx.notify();
        }
    }

    pub fn pick_custom_date(&mut self, day: Option<Day>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((EditKind::CustomDate { .. }, input)) = self.field_editor() else { return };
        let date = day.map(timestamp::format_day).unwrap_or_default();
        input.update(cx, |s, cx| s.set_value(date, window, cx));
        self.commit_edit(true, window, cx);
    }

    pub fn commit_edit(&mut self, enter: bool, window: &mut Window, cx: &mut Context<Self>) {
        let focused = match self.editing.take() {
            Some(CellEdit::Synopsis { anchor, input, .. }) => {
                self.rebuild_projection(cx);
                if enter {
                    self.scroll_to_row(&anchor);
                }
                input.read(cx).focus_handle(cx).is_focused(window)
            }
            Some(CellEdit::Field { targets, input, initial, original, kind, .. }) => {
                if let Some(change) = kind.change(&initial, &input.read(cx).value(), enter) {
                    if kind.values(self.project.read(cx).project(), &targets) == Some(original) {
                        self.apply_meta_to(&targets, change, cx);
                    } else {
                        self.refused(StoreError::Changed, cx);
                    }
                }
                input.read(cx).focus_handle(cx).is_focused(window)
            }
            None => return,
        };
        if enter || focused {
            self.focus.focus(window, cx);
        }
        cx.notify();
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
                self.reproject(cx);
                self.select_at_or_clear(first_idx, cx);
                let step = self.project.read(cx).project().next_undo();
                self.notices.update(cx, |n, cx| n.undoable(cx.t("tree.trashed"), step, cx));
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    fn undo(&mut self, redo: bool, cx: &mut Context<Self>) {
        match self.project.update(cx, |p, cx| p.undo_tree(redo, cx)) {
            None => {}
            Some(Ok(o)) => {
                self.reproject(cx);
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
        let first_idx = self.projection.rows.iter().position(|r| ids.contains(&r.id));
        match self.project.update(cx, |p, cx| p.remove_from_collection(&col_id, ids, cx)) {
            Ok(_) => {
                self.reproject(cx);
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
        let moved = if let Some(col_id) = self.manual_collection_id(cx) {
            self.project.update(cx, |p, cx| p.drop_in_collection(&col_id, target, items, cx))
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
                self.reproject(cx);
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
            self.commit_edit(false, window, cx);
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

    fn render_header(&self, visible: &[ColumnSpec], c: &Chrome, cx: &Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let manifest = self.project.read(cx).project().manifest();
        let view_id = cx.entity_id();
        let accent = c.accent;
        let mut row = div()
            .id("outline-header")
            .h(px(HEADER_HEIGHT))
            .flex_none()
            .w_full()
            .flex()
            .items_center()
            .border_b_1()
            .border_color(c.border)
            .bg(c.sidebar)
            .ui_small()
            .text_color(c.muted);

        for spec in visible {
            let col = &spec.column;
            let key = format!("{col:?}");
            let width = spec.width;
            let title = column_title(col, manifest, lang);
            let sort_icon = self.sort.as_ref().filter(|s| &s.column == col).map(|s| match s.direction {
                SortDirection::Ascending => IconName::ArrowUp,
                SortDirection::Descending => IconName::ArrowDown,
            });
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
                .hover(|d| d.border_r_2().border_color(c.field_edge))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.resize_start_x = Some(ev.position.x.as_f32());
                    }),
                )
                .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    if ev.click_count() >= 2 {
                        let def_w =
                            col_dbl.default_width_for(&this.project.read(cx).project().manifest().custom_fields);
                        this.set_column_width(col_dbl.clone(), def_w, window, cx);
                    }
                }))
                .on_drag(
                    ResizeOutlineColumn { view: view_id, column: col_resize, start_width: width },
                    |_, _, _, cx| cx.new(|_| Empty),
                );

            let cell = column_box(spec, manifest)
                .id(SharedString::from(format!("ol-col-{key}")))
                .role(Role::Button)
                .aria_label(title.clone())
                .relative()
                .gap_1()
                .cursor_pointer()
                .hover(|d| d.bg(c.hover).text_color(c.fg))
                .child(div().min_w_0().truncate().child(title))
                .when_some(sort_icon, |d, icon| d.child(Icon::new(icon).size(px(13.0)).text_color(c.accent_text)))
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
                    if drag.view == cx.entity_id() {
                        this.move_column(drag.column.clone(), col_drop.clone(), cx);
                    }
                }));

            row = row.child(cell);
        }

        row.into_any_element()
    }

    fn render_footer(&self, visible: &[ColumnSpec], c: &Chrome, cx: &Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let manifest = self.project.read(cx).project().manifest();
        let totals = &self.projection.totals;
        let selected_count = self.selection().len();

        let mut row = div()
            .id("outline-footer")
            .h(px(FOOTER_HEIGHT))
            .flex_none()
            .w_full()
            .flex()
            .items_center()
            .border_t_1()
            .border_color(c.faint)
            .bg(c.bg)
            .ui_body()
            .text_color(c.muted);

        for spec in visible {
            let col = &spec.column;
            let mut cell = column_box(spec, manifest).overflow_hidden();

            match col {
                OutlineColumn::Title => {
                    let count_str = lang.t_args("tree.n_items", &[("n", &i18n::format_int(totals.item_count))]);
                    cell = cell.gap_3().child(div().flex_none().child(count_str));
                    if selected_count > 1 {
                        let sel_str = lang.t_args("outline.n_selected", &[("n", &i18n::format_int(selected_count))]);
                        cell = cell.child(div().min_w_0().truncate().child(sel_str));
                    }
                }
                OutlineColumn::Chars | OutlineColumn::TotalChars => {
                    cell = cell.child(i18n::format_int(totals.total_chars));
                }
                OutlineColumn::Target => {
                    if totals.total_target > 0 {
                        cell = cell.child(i18n::format_total(totals.total_target));
                    }
                }
                OutlineColumn::Progress => {
                    if totals.total_target > 0 {
                        let status =
                            TargetStatus::progress_against_total(totals.total_chars, totals.total_target, None);
                        cell = cell.gap_2().child(meter(status, c)).child(share(status, c));
                    }
                }
                OutlineColumn::Custom(id) => {
                    if let Some(sum) = totals.custom_sums.get(id.as_ref()) {
                        cell = cell.child(sum.format_grouped());
                    }
                }
                _ => {}
            }

            row = row.child(cell);
        }

        row.into_any_element()
    }

    fn render_rows(&mut self, range: Range<usize>, visible: &[ColumnSpec], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let c = chrome(cx);
        let show_synopsis = self.shows_synopses();
        let row_h = self.row_height();
        let rows = self.projection.rows.get(range.clone()).unwrap_or_default();
        let visible_ids: Vec<ItemId> = rows.iter().map(|r| r.id.clone()).collect();

        self.load_synopses_for(&visible_ids, cx);
        if visible.iter().any(|v| v.column == OutlineColumn::Modified) {
            self.project.update(cx, |m, cx| m.load_modified(Some(&visible_ids), cx));
        }

        let dragging = cx.has_active_drag();
        let can_reorder = self.can_reorder_rows(cx);
        let weak = cx.entity().downgrade();
        let multi = (self.selection.len() > 1).then(|| self.selection());
        let ctx = RowRenderCtx {
            visible,
            show_synopsis,
            row_h,
            dragging,
            can_reorder,
            multi: multi.as_deref(),
            project: self.project.read(cx).project(),
            weak: &weak,
            c: &c,
            lang,
        };

        self.projection
            .rows
            .get(range)
            .unwrap_or_default()
            .iter()
            .filter_map(|row| self.render_row(row, &ctx, cx))
            .collect()
    }

    fn render_row(&self, row: &OutlineRow, ctx: &RowRenderCtx<'_>, cx: &Context<Self>) -> Option<AnyElement> {
        let id = &row.id;
        let selected = self.selection.contains(id);
        let it = ctx.project.item(id)?;

        let drop_at = match &self.drop {
            Some(OutlineDrop::OnRow(t, at)) if ctx.dragging && ctx.can_reorder && t == id => Some(*at),
            _ => None,
        };
        let is_editing_this = self.editing.as_ref().is_some_and(|e| e.anchor() == id);

        let mut row_div = div()
            .id(SharedString::from(format!("ol-row-{id}")))
            .role(Role::TreeItem)
            .aria_label(display_title(it, ctx.lang))
            .aria_selected(selected)
            .aria_level(row.depth + 1)
            .when(row.has_children, |d| d.aria_expanded(row.expanded))
            .relative()
            .h(px(ctx.row_h))
            .w_full()
            .flex()
            .items_center()
            .border_b_1()
            .border_color(ctx.c.border_faint)
            .ui_body()
            .when(selected, |d| d.bg(ctx.c.selected).hover(|d| d.bg(ctx.c.selected_hover)))
            .when(!selected, |d| d.hover(|d| d.bg(ctx.c.hover)))
            .when(drop_at == Some(DropAt::Into), |d| d.border_1().border_color(ctx.c.accent));

        let ink = if selected { ctx.c.chosen() } else { ctx.c.clone() };
        for spec in ctx.visible {
            row_div = row_div.child(self.render_cell(spec, row, it, ctx, &ink, cx));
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
            let dragged = match ctx.multi {
                Some(all) if selected => all.to_vec(),
                _ => vec![id.clone()],
            };
            let drag = DraggedItems::new(dragged, ctx.project, ctx.lang);
            row_div = row_div.on_drag(drag, |d: &DraggedItems, _, _, cx| cx.new(|_| d.clone()));
            if ctx.can_reorder {
                row_div = row_div
                    .on_drag_move(cx.listener(move |this, ev: &DragMoveEvent<DraggedItems>, _, cx| {
                        this.drag_over_row(&id_move, ev.event.position, ev.bounds, cx);
                    }))
                    .on_drop(cx.listener(move |this, d: &DraggedItems, _, cx| {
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

    fn synopsis_editor(&self, id: &ItemId, width: f32, c: &Chrome, cx: &Context<Self>) -> Option<AnyElement> {
        let CellEdit::Synopsis { anchor, input, .. } = self.editing.as_ref()? else { return None };
        if anchor != id {
            return None;
        }
        let field = Textarea::new(input)
            .appearance(false)
            .bordered(false)
            .ui_body()
            .line_height(px(25.0))
            .face(Typeface::Pencil, cx)
            .aria_label(cx.t("inspector.synopsis"));
        let editor = widgets::lifted(div(), c)
            .border_2()
            .border_color(c.accent)
            .p(px(4.0))
            .child(field)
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
        it: &Item,
        ctx: &RowRenderCtx<'_>,
        c: &Chrome,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = &row.id;
        let col = &spec.column;
        let lang = ctx.lang;
        let manifest = ctx.project.manifest();
        let show_synopsis = ctx.show_synopsis && self.synopses.get(id).is_some_and(|s| !s.trim().is_empty());
        let target = it.target;
        let unset = c.faint;
        let (chars, goal) = row.figures(it.kind, target);
        let base = column_box(spec, manifest)
            .overflow_hidden()
            .when(show_synopsis && *col != OutlineColumn::Title, |d| {
                d.self_start().h(px(ROW_HEIGHT_SYNOPSIS - 1.0 - SYNOPSIS_LINE))
            });
        let choice = |base: Div, button: Button, field: widgets::ChoiceField| {
            let (weak, id) = (ctx.weak.clone(), id.clone());
            let button = button.dropdown_menu(move |menu, _, cx| {
                let Some(view) = weak.upgrade() else { return menu };
                let view = view.read(cx);
                let targets = view.targets_for(&id);
                let (weak, id) = (weak.clone(), id.clone());
                field.menu(
                    menu,
                    view.project.read(cx).project(),
                    &targets,
                    move |change, cx| {
                        let _ = weak.update(cx, |v, cx| v.apply_meta(&id, change, cx));
                    },
                    cx,
                )
            });
            base.px_0()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(button)
                .into_any_element()
        };

        match col {
            OutlineColumn::Title => {
                let indent = row.depth as f32 * INDENT;
                let chevron: AnyElement = if row.has_children && self.filter.is_none() {
                    let id_tw = id.clone();
                    div()
                        .id(SharedString::from(format!("ol-tw-{id}")))
                        .w(px(TWIST))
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
                    div().w(px(TWIST)).flex_none().into_any_element()
                };
                let tone = it
                    .label
                    .as_deref()
                    .and_then(|l| manifest.label(l))
                    .and_then(|l| parse_hex(&l.color))
                    .map_or(c.muted, |ink| c.label(ink));
                let icon = widgets::item_icon(ctx.project, it, row.has_children && row.expanded);
                let icon = Icon::new(icon).size(px(17.0)).flex_none().text_color(tone);
                let editing_title = match &self.editing {
                    Some(CellEdit::Field { kind: EditKind::Title, anchor, input, .. }) if anchor == id => Some(input.clone()),
                    _ => None,
                };
                let title_line: AnyElement = match editing_title {
                    Some(input) => div()
                        .flex_1()
                        .min_w_0()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_action(widgets::keep_enter_in_field)
                        .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_edit(window, cx)))
                        .child(crate::widgets::input(&input).aria_label(lang.t("cmd.outline_rename")))
                        .into_any_element(),
                    None => div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .line_height(px(TITLE_LINE))
                        .text_color(if it.title.trim().is_empty() { c.muted } else { c.fg })
                        .child(display_title(it, lang))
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
                        .text_color(c.muted)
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
                            .gap_1p5()
                            .child(chevron)
                            .child(icon),
                    )
                    .when(synopsis_line.is_some(), |d| d.child(div().h(px(SYNOPSIS_LINE))));
                base.pl(px(10.0 + indent))
                    .gap_1p5()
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
                            .children(self.synopsis_editor(id, spec.width - indent - 60.0, c, cx)),
                    )
                    .into_any_element()
            }
            OutlineColumn::Label => {
                let label = it.label.as_deref().and_then(|l| manifest.label(l));
                let dot = label.and_then(|l| parse_hex(&l.color)).map(|ink| c.label(ink));
                let text = label.map(|l| l.name.clone()).unwrap_or_else(|| "—".into());
                let button = dot_button(format!("ol-lbl-{id}"), dot, text, if label.is_some() { c.fg } else { unset });
                choice(base, button, widgets::ChoiceField::Label)
            }
            OutlineColumn::Status => {
                let rank = it.status.as_deref().and_then(|s| manifest.statuses.iter().position(|st| st.id == s));
                let count = manifest.statuses.len();
                let text = rank.map(|i| manifest.statuses[i].name.clone()).unwrap_or_else(|| "—".into());
                let button =
                    widgets::button(SharedString::from(format!("ol-st-{id}"))).ghost().w_full().px(px(CELL)).child(
                        div().flex_1().min_w_0().flex().child(match rank {
                            Some(rank) => widgets::status_pill(c, text, rank, count, px(15.0))
                                .gap_1p5()
                                .ui_body()
                                .min_w_0()
                                .truncate(),
                            None => div().min_w_0().truncate().ui_body().text_color(unset).child(text),
                        }),
                    );
                choice(base, button, widgets::ChoiceField::Status)
            }
            OutlineColumn::Keywords => {
                let kws: Vec<(String, gpui_kit::Hsla)> = it
                    .keywords
                    .iter()
                    .filter_map(|k| {
                        let kw = manifest.keyword(k)?;
                        Some((kw.name.clone(), c.label(parse_hex(&kw.color).unwrap_or(c.accent))))
                    })
                    .collect();
                let extra = kws.len().saturating_sub(MAX_KEYWORDS);
                let all = kws.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>();
                let all = SharedString::from(all.join(&lang.t("common.list_sep")));
                let id_kw = id.clone();
                let none = kws.is_empty();
                let mut names = div().gap_2().overflow_hidden();
                if none {
                    names = names.child(div().text_color(unset).child("—"));
                }
                for (name, ink) in kws.into_iter().take(MAX_KEYWORDS) {
                    names = names.child(
                        div()
                            .min_w(px(28.0))
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(widgets::keyword_mark(ink, px(8.0)))
                            .child(div().min_w_0().truncate().child(name)),
                    );
                }
                if extra > 0 {
                    names = names.child(div().flex_none().text_color(c.muted).child(format!("+{extra}")));
                }
                let names = value_button(format!("ol-kw-{id}").into(), names, c)
                    .aria_label(lang.t("outline.edit_keywords"))
                    .when(!none, |d| {
                        d.aria_description(all.clone())
                            .tooltip(move |window, cx| widgets::tooltip(all.clone(), cx).build(window, cx))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.start_keywords_edit(&id_kw, window, cx);
                    }));
                base.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(names).into_any_element()
            }
            OutlineColumn::Chars => {
                base.text_color(c.fg).child(i18n::format_int(chars)).into_any_element()
            }
            OutlineColumn::TotalChars => {
                base.text_color(c.fg).child(i18n::format_int(row.total_chars)).into_any_element()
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
                        .on_action(widgets::keep_enter_in_field)
                        .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_edit(window, cx)))
                        .child(div().w_full().child(crate::widgets::input(&input).aria_label(lang.t(col.label_key()))))
                        .into_any_element(),
                    None => {
                        let id_t = id.clone();
                        let value = match part {
                            TargetPart::Goal => goal,
                            TargetPart::UpperLimit => target.and_then(DocumentTarget::max_chars).map(|n| n as u128),
                        };
                        let label = value.map(i18n::format_total).unwrap_or_else(|| "—".into());
                        let key = if part == TargetPart::Goal { "tgt" } else { "limit" };
                        base.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                value_button(format!("ol-{key}-{id}").into(), div().child(label.clone()), c)
                                    .debug_selector(move || format!("outline-{key}"))
                                    .aria_label(label)
                                    .justify_end()
                                    .text_color(if value.is_some() { c.fg } else { unset })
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
                if let Some(goal) = goal {
                    let status =
                        TargetStatus::progress_against_total(chars, goal, target.and_then(DocumentTarget::max_chars));
                    base.gap_2().child(meter(status, c)).child(share(status, c)).into_any_element()
                } else {
                    base.child(div().text_color(unset).child("—")).into_any_element()
                }
            }
            OutlineColumn::IncludeInExport => {
                let id_exp = id.clone();
                base.justify_center()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        Checkbox::new(SharedString::from(format!("ol-exp-{id}")))
                            .checked(it.include_in_export)
                            .accessibility_label(lang.t("outline.col.include_in_export"))
                            .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                cx.stop_propagation();
                                this.apply_meta(&id_exp, MetaChange::IncludeInExport(*checked), cx);
                            })),
                    )
                    .into_any_element()
            }
            OutlineColumn::Created | OutlineColumn::Modified => {
                let at = if *col == OutlineColumn::Created {
                    it.created
                } else {
                    self.project.read(cx).modified_time(id)
                };
                let text = at.map(|t| lang.format_timestamp(t)).unwrap_or_default();
                base.child(div().min_w_0().truncate().text_color(c.muted).child(text)).into_any_element()
            }
            OutlineColumn::Custom(field_id) => {
                let Some(field) = manifest.custom_field(field_id) else {
                    return base.into_any_element();
                };
                let val = it.custom_value(field);
                match &field.kind {
                    CustomFieldKind::Text | CustomFieldKind::Number | CustomFieldKind::Date => {
                        let base = base.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
                        if let Some(CellEdit::Field {
                            kind: EditKind::CustomText(f) | EditKind::CustomNumber(f),
                            anchor,
                            input,
                            ..
                        }) = &self.editing
                            && f == &field.id
                            && anchor == id
                        {
                            return base
                                .on_action(widgets::keep_enter_in_field)
                                .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_edit(window, cx)))
                                .child(div().w_full().child(widgets::input(input).aria_label(field.name.clone())))
                                .into_any_element();
                        }
                        let (id_c, f_id) = (id.clone(), field.id.clone());
                        let kind = field.kind.field_type();
                        let set = val.is_some();
                        let value = match val {
                            Some(CustomValue::Text(s)) => cut(s),
                            Some(CustomValue::Number(n)) => div().child(n.format_grouped()),
                            Some(CustomValue::Date(d)) => cut(timestamp::format_day(d)),
                            _ => cut("—".into()),
                        };
                        base.child(
                            value_button(format!("ol-cf-{}-{id}", field.id).into(), value, c)
                                .aria_label(field.name.clone())
                                .when(kind == CustomFieldType::Number, |d| d.justify_end())
                                .text_color(if set { c.fg } else { unset })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.start_custom_edit(&id_c, &f_id, window, cx);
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
                    CustomFieldKind::Choice(_) => {
                        let chosen = match &val {
                            Some(CustomValue::Choice(opt_id)) => field.option(opt_id),
                            _ => None,
                        };
                        let dot = chosen.and_then(|o| parse_hex(o.color.as_deref()?)).map(|ink| c.label(ink));
                        let text = chosen.map(|o| o.name.clone()).unwrap_or_else(|| "—".into());
                        let button = dot_button(
                            format!("ol-cf-ch-{}-{id}", field.id),
                            dot,
                            text,
                            if chosen.is_some() { c.fg } else { unset },
                        );
                        choice(base, button, widgets::ChoiceField::Custom(field.id.clone()))
                    }
                }
            }
        }
    }

    fn render_keywords_popover(&self, c: &Chrome, cx: &Context<Self>) -> Option<AnyElement> {
        let Some(CellEdit::Field { kind: EditKind::Keywords, targets, anchor, input, .. }) = &self.editing else {
            return None;
        };
        let lang = cx.lang();
        let p = self.project.read(cx).project();
        let manifest = p.manifest();

        let mut list = widgets::dialog_body("outline-kw-list").px(px(8.0)).py(px(8.0));
        if manifest.keywords.is_empty() {
            list = list.child(div().px(px(CELL)).text_color(c.muted).child(lang.t("cards.no_keywords")));
        } else {
            for kw in &manifest.keywords {
                let have = targets
                    .iter()
                    .filter(|id| p.item(id).is_some_and(|it| it.keywords.iter().any(|k| k == &kw.id)))
                    .count();
                let all_have = have == targets.len();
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
                        .flex_none()
                        .h(crate::scale::CONTROL)
                        .px(px(CELL))
                        .rounded(px(widgets::CONTROL_RADIUS))
                        .flex()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .hover(|d| d.bg(c.hover))
                        .child(
                            div()
                                .size(px(16.0))
                                .flex_none()
                                .rounded(px(3.0))
                                .border_1()
                                .border_color(if all_have || mixed { c.accent } else { c.field_edge })
                                .flex()
                                .items_center()
                                .justify_center()
                                .children(mark),
                        )
                        .child(widgets::keyword_mark(c.label(color), px(8.0)))
                        .child(div().flex_1().min_w_0().truncate().child(kw.name.clone()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_keyword_in_editor(&kw_id, cx);
                        })),
                );
            }
        }

        let title = lang.t("outline.edit_keywords");
        Some(self.edit_popover("outline-keywords-popover", title, (targets, anchor), c, cx, |panel| {
            panel.max_h(px(420.0)).child(list).child(
                div()
                    .flex_none()
                    .p(px(CELL))
                    .border_t_1()
                    .border_color(c.border_faint)
                    .child(widgets::input(input).aria_label(lang.t("outline.add_keyword"))),
            )
        }))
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
        let name = cf.name.clone();
        Some(self.edit_popover("outline-date-popover", name.clone(), (targets, anchor), c, cx, |panel| {
            panel.child(
                div()
                    .p(px(CELL))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(widgets::input(input).aria_label(name))
                    .child(calendar),
            )
        }))
    }

    fn edit_popover(
        &self,
        id: &'static str,
        name: String,
        (targets, anchor): (&[ItemId], &ItemId),
        c: &Chrome,
        cx: &Context<Self>,
        fill: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
    ) -> AnyElement {
        let lang = cx.lang();
        let heading = if targets.len() > 1 {
            let count = lang.t_args("outline.n_selected", &[("n", &i18n::format_int(targets.len()))]);
            format!("{name} ({count})")
        } else {
            let title =
                self.project.read(cx).project().item(anchor).map(|it| display_title(it, lang)).unwrap_or_default();
            format!("{name} — {title}")
        };
        let close = widgets::close_button(
            "outline-edit-close",
            cx,
            cx.listener(|this, _, window, cx| this.cancel_edit(window, cx)),
        );
        let panel = widgets::dialog(id, heading.clone(), POPOVER, c)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_action(widgets::keep_enter_in_field)
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_edit(window, cx)))
            .child(widgets::header(c, heading, close, cx));
        let weak = cx.weak_entity();
        widgets::modal(
            "outline-edit-backdrop",
            56.0,
            false,
            move |_, window, cx| {
                let _ = weak.update(cx, |v, cx| v.cancel_edit(window, cx));
            },
            fill(panel),
        )
        .into_any_element()
    }
}

fn column_box(spec: &ColumnSpec, manifest: &Manifest) -> Div {
    div()
        .w(px(spec.width))
        .flex_none()
        .h_full()
        .px(px(CELL))
        .flex()
        .items_center()
        .when(spec.column.is_right_aligned_for(&manifest.custom_fields), |d| d.justify_end())
}

fn dot_button(id: String, dot: Option<Hsla>, text: String, ink: Hsla) -> Button {
    widgets::button(SharedString::from(id)).ghost().w_full().px(px(CELL)).child(
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap_1p5()
            .when_some(dot, |d, col| d.child(div().size(px(8.0)).flex_none().rounded_full().bg(col)))
            .child(div().min_w_0().truncate().ui_body().text_color(ink).child(text)),
    )
}

fn value_button(id: SharedString, value: Div, c: &Chrome) -> Stateful<Div> {
    let film = c.hover;
    let value = value
        .min_w_0()
        .h(px(26.0))
        .px(px(6.0))
        .rounded(px(widgets::CONTROL_RADIUS))
        .flex()
        .items_center()
        .group_hover(id.clone(), move |d| d.bg(film));
    div()
        .id(id.clone())
        .group(id)
        .role(Role::Button)
        .flex_1()
        .min_w_0()
        .h(px(28.0))
        .mx(px(-6.0))
        .flex()
        .items_center()
        .cursor_pointer()
        .child(value)
}

fn cut(text: String) -> Div {
    div().child(div().min_w_0().truncate().child(text))
}

fn meter(status: TargetStatus, c: &Chrome) -> Div {
    div().flex_1().min_w(px(16.0)).max_w(px(76.0)).child(widgets::target_bar(status, None, 4.0, c))
}

fn share(status: TargetStatus, c: &Chrome) -> Div {
    let tone = widgets::target_tone(status, c);
    div().flex_none().min_w(px(34.0)).text_right().ui_small().text_color(tone).child(format!("{}%", status.percent()))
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
    let any_target = targets.iter().any(|t| p.item(t).is_some_and(|i| i.target.is_some()));

    let (id_open, id_other, id_rename, id_kw, id_clear) =
        (id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
    let mut menu = menu
        .item(widgets::menu_item(lang.t("cmd.outline_open"), "ruqoku::OutlineOpen", cx).on_click(act(
            view,
            move |_, _, cx| cx.emit(OutlineEvent::OpenItem(id_open.clone())),
        )))
        .item(
            PopupMenuItem::new(lang.t("cards.open_other_pane"))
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
    menu = widgets::label_status_menus(menu, &project, &targets, pick, window, cx);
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

    menu.separator().item(
        widgets::menu_item(lang.t("cmd.outline_trash"), "ruqoku::OutlineTrash", cx)
            .on_click(act(view, move |v, _, cx| v.trash(&targets, cx))),
    )
}

impl Render for OutlineView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.rebuild_projection(cx);
        if self.scroll.0.borrow().base_handle.bounds().size.height.as_f32() > 0.0
            && let Some(y) = self.pending_scroll.take()
        {
            self.scroll.0.borrow().base_handle.set_offset(point(px(0.0), px(y)));
        }

        let lang = cx.lang();
        let c = chrome(cx);
        let visible = self.laid_out_columns(window, cx);
        let total_width = visible.iter().map(|s| s.width).sum::<f32>().max(1.0);
        let row_count = self.projection.rows.len();

        let sorted_banner = self.sort.as_ref().map(|s| {
            let manifest = self.project.read(cx).project().manifest();
            let col_name = column_title(&s.column, manifest, lang);
            let msg = lang.t_args("outline.sorted_banner", &[("col", &col_name)]);
            div()
                .id("outline-sorted-banner")
                .px(px(CELL))
                .py(px(6.0))
                .flex_none()
                .flex()
                .items_center()
                .gap_3()
                .bg(c.revision.fill)
                .when(c.eink, |d| d.border_b_1().border_color(c.border))
                .ui_body()
                .text_color(c.fg)
                .child(div().min_w_0().truncate().child(msg))
                .child(
                    widgets::text_button("outline-restore-order", lang.t("outline.restore_order"))
                        .debug_selector(|| "outline-restore-order".into())
                        .flex_none()
                        .text_color(c.accent_text)
                        .hover_pill(&c)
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
            cx.processor(move |this, range: Range<usize>, _, cx| this.render_rows(range, &visible, cx)),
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
            .on_drag_move(cx.listener(|this, ev: &DragMoveEvent<ResizeOutlineColumn>, window, cx| {
                let drag = ev.drag(cx);
                if drag.view != cx.entity_id() {
                    return;
                }
                let start_x = *this.resize_start_x.get_or_insert(ev.event.position.x.as_f32());
                let delta = ev.event.position.x.as_f32() - start_x;
                this.set_column_width(drag.column.clone(), (drag.start_width + delta).round(), window, cx);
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
                let width = self.width.clone();
                widgets::measure(cx.entity_id(), move |bounds, _| {
                    let w = bounds.size.width.as_f32();
                    if (w - width.get()).abs() < 1.0 {
                        return false;
                    }
                    width.set(w);
                    true
                })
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
