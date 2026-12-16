//! Ruby on names, by the project's [`RubyRule`]: what a name is written as
//! where the writer inserts it, and where a document still lacks the ruby
//! its names should carry.
//!
//! A place carries a name's ruby when ruby lies over exactly the name and
//! reads as the name's own: one ruby over all of it, or rubies side by side,
//! such as one over each kanji, whose readings joined are the name's.
//! Under [`RubyRule::First`] the rule calls for the ruby at a place unless
//! an earlier place in the same document, which names it in the same
//! spelling, carries it already. Ruby is only ever
//! added: a name that carries other ruby keeps it, and one that carries
//! emphasis is left as it is, since ruby and emphasis marks share a side.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use crate::doc::{Document, Paragraph, Pos, Span, SpanKind};
use crate::edit::{self, RubyTarget};
use crate::names::{Name, NameIndex, NameMatch, RubyRule};
use crate::notation;

/// A place a document names a name that has ruby, where applying ruby to
/// names has something to say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RubyPlace {
    pub para: usize,
    /// Where the name is in the paragraph's base text.
    pub range: Range<usize>,
    /// The name as the paragraph writes it there.
    pub text: String,
    /// The name's own ruby.
    pub ruby: String,
    pub kind: PlaceKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaceKind {
    /// The rule calls for the name's ruby here, and the name has none.
    Missing,
    /// The name carries other ruby, which stays.
    Differs {
        /// The stretch of base text the other ruby, and any emphasis beside
        /// it, covers with the name.
        over: Range<usize>,
        /// That stretch written in notation.
        written: String,
    },
}

/// What a place that names a name carries over it.
enum Carried {
    Nothing,
    Its,
    Other(Range<usize>, String),
    Emphasis,
}

fn carried(p: &Paragraph, range: &Range<usize>, ruby: &str) -> Carried {
    if p.spans.is_empty() {
        return Carried::Nothing;
    }
    let start = p.spans.partition_point(|s| s.end <= range.start);
    let end = start + p.spans[start..].partition_point(|s| s.start < range.end);
    let over = &p.spans[start..end];
    match over {
        [] => Carried::Nothing,
        _ if reads(over, range, ruby) => Carried::Its,
        _ if over.iter().all(|s| !s.kind.is_ruby()) => Carried::Emphasis,
        _ => {
            let lo = over.first().map_or(range.start, |s| s.start).min(range.start);
            let hi = over.last().map_or(range.end, |s| s.end).max(range.end);
            Carried::Other(lo..hi, notation::write_paragraph(&p.slice(lo..hi)))
        }
    }
}

/// Whether `over`, the spans that lie over `range`, are ruby side by side
/// that start where it starts and end where it ends, reading `ruby` when
/// their readings are joined: one ruby over the whole name, or one over
/// each of its kanji. Spans never overlap, so emphasis among them leaves
/// part of the range without ruby.
fn reads(over: &[Span], range: &Range<usize>, ruby: &str) -> bool {
    let (mut at, mut rest) = (range.start, ruby);
    for s in over {
        let SpanKind::Ruby(r) = &s.kind else { return false };
        let Some(after) = rest.strip_prefix(r.as_str()) else { return false };
        if s.start != at {
            return false;
        }
        (at, rest) = (s.end, after);
    }
    at == range.end && rest.is_empty()
}

/// The ruby the names of `m` are written with: the one their pages give,
/// none when no page gives one or two give different ones.
fn ruby_of(m: &NameMatch) -> Option<&str> {
    let mut rubies = m.names.iter().filter_map(Name::canonical_ruby);
    let first = rubies.next()?;
    rubies.all(|r| r == first).then_some(first)
}

