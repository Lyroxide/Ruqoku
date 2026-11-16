//! Importing text files (§13.5, EX-10 to EX-12, EX-14).
//!
//! A file is decoded (UTF-8, UTF-16 or Shift_JIS), read in the notation of
//! the site it comes from, optionally cut into several documents at
//! separator lines, and handed to the project as titled documents.

use regex::Regex;

use crate::doc::{Document, ExplicitMark, Mark, Paragraph, Span, SpanKind};
use crate::notation;
use crate::text::{is_kana, is_kanji};

/// The notation a file is written in (EX-14).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Source {
    /// Ruqoku's own notation, which カクヨム accepts (§5.2).
    #[default]
    Canonical,
    /// 小説家になろう.
    Narou,
}

impl Source {
    pub const ALL: [Source; 2] = [Source::Canonical, Source::Narou];

    pub fn key(self) -> &'static str {
        match self {
            Source::Canonical => "import.source.canonical",
            Source::Narou => "import.source.narou",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    pub source: Source,
    /// A run of single characters each with the ruby `・` becomes emphasis (EX-12).
    pub middle_dot_emphasis: bool,
    /// Lines matching this start a new document titled with the line (EX-11).
    pub separator: Option<Regex>,
}

impl Default for Options {
    fn default() -> Self {
        Options { source: Source::Canonical, middle_dot_emphasis: true, separator: None }
    }
}

/// How a file was decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    ShiftJis,
}

/// Decodes a file (EX-10): a byte order mark decides; otherwise valid
/// UTF-8 is UTF-8, text with many zero bytes is UTF-16, and the rest is
/// read as Shift_JIS. Line endings become line feeds.
pub fn decode(bytes: &[u8]) -> (String, Encoding) {
    let (text, enc) = if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        (String::from_utf8_lossy(rest).into_owned(), Encoding::Utf8)
    } else if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        (encoding_rs::UTF_16LE.decode_without_bom_handling(rest).0.into_owned(), Encoding::Utf16Le)
    } else if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        (encoding_rs::UTF_16BE.decode_without_bom_handling(rest).0.into_owned(), Encoding::Utf16Be)
    } else if let Ok(s) = std::str::from_utf8(bytes) {
        (s.to_string(), Encoding::Utf8)
    } else {
        without_bom(bytes)
    };
    (notation::normalize_line_endings(&text), enc)
}

/// Text that is not UTF-8 and has no byte order mark: UTF-16 in either
/// order or Shift_JIS, whichever decodes cleanly into the most characters
/// a Japanese text is made of.
fn without_bom(bytes: &[u8]) -> (String, Encoding) {
    let candidates = [
        (encoding_rs::UTF_16LE, Encoding::Utf16Le),
        (encoding_rs::UTF_16BE, Encoding::Utf16Be),
        (encoding_rs::SHIFT_JIS, Encoding::ShiftJis),
    ];
    let mut best: Option<(f32, String, Encoding)> = None;
    for (codec, e) in candidates {
        if matches!(e, Encoding::Utf16Le | Encoding::Utf16Be) && bytes.len() % 2 != 0 {
            continue;
        }
        let Some(s) = codec.decode_without_bom_handling_and_without_replacement(bytes) else { continue };
        let score = plausibility(&s);
        if best.as_ref().is_none_or(|b| score > b.0) {
            best = Some((score, s.into_owned(), e));
        }
    }
    match best {
        Some((_, s, e)) => (s, e),
        None => (encoding_rs::SHIFT_JIS.decode_without_bom_handling(bytes).0.into_owned(), Encoding::ShiftJis),
    }
}

/// The share of characters a Japanese text is made of: kana, kanji,
/// printable ASCII, line breaks and the punctuation and full-width blocks.
fn plausibility(s: &str) -> f32 {
    let (mut good, mut all) = (0usize, 0usize);
    for c in s.chars() {
        all += 1;
        if is_kana(c)
            || is_kanji(c)
            || matches!(c, ' '..='~' | '\n' | '\t' | '\u{3000}'..='\u{303F}' | '\u{FF00}'..='\u{FFEF}' | '…' | '―' | '‥')
        {
            good += 1;
        }
    }
    if all == 0 { 0.0 } else { good as f32 / all as f32 }
}

/// One document made from a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Imported {
    pub title: String,
    pub doc: Document,
}

