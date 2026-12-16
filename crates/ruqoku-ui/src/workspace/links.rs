//! Making a link from a phrase, and following one.

use gpui_kit::{Context, Window};

use ruqoku_core::comments::{Kind, Target};
use ruqoku_core::links::Reach;
use ruqoku_core::project::display_title;
use ruqoku_editor::Translate;

use super::Workspace;
use crate::finder::FinderKind;
use crate::inspector::quoted;

impl Workspace {
    /// Lists what the phrase at the active editor's caret can link to.
    pub(super) fn choose_link_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane().clone();
        pane.update(cx, |p, cx| p.commit_composition(window, cx));
        let Some(editor) = pane.read(cx).editor().cloned() else { return };
        let Some(phrase) = editor.update(cx, |e, cx| e.link_phrase(cx)) else { return };
        self.new_link = Some(phrase);
        self.open_finder(FinderKind::LinkTargets, window, cx);
    }

    /// Links the phrase chosen to `target`. Nothing is written into the text.
    pub(super) fn make_link(&mut self, target: &Target, cx: &mut Context<Self>) {
        let Some((model, range)) = self.new_link.take() else { return };
        let link = model.update(cx, |m, cx| m.add_comment(range, Kind::Link(target.clone()), String::new(), cx));
        let to = self.describe(target, cx);
        let msg = cx.t_args("link.made", &[("phrase", &quoted(&link.quote, cx.lang())), ("target", &to)]);
        self.notices.update(cx, |n, cx| n.text(msg, cx));
    }

    /// What `target` points at, in a few words: a document's title, or a
    /// note's phrase and its document's title.
    fn describe(&mut self, target: &Target, cx: &mut Context<Self>) -> String {
        let lang = cx.lang();
        let (_, note) = self.project.update(cx, |m, cx| m.end_of(target, cx));
        let p = self.project.read(cx).project();
        let title = p.item(target.doc()).map(|it| display_title(it, lang)).unwrap_or_default();
        match note {
            Some(n) => lang.t_args("link.to_note", &[("quote", &quoted(&n.quote, lang)), ("title", &title)]),
            None => title,
        }
    }

    /// Opens what `target` points at in the pane beside pane `source`: a
    /// document at its top, a note at its place. A broken link says why it
    /// leads nowhere instead.
    pub(crate) fn follow_link(&mut self, source: usize, target: &Target, window: &mut Window, cx: &mut Context<Self>) {
        let reach = self.project.update(cx, |m, cx| m.reach(target, cx));
        let broken = match reach {
            Reach::Whole => None,
            Reach::Trashed => {
                let p = self.project.read(cx).project();
                let title = p.item(target.doc()).map(|it| display_title(it, cx.lang())).unwrap_or_default();
                Some(cx.t_args("link.trashed", &[("title", &title)]))
            }
            Reach::Gone => Some(cx.t("link.gone")),
        };
        if let Some(msg) = broken {
            self.notices.update(cx, |n, cx| n.text(msg, cx));
            return;
        }
        let doc = target.doc();
        let Some(i) = self.open_in_other_pane(source, doc, window, cx) else { return };
        if let (Some(note), Some(pane)) = (target.note(), self.pane_at(i)) {
            pane.update(cx, |p, cx| p.go_to_note(doc, note.to_string(), cx));
        }
    }
}
