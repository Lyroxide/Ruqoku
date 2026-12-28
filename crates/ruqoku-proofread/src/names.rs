use aho_corasick::{AhoCorasick, AhoCorasickBuilder, MatchKind};
use ruqoku_core::names::{NameText, fold_spelling};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

use crate::text::kana;

pub(crate) struct Names {
    matcher: AhoCorasick,
}

impl Names {
    pub fn new(book: &[String], extra: &[String]) -> Result<Option<Self>, String> {
        let words: Vec<_> =
            book.iter().chain(extra).map(|s| s.trim()).filter(|s| !s.is_empty()).map(fold_spelling).collect();
        if words.is_empty() {
            return Ok(None);
        }
        let matcher =
            AhoCorasickBuilder::new().match_kind(MatchKind::LeftmostLongest).build(words).map_err(|e| e.to_string())?;
        Ok(Some(Self { matcher }))
    }

    pub fn protect(&self, text: &str, cuts: &[bool]) -> Vec<Range<usize>> {
        let source = NameText::new(text);
        let haystack = source.folded();
        let mut ranges = Vec::new();
        for m in self.matcher.find_iter(haystack) {
            let Some(Range { start, end }) = source.original(m.range()) else { continue };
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
