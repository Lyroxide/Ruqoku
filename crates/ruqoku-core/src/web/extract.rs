//! Reader mode (RS-6): a page's title and main content, found with the core
//! of Mozilla's Readability. Chrome, scripts, forms and hidden parts are
//! dropped; blocks of text are scored by length and commas, Japanese `、`
//! and `，` among them, and the best-scoring container is kept with the
//! siblings that look like part of it. Lengths are counted in characters,
//! so Japanese text weighs what it reads like.

use std::collections::HashSet;

use super::{WebUrl, tree};

/// Less text than this, in characters, is not an article, and the page is
/// kept as a bookmark (RS-9).
pub const MIN_CHARS: usize = 200;
/// A block with less text than this does not count as a paragraph.
const PARAGRAPH_CHARS: usize = 25;

/// Elements dropped with everything in them before anything is scored.
#[rustfmt::skip]
const DROPPED: &[&str] = &[
    "script", "style", "noscript", "template", "iframe", "frame", "frameset", "object", "embed", "applet", "nav",
    "footer", "aside", "button", "input", "select", "textarea", "option", "datalist", "svg", "math", "canvas",
    "video", "audio", "source", "track", "map", "area", "link", "dialog",
];
/// Children that keep a `div` from counting as one paragraph.
#[rustfmt::skip]
const BLOCKS: &[&str] = &[
    "address", "article", "blockquote", "dd", "div", "dl", "dt", "fieldset", "figure", "form", "h1", "h2", "h3",
    "h4", "h5", "h6", "header", "hr", "img", "li", "main", "ol", "p", "pre", "section", "table", "ul",
];
const SCORED: &[&str] = &["p", "pre", "td", "h2", "h3", "h4", "h5", "h6"];
const CONTAINERS: &[&str] = &["div", "section", "article", "main", "td", "body"];
const CONDITIONAL: &[&str] = &["div", "section", "header", "form", "fieldset", "table", "ul", "ol", "dl"];
const HEADINGS: &[&str] = &["h1", "h2", "h3", "h4", "h5", "h6"];
#[rustfmt::skip]
const REMOVED_WHEN_EMPTY: &[&str] = &[
    "p", "div", "section", "article", "main", "header", "span", "a", "li", "ul", "ol", "dl", "dd", "dt", "figure",
    "figcaption", "blockquote", "h1", "h2", "h3", "h4", "h5", "h6", "strong", "em", "b", "i", "u", "s", "small",
    "font", "center", "label", "form", "fieldset",
];
const VOID: &[&str] = &["br", "col", "hr", "img", "wbr"];

/// Class and ID words of parts that are not the article (Readability's
/// list, with Japanese sites' share buttons, breadcrumbs and rankings).
#[rustfmt::skip]
const UNLIKELY: &[&str] = &[
    "-ad-", "ai2html", "banner", "breadcrumb", "combx", "comment", "community", "cover-wrap", "disqus", "extra",
    "footer", "gdpr", "header", "legends", "menu", "related", "remark", "replies", "rss", "shoutbox", "sidebar",
    "skyscraper", "social", "sponsor", "supplemental", "ad-break", "agegate", "pagination", "pager", "popup",
    "yom-remote", "share", "sns", "pankuzu", "ranking", "recommend", "editsection",
];
const MAYBE: &[&str] = &["and", "article", "body", "column", "content", "main", "mathjax", "shadow"];
const UNLIKELY_ROLES: &[&str] = &["menu", "menubar", "complementary", "navigation", "alert", "alertdialog", "dialog"];
#[rustfmt::skip]
const POSITIVE: &[&str] = &[
    "article", "body", "content", "entry", "hentry", "h-entry", "main", "page", "pagination", "post", "text", "blog",
    "story", "honbun", "kiji",
];
#[rustfmt::skip]
const NEGATIVE: &[&str] = &[
    "-ad-", "hidden", "banner", "combx", "comment", "com-", "contact", "footer", "gdpr", "masthead", "media", "meta",
    "outbrain", "promo", "related", "scroll", "share", "shoutbox", "sidebar", "skyscraper", "sponsor", "shopping",
    "tags", "widget", "sns", "ranking", "recommend",
];
/// Words in a picture's file name that mark it as a stand-in until a
/// script loads the real one.
const PLACEHOLDER: &[&str] =
    &["blank", "spacer", "placeholder", "lazy", "loading", "dummy", "transparent", "1x1", "pixel"];
/// The widest `srcset` candidate taken, in pixels, and the densest.
const SRCSET_WIDTH: f64 = 2048.0;
const SRCSET_DENSITY: f64 = 2.0;

/// What reader mode found in a page.
pub struct Extracted {
    /// The page's title: its `og:title`, else its `<title>` without a
    /// trailing site name, else its first `h1`.
    pub title: Option<String>,
    /// Its main content; none when too little text remains, as on a page
    /// a script builds (RS-9).
    pub article: Option<Article>,
}

/// A page's main content, with every link and picture address absolute.
pub struct Article {
    dom: Dom,
    roots: Vec<usize>,
}

