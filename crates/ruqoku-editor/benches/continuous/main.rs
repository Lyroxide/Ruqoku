#![allow(clippy::print_stdout, reason = "a benchmark reports its timings")]

mod manuscript;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Entity, InputEvent, ScrollDelta, ScrollEvent, TestAppContext, Window, point, px,
    size,
};

use ruqoku_core::doc::Document;
use ruqoku_core::history::Sequence;
use ruqoku_core::project::{ItemId, WritingMode};
use ruqoku_core::settings::AppSettings;
use ruqoku_editor::{DocConfig, DocModel, EditorConfig, EditorView};
use ruqoku_text::FontRegistry;

use manuscript::Work;

const NAME: &str = "continuous_view_budget";
const CHARS: usize = 1_000_000;
const DOCS: usize = 2_000;
const CHAPTERS: usize = 50;
const SIZE: (f32, f32) = (1000.0, 700.0);

#[derive(Clone, Copy)]
struct Scale {
    timed: bool,
    opens: usize,
    wheel: usize,
    fling: Option<usize>,
    jumps: usize,
}

const BENCH: Scale = Scale { timed: true, opens: 5, wheel: 60, fling: None, jumps: 20 };
const TEST: Scale = Scale { timed: false, opens: 1, wheel: 5, fling: Some(20), jumps: 3 };

fn models(cx: &mut TestAppContext, works: &[Work]) -> Vec<Entity<DocModel>> {
    let sequence = Sequence::new();
    works
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let item = ItemId::parse(&format!("doc{i:04}")).expect("an item ID");
            let doc = Document::from_paragraphs(w.paras.clone());
            let (title, sequence) = (w.title.clone(), sequence.clone());
            cx.update(|cx| cx.new(|_| DocModel::new(item, title, doc, false, DocConfig::default(), sequence)))
        })
        .collect()
}

fn frame(window: &mut Window, cx: &mut App) {
    window.simulate_next_frame(cx);
    window.refresh();
    window.draw(cx).clear(cx);
}

struct View {
    window: AnyWindowHandle,
    view: Entity<EditorView>,
}

impl View {
    fn open(cx: &mut TestAppContext, docs: &[Entity<DocModel>], mode: WritingMode) -> (View, Duration) {
        let docs = docs.to_vec();
        let t = Instant::now();
        // GPUI draws the window's first frame before it returns.
        let handle = cx.open_window(size(px(SIZE.0), px(SIZE.1)), move |window, cx| {
            EditorView::with_sources(docs, mode, window, cx)
        });
        let took = t.elapsed();
        let view = handle.update(cx, |_, _, cx| cx.entity()).expect("the window");
        (View { window: handle.into(), view }, took)
    }

    fn with<R>(&self, cx: &mut TestAppContext, f: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        cx.update_window(self.window, |_, window, cx| f(window, cx)).expect("the window")
    }

    fn wheel(&self, cx: &mut TestAppContext, delta: ScrollDelta) -> Duration {
        self.with(cx, |w, cx| {
            let position = point(px(SIZE.0 / 2.0), px(SIZE.1 / 2.0));
            let ev = ScrollEvent { position, delta, ..Default::default() };
            let t = Instant::now();
            w.dispatch_event(ev.to_platform_input(), cx);
            frame(w, cx);
            t.elapsed()
        })
    }

    fn jump(&self, cx: &mut TestAppContext, to: f32) -> Duration {
        let view = self.view.clone();
        self.with(cx, |w, cx| {
            let t = Instant::now();
            view.update(cx, |v, _| v.set_scroll(to));
            frame(w, cx);
            t.elapsed()
        })
    }

    fn scroll(&self, cx: &mut TestAppContext) -> f32 {
        self.view.read_with(cx, |v, _| v.scroll())
    }

    fn end(&self, cx: &mut TestAppContext) -> f32 {
        self.jump(cx, f32::MAX);
        self.scroll(cx)
    }

