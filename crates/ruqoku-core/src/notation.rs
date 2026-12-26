//! Canonical notation: reading and writing body text.

use std::borrow::Cow;
use std::ops::Range;

use crate::doc::{Document, Mark, Paragraph, Span, SpanKind};
use crate::text::{BAR, CLOSE_RUBY, OPEN_RUBY, is_bar, is_kanji};

/// Finds the first `《` (`\xE3\x80\x8A`) by scanning for its rare trailing
/// byte `0x8A` rather than the common Japanese lead byte `0xE3`.
#[inline]
fn find_open_ruby(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut from = 0;
    while let Some(rel) = memchr::memchr(0x8A, &bytes[from..]) {
        let pos = from + rel;
        if pos >= 2 && bytes[pos - 2] == 0xE3 && bytes[pos - 1] == 0x80 {
            return Some(pos - 2);
        }
        from = pos + 1;
    }
    None
}

/// Parses one line (no line breaks) of canonical notation into a paragraph.
pub fn read_paragraph(line: &str) -> Paragraph {
    let Some(first_open) = find_open_ruby(line) else {
        return Paragraph::new(line);
    };
    let mut spans = Vec::new();
    let text = parse_line_from(line, first_open, |base, _, reading| spans.push(raw_span(base, reading)));
    let mut p = Paragraph::with_spans(text, spans);
    p.text.shrink_to_fit();
    p.spans.shrink_to_fit();
    p
}

/// Parses a line and returns the base text and every span found, each with
/// the byte range of the notation that produced it, before normalisation.
/// Used to locate the construct a typed `》` completed, which then becomes
/// the span it describes.
pub fn parse_raw(line: &str) -> (String, Vec<(Span, Range<usize>)>) {
    let mut spans = Vec::new();
    let text = parse_line(line, |base, source, reading| spans.push((raw_span(base, reading), source)));
    (text, spans)
}

fn raw_span(base: Range<usize>, reading: Option<&str>) -> Span {
    let kind = match reading {
        Some(r) => SpanKind::Ruby(r.to_owned()),
        None => SpanKind::Emphasis(Mark::Standard),
    };
    Span::new(base.start, base.end, kind)
}

/// Search needs the same base text as the editor, but not the spans.
pub(crate) fn base_text(line: &str) -> Cow<'_, str> {
    match find_open_ruby(line) {
        Some(first) => Cow::Owned(parse_line_from(line, first, |_, _, _| {})),
        None => Cow::Borrowed(line),
    }
}

// Only an opening bracket can change the base text. Copy the plain runs
// in one go, looking backwards for a base only at a well-formed reading.
fn parse_line(line: &str, span: impl FnMut(Range<usize>, Range<usize>, Option<&str>)) -> String {
    match find_open_ruby(line) {
        Some(first) => parse_line_from(line, first, span),
        None => line.to_owned(),
    }
}

fn parse_line_from(
    line: &str,
    mut open: usize,
    mut span: impl FnMut(Range<usize>, Range<usize>, Option<&str>),
) -> String {
    let mut text = String::with_capacity(line.len());
    let mut rest = line;
    loop {
        let offset = line.len() - rest.len();
        let prefix = &rest[..open];
        let after = &rest[open + OPEN_RUBY.len_utf8()..];
        if let Some(inner) = after.strip_prefix(OPEN_RUBY)
            && let Some((base, tail)) = enclosed(inner)
            && let Some(next) = tail.strip_prefix(CLOSE_RUBY)
        {
            text.push_str(prefix);
            let start = text.len();
            text.push_str(base);
            span(start..text.len(), offset + open..line.len() - next.len(), None);
            rest = next;
        } else if let Some(literal) = prefix.strip_suffix(is_bar) {
            text.push_str(literal);
            text.push(OPEN_RUBY);
            rest = after;
        } else if let Some((reading, next)) = enclosed(after)
            && !reading.contains(['\n', '\r'])
            && let Some((source, base)) = ruby_base(prefix)
        {
            text.push_str(&prefix[..source]);
            let start = text.len();
            text.push_str(&prefix[base..]);
            span(start..text.len(), offset + source..line.len() - next.len(), Some(reading));
            rest = next;
        } else {
            text.push_str(prefix);
            text.push(OPEN_RUBY);
            rest = after;
        }
        let Some(next_open) = find_open_ruby(rest) else { break };
        open = next_open;
    }
    text.push_str(rest);
    text
}

