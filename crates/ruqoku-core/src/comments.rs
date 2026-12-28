//! Notes anchored to phrases or lines in a document: revision notes,
//! foreshadowing, links to another document or note, and illustration placements.
//!
//! The item's attachments folder holds `comments.toml`. Anchors follow edits through [`Delta`].

use std::collections::HashMap;
use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::buffer::{Cause, Delta};
use crate::doc::{Document, Pos};
use crate::edit::Replacement;
use crate::project::ItemId;
use crate::text;
use crate::timestamp::Timestamp;

const MAX_QUOTE_CHARS: usize = 80;

/// What a note is for, each kind with only the states that make sense for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A thing to fix: open, or resolved.
    Revision { resolved: bool },
    /// A setup planted in the text: open, or paid off.
    Foreshadowing { paid_off: bool },
    /// Points somewhere else in the project. It is never open or done.
    Link(Target),
    /// A project image after this paragraph. The body is its alternative text.
    Illustration(ItemId),
}

impl Kind {
    pub const REVISION: Kind = Kind::Revision { resolved: false };
    pub const FORESHADOWING: Kind = Kind::Foreshadowing { paid_off: false };

    pub fn label_key(&self) -> &'static str {
        match self {
            Kind::Revision { .. } => "comment.kind_revision",
            Kind::Foreshadowing { .. } => "comment.kind_foreshadowing",
            Kind::Link(_) => "inspector.link",
            Kind::Illustration(_) => "comment.kind_illustration",
        }
    }

    /// Whether a revision note is resolved or a foreshadowing note paid
    /// off; `None` for a link or illustration.
    pub fn done(&self) -> Option<bool> {
        match *self {
            Kind::Revision { resolved } => Some(resolved),
            Kind::Foreshadowing { paid_off } => Some(paid_off),
            Kind::Link(_) | Kind::Illustration(_) => None,
        }
    }
}

/// Where a link points: a document, or one note in it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Document(ItemId),
    Note { doc: ItemId, note: String },
}

impl Target {
    /// The document pointed at, or the one holding the note pointed at.
    pub fn doc(&self) -> &ItemId {
        match self {
            Target::Document(doc) | Target::Note { doc, .. } => doc,
        }
    }

    pub fn note(&self) -> Option<&str> {
        match self {
            Target::Document(_) => None,
            Target::Note { note, .. } => Some(note),
        }
    }
}

/// A timestamped note anchored to a phrase or point in a document.
#[derive(Clone, Debug, PartialEq)]
pub struct Comment {
    pub id: String,
    pub start: Pos,
    pub end: Pos,
    /// Snapshot of the anchored phrase, shown in the comment list and used to
    /// re-anchor after an external reload or when the phrase is deleted.
    pub quote: String,
    pub body: String,
    pub created: Timestamp,
    pub kind: Kind,
    /// The keys of its entry in `comments.toml` that this version does not
    /// know, written back as they were read.
    pub unknown: toml::Table,
}

impl Comment {
    pub fn new(doc: &Document, range: Range<Pos>, kind: Kind, body: String) -> Self {
        Self::with_timestamp(doc, range, kind, body, Timestamp::now())
    }

    pub fn with_timestamp(doc: &Document, range: Range<Pos>, kind: Kind, body: String, created: Timestamp) -> Self {
        let (start, end) = if matches!(kind, Kind::Illustration(_)) {
            let at = paragraph_end(doc, range.start.para);
            (at, at)
        } else {
            normalized_range(doc, range)
        };
        let quote = extract_quote(doc, start..end);
        Comment { id: new_note_id(), start, end, quote, body, created, kind, unknown: toml::Table::new() }
    }

    pub fn done(&self) -> Option<bool> {
        self.kind.done()
    }

    /// Resolves or reopens a revision note, or pays off or reopens a
    /// foreshadowing note. A link has no such state: `false`, unchanged.
    pub fn set_done(&mut self, done: bool) -> bool {
        match &mut self.kind {
            Kind::Revision { resolved: d } | Kind::Foreshadowing { paid_off: d } if *d != done => {
                *d = done;
                true
            }
            _ => false,
        }
    }

    pub fn target(&self) -> Option<&Target> {
        match &self.kind {
            Kind::Link(t) => Some(t),
            _ => None,
        }
    }

    pub fn range(&self) -> Range<Pos> {
        self.start..self.end
    }

    pub fn is_point(&self) -> bool {
        self.start == self.end
    }

    pub fn touches_para(&self, para: usize) -> bool {
        para >= self.start.para && para <= self.end.para
    }

    fn place_illustration(&mut self, doc: &Document, para: usize) -> bool {
        let at = paragraph_end(doc, para);
        let quote = extract_quote(doc, at..at);
        if self.start == at && self.end == at && self.quote == quote {
            return false;
        }
        self.start = at;
        self.end = at;
        self.quote = quote;
        true
    }

    pub fn contains_pos(&self, pos: Pos) -> bool {
        (self.start..=self.end).contains(&pos)
    }

    fn touches_anchor(&self, rep: &Replacement) -> bool {
        let (a, b) = (rep.range.start, rep.range.end);
        if !self.is_point() {
            a < self.end && self.start < b
        } else if matches!(self.kind, Kind::Illustration(_)) {
            a.para < b.para && (a.para..=b.para).contains(&self.start.para)
        } else {
            a < self.start && self.start <= b
        }
    }

    fn map_replacement(&mut self, rep: &Replacement) {
        let (a, b) = (rep.range.start, rep.range.end);
        if self.is_point() {
            self.start = rep.map(self.start, false);
            self.end = self.start;
        } else if a <= self.start && self.end <= b && (a, b) != (self.start, self.end) {
            self.start = a;
            self.end = a;
        } else {
            self.start = rep.map(self.start, a == b || self.start != a);
            self.end = rep.map(self.end, false);
        }
    }

