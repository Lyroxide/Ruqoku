//! The manuscript as text for assistive technology.
//!
//! The editor is one multi-line text field. Its text is the base text of
//! every paragraph shown, in order, with a line break after each but the
//! last. AccessKit learns the text from `TextRun` children: with them the
//! AT-SPI adapter offers the Text interface, the macOS adapter the text
//! range calls and the UIA adapter the Text pattern, so a screen reader can
//! read the text and follow the caret and the selection. A character is a
//! grapheme cluster, as the caret moves, and a word starts where the
//! editor's word motion stops. Ruby readings, emphasis, the titles of the
//! Continuous view and the order of vertical lines are not given yet.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::accesskit::{Node, NodeId, Role, TextDirection, TextPosition, TextSelection};
use gpui_kit::{A11ySubtreeBuilder, App, SharedString};

use ruqoku_core::doc::ParaKey;
use ruqoku_core::project::WritingMode;
use ruqoku_core::text;

use super::rows::RowRef;
use super::{DocPos, EditorView};
use crate::fenwick::Fenwick;

/// The characters in a run. AccessKit's per-run lists hold `u8`s, and a
/// paragraph's last run keeps one more place for its line break.
const RUN: usize = u8::MAX as usize - 1;

/// Above this many bytes of text only the paragraphs around the caret are
/// given, so that a client doesn't copy a whole manuscript at each frame.
const LIMIT: usize = 1 << 20;

/// One paragraph's characters, cut into runs.
pub(super) struct ParaText {
    /// The byte offset where each character starts.
    starts: Vec<usize>,
    /// At least one, so that an empty paragraph has a place for the caret.
    runs: Vec<Run>,
}

struct Run {
    text: String,
    lengths: Vec<u8>,
    words: Vec<u8>,
}

impl ParaText {
    pub(super) fn new(s: &str) -> ParaText {
        let words = text::word_boundaries(s);
        let mut starts = Vec::new();
        let mut lengths = Vec::new();
        for (start, g) in text::graphemes(s) {
            // A cluster longer than a u8 can count, such as a pile of
            // combining marks, is given as several characters.
            let (mut at, end) = (start, start + g.len());
            while at < end {
                let mut stop = end.min(at + usize::from(u8::MAX));
                while !s.is_char_boundary(stop) {
                    stop -= 1;
                }
                starts.push(at);
                lengths.push((stop - at) as u8);
                at = stop;
            }
        }
        // A word starts at each boundary of the editor's word motion that
        // isn't whitespace, so trailing whitespace stays with its word.
        let mut is_word = vec![false; starts.len()];
        let mut w = 0;
        for (i, &at) in starts.iter().enumerate() {
            while w < words.len() && words[w] < at {
                w += 1;
            }
            is_word[i] = w < words.len() && words[w] == at && !s[at..].starts_with(char::is_whitespace);
        }
        let mut runs: Vec<Run> = (0..starts.len().div_ceil(RUN).max(1))
            .map(|k| {
                let chars = k * RUN..((k + 1) * RUN).min(starts.len());
                let bytes = chars.clone().next().map_or(0..0, |first| {
                    starts[first]..starts.get(chars.end).copied().unwrap_or(s.len())
                });
                Run {
                    text: s[bytes].to_string(),
                    lengths: lengths[chars.clone()].to_vec(),
                    words: chars.clone().filter(|&i| is_word[i]).map(|i| (i - chars.start) as u8).collect(),
                }
            })
            .collect();
        runs.shrink_to_fit();
        ParaText { starts, runs }
    }

    fn len(&self) -> usize {
        self.starts.len()
    }

    /// The character at byte `off`, counting one that `off` falls inside as
    /// before it.
    fn index(&self, off: usize) -> usize {
        self.starts.partition_point(|&s| s < off)
    }

    /// The run holding character `c`, and `c`'s index in it. The end of a
    /// paragraph is in its last run, on the line break.
    fn at(&self, c: usize) -> (usize, usize) {
        let run = (c / RUN).min(self.runs.len() - 1);
        (run, c - run * RUN)
    }
}

/// The paragraphs of the exposed window around the caret, kept from frame to frame.
#[derive(Default)]
pub(super) struct Cache {
    /// What the rows' count of changes was.
    changes: u64,
    /// In rows. Empty before there is anything to keep.
    window: Range<usize>,
    paras: Rc<[Rc<ParaText>]>,
    keys: HashMap<ParaKey, Rc<ParaText>>,
}

impl Cache {
    /// The rows are other ones now.
    pub(super) fn forget(&mut self) {
        self.window = 0..0;
    }
}

