#![allow(clippy::print_stdout, reason = "a benchmark reports its timings")]

use std::process::ExitCode;
use std::time::{Duration, Instant};

use ruqoku_core::compare;
use ruqoku_core::doc::Document;
use ruqoku_core::notation;

const PARTICLES_AND_ENDINGS: &str = "は が を に の で と も へ から まで より した して している していた だった \
                                     である ではない になった という のような かもしれない なかった られた させた 、 だけ \
                                     ながら について ばかり のに";

const PARAGRAPHS_BEFORE_A_BLANK_LINE: usize = 3;

struct Prose(u64);

impl Prose {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % n
    }

    fn word(&mut self) -> String {
        let kanji: String =
            (0..1 + self.below(3)).filter_map(|_| char::from_u32(0x4E00 + self.below(3000) as u32)).collect();
        match self.below(40) {
            0 => format!("｜{kanji}《よみ》"),
            1 => format!("《《{kanji}》》"),
            _ => kanji,
        }
    }

    fn chunk(&mut self) -> String {
        let follows = PARTICLES_AND_ENDINGS.split(' ');
        let follows = follows.clone().nth(self.below(follows.count())).unwrap_or_default();
        self.word() + follows
    }

    fn sentence(&mut self) -> Vec<String> {
        let mut chunks: Vec<String> = (0..3 + self.below(6)).map(|_| self.chunk()).collect();
        chunks.push(self.word() + "した。");
        chunks
    }

    fn text(&mut self, chars: usize, para_len: usize) -> Text {
        let mut text = Vec::new();
        let mut total = 0;
        while total < chars {
            let want = para_len / 4 + self.below(para_len * 3 / 2);
            let (mut para, mut len) = (Vec::new(), 0);
            while len < want.min(chars - total) {
                let sentence = self.sentence();
                len += notation::read_paragraph(&sentence.concat()).text.chars().count();
                para.push(sentence);
            }
            total += len;
            text.push(para);
            if text.len() % (PARAGRAPHS_BEFORE_A_BLANK_LINE + 1) == PARAGRAPHS_BEFORE_A_BLANK_LINE {
                text.push(Vec::new());
            }
        }
        text
    }
}

type Text = Vec<Vec<Vec<String>>>;

fn document(text: &Text) -> Document {
    let paras: Vec<String> = text.iter().map(|p| p.iter().map(|s| s.concat()).collect()).collect();
    notation::read_document(&paras.join("\n"))
}

fn as_one_paragraph(text: &Text) -> Text {
    vec![text.iter().flatten().cloned().collect()]
}

fn revised(text: &Text, every: usize, prose: &mut Prose) -> Text {
    let (dropped, added_before, cycle) = (every * 2 + 1, every * 4 + 1, every * 6);
    let mut out = Vec::new();
    for (i, para) in text.iter().enumerate() {
        let mut para = para.clone();
        match i % cycle {
            k if k == dropped => continue,
            k if k == added_before => out.push(vec![prose.sentence(), prose.sentence()]),
            _ => {}
        }
        let (word_changed, sentence_rewritten) = (i % every == 0, i % (every * 3) == 0);
        if word_changed && !para.is_empty() {
            let s = prose.below(para.len());
            let c = prose.below(para[s].len());
            para[s][c] = prose.chunk();
            if sentence_rewritten {
                let s = prose.below(para.len());
                para[s] = prose.sentence();
            }
        }
        out.push(para);
    }
    out
}

fn indented(text: &Text) -> Text {
    let indent = |para: &Vec<Vec<String>>| [vec!["　".to_string()]].into_iter().chain(para.iter().cloned()).collect();
    text.iter().map(indent).collect()
}

fn half_rewritten(text: &Text, prose: &mut Prose) -> Text {
    let mut out = text.clone();
    for sentence in out.iter_mut().flat_map(|para| para.iter_mut().skip(1).step_by(2)) {
        *sentence = prose.sentence();
    }
    out
}

fn peak_memory_mb() -> Option<usize> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let kb = status
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))?
        .trim()
        .strip_suffix("kB")?
        .trim()
        .parse::<usize>()
        .ok()?;
    Some(kb / 1024)
}

struct Case {
    name: &'static str,
    old: Document,
    new: Document,
    budget: Duration,
}

fn case(name: &'static str, old: &Text, new: &Text, budget_ms: u64) -> Case {
    Case { name, old: document(old), new: document(new), budget: Duration::from_millis(budget_ms) }
}

fn main() -> ExitCode {
    let mut prose = Prose(1);
    let short = prose.text(20_000, 500);
    let long = prose.text(1_000_000, 500);
    let other = Prose(2).text(1_000_000, 500);
    let other_short = Prose(3).text(20_000, 500);
    let short_as_one = as_one_paragraph(&short);
    let planned_targets = [
        case("20,000 characters, revised", &short, &revised(&short, 4, &mut prose), 100),
        case("the same as one paragraph", &short_as_one, &as_one_paragraph(&revised(&short, 4, &mut prose)), 100),
        case("1,000,000 characters, scattered edits", &long, &revised(&long, 40, &mut prose), 1000),
    ];
    let must_not_take_seconds = [
        case("1,000,000, every paragraph indented", &long, &indented(&long), 3000),
        case("1,000,000, half of every paragraph rewritten", &long, &half_rewritten(&long, &mut prose), 3000),
        case("1,000,000 against another 1,000,000", &long, &other, 3000),
        case("one paragraph of 20,000 against another", &short_as_one, &as_one_paragraph(&other_short), 3000),
    ];
    const RUNS: usize = 5;
    let mut over = 0;
    println!(
        "{:<46} {:>6} {:>6} {:>6} {:>8} {:>10} {:>9} {:>7}",
        "worst of 5", "old", "new", "rows", "changes", "time", "budget", "peak"
    );
    for Case { name, old, new, budget } in planned_targets.iter().chain(&must_not_take_seconds) {
        compare::diff(old, new);
        let mut worst = Duration::ZERO;
        let mut found = (0, 0);
        for _ in 0..RUNS {
            let t = Instant::now();
            let c = compare::diff(old, new);
            worst = worst.max(t.elapsed());
            found = (c.rows().len(), c.changes());
        }
        let ok = worst <= *budget;
        over += usize::from(!ok);
        println!(
            "{:<46} {:>6} {:>6} {:>6} {:>8} {:>7.1} ms {:>6} ms {:>7}{}",
            name,
            old.len(),
            new.len(),
            found.0,
            found.1,
            worst.as_secs_f64() * 1000.0,
            budget.as_millis(),
            peak_memory_mb().map_or("-".to_string(), |mb| format!("{mb} MB")),
            if ok { "" } else { "  OVER" }
        );
    }
    println!("peak: the most memory the bench has held so far, with the texts it compares");
    if over > 0 {
        println!("{over} measure(s) over budget");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
