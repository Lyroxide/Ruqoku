//! The project's name index: every name that its name pages stand for, and
//! where those names occur in a paragraph.
//!
//! A page's title is a name, and so is each of its aliases. Matching runs on
//! a paragraph's base text, so a name matches even where part of it carries
//! ruby, and readings are never matched. Full-width and half-width forms
//! match each other. A name of one character counts only where the word
//! segmenter finds it standing as a word, so that 空 is found in 空は but
//! not in 空気; a longer name counts wherever it occurs, so that 太郎 is
//! found in 太郎さん. Where names start at one place the longest wins, 蒼井空
//! over 蒼井. A match never starts or ends inside a character: it takes in
//! the variation selectors after it, and a name whose last character a
//! dakuten or another mark joins is not found there.

use std::borrow::Cow;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use regex::RegexBuilder;

use crate::project::{ItemId, Project};
use crate::search::Shadow;
use crate::text;

/// Where a name written with ruby is given it: the project's rule, which
/// inserting a name and applying ruby to names both follow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RubyRule {
    /// Where a document first names it, unless an earlier place there
    /// already carries the ruby.
    #[default]
    First,
    /// Wherever it is written.
    Every,
}

/// One name a page stands for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Name {
    pub text: String,
    pub reading: Option<String>,
    /// The reading is written over the name as ruby in the prose.
    pub ruby: bool,
    pub page: ItemId,
    pub is_title: bool,
}

