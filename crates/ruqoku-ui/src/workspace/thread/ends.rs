//! What following a piece of foreshadowing goes by: its two ends, which one
//! comes next in the book, and where the words it planted come up again. All
//! of it is worked out from the notes and the text alone.

use std::ops::Range;

use ruqoku_core::comments::Comment;
use ruqoku_core::doc::{Document, Pos};
use ruqoku_core::project::{ItemId, WritingMode};

/// With less room than this, two pages of horizontal writing are too narrow
/// beside each other and stand one over the other. Columns only grow fewer.
const ROOM: f32 = 900.0;
/// How much of the text is shown before and after the words found, in
/// characters.
const BEFORE: usize = 12;
const AFTER: usize = 16;
/// How many places are offered.
pub(super) const MOST: usize = 5;

/// One end of a thread: a passage, by the note or the link on it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct End {
    pub doc: ItemId,
    pub note: Comment,
}

/// A piece of foreshadowing as the book has it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Thread {
    pub planted: End,
    /// Every place it pays off, in the order of the book.
    pub payoffs: Vec<End>,
}

impl Thread {
    pub fn id(&self) -> &str {
        &self.planted.note.id
    }

    /// What it is called: what the writer noted, or else the words it is
    /// about, in one line.
    pub fn words(&self) -> String {
        let note = &self.planted.note;
        let of = if note.body.trim().is_empty() { &note.quote } else { &note.body };
        of.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("　")
    }

    /// Which of its payoffs is shown: the one chosen as long as it is there,
    /// or else the first.
    pub fn shown(&self, chosen: Option<&str>) -> Option<usize> {
        let at = chosen.and_then(|id| self.payoffs.iter().position(|p| p.note.id == id));
        at.or((!self.payoffs.is_empty()).then_some(0))
    }
}

/// The thread that `note` belongs to, as its planting or as one of the links
/// that pay it off.
pub(super) fn thread_of<'a>(threads: &'a [Thread], note: &str) -> Option<&'a Thread> {
    let planted = threads.iter().find(|t| t.id() == note);
    planted.or_else(|| threads.iter().find(|t| t.payoffs.iter().any(|p| p.note.id == note)))
}

/// Whether the words a note is about were deleted. It stays at the point
/// where they stood and keeps them as its quote.
pub(super) fn is_gone(note: &Comment) -> bool {
    note.is_point() && !note.quote.trim().is_empty()
}

/// The place after `at` among `count`, or the one before it, round past
/// either end.
pub(super) fn step(at: usize, count: usize, forward: bool) -> usize {
    let count = count.max(1);
    if forward { (at + 1) % count } else { (at + count - 1) % count }
}

/// Whether the two ends stand one over the other in `width`, which isn't
/// known before the first frame.
pub(super) fn stacked(width: Option<f32>, mode: WritingMode) -> bool {
    mode == WritingMode::Horizontal && width.is_some_and(|w| w < ROOM)
}

/// Somewhere the words come up again, with a little of the text round them.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Hit {
    pub doc: ItemId,
    pub range: Range<Pos>,
    pub before: String,
    pub words: String,
    pub after: String,
}

/// The words to look for further on. A long passage is quoted only in part.
pub(super) fn sought(quote: &str) -> &str {
    quote.trim().trim_end_matches('…')
}

/// Adds where `words` come up in `doc` from `from` on to `hits`, which holds
/// no more than [`MOST`].
pub(super) fn look(id: &ItemId, doc: &Document, words: &str, from: Pos, hits: &mut Vec<Hit>) {
    if words.is_empty() {
        return;
    }
    for (para, p) in doc.paragraphs().iter().enumerate().skip(from.para) {
        let start = if para == from.para { from.off } else { 0 };
        let Some(rest) = p.text.get(start..) else { continue };
        for (at, found) in rest.match_indices(words) {
            if hits.len() >= MOST {
                return;
            }
            let (a, b) = (start + at, start + at + found.len());
            hits.push(Hit {
                doc: id.clone(),
                range: Pos::new(para, a)..Pos::new(para, b),
                before: tail(&p.text[..a], BEFORE),
                words: found.to_string(),
                after: head(&p.text[b..], AFTER),
            });
        }
    }
}

