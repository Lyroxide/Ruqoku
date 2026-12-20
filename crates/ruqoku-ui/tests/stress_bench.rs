#![allow(clippy::print_stdout, reason = "stress benchmark reports timings and RSS")]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{
    App, AppContext, ElementInputHandler, Entity, InputEvent, InputHandler, ScrollDelta, ScrollEvent, TestAppContext,
    Window, point, px, size,
};

use ruqoku_core::history::Sequence;
use ruqoku_core::i18n::Lang;
use ruqoku_core::project::{ItemId, Project, WritingMode};
use ruqoku_core::search::{Matcher, Query};
use ruqoku_core::settings::AppSettings;
use ruqoku_editor::keymap;
use ruqoku_editor::{DocConfig, DocModel, EditorConfig, EditorView, FindQuery};
use ruqoku_text::FontRegistry;
use ruqoku_ui::project::ProjectModel;
use ruqoku_ui::search::{MAX_HITS, SearchPanel};
use ruqoku_ui::workspace::Workspace;

fn rss_mb() -> (f64, f64) {
    let Ok(s) = std::fs::read_to_string("/proc/self/status") else { return (0.0, 0.0) };
    let mut rss = 0u64;
    let mut hwm = 0u64;
    for line in s.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            rss = rest.split_whitespace().next().and_then(|v| v.parse().ok()).unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("VmHWM:") {
            hwm = rest.split_whitespace().next().and_then(|v| v.parse().ok()).unwrap_or(0);
        }
    }
    (rss as f64 / 1024.0, hwm as f64 / 1024.0)
}

fn quantile(samples: &[Duration], q: f64) -> Duration {
    let mut s = samples.to_vec();
    s.sort();
    s[((s.len() - 1) as f64 * q).round() as usize]
}

fn report(name: &str, samples: &[Duration]) {
    let ms = |d: Duration| format!("{:>8.2} ms", d.as_secs_f64() * 1000.0);
    let (rss, hwm) = rss_mb();
    println!(
        "  {:<54} p50={}  p95={}  max={}  RSS={:>6.1}MB  HWM={:>6.1}MB",
        name,
        ms(quantile(samples, 0.5)),
        ms(quantile(samples, 0.95)),
        ms(quantile(samples, 1.0)),
        rss,
        hwm,
    );
}

fn report_one(name: &str, d: Duration) {
    let (rss, hwm) = rss_mb();
    println!(
        "  {:<54} {:>8.2} ms                            RSS={:>6.1}MB  HWM={:>6.1}MB",
        name,
        d.as_secs_f64() * 1000.0,
        rss,
        hwm,
    );
}

fn frame(window: &mut Window, cx: &mut App) {
    window.simulate_next_frame(cx);
    window.refresh();
    window.draw(cx).clear(cx);
}

fn install(cx: &mut App) {
    gpui_kit::init(cx);
    let fonts = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts"));
    cx.set_global(EditorConfig::new(AppSettings::default(), Arc::new(FontRegistry::new(fonts))));
    keymap::install_defaults(cx);
}

fn stress_project_path() -> PathBuf {
    std::env::var_os("RUQOKU_STRESS_PROJECT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/ruqoku-stress/project"))
}

#[gpui_kit::test]
#[ignore = "Aozora project search; run with cargo test --workspace -- stress_bench_search --ignored --nocapture"]
fn stress_bench_search(cx: &mut TestAppContext) {
    cx.update(install);
    let p = Project::open_unlocked(&stress_project_path(), Lang::Ja).unwrap();
    let project = cx.update(|cx| cx.new(|cx| ProjectModel::new(p, cx)));
    let panel = cx.open_window(size(px(380.), px(820.)), move |w, cx| SearchPanel::new(project, w, cx));
    let window = panel.into();
    cx.run_until_parked();
    for q in ["東京", "の"] {
        let mut samples = Vec::new();
        let mut counts = Vec::new();
        for _ in 0..5 {
            panel.update(cx, |s, w, cx| s.set_query("", w, cx)).unwrap();
            cx.run_until_parked();
            let t = Instant::now();
            panel.update(cx, |s, w, cx| s.set_query(q, w, cx)).unwrap();
            cx.run_until_parked();
            cx.update_window(window, |_, w, cx| frame(w, cx)).unwrap();
            samples.push(t.elapsed());
            let count = panel
                .update(cx, |s, _, _| {
                    assert_eq!(s.searched().unwrap().text, q);
                    s.results().iter().map(|r| r.hits.len()).sum::<usize>()
                })
                .unwrap();
            assert!((1..=MAX_HITS).contains(&count));
            counts.push(count);
        }
        assert!(counts.iter().all(|n| *n == counts[0]));
        report(&format!("Project search: {q}, {} hits through draw", counts[0]), &samples);
    }
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
}

