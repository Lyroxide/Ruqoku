use std::ops::Range;

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, Icon, IconName, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, Bounds, ClickEvent, Context, DragMoveEvent, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, Pixels,
    Point, Render, Role, ScrollStrategy, SharedString, StatefulInteractiveElement, Styled, Subscription,
    UniformListScrollHandle, WeakEntity, Window, div, prelude::*, px, uniform_list,
};

use ruqoku_core::collections::{
    Collection, CollectionKind, CollectionRef, CustomRuleOp, KeywordsRuleOp, KindRuleOp, LocationRuleOp, MatchMode,
    NumCompareOp, RefRuleOp, Rule, TargetRuleOp, TextRuleField, TextRuleOp, TimeRuleField, TimeRuleOp, drop_order,
};
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::project::{
    CustomFieldKind, CustomNumber, ItemId, ItemKind, Manifest, Project, StoreError, VALUE_COLORS, display_title,
};
use ruqoku_core::timestamp::{self, Timestamp};
use ruqoku_core::workspace::ViewKind;
use ruqoku_editor::{EditorConfig, Translate};

use crate::notices::Notices;
use crate::project::{ProjectEvent, ProjectModel};
use crate::scale::TypeScale;
use crate::search::{SidebarTab, sidebar_tabs};
use crate::theme::{Chrome, chrome, parse_hex};
use crate::tree::DraggedItems;
use crate::widgets::{self, IconButton};

