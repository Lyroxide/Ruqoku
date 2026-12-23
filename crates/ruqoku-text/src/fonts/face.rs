use std::path::Path;
use std::sync::Arc;

use read_fonts::model::Font;
use read_fonts::model::glyph::outline::{DrawMemory, DrawOptions, OutlineGlyph, PathSink, UnscaledOutlineSink};
use read_fonts::tables::glyf::PointFlags;
use read_fonts::types::{GlyphId, Tag};
use read_fonts::{FileRef, FontRef, TableProvider};
use write_fonts::dump_table;

use ruqoku_core::font::FamilyId;

use super::jis;
use super::mmap::MappedFile;
use super::{FaceId, FontClass, FontError};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ContentKey {
    hash: blake3::Hash,
    index: u32,
    instance: Option<u32>,
}

impl ContentKey {
    pub(super) fn of(file: &[u8], index: u32, instance: Option<u32>) -> Self {
        ContentKey { hash: blake3::hash(file), index, instance }
    }

    fn private_name(&self) -> String {
        match self.instance {
            None => format!("Rq{}i{}", &self.hash.to_hex()[..16], self.index),
            Some(v) => format!("Rq{}i{}v{v}", &self.hash.to_hex()[..16], self.index),
        }
    }
}

/// Severity of a validation finding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IssueSeverity {
    Warning,
    Note,
}

/// A non-fatal validation finding for a font face.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FontIssue {
    /// Missing one or more hiragana, katakana, or JIS level-1 kanji characters.
    MissingJapanese,
    /// Lacks OpenType `vert` and `vrt2` features.
    NoVerticalAlternates,
    /// Lacks vertical metrics (`vmtx`).
    NoVerticalMetrics,
    /// Variable font (`fvar` table present).
    VariableFont,
}

impl FontIssue {
    pub fn severity(self) -> IssueSeverity {
        match self {
            FontIssue::MissingJapanese | FontIssue::NoVerticalAlternates => IssueSeverity::Warning,
            FontIssue::NoVerticalMetrics | FontIssue::VariableFont => IssueSeverity::Note,
        }
    }

    /// Localization key for the message shown in Settings.
    pub fn key(self) -> &'static str {
        match self {
            FontIssue::MissingJapanese => "fonts.validate.missing_japanese",
            FontIssue::NoVerticalAlternates => "fonts.validate.no_vert",
            FontIssue::NoVerticalMetrics => "fonts.validate.no_vmtx",
            FontIssue::VariableFont => "fonts.validate.variable",
        }
    }
}

/// Result of validating a font face on import or first selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontValidation {
    /// True if all hiragana, katakana, and JIS level-1 kanji are covered.
    pub has_jp_coverage: bool,
    /// True if the GSUB table has `vert` or `vrt2`.
    pub has_vert: bool,
    /// True if the `vmtx` table is present.
    pub has_vmtx: bool,
    /// True if the `fvar` table is present.
    pub is_variable: bool,
}

impl FontValidation {
    /// All warnings and notes, warnings first.
    pub fn issues(&self) -> Vec<FontIssue> {
        let mut out = Vec::new();
        if !self.has_jp_coverage {
            out.push(FontIssue::MissingJapanese);
        }
        if !self.has_vert {
            out.push(FontIssue::NoVerticalAlternates);
        }
        if !self.has_vmtx {
            out.push(FontIssue::NoVerticalMetrics);
        }
        if self.is_variable {
            out.push(FontIssue::VariableFont);
        }
        out
    }
}

/// Validates a face in a font or collection buffer.
///
/// Refuses files that fail to parse or contain no glyph outlines.
pub fn validate_face(bytes: &[u8], index: u32) -> Result<FontValidation, FontError> {
    let fref = FontRef::from_index(bytes, index).map_err(|_| FontError::NotAFont)?;
    validate_font_ref(&fref)
}

/// Validates a face in a font file on disk via memory-mapping.
pub fn validate_file_face(path: &Path, index: u32) -> Result<FontValidation, FontError> {
    let mapped = MappedFile::open(path).map_err(|e| FontError::Unreadable(e.kind()))?;
    validate_face(&mapped, index)
}

