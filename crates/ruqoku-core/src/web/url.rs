//! The address of a web page (§12.3, SP-2).

use std::fmt;

use ammonia::Url;

/// An absolute `http` or `https` address with a host and no user name or
/// password: the only kind Ruqoku fetches (SP-2) or keeps in `[webpage]`
/// (§19.5). Holding one means it was checked.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct WebUrl(Url);

impl WebUrl {
    /// `s` as a web address, when it is already one exactly.
    pub fn parse(s: &str) -> Option<WebUrl> {
        Url::parse(s).ok().and_then(WebUrl::from_url)
    }

    /// What the writer typed or dropped (RS-6, RS-11): an address with no
    /// scheme is taken as `https://`, and any scheme other than `http` and
    /// `https` is refused.
    pub fn from_input(s: &str) -> Option<WebUrl> {
        let s = s.trim();
        if s.contains("://") {
            return WebUrl::parse(s);
        }
        let s = s.strip_prefix("//").unwrap_or(s);
        WebUrl::parse(&format!("https://{s}"))
    }

    pub(crate) fn from_url(url: Url) -> Option<WebUrl> {
        let web = matches!(url.scheme(), "http" | "https")
            && url.host_str().is_some_and(|h| !h.is_empty())
            && url.username().is_empty()
            && url.password().is_none();
        web.then_some(WebUrl(url))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub(crate) fn url(&self) -> &Url {
        &self.0
    }

    pub fn host(&self) -> &str {
        self.0.host_str().unwrap_or_default()
    }

    /// The same address over `https`, for an `http` one (SP-2).
    pub(crate) fn upgraded(&self) -> Option<WebUrl> {
        if self.0.scheme() != "http" {
            return None;
        }
        let mut url = self.0.clone();
        url.set_scheme("https").ok()?;
        if url.port() == Some(80) {
            url.set_port(None).ok()?;
        }
        Some(WebUrl(url))
    }

    /// The address as a person reads it, used as a new item's title: the
    /// host without `www.` in Unicode, then the path decoded, without the
    /// query, the fragment or a trailing slash.
    pub fn readable(&self) -> String {
        let host = ammonia::url::quirks::domain_to_unicode(self.host());
        let host = host.strip_prefix("www.").unwrap_or(&host);
        let path = self.0.path().trim_end_matches('/');
        format!("{host}{}", percent_decoded(path))
    }

    /// The whole address as a person reads it, for showing in full: like
    /// [`readable`](Self::readable), but keeping the scheme, `www.`, the
    /// port, the query and the fragment, so no two addresses look the same.
    /// Opening and copying still use [`as_str`](Self::as_str).
    pub fn shown(&self) -> String {
        let host = match self.0.domain() {
            Some(d) => ammonia::url::quirks::domain_to_unicode(d),
            None => self.host().to_string(),
        };
        let rest = &self.0[ammonia::url::Position::AfterHost..];
        format!("{}://{host}{}", self.0.scheme(), percent_decoded(rest))
    }
}

/// `s` with its `%XX` escapes decoded, when what they spell is UTF-8.
fn percent_decoded(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        match (b[i], b.get(i + 1).and_then(|&c| hex(c)), b.get(i + 2).and_then(|&c| hex(c))) {
            (b'%', Some(hi), Some(lo)) => {
                out.push((hi * 16 + lo) as u8);
                i += 3;
            }
            (c, _, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

impl fmt::Display for WebUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for WebUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_are_taken() {
        for s in ["https://example.com/a", "http://例え.jp/記事?q=1#x"] {
            assert!(WebUrl::parse(s).is_some(), "{s}");
        }
        for s in [
            "ftp://example.com/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,<p>x</p>",
            "https://user:pw@example.com/",
            "/relative/path",
            "example.com",
        ] {
            assert_eq!(WebUrl::parse(s), None, "{s}");
        }
    }

    #[test]
    fn typed_addresses_default_to_https() {
        let cases = [
            ("example.com/a", Some("https://example.com/a")),
            ("  //example.com  ", Some("https://example.com/")),
            ("http://example.com", Some("http://example.com/")),
            ("HTTPS://Example.COM/x", Some("https://example.com/x")),
            ("mailto:someone@example.com", None),
            ("javascript:alert(1)", None),
            ("file:///etc/passwd", None),
            ("about:blank", None),
            ("", None),
        ];
        for (input, want) in cases {
            assert_eq!(WebUrl::from_input(input).as_ref().map(WebUrl::as_str), want, "{input}");
        }
    }

    #[test]
    fn http_upgrades_to_https_on_the_same_path() {
        let url = WebUrl::parse("http://example.com:80/a?b").unwrap();
        assert_eq!(url.upgraded().unwrap().as_str(), "https://example.com/a?b");
        let custom = WebUrl::parse("http://example.com:8080/").unwrap();
        assert_eq!(custom.upgraded().unwrap().as_str(), "https://example.com:8080/");
        assert_eq!(WebUrl::parse("https://example.com/").unwrap().upgraded(), None);
    }

    #[test]
    fn an_address_reads_as_host_and_path() {
        let cases = [
            ("https://www.example.com/", "example.com"),
            ("https://example.com/articles/2024/foo/?utm=1#top", "example.com/articles/2024/foo"),
            ("https://ja.wikipedia.org/wiki/%E7%BE%85%E7%94%9F%E9%96%80", "ja.wikipedia.org/wiki/羅生門"),
            ("https://xn--r8jz45g.jp/a", "例え.jp/a"),
            ("https://example.com/%FF", "example.com/%FF"),
        ];
        for (url, want) in cases {
            assert_eq!(WebUrl::parse(url).unwrap().readable(), want, "{url}");
        }
    }

    #[test]
    fn an_address_is_shown_whole_and_decoded() {
        let cases = [
            (
                "https://ja.wikipedia.org/wiki/%E7%BE%85%E7%94%9F%E9%96%80_(%E5%B0%8F%E8%AA%AC)",
                "https://ja.wikipedia.org/wiki/羅生門_(小説)",
            ),
            ("http://www.xn--r8jz45g.jp:8080/a?q=%E3%81%82#top", "http://www.例え.jp:8080/a?q=あ#top"),
            ("https://[::1]/x", "https://[::1]/x"),
            ("https://example.com/%FF", "https://example.com/%FF"),
        ];
        for (url, want) in cases {
            assert_eq!(WebUrl::parse(url).unwrap().shown(), want, "{url}");
        }
    }
}
