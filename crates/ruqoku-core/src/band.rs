//! The manuscript laid out along one line: how full and how spoken each line
//! of it is, and the ruler that says where on the band a character stands and
//! which character stands at a point.
//!
//! Distances are measured from the end the book begins at, whichever side
//! that is on the screen, in the same unit as the width given.

use std::ops::Range;
use std::sync::Arc;

use crate::doc::{Document, Paragraph, Pos};
use crate::edit::Change;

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

/// What some lines hold together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Sum {
    lines: u32,
    chars: u32,
    /// How many of the lines are dialogue.
    spoken: u32,
}

impl Sum {
    fn add(self, o: Sum) -> Sum {
        Sum { lines: self.lines + o.lines, chars: self.chars + o.chars, spoken: self.spoken + o.spoken }
    }
}

/// The most paragraphs in a chunk of [`Lines`].
const CHUNK: usize = 256;

/// How many chunks may be moved along for each paragraph of a text before its
/// lines are sooner made again.
const MOVES: usize = 8;

/// What is known of a paragraph without its text. Bytes are counted from its
/// first character that isn't a space.
#[derive(Clone, Debug)]
struct Para {
    /// What the paragraphs before it in its chunk hold.
    before: Sum,
    chars: u32,
    /// The bytes of the spaces before its text, and of its text.
    start: u32,
    bytes: u32,
    /// Whether it begins with an opening quote, 「 or 『.
    spoken: bool,
    /// The byte each of its lines after the first begins at. None when it has
    /// one line, or characters of one width, which tells as much.
    turns: Option<Arc<[u32]>>,
}

type ParaRef<'a> = (u32, u32, u32, bool, Option<&'a [u32]>);

impl Para {
    fn of(p: &Paragraph) -> Para {
        let written = p.text.trim_start();
        let start = p.text.len() - written.len();
        let written = written.trim_end();
        let bytes = written.as_bytes();
        let width = |lead: u8| match lead {
            0..0x80 => 1,
            0x80..0xE0 => 2,
            0xE0..0xF0 => 3,
            _ => 4,
        };
        let first = bytes.first().map_or(0, |&b| width(b));
        let (mut at, mut chars, mut mixed) = (0, 0, false);
        while let Some(&lead) = bytes.get(at) {
            let width = width(lead);
            mixed |= width != first;
            chars += 1;
            at += width;
        }
        let turns = || written.char_indices().skip(LINE).step_by(LINE).map(|(at, _)| at as u32).collect();
        Para {
            before: Sum::default(),
            chars: chars as u32,
            start: start as u32,
            bytes: written.len() as u32,
            spoken: written.starts_with(['「', '『']),
            turns: (mixed && chars > LINE).then(turns),
        }
    }

    /// All of it but where it stands.
    fn held(&self) -> ParaRef<'_> {
        (self.chars, self.start, self.bytes, self.spoken, self.turns.as_deref())
    }

    fn lines(&self) -> usize {
        (self.chars as usize).div_ceil(LINE)
    }

    /// What it holds with all that is before it.
    fn after(&self) -> Sum {
        let lines = self.lines() as u32;
        Sum {
            lines: self.before.lines + lines,
            chars: self.before.chars + self.chars,
            spoken: self.before.spoken + if self.spoken { lines } else { 0 },
        }
    }

    /// The bytes one of its lines takes, where it has no `turns`.
    fn line_bytes(&self) -> usize {
        LINE * (self.bytes / self.chars.max(1)).max(1) as usize
    }

    /// An offset in the paragraph as a byte of its text.
    fn within(&self, off: usize) -> usize {
        off.saturating_sub(self.start as usize).min(self.bytes as usize)
    }

    /// The line a byte is on; the last one for the end.
    fn line(&self, byte: usize) -> usize {
        let line = match &self.turns {
            Some(turns) => turns.partition_point(|&at| at as usize <= byte),
            None => byte / self.line_bytes(),
        };
        line.min(self.lines().saturating_sub(1))
    }

    /// Where a line begins and ends, and its characters.
    fn span(&self, line: usize) -> (usize, usize, usize) {
        let begins = |line: usize| match &self.turns {
            _ if line == 0 => 0,
            _ if line >= self.lines() => self.bytes as usize,
            Some(turns) => turns[line - 1] as usize,
            None => line * self.line_bytes(),
        };
        (begins(line), begins(line + 1), (self.chars as usize - line * LINE).min(LINE))
    }

    /// How many lines down a byte is.
    fn down(&self, byte: usize) -> f32 {
        let line = self.line(byte);
        let (from, to, chars) = self.span(line);
        let into = (byte - from) as f32 / (to - from).max(1) as f32;
        line as f32 + into * chars as f32 / LINE as f32
    }

    /// The byte `down` lines down, [`Self::down`] the other way round.
    fn byte(&self, down: f32) -> usize {
        let at = (down * LINE as f32).round().clamp(0.0, self.chars as f32) as usize;
        let line = (at / LINE).min(self.lines().saturating_sub(1));
        let (from, to, chars) = self.span(line);
        let into = (at - line * LINE) as f32 / chars.max(1) as f32;
        from + (into * (to - from) as f32).round() as usize
    }
}

