//! Links seen from either end, and the project's foreshadowing, as every
//! document's notes say.

use std::collections::{HashMap, HashSet};

use crate::comments::{Comment, Kind, Target};
use crate::project::{ItemId, Project};

/// Whether there is something at the end of a link to go to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Whole,
    /// The document, or the note in it, no longer exists.
    Gone,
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
    pub to: &'a ItemId,
    pub link: &'a Comment,
}

/// A foreshadowing note, its document and the number of links to it.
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
    unique_owners: HashMap<&'a str, &'a ItemId>,
}

impl<'a> Notes<'a> {
    pub fn new(order: &'a [ItemId], notes_of: impl Fn(&ItemId) -> Option<&'a [Comment]>) -> Notes<'a> {
        let docs: Vec<_> = order.iter().filter_map(|id| Some((id, notes_of(id)?))).collect();
        let mut unique_owners = HashMap::new();
        let mut ambiguous = HashSet::new();
        for &(doc, notes) in &docs {
            for note in notes {
                if unique_owners.insert(note.id.as_str(), doc).is_some() {
                    ambiguous.insert(note.id.as_str());
                }
            }
        }
        for note in ambiguous {
            unique_owners.remove(note);
        }
        Notes { docs, unique_owners }
    }

    pub fn owners(&self) -> impl Iterator<Item = (&'a str, &'a ItemId)> + '_ {
        self.unique_owners.iter().map(|(&note, &owner)| (note, owner))
    }

    pub fn links(&self) -> impl Iterator<Item = Tie<'a>> + '_ {
        self.docs.iter().flat_map(move |&(from, notes)| {
            notes.iter().filter_map(move |link| {
                let target = link.target()?;
                let to = target.note().and_then(|n| self.unique_owners.get(n).copied()).unwrap_or_else(|| target.doc());
                Some(Tie { from, to, link })
            })
        })
    }

    /// Every foreshadowing note, in the order of the documents and then of
    /// the text, each with how many links point at it.
    pub fn foreshadowing(&self) -> Vec<Planted<'a>> {
        let mut counts: HashMap<(&ItemId, &str), usize> = HashMap::new();
        for t in self.links() {
            if let Some(note) = t.link.target().and_then(Target::note) {
                *counts.entry((t.to, note)).or_default() += 1;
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
    use crate::notation::read_document;
    use crate::project::{ItemKind, Place, Template, tests::new_project};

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

        let arriving: Vec<(&ItemId, &str)> =
            notes.links().filter(|t| t.to == &a).map(|t| (t.from, t.link.quote.as_str())).collect();
        assert_eq!(arriving, [(&b, "鍵を回した"), (&c, "あの鍵"), (&c, "第一話")]);
        assert!(notes.links().all(|t| t.to != &b));

        let planted = notes.foreshadowing();
        let planted: Vec<(&str, usize)> = planted.iter().map(|p| (p.note.quote.as_str(), p.payoffs)).collect();
        assert_eq!(planted, [("古い鍵", 2), ("赤い傘", 0)], "revision notes are not foreshadowing");

        let without_c = Notes::new(&order[..2], notes_of);
        assert_eq!(without_c.foreshadowing()[0].payoffs, 1, "a document left out counts for nothing");

        let moved = Notes::new(&order, |id| {
            if *id == a {
                Some(&[])
            } else if *id == c {
                Some(&in_a)
            } else {
                Some(&in_b)
            }
        });
        assert_eq!(moved.foreshadowing()[0].payoffs, 1);
        assert_eq!(moved.links().next().unwrap().to, &c);
    }

    #[test]
    fn a_link_breaks_when_its_target_goes_to_the_trash_or_away() {
        let (_dir, mut p) = new_project(Template::Blank);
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
        p.restore_from_trash(std::slice::from_ref(&sheet)).unwrap();
        assert_eq!(reach(&p, Some(&notes), &to_doc), Reach::Whole, "whole again once restored");

        p.move_to_trash(std::slice::from_ref(&sheet)).unwrap();
        p.delete_planned(Some(std::slice::from_ref(&sheet)), std::slice::from_ref(&sheet)).unwrap();
        assert_eq!(reach(&p, Some(&notes), &to_doc), Reach::Gone);
        p.queue().flush(std::time::Duration::from_secs(5)).unwrap();
    }
}
