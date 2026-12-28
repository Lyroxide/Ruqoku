use std::path::PathBuf;

use read_fonts::{FileRef, FontRef, TableProvider};

use super::*;

fn registry() -> FontRegistry {
    FontRegistry::bundled().expect("run scripts/fetch-fonts.sh first")
}

fn bundled(id: &str) -> FamilyId {
    FamilyId::Bundled(id.into())
}

fn system_id(name: &str) -> FamilyId {
    FamilyId::from(format!("system:{name}"))
}

fn bundled_file(id: &str, file: &str) -> Vec<u8> {
    std::fs::read(assets_dir().unwrap().join("fonts").join(id).join(file)).unwrap()
}

struct TempDir(tempfile::TempDir);

impl TempDir {
    fn new() -> Self {
        TempDir(tempfile::TempDir::new().unwrap())
    }

    fn path(&self) -> &std::path::Path {
        self.0.path()
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let p = self.path().join(name);
        ruqoku_core::fsx::write_atomic(&p, bytes).unwrap();
        p
    }
}

fn collection(fonts: &[&[u8]]) -> Vec<u8> {
    let be16 = |d: &[u8], at: usize| u16::from_be_bytes([d[at], d[at + 1]]) as usize;
    let be32 = |d: &[u8], at: usize| u32::from_be_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]]) as usize;
    let mut out = b"ttcf".to_vec();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&(fonts.len() as u32).to_be_bytes());
    let offsets = out.len();
    out.resize(offsets + 4 * fonts.len(), 0);
    for (k, font) in fonts.iter().enumerate() {
        let dir = out.len();
        out[offsets + 4 * k..offsets + 4 * k + 4].copy_from_slice(&(dir as u32).to_be_bytes());
        let tables = be16(font, 4);
        out.extend_from_slice(&font[..12 + 16 * tables]);
        for t in 0..tables {
            let record = 12 + 16 * t;
            let (at, len) = (be32(font, record + 8), be32(font, record + 12));
            out.resize(out.len().next_multiple_of(4), 0);
            let moved = out.len() as u32;
            out[dir + record + 8..dir + record + 12].copy_from_slice(&moved.to_be_bytes());
            out.extend_from_slice(&font[at..at + len]);
        }
    }
    out
}

fn imported(name: &str, path: &std::path::Path, faces: &[FaceInfo], class: FontClass) -> Family {
    Family {
        id: FamilyId::Imported(name.into()),
        name: name.into(),
        class,
        faces: faces
            .iter()
            .map(|f| FaceSource {
                path: path.into(),
                index: f.index,
                weight: f.weight,
                style: f.style.clone(),
                named_instance: None,
            })
            .collect(),
    }
}

fn family_name_in(data: &[u8]) -> String {
    face::name_string(&FontRef::new(data).unwrap(), &[1]).unwrap()
}

fn strip_tables(bytes: &[u8], drop_tags: &[&[u8; 4]]) -> Vec<u8> {
    use write_fonts::FontBuilder;
    use write_fonts::types::Tag;
    let fref = FontRef::new(bytes).unwrap();
    let mut b = FontBuilder::new();
    for record in fref.table_directory().table_records() {
        let tag = record.tag();
        if drop_tags.iter().any(|t| Tag::new(t) == tag) {
            continue;
        }
        if let Some(data) = fref.table_data(tag) {
            b.add_raw(tag, data.as_bytes());
        }
    }
    b.build()
}

/// Builds a copy of a bundled TTF whose `cmap` only maps ASCII `'A'` (for validation and Japanese-coverage tests).
fn latin_only_font(bytes: &[u8], family_name: &str) -> Vec<u8> {
    use write_fonts::FontBuilder;
    use write_fonts::tables::cmap::Cmap;
    use write_fonts::types::GlyphId;
    let fref = FontRef::new(bytes).unwrap();
    let gid_a = fref.cmap().unwrap().map_codepoint('A' as u32).unwrap_or(GlyphId::new(1));
    let cmap = Cmap::from_mappings([( 'A', gid_a )]).unwrap();
    let mut b = FontBuilder::new();
    b.add_table(&face::private_name_table(family_name)).unwrap();
    b.add_table(&cmap).unwrap();
    b.copy_missing_tables(fref);
    b.build()
}

fn symbol_font(bytes: &[u8]) -> Vec<u8> {
    use write_fonts::FontBuilder;
    use write_fonts::tables::cmap::{Cmap, CmapSubtable, EncodingRecord, PlatformId};
    let fref = FontRef::new(bytes).unwrap();
    let a = fref.cmap().unwrap().map_codepoint('A' as u32).unwrap().to_u32() as i32;
    let map = CmapSubtable::format_4(
        0,
        vec![0xF05A, 0xFFFF],
        vec![0xF041, 0xFFFF],
        vec![(a - 0xF041) as i16, 1],
        vec![0, 0],
        Vec::new(),
    );
    let mut b = FontBuilder::new();
    b.add_table(&Cmap::new(vec![EncodingRecord::new(PlatformId::Windows, 0, map)])).unwrap();
    b.copy_missing_tables(fref);
    b.build()
}

/// Builds a synthetic TrueType variable font (`fvar` + `HVAR`) from a bundled static TTF,
/// with the axis, instances and advance deltas of [`wght_variation_tables`].
fn synthetic_variable_ttf(base_bytes: &[u8], family_name: &str) -> Vec<u8> {
    use write_fonts::FontBuilder;

    let fref = FontRef::new(base_bytes).unwrap();
    let (name, fvar, hvar) = wght_variation_tables(family_name);
    let mut b = FontBuilder::new();
    b.add_table(&name).unwrap();
    b.add_table(&fvar).unwrap();
    b.add_table(&hvar).unwrap();
    b.copy_missing_tables(fref);
    b.build()
}