const COLLECTION_ROW: f32 = widgets::LIST_ROW;
const MEMBER_ROW: f32 = widgets::LIST_ROW;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CollectionsEvent {
    ShowSidebar(SidebarTab),
    OpenItem { item: ItemId, focus: bool },
    OpenInNext(ItemId),
    OpenCollection { collection: CollectionRef, view: Option<ViewKind> },
    SelectionChanged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum RuleField {
    Title,
    Text,
    Synopsis,
    Notes,
    Label,
    Status,
    Keywords,
    Kind,
    Characters,
    Target,
    Created,
    Modified,
    Location,
    IncludeInExport,
    Custom(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RuleOp {
    Contains,
    NotContains,
    Matches,
    Equals,
    Is,
    IsNot,
    IsEmpty,
    Includes,
    NotIncludes,
    Gt,
    Lt,
    IsSet,
    IsMet,
    IsNotMet,
    Before,
    After,
    WithinDays,
    Inside,
    NotInside,
    IsOn,
    IsOff,
    IsChecked,
    IsNotChecked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ValueKindControl {
    None,
    Text,
    Number,
    Days,
    Date,
    Label,
    Status,
    Keyword,
    Kind,
    Location,
    Choice(String),
}

struct RuleRow {
    field: RuleField,
    op: RuleOp,
    choice: String,
    input: Entity<InputState>,
}

enum CollectionEditorKind {
    Manual,
    Rules { match_mode: MatchMode, rules: Vec<RuleRow> },
}

struct CollectionEditor {
    id: Option<String>,
    name: Entity<InputState>,
    color: Option<String>,
    kind: CollectionEditorKind,
    error: Option<&'static str>,
    _subs: Vec<Subscription>,
}

pub struct CollectionsPanel {
    project: Entity<ProjectModel>,
    notices: Entity<Notices>,
    focus: FocusHandle,
    selected: CollectionRef,
    member_selection: Vec<ItemId>,
    member_cursor: Option<ItemId>,
    member_anchor: Option<ItemId>,
    editing: Option<CollectionEditor>,
    member_drop: Option<(ItemId, bool)>,
    scroll: UniformListScrollHandle,
    _subs: Vec<Subscription>,
}

impl EventEmitter<CollectionsEvent> for CollectionsPanel {}

impl Focusable for CollectionsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CollectionsPanel {
    pub fn new(
        project: Entity<ProjectModel>,
        notices: Entity<Notices>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subs = vec![
            cx.observe(&project, |this: &mut Self, _, cx| {
                this.reconcile_selection(cx);
                cx.notify();
            }),
            cx.subscribe(&project, |this: &mut Self, _, ev: &ProjectEvent, cx| match ev {
                ProjectEvent::TextChanged(_)
                | ProjectEvent::Counted
                | ProjectEvent::PlainChanged(..)
                | ProjectEvent::PlainSaved(_) => {
                    this.reconcile_selection(cx);
                    cx.notify();
                }
                _ => {}
            }),
            cx.observe_global::<EditorConfig>(|_, cx| cx.notify()),
        ];
        CollectionsPanel {
            project,
            notices,
            focus: cx.focus_handle(),
            selected: CollectionRef::RecentlyEdited,
            member_selection: Vec::new(),
            member_cursor: None,
            member_anchor: None,
            editing: None,
            member_drop: None,
            scroll: UniformListScrollHandle::new(),
            _subs: subs,
        }
    }

    pub fn selected_collection(&self) -> &CollectionRef {
        &self.selected
    }

    pub fn select_collection(&mut self, col: CollectionRef, cx: &mut Context<Self>) {
        if self.selected != col {
            self.selected = col;
            self.member_selection.clear();
            self.member_cursor = None;
            self.member_anchor = None;
            self.member_drop = None;
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
            cx.emit(CollectionsEvent::SelectionChanged);
        }
        cx.notify();
    }

    pub fn selection(&self) -> Vec<ItemId> {
        self.member_selection.clone()
    }

    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    pub fn editor_name_input(&self) -> Option<Entity<InputState>> {
        self.editing.as_ref().map(|e| e.name.clone())
    }

    pub fn members(&mut self, cx: &mut Context<Self>) -> Vec<ItemId> {
        let selected = self.selected.clone();
        self.project.update(cx, |p, cx| p.collection_members(&selected, cx))
    }

    fn reconcile_selection(&mut self, cx: &mut Context<Self>) {
        if let CollectionRef::User(id) = &self.selected
            && self.project.read(cx).project().collection(id).is_none()
        {
            self.selected = CollectionRef::RecentlyEdited;
            self.member_selection.clear();
            self.member_cursor = None;
            self.member_anchor = None;
            cx.emit(CollectionsEvent::SelectionChanged);
            return;
        }
        let p = self.project.read(cx).project();
        let before = self.member_selection.len();
        self.member_selection.retain(|id| p.item(id).is_some() && !p.in_trash(id));
        if self.member_cursor.as_ref().is_some_and(|id| !self.member_selection.contains(id)) {
            self.member_cursor = self.member_selection.first().cloned();
        }
        if self.member_selection.len() != before {
            cx.emit(CollectionsEvent::SelectionChanged);
        }
    }

    pub fn start_create_manual(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_editor(None, String::new(), None, CollectionKind::Manual { items: Vec::new() }, window, cx);
    }

    pub fn start_create_rules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let default_rule = default_rule_for_project(self.project.read(cx).project());
        self.open_editor(
            None,
            String::new(),
            None,
            CollectionKind::Rules { match_mode: MatchMode::All, rules: vec![default_rule] },
            window,
            cx,
        );
    }

    pub fn start_edit(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(col) = self.project.read(cx).project().collection(id).cloned() else { return };
        self.open_editor(Some(col.id), col.name, col.color, col.kind, window, cx);
    }

    fn open_editor(
        &mut self,
        id: Option<String>,
        name_val: String,
        color: Option<String>,
        kind: CollectionKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let placeholder = cx.t("collection.name_placeholder");
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(name_val));
        let subs = vec![cx.subscribe_in(&name, window, |this: &mut Self, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.save_edit(cx);
            }
        })];
        name.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        let kind = match kind {
            CollectionKind::Manual { .. } => CollectionEditorKind::Manual,
            CollectionKind::Rules { match_mode, rules } => {
                let manifest = self.project.read(cx).project().manifest().clone();
                let rows = rules.iter().map(|r| RuleRow::from_rule(r, &manifest, window, cx)).collect();
                CollectionEditorKind::Rules { match_mode, rules: rows }
            }
        };
        self.editing = Some(CollectionEditor {
            id,
            name,
            color,
            kind,
            error: None,
            _subs: subs,
        });
        cx.notify();
    }

    pub fn cancel_edit(&mut self, cx: &mut Context<Self>) {
        if self.editing.take().is_some() {
            cx.notify();
        }
    }

    pub fn save_edit(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(ed) = self.editing.as_mut() else { return false };
        let name = ed.name.read(cx).value().trim().to_string();
        if name.is_empty() {
            ed.error = Some(StoreError::EmptyName.key());
            cx.notify();
            return false;
        }
        let kind = match &ed.kind {
            CollectionEditorKind::Rules { match_mode, rules } => {
                let manifest = self.project.read(cx).project().manifest();
                let mut parsed = Vec::with_capacity(rules.len());
                for row in rules {
                    match row.to_rule(manifest, cx) {
                        Ok(rule) => parsed.push(rule),
                        Err(key) => {
                            ed.error = Some(key);
                            cx.notify();
                            return false;
                        }
                    }
                }
                CollectionKind::Rules { match_mode: *match_mode, rules: parsed }
            }
            // Members added or moved while the editor is open stay.
            CollectionEditorKind::Manual => {
                let live = ed.id.as_deref().and_then(|id| self.project.read(cx).project().collection(id));
                let items = match live.map(|c| &c.kind) {
                    Some(CollectionKind::Manual { items }) => items.clone(),
                    _ => Vec::new(),
                };
                CollectionKind::Manual { items }
            }
        };
        let color = ed.color.clone();
        let existing_id = ed.id.clone();

        let res = match existing_id {
            Some(id) => self
                .project
                .update(cx, |p, cx| p.update_collection(&id, &name, color, kind, cx))
                .map(|()| id),
            None => self.project.update(cx, |p, cx| p.create_collection(&name, color, kind, cx)),
        };
        match res {
            Ok(id) => {
                self.editing = None;
                self.select_collection(CollectionRef::User(id), cx);
                cx.notify();
                true
            }
            Err(e) => {
                if let Some(ed) = self.editing.as_mut() {
                    ed.error = Some(e.key());
                }
                cx.notify();
                false
            }
        }
    }

    pub fn delete_collection(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.project.read(cx).project().collection(id).map(|c| c.name.clone()) else { return };
        let lang = cx.lang();
        let msg = lang.t_args("collection.delete_confirm", &[("name", &name)]);
        let confirmed =
            widgets::confirm(&msg, Some(&lang.t("collection.delete_detail")), "inspector.delete", window, cx);
        let id = id.to_string();
        cx.spawn(async move |this, cx| {
            if confirmed.await {
                let _ = this.update(cx, |this: &mut Self, cx| this.remove_collection(&id, &name, cx));
            }
        })
        .detach();
    }

    fn remove_collection(&mut self, id: &str, name: &str, cx: &mut Context<Self>) {
        match self.project.update(cx, |p, cx| p.delete_collection(id, cx)) {
            Ok(()) => {
                if self.editing.as_ref().and_then(|e| e.id.as_deref()) == Some(id) {
                    self.editing = None;
                }
                if self.selected == CollectionRef::User(id.to_string()) {
                    self.select_collection(CollectionRef::RecentlyEdited, cx);
                }
                let msg = cx.t_args("collection.deleted", &[("name", name)]);
                self.notices.update(cx, |n, cx| n.text(msg, cx));
                cx.notify();
            }
            Err(e) => self.notices.update(cx, |n, cx| n.text(cx.t(e.key()), cx)),
        }
    }

    pub fn drop_on_collection(&mut self, col_id: &str, items: &[ItemId], cx: &mut Context<Self>) {
        let name = self.project.read(cx).project().collection(col_id).map(|c| c.name.clone()).unwrap_or_default();
        match self.project.update(cx, |p, cx| p.add_to_collection(col_id, items, cx)) {
            Ok(0) => {
                let msg = cx.t_args("collection.already_in", &[("name", &name)]);
                self.notices.update(cx, |n, cx| n.text(msg, cx));
            }
            Ok(n) => {
                let msg = cx.t_args("collection.added", &[("n", &i18n::format_int(n)), ("name", &name)]);
                self.notices.update(cx, |n, cx| n.text(msg, cx));
            }
            Err(e) => self.notices.update(cx, |n, cx| n.text(cx.t(e.key()), cx)),
        }
        cx.notify();
    }

    pub fn drop_on_member(&mut self, target: &ItemId, before: bool, items: &[ItemId], cx: &mut Context<Self>) {
        self.member_drop = None;
        let Some(col_id) = self.selected_manual_id(cx) else {
            cx.notify();
            return;
        };
        if items.is_empty() || (items.len() == 1 && &items[0] == target) {
            cx.notify();
            return;
        }
        let current = self.project.read(cx).project().manual_collection_members(&col_id);
        let order = drop_order(&current, items, |rest| {
            let pos = rest.iter().position(|id| id == target)?;
            Some(if before { pos } else { pos + 1 })
        });
        if let Err(e) = self
            .project
            .update(cx, |p, cx| p.command(cx, |s| s.place_in_collection(&col_id, items, &order, &[])))
        {
            self.notices.update(cx, |n, cx| n.text(cx.t(e.key()), cx));
        }
        cx.notify();
    }

    pub fn remove_members(&mut self, items: &[ItemId], cx: &mut Context<Self>) {
        let Some(col_id) = self.selected_manual_id(cx) else { return };
        if items.is_empty() {
            return;
        }
        let before_members = self.project.read(cx).project().manual_collection_members(&col_id);
        let first_idx = before_members.iter().position(|id| items.contains(id));
        match self.project.update(cx, |p, cx| p.remove_from_collection(&col_id, items, cx)) {
            Ok(_) => {
                let after = self.project.read(cx).project().manual_collection_members(&col_id);
                let next = first_idx.and_then(|i| after.get(i.min(after.len().saturating_sub(1)))).cloned();
                match next {
                    Some(id) => self.select_member_only(&id, cx),
                    None => {
                        self.member_selection.clear();
                        self.member_cursor = None;
                        self.member_anchor = None;
                        cx.emit(CollectionsEvent::SelectionChanged);
                    }
                }
            }
            Err(e) => self.notices.update(cx, |n, cx| n.text(cx.t(e.key()), cx)),
        }
        cx.notify();
    }

    fn selected_manual_id(&self, cx: &App) -> Option<String> {
        let CollectionRef::User(id) = &self.selected else { return None };
        let col = self.project.read(cx).project().collection(id)?;
        matches!(col.kind, CollectionKind::Manual { .. }).then(|| id.clone())
    }

    fn select_member_only(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        let changed = self.member_selection.as_slice() != std::slice::from_ref(id);
        self.member_selection = vec![id.clone()];
        self.member_cursor = Some(id.clone());
        self.member_anchor = Some(id.clone());
        if changed {
            cx.emit(CollectionsEvent::SelectionChanged);
        }
        cx.notify();
    }

    fn toggle_member_selected(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        match self.member_selection.iter().position(|s| s == id) {
            Some(i) => {
                self.member_selection.remove(i);
            }
            None => self.member_selection.push(id.clone()),
        }
        self.member_cursor = Some(id.clone());
        self.member_anchor = Some(id.clone());
        cx.emit(CollectionsEvent::SelectionChanged);
        cx.notify();
    }

    fn select_member_range(&mut self, id: &ItemId, members: &[ItemId], cx: &mut Context<Self>) {
        let anchor = self.member_anchor.clone().unwrap_or_else(|| id.clone());
        let (Some(a), Some(b)) = (members.iter().position(|r| *r == anchor), members.iter().position(|r| r == id))
        else {
            return self.select_member_only(id, cx);
        };
        let (lo, hi) = (a.min(b), a.max(b));
        self.member_selection = members[lo..=hi].to_vec();
        self.member_cursor = Some(id.clone());
        cx.emit(CollectionsEvent::SelectionChanged);
        cx.notify();
    }

    fn click_member(&mut self, id: &ItemId, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = ev.modifiers();
        self.focus.focus(window, cx);
        if ev.click_count() >= 2 && !m.modified() {
            self.select_member_only(id, cx);
            cx.emit(CollectionsEvent::OpenItem { item: id.clone(), focus: true });
            return;
        }
        if m.alt {
            self.select_member_only(id, cx);
            cx.emit(CollectionsEvent::OpenInNext(id.clone()));
        } else if m.secondary(cx) {
            self.toggle_member_selected(id, cx);
        } else if m.shift {
            let members = self.members(cx);
            self.select_member_range(id, &members, cx);
        } else {
            self.select_member_only(id, cx);
            cx.emit(CollectionsEvent::OpenItem { item: id.clone(), focus: false });
        }
    }

    fn drag_over_member(&mut self, id: &ItemId, pos: Point<Pixels>, b: Bounds<Pixels>, cx: &mut Context<Self>) {
        if self.selected_manual_id(cx).is_none() {
            return;
        }
        if !b.contains(&pos) {
            if self.member_drop.as_ref().is_some_and(|(d, _)| d == id) {
                self.member_drop = None;
                cx.notify();
            }
            return;
        }
        let before = (pos.y - b.top()).as_f32() < b.size.height.as_f32() * 0.5;
        let next = Some((id.clone(), before));
        if self.member_drop != next {
            self.member_drop = next;
            cx.notify();
        }
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.editing.is_some() {
            return;
        }
        match ev.keystroke.key.as_str() {
            "backspace" | "delete" if !ev.keystroke.modifiers.modified() => {
                if self.selected_manual_id(cx).is_some() && !self.member_selection.is_empty() {
                    let ids = self.member_selection.clone();
                    self.remove_members(&ids, cx);
                    cx.stop_propagation();
                }
            }
            "up" | "down" => {
                let members = self.members(cx);
                if members.is_empty() {
                    return;
                }
                let step: isize = if ev.keystroke.key == "up" { -1 } else { 1 };
                let cur = self.member_cursor.as_ref().and_then(|c| members.iter().position(|m| m == c));
                let next = match cur {
                    Some(i) => (i as isize + step).clamp(0, members.len() as isize - 1) as usize,
                    None => 0,
                };
                let id = members[next].clone();
                self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
                if ev.keystroke.modifiers.shift {
                    self.select_member_range(&id, &members, cx);
                } else {
                    self.select_member_only(&id, cx);
                }
                cx.stop_propagation();
            }
            "enter" if !ev.keystroke.modifiers.modified() => {
                if let Some(id) = self.member_cursor.clone().or_else(|| self.member_selection.first().cloned()) {
                    cx.emit(CollectionsEvent::OpenItem { item: id, focus: true });
                    cx.stop_propagation();
                }
            }
            _ => {}
        }
    }

    fn add_rule_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let default = default_rule_for_project(self.project.read(cx).project());
        let manifest = self.project.read(cx).project().manifest().clone();
        let row = RuleRow::from_rule(&default, &manifest, window, cx);
        if let Some(ed) = self.editing.as_mut()
            && let CollectionEditorKind::Rules { rules, .. } = &mut ed.kind
        {
            rules.push(row);
            ed.error = None;
            cx.notify();
        }
    }

    fn remove_rule_row(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(ed) = self.editing.as_mut()
            && let CollectionEditorKind::Rules { rules, .. } = &mut ed.kind
            && index < rules.len()
        {
            rules.remove(index);
            ed.error = None;
            cx.notify();
        }
    }

    fn set_rule_field(&mut self, index: usize, field: RuleField, window: &mut Window, cx: &mut Context<Self>) {
        let manifest = self.project.read(cx).project().manifest().clone();
        if let Some(ed) = self.editing.as_mut()
            && let CollectionEditorKind::Rules { rules, .. } = &mut ed.kind
            && let Some(row) = rules.get_mut(index)
        {
            let ops = valid_ops(&field, &manifest);
            let op = ops.first().copied().unwrap_or(RuleOp::Contains);
            row.field = field;
            row.op = op;
            row.reset_value_for_op(&manifest, window, cx);
            ed.error = None;
            cx.notify();
        }
    }

    fn set_rule_op(&mut self, index: usize, op: RuleOp, window: &mut Window, cx: &mut Context<Self>) {
        let manifest = self.project.read(cx).project().manifest().clone();
        if let Some(ed) = self.editing.as_mut()
            && let CollectionEditorKind::Rules { rules, .. } = &mut ed.kind
            && let Some(row) = rules.get_mut(index)
        {
            let old_kind = value_control_kind(&row.field, row.op, &manifest);
            let new_kind = value_control_kind(&row.field, op, &manifest);
            row.op = op;
            if old_kind != new_kind {
                row.reset_value_for_op(&manifest, window, cx);
            }
            ed.error = None;
            cx.notify();
        }
    }

    fn set_rule_choice(&mut self, index: usize, value: String, cx: &mut Context<Self>) {
        if let Some(ed) = self.editing.as_mut()
            && let CollectionEditorKind::Rules { rules, .. } = &mut ed.kind
            && let Some(row) = rules.get_mut(index)
        {
            row.choice = value;
            ed.error = None;
            cx.notify();
        }
    }

    fn render_collection_list(&mut self, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let accent = c.accent;
        let weak = cx.entity().downgrade();
        let (recent_count, search_count, user_cols): (usize, usize, Vec<(Collection, usize)>) =
            self.project.update(cx, |m, cx| {
                let rc = m.collection_members(&CollectionRef::RecentlyEdited, cx).len();
                let sc = m.collection_members(&CollectionRef::SearchResults, cx).len();
                let cols: Vec<Collection> = m.project().collections().to_vec();
                let list = cols
                    .into_iter()
                    .map(|col| {
                        let count = m.collection_members(&CollectionRef::User(col.id.clone()), cx).len();
                        (col, count)
                    })
                    .collect();
                (rc, sc, list)
            });

        let mut list = div()
            .id("col-list")
            .flex_none()
            .max_h(px(COLLECTION_ROW * 8.0))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            // The first row 6 px under the band, where the other sidebar
            // tabs' first field stands.
            .pt_1p5()
            .pb_1()
            .border_b_1()
            .border_color(c.border);

        for (col_ref, id_str, icon, label, count) in [
            (
                CollectionRef::RecentlyEdited,
                "col-builtin-recent",
                IconName::Calendar,
                lang.t("collection.recently_edited"),
                recent_count,
            ),
            (
                CollectionRef::SearchResults,
                "col-builtin-search",
                IconName::Search,
                lang.t("collection.search_results"),
                search_count,
            ),
        ] {
            let selected = self.selected == col_ref;
            let click_ref = col_ref.clone();
            let menu_ref = col_ref.clone();
            let weak_menu = weak.clone();
            let row = div()
                .id(id_str)
                .role(Role::ListBoxOption)
                .aria_label(label.clone())
                .aria_selected(selected)
                .h(px(COLLECTION_ROW))
                .mx_1()
                .px_2()
                .rounded(px(6.0))
                .flex()
                .items_center()
                .gap_1()
                .ui_body()
                .cursor_pointer()
                .when(selected, |d| d.bg(c.selected))
                .when(!selected, |d| d.hover(|d| d.bg(c.hover)))
                .child(Icon::new(icon).small().text_color(c.muted))
                .child(div().flex_1().min_w_0().truncate().child(label))
                .child(div().flex_none().ui_small().text_color(c.muted).child(i18n::format_int(count)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.focus.focus(window, cx);
                    this.select_collection(click_ref.clone(), cx);
                }))
                .context_menu(move |menu, _, cx| collection_context_menu(&weak_menu, &menu_ref, false, menu, cx));
            list = list.child(row);
        }

        if !user_cols.is_empty() {
            // Edge to edge, as every other hairline in the sidebar runs.
            list = list.child(div().my_1().h(px(1.0)).bg(c.border));
        }

        for (col, count) in user_cols {
            let col_ref = CollectionRef::User(col.id.clone());
            let selected = self.selected == col_ref;
            let is_manual = matches!(col.kind, CollectionKind::Manual { .. });
            let dot = col.color.as_deref().and_then(parse_hex);
            let icon = if is_manual { IconName::BookOpen } else { IconName::Settings2 };
            let click_ref = col_ref.clone();
            let menu_ref = col_ref.clone();
            let drop_id = col.id.clone();
            let weak_menu = weak.clone();
            let row = div()
                .id(SharedString::from(format!("col-user-{}", col.id)))
                .debug_selector(|| format!("col-user-{}", col.id))
                .role(Role::ListBoxOption)
                .aria_label(col.name.clone())
                .aria_selected(selected)
                .h(px(COLLECTION_ROW))
                .mx_1()
                .px_2()
                .rounded(px(6.0))
                .flex()
                .items_center()
                .gap_1()
                .ui_body()
                .cursor_pointer()
                .when(selected, |d| d.bg(c.selected))
                .when(!selected, |d| d.hover(|d| d.bg(c.hover)))
                .when_some(dot, |d, color| d.child(div().size(px(8.0)).flex_none().rounded_full().bg(color)))
                .child(Icon::new(icon).small().text_color(c.muted))
                .child(div().flex_1().min_w_0().truncate().child(col.name.clone()))
                .child(div().flex_none().ui_small().text_color(c.muted).child(i18n::format_int(count)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.focus.focus(window, cx);
                    this.select_collection(click_ref.clone(), cx);
                }))
                .when(is_manual, |d| {
                    d.drag_over::<DraggedItems>(move |s, _, _, _| s.border_1().border_color(accent).bg(accent.opacity(0.12)))
                        .on_drop(cx.listener(move |this, dragged: &DraggedItems, _, cx| {
                            this.drop_on_collection(&drop_id, &dragged.items, cx);
                        }))
                })
                .context_menu(move |menu, _, cx| collection_context_menu(&weak_menu, &menu_ref, true, menu, cx));
            list = list.child(row);
        }

        list.into_any_element()
    }

    fn render_editor(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ed = self.editing.as_ref()?;
        let lang = cx.lang();
        let name_input = ed.name.clone();
        let current_color = ed.color.clone();
        let error = ed.error.map(|k| lang.t(k));

        let mut swatches = div().flex().flex_wrap().items_center().gap_1();
        let none_selected = current_color.is_none();
        swatches = swatches.child(
            div()
                .id("col-color-none")
                .role(Role::RadioButton)
                .aria_label(lang.t("settings.clear_colour"))
                .aria_selected(none_selected)
                .size(px(18.0))
                .rounded_full()
                .border_1()
                .border_color(if none_selected { c.accent } else { c.border })
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(Icon::new(IconName::Close).small().text_color(c.muted))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(ed) = this.editing.as_mut() {
                        ed.color = None;
                        cx.notify();
                    }
                })),
        );
        for (i, &hex) in VALUE_COLORS.iter().enumerate() {
            let Some(color) = parse_hex(hex) else { continue };
            let selected = current_color.as_deref().is_some_and(|cur| cur.eq_ignore_ascii_case(hex));
            swatches = swatches.child(
                div()
                    .id(SharedString::from(format!("col-color-{i}")))
                    .role(Role::RadioButton)
                    .aria_label(hex)
                    .aria_selected(selected)
                    .size(px(18.0))
                    .rounded_full()
                    .border_2()
                    .border_color(if selected { c.fg } else { color })
                    .bg(color)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(ed) = this.editing.as_mut() {
                            ed.color = Some(hex.to_string());
                            cx.notify();
                        }
                    })),
            );
        }

        let mut box_el = div()
            .id("col-editor")
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .border_b_1()
            .border_color(c.border)
            .bg(c.bg.opacity(0.6))
            .on_action(cx.listener(|this, _: &Escape, _, cx| this.cancel_edit(cx)))
            .child(Input::new(&name_input).small().aria_label(lang.t("collection.name_placeholder")))
            .child(swatches);

        if let CollectionEditorKind::Rules { match_mode, rules } = &ed.kind {
            let mode_row = widgets::choices(
                "col-match-mode",
                [
                    (MatchMode::All, lang.t("collection.match_all"), true),
                    (MatchMode::Any, lang.t("collection.match_any"), true),
                ],
                *match_mode,
                cx,
                |this: &mut Self, mode, _, cx| {
                    if let Some(ed) = this.editing.as_mut()
                        && let CollectionEditorKind::Rules { match_mode, .. } = &mut ed.kind
                    {
                        *match_mode = mode;
                        cx.notify();
                    }
                },
            );
            box_el = box_el.child(mode_row);

            let (manifest, containers) = {
                let p = self.project.read(cx).project();
                (p.manifest().clone(), containers_in_tree(p, lang))
            };
            let weak = cx.entity().downgrade();
            let mut rules_col = div().id("col-rules-scroll").max_h(px(220.0)).overflow_y_scroll().flex().flex_col().gap_1p5();
            for (idx, row) in rules.iter().enumerate() {
                rules_col = rules_col.child(render_rule_row(idx, row, &manifest, &containers, &weak, lang, c, cx));
            }
            box_el = box_el.child(rules_col).child(
                div().child(
                    widgets::button("col-add-rule")
                        .ghost()
                        .small()
                        .icon(IconName::Plus)
                        .label(lang.t("collection.add_rule"))
                        .on_click(cx.listener(|this, _, window, cx| this.add_rule_row(window, cx))),
                ),
            );
        }

        if let Some(err) = error {
            box_el = box_el.child(widgets::readout("col-editor-error", err, true).ui_small().text_color(c.danger));
        }

        let actions = div()
            .flex()
            .items_center()
            .justify_end()
            .gap_1()
            .child(
                widgets::button("col-edit-cancel")
                    .ghost()
                    .small()
                    .label(lang.t("common.cancel"))
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_edit(cx))),
            )
            .child(
                widgets::button("col-edit-save")
                    .primary()
                    .small()
                    .label(lang.t("collection.save"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.save_edit(cx);
                    })),
            );

        Some(box_el.child(actions).into_any_element())
    }

    fn render_members_header(&self, count: usize, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let (title, dot, edit_id) = match &self.selected {
            CollectionRef::RecentlyEdited => (lang.t("collection.recently_edited"), None, None),
            CollectionRef::SearchResults => (lang.t("collection.search_results"), None, None),
            CollectionRef::User(id) => match self.project.read(cx).project().collection(id) {
                Some(col) => (col.name.clone(), col.color.as_deref().and_then(parse_hex), Some(col.id.clone())),
                None => (String::new(), None, None),
            },
        };
        let col_cont = self.selected.clone();
        let col_cards = self.selected.clone();
        let col_outline = self.selected.clone();
        // On the rows' margin, its name in the sections' heading style.
        div()
            .flex_none()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(c.border)
            .flex()
            .items_center()
            .justify_between()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .when_some(dot, |d, color| d.child(div().size(px(8.0)).flex_none().rounded_full().bg(color)))
                    .child(widgets::section_label(title, c).min_w_0().truncate())
                    .child(div().flex_none().ui_small().text_color(c.muted).child(i18n::format_int(count))),
            )
            // The views' own icons, as the pane's view switch draws them.
            .child(
                widgets::trailing_icons(widgets::icon_run())
                    .child(
                        crate::widgets::bar_icon("col-open-continuous")
                            .icon_tip(gpui_kit::assets::IconName::Files, lang.t("tree.open_continuous"))
                            .disabled(count == 0)
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(CollectionsEvent::OpenCollection {
                                    collection: col_cont.clone(),
                                    view: Some(ViewKind::Continuous),
                                });
                            })),
                    )
                    .child(
                        crate::widgets::bar_icon("col-open-cards")
                            .icon_tip(gpui_kit::assets::IconName::LayoutGrid, lang.t("tree.open_cards"))
                            .disabled(count == 0)
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(CollectionsEvent::OpenCollection {
                                    collection: col_cards.clone(),
                                    view: Some(ViewKind::Cards),
                                });
                            })),
                    )
                    .child(
                        crate::widgets::bar_icon("col-open-outline")
                            .icon_tip(gpui_kit::assets::IconName::ListTree, lang.t("tree.open_outline"))
                            .disabled(count == 0)
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(CollectionsEvent::OpenCollection {
                                    collection: col_outline.clone(),
                                    view: Some(ViewKind::Outline),
                                });
                            })),
                    )
                    .when_some(edit_id, |d, id| {
                        d.child(
                            crate::widgets::bar_icon("col-edit-current")
                                .icon_tip(IconName::Settings, lang.t("collection.edit"))
                                .on_click(cx.listener(move |this, _, window, cx| this.start_edit(&id, window, cx))),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_member_rows(&mut self, members: &[ItemId], range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let c = chrome(cx);
        let dragging = cx.has_active_drag();
        let is_manual = self.selected_manual_id(cx).is_some();
        let weak = cx.entity().downgrade();
        let slice = members.get(range).unwrap_or_default();

        let counts: Vec<Option<usize>> = self.project.update(cx, |m, cx| {
            let basis = m.project().manifest().primary_count;
            let mut out = Vec::with_capacity(slice.len());
            let mut unknown = Vec::new();
            for id in slice {
                if !m.project().is_document(id) {
                    out.push(None);
                    continue;
                }
                match m.counts(id, cx) {
                    Some(cnt) => out.push(Some(cnt.primary(basis))),
                    None => {
                        unknown.push(id.clone());
                        out.push(None);
                    }
                }
            }
            if !unknown.is_empty() {
                m.ensure_counted(&unknown, cx);
            }
            out
        });

        let p = self.project.read(cx).project();
        let mut out = Vec::with_capacity(slice.len());
        for (id, chars) in slice.iter().zip(counts) {
            let Some(it) = p.item(id) else { continue };
            let selected = self.member_selection.contains(id);
            let icon: Icon = match it.kind {
                ItemKind::Text => IconName::FileText.into(),
                ItemKind::Image => gpui_kit::assets::IconName::Image.into(),
                ItemKind::Webpage => widgets::page_icon(it.webpage.as_ref()).into(),
                _ => IconName::Folder.into(),
            };
            let title = display_title(it, lang);
            let dot = it.label.as_deref().and_then(|l| p.manifest().label(l)).and_then(|l| parse_hex(&l.color));
            let dragged: Vec<ItemId> = if selected { self.member_selection.clone() } else { vec![id.clone()] };
            let drag_label = match dragged.as_slice() {
                [one] => p.item(one).map(|i| display_title(i, lang)).unwrap_or_default(),
                many => lang.t_args("tree.n_items", &[("n", &i18n::format_int(many.len()))]),
            };
            let drop_before = self.member_drop.as_ref().filter(|(d, _)| dragging && d == id).map(|(_, b)| *b);
            let (id_click, id_mid, id_right, id_move, id_drop, id_menu) =
                (id.clone(), id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
            let weak_menu = weak.clone();

            let mut row = div()
                .id(SharedString::from(format!("col-member-{id}")))
                .role(Role::ListBoxOption)
                .aria_label(title.clone())
                .aria_selected(selected)
                .relative()
                .h(px(MEMBER_ROW))
                // The list's width, so the counts stand in a column at its end.
                .w_full()
                .px_2()
                .rounded(px(6.0))
                .flex()
                .items_center()
                .gap_1()
                .ui_body()
                .cursor_pointer()
                .when(selected, |d| d.bg(c.selected))
                .when(!selected, |d| d.hover(|d| d.bg(c.hover)))
                .child(icon.small().text_color(c.muted))
                .when_some(dot, |d, color| d.child(div().size(px(7.0)).flex_none().rounded_full().bg(color)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .when(it.title.trim().is_empty(), |d| d.text_color(c.muted))
                        .child(title),
                )
                .when_some(chars, |d, n| {
                    d.child(div().flex_none().ui_small().text_color(c.muted).child(i18n::format_int(n)))
                })
                .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                    this.click_member(&id_click, ev, window, cx);
                }))
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                        this.select_member_only(&id_mid, cx);
                        cx.emit(CollectionsEvent::OpenInNext(id_mid.clone()));
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                        this.focus.focus(window, cx);
                        if !this.member_selection.contains(&id_right) {
                            this.select_member_only(&id_right, cx);
                        }
                    }),
                )
                .on_drag(DraggedItems::new(dragged, drag_label), |d: &DraggedItems, _, _, cx| cx.new(|_| d.clone()))
                .when(is_manual, |d| {
                    d.on_drag_move(cx.listener(move |this, ev: &DragMoveEvent<DraggedItems>, _, cx| {
                        this.drag_over_member(&id_move, ev.event.position, ev.bounds, cx);
                    }))
                    .on_drop(cx.listener(move |this, d: &DraggedItems, _, cx| {
                        let before = this.member_drop.as_ref().filter(|(t, _)| *t == id_drop).is_some_and(|(_, b)| *b);
                        this.drop_on_member(&id_drop, before, &d.items, cx);
                    }))
                });

            if let Some(before) = drop_before {
                let line = div().absolute().left_2().right_2().h(px(2.0)).bg(c.accent);
                row = row.child(if before { line.top_0() } else { line.bottom_0() });
            }

            out.push(
                row.context_menu(move |menu, _, cx| member_context_menu(&weak_menu, &id_menu, is_manual, menu, cx))
                    .into_any_element(),
            );
        }
        out
    }
}

