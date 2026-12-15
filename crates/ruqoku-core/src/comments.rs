//! Revision notes anchored to phrases or lines in a document.
//!
//! Comments live in `comments.toml` beside `text.txt`, keeping the prose
//! completely clean while tracking edits through [`Delta`] and supporting
//! self-proofreading export.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::buffer::Delta;
use crate::doc::{Document, Pos};
use crate::edit::{Change, Replacement};
use crate::text;
use crate::timestamp::Timestamp;

/// Maximum number of characters kept in a comment's quoted snippet.
const MAX_QUOTE_CHARS: usize = 80;

/// A timestamped revision note (TODO) anchored to a phrase or point in a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    pub id: String,
    pub start: Pos,
    pub end: Pos,
    /// Snapshot of the anchored phrase, shown in the comment list and used to
    /// re-anchor after an external reload or when the phrase is deleted.
    pub quote: String,
    pub body: String,
    pub created: Timestamp,
    pub resolved: bool,
}

impl Comment {
    pub fn new(doc: &Document, range: Range<Pos>, body: String) -> Self {
        Self::with_timestamp(doc, range, body, Timestamp::now())
    }

    pub fn with_timestamp(doc: &Document, range: Range<Pos>, body: String, created: Timestamp) -> Self {
        let (start, end) = normalized_range(doc, range);
        let quote = extract_quote(doc, start..end);
        Comment {
            id: ulid::Ulid::new().to_string(),
            start,
            end,
            quote,
            body,
            created,
            resolved: false,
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
    body: String,
    created: Timestamp,
    #[serde(default, skip_serializing_if = "is_false")]
    resolved: bool,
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
    let file = File {
        comments: comments
            .iter()
            .map(|c| StoredComment {
                id: c.id.clone(),
                start_para: c.start.para,
                start_off: c.start.off,
                end_para: c.end.para,
                end_off: c.end.off,
                quote: c.quote.clone(),
                body: c.body.clone(),
                created: c.created,
                resolved: c.resolved,
            })
            .collect(),
    };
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
            Comment {
                id: if s.id.is_empty() { ulid::Ulid::new().to_string() } else { s.id },
                start,
                end,
                quote: s.quote,
                body: s.body,
                created: s.created,
                resolved: s.resolved,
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
    let raw = if start < end {
        let mut out = String::new();
        for p in start.para..=end.para {
            if p > start.para {
                out.push(' ');
            }
            let text = &doc.para(p).text;
            let a = if p == start.para { start.off.min(text.len()) } else { 0 };
            let b = if p == end.para { end.off.min(text.len()) } else { text.len() };
            if a < b {
                out.push_str(&text[a..b]);
            }
        }
        out
    } else {
        doc.para(start.para).text.clone()
    };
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

/// Updates anchored positions and quotes across an edit [`Delta`].
/// Returns `true` if any comment changed.
pub fn map_through_delta(comments: &mut [Comment], delta: &Delta, doc: &Document) -> bool {
    if comments.is_empty() {
        return false;
    }
    let reps: Vec<Replacement> = delta.changes().map(Change::replacement).collect();
    if reps.is_empty() {
        return false;
    }
    let mut changed = false;
    for c in comments.iter_mut() {
        let (orig_s, orig_e) = (c.start, c.end);
        let (mut s, mut e) = (c.start, c.end);
        // From a collapsed note to the end of text inserted at it, or within
        // its phrase's length after it, as that stands after the edit:
        // undoing the deletion of the phrase brings it back there. The
        // narrowed replacement may put the insertion a little after the note.
        let mut inserted: Option<(Pos, Pos)> = None;
        for rep in &reps {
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
            (s, e) = map_range(s, e, rep);
        }
        s = doc.clamp(s);
        e = doc.clamp(e);
        if s > e {
            e = s;
        }
        if s == e
            && let Some((a, b)) = inserted
            && let Some((qs, qe)) = quote_within(doc, &c.quote, a..b)
        {
            (s, e) = (qs, qe);
        }
        if s != orig_s || e != orig_e {
            c.start = s;
            c.end = e;
            changed = true;
        }
        // Keep the live quote synced while the anchor still spans text; if the
        // anchored text was deleted, retain the last quote so the writer knows
        // what the revision note referred to.
        if c.start < c.end {
            let fresh = extract_quote(doc, c.start..c.end);
            if !fresh.is_empty() && fresh != c.quote {
                c.quote = fresh;
                changed = true;
            }
        }
    }
    if changed {
        sort_comments(comments);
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

        let doc = read_document("潮待駅のホームに立つと、潮の匂いがした。\n「まだ間に合う」");
        let t = Timestamp::parse("2026-12-15T15:00:00Z").unwrap();
        let mut c1 = Comment::with_timestamp(
            &doc,
            Pos::new(1, 0)..Pos::new(1, "「まだ間に合う」".len()),
            "口調を直す".into(),
            t,
        );
        c1.resolved = true;
        let c0 = Comment::with_timestamp(
            &doc,
            Pos::new(0, 0)..Pos::new(0, "潮待駅".len()),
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
        let start = Pos::new(0, "あ".len());
        let end = Pos::new(0, "あいう".len());
        let mut comments = vec![Comment::new(buf.doc(), start..end, "見直す".into())];
        assert_eq!(comments[0].quote, "いう");

        // Typing right before the anchored phrase shifts it forward without expanding it.
        let at = Selection::caret(start);
        buf.replace(StepKind::Paste, at.range(), &[Paragraph::new("X")], InsertMode::Typed, at);
        let d = buf.take_delta().unwrap();
        assert!(map_through_delta(&mut comments, &d, buf.doc()));
        assert_eq!(extract_quote(buf.doc(), comments[0].range()), "いう");

        // Typing right after the anchored phrase does not expand it.
        let after = Selection::caret(comments[0].end);
        buf.replace(StepKind::Paste, after.range(), &[Paragraph::new("Y")], InsertMode::Typed, after);
        let d = buf.take_delta().unwrap();
        map_through_delta(&mut comments, &d, buf.doc());
        assert_eq!(extract_quote(buf.doc(), comments[0].range()), "いう");

        // Typing inside the anchored phrase expands it and updates the quote.
        let mid = Pos::new(0, comments[0].start.off + "い".len());
        let mid_sel = Selection::caret(mid);
        buf.replace(StepKind::Paste, mid_sel.range(), &[Paragraph::new("Z")], InsertMode::Typed, mid_sel);
        let d = buf.take_delta().unwrap();
        assert!(map_through_delta(&mut comments, &d, buf.doc()));
        assert_eq!(comments[0].quote, "いZう");

        // Undo reverts the anchor and quote cleanly.
        buf.undo();
        let d = buf.take_delta().unwrap();
        assert!(map_through_delta(&mut comments, &d, buf.doc()));
        assert_eq!(comments[0].quote, "いう");

        // Deleting the anchored phrase collapses to a point while keeping the last quote.
        let del = Selection::new(comments[0].start, comments[0].end);
        buf.replace(StepKind::Delete, del.range(), &[Paragraph::default()], InsertMode::Typed, del);
        let d = buf.take_delta().unwrap();
        assert!(map_through_delta(&mut comments, &d, buf.doc()));
        assert!(comments[0].is_point());
        assert_eq!(comments[0].quote, "いう");
    }

    #[test]
    fn reanchor_finds_moved_phrase_after_reload() {
        let doc1 = read_document("一行目。\n潮待駅の改札を抜けた。");
        let off = "潮待駅の".len();
        let mut comments = vec![Comment::new(
            &doc1,
            Pos::new(1, off)..Pos::new(1, off + "改札".len()),
            "描写を足す".into(),
        )];
        let doc2 = read_document("新しい序文。\n一行目。\n潮待駅の改札を抜けた。");
        assert!(reanchor_comments(&mut comments, &doc2));
        assert_eq!(comments[0].start, Pos::new(2, off));
        assert_eq!(comments[0].end, Pos::new(2, off + "改札".len()));
    }

    #[test]
    fn undoing_the_deletion_of_a_noted_phrase_brings_the_note_back() {
        let mut buf = Buffer::new(read_document("あいうえお"), false, Sequence::new());
        let (start, end) = (Pos::new(0, "あ".len()), Pos::new(0, "あいう".len()));
        let mut comments = vec![Comment::new(buf.doc(), start..end, "見直す".into())];
        let del = Selection::new(start, end);
        buf.replace(StepKind::Delete, del.range(), &[Paragraph::default()], InsertMode::Typed, del);
        let d = buf.take_delta().unwrap();
        map_through_delta(&mut comments, &d, buf.doc());
        assert_eq!(comments[0].range(), start..start);

        buf.undo();
        let d = buf.take_delta().unwrap();
        assert!(map_through_delta(&mut comments, &d, buf.doc()));
        assert_eq!(comments[0].range(), start..end);
        assert_eq!(comments[0].quote, "いう");
    }
}
