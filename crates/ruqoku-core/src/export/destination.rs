use std::fmt::Write;

use super::{ExportOptions, ProblemKind};
use crate::doc::{Mark, Paragraph, SpanKind};
use crate::text::{self, BAR, OPEN_RUBY};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    Kakuyomu,
    Narou,
    AlphaPolis,
    Hameln,
    Pixiv,
    NovelUp,
    Tales,
    Note,
    Everystar,
    PlainReadings,
    PlainText,
}

impl Profile {
    pub const ALL: [Self; 11] = [
        Self::Kakuyomu,
        Self::Narou,
        Self::AlphaPolis,
        Self::Hameln,
        Self::Pixiv,
        Self::NovelUp,
        Self::Tales,
        Self::Note,
        Self::Everystar,
        Self::PlainReadings,
        Self::PlainText,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Kakuyomu => "profile.kakuyomu",
            Self::Narou => "profile.narou",
            Self::AlphaPolis => "profile.alpha_polis",
            Self::Hameln => "profile.hameln",
            Self::Pixiv => "profile.pixiv",
            Self::NovelUp => "profile.novel_up",
            Self::Tales => "profile.tales",
            Self::Note => "profile.note",
            Self::Everystar => "profile.everystar",
            Self::PlainReadings => "profile.plain_readings",
            Self::PlainText => "profile.plain_text",
        }
    }

    pub(super) fn destination(self) -> Destination {
        const STANDARD: Destination = Destination {
            ruby: Ruby::Bar,
            emphasis: Emphasis::Brackets,
            literals: Literals::Verbatim,
            limits: RubyLimits::Unknown,
            body: BodyLimit::None,
        };
        const KAKUYOMU: Destination = Destination {
            literals: Literals::EscapeBrackets,
            limits: RubyLimits::Fixed { base: 20, reading: 50 },
            ..STANDARD
        };
        match self {
            Self::Kakuyomu => KAKUYOMU,
            Self::Narou => Destination {
                emphasis: Emphasis::DotRuby,
                literals: Literals::Narou,
                limits: RubyLimits::Fixed { base: 10, reading: 10 },
                body: BodyLimit::Manuscript { min: 200, max: 70_000 },
                ..STANDARD
            },
            Self::AlphaPolis => {
                Destination { ruby: Ruby::Hash, body: BodyLimit::Input { min: 0, max: 100_000 }, ..STANDARD }
            }
            Self::Hameln => Destination {
                literals: Literals::Hameln,
                limits: RubyLimits::Hameln,
                emphasis: Emphasis::LimitedBrackets(100),
                body: BodyLimit::Input { min: 1_000, max: 150_000 },
                ..STANDARD
            },
            Self::Pixiv => Destination { ruby: Ruby::Pixiv, emphasis: Emphasis::Pixiv, ..STANDARD },
            Self::NovelUp => Destination {
                emphasis: Emphasis::DotRuby,
                limits: RubyLimits::Fixed { base: 50, reading: 50 },
                literals: Literals::EscapeBrackets,
                ..STANDARD
            },
            Self::Tales => Destination { literals: Literals::Tales, ..STANDARD },
            Self::Note => Destination { emphasis: Emphasis::DotRuby, ..STANDARD },
            Self::Everystar => Destination { body: BodyLimit::Input { min: 0, max: 100_000 }, ..KAKUYOMU },
            Self::PlainReadings => Destination { ruby: Ruby::Parentheses, emphasis: Emphasis::None, ..STANDARD },
            Self::PlainText => Destination { ruby: Ruby::None, emphasis: Emphasis::None, ..STANDARD },
        }
    }
}

pub(super) struct Destination {
    ruby: Ruby,
    emphasis: Emphasis,
    literals: Literals,
    limits: RubyLimits,
    pub body: BodyLimit,
}

pub(super) enum BodyLimit {
    None,
    Manuscript { min: usize, max: usize },
    Input { min: usize, max: usize },
}

