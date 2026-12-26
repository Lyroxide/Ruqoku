//! Paragraph layout, in axis-neutral coordinates.
//!
//! *Inline* runs along the line, *block* across lines. Line `i` occupies the
//! band `[i·pitch, (i+1)·pitch)`; its em box is the end of the band and the
//! gap before it holds ruby and emphasis marks. Only the painter
//! maps to screen coordinates:
//!
//! | mode       | x                | y              |
//! |------------|------------------|----------------|
//! | horizontal | left + inline    | top + block    |
//! | vertical   | right − block    | top + inline   |

mod again;

use std::cell::OnceCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, LazyLock, Mutex, RwLock};

use icu_properties::CodePointMapData;
use icu_properties::props::VerticalOrientation;
use icu_segmenter::options::{LineBreakOptions, LineBreakStrictness};
use icu_segmenter::{LineSegmenter, LineSegmenterBorrowed};

use ruqoku_core::doc::{ExplicitMark, Mark, Paragraph, Span, SpanKind};
use ruqoku_core::project::WritingMode;
use ruqoku_core::settings::Tcy;
use ruqoku_core::text::{self, Strictness};

use crate::fonts::{Face, FaceId, FontRegistry};
use crate::shaping::{Dir, SGlyph, ShapeCache, Shaper};

pub use again::LONG;

#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub mode: WritingMode,
    /// The primary face first, then the fallback chain.
    pub chain: Vec<FaceId>,
    pub size: f32,
    pub pitch: f32,
    /// Letter spacing in em.
    pub letter_spacing: f32,
    /// Line length along the inline axis, in pixels.
    pub line_length: f32,
    pub strictness: Strictness,
    pub hanging: bool,
    pub tcy: Tcy,
    pub standard_mark: ExplicitMark,
}

/// The size below which ruby over small text is raised.
pub const RUBY_LEAST: f32 = 10.0;

