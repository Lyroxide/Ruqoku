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

fn single(path: &std::path::Path) -> Vec<FaceInfo> {
    faces_in_file(path).unwrap()
}

fn family_name_in(data: &[u8]) -> String {
    let fr = FontRef::new(data).unwrap();
    let name = fr.name().unwrap();
    name.name_record()
        .iter()
        .find(|r| r.name_id().to_u16() == 1)
        .and_then(|r| r.string(name.string_data()).ok())
        .map(|s| s.to_string())
        .unwrap()
}

/// Builds a copy of a bundled TTF with specific tables stripped (for FN-6 tests).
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

/// Builds a copy of a bundled TTF whose `cmap` only maps ASCII `'A'` (for FN-6 / FN-12 tests).
fn latin_only_font(bytes: &[u8], family_name: &str) -> Vec<u8> {
    use write_fonts::FontBuilder;
    use write_fonts::tables::cmap::Cmap;
    use write_fonts::tables::name::{Name, NameRecord};
    use write_fonts::types::{GlyphId, NameId, Tag};
    let fref = FontRef::new(bytes).unwrap();
    let gid_a = fref.cmap().unwrap().map_codepoint('A' as u32).unwrap_or(GlyphId::new(1));
    let cmap = Cmap::from_mappings([( 'A', gid_a )]).unwrap();
    let mut records = Vec::new();
    for (id, s) in [(1u16, family_name), (2, "Regular"), (4, family_name), (16, family_name), (17, "Regular")] {
        records.push(NameRecord::new(3, 1, 0x409, NameId::new(id), String::from(s).into()));
    }
    records.sort_by_key(|r| (r.platform_id, r.encoding_id, r.language_id, r.name_id));
    let mut b = FontBuilder::new();
    b.add_table(&Name::new(records)).unwrap();
    b.add_table(&cmap).unwrap();
    for record in fref.table_directory().table_records() {
        let tag = record.tag();
        if b.contains(tag) || [b"GSUB", b"vmtx", b"vhea"].iter().any(|t| Tag::new(t) == tag) {
            continue;
        }
        if let Some(data) = fref.table_data(tag) {
            b.add_raw(tag, data.as_bytes());
        }
    }
    b.build()
}