/// The `name`, `fvar` and `HVAR` tables of a variable font with a `wght` axis
/// (100..900, default 400), named instances `Regular` (400) and `Bold` (700),
/// and +100 advance width for every glyph at `wght=900` (+60 at `wght=700`).
fn wght_variation_tables(
    family_name: &str,
) -> (write_fonts::tables::name::Name, write_fonts::tables::fvar::Fvar, write_fonts::tables::hvar::Hvar) {
    use write_fonts::tables::fvar::{Fvar, InstanceRecord, VariationAxisRecord};
    use write_fonts::tables::hvar::Hvar;
    use write_fonts::tables::name::{Name, NameRecord};
    use write_fonts::tables::variations::{
        DeltaSetIndexMap, EntryFormat, ItemVariationData, ItemVariationStore, RegionAxisCoordinates, VariationRegion,
        VariationRegionList,
    };
    use write_fonts::types::{F2Dot14, Fixed, NameId, Tag};

    let mut records = Vec::new();
    for (id, s) in [
        (1u16, family_name),
        (2, "Regular"),
        (4, family_name),
        (16, family_name),
        (17, "Regular"),
        (256, "Weight"),
        (257, "Regular"),
        (258, "Bold"),
    ] {
        records.push(NameRecord::new(3, 1, 0x409, NameId::new(id), String::from(s).into()));
    }
    records.sort_by_key(|r| (r.platform_id, r.encoding_id, r.language_id, r.name_id));

    let mut fvar = Fvar::default();
    fvar.axis_instance_arrays.axes.push(VariationAxisRecord {
        axis_tag: Tag::new(b"wght"),
        min_value: Fixed::from_i32(100),
        default_value: Fixed::from_i32(400),
        max_value: Fixed::from_i32(900),
        flags: 0,
        axis_name_id: NameId::new(256),
    });
    fvar.axis_instance_arrays.instances.push(InstanceRecord {
        subfamily_name_id: NameId::new(257),
        flags: 0,
        coordinates: vec![Fixed::from_i32(400)],
        post_script_name_id: None,
    });
    fvar.axis_instance_arrays.instances.push(InstanceRecord {
        subfamily_name_id: NameId::new(258),
        flags: 0,
        coordinates: vec![Fixed::from_i32(700)],
        post_script_name_id: None,
    });

    let region = VariationRegion::new(vec![RegionAxisCoordinates::new(
        F2Dot14::from_f32(0.0),
        F2Dot14::from_f32(1.0),
        F2Dot14::from_f32(1.0),
    )]);
    let region_list = VariationRegionList::new(1, vec![region]);
    let data = ItemVariationData::new(1, 0, vec![0], vec![100u8]);
    let store = ItemVariationStore::new(region_list, vec![Some(data)]);
    let map = DeltaSetIndexMap::format_0(EntryFormat::empty(), 1, vec![0]);
    let hvar = Hvar::new(store, Some(map), None, None);
    (Name::new(records), fvar, hvar)
}

/// A charstring from operators and integer operands written as text, such as
/// `"100 0 rmoveto 300 200 1 blend 0 rlineto"`.
fn charstring(source: &str) -> Vec<u8> {
    source
        .split_whitespace()
        .flat_map(|token| match token {
            "rlineto" => vec![5],
            "rrcurveto" => vec![8],
            "blend" => vec![16],
            "rmoveto" => vec![21],
            n => [&[28u8][..], &n.parse::<i16>().unwrap().to_be_bytes()].concat(),
        })
        .collect()
}

/// A `CFF2` table holding `glyphs`, whose `blend` operators use one region of
/// the one axis that peaks at its maximum.
fn cff2_table(glyphs: &[Vec<u8>]) -> Vec<u8> {
    fn index(items: &[Vec<u8>]) -> Vec<u8> {
        let mut out = (items.len() as u32).to_be_bytes().to_vec();
        if items.is_empty() {
            return out;
        }
        out.push(4);
        let mut offset = 1u32;
        out.extend(offset.to_be_bytes());
        for item in items {
            offset += item.len() as u32;
            out.extend(offset.to_be_bytes());
        }
        out.extend(items.concat());
        out
    }
    let int32 = |v: usize| [&[29u8][..], &(v as i32).to_be_bytes()].concat();
    let be16 = |v: u16| v.to_be_bytes().to_vec();
    let be32 = |v: u32| v.to_be_bytes().to_vec();
    let store = [
        be16(1),
        be32(12), // region list
        be16(1),
        be32(22), // item variation data
        be16(1),
        be16(1), // one axis, one region
        be16(0),
        be16(0x4000),
        be16(0x4000), // from 0, peaking at 1, to 1
        be16(0),
        be16(0),
        be16(1),
        be16(0), // no items, no word deltas, region 0
    ]
    .concat();

    const HEADER: usize = 5;
    const TOP_DICT: usize = 19;
    let global_subrs = index(&[]);
    let charstrings = index(glyphs);
    let charstrings_at = HEADER + TOP_DICT + global_subrs.len();
    let store_at = charstrings_at + charstrings.len();
    let fd_array_at = store_at + 2 + store.len();
    let fd_array_len = 4 + 1 + 2 * 4 + 11;
    let font_dict = [int32(0), int32(fd_array_at + fd_array_len), vec![18]].concat();
    let top_dict =
        [int32(charstrings_at), vec![17], int32(store_at), vec![24], int32(fd_array_at), vec![12, 36]].concat();
    assert_eq!(top_dict.len(), TOP_DICT);
    [
        vec![2, 0, HEADER as u8],
        be16(TOP_DICT as u16),
        top_dict,
        global_subrs,
        charstrings,
        be16(store.len() as u16),
        store,
        index(&[font_dict]),
    ]
    .concat()
}

/// Builds a synthetic CFF2 variable font with the axis, instances and
/// advance deltas of [`wght_variation_tables`]. `A` is a box 300 units wider
/// at `wght=900`; `漢` also has a curve that moves with the weight.
fn synthetic_variable_cff2(family_name: &str) -> Vec<u8> {
    use write_fonts::FontBuilder;
    use write_fonts::from_obj::ToOwnedTable;
    use write_fonts::tables::cmap::Cmap;
    use write_fonts::tables::hhea::Hhea;
    use write_fonts::tables::hmtx::{Hmtx, LongMetric};
    use write_fonts::tables::maxp::Maxp;
    use write_fonts::types::{GlyphId, Tag};

    let glyphs = [
        charstring(""),
        charstring("100 100 rmoveto 400 300 1 blend 0 rlineto 0 500 rlineto -400 -300 1 blend 0 rlineto"),
        charstring(
            "100 0 rmoveto 300 200 1 blend 0 rlineto 100 50 1 blend 0 100 100 0 100 rrcurveto \
             -500 -250 1 blend 0 rlineto",
        ),
    ];
    let noto = bundled_file("noto-sans-jp", "NotoSansJP-Regular.otf");
    let base = FontRef::new(&noto).unwrap();
    let mut hhea: Hhea = base.hhea().unwrap().to_owned_table();
    hhea.number_of_h_metrics = glyphs.len() as u16;
    let metrics = vec![LongMetric::new(500, 0), LongMetric::new(600, 100), LongMetric::new(700, 100)];
    let (name, fvar, hvar) = wght_variation_tables(family_name);

    let mut b = FontBuilder::new();
    b.add_table(&name).unwrap();
    b.add_table(&fvar).unwrap();
    b.add_table(&hvar).unwrap();
    b.add_table(&Cmap::from_mappings([('A', GlyphId::new(1)), ('漢', GlyphId::new(2))]).unwrap()).unwrap();
    b.add_table(&hhea).unwrap();
    b.add_table(&Hmtx::new(metrics, Vec::new())).unwrap();
    b.add_table(&Maxp::new(glyphs.len() as u16)).unwrap();
    b.add_raw(Tag::new(b"CFF2"), cff2_table(&glyphs));
    for tag in [b"head", b"OS/2"] {
        b.add_raw(Tag::new(tag), base.table_data(Tag::new(tag)).unwrap().as_bytes().to_vec());
    }
    b.build()
}

