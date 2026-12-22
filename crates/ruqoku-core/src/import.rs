//! Importing text files.
//!
//! A file is decoded (UTF-8, UTF-16 or Shift_JIS), read in the notation of
//! the site it comes from, optionally cut into several documents at
//! separator lines, and handed to the project as titled documents.

use std::path::Path;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::doc::{Document, ExplicitMark, Mark, Paragraph, Span, SpanKind};
use crate::notation;
use crate::text::{is_kana, is_kanji};
use crate::util;

/// The notation a file is written in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Ruqoku's own notation, which カクヨム accepts.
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

pub const DEFAULT_NUMBERED_TITLE: &str = "{title} {n}";

#[derive(Clone, Debug)]
pub struct Options {
    pub source: Source,
    /// A run of single characters each with the ruby `・` becomes emphasis.
    pub middle_dot_emphasis: bool,
    /// Lines matching this start a new document titled with the line.
    pub separator: Option<Regex>,
    /// Template for numbering unnamed parts after a symbol-only separator,
    /// replacing `{title}` and `{n}`. Defaults to `"{title} {n}"`.
    pub numbered_title: String,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            source: Source::Canonical,
            middle_dot_emphasis: true,
            separator: None,
            numbered_title: DEFAULT_NUMBERED_TITLE.into(),
        }
    }
}

/// Where a file is cut into several documents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Split {
    /// Each file is one document.
    #[default]
    Never,
    /// At episode headings: a line starting with 第, a number and 話, such
    /// as `第一話` or `第12話　旅立ち`.
    Episodes,
    /// At lines of `＊` alone, such as `＊＊＊` or `＊　＊　＊`.
    Asterisks,
    /// At lines matching the writer's regular expression.
    Pattern,
}

impl Split {
    pub const ALL: [Split; 4] = [Split::Never, Split::Episodes, Split::Asterisks, Split::Pattern];

    pub fn key(self) -> &'static str {
        match self {
            Split::Never => "import.split.never",
            Split::Episodes => "import.split.episodes",
            Split::Asterisks => "import.split.asterisks",
            Split::Pattern => "import.split.pattern",
        }
    }
}

const EPISODES: &str = r"^\s*第[0-9０-９〇一二三四五六七八九十百千万]+話";
const ASTERISKS: &str = r"^\s*[＊*](\s*[＊*])*\s*$";

/// What the import dialog asks. A project keeps the
/// last choice for its next import.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub source: Source,
    pub middle_dot_emphasis: bool,
    pub split: Split,
    /// The regular expression of [`Split::Pattern`], kept while another
    /// split is chosen.
    pub pattern: String,
}

impl Default for Choice {
    fn default() -> Self {
        Choice { source: Source::Canonical, middle_dot_emphasis: true, split: Split::Never, pattern: String::new() }
    }
}

/// Why a [`Split::Pattern`] cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PatternError {
    Empty,
    Invalid,
}

impl PatternError {
    pub fn key(&self) -> &'static str {
        match self {
            PatternError::Empty => "import.pattern_empty",
            PatternError::Invalid => "find.error.invalid",
        }
    }
}

