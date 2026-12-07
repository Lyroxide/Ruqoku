//! Export profiles and copy for posting (§13, Appendix C).

use crate::count::{self, CountBasis};
use crate::doc::{Document, Mark, Paragraph, SpanKind};
use crate::text::{self, BAR, OPEN_RUBY};
use crate::util;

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
#[derive(Clone, Debug, PartialEq, Eq)]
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

struct Limits {
    base_max: usize,
    ruby_max: usize,
}

fn limits(site: Site) -> Limits {
    match site {
        Site::Kakuyomu => Limits { base_max: 20, ruby_max: 50 },
        Site::Narou => Limits { base_max: 10, ruby_max: 10 },
    }
}

fn ruby_problems(site: Site, base: &str, ruby: &str) -> Vec<ProblemKind> {
    let l = limits(site);
    let (bl, rl) = (text::grapheme_count(base), text::grapheme_count(ruby));
    let mut out = Vec::new();
    if bl > l.base_max {
        out.push(ProblemKind::RubyBaseTooLong { len: bl, max: l.base_max });
    }
    if rl > l.ruby_max {
        out.push(ProblemKind::RubyTextTooLong { len: rl, max: l.ruby_max });
    }
    if site == Site::Narou && (base.contains(['&', '"', '<', '>']) || ruby.contains(['&', '"', '<', '>'])) {
        out.push(ProblemKind::RubySymbol);
    }
    out
}

/// Sites among `sites` whose limits a ruby exceeds (RB-5 advisory).
pub fn ruby_advisory(sites: &[Site], base: &str, ruby: &str) -> Vec<Site> {
    sites.iter().copied().filter(|s| !ruby_problems(*s, base, ruby).is_empty()).collect()
}

