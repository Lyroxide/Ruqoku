//! A saved page as the web snapshot viewer shows it: its blocks,
//! links, pictures and emphasis as Markdown, with every character of its
//! text escaped, so that nothing in the page is read as Markdown. The
//! viewer finds and highlights text only in Markdown, and shows each of its
//! blocks on its own, which keeps a long page quick to scroll.

use super::{local_asset, tree};
use crate::text::is_wide;

/// A saved page, ready for the viewer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageMarkdown {
    pub markdown: String,
    /// Each picture of the item's own the page shows, by its `img src` as
    /// written (`assets/<name>`), once, in order.
    pub pictures: Vec<String>,
}

#[rustfmt::skip]
const BLOCKS: &[&str] = &[
    "center", "details", "summary", "fieldset", "legend", "hgroup",
    "address", "article", "blockquote", "caption", "dd", "div", "dl", "dt", "figcaption", "figure", "h1", "h2", "h3",
    "h4", "h5", "h6", "header", "hr", "li", "main", "ol", "p", "pre", "section", "table", "tbody", "td", "tfoot",
    "th", "thead", "tr", "ul",
];

/// `page`, a saved page that passed the allow-list, as Markdown.
/// A picture keeps its source as written; the viewer decides what loads.
pub fn markdown(page: &str) -> PageMarkdown {
    // HTML permits arbitrarily deep nesting. Keep the text below a safe
    // depth without recursing through the rest of the page on the UI stack.
    let mut nodes = tree::parse(page);
    let mut stack = vec![(0, 0)];
    while let Some((i, depth)) = stack.pop() {
        if depth == 64 && !nodes[i].children.is_empty() {
            nodes[i].kind = tree::Kind::Text(tree::text(&nodes, i));
            nodes[i].children.clear();
        } else {
            stack.extend(nodes[i].children.iter().map(|&c| (c, depth + 1)));
        }
    }
    let mut walk = Walk { nodes: &nodes, pictures: Vec::new() };
    let body = (0..nodes.len()).find(|&i| walk.tag(i) == Some("body")).unwrap_or(0);
    let markdown = walk.blocks(body).join("\n\n");
    PageMarkdown { markdown, pictures: walk.pictures }
}

struct Walk<'a> {
    nodes: &'a [tree::Node],
    pictures: Vec<String>,
}

