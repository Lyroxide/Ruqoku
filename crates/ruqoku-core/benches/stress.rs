#![allow(clippy::print_stdout, reason = "a benchmark reports its timings")]

use std::process::ExitCode;
use std::time::Instant;

use ruqoku_core::assists::{self, AssistConfig};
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

#[path = "common/stress.rs"]
mod stress;
#[path = "common/timing.rs"]
mod timing;
use stress::{report, stress_project_path};
use timing::times;

fn main() -> ExitCode {
    let root = stress_project_path();
    if !root.join(ruqoku_core::project::MANIFEST).is_file() {
        println!(
            "stress project missing at {} — run `scripts/stress-project.py` first",
            root.display()
        );
        return ExitCode::FAILURE;
    }

    println!("=== ruqoku-core stress benchmark ({}) ===", root.display());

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

    let id_a = ItemId::parse("mega_doc_a").unwrap();
    let id_c = ItemId::parse("mega_doc_c").unwrap();
    let path_a = project.text_path(&id_a);
    let raw_a = std::fs::read_to_string(&path_a).expect("read mega_doc_a");
    let path_c = project.text_path(&id_c);
    let raw_c = std::fs::read_to_string(&path_c).expect("read mega_doc_c");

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

    let read_c = times(5, || notation::read_document(&raw_c));
    report(&format!("notation::read_document (C: high ruby, {:.1}MB)", raw_c.len() as f64 / 1e6), &read_c);

    let write_a = times(5, || notation::write_document(&doc_a));
    report("notation::write_document (A)", &write_a);

    let count_a = times(5, || count::count_document(&doc_a));
    report("count::count_document (A)", &count_a);

    let checks = ruqoku_core::settings::AssistSettings::default().checks(true);
    let warn_a = times(5, || warnings::document_warnings(&doc_a, 0..doc_a.len(), &checks));
    report("warnings::document_warnings (A)", &warn_a);

    let clone_a = times(50, || doc_a.clone());
    report(&format!("Document::clone ({} paras)", doc_a.len()), &clone_a);

    let mut buf = Buffer::new(doc_a.clone(), false, Sequence::new());
    let cfg = AssistConfig::default();
    let start = 100.min(doc_a.len() - 1);
    let mut sel = Selection::caret(Pos::new(start, 0));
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
        let from = (start + i).min(doc_a.len() - 1);
        let s = Selection::caret(Pos::new((from + 1).min(doc_a.len() - 1), 0));
        let t = Instant::now();
        let plan = assists::on_caret_leave(&buf, from, s, []);
        let _ = buf.run(plan, s);
        leave_samples.push(t.elapsed());
    }
    report("navigation: assists::on_caret_leave (100x)", &leave_samples);

    let fp = Fingerprints::default();
    let raw_bytes = std::fs::read(&path_a).unwrap();
    let meta = std::fs::metadata(&path_a).unwrap();
    fp.note_read(&path_a, Some((&raw_bytes, &meta)));
    let fp_samples: Vec<_> = (0..20)
        .map(|_| {
            let t = Instant::now();
            let ok = fp.check(&path_a).unwrap();
            let dt = t.elapsed();
            assert!(matches!(ok, ruqoku_core::save_queue::OnDisk::Unchanged));
            dt
        })
        .collect();
    report(&format!("Fingerprints::check unchanged ({:.1}MB file)", raw_bytes.len() as f64 / 1e6), &fp_samples);

    let m_plain = Matcher::new(&Query::new("東京")).unwrap();
    let search_plain = times(5, || doc_a.paragraphs().iter().map(|p| m_plain.find_in(&p.text).len()).sum::<usize>());
    report("search::Matcher::find_in plain (A)", &search_plain);

    let fold = QueryOptions { fold_kana: true, fold_width: true, ..QueryOptions::default() };
    let m_fold = Matcher::new(&Query { text: "とうきょう".into(), opts: fold }).unwrap();
    let search_fold = times(5, || doc_a.paragraphs().iter().map(|p| m_fold.find_in(&p.text).len()).sum::<usize>());
    report("search::Matcher::find_in folded (A)", &search_fold);

    let body_file = project.body_file(&id_a);
    let body_samples = times(3, || body_file.read().unwrap());
    report("BodyFile::read mega_doc_a (A)", &body_samples);

    ExitCode::SUCCESS
}