impl Name {
    /// The ruby the name is written with: its reading over the whole
    /// name, when the writer asked for it and gave one.
    pub fn canonical_ruby(&self) -> Option<&str> {
        self.reading.as_deref().filter(|_| self.ruby)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameMatch {
    /// The bytes of the text searched that the name covers.
    pub range: Range<usize>,
    /// The names written so, one for each page that claims it.
    pub names: Arc<[Name]>,
}

#[derive(Debug)]
struct Spelling {
    whole_word_only: bool,
    names: Arc<[Name]>,
}

#[derive(Debug, Default)]
pub struct NameIndex {
    names: Vec<Name>,
    readings: Vec<(String, usize)>,
    spellings: HashMap<String, Spelling>,
    longest_first: Option<regex::Regex>,
    fold_need: FoldNeed,
    stamp: u64,
}

#[derive(Clone, Copy, Debug, Default)]
struct AsciiSet(u128);

impl AsciiSet {
    #[inline]
    fn insert(&mut self, code: u32) {
        self.0 |= 1u128 << code;
    }

    #[inline]
    fn contains(self, code: u32) -> bool {
        (self.0 & (1u128 << code)) != 0
    }

    #[inline]
    fn is_empty(self) -> bool {
        self.0 == 0
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct FoldNeed {
    full_width: AsciiSet,
    kana_or_punctuation: bool,
    ideographic_space: bool,
}

impl FoldNeed {
    fn from_spellings<'a>(spellings: impl IntoIterator<Item = &'a str>) -> Self {
        let mut need = Self::default();
        for s in spellings {
            for c in s.chars() {
                match c {
                    '!'..='~' => need.full_width.insert(c as u32),
                    ' ' => need.ideographic_space = true,
                    '⦅'
                    | '⦆'
                    | '。'
                    | '「'
                    | '」'
                    | '、'
                    | '・'
                    | 'ー'
                    | '\u{3099}'
                    | '\u{309A}'
                    | '\u{3041}'..='\u{30FE}' => {
                        need.kana_or_punctuation = true;
                    }
                    _ => {}
                }
            }
        }
        need
    }

    #[inline]
    fn needs_fold(&self, text: &str) -> bool {
        if !self.full_width.is_empty() || self.kana_or_punctuation {
            let bytes = text.as_bytes();
            let mut i = 0;
            while let Some(rel) = bytes[i..].iter().position(|&b| b == 0xEF) {
                let at = i + rel;
                let Some(c) = text[at..].chars().next() else { break };
                match c {
                    '\u{FF01}'..='\u{FF5E}' if self.full_width.contains(c as u32 - 0xFF01 + 0x21) => return true,
                    '\u{FF5F}'..='\u{FF9F}' if self.kana_or_punctuation => return true,
                    _ => {}
                }
                i = at + c.len_utf8();
            }
        }
        (self.ideographic_space && text.contains('\u{3000}'))
            || (self.kana_or_punctuation && crate::search::has_combining_mark(text))
    }
}

/// A name's match key. Case and the distinction between hiragana and
/// katakana matter; character width does not.
pub fn fold_spelling(s: &str) -> String {
    Shadow::fold_text_only(s, true, false)
}

/// Characters that are UAX #29 hard word-clause breaks (Word_Break=Other,
/// WSegSpace, LF or CR) and reset ICU4X's CJK word segmenter.
#[inline]
fn is_clause_break(c: char) -> bool {
    matches!(
        c,
        '。' | '、'
            | '「'
            | '」'
            | '『'
            | '』'
            | '（'
            | '）'
            | '【'
            | '】'
            | '〈'
            | '〉'
            | '《'
            | '》'
            | '！'
            | '？'
            | '\u{3000}'
            | ' '
            | '\t'
            | '\n'
            | '\r'
    )
}

#[inline]
fn is_wseg_space(c: char) -> bool {
    matches!(c, ' ' | '\u{3000}')
}

fn clause_bounds(text: &str, range: &Range<usize>) -> Range<usize> {
    let mut start = 0;
    for (i, c) in text[..range.start].char_indices().rev() {
        if is_clause_break(c) {
            let after = i + c.len_utf8();
            if text[after..]
                .chars()
                .next()
                .is_some_and(|n| text::is_simple_grapheme(n) && !(is_wseg_space(c) && is_wseg_space(n)))
            {
                start = after;
                break;
            }
        }
    }
    let mut end = text.len();
    for (rel, c) in text[range.end..].char_indices() {
        if is_clause_break(c) {
            let prev = text[..range.end + rel].chars().next_back();
            let crlf = c == '\n' && prev == Some('\r');
            let space_run = is_wseg_space(c) && prev.is_some_and(is_wseg_space);
            if !crlf && !space_run {
                end = range.end + rel;
                break;
            }
        }
    }
    start..end
}

fn is_variation_selector(c: char) -> bool {
    matches!(c, '\u{180B}'..='\u{180D}' | '\u{180F}' | '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}')
}

/// A paragraph prepared for matching names without losing their locations.
pub struct NameText<'a> {
    source: &'a str,
    shadow: Shadow<'a>,
}

impl<'a> NameText<'a> {
    pub fn new(source: &'a str) -> Self {
        Self::for_matching(source, true)
    }

    fn for_matching(source: &'a str, width: bool) -> Self {
        Self { source, shadow: Shadow::new(source, width, false) }
    }

    pub fn folded(&self) -> &str {
        &self.shadow.text
    }

    /// Map a match back to the manuscript, taking trailing variation
    /// selectors with it but never part of a grapheme.
    pub fn original(&self, matched: Range<usize>) -> Option<Range<usize>> {
        if matched.is_empty() || self.folded().get(matched.clone()).is_none() {
            return None;
        }
        let text = self.source;
        let range = self.shadow.original(matched);
        if !text::is_boundary(text, range.start) {
            return None;
        }
        if text::is_boundary(text, range.end) {
            return Some(range);
        }
        let rest = &text[range.end..];
        let end = range.end + rest.len() - rest.trim_start_matches(is_variation_selector).len();
        (end > range.end && text::is_boundary(text, end)).then_some(range.start..end)
    }
}

#[derive(Default)]
struct ClauseWords {
    range: Range<usize>,
    boundaries: Vec<usize>,
}

impl ClauseWords {
    fn is_word(&mut self, text: &str, range: &Range<usize>) -> bool {
        let clause = clause_bounds(text, range);
        if clause == *range && text[range.clone()].chars().all(text::is_simple_grapheme) {
            return true;
        }
        if self.range != clause {
            text::word_boundaries_into(&text[clause.clone()], &mut self.boundaries);
            self.range = clause.clone();
        }
        let rel_start = range.start - clause.start;
        let rel_end = range.end - clause.start;
        self.boundaries.binary_search(&rel_start).is_ok() && self.boundaries.binary_search(&rel_end).is_ok()
    }
}

#[derive(Hash)]
struct NameEntry<'a> {
    text: &'a str,
    reading: Option<&'a str>,
    ruby: bool,
    page: &'a ItemId,
    is_title: bool,
}

fn visit_names(p: &Project, mut emit: impl FnMut(&NameEntry<'_>)) {
    let manifest = p.manifest();
    let roots = p.roots_without_trash();
    let mut stack: Vec<(&ItemId, bool)> = Vec::new();
    let mut seen: Vec<Cow<'_, str>> = Vec::new();
    for root in &roots {
        if *root == manifest.manuscript {
            continue;
        }
        stack.push((root, false));
        while let Some((id, recognised)) = stack.pop() {
            let Some(it) = p.item(id) else { continue };
            if recognised && it.kind == crate::project::ItemKind::Text && !it.names.off {
                let title = it.title.trim();
                let title_entry = NameEntry {
                    text: title,
                    reading: it.names.reading.as_deref(),
                    ruby: it.names.ruby,
                    page: &it.id,
                    is_title: true,
                };
                let aliases = it.names.aliases.iter().map(|a| NameEntry {
                    text: &a.text,
                    reading: a.reading.as_deref(),
                    ruby: a.ruby,
                    page: &it.id,
                    is_title: false,
                });
                seen.clear();
                for mut entry in std::iter::once(title_entry).chain(aliases) {
                    if entry.text.is_empty() || entry.text.contains(['\r', '\n']) {
                        continue;
                    }
                    entry.reading = entry.reading.filter(|s| !s.contains(['\r', '\n']));
                    let folded = Shadow::new(entry.text, true, false).text;
                    if !seen.contains(&folded) {
                        seen.push(folded);
                        emit(&entry);
                    }
                }
            }
            let child_recognised = recognised
                || (it.recognise_names
                    && matches!(it.kind, crate::project::ItemKind::Root | crate::project::ItemKind::Folder));
            for child in p.children(id).iter().rev() {
                stack.push((child, child_recognised));
            }
        }
    }
}

fn stamp_of_project(p: &Project, mut collect: impl FnMut(&NameEntry<'_>)) -> u64 {
    let mut h = DefaultHasher::new();
    let mut count = 0usize;
    visit_names(p, |entry| {
        entry.hash(&mut h);
        count += 1;
        collect(entry);
    });
    count.hash(&mut h);
    h.finish()
}

fn longest_first(mut spellings: Vec<&String>) -> Option<regex::Regex> {
    if spellings.is_empty() {
        return None;
    }
    spellings.sort_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));
    let pattern = spellings.iter().map(|s| regex::escape(s)).collect::<Vec<_>>().join("|");
    RegexBuilder::new(&pattern)
        .size_limit(1 << 26)
        .build()
        .inspect_err(|e| tracing::warn!(error = %e, "the names could not be indexed"))
        .ok()
}

impl NameIndex {
    /// The names of every name page of `p`, in tree order, each page's
    /// title first. A page that spells one name twice, even only in
    /// another width, has it once.
    pub fn build(p: &Project) -> NameIndex {
        let mut names = Vec::new();
        let stamp = stamp_of_project(p, |entry| {
            names.push(Name {
                text: entry.text.to_string(),
                reading: entry.reading.map(str::to_string),
                ruby: entry.ruby,
                page: entry.page.clone(),
                is_title: entry.is_title,
            });
        });
        NameIndex::from_names(names, stamp)
    }