impl Style {
    pub fn vertical(&self) -> bool {
        self.mode == WritingMode::Vertical
    }
    /// The gap between lines that holds annotations.
    pub fn gap(&self) -> f32 {
        (self.pitch - self.size).max(0.0)
    }
    /// Ruby and emphasis size: half the base, confined to the gap. Over
    /// small text it is raised toward [`RUBY_LEAST`], but never
    /// past 60% of the base, so a reading stays legible on screen and still
    /// reads as a reading.
    pub fn ruby_size(&self) -> f32 {
        (self.size * 0.5).max(RUBY_LEAST.min(self.size * 0.6)).min(self.gap()).max(1.0)
    }
    /// A hash for layout caches.
    pub fn key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.mode.hash(&mut h);
        self.chain.hash(&mut h);
        for f in [self.size, self.pitch, self.letter_spacing, self.line_length] {
            f.to_bits().hash(&mut h);
        }
        self.strictness.hash(&mut h);
        self.hanging.hash(&mut h);
        (self.tcy as u8).hash(&mut h);
        self.standard_mark.hash(&mut h);
        h.finish()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum GlyphKind {
    /// The framework's glyph call; `(inline, block)` is the paint origin.
    Upright,
    /// Rotated 90° clockwise; `(inline, block)` is the pen origin on the
    /// baseline, the outline mapping `(gx, gy) → (inline + gx·s, block − gy·s)`.
    Sideways,
    /// A colour emoji cluster, with its text, in a one-em cell at `(inline, block)`.
    /// The text is carried because ruby glyphs come from the reading.
    Emoji(Arc<str>),
    /// A missing-glyph box for this character.
    Tofu(char),
}

/// In the order a layout has their glyphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    Base,
    Ruby,
    Mark,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PGlyph {
    pub kind: GlyphKind,
    pub layer: Layer,
    pub face: FaceId,
    pub glyph: u32,
    pub size: f32,
    pub inline: f32,
    /// From the start of its cluster's line.
    pub block: f32,
    /// The base cluster it belongs to, as an index into `clusters`: its own,
    /// or for ruby and emphasis marks the one they annotate.
    pub cluster: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClusterBox {
    pub start: u32,
    pub end: u32,
    pub line: u32,
    pub inline0: f32,
    pub inline1: f32,
    /// Horizontal-in-vertical digit: its block range in reading order, from
    /// the start of its line.
    pub tcy: Option<(f32, f32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub start: usize,
    pub end: usize,
    pub first_cluster: usize,
    pub extent: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RubyBox {
    pub span: usize,
    pub line: u32,
    pub inline0: f32,
    pub inline1: f32,
    pub block0: f32,
    pub block1: f32,
    pub truncated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Affinity {
    /// At a soft wrap, the end of the earlier line.
    Upstream,
    #[default]
    Downstream,
}

/// A caret: a bar across the line at `inline`, or inside a horizontal-in-vertical cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Caret {
    pub line: usize,
    pub inline: f32,
    /// The em box of the line along the block axis.
    pub block0: f32,
    pub block1: f32,
    /// Inside a horizontal-in-vertical cell: (block, inline0, inline1) of a bar along the line.
    pub in_cell: Option<(f32, f32, f32)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParagraphLayout {
    pub lines: Vec<Line>,
    pub clusters: Vec<ClusterBox>,
    /// By layer, and in the order of the text within each.
    pub glyphs: Vec<PGlyph>,
    pub rubies: Vec<RubyBox>,
    pub pitch: f32,
    pub size: f32,
    pub trail: Trail,
}

/// What [`Engine::relayout`] has to know of how a layout came about, in byte
/// offsets.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trail {
    /// Where each run of text that was shaped as one starts.
    runs: Vec<u32>,
    /// How far into the text each line's end was chosen by. [`TO_THE_END`]
    /// where it was by there being no more.
    looked: Vec<u32>,
}

const TO_THE_END: u32 = u32::MAX;

pub struct Engine {
    pub fonts: Arc<FontRegistry>,
    cache: Mutex<ShapeCache>,
    tr_vertical_alternate: RwLock<HashMap<(FaceId, char), bool>>,
}

impl Engine {
    pub fn new(fonts: Arc<FontRegistry>) -> Self {
        Engine { fonts, cache: Mutex::new(ShapeCache::default()), tr_vertical_alternate: RwLock::new(HashMap::new()) }
    }

    fn tr_has_alternate_map<'a>(
        &'a self,
        read: &mut Option<std::sync::RwLockReadGuard<'a, HashMap<(FaceId, char), bool>>>,
        face: &Face,
        c: char,
    ) -> bool {
        if read.is_none() {
            *read = Some(self.tr_vertical_alternate.read().unwrap());
        }
        if let Some(&v) = read.as_ref().unwrap().get(&(face.id, c)) {
            return v;
        }
        *read = None;
        let nominal = face.glyph_for(c);
        let g = crate::shaping::shape(face, Dir::Ttb, c.encode_utf8(&mut [0; 4]));
        let v = g.len() == 1 && Some(g[0].glyph) != nominal;
        self.tr_vertical_alternate.write().unwrap().insert((face.id, c), v);
        v
    }

    pub fn cache_stats(&self) -> (u64, u64) {
        let c = self.cache.lock().unwrap();
        (c.hits, c.misses)
    }

    pub fn layout(&self, para: &Paragraph, style: &Style) -> ParagraphLayout {
        self.layout_paragraph(para, style, false)
    }

    /// [`ParagraphLayout::extent`] of the paragraph, without placing its
    /// glyphs: for rows out of view, measured on another thread.
    pub fn measure_extent(&self, para: &Paragraph, style: &Style) -> f32 {
        let set = self.shape_paragraph(Shaper::passing(&self.cache), para, style, false);
        Breaker::new(&para.text, &set, style).lines().len() as f32 * style.pitch
    }

    pub(crate) fn layout_paragraph(&self, para: &Paragraph, style: &Style, grid: bool) -> ParagraphLayout {
        let set = self.shape_paragraph(Shaper::new(&self.cache), para, style, grid);
        let ends = Breaker::new(&para.text, &set, style).lines();
        let mut out = position(para, &set, (0, 0), &ends, style);
        out.trail.runs = set.base.runs;
        out
    }

    /// The paragraph in one line of any length.
    fn shape_paragraph(&self, mut shaper: Shaper, para: &Paragraph, style: &Style, grid: bool) -> Unbroken {
        let faces: Vec<Arc<Face>> = style.chain.iter().map(|&f| self.fonts.face(f)).collect();
        let mut base = self.shape_text(&mut shaper, &para.text, style.size, style, &faces, style.tcy, &para.spans);
        if grid {
            // A manuscript cell holds one grapheme, or one combined group of digits.
            for g in &mut base.glyphs {
                let i = g.cluster as usize;
                if !matches!(base.kinds[i], CK::Tcy { .. }) {
                    g.d_inline += (style.size - base.adv[i]) / 2.;
                }
            }
            for (width, kind) in base.adv.iter_mut().zip(&base.kinds) {
                if !matches!(kind, CK::Tcy { .. }) {
                    *width = style.size;
                }
            }
        }
        let ruby_size = style.ruby_size();
        let rubies: Vec<(usize, Shaped)> = para
            .spans
            .iter()
            .enumerate()
            .filter_map(|(i, s)| match &s.kind {
                SpanKind::Ruby(r) => Some((i, self.shape_text(&mut shaper, r, ruby_size, style, &faces, Tcy::Off, &[]))),
                _ => None,
            })
            .collect();
        let units = measure(para, &base, &rubies, style, grid);
        Unbroken { faces, base, rubies, units }
    }

    #[allow(clippy::too_many_arguments, reason = "the base and the readings of a paragraph differ in most of them")]
    fn shape_text(
        &self,
        shaper: &mut Shaper,
        s: &str,
        size: f32,
        style: &Style,
        faces: &[Arc<Face>],
        tcy: Tcy,
        spans: &[Span],
    ) -> Shaped {
        let bounds = text::grapheme_boundaries(s);
        let n = bounds.len() - 1;
        let vertical = style.vertical();
        let vo = CodePointMapData::<VerticalOrientation>::new();
        let mut tr_guard = None;
        let mut kinds: Vec<CK> = Vec::with_capacity(n);
        for i in 0..n {
            let g = &s[bounds[i]..bounds[i + 1]];
            let c = g.chars().next().unwrap();
            let single = g.len() == c.len_utf8();
            let k = if c == '\t' {
                CK::Tab
            } else if text::is_emoji_cluster(g) {
                CK::Emoji
            } else {
                let covered = if single && !crate::fonts::is_ignorable(c) {
                    faces.iter().position(|f| f.covers_char(c))
                } else {
                    faces.iter().position(|f| f.covers(g))
                };
                match covered {
                    None => CK::Tofu,
                    Some(fi) => {
                        let orient = if !vertical {
                            Orient::Upright
                        } else {
                            let v = if is_upright_letter(c) { VerticalOrientation::Upright } else { vo.get(c) };
                            if v == VerticalOrientation::Rotated {
                                Orient::Sideways
                            } else if v == VerticalOrientation::TransformedRotated {
                                if self.tr_has_alternate_map(&mut tr_guard, &faces[fi], c) {
                                    Orient::Upright
                                } else {
                                    Orient::Sideways
                                }
                            } else {
                                Orient::Upright
                            }
                        };
                        CK::Text { face: fi as u8, orient }
                    }
                }
            };
            kinds.push(k);
        }
        drop(tr_guard);
        let mut tcy_groups = if vertical { text::tcy_groups(s, &bounds, tcy, spans) } else { Vec::new() };
        tcy_groups.retain(|r| r.clone().all(|k| matches!(kinds[k], CK::Text { .. })));
        for (gi, r) in tcy_groups.iter().enumerate() {
            for k in r.clone() {
                kinds[k] = CK::Tcy { group: gi as u32 };
            }
        }

        let mut adv = vec![0f32; n];
        let mut glyphs: Vec<RelGlyph> = Vec::with_capacity(n);
        let mut runs = Vec::new();
        let em = size;
        let mut i = 0;
        while i < n {
            match kinds[i] {
                CK::Tab => {
                    i += 1;
                }
                k @ (CK::Emoji | CK::Tofu) => {
                    adv[i] = em;
                    let g = &s[bounds[i]..bounds[i + 1]];
                    let kind = if k == CK::Emoji {
                        GlyphKind::Emoji(Arc::from(g))
                    } else {
                        GlyphKind::Tofu(g.chars().next().unwrap())
                    };
                    glyphs.push(RelGlyph {
                        cluster: i as u32,
                        kind,
                        face: faces[0].id,
                        glyph: 0,
                        size: em,
                        d_inline: 0.0,
                        d_block: 0.0,
                    });
                    i += 1;
                }
                CK::Tcy { group } => {
                    let r = tcy_groups[group as usize].clone();
                    shape_tcy(shaper, s, &bounds, r.clone(), size, faces, &mut adv, &mut glyphs);
                    i = r.end;
                }
                CK::Text { face, orient } => {
                    runs.push(bounds[i] as u32);
                    let j = next_text_run_end(s, &bounds, &kinds, i);
                    let f = &faces[face as usize];
                    let dir = if vertical && orient == Orient::Upright { Dir::Ttb } else { Dir::Ltr };
                    let run_text = &s[bounds[i]..bounds[j]];
                    let shaped = shaper.shape(f, dir, run_text);
                    place_run(f, dir, vertical, size, &shaped, &bounds, i, j, &mut adv, &mut glyphs);
                    i = j;
                }
            }
        }
        Shaped { bounds, kinds, adv, glyphs, tcy_groups, runs }
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "the caller's shaping buffers and parameters; a struct would exist only for this call"
)]
fn shape_tcy(
    shaper: &mut Shaper,
    s: &str,
    bounds: &[usize],
    r: Range<usize>,
    size: f32,
    faces: &[Arc<Face>],
    adv: &mut [f32],
    glyphs: &mut Vec<RelGlyph>,
) {
    const TCY_CELL_FILL_RATIO: f32 = 0.95;
    let t = &s[bounds[r.start]..bounds[r.end]];
    let f = faces.iter().find(|f| f.covers(t)).unwrap_or(&faces[0]);
    let shaped = shaper.shape(f, Dir::Ltr, t);
    let s0 = size / f.upem;
    let natural: f32 = shaped.iter().map(|g| g.x_advance).sum::<f32>() * s0;
    let max_tcy_width = size * TCY_CELL_FILL_RATIO;
    let k = if natural > max_tcy_width { max_tcy_width / natural } else { 1.0 };
    let sk = s0 * k;
    let gs = size * k;
    let w = natural * k;
    let baseline = size / 2.0 + (f.ascender + f.descender) / 2.0 * gs;
    let mut pen = 0.0;
    for g in shaped.iter() {
        glyphs.push(RelGlyph {
            cluster: r.start as u32,
            kind: GlyphKind::Upright,
            face: f.id,
            glyph: g.glyph,
            size: gs,
            d_inline: baseline - g.y_offset * sk,
            d_block: size / 2.0 + w / 2.0 - (pen + g.x_offset) * sk,
        });
        pen += g.x_advance;
    }
    adv[r.start] = size;
    adv[r.start + 1..r.end].fill(0.0);
}

const ANCHOR_SHAPING_RUN_CLUSTERS: usize = 48;
const SOFT_SHAPING_RUN_CLUSTERS: usize = 96;
const MAX_SHAPING_RUN_CLUSTERS: usize = 256;

fn next_text_run_end(s: &str, bounds: &[usize], kinds: &[CK], start: usize) -> usize {
    let mut j = start + 1;
    while j < kinds.len() && kinds[j] == kinds[start] && j - start < MAX_SHAPING_RUN_CLUSTERS {
        let len = j - start;
        if len >= ANCHOR_SHAPING_RUN_CLUSTERS && anchor_cut(s, bounds, j) {
            break;
        }
        if len >= SOFT_SHAPING_RUN_CLUSTERS && safe_cut(s, bounds, j) {
            break;
        }
        j += 1;
    }
    j
}

fn anchor_cut(s: &str, bounds: &[usize], j: usize) -> bool {
    let prev = s[..bounds[j]].chars().next_back();
    let next = s[bounds[j]..].chars().next();
    match (prev, next) {
        (
            Some('。' | '、' | '！' | '？' | '」' | '』' | '）' | '　' | '…'),
            Some(b),
        ) => (b as u32) >= 0x3000,
        _ => false,
    }
}

fn safe_cut(s: &str, bounds: &[usize], j: usize) -> bool {
    let prev = s[..bounds[j]].chars().next_back();
    let next = s[bounds[j]..].chars().next();
    match (prev, next) {
        // Between words too, or a run of Latin text would be cut in the
        // middle of one, and each time elsewhere as the text before it grows.
        (Some(a), Some(b)) => ((a as u32) >= 0x3000 && (b as u32) >= 0x3000) || again::settled(s, bounds[j]),
        _ => false,
    }
}

fn distribute_ligature_advances(
    first: usize,
    len: usize,
    scale: f32,
    sums: &[f32],
    has_glyph: &[bool],
    adv: &mut [f32],
) -> Vec<usize> {
    let mut owner: Vec<usize> = (first..first + len).collect();
    let mut k = 0;
    while k < len {
        if has_glyph[k] {
            let mut m = k + 1;
            while m < len && !has_glyph[m] {
                m += 1;
            }
            let share = sums[k] / (m - k) as f32;
            for x in k..m {
                adv[first + x] = share * scale;
                owner[x] = first + k;
            }
            k = m;
        } else {
            adv[first + k] = 0.0;
            k += 1;
        }
    }
    owner
}

#[allow(
    clippy::too_many_arguments,
    reason = "the caller's shaping buffers and parameters; a struct would exist only for this call"
)]
fn place_run(
    f: &Face,
    dir: Dir,
    vertical: bool,
    size: f32,
    shaped: &[SGlyph],
    bounds: &[usize],
    first: usize,
    end: usize,
    adv: &mut [f32],
    out: &mut Vec<RelGlyph>,
) {
    let s = size / f.upem;
    let base = bounds[first];
    let len = end - first;
    // Fast path for the 1:1 non-ligature case (99%+ of Japanese runs): avoids
    // 5 temporary Vec allocations, binary searches and sorting per run.
    let one_to_one =
        shaped.len() == len && shaped.iter().enumerate().all(|(k, g)| g.cluster as usize == bounds[first + k] - base);
    if one_to_one {
        let baseline = f.baseline_in_em() * size;
        let rot_baseline = size / 2.0 + (f.ascender + f.descender) / 2.0 * size;
        for (k, g) in shaped.iter().enumerate() {
            let a = if dir == Dir::Ttb { -g.y_advance } else { g.x_advance };
            adv[first + k] = a * s;
            let (d_inline, d_block, kind) = match (vertical, dir) {
                (false, _) => (g.x_offset * s, baseline - g.y_offset * s, GlyphKind::Upright),
                (true, Dir::Ttb) => (-g.y_offset * s, size / 2.0 - g.x_offset * s, GlyphKind::Upright),
                (true, Dir::Ltr) => (g.x_offset * s, rot_baseline - g.y_offset * s, GlyphKind::Sideways),
            };
            out.push(RelGlyph {
                cluster: (first + k) as u32,
                kind,
                face: f.id,
                glyph: g.glyph,
                size,
                d_inline,
                d_block,
            });
        }
        return;
    }
    let cluster_of = |c: u32| -> usize {
        let abs = base + c as usize;
        let k = bounds[first..=end].partition_point(|&b| b <= abs);
        (first + k.saturating_sub(1)).min(end - 1)
    };
    let mut per: Vec<(usize, &SGlyph)> = shaped.iter().map(|g| (cluster_of(g.cluster), g)).collect();
    per.sort_by_key(|(c, _)| *c);
    let advance = |g: &SGlyph| if dir == Dir::Ttb { -g.y_advance } else { g.x_advance };
    let len = end - first;
    let mut sums = vec![0f32; len];
    let mut has_glyph = vec![false; len];
    for &(c, g) in &per {
        let idx = c - first;
        sums[idx] += advance(g);
        has_glyph[idx] = true;
    }
    let owner = distribute_ligature_advances(first, len, s, &sums, &has_glyph, adv);
    let mut pen_in = vec![0.0f32; len];
    let baseline = f.baseline_in_em() * size;
    let rot_baseline = size / 2.0 + (f.ascender + f.descender) / 2.0 * size;
    for (c, g) in per {
        let own = owner[c - first];
        let pen = &mut pen_in[own - first];
        let (d_inline, d_block, kind) = match (vertical, dir) {
            (false, _) => ((*pen + g.x_offset) * s, baseline - g.y_offset * s, GlyphKind::Upright),
            (true, Dir::Ttb) => (-(-*pen + g.y_offset) * s, size / 2.0 - g.x_offset * s, GlyphKind::Upright),
            (true, Dir::Ltr) => ((*pen + g.x_offset) * s, rot_baseline - g.y_offset * s, GlyphKind::Sideways),
        };
        out.push(RelGlyph { cluster: own as u32, kind, face: f.id, glyph: g.glyph, size, d_inline, d_block });
        *pen += advance(g);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Orient {
    Upright,
    Sideways,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CK {
    Text { face: u8, orient: Orient },
    Emoji,
    Tab,
    Tofu,
    Tcy { group: u32 },
}

#[derive(Clone, Debug)]
struct RelGlyph {
    cluster: u32,
    kind: GlyphKind,
    face: FaceId,
    glyph: u32,
    size: f32,
    d_inline: f32,
    d_block: f32,
}

struct Shaped {
    bounds: Vec<usize>,
    kinds: Vec<CK>,
    adv: Vec<f32>,
    glyphs: Vec<RelGlyph>,
    tcy_groups: Vec<Range<usize>>,
    /// The byte each run of text starts at.
    runs: Vec<u32>,
}

impl Shaped {
    fn n(&self) -> usize {
        self.bounds.len() - 1
    }
}

#[derive(Clone, Debug)]
enum UKind {
    Plain,
    Tab,
    Tcy,
    Ruby { span: usize, ruby: usize, base_adv: f32, fit: FittedRuby, grid: bool },
}

#[derive(Clone, Debug)]
struct Unit {
    clusters: Range<usize>,
    /// The advance inside a line, where any ruby overhang applies.
    adv: f32,
    /// How far a ruby overhangs the unit before and the unit after it.
    /// Each is given back to the advance where that side is a line edge.
    before: f32,
    after: f32,
    kind: UKind,
}

impl Unit {
    fn new(clusters: Range<usize>, adv: f32, kind: UKind) -> Self {
        Unit { clusters, adv, before: 0.0, after: 0.0, kind }
    }
}

#[derive(Clone, Copy)]
struct RubySpan {
    span: usize,
    ruby: usize,
    end: usize,
}

#[derive(Clone, Debug)]
struct FittedRuby {
    part: Range<usize>,
    compress: f32,
    truncated: bool,
    advance: f32,
}

/// A paragraph shaped and measured, its lines not yet broken.
struct Unbroken {
    faces: Vec<Arc<Face>>,
    base: Shaped,
    /// Each reading with its span.
    rubies: Vec<(usize, Shaped)>,
    units: Vec<Unit>,
}

impl Unbroken {
    /// The byte `unit` starts at, or the end of the text past the last.
    fn byte_at(&self, unit: usize) -> usize {
        self.base.bounds[self.units.get(unit).map_or(self.base.n(), |u| u.clusters.start)]
    }

    /// The first unit to start at `byte` or after it.
    fn unit_at(&self, byte: usize) -> usize {
        self.units.partition_point(|u| self.base.bounds[u.clusters.start] < byte)
    }
}

fn measure(para: &Paragraph, base: &Shaped, rubies: &[(usize, Shaped)], style: &Style, grid: bool) -> Vec<Unit> {
    let n = base.n();
    let ls = style.letter_spacing * style.size;
    let cadv = |i: usize| base.adv[i] + ls;
    if rubies.is_empty() {
        let mut units = Vec::with_capacity(n);
        let mut i = 0;
        while i < n {
            match base.kinds[i] {
                CK::Tab => {
                    units.push(Unit::new(i..i + 1, 0.0, UKind::Tab));
                    i += 1;
                }
                CK::Tcy { group } => {
                    let r = base.tcy_groups[group as usize].clone();
                    units.push(Unit::new(r.clone(), style.size + ls, UKind::Tcy));
                    i = r.end;
                }
                _ => {
                    units.push(Unit::new(i..i + 1, cadv(i), UKind::Plain));
                    i += 1;
                }
            }
        }
        return units;
    }
    let mut ruby_at: Vec<Option<RubySpan>> = vec![None; n];
    for (ri, (si, _)) in rubies.iter().enumerate() {
        let sp = &para.spans[*si];
        let a = base.bounds.partition_point(|&b| b < sp.start);
        let b = base.bounds.partition_point(|&b| b < sp.end);
        if a < b && a < n {
            ruby_at[a] = Some(RubySpan { span: *si, ruby: ri, end: b.min(n) });
        }
    }
    let mut units = Vec::with_capacity(n);
    let mut i = 0;
    while i < n {
        if let Some(RubySpan { span, ruby: ri, end }) = ruby_at[i] {
            let rs = &rubies[ri].1;
            let base_adv: f32 = (i..end).map(cadv).sum();
            // A reading too long for the line is squeezed or cut, never the base.
            let parts = if base_adv <= style.line_length || end - i < 2 {
                1
            } else {
                let unit = if grid { base_adv } else { base_adv.max(rs.adv.iter().sum()) };
                ((unit / style.line_length).ceil() as usize).clamp(2, end - i)
            };
            let nb = end - i;
            let nr = rs.n();
            let mut r0 = 0;
            for p in 0..parts {
                let b0 = i + nb * p / parts;
                let b1 = i + nb * (p + 1) / parts;
                let r1 = if p + 1 == parts { nr } else { (nr * (b1 - i) / nb).max(r0) };
                let badv: f32 = (b0..b1).map(cadv).sum();
                // A grid breaks on the base alone. Fit the reading once both line edges are known.
                let fit = fit_ruby(&rs.adv, r0..r1, if grid { f32::INFINITY } else { style.line_length });
                let advance = if grid { badv } else { badv.max(fit.advance) };
                let kind = UKind::Ruby { span, ruby: ri, base_adv: badv, fit, grid };
                units.push(Unit::new(b0..b1, advance, kind));
                r0 = r1;
            }
            i = end;
            continue;
        }
        match base.kinds[i] {
            CK::Tab => units.push(Unit::new(i..i + 1, 0.0, UKind::Tab)),
            CK::Tcy { group } => {
                let r = base.tcy_groups[group as usize].clone();
                units.push(Unit::new(r.clone(), style.size + ls, UKind::Tcy));
                i = r.end;
                continue;
            }
            _ => units.push(Unit::new(i..i + 1, cadv(i), UKind::Plain)),
        }
        i += 1;
    }
    if !grid {
        overhang(&mut units, para, base, style);
    }
    units
}

/// Whether ruby may overhang this character (JLREQ §3.3): kana,
/// small kana and the prolonged sound mark, whose reading can't be taken for
/// the neighbour's own; and full-width brackets, commas and full stops, on
/// either side of the base: inside a pair the reading crosses the bracket's
/// ink, outside it the half em of space the bracket or stop leaves beside
/// the base. Kanji, ヶ and everything else take none.
fn takes_overhang(c: char) -> bool {
    let kana = matches!(c, '\u{3041}'..='\u{3096}' | '\u{30A1}'..='\u{30FA}' | 'ー' | '\u{31F0}'..='\u{31FF}');
    if kana {
        return !text::is_kanji(c);
    }
    let full_width = !c.is_ascii() && !matches!(c, '‘' | '’' | '“' | '”' | '«' | '»');
    full_width && (text::is_opening_bracket(c) || text::is_closing_bracket(c) || text::is_hanging(c))
}

/// Whether a cluster carries its emphasis span's mark.
fn carries_mark(g: &str) -> bool {
    !text::is_whitespace_cluster(g) && !g.chars().next().is_some_and(text::is_punctuation)
}

/// A ruby longer than its base overhangs each neighbour that takes it
/// by up to one ruby character, centred on the base as before; only what the
/// neighbours can't take widens the base. A neighbour that is another ruby's
/// base or carries an emphasis mark takes none, and one between two rubies is
/// shared so that their readings stay half a ruby character apart.
fn overhang(units: &mut [Unit], para: &Paragraph, base: &Shaped, style: &Style) {
    let mut marked = vec![false; base.n()];
    for sp in &para.spans {
        if !matches!(sp.kind, SpanKind::Emphasis(_)) {
            continue;
        }
        let a = base.bounds.partition_point(|&b| b < sp.start);
        let b = base.bounds.partition_point(|&b| b < sp.end).min(base.n());
        for (c, m) in marked.iter_mut().enumerate().take(b).skip(a) {
            *m = carries_mark(&para.text[base.bounds[c]..base.bounds[c + 1]]);
        }
    }
    let takes = |u: &Unit| -> bool {
        let c = u.clusters.start;
        matches!(u.kind, UKind::Plain)
            && !marked[c]
            && para.text[base.bounds[c]..].chars().next().is_some_and(takes_overhang)
    };
    let most = style.ruby_size();
    let apart = most / 2.0;
    let wants = |u: &Unit| match &u.kind {
        UKind::Ruby { base_adv, fit, .. } => ((fit.advance - base_adv) / 2.0).min(most),
        _ => 0.0,
    };
    // How much of each unit the reading before it already covers.
    let mut covered = vec![0f32; units.len()];
    for u in 0..units.len() {
        let side = wants(&units[u]);
        if side <= 0.0 {
            continue;
        }
        if u > 0 && takes(&units[u - 1]) {
            let prev = &units[u - 1];
            let room = if covered[u - 1] > 0.0 { prev.adv - covered[u - 1] - apart } else { prev.adv };
            units[u].before = side.min(room).max(0.0);
        }
        if u + 1 < units.len() && takes(&units[u + 1]) {
            let next = &units[u + 1];
            let shared = units.get(u + 2).is_some_and(|w| wants(w) > 0.0);
            let room = if shared { (next.adv - apart) / 2.0 } else { next.adv };
            units[u].after = side.min(room).max(0.0);
            covered[u + 1] = units[u].after;
        }
        units[u].adv -= units[u].before + units[u].after;
    }
}

/// The fixed grid can lend at most the adjoining cell's annotation space.
/// Two readings sharing that cell take half each. Never borrow past a line
/// edge or into another reading or emphasis mark.
fn grid_ruby_room(para: &Paragraph, base: &Shaped, line: &[Unit], i: usize, em: f32) -> (f32, f32) {
    let room = |unit: &Unit, beyond: Option<&Unit>| {
        let at = base.bounds[unit.clusters.start];
        let span = para.spans.partition_point(|s| s.end <= at);
        if para.spans.get(span).is_some_and(|s| s.start <= at) {
            return 0.0;
        }
        match beyond.map(|u| &u.kind) {
            Some(UKind::Ruby { base_adv, fit, .. }) if fit.advance > *base_adv => em / 2.0,
            _ => em,
        }
    };
    let mut prev = line[..i].iter().rev();
    let mut next = line[i + 1..].iter();
    let before = prev.next().map_or(0.0, |u| room(u, prev.next()));
    let after = next.next().map_or(em, |u| room(u, next.next()));
    (before, after)
}

fn fit_ruby(adv: &[f32], part: Range<usize>, line_length: f32) -> FittedRuby {
    let full: f32 = adv[part.clone()].iter().sum();
    let mut compress = 1.0;
    let mut truncated = false;
    let mut kept = part.clone();
    if full > line_length && line_length > 0.0 {
        compress = (line_length / full).max(0.5);
        if full * compress > line_length {
            truncated = true;
            let mut acc = 0.0;
            let mut k = part.start;
            while k < part.end && (acc + adv[k]) * compress <= line_length {
                acc += adv[k];
                k += 1;
            }
            kept = part.start..k.max(part.start + 1);
        }
    }
    let advance = adv[kept.clone()].iter().sum::<f32>() * compress;
    FittedRuby { part: kept, compress, truncated, advance }
}

fn tab_width(pen: f32, size: f32) -> f32 {
    let stop = size * 4.0;
    let next = ((pen / stop).floor() + 1.0) * stop;
    next - pen
}

static LINE_STRICT: LazyLock<LineSegmenterBorrowed<'static>> = LazyLock::new(|| {
    let mut opts = LineBreakOptions::default();
    opts.strictness = Some(LineBreakStrictness::Strict);
    LineSegmenter::new_auto(opts)
});
static LINE_NORMAL: LazyLock<LineSegmenterBorrowed<'static>> = LazyLock::new(|| {
    let mut opts = LineBreakOptions::default();
    opts.strictness = Some(LineBreakStrictness::Normal);
    LineSegmenter::new_auto(opts)
});
static LINE_LOOSE: LazyLock<LineSegmenterBorrowed<'static>> = LazyLock::new(|| {
    let mut opts = LineBreakOptions::default();
    opts.strictness = Some(LineBreakStrictness::Loose);
    LineSegmenter::new_auto(opts)
});

