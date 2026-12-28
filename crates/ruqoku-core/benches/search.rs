#![allow(clippy::print_stdout, reason = "a benchmark reports its timings")]

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::process::ExitCode;
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use ruqoku_core::i18n::Lang;
use ruqoku_core::notation;
use ruqoku_core::project::{ItemId, ItemKind, PageTextCache, Place, Project, Template, TextKind, WritingMode};
use ruqoku_core::search::{self, BATCH, Field, Matcher, PARALLEL, Query, QueryOptions, TextSource};

const CHARS: usize = 1_000_000;
const ITEMS: usize = 2_000;
const PER_FOLDER: usize = 20;

const SENTENCES: [&str; 6] = [
    "吾輩は猫である。",
    "名前はまだ無い。",
    "どこで｜生《うま》れたかとんと｜見当《けんとう》がつかぬ。",
    "何でも薄暗いじめじめした所でニャーニャー泣いていた事だけは記憶している。",
    "「《《ここ》》で始めて人間というものを見た」と彼は言った。",
    "しかもあとで聞くとそれは書生という人間中で一番獰悪な種族であったそうだ。",
];

fn manuscript(chars: usize, from: usize) -> String {
    let mut out = String::new();
    let (mut total, mut para) = (0, 0);
    for s in SENTENCES.iter().cycle().skip(from) {
        if total >= chars {
            break;
        }
        if para >= 200 {
            out.push('\n');
            para = 0;
        }
        let n = notation::read_paragraph(s).text.chars().count();
        out.push_str(s);
        total += n;
        para += n;
    }
    out
}

