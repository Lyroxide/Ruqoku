use crate::{Hit, ScanError, context::numeral};
use ruqoku_core::doc::{Document, SpanKind};
use unicode_script::{Script, UnicodeScript};
use unicode_segmentation::UnicodeSegmentation;

pub(crate) fn han(c: char) -> bool {
    c.script() == Script::Han
}

// Readings can rule out a comparison or corroborate a boundary. They never
// contribute characters or override the author's own spelling groups.
#[derive(Clone, Copy)]
enum Reading {
    Different,
    Phrase,
    Unit,
    Clock,
    Stem,
}

fn reading_guard(base: &str, reading: &str) -> Option<Reading> {
    if reading.len() > 144 {
        return None;
    }
    let different = match base {
        "体" | "身体" | "躰" => {
            !matches!(reading, "からだ" | "カラダ")
                && (1..=48).contains(&reading.len())
                && reading.chars().all(|c| matches!(c, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | 'ー'))
        }
        "一人" => matches!(reading, "いちにん" | "かたわれ"),
        "二人" => reading == "ににん",
        "一言" => matches!(reading, "いちごん" | "いちげん"),
        "掌" => matches!(reading, "たなごころ" | "たなごゝろ"),
        "何故" => matches!(reading, "なにゆえ" | "なにゆへ"),
        "何時" => matches!(reading, "なんじ" | "なんどき"),
        "今" => reading == "こん",
        "皆" => matches!(reading, "かい" | "カイ"),
        "行" => matches!(reading, "い" | "ゆ"),
        "初" => reading == "そ",
        _ => false,
    };
    if different {
        Some(Reading::Different)
    } else if base.chars().nth(2).is_some()
        && (reading.contains(han) || reading.chars().all(|c| matches!(c, 'ァ'..='ヺ' | 'ー' | '・')))
    {
        // Fiction often assigns one alternate reading to a whole expression.
        // This isn't evidence for the pronunciation of words *inside* it.
        Some(Reading::Phrase)
    } else if matches!(base.chars().take(4).count(), 1..=3)
        && base.chars().all(han)
        && reading.chars().all(|c| matches!(c,'ぁ'..='ゖ'|'ァ'..='ヺ'|'ー'))
    {
        if base.chars().nth(1).is_none() {
            Some(Reading::Stem)
        } else if base.starts_with(numeral) && base.ends_with('時') && reading.ends_with(['じ', 'ジ']) {
            Some(Reading::Clock)
        } else {
            Some(Reading::Unit)
        }
    } else {
        None
    }
}

type Position = (usize, usize);

struct Mark {
    start: Position,
    end: usize,
    kind: Reading,
    kana_start: u32,
    kana_len: u8,
}

#[derive(Default)]
pub(crate) struct Readings {
    marks: Vec<Mark>,
    // One scratch buffer per document, only for optional pack comparisons.
    kana: String,
}

pub(crate) fn kana(c: char) -> bool {
    matches!(c, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | 'ー')
}

fn reading_key(c: char) -> char {
    let c = if ('ァ'..='ヶ').contains(&c) {
        char::from_u32(c as u32 - ('ァ' as u32 - 'ぁ' as u32)).unwrap()
    } else {
        c
    };
    // Some print editions use full-sized kana throughout their ruby.
    match c {
        'ぁ' => 'あ',
        'ぃ' => 'い',
        'ぅ' => 'う',
        'ぇ' => 'え',
        'ぉ' => 'お',
        'ゃ' => 'や',
        'ゅ' => 'ゆ',
        'ょ' => 'よ',
        'っ' => 'つ',
        'ゎ' => 'わ',
        _ => c,
    }
}

impl Readings {
    pub fn from_document(scene: usize, doc: &Document, with_pack: bool) -> Result<Self, ScanError> {
        let mut hints = Self::default();
        // The per-document limit also bounds all paragraph, byte and kana offsets in hits and marks.
        let mut bytes = doc.len() - 1;
        let mut account = |s: &str| -> Result<(), ScanError> {
            bytes += s.len();
            if bytes > 64 * 1024 * 1024 {
                return Err(ScanError::TooLarge(scene));
            }
            if s.contains('\0') {
                return Err(ScanError::Nul(scene));
            }
            Ok(())
        };
        for (p, para) in doc.paragraphs().iter().enumerate() {
            account(&para.text)?;
            for span in &para.spans {
                let SpanKind::Ruby(ruby) = &span.kind else { continue };
                account(ruby)?;
                let Some(kind) = reading_guard(&para.text[span.range()], ruby) else { continue };
                if !with_pack && matches!(kind, Reading::Stem) {
                    continue;
                }
                hints.marks.push(Mark {
                    start: (p, span.start),
                    end: span.end,
                    kind,
                    kana_start: hints.kana.len() as u32,
                    kana_len: ruby.len() as u8,
                });
                if with_pack {
                    hints.kana.push_str(ruby);
                }
            }
        }
        Ok(hints)
    }