fn enclosed(s: &str) -> Option<(&str, &str)> {
    let end = s.find([OPEN_RUBY, CLOSE_RUBY])?;
    let rest = s[end..].strip_prefix(CLOSE_RUBY)?;
    (end != 0).then_some((&s[..end], rest))
}

// Start of the notation and of its base. An explicit bar takes precedence
// over a trailing run of kanji. The caller has already handled an escape.
fn ruby_base(prefix: &str) -> Option<(usize, usize)> {
    let mut kanji = prefix.len();
    for (i, c) in prefix.char_indices().rev() {
        if is_bar(c) {
            return Some((i, i + c.len_utf8()));
        }
        if matches!(c, CLOSE_RUBY | '\n' | '\r') {
            break;
        }
        if i + c.len_utf8() == kanji && is_kanji(c) {
            kanji = i;
        }
    }
    (kanji < prefix.len()).then_some((kanji, kanji))
}

fn write_literal(out: &mut String, s: &str) {
    if !s.contains(OPEN_RUBY) {
        out.push_str(s);
        return;
    }
    let mut rest = s;
    while let Some(i) = rest.find(OPEN_RUBY) {
        out.push_str(&rest[..i]);
        out.push(BAR);
        out.push(OPEN_RUBY);
        rest = &rest[i + OPEN_RUBY.len_utf8()..];
    }
    out.push_str(rest);
}

fn write_paragraph_into(p: &Paragraph, out: &mut String) {
    if p.spans.is_empty() {
        write_literal(out, &p.text);
        return;
    }
    let mut pos = 0;
    for s in &p.spans {
        write_literal(out, &p.text[pos..s.start]);
        let base = &p.text[s.start..s.end];
        match &s.kind {
            SpanKind::Ruby(r) => {
                out.push(BAR);
                out.push_str(base);
                out.push(OPEN_RUBY);
                out.push_str(r);
                out.push(CLOSE_RUBY);
            }
            SpanKind::Emphasis(Mark::Standard) => {
                out.push(OPEN_RUBY);
                out.push(OPEN_RUBY);
                out.push_str(base);
                out.push(CLOSE_RUBY);
                out.push(CLOSE_RUBY);
            }
            SpanKind::Emphasis(Mark::Explicit(m)) => {
                out.push(BAR);
                out.push_str(base);
                out.push(OPEN_RUBY);
                out.push(m.char());
                out.push(CLOSE_RUBY);
            }
        }
        pos = s.end;
    }
    write_literal(out, &p.text[pos..]);
}

/// Writes one paragraph in canonical notation.
pub fn write_paragraph(p: &Paragraph) -> String {
    let mut out = String::with_capacity(p.text.len() + p.spans.len() * 12);
    write_paragraph_into(p, &mut out);
    out
}

fn normalize_line_endings_cow(s: &str) -> Cow<'_, str> {
    let s = s.strip_prefix('\u{FEFF}').unwrap_or(s);
    if !s.contains('\r') {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut bytes = s.as_bytes();
    while let Some(i) = bytes.iter().position(|&b| b == b'\r') {
        // Safety: `b'\r'` is ASCII so `i` is always a UTF-8 char boundary.
        let prefix = std::str::from_utf8(&bytes[..i]).expect("valid utf8");
        out.push_str(prefix);
        out.push('\n');
        bytes = if bytes.get(i + 1) == Some(&b'\n') { &bytes[i + 2..] } else { &bytes[i + 1..] };
    }
    out.push_str(std::str::from_utf8(bytes).expect("valid utf8"));
    Cow::Owned(out)
}

/// Normalises line endings to `\n` and strips a UTF-8 byte-order mark.
pub fn normalize_line_endings(s: &str) -> String {
    normalize_line_endings_cow(s).into_owned()
}

/// Reads a whole body file. One trailing line feed is optional (files written
/// by Ruqoku end with one).
pub fn read_document(s: &str) -> Document {
    Document::from_paragraphs(document_text(s).split('\n').map(read_paragraph).collect())
}

pub(crate) fn document_text(s: &str) -> Cow<'_, str> {
    match normalize_line_endings_cow(s) {
        Cow::Borrowed(s) => Cow::Borrowed(s.strip_suffix('\n').unwrap_or(s)),
        Cow::Owned(mut s) => {
            if s.ends_with('\n') {
                s.pop();
            }
            Cow::Owned(s)
        }
    }
}

