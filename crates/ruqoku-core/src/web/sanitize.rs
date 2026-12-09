//! The one allow-list a saved page passes through (SP-3, SP-8): when it is
//! captured, and again every time it is loaded, so that the two can never
//! disagree and a `page.html` edited by hand loads nothing either.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use ammonia::{Builder, UrlRelative};

use super::WebUrl;
use crate::project::AssetName;

/// Where a saved page's pictures are, beside `page.html` (§19.2).
pub const ASSETS: &str = "assets";

/// Elements whose content goes with them, rather than being kept as text.
#[rustfmt::skip]
const DROPPED_WITH_CONTENT: &[&str] = &[
    "script", "style", "noscript", "template", "iframe", "frame", "frameset", "object", "embed", "applet", "form",
    "textarea", "select", "button", "svg", "math", "title", "head",
];

#[rustfmt::skip]
const ALLOWED: &[&str] = &[
    "a", "abbr", "article", "b", "bdi", "blockquote", "br", "caption", "cite", "code", "col", "colgroup", "dd",
    "del", "dfn", "div", "dl", "dt", "em", "figcaption", "figure", "h1", "h2", "h3", "h4", "h5", "h6", "header",
    "hr", "i", "img", "ins", "kbd", "li", "main", "mark", "ol", "p", "pre", "q", "rb", "rp", "rt", "ruby", "s",
    "samp", "section", "small", "span", "strong", "sub", "sup", "table", "tbody", "td", "tfoot", "th", "thead",
    "time", "tr", "u", "ul", "var", "wbr",
];

static BUILDER: LazyLock<Builder<'static>> = LazyLock::new(|| {
    let attrs: HashMap<&str, HashSet<&str>> = [
        ("a", &["href"][..]),
        ("img", &["src", "alt", "width", "height"]),
        ("td", &["colspan", "rowspan"]),
        ("th", &["colspan", "rowspan", "scope"]),
        ("col", &["span"]),
        ("colgroup", &["span"]),
        ("ol", &["start", "reversed"]),
        ("li", &["value"]),
    ]
    .into_iter()
    .map(|(tag, a)| (tag, a.iter().copied().collect()))
    .collect();
    let mut b = Builder::empty();
    b.tags(ALLOWED.iter().copied().collect())
        .clean_content_tags(DROPPED_WITH_CONTENT.iter().copied().collect())
        .tag_attributes(attrs)
        .generic_attributes(["lang"].into_iter().collect())
        .url_schemes(["http", "https"].into_iter().collect())
        .url_relative(UrlRelative::PassThrough)
        .link_rel(None)
        .strip_comments(true)
        .attribute_filter(|element, attribute, value| match (element, attribute) {
            ("a", "href") => WebUrl::parse(value).is_some().then_some(Cow::Borrowed(value)),
            ("img", "src") => local_asset(value).is_some().then_some(Cow::Borrowed(value)),
            _ => Some(Cow::Borrowed(value)),
        });
    b
});

/// A saved page with nothing left that runs, styles, loads or submits
/// anything (SP-3, SP-8): only structural and text elements, lists,
/// tables, headings, quotations, code, links and pictures. A link keeps its
/// address only when it is an absolute `http` or `https` one, and a picture
/// its source only when it is `assets/<plain name>`, a file of the item's
/// own (SP-6).
pub fn sanitize_saved_page(html: &str) -> String {
    BUILDER.clean(html).to_string()
}

/// The file an `img src` names, when it is one of the item's own pictures.
pub fn local_asset(src: &str) -> Option<AssetName> {
    AssetName::parse(src.strip_prefix(ASSETS)?.strip_prefix('/')?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_that_runs_styles_or_submits_survives() {
        let page = r#"<p onclick="steal()" style="color:red" class="x" id="y">本文<script>alert(1)</script></p>
            <style>p { display: none }</style>
            <iframe src="https://evil.example/"></iframe><object data="x.swf"></object><embed src="x">
            <form action="https://evil.example/"><input name="q"><button>送信</button></form>
            <a href="javascript:alert(1)">js</a><a href="https://example.com/ok" onmouseover="x()" target="_blank">ok</a>
            <img src="assets/001.png" onerror="x()" srcset="https://evil.example/big.png 2x" style="width:9999px">
            <svg><image href="https://evil.example/t.png"/></svg><math><mi>x</mi></math>
            <link rel="stylesheet" href="https://evil.example/s.css"><meta http-equiv="refresh" content="0;url=https://evil.example/">
            <base href="https://evil.example/"><video src="https://evil.example/v.mp4"></video>"#;
        let clean = sanitize_saved_page(page);
        for gone in [
            "script",
            "alert",
            "style",
            "onclick",
            "onerror",
            "onmouseover",
            "class",
            "id=",
            "iframe",
            "object",
            "embed",
            "form",
            "input",
            "button",
            "送信",
            "javascript",
            "srcset",
            "svg",
            "math",
            "link",
            "meta",
            "base",
            "video",
            "evil",
            "target",
        ] {
            assert!(!clean.contains(gone), "{gone} in {clean}");
        }
        assert!(clean.contains("<p>本文</p>"), "{clean}");
        assert!(clean.contains(r#"<a href="https://example.com/ok">ok</a>"#), "{clean}");
        assert!(clean.contains(r#"<img src="assets/001.png">"#), "{clean}");
    }

    #[test]
    fn pictures_load_only_from_the_items_own_assets() {
        for src in [
            "https://example.com/a.png",
            "//example.com/a.png",
            "../a.png",
            "/a.png",
            "assets/../a.png",
            "assets/../../../etc/passwd",
            "assets/sub/a.png",
            "assets/.hidden.png",
            "assets\\a.png",
            "a.png",
            "file:///etc/passwd",
            "data:image/png;base64,AAAA",
            "",
        ] {
            let clean = sanitize_saved_page(&format!(r#"<img src="{src}" alt="x">"#));
            assert_eq!(clean, r#"<img alt="x">"#, "{src}");
        }
        assert_eq!(sanitize_saved_page(r#"<img src="assets/写真.webp">"#), r#"<img src="assets/写真.webp">"#);
    }

    #[test]
    fn links_keep_only_absolute_web_addresses() {
        for href in ["page.html", "/a", "#top", "mailto:a@example.com", "ftp://example.com/", "JaVaScRiPt:x()"] {
            let clean = sanitize_saved_page(&format!(r#"<a href="{href}">x</a>"#));
            assert_eq!(clean, "<a>x</a>", "{href}");
        }
    }

    #[test]
    fn structure_text_and_ruby_are_kept() {
        let page = "<h2>章</h2><p><ruby>羅生門<rp>（</rp><rt>らしょうもん</rt><rp>）</rp></ruby>の下で</p>\
            <ul><li>一</li></ul><table><tbody><tr><td colspan=\"2\">表</td></tr></tbody></table>\
            <blockquote>引用</blockquote><pre><code>code</code></pre><figure><figcaption>図</figcaption></figure>";
        assert_eq!(sanitize_saved_page(page), page);
    }

    #[test]
    fn sanitising_twice_changes_nothing() {
        let page = r#"<html><head><title>題</title><meta charset="utf-8"></head><body><p>本文<b>強調</b></p><img src="assets/001.png" alt="a"></body></html>"#;
        let once = sanitize_saved_page(page);
        assert_eq!(once, r#"<p>本文<b>強調</b></p><img src="assets/001.png" alt="a">"#);
        assert_eq!(sanitize_saved_page(&once), once);
    }
}