    fn finish_edit(&mut self, doc: &Document, touched: bool) -> bool {
        if matches!(self.kind, Kind::Illustration(_)) {
            return self.place_illustration(doc, self.start.para);
        }
        let mut range = doc.clamp(self.start)..doc.clamp(self.end);
        // A typed combining mark joins the last character of the phrase.
        if !self.is_point() && range.end < self.end {
            range.end.off = text::next_boundary(&doc.para(range.end.para).text, range.end.off);
        }
        let moved = self.range() != range;
        (self.start, self.end) = (range.start, range.end);
        if (touched || moved) && !self.is_point() {
            let fresh = extract_quote(doc, self.range());
            if !fresh.is_empty() && fresh != self.quote {
                self.quote = fresh;
                return true;
            }
        }
        moved
    }
}

#[derive(Serialize, Deserialize)]
struct File {
    comments: Vec<StoredComment>,
}

#[derive(Serialize, Deserialize)]
struct StoredComment {
    id: String,
    start_para: usize,
    start_off: usize,
    end_para: usize,
    end_off: usize,
    quote: String,
    body: String,
    created: Timestamp,
    kind: StoredKind,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    resolved: bool,
    target: Option<ItemId>,
    target_note: Option<String>,
    #[serde(flatten)]
    unknown: toml::Table,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum StoredKind {
    Revision,
    Foreshadowing,
    Link,
    Illustration,
}

impl StoredComment {
    fn of(c: &Comment) -> StoredComment {
        let (kind, target, target_note) = match &c.kind {
            Kind::Revision { .. } => (StoredKind::Revision, None, None),
            Kind::Foreshadowing { .. } => (StoredKind::Foreshadowing, None, None),
            Kind::Link(t) => (StoredKind::Link, Some(t.doc().clone()), t.note().map(str::to_owned)),
            Kind::Illustration(id) => (StoredKind::Illustration, Some(id.clone()), None),
        };
        StoredComment {
            id: c.id.clone(),
            start_para: c.start.para,
            start_off: c.start.off,
            end_para: c.end.para,
            end_off: c.end.off,
            quote: c.quote.clone(),
            body: c.body.clone(),
            created: c.created,
            kind,
            resolved: c.done().unwrap_or(false),
            target,
            target_note,
            unknown: c.unknown.clone(),
        }
    }