/// Writes a whole body file. A non-empty document ends with a line feed; an
/// empty document is the empty string. `blank` lists paragraphs to write as
/// blank lines (a lone indent space the assist placed).
pub fn write_document_with(doc: &Document, blank: &[usize]) -> String {
    if doc.is_empty() {
        return String::new();
    }
    let cap: usize = doc.paragraphs().iter().map(|p| p.text.len() + p.spans.len() * 12 + 1).sum();
    let mut out = String::with_capacity(cap);
    for (i, p) in doc.paragraphs().iter().enumerate() {
        if !blank.contains(&i) {
            write_paragraph_into(p, &mut out);
        }
        out.push('\n');
    }
    out
}

pub fn write_document(doc: &Document) -> String {
    write_document_with(doc, &[])
}

/// Parses clipboard or imported plain text: line endings normalised,
/// notation read.
pub fn parse_fragment(s: &str) -> Vec<Paragraph> {
    let s = normalize_line_endings_cow(s);
    s.split('\n').map(read_paragraph).collect()
}

/// Writes a fragment as notation lines joined by `\n` (no trailing newline).
pub fn write_fragment(paras: &[Paragraph]) -> String {
    let cap: usize = paras.iter().map(|p| p.text.len() + p.spans.len() * 12 + 1).sum();
    let mut out = String::with_capacity(cap);
    for (i, p) in paras.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        write_paragraph_into(p, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::ExplicitMark;

    fn ruby(a: usize, b: usize, r: &str) -> Span {
        Span::new(a, b, SpanKind::Ruby(r.into()))
    }
    fn emph(a: usize, b: usize) -> Span {
        Span::new(a, b, SpanKind::Emphasis(Mark::Standard))
    }
    fn mark(a: usize, b: usize, m: ExplicitMark) -> Span {
        Span::new(a, b, SpanKind::Emphasis(Mark::Explicit(m)))
    }

    #[test]
    fn basic_constructs() {
        let p = read_paragraph("｜鏤刻《るこく》");
        assert_eq!(p.text, "鏤刻");
        assert_eq!(p.spans, vec![ruby(0, 6, "るこく")]);
        let p = read_paragraph("《《ここが重要》》");
        assert_eq!(p.text, "ここが重要");
        assert_eq!(p.spans, vec![emph(0, 15)]);
        let p = read_paragraph("｜ここが重要《●》");
        assert_eq!(p.spans, vec![mark(0, 15, ExplicitMark::CircleFilled)]);
        let p = read_paragraph("｜《注》");
        assert_eq!(p.text, "《注》");
        assert!(p.spans.is_empty());
    }

    #[test]
    fn worked_cases() {
        let p = read_paragraph("｜｜《");
        assert_eq!(p.text, "｜《");
        assert!(p.spans.is_empty());
        let p = read_paragraph("｜《《強》》");
        assert_eq!(p.text, "｜強");
        assert_eq!(p.spans, vec![emph(3, 6)]);
        let p = read_paragraph("｜《《《強》》");
        assert_eq!(p.text, "《強");
        assert_eq!(p.spans, vec![emph(3, 6)]);
        let p = read_paragraph("｜漢｜《かん》");
        assert_eq!(p.text, "｜漢《かん》");
        assert!(p.spans.is_empty());
    }

    #[test]
    fn escaped_brackets_do_not_join_adjacent_constructs() {
        let input = "｜《字《じ》|《《強》》外｜かな漢《よみ》";
        let (text, spans) = parse_raw(input);
        assert_eq!(text, "《字|強外かな漢");
        assert_eq!(base_text(input), text);
        let slices: Vec<_> = spans.iter().map(|(s, r)| (&text[s.range()], &input[r.clone()])).collect();
        assert_eq!(slices, [("字", "字《じ》"), ("強", "《《強》》"), ("かな漢", "｜かな漢《よみ》")]);
    }

    #[test]
    fn barless_ruby_after_kanji() {
        let p = read_paragraph("彼女《ヒロイン》が来た");
        assert_eq!(p.text, "彼女が来た");
        assert_eq!(p.spans, vec![ruby(0, 6, "ヒロイン")]);
        let p = read_paragraph("その魔法《まほう》");
        assert_eq!(p.text, "その魔法");
        assert_eq!(p.spans, vec![ruby(6, 12, "まほう")]);
        let p = read_paragraph("|東京《とうきょう》");
        assert_eq!(p.spans, vec![ruby(0, 6, "とうきょう")]);
        let p = read_paragraph("かな《かな》");
        assert_eq!(p.text, "かな《かな》");
    }

    #[test]
    fn mark_merging() {
        let a = read_paragraph("｜強《●》｜調《●》");
        let b = read_paragraph("｜強調《●》");
        assert_eq!(a, b);
    }

    #[test]
    fn unmatched_and_literals() {
        let p = read_paragraph("》あ｜い");
        assert_eq!(p.text, "》あ｜い");
        let p = read_paragraph("《《》》");
        assert_eq!(p.text, "《《》》");
    }

    #[test]
    fn writing() {
        let p = Paragraph::with_spans("鏤刻", vec![ruby(0, 6, "るこく")]);
        assert_eq!(write_paragraph(&p), "｜鏤刻《るこく》");
        let p = Paragraph::new("《注》");
        assert_eq!(write_paragraph(&p), "｜《注》");
        let p = Paragraph::with_spans("｜強", vec![emph(3, 6)]);
        assert_eq!(write_paragraph(&p), "｜《《強》》");
    }

    #[test]
    fn document_trailing_newline() {
        let d = read_document("a\nb\n");
        assert_eq!(d.len(), 2);
        assert_eq!(write_document(&d), "a\nb\n");
        let d = read_document("");
        assert!(d.is_empty());
        assert_eq!(write_document(&d), "");
        let d = Document::from_plain("\n");
        assert_eq!(d.len(), 2);
        assert_eq!(read_document(&write_document(&d)), d);
        let d = read_document("a\r\nb");
        assert_eq!(d.plain_text(), "a\nb");
    }
}

#[cfg(test)]
mod proptests {
    use super::*;
    use crate::doc::ExplicitMark;
    use proptest::prelude::*;

    fn atom() -> impl Strategy<Value = String> {
        prop_oneof![
            Just("｜".to_string()),
            Just("|".to_string()),
            Just("《".to_string()),
            Just("》".to_string()),
            Just("《《".to_string()),
            Just("》》".to_string()),
            Just("漢".to_string()),
            Just("字".to_string()),
            Just("か".to_string()),
            Just("a".to_string()),
            Just("●".to_string()),
            Just("　".to_string()),
            Just("e\u{301}".to_string()),
            Just("👍🏽".to_string()),
        ]
    }

    fn piece() -> impl Strategy<Value = (String, u8, String, u8)> {
        (
            prop::collection::vec(atom(), 1..4).prop_map(|v| v.concat()),
            0u8..4,
            prop::collection::vec(prop_oneof![Just("る"), Just("こ"), Just("●"), Just("x"), Just("｜")], 1..3)
                .prop_map(|v| v.concat()),
            0u8..10,
        )
    }

    fn paragraph() -> impl Strategy<Value = Paragraph> {
        prop::collection::vec(piece(), 0..6).prop_map(|pieces| {
            let mut text = String::new();
            let mut spans = Vec::new();
            for (t, kind, ruby, m) in pieces {
                let start = text.len();
                text.push_str(&t);
                let end = text.len();
                match kind {
                    1 => spans.push(Span::new(start, end, SpanKind::Ruby(ruby))),
                    2 => spans.push(Span::new(start, end, SpanKind::Emphasis(Mark::Standard))),
                    3 => spans.push(Span::new(
                        start,
                        end,
                        SpanKind::Emphasis(Mark::Explicit(ExplicitMark::ALL[m as usize])),
                    )),
                    _ => {}
                }
            }
            Paragraph::with_spans(text, spans)
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4000))]

        #[test]
        fn round_trip(p in paragraph()) {
            prop_assert!(p.check_invariants().is_ok(), "{:?}", p.check_invariants());
            let written = write_paragraph(&p);
            let back = read_paragraph(&written);
            prop_assert_eq!(&back, &p, "written: {}", written);
        }

        #[test]
        fn document_round_trip(ps in prop::collection::vec(paragraph(), 1..4)) {
            let d = Document::from_paragraphs(ps);
            let back = read_document(&write_document(&d));
            prop_assert_eq!(back, d);
        }

        #[test]
        fn any_text_reads(s in "[｜|《》漢かa\\n●　]{0,40}") {
            let d = read_document(&s);
            prop_assert!(d.check_invariants().is_ok());
            let w = write_document(&d);
            prop_assert_eq!(read_document(&w), d);
        }
    }
}
