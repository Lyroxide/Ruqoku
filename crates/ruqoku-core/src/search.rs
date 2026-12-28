//! Find, replace and project search.
//!
//! Search runs over the base text, so a word matches even where
//! part of it carries ruby. Literals match width and kana variants in
//! place where possible. Otherwise a normalised shadow maps matches back
//! to the original bytes.
//! Every query, literal or not, is compiled for the `regex` crate,
//! whose engine runs in linear time.

use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::ControlFlow::{Break, Continue};
use std::ops::{ControlFlow, Range};
use std::sync::OnceLock;

use regex::{Regex, RegexBuilder};
use regex_syntax::ast::{self, Ast, ClassSetItem, Literal, Visitor};

use crate::assists::AssistState;
use crate::doc::{Document, Paragraph, Pos, SpanKind};
use crate::edit::{self, Change, InsertMode};
use crate::notation;
use crate::project::{
    BodyData, BodyFile, ItemId, ItemKind, PageSource, PageTextCache, PlainFile, Project, ReadError, Replacement, Text,
    TextKind,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryOptions {
    /// Latin letters match only in the same case.
    pub match_case: bool,
    /// Full-width and half-width forms match each other.
    pub fold_width: bool,
    /// Hiragana and katakana match each other.
    pub fold_kana: bool,
    pub regex: bool,
    /// Ruby text is searched too; such matches are never replaced.
    pub include_ruby: bool,
}

impl Default for QueryOptions {
    fn default() -> Self {
        QueryOptions {
            match_case: false,
            fold_width: true,
            fold_kana: false,
            regex: false,
            include_ruby: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    pub opts: QueryOptions,
}

impl Query {
    pub fn new(text: &str) -> Query {
        Query { text: text.to_string(), ..Query::default() }
    }

    /// Raw text, not a search field with backslash escapes.
    pub fn literal(text: &str) -> Query {
        Query { text: encode_breaks(text), ..Query::default() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum QueryError {
    #[error("the search text is empty")]
    Empty,
    #[error("invalid regular expression: {0}")]
    Invalid(String),
}

#[derive(Clone, Debug)]
pub struct Matcher {
    re: Regex,
    required: Option<SavedFilter>,
    multiline: bool,
    regex: bool,
    folding: Folding,
    include_ruby: bool,
}

#[derive(Clone, Copy, Debug)]
enum Folding {
    None,
    Voicing,
    Full { width: bool, kana: bool },
}

impl Folding {
    fn for_text(self, text: &str) -> (bool, bool) {
        match self {
            Self::None => (false, false),
            Self::Voicing => {
                let compose = has_combining_mark(text) || text.contains('ﾞ') || text.contains('ﾟ');
                (compose, false)
            }
            Self::Full { width, kana } => (width, kana),
        }
    }
}

/// The characters an excerpt keeps either side of a match.
pub const CONTEXT: usize = 20;

pub(crate) struct Shadow<'a> {
    pub(crate) text: Cow<'a, str>,
    // (folded end, original end) only where a character shrank. Regex
    // offsets are UTF-8 boundaries, so the intervening bytes map 1:1.
    shifts: Vec<(usize, usize)>,
}

pub(crate) fn has_combining_mark(s: &str) -> bool {
    s.contains('\u{3099}') || s.contains('\u{309a}')
}

impl<'a> Shadow<'a> {
    pub(crate) fn new(s: &'a str, width: bool, kana: bool) -> Self {
        let mut shifts = Vec::new();
        let text = Self::fold(s, width, kana, |a, b| shifts.push((a, b)));
        Self { text, shifts }
    }

    fn fold(s: &'a str, width: bool, kana: bool, mut shift: impl FnMut(usize, usize)) -> Cow<'a, str> {
        if !width && !kana || s.is_ascii() {
            return Cow::Borrowed(s);
        }
        // Width variants except the ideographic space start with EF. Decomposed kana can also shrink.
        if !kana && memchr::memchr(0xef, s.as_bytes()).is_none() && !s.contains('\u{3000}') && !has_combining_mark(s) {
            return Cow::Borrowed(s);
        }
        let mut text = String::new();
        let mut copied = 0;
        let mut chars = s.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            let mut end = i + c.len_utf8();
            let mut out = c;
            if width {
                out = fold_width(c);
                if let Some(&(j, next)) = chars.peek()
                    && let Some(v) = voiced(out, next)
                {
                    out = v;
                    end = j + next.len_utf8();
                    chars.next();
                }
            }
            if kana {
                out = fold_kana(out);
            }
            if c == out {
                continue;
            }
            if copied == 0 {
                text.reserve(s.len());
            }
            text.push_str(&s[copied..i]);
            text.push(out);
            copied = end;
            if end - i != out.len_utf8() {
                shift(text.len(), end);
            }
        }
        if copied == 0 {
            return Cow::Borrowed(s);
        }
        text.push_str(&s[copied..]);
        Cow::Owned(text)
    }

    pub(crate) fn fold_text_only(s: &str, width: bool, kana: bool) -> String {
        Shadow::fold(s, width, kana, |_, _| {}).into_owned()
    }

    fn delta(&self, count: usize) -> usize {
        if count == 0 { 0 } else { self.shifts[count - 1].1 - self.shifts[count - 1].0 }
    }

    fn folded_offset(&self, offset: usize) -> usize {
        offset - self.delta(self.shifts.partition_point(|&(_, original)| original <= offset))
    }

    pub(crate) fn original(&self, r: Range<usize>) -> Range<usize> {
        let offset = |i| i + self.delta(self.shifts.partition_point(|&(folded, _)| folded <= i));
        offset(r.start)..offset(r.end)
    }
}

pub(crate) fn fold_width(c: char) -> char {
    match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFF01 + 0x21).unwrap_or(c),
        '\u{3000}' => ' ',
        '｟' => '⦅',
        '｠' => '⦆',
        '\u{FF61}'..='\u{FF9F}' => HALF_KANA[(c as u32 - 0xFF61) as usize],
        _ => c,
    }
}

const HALF_KANA: [char; 63] = [
    '。', '「', '」', '、', '・', 'ヲ', 'ァ', 'ィ', 'ゥ', 'ェ', 'ォ', 'ャ', 'ュ', 'ョ', 'ッ', 'ー', 'ア', 'イ', 'ウ', 'エ', 'オ', 'カ',
    'キ', 'ク', 'ケ', 'コ', 'サ', 'シ', 'ス', 'セ', 'ソ', 'タ', 'チ', 'ツ', 'テ', 'ト', 'ナ', 'ニ', 'ヌ', 'ネ', 'ノ', 'ハ', 'ヒ', 'フ',
    'ヘ', 'ホ', 'マ', 'ミ', 'ム', 'メ', 'モ', 'ヤ', 'ユ', 'ヨ', 'ラ', 'リ', 'ル', 'レ', 'ロ', 'ワ', 'ン', '\u{3099}', '\u{309A}',
];

pub(crate) fn voiced(base: char, mark: char) -> Option<char> {
    match mark {
        'ﾞ' | 'ﾟ' | '\u{3099}' | '\u{309a}' => {
            icu_normalizer::properties::CanonicalCompositionBorrowed::new().compose(base, fold_width(mark))
        }
        _ => None,
    }
}

pub fn fold_kana(c: char) -> char {
    match c {
        '\u{30A1}'..='\u{30F6}' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
        _ => c,
    }
}

struct Pattern<'a> {
    query: &'a Query,
    out: String,
    consumed: usize,
    previous: Option<(char, usize)>,
}

impl Pattern<'_> {
    fn literal(&mut self, lit: &Literal, pair: bool) {
        let opts = self.query.opts;
        let (start, end) = (lit.span.start.offset, lit.span.end.offset);
        self.out.push_str(&self.query.text[self.consumed..start]);
        let mut c = lit.c;
        if opts.fold_width {
            c = fold_width(c);
            if pair
                && start == self.consumed
                && let Some((base, at)) = self.previous
                && let Some(composed) = voiced(base, c)
            {
                self.out.truncate(at);
                c = composed;
            }
        }
        self.previous = pair.then_some((c, self.out.len()));
        self.consumed = end;
        if opts.fold_kana {
            c = fold_kana(c);
        }
        if c == lit.c {
            self.out.push_str(&self.query.text[start..end]);
        } else if c.is_ascii() {
            use std::fmt::Write;
            write!(self.out, "\\x{:02x}", c as u8).unwrap();
        } else {
            self.out.push(c);
        }
    }
}

impl Visitor for Pattern<'_> {
    type Output = String;
    type Err = std::convert::Infallible;

    fn visit_pre(&mut self, node: &Ast) -> Result<(), Self::Err> {
        if let Ast::Literal(lit) = node {
            self.literal(lit, true);
        }
        Ok(())
    }

    fn visit_class_set_item_pre(&mut self, item: &ClassSetItem) -> Result<(), Self::Err> {
        match item {
            ClassSetItem::Literal(lit) => self.literal(lit, false),
            ClassSetItem::Range(r) if self.query.opts.fold_width && r.start.c >= '｟' && r.end.c <= 'ﾟ' => {
                // Half-width kana are not in the order of their full-width forms.
                self.out.push_str(&self.query.text[self.consumed..r.start.span.start.offset]);
                for c in (r.start.c..=r.end.c).map(fold_width) {
                    self.out.push(if self.query.opts.fold_kana { fold_kana(c) } else { c });
                }
                self.consumed = r.end.span.end.offset;
                self.previous = None;
            }
            ClassSetItem::Range(r) => {
                self.literal(&r.start, false);
                self.literal(&r.end, false);
            }
            _ => {}
        }
        Ok(())
    }

    fn finish(mut self) -> Result<String, Self::Err> {
        self.out.push_str(&self.query.text[self.consumed..]);
        Ok(self.out)
    }
}

fn regex_pattern(query: &Query) -> Result<String, QueryError> {
    let parsed = ast::parse::Parser::new().parse(&query.text).map_err(|e| QueryError::Invalid(e.to_string()))?;
    let fold = Pattern { query, out: String::with_capacity(query.text.len()), consumed: 0, previous: None };
    Ok(ast::visit(&parsed, fold).unwrap())
}

fn width_variant(c: char, match_case: bool) -> Option<char> {
    match c {
        ' ' => Some('　'),
        '⦅' => Some('｟'),
        '⦆' => Some('｠'),
        '!'..='~' => char::from_u32(c as u32 - 0x21 + 0xff01),
        'K' if !match_case => Some('Ｋ'),
        'ſ' if !match_case => Some('Ｓ'),
        '\u{3001}'..='\u{30ff}' => {
            let i = HALF_KANA.iter().position(|&k| k == c)?;
            char::from_u32(0xff61 + i as u32)
        }
        _ => None,
    }
}