impl Choice {
    pub fn options(&self) -> Result<Options, PatternError> {
        let separator = match self.split {
            Split::Never => None,
            Split::Episodes => Regex::new(EPISODES).ok(),
            Split::Asterisks => Regex::new(ASTERISKS).ok(),
            Split::Pattern => {
                if self.pattern.is_empty() {
                    return Err(PatternError::Empty);
                }
                Some(Regex::new(&self.pattern).map_err(|_| PatternError::Invalid)?)
            }
        };
        Ok(Options {
            source: self.source,
            middle_dot_emphasis: self.middle_dot_emphasis,
            separator,
            numbered_title: DEFAULT_NUMBERED_TITLE.into(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    ShiftJis,
}

/// Decodes a file: a byte order mark decides; otherwise UTF-8 is UTF-8, even
/// with a few damaged characters, valid Shift_JIS is Shift_JIS, and the rest is
/// UTF-16 when that gives Japanese text. Line endings become line feeds.
pub fn decode(bytes: &[u8]) -> (String, Encoding) {
    let (text, enc) = if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        (String::from_utf8_lossy(rest).into_owned(), Encoding::Utf8)
    } else if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        (encoding_rs::UTF_16LE.decode_without_bom_handling(rest).0.into_owned(), Encoding::Utf16Le)
    } else if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        (encoding_rs::UTF_16BE.decode_without_bom_handling(rest).0.into_owned(), Encoding::Utf16Be)
    } else if let Ok(s) = std::str::from_utf8(bytes) {
        (s.to_string(), Encoding::Utf8)
    } else if damaged_utf8(bytes) {
        (String::from_utf8_lossy(bytes).into_owned(), Encoding::Utf8)
    } else {
        without_bom(bytes)
    };
    (notation::normalize_line_endings(&text), enc)
}

/// Whether all but a few bytes are UTF-8, as in a file cut short. Read as
/// UTF-8, Shift_JIS and UTF-16 give more bad bytes than characters.
fn damaged_utf8(bytes: &[u8]) -> bool {
    let (mut good, mut bad) = (0usize, 0usize);
    for chunk in bytes.utf8_chunks() {
        good += chunk.valid().chars().filter(|c| !c.is_ascii()).count();
        bad += usize::from(!chunk.invalid().is_empty());
    }
    good > 3 * bad
}

/// Whether the bytes are English text with a few that are not. In UTF-16,
/// Japanese punctuation and line breaks have control characters among theirs.
fn damaged_ascii(bytes: &[u8]) -> bool {
    let ascii = bytes.iter().filter(|b| b.is_ascii()).count();
    ascii > 3 * (bytes.len() - ascii) && bytes.iter().all(|b| !b.is_ascii_control() || matches!(b, b'\t' | b'\n' | b'\r'))
}

/// Shift_JIS text has no zero bytes and decodes without an error. UTF-16 text
/// has a zero byte in every line break, and most of its kana are not valid
/// Shift_JIS. What is neither is a damaged file of one of them: every two bytes
/// of Shift_JIS read as UTF-16 make some kanji, so only a fair share of other
/// characters shows that it is UTF-16.
fn without_bom(bytes: &[u8]) -> (String, Encoding) {
    let sjis = encoding_rs::SHIFT_JIS;
    if !bytes.contains(&0)
        && let Some(s) = sjis.decode_without_bom_handling_and_without_replacement(bytes)
    {
        return (s.into_owned(), Encoding::ShiftJis);
    }
    if damaged_ascii(bytes) {
        return (String::from_utf8_lossy(bytes).into_owned(), Encoding::Utf8);
    }
    [(encoding_rs::UTF_16LE, Encoding::Utf16Le), (encoding_rs::UTF_16BE, Encoding::Utf16Be)]
        .into_iter()
        .filter_map(|(codec, e)| {
            let s = codec.decode_without_bom_handling_and_without_replacement(bytes)?;
            Some((share_besides_kanji(&s), s, e))
        })
        .filter(|(share, ..)| *share >= 0.2)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, s, e)| (s.into_owned(), e))
        .unwrap_or_else(|| (sjis.decode_without_bom_handling(bytes).0.into_owned(), Encoding::ShiftJis))
}

/// How much of `s` is what Japanese prose has between its kanji: kana,
/// punctuation, line breaks and ASCII.
fn share_besides_kanji(s: &str) -> f32 {
    let (mut found, mut all) = (0usize, 0usize);
    for c in s.chars() {
        all += 1;
        if is_kana(c)
            || matches!(c, ' '..='~' | '\n' | '\r' | '\t' | '\u{3000}'..='\u{303F}' | '\u{FF00}'..='\u{FFEF}' | '…' | '―' | '‥')
        {
            found += 1;
        }
    }
    if all == 0 { 0.0 } else { found as f32 / all as f32 }
}