fn line_segmenter(s: Strictness) -> LineSegmenterBorrowed<'static> {
    match s {
        Strictness::Strict => *LINE_STRICT,
        Strictness::Normal => *LINE_NORMAL,
        Strictness::Loose => *LINE_LOOSE,
    }
}

/// Kana and kanji that a line may break beside whatever the strictness: not
/// small kana, nor a mark that belongs to the letter before it.
fn breaks_beside_letters(c: char) -> bool {
    match c {
        'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'っ' | 'ゃ' | 'ゅ' | 'ょ' | 'ゎ' => false,
        'ィ' | 'ゥ' | 'ェ' | 'ォ' | 'ッ' | 'ャ' | 'ュ' | 'ョ' | 'ヮ' => false,
        'あ'..='ゔ' | 'ア'..='ヴ' | '㐀'..='䶿' | '一'..='鿿' => true,
        _ => false,
    }
}

fn breaks_after(c: char) -> bool {
    breaks_beside_letters(c) || matches!(c, '。' | '、' | '」' | '』' | '）')
}

fn breaks_before(c: char) -> bool {
    breaks_beside_letters(c) || matches!(c, '「' | '『' | '（')
}

/// Kana and kanji, which stand upright in vertical text.
fn is_upright_letter(c: char) -> bool {
    matches!(c, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | '一'..='鿿')
}

