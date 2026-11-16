//! The tree sidebar (§4.3): select, open, create, rename, trash, restore,
//! keyboard moves (TR-6), multi-selection (TR-5), drag and drop (TR-4) and
//! the context menu. The commands and their undo stack (TR-11) live in the
//! project store; the tree runs them and shows the result.
//!
//! The tree is its own view. It re-renders when the project's items change
//! or its own state does, not when text is typed, and it lays out only the
//! rows in sight.

use std::collections::HashSet;
use std::ops::Range;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, DragMoveEvent, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement, Render, ScrollStrategy, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, UniformListScrollHandle, WeakEntity, Window, div,
    prelude::*, point, px, uniform_list,
};

use ruqoku_core::i18n;
use ruqoku_core::project::{
    DropAt, ItemId, ItemKind, MetaChange, Nudge, Outcome, Place, Project, StoreError, display_title,
};
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::context::TREE;

use crate::actions::*;
use crate::notices::Notices;
use crate::project::ProjectModel;
use crate::search::{SidebarTab, sidebar_tabs};
use crate::theme::chrome;

/// What the workspace runs on items chosen in the tree's context menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeCommand {
    /// SN-1: a snapshot of each document.
    Snapshot,
    /// ED-45.
    Merge,
    CopyForPosting,
    Export,
    /// TR-10: after the writer confirms.
    EmptyTrash,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeEvent {
    /// Show an item in the active pane (TR-1, TR-6): a document in the
    /// editor, a container in the Continuous view; `focus` moves focus to it.
    Open { item: ItemId, focus: bool },
    /// TR-1: `Alt`-click or middle click opens in the next pane.
    OpenInNext(ItemId),
    /// "Open as ▸ Continuous" (TR-5).
    OpenContinuous(Vec<ItemId>),
    /// The selection changed: the inspector follows it (SH-9).
    SelectionChanged,
    /// A context-menu command for the workspace to run on these items.
    Run(TreeCommand, Vec<ItemId>),
    /// Rows were expanded or collapsed: saved with the layout (SH-2).
    Changed,
    /// The Search tab was chosen (§4.3).
    ShowSearch,
}

/// Items dragged from the tree (TR-4, TR-7), with what the drag shows.
#[derive(Clone, Debug)]
pub struct DraggedItems {
    pub items: Vec<ItemId>,
    label: SharedString,
}

impl DraggedItems {
    pub fn new(items: Vec<ItemId>, label: impl Into<SharedString>) -> Self {
        DraggedItems { items, label: label.into() }
    }
}

impl Render for DraggedItems {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = chrome(cx);
        div()
            .px_2()
            .py_1()
            .rounded(px(6.0))
            .bg(c.bg)
            .border_1()
            .border_color(c.border)
            .text_sm()
            .text_color(c.fg)
            .shadow_md()
            .child(self.label.clone())
    }
}

/// How long a drag rests on a collapsed container before it opens (TR-4).
const HOVER_EXPAND: Duration = Duration::from_millis(600);
/// The band at the tree's top and bottom where a drag scrolls it (TR-4).
const SCROLL_BAND: f32 = 24.0;
/// How often the rows move while a drag rests in that band.
const EDGE_SCROLL_EVERY: Duration = Duration::from_millis(50);
const ROW_HEIGHT: f32 = 26.0;

struct Renaming {
    item: ItemId,
    input: Entity<InputState>,
    _subs: Vec<Subscription>,
}

pub struct TreeView {
    project: Entity<ProjectModel>,
    notices: Entity<Notices>,
    focus: FocusHandle,
    expanded: HashSet<ItemId>,
    /// The selected items (TR-5).
    selection: Vec<ItemId>,
    /// The row the keyboard is on: the item clicked or moved to last.
    cursor: Option<ItemId>,
    /// Where a `Shift` range starts.
    anchor: Option<ItemId>,
    /// The document holding the caret in the active pane, shown in medium weight.
    current: Option<ItemId>,
    renaming: Option<Renaming>,
    /// Visible rows in order, (item, depth), as of `rows_at`.
    rows: Vec<(ItemId, usize)>,
    /// The project revision `rows` were built at; `None` once the expansion changed.
    rows_at: Option<u64>,
    scroll: UniformListScrollHandle,
    /// Where dragged items would land (TR-4).
    drop: Option<(ItemId, DropAt)>,
    /// A collapsed container a drag rests on, which opens after a moment.
    hover: Option<(ItemId, Task<()>)>,
    /// How far each edge-scroll tick moves the rows; 0 outside the bands.
    edge_step: f32,
    edge_scrolling: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<TreeEvent> for TreeView {}

impl Focusable for TreeView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TreeView {
    /// `expanded` is the saved expansion. When it is empty the tree opens
    /// with the manuscript and the custom roots expanded.
    pub fn new(
        project: Entity<ProjectModel>,
        notices: Entity<Notices>,
        expanded: &[ItemId],
        cx: &mut Context<Self>,
    ) -> Self {
        let mut open: HashSet<ItemId> = expanded.iter().cloned().collect();
        if open.is_empty() {
            let p = project.read(cx).project();
            for r in p.roots() {
                if r != p.manifest().trash {
                    open.insert(r.clone());
                }
                for c in p.children(&r) {
                    open.insert(c.clone());
                }
            }
        }
        let subs = vec![cx.observe(&project, |this: &mut Self, _, cx| {
            // Items deleted for good leave the selection.
            let p = this.project.read(cx).project();
            let before = this.selection.len();
            this.selection.retain(|id| p.item(id).is_some());
            if this.selection.len() != before {
                cx.emit(TreeEvent::SelectionChanged);
            }
            cx.notify()
        })];
        TreeView {
            project,
            notices,
            focus: cx.focus_handle(),
            expanded: open,
            selection: Vec::new(),
            cursor: None,
            anchor: None,
            current: None,
            renaming: None,
            rows: Vec::new(),
            rows_at: None,
            scroll: UniformListScrollHandle::new(),
            drop: None,
            hover: None,
            edge_step: 0.0,
            edge_scrolling: false,
            _subs: subs,
        }
    }

