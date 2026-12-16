use gpui_kit::{Context, Window};

use ruqoku_core::names::Name;
use ruqoku_editor::Translate;

use super::Workspace;
use crate::finder::FinderKind;

impl Workspace {
    /// Lists the project's names to write one at the active editor's caret.
    pub(super) fn choose_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane().clone();
        if pane.read(cx).editor().is_none() {
            return;
        }
        if self.project.read(cx).names().names().is_empty() {
            let msg = cx.t("names.none");
            self.notices.update(cx, |n, cx| n.text(msg, cx));
            return;
        }
        pane.update(cx, |p, cx| p.commit_composition(window, cx));
        self.open_finder(FinderKind::Names, window, cx);
    }

    pub(super) fn insert_name(&mut self, name: &Name, _: &mut Window, cx: &mut Context<Self>) {
        let rule = self.project.read(cx).project().manifest().name_ruby;
        let Some(editor) = self.active_pane().read(cx).editor().cloned() else { return };
        editor.update(cx, |e, cx| e.insert_name(name, rule, cx));
    }
}
