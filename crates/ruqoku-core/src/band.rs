//! The manuscript laid out along one line: how full and how spoken each line
//! of it is, and the ruler that says where on the band a character stands and
//! which character stands at a point.
//!
//! Distances are measured from the end the book begins at, whichever side
//! that is on the screen, in the same unit as the width given.

use std::ops::Range;

use crate::doc::{Document, Pos};

/// The characters of one line, the unit the band draws by.
pub const LINE: usize = 30;

/// Between two chapters.
pub const CHAPTER_GAP: f32 = 14.0;
/// The room a chapter's name takes before its first scene.
pub const NAME_ROOM: f32 = 27.0;
/// Between two scenes of a chapter that lies open.
const SCENE_GAP: f32 = 10.0;
/// Between two scenes of a chapter closed up round the open one.
const SHUT_GAP: f32 = 2.0;
/// A scene with neither text nor a target.
const PLANNED: f32 = 58.0;
/// The widest a character gets, so that a short book isn't stretched.
const WIDEST: f32 = 0.3;
/// The narrowest a scene may be before one chapter is laid open instead.
const READABLE: f32 = 52.0;
/// What an empty scene weighs beside written ones in a closed chapter.
const UNWRITTEN: f32 = 800.0;
/// A closed chapter from this width on has its name on the band.
const NAMED_FROM: f32 = 46.0;
/// The narrowest bar.
const BAR: f32 = 3.2;
/// The narrowest scene that has its name under it, unless the caret is there.
const NAMED_SCENE: f32 = 24.0;
/// Two scene names begin at least this far apart.
const NAME_APART: f32 = 62.0;

/// One line of a paragraph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    /// How much of it is written, over zero and up to one.
    pub full: f32,
    /// Whether its paragraph begins with an opening quote, 「 or 『.
    pub spoken: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Para {
    /// The first of its lines.
    first: u32,
    chars: u32,
    /// Its text without the spaces round it, in bytes.
    start: u32,
    bytes: u32,
}

/// The lines of one document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lines {
    lines: Vec<Line>,
    paras: Vec<Para>,
}

impl Lines {
    pub fn of(doc: &Document) -> Lines {
        let mut out = Lines { lines: Vec::new(), paras: Vec::with_capacity(doc.len()) };
        for p in doc.paragraphs() {
            let written = p.text.trim();
            let chars = written.chars().count();
            let start = p.text.len() - p.text.trim_start().len();
            out.paras.push(Para {
                first: out.lines.len() as u32,
                chars: chars as u32,
                start: start as u32,
                bytes: written.len() as u32,
            });
            let spoken = written.starts_with(['「', '『']);
            for i in 0..chars.div_ceil(LINE) {
                let full = ((chars - i * LINE) as f32 / LINE as f32).min(1.0);
                out.lines.push(Line { full, spoken });
            }
        }
        out
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// The characters of its paragraphs, without the spaces round them.
    pub fn chars(&self) -> usize {
        self.paras.iter().map(|p| p.chars as usize).sum()
    }

    /// How many lines down `pos` stands. A paragraph's characters are taken
    /// to be as many bytes each, which is right for Japanese and off by less
    /// than a bar in a line that mixes in other letters; so a note's place is
    /// known without the text of its document.
    pub fn at(&self, pos: Pos) -> f32 {
        let end = self.lines.len() as f32;
        let Some(p) = self.paras.get(pos.para) else { return end };
        let into = pos.off.saturating_sub(p.start as usize).min(p.bytes as usize) as f32;
        let chars = into / (p.bytes.max(1)) as f32 * p.chars as f32;
        (p.first as f32 + chars / LINE as f32).min(end)
    }

    /// The line `pos` is on, whole, for marking the bar it falls in.
    pub fn line_of(&self, pos: Pos) -> usize {
        let last = self.lines.len().saturating_sub(1);
        let Some(p) = self.paras.get(pos.para) else { return last };
        let lines = (p.chars as usize).div_ceil(LINE).max(1);
        let into = (self.at(pos) - p.first as f32).max(0.0) as usize;
        (p.first as usize + into.min(lines - 1)).min(last)
    }

    /// The place `line` lines down, [`Self::at`] the other way round. The
    /// offset may fall inside a character: [`Document::clamp`] puts it before one.
    pub fn place(&self, line: f32) -> Option<Pos> {
        let i = self.paras.partition_point(|p| p.first as f32 <= line);
        let i = (0..i).rev().find(|&i| self.paras[i].chars > 0)?;
        let p = self.paras[i];
        let chars = ((line - p.first as f32) * LINE as f32).round().clamp(0.0, p.chars as f32);
        let into = (chars / p.chars as f32 * p.bytes as f32).round() as usize;
        Some(Pos::new(i, p.start as usize + into))
    }
}

/// What the ruler has to know of a scene.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scene {
    pub chars: usize,
    /// Zero when it has none.
    pub target: usize,
    pub lines: usize,
}