fn model_font(bytes: Vec<u8>) -> read_fonts::model::Font {
    let shared: std::sync::Arc<dyn AsRef<[u8]> + Send + Sync> = std::sync::Arc::new(bytes);
    read_fonts::model::Font::new(shared, 0).unwrap()
}

/// A glyph's outline in font units.
fn outline(font: &read_fonts::model::Font, glyph: read_fonts::types::GlyphId) -> kurbo::BezPath {
    use read_fonts::model::glyph::outline::{DrawMemory, DrawOptions, PathElement};
    let mut elements: Vec<PathElement> = Vec::new();
    font.outline_glyphs().get(glyph).unwrap().draw(&DrawOptions::new(), DrawMemory::Scratch, &mut elements).unwrap();
    let p = |x: f32, y: f32| (f64::from(x), f64::from(y));
    let mut path = kurbo::BezPath::new();
    for e in elements {
        match e {
            PathElement::MoveTo { x, y } => path.move_to(p(x, y)),
            PathElement::LineTo { x, y } => path.line_to(p(x, y)),
            PathElement::QuadTo { cx0, cy0, x, y } => path.quad_to(p(cx0, cy0), p(x, y)),
            PathElement::CurveTo { cx0, cy0, cx1, cy1, x, y } => path.curve_to(p(cx0, cy0), p(cx1, cy1), p(x, y)),
            PathElement::Close => path.close_path(),
        }
    }
    path
}

/// How far, in font units, a point of either outline can be from the other.
fn outline_distance(a: &kurbo::BezPath, b: &kurbo::BezPath) -> f64 {
    use kurbo::{ParamCurve, ParamCurveNearest};
    let one_way = |from: &kurbo::BezPath, to: &kurbo::BezPath| {
        from.segments()
            .flat_map(|s| (0..=32).map(move |i| s.eval(f64::from(i) / 32.0)))
            .map(|pt| to.segments().map(|s| s.nearest(pt, 1e-6).distance_sq).fold(f64::INFINITY, f64::min).sqrt())
            .fold(0.0, f64::max)
    };
    one_way(a, b).max(one_way(b, a))
}

#[test]
fn rename_gives_private_name_and_keeps_glyphs() {
    let r = registry();
    let id = r.load(&bundled("noto-serif-jp"), 400).unwrap();
    let f = r.face(id);
    assert!(f.private_name.starts_with("Rq") && f.private_name.ends_with("i0"), "{}", f.private_name);
    assert_eq!(family_name_in(&f.data), f.private_name);
    assert!(f.glyph_for('漢').is_some());
    assert!(f.char_advance('あ', 20.0).is_some_and(|a| (a - 20.0).abs() < 0.01));
}

#[test]
fn a_latin_face_leaves_japanese_to_the_next_one() {
    let dir = assets_dir().unwrap().join("fonts/noto-sans-jp");
    let latin = latin_face(&dir.join("NotoSansJP-Regular.otf")).unwrap();
    assert_eq!(family_name_in(&latin), LATIN_FAMILY);
    let font = FontRef::new(&latin).unwrap();
    let map = font.cmap().unwrap();
    for c in ['A', '7', ' ', 'é', '’', '…'] {
        assert!(map.map_codepoint(c).is_some(), "{c:?}");
    }
    for c in ['あ', '漢', '。', '「', '→', '\u{3000}'] {
        assert!(map.map_codepoint(c).is_none(), "{c:?}");
    }
}

#[test]
fn a_face_there_for_its_ascii_leaves_the_rest_to_the_next_one() {
    let r = registry();
    let family = bundled("noto-sans-jp");
    let (whole, id) = (r.load(&family, 400).unwrap(), r.load_ascii(&family, 400).unwrap());
    assert_eq!((r.load_ascii(&family, 400), whole == id), (Ok(id), false));
    let face = r.face(id);
    assert!(face.covers("1,783 A"));
    for c in ["字", "あ", "…", "é", "\u{3000}"] {
        assert!(r.face(whole).covers(c) && !face.covers(c), "{c}");
    }
    assert!(face.char_advance(',', 14.0) < face.char_advance('7', 14.0), "its own widths");
    assert!(r.take_unregistered().iter().any(|f| f.id == id), "the framework is told of it");
}

#[test]
fn bundled_fonts_pass_vertical_checks() {
    let r = registry();
    let fonts_root = assets_dir().unwrap().join("fonts");
    for fam in BUNDLED {
        for &(w, file) in fam.files {
            let path = fonts_root.join(fam.id).join(file);
            let v = validate_file_face(&path, 0).unwrap_or_else(|e| panic!("{}: {e}", fam.id));
            assert!(v.is_empty(), "{} had issues: {:?}", fam.id, v);
            let id = r.load(&bundled(fam.id), w).unwrap_or_else(|e| panic!("{}: {e}", fam.id));
            let f = r.face(id);
            assert_eq!(f.weight, w, "{}", fam.id);
            assert!(f.has_vmtx, "{} lacks vmtx", fam.id);
        }
    }
}