    /// The row the keyboard is on.
    pub fn selected(&self) -> Option<&ItemId> {
        self.cursor.as_ref()
    }

    /// The selected items in tree order (TR-5).
    pub fn selection(&self, cx: &App) -> Vec<ItemId> {
        self.project.read(cx).project().in_tree_order(&self.selection)
    }

    /// The expanded items, sorted, for the layout (SH-2).
    pub fn expanded(&self) -> Vec<ItemId> {
        let mut v: Vec<ItemId> = self.expanded.iter().cloned().collect();
        v.sort();
        v
    }

    /// Whether an inline rename is in progress (TR-2).
    pub fn is_renaming(&self) -> bool {
        self.renaming.is_some()
    }

    /// Follows the active pane: the document holding its caret is marked
    /// and revealed (CV-8). It becomes the selection unless it is inside
    /// what is selected, as when a selected chapter is read in the
    /// Continuous view.
    pub fn set_current(&mut self, item: Option<ItemId>, cx: &mut Context<Self>) {
        if self.current == item {
            return;
        }
        self.current = item.clone();
        if let Some(id) = item {
            self.reveal(&id, cx);
            let p = self.project.read(cx).project();
            let inside = self.selection.iter().any(|s| *s == id || p.members(std::slice::from_ref(s)).contains(&id));
            if !inside {
                self.select_only(&id, cx);
            }
            self.scroll_to(&id, cx);
        }
        cx.notify();
    }

    fn command<R>(&self, cx: &mut Context<Self>, f: impl FnOnce(&mut Project) -> R) -> R {
        self.project.update(cx, |p, cx| p.command(cx, f))
    }

    /// The visible rows, rebuilt when items or the expansion changed.
    fn rows(&mut self, cx: &App) -> &[(ItemId, usize)] {
        let p = self.project.read(cx).project();
        if self.rows_at != Some(p.revision()) {
            fn walk(p: &Project, exp: &HashSet<ItemId>, id: &ItemId, depth: usize, out: &mut Vec<(ItemId, usize)>) {
                out.push((id.clone(), depth));
                if exp.contains(id) {
                    for c in p.children(id) {
                        walk(p, exp, c, depth + 1, out);
                    }
                }
            }
            self.rows.clear();
            for r in p.roots() {
                walk(p, &self.expanded, &r, 0, &mut self.rows);
            }
            self.rows_at = Some(p.revision());
        }
        &self.rows
    }

    fn expansion_changed(&mut self, cx: &mut Context<Self>) {
        self.rows_at = None;
        cx.emit(TreeEvent::Changed);
        cx.notify();
    }

