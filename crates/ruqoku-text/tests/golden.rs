//! §20.10 "Text engine": golden tests. The engine's positioned output for a
//! corpus of paragraphs is compared, in both writing modes, with the results
//! stored in `tests/golden/`.
//!
//! When a change to the engine moves glyphs on purpose, check the difference
//! the failure shows, then store the new results:
//!
//! ```text
//! RUQOKU_BLESS=1 cargo test -p ruqoku-text --test golden
//! ```
//!
//! The stored results name the font files they were made with. Fonts fetched
//! again from a newer upstream release give other glyphs; the failure then
//! says so first.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use ruqoku_core::doc::ExplicitMark;
use ruqoku_core::font::FamilyId;
use ruqoku_core::notation;
use ruqoku_core::project::WritingMode;
use ruqoku_core::settings::Tcy;
use ruqoku_core::text::Strictness;
use ruqoku_text::layout::{ClusterBox, PGlyph, RubyBox};
use ruqoku_text::{Engine, FontRegistry, GlyphKind, Layer, ParagraphLayout, Style};

/// Line length in characters: short, so that the corpus meets line edges.
const CHARS: f32 = 8.0;

/// Paragraphs in notation (§5.2), each named for what it exercises.
fn corpus() -> Vec<(String, String)> {
    let mut c: Vec<(String, String)> = [
        ("plain text across lines", "あいうえおかきくけこさしすせそたちつてと"),
        ("full stop hangs at the line end", "あいうえおかきく。けこ"),
        ("closing bracket pushed out of the line start", "あいうえおかきく」けこ"),
        ("opening bracket kept off the line end", "あいうえおかき「くけこ」"),
        ("small kana kept off the line start", "あいうえおかきくっけこ"),
        ("run of brackets longer than a line", "「「「「「「「「「「「「"),
        ("ruby shorter than its base", "｜東京都《とうきょうと》に住む"),
        ("ruby longer than its base", "あ｜字《ながいよみがな》あ"),
        ("ruby divided across lines", "あいう｜一二三四五六七八九十《いちにさんしごろくしちはちきゅうじゅう》え"),
        ("ruby too long to divide", "｜一二《いいいいいいいいいいいいいいいいいいいいいいいい》"),
        ("emoji in ruby", "｜漢字《😀》です"),
        ("standard emphasis skips punctuation", "《《強、調》》する"),
        ("mixed Latin", "日本語とEnglish textの混在。Word"),
        ("long Latin word", "supercalifragilisticexpialidocious"),
        ("emoji and modifiers", "あ👍🏽い😀う"),
        ("horizontal-in-vertical digits", "第12話と第123話"),
        ("tab to the next stop", "あ\tい"),
        ("missing glyph", "\u{E000}あ"),
    ]
    .into_iter()
    .map(|(n, t)| (n.to_string(), t.to_string()))
    .collect();
    for m in ExplicitMark::ALL {
        c.push((format!("emphasis mark {}", m.char()), format!("｜強調《{}》する", m.char())));
    }
    c
}

fn style(e: &Engine, mode: WritingMode) -> Style {
    Style {
        mode,
        chain: e.fonts.chain(&FamilyId::Bundled("noto-serif-jp".into()), mode, 400),
        size: 20.0,
        pitch: 36.0,
        letter_spacing: 0.0,
        line_length: CHARS * 20.0,
        strictness: Strictness::Strict,
        hanging: true,
        tcy: Tcy::TwoDigits,
        standard_mark: ExplicitMark::SesameFilled,
    }
}

/// A number as stored: two decimals, and no negative zero.
fn n(x: f32) -> String {
    let x = if x.abs() < 0.005 { 0.0 } else { x };
    format!("{x:.2}")
}

fn render(e: &Engine, mode: WritingMode) -> String {
    let st = style(e, mode);
    let face_no = |id| st.chain.iter().position(|&f| f == id).map_or_else(|| format!("{id:?}"), |i| i.to_string());
    let mut out = String::new();
    let mode_name = if mode == WritingMode::Vertical { "vertical" } else { "horizontal" };
    writeln!(out, "# Golden layout of the corpus in tests/golden.rs, {mode_name} writing.").unwrap();
    writeln!(out, "# Store new results with RUQOKU_BLESS=1 once a difference is checked.").unwrap();
    for (i, &id) in st.chain.iter().enumerate() {
        let f = e.fonts.face(id);
        writeln!(out, "face {i}: {} {}", f.family, f.private_name).unwrap();
    }
    writeln!(out, "size {} pitch {} line {}", n(st.size), n(st.pitch), n(st.line_length)).unwrap();
    for (name, text) in corpus() {
        let p = notation::read_paragraph(&text);
        let l = e.layout(&p, &st);
        writeln!(out, "\n## {name}\n{}", text.replace('\t', "\\t")).unwrap();
        paragraph(&mut out, &p.text, &l, &face_no);
    }
    out
}

