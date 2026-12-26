use gpui_kit::{App, Context, Window};
use ruqoku_core::doc::Pos;
use ruqoku_core::project::ItemId;
use ruqoku_core::workspace::{INSPECTOR_WIDTHS, SavedLayout, ViewKind, WindowLayout};
use ruqoku_editor::Translate;

use super::{InspectSource, TREE_WIDTHS, Workspace, make_slot};
use crate::finder::FinderKind;
use crate::widgets::{self, Confirm};

impl Workspace {
    fn capture_layout(&self, cx: &App) -> SavedLayout {
        let mut windows = vec![WindowLayout {
            layout: self.layout.map_ref(|s| s.pane.read(cx).layout_state()),
            active_pane: self.active,
            bounds: None,
        }];
        windows.extend(self.detached_layouts(cx, true));
        SavedLayout {
            windows,
            tree_visible: self.state.tree_visible,
            tree_width: self.tree_width(),
            tree_root: Some(self.tree.read(cx).root().clone()),
            sidebar: self.sidebar,
            inspector_visible: self.state.inspector_visible,
            inspector_width: self.inspector_width(),
            inspector_tab: self.inspector.read(cx).tab(),
        }
    }

    pub(super) fn layout_chosen(&mut self, kind: FinderKind, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(layouts) = self.project.read(cx).saved_layouts() else { return };
        let saved = layouts.get(name);
        let replacement = match kind {
            FinderKind::Items | FinderKind::Commands | FinderKind::ApplyLayout => {
                if let Some(layout) = saved.cloned() {
                    self.apply_layout(layout, window, cx);
                }
                return;
            }
            FinderKind::SaveLayout if !name.trim().is_empty() => Some(self.capture_layout(cx)),
            FinderKind::DeleteLayout if saved.is_some() => None,
            _ => return,
        };
        if saved.is_none() {
            self.store_layout(name, replacement, cx);
            return;
        }
        let (kind, question, button) = if replacement.is_some() {
            (Confirm::Proceed, "layout.replace_confirm", "sheet.update")
        } else {
            (Confirm::Destroy, "layout.delete_confirm", "sheet.delete")
        };
        let message = cx.t_args(question, &[("name", name)]);
        let confirmed = widgets::confirm(kind, &message, None, button, window, cx);
        let name = name.to_owned();
        cx.spawn(async move |this, cx| {
            if confirmed.await {
                let _ = this.update(cx, |ws, cx| ws.store_layout(&name, replacement, cx));
            }
        })
        .detach();
    }

    fn store_layout(&mut self, name: &str, replacement: Option<SavedLayout>, cx: &mut Context<Self>) {
        let key = if replacement.is_some() { "layout.saved" } else { "layout.deleted" };
        self.project.update(cx, |m, _| m.set_layout(name, replacement));
        self.confirm_save(cx.t_args(key, &[("name", name)]), cx);
    }

    fn apply_layout(&mut self, saved: SavedLayout, window: &mut Window, cx: &mut Context<Self>) {
        let mut windows = saved.windows.into_iter();
        let Some(main) = windows.next() else { return };
        self.commit_compositions(window, cx);
        self.focus_on_open = None;
        self.leave_for_chrome(window, cx);

        self.state.tree_visible = saved.tree_visible;
        self.state.tree_width = saved.tree_width.clamp(TREE_WIDTHS.0, TREE_WIDTHS.1);
        self.sidebar = saved.sidebar;
        self.state.inspector_visible = saved.inspector_visible;
        self.state.inspector_width = saved.inspector_width.clamp(INSPECTOR_WIDTHS.0, INSPECTOR_WIDTHS.1);
        self.inspector.update(cx, |i, cx| i.set_tab(saved.inspector_tab, window, cx));
        self.inspect_source = InspectSource::Pane;
        self.inspect_result = None;
        self.tree.update(cx, |t, cx| {
            if let Some(root) = &saved.tree_root {
                t.set_root(root, cx);
            }
            t.select_items(&[], cx);
        });
        self.tile_preview = None;

        self.switch_panes(main, window, cx);
        self.restore_detached(windows, window, cx);
        self.activated(window, cx);
        self.active_pane().update(cx, |p, cx| p.focus(window, cx));
        self.save_state(cx);
    }

    fn switch_panes(&mut self, mut saved: WindowLayout, window: &mut Window, cx: &mut Context<Self>) {
        // Moving the only draft to a separate window leaves an empty main
        // pane. Include that draft, but prefer an unlocked main editor.
        let detached = self.detached_layouts(cx, false);
        self.close_detached(cx);
        let project = self.project.read(cx).project();
        let manuscript = |id: &ItemId| project.is_document(id) && project.in_manuscript(id);
        let mut live: Vec<_> = self.panes().iter().map(|p| p.read(cx).state(cx)).collect();
        let mut current = live
            .iter()
            .chain(detached.iter().filter_map(|w| w.layout.get(0)))
            .enumerate()
            .filter(|(_, p)| p.item.as_ref().is_some_and(manuscript))
            .min_by_key(|(i, p)| (p.locked, *i != self.active))
            .and_then(|(_, p)| {
                let id = p.item.as_ref()?;
                Some((id.clone(), p.continuous_caret.or_else(|| p.carets.get(id).copied()).unwrap_or_default()))
            });

        // The first unlocked manuscript editor or empty pane is the writing
        // pane, even if a reference had focus when the layout was saved.
        for (index, state) in saved.layout.panes_mut().into_iter().enumerate() {
            state.item = None;
            state.continuous_caret = None;
            state.carets = live.get_mut(index).map(|p| std::mem::take(&mut p.carets)).unwrap_or_default();
            state.subject.retain(|id| project.opens_in_pane(id) && !project.in_trash(id));
            if !state.locked
                && state.collection.is_none()
                && matches!(state.view, None | Some(ViewKind::Editor))
                && state.subject.first().is_none_or(manuscript)
                && let Some((id, caret)) = current.take()
            {
                state.view = Some(ViewKind::Editor);
                state.subject = vec![id.clone()];
                state.carets.insert(id, caret);
                saved.active_pane = index;
            }
        }
        self.layout = saved.layout.map_ref(|s| make_slot(&self.project, &self.notices, s, &self.state, window, cx));
        self.restore_panes(&saved.layout, saved.active_pane, window, cx);

        // A Continuous view keeps its subject. Only after opening it do we
        // know whether the current document belongs to it (including collections).
        if let Some((id, caret)) = current
            && let Some((i, pane)) = self.panes().into_iter().enumerate().find(|(_, pane)| {
                let p = pane.read(cx);
                p.is_continuous() && !p.is_locked() && p.shows(&id)
            })
        {
            let pos = Pos::new(caret.para, caret.off);
            pane.update(cx, |p, cx| p.select_in(&id, pos..pos, cx));
            self.active = i;
        }
    }
}