fn collection_context_menu(
    panel: &WeakEntity<CollectionsPanel>,
    col_ref: &CollectionRef,
    is_user: bool,
    menu: PopupMenu,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let lang = cx.lang();
    let emit_open = |view: ViewKind| {
        let p = panel.clone();
        let col = col_ref.clone();
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            let _ = p.update(cx, |_, cx| {
                cx.emit(CollectionsEvent::OpenCollection { collection: col.clone(), view: Some(view) });
            });
        }
    };
    let mut menu = menu
        .item(PopupMenuItem::new(lang.t("tree.open_continuous")).on_click(emit_open(ViewKind::Continuous)))
        .item(PopupMenuItem::new(lang.t("tree.open_cards")).on_click(emit_open(ViewKind::Cards)))
        .item(PopupMenuItem::new(lang.t("tree.open_outline")).on_click(emit_open(ViewKind::Outline)));
    if is_user && let CollectionRef::User(id) = col_ref {
        let (p1, id1) = (panel.clone(), id.clone());
        let (p2, id2) = (panel.clone(), id.clone());
        menu = menu
            .separator()
            .item(PopupMenuItem::new(lang.t("collection.edit")).on_click(move |_, window, cx| {
                let _ = p1.update(cx, |this, cx| this.start_edit(&id1, window, cx));
            }))
            .item(PopupMenuItem::new(lang.t("collection.delete")).on_click(move |_, window, cx| {
                let _ = p2.update(cx, |this, cx| this.delete_collection(&id2, window, cx));
            }));
    }
    menu
}