enum RubyLimits {
    Unknown,
    Fixed { base: usize, reading: usize },
    Hameln,
}

enum Ruby {
    Bar,
    Hash,
    Pixiv,
    Parentheses,
    None,
}

enum Emphasis {
    Brackets,
    LimitedBrackets(usize),
    DotRuby,
    Pixiv,
    None,
}

enum Literals {
    Verbatim,
    Tales,
    EscapeBrackets,
    Narou,
    Hameln,
}

impl Ruby {
    fn write(&self, base: &str, reading: &str, out: &mut String) {
        match self {
            Self::Bar => write!(out, "｜{base}《{reading}》"),
            Self::Hash => write!(out, "#{base}__{reading}__#"),
            Self::Pixiv => write!(out, "[[rb:{base} > {reading}]]"),
            Self::Parentheses => write!(out, "{base}（{reading}）"),
            Self::None => write!(out, "{base}"),
        }
        .unwrap();
    }
}

impl Literals {
    fn write(&self, s: &str, out: &mut String) {
        match self {
            Self::Verbatim | Self::Tales => out.push_str(s),
            Self::Hameln => {
                let mut parts = s.split("《《");
                out.push_str(parts.next().unwrap());
                for part in parts {
                    out.push_str("《！《");
                    out.push_str(part);
                }
            }
            Self::EscapeBrackets | Self::Narou => {
                for (i, c) in s.char_indices() {
                    if c == OPEN_RUBY || (matches!(self, Self::Narou) && implicit_reading(s, i, c)) {
                        out.push(BAR);
                    }
                    out.push(c);
                }
            }
        }
    }
}

fn implicit_reading(s: &str, i: usize, c: char) -> bool {
    let close = match c {
        '（' => '）',
        '(' => ')',
        _ => return false,
    };
    if !s[..i].ends_with(text::is_kanji) {
        return false;
    }
    for (n, ch) in s[i + c.len_utf8()..].chars().take(11).enumerate() {
        if ch == close {
            return n > 0;
        }
        if !text::is_kana(ch) {
            break;
        }
    }
    false
}

impl Destination {
    pub(super) fn write(&self, p: &Paragraph, opts: &ExportOptions, out: &mut String) {
        let mut pos = 0;
        for s in &p.spans {
            self.literals.write(&p.text[pos..s.start], out);
            let base = &p.text[s.range()];
            match &s.kind {
                SpanKind::Ruby(r) => self.ruby.write(base, r, out),
                SpanKind::Emphasis(m) => self.write_emphasis(base, *m, opts, out),
            }
            pos = s.end;
        }
        self.literals.write(&p.text[pos..], out);
    }

    fn dot(&self, mark: Mark, opts: &ExportOptions) -> Option<char> {
        match mark {
            Mark::Explicit(m) if opts.keep_explicit_marks => Some(m.char()),
            _ if matches!(self.emphasis, Emphasis::DotRuby) => Some(opts.narou_emphasis),
            _ => None,
        }
    }

    fn write_emphasis(&self, base: &str, mark: Mark, opts: &ExportOptions, out: &mut String) {
        match self.emphasis {
            Emphasis::None => return out.push_str(base),
            Emphasis::Pixiv => {
                let dot = match mark {
                    Mark::Standard => '﹅',
                    Mark::Explicit(m) => m.char(),
                };
                return write!(out, "[[emphasismark:{base}>{dot}]]").unwrap();
            }
            _ => {}
        }
        if let Some(dot) = self.dot(mark, opts) {
            let mut buf = [0; 4];
            let reading = dot.encode_utf8(&mut buf);
            for (_, g) in text::graphemes(base) {
                if text::is_whitespace_cluster(g) || text::is_punctuation(g.chars().next().unwrap()) {
                    out.push_str(g);
                } else {
                    self.ruby.write(g, reading, out);
                }
            }
        } else {
            out.push_str("《《");
            if let Emphasis::LimitedBrackets(max) = self.emphasis {
                for (i, (_, g)) in text::graphemes(base).enumerate() {
                    if i != 0 && i % max == 0 {
                        out.push_str("》》《《");
                    }
                    out.push_str(g);
                }
            } else {
                out.push_str(base);
            }
            out.push_str("》》");
        }
    }