/// Reads decoded text into documents (EX-10, EX-11). The first takes
/// `title`, the file name; with a separator, each matching line titles the
/// document that follows it, and an empty part before the first is dropped.
pub fn read(text: &str, title: &str, o: &Options) -> Vec<Imported> {
    let mut parts: Vec<(String, Vec<&str>)> = vec![(title.to_string(), Vec::new())];
    for line in text.split('\n') {
        if let Some(sep) = &o.separator
            && sep.is_match(line)
        {
            parts.push((line.trim().to_string(), Vec::new()));
            continue;
        }
        if let Some(last) = parts.last_mut() {
            last.1.push(line);
        }
    }
    if parts.len() > 1 && parts[0].1.iter().all(|l| l.trim().is_empty()) {
        parts.remove(0);
    }
    parts
        .into_iter()
        .map(|(title, mut lines)| {
            // A final line break does not make an empty last paragraph.
            while lines.len() > 1 && lines.last().is_some_and(|l| l.is_empty()) {
                lines.pop();
            }
            let paras = lines.iter().map(|l| read_line(l, o)).collect();
            Imported { title, doc: Document::from_paragraphs(paras) }
        })
        .collect()
}

fn read_line(line: &str, o: &Options) -> Paragraph {
    let mut p = match o.source {
        Source::Canonical => notation::read_paragraph(line),
        Source::Narou => read_narou(line),
    };
    if o.middle_dot_emphasis {
        dots_to_emphasis(&mut p);
    }
    p
}

const BARS: [char; 2] = ['|', '｜'];

fn is_open_paren(c: char) -> bool {
    c == '(' || c == '（'
}

fn closing(c: char) -> char {
    match c {
        '(' => ')',
        '（' => '）',
        _ => '》',
    }
}

/// Reads one line in 小説家になろう's notation (EX-14): `｜base《ruby》`
/// and `｜base(ruby)`; bar-less `《》` after kanji only around kana;
/// kana in parentheses directly after kanji; a bar before an opening
/// parenthesis is an escape.
pub fn read_narou(line: &str) -> Paragraph {
    let chars: Vec<char> = line.chars().collect();
    let mut text = String::new();
    let mut spans: Vec<Span> = Vec::new();
    // Where the current run of kanji started in `text`, if the text ends with one.
    let mut kanji_from: Option<usize> = None;
    let mut i = 0;
    let ruby_at = |open: usize| -> Option<(String, usize)> {
        let o = chars[open];
        let close = closing(o);
        let end = (open + 1..chars.len()).find(|&j| chars[j] == close)?;
        let ruby: String = chars[open + 1..end].iter().collect();
        (!ruby.is_empty() && crate::doc::valid_ruby_text(&ruby)).then_some((ruby, end + 1))
    };
    while i < chars.len() {
        let c = chars[i];
        if BARS.contains(&c) {
            if chars.get(i + 1).is_some_and(|&n| is_open_paren(n)) {
                // An escaped parenthesis.
                text.push(chars[i + 1]);
                kanji_from = None;
                i += 2;
                continue;
            }
            // An explicit ruby: base up to 《 or an opening parenthesis.
            let open = (i + 1..chars.len()).find(|&j| chars[j] == '《' || is_open_paren(chars[j]));
            if let Some(open) = open
                && open > i + 1
                && chars[i + 1..open].iter().all(|ch| crate::doc::allowed_in_ruby_base(*ch))
                && let Some((ruby, next)) = ruby_at(open)
            {
                let start = text.len();
                text.extend(&chars[i + 1..open]);
                spans.push(Span::new(start, text.len(), SpanKind::Ruby(ruby)));
                kanji_from = None;
                i = next;
                continue;
            }
            text.push(c);
            kanji_from = None;
            i += 1;
            continue;
        }
        if (c == '《' || is_open_paren(c))
            && let Some(from) = kanji_from
            && let Some((ruby, next)) = ruby_at(i)
            && ruby.chars().all(is_kana)
        {
            spans.push(Span::new(from, text.len(), SpanKind::Ruby(ruby)));
            kanji_from = None;
            i = next;
            continue;
        }
        if is_kanji(c) {
            kanji_from.get_or_insert(text.len());
        } else {
            kanji_from = None;
        }
        text.push(c);
        i += 1;
    }
    for s in &mut spans {
        if let SpanKind::Ruby(r) = &s.kind
            && let Some(m) = ExplicitMark::from_ruby_text(r)
        {
            s.kind = SpanKind::Emphasis(Mark::Explicit(m));
        }
    }
    let mut p = Paragraph::with_spans(text, spans);
    p.normalize();
    p
}