pub(super) fn validate_font_ref(fref: &FontRef<'_>) -> Result<FontValidation, FontError> {
    if !has_outlines(fref) {
        return Err(FontError::NoOutlines);
    }
    Ok(FontValidation {
        has_jp_coverage: jis::has_japanese_coverage(fref),
        has_vert: has_feature(fref, &[b"vert", b"vrt2"]),
        has_vmtx: fref.table_data(Tag::new(b"vmtx")).is_some(),
        is_variable: fref.table_data(Tag::new(b"fvar")).is_some(),
    })
}

/// A named instance in a variable font's `fvar` table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedInstanceInfo {
    /// Zero-based index into `fvar`'s named instances.
    pub index: u32,
    pub style: String,
    pub weight: u16,
}

pub(super) fn named_instances_of(fref: &FontRef<'_>) -> Vec<NamedInstanceInfo> {
    let Ok(fvar) = fref.fvar() else { return Vec::new() };
    let Ok(axes) = fvar.axes() else { return Vec::new() };
    let Ok(instances) = fvar.instances() else { return Vec::new() };
    let fallback_weight = fref.os2().map_or(400, |t| t.us_weight_class());
    let wght_axis = axes.iter().position(|a| a.axis_tag() == Tag::new(b"wght"));
    let mut out = Vec::with_capacity(instances.len());
    for (idx, inst) in instances.iter().enumerate() {
        let Ok(inst) = inst else { continue };
        let style = name_string(fref, &[inst.subfamily_name_id.to_u16()]).unwrap_or_default();
        let weight = wght_axis
            .and_then(|pos| inst.coordinates.get(pos))
            .map(|c| c.get().to_f32().round().clamp(1.0, 1000.0) as u16)
            .unwrap_or(fallback_weight);
        out.push(NamedInstanceInfo { index: idx as u32, style, weight });
    }
    out
}

/// Resolves which `fvar` named instance to pin for a face.
///
/// Returns `None` for static fonts or when the default instance should be used.
pub(super) fn resolve_named_instance(
    fref: &FontRef<'_>,
    requested_instance: Option<u32>,
    requested_style: Option<&str>,
    requested_weight: u16,
) -> Option<u32> {
    let fvar = fref.fvar().ok()?;
    let axes = fvar.axes().ok()?;
    let instances = fvar.instances().ok()?;
    let count = instances.len() as u32;
    if count == 0 {
        return None;
    }
    if let Some(idx) = requested_instance {
        return (idx < count).then_some(idx);
    }
    if let Some(style) = requested_style.map(str::trim).filter(|s| !s.is_empty()) {
        for (idx, inst) in instances.iter().enumerate() {
            let Ok(inst) = inst else { continue };
            if let Some(name) = name_string(fref, &[inst.subfamily_name_id.to_u16()])
                && name.eq_ignore_ascii_case(style)
            {
                return Some(idx as u32);
            }
        }
        // No named instance matches the chosen style: use the default instance.
        return None;
    }
    let wght_pos = axes.iter().position(|a| a.axis_tag() == Tag::new(b"wght"))?;
    let mut best: Option<(u32, u16, usize)> = None;
    for (idx, inst) in instances.iter().enumerate() {
        let Ok(inst) = inst else { continue };
        let Some(w) = inst.coordinates.get(wght_pos) else { continue };
        let w = w.get().to_f32().round().clamp(1.0, 1000.0) as u16;
        let diff = w.abs_diff(requested_weight);
        if diff > 50 {
            continue;
        }
        let non_default_other = axes
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != wght_pos)
            .filter(|&(i, ax)| {
                inst.coordinates
                    .get(i)
                    .is_some_and(|c| (c.get().to_f32() - ax.default_value().to_f32()).abs() > 0.01)
            })
            .count();
        if best.is_none_or(|(_, bd, bo)| (non_default_other, diff) < (bo, bd)) {
            best = Some((idx as u32, diff, non_default_other));
        }
    }
    best.map(|(idx, _, _)| idx)
}

pub struct Face {
    pub id: FaceId,
    /// The family it was first loaded for.
    pub family: FamilyId,
    pub weight: u16,
    pub private_name: String,
    /// The standalone, renamed (and instance-pinned) font. The engine reads
    /// these bytes and the framework is given the same ones.
    pub data: Arc<MappedFile>,
    pub font: Font,
    pub upem: f32,
    /// Ascender and descender of the em box as fractions of the em (descender negative).
    pub ascender: f32,
    pub descender: f32,
    pub has_vmtx: bool,
    /// Whether it lends its ASCII and leaves every other character to the
    /// faces after it.
    pub(super) ascii_only: bool,
    /// See [`bmp_coverage`].
    bmp_coverage: Arc<[u64; 1024]>,
}