/// Where a line ends.
#[derive(Clone, Copy)]
struct End {
    /// The unit it ends before.
    unit: usize,
    /// The first unit that had no part in the choice, one past the last if
    /// the text ran out.
    looked: usize,
}

struct Breaker<'a> {
    s: &'a str,
    set: &'a Unbroken,
    style: &'a Style,
    /// Only a break the two characters beside it don't settle takes going
    /// through the whole text.
    segmented: OnceCell<Vec<usize>>,
}

impl<'a> Breaker<'a> {
    fn new(s: &'a str, set: &'a Unbroken, style: &'a Style) -> Self {
        Breaker { s, set, style, segmented: OnceCell::new() }
    }

    fn lines(&self) -> Vec<End> {
        let mut ends = vec![self.line(0)];
        while let Some(end) = ends.last()
            && end.unit < self.set.units.len()
        {
            ends.push(self.line(end.unit));
        }
        ends
    }

    fn allowed(&self, k: usize) -> bool {
        if k == 0 || k >= self.set.units.len() {
            return true;
        }
        let b = self.set.byte_at(k);
        let prev = self.s[..b].chars().next_back();
        let next = self.s[b..].chars().next();
        if let Some(nc) = next
            && text::is_line_start_prohibited(nc, self.style.strictness)
        {
            return false;
        }
        if let Some(pc) = prev {
            if text::is_line_end_prohibited(pc) {
                return false;
            }
            if let Some(nc) = next {
                if text::is_inseparable(pc) && text::is_inseparable(nc) {
                    return false;
                }
                if breaks_after(pc) && breaks_before(nc) {
                    return true;
                }
            }
        }
        let segment = || line_segmenter(self.style.strictness).segment_str(self.s).collect();
        self.segmented.get_or_init(segment).binary_search(&b).is_ok()
    }

    /// The end of the line that starts with unit `start`. Nothing of the
    /// lines before it has a say.
    fn line(&self, start: usize) -> End {
        let (units, style) = (&self.set.units, self.style);
        let n = units.len();
        let span_of = |u: usize| match units.get(u).map(|x| &x.kind) {
            Some(UKind::Ruby { span, .. }) => Some(*span),
            _ => None,
        };
        // A span divided across lines starts a line of its own, so it is divided as few times as possible.
        let opens_divided =
            |u: usize| span_of(u).is_some_and(|sp| span_of(u + 1) == Some(sp) && (u == 0 || span_of(u - 1) != Some(sp)));
        let width = |u: usize, pen: f32| -> f32 {
            match units[u].kind {
                UKind::Tab => tab_width(pen, style.size),
                _ => units[u].adv,
            }
        };
        let limit = style.line_length + 0.01;
        let mut pen = 0.0;
        let mut i = start;
        while i < n {
            // A ruby overhangs nothing across a line edge, so the first
            // unit has its start side back, and each unit must fit with its end
            // side back in case it is the last.
            let lead = if i == start { units[i].before } else { 0.0 };
            let w = lead + width(i, pen);
            if i > start && (pen + w + units[i].after > limit || opens_divided(i)) {
                break;
            }
            pen += w;
            i += 1;
        }
        if i >= n {
            return End { unit: n, looked: n + 1 };
        }
        // Whether a line may end after unit `i` takes the one after it, and
        // how far a reading there overhangs the two after it.
        let looked = i + 3;
        let single = units[i].clusters.len() == 1 && matches!(units[i].kind, UKind::Plain);
        let c = self.s[self.set.byte_at(i)..].chars().next();
        let hangs = |c: char| c == ' ' || (style.hanging && text::is_hanging(c));
        if single && c.is_some_and(hangs) && self.allowed(i + 1) {
            return End { unit: i + 1, looked };
        }
        let mut k = i;
        while k > start && !self.allowed(k) {
            k -= 1;
        }
        End { unit: if k > start { k } else { i.max(start + 1) }, looked }
    }
}

