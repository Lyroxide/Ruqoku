//! Export profiles and copy for posting.

use crate::comments::{Comment, Kind};
use crate::count;
use crate::doc::{Document, Paragraph};
use crate::i18n::Lang;
use crate::timestamp::Timestamp;
use crate::util;

mod destination;
mod heading;
use destination::BodyLimit;
pub use destination::{Profile, ruby_advisory};
pub use heading::Heading;

/// Whether and how anchored revision notes are included in exported text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommentExport {
    #[default]
    Omit,
    InlineOpen,
    InlineAll,
    EndnotesOpen,
    EndnotesAll,
}

impl CommentExport {
    pub const ALL: [CommentExport; 5] = [
        CommentExport::Omit,
        CommentExport::InlineOpen,
        CommentExport::InlineAll,
        CommentExport::EndnotesOpen,
        CommentExport::EndnotesAll,
    ];

    pub fn key(self) -> &'static str {
        match self {
            CommentExport::Omit => "export.comments.omit",
            CommentExport::InlineOpen => "export.comments.inline_open",
            CommentExport::InlineAll => "export.comments.inline_all",
            CommentExport::EndnotesOpen => "export.comments.endnotes_open",
            CommentExport::EndnotesAll => "export.comments.endnotes_all",
        }
    }

    pub fn includes_any(self) -> bool {
        self != CommentExport::Omit
    }

    fn includes(self, c: &Comment) -> bool {
        let Kind::Revision { resolved } = c.kind else { return false };
        match self {
            CommentExport::Omit => false,
            CommentExport::InlineOpen | CommentExport::EndnotesOpen => !resolved,
            CommentExport::InlineAll | CommentExport::EndnotesAll => true,
        }
    }

    fn is_endnotes(self) -> bool {
        matches!(self, CommentExport::EndnotesOpen | CommentExport::EndnotesAll)
    }
}

/// Project options that affect conversion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportOptions {
    pub primary_count: count::CountBasis,
    pub keep_explicit_marks: bool,
    pub narou_emphasis: char,
    pub separator_blank_lines: usize,
    pub separator_line: String,
    pub crlf: bool,
    pub bom: bool,
    pub comments: CommentExport,
}

impl Default for ExportOptions {
    fn default() -> Self {
        ExportOptions {
            primary_count: Default::default(),
            keep_explicit_marks: false,
            narou_emphasis: '・',
            separator_blank_lines: 1,
            separator_line: String::new(),
            crlf: false,
            bom: false,
            comments: CommentExport::Omit,
        }
    }
}

/// A problem found by the profile check.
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
    ReservedNotation,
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
            Self::ReservedNotation => "check.reserved_notation",
            Self::BarBeforeEmphasis => "check.bar_before_emphasis",
            Self::TooShort { .. } => "check.too_short",
            Self::TooLong { .. } => "check.too_long",
        }
    }
}

pub fn convert_paragraph(p: &Paragraph, profile: Profile, opts: &ExportOptions) -> String {
    let mut out = String::with_capacity(p.text.len() + 8);
    profile.destination().write(p, opts, &mut out);
    out
}

/// Checks a document against a profile's site rules.
pub fn check_document(doc_index: usize, d: &Document, profile: Profile, opts: &ExportOptions) -> Vec<Problem> {
    let site = profile.destination();
    let mut out = Vec::new();
    for (para, p) in d.paragraphs().iter().enumerate() {
        site.check(p, opts, |off, kind| out.push(Problem { doc: doc_index, para, off, kind }));
    }
    out
}

