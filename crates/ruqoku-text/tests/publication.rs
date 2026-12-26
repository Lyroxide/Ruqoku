use std::sync::Arc;

use ruqoku_core::book::{Block, Book, Chapter, Layout};
use ruqoku_core::doc::ExplicitMark;
use ruqoku_core::font::FamilyId;
use ruqoku_core::notation::read_document;
use ruqoku_core::settings::Tcy;
use ruqoku_core::text::Strictness;
use ruqoku_text::proof::{ProofError, Typesetter};
use ruqoku_text::{Engine, FontRegistry};

fn setter() -> Typesetter {
    let fonts = Arc::new(FontRegistry::bundled().unwrap());
    let chain = fonts.chain(&FamilyId::Bundled("noto-serif-jp".into()), None, 400);
    Typesetter { engine: Arc::new(Engine::new(fonts)), chain, strictness: Strictness::Strict, hanging: true }
}

fn book(text: &str) -> Book {
    let blocks = read_document(text).paragraphs().iter().cloned().map(Block::Text).collect();
    Book {
        identifier: String::new(),
        number: None,
        title: "明日の手紙".into(),
        author: "鏤刻".into(),
        chapters: vec![Chapter { title: "第一話".into(), blocks }],
        tcy: Tcy::TwoDigits,
        standard_mark: ExplicitMark::SesameFilled,
        cover: None,
    }
}

#[test]
fn contest_grids_fit_one_page_exactly_then_continue_on_the_right() {
    let setter = setter();
    for (layout, rows, columns) in
        [(Layout::Contest40, 40, 34), (Layout::Contest42, 42, 17), (Layout::Manuscript, 20, 20)]
    {
        let paper = layout.paper();
        let body = "雨".repeat(rows * columns);
        let exact = setter.paginate(&book(&body), paper).unwrap();
        assert_eq!(exact.pages.len(), 1);
        let first = &exact.pages[0];
        let base: Vec<_> = first.glyphs.iter().filter(|g| g.text.as_deref() == Some("雨")).collect();
        assert_eq!(base.len(), rows * columns);
        assert!((base[1].y - base[0].y - paper.size).abs() < 0.001);
        assert!((base[0].x - base[rows].x - paper.pitch).abs() < 0.001);
        assert!(base[columns * rows - 1].x > 0.);
        assert_eq!(!first.rules.is_empty(), layout == Layout::Manuscript);
        let over = setter.paginate(&book(&format!("{body}｜傘《かさ》")), paper).unwrap();
        assert_eq!(over.pages.len(), 2);
        let second = &over.pages[1];
        assert_eq!(second.start.off, body.len());
        assert_eq!(second.glyphs[0].text.as_deref(), Some("傘"));
        assert!((base[0].x - second.glyphs[0].x).abs() < 0.001);
        assert_eq!(second.glyphs.iter().filter(|g| g.text.is_none()).count(), 2);
    }
}

#[test]
fn partial_ruby_or_emphasis_on_digits_preserves_pdf_spelling_and_cell_positions() {
    let setter = setter();
    let paper = Layout::Manuscript.paper();
    for text in ["一｜1《いち》2時", "一1｜2《に》時", "一1《《2》》時"] {
        let proof = setter.paginate(&book(text), paper).unwrap();
        let base: Vec<_> = proof.pages[0].glyphs.iter().filter(|g| g.text.is_some()).take(4).collect();
        let spelling: String = base.iter().filter_map(|g| g.text.as_deref()).collect();
        assert_eq!(spelling, "一12時");
        assert!(base[1].sideways && base[2].sideways);
        assert!((base[3].y - base[0].y - 3. * paper.size).abs() < 0.01, "{text}");
    }
}

#[test]
fn grid_ruby_keeps_a_readable_size_or_identifies_the_unprintable_span() {
    let setter = setter();
    for layout in [Layout::Contest40, Layout::Contest42, Layout::Manuscript] {
        let paper = layout.paper();
        let proof = setter.paginate(&book("｜駅《すてーしょん》前"), paper).unwrap();
        let ruby: Vec<_> = proof.pages[0].glyphs.iter().filter(|g| g.text.is_none()).collect();
        assert_eq!(ruby.len(), 6);
        assert!(ruby.iter().all(|g| (g.size - paper.size / 3.0).abs() < 0.01));
        let mut too_long = book("序文");
        too_long.chapters.extend(book("｜駅《すてーしょん》《《前》》").chapters);
        assert!(matches!(
            setter.paginate(&too_long, paper),
            Err(ProofError::Reading { chapter: 1, base }) if base == "駅"
        ));
        assert!(setter.paginate(&too_long, Layout::Bunko.paper()).is_ok());
    }
}

#[test]
fn manuscript_preserves_cells_for_readings_and_combines_digits() {
    let proof =
        setter().paginate(&book("｜駅《すてーしょん》前12時\n\n《《雨》》"), Layout::Manuscript.paper()).unwrap();
    let glyphs = &proof.pages[0].glyphs;
    assert_eq!(glyphs[0].text.as_deref(), Some("駅"));
    assert!((glyphs[1].y - glyphs[0].y - 22.).abs() < 0.01);
    assert_eq!(glyphs[2].text.as_deref(), Some("1"));
    assert_eq!(glyphs[3].text.as_deref(), Some("2"));
    assert_eq!(glyphs[2].y, glyphs[3].y);
    assert!((glyphs[4].y - glyphs[1].y - 44.).abs() < 0.01);
    let last = glyphs.iter().find(|g| g.text.as_deref() == Some("雨")).unwrap();
    assert!((glyphs[0].x - last.x - 72.).abs() < 0.01);
}

#[test]
fn a_base_spelling_survives_ligatures_and_combining_marks_once() {
    let text = "officeか\u{3099}12日";
    let proof = setter().paginate(&book(text), Layout::Bunko.paper()).unwrap();
    let spelling: String = proof.pages[0].glyphs.iter().filter_map(|g| g.text.as_deref()).collect();
    assert!(spelling.starts_with(text), "{spelling}");
}

#[test]
fn a_missing_character_cannot_silently_leave_a_hole_in_the_printout() {
    let source = book("第一頁\n\u{10ffff}");
    assert!(matches!(
        setter().paginate(&source, Layout::Bunko.paper()),
        Err(ruqoku_text::proof::ProofError::Missing(_))
    ));
}