/// Places the lines from the one numbered `first_line`, which starts with
/// unit `first_unit`. Everything but the number of a line counts from the
/// start of `para`.
fn position(
    para: &Paragraph,
    set: &Unbroken,
    (first_unit, first_line): (usize, usize),
    ends: &[End],
    style: &Style,
) -> ParagraphLayout {
    let Unbroken { faces, base, rubies, units } = set;
    let ls = style.letter_spacing * style.size;
    let gap = style.gap();
    let ruby_size = style.ruby_size();
    let mut out = ParagraphLayout { pitch: style.pitch, size: style.size, ..Default::default() };
    let c0 = units.get(first_unit).map_or(0, |u| u.clusters.start);
    let c1 = ends.last().and_then(|e| units[..e.unit].last()).map_or(c0, |u| u.clusters.end);
    let mut boxes: Vec<ClusterBox> = Vec::with_capacity(c1 - c0);
    let mut ruby_glyphs: Vec<PGlyph> = Vec::new();
    let mut ustart = first_unit;
    for (li, end) in (first_line..).zip(ends) {
        let uend = end.unit;
        let em_start = li as f32 * style.pitch + gap;
        let first_cluster = c0 + boxes.len();
        let mut pen = 0.0f32;
        for (k, u) in units[ustart..uend].iter().enumerate() {
            match &u.kind {
                UKind::Plain => {
                    let c = u.clusters.start;
                    boxes.push(cbox(base, c, li, pen, pen + base.adv[c] + ls));
                    pen += u.adv;
                }
                UKind::Tab => {
                    let w = tab_width(pen, style.size);
                    boxes.push(cbox(base, u.clusters.start, li, pen, pen + w));
                    pen += w;
                }
                UKind::Tcy => {
                    for c in u.clusters.clone() {
                        boxes.push(cbox(base, c, li, pen, pen + style.size));
                    }
                    pen += u.adv;
                }
                UKind::Ruby { span: si, ruby, base_adv, fit, grid } => {
                    // The reading is centred on its base and reaches
                    // over the neighbours by `before` and `after`, except
                    // across a line edge, where it is flush with the line.
                    let full = u.adv + u.before + u.after;
                    let before = if k == 0 { 0.0 } else { u.before };
                    let after = if ustart + k + 1 == uend { 0.0 } else { u.after };
                    let origin = pen - before;
                    let mut cur = origin + (full - base_adv) / 2.0;
                    for c in u.clusters.clone() {
                        boxes.push(cbox(base, c, li, cur, cur + base.adv[c] + ls));
                        cur += base.adv[c] + ls;
                    }
                    let rs = &rubies[*ruby].1;
                    let (r0, scale) = if *grid && fit.advance > full {
                        let (lead, trail) = grid_ruby_room(para, base, &units[ustart..uend], k, style.size);
                        let start = pen - lead;
                        let end = (pen + full + trail).min(style.line_length);
                        let length = fit.advance.min(end - start);
                        let centered = pen + (full - length) / 2.0;
                        (centered.min(end - length).max(start), length / fit.advance)
                    } else {
                        (origin + (full - fit.advance) / 2.0, 1.0)
                    };
                    let ruby_em = gap - ruby_size * scale;
                    let compress = fit.compress * scale;
                    let part = &fit.part;
                    let mut rpen = 0.0;
                    let mut starts = vec![0f32; rs.n() + 1];
                    for (k, start) in starts.iter_mut().enumerate().take(rs.n()) {
                        *start = rpen;
                        if part.contains(&k) {
                            rpen += rs.adv[k] * compress;
                        }
                    }
                    let first = part.start;
                    for g in &rs.glyphs {
                        let k = g.cluster as usize;
                        if !part.contains(&k) {
                            continue;
                        }
                        ruby_glyphs.push(PGlyph {
                            kind: g.kind.clone(),
                            layer: Layer::Ruby,
                            face: g.face,
                            glyph: g.glyph,
                            size: g.size * scale,
                            inline: r0 + (starts[k] - starts[first]) + g.d_inline * compress,
                            block: ruby_em + g.d_block * scale,
                            cluster: u.clusters.start as u32,
                        });
                    }
                    out.rubies.push(RubyBox {
                        span: *si,
                        line: li as u32,
                        inline0: r0,
                        inline1: r0 + fit.advance * scale,
                        block0: em_start - ruby_size * scale,
                        block1: em_start,
                        // At most three full-width kana per base cell (4 pt on the 12 pt grid).
                        truncated: fit.truncated || scale < 2.0 / 3.0,
                    });
                    pen += full - before - after;
                }
            }
        }
        let (start, stop) = if uend > ustart {
            (base.bounds[units[ustart].clusters.start], base.bounds[units[uend - 1].clusters.end])
        } else {
            (0, 0)
        };
        out.lines.push(Line { start, end: stop, first_cluster, extent: pen });
        out.trail.looked.push(if end.looked > units.len() { TO_THE_END } else { set.byte_at(end.looked) as u32 });
        ustart = uend;
    }
    let from = base.glyphs.partition_point(|g| (g.cluster as usize) < c0);
    let to = base.glyphs.partition_point(|g| (g.cluster as usize) < c1);
    let mut glyphs: Vec<PGlyph> = Vec::with_capacity(to - from + ruby_glyphs.len());
    for g in &base.glyphs[from..to] {
        glyphs.push(PGlyph {
            kind: g.kind.clone(),
            layer: Layer::Base,
            face: g.face,
            glyph: g.glyph,
            size: g.size,
            inline: boxes[g.cluster as usize - c0].inline0 + g.d_inline,
            block: gap + g.d_block,
            cluster: g.cluster,
        });
    }
    for r in &base.tcy_groups {
        if r.end <= c0 || r.start >= c1 {
            continue;
        }
        let (hi, lo) = tcy_block_range(&base.glyphs, r.start, gap, style.size);
        let k = r.len();
        for (j, c) in r.clone().enumerate().filter(|(_, c)| (c0..c1).contains(c)) {
            let a = hi - (hi - lo) * j as f32 / k as f32;
            let b = hi - (hi - lo) * (j + 1) as f32 / k as f32;
            boxes[c - c0].tcy = Some((a, b));
        }
    }
    glyphs.extend(ruby_glyphs);
    let mut cached_mark: Option<(ExplicitMark, Option<(FaceId, u32, f32, f32, f32)>)> = None;
    for sp in &para.spans {
        let SpanKind::Emphasis(mark) = &sp.kind else { continue };
        let m = match mark {
            Mark::Standard => style.standard_mark,
            Mark::Explicit(e) => *e,
        };
        let resolved = match cached_mark {
            Some((cm, v)) if cm == m => v,
            _ => {
                let ch = m.char();
                let v = faces.iter().find_map(|f| f.glyph_for(ch).map(|g| (f, g))).map(|(face, gid)| {
                    let ext = face.font.glyph_metrics().extents(read_fonts::types::GlyphId::new(gid));
                    // A sesame's teardrop is as heavy as a stroke of the text at
                    // the ruby's size, so it is set a fifth smaller, about the same centre.
                    let mark_size = if matches!(m, ExplicitMark::SesameFilled | ExplicitMark::SesameOpen) {
                        ruby_size * 0.8
                    } else {
                        ruby_size
                    };
                    let s = mark_size / face.upem;
                    let (icx, icy) = match ext {
                        Some(e) => (e.x_bearing + e.width / 2.0, e.y_bearing - e.height / 2.0),
                        None => (face.h_advance(gid) / 2.0, face.upem * 0.38),
                    };
                    (face.id, gid, mark_size, icx * s, icy * s)
                });
                cached_mark = Some((m, v));
                v
            }
        };
        let Some((face_id, gid, mark_size, icx_s, icy_s)) = resolved else { continue };
        let a = base.bounds.partition_point(|&b| b < sp.start).max(c0);
        let b = base.bounds.partition_point(|&b| b < sp.end).min(c1);
        for c in a..b {
            if !carries_mark(&para.text[base.bounds[c]..base.bounds[c + 1]]) {
                continue;
            }
            let bx = &boxes[c - c0];
            let p_inline = (bx.inline0 + bx.inline1 - ls) / 2.0;
            let p_block = gap - ruby_size / 2.0;
            let (inline, block) = if style.vertical() {
                (p_inline + icy_s, p_block + icx_s)
            } else {
                (p_inline - icx_s, p_block + icy_s)
            };
            glyphs.push(PGlyph {
                kind: GlyphKind::Upright,
                layer: Layer::Mark,
                face: face_id,
                glyph: gid,
                size: mark_size,
                inline,
                block,
                cluster: c as u32,
            });
        }
    }
    out.clusters = boxes;
    out.glyphs = glyphs;
    out
}

fn tcy_block_range(glyphs: &[RelGlyph], cluster: usize, em_start: f32, em_size: f32) -> (f32, f32) {
    let center = em_start + em_size / 2.0;
    let target = cluster as u32;
    let start = glyphs.partition_point(|g| g.cluster < target);
    let Some(max_d_block) = glyphs[start..]
        .iter()
        .take_while(|g| g.cluster == target)
        .map(|g| g.d_block)
        .reduce(f32::max)
    else {
        return (center + em_size / 4.0, center - em_size / 4.0);
    };
    let hi = max_d_block + em_start;
    (hi, hi - 2.0 * (hi - center))
}

fn cbox(base: &Shaped, c: usize, line: usize, i0: f32, i1: f32) -> ClusterBox {
    ClusterBox {
        start: base.bounds[c] as u32,
        end: base.bounds[c + 1] as u32,
        line: line as u32,
        inline0: i0,
        inline1: i1,
        tcy: None,
    }
}

impl ParagraphLayout {
    pub fn line_count(&self) -> usize {
        self.lines.len().max(1)
    }

    /// Total block extent: lines at a constant pitch, whatever ruby they carry.
    pub fn extent(&self) -> f32 {
        self.line_count() as f32 * self.pitch
    }

    /// The em box of a line along the block axis.
    pub fn line_em(&self, line: usize) -> (f32, f32) {
        let b1 = (line + 1) as f32 * self.pitch;
        (b1 - self.size, b1)
    }

    fn line_clusters(&self, line: usize) -> &[ClusterBox] {
        &self.clusters[self.clusters_on(line..line + 1)]
    }

    pub fn clusters_on(&self, lines: Range<usize>) -> Range<usize> {
        let first = |line: usize| self.lines.get(line).map_or(self.clusters.len(), |l| l.first_cluster);
        first(lines.start)..first(lines.end)
    }

    pub fn rubies_on(&self, lines: Range<usize>) -> &[RubyBox] {
        let first = |line: usize| self.rubies.partition_point(|r| (r.line as usize) < line);
        &self.rubies[first(lines.start)..first(lines.end)]
    }

    /// The glyphs of a layer that belong to `clusters`.
    pub fn glyphs_of(&self, layer: Layer, clusters: Range<usize>) -> &[PGlyph] {
        let first = |cluster: usize| self.glyphs.partition_point(|g| (g.layer, g.cluster as usize) < (layer, cluster));
        &self.glyphs[first(clusters.start)..first(clusters.end)]
    }

    /// Where the line of a glyph starts along the block axis, which the
    /// glyph's own place counts from.
    pub fn line_start_of(&self, g: &PGlyph) -> f32 {
        self.clusters[g.cluster as usize].line as f32 * self.pitch
    }

    pub fn line_range(&self, line: usize) -> Range<usize> {
        self.lines.get(line).map_or(0..0, |l| l.start..l.end)
    }

