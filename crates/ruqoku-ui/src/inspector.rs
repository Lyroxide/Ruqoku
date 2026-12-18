mod comments;
mod memos;
mod names;
mod related;

pub use comments::quoted;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::time::Duration;

use gpui_kit::accesskit;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::{Disableable, Icon, IconName, Selectable, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, Div, ElementId, Entity, EventEmitter, FocusHandle, Focusable,
    Hsla, InteractiveElement, IntoElement, MouseButton, ObjectFit, ParentElement, Render, Role, SharedString, Stateful,
    StatefulInteractiveElement, Styled, StyledImage, Subscription, Task, Window, div, img, prelude::*, px,
};

use ruqoku_core::i18n;
use ruqoku_core::project::{
    CustomField, CustomFieldKind, CustomFieldType, CustomValue, Item, ItemId, ItemKind, MetaChange, Project,
    SnapshotId, SnapshotInfo, SnapshotKind, StoreError, TextKind, display_title,
};
use ruqoku_core::targets::{DocumentTarget, TargetStatus};
use ruqoku_core::timestamp::{self, Day, Month, Timestamp};
use ruqoku_core::workspace::InspectorTab;
use ruqoku_editor::{EditorConfig, Translate};

use crate::actions::TreeUndo;
use crate::compare_view::Versions;
use crate::notices::Notices;
use crate::project::{ProjectEvent, ProjectModel, Thumb};
use crate::scale::TypeScale;
use crate::theme::{chrome, parse_hex};
use crate::widgets::{self, IconButton};

#[derive(Clone, Debug, PartialEq)]
pub enum InspectorEvent {
    /// The tab changed: saved with the layout.
    Changed,
    FloatingChanged,
    /// Compare was pressed for two versions of `item`.
    Compare {
        item: ItemId,
        versions: Versions,
    },
    /// A revision note in the Comments tab was clicked to jump to its anchor.
    JumpComment {
        item: ItemId,
        comment_id: String,
        range: Range<ruqoku_core::doc::Pos>,
    },
    /// "Add note" was pressed from the Comments tab.
    AddComment(ItemId),
    /// A place in the Related tab, or a name page there, opens in the
    /// other pane: `item`, with `range` of its text selected.
    OpenInOther {
        item: ItemId,
        range: Option<Range<ruqoku_core::doc::Pos>>,
    },
    /// The Related tab steps to a place in `item`, where it is shown.
    Select {
        item: ItemId,
        range: Range<ruqoku_core::doc::Pos>,
    },
    /// A link, or a place a link stands, opens in the other pane.
    Follow(ruqoku_core::comments::Target),
}

struct PendingReveal {
    id: ItemId,
    kind: TextKind,
    line: usize,
    range: Range<usize>,
    shown_while: FocusHandle,
}

struct CustomInputRow {
    input: Entity<InputState>,
    _sub: Subscription,
}