impl<'a> Walk<'a> {
    fn tag(&self, i: usize) -> Option<&'a str> {
        match &self.nodes[i].kind {
            tree::Kind::Element { name, .. } => Some(&name.local),
            _ => None,
        }
    }

    fn attr(&self, i: usize, name: &str) -> Option<&'a str> {
        match &self.nodes[i].kind {
            tree::Kind::Element { attrs, .. } => attrs.iter().find(|a| &*a.name.local == name).map(|a| &*a.value),
            _ => None,
        }
    }

    fn children(&self, i: usize) -> &'a [usize] {
        &self.nodes[i].children
    }

    /// The Markdown blocks of what is under `parent`: runs of inline content
    /// become paragraphs, between the blocks it holds.
    fn blocks(&mut self, parent: usize) -> Vec<String> {
        let mut out = Vec::new();
        let mut para = Inline::new(Mode::Paragraph);
        for &c in self.children(parent) {
            match self.tag(c) {
                Some(tag) if BLOCKS.contains(&tag) => {
                    para.flush_into(&mut out);
                    self.block(c, tag, &mut out);
                }
                _ => self.inline(c, &mut para),
            }
        }
        para.flush_into(&mut out);
        out
    }

    fn block(&mut self, i: usize, tag: &str, out: &mut Vec<String>) {
        match tag {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let mut heading = Inline::new(Mode::Line);
                self.inline_children(i, &mut heading);
                if let Some(text) = heading.finish() {
                    let level = usize::from(tag.as_bytes()[1] - b'0');
                    out.push(format!("{} {text}", "#".repeat(level)));
                }
            }
            "hr" => out.push("***".to_string()),
            "pre" => {
                let code = tree::text(self.nodes, i);
                let code = code.strip_suffix('\n').unwrap_or(&code);
                if !code.trim().is_empty() {
                    let fence = "`".repeat(longest_run(code, '`').max(2) + 1);
                    out.push(format!("{fence}\n{code}\n{fence}"));
                }
            }
            "blockquote" => {
                let inner = self.blocks(i).join("\n\n");
                if !inner.is_empty() {
                    out.push(prefixed(&inner, "> ", "> "));
                }
            }
            "ul" | "ol" => {
                let previous = out.last().and_then(|block| last_marker(block));
                out.extend(self.list(i, tag == "ol", previous));
            }
            "table" => out.extend(self.table(i)),
            "dt" => {
                let mut term = Inline::new(Mode::Paragraph);
                term.wrap("<strong>", "</strong>", |t| self.inline_children(i, t));
                term.flush_into(out);
            }
            _ => out.extend(self.blocks(i)),
        }
    }

    fn list(&mut self, i: usize, ordered: bool, previous: Option<char>) -> Option<String> {
        let reversed = ordered && self.attr(i, "reversed").is_some();
        let mut n = self.attr(i, "start").and_then(|s| s.trim().parse::<i64>().ok()).unwrap_or_else(|| {
            if reversed { self.children(i).iter().filter(|&&c| self.tag(c) == Some("li")).count() as i64 } else { 1 }
        });
        // CommonMark ignores all but the first number in a list. A different
        // delimiter starts a fresh list even beside one of the same kind.
        let mut delimiter = match (ordered, previous) {
            (true, Some('.')) => ')',
            (true, _) => '.',
            (false, Some('-')) => '*',
            (false, _) => '-',
        };
        let mut items: Vec<String> = Vec::new();
        let mut indent = String::new();
        let mut last: Option<i64> = None;
        let mut loose = false;
        for &c in self.children(i) {
            match self.tag(c) {
                Some(tag @ ("ul" | "ol")) => {
                    let Some(list) = self.list(c, tag == "ol", None) else { continue };
                    if let Some(item) = items.last_mut() {
                        item.push_str(separator(&list));
                        item.push_str(&prefixed(&list, &indent, &indent));
                    } else {
                        items.push(list);
                    }
                    continue;
                }
                Some("li") => {}
                _ => continue,
            }
            let marker = if ordered {
                if let Some(value) = self.attr(c, "value").and_then(|s| s.trim().parse().ok()) {
                    n = value;
                }
                if last.is_some_and(|prev| prev.checked_add(1) != Some(n)) {
                    delimiter = if delimiter == '.' { ')' } else { '.' };
                    loose = true;
                }
                last = Some(n);
                let marker = if (0..=999_999_999).contains(&n) {
                    format!("{n}{delimiter} ")
                } else {
                    loose = true;
                    format!("{n}\\. ")
                };
                n = n.saturating_add(if reversed { -1 } else { 1 });
                marker
            } else {
                format!("{delimiter} ")
            };
            let mut item = String::new();
            for block in self.blocks(c) {
                if !item.is_empty() {
                    item.push_str(separator(&block));
                }
                item.push_str(&block);
            }
            indent = " ".repeat(marker.len());
            items.push(prefixed(&item, &marker, &indent));
        }
        let tight = !loose && items.iter().all(|it| !it.contains("\n\n"));
        (!items.is_empty()).then(|| items.join(if tight { "\n" } else { "\n\n" }))
    }

    /// A table as a GFM table, its first row the head, each cell on one
    /// line. A caption goes before it.
    fn table(&mut self, i: usize) -> Vec<String> {
        let mut out = Vec::new();
        let mut rows: Vec<Vec<String>> = Vec::new();
        for &c in self.children(i) {
            match self.tag(c) {
                Some("caption") => out.extend(self.blocks(c)),
                Some("tr") => self.table_rows(&[c], &mut rows),
                Some("thead" | "tbody" | "tfoot") => self.table_rows(self.children(c), &mut rows),
                _ => {}
            }
        }
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        if width == 0 || rows.iter().all(|r| r.iter().all(String::is_empty)) {
            return out;
        }
        let line = |cells: &[String]| {
            let mut s = String::from("|");
            for k in 0..width {
                s.push(' ');
                s.push_str(cells.get(k).map_or("", String::as_str));
                s.push_str(" |");
            }
            s
        };
        let mut table = vec![line(&rows[0]), line(&vec!["---".to_string(); width])];
        table.extend(rows[1..].iter().map(|r| line(r)));
        out.push(table.join("\n"));
        out
    }

    fn table_rows(&mut self, section: &[usize], rows: &mut Vec<Vec<String>>) {
        // Each entry is the first row free after a spanning cell. Rowspan
        // zero occupies the column through the end of this row group.
        let mut occupied = Vec::new();
        let mut index = 0;
        for &r in section {
            if self.tag(r) != Some("tr") {
                continue;
            }
            let mut row = Vec::new();
            for &cell in self.children(r) {
                if !matches!(self.tag(cell), Some("td" | "th")) {
                    continue;
                }
                while occupied.get(row.len()).is_some_and(|&until| index < until) {
                    row.push(String::new());
                }
                let span = |name| self.attr(cell, name).and_then(|s| s.trim().parse::<usize>().ok()).unwrap_or(1);
                let width = span("colspan").clamp(1, 100);
                let until = match span("rowspan") {
                    0 => section.len(),
                    n => index + n.min(65534),
                };
                let mut text = Inline::new(Mode::Cell);
                self.inline_children(cell, &mut text);
                let start = row.len();
                row.push(text.finish().unwrap_or_default());
                row.resize(start + width, String::new());
                if occupied.len() < row.len() {
                    occupied.resize(row.len(), 0);
                }
                occupied[start..row.len()].fill(until);
            }
            rows.push(row);
            index += 1;
        }
    }

    fn inline_children(&mut self, i: usize, to: &mut Inline) {
        for &c in self.children(i) {
            self.inline(c, to);
        }
    }

    fn inline(&mut self, i: usize, to: &mut Inline) {
        let tag: &'a str = match &self.nodes[i].kind {
            tree::Kind::Text(t) => return to.text(t),
            tree::Kind::Other => return self.inline_children(i, to),
            tree::Kind::Element { name, .. } => &name.local,
        };
        match tag {
            "br" => to.hard_break(),
            "img" => {
                let Some(src) = self.attr(i, "src").filter(|s| !s.is_empty()) else { return };
                if local_asset(src).is_some() && !self.pictures.iter().any(|p| p == src) {
                    self.pictures.push(src.to_string());
                }
                to.picture(self.attr(i, "alt").unwrap_or_default(), src);
            }
            "a" => match self.attr(i, "href").and_then(super::WebUrl::parse) {
                Some(url) => {
                    let close = format!("](<{}>)", escape_destination(url.as_str(), to.mode));
                    to.wrap("[", &close, |to| self.inline_children(i, to));
                }
                None => self.inline_children(i, to),
            },
            // TextView paints <mark> over Find's fill but keeps Find's ink.
            // Preserve the emphasis without competing for the background.
            "strong" | "b" | "mark" => to.wrap("<strong>", "</strong>", |to| self.inline_children(i, to)),
            "em" | "i" => to.wrap("<em>", "</em>", |to| self.inline_children(i, to)),
            "del" | "s" => to.wrap("<del>", "</del>", |to| self.inline_children(i, to)),
            "u" => to.wrap("<u>", "</u>", |to| self.inline_children(i, to)),
            "code" | "kbd" | "samp" | "pre" => {
                let code = tree::text(self.nodes, i);
                to.code(&code);
            }
            "sup" => to.wrap("<sup>", "</sup>", |to| self.inline_children(i, to)),
            "sub" => to.wrap("<sub>", "</sub>", |to| self.inline_children(i, to)),
            "q" => {
                let mut lang = None;
                let mut nested = false;
                let mut node = Some(i);
                while let Some(parent) = node {
                    lang = lang.or_else(|| self.attr(parent, "lang"));
                    if parent != i && self.tag(parent) == Some("q") {
                        nested = !nested;
                    }
                    node = self.nodes[parent].parent;
                }
                let japanese = lang.map_or_else(
                    || tree::text(self.nodes, i).chars().any(is_wide),
                    |l| l.split('-').next().is_some_and(|base| base.eq_ignore_ascii_case("ja")),
                );
                let (open, close) = match (japanese, nested) {
                    (true, false) => ("「", "」"),
                    (true, true) => ("『", "』"),
                    (false, false) => ("“", "”"),
                    (false, true) => ("‘", "’"),
                };
                to.wrap(open, close, |to| self.inline_children(i, to));
            }
            "ruby" => self.ruby(i, to),
            _ if BLOCKS.contains(&tag) => {
                to.boundary();
                self.inline_children(i, to);
                to.boundary();
            }
            "rp" => {}
            _ => self.inline_children(i, to),
        }
    }

    /// Ruby as its base with the reading after it in parentheses, as a
    /// browser without ruby shows it.
    fn ruby(&mut self, i: usize, to: &mut Inline) {
        for &c in self.children(i) {
            match self.tag(c) {
                Some("rt") => to.wrap("（", "）", |to| self.inline_children(c, to)),
                _ => self.inline(c, to),
            }
        }
    }
}