    fn close(self, cx: &mut TestAppContext) {
        self.with(cx, |w, _| w.remove_window());
        cx.run_until_parked();
    }
}

fn shaped(cx: &mut TestAppContext) -> (u64, u64) {
    cx.update(|cx| cx.global::<EditorConfig>().engine().cache_stats())
}

fn cached(cx: &mut TestAppContext, before: (u64, u64)) -> Option<f64> {
    let (hits, misses) = shaped(cx);
    let (hits, misses) = (hits - before.0, misses - before.1);
    (hits + misses > 0).then(|| hits as f64 / (hits + misses) as f64)
}

struct Measure {
    name: String,
    budget: Duration,
    ceiling: Option<Duration>,
    samples: Vec<Duration>,
    cached: Option<f64>,
}

impl Measure {
    fn quantile(&self, q: f64) -> Duration {
        let mut s = self.samples.clone();
        s.sort();
        s[((s.len() - 1) as f64 * q).round() as usize]
    }

    fn ok(&self) -> bool {
        self.quantile(0.95) <= self.budget && self.ceiling.is_none_or(|c| self.quantile(1.0) <= c)
    }
}

fn opening(name: String, samples: Vec<Duration>, cached: Option<f64>) -> Measure {
    Measure { name, budget: Duration::from_millis(100), ceiling: None, samples, cached }
}

fn scrolling(name: String, samples: Vec<Duration>, cached: Option<f64>) -> Measure {
    Measure { name, budget: Duration::from_millis(16), ceiling: Some(Duration::from_millis(33)), samples, cached }
}

struct Group {
    title: String,
    measures: Vec<Measure>,
}

fn run(scale: Scale, works: &[Work]) -> Vec<Group> {
    let mut cx = TestAppContext::single();
    let cx = &mut cx;
    let mut groups = Vec::new();
    for shape in [manuscript::cut(works, DOCS), works.to_vec()] {
        cx.update(|cx| {
            let fonts = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts"));
            cx.set_global(EditorConfig::new(AppSettings::default(), Arc::new(FontRegistry::new(fonts))));
        });
        let lens: Vec<usize> = shape.iter().map(Work::chars).collect();
        let (least, most) = (lens.iter().min().copied().unwrap_or(0), lens.iter().max().copied().unwrap_or(0));
        let title = format!("{} documents of {least} to {most} characters", shape.len());
        let docs = models(cx, &shape);
        let mut measures = Vec::new();
        for mode in [WritingMode::Vertical, WritingMode::Horizontal] {
            measures.extend(measure(cx, scale, &docs, mode));
        }
        groups.push(Group { title, measures });
        drop(docs);
        cx.run_until_parked();
    }
    groups
}

fn warmup_view(cx: &mut TestAppContext, docs: &[Entity<DocModel>], mode: WritingMode) {
    View::open(cx, &docs[docs.len() - 1..], mode).0.close(cx);
}