impl Scene {
    fn weight(self) -> f32 {
        self.chars.max(self.target) as f32
    }
}

/// A folder right under the Manuscript with every document in it, or a run of
/// documents that are in none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chapter {
    pub titled: bool,
    pub scenes: Vec<Scene>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChapterSpan {
    pub x: f32,
    pub width: f32,
    /// Whether its name has room before its first scene.
    pub named: bool,
    /// Whether its scenes are to be told apart: it is the one laid open, or
    /// the whole book is.
    pub open: bool,
    pub scenes: Range<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneSpan {
    pub chapter: usize,
    pub x: f32,
    pub width: f32,
    /// How much of the width is written. The rest is what is left to the target.
    pub written: f32,
    pub scene: Scene,
}

impl SceneSpan {
    fn end(&self) -> f32 {
        self.x + self.width
    }
}

/// What is at a point of the band.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    /// So many lines down a scene.
    Text { scene: usize, line: f32 },
    /// Past what a scene has: so many characters are left to its target.
    Unwritten { scene: usize, left: usize },
}

/// One bar: a line, or several side by side in a long book.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub x: f32,
    pub width: f32,
    /// How full its lines are on average, up to one.
    pub full: f32,
    /// How many of them are dialogue, from none at zero to all at one.
    pub spoken: f32,
    pub lines: Range<usize>,
}

/// A scene whose name is written under it, and how far the name may reach.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Name {
    pub scene: usize,
    pub room: f32,
}

/// The ruler. While every scene is wide enough to be told apart the whole book
/// has one scale. When it isn't, one chapter is laid open and the others close
/// up round it, still in proportion to each other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub width: f32,
    /// Whether the whole book has one scale.
    pub whole: bool,
    pub chapters: Vec<ChapterSpan>,
    pub scenes: Vec<SceneSpan>,
}

/// How a chapter is filled.
struct Fill {
    name: f32,
    gap: f32,
    planned: f32,
    /// The width of one character.
    scale: f32,
}

impl Fill {
    /// Fits `scenes` into `width`. Gaps and unwritten scenes give way before
    /// the text has no room left.
    fn fit(scenes: &[Scene], width: f32, name: f32, gap: f32) -> Fill {
        let room = (width - name).max(0.0);
        let count = scenes.len().max(1) as f32;
        let planned = scenes.iter().filter(|s| s.weight() == 0.0).count() as f32;
        let weight: f32 = scenes.iter().map(|s| s.weight()).sum();
        let gap = gap.min(room * 0.25 / count);
        let rest = room - gap * count;
        let share = if weight > 0.0 { 0.4 } else { 1.0 };
        let each = if planned > 0.0 { PLANNED.min(rest * share / planned) } else { 0.0 };
        let scale = if weight > 0.0 { (rest - each * planned) / weight } else { 0.0 };
        Fill { name, gap, planned: each, scale }
    }
}