#[test]
fn validation_reports_refusals_warnings_and_notes() {
    assert_eq!(validate_face(b"not a font", 0), Err(FontError::NotAFont));

    let base = bundled_file("biz-udgothic", "BIZUDGothic-Regular.ttf");
    let no_outlines = strip_tables(&base, &[b"glyf", b"loca"]);
    assert_eq!(validate_face(&no_outlines, 0), Err(FontError::NoOutlines));

    let no_vert_vmtx = strip_tables(&base, &[b"GSUB", b"vmtx"]);
    let v = validate_face(&no_vert_vmtx, 0).unwrap();
    assert_eq!(v, [FontIssue::NoVerticalAlternates, FontIssue::NoVerticalMetrics]);
    assert_eq!(FontIssue::NoVerticalAlternates.severity(), IssueSeverity::Warning);
    assert_eq!(FontIssue::NoVerticalMetrics.severity(), IssueSeverity::Note);

    let latin = latin_only_font(&base, "Latin Only");
    let v = validate_face(&latin, 0).unwrap();
    assert!(v.contains(&FontIssue::MissingJapanese));

    let var = synthetic_variable_ttf(&base, "Var Gothic");
    let v = validate_face(&var, 0).unwrap();
    assert_eq!(v, [FontIssue::VariableFont]);
    assert_eq!(FontIssue::VariableFont.severity(), IssueSeverity::Note);
}

#[test]
fn coverage_agrees_with_the_charmap() {
    let base = bundled_file("biz-udgothic", "BIZUDGothic-Regular.ttf");
    let latin = latin_only_font(&base, "Latin Only");
    for (bytes, covered) in [(symbol_font(&base), "AZ\u{F041}"), (latin, "A"), (base, "Aあ漢ｱ")] {
        let key = face::ContentKey::of(&bytes, 0, None);
        let face = Face::parse(&bytes, None, key, bundled("test")).unwrap()(FaceId(0));
        for c in '\0'..=char::MAX {
            assert_eq!(face.covers_char(c), face.glyph_for(c).is_some(), "U+{:04X}", c as u32);
        }
        assert!(covered.chars().all(|c| face.covers_char(c)) && !face.covers_char('\u{E123}'));
    }
}

#[test]
fn variable_font_pins_named_instance_and_bakes_static_font() {
    let dir = TempDir::new();
    let base = bundled_file("biz-udgothic", "BIZUDGothic-Regular.ttf");
    let var_bytes = synthetic_variable_ttf(&base, "Var Gothic");
    let path = dir.file("VarGothic.ttf", &var_bytes);

    let instances = face::named_instances_of(&FontRef::new(&var_bytes).unwrap());
    assert_eq!(
        instances,
        [
            NamedInstanceInfo { index: 0, style: "Regular".into(), weight: 400 },
            NamedInstanceInfo { index: 1, style: "Bold".into(), weight: 700 },
        ]
    );

    let r = registry();
    let fam_id = FamilyId::Imported("Var Gothic".into());
    import_font_file(&path, dir.path(), None, &r).unwrap();

    let reg_id = r.load_style(&fam_id, Some("Regular"), 400).unwrap();
    let bold_id = r.load_style(&fam_id, Some("Bold"), 700).unwrap();
    assert_ne!(reg_id, bold_id);

    let manual = system_id("Manual");
    for by_name in [true, false] {
        let mut faces = [400, 700].map(|w| FaceSource::static_face(path.clone(), 0, w));
        if !by_name {
            for face in &mut faces {
                face.style.clear();
            }
        }
        r.add_family(Family { id: manual.clone(), name: "Manual".into(), class: FontClass::Sans, faces: faces.into() })
            .unwrap();
        assert_eq!(r.load(&manual, 400), Ok(reg_id));
        assert_eq!(r.load(&manual, 700), Ok(bold_id));
    }

    let styled = FamilyId::system("Manual", Some("Bold"));
    let faces = [400, 700].map(|w| FaceSource::static_face(path.clone(), 0, w));
    r.add_family(Family { id: styled.clone(), name: "Manual".into(), class: FontClass::Sans, faces: faces.into() })
        .unwrap();
    assert_eq!(r.load(&styled, 400), Ok(bold_id));
    assert_eq!(r.chain(&styled, 400)[0], bold_id);

    let reg = r.face(reg_id);
    let bold = r.face(bold_id);
    assert_eq!((reg.weight, bold.weight), (400, 700));
    assert_ne!(reg.private_name, bold.private_name);
    assert!(bold.private_name.ends_with("i0v1"), "{}", bold.private_name);

    // The non-default Bold instance is baked into a static TrueType font (no fvar/HVAR)
    // whose hmtx advances include the +60 HVAR delta at wght=700.
    let baked_ref = FontRef::new(&bold.data).unwrap();
    assert!(baked_ref.table_data(read_fonts::types::Tag::new(b"fvar")).is_none());
    assert!(baked_ref.table_data(read_fonts::types::Tag::new(b"HVAR")).is_none());
    assert_eq!(baked_ref.os2().unwrap().us_weight_class(), 700);
    assert_eq!(family_name_in(&bold.data), bold.private_name);

    let gid = reg.glyph_for('漢').unwrap();
    let reg_adv = reg.h_advance(gid);
    let bold_adv = bold.h_advance(gid);
    assert!((bold_adv - reg_adv - 60.0).abs() <= 1.0, "reg={reg_adv}, bold={bold_adv}");

    let shaped_reg = crate::shaping::shape(&reg, crate::shaping::Dir::Ltr, "漢");
    let shaped_bold = crate::shaping::shape(&bold, crate::shaping::Dir::Ltr, "漢");
    assert!((shaped_bold[0].x_advance - shaped_reg[0].x_advance - 60.0).abs() <= 1.0);
    assert!(bold.font.outline_glyphs().get(read_fonts::types::GlyphId::new(gid)).is_some());
}

#[test]
fn a_cff2_variable_font_style_is_drawn_and_spaced_as_its_named_instance() {
    let dir = TempDir::new();
    let bytes = synthetic_variable_cff2("Var Mincho");
    let path = dir.file("VarMincho.otf", &bytes);
    let id = FamilyId::Imported("Var Mincho".into());
    let r = registry();
    import_font_file(&path, dir.path(), None, &r).unwrap();
    let bold = r.face(r.load_style(&id, Some("Bold"), 700).unwrap());
    assert_eq!(bold.weight, 700);

    let regular = r.face(r.load_style(&id, Some("Regular"), 400).unwrap());
    let unpinned = Face::parse(&bytes, None, face::ContentKey::of(&bytes, 0, None), id.clone()).unwrap()(FaceId(99));
    for face in [&*regular, &unpinned] {
        let font = FontRef::new(&face.data).unwrap();
        assert!(font.glyf().is_ok() && font.cff2().is_err(), "the PDF subsetter can read the default style");
    }

    let original = model_font(bytes);
    let instance = original.instance_builder().named_instance(1).build();
    // The bytes the framework is given, as a renderer that sets no variations reads them.
    let handed = model_font(bold.data.to_vec());
    for c in ['A', '漢'] {
        let glyph = bold.font.charmap().map_unicode(c).unwrap();
        let wanted = outline(&instance, glyph);
        assert!(outline_distance(&outline(&original, glyph), &wanted) > 100.0, "{c}: Bold differs from the default");
        let handed_off = outline_distance(&outline(&handed, glyph), &wanted);
        assert!(handed_off <= 1.5, "{c}: the framework's outline is {handed_off} units off");
        let engine_off = outline_distance(&outline(&bold.font, glyph), &wanted);
        assert!(engine_off <= 1.5, "{c}: the engine's outline is {engine_off} units off");

        let advance = instance.glyph_metrics().h_advance(glyph);
        assert!((handed.glyph_metrics().h_advance(glyph) - advance).abs() <= 0.5, "{c}: framework advance");
        assert!((bold.h_advance(glyph.to_u32()) - advance).abs() <= 0.5, "{c}: engine advance");
    }
    assert!(handed.axes().is_empty(), "a renderer that applies a weight has nothing to vary");
}

