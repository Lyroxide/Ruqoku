//! CV-11 (§20.11): the Continuous view over a manuscript of one million
//! characters opens and scrolls at the display's refresh rate, with no frame
//! above 33 ms.
//!
//! The manuscript is opened in two shapes: cut into two thousand documents
//! of about five hundred characters, and as the works or chapters it is
//! made of, which run to tens of thousands. Its text is Aozora Bunko's when
//! `RUQOKU_CORPUS` names a directory of the library's EPUBs, and otherwise
//! generated prose (see `manuscript.rs`):
//!
//! ```text
//! RUQOKU_CORPUS=~/青空文庫 cargo bench -p ruqoku-editor --bench continuous
//! ```
//!
//! The view runs headless on GPUI's test platform with the bundled fonts, so
//! a frame here is the editor's own work: bringing its rows up to date,
//! laying out the paragraphs that come into view, idle layout (AR-7), and
//! building the glyph runs, quads and lines it paints. Painting them on the
//! GPU is not measured, nor are the pane's header and footer. The last
//! column gives the share of text runs that the shaping cache answered
//! during each measure.
//!
//! §20.11 sets no budget for opening the view. It is held to the budget for
//! opening a document, 100 ms, after the fonts are read, as they are in a
//! running application. The run fails when a measure is over budget.
//!
//! `cargo test` runs it too, unoptimised and with fewer frames, to keep it
//! working. There the timings are reported but not held to the budget.

#![allow(clippy::print_stdout, reason = "a benchmark reports its timings")]
#![allow(clippy::exit, reason = "the exit code reports a missed budget; nothing is pending")]

mod manuscript;

use std::path::{Path, PathBuf};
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

/// What `cargo test` filters match against.
const NAME: &str = "continuous_view_budget";
const CHARS: usize = 1_000_000;
const DOCS: usize = 2_000;
/// Of the generated text.
const CHAPTERS: usize = 50;
/// About a pane's size in a laptop's window.
const SIZE: (f32, f32) = (1000.0, 700.0);

/// How much of the run to do: all of it, or enough to see it work.
#[derive(Clone, Copy)]
struct Scale {
    timed: bool,
    opens: usize,
    /// Wheel frames at each of the start, the middle and the end.
    wheel: usize,
    /// Frames of the fling; `None` goes from the start to the end.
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

/// A frame as the platform brings one: the callbacks waiting for it, then
/// drawing.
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
    /// Opens the documents in a new window and draws its first frame.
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

    /// One turn of the wheel or step of a fling, and the frame it brings.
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

    /// A jump, as the scrollbar's thumb is dragged, and the frame it brings.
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

    /// The furthest the view scrolls, as far as its rows are measured.
    fn end(&self, cx: &mut TestAppContext) -> f32 {
        self.jump(cx, f32::MAX);
        self.scroll(cx)
    }

    fn close(self, cx: &mut TestAppContext) {
        self.with(cx, |w, _| w.remove_window());
        cx.run_until_parked();
    }
}

/// Text runs the shaping cache has answered and missed so far.
fn shaped(cx: &mut TestAppContext) -> (u64, u64) {
    cx.update(|cx| EditorConfig::global(cx).engine().cache_stats())
}

/// The share of the text runs shaped since `before` that the cache answered.
fn cached(cx: &mut TestAppContext, before: (u64, u64)) -> Option<f64> {
    let (hits, misses) = shaped(cx);
    let (hits, misses) = (hits - before.0, misses - before.1);
    (hits + misses > 0).then(|| hits as f64 / (hits + misses) as f64)
}

struct Measure {
    name: String,
    /// For the 95th percentile.
    budget: Duration,
    /// For every sample, where §20.11 sets one.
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

/// Opening: the budget for opening a document.
fn opening(name: String, samples: Vec<Duration>, cached: Option<f64>) -> Measure {
    Measure { name, budget: Duration::from_millis(100), ceiling: None, samples, cached }
}

/// Scrolling: a frame at the display's refresh rate, and none above 33 ms.
fn scrolling(name: String, samples: Vec<Duration>, cached: Option<f64>) -> Measure {
    Measure { name, budget: Duration::from_millis(16), ceiling: Some(Duration::from_millis(33)), samples, cached }
}

/// The measures of one shape of the manuscript.
struct Group {
    title: String,
    measures: Vec<Measure>,
}

fn run(scale: Scale, works: &[Work]) -> Vec<Group> {
    let mut cx = TestAppContext::single();
    let cx = &mut cx;
    let mut groups = Vec::new();
    for shape in [manuscript::cut(works, DOCS), works.to_vec()] {
        // A new text engine, so that the shapes don't share a shaping cache.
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

fn measure(cx: &mut TestAppContext, scale: Scale, docs: &[Entity<DocModel>], mode: WritingMode) -> Vec<Measure> {
    let m = if mode == WritingMode::Vertical { "vertical" } else { "horizontal" };
    let mut out = Vec::new();
    // Fonts read and code paged in, as in a running application, with text
    // other than what the view opens on, which is shaped as it opens.
    View::open(cx, &docs[docs.len() - 1..], mode).0.close(cx);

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
            // Places spread over the manuscript, back and forth, before
            // the fling has shaped and measured the text there.
            let at = ((k * 7919) % scale.jumps.max(1)) as f32 / scale.jumps.max(1) as f32;
            v.jump(cx, end * at)
        })
        .collect();
    out.push(scrolling(format!("{m}: jump to {} places with the scrollbar", scale.jumps), jumps, cached(cx, before)));

    v.jump(cx, 0.0);
    let half = ScrollDelta::Pixels(point(px(0.0), px(-SIZE.0.min(SIZE.1) / 2.0)));
    // Until it rests at the end. Rows measured above the view move it
    // too, to keep the text in place (AR-6), so it may step back.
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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `cargo bench` passes `--bench`; `cargo test -- <filter>` passes its filters.
    let scale = if args.iter().any(|a| a == "--bench") { BENCH } else { TEST };
    let exact = args.iter().any(|a| a == "--exact");
    let filters: Vec<&String> = args.iter().filter(|a| !a.starts_with('-')).collect();
    if !filters.is_empty()
        && !filters.iter().any(|f| if exact { f.as_str() == NAME } else { NAME.contains(f.as_str()) })
    {
        return;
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
    println!("CV-11, §20.11 budget. Text: {text}, {chars} characters, {ruby} readings, {emphasis} emphasis marks");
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
        std::process::exit(1);
    }
}
