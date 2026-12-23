
use std::ops::Range;

use gpui_kit::{App, Context, Entity, WeakEntity, Window};

use ruqoku_core::comments::{Kind, Target};
use ruqoku_core::doc::Pos;
use ruqoku_core::links::Reach;
use ruqoku_core::project::{ItemId, ItemKind, display_title};
use ruqoku_editor::{DocModel, DocPos, EditorView, Translate, ViewSelection};

use super::Workspace;
use crate::finder::FinderKind;
use crate::inspector::quoted;

pub(super) struct NewLink {
    editor: WeakEntity<EditorView>,
    model: Entity<DocModel>,
    range: Range<Pos>,
    before: ViewSelection,
    shown: ViewSelection,
}

impl NewLink {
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
    pub(super) fn choose_illustration(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane().clone();
        pane.update(cx, |p, cx| p.commit_composition(window, cx));
        let Some(editor) = pane.read(cx).editor() else { return };
        let item = editor.read(cx).caret_source().read(cx).item();
        if !self.project.read(cx).project().in_manuscript(item) {
            let msg = cx.t("illustration.manuscript_only");
            self.notices.update(cx, |n, cx| n.text(msg, cx));
            return;
        }
        self.open_finder(FinderKind::Illustrations, window, cx);
    }

    pub(super) fn insert_illustration(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        let Some(editor) = self.active_pane().read(cx).editor().cloned() else { return };
        let caret = editor.read(cx).selection().head;
        let model = editor.read(cx).caret_source().clone();
        let p = self.project.read(cx).project();
        let Some(image) = p.item(id).filter(|it| it.kind == ItemKind::Image) else { return };
        if !p.in_manuscript(model.read(cx).item()) || p.in_trash(id) {
            return;
        }
        let title = display_title(image, cx.lang());
        let note = model.update(cx, |m, cx| {
            m.add_comment(caret.pos..caret.pos, Kind::Illustration(id.clone()), title.clone(), cx)
        });
        editor.update(cx, |e, cx| e.set_selection(ViewSelection::caret(DocPos::new(caret.src, note.start)), cx));
        let msg = cx.t_args("illustration.inserted", &[("title", &title)]);
        self.notices.update(cx, |n, cx| n.done(msg, cx));
    }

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

    pub(super) fn make_link(&mut self, target: &Target, cx: &mut Context<Self>) {
        let Some(new) = self.new_link.take() else { return };
        let range = new.range.clone();
        let link = new.model.update(cx, |m, cx| m.add_comment(range, Kind::Link(target.clone()), String::new(), cx));
        new.select(ViewSelection::caret(DocPos::new(new.shown.head.src, link.end)), cx);
        let to = self.describe(target, cx);
        let msg = cx.t_args("link.made", &[("phrase", &quoted(&link.quote, cx.lang())), ("target", &to)]);
        self.notices.update(cx, |n, cx| n.done(msg, cx));
    }

    pub(super) fn drop_new_link(&mut self, cx: &mut Context<Self>) {
        if let Some(new) = self.new_link.take() {
            new.select(new.before, cx);
        }
    }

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

    pub(crate) fn follow_link(
        &mut self,
        source: Option<usize>,
        target: &Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        let (doc, in_text) = (target.doc(), target.note().is_some());
        let i = if let Some(source) = source {
            let Some(i) = self.open_in_other_pane(source, doc, in_text, window, cx) else { return };
            i
        } else {
            let Some(i) = self.unlocked_pane(window, cx) else { return };
            if in_text {
                self.open_text(i, doc, window, cx);
            } else {
                self.open_in(i, doc, false, window, cx);
            }
            i
        };
        if let (Some(note), Some(pane)) = (target.note(), self.pane_at(i)) {
            pane.update(cx, |p, cx| p.go_to_note(doc, note.to_string(), cx));
        }
    }
}
