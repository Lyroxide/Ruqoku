//! What the editor is told of the links and pictures in the texts a pane
//! shows: which links lead nowhere, and what to call one in the margin whose
//! note says nothing.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::{Context, SharedString};

use ruqoku_core::comments::{Comment, Kind, Target};
use ruqoku_core::i18n::Lang;
use ruqoku_core::links::Reach;
use ruqoku_core::project::{Project, display_title};
use ruqoku_editor::Translate;

use super::Pane;
use crate::inspector::quoted;

fn end_name(p: &Project, target: &Target, reach: Reach, note: Option<&Comment>, lang: Lang) -> String {
    let title = p.item(target.doc()).map(|it| display_title(it, lang)).unwrap_or_default();
    match (reach, note) {
        (Reach::Trashed, _) => lang.t_args("link.trashed", &[("title", &title)]),
        (Reach::Gone, _) => lang.t("link.gone"),
        (Reach::Whole, Some(n)) => {
            lang.t_args("link.to_note", &[("quote", &quoted(&n.quote, lang)), ("title", &title)])
        }
        (Reach::Whole, None) => title,
    }
}

impl Pane {
    pub(super) fn mark_broken_links(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        let notes: Vec<(String, Kind)> = {
            let e = editor.read(cx);
            (0..e.source_count())
                .flat_map(|i| e.source(i).read(cx).comments().iter())
                .filter(|c| matches!(c.kind, Kind::Link(_) | Kind::Illustration(_)))
                .map(|c| (c.id.clone(), c.kind.clone()))
                .collect()
        };
        let lang = cx.lang();
        let mut broken = HashSet::new();
        let mut names: HashMap<String, SharedString> = HashMap::with_capacity(notes.len());
        self.project.update(cx, |m, cx| {
            for (id, kind) in notes {
                let name = match &kind {
                    Kind::Link(target) => {
                        let (reach, note) = m.end_of(target, cx);
                        if reach.is_broken() {
                            broken.insert(id.clone());
                        }
                        Some(end_name(m.project(), target, reach, note.as_ref(), lang))
                    }
                    Kind::Illustration(image) => m.project().item(image).map(|it| display_title(it, lang)),
                    Kind::Revision { .. } | Kind::Foreshadowing { .. } => None,
                };
                names.extend(name.map(|name| (id, name.into())));
            }
        });
        editor.update(cx, |e, cx| {
            e.set_broken_links(Arc::new(broken), cx);
            e.set_note_names(Arc::new(names), cx);
        });
    }
}
