#![allow(clippy::print_stdout, reason = "a benchmark reports its timings")]
//! Makes a book of the longest documents of a stress project the way the export dialog does, and
//! times each format. RUQOKU_STRESS_PROJECT points to the project made by scripts/stress-project.py.

use std::hint::black_box;
use std::path::PathBuf;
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
use ruqoku_core::{docx, epub, notation};
use ruqoku_text::proof::Typesetter;
use ruqoku_text::{Engine, FontRegistry, pdf};

fn rss_mb() -> f64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let kb = status.lines().find_map(|l| l.strip_prefix("VmRSS:")?.split_whitespace().next()?.parse::<f64>().ok());
    kb.unwrap_or(0.) / 1024.
}

fn time<T>(name: &str, runs: usize, mut f: impl FnMut() -> T, size: impl Fn(&T) -> String) {
    let before = rss_mb();
    let mut times = Vec::new();
    let mut last = None;
    for _ in 0..runs {
        drop(last.take());
        let t = Instant::now();
        last = Some(black_box(f()));
        times.push(t.elapsed().as_secs_f64() * 1000.);
    }
    times.sort_by(f64::total_cmp);
    let held = rss_mb() - before;
    let size = last.as_ref().map(size).unwrap_or_default();
    println!("  {name:<18} p50={:>8.1} ms  max={:>8.1} ms  held={held:>7.1} MB  {size}", times[runs / 2], times[runs - 1]);
}

fn main() -> ExitCode {
    let root = std::env::var_os("RUQOKU_STRESS_PROJECT").map(PathBuf::from).unwrap_or_default();
    let Ok(project) = Project::open_unlocked(&root, Lang::Ja) else {
        println!("no stress project at {:?}: run scripts/stress-project.py first", root);
        return ExitCode::FAILURE;
    };
    let fonts = Arc::new(FontRegistry::bundled().expect("bundled fonts"));
    let chain = fonts.chain(&FamilyId::Bundled("noto-serif-jp".into()), None, 400);
    let read = |id: &str| std::fs::read_to_string(project.text_path(&ItemId::parse(id).unwrap())).expect("a text");
    let source = notation::read_document(&read("mega_doc_a"));
    // Later parts of the document use characters no bundled font has, and those can't be printed.
    let mut printable = 0;
    let head = source.paragraphs().iter().take_while(|p| {
        printable += p.text.chars().count();
        printable <= 120_000
    });
    let head: Vec<_> = head.collect();
    for chars in [120_000, 1_200_000] {
        let mut chapters = Vec::new();
        let (mut blocks, mut in_chapter, mut total) = (Vec::new(), 0, 0);
        for &p in head.iter().cycle() {
            let n = p.text.chars().count();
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
        let bytes = |b: &std::io::Result<Vec<u8>>| format!("{} bytes", b.as_ref().expect("encoded").len());
        time("pages", runs, || setter.paginate(&book, paper).expect("pages"), |p| {
            format!("{} pages, {} glyphs", p.pages.len(), p.pages.iter().map(|p| p.glyphs.len()).sum::<usize>())
        });
        let proof = setter.paginate(&book, paper).expect("pages");
        time("pdf", runs, || pdf::encode(&proof), bytes);
        time("epub", runs, || epub::encode(&book), bytes);
        time("docx", runs, || docx::encode(&book, paper, false), bytes);
    }
    ExitCode::SUCCESS
}