// Fold the query once, not every paragraph. Single-character equivalents
// can match in place. Paired voicing marks still need to be composed so
// neither half of ｶﾞ matches on its own.
fn literal_pattern(folded: &str, opts: QueryOptions) -> (String, Folding) {
    let mut pattern = String::with_capacity(folded.len());
    let mut folding = Folding::None;
    for c in folded.chars() {
        let kana = opts.fold_kana && ('\u{3041}'..='\u{3096}').contains(&c);
        let k = if kana { char::from_u32(c as u32 + 0x60).unwrap() } else { c };
        if opts.fold_width
            && (is_voiced_composed_kana(k) || matches!(k, 'ウ' | 'カ'..='ド' | 'ハ'..='ポ' | 'ワ'..='ヲ'))
        {
            folding = Folding::Voicing;
        }
        let other = if opts.fold_width { width_variant(k, opts.match_case) } else { None };
        let class = kana || other.is_some();
        if class {
            pattern.push('[');
        }
        if c.is_ascii_punctuation() {
            pattern.push_str(&regex::escape(&c.to_string()));
        } else {
            pattern.push(c);
        }
        if kana {
            pattern.push(k);
        }
        pattern.extend(other);
        if class {
            pattern.push(']');
        }
    }
    (pattern, folding)
}

#[derive(Clone, Debug)]
struct ThreeByteForms {
    forms: [[u8; 3]; 3],
    len: usize,
}

impl ThreeByteForms {
    fn from_chars(chars: &[char]) -> Option<Self> {
        let mut forms = [[0u8; 3]; 3];
        for (i, &c) in chars.iter().enumerate() {
            if c.len_utf8() != 3 {
                return None;
            }
            c.encode_utf8(&mut forms[i]);
        }
        Some(ThreeByteForms { forms, len: chars.len() })
    }

    #[inline]
    fn matches_ending_at(&self, bytes: &[u8], pos: usize) -> bool {
        if pos < 2 {
            return false;
        }
        let slice = [bytes[pos - 2], bytes[pos - 1], bytes[pos]];
        self.forms[..self.len].contains(&slice)
    }

    #[inline]
    fn matches_at(&self, bytes: &[u8]) -> bool {
        bytes.len() >= 3 && self.forms[..self.len].contains(&[bytes[0], bytes[1], bytes[2]])
    }
}

#[derive(Clone, Debug)]
struct AsciiForms {
    a1: u8,
    a2: u8,
    fw: Option<[[u8; 3]; 2]>,
}

impl AsciiForms {
    fn new(c: char, opts: QueryOptions) -> Option<Self> {
        if !c.is_ascii_alphanumeric() {
            return None;
        }
        let lower = c.to_ascii_lowercase();
        let upper = c.to_ascii_uppercase();
        if !opts.match_case && matches!(lower, 'k' | 's') {
            // Kelvin sign (U+212A) and long s (U+017F) fold onto k/s under Unicode case folding.
            return None;
        }
        let (a1, a2) = if opts.match_case { (c as u8, c as u8) } else { (lower as u8, upper as u8) };
        let fw = opts.fold_width.then(|| {
            [a1, a2].map(|a| {
                let mut bytes = [0; 3];
                width_variant(a as char, opts.match_case).unwrap().encode_utf8(&mut bytes);
                bytes
            })
        });
        Some(AsciiForms { a1, a2, fw })
    }

    #[inline]
    fn matches_at(&self, bytes: &[u8]) -> Option<usize> {
        let &b = bytes.first()?;
        if b == self.a1 || b == self.a2 {
            return Some(1);
        }
        if b == 0xEF && bytes.len() >= 3 {
            let s = [bytes[0], bytes[1], bytes[2]];
            if self.fw.is_some_and(|fw| fw.contains(&s)) {
                return Some(3);
            }
        }
        None
    }
}

#[derive(Clone, Debug)]
enum FastNext {
    Any,
    ThreeByte(ThreeByteForms),
    Ascii(AsciiForms),
}

#[inline]
fn starts_with_notation(rest: &[u8]) -> bool {
    let starts = |mark: &str| rest.starts_with(mark.as_bytes());
    starts("|") || starts("｜") || starts("《") || starts("》")
}

impl FastNext {
    #[inline]
    fn matches_at(&self, rest: &[u8]) -> bool {
        if starts_with_notation(rest) {
            return true;
        }
        match self {
            FastNext::Any => true,
            FastNext::ThreeByte(t) => t.matches_at(rest),
            FastNext::Ascii(a) => a.matches_at(rest).is_some(),
        }
    }
}

#[derive(Clone, Debug)]
enum FastScan {
    ThreeByte { first: ThreeByteForms, next: FastNext },
    Ascii { first: AsciiForms, next: FastNext },
    Regex(regex::bytes::Regex),
}

impl FastScan {
    fn find(&self, bytes: &[u8]) -> Option<usize> {
        match self {
            FastScan::ThreeByte { first, next } => {
                let mut from = 0;
                while let Some(rel) = memchr::memchr(first.forms[0][2], &bytes[from..]) {
                    let pos = from + rel;
                    if first.matches_ending_at(bytes, pos)
                        && next.matches_at(&bytes[pos + 1..])
                    {
                        return Some(pos - 2);
                    }
                    from = pos + 1;
                }
                None
            }
            FastScan::Ascii { first, next } => {
                let mut from = 0;
                loop {
                    let slice = &bytes[from..];
                    let rel = if first.fw.is_some() {
                        if first.a1 == first.a2 {
                            memchr::memchr2(first.a1, 0xEF, slice)
                        } else {
                            memchr::memchr3(first.a1, first.a2, 0xEF, slice)
                        }
                    } else if first.a1 == first.a2 {
                        memchr::memchr(first.a1, slice)
                    } else {
                        memchr::memchr2(first.a1, first.a2, slice)
                    }?;
                    let pos = from + rel;
                    if let Some(len) = first.matches_at(&bytes[pos..])
                        && next.matches_at(&bytes[pos + len..])
                    {
                        return Some(pos);
                    }
                    from = pos + 1;
                }
            }
            FastScan::Regex(re) => re.find(bytes).map(|m| m.start()),
        }
    }
}

fn is_voiced_composed_kana(c: char) -> bool {
    let k = if ('\u{3041}'..='\u{3096}').contains(&c) { char::from_u32(c as u32 + 0x60).unwrap() } else { c };
    "\u{3099}\u{309a}ゞヾヴガギグゲゴザジズゼゾダヂヅデドバビブベボパピプペポヷヸヹヺ".contains(k)
}

fn three_byte_forms_for(c: char, opts: QueryOptions) -> Option<ThreeByteForms> {
    if opts.fold_width && is_voiced_composed_kana(c) {
        return None;
    }
    let mut forms = Vec::with_capacity(3);
    forms.push(c);
    let kana = opts.fold_kana && ('\u{3041}'..='\u{3096}').contains(&c);
    let k = if kana { char::from_u32(c as u32 + 0x60).unwrap() } else { c };
    if kana {
        forms.push(k);
    }
    if opts.fold_width
        && let Some(other) = width_variant(k, opts.match_case)
    {
        forms.push(other);
    }
    ThreeByteForms::from_chars(&forms)
}

// Ruby and emphasis can interrupt a literal anywhere in the saved file.
// One character must still be present, in some form. Prefer a kanji to
// a more common kana, and never require a lossy UTF-8 replacement character.
#[derive(Clone, Debug)]
struct SavedFilter {
    first: char,
    next: Option<char>,
    opts: QueryOptions,
    scanner: OnceLock<FastScan>,
}

impl SavedFilter {
    fn new(folded: &str, opts: QueryOptions) -> Option<Self> {
        let chars: Vec<char> = folded.chars().collect();
        let at = chars
            .iter()
            .copied()
            .position(crate::text::is_kanji)
            .or_else(|| {
                chars.iter().copied().position(|c| {
                    c.is_ascii_alphanumeric()
                        || (crate::text::is_kana(c) && !(opts.fold_width && is_voiced_composed_kana(c)))
                })
            })
            .or_else(|| chars.iter().copied().position(crate::text::is_kana))?;
        let first = chars[at];
        let next = chars.get(at + 1).copied().filter(|&c| {
            if first.is_ascii_alphanumeric() {
                c.is_ascii_alphanumeric()
            } else {
                crate::text::is_kana(c) || crate::text::is_kanji(c)
            }
        });
        Some(Self { first, next, opts, scanner: OnceLock::new() })
    }

    fn scan(&self) -> &FastScan {
        self.scanner
            .get_or_init(|| {
                let next_fast = match self.next {
                    Some(n) if n.is_ascii_alphanumeric() => {
                        AsciiForms::new(n, self.opts).map_or(FastNext::Any, FastNext::Ascii)
                    }
                    Some(n) => three_byte_forms_for(n, self.opts).map_or(FastNext::Any, FastNext::ThreeByte),
                    None => FastNext::Any,
                };
                if let Some(ascii) = AsciiForms::new(self.first, self.opts) {
                    return FastScan::Ascii { first: ascii, next: next_fast };
                }
                if let Some(three) = three_byte_forms_for(self.first, self.opts)
                    && three.forms[..three.len].iter().all(|f| f[2] == three.forms[0][2])
                {
                    return FastScan::ThreeByte { first: three, next: next_fast };
                }
                let (mut pattern, folding) = literal_pattern(self.first.encode_utf8(&mut [0; 4]), self.opts);
                if matches!(folding, Folding::Voicing) && is_voiced_composed_kana(self.first) {
                    // A composed character can also come from a pair such as ｶﾞ.
                    pattern.push_str("|[ﾞﾟ\u{3099}\u{309a}]");
                }
                // For two kana the second either follows directly or notation
                // intervenes. A voiced pair may start differently, so skip it.
                if let Some(next) = self.next {
                    let (second, folding) = literal_pattern(next.encode_utf8(&mut [0; 4]), self.opts);
                    if matches!(folding, Folding::None) {
                        pattern = format!("(?:{pattern})(?:{second}|[|｜《》])");
                    }
                }
                FastScan::Regex(regex::bytes::RegexBuilder::new(&pattern)
                    .case_insensitive(!self.opts.match_case)
                    .build()
                    .expect("a pattern of at most two escaped characters"))
            })
    }
}

/// All matches in a paragraph (or a whole field for multiline search)
/// share the same offset map, including when expanding capture groups.
struct Subject<'a> {
    matcher: &'a Matcher,
    text: &'a str,
    shadow: Shadow<'a>,
}

impl Subject<'_> {
    fn ranges(&self) -> impl Iterator<Item = Range<usize>> {
        self.whole_matches().filter(|r| !r.is_empty())
    }

    fn whole_matches(&self) -> impl Iterator<Item = Range<usize>> {
        let mut bounds = crate::text::Boundaries::new(self.text);
        self.matcher
            .re
            .find_iter(&self.shadow.text)
            .map(|m| self.shadow.original(m.range()))
            .filter(move |r| r.is_empty() || (bounds.contains(r.start) && bounds.contains(r.end)))
    }

    fn replacement<'t>(&self, range: Range<usize>, template: &'t str) -> Expansion<'t> {
        let mut out = Expansion { text: Cow::Borrowed(template), copies: Vec::new() };
        if !self.matcher.regex || !template.contains('$') {
            return out;
        }
        let at = self.shadow.folded_offset(range.start);
        let Some(caps) = self.matcher.re.captures_at(&self.shadow.text, at) else { return out };
        out.text = Cow::Owned(expand_template(template, |name, to| {
            let m = match name.parse::<usize>() {
                Ok(n) => caps.get(n),
                Err(_) => caps.name(name),
            };
            let Some(m) = m.filter(|m| !m.is_empty()) else { return "" };
            let original = self.shadow.original(m.range());
            let from = original.start - range.start..original.end - range.start;
            if let Some(last) = out.copies.last_mut()
                && last.in_match.end == from.start
                && last.replacement_offset + last.in_match.len() == to
            {
                last.in_match.end = from.end;
            } else {
                out.copies.push(CopyRange { in_match: from, replacement_offset: to });
            }
            &self.text[original]
        }));
        out
    }
}