    fn into_comment(self) -> Result<Comment, toml::de::Error> {
        let kind = match (self.kind, self.target) {
            (StoredKind::Revision, _) => Kind::Revision { resolved: self.resolved },
            (StoredKind::Foreshadowing, _) => Kind::Foreshadowing { paid_off: self.resolved },
            (StoredKind::Link, Some(doc)) => Kind::Link(match self.target_note {
                Some(note) => Target::Note { doc, note },
                None => Target::Document(doc),
            }),
            (StoredKind::Illustration, Some(id)) => Kind::Illustration(id),
            _ => return Err(serde::de::Error::missing_field("target")),
        };
        let a = Pos::new(self.start_para, self.start_off);
        let b = Pos::new(self.end_para, self.end_off);
        Ok(Comment {
            id: if self.id.is_empty() { new_note_id() } else { self.id },
            start: a.min(b),
            end: a.max(b),
            quote: self.quote,
            body: self.body,
            created: self.created,
            kind,
            unknown: self.unknown,
        })
    }
}

pub(crate) fn new_note_id() -> String {
    format!("note-{}", crate::timestamp::file_stamp())
}

/// Serializes comments to TOML. An empty slice produces an empty string so the
/// file is removed when no comments remain.
pub fn to_toml(comments: &[Comment]) -> String {
    if comments.is_empty() {
        return String::new();
    }
    let file = File { comments: comments.iter().map(StoredComment::of).collect() };
    toml::to_string_pretty(&file).expect("comments serialize to TOML")
}

pub(crate) fn from_bytes(bytes: &[u8]) -> Result<Vec<Comment>, toml::de::Error> {
    std::str::from_utf8(bytes).map_err(serde::de::Error::custom).and_then(from_toml)
}

/// Parses `comments.toml`. Empty or whitespace-only text yields an empty list.
pub fn from_toml(src: &str) -> Result<Vec<Comment>, toml::de::Error> {
    if src.trim().is_empty() {
        return Ok(Vec::new());
    }
    let file: File = toml::from_str(src)?;
    let mut out = file.comments.into_iter().map(StoredComment::into_comment).collect::<Result<Vec<_>, _>>()?;
    sort_comments(&mut out);
    Ok(out)
}

/// Sorts comments in reading order from start to end of the document.
pub fn sort_comments(comments: &mut [Comment]) {
    comments.sort_by(|a, b| (a.start, a.end, a.created, &a.id).cmp(&(b.start, b.end, b.created, &b.id)));
}

fn normalized_range(doc: &Document, range: Range<Pos>) -> (Pos, Pos) {
    let (a, b) = if range.start <= range.end { (range.start, range.end) } else { (range.end, range.start) };
    (doc.clamp(a), doc.clamp(b))
}

fn paragraph_end(doc: &Document, para: usize) -> Pos {
    let para = para.min(doc.len() - 1);
    Pos::new(para, doc.para(para).len())
}

/// Chooses the range to anchor a new revision note to.
///
/// A non-empty selection is anchored verbatim. A collapsed caret anchors to
/// the sentence under the caret (trimmed of surrounding whitespace), or to the
/// caret itself on an empty paragraph.
pub fn anchor_range(doc: &Document, selection: Range<Pos>) -> Range<Pos> {
    let (start, end) = normalized_range(doc, selection);
    if start < end {
        return start..end;
    }
    let para_text = &doc.para(start.para).text;
    trim_byte_range(para_text, text::sentence_at(para_text, start.off))
        .or_else(|| trim_byte_range(para_text, 0..para_text.len()))
        .map_or(start..start, |r| Pos::new(start.para, r.start)..Pos::new(start.para, r.end))
}

fn trim_byte_range(s: &str, range: Range<usize>) -> Option<Range<usize>> {
    let slice = s.get(range.clone())?;
    let trimmed_start = slice.trim_start();
    let lead = slice.len() - trimmed_start.len();
    let trimmed = trimmed_start.trim_end();
    if trimmed.is_empty() {
        return None;
    }
    let start = range.start + lead;
    let end = start + trimmed.len();
    Some(start..end)
}

pub fn extract_quote(doc: &Document, range: Range<Pos>) -> String {
    let (start, end) = normalized_range(doc, range);
    if start.para == end.para {
        let line = &doc.para(start.para).text;
        let s = if start == end { line } else { &line[start.off..end.off] };
        return text::ellipsize(s.trim(), MAX_QUOTE_CHARS);
    }
    let chars = (start.para..=end.para).flat_map(|p| {
        let text = &doc.para(p).text;
        let a = if p == start.para { start.off } else { 0 };
        let b = if p == end.para { end.off } else { text.len() };
        text[a..b].chars().chain((p < end.para).then_some(' '))
    });
    let mut chars = chars.skip_while(|c| c.is_whitespace());
    let mut quote: String = chars.by_ref().take(MAX_QUOTE_CHARS).collect();
    if chars.any(|c| !c.is_whitespace()) {
        quote.push('…');
    } else {
        quote.truncate(quote.trim_end().len());
    }
    quote
}

pub(crate) fn replace_in_project(
    notes: &mut [Comment],
    before: &Document,
    edits: &crate::search::BodyEdits,
    after: &Document,
) {
    reanchor_comments(notes, before);
    for c in notes.iter_mut() {
        for rep in edits.through(c.end) {
            c.map_replacement(rep);
        }
        c.finish_edit(after, true);
    }
    sort_comments(notes);
}

type Anchors = HashMap<u64, HashMap<String, (Range<Pos>, String)>>;

#[derive(Default)]
pub struct CommentHistory {
    undo: Anchors,
    redo: Anchors,
}

impl CommentHistory {
    pub fn map_through_delta(&mut self, comments: &mut [Comment], delta: &Delta, doc: &Document) -> bool {
        if comments.is_empty() {
            return false;
        }
        let mut changed = false;
        let mut touched = vec![false; comments.len()];
        for applied in &delta.applied {
            let (seq, restore, save) = match applied.cause {
                Cause::Edit { seq, .. } => {
                    self.redo.clear();
                    (seq, None, &mut self.undo)
                }
                Cause::Undo { seq, .. } => (seq, self.undo.remove(&seq), &mut self.redo),
                Cause::Redo { seq, .. } => (seq, self.redo.remove(&seq), &mut self.undo),
                Cause::Reset => {
                    *self = Self::default();
                    return reanchor_comments(comments, doc);
                }
            };
            for (c, touched) in comments.iter_mut().zip(&mut touched) {
                let before = c.range();
                let saved = restore.as_ref().and_then(|anchors| anchors.get(&c.id));
                let mut affected = saved.is_some();
                for change in &applied.changes {
                    for rep in change.replacements() {
                        affected |= c.touches_anchor(&rep);
                        c.map_replacement(&rep);
                    }
                    if matches!(c.kind, Kind::Illustration(_))
                        && let Some(p) = c.start.para.checked_sub(change.start).and_then(|i| change.new.get(i))
                    {
                        c.start.off = p.len();
                        c.end = c.start;
                    }
                }
                if affected {
                    *touched = true;
                    save.entry(seq)
                        .or_default()
                        .entry(c.id.clone())
                        .or_insert_with(|| (before.clone(), c.quote.clone()));
                }
                if let Some((range, quote)) = saved {
                    c.start = range.start;
                    c.end = range.end;
                    changed |= c.quote != *quote;
                    c.quote.clone_from(quote);
                }
                changed |= c.range() != before;
            }
        }
        for (c, touched) in comments.iter_mut().zip(touched) {
            changed |= c.finish_edit(doc, touched);
        }
        if changed {
            sort_comments(comments);
        }
        changed
    }
}

/// Relocating a note after an external text edit changes its display position,
/// not the file that tree Undo must check and restore.
#[derive(Clone, Debug, Default)]
pub struct AnchoredComments {
    pub current: Vec<Comment>,
    stored: Option<Vec<Comment>>,
}

impl AnchoredComments {
    pub fn load(list: Vec<Comment>, doc: &Document) -> Self {
        let mut notes = Self { current: list, stored: None };
        notes.reanchor(doc);
        notes
    }

    pub fn reanchor(&mut self, doc: &Document) -> bool {
        let original = self.stored.is_none().then(|| self.current.clone());
        let moved = reanchor_comments(&mut self.current, doc);
        if moved && self.stored.is_none() {
            self.stored = original;
        }
        moved
    }

    /// A local edit queues the whole current list, including any relocated anchors.
    pub fn queued(&mut self) {
        self.stored = None;
    }