    pub fn caret(&self, off: usize, aff: Affinity) -> Caret {
        let mk = |line: usize, inline: f32, cell: Option<(f32, f32, f32)>| {
            let (b0, b1) = self.line_em(line);
            Caret { line, inline, block0: b0, block1: b1, in_cell: cell }
        };
        if self.clusters.is_empty() {
            return mk(0, 0.0, None);
        }
        let i = self.clusters.partition_point(|c| (c.start as usize) < off);
        if i >= self.clusters.len() {
            let c = self.clusters.last().unwrap();
            return mk(c.line as usize, c.inline1, None);
        }
        let c = &self.clusters[i];
        if i > 0 {
            let p = &self.clusters[i - 1];
            if p.line != c.line && aff == Affinity::Upstream {
                return mk(p.line as usize, p.inline1, None);
            }
            if let (Some(_), Some((a, _))) = (p.tcy, c.tcy)
                && p.inline0 == c.inline0
                && p.line == c.line
            {
                return mk(c.line as usize, c.inline0, Some((c.line as f32 * self.pitch + a, c.inline0, c.inline1)));
            }
        }
        mk(c.line as usize, c.inline0, None)
    }

    /// The offset nearest a point.
    pub fn hit(&self, inline: f32, block: f32) -> (usize, Affinity) {
        let line = ((block / self.pitch).floor().max(0.0) as usize).min(self.line_count() - 1);
        self.hit_line(line, inline, Some(block))
    }

    /// The offset on `line` nearest `inline` (line navigation with a goal position).
    pub fn hit_line(&self, line: usize, inline: f32, block: Option<f32>) -> (usize, Affinity) {
        let cs = self.line_clusters(line);
        if cs.is_empty() {
            return (self.line_range(line).start, Affinity::Downstream);
        }
        for (k, c) in cs.iter().enumerate() {
            if inline < c.inline1 {
                if let (Some((a, b)), Some(bl)) = (c.tcy, block) {
                    let mid = (a + b) / 2.0;
                    return if bl - line as f32 * self.pitch > mid {
                        (c.start as usize, Affinity::Downstream)
                    } else {
                        (c.end as usize, Affinity::Downstream)
                    };
                }
                let mid = (c.inline0 + c.inline1) / 2.0;
                if inline < mid {
                    return (c.start as usize, Affinity::Downstream);
                }
                let next_on_line = k + 1 < cs.len();
                return (c.end as usize, if next_on_line { Affinity::Downstream } else { Affinity::Upstream });
            }
        }
        let last = cs.last().unwrap();
        let is_last_line = line + 1 >= self.lines.len();
        (last.end as usize, if is_last_line { Affinity::Downstream } else { Affinity::Upstream })
    }

    /// The ruby box under a point, if any.
    pub fn ruby_at(&self, inline: f32, block: f32) -> Option<usize> {
        self.rubies
            .iter()
            .find(|r| inline >= r.inline0 && inline <= r.inline1 && block >= r.block0 && block <= r.block1)
            .map(|r| r.span)
    }

