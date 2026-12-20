//! Notes anchored to phrases or lines in a document: revision notes,
//! foreshadowing, links to another document or note, and illustration placements.
//!
//! Comments live in `comments.toml` beside `text.txt`, keeping the prose
//! completely clean while tracking edits through [`Delta`] and supporting
//! self-proofreading export.

use std::collections::HashMap;
use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::buffer::{Cause, Delta};
use crate::doc::{Document, Pos};
use crate::edit::{Change, Replacement};
use crate::project::ItemId;
use crate::text;
use crate::timestamp::Timestamp;

/// Maximum number of characters kept in a comment's quoted snippet.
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
        Comment {
            id: ulid::Ulid::new().to_string(),
            start,
            end,
            quote,
            body,
            created,
            kind,
            unknown: toml::Table::new(),
        }
    }

    /// Whether the note is resolved or paid off; `None` for a link.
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
        if self.start == self.end {
            pos == self.start
        } else {
            pos >= self.start && pos <= self.end
        }
    }
}

#[derive(Serialize, Deserialize)]
struct File {
    #[serde(default)]
    comments: Vec<StoredComment>,
}

#[derive(Serialize, Deserialize)]
struct StoredComment {
    id: String,
    start_para: usize,
    start_off: usize,
    end_para: usize,
    end_off: usize,
    #[serde(default)]
    quote: String,
    #[serde(default)]
    body: String,
    created: Timestamp,
    #[serde(rename = "resolved", default, skip_serializing_if = "is_false")]
    done: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target_note: Option<String>,
    #[serde(flatten)]
    unknown: toml::Table,
}

const FORESHADOWING: &str = "foreshadowing";
const LINK: &str = "link";
const ILLUSTRATION: &str = "illustration";

impl StoredComment {
    fn of(c: &Comment) -> StoredComment {
        let (done, kind, target, target_note) = match &c.kind {
            Kind::Revision { resolved } => (*resolved, None, None, None),
            Kind::Foreshadowing { paid_off } => (*paid_off, Some(FORESHADOWING), None, None),
            Kind::Link(t) => (false, Some(LINK), Some(t.doc().to_string()), t.note().map(str::to_string)),
            Kind::Illustration(id) => (false, Some(ILLUSTRATION), Some(id.to_string()), None),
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
            done,
            kind: kind.map(str::to_string),
            target,
            target_note,
            unknown: c.unknown.clone(),
        }
    }

    fn kind(&self) -> Kind {
        let target = || {
            let doc = ItemId::parse(self.target.as_deref()?)?;
            Some(match self.target_note.as_deref().filter(|n| !n.is_empty()) {
                Some(note) => Target::Note { doc, note: note.to_string() },
                None => Target::Document(doc),
            })
        };
        let revision = Kind::Revision { resolved: self.done };
        match self.kind.as_deref() {
            Some(FORESHADOWING) => Kind::Foreshadowing { paid_off: self.done },
            Some(LINK) => target().map_or(revision, Kind::Link),
            Some(ILLUSTRATION) => self.target.as_deref().and_then(ItemId::parse).map_or(revision, Kind::Illustration),
            _ => revision,
        }
    }
}