/// EX-12: consecutive single characters each with the ruby `・` become one
/// emphasis span with the Standard mark.
fn dots_to_emphasis(p: &mut Paragraph) {
    let is_dot = |s: &Span, text: &str| -> bool {
        matches!(&s.kind, SpanKind::Ruby(r) if r == "・") && text[s.start..s.end].chars().count() == 1
    };
    let mut out: Vec<Span> = Vec::new();
    for s in std::mem::take(&mut p.spans) {
        if is_dot(&s, &p.text) {
            if let Some(last) = out.last_mut()
                && last.kind == SpanKind::Emphasis(Mark::Standard)
                && last.end == s.start
            {
                last.end = s.end;
                continue;
            }
            out.push(Span::new(s.start, s.end, SpanKind::Emphasis(Mark::Standard)));
        } else {
            out.push(s);
        }
    }
    p.spans = out;
    p.normalize();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn narou(s: &str) -> String {
        notation::write_paragraph(&read_narou(s))
    }

    #[test]
    fn encodings_are_detected() {
        let s = "吾輩は猫である。\n名前はまだ無い。";
        assert_eq!(decode(s.as_bytes()), (s.to_string(), Encoding::Utf8));
        let mut bom = vec![0xEF, 0xBB, 0xBF];
        bom.extend(s.as_bytes());
        assert_eq!(decode(&bom).0, s);
        let le: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        assert_eq!(decode(&le), (s.to_string(), Encoding::Utf16Le));
        let be: Vec<u8> = [0xFE, 0xFF].into_iter().chain(s.encode_utf16().flat_map(|u| u.to_be_bytes())).collect();
        assert_eq!(decode(&be), (s.to_string(), Encoding::Utf16Be));
        let (sjis, _, _) = encoding_rs::SHIFT_JIS.encode(s);
        assert_eq!(decode(&sjis), (s.to_string(), Encoding::ShiftJis));
        assert_eq!(decode(b"a\r\nb\rc").0, "a\nb\nc");
    }

    #[test]
    fn narou_notation() {
        assert_eq!(narou("｜東京《とうきょう》"), "｜東京《とうきょう》");
        assert_eq!(narou("|東京(とうきょう)へ"), "｜東京《とうきょう》へ");
        // Bar-less: ruby only around kana.
        assert_eq!(narou("漢字《かんじ》"), "｜漢字《かんじ》");
        assert_eq!(narou("漢字《注釈1》"), notation::write_paragraph(&Paragraph::new("漢字《注釈1》")));
        // Kana in parentheses after kanji.
        assert_eq!(narou("今日（きょう）は"), "｜今日《きょう》は");
        assert_eq!(narou("今日(注)は"), "今日(注)は");
        // A bar before an opening parenthesis is an escape.
        assert_eq!(narou("今日|(きょう)"), "今日(きょう)");
        assert_eq!(narou("｜猫《・》"), notation::write_paragraph(&read_narou("｜猫《・》")));
    }

    #[test]
    fn middle_dots_become_one_emphasis() {
        let o = Options::default();
        let p = read_line("｜大《・》｜事《・》な", &o);
        assert_eq!(p.text, "大事な");
        assert_eq!(p.spans, [Span::new(0, 6, SpanKind::Emphasis(Mark::Standard))]);
        let p = read_line("｜大《・》｜事《・》な", &Options { middle_dot_emphasis: false, ..o });
        assert_eq!(p.spans.len(), 2);
    }

    #[test]
    fn separators_split_documents() {
        let o = Options { separator: Some(Regex::new("^第.+話$").unwrap()), ..Options::default() };
        let docs = read("\n第一話\n本文一\n第二話\n本文二\n", "file", &o);
        assert_eq!(docs.iter().map(|d| d.title.as_str()).collect::<Vec<_>>(), ["第一話", "第二話"]);
        assert_eq!(docs[1].doc.plain_text(), "本文二");
        let docs = read("前書き\n第一話\n本文", "file", &o);
        assert_eq!(docs[0].title, "file");
        assert_eq!(read("一\n二\n", "f", &Options::default())[0].doc.plain_text(), "一\n二");
    }
}
