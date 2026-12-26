use aho_corasick::{AhoCorasick, AhoCorasickBuilder, MatchKind};
use std::ops::Range;
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

use crate::text::kana;

pub(crate) struct Names {
    matcher: AhoCorasick,
}

// Fold width, not case or unrelated compatibility characters. Preserve a map
// to the original byte ranges even for two-codepoint kana such as ｶﾞ.
fn folded(text: &str) -> Option<(String, Vec<usize>)> {
    let width = |c: char| matches!(c, '\u{3000}' | '\u{ff01}'..='\u{ff9f}');
    if !text.contains(width) {
        return None;
    }
    let mut normalized = String::with_capacity(text.len());
    let mut map = Vec::with_capacity(text.len() + 1);
    for (i, cluster) in text.grapheme_indices(true) {
        if cluster.starts_with(width) {
            normalized.extend(cluster.nfkc());
        } else {
            normalized.push_str(cluster);
        }
        map.resize(normalized.len(), i);
    }
    map.push(text.len());
    Some((normalized, map))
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
            .map(|s| folded(s).map_or_else(|| s.to_string(), |f| f.0))
            .collect();
        if words.is_empty() {
            return Ok(None);
        }
        let matcher =
            AhoCorasickBuilder::new().match_kind(MatchKind::LeftmostLongest).build(words).map_err(|e| e.to_string())?;
        Ok(Some(Self { matcher }))
    }

    pub fn protect(&self, text: &str, cuts: &[bool], graphemes: &[bool]) -> Vec<Range<usize>> {
        let normal = folded(text);
        let haystack = normal.as_ref().map_or(text, |f| f.0.as_str());
        let original = |byte| normal.as_ref().map_or(byte, |(_, map)| map[byte]);
        let mut ranges = Vec::new();
        for m in self.matcher.find_iter(haystack) {
            let tail = &haystack[m.end()..];
            let limit = haystack.len() - tail.trim_start_matches(selector).len();
            // Interior bytes of a folded grapheme map to the same offset.
            let border = |i| i == 0 || original(i - 1) != original(i);
            if !border(m.start()) || !border(limit) {
                continue;
            }
            let (start, end) = (original(m.start()), original(limit));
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
