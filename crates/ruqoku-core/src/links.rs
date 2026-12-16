//! Links seen from either end, and the project's foreshadowing, as every
//! document's notes say. Nothing here is saved: it is worked out again from
//! the notes whenever they change.

use std::collections::HashMap;

use crate::comments::{Comment, Kind, Target};
use crate::project::{ItemId, Project};

/// Whether there is something at the end of a link to go to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Whole,
    /// The document, or the note in it, no longer exists.
    Gone,
    /// The document is in the Trash.
    Trashed,
}

impl Reach {
    pub fn is_broken(self) -> bool {
        self != Reach::Whole
    }
}

/// Where `target` stands in `project`. `notes` are those of the target's
/// document, when known; while they are not, a note in it counts as there.
pub fn reach(project: &Project, notes: Option<&[Comment]>, target: &Target) -> Reach {
    let doc = target.doc();
    if !project.is_document(doc) {
        return Reach::Gone;
    }
    if project.in_trash(doc) {
        return Reach::Trashed;
    }
    match (target.note(), notes) {
        (Some(id), Some(notes)) if !notes.iter().any(|c| c.id == id) => Reach::Gone,
        _ => Reach::Whole,
    }
}

/// A link, and the document it is in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tie<'a> {
    pub from: &'a ItemId,
    pub link: &'a Comment,
}

impl<'a> Tie<'a> {
    pub fn target(&self) -> &'a Target {
        self.link.target().expect("a tie is a link")
    }
}

/// A foreshadowing note, the document it is planted in, and the links
/// that point at it: its payoffs.
#[derive(Clone, Debug, PartialEq)]
pub struct Planted<'a> {
    pub doc: &'a ItemId,
    pub note: &'a Comment,
    pub payoffs: usize,
}

/// The notes of the documents in `order`, each in that order, with the
/// links among them.
pub struct Notes<'a> {
    docs: Vec<(&'a ItemId, &'a [Comment])>,
}

