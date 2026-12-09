//! A saved page as the web snapshot viewer shows it (RS-7): its blocks,
//! links, pictures and emphasis as Markdown, with every character of its
//! text escaped, so that nothing in the page is read as Markdown. The
//! viewer finds and highlights text only in Markdown, and shows each of its
//! blocks on its own, which keeps a long page quick to scroll.

use super::{local_asset, tree};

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
    "address", "article", "blockquote", "caption", "dd", "div", "dl", "dt", "figcaption", "figure", "h1", "h2", "h3",
    "h4", "h5", "h6", "header", "hr", "li", "main", "ol", "p", "pre", "section", "table", "tbody", "td", "tfoot",
    "th", "thead", "tr", "ul",
];

/// `page`, a saved page that passed the allow-list (SP-8), as Markdown.
/// A picture keeps its source as written; the viewer decides what loads.
pub fn markdown(page: &str) -> PageMarkdown {
    let nodes = tree::parse(page);
    let mut walk = Walk { nodes: &nodes, pictures: Vec::new() };
    let body = walk.find("body").unwrap_or(0);
    let markdown = walk.blocks(body).join("\n\n");
    PageMarkdown { markdown, pictures: walk.pictures }
}

struct Walk<'a> {
    nodes: &'a [tree::Node],
    pictures: Vec<String>,
}

impl<'a> Walk<'a> {
    fn tag(&self, i: usize) -> Option<&'a str> {
        let nodes: &'a [tree::Node] = self.nodes;
        match &nodes[i].kind {
            tree::Kind::Element { name, .. } => Some(&name.local),
            _ => None,
        }
    }

    fn attr(&self, i: usize, name: &str) -> Option<&'a str> {
        let nodes: &'a [tree::Node] = self.nodes;
        match &nodes[i].kind {
            tree::Kind::Element { attrs, .. } => attrs.iter().find(|a| &*a.name.local == name).map(|a| &*a.value),
            _ => None,
        }
    }

    fn children(&self, i: usize) -> &'a [usize] {
        let nodes: &'a [tree::Node] = self.nodes;
        &nodes[i].children
    }

    fn find(&self, tag: &str) -> Option<usize> {
        let mut stack = vec![0];
        while let Some(i) = stack.pop() {
            if self.tag(i) == Some(tag) {
                return Some(i);
            }
            stack.extend(self.children(i).iter().rev());
        }
        None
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
                let mut code = String::new();
                self.raw_text(i, &mut code);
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
            "ul" | "ol" => out.extend(self.list(i, tag == "ol")),
            "table" => out.extend(self.table(i)),
            "dt" => {
                let mut term = Inline::new(Mode::Paragraph);
                term.wrap("<strong>", "</strong>", |t| self.inline_children(i, t));
                term.flush_into(out);
            }
            _ => out.extend(self.blocks(i)),
        }
    }

    fn list(&mut self, i: usize, ordered: bool) -> Option<String> {
        let mut n = self.attr(i, "start").and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(1);
        let mut items = Vec::new();
        for &c in self.children(i) {
            let blocks = match self.tag(c) {
                Some("li") => self.blocks(c),
                Some(tag @ ("ul" | "ol")) => self.list(c, tag == "ol").into_iter().collect(),
                _ => continue,
            };
            if blocks.is_empty() {
                continue;
            }
            let marker = if ordered { format!("{n}. ") } else { "- ".to_string() };
            n += 1;
            let mut item = String::new();
            for (k, b) in blocks.iter().enumerate() {
                if k > 0 {
                    // A list may follow the line before it; anything else
                    // needs a blank line to stay in the item.
                    item.push_str(if is_list(b) { "\n" } else { "\n\n" });
                }
                item.push_str(b);
            }
            items.push(prefixed(&item, &marker, &" ".repeat(marker.len())));
        }
        let tight = items.iter().all(|it| !it.contains("\n\n"));
        (!items.is_empty()).then(|| items.join(if tight { "\n" } else { "\n\n" }))
    }

    /// A table as a GFM table, its first row the head, each cell on one
    /// line. A caption goes before it.
    fn table(&mut self, i: usize) -> Vec<String> {
        let mut out = Vec::new();
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut row_nodes = Vec::new();
        for &c in self.children(i) {
            match self.tag(c) {
                Some("caption") => out.extend(self.blocks(c)),
                Some("tr") => row_nodes.push(c),
                Some("thead" | "tbody" | "tfoot") => {
                    row_nodes.extend(self.children(c).iter().copied().filter(|&r| self.tag(r) == Some("tr")));
                }
                _ => {}
            }
        }
        for r in row_nodes {
            let mut row = Vec::new();
            for &cell in self.children(r) {
                if !matches!(self.tag(cell), Some("td" | "th")) {
                    continue;
                }
                let mut text = Inline::new(Mode::Cell);
                self.inline_children(cell, &mut text);
                row.push(text.finish().unwrap_or_default());
                let span = self.attr(cell, "colspan").and_then(|s| s.trim().parse::<usize>().ok()).unwrap_or(1);
                row.extend(std::iter::repeat_n(String::new(), span.clamp(1, 100) - 1));
            }
            rows.push(row);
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

    fn inline_children(&mut self, i: usize, to: &mut Inline) {
        for &c in self.children(i) {
            self.inline(c, to);
        }
    }

    fn inline(&mut self, i: usize, to: &mut Inline) {
        let nodes: &'a [tree::Node] = self.nodes;
        let tag: &'a str = match &nodes[i].kind {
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
                    let close = format!("](<{}>)", escape_destination(url.as_str()));
                    to.wrap("[", &close, |to| self.inline_children(i, to));
                }
                None => self.inline_children(i, to),
            },
            "strong" | "b" => to.wrap("<strong>", "</strong>", |to| self.inline_children(i, to)),
            "em" | "i" => to.wrap("<em>", "</em>", |to| self.inline_children(i, to)),
            "del" | "s" => to.wrap("<del>", "</del>", |to| self.inline_children(i, to)),
            "u" => to.wrap("<u>", "</u>", |to| self.inline_children(i, to)),
            "mark" => to.wrap("<mark>", "</mark>", |to| self.inline_children(i, to)),
            "code" | "kbd" | "samp" => {
                let mut code = String::new();
                self.raw_text(i, &mut code);
                to.code(&code);
            }
            "ruby" => self.ruby(i, to),
            "rp" => {}
            "pre" => {
                let mut code = String::new();
                self.raw_text(i, &mut code);
                to.code(&code);
            }
            _ => self.inline_children(i, to),
        }
    }

    /// Ruby as its base with the reading after it in parentheses, as a
    /// browser without ruby shows it.
    fn ruby(&mut self, i: usize, to: &mut Inline) {
        for &c in self.children(i) {
            match self.tag(c) {
                Some("rt") => {
                    let mut reading = Inline::new(Mode::Line);
                    self.inline_children(c, &mut reading);
                    if reading.has_text() {
                        to.text("（");
                        self.inline_children(c, to);
                        to.text("）");
                    }
                }
                Some("rp") => {}
                _ => self.inline(c, to),
            }
        }
    }

    /// The text under `i` as written, with `br` as a line break.
    fn raw_text(&self, i: usize, out: &mut String) {
        for &c in self.children(i) {
            match &self.nodes[c].kind {
                tree::Kind::Text(t) => out.push_str(t),
                tree::Kind::Element { name, .. } if &*name.local == "br" => out.push('\n'),
                _ => self.raw_text(c, out),
            }
        }
    }
}