/// Converts a subject (documents in its own order) to one text, joined by the
/// stitch separator, with what the site's rules find
/// and the subject's count.
pub fn convert_documents(docs: &[&Document], profile: Profile, opts: &ExportOptions) -> (String, Vec<Problem>, usize) {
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
    let mut counts = count::Counts::default();
    for d in docs {
        counts.add(&count::count_document(d));
    }
    if let Some(kind) = length_problem(profile, counts.no_whitespace, &lines) {
        problems.push(Problem { doc: 0, para: 0, off: 0, kind });
    }
    (finish(&lines, opts), problems, counts.primary(opts.primary_count))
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

fn length_problem(profile: Profile, chars: usize, lines: &[String]) -> Option<ProblemKind> {
    // Preserve Narou's manuscript count. For input caps, include markup,
    // titles and separators, with the single LF a text area uses per break.
    let (len, max) = match profile.destination().body {
        BodyLimit::None => return None,
        BodyLimit::Manuscript { min, .. } | BodyLimit::Input { min, .. } if chars < min => {
            return Some(ProblemKind::TooShort { len: chars, min });
        }
        BodyLimit::Manuscript { max, .. } => (chars, max),
        BodyLimit::Input { max, .. } => {
            (lines.iter().map(|line| line.chars().count()).sum::<usize>() + lines.len().saturating_sub(1), max)
        }
    };
    (len > max).then_some(ProblemKind::TooLong { len, max })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    Manuscript,
    Selection,
    Document,
    Collection(String),
}

impl Scope {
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

/// How a scope is cut into files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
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

/// Where to insert headings. A heading is a line of its own, with a
/// blank line after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Titles {
    Omit,
    /// The file's heading as its first line.
    File,
    /// Each document's heading before its text.
    Every,
    /// Top-level items head chapters; each nonempty document starts a page.
    PixivTopLevel,
    /// Each nonempty document starts both a chapter and a page.
    PixivDocuments,
}

impl Titles {
    pub fn choices(profile: Profile) -> &'static [Titles] {
        if profile == Profile::Pixiv {
            &[Self::Omit, Self::File, Self::Every, Self::PixivTopLevel, Self::PixivDocuments]
        } else {
            &[Self::Omit, Self::File, Self::Every]
        }
    }

    /// A shared posting profile can change without the writer choosing
    /// another heading option. Only apply the fallback to this export.
    pub fn for_profile(self, profile: Profile) -> Self {
        if Self::choices(profile).contains(&self) { self } else { Self::Omit }
    }

    pub fn pixiv_pages(self) -> bool {
        matches!(self, Self::PixivTopLevel | Self::PixivDocuments)
    }

    pub fn key(self) -> &'static str {
        match self {
            Titles::Omit => "export.titles.omit",
            Titles::File => "export.titles.file",
            Titles::Every => "export.titles.every",
            Titles::PixivTopLevel => "export.titles.pixiv_top",
            Titles::PixivDocuments => "export.titles.pixiv_documents",
        }
    }
}

pub const DEFAULT_TEMPLATE: &str = "{n}_{title}.txt";

/// How a scope becomes files.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Files {
    pub split: Split,
    /// The file name, with `{n}`, `{title}`, `{parent}` and `{heading}` to replace.
    pub template: String,
    pub titles: Titles,
    pub heading: Heading,
}

impl Default for Files {
    fn default() -> Self {
        Self {
            split: Split::TopLevel,
            template: DEFAULT_TEMPLATE.into(),
            titles: Titles::Omit,
            heading: Heading::Original,
        }
    }
}

/// The part of the dialog that survives closing it. A missing separator
/// follows the project setting; an empty line explicitly removes it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub files: Files,
    pub separator_blank_lines: Option<usize>,
    pub separator_line: Option<String>,
    pub crlf: bool,
    pub bom: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            files: Files::default(),
            separator_blank_lines: None,
            separator_line: None,
            crlf: cfg!(target_os = "windows"),
            bom: false,
        }
    }
}

/// A member of an export's scope, in the scope's order.
#[derive(Clone, Copy, Debug)]
pub struct Member<'a> {
    pub title: &'a str,
    /// Its parent's title, for `{parent}`.
    pub parent: &'a str,
    /// Its depth in the scope, as `Project::members_at_depth` gives it.
    pub depth: usize,
    /// Its text; None for an item without text, or with "Include in
    /// export" off.
    pub doc: Option<&'a Document>,
    /// Anchored revision notes of this document.
    pub comments: &'a [Comment],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutFile {
    pub name: String,
    pub text: String,
    /// Its documents' count.
    pub chars: usize,
    /// What the profile check found. Each problem's `doc` is the
    /// index of a member.
    pub problems: Vec<Problem>,
}

/// The files an export writes: the members cut where the
/// split says, and each file named by the template. Empty documents are
/// skipped, and so is a file left with no text.
pub fn export_files(members: &[Member], profile: Profile, opts: &ExportOptions, files: &Files) -> Vec<OutFile> {
    export_files_in(members, profile, opts, files, Lang::En)
}

