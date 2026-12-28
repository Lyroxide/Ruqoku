#![allow(clippy::print_stdout, reason = "a benchmark reports its timings")]

use std::collections::HashMap;
use std::time::Duration;

use ruqoku_core::appearances::Cast;
use ruqoku_core::comments::{Comment, Kind, Target};
use ruqoku_core::doc::{Document, Pos};
use ruqoku_core::i18n::Lang;
use ruqoku_core::links::Notes;
use ruqoku_core::name_ruby::{self, RubyPlace};
use ruqoku_core::names::{NameIndex, RubyRule};
use ruqoku_core::notation;
use ruqoku_core::project::{ItemId, ItemKind, Place, Project, Template, WritingMode};
use ruqoku_core::timestamp::Timestamp;

mod common;
use common::{DOC_CHARS, NAME_PAGES, add_cast, build_prose, report, times};

fn build_project(dir: &std::path::Path) -> (Project, ItemId, Vec<String>) {
    let root = Project::create(dir, "cast", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
    let mut p = Project::open_unlocked(&root, Lang::Ja).unwrap();
    let ms = p.manifest().manuscript.clone();
    let episode = p.create_item(ItemKind::Text, "長編", Place::LastIn(ms)).unwrap();

    let cast_names = add_cast(&mut p, |i| i % 2 == 0);
    (p, episode, cast_names)
}

fn build_3k_tree(dir: &std::path::Path) -> (Project, Vec<ItemId>, HashMap<ItemId, Vec<Comment>>) {
    let root = Project::create(dir, "tree3k", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
    let mut p = Project::open_unlocked(&root, Lang::Ja).unwrap();
    let ms = p.manifest().manuscript.clone();
    let mut docs = Vec::with_capacity(3000);
    let mut folder = ms.clone();
    for i in 0..3000 {
        if i % 100 == 0 {
            folder = p.create_item(ItemKind::Folder, &format!("第{}部", i / 100 + 1), Place::LastIn(ms.clone())).unwrap();
        }
        let id = p.create_item(ItemKind::Text, &format!("第{}話", i + 1), Place::LastIn(folder.clone())).unwrap();
        docs.push(id);
    }
    p.queue().flush(Duration::from_secs(60)).unwrap();

    let sample_doc = notation::read_document("　古い鍵をポケットにしまった。\n　改札の向こうで振り返った。");
    let ts = Timestamp::parse("2026-12-15T15:00:00Z").unwrap();
    let mut notes_map: HashMap<ItemId, Vec<Comment>> = HashMap::new();
    let mut setup_ids: Vec<String> = Vec::new();
    for (i, id) in docs.iter().enumerate().take(1000) {
        let setup = Comment::with_timestamp(
            &sample_doc,
            Pos::new(0, "　".len())..Pos::new(0, "　古い鍵".len()),
            Kind::FORESHADOWING,
            format!("第{}話の伏線", i + 1),
            ts,
        );
        let target_idx = i / 2;
        let target = if target_idx < setup_ids.len() {
            Target::Note { doc: docs[target_idx].clone(), note: setup_ids[target_idx].clone() }
        } else {
            Target::Document(docs[0].clone())
        };
        setup_ids.push(setup.id.clone());
        let rev = Comment::with_timestamp(
            &sample_doc,
            Pos::new(0, 0)..Pos::new(0, "　古い鍵".len()),
            Kind::REVISION,
            "見直す".into(),
            ts,
        );
        let link = Comment::with_timestamp(
            &sample_doc,
            Pos::new(1, "　".len())..Pos::new(1, "　改札の向こう".len()),
            Kind::Link(target),
            String::new(),
            ts,
        );
        notes_map.insert(id.clone(), vec![setup, rev, link]);
    }
    (p, docs, notes_map)
}

fn main() {
    let dir = tempfile::TempDir::new().unwrap();
    let (project, episode, cast_names) = build_project(dir.path());
    let doc = build_prose(&cast_names, DOC_CHARS);
    let doc_chars: usize = doc.paragraphs().iter().map(|p| p.text.chars().count()).sum();
    let index = NameIndex::build(&project);
    println!(
        "=== ruqoku-core appearances & ruby benchmark ({NAME_PAGES} pages, {} names, {} paras, {} chars) ===",
        index.names().len(),
        doc.len(),
        doc_chars,
    );

    cast_find(&index, &episode, &doc);
    let first_places = review_first(&index, &doc);
    review_every(&index, &doc);
    review_after_applying(&index, &doc, &first_places);
    written_at_the_end(&index, &doc);
    look_up(&index);

    let dir3k = tempfile::TempDir::new().unwrap();
    let (p3k, order3k, notes3k) = build_3k_tree(dir3k.path());
    documents_in_order_walk(&p3k);
    notes_foreshadowing(&order3k, &notes3k);
    notes_arriving(&order3k, &notes3k);
}

fn cast_find(index: &NameIndex, episode: &ItemId, doc: &Document) {
    let cast_warm = Cast::find(index, episode, doc);
    let cast_pages = cast_warm.pages().count();
    let cast_hits: usize = cast_warm.pages().map(|(_, h)| h.len()).sum();
    let cast_samples = times(25, || Cast::find(index, episode, doc));
    report("Cast::find (100k chars, 300 pages)", &cast_samples, &format!("({cast_pages} pages, {cast_hits} hits)"));
}

fn review_first(index: &NameIndex, doc: &Document) -> Vec<RubyPlace> {
    let first_places = name_ruby::review(index, doc, RubyRule::First);
    let review_first_samples = times(25, || name_ruby::review(index, doc, RubyRule::First));
    report(
        "name_ruby::review First (100k, bare)",
        &review_first_samples,
        &format!("({} places)", first_places.len()),
    );
    first_places
}

fn review_every(index: &NameIndex, doc: &Document) {
    let every_places = name_ruby::review(index, doc, RubyRule::Every);
    let review_every_samples = times(25, || name_ruby::review(index, doc, RubyRule::Every));
    report(
        "name_ruby::review Every (100k, bare)",
        &review_every_samples,
        &format!("({} places)", every_places.len()),
    );
}

fn review_after_applying(index: &NameIndex, doc: &Document, first_places: &[RubyPlace]) {
    let mut applied_doc = doc.clone();
    let given = name_ruby::apply(&mut applied_doc, first_places);
    let review_after_samples = times(25, || name_ruby::review(index, &applied_doc, RubyRule::First));
    report(
        "name_ruby::review First (100k, applied)",
        &review_after_samples,
        &format!("(applied {given}, remaining {})", name_ruby::review(index, &applied_doc, RubyRule::First).len()),
    );
}

fn written_at_the_end(index: &NameIndex, doc: &Document) {
    let ruby_name = index.names().iter().find(|n| n.canonical_ruby().is_some()).unwrap();
    let end_pos = Pos::new(doc.len() - 1, doc.para(doc.len() - 1).text.len());
    let written_samples = times(25, || name_ruby::written(index, doc, end_pos, ruby_name, RubyRule::First));
    report("name_ruby::written First (at end of 100k)", &written_samples, "");
}

fn look_up(index: &NameIndex) {
    let queries = ["あ", "さ", "たか", "そら", "みお", "えき", "蒼井", "メロス"];
    let lookup_samples = times(200, || queries.iter().map(|q| index.look_up(q).len()).sum::<usize>());
    report("NameIndex::look_up (8 queries, 600 names)", &lookup_samples, "");
}

fn documents_in_order_walk(p3k: &Project) {
    let walk_samples = times(100, || p3k.documents_in_order().collect::<Vec<_>>());
    report("documents_in_order walk (3,000 docs)", &walk_samples, "");
}

fn notes_foreshadowing(order3k: &[ItemId], notes3k: &HashMap<ItemId, Vec<Comment>>) {
    let notes_samples = times(100, || {
        let notes = Notes::new(order3k, |id| notes3k.get(id).map(Vec::as_slice));
        let found = notes.foreshadowing();
        (notes, found)
    });
    report("Notes::new + foreshadowing (3k docs, 1k noted)", &notes_samples, "");
}

fn notes_arriving(order3k: &[ItemId], notes3k: &HashMap<ItemId, Vec<Comment>>) {
    let target_doc = &order3k[0];
    let arriving_samples = times(100, || {
        let notes = Notes::new(order3k, |id| notes3k.get(id).map(Vec::as_slice));
        let found: Vec<_> = notes.links().filter(|tie| tie.to == target_doc).collect();
        (notes, found)
    });
    report("Notes::new + arriving (3k docs, 1k noted)", &arriving_samples, "");
}
