#![allow(clippy::print_stdout, reason = "a benchmark reports its timings")]

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::process::ExitCode;
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use ruqoku_core::i18n::Lang;
use ruqoku_core::notation;
use ruqoku_core::project::{ItemKind, Place, Project, Template, TextKind, WritingMode};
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
    let mut jobs: Vec<TextSource> =
        search::candidates(p, &skip).iter().filter_map(|id| TextSource::new(p, id, &Field::ALL, || None)).collect();
    let mut batches = VecDeque::new();
    while !jobs.is_empty() {
        let rest = jobs.split_off(jobs.len().min(BATCH));
        batches.push_back(std::mem::replace(&mut jobs, rest));
    }
    let queue = Mutex::new(batches.into_iter().enumerate().collect::<VecDeque<_>>());
    let (tx, rx) = mpsc::channel();
    let (mut first, mut hits) = (None, 0);
    std::thread::scope(|s| {
        for _ in 0..PARALLEL {
            let (tx, queue, m) = (tx.clone(), &queue, &m);
            s.spawn(move || {
                while let Some((k, batch)) = next_batch(queue) {
                    let (found, failed) = search::search_batch(batch, m, &Field::ALL, |_| unreachable!("no web pages"));
                    assert_eq!(failed, 0, "every text reads");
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

fn main() -> ExitCode {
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
        search(&p, q);
        let runs: Vec<_> = (0..RUNS).map(|_| search(&p, q)).collect();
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