/// Like [`export_files`], formatting any included revision notes in `lang`.
pub fn export_files_in(
    members: &[Member],
    profile: Profile,
    opts: &ExportOptions,
    files: &Files,
    lang: Lang,
) -> Vec<OutFile> {
    let text = |i: usize| {
        let member = &members[i];
        let doc = member.doc.filter(|d| !d.is_empty())?;
        // Several pictures can occupy separate blank paragraphs.
        if files.heading != Heading::Original
            && doc.paragraphs().iter().all(|p| p.is_empty())
            && member.comments.iter().any(|c| matches!(c.kind, Kind::Illustration(_)))
        {
            return None;
        }
        Some(doc)
    };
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
    let titles = files.titles.for_profile(profile);
    let title_line = |t: &str| convert_paragraph(&Paragraph::new(t), profile, opts);
    let mut taken = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(groups.len());
    let mut headings = 0;
    for (k, (head, held)) in groups.iter().enumerate() {
        let head = &members[*head];
        let file_heading = files.heading.title(head.title, k + 1);
        let mut lines = Vec::new();
        if titles == Titles::File {
            lines.extend([title_line(&file_heading), String::new()]);
        }
        let (mut problems, mut counts, mut first) = (Vec::new(), count::Counts::default(), None);
        let pages = titles.pixiv_pages();
        // A folder can have no text of its own. Defer its heading until the
        // first included page, so empty chapters never enter the contents.
        let mut chapter = None;
        for &i in held {
            if pages && (members[i].depth == 1 || i == held[0] || titles == Titles::PixivDocuments) {
                chapter = Some(members[i].title);
            }
            let Some(d) = text(i) else { continue };
            if first.is_some() {
                if pages {
                    lines.push("[newpage]".to_owned());
                } else {
                    push_separator(&mut lines, opts);
                }
            }
            first = first.or(Some(i));
            let original = if titles == Titles::Every { Some(members[i].title) } else { chapter.take() };
            if let Some(original) = original {
                headings += 1;
                let title = files.heading.title(original, headings);
                if !pages {
                    lines.extend([title_line(&title), String::new()]);
                } else if title.contains(']') {
                    problems.push(Problem { doc: i, para: 0, off: 0, kind: ProblemKind::ReservedNotation });
                    lines.push(title);
                } else if !title.is_empty() {
                    lines.push(format!("[chapter:{title}]"));
                }
            }
            append_document_lines(&mut lines, d, members[i].comments, profile, opts, lang);
            problems.extend(check_document(i, d, profile, opts));
            counts.add(&count::count_document(d));
        }
        if let Some(kind) = length_problem(profile, counts.no_whitespace, &lines) {
            problems.push(Problem { doc: first.expect("a kept group holds text"), para: 0, off: 0, kind });
        }
        let n = format!("{:0width$}", k + 1);
        let name = unique_name(file_name(&files.template, &n, head.title, head.parent, &file_heading), &mut taken);
        let chars = counts.primary(opts.primary_count);
        out.push(OutFile { name, text: finish(&lines, opts), chars, problems });
    }
    out
}

fn format_export_time(t: Timestamp) -> String {
    let dt = t.to_local();
    format!("{:04}-{:02}-{:02} {:02}:{:02}", dt.year(), u8::from(dt.month()), dt.day(), dt.hour(), dt.minute())
}

fn single_line_body(body: &str) -> String {
    body.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" / ")
}

fn format_inline_comment(c: &Comment, lang: Lang) -> String {
    let time = format_export_time(c.created);
    let body = single_line_body(&c.body);
    match lang {
        Lang::Ja => {
            let tag = if c.done() == Some(true) { "解決済" } else { "推敲メモ" };
            if c.quote.is_empty() {
                format!("【{tag}】{body}（{time}）")
            } else {
                format!("【{tag}】「{}」— {body}（{time}）", c.quote)
            }
        }
        Lang::En => {
            let tag = if c.done() == Some(true) { "Done" } else { "TODO" };
            if c.quote.is_empty() {
                format!("[{tag}] {body} ({time})")
            } else {
                format!("[{tag}] \"{}\" — {body} ({time})", c.quote)
            }
        }
    }
}

fn format_endnote_marker(num: usize, lang: Lang) -> String {
    match lang {
        Lang::Ja => format!("[※{num}]"),
        Lang::En => format!("[{num}]"),
    }
}

fn format_endnote_line(num: usize, c: &Comment, lang: Lang) -> String {
    let time = format_export_time(c.created);
    let body = single_line_body(&c.body);
    let para = c.start.para + 1;
    let marker = format_endnote_marker(num, lang);
    match lang {
        Lang::Ja => {
            let status = if c.done() == Some(true) { "[解決済] " } else { "" };
            if c.quote.is_empty() {
                format!("{marker} {status}P{para} — {body}（{time}）")
            } else {
                format!("{marker} {status}P{para}「{}」— {body}（{time}）", c.quote)
            }
        }
        Lang::En => {
            let status = if c.done() == Some(true) { "[Done] " } else { "" };
            if c.quote.is_empty() {
                format!("{marker} {status}P{para} — {body} ({time})")
            } else {
                format!("{marker} {status}P{para} \"{}\" — {body} ({time})", c.quote)
            }
        }
    }
}

