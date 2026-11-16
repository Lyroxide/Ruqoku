//! SR-7 (§20.11): project search over a one-million-character project
//! returns its first results within 100 ms and completes within 500 ms.
//!
//! This measures the work the Search tab does off the UI thread
//! (`ruqoku-ui`'s `SearchPanel`): every item outside the trash, in tree
//! order and in batches of 32, read from its files and searched in every
//! field, with up to four batches at once, delivered in tree order. "First
//! results" is when the first match is delivered. The run fails when a
//! measure is over budget:
//!
//! ```text
//! cargo bench -p ruqoku-core --bench search
//! ```
//!
//! The project is written once to a temporary folder, so the files are in
//! the operating system's cache, as they are in a project being worked on.

#![allow(clippy::print_stdout, reason = "a benchmark reports its timings")]
#![allow(clippy::exit, reason = "the exit code reports a missed budget; nothing is pending")]

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use ruqoku_core::i18n::Lang;
use ruqoku_core::notation;
use ruqoku_core::project::{BodyFile, ItemKind, Place, PlainFile, Project, Template, TextKind, WritingMode};
use ruqoku_core::search::{self, Field, ItemTexts, Matcher, Query};

const CHARS: usize = 1_000_000;
const ITEMS: usize = 2_000;
const PER_FOLDER: usize = 20;
/// As the Search tab.
const BATCH: usize = 32;
const PARALLEL: usize = 4;

const SENTENCES: [&str; 6] = [
    "吾輩は猫である。",
    "名前はまだ無い。",
    "どこで｜生《うま》れたかとんと｜見当《けんとう》がつかぬ。",
    "何でも薄暗いじめじめした所でニャーニャー泣いていた事だけは記憶している。",
    "「《《ここ》》で始めて人間というものを見た」と彼は言った。",
    "しかもあとで聞くとそれは書生という人間中で一番獰悪な種族であったそうだ。",
];

/// Text in notation of about `chars` characters, in paragraphs of about
/// 200, starting at sentence `from`.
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

/// A project of [`ITEMS`] documents holding [`CHARS`] characters, in
/// folders of [`PER_FOLDER`], each with a short synopsis. The last one
/// ends with 鳩時計, found nowhere else.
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

/// What the UI thread hands the background for one item.
struct Job {
    title: String,
    body: Option<BodyFile>,
    synopsis: PlainFile,
    notes: PlainFile,
}

fn search_batch(m: &Matcher, batch: Vec<Job>) -> usize {
    let mut hits = 0;
    for j in batch {
        let body = j.body.map(|f| f.read().unwrap().doc);
        let (synopsis, notes) = (j.synopsis.read().unwrap(), j.notes.read().unwrap());
        let texts = ItemTexts {
            title: &j.title,
            body: body.as_ref(),
            synopsis: &synopsis,
            notes: &notes,
            keywords: Vec::new(),
        };
        hits += search::search_item(m, &texts, &Field::ALL).len();
    }
    hits
}

/// One search as the Search tab runs it: when the first match is
/// delivered, if any, when the search is done, and the matches found.
fn search(p: &Project, query: &Query) -> (Option<Duration>, Duration, usize) {
    let start = Instant::now();
    let m = Matcher::new(query).unwrap();
    let trash = p.manifest().trash.clone();
    let mut jobs: Vec<Job> = Vec::new();
    for root in p.roots().into_iter().filter(|r| *r != trash) {
        for id in p.subtree(&root).into_iter().skip(1) {
            jobs.push(Job {
                title: p.item(&id).unwrap().title.clone(),
                body: p.is_document(&id).then(|| p.body_file(&id)),
                synopsis: p.plain_file(&id, TextKind::Synopsis),
                notes: p.plain_file(&id, TextKind::Notes),
            });
        }
    }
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
                loop {
                    // Not in the loop's head, which would hold the lock for the whole batch.
                    let Some((k, batch)) = queue.lock().unwrap().pop_front() else { break };
                    tx.send((k, search_batch(m, batch))).unwrap();
                }
            });
        }
        drop(tx);
        // Delivered in tree order.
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

fn main() {
    let dir = tempfile::TempDir::new().unwrap();
    let t = Instant::now();
    let p = project(dir.path());
    println!("A project of {ITEMS} documents and {CHARS} characters, written in {:.1} s", t.elapsed().as_secs_f64());
    let queries = [
        ("a frequent word", Query::new("人間")),
        ("only in the last document", Query::new("鳩時計")),
        ("no match", Query::new("犬小屋")),
        ("fold kana, include ruby", Query { fold_kana: true, include_ruby: true, ..Query::new("うま") }),
        ("a regular expression", Query { regex: true, ..Query::new("「[^」]*」") }),
    ];
    const RUNS: usize = 5;
    let (first_budget, done_budget) = (Duration::from_millis(100), Duration::from_millis(500));
    let mut over = 0;
    println!("{:<30} {:>8} {:>12} {:>12}  {:>14}", "SR-7, worst of 5", "matches", "first", "complete", "budget");
    for (name, q) in &queries {
        search(&p, q); // Code paged in, as in a running application.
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
        std::process::exit(1);
    }
}