pub struct Inspector {
    defaults: Option<Entity<crate::templates::Defaults>>,
    project: Entity<ProjectModel>,
    notices: Entity<Notices>,
    focus: FocusHandle,
    items: Vec<ItemId>,
    tab: InspectorTab,
    narrow: bool,
    synopsis: Entity<TextareaState>,
    notes: Entity<TextareaState>,
    memos: memos::Memos,
    comments: comments::CommentsState,
    names: names::NamesState,
    related: related::RelatedState,
    scroll: gpui_kit::ScrollHandle,
    texts_of: Option<ItemId>,
    reveal: Option<PendingReveal>,
    revealed: Option<(Entity<TextareaState>, Range<usize>)>,
    reading: Option<Task<()>>,
    keyword: Entity<InputState>,
    target_chars: Entity<InputState>,
    target_max: Entity<InputState>,
    synced_target: (String, String),
    custom_inputs: HashMap<String, CustomInputRow>,
    synced_custom: HashMap<String, String>,
    date_picker: Option<(String, (i32, Month))>,
    snapshot_title: Entity<InputState>,
    snapshots: Vec<SnapshotInfo>,
    snapshots_of: Option<ItemId>,
    selected: Vec<SnapshotId>,
    listing: Option<Task<()>>,
    listed_at: Option<u64>,
    restored: Option<(ItemId, u64)>,
    modified: Option<(ItemId, Option<Timestamp>)>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<InspectorEvent> for Inspector {}

impl Inspector {
    pub fn new(
        project: Entity<ProjectModel>,
        notices: Entity<Notices>,
        tab: InspectorTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let synopsis = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 12));
        let notes = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 12));
        let keyword = cx.new(|cx| InputState::new(window, cx));
        let target_chars = cx.new(|cx| InputState::new(window, cx));
        let target_max = cx.new(|cx| InputState::new(window, cx));
        let snapshot_title = cx.new(|cx| InputState::new(window, cx));
        let subs = vec![
            widgets::placeholder(&synopsis, "inspector.synopsis_hint", window, cx),
            widgets::placeholder(&keyword, "inspector.add_keyword", window, cx),
            widgets::placeholder(&snapshot_title, "inspector.title_hint", window, cx),
            cx.subscribe(&synopsis, |this: &mut Self, input, ev: &InputEvent, cx| match ev {
                InputEvent::Change => this.save_synopsis(cx),
                InputEvent::Focus => input.update(cx, |s, cx| s.set_selection_focus(None, cx)),
                _ => {}
            }),
            cx.subscribe_in(&keyword, window, |this: &mut Self, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { .. } => this.add_typed_keyword(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
            cx.subscribe_in(&target_chars, window, |this: &mut Self, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.commit_target(window, cx);
                }
            }),
            cx.subscribe_in(&target_max, window, |this: &mut Self, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.commit_target(window, cx);
                }
            }),
            cx.subscribe_in(&snapshot_title, window, |this: &mut Self, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.take_snapshot(window, cx);
                }
            }),
            cx.subscribe_in(&project, window, Self::on_project_event),
            cx.observe_global_in::<EditorConfig>(window, |this: &mut Self, window, cx| {
                if !this.target_focused(window, cx) {
                    this.sync_target_inputs(window, cx);
                }
                this.sync_custom_inputs(true, window, cx);
                cx.notify();
            }),
            cx.observe_in(&project, window, |this: &mut Self, _, window, cx| {
                if !this.target_focused(window, cx) {
                    this.sync_target_inputs(window, cx);
                }
                this.sync_custom_inputs(true, window, cx);
                this.sync_names(window, cx);
                this.prune_memos(cx);
                if this.tab == InspectorTab::Snapshots
                    && this.listed_at.is_some()
                    && this.listed_at != Some(this.project.read(cx).project().revision())
                {
                    this.list_snapshots(window, cx);
                }
                cx.notify();
            }),
        ];
        let names = names::NamesState::new(window, cx);
        let mut this = Inspector {
            project,
            notices,
            focus: cx.focus_handle(),
            items: Vec::new(),
            tab,
            narrow: false,
            synopsis,
            notes,
            memos: memos::Memos::default(),
            comments: comments::CommentsState::default(),
            names,
            related: related::RelatedState::new(cx.focus_handle().tab_stop(true)),
            scroll: gpui_kit::ScrollHandle::new(),
            texts_of: None,
            reveal: None,
            revealed: None,
            reading: None,
            keyword,
            target_chars,
            target_max,
            synced_target: (String::new(), String::new()),
            defaults: None,
            custom_inputs: HashMap::new(),
            synced_custom: HashMap::new(),
            date_picker: None,
            snapshot_title,
            snapshots: Vec::new(),
            snapshots_of: None,
            selected: Vec::new(),
            listing: None,
            listed_at: None,
            restored: None,
            modified: None,
            _subs: subs,
        };
        this.sync_custom_inputs(false, window, cx);
        this
    }

    pub fn items(&self) -> &[ItemId] {
        &self.items
    }

    pub fn tab(&self) -> InspectorTab {
        self.tab
    }

    pub fn synopsis_input(&self) -> &Entity<TextareaState> {
        &self.synopsis
    }

    pub fn notes_input(&self) -> &Entity<TextareaState> {
        &self.notes
    }

    pub fn target_chars_input(&self) -> &Entity<InputState> {
        &self.target_chars
    }

    pub fn target_max_input(&self) -> &Entity<InputState> {
        &self.target_max
    }

    pub fn custom_input(&self, field_id: &str) -> Option<Entity<InputState>> {
        self.custom_inputs.get(field_id).map(|r| r.input.clone())
    }

    pub fn date_picker_open(&self) -> Option<&str> {
        self.date_picker.as_ref().map(|(id, _)| id.as_str())
    }

    // A root can have a synopsis and memos, but isn't a metadata target,
    // even when selected together with its children.
    fn metadata_items<'a>(&'a self, cx: &'a App) -> impl Iterator<Item = &'a Item> {
        let p = self.project.read(cx).project();
        self.items.iter().filter_map(|id| p.item(id)).filter(|it| it.kind != ItemKind::Root)
    }

    fn metadata_ids(&self, cx: &App) -> Vec<ItemId> {
        self.metadata_items(cx).map(|it| it.id.clone()).collect()
    }

    fn sync_custom_inputs(&mut self, skip_focused: bool, window: &mut Window, cx: &mut Context<Self>) {
        let lang = cx.lang();
        let (fields, items): (Vec<CustomField>, Vec<Item>) = {
            let p = self.project.read(cx).project();
            (p.manifest().custom_fields.clone(), self.metadata_items(cx).cloned().collect())
        };
        let mut live = HashSet::new();
        for field in &fields {
            if matches!(field.kind, CustomFieldKind::Text | CustomFieldKind::Number | CustomFieldKind::Date) {
                live.insert(field.id.clone());
            }
        }
        self.custom_inputs.retain(|id, _| live.contains(id));
        self.synced_custom.retain(|id, _| live.contains(id));
        if self
            .date_picker
            .as_ref()
            .is_some_and(|(id, _)| !fields.iter().any(|f| f.id == *id && matches!(f.kind, CustomFieldKind::Date)))
        {
            self.date_picker = None;
        }
        for field in &fields {
            if !matches!(field.kind, CustomFieldKind::Text | CustomFieldKind::Number | CustomFieldKind::Date) {
                continue;
            }
            let input = if let Some(row) = self.custom_inputs.get(&field.id) {
                row.input.clone()
            } else {
                let input = cx.new(|cx| InputState::new(window, cx));
                let f_id = field.id.clone();
                let sub = cx.subscribe_in(&input, window, move |this: &mut Self, _, ev: &InputEvent, window, cx| {
                    if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.commit_custom_input(&f_id, window, cx);
                    }
                });
                self.custom_inputs.insert(field.id.clone(), CustomInputRow { input: input.clone(), _sub: sub });
                input
            };
            let shared = widgets::common_value(&items, |it| it.custom_value(field));
            let mixed = !items.is_empty() && shared.is_none();
            let text = match shared.flatten() {
                Some(CustomValue::Text(s)) => s,
                Some(CustomValue::Number(n)) => n.format_plain(),
                Some(CustomValue::Date(d)) => timestamp::format_day(d),
                _ => String::new(),
            };
            let placeholder = if mixed {
                lang.t("meta.mixed")
            } else if matches!(field.kind, CustomFieldKind::Date) {
                lang.t("date.placeholder")
            } else {
                String::new()
            };
            if skip_focused && input.read(cx).focus_handle(cx).is_focused(window) {
                continue;
            }
            self.synced_custom.insert(field.id.clone(), text.clone());
            input.update(cx, |s, cx| {
                s.set_placeholder(placeholder, window, cx);
                if s.value().as_ref() != text.as_str() {
                    s.set_value(text, window, cx);
                }
            });
        }
    }

    fn commit_custom_input(&mut self, field_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.custom_inputs.get(field_id).map(|r| r.input.clone()) else {
            return;
        };
        let raw = input.read(cx).value().to_string();
        if self.synced_custom.get(field_id).map(String::as_str).unwrap_or("") == raw {
            return;
        }
        let Some(field_type) =
            self.project.read(cx).project().manifest().custom_field(field_id).map(|f| f.kind.field_type())
        else {
            return;
        };
        if matches!(field_type, CustomFieldType::Checkbox | CustomFieldType::Choice) {
            return;
        }
        let Some(value) = widgets::parse_custom_input(field_type, &raw) else {
            self.sync_custom_inputs(false, window, cx);
            return;
        };
        let already_same = {
            let p = self.project.read(cx).project();
            p.manifest()
                .custom_field(field_id)
                .is_some_and(|f| self.metadata_items(cx).all(|it| it.custom_value(f) == value))
        };
        if !already_same {
            self.set_meta(MetaChange::Custom { field: field_id.to_string(), value }, cx);
        }
        self.sync_custom_inputs(false, window, cx);
    }

    pub fn toggle_date_picker(&mut self, field_id: String, initial: Option<Day>, cx: &mut Context<Self>) {
        if self.date_picker.as_ref().is_some_and(|(id, _)| id == &field_id) {
            self.date_picker = None;
        } else {
            let anchor = initial.unwrap_or_else(|| Timestamp::local_day().0);
            self.date_picker = Some((field_id, (anchor.year(), anchor.month())));
        }
        cx.notify();
    }

    pub fn shift_date_picker(&mut self, delta: i32, cx: &mut Context<Self>) {
        if let Some((_, (year, month))) = &mut self.date_picker {
            let (y, m) = widgets::shift_month(*year, *month, delta);
            *year = y;
            *month = m;
            cx.notify();
        }
    }

    pub fn pick_date(&mut self, field_id: &str, day: Option<Day>, window: &mut Window, cx: &mut Context<Self>) {
        self.date_picker = None;
        self.set_meta(MetaChange::Custom { field: field_id.to_string(), value: day.map(CustomValue::Date) }, cx);
        self.sync_custom_inputs(false, window, cx);
    }

    pub fn set_custom_meta(&mut self, field: String, value: Option<CustomValue>, cx: &mut Context<Self>) {
        self.set_meta(MetaChange::Custom { field, value }, cx);
    }

    fn target_focused(&self, window: &Window, cx: &App) -> bool {
        self.target_chars.read(cx).focus_handle(cx).is_focused(window)
            || self.target_max.read(cx).focus_handle(cx).is_focused(window)
    }

    /// The target of the one selected document. The target fields edit a
    /// single document, so one value never overwrites a mixed selection.
    fn edited_target(&self, cx: &App) -> Option<Option<DocumentTarget>> {
        let it = self.project.read(cx).project().item(self.one()?)?;
        it.kind.has_text().then_some(it.target)
    }

    fn sync_target_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lang = cx.lang();
        let target = self.edited_target(cx).flatten();
        let chars_val = target.map(|t| i18n::format_int(t.chars())).unwrap_or_default();
        let max_val = target.and_then(DocumentTarget::max_chars).map(i18n::format_int).unwrap_or_default();
        self.synced_target = (chars_val.clone(), max_val.clone());
        // An empty target or limit says there is none, in words: a number
        // there, even grey, would read as one set.
        self.target_chars.update(cx, |s, cx| {
            s.set_placeholder(lang.t("target.no_max"), window, cx);
            if s.value().as_ref() != chars_val.as_str() {
                s.set_value(chars_val, window, cx);
            }
        });
        self.target_max.update(cx, |s, cx| {
            s.set_placeholder(lang.t("target.no_max"), window, cx);
            if s.value().as_ref() != max_val.as_str() {
                s.set_value(max_val, window, cx);
            }
        });
    }

    fn commit_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chars_raw = self.target_chars.read(cx).value().to_string();
        let max_raw = self.target_max.read(cx).value().to_string();
        if chars_raw == self.synced_target.0 && max_raw == self.synced_target.1 {
            return;
        }
        let Some(old) = self.edited_target(cx) else { return };
        let chars_trimmed = chars_raw.trim();
        let max_trimmed = max_raw.trim();
        let new_target = if chars_trimmed.is_empty() {
            None
        } else {
            let Some(chars) = widgets::parse_count(chars_trimmed) else {
                self.sync_target_inputs(window, cx);
                return;
            };
            if chars == 0 {
                None
            } else {
                let max = if max_trimmed.is_empty() {
                    None
                } else {
                    let Some(m) = widgets::parse_count(max_trimmed) else {
                        self.sync_target_inputs(window, cx);
                        return;
                    };
                    Some(m)
                };
                DocumentTarget::new(chars, max)
            }
        };
        if new_target != old {
            self.set_meta(MetaChange::Target(new_target), cx);
        }
        self.sync_target_inputs(window, cx);
    }

    /// Gives the items shown what was typed for them in the fields that
    /// save as they are left, before the fields show other items. A field
    /// can hear that it was left only after another item is picked, when
    /// it already shows that item.
    fn commit_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(defaults) = &self.defaults {
            defaults.update(cx, |d, cx| d.commit(cx));
        }
        self.commit_target(window, cx);
        let custom: Vec<String> = self.custom_inputs.keys().cloned().collect();
        for field in custom {
            self.commit_custom_input(&field, window, cx);
        }
        self.commit_names(window, cx);
    }

    fn one(&self) -> Option<&ItemId> {
        match self.items.as_slice() {
            [one] => Some(one),
            _ => None,
        }
    }

    pub fn set_items(&mut self, items: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        if items == self.items {
            return;
        }
        self.commit_fields(window, cx);
        self.reveal.take_if(|r| !items.contains(&r.id));
        self.unreveal(cx);
        self.items = items;
        self.defaults = self
            .one()
            .cloned()
            .map(|id| cx.new(|cx| crate::templates::Defaults::new(self.project.clone(), id, window, cx)));
        self.scroll = gpui_kit::ScrollHandle::new();
        self.prune_memos(cx);
        self.snapshot_title.update(cx, |s, cx| s.set_value("", window, cx));
        self.texts_of = None;
        self.reading = None;
        self.modified = None;
        self.snapshots.clear();
        self.snapshots_of = None;
        self.selected.clear();
        self.listed_at = None;
        self.restored = None;
        self.date_picker = None;
        self.reset_comments();
        self.reset_related();
        self.sync_target_inputs(window, cx);
        self.sync_custom_inputs(false, window, cx);
        self.sync_names(window, cx);
        self.load_texts(window, cx);
        self.load_details(window, cx);
        cx.notify();
    }

    /// Whether the panel is too narrow to name its tabs.
    pub fn set_narrow(&mut self, narrow: bool, cx: &mut Context<Self>) {
        if self.narrow != narrow {
            self.narrow = narrow;
            cx.notify();
        }
    }

    pub fn set_tab(&mut self, tab: InspectorTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            self.load_details(window, cx);
            cx.emit(InspectorEvent::Changed);
            cx.notify();
        }
    }

    fn load_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.visible_tab(cx) {
            InspectorTab::Details => {
                let ids = self.metadata_ids(cx);
                if ids.is_empty() {
                    return;
                }
                let members = self.project.read(cx).project().members(&ids);
                self.project.update(cx, |m, cx| m.ensure_counted(&members, cx));
                self.load_modified(cx);
            }
            InspectorTab::Comments => {
                if self.comments.of.as_ref() != self.one() {
                    self.load_comments(window, cx);
                }
            }
            InspectorTab::Snapshots => {
                if self.snapshots_of.as_ref() != self.one() {
                    self.list_snapshots(window, cx);
                }
            }
            InspectorTab::Related => {}
        }
    }

    fn visible_tab(&self, cx: &App) -> InspectorTab {
        let p = self.project.read(cx).project();
        match self.one() {
            Some(id) if p.is_document(id) => self.tab,
            Some(id) if self.tab == InspectorTab::Related && related::lists_foreshadowing(p, id) => self.tab,
            _ => InspectorTab::Details,
        }
    }

    fn on_project_event(
        &mut self,
        _: &Entity<ProjectModel>,
        ev: &ProjectEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev {
            ProjectEvent::PlainChanged(id, TextKind::Notes, text) if self.memos.books.contains_key(id) => {
                self.sync_memos(id, text, window, cx);
            }
            ProjectEvent::PlainChanged(id, TextKind::Synopsis, text) if self.texts_of.as_ref() == Some(id) => {
                if self.synopsis.read(cx).value().as_ref() != text.as_str() {
                    self.synopsis.update(cx, |s, cx| s.set_value(text.clone(), window, cx));
                }
            }
            ProjectEvent::TextChanged(id) if self.one() == Some(id) => {
                self.modified = Some((id.clone(), Some(Timestamp::now())));
                if self.visible_tab(cx) == InspectorTab::Details {
                    cx.notify();
                }
            }
            ProjectEvent::Counted => cx.notify(),
            ProjectEvent::Loaded(id, None) if self.one() == Some(id) => {
                if self.tab == InspectorTab::Comments {
                    self.load_comments(window, cx);
                }
                cx.notify();
            }
            ProjectEvent::BatchLoaded(items)
                if self.tab == InspectorTab::Comments
                    && self.one().is_some_and(|one| items.iter().any(|(id, err)| id == one && err.is_none())) =>
            {
                self.load_comments(window, cx);
                cx.notify();
            }
            ProjectEvent::Loaded(..) | ProjectEvent::BatchLoaded(..) => cx.notify(),
            ProjectEvent::CommentsChanged(id) if self.one() == Some(id) => self.load_comments(window, cx),
            ProjectEvent::SnapshotTaken(id, _) if self.one() == Some(id) => self.list_snapshots(window, cx),
            ProjectEvent::ThumbnailDone(id) | ProjectEvent::PictureChanged(id)
                if self.one() == Some(id)
                    || self.comments.list.iter().any(|cm| matches!(&cm.kind, ruqoku_core::comments::Kind::Illustration(image) if image == id)) =>
            {
                cx.notify();
            }
            _ => {}
        }
    }

    fn load_texts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        let Some(id) = self.one().filter(|id| p.item(id).is_some()).cloned() else {
            self.synopsis.update(cx, |s, cx| s.set_value("", window, cx));
            return;
        };
        let (syn, notes) = (p.plain_file(&id, TextKind::Synopsis), p.plain_file(&id, TextKind::Notes));
        let read = cx.background_spawn(async move { (syn.read(), notes.read()) });
        self.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let (syn, notes) = read.await;
            let _ = this.update_in(cx, |this: &mut Inspector, window, cx| {
                if this.one() != Some(&id) || this.project.read(cx).project().item(&id).is_none() {
                    return;
                }
                match (syn, notes) {
                    (Ok(s), Ok(n)) => {
                        this.synopsis.update(cx, |st, cx| st.set_value(s, window, cx));
                        // A floating memo can still be edited while the read is in flight.
                        if !this.memos.books.contains_key(&id) {
                            this.sync_memos(&id, &n, window, cx);
                        }
                        this.notes = this.memos.books[&id][0].input.clone();
                        this.texts_of = Some(id);
                        this.apply_reveal(window, cx);
                    }
                    (Err(e), _) | (_, Err(e)) => this.read_failed(&e, cx),
                }
                cx.notify();
            });
        }));
    }

    /// Selects a project search match in the synopsis or notes of `id`,
    /// now or once they are read. The keyboard focus stays where it
    /// is, so Enter in the search field and F3 go on from there; the
    /// selection is shown while `shown_while` holds the focus.
    pub fn reveal(
        &mut self,
        id: ItemId,
        kind: TextKind,
        line: usize,
        range: Range<usize>,
        shown_while: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reveal = Some(PendingReveal { id, kind, line, range, shown_while });
        self.apply_reveal(window, cx);
    }

    fn apply_reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reveal.as_ref().is_none_or(|r| self.texts_of.as_ref() != Some(&r.id)) {
            return;
        }
        let Some(PendingReveal { kind, line, range, shown_while, .. }) = self.reveal.take() else { return };
        self.unreveal(cx);
        let (input, line) = if kind == TextKind::Synopsis {
            self.scroll.scroll_to_top_of_item(0);
            (self.synopsis.clone(), line)
        } else {
            let Some(found) = self.reveal_memo(line, cx) else { return };
            found
        };
        let range = input.update(cx, |st, cx| {
            let text = st.value().to_string();
            let at: usize = text.split('\n').take(line).map(|l| l.len() + 1).sum();
            st.set_selected_range(at + range.start..at + range.end, cx);
            st.set_selection_focus(Some(shown_while), cx);
            st.selected_range()
        });
        // A text just read is laid out in the next frame; until then the
        // field scrolls within the text before. The frame after, the match
        // is selected again, which scrolls it into view.
        self.revealed = Some((input, range));
        cx.on_next_frame(window, |_, window, cx| cx.on_next_frame(window, |this, _, cx| this.settle_reveal(cx)));
    }

    /// Brings the match selected last into view, now that its text is laid
    /// out, unless the writer moved the selection meanwhile. Runs two frames
    /// after the match is selected.
    pub fn settle_reveal(&mut self, cx: &mut Context<Self>) {
        let Some((input, range)) = self.revealed.take() else { return };
        input.update(cx, |st, cx| {
            if st.selected_range() == range {
                st.set_selected_range(range, cx);
            }
        });
    }

    fn unreveal(&self, cx: &mut Context<Self>) {
        for input in std::iter::once(&self.synopsis).chain(self.memos.books.values().flatten().map(|m| &m.input)) {
            input.update(cx, |s, cx| s.set_selection_focus(None, cx));
        }
    }

    fn save_synopsis(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.texts_of.clone() else { return };
        let text = self.synopsis.read(cx).value().to_string();
        self.project.update(cx, |m, cx| m.save_plain(&id, TextKind::Synopsis, &text, cx));
        self.modified = Some((id, Some(Timestamp::now())));
    }

    fn set_meta(&mut self, change: MetaChange, cx: &mut Context<Self>) {
        let ids = self.metadata_ids(cx);
        if ids.is_empty() {
            return;
        }
        match self.project.update(cx, |m, cx| m.command(cx, |p| p.set_meta(&ids, change))) {
            Ok(()) => {
                if let Some(id) = self.one().cloned() {
                    self.modified = Some((id, Some(Timestamp::now())));
                }
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    fn refused(&mut self, e: StoreError, cx: &mut Context<Self>) {
        let msg = cx.t(e.key());
        self.notices.update(cx, |n, cx| n.text(msg, cx));
    }

    fn read_failed(&mut self, e: &ruqoku_core::project::ReadError, cx: &mut Context<Self>) {
        let msg = cx.t_args("doc.read_failed", &[("error", &e.message(cx.lang()))]);
        self.notices.update(cx, |n, cx| n.error(msg, cx));
    }

    fn add_typed_keyword(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.keyword.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let id = self.project.update(cx, |m, cx| m.keyword_named(&name, cx));
        self.add_keyword(id, window, cx);
    }

    fn add_keyword(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.set_meta(MetaChange::AddKeyword(id), cx);
        self.keyword.update(cx, |s, cx| s.set_value("", window, cx));
    }

    fn load_modified(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.one().cloned() else { return };
        if self.modified.as_ref().is_some_and(|(m, _)| *m == id) {
            return;
        }
        let dir = self.project.read(cx).project().item_dir(&id);
        let read = cx.background_spawn(async move { Project::latest_change(&dir) });
        cx.spawn(async move |this, cx| {
            let t = read.await;
            let _ = this.update(cx, |this: &mut Inspector, cx| {
                if this.one() == Some(&id) && this.modified.is_none() {
                    this.modified = Some((id, t));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn list_snapshots(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        self.listed_at = Some(p.revision());
        let Some(id) = self.one().filter(|id| p.is_document(id)).cloned() else {
            self.snapshots.clear();
            self.snapshots_of = None;
            return;
        };
        let (queue, snaps) = (p.queue().clone(), p.snapshots(&id));
        let read = cx.background_spawn(async move {
            let _ = queue.flush(Duration::from_secs(3));
            snaps.list()
        });
        self.listing = Some(cx.spawn_in(window, async move |this, cx| {
            let list = read.await;
            let _ = this.update(cx, |this: &mut Inspector, cx| {
                if this.one() == Some(&id) {
                    this.selected.retain(|s| list.iter().any(|i| i.id == *s));
                    this.snapshots = list;
                    this.snapshots_of = Some(id);
                    cx.notify();
                }
            });
        }));
    }

    fn take_snapshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.one().cloned() else { return };
        if !self.project.read(cx).project().is_document(&id) {
            return;
        }
        let title = self.snapshot_title.read(cx).value().trim().to_string();
        self.snapshot_title.update(cx, |s, cx| s.set_value("", window, cx));
        let m = self.project.read(cx);
        m.queue().flush_soon();
        let open = m.open_doc(&id).map(|d| d.read(cx).doc().clone());
        let file = m.project().body_file(&id);
        let read = cx.background_spawn(async move {
            match open {
                Some(d) => Ok(d),
                None => file.read().map(|b| b.doc),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let doc = read.await;
            let _ = this.update_in(cx, |this: &mut Inspector, window, cx| match doc {
                Ok(doc) => {
                    let info =
                        this.project.read(cx).project().take_snapshot(&id, &doc, SnapshotKind::Manual, &title, None);
                    if this.snapshots_of.as_ref() == Some(&id) {
                        this.snapshots.insert(0, info);
                    } else {
                        this.list_snapshots(window, cx);
                    }
                    this.notices.update(cx, |n, cx| n.text(cx.t("snapshot.taken"), cx));
                    cx.notify();
                }
                Err(e) => this.read_failed(&e, cx),
            });
        })
        .detach();
    }

    /// Lists the snapshots again after a command that took some without
    /// changing any item, such as a replace in project.
    pub fn snapshots_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab == InspectorTab::Snapshots && self.listed_at.is_some() {
            self.list_snapshots(window, cx);
        }
    }

    /// A snapshot taken elsewhere (the tree, a key): listed if it is of the
    /// document shown.
    pub fn snapshot_taken(&mut self, id: &ItemId, info: SnapshotInfo, cx: &mut Context<Self>) {
        if self.snapshots_of.as_ref() == Some(id) {
            self.snapshots.insert(0, info);
            cx.notify();
        }
    }

    /// Asks for the compare view of two versions of the document shown,
    /// as a snapshot's Compare button and Compare the two do.
    pub fn compare(&mut self, versions: Versions, cx: &mut Context<Self>) {
        if let Some(item) = self.one().cloned() {
            cx.emit(InspectorEvent::Compare { item, versions });
        }
    }

    /// The snapshots selected in the list, in the order they were selected.
    pub fn selected_snapshots(&self) -> &[SnapshotId] {
        &self.selected
    }

    fn select_only(&mut self, id: &SnapshotId, cx: &mut Context<Self>) {
        self.selected = vec![id.clone()];
        cx.notify();
    }

    fn toggle_selected(&mut self, id: &SnapshotId, cx: &mut Context<Self>) {
        if let Some(i) = self.selected.iter().position(|s| s == id) {
            self.selected.remove(i);
        } else {
            self.selected.push(id.clone());
        }
        cx.notify();
    }

    fn selected_pair(&self) -> Option<Versions> {
        let chosen: Vec<&SnapshotInfo> = self.snapshots.iter().filter(|s| self.selected.contains(&s.id)).collect();
        match chosen[..] {
            [a, b] => Some(Versions::between(a.clone(), b.clone())),
            _ => None,
        }
    }

    /// Restores a snapshot of a document, as the Restore buttons of
    /// the snapshot list and of the compare view do.
    pub fn restore_snapshot(&mut self, id: ItemId, snap: SnapshotId, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        let snaps = p.snapshots(&id);
        let open = self.project.read(cx).open_doc(&id).map(|d| d.read(cx).doc().clone());
        let file = p.body_file(&id);
        let read = cx.background_spawn(async move {
            let current = match open {
                Some(d) => d,
                None => file.read()?.doc,
            };
            Ok::<_, ruqoku_core::project::ReadError>((current, snaps.read(&snap)?))
        });
        cx.spawn_in(window, async move |this, cx| {
            let r = read.await;
            let _ = this.update_in(cx, |this: &mut Inspector, window, cx| {
                let (current, snapshot) = match r {
                    Ok(t) => t,
                    Err(e) => return this.read_failed(&e, cx),
                };
                let current = this.project.read(cx).open_doc(&id).map(|d| d.read(cx).doc().clone()).unwrap_or(current);
                let r = this
                    .project
                    .update(cx, |m, cx| m.command_with_texts(cx, |p| p.restore_snapshot(&id, &current, snapshot)));
                match r {
                    Ok(_) => {
                        this.restored = this.project.read(cx).project().next_undo().map(|e| (id.clone(), e));
                        this.notices.update(cx, |n, cx| n.text(cx.t("snapshot.restored"), cx));
                        this.list_snapshots(window, cx);
                    }
                    Err(e) => this.refused(e, cx),
                }
            });
        })
        .detach();
    }

    /// Whether the snapshots tab offers Undo restore for the document shown:
    /// its last restore is what the tree's undo would revert next.
    pub fn can_undo_restore(&self, cx: &App) -> bool {
        let next = self.project.read(cx).project().next_undo();
        self.restored.as_ref().is_some_and(|(id, e)| Some(id) == self.one() && next == Some(*e))
    }

    /// Undoes the last restore while [`Self::can_undo_restore`]; returns
    /// whether it did.
    fn undo_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.can_undo_restore(cx) {
            return false;
        }
        let r = self.project.update(cx, |p, cx| p.undo_tree(false, cx));
        self.restored = None;
        match r {
            Some(Ok(_)) => {
                self.list_snapshots(window, cx);
                cx.notify();
            }
            Some(Err(e)) => self.refused(e, cx),
            None => cx.notify(),
        }
        true
    }

    fn delete_snapshot(&mut self, snap: SnapshotId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.one().cloned() else { return };
        let lang = cx.lang();
        let confirmed = widgets::confirm(&lang.t("inspector.delete_snapshot"), None, "inspector.delete", window, cx);
        cx.spawn(async move |this, cx| {
            if confirmed.await {
                let _ = this.update(cx, |this: &mut Inspector, cx| {
                    this.project.read(cx).project().delete_snapshot(&id, &snap);
                    this.snapshots.retain(|s| s.id != snap);
                    this.selected.retain(|s| *s != snap);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn render_synopsis(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let p = self.project.read(cx).project();
        let ready = self.texts_of.is_some();
        let image = self.one().filter(|id| p.item(id).is_some_and(|it| it.kind == ItemKind::Image)).cloned();
        // An image item's picture above its synopsis.
        let picture = image.and_then(|id| self.project.update(cx, |m, cx| m.thumb(&id, cx))).map(|thumb| {
            let frame = div().h(px(160.0)).flex_none().relative().flex().items_center().justify_center();
            match thumb {
                Thumb::Ready(path) => frame.child(
                    img(path)
                        .debug_selector(|| "inspector-picture".into())
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                ),
                Thumb::Pending => frame.rounded_md().bg(c.hover.opacity(0.5)),
                Thumb::Failed(_) => {
                    frame.child(Icon::new(gpui_kit::assets::IconName::ImageOff).large().text_color(c.muted))
                }
            }
        });
        let focused = self.synopsis.read(cx).focus_handle(cx).is_focused(window);
        let name = lang.t("inspector.synopsis");
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .children(picture)
            .child(
                div()
                    .relative()
                    .rounded(px(8.0))
                    .shadow_sm()
                    .border_1()
                    .bg(c.card)
                    .border_color(if focused { c.accent_text } else { c.card_edge })
                    .hover(|s| s.border_color(c.accent_text.opacity(0.6)))
                    .px_1()
                    .py_2()
                    .child(
                        widgets::strong(div().flex().items_center().gap_2().px_2().ui_body())
                            .child(Icon::new(IconName::BookOpen).small().text_color(c.accent_text))
                            .child(name.clone()),
                    )
                    .child(
                        Textarea::new(&self.synopsis)
                            .small()
                            .aria_label(name)
                            .bg(gpui_kit::transparent_black())
                            .border_0()
                            .py_1()
                            .readonly(!ready),
                    )
                    .child(
                        Icon::empty()
                            .path(crate::app::FOLD)
                            .absolute()
                            .bottom_0()
                            .right_0()
                            .size(px(16.0))
                            .text_color(c.accent_text.opacity(0.3)),
                    ),
            )
            .into_any_element()
    }

    fn render_details(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let c = chrome(cx);
        if self.items.is_empty() {
            return note(lang.t("inspector.nothing"), &c);
        }
        let mut body = div()
            .id("inspector-details")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px_3()
            .pb_4()
            .flex()
            .flex_col()
            .gap_2();
        let p = self.project.read(cx).project();
        let items: Vec<_> = self.metadata_items(cx).cloned().collect();
        if let Some(id) = self.one()
            && p.item(id).is_some_and(|it| matches!(it.kind, ItemKind::Root | ItemKind::Folder))
            && !p.in_trash(id)
        {
            body = body.children(self.defaults.clone());
        }
        if items.is_empty() {
            if !self.items.iter().any(|id| p.item(id).is_some()) {
                return note(lang.t("inspector.nothing"), &c);
            }
            if self.one().is_some() {
                return body
                    .pt_2()
                    .child(self.render_synopsis(window, cx))
                    .children(self.memo_rows(window, cx))
                    .into_any_element();
            }
            return note(lang.t("inspector.several"), &c);
        }
        let m = p.manifest().clone();
        let mixed = lang.t("meta.mixed");
        let none = lang.t("meta.none");
        let label_now = widgets::common_value(&items, |it| it.label.clone());
        let status_now = widgets::common_value(&items, |it| it.status.clone());
        let label = match &label_now {
            None => Some((mixed.clone(), None)),
            Some(None) => None,
            Some(Some(l)) => m.label(l).map(|l| (l.name.clone(), parse_hex(&l.color))),
        };
        let status = match &status_now {
            None => Some((mixed.clone(), None)),
            Some(None) => None,
            Some(Some(s)) => {
                m.statuses.iter().position(|st| st.id == *s).map(|rank| (m.statuses[rank].name.clone(), Some(rank)))
            }
        };
        let weak = cx.entity().downgrade();
        let pick = move |change: MetaChange, cx: &mut App| {
            let _ = weak.update(cx, |i, cx| i.set_meta(change, cx));
        };
        let (pick1, none1) = (pick.clone(), none.clone());
        let labels: Vec<_> = m.labels.iter().map(|l| (l.id.clone(), l.name.clone())).collect();
        let field = |id: &'static str, name: &String, text: String, mark: AnyElement| {
            widgets::button(id)
                .small()
                .ghost()
                .w_full()
                .min_w_0()
                .px_1()
                .accessibility_label(format!("{name}: {text}"))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .min_w_0()
                        .flex_1()
                        .child(mark)
                        .child(div().min_w_0().truncate().child(text)),
                )
                .dropdown_caret(true)
        };
        let (text, dot) = label.unwrap_or_else(|| (m.label_title.clone(), None));
        let mark = div()
            .size(px(10.0))
            .rounded_full()
            .flex_none()
            .border_1()
            .border_color(dot.unwrap_or(c.muted))
            .when_some(dot, |d, color| d.bg(color));
        let label_field = field("insp-label", &m.label_title, text, mark.into_any_element());
        let label_menu = widgets::tip(
            "insp-label",
            label_field.dropdown_menu(move |menu, _, _| {
                widgets::value_menu(
                    menu,
                    &none1,
                    &labels,
                    widgets::MenuCheck::from_shared(label_now.as_ref()),
                    MetaChange::Label,
                    pick1.clone(),
                )
            }),
            m.label_title.clone(),
        )
        .w_full()
        .min_w_0();
        let (pick2, none2) = (pick.clone(), none.clone());
        let statuses: Vec<_> = m.statuses.iter().map(|s| (s.id.clone(), s.name.clone())).collect();
        let (text, rank) = status.unwrap_or_else(|| (m.status_title.clone(), None));
        let mark = widgets::status_mark(&c, rank.unwrap_or(0), m.statuses.len(), px(13.0));
        let status_field = field("insp-status", &m.status_title, text, mark.into_any_element());
        let status_menu = widgets::tip(
            "insp-status",
            status_field.dropdown_menu(move |menu, _, _| {
                widgets::value_menu(
                    menu,
                    &none2,
                    &statuses,
                    widgets::MenuCheck::from_shared(status_now.as_ref()),
                    MetaChange::Status,
                    pick2.clone(),
                )
            }),
            m.status_title.clone(),
        )
        .w_full()
        .min_w_0();
        let common: Vec<String> =
            items[0].keywords.iter().filter(|k| items.iter().all(|it| it.keywords.contains(k))).cloned().collect();
        let some_differ = items.iter().any(|it| it.keywords.iter().any(|k| !common.contains(k)));
        let mut chips = div().flex().flex_wrap().gap_1();
        for k in &common {
            let Some(kw) = m.keyword(k) else { continue };
            let color = parse_hex(&kw.color).unwrap_or(c.muted);
            let id = k.clone();
            chips = chips.child(
                div()
                    .id(SharedString::from(format!("kw-{k}")))
                    .role(Role::Group)
                    .aria_label(kw.name.clone())
                    .flex()
                    .items_center()
                    .gap_1()
                    .pl_2()
                    .max_w_full()
                    .min_w_0()
                    .rounded(px(10.0))
                    .bg(color.opacity(0.14))
                    .ui_small()
                    .text_color(c.fg)
                    .child(widgets::keyword_mark(color, px(8.0)))
                    .child(div().min_w_0().truncate().child(kw.name.clone()))
                    .child(
                        widgets::button(SharedString::from(format!("kw-x-{k}")))
                            .ghost()
                            .small()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_meta(MetaChange::RemoveKeyword(id.clone()), cx)
                            }))
                            .icon_tip(IconName::Close, lang.t("inspector.remove_keyword")),
                    ),
            );
        }
        if some_differ {
            chips = chips.child(div().ui_small().text_color(c.muted).child(mixed.clone()));
        }
        // The chips stand a step clear of the field that adds to them, so
        // they read as the field's values and not as its frame.
        if !common.is_empty() || some_differ {
            chips = chips.pb_1();
        }
        let typed = self.keyword.read(cx).value().trim().to_lowercase();
        let suggestions: Vec<(String, String)> = if typed.is_empty() {
            Vec::new()
        } else {
            m.keywords
                .iter()
                .filter(|k| !common.contains(&k.id) && k.name.to_lowercase().contains(&typed))
                .take(6)
                .map(|k| (k.id.clone(), k.name.clone()))
                .collect()
        };
        let mut suggest = div().flex().flex_wrap().gap_1();
        for (id, name) in suggestions {
            suggest = suggest.child(
                widgets::button(SharedString::from(format!("kw-s-{id}")))
                    .ghost()
                    .small()
                    .label(name)
                    .on_click(cx.listener(move |this, _, window, cx| this.add_keyword(id.clone(), window, cx))),
            );
        }
        let include = widgets::common_value(&items, |it| it.include_in_export);
        let include_on = include == Some(true);
        let ids: Vec<_> = items.iter().map(|it| it.id.clone()).collect();
        let members = p.members(&ids);
        // The count including descendants says something only when there are some.
        let nested = members.len() > ids.len();
        let created = self.one().and_then(|_| items[0].created);
        let modified = self.modified.as_ref().filter(|(id, _)| Some(id) == self.one()).and_then(|(_, t)| *t);
        let mut own = Some(0);
        let mut all = Some(0);
        self.project.update(cx, |model, cx| {
            for id in &ids {
                if model.project().is_document(id) {
                    own = own.zip(model.counts(id, cx)).map(|(a, c)| a + c.no_whitespace);
                }
            }
            for id in &members {
                if model.project().is_document(id) {
                    all = all.zip(model.counts(id, cx)).map(|(a, c)| a + c.no_whitespace);
                }
            }
        });
        let count = |n: Option<usize>| n.map(|n| lang.format_chars(n)).unwrap_or_else(|| "—".into());
        let row = |key: &'static str, name: String, value: AnyElement| metadata_row(key, name, value, &c);
        let mut custom_rows: Vec<AnyElement> = Vec::new();
        for field in &m.custom_fields {
            let row_id = SharedString::from(format!("row-cf-{}", field.id));
            match &field.kind {
                CustomFieldKind::Text | CustomFieldKind::Number => {
                    let Some(input) = self.custom_inputs.get(&field.id).map(|r| r.input.clone()) else {
                        continue;
                    };
                    let elem = Input::new(&input).small().aria_label(field.name.clone()).into_any_element();
                    custom_rows.push(metadata_row(row_id, field.name.clone(), elem, &c).into_any_element());
                }
                CustomFieldKind::Date => {
                    let Some(input) = self.custom_inputs.get(&field.id).map(|r| r.input.clone()) else {
                        continue;
                    };
                    let shared_date = widgets::common_value(&items, |it| match it.custom_value(field) {
                        Some(CustomValue::Date(d)) => Some(d),
                        _ => None,
                    });
                    let selected_day = shared_date.flatten();
                    let picker_open = self.date_picker.as_ref().is_some_and(|(id, _)| id == &field.id);
                    let f_btn = field.id.clone();
                    let elem = div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div().flex_1().min_w_0().child(Input::new(&input).small().aria_label(field.name.clone())),
                        )
                        .child(
                            widgets::button(SharedString::from(format!("insp-cf-date-btn-{}", field.id)))
                                .ghost()
                                .small()
                                .selected(picker_open)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.toggle_date_picker(f_btn.clone(), selected_day, cx);
                                }))
                                .icon_tip(IconName::Calendar, lang.t("date.pick")),
                        )
                        .into_any_element();
                    custom_rows.push(metadata_row(row_id, field.name.clone(), elem, &c).into_any_element());
                    if let Some((_, (year, month))) = self.date_picker.as_ref().filter(|(id, _)| id == &field.id) {
                        let today = Timestamp::local_day().0;
                        let weak_shift = cx.entity().downgrade();
                        let weak_pick = cx.entity().downgrade();
                        let weak_clear = cx.entity().downgrade();
                        let f_pick = field.id.clone();
                        let f_clear = field.id.clone();
                        custom_rows.push(
                            widgets::date_picker_panel(
                                format!("insp-cf-dp-{}", field.id),
                                widgets::DatePickerView { year: *year, month: *month, selected: selected_day, today },
                                lang,
                                &c,
                                move |delta, _, cx| {
                                    let _ = weak_shift.update(cx, |this, cx| this.shift_date_picker(delta, cx));
                                },
                                move |day, window, cx| {
                                    let _ =
                                        weak_pick.update(cx, |this, cx| this.pick_date(&f_pick, Some(day), window, cx));
                                },
                                move |window, cx| {
                                    let _ =
                                        weak_clear.update(cx, |this, cx| this.pick_date(&f_clear, None, window, cx));
                                },
                            )
                            .into_any_element(),
                        );
                    }
                }
                CustomFieldKind::Checkbox => {
                    let shared = widgets::common_value(&items, |it| {
                        matches!(it.custom_value(field), Some(CustomValue::Checkbox(true)))
                    });
                    let f_cb = field.id.clone();
                    let elem = Checkbox::new(SharedString::from(format!("insp-cf-cb-{}", field.id)))
                        .accessibility_label(field.name.clone())
                        .checked(shared == Some(true))
                        .when(shared.is_none(), |cb| cb.label(mixed.clone()))
                        .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                            this.set_meta(
                                MetaChange::Custom {
                                    field: f_cb.clone(),
                                    value: Some(CustomValue::Checkbox(*checked)),
                                },
                                cx,
                            );
                        }))
                        .into_any_element();
                    custom_rows.push(metadata_row(row_id, field.name.clone(), elem, &c).into_any_element());
                }
                CustomFieldKind::Choice(options) => {
                    let shared = widgets::common_value(&items, |it| match it.custom_value(field) {
                        Some(CustomValue::Choice(opt)) => Some(opt),
                        _ => None,
                    });
                    let (dot_color, label_text) = match &shared {
                        None => (None, mixed.clone()),
                        Some(None) => (None, none.clone()),
                        Some(Some(opt_id)) => match field.option(opt_id) {
                            Some(opt) => (opt.color.as_deref().and_then(parse_hex), opt.name.clone()),
                            None => (None, none.clone()),
                        },
                    };
                    let opts: Vec<(String, String, Option<Hsla>)> = options
                        .iter()
                        .map(|o| (o.id.clone(), o.name.clone(), o.color.as_deref().and_then(parse_hex)))
                        .collect();
                    let f_choice = field.id.clone();
                    let pick_choice = pick.clone();
                    let none_choice = none.clone();
                    let shared_for_menu = shared.clone();
                    let btn = widgets::field_select(
                        SharedString::from(format!("insp-cf-choice-{}", field.id)),
                        label_text,
                        dot_color,
                        cx,
                    );
                    let menu = btn.dropdown_menu(move |menu, _, _| {
                        let f_id = f_choice.clone();
                        let pick_cb = pick_choice.clone();
                        widgets::choice_menu(
                            menu,
                            &none_choice,
                            &opts,
                            widgets::MenuCheck::from_shared(shared_for_menu.as_ref()),
                            move |opt_id, cx| {
                                pick_cb(
                                    MetaChange::Custom { field: f_id.clone(), value: opt_id.map(CustomValue::Choice) },
                                    cx,
                                );
                            },
                        )
                    });
                    custom_rows
                        .push(metadata_row(row_id, field.name.clone(), menu.into_any_element(), &c).into_any_element());
                }
            }
        }
        // Facts about the item rather than settings of it: a quieter, tighter
        // block at the end, its values a step behind the fields above.
        let info = |key: &'static str, name: String, s: String| {
            let value =
                div().id("value").role(Role::Label).aria_value(s.clone()).ui_small().text_color(c.muted).child(s);
            div()
                .id(key)
                .role(Role::Group)
                .aria_label(name.clone())
                .flex()
                .items_center()
                .gap_3()
                .min_h(px(22.0))
                .child(div().w(LABEL_W).flex_none().ui_small().text_color(widgets::label_ink(&c)).child(name))
                .child(div().flex_1().min_w_0().child(value))
        };
        let all_have_text = items.iter().all(|it| it.kind.has_text());
        let single_target_progress = self.one().and_then(|_| {
            let t = items[0].target?;
            Some(TargetStatus::progress(own?, t.chars(), t.max_chars()))
        });
        // A count's field runs to the column's edge like the fields above
        // it, its unit at the field's end in the placeholder's tone, so the
        // number reads as typed. An empty field says 'none' instead, with
        // no unit.
        let counted = |input: &Entity<InputState>, name: String| {
            let filled = !input.read(cx).value().is_empty();
            let field = Input::new(input).small().aria_label(name);
            if filled {
                field.suffix(div().ui_body().text_color(c.muted).child(lang.t("unit.chars_suffix"))).into_any_element()
            } else {
                field.into_any_element()
            }
        };
        let target_section = (self.one().is_some() && all_have_text).then(|| {
            // The progress bar is drawn in the status bar, on the card and in the
            // outline; here the target only says when it runs over its limit.
            let over = single_target_progress.and_then(|status| match status {
                TargetStatus::Over { max, .. } => Some(
                    div()
                        .id("row-target-over")
                        .pl(LABEL_W + px(12.0))
                        .pb_1()
                        .ui_small()
                        .text_color(c.warning)
                        .child(lang.t_args("target.over_limit", &[("max", &lang.format_chars(max))])),
                ),
                _ => None,
            });
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(row(
                    "row-target",
                    lang.t("inspector.target"),
                    counted(&self.target_chars, lang.t("inspector.target")),
                ))
                .children(over)
                .child(row(
                    "row-target-max",
                    lang.t("inspector.target_max"),
                    counted(&self.target_max, lang.t("inspector.target_max")),
                ))
        });
        let rule = || div().my_2().flex_none().h(px(1.0)).bg(c.border);
        let summary = div()
            .debug_selector(|| "inspector-pickers".into())
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .child(div().flex_1().min_w_0().child(label_menu))
            .child(div().flex_1().min_w_0().child(status_menu));
        body = body.child(summary);
        if self.one().is_some() {
            body = body.child(self.render_synopsis(window, cx)).children(self.memo_rows(window, cx));
        }
        body = body.children(self.render_names(&c, cx));
        let metadata = div()
            .id("inspector-metadata")
            .debug_selector(|| "inspector-metadata".into())
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .child(rule())
            .child(
                widgets::strong(div().flex().items_center().gap_2().ui_body())
                    .child(Icon::new(IconName::Settings2).small().text_color(c.accent_text))
                    .child(lang.t("inspector.metadata")),
            )
            .child(row(
                "row-keywords",
                lang.t("inspector.keywords"),
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(chips)
                    .child(Input::new(&self.keyword).small().aria_label(lang.t("inspector.keywords")))
                    .child(suggest)
                    .into_any_element(),
            ))
            .when(!custom_rows.is_empty(), |d| d.child(rule()))
            .children(custom_rows)
            .when(all_have_text, |d| {
                d.child(row(
                    "row-include",
                    lang.t("inspector.include"),
                    Checkbox::new("insp-include")
                        .accessibility_label(match include {
                            Some(_) => lang.t("inspector.include"),
                            None => lang.t("inspector.include_mixed"),
                        })
                        .checked(include_on)
                        .when(include.is_none(), |c| c.label(mixed.clone()))
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            this.set_meta(MetaChange::IncludeInExport(*checked), cx)
                        }))
                        .into_any_element(),
                ))
            })
            .when_some(target_section, |d, t| d.child(rule()).child(t))
            .child(rule())
            .when_some(created, |d, t| {
                d.child(info("row-created", lang.t("inspector.created"), lang.format_timestamp(t)))
            })
            .when_some(modified, |d, t| {
                d.child(info("row-modified", lang.t("inspector.modified"), lang.format_timestamp(t)))
            })
            // A folder with no text of its own shows only what it holds, so
            // a zero never sits beside the count the status bar shows.
            .when(!(nested && own == Some(0)), |d| {
                d.child(info("row-chars-own", lang.t("inspector.chars_own"), count(own)))
            })
            .when(nested, |d| d.child(info("row-chars-all", lang.t("inspector.chars_all"), count(all))));
        body.child(metadata).into_any_element()
    }

    fn render_snapshots(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let Some(id) = self.one().filter(|id| self.project.read(cx).project().is_document(id)).cloned() else {
            let msg =
                if self.items.len() > 1 { lang.t("inspector.several") } else { lang.t("inspector.no_snapshots_here") };
            return note(msg, &c);
        };
        let now = self.project.update(cx, |m, cx| m.counts(&id, cx)).map(|c| c.no_whitespace);
        let mut list = div()
            .id("snap-list")
            .role(Role::List)
            .aria_label(lang.t("inspector.snapshots"))
            .flex_none()
            .flex()
            .flex_col()
            .gap_2();
        if self.snapshots_of.as_ref() == Some(&id) && self.snapshots.is_empty() {
            list = list.child(
                div()
                    .pt_6()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .text_color(c.muted)
                    .child(Icon::empty().path(crate::app::SNAPSHOT).size(px(28.0)).text_color(c.accent_text))
                    .child(div().w_full().ui_small().text_center().child(lang.t("inspector.no_snapshots"))),
            );
        }
        for (i, s) in self.snapshots.iter().enumerate() {
            let selected = self.selected.contains(&s.id);
            let title = snapshot_title(s, lang);
            let when = s.taken.map(|t| lang.format_timestamp(t)).unwrap_or_default();
            let diff = now.map(|n| {
                let d = n as i64 - s.chars as i64;
                match d {
                    0 => lang.t("inspector.same"),
                    d if d > 0 => format!("+{}", i18n::format_int(d as usize)),
                    d => format!("−{}", i18n::format_int(d.unsigned_abs() as usize)),
                }
            });
            let (r_id, d_id, s_id, a_id) = (s.id.clone(), s.id.clone(), s.id.clone(), s.id.clone());
            let compared = s.clone();
            let inspector = cx.entity().downgrade();
            let chars = lang.format_chars(s.chars);
            let detail = match &diff {
                Some(d) => {
                    lang.t_args("inspector.snapshot_detail_diff", &[("when", &when), ("chars", &chars), ("diff", d)])
                }
                None => lang.t_args("inspector.snapshot_detail", &[("when", &when), ("chars", &chars)]),
            };
            list = list.child(
                div()
                    .id(SharedString::from(format!("snap-{}", s.id.as_str())))
                    .debug_selector(move || format!("snap-row-{i}"))
                    .role(Role::ListItem)
                    .aria_label(title.clone())
                    .aria_description(detail)
                    .aria_selected(selected)
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2()
                    .rounded(px(7.0))
                    .shadow_sm()
                    .cursor_pointer()
                    .border_1()
                    .bg(c.card)
                    .border_color(c.card_edge)
                    .when(selected, |d| d.bg(crate::theme::over(c.selected, c.card)).border_color(c.accent_text))
                    .when(!selected, |d| d.hover(|d| d.border_color(c.accent_text.opacity(0.6))))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        if ev.modifiers().secondary(cx) {
                            this.toggle_selected(&s_id, cx)
                        } else {
                            this.select_only(&s_id, cx)
                        }
                    }))
                    // A screen reader's click carries no modifier, so toggling
                    // is the only way it can select two.
                    .on_a11y_action(accesskit::Action::Click, move |_, _, cx| {
                        let _ = inspector.update(cx, |this, cx| this.toggle_selected(&a_id, cx));
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                if selected {
                                    Icon::new(IconName::Check)
                                } else {
                                    Icon::empty().path(crate::app::SNAPSHOT)
                                }
                                .small()
                                .text_color(c.accent_text),
                            )
                            .child(widgets::strong(div().min_w_0().ui_body().truncate()).child(title)),
                    )
                    .child(div().ui_small().text_color(c.muted).child(when))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(div().flex_1().min_w_0().ui_small().text_color(c.muted).child(match diff {
                                Some(d) => format!("{chars} ({d})"),
                                None => chars,
                            }))
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .child(
                                        widgets::button(SharedString::from(format!("snap-c-{}", s.id.as_str())))
                                            .debug_selector(move || format!("snap-compare-{i}"))
                                            .ghost()
                                            .small()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.compare(Versions::against_current(compared.clone()), cx)
                                            }))
                                            .icon_tip(IconName::Eye, lang.t("inspector.compare")),
                                    )
                                    .child(
                                        widgets::button(SharedString::from(format!("snap-r-{}", s.id.as_str())))
                                            .ghost()
                                            .small()
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                if let Some(id) = this.one().cloned() {
                                                    this.restore_snapshot(id, r_id.clone(), window, cx)
                                                }
                                            }))
                                            .icon_tip(IconName::Undo2, lang.t("inspector.restore")),
                                    )
                                    .child(
                                        widgets::button(SharedString::from(format!("snap-d-{}", s.id.as_str())))
                                            .debug_selector(move || format!("snap-delete-{i}"))
                                            .ghost()
                                            .small()
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.delete_snapshot(d_id.clone(), window, cx)
                                            }))
                                            .icon_tip(gpui_kit::assets::IconName::Trash, lang.t("inspector.delete")),
                                    ),
                            ),
                    ),
            );
        }
        let can_undo = self.can_undo_restore(cx);
        let key = if cx.platform_info().is_mac() { "⌘" } else { "Ctrl" };
        let hint = match self.selected.len() {
            0 | 1 => lang.t_args("inspector.compare_hint", &[("key", key)]),
            2 => lang.t("inspector.compare_ready"),
            n => lang.t_args("inspector.compare_too_many", &[("n", &i18n::format_int(n))]),
        };
        let compare_bar = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .child(widgets::readout("snap-selection", hint, false).w_full().ui_small().text_color(c.muted))
            .child(
                widgets::button("snap-compare")
                    .debug_selector(|| "snap-compare".into())
                    .small()
                    .label(lang.t("inspector.compare_two"))
                    .disabled(self.selected_pair().is_none())
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(versions) = this.selected_pair() {
                            this.compare(versions, cx)
                        }
                    })),
            );
        div()
            .id("inspector-snapshots")
            .size_full()
            .overflow_y_scroll()
            .px_3()
            .py_3()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex_none()
                    .child(Input::new(&self.snapshot_title).aria_label(lang.t("inspector.snapshot_title"))),
            )
            .child(
                widgets::button("snap-take")
                    .debug_selector(|| "snap-take".into())
                    .primary()
                    .w_full()
                    .icon(Icon::empty().path(crate::app::SNAPSHOT))
                    .label(lang.t("cmd.take_snapshot"))
                    .on_click(cx.listener(|this, _, window, cx| this.take_snapshot(window, cx))),
            )
            .child(div().flex_none().h(px(1.0)).bg(c.border))
            .when(can_undo, |d| {
                d.child(
                    div()
                        .id("snap-restored-bar")
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .rounded(px(6.0))
                        .bg(c.hover)
                        .child(div().ui_small().text_color(c.muted).child(lang.t("snapshot.restored")))
                        .child(
                            widgets::button("snap-undo-restore")
                                .ghost()
                                .small()
                                .label(lang.t("inspector.undo_restore"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.undo_restore(window, cx);
                                })),
                        ),
                )
            })
            .when(self.snapshots.len() >= 2, |d| d.child(compare_bar))
            .child(list)
            .into_any_element()
    }
}

