//! The basic tree (§4.3, M1): select, open, create, rename, trash and restore,
//! with its own undo stack (TR-11).

use std::collections::HashSet;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Window, div, prelude::*, px,
};

use ruqoku_core::i18n;
use ruqoku_core::project::{ItemKind, Project, display_title};
use ruqoku_core::workspace::WorkspaceState;

use crate::actions::*;
use crate::theme::Chrome;
use crate::workspace::{ItemId, Workspace};

/// One reversible tree operation (TR-11).
#[derive(Clone, Debug)]
pub enum TreeOp {
    Create(ItemId),
    Rename { id: ItemId, old: String, new: String },
    Trash(ItemId),
    Restore(ItemId),
}

pub struct TreeState {
    pub focus: FocusHandle,
    pub expanded: HashSet<ItemId>,
    pub selected: Option<ItemId>,
    pub renaming: Option<(ItemId, Entity<InputState>, Vec<Subscription>)>,
    pub undo: Vec<TreeOp>,
    pub redo: Vec<TreeOp>,
}

const UNDO_DEPTH: usize = 200;

impl TreeState {
    pub fn new(project: &Project, state: &WorkspaceState, cx: &mut App) -> Self {
        let mut expanded: HashSet<ItemId> = state.expanded.iter().cloned().collect();
        if state.expanded.is_empty() {
            // First open: show the manuscript and the custom roots expanded.
            for r in project.roots() {
                if r != project.manifest.trash {
                    expanded.insert(r.clone());
                }
                for c in project.children(&r) {
                    expanded.insert(c.clone());
                }
            }
        }
        TreeState { focus: cx.focus_handle(), expanded, selected: None, renaming: None, undo: Vec::new(), redo: Vec::new() }
    }
}

impl Workspace {
    /// Visible rows in order: (item, depth).
    fn visible_rows(&self) -> Vec<(ItemId, usize)> {
        let mut out = Vec::new();
        fn walk(p: &Project, exp: &HashSet<ItemId>, id: &str, depth: usize, out: &mut Vec<(ItemId, usize)>) {
            out.push((id.to_string(), depth));
            if exp.contains(id) {
                for c in p.children(id) {
                    walk(p, exp, c, depth + 1, out);
                }
            }
        }
        for r in self.project.roots() {
            walk(&self.project, &self.tree.expanded, &r, 0, &mut out);
        }
        out
    }

    fn push_op(&mut self, op: TreeOp) {
        self.tree.undo.push(op);
        if self.tree.undo.len() > UNDO_DEPTH {
            self.tree.undo.remove(0);
        }
        self.tree.redo.clear();
    }