    pub fn units<'a>(&self, doc: &'a Document) -> impl Iterator<Item = &'a str> {
        self.marks
            .iter()
            .filter_map(move |m| matches!(m.kind, Reading::Unit).then(|| &doc.para(m.start.0).text[m.start.1..m.end]))
    }

    fn at(&self, p: usize, a: usize) -> Option<&Mark> {
        self.marks.binary_search_by_key(&(p, a), |m| m.start).ok().map(|i| &self.marks[i])
    }

    pub fn clock(&self, p: usize, a: usize) -> bool {
        self.at(p, a).is_some_and(|m| matches!(m.kind, Reading::Clock))
    }

    pub fn conflicts(&self, hit: Hit, word: &str, forms: &[&str]) -> bool {
        // Compare only fully pronounced tokens: one complete ruby, possibly
        // followed by literal okurigana. Never transfer a reading to other hits.
        if self.kana.is_empty() || !forms[0].chars().all(kana) {
            return false;
        }
        let Some(mark) = self.at(hit.paragraph as usize, hit.start as usize) else {
            return false;
        };
        let Some(tail) = word.get(mark.end - mark.start.1..) else {
            return false;
        };
        let start = mark.kana_start as usize;
        let reading = &self.kana[start..start + mark.kana_len as usize];
        if !tail.chars().all(kana) || !reading.chars().all(kana) {
            return false;
        }
        !forms.iter().any(|form| form.chars().map(reading_key).eq(reading.chars().chain(tail.chars()).map(reading_key)))
    }

    pub fn veto(&self, p: usize, a: usize, b: usize) -> bool {
        let i = self.marks.partition_point(|m| m.start <= (p, a));
        let Some(m) = self.marks[..i].last() else {
            return false;
        };
        let (line, start) = m.start;
        line == p
            && match m.kind {
                Reading::Different => a == start,
                Reading::Phrase => b <= m.end && (a > start || b < m.end),
                Reading::Unit | Reading::Clock | Reading::Stem => false,
            }
    }
}

#[derive(Default, Debug, Clone, Copy)]
pub struct Counts {
    pub letters: usize,
    pub kanji: usize,
    pub sentences: usize,
}

impl Counts {
    pub fn add(&mut self, other: Counts) {
        self.letters += other.letters;
        self.kanji += other.kanji;
        self.sentences += other.sentences;
    }