pub(crate) fn snapshot_title(s: &SnapshotInfo, lang: i18n::Lang) -> String {
    if let Some(r) = s.reason {
        if s.title.is_empty() { lang.t(r.key()) } else { format!("{} · {}", lang.t(r.key()), s.title) }
    } else if !s.title.is_empty() {
        s.title.clone()
    } else {
        lang.t("inspector.manual_snapshot")
    }
}

fn metadata_row(key: impl Into<ElementId>, name: String, value: AnyElement, c: &crate::theme::Chrome) -> Stateful<Div> {
    div()
        .id(key)
        .role(Role::Group)
        .aria_label(name.clone())
        .flex()
        .items_start()
        .gap_3()
        .min_h(px(30.0))
        // The label sits level with the value's first line, so a value of
        // several rows (keywords) doesn't pull it down to its middle.
        .child(
            div()
                .w(LABEL_W)
                .min_h(px(30.0))
                .flex_none()
                .flex()
                .items_center()
                .ui_small()
                .text_color(widgets::label_ink(c))
                .child(div().min_w_0().truncate().child(name)),
        )
        .child(div().flex_1().min_w_0().min_h(px(30.0)).flex().flex_col().justify_center().child(value))
}

const LABEL_W: gpui_kit::Pixels = px(108.0);