impl Article {
    /// The pictures' addresses, each once, in reading order.
    pub fn images(&self) -> Vec<WebUrl> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for &r in &self.roots {
            for i in self.dom.preorder(r) {
                if self.dom.tag(i) == Some("img")
                    && let Some(url) = self.dom.attr(i, "src").and_then(WebUrl::parse)
                    && seen.insert(url.clone())
                {
                    out.push(url);
                }
            }
        }
        out
    }

    /// The content as HTML, with each picture's source replaced by what
    /// `src` gives for its address; a picture it gives nothing for is left
    /// out.
    pub fn to_html(&self, src: &dyn Fn(&WebUrl) -> Option<String>) -> String {
        let mut out = String::new();
        for &r in &self.roots {
            self.dom.write(r, src, &mut out);
        }
        out
    }
}

/// Finds the title and main content of `html`, a page fetched from `url`.
/// Links and pictures are made absolute against the page's `<base href>`
/// or `url`; a picture takes its best `srcset` candidate, or the address a
/// lazy loader keeps in `data-src` while `src` holds a stand-in.
pub fn extract(html: &str, url: &WebUrl) -> Extracted {
    let (mut dom, head) = Dom::parse(html);
    let base = head.base.as_deref().and_then(|b| url.url().join(b).ok()).and_then(WebUrl::from_url);
    dom.resolve(base.as_ref().unwrap_or(url));
    let h1 = dom.preorder(0).into_iter().find(|&i| dom.tag(i) == Some("h1")).map(|i| collapse(&dom.text(i)));
    // An og:title loses what follows its last separator only when the
    // page's own heading shows that it is the site's name.
    let title = head
        .og_title
        .map(|t| Some(without_site_name(&t)).filter(|short| h1.as_ref() == Some(short)).unwrap_or(t))
        .or_else(|| head.title.as_deref().map(without_site_name).filter(|t| !t.is_empty()))
        .or(h1)
        .filter(|t| !t.is_empty());
    let passes = [
        Flags { strip_unlikely: true, weigh_classes: true, clean: true },
        Flags { strip_unlikely: false, weigh_classes: true, clean: true },
        Flags { strip_unlikely: false, weigh_classes: false, clean: true },
        Flags { strip_unlikely: false, weigh_classes: false, clean: false },
    ];
    let article = passes.into_iter().find_map(|flags| dom.pass(flags, title.as_deref()));
    Extracted { title, article }
}

/// Readability's flags: each later pass turns one more off, so that a page
/// the strict pass strips too far still yields its text.
#[derive(Clone, Copy)]
struct Flags {
    strip_unlikely: bool,
    weigh_classes: bool,
    clean: bool,
}

#[derive(Clone, Debug)]
enum Data {
    Element { tag: String, attrs: Vec<(String, String)> },
    Text(String),
}

#[derive(Clone, Debug)]
struct Node {
    data: Data,
    parent: Option<usize>,
    children: Vec<usize>,
    gone: bool,
}

/// The page's tree, as indices, so that passes can score and drop nodes
/// freely. Node 0 is the document.
#[derive(Clone, Debug)]
struct Dom {
    nodes: Vec<Node>,
}

/// What the page's head says about it.
#[derive(Default)]
struct Head {
    og_title: Option<String>,
    title: Option<String>,
    base: Option<String>,
}

/// Totals over a node and everything under it that is still there.
#[derive(Clone, Copy, Default)]
struct Stats {
    chars: usize,
    commas: usize,
    link_chars: usize,
    heading_chars: usize,
    p: usize,
    img: usize,
    li: usize,
    breaks: usize,
}

impl Stats {
    fn add(&mut self, o: &Stats) {
        self.chars += o.chars;
        self.commas += o.commas;
        self.link_chars += o.link_chars;
        self.heading_chars += o.heading_chars;
        self.p += o.p;
        self.img += o.img;
        self.li += o.li;
        self.breaks += o.breaks;
    }

    fn link_density(&self) -> f64 {
        if self.chars == 0 { 0.0 } else { self.link_chars as f64 / self.chars as f64 }
    }

    /// Readability's paragraph score.
    fn paragraph_score(&self) -> f64 {
        1.0 + self.commas as f64 + (self.chars / 100).min(3) as f64
    }
}

impl Dom {
    fn parse(html: &str) -> (Dom, Head) {
        let raw = tree::parse(html);
        let mut dom = Dom {
            nodes: vec![Node {
                data: Data::Element { tag: "#document".into(), attrs: Vec::new() },
                parent: None,
                children: Vec::new(),
                gone: false,
            }],
        };
        let mut head = Head::default();
        // A parent of `None` marks the head's children: read, never kept.
        let mut stack: Vec<(usize, Option<usize>)> = raw[0].children.iter().rev().map(|&c| (c, Some(0))).collect();
        while let Some((r, parent)) = stack.pop() {
            let (tag, attrs) = match &raw[r].kind {
                tree::Kind::Text(t) => {
                    if let Some(p) = parent {
                        dom.push(p, Data::Text(t.clone()));
                    }
                    continue;
                }
                tree::Kind::Element { name, attrs, .. } => (
                    name.local.to_string(),
                    attrs.iter().map(|a| (a.name.local.to_string(), a.value.to_string())).collect::<Vec<_>>(),
                ),
                tree::Kind::Other => continue,
            };
            let get = |k: &str| attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
            let children = raw[r].children.iter().rev();
            match tag.as_str() {
                "title" => {
                    head.title = head.title.take().or_else(|| Some(collapse(&raw_text(&raw, r))));
                    continue;
                }
                "meta" => {
                    if get("property").or_else(|| get("name")).is_some_and(|p| p.eq_ignore_ascii_case("og:title"))
                        && head.og_title.is_none()
                    {
                        head.og_title = get("content").map(collapse).filter(|t| !t.is_empty());
                    }
                    continue;
                }
                "base" => {
                    head.base = head.base.take().or_else(|| get("href").map(str::to_string));
                    continue;
                }
                "head" => {
                    stack.extend(children.map(|&c| (c, None)));
                    continue;
                }
                t if DROPPED.contains(&t) || hidden(&attrs) => continue,
                _ => {}
            }
            let Some(p) = parent else { continue };
            let i = dom.push(p, Data::Element { tag, attrs });
            stack.extend(children.map(|&c| (c, Some(i))));
        }
        (dom, head)
    }