    fn select(&mut self, id: &str, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.tree.selected = Some(id.to_string());
        if open && self.project.is_document(id) {
            self.open_item(id, false, window, cx);
            self.tree.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn reveal(&mut self, id: &str) {
        let mut cur = self.project.item(id).and_then(|i| i.parent.clone());
        while let Some(p) = cur {
            self.tree.expanded.insert(p.clone());
            cur = self.project.item(&p).and_then(|i| i.parent.clone());
        }
    }

    // ------------------------------------------------------------ creating

    /// Where a new item goes (TR-3): after the edited document when the editor
    /// has focus, otherwise after the selected item; into a selected root.
    fn new_item_place(&self, window: &Window, cx: &App) -> (ItemId, Option<ItemId>) {
        let editor_focused = self.editor.as_ref().is_some_and(|e| e.read(cx).focus_handle(cx).contains_focused(window, cx));
        let anchor = if editor_focused { self.current.clone() } else { self.tree.selected.clone().or(self.current.clone()) };
        let manuscript = self.project.manifest.manuscript.clone();
        let Some(a) = anchor else { return (manuscript, None) };
        if self.project.in_trash(&a) {
            return (manuscript, None);
        }
        match self.project.item(&a) {
            Some(it) if it.kind == ItemKind::Root => (a.clone(), None),
            Some(it) => match &it.parent {
                Some(p) => (p.clone(), Some(a.clone())),
                None => (manuscript, None),
            },
            None => (manuscript, None),
        }
    }

    fn create(&mut self, kind: ItemKind, window: &mut Window, cx: &mut Context<Self>) {
        let (parent, after) = self.new_item_place(window, cx);
        match self.project.create_item(kind, "", &parent, after.as_deref()) {
            Ok(id) => {
                self.push_op(TreeOp::Create(id.clone()));
                self.tree.expanded.insert(parent.clone());
                self.reveal(&id);
                self.tree.selected = Some(id.clone());
                if kind == ItemKind::Text {
                    self.open_item(&id, false, window, cx);
                }
                if !self.state.tree_visible {
                    self.state.tree_visible = true;
                }
                self.start_rename(&id, window, cx);
                self.save_state(cx);
            }
            Err(e) => self.notify_error(i18n::t_args("tree.failed", &[("error", &e.to_string())]), cx),
        }
        cx.notify();
    }

    pub fn new_document(&mut self, _: &NewDocument, window: &mut Window, cx: &mut Context<Self>) {
        self.create(ItemKind::Text, window, cx);
    }

    pub fn new_folder(&mut self, _: &NewFolder, window: &mut Window, cx: &mut Context<Self>) {
        self.create(ItemKind::Folder, window, cx);
    }

    // ------------------------------------------------------------ renaming (TR-2)

    fn start_rename(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.is_fixed_root(id) || self.project.in_trash(id) && self.project.item(id).is_some_and(|i| i.kind == ItemKind::Root) {
            return;
        }
        let Some(it) = self.project.item(id) else { return };
        let title = it.title.clone();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::t("item.untitled")).default_value(title));
        let mut subs = Vec::new();
        subs.push(cx.subscribe_in(&input, window, |ws: &mut Workspace, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } => ws.commit_rename(true, window, cx),
            InputEvent::Blur => ws.commit_rename(false, window, cx),
            _ => {}
        }));
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.tree.renaming = Some((id.to_string(), input, subs));
        cx.notify();
    }

    fn commit_rename(&mut self, refocus: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, input, _subs)) = self.tree.renaming.take() else { return };
        let new = input.read(cx).value().trim().to_string();
        let old = self.project.item(&id).map(|i| i.title.clone()).unwrap_or_default();
        if new != old {
            match self.project.rename(&id, &new) {
                Ok(()) => {
                    self.push_op(TreeOp::Rename { id: id.clone(), old, new });
                    self.title_changed(&id, cx);
                }
                Err(e) => self.notify_error(i18n::t_args("tree.failed", &[("error", &e.to_string())]), cx),
            }
        }
        if refocus {
            if self.current.as_deref() == Some(id.as_str()) {
                self.focus_editor(window, cx);
            } else {
                self.tree.focus.focus(window, cx);
            }
        }
        cx.notify();
    }

    fn cancel_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tree.renaming.take().is_some() {
            self.tree.focus.focus(window, cx);
            cx.notify();
        }
    }

    // ------------------------------------------------------------ trash (TR-10)

    fn trash(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.project.item(id).is_none_or(|i| i.kind == ItemKind::Root) || self.project.in_trash(id) {
            return;
        }
        // Select a neighbour so the keyboard keeps working.
        let rows = self.visible_rows();
        let idx = rows.iter().position(|(r, _)| r == id);
        match self.project.move_to_trash(id) {
            Ok(()) => {
                self.push_op(TreeOp::Trash(id.to_string()));
                let rows = self.visible_rows();
                self.tree.selected = idx.and_then(|i| rows.get(i.min(rows.len().saturating_sub(1)))).map(|r| r.0.clone());
                self.notify_text(i18n::t("tree.trashed"), cx);
            }
            Err(e) => self.notify_error(i18n::t_args("tree.failed", &[("error", &e.to_string())]), cx),
        }
        cx.notify();
    }

    fn restore(&mut self, id: &str, cx: &mut Context<Self>) {
        match self.project.restore_from_trash(id) {
            Ok(()) => {
                self.push_op(TreeOp::Restore(id.to_string()));
                self.reveal(id);
                self.tree.selected = Some(id.to_string());
            }
            Err(e) => self.notify_error(i18n::t_args("tree.failed", &[("error", &e.to_string())]), cx),
        }
        cx.notify();
    }

    fn apply_op(&mut self, op: &TreeOp, undo: bool, cx: &mut Context<Self>) -> std::io::Result<()> {
        match (op, undo) {
            (TreeOp::Create(id), true) | (TreeOp::Trash(id), false) | (TreeOp::Restore(id), true) => self.project.move_to_trash(id),
            (TreeOp::Create(id), false) | (TreeOp::Trash(id), true) | (TreeOp::Restore(id), false) => {
                let r = self.project.restore_from_trash(id);
                self.reveal(id);
                self.tree.selected = Some(id.clone());
                r
            }
            (TreeOp::Rename { id, old, new }, u) => {
                let r = self.project.rename(id, if u { old } else { new });
                self.title_changed(id, cx);
                self.tree.selected = Some(id.clone());
                r
            }
        }
    }

    fn tree_undo(&mut self, _: &TreeUndo, _: &mut Window, cx: &mut Context<Self>) {
        let Some(op) = self.tree.undo.pop() else { return };
        match self.apply_op(&op, true, cx) {
            Ok(()) => self.tree.redo.push(op),
            Err(e) => self.notify_error(i18n::t_args("tree.failed", &[("error", &e.to_string())]), cx),
        }
        cx.notify();
    }

    fn tree_redo(&mut self, _: &TreeRedo, _: &mut Window, cx: &mut Context<Self>) {
        let Some(op) = self.tree.redo.pop() else { return };
        match self.apply_op(&op, false, cx) {
            Ok(()) => self.tree.undo.push(op),
            Err(e) => self.notify_error(i18n::t_args("tree.failed", &[("error", &e.to_string())]), cx),
        }
        cx.notify();
    }

    // ------------------------------------------------------------ keyboard (TR-6)

    fn tree_step(&mut self, d: isize, cx: &mut Context<Self>) {
        let rows = self.visible_rows();
        if rows.is_empty() {
            return;
        }
        let i = self.tree.selected.as_ref().and_then(|s| rows.iter().position(|(r, _)| r == s));
        let j = match i {
            Some(i) => (i as isize + d).clamp(0, rows.len() as isize - 1) as usize,
            None => 0,
        };
        self.tree.selected = Some(rows[j].0.clone());
        cx.notify();
    }

    fn tree_expand(&mut self, _: &TreeExpand, _: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.tree.selected.clone() else { return };
        if self.project.children(&s).is_empty() {
            return;
        }
        if !self.tree.expanded.insert(s.clone()) {
            // Already expanded: move to the first child.
            self.tree.selected = self.project.children(&s).first().cloned();
        }
        self.save_state(cx);
        cx.notify();
    }

    fn tree_collapse(&mut self, _: &TreeCollapse, _: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.tree.selected.clone() else { return };
        if !self.tree.expanded.remove(&s) {
            if let Some(p) = self.project.item(&s).and_then(|i| i.parent.clone()) {
                self.tree.selected = Some(p);
            }
        }
        self.save_state(cx);
        cx.notify();
    }

    fn tree_open(&mut self, _: &TreeOpen, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.tree.selected.clone() else { return };
        if self.project.is_document(&s) {
            self.open_item(&s, true, window, cx);
        } else if !self.tree.expanded.remove(&s) {
            self.tree.expanded.insert(s);
        }
        cx.notify();
    }

    fn toggle_expanded(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.tree.expanded.remove(id) {
            self.tree.expanded.insert(id.to_string());
        }
        self.save_state(cx);
        cx.notify();
    }

    // ------------------------------------------------------------ rendering

    pub fn render_tree(&mut self, c: &Chrome, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.visible_rows();
        let trash = self.project.manifest.trash.clone();
        let mut list = div().id("tree-rows").flex_1().min_h_0().overflow_y_scroll().py_1().flex().flex_col();
        for (id, depth) in rows {
            let Some(it) = self.project.item(&id) else { continue };
            let has_children = !self.project.children(&id).is_empty();
            let expanded = self.tree.expanded.contains(&id);
            let selected = self.tree.selected.as_deref() == Some(id.as_str());
            let current = self.current.as_deref() == Some(id.as_str());
            let in_trash_top = it.parent.as_deref() == Some(trash.as_str());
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
                    .child(Icon::new(if expanded { IconName::ChevronDown } else { IconName::ChevronRight }).xsmall().text_color(c.muted))
                    .on_click(cx.listener(move |ws, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        ws.toggle_expanded(&id2, cx)
                    }))
                    .into_any_element()
            } else {
                div().w(px(16.0)).into_any_element()
            };
            let title: AnyElement = match &self.tree.renaming {
                Some((rid, input, _)) if *rid == id => div()
                    .flex_1()
                    .on_action(cx.listener(|ws, _: &Escape, window, cx| ws.cancel_rename(window, cx)))
                    .child(Input::new(input).xsmall())
                    .into_any_element(),
                _ => {
                    let t = display_title(it);
                    let empty = it.title.trim().is_empty();
                    div()
                        .flex_1()
                        .truncate()
                        .when(empty, |d| d.text_color(c.muted))
                        .when(current, |d| d.font_weight(gpui_kit::FontWeight::MEDIUM))
                        .child(t)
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
                .on_click(cx.listener(move |ws, ev: &ClickEvent, window, cx| {
                    if ev.click_count() >= 2 {
                        ws.start_rename(&id_click, window, cx);
                    } else {
                        ws.tree.focus.focus(window, cx);
                        ws.select(&id_click, true, window, cx);
                    }
                }));
            if in_trash_top {
                let id_r = id.clone();
                row = row.child(
                    Button::new(SharedString::from(format!("restore-{id}")))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Undo2)
                        .tooltip(i18n::t("tree.restore"))
                        .on_click(cx.listener(move |ws, _, _, cx| {
                            cx.stop_propagation();
                            ws.restore(&id_r, cx)
                        })),
                );
            }
            list = list.child(row);
        }
        let toolbar = div()
            .h(px(34.0))
            .px_2()
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(c.border)
            .child(div().text_xs().text_color(c.muted).child(i18n::t("tree.title")))
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(
                        Button::new("tree-new-doc")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Plus)
                            .tooltip(i18n::t("item.new_document"))
                            .on_click(cx.listener(|ws, _, window, cx| ws.create(ItemKind::Text, window, cx))),
                    )
                    .child(
                        Button::new("tree-new-folder")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Folder)
                            .tooltip(i18n::t("item.new_folder"))
                            .on_click(cx.listener(|ws, _, window, cx| ws.create(ItemKind::Folder, window, cx))),
                    ),
            );
        let width = self.state.tree_width.clamp(160.0, 480.0);
        div()
            .key_context(TREE)
            .track_focus(&self.tree.focus)
            .on_action(cx.listener(|ws, _: &TreeUp, _, cx| ws.tree_step(-1, cx)))
            .on_action(cx.listener(|ws, _: &TreeDown, _, cx| ws.tree_step(1, cx)))
            .on_action(cx.listener(Self::tree_expand))
            .on_action(cx.listener(Self::tree_collapse))
            .on_action(cx.listener(Self::tree_open))
            .on_action(cx.listener(|ws, _: &TreeRename, window, cx| {
                if let Some(s) = ws.tree.selected.clone() {
                    ws.start_rename(&s, window, cx);
                }
            }))
            .on_action(cx.listener(|ws, _: &TreeTrash, _, cx| {
                if let Some(s) = ws.tree.selected.clone() {
                    ws.trash(&s, cx);
                }
            }))
            .on_action(cx.listener(|ws, _: &TreeRestore, _, cx| {
                if let Some(s) = ws.tree.selected.clone() {
                    ws.restore(&s, cx);
                }
            }))
            .on_action(cx.listener(Self::tree_undo))
            .on_action(cx.listener(Self::tree_redo))
            .w(px(width))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(c.sidebar)
            .border_r_1()
            .border_color(c.border)
            .child(toolbar)
            .child(list)
            .into_any_element()
    }
}