fn member_context_menu(
    panel: &WeakEntity<CollectionsPanel>,
    id: &ItemId,
    is_manual: bool,
    menu: PopupMenu,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let lang = cx.lang();
    let (p1, id1) = (panel.clone(), id.clone());
    let (p2, id2) = (panel.clone(), id.clone());
    let mut menu = menu
        .item(PopupMenuItem::new(lang.t("cmd.tree_open")).on_click(move |_, _, cx| {
            let _ = p1.update(cx, |_, cx| cx.emit(CollectionsEvent::OpenItem { item: id1.clone(), focus: true }));
        }))
        .item(PopupMenuItem::new(lang.t("outline.open_other_pane")).on_click(move |_, _, cx| {
            let _ = p2.update(cx, |_, cx| cx.emit(CollectionsEvent::OpenInNext(id2.clone())));
        }));
    if is_manual {
        let (p3, id3) = (panel.clone(), id.clone());
        menu = menu.separator().item(PopupMenuItem::new(lang.t("collection.remove_member")).on_click(move |_, _, cx| {
            let _ = p3.update(cx, |this, cx| {
                let targets = if this.member_selection.contains(&id3) {
                    this.member_selection.clone()
                } else {
                    vec![id3.clone()]
                };
                this.remove_members(&targets, cx);
            });
        }));
    }
    menu
}