    /// Rebuilds the index only when `p`'s name pages produce a different
    /// stamp from `self`.
    pub fn rebuild_if_changed(&self, p: &Project) -> Option<NameIndex> {
        (stamp_of_project(p, |_| {}) != self.stamp).then(|| NameIndex::build(p))
    }

    fn from_names(names: Vec<Name>, stamp: u64) -> NameIndex {
        let mut by_spelling: HashMap<String, Vec<Name>> = HashMap::new();
        for n in &names {
            by_spelling.entry(fold_spelling(&n.text)).or_default().push(n.clone());
        }
        let fold_need = FoldNeed::from_spellings(by_spelling.keys().map(String::as_str));
        let longest_first = longest_first(by_spelling.keys().collect());
        let spellings = by_spelling
            .into_iter()
            .map(|(s, names)| {
                let whole_word_only = text::grapheme_count(&s) == 1;
                (s, Spelling { whole_word_only, names: names.into() })
            })
            .collect();
        let mut readings: Vec<(String, usize)> = names
            .iter()
            .enumerate()
            .map(|(i, n)| (Shadow::fold_text_only(n.reading.as_deref().unwrap_or(&n.text), true, true), i))
            .collect();
        readings.sort();
        NameIndex { names, readings, spellings, longest_first, fold_need, stamp }
    }