#[gpui_kit::test]
#[ignore = "Aozora find; run with cargo test --workspace -- stress_bench_find --ignored --nocapture"]
fn stress_bench_find(cx: &mut TestAppContext) {
    cx.update(install);
    let p = Project::open_unlocked(&stress_project_path(), Lang::Ja).unwrap();
    let id = ItemId::parse("mega_doc_a").unwrap();
    let doc = p.body_file(&id).read().unwrap().doc;
    let expected: usize = doc.paragraphs().iter().map(|p| p.text.matches('の').count()).sum();
    assert!(expected > 0);
    let model = cx.update(|cx| cx.new(|_| DocModel::new(id, "", doc, false, DocConfig::default(), Sequence::new())));
    let handle = cx.open_window(size(px(1280.), px(820.)), move |w, cx| {
        EditorView::with_sources(vec![model], WritingMode::Vertical, w, cx)
    });
    let view = handle.update(cx, |_, _, cx| cx.entity()).unwrap();
    let window = handle.into();
    let mut scans = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        view.update(cx, |v, cx| {
            let matcher = Matcher::new(&Query::new("の")).unwrap();
            v.set_find(Some(FindQuery { matcher, within: None }), cx);
            assert_eq!(v.matches(cx).len(), expected);
        });
        scans.push(t.elapsed());
    }
    report(&format!("Find: {expected} matches in A"), &scans);
    let mut edits = Vec::new();
    for i in 1..=20 {
        let t = Instant::now();
        cx.update_window(window, |_, w, cx| {
            let mut input = ElementInputHandler::new(gpui_kit::Bounds::default(), view.clone());
            input.replace_text_in_range(None, "の", w, cx);
        })
        .unwrap();
        assert_eq!(view.update(cx, |v, cx| v.matches(cx).len()), expected + i);
        edits.push(t.elapsed());
    }
    report("Find: type and refresh matches in A", &edits);
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
}

fn wait_all_panes_loaded(cx: &mut TestAppContext, ws: &Entity<Workspace>, window: gpui_kit::AnyWindowHandle) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        cx.run_until_parked();
        let ready = ws.read_with(cx, |w, cx| {
            w.panes().iter().all(|p| {
                let pr = p.read(cx);
                !pr.is_loading() && pr.editor().is_some()
            })
        });
        if ready {
            let _ = cx.update_window(window, |_, w, cx| frame(w, cx));
            break;
        }
        assert!(Instant::now() < deadline, "timed out waiting for panes to load");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Restore files potentially mutated by typing/state-save during the benchmark.
struct RestoreGuard(Vec<(PathBuf, Vec<u8>)>);

impl RestoreGuard {
    fn save(paths: &[PathBuf]) -> Self {
        let saved = paths.iter().filter_map(|p| std::fs::read(p).ok().map(|b| (p.clone(), b))).collect();
        RestoreGuard(saved)
    }
}

impl Drop for RestoreGuard {
    fn drop(&mut self) {
        for (p, b) in &self.0 {
            let _ = std::fs::write(p, b);
        }
    }
}