fn measure(cx: &mut TestAppContext, scale: Scale, docs: &[Entity<DocModel>], mode: WritingMode) -> Vec<Measure> {
    let m = if mode == WritingMode::Vertical { "vertical" } else { "horizontal" };
    let mut out = Vec::new();
    warmup_view(cx, docs, mode);

    let before = shaped(cx);
    let opens = (0..scale.opens)
        .map(|_| {
            let (v, took) = View::open(cx, docs, mode);
            v.close(cx);
            took
        })
        .collect();
    out.push(opening(format!("{m}: open"), opens, cached(cx, before)));

    let (v, _) = View::open(cx, docs, mode);
    let (forward, back) = (ScrollDelta::Lines(point(0.0, -3.0)), ScrollDelta::Lines(point(0.0, 3.0)));
    for (place, at, notch) in
        [("at the start", 0.0, forward), ("in the middle", 0.5, forward), ("back from the end", 1.0, back)]
    {
        let to = v.end(cx) * at;
        v.jump(cx, to);
        let before = shaped(cx);
        let frames = (0..scale.wheel).map(|_| v.wheel(cx, notch)).collect();
        out.push(scrolling(format!("{m}: wheel, three lines a frame, {place}"), frames, cached(cx, before)));
    }

    let end = v.end(cx);
    let before = shaped(cx);
    let jumps = (0..scale.jumps)
        .map(|k| {
            let at = ((k * 7919) % scale.jumps.max(1)) as f32 / scale.jumps.max(1) as f32;
            v.jump(cx, end * at)
        })
        .collect();
    out.push(scrolling(format!("{m}: jump to {} places with the scrollbar", scale.jumps), jumps, cached(cx, before)));

    v.jump(cx, 0.0);
    let half = ScrollDelta::Pixels(point(px(0.0), px(-SIZE.0.min(SIZE.1) / 2.0)));
    let before = shaped(cx);
    let mut fling = Vec::new();
    let mut last = f32::NAN;
    while scale.fling.is_none_or(|n| fling.len() < n) && v.scroll(cx) != last {
        assert!(fling.len() < 100_000, "the fling never came to rest");
        last = v.scroll(cx);
        fling.push(v.wheel(cx, half));
    }
    let hit = cached(cx, before);
    assert!(v.scroll(cx) > 0.0, "the wheel never moved the view");
    if scale.fling.is_none() {
        assert!(v.scroll(cx) >= v.end(cx) - 1.0, "the fling stopped short of the end");
    }
    out.push(scrolling(format!("{m}: fling, half the view a frame, {} frames", fling.len()), fling, hit));
    v.close(cx);
    out
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `cargo bench` passes `--bench`; `cargo test -- <filter>` passes its filters.
    let scale = if args.iter().any(|a| a == "--bench") { BENCH } else { TEST };
    let exact = args.iter().any(|a| a == "--exact");
    let filters: Vec<&String> = args.iter().filter(|a| !a.starts_with('-')).collect();
    if !filters.is_empty()
        && !filters.iter().any(|f| if exact { f.as_str() == NAME } else { NAME.contains(f.as_str()) })
    {
        return ExitCode::SUCCESS;
    }

    let (text, works) = match std::env::var_os("RUQOKU_CORPUS").filter(|d| !d.is_empty()) {
        Some(dir) => {
            let works = manuscript::aozora(Path::new(&dir), CHARS).unwrap_or_else(|e| panic!("RUQOKU_CORPUS: {e}"));
            (format!("{} works of Aozora Bunko", works.len()), works)
        }
        None => (
            format!("generated, {CHAPTERS} chapters (RUQOKU_CORPUS unset)"),
            manuscript::generated(CHAPTERS, CHARS / CHAPTERS),
        ),
    };
    let ((ruby, emphasis), chars) = (manuscript::marks(&works), manuscript::chars(&works));
    println!("Continuous view budget. Text: {text}, {chars} characters, {ruby} readings, {emphasis} emphasis marks");
    let groups = run(scale, &works);
    let mut over = 0;
    println!("{:<64} {:>9} {:>9} {:>9}  {:>8}  {:>6}", "", "median", "p95", "max", "budget", "cached");
    for g in &groups {
        println!("{}", g.title);
        for r in &g.measures {
            let ok = r.ok();
            over += usize::from(!ok);
            let ms = |d: Duration| format!("{:.2} ms", d.as_secs_f64() * 1000.0);
            let cached = r.cached.map_or("-".to_owned(), |c| format!("{:.0}%", c * 100.0));
            println!(
                "  {:<62} {:>9} {:>9} {:>9}  {:>5} ms  {:>6}{}",
                r.name,
                ms(r.quantile(0.5)),
                ms(r.quantile(0.95)),
                ms(r.quantile(1.0)),
                r.budget.as_millis(),
                cached,
                if ok { "" } else { "  OVER" }
            );
        }
    }
    if !scale.timed {
        println!("{NAME}: ok (unoptimised build: not held to the budget; `cargo bench` holds it)");
    } else if over > 0 {
        println!("{over} measure(s) over budget");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