/// At least one paragraph and the ones that follow it, added up from the
/// first of them.
#[derive(Clone, Debug)]
struct Chunk {
    paras: Vec<Para>,
    total: Sum,
}

impl Chunk {
    /// Adds up what stands before each paragraph from `first` on.
    fn add_up(&mut self, first: usize) {
        let mut sum = first.checked_sub(1).map_or(Sum::default(), |i| self.paras[i].after());
        for p in &mut self.paras[first..] {
            p.before = sum;
            sum = p.after();
        }
        self.total = sum;
    }
}

/// A chunk in its place: what stands before it, and its first paragraph.
#[derive(Clone, Debug)]
struct Placed {
    before: Sum,
    first: usize,
    chunk: Arc<Chunk>,
}

/// The lines of one document, kept by paragraph: what an edit leaves alone
/// isn't looked at again, and what a run of lines holds is known without
/// going through them. Copies share the chunks no edit has touched since.
#[derive(Clone, Debug, Default)]
pub struct Lines {
    chunks: Vec<Placed>,
    all: Sum,
    paras: usize,
}

/// Where the chunks divide says nothing of the text.
impl PartialEq for Lines {
    fn eq(&self, other: &Self) -> bool {
        (self.all, self.paras) == (other.all, other.paras) && self.each_para().eq(other.each_para())
    }
}

/// Two `Arc`s of the same lines are then equal without comparing them.
impl Eq for Lines {}

impl Lines {
    pub fn of(doc: &Document) -> Lines {
        let mut lines = Lines::default();
        lines.chunks.extend(Self::chunked(doc.paragraphs().iter().map(|p| Para::of(p)).collect()));
        lines.add_up(0);
        lines
    }

    /// Each paragraph with what stands before it in the whole text.
    fn each_para(&self) -> impl Iterator<Item = (Sum, ParaRef<'_>)> {
        self.chunks.iter().flat_map(|c| c.chunk.paras.iter().map(|p| (c.before.add(p.before), p.held())))
    }

    /// The chunk `para` is in, which has to be one of the text.
    fn chunk_of(&self, para: usize) -> usize {
        self.chunks.partition_point(|c| c.first <= para) - 1
    }

    fn para(&self, para: usize) -> Option<(Sum, &Para)> {
        let c = (para < self.paras).then(|| &self.chunks[self.chunk_of(para)])?;
        let p = &c.chunk.paras[para - c.first];
        Some((c.before.add(p.before), p))
    }

    /// Divides evenly, so that Enter in a full chunk leaves two halves. Their
    /// places are for [`Self::add_up`] to fill in.
    fn chunked(paras: Vec<Para>) -> impl Iterator<Item = Placed> {
        let mut parts = paras.len().div_ceil(CHUNK);
        let mut rest = paras.into_iter();
        std::iter::from_fn(move || {
            let len = rest.len().checked_div(parts)?;
            let paras = rest.by_ref().take(len).collect();
            parts -= 1;
            let mut chunk = Chunk { paras, total: Sum::default() };
            chunk.add_up(0);
            Some(Placed { before: Sum::default(), first: 0, chunk: Arc::new(chunk) })
        })
    }

