//! Paragraph layout (§5.4, §20.3), in axis-neutral coordinates.
//!
//! *Inline* runs along the line, *block* across lines. Line `i` occupies the
//! band `[i·pitch, (i+1)·pitch)`; its em box is the end of the band and the
//! gap before it holds ruby and emphasis marks (TY-3, TY-30). Only the painter
//! maps to screen coordinates:
//!
//! | mode       | x                | y              |
//! |------------|------------------|----------------|
//! | horizontal | left + inline    | top + block    |
//! | vertical   | right − block    | top + inline   |

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex};

use icu_properties::CodePointMapData;
use icu_properties::props::VerticalOrientation;
use icu_segmenter::LineSegmenter;
use icu_segmenter::options::{LineBreakOptions, LineBreakStrictness};

use ruqoku_core::doc::{ExplicitMark, Mark, Paragraph, SpanKind};
use ruqoku_core::project::WritingMode;
use ruqoku_core::settings::Tcy;
use ruqoku_core::text::{self, Strictness};

use crate::fonts::{Face, FaceId, FontRegistry};
use crate::shaping::{Dir, SGlyph, ShapeCache};

/// Everything layout depends on besides the paragraph.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub mode: WritingMode,
    /// The primary face first, then the fallback chain (§18.6).
    pub chain: Vec<FaceId>,
    pub size: f32,
    /// Line pitch (TY-3).
    pub pitch: f32,
    /// Letter spacing in em (TY-5).
    pub letter_spacing: f32,
    /// Line length along the inline axis, in pixels.
    pub line_length: f32,
    pub strictness: Strictness,
    pub hanging: bool,
    pub tcy: Tcy,
    pub standard_mark: ExplicitMark,
}