    /// Inline extents per line of a byte range (selection and highlights).
    pub fn range_rects(&self, range: Range<usize>) -> Vec<(usize, f32, f32)> {
        let mut out: Vec<(usize, f32, f32)> = Vec::new();
        let start = self.clusters.partition_point(|c| (c.end as usize) <= range.start);
        for c in &self.clusters[start..] {
            let s = c.start as usize;
            if s >= range.end {
                break;
            }
            match out.last_mut() {
                Some(last) if last.0 == c.line as usize => {
                    last.1 = last.1.min(c.inline0);
                    last.2 = last.2.max(c.inline1);
                }
                _ => out.push((c.line as usize, c.inline0, c.inline1)),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruqoku_core::font::FamilyId;
    use ruqoku_core::notation;

    fn engine() -> Engine {
        Engine::new(Arc::new(FontRegistry::bundled().unwrap()))
    }

    fn style(e: &Engine, mode: WritingMode, chars: f32) -> Style {
        let chain = e.fonts.chain(&FamilyId::Bundled("noto-serif-jp".into()), None, 400);
        Style {
            mode,
            chain,
            size: 20.0,
            pitch: 36.0,
            letter_spacing: 0.0,
            line_length: chars * 20.0,
            strictness: Strictness::Strict,
            hanging: true,
            tcy: Tcy::TwoDigits,
            standard_mark: ExplicitMark::SesameFilled,
        }
    }

    fn lines(l: &ParagraphLayout, s: &str) -> Vec<String> {
        l.lines.iter().map(|x| s[x.start..x.end].to_string()).collect()
    }

    #[test]
    fn breaks_full_width_text() {
        let e = engine();
        let st = style(&e, WritingMode::Vertical, 5.0);
        let p = Paragraph::new("あいうえおかきくけこさ");
        let l = e.layout(&p, &st);
        assert_eq!(lines(&l, &p.text), vec!["あいうえお", "かきくけこ", "さ"]);
        assert_eq!(l.extent(), 3.0 * 36.0);
    }

    #[test]
    fn kinsoku_pushes_out_and_hangs() {
        let e = engine();
        let st = style(&e, WritingMode::Vertical, 5.0);
        let p = Paragraph::new("あいうえお」かき");
        let l = e.layout(&p, &st);
        assert_eq!(lines(&l, &p.text), vec!["あいうえ", "お」かき"]);
        let p = Paragraph::new("あいうえお。かき");
        let l = e.layout(&p, &st);
        assert_eq!(lines(&l, &p.text), vec!["あいうえお。", "かき"]);
        let mut st2 = st.clone();
        st2.hanging = false;
        let l = e.layout(&p, &st2);
        assert_eq!(lines(&l, &p.text), vec!["あいうえ", "お。かき"]);
        let p = Paragraph::new("あいうえ「おかき」");
        let l = e.layout(&p, &st);
        assert_eq!(lines(&l, &p.text)[0], "あいうえ");
        let p = Paragraph::new("あいうえおっか");
        let l = e.layout(&p, &st);
        assert_eq!(lines(&l, &p.text), vec!["あいうえ", "おっか"]);
    }

    #[test]
    fn termination_on_unbreakable_runs() {
        let e = engine();
        let st = style(&e, WritingMode::Horizontal, 4.0);
        let p = Paragraph::new("「「「「「「「「「「");
        let l = e.layout(&p, &st);
        assert!(l.lines.len() >= 3);
        assert!(l.lines.iter().all(|x| x.end > x.start));
        let p = Paragraph::new("」あ");
        assert_eq!(lines(&e.layout(&p, &st), &p.text), vec!["」あ"]);
        let p = Paragraph::new("supercalifragilisticexpialidocious");
        let l = e.layout(&p, &st);
        assert!(l.lines.len() > 1);
    }

    #[test]
    fn ruby_is_unbreakable_and_centred() {
        let e = engine();
        let st = style(&e, WritingMode::Vertical, 5.0);
        let p = notation::read_paragraph("あいう｜鏤刻《るこく》え");
        let l = e.layout(&p, &st);
        assert_eq!(lines(&l, &p.text), vec!["あいう鏤刻", "え"]);
        assert_eq!(l.rubies.len(), 1);
        let r = &l.rubies[0];
        assert!(r.block1 <= st.pitch - st.size + 0.01 && r.block0 >= 0.0, "ruby in the gap");
        let p = notation::read_paragraph("｜字《ながいよみ》漢");
        let l = e.layout(&p, &st);
        let c0 = l.clusters[0];
        let c1 = l.clusters[1];
        assert!(close(c1.inline0, 50.0), "beside kanji the base advance grows to ruby length: {c1:?}");
        assert!(close(c0.inline0, 15.0), "base centred: {c0:?}");
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    /// The inline extents of a ruby span's base and of its reading.
    fn ruby_extents(l: &ParagraphLayout, p: &Paragraph, span: usize) -> Extents {
        let sp = &p.spans[span];
        let cs: Vec<&ClusterBox> =
            l.clusters.iter().filter(|c| c.start as usize >= sp.start && c.end as usize <= sp.end).collect();
        let r = l.rubies.iter().find(|r| r.span == span).unwrap();
        ((cs[0].inline0, cs[cs.len() - 1].inline1), (r.inline0, r.inline1))
    }

    type Extents = ((f32, f32), (f32, f32));

    fn assert_extents(mode: WritingMode, got: Extents, want: Extents, what: &str) {
        let ((b0, b1), (r0, r1)) = got;
        let ((w0, w1), (v0, v1)) = want;
        let ok = close(b0, w0) && close(b1, w1) && close(r0, v0) && close(r1, v1);
        assert!(ok, "{mode:?}, {what}: base and ruby {got:?}, want {want:?}");
    }

    const MODES: [WritingMode; 2] = [WritingMode::Horizontal, WritingMode::Vertical];

    #[test]
    fn ruby_overhangs_neighbouring_kana() {
        let e = engine();
        for mode in MODES {
            let st = style(&e, mode, 40.0);
            // しんちゅう is 50 over a 40 base: 5 over each kana, so 真鍮 doesn't spread.
            let p = notation::read_paragraph("あ｜真鍮《しんちゅう》が");
            let l = e.layout(&p, &st);
            assert_extents(mode, ruby_extents(&l, &p, 0), ((20.0, 60.0), (15.0, 65.0)), "between kana");
            assert!(close(l.clusters[3].inline0, 60.0), "{mode:?}: no gap before が: {:?}", l.clusters);
            assert!(close(l.lines[0].extent, 80.0));
            let xs: Vec<f32> = l.glyphs.iter().filter(|g| g.layer == Layer::Ruby).map(|g| g.inline).collect();
            assert!(xs.iter().all(|&x| (15.0 - 0.01..65.0).contains(&x)), "{mode:?}: ruby glyphs in the box: {xs:?}");
        }
    }

    #[test]
    fn ruby_never_overhangs_kanji() {
        let e = engine();
        for mode in MODES {
            let st = style(&e, mode, 40.0);
            let p = notation::read_paragraph("漢｜真鍮《しんちゅう》字");
            let l = e.layout(&p, &st);
            assert_extents(mode, ruby_extents(&l, &p, 0), ((25.0, 65.0), (20.0, 70.0)), "between kanji");
            assert!(close(l.clusters[3].inline0, 70.0));
            // One side kanji, the other kana: the base widens on the kanji side only.
            let p = notation::read_paragraph("漢｜真鍮《しんちゅう》が");
            let l = e.layout(&p, &st);
            assert_extents(mode, ruby_extents(&l, &p, 0), ((25.0, 65.0), (20.0, 70.0)), "kanji, then kana");
            assert!(close(l.clusters[3].inline0, 65.0), "{mode:?}: が sits under the overhang: {:?}", l.clusters);
            // ヶ counts as kanji.
            let p = notation::read_paragraph("一ヶ｜月《つきつき》");
            let l = e.layout(&p, &st);
            assert_extents(mode, ruby_extents(&l, &p, 0), ((50.0, 70.0), (40.0, 80.0)), "after ヶ");
        }
    }

    #[test]
    fn ruby_overhang_stops_at_one_ruby_character() {
        let e = engine();
        for mode in MODES {
            let st = style(&e, mode, 40.0);
            // ながいよみ is 50 over a 20 base: 15 a side, of which the kana take 10.
            let p = notation::read_paragraph("あ｜字《ながいよみ》い");
            let l = e.layout(&p, &st);
            assert_extents(mode, ruby_extents(&l, &p, 0), ((25.0, 45.0), (10.0, 60.0)), "long ruby");
            assert!(close(l.clusters[2].inline0, 50.0), "{mode:?}: the base widens by the rest: {:?}", l.clusters);
        }
    }

    #[test]
    fn ruby_overhangs_brackets_and_stops_but_no_other_symbol() {
        let e = engine();
        for mode in MODES {
            let st = style(&e, mode, 40.0);
            let p = notation::read_paragraph("「｜真鍮《しんちゅう》」");
            let l = e.layout(&p, &st);
            assert_extents(mode, ruby_extents(&l, &p, 0), ((20.0, 60.0), (15.0, 65.0)), "inside brackets");
            let p = notation::read_paragraph("あ｜真鍮《しんちゅう》、");
            let l = e.layout(&p, &st);
            assert_extents(mode, ruby_extents(&l, &p, 0), ((20.0, 60.0), (15.0, 65.0)), "before a comma");
            let p = notation::read_paragraph("」｜真鍮《しんちゅう》「");
            let l = e.layout(&p, &st);
            assert_extents(mode, ruby_extents(&l, &p, 0), ((20.0, 60.0), (15.0, 65.0)), "outside brackets");
            let p = notation::read_paragraph("、｜真鍮《しんちゅう》。");
            let l = e.layout(&p, &st);
            assert_extents(mode, ruby_extents(&l, &p, 0), ((20.0, 60.0), (15.0, 65.0)), "after a comma");
            let p = notation::read_paragraph("・｜真鍮《しんちゅう》…");
            let l = e.layout(&p, &st);
            assert_extents(mode, ruby_extents(&l, &p, 0), ((25.0, 65.0), (20.0, 70.0)), "middle dot and ellipsis");
        }
    }

    #[test]
    fn ruby_overhang_never_meets_other_annotations() {
        let e = engine();
        for mode in MODES {
            let st = style(&e, mode, 40.0);
            // Another ruby's base takes no overhang.
            let p = notation::read_paragraph("｜真鍮《しんちゅう》｜金《きん》");
            let l = e.layout(&p, &st);
            assert_extents(mode, ruby_extents(&l, &p, 0), ((5.0, 45.0), (0.0, 50.0)), "before another ruby");
            assert_extents(mode, ruby_extents(&l, &p, 1), ((50.0, 70.0), (50.0, 70.0)), "the other ruby");
            // Two readings over one kana share it and stay half a ruby character apart.
            let p = notation::read_paragraph("｜字《ながいよみ》の｜字《ながいよみ》");
            let l = e.layout(&p, &st);
            assert_extents(mode, ruby_extents(&l, &p, 0), ((15.0, 35.0), (0.0, 50.0)), "first of two");
            assert!(close(l.clusters[1].inline0, 42.5), "{mode:?}: {:?}", l.clusters);
            assert_extents(mode, ruby_extents(&l, &p, 1), ((70.0, 90.0), (55.0, 105.0)), "second of two");
            // A kana with an emphasis mark takes none; marked punctuation has no mark and does.
            let p = notation::read_paragraph("《《あ》》｜真鍮《しんちゅう》《《、》》");
            let l = e.layout(&p, &st);
            assert_extents(mode, ruby_extents(&l, &p, 1), ((25.0, 65.0), (20.0, 70.0)), "beside marks");
            let mark = l.glyphs.iter().find(|g| g.layer == Layer::Mark).unwrap();
            assert_eq!(mark.cluster, 0);
            assert!(l.glyphs.iter().filter(|g| g.layer == Layer::Mark).count() == 1);
        }
    }

    #[test]
    fn grid_ruby_uses_only_free_annotation_space_in_the_same_column() {
        let e = engine();
        let mut st = style(&e, WritingMode::Vertical, 3.0);
        st.hanging = false;
        for (s, base, reading) in [
            ("あ｜光《ひかり》が", (20., 40.), (15., 45.)),
            ("あい｜光《ひかり》が", (40., 60.), (30., 60.)),
            ("あいう｜光《ひかり》が", (0., 20.), (0., 30.)),
            ("《《あ》》｜光《ひかり》が", (20., 40.), (20., 50.)),
            ("あ｜光《ひかり》《《が》》", (20., 40.), (10., 40.)),
        ] {
            let p = notation::read_paragraph(s);
            let layout = e.layout_paragraph(&p, &st, true);
            let span = p.spans.iter().position(|s| s.kind.is_ruby()).unwrap();
            assert_extents(st.mode, ruby_extents(&layout, &p, span), (base, reading), s);
            assert!(layout.glyphs.iter().filter(|g| g.layer == Layer::Ruby).all(|g| close(g.size, 10.0)));
        }
        let p = notation::read_paragraph("｜妹《いもうと》と｜妹《いもうと》");
        let l = e.layout_paragraph(&p, &st, true);
        assert_extents(st.mode, ruby_extents(&l, &p, 0), ((0., 20.), (0., 30.)), "first reading");
        assert_extents(st.mode, ruby_extents(&l, &p, 1), ((40., 60.), (30., 60.)), "second reading");
        assert!(l.glyphs.iter().filter(|g| g.layer == Layer::Ruby).all(|g| close(g.size, 7.5)));
    }

    #[test]
    fn ruby_sits_flush_with_line_edges() {
        let e = engine();
        for mode in MODES {
            // At a line head the reading starts at the head and overhangs only forward.
            let st = style(&e, mode, 4.0);
            let p = notation::read_paragraph("あいう｜真鍮《しんちゅう》え");
            let l = e.layout(&p, &st);
            assert_eq!(lines(&l, &p.text), vec!["あいう", "真鍮え"]);
            assert_eq!(l.rubies[0].line, 1);
            assert_extents(mode, ruby_extents(&l, &p, 0), ((5.0, 45.0), (0.0, 50.0)), "line head");
            assert!(close(l.clusters[5].inline0, 45.0));
            // At a line end it ends with the line and overhangs only backward.
            let st = style(&e, mode, 4.5);
            let p = notation::read_paragraph("あい｜真鍮《しんちゅう》うえ");
            let l = e.layout(&p, &st);
            assert_eq!(lines(&l, &p.text), vec!["あい真鍮", "うえ"]);
            assert_extents(mode, ruby_extents(&l, &p, 0), ((40.0, 80.0), (35.0, 85.0)), "line end");
            assert!(close(l.lines[0].extent, 85.0), "{mode:?}: {:?}", l.lines);
            assert!(l.lines.iter().all(|x| x.extent <= st.line_length + 0.01), "{:?}", l.lines);
        }
    }

    #[test]
    fn carets_and_hits_follow_overhanging_ruby() {
        let e = engine();
        for mode in MODES {
            let st = style(&e, mode, 40.0);
            let p = notation::read_paragraph("あ｜字《ながいよみ》い");
            let l = e.layout(&p, &st);
            let (zi, i) = (p.text.find('字').unwrap(), p.text.find('い').unwrap());
            assert!(l.clusters.windows(2).all(|w| w[1].inline0 >= w[0].inline1 - 0.01), "{:?}", l.clusters);
            assert!(close(l.caret(zi, Affinity::Downstream).inline, 25.0));
            assert!(close(l.caret(i, Affinity::Downstream).inline, 50.0));
            let em = st.pitch - 4.0;
            assert_eq!(l.hit(22.0, em).0, zi, "the space before the base belongs to it");
            assert_eq!(l.hit(47.0, em).0, i, "the space after it to い");
            assert_eq!(l.hit(5.0, em).0, 0);
            assert_eq!(l.ruby_at(12.0, st.gap() - 2.0), Some(0), "the overhang over あ hits the reading");
            let r = l.range_rects(zi..i);
            assert!(r.len() == 1 && r[0].0 == 0 && close(r[0].1, 25.0) && close(r[0].2, 45.0), "{r:?}");
        }
    }

    #[test]
    fn long_base_is_divided_from_a_line_start() {
        let e = engine();
        let st = style(&e, WritingMode::Horizontal, 4.0);
        let p = notation::read_paragraph("あ｜一二三四五六《いちにさんしごろくななはち》");
        let l = e.layout(&p, &st);
        assert_eq!(lines(&l, &p.text)[0], "あ", "the divided span starts a line");
        assert!(l.lines.len() >= 3);
        assert!(l.rubies.len() >= 2);
    }

    #[test]
    fn long_reading_keeps_its_base_whole() {
        let e = engine();
        let st = style(&e, WritingMode::Horizontal, 4.0);
        let p = notation::read_paragraph(&format!("あい｜一二《{}》う", "い".repeat(40)));
        let l = e.layout(&p, &st);
        assert_eq!(lines(&l, &p.text), vec!["あい", "一二", "う"]);
        assert_eq!(l.rubies.len(), 1);
        let r = &l.rubies[0];
        assert!(r.inline1 - r.inline0 <= st.line_length + 0.01, "{r:?}");
        assert!(r.truncated);
        assert!(l.lines.iter().all(|x| x.extent <= st.line_length + 0.01), "{:?}", l.lines);
        let ruby_glyphs = l.glyphs.iter().filter(|g| g.layer == Layer::Ruby);
        assert!(ruby_glyphs.clone().count() > 0);
        assert!(ruby_glyphs.clone().all(|g| g.inline >= -0.01 && g.inline <= st.line_length + 0.01));
        let p = notation::read_paragraph("あい｜必殺技《ひっさつのいちげき》");
        let l = e.layout(&p, &st);
        assert_eq!(lines(&l, &p.text), vec!["あい", "必殺技"], "squeezed, not divided");
        assert_eq!(l.rubies.len(), 1);
        assert!(!l.rubies[0].truncated);
    }

    #[test]
    fn emoji_in_ruby_keeps_its_text() {
        let e = engine();
        let st = style(&e, WritingMode::Vertical, 40.0);
        let p = notation::read_paragraph("｜漢字《😀》");
        let l = e.layout(&p, &st);
        let g = l.glyphs.iter().find(|g| g.layer == Layer::Ruby).unwrap();
        assert_eq!(g.kind, GlyphKind::Emoji("😀".into()));
        let l = e.layout(&Paragraph::new("あ👍🏽い"), &st);
        assert!(l.glyphs.iter().any(|g| g.kind == GlyphKind::Emoji("👍🏽".into())));
    }

    #[test]
    fn tcy_cannot_cross_a_ruby_or_emphasis_boundary() {
        let e = engine();
        let mut st = style(&e, WritingMode::Vertical, 40.0);
        st.tcy = Tcy::UpToThreeDigits;
        for s in ["｜1《いち》2", "1｜2《に》", "9《《0》》", "《《!》》?", "1｜2《に》3"] {
            let p = notation::read_paragraph(s);
            let l = e.layout(&p, &st);
            assert_eq!(l.clusters.len(), p.len(), "{s}");
            assert!(l.clusters.iter().all(|c| c.tcy.is_none()), "{s}");
            assert_eq!(l.rubies.len(), usize::from(p.spans[0].kind.is_ruby()), "{s}");
        }
        for s in ["｜12《じゅうに》", "《《123》》", "｜第12話《だいじゅうにわ》"] {
            let p = notation::read_paragraph(s);
            let l = e.layout(&p, &st);
            assert_eq!(
                l.clusters.iter().filter(|c| c.tcy.is_some()).count(),
                p.text.chars().filter(char::is_ascii_digit).count(),
                "{s}"
            );
        }
    }

    #[test]
    fn orientation_in_vertical() {
        let e = engine();
        let st = style(&e, WritingMode::Vertical, 40.0);
        let p = Paragraph::new("あabc漢");
        let l = e.layout(&p, &st);
        let kinds: Vec<&GlyphKind> = l.glyphs.iter().map(|g| &g.kind).collect();
        assert_eq!(kinds.iter().filter(|k| ***k == GlyphKind::Sideways).count(), 3);
        let p = Paragraph::new("第12話");
        let l = e.layout(&p, &st);
        assert!(l.clusters[1].tcy.is_some() && l.clusters[2].tcy.is_some());
        assert_eq!(l.clusters[1].inline0, l.clusters[2].inline0);
        assert!((l.clusters[3].inline0 - 40.0).abs() < 0.01, "{:?}", l.clusters);
        let p = Paragraph::new("第123話");
        let l = e.layout(&p, &st);
        assert!(l.clusters[1].tcy.is_none());
        let p = Paragraph::new("第12話");
        let l = e.layout(&p, &st);
        let c = l.caret(p.text.find('2').unwrap(), Affinity::Downstream);
        assert!(c.in_cell.is_some());
        let st = style(&e, WritingMode::Horizontal, 40.0);
        let l = e.layout(&Paragraph::new("あabc"), &st);
        assert!(l.glyphs.iter().all(|g| g.kind == GlyphKind::Upright));
    }

    #[test]
    fn emoji_tofu_tab() {
        let e = engine();
        let st = style(&e, WritingMode::Vertical, 40.0);
        let l = e.layout(&Paragraph::new("あ👍🏽い"), &st);
        assert_eq!(l.clusters.len(), 3);
        assert!((l.clusters[2].inline0 - 40.0).abs() < 0.01);
        let l = e.layout(&Paragraph::new("\u{E000}"), &st);
        assert!(matches!(l.glyphs[0].kind, GlyphKind::Tofu('\u{E000}')));
        let l = e.layout(&Paragraph::new("あ\tい"), &st);
        assert!((l.clusters[2].inline0 - 80.0).abs() < 0.01, "tab to the next four-character stop");
    }

    #[test]
    fn emphasis_marks_skip_punctuation() {
        let e = engine();
        let st = style(&e, WritingMode::Horizontal, 40.0);
        let p = notation::read_paragraph("《《強、調》》");
        let l = e.layout(&p, &st);
        assert_eq!(l.glyphs.iter().filter(|g| g.layer == Layer::Mark).count(), 2);
    }

    #[test]
    fn caret_and_hit_testing() {
        let e = engine();
        let st = style(&e, WritingMode::Horizontal, 5.0);
        let p = Paragraph::new("あいうえおかきくけこ");
        let l = e.layout(&p, &st);
        let soft = "あいうえお".len();
        assert_eq!(l.caret(soft, Affinity::Downstream).line, 1);
        assert_eq!(l.caret(soft, Affinity::Upstream).line, 0);
        assert!((l.caret(soft, Affinity::Upstream).inline - 100.0).abs() < 0.01);
        let (off, _) = l.hit(35.0, 30.0);
        assert_eq!(off, "あい".len());
        let (off, aff) = l.hit(150.0, 10.0);
        assert_eq!((off, aff), (soft, Affinity::Upstream));
        let r = l.range_rects(3..soft + 3);
        assert_eq!(r.len(), 2);
        let l = e.layout(&Paragraph::new(""), &st);
        assert_eq!(l.line_count(), 1);
        assert_eq!(l.caret(0, Affinity::Downstream).inline, 0.0);
    }

    #[test]
    fn ligature_carets_divide_evenly() {
        let e = engine();
        let mut st = style(&e, WritingMode::Horizontal, 40.0);
        st.chain = e.fonts.chain(&FamilyId::Bundled("noto-sans-jp".into()), None, 400);
        let face = e.fonts.face(st.chain[0]);
        assert_eq!(crate::shaping::shape(&face, Dir::Ltr, "fi").len(), 1, "the face joins fi into one glyph");
        let l = e.layout(&Paragraph::new("fi"), &st);
        assert_eq!(l.clusters.len(), 2);
        let (c0, c1) = (l.clusters[0], l.clusters[1]);
        assert!(c0.inline1 > c0.inline0 && c1.inline0 > c0.inline0, "{c0:?} {c1:?}");
        assert!(close(c0.inline1 - c0.inline0, c1.inline1 - c1.inline0), "{c0:?} {c1:?}");
    }

    #[test]
    fn long_paragraph_lays_out_whole_and_the_same_twice() {
        let e = engine();
        let st = style(&e, WritingMode::Vertical, 40.0);
        let text: String = "吾輩は猫である。名前はまだ無い。どこで生れたかとんと見当がつかぬ。".chars().cycle().take(20_000).collect();
        let p = Paragraph::new(text.clone());
        let cold = e.layout(&p, &st);
        assert_eq!(cold.lines.first().map(|l| l.start), Some(0));
        assert_eq!(cold.lines.last().map(|l| l.end), Some(text.len()));
        assert!(cold.lines.windows(2).all(|w| w[0].end == w[1].start), "lines are contiguous");
        assert!((490..=520).contains(&cold.lines.len()), "{} lines", cold.lines.len());
        assert_eq!(cold.clusters.len(), 20_000);
        let warm = e.layout(&p, &st);
        assert_eq!(warm.lines, cold.lines);
        assert_eq!(warm.clusters, cold.clusters);
        assert_eq!(warm.glyphs, cold.glyphs);
    }

    #[test]
    fn letters_taken_as_upright_are() {
        let vo = CodePointMapData::<VerticalOrientation>::new();
        for c in ('\0'..=char::MAX).filter(|&c| is_upright_letter(c)) {
            let v = vo.get(c);
            assert!(!matches!(v, VerticalOrientation::Rotated | VerticalOrientation::TransformedRotated), "{c}: {v:?}");
        }
    }

    /// Breaking lines asks the segmenter only where the two characters don't
    /// settle it. Where they do, it has to say the same.
    #[test]
    fn breaks_between_letters_agree_with_the_segmenter() {
        let kana = ('ぁ'..='ヿ').filter(|&c| breaks_beside_letters(c));
        let kanji = ('㐀'..='鿿').step_by(13).filter(|&c| breaks_beside_letters(c));
        let letters: Vec<char> = kana.chain(kanji).collect();
        assert!(letters.len() > 2000);
        for strictness in [Strictness::Strict, Strictness::Normal, Strictness::Loose] {
            let seg = line_segmenter(strictness);
            for c in &letters {
                let s = format!("漢{c}あ{c}ア{c}「{c}『{c}（{c}。{c}、{c}」{c}』{c}）{c}{c}");
                let breaks: Vec<usize> = seg.segment_str(&s).collect();
                for ((_, a), (at, b)) in s.char_indices().zip(s.char_indices().skip(1)) {
                    if breaks_after(a) && breaks_before(b) {
                        assert!(breaks.contains(&at), "{strictness:?}: {a}{b}");
                    }
                }
            }
        }
    }

    #[test]
    fn measure_extent_matches_layout_extent() {
        let e = engine();
        let cases = [
            "",
            "吾輩は猫である。",
            "｜漢字《かんじ》と《《強調》》と😀👍🏽と𠮷野とe\u{0301}と123。",
            &"吾輩は｜猫《ねこ》である。《《名前》》はまだ無い。どこで生まれたかとんと見当がつかぬ。".repeat(25),
        ];
        for mode in MODES {
            let st = style(&e, mode, 12.0);
            for raw in cases {
                let p = notation::read_paragraph(raw);
                assert_eq!(e.measure_extent(&p, &st), e.layout(&p, &st).extent(), "mode={mode:?}");
            }
        }
    }
}