fn note(msg: String, c: &crate::theme::Chrome) -> AnyElement {
    div().size_full().p_3().ui_body().text_color(c.muted).child(msg).into_any_element()
}

impl Focusable for Inspector {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Inspector {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let p = self.project.read(cx).project();
        let heading = match self.items.as_slice() {
            [] => String::new(),
            [one] => p.item(one).map(|it| display_title(it, lang)).unwrap_or_default(),
            many => lang.t_args("pane.n_items", &[("n", &i18n::format_int(many.len()))]),
        };
        let icon = match self.one().and_then(|id| p.item(id)).map(|it| it.kind) {
            Some(ItemKind::Text) => Icon::new(IconName::FileText),
            Some(ItemKind::Image) => Icon::new(gpui_kit::assets::IconName::Image),
            Some(ItemKind::Webpage) => Icon::new(gpui_kit::assets::IconName::Globe),
            None => Icon::new(gpui_kit::assets::IconName::Files),
            _ => Icon::new(IconName::Folder),
        };
        let snapshots = self.one().is_some_and(|id| p.is_document(id));
        let planted = self.one().is_some_and(|id| related::lists_foreshadowing(p, id));
        let tab = self.visible_tab(cx);
        let mut tabs = widgets::panel_tabs().id("insp-tabs").role(Role::RadioGroup).flex_1();
        let offered = |t: &InspectorTab| match t {
            InspectorTab::Details => true,
            InspectorTab::Related => snapshots || planted,
            _ => snapshots,
        };
        for t in InspectorTab::ALL.into_iter().filter(offered) {
            let id = format!("insp-tab-{}", t.key());
            let icon = match t {
                InspectorTab::Details => Icon::new(gpui_kit::assets::IconName::NotebookPen),
                InspectorTab::Comments => Icon::empty().path(crate::app::COMMENT),
                InspectorTab::Snapshots => Icon::new(gpui_kit::assets::IconName::FileClock),
                InspectorTab::Related => Icon::new(gpui_kit::assets::IconName::Waypoints),
            };
            let name = lang.t(t.key());
            let bare = self.narrow && tab != t;
            let button = widgets::button(SharedString::from(id.clone()))
                .small()
                .when(bare, |b| b.icon(icon.clone()).accessibility_label(name.clone()))
                .when(!bare, |b| b.icon(icon.small()).label(name.clone()))
                .role(Role::RadioButton)
                .toggled(tab == t)
                .on_click(cx.listener(move |this, _, window, cx| this.set_tab(t, window, cx)));
            let tab_el = widgets::panel_tab(button, tab == t, cx);
            tabs = tabs.child(if bare {
                widgets::tip(SharedString::from(id), tab_el, name).h_full().flex_grow(1.0).into_any_element()
            } else {
                tab_el.into_any_element()
            });
        }
        let body = match tab {
            InspectorTab::Details => self.render_details(window, cx),
            InspectorTab::Comments => self.render_comments(cx),
            InspectorTab::Snapshots => self.render_snapshots(cx),
            InspectorTab::Related => self.render_related(cx),
        };
        let remaining = crate::motion::change("inspector-tab", Some(tab), crate::motion::PANEL, window, cx);
        div()
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &TreeUndo, window, cx| {
                if !this.undo_restore(window, cx) {
                    cx.propagate();
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(c.sidebar)
            .border_l_1()
            .border_color(c.border)
            .child(
                div().h(px(widgets::BAND)).flex_none().px_1().flex().items_center().border_b_1().border_color(c.border).child(tabs),
            )
            .when(!self.items.is_empty(), |d| {
                d.child(
                    widgets::strong(div().px_3().pt_3().pb_1().ui_title().flex().items_center().gap_2())
                        .child(icon.text_color(c.accent_text))
                        .child(div().min_w_0().truncate().child(heading)),
                )
            })
            .child(crate::motion::rise(div().flex_1().min_h_0().child(body), remaining))
    }
}