    fn scroll_to(&mut self, id: &ItemId, cx: &App) {
        if let Some(i) = self.rows(cx).iter().position(|(r, _)| r == id) {
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
    }

    /// A command the store refused, with the reason (§3.3).
    fn refused(&mut self, e: StoreError, cx: &mut Context<Self>) {
        self.notices.update(cx, |n, cx| n.text(cx.t(e.key()), cx));
    }

    // ------------------------------------------------------------ selecting (TR-1, TR-5)

    /// Selects one item, which the keyboard and a `Shift` range go on from.
    pub fn select_only(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        let changed = self.selection.as_slice() != std::slice::from_ref(id);
        self.selection = vec![id.clone()];
        self.cursor = Some(id.clone());
        self.anchor = Some(id.clone());
        if changed {
            cx.emit(TreeEvent::SelectionChanged);
        }
        cx.notify();
    }

    /// Selects an item and shows it in the active pane (TR-1).
    fn select(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        self.select_only(id, cx);
        if *id != self.project.read(cx).project().manifest().trash {
            cx.emit(TreeEvent::Open { item: id.clone(), focus: false });
        }
    }

    /// `Mod`-click: the item joins or leaves the selection (TR-5).
    pub fn toggle_selected(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        match self.selection.iter().position(|s| s == id) {
            Some(i) => {
                self.selection.remove(i);
            }
            None => self.selection.push(id.clone()),
        }
        self.cursor = Some(id.clone());
        self.anchor = Some(id.clone());
        cx.emit(TreeEvent::SelectionChanged);
        cx.notify();
    }

    /// `Shift`-click: the rows from the anchor to the item (TR-5).
    pub fn select_range(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        let anchor = self.anchor.clone().unwrap_or_else(|| id.clone());
        let rows = self.rows(cx);
        let (Some(a), Some(b)) =
            (rows.iter().position(|(r, _)| *r == anchor), rows.iter().position(|(r, _)| r == id))
        else {
            return self.select_only(id, cx);
        };
        let (lo, hi) = (a.min(b), a.max(b));
        self.selection = rows[lo..=hi].iter().map(|(r, _)| r.clone()).collect();
        self.cursor = Some(id.clone());
        cx.emit(TreeEvent::SelectionChanged);
        cx.notify();
    }

    fn click(&mut self, id: &ItemId, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = ev.modifiers();
        if ev.click_count() >= 2 && !m.modified() {
            self.start_rename(id, window, cx);
            return;
        }
        self.focus.focus(window, cx);
        if m.alt {
            self.select_only(id, cx);
            cx.emit(TreeEvent::OpenInNext(id.clone()));
        } else if m.secondary(cx) {
            self.toggle_selected(id, cx);
        } else if m.shift {
            self.select_range(id, cx);
        } else {
            self.select(id, cx);
        }
    }

    /// The items a command from a row's context menu acts on: the
    /// selection when the row is in it, otherwise the row alone.
    fn targets(&self, id: &ItemId, cx: &App) -> Vec<ItemId> {
        if self.selection.contains(id) { self.selection(cx) } else { vec![id.clone()] }
    }

    /// Expands every ancestor of an item.
    fn reveal(&mut self, id: &ItemId, cx: &App) {
        let p = self.project.read(cx).project();
        let mut cur = p.item(id).and_then(|i| i.parent.clone());
        while let Some(a) = cur {
            if self.expanded.insert(a.clone()) {
                self.rows_at = None;
            }
            cur = p.item(&a).and_then(|i| i.parent.clone());
        }
    }

    /// Selects items that just changed place, and shows the first.
    fn select_items(&mut self, ids: &[ItemId], cx: &mut Context<Self>) {
        for id in ids {
            self.reveal(id, cx);
        }
        self.selection = ids.to_vec();
        self.cursor = ids.first().cloned();
        self.anchor = self.cursor.clone();
        if let Some(f) = ids.first().cloned() {
            self.scroll_to(&f, cx);
        }
        cx.emit(TreeEvent::SelectionChanged);
    }

    // ------------------------------------------------------------ creating (TR-3)

    /// Where a new item goes: after `editing`, the document being edited
    /// when the editor has focus, otherwise after the selected item; into a
    /// selected root.
    fn new_item_place(&self, editing: Option<ItemId>, cx: &App) -> Place {
        let p = self.project.read(cx).project();
        let anchor = editing.or_else(|| self.cursor.clone()).or_else(|| self.current.clone());
        let manuscript = Place::LastIn(p.manifest().manuscript.clone());
        let Some(a) = anchor.filter(|a| !p.in_trash(a)) else { return manuscript };
        match p.item(&a) {
            Some(it) if it.kind == ItemKind::Root => Place::LastIn(a),
            Some(it) if it.parent.is_some() => Place::After(a),
            _ => manuscript,
        }
    }

    /// Creates an item, shows a new document in the active pane and starts
    /// renaming it.
    pub fn create(&mut self, kind: ItemKind, editing: Option<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        let place = self.new_item_place(editing, cx);
        match self.command(cx, |s| s.create_item(kind, "", place)) {
            Ok(id) => {
                self.reveal(&id, cx);
                self.select_only(&id, cx);
                self.scroll_to(&id, cx);
                if kind == ItemKind::Text {
                    cx.emit(TreeEvent::Open { item: id.clone(), focus: false });
                }
                self.start_rename(&id, window, cx);
                cx.emit(TreeEvent::Changed);
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    // ------------------------------------------------------------ renaming (TR-2)

    fn start_rename(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        if p.is_fixed_root(id) || p.in_trash(id) && p.item(id).is_some_and(|i| i.kind == ItemKind::Root) {
            return;
        }
        let Some(title) = p.item(id).map(|it| it.title.clone()) else { return };
        let placeholder = cx.t("item.untitled");
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(title));
        let subs = vec![cx.subscribe_in(&input, window, |this: &mut Self, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } => this.commit_rename(true, window, cx),
            InputEvent::Blur => this.commit_rename(false, window, cx),
            _ => {}
        })];
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.renaming = Some(Renaming { item: id.clone(), input, _subs: subs });
        cx.notify();
    }

    fn commit_rename(&mut self, refocus: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.renaming.take() else { return };
        let new = r.input.read(cx).value().trim().to_string();
        let old = self.project.read(cx).project().item(&r.item).map(|i| i.title.clone()).unwrap_or_default();
        if new != old
            && let Err(e) = self.command(cx, |s| s.rename(&r.item, &new))
        {
            self.refused(e, cx);
        }
        if refocus {
            if self.current.as_ref() == Some(&r.item) {
                // Back to the text of the document just named.
                cx.emit(TreeEvent::Open { item: r.item, focus: true });
            } else {
                self.focus.focus(window, cx);
            }
        }
        cx.notify();
    }

    fn cancel_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.renaming.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    // ------------------------------------------------------------ trash (TR-10)

    /// Moves items to the trash, and selects the row that took the place
    /// of the first, so that the keyboard keeps working.
    pub fn trash(&mut self, ids: &[ItemId], cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        let ids: Vec<ItemId> = ids
            .iter()
            .filter(|id| p.item(id).is_some_and(|i| i.kind != ItemKind::Root) && !p.in_trash(id))
            .cloned()
            .collect();
        if ids.is_empty() {
            return;
        }
        let idx = self.rows(cx).iter().position(|(r, _)| ids.contains(r));
        match self.command(cx, |s| s.move_to_trash(&ids)) {
            Ok(()) => {
                let rows = self.rows(cx);
                let next = idx.and_then(|i| rows.get(i.min(rows.len().saturating_sub(1)))).map(|r| r.0.clone());
                match next {
                    Some(n) => self.select_only(&n, cx),
                    None => {
                        self.selection.clear();
                        cx.emit(TreeEvent::SelectionChanged);
                    }
                }
                self.notices.update(cx, |n, cx| n.text(cx.t("tree.trashed"), cx));
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    /// Restores items from the trash; those inside a trashed item stay with it.
    pub fn restore(&mut self, ids: &[ItemId], cx: &mut Context<Self>) {
        let mut back = Vec::new();
        for id in ids {
            match self.command(cx, |s| s.restore_from_trash(id)) {
                Ok(()) => back.push(id.clone()),
                Err(e) => self.refused(e, cx),
            }
        }
        if !back.is_empty() {
            self.select_items(&back, cx);
        }
        cx.notify();
    }

    // ------------------------------------------------------------ undo (TR-11)

    // Open documents take the texts an undone split or merge puts back (ED-46).
    fn undo(&mut self, _: &TreeUndo, _: &mut Window, cx: &mut Context<Self>) {
        let r = self.project.update(cx, |p, cx| p.undo_tree(false, cx));
        self.show_outcome(r, cx);
    }

    fn redo(&mut self, _: &TreeRedo, _: &mut Window, cx: &mut Context<Self>) {
        let r = self.project.update(cx, |p, cx| p.undo_tree(true, cx));
        self.show_outcome(r, cx);
    }

    /// Selects an item and starts renaming it: a document a split just made
    /// (ED-43).
    pub fn rename_new(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        self.reveal(id, cx);
        self.select_only(id, cx);
        self.scroll_to(id, cx);
        self.start_rename(id, window, cx);
    }

    /// Shows the item an undo or redo was about, unless it is now in the trash.
    fn show_outcome(&mut self, r: Option<Result<Outcome, StoreError>>, cx: &mut Context<Self>) {
        match r {
            None => return,
            Some(Ok(o)) => {
                let p = self.project.read(cx).project();
                if let Some(s) = o.subject.filter(|s| p.item(s).is_some() && !p.in_trash(s)) {
                    self.reveal(&s, cx);
                    self.select_only(&s, cx);
                    self.scroll_to(&s, cx);
                    cx.emit(TreeEvent::Changed);
                }
            }
            Some(Err(e)) => self.refused(e, cx),
        }
        cx.notify();
    }

    // ------------------------------------------------------------ moving (TR-4, TR-6)

    fn nudge(&mut self, nudge: Nudge, cx: &mut Context<Self>) {
        let Some(s) = self.cursor.clone() else { return };
        let Some(place) = self.project.read(cx).project().nudge_place(&s, nudge) else { return };
        match self.command(cx, |p| p.move_items(std::slice::from_ref(&s), place)) {
            Ok(()) => {
                self.reveal(&s, cx);
                self.scroll_to(&s, cx);
                cx.emit(TreeEvent::Changed);
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    /// TR-4: items dropped on a row go before it, after it or into it;
    /// dropped on the trash, they are trashed (TR-10). One command, undone
    /// in one step.
    pub fn drop_on(&mut self, target: &ItemId, at: DropAt, items: &[ItemId], cx: &mut Context<Self>) {
        self.drop = None;
        self.hover = None;
        if items.contains(target) {
            cx.notify();
            return;
        }
        let p = self.project.read(cx).project();
        let r = if *target == p.manifest().trash {
            self.command(cx, |s| s.move_to_trash(items))
        } else {
            match p.drop_place(target, at, self.expanded.contains(target)) {
                Some(place) => self.command(cx, |s| s.move_items(items, place)),
                None => Err(StoreError::CannotHold),
            }
        };
        match r {
            Ok(()) => {
                let moved = self.project.read(cx).project().in_tree_order(items);
                if !moved.iter().any(|id| self.project.read(cx).project().in_trash(id)) {
                    self.select_items(&moved, cx);
                }
                cx.emit(TreeEvent::Changed);
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    /// The pointer moved over a row during a drag: where the items would go.
    fn drag_over_row(&mut self, id: &ItemId, ev: &DragMoveEvent<DraggedItems>, cx: &mut Context<Self>) {
        let (pos, b) = (ev.event.position, ev.bounds);
        if !b.contains(&pos) {
            return;
        }
        let fraction = (pos.y - b.top()).as_f32() / b.size.height.as_f32().max(1.0);
        let p = self.project.read(cx).project();
        let Some(it) = p.item(id) else { return };
        let at = DropAt::at(fraction, it.kind.can_have_children(), it.parent.is_none());
        let collapsed = !self.expanded.contains(id) && !p.children(id).is_empty();
        if self.drop.as_ref() != Some(&(id.clone(), at)) {
            self.drop = Some((id.clone(), at));
            cx.notify();
        }
        // A collapsed container under the pointer opens after a moment.
        if at == DropAt::Into && collapsed {
            if self.hover.as_ref().is_none_or(|(h, _)| h != id) {
                let target = id.clone();
                let task = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(HOVER_EXPAND).await;
                    let _ = this.update(cx, |t: &mut TreeView, cx| {
                        let still = t.drop.as_ref().is_some_and(|(d, _)| *d == target);
                        if still && cx.has_active_drag() && t.expanded.insert(target.clone()) {
                            t.expansion_changed(cx);
                        }
                    });
                });
                self.hover = Some((id.clone(), task));
            }
        } else {
            self.hover = None;
        }
    }

    /// The pointer moved during a drag: off the tree the drop line goes; near
    /// its top or bottom edge the tree scrolls (TR-4).
    fn drag_over_tree(&mut self, ev: &DragMoveEvent<DraggedItems>, cx: &mut Context<Self>) {
        let (pos, b) = (ev.event.position, ev.bounds);
        if !b.contains(&pos) {
            self.edge_step = 0.0;
            if self.drop.take().is_some() {
                self.hover = None;
                cx.notify();
            }
            return;
        }
        self.edge_step = if pos.y < b.top() + px(SCROLL_BAND) {
            ROW_HEIGHT / 2.0
        } else if pos.y > b.bottom() - px(SCROLL_BAND) {
            -ROW_HEIGHT / 2.0
        } else {
            0.0
        };
        // The rows go on scrolling while the pointer rests in the band.
        if self.edge_step != 0.0 && !self.edge_scrolling {
            self.edge_scrolling = true;
            cx.spawn(async move |this, cx| {
                loop {
                    let go = this.update(cx, |t: &mut TreeView, cx| {
                        if t.edge_step == 0.0 || !cx.has_active_drag() {
                            t.edge_scrolling = false;
                            return false;
                        }
                        let handle = t.scroll.0.borrow().base_handle.clone();
                        let (off, max) = (handle.offset(), handle.max_offset());
                        let y = (off.y.as_f32() + t.edge_step).clamp(-max.y.as_f32(), 0.0);
                        if y != off.y.as_f32() {
                            handle.set_offset(point(off.x, px(y)));
                            // Other rows are under the pointer now: the target waits for its next move.
                            t.drop = None;
                            t.hover = None;
                            cx.notify();
                        }
                        true
                    });
                    if !matches!(go, Ok(true)) {
                        break;
                    }
                    cx.background_executor().timer(EDGE_SCROLL_EVERY).await;
                }
            })
            .detach();
        }
    }

    // ------------------------------------------------------------ keyboard (TR-6)

    fn step(&mut self, d: isize, extend: bool, cx: &mut Context<Self>) {
        let cursor = self.cursor.clone();
        let rows = self.rows(cx);
        if rows.is_empty() {
            return;
        }
        let i = cursor.and_then(|s| rows.iter().position(|(r, _)| *r == s));
        let j = match i {
            Some(i) => (i as isize + d).clamp(0, rows.len() as isize - 1) as usize,
            None => 0,
        };
        let id = rows[j].0.clone();
        self.scroll.scroll_to_item(j, ScrollStrategy::Nearest);
        if extend {
            self.select_range(&id, cx);
        } else {
            self.select_only(&id, cx);
        }
    }

    fn expand(&mut self, _: &TreeExpand, _: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.cursor.clone() else { return };
        let first = self.project.read(cx).project().children(&s).first().cloned();
        let Some(first) = first else { return };
        if self.expanded.insert(s) {
            self.expansion_changed(cx);
        } else {
            // Already expanded: move to the first child.
            self.select_only(&first, cx);
            self.scroll_to(&first, cx);
        }
    }

    fn collapse(&mut self, _: &TreeCollapse, _: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.cursor.clone() else { return };
        if self.expanded.remove(&s) {
            self.expansion_changed(cx);
        } else if let Some(p) = self.project.read(cx).project().item(&s).and_then(|i| i.parent.clone()) {
            self.select_only(&p, cx);
            self.scroll_to(&p, cx);
        }
    }

    /// TR-6: `Enter` opens the item in the active pane: a document in the
    /// Editor view, a container in the Continuous view. The trash and items
    /// with no text expand instead.
    fn open(&mut self, _: &TreeOpen, _: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.cursor.clone() else { return };
        let p = self.project.read(cx).project();
        let opens = s != p.manifest().trash && p.item(&s).is_some_and(|it| it.kind.can_have_children());
        if opens {
            cx.emit(TreeEvent::Open { item: s, focus: true });
        } else {
            self.toggle_expanded(&s, cx);
        }
    }

    fn toggle_expanded(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        if !self.expanded.remove(id) {
            self.expanded.insert(id.clone());
        }
        self.expansion_changed(cx);
    }

    fn on_cursor(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Self, &ItemId, &mut Context<Self>)) {
        if let Some(s) = self.cursor.clone() {
            f(self, &s, cx);
        }
    }

    /// Sets a label, a status, or a kind on items, as one command.
    fn set_meta(&mut self, ids: &[ItemId], change: MetaChange, cx: &mut Context<Self>) {
        if let Err(e) = self.command(cx, |p| p.set_meta(ids, change)) {
            self.refused(e, cx);
        }
        cx.notify();
    }

    /// Creates an item next to a row from its context menu.
    fn create_at(&mut self, id: &ItemId, kind: ItemKind, window: &mut Window, cx: &mut Context<Self>) {
        self.select_only(id, cx);
        self.create(kind, None, window, cx);
    }

    // ------------------------------------------------------------ rendering

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let c = chrome(cx);
        let dragging = cx.has_active_drag();
        let rows: Vec<(ItemId, usize)> = self.rows(cx).get(range).unwrap_or_default().to_vec();
        let selection = self.selection(cx);
        let weak = cx.entity().downgrade();
        let p = self.project.read(cx).project();
        let trash = p.manifest().trash.clone();
        let mut out = Vec::with_capacity(rows.len());
        for (id, depth) in rows {
            let Some(it) = p.item(&id) else { continue };
            let has_children = !p.children(&id).is_empty();
            let expanded = self.expanded.contains(&id);
            let selected = self.selection.contains(&id);
            let current = self.current.as_ref() == Some(&id);
            let in_trash_top = it.parent.as_ref() == Some(&trash);
            let icon = match it.kind {
                ItemKind::Text => IconName::FileText,
                ItemKind::Root if id == trash => IconName::Delete,
                _ if expanded && has_children => IconName::FolderOpen,
                _ => IconName::Folder,
            };
            let chevron: AnyElement = if has_children {
                let id2 = id.clone();
                div()
                    .id(SharedString::from(format!("tw-{id}")))
                    .w(px(16.0))
                    .flex()
                    .justify_center()
                    .cursor_pointer()
                    .child(
                        Icon::new(if expanded { IconName::ChevronDown } else { IconName::ChevronRight })
                            .xsmall()
                            .text_color(c.muted),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.toggle_expanded(&id2, cx)
                    }))
                    .into_any_element()
            } else {
                div().w(px(16.0)).into_any_element()
            };
            let title: AnyElement = match &self.renaming {
                Some(r) if r.item == id => div()
                    .flex_1()
                    .on_action(cx.listener(|this, _: &Escape, window, cx| this.cancel_rename(window, cx)))
                    .child(Input::new(&r.input).xsmall())
                    .into_any_element(),
                _ => {
                    let empty = it.title.trim().is_empty();
                    div()
                        .flex_1()
                        .truncate()
                        .when(empty, |d| d.text_color(c.muted))
                        .when(current, |d| d.font_weight(gpui_kit::FontWeight::MEDIUM))
                        .child(display_title(it, lang))
                        .into_any_element()
                }
            };
            // The label colour as a dot beside the icon (§4.3).
            let dot = it.label.as_deref().and_then(|l| p.manifest().label(l)).and_then(|l| parse_hex(&l.color));
            // A selected row drags the selection; another drags itself.
            let dragged: Vec<ItemId> = if selected { selection.clone() } else { vec![id.clone()] };
            let label = match dragged.as_slice() {
                [one] => p.item(one).map(|it| display_title(it, lang)).unwrap_or_default(),
                many => lang.t_args("tree.n_items", &[("n", &i18n::format_int(many.len()))]),
            };
            let drop_at = self.drop.as_ref().filter(|(d, _)| dragging && *d == id).map(|(_, at)| *at);
            let indent = 4.0 + depth as f32 * 14.0;
            let (id_click, id_middle, id_right, id_move, id_drop, id_menu) =
                (id.clone(), id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
            let mut row = div()
                .id(SharedString::from(format!("tr-{id}")))
                .relative()
                .h(px(ROW_HEIGHT))
                .mx_1()
                .px_1()
                .pl(px(indent))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .gap_1()
                .text_sm()
                .cursor_pointer()
                .when(selected, |d| d.bg(c.selected))
                .when(!selected, |d| d.hover(|d| d.bg(c.hover)))
                .when(drop_at == Some(DropAt::Into), |d| d.border_1().border_color(c.accent))
                .child(chevron)
                .child(Icon::new(icon).small().text_color(c.muted))
                .when_some(dot, |d, col| d.child(div().size(px(7.0)).flex_none().rounded_full().bg(col)))
                .child(title)
                .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| this.click(&id_click, ev, window, cx)))
                // TR-1: a middle click opens in the next pane.
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                        this.select_only(&id_middle, cx);
                        cx.emit(TreeEvent::OpenInNext(id_middle.clone()));
                    }),
                )
                // The context menu acts on the selection the row is in, or on the row.
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                        this.focus.focus(window, cx);
                        if !this.selection.contains(&id_right) {
                            this.select_only(&id_right, cx);
                        }
                    }),
                )
                .on_drag(DraggedItems::new(dragged, label), |d: &DraggedItems, _, _, cx| cx.new(|_| d.clone()))
                .on_drag_move(cx.listener(move |this, ev: &DragMoveEvent<DraggedItems>, _, cx| {
                    this.drag_over_row(&id_move, ev, cx)
                }))
                .on_drop(cx.listener(move |this, d: &DraggedItems, _, cx| {
                    // Only where the drop line shows; none shows after a scroll the pointer has not followed.
                    match this.drop.clone().filter(|(t, _)| *t == id_drop) {
                        Some((_, at)) => this.drop_on(&id_drop, at, &d.items, cx),
                        None => {
                            this.hover = None;
                            cx.notify();
                        }
                    }
                }));
            // TR-4: a line shows where the items would go.
            if let Some(at @ (DropAt::Before | DropAt::After)) = drop_at {
                let line = div().absolute().left(px(indent)).right_0().h(px(2.0)).bg(c.accent);
                row = row.child(if at == DropAt::Before { line.top_0() } else { line.bottom_0() });
            }
            if in_trash_top {
                let id_r = id.clone();
                row = row.child(
                    Button::new(SharedString::from(format!("restore-{id}")))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Undo2)
                        .tooltip(lang.t("tree.restore"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.restore(std::slice::from_ref(&id_r), cx)
                        })),
                );
            }
            let weak = weak.clone();
            out.push(
                row.context_menu(move |menu, window, cx| context_menu(&weak, &id_menu, menu, window, cx))
                    .into_any_element(),
            );
        }
        out
    }
}