    pub(crate) fn into_stored(self) -> Vec<Comment> {
        self.stored.unwrap_or(self.current)
    }
}

/// On reload, prefer the old range. A deleted passage is a point, not an
/// invitation to attach the note to another occurrence of the same words.
pub fn reanchor_comments(comments: &mut [Comment], doc: &Document) -> bool {
    let mut changed = false;
    for c in comments.iter_mut() {
        let start = doc.clamp(c.start);
        let end = doc.clamp(c.end).max(start);
        if matches!(c.kind, Kind::Illustration(_)) {
            let para = find_quote_near(doc, c).map_or(start.para, |r| r.start.para);
            changed |= c.place_illustration(doc, para);
            continue;
        }
        let range = if start < end && extract_quote(doc, start..end) == c.quote {
            start..end
        } else {
            find_quote_near(doc, c).unwrap_or(start..start)
        };
        changed |= c.range() != range;
        (c.start, c.end) = (range.start, range.end);
    }
    if changed {
        sort_comments(comments);
    }
    changed
}

fn find_quote_near(doc: &Document, c: &Comment) -> Option<Range<Pos>> {
    let truncated = c.quote.ends_with('…') && c.quote.chars().count() == MAX_QUOTE_CHARS + 1;
    let needle = if truncated { c.quote.strip_suffix('…')? } else { &c.quote };
    if needle.is_empty() {
        return None;
    }
    let at = doc.clamp(c.start);
    if c.is_point() && !matches!(c.kind, Kind::Illustration(_)) {
        let line = &doc.para(at.para).text;
        let end = Pos::new(at.para, at.off + needle.len());
        return (!truncated && line[at.off..].starts_with(needle) && doc.clamp(end) == end).then_some(at..end);
    }
    let height = c.end.para - c.start.para;
    let prefix = if height == 0 { needle } else { needle.split(' ').next()? };
    let first = prefix.chars().next()?;
    for dist in 0..doc.len() {
        let right = (dist != 0 && at.para + dist < doc.len()).then_some(at.para + dist);
        for para in [at.para.checked_sub(dist), right].into_iter().flatten() {
            let end_para = para.saturating_add(height);
            if end_para >= doc.len() {
                continue;
            }
            if height != 0 {
                let moved = Pos::new(para, c.start.off)..Pos::new(end_para, c.end.off);
                if doc.clamp(moved.start) == moved.start
                    && doc.clamp(moved.end) == moved.end
                    && extract_quote(doc, moved.clone()) == c.quote
                {
                    return Some(moved);
                }
            }
            let line = &doc.para(para).text;
            let overlapping_matches = line.match_indices(first).filter_map(|(off, _)| {
                let start = Pos::new(para, off);
                if !line[off..].starts_with(prefix) || doc.clamp(start) != start {
                    return None;
                }
                let end = if height == 0 {
                    let len = if truncated && !c.is_point() { c.end.off - c.start.off } else { needle.len() };
                    Pos::new(para, off.saturating_add(len))
                } else {
                    Pos::new(end_para, c.end.off)
                };
                let range = start..doc.clamp(end);
                if height == 0 {
                    (range.end == end || truncated).then_some(range)
                } else {
                    (extract_quote(doc, range.clone()) == c.quote).then_some(range)
                }
            });
            if let Some(range) = overlapping_matches.min_by_key(|r| r.start.off.abs_diff(at.off)) {
                return Some(range);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::Buffer;
    use crate::doc::Paragraph;
    use crate::edit::InsertMode;
    use crate::history::{Selection, Sequence, StepKind};
    use crate::notation::read_document;

    #[test]
    fn toml_round_trip_and_empty_removal() {
        assert_eq!(to_toml(&[]), "");
        assert_eq!(from_toml("").unwrap(), Vec::<Comment>::new());
        assert_eq!(from_toml("   \n").unwrap(), Vec::<Comment>::new());

        let doc = read_document("鷺坂町の石段に立つと、雨上がりの匂いがした。\n「まだ間に合う」");
        let t = Timestamp::parse("2026-12-15T15:00:00Z").unwrap();
        let mut c1 = Comment::with_timestamp(
            &doc,
            Pos::new(1, 0)..Pos::new(1, "「まだ間に合う」".len()),
            Kind::REVISION,
            "口調を直す".into(),
            t,
        );
        c1.set_done(true);
        let c0 = Comment::with_timestamp(
            &doc,
            Pos::new(0, 0)..Pos::new(0, "鷺坂町".len()),
            Kind::REVISION,
            "ここで伏線を張る".into(),
            t,
        );
        let serialized = to_toml(&[c1.clone(), c0.clone()]);
        assert!(serialized.contains("kind = \"revision\""));
        let parsed = from_toml(&serialized).unwrap();
        assert_eq!(parsed, vec![c0, c1], "parsed comments are sorted in reading order");
    }

    #[test]
    fn anchor_range_uses_selection_or_sentence_at_caret() {
        let doc = read_document("　雨が降ってきた。傘はない。\n\n次の段落。");
        let r = Pos::new(0, "　".len())..Pos::new(0, "　雨が".len());
        assert_eq!(anchor_range(&doc, r.clone()), r);

        let caret = Pos::new(0, "　雨が降ってきた。傘".len());
        let anchored = anchor_range(&doc, caret..caret);
        assert_eq!(extract_quote(&doc, anchored), "傘はない。");

        let blank = Pos::new(1, 0);
        assert_eq!(anchor_range(&doc, blank..blank), blank..blank);

        let doc = read_document("　朝。夜。　 ");
        let end = Pos::new(0, doc.para(0).text.len());
        assert_eq!(extract_quote(&doc, anchor_range(&doc, end..end)), "朝。夜。");
    }

    #[test]
    fn delta_tracking_preserves_anchors_through_edits_and_undo() {
        let mut buf = Buffer::new(read_document("あいうえお\nかきくけこ"), false, Sequence::new());
        let mut history = CommentHistory::default();
        let start = Pos::new(0, "あ".len());
        let end = Pos::new(0, "あいう".len());
        let mut comments = vec![Comment::new(buf.doc(), start..end, Kind::REVISION, "見直す".into())];
        assert_eq!(comments[0].quote, "いう");

        // Typing right before the anchored phrase shifts it forward without expanding it.
        let at = Selection::caret(start);
        buf.replace(StepKind::Paste, at.range(), &[Paragraph::new("X")], InsertMode::Typed, at);
        let d = buf.take_delta().unwrap();
        assert!(history.map_through_delta(&mut comments, &d, buf.doc()));
        assert_eq!(extract_quote(buf.doc(), comments[0].range()), "いう");

        // Typing right after the anchored phrase does not expand it.
        let after = Selection::caret(comments[0].end);
        buf.replace(StepKind::Paste, after.range(), &[Paragraph::new("Y")], InsertMode::Typed, after);
        let d = buf.take_delta().unwrap();
        history.map_through_delta(&mut comments, &d, buf.doc());
        assert_eq!(extract_quote(buf.doc(), comments[0].range()), "いう");

        // Typing inside the anchored phrase expands it and updates the quote.
        let mid = Pos::new(0, comments[0].start.off + "い".len());
        let mid_sel = Selection::caret(mid);
        buf.replace(StepKind::Paste, mid_sel.range(), &[Paragraph::new("Z")], InsertMode::Typed, mid_sel);
        let d = buf.take_delta().unwrap();
        assert!(history.map_through_delta(&mut comments, &d, buf.doc()));
        assert_eq!(comments[0].quote, "いZう");

        // Undo reverts the anchor and quote cleanly.
        buf.undo();
        let d = buf.take_delta().unwrap();
        assert!(history.map_through_delta(&mut comments, &d, buf.doc()));
        assert_eq!(comments[0].quote, "いう");
    }

    #[test]
    fn reanchor_finds_moved_phrase_after_reload() {
        let doc1 = read_document("一行目。\n鷺坂町の石段を上った。");
        let off = "鷺坂町の".len();
        let mut comments = vec![Comment::new(
            &doc1,
            Pos::new(1, off)..Pos::new(1, off + "石段".len()),
            Kind::REVISION,
            "描写を足す".into(),
        )];
        let doc2 = read_document("新しい序文。\n一行目。\n鷺坂町の石段を上った。");
        assert!(reanchor_comments(&mut comments, &doc2));
        assert_eq!(comments[0].start, Pos::new(2, off));
        assert_eq!(comments[0].end, Pos::new(2, off + "石段".len()));
    }

    #[test]
    fn multiline_quotes_omit_only_outer_whitespace_before_shortening() {
        for n in [0, 1, 79, 80, 81] {
            for tail in ["　 ", " 終"] {
                let doc = read_document(&format!("　\n {}\n\n{tail}", "あ".repeat(n)));
                let full = doc.plain_text().replace('\n', " ");
                assert_eq!(extract_quote(&doc, doc.start()..doc.end()), text::ellipsize(full.trim(), MAX_QUOTE_CHARS));
            }
        }
    }

    #[test]
    fn a_missing_quote_keeps_its_note_without_marking_the_new_words() {
        let doc = read_document("雨だ。");
        let mut notes = [Comment::new(&doc, doc.start()..Pos::new(0, "雨".len()), Kind::REVISION, "直す".into())];
        let before = notes.clone();
        let other = read_document("書き直し。");
        assert!(reanchor_comments(&mut notes, &other));
        assert_eq!(notes[0].range(), other.start()..other.start());
        assert_eq!(notes[0].quote, "雨");
        assert!(reanchor_comments(&mut notes, &doc));
        assert_eq!(notes, before);
    }

    #[test]
    fn an_empty_quote_does_not_mark_words_that_replaced_whitespace() {
        let doc = read_document("　");
        let note = Comment::new(&doc, doc.start()..doc.end(), Kind::REVISION, String::new());
        let mut notes = from_toml(&to_toml(&[note])).unwrap();
        assert!(!reanchor_comments(&mut notes, &doc));
        assert!(reanchor_comments(&mut notes, &read_document("雨")));
        assert!(notes[0].is_point());
    }

    #[test]
    fn a_moved_quote_keeps_the_nearby_occurrence_in_its_paragraph() {
        let doc = read_document("雨のち晴れ、雨");
        let mut notes =
            [Comment::new(&doc, Pos::new(0, "雨のち晴れ、".len())..doc.end(), Kind::REVISION, String::new())];
        let after = read_document("雨のち晴れ、また雨");
        assert!(reanchor_comments(&mut notes, &after));
        assert_eq!(notes[0].end, after.end());
    }

    #[test]
    fn reloaded_quotes_must_cover_whole_characters() {
        for (quote, after, expected) in [("か", "か\u{3099}か", 6..9), ("\u{3099}", "か\u{3099}", 0..0)] {
            let doc = Document::from_plain(quote);
            let mut notes = [Comment::new(&doc, doc.start()..doc.end(), Kind::REVISION, String::new())];
            let updated = Document::from_plain(after);
            reanchor_comments(&mut notes, &updated);
            assert_eq!(notes[0].range(), Pos::new(0, expected.start)..Pos::new(0, expected.end));
            notes[0].start = doc.start();
            notes[0].end = doc.start();
            reanchor_comments(&mut notes, &updated);
            assert!(notes[0].is_point());
        }
    }

    #[test]
    fn moving_a_paragraph_keeps_the_original_part_of_a_repeat_or_line_break() {
        for (text, end) in [("雨雨雨", Pos::new(0, 9)), ("雨\n風", Pos::new(1, 3))] {
            let doc = Document::from_plain(text);
            let mut notes = [Comment::new(&doc, Pos::new(0, 3)..end, Kind::REVISION, String::new())];
            let updated = Document::from_plain(&format!("序\n{text}"));
            assert!(reanchor_comments(&mut notes, &updated));
            assert_eq!(notes[0].range(), Pos::new(1, 3)..updated.end());
        }
    }

    #[test]
    fn undoing_the_deletion_of_a_noted_phrase_brings_the_note_back() {
        let mut buf = Buffer::new(read_document("あいうえお"), false, Sequence::new());
        let mut history = CommentHistory::default();
        let (start, end) = (Pos::new(0, "あ".len()), Pos::new(0, "あいう".len()));
        let mut comments = vec![Comment::new(buf.doc(), start..end, Kind::REVISION, "見直す".into())];
        let del = Selection::new(start, end);
        buf.replace(StepKind::Delete, del.range(), &[Paragraph::default()], InsertMode::Typed, del);
        let d = buf.take_delta().unwrap();
        history.map_through_delta(&mut comments, &d, buf.doc());
        assert_eq!(comments[0].range(), start..start);

        let up_to_point = Selection::new(buf.doc().start(), start);
        buf.replace(StepKind::Delete, up_to_point.range(), &[Paragraph::default()], InsertMode::Typed, up_to_point);
        history.map_through_delta(&mut comments, &buf.take_delta().unwrap(), buf.doc());
        assert_eq!(comments[0].start, buf.doc().start());
        buf.undo().unwrap();
        history.map_through_delta(&mut comments, &buf.take_delta().unwrap(), buf.doc());
        assert_eq!(comments[0].range(), start..start);

        buf.undo();
        let d = buf.take_delta().unwrap();
        assert!(history.map_through_delta(&mut comments, &d, buf.doc()));
        assert_eq!(comments[0].range(), start..end);
        assert_eq!(comments[0].quote, "いう");
    }

    const NOTE: &str = r#"[[comments]]
id = "note-1"
start_para = 1
start_off = 0
end_para = 1
end_off = 24
quote = "「まだ間に合う」"
body = "口調を直す"
created = "2026-12-15T15:00:00Z"
"#;

    #[test]
    fn every_kind_is_written_and_read_back() {
        let doc = &read_document("鷺坂町の石段に立つと、雨上がりの匂いがした。\n「まだ間に合う」");
        let t = Timestamp::parse("2026-12-15T15:00:00Z").unwrap();
        let at = |p: usize, a: &str, b: &str| Pos::new(p, a.len())..Pos::new(p, a.len() + b.len());
        let a = ItemId::parse("scene-1").unwrap();
        let mut setup = Comment::with_timestamp(doc, at(0, "", "鷺坂町"), Kind::FORESHADOWING, "後で回収".into(), t);
        setup.set_done(true);
        let to_doc = Kind::Link(Target::Document(a.clone()));
        let to_note = Kind::Link(Target::Note { doc: a, note: "note-1".into() });
        let notes = vec![
            setup,
            Comment::with_timestamp(doc, at(1, "", "「まだ"), to_doc, String::new(), t),
            Comment::with_timestamp(doc, at(1, "「まだ", "間に合う」"), to_note, "ここで回収".into(), t),
        ];
        let written = to_toml(&notes);
        assert_eq!(from_toml(&written).unwrap(), notes);
        assert!(written.contains("kind = \"foreshadowing\"") && written.contains("kind = \"link\""));
        assert!(written.contains("target_note = \"note-1\""));
    }

    #[test]
    fn keys_this_version_does_not_know_survive_a_rewrite() {
        let src = format!("{NOTE}kind = \"revision\"\ncolour = \"red\"\npriority = 2");
        let mut notes = from_toml(&src).unwrap();
        notes[0].body = "語尾を直す".into();
        let written = to_toml(&notes);
        assert!(written.contains("colour = \"red\"") && written.contains("priority = 2"), "{written}");
        assert_eq!(from_toml(&written).unwrap()[0].unknown, notes[0].unknown);
    }

    #[test]
    fn incomplete_notes_are_not_reinterpreted_as_revisions() {
        for suffix in ["", "kind = \"bookmark\"", "kind = \"link\"", "kind = \"illustration\""] {
            assert!(from_toml(&format!("{NOTE}{suffix}")).is_err(), "{suffix}");
        }
        let without_quote = NOTE.replace("quote = \"「まだ間に合う」\"\n", "");
        assert!(from_toml(&format!("{without_quote}kind = \"revision\"")).is_err());
    }

    #[test]
    fn a_link_has_no_state_to_set() {
        let doc = read_document("あいう");
        let target = Target::Document(ItemId::parse("scene-1").unwrap());
        let mut link = Comment::new(&doc, Pos::new(0, 0)..Pos::new(0, 3), Kind::Link(target.clone()), String::new());
        assert!(!link.set_done(true));
        assert_eq!((link.done(), link.target()), (None, Some(&target)));
        let mut setup = Comment::new(&doc, Pos::new(0, 0)..Pos::new(0, 3), Kind::FORESHADOWING, "回収する".into());
        assert!(setup.set_done(true) && !setup.set_done(true));
        assert_eq!(setup.kind, Kind::Foreshadowing { paid_off: true });
    }

    #[test]
    fn an_illustration_follows_the_paragraph_end_without_becoming_a_phrase_or_link() {
        let mut buf = Buffer::new(read_document("海\n帰り道"), false, Sequence::new());
        let mut history = CommentHistory::default();
        let kind = Kind::Illustration(ItemId::parse("sunset").unwrap());
        let mut picture = Comment::new(buf.doc(), buf.doc().start()..buf.doc().start(), kind, "夕焼け".into());
        assert_eq!(picture.start, Pos::new(0, "海".len()));
        assert!(picture.is_point() && !picture.set_done(true));
        assert_eq!((picture.done(), picture.target()), (None, None));
        let mut notes = from_toml(&to_toml(std::slice::from_ref(&picture))).unwrap();
        assert_eq!(notes, [picture]);
        let at = Selection::caret(notes[0].start);
        buf.replace(StepKind::Paste, at.range(), &[Paragraph::new("辺")], InsertMode::Typed, at);
        assert!(history.map_through_delta(&mut notes, &buf.take_delta().unwrap(), buf.doc()));
        assert_eq!(notes[0].start, Pos::new(0, "海辺".len()));
        let at = Selection::caret(notes[0].start);
        let split = [Paragraph::new(""), Paragraph::new("風")];
        buf.replace(StepKind::Paste, at.range(), &split, InsertMode::Typed, at);
        history.map_through_delta(&mut notes, &buf.take_delta().unwrap(), buf.doc());
        assert_eq!(notes[0].start, Pos::new(0, "海辺".len()));
        assert!(reanchor_comments(&mut notes, &read_document("朝\n海辺\n風\n帰り道")));
        assert_eq!(notes[0].start, Pos::new(1, "海辺".len()));
        assert!(notes[0].is_point());
    }

    fn picture(doc: &Document, para: usize) -> Comment {
        let at = Pos::new(para, 0);
        let kind = Kind::Illustration(ItemId::parse("sunset").unwrap());
        Comment::new(doc, at..at, kind, "夕焼け".into())
    }

    #[test]
    fn undoing_a_join_restores_each_illustration_to_its_own_paragraph() {
        let mut buf = Buffer::new(read_document("海\n帰り道"), false, Sequence::new());
        let mut history = CommentHistory::default();
        let mut notes = vec![picture(buf.doc(), 0), picture(buf.doc(), 1)];
        let original = notes.clone();
        let join = Selection::new(notes[0].start, Pos::new(1, 0));
        buf.replace(StepKind::Delete, join.range(), &[Paragraph::default()], InsertMode::Typed, join);
        history.map_through_delta(&mut notes, &buf.take_delta().unwrap(), buf.doc());
        assert!(notes.iter().all(|n| n.start == buf.doc().end() && n.is_point()));
        let joined = notes.clone();
        buf.undo().unwrap();
        history.map_through_delta(&mut notes, &buf.take_delta().unwrap(), buf.doc());
        assert_eq!(notes, original);
        buf.redo().unwrap();
        history.map_through_delta(&mut notes, &buf.take_delta().unwrap(), buf.doc());
        assert_eq!(notes, joined);
        buf.undo().unwrap();
        history.map_through_delta(&mut notes, &buf.take_delta().unwrap(), buf.doc());
        assert_eq!(notes, original);
    }

    #[test]
    fn undoing_a_replacement_restores_illustrated_blanks_without_reverting_alt_text() {
        let mut buf = Buffer::new(read_document("海辺\n\n帰り道"), false, Sequence::new());
        let mut history = CommentHistory::default();
        let mut notes = vec![picture(buf.doc(), 1)];
        let selection = Selection::new(Pos::new(0, "海".len()), Pos::new(2, "帰".len()));
        buf.replace(StepKind::Typing, selection.range(), &[Paragraph::new("の")], InsertMode::Typed, selection);
        history.map_through_delta(&mut notes, &buf.take_delta().unwrap(), buf.doc());
        assert_eq!(notes[0].start, buf.doc().end());
        notes[0].body = "夕方の海".into();
        buf.undo().unwrap();
        history.map_through_delta(&mut notes, &buf.take_delta().unwrap(), buf.doc());
        assert_eq!(notes[0].start, Pos::new(1, 0));
        assert_eq!(notes[0].body, "夕方の海");
        assert!(notes[0].quote.is_empty());
    }

    #[test]
    fn redoing_a_split_restores_an_illustration_added_after_the_split() {
        let mut buf = Buffer::new(read_document("海辺"), false, Sequence::new());
        let mut history = CommentHistory::default();
        let at = Selection::caret(Pos::new(0, "海".len()));
        let split = [Paragraph::default(), Paragraph::default()];
        buf.replace(StepKind::Break, at.range(), &split, InsertMode::Typed, at);
        buf.take_delta();
        let mut notes = vec![picture(buf.doc(), 0)];
        buf.undo().unwrap();
        history.map_through_delta(&mut notes, &buf.take_delta().unwrap(), buf.doc());
        assert_eq!(notes[0].start, buf.doc().end());
        buf.redo().unwrap();
        history.map_through_delta(&mut notes, &buf.take_delta().unwrap(), buf.doc());
        assert_eq!(notes[0].start, at.head);
    }

    fn check_note_and_undo(b: &mut Buffer, before: Comment, after: Range<Pos>, quote: &str) {
        let mut history = CommentHistory::default();
        let mut notes = [before.clone()];
        let mut check = |b: &mut Buffer, range, quote: &str| {
            history.map_through_delta(&mut notes, &b.take_delta().unwrap(), b.doc());
            assert_eq!(notes[0].range(), range, "in {:?}", b.doc().plain_text());
            assert_eq!(notes[0].quote, quote);
        };
        check(b, after.clone(), quote);
        b.undo().unwrap();
        check(b, before.range(), &before.quote);
        b.redo().unwrap();
        check(b, after, quote);
    }

    #[test]
    fn the_note_follows_the_selected_copy_of_a_repeated_word() {
        let p = |n: usize| Pos::new(0, n * "雨".len());
        for (cut, inserted, expected) in [(1, "", 0..1), (0, "雨", 2..3)] {
            let mut b = Buffer::new(read_document("雨雨"), false, Sequence::new());
            let note = Comment::new(b.doc(), p(1)..p(2), Kind::REVISION, "second".into());
            let sel = Selection::new(p(0), p(cut));
            b.replace(StepKind::Paste, sel.range(), &[Paragraph::new(inserted)], InsertMode::Typed, sel);
            check_note_and_undo(&mut b, note, p(expected.start)..p(expected.end), "雨");
        }
    }

    #[test]
    fn replacing_many_occurrences_and_undoing_keeps_the_second_note() {
        use crate::search::{Matcher, Query, replace_all};

        let m = Matcher::new(&Query::new("雨")).unwrap();
        let p = Pos::new;
        for text in ["雨と雨と雨", "｜雨《あめ》と雨と雨"] {
            for (with, after, quote) in [("雨粒", p(0, 9)..p(0, 15), "雨粒"), (r"雪\n雷", p(1, 6)..p(2, 3), "雪 雷")]
            {
                let mut b = Buffer::new(read_document(text), false, Sequence::new());
                let note = Comment::new(b.doc(), p(0, 6)..p(0, 9), Kind::REVISION, "second".into());
                let sel = Selection::default();
                b.command(StepKind::Command, sel, |doc| {
                    let (changes, _) = replace_all(doc, &m, with, None, &Default::default());
                    (changes, sel, ())
                })
                .unwrap();
                check_note_and_undo(&mut b, note, after, quote);
            }
        }
    }

    #[test]
    fn typing_a_voicing_mark_keeps_the_note_on_the_whole_character() {
        let mut b = Buffer::new(read_document("か"), false, Sequence::new());
        let note = Comment::new(b.doc(), b.doc().start()..b.doc().end(), Kind::REVISION, "kana".into());
        let sel = Selection::caret(b.doc().end());
        b.replace(StepKind::Typing, sel.range(), &[Paragraph::new("\u{3099}")], InsertMode::Typed, sel);
        let range = b.doc().start()..b.doc().end();
        check_note_and_undo(&mut b, note, range, "か\u{3099}");
    }

    #[test]
    fn a_paste_changing_only_spans_does_not_replace_the_noted_text() {
        let mut b = Buffer::new(read_document("春の雨"), false, Sequence::new());
        let original = Pos::new(0, 6)..b.doc().end();
        let note = Comment::new(b.doc(), original.clone(), Kind::REVISION, "rain".into());
        let sel = Selection::new(b.doc().start(), b.doc().end());
        let frag = crate::notation::read_paragraph("春の｜雨《あめ》");
        b.replace(StepKind::Paste, sel.range(), &[frag], InsertMode::Paste, sel);
        check_note_and_undo(&mut b, note, original, "雨");
    }

    #[test]
    fn converting_typed_notation_preserves_notes_on_the_base() {
        use crate::assists::{AssistConfig, on_insert};

        for (prefix, suffix) in [("", "《あめ》"), ("｜", "《あめ》"), ("|", "《あめ》"), ("《《", "》》")]
        {
            let doc = Document::from_plain(&format!("朝\n{prefix}大雨"));
            let before = Pos::new(1, prefix.len() + "大".len())..doc.end();
            let note = Comment::new(&doc, before, Kind::REVISION, "rain".into());
            let mut b = Buffer::new(doc, false, Sequence::new());
            let sel = Selection::caret(b.doc().end());
            let plan = on_insert(b.doc(), sel, suffix, true, b.assist_state(), &AssistConfig::default());
            b.run(plan, sel);
            assert_eq!(b.doc().plain_text(), "朝\n大雨");
            let after = Pos::new(1, 3)..b.doc().end();
            check_note_and_undo(&mut b, note, after, "雨");
        }
    }

    #[test]
    fn undo_restores_exact_note_boundaries_not_just_the_first_matching_excerpt() {
        let text = format!("ab ab\n{}", "雪".repeat(95));
        for (start, end, replacement) in [
            (Pos::new(0, 3), Pos::new(0, 4), ""),
            (Pos::new(0, 4), Pos::new(0, 5), ""),
            (Pos::new(0, 0), Pos::new(1, 285), "new"),
            (Pos::new(0, 0), Pos::new(1, 285), ""),
        ] {
            let mut buf = Buffer::new(read_document(&text), false, Sequence::new());
            let mut history = CommentHistory::default();
            let mut notes = vec![
                Comment::new(buf.doc(), Pos::new(0, 3)..Pos::new(0, 5), Kind::REVISION, "second".into()),
                Comment::new(buf.doc(), Pos::new(0, 3)..buf.doc().end(), Kind::FORESHADOWING, "long".into()),
            ];
            let original = notes.clone();
            let sel = Selection::new(start, end);
            buf.replace(StepKind::Paste, sel.range(), &[Paragraph::new(replacement)], InsertMode::Typed, sel);
            history.map_through_delta(&mut notes, &buf.take_delta().unwrap(), buf.doc());
            let after = notes.clone();
            buf.undo().unwrap();
            history.map_through_delta(&mut notes, &buf.take_delta().unwrap(), buf.doc());
            assert_eq!(notes, original);
            buf.redo().unwrap();
            history.map_through_delta(&mut notes, &buf.take_delta().unwrap(), buf.doc());
            assert_eq!(notes, after);
        }
    }

    #[test]
    fn reload_moves_long_and_multiline_notes_but_not_deleted_ones() {
        let text = format!("first\n{}", "花".repeat(96));
        let doc = read_document(&text);
        let mut notes = [doc.start(), Pos::new(1, 0)]
            .map(|start| Comment::new(&doc, start..doc.end(), Kind::REVISION, String::new()));
        let moved = read_document(&format!("new\n{text}"));
        reanchor_comments(&mut notes, &moved);
        assert_eq!(notes[0].range(), Pos::new(1, 0)..moved.end());
        assert_eq!(notes[1].range(), Pos::new(2, 0)..moved.end());
        notes[0].start = moved.start();
        notes[0].end = moved.start();
        notes[0].quote = "first".into();
        assert!(!reanchor_comments(&mut notes, &moved));
    }
}
