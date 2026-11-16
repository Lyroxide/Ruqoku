//! The tree sidebar (§4.3, M1): select, open, create, rename, trash, restore
//! and keyboard moves (TR-6). The commands and their undo stack (TR-11) live
//! in the project store; the tree runs them and shows the result.
//!
//! The tree is its own view. It re-renders when the project's items change
//! or its own state does, not when text is typed, and it lays out only the
//! rows in sight.

use std::collections::HashSet;
use std::ops::Range;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, ScrollStrategy, SharedString, StatefulInteractiveElement, Styled, Subscription,
    UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};

use ruqoku_core::project::{ItemId, ItemKind, Nudge, Outcome, Place, Project, StoreError, display_title};
use ruqoku_editor::Translate;
use ruqoku_editor::keymap::context::TREE;

use crate::actions::*;
use crate::notices::Notices;
use crate::project::ProjectModel;
use crate::theme::chrome;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeEvent {
    /// Show a document in the active pane (TR-1, TR-6); `focus` moves focus
    /// to it.
    Open { item: ItemId, focus: bool },
    /// Rows were expanded or collapsed: saved with the layout (SH-2).
    Changed,
}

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
    selected: Option<ItemId>,
    /// The document in the active pane, shown in medium weight.
    current: Option<ItemId>,
    renaming: Option<Renaming>,
    /// Visible rows in order, (item, depth), as of `rows_at`.
    rows: Vec<(ItemId, usize)>,
    /// The project revision `rows` were built at; `None` once the expansion changed.
    rows_at: Option<u64>,
    scroll: UniformListScrollHandle,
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
        let subs = vec![cx.observe(&project, |_, _, cx| cx.notify())];
        TreeView {
            project,
            notices,
            focus: cx.focus_handle(),
            expanded: open,
            selected: None,
            current: None,
            renaming: None,
            rows: Vec::new(),
            rows_at: None,
            scroll: UniformListScrollHandle::new(),
            _subs: subs,
        }
    }

    pub fn selected(&self) -> Option<&ItemId> {
        self.selected.as_ref()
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

    /// Follows the active pane: its document is marked, selected and revealed.
    pub fn set_current(&mut self, item: Option<ItemId>, cx: &mut Context<Self>) {
        if self.current == item {
            return;
        }
        self.current = item.clone();
        if let Some(id) = item {
            self.reveal(&id, cx);
            self.selected = Some(id);
            self.scroll_to_selected(cx);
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

    fn scroll_to_selected(&mut self, cx: &App) {
        let Some(s) = self.selected.clone() else { return };
        if let Some(i) = self.rows(cx).iter().position(|(r, _)| *r == s) {
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
    }

    /// A command the store refused, with the reason (§3.3).
    fn refused(&mut self, e: StoreError, cx: &mut Context<Self>) {
        self.notices.update(cx, |n, cx| n.text(cx.t(e.key()), cx));
    }

    /// Selects an item; a document is also shown in the active pane (TR-1).
    fn select(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        self.selected = Some(id.clone());
        if self.project.read(cx).project().is_document(id) {
            cx.emit(TreeEvent::Open { item: id.clone(), focus: false });
        }
        cx.notify();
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

    // ------------------------------------------------------------ creating (TR-3)

    /// Where a new item goes: after `editing`, the document being edited
    /// when the editor has focus, otherwise after the selected item; into a
    /// selected root.
    fn new_item_place(&self, editing: Option<ItemId>, cx: &App) -> Place {
        let p = self.project.read(cx).project();
        let anchor = editing.or_else(|| self.selected.clone()).or_else(|| self.current.clone());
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
                self.selected = Some(id.clone());
                self.scroll_to_selected(cx);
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

    fn trash(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        let p = self.project.read(cx).project();
        if p.item(id).is_none_or(|i| i.kind == ItemKind::Root) || p.in_trash(id) {
            return;
        }
        // Select a neighbour so the keyboard keeps working.
        let idx = self.rows(cx).iter().position(|(r, _)| r == id);
        match self.command(cx, |s| s.move_to_trash(std::slice::from_ref(id))) {
            Ok(()) => {
                let rows = self.rows(cx);
                let next = idx.and_then(|i| rows.get(i.min(rows.len().saturating_sub(1)))).map(|r| r.0.clone());
                self.selected = next;
                self.notices.update(cx, |n, cx| n.text(cx.t("tree.trashed"), cx));
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    fn restore(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        match self.command(cx, |s| s.restore_from_trash(id)) {
            Ok(()) => {
                self.reveal(id, cx);
                self.selected = Some(id.clone());
                self.scroll_to_selected(cx);
            }
            Err(e) => self.refused(e, cx),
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
        self.selected = Some(id.clone());
        self.scroll_to_selected(cx);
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
                    self.selected = Some(s);
                    self.scroll_to_selected(cx);
                    cx.emit(TreeEvent::Changed);
                }
            }
            Some(Err(e)) => self.refused(e, cx),
        }
        cx.notify();
    }

    // ------------------------------------------------------------ moving (TR-6)

    fn nudge(&mut self, nudge: Nudge, cx: &mut Context<Self>) {
        let Some(s) = self.selected.clone() else { return };
        let Some(place) = self.project.read(cx).project().nudge_place(&s, nudge) else { return };
        match self.command(cx, |p| p.move_items(std::slice::from_ref(&s), place)) {
            Ok(()) => {
                self.reveal(&s, cx);
                self.scroll_to_selected(cx);
                cx.emit(TreeEvent::Changed);
            }
            Err(e) => self.refused(e, cx),
        }
        cx.notify();
    }

    // ------------------------------------------------------------ keyboard (TR-6)

    fn step(&mut self, d: isize, cx: &mut Context<Self>) {
        let selected = self.selected.clone();
        let rows = self.rows(cx);
        if rows.is_empty() {
            return;
        }
        let i = selected.and_then(|s| rows.iter().position(|(r, _)| *r == s));
        let j = match i {
            Some(i) => (i as isize + d).clamp(0, rows.len() as isize - 1) as usize,
            None => 0,
        };
        self.selected = Some(rows[j].0.clone());
        self.scroll.scroll_to_item(j, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn expand(&mut self, _: &TreeExpand, _: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.selected.clone() else { return };
        let first = self.project.read(cx).project().children(&s).first().cloned();
        if first.is_none() {
            return;
        }
        if self.expanded.insert(s) {
            self.expansion_changed(cx);
        } else {
            // Already expanded: move to the first child.
            self.selected = first;
            self.scroll_to_selected(cx);
            cx.notify();
        }
    }

    fn collapse(&mut self, _: &TreeCollapse, _: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.selected.clone() else { return };
        if self.expanded.remove(&s) {
            self.expansion_changed(cx);
        } else if let Some(p) = self.project.read(cx).project().item(&s).and_then(|i| i.parent.clone()) {
            self.selected = Some(p);
            self.scroll_to_selected(cx);
            cx.notify();
        }
    }

    fn open(&mut self, _: &TreeOpen, _: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.selected.clone() else { return };
        if self.project.read(cx).project().is_document(&s) {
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

    fn on_selected(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Self, &ItemId, &mut Context<Self>)) {
        if let Some(s) = self.selected.clone() {
            f(self, &s, cx);
        }
    }

    // ------------------------------------------------------------ rendering

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let c = chrome(cx);
        let rows: Vec<(ItemId, usize)> = self.rows(cx).get(range).unwrap_or_default().to_vec();
        let p = self.project.read(cx).project();
        let trash = p.manifest().trash.clone();
        let mut out = Vec::with_capacity(rows.len());
        for (id, depth) in rows {
            let Some(it) = p.item(&id) else { continue };
            let has_children = !p.children(&id).is_empty();
            let expanded = self.expanded.contains(&id);
            let selected = self.selected.as_ref() == Some(&id);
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
            let id_click = id.clone();
            let mut row = div()
                .id(SharedString::from(format!("tr-{id}")))
                .h(px(26.0))
                .mx_1()
                .px_1()
                .pl(px(4.0 + depth as f32 * 14.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .gap_1()
                .text_sm()
                .cursor_pointer()
                .when(selected, |d| d.bg(c.selected))
                .when(!selected, |d| d.hover(|d| d.bg(c.hover)))
                .child(chevron)
                .child(Icon::new(icon).small().text_color(c.muted))
                .child(title)
                .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                    if ev.click_count() >= 2 {
                        this.start_rename(&id_click, window, cx);
                    } else {
                        this.focus.focus(window, cx);
                        this.select(&id_click, cx);
                    }
                }));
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
                            this.restore(&id_r, cx)
                        })),
                );
            }
            out.push(row.into_any_element());
        }
        out
    }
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
        .flex_1()
        .min_h_0()
        .py_1();
        let toolbar = div()
            .h(px(34.0))
            .px_2()
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(c.border)
            .child(div().text_xs().text_color(c.muted).child(lang.t("tree.title")))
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
            .on_action(cx.listener(|this, _: &TreeUp, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &TreeDown, _, cx| this.step(1, cx)))
            .on_action(cx.listener(Self::expand))
            .on_action(cx.listener(Self::collapse))
            .on_action(cx.listener(Self::open))
            .on_action(cx.listener(|this, _: &TreeRename, window, cx| {
                this.on_selected(cx, |this, s, cx| this.start_rename(s, window, cx))
            }))
            .on_action(cx.listener(|this, _: &TreeTrash, _, cx| this.on_selected(cx, |this, s, cx| this.trash(s, cx))))
            .on_action(
                cx.listener(|this, _: &TreeRestore, _, cx| this.on_selected(cx, |this, s, cx| this.restore(s, cx))),
            )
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
            .child(list)
    }
}