#[test]
fn system_font_refresh_only_reads_new_changed_or_previously_inaccessible_files() {
    let dir = TempDir::new();
    let dirs = [dir.path().to_path_buf()];
    let bytes = bundled_file("biz-udgothic", "BIZUDGothic-Regular.ttf");
    let a = dir.file("a.ttf", &bytes);
    let b = dir.file("b.ttf", &bytes);
    let mut scanner = SystemFontScanner::default();
    let first = scanner.scan_dirs(&dirs, MappedFile::open).unwrap();
    assert_eq!(first.entries.len(), 1);
    assert_eq!(first.entries[0].path, a);
    let no_reads = |path: &Path| -> std::io::Result<MappedFile> { panic!("reread {}", path.display()) };
    assert!(scanner.scan_dirs(&dirs, no_reads).is_none(), "keep the registered faces");
    std::fs::remove_file(a).unwrap();
    let second = scanner.scan_dirs(&dirs, no_reads).unwrap();
    assert_eq!(second.entries.len(), 1);
    assert_eq!(second.entries[0].path, b);

    dir.file("b.ttf", b"truncated");
    let c = dir.file("c.ttf", &bytes);
    let changed = scanner
        .scan_dirs(&dirs, |path| {
            if path == c { Err(std::io::ErrorKind::PermissionDenied.into()) } else { MappedFile::open(path) }
        })
        .unwrap();
    assert!(changed.entries.iter().all(|e| !e.is_readable()));
    let recovered = scanner
        .scan_dirs(&dirs, |path| {
            assert_eq!(path, c);
            MappedFile::open(path)
        })
        .unwrap();
    assert_eq!(recovered.entries.len(), 2);
    assert!(recovered.entries.iter().any(|e| e.path == c && e.is_readable()));
    assert!(recovered.entries.iter().any(|e| e.path == b && e.readable == Err(FontError::NotAFont)));
    assert!(scanner.scan_dirs(&dirs, no_reads).is_none());
}

#[test]
fn system_catalogue_filters_japanese_expands_variable_and_reports_unreadable() {
    let dir = TempDir::new();
    let base = bundled_file("biz-udgothic", "BIZUDGothic-Regular.ttf");
    dir.file("BIZUDGothic-Regular.ttf", &base);
    dir.file("VarGothic.ttf", &synthetic_variable_ttf(&base, "Var Gothic"));
    dir.file("LatinOnly.ttf", &latin_only_font(&base, "Latin Only"));
    dir.file("NoOutlines.ttf", &strip_tables(&base, &[b"glyf", b"loca"]));
    dir.file("Broken.ttf", b"not a font");

    let cat = SystemFontScanner::default().scan_dirs(&[dir.path().to_path_buf()], MappedFile::open).unwrap();
    let jp_only = cat.families(false);
    let jp_names: Vec<&str> = jp_only.iter().map(|f| f.family.as_str()).collect();
    assert!(jp_names.contains(&"BIZ UDGothic"), "{jp_names:?}");
    assert!(jp_names.contains(&"Var Gothic"), "{jp_names:?}");
    assert!(!jp_names.contains(&"Latin Only"), "{jp_names:?}");
    assert!(!jp_names.contains(&"Broken"), "{jp_names:?}");

    let all = cat.families(true);
    let all_names: Vec<&str> = all.iter().map(|f| f.family.as_str()).collect();
    assert!(all_names.contains(&"Latin Only"), "{all_names:?}");
    assert!(all_names.contains(&"Broken"), "{all_names:?}");
    let broken = all.iter().find(|f| f.family == "Broken").unwrap();
    assert_eq!(broken.styles[0].readable, Err(FontError::NotAFont));

    let var_fam = jp_only.iter().find(|f| f.family == "Var Gothic").unwrap();
    let var_styles: Vec<(&str, Option<u32>)> =
        var_fam.styles.iter().map(|s| (s.style.as_str(), s.named_instance)).collect();
    assert_eq!(var_styles, [("Regular", Some(0)), ("Bold", Some(1))]);

    let sys_id = FamilyId::system("Var Gothic", Some("Bold"));
    let sys_bold = cat.family_for_id(&sys_id).unwrap();
    assert_eq!(sys_bold.faces.len(), 1);
    assert_eq!(sys_bold.faces[0].weight, 700);
    assert_eq!(sys_bold.faces[0].named_instance, Some(1));
    let r = registry();
    r.add_family(sys_bold).unwrap();
    let loaded = r.face(r.load(&sys_id, 400).unwrap());
    assert_eq!(loaded.weight, 700);
}

#[test]
fn a_family_without_a_requested_style_prefers_the_upright_regular_face() {
    let source = |style: &str| FaceSource {
        style: style.into(),
        ..FaceSource::static_face(PathBuf::from("family.ttf"), 0, 400)
    };
    let family = Family {
        id: system_id("Sample"),
        name: "Sample".into(),
        class: FontClass::Sans,
        faces: vec![source("Italic"), source("Book"), source("Regular")],
    };
    assert_eq!(family.select(None, 400).unwrap().style, "Regular");
    assert_eq!(family.select(Some("Italic"), 400).unwrap().style, "Italic");
}

#[test]
fn damaged_import_selections_are_not_ignored_or_overwritten() {
    let src = TempDir::new();
    let dir = TempDir::new();
    let font = src.file("Example.ttf", &bundled_file("klee-one", "KleeOne-Regular.ttf"));
    let r = registry();
    import_font_file(&font, dir.path(), None, &r).unwrap();
    for damaged in ["[files", "[files]\n\"../other.ttf\" = []"] {
        let manifest = dir.file("imported.toml", damaged.as_bytes());
        let restarted = registry();
        assert_eq!(scan_imported_fonts(dir.path(), &restarted), [manifest.clone()]);
        assert!(restarted.family(&FamilyId::Imported("Klee One".into())).is_none());
        assert_eq!(import_font_file(&font, dir.path(), None, &r), Err(FontError::ImportManifest));
        assert_eq!(std::fs::read_to_string(manifest).unwrap(), damaged);
    }
}