/// What the editor gives assistive technology in one frame.
pub(super) struct Exposed {
    paras: Rc<[Rc<ParaText>]>,
    ends_text: bool,
    /// The anchor and the focus as (paragraph, character), the paragraph
    /// counted in the exposed window.
    anchor: (usize, usize),
    focus: (usize, usize),
    label: SharedString,
    vertical: bool,
    read_only: bool,
}

impl EditorView {
    pub(super) fn exposed(&mut self, cx: &App) -> Option<Exposed> {
        self.sync(cx);
        if self.rows.len() == self.rows.sources() {
            return None;
        }
        let anchor_pos = self.clamp(self.sel.anchor, cx);
        let focus_pos = self.clamp(self.sel.head, cx);
        let row_of = |p: DocPos| self.rows.para_row(p.src, p.pos.para);
        let (anchor_row, focus_row) = (row_of(anchor_pos), row_of(focus_pos));
        let window = rows_around(self.rows.bytes(), focus_row);
        let changes = self.rows.changes();
        if self.a11y.changes != changes || self.a11y.window != window {
            let mut old = std::mem::take(&mut self.a11y.keys);
            let mut paras = Vec::with_capacity(window.len());
            let mut keys = HashMap::with_capacity(window.len());
            for p in self.rows.paras_among(window.clone()) {
                let key = ParaKey::new(p);
                let text = old.remove(&key).unwrap_or_else(|| Rc::new(ParaText::new(&p.text)));
                keys.insert(key, text.clone());
                paras.push(text);
            }
            self.a11y = Cache { changes, window: window.clone(), paras: paras.into(), keys };
        }
        let c = &self.a11y;
        // The headings before the window, which are rows without a text.
        let skipped = match self.rows.locate(window.start) {
            RowRef::Heading(src) => src,
            RowRef::Para(src, _) => src + 1,
        };
        let local = |src: usize, row: usize, off: usize| {
            if row < window.start {
                (0, 0)
            } else if row >= window.end {
                let last = c.paras.len() - 1;
                (last, c.paras[last].len())
            } else {
                let idx = row - window.start - (src + 1 - skipped);
                (idx, c.paras[idx].index(off))
            }
        };
        let model = self.sources[focus_pos.src].model.read(cx);
        Some(Exposed {
            paras: c.paras.clone(),
            ends_text: window.end == self.rows.len(),
            anchor: local(anchor_pos.src, anchor_row, anchor_pos.pos.off),
            focus: local(focus_pos.src, focus_row, focus_pos.pos.off),
            label: SharedString::from(model.title().to_string()),
            vertical: self.mode == WritingMode::Vertical,
            read_only: !model.buffer().is_editable(),
        })
    }
}

/// The rows whose text to give: all of them, or as many around row `at` as fit
/// in [`LIMIT`] bytes. Half of those are before it, unless there is less text.
fn rows_around(bytes: &Fenwick<i64>, at: usize) -> Range<usize> {
    let (rows, limit) = (bytes.len(), LIMIT as i64);
    let total = bytes.start(rows);
    if total <= limit {
        return 0..rows;
    }
    let (start, end) = (bytes.start(at), bytes.start(at + 1));
    let room = (limit - (end - start)).max(0);
    let after = (total - end).min((room / 2).max(room - start));
    let from = start - start.min(room - after);
    let to = end + after;
    let first = bytes.at(from);
    let first = if bytes.start(first) < from { first + 1 } else { first };
    first..if to == total { rows } else { bytes.at(to) }
}