impl Plan {
    /// Lays `chapters` out over `width`. `open` is the chapter that lies open
    /// if they don't all fit at one scale.
    pub fn new(chapters: &[Chapter], open: usize, width: f32) -> Plan {
        let mut plan = Plan { width, whole: true, chapters: Vec::new(), scenes: Vec::new() };
        if chapters.is_empty() || width <= 0.0 {
            return plan;
        }
        let gaps = chapters.len() - 1;
        let scenes = || chapters.iter().flat_map(|c| &c.scenes);
        let name = |c: &Chapter| if c.titled { NAME_ROOM } else { 0.0 };
        let total: f32 = scenes().map(|s| s.weight()).sum();
        let fixed: f32 = chapters.iter().map(name).sum::<f32>()
            + scenes().map(|s| SCENE_GAP + if s.weight() == 0.0 { PLANNED } else { 0.0 }).sum::<f32>()
            + CHAPTER_GAP * gaps as f32;
        let scale = WIDEST.min((width - fixed).max(0.0) / total.max(1.0));
        plan.whole = fixed <= width && scenes().all(|s| s.weight() == 0.0 || s.weight() * scale >= READABLE);
        if plan.whole {
            for c in chapters {
                let fill = Fill { name: name(c), gap: SCENE_GAP, planned: PLANNED, scale };
                plan.lay(c, fill, CHAPTER_GAP, true, c.titled);
            }
            return plan;
        }
        let open = open.min(gaps);
        let gap = if gaps == 0 { 0.0 } else { CHAPTER_GAP.min(width * 0.15 / gaps as f32) };
        let inner = width - gap * gaps as f32;
        let wanted = name(&chapters[open]) + chapters[open].scenes.len() as f32 * 104.0;
        let mine = if gaps == 0 { inner } else { wanted.min(inner * 0.62).max(inner * 0.34) };
        let shut = |c: &Chapter| -> f32 {
            c.scenes.iter().map(|s| if s.weight() > 0.0 { s.weight() } else { UNWRITTEN }).sum::<f32>().max(1.0)
        };
        let others: f32 = chapters.iter().enumerate().filter(|(i, _)| *i != open).map(|(_, c)| shut(c)).sum();
        // Every closed chapter keeps a sliver, however short it is.
        let least = 8f32.min((inner - mine) / gaps.max(1) as f32);
        let shared = inner - mine - least * gaps as f32;
        for (i, c) in chapters.iter().enumerate() {
            if i == open {
                plan.lay(c, Fill::fit(&c.scenes, mine, name(c), SCENE_GAP), gap, true, c.titled);
            } else {
                let w = least + shared * shut(c) / others;
                let named = c.titled && w >= NAMED_FROM;
                let fill = Fill::fit(&c.scenes, w, if named { NAME_ROOM } else { 0.0 }, SHUT_GAP);
                plan.lay(c, fill, gap, false, named);
            }
            // Its share is its width, though its scenes may not fill it.
            plan.chapters[i].width = if i == open { mine } else { least + shared * shut(c) / others };
        }
        plan
    }

    fn lay(&mut self, chapter: &Chapter, fill: Fill, gap: f32, open: bool, named: bool) {
        let x = self.chapters.last().map_or(0.0, |c| c.x + c.width + gap);
        let first = self.scenes.len();
        let mut at = x + fill.name;
        for &scene in &chapter.scenes {
            let width = if scene.weight() > 0.0 { scene.weight() * fill.scale } else { fill.planned };
            let written = if scene.lines == 0 { 0.0 } else { (scene.chars as f32 * fill.scale).min(width) };
            self.scenes.push(SceneSpan { chapter: self.chapters.len(), x: at, width, written, scene });
            at += width + fill.gap;
        }
        self.chapters.push(ChapterSpan { x, width: at - x, named, open, scenes: first..self.scenes.len() });
    }

    /// Where a point `line` lines down a scene is.
    pub fn at(&self, scene: usize, line: f32) -> Option<f32> {
        let s = self.scenes.get(scene)?;
        let share = if s.scene.lines == 0 { 0.0 } else { line / s.scene.lines as f32 };
        Some(s.x + share.clamp(0.0, 1.0) * s.written)
    }