impl<'a> Notes<'a> {
    /// The notes of each of `order` that `notes_of` knows, in that order.
    pub fn new(order: &'a [ItemId], notes_of: impl Fn(&ItemId) -> Option<&'a [Comment]>) -> Notes<'a> {
        Notes { docs: order.iter().filter_map(|id| Some((id, notes_of(id)?))).collect() }
    }

    fn links(&self) -> impl Iterator<Item = Tie<'a>> + '_ {
        self.docs.iter().flat_map(|&(from, notes)| {
            notes.iter().filter(|c| c.target().is_some()).map(move |link| Tie { from, link })
        })
    }

    /// The links that point at `doc`, or at a note in it.
    pub fn arriving(&self, doc: &ItemId) -> Vec<Tie<'a>> {
        self.links().filter(|t| t.target().doc() == doc).collect()
    }

    /// The links that point at note `note` of `doc`.
    pub fn payoffs(&self, doc: &ItemId, note: &str) -> Vec<Tie<'a>> {
        self.links().filter(|t| t.target().doc() == doc && t.target().note() == Some(note)).collect()
    }

    /// Every foreshadowing note, in the order of the documents and then of
    /// the text, each with how many links point at it.
    pub fn foreshadowing(&self) -> Vec<Planted<'a>> {
        let mut counts: HashMap<(&ItemId, &str), usize> = HashMap::new();
        for t in self.links() {
            if let Target::Note { doc, note } = t.target() {
                *counts.entry((doc, note.as_str())).or_default() += 1;
            }
        }
        self.docs
            .iter()
            .flat_map(|&(doc, notes)| {
                let counts = &counts;
                notes.iter().filter(|c| matches!(c.kind, Kind::Foreshadowing { .. })).map(move |note| Planted {
                    doc,
                    note,
                    payoffs: counts.get(&(doc, note.id.as_str())).copied().unwrap_or(0),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Pos;
    use crate::i18n::Lang;
    use crate::notation::read_document;
    use crate::project::{ItemKind, Place, Template, WritingMode};

    fn note(text: &str, kind: Kind, body: &str) -> Comment {
        let doc = read_document(text);
        Comment::new(&doc, Pos::new(0, 0)..Pos::new(0, text.len()), kind, body.into())
    }

    fn to(doc: &ItemId, note: Option<&Comment>) -> Kind {
        Kind::Link(match note {
            Some(n) => Target::Note { doc: doc.clone(), note: n.id.clone() },
            None => Target::Document(doc.clone()),
        })
    }

    #[test]
    fn links_are_seen_from_the_far_end_and_counted_as_payoffs() {
        let [a, b, c] = ["01JFA", "01JFB", "01JFC"].map(|s| ItemId::parse(s).unwrap());
        let setup = note("古い鍵", Kind::FORESHADOWING, "鍵は後で使う");
        let other = note("赤い傘", Kind::FORESHADOWING, "傘の伏線");
        let in_a = vec![setup.clone(), other.clone(), note("夕暮れ", Kind::REVISION, "描写")];
        let in_b = vec![note("鍵を回した", to(&a, Some(&setup)), ""), note("設定", to(&c, None), "")];
        let in_c = vec![note("あの鍵", to(&a, Some(&setup)), ""), note("第一話", to(&a, None), "")];
        let order = [a.clone(), b.clone(), c.clone()];
        let notes_of = |id: &ItemId| {
            Some(if *id == a { &in_a[..] } else if *id == b { &in_b[..] } else { &in_c[..] })
        };
        let notes = Notes::new(&order, notes_of);

        let arriving = notes.arriving(&a);
        let arriving: Vec<(&ItemId, &str)> = arriving.iter().map(|t| (t.from, t.link.quote.as_str())).collect();
        assert_eq!(arriving, [(&b, "鍵を回した"), (&c, "あの鍵"), (&c, "第一話")]);
        assert_eq!(notes.payoffs(&a, &setup.id).len(), 2);
        assert!(notes.payoffs(&a, &other.id).is_empty());
        assert!(notes.arriving(&b).is_empty());

        let planted = notes.foreshadowing();
        let planted: Vec<(&str, usize)> = planted.iter().map(|p| (p.note.quote.as_str(), p.payoffs)).collect();
        assert_eq!(planted, [("古い鍵", 2), ("赤い傘", 0)], "revision notes are not foreshadowing");

        let without_c = Notes::new(&order[..2], notes_of);
        assert_eq!(without_c.payoffs(&a, &setup.id).len(), 1, "a document left out counts for nothing");
    }

    #[test]
    fn a_link_breaks_when_its_target_goes_to_the_trash_or_away() {
        let dir = tempfile::TempDir::new().unwrap();
        let root = Project::create(dir.path(), "t", Template::Blank, WritingMode::Horizontal, Lang::En).unwrap();
        let mut p = Project::open_unlocked(&root, Lang::En).unwrap();
        let ms = p.manifest().manuscript.clone();
        let sheet = p.create_item(ItemKind::Text, "設定", Place::LastIn(ms.clone())).unwrap();
        let setup = note("古い鍵", Kind::FORESHADOWING, "");
        let notes = [setup.clone()];
        let to_note = Target::Note { doc: sheet.clone(), note: setup.id.clone() };
        let to_doc = Target::Document(sheet.clone());

        assert_eq!(reach(&p, Some(&notes), &to_note), Reach::Whole);
        assert_eq!(reach(&p, None, &to_note), Reach::Whole, "until its notes are read");
        assert_eq!(reach(&p, Some(&[]), &to_note), Reach::Gone, "the note was deleted");

        p.move_to_trash(std::slice::from_ref(&sheet)).unwrap();
        assert_eq!(reach(&p, Some(&notes), &to_note), Reach::Trashed);
        assert_eq!(reach(&p, Some(&notes), &to_doc), Reach::Trashed);
        p.restore_from_trash(&sheet).unwrap();
        assert_eq!(reach(&p, Some(&notes), &to_doc), Reach::Whole, "whole again once restored");

        p.move_to_trash(std::slice::from_ref(&sheet)).unwrap();
        p.delete_from_trash(std::slice::from_ref(&sheet)).unwrap();
        assert_eq!(reach(&p, Some(&notes), &to_doc), Reach::Gone);
        p.queue().flush(std::time::Duration::from_secs(5)).unwrap();
    }
}