impl Exposed {
    pub(super) fn push(&self, builder: &mut A11ySubtreeBuilder) {
        let paras = &self.paras;
        let mut first = Vec::with_capacity(paras.len());
        let mut count = 0;
        for p in paras.iter() {
            first.push(count);
            count += p.runs.len();
        }
        let ids: Vec<NodeId> = (0..count).map(|k| builder.synthetic_node_id(("text-run", k))).collect();
        let direction = if self.vertical { TextDirection::TopToBottom } else { TextDirection::LeftToRight };
        let ends_text = self.ends_text;
        for (i, p) in paras.iter().enumerate() {
            let breaks = i + 1 < paras.len() || !ends_text;
            for (j, run) in p.runs.iter().enumerate() {
                let k = first[i] + j;
                let last = j + 1 == p.runs.len();
                let mut node = Node::new(Role::TextRun);
                node.set_text_direction(direction);
                if last && breaks {
                    node.set_value(format!("{}\n", run.text));
                    let mut lengths = run.lengths.clone();
                    lengths.push(1);
                    node.set_character_lengths(lengths);
                } else {
                    node.set_value(run.text.as_str());
                    node.set_character_lengths(run.lengths.as_slice());
                }
                node.set_word_starts(run.words.as_slice());
                // A paragraph is one line however many runs it takes.
                if !last {
                    node.set_next_on_line(ids[k + 1]);
                }
                if j > 0 {
                    node.set_previous_on_line(ids[k - 1]);
                }
                builder.push_child(ids[k], node);
            }
        }
        let position = |(i, c): (usize, usize)| {
            let (run, index) = paras[i].at(c);
            TextPosition { node: ids[first[i] + run], character_index: index }
        };
        let parent = builder.parent_node();
        parent.set_text_selection(TextSelection { anchor: position(self.anchor), focus: position(self.focus) });
        if !self.label.is_empty() {
            parent.set_label(self.label.to_string());
        }
        if self.read_only {
            parent.set_read_only();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(p: &ParaText) -> Vec<&str> {
        p.runs.iter().map(|r| r.text.as_str()).collect()
    }

    #[test]
    fn characters_are_grapheme_clusters() {
        let p = ParaText::new("a👍🏽か\u{3099}");
        assert_eq!(p.runs[0].lengths, [1, 8, 6]);
        assert_eq!(p.index(0), 0);
        assert_eq!(p.index(1), 1);
        assert_eq!(p.index(9), 2);
        assert_eq!(p.index(15), 3);
    }

    #[test]
    fn an_empty_paragraph_has_a_run_for_the_caret() {
        let p = ParaText::new("");
        assert_eq!(texts(&p), [""]);
        assert_eq!(p.at(0), (0, 0));
    }

    #[test]
    fn a_long_paragraph_is_cut_into_runs() {
        let s = "あ".repeat(RUN * 2);
        let p = ParaText::new(&s);
        assert_eq!(p.runs.len(), 2);
        assert_eq!(p.runs[1].text.chars().count(), RUN);
        assert_eq!(p.at(RUN - 1), (0, RUN - 1));
        assert_eq!(p.at(RUN), (1, 0));
        // The end of the paragraph is on the last run's line break.
        assert_eq!(p.at(RUN * 2), (1, RUN));
    }

    #[test]
    fn words_start_where_the_word_motion_stops() {
        let s = "\u{3000}吾輩は猫である。 名前";
        let p = ParaText::new(s);
        let starts: Vec<usize> = p.runs[0].words.iter().map(|&w| usize::from(w)).collect();
        let bounds = text::word_boundaries(s);
        for &w in &starts {
            assert!(bounds.contains(&p.starts[w]), "{w} is not a word boundary");
            assert!(!s[p.starts[w]..].starts_with(char::is_whitespace));
        }
        // The indent is its own word, and the space after 。 stays with it.
        assert_eq!(starts.first(), Some(&1));
        assert!(starts.contains(&p.index(s.find('名').unwrap())));
        assert!(!starts.contains(&p.index(s.find(' ').unwrap())));
    }

    #[test]
    fn an_overlong_cluster_is_cut_at_char_boundaries() {
        let s = format!("e{}", "\u{301}".repeat(200));
        let p = ParaText::new(&s);
        assert_eq!(p.runs[0].lengths.iter().map(|&l| usize::from(l)).sum::<usize>(), s.len());
        assert!(p.runs[0].lengths.len() > 1);
    }

    #[test]
    fn a_large_text_gives_the_paragraphs_around_the_caret() {
        let byte_len = "あ".repeat(1000).len();
        let lens = Fenwick::new(vec![byte_len as i64 + 1; 1000]);
        let bytes = |w: &Range<usize>| lens.start(w.end) - lens.start(w.start);
        for at in [0, 3, 500, 990, 999] {
            let w = rows_around(&lens, at);
            assert!(w.contains(&at));
            assert!(bytes(&w) <= LIMIT as i64, "{w:?}");
            assert!(w.len() >= 340, "{w:?}");
        }
        assert_eq!(rows_around(&lens, 0).start, 0);
        assert_eq!(rows_around(&lens, 999).end, 1000);
        assert_eq!(rows_around(&Fenwick::new(vec![byte_len as i64 + 1; 10]), 3), 0..10);
    }

    #[test]
    fn a_paragraph_too_long_to_give_with_others_is_given_alone() {
        let lens = Fenwick::new(vec![0, 10, 10, 2 * LIMIT as i64, 10, 0, 10]);
        assert_eq!(rows_around(&lens, 3), 3..4);
        let w = rows_around(&lens, 1);
        assert!(w.contains(&1) && w.contains(&2) && !w.contains(&3), "{w:?}");
        let w = rows_around(&lens, 6);
        assert!(w.contains(&4) && w.end == 7 && !w.contains(&3), "{w:?}");
    }
}