struct Expansion<'t> {
    text: Cow<'t, str>,
    copies: Vec<CopyRange>,
}

struct CopyRange {
    in_match: Range<usize>,
    replacement_offset: usize,
}

struct BodyEdit {
    range: Range<Pos>,
    copies: Vec<CopyRange>,
}

impl BodyEdit {
    fn fragment(&self, d: &Document, with: &str) -> Vec<Paragraph> {
        let mut frag: Vec<_> = with.split('\n').map(Paragraph::new).collect();
        if self.copies.is_empty() {
            return frag;
        }
        let lines = Lines::new(with);
        for copy in &self.copies {
            let mut offset = self.range.start.off;
            let mut to = lines.pos(copy.replacement_offset);
            let mut from = copy.in_match.start;
            let mut len = copy.in_match.len();
            for i in self.range.start.para..=self.range.end.para {
                let p = d.para(i);
                let available = p.len() - offset;
                if from <= available {
                    let n = len.min(available - from);
                    if !p.spans.is_empty() {
                        for mut span in p.slice(offset + from..offset + from + n).spans {
                            span.start += to.off;
                            span.end += to.off;
                            frag[to.para].spans.push(span);
                        }
                    }
                    if n == len {
                        break;
                    }
                    len -= n + 1;
                    to = Pos::new(to.para + 1, 0);
                    from = 0;
                } else {
                    from -= available + 1;
                }
                offset = 0;
            }
        }
        frag
    }

    fn apply(&self, d: &mut Document, with: &str) -> edit::Edit {
        let frag = self.fragment(d, with);
        edit::replace_at(d, self.range.clone(), &frag, InsertMode::Paste)
    }
}

/// A literal filter for Cards and Outline. Only the item's own planning
/// fields count, not the body excerpt shown when its synopsis is blank.
pub struct BoardFilter(Option<Matcher>);

impl BoardFilter {
    pub fn new(query: &str) -> Option<Self> {
        let query = query.trim();
        // Even a literal can exceed the matcher's size limit. In that case
        // show no matches, rather than making every item actionable again.
        (!query.is_empty()).then(|| Self(Matcher::new(&Query::literal(query)).ok()))
    }

    pub fn matches(&self, p: &Project, id: &ItemId, synopsis: Option<&str>, lang: crate::i18n::Lang) -> bool {
        let (Some(m), Some(item)) = (&self.0, p.item(id)) else { return false };
        let manifest = p.manifest();
        m.is_match(&crate::project::display_title(item, lang))
            || synopsis.is_some_and(|s| m.is_match(s))
            || item.label.as_deref().and_then(|id| manifest.label(id)).is_some_and(|l| m.is_match(&l.name))
            || item.status.as_deref().and_then(|id| manifest.status(id)).is_some_and(|s| m.is_match(&s.name))
            || item.keywords.iter().filter_map(|id| manifest.keyword(id)).any(|k| m.is_match(&k.name))
            || item.custom.keys().filter_map(|id| manifest.custom_field(id))
                .filter_map(|field| item.custom_value_text(field)).any(|v| m.is_match(&v))
    }
}

impl Matcher {
    pub fn new(q: &Query) -> Result<Matcher, QueryError> {
        if q.text.is_empty() {
            return Err(QueryError::Empty);
        }
        let o = q.opts;
        let full = Folding::Full { width: o.fold_width, kana: o.fold_kana };
        let mut required = None;
        // A regex like ^\s+ must not consume paragraph breaks unless the
        // writer opted in. Inspect escapes without rewriting the pattern.
        let text = decode_breaks(&q.text);
        let multiline = text.contains('\n');
        let compile = |pattern: &str| {
            RegexBuilder::new(pattern).multi_line(multiline).case_insensitive(!o.match_case).size_limit(1 << 22).build()
        };
        let (re, folding) = if o.regex {
            (compile(&regex_pattern(q)?), full)
        } else {
            let folded = Shadow::fold(&text, o.fold_width, o.fold_kana, |_, _| {});
            if !multiline {
                required = SavedFilter::new(&folded, o);
            }
            let (pattern, folding) = literal_pattern(&folded, o);
            match compile(&pattern) {
                Ok(re) => (Ok(re), folding),
                // Expanding alternatives can push a long literal over the size limit.
                Err(_) => (compile(&regex::escape(&folded)), full),
            }
        };
        let re = re.map_err(|e| QueryError::Invalid(e.to_string()))?;
        Ok(Matcher { re, required, multiline, regex: o.regex, folding, include_ruby: o.include_ruby })
    }

    pub fn includes_ruby(&self) -> bool {
        self.include_ruby
    }

    pub fn multiline(&self) -> bool {
        self.multiline
    }

    pub fn document_matches(&self, d: &Document) -> Vec<Range<Pos>> {
        let mut found = Vec::new();
        self.for_each_match(d, |range| found.push(range));
        found
    }

    pub fn for_each_match(&self, d: &Document, mut visit: impl FnMut(Range<Pos>)) {
        let _ = self.scan_document(d, |_, _, range| {
            visit(range);
            Continue(())
        });
    }

    fn scan_line(
        &self,
        para: usize,
        text: &str,
        visit: &mut impl FnMut(&Subject<'_>, Range<usize>, Range<Pos>) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        let subject = self.subject(text);
        for r in subject.ranges() {
            visit(&subject, r.clone(), Pos::new(para, r.start)..Pos::new(para, r.end))?;
        }
        Continue(())
    }

    fn scan_document(
        &self,
        d: &Document,
        mut visit: impl FnMut(&Subject<'_>, Range<usize>, Range<Pos>) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        if self.multiline {
            let text = d.plain_text();
            let subject = self.subject(&text);
            let lines = Lines::of_document(d);
            for r in subject.ranges() {
                visit(&subject, r.clone(), lines.pos(r.start)..lines.pos(r.end))?;
            }
        } else {
            for (i, p) in d.paragraphs().iter().enumerate() {
                self.scan_line(i, &p.text, &mut visit)?;
            }
        }
        Continue(())
    }

    /// The annotated replacement for a match. An identical replacement is not an edit.
    pub fn replacement_in(&self, d: &Document, range: Range<Pos>, template: &str) -> Option<Vec<Paragraph>> {
        let template = decode_breaks(template);
        let (text, bytes) = if self.multiline {
            let lines = Lines::of_document(d);
            (Cow::Owned(d.plain_text()), lines.offset(range.start)..lines.offset(range.end))
        } else {
            (Cow::Borrowed(d.para(range.start.para).text.as_str()), range.start.off..range.end.off)
        };
        let with = self.subject(&text).replacement(bytes.clone(), &template);
        (with.text != text[bytes]).then(|| BodyEdit { range, copies: with.copies }.fragment(d, &with.text))
    }

    /// Whether `s` holds a match, an empty one too, as `^$` finds in an empty
    /// field.
    pub fn is_match(&self, s: &str) -> bool {
        if self.regex && !self.multiline && s.contains('\n') {
            return s.split('\n').any(|line| self.first_in(line).is_some())
                || self.subject(s).whole_matches().any(|r| r.is_empty());
        }
        self.subject(s).whole_matches().next().is_some()
    }

    fn subject<'a>(&'a self, text: &'a str) -> Subject<'a> {
        let (width, kana) = self.folding.for_text(text);
        Subject { matcher: self, text, shadow: Shadow::new(text, width, kana) }
    }

    pub fn first_in(&self, s: &str) -> Option<Range<usize>> {
        self.subject(s).ranges().next()
    }

    /// The matches in `s`, as byte ranges of `s`. Empty matches are skipped.
    pub fn find_in(&self, s: &str) -> Vec<Range<usize>> {
        self.subject(s).ranges().collect()
    }

    /// Visit matches without allocating a temporary list for each paragraph.
    pub fn for_each_in(&self, s: &str, visit: impl FnMut(Range<usize>)) {
        self.subject(s).ranges().for_each(visit);
    }

    /// The viewer indexes a single string, but regex anchors and whitespace
    /// must work just as they did on the paragraphs in project search.
    pub fn find_in_lines(&self, text: &str) -> Vec<Range<usize>> {
        if self.multiline || !self.regex {
            return self.find_in(text);
        }
        let mut offset = 0;
        let mut matches = Vec::new();
        for line in text.split('\n') {
            matches.extend(self.subject(line).ranges().map(|r| offset + r.start..offset + r.end));
            offset += line.len() + 1;
        }
        matches
    }

    /// The replacement for the match at `range` of `s`. For a
    /// regular expression, `$1`, `${name}` and `$$` in `template` stand for
    /// groups of the match, taken from the original text.
    pub fn replacement(&self, s: &str, range: Range<usize>, template: &str) -> String {
        self.subject(s).replacement(range, template).text.into_owned()
    }
}

/// Single-line fields spell a paragraph break as \n and a backslash as \\.
pub fn encode_breaks(text: &str) -> String {
    text.replace('\\', "\\\\").replace("\r\n", "\n").replace(['\r', '\n'], "\\n")
}

pub fn decode_breaks(text: &str) -> String {
    let mut chars = text.chars().peekable();
    let mut out = String::with_capacity(text.len());
    while let Some(c) = chars.next() {
        if c == '\\' && chars.next_if_eq(&'n').is_some() {
            out.push('\n');
        } else {
            if c == '\\' {
                chars.next_if_eq(&'\\');
            }
            out.push(c);
        }
    }
    out
}

struct Lines(Vec<usize>);

impl Lines {
    fn new(text: &str) -> Self {
        Self(std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect())
    }

    fn of_document(d: &Document) -> Self {
        let mut offset = 0;
        Self(
            d.paragraphs()
                .iter()
                .map(|p| {
                    let start = offset;
                    offset += p.len() + 1;
                    start
                })
                .collect(),
        )
    }

    fn pos(&self, offset: usize) -> Pos {
        let para = self.0.partition_point(|&start| start <= offset) - 1;
        Pos::new(para, offset - self.0[para])
    }