impl Render for CollectionsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let weak = cx.entity().downgrade();
        let new_manual_label = lang.t("collection.new_manual");
        let new_rules_label = lang.t("collection.new_rules");
        let toolbar = div()
            .h(px(widgets::BAND))
            .flex_none()
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(c.border)
            .child(sidebar_tabs(
                SidebarTab::Collections,
                |_, tab, _, cx: &mut Context<Self>| cx.emit(CollectionsEvent::ShowSidebar(tab)),
                cx,
            ))
            .child(widgets::band_actions(&c).child(
                crate::widgets::bar_icon("col-new")
                    .icon_tip(IconName::Plus, lang.t("collection.new"))
                    .dropdown_menu(move |menu, _, _| {
                        let w1 = weak.clone();
                        let w2 = weak.clone();
                        menu.item(PopupMenuItem::new(new_manual_label.clone()).on_click(move |_, window, cx| {
                            let _ = w1.update(cx, |this, cx| this.start_create_manual(window, cx));
                        }))
                        .item(PopupMenuItem::new(new_rules_label.clone()).on_click(move |_, window, cx| {
                            let _ = w2.update(cx, |this, cx| this.start_create_rules(window, cx));
                        }))
                    }),
            ));

        let collection_list = self.render_collection_list(&c, cx);
        let editor = self.render_editor(&c, cx);
        let members = self.members(cx);
        let count = members.len();
        let members_header = self.render_members_header(count, &c, cx);
        let members_for_list = members.clone();
        let list = uniform_list(
            "col-member-rows",
            count,
            cx.processor(move |this, range: Range<usize>, _, cx| this.render_member_rows(&members_for_list, range, cx)),
        )
        .track_scroll(&self.scroll)
        .size_full()
        .p_1();

        let empty_hint = (count == 0)
            .then(|| div().px_3().py_3().ui_body().text_color(c.muted).child(lang.t("collection.empty")));

        div()
            .id("collections-view")
            .role(Role::Group)
            .aria_label(lang.t("collection.title"))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .flex()
            .flex_col()
            .bg(c.sidebar)
            .border_r_1()
            .border_color(c.border)
            .child(toolbar)
            .child(collection_list)
            .children(editor)
            .child(members_header)
            .children(empty_hint)
            .when(count > 0, |d| {
                d.child(
                    div()
                        .id("col-members")
                        .role(Role::ListBox)
                        .aria_label(lang.t("collection.title"))
                        .flex_1()
                        .min_h_0()
                        .child(list),
                )
            })
    }
}

fn default_rule_for_project(project: &Project) -> Rule {
    if let Some(status) = project.manifest().statuses.first() {
        Rule::Status(RefRuleOp::Is(status.id.clone()))
    } else {
        Rule::Text { field: TextRuleField::Title, op: TextRuleOp::Contains, value: String::new() }
    }
}

fn valid_ops(field: &RuleField, manifest: &Manifest) -> &'static [RuleOp] {
    match field {
        RuleField::Title | RuleField::Text | RuleField::Synopsis | RuleField::Notes => {
            &[RuleOp::Contains, RuleOp::NotContains, RuleOp::Matches]
        }
        RuleField::Label | RuleField::Status => &[RuleOp::Is, RuleOp::IsNot, RuleOp::IsEmpty],
        RuleField::Keywords => &[RuleOp::Includes, RuleOp::NotIncludes, RuleOp::IsEmpty],
        RuleField::Kind => &[RuleOp::Is, RuleOp::IsNot],
        RuleField::Characters => &[RuleOp::Gt, RuleOp::Lt],
        RuleField::Target => &[RuleOp::IsSet, RuleOp::IsMet, RuleOp::IsNotMet],
        RuleField::Created | RuleField::Modified => &[RuleOp::Before, RuleOp::After, RuleOp::WithinDays],
        RuleField::Location => &[RuleOp::Inside, RuleOp::NotInside],
        RuleField::IncludeInExport => &[RuleOp::IsOn, RuleOp::IsOff],
        RuleField::Custom(id) => match manifest.custom_field(id).map(|f| &f.kind) {
            Some(CustomFieldKind::Text) => &[RuleOp::Contains, RuleOp::NotContains, RuleOp::Equals, RuleOp::IsEmpty],
            Some(CustomFieldKind::Number) => &[RuleOp::Equals, RuleOp::Gt, RuleOp::Lt, RuleOp::IsEmpty],
            Some(CustomFieldKind::Date) => &[RuleOp::Before, RuleOp::After, RuleOp::Equals, RuleOp::IsEmpty],
            Some(CustomFieldKind::Checkbox) => &[RuleOp::IsChecked, RuleOp::IsNotChecked],
            Some(CustomFieldKind::Choice(_)) => &[RuleOp::Is, RuleOp::IsNot, RuleOp::IsEmpty],
            None => &[RuleOp::IsEmpty],
        },
    }
}

fn value_control_kind(field: &RuleField, op: RuleOp, manifest: &Manifest) -> ValueKindControl {
    match op {
        RuleOp::IsEmpty
        | RuleOp::IsSet
        | RuleOp::IsMet
        | RuleOp::IsNotMet
        | RuleOp::IsOn
        | RuleOp::IsOff
        | RuleOp::IsChecked
        | RuleOp::IsNotChecked => ValueKindControl::None,
        RuleOp::WithinDays => ValueKindControl::Days,
        _ => match field {
            RuleField::Title | RuleField::Text | RuleField::Synopsis | RuleField::Notes => ValueKindControl::Text,
            RuleField::Label => ValueKindControl::Label,
            RuleField::Status => ValueKindControl::Status,
            RuleField::Keywords => ValueKindControl::Keyword,
            RuleField::Kind => ValueKindControl::Kind,
            RuleField::Characters => ValueKindControl::Number,
            RuleField::Created | RuleField::Modified => ValueKindControl::Date,
            RuleField::Location => ValueKindControl::Location,
            RuleField::Target | RuleField::IncludeInExport => ValueKindControl::None,
            RuleField::Custom(id) => match manifest.custom_field(id).map(|f| &f.kind) {
                Some(CustomFieldKind::Text) => ValueKindControl::Text,
                Some(CustomFieldKind::Number) => ValueKindControl::Number,
                Some(CustomFieldKind::Date) => ValueKindControl::Date,
                Some(CustomFieldKind::Choice(_)) => ValueKindControl::Choice(id.clone()),
                _ => ValueKindControl::None,
            },
        },
    }
}