    /// Takes in changes of the text, in the order they were made, and reads
    /// only the paragraphs they brought. False when they can't be of this
    /// text, or are so many that its lines are sooner made again, which they
    /// are to be then.
    pub fn follow<'a>(&mut self, changes: impl IntoIterator<Item = &'a Change>) -> bool {
        // A replacement of all matches changes a paragraph here and another
        // there, and leaves each one where it was. What stands before a chunk
        // is added up once for all of them, and in a chunk before the next.
        let mut open: Option<(usize, usize)> = None;
        let mut lowest = usize::MAX;
        let mut moved = 0;
        for c in changes {
            let end = c.start + c.old.len();
            if end > self.paras {
                return false;
            }
            let fresh = c.new.iter().map(|p| Para::of(p));
            let Some(last) = self.chunks.len().checked_sub(1) else {
                self.chunks.extend(Self::chunked(fresh.collect()));
                self.add_up(0);
                continue;
            };
            let from = if c.start < self.paras { self.chunk_of(c.start) } else { last };
            let to = if c.old.is_empty() { from } else { self.chunk_of(end - 1) };
            let (head, tail) = (c.start - self.chunks[from].first, end - self.chunks[to].first);
            if from == to && c.old.len() == c.new.len() {
                let first = match open {
                    Some((chunk, first)) if chunk == from => first.min(head),
                    _ => {
                        self.settle(open);
                        head
                    }
                };
                Arc::make_mut(&mut self.chunks[from].chunk).paras.splice(head..tail, fresh);
                open = Some((from, first));
                lowest = lowest.min(from);
                continue;
            }
            self.settle(open.take());
            moved += self.chunks.len() - from;
            if moved > MOVES * self.paras.max(CHUNK) {
                return false;
            }
            let mut paras = self.chunks[from].chunk.paras[..head].to_vec();
            paras.extend(fresh);
            paras.extend_from_slice(&self.chunks[to].chunk.paras[tail..]);
            self.chunks.splice(from..=to, Self::chunked(paras));
            self.add_up(from.min(lowest));
            lowest = usize::MAX;
        }
        self.settle(open);
        if lowest != usize::MAX {
            self.add_up(lowest);
        }
        true
    }

    /// Adds up the paragraphs of a chunk from the first that changed on.
    fn settle(&mut self, changed: Option<(usize, usize)>) {
        if let Some((chunk, first)) = changed {
            Arc::make_mut(&mut self.chunks[chunk].chunk).add_up(first);
        }
    }

    /// Adds up what stands before each chunk from `first` on.
    fn add_up(&mut self, first: usize) {
        let past = |c: &Placed| (c.before.add(c.chunk.total), c.first + c.chunk.paras.len());
        let (mut sum, mut paras) = first.checked_sub(1).map_or_else(Default::default, |i| past(&self.chunks[i]));
        for c in &mut self.chunks[first..] {
            #[cfg(test)]
            tests::ADDED.with(|n| n.set(n.get() + 1));
            (c.before, c.first) = (sum, paras);
            (sum, paras) = past(c);
        }
        (self.all, self.paras) = (sum, paras);
    }

    pub fn len(&self) -> usize {
        self.all.lines as usize
    }

    pub fn is_empty(&self) -> bool {
        self.all.lines == 0
    }

    /// The characters of its paragraphs, without the spaces round them.
    pub fn chars(&self) -> usize {
        self.all.chars as usize
    }

    /// What the lines before `line` hold.
    fn before(&self, line: usize) -> Sum {
        let next = self.chunks.partition_point(|c| c.before.lines as usize <= line);
        let Some(c) = next.checked_sub(1).map(|i| &self.chunks[i]) else { return Sum::default() };
        let line = line - c.before.lines as usize;
        let p = &c.chunk.paras[c.chunk.paras.partition_point(|p| p.before.lines as usize <= line) - 1];
        let into = (line - p.before.lines as usize).min(p.lines());
        c.before.add(p.before).add(Sum {
            lines: into as u32,
            chars: (into * LINE).min(p.chars as usize) as u32,
            spoken: if p.spoken { into as u32 } else { 0 },
        })
    }

    /// How many lines down `pos` stands. The characters of one line are taken
    /// to be as many bytes each, which is off by less than a line where it
    /// mixes letters with Japanese; so a note's place is known without the
    /// text of its document.
    pub fn at(&self, pos: Pos) -> f32 {
        let Some((before, p)) = self.para(pos.para) else { return self.len() as f32 };
        before.lines as f32 + p.down(p.within(pos.off))
    }

    /// The line `pos` is on, whole, for marking the bar it falls in.
    pub fn line_of(&self, pos: Pos) -> usize {
        let last = self.len().saturating_sub(1);
        let Some((before, p)) = self.para(pos.para) else { return last };
        (before.lines as usize + p.line(p.within(pos.off))).min(last)
    }

    /// The place `line` lines down, [`Self::at`] the other way round. The
    /// offset may fall inside a character: [`Document::clamp`] puts it before one.
    pub fn place(&self, line: f32) -> Option<Pos> {
        let next = self.chunks.partition_point(|c| c.before.lines as f32 <= line);
        self.chunks[..next].iter().rev().find_map(|c| {
            let line = line - c.before.lines as f32;
            let next = c.chunk.paras.partition_point(|p| p.before.lines as f32 <= line);
            let i = (0..next).rev().find(|&i| c.chunk.paras[i].chars > 0)?;
            let p = &c.chunk.paras[i];
            Some(Pos::new(c.first + i, p.start as usize + p.byte(line - p.before.lines as f32)))
        })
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

    fn at(&self, line: f32) -> f32 {
        let share = if self.scene.lines == 0 { 0.0 } else { line / self.scene.lines as f32 };
        self.x + share.clamp(0.0, 1.0) * self.written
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
        Some(self.scenes.get(scene)?.at(line))
    }

    /// The stretches the lines shown of some scenes take, given in the order
    /// they are shown in. Those of scenes that follow each other in the book
    /// too are one stretch.
    pub fn stretches(&self, shown: impl IntoIterator<Item = (usize, Range<f32>)>) -> Vec<Range<f32>> {
        let mut out: Vec<Range<f32>> = Vec::new();
        let mut last = None;
        for (scene, lines) in shown {
            let Some(s) = self.scenes.get(scene) else { continue };
            // One with nothing written is in view with all its room.
            let (from, to) = if s.scene.lines == 0 { (s.x, s.end()) } else { (s.at(lines.start), s.at(lines.end)) };
            match out.last_mut() {
                Some(run) if last == scene.checked_sub(1) => run.end = to,
                _ => out.push(from..to),
            }
            last = Some(scene);
        }
        out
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
        let (count, step) = (lines.len(), self.lines_a_bar(scene));
        let at = |line: usize| (s.x + line as f32 / count as f32 * s.written).round();
        let mut before = Sum::default();
        (0..count)
            .step_by(step)
            .map(|first| {
                let last = (first + step).min(count);
                let after = lines.before(last);
                let (chars, spoken) = (after.chars - before.chars, after.spoken - before.spoken);
                before = after;
                let (a, b) = (at(first), at(last));
                let between = if b - a > 4.0 { 2.0 } else { 1.0 };
                let many = (last - first) as f32;
                Bar {
                    x: a,
                    width: (b - a - between).max(1.0),
                    full: chars as f32 / LINE as f32 / many,
                    spoken: spoken as f32 / many,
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
    use crate::buffer::Buffer;
    use crate::edit::InsertMode;
    use crate::history::{Selection, Sequence, StepKind};

    thread_local! {
        /// How often what stands before a chunk was added up.
        pub(super) static ADDED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    #[test]
    fn a_replacement_in_every_paragraph_is_added_up_once() {
        use crate::search::{Matcher, Query, replace_all};
        let paras = (0..CHUNK * 40).map(|i| Paragraph::new(format!("　{}は、猫だ。", "あ".repeat(i % 70))));
        let mut doc = Document::from_paragraphs(paras.collect());
        let mut lines = Lines::of(&doc);
        let chunks = lines.chunks.len();
        let added = |lines: &mut Lines, changes: &[Change]| {
            ADDED.set(0);
            (lines.follow(changes), ADDED.get())
        };

        let cat = Matcher::new(&Query::literal("猫")).unwrap();
        let changes = replace_all(&mut doc, &cat, "三毛猫", None);
        assert_eq!(changes.len(), doc.len());
        assert_eq!(added(&mut lines, &changes), (true, chunks), "each chunk once, not once for each change after it");
        assert_eq!(lines, Lines::of(&doc));

        // A few changes that move the paragraphs after them, among others
        // that don't.
        let mut edits = Vec::new();
        for i in [9_000, 700, 699, 4_000, 3] {
            edits.push(crate::edit::insert_text(&mut doc, Pos::new(i, 0)..Pos::new(i, 0), "　前の行").change);
            edits.push(crate::edit::insert_text(&mut doc, Pos::new(i, 0)..Pos::new(i, 0), "別の段落\n").change);
            edits.push(crate::edit::insert_text(&mut doc, Pos::new(i + 1, 0)..Pos::new(i + 1, 0), "「続き」").change);
        }
        assert!(lines.follow(&edits));
        assert_eq!(lines, Lines::of(&doc));

        // Every paragraph divided in two is sooner read anew.
        let changes = replace_all(&mut doc, &Matcher::new(&Query::literal("、")).unwrap(), "\\n", None);
        let (followed, added) = added(&mut lines, &changes);
        assert!(!followed);
        assert!(added <= (MOVES + 1) * doc.len(), "{added}");
    }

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
        assert_eq!(each_line(&lines), [(30, false), (15, false), (30, true), (8, true)]);
        assert_eq!(lines.chars(), 45 + 30 + 8);
        let first: Vec<u32> = lines.each_para().map(|(before, _)| before.lines).collect();
        assert_eq!(first, [0, 2, 2, 3]);
    }

    #[test]
    fn edits_across_chunks_agree_with_lines_made_anew() {
        let paras = (0..700).map(|i| match i % 6 {
            0 => Paragraph::new(format!("　{}「𠮷」e\u{301}", "あ".repeat(15 + i % 40))),
            1 => Paragraph::default(),
            2 => crate::notation::read_paragraph("｜漢字《かんじ》とabc、é𠮷の混在。"),
            3 => Paragraph::new(format!("「{}」", "い".repeat(35 + i % 30))),
            4 => Paragraph::new("   "),
            _ => Paragraph::new("abc漢字𠮷e\u{301}".repeat(8)),
        });
        let mut b = Buffer::new(Document::from_paragraphs(paras.collect()), false, Sequence::new());
        let mut lines = Lines::of(b.doc());
        let before = lines.clone();
        let follow = |lines: &mut Lines, b: &mut Buffer| {
            assert!(lines.follow(b.take_delta().unwrap().changes()));
            let anew = Lines::of(b.doc());
            assert_eq!(*lines, anew);
            assert_eq!((lines.len(), lines.chars()), (anew.len(), anew.chars()));
            assert!(lines.chunks.iter().all(|c| (1..=CHUNK).contains(&c.chunk.paras.len())));
            for (i, p) in b.doc().paragraphs().iter().enumerate() {
                let pos = b.doc().clamp(Pos::new(i, p.text.len() / 2));
                assert_eq!((lines.at(pos), lines.line_of(pos)), (anew.at(pos), anew.line_of(pos)), "{pos:?}");
            }
            for line in 0..=anew.len() {
                assert_eq!(lines.before(line), anew.before(line), "{line}");
                assert_eq!(lines.place(line as f32 + 0.4), anew.place(line as f32 + 0.4), "{line}");
            }
        };
        let last = Pos::new(699, 0);
        let edits = [
            (Pos::new(0, 0)..Pos::new(0, 0), "「新しい台詞」".to_string()),
            (Pos::new(254, 0)..Pos::new(258, 0), "結合\n\n𠮷e\u{301}abc".into()),
            (Pos::new(512, 0)..Pos::new(512, 0), "あ\n".repeat(300)),
            (Pos::new(200, 0)..Pos::new(520, 0), String::new()),
            (last..last, "末尾".into()),
        ];
        let steps = edits.len();
        for (range, with) in edits {
            let new: Vec<Paragraph> = with.split('\n').map(Paragraph::new).collect();
            b.replace(StepKind::Command, range.clone(), &new, InsertMode::Typed, Selection::caret(range.start));
            follow(&mut lines, &mut b);
        }
        for _ in 0..steps {
            b.undo();
        }
        follow(&mut lines, &mut b);
        assert_eq!(lines, before, "and the copy made first was left alone");
    }

    /// Enter in a full chunk halves it, or a chapter typed from its middle
    /// would leave a chunk for each paragraph.
    #[test]
    fn enter_leaves_no_scraps() {
        let mut lines = Lines::of(&Document::from_plain(&"あ\n".repeat(4 * CHUNK)));
        let para = Arc::new(Paragraph::new("い"));
        for i in 0..2 * CHUNK {
            let enter = Change { start: CHUNK + i, old: vec![para.clone()], new: vec![para.clone(), para.clone()] };
            assert!(lines.follow([&enter]));
        }
        assert!(lines.chunks.len() <= 10, "{}", lines.chunks.len());
    }

    /// The characters of each line, and whether it is dialogue.
    fn each_line(lines: &Lines) -> Vec<(u32, bool)> {
        let sums: Vec<Sum> = (0..=lines.len()).map(|line| lines.before(line)).collect();
        sums.windows(2).map(|w| (w[1].chars - w[0].chars, w[1].spoken > w[0].spoken)).collect()
    }

    #[test]
    fn letters_of_another_width_do_not_move_what_is_after_them() {
        let doc = Document::from_plain(&format!("　{}{}", "a".repeat(300), "あ".repeat(300)));
        let lines = Lines::of(&doc);
        let lead = "　".len();
        assert_eq!(lines.len(), 20);
        assert_eq!(lines.at(Pos::new(0, lead + 300)), 10.0, "the letters are half of the characters");
        assert_eq!(lines.place(10.0), Some(Pos::new(0, lead + 300)));
        let mixed = format!("{}\n{}", "abc漢字、é𠮷".repeat(40), "Ruqokuで書く「物語」。".repeat(25));
        for doc in [doc, Document::from_plain(&mixed)] {
            let lines = Lines::of(&doc);
            let mut before = 0;
            for (para, p) in doc.paragraphs().iter().enumerate() {
                let written = p.text.trim_start();
                let lead = p.text.len() - written.len();
                for (i, (off, _)) in written.char_indices().enumerate() {
                    let pos = Pos::new(para, lead + off);
                    assert_eq!(lines.line_of(pos), before + i / LINE, "{pos:?}");
                    let real = before as f32 + i as f32 / LINE as f32;
                    assert!((lines.at(pos) - real).abs() < 1.0, "{pos:?} is {real} lines down");
                    if i % LINE == 0 {
                        assert_eq!((lines.at(pos), lines.place(real)), (real, Some(pos)), "where a line begins");
                    }
                }
                before += written.chars().count().div_ceil(LINE);
            }
        }
    }

    #[test]
    fn an_edit_followed_leaves_the_lines_the_new_text_has() {
        let text = format!("　{}\n\n「{}」\n{}", "あ".repeat(45), "い".repeat(70), "ab漢字".repeat(20));
        let mut b = Buffer::new(Document::from_plain(&text), false, Sequence::new());
        let mut lines = Lines::of(b.doc());
        let mut follow = |b: &mut Buffer, what: &str| {
            let delta = b.take_delta().expect(what);
            assert!(lines.follow(delta.changes()), "{what}");
            assert_eq!(lines, Lines::of(b.doc()), "{what}");
        };
        let steps = [
            ("a character", Pos::new(0, 6)..Pos::new(0, 6), "う"),
            ("a line more", Pos::new(2, 3)..Pos::new(2, 3), "「長い台詞」と言って、それから長く話し続けた。"),
            ("words cut", Pos::new(3, 0)..Pos::new(3, 16), ""),
            ("three paragraphs", Pos::new(1, 0)..Pos::new(1, 0), "「はい」\n\nabcdefghijklmnopqrstuvwxyzあいうえお"),
            ("three paragraphs made one", Pos::new(0, 9)..Pos::new(2, 0), ""),
        ];
        let count = steps.len();
        for (what, range, with) in steps {
            let frag: Vec<Paragraph> = with.split('\n').map(Paragraph::new).collect();
            let at = Selection::caret(range.start);
            b.replace(StepKind::Command, range, &frag, InsertMode::Typed, at);
            follow(&mut b, what);
        }
        for _ in 0..count {
            b.undo();
        }
        follow(&mut b, "all of it taken back at once");
        assert_eq!(b.doc().plain_text(), text);
        b.reset(Document::new());
        follow(&mut b, "nothing left");

        let far = Change { start: 7, old: vec![Default::default()], new: Vec::new() };
        assert!(!Lines::default().follow([&far]), "a change of another text");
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
    fn a_bar_is_as_full_as_the_lines_it_stands_for() {
        let paras = (0..400).map(|i| match i % 4 {
            0 => "　".to_string() + &"あ".repeat(20 + i % 90),
            1 => format!("「{}」", "い".repeat(i % 50)),
            2 => String::new(),
            _ => "ab漢字".repeat(i % 23),
        });
        let doc = Document::from_plain(&paras.collect::<Vec<_>>().join("\n"));
        let lines = Lines::of(&doc);
        let each = each_line(&lines);
        assert_eq!(each.iter().map(|(chars, _)| *chars as usize).sum::<usize>(), lines.chars());
        let whole = Scene { chars: lines.chars(), target: 0, lines: lines.len() };
        for width in [200.0, 700.0, 4000.0] {
            for bar in Plan::new(&[chapter(&[whole])], 0, width).bars(0, &lines) {
                let of = &each[bar.lines.clone()];
                let full = of.iter().map(|(chars, _)| *chars as f32 / LINE as f32).sum::<f32>() / of.len() as f32;
                let spoken = of.iter().filter(|(_, spoken)| *spoken).count() as f32 / of.len() as f32;
                assert!((bar.full - full).abs() < 1e-3 && (bar.spoken - spoken).abs() < 1e-3, "{bar:?}");
            }
        }
    }

    #[test]
    fn only_scenes_shown_one_after_the_other_in_the_book_too_are_one_stretch() {
        let plan = Plan::new(&[chapter(&[scene(300, 0), scene(3000, 0), scene(600, 0), scene(0, 0)])], 0, 1500.0);
        let [a, b, c, d] = plan.scenes[..] else { panic!("four scenes") };
        let whole = |i: usize| (i, 0.0..plan.scenes[i].scene.lines as f32);
        let ends = |shown: &[(usize, Range<f32>)]| plan.stretches(shown.iter().cloned());
        assert_eq!(ends(&[whole(0), whole(1), whole(2)]), [a.x..c.x + c.written]);
        assert_eq!(ends(&[whole(0), whole(2)]), [a.x..a.x + a.written, c.x..c.x + c.written], "not what is between");
        let part = [(1, 50.0..100.0), (0, 0.0..5.0)];
        let (half, early) = (b.x + b.written / 2.0, a.x + a.written / 2.0);
        assert_eq!(ends(&part), [half..b.x + b.written, a.x..early], "in another order than the book's");
        assert_eq!(ends(&[(2, 10.0..20.0), whole(3)]), [c.x + c.written / 2.0..d.x + d.width], "a scene to be written");
        assert!(ends(&[(9, 0.0..1.0)]).is_empty(), "one that isn't on the band");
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