    fn push(&mut self, parent: usize, data: Data) -> usize {
        let i = self.nodes.len();
        self.nodes.push(Node { data, parent: Some(parent), children: Vec::new(), gone: false });
        self.nodes[parent].children.push(i);
        i
    }

    /// Makes links and pictures absolute against `base`; a picture with no
    /// web address goes, and a link with none keeps only its text.
    fn resolve(&mut self, base: &WebUrl) {
        let absolute =
            |s: &str| base.url().join(s.trim()).ok().and_then(WebUrl::from_url).map(|u| u.as_str().to_string());
        for i in 0..self.nodes.len() {
            let Data::Element { tag, attrs } = &mut self.nodes[i].data else { continue };
            match tag.as_str() {
                "a" => {
                    let href = attrs.iter().find(|(n, _)| n == "href").and_then(|(_, v)| absolute(v));
                    attrs.retain(|(n, _)| n != "href");
                    if let Some(h) = href {
                        attrs.push(("href".into(), h));
                    }
                }
                "img" => match image_source(attrs).and_then(|s| absolute(&s)) {
                    Some(src) => {
                        attrs.retain(|(n, _)| matches!(n.as_str(), "alt" | "width" | "height"));
                        attrs.insert(0, ("src".into(), src));
                    }
                    None => self.nodes[i].gone = true,
                },
                _ => {}
            }
        }
    }

    fn tag(&self, i: usize) -> Option<&str> {
        match &self.nodes[i].data {
            Data::Element { tag, .. } => Some(tag),
            Data::Text(_) => None,
        }
    }