#[test]
fn updated_import_wins_now_and_on_restart_without_losing_other_styles() {
    let src = TempDir::new();
    let dir = TempDir::new();
    let base = bundled_file("biz-udgothic", "BIZUDGothic-Regular.ttf");
    let variable = src.file("A.ttf", &synthetic_variable_ttf(&base, "Sample"));
    let update = src.file("Z.ttf", &latin_only_font(&base, "Sample"));
    let id = FamilyId::Imported("Sample".into());
    let r = registry();
    import_font_file(&variable, dir.path(), None, &r).unwrap();
    let old = r.load(&id, 400).unwrap();
    import_font_file(&update, dir.path(), None, &r).unwrap();
    let restarted = registry();
    assert!(scan_imported_fonts(dir.path(), &restarted).is_empty());
    for fonts in [&r, &restarted] {
        assert_eq!(imported_weights(fonts, &id), [400, 700]);
        assert!(!fonts.face(fonts.load(&id, 400).unwrap()).covers("あ"));
        assert!(fonts.face(fonts.load(&id, 700).unwrap()).covers("あ"));
    }
    assert!(r.face(old).covers("あ"));
}

#[test]
fn imported_fonts_import_scan_and_remove() {
    let src_dir = TempDir::new();
    let fonts_dir = TempDir::new();
    let regular = bundled_file("noto-sans-jp", "NotoSansJP-Regular.otf");
    let bold = bundled_file("noto-sans-jp", "NotoSansJP-Bold.otf");
    let ttc = src_dir.file("NotoPair.ttc", &collection(&[&regular, &bold]));

    let r = registry();
    let summaries = import_font_file(&ttc, fonts_dir.path(), Some(&[1]), &r).unwrap();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].family, "Noto Sans JP");
    assert!(summaries[0].validation.is_empty());
    let imported_id = FamilyId::Imported(summaries[0].family.clone());
    assert_eq!(r.face(r.load(&imported_id, 400).unwrap()).weight, 700, "only bold face was imported");

    fonts_dir.file("corrupt.ttf", b"garbage");
    let r2 = registry();
    let problems = scan_imported_fonts(fonts_dir.path(), &r2);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].ends_with("corrupt.ttf"), "{problems:?}");
    assert_eq!(r2.face(r2.load(&imported_id, 400).unwrap()).weight, 700, "manifest preserved collection selection");

    remove_imported_family(&imported_id, fonts_dir.path(), &r2).unwrap();
    assert!(r2.family(&imported_id).is_none());
    assert!(!fonts_dir.path().join("NotoPair.ttc").exists());
}

fn imported_weights(r: &FontRegistry, id: &FamilyId) -> Vec<u16> {
    let mut weights: Vec<u16> = r.family(id).map(|f| f.faces.iter().map(|s| s.weight).collect()).unwrap_or_default();
    weights.sort_unstable();
    weights
}

#[test]
fn importing_one_face_again_keeps_the_whole_collection_after_restart() {
    let src_dir = TempDir::new();
    let fonts_dir = TempDir::new();
    let regular = bundled_file("noto-sans-jp", "NotoSansJP-Regular.otf");
    let bold = bundled_file("noto-sans-jp", "NotoSansJP-Bold.otf");
    let ttc = src_dir.file("NotoPair.ttc", &collection(&[&regular, &bold]));
    let id = FamilyId::Imported("Noto Sans JP".into());

    let r = registry();
    import_font_file(&ttc, fonts_dir.path(), None, &r).unwrap();
    import_font_file(&ttc, fonts_dir.path(), Some(&[1]), &r).unwrap();
    assert_eq!(imported_weights(&r, &id), [400, 700]);

    let restarted = registry();
    assert_eq!(scan_imported_fonts(fonts_dir.path(), &restarted), Vec::<PathBuf>::new());
    assert_eq!(imported_weights(&restarted, &id), [400, 700]);
}

#[cfg(unix)]
#[test]
fn a_removal_the_fonts_folder_refuses_keeps_the_family_until_retried() {
    use std::os::unix::fs::PermissionsExt;
    let src_dir = TempDir::new();
    let fonts_dir = TempDir::new();
    let regular = bundled_file("noto-sans-jp", "NotoSansJP-Regular.otf");
    let bold = bundled_file("noto-sans-jp", "NotoSansJP-Bold.otf");
    let ttc = src_dir.file("NotoPair.ttc", &collection(&[&regular, &bold]));
    let id = FamilyId::Imported("Noto Sans JP".into());
    let r = registry();
    import_font_file(&ttc, fonts_dir.path(), Some(&[1]), &r).unwrap();
    let set_mode = |mode| std::fs::set_permissions(fonts_dir.path(), std::fs::Permissions::from_mode(mode)).unwrap();

    set_mode(0o555);
    let refused = remove_imported_family(&id, fonts_dir.path(), &r);
    set_mode(0o755);
    assert!(matches!(refused, Err(FontError::Unwritable(_))), "{refused:?}");
    assert_eq!(imported_weights(&r, &id), [700]);
    let restarted = registry();
    scan_imported_fonts(fonts_dir.path(), &restarted);
    assert_eq!(imported_weights(&restarted, &id), [700]);

    remove_imported_family(&id, fonts_dir.path(), &r).unwrap();
    assert!(r.family(&id).is_none());
    let restarted = registry();
    assert_eq!(scan_imported_fonts(fonts_dir.path(), &restarted), Vec::<PathBuf>::new());
    assert!(restarted.family(&id).is_none());
    assert!(!fonts_dir.path().join("NotoPair.ttc").exists());
}