fn paragraph(out: &mut String, text: &str, l: &ParagraphLayout, face_no: &dyn Fn(ruqoku_text::FaceId) -> String) {
    for (i, line) in l.lines.iter().enumerate() {
        writeln!(out, "line {i} {}..{} {:?} extent {}", line.start, line.end, &text[line.start..line.end], n(line.extent))
            .unwrap();
    }
    for c in &l.clusters {
        let ClusterBox { start, end, line, inline0, inline1, tcy } = *c;
        write!(out, "cluster {start}..{end} line {line} inline {}..{}", n(inline0), n(inline1)).unwrap();
        if let Some((b0, b1)) = tcy {
            write!(out, " cell {}..{}", n(b0), n(b1)).unwrap();
        }
        out.push('\n');
    }
    for g in &l.glyphs {
        let PGlyph { kind, layer, face, glyph, size, inline, block } = g;
        let layer = match layer {
            Layer::Base => "base",
            Layer::Ruby => "ruby",
            Layer::Mark => "mark",
        };
        let kind = match kind {
            GlyphKind::Upright => "upright".to_string(),
            GlyphKind::Sideways => "sideways".to_string(),
            GlyphKind::Emoji(s) => format!("emoji {s}"),
            GlyphKind::Tofu(c) => format!("tofu U+{:04X}", *c as u32),
        };
        writeln!(out, "glyph {layer} {kind} face {} #{glyph} size {} at {} {}", face_no(*face), n(*size), n(*inline), n(*block))
            .unwrap();
    }
    for r in &l.rubies {
        let RubyBox { span, line, inline0, inline1, block0, block1, truncated } = *r;
        writeln!(
            out,
            "ruby span {span} line {line} inline {}..{} block {}..{}{}",
            n(inline0),
            n(inline1),
            n(block0),
            n(block1),
            if truncated { " truncated" } else { "" }
        )
        .unwrap();
    }
}

fn check(mode: WritingMode, file: &str) {
    let e = Engine::new(Arc::new(FontRegistry::bundled().expect("run scripts/fetch-fonts.sh first")));
    let got = render(&e, mode);
    let path = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden")).join(file);
    if std::env::var_os("RUQOKU_BLESS").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        ruqoku_core::fsx::write_atomic(&path, got.as_bytes()).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}; store the results with RUQOKU_BLESS=1", path.display()));
    if got == want {
        return;
    }
    let (got_lines, want_lines): (Vec<&str>, Vec<&str>) = (got.lines().collect(), want.lines().collect());
    let i = got_lines.iter().zip(&want_lines).position(|(a, b)| a != b).unwrap_or(got_lines.len().min(want_lines.len()));
    let fonts = |l: &[&str]| l.iter().filter(|x| x.starts_with("face ")).map(|x| x.to_string()).collect::<Vec<_>>();
    if fonts(&got_lines) != fonts(&want_lines) {
        panic!(
            "{file}: the fonts differ from those the results were made with.\nnow:    {:?}\nstored: {:?}\nFetch the \
             fonts the results name, or store new results with RUQOKU_BLESS=1.",
            fonts(&got_lines),
            fonts(&want_lines)
        );
    }
    let section = want_lines[..i.min(want_lines.len())].iter().rev().find(|l| l.starts_with("## ")).unwrap_or(&"");
    let around = |l: &[&str]| l[i.saturating_sub(2)..(i + 3).min(l.len())].join("\n");
    panic!(
        "{file}: the layout differs from the stored results at line {}, in {section}\n--- stored\n{}\n--- now\n{}\n\
         If the change is intended, store new results with RUQOKU_BLESS=1.",
        i + 1,
        around(&want_lines),
        around(&got_lines)
    );
}

#[test]
fn vertical_layout_matches_the_stored_results() {
    check(WritingMode::Vertical, "vertical.txt");
}

#[test]
fn horizontal_layout_matches_the_stored_results() {
    check(WritingMode::Horizontal, "horizontal.txt");
}

/// The corpus covers what §20.10 asks of it: each of the ten marks becomes
/// an emphasis span, and ruby is read as ruby.
#[test]
fn the_corpus_is_read_as_meant() {
    use ruqoku_core::doc::{Mark, SpanKind};
    let corpus = corpus();
    for m in ExplicitMark::ALL {
        let (_, text) = corpus.iter().find(|(name, _)| name.ends_with(m.char())).unwrap();
        let p = notation::read_paragraph(text);
        assert_eq!(p.text, "強調する");
        assert_eq!(p.spans[0].kind, SpanKind::Emphasis(Mark::Explicit(m)), "{text}");
    }
    for (name, text) in &corpus {
        let p = notation::read_paragraph(text);
        if name.contains("ruby") {
            assert!(p.spans.iter().any(|s| s.kind.is_ruby()), "{name}: {p:?}");
        }
        assert!(!p.text.contains(['《', '》', '｜']), "{name}: notation left as text: {}", p.text);
    }
}