fn convert_paragraph_with_markers(
    p: &Paragraph,
    profile: Profile,
    opts: &ExportOptions,
    markers: &[(usize, String)],
) -> String {
    if markers.is_empty() {
        return convert_paragraph(p, profile, opts);
    }
    let mut sorted: Vec<(usize, &str)> = markers
        .iter()
        .map(|(off, m)| {
            let mut o = (*off).min(p.text.len());
            while o > 0 && !p.text.is_char_boundary(o) {
                o -= 1;
            }
            // Never split a ruby or emphasis span; place marker right after it.
            if let Some(s) = p.spans.iter().find(|s| s.start < o && o < s.end) {
                o = s.end;
            }
            (o, m.as_str())
        })
        .collect();
    sorted.sort_by_key(|(o, _)| *o);

    let mut out = String::with_capacity(p.text.len() + sorted.len() * 8);
    let mut cursor = 0usize;
    let mut i = 0usize;
    while i < sorted.len() {
        let pos = sorted[i].0;
        if pos > cursor {
            out.push_str(&convert_paragraph(&p.slice(cursor..pos), profile, opts));
            cursor = pos;
        }
        while i < sorted.len() && sorted[i].0 == pos {
            out.push_str(sorted[i].1);
            i += 1;
        }
    }
    if cursor < p.text.len() {
        out.push_str(&convert_paragraph(&p.slice(cursor..p.text.len()), profile, opts));
    }
    out
}

fn append_document_lines(
    lines: &mut Vec<String>,
    d: &Document,
    comments: &[Comment],
    profile: Profile,
    opts: &ExportOptions,
    lang: Lang,
) {
    let active: Vec<&Comment> = comments.iter().filter(|c| opts.comments.includes(c)).collect();
    if active.is_empty() {
        lines.extend(d.paragraphs().iter().map(|p| convert_paragraph(p, profile, opts)));
        return;
    }
    let last_para = d.paragraphs().len().saturating_sub(1);
    if opts.comments.is_endnotes() {
        for (pi, p) in d.paragraphs().iter().enumerate() {
            let markers: Vec<(usize, String)> = active
                .iter()
                .enumerate()
                .filter(|(_, c)| c.end.para.min(last_para) == pi)
                .map(|(idx, c)| {
                    let off = if c.end.para == pi { c.end.off } else { p.text.len() };
                    (off, format_endnote_marker(idx + 1, lang))
                })
                .collect();
            lines.push(convert_paragraph_with_markers(p, profile, opts, &markers));
        }
        lines.push(String::new());
        lines.push(match lang {
            Lang::Ja => "--- 推敲メモ ---".to_string(),
            Lang::En => "--- Revision notes ---".to_string(),
        });
        for (idx, c) in active.iter().enumerate() {
            lines.push(note_line(format_endnote_line(idx + 1, c, lang), profile, opts));
        }
    } else {
        for (pi, p) in d.paragraphs().iter().enumerate() {
            lines.push(convert_paragraph(p, profile, opts));
            for c in active.iter().filter(|c| c.start.para.min(last_para) == pi) {
                lines.push(note_line(format_inline_comment(c, lang), profile, opts));
            }
        }
    }
}

/// A note's line as plain text in the profile's notation, as a title's is:
/// a `《` in its words or quote must not read as ruby on the site.
fn note_line(line: String, profile: Profile, opts: &ExportOptions) -> String {
    convert_paragraph(&Paragraph::new(line), profile, opts)
}