fn write_kakuyomu_or_narou(p: &Paragraph, profile: Profile, opts: &ExportOptions, out: &mut String) {
    let narou = profile == Profile::Narou;
    let mut pos = 0;
    let literal = |out: &mut String, s: &str| {
        for (i, c) in s.char_indices() {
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
            out.push(c);
        }
    };
    for s in &p.spans {
        literal(out, &p.text[pos..s.start]);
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
    literal(out, &p.text[pos..]);
}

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
pub fn check_document(doc_index: usize, d: &Document, profile: Profile, opts: &ExportOptions) -> Vec<Problem> {
    let Some(site) = profile.site() else { return Vec::new() };
    let mut out = Vec::new();
    for (pi, p) in d.paragraphs().iter().enumerate() {
        for (si, s) in p.spans.iter().enumerate() {
            let base = &p.text[s.start..s.end];
            let push =
                |out: &mut Vec<Problem>, kind| out.push(Problem { doc: doc_index, para: pi, off: s.start, kind });
            if let SpanKind::Ruby(r) = &s.kind {
                for kind in ruby_problems(site, base, r) {
                    push(&mut out, kind);
                }
            }
            let emits_double_brackets = match s.kind {
                SpanKind::Emphasis(Mark::Standard) => true,
                SpanKind::Emphasis(Mark::Explicit(_)) => !opts.keep_explicit_marks,
                _ => false,
            };
            if site == Site::Kakuyomu && emits_double_brackets {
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
/// stitch separator (EX-4, EX-8), with what the site's rules find (EX-3)
/// and the subject's count on `basis`.
pub fn convert_documents(
    docs: &[&Document],
    profile: Profile,
    opts: &ExportOptions,
    basis: CountBasis,
) -> (String, Vec<Problem>, usize) {
    let mut lines: Vec<String> = Vec::new();
    let mut problems = Vec::new();
    for (i, d) in docs.iter().enumerate() {
        if d.is_empty() {
            continue;
        }
        if !lines.is_empty() {
            push_separator(&mut lines, opts);
        }
        lines.extend(d.paragraphs().iter().map(|p| convert_paragraph(p, profile, opts)));
        problems.extend(check_document(i, d, profile, opts));
    }
    let chars = docs.iter().map(|d| count::count_document(d).primary(basis)).sum();
    if let Some(site) = profile.site()
        && let Some(kind) = length_problems(site, chars)
    {
        problems.push(Problem { doc: 0, para: 0, off: 0, kind });
    }
    (finish(&lines, opts), problems, chars)
}

fn push_separator(lines: &mut Vec<String>, opts: &ExportOptions) {
    let n = opts.separator_blank_lines.max(if opts.separator_line.is_empty() { 0 } else { 1 });
    lines.extend(std::iter::repeat_n(String::new(), n));
    if !opts.separator_line.is_empty() {
        lines.push(opts.separator_line.clone());
        lines.extend(std::iter::repeat_n(String::new(), n));
    }
}

fn finish(lines: &[String], opts: &ExportOptions) -> String {
    let nl = if opts.crlf { "\r\n" } else { "\n" };
    let mut s = lines.join(nl);
    if opts.bom {
        s.insert(0, '\u{FEFF}');
    }
    s
}

fn length_problems(site: Site, chars: usize) -> Option<ProblemKind> {
    match site {
        Site::Narou if chars < 200 => Some(ProblemKind::TooShort { len: chars, min: 200 }),
        Site::Narou if chars > 70_000 => Some(ProblemKind::TooLong { len: chars, max: 70_000 }),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    Manuscript,
    Selection,
    Document,
    Collection(String),
}

impl Scope {
    pub const BASE: [Scope; 3] = [Scope::Manuscript, Scope::Selection, Scope::Document];

    pub fn key(&self) -> &'static str {
        match self {
            Scope::Manuscript => "export.scope.manuscript",
            Scope::Selection => "export.scope.selection",
            Scope::Document => "export.scope.document",
            Scope::Collection(_) => "export.scope.collection",
        }
    }

    pub fn collection_id(&self) -> Option<&str> {
        match self {
            Scope::Collection(id) => Some(id.as_str()),
            _ => None,
        }
    }
}

/// How a scope is cut into files (EX-5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Split {
    One,
    TopLevel,
    SecondLevel,
    PerDocument,
}

impl Split {
    pub const ALL: [Split; 4] = [Split::One, Split::TopLevel, Split::SecondLevel, Split::PerDocument];

    pub fn key(self) -> &'static str {
        match self {
            Split::One => "export.split.one",
            Split::TopLevel => "export.split.top_level",
            Split::SecondLevel => "export.split.second_level",
            Split::PerDocument => "export.split.document",
        }
    }

    fn level(self) -> usize {
        match self {
            Split::One => 0,
            Split::TopLevel => 1,
            Split::SecondLevel => 2,
            Split::PerDocument => usize::MAX,
        }
    }
}

/// Which titles a file holds (EX-5). A title is a line of its own, with a
/// blank line after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Titles {
    Omit,
    /// The file's title, as `{title}` gives it, as its first line.
    File,
    /// Each document's title before its text.
    Every,
}

impl Titles {
    pub const ALL: [Titles; 3] = [Titles::Omit, Titles::File, Titles::Every];

    pub fn key(self) -> &'static str {
        match self {
            Titles::Omit => "export.titles.omit",
            Titles::File => "export.titles.file",
            Titles::Every => "export.titles.every",
        }
    }
}

pub const DEFAULT_TEMPLATE: &str = "{n}_{title}.txt";

/// How a scope becomes files (EX-5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Files {
    pub split: Split,
    /// The file name, with `{n}`, `{title}` and `{parent}` to replace.
    pub template: String,
    pub titles: Titles,
}

/// A member of an export's scope, in the order of §3.4.
#[derive(Clone, Copy, Debug)]
pub struct Member<'a> {
    pub title: &'a str,
    /// Its parent's title, for `{parent}`.
    pub parent: &'a str,
    /// Its depth in the scope, as `Project::members_at_depth` gives it.
    pub depth: usize,
    /// Its text; None for an item without text, or with "Include in
    /// export" off (EX-6).
    pub doc: Option<&'a Document>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutFile {
    pub name: String,
    pub text: String,
    /// Its documents' count on the basis asked for.
    pub chars: usize,
    /// What the profile check found (EX-3). Each problem's `doc` is the
    /// index of a member.
    pub problems: Vec<Problem>,
}

