use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::accesskit;
use gpui_kit::component::{Disableable, Icon, IconName, InteractiveElementExt, Selectable, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, Div, DragMoveEvent, ElementId, Empty, Entity, EventEmitter,
    FocusHandle, Focusable, Hsla, InteractiveElement, IntoElement, MouseButton, MouseUpEvent, ObjectFit, ParentElement,
    Render, Role, SharedString, Stateful, StatefulInteractiveElement, Styled, StyledImage, Subscription, Task, Window,
    div, img, prelude::*, px,
};

use ruqoku_core::i18n;
use ruqoku_core::project::{
    CustomField, CustomFieldKind, CustomFieldType, CustomNumber, CustomValue, Item, ItemId, ItemKind, MetaChange,
    Project, SnapshotId, SnapshotInfo, SnapshotKind, StoreError, TextKind, ValueKind, display_title,
};
use ruqoku_core::targets::{DocumentTarget, TargetStatus};
use ruqoku_core::timestamp::{self, Day, Month, Timestamp};
use ruqoku_core::workspace::InspectorTab;
use ruqoku_editor::{EditorConfig, Translate};

use crate::actions::TreeUndo;
use crate::compare_view::Versions;
use crate::notices::Notices;
use crate::project::{ProjectEvent, ProjectModel, Thumb};
use crate::theme::{chrome, parse_hex};
use crate::widgets::{self, IconButton};

#[derive(Clone, Debug, PartialEq)]
pub enum InspectorEvent {
    /// The tab or the synopsis's share of its tab changed: saved with the
    /// layout (SH-2).
    Changed,
    /// Compare was pressed for two versions of `item` (SN-6).
    Compare { item: ItemId, versions: Versions },
}

#[derive(Clone)]
struct ResizeShare;

