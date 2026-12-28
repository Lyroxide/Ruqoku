#![allow(clippy::print_stdout, reason = "a benchmark reports its timings")]

use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ruqoku_core::doc::{Document, ExplicitMark, Paragraph, Pos};
use ruqoku_core::edit;
use ruqoku_core::font::FamilyId;
use ruqoku_core::notation;
use ruqoku_core::project::WritingMode;
use ruqoku_core::settings::Tcy;
use ruqoku_core::text::Strictness;
use ruqoku_text::{Engine, FontRegistry, Style};

const VISIBLE_LINES: usize = 40;

const SENTENCES: [&str; 6] = [
    "吾輩は猫である。",
    "名前はまだ無い。",
    "どこで｜生《うま》れたかとんと｜見当《けんとう》がつかぬ。",
    "何でも薄暗いじめじめした所でニャーニャー泣いていた事だけは記憶している。",
    "「《《ここ》》で始めて人間というものを見た」と彼は言った。",
    "しかもあとで聞くとそれは書生という人間中で一番獰悪な種族であったそうだ。",
];

fn manuscript(chars: usize, per_paragraph: usize) -> String {
    let mut out = String::new();
    let (mut total, mut para) = (0, 0);
    for s in SENTENCES.iter().cycle() {
        if total >= chars {
            break;
        }
        if para >= per_paragraph {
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

fn style(e: &Engine, mode: WritingMode) -> Style {
    Style {
        mode,
        chain: e.fonts.chain(&FamilyId::Bundled("noto-serif-jp".into()), 400),
        size: 18.0,
        pitch: 32.0,
        letter_spacing: 0.0,
        line_length: 40.0 * 18.0,
        strictness: Strictness::Strict,
        hanging: true,
        tcy: Tcy::TwoDigits,
        standard_mark: ExplicitMark::SesameFilled,
    }
}

fn layout_visible(e: &Engine, doc: &Document, st: &Style) -> usize {
    let mut lines = 0;
    for p in doc.paragraphs() {
        lines += e.layout(p, st).line_count();
        if lines >= VISIBLE_LINES {
            break;
        }
    }
    lines
}

struct Measure {
    name: String,
    p95_budget: Duration,
    max_ceiling: Option<Duration>,
    samples: Vec<Duration>,
}

impl Measure {
    fn quantile(&self, q: f64) -> Duration {
        let mut s = self.samples.clone();
        s.sort();
        s[((s.len() - 1) as f64 * q).round() as usize]
    }
}

fn measure(name: impl Into<String>, budget_ms: u64, runs: usize, mut f: impl FnMut()) -> Measure {
    f();
    let samples = (0..runs)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed()
        })
        .collect();
    Measure { name: name.into(), p95_budget: Duration::from_millis(budget_ms), max_ceiling: None, samples }
}

fn key_press(name: impl Into<String>, runs: usize, f: impl FnMut()) -> Measure {
    Measure { max_ceiling: Some(Duration::from_millis(33)), ..measure(name, 16, runs, f) }
}

fn main() -> ExitCode {
    let fonts = Arc::new(FontRegistry::bundled().expect("run scripts/fetch-fonts.sh first"));
    let mut results = Vec::new();

    for mode in [WritingMode::Vertical, WritingMode::Horizontal] {
        let m = if mode == WritingMode::Vertical { "vertical" } else { "horizontal" };

        let e = Engine::new(fonts.clone());
        let st = style(&e, mode);
        let long = notation::read_paragraph(&manuscript(20_000, usize::MAX));
        let initial = Arc::new(e.layout(&long, &st));
        for (at, place) in [(0.0, "start"), (0.5, "middle"), (1.0, "end")] {
            let mut doc = Document::from_paragraphs(vec![long.clone()]);
            let off = ruqoku_core::text::floor_boundary(&long.text, (long.text.len() as f64 * at) as usize);
            let mut caret = Pos::new(0, off);
            let mut layout = initial.clone();
            let mut i = 0;
            results.push(key_press(format!("{m}: type in a 20,000-character paragraph, {place}"), 40, || {
                let c = ["あ", "い", "う"][i % 3];
                i += 1;
                let was = doc.para_arc(0).clone();
                caret = edit::insert_text(&mut doc, caret..caret, c).replaced.inserted_end;
                layout = Arc::new(e.relayout(doc.para(0), &st, &was, layout.clone()));
            }));
        }

        let doc = notation::read_document(&manuscript(20_000, 200));
        let mut para: Paragraph = doc.para(doc.len() / 2).clone();
        e.layout(&para, &st);
        results.push(key_press(format!("{m}: type in a paragraph of 200 characters"), 100, || {
            let mid = ruqoku_core::text::floor_boundary(&para.text, para.text.len() / 2);
            para.text.insert_str(mid, "あ");
            para.spans.clear();
            e.layout(&para, &st);
        }));

        results.push(measure(format!("{m}: first layout of the visible lines, cold caches"), 50, 10, || {
            let cold = Engine::new(fonts.clone());
            assert!(layout_visible(&cold, &doc, &st) >= VISIBLE_LINES);
        }));

        let text = manuscript(20_000, 200);
        results.push(measure(format!("{m}: open a 20,000-character document"), 100, 10, || {
            let doc = notation::read_document(&text);
            layout_visible(&e, &doc, &st);
        }));

        let other = if mode == WritingMode::Vertical { WritingMode::Horizontal } else { WritingMode::Vertical };
        results.push(measure(format!("{m}: switch to {other:?}, whole 20,000-character document"), 150, 5, || {
            let cold = Engine::new(fonts.clone());
            let st = style(&cold, other);
            for p in doc.paragraphs() {
                cold.layout(p, &st);
            }
        }));
    }

    let mut over = 0;
    println!("{:<72} {:>9} {:>9} {:>9}  {:>8}", "Performance budget", "median", "p95", "max", "budget");
    for r in &results {
        let (p95, max) = (r.quantile(0.95), r.quantile(1.0));
        let ok = p95 <= r.p95_budget && r.max_ceiling.is_none_or(|c| max <= c);
        over += usize::from(!ok);
        let ms = |d: Duration| format!("{:.2} ms", d.as_secs_f64() * 1000.0);
        println!(
            "{:<72} {:>9} {:>9} {:>9}  {:>5} ms{}",
            r.name,
            ms(r.quantile(0.5)),
            ms(p95),
            ms(max),
            r.p95_budget.as_millis(),
            if ok { "" } else { "  OVER" }
        );
    }
    if over > 0 {
        println!("{over} measure(s) over budget");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