impl std::fmt::Debug for Face {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Face")
            .field("id", &self.id)
            .field("family", &self.family)
            .field("weight", &self.weight)
            .finish()
    }
}

pub(super) struct ParsedFace {
    family: FamilyId,
    weight: u16,
    private_name: String,
    data: Arc<MappedFile>,
    font: Font,
    upem: f32,
    ascender: f32,
    descender: f32,
    has_vmtx: bool,
    bmp_coverage: Arc<[u64; 1024]>,
}

/// One bit for each character of the Basic Multilingual Plane that
/// `map_unicode` finds a glyph for.
fn bmp_coverage(font: &Font) -> Arc<[u64; 1024]> {
    let map = font.charmap();
    // The charmap's list leaves out the Latin that a symbol font maps.
    let latin = (0..=0xFFu32).filter(|&c| map.map_unicode(c).is_some_and(|g| g != GlyphId::NOTDEF));
    let mut bits = [0u64; 1024];
    for c in map.unicodes().map(|(c, _)| c).chain(latin) {
        if let Some(word) = bits.get_mut(c as usize >> 6) {
            *word |= 1 << (c & 63);
        }
    }
    Arc::new(bits)
}

impl ParsedFace {
    pub(super) fn into_face(self, id: FaceId) -> Face {
        Face {
            id,
            family: self.family,
            weight: self.weight,
            private_name: self.private_name,
            data: self.data,
            font: self.font,
            upem: self.upem,
            ascender: self.ascender,
            descender: self.descender,
            has_vmtx: self.has_vmtx,
            ascii_only: false,
            bmp_coverage: self.bmp_coverage,
        }
    }
}

impl Face {
    /// The same face under another id, there only for its ASCII. The framework
    /// knows both by one name.
    pub(super) fn ascii(&self, id: FaceId) -> Face {
        Face {
            id,
            family: self.family.clone(),
            weight: self.weight,
            private_name: self.private_name.clone(),
            data: self.data.clone(),
            font: self.font.clone(),
            upem: self.upem,
            ascender: self.ascender,
            descender: self.descender,
            has_vmtx: self.has_vmtx,
            ascii_only: true,
            bmp_coverage: self.bmp_coverage.clone(),
        }
    }

    /// `lasting` is where `file` was read from if it stays as it is while the
    /// application runs, and the face may then use the file's own pages.
    pub(super) fn parse(
        file: &[u8],
        lasting: Option<&Path>,
        key: ContentKey,
        family: FamilyId,
    ) -> Result<ParsedFace, FontError> {
        let original = FontRef::from_index(file, key.index).map_err(|_| FontError::NotAFont)?;
        if !has_outlines(&original) {
            return Err(FontError::NoOutlines);
        }
        let private_name = key.private_name();
        let name = dump_table(&private_name_table(&private_name)).map_err(|e| FontError::Rewrite(e.to_string()))?;
        let raw_standalone = lasting
            .and_then(|path| MappedFile::with_tables(path, &[(Tag::new(b"name"), name)]))
            .map_or_else(|| standalone(&original, &private_name).map(MappedFile::Owned), Ok)?;
        let (data, font, weight) = pin_if_variable(&original, raw_standalone, &private_name, key.instance)?;
        let fref = FontRef::new(&data).map_err(|_| FontError::NotAFont)?;
        let has_vmtx = fref.table_data(Tag::new(b"vmtx")).is_some();
        let upem = font.units_per_em() as f32;
        let m = font.metrics();
        let line = if m.use_typo_metrics || m.typo_line.is_some() { m.typo_line.or(m.hhea_line) } else { m.hhea_line };
        let (asc, desc) =
            line.map(|l| (l.ascender.to_f32(), l.descender.to_f32())).unwrap_or((upem * 0.88, -upem * 0.12));
        let bmp_coverage = bmp_coverage(&font);
        Ok(ParsedFace {
            family,
            weight,
            private_name,
            data,
            font,
            upem,
            ascender: asc / upem,
            descender: desc / upem,
            has_vmtx,
            bmp_coverage,
        })
    }

