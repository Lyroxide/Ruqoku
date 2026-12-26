//! The panel of details: what is set for the items chosen, the notes and the
//! snapshots of a document, and what it is related to.

mod comments;
mod details;
mod memos;
mod names;
pub(crate) mod paper;
mod related;
mod snapshots;

pub use comments::quoted;
pub(crate) use memos::{Written, writing};
pub use paper::MemoAct;
pub(crate) use paper::{CarriedMemo, Lift, Picture, gist, memo_menu, picture, pinned, sheet};
pub(crate) use snapshots::snapshot_title;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::time::Duration;

use gpui_kit::accesskit;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{self as text_input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{Icon, IconName, Selectable, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, Div, ElementId, Entity, EventEmitter, FocusHandle, Focusable,
    Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ObjectFit, ParentElement, Render, Role,
    SharedString, Stateful, StatefulInteractiveElement, Styled, StyledImage, Subscription, Task, Window, div, img,
    prelude::*, px,
};

use ruqoku_core::i18n;
use ruqoku_core::memos::MemoRef;
use ruqoku_core::project::{
    CustomField, CustomFieldKind, CustomFieldType, CustomValue, Item, ItemId, ItemKind, MetaChange, SnapshotId,
    SnapshotInfo, SnapshotKind, StoreError, TextKind, display_title,
};
use ruqoku_core::targets::{DocumentTarget, TargetStatus};
use ruqoku_core::timestamp::{self, Day, Month, Timestamp};
use ruqoku_core::workspace::InspectorTab;
use ruqoku_editor::{EditorConfig, Translate, Typeface, Typeset};

use crate::actions::TreeUndo;
use crate::compare_view::Versions;
use crate::notices::Notices;
use crate::popup::DropdownMenu;
use crate::project::{ProjectEvent, ProjectModel, Thumb};
use crate::scale::TypeScale;
use crate::theme::{Chrome, chrome, parse_hex};
use crate::widgets::{self, IconButton, Named};

#[derive(Clone, Debug, PartialEq)]
pub enum InspectorEvent {
    /// The tab changed: saved with the layout.
    Changed,
    /// Something was asked of a memo, which may be on the page or in the band.
    Memo(MemoRef, MemoAct),
    /// What is on a memo that is out was read or has changed.
    MemosChanged,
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
    /// The two ends of a piece of foreshadowing, by its note, side by side.
    Thread(String),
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
    /// How tall the heading is, which is as tall as that of the panel across.
    head: f32,
    /// Whether the page is at the right of the panel.
    page_right: bool,
    /// Whether a memo is held over the panel, to be let go of here.
    taking: bool,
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
        let synopsis = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 12));
        let notes = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 12));
        let keyword = cx.new(|cx| InputState::new(window, cx));
        let target_chars = cx.new(|cx| InputState::new(window, cx));
        let target_max = cx.new(|cx| InputState::new(window, cx));
        let snapshot_title = cx.new(|cx| InputState::new(window, cx));
        let subs = vec![
            widgets::placeholder(&synopsis, "inspector.synopsis_hint", window, cx),
            widgets::placeholder(&keyword, "inspector.add_keyword", window, cx),
            widgets::placeholder(&snapshot_title, "inspector.snapshot_title_short", window, cx),
            cx.subscribe(&synopsis, |this: &mut Self, input, ev: &InputEvent, cx| match ev {
                InputEvent::Change => this.save_synopsis(cx),
                InputEvent::Focus => input.update(cx, |s, cx| s.set_selection_focus(None, cx)),
                _ => {}
            }),
            cx.subscribe_in(&keyword, window, Self::on_keyword_field),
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
            head: widgets::PANEL_HEAD,
            page_right: false,
            taking: false,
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
    /// save as they are left, before the fields show other items or the
    /// window closes. A field can hear that it was left only after another
    /// item is picked, when it already shows that item.
    pub(crate) fn commit_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composing(window, cx);
        self.finish_edit_comment(window, cx);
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

    /// Where the panel stands: how tall the headings of the side panels are,
    /// and whether the page is at its right.
    pub(crate) fn set_place(&mut self, head: f32, page_right: bool, cx: &mut Context<Self>) {
        if self.head != head || self.page_right != page_right {
            self.head = head;
            self.page_right = page_right;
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
                if self.one() == Some(id) || self.comments.shows(id) =>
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
        let range = input.update(cx, |st, cx| select(st, line, range, shown_while, cx));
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
        let p = self.project.read(cx).project();
        let Some(id) = self.texts_of.clone().filter(|id| p.item(id).is_some()) else { return };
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

    fn load_modified(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.one().cloned() else { return };
        if self.modified.as_ref().is_some_and(|(m, _)| *m == id) {
            return;
        }
        let dir = self.project.read(cx).project().change_files(&id);
        let read = cx.background_spawn(async move { dir.latest_change() });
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

    /// The words that lead to the panel's parts, on the line its heading
    /// stands on. What there is to see depends on the item.
    fn render_tabs(&self, tab: InspectorTab, c: &Chrome, cx: &mut Context<Self>) -> Div {
        let lang = cx.lang();
        let p = self.project.read(cx).project();
        let document = self.one().is_some_and(|id| p.is_document(id));
        let planted = self.one().is_some_and(|id| related::lists_foreshadowing(p, id));
        let offered = |t: &InspectorTab| match t {
            InspectorTab::Details => true,
            InspectorTab::Related => document || planted,
            InspectorTab::Comments | InspectorTab::Snapshots => document,
        };
        let mut tabs = widgets::panel_tabs().id("insp-tabs").role(Role::RadioGroup).flex_1();
        for t in InspectorTab::ALL.into_iter().filter(offered) {
            let button = widgets::button(SharedString::from(format!("insp-tab-{}", t.key())))
                .debug_selector(move || format!("insp-tab-{}", t.key()))
                .named(lang.t(t.key()))
                .role(Role::RadioButton)
                .toggled(tab == t)
                .on_click(cx.listener(move |this, _, window, cx| this.set_tab(t, window, cx)));
            let word = widgets::panel_tab(button, tab == t, cx);
            // They fill the line when all of them are there.
            tabs = tabs.child(if document { word } else { word.flex_none().px(px(11.0)) });
        }
        widgets::panel_head(c).h(px(self.head)).child(tabs)
    }

    fn render_title(&self, c: &Chrome, cx: &mut Context<Self>) -> Option<Div> {
        let lang = cx.lang();
        let p = self.project.read(cx).project();
        let title = match self.items.as_slice() {
            [] => return None,
            [one] => display_title(p.item(one)?, lang),
            many => lang.t_args("pane.n_items", &[("n", &i18n::format_int(many.len()))]),
        };
        Some(
            div()
                .flex_none()
                .pt(px(14.0))
                .pb(px(6.0))
                .pl(px(16.0))
                .pr(px(6.0))
                .min_h(px(52.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    widgets::heading(title.clone(), cx)
                        .id("inspector-title")
                        .role(Role::Heading)
                        .aria_label(title)
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .children(self.status_word(c, cx)),
        )
    }
}

/// Selects a match, `range` of a `line` of the text, and shows it selected
/// while `shown_while` holds the focus. Returns what is selected then.
fn select(
    s: &mut TextareaState,
    line: usize,
    range: Range<usize>,
    shown_while: FocusHandle,
    cx: &mut Context<TextareaState>,
) -> Range<usize> {
    let text = s.value().to_string();
    let at: usize = text.split('\n').take(line).map(|l| l.len() + 1).sum();
    s.set_selected_range(at + range.start..at + range.end, cx);
    s.set_selection_focus(Some(shown_while), cx);
    s.selected_range()
}

/// Words to be pressed, in the ink of the text.
fn word_button(id: impl Into<ElementId>, text: impl Into<SharedString>, c: &Chrome) -> Stateful<Div> {
    widgets::text_link(id, text, c).text_color(c.fg)
}

/// The name of a part of the panel.
fn section_name(text: impl Into<SharedString>, c: &Chrome) -> Stateful<Div> {
    let text = text.into();
    widgets::section_label(text.clone(), c)
        .id(ElementId::Name(text.clone()))
        .role(Role::Heading)
        .aria_label(text)
        .flex_none()
        .pt(px(12.0))
        .pb(px(6.0))
        .line_height(px(24.0))
}

/// The same, with a line that sets it off from the part above.
fn section_head(text: impl Into<SharedString>, c: &Chrome) -> Stateful<Div> {
    section_name(text, c).mt(px(12.0)).border_t_1().border_color(c.border)
}

/// The ground of what is chosen among things that have buttons on them. On
/// e-paper these would be lost on black, so there it is a grey with an edge.
fn picked_ground(c: &Chrome) -> Hsla {
    c.landing()
}

fn picked<E: Styled>(e: E, c: &Chrome) -> E {
    let e = e.bg(picked_ground(c));
    if c.eink { e.border_color(c.fg) } else { e }
}

/// The colours of what stands on [`picked_ground`].
fn ink_when_picked(c: &Chrome) -> Chrome {
    if c.eink { c.clone() } else { c.chosen() }
}

fn note(msg: String, c: &Chrome) -> AnyElement {
    div().size_full().px(px(16.0)).pt(px(14.0)).ui_body().text_color(c.muted).child(msg).into_any_element()
}

impl Focusable for Inspector {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Inspector {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        let tab = self.visible_tab(cx);
        let tabs = self.render_tabs(tab, &c, cx);
        let title = self.render_title(&c, cx);
        let body = match tab {
            InspectorTab::Details => self.render_details(window, cx),
            InspectorTab::Comments => self.render_comments(cx),
            InspectorTab::Snapshots => self.render_snapshots(cx),
            InspectorTab::Related => self.render_related(cx),
        };
        let remaining = crate::motion::change("inspector-tab", Some(tab), crate::motion::PANEL, window, cx);
        let ground = if self.taking { crate::theme::over(picked_ground(&c), c.sidebar) } else { c.sidebar };
        let page_right = self.page_right;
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
            .bg(ground)
            .border_color(c.border)
            .map(|d| if page_right { d.border_r_1() } else { d.border_l_1() })
            .child(tabs)
            .children(title)
            .child(crate::motion::rise(div().flex_1().min_h_0().child(body), remaining))
    }
}