#[gpui_kit::test]
#[ignore = "heavy Aozora stress benchmark; run with `cargo test --workspace -- stress_bench --ignored --nocapture`"]
fn stress_bench_workspace_tiled_continuous_and_switch(cx: &mut TestAppContext) {
    let root = stress_project_path();
    assert!(
        root.join(ruqoku_core::project::MANIFEST).is_file(),
        "stress project missing at {} — run `scripts/stress-project.py` first",
        root.display()
    );

    cx.update(install);

    println!("\n=== Ruqoku Workspace Stress Benchmark ({}) ===", root.display());
    let (rss0, hwm0) = rss_mb();
    println!("  baseline before Project::open: RSS={rss0:.1}MB  HWM={hwm0:.1}MB");

    // 1. Auto-launch: Project::open + Workspace::new (4 heavy tiled panes) + all panes ready
    let t_open = Instant::now();
    let project = Project::open_unlocked(&root, Lang::Ja).expect("open stress project");
    let open_dt = t_open.elapsed();
    report_one("1a. Project::open (1034 items)", open_dt);

    let id_a = ItemId::parse("mega_doc_a").unwrap();
    let id_b = ItemId::parse("mega_doc_b").unwrap();
    let id_c = ItemId::parse("mega_doc_c").unwrap();
    let _guard = RestoreGuard::save(&[
        root.join(".ruqoku/workspace.json"),
        root.join(ruqoku_core::project::MANIFEST),
        project.text_path(&id_a),
        project.text_path(&id_b),
        project.text_path(&id_c),
        project.text_path(&ItemId::parse("cont_ch_0001").unwrap()),
    ]);

    let t_ws = Instant::now();
    let handle = cx.open_window(size(px(1600.0), px(960.0)), move |window, cx| Workspace::new(project, window, cx));
    let ws = handle.update(cx, |_, _, cx| cx.entity()).unwrap();
    let window: gpui_kit::AnyWindowHandle = handle.into();
    let _ = cx.update_window(window, |_, w, _| w.activate_window());
    let ws_first_frame_dt = t_ws.elapsed();
    report_one("1b. Workspace::new + first frame (4 tiled panes)", ws_first_frame_dt);

    wait_all_panes_loaded(cx, &ws, window);
    let all_ready_dt = t_ws.elapsed();
    report_one("1c. All 4 heavy tiled panes loaded & drawn", all_ready_dt);

    // 2. Idle frames (simulating idle layout & memory retention across 4 tiled panes)
    let mut idle_samples = Vec::new();
    for _ in 0..40 {
        let dt = cx
            .update_window(window, |_, w, cx| {
                let t = Instant::now();
                frame(w, cx);
                t.elapsed()
            })
            .unwrap();
        idle_samples.push(dt);
    }
    report("2. 40 frames with 4 tiled heavy panes (idle layout)", &idle_samples);

    // Inspect panes: Pane 0 = mega_doc_a (3.1M), Pane 1 = continuous (500 docs, 2.07M), Pane 2 = mega_doc_b (2.1M), Pane 3 = mega_doc_c (1.2M)
    let panes = ws.read_with(cx, |w, _| w.panes());
    assert_eq!(panes.len(), 4, "expected 4 tiled panes");

    let editor_of = |cx: &mut TestAppContext, idx: usize| -> Entity<EditorView> {
        panes[idx].read_with(cx, |p, _| p.editor().cloned().expect("editor loaded"))
    };

    // 3. Typing + IME in 3.1M-char doc (Pane 0) while 4 heavy panes are tiled
    let ed0 = editor_of(cx, 0);
    let mut type_mega_samples = Vec::new();
    let (mut t_rep_sum, mut t_sel_sum, mut t_bnd_sum, mut t_frm_sum) =
        (Duration::ZERO, Duration::ZERO, Duration::ZERO, Duration::ZERO);
    for i in 0..25 {
        let ch = ["あ", "い", "う", "え", "お"][i % 5];
        let dt = cx
            .update_window(window, |_, w, cx| {
                let mut ih = ElementInputHandler::new(gpui_kit::Bounds::default(), ed0.clone());
                let t = Instant::now();
                ih.replace_text_in_range(None, ch, w, cx);
                let t1 = Instant::now();
                let sel = ih.selected_text_range(false, w, cx);
                let t2 = Instant::now();
                if let Some(s) = sel {
                    let _ = ih.bounds_for_range(s.range, w, cx);
                }
                let t3 = Instant::now();
                frame(w, cx);
                let t4 = Instant::now();
                t_rep_sum += t1 - t;
                t_sel_sum += t2 - t1;
                t_bnd_sum += t3 - t2;
                t_frm_sum += t4 - t3;
                t4 - t
            })
            .unwrap();
        type_mega_samples.push(dt);
    }
    report("3. IME type+query+frame in 3.1M doc (4 panes tiled)", &type_mega_samples);
    println!(
        "     breakdown (avg ms): replace={:.2}  selected={:.2}  bounds={:.2}  frame={:.2}",
        t_rep_sum.as_secs_f64() * 40.0,
        t_sel_sum.as_secs_f64() * 40.0,
        t_bnd_sum.as_secs_f64() * 40.0,
        t_frm_sum.as_secs_f64() * 40.0,
    );

    // 4. Scrolling & typing in 500-doc Continuous pane (Pane 1, 2.07M chars) while 4 panes tiled
    let ed_cont = editor_of(cx, 1);
    let end_scroll = cx
        .update_window(window, |_, w, cx| {
            ed_cont.update(cx, |v, _| v.set_scroll(f32::MAX));
            frame(w, cx);
            ed_cont.read(cx).scroll()
        })
        .unwrap();

    let mut cont_jump_samples = Vec::new();
    for k in 0..15 {
        let frac = ((k * 7) % 15) as f32 / 15.0;
        let dt = cx
            .update_window(window, |_, w, cx| {
                let t = Instant::now();
                ed_cont.update(cx, |v, _| v.set_scroll(end_scroll * frac));
                frame(w, cx);
                t.elapsed()
            })
            .unwrap();
        cont_jump_samples.push(dt);
    }
    report("4a. Continuous (2.07M, 500 docs) scrollbar jump (15x)", &cont_jump_samples);

    let _ = cx.update_window(window, |_, w, cx| {
        ed_cont.update(cx, |v, _| v.set_scroll(end_scroll * 0.5));
        frame(w, cx);
    });
    let mut cont_wheel_samples = Vec::new();
    let delta = ScrollDelta::Lines(point(0.0, -3.0));
    for _ in 0..30 {
        let dt = cx
            .update_window(window, |_, w, cx| {
                // Pane 1 is bottom-left in 2x2 split (around x=480, y=720)
                let ev = ScrollEvent { position: point(px(480.0), px(720.0)), delta, ..Default::default() };
                let t = Instant::now();
                w.dispatch_event(ev.to_platform_input(), cx);
                frame(w, cx);
                t.elapsed()
            })
            .unwrap();
        cont_wheel_samples.push(dt);
    }
    report("4b. Continuous (2.07M, 500 docs) wheel scroll (30x)", &cont_wheel_samples);

    let mut cont_type_samples = Vec::new();
    for i in 0..25 {
        let ch = ["か", "き", "く", "け", "こ"][i % 5];
        let dt = cx
            .update_window(window, |_, w, cx| {
                let mut ih = ElementInputHandler::new(gpui_kit::Bounds::default(), ed_cont.clone());
                let t = Instant::now();
                ih.replace_text_in_range(None, ch, w, cx);
                let sel = ih.selected_text_range(false, w, cx);
                if let Some(s) = sel {
                    let _ = ih.bounds_for_range(s.range, w, cx);
                }
                frame(w, cx);
                t.elapsed()
            })
            .unwrap();
        cont_type_samples.push(dt);
    }
    report("4c. Continuous (2.07M, 500 docs) IME typing (25x)", &cont_type_samples);

    // 5. Switching Pane 0 between heavy multi-million-char documents (warm & cold)
    let id_lp = ItemId::parse("mega_long_para").unwrap();
    let mut switch_warm_samples = Vec::new();
    for target in [&id_c, &id_b, &id_a, &id_c, &id_b, &id_a] {
        let dt = cx
            .update_window(window, |_, w, cx| {
                let t = Instant::now();
                ws.update(cx, |ws, cx| ws.open_in(0, target, true, w, cx));
                frame(w, cx);
                t.elapsed()
            })
            .unwrap();
        switch_warm_samples.push(dt);
    }
    report("5a. Switch Pane 0 among 1.2M/2.1M/3.1M docs (warm)", &switch_warm_samples);

    // Cold switch to 50k-char single-paragraph document
    let t_cold = Instant::now();
    let _ = cx.update_window(window, |_, w, cx| {
        ws.update(cx, |ws, cx| ws.open_in(0, &id_lp, true, w, cx));
    });
    wait_all_panes_loaded(cx, &ws, window);
    report_one("5b. Switch Pane 0 to 50k-char single-para doc (cold)", t_cold.elapsed());

    // Wait for background manuscript counting to finish (if still running) and report final RSS/HWM.
    cx.run_until_parked();
    let (rss_end, hwm_end) = rss_mb();
    println!("  final: RSS={rss_end:.1}MB  HWM={hwm_end:.1}MB\n");

    let _ = cx.update_window(window, |_, w, _| w.remove_window());
    cx.run_until_parked();
}