    pub fn glyph_for(&self, c: char) -> Option<u32> {
        if self.ascii_only && !c.is_ascii() {
            return None;
        }
        self.font.charmap().map_unicode(c).map(|g| g.to_u32()).filter(|&g| g != 0)
    }

    #[inline]
    pub fn covers_char(&self, c: char) -> bool {
        if self.ascii_only && !c.is_ascii() {
            return false;
        }
        let u = c as u32;
        if u < 0x10000 {
            let idx = u as usize;
            (self.bmp_coverage[idx >> 6] & (1u64 << (idx & 63))) != 0
        } else {
            self.glyph_for(c).is_some()
        }
    }

    pub fn covers(&self, cluster: &str) -> bool {
        let mut chars = cluster.chars();
        let Some(first) = chars.next() else { return true };
        if chars.next().is_none() {
            return is_ignorable(first) || self.covers_char(first);
        }
        cluster.chars().filter(|&c| !is_ignorable(c)).all(|c| self.covers_char(c))
    }

    /// Horizontal advance of a glyph in font units.
    pub fn h_advance(&self, glyph: u32) -> f32 {
        self.font.glyph_metrics().h_advance(GlyphId::new(glyph))
    }

    /// The advance of a character at `size`, for verification against the framework.
    pub fn char_advance(&self, c: char, size: f32) -> Option<f32> {
        self.glyph_for(c).map(|g| self.h_advance(g) * size / self.upem)
    }

    /// The baseline position within a one-em box, from its top, as a fraction of the em.
    pub fn baseline_in_em(&self) -> f32 {
        let total = self.ascender - self.descender;
        if total > 0.0 { self.ascender / total } else { 0.88 }
    }
}

/// Characters that do not need a glyph of their own for coverage.
pub fn is_ignorable(c: char) -> bool {
    matches!(c as u32, 0xFE00..=0xFE0F | 0xE0100..=0xE01EF | 0x200B..=0x200D | 0x2060 | 0xFEFF)
}

fn pin_if_variable(
    original: &FontRef<'_>,
    raw_standalone: MappedFile,
    private_name: &str,
    instance_idx: Option<u32>,
) -> Result<(Arc<MappedFile>, Font, u16), FontError> {
    let default_weight = original.os2().map_or(400, |t| t.us_weight_class());
    let data = Arc::new(raw_standalone);
    let shared: Arc<dyn AsRef<[u8]> + Send + Sync> = data.clone();
    let base_font = Font::new(shared, 0).ok_or(FontError::NotAFont)?;
    let Some(idx) = instance_idx else {
        return Ok((data, base_font, default_weight));
    };
    let inst_weight = base_font
        .named_instances()
        .get(idx)
        .and_then(|ni| ni.variations().find(|v| v.tag == Tag::new(b"wght")))
        .map(|v| v.value.round().clamp(1.0, 1000.0) as u16)
        .unwrap_or(default_weight);
    let instanced = base_font.instance_builder().named_instance(idx).build();
    if instanced.normalized_coords().is_empty() {
        return Ok((data, instanced, inst_weight));
    }
    // Bake the instance into a static standalone font, so that GPUI's
    // rasterizer, harfrust and the engine read the same outlines and advances
    // whatever a renderer does with variations.
    let baked = Arc::new(MappedFile::Owned(bake_instance(original, &instanced, private_name, inst_weight)?));
    let baked_shared: Arc<dyn AsRef<[u8]> + Send + Sync> = baked.clone();
    let baked_font = Font::new(baked_shared, 0).ok_or(FontError::NotAFont)?;
    Ok((baked, baked_font, inst_weight))
}

struct ContourCollector {
    contours: Vec<write_fonts::tables::glyf::Contour>,
    current: Vec<read_fonts::tables::glyf::CurvePoint>,
}

impl ContourCollector {
    fn new() -> Self {
        Self { contours: Vec::new(), current: Vec::new() }
    }
}

impl UnscaledOutlineSink for ContourCollector {
    fn start_contour(&mut self) {
        self.current.clear();
    }