/// Builds a synthetic TrueType variable font (`fvar` + `HVAR`) from a bundled static TTF,
/// with a `wght` axis (100..900, default 400), named instances `Regular` (400) and
/// `Bold` (700), and +100 advance width at `wght=900` (+60 at `wght=700`).
fn synthetic_variable_ttf(base_bytes: &[u8], family_name: &str) -> Vec<u8> {
    use write_fonts::FontBuilder;
    use write_fonts::tables::fvar::{Fvar, InstanceRecord, VariationAxisRecord};
    use write_fonts::tables::hvar::Hvar;
    use write_fonts::tables::name::{Name, NameRecord};
    use write_fonts::tables::variations::{
        DeltaSetIndexMap, EntryFormat, ItemVariationData, ItemVariationStore, RegionAxisCoordinates, VariationRegion,
        VariationRegionList,
    };
    use write_fonts::types::{F2Dot14, Fixed, NameId, Tag};

    let fref = FontRef::new(base_bytes).unwrap();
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

    let mut b = FontBuilder::new();
    b.add_table(&Name::new(records)).unwrap();
    b.add_table(&fvar).unwrap();
    b.add_table(&hvar).unwrap();
    b.copy_missing_tables(fref);
    b.build()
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
fn bundled_fonts_pass_vertical_checks() {
    let r = registry();
    let fonts_root = assets_dir().unwrap().join("fonts");
    for fam in BUNDLED {
        for &(w, file) in fam.files {
            let path = fonts_root.join(fam.id).join(file);
            let v = validate_file_face(&path, 0).unwrap_or_else(|e| panic!("{}: {e}", fam.id));
            assert!(v.is_clean(), "{} failed FN-6 checks: {v:?}", fam.id);
            assert!(v.issues().is_empty(), "{} had issues: {:?}", fam.id, v.issues());
            let id = r.load(&bundled(fam.id), w).unwrap_or_else(|e| panic!("{}: {e}", fam.id));
            let f = r.face(id);
            assert_eq!(f.weight, w, "{}", fam.id);
            assert!(f.has_vert, "{} lacks vert/vrt2", fam.id);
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
    assert!(v.has_jp_coverage);
    assert!(!v.has_vert);
    assert!(!v.has_vmtx);
    assert!(!v.is_variable);
    assert!(v.has_warnings());
    assert!(v.has_notes());
    assert_eq!(v.issues(), [FontIssue::NoVerticalAlternates, FontIssue::NoVerticalMetrics]);
    assert_eq!(FontIssue::NoVerticalAlternates.severity(), IssueSeverity::Warning);
    assert_eq!(FontIssue::NoVerticalMetrics.severity(), IssueSeverity::Note);

    let latin = latin_only_font(&base, "Latin Only");
    let v = validate_face(&latin, 0).unwrap();
    assert!(!v.has_jp_coverage);
    assert!(v.missing_jp_count > 2_900);
    assert!(v.issues().contains(&FontIssue::MissingJapanese));

    let var = synthetic_variable_ttf(&base, "Var Gothic");
    let v = validate_face(&var, 0).unwrap();
    assert!(v.is_variable);
    assert!(!v.has_warnings());
    assert_eq!(v.issues(), [FontIssue::VariableFont]);
    assert_eq!(FontIssue::VariableFont.severity(), IssueSeverity::Note);
}

#[test]
fn variable_font_pins_named_instance_and_bakes_static_font() {
    let dir = TempDir::new();
    let base = bundled_file("biz-udgothic", "BIZUDGothic-Regular.ttf");
    let var_bytes = synthetic_variable_ttf(&base, "Var Gothic");
    let path = dir.file("VarGothic.ttf", &var_bytes);

    let instances = named_instances_in(&var_bytes, 0).unwrap();
    assert_eq!(
        instances,
        [
            NamedInstanceInfo { index: 0, style: "Regular".into(), weight: 400 },
            NamedInstanceInfo { index: 1, style: "Bold".into(), weight: 700 },
        ]
    );

    let r = registry();
    let fam_id = FamilyId::Imported("Var Gothic".into());
    let fam = Family {
        id: fam_id.clone(),
        name: "Var Gothic".into(),
        class: FontClass::Sans,
        faces: instances
            .iter()
            .map(|inst| FaceSource {
                path: path.clone(),
                index: 0,
                weight: inst.weight,
                style: inst.style.clone(),
                named_instance: Some(inst.index),
            })
            .collect(),
    };
    r.add_family(fam).unwrap();

    let reg_id = r.load_style(&fam_id, Some("Regular"), 400).unwrap();
    let bold_id = r.load_style(&fam_id, Some("Bold"), 700).unwrap();
    assert_ne!(reg_id, bold_id);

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
fn system_catalogue_filters_japanese_expands_variable_and_reports_unreadable() {
    let dir = TempDir::new();
    let base = bundled_file("biz-udgothic", "BIZUDGothic-Regular.ttf");
    dir.file("BIZUDGothic-Regular.ttf", &base);
    dir.file("VarGothic.ttf", &synthetic_variable_ttf(&base, "Var Gothic"));
    dir.file("LatinOnly.ttf", &latin_only_font(&base, "Latin Only"));
    dir.file("NoOutlines.ttf", &strip_tables(&base, &[b"glyf", b"loca"]));
    dir.file("Broken.ttf", b"not a font");

    let cat = SystemFontCatalogue::scan_dirs(&[dir.path().to_path_buf()]);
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
    assert_eq!(broken.styles[0].readable, Err(SystemFontError::NotAFont));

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
    assert_eq!(summaries[0].face_count, 1);
    assert!(summaries[0].validation.is_clean());
    let imported_id = summaries[0].id.clone();
    assert_eq!(r.face(r.load(&imported_id, 400).unwrap()).weight, 700, "only bold face was imported");

    // Corrupt file alongside imported font is skipped with a problem on startup scan (FN-7).
    fonts_dir.file("corrupt.ttf", b"garbage");
    let r2 = registry();
    let problems = scan_imported_fonts(fonts_dir.path(), &r2);
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].error, FontError::NotAFont);
    assert_eq!(r2.face(r2.load(&imported_id, 400).unwrap()).weight, 700, "manifest preserved collection selection");

    // Removing deletes the copied file and falls back to default (FN-5).
    remove_imported_family(&imported_id, fonts_dir.path(), &r2).unwrap();
    assert!(!r2.has_family(&imported_id));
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
    assert_eq!(scan_imported_fonts(fonts_dir.path(), &restarted), []);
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
    assert!(matches!(refused, Err(FontError::Unreadable(_))), "{refused:?}");
    assert_eq!(imported_weights(&r, &id), [700]);
    let restarted = registry();
    scan_imported_fonts(fonts_dir.path(), &restarted);
    assert_eq!(imported_weights(&restarted, &id), [700]);

    remove_imported_family(&id, fonts_dir.path(), &r).unwrap();
    assert!(!r.has_family(&id));
    let restarted = registry();
    assert_eq!(scan_imported_fonts(fonts_dir.path(), &restarted), []);
    assert!(!restarted.has_family(&id));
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
    assert_eq!(scan_imported_fonts(fonts_dir.path(), &restarted), []);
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
    assert_eq!(scan_imported_fonts(fonts_dir.path(), &r), []);
    assert!(!r.has_family(&FamilyId::Imported("Klee One".into())));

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
    let c = r.chain(&bundled("biz-udgothic"), WritingMode::Vertical, 400);
    assert_eq!(family(&c), ["biz-udgothic", "noto-sans-jp", "noto-serif-jp"]);
    let c = r.chain(&bundled("klee-one"), WritingMode::Horizontal, 400);
    assert_eq!(family(&c), ["klee-one", "noto-serif-jp", "noto-sans-jp"]);
    let c = r.chain(&bundled("noto-sans-jp"), WritingMode::Horizontal, 400);
    assert_eq!(family(&c), ["noto-sans-jp", "noto-serif-jp"]);
}

#[test]
fn missing_family_falls_back_to_the_mode_default() {
    let r = registry();
    let gone = system_id("Nowhere Mincho");
    assert_eq!(r.load(&gone, 400), Err(FontError::UnknownFamily));
    let family = |c: &[FaceId]| c.iter().map(|&id| r.face(id).family.to_string()).collect::<Vec<_>>();
    assert_eq!(family(&r.chain(&gone, WritingMode::Vertical, 400)), ["noto-serif-jp", "noto-sans-jp"]);
    assert_eq!(family(&r.chain(&gone, WritingMode::Horizontal, 400)), ["noto-sans-jp", "noto-serif-jp"]);
}

#[test]
fn collection_faces_are_extracted() {
    let dir = TempDir::new();
    let regular = bundled_file("noto-sans-jp", "NotoSansJP-Regular.otf");
    let bold = bundled_file("noto-sans-jp", "NotoSansJP-Bold.otf");
    let path = dir.file("NotoSansJP.ttc", &collection(&[&regular, &bold]));
    let faces = single(&path);
    assert_eq!(faces.iter().map(|f| (f.index, f.weight)).collect::<Vec<_>>(), [(0, 400), (1, 700)]);
    assert!(faces.iter().all(|f| f.family == "Noto Sans JP" && f.class == FontClass::Sans));

    let r = registry();
    let fam = imported("Noto Sans JP", &path, &faces, FontClass::Sans);
    assert_eq!(r.add_family(fam.clone()), Ok(None));
    assert_eq!(r.family(&fam.id), Some(fam.clone()));
    let b = r.face(r.load(&fam.id, 600).unwrap());
    let a = r.face(r.load(&fam.id, 300).unwrap());
    assert_eq!((a.weight, b.weight), (400, 700));
    assert_eq!(a.private_name.strip_suffix("i0"), b.private_name.strip_suffix("i1"));
    for f in [&a, &b] {
        assert!(matches!(FileRef::new(&f.data), Ok(FileRef::Font(_))), "extracted from the collection");
        assert_eq!(family_name_in(&f.data), f.private_name);
        assert!(f.has_vert && f.has_vmtx && f.glyph_for('漢').is_some());
    }
    let bundled_bold = r.face(r.load(&bundled("noto-sans-jp"), 700).unwrap());
    assert_ne!(bundled_bold.private_name, b.private_name);
    assert_eq!(b.char_advance('W', 100.0), bundled_bold.char_advance('W', 100.0));
    let family = |c: &[FaceId]| c.iter().map(|&id| r.face(id).family.to_string()).collect::<Vec<_>>();
    assert_eq!(
        family(&r.chain(&fam.id, WritingMode::Vertical, 400)),
        ["imported:Noto Sans JP", "noto-sans-jp", "noto-serif-jp"]
    );
}

#[test]
fn removed_families_leave_chains_and_keep_their_faces() {
    let dir = TempDir::new();
    let path = dir.file("font.ttf", &bundled_file("biz-udgothic", "BIZUDGothic-Regular.ttf"));
    let fam = imported("Mine", &path, &single(&path), FontClass::Sans);
    let r = registry();
    r.add_family(fam.clone()).unwrap();
    let id = r.load(&fam.id, 400).unwrap();
    assert_eq!(r.chain(&fam.id, WritingMode::Vertical, 400)[0], id);
    assert_eq!(r.take_unregistered().iter().filter(|f| f.id == id).count(), 1);

    assert_eq!(r.remove_family(&fam.id), Ok(fam.clone()));
    assert_eq!(r.remove_family(&fam.id), Err(FontError::UnknownFamily));
    assert_eq!(r.load(&fam.id, 400), Err(FontError::UnknownFamily));
    let serif = r.load(&bundled("noto-serif-jp"), 400).unwrap();
    assert_eq!(r.chain(&fam.id, WritingMode::Vertical, 400)[0], serif);
    assert!(r.families().iter().all(|f| f.id != fam.id));
    assert_eq!(r.face(id).family, fam.id);

    assert_eq!(r.add_family(fam.clone()), Ok(None));
    assert_eq!(r.load(&fam.id, 400), Ok(id));
    assert!(r.take_unregistered().iter().all(|f| f.id != id));

    dir.file("font.ttf", &bundled_file("zen-maru-gothic", "ZenMaruGothic-Regular.ttf"));
    assert_eq!(r.load(&fam.id, 400), Ok(id), "read once until the family is added again");
    assert_eq!(r.add_family(fam.clone()), Ok(Some(fam.clone())));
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
    r.add_family(imported("A", &a, &single(&a), FontClass::Serif)).unwrap();
    let system = Family { id: system_id("B"), ..imported("B", &b, &single(&b), FontClass::Serif) };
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
        let sans = r.load(&bundled("noto-sans-jp"), 400).unwrap();
        assert_eq!(r.chain(&id, WritingMode::Horizontal, 400)[0], sans, "{name}");
    }
    assert_eq!(faces_in(b"not a font at all"), Err(FontError::NotAFont));

    let gone = system_id("Gone");
    dir.file("gone.ttf", &bundled_file("biz-udgothic", "BIZUDGothic-Regular.ttf"));
    assert_eq!(r.load(&gone, 400), Err(FontError::Unreadable(std::io::ErrorKind::NotFound)));
    r.add_family(r.family(&gone).unwrap()).unwrap();
    assert!(r.load(&gone, 400).is_ok());
}
