#![allow(clippy::print_stdout, reason = "a benchmark reports its timings")]

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use ruqoku_core::assists::{self, AssistConfig, AssistState};
use ruqoku_core::buffer::Buffer;
use ruqoku_core::count;
use ruqoku_core::doc::Pos;
use ruqoku_core::history::{Selection, Sequence};
use ruqoku_core::i18n::Lang;
use ruqoku_core::notation;
use ruqoku_core::project::{ItemId, Project};
use ruqoku_core::save_queue::Fingerprints;
use ruqoku_core::search::{Matcher, Query, QueryOptions};
use ruqoku_core::warnings;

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
        "{:<54} p50={}  p95={}  max={}  RSS={:>5.1}MB  HWM={:>5.1}MB",
        name,
        ms(quantile(samples, 0.5)),
        ms(quantile(samples, 0.95)),
        ms(quantile(samples, 1.0)),
        rss as f64 / 1024.0,
        hwm as f64 / 1024.0,
    );
}

fn stress_project_path() -> PathBuf {
    std::env::var_os("RUQOKU_STRESS_PROJECT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/ruqoku-stress/project"))
}

fn main() -> ExitCode {
    let root = stress_project_path();
    if !root.join("project.ruqoku").is_file() {
        println!(
            "stress project missing at {} — run `scripts/stress-project.py` first",
            root.display()
        );
        return ExitCode::FAILURE;
    }

    println!("=== ruqoku-core stress benchmark ({}) ===", root.display());

    // 1. Project::open (1,000+ items)
    let mut open_samples = Vec::new();
    let mut project = None;
    for _ in 0..5 {
        let t = Instant::now();
        let p = Project::open_unlocked(&root, Lang::Ja).expect("open stress project");
        open_samples.push(t.elapsed());
        project = Some(p);
    }
    let project = project.unwrap();
    report(&format!("Project::open ({} items)", project.items().count()), &open_samples);

    // Locate mega_doc_a and mega_doc_c (or largest text items).
    let id_a = ItemId::parse("mega_doc_a").unwrap();
    let id_c = ItemId::parse("mega_doc_c").unwrap();
    let path_a = root.join("items").join(id_a.as_str()).join("text.txt");
    let raw_a = std::fs::read_to_string(&path_a).expect("read mega_doc_a");
    let path_c = root.join("items").join(id_c.as_str()).join("text.txt");
    let raw_c = std::fs::read_to_string(&path_c).expect("read mega_doc_c");

    // 2. notation::read_document on 3.1M-char doc & 1.2M-char high-ruby doc
    let mut read_a = Vec::new();
    let mut doc_a = None;
    for _ in 0..5 {
        let t = Instant::now();
        let d = notation::read_document(&raw_a);
        read_a.push(t.elapsed());
        doc_a = Some(d);
    }
    let doc_a = doc_a.unwrap();
    report(&format!("notation::read_document (A: {} paras, {:.1}MB)", doc_a.len(), raw_a.len() as f64 / 1e6), &read_a);

    let mut read_c = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        let _d = notation::read_document(&raw_c);
        read_c.push(t.elapsed());
    }
    report(&format!("notation::read_document (C: high ruby, {:.1}MB)", raw_c.len() as f64 / 1e6), &read_c);

    // 3. notation::write_document on 3.1M-char doc
    let write_a: Vec<_> = (0..5)
        .map(|_| {
            let t = Instant::now();
            let s = notation::write_document(&doc_a);
            let dt = t.elapsed();
            std::hint::black_box(s.len());
            dt
        })
        .collect();
    report("notation::write_document (3.1M chars)", &write_a);

    // 4. count::count_document
    let count_a: Vec<_> = (0..5)
        .map(|_| {
            let t = Instant::now();
            let c = count::count_document(&doc_a);
            let dt = t.elapsed();
            std::hint::black_box(c);
            dt
        })
        .collect();
    report("count::count_document (3.1M chars)", &count_a);

    // 5. warnings::document_warnings
    let checks = ruqoku_core::settings::AssistSettings::default().checks(true);
    let warn_a: Vec<_> = (0..5)
        .map(|_| {
            let t = Instant::now();
            let w = warnings::document_warnings(&doc_a, 0..doc_a.len(), &checks);
            let dt = t.elapsed();
            std::hint::black_box(w.len());
            dt
        })
        .collect();
    report("warnings::document_warnings (3.1M chars)", &warn_a);

    // 6. Document::clone on 29k+ paras
    let clone_a: Vec<_> = (0..50)
        .map(|_| {
            let t = Instant::now();
            let c = doc_a.clone();
            let dt = t.elapsed();
            std::hint::black_box(c.len());
            dt
        })
        .collect();
    report(&format!("Document::clone ({} paras)", doc_a.len()), &clone_a);

    // 7. Typing (assists::on_insert + Buffer::run) & caret_leave on 3.1M-char doc
    let mut buf = Buffer::new(doc_a.clone(), false, Sequence::new());
    let cfg = AssistConfig::default();
    let mut sel = Selection::caret(Pos::new(100, 0));
    let mut type_samples = Vec::new();
    for i in 0..100 {
        let ch = ["あ", "い", "う", "え", "お"][i % 5];
        let t = Instant::now();
        let plan = assists::on_insert(buf.doc(), sel, ch, false, buf.assist_state(), &cfg);
        sel = buf.run(plan, sel);
        type_samples.push(t.elapsed());
    }
    report("typing: assists::on_insert + Buffer::run (100x)", &type_samples);

    let mut leave_samples = Vec::new();
    for i in 0..100 {
        let s = Selection::caret(Pos::new(100 + i + 1, 0));
        let t = Instant::now();
        let plan = assists::on_caret_leave(buf.doc(), 100 + i, s, buf.assist_state(), &cfg);
        let _ = buf.run(plan, s);
        leave_samples.push(t.elapsed());
    }
    report("navigation: assists::on_caret_leave (100x)", &leave_samples);

    // 8. Fingerprints::check on 10MB file (mtime unchanged)
    let fp = Fingerprints::default();
    let raw_bytes = std::fs::read(&path_a).unwrap();
    let meta = std::fs::metadata(&path_a).unwrap();
    fp.note_read(&path_a, Some((&raw_bytes, &meta)));
    let fp_samples: Vec<_> = (0..20)
        .map(|_| {
            let t = Instant::now();
            let ok = fp.check(&path_a);
            let dt = t.elapsed();
            assert!(matches!(ok, ruqoku_core::save_queue::OnDisk::Unchanged));
            dt
        })
        .collect();
    report(&format!("Fingerprints::check unchanged ({:.1}MB file)", raw_bytes.len() as f64 / 1e6), &fp_samples);

    // 9. Search Matcher::find_in (plain and folded) across 3.1M-char doc
    let m_plain = Matcher::new(&Query::new("東京")).unwrap();
    let search_plain: Vec<_> = (0..5)
        .map(|_| {
            let t = Instant::now();
            let mut hits = 0usize;
            for p in doc_a.paragraphs() {
                hits += m_plain.find_in(&p.text).len();
            }
            let dt = t.elapsed();
            std::hint::black_box(hits);
            dt
        })
        .collect();
    report("search::Matcher::find_in plain (3.1M chars)", &search_plain);

    let fold = QueryOptions { fold_kana: true, fold_width: true, ..QueryOptions::default() };
    let m_fold = Matcher::new(&Query { text: "とうきょう".into(), opts: fold }).unwrap();
    let search_fold: Vec<_> = (0..5)
        .map(|_| {
            let t = Instant::now();
            let mut hits = 0usize;
            for p in doc_a.paragraphs() {
                hits += m_fold.find_in(&p.text).len();
            }
            let dt = t.elapsed();
            std::hint::black_box(hits);
            dt
        })
        .collect();
    report("search::Matcher::find_in folded (3.1M chars)", &search_fold);

    // 10. BodyFile::read (full disk read + hash + notation parse)
    let body_file = project.body_file(&id_a);
    let body_samples: Vec<_> = (0..3)
        .map(|_| {
            let t = Instant::now();
            let r = body_file.read().unwrap();
            let dt = t.elapsed();
            std::hint::black_box(r.doc.len());
            dt
        })
        .collect();
    report("BodyFile::read mega_doc_a (3.1M chars)", &body_samples);

    let _ = Path::new(&root);
    let _ = AssistState::default();
    ExitCode::SUCCESS
}