    /// What is at `x`, [`Self::at`] the other way round. Between two scenes it
    /// is the nearer one.
    pub fn find(&self, x: f32) -> Option<Spot> {
        let next = self.scenes.windows(2).map(|w| (w[0].end() + w[1].x) / 2.0).take_while(|&mid| x >= mid).count();
        let s = self.scenes.get(next)?;
        if s.scene.lines == 0 || s.written <= 0.0 || x > s.x + s.written + 1.0 {
            return Some(Spot::Unwritten { scene: next, left: s.scene.target.saturating_sub(s.scene.chars) });
        }
        let lines = s.scene.lines as f32;
        let line = ((x - s.x) / s.written * lines).clamp(0.0, lines - 0.01);
        Some(Spot::Text { scene: next, line })
    }

    /// How many lines one bar of a scene stands for.
    pub fn lines_a_bar(&self, scene: usize) -> usize {
        let Some(s) = self.scenes.get(scene).filter(|s| s.scene.lines > 0 && s.written > 0.0) else { return 1 };
        let each = s.written / s.scene.lines as f32;
        ((BAR / each).ceil() as usize).clamp(1, s.scene.lines)
    }

    /// The bars of a scene, on whole units so that they stay sharp. `lines`
    /// are its document's.
    pub fn bars(&self, scene: usize, lines: &Lines) -> Vec<Bar> {
        let Some(s) = self.scenes.get(scene).filter(|s| s.scene.lines == lines.len() && s.written > 0.0) else {
            return Vec::new();
        };
        let step = self.lines_a_bar(scene);
        let at = |line: usize| (s.x + line as f32 / lines.len() as f32 * s.written).round();
        lines
            .lines
            .chunks(step)
            .enumerate()
            .map(|(i, part)| {
                let (first, last) = (i * step, i * step + part.len());
                let (a, b) = (at(first), at(last));
                let between = if b - a > 4.0 { 2.0 } else { 1.0 };
                let count = part.len() as f32;
                Bar {
                    x: a,
                    width: (b - a - between).max(1.0),
                    full: part.iter().map(|l| l.full).sum::<f32>() / count,
                    spoken: part.iter().filter(|l| l.spoken).count() as f32 / count,
                    lines: first..last,
                }
            })
            .collect()
    }

    /// The scenes whose names are written under them: the one the caret is in
    /// first, then whichever still have room for one, in their order.
    pub fn names(&self, caret: Option<usize>) -> Vec<Name> {
        let open = |i: usize| self.chapters[self.scenes[i].chapter].open;
        let mut chosen: Vec<usize> = caret.filter(|&i| i < self.scenes.len() && open(i)).into_iter().collect();
        for (i, s) in self.scenes.iter().enumerate() {
            let apart = |&o: &usize| (self.scenes[o].x - s.x).abs() >= NAME_APART;
            if Some(i) != caret && open(i) && s.width >= NAMED_SCENE && chosen.iter().all(apart) {
                chosen.push(i);
            }
        }
        chosen.sort_unstable();
        let end = |i: usize| {
            let c = &self.chapters[self.scenes[i].chapter];
            if self.whole { self.width } else { c.x + c.width }
        };
        chosen
            .iter()
            .enumerate()
            .map(|(n, &i)| {
                let to = chosen.get(n + 1).map_or_else(|| end(i), |&next| self.scenes[next].x);
                Name { scene: i, room: (to - self.scenes[i].x - 8.0).max(0.0) }
            })
            .collect()
    }