fn tail(text: &str, most: usize) -> String {
    match text.char_indices().rev().nth(most - 1) {
        Some((from, _)) if from > 0 => format!("…{}", &text[from..]),
        _ => text.trim_start().to_string(),
    }
}

fn head(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((to, _)) => format!("{}…", &text[..to]),
        None => text.to_string(),
    }
}

/// The thinnest film that turns `page` into `tint` where it is laid over it:
/// its colour, and how much of what is under it it covers. The ink of the
/// text under it keeps nearly all of its own colour. All in red, green and
/// blue from 0 to 1.
pub(super) fn film(tint: [f32; 3], page: [f32; 3]) -> ([f32; 3], f32) {
    let needed = |t: f32, p: f32| {
        if t < p {
            (p - t) / p
        } else if t > p {
            (t - p) / (1.0 - p)
        } else {
            0.0
        }
    };
    let cover = tint.iter().zip(page).map(|(t, p)| needed(*t, p)).fold(0.0, f32::max);
    if cover <= 0.0 {
        return (tint, 0.0);
    }
    let ink = std::array::from_fn(|i| (page[i] + (tint[i] - page[i]) / cover).clamp(0.0, 1.0));
    (ink, cover)
}

#[cfg(test)]
mod tests {
    use ruqoku_core::comments::Kind;
    use ruqoku_core::notation::read_document;

    use super::*;

    fn note(doc: &Document, range: Range<Pos>, body: &str) -> Comment {
        Comment::new(doc, range, Kind::Foreshadowing { paid_off: false }, body.into())
    }

    fn end(note: Comment) -> End {
        End { doc: ItemId::generate(), note }
    }

    fn at(para: usize, text: &str) -> Pos {
        Pos::new(para, text.len())
    }

    #[test]
    fn a_thread_is_called_by_its_note_or_by_its_words() {
        let doc = read_document("机の上に古い手紙があった。");
        let phrase = at(0, "机の上に")..at(0, "机の上に古い手紙");
        let of = |body| Thread { planted: end(note(&doc, phrase.clone(), body)), payoffs: Vec::new() }.words();
        assert_eq!(of("誰が書いたか"), "誰が書いたか");
        assert_eq!(of("誰が書いたか\n\n 父？"), "誰が書いたか　父？", "in one line");
        assert_eq!(of("  "), "古い手紙");
    }

    #[test]
    fn the_payoff_chosen_is_shown_as_long_as_it_is_there() {
        let doc = read_document("一\n二\n三");
        let payoffs: Vec<End> = (0..3).map(|i| end(note(&doc, at(i, "")..at(i, "一"), ""))).collect();
        let last = payoffs[2].note.id.clone();
        let mut t = Thread { planted: payoffs[0].clone(), payoffs };
        assert_eq!(t.shown(None), Some(0));
        assert_eq!(t.shown(Some(&last)), Some(2));
        t.payoffs.pop();
        assert_eq!(t.shown(Some(&last)), Some(0), "back to the first once it is gone");
        t.payoffs.clear();
        assert_eq!(t.shown(Some(&last)), None);
    }

    #[test]
    fn a_thread_is_found_from_either_end() {
        let doc = read_document("一\n二\n三");
        let of = |i| end(note(&doc, at(i, "")..at(i, "一"), ""));
        let threads =
            [Thread { planted: of(0), payoffs: vec![of(1), of(2)] }, Thread { planted: of(1), payoffs: Vec::new() }];
        for note in [threads[0].id(), &threads[0].payoffs[1].note.id] {
            assert_eq!(thread_of(&threads, note), Some(&threads[0]));
        }
        assert_eq!(thread_of(&threads, threads[1].id()), Some(&threads[1]));
        assert_eq!(thread_of(&threads, "elsewhere"), None);
    }