/// The files an export writes (EX-5 to EX-8): the members cut where the
/// split says, and each file named by the template. Empty documents are
/// skipped, and so is a file left with no text.
pub fn export_files(
    members: &[Member],
    profile: Profile,
    opts: &ExportOptions,
    files: &Files,
    basis: CountBasis,
) -> Vec<OutFile> {
    let text = |i: usize| members[i].doc.filter(|d| !d.is_empty());
    let level = files.split.level();
    let mut groups: Vec<(usize, Vec<usize>)> = Vec::new();
    for (i, m) in members.iter().enumerate() {
        match groups.last_mut() {
            Some((_, held)) if m.depth > level => held.push(i),
            _ => groups.push((i, vec![i])),
        }
    }
    groups.retain(|(_, held)| held.iter().any(|&i| text(i).is_some()));
    let width = groups.len().to_string().len().max(2);
    let title_line = |t: &str| convert_paragraph(&Paragraph::new(t), profile, opts);
    let mut taken = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(groups.len());
    for (k, (head, held)) in groups.iter().enumerate() {
        let head = &members[*head];
        let mut lines = Vec::new();
        if files.titles == Titles::File {
            lines.extend([title_line(head.title), String::new()]);
        }
        let (mut problems, mut chars, mut first) = (Vec::new(), 0, None);
        for &i in held {
            let Some(d) = text(i) else { continue };
            if first.is_some() {
                push_separator(&mut lines, opts);
            }
            first = first.or(Some(i));
            if files.titles == Titles::Every {
                lines.extend([title_line(members[i].title), String::new()]);
            }
            lines.extend(d.paragraphs().iter().map(|p| convert_paragraph(p, profile, opts)));
            problems.extend(check_document(i, d, profile, opts));
            chars += count::count_document(d).primary(basis);
        }
        if let Some(site) = profile.site()
            && let Some(kind) = length_problems(site, chars)
        {
            problems.push(Problem { doc: first.expect("a kept group holds text"), para: 0, off: 0, kind });
        }
        let n = format!("{:0width$}", k + 1);
        let name = unique_name(file_name(&files.template, &n, head.title, head.parent), &mut taken);
        out.push(OutFile { name, text: finish(&lines, opts), chars, problems });
    }
    out
}

/// A file name from a template (EX-5): `{n}`, `{title}` and `{parent}`
/// replaced, and characters a file name cannot hold replaced too.
pub fn file_name(template: &str, n: &str, title: &str, parent: &str) -> String {
    let part = |s: &str| if s.trim().is_empty() { String::new() } else { util::sanitize_folder_name(s) };
    let mut out = String::new();
    let mut rest = template;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let (value, len) = if rest.starts_with("{n}") {
            (n.to_string(), 3)
        } else if rest.starts_with("{title}") {
            (part(title), 7)
        } else if rest.starts_with("{parent}") {
            (part(parent), 8)
        } else {
            ("{".to_string(), 1)
        };
        out.push_str(&value);
        rest = &rest[len..];
    }
    out.push_str(rest);
    let name = util::sanitize_folder_name(&out);
    if name.len() <= MAX_NAME {
        return name;
    }
    let ext = name.rfind('.').filter(|&i| i > 0 && name.len() - i <= 16).map_or("", |i| &name[i..]);
    let mut end = MAX_NAME - ext.len();
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    util::sanitize_folder_name(&format!("{}{ext}", &name[..end]))
}

/// The longest name [`file_name`] gives, in bytes. File systems take 255,
/// and a name needs room for a duplicate's number and for the temporary
/// name the file is written under first.
const MAX_NAME: usize = 200;

