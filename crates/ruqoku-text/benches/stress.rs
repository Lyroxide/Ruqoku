#![allow(clippy::print_stdout, reason = "a benchmark reports its timings")]

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ruqoku_core::doc::{Document, ExplicitMark, Pos};
use ruqoku_core::edit;
use ruqoku_core::font::FamilyId;
use ruqoku_core::i18n::Lang;
use ruqoku_core::project::{ItemId, Project, WritingMode};
use ruqoku_core::settings::Tcy;
use ruqoku_core::text::Strictness;
use ruqoku_text::{Engine, FontRegistry, Style};

fn rss_kb() -> (u64, u64) {
    let Ok(s) = std::fs::read_to_string("/proc/self/status") else { return (0, 0) };
    let mut rss = 0;
    let mut hwm = 0;
    for line in s.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            rss = rest.split_whitespace().next().and_then(|v| v.parse().ok()).unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("VmHWM:") {
            hwm = rest.split_whitespace().next().and_then(|v| v.parse().ok()).unwrap_or(0);
        }
    }
    (rss, hwm)
}

fn quantile(samples: &[Duration], q: f64) -> Duration {
    let mut s = samples.to_vec();
    s.sort();
    s[((s.len() - 1) as f64 * q).round() as usize]
}

fn report(name: &str, samples: &[Duration]) {
    let ms = |d: Duration| format!("{:>8.2} ms", d.as_secs_f64() * 1000.0);
    let (rss, hwm) = rss_kb();
    println!(
        "{:<58} p50={}  p95={}  max={}  RSS={:>5.1}MB  HWM={:>5.1}MB",
        name,
        ms(quantile(samples, 0.5)),
        ms(quantile(samples, 0.95)),
        ms(quantile(samples, 1.0)),
        rss as f64 / 1024.0,
        hwm as f64 / 1024.0,
    );
}

fn style(e: &Engine, mode: WritingMode) -> Style {
    Style {
        mode,
        chain: e.fonts.chain(&FamilyId::Bundled("noto-serif-jp".into()), None, 400),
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

fn main() -> ExitCode {
    let root = std::env::var_os("RUQOKU_STRESS_PROJECT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/ruqoku-stress/project"));
    if !root.join(ruqoku_core::project::MANIFEST).is_file() {
        println!("stress project missing at {} — run `scripts/stress-project.py` first", root.display());
        return ExitCode::FAILURE;
    }

    let fonts = Arc::new(FontRegistry::bundled().expect("bundled fonts"));
    let project = Project::open_unlocked(&root, Lang::Ja).expect("open stress project");
    let read = |id| project.body_file(&ItemId::parse(id).unwrap()).read().unwrap().doc;
    let doc_a = read("mega_doc_a");
    let doc_c = read("mega_doc_c");
    let doc_lp = read("mega_long_para");
    drop(project);

    println!("=== ruqoku-text stress benchmark ({}) ===", root.display());

    // 1. Layout first 1,000 paragraphs of mega_doc_a (~100k chars): cold vs warm
    let slice_a = &doc_a.paragraphs()[..1000.min(doc_a.len())];
    let slice_c = &doc_c.paragraphs()[..300.min(doc_c.len())];
    for mode in [WritingMode::Vertical, WritingMode::Horizontal] {
        let m = if mode == WritingMode::Vertical { "vert" } else { "horiz" };
        let cold: Vec<_> = (0..3)
            .map(|_| {
                let e = Engine::new(fonts.clone());
                let st = style(&e, mode);
                let t = Instant::now();
                for p in slice_a {
                    std::hint::black_box(e.layout(p, &st).line_count());
                }
                t.elapsed()
            })
            .collect();
        report(&format!("{m}: layout 1000 Aozora paras (cold)"), &cold);

        let e = Engine::new(fonts.clone());
        let st = style(&e, mode);
        for p in slice_a {
            e.layout(p, &st);
        }
        let warm: Vec<_> = (0..5)
            .map(|_| {
                let t = Instant::now();
                for p in slice_a {
                    std::hint::black_box(e.layout(p, &st).line_count());
                }
                t.elapsed()
            })
            .collect();
        report(&format!("{m}: layout 1000 Aozora paras (warm cache)"), &warm);

        let ruby_cold: Vec<_> = (0..3)
            .map(|_| {
                let e = Engine::new(fonts.clone());
                let st = style(&e, mode);
                let t = Instant::now();
                for p in slice_c {
                    std::hint::black_box(e.layout(p, &st).line_count());
                }
                t.elapsed()
            })
            .collect();
        report(&format!("{m}: layout 300 heavy-ruby paras (cold)"), &ruby_cold);
    }

    // 2. Typing in a long real Aozora paragraph, laid out from what it was as in the editor
    let long_p = doc_lp.para(1).clone();
    let long = long_p.text.chars().count();
    let e = Engine::new(fonts.clone());
    let st = style(&e, WritingMode::Vertical);
    for (place, at) in [("start", 0), ("middle", long_p.text.len() / 2), ("end", long_p.text.len())] {
        let mut doc = Document::from_paragraphs(vec![long_p.clone()]);
        let mut layout = Arc::new(e.layout(&long_p, &st));
        let mut caret = Pos::new(0, ruqoku_core::text::floor_boundary(&long_p.text, at));
        let mut lp_type = Vec::new();
        for i in 0..15 {
            let c = ["あ", "い", "う"][i % 3];
            let was = doc.paragraphs()[0].clone();
            let t = Instant::now();
            caret = edit::insert_text(&mut doc, caret..caret, c).inserted_end;
            layout = Arc::new(e.relayout(doc.para(0), &st, &was, layout));
            lp_type.push(t.elapsed());
        }
        std::hint::black_box(layout.line_count());
        report(&format!("vert: type at {place} of {long}-char Aozora para"), &lp_type);
    }

    // 3. range_rects for 500 matches on the long paragraph
    let layout = e.layout(&long_p, &st);
    let byte_len = long_p.text.len();
    let step = (byte_len / 500).max(12);
    let ranges: Vec<_> = (0..500)
        .map(|i| {
            let a = ruqoku_core::text::floor_boundary(&long_p.text, (i * step).min(byte_len));
            let b = ruqoku_core::text::floor_boundary(&long_p.text, (a + 6).min(byte_len));
            a..b
        })
        .collect();
    let rr: Vec<_> = (0..10)
        .map(|_| {
            let t = Instant::now();
            let mut n = 0;
            for r in &ranges {
                n += layout.range_rects(r.clone()).len();
            }
            let dt = t.elapsed();
            std::hint::black_box(n);
            dt
        })
        .collect();
    report(&format!("ParagraphLayout::range_rects (500 hits in {long} chars)"), &rr);

    // 4. Memory footprint of Engine after shaping 500k chars
    let e_mem = Engine::new(fonts.clone());
    let st_v = style(&e_mem, WritingMode::Vertical);
    let st_h = style(&e_mem, WritingMode::Horizontal);
    let t = Instant::now();
    for p in doc_a.paragraphs().iter().take(4000) {
        std::hint::black_box(e_mem.layout(p, &st_v).line_count());
        std::hint::black_box(e_mem.layout(p, &st_h).line_count());
    }
    report("shape+layout 4000 paras V+H (cache pressure)", &[t.elapsed()]);
    let (hits, misses) = e_mem.cache_stats();
    println!("  cache_stats: hits={hits}, misses={misses}");

    ExitCode::SUCCESS
}