fn field_label(field: &RuleField, manifest: &Manifest, lang: Lang) -> String {
    match field {
        RuleField::Title => lang.t("search.field.title"),
        RuleField::Text => lang.t("search.field.text"),
        RuleField::Synopsis => lang.t("search.field.synopsis"),
        RuleField::Notes => lang.t("search.field.notes"),
        RuleField::Label => manifest.label_title.clone(),
        RuleField::Status => manifest.status_title.clone(),
        RuleField::Keywords => lang.t("search.field.keywords"),
        RuleField::Kind => lang.t("collection.field.kind"),
        RuleField::Characters => lang.t("inspector.chars_own"),
        RuleField::Target => lang.t("inspector.target"),
        RuleField::Created => lang.t("inspector.created"),
        RuleField::Modified => lang.t("inspector.modified"),
        RuleField::Location => lang.t("collection.field.location"),
        RuleField::IncludeInExport => lang.t("inspector.include"),
        RuleField::Custom(id) => {
            manifest.custom_field(id).map(|f| f.name.clone()).unwrap_or_else(|| id.clone())
        }
    }
}

fn op_label(op: RuleOp, lang: Lang) -> String {
    lang.t(match op {
        RuleOp::Contains => "collection.op.contains",
        RuleOp::NotContains => "collection.op.not_contains",
        RuleOp::Matches => "collection.op.matches",
        RuleOp::Equals => "collection.op.equals",
        RuleOp::Is => "collection.op.is",
        RuleOp::IsNot => "collection.op.is_not",
        RuleOp::IsEmpty => "collection.op.is_empty",
        RuleOp::Includes => "collection.op.includes",
        RuleOp::NotIncludes => "collection.op.not_includes",
        RuleOp::Gt => "collection.op.gt",
        RuleOp::Lt => "collection.op.lt",
        RuleOp::IsSet => "collection.op.is_set",
        RuleOp::IsMet => "collection.op.is_met",
        RuleOp::IsNotMet => "collection.op.is_not_met",
        RuleOp::Before => "collection.op.before",
        RuleOp::After => "collection.op.after",
        RuleOp::WithinDays => "collection.op.within_days",
        RuleOp::Inside => "collection.op.inside",
        RuleOp::NotInside => "collection.op.not_inside",
        RuleOp::IsOn => "collection.op.is_on",
        RuleOp::IsOff => "collection.op.is_off",
        RuleOp::IsChecked => "collection.op.is_checked",
        RuleOp::IsNotChecked => "collection.op.is_not_checked",
    })
}

fn kind_label(kind: ItemKind, lang: Lang) -> String {
    lang.t(match kind {
        ItemKind::Text => "collection.kind.text",
        ItemKind::Folder | ItemKind::Root => "collection.kind.folder",
        ItemKind::Image => "collection.kind.image",
        ItemKind::Webpage => "collection.kind.webpage",
    })
}

fn kind_name(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Text => "text",
        ItemKind::Folder => "folder",
        ItemKind::Image => "image",
        ItemKind::Webpage => "webpage",
        ItemKind::Root => "root",
    }
}

fn parse_kind_name(s: &str) -> Option<ItemKind> {
    match s {
        "text" => Some(ItemKind::Text),
        "folder" => Some(ItemKind::Folder),
        "image" => Some(ItemKind::Image),
        "webpage" => Some(ItemKind::Webpage),
        _ => None,
    }
}

fn containers_in_tree(project: &Project, lang: Lang) -> Vec<(ItemId, String)> {
    let trash = &project.manifest().trash;
    let mut out = Vec::new();
    fn walk(p: &Project, id: &ItemId, depth: usize, lang: Lang, out: &mut Vec<(ItemId, String)>) {
        let Some(it) = p.item(id) else { return };
        if !it.kind.can_have_children() {
            return;
        }
        let prefix = "  ".repeat(depth);
        out.push((id.clone(), format!("{prefix}{}", display_title(it, lang))));
        for child in p.children(id) {
            walk(p, child, depth + 1, lang, out);
        }
    }
    for root in project.roots() {
        if root == *trash {
            continue;
        }
        walk(project, &root, 0, lang, &mut out);
    }
    out
}

impl RuleRow {
    fn from_rule(rule: &Rule, manifest: &Manifest, window: &mut Window, cx: &mut Context<CollectionsPanel>) -> Self {
        let (field, op, choice, text) = match rule {
            Rule::Text { field, op, value } => {
                let f = match field {
                    TextRuleField::Title => RuleField::Title,
                    TextRuleField::Text => RuleField::Text,
                    TextRuleField::Synopsis => RuleField::Synopsis,
                    TextRuleField::Notes => RuleField::Notes,
                };
                let o = match op {
                    TextRuleOp::Contains => RuleOp::Contains,
                    TextRuleOp::NotContains => RuleOp::NotContains,
                    TextRuleOp::Matches => RuleOp::Matches,
                };
                (f, o, String::new(), value.clone())
            }
            Rule::Label(op) => match op {
                RefRuleOp::Is(v) => (RuleField::Label, RuleOp::Is, v.clone(), String::new()),
                RefRuleOp::IsNot(v) => (RuleField::Label, RuleOp::IsNot, v.clone(), String::new()),
                RefRuleOp::IsEmpty => (RuleField::Label, RuleOp::IsEmpty, String::new(), String::new()),
            },
            Rule::Status(op) => match op {
                RefRuleOp::Is(v) => (RuleField::Status, RuleOp::Is, v.clone(), String::new()),
                RefRuleOp::IsNot(v) => (RuleField::Status, RuleOp::IsNot, v.clone(), String::new()),
                RefRuleOp::IsEmpty => (RuleField::Status, RuleOp::IsEmpty, String::new(), String::new()),
            },
            Rule::Keywords(op) => match op {
                KeywordsRuleOp::Includes(v) => (RuleField::Keywords, RuleOp::Includes, v.clone(), String::new()),
                KeywordsRuleOp::NotIncludes(v) => (RuleField::Keywords, RuleOp::NotIncludes, v.clone(), String::new()),
                KeywordsRuleOp::IsEmpty => (RuleField::Keywords, RuleOp::IsEmpty, String::new(), String::new()),
            },
            Rule::CustomField { field_id, op } => {
                let f = RuleField::Custom(field_id.clone());
                match op {
                    CustomRuleOp::Contains(v) => (f, RuleOp::Contains, String::new(), v.clone()),
                    CustomRuleOp::NotContains(v) => (f, RuleOp::NotContains, String::new(), v.clone()),
                    CustomRuleOp::Equals(v) => (f, RuleOp::Equals, String::new(), v.clone()),
                    CustomRuleOp::Gt(v) => (f, RuleOp::Gt, String::new(), v.clone()),
                    CustomRuleOp::Lt(v) => (f, RuleOp::Lt, String::new(), v.clone()),
                    CustomRuleOp::Before(day) => (f, RuleOp::Before, String::new(), timestamp::format_day(*day)),
                    CustomRuleOp::After(day) => (f, RuleOp::After, String::new(), timestamp::format_day(*day)),
                    CustomRuleOp::IsChecked => (f, RuleOp::IsChecked, String::new(), String::new()),
                    CustomRuleOp::IsNotChecked => (f, RuleOp::IsNotChecked, String::new(), String::new()),
                    CustomRuleOp::Is(v) => (f, RuleOp::Is, v.clone(), String::new()),
                    CustomRuleOp::IsNot(v) => (f, RuleOp::IsNot, v.clone(), String::new()),
                    CustomRuleOp::IsEmpty => {
                        let op = match manifest.custom_field(field_id).map(|cf| &cf.kind) {
                            Some(CustomFieldKind::Checkbox) => RuleOp::IsNotChecked,
                            _ => RuleOp::IsEmpty,
                        };
                        (f, op, String::new(), String::new())
                    }
                }
            }
            Rule::Kind { op, kind } => {
                let o = match op {
                    KindRuleOp::Is => RuleOp::Is,
                    KindRuleOp::IsNot => RuleOp::IsNot,
                };
                (RuleField::Kind, o, kind_name(*kind).to_string(), String::new())
            }
            Rule::Characters { op, value } => {
                let o = match op {
                    NumCompareOp::Gt => RuleOp::Gt,
                    NumCompareOp::Lt => RuleOp::Lt,
                };
                (RuleField::Characters, o, String::new(), value.to_string())
            }
            Rule::Target(op) => {
                let o = match op {
                    TargetRuleOp::IsSet => RuleOp::IsSet,
                    TargetRuleOp::IsMet => RuleOp::IsMet,
                    TargetRuleOp::IsNotMet => RuleOp::IsNotMet,
                };
                (RuleField::Target, o, String::new(), String::new())
            }
            Rule::Timestamp { field, op } => {
                let f = match field {
                    TimeRuleField::Created => RuleField::Created,
                    TimeRuleField::Modified => RuleField::Modified,
                };
                match op {
                    TimeRuleOp::Before(day) => (f, RuleOp::Before, String::new(), timestamp::format_day(*day)),
                    TimeRuleOp::After(day) => (f, RuleOp::After, String::new(), timestamp::format_day(*day)),
                    TimeRuleOp::WithinDays(days) => (f, RuleOp::WithinDays, String::new(), days.to_string()),
                }
            }
            Rule::Location { op, container } => {
                let o = match op {
                    LocationRuleOp::Inside => RuleOp::Inside,
                    LocationRuleOp::NotInside => RuleOp::NotInside,
                };
                (RuleField::Location, o, container.as_str().to_string(), String::new())
            }
            Rule::IncludeInExport(on) => {
                (RuleField::IncludeInExport, if *on { RuleOp::IsOn } else { RuleOp::IsOff }, String::new(), String::new())
            }
        };
        let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
        RuleRow { field, op, choice, input }
    }