impl Render for ResizeShare {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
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
    project: Entity<ProjectModel>,
    notices: Entity<Notices>,
    focus: FocusHandle,
    items: Vec<ItemId>,
    tab: InspectorTab,
    share: f32,
    resizing: bool,
    synopsis: Entity<TextareaState>,
    notes: Entity<TextareaState>,
    texts_of: Option<ItemId>,
    reveal: Option<PendingReveal>,
    revealed: Option<(TextKind, Range<usize>)>,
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
        share: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let synopsis = cx.new(|cx| TextareaState::new(window, cx));
        let notes = cx.new(|cx| TextareaState::new(window, cx));
        let keyword = cx.new(|cx| InputState::new(window, cx));
        let target_chars = cx.new(|cx| InputState::new(window, cx));
        let target_max = cx.new(|cx| InputState::new(window, cx));
        let snapshot_title = cx.new(|cx| InputState::new(window, cx));
        let subs = vec![
            widgets::placeholder(&synopsis, "inspector.synopsis_hint", window, cx),
            widgets::placeholder(&notes, "inspector.notes_hint", window, cx),
            widgets::placeholder(&keyword, "inspector.add_keyword", window, cx),
            widgets::placeholder(&snapshot_title, "inspector.snapshot_title", window, cx),
            cx.subscribe(&synopsis, |this: &mut Self, input, ev: &InputEvent, cx| match ev {
                InputEvent::Change => this.save_plain(TextKind::Synopsis, cx),
                InputEvent::Focus => input.update(cx, |s, cx| s.set_selection_focus(None, cx)),
                _ => {}
            }),
            cx.subscribe(&notes, |this: &mut Self, input, ev: &InputEvent, cx| match ev {
                InputEvent::Change => this.save_plain(TextKind::Notes, cx),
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
                if this.tab == InspectorTab::Snapshots
                    && this.listed_at.is_some()
                    && this.listed_at != Some(this.project.read(cx).project().revision())
                {
                    this.list_snapshots(window, cx);
                }
                cx.notify();
            }),
        ];
        let mut this = Inspector {
            project,
            notices,
            focus: cx.focus_handle(),
            items: Vec::new(),
            tab,
            share: if share.is_finite() { share.clamp(0.15, 0.85) } else { ruqoku_core::workspace::SYNOPSIS_SHARE },
            resizing: false,
            synopsis,
            notes,
            texts_of: None,
            reveal: None,
            revealed: None,
            reading: None,
            keyword,
            target_chars,
            target_max,
            synced_target: (String::new(), String::new()),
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

    pub fn share(&self) -> f32 {
        self.share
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

    fn sync_custom_inputs(&mut self, skip_focused: bool, window: &mut Window, cx: &mut Context<Self>) {
        let lang = cx.lang();
        let (fields, items): (Vec<CustomField>, Vec<Item>) = {
            let p = self.project.read(cx).project();
            (
                p.manifest().custom_fields.clone(),
                self.items.iter().filter_map(|id| p.item(id)).cloned().collect(),
            )
        };
        let mut live = HashSet::new();
        for field in &fields {
            if matches!(field.kind, CustomFieldKind::Text | CustomFieldKind::Number | CustomFieldKind::Date) {
                live.insert(field.id.clone());
            }
        }
        self.custom_inputs.retain(|id, _| live.contains(id));
        self.synced_custom.retain(|id, _| live.contains(id));
        if self.date_picker.as_ref().is_some_and(|(id, _)| {
            !fields.iter().any(|f| f.id == *id && matches!(f.kind, CustomFieldKind::Date))
        }) {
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
        let Some(field_type) = self
            .project
            .read(cx)
            .project()
            .manifest()
            .custom_field(field_id)
            .map(|f| f.kind.field_type())
        else {
            return;
        };
        let parsed: Option<Option<CustomValue>> = match field_type {
            CustomFieldType::Text => {
                if raw.trim().is_empty() {
                    Some(None)
                } else {
                    Some(Some(CustomValue::Text(raw.clone())))
                }
            }
            CustomFieldType::Number => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    Some(None)
                } else {
                    CustomNumber::parse(trimmed).map(|n| Some(CustomValue::Number(n)))
                }
            }
            CustomFieldType::Date => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    Some(None)
                } else {
                    timestamp::parse_day(trimmed).map(|d| Some(CustomValue::Date(d)))
                }
            }
            CustomFieldType::Checkbox | CustomFieldType::Choice => return,
        };
        let Some(value) = parsed else {
            self.sync_custom_inputs(false, window, cx);
            return;
        };
        let already_same = {
            let p = self.project.read(cx).project();
            p.manifest().custom_field(field_id).is_some_and(|f| {
                !self.items.is_empty()
                    && self.items.iter().all(|id| p.item(id).is_some_and(|it| it.custom_value(f) == value))
            })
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
        self.target_chars.update(cx, |s, cx| {
            s.set_placeholder(lang.t("target.chars_placeholder"), window, cx);
            if s.value().as_ref() != chars_val.as_str() {
                s.set_value(chars_val, window, cx);
            }
        });
        // An empty limit says there is none, in words: a number there, even
        // grey, would read as a limit set.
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

    fn clear_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_meta(MetaChange::Target(None), cx);
        self.sync_target_inputs(window, cx);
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
        self.reveal.take_if(|r| !items.contains(&r.id));
        self.unreveal(cx);
        self.items = items;
        self.texts_of = None;
        self.reading = None;
        self.modified = None;
        self.snapshots.clear();
        self.snapshots_of = None;
        self.selected.clear();
        self.listed_at = None;
        self.restored = None;
        self.date_picker = None;
        self.sync_target_inputs(window, cx);
        self.sync_custom_inputs(false, window, cx);
        self.load_texts(window, cx);
        self.load_details(window, cx);
        cx.notify();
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
        match self.tab {
            InspectorTab::Synopsis => {}
            InspectorTab::Metadata => {
                let members = self.project.read(cx).project().members(&self.items);
                self.project.update(cx, |m, cx| m.ensure_counted(&members, cx));
                self.load_modified(cx);
            }
            InspectorTab::Snapshots => {
                if self.snapshots_of.as_ref() != self.one() {
                    self.list_snapshots(window, cx);
                }
            }
        }
    }