    /// Every name, in tree order of their pages, each page's title first.
    pub fn names(&self) -> &[Name] {
        &self.names
    }

    /// The names whose reading starts with `prefix`, in the order of their
    /// readings. Hiragana and katakana are alike, and so are full-width and
    /// half-width forms. A name with no reading is looked up by its own
    /// text, so that one written in kana needs none.
    pub fn by_reading<'a>(&'a self, prefix: &str) -> impl Iterator<Item = &'a Name> + 'a {
        let prefix = Shadow::fold_text_only(prefix, true, true);
        let start = self.readings.partition_point(|(r, _)| *r < prefix);
        self.readings[start..].iter().take_while(move |(r, _)| r.starts_with(&prefix)).map(|(_, i)| &self.names[*i])
    }

    /// The names a writer typing `query` looks for, best first, by their
    /// places in [`Self::names`]: those whose reading starts with it, in
    /// the order of their readings, then those whose text holds it, in tree
    /// order. Hiragana and katakana are alike, and so are full-width and
    /// half-width forms. An empty query gives every name in tree order.
    pub fn look_up(&self, query: &str) -> Vec<usize> {
        let query = query.trim();
        if query.is_empty() {
            return (0..self.names.len()).collect();
        }
        let prefix = Shadow::fold_text_only(query, true, true);
        let start = self.readings.partition_point(|(r, _)| *r < prefix);
        let mut out: Vec<usize> =
            self.readings[start..].iter().take_while(|(r, _)| r.starts_with(&prefix)).map(|(_, i)| *i).collect();
        let read: std::collections::HashSet<usize> = out.iter().copied().collect();
        out.extend(
            (0..self.names.len()).filter(|i| !read.contains(i) && crate::fuzzy::contains(query, &self.names[*i].text)),
        );
        out
    }

    /// A hash of every name, reading and page. An index rebuilt with the
    /// same names has the same stamp.
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    /// The names in `text`, a paragraph's base text, in order and never
    /// overlapping.
    pub fn find(&self, text: &str) -> Vec<NameMatch> {
        let Some(re) = &self.longest_first else { return Vec::new() };
        let mut words = ClauseWords::default();
        let mut out = Vec::new();
        let names = NameText::for_matching(text, self.fold_need.needs_fold(text));
        for m in re.find_iter(names.folded()) {
            let spelling = &self.spellings[m.as_str()];
            let Some(range) = names.original(m.range()) else { continue };
            if spelling.whole_word_only && !words.is_word(text, &range) {
                continue;
            }
            out.push(NameMatch { range, names: spelling.names.clone() });
        }
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::i18n::Lang;
    use crate::notation;
    use crate::project::{Alias, ItemKind, MetaChange, PageNames, Place, Template, WritingMode};

    pub(crate) struct Cast {
        pub(crate) p: Project,
        pub(crate) folder: ItemId,
        _dir: tempfile::TempDir,
    }

    impl Cast {
        pub(crate) fn new() -> Cast {
            let dir = tempfile::tempdir().unwrap();
            let root = Project::create(dir.path(), "t", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
            let mut p = Project::open_unlocked(&root, Lang::En).unwrap();
            let research = p.manifest().research.clone();
            let folder = p.create_item(ItemKind::Folder, "登場人物", Place::LastIn(research)).unwrap();
            p.set_meta(std::slice::from_ref(&folder), MetaChange::RecogniseNames(true)).unwrap();
            Cast { p, folder, _dir: dir }
        }

        pub(crate) fn page(&mut self, title: &str, reading: Option<&str>, aliases: &[(&str, Option<&str>)]) -> ItemId {
            let id = self.p.create_item(ItemKind::Text, title, Place::LastIn(self.folder.clone())).unwrap();
            let aliases = aliases
                .iter()
                .map(|(t, r)| Alias { text: (*t).into(), reading: r.map(Into::into), ..Alias::default() })
                .collect();
            let names = PageNames { reading: reading.map(Into::into), aliases, ..PageNames::default() };
            self.p.set_meta(std::slice::from_ref(&id), MetaChange::Names(names)).unwrap();
            id
        }

        pub(crate) fn index(&self) -> NameIndex {
            NameIndex::build(&self.p)
        }
    }

    fn found<'a>(index: &NameIndex, text: &'a str) -> Vec<&'a str> {
        index.find(text).into_iter().map(|m| &text[m.range]).collect()
    }