/// `#RRGGBB` as a colour.
fn parse_hex(s: &str) -> Option<gpui_kit::Hsla> {
    let v = u32::from_str_radix(s.strip_prefix('#')?, 16).ok()?;
    (s.len() == 7).then(|| gpui_kit::rgb(v).into())
}

/// Runs `f` on the tree from a menu item.
fn act(
    tree: &WeakEntity<TreeView>,
    f: impl Fn(&mut TreeView, &mut Window, &mut Context<TreeView>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let tree = tree.clone();
    move |_, window, cx| {
        let _ = tree.update(cx, |t, cx| f(t, window, cx));
    }
}

/// The context menu of a row (§4.3). It acts on the selection when the row
/// is in it, otherwise on the row alone.
fn context_menu(
    tree: &WeakEntity<TreeView>,
    id: &ItemId,
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(t) = tree.upgrade() else { return menu };
    let lang = cx.lang();
    let targets = t.read(cx).targets(id, cx);
    let project = t.read(cx).project.clone();
    let p = project.read(cx).project();
    let Some(it) = p.item(id) else { return menu };
    let manifest = p.manifest().clone();
    let emit = |ev: TreeEvent| act(tree, move |_, _, cx| cx.emit(ev.clone()));
    if *id == manifest.trash {
        let empty = p.children(id).is_empty();
        return menu.item(
            PopupMenuItem::new(lang.t("tree.empty_trash"))
                .disabled(empty)
                .on_click(emit(TreeEvent::Run(TreeCommand::EmptyTrash, Vec::new()))),
        );
    }
    if p.in_trash(id) {
        let tops: Vec<ItemId> = targets
            .iter()
            .filter(|t| p.item(t).and_then(|i| i.parent.as_ref()) == Some(&manifest.trash))
            .cloned()
            .collect();
        return menu.item(
            PopupMenuItem::new(lang.t("cmd.tree_restore"))
                .disabled(tops.is_empty())
                .on_click(act(tree, move |t, _, cx| t.restore(&tops, cx))),
        );
    }
    let one = targets.len() == 1;
    let root = it.kind == ItemKind::Root;
    let texts: Vec<ItemId> = targets.iter().filter(|t| p.is_document(t)).cloned().collect();
    let all_kind = |k: ItemKind| targets.iter().all(|t| p.item(t).is_some_and(|i| i.kind == k));
    let can_merge = p.merge_plan(&targets).is_ok();
    let (label_now, status_now) = {
        let label = |t: &ItemId| p.item(t).and_then(|i| i.label.clone());
        let status = |t: &ItemId| p.item(t).and_then(|i| i.status.clone());
        let same = |f: &dyn Fn(&ItemId) -> Option<String>| {
            let first = f(&targets[0]);
            targets.iter().all(|t| f(t) == first).then_some(first)
        };
        (same(&label), same(&status))
    };
    let dir = p.item_dir(id);
    let (i1, i2, i3) = (id.clone(), id.clone(), id.clone());
    let mut menu = menu
        .item(PopupMenuItem::new(lang.t("item.new_document")).on_click(act(tree, move |t, w, cx| {
            t.create_at(&i1, ItemKind::Text, w, cx)
        })))
        .item(PopupMenuItem::new(lang.t("item.new_folder")).on_click(act(tree, move |t, w, cx| {
            t.create_at(&i2, ItemKind::Folder, w, cx)
        })))
        .separator();
    if one && !p.is_fixed_root(id) {
        menu = menu.item(
            PopupMenuItem::new(lang.t("cmd.tree_rename")).on_click(act(tree, move |t, w, cx| t.start_rename(&i3, w, cx))),
        );
    }
    if !root && all_kind(ItemKind::Text) {
        let ids = targets.clone();
        menu = menu.item(PopupMenuItem::new(lang.t("tree.convert_folder")).on_click(act(tree, move |t, _, cx| {
            t.set_meta(&ids, MetaChange::Kind(ItemKind::Folder), cx)
        })));
    } else if !root && all_kind(ItemKind::Folder) {
        let ids = targets.clone();
        menu = menu.item(PopupMenuItem::new(lang.t("tree.convert_document")).on_click(act(tree, move |t, _, cx| {
            t.set_meta(&ids, MetaChange::Kind(ItemKind::Text), cx)
        })));
    }
    if !root {
        let (tree1, ids1, labels) = (tree.clone(), targets.clone(), manifest.labels.clone());
        let none = lang.t("meta.none");
        menu = menu.separator().submenu(manifest.label_title.clone(), window, cx, move |m, _, _| {
            let mut m = m.item(
                PopupMenuItem::new(none.clone()).checked(label_now == Some(None)).on_click({
                    let ids = ids1.clone();
                    act(&tree1, move |t, _, cx| t.set_meta(&ids, MetaChange::Label(None), cx))
                }),
            );
            for l in &labels {
                let (ids, lid) = (ids1.clone(), l.id.clone());
                m = m.item(
                    PopupMenuItem::new(l.name.clone())
                        .checked(label_now.as_ref() == Some(&Some(l.id.clone())))
                        .on_click(act(&tree1, move |t, _, cx| t.set_meta(&ids, MetaChange::Label(Some(lid.clone())), cx))),
                );
            }
            m
        });
        let (tree2, ids2, statuses) = (tree.clone(), targets.clone(), manifest.statuses.clone());
        let none = lang.t("meta.none");
        menu = menu.submenu(manifest.status_title.clone(), window, cx, move |m, _, _| {
            let mut m = m.item(
                PopupMenuItem::new(none.clone()).checked(status_now == Some(None)).on_click({
                    let ids = ids2.clone();
                    act(&tree2, move |t, _, cx| t.set_meta(&ids, MetaChange::Status(None), cx))
                }),
            );
            for s in &statuses {
                let (ids, sid) = (ids2.clone(), s.id.clone());
                m = m.item(
                    PopupMenuItem::new(s.name.clone())
                        .checked(status_now.as_ref() == Some(&Some(s.id.clone())))
                        .on_click(act(&tree2, move |t, _, cx| t.set_meta(&ids, MetaChange::Status(Some(sid.clone())), cx))),
                );
            }
            m
        });
    }
    menu = menu.separator();
    if !texts.is_empty() {
        menu = menu.item(
            PopupMenuItem::new(lang.t("cmd.take_snapshot"))
                .on_click(emit(TreeEvent::Run(TreeCommand::Snapshot, texts.clone()))),
        );
    }
    if one && *id != manifest.trash {
        menu = menu.item(
            PopupMenuItem::new(lang.t("tree.open_in_next")).on_click(emit(TreeEvent::OpenInNext(id.clone()))),
        );
    }
    menu = menu
        .item(
            PopupMenuItem::new(lang.t("tree.open_continuous"))
                .on_click(emit(TreeEvent::OpenContinuous(targets.clone()))),
        )
        .separator()
        .item(
            PopupMenuItem::new(lang.t("cmd.copy_for_posting"))
                .on_click(emit(TreeEvent::Run(TreeCommand::CopyForPosting, targets.clone()))),
        )
        .item(PopupMenuItem::new(lang.t("cmd.export")).on_click(emit(TreeEvent::Run(TreeCommand::Export, targets.clone()))));
    if can_merge {
        menu = menu.item(
            PopupMenuItem::new(lang.t("cmd.merge")).on_click(emit(TreeEvent::Run(TreeCommand::Merge, targets.clone()))),
        );
    }
    menu = menu.separator();
    if one {
        menu = menu.item(PopupMenuItem::new(lang.t("tree.reveal")).on_click(move |_, _, cx| cx.reveal_path(&dir)));
    }
    if !root {
        let ids = targets.clone();
        menu = menu.item(PopupMenuItem::new(lang.t("cmd.tree_trash")).on_click(act(tree, move |t, _, cx| t.trash(&ids, cx))));
    }
    menu
}

impl Render for TreeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let count = self.rows(cx).len();
        let list = uniform_list(
            "tree-rows",
            count,
            cx.processor(|this, range: Range<usize>, _, cx| this.render_rows(range, cx)),
        )
        .track_scroll(&self.scroll)
        .size_full()
        .py_1();
        let toolbar = div()
            .h(px(34.0))
            .px_2()
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(c.border)
            .child(sidebar_tabs(SidebarTab::Tree, |_, _, cx: &mut Context<Self>| cx.emit(TreeEvent::ShowSearch), cx))
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(
                        Button::new("tree-new-doc")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Plus)
                            .tooltip(lang.t("item.new_document"))
                            .on_click(cx.listener(|this, _, window, cx| this.create(ItemKind::Text, None, window, cx))),
                    )
                    .child(
                        Button::new("tree-new-folder")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Folder)
                            .tooltip(lang.t("item.new_folder"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.create(ItemKind::Folder, None, window, cx)),
                            ),
                    ),
            );
        div()
            .key_context(TREE)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &TreeUp, _, cx| this.step(-1, false, cx)))
            .on_action(cx.listener(|this, _: &TreeDown, _, cx| this.step(1, false, cx)))
            .on_action(cx.listener(|this, _: &TreeSelectUp, _, cx| this.step(-1, true, cx)))
            .on_action(cx.listener(|this, _: &TreeSelectDown, _, cx| this.step(1, true, cx)))
            .on_action(cx.listener(Self::expand))
            .on_action(cx.listener(Self::collapse))
            .on_action(cx.listener(Self::open))
            .on_action(cx.listener(|this, _: &TreeRename, window, cx| {
                this.on_cursor(cx, |this, s, cx| this.start_rename(s, window, cx))
            }))
            .on_action(cx.listener(|this, _: &TreeTrash, _, cx| {
                let ids = this.selection(cx);
                this.trash(&ids, cx)
            }))
            .on_action(cx.listener(|this, _: &TreeRestore, _, cx| {
                let ids = this.selection(cx);
                this.restore(&ids, cx)
            }))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(|this, _: &TreeMoveUp, _, cx| this.nudge(Nudge::Up, cx)))
            .on_action(cx.listener(|this, _: &TreeMoveDown, _, cx| this.nudge(Nudge::Down, cx)))
            .on_action(cx.listener(|this, _: &TreeIndent, _, cx| this.nudge(Nudge::Indent, cx)))
            .on_action(cx.listener(|this, _: &TreeOutdent, _, cx| this.nudge(Nudge::Outdent, cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(c.sidebar)
            .border_r_1()
            .border_color(c.border)
            .child(toolbar)
            .child(
                div()
                    .id("tree-list")
                    .flex_1()
                    .min_h_0()
                    .on_drag_move(cx.listener(|this, ev: &DragMoveEvent<DraggedItems>, _, cx| {
                        this.drag_over_tree(ev, cx)
                    }))
                    .child(list),
            )
    }
}