    fn reset_value_for_op(&mut self, m: &Manifest, window: &mut Window, cx: &mut Context<CollectionsPanel>) {
        match value_control_kind(&self.field, self.op, m) {
            ValueKindControl::None => {
                self.choice.clear();
                self.input.update(cx, |s, cx| s.set_value("", window, cx));
            }
            ValueKindControl::Text => {
                self.choice.clear();
                self.input.update(cx, |s, cx| s.set_value("", window, cx));
            }
            ValueKindControl::Number => {
                self.choice.clear();
                let default = if self.field == RuleField::Characters { "1000" } else { "0" };
                self.input.update(cx, |s, cx| s.set_value(default, window, cx));
            }
            ValueKindControl::Days => {
                self.choice.clear();
                self.input.update(cx, |s, cx| s.set_value("7", window, cx));
            }
            ValueKindControl::Date => {
                self.choice.clear();
                let today = timestamp::format_day(Timestamp::local_day().0);
                self.input.update(cx, |s, cx| s.set_value(today, window, cx));
            }
            ValueKindControl::Label => {
                self.choice = m.labels.first().map(|l| l.id.clone()).unwrap_or_default();
            }
            ValueKindControl::Status => {
                self.choice = m.statuses.first().map(|s| s.id.clone()).unwrap_or_default();
            }
            ValueKindControl::Keyword => {
                self.choice = m.keywords.first().map(|k| k.id.clone()).unwrap_or_default();
            }
            ValueKindControl::Kind => {
                self.choice = kind_name(ItemKind::Text).to_string();
            }
            ValueKindControl::Location => {
                self.choice = m.manuscript.as_str().to_string();
            }
            ValueKindControl::Choice(field_id) => {
                self.choice = m
                    .custom_field(&field_id)
                    .and_then(|cf| cf.kind.options().first())
                    .map(|o| o.id.clone())
                    .unwrap_or_default();
            }
        }
    }

    fn to_rule(&self, manifest: &Manifest, cx: &App) -> Result<Rule, &'static str> {
        let text = self.input.read(cx).value().to_string();
        match &self.field {
            RuleField::Title | RuleField::Text | RuleField::Synopsis | RuleField::Notes => {
                let field = match self.field {
                    RuleField::Title => TextRuleField::Title,
                    RuleField::Text => TextRuleField::Text,
                    RuleField::Synopsis => TextRuleField::Synopsis,
                    RuleField::Notes => TextRuleField::Notes,
                    _ => unreachable!(),
                };
                let op = match self.op {
                    RuleOp::Contains => TextRuleOp::Contains,
                    RuleOp::NotContains => TextRuleOp::NotContains,
                    RuleOp::Matches => TextRuleOp::Matches,
                    _ => return Err("collection.error.incomplete_rule"),
                };
                Ok(Rule::Text { field, op, value: text })
            }
            RuleField::Label => {
                let op = match self.op {
                    RuleOp::Is if !self.choice.is_empty() => RefRuleOp::Is(self.choice.clone()),
                    RuleOp::IsNot if !self.choice.is_empty() => RefRuleOp::IsNot(self.choice.clone()),
                    RuleOp::IsEmpty => RefRuleOp::IsEmpty,
                    _ => return Err("collection.error.incomplete_rule"),
                };
                Ok(Rule::Label(op))
            }
            RuleField::Status => {
                let op = match self.op {
                    RuleOp::Is if !self.choice.is_empty() => RefRuleOp::Is(self.choice.clone()),
                    RuleOp::IsNot if !self.choice.is_empty() => RefRuleOp::IsNot(self.choice.clone()),
                    RuleOp::IsEmpty => RefRuleOp::IsEmpty,
                    _ => return Err("collection.error.incomplete_rule"),
                };
                Ok(Rule::Status(op))
            }
            RuleField::Keywords => {
                let op = match self.op {
                    RuleOp::Includes if !self.choice.is_empty() => KeywordsRuleOp::Includes(self.choice.clone()),
                    RuleOp::NotIncludes if !self.choice.is_empty() => KeywordsRuleOp::NotIncludes(self.choice.clone()),
                    RuleOp::IsEmpty => KeywordsRuleOp::IsEmpty,
                    _ => return Err("collection.error.incomplete_rule"),
                };
                Ok(Rule::Keywords(op))
            }
            RuleField::Kind => {
                let op = match self.op {
                    RuleOp::Is => KindRuleOp::Is,
                    RuleOp::IsNot => KindRuleOp::IsNot,
                    _ => return Err("collection.error.incomplete_rule"),
                };
                let kind = parse_kind_name(&self.choice).ok_or("collection.error.incomplete_rule")?;
                Ok(Rule::Kind { op, kind })
            }
            RuleField::Characters => {
                let op = match self.op {
                    RuleOp::Gt => NumCompareOp::Gt,
                    RuleOp::Lt => NumCompareOp::Lt,
                    _ => return Err("collection.error.incomplete_rule"),
                };
                let value = widgets::parse_count(&text).ok_or("collection.error.invalid_number")?;
                Ok(Rule::Characters { op, value })
            }
            RuleField::Target => {
                let op = match self.op {
                    RuleOp::IsSet => TargetRuleOp::IsSet,
                    RuleOp::IsMet => TargetRuleOp::IsMet,
                    RuleOp::IsNotMet => TargetRuleOp::IsNotMet,
                    _ => return Err("collection.error.incomplete_rule"),
                };
                Ok(Rule::Target(op))
            }
            RuleField::Created | RuleField::Modified => {
                let field = if self.field == RuleField::Created {
                    TimeRuleField::Created
                } else {
                    TimeRuleField::Modified
                };
                let op = match self.op {
                    RuleOp::Before => TimeRuleOp::Before(timestamp::parse_day(&text).ok_or("target.deadline_invalid")?),
                    RuleOp::After => TimeRuleOp::After(timestamp::parse_day(&text).ok_or("target.deadline_invalid")?),
                    RuleOp::WithinDays => {
                        let days = widgets::parse_count(&text)
                            .and_then(|n| u32::try_from(n).ok())
                            .ok_or("collection.error.invalid_number")?;
                        TimeRuleOp::WithinDays(days)
                    }
                    _ => return Err("collection.error.incomplete_rule"),
                };
                Ok(Rule::Timestamp { field, op })
            }
            RuleField::Location => {
                let op = match self.op {
                    RuleOp::Inside => LocationRuleOp::Inside,
                    RuleOp::NotInside => LocationRuleOp::NotInside,
                    _ => return Err("collection.error.incomplete_rule"),
                };
                let container = ItemId::parse(&self.choice).ok_or("collection.error.incomplete_rule")?;
                Ok(Rule::Location { op, container })
            }
            RuleField::IncludeInExport => match self.op {
                RuleOp::IsOn => Ok(Rule::IncludeInExport(true)),
                RuleOp::IsOff => Ok(Rule::IncludeInExport(false)),
                _ => Err("collection.error.incomplete_rule"),
            },
            RuleField::Custom(field_id) => {
                let cf = manifest.custom_field(field_id).ok_or("collection.error.incomplete_rule")?;
                let op = match (&cf.kind, self.op) {
                    (CustomFieldKind::Text, RuleOp::Contains) => CustomRuleOp::Contains(text),
                    (CustomFieldKind::Text, RuleOp::NotContains) => CustomRuleOp::NotContains(text),
                    (CustomFieldKind::Text, RuleOp::Equals) => CustomRuleOp::Equals(text),
                    (CustomFieldKind::Text, RuleOp::IsEmpty) => CustomRuleOp::IsEmpty,
                    (CustomFieldKind::Number, RuleOp::Equals) => {
                        let trimmed = text.trim();
                        CustomNumber::parse(trimmed).ok_or("collection.error.invalid_number")?;
                        CustomRuleOp::Equals(trimmed.to_string())
                    }
                    (CustomFieldKind::Number, RuleOp::Gt) => {
                        let trimmed = text.trim();
                        CustomNumber::parse(trimmed).ok_or("collection.error.invalid_number")?;
                        CustomRuleOp::Gt(trimmed.to_string())
                    }
                    (CustomFieldKind::Number, RuleOp::Lt) => {
                        let trimmed = text.trim();
                        CustomNumber::parse(trimmed).ok_or("collection.error.invalid_number")?;
                        CustomRuleOp::Lt(trimmed.to_string())
                    }
                    (CustomFieldKind::Number, RuleOp::IsEmpty) => CustomRuleOp::IsEmpty,
                    (CustomFieldKind::Date, RuleOp::Before) => {
                        CustomRuleOp::Before(timestamp::parse_day(&text).ok_or("target.deadline_invalid")?)
                    }
                    (CustomFieldKind::Date, RuleOp::After) => {
                        CustomRuleOp::After(timestamp::parse_day(&text).ok_or("target.deadline_invalid")?)
                    }
                    (CustomFieldKind::Date, RuleOp::Equals) => {
                        let day = timestamp::parse_day(&text).ok_or("target.deadline_invalid")?;
                        CustomRuleOp::Equals(timestamp::format_day(day))
                    }
                    (CustomFieldKind::Date, RuleOp::IsEmpty) => CustomRuleOp::IsEmpty,
                    (CustomFieldKind::Checkbox, RuleOp::IsChecked) => CustomRuleOp::IsChecked,
                    (CustomFieldKind::Checkbox, RuleOp::IsNotChecked) => CustomRuleOp::IsNotChecked,
                    (CustomFieldKind::Choice(_), RuleOp::Is) if !self.choice.is_empty() => {
                        CustomRuleOp::Is(self.choice.clone())
                    }
                    (CustomFieldKind::Choice(_), RuleOp::IsNot) if !self.choice.is_empty() => {
                        CustomRuleOp::IsNot(self.choice.clone())
                    }
                    (CustomFieldKind::Choice(_), RuleOp::IsEmpty) => CustomRuleOp::IsEmpty,
                    _ => return Err("collection.error.incomplete_rule"),
                };
                Ok(Rule::CustomField { field_id: field_id.clone(), op })
            }
        }
    }
}