    #[test]
    fn the_longest_name_wins_and_matches_never_overlap() {
        let mut c = Cast::new();
        let short = c.page("蒼井", None, &[]);
        let full = c.page("蒼井空", None, &[]);
        let index = c.index();
        let text = "蒼井空は蒼井の家へ。蒼井空蒼井";
        let matches = index.find(text);
        let got: Vec<(&str, &ItemId)> = matches.iter().map(|m| (&text[m.range.clone()], &m.names[0].page)).collect();
        assert_eq!(got, [("蒼井空", &full), ("蒼井", &short), ("蒼井空", &full), ("蒼井", &short)]);
        assert!(index.find("青い空").is_empty());
    }

    #[test]
    fn a_name_matches_across_ruby_and_never_in_a_reading() {
        let mut c = Cast::new();
        c.page("蒼井空", Some("あおいそら"), &[]);
        c.page("あおい", None, &[]);
        let index = c.index();
        let doc = notation::read_document("｜蒼井《あおい》空は笑った。");
        assert_eq!(found(&index, &doc.para(0).text), ["蒼井空"]);
    }

    #[test]
    fn full_and_half_width_forms_match_each_other() {
        let mut c = Cast::new();
        c.page("ＡＩ", None, &[("ｶﾞﾛｳ", None)]);
        let index = c.index();
        assert_eq!(found(&index, "AIとＡＩ、ガロウとｶﾞﾛｳ。ai"), ["AI", "ＡＩ", "ガロウ", "ｶﾞﾛｳ"]);
        assert_eq!(found(&index, "カ\u{3099}ロウ"), ["カ\u{3099}ロウ"]);
    }

    #[test]
    fn only_single_line_spellings_and_readings_can_be_inserted() {
        let mut c = Cast::new();
        c.page("A\nB", None, &[("C\rD", None), ("safe", Some("one\ntwo"))]);
        let index = c.index();
        assert_eq!(index.names().len(), 1);
        assert_eq!(index.names()[0].text, "safe");
        assert!(index.names()[0].reading.is_none());
    }

    #[test]
    fn a_one_character_name_counts_only_as_a_word() {
        let mut c = Cast::new();
        c.page("空", None, &[]);
        c.page("太郎", None, &[]);
        c.page("Ｋ", None, &[]);
        c.page("野だ", None, &[]);
        let index = c.index();
        let text = "空は青空を見た。空気が澄む。「空！」太郎さんとKは空さんを待った。野だが居ない。";
        assert_eq!(found(&index, text), ["空", "空", "太郎", "K", "空", "野だ"]);
    }