    // Distances between phrases use the same visible-letter denominator as ratios.
    pub(crate) fn measure(&mut self, part: &str, positions: &mut Vec<u32>) {
        positions.clear();
        let start = self.letters;
        for (byte, g) in part.grapheme_indices(true) {
            let first = g.chars().next().unwrap();
            let position = (self.letters - start) as u32;
            positions.resize(byte + g.len(), position);
            if first.is_alphanumeric() {
                self.letters += 1;
                self.kanji += usize::from(han(first));
            }
        }
        positions.push((self.letters - start) as u32);
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Part<'a> {
    pub paragraph: usize,
    pub offset: usize,
    pub text: &'a str,
    pub quoted: bool,
    pub stream: usize,
    pub before_quote: bool,
    pub next_line_quoted: bool,
    pub after_question: bool,
}

pub(crate) fn number_line(s: &str) -> bool {
    let s = s.trim();
    !s.is_empty() && s.chars().all(numeral)
}

#[derive(Clone, Copy)]
struct Quote {
    open: Position,
    close: Option<Position>,
}

#[derive(Default)]
pub(crate) struct Marks {
    pub unmatched: Vec<Hit>,
    pub continued: Vec<Hit>,
    pub dash: Vec<Hit>,
}

fn mark(scene: usize, (p, i): Position, quoted: bool) -> Hit {
    Hit { scene: scene as u32, paragraph: p as u32, start: i as u32, end: (i + '「'.len_utf8()) as u32, quoted }
}

// Some editions use ── in place of 「. Only propose a pair when
// the first bracket on the line is a genuinely unmatched closer.
fn dash_opener(prefix: &str, close: Hit) -> Option<(usize, Hit)> {
    let text = prefix.trim_start();
    let start = prefix.len() - text.len();
    let (kind, dash) = ["──", "――"].into_iter().enumerate().find(|(_, dash)| text.starts_with(dash))?;
    let body = &text[dash.len()..];
    if body.starts_with(['─', '―']) || !body.chars().any(char::is_alphanumeric) {
        return None;
    }
    Some((kind, Hit { start: start as u32, end: (start + dash.len()) as u32, quoted: true, ..close }))
}

// Some editions reopen a long quotation at each paragraph or numbered
// section. Require two dangling line-initial openers and a final real pair.
// A single missing 」 followed by another speaker must stay a warning.
fn continuations(scene: usize, doc: &Document, quotes: &mut [Quote], marks: &mut Marks) {
    let lines = doc.paragraphs();
    let mut pending = Vec::<usize>::new();
    let mut sections = false;
    for i in 0..quotes.len() {
        let Quote { open: (p, byte), close } = quotes[i];
        if !lines[p].text[..byte].trim().is_empty() {
            if close.is_none() {
                pending.clear();
            }
            continue;
        }
        let section = p > 0
            && lines[p - 1].text.trim().is_empty()
            && lines[..p].iter().rev().find(|s| !s.text.trim().is_empty()).is_some_and(|s| number_line(&s.text));
        if let Some(&prev) = pending.last() {
            if sections && !section && close.is_some() {
                // Standalone dialogue inside a letter is not its final section.
                continue;
            }
            if sections != section
                || (!sections && lines[quotes[prev].open.0 + 1..p].iter().any(|s| s.text.trim().is_empty()))
            {
                pending.clear();
            }
        }
        if close.is_none() {
            sections = section;
            pending.push(i);
        } else {
            if pending.len() >= 2 {
                quotes[pending[0]].close = close;
                for j in pending[1..].iter().copied().chain([i]) {
                    marks.continued.push(mark(scene, quotes[j].open, true));
                }
            }
            pending.clear();
        }
    }
}

// A title or a skill name isn't evidence that every 『 or 《 marks speech.
// Consider only single, complete lines with no nested corner quotes.
fn line_pair(line: &str) -> Option<(usize, usize, char, char)> {
    let trimmed = line.trim();
    let a = line.len() - line.trim_start().len();
    let (open, close) = (trimmed.chars().next()?, trimmed.chars().next_back()?);
    if !matches!((open, close), ('「', '』') | ('『', '」') | ('『', '』') | ('《', '》')) {
        return None;
    }
    let inner = &trimmed[open.len_utf8()..trimmed.len() - close.len_utf8()];
    if inner.contains(['「', '」', '『', '』']) || open == '《' && inner.contains(['《', '》']) {
        return None;
    }
    Some((a, a + trimmed.len() - close.len_utf8(), open, close))
}

/// Keep matched pairs even when an earlier opener was never closed.
pub(crate) fn visit(
    scene: usize,
    doc: &Document,
    infer: bool,
    extra_quotes: bool,
    mut emit: impl FnMut(Part<'_>) -> Result<(), ScanError>,
) -> Result<Marks, ScanError> {
    let mut quotes = Vec::new();
    let mut stack = Vec::new();
    let mut marks = Marks::default();
    let mut dashes = [Vec::new(), Vec::new()];
    for (p, para) in doc.paragraphs().iter().enumerate() {
        let line = &para.text;
        if (infer || extra_quotes)
            && let Some((a, b, open, close)) = line_pair(line)
        {
            // Do not pair two swapped brackets chapters apart and turn
            // the narration between them into a single dialogue turn.
            if infer && matches!((open, close), ('「', '』') | ('『', '」')) {
                marks.unmatched.push(mark(scene, (p, if open == '「' { a } else { b }), false));
                continue;
            }
            if extra_quotes
                && matches!((open, close), ('『', '』') | ('《', '》'))
                && line.contains(['。', '！', '？', '!', '?', '‼', '⁇', '⁈', '⁉'])
            {
                quotes.push(Quote { open: (p, a), close: Some((p, b)) });
                continue;
            }
        }
        for (n, (i, bracket)) in line.match_indices(['「', '」']).enumerate() {
            if bracket == "「" {
                stack.push(quotes.len());
                quotes.push(Quote { open: (p, i), close: None });
            } else if let Some(index) = stack.pop() {
                quotes[index].close = Some((p, i));
            } else {
                let close = mark(scene, (p, i), false);
                if infer
                    && n == 0
                    && let Some((kind, open)) = dash_opener(&line[..i], close)
                {
                    dashes[kind].push((open, close));
                } else {
                    marks.unmatched.push(close);
                }
            }
        }
    }
    if infer && stack.len() >= 2 {
        // Only outer pairs can terminate a continuation.
        let mut through = None;
        quotes.retain(|q| {
            if through.is_some_and(|end| q.open < end) {
                return false;
            }
            through = q.close;
            true
        });
        continuations(scene, doc, &mut quotes, &mut marks);
    }
    let mut boundaries = Vec::<Hit>::new();
    for quote in quotes {
        if boundaries.last().is_some_and(|end| quote.open < (end.paragraph as usize, end.start as usize)) {
            continue;
        }
        if let Some(close) = quote.close {
            boundaries.extend([mark(scene, quote.open, true), mark(scene, close, false)]);
        } else {
            marks.unmatched.push(mark(scene, quote.open, false));
        }
    }
    for pairs in dashes {
        if pairs.len() < 3 {
            marks.unmatched.extend(pairs.into_iter().map(|(_, close)| close));
        } else {
            for (open, close) in pairs {
                marks.dash.push(open);
                boundaries.extend([open, close]);
            }
        }
    }
    if !marks.dash.is_empty() {
        marks.dash.sort_unstable_by_key(|h| h.paragraph);
        boundaries.sort_unstable_by_key(|h| (h.paragraph, h.start));
    }
    marks.unmatched.sort_unstable_by_key(|h| (h.paragraph, h.start));
    let mut boundaries = boundaries.into_iter().peekable();
    let mut quoted = false;
    let mut stream = 0;
    for (paragraph, para) in doc.paragraphs().iter().enumerate() {
        let line = &para.text;
        if line.trim().is_empty() {
            stream += 1;
            continue;
        }
        let mut offset = 0;
        loop {
            let next = boundaries.next_if(|h| h.paragraph as usize == paragraph);
            let end = next.map_or(line.len(), |h| h.start as usize);
            if offset < end {
                emit(Part {
                    paragraph,
                    offset,
                    text: &line[offset..end],
                    quoted,
                    stream,
                    before_quote: next.is_some() && !quoted,
                    next_line_quoted: next.is_none()
                        && boundaries.peek().is_some_and(|h| {
                            h.quoted
                                && h.paragraph as usize == paragraph + 1
                                && doc.para(paragraph + 1).text[..h.start as usize].trim().is_empty()
                        }),
                    after_question: !quoted
                        && line[..offset].strip_suffix(['」', '』', '》']).is_some_and(|s| s.ends_with(['？', '?'])),
                })?;
            }
            let Some(boundary) = next else { break };
            offset = boundary.end as usize;
            quoted = boundary.quoted;
            stream += 1;
        }
    }
    Ok(marks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_document_limit_includes_paragraph_breaks_and_identifies_the_source() {
        let line = std::sync::Arc::new(ruqoku_core::doc::Paragraph::new("x".repeat(64 * 1024 - 1)));
        let mut lines = vec![line; 1024];
        lines.push(Default::default());
        let exact = Document::from_arcs(lines.clone());
        assert!(Readings::from_document(3, &exact, false).is_ok());
        lines.push(Default::default());
        let over = Document::from_arcs(lines);
        assert!(matches!(Readings::from_document(3, &over, false), Err(ScanError::TooLarge(3))));
    }

    #[test]
    fn balanced_only() {
        let mut parts = Vec::new();
        let bad =
            visit(0, &Document::from_plain("風。「一\n『二』「三」」四。「五\n六"), true, false, |p| {
                parts.push((p.quoted, p.text.to_owned()));
                Ok(())
            })
            .unwrap();
        assert_eq!(bad.unmatched.len(), 1);
        assert_eq!(
            parts.iter().map(|(q, s)| (*q, s.as_str())).collect::<Vec<_>>(),
            [(false, "風。"), (true, "一"), (true, "『二』「三」"), (false, "四。「五"), (false, "六")]
        );
    }
}