    fn on_project_event(&mut self, _: &Entity<ProjectModel>, ev: &ProjectEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            ProjectEvent::PlainChanged(id, kind, text) if self.texts_of.as_ref() == Some(id) => {
                let input = if *kind == TextKind::Synopsis { &self.synopsis } else { &self.notes };
                if input.read(cx).value().as_ref() != text.as_str() {
                    let t = text.clone();
                    input.update(cx, |s, cx| s.set_value(t, window, cx));
                }
            }
            ProjectEvent::TextChanged(id) if self.one() == Some(id) => {
                self.modified = Some((id.clone(), Some(Timestamp::now())));
                if self.tab != InspectorTab::Synopsis {
                    cx.notify();
                }
            }
            ProjectEvent::Counted => cx.notify(),
            ProjectEvent::SnapshotTaken(id, _) if self.one() == Some(id) => self.list_snapshots(window, cx),
            ProjectEvent::ThumbnailDone(id) | ProjectEvent::PictureChanged(id) if self.one() == Some(id) => cx.notify(),
            _ => {}
        }
    }

    fn load_texts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        let Some(id) = self.one().filter(|id| p.item(id).is_some_and(|it| it.kind != ItemKind::Root)).cloned() else {
            for input in [self.synopsis.clone(), self.notes.clone()] {
                input.update(cx, |s, cx| s.set_value("", window, cx));
            }
            return;
        };
        let (syn, notes) = (p.plain_file(&id, TextKind::Synopsis), p.plain_file(&id, TextKind::Notes));
        let read = cx.background_spawn(async move { (syn.read(), notes.read()) });
        self.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let (syn, notes) = read.await;
            let _ = this.update_in(cx, |this: &mut Inspector, window, cx| {
                if this.one() != Some(&id) {
                    return;
                }
                match (syn, notes) {
                    (Ok(s), Ok(n)) => {
                        this.synopsis.update(cx, |st, cx| st.set_value(s, window, cx));
                        this.notes.update(cx, |st, cx| st.set_value(n, window, cx));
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
    /// now or once they are read (SR-3). The keyboard focus stays where it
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
        let input = if kind == TextKind::Synopsis { &self.synopsis } else { &self.notes };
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
        self.revealed = Some((kind, range));
        cx.on_next_frame(window, |_, window, cx| cx.on_next_frame(window, |this, _, cx| this.settle_reveal(cx)));
    }

    /// Brings the match selected last into view, now that its text is laid
    /// out, unless the writer moved the selection meanwhile. Runs two frames
    /// after the match is selected.
    pub fn settle_reveal(&mut self, cx: &mut Context<Self>) {
        let Some((kind, range)) = self.revealed.take() else { return };
        let input = if kind == TextKind::Synopsis { &self.synopsis } else { &self.notes };
        input.update(cx, |st, cx| {
            if st.selected_range() == range {
                st.set_selected_range(range, cx);
            }
        });
    }

    fn unreveal(&self, cx: &mut Context<Self>) {
        for input in [&self.synopsis, &self.notes] {
            input.update(cx, |s, cx| s.set_selection_focus(None, cx));
        }
    }

    fn save_plain(&mut self, kind: TextKind, cx: &mut Context<Self>) {
        let Some(id) = self.texts_of.clone() else { return };
        let input = if kind == TextKind::Synopsis { &self.synopsis } else { &self.notes };
        let text = input.read(cx).value().to_string();
        self.project.update(cx, |m, cx| m.save_plain(&id, kind, &text, cx));
        self.modified = Some((id, Some(Timestamp::now())));
    }

    fn set_meta(&mut self, change: MetaChange, cx: &mut Context<Self>) {
        let ids = self.items.clone();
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
        let existing =
            self.project.read(cx).project().manifest().value_named(ValueKind::Keyword, &name).map(str::to_string);
        let id = match existing {
            Some(id) => id,
            None => {
                let color = self.project.read(cx).project().manifest().fresh_color(ValueKind::Keyword);
                self.project.update(cx, |m, cx| m.add_value(ValueKind::Keyword, &name, color, cx))
            }
        };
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
    /// changing any item, such as a replace in project (SN-3).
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

    /// Asks for the compare view of two versions of the document shown
    /// (SN-6), as a snapshot's Compare button and Compare the two do.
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

    /// Restores a snapshot of a document (SN-5), as the Restore buttons of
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
                let r = this.project.update(cx, |m, cx| {
                    m.command_with_texts(cx, |p| p.restore_snapshot(&id, &current, snapshot))
                });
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
    /// its last restore is what the tree's undo would revert next (SN-5).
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

    fn drag_divider(&mut self, ev: &DragMoveEvent<ResizeShare>, _: &mut Window, cx: &mut Context<Self>) {
        let b = ev.bounds;
        let r = (ev.event.position.y - b.top()).as_f32() / b.size.height.as_f32().max(1.0);
        self.share = r.clamp(0.15, 0.85);
        self.resizing = true;
        cx.notify();
    }

    fn end_divider(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.resizing) {
            cx.emit(InspectorEvent::Changed);
        }
    }

    fn render_synopsis(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let p = self.project.read(cx).project();
        let usable = self.one().and_then(|id| p.item(id)).is_some_and(|it| it.kind != ItemKind::Root);
        if !usable {
            let msg = if self.items.len() > 1 { lang.t("inspector.several") } else { lang.t("inspector.nothing") };
            return note(msg, &c);
        }
        let ready = self.texts_of.is_some();
        let image = self.one().filter(|id| p.item(id).is_some_and(|it| it.kind == ItemKind::Image)).cloned();
        // §4.6: an image item's picture above its synopsis.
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
                Thumb::Failed(_) => frame.child(Icon::new(gpui_kit::assets::IconName::ImageOff).large().text_color(c.muted)),
            }
        });
        let label = |s: String| widgets::section_label(s, &c).pb_0p5();
        // Each text lies on the panel under its label, with no frame round
        // the space it doesn't fill; it is raised and framed while it's
        // being edited.
        let field = |state: &Entity<TextareaState>| {
            let focused = state.read(cx).focus_handle(cx).is_focused(window);
            if focused { (c.raised, c.border) } else { (c.raised.opacity(0.0), c.border.opacity(0.0)) }
        };
        let (synopsis_bg, synopsis_edge) = field(&self.synopsis);
        let (notes_bg, notes_edge) = field(&self.notes);
        div()
            .id("inspector-synopsis")
            .size_full()
            .flex()
            .flex_col()
            .px_3()
            .py_2()
            .gap_1()
            .on_drag_move(cx.listener(Self::drag_divider))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::end_divider))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::end_divider))
            .children(picture)
            // Each text is outdented by the field's inset, so it lines up
            // with the title and labels until it is edited.
            .child(label(lang.t("inspector.synopsis")))
            .child(
                div()
                    .h(gpui_kit::relative(self.share))
                    .min_h(px(60.0))
                    .mx(-FIELD_INSET)
                    .child(
                        Textarea::new(&self.synopsis)
                            .aria_label(lang.t("inspector.synopsis"))
                            .h_full()
                            .bg(synopsis_bg)
                            .border_color(synopsis_edge)
                            .rounded(px(8.0))
                            .readonly(!ready),
                    ),
            )
            .child(
                div()
                    .id("inspector-divider")
                    .h(px(16.0))
                    .flex_none()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_row_resize()
                    .child(div().absolute().left_0().right_0().top(px(7.5)).h(px(1.0)).bg(c.border))
                    .child(div().h(px(5.0)).w(px(30.0)).rounded_full().bg(c.sidebar).border_1().border_color(c.border))
                    .on_drag(ResizeShare, |d, _, _, cx| cx.new(|_| d.clone()))
                    .on_double_click(cx.listener(|this, _, _, cx| {
                        this.share = ruqoku_core::workspace::SYNOPSIS_SHARE;
                        cx.emit(InspectorEvent::Changed);
                        cx.notify();
                    })),
            )
            .child(label(lang.t("inspector.notes")))
            .child(
                div()
                    .flex_1()
                    .min_h(px(60.0))
                    .mx(-FIELD_INSET)
                    .child(
                        Textarea::new(&self.notes)
                            .aria_label(lang.t("inspector.notes"))
                            .h_full()
                            .bg(notes_bg)
                            .border_color(notes_edge)
                            .rounded(px(8.0))
                            .readonly(!ready),
                    ),
            )
            .into_any_element()
    }

    fn render_metadata(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let c = chrome(cx);
        if self.items.is_empty() {
            return note(lang.t("inspector.nothing"), &c);
        }
        let model = self.project.read(cx);
        let p = model.project();
        let items: Vec<_> = self.items.iter().filter_map(|id| p.item(id)).cloned().collect();
        if items.is_empty() || items.iter().any(|it| it.kind == ItemKind::Root) {
            return note(lang.t("inspector.no_metadata"), &c);
        }
        let m = p.manifest().clone();
        let mixed = lang.t("meta.mixed");
        let none = lang.t("meta.none");
        let label_now = widgets::common_value(&items, |it| it.label.clone());
        let status_now = widgets::common_value(&items, |it| it.status.clone());
        let (label_text, label_dot) = match &label_now {
            None => (mixed.clone(), None),
            Some(None) => (none.clone(), None),
            Some(Some(l)) => match m.label(l) {
                Some(l) => (l.name.clone(), parse_hex(&l.color)),
                None => (none.clone(), None),
            },
        };
        // A status is shown as its pill, as on the cards and in the outline,
        // so it doesn't read as a second label beside the label's dot.
        let (status_text, status_rank) = match &status_now {
            None => (mixed.clone(), None),
            Some(None) => (none.clone(), None),
            Some(Some(s)) => match m.statuses.iter().position(|st| st.id == *s) {
                Some(rank) => (m.statuses[rank].name.clone(), Some(rank)),
                None => (none.clone(), None),
            },
        };
        let weak = cx.entity().downgrade();
        let pick = move |change: MetaChange, cx: &mut App| {
            let _ = weak.update(cx, |i, cx| i.set_meta(change, cx));
        };
        let (pick1, none1) = (pick.clone(), none.clone());
        let labels: Vec<_> = m.labels.iter().map(|l| (l.id.clone(), l.name.clone())).collect();
        let label_menu = widgets::field_select("insp-label", label_text, label_dot, cx).dropdown_menu(move |menu, _, _| {
            widgets::value_menu(
                menu,
                &none1,
                &labels,
                widgets::MenuCheck::from_shared(label_now.as_ref()),
                MetaChange::Label,
                pick1.clone(),
            )
        });
        let (pick2, none2) = (pick.clone(), none.clone());
        let statuses: Vec<_> = m.statuses.iter().map(|s| (s.id.clone(), s.name.clone())).collect();
        let status_field = match status_rank {
            Some(rank) => widgets::field_select_showing(
                "insp-status",
                status_text.clone(),
                widgets::status_pill(&c, status_text, rank, m.statuses.len()),
                cx,
            ),
            None => widgets::field_select("insp-status", status_text, None, cx),
        };
        let status_menu = status_field.dropdown_menu(move |menu, _, _| {
            widgets::value_menu(
                menu,
                &none2,
                &statuses,
                widgets::MenuCheck::from_shared(status_now.as_ref()),
                MetaChange::Status,
                pick2.clone(),
            )
        });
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
                    .rounded(px(10.0))
                    .bg(color.opacity(0.14))
                    .text_xs()
                    .text_color(c.fg)
                    .child(div().size(px(6.0)).rounded_full().bg(color))
                    .child(kw.name.clone())
                    .child(
                        Button::new(SharedString::from(format!("kw-x-{k}")))
                            .ghost()
                            .xsmall()
                            .icon_tip(IconName::Close, lang.t("inspector.remove_keyword"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_meta(MetaChange::RemoveKeyword(id.clone()), cx)
                            })),
                    ),
            );
        }
        if some_differ {
            chips = chips.child(div().text_xs().text_color(c.muted).child(mixed.clone()));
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
                Button::new(SharedString::from(format!("kw-s-{id}")))
                    .ghost()
                    .xsmall()
                    .label(name)
                    .on_click(cx.listener(move |this, _, window, cx| this.add_keyword(id.clone(), window, cx))),
            );
        }
        let include = widgets::common_value(&items, |it| it.include_in_export);
        let include_on = include == Some(true);
        let basis = m.primary_count;
        let ids: Vec<ItemId> = self.items.clone();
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
                    own = own.zip(model.counts(id, cx)).map(|(a, c)| a + c.primary(basis));
                }
            }
            for id in &members {
                if model.project().is_document(id) {
                    all = all.zip(model.counts(id, cx)).map(|(a, c)| a + c.primary(basis));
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
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&input).small().aria_label(field.name.clone())),
                        )
                        .child(
                            Button::new(SharedString::from(format!("insp-cf-date-btn-{}", field.id)))
                                .ghost()
                                .xsmall()
                                .selected(picker_open)
                                .icon_tip(IconName::Calendar, lang.t("date.pick"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.toggle_date_picker(f_btn.clone(), selected_day, cx);
                                })),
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
                                widgets::DatePickerView {
                                    year: *year,
                                    month: *month,
                                    selected: selected_day,
                                    today,
                                },
                                lang,
                                &c,
                                move |delta, _, cx| {
                                    let _ = weak_shift.update(cx, |this, cx| this.shift_date_picker(delta, cx));
                                },
                                move |day, window, cx| {
                                    let _ = weak_pick.update(cx, |this, cx| this.pick_date(&f_pick, Some(day), window, cx));
                                },
                                move |window, cx| {
                                    let _ = weak_clear.update(cx, |this, cx| this.pick_date(&f_clear, None, window, cx));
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
                                MetaChange::Custom { field: f_cb.clone(), value: Some(CustomValue::Checkbox(*checked)) },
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
                    custom_rows.push(
                        metadata_row(row_id, field.name.clone(), menu.into_any_element(), &c).into_any_element(),
                    );
                }
            }
        }
        // Facts about the item rather than settings of it: a quieter, tighter
        // block at the end.
        let info = |key: &'static str, name: String, s: String| {
            let value =
                div().id("value").role(Role::Label).aria_value(s.clone()).text_xs().text_color(c.fg.opacity(0.75)).child(s);
            div()
                .id(key)
                .role(Role::Group)
                .aria_label(name.clone())
                .flex()
                .items_center()
                .gap_3()
                .h(px(22.0))
                .child(div().w(LABEL_W).flex_none().text_xs().text_color(label_ink(&c)).child(name))
                .child(div().flex_1().min_w_0().child(value))
        };
        let all_have_text = items.iter().all(|it| it.kind.has_text());
        let any_target = items.iter().any(|it| it.target.is_some());
        let single_target_progress = self.one().and_then(|_| {
            let t = items[0].target?;
            Some(TargetStatus::progress(own?, t.chars(), t.max_chars()))
        });
        // The unit after each count, so an empty limit still reads as a count to fill in.
        let unit = || div().text_xs().text_color(c.muted).child(lang.t("unit.chars_suffix"));
        let target_section = (self.one().is_some() && all_have_text).then(|| {
            let progress = single_target_progress.map(|status| {
                let percent = match status {
                    TargetStatus::Progress { percent, .. }
                    | TargetStatus::Met { percent }
                    | TargetStatus::Over { percent, .. } => percent,
                };
                let tone = match status {
                    TargetStatus::Over { .. } => c.warning,
                    TargetStatus::Met { .. } => c.success,
                    TargetStatus::Progress { .. } => c.muted,
                };
                // The target is in the field above and the count in the
                // information below, so the bar is named by its share alone.
                let summary = format!("{percent}%");
                let over_note = match status {
                    TargetStatus::Over { max, .. } => {
                        Some(lang.t_args("target.over_limit", &[("max", &lang.format_chars(max))]))
                    }
                    _ => None,
                };
                div()
                    .id("row-target-progress")
                    // Under the target it measures, in the fields' column.
                    .pl(LABEL_W + px(12.0))
                    .pt_0p5()
                    .pb_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(widgets::target_bar(status, None, 5.0, &c))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .text_xs()
                            .text_color(tone)
                            .child(summary)
                            .when_some(over_note, |d, note| d.child(div().text_color(c.warning).child(note))),
                    )
            });
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(row(
                    "row-target",
                    lang.t("inspector.target"),
                    Input::new(&self.target_chars)
                        .small()
                        .aria_label(lang.t("inspector.target"))
                        .suffix(
                            div().flex().items_center().gap_1().child(unit()).when(any_target, |d| {
                                d.child(
                                    Button::new("insp-target-clear")
                                        .ghost()
                                        .xsmall()
                                        .icon_tip(IconName::Close, lang.t("target.clear"))
                                        .on_click(cx.listener(|this, _, window, cx| this.clear_target(window, cx))),
                                )
                            }),
                        )
                        .into_any_element(),
                ))
                .children(progress)
                .child(row(
                    "row-target-max",
                    lang.t("inspector.target_max"),
                    Input::new(&self.target_max)
                        .small()
                        .aria_label(lang.t("inspector.target_max"))
                        .when(!self.target_max.read(cx).value().is_empty(), |i| i.suffix(unit()))
                        .into_any_element(),
                ))
        });
        let rule = || div().my_2().h(px(1.0)).bg(c.border);
        div()
            .id("inspector-metadata")
            .size_full()
            .overflow_y_scroll()
            .px_3()
            .py_2()
            .flex()
            .flex_col()
            .gap_1()
            .child(row("row-label", m.label_title.clone(), label_menu.into_any_element()))
            .child(row("row-status", m.status_title.clone(), status_menu.into_any_element()))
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
            .child(rule())
            .children(custom_rows)
            .child(row(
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
            .when_some(target_section, |d, t| d.child(rule()).child(t))
            .child(rule())
            .when_some(created, |d, t| {
                d.child(info("row-created", lang.t("inspector.created"), lang.format_timestamp(t)))
            })
            .when_some(modified, |d, t| {
                d.child(info("row-modified", lang.t("inspector.modified"), lang.format_timestamp(t)))
            })
            .child(info("row-chars-own", lang.t("inspector.chars_own"), count(own)))
            .when(nested, |d| d.child(info("row-chars-all", lang.t("inspector.chars_all"), count(all))))
            .into_any_element()
    }

    fn render_snapshots(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let Some(id) = self.one().filter(|id| self.project.read(cx).project().is_document(id)).cloned() else {
            let msg = if self.items.len() > 1 { lang.t("inspector.several") } else { lang.t("inspector.no_snapshots_here") };
            return note(msg, &c);
        };
        let basis = self.project.read(cx).project().manifest().primary_count;
        let now = self.project.update(cx, |m, cx| m.counts(&id, cx)).map(|c| c.primary(basis));
        let mut list =
            div().id("snap-list").role(Role::List).aria_label(lang.t("inspector.snapshots")).flex().flex_col().gap_1();
        if self.snapshots_of.as_ref() == Some(&id) && self.snapshots.is_empty() {
            list = list.child(div().text_xs().text_color(c.muted).child(lang.t("inspector.no_snapshots")));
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
            let detail = match diff {
                Some(d) => lang.t_args("inspector.snapshot_detail_diff", &[("when", &when), ("chars", &chars), ("diff", &d)]),
                None => lang.t_args("inspector.snapshot_detail", &[("when", &when), ("chars", &chars)]),
            };
            list = list.child(
                div()
                    .id(SharedString::from(format!("snap-{}", s.id.as_str())))
                    .debug_selector(move || format!("snap-row-{i}"))
                    .role(Role::ListItem)
                    .aria_label(title.clone())
                    .aria_description(detail.clone())
                    .aria_selected(selected)
                    .flex()
                    .items_center()
                    .gap_1()
                    .p_1()
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .when(selected, |d| d.bg(c.selected))
                    .when(!selected, |d| d.hover(|d| d.bg(c.hover)))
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
                            .flex_none()
                            .w(px(14.0))
                            .when(selected, |d| d.child(Icon::new(IconName::Check).small().text_color(c.accent))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(div().text_sm().truncate().child(title))
                            .child(div().text_xs().text_color(c.muted).child(detail)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                Button::new(SharedString::from(format!("snap-c-{}", s.id.as_str())))
                                    .debug_selector(move || format!("snap-compare-{i}"))
                                    .ghost()
                                    .xsmall()
                                    .icon_tip(IconName::Eye, lang.t("inspector.compare"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.compare(Versions::against_current(compared.clone()), cx)
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("snap-r-{}", s.id.as_str())))
                                    .ghost()
                                    .xsmall()
                                    .icon_tip(IconName::Undo2, lang.t("inspector.restore"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if let Some(id) = this.one().cloned() {
                                            this.restore_snapshot(id, r_id.clone(), window, cx)
                                        }
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("snap-d-{}", s.id.as_str())))
                                    .debug_selector(move || format!("snap-delete-{i}"))
                                    .ghost()
                                    .xsmall()
                                    .icon_tip(gpui_kit::assets::IconName::Trash, lang.t("inspector.delete"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.delete_snapshot(d_id.clone(), window, cx)
                                    })),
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
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .px_1()
            .child(widgets::readout("snap-selection", hint, false).flex_1().min_w_0().text_xs().text_color(c.muted))
            .child(
                Button::new("snap-compare")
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
            .p_2()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div().flex().gap_1().child(div().flex_1().child(Input::new(&self.snapshot_title).xsmall())).child(
                    Button::new("snap-take")
                        .small()
                        .label(lang.t("cmd.take_snapshot"))
                        .on_click(cx.listener(|this, _, window, cx| this.take_snapshot(window, cx))),
                ),
            )
            .when(can_undo, |d| {
                d.child(
                    div()
                        .id("snap-restored-bar")
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .rounded(px(6.0))
                        .bg(c.hover)
                        .child(div().text_xs().text_color(c.muted).child(lang.t("snapshot.restored")))
                        .child(
                            Button::new("snap-undo-restore")
                                .ghost()
                                .xsmall()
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

/// How far a medium text field sets its text in from its edge: its
/// border and padding.
const FIELD_INSET: gpui_kit::Pixels = px(11.0);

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
                .text_xs()
                .text_color(label_ink(c))
                .child(name),
        )
        .child(div().flex_1().min_w_0().min_h(px(30.0)).flex().flex_col().justify_center().child(value))
}

/// A field's name: a step nearer the text than muted grey, since small
/// labels at the interface's single weight otherwise read as faint.
fn label_ink(c: &crate::theme::Chrome) -> gpui_kit::Hsla {
    widgets::blend_hsla(c.muted, c.fg, 0.35)
}

/// The width of a metadata row's label column.
const LABEL_W: gpui_kit::Pixels = px(104.0);

fn note(msg: String, c: &crate::theme::Chrome) -> AnyElement {
    div()
        .size_full()
        .p_6()
        .flex()
        .items_center()
        .justify_center()
        .text_sm()
        .text_center()
        .text_color(c.muted)
        .child(msg)
        .into_any_element()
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
        // Under the title, what the item is: its label and status. The
        // metadata tab shows them as fields instead.
        let summary = match self.items.as_slice() {
            [one] if self.tab != InspectorTab::Metadata => p.item(one).filter(|it| it.kind != ItemKind::Root).map(|it| {
                let m = p.manifest();
                let label = it.label.as_deref().and_then(|l| m.label(l));
                let status = it.status.as_deref().and_then(|s| {
                    let i = m.statuses.iter().position(|st| st.id == s)?;
                    Some((&m.statuses[i], i, m.statuses.len()))
                });
                div()
                    .id("insp-summary")
                    .px_3()
                    .pb_1()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .text_color(c.muted)
                    .when_some(label, |d, l| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .when_some(parse_hex(&l.color), |d, col| {
                                    d.child(div().size(px(8.0)).rounded_full().bg(col))
                                })
                                .child(l.name.clone()),
                        )
                    })
                    .when_some(status, |d, (st, rank, count)| {
                        d.child(widgets::status_pill(&c, st.name.clone(), rank, count))
                    })
            }),
            _ => None,
        };
        let mut tabs = widgets::segment_track(&c).id("insp-tabs").role(Role::RadioGroup).flex_1();
        for t in InspectorTab::ALL {
            tabs = tabs.child(
                widgets::segment(
                    Button::new(SharedString::from(format!("insp-tab-{}", t.key()))).xsmall().h_6().flex_auto(),
                    self.tab == t,
                    cx,
                )
                .label(lang.t(t.key()))
                .role(Role::RadioButton)
                .toggled(self.tab == t)
                    .on_click(cx.listener(move |this, _, window, cx| this.set_tab(t, window, cx))),
            );
        }
        let body = match self.tab {
            InspectorTab::Synopsis => self.render_synopsis(window, cx),
            InspectorTab::Metadata => self.render_metadata(cx),
            InspectorTab::Snapshots => self.render_snapshots(cx),
        };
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
                div()
                    .h(px(widgets::BAND))
                    .px_2()
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(c.border)
                    .child(tabs),
            )
            .child(
                widgets::strong(div().px_3().pt_3().pb_1().text_base().truncate()).child(heading),
            )
            .children(summary)
            .child(div().flex_1().min_h_0().child(body))
    }
}