    #[test]
    fn a_name_covers_whole_characters() {
        let mut c = Cast::new();
        c.page("綾辻", None, &[]);
        c.page("ハク", None, &[]);
        c.page("🇯🇵代表", None, &[]);
        let index = c.index();
        assert_eq!(
            found(&index, "綾辻\u{E0100}と綾辻\u{FE00}と綾辻。"),
            ["綾辻\u{E0100}", "綾辻\u{FE00}", "綾辻"],
            "a variation selector picks a glyph of the same name"
        );
        assert_eq!(found(&index, "ハクとハク\u{3099}。"), ["ハク"], "a dakuten makes another name");
        assert_eq!(
            found(&index, "ﾊｸとﾊｸ\u{3099}と綾辻\u{E0100}。"),
            ["ﾊｸ", "綾辻\u{E0100}"],
            "and where half-width forms are folded"
        );
        assert_eq!(found(&index, "🇺🇯🇵代表と🇯🇵代表。"), ["🇯🇵代表"], "a flag that starts inside another");
    }

    #[test]
    fn a_name_two_pages_claim_lists_both() {
        let mut c = Cast::new();
        let a = c.page("先生", Some("せんせい"), &[]);
        let b = c.page("広田", None, &[("先生", None), ("ｾﾝｾｲ", None), ("広田", None)]);
        let index = c.index();
        let m = index.find("先生は笑った");
        assert_eq!(m.len(), 1);
        let pages: Vec<(&ItemId, bool)> = m[0].names.iter().map(|n| (&n.page, n.is_title)).collect();
        assert_eq!(pages, [(&a, true), (&b, false)]);
        let texts: Vec<(&str, &ItemId)> = index.names().iter().map(|n| (n.text.as_str(), &n.page)).collect();
        assert_eq!(texts, [("先生", &a), ("広田", &b), ("先生", &b), ("ｾﾝｾｲ", &b)], "a page's own spelling once");
    }

    #[test]
    fn the_index_follows_the_project() {
        let mut c = Cast::new();
        let mio = c.page("澪", Some("みお"), &[]);
        let names = |c: &Cast| c.index().names().iter().map(|n| n.text.clone()).collect::<Vec<_>>();
        let before = c.index().stamp();
        assert_eq!(c.index().stamp(), before, "rebuilt unchanged");

        c.p.rename(&mio, "美緒").unwrap();
        assert_eq!(found(&c.index(), "澪と美緒"), ["美緒"]);
        assert_ne!(c.index().stamp(), before);
        c.p.undo().unwrap().unwrap();
        assert_eq!((names(&c), c.index().stamp()), (vec!["澪".to_string()], before));

        let off = PageNames { off: true, reading: Some("みお".into()), ..PageNames::default() };
        c.p.set_meta(std::slice::from_ref(&mio), MetaChange::Names(off)).unwrap();
        assert!(names(&c).is_empty(), "a page switched off");
        c.p.undo().unwrap().unwrap();
        c.p.move_to_trash(std::slice::from_ref(&c.folder)).unwrap();
        assert!(names(&c).is_empty(), "the trash");
        c.p.undo().unwrap().unwrap();
        let ms = c.p.manifest().manuscript.clone();
        c.p.move_items(std::slice::from_ref(&c.folder), Place::LastIn(ms)).unwrap();
        assert!(names(&c).is_empty(), "the manuscript");
        c.p.undo().unwrap().unwrap();
        c.p.set_meta(std::slice::from_ref(&c.folder), MetaChange::RecogniseNames(false)).unwrap();
        assert!(names(&c).is_empty(), "the mark taken off");
        c.p.undo().unwrap().unwrap();
        assert_eq!(c.index().stamp(), before);

        let reading = PageNames { reading: Some("れい".into()), ..PageNames::default() };
        c.p.set_meta(std::slice::from_ref(&mio), MetaChange::Names(reading)).unwrap();
        assert_ne!(c.index().stamp(), before, "a new reading");
    }