    fn point(&mut self, x: i32, y: i32, flags: PointFlags) {
        use read_fonts::tables::glyf::CurvePoint;
        let x = x.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        let y = y.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        let pt = if flags.is_on_curve() {
            CurvePoint::on_curve(x, y)
        } else if flags.is_off_curve_cubic() {
            CurvePoint::off_curve_cubic(x, y)
        } else {
            CurvePoint::off_curve(x, y)
        };
        self.current.push(pt);
    }

    fn end_contour(&mut self) {
        if !self.current.is_empty() {
            self.contours.push(std::mem::take(&mut self.current).into());
        }
    }
}

/// Font units: less than the rounding of `glyf`'s whole-unit points.
const CUBIC_TOLERANCE: f64 = 0.5;

/// Collects an outline as lines and quadratic curves for a `glyf` glyph,
/// each cubic curve replaced by quadratic ones within [`CUBIC_TOLERANCE`].
#[derive(Default)]
struct QuadraticPath {
    path: kurbo::BezPath,
    current: kurbo::Point,
}

fn point(x: f32, y: f32) -> kurbo::Point {
    kurbo::Point::new(f64::from(x), f64::from(y))
}

impl PathSink for QuadraticPath {
    fn move_to(&mut self, x: f32, y: f32) {
        self.current = point(x, y);
        self.path.move_to(self.current);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.current = point(x, y);
        self.path.line_to(self.current);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.current = point(x, y);
        self.path.quad_to(point(cx0, cy0), self.current);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let cubic = kurbo::CubicBez::new(self.current, point(cx0, cy0), point(cx1, cy1), point(x, y));
        match cubic.approx_spline(CUBIC_TOLERANCE) {
            Some(spline) => spline.to_quads().for_each(|q| self.path.quad_to(q.p1, q.p2)),
            None => cubic.to_quads(CUBIC_TOLERANCE).for_each(|(_, _, q)| self.path.quad_to(q.p1, q.p2)),
        }
        self.current = cubic.p3;
    }

    fn close(&mut self) {
        self.path.close_path();
    }
}

