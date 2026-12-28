#![allow(clippy::print_stdout, reason = "a benchmark reports its timings")]

use std::hint::black_box;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

use ruqoku_core::book::{Block, Book, Chapter, Layout};
use ruqoku_core::doc::ExplicitMark;
use ruqoku_core::font::FamilyId;
use ruqoku_core::i18n::Lang;
use ruqoku_core::project::{ItemId, Project};
use ruqoku_core::settings::Tcy;
use ruqoku_core::text::Strictness;
use ruqoku_core::{docx, epub};
use ruqoku_text::proof::Typesetter;
use ruqoku_text::{Engine, FontRegistry, pdf};

#[path = "../../ruqoku-core/benches/common/system.rs"]
mod system;

fn time<T>(name: &str, runs: usize, mut f: impl FnMut() -> T, size: impl FnOnce(&T) -> String) -> T {
    let before = system::rss_mb().0;
    let mut times = Vec::new();
    let mut last = None;
    for _ in 0..runs {
        drop(last.take());
        let t = Instant::now();
        last = Some(black_box(f()));
        times.push(t.elapsed().as_secs_f64() * 1000.);
    }
    times.sort_by(f64::total_cmp);
    let held = system::rss_mb().0 - before;
    let last = last.expect("at least one run");
    let (p50, max) = (times[runs / 2], times[runs - 1]);
    println!("  {name:<18} p50={p50:>8.1} ms  max={max:>8.1} ms  held={held:>7.1} MB  {}", size(&last));
    last
}

const PRINTABLE_CHARS: usize = 120_000;

fn main() -> ExitCode {
    let root = system::stress_project_path();
    let Ok(project) = Project::open_unlocked(&root, Lang::Ja) else {
        println!("no stress project at {:?}: run scripts/stress-project.py first", root);
        return ExitCode::FAILURE;
    };
    let source = project.body_file(&ItemId::parse("mega_doc_a").unwrap()).read().expect("read mega_doc_a").doc;
    let mut head = Vec::new();
    let mut printable = 0;
    for p in source.paragraphs() {
        let n = p.text.chars().count();
        if printable + n > PRINTABLE_CHARS {
            break;
        }
        printable += n;
        head.push((p, n));
    }
    if printable == 0 {
        println!("mega_doc_a needs a nonempty paragraph within the first {PRINTABLE_CHARS} characters");
        return ExitCode::FAILURE;
    }

    let fonts = Arc::new(FontRegistry::bundled().expect("bundled fonts"));
    let chain = fonts.chain(&FamilyId::Bundled("noto-serif-jp".into()), 400);
    for chars in [120_000, 1_200_000] {
        let mut chapters = Vec::new();
        let (mut blocks, mut in_chapter, mut total) = (Vec::new(), 0, 0);
        for &(p, n) in head.iter().cycle() {
            blocks.push(Block::Text(p.clone()));
            (in_chapter, total) = (in_chapter + n, total + n);
            if in_chapter >= 6_000 || total >= chars {
                let title = format!("第{}話", chapters.len() + 1);
                chapters.push(Chapter { title, blocks: std::mem::take(&mut blocks) });
                in_chapter = 0;
            }
            if total >= chars {
                break;
            }
        }
        println!("{total} characters in {} chapters", chapters.len());
        let book = Book {
            identifier: "urn:uuid:00000000-0000-4000-8000-000000000000".into(),
            number: None,
            title: "長い話".into(),
            author: "作者".into(),
            chapters,
            tcy: Tcy::TwoDigits,
            standard_mark: ExplicitMark::SesameFilled,
            cover: None,
        };
        let engine = Arc::new(Engine::new(fonts.clone()));
        let setter = Typesetter { engine, chain: chain.clone(), strictness: Strictness::Strict, hanging: true };
        let paper = Layout::Bunko.paper();
        let runs = if chars > 1_000_000 { 3 } else { 7 };
        let paginate = || setter.paginate(&book, paper).expect("pages");
        let proof = time("pages", runs, paginate, |p| {
            format!("{} pages, {} glyphs", p.pages.len(), p.pages.iter().map(|p| p.glyphs.len()).sum::<usize>())
        });
        let bytes = |b: &Vec<u8>| format!("{} bytes", b.len());
        time("pdf", runs, || pdf::encode(&proof).expect("PDF"), bytes);
        time("epub", runs, || epub::encode(&book).expect("EPUB"), bytes);
        time("docx", runs, || docx::encode(&book, paper, false).expect("DOCX"), bytes);
    }
    ExitCode::SUCCESS
}