    #[test]
    fn names_are_looked_up_by_reading() {
        let mut c = Cast::new();
        c.page("澪", Some("みお"), &[]);
        c.page("駅長", Some("えきちょう"), &[("祖父", Some("そふ")), ("おじいちゃん", None)]);
        c.page("ミオ", None, &[]);
        let index = c.index();
        let by = |prefix: &str| index.by_reading(prefix).map(|n| n.text.as_str()).collect::<Vec<_>>();
        assert_eq!(by("み"), ["澪", "ミオ"]);
        assert_eq!(by("ミオ"), ["澪", "ミオ"], "katakana looks up hiragana");
        assert_eq!(by("お"), ["おじいちゃん"]);
        assert_eq!(by("えき"), ["駅長"]);
        assert!(by("ゆ").is_empty());
        assert_eq!(by("").len(), 5);
    }

    #[test]
    fn a_name_has_ruby_only_with_its_switch_on_and_a_reading() {
        let mut c = Cast::new();
        let sky = c.page("蒼穹", Some("そら"), &[("天", Some("あま")), ("ソラ", None)]);
        let index = c.index();
        fn ruby(index: &NameIndex) -> Vec<Option<&str>> {
            index.names().iter().map(Name::canonical_ruby).collect()
        }
        assert_eq!(ruby(&index), [None, None, None], "the switches start off");

        let aliases = vec![
            Alias { text: "天".into(), reading: Some("あま".into()), ruby: true },
            Alias { text: "ソラ".into(), reading: None, ruby: true },
        ];
        let names = PageNames { reading: Some("そら".into()), ruby: true, aliases, ..PageNames::default() };
        c.p.set_meta(std::slice::from_ref(&sky), MetaChange::Names(names)).unwrap();
        let switched = c.index();
        assert_eq!(ruby(&switched), [Some("そら"), Some("あま"), None], "a name with no reading has none");
        assert_ne!(switched.stamp(), index.stamp(), "the views see the change");
    }

    #[test]
    fn a_name_is_looked_up_by_its_reading_first_then_by_its_text() {
        let mut c = Cast::new();
        c.page("蒼穹", Some("そうきゅう"), &[("天穹", Some("てんきゅう"))]);
        c.page("宙", Some("そら"), &[]);
        c.page("ソラ", None, &[]);
        c.page("空港", Some("くうこう"), &[]);
        let index = c.index();
        let look = |q: &str| index.look_up(q).into_iter().map(|i| index.names()[i].text.as_str()).collect::<Vec<_>>();
        assert_eq!(look("そ"), ["蒼穹", "宙", "ソラ"], "in the order of their readings");
        assert_eq!(look("ｿﾗ"), ["宙", "ソラ"], "katakana and half-width forms look up hiragana");
        assert_eq!(look("穹"), ["蒼穹", "天穹"], "part of the name, in tree order");
        assert_eq!(look("く"), ["空港"]);
        assert_eq!(look("きゅう"), Vec::<&str>::new(), "a reading is looked up from its start");
        assert_eq!(look(" ").len(), 5);
    }

    #[test]
    fn rebuild_if_changed_skips_unchanged_projects() {
        let mut c = Cast::new();
        c.page("澪", Some("みお"), &[]);
        let idx = c.index();
        let ms = c.p.manifest().manuscript.clone();
        c.p.create_item(ItemKind::Text, "第一話", Place::LastIn(ms)).unwrap();
        assert!(idx.rebuild_if_changed(&c.p).is_none());
        c.page("空", Some("そら"), &[]);
        let updated = idx.rebuild_if_changed(&c.p).expect("new name page rebuilds");
        assert_ne!(updated.stamp(), idx.stamp());
        assert_eq!(found(&updated, "空と澪"), ["空", "澪"]);
    }

    #[test]
    fn names_with_spaces_fold_fullwidth_spaces() {
        let mut c = Cast::new();
        c.page("蒼井 空", None, &[]);
        let index = c.index();
        assert_eq!(found(&index, "　蒼井　空は笑った。蒼井 空も。"), ["蒼井　空", "蒼井 空"]);
    }

