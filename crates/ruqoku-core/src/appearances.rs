//! Which name pages a document's text names, its cast, and so where each
//! name page appears. Casts are found from the text and the name index
//! whenever something asks, and never saved.

use std::collections::HashMap;
use std::ops::Range;

use crate::doc::{Document, Pos};
use crate::names::NameIndex;
use crate::project::ItemId;
use crate::search::{self, Field, Hit};

/// One place a document's text names a page: paragraph index and byte range
/// in that paragraph's base text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub para: u32,
    pub start: u32,
    pub end: u32,
}

impl Place {
    pub fn para(self) -> usize {
        self.para as usize
    }

    pub fn range(self) -> Range<usize> {
        self.start as usize..self.end as usize
    }

    pub fn text_range(self) -> Range<Pos> {
        Pos::new(self.para as usize, self.start as usize)..Pos::new(self.para as usize, self.end as usize)
    }
}

/// The name pages one document's text names, each with every place its
/// names occur, the page named first first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cast {
    pages: Vec<(ItemId, Vec<Place>)>,
}

impl Cast {
    /// The cast of `doc`, the text of item `id`, as `index` finds names in
    /// each paragraph's base text. A page's own names don't count in its
    /// own text; a name two pages claim counts for both.
    pub fn find(index: &NameIndex, id: &ItemId, doc: &Document) -> Cast {
        let mut pages: Vec<(ItemId, Vec<Place>)> = Vec::new();
        let mut at: HashMap<ItemId, usize> = HashMap::new();
        for (para, p) in doc.paragraphs().iter().enumerate() {
            let para = para as u32;
            for m in index.find(&p.text) {
                let place = Place { para, start: m.range.start as u32, end: m.range.end as u32 };
                for page in m.names.iter().map(|n| &n.page).filter(|page| *page != id) {
                    let i = if let Some(&i) = at.get(page) {
                        i
                    } else {
                        let i = pages.len();
                        pages.push((page.clone(), Vec::new()));
                        at.insert(page.clone(), i);
                        i
                    };
                    pages[i].1.push(place);
                }
            }
        }
        Cast { pages }
    }

    /// Each page named, in the order the text first names it, with where.
    pub fn pages(&self) -> impl Iterator<Item = (&ItemId, &[Place])> {
        self.pages.iter().map(|(page, places)| (page, places.as_slice()))
    }

    /// Where the text names `page`, in order; empty where it never does.
    pub fn places(&self, page: &ItemId) -> &[Place] {
        self.pages.iter().find(|(p, _)| p == page).map_or(&[], |(_, places)| places.as_slice())
    }

    /// Where `doc` names `page`, each with an excerpt built from `doc`.
    pub fn excerpts(&self, page: &ItemId, doc: &Document) -> Vec<Hit> {
        self.places(page)
            .iter()
            .filter_map(|&place| {
                let text = &doc.paragraphs().get(place.para())?.text;
                let range = place.range();
                text.get(range.clone())?;
                let (excerpt, highlight) = search::excerpt(text, range.clone(), search::CONTEXT);
                Some(Hit { field: Field::Text, para: place.para(), range, excerpt, highlight, ruby: false })
            })
            .collect()
    }

    pub fn names(&self, page: &ItemId) -> bool {
        !self.places(page).is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
    use crate::notation;
    use crate::project::{Alias, ItemKind, MetaChange, PageNames, Place as TreePlace, Project, Template, WritingMode};

    struct Story {
        p: Project,
        cast: ItemId,
        _dir: tempfile::TempDir,
    }

    impl Story {
        fn new() -> Story {
            let dir = tempfile::tempdir().unwrap();
            let root = Project::create(dir.path(), "t", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
            let mut p = Project::open_unlocked(&root, Lang::En).unwrap();
            let research = p.manifest().research.clone();
            let cast = p.create_item(ItemKind::Folder, "登場人物", TreePlace::LastIn(research)).unwrap();
            p.set_meta(std::slice::from_ref(&cast), MetaChange::RecogniseNames(true)).unwrap();
            Story { p, cast, _dir: dir }
        }

        fn page(&mut self, title: &str, aliases: &[&str]) -> ItemId {
            let id = self.p.create_item(ItemKind::Text, title, TreePlace::LastIn(self.cast.clone())).unwrap();
            let aliases = aliases.iter().map(|a| Alias { text: (*a).into(), ..Alias::default() }).collect();
            let names = PageNames { aliases, ..PageNames::default() };
            self.p.set_meta(std::slice::from_ref(&id), MetaChange::Names(names)).unwrap();
            id
        }

        fn episode(&mut self) -> ItemId {
            let ms = self.p.manifest().manuscript.clone();
            self.p.create_item(ItemKind::Text, "第一話", TreePlace::LastIn(ms)).unwrap()
        }
    }

    fn counts(cast: &Cast) -> Vec<(ItemId, usize)> {
        cast.pages().map(|(page, places)| (page.clone(), places.len())).collect()
    }

    #[test]
    fn a_cast_lists_each_page_named_with_every_place() {
        let mut s = Story::new();
        let boy = s.page("僕", &[]);
        let girl = s.page("転校生", &["彼女"]);
        let episode = s.episode();
        let index = NameIndex::build(&s.p);
        let doc = notation::read_document("朝、｜転校生《てんこうせい》が来た。\n僕は彼女を見た。\n\n彼女は笑った。");
        let cast = Cast::find(&index, &episode, &doc);
        assert_eq!(counts(&cast), [(girl.clone(), 3), (boy.clone(), 1)], "the page named first comes first");

        let at: Vec<(usize, &str)> =
            cast.places(&girl).iter().map(|p| (p.para(), &doc.para(p.para()).text[p.range()])).collect();
        assert_eq!(at, [(0, "転校生"), (1, "彼女"), (3, "彼女")], "the alias counts for its page");
        let hits = cast.excerpts(&girl, &doc);
        let first = &hits[0];
        assert_eq!(first.excerpt, "朝、転校生が来た。", "the excerpt is base text, the reading left out");
        assert_eq!(&first.excerpt[first.highlight.clone()], "転校生");
        assert!(cast.names(&boy) && !cast.names(&episode));
        assert!(cast.places(&episode).is_empty());
        assert_eq!(Cast::find(&index, &episode, &notation::read_document("誰もいない。")), Cast::default());
    }

    #[test]
    fn a_page_never_names_itself_but_names_the_others() {
        let mut s = Story::new();
        let boy = s.page("僕", &[]);
        let girl = s.page("転校生", &["彼女"]);
        let index = NameIndex::build(&s.p);
        let doc = notation::read_document("転校生。彼女は僕の隣に座る。");
        assert_eq!(counts(&Cast::find(&index, &girl, &doc)), [(boy.clone(), 1)]);
        assert_eq!(counts(&Cast::find(&index, &boy, &doc)), [(girl, 2)]);
    }

    #[test]
    fn a_name_two_pages_claim_counts_for_both() {
        let mut s = Story::new();
        let teacher = s.page("先生", &[]);
        let hirota = s.page("広田", &["先生"]);
        let episode = s.episode();
        let index = NameIndex::build(&s.p);
        let doc = notation::read_document("先生が来た。広田先生だ。");
        assert_eq!(counts(&Cast::find(&index, &episode, &doc)), [(teacher.clone(), 2), (hirota.clone(), 3)]);
        assert_eq!(counts(&Cast::find(&index, &hirota, &doc)), [(teacher, 2)], "though the page claims it too");
    }
}