#[test]
fn removing_a_family_keeps_the_faces_other_families_share_with_it() {
    let src_dir = TempDir::new();
    let fonts_dir = TempDir::new();
    let gothic = bundled_file("biz-udgothic", "BIZUDGothic-Regular.ttf");
    let klee = bundled_file("klee-one", "KleeOne-Regular.ttf");
    let mincho = bundled_file("biz-udmincho", "BIZUDMincho-Regular.ttf");
    let ttc = src_dir.file("Three.ttc", &collection(&[&gothic, &klee, &mincho]));
    let (gothic_id, klee_id) = (FamilyId::Imported("BIZ UDGothic".into()), FamilyId::Imported("Klee One".into()));
    let r = registry();
    import_font_file(&ttc, fonts_dir.path(), Some(&[0, 1]), &r).unwrap();

    remove_imported_family(&gothic_id, fonts_dir.path(), &r).unwrap();
    let restarted = registry();
    assert_eq!(scan_imported_fonts(fonts_dir.path(), &restarted), Vec::<PathBuf>::new());
    let imported = |r: &FontRegistry| {
        r.families().into_iter().filter(|f| matches!(f.id, FamilyId::Imported(_))).map(|f| f.id).collect::<Vec<_>>()
    };
    assert_eq!(imported(&r), [klee_id.clone()]);
    assert_eq!(imported(&restarted), [klee_id]);
    assert!(fonts_dir.path().join("Three.ttc").exists());
}

#[test]
fn a_font_file_a_removal_could_not_delete_stays_hidden_until_the_next_removal() {
    let src_dir = TempDir::new();
    let fonts_dir = TempDir::new();
    let leftover = fonts_dir.file("Leftover.ttf", &bundled_file("klee-one", "KleeOne-Regular.ttf"));
    fonts_dir.file("imported.toml", b"[files]\n\"Leftover.ttf\" = []\n");
    let gothic = src_dir.file("Gothic.ttf", &bundled_file("biz-udgothic", "BIZUDGothic-Regular.ttf"));

    let r = registry();
    assert_eq!(scan_imported_fonts(fonts_dir.path(), &r), Vec::<PathBuf>::new());
    assert!(r.family(&FamilyId::Imported("Klee One".into())).is_none());

    import_font_file(&gothic, fonts_dir.path(), None, &r).unwrap();
    remove_imported_family(&FamilyId::Imported("BIZ UDGothic".into()), fonts_dir.path(), &r).unwrap();
    assert!(!leftover.exists());
    assert!(!fonts_dir.path().join("Gothic.ttf").exists());
}

#[test]
fn noto_has_all_marks() {
    let r = registry();
    for fam in ["noto-serif-jp", "noto-sans-jp"] {
        let f = r.face(r.load(&bundled(fam), 400).unwrap());
        let missing: Vec<char> = ruqoku_core::doc::ExplicitMark::ALL
            .iter()
            .map(|m| m.char())
            .filter(|&c| f.glyph_for(c).is_none())
            .collect();
        assert!(missing.is_empty(), "{fam} lacks marks {missing:?}");
    }
}

#[test]
fn bundled_files_describe_themselves() {
    for fam in BUNDLED {
        for &(w, file) in fam.files {
            let faces = faces_in(&bundled_file(fam.id, file)).unwrap();
            let style = if w == 700 { "Bold" } else { "Regular" };
            let expected =
                FaceInfo { index: 0, family: fam.name.into(), style: style.into(), weight: w, class: fam.class };
            assert_eq!(faces, [expected], "{file}");
        }
    }
}

#[test]
fn chain_order() {
    let r = registry();
    let family = |c: &[FaceId]| c.iter().map(|&id| r.face(id).family.to_string()).collect::<Vec<_>>();
    let c = r.chain(&bundled("biz-udgothic"), 400);
    assert_eq!(family(&c), ["biz-udgothic", "noto-sans-jp", "noto-serif-jp"]);
    let c = r.chain(&bundled("klee-one"), 400);
    assert_eq!(family(&c), ["klee-one", "noto-serif-jp", "noto-sans-jp"]);
    let c = r.chain(&bundled("noto-sans-jp"), 400);
    assert_eq!(family(&c), ["noto-sans-jp", "noto-serif-jp"]);
}

#[test]
fn missing_family_falls_back_to_the_default() {
    let r = registry();
    let gone = system_id("Nowhere Mincho");
    assert_eq!(r.load(&gone, 400), Err(FontError::UnknownFamily));
    let family = |c: &[FaceId]| c.iter().map(|&id| r.face(id).family.to_string()).collect::<Vec<_>>();
    assert_eq!(family(&r.chain(&gone, 400)), ["noto-serif-jp", "noto-sans-jp"]);
}

#[test]
fn collection_faces_are_extracted() {
    let dir = TempDir::new();
    let regular = bundled_file("noto-sans-jp", "NotoSansJP-Regular.otf");
    let bold = bundled_file("noto-sans-jp", "NotoSansJP-Bold.otf");
    let path = dir.file("NotoSansJP.ttc", &collection(&[&regular, &bold]));
    let faces = faces_in_file(&path).unwrap();
    assert_eq!(faces.iter().map(|f| (f.index, f.weight)).collect::<Vec<_>>(), [(0, 400), (1, 700)]);
    assert!(faces.iter().all(|f| f.family == "Noto Sans JP" && f.class == FontClass::Sans));

    let r = registry();
    let fam = imported("Noto Sans JP", &path, &faces, FontClass::Sans);
    r.add_family(fam.clone()).unwrap();
    assert_eq!(r.family(&fam.id), Some(fam.clone()));
    let b = r.face(r.load(&fam.id, 600).unwrap());
    let a = r.face(r.load(&fam.id, 300).unwrap());
    assert_eq!((a.weight, b.weight), (400, 700));
    assert_eq!(a.private_name.strip_suffix("i0"), b.private_name.strip_suffix("i1"));
    for f in [&a, &b] {
        assert!(matches!(FileRef::new(&f.data), Ok(FileRef::Font(_))), "extracted from the collection");
        assert_eq!(family_name_in(&f.data), f.private_name);
        assert!(
            f.has_vmtx
                && !validate_face(&f.data, 0).unwrap().contains(&FontIssue::NoVerticalAlternates)
                && f.glyph_for('漢').is_some()
        );
    }
    let bundled_bold = r.face(r.load(&bundled("noto-sans-jp"), 700).unwrap());
    assert_ne!(bundled_bold.private_name, b.private_name);
    assert_eq!(b.char_advance('W', 100.0), bundled_bold.char_advance('W', 100.0));
    let family = |c: &[FaceId]| c.iter().map(|&id| r.face(id).family.to_string()).collect::<Vec<_>>();
    assert_eq!(
        family(&r.chain(&fam.id, 400)),
        ["imported:Noto Sans JP", "noto-sans-jp", "noto-serif-jp"]
    );
}