/// The paragraph to insert for `name` at `at` in `doc`: the name, carrying
/// its ruby where `rule` calls for it there. A selection the name replaces
/// starts at `at`.
pub fn written(index: &NameIndex, doc: &Document, at: Pos, name: &Name, rule: RubyRule) -> Paragraph {
    let Some(ruby) = name.canonical_ruby() else { return Paragraph::new(name.text.as_str()) };
    let with_ruby = || {
        let span = Span::new(0, name.text.len(), SpanKind::Ruby(ruby.to_string()));
        Paragraph::with_spans(name.text.as_str(), vec![span])
    };
    if rule == RubyRule::Every {
        return with_ruby();
    }
    let at = doc.clamp(at);
    // A place that carries the ruby begins with a ruby whose reading begins
    // the name's, all of it or the first kanji's part, so a paragraph with
    // no such ruby is passed over without looking for names in it.
    let earlier = doc.paragraphs()[..=at.para].iter().enumerate().any(|(i, p)| {
        p.spans.iter().any(|s| {
            matches!(&s.kind, SpanKind::Ruby(r) if ruby.starts_with(r.as_str())) && (i < at.para || s.end <= at.off)
        }) && index.find(&p.text).iter().any(|m| {
            (i < at.para || m.range.end <= at.off)
                && m.names.iter().any(|n| n.text == name.text)
                && matches!(carried(p, &m.range, ruby), Carried::Its)
        })
    });
    if earlier { Paragraph::new(name.text.as_str()) } else { with_ruby() }
}

/// Every place in `doc` where `rule` calls for ruby on a name that lacks
/// it, and every place a name with ruby carries other ruby, in order.
/// Applying the first kind and reviewing again finds none of them.
pub fn review(index: &NameIndex, doc: &Document, rule: RubyRule) -> Vec<RubyPlace> {
    let mut out = Vec::new();
    // Each folded spelling in `index` shares one `Arc<[Name]>`, so its pointer
    // identifies `(spelling, ruby)` without allocating per occurrence.
    let mut given: HashSet<usize> = HashSet::new();
    for (para, p) in doc.paragraphs().iter().enumerate() {
        for m in index.find(&p.text) {
            let Some(ruby) = ruby_of(&m) else { continue };
            let key = Arc::as_ptr(&m.names).cast::<()>() as usize;
            match carried(p, &m.range, ruby) {
                Carried::Its => {
                    given.insert(key);
                }
                Carried::Other(over, written) => {
                    let text = p.text[m.range.clone()].to_string();
                    out.push(RubyPlace {
                        para,
                        range: m.range.clone(),
                        text,
                        ruby: ruby.to_string(),
                        kind: PlaceKind::Differs { over, written },
                    });
                }
                Carried::Nothing if rule == RubyRule::Every || !given.contains(&key) => {
                    let text = p.text[m.range.clone()].to_string();
                    out.push(RubyPlace {
                        para,
                        range: m.range.clone(),
                        text,
                        ruby: ruby.to_string(),
                        kind: PlaceKind::Missing,
                    });
                    given.insert(key);
                }
                Carried::Nothing | Carried::Emphasis => {}
            }
        }
    }
    out
}

/// Gives each of the places to add ruby to its ruby, where the name is
/// still written there and bare, and tells how many took it.
pub fn apply(doc: &mut Document, places: &[RubyPlace]) -> usize {
    let mut given = 0;
    for place in places.iter().filter(|p| p.kind == PlaceKind::Missing) {
        let Some(p) = doc.paragraphs().get(place.para) else { continue };
        if p.text.get(place.range.clone()) != Some(place.text.as_str())
            || !matches!(carried(p, &place.range, &place.ruby), Carried::Nothing)
        {
            continue;
        }
        let target = RubyTarget { para: place.para, range: place.range.clone(), existing: None };
        if edit::apply_ruby(doc, &target, &place.ruby).is_ok() {
            given += 1;
        }
    }
    given
}

