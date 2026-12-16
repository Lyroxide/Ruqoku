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
//! over 蒼井.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use regex::RegexBuilder;

use crate::project::{ItemId, Project};
use crate::search::Shadow;
use crate::text;

/// One name a page stands for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Name {
    pub text: String,
    pub reading: Option<String>,
    pub page: ItemId,
    /// The page's title, rather than one of its aliases.
    pub is_title: bool,
}

/// A name found in a paragraph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameMatch {
    /// The bytes of the text searched that the name covers.
    pub range: Range<usize>,
    /// The names written so, one for each page that claims it.
    pub names: Arc<[Name]>,
}

#[derive(Debug)]
struct Spelling {
    /// One character, which counts only as a word of its own.
    short: bool,
    names: Arc<[Name]>,
}

/// Built from the project whenever it changes: the build is cheap, and
/// [`NameIndex::stamp`] tells a view whether the names it drew with changed.
#[derive(Debug, Default)]
pub struct NameIndex {
    names: Vec<Name>,
    /// Each name's folded reading and its place in `names`, in reading order.
    readings: Vec<(String, usize)>,
    /// The names by their folded spelling.
    spellings: HashMap<String, Spelling>,
    /// Every spelling, the longest first; none when there are no names.
    re: Option<regex::Regex>,
    stamp: u64,
}

fn fold(s: &str) -> String {
    Shadow::fold_text_only(s, true, false)
}

impl NameIndex {
    /// The names of every name page of `p`, in tree order, each page's
    /// title first. A page that spells one name twice, even only in
    /// another width, has it once.
    pub fn build(p: &Project) -> NameIndex {
        let mut names = Vec::new();
        for root in p.roots() {
            for id in p.subtree(&root) {
                let Some(it) = p.item(&id).filter(|_| p.is_name_page(&id)) else { continue };
                let title = std::iter::once((it.title.trim(), &it.names.reading, true));
                let aliases = it.names.aliases.iter().map(|a| (a.text.as_str(), &a.reading, false));
                let mut seen = HashSet::new();
                for (text, reading, is_title) in title.chain(aliases) {
                    if !text.is_empty() && seen.insert(fold(text)) {
                        let page = id.clone();
                        names.push(Name { text: text.to_string(), reading: reading.clone(), page, is_title });
                    }
                }
            }
        }
        NameIndex::new(names)
    }

    fn new(names: Vec<Name>) -> NameIndex {
        let mut by_spelling: HashMap<String, Vec<Name>> = HashMap::new();
        for n in &names {
            by_spelling.entry(fold(&n.text)).or_default().push(n.clone());
        }
        let mut longest_first: Vec<&String> = by_spelling.keys().collect();
        longest_first.sort_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));
        let pattern = longest_first.iter().map(|s| regex::escape(s)).collect::<Vec<_>>().join("|");
        let re = (!longest_first.is_empty())
            .then(|| RegexBuilder::new(&pattern).size_limit(1 << 26).build())
            .and_then(|r| r.inspect_err(|e| tracing::warn!(error = %e, "the names could not be indexed")).ok());
        let spellings = by_spelling
            .into_iter()
            .map(|(s, names)| {
                let short = text::grapheme_count(&s) == 1;
                (s, Spelling { short, names: names.into() })
            })
            .collect();
        let mut readings: Vec<(String, usize)> = names
            .iter()
            .enumerate()
            .map(|(i, n)| (Shadow::fold_text_only(n.reading.as_deref().unwrap_or(&n.text), true, true), i))
            .collect();
        readings.sort();
        let mut h = DefaultHasher::new();
        names.hash(&mut h);
        NameIndex { names, readings, spellings, re, stamp: h.finish() }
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

    /// A hash of every name, reading and page. An index rebuilt with the
    /// same names has the same stamp, so a view redraws only when it
    /// changes.
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    /// The names in `text`, a paragraph's base text, in order and never
    /// overlapping.
    pub fn find(&self, text: &str) -> Vec<NameMatch> {
        let Some(re) = &self.re else { return Vec::new() };
        let shadow = Shadow::new(text, true, false);
        let mut words: Option<Vec<usize>> = None;
        let mut out = Vec::new();
        let mut at = 0;
        while let Some(m) = re.find_at(&shadow.text, at) {
            at = m.end();
            let spelling = &self.spellings[m.as_str()];
            let range = shadow.original(m.range());
            if spelling.short {
                let words = words.get_or_insert_with(|| text::word_boundaries(text));
                if words.binary_search(&range.start).is_err() || words.binary_search(&range.end).is_err() {
                    continue;
                }
            }
            out.push(NameMatch { range, names: spelling.names.clone() });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
    use crate::notation;
    use crate::project::{Alias, ItemKind, MetaChange, PageNames, Place, Template, WritingMode};

    struct Cast {
        p: Project,
        folder: ItemId,
        _dir: tempfile::TempDir,
    }

    impl Cast {
        fn new() -> Cast {
            let dir = tempfile::tempdir().unwrap();
            let root = Project::create(dir.path(), "t", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
            let mut p = Project::open_unlocked(&root, Lang::En).unwrap();
            let research = p.manifest().research.clone();
            let folder = p.create_item(ItemKind::Folder, "登場人物", Place::LastIn(research)).unwrap();
            p.set_meta(std::slice::from_ref(&folder), MetaChange::RecogniseNames(true)).unwrap();
            Cast { p, folder, _dir: dir }
        }

        fn page(&mut self, title: &str, reading: Option<&str>, aliases: &[(&str, Option<&str>)]) -> ItemId {
            let id = self.p.create_item(ItemKind::Text, title, Place::LastIn(self.folder.clone())).unwrap();
            let aliases =
                aliases.iter().map(|(t, r)| Alias { text: (*t).into(), reading: r.map(Into::into) }).collect();
            let names = PageNames { off: false, reading: reading.map(Into::into), aliases };
            self.p.set_meta(std::slice::from_ref(&id), MetaChange::Names(names)).unwrap();
            id
        }

        fn index(&self) -> NameIndex {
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

        let off = PageNames { off: true, reading: Some("みお".into()), aliases: Vec::new() };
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
}