/// Bakes a variable font at `instanced`'s location into a static TrueType
/// font binary with `private_name`. Other outlines, such as
/// `CFF2` charstrings, become `glyf` outlines.
fn bake_instance(
    original: &FontRef<'_>,
    instanced: &Font,
    private_name: &str,
    weight: u16,
) -> Result<Vec<u8>, FontError> {
    use write_fonts::FontBuilder;
    use write_fonts::from_obj::ToOwnedTable;
    use write_fonts::tables::glyf::{GlyfLocaBuilder, Glyph, SimpleGlyph};
    use write_fonts::tables::head::Head;
    use write_fonts::tables::hhea::Hhea;
    use write_fonts::tables::hmtx::{Hmtx, LongMetric};
    use write_fonts::tables::maxp::Maxp;
    use write_fonts::tables::os2::Os2;
    use write_fonts::tables::vhea::Vhea;
    use write_fonts::tables::vmtx::Vmtx;
    use write_fonts::types::{FWord, UfWord};

    let num_glyphs = instanced.num_glyphs();
    let num_glyphs_u16 = u16::try_from(num_glyphs).map_err(|_| FontError::Rewrite("too many glyphs".into()))?;
    if num_glyphs_u16 == 0 {
        return Err(FontError::NoOutlines);
    }
    let outlines = instanced.outline_glyphs();
    let gmetrics = instanced.glyph_metrics();
    let orig_hmtx = original.hmtx().ok();
    let orig_vmtx = original.vmtx().ok();

    let mut glyf_builder = GlyfLocaBuilder::new();
    let mut h_metrics = Vec::with_capacity(num_glyphs as usize);
    let mut v_metrics = Vec::with_capacity(if orig_vmtx.is_some() { num_glyphs as usize } else { 0 });

    let mut max_points: u16 = 0;
    let mut max_contours: u16 = 0;
    let mut font_bbox: Option<(i16, i16, i16, i16)> = None;
    let mut adv_max: u16 = 0;
    let mut min_lsb: Option<i16> = None;
    let mut min_rsb: Option<i16> = None;
    let mut x_max_extent: Option<i16> = None;
    let mut v_adv_max: u16 = 0;
    let mut min_tsb: Option<i16> = None;
    let mut min_bsb: Option<i16> = None;
    let mut y_max_extent: Option<i16> = None;

    for gid_u32 in 0..num_glyphs {
        let gid = GlyphId::new(gid_u32);
        let (simple, x_bearing) = match outlines.get(gid) {
            Some(outline @ OutlineGlyph::Glyf(_)) => {
                let mut collector = ContourCollector::new();
                let drawn = outline.draw_unscaled(DrawMemory::Scratch, &mut collector).ok();
                let simple = (!collector.contours.is_empty()).then(|| SimpleGlyph {
                    bbox: Default::default(),
                    contours: collector.contours,
                    instructions: Vec::new(),
                    overlaps: drawn.is_some_and(|d| d.has_overlaps),
                });
                (simple, drawn.and_then(|d| d.x_bearing))
            }
            Some(outline) => {
                let mut path = QuadraticPath::default();
                let drawn = outline.draw(&DrawOptions::new(), DrawMemory::Scratch, &mut path);
                (drawn.ok().and_then(|_| SimpleGlyph::from_bezpath(&path.path).ok()), None)
            }
            None => (None, None),
        };
        let glyph = match simple {
            Some(mut simple) => {
                let pts: usize = simple.contours.iter().map(|c| c.len()).sum();
                max_points = max_points.max(pts.min(u16::MAX as usize) as u16);
                max_contours = max_contours.max(simple.contours.len().min(u16::MAX as usize) as u16);
                simple.recompute_bounding_box();
                Glyph::Simple(simple)
            }
            None => Glyph::Empty,
        };

        let bbox = glyph.bbox();
        if let Some(bb) = bbox {
            font_bbox = Some(match font_bbox {
                None => (bb.x_min, bb.y_min, bb.x_max, bb.y_max),
                Some((x0, y0, x1, y1)) => (x0.min(bb.x_min), y0.min(bb.y_min), x1.max(bb.x_max), y1.max(bb.y_max)),
            });
        }

        let adv = gmetrics.h_advance(gid).round().clamp(0.0, u16::MAX as f32) as u16;
        let lsb = x_bearing
            .map(|x| x.round().clamp(i16::MIN as f32, i16::MAX as f32) as i16)
            .or_else(|| bbox.map(|bb| bb.x_min))
            .or_else(|| orig_hmtx.as_ref().and_then(|t| t.side_bearing(gid)))
            .unwrap_or(0);
        h_metrics.push(LongMetric::new(adv, lsb));
        adv_max = adv_max.max(adv);
        if let Some(bb) = bbox {
            let width = i32::from(bb.x_max) - i32::from(bb.x_min);
            let rsb = (i32::from(adv) - (i32::from(lsb) + width)).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
            let ext = (i32::from(lsb) + width).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
            min_lsb = Some(min_lsb.map_or(lsb, |m| m.min(lsb)));
            min_rsb = Some(min_rsb.map_or(rsb, |m| m.min(rsb)));
            x_max_extent = Some(x_max_extent.map_or(ext, |m| m.max(ext)));
        }

        if let Some(orig_v) = &orig_vmtx {
            let v_adv = gmetrics.v_advance(gid).round().clamp(0.0, u16::MAX as f32) as u16;
            let tsb = orig_v.side_bearing(gid).unwrap_or(0);
            v_metrics.push(LongMetric::new(v_adv, tsb));
            v_adv_max = v_adv_max.max(v_adv);
            if let Some(bb) = bbox {
                let height = i32::from(bb.y_max) - i32::from(bb.y_min);
                let bsb = (i32::from(v_adv) - (i32::from(tsb) + height)).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
                let ext = (i32::from(tsb) + height).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
                min_tsb = Some(min_tsb.map_or(tsb, |m| m.min(tsb)));
                min_bsb = Some(min_bsb.map_or(bsb, |m| m.min(bsb)));
                y_max_extent = Some(y_max_extent.map_or(ext, |m| m.max(ext)));
            }
        }

        glyf_builder.add_glyph(&glyph).map_err(|e| FontError::Rewrite(e.to_string()))?;
    }

    let (glyf, loca, loca_format) = glyf_builder.build();
    let mut b = FontBuilder::new();
    b.add_table(&private_name_table(private_name)).map_err(|e| FontError::Rewrite(e.to_string()))?;
    b.add_table(&glyf).map_err(|e| FontError::Rewrite(e.to_string()))?;
    b.add_table(&loca).map_err(|e| FontError::Rewrite(e.to_string()))?;
    b.add_table(&Hmtx::new(h_metrics, Vec::new())).map_err(|e| FontError::Rewrite(e.to_string()))?;

    let mut head: Head = original.head().map_err(|_| FontError::NotAFont)?.to_owned_table();
    head.index_to_loc_format = loca_format as i16;
    if let Some((x0, y0, x1, y1)) = font_bbox {
        head.x_min = x0;
        head.y_min = y0;
        head.x_max = x1;
        head.y_max = y1;
    }
    b.add_table(&head).map_err(|e| FontError::Rewrite(e.to_string()))?;

    let mut hhea: Hhea = original.hhea().map_err(|_| FontError::NotAFont)?.to_owned_table();
    hhea.number_of_h_metrics = num_glyphs_u16;
    hhea.advance_width_max = UfWord::new(adv_max);
    if let Some(v) = min_lsb {
        hhea.min_left_side_bearing = FWord::new(v);
    }
    if let Some(v) = min_rsb {
        hhea.min_right_side_bearing = FWord::new(v);
    }
    if let Some(v) = x_max_extent {
        hhea.x_max_extent = FWord::new(v);
    }
    b.add_table(&hhea).map_err(|e| FontError::Rewrite(e.to_string()))?;

    if !v_metrics.is_empty()
        && let Ok(vhea_ref) = original.vhea()
    {
        let mut vhea: Vhea = vhea_ref.to_owned_table();
        vhea.number_of_long_ver_metrics = num_glyphs_u16;
        vhea.advance_height_max = UfWord::new(v_adv_max);
        if let Some(v) = min_tsb {
            vhea.min_top_side_bearing = FWord::new(v);
        }
        if let Some(v) = min_bsb {
            vhea.min_bottom_side_bearing = FWord::new(v);
        }
        if let Some(v) = y_max_extent {
            vhea.y_max_extent = FWord::new(v);
        }
        b.add_table(&vhea).map_err(|e| FontError::Rewrite(e.to_string()))?;
        b.add_table(&Vmtx::new(v_metrics, Vec::new())).map_err(|e| FontError::Rewrite(e.to_string()))?;
    }

    let mut maxp: Maxp = original.maxp().map_err(|_| FontError::NotAFont)?.to_owned_table();
    maxp.num_glyphs = num_glyphs_u16;
    maxp.max_points = Some(max_points);
    maxp.max_contours = Some(max_contours);
    maxp.max_composite_points = Some(0);
    maxp.max_composite_contours = Some(0);
    maxp.max_zones.get_or_insert(1);
    for field in [
        &mut maxp.max_twilight_points,
        &mut maxp.max_storage,
        &mut maxp.max_function_defs,
        &mut maxp.max_instruction_defs,
        &mut maxp.max_stack_elements,
    ] {
        field.get_or_insert(0);
    }
    maxp.max_size_of_instructions = Some(0);
    maxp.max_component_elements = Some(0);
    maxp.max_component_depth = Some(0);
    b.add_table(&maxp).map_err(|e| FontError::Rewrite(e.to_string()))?;

    if let Ok(os2_ref) = original.os2() {
        let mut os2: Os2 = os2_ref.to_owned_table();
        os2.us_weight_class = weight;
        b.add_table(&os2).map_err(|e| FontError::Rewrite(e.to_string()))?;
    }

    const STRIP: &[&[u8; 4]] = &[
        b"fvar", b"gvar", b"avar", b"HVAR", b"VVAR", b"MVAR", b"cvar", b"STAT", b"fpgm", b"prep", b"cvt ", b"DSIG",
        b"CFF2",
    ];
    for record in original.table_directory().table_records() {
        let tag = record.tag();
        if b.contains(tag) || STRIP.iter().any(|t| Tag::new(t) == tag) {
            continue;
        }
        if let Some(data) = original.table_data(tag) {
            b.add_raw(tag, data.as_bytes());
        }
    }
    Ok(b.build())
}