    fn attr(&self, i: usize, name: &str) -> Option<&str> {
        match &self.nodes[i].data {
            Data::Element { attrs, .. } => attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str()),
            Data::Text(_) => None,
        }
    }

    fn kids(&self, i: usize) -> impl DoubleEndedIterator<Item = usize> + '_ {
        self.nodes[i].children.iter().copied().filter(|&c| !self.nodes[c].gone)
    }

    /// `root` and everything under it that is still there, in document order.
    fn preorder(&self, root: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack = vec![root];
        while let Some(i) = stack.pop() {
            if self.nodes[i].gone {
                continue;
            }
            out.push(i);
            stack.extend(self.kids(i).rev());
        }
        out
    }

    fn text(&self, i: usize) -> String {
        let mut s = String::new();
        for n in self.preorder(i) {
            if let Data::Text(t) = &self.nodes[n].data {
                s.push_str(t);
            }
        }
        s
    }

    fn has_ancestor(&self, i: usize, tag: &str) -> bool {
        let mut cur = self.nodes[i].parent;
        while let Some(p) = cur {
            if self.tag(p) == Some(tag) {
                return true;
            }
            cur = self.nodes[p].parent;
        }
        false
    }

    /// The totals of node `i`, from those already worked out for its children.
    fn tally(&self, i: usize, st: &[Stats]) -> Stats {
        let mut s = Stats::default();
        let tag = match &self.nodes[i].data {
            Data::Text(t) => {
                s.chars = t.chars().filter(|c| !c.is_whitespace()).count();
                s.commas = t.chars().filter(|c| matches!(c, ',' | '、' | '，')).count();
                return s;
            }
            Data::Element { tag, .. } => tag.as_str(),
        };
        for c in self.kids(i) {
            s.add(&st[c]);
        }
        match tag {
            "a" => s.link_chars = s.chars,
            "p" => s.p += 1,
            "img" => s.img += 1,
            "li" => s.li += 1,
            "br" | "hr" => s.breaks += 1,
            t if HEADINGS.contains(&t) => s.heading_chars = s.chars,
            _ => {}
        }
        s
    }

    fn stats(&self) -> Vec<Stats> {
        let mut st = vec![Stats::default(); self.nodes.len()];
        for i in self.preorder(0).into_iter().rev() {
            st[i] = self.tally(i, &st);
        }
        st
    }

    fn class_weight(&self, i: usize, flags: Flags) -> f64 {
        if !flags.weigh_classes {
            return 0.0;
        }
        let mut w = 0.0;
        for name in ["class", "id"] {
            let v = self.attr(i, name).unwrap_or_default().to_lowercase();
            if v.is_empty() {
                continue;
            }
            if NEGATIVE.iter().any(|n| v.contains(n)) {
                w -= 25.0;
            }
            if POSITIVE.iter().any(|p| v.contains(p)) {
                w += 25.0;
            }
        }
        w
    }

    fn unlikely(&self, i: usize) -> bool {
        let words = format!("{} {}", self.attr(i, "class").unwrap_or_default(), self.attr(i, "id").unwrap_or_default())
            .to_lowercase();
        let role = self.attr(i, "role").unwrap_or_default();
        (UNLIKELY.iter().any(|u| words.contains(u)) && !MAYBE.iter().any(|m| words.contains(m)))
            || UNLIKELY_ROLES.contains(&role)
    }

    fn has_block_child(&self, i: usize) -> bool {
        self.kids(i).any(|c| self.tag(c).is_some_and(|t| BLOCKS.contains(&t)))
    }

    /// One reader-mode attempt: the content's roots, when they hold enough text.
    fn pass(&self, flags: Flags, title: Option<&str>) -> Option<Article> {
        let mut d = self.clone();
        let body = d.preorder(0).into_iter().find(|&i| d.tag(i) == Some("body"))?;
        if flags.strip_unlikely {
            d.strip_unlikely(body);
        }
        let st = d.stats();
        let roots = match d.preferred(body, &st) {
            Some(c) => vec![c],
            None => d.top_and_siblings(body, &st, flags),
        };
        for &r in &roots {
            if flags.clean {
                d.clean_conditionally(r, flags);
            }
            for h in d.preorder(r) {
                if h != r && d.tag(h).is_some_and(|t| HEADINGS.contains(&t)) && d.class_weight(h, flags) < 0.0 {
                    d.nodes[h].gone = true;
                }
            }
        }
        d.drop_title_heading(&roots, title);
        for &r in &roots {
            d.remove_empty(r);
        }
        let st = d.stats();
        let chars: usize = roots.iter().map(|&r| st[r].chars).sum();
        (chars >= MIN_CHARS).then_some(Article { dom: d, roots })
    }

    fn strip_unlikely(&mut self, body: usize) {
        // Each entry carries whether it is inside a table or code, which
        // keep everything.
        let mut stack = vec![(body, false)];
        while let Some((i, kept)) = stack.pop() {
            for c in self.kids(i).collect::<Vec<_>>() {
                let Some(tag) = self.tag(c) else { continue };
                if !kept && !matches!(tag, "a" | "body") && self.unlikely(c) {
                    self.nodes[c].gone = true;
                    continue;
                }
                stack.push((c, kept || matches!(tag, "table" | "code" | "pre")));
            }
        }
    }

    /// The largest `[itemprop=articleBody]`, else `<article>`, else
    /// `<main>`, when it holds enough text: the page's own word for where
    /// its content is.
    fn preferred(&self, body: usize, st: &[Stats]) -> Option<usize> {
        let all = self.preorder(body);
        let best = |want: &dyn Fn(usize) -> bool| {
            all.iter().copied().filter(|&i| want(i)).max_by_key(|&i| st[i].chars).filter(|&i| st[i].chars >= MIN_CHARS)
        };
        best(&|i| self.attr(i, "itemprop").is_some_and(|p| p.split_whitespace().any(|w| w == "articleBody")))
            .or_else(|| best(&|i| self.tag(i) == Some("article")))
            .or_else(|| best(&|i| self.tag(i) == Some("main") || self.attr(i, "role") == Some("main")))
    }

    /// Readability's scoring: each paragraph adds its score to its parent
    /// and half to its grandparent; the best candidate, discounted by its
    /// share of link text, is kept with the siblings that look like it.
    fn top_and_siblings(&self, body: usize, st: &[Stats], flags: Flags) -> Vec<usize> {
        let mut score: Vec<Option<f64>> = vec![None; self.nodes.len()];
        let mut add = |i: Option<usize>, s: f64| {
            let Some(i) = i.filter(|&i| !matches!(self.tag(i), None | Some("html" | "#document"))) else { return };
            let base = match self.tag(i).unwrap_or_default() {
                "div" => 5.0,
                "pre" | "td" | "blockquote" => 3.0,
                "address" | "ol" | "ul" | "dl" | "dd" | "dt" | "li" | "form" => -3.0,
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "th" => -5.0,
                _ => 0.0,
            };
            *score[i].get_or_insert(base + self.class_weight(i, flags)) += s;
        };
        let parent = |i: usize| self.nodes[i].parent;
        for i in self.preorder(body) {
            let Some(tag) = self.tag(i) else { continue };
            let blocks = self.has_block_child(i);
            // A block holding other blocks is not one paragraph, even a
            // `td`: a layout table's cell holds the whole article.
            if (SCORED.contains(&tag) || (CONTAINERS.contains(&tag) && tag != "body")) && !blocks {
                if st[i].chars >= PARAGRAPH_CHARS {
                    let s = st[i].paragraph_score();
                    add(parent(i), s);
                    add(parent(i).and_then(parent), s / 2.0);
                }
            } else if CONTAINERS.contains(&tag) {
                // Text written straight into a container counts as the
                // paragraphs Readability would wrap it in.
                let mut run = Stats::default();
                let kids: Vec<usize> = self.kids(i).collect();
                for (n, &c) in kids.iter().enumerate() {
                    let block = self.tag(c).is_some_and(|t| BLOCKS.contains(&t));
                    if !block {
                        run.add(&st[c]);
                    }
                    if block || n + 1 == kids.len() {
                        if run.chars >= PARAGRAPH_CHARS {
                            add(Some(i), run.paragraph_score());
                            add(parent(i), run.paragraph_score() / 2.0);
                        }
                        run = Stats::default();
                    }
                }
            }
        }
        let fin = |i: usize| score[i].map(|s| s * (1.0 - st[i].link_density()));
        let top = (0..self.nodes.len()).filter_map(|i| Some((i, fin(i)?))).fold(
            None,
            |best: Option<(usize, f64)>, (i, s)| match best {
                Some((_, b)) if b >= s => best,
                _ => Some((i, s)),
            },
        );
        let Some((top, top_score)) = top else { return vec![body] };
        let Some(parent) = self.nodes[top].parent.filter(|_| top != body) else { return vec![top] };
        let threshold = (top_score * 0.2).max(10.0);
        let class = self.attr(top, "class").unwrap_or_default();
        self.kids(parent)
            .filter(|&s| {
                let Some(tag) = self.tag(s) else { return false };
                if s == top {
                    return true;
                }
                let bonus =
                    if !class.is_empty() && self.attr(s, "class") == Some(class) { top_score * 0.2 } else { 0.0 };
                if fin(s).unwrap_or(0.0) + bonus >= threshold {
                    return true;
                }
                if tag != "p" {
                    return false;
                }
                let (chars, density) = (st[s].chars, st[s].link_density());
                let text = self.text(s);
                let sentence = text.contains("。") || text.contains(". ") || text.trim_end().ends_with('.');
                (chars > 80 && density < 0.25) || (chars > 0 && chars <= 80 && density == 0.0 && sentence)
            })
            .collect()
    }

    /// Readability's conditional clean: drops lists, tables and containers
    /// under `root` that read as navigation, link lists or clutter rather
    /// than content, innermost first.
    fn clean_conditionally(&mut self, root: usize, flags: Flags) {
        let mut st = vec![Stats::default(); self.nodes.len()];
        for i in self.preorder(root).into_iter().rev() {
            st[i] = self.tally(i, &st);
            if i != root && self.clutter(i, &st[i], flags) {
                self.nodes[i].gone = true;
            }
        }
    }

    fn clutter(&self, i: usize, s: &Stats, flags: Flags) -> bool {
        let Some(tag) = self.tag(i) else { return false };
        if !CONDITIONAL.contains(&tag) || self.data_table(i) {
            return false;
        }
        let weight = self.class_weight(i, flags);
        if weight < 0.0 {
            return true;
        }
        if s.commas >= 10 {
            return false;
        }
        let list = matches!(tag, "ul" | "ol");
        let density = s.link_density();
        let (p, img) = (s.p as f64, s.img as f64);
        let headings = if s.chars == 0 { 0.0 } else { s.heading_chars as f64 / s.chars as f64 };
        (img > 1.0 && p / img < 0.5 && !self.has_ancestor(i, "figure"))
            || (!list && s.li as f64 - 100.0 > p)
            || (!list && headings < 0.9 && s.chars < PARAGRAPH_CHARS && (s.img == 0 || s.img > 2) && density > 0.0)
            || (!list && weight < 25.0 && density > 0.2)
            || (list && weight < 25.0 && density > 0.5)
            || (weight >= 25.0 && density > 0.5)
    }

    /// A table of data, which is kept, rather than one laying out the page.
    fn data_table(&self, i: usize) -> bool {
        self.tag(i) == Some("table")
            && self.attr(i, "role") != Some("presentation")
            && (self.attr(i, "summary").is_some()
                || self
                    .preorder(i)
                    .iter()
                    .any(|&n| matches!(self.tag(n), Some("caption" | "th" | "thead" | "colgroup"))))
    }

    /// Drops the first heading that only repeats the title.
    fn drop_title_heading(&mut self, roots: &[usize], title: Option<&str>) {
        let Some(title) = title.map(collapse) else { return };
        let heading = roots
            .iter()
            .flat_map(|&r| self.preorder(r))
            .find(|&i| matches!(self.tag(i), Some("h1" | "h2")) && collapse(&self.text(i)) == title);
        if let Some(h) = heading.filter(|h| !roots.contains(h)) {
            self.nodes[h].gone = true;
        }
    }

    /// Drops what holds no text, picture or line break, innermost first.
    fn remove_empty(&mut self, root: usize) {
        let mut st = vec![Stats::default(); self.nodes.len()];
        for i in self.preorder(root).into_iter().rev() {
            st[i] = self.tally(i, &st);
            let empty = st[i].chars == 0 && st[i].img == 0 && st[i].breaks == 0;
            if i != root && empty && self.tag(i).is_some_and(|t| REMOVED_WHEN_EMPTY.contains(&t)) {
                self.nodes[i].gone = true;
            }
        }
    }

    fn write(&self, root: usize, src: &dyn Fn(&WebUrl) -> Option<String>, out: &mut String) {
        enum Step {
            Open(usize),
            Close(usize),
        }
        let mut stack = vec![Step::Open(root)];
        while let Some(step) = stack.pop() {
            let i = match step {
                Step::Close(i) => {
                    out.push_str("</");
                    out.push_str(self.tag(i).unwrap_or_default());
                    out.push('>');
                    continue;
                }
                Step::Open(i) => i,
            };
            let (tag, attrs) = match &self.nodes[i].data {
                Data::Text(t) => {
                    escape(t, false, out);
                    continue;
                }
                Data::Element { tag, attrs } => (tag.as_str(), attrs),
            };
            let mut attrs: Vec<(&str, String)> = attrs.iter().map(|(n, v)| (n.as_str(), v.clone())).collect();
            if tag == "img" {
                let Some(local) = self.attr(i, "src").and_then(WebUrl::parse).and_then(|u| src(&u)) else { continue };
                attrs[0].1 = local;
            }
            out.push('<');
            out.push_str(tag);
            for (name, value) in attrs {
                if name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':')) {
                    out.push(' ');
                    out.push_str(name);
                    out.push_str("=\"");
                    escape(&value, true, out);
                    out.push('"');
                }
            }
            out.push('>');
            if !VOID.contains(&tag) {
                stack.push(Step::Close(i));
                stack.extend(self.kids(i).rev().map(Step::Open));
            }
        }
    }
}