/// Whether import reads a file: one named `.txt`, in any case.
pub fn is_text_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt"))
}

pub fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// A file chosen for import, as read from disk.
pub struct TextFile {
    pub name: String,
    /// The title of its first document: the name without its extension.
    pub title: String,
    /// Its text, decoded, and how; or why it could not be read.
    pub read: Result<(String, Encoding), String>,
}

pub fn read_file(path: &Path) -> TextFile {
    TextFile {
        name: file_name(path),
        title: path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        read: std::fs::read(path).map(|bytes| decode(&bytes)).map_err(|e| e.to_string()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Imported {
    pub title: String,
    pub doc: Document,
}

/// Reads decoded text into documents. The first takes
/// `title`, the file name; with a separator, each matching line titles the
/// document that follows it, and an empty part before the first is dropped.
/// A separator line with no letters or digits, such as `＊＊＊`, gives no
/// title: its document is numbered after the file, as a split names one,
/// and is dropped when empty. Blank lines next to a separator
/// belong to neither document.
pub fn read(text: &str, title: &str, o: &Options) -> Vec<Imported> {
    struct Part<'a> {
        title: Option<String>,
        after_separator: bool,
        lines: Vec<&'a str>,
    }
    let mut parts = vec![Part { title: Some(title.to_string()), after_separator: false, lines: Vec::new() }];
    for line in text.split('\n') {
        if let Some(sep) = &o.separator
            && sep.is_match(line)
        {
            let t = line.trim();
            let title = t.chars().any(char::is_alphanumeric).then(|| t.to_string());
            parts.push(Part { title, after_separator: true, lines: Vec::new() });
            continue;
        }
        if let Some(last) = parts.last_mut() {
            last.lines.push(line);
        }
    }
    let blank = |lines: &[&str]| lines.iter().all(|l| l.trim().is_empty());
    if parts.len() > 1 && blank(&parts[0].lines) {
        parts.remove(0);
    }
    parts.retain(|p| p.title.is_some() || !blank(&p.lines));
    if parts.is_empty() {
        parts.push(Part { title: Some(title.to_string()), after_separator: false, lines: vec![""] });
    }
    parts
        .into_iter()
        .enumerate()
        .map(|(n, mut part)| {
            while part.lines.len() > 1 && part.lines.last().is_some_and(|l| l.is_empty()) {
                part.lines.pop();
            }
            if part.after_separator {
                let lead = part.lines.iter().take_while(|l| l.is_empty()).count().min(part.lines.len().saturating_sub(1));
                part.lines.drain(..lead);
            }
            let paras = part.lines.iter().map(|l| read_line(l, o)).collect();
            let title = part.title.unwrap_or_else(|| format_numbered_title(&o.numbered_title, title, n + 1));
            Imported { title, doc: Document::from_paragraphs(paras) }
        })
        .collect()
}

fn format_numbered_title(template: &str, title: &str, n: usize) -> String {
    util::fill(template, &[("{title}", title), ("{n}", &n.to_string())])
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

/// Reads one line in 小説家になろう's notation: `｜base《ruby》`
/// and `｜base(ruby)`; bar-less `《》` after kanji only around kana;
/// kana in parentheses directly after kanji; a bar before an opening
/// parenthesis or `《` is an escape, as the Narou profile writes them.
pub fn read_narou(line: &str) -> Paragraph {
    let chars: Vec<char> = line.chars().collect();
    let mut text = String::new();
    let mut spans: Vec<Span> = Vec::new();
    let mut kanji_from: Option<usize> = None;
    let mut i = 0;
    let ruby_at = |open: usize| -> Option<(String, usize)> {
        let o = chars[open];
        let close = closing(o);
        let end = (open + 1..chars.len()).find(|&j| chars[j] == close || matches!(chars[j], '《' | '》'))?;
        (chars[end] == close).then_some(())?;
        let ruby: String = chars[open + 1..end].iter().collect();
        (!ruby.is_empty() && crate::doc::valid_ruby_text(&ruby)).then_some((ruby, end + 1))
    };
    while i < chars.len() {
        let c = chars[i];
        if BARS.contains(&c) {
            if chars.get(i + 1).is_some_and(|&n| is_open_paren(n) || n == '《') {
                text.push(chars[i + 1]);
                kanji_from = None;
                i += 2;
                continue;
            }
            let explicit = |opens: fn(char) -> bool| {
                let end = (i + 1..chars.len())
                    .find(|&j| opens(chars[j]) || !crate::doc::allowed_in_ruby_base(chars[j]))?;
                (end > i + 1 && opens(chars[end])).then_some(())?;
                ruby_at(end).map(|(ruby, next)| (end, ruby, next))
            };
            if let Some((open, ruby, next)) = explicit(|c| c == '《').or_else(|| explicit(is_open_paren)) {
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

    /// Two bytes of Shift_JIS nearly always make a kanji in UTF-16, so the
    /// misreading looks like text too.
    #[test]
    fn shift_jis_is_not_taken_for_utf16() {
        for s in [
            "\u{3000}吾輩は猫である。名前はまだ無い。",
            "――はい♪\r\n",
            "※作中の表記は①、②の順です。\r\n\r\n\u{3000}雨。\r\n",
            "「ええ」\r\n",
            "0,0,0,0,0,0,0,0,0,0,雨",
        ] {
            let (sjis, _, lossy) = encoding_rs::SHIFT_JIS.encode(s);
            assert!(!lossy);
            assert_eq!(decode(&sjis), (s.replace("\r\n", "\n"), Encoding::ShiftJis));
        }
        // One damaged byte, or a zero byte, does not make it another encoding.
        let (sjis, _, _) = encoding_rs::SHIFT_JIS.encode("\u{3000}吾輩は猫である。\r\n名前はまだ無い。\r\n");
        for broken in [&[0xFF, 0xFD][..], &[0, 0][..]] {
            let (text, enc) = decode(&[&sjis, broken].concat());
            assert_eq!(enc, Encoding::ShiftJis);
            assert!(text.starts_with("\u{3000}吾輩は猫である。\n名前はまだ無い。\n"));
        }
    }

    /// Cut in the middle of a character, UTF-8 can be valid Shift_JIS.
    #[test]
    fn damaged_utf8_is_not_taken_for_shift_jis() {
        let whole = "あああああ";
        let cut = &whole.as_bytes()[..whole.len() - 1];
        assert!(encoding_rs::SHIFT_JIS.decode_without_bom_handling_and_without_replacement(cut).is_some());
        assert_eq!(decode(cut), ("ああああ\u{FFFD}".into(), Encoding::Utf8));
        assert_eq!(decode(b"abc\xffdef\n"), ("abc\u{FFFD}def\n".into(), Encoding::Utf8));
    }

    #[test]
    fn utf16_needs_no_byte_order_mark() {
        for s in ["吾輩は猫である。", "東京都千代田区霞が関一丁目\r\n第一章\r\n雨\r\n", "Chapter 1\r\n雨。"] {
            let le: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
            let be: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
            let want = s.replace("\r\n", "\n");
            assert_eq!(decode(&le), (want.clone(), Encoding::Utf16Le));
            assert_eq!(decode(&be), (want, Encoding::Utf16Be));
        }
    }

    #[test]
    fn narou_notation() {
        assert_eq!(narou("｜東京《とうきょう》"), "｜東京《とうきょう》");
        assert_eq!(narou("|東京(とうきょう)へ"), "｜東京《とうきょう》へ");
        assert_eq!(narou("漢字《かんじ》"), "｜漢字《かんじ》");
        assert_eq!(narou("漢字《注釈1》"), notation::write_paragraph(&Paragraph::new("漢字《注釈1》")));
        assert_eq!(narou("今日（きょう）は"), "｜今日《きょう》は");
        assert_eq!(narou("今日(注)は"), "今日(注)は");
        assert_eq!(narou("今日|(きょう)"), "今日(きょう)");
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

    fn titles(docs: &[Imported]) -> Vec<&str> {
        docs.iter().map(|d| d.title.as_str()).collect()
    }

    #[test]
    fn split_choices() {
        let split = |split, pattern: &str| Choice { split, pattern: pattern.into(), ..Choice::default() }.options();
        assert!(split(Split::Never, "").unwrap().separator.is_none());
        let episodes = split(Split::Episodes, "").unwrap().separator.unwrap();
        for l in ["第一話", "第12話　旅立ち", "第１２話「再会」", "　第三話"] {
            assert!(episodes.is_match(l), "{l}");
        }
        for l in ["第三者の話", "次第に話す", "一話", "第話"] {
            assert!(!episodes.is_match(l), "{l}");
        }
        let stars = split(Split::Asterisks, "").unwrap().separator.unwrap();
        for l in ["＊＊＊", "＊　＊　＊", "***", " ＊ "] {
            assert!(stars.is_match(l), "{l}");
        }
        for l in ["＊注意", "", "　"] {
            assert!(!stars.is_match(l), "{l}");
        }
        assert_eq!(split(Split::Pattern, "").unwrap_err(), PatternError::Empty);
        let indented = split(Split::Pattern, "^　").unwrap().separator.unwrap();
        assert!(indented.is_match("　一") && !indented.is_match("一"));
        assert_eq!(split(Split::Pattern, "第(").unwrap_err(), PatternError::Invalid);
        assert!(split(Split::Pattern, "^◆").unwrap().separator.unwrap().is_match("◆一"));
        let c = Choice { split: Split::Never, pattern: "第(".into(), ..Choice::default() };
        assert!(c.options().is_ok());
    }

    #[test]
    fn symbol_separators_number_their_documents() {
        let o = Choice { split: Split::Asterisks, ..Choice::default() }.options().unwrap();
        let docs = read("一\n\n＊＊＊\n\n二\n\n＊＊＊\n\n三\n＊＊＊\n", "話", &o);
        assert_eq!(titles(&docs), ["話", "話 2", "話 3"]);
        assert_eq!(docs.iter().map(|d| d.doc.plain_text()).collect::<Vec<_>>(), ["一", "二", "三"]);
        assert_eq!(titles(&read("＊＊＊\n一\n＊＊＊\n二", "話", &o)), ["話 1", "話 2"]);
        let custom = Options { numbered_title: "{title}（{n}）".into(), ..o.clone() };
        assert_eq!(titles(&read("＊＊＊\n一\n＊＊＊\n二", "話{n}", &custom)), ["話{n}（1）", "話{n}（2）"]);
        assert_eq!(titles(&read("＊＊＊\n", "話", &o)), ["話"]);
        let o = Choice { split: Split::Episodes, ..Choice::default() }.options().unwrap();
        let docs = read("第一話　始まり\n\n本文\n\n第二話\n", "f", &o);
        assert_eq!(titles(&docs), ["第一話　始まり", "第二話"]);
        assert_eq!(docs[0].doc.plain_text(), "本文");
        assert!(docs[1].doc.is_empty());
    }

    #[test]
    fn narou_export_comes_back() {
        use crate::export::{ExportOptions, Profile, convert_paragraph};
        let doc = notation::read_document(
            "　｜東京《とうきょう》へ行く。\n《《大事》》な話だ。\n漢字（かんじ）と書く。\n記号《》と｜《注》。\n｜主人公（仮）《ヒーロー》",
        );
        let o = Options { source: Source::Narou, ..Options::default() };
        for p in doc.paragraphs() {
            let line = convert_paragraph(p, Profile::Narou, &ExportOptions::default());
            assert_eq!(&read_line(&line, &o), &**p, "{line}");
        }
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
