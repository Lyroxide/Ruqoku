//! Manuscript conventions. A warning describes both the visible mark and
//! the small edit that fixes it, even when the edit is an insertion.

use std::ops::Range;

use crate::doc::{Document, Paragraph, Pos};
use crate::edit::{self, Change};
use crate::history::Selection;
use crate::text::{self, FULLWIDTH_SPACE};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checks {
    pub closing: Vec<char>,
    pub paired_marks: bool,
    pub spacing: bool,
    pub indent: Option<Vec<char>>,
    pub trailing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    Period,
    Dots,
    Hyphens,
    OddEllipsis,
    OddDash,
    MissingSpace,
    NarrowSpace,
    Indent,
    Outdent,
    Trailing,
}

impl Rule {
    pub fn hint(self) -> &'static str {
        match self {
            Self::Period => "warning.period",
            Self::Dots => "warning.dots",
            Self::Hyphens => "warning.hyphens",
            Self::OddEllipsis => "warning.ellipsis",
            Self::OddDash => "warning.dash",
            Self::MissingSpace => "warning.space",
            Self::NarrowSpace => "warning.narrow",
            Self::Indent => "warning.indent",
            Self::Outdent => "warning.outdent",
            Self::Trailing => "warning.trailing",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Warning {
    pub para: usize,
    /// Byte range to underline, always nonempty.
    pub start: usize,
    pub end: usize,
    pub rule: Rule,
}

impl Warning {
    /// Each finding needs a distinct caret stop, including an indent
    /// and a punctuation warning on the same first character.
    pub fn pos(self) -> Pos {
        Pos::new(self.para, if self.rule == Rule::Indent { 0 } else { self.end })
    }

    pub fn fix(self) -> (Range<Pos>, &'static str) {
        let a = Pos::new(self.para, self.start);
        let b = Pos::new(self.para, self.end);
        match self.rule {
            Rule::Period | Rule::Outdent | Rule::Trailing => (a..b, ""),
            Rule::Dots => (a..b, "……"),
            Rule::Hyphens => (a..b, "――"),
            Rule::OddEllipsis => (b..b, "…"),
            Rule::OddDash => (b..b, "―"),
            Rule::MissingSpace => (b..b, "\u{3000}"),
            Rule::NarrowSpace => (a..b, "\u{3000}"),
            Rule::Indent => (a..a, "\u{3000}"),
        }
    }

    fn safe_in(self, p: &Paragraph) -> bool {
        let (r, _) = self.fix();
        let next = p.spans.partition_point(|s| s.end <= r.start.off);
        p.spans.get(next).is_none_or(|s| s.start >= r.end.off)
            && text::is_boundary(&p.text, self.start)
            && text::is_boundary(&p.text, self.end)
    }
}

/// Keep ASCII tokens (paths, URLs, command flags and identifiers) and
/// longer runs such as scene separators out of the substitutions.
fn shortcut(s: &str, end: usize, c: char) -> Option<(usize, Rule)> {
    let (token, rule) = match c {
        '.' => ("...", Rule::Dots),
        '-' => ("--", Rule::Hyphens),
        _ => return None,
    };
    let before = s[..end].strip_suffix(token)?;
    let in_token = |c: char| c.is_ascii_alphanumeric() || "_./\\-:@#?=&%".contains(c);
    if before.ends_with(in_token) || s[end..].starts_with(in_token) {
        return None;
    }
    Some((before.len(), rule))
}

fn space_after(s: &str, end: usize) -> Option<Rule> {
    let rest = &s[end..];
    if rest.starts_with(char::is_alphanumeric) {
        Some(Rule::MissingSpace)
    } else if rest.strip_prefix(' ').is_some_and(|r| r.starts_with(char::is_alphanumeric)) {
        Some(Rule::NarrowSpace)
    } else {
        None
    }
}

/// Only a shortcut completed by this commit, or prose just committed
/// after a punctuation run. Never act on the text ahead of the caret.
pub(crate) fn typed(p: &Paragraph, para: usize, inserted: Range<usize>, marks: bool, spacing: bool) -> Vec<Warning> {
    let mut out = Vec::new();
    let s = &p.text;
    let start = inserted.start;
    for (i, c) in s[inserted].char_indices() {
        let at = start + i;
        let end = at + c.len_utf8();
        let w = if marks && let Some((start, rule)) = shortcut(s, end, c) {
            Warning { para, start, end, rule }
        } else if spacing && s[..at].ends_with(['！', '？']) && space_after(s, at) == Some(Rule::MissingSpace) {
            Warning { para, start: at - '！'.len_utf8(), end: at, rule: Rule::MissingSpace }
        } else {
            continue;
        };
        // A reading being typed does not have a ruby span until its
        // closing bracket arrives.
        let in_reading = s[..w.start]
            .rfind([text::OPEN_RUBY, text::CLOSE_RUBY])
            .is_some_and(|i| s[i..].starts_with(text::OPEN_RUBY));
        if !in_reading && w.safe_in(p) {
            out.push(w);
        }
    }
    out
}

pub fn paragraph_warnings(p: &Paragraph, para: usize, checks: &Checks, out: &mut Vec<Warning>) {
    let s = p.text.as_str();
    let Some(first) = s.chars().next() else { return };
    let mut add = |start, end, rule| {
        let w = Warning { para, start, end, rule };
        if w.safe_in(p) {
            out.push(w);
        }
    };
    if let Some(suppress) = &checks.indent {
        if !first.is_whitespace() && !suppress.contains(&first) {
            add(0, text::next_boundary(s, 0), Rule::Indent);
        } else if first == FULLWIDTH_SPACE && s[first.len_utf8()..].starts_with(|c| suppress.contains(&c)) {
            add(0, first.len_utf8(), Rule::Outdent);
        }
    }
    if checks.paired_marks || checks.spacing || !checks.closing.is_empty() {
        let mut chars = s.char_indices().peekable();
        while let Some((start, c)) = chars.next() {
            let end = start + c.len_utf8();
            match c {
                '。' if !checks.closing.is_empty() => {
                    let mut end = end;
                    while chars.next_if(|&(_, next)| next == c).is_some() {
                        end += c.len_utf8();
                    }
                    if chars.peek().is_some_and(|(_, next)| checks.closing.contains(next)) {
                        add(start, end, Rule::Period);
                    }
                }
                '.' | '-' if checks.paired_marks => {
                    if let Some((a, rule)) = shortcut(s, end, c) {
                        add(a, end, rule);
                    }
                }
                '…' | '―' if checks.paired_marks => {
                    let mut odd = true;
                    let mut last = start;
                    while let Some((i, _)) = chars.next_if(|&(_, next)| next == c) {
                        odd = !odd;
                        last = i;
                    }
                    if odd {
                        add(last, last + c.len_utf8(), if c == '…' { Rule::OddEllipsis } else { Rule::OddDash });
                    }
                }
                '！' | '？' if checks.spacing => match space_after(s, end) {
                    Some(Rule::MissingSpace) => add(start, end, Rule::MissingSpace),
                    Some(Rule::NarrowSpace) => add(end, end + 1, Rule::NarrowSpace),
                    _ => {}
                },
                _ => {}
            }
        }
    }
    if checks.trailing {
        let trimmed = s.trim_end().len();
        // A paragraph holding only the editor's provisional indent is blank.
        if trimmed > 0 && trimmed < s.len() {
            add(trimmed, s.len(), Rule::Trailing);
        }
    }
}

pub fn document_warnings(d: &Document, paras: Range<usize>, checks: &Checks) -> Vec<Warning> {
    let mut out = Vec::new();
    for i in paras {
        paragraph_warnings(d.para(i), i, checks, &mut out);
    }
    out
}

/// Apply findings in reverse so their original offsets stay valid.
pub fn apply(doc: &mut Document, findings: &[Warning], sel: Selection) -> (Vec<Change>, Selection) {
    let mut changes = Vec::with_capacity(findings.len());
    let (mut a, mut b) = (sel.start(), sel.end());
    for w in findings.iter().rev() {
        let (range, replacement) = w.fix();
        let e = edit::insert_text(doc, range, replacement);
        a = e.replaced.map(a, sel.is_empty());
        b = e.replaced.map(b, true);
        changes.push(e.change);
    }
    let after = if sel.anchor <= sel.head { Selection::new(a, b) } else { Selection::new(b, a) };
    (changes, after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notation;
    use crate::settings::AssistSettings;
    use proptest::prelude::*;

    fn tidy(s: &str, checks: &Checks) -> String {
        let mut d = Document::from_plain(s);
        let ws = document_warnings(&d, 0..d.len(), checks);
        assert!(ws.windows(2).all(|w| w[0].pos() < w[1].pos()));
        let (changes, _) = apply(&mut d, &ws, Selection::default());
        assert!(changes.iter().all(|c| !c.is_noop()));
        d.check_invariants().unwrap();
        let left = document_warnings(&d, 0..d.len(), checks);
        assert!(left.is_empty(), "a second pass over {:?} found {left:?}", d.plain_text());
        d.plain_text()
    }

    #[test]
    fn punctuation_examples() {
        let checks = AssistSettings::default().checks(false);
        for (input, expected) in [
            ("「はい。」\n『いいえ。』と。", "「はい」\n『いいえ』と。"),
            ("雨。雨。。」", "雨。雨」"),
            ("あ...あ--あ…あ―", "あ……あ――あ……あ――"),
            ("………え―――", "…………え――――"),
            ("え！？本当に？", "え！？　本当に？"),
            ("待て！！逃げるな！", "待て！！　逃げるな！"),
            ("何？ 次！ 今？\n次", "何？　次！　今？\n次"),
            ("雨。 \t　\n\n雪。　", "雨。\n\n雪。"),
        ] {
            assert_eq!(tidy(input, &checks), expected);
        }
        for s in [
            "「本当？」「本当！？」「うん！」『何？』",
            "え？……そう！？　うん。何？\n続き",
            "コーヒー――…………",
            "https://example.org/a--b/...?q=x foo--bar 1...2 --help",
            "----\n......\n…\u{fe0f}！\u{fe0f}あ",
        ] {
            assert_eq!(tidy(s, &checks), s);
        }
    }

    #[test]
    fn configured_brackets_blank_lines_and_disabled_rules() {
        let mut checks = AssistSettings::default().checks(true);
        checks.closing = vec!['】'];
        assert_eq!(tidy("雨。\n　「はい。」\n【朝。】\n\n　", &checks), "　雨。\n「はい。」\n【朝】\n\n　");
        let s = "雨…え？次--　\n「はい。」";
        assert_eq!(tidy(s, &Checks::default()), s);
        let spacing = Checks { spacing: true, ..Default::default() };
        assert_eq!(tidy(s, &spacing), "雨…え？　次--　\n「はい。」");
    }

    #[test]
    fn selected_paragraph_keeps_spans_and_backward_selection() {
        let mut d = notation::read_document("前…\n雨...｜東京《とうきょう》？《《次》》― \n後…");
        let before = d.clone();
        let sel = Selection::new(Pos::new(1, d.para(1).len()), Pos::new(1, 0));
        let ws = document_warnings(&d, 1..2, &AssistSettings::default().checks(true));
        let (changes, after) = apply(&mut d, &ws, sel);
        assert_eq!(notation::write_document(&d), "前…\n　雨……｜東京《とうきょう》？　《《次》》――\n後…\n");
        assert_eq!(after, Selection::new(Pos::new(1, d.para(1).len()), Pos::new(1, 0)));
        for ch in changes.iter().rev() {
            ch.revert(&mut d);
        }
        assert_eq!(d, before);
    }

    #[test]
    fn no_replacements_inside_ruby_or_emphasis() {
        let d = notation::read_document("｜え？何《...》と《《あ--い》》");
        assert_eq!(d.para(0).spans.len(), 2);
        assert!(document_warnings(&d, 0..1, &AssistSettings::default().checks(false)).is_empty());
    }

    proptest! {
        #[test]
        fn tidy_is_idempotent(parts in prop::collection::vec(
            prop::sample::select(vec!["雨", "a", "　", " ", "！", "？", "…", "―", "。", "「", "」", "...", "--", "\n"]),
            0..50,
        )) {
            tidy(&parts.concat(), &AssistSettings::default().checks(true));
        }
    }
}
