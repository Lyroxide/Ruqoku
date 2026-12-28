#![allow(clippy::print_stdout, reason = "a benchmark reports its timings")]

use std::hint::black_box;
use std::time::Instant;

use ruqoku_core::doc::Document;
use ruqoku_core::i18n::Lang;
use ruqoku_core::names::NameIndex;
use ruqoku_core::project::{ItemKind, Place, Project, Template, WritingMode};

mod common;
use common::{DOC_CHARS, NAME_PAGES, add_cast, build_prose, quantiles, report, times};

const MANUSCRIPT_ITEMS: usize = 500;

fn build_project(dir: &std::path::Path) -> (Project, Vec<String>) {
    let root = Project::create(dir, "cast", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
    let mut p = Project::open_unlocked(&root, Lang::Ja).unwrap();
    let ms = p.manifest().manuscript.clone();
    let mut chapter = ms.clone();
    for i in 0..MANUSCRIPT_ITEMS {
        if i % 25 == 0 {
            let name = format!("第{}部", i / 25 + 1);
            chapter = p.create_item(ItemKind::Folder, &name, Place::LastIn(ms.clone())).unwrap();
        }
        p.create_item(ItemKind::Text, &format!("第{}話", i + 1), Place::LastIn(chapter.clone())).unwrap();
    }

    let cast_names = add_cast(&mut p, |_| false);
    (p, cast_names)
}

fn main() {
    let dir = tempfile::TempDir::new().unwrap();
    let (project, cast_names) = build_project(dir.path());
    let doc = build_prose(&cast_names, DOC_CHARS);
    let doc_chars: usize = doc.paragraphs().iter().map(|p| p.text.chars().count()).sum();
    let index = NameIndex::build(&project);
    println!(
        "=== ruqoku-core names benchmark ({NAME_PAGES} name pages, {} names, {} manuscript items, {} paras, {} chars) ===",
        index.names().len(),
        MANUSCRIPT_ITEMS,
        doc.len(),
        doc_chars,
    );

    index_build(&project);
    unchanged_rebuild(&index, &project);
    find_in_document(&index, &doc);
    find_in_viewport(&index, &doc);
    let long_para: String = doc.paragraphs().iter().take(1000).map(|p| p.text.as_str()).collect();
    find_in_long_paragraph(&index, &long_para);
    find_with_no_matches(&index, doc.len());
    word_boundaries_in_document(&doc);
    word_boundaries_in_long_paragraph(&long_para);
    lookup_by_reading(&index);
}

fn index_build(project: &Project) {
    black_box(NameIndex::build(project));
    let build_samples = times(25, || NameIndex::build(project));
    report("NameIndex::build (300 pages, ~600 names)", &build_samples, "");
}

fn unchanged_rebuild(index: &NameIndex, project: &Project) {
    let unchanged_samples: Vec<_> = (0..50)
        .map(|_| {
            let t = Instant::now();
            let r = index.rebuild_if_changed(project);
            let dt = t.elapsed();
            assert!(r.is_none());
            dt
        })
        .collect();
    report("NameIndex::rebuild_if_changed (unchanged)", &unchanged_samples, "");
}

fn find_in_document(index: &NameIndex, doc: &Document) {
    let find = || doc.paragraphs().iter().map(|p| index.find(&p.text).len()).sum::<usize>();
    let hits = black_box(find());
    let find_doc_samples = times(25, find);
    let [_, median, ..] = quantiles(&find_doc_samples);
    let per_para_us = median.as_secs_f64() * 1e6 / doc.len() as f64;
    report(
        "NameIndex::find (100k chars, all paras)",
        &find_doc_samples,
        &format!("({hits} hits, {per_para_us:.2} us/para)"),
    );
}

fn find_in_viewport(index: &NameIndex, doc: &Document) {
    let screen = &doc.paragraphs()[..30.min(doc.len())];
    let screen_samples = times(200, || screen.iter().map(|p| index.find(&p.text).len()).sum::<usize>());
    report("NameIndex::find (30-para viewport)", &screen_samples, "");
}

fn find_in_long_paragraph(index: &NameIndex, long_para: &str) {
    let long_hits = index.find(long_para).len();
    let long_samples = times(15, || index.find(long_para).len());
    report(
        &format!("NameIndex::find (1 para, {} chars)", long_para.chars().count()),
        &long_samples,
        &format!("({long_hits} hits)"),
    );
}

fn find_with_no_matches(index: &NameIndex, paras: usize) {
    let plain_paras: Vec<String> =
        (0..paras).map(|_| "　雨上がりの石畳を歩きながら、遠い鐘の音に耳を澄ませていた。".to_string()).collect();
    let no_hit_samples = times(25, || plain_paras.iter().map(|p| index.find(p).len()).sum::<usize>());
    report("NameIndex::find (100k chars, 0 matches)", &no_hit_samples, "");
}

fn word_boundaries_in_document(doc: &Document) {
    let wb_samples =
        times(10, || doc.paragraphs().iter().map(|p| ruqoku_core::text::word_boundaries(&p.text).len()).sum::<usize>());
    report("text::word_boundaries (100k chars, all)", &wb_samples, "");
}

fn word_boundaries_in_long_paragraph(long_para: &str) {
    let wb_long_samples = times(10, || ruqoku_core::text::word_boundaries(long_para).len());
    report(&format!("text::word_boundaries (1 para, {} chars)", long_para.chars().count()), &wb_long_samples, "");
}

fn lookup_by_reading(index: &NameIndex) {
    let prefixes = ["あ", "さ", "たか", "そら", "みお", "えき", "めろ", "ん"];
    let reading_samples = times(200, || prefixes.iter().map(|q| index.by_reading(q).count()).sum::<usize>());
    report("NameIndex::by_reading (8 queries)", &reading_samples, "");
}