/// A file name from a template: `{n}`, `{title}`, `{parent}` and `{heading}`
/// replaced, and characters a file name cannot hold replaced too.
pub fn file_name(template: &str, n: &str, title: &str, parent: &str, heading: &str) -> String {
    let part = |s: &str| if s.trim().is_empty() { String::new() } else { util::sanitize_folder_name(s) };
    let out = util::fill(
        template,
        &[("{n}", n), ("{title}", &part(title)), ("{parent}", &part(parent)), ("{heading}", &part(heading))],
    );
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
    fn posting_profiles_use_the_same_notation_for_copy_and_files() {
        let opts = ExportOptions::default();
        let d = read_document("｜鷺坂《さぎさか》の《《余、白》》");
        let member = Member { title: "話", parent: "", depth: 1, doc: Some(&d), comments: &[] };
        for (profile, expected) in [
            (Profile::AlphaPolis, "#鷺坂__さぎさか__#の《《余、白》》"),
            (Profile::Hameln, "｜鷺坂《さぎさか》の《《余、白》》"),
            (Profile::Pixiv, "[[rb:鷺坂 > さぎさか]]の[[emphasismark:余、白>﹅]]"),
            (Profile::NovelUp, "｜鷺坂《さぎさか》の｜余《・》、｜白《・》"),
            (Profile::Tales, "｜鷺坂《さぎさか》の《《余、白》》"),
            (Profile::Note, "｜鷺坂《さぎさか》の｜余《・》、｜白《・》"),
            (Profile::Everystar, "｜鷺坂《さぎさか》の《《余、白》》"),
        ] {
            let (copy, problems, _) = convert_documents(&[&d], profile, &opts);
            let f = export_files(&[member], profile, &opts, &files(Split::One, "{n}", Titles::Omit));
            assert_eq!(copy, expected, "{profile:?}");
            assert_eq!(copy, f[0].text);
            assert_eq!(problems, f[0].problems);
            assert_eq!(problems.is_empty(), profile != Profile::Hameln);
        }
    }

    #[test]
    fn native_and_emulated_marks() {
        let o = ExportOptions::default();
        assert_eq!(conv("｜明日《●》", Profile::Pixiv, &o), "[[emphasismark:明日>●]]");
        let o = ExportOptions { keep_explicit_marks: true, narou_emphasis: '○', ..o };
        assert_eq!(conv("｜明日《●》", Profile::AlphaPolis, &o), "#明__●__##日__●__#");
        assert_eq!(conv("《《明　日》》", Profile::Note, &o), "｜明《○》　｜日《○》");
        assert_eq!(conv("｜明日《●》", Profile::NovelUp, &o), "｜明《●》｜日《●》");
        assert_eq!(conv("｜明日《●》", Profile::PlainReadings, &o), "明日");
    }

    #[test]
    fn destination_specific_literals_and_warnings() {
        let o = ExportOptions::default();
        let literal = Paragraph::new("《注》《《語》》");
        assert_eq!(convert_paragraph(&literal, Profile::Hameln, &o), "《注》《！《語》》");
        assert_eq!(convert_paragraph(&literal, Profile::Everystar, &o), "｜《注》｜《｜《語》》");
        assert_eq!(convert_paragraph(&literal, Profile::AlphaPolis, &o), literal.text);
        let d = read_document("語\nあ[newpage]｜字《a>b》");
        let issues = check_document(3, &d, Profile::Pixiv, &o);
        assert_eq!(
            issues,
            [
                Problem { doc: 3, para: 1, off: "あ".len(), kind: ProblemKind::ReservedNotation },
                Problem { doc: 3, para: 1, off: "あ[newpage]".len(), kind: ProblemKind::RubySymbol },
            ]
        );
        assert!(check_document(3, &d, Profile::Note, &o).is_empty());
        let d = read_document("｜A__B《えー》");
        assert_eq!(check_document(0, &d, Profile::AlphaPolis, &o)[0].kind, ProblemKind::RubySymbol);
    }

    #[test]
    fn hameln_splits_only_between_graphemes_and_checks_each_side_separately() {
        let hundred = format!("{}か\u{3099}", "字".repeat(99));
        let s = format!("《《{hundred}語》》");
        assert_eq!(conv(&s, Profile::Hameln, &ExportOptions::default()), format!("《《{hundred}》》《《語》》"));
        let over = |a: &str, b: &str| ruby_advisory(a, b).contains(&Profile::Hameln);
        assert!(!over(&"語".repeat(20), &"A1".repeat(30)));
        assert!(over(&"A".repeat(61), "字"));
        assert!(over("A", &"あ".repeat(21)));
        assert!(ruby_advisory("語", &"よ".repeat(51)).contains(&Profile::NovelUp));
    }

    #[test]
    fn counting_spaces_does_not_change_posting_minimums() {
        let opts = ExportOptions { primary_count: count::CountBasis::All, ..Default::default() };
        let d = read_document(&format!("　{}", "あ".repeat(999)));
        let (_, problems, chars) = convert_documents(&[&d], Profile::Hameln, &opts);
        assert_eq!(chars, 1000);
        assert_eq!(problems[0].kind, ProblemKind::TooShort { len: 999, min: 1000 });
    }

    #[test]
    fn input_caps_include_notation_but_not_file_encoding() {
        let o = ExportOptions { bom: true, crlf: true, ..Default::default() };
        let d = read_document(&format!("{}\n｜字《じ》", "あ".repeat(99_992)));
        let (_, problems, _) = convert_documents(&[&d], Profile::AlphaPolis, &o);
        assert_eq!(problems[0].kind, ProblemKind::TooLong { len: 100_001, max: 100_000 });
        assert!(convert_documents(&[&d], Profile::Everystar, &o).1.is_empty());
        for (n, ok) in [(999, false), (1000, true), (150_000, true), (150_001, false)] {
            let d = read_document(&"あ".repeat(n));
            assert_eq!(convert_documents(&[&d], Profile::Hameln, &o).1.is_empty(), ok);
        }
    }

    #[test]
    fn illustrated_blanks_do_not_take_a_number_or_a_file() {
        use crate::doc::Pos;
        use crate::project::ItemId;
        let plates = Document::from_plain("\n");
        let pictures = [0, 1].map(|para| {
            let at = Pos::new(para, 0);
            let kind = Kind::Illustration(ItemId::parse("sunset").unwrap());
            Comment::new(&plates, at..at, kind, String::new())
        });
        let prose = read_document("夕暮れ");
        let members = [
            Member { title: "絵", parent: "", depth: 1, doc: Some(&plates), comments: &pictures },
            Member { title: "駅", parent: "", depth: 1, doc: Some(&prose), comments: &[] },
        ];
        let files =
            Files { heading: Heading::ChapterKanji, ..files(Split::PerDocument, "{heading}.txt", Titles::Every) };
        let output = export_files(&members, Profile::PlainText, &ExportOptions::default(), &files);
        assert_eq!(output.len(), 1);
        assert_eq!(output[0].name, "第一章.txt");
        assert_eq!(output[0].text, "第一章\n\n夕暮れ");
    }

    #[test]
    fn pixiv_chapters_skip_empty_items_and_break_only_between_pages() {
        let docs: Vec<Document> = ["", "あ", "", "い", "う", ""].map(read_document).into();
        let members = manuscript(&docs);
        let export = |titles, split| {
            export_files(&members, Profile::Pixiv, &ExportOptions::default(), &files(split, "{n}", titles))
        };
        assert_eq!(
            export(Titles::PixivTopLevel, Split::One)[0].text,
            "[chapter:第一章]\nあ\n[newpage]\nい\n[newpage]\n[chapter:第二章]\nう"
        );
        let f = export(Titles::PixivDocuments, Split::TopLevel);
        assert_eq!(f[0].text, "[chapter:第一話]\nあ\n[newpage]\n[chapter:第二話]\nい");
        assert_eq!(f[1].text, "[chapter:第三話]\nう");
        assert_eq!(export(Titles::Omit, Split::One)[0].text, "あ\n\nい\n\nう");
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

        // An explicit emphasis span preceded by a literal bar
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
            .map(|&(title, parent, depth, doc)| Member {
                title,
                parent,
                depth,
                doc: doc.map(|i| &docs[i]),
                comments: &[],
            })
            .collect()
    }

    fn files(split: Split, template: &str, titles: Titles) -> Files {
        Files { split, template: template.into(), titles, heading: Heading::Original }
    }

    #[test]
    fn files_are_cut_at_the_chosen_level() {
        let docs: Vec<Document> = ["序", "あ", "い", "う", "え", "お"].map(read_document).into();
        let members = manuscript(&docs);
        let o = ExportOptions::default();
        let names = |split| -> Vec<(String, String)> {
            export_files(&members, Profile::PlainText, &o, &files(split, DEFAULT_TEMPLATE, Titles::Omit))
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
        let f = export_files(&members, Profile::PlainText, &o, &files(Split::TopLevel, "{n}.txt", Titles::Omit));
        let got: Vec<(&str, &str)> = f.iter().map(|f| (f.name.as_str(), f.text.as_str())).collect();
        assert_eq!(got, [("01.txt", "あ"), ("02.txt", "い")], "the second chapter has no text left");
    }

    #[test]
    fn files_write_titles() {
        let docs: Vec<Document> = ["序", "あ", "い", "う", "え", "お"].map(read_document).into();
        let members = manuscript(&docs);
        let o = ExportOptions { separator_line: "＊".into(), ..Default::default() };
        let first = |titles| {
            export_files(&members, Profile::PlainText, &o, &files(Split::TopLevel, "{n}", titles))
                .swap_remove(1)
                .text
        };
        assert_eq!(first(Titles::File), "第二章\n\nえ");
        let f = export_files(&members[1..5], Profile::PlainText, &o, &files(Split::One, "{n}", Titles::Every));
        assert_eq!(f[0].text, "第一章\n\n序\n\n＊\n\n第一話\n\nあ\n\n＊\n\n場面\n\nい\n\n＊\n\n第二話\n\nう");
        let doc = read_document("本文");
        let m = [Member { title: "《序》", parent: "", depth: 0, doc: Some(&doc), comments: &[] }];
        let f = export_files(&m, Profile::Kakuyomu, &o, &files(Split::One, "{n}", Titles::File));
        assert_eq!(f[0].text, "｜《序》\n\n本文");
    }

    #[test]
    fn numbered_headings_follow_included_text_across_files() {
        let docs = ["", "朝", "昼", "除外", "", "夜"].map(read_document);
        let mut members = manuscript(&docs);
        members[1].title = "駅での再会";
        members[2].title = "再会";
        members[4].doc = None;
        let export = |titles, split, profile| {
            let files =
                Files { split, template: "{n}_{heading}_{title}.txt".into(), titles, heading: Heading::EpisodeKanji };
            export_files(&members, profile, &ExportOptions::default(), &files)
        };
        let per_file = export(Titles::File, Split::TopLevel, Profile::PlainText);
        assert_eq!(per_file.len(), 2);
        assert_eq!(per_file[0].name, "01_第一話_駅での再会.txt");
        assert_eq!(per_file[0].text, "第一話\n\n朝\n\n昼");
        assert_eq!(per_file[1].name, "02_第二話_短編.txt");
        assert_eq!(per_file[1].text, "第二話\n\n夜");
        let every = export(Titles::Every, Split::TopLevel, Profile::PlainText);
        assert_eq!(every[0].text, "第一話\n\n朝\n\n第二話\n\n昼");
        assert_eq!(every[1].text, "第三話\n\n夜");
        assert_eq!(every[0].chars, 2);
        let omitted = export(Titles::Omit, Split::PerDocument, Profile::PlainText);
        assert_eq!(omitted[0].name, "01_第一話_再会.txt");
        assert_eq!(omitted[0].text, "朝");
        let by_folder = export(Titles::PixivTopLevel, Split::One, Profile::Pixiv);
        assert_eq!(by_folder[0].text, "[chapter:第一話]\n朝\n[newpage]\n昼\n[newpage]\n[chapter:第二話]\n夜");
        let by_doc = export(Titles::PixivDocuments, Split::TopLevel, Profile::Pixiv);
        assert_eq!(by_doc[0].text, "[chapter:第一話]\n朝\n[newpage]\n[chapter:第二話]\n昼");
        assert_eq!(by_doc[1].text, "[chapter:第三話]\n夜");
    }

    #[test]
    fn file_names_follow_the_template() {
        assert_eq!(file_name("{n}_{parent}_{title}.txt", "07", "第一話", "第一章", ""), "07_第一章_第一話.txt");
        assert_eq!(
            file_name("{heading}.txt", "01", "", "x", "a/b: {parent}?"),
            "a_b_ {parent}_.txt",
            "values are not read as placeholders"
        );
        assert_eq!(file_name("{x}{n}{", "01", "", "", ""), "{x}01{");
        assert_eq!(file_name("{parent}{title}.txt", "01", "CON", " ", ""), "_CON.txt");
        let long = file_name(DEFAULT_TEMPLATE, "01", &"長".repeat(100), "", "");
        assert!(long.len() <= MAX_NAME && long.starts_with("01_長長") && long.ends_with("長.txt"), "{long}");
        assert_eq!(file_name(&format!(".{}x", " ".repeat(199)), "01", "", "", ""), "_", "still a name once shortened");
        let docs: Vec<Document> = (0..100).map(|i| read_document(&format!("本文{i}"))).collect();
        let m: Vec<Member> =
            docs.iter().map(|d| Member { title: "同じ", parent: "", depth: 1, doc: Some(d), comments: &[] }).collect();
        let o = ExportOptions::default();
        let f = export_files(&m, Profile::PlainText, &o, &files(Split::PerDocument, "{title}.txt", Titles::Omit));
        assert_eq!((f[0].name.as_str(), f[1].name.as_str(), f[99].name.as_str()), ("同じ.txt", "同じ (2).txt", "同じ (100).txt"));
        let f = export_files(&m, Profile::PlainText, &o, &files(Split::PerDocument, "{n}", Titles::Omit));
        assert_eq!((f[0].name.as_str(), f[99].name.as_str()), ("001", "100"), "numbers are as wide as the last");
    }

    #[test]
    fn files_carry_their_problems_and_counts() {
        let docs: Vec<Document> = ["序", "｜一二三四五六七八九十一《じゅういち》", "い", "う", "え", "お"].map(read_document).into();
        let members = manuscript(&docs);
        let o = ExportOptions { crlf: true, bom: true, ..Default::default() };
        let f = export_files(&members, Profile::Narou, &o, &files(Split::TopLevel, "{n}", Titles::Omit));
        let kinds: Vec<(usize, &ProblemKind)> = f[0].problems.iter().map(|p| (p.doc, &p.kind)).collect();
        assert_eq!(kinds, [(2, &ProblemKind::RubyBaseTooLong { len: 11, max: 10 }), (1, &ProblemKind::TooShort { len: 14, min: 200 })]);
        assert_eq!(f[0].chars, 14, "readings are not counted");
        assert!(f[1].text.starts_with('\u{FEFF}'));
        assert!(f[0].text.contains("\r\n\r\n"));
    }

    #[test]
    fn the_ruby_advisory_names_every_site_whose_limits_a_ruby_exceeds() {
        assert_eq!(ruby_advisory("一二三四五六七八九十一", "じゅういち"), [Profile::Narou]);
        assert_eq!(ruby_advisory("鏤刻", &"る".repeat(11)), [Profile::Narou]);
        assert_eq!(
            ruby_advisory(&"字".repeat(21), "じ"),
            [Profile::Kakuyomu, Profile::Narou, Profile::Hameln, Profile::Everystar]
        );
        assert!(ruby_advisory("鏤刻", "るこく").is_empty());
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

    #[test]
    fn self_proofreading_export_includes_revision_notes() {
        use crate::doc::Pos;
        let doc = read_document("｜鷺坂町《さぎさかちょう》に着いた。\n「まだ間に合う」");
        let ts = Timestamp::parse("2026-12-15T00:00:00Z").unwrap();
        let c1 = Comment::with_timestamp(
            &doc,
            Pos::new(0, 0)..Pos::new(0, "鷺坂町".len()),
            Kind::REVISION,
            "ここで伏線を張る".into(),
            ts,
        );
        let mut c2 = Comment::with_timestamp(
            &doc,
            Pos::new(1, 0)..Pos::new(1, "「まだ間に合う」".len()),
            Kind::REVISION,
            "口調を直す".into(),
            ts,
        );
        c2.set_done(true);
        let comments = [c1, c2];
        let members = [Member { title: "第一話", parent: "", depth: 1, doc: Some(&doc), comments: &comments }];
        let f_cfg = files(Split::One, "{n}.txt", Titles::Omit);

        // Omit leaves prose completely clean.
        let omitted = export_files_in(&members, Profile::PlainText, &ExportOptions::default(), &f_cfg, Lang::Ja);
        assert_eq!(omitted[0].text, "鷺坂町に着いた。\n「まだ間に合う」");

        // InlineOpen includes only unresolved comments right after their paragraph.
        let inline_open = export_files_in(
            &members,
            Profile::PlainText,
            &ExportOptions { comments: CommentExport::InlineOpen, ..Default::default() },
            &f_cfg,
            Lang::Ja,
        );
        assert!(inline_open[0].text.contains("【推敲メモ】「鷺坂町」— ここで伏線を張る"));
        assert!(!inline_open[0].text.contains("口調を直す"));

        // InlineAll includes resolved comments too.
        let inline_all = export_files_in(
            &members,
            Profile::PlainText,
            &ExportOptions { comments: CommentExport::InlineAll, ..Default::default() },
            &f_cfg,
            Lang::Ja,
        );
        assert!(inline_all[0].text.contains("【解決済】「「まだ間に合う」」— 口調を直す"));

        // Endnotes place markers in the prose without breaking ruby notation, and list notes at the end.
        let endnotes = export_files_in(
            &members,
            Profile::Kakuyomu,
            &ExportOptions { comments: CommentExport::EndnotesAll, ..Default::default() },
            &f_cfg,
            Lang::Ja,
        );
        assert!(endnotes[0].text.starts_with("｜鷺坂町《さぎさかちょう》[※1]に着いた。"));
        assert!(endnotes[0].text.contains("--- 推敲メモ ---"));
        assert!(endnotes[0].text.contains("[※1] P1「鷺坂町」— ここで伏線を張る"));
        assert!(endnotes[0].text.contains("[※2] [解決済] P2「「まだ間に合う」」— 口調を直す"));
        assert_eq!(endnotes[0].chars, count::count_document(&doc).no_whitespace);
    }

    #[test]
    fn foreshadowing_links_and_illustrations_never_reach_text_exports() {
        use crate::comments::Target;
        use crate::doc::Pos;
        use crate::project::ItemId;
        let doc = read_document("鷺坂町に着いた。\n「まだ間に合う」");
        let ts = Timestamp::parse("2026-12-15T00:00:00Z").unwrap();
        let note = |p: usize, len: usize, kind: Kind, body: &str| {
            Comment::with_timestamp(&doc, Pos::new(p, 0)..Pos::new(p, len), kind, body.into(), ts)
        };
        let target = Target::Document(ItemId::parse("01JFDOCA").unwrap());
        let mut paid = note(1, "「まだ".len(), Kind::FORESHADOWING, "回収済みの伏線");
        paid.set_done(true);
        let comments = [
            note(0, "鷺坂町".len(), Kind::REVISION, "描写を足す"),
            note(0, "鷺坂".len(), Kind::FORESHADOWING, "地名の伏線"),
            paid,
            note(1, "「まだ間に合う」".len(), Kind::Link(target), "設定資料へ"),
            note(1, 0, Kind::Illustration(ItemId::parse("station").unwrap()), "駅の挿絵"),
        ];
        let member = |c| [Member { title: "第一話", parent: "", depth: 1, doc: Some(&doc), comments: c }];
        let (all, just) = (member(&comments[..]), member(&comments[..1]));
        let f_cfg = files(Split::One, "{n}.txt", Titles::Omit);
        for (profile, how) in [
            (Profile::PlainText, CommentExport::InlineAll),
            (Profile::PlainText, CommentExport::InlineOpen),
            (Profile::Kakuyomu, CommentExport::EndnotesAll),
            (Profile::Narou, CommentExport::EndnotesOpen),
        ] {
            let opts = ExportOptions { comments: how, ..Default::default() };
            let with_all = export_files_in(&all, profile, &opts, &f_cfg, Lang::Ja);
            let with_revision = export_files_in(&just, profile, &opts, &f_cfg, Lang::Ja);
            assert_eq!(with_all[0].text, with_revision[0].text, "{profile:?} {how:?}");
            assert!(with_all[0].text.contains("描写を足す"), "{profile:?} {how:?}");
            for kept in ["駅名の伏線", "回収済みの伏線", "設定資料へ", "駅の挿絵"] {
                assert!(!with_all[0].text.contains(kept), "{profile:?} {how:?} prints {kept}");
            }
        }
    }
}
