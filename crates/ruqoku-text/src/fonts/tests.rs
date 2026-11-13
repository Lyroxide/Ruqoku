#![allow(clippy::disallowed_methods, reason = "tests write font fixtures directly")]

use std::path::PathBuf;

use read_fonts::{FileRef, FontRef, TableProvider};

use super::*;

fn registry() -> FontRegistry {
    FontRegistry::bundled().expect("run scripts/fetch-fonts.sh first")
}

fn bundled(id: &str) -> FamilyId {
    FamilyId::Bundled(id.into())
}

fn bundled_file(id: &str, file: &str) -> Vec<u8> {
    std::fs::read(assets_dir().unwrap().join("fonts").join(id).join(file)).unwrap()
}

/// A folder removed when the test ends.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("ruqoku-fonts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        TempDir(d)
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let p = self.0.join(name);
        std::fs::write(&p, bytes).unwrap();
        p
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A collection file holding `fonts` in order, each with its own table
/// directory, laid out as `.ttc` files are.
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

/// An imported family over the faces of one file.
fn imported(name: &str, path: &std::path::Path, faces: &[FaceInfo], class: FontClass) -> Family {
    Family {
        id: FamilyId::Imported(name.into()),
        name: name.into(),
        class,
        faces: faces.iter().map(|f| FaceSource { path: path.into(), index: f.index, weight: f.weight }).collect(),
    }
}

fn single(path: &std::path::Path) -> Vec<FaceInfo> {
    faces_in(&std::fs::read(path).unwrap()).unwrap()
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

/// FN-2: every bundled text font passes the vertical-writing checks.
#[test]
fn bundled_fonts_pass_vertical_checks() {
    let r = registry();
    let sample = "あいうえおかきくけこさしすせそアイウエオカキクケコ亜唖娃阿哀愛挨姶逢葵茜穐悪握渥旭葦芦鯵梓圧斡扱宛姐虻飴絢綾鮎或粟袷安庵按暗案闇鞍杏以伊位依偉囲夷委威尉惟意慰易椅為畏異移維緯胃萎衣謂違遺医井亥域育郁磯一壱溢逸稲茨芋鰯允印咽員因姻引飲淫胤蔭院陰隠韻吋右宇烏羽迂雨卯鵜窺丑碓臼渦嘘唄欝蔚鰻姥厩浦瓜閏噂云運雲荏餌叡営嬰影映曳栄永泳洩瑛盈穎頴英衛詠鋭液疫益駅悦謁越閲榎厭円";
    for fam in BUNDLED {
        for &(w, _) in fam.files {
            let id = r.load(&bundled(fam.id), w).unwrap_or_else(|e| panic!("{}: {e}", fam.id));
            let f = r.face(id);
            assert_eq!(f.weight, w, "{}", fam.id);
            assert!(f.has_vert, "{} lacks vert/vrt2", fam.id);
            assert!(f.has_vmtx, "{} lacks vmtx", fam.id);
            let missing: String = sample.chars().filter(|&c| f.glyph_for(c).is_none()).collect();
            assert!(missing.is_empty(), "{} lacks {missing}", fam.id);
        }
    }
}

/// TY-28: the two Noto faces contain all ten emphasis marks.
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

/// The names, weights and classes a file declares agree with the bundled table,
/// so imported and system families are described the same way.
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
    // The defaults themselves appear once.
    let c = r.chain(&bundled("noto-sans-jp"), WritingMode::Horizontal, 400);
    assert_eq!(family(&c), ["noto-sans-jp", "noto-serif-jp"]);
}

/// FN-16: a family the registry does not have gives the mode's default.
#[test]
fn missing_family_falls_back_to_the_mode_default() {
    let r = registry();
    let gone = FamilyId::System("Nowhere Mincho".into());
    assert_eq!(r.load(&gone, 400), Err(FontError::UnknownFamily));
    let family = |c: &[FaceId]| c.iter().map(|&id| r.face(id).family.to_string()).collect::<Vec<_>>();
    assert_eq!(family(&r.chain(&gone, WritingMode::Vertical, 400)), ["noto-serif-jp", "noto-sans-jp"]);
    assert_eq!(family(&r.chain(&gone, WritingMode::Horizontal, 400)), ["noto-sans-jp", "noto-serif-jp"]);
}