fn last_marker(block: &str) -> Option<char> {
    block.lines().rev().find_map(|line| {
        let (prefix, _) = line.split_once(' ')?;
        let marker = prefix.chars().next_back()?;
        match marker {
            '-' | '*' if prefix.len() == 1 => Some(marker),
            '.' | ')' if prefix[..prefix.len() - 1].parse::<u32>().is_ok() => Some(marker),
            _ => None,
        }
    })
}

fn separator(block: &str) -> &'static str {
    // Only a bullet or the number 1 can interrupt a paragraph in CommonMark.
    if ["- ", "* ", "1. ", "1) "].iter().any(|prefix| block.starts_with(prefix)) { "\n" } else { "\n\n" }
}

fn prefixed(text: &str, first: &str, rest: &str) -> String {
    let mut out = String::new();
    for (k, line) in text.split('\n').enumerate() {
        if k > 0 {
            out.push('\n');
        }
        if k == 0 {
            out.push_str(first);
        } else if !line.is_empty() {
            out.push_str(rest);
        } else {
            out.push_str(rest.trim_end());
        }
        out.push_str(line);
    }
    out
}

fn longest_run(s: &str, c: char) -> usize {
    let (mut best, mut run) = (0, 0);
    for ch in s.chars() {
        run = if ch == c { run + 1 } else { 0 };
        best = best.max(run);
    }
    best
}