    #[test]
    fn fold_need_covers_every_width_foldable_character() {
        for u in 0u32..=0xFFFF {
            let Some(ch) = char::from_u32(u) else { continue };
            let raw = ch.to_string();
            let folded = fold_spelling(&raw);
            if folded != raw {
                let need = FoldNeed::from_spellings([folded.as_str()]);
                assert!(need.needs_fold(&raw), "U+{u:04X} ({ch:?}) -> {folded:?} missed by FoldNeed");
            }
        }
        for raw in
            ["ｶ\u{FF9E}", "カ\u{FF9E}", "ﾊ\u{FF9F}", "ハ\u{FF9F}", "ｳ\u{FF9E}", "ウ\u{FF9E}", "か\u{3099}", "ワﾞ", "はﾟ"]
        {
            let folded = fold_spelling(raw);
            let need = FoldNeed::from_spellings([folded.as_str()]);
            assert!(need.needs_fold(raw), "{raw:?} -> {folded:?} missed by FoldNeed");
        }
        let need = FoldNeed::from_spellings(["蒼井空", "メロス", "K"]);
        assert!(!need.needs_fold("「本当に！」（１２３）？　メロスは走った。"));
        assert!(need.needs_fold("「Ｋ！」"));
    }

    #[test]
    fn clause_word_boundaries_agree_with_full_paragraph() {
        let samples = [
            "　空は青空を見た。空気が澄む。「空！」太郎さんとKは空さんを待った。野だが居ない。",
            "　黒い外套を羽織った清は、静かに青い空の下へ歩き出した。",
            "「Ｋ」と「Ｍ」が、ＡとＢの間で話した。K's bag, K.M., 3.14、空と海。",
            "　空　空　　空。「空」「空」『空』（空）！空？空。",
            "　カ\u{3099}空、\u{3000}\u{3099}空、空\u{3099}。",
            "空　\u{0301}　空",
            "空 \u{0301} 空",
            "a\r\nb\r\nc",
            "a\r\u{0301}\nb",
            "🇯🇵。🇯🇵🇺🇸。🇺🇸",
            "空\u{200D}😀。😀\u{200D}空",
            "葛\u{E0100}空。空\u{FE0F}。",
            "「\u{3099}空」。「空\u{3099}」",
            "ｶﾞ空、ﾊﾟ空。ア・イ・ウ。",
            "1,000。2.5、3:4。a_b。don't、can't。",
        ];
        for s in samples {
            let full = text::word_boundaries(s);
            let mut cw = ClauseWords::default();
            for (start, g) in text::graphemes(s) {
                let end = start + g.len();
                let expected = full.binary_search(&start).is_ok() && full.binary_search(&end).is_ok();
                let got = cw.is_word(s, &(start..end));
                assert_eq!(got, expected, "grapheme mismatch for {g:?} at {start}..{end} in {s:?}");
            }
            for (start, ch) in s.char_indices() {
                let end = start + ch.len_utf8();
                let expected = full.binary_search(&start).is_ok() && full.binary_search(&end).is_ok();
                let got = cw.is_word(s, &(start..end));
                assert_eq!(got, expected, "char mismatch for {ch:?} at {start}..{end} in {s:?}");
            }
        }
        let breaks = [
            '。', '、', '「', '」', '『', '』', '（', '）', '【', '】', '〈', '〉', '《', '》', '！', '？',
            '\u{3000}', ' ', '\t', '\n', '\r',
        ];
        let neighbours = ["空", "あ", "ア", "K", "1", "　", " ", "\r", "\n", "空\u{3099}", "😀"];
        for &brk in &breaks {
            assert!(is_clause_break(brk));
            let mut s = String::new();
            for &l in &neighbours {
                for &r in &neighbours {
                    s.clear();
                    s.push_str(l);
                    s.push(brk);
                    s.push_str(r);
                    let full = text::word_boundaries(&s);
                    let mut cw = ClauseWords::default();
                    for (start, g) in text::graphemes(&s) {
                        let end = start + g.len();
                        let expected = full.binary_search(&start).is_ok() && full.binary_search(&end).is_ok();
                        let got = cw.is_word(&s, &(start..end));
                        assert_eq!(got, expected, "mismatch for {g:?} at {start}..{end} in {s:?}");
                    }
                }
            }
        }
    }
}
