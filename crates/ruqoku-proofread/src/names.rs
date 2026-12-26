use aho_corasick::{AhoCorasick, AhoCorasickBuilder, MatchKind};
use std::ops::Range;
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

use crate::text::kana;

pub(crate) struct Names {
    matcher: AhoCorasick,
}

struct WidthFolded {
    text: String,
    original_offsets: Vec<usize>,
}

impl WidthFolded {
    fn new(source: &str) -> Option<Self> {
        let width = |c: char| matches!(c, '\u{3000}' | '\u{ff01}'..='\u{ff9f}');
        if !source.contains(width) {
            return None;
        }
        let mut text = String::with_capacity(source.len());
        let mut original_offsets = Vec::with_capacity(source.len() + 1);
        for (i, cluster) in source.grapheme_indices(true) {
            if cluster.starts_with(width) {
                text.extend(cluster.nfkc());
            } else {
                text.push_str(cluster);
            }
            original_offsets.resize(text.len(), i);
        }
        original_offsets.push(source.len());
        Some(Self { text, original_offsets })
    }

    fn original_boundary(&self, byte: usize) -> Option<usize> {
        let offset = self.original_offsets[byte];
        (byte == 0 || self.original_offsets[byte - 1] != offset).then_some(offset)
    }
}

fn selector(c: char) -> bool {
    matches!(c,'\u{180b}'..='\u{180d}'|'\u{180f}'|'\u{fe00}'..='\u{fe0f}'|'\u{e0100}'..='\u{e01ef}')
}

impl Names {
    pub fn new(book: &[String], extra: &[String]) -> Result<Option<Self>, String> {
        let words: Vec<_> = book
            .iter()
            .chain(extra)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| WidthFolded::new(s).map_or_else(|| s.to_string(), |f| f.text))
            .collect();
        if words.is_empty() {
            return Ok(None);
        }
        let matcher =
            AhoCorasickBuilder::new().match_kind(MatchKind::LeftmostLongest).build(words).map_err(|e| e.to_string())?;
        Ok(Some(Self { matcher }))
    }

    pub fn protect(&self, text: &str, cuts: &[bool], graphemes: &[bool]) -> Vec<Range<usize>> {
        let folded = WidthFolded::new(text);
        let haystack = folded.as_ref().map_or(text, |f| &f.text);
        let original_boundary = |byte| folded.as_ref().map_or(Some(byte), |f| f.original_boundary(byte));
        let mut ranges = Vec::new();
        for m in self.matcher.find_iter(haystack) {
            let tail = &haystack[m.end()..];
            let limit = haystack.len() - tail.trim_start_matches(selector).len();
            let (Some(start), Some(end)) = (original_boundary(m.start()), original_boundary(limit)) else {
                continue;
            };
            if !graphemes[start] || !graphemes[end] || start >= end {
                continue;
            }
            if !cuts[start] || !cuts[end] {
                let name = &haystack[m.range()];
                if name.graphemes(true).nth(1).is_none() {
                    continue;
                }
                // The model may join はるくん, but はる must not split はるか.
                if name.chars().all(kana) {
                    let honorific = ["さん", "ちゃん", "くん", "さま"]
                        .iter()
                        .any(|s| text[end..].starts_with(s) && cuts[end + s.len()]);
                    if !cuts[start] || !honorific {
                        continue;
                    }
                }
            }
            ranges.push(start..end);
        }
        ranges
    }
}