pub(super) fn escape(s: &str, attribute: bool, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

fn raw_text(raw: &[tree::Node], i: usize) -> String {
    let mut s = String::new();
    let mut stack = vec![i];
    while let Some(n) = stack.pop() {
        if let tree::Kind::Text(t) = &raw[n].kind {
            s.push_str(t);
        }
        stack.extend(raw[n].children.iter().rev());
    }
    s
}

/// Hidden with the `hidden` attribute, `aria-hidden` or an inline style.
fn hidden(attrs: &[(String, String)]) -> bool {
    attrs.iter().any(|(n, v)| match n.as_str() {
        "hidden" => true,
        "aria-hidden" => v.trim().eq_ignore_ascii_case("true"),
        "style" => {
            let s: String = v.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase();
            s.contains("display:none") || s.contains("visibility:hidden")
        }
        _ => false,
    })
}

/// The address a picture shows, before it is made absolute: the best
/// candidate in a lazy loader's `data-srcset` or in `srcset`, else `src`,
/// unless `src` is a stand-in or missing and a lazy loader's `data-src`
/// names the real picture. An inline `data:` picture is never taken.
fn image_source(attrs: &[(String, String)]) -> Option<String> {
    let get = |k: &str| attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.trim()).filter(|v| !v.is_empty());
    let inline = |s: &&str| !s.starts_with("data:");
    let lazy = ["data-src", "data-original", "data-lazy-src", "data-lazy"].iter().find_map(|k| get(k)).filter(inline);
    let srcset = get("data-srcset").or_else(|| get("srcset")).and_then(best_srcset).filter(inline);
    srcset
        .or_else(|| match (get("src").filter(inline), lazy) {
            (Some(src), Some(lazy)) if placeholder(src) => Some(lazy),
            (src, lazy) => src.or(lazy),
        })
        .map(str::to_string)
}