/// A link or picture destination inside `<…>`.
fn escape_destination(s: &str, mode: Mode) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().filter(|c| !c.is_control()) {
        if matches!(c, '<' | '>' | '\\') || (c == '|' && mode == Mode::Cell) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Where inline content goes, which decides what a line break becomes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Paragraph,
    /// A heading: one line.
    Line,
    /// A table cell: one line, with `|` escaped even in code.
    Cell,
}

/// Inline content being written as Markdown: text escaped, white space
/// collapsed as a browser collapses it, and line breaks kept for where
/// they lead somewhere.
struct Inline {
    s: String,
    mode: Mode,
    opening: String,
    /// White space waits until something follows it; a line break in it
    /// between two wide characters vanishes, as in a browser.
    space: Option<bool>,
    breaks: usize,
    last: Option<char>,
}

impl Inline {
    fn new(mode: Mode) -> Inline {
        Inline { s: String::new(), mode, opening: String::new(), space: None, breaks: 0, last: None }
    }

    fn boundary(&mut self) {
        if self.mode == Mode::Paragraph {
            self.breaks = self.breaks.max(1);
        } else {
            self.space = Some(false);
        }
    }

    /// What goes before the next character: line breaks, or a space.
    fn lead(&mut self, next: Option<char>) {
        self.separator(next);
        self.s.push_str(&self.opening);
        self.opening.clear();
    }

    fn separator(&mut self, next: Option<char>) {
        let space = self.space.take();
        if self.s.is_empty() {
            self.breaks = 0;
            return;
        }
        if self.breaks > 0 {
            for _ in 0..std::mem::take(&mut self.breaks) {
                self.s.push_str("\\\n");
            }
            self.last = None;
            return;
        }
        match space {
            Some(newline) if !(newline && self.last.is_some_and(is_wide) && next.is_some_and(is_wide)) => {
                self.s.push(' ');
                self.last = Some(' ');
            }
            _ => {}
        }
    }