    /// The chapter laid open, when only one is.
    pub fn laid_open(&self) -> Option<usize> {
        if self.whole { None } else { self.chapters.iter().position(|c| c.open) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(chars: usize, target: usize) -> Scene {
        Scene { chars, target, lines: chars.div_ceil(LINE) }
    }

    fn chapter(scenes: &[Scene]) -> Chapter {
        Chapter { titled: true, scenes: scenes.to_vec() }
    }

    /// Nothing overlaps, everything is inside the width, and a scene's text is
    /// inside the scene.
    fn adds_up(plan: &Plan) {
        let mut end = 0.0;
        for c in &plan.chapters {
            assert!(c.x >= end - 0.01, "chapters follow each other: {c:?} after {end}");
            assert!(c.width >= 0.0);
            let mut at = c.x + if c.named { NAME_ROOM } else { 0.0 };
            for s in &plan.scenes[c.scenes.clone()] {
                assert!(s.x >= at - 0.02, "scenes follow each other: {s:?} after {at}");
                assert!(s.written >= 0.0 && s.written <= s.width + 0.01, "{s:?}");
                at = s.end();
            }
            assert!(at <= c.x + c.width + 0.05, "a chapter's scenes fit in it: {at} in {c:?}");
            end = c.x + c.width;
        }
        assert!(end <= plan.width + 0.1, "{end} fits in {}", plan.width);
        if !plan.whole {
            assert!((end - plan.width).abs() < 0.5, "a closed-up book fills the band: {end} of {}", plan.width);
        }
    }

    #[test]
    fn a_line_is_thirty_characters_and_dialogue_goes_by_how_the_paragraph_begins() {
        let text = format!("　{}\n\n「{}」\n『え』と言った。", "あ".repeat(45), "い".repeat(28));
        let lines = Lines::of(&Document::from_plain(&text));
        let full: Vec<(f32, bool)> = lines.lines.iter().map(|l| (l.full, l.spoken)).collect();
        assert_eq!(full, [(1.0, false), (0.5, false), (1.0, true), (8.0 / 30.0, true)]);
        assert_eq!(lines.chars(), 45 + 30 + 8);
        let first: Vec<u32> = lines.paras.iter().map(|p| p.first).collect();
        assert_eq!(first, [0, 2, 2, 3]);
    }

    #[test]
    fn a_place_in_the_text_and_a_line_are_the_same_both_ways() {
        let text = format!("　{}\n\n「{}」\nabc漢字\n", "あ".repeat(45), "い".repeat(70));
        let doc = Document::from_plain(&text);
        let lines = Lines::of(&doc);
        for (para, p) in doc.paragraphs().iter().enumerate() {
            let lead = p.text.len() - p.text.trim_start().len();
            for (off, _) in p.text.char_indices().filter(|(off, _)| *off >= lead) {
                let line = lines.at(Pos::new(para, off));
                let back = doc.clamp(lines.place(line).unwrap());
                assert_eq!(back.para, para, "{off} of {para} is {line} lines down");
                let chars = |o: usize| p.text[..o].chars().count() as i64;
                assert!((chars(back.off) - chars(off)).abs() <= 1, "{off} of {para} came back as {back:?}");
            }
        }
        assert_eq!(lines.at(Pos::new(99, 0)), lines.len() as f32, "past the end is the end");
        assert_eq!(lines.line_of(Pos::new(0, usize::MAX)), 1, "the end of a paragraph is on its last line");
        assert_eq!(Lines::of(&Document::new()).place(0.0), None);
        assert_eq!(Lines::of(&Document::new()).line_of(Pos::default()), 0);
    }

    #[test]
    fn a_short_book_has_one_scale_and_a_target_leaves_room_after_the_text() {
        let book = [chapter(&[scene(1200, 2000), scene(900, 0)]), chapter(&[scene(0, 0), scene(0, 1500)])];
        let plan = Plan::new(&book, 0, 1500.0);
        assert!(plan.whole);
        assert_eq!(plan.laid_open(), None);
        adds_up(&plan);
        let [a, b, planned, aimed] = plan.scenes[..] else { panic!("four scenes") };
        assert!((a.written / a.width - 0.6).abs() < 1e-4, "the written part is characters over the target");
        assert!((b.written - b.width).abs() < 1e-3, "one with no target is all text");
        assert!((a.written / 1200.0 - b.written / 900.0).abs() < 1e-4, "at one scale");
        assert_eq!((planned.width, planned.written), (PLANNED, 0.0));
        assert_eq!(aimed.written, 0.0);
        assert!(aimed.width > PLANNED);
    }

    #[test]
    fn a_long_book_lays_the_callers_chapter_open() {
        let long: Vec<Chapter> = (0..12).map(|_| chapter(&[scene(3000, 0), scene(2500, 4000), scene(0, 0)])).collect();
        for open in [0, 5, 11] {
            let plan = Plan::new(&long, open, 1400.0);
            assert!(!plan.whole);
            assert_eq!(plan.laid_open(), Some(open));
            adds_up(&plan);
            let mine = plan.chapters[open].width;
            assert!(plan.chapters.iter().enumerate().all(|(i, c)| i == open || c.width < mine));
        }
        assert_eq!(Plan::new(&long, 99, 1400.0).laid_open(), Some(11), "a chapter that isn't there is the last");
    }

    #[test]
    fn a_point_and_the_text_under_it_are_the_same_both_ways() {
        let long: Vec<Chapter> = (0..9).map(|i| chapter(&[scene(2400 + i * 311, 0), scene(1800, 5000)])).collect();
        let short = [chapter(&[scene(1200, 2000), scene(900, 0)]), chapter(&[scene(0, 1500), scene(700, 0)])];
        for plan in [Plan::new(&long, 4, 1300.0), Plan::new(&short, 0, 1300.0)] {
            for (i, s) in plan.scenes.iter().enumerate() {
                for step in 0..20 {
                    let line = s.scene.lines as f32 * step as f32 / 20.0;
                    let x = plan.at(i, line).unwrap();
                    match plan.find(x).unwrap() {
                        Spot::Text { scene, line: found } => {
                            assert_eq!(scene, i);
                            let off = (plan.at(i, found).unwrap() - x).abs();
                            assert!(off < 0.02, "{line} came back as {found} in {s:?}");
                        }
                        Spot::Unwritten { scene, left } => {
                            assert_eq!((scene, s.scene.lines), (i, 0));
                            assert_eq!(left, s.scene.target);
                        }
                    }
                }
            }
            for x in 0..1300 {
                let x = x as f32;
                let Some(Spot::Text { scene, line }) = plan.find(x) else { continue };
                let s = &plan.scenes[scene];
                if (s.x..s.x + s.written).contains(&x) {
                    assert!((plan.at(scene, line).unwrap() - x).abs() < 1.0);
                }
            }
        }
    }

    #[test]
    fn past_the_text_the_band_says_how_much_is_left() {
        let plan = Plan::new(&[chapter(&[scene(1000, 3000), scene(4000, 3000)])], 0, 1500.0);
        let s = plan.scenes[0];
        assert_eq!(plan.find(s.x + s.width - 5.0), Some(Spot::Unwritten { scene: 0, left: 2000 }));
        let over = plan.scenes[1];
        assert!((over.written - over.width).abs() < 1e-3, "a scene over its target is as wide as its text");
        assert!(matches!(plan.find(over.x + over.width - 1.0), Some(Spot::Text { scene: 1, .. })));
        assert_eq!(plan.find(1499.0), Some(Spot::Unwritten { scene: 1, left: 0 }));
    }

    #[test]
    fn nothing_breaks_without_text_targets_or_chapters() {
        let none = Plan::new(&[], 0, 1000.0);
        assert_eq!((none.find(10.0), none.at(0, 0.0)), (None, None));
        assert!(none.names(Some(0)).is_empty());

        let empty = Plan::new(&[Chapter::default()], 0, 1000.0);
        adds_up(&empty);
        assert_eq!(empty.find(10.0), None);

        let blank = Plan::new(&[chapter(&[scene(0, 0)])], 0, 1000.0);
        adds_up(&blank);
        assert_eq!(blank.find(500.0), Some(Spot::Unwritten { scene: 0, left: 0 }));
        assert_eq!(blank.bars(0, &Lines::default()), Vec::new());

        assert!(Plan::new(&[chapter(&[scene(500, 0)])], 0, 0.0).scenes.is_empty(), "no width, no plan");
        let loose = Plan::new(&[Chapter { titled: false, scenes: vec![scene(500, 0)] }], 0, 1000.0);
        assert_eq!(loose.scenes[0].x, 0.0, "scenes in no folder need no room for a name");
    }

    #[test]
    fn one_chapter_that_does_not_fit_has_the_band_to_itself() {
        let scenes: Vec<Scene> = (0..40).map(|_| scene(2500, 0)).collect();
        let plan = Plan::new(&[chapter(&scenes)], 0, 1200.0);
        assert!(!plan.whole);
        assert_eq!(plan.laid_open(), Some(0));
        assert_eq!(plan.chapters[0].width, 1200.0);
        adds_up(&plan);
    }

    #[test]
    fn three_hundred_scenes_fit_with_and_without_text() {
        let written: Vec<Scene> = (0..300).map(|i| scene(400 + i * 7, if i % 3 == 0 { 3000 } else { 0 })).collect();
        let planned = vec![scene(0, 0); 300];
        let mixed: Vec<Scene> = (0..300).map(|i| if i % 2 == 0 { scene(900, 0) } else { scene(0, 0) }).collect();
        for scenes in [&written, &planned, &mixed] {
            adds_up(&Plan::new(&[chapter(scenes)], 0, 900.0));
            let chapters: Vec<Chapter> = scenes.chunks(5).map(chapter).collect();
            for open in [0, 30, 59] {
                let plan = Plan::new(&chapters, open, 900.0);
                assert_eq!(plan.scenes.len(), 300);
                adds_up(&plan);
            }
        }
    }

    #[test]
    fn bars_stand_side_by_side_and_cover_every_line() {
        let doc = Document::from_plain(&format!("{}\n「{}", "あ".repeat(6000), "い".repeat(5999)));
        let lines = Lines::of(&doc);
        let whole = Scene { chars: 12000, target: 0, lines: lines.len() };
        for width in [300.0, 1200.0, 4000.0] {
            let plan = Plan::new(&[chapter(&[whole])], 0, width);
            let bars = plan.bars(0, &lines);
            assert_eq!(bars.first().unwrap().lines.start, 0);
            assert_eq!(bars.last().unwrap().lines.end, lines.len());
            for pair in bars.windows(2) {
                assert_eq!(pair[0].lines.end, pair[1].lines.start);
                assert!(pair[0].x + pair[0].width <= pair[1].x, "{pair:?}");
            }
            assert_eq!((bars[0].spoken, bars.last().unwrap().spoken), (0.0, 1.0));
        }
        let plan = Plan::new(&[chapter(&[whole])], 0, 1200.0);
        assert_eq!(plan.bars(0, &Lines::default()), Vec::new(), "statistics of another revision draw nothing");
    }

    #[test]
    fn names_go_to_the_carets_scene_and_then_to_those_with_room() {
        let scenes: Vec<Scene> = (0..60).map(|_| scene(2000, 0)).collect();
        let book: Vec<Chapter> = scenes.chunks(20).map(chapter).collect();
        let plan = Plan::new(&book, 1, 1400.0);
        for caret in [Some(27), Some(3), None] {
            let names = plan.names(caret);
            assert_eq!(names.iter().any(|n| Some(n.scene) == caret), caret == Some(27), "only in the open chapter");
            assert!(names.iter().all(|n| (20..40).contains(&n.scene)));
            for pair in names.windows(2) {
                let apart = plan.scenes[pair[1].scene].x - plan.scenes[pair[0].scene].x;
                assert!(apart >= NAME_APART && pair[0].room <= apart);
            }
        }
        let few = Plan::new(&[chapter(&[scene(3000, 0), scene(3000, 0)])], 0, 1400.0);
        assert_eq!(few.names(None).len(), 2);
    }
}