/// FN-4, FN-14: each face of a collection is listed, and loads as a
/// standalone font with a private name of its own.
#[test]
fn collection_faces_are_extracted() {
    let dir = TempDir::new("collection");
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
    // One file, so one hash; the index tells the faces apart.
    assert_eq!(a.private_name.strip_suffix("i0"), b.private_name.strip_suffix("i1"));
    for f in [&a, &b] {
        assert!(matches!(FileRef::new(&f.data), Ok(FileRef::Font(_))), "extracted from the collection");
        assert_eq!(family_name_in(&f.data), f.private_name);
        assert!(f.has_vert && f.has_vmtx && f.glyph_for('漢').is_some());
    }
    // The faces are the bundled ones' glyphs, but other files, so other faces (AR-10).
    let bundled_bold = r.face(r.load(&bundled("noto-sans-jp"), 700).unwrap());
    assert_ne!(bundled_bold.private_name, b.private_name);
    assert_eq!(b.char_advance('W', 100.0), bundled_bold.char_advance('W', 100.0));
    let family = |c: &[FaceId]| c.iter().map(|&id| r.face(id).family.to_string()).collect::<Vec<_>>();
    assert_eq!(
        family(&r.chain(&fam.id, WritingMode::Vertical, 400)),
        ["imported:Noto Sans JP", "noto-sans-jp", "noto-serif-jp"]
    );
}

/// FN-5: a removed family leaves the chains, but its faces stay valid; ids
/// are never reused, and unchanged files lead back to the same face.
#[test]
fn removed_families_leave_chains_and_keep_their_faces() {
    let dir = TempDir::new("remove");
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

    // Added again unchanged: the same face, not registered twice.
    assert_eq!(r.add_family(fam.clone()), Ok(None));
    assert_eq!(r.load(&fam.id, 400), Ok(id));
    assert!(r.take_unregistered().iter().all(|f| f.id != id));

    // Another file under the same path: replacing the family reads it again.
    dir.file("font.ttf", &bundled_file("zen-maru-gothic", "ZenMaruGothic-Regular.ttf"));
    assert_eq!(r.load(&fam.id, 400), Ok(id), "read once until the family is added again");
    assert_eq!(r.add_family(fam.clone()), Ok(Some(fam.clone())));
    let new = r.load(&fam.id, 400).unwrap();
    assert!(new != id && new != serif);
    assert_ne!(r.face(id).private_name, r.face(new).private_name);
    assert!(r.face(id).glyph_for('漢').is_some(), "the old face still works");
}

/// AR-10: a face is its file's content and index, wherever the file is.
#[test]
fn same_bytes_by_two_paths_are_one_face() {
    let dir = TempDir::new("same");
    let bytes = bundled_file("klee-one", "KleeOne-Regular.ttf");
    let (a, b) = (dir.file("a.ttf", &bytes), dir.file("b.ttf", &bytes));
    let r = registry();
    r.add_family(imported("A", &a, &single(&a), FontClass::Serif)).unwrap();
    let system = Family { id: FamilyId::System("B".into()), ..imported("B", &b, &single(&b), FontClass::Serif) };
    r.add_family(system).unwrap();
    let id = r.load(&FamilyId::Imported("A".into()), 400).unwrap();
    assert_eq!(r.load(&FamilyId::System("B".into()), 400), Ok(id));
    assert_eq!(r.take_unregistered().iter().filter(|f| f.id == id).count(), 1);
    // The bundled copy is the same bytes too.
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

/// FN-7, FN-15: files that cannot be used are reported, and chains fall back.
#[test]
fn unusable_files_are_reported() {
    let dir = TempDir::new("bad");
    let r = registry();
    let source = |path: PathBuf, index| FaceSource { path, index, weight: 400 };
    let family = |name: &str, s: FaceSource| Family {
        id: FamilyId::System(name.into()),
        name: name.into(),
        class: FontClass::Sans,
        faces: vec![s],
    };
    let font = dir.file("one.ttf", &bundled_file("biz-udgothic", "BIZUDGothic-Regular.ttf"));
    for (name, s, err) in [
        ("Gone", source(dir.0.join("gone.ttf"), 0), FontError::Unreadable(std::io::ErrorKind::NotFound)),
        ("Junk", source(dir.file("junk.ttf", b"not a font at all"), 0), FontError::NotAFont),
        ("Second", source(font, 1), FontError::NotAFont),
    ] {
        r.add_family(family(name, s)).unwrap();
        let id = FamilyId::System(name.into());
        assert_eq!(r.load(&id, 400), Err(err), "{name}");
        let sans = r.load(&bundled("noto-sans-jp"), 400).unwrap();
        assert_eq!(r.chain(&id, WritingMode::Horizontal, 400)[0], sans, "{name}");
    }
    assert_eq!(faces_in(b"not a font at all"), Err(FontError::NotAFont));

    // A failure is remembered until the family is added again (FN-16: the
    // font comes back once it is installed again).
    let gone = FamilyId::System("Gone".into());
    dir.file("gone.ttf", &bundled_file("biz-udgothic", "BIZUDGothic-Regular.ttf"));
    assert_eq!(r.load(&gone, 400), Err(FontError::Unreadable(std::io::ErrorKind::NotFound)));
    r.add_family(r.family(&gone).unwrap()).unwrap();
    assert!(r.load(&gone, 400).is_ok());
}
