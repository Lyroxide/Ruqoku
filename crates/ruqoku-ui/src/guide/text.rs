//! The guide's text in parts: the sections of a page, and what a search finds
//! in them.

use std::ops::Range;

use ruqoku_core::fuzzy;

/// The part of a page under one of its headings.
pub(super) struct Section {
    pub heading: &'static str,
    pub body: &'static str,
    /// The body as it reads, without its marks.
    pub plain: String,
}

/// What comes before a page's first section, and its sections.
pub(super) fn split(page: &'static str) -> (&'static str, Vec<Section>) {
    let mut starts = Vec::new();
    let (mut at, mut code) = (0, false);
    for line in page.split_inclusive('\n') {
        if line.starts_with("```") {
            code = !code;
        }
        if !code && line.starts_with("## ") {
            starts.push((at, at + line.len()));
        }
        at += line.len();
    }
    let lead = &page[..starts.first().map_or(page.len(), |s| s.0)];
    let sections = starts.iter().enumerate().map(|(i, &(from, text))| {
        let end = starts.get(i + 1).map_or(page.len(), |s| s.0);
        let body = page[text..end].trim();
        Section { heading: page[from + 3..text].trim(), body, plain: plain(body) }
    });
    (lead.trim(), sections.collect())
}

/// Markdown as it reads, on one line.
pub(super) fn plain(markdown: &str) -> String {
    let mut out = String::with_capacity(markdown.len());
    let mut code = false;
    for line in markdown.lines() {
        let line = line.trim();
        if line.starts_with("```") {
            code = !code;
            continue;
        }
        let rule = line.starts_with('|') && line.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '));
        if line.is_empty() || rule {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        if code { out.push_str(line) } else { inline(unmarked(line), &mut out) }
    }
    let words: Vec<&str> = out.split(' ').filter(|w| !w.is_empty()).collect();
    words.join(" ")
}

/// A line without the mark that makes it a heading, a list's item or a quote.
fn unmarked(line: &str) -> &str {
    for mark in ["- ", "* ", "> "] {
        if let Some(rest) = line.strip_prefix(mark) {
            return rest;
        }
    }
    if line.starts_with('#') {
        return line.trim_start_matches('#').trim_start();
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    line[digits..].strip_prefix(". ").filter(|_| digits > 0).unwrap_or(line)
}

/// Adds a line's words to `out`: of a link its text, and nothing of what only
/// sets a word apart.
fn inline(line: &str, out: &mut String) {
    let mut code = false;
    let mut chars = line.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '`' => code = !code,
            _ if code => out.push(c),
            '\\' => out.extend(chars.next().map(|(_, c)| c)),
            '*' if line[i..].starts_with("**") => {
                chars.next();
            }
            '|' => out.push(' '),
            '[' => {}
            ']' if line[i..].starts_with("](") => {
                for (_, c) in chars.by_ref() {
                    if c == ')' {
                        break;
                    }
                }
            }
            ']' => {}
            c => out.push(c),
        }
    }
}

/// Whether every word of `query` is somewhere in `texts`.
pub(super) fn holds(query: &str, texts: &[&str]) -> bool {
    query.split_whitespace().all(|word| texts.iter().any(|t| fuzzy::contains(word, t)))
}

/// How many characters are searched for a word at a time.
const STRETCH: usize = 80;

/// Where the first of `query`'s words that `text` has stands in it, in bytes.
fn place(query: &str, text: &str) -> Option<Range<usize>> {
    let bounds: Vec<usize> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
    let find = |word: &str| {
        // A stretch goes on far enough into the next to hold a word that
        // stands across their border. A half-width kana and the mark that
        // voices it are two characters where the word has one.
        let long = STRETCH + 2 * word.chars().count();
        let stretch = |from: usize| &bounds[from..(from + long + 1).min(bounds.len())];
        let holds = |bounds: &[usize]| fuzzy::contains(word, &text[bounds[0]..bounds[bounds.len() - 1]]);
        let bounds = (0..bounds.len()).step_by(STRETCH).map(stretch).find(|bounds| holds(bounds))?;
        // The shortest beginning of the stretch that has the word ends with
        // it, and the shortest end of that beginning starts with it.
        let end = *bounds.get(bounds.partition_point(|&e| !fuzzy::contains(word, &text[bounds[0]..e])))?;
        let starts = bounds.partition_point(|&s| s <= end && fuzzy::contains(word, &text[s..end]));
        Some(bounds[starts.checked_sub(1)?]..end)
    };
    query.split_whitespace().filter_map(find).min_by_key(|at| at.start)
}