impl Style {
    pub fn vertical(&self) -> bool {
        self.mode == WritingMode::Vertical
    }
    /// The gap between lines that holds annotations (TY-30).
    pub fn gap(&self) -> f32 {
        (self.pitch - self.size).max(0.0)
    }
    /// Ruby and emphasis size: half the base, confined to the gap (TY-14, TY-30).
    pub fn ruby_size(&self) -> f32 {
        (self.size * 0.5).min(self.gap()).max(1.0)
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

/// How a positioned glyph is painted.
#[derive(Clone, Debug, PartialEq)]
pub enum GlyphKind {
    /// The framework's glyph call; `(inline, block)` is the paint origin (AR-11).
    Upright,
    /// Rotated 90° clockwise; `(inline, block)` is the pen origin on the
    /// baseline, the outline mapping `(gx, gy) → (inline + gx·s, block − gy·s)` (AR-12).
    Sideways,
    /// A colour emoji cluster, with its text, in a one-em cell at `(inline, block)`
    /// (TY-24). The text is carried because ruby glyphs come from the reading.
    Emoji(Arc<str>),
    /// A missing-glyph box for this character (TY-23).
    Tofu(char),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// Paragraph-relative.
    pub block: f32,
}

/// A grapheme cluster's place (§20.3 "cluster table").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClusterBox {
    pub start: u32,
    pub end: u32,
    pub line: u32,
    pub inline0: f32,
    pub inline1: f32,
    /// Horizontal-in-vertical digit: its block range in reading order (ED-52).
    pub tcy: Option<(f32, f32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub start: usize,
    pub end: usize,
    /// Index of the first cluster.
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
    /// The ruby was cut to fit (TY-11).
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

#[derive(Clone, Debug, Default)]
pub struct ParagraphLayout {
    pub text_len: usize,
    pub lines: Vec<Line>,
    pub clusters: Vec<ClusterBox>,
    pub glyphs: Vec<PGlyph>,
    pub rubies: Vec<RubyBox>,
    pub pitch: f32,
    pub size: f32,
}

// ---------------------------------------------------------------- engine

/// The text engine: fonts and caches shared by every layout.
pub struct Engine {
    pub fonts: Arc<FontRegistry>,
    cache: Mutex<ShapeCache>,
    /// Whether a `Tr` character has a vertical alternate in a face (TY-20).
    tr: Mutex<HashMap<(FaceId, char), bool>>,
}

impl Engine {
    pub fn new(fonts: Arc<FontRegistry>) -> Self {
        Engine { fonts, cache: Mutex::new(ShapeCache::default()), tr: Mutex::new(HashMap::new()) }
    }

    fn shape(&self, face: &Face, dir: Dir, text: &str) -> Arc<[SGlyph]> {
        self.cache.lock().unwrap().shape(face, dir, text)
    }

    fn tr_has_alternate(&self, face: &Face, c: char) -> bool {
        if let Some(&v) = self.tr.lock().unwrap().get(&(face.id, c)) {
            return v;
        }
        let nominal = face.glyph_for(c);
        let g = crate::shaping::shape(face, Dir::Ttb, c.encode_utf8(&mut [0; 4]));
        let v = g.len() == 1 && Some(g[0].glyph) != nominal;
        self.tr.lock().unwrap().insert((face.id, c), v);
        v
    }

    pub fn cache_stats(&self) -> (u64, u64) {
        let c = self.cache.lock().unwrap();
        (c.hits, c.misses)
    }

    /// Lays out one paragraph.
    pub fn layout(&self, para: &Paragraph, style: &Style) -> ParagraphLayout {
        let faces: Vec<Arc<Face>> = style.chain.iter().map(|&f| self.fonts.face(f)).collect();
        let base = self.shape_text(&para.text, style.size, style, &faces, style.tcy);
        let ruby_size = style.ruby_size();
        let rubies: Vec<(usize, Shaped)> = para
            .spans
            .iter()
            .enumerate()
            .filter_map(|(i, s)| match &s.kind {
                SpanKind::Ruby(r) => Some((i, self.shape_text(r, ruby_size, style, &faces, Tcy::Off))),
                _ => None,
            })
            .collect();
        let units = measure(para, &base, &rubies, style);
        let breaks = break_lines(&para.text, &base, &units, style);
        position(para, &base, &rubies, &units, &breaks, style, &faces, ruby_size)
    }

    // ------------------------------------------------ itemise + shape + measure

    fn shape_text(&self, s: &str, size: f32, style: &Style, faces: &[Arc<Face>], tcy: Tcy) -> Shaped {
        let bounds = text::grapheme_boundaries(s);
        let n = bounds.len() - 1;
        let vertical = style.vertical();
        let vo = CodePointMapData::<VerticalOrientation>::new();
        let mut kinds: Vec<CK> = Vec::with_capacity(n);
        for i in 0..n {
            let g = &s[bounds[i]..bounds[i + 1]];
            let c = g.chars().next().unwrap();
            let k = if c == '\t' {
                CK::Tab
            } else if text::is_emoji_cluster(g) {
                CK::Emoji
            } else {
                match faces.iter().position(|f| f.covers(g)) {
                    None => CK::Tofu,
                    Some(fi) => {
                        let orient = if !vertical {
                            Orient::Upright
                        } else {
                            let v = vo.get(c);
                            if v == VerticalOrientation::Rotated {
                                Orient::Sideways
                            } else if v == VerticalOrientation::TransformedRotated {
                                if self.tr_has_alternate(&faces[fi], c) { Orient::Upright } else { Orient::Sideways }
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
        // TY-21: horizontal-in-vertical groups.
        let mut tcy_groups: Vec<Range<usize>> = Vec::new();
        if vertical && tcy != Tcy::Off {
            let max = if tcy == Tcy::UpToThreeDigits { 3 } else { 2 };
            let ch = |i: usize| -> Option<char> {
                let g = &s[bounds[i]..bounds[i + 1]];
                let mut it = g.chars();
                let c = it.next()?;
                it.next().is_none().then_some(c)
            };
            let mut i = 0;
            while i < n {
                let Some(c) = ch(i) else {
                    i += 1;
                    continue;
                };
                let class = |c: char| -> u8 {
                    if c.is_ascii_digit() {
                        1
                    } else if c == '!' || c == '?' {
                        2
                    } else {
                        0
                    }
                };
                let cl = class(c);
                if cl == 0 {
                    i += 1;
                    continue;
                }
                let mut j = i + 1;
                while j < n && ch(j).is_some_and(|d| class(d) == cl) {
                    j += 1;
                }
                let len = j - i;
                let ok_len = if cl == 1 { (2..=max).contains(&len) } else { len == 2 };
                let alnum = |k: usize| ch(k).is_some_and(|d| d.is_ascii_alphanumeric());
                let isolated = (i == 0 || !alnum(i - 1)) && (j >= n || !alnum(j));
                let covered = (i..j).all(|k| matches!(kinds[k], CK::Text { .. }));
                if ok_len && isolated && covered {
                    tcy_groups.push(i..j);
                }
                i = j;
            }
        }
        for (gi, r) in tcy_groups.iter().enumerate() {
            for k in r.clone() {
                kinds[k] = CK::Tcy { group: gi as u32 };
            }
        }

        let mut adv = vec![0f32; n];
        let mut glyphs: Vec<RelGlyph> = Vec::new();
        let em = size;
        // Runs of equal kind, cut at bounded length (AR-39).
        let mut i = 0;
        while i < n {
            match kinds[i] {
                CK::Tab => {
                    i += 1;
                }
                CK::Emoji => {
                    adv[i] = em;
                    glyphs.push(RelGlyph {
                        cluster: i as u32,
                        kind: GlyphKind::Emoji(Arc::from(&s[bounds[i]..bounds[i + 1]])),
                        face: faces[0].id,
                        glyph: 0,
                        size: em,
                        d_inline: 0.0,
                        d_block: 0.0,
                    });
                    i += 1;
                }
                CK::Tofu => {
                    adv[i] = em;
                    let c = s[bounds[i]..].chars().next().unwrap();
                    glyphs.push(RelGlyph {
                        cluster: i as u32,
                        kind: GlyphKind::Tofu(c),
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
                    self.shape_tcy(s, &bounds, r.clone(), size, faces, &mut adv, &mut glyphs);
                    i = r.end;
                }
                CK::Text { face, orient } => {
                    let mut j = i + 1;
                    while j < n && kinds[j] == kinds[i] && j - i < 256 {
                        if j - i >= 96 && safe_cut(s, &bounds, j) {
                            break;
                        }
                        j += 1;
                    }
                    let f = &faces[face as usize];
                    let dir = if vertical && orient == Orient::Upright { Dir::Ttb } else { Dir::Ltr };
                    let run_text = &s[bounds[i]..bounds[j]];
                    let shaped = self.shape(f, dir, run_text);
                    place_run(f, dir, orient, vertical, size, &shaped, &bounds, i, j, &mut adv, &mut glyphs);
                    i = j;
                }
            }
        }
        Shaped { bounds, kinds, adv, glyphs, tcy_groups }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the caller's shaping buffers and parameters; a struct would exist only for this call"
    )]
    fn shape_tcy(
        &self,
        s: &str,
        bounds: &[usize],
        r: Range<usize>,
        size: f32,
        faces: &[Arc<Face>],
        adv: &mut [f32],
        glyphs: &mut Vec<RelGlyph>,
    ) {
        let t = &s[bounds[r.start]..bounds[r.end]];
        let f = faces.iter().find(|f| f.covers(t)).unwrap_or(&faces[0]);
        let shaped = self.shape(f, Dir::Ltr, t);
        let s0 = size / f.upem;
        let natural: f32 = shaped.iter().map(|g| g.x_advance).sum::<f32>() * s0;
        // Fit within the cell with a little air.
        let k = if natural > size * 0.95 { size * 0.95 / natural } else { 1.0 };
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
}

/// Whether a run may be cut before cluster `j` with no shaping interaction:
/// between two characters that are neither Latin letters nor combining.
fn safe_cut(s: &str, bounds: &[usize], j: usize) -> bool {
    let prev = s[..bounds[j]].chars().next_back();
    let next = s[bounds[j]..].chars().next();
    match (prev, next) {
        (Some(a), Some(b)) => {
            !a.is_ascii_alphanumeric() && !b.is_ascii_alphanumeric() && (a as u32) >= 0x3000 && (b as u32) >= 0x3000
        }
        _ => false,
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "the caller's shaping buffers and parameters; a struct would exist only for this call"
)]
fn place_run(
    f: &Face,
    dir: Dir,
    orient: Orient,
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
    // Map each glyph to its grapheme.
    let cluster_of = |c: u32| -> usize {
        let abs = base + c as usize;
        let k = bounds[first..=end].partition_point(|&b| b <= abs);
        (first + k.saturating_sub(1)).min(end - 1)
    };
    let mut per: Vec<(usize, &SGlyph)> = shaped.iter().map(|g| (cluster_of(g.cluster), g)).collect();
    per.sort_by_key(|(c, _)| *c);
    // Advance per grapheme; graphemes without glyphs share their ligature's advance (ED-51).
    let advance = |g: &SGlyph| if dir == Dir::Ttb { -g.y_advance } else { g.x_advance };
    let mut owner: Vec<usize> = (first..end).collect();
    let mut sums = vec![0f32; end - first];
    for (c, g) in &per {
        sums[c - first] += advance(g);
    }
    let has: Vec<bool> = (first..end).map(|c| per.iter().any(|(k, _)| *k == c)).collect();
    let mut k = 0;
    while k < end - first {
        if has[k] {
            let mut m = k + 1;
            while m < end - first && !has[m] {
                m += 1;
            }
            let share = sums[k] / (m - k) as f32;
            for x in k..m {
                adv[first + x] = share * s;
                owner[x] = first + k;
            }
            k = m;
        } else {
            adv[first + k] = 0.0;
            k += 1;
        }
    }
    // Glyph offsets relative to the owning cluster's start.
    let mut pen_in: HashMap<usize, f32> = HashMap::new();
    let baseline = f.baseline_in_em() * size;
    let rot_baseline = size / 2.0 + (f.ascender + f.descender) / 2.0 * size;
    for (c, g) in per {
        let own = owner[c - first];
        let pen = pen_in.entry(own).or_insert(0.0);
        let (d_inline, d_block, kind) = match (vertical, dir, orient) {
            (false, _, _) => ((*pen + g.x_offset) * s, baseline - g.y_offset * s, GlyphKind::Upright),
            (true, Dir::Ttb, _) => (-(-*pen + g.y_offset) * s, size / 2.0 - g.x_offset * s, GlyphKind::Upright),
            (true, Dir::Ltr, _) => ((*pen + g.x_offset) * s, rot_baseline - g.y_offset * s, GlyphKind::Sideways),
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
    /// Relative to the cluster's inline start.
    d_inline: f32,
    /// Relative to the start of the em box.
    d_block: f32,
}

struct Shaped {
    bounds: Vec<usize>,
    kinds: Vec<CK>,
    /// Per-cluster advance in pixels, without letter spacing.
    adv: Vec<f32>,
    glyphs: Vec<RelGlyph>,
    tcy_groups: Vec<Range<usize>>,
}

impl Shaped {
    fn n(&self) -> usize {
        self.bounds.len() - 1
    }
}

// ---------------------------------------------------------------- measure

#[derive(Clone, Debug)]
enum UKind {
    Plain,
    Tab,
    Tcy,
    Ruby { span: usize, ruby: usize, part: Range<usize>, base_adv: f32, ruby_adv: f32, compress: f32, truncated: bool },
}

#[derive(Clone, Debug)]
struct Unit {
    clusters: Range<usize>,
    adv: f32,
    kind: UKind,
}

fn measure(para: &Paragraph, base: &Shaped, rubies: &[(usize, Shaped)], style: &Style) -> Vec<Unit> {
    let n = base.n();
    let ls = style.letter_spacing * style.size;
    let cadv = |i: usize| base.adv[i] + ls;
    // Map ruby spans to cluster ranges.
    let mut ruby_at: Vec<Option<(usize, usize, usize)>> = vec![None; n]; // (span, ruby index, end cluster)
    for (ri, (si, _)) in rubies.iter().enumerate() {
        let sp = &para.spans[*si];
        let a = base.bounds.partition_point(|&b| b < sp.start);
        let b = base.bounds.partition_point(|&b| b < sp.end);
        if a < b && a < n {
            ruby_at[a] = Some((*si, ri, b.min(n)));
        }
    }
    let mut units = Vec::with_capacity(n);
    let mut i = 0;
    while i < n {
        if let Some((span, ri, end)) = ruby_at[i] {
            let rs = &rubies[ri].1;
            let base_adv: f32 = (i..end).map(cadv).sum();
            let ruby_adv: f32 = rs.adv.iter().sum();
            let unit = base_adv.max(ruby_adv);
            if unit <= style.line_length || end - i < 2 {
                let (part, compress, truncated, r_adv) = fit_ruby(&rs.adv, 0..rs.n(), style.line_length);
                units.push(Unit {
                    clusters: i..end,
                    adv: base_adv.max(r_adv),
                    kind: UKind::Ruby { span, ruby: ri, part, base_adv, ruby_adv: r_adv, compress, truncated },
                });
            } else {
                // TY-11: split between base characters, ruby apportioned by length.
                let parts = ((unit / style.line_length).ceil() as usize).clamp(2, end - i);
                let nb = end - i;
                let nr = rs.n();
                let mut r0 = 0;
                for p in 0..parts {
                    let b0 = i + nb * p / parts;
                    let b1 = i + nb * (p + 1) / parts;
                    let r1 = if p + 1 == parts { nr } else { (nr * (b1 - i) / nb).max(r0) };
                    let badv: f32 = (b0..b1).map(cadv).sum();
                    // A part over a single base character can still exceed the line.
                    let (part, compress, truncated, radv) = fit_ruby(&rs.adv, r0..r1, style.line_length);
                    units.push(Unit {
                        clusters: b0..b1,
                        adv: badv.max(radv),
                        kind: UKind::Ruby { span, ruby: ri, part, base_adv: badv, ruby_adv: radv, compress, truncated },
                    });
                    r0 = r1;
                }
            }
            i = end;
            continue;
        }
        match base.kinds[i] {
            CK::Tab => units.push(Unit { clusters: i..i + 1, adv: 0.0, kind: UKind::Tab }),
            CK::Tcy { group } => {
                let r = base.tcy_groups[group as usize].clone();
                units.push(Unit { clusters: r.clone(), adv: style.size + ls, kind: UKind::Tcy });
                i = r.end;
                continue;
            }
            _ => units.push(Unit { clusters: i..i + 1, adv: cadv(i), kind: UKind::Plain }),
        }
        i += 1;
    }
    units
}

/// TY-11: fits ruby clusters `part` into the line, compressing to half and
/// then cutting. Returns the kept part, the compression, whether it was cut and
/// its compressed advance.
fn fit_ruby(adv: &[f32], part: Range<usize>, line_length: f32) -> (Range<usize>, f32, bool, f32) {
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
    let r_adv = adv[kept.clone()].iter().sum::<f32>() * compress;
    (kept, compress, truncated, r_adv)
}

fn tab_width(pen: f32, size: f32) -> f32 {
    let stop = size * 4.0;
    let next = ((pen / stop).floor() + 1.0) * stop;
    next - pen
}

// ---------------------------------------------------------------- break

fn to_icu(s: Strictness) -> LineBreakStrictness {
    match s {
        Strictness::Strict => LineBreakStrictness::Strict,
        Strictness::Normal => LineBreakStrictness::Normal,
        Strictness::Loose => LineBreakStrictness::Loose,
    }
}

/// Returns line ends as unit indices (exclusive).
fn break_lines(s: &str, base: &Shaped, units: &[Unit], style: &Style) -> Vec<usize> {
    let n = units.len();
    if n == 0 {
        return vec![0];
    }
    let mut opts = LineBreakOptions::default();
    opts.strictness = Some(to_icu(style.strictness));
    let icu: Vec<usize> = LineSegmenter::new_auto(opts).segment_str(s).collect();
    let byte_at = |u: usize| base.bounds[units[u].clusters.start];
    // Break permitted before unit k (TY-6, TY-7, TY-8).
    let allowed = |k: usize| -> bool {
        if k == 0 || k >= n {
            return true;
        }
        let b = byte_at(k);
        if icu.binary_search(&b).is_err() {
            return false;
        }
        let prev = s[..b].chars().next_back();
        let next = s[b..].chars().next();
        if let Some(nc) = next
            && text::is_line_start_prohibited(nc, style.strictness)
        {
            return false;
        }
        if let Some(pc) = prev {
            if text::is_line_end_prohibited(pc) {
                return false;
            }
            if let Some(nc) = next
                && text::is_inseparable(pc)
                && text::is_inseparable(nc)
            {
                return false;
            }
        }
        true
    };
    let first_char = |u: usize| -> Option<char> { s[byte_at(u)..].chars().next() };
    let width = |u: usize, pen: f32| -> f32 {
        match units[u].kind {
            UKind::Tab => tab_width(pen, style.size),
            _ => units[u].adv,
        }
    };
    let limit = style.line_length + 0.01;
    let mut ends = Vec::new();
    let mut start = 0;
    while start < n {
        let mut pen = 0.0;
        let mut i = start;
        while i < n {
            let w = width(i, pen);
            if pen + w > limit && i > start {
                break;
            }
            pen += w;
            i += 1;
        }
        if i >= n {
            ends.push(n);
            break;
        }
        let single = units[i].clusters.len() == 1 && matches!(units[i].kind, UKind::Plain);
        let c = first_char(i);
        // Trailing half-width spaces never push a line.
        if single && c.is_some_and(|c| c == ' ') && allowed(i + 1) {
            ends.push(i + 1);
            start = i + 1;
            continue;
        }
        // TY-10: hanging punctuation.
        if style.hanging && single && c.is_some_and(text::is_hanging) && (i + 1 >= n || allowed(i + 1)) {
            ends.push(i + 1);
            start = i + 1;
            continue;
        }
        // TY-9: push out, searching backward within this line (TY-31).
        let mut k = i;
        while k > start && !allowed(k) {
            k -= 1;
        }
        let end = if k > start { k } else { i.max(start + 1) };
        ends.push(end);
        start = end;
    }
    ends
}

// ---------------------------------------------------------------- position

#[allow(
    clippy::too_many_arguments,
    reason = "the caller's shaping buffers and parameters; a struct would exist only for this call"
)]
fn position(
    para: &Paragraph,
    base: &Shaped,
    rubies: &[(usize, Shaped)],
    units: &[Unit],
    ends: &[usize],
    style: &Style,
    faces: &[Arc<Face>],
    ruby_size: f32,
) -> ParagraphLayout {
    let n = base.n();
    let ls = style.letter_spacing * style.size;
    let gap = style.gap();
    let mut out =
        ParagraphLayout { text_len: para.text.len(), pitch: style.pitch, size: style.size, ..Default::default() };
    let mut boxes: Vec<ClusterBox> = Vec::with_capacity(n);
    let mut ruby_glyphs: Vec<PGlyph> = Vec::new();
    let mut ustart = 0;
    for (li, &uend) in ends.iter().enumerate() {
        let em_start = li as f32 * style.pitch + gap;
        let first_cluster = boxes.len();
        let mut pen = 0.0f32;
        for u in &units[ustart..uend] {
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
                UKind::Ruby { span: si, ruby, part, base_adv, ruby_adv, compress, truncated } => {
                    let mut cur = pen + (u.adv - base_adv) / 2.0;
                    for c in u.clusters.clone() {
                        boxes.push(cbox(base, c, li, cur, cur + base.adv[c] + ls));
                        cur += base.adv[c] + ls;
                    }
                    let rs = &rubies[*ruby].1;
                    let r0 = pen + (u.adv - ruby_adv) / 2.0;
                    let ruby_em = em_start - ruby_size;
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
                            size: g.size,
                            inline: r0 + (starts[k] - starts[first]) + g.d_inline * compress,
                            block: ruby_em + g.d_block,
                        });
                    }
                    out.rubies.push(RubyBox {
                        span: *si,
                        line: li as u32,
                        inline0: r0,
                        inline1: r0 + ruby_adv,
                        block0: ruby_em,
                        block1: em_start,
                        truncated: *truncated,
                    });
                    pen += u.adv;
                }
            }
        }
        let (start, end) = if uend > ustart {
            (base.bounds[units[ustart].clusters.start], base.bounds[units[uend - 1].clusters.end])
        } else {
            (0, 0)
        };
        out.lines.push(Line { start, end, first_cluster, extent: pen });
        ustart = uend;
    }
    // Base glyphs, placed through the cluster table.
    let mut glyphs: Vec<PGlyph> = Vec::with_capacity(base.glyphs.len() + ruby_glyphs.len());
    for g in &base.glyphs {
        let b = &boxes[g.cluster as usize];
        let em_start = b.line as f32 * style.pitch + gap;
        glyphs.push(PGlyph {
            kind: g.kind.clone(),
            layer: Layer::Base,
            face: g.face,
            glyph: g.glyph,
            size: g.size,
            inline: b.inline0 + g.d_inline,
            block: em_start + g.d_block,
        });
    }
    // TCY digit block ranges for the caret (ED-52).
    for r in &base.tcy_groups {
        let gl: Vec<&RelGlyph> = base.glyphs.iter().filter(|g| g.cluster as usize == r.start).collect();
        let em_start = boxes[r.start].line as f32 * style.pitch + gap;
        let center = em_start + style.size / 2.0;
        let k = r.len();
        // Approximate each digit's share by equal division of the shaped width.
        let (hi, lo) = if gl.is_empty() {
            (center + style.size / 4.0, center - style.size / 4.0)
        } else {
            let hi = gl.iter().map(|g| g.d_block).fold(f32::MIN, f32::max) + em_start;
            let w = gl.len() as f32 * (hi - (center - (hi - center))) / gl.len() as f32;
            (hi, hi - w)
        };
        for (j, c) in r.clone().enumerate() {
            let a = hi - (hi - lo) * j as f32 / k as f32;
            let b = hi - (hi - lo) * (j + 1) as f32 / k as f32;
            boxes[c].tcy = Some((a, b));
        }
    }
    glyphs.extend(ruby_glyphs);
    // Emphasis marks (TY-17, TY-26, TY-29).
    for sp in &para.spans {
        let SpanKind::Emphasis(mark) = &sp.kind else { continue };
        let m = match mark {
            Mark::Standard => style.standard_mark,
            Mark::Explicit(e) => *e,
        };
        let ch = m.char();
        let Some(face) = faces.iter().find(|f| f.glyph_for(ch).is_some()) else { continue };
        let gid = face.glyph_for(ch).unwrap();
        let ext = face.font.glyph_metrics().extents(read_fonts::types::GlyphId::new(gid));
        let s = ruby_size / face.upem;
        let (icx, icy) = match ext {
            Some(e) => (e.x_bearing + e.width / 2.0, e.y_bearing - e.height / 2.0),
            None => (face.h_advance(gid) / 2.0, face.upem * 0.38),
        };
        let a = base.bounds.partition_point(|&b| b < sp.start);
        let b = base.bounds.partition_point(|&b| b < sp.end).min(n);
        #[allow(clippy::needless_range_loop, reason = "`c` indexes the cluster bounds as well as the boxes")]
        for c in a..b {
            let g = &para.text[base.bounds[c]..base.bounds[c + 1]];
            let gc = g.chars().next().unwrap_or(' ');
            if text::is_whitespace_cluster(g) || text::is_punctuation(gc) {
                continue;
            }
            let bx = &boxes[c];
            let em_start = bx.line as f32 * style.pitch + gap;
            let p_inline = (bx.inline0 + bx.inline1 - ls) / 2.0;
            let p_block = em_start - ruby_size / 2.0;
            let (inline, block) = if style.vertical() {
                (p_inline + icy * s, p_block + icx * s)
            } else {
                (p_inline - icx * s, p_block + icy * s)
            };
            glyphs.push(PGlyph {
                kind: GlyphKind::Upright,
                layer: Layer::Mark,
                face: face.id,
                glyph: gid,
                size: ruby_size,
                inline,
                block,
            });
        }
    }
    out.clusters = boxes;
    out.glyphs = glyphs;
    out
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

// ---------------------------------------------------------------- queries

impl ParagraphLayout {
    pub fn line_count(&self) -> usize {
        self.lines.len().max(1)
    }

    /// Total block extent (TY-3: a constant pitch).
    pub fn extent(&self) -> f32 {
        self.line_count() as f32 * self.pitch
    }

    /// The em box of a line along the block axis.
    pub fn line_em(&self, line: usize) -> (f32, f32) {
        let b1 = (line + 1) as f32 * self.pitch;
        (b1 - self.size, b1)
    }

    fn line_clusters(&self, line: usize) -> &[ClusterBox] {
        let Some(l) = self.lines.get(line) else { return &[] };
        let end = self.lines.get(line + 1).map(|n| n.first_cluster).unwrap_or(self.clusters.len());
        &self.clusters[l.first_cluster..end]
    }

    /// The line holding the caret at `off`.
    pub fn line_of(&self, off: usize, aff: Affinity) -> usize {
        self.caret(off, aff).line
    }

    pub fn line_range(&self, line: usize) -> Range<usize> {
        match self.lines.get(line) {
            Some(l) if !(l.start == 0 && l.end == 0 && self.text_len > 0) => l.start..l.end,
            _ => 0..0,
        }
    }

    /// Caret geometry for an offset (§20.3 "offset to rectangle").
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
            // Between two digits of one horizontal-in-vertical cell (ED-52).
            if let (Some(_), Some((a, _))) = (p.tcy, c.tcy)
                && p.inline0 == c.inline0
                && p.line == c.line
            {
                return mk(c.line as usize, c.inline0, Some((a, c.inline0, c.inline1)));
            }
        }
        mk(c.line as usize, c.inline0, None)
    }

    /// The offset nearest a point (§20.3 "point to offset").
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
                    // Inside a horizontal-in-vertical cell: nearer gap by block.
                    let _ = a;
                    let mid = (a + b) / 2.0;
                    return if bl > mid {
                        (c.start as usize, Affinity::Downstream)
                    } else {
                        (c.end as usize, Affinity::Downstream)
                    };
                }
                let mid = (c.inline0 + c.inline1) / 2.0;
                if inline < mid {
                    return (c.start as usize, Affinity::Downstream);
                }
                // After this cluster: the caret belongs to this line.
                let next_on_line = k + 1 < cs.len();
                return (c.end as usize, if next_on_line { Affinity::Downstream } else { Affinity::Upstream });
            }
        }
        let last = cs.last().unwrap();
        let is_last_line = line + 1 >= self.lines.len();
        (last.end as usize, if is_last_line { Affinity::Downstream } else { Affinity::Upstream })
    }

    /// The ruby box under a point, if any (ED-15).
    pub fn ruby_at(&self, inline: f32, block: f32) -> Option<usize> {
        self.rubies
            .iter()
            .find(|r| inline >= r.inline0 && inline <= r.inline1 && block >= r.block0 && block <= r.block1)
            .map(|r| r.span)
    }

    /// Inline extents per line of a byte range (selection and highlights).
    pub fn range_rects(&self, range: Range<usize>) -> Vec<(usize, f32, f32)> {
        let mut out: Vec<(usize, f32, f32)> = Vec::new();
        for c in &self.clusters {
            let (s, e) = (c.start as usize, c.end as usize);
            if e <= range.start || s >= range.end {
                continue;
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

    /// Start and end offsets of the visual line holding `off` (Home/End).
    pub fn visual_line_bounds(&self, line: usize) -> (usize, usize) {
        let r = self.line_range(line);
        (r.start, r.end)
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
        let chain = e.fonts.chain(&FamilyId::Bundled("noto-serif-jp".into()), mode, 400);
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
        // 」 may not start a line: pushed out with the preceding character.
        let p = Paragraph::new("あいうえお」かき");
        let l = e.layout(&p, &st);
        assert_eq!(lines(&l, &p.text), vec!["あいうえ", "お」かき"]);
        // 。 hangs past the line end (TY-10).
        let p = Paragraph::new("あいうえお。かき");
        let l = e.layout(&p, &st);
        assert_eq!(lines(&l, &p.text), vec!["あいうえお。", "かき"]);
        // Without hanging it is pushed out.
        let mut st2 = st.clone();
        st2.hanging = false;
        let l = e.layout(&p, &st2);
        assert_eq!(lines(&l, &p.text), vec!["あいうえ", "お。かき"]);
        // 「 may not end a line.
        let p = Paragraph::new("あいうえ「おかき」");
        let l = e.layout(&p, &st);
        assert_eq!(lines(&l, &p.text)[0], "あいうえ");
        // Small kana in strict mode may not start a line.
        let p = Paragraph::new("あいうえおっか");
        let l = e.layout(&p, &st);
        assert_eq!(lines(&l, &p.text), vec!["あいうえ", "おっか"]);
    }

    #[test]
    fn termination_on_unbreakable_runs() {
        let e = engine();
        let st = style(&e, WritingMode::Horizontal, 4.0);
        // TY-31: a run of opening brackets longer than the line still breaks.
        let p = Paragraph::new("「「「「「「「「「「");
        let l = e.layout(&p, &st);
        assert!(l.lines.len() >= 3);
        assert!(l.lines.iter().all(|x| x.end > x.start));
        // A paragraph may begin with 」.
        let p = Paragraph::new("」あ");
        assert_eq!(lines(&e.layout(&p, &st), &p.text), vec!["」あ"]);
        // Long Latin word: broken at the line end.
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
        // The span does not fit on line 1 after あいう… it is 2 chars plus ruby 1.5 em = 2 em: fits exactly.
        assert_eq!(lines(&l, &p.text), vec!["あいう鏤刻", "え"]);
        assert_eq!(l.rubies.len(), 1);
        let r = &l.rubies[0];
        assert!(r.block1 <= st.pitch - st.size + 0.01 && r.block0 >= 0.0, "ruby in the gap");
        // Ruby longer than its base widens the base (TY-15).
        let p = notation::read_paragraph("｜字《ながいよみ》あ");
        let l = e.layout(&p, &st);
        let c0 = l.clusters[0];
        let c1 = l.clusters[1];
        assert!(c1.inline0 >= 40.0 - 0.01, "base advance grows to ruby length: {c1:?}");
        assert!(c0.inline0 > 0.0, "base centred");
    }

    #[test]
    fn long_ruby_is_divided() {
        let e = engine();
        let st = style(&e, WritingMode::Horizontal, 4.0);
        let p = notation::read_paragraph("｜一二三四五六《いちにさんしごろくななはち》");
        let l = e.layout(&p, &st);
        assert!(l.lines.len() >= 2);
        assert!(l.rubies.len() >= 2);
    }

    #[test]
    fn divided_ruby_parts_fit_the_line() {
        let e = engine();
        let st = style(&e, WritingMode::Horizontal, 4.0);
        // Two base characters cannot hold a reading this long even when divided.
        let p = notation::read_paragraph(&format!("｜一二《{}》", "い".repeat(40)));
        let l = e.layout(&p, &st);
        assert_eq!(l.rubies.len(), 2);
        for r in &l.rubies {
            assert!(r.inline1 - r.inline0 <= st.line_length + 0.01, "{r:?}");
            assert!(r.truncated);
        }
        assert!(l.lines.iter().all(|x| x.extent <= st.line_length + 0.01), "{:?}", l.lines);
        let ruby_glyphs = l.glyphs.iter().filter(|g| g.layer == Layer::Ruby);
        assert!(ruby_glyphs.clone().count() > 0);
        assert!(ruby_glyphs.clone().all(|g| g.inline >= -0.01 && g.inline <= st.line_length + 0.01));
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
    fn orientation_in_vertical() {
        let e = engine();
        let st = style(&e, WritingMode::Vertical, 40.0);
        let p = Paragraph::new("あabc漢");
        let l = e.layout(&p, &st);
        let kinds: Vec<&GlyphKind> = l.glyphs.iter().map(|g| &g.kind).collect();
        assert_eq!(kinds.iter().filter(|k| ***k == GlyphKind::Sideways).count(), 3);
        // Horizontal-in-vertical: two digits in one cell.
        let p = Paragraph::new("第12話");
        let l = e.layout(&p, &st);
        assert!(l.clusters[1].tcy.is_some() && l.clusters[2].tcy.is_some());
        assert_eq!(l.clusters[1].inline0, l.clusters[2].inline0);
        assert!((l.clusters[3].inline0 - 40.0).abs() < 0.01, "{:?}", l.clusters);
        // Three digits stay rotated with the default setting.
        let p = Paragraph::new("第123話");
        let l = e.layout(&p, &st);
        assert!(l.clusters[1].tcy.is_none());
        // Caret between the digits is a bar inside the cell.
        let p = Paragraph::new("第12話");
        let l = e.layout(&p, &st);
        let c = l.caret(p.text.find('2').unwrap(), Affinity::Downstream);
        assert!(c.in_cell.is_some());
        // In horizontal mode everything is upright.
        let st = style(&e, WritingMode::Horizontal, 40.0);
        let l = e.layout(&Paragraph::new("あabc"), &st);
        assert!(l.glyphs.iter().all(|g| g.kind == GlyphKind::Upright));
    }

    #[test]
    fn emoji_tofu_tab() {
        let e = engine();
        let st = style(&e, WritingMode::Vertical, 40.0);
        let l = e.layout(&Paragraph::new("あ👍🏽い"), &st);
        assert!(l.glyphs.iter().find(|g| matches!(g.kind, GlyphKind::Emoji(_))).is_some());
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
        // Click in the right half of い lands after it.
        let (off, _) = l.hit(35.0, 30.0);
        assert_eq!(off, "あい".len());
        // Click past the end of line 0 gives the soft-wrap end, upstream.
        let (off, aff) = l.hit(150.0, 10.0);
        assert_eq!((off, aff), (soft, Affinity::Upstream));
        let r = l.range_rects(3..soft + 3);
        assert_eq!(r.len(), 2);
        // Empty paragraph.
        let l = e.layout(&Paragraph::new(""), &st);
        assert_eq!(l.line_count(), 1);
        assert_eq!(l.caret(0, Affinity::Downstream).inline, 0.0);
    }

    #[test]
    fn ligature_carets_divide_evenly() {
        let e = engine();
        let mut st = style(&e, WritingMode::Horizontal, 40.0);
        st.chain = e.fonts.chain(&FamilyId::Bundled("noto-sans-jp".into()), WritingMode::Horizontal, 400);
        let l = e.layout(&Paragraph::new("fi"), &st);
        assert_eq!(l.clusters.len(), 2);
        assert!(l.clusters[1].inline0 > l.clusters[0].inline0);
    }

    /// A 20,000-character paragraph (AR-39) is laid out whole, and laying it
    /// out again from warm caches gives the same result. Its speed is a
    /// budget of §20.11, measured by `cargo bench -p ruqoku-text`.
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
        // 40 characters a line, give or take kinsoku.
        assert!((490..=520).contains(&cold.lines.len()), "{} lines", cold.lines.len());
        assert_eq!(cold.clusters.len(), 20_000);
        let warm = e.layout(&p, &st);
        assert_eq!(warm.lines, cold.lines);
        assert_eq!(warm.clusters, cold.clusters);
        assert_eq!(warm.glyphs, cold.glyphs);
    }
}