fn is_list(block: &str) -> bool {
    block.starts_with("- ")
        || block.split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// `text` with `first` before its first line and `rest` before each later
/// one that is not empty.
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
fn escape_destination(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().filter(|c| !c.is_control()) {
        if matches!(c, '<' | '>' | '\\') {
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
    /// White space waits until something follows it; a line break in it
    /// between two wide characters vanishes, as in a browser.
    space: Option<bool>,
    breaks: usize,
    last: Option<char>,
}

impl Inline {
    fn new(mode: Mode) -> Inline {
        Inline { s: String::new(), mode, space: None, breaks: 0, last: None }
    }

    fn has_text(&self) -> bool {
        !self.s.is_empty()
    }

    /// What goes before the next character: line breaks, or a space.
    fn lead(&mut self, next: Option<char>) {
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
        self.lead(None);
        let start = self.s.len();
        self.s.push_str(open);
        let (last, space) = (self.last, self.space);
        inner(self);
        if self.s.len() == start + open.len() {
            self.s.truncate(start);
            (self.last, self.space) = (last, space.or(self.space));
            return;
        }
        self.s.push_str(close);
    }

    fn picture(&mut self, alt: &str, src: &str) {
        self.lead(None);
        self.s.push_str("![");
        let mut text = Inline::new(Mode::Line);
        text.text(alt);
        self.s.push_str(&text.s);
        self.s.push_str("](<");
        self.s.push_str(&escape_destination(src));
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
        self.lead(None);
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

/// Whether a line break next to `c` is dropped rather than shown as a
/// space: CJK characters and kana, which are written without spaces.
fn is_wide(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x11FF | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xA000..=0xA4CF
        | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6
        | 0x20000..=0x3FFFD)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn md(html: &str) -> String {
        markdown(html).markdown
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
    }

    #[test]
    fn emphasis_is_written_as_tags_that_need_no_flanking_space() {
        assert_eq!(
            md("<p><b>「羅生門」</b>は<em>短編</em>。<s>x</s><u>y</u><mark>z</mark></p>"),
            "<strong>「羅生門」</strong>は<em>短編</em>。<del>x</del><u>y</u><mark>z</mark>"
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