    #[test]
    fn the_last_thread_is_followed_by_the_first() {
        assert_eq!((step(0, 3, true), step(2, 3, true)), (1, 0));
        assert_eq!((step(1, 3, false), step(0, 3, false)), (0, 2));
        assert_eq!((step(0, 1, true), step(0, 1, false)), (0, 0), "a thread alone stays");
        assert_eq!(step(0, 0, false), 0);
    }

    #[test]
    fn a_deleted_passage_leaves_a_point_with_its_words() {
        let doc = read_document("古い手紙\n\n次");
        assert!(!is_gone(&note(&doc, at(0, "")..at(0, "古い手紙"), "")));
        assert!(!is_gone(&note(&doc, at(1, "")..at(1, ""), "場面を足す")), "a note on an empty paragraph");
        let mut deleted = note(&doc, at(0, "")..at(0, "古い手紙"), "");
        deleted.end = deleted.start;
        assert!(is_gone(&deleted));
    }

    #[test]
    fn only_horizontal_pages_stand_one_over_the_other() {
        use WritingMode::{Horizontal, Vertical};
        assert!(stacked(Some(899.0), Horizontal) && !stacked(Some(900.0), Horizontal));
        assert!(!stacked(Some(400.0), Vertical), "columns stand beside each other in any width");
        assert!(!stacked(None, Horizontal), "before the first frame");
    }

    #[test]
    fn words_are_looked_for_after_the_place_they_were_planted_in() {
        let id = ItemId::generate();
        let doc = read_document("古い手紙を見つけた。\nその日の夕方、机の引き出しの奥で古い手紙を読んだ。古い手紙。");
        let mut hits = Vec::new();
        look(&id, &doc, "古い手紙", at(0, "古い手紙"), &mut hits);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].range.start, at(1, "その日の夕方、机の引き出しの奥で"));
        assert_eq!(&doc.para(1).text[hits[0].range.start.off..hits[0].range.end.off], "古い手紙");
        assert_eq!(hits[0].before, "…夕方、机の引き出しの奥で");
        assert_eq!(hits[0].after, "を読んだ。古い手紙。");
        assert_eq!(hits[1].after, "。");

        look(&id, &doc, "", Pos::default(), &mut hits);
        assert_eq!(hits.len(), 2, "no words are found nowhere");
        for _ in 0..4 {
            look(&id, &doc, "古い手紙", Pos::default(), &mut hits);
        }
        assert_eq!(hits.len(), MOST);
    }

    #[test]
    fn a_long_quote_is_looked_for_by_the_part_it_keeps() {
        assert_eq!(sought(" 古い手紙 "), "古い手紙");
        assert_eq!(sought("あの日、彼女が置いていった…"), "あの日、彼女が置いていった");
    }

    #[test]
    fn a_film_turns_the_page_into_the_tint_and_leaves_the_ink() {
        let through = |under: [f32; 3], (ink, cover): ([f32; 3], f32)| -> [f32; 3] {
            std::array::from_fn(|i| under[i] * (1.0 - cover) + ink[i] * cover)
        };
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.002);
        let light = ([0.80, 0.90, 0.76], [0.98, 0.97, 0.94]);
        let dark = ([0.24, 0.32, 0.22], [0.13, 0.12, 0.11]);
        let paper = ([0.70, 0.70, 0.70], [1.0, 1.0, 1.0]);
        for (tint, page) in [light, dark, paper] {
            let film = film(tint, page);
            assert!(near(through(page, film), tint), "{tint:?} over {page:?}");
            assert!(film.1 < 0.35, "it covers {} of the ink", film.1);
        }
        assert!(near(through([0.0; 3], film(paper.0, paper.1)), [0.0; 3]), "black ink stays black under grey");
        assert_eq!(film([0.5; 3], [0.5; 3]).1, 0.0);
    }
}