fn project(dir: &std::path::Path) -> Project {
    let root = Project::create(dir, "bench", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
    let mut p = Project::open_unlocked(&root, Lang::Ja).unwrap();
    let ms = p.manifest().manuscript.clone();
    let mut folder = ms.clone();
    for i in 0..ITEMS {
        if i % PER_FOLDER == 0 {
            let title = format!("第{}章", i / PER_FOLDER + 1);
            folder = p.create_item(ItemKind::Folder, &title, Place::LastIn(ms.clone())).unwrap();
        }
        let id = p.create_item(ItemKind::Text, &format!("{}", i + 1), Place::LastIn(folder.clone())).unwrap();
        let mut text = manuscript(CHARS / ITEMS, i);
        if i == ITEMS - 1 {
            text.push_str("\n鳩時計が鳴った。");
        }
        p.save_text(&id, notation::read_document(&text), Vec::new());
        p.save_plain(&id, TextKind::Synopsis, "猫が人間を観察する。");
    }
    p.queue().flush(Duration::from_secs(60)).unwrap();
    p
}

fn next_batch(queue: &Mutex<VecDeque<(usize, Vec<TextSource>)>>) -> Option<(usize, Vec<TextSource>)> {
    queue.lock().unwrap().pop_front()
}

fn search(p: &Project, query: &Query) -> (Option<Duration>, Duration, usize) {
    let start = Instant::now();
    let m = Matcher::new(query).unwrap();
    let skip = HashSet::from([p.manifest().trash.clone()]);
    let mut jobs: VecDeque<TextSource> =
        search::candidates(p, &skip).iter().filter_map(|id| TextSource::new(p, id, &Field::ALL, || None)).collect();
    let mut batches = VecDeque::new();
    while !jobs.is_empty() {
        batches.push_back(jobs.drain(..jobs.len().min(BATCH)).collect());
    }
    let queue = Mutex::new(batches.into_iter().enumerate().collect::<VecDeque<_>>());
    let (tx, rx) = mpsc::channel();
    let (mut first, mut hits) = (None, 0);
    let pages = PageTextCache::new(|_| unreachable!("no web pages"));
    std::thread::scope(|s| {
        for _ in 0..PARALLEL {
            let (tx, queue, m, pages) = (tx.clone(), &queue, &m, &pages);
            s.spawn(move || {
                while let Some((k, batch)) = next_batch(queue) {
                    let (found, failed) = search::search_batch_limited(batch, m, &Field::ALL, pages, usize::MAX);
                    assert!(failed.is_empty(), "every text reads");
                    tx.send((k, found.iter().map(|r| r.hits.len()).sum::<usize>())).unwrap();
                }
            });
        }
        drop(tx);
        let (mut done, mut next) = (BTreeMap::new(), 0);
        for (k, n) in rx {
            done.insert(k, n);
            while let Some(n) = done.remove(&next) {
                next += 1;
                hits += n;
                if first.is_none() && hits > 0 {
                    first = Some(start.elapsed());
                }
            }
        }
    });
    (first, start.elapsed(), hits)
}

// RUQOKU_STRESS_PROJECT points to the project made by scripts/stress-project.py.
// RUQOKU_SEARCH_CASE selects one case (e.g. for peak RSS) or "verify" to
// compare the shortcut paths against ordinary, fully parsed documents.
fn stress(p: &Project) {
    let filter = std::env::var("RUQOKU_SEARCH_CASE").ok();
    let ids = search::candidates(p, &HashSet::from([p.manifest().trash.clone()]));
    println!("{} items outside the roots and trash", ids.len());
    if filter.as_deref() == Some("verify") {
        return verify(p, &ids);
    }
    let mut ran = false;
    let mut run = |name: &str, f: &dyn Fn() -> usize| {
        if filter.as_deref().is_some_and(|s| s != name) {
            return;
        }
        ran = true;
        let hits = f();
        let mut samples = [Duration::ZERO; 5];
        for dt in &mut samples {
            let t = Instant::now();
            assert_eq!(std::hint::black_box(f()), hits);
            *dt = t.elapsed();
        }
        samples.sort();
        let ms = |i: usize| samples[i].as_secs_f64() * 1_000.0;
        println!("{name:<18} {hits:>8} hits  p50={:.2} ms  range={:.2}..{:.2} ms", ms(2), ms(0), ms(4));
    };
    run("project", &|| search(p, &Query::new("東京")).2);
    run("project-miss", &|| search(p, &Query::new("未登場の語句")).2);
    run("dense-batch", &|| {
        let matcher = Matcher::new(&Query::new("の")).unwrap();
        let jobs = ids.iter().take(BATCH).filter_map(|id| TextSource::new(p, id, &Field::ALL, || None)).collect();
        let pages = PageTextCache::new(|_| unreachable!("no web pages"));
        let (found, failed) = search::search_batch_limited(jobs, &matcher, &Field::ALL, &pages, 10_001);
        assert!(failed.is_empty());
        found.iter().map(|r| r.hits.len()).sum::<usize>()
    });
    for (name, text) in [("quick-open", "東京"), ("quick-latin", "Peter"), ("quick-kana", "さようなら")] {
        run(name, &|| {
            let mut q = Query::literal(text);
            q.opts.fold_kana = true;
            let matcher = Matcher::new(&q).unwrap();
            let mut count = 0;
            for id in ids.iter().filter(|id| p.is_document(id)) {
                let source = TextSource::new(p, id, &[Field::Text], || None).unwrap();
                let item = source.matching_lines(&matcher, 12, 200 - count).unwrap();
                count += std::hint::black_box(item.hits).len();
                if count == 200 {
                    break;
                }
            }
            count
        });
    }
    let titles = std::cell::LazyCell::new(|| ids.iter().filter_map(|id| p.item(id)).collect::<Vec<_>>());
    run("titles", &|| std::hint::black_box(ruqoku_core::fuzzy::rank("第", &titles, |it| &it.title)).len());
    let doc = std::cell::LazyCell::new(|| p.body_file(&ItemId::parse("mega_doc_a").unwrap()).read().unwrap().doc);
    for (name, text) in [("folded", "とうきょう"), ("multiline", r"。\n　")] {
        let mut q = Query::new(text);
        q.opts.fold_kana = true;
        let matcher = Matcher::new(&q).unwrap();
        run(name, &|| std::hint::black_box(matcher.document_matches(&doc)).len());
    }
    assert!(ran, "unknown RUQOKU_SEARCH_CASE: {filter:?}");
}

fn verify(p: &Project, ids: &[ItemId]) {
    let pages = PageTextCache::new(|_| unreachable!("no web pages"));
    let folded = QueryOptions { fold_kana: true, ..Default::default() };
    let queries = [
        Query::new("東京"),
        Query::new("の"),
        Query::new(r"。\n　"),
        Query { text: "きょう".into(), opts: QueryOptions { include_ruby: true, ..folded } },
        Query { text: "「[^」]+」".into(), opts: QueryOptions { regex: true, ..Default::default() } },
        Query { text: "Peter".into(), opts: folded },
        Query { text: "さようなら".into(), opts: folded },
    ]
    .map(|q| Matcher::new(&q).unwrap());
    let mut count = 0;
    for id in ids {
        let source = || TextSource::new(p, id, &Field::ALL, || None).unwrap();
        let (item, failed) = source().read();
        assert!(!failed);
        for m in &queries {
            let mut expected = search::search_item(m, &item.texts(), &Field::ALL);
            expected.truncate(10_001);
            let (found, failed) = source().search_limited(m, &Field::ALL, &pages, 10_001);
            assert!(!failed && found.id == *id && found.hits == expected, "{id:?}: {m:?}");
            count += expected.len();
        }
        if let Some(d) = item.body {
            let open = TextSource::new(p, id, &[Field::Text], || Some(d)).unwrap();
            let expected = open.matching_lines(&queries[0], 12, 200).unwrap();
            assert_eq!(source().matching_lines(&queries[0], 12, 200).unwrap(), expected);
        }
    }
    assert!(count > 0);
    println!("{count} hits agree, including positions, readings, highlights and excerpts");
}

fn main() -> ExitCode {
    if let Some(root) = std::env::var_os("RUQOKU_STRESS_PROJECT") {
        let p = Project::open_unlocked(std::path::Path::new(&root), Lang::Ja).unwrap();
        stress(&p);
        return ExitCode::SUCCESS;
    }
    let dir = tempfile::TempDir::new().unwrap();
    let t = Instant::now();
    let p = project(dir.path());
    println!("A project of {ITEMS} documents and {CHARS} characters, written in {:.1} s", t.elapsed().as_secs_f64());
    let kana_ruby = QueryOptions { fold_kana: true, include_ruby: true, ..QueryOptions::default() };
    let regex = QueryOptions { regex: true, ..QueryOptions::default() };
    let queries = [
        ("a frequent word", Query::new("人間")),
        ("only in the last document", Query::new("鳩時計")),
        ("no match", Query::new("犬小屋")),
        ("fold kana, include ruby", Query { text: "うま".into(), opts: kana_ruby }),
        ("a regular expression", Query { text: "「[^」]*」".into(), opts: regex }),
    ];
    const RUNS: usize = 5;
    let (first_budget, done_budget) = (Duration::from_millis(100), Duration::from_millis(500));
    let mut over = 0;
    println!("{:<30} {:>8} {:>12} {:>12}  {:>14}", "search, worst of 5", "matches", "first", "complete", "budget");
    for (name, q) in &queries {
        let (_, _, expected) = search(&p, q);
        let runs: Vec<_> = (0..RUNS).map(|_| search(&p, q)).collect();
        assert!(runs.iter().all(|r| r.2 == expected), "{name}: hit count changed");
        let first = runs.iter().filter_map(|r| r.0).max();
        let done = runs.iter().map(|r| r.1).max().unwrap();
        let ok = first.is_none_or(|f| f <= first_budget) && done <= done_budget;
        over += usize::from(!ok);
        let ms = |d: Duration| format!("{:.1} ms", d.as_secs_f64() * 1000.0);
        println!(
            "{:<30} {:>8} {:>12} {:>12}  {:>14}{}",
            name,
            runs[0].2,
            first.map_or("-".to_string(), ms),
            ms(done),
            "100 / 500 ms",
            if ok { "" } else { "  OVER" }
        );
    }
    if over > 0 {
        println!("{over} measure(s) over budget");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