/// `name`, or with a number before its extension when another file of the
/// export has it already. Names that differ only in case are the same on
/// some file systems.
fn unique_name(name: String, taken: &mut std::collections::HashSet<String>) -> String {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name.as_str(), ""),
    };
    let mut candidate = name.clone();
    let mut k = 2;
    while !taken.insert(candidate.to_lowercase()) {
        candidate = format!("{stem} ({k}){ext}");
        k += 1;
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation::read_document;

    fn conv(s: &str, p: Profile, o: &ExportOptions) -> String {
        let d = read_document(s);
        convert_documents(&[&d], p, o, CountBasis::All).0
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
        let o = ExportOptions::default();
        let d = read_document("｜一二三四五六七八九十一《じゅういち》\n｜《《強》》");
        let k = check_document(0, &d, Profile::Kakuyomu, &o);
        assert_eq!(k.len(), 1);
        assert_eq!(k[0].kind, ProblemKind::BarBeforeEmphasis);
        let n = check_document(0, &d, Profile::Narou, &o);
        assert!(matches!(n[0].kind, ProblemKind::RubyBaseTooLong { len: 11, max: 10 }));
        let d = read_document("｜A&B《えー》");
        assert_eq!(check_document(0, &d, Profile::Narou, &o)[0].kind, ProblemKind::RubySymbol);

        // EX-3 / Appendix C: an explicit emphasis span preceded by a literal bar
        // emits `｜《《…》》` on Kakuyomu when keep_explicit_marks is off, but
        // `｜｜強《●》` when it is on.
        let explicit = read_document("｜｜強《●》");
        assert_eq!(
            check_document(0, &explicit, Profile::Kakuyomu, &o)
                .into_iter()
                .map(|p| p.kind)
                .collect::<Vec<_>>(),
            [ProblemKind::BarBeforeEmphasis]
        );
        let keep = ExportOptions { keep_explicit_marks: true, ..o };
        assert!(check_document(0, &explicit, Profile::Kakuyomu, &keep).is_empty());
    }

    fn manuscript(docs: &[Document]) -> Vec<Member<'_>> {
        let rows: [(&str, &str, usize, Option<usize>); 8] = [
            ("作品", "", 0, None),
            ("第一章", "作品", 1, Some(0)),
            ("第一話", "第一章", 2, Some(1)),
            ("場面", "第一話", 3, Some(2)),
            ("第二話", "第一章", 2, Some(3)),
            ("第二章", "作品", 1, None),
            ("第三話", "第二章", 2, Some(4)),
            ("短編", "作品", 1, Some(5)),
        ];
        rows.iter()
            .map(|&(title, parent, depth, doc)| Member { title, parent, depth, doc: doc.map(|i| &docs[i]) })
            .collect()
    }

    fn files(split: Split, template: &str, titles: Titles) -> Files {
        Files { split, template: template.into(), titles }
    }

    #[test]
    fn files_are_cut_at_the_chosen_level() {
        let docs: Vec<Document> = ["序", "あ", "い", "う", "え", "お"].map(read_document).into();
        let members = manuscript(&docs);
        let o = ExportOptions::default();
        let names = |split| -> Vec<(String, String)> {
            export_files(&members, Profile::PlainText, &o, &files(split, DEFAULT_TEMPLATE, Titles::Omit), CountBasis::All)
                .into_iter()
                .map(|f| (f.name, f.text))
                .collect()
        };
        assert_eq!(names(Split::One), [("01_作品.txt".into(), "序\n\nあ\n\nい\n\nう\n\nえ\n\nお".into())]);
        assert_eq!(
            names(Split::TopLevel),
            [
                ("01_第一章.txt".to_string(), "序\n\nあ\n\nい\n\nう".to_string()),
                ("02_第二章.txt".into(), "え".into()),
                ("03_短編.txt".into(), "お".into()),
            ]
        );
        let second: Vec<String> = names(Split::SecondLevel).into_iter().map(|(n, _)| n).collect();
        assert_eq!(second, ["01_第一章.txt", "02_第一話.txt", "03_第二話.txt", "04_第三話.txt", "05_短編.txt"]);
        assert_eq!(names(Split::SecondLevel)[1].1, "あ\n\nい", "a scene stays in its episode");
        let each: Vec<String> = names(Split::PerDocument).into_iter().map(|(n, _)| n).collect();
        assert_eq!(each, ["01_第一章.txt", "02_第一話.txt", "03_場面.txt", "04_第二話.txt", "05_第三話.txt", "06_短編.txt"]);
    }

    #[test]
    fn files_skip_what_has_no_text() {
        let docs: Vec<Document> = ["", "あ", "", "", "", "い"].map(read_document).into();
        let mut members = manuscript(&docs);
        members[4].doc = None;
        let o = ExportOptions::default();
        let f = export_files(&members, Profile::PlainText, &o, &files(Split::TopLevel, "{n}.txt", Titles::Omit), CountBasis::All);
        let got: Vec<(&str, &str)> = f.iter().map(|f| (f.name.as_str(), f.text.as_str())).collect();
        assert_eq!(got, [("01.txt", "あ"), ("02.txt", "い")], "the second chapter has no text left");
    }

    #[test]
    fn files_write_titles() {
        let docs: Vec<Document> = ["序", "あ", "い", "う", "え", "お"].map(read_document).into();
        let members = manuscript(&docs);
        let o = ExportOptions { separator_line: "＊".into(), ..Default::default() };
        let first = |titles| {
            export_files(&members, Profile::PlainText, &o, &files(Split::TopLevel, "{n}", titles), CountBasis::All)
                .swap_remove(1)
                .text
        };
        assert_eq!(first(Titles::File), "第二章\n\nえ");
        let f = export_files(&members[1..5], Profile::PlainText, &o, &files(Split::One, "{n}", Titles::Every), CountBasis::All);
        assert_eq!(f[0].text, "第一章\n\n序\n\n＊\n\n第一話\n\nあ\n\n＊\n\n場面\n\nい\n\n＊\n\n第二話\n\nう");
        let doc = read_document("本文");
        let m = [Member { title: "《序》", parent: "", depth: 0, doc: Some(&doc) }];
        let f = export_files(&m, Profile::Kakuyomu, &o, &files(Split::One, "{n}", Titles::File), CountBasis::All);
        assert_eq!(f[0].text, "｜《序》\n\n本文");
    }

    #[test]
    fn file_names_follow_the_template() {
        assert_eq!(file_name("{n}_{parent}_{title}.txt", "07", "第一話", "第一章"), "07_第一章_第一話.txt");
        assert_eq!(file_name("{title}.txt", "01", "a/b: {parent}?", "x"), "a_b_ {parent}_.txt", "values are not read as placeholders");
        assert_eq!(file_name("{x}{n}{", "01", "", ""), "{x}01{");
        assert_eq!(file_name("{parent}{title}.txt", "01", "CON", " "), "_CON.txt");
        let long = file_name(DEFAULT_TEMPLATE, "01", &"長".repeat(100), "");
        assert!(long.len() <= MAX_NAME && long.starts_with("01_長長") && long.ends_with("長.txt"), "{long}");
        assert_eq!(file_name(&format!(".{}x", " ".repeat(199)), "01", "", ""), "_", "still a name once shortened");
        let docs: Vec<Document> = (0..100).map(|i| read_document(&format!("本文{i}"))).collect();
        let m: Vec<Member> = docs.iter().map(|d| Member { title: "同じ", parent: "", depth: 1, doc: Some(d) }).collect();
        let o = ExportOptions::default();
        let f = export_files(&m, Profile::PlainText, &o, &files(Split::PerDocument, "{title}.txt", Titles::Omit), CountBasis::All);
        assert_eq!((f[0].name.as_str(), f[1].name.as_str(), f[99].name.as_str()), ("同じ.txt", "同じ (2).txt", "同じ (100).txt"));
        let f = export_files(&m, Profile::PlainText, &o, &files(Split::PerDocument, "{n}", Titles::Omit), CountBasis::All);
        assert_eq!((f[0].name.as_str(), f[99].name.as_str()), ("001", "100"), "numbers are as wide as the last");
    }

    #[test]
    fn files_carry_their_problems_and_counts() {
        let docs: Vec<Document> = ["序", "｜一二三四五六七八九十一《じゅういち》", "い", "う", "え", "お"].map(read_document).into();
        let members = manuscript(&docs);
        let o = ExportOptions { crlf: true, bom: true, ..Default::default() };
        let f = export_files(&members, Profile::Narou, &o, &files(Split::TopLevel, "{n}", Titles::Omit), CountBasis::All);
        let kinds: Vec<(usize, &ProblemKind)> = f[0].problems.iter().map(|p| (p.doc, &p.kind)).collect();
        assert_eq!(kinds, [(2, &ProblemKind::RubyBaseTooLong { len: 11, max: 10 }), (1, &ProblemKind::TooShort { len: 14, min: 200 })]);
        assert_eq!(f[0].chars, 14, "readings are not counted");
        assert!(f[1].text.starts_with('\u{FEFF}'));
        assert!(f[0].text.contains("\r\n\r\n"));
    }

    #[test]
    fn stitching() {
        let a = read_document("あ");
        let b = read_document("い");
        let e = read_document("");
        let o = ExportOptions::default();
        assert_eq!(convert_documents(&[&a, &e, &b], Profile::PlainText, &o, CountBasis::All).0, "あ\n\nい");
        let o = ExportOptions { separator_line: "＊＊＊".into(), crlf: true, ..Default::default() };
        assert_eq!(convert_documents(&[&a, &b], Profile::PlainText, &o, CountBasis::All).0, "あ\r\n\r\n＊＊＊\r\n\r\nい");
    }
}