#[test]
fn removed_families_leave_chains_and_keep_their_faces() {
    let dir = TempDir::new();
    let path = dir.file("font.ttf", &bundled_file("biz-udgothic", "BIZUDGothic-Regular.ttf"));
    let fam = imported("Mine", &path, &faces_in_file(&path).unwrap(), FontClass::Sans);
    let r = registry();
    r.add_family(fam.clone()).unwrap();
    let id = r.load(&fam.id, 400).unwrap();
    assert_eq!(r.chain(&fam.id, 400)[0], id);
    assert_eq!(r.take_unregistered().iter().filter(|f| f.id == id).count(), 1);

    assert_eq!(r.remove_family(&fam.id), Ok(fam.clone()));
    assert_eq!(r.remove_family(&fam.id), Err(FontError::UnknownFamily));
    assert_eq!(r.load(&fam.id, 400), Err(FontError::UnknownFamily));
    let serif = r.load(&bundled("noto-serif-jp"), 400).unwrap();
    assert_eq!(r.chain(&fam.id, 400)[0], serif);
    assert!(r.families().iter().all(|f| f.id != fam.id));
    assert_eq!(r.face(id).family, fam.id);

    r.add_family(fam.clone()).unwrap();
    assert_eq!(r.load(&fam.id, 400), Ok(id));
    assert!(r.take_unregistered().iter().all(|f| f.id != id));

    dir.file("font.ttf", &bundled_file("zen-maru-gothic", "ZenMaruGothic-Regular.ttf"));
    assert_eq!(r.load(&fam.id, 400), Ok(id), "read once until the family is added again");
    r.add_family(fam.clone()).unwrap();
    let new = r.load(&fam.id, 400).unwrap();
    assert!(new != id && new != serif);
    assert_ne!(r.face(id).private_name, r.face(new).private_name);
    assert!(r.face(id).glyph_for('漢').is_some(), "the old face still works");
}

#[test]
fn same_bytes_by_two_paths_are_one_face() {
    let dir = TempDir::new();
    let bytes = bundled_file("klee-one", "KleeOne-Regular.ttf");
    let (a, b) = (dir.file("a.ttf", &bytes), dir.file("b.ttf", &bytes));
    let r = registry();
    r.add_family(imported("A", &a, &faces_in_file(&a).unwrap(), FontClass::Serif)).unwrap();
    let system = Family { id: system_id("B"), ..imported("B", &b, &faces_in_file(&b).unwrap(), FontClass::Serif) };
    r.add_family(system).unwrap();
    let id = r.load(&FamilyId::Imported("A".into()), 400).unwrap();
    assert_eq!(r.load(&system_id("B"), 400), Ok(id));
    assert_eq!(r.take_unregistered().iter().filter(|f| f.id == id).count(), 1);
    assert_eq!(r.load(&bundled("klee-one"), 400), Ok(id));
}

#[test]
fn bundled_families_are_fixed() {
    let r = registry();
    let fam = Family { id: bundled("mine"), name: "Mine".into(), class: FontClass::Serif, faces: Vec::new() };
    assert_eq!(r.add_family(fam.clone()), Err(FontError::Bundled));
    assert_eq!(r.remove_family(&bundled("noto-serif-jp")), Err(FontError::Bundled));
    let empty = Family { id: FamilyId::Imported("Mine".into()), ..fam };
    assert_eq!(r.add_family(empty), Err(FontError::NoFaces));
    let ids: Vec<String> = r.families().iter().map(|f| f.id.to_string()).collect();
    assert_eq!(ids, BUNDLED.iter().map(|f| f.id).collect::<Vec<_>>());
}

#[test]
fn unusable_files_are_reported() {
    let dir = TempDir::new();
    let r = registry();
    let source = |path: PathBuf, index| FaceSource::static_face(path, index, 400);
    let family = |name: &str, s: FaceSource| Family {
        id: system_id(name),
        name: name.into(),
        class: FontClass::Sans,
        faces: vec![s],
    };
    let font = dir.file("one.ttf", &bundled_file("biz-udgothic", "BIZUDGothic-Regular.ttf"));
    for (name, s, err) in [
        ("Gone", source(dir.path().join("gone.ttf"), 0), FontError::Unreadable(std::io::ErrorKind::NotFound)),
        ("Junk", source(dir.file("junk.ttf", b"not a font at all"), 0), FontError::NotAFont),
        ("Second", source(font, 1), FontError::NotAFont),
    ] {
        r.add_family(family(name, s)).unwrap();
        let id = system_id(name);
        assert_eq!(r.load(&id, 400), Err(err), "{name}");
        let mincho = r.load(&bundled("noto-serif-jp"), 400).unwrap();
        assert_eq!(r.chain(&id, 400)[0], mincho, "{name}");
    }
    assert_eq!(faces_in(b"not a font at all"), Err(FontError::NotAFont));

    let gone = system_id("Gone");
    dir.file("gone.ttf", &bundled_file("biz-udgothic", "BIZUDGothic-Regular.ttf"));
    assert_eq!(r.load(&gone, 400), Err(FontError::Unreadable(std::io::ErrorKind::NotFound)));
    r.add_family(r.family(&gone).unwrap()).unwrap();
    assert!(r.load(&gone, 400).is_ok());
}

#[test]
fn the_interface_face_takes_its_line_box_from_the_ideographic_em_box() {
    let before = bundled_file("noto-sans-jp", "NotoSansJP-Regular.otf");
    let path = assets_dir().unwrap().join("fonts/noto-sans-jp/NotoSansJP-Regular.otf");
    let after = with_typo_line_metrics(&path).unwrap();
    let os2 = |b: &[u8]| FontRef::new(b).unwrap().os2().unwrap().fs_selection();
    assert!(!os2(&before).contains(read_fonts::tables::os2::SelectionFlags::USE_TYPO_METRICS));
    assert!(os2(&after).contains(read_fonts::tables::os2::SelectionFlags::USE_TYPO_METRICS));
    let face = FontRef::new(&after).unwrap();
    let os2 = face.os2().unwrap();
    // The box the flag selects is centred where the kanji are: 880 above
    // the baseline and 120 below, its middle at 380.
    assert_eq!((os2.s_typo_ascender(), os2.s_typo_descender(), os2.s_typo_line_gap()), (880, -120, 0));
    let differ = |tag: &[u8; 4]| {
        let table = |font: &[u8]| FontRef::new(font).unwrap().table_data(Tag::new(tag)).unwrap().as_bytes().to_vec();
        table(&before).iter().zip(table(&after)).filter(|(a, b)| *a != b).count()
    };
    assert_eq!((after.len(), differ(b"OS/2")), (before.len(), 1), "only the flag's byte changes");
}