    fn check_ruby(&self, base: &str, reading: &str, mut report: impl FnMut(ProblemKind)) {
        let reserved = |v: &str| match self.ruby {
            Ruby::Pixiv => v.contains(['>', ']']),
            Ruby::Hash => v.contains('#') || v.contains("__"),
            _ => matches!(self.literals, Literals::Narou) && v.contains(['&', '"', '<', '>']),
        };
        if reserved(base) || reserved(reading) {
            report(ProblemKind::RubySymbol);
        }
        let hameln_max = |s: &str| if s.bytes().all(|b| b.is_ascii_alphanumeric()) { 60 } else { 20 };
        let (base_max, reading_max) = match self.limits {
            RubyLimits::Unknown => return,
            RubyLimits::Fixed { base, reading } => (base, reading),
            RubyLimits::Hameln => (hameln_max(base), hameln_max(reading)),
        };
        let len = text::grapheme_count(base);
        if len > base_max {
            report(ProblemKind::RubyBaseTooLong { len, max: base_max });
        }
        let len = text::grapheme_count(reading);
        if len > reading_max {
            report(ProblemKind::RubyTextTooLong { len, max: reading_max });
        }
    }

    pub(super) fn check(&self, p: &Paragraph, opts: &ExportOptions, mut report: impl FnMut(usize, ProblemKind)) {
        let mut pos = 0;
        for s in &p.spans {
            let literal = &p.text[pos..s.start];
            self.check_literal(literal, pos, &mut report);
            let base = &p.text[s.range()];
            match &s.kind {
                SpanKind::Ruby(r) => {
                    self.check_ruby(base, r, |kind| report(s.start, kind));
                }
                SpanKind::Emphasis(m) => {
                    if matches!(self.emphasis, Emphasis::Pixiv) && base.contains(['>', ']']) {
                        report(s.start, ProblemKind::ReservedNotation);
                    }
                    if matches!(self.emphasis, Emphasis::Brackets)
                        && matches!(self.ruby, Ruby::Bar)
                        && self.dot(*m, opts).is_none()
                        && literal.ends_with(text::is_bar)
                    {
                        report(s.start, ProblemKind::BarBeforeEmphasis);
                    }
                }
            }
            pos = s.end;
        }
        self.check_literal(&p.text[pos..], pos, &mut report);
    }

    // Warn rather than inventing escape sequences for text that looks like a site tag.
    fn check_literal(&self, s: &str, pos: usize, report: &mut impl FnMut(usize, ProblemKind)) {
        let off = match self.ruby {
            Ruby::Pixiv => [
                "[newpage]",
                "[chapter:",
                "[[rb:",
                "[[emphasismark:",
                "[jump:",
                "[[jumpuri:",
                "[pixivimage:",
                "[uploadedimage:",
                "[b:",
                "[i:",
            ]
            .iter()
            .filter_map(|tag| s.find(tag))
            .min(),
            Ruby::Hash => s.find('#').filter(|&i| s[i..].contains("__#")).or_else(|| s.find("《《")),
            Ruby::Bar if matches!(self.literals, Literals::Tales) => s
                .char_indices()
                .find(|&(i, c)| c == OPEN_RUBY || (c == '(' && implicit_reading(s, i, c)))
                .map(|(i, _)| i),
            _ => None,
        };
        if let Some(off) = off {
            report(pos + off, ProblemKind::ReservedNotation);
        }
    }
}

pub fn ruby_advisory(base: &str, ruby: &str) -> Vec<Profile> {
    Profile::ALL
        .into_iter()
        .filter(|p| {
            let mut exceeds = false;
            p.destination().check_ruby(base, ruby, |_| exceeds = true);
            exceeds
        })
        .collect()
}
