//! Export profiles and copy for posting (§13, Appendix C).

use crate::doc::{Document, Mark, Paragraph, SpanKind};
use crate::text::{self, BAR, OPEN_RUBY};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    Kakuyomu,
    Narou,
    PlainReadings,
    PlainText,
}

impl Profile {
    pub const ALL: [Profile; 4] = [Profile::Kakuyomu, Profile::Narou, Profile::PlainReadings, Profile::PlainText];

    pub fn key(self) -> &'static str {
        match self {
            Profile::Kakuyomu => "profile.kakuyomu",
            Profile::Narou => "profile.narou",
            Profile::PlainReadings => "profile.plain_readings",
            Profile::PlainText => "profile.plain_text",
        }
    }

    pub fn site(self) -> Option<Site> {
        match self {
            Profile::Kakuyomu => Some(Site::Kakuyomu),
            Profile::Narou => Some(Site::Narou),
            _ => None,
        }
    }
}

/// A posting site the project lists (EX-16).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Site {
    Kakuyomu,
    Narou,
}

impl Site {
    pub fn as_str(self) -> &'static str {
        match self {
            Site::Kakuyomu => "kakuyomu",
            Site::Narou => "narou",
        }
    }
    pub fn parse(s: &str) -> Option<Site> {
        match s {
            "kakuyomu" => Some(Site::Kakuyomu),
            "narou" => Some(Site::Narou),
            _ => None,
        }
    }
    pub fn profile(self) -> Profile {
        match self {
            Site::Kakuyomu => Profile::Kakuyomu,
            Site::Narou => Profile::Narou,
        }
    }
    pub fn key(self) -> &'static str {
        self.profile().key()
    }
}

/// Project options that affect conversion (EX-13, EX-15, EX-8).
#[derive(Clone, Debug)]
pub struct ExportOptions {
    pub keep_explicit_marks: bool,
    pub narou_emphasis: char,
    pub separator_blank_lines: usize,
    pub separator_line: String,
    pub crlf: bool,
    pub bom: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        ExportOptions {
            keep_explicit_marks: false,
            narou_emphasis: '・',
            separator_blank_lines: 1,
            separator_line: String::new(),
            crlf: false,
            bom: false,
        }
    }
}

/// A problem found by the profile check (EX-3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// Index of the document within the subject.
    pub doc: usize,
    pub para: usize,
    pub off: usize,
    pub kind: ProblemKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProblemKind {
    RubyBaseTooLong { len: usize, max: usize },
    RubyTextTooLong { len: usize, max: usize },
    RubySymbol,
    BarBeforeEmphasis,
    TooShort { len: usize, min: usize },
    TooLong { len: usize, max: usize },
}

impl ProblemKind {
    pub fn key(&self) -> &'static str {
        match self {
            Self::RubyBaseTooLong { .. } => "check.ruby_base_too_long",
            Self::RubyTextTooLong { .. } => "check.ruby_text_too_long",
            Self::RubySymbol => "check.ruby_symbol",
            Self::BarBeforeEmphasis => "check.bar_before_emphasis",
            Self::TooShort { .. } => "check.too_short",
            Self::TooLong { .. } => "check.too_long",
        }
    }
}

/// Site limits from Appendix C.
pub struct Limits {
    pub base_max: usize,
    pub ruby_max: usize,
}

pub fn limits(site: Site) -> Limits {
    match site {
        Site::Kakuyomu => Limits { base_max: 20, ruby_max: 50 },
        Site::Narou => Limits { base_max: 10, ruby_max: 10 },
    }
}

/// Sites among `sites` whose limits a ruby exceeds (RB-5 advisory).
pub fn ruby_advisory(sites: &[Site], base: &str, ruby: &str) -> Vec<Site> {
    let (bl, rl) = (text::grapheme_count(base), text::grapheme_count(ruby));
    sites
        .iter()
        .copied()
        .filter(|s| {
            let l = limits(*s);
            bl > l.base_max
                || rl > l.ruby_max
                || (*s == Site::Narou && (base.contains(['&', '"', '<', '>']) || ruby.contains(['&', '"', '<', '>'])))
        })
        .collect()
}