pub(super) fn private_name_table(name: &str) -> write_fonts::tables::name::Name {
    use write_fonts::tables::name::{Name, NameRecord};
    use write_fonts::types::NameId;
    let mut records = Vec::new();
    for (id, s) in [(1u16, name), (2, "Regular"), (3, name), (4, name), (6, name)] {
        records.push(NameRecord::new(3, 1, 0x409, NameId::new(id), String::from(s).into()));
    }
    records.sort_by_key(|r| (r.platform_id, r.encoding_id, r.language_id, r.name_id));
    Name::new(records)
}

fn standalone(font: &FontRef, name: &str) -> Result<Vec<u8>, FontError> {
    use write_fonts::FontBuilder;
    let mut b = FontBuilder::new();
    b.add_table(&private_name_table(name)).map_err(|e| FontError::Rewrite(e.to_string()))?;
    b.copy_missing_tables(font.clone());
    Ok(b.build())
}

pub(super) fn has_outlines(f: &FontRef) -> bool {
    [b"glyf", b"CFF ", b"CFF2"].iter().any(|t| f.table_data(Tag::new(t)).is_some())
}

fn has_feature(f: &FontRef, tags: &[&[u8; 4]]) -> bool {
    let Ok(gsub) = f.gsub() else { return false };
    let Ok(list) = gsub.feature_list() else { return false };
    list.feature_records().iter().any(|r| tags.iter().any(|t| r.feature_tag() == Tag::new(t)))
}

