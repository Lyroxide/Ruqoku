//! The manuscript as text for assistive technology (AC-5).
//!
//! The editor is one multi-line text field. Its text is the base text of
//! every paragraph shown, in order, with a line break after each but the
//! last. AccessKit learns the text from `TextRun` children: with them the
//! AT-SPI adapter offers the Text interface, the macOS adapter the text
//! range calls and the UIA adapter the Text pattern, so a screen reader can
//! read the text and follow the caret and the selection. A character is a
//! grapheme cluster, as the caret moves, and a word starts where the
//! editor's word motion stops. Ruby readings, emphasis, the titles of the
//! Continuous view and the order of vertical lines are not given: AC-5
//! leaves them for later.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::accesskit::{Node, NodeId, Role, TextDirection, TextPosition, TextSelection};
use gpui_kit::{A11ySubtreeBuilder, App, EntityId, SharedString};

use ruqoku_core::doc::ParaKey;
use ruqoku_core::project::WritingMode;
use ruqoku_core::text;

use super::{DocPos, EditorView};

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
    bytes: usize,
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
        ParaText { starts, runs, bytes: s.len() }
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

/// The paragraphs of every document shown, kept from frame to frame.
#[derive(Default)]
pub(super) struct Cache {
    seen: Vec<(EntityId, u64)>,
    paras: Rc<[Rc<ParaText>]>,
    /// The index in `paras` of each document's first paragraph.
    first: Vec<usize>,
    keys: HashMap<ParaKey, Rc<ParaText>>,
}

/// What the editor gives assistive technology in one frame.
pub(super) struct Exposed {
    paras: Rc<[Rc<ParaText>]>,
    window: Range<usize>,
    /// The anchor and the focus as (paragraph, character), the paragraph
    /// counted in `window`.
    anchor: (usize, usize),
    focus: (usize, usize),
    label: SharedString,
    vertical: bool,
    read_only: bool,
}

impl EditorView {
    pub(super) fn exposed(&mut self, cx: &App) -> Option<Exposed> {
        let seen: Vec<(EntityId, u64)> =
            self.sources.iter().map(|s| (s.model.entity_id(), s.model.read(cx).buffer().version())).collect();
        if self.a11y.seen != seen {
            let mut old = std::mem::take(&mut self.a11y.keys);
            let (mut paras, mut first, mut keys) = (Vec::new(), Vec::new(), HashMap::new());
            for s in &self.sources {
                first.push(paras.len());
                for p in s.model.read(cx).doc().paragraphs() {
                    let key = ParaKey::new(p);
                    let text = old.remove(&key).unwrap_or_else(|| Rc::new(ParaText::new(&p.text)));
                    keys.insert(key, text.clone());
                    paras.push(text);
                }
            }
            self.a11y = Cache { seen, paras: paras.into(), first, keys };
        }
        let c = &self.a11y;
        if c.paras.is_empty() {
            return None;
        }
        let flat = |p: DocPos| {
            let p = self.clamp(p, cx);
            let i = c.first[p.src] + p.pos.para;
            (i, c.paras[i].index(p.pos.off))
        };
        let (anchor, focus) = (flat(self.sel.anchor), flat(self.sel.head));
        let window = window(&c.paras, focus.0);
        let local = |(i, ch): (usize, usize)| {
            if i < window.start {
                (0, 0)
            } else if i >= window.end {
                (window.len() - 1, c.paras[window.end - 1].len())
            } else {
                (i - window.start, ch)
            }
        };
        let src = self.clamp(self.sel.head, cx).src;
        let model = self.sources[src].model.read(cx);
        Some(Exposed {
            paras: c.paras.clone(),
            anchor: local(anchor),
            focus: local(focus),
            window,
            label: SharedString::from(model.title().to_string()),
            vertical: self.mode == WritingMode::Vertical,
            read_only: model.buffer().is_read_only(),
        })
    }
}

/// The paragraphs to give: all of them, or as many around paragraph `at` as
/// fit in [`LIMIT`] bytes.
fn window(paras: &[Rc<ParaText>], at: usize) -> Range<usize> {
    let mut bytes: usize = paras.iter().map(|p| p.bytes + 1).sum();
    if bytes <= LIMIT {
        return 0..paras.len();
    }
    let (mut lo, mut hi) = (at, at + 1);
    bytes = paras[at].bytes + 1;
    loop {
        let mut grew = false;
        if hi < paras.len() && bytes + paras[hi].bytes < LIMIT {
            bytes += paras[hi].bytes + 1;
            hi += 1;
            grew = true;
        }
        if lo > 0 && bytes + paras[lo - 1].bytes < LIMIT {
            bytes += paras[lo - 1].bytes + 1;
            lo -= 1;
            grew = true;
        }
        if !grew {
            return lo..hi;
        }
    }
}

impl Exposed {
    pub(super) fn push(&self, builder: &mut A11ySubtreeBuilder) {
        let paras = &self.paras[self.window.clone()];
        let mut first = Vec::with_capacity(paras.len());
        let mut count = 0;
        for p in paras {
            first.push(count);
            count += p.runs.len();
        }
        let ids: Vec<NodeId> = (0..count).map(|k| builder.synthetic_node_id(("text-run", k))).collect();
        let direction = if self.vertical { TextDirection::TopToBottom } else { TextDirection::LeftToRight };
        let ends_text = self.window.end == self.paras.len();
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
        let para = Rc::new(ParaText::new(&"あ".repeat(1000)));
        let paras: Vec<Rc<ParaText>> = (0..1000).map(|_| para.clone()).collect();
        let w = window(&paras, 500);
        assert!(w.contains(&500));
        let bytes: usize = paras[w.clone()].iter().map(|p| p.bytes + 1).sum();
        assert!(bytes <= LIMIT, "{bytes}");
        assert!(w.len() >= 340, "{w:?}");
        assert_eq!(window(&paras, 0).start, 0);
        assert_eq!(window(&paras, 999).end, 1000);
        assert_eq!(window(&paras[..10], 3), 0..10);
    }
}