    fn text(&mut self, t: &str) {
        for c in t.chars() {
            if matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c') {
                let newline = matches!(c, '\n' | '\r');
                self.space = Some(self.space.unwrap_or(false) || newline);
                continue;
            }
            self.lead(Some(c));
            if c.is_ascii_punctuation() {
                self.s.push('\\');
            }
            self.s.push(c);
            self.last = Some(c);
        }
    }

    fn hard_break(&mut self) {
        match self.mode {
            Mode::Paragraph if !self.s.is_empty() => {
                self.space = None;
                self.breaks += 1;
            }
            _ => self.space = Some(false),
        }
    }

    /// `open`, what `inner` writes, then `close`; nothing when it writes
    /// nothing.
    fn wrap(&mut self, open: &str, close: &str, inner: impl FnOnce(&mut Inline)) {
        let start = self.s.len();
        let pending = self.opening.len();
        self.opening.push_str(open);
        inner(self);
        if self.s.len() == start {
            self.opening.truncate(pending);
        } else {
            self.s.push_str(close);
        }
    }

    fn picture(&mut self, alt: &str, src: &str) {
        self.lead(None);
        self.s.push_str("![");
        let mut text = Inline::new(Mode::Line);
        text.text(alt);
        self.s.push_str(&text.s);
        self.s.push_str("](<");
        self.s.push_str(&escape_destination(src, self.mode));
        self.s.push_str(">)");
        self.last = None;
    }

    fn code(&mut self, code: &str) {
        let mut code: String = code.split_whitespace().collect::<Vec<_>>().join(" ");
        if code.is_empty() {
            return;
        }
        if self.mode == Mode::Cell {
            code = code.replace('|', "\\|");
        }
        self.lead(code.chars().next());
        let fence = "`".repeat(longest_run(&code, '`') + 1);
        let pad = if code.starts_with('`') || code.ends_with('`') { " " } else { "" };
        self.s.push_str(&format!("{fence}{pad}{code}{pad}{fence}"));
        self.last = code.chars().last();
    }

    /// The content, unless there is none. Line breaks and white space at
    /// its end were never written.
    fn finish(self) -> Option<String> {
        let s = self.s.trim_end_matches(' ');
        (!s.is_empty()).then(|| s.to_string())
    }

    fn flush_into(&mut self, out: &mut Vec<String>) {
        let done = std::mem::replace(self, Inline::new(self.mode));
        out.extend(done.finish());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn md(html: &str) -> String {
        markdown(html).markdown
    }

    #[test]
    fn deep_pages_keep_their_text_without_exhausting_the_stack() {
        for tag in ["div", "span", "blockquote"] {
            let page = format!("{}本文{}", format!("<{tag}>").repeat(2000), format!("</{tag}>").repeat(2000));
            assert!(md(&page).contains("本文"));
        }
    }

    #[test]
    fn paths_and_blocks_keep_table_cells_in_their_columns() {
        let page = r#"<table><thead><tr><th rowspan=0>A</th><th>B</th></tr></thead>
            <tbody><tr><td rowspan=2>京都</td><td><ul><li>門</li><li>橋</li></ul></td></tr>
            <tr><td><a href="https://site.jp/a|b">道</a></td></tr></tbody></table>"#;
        assert_eq!(md(page), "| A | B |\n| --- | --- |\n| 京都 | 門 橋 |\n|  | [道](<https://site.jp/a\\|b>) |");
        assert_eq!(md("<a href='https://site.jp'><h3>東京</h3><p>大阪</p></a>"), "[東京\\\n大阪](<https://site.jp/>)");
    }

    #[test]
    fn visible_text_controls_spacing_at_inline_boundaries() {
        assert_eq!(md("<p>文<br><b><br></b></p>"), "文");
        assert_eq!(md("<p>羅生門の\n<b>下人</b>が\n<code>門</code></p>"), "羅生門の<strong>下人</strong>が`門`");
        assert_eq!(md("<p>10<sup>5</sup>人 H<sub>2</sub>O</p>"), "10<sup>5</sup>人 H<sub>2</sub>O");
        assert_eq!(md("<p lang='ja'><q>甲<q>乙</q></q></p>"), "「甲『乙』」");
        assert_eq!(md("<q>yes</q>"), "“yes”");
        let clean = super::super::sanitize_saved_page("<center>一</center>二<summary>三</summary>四");
        assert_eq!(md(&clean), "一\n\n二\n\n三\n\n四");
    }

    #[test]
    fn neighbouring_restarted_and_nested_lists_keep_their_numbers() {
        assert_eq!(md("<ol><li>甲</li></ol><ol><li>乙</li></ol>"), "1. 甲\n\n1) 乙");
        assert_eq!(md("<ol reversed><li>三<li value=8>八<li>七</ol>"), "3. 三\n\n8) 八\n\n7. 七");
        assert_eq!(md("<ol><li>一</li><ul><li>注</li></ul><li>二</li></ol>"), "1. 一\n   - 注\n2. 二");
        assert_eq!(md("<ul><li>目次<ol start=3><li>三</li></ol></li></ul>"), "- 目次\n\n  3. 三");
    }

    #[test]
    fn blocks_become_markdown_blocks() {
        let page = "<h2>第一章</h2><p>ある日の暮方の事である。</p><hr><blockquote><p>引用</p><p>二段落目</p></blockquote>\
                    <pre><code>fn main() {\n    ```\n}</code></pre>";
        assert_eq!(
            md(page),
            "## 第一章\n\nある日の暮方の事である。\n\n***\n\n> 引用\n>\n> 二段落目\n\n````\nfn main() {\n    ```\n}\n````"
        );
    }

    #[test]
    fn text_is_escaped_so_that_nothing_in_it_is_markdown() {
        let page = "<p>1. # *not* a [list](x) &lt;img src=http://e.example/a.png&gt; | `tick` \\ &amp;amp; ___</p>";
        assert_eq!(
            md(page),
            "1\\. \\# \\*not\\* a \\[list\\]\\(x\\) \\<img src\\=http\\:\\/\\/e\\.example\\/a\\.png\\> \\| \\`tick\\` \\\\ \\&amp\\; \\_\\_\\_"
        );
    }

    #[test]
    fn white_space_collapses_as_in_a_browser() {
        assert_eq!(md("<p>  one\n   two\t three  </p>"), "one two three");
        assert_eq!(
            md("<p>羅生門の\n下で雨やみを</p>"),
            "羅生門の下で雨やみを",
            "a line break between Japanese vanishes"
        );
        assert_eq!(md("<p>羅生門 の</p>"), "羅生門 の", "a space stays");
        assert_eq!(md("<p>Rashomon\n下</p>"), "Rashomon 下");
    }

    #[test]
    fn line_breaks_are_kept_only_between_text() {
        assert_eq!(md("<p><br>一行目<br>二行目<br><br>四行目<br></p>"), "一行目\\\n二行目\\\n\\\n四行目");
        assert_eq!(md("<h1>上<br>下</h1>"), "# 上 下");
        assert_eq!(md("<p>上<br><mark></mark></p><p>下</p>"), "上\n\n下");
    }

    #[test]
    fn emphasis_is_written_as_tags_that_need_no_flanking_space() {
        assert_eq!(
            md("<p><b>「羅生門」</b>は<em>短編</em>。<s>x</s><u>y</u><mark>z</mark></p>"),
            "<strong>「羅生門」</strong>は<em>短編</em>。<del>x</del><u>y</u><strong>z</strong>"
        );
        assert_eq!(md("<p>a <strong>b </strong>c</p>"), "a <strong>b</strong> c");
        assert_eq!(md("<p>a<em> </em>b</p>"), "a b", "empty emphasis leaves its space");
    }

    #[test]
    fn links_keep_web_addresses_only() {
        assert_eq!(
            md(
                "<p><a href=\"https://example.com/a?b=1&amp;c=(2)\">site</a> <a href=\"javascript:alert(1)\">js</a> <a href=\"https://x.example/\"></a></p>"
            ),
            "[site](<https://example.com/a?b=1&c=(2)>) js"
        );
    }

    #[test]
    fn pictures_keep_their_source_and_the_items_own_are_listed() {
        let page = "<p><img src=\"assets/001.png\" alt=\"地図 [1]\">文<img src=\"https://evil.example/x.png\"><img src=\"assets/001.png\"></p>";
        let got = markdown(page);
        assert_eq!(
            got.markdown,
            "![地図 \\[1\\]](<assets/001.png>)文![](<https://evil.example/x.png>)![](<assets/001.png>)"
        );
        assert_eq!(got.pictures, ["assets/001.png"], "only the item's own, once");
    }

    #[test]
    fn ruby_reads_with_its_reading_in_parentheses() {
        let page =
            "<p><ruby><rb>下人</rb><rp>（</rp><rt>げにん</rt><rp>）</rp></ruby>が<ruby>雨<rt>あめ</rt></ruby></p>";
        assert_eq!(md(page), "下人（げにん）が雨（あめ）");
    }

    #[test]
    fn lists_nest_and_keep_their_numbers() {
        let page = "<ul><li>一</li><li>二<ul><li>二の一</li></ul></li></ul><ol start=\"3\"><li><p>三</p><p>続き</p></li><li>四</li></ol>";
        assert_eq!(md(page), "- 一\n- 二\n  - 二の一\n\n3. 三\n\n   続き\n\n4. 四");
    }

    #[test]
    fn tables_become_one_line_cells() {
        let page = "<table><caption>表</caption><thead><tr><th>名前</th><th>値</th></tr></thead>\
                    <tbody><tr><td colspan=\"2\">a|b<br>c</td></tr><tr><td><code>x|y</code></td></tr></tbody></table>";
        assert_eq!(md(page), "表\n\n| 名前 | 値 |\n| --- | --- |\n| a\\|b c |  |\n| `x\\|y` |  |");
    }

    #[test]
    fn a_saved_document_reads_from_its_body() {
        let page = "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>題</title></head><body><p>本文</p></body></html>\n";
        assert_eq!(md(page), "本文");
        assert_eq!(md(""), "");
    }
}
