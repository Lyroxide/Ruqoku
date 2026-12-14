//! Find, replace and project search.
//!
//! Search runs over each paragraph's base text, so a word matches even where
//! part of it carries ruby. Width and kana folding search a
//! normalised shadow of the text and map matches back through an offset map.
//! Every query, literal or not, is compiled for the `regex` crate,
//! whose engine runs in linear time.

use std::collections::HashSet;
use std::ops::Range;

use regex::{Regex, RegexBuilder};

use crate::doc::{Document, Paragraph, Pos, SpanKind};
use crate::edit::{self, Change, InsertMode};
use crate::project::{BodyFile, ItemId, ItemKind, PlainFile, Project, TextKind};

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

impl QueryOptions {
    pub fn into_query(self, text: String) -> Query {
        Query {
            text,
            match_case: self.match_case,
            fold_width: self.fold_width,
            fold_kana: self.fold_kana,
            regex: self.regex,
            include_ruby: self.include_ruby,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    pub text: String,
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

impl Default for Query {
    fn default() -> Self {
        QueryOptions::default().into_query(String::new())
    }
}

impl Query {
    pub fn new(text: &str) -> Query {
        Query { text: text.to_string(), ..Query::default() }
    }

    pub fn options(&self) -> QueryOptions {
        QueryOptions {
            match_case: self.match_case,
            fold_width: self.fold_width,
            fold_kana: self.fold_kana,
            regex: self.regex,
            include_ruby: self.include_ruby,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum QueryError {
    #[error("the search text is empty")]
    Empty,
    #[error("invalid regular expression: {0}")]
    Invalid(String),
}

impl QueryError {
    pub fn key(&self) -> &'static str {
        match self {
            QueryError::Empty => "find.error.empty",
            QueryError::Invalid(_) => "find.error.invalid",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Matcher {
    re: Regex,
    regex: bool,
    fold_width: bool,
    fold_kana: bool,
    include_ruby: bool,
}

const CONTEXT: usize = 20;

struct Shadow {
    text: String,
    from: Vec<(u32, u32)>,
}

impl Shadow {
    fn new(s: &str, width: bool, kana: bool) -> Shadow {
        let mut text = String::with_capacity(s.len());
        let mut from = Vec::with_capacity(s.len());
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
            let before = text.len();
            text.push(out);
            for _ in before..text.len() {
                from.push((i as u32, end as u32));
            }
        }
        Shadow { text, from }
    }

    fn fold_text_only(s: &str, width: bool, kana: bool) -> String {
        let mut text = String::with_capacity(s.len());
        let mut chars = s.chars().peekable();
        while let Some(c) = chars.next() {
            let mut out = c;
            if width {
                out = fold_width(c);
                if let Some(&next) = chars.peek()
                    && let Some(v) = voiced(out, next)
                {
                    out = v;
                    chars.next();
                }
            }
            if kana {
                out = fold_kana(out);
            }
            text.push(out);
        }
        text
    }

    fn original(&self, r: Range<usize>) -> Range<usize> {
        if r.start >= self.from.len() {
            let end = self.from.last().map_or(0, |f| f.1 as usize);
            return end..end;
        }
        let start = self.from[r.start].0 as usize;
        let end = if r.end > r.start { self.from[r.end - 1].1 as usize } else { start };
        start..end
    }
}

pub(crate) fn fold_width(c: char) -> char {
    match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFF01 + 0x21).unwrap_or(c),
        '\u{3000}' => ' ',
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
    let k = base as u32;
    match mark {
        '\u{FF9E}' if base == 'ウ' => Some('ヴ'),
        '\u{FF9E}' if "カキクケコサシスセソタチツテトハヒフヘホ".contains(base) => char::from_u32(k + 1),
        '\u{FF9F}' if "ハヒフヘホ".contains(base) => char::from_u32(k + 2),
        _ => None,
    }
}

pub(crate) fn fold_kana(c: char) -> char {
    match c {
        '\u{30A1}'..='\u{30F6}' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
        _ => c,
    }
}

fn fold_regex_pattern_escaping_folded_ascii(text: &str, fold_w: bool, fold_k: bool) -> String {
    let mut pattern = String::new();
    for c in text.chars() {
        let w = if fold_w { fold_width(c) } else { c };
        let k = if fold_k { fold_kana(w) } else { w };
        if w != c && k.is_ascii() {
            pattern.push_str(&regex::escape(&k.to_string()));
        } else {
            pattern.push(k);
        }
    }
    pattern
}

fn can_result_from_fold_width(c: char) -> bool {
    matches!(c, ' '..='~' | '。' | '「' | '」' | '、' | '・' | 'ー' | '\u{3099}' | '\u{309A}' | '\u{30A1}'..='\u{30F6}')
}

impl Matcher {
    pub fn new(q: &Query) -> Result<Matcher, QueryError> {
        if q.text.is_empty() {
            return Err(QueryError::Empty);
        }
        let mut fold_width = q.fold_width;
        let pattern = if q.regex {
            fold_regex_pattern_escaping_folded_ascii(&q.text, q.fold_width, q.fold_kana)
        } else {
            let folded = Shadow::fold_text_only(&q.text, q.fold_width, q.fold_kana);
            // A literal query with no characters that width-folding can ever produce
            // matches identically on the raw text, skipping the shadow allocation.
            if fold_width && !q.fold_kana && !folded.chars().any(can_result_from_fold_width) {
                fold_width = false;
            }
            regex::escape(&folded)
        };
        let re = RegexBuilder::new(&pattern)
            .case_insensitive(!q.match_case)
            .size_limit(1 << 22)
            .build()
            .map_err(|e| QueryError::Invalid(e.to_string()))?;
        Ok(Matcher {
            re,
            regex: q.regex,
            fold_width,
            fold_kana: q.fold_kana,
            include_ruby: q.include_ruby,
        })
    }

    pub fn includes_ruby(&self) -> bool {
        self.include_ruby
    }

    fn needs_shadow(&self) -> bool {
        self.fold_width || self.fold_kana
    }

    fn shadow(&self, s: &str) -> Shadow {
        Shadow::new(s, self.fold_width, self.fold_kana)
    }

    /// Whether `s` holds a match, an empty one too, as `^$` finds in an empty
    /// field.
    pub fn is_match(&self, s: &str) -> bool {
        if !self.needs_shadow() {
            return self.re.is_match(s);
        }
        let folded = Shadow::fold_text_only(s, self.fold_width, self.fold_kana);
        self.re.is_match(&folded)
    }

    /// The matches in `s`, as byte ranges of `s`. Empty matches are skipped.
    pub fn find_in(&self, s: &str) -> Vec<Range<usize>> {
        if !self.needs_shadow() {
            return self.re.find_iter(s).filter(|m| !m.is_empty()).map(|m| m.range()).collect();
        }
        let folded = Shadow::fold_text_only(s, self.fold_width, self.fold_kana);
        if !self.re.is_match(&folded) {
            return Vec::new();
        }
        let sh = self.shadow(s);
        self.re.find_iter(&sh.text).filter(|m| !m.is_empty()).map(|m| sh.original(m.range())).collect()
    }

    #[cfg(test)]
    pub fn find_in_document(&self, d: &Document) -> Vec<Range<Pos>> {
        let mut out = Vec::new();
        for (i, p) in d.paragraphs().iter().enumerate() {
            for r in self.find_in(&p.text) {
                out.push(Pos::new(i, r.start)..Pos::new(i, r.end));
            }
        }
        out
    }

    #[cfg(test)]
    pub fn find_in_ruby(&self, d: &Document) -> Vec<(usize, usize, Range<usize>)> {
        let mut out = Vec::new();
        for (i, p) in d.paragraphs().iter().enumerate() {
            for (k, s) in p.spans.iter().enumerate() {
                if let SpanKind::Ruby(t) = &s.kind {
                    out.extend(self.find_in(t).into_iter().map(|r| (i, k, r)));
                }
            }
        }
        out
    }

    /// The replacement for the match at `range` of `s`. For a
    /// regular expression, `$1`, `${name}` and `$$` in `template` stand for
    /// groups of the match, taken from the original text.
    pub fn replacement(&self, s: &str, range: Range<usize>, template: &str) -> String {
        if !self.regex || !template.contains('$') {
            return template.to_string();
        }
        if !self.needs_shadow() {
            let Some(caps) = self.re.captures_at(s, range.start) else { return template.to_string() };
            return expand_template(template, |name| {
                let m = match name.parse::<usize>() {
                    Ok(n) => caps.get(n),
                    Err(_) => caps.name(name),
                };
                m.map(|m| s[m.range()].to_string()).unwrap_or_default()
            });
        }
        let sh = self.shadow(s);
        self.replacement_with_shadow(s, &sh, range, template)
    }

    fn replacement_with_shadow(&self, s: &str, sh: &Shadow, range: Range<usize>, template: &str) -> String {
        let a = sh.from.partition_point(|f| (f.0 as usize) < range.start);
        let Some(caps) = self.re.captures_at(&sh.text, a) else { return template.to_string() };
        expand_template(template, |name| {
            let m = match name.parse::<usize>() {
                Ok(n) => caps.get(n),
                Err(_) => caps.name(name),
            };
            m.map(|m| {
                let r = sh.original(m.range());
                s[r].to_string()
            })
            .unwrap_or_default()
        })
    }
}

fn expand_template(template: &str, group: impl Fn(&str) -> String) -> String {
    let mut out = String::new();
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
            out.push_str(&group(&r[..end]));
            rest = &r[end + 1..];
        } else {
            let n = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
            if n == 0 {
                out.push('$');
            } else {
                out.push_str(&group(&rest[..n]));
                rest = &rest[n..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Replaces every match in `d` and returns the changes, to
/// record as one undo step. Within `within`, when given, only.
pub fn replace_all(d: &mut Document, m: &Matcher, template: &str, within: Option<Range<Pos>>) -> Vec<Change> {
    let mut edits: Vec<(Range<Pos>, String)> = Vec::new();
    let needs_expand = m.regex && template.contains('$');
    for (i, p) in d.paragraphs().iter().enumerate() {
        let sh = if m.needs_shadow() { Some(m.shadow(&p.text)) } else { None };
        let matches: Vec<Range<usize>> = match &sh {
            Some(sh) => m.re.find_iter(&sh.text).filter(|x| !x.is_empty()).map(|x| sh.original(x.range())).collect(),
            None => m.re.find_iter(&p.text).filter(|x| !x.is_empty()).map(|x| x.range()).collect(),
        };
        for r in matches {
            let range = Pos::new(i, r.start)..Pos::new(i, r.end);
            if within.as_ref().is_some_and(|w| range.start < w.start || range.end > w.end) {
                continue;
            }
            let with = match (&sh, needs_expand) {
                (Some(sh), true) => m.replacement_with_shadow(&p.text, sh, r.clone(), template),
                _ => m.replacement(&p.text, r.clone(), template),
            };
            if with != p.text[r] {
                edits.push((range, with));
            }
        }
    }
    let mut changes = Vec::with_capacity(edits.len());
    for (range, with) in edits.into_iter().rev() {
        let e = edit::replace(d, range, &[Paragraph::new(with)], InsertMode::Typed);
        changes.push(e.change);
    }
    changes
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
    let mut out = String::new();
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
    /// The paragraph or line, and the range in it.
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

fn field_lines<'a>(t: &ItemTexts<'a>, f: Field) -> Vec<&'a str> {
    match f {
        Field::Title => vec![t.title],
        Field::Text => t.body.map_or_else(Vec::new, |d| d.paragraphs().iter().map(|p| p.text.as_str()).collect()),
        Field::Synopsis => t.synopsis.split('\n').collect(),
        Field::Notes => t.notes.split(crate::memos::SEPARATOR)
            .flat_map(|part| crate::memos::parse(part).text.split('\n')).collect(),
        Field::Keywords => t.keywords.clone(),
    }
}

/// The matches in one item, in the fields given, and in ruby
/// text when the query includes it.
pub fn search_item(m: &Matcher, t: &ItemTexts<'_>, fields: &[Field]) -> Vec<Hit> {
    let mut out = Vec::new();
    for &field in fields {
        let first = out.len();
        for (para, line) in field_lines(t, field).into_iter().enumerate() {
            for range in m.find_in(line) {
                let (excerpt, highlight) = excerpt(line, range.clone(), CONTEXT);
                out.push(Hit { field, para, range, excerpt, highlight, ruby: false });
            }
        }
        if field == Field::Text
            && m.include_ruby
            && let Some(d) = t.body
        {
            out.extend(ruby_hits(m, d));
            out[first..].sort_by_key(|h| (h.para, h.range.start, h.ruby));
        }
    }
    out
}

fn ruby_hits(m: &Matcher, d: &Document) -> Vec<Hit> {
    let mut out = Vec::new();
    for (para, p) in d.paragraphs().iter().enumerate() {
        for s in &p.spans {
            let SpanKind::Ruby(reading) = &s.kind else { continue };
            if m.find_in(reading).is_empty() {
                continue;
            }
            let (base, hl) = excerpt(&p.text, s.start..s.end, CONTEXT);
            let reading = format!("《{reading}》");
            let excerpt = format!("{}{reading}{}", &base[..hl.end], &base[hl.end..]);
            let highlight = hl.start..hl.end + reading.len();
            out.push(Hit { field: Field::Text, para, range: s.start..s.end, excerpt, highlight, ruby: true });
        }
    }
    out
}

/// One change of a replace in project, as its preview lists it: the
/// excerpt with the text replaced at `highlight`, and what replaces it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplaceLine {
    pub field: Field,
    pub para: usize,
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
}

/// Plans replacing the matches in the fields given. Keywords and ruby
/// text are searched but never replaced; in the body, a replacement keeps
/// the spans valid as any edit does.
pub fn plan_replace(m: &Matcher, t: &ItemTexts<'_>, fields: &[Field], template: &str) -> ItemReplace {
    let mut out = ItemReplace::default();
    for &field in fields {
        if field == Field::Keywords {
            continue;
        }
        let before = out.lines.len();
        for (para, line) in field_lines(t, field).into_iter().enumerate() {
            for range in m.find_in(line) {
                let with = m.replacement(line, range.clone(), template);
                if with == line[range.clone()] {
                    continue;
                }
                let (excerpt, highlight) = excerpt(line, range, CONTEXT);
                out.lines.push(ReplaceLine { field, para, excerpt, highlight, with });
            }
        }
        if out.lines.len() == before {
            continue;
        }
        match field {
            Field::Title => out.title = Some(replace_plain(t.title, m, template)),
            Field::Text => {
                if let Some(d) = t.body {
                    let mut d = d.clone();
                    replace_all(&mut d, m, template, None);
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

/// Replaces the matches in plain text, a synopsis or notes.
pub fn replace_plain(s: &str, m: &Matcher, template: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (i, line) in s.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let mut last = 0;
        for r in m.find_in(line) {
            out.push_str(&line[last..r.start]);
            out.push_str(&m.replacement(line, r.clone(), template));
            last = r.end;
        }
        out.push_str(&line[last..]);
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

/// The texts of an item that a search or a replace needs: open documents
/// as they are now, the rest to be read from their files, or from what the
/// save queue is about to write there, on a background thread.
pub struct TextSource {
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
        let body = if !wants(Field::Text) || !p.is_document(id) {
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
            id: id.clone(),
            title: it.title.clone(),
            keywords,
            body,
            synopsis: wants(Field::Synopsis).then(|| p.plain_file(id, TextKind::Synopsis)),
            notes: wants(Field::Notes).then(|| p.plain_file(id, TextKind::Notes)),
        })
    }

    /// Reads what is not in memory. A text that cannot be read is left out,
    /// and the answer says so.
    pub fn read(self) -> (ItemText, bool) {
        let mut failed = false;
        let body = match self.body {
            Body::None => None,
            Body::Open(d) => Some(d),
            Body::File(f) => match f.read() {
                Ok(b) => Some(b.doc),
                Err(_) => {
                    failed = true;
                    None
                }
            },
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
        (ItemText { id: self.id, title: self.title, keywords: self.keywords, body, synopsis, notes }, failed)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemResult {
    pub id: ItemId,
    pub hits: Vec<Hit>,
}

/// Reads and searches a batch of items; also says how many could not be read.
pub fn search_batch(batch: Vec<TextSource>, m: &Matcher, fields: &[Field]) -> (Vec<ItemResult>, usize) {
    let mut out = Vec::new();
    let mut failed = 0;
    for s in batch {
        let (t, bad) = s.read();
        failed += usize::from(bad);
        let hits = search_item(m, &t.texts(), fields);
        if !hits.is_empty() {
            out.push(ItemResult { id: t.id, hits });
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
    use crate::notation;

    fn find(q: Query, s: &str) -> Vec<&str> {
        let m = Matcher::new(&q).unwrap();
        m.find_in(s).into_iter().map(|r| &s[r]).collect()
    }

    #[test]
    fn width_and_kana_folding_map_back() {
        let q = Query::new("ABC");
        assert_eq!(find(q.clone(), "xＡＢＣx abc"), ["ＡＢＣ", "abc"]);
        assert_eq!(find(Query { match_case: true, ..q.clone() }, "ＡＢＣ abc"), ["ＡＢＣ"]);
        assert_eq!(find(Query { fold_width: false, ..q }, "ＡＢＣ ABC"), ["ABC"]);
        assert_eq!(find(Query::new("ガッコウ"), "ｶﾞｯｺｳへ"), ["ｶﾞｯｺｳ"]);
        assert_eq!(find(Query::new("パン"), "ﾊﾟﾝ"), ["ﾊﾟﾝ"]);
        assert_eq!(find(Query::new("ベル"), "ﾍﾞﾙ"), ["ﾍﾞﾙ"]);
        assert!(find(Query::new("ねこ"), "ネコ").is_empty());
        assert_eq!(find(Query { fold_kana: true, ..Query::new("ねこ") }, "ネコとねこ"), ["ネコ", "ねこ"]);
    }

    #[test]
    fn regex_is_linear_and_folds_safely() {
        let q = Query { regex: true, ..Query::new("（.）") };
        assert_eq!(find(q, "(あ)（い）"), ["(あ)", "（い）"]);
        assert!(matches!(Matcher::new(&Query { regex: true, ..Query::new("(") }), Err(QueryError::Invalid(_))));
        assert_eq!(Matcher::new(&Query::new("")).unwrap_err(), QueryError::Empty);
        let s = "a".repeat(10_000);
        let q = Query { regex: true, ..Query::new("(a*)*b") };
        assert!(find(q, &s).is_empty());
    }

    #[test]
    fn matches_cross_ruby_and_are_found_in_ruby() {
        let d = notation::read_document("｜東京《とうきょう》都");
        let m = Matcher::new(&Query::new("京都")).unwrap();
        assert_eq!(m.find_in_document(&d), [Pos::new(0, 3)..Pos::new(0, 9)]);
        let m = Matcher::new(&Query::new("きょう")).unwrap();
        assert!(m.find_in_document(&d).is_empty());
        assert_eq!(m.find_in_ruby(&d), [(0, 0, 6..15)]);
    }

    #[test]
    fn replace_all_keeps_spans_and_expands_groups() {
        let mut d = notation::read_document("猫と猫\n｜吾輩《わがはい》は猫");
        let m = Matcher::new(&Query::new("猫")).unwrap();
        let changes = replace_all(&mut d, &m, "犬", None);
        assert_eq!(changes.len(), 3);
        assert_eq!(notation::write_document(&d), "犬と犬\n｜吾輩《わがはい》は犬\n");
        let q = Query { regex: true, ..Query::new("(\\d+)年") };
        let m = Matcher::new(&q).unwrap();
        let s = "２０２６年";
        let r = m.find_in(s)[0].clone();
        assert_eq!(m.replacement(s, r, "$1/$$"), "２０２６/$");
        let m = Matcher::new(&Query::new("年")).unwrap();
        assert_eq!(m.replacement(s, m.find_in(s)[0].clone(), "$10"), "$10");
        let mut d = notation::read_document("一年\n二年");
        let within = Pos::new(1, 0)..Pos::new(1, 6);
        replace_all(&mut d, &Matcher::new(&Query::new("年")).unwrap(), "歳", Some(within));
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
    fn replacement_follows_the_span_rules() {
        let cases = [
            ("｜東京都《とうきょうと》", "京", "X", "｜東X都《とうきょうと》\n"),
            ("｜東京《とうきょう》都", "京都", "大阪", "東大阪\n"),
            ("《《強調文》》の", "文の", "X", "《《強調》》X\n"),
        ];
        for (text, find, with, after) in cases {
            let mut d = notation::read_document(text);
            replace_all(&mut d, &Matcher::new(&Query::new(find)).unwrap(), with, None);
            assert_eq!(notation::write_document(&d), after, "{text}: {find} → {with}");
        }
    }

    #[test]
    fn project_search_finds_readings_when_asked() {
        let body = notation::read_document("昔、｜東京《とうきょう》にて");
        let t = ItemTexts { body: Some(&body), ..ItemTexts::default() };
        let q = Query::new("きょう");
        assert!(search_item(&Matcher::new(&q).unwrap(), &t, &[Field::Text]).is_empty());
        let m = Matcher::new(&Query { include_ruby: true, ..q }).unwrap();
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
        let m = Matcher::new(&Query { include_ruby: true, ..Query::new("猫") }).unwrap();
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
    fn a_match_replaced_by_itself_is_no_change() {
        let m = Matcher::new(&Query { match_case: false, ..Query::new("cat") }).unwrap();
        let same = notation::read_document("cat");
        let t = ItemTexts { title: "cat", body: Some(&same), ..Default::default() };
        assert_eq!(plan_replace(&m, &t, &Field::ALL, "cat"), ItemReplace::default());
        let mixed = notation::read_document("｜cat《キャット》 Cat");
        let t = ItemTexts { body: Some(&mixed), ..Default::default() };
        let plan = plan_replace(&m, &t, &[Field::Text], "cat");
        assert_eq!(plan.lines.len(), 1);
        assert_eq!(notation::write_document(plan.body.as_ref().unwrap()), "｜cat《キャット》 cat\n", "the ruby stays");
    }
}