fn write_kakuyomu_or_narou(p: &Paragraph, profile: Profile, opts: &ExportOptions, out: &mut String) {
    let narou = profile == Profile::Narou;
    let mut pos = 0;
    let literal = |out: &mut String, s: &str, before_span: bool| {
        let chars: Vec<(usize, char)> = s.char_indices().collect();
        for (k, &(i, c)) in chars.iter().enumerate() {
            if c == OPEN_RUBY {
                out.push(BAR);
                out.push(c);
                continue;
            }
            if narou && (c == '（' || c == '(') {
                // A literal parenthesis after kanji enclosing only kana, 10 or fewer,
                // gets a bar so the site does not read it as ruby (Appendix C).
                let prev_kanji = s[..i].chars().last().is_some_and(text::is_kanji);
                if prev_kanji {
                    let close = if c == '（' { '）' } else { ')' };
                    let rest = &s[i + c.len_utf8()..];
                    if let Some(end) = rest.find(close) {
                        let inner = &rest[..end];
                        let n = inner.chars().count();
                        if n > 0 && n <= 10 && inner.chars().all(text::is_kana) {
                            out.push(BAR);
                        }
                    }
                }
            }
            let _ = (k, before_span);
            out.push(c);
        }
    };
    for s in &p.spans {
        literal(out, &p.text[pos..s.start], true);
        let base = &p.text[s.start..s.end];
        match &s.kind {
            SpanKind::Ruby(r) => {
                out.push(BAR);
                out.push_str(base);
                out.push(OPEN_RUBY);
                out.push_str(r);
                out.push('》');
            }
            SpanKind::Emphasis(m) => {
                let explicit = match m {
                    Mark::Explicit(e) if opts.keep_explicit_marks => Some(e.char()),
                    _ => None,
                };
                if narou || explicit.is_some() {
                    let mark = explicit.unwrap_or(opts.narou_emphasis);
                    for (_, g) in text::graphemes(base) {
                        let c = g.chars().next().unwrap();
                        if text::is_whitespace_cluster(g) || text::is_punctuation(c) {
                            out.push_str(g);
                        } else {
                            out.push(BAR);
                            out.push_str(g);
                            out.push(OPEN_RUBY);
                            out.push(mark);
                            out.push('》');
                        }
                    }
                } else {
                    out.push_str("《《");
                    out.push_str(base);
                    out.push_str("》》");
                }
            }
        }
        pos = s.end;
    }
    literal(out, &p.text[pos..], false);
}

/// Converts one paragraph to a profile.
pub fn convert_paragraph(p: &Paragraph, profile: Profile, opts: &ExportOptions) -> String {
    let mut out = String::with_capacity(p.text.len() + 8);
    match profile {
        Profile::Kakuyomu | Profile::Narou => write_kakuyomu_or_narou(p, profile, opts, &mut out),
        Profile::PlainReadings => {
            let mut pos = 0;
            for s in &p.spans {
                out.push_str(&p.text[pos..s.start]);
                out.push_str(&p.text[s.start..s.end]);
                if let SpanKind::Ruby(r) = &s.kind {
                    out.push('（');
                    out.push_str(r);
                    out.push('）');
                }
                pos = s.end;
            }
            out.push_str(&p.text[pos..]);
        }
        Profile::PlainText => out.push_str(&p.text),
    }
    out
}

/// Checks a document against a profile's site rules (EX-3).
pub fn check_document(doc_index: usize, d: &Document, profile: Profile) -> Vec<Problem> {
    let Some(site) = profile.site() else { return Vec::new() };
    let l = limits(site);
    let mut out = Vec::new();
    for (pi, p) in d.paragraphs().iter().enumerate() {
        for (si, s) in p.spans.iter().enumerate() {
            let base = &p.text[s.start..s.end];
            let push =
                |out: &mut Vec<Problem>, kind| out.push(Problem { doc: doc_index, para: pi, off: s.start, kind });
            if let SpanKind::Ruby(r) = &s.kind {
                let bl = text::grapheme_count(base);
                let rl = text::grapheme_count(r);
                if bl > l.base_max {
                    push(&mut out, ProblemKind::RubyBaseTooLong { len: bl, max: l.base_max });
                }
                if rl > l.ruby_max {
                    push(&mut out, ProblemKind::RubyTextTooLong { len: rl, max: l.ruby_max });
                }
                if site == Site::Narou && (base.contains(['&', '"', '<', '>']) || r.contains(['&', '"', '<', '>'])) {
                    push(&mut out, ProblemKind::RubySymbol);
                }
            }
            // A literal bar directly before Standard emphasis (`｜《《…》》`).
            if site == Site::Kakuyomu && matches!(s.kind, SpanKind::Emphasis(Mark::Standard)) {
                let prev_end = if si > 0 { p.spans[si - 1].end } else { 0 };
                if s.start > prev_end && p.text[..s.start].chars().last().is_some_and(text::is_bar) {
                    push(&mut out, ProblemKind::BarBeforeEmphasis);
                }
            }
        }
    }
    out
}