/// A face in a font file, as listed before it is loaded: for choosing the
/// faces of a collection and for describing an imported or system
/// family to the registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaceInfo {
    /// Its place in a collection file; 0 in a single-face file.
    pub index: u32,
    /// The typographic family and style names where the font has them, in
    /// English where it has that.
    pub family: String,
    pub style: String,
    pub weight: u16,
    pub class: FontClass,
}

/// The faces in a font or collection file. Only the tables that name and
/// classify a face are read.
pub fn faces_in(file: &[u8]) -> Result<Vec<FaceInfo>, FontError> {
    let fonts: Vec<FontRef> = match FileRef::new(file).map_err(|_| FontError::NotAFont)? {
        FileRef::Font(f) => vec![f],
        FileRef::Collection(c) => {
            (0..c.len()).map(|i| c.get(i)).collect::<Result<_, _>>().map_err(|_| FontError::NotAFont)?
        }
    };
    Ok(fonts.iter().zip(0..).map(|(f, index)| face_info_of(f, index)).collect())
}

/// The faces in a font or collection file on disk, read via memory-mapping.
pub fn faces_in_file(path: &Path) -> Result<Vec<FaceInfo>, FontError> {
    let mapped = MappedFile::open(path).map_err(|e| FontError::Unreadable(e.kind()))?;
    faces_in(&mapped)
}

pub(super) fn face_info_of(f: &FontRef<'_>, index: u32) -> FaceInfo {
    let family = name_string(f, &[16, 1]).unwrap_or_default();
    FaceInfo {
        index,
        style: name_string(f, &[17, 2]).unwrap_or_default(),
        weight: f.os2().map_or(400, |t| t.us_weight_class()),
        class: guess_class(f, &family),
        family,
    }
}

pub(super) fn name_string(font: &FontRef, ids: &[u16]) -> Option<String> {
    const PLATFORM_WINDOWS: u16 = 3;
    const LANG_ENGLISH_US: u16 = 0x409;
    let name = font.name().ok()?;
    ids.iter().find_map(|&id| {
        let mut best: Option<(u8, String)> = None;
        for r in name.name_record().iter().filter(|r| r.name_id().to_u16() == id) {
            let rank = match (r.platform_id(), r.language_id()) {
                (PLATFORM_WINDOWS, LANG_ENGLISH_US) => 0,
                (PLATFORM_WINDOWS, _) => 1,
                _ => 2,
            };
            if best.as_ref().is_none_or(|(b, _)| rank < *b)
                && let Ok(s) = r.string(name.string_data())
            {
                best = Some((rank, s.to_string()));
            }
        }
        best.map(|(_, s)| s)
    })
}

fn guess_class(font: &FontRef, family: &str) -> FontClass {
    if let Ok(os2) = font.os2() {
        let panose = os2.panose_10();
        // Kind 2 is Latin text; serif styles 11 to 15 are the sans ones.
        if panose.first() == Some(&2) {
            match panose.get(1) {
                Some(11..=15) => return FontClass::Sans,
                Some(2..=10) => return FontClass::Serif,
                _ => {}
            }
        }
    }
    let family = family.to_lowercase();
    if ["gothic", "sans", "ゴシック"].iter().any(|w| family.contains(w)) {
        FontClass::Sans
    } else {
        FontClass::Serif
    }
}