/// Whether `src` names a stand-in a lazy loader swaps out.
fn placeholder(src: &str) -> bool {
    let name = src.split(['?', '#']).next().unwrap_or_default().rsplit('/').next().unwrap_or_default().to_lowercase();
    PLACEHOLDER.iter().any(|w| name.contains(w))
}

/// The `srcset` candidate best for reading: the widest up to
/// [`SRCSET_WIDTH`] pixels, or the densest up to [`SRCSET_DENSITY`], else
/// the smallest there is.
fn best_srcset(srcset: &str) -> Option<&str> {
    let mut widths: Vec<(f64, &str)> = Vec::new();
    let mut densities: Vec<(f64, &str)> = Vec::new();
    let mut rest = srcset;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
        if rest.is_empty() {
            break;
        }
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let (url, after) = rest.split_at(end);
        let (url, descriptor, next) = match url.strip_suffix(',') {
            Some(u) => (u.trim_end_matches(','), "", after),
            None => {
                let d_end = after.find(',').unwrap_or(after.len());
                (url, after[..d_end].trim(), &after[d_end..])
            }
        };
        rest = next;
        if let Some(w) = descriptor.strip_suffix('w').and_then(|w| w.parse::<f64>().ok()) {
            widths.push((w, url));
        } else {
            let x = descriptor.strip_suffix('x').and_then(|x| x.parse::<f64>().ok()).unwrap_or(1.0);
            densities.push((x, url));
        }
    }
    let (list, most) = if widths.is_empty() { (densities, SRCSET_DENSITY) } else { (widths, SRCSET_WIDTH) };
    let fitting = list.iter().filter(|(v, _)| *v <= most).max_by(|a, b| a.0.total_cmp(&b.0));
    fitting.or_else(|| list.iter().min_by(|a, b| a.0.total_cmp(&b.0))).map(|(_, u)| *u)
}