    fn offset(&self, pos: Pos) -> usize {
        self.0[pos.para] + pos.off
    }
}

fn expand_template<'s>(template: &str, mut group: impl FnMut(&str, usize) -> &'s str) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(i) = rest.find('$') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        if let Some(r) = rest.strip_prefix('$') {
            out.push('$');
            rest = r;
        } else if let Some(r) = rest.strip_prefix('{')
            && let Some(end) = r.find('}')
        {
            out.push_str(group(&r[..end], out.len()));
            rest = &r[end + 1..];
        } else {
            let n = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
            if n == 0 {
                out.push('$');
            } else {
                out.push_str(group(&rest[..n], out.len()));
                rest = &rest[n..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Returns the changes and the number of matches replaced. One change can
/// cover many matches, and confirming a space moves no positions at all.
pub fn replace_all(
    d: &mut Document,
    m: &Matcher,
    template: &str,
    within: Option<Range<Pos>>,
    assists: &AssistState,
) -> (Vec<Change>, usize) {
    let template = decode_breaks(template);
    let mut edits = Vec::new();
    let mut replacements = Vec::new();
    let _ = m.scan_document(d, |subject, r, range| {
        if within.as_ref().is_some_and(|w| range.start < w.start || range.end > w.end) {
            return Continue(());
        }
        let with = subject.replacement(r.clone(), &template);
        if with.text != subject.text[r] {
            edits.push(BodyEdit { range, copies: with.copies });
            replacements.push(with.text);
        }
        Continue(())
    });
    if let Some(p) = assists.provisional
        && let Some(edit) = edits.iter_mut().rev().find(|e| e.range.start <= Pos::new(p, 0))
    {
        edit.range = assists.include_joined_indent(d, edit.range.clone());
    }
    let mut changes = Vec::new();
    replace_body(d, &edits, assists.provisional, |i| &replacements[i], |c| changes.push(c));
    (changes, edits.len())
}

/// The match to go to from `from`, in `items` sorted by where they
/// start: forward, the first that starts at or after it; back, the last that
/// starts before it. Past either end the search wraps round, and says so.
pub fn step<T, P: Ord>(items: &[T], start: impl Fn(&T) -> P, from: P, forward: bool) -> Option<(usize, bool)> {
    if items.is_empty() {
        return None;
    }
    let i = items.partition_point(|t| start(t) < from);
    Some(if forward {
        if i < items.len() { (i, false) } else { (0, true) }
    } else if i > 0 {
        (i - 1, false)
    } else {
        (items.len() - 1, true)
    })
}

/// A line around a match, for a result list: at most `context`
/// characters either side, with the match's range in it.
pub fn excerpt(s: &str, r: Range<usize>, context: usize) -> (String, Range<usize>) {
    let start = s[..r.start].char_indices().rev().nth(context.saturating_sub(1)).map_or(0, |(i, _)| i);
    let end = s[r.end..].char_indices().nth(context).map_or(s.len(), |(i, _)| r.end + i);
    let mut out = String::with_capacity(end - start + 2 * '…'.len_utf8());
    if start > 0 {
        out.push('…');
    }
    let shift = out.len();
    out.push_str(&s[start..end]);
    if end < s.len() {
        out.push('…');
    }
    (out, r.start - start + shift..r.end - start + shift)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Title,
    Text,
    Synopsis,
    Notes,
    Keywords,
}

impl Field {
    pub const ALL: [Field; 5] = [Field::Title, Field::Text, Field::Synopsis, Field::Notes, Field::Keywords];

    pub fn key(self) -> &'static str {
        match self {
            Field::Title => "search.field.title",
            Field::Text => "search.field.text",
            Field::Synopsis => "search.field.synopsis",
            Field::Notes => "search.field.notes",
            Field::Keywords => "search.field.keywords",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub field: Field,
    /// First paragraph or line, and byte range relative to its start (including any line feeds).
    pub para: usize,
    pub range: Range<usize>,
    pub excerpt: String,
    /// Where the match is in the excerpt.
    pub highlight: Range<usize>,
    /// The match is in the reading of the ruby over `range`; the excerpt
    /// shows the reading after its base.
    pub ruby: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ItemTexts<'a> {
    pub title: &'a str,
    pub body: Option<&'a Document>,
    pub synopsis: &'a str,
    pub notes: &'a str,
    /// Keyword names.
    pub keywords: Vec<&'a str>,
}

impl Hit {
    pub fn positions(&self) -> Range<Pos> {
        let start = Pos::new(self.para, self.range.start);
        let matched = &self.excerpt[self.highlight.clone()];
        let end = if !self.ruby
            && let Some((before, last)) = matched.rsplit_once('\n')
        {
            Pos::new(self.para + 1 + before.matches('\n').count(), last.len())
        } else {
            Pos::new(self.para, self.range.end)
        };
        start..end
    }
}

#[derive(Clone, Copy)]
enum Unparsed<'a> {
    Notation(&'a str),
    Page(&'a str),
}

fn saved_lines(
    file: &str,
    required: Option<&SavedFilter>,
    mut visit: impl FnMut(usize, &str) -> ControlFlow<()>,
) -> ControlFlow<()> {
    let required = required.map(SavedFilter::scan);
    let text = notation::document_text(file);
    if let Some(needle) = required {
        let mut rest = text.as_ref();
        let mut para = 0;
        while let Some(at) = needle.find(rest.as_bytes()) {
            let before = &rest.as_bytes()[..at];
            para += memchr::memchr_iter(b'\n', before).count();
            let start = memchr::memrchr(b'\n', before).map_or(0, |i| i + 1);
            let end = memchr::memchr(b'\n', &rest.as_bytes()[at..]).map_or(rest.len(), |i| at + i);
            visit(para, &rest[start..end])?;
            if end == rest.len() {
                break;
            }
            rest = &rest[end + 1..];
            para += 1;
        }
        Continue(())
    } else {
        text.split('\n').enumerate().try_for_each(|(i, line)| visit(i, line))
    }
}

/// Separate documents, memos and keywords are never joined by a search.
fn scan_field(
    m: &Matcher,
    t: &ItemTexts<'_>,
    field: Field,
    body: Option<Unparsed<'_>>,
    mut visit: impl FnMut(&Subject<'_>, Range<usize>, Range<Pos>) -> ControlFlow<()>,
) -> ControlFlow<()> {
    if field == Field::Text
        && let Some(d) = t.body
    {
        return m.scan_document(d, visit);
    }
    if field == Field::Text
        && !m.multiline
        && let Some(Unparsed::Notation(file)) = body
    {
        return saved_lines(file, m.required.as_ref(), |i, line| {
            m.scan_line(i, &notation::base_text(line), &mut visit)
        });
    }
    let mut para = 0;
    let mut scan = |s: &str| {
        if m.multiline {
            let lines = Lines::new(s);
            let subject = m.subject(s);
            let pos = |i| {
                let p = lines.pos(i);
                Pos::new(para + p.para, p.off)
            };
            for r in subject.ranges() {
                visit(&subject, r.clone(), pos(r.start)..pos(r.end))?;
            }
            para += lines.0.len();
        } else {
            for line in s.split('\n') {
                m.scan_line(para, line, &mut visit)?;
                para += 1;
            }
        }
        Continue(())
    };
    match field {
        Field::Title => scan(t.title),
        Field::Synopsis => scan(t.synopsis),
        Field::Notes => {
            t.notes.split(crate::memos::SEPARATOR).try_for_each(|part| scan(crate::memos::parse(part).text))
        }
        Field::Keywords => t.keywords.iter().try_for_each(|k| scan(k)),
        Field::Text => match body {
            None => Continue(()),
            Some(Unparsed::Page(text)) => scan(text),
            Some(Unparsed::Notation(file)) => {
                let mut text = String::with_capacity(file.len());
                saved_lines(file, None, |i, line| {
                    if i > 0 {
                        text.push('\n');
                    }
                    text.push_str(&notation::base_text(line));
                    Continue(())
                })?;
                scan(&text)
            }
        },
    }
}

/// The matches in one item, in the fields given, and in ruby
/// text when the query includes it.
pub fn search_item(m: &Matcher, t: &ItemTexts<'_>, fields: &[Field]) -> Vec<Hit> {
    collect_hits(m, t, fields, None, usize::MAX)
}

struct Hits {
    items: Vec<Hit>,
    limit: usize,
}

impl Hits {
    fn push(&mut self, hit: Hit) -> ControlFlow<()> {
        self.items.push(hit);
        if self.items.len() == self.limit { Break(()) } else { Continue(()) }
    }

    fn base(&mut self, field: Field, text: &str, r: Range<usize>, pos: Pos) -> ControlFlow<()> {
        let range = pos.off..pos.off + r.len();
        let (excerpt, highlight) = excerpt(text, r, CONTEXT);
        self.push(Hit { field, para: pos.para, range, excerpt, highlight, ruby: false })
    }

    // Merge two ordered streams, taking the base match first on a tie.
    // Only a multiline query needs to join the paragraphs before doing so.
    fn with_readings<'a>(
        &mut self,
        m: &Matcher,
        text: &str,
        pos: impl Fn(usize) -> Pos,
        paragraphs: impl Iterator<Item = (usize, &'a Paragraph)>,
    ) -> ControlFlow<()> {
        let subject = m.subject(text);
        let mut base = subject.ranges().map(|r| (pos(r.start), r)).peekable();
        for (para, p) in paragraphs {
            for span in &p.spans {
                let SpanKind::Ruby(reading) = &span.kind else { continue };
                while let Some((at, r)) = base.next_if(|(at, _)| *at <= Pos::new(para, span.start)) {
                    self.base(Field::Text, text, r, at)?;
                }
                if m.first_in(reading).is_none() {
                    continue;
                }
                let (mut excerpt, mut highlight) = excerpt(&p.text, span.range(), CONTEXT);
                let ruby = format!("《{reading}》");
                excerpt.insert_str(highlight.end, &ruby);
                highlight.end += ruby.len();
                self.push(Hit { field: Field::Text, para, range: span.range(), excerpt, highlight, ruby: true })?;
            }
        }
        base.try_for_each(|(at, r)| self.base(Field::Text, text, r, at))
    }

    fn paragraph(&mut self, m: &Matcher, i: usize, p: &Paragraph) -> ControlFlow<()> {
        self.with_readings(m, &p.text, |off| Pos::new(i, off), std::iter::once((i, p)))
    }
}

fn collect_hits(
    m: &Matcher,
    t: &ItemTexts<'_>,
    fields: &[Field],
    body: Option<Unparsed<'_>>,
    limit: usize,
) -> Vec<Hit> {
    if limit == 0 {
        return Vec::new();
    }
    let mut hits = Hits { items: Vec::new(), limit };
    let _ = fields.iter().try_for_each(|&field| {
        if field == Field::Text && m.include_ruby {
            if let Some(d) = t.body {
                let mut paras = d.paragraphs().iter().map(|p| p.as_ref()).enumerate();
                if m.multiline {
                    let lines = Lines::of_document(d);
                    return hits.with_readings(m, &d.plain_text(), |i| lines.pos(i), paras);
                }
                return paras.try_for_each(|(i, p)| hits.paragraph(m, i, p));
            }
            if let Some(Unparsed::Notation(file)) = body {
                return saved_lines(file, m.required.as_ref(), |i, line| {
                    if line.contains(crate::text::OPEN_RUBY) {
                        hits.paragraph(m, i, &notation::read_paragraph(line))
                    } else {
                        m.scan_line(i, line, &mut |_, r, pos| hits.base(field, line, r, pos.start))
                    }
                });
            }
        }
        scan_field(m, t, field, body, |line, r, positions| hits.base(field, line.text, r, positions.start))
    });
    hits.items
}

/// One change of a replace in project, as its preview lists it: the
/// excerpt with the text replaced at `highlight`, and what replaces it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplaceLine {
    pub field: Field,
    pub excerpt: String,
    pub highlight: Range<usize>,
    pub with: String,
}

/// What replacing every match in one item would change: the new text
/// of each field that has a match, and the changes one by one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemReplace {
    pub title: Option<String>,
    pub body: Option<Document>,
    pub synopsis: Option<String>,
    pub notes: Option<String>,
    pub lines: Vec<ReplaceLine>,
    body_edits: BodyEdits,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BodyEdits {
    right_to_left: Vec<edit::Replacement>,
}

impl BodyEdits {
    fn record(&mut self, change: Change) {
        for edit in change.replacements() {
            debug_assert!(self.right_to_left.last().is_none_or(|prev| edit.range.end <= prev.range.start));
            self.right_to_left.push(edit);
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.right_to_left.is_empty()
    }

    pub(crate) fn through(&self, end: Pos) -> &[edit::Replacement] {
        let first = self.right_to_left.partition_point(|r| r.range.start > end);
        &self.right_to_left[first..]
    }
}

/// Describe the changes without constructing edited documents or undo steps.
pub fn preview_replace(m: &Matcher, t: &ItemTexts<'_>, fields: &[Field], template: &str) -> Vec<ReplaceLine> {
    replace_item(m, t, fields, template, false).lines
}

/// Plans replacing the matches in the fields given. Keywords and ruby
/// text are searched but never replaced; in the body, a replacement keeps
/// the spans valid as any edit does.
pub fn plan_replace(m: &Matcher, t: &ItemTexts<'_>, fields: &[Field], template: &str) -> ItemReplace {
    replace_item(m, t, fields, template, true)
}

fn replace_item(m: &Matcher, t: &ItemTexts<'_>, fields: &[Field], template: &str, apply: bool) -> ItemReplace {
    let mut out = ItemReplace::default();
    let decoded = decode_breaks(template);
    for &field in fields {
        if field == Field::Keywords || (field == Field::Title && decoded.contains('\n')) {
            continue;
        }
        let before = out.lines.len();
        let mut ranges = Vec::new();
        let _ = scan_field(m, t, field, None, |line, range, positions| {
            let with = line.replacement(range.clone(), &decoded);
            if with.text != line.text[range.clone()] {
                if apply && field == Field::Text {
                    ranges.push(BodyEdit { range: positions, copies: with.copies });
                }
                let (excerpt, highlight) = excerpt(line.text, range, CONTEXT);
                out.lines.push(ReplaceLine { field, excerpt, highlight, with: with.text.into_owned() });
            }
            Continue(())
        });
        if !apply || out.lines.len() == before {
            continue;
        }
        match field {
            Field::Title => out.title = Some(replace_plain(t.title, m, template)),
            Field::Text => {
                if let Some(d) = t.body {
                    let mut d = d.clone();
                    let mut edits = BodyEdits::default();
                    replace_body(&mut d, &ranges, None, |i| &out.lines[before + i].with, |c| edits.record(c));
                    out.body_edits = edits;
                    out.body = Some(d);
                }
            }
            Field::Synopsis => out.synopsis = Some(replace_plain(t.synopsis, m, template)),
            Field::Notes => {
                let parts = t.notes.split(crate::memos::SEPARATOR).map(|part| {
                    let memo = crate::memos::parse(part);
                    crate::memos::encode(&replace_plain(memo.text, m, template), &memo.images)
                }).collect::<Vec<_>>();
                out.notes = Some(parts.join(crate::memos::SEPARATOR));
            }
            Field::Keywords => {}
        }
    }
    out
}

fn replace_body<'a>(
    d: &mut Document,
    ranges: &[BodyEdit],
    provisional: Option<usize>,
    with: impl Fn(usize) -> &'a str,
    mut record: impl FnMut(Change),
) {
    let mut first = ranges.len();
    for group in ranges.chunk_by(|a, b| a.range.start.para == b.range.end.para).rev() {
        first -= group.len();
        let replacements = || group.iter().enumerate().map(|(i, r)| (r, with(first + i)));
        let i = group[0].range.start.para;
        if let [edit] = group {
            let mut applied = edit.apply(d, with(first));
            applied.confirm_indent(provisional);
            record(applied.change);
            continue;
        }

        let old = d.para_arc(i).clone();
        let mut edits = Vec::with_capacity(group.len());
        let before = d.len();
        if old.spans.is_empty() {
            let mut new = Vec::new();
            let mut text = String::with_capacity(old.len());
            let mut last = 0;
            for (edit, replacement) in replacements() {
                let r = &edit.range;
                text.push_str(&old.text[last..r.start.off]);
                last = r.end.off;
                let mut parts = replacement.split('\n');
                let head = parts.next().unwrap();
                text.push_str(head);
                let mut inserted_end = Pos::new(i, r.start.off + head.len());
                for tail in parts {
                    new.push(Paragraph::new(std::mem::take(&mut text)).into());
                    text.push_str(tail);
                    inserted_end = Pos::new(inserted_end.para + 1, tail.len());
                }
                edits.push(edit::Replacement { range: r.clone(), inserted_end });
            }
            edits.reverse();
            text.push_str(&old.text[last..]);
            new.push(Paragraph::new(text).into());
            d.splice(i..i + 1, new);
        } else {
            edits.extend(replacements().rev().map(|(edit, text)| edit.apply(d, text).replaced));
        }
        let added = d.len() - before;
        record(Change::batch(i, vec![old], d.paragraphs()[i..=i + added].to_vec(), edits));
    }
}

/// Replaces the matches in plain text, a synopsis or notes.
pub fn replace_plain(s: &str, m: &Matcher, template: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let template = decode_breaks(template);
    let append = |out: &mut String, line: &str| {
        let mut last = 0;
        let subject = m.subject(line);
        for r in subject.ranges() {
            out.push_str(&line[last..r.start]);
            out.push_str(&subject.replacement(r.clone(), &template).text);
            last = r.end;
        }
        out.push_str(&line[last..]);
    };
    if m.multiline {
        append(&mut out, s);
    } else {
        for (i, line) in s.split('\n').enumerate() {
            if i > 0 {
                out.push('\n');
            }
            append(&mut out, line);
        }
    }
    out
}

/// Items searched in one background batch.
pub const BATCH: usize = 32;

/// Batches searched at once, at most. The results still arrive in
/// tree order. `cargo bench -p ruqoku-core --bench search` measures the same.
pub const PARALLEL: usize = 4;

enum Body {
    None,
    Open(Document),
    File(BodyFile),
}

impl Body {
    fn contents(self, keep_notation: bool) -> Result<Option<BodyData>, ReadError> {
        match self {
            Body::None => Ok(None),
            Body::Open(d) => Ok(Some(BodyData::Document(d))),
            Body::File(f) if keep_notation => f.contents_for_search().map(Some),
            Body::File(f) => f.contents().map(Some),
        }
    }
}

/// The texts of an item that a search or a replace needs: open documents
/// as they are now, the rest to be read from their files, or from what the
/// save queue is about to write there, on a background thread.
pub struct TextSource {
    page: Option<PageSource>,
    id: ItemId,
    title: String,
    keywords: Vec<String>,
    body: Body,
    synopsis: Option<PlainFile>,
    notes: Option<PlainFile>,
}

#[derive(Clone, Debug)]
pub struct ItemText {
    pub id: ItemId,
    pub title: String,
    pub keywords: Vec<String>,
    pub body: Option<Document>,
    pub synopsis: String,
    pub notes: String,
}

impl ItemText {
    pub fn replacement(self, m: &Matcher, fields: &[Field], template: &str) -> Option<(Replacement, usize)> {
        let plan = plan_replace(m, &self.texts(), fields, template);
        if plan.lines.is_empty() {
            return None;
        }
        let mut texts = Vec::new();
        if let (Some(before), Some(after)) = (self.body, plan.body) {
            texts.push((TextKind::Body, Text::Body(before), Text::Body(after)));
        }
        if let Some(after) = plan.synopsis {
            texts.push((TextKind::Synopsis, Text::Plain(self.synopsis), Text::Plain(after)));
        }
        if let Some(after) = plan.notes {
            texts.push((TextKind::Notes, Text::Plain(self.notes), Text::Plain(after)));
        }
        let title = plan.title.map(|after| (self.title, after));
        let change = Replacement { id: self.id, title, texts, body_edits: plan.body_edits };
        Some((change, plan.lines.len()))
    }

    pub fn texts(&self) -> ItemTexts<'_> {
        ItemTexts {
            title: &self.title,
            body: self.body.as_ref(),
            synopsis: &self.synopsis,
            notes: &self.notes,
            keywords: self.keywords.iter().map(String::as_str).collect(),
        }
    }
}

impl TextSource {
    /// What of an item the fields look in; None for a root, which is never
    /// a result. `open` gives the item's document as it is now when it is
    /// open, and is asked only when the text is looked in.
    pub fn new(
        p: &Project,
        id: &ItemId,
        fields: &[Field],
        open: impl FnOnce() -> Option<Document>,
    ) -> Option<TextSource> {
        let it = p.item(id)?;
        if it.kind == ItemKind::Root {
            return None;
        }
        let wants = |f: Field| fields.contains(&f);
        let body = if !wants(Field::Text) || !it.kind.has_text() {
            Body::None
        } else {
            match open() {
                Some(d) => Body::Open(d),
                None => Body::File(p.body_file(id)),
            }
        };
        let keywords = match wants(Field::Keywords) {
            true => it.keywords.iter().filter_map(|k| p.manifest().keyword(k)).map(|k| k.name.clone()).collect(),
            false => Vec::new(),
        };
        Some(TextSource {
            page: match it.kind {
                ItemKind::Pdf if wants(Field::Text) => p.pdf_source(id).map(PageSource::Pdf),
                ItemKind::Webpage if wants(Field::Text) && it.webpage.as_ref().is_some_and(|w| !w.bookmark_only) => {
                    p.web_page_source(id).map(PageSource::Web)
                }
                _ => None,
            },
            id: id.clone(),
            title: it.title.clone(),
            keywords,
            body,
            synopsis: wants(Field::Synopsis).then(|| p.plain_file(id, TextKind::Synopsis)),
            notes: wants(Field::Notes).then(|| p.plain_file(id, TextKind::Notes)),
        })
    }

    /// Quick Open takes only the first match of each paragraph.
    pub fn matching_lines(self, m: &Matcher, context: usize, limit: usize) -> Result<ItemResult, ReadError> {
        let mut hits = Vec::new();
        let mut visit = |para: usize, text: &str| {
            if let Some(range) = m.first_in(text) {
                let (excerpt, highlight) = excerpt(text, range.clone(), context);
                hits.push(Hit { field: Field::Text, para, range, excerpt, highlight, ruby: false });
            }
            if hits.len() == limit { Break(()) } else { Continue(()) }
        };
        if limit > 0 {
            match self.body.contents(true)? {
                Some(BodyData::Notation { text, .. }) => {
                    let _ = saved_lines(&text, m.required.as_ref(), |i, line| visit(i, &notation::base_text(line)));
                }
                Some(BodyData::Document(d)) => {
                    let _ = d.paragraphs().iter().enumerate().try_for_each(|(i, p)| visit(i, &p.text));
                }
                None => {}
            }
        }
        Ok(ItemResult { id: self.id, hits })
    }

    /// Only searches read page bodies. Replace planning never gets an editable
    /// document for a PDF or web snapshot.
    pub fn search_limited(
        mut self,
        m: &Matcher,
        fields: &[Field],
        pages: &PageTextCache,
        limit: usize,
    ) -> (ItemResult, bool) {
        let page = self.page.take();
        // Only a passage with reading hits needs the entire annotated
        // document to merge the two streams in their original order.
        let (t, saved, mut failed) = self.read_fields(!(m.include_ruby && m.multiline));
        let rendered = page.and_then(|page| {
            let text = pages.read(&page);
            failed |= text.is_none();
            text
        });
        let body = saved.as_deref().map(Unparsed::Notation).or_else(|| rendered.as_ref().map(|s| Unparsed::Page(s)));
        let hits = collect_hits(m, &t.texts(), fields, body, limit);
        (ItemResult { id: t.id, hits }, failed)
    }

    /// Reads what is not in memory. A text that cannot be read is left out,
    /// and the answer says so.
    pub fn read(self) -> (ItemText, bool) {
        let (t, _, failed) = self.read_fields(false);
        (t, failed)
    }

    fn read_fields(self, keep_notation: bool) -> (ItemText, Option<String>, bool) {
        let mut failed = false;
        let mut saved = None;
        let body = match self.body.contents(keep_notation) {
            Ok(Some(BodyData::Notation { text, .. })) if keep_notation => {
                saved = Some(text);
                None
            }
            Ok(Some(data)) => Some(data.parse().doc),
            Ok(None) => None,
            Err(_) => {
                failed = true;
                None
            }
        };
        let mut plain = |f: Option<PlainFile>| match f.map(|f| f.read()) {
            Some(Ok(s)) => s,
            Some(Err(_)) => {
                failed = true;
                String::new()
            }
            None => String::new(),
        };
        let synopsis = plain(self.synopsis);
        let notes = plain(self.notes);
        (ItemText { id: self.id, title: self.title, keywords: self.keywords, body, synopsis, notes }, saved, failed)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemResult {
    pub id: ItemId,
    pub hits: Vec<Hit>,
}

/// Reads and searches a batch, returning hits and the IDs that could not be read.
/// Stop inside the item that fills the batch, before constructing excerpts
/// for the rest. Ask for one more than the display limit to detect overflow.
pub fn search_batch_limited(
    batch: Vec<TextSource>,
    m: &Matcher,
    fields: &[Field],
    pages: &PageTextCache,
    mut remaining: usize,
) -> (Vec<ItemResult>, Vec<ItemId>) {
    let mut out = Vec::new();
    let mut failed = Vec::new();
    for s in batch {
        if remaining == 0 {
            break;
        }
        let (result, bad) = s.search_limited(m, fields, pages, remaining);
        if bad {
            failed.push(result.id.clone());
        }
        remaining -= result.hits.len();
        if !result.hits.is_empty() {
            out.push(result);
        }
    }
    (out, failed)
}

/// The items searched, in tree order: those under the roots not left out.
pub fn candidates(p: &Project, skip: &HashSet<ItemId>) -> Vec<ItemId> {
    p.roots().into_iter().filter(|r| !skip.contains(r)).flat_map(|r| p.subtree(&r).into_iter().skip(1)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(q: Query, s: &str) -> Vec<&str> {
        let m = Matcher::new(&q).unwrap();
        m.find_in(s).into_iter().map(|r| &s[r]).collect()
    }

    #[test]
    fn only_explicit_breaks_opt_regex_into_document_search() {
        let regex = |s: &str| {
            Matcher::new(&Query { text: s.into(), opts: QueryOptions { regex: true, ..Default::default() } }).unwrap()
        };
        let mut doc = Document::from_plain("一\n\n　二");
        let indent = regex(r"^\s+");
        assert!(!indent.multiline());
        replace_all(&mut doc, &indent, "", None, &AssistState::default());
        assert_eq!(doc.plain_text(), "一\n\n二");
        assert_eq!(replace_plain("一　\n\n二", &regex(r"\s+$"), ""), "一\n\n二");
        assert!(regex("「[^」]+」").document_matches(&Document::from_plain("「一\n二」")).is_empty());
        assert!(!regex(r"\\n").multiline());
        assert_eq!(regex("^二").find_in_lines("一\n二"), [4..7]);
        assert_eq!(regex(r"一\n二").find_in_lines("一\n二"), [0..7]);
        assert_eq!(regex(r"一$\n\n^二").document_matches(&doc), [Pos::new(0, 0)..Pos::new(2, 3)]);
    }

    #[test]
    fn replace_all_does_not_consume_an_indent_matched_separately() {
        let mut assists = AssistState::default();
        assists.provisional = Some(1);
        for (pattern, expected) in [(r"\n", "雨--風"), (r"\n|　", "雨---風")] {
            let mut doc = Document::from_plain("雨\n　\n風");
            let mut query = Query::new(pattern);
            query.opts.regex = true;
            let matcher = Matcher::new(&query).unwrap();
            let (changes, _) = replace_all(&mut doc, &matcher, "-", None, &assists);
            assert_eq!(doc.plain_text(), expected);
            for change in changes.iter().rev() {
                change.revert(&mut doc);
            }
            assert_eq!(doc.plain_text(), "雨\n　\n風");
        }
    }

    #[test]
    fn paragraph_breaks_map_to_document_positions_and_replace_as_edits() {
        let d = Document::from_plain("前Ａ\n\n後ろ\nＡ\n\n後");
        let t = ItemTexts { body: Some(&d), synopsis: "前Ａ\n\n後ろ", ..Default::default() };
        let m = Matcher::new(&Query::new(r"A\n\n後")).unwrap();
        let hits = search_item(&m, &t, &Field::ALL);
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].positions(), Pos::new(0, 3)..Pos::new(2, 3));
        assert_eq!(hits[1].positions(), Pos::new(3, 0)..Pos::new(5, 3));
        assert_eq!(&hits[2].excerpt[hits[2].highlight.clone()], "Ａ\n\n後");
        let plan = plan_replace(&m, &t, &Field::ALL, r"一\n二");
        assert_eq!(preview_replace(&m, &t, &Field::ALL, r"一\n二"), plan.lines);
        assert_eq!(plan.lines.len(), 3);
        assert_eq!(plan.body.unwrap().plain_text(), "前一\n二ろ\n一\n二");
        assert_eq!(plan.synopsis.as_deref(), Some("前一\n二ろ"));
        let q = Query { text: r"(A)$\n\n^(後)".into(), opts: QueryOptions { regex: true, ..Default::default() } };
        let mut d = d.clone();
        let m = Matcher::new(&q).unwrap();
        assert_eq!(replace_all(&mut d, &m, "$2$1", Some(hits[0].positions()), &AssistState::default()).1, 1);
        assert_eq!(d.plain_text(), "前後Ａろ\nＡ\n\n後");
        assert!(d.check_invariants().is_ok());
    }

    #[test]
    fn a_break_can_be_found_alone_but_not_between_fields_or_memos() {
        let d = Document::from_plain("一\n二");
        let notes = format!("一{}二", crate::memos::SEPARATOR);
        let t = ItemTexts { body: Some(&d), notes: &notes, keywords: vec!["一", "二"], ..Default::default() };
        let m = Matcher::new(&Query::new("\n")).unwrap();
        let hits = search_item(&m, &t, &Field::ALL);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].positions(), Pos::new(0, 3)..Pos::new(1, 0));
        assert_eq!(decode_breaks(r"\\n"), r"\n");
    }

    #[test]
    fn width_and_kana_folding_map_back() {
        let q = Query::new("ABC");
        assert_eq!(find(q.clone(), "xＡＢＣx abc"), ["ＡＢＣ", "abc"]);
        assert_eq!(find(Query { opts: QueryOptions { match_case: true, ..q.opts }, ..q.clone() }, "ＡＢＣ abc"), ["ＡＢＣ"]);
        assert_eq!(find(Query { opts: QueryOptions { fold_width: false, ..q.opts }, ..q }, "ＡＢＣ ABC"), ["ABC"]);
        assert_eq!(find(Query::new("ガッコウ"), "ｶﾞｯｺｳへ"), ["ｶﾞｯｺｳ"]);
        assert_eq!(find(Query::new("⦅A⦆"), "｟Ａ｠"), ["｟Ａ｠"]);
        assert_eq!(find(Query::new("｟Ａ｠"), "⦅A⦆"), ["⦅A⦆"]);
        assert_eq!(find(Query::new("パン"), "ﾊﾟﾝ"), ["ﾊﾟﾝ"]);
        assert_eq!(find(Query::new("ベル"), "ﾍﾞﾙ"), ["ﾍﾞﾙ"]);
        assert!(find(Query::new("ねこ"), "ネコ").is_empty());
        let kana = Query { text: "ねこ".into(), opts: QueryOptions { fold_kana: true, ..Default::default() } };
        assert_eq!(find(kana, "ネコとねこ"), ["ネコ", "ねこ"]);
    }

    #[test]
    fn composed_kana_match_in_queries_saved_files_and_replacements() {
        let raw = "ガラス\nｶﾞﾗｽ\nカ\u{3099}ラス";
        let doc = Document::from_plain(raw);
        for spelling in raw.lines() {
            for regex in [false, true] {
                let mut q = Query::new(spelling);
                q.opts.regex = regex;
                let m = Matcher::new(&q).unwrap();
                assert_eq!(
                    m.find_in(raw).iter().map(|r| &raw[r.clone()]).collect::<Vec<_>>(),
                    raw.lines().collect::<Vec<_>>()
                );
                let body = Some(Unparsed::Notation(raw));
                assert_eq!(collect_hits(&m, &ItemTexts::default(), &[Field::Text], body, 10).len(), 3);
                let mut d = doc.clone();
                assert_eq!(replace_all(&mut d, &m, "硝子", None, &AssistState::default()).1, 3);
                assert_eq!(d.plain_text(), "硝子\n硝子\n硝子");
            }
        }
        for (composed, decomposed) in
            [("が", "か\u{3099}"), ("ぱ", "は\u{309a}"), ("ヴ", "ウ\u{3099}"), ("ヷ", "ワ\u{3099}")]
        {
            let m = Matcher::new(&Query::new(composed)).unwrap();
            assert_eq!(m.find_in(decomposed), [0..decomposed.len()]);
            let body = Some(Unparsed::Notation(decomposed));
            assert_eq!(collect_hits(&m, &ItemTexts::default(), &[Field::Text], body, 1).len(), 1);
        }
    }

    #[test]
    fn literal_alternatives_match_the_normalized_text() {
        let forms: String = ('！'..='ﾝ').chain(['　', 'K', 'ſ']).collect();
        let plain = format!("{forms}{}", Shadow::fold_text_only(&forms, true, true));
        let paired = format!("{plain}ｶﾞガカﾞかがﾊﾟパヴｳﾞハﾟﾞﾟ");
        for kana in [false, true] {
            for c in forms.chars().chain("かがカガはぱパゔウヴﾞﾟ".chars()) {
                let mut query = Query::literal(&c.to_string());
                query.opts.fold_kana = kana;
                let matcher = Matcher::new(&query).unwrap();
                let folded = Shadow::fold_text_only(&c.to_string(), true, kana);
                let re = RegexBuilder::new(&regex::escape(&folded)).case_insensitive(true).build().unwrap();
                for text in [&plain, &paired] {
                    let shadow = Shadow::new(text, true, kana);
                    let whole = |r: &Range<usize>| [r.start, r.end].iter().all(|&at| crate::text::is_boundary(text, at));
                    let found = re.find_iter(&shadow.text).map(|m| shadow.original(m.range()));
                    let want: Vec<_> = found.filter(whole).collect();
                    assert_eq!(matcher.find_in(text), want, "{query:?}");
                    assert_eq!(matcher.is_match(text), !want.is_empty(), "{query:?}");
                    if let Some(needle) = matcher.required.as_ref().map(SavedFilter::scan) {
                        for range in want {
                            assert!(needle.find(&text.as_bytes()[range]).is_some(), "{query:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn captures_keep_original_bytes_across_multiple_contractions() {
        let q = Query {
            text: r"(?P<first>a)(が)(.?)\n(ぱ)()".into(),
            opts: QueryOptions { regex: true, fold_kana: true, ..Default::default() },
        };
        let m = Matcher::new(&q).unwrap();
        let s = "先　Ａｶﾞ猫\nﾊﾟ　aガ\nパ";
        let ranges = m.find_in(s);
        assert_eq!(ranges.iter().map(|r| &s[r.clone()]).collect::<Vec<_>>(), ["Ａｶﾞ猫\nﾊﾟ", "aガ\nパ"]);
        assert_eq!(m.replacement(s, ranges[0].clone(), "$4$3$2${first}$5"), "ﾊﾟ猫ｶﾞＡ");
        assert_eq!(replace_plain(s, &m, "$4$3$2${first}$5"), "先　ﾊﾟ猫ｶﾞＡ　パガa");
    }

    #[test]
    fn a_hit_budget_preserves_base_reading_and_field_order() {
        let raw = "\u{feff}｜文《文》の｜字《文》\n\n序\n｜文《文》";
        let doc = notation::read_document(raw);
        let t = ItemTexts { title: "文", body: Some(&doc), synopsis: "文", ..Default::default() };
        let saved = ItemTexts { body: None, ..t.clone() };
        let mut q = Query::new("文");
        q.opts.include_ruby = true;
        let m = Matcher::new(&q).unwrap();
        let all = search_item(&m, &t, &Field::ALL);
        assert_eq!(all.iter().map(|h| h.ruby).collect::<Vec<_>>(), [false, false, true, true, false, true, false]);
        for n in 0..=all.len() {
            assert_eq!(collect_hits(&m, &t, &Field::ALL, None, n), &all[..n]);
            let body = Some(Unparsed::Notation(raw));
            assert_eq!(collect_hits(&m, &saved, &Field::ALL, body, n), &all[..n]);
        }
    }

    #[test]
    fn skipped_saved_lines_still_count_and_a_match_can_straddle_markup() {
        let saved = "\u{feff}\n\n\u{fffd}\n東｜京《きょう》東《《京》》\n\n\n東京\n";
        let doc = notation::read_document(saved);
        let t = ItemTexts { body: Some(&doc), ..Default::default() };
        let m = Matcher::new(&Query::new("東京")).unwrap();
        let all = search_item(&m, &t, &[Field::Text]);
        assert_eq!(all.iter().map(|h| h.para).collect::<Vec<_>>(), [3, 3, 6]);
        let body = Some(Unparsed::Notation(saved));
        for n in 0..=all.len() {
            assert_eq!(collect_hits(&m, &ItemTexts::default(), &[Field::Text], body, n), &all[..n]);
        }
    }

    #[test]
    fn saved_filter_keeps_aliases_and_adjacent_kana_across_notation() {
        let raw = "さ｜よ《よ》\n｜サ《さ》ヨ\n《《ｻ》》ﾖ\nｶﾞﾖ\nカﾞ|よ《よ》\n字《さよ》\nKſ\nＫＳ\nｻｶﾞ\nさ|が《が》";
        let d = notation::read_document(raw);
        let t = ItemTexts { body: Some(&d), ..Default::default() };
        for (text, count) in [("さよ", 4), ("がよ", 2), ("ks", 2), ("さが", 2)] {
            let mut q = Query::new(text);
            q.opts.fold_kana = true;
            q.opts.include_ruby = true;
            let m = Matcher::new(&q).unwrap();
            let expected = search_item(&m, &t, &[Field::Text]);
            assert_eq!(expected.len(), count, "{text}");
            let body = Some(Unparsed::Notation(raw));
            assert_eq!(collect_hits(&m, &ItemTexts::default(), &[Field::Text], body, 20), expected);
        }
    }

    #[test]
    fn regex_is_linear_and_folds_safely() {
        let regex = |text: &str| Query { text: text.into(), opts: QueryOptions { regex: true, ..Default::default() } };
        assert_eq!(find(regex("ｶﾞｯｺｳ"), "ｶﾞｯｺｳ ガッコウ"), ["ｶﾞｯｺｳ", "ガッコウ"]);
        assert_eq!(find(regex("ﾊﾟ+"), "パﾊﾟ"), ["パﾊﾟ"]);
        assert_eq!(find(regex("[ｦ-ﾟ]+"), "ｱｲｳ"), ["ｱｲｳ"]);
        assert_eq!(find(regex("[ｦ-ﾝ]+"), "ｱｲｳ"), ["ｱｲｳ"]);
        for pattern in [r"^\u3000", r"^\x{3000}", r"^\u{3000}", r"(?x)^\u3000"] {
            assert_eq!(find(regex(pattern), "　二"), ["　"], "{pattern}");
        }
        assert_eq!(find(regex(r"\\u3000"), r"\u3000"), [r"\u3000"]);
        assert_eq!(find(regex(r"[\uFF21-\uFF3A]+"), "ＡBC"), ["ＡBC"]);
        assert_eq!(find(regex(r"\uFF76\uFF9E"), "ガ"), ["ガ"]);
        assert_eq!(find(regex("（.）"), "(あ)（い）"), ["(あ)", "（い）"]);
        assert!(matches!(Matcher::new(&regex("(")), Err(QueryError::Invalid(_))));
        assert_eq!(Matcher::new(&Query::new("")).unwrap_err(), QueryError::Empty);
        let s = "a".repeat(10_000);
        assert!(find(regex("(a*)*b"), &s).is_empty());
    }

    #[test]
    fn replace_all_keeps_spans_and_expands_groups() {
        let mut d = notation::read_document("猫と猫\n｜吾輩《わがはい》は猫");
        let m = Matcher::new(&Query::new("猫")).unwrap();
        let (changes, _) = replace_all(&mut d, &m, "犬", None, &AssistState::default());
        assert_eq!(changes.iter().flat_map(Change::replacements).count(), 3);
        assert_eq!(notation::write_document(&d), "犬と犬\n｜吾輩《わがはい》は犬\n");
        let q = Query { text: "(\\d+)年".into(), opts: QueryOptions { regex: true, ..Default::default() } };
        let m = Matcher::new(&q).unwrap();
        let s = "２０２６年";
        let r = m.find_in(s)[0].clone();
        assert_eq!(m.replacement(s, r, "$1/$$"), "２０２６/$");
        let m = Matcher::new(&Query::new("年")).unwrap();
        assert_eq!(m.replacement(s, m.find_in(s)[0].clone(), "$10"), "$10");
        let mut d = notation::read_document("一年\n二年");
        let within = Pos::new(1, 0)..Pos::new(1, 6);
        replace_all(&mut d, &Matcher::new(&Query::new("年")).unwrap(), "歳", Some(within), &AssistState::default());
        assert_eq!(d.plain_text(), "一年\n二歳");
    }

    #[test]
    fn memo_search_counts_visible_lines_and_replaces_only_text() {
        use crate::memos::{SEPARATOR, encode};
        let images = [crate::project::AssetName::parse(&format!("{}.png", "a".repeat(64))).unwrap()];
        let first = encode("一行目\n二行目", &images);
        let notes = format!("{first}{SEPARATOR}memo");
        let input = ItemTexts { notes: &notes, ..ItemTexts::default() };
        let m = Matcher::new(&Query::new("memo")).unwrap();
        let hits = search_item(&m, &input, &[Field::Notes]);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].para, 2);
        let replaced = plan_replace(&m, &input, &[Field::Notes], "メモ");
        assert_eq!(replaced.notes, Some(format!("{first}{SEPARATOR}メモ")));
    }

    #[test]
    fn project_search_fields_and_excerpts() {
        let body = notation::read_document("長い長い長い長い長い長い前置きのあとで、ようやく本題の猫が現れた。");
        let t = ItemTexts { title: "猫の章", body: Some(&body), synopsis: "猫\n犬", notes: "", keywords: vec!["猫"] };
        let m = Matcher::new(&Query::new("猫")).unwrap();
        let hits = search_item(&m, &t, &Field::ALL);
        assert_eq!(hits.iter().map(|h| h.field).collect::<Vec<_>>(), [Field::Title, Field::Text, Field::Synopsis, Field::Keywords]);
        let h = &hits[1];
        assert_eq!(&h.excerpt[h.highlight.clone()], "猫");
        assert!(h.excerpt.starts_with('…'));
        assert_eq!(search_item(&m, &t, &[Field::Notes]), []);
        assert_eq!(replace_plain("猫\n子猫", &m, "犬"), "犬\n子犬");
    }

    #[test]
    fn step_goes_on_and_wraps() {
        let m = [1..2, 4..6, 8..9];
        let start = |r: &Range<i32>| r.start;
        assert_eq!(step(&m, start, 0, true), Some((0, false)));
        assert_eq!(step(&m, start, 4, true), Some((1, false)), "a match at the caret is next");
        assert_eq!(step(&m, start, 6, true), Some((2, false)));
        assert_eq!(step(&m, start, 9, true), Some((0, true)));
        assert_eq!(step(&m, start, 4, false), Some((0, false)), "back from a match is the one before");
        assert_eq!(step(&m, start, 5, false), Some((1, false)), "back from inside a match is that match");
        assert_eq!(step(&m, start, 1, false), Some((2, true)));
        assert_eq!(step(&[] as &[Range<i32>], start, 0, true), None);
    }

    #[test]
    fn replace_copies_annotated_captures_in_one_all_and_project() {
        for (source, pattern, template, expected) in [
            ("「夜行《やこう》の《《手紙》》だよ」", "「(.+?)」", "『$1』", "『夜行《やこう》の《《手紙》》だよ』"),
            ("｜夜行《やこう》", "(夜)(行)", "[$1$2]", "[｜夜行《やこう》]"),
            ("「｜ｶﾞ《が》と《《雨》》」", "「(ガ)と(?<x>雨)」", "＄${x}と$1$1", "＄《《雨》》と｜ｶﾞ《が》｜ｶﾞ《が》"),
            ("「母《はは》\n《《父》》」", r"「(.+\n.+)」", r"『\n$1』", "『\n母《はは》\n《《父》》』"),
            ("昨日「母《はは》\nと《《父》》」", r"「(.+)\nと(.+)」", r"$2\n$1", "昨日《《父》》\n母《はは》"),
        ] {
            let d = notation::read_document(source);
            let expected = notation::read_document(expected);
            let query = Query { text: pattern.into(), opts: QueryOptions { regex: true, ..Default::default() } };
            let m = Matcher::new(&query).unwrap();
            let range = m.document_matches(&d).pop().unwrap();
            let frag = m.replacement_in(&d, range.clone(), template).unwrap();
            let mut one = d.clone();
            edit::replace(&mut one, range, &frag, InsertMode::Paste);
            assert_eq!(one, expected, "{source}: one");
            let mut all = d.clone();
            assert_eq!(replace_all(&mut all, &m, template, None, &AssistState::default()).1, 1);
            assert_eq!(all, expected, "{source}: all");
            let t = ItemTexts { body: Some(&d), ..Default::default() };
            assert_eq!(plan_replace(&m, &t, &[Field::Text], template).body, Some(expected), "{source}: project");
        }
    }

    #[test]
    fn replacement_follows_the_span_rules() {
        let cases = [
            ("｜東京都《とうきょうと》", "京", "X", "｜東X都《とうきょうと》\n"),
            ("｜東京《とうきょう》都", "京都", "大阪", "東大阪\n"),
            ("《《強調文》》の", "文の", "X", "《《強調》》X\n"),
        ];
        for (text, find, with, after) in cases {
            let mut d = notation::read_document(text);
            replace_all(&mut d, &Matcher::new(&Query::new(find)).unwrap(), with, None, &AssistState::default());
            assert_eq!(notation::write_document(&d), after, "{text}: {find} → {with}");
        }
    }

    #[test]
    fn project_search_finds_readings_when_asked() {
        let body = notation::read_document("昔、｜東京《とうきょう》にて");
        let t = ItemTexts { body: Some(&body), ..ItemTexts::default() };
        let q = Query::new("きょう");
        assert!(search_item(&Matcher::new(&q).unwrap(), &t, &[Field::Text]).is_empty());
        let m = Matcher::new(&Query { opts: QueryOptions { include_ruby: true, ..q.opts }, ..q }).unwrap();
        assert!(m.includes_ruby());
        let hits = search_item(&m, &t, &[Field::Text]);
        assert_eq!(hits.len(), 1);
        let h = &hits[0];
        assert!(h.ruby);
        assert_eq!(&body.para(0).text[h.range.clone()], "東京");
        assert_eq!(h.excerpt, "昔、東京《とうきょう》にて");
        assert_eq!(&h.excerpt[h.highlight.clone()], "東京《とうきょう》");
    }

    #[test]
    fn replace_in_project_is_planned_per_field() {
        let body = notation::read_document("猫が鳴く。\n｜子猫《こねこ》");
        let t = ItemTexts { title: "猫", body: Some(&body), synopsis: "白い猫", notes: "犬", keywords: vec!["猫"] };
        let ruby = QueryOptions { include_ruby: true, ..Default::default() };
        let m = Matcher::new(&Query { text: "猫".into(), opts: ruby }).unwrap();
        let plan = plan_replace(&m, &t, &Field::ALL, "犬");
        assert_eq!(plan.title.as_deref(), Some("犬"));
        assert_eq!(notation::write_document(plan.body.as_ref().unwrap()), "犬が鳴く。\n｜子犬《こねこ》\n");
        assert_eq!(plan.synopsis.as_deref(), Some("白い犬"));
        assert_eq!(plan.notes, None, "no match, no change");
        let fields: Vec<Field> = plan.lines.iter().map(|l| l.field).collect();
        assert_eq!(fields, [Field::Title, Field::Text, Field::Text, Field::Synopsis]);
        let l = &plan.lines[1];
        assert_eq!((&l.excerpt[l.highlight.clone()], l.with.as_str()), ("猫", "犬"));
        let only_title = plan_replace(&m, &t, &[Field::Title], "犬");
        assert_eq!((only_title.body, only_title.lines.len()), (None, 1));
    }

    #[test]
    fn project_replacement_agrees_with_individual_edits() {
        let d = notation::read_document("猫子猫猫\nＡ猫Ａ猫猫\n｜子猫《こねこ》と猫\nか\u{3099}猫とか\u{3099}猫");
        let t = ItemTexts { body: Some(&d), ..Default::default() };
        let q = Query { text: "(猫|A|か)".into(), opts: QueryOptions { regex: true, ..Default::default() } };
        let m = Matcher::new(&q).unwrap();
        for template in ["", "犬", "$1犬", r"$1\n犬", "\u{3099}"] {
            let mut expected = d.clone();
            let (changes, count) = replace_all(&mut expected, &m, template, None, &AssistState::default());
            assert_eq!(expected.plain_text(), replace_plain(&d.plain_text(), &m, template));
            let preview = preview_replace(&m, &t, &Field::ALL, template);
            let plan = plan_replace(&m, &t, &Field::ALL, template);
            assert_eq!(preview.len(), count);
            assert_eq!(count, changes.iter().flat_map(Change::replacements).count());
            assert_eq!(plan.lines, preview);
            assert_eq!(plan.body, Some(expected));
        }
    }

    #[test]
    fn adjacent_matches_keep_the_original_boundaries_when_inserting_a_combining_mark() {
        let m = Matcher::new(&Query::new("雨")).unwrap();
        let d = Document::from_plain("雨雨");
        let mark = "\u{3099}";
        let expected = mark.repeat(2);
        assert_eq!(replace_plain(&d.plain_text(), &m, mark), expected);
        let mut edited = d.clone();
        replace_all(&mut edited, &m, mark, None, &AssistState::default());
        assert_eq!(edited.plain_text(), expected);
        let t = ItemTexts { body: Some(&d), ..Default::default() };
        assert_eq!(plan_replace(&m, &t, &[Field::Text], mark).body.unwrap().plain_text(), expected);
    }

    #[test]
    fn replacement_history_does_not_retain_a_paragraph_per_match() {
        let m = Matcher::new(&Query::new("雨")).unwrap();
        let mut d = Document::from_plain(&"雨".repeat(500));
        let (changes, count) = replace_all(&mut d, &m, "風", None, &AssistState::default());
        assert_eq!(count, 500);
        assert_eq!(d.plain_text(), "風".repeat(500));
        let retained: usize = changes.iter().map(|c| c.old.len() + c.new.len()).sum();
        assert_eq!(retained, 2);
        assert_eq!(changes.iter().flat_map(Change::replacements).count(), 500);
        for change in changes.iter().rev() {
            change.revert(&mut d);
        }
        assert_eq!(d.plain_text(), "雨".repeat(500));
    }

    #[test]
    fn a_match_replaced_by_itself_is_no_change() {
        let m = Matcher::new(&Query::new("cat")).unwrap();
        let same = notation::read_document("｜cat《キャット》");
        assert!(m.replacement_in(&same, Pos::default()..same.end(), "cat").is_none());
        let t = ItemTexts { title: "cat", body: Some(&same), ..Default::default() };
        assert_eq!(plan_replace(&m, &t, &Field::ALL, "cat"), ItemReplace::default());
        let mixed = notation::read_document("｜cat《キャット》 Cat");
        let t = ItemTexts { body: Some(&mixed), ..Default::default() };
        let plan = plan_replace(&m, &t, &[Field::Text], "cat");
        assert_eq!(plan.lines.len(), 1);
        assert_eq!(notation::write_document(plan.body.as_ref().unwrap()), "｜cat《キャット》 cat\n", "the ruby stays");
    }

    #[test]
    fn a_part_of_a_character_is_no_match() {
        let count = |q: &str, text: &str| {
            let m = Matcher::new(&Query::literal(q)).unwrap();
            m.subject(text).ranges().count()
        };
        for (q, text, found) in [
            ("e", "e\u{301}e", 1),
            ("e\u{301}", "e\u{301}e", 1),
            ("か", "か\u{3099}か", 1),
            ("か\u{3099}", "か\u{3099}か", 1),
            ("👩", "👩\u{200d}💻と👩", 1),
            ("葛", "葛\u{e0100}と葛", 1),
        ] {
            assert_eq!(count(q, text), found, "{q:?} in {text:?}");
        }
        let doc = notation::read_document("か\u{3099}か\n");
        let m = Matcher::new(&Query::literal("か")).unwrap();
        let plan = plan_replace(&m, &ItemTexts { body: Some(&doc), ..Default::default() }, &[Field::Text], "き");
        assert_eq!(notation::write_document(plan.body.as_ref().unwrap()), "か\u{3099}き\n", "no がき made of a き and a mark");
    }

    #[test]
    fn saved_filter_fast_scan_agrees_with_full_document_search() {
        let saved = concat!(
            "　｜東京《とうきょう》の空。\n",
            "\n",
            "　PeterとＰｅｔｅｒと｜P《ぴ》eterと《《Pe》》ter。\n",
            "　さようなら、サヨウナラ、ｻﾖｳﾅﾗ、｜さ《さ》ようなら、《《さ》》ようなら。\n",
            "　ざわざわ、ザワザワ、ｻﾞﾜｻﾞﾜ、｜ざ《ざ》わざわ。\n",
            "　𠮷とe\u{0301}とKeepとſleep。\n",
        );
        let doc = notation::read_document(saved);
        let folded = QueryOptions { fold_kana: true, ..Default::default() };
        for q in [
            Query::new("東京"),
            Query { text: "Peter".into(), opts: folded },
            Query { text: "さようなら".into(), opts: folded },
            Query { text: "ざわざわ".into(), opts: folded },
            Query { text: "keep".into(), opts: folded },
            Query { text: "sleep".into(), opts: folded },
            Query { text: "の".into(), opts: folded },
        ] {
            let m = Matcher::new(&q).unwrap();
            let plain = search_item(&m, &ItemTexts { body: Some(&doc), ..Default::default() }, &[Field::Text]);
            let fast = collect_hits(
                &m,
                &ItemTexts::default(),
                &[Field::Text],
                Some(Unparsed::Notation(saved)),
                usize::MAX,
            );
            assert_eq!(fast, plain, "query {q:?}");
        }
    }
}
