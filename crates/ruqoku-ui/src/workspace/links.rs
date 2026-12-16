//! Making a link from a phrase, and following one.

use std::ops::Range;

use gpui_kit::{App, Context, Entity, WeakEntity, Window};

use ruqoku_core::comments::{Kind, Target};
use ruqoku_core::doc::Pos;
use ruqoku_core::links::Reach;
use ruqoku_core::project::display_title;
use ruqoku_editor::{DocModel, DocPos, EditorView, Translate, ViewSelection};

use super::Workspace;
use crate::finder::FinderKind;
use crate::inspector::quoted;

/// A link being made, while what it links to is chosen.
pub(super) struct NewLink {
    editor: WeakEntity<EditorView>,
    model: Entity<DocModel>,
    /// The phrase it starts from.
    range: Range<Pos>,
    /// The selection the writer had before Link to… ran.
    before: ViewSelection,
    /// The phrase selected so that the writer sees it.
    shown: ViewSelection,
}

impl NewLink {
    /// Gives the editor the selection `to`, unless the writer has moved
    /// the selection meanwhile or the editor no longer shows the phrase's
    /// document where it did.
    fn select(&self, to: ViewSelection, cx: &mut App) {
        let Some(editor) = self.editor.upgrade() else { return };
        editor.update(cx, |e, cx| {
            let src = self.shown.head.src;
            let same = e.selection() == self.shown && src < e.source_count() && *e.source(src) == self.model;
            if same {
                e.set_selection(to, cx);
            }
        });
    }
}

impl Workspace {
    /// Lists what the phrase at the active editor's caret can link to.
    pub(super) fn choose_link_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane().clone();
        pane.update(cx, |p, cx| p.commit_composition(window, cx));
        let Some(editor) = pane.read(cx).editor().cloned() else { return };
        let before = editor.read(cx).selection();
        let Some((model, range)) = editor.update(cx, |e, cx| e.link_phrase(cx)) else { return };
        let shown = editor.read(cx).selection();
        self.open_finder(FinderKind::LinkTargets, window, cx);
        self.new_link = Some(NewLink { editor: editor.downgrade(), model, range, before, shown });
    }

    /// Links the phrase chosen to `target`, and leaves the caret at the
    /// phrase's end with nothing selected. Nothing is written into the text.
    pub(super) fn make_link(&mut self, target: &Target, cx: &mut Context<Self>) {
        let Some(new) = self.new_link.take() else { return };
        let range = new.range.clone();
        let link = new.model.update(cx, |m, cx| m.add_comment(range, Kind::Link(target.clone()), String::new(), cx));
        new.select(ViewSelection::caret(DocPos::new(new.shown.head.src, link.end)), cx);
        let to = self.describe(target, cx);
        let msg = cx.t_args("link.made", &[("phrase", &quoted(&link.quote, cx.lang())), ("target", &to)]);
        self.notices.update(cx, |n, cx| n.text(msg, cx));
    }

    /// Forgets the link being made, if one is, and gives the writer back
    /// the selection they had before Link to… ran.
    pub(super) fn drop_new_link(&mut self, cx: &mut Context<Self>) {
        if let Some(new) = self.new_link.take() {
            new.select(new.before, cx);
        }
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