fn is_false(b: &bool) -> bool {
    !b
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

/// Parses `comments.toml`. Empty or whitespace-only text yields an empty list.
pub fn from_toml(src: &str) -> Result<Vec<Comment>, toml::de::Error> {
    if src.trim().is_empty() {
        return Ok(Vec::new());
    }
    let file: File = toml::from_str(src)?;
    let mut out: Vec<Comment> = file
        .comments
        .into_iter()
        .map(|s| {
            let a = Pos::new(s.start_para, s.start_off);
            let b = Pos::new(s.end_para, s.end_off);
            let (start, end) = if a <= b { (a, b) } else { (b, a) };
            let kind = s.kind();
            Comment {
                id: if s.id.is_empty() { ulid::Ulid::new().to_string() } else { s.id },
                start,
                end,
                quote: s.quote,
                body: s.body,
                created: s.created,
                kind,
                unknown: s.unknown,
            }
        })
        .collect();
    sort_comments(&mut out);
    Ok(out)
}

/// Sorts comments in reading order from start to end of the document.
pub fn sort_comments(comments: &mut [Comment]) {
    comments.sort_by(|a, b| {
        a.start
            .cmp(&b.start)
            .then_with(|| a.end.cmp(&b.end))
            .then_with(|| a.created.cmp(&b.created))
            .then_with(|| a.id.cmp(&b.id))
    });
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
    if para_text.trim().is_empty() {
        return start..start;
    }
    let sent = text::sentence_at(para_text, start.off);
    if let Some(trimmed) = trim_byte_range(para_text, sent) {
        return Pos::new(start.para, trimmed.start)..Pos::new(start.para, trimmed.end);
    }
    if let Some(trimmed) = trim_byte_range(para_text, 0..para_text.len()) {
        return Pos::new(start.para, trimmed.start)..Pos::new(start.para, trimmed.end);
    }
    start..start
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

/// Extracts a concise plain-text quote for `range` in `doc`.
pub fn extract_quote(doc: &Document, range: Range<Pos>) -> String {
    let (start, end) = normalized_range(doc, range);
    if start == end {
        return truncate_quote(doc.para(start.para).text.trim(), MAX_QUOTE_CHARS);
    }
    let mut raw = String::new();
    for p in start.para..=end.para {
        if p > start.para {
            raw.push(' ');
        }
        let text = &doc.para(p).text;
        let a = if p == start.para { start.off.min(text.len()) } else { 0 };
        let b = if p == end.para { end.off.min(text.len()) } else { text.len() };
        if a < b {
            raw.push_str(&text[a..b]);
        }
    }
    truncate_quote(raw.trim(), MAX_QUOTE_CHARS)
}

fn truncate_quote(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let mut out = String::new();
    for _ in 0..max_chars {
        let Some(c) = chars.next() else {
            return out;
        };
        out.push(c);
    }
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

/// Maps a comment range through a single replacement, preserving `start <= end`
/// and keeping insertions right before/after the phrase outside the highlight.
fn map_range(start: Pos, end: Pos, rep: &Replacement) -> (Pos, Pos) {
    if start == end {
        let p = rep.map(start, false);
        return (p, p);
    }
    let a = rep.range.start;
    let b = rep.range.end;
    let ins = rep.inserted_end;

    // Pure insertion.
    if a == b {
        let ns = rep.map(start, true);
        let ne = rep.map(end, false);
        return if ns <= ne { (ns, ne) } else { (ns, ns) };
    }

    // Edit strictly after anchor.
    if end <= a {
        return (start, end);
    }
    // Edit strictly before anchor.
    if b <= start {
        return (rep.map(start, true), rep.map(end, false));
    }
    // Edit replaces the exact anchored phrase.
    if a == start && b == end {
        return (a, ins);
    }
    // Edit covers the entire anchor (or more): collapse to deletion/replacement start.
    if a <= start && end <= b {
        return (a, a);
    }
    // Edit strictly inside anchor.
    if start <= a && b <= end {
        let ns = start;
        let ne = rep.map(end, false);
        return if ns <= ne { (ns, ne) } else { (ns, ns) };
    }
    // Edit overlaps the start of the anchor.
    if a < start && start < b && b < end {
        let ns = ins;
        let ne = rep.map(end, false);
        return if ns <= ne { (ns, ne) } else { (ns, ns) };
    }
    // Edit overlaps the end of the anchor.
    if start < a && a < end && end < b {
        return (start, a);
    }
    // Fallback (unreachable given cases above).
    let ns = rep.map(start, false);
    let ne = rep.map(end, false);
    if ns <= ne { (ns, ne) } else { (ns, ns) }
}

/// Joining paragraphs leaves all their illustrations at the same end.
/// Only those lost distinctions need saving, by text step and placement ID.
#[derive(Default)]
pub struct CommentHistory {
    undo: HashMap<u64, HashMap<String, Pos>>,
    redo: HashMap<u64, HashMap<String, Pos>>,
}

impl CommentHistory {
    /// Updates anchored positions and quotes across an edit [`Delta`].
    /// Returns `true` if any comment changed.
    pub fn map_through_delta(&mut self, comments: &mut [Comment], delta: &Delta, doc: &Document) -> bool {
        if comments.is_empty() {
            return false;
        }
        let reps: Vec<Replacement> = delta.changes().map(Change::replacement).collect();
        let mut illustrations: Vec<_> = comments
            .iter_mut()
            .filter(|c| matches!(c.kind, Kind::Illustration(_)))
            .map(|c| (c.start, c))
            .collect();
        let mut rest = reps.as_slice();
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
            let (step, next) = rest.split_at(applied.changes.len());
            rest = next;
            for (at, c) in &mut illustrations {
                let before = *at;
                for (rep, change) in step.iter().zip(&applied.changes) {
                    let a = rep.range.start.para;
                    let b = rep.range.end.para;
                    if a < b && (a..=b).contains(&at.para) {
                        save.entry(seq).or_default().entry(c.id.clone()).or_insert(before);
                    }
                    // Enter at the end starts a paragraph after the illustration.
                    *at = rep.map(*at, false);
                    if let Some(p) = at.para.checked_sub(change.start).and_then(|i| change.new.get(i)) {
                        at.off = p.len();
                    }
                }
                if let Some(saved) = restore.as_ref().and_then(|positions| positions.get(&c.id)) {
                    *at = *saved;
                }
            }
        }
        let mut changed = false;
        for (at, c) in illustrations {
            changed |= c.place_illustration(doc, at.para);
        }
        changed |= map_notes(comments, &reps, doc);
        if changed {
            sort_comments(comments);
        }
        changed
    }
}

fn map_notes(comments: &mut [Comment], reps: &[Replacement], doc: &Document) -> bool {
    let mut changed = false;
    for c in comments.iter_mut() {
        if matches!(c.kind, Kind::Illustration(_)) {
            continue;
        }
        let (orig_s, orig_e) = (c.start, c.end);
        let (mut s, mut e) = (c.start, c.end);
        // From a collapsed note to the end of text inserted at it, or within
        // its phrase's length after it, as that stands after the edit:
        // undoing the deletion of the phrase brings it back there. The
        // narrowed replacement may put the insertion a little after the note.
        let mut inserted: Option<(Pos, Pos)> = None;
        let mut text_touched = false;
        for rep in reps {
            if let Some((a, b)) = inserted {
                inserted = Some(map_range(a, b, rep));
            }
            let at = rep.range.start;
            if s == e
                && at == rep.range.end
                && at.para == s.para
                && (s.off..=s.off + c.quote.len()).contains(&at.off)
            {
                inserted = Some((s, rep.inserted_end));
            }
            if rep.range.start < rep.range.end {
                if rep.range.start < e && s < rep.range.end {
                    text_touched = true;
                }
            } else if s < rep.range.start && rep.range.start < e {
                text_touched = true;
            }
            (s, e) = map_range(s, e, rep);
        }
        let clamped_s = doc.clamp(s);
        let clamped_e = doc.clamp(e).max(clamped_s);
        if clamped_s != s || clamped_e != e {
            text_touched = true;
        }
        (s, e) = (clamped_s, clamped_e);
        if s == e
            && let Some((a, b)) = inserted
            && let Some((qs, qe)) = quote_within(doc, &c.quote, a..b)
        {
            (s, e) = (qs, qe);
            text_touched = true;
        }
        if s != orig_s || e != orig_e {
            c.start = s;
            c.end = e;
            changed = true;
        }
        // Keep the live quote synced while the anchor still spans text; if the
        // anchored text was deleted, retain the last quote so the writer knows
        // what the revision note referred to.
        if (text_touched || c.quote.is_empty()) && c.start < c.end {
            let fresh = extract_quote(doc, c.start..c.end);
            if !fresh.is_empty() && fresh != c.quote {
                c.quote = fresh;
                changed = true;
            }
        }
    }
    changed
}

/// Re-anchors comments after a full document replacement (external reload or
/// snapshot restore). If an anchor's text no longer matches its saved quote,
/// searches outward from its previous paragraph for the quote before clamping.
pub fn reanchor_comments(comments: &mut [Comment], doc: &Document) -> bool {
    if comments.is_empty() {
        return false;
    }
    let mut changed = false;
    for c in comments.iter_mut() {
        if matches!(c.kind, Kind::Illustration(_)) {
            let para = find_quote_near(doc, &c.quote, c.start.para).map_or(c.start.para, |(p, _)| p.para);
            changed |= c.place_illustration(doc, para);
            continue;
        }
        let (orig_s, orig_e) = (c.start, c.end);
        let clamped_s = doc.clamp(c.start);
        let clamped_e = doc.clamp(c.end);
        let valid_match = clamped_s < clamped_e
            && !c.quote.is_empty()
            && extract_quote(doc, clamped_s..clamped_e) == c.quote;
        if valid_match {
            c.start = clamped_s;
            c.end = clamped_e;
        } else if let Some((ns, ne)) = find_quote_near(doc, &c.quote, c.start.para) {
            c.start = ns;
            c.end = ne;
        } else {
            c.start = clamped_s;
            c.end = clamped_e.max(clamped_s);
        }
        if c.start != orig_s || c.end != orig_e {
            changed = true;
        }
    }
    if changed {
        sort_comments(comments);
    }
    changed
}

/// Where `quote`, or the start a shortened quote keeps, first stands inside
/// `range` of `doc`.
fn quote_within(doc: &Document, quote: &str, range: Range<Pos>) -> Option<(Pos, Pos)> {
    let (start, end) = normalized_range(doc, range);
    let needles = [quote, quote.strip_suffix('…').unwrap_or(quote)];
    for needle in needles.into_iter().filter(|n| !n.is_empty()) {
        for p in start.para..=end.para {
            let text = &doc.para(p).text;
            let a = if p == start.para { start.off } else { 0 };
            let b = if p == end.para { end.off } else { text.len() };
            if let Some(off) = text.get(a..b).and_then(|t| t.find(needle)) {
                return Some((Pos::new(p, a + off), Pos::new(p, a + off + needle.len())));
            }
        }
    }
    None
}

fn find_quote_near(doc: &Document, quote: &str, hint_para: usize) -> Option<(Pos, Pos)> {
    let needle = quote.strip_suffix('…').unwrap_or(quote);
    if needle.is_empty() {
        return None;
    }
    let n = doc.len();
    if n == 0 {
        return None;
    }
    let center = hint_para.min(n - 1);
    for dist in 0..n {
        let candidates = if dist == 0 {
            [Some(center), None]
        } else {
            [center.checked_sub(dist), (center + dist < n).then_some(center + dist)]
        };
        for para in candidates.into_iter().flatten() {
            let text = &doc.para(para).text;
            if let Some(off) = text.find(needle) {
                let end = off + needle.len();
                return Some((Pos::new(para, off), Pos::new(para, end)));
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
        assert!(serialized.contains("[[comments]]"));
        let parsed = from_toml(&serialized).unwrap();
        assert_eq!(parsed, vec![c0, c1], "parsed comments are sorted in reading order");
    }

    #[test]
    fn anchor_range_uses_selection_or_sentence_at_caret() {
        let doc = read_document("　雨が降ってきた。傘はない。\n\n次の段落。");
        // Non-empty selection kept verbatim.
        let r = Pos::new(0, "　".len())..Pos::new(0, "　雨が".len());
        assert_eq!(anchor_range(&doc, r.clone()), r);

        // Collapsed caret in second sentence anchors to that sentence.
        let caret = Pos::new(0, "　雨が降ってきた。傘".len());
        let anchored = anchor_range(&doc, caret..caret);
        assert_eq!(extract_quote(&doc, anchored), "傘はない。");

        // Collapsed caret in empty paragraph stays a point anchor.
        let blank = Pos::new(1, 0);
        assert_eq!(anchor_range(&doc, blank..blank), blank..blank);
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

        // Deleting the anchored phrase collapses to a point while keeping the last quote.
        let del = Selection::new(comments[0].start, comments[0].end);
        buf.replace(StepKind::Delete, del.range(), &[Paragraph::default()], InsertMode::Typed, del);
        let d = buf.take_delta().unwrap();
        assert!(history.map_through_delta(&mut comments, &d, buf.doc()));
        assert!(comments[0].is_point());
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

        buf.undo();
        let d = buf.take_delta().unwrap();
        assert!(history.map_through_delta(&mut comments, &d, buf.doc()));
        assert_eq!(comments[0].range(), start..end);
        assert_eq!(comments[0].quote, "いう");
    }

    const BEFORE_KINDS: &str = r#"[[comments]]
id = "01JF0000000000000000000001"
start_para = 0
start_off = 0
end_para = 0
end_off = 9
quote = "鷺坂町"
body = "ここで伏線を張る"
created = "2026-12-15T15:00:00Z"

[[comments]]
id = "01JF0000000000000000000002"
start_para = 1
start_off = 0
end_para = 1
end_off = 24
quote = "「まだ間に合う」"
body = "口調を直す"
created = "2026-12-15T15:00:00Z"
resolved = true
"#;

    #[test]
    fn a_file_from_before_kinds_loads_as_revision_notes_and_is_written_back_unchanged() {
        let notes = from_toml(BEFORE_KINDS).unwrap();
        let kinds: Vec<Kind> = notes.iter().map(|c| c.kind.clone()).collect();
        assert_eq!(kinds, [Kind::Revision { resolved: false }, Kind::Revision { resolved: true }]);
        assert_eq!(to_toml(&notes), BEFORE_KINDS);
    }

    fn noted(doc: &Document) -> Vec<Comment> {
        let t = Timestamp::parse("2026-12-15T15:00:00Z").unwrap();
        let at = |p: usize, a: &str, b: &str| Pos::new(p, a.len())..Pos::new(p, a.len() + b.len());
        let a = ItemId::parse("01JFDOCA").unwrap();
        let mut setup = Comment::with_timestamp(doc, at(0, "", "鷺坂町"), Kind::FORESHADOWING, "後で回収".into(), t);
        setup.set_done(true);
        let to_doc = Kind::Link(Target::Document(a.clone()));
        let to_note = Kind::Link(Target::Note { doc: a, note: "01JFNOTE".into() });
        vec![
            setup,
            Comment::with_timestamp(doc, at(1, "", "「まだ"), to_doc, String::new(), t),
            Comment::with_timestamp(doc, at(1, "「まだ", "間に合う」"), to_note, "ここで回収".into(), t),
        ]
    }

    #[test]
    fn every_kind_is_written_and_read_back() {
        let doc = read_document("鷺坂町の石段に立つと、雨上がりの匂いがした。\n「まだ間に合う」");
        let notes = noted(&doc);
        let written = to_toml(&notes);
        assert_eq!(from_toml(&written).unwrap(), notes);
        assert!(written.contains("kind = \"foreshadowing\"") && written.contains("kind = \"link\""));
        assert!(written.contains("target_note = \"01JFNOTE\""));
    }

    #[test]
    fn a_version_from_before_kinds_reads_every_kind() {
        #[derive(Deserialize)]
        #[allow(dead_code, reason = "only that it parses matters")]
        struct Before {
            id: String,
            start_para: usize,
            start_off: usize,
            end_para: usize,
            end_off: usize,
            #[serde(default)]
            quote: String,
            body: String,
            created: Timestamp,
            #[serde(default)]
            resolved: bool,
        }
        #[derive(Deserialize)]
        struct BeforeFile {
            comments: Vec<Before>,
        }
        let doc = read_document("鷺坂町の石段に立つと、雨上がりの匂いがした。\n「まだ間に合う」");
        let read: BeforeFile = toml::from_str(&to_toml(&noted(&doc))).unwrap();
        assert_eq!(read.comments.len(), 3);
        assert!(read.comments[0].resolved, "a paid-off foreshadowing note reads as a resolved revision note");
    }

    #[test]
    fn keys_this_version_does_not_know_survive_a_rewrite() {
        let src = BEFORE_KINDS.replacen("body = \"口調を直す\"", "body = \"口調を直す\"\ncolour = \"red\"\npriority = 2", 1);
        let mut notes = from_toml(&src).unwrap();
        notes[1].body = "語尾を直す".into();
        let written = to_toml(&notes);
        assert!(written.contains("colour = \"red\"") && written.contains("priority = 2"), "{written}");
        assert_eq!(from_toml(&written).unwrap()[1].unknown, notes[1].unknown);
    }

    #[test]
    fn a_link_that_names_no_document_reads_as_a_revision_note() {
        let src = BEFORE_KINDS.replacen("resolved = true", "kind = \"link\"", 1);
        assert_eq!(from_toml(&src).unwrap()[1].kind, Kind::REVISION);
        let src = BEFORE_KINDS.replacen("resolved = true", "kind = \"bookmark\"", 1);
        assert_eq!(from_toml(&src).unwrap()[1].kind, Kind::REVISION, "a kind from a later version");
    }

    #[test]
    fn a_link_has_no_state_to_set() {
        let doc = read_document("あいう");
        let target = Target::Document(ItemId::parse("01JFDOCA").unwrap());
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

    #[test]
    fn a_link_follows_an_edit_of_its_phrase() {
        let mut buf = Buffer::new(read_document("鷺坂町に降りた。"), false, Sequence::new());
        let mut history = CommentHistory::default();
        let target = Kind::Link(Target::Note { doc: ItemId::parse("01JFDOCA").unwrap(), note: "01JFNOTE".into() });
        let phrase = Pos::new(0, 0)..Pos::new(0, "鷺坂町".len());
        let mut notes = vec![Comment::new(buf.doc(), phrase, target.clone(), String::new())];
        let at = Selection::caret(Pos::new(0, 0));
        buf.replace(StepKind::Paste, at.range(), &[Paragraph::new("夜、")], InsertMode::Typed, at);
        assert!(history.map_through_delta(&mut notes, &buf.take_delta().unwrap(), buf.doc()));
        let mid = Selection::caret(Pos::new(0, "夜、鷺坂".len()));
        buf.replace(StepKind::Paste, mid.range(), &[Paragraph::new("の")], InsertMode::Typed, mid);
        assert!(history.map_through_delta(&mut notes, &buf.take_delta().unwrap(), buf.doc()));
        assert_eq!(extract_quote(buf.doc(), notes[0].range()), "鷺坂の町");
        assert_eq!((notes[0].quote.as_str(), &notes[0].kind), ("鷺坂の町", &target));
    }
}
