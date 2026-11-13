//! §20.11: the performance budgets that rest on the text engine, measured
//! with the bundled fonts. Each budget is the whole of its row in §20.11, so
//! the engine's share has to come in well under it. The run fails when a
//! measure is over budget, which makes it a regression check:
//!
//! ```text
//! cargo bench -p ruqoku-text --bench budgets
//! ```
//!
//! Painting and the editor's own work are not measured here.

#![allow(clippy::print_stdout, reason = "a benchmark reports its timings")]
#![allow(clippy::exit, reason = "the exit code reports a missed budget; nothing is pending")]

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

/// Lines a window shows, about.
const VISIBLE_LINES: usize = 40;

const SENTENCES: [&str; 6] = [
    "吾輩は猫である。",
    "名前はまだ無い。",
    "どこで｜生《うま》れたかとんと｜見当《けんとう》がつかぬ。",
    "何でも薄暗いじめじめした所でニャーニャー泣いていた事だけは記憶している。",
    "「《《ここ》》で始めて人間というものを見た」と彼は言った。",
    "しかもあとで聞くとそれは書生という人間中で一番獰悪な種族であったそうだ。",
];

/// Text in notation of about `chars` characters, in paragraphs of about
/// `per_paragraph`, with ruby, emphasis and dialogue.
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
        chain: e.fonts.chain(&FamilyId::Bundled("noto-serif-jp".into()), mode, 400),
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

/// Lays out paragraphs from the start until a window's worth of lines is filled.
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
    /// For the 95th percentile.
    budget: Duration,
    /// For every sample, where §20.11 sets one.
    ceiling: Option<Duration>,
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
    f(); // Fonts read and code paged in, as in a running application.
    let samples = (0..runs)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed()
        })
        .collect();
    Measure { name: name.into(), budget: Duration::from_millis(budget_ms), ceiling: None, samples }
}

/// A key press: 16 ms at the 95th percentile and never above 33 ms.
fn key_press(name: impl Into<String>, runs: usize, f: impl FnMut()) -> Measure {
    Measure { ceiling: Some(Duration::from_millis(33)), ..measure(name, 16, runs, f) }
}

fn main() {
    let fonts = Arc::new(FontRegistry::bundled().expect("run scripts/fetch-fonts.sh first"));
    let mut results = Vec::new();

    for mode in [WritingMode::Vertical, WritingMode::Horizontal] {
        let m = if mode == WritingMode::Vertical { "vertical" } else { "horizontal" };

        // Key press to painted frame, long paragraph (AR-39): one paragraph of
        // 20,000 characters relaid after a character is typed at its start,
        // middle or end.
        let e = Engine::new(fonts.clone());
        let st = style(&e, mode);
        let long = notation::read_paragraph(&manuscript(20_000, usize::MAX));
        e.layout(&long, &st);
        for (at, place) in [(0.0, "start"), (0.5, "middle"), (1.0, "end")] {
            let mut doc = Document::from_paragraphs(vec![long.clone()]);
            let off = ruqoku_core::text::floor_boundary(&long.text, (long.text.len() as f64 * at) as usize);
            let mut caret = Pos::new(0, off);
            let mut i = 0;
            results.push(key_press(format!("{m}: type in a 20,000-character paragraph, {place}"), 40, || {
                let c = ["あ", "い", "う"][i % 3];
                i += 1;
                caret = edit::insert_text(&mut doc, caret..caret, c).inserted_end;
                e.layout(doc.para(0), &st);
            }));
        }

        // Key press to painted frame: an ordinary paragraph of a 20,000-character document.
        let doc = notation::read_document(&manuscript(20_000, 200));
        let mut para: Paragraph = doc.para(doc.len() / 2).clone();
        e.layout(&para, &st);
        results.push(key_press(format!("{m}: type in a paragraph of 200 characters"), 100, || {
            let mid = ruqoku_core::text::floor_boundary(&para.text, para.text.len() / 2);
            para.text.insert_str(mid, "あ");
            para.spans.clear();
            e.layout(&para, &st);
        }));

        // First layout with cold caches: the visible lines of a 20,000-character document.
        results.push(measure(format!("{m}: first layout of the visible lines, cold caches"), 50, 10, || {
            let cold = Engine::new(fonts.clone());
            assert!(layout_visible(&cold, &doc, &st) >= VISIBLE_LINES);
        }));

        // Open a document: read 20,000 characters of notation and lay out what shows.
        let text = manuscript(20_000, 200);
        results.push(measure(format!("{m}: open a 20,000-character document"), 100, 10, || {
            let doc = notation::read_document(&text);
            layout_visible(&e, &doc, &st);
        }));

        // Switch writing mode: the whole document laid out in the other mode, from cold caches.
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
    println!("{:<72} {:>9} {:>9} {:>9}  {:>8}", "§20.11 budget", "median", "p95", "max", "budget");
    for r in &results {
        let (p95, max) = (r.quantile(0.95), r.quantile(1.0));
        let ok = p95 <= r.budget && r.ceiling.is_none_or(|c| max <= c);
        over += usize::from(!ok);
        let ms = |d: Duration| format!("{:.2} ms", d.as_secs_f64() * 1000.0);
        println!(
            "{:<72} {:>9} {:>9} {:>9}  {:>5} ms{}",
            r.name,
            ms(r.quantile(0.5)),
            ms(p95),
            ms(max),
            r.budget.as_millis(),
            if ok { "" } else { "  OVER" }
        );
    }
    if over > 0 {
        println!("{over} measure(s) over budget");
        std::process::exit(1);
    }
}