/// The name a stretch of a paragraph gives: its base text without the
/// spaces around it, and the reading of the ruby that lies over all of
/// that and no further, if any does. None for a stretch of spaces.
pub fn taken(p: &Paragraph, range: Range<usize>) -> Option<(String, Option<String>)> {
    let s = p.text.get(range.clone())?;
    let start = range.start + (s.len() - s.trim_start().len());
    let end = range.start + s.trim_end().len();
    if start >= end {
        return None;
    }
    let mut rubies: Vec<&Span> = p.spans.iter().filter(|s| s.kind.is_ruby() && s.start < end && start < s.end).collect();
    rubies.sort_by_key(|s| s.start);
    let (mut at, mut reading) = (start, String::new());
    for s in &rubies {
        let SpanKind::Ruby(r) = &s.kind else { continue };
        if s.start != at || s.end > end {
            break;
        }
        reading.push_str(r);
        at = s.end;
    }
    Some((p.text[start..end].to_string(), (at == end).then_some(reading)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
    use crate::notation::{read_document, write_document, write_paragraph};
    use crate::project::{Alias, ItemId, ItemKind, MetaChange, PageNames, Place, Project, Template, WritingMode};

    struct Cast {
        p: Project,
        folder: ItemId,
        _dir: tempfile::TempDir,
    }

    impl Cast {
        fn new() -> Cast {
            let dir = tempfile::tempdir().unwrap();
            let root = Project::create(dir.path(), "t", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
            let mut p = Project::open_unlocked(&root, Lang::Ja).unwrap();
            let research = p.manifest().research.clone();
            let folder = p.create_item(ItemKind::Folder, "用語", Place::LastIn(research)).unwrap();
            p.set_meta(std::slice::from_ref(&folder), MetaChange::RecogniseNames(true)).unwrap();
            Cast { p, folder, _dir: dir }
        }

        /// A page titled `title` reading `reading`, with ruby when `ruby`,
        /// and aliases written with their ruby.
        fn page(&mut self, title: &str, reading: &str, ruby: bool, aliases: &[(&str, &str)]) -> ItemId {
            let id = self.p.create_item(ItemKind::Text, title, Place::LastIn(self.folder.clone())).unwrap();
            let aliases =
                aliases.iter().map(|(t, r)| Alias { text: (*t).into(), reading: Some((*r).into()), ruby: true }).collect();
            let names = PageNames { reading: Some(reading.into()), ruby, aliases, ..PageNames::default() };
            self.p.set_meta(std::slice::from_ref(&id), MetaChange::Names(names)).unwrap();
            id
        }

        fn index(&self) -> NameIndex {
            NameIndex::build(&self.p)
        }
    }

    fn name<'a>(index: &'a NameIndex, text: &str) -> &'a Name {
        index.names().iter().find(|n| n.text == text).unwrap()
    }

    /// `text` with `name` inserted where `｜` stands, written in notation.
    fn insert(index: &NameIndex, text: &str, name: &str, rule: RubyRule) -> String {
        let at = text.split('\n').enumerate().find_map(|(i, l)| l.find('|').map(|off| Pos::new(i, off))).unwrap();
        let mut doc = read_document(&text.replacen('|', "", 1));
        let p = written(index, &doc, at, self::name(index, name), rule);
        edit::replace(&mut doc, at..at, &[p], edit::InsertMode::Paste);
        write_document(&doc).trim_end().to_string()
    }

    #[test]
    fn a_name_is_inserted_with_its_ruby_where_the_rule_calls_for_it() {
        let mut c = Cast::new();
        c.page("蒼穹", "そら", true, &[]);
        c.page("田中", "たなか", false, &[]);
        let index = c.index();
        let first = RubyRule::First;
        assert_eq!(insert(&index, "|を見上げた。", "蒼穹", first), "｜蒼穹《そら》を見上げた。");
        assert_eq!(insert(&index, "｜蒼穹《そら》を見た。\n|は青い。", "蒼穹", first), "｜蒼穹《そら》を見た。\n蒼穹は青い。");
        assert_eq!(insert(&index, "｜蒼穹《そら》を見た。|", "蒼穹", first), "｜蒼穹《そら》を見た。蒼穹", "later in the paragraph");
        assert_eq!(
            insert(&index, "|と｜蒼穹《そら》。", "蒼穹", first),
            "｜蒼穹《そら》と｜蒼穹《そら》。",
            "a place after the caret is not earlier"
        );
        assert_eq!(
            insert(&index, "蒼穹を見た。\n|だ。", "蒼穹", first),
            "蒼穹を見た。\n｜蒼穹《そら》だ。",
            "an earlier place without the ruby does not count"
        );
        assert_eq!(
            insert(&index, "｜蒼穹《あおぞら》を見た。|", "蒼穹", first),
            "｜蒼穹《あおぞら》を見た。｜蒼穹《そら》",
            "nor one with other ruby"
        );
        assert_eq!(insert(&index, "｜蒼穹《そら》を見た。|", "蒼穹", RubyRule::Every), "｜蒼穹《そら》を見た。｜蒼穹《そら》");
        assert_eq!(insert(&index, "|が来た。", "田中", RubyRule::Every), "田中が来た。", "a name without ruby");
    }

    #[test]
    fn an_alias_counts_apart_from_its_title() {
        let mut c = Cast::new();
        c.page("蒼穹", "そら", true, &[("天", "あま")]);
        let index = c.index();
        assert_eq!(insert(&index, "｜蒼穹《そら》。|", "天", RubyRule::First), "｜蒼穹《そら》。｜天《あま》");
        assert_eq!(insert(&index, "天《あま》が|", "天", RubyRule::First), "｜天《あま》が天");
    }

    fn kinds(doc: &Document, places: &[RubyPlace]) -> Vec<(usize, String, String)> {
        places
            .iter()
            .map(|p| {
                let what = match &p.kind {
                    PlaceKind::Missing => p.ruby.clone(),
                    PlaceKind::Differs { over, written } => {
                        assert_eq!(notation::write_paragraph(&doc.para(p.para).slice(over.clone())), *written);
                        format!("≠{written}")
                    }
                };
                assert_eq!(doc.para(p.para).text[p.range.clone()], p.text);
                (p.para, p.text.clone(), what)
            })
            .collect()
    }

    #[test]
    fn a_review_finds_where_the_rule_calls_for_ruby_and_applying_it_twice_changes_nothing() {
        let mut c = Cast::new();
        c.page("蒼穹", "そら", true, &[("天", "あま")]);
        c.page("田中", "たなか", false, &[]);
        let index = c.index();
        let text = "蒼穹を田中と見た。蒼穹は青い。\n天の｜蒼穹《あおぞら》。\n天と《《蒼穹》》。";
        let doc = read_document(text);
        let s = |s: &str| s.to_string();

        let first = review(&index, &doc, RubyRule::First);
        assert_eq!(
            kinds(&doc, &first),
            [(0, s("蒼穹"), s("そら")), (1, s("天"), s("あま")), (1, s("蒼穹"), s("≠｜蒼穹《あおぞら》"))],
            "the first of each name only, and other ruby is listed, never changed"
        );
        let mut applied = doc.clone();
        assert_eq!(apply(&mut applied, &first), 2, "the places to add ruby to, and not the other");
        assert_eq!(
            write_document(&applied),
            "｜蒼穹《そら》を田中と見た。蒼穹は青い。\n｜天《あま》の｜蒼穹《あおぞら》。\n天と《《蒼穹》》。\n"
        );
        let again = review(&index, &applied, RubyRule::First);
        assert_eq!(kinds(&applied, &again), [(1, s("蒼穹"), s("≠｜蒼穹《あおぞら》"))]);
        let before = applied.clone();
        assert!(apply(&mut applied, &again) == 0 && applied == before, "the second time changes nothing");

        let every = review(&index, &doc, RubyRule::Every);
        let missing: Vec<_> = kinds(&doc, &every).into_iter().filter(|k| !k.2.starts_with('≠')).collect();
        assert_eq!(
            missing,
            [(0, s("蒼穹"), s("そら")), (0, s("蒼穹"), s("そら")), (1, s("天"), s("あま")), (2, s("天"), s("あま"))],
            "every bare place, but not one that carries emphasis"
        );
        let mut all = doc.clone();
        apply(&mut all, &every);
        assert!(review(&index, &all, RubyRule::Every).iter().all(|p| p.kind != PlaceKind::Missing));
        assert_eq!(write_paragraph(all.para(2)), "｜天《あま》と《《蒼穹》》。");
    }

    #[test]
    fn ruby_over_each_kanji_that_reads_as_the_name_is_its_own() {
        let mut c = Cast::new();
        c.page("蒼井空", "あおいそら", true, &[]);
        let index = c.index();
        let s = |s: &str| s.to_string();

        let doc = read_document("｜蒼井《あおい》｜空《そら》が来た。\n蒼井空は笑った。");
        assert!(review(&index, &doc, RubyRule::First).is_empty(), "the first place carries it, so the second needs none");
        let every = review(&index, &doc, RubyRule::Every);
        assert_eq!(kinds(&doc, &every), [(1, s("蒼井空"), s("あおいそら"))]);
        let mut all = doc.clone();
        assert_eq!(apply(&mut all, &every), 1);
        assert!(review(&index, &all, RubyRule::Every).is_empty());
        assert_eq!(
            insert(&index, "｜蒼井《あおい》｜空《そら》が来た。|", "蒼井空", RubyRule::First),
            "｜蒼井《あおい》｜空《そら》が来た。蒼井空"
        );

        for (text, other) in [
            ("｜蒼井《あおい》空が来た。", "｜蒼井《あおい》空"),
            ("｜蒼井《あおい》｜空《くう》が来た。", "｜蒼井《あおい》｜空《くう》"),
            ("｜蒼井《あおい》｜空が《そらが》来た。", "｜蒼井《あおい》｜空が《そらが》"),
            ("｜蒼井《あおい》《《空》》が来た。", "｜蒼井《あおい》《《空》》"),
        ] {
            let doc = read_document(text);
            let places = review(&index, &doc, RubyRule::First);
            assert_eq!(kinds(&doc, &places), [(0, s("蒼井空"), format!("≠{other}"))], "{text}");
            assert_eq!(
                insert(&index, &format!("{text}|"), "蒼井空", RubyRule::First),
                format!("{text}｜蒼井空《あおいそら》"),
                "{text}"
            );
        }
    }

    #[test]
    fn a_name_takes_ruby_over_the_variation_selector_after_it() {
        let mut c = Cast::new();
        c.page("綾辻", "あやつじ", true, &[]);
        c.page("ｶﾞﾛｳ", "がろう", false, &[]);
        let index = c.index();
        let s = |s: &str| s.to_string();
        let name = "綾辻\u{E0100}";
        let doc = read_document(&format!("{name}が来た。\nｶﾞﾛｳと{name}。\n綾辻\u{3099}と綾辻。"));
        let places = review(&index, &doc, RubyRule::Every);
        assert_eq!(
            kinds(&doc, &places),
            [(0, s(name), s("あやつじ")), (1, s(name), s("あやつじ")), (2, s("綾辻"), s("あやつじ"))],
            "a dakuten makes another character, which is not the name"
        );
        let mut applied = doc.clone();
        assert_eq!(apply(&mut applied, &places), 3);
        assert_eq!(
            write_document(&applied),
            format!("｜{name}《あやつじ》が来た。\nｶﾞﾛｳと｜{name}《あやつじ》。\n綾辻\u{3099}と｜綾辻《あやつじ》。\n")
        );
        assert!(review(&index, &applied, RubyRule::Every).is_empty(), "applying again finds nothing");
        assert!(review(&index, &applied, RubyRule::First).is_empty());
    }

    #[test]
    fn a_place_that_changed_since_the_review_is_left_alone() {
        let mut c = Cast::new();
        c.page("蒼穹", "そら", true, &[]);
        let index = c.index();
        let places = review(&index, &read_document("蒼穹だ。"), RubyRule::First);
        for later in ["｜蒼穹《あおぞら》だ。", "空だ。", "", "｜蒼《そう》穹だ。"] {
            let mut doc = read_document(later);
            assert_eq!(apply(&mut doc, &places), 0, "{later}");
            assert_eq!(write_document(&doc), write_document(&read_document(later)));
        }
    }

    #[test]
    fn a_name_is_taken_from_a_selection_with_the_reading_its_ruby_gives() {
        let take = |line: &str| {
            let (a, b) = (line.find('[').unwrap(), line.find(']').unwrap());
            let p = notation::read_paragraph(&format!("{}{}{}", &line[..a], &line[a + 1..b], &line[b + 1..]));
            let (a, b) = (notation::read_paragraph(&line[..a]).text.len(), notation::read_paragraph(&line[..b]).text.len() - 1);
            taken(&p, a..b)
        };
        let s = |s: &str| s.to_string();
        assert_eq!(take("[｜蒼穹《そら》]を見た"), Some((s("蒼穹"), Some(s("そら")))));
        assert_eq!(take("　[｜蒼井《あおい》｜空《そら》　]が"), Some((s("蒼井空"), Some(s("あおいそら")))), "two rubies side by side, spaces dropped");
        assert_eq!(take("[｜蒼井《あおい》空]が"), Some((s("蒼井空"), None)), "ruby over only part");
        assert_eq!(take("[田中]が"), Some((s("田中"), None)));
        let p = notation::read_paragraph("｜蒼穹《そうきゅう》");
        assert_eq!(taken(&p, "蒼".len().."蒼穹".len()), Some((s("穹"), None)), "part of a ruby's base");
        assert_eq!(take("[　]が"), None);
    }

    #[test]
    fn two_pages_that_give_one_spelling_different_ruby_leave_it_alone() {
        let mut c = Cast::new();
        c.page("先生", "せんせい", true, &[]);
        let index = c.index();
        assert_eq!(review(&index, &read_document("先生が来た。"), RubyRule::First).len(), 1);
        c.page("広田", "ひろた", false, &[("先生", "せんせ")]);
        let index = c.index();
        assert!(review(&index, &read_document("先生が来た。"), RubyRule::First).is_empty());
    }
}