/// Converts a subject (documents in §3.4 order) to one text, joined by the
/// stitch separator (EX-4, EX-8). `blank` gives, per document, paragraphs to
/// write blank (TA-9).
pub fn convert_documents(docs: &[&Document], profile: Profile, opts: &ExportOptions) -> (String, Vec<Problem>) {
    let mut lines: Vec<String> = Vec::new();
    let mut problems = Vec::new();
    let mut first = true;
    for (i, d) in docs.iter().enumerate() {
        if d.is_empty() {
            continue;
        }
        if !first {
            let n = opts.separator_blank_lines.max(if opts.separator_line.is_empty() { 0 } else { 1 });
            lines.extend(std::iter::repeat_n(String::new(), n));
            if !opts.separator_line.is_empty() {
                lines.push(opts.separator_line.clone());
                lines.extend(std::iter::repeat_n(String::new(), n));
            }
        }
        first = false;
        for p in d.paragraphs() {
            lines.push(convert_paragraph(p, profile, opts));
        }
        problems.extend(check_document(i, d, profile));
    }
    let nl = if opts.crlf { "\r\n" } else { "\n" };
    let mut s = lines.join(nl);
    if opts.bom {
        s.insert(0, '\u{FEFF}');
    }
    (s, problems)
}

/// Length estimate check for Narou episodes (Appendix C, *verify*).
pub fn length_problems(site: Site, chars: usize) -> Option<ProblemKind> {
    match site {
        Site::Narou if chars < 200 => Some(ProblemKind::TooShort { len: chars, min: 200 }),
        Site::Narou if chars > 70_000 => Some(ProblemKind::TooLong { len: chars, max: 70_000 }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation::read_document;

    fn conv(s: &str, p: Profile, o: &ExportOptions) -> String {
        let d = read_document(s);
        convert_documents(&[&d], p, o).0
    }

    #[test]
    fn kakuyomu() {
        let o = ExportOptions::default();
        assert_eq!(
            conv("｜鏤刻《るこく》と《《強調》》、｜点《●》と｜《注》", Profile::Kakuyomu, &o),
            "｜鏤刻《るこく》と《《強調》》、《《点》》と｜《注》"
        );
        let o = ExportOptions { keep_explicit_marks: true, ..Default::default() };
        assert_eq!(conv("｜強調《●》", Profile::Kakuyomu, &o), "｜強《●》｜調《●》");
    }

    #[test]
    fn narou() {
        let o = ExportOptions::default();
        assert_eq!(conv("《《強、調》》", Profile::Narou, &o), "｜強《・》、｜調《・》");
        assert_eq!(conv("山田太郎（やまだたろう）", Profile::Narou, &o), "山田太郎｜（やまだたろう）");
        assert_eq!(conv("山田（Yamada）", Profile::Narou, &o), "山田（Yamada）");
        assert_eq!(conv("｜《注》", Profile::Narou, &o), "｜《注》");
        let o = ExportOptions { narou_emphasis: '﹅', ..Default::default() };
        assert_eq!(conv("《《強》》", Profile::Narou, &o), "｜強《﹅》");
    }

    #[test]
    fn plain() {
        let o = ExportOptions::default();
        assert_eq!(conv("｜鏤刻《るこく》の《《街》》｜《", Profile::PlainReadings, &o), "鏤刻（るこく）の街《");
        assert_eq!(conv("｜鏤刻《るこく》の《《街》》", Profile::PlainText, &o), "鏤刻の街");
    }

    #[test]
    fn checks() {
        let d = read_document("｜一二三四五六七八九十一《じゅういち》\n｜《《強》》");
        let k = check_document(0, &d, Profile::Kakuyomu);
        assert_eq!(k.len(), 1);
        assert_eq!(k[0].kind, ProblemKind::BarBeforeEmphasis);
        let n = check_document(0, &d, Profile::Narou);
        assert!(matches!(n[0].kind, ProblemKind::RubyBaseTooLong { len: 11, max: 10 }));
        let d = read_document("｜A&B《えー》");
        assert_eq!(check_document(0, &d, Profile::Narou)[0].kind, ProblemKind::RubySymbol);
    }

    #[test]
    fn stitching() {
        let a = read_document("あ");
        let b = read_document("い");
        let e = read_document("");
        let o = ExportOptions::default();
        assert_eq!(convert_documents(&[&a, &e, &b], Profile::PlainText, &o).0, "あ\n\nい");
        let o = ExportOptions { separator_line: "＊＊＊".into(), crlf: true, ..Default::default() };
        assert_eq!(convert_documents(&[&a, &b], Profile::PlainText, &o).0, "あ\r\n\r\n＊＊＊\r\n\r\nい");
    }
}