/// How much of a section is quoted before what was found in it, and after it,
/// in characters, and how much where only its heading was found.
const BEFORE: usize = 24;
const AFTER: usize = 60;
const START: usize = 70;

/// A piece of `text` round what the search found in it, and where in the piece
/// that is. The start of the text where it has none of the search's words.
pub(super) fn quote(query: &str, text: &str) -> (String, Option<Range<usize>>) {
    let forward = |from: usize, n: usize| text[from..].char_indices().nth(n).map_or(text.len(), |(i, _)| from + i);
    let cut = |end: usize| if end < text.len() { "…" } else { "" };
    let Some(found) = place(query, text) else {
        let end = forward(0, START);
        return (format!("{}{}", &text[..end], cut(end)), None);
    };
    let start = text[..found.start].char_indices().rev().nth(BEFORE - 1).map_or(0, |(i, _)| i);
    let end = forward(found.end, AFTER);
    let lead = if start > 0 { "…" } else { "" };
    let at = lead.len() + found.start - start;
    (format!("{lead}{}{}", &text[start..end], cut(end)), Some(at..at + found.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "最初の段落。\n\n## ルビを付ける\n\n親文字を**選択**し、`Ctrl+R` を押します。\n\n\
        ```\n## 見出しではない\n```\n\n## 表\n\n| キー | 働き |\n|---|---|\n| Ctrl+\\\\ | [分割](../panes/)する |\n";

    #[test]
    fn a_page_is_split_at_its_headings_and_not_inside_code() {
        let (lead, sections) = split(PAGE);
        assert_eq!(lead, "最初の段落。");
        assert_eq!(sections.iter().map(|s| s.heading).collect::<Vec<_>>(), ["ルビを付ける", "表"]);
        assert!(sections[0].body.starts_with("親文字を") && sections[0].body.ends_with("```"));
        assert_eq!(split("見出しがない").0, "見出しがない");
    }

    #[test]
    fn a_body_reads_without_its_marks() {
        let (_, sections) = split(PAGE);
        assert_eq!(sections[0].plain, "親文字を選択し、Ctrl+R を押します。 ## 見出しではない");
        assert_eq!(sections[1].plain, "キー 働き Ctrl+\\ 分割する");
        assert_eq!(plain("### 種類\n- 一つ目\n2. 二つ目\n> 引用\n2026年"), "種類 一つ目 二つ目 引用 2026年");
    }

    #[test]
    fn every_word_has_to_be_somewhere() {
        assert!(holds("ルビ 押す", &["ルビを付ける", "キーを押す"]));
        assert!(holds("ﾙﾋﾞ", &["ルビを付ける"]));
        assert!(!holds("ルビ 傍点", &["ルビを付ける", "キーを押す"]));
    }

    #[test]
    fn a_quote_is_cut_round_what_was_found() {
        let text = format!("{}ルビは小さな読み仮名です。{}", "前".repeat(40), "後".repeat(80));
        let (quoted, at) = quote("るび", &text);
        let at = at.unwrap();
        assert_eq!(&quoted[at.clone()], "ルビ");
        assert!(quoted.starts_with("…前") && quoted.ends_with("後…"));
        assert_eq!(quoted[..at.start].chars().count(), 1 + BEFORE);
        assert_eq!(quoted[at.end..].chars().count(), AFTER + 1);
    }

    #[test]
    fn a_word_is_found_across_the_border_of_two_stretches() {
        for before in STRETCH - 4..=STRETCH + 1 {
            let text = format!("{}ﾀﾞﾝｽの夜{}", "前".repeat(before), "後".repeat(200));
            let at = place("だんす", &text).unwrap();
            assert_eq!(&text[at], "ﾀﾞﾝｽ", "after {before} characters");
        }
    }

    #[test]
    fn a_short_text_is_quoted_whole() {
        assert_eq!(quote("fonts", "Fonts"), ("Fonts".into(), Some(0..5)));
        assert_eq!(quote("ない", "短い文。"), ("短い文。".into(), None));
        let (start, at) = quote("ない", &"長".repeat(100));
        assert_eq!((start.chars().count(), at), (START + 1, None));
    }

    #[test]
    fn the_word_that_stands_first_is_the_one_marked() {
        let (quoted, at) = quote("傍点 ルビ", "ルビと傍点。");
        assert_eq!(&quoted[at.unwrap()], "ルビ");
    }
}