fn render_rule_row(
    idx: usize,
    row: &RuleRow,
    manifest: &Manifest,
    containers: &[(ItemId, String)],
    weak: &WeakEntity<CollectionsPanel>,
    lang: Lang,
    c: &Chrome,
    cx: &mut Context<CollectionsPanel>,
) -> AnyElement {
    let current_field = row.field.clone();
    let current_op = row.op;
    let f_label = field_label(&current_field, manifest, lang);
    let o_label = op_label(current_op, lang);

    let builtin_fields = [
        RuleField::Title,
        RuleField::Text,
        RuleField::Synopsis,
        RuleField::Notes,
        RuleField::Label,
        RuleField::Status,
        RuleField::Keywords,
        RuleField::Kind,
        RuleField::Characters,
        RuleField::Target,
        RuleField::Created,
        RuleField::Modified,
        RuleField::Location,
        RuleField::IncludeInExport,
    ];
    let field_entries: Vec<(RuleField, String)> =
        builtin_fields.into_iter().map(|f| (f.clone(), field_label(&f, manifest, lang))).collect();
    let custom_entries: Vec<(RuleField, String)> =
        manifest.custom_fields.iter().map(|cf| (RuleField::Custom(cf.id.clone()), cf.name.clone())).collect();
    let w_field = weak.clone();
    let cur_f = current_field.clone();
    let field_btn = widgets::button(SharedString::from(format!("col-rule-field-{idx}")))
        .ghost()
        .small()
        .label(f_label)
        .dropdown_menu(move |mut menu, _, _| {
            for (f, label) in &field_entries {
                let (w, f_pick) = (w_field.clone(), f.clone());
                menu = menu.item(
                    PopupMenuItem::new(label.clone())
                        .checked(*f == cur_f)
                        .on_click(move |_, window, cx| {
                            let _ = w.update(cx, |this, cx| this.set_rule_field(idx, f_pick.clone(), window, cx));
                        }),
                );
            }
            if !custom_entries.is_empty() {
                menu = menu.separator();
                for (f, label) in &custom_entries {
                    let (w, f_pick) = (w_field.clone(), f.clone());
                    menu = menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(*f == cur_f)
                            .on_click(move |_, window, cx| {
                                let _ = w.update(cx, |this, cx| this.set_rule_field(idx, f_pick.clone(), window, cx));
                            }),
                    );
                }
            }
            menu
        });

    let ops: Vec<(RuleOp, String)> =
        valid_ops(&current_field, manifest).iter().map(|&o| (o, op_label(o, lang))).collect();
    let w_op = weak.clone();
    let op_btn = widgets::button(SharedString::from(format!("col-rule-op-{idx}")))
        .ghost()
        .small()
        .label(o_label)
        .dropdown_menu(move |mut menu, _, _| {
            for &(o, ref label) in &ops {
                let w = w_op.clone();
                menu = menu.item(
                    PopupMenuItem::new(label.clone())
                        .checked(o == current_op)
                        .on_click(move |_, window, cx| {
                            let _ = w.update(cx, |this, cx| this.set_rule_op(idx, o, window, cx));
                        }),
                );
            }
            menu
        });

    let remove_btn = widgets::button(SharedString::from(format!("col-rule-del-{idx}")))
        .ghost()
        .small()
        .icon_tip(IconName::Close, lang.t("collection.remove_rule"))
        .on_click(cx.listener(move |this, _, _, cx| this.remove_rule_row(idx, cx)));

    let value_el: Option<AnyElement> = match value_control_kind(&current_field, current_op, manifest) {
        ValueKindControl::None => None,
        ValueKindControl::Text | ValueKindControl::Number => Some(
            div().flex_1().min_w_0().child(Input::new(&row.input).small()).into_any_element(),
        ),
        ValueKindControl::Date => Some(
            div()
                .flex_1()
                .min_w_0()
                .child(Input::new(&row.input).small().aria_label(lang.t("date.placeholder")))
                .into_any_element(),
        ),
        ValueKindControl::Days => Some(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap_1()
                .child(div().w(px(64.0)).child(Input::new(&row.input).small()))
                .child(div().ui_small().text_color(c.muted).child(lang.t("collection.days_unit")))
                .into_any_element(),
        ),
        ValueKindControl::Label => {
            let options: Vec<(String, String, Option<gpui_kit::Hsla>)> =
                manifest.labels.iter().map(|l| (l.id.clone(), l.name.clone(), parse_hex(&l.color))).collect();
            Some(render_choice_dropdown(idx, &row.choice, options, weak, lang))
        }
        ValueKindControl::Status => {
            let options: Vec<(String, String, Option<gpui_kit::Hsla>)> =
                manifest.statuses.iter().map(|s| (s.id.clone(), s.name.clone(), None)).collect();
            Some(render_choice_dropdown(idx, &row.choice, options, weak, lang))
        }
        ValueKindControl::Keyword => {
            let options: Vec<(String, String, Option<gpui_kit::Hsla>)> =
                manifest.keywords.iter().map(|k| (k.id.clone(), k.name.clone(), parse_hex(&k.color))).collect();
            Some(render_choice_dropdown(idx, &row.choice, options, weak, lang))
        }
        ValueKindControl::Kind => {
            let options: Vec<(String, String, Option<gpui_kit::Hsla>)> =
                [ItemKind::Text, ItemKind::Folder, ItemKind::Image, ItemKind::Webpage]
                    .into_iter()
                    .map(|k| (kind_name(k).to_string(), kind_label(k, lang), None))
                    .collect();
            Some(render_choice_dropdown(idx, &row.choice, options, weak, lang))
        }
        ValueKindControl::Location => {
            let options: Vec<(String, String, Option<gpui_kit::Hsla>)> = containers
                .iter()
                .map(|(id, name)| (id.as_str().to_string(), name.clone(), None))
                .collect();
            Some(render_choice_dropdown(idx, &row.choice, options, weak, lang))
        }
        ValueKindControl::Choice(field_id) => {
            let options: Vec<(String, String, Option<gpui_kit::Hsla>)> = manifest
                .custom_field(&field_id)
                .map(|cf| {
                    cf.kind
                        .options()
                        .iter()
                        .map(|o| (o.id.clone(), o.name.clone(), o.color.as_deref().and_then(parse_hex)))
                        .collect()
                })
                .unwrap_or_default();
            Some(render_choice_dropdown(idx, &row.choice, options, weak, lang))
        }
    };

    div()
        .p_1p5()
        .rounded(px(6.0))
        .border_1()
        .border_color(c.border)
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_1()
                .child(div().flex().flex_wrap().items_center().gap_1().child(field_btn).child(op_btn))
                .child(remove_btn),
        )
        .when_some(value_el, |d, val| d.child(div().flex().items_center().gap_1().child(val)))
        .into_any_element()
}

fn render_choice_dropdown(
    idx: usize,
    current: &str,
    options: Vec<(String, String, Option<gpui_kit::Hsla>)>,
    weak: &WeakEntity<CollectionsPanel>,
    lang: Lang,
) -> AnyElement {
    let label = options
        .iter()
        .find(|(id, _, _)| id == current)
        .map(|(_, name, _)| name.trim().to_string())
        .unwrap_or_else(|| lang.t("collection.choose_value"));
    let cur = current.to_string();
    let w_val = weak.clone();
    widgets::button(SharedString::from(format!("col-rule-val-{idx}")))
        .ghost()
        .small()
        .label(label)
        .dropdown_menu(move |mut menu, _, _| {
            for (id, name, color) in &options {
                let (w, val) = (w_val.clone(), id.clone());
                let checked = *id == cur;
                let item = match *color {
                    Some(dot) => {
                        let text = name.clone();
                        PopupMenuItem::element(move |_, _| {
                            div()
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().size(px(8.0)).flex_none().rounded_full().bg(dot))
                                .child(gpui_kit::Text::new("label".into(), text.clone().into()))
                        })
                    }
                    None => PopupMenuItem::new(name.clone()),
                };
                menu = menu.item(item.checked(checked).on_click(move |_, _, cx| {
                    let _ = w.update(cx, |this, cx| this.set_rule_choice(idx, val.clone(), cx));
                }));
            }
            menu
        })
        .into_any_element()
}