/// `s` with runs of white space made one space, and trimmed.
fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A `<title>` without the site's name after its last separator, unless
/// too little would be left. Japanese titles are short and have no spaces,
/// so this cuts sooner than Readability, which counts words.
fn without_site_name(title: &str) -> String {
    const SEPARATORS: &[&str] = &[" | ", "｜", "|", " - ", " – ", " — ", " :: ", " « ", " » ", " / "];
    let title = collapse(title);
    let cut = SEPARATORS.iter().filter_map(|s| title.rfind(s)).max();
    match cut.map(|at| title[..at].trim()) {
        Some(head) if head.chars().count() >= 2 => head.to_string(),
        _ => title,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The opening of Akutagawa's 羅生門 (1915), in the public domain.
    pub(crate) const RASHOMON: [&str; 4] = [
        "ある日の暮方の事である。一人の下人が、<ruby>羅生門<rt>らしょうもん</rt></ruby>の下で雨やみを待っていた。",
        "広い門の下には、この男のほかに誰もいない。ただ、所々丹塗の剥げた、大きな円柱に、蟋蟀が一匹とまっている。\
         羅生門が、朱雀大路にある以上は、この男のほかにも、雨やみをする市女笠や揉烏帽子が、もう二三人はありそうなものである。\
         それが、この男のほかには誰もいない。",
        "何故かと云うと、この二三年、京都には、地震とか辻風とか火事とか饑饉とか云う災がつづいて起った。\
         そこで洛中のさびれ方は一通りではない。旧記によると、仏像や仏具を打砕いて、その丹がついたり、\
         金銀の箔がついたりした木を、路ばたにつみ重ねて、薪の料に売っていたと云う事である。",
        "洛中がその始末であるから、羅生門の修理などは、元より誰も捨てて顧る者がなかった。\
         するとその荒れ果てたのをよい事にして、狐狸が棲む。盗人が棲む。とうとうしまいには、\
         引取り手のない死人を、この門へ持って来て、棄てて行くと云う習慣さえ出来た。",
    ];

    const CHROME: [&str; 9] = [
        "ホーム",
        "ランキング",
        "サイトマップ",
        "人気の記事",
        "ツイート",
        "シェアする",
        "利用規約",
        "会社概要",
        "検索",
    ];

    /// The story inside a typical blog's nav, sidebar, share buttons and footer.
    pub(crate) fn blog(article_tag: &str) -> String {
        let paragraphs: String = RASHOMON.iter().map(|p| format!("<p>{p}</p>")).collect();
        format!(
            r#"<!DOCTYPE html><html><head><meta charset="utf-8"><title>羅生門 | 青空ブログ</title>
            <script>var tracker = "人気の記事";</script><style>.x {{ color: red }}</style></head>
            <body>
            <header class="site-header"><a href="/">青空ブログ</a><ul class="menu"><li><a href="/">ホーム</a></li>
              <li><a href="/ranking">ランキング</a></li><li><a href="/map">サイトマップ</a></li></ul></header>
            <nav><a href="/a">人気の記事</a></nav>
            <div class="wrapper">
              <div class="sidebar"><h3>人気の記事</h3><ul><li><a href="/1">一</a></li><li><a href="/2">二</a></li></ul></div>
              <{article_tag} class="entry-content">
                <h1>羅生門</h1>
                <img src="/img/lazy.gif" data-src="/img/gate.png" alt="門">
                {paragraphs}
                <div class="share-buttons"><a href="https://twitter.com/share">ツイート</a><a href="https://facebook.com/share">シェアする</a></div>
                <form action="/search"><input name="q"><button>検索</button></form>
              </{article_tag}>
            </div>
            <footer><a href="/terms">利用規約</a><a href="/about">会社概要</a></footer>
            </body></html>"#
        )
    }

    fn page_url() -> WebUrl {
        WebUrl::parse("https://blog.example.jp/2024/rashomon.html").unwrap()
    }

    fn html_of(a: &Article) -> String {
        a.to_html(&|u| Some(u.as_str().to_string()))
    }

    #[test]
    fn the_story_is_kept_and_the_chrome_dropped() {
        for tag in ["div", "article", "section"] {
            let found = extract(&blog(tag), &page_url());
            assert_eq!(found.title.as_deref(), Some("羅生門"), "{tag}");
            let html = html_of(found.article.as_ref().unwrap());
            for p in RASHOMON {
                assert!(html.contains(p), "{tag}: missing {p} in {html}");
            }
            for chrome in CHROME {
                assert!(!html.contains(chrome), "{tag}: {chrome} kept in {html}");
            }
            assert!(!html.contains("<h1>"), "the heading that repeats the title goes: {html}");
        }
    }

    #[test]
    fn a_wikis_section_headings_are_kept_without_their_edit_links() {
        let section = |id: &str, heading: &str, edit: &str, p: &str| {
            format!(
                r#"<div class="mw-heading mw-heading2"><h2 id="{id}">{heading}</h2><span class="mw-editsection"><span class="mw-editsection-bracket">[</span><a href="/w/index.php?action=edit&amp;section=1"><span>{edit}</span></a><span class="mw-editsection-bracket">]</span></span></div><p>{p}</p>"#
            )
        };
        let html = format!(
            r#"<html><head><meta property="og:title" content="羅生門 (小説) - Wikipedia"><title>羅生門 (小説) - Wikipedia</title></head>
            <body><main><h1><span>羅生門 (小説)</span></h1><div class="mw-parser-output">{}{}</div></main></body></html>"#,
            section("あらすじ", "あらすじ", "編集", &RASHOMON[..2].join("")),
            section("Plot", "Plot summary", "edit", &RASHOMON[2..].join("")),
        );
        let found = extract(&html, &page_url());
        assert_eq!(found.title.as_deref(), Some("羅生門 (小説)"), "the site's name goes, as the h1 shows");
        let html = html_of(found.article.as_ref().unwrap());
        for heading in [">あらすじ</h2>", ">Plot summary</h2>"] {
            assert!(html.contains(heading), "{heading} missing in {html}");
        }
        for edit in ["編集", "edit", "[", "]"] {
            assert!(!html.contains(edit), "{edit} kept in {html}");
        }
    }

    #[test]
    fn text_written_straight_into_a_div_is_found() {
        let lines: String = RASHOMON.iter().map(|p| format!("{p}<br>\n")).collect();
        let html = format!(
            r#"<html><body><table><tr><td class="menu"><a href="/">トップ</a><br><a href="/b">掲示板</a></td>
            <td><div class="honbun">{lines}</div></td></tr></table></body></html>"#
        );
        let a = extract(&html, &page_url()).article.unwrap();
        let out = html_of(&a);
        assert!(out.contains(RASHOMON[3]), "{out}");
        assert!(!out.contains("掲示板"), "{out}");
    }

    #[test]
    fn a_page_a_script_builds_has_no_article() {
        let html = r#"<html><head><title>アプリ - Example</title></head><body><div id="root"></div>
            <noscript>このページを表示するには JavaScript を有効にしてください。</noscript>
            <script src="/app.js"></script></body></html>"#;
        let found = extract(html, &page_url());
        assert!(found.article.is_none());
        assert_eq!(found.title.as_deref(), Some("アプリ"));
    }

    #[test]
    fn the_title_comes_from_og_title_then_title_then_h1() {
        let body = format!("<body><h1>見出し</h1><p>{}</p></body>", RASHOMON.join(""));
        let cases = [
            (r#"<meta property="og:title" content=" 羅生門 "><title>別の題 | サイト</title>"#, "羅生門"),
            ("<title>芥川龍之介「羅生門」｜青空文庫</title>", "芥川龍之介「羅生門」"),
            ("<title>The Rashomon Gate - Example News</title>", "The Rashomon Gate"),
            ("", "見出し"),
        ];
        for (head, want) in cases {
            let html = format!("<html><head>{head}</head>{body}</html>");
            assert_eq!(extract(&html, &page_url()).title.as_deref(), Some(want), "{head}");
        }
    }

    #[test]
    fn links_and_pictures_are_made_absolute() {
        let html = format!(
            r#"<html><head><base href="https://cdn.example.jp/base/"></head><body><article>
            <p>{}</p>
            <p><a href="next.html">次</a> <a href="javascript:void(0)">js</a> <a href="mailto:x@example.jp">mail</a></p>
            <img src="a.png"><img srcset="s.png 400w, m.png 1200w, l.png 4000w" src="fallback.png">
            <img srcset="x1.png, x2.png 2x, x3.png 3x"><img src="data:image/gif;base64,R0lGOD" data-original="lazy.jpg">
            <img src="pixel-art.png">
            <img src="data:image/gif;base64,R0lGOD"><img src="a.png"><img src="ftp://example.jp/f.png">
            </article></body></html>"#,
            RASHOMON.join("")
        );
        let a = extract(&html, &page_url()).article.unwrap();
        let images: Vec<String> = a.images().iter().map(|u| u.as_str().to_string()).collect();
        let base = "https://cdn.example.jp/base/";
        assert_eq!(images, ["a.png", "m.png", "x2.png", "lazy.jpg", "pixel-art.png"].map(|n| format!("{base}{n}")));
        let out = html_of(&a);
        assert!(out.contains(&format!(r#"<a href="{base}next.html">次</a>"#)), "{out}");
        assert!(out.contains("<a>js</a>") && out.contains("<a>mail</a>"), "{out}");
        let dropped = a.to_html(&|u| u.as_str().ends_with("a.png").then(|| "assets/001.png".to_string()));
        assert_eq!(dropped.matches("<img").count(), 2, "{dropped}");
        assert!(dropped.contains(r#"<img src="assets/001.png">"#), "{dropped}");
    }

    #[test]
    fn srcset_candidates_are_parsed_with_commas_in_addresses() {
        assert_eq!(best_srcset("a.jpg 300w, b.jpg 2048w, c.jpg 3000w"), Some("b.jpg"));
        assert_eq!(
            best_srcset("https://img.example/w_400,h_300/a.jpg 400w, https://img.example/w_800,h_600/a.jpg 800w"),
            Some("https://img.example/w_800,h_600/a.jpg")
        );
        assert_eq!(best_srcset("huge.jpg 5000w, bigger.jpg 9000w"), Some("huge.jpg"));
        assert_eq!(best_srcset("a.jpg 1x,b.jpg 2x"), Some("b.jpg"));
        // Without white space, a comma is part of the address.
        assert_eq!(best_srcset("a.jpg,b.jpg 2x"), Some("a.jpg,b.jpg"));
        assert_eq!(best_srcset(" , "), None);
    }

    #[test]
    fn hidden_parts_are_dropped() {
        let html = format!(
            r#"<html><body><div class="entry"><p>{}</p><p hidden>隠れた一</p><p style="display: none">隠れた二</p>
            <p aria-hidden="true">隠れた三</p></div></body></html>"#,
            RASHOMON.join("")
        );
        let out = html_of(&extract(&html, &page_url()).article.unwrap());
        assert!(out.contains("暮方") && !out.contains("隠れた"), "{out}");
    }

    #[test]
    fn deep_nesting_does_not_overflow() {
        let depth = 5_000;
        let html = format!("{}<p>{}</p>{}", "<div>".repeat(depth), RASHOMON.join(""), "</div>".repeat(depth));
        let found = extract(&html, &page_url());
        assert!(html_of(&found.article.unwrap()).contains("暮方"));
    }
}
