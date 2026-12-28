//! Web pages: capturing a page as a saved copy that reads offline. A
//! capture, and a check for updates the writer asks for, are the only
//! times Ruqoku touches the network. A capture runs in stages,
//! each a function of its own: [`Fetch`] the page, [`decode`] its text,
//! [`extract`] its main content in reader mode, fetch the pictures it keeps,
//! and pass the result through [`sanitize_saved_page`], the same allow-list every
//! load of a saved page uses. Nothing here knows about projects;
//! nothing logged names an address or the page's text.

mod decode;
mod extract;
mod fetch;
mod markdown;
mod sanitize;
mod tree;
mod url;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub use decode::decode;
use extract::{Extracted, extract};
pub use fetch::{Fetch, FetchError, HttpFetch, Response};
pub use markdown::{PageMarkdown, markdown};
pub use sanitize::{ASSETS, local_asset, sanitize_saved_page};
pub use url::WebUrl;

use crate::i18n::{Lang, format_int};
use crate::images::{self, ImageError};
use crate::project::AssetName;

/// The file a saved copy is kept in, in its item's folder.
pub const PAGE: &str = "page.html";

pub(crate) const SAVED_PAGE_BYTES: u64 = 4 * Limits::CAPTURE.page_bytes;

/// The limits of one capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The page's HTML, expanded; only this much of a longer one is kept.
    pub page_bytes: u64,
    /// The most pictures fetched.
    pub images: usize,
    /// The largest picture, expanded.
    pub image_bytes: u64,
    /// All the pictures together.
    pub total_image_bytes: u64,
    /// The whole capture, pictures included.
    pub time: Duration,
}

impl Limits {
    pub const CAPTURE: Limits = Limits {
        page_bytes: 15 * 1024 * 1024,
        images: 200,
        image_bytes: 10 * 1024 * 1024,
        total_image_bytes: 100 * 1024 * 1024,
        time: Duration::from_secs(30),
    };
}

/// What a capture made of a page.
#[derive(Clone, Debug)]
pub enum Captured {
    Saved(SavedPage),
    /// The page was fetched but holds too little to keep, such as one a
    /// script builds.
    Bookmark {
        final_url: WebUrl,
        title: Option<String>,
    },
}

/// A page's saved copy, ready to be written into its item's folder.
#[derive(Clone, Debug)]
pub struct SavedPage {
    /// The address the page came from, after redirects.
    pub final_url: WebUrl,
    pub title: Option<String>,
    /// The content of [`PAGE`]: the sanitised main content, in a document
    /// that names its encoding and title so that it also opens elsewhere.
    pub html: String,
    /// The pictures it shows, under the names its `img src` give in
    /// [`ASSETS`].
    pub assets: Vec<(AssetName, Vec<u8>)>,
    pub skipped: Skipped,
}

/// What a capture left out, and why: it keeps what it fetched.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Skipped {
    /// The page was longer than its limit, and only its start was kept.
    pub page_cut: bool,
    /// Pictures past the most a capture fetches.
    pub over_count: usize,
    /// Pictures larger than a picture may be, in bytes or pixels.
    pub too_large: usize,
    /// Pictures that would have taken the page past its total for pictures.
    pub over_total: usize,
    /// Pictures not fetched before the time ran out.
    pub out_of_time: usize,
    /// Pictures that could not be fetched, or are not PNG, JPEG, WebP, GIF,
    /// BMP or SVG.
    pub failed: usize,
}

impl Skipped {
    pub fn is_empty(&self) -> bool {
        *self == Skipped::default()
    }

    /// One line for each thing left out, in `lang`.
    pub fn notes(&self, lang: Lang) -> Vec<String> {
        let mut notes = Vec::new();
        if self.page_cut {
            notes.push(lang.t("webpage.skipped.page_cut"));
        }
        for (n, key) in [
            (self.over_count, "webpage.skipped.over_count"),
            (self.too_large, "webpage.skipped.too_large"),
            (self.over_total, "webpage.skipped.over_total"),
            (self.out_of_time, "webpage.skipped.out_of_time"),
            (self.failed, "webpage.skipped.failed"),
        ] {
            if n > 0 {
                notes.push(lang.t_args(key, &[("n", &format_int(n))]));
            }
        }
        notes
    }
}

/// Why a capture made nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CaptureError {
    #[error("the page could not be reached")]
    Network,
    #[error("the server answered with an error")]
    Status { status: u16 },
    #[error("the page redirects too many times, or away from the web")]
    Redirect,
    #[error("the address is not a web page")]
    NotHtml,
    #[error("the page took longer than 30 seconds")]
    TimedOut,
    #[error("the saved page would be too large")]
    TooLarge,
    #[error("the capture was cancelled")]
    Cancelled,
}

impl CaptureError {
    pub fn message(&self, lang: Lang) -> String {
        match self {
            CaptureError::Network => lang.t("webpage.error.network"),
            CaptureError::Status { status } => lang.t_args("webpage.error.status", &[("status", &status.to_string())]),
            CaptureError::Redirect => lang.t("webpage.error.redirect"),
            CaptureError::NotHtml => lang.t("webpage.error.not_html"),
            CaptureError::TooLarge => PageError::TooLarge.message(lang),
            CaptureError::TimedOut => lang.t("webpage.error.timed_out"),
            CaptureError::Cancelled => lang.t("webpage.error.cancelled"),
        }
    }
}

impl From<FetchError> for CaptureError {
    fn from(e: FetchError) -> Self {
        match e {
            FetchError::Connect | FetchError::Network => CaptureError::Network,
            FetchError::Status(status) => CaptureError::Status { status },
            FetchError::Redirect => CaptureError::Redirect,
            FetchError::TimedOut => CaptureError::TimedOut,
        }
    }
}

/// Why a saved copy cannot be shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PageError {
    #[error("the saved copy is missing or cannot be read")]
    Missing,
    #[error("the saved copy is a link, which is not followed")]
    Redirected,
    #[error("the saved copy is larger than 60 MB")]
    TooLarge,
}

impl PageError {
    pub fn message(&self, lang: Lang) -> String {
        lang.t(match self {
            PageError::Missing => "webpage.page_missing",
            PageError::Redirected => "webpage.page_redirected",
            PageError::TooLarge => "webpage.page_too_large",
        })
    }
}

/// Captures the page at `url` within `limits`. An `http`
/// address, the page's or a picture's, is tried over `https` first, and
/// over `http` only when no secure connection can be made. `cancel`
/// is checked between requests.
/// Blocks for as long as the capture takes, so it runs off the UI thread.
pub fn capture(
    url: &WebUrl,
    fetch: &dyn Fetch,
    limits: &Limits,
    cancel: &AtomicBool,
) -> Result<Captured, CaptureError> {
    let deadline = fetch.now() + limits.time;
    let cancelled = || if cancel.load(Ordering::Relaxed) { Err(CaptureError::Cancelled) } else { Ok(()) };
    cancelled()?;
    let mut insecure = HashSet::new();
    let page = get_secure(url, fetch, limits.page_bytes, deadline, &mut insecure)?;
    cancelled()?;
    if !is_html(page.content_type.as_deref(), &page.body) {
        return Err(CaptureError::NotHtml);
    }
    let html = decode(&page.body, page.content_type.as_deref(), Some(page.final_url.host()));
    let Extracted { title, article } = extract(&html, &page.final_url);
    let Some(article) = article else {
        tracing::info!(page_bytes = page.body.len(), "a web page had nothing to save and is kept as a bookmark");
        return Ok(Captured::Bookmark { final_url: page.final_url, title });
    };
    let mut skipped = Skipped { page_cut: page.over_limit, ..Skipped::default() };
    let (assets, names) =
        fetch_images(&article.images(), fetch, limits, deadline, cancel, &mut insecure, &mut skipped)?;
    let content = sanitize_saved_page(&article.to_html(&|u| names.get(u).map(|n| format!("{ASSETS}/{}", n.as_str()))));
    let html = saved_document(title.as_deref(), &content);
    if html.len() as u64 > SAVED_PAGE_BYTES {
        return Err(CaptureError::TooLarge);
    }
    let chars = tree::parse(&content)
        .into_iter()
        .filter_map(|node| match node.kind {
            tree::Kind::Text(t) => Some(t.chars().filter(|c| !c.is_whitespace()).count()),
            _ => None,
        })
        .sum::<usize>();
    if chars < extract::MIN_CHARS {
        return Ok(Captured::Bookmark { final_url: page.final_url, title });
    }
    tracing::info!(page_bytes = page.body.len(), images = assets.len(), ?skipped, "a web page was captured");
    Ok(Captured::Saved(SavedPage { html, final_url: page.final_url, title, assets, skipped }))
}

/// Fetches `url` over `https` first when it is `http`, unless its
/// host is in `insecure`: one that made no secure connection earlier in the
/// capture, and is added there when it makes none now.
fn get_secure(
    url: &WebUrl,
    fetch: &dyn Fetch,
    limit: u64,
    deadline: Instant,
    insecure: &mut HashSet<String>,
) -> Result<Response, FetchError> {
    if let Some(secure) = url.upgraded().filter(|_| !insecure.contains(url.host())) {
        match fetch.get(&secure, limit, deadline) {
            Err(FetchError::Connect) => _ = insecure.insert(url.host().to_string()),
            r => return r,
        }
    }
    fetch.get(url, limit, deadline)
}

/// Whether a response is a page: by its type, or by its first character
/// when it names none.
fn is_html(content_type: Option<&str>, body: &[u8]) -> bool {
    let essence = content_type.and_then(|c| c.split(';').next()).map(|e| e.trim().to_ascii_lowercase());
    match essence.as_deref() {
        Some("text/html" | "application/xhtml+xml") => true,
        Some(e) if !e.is_empty() => false,
        _ => body.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(body).trim_ascii_start().starts_with(b"<"),
    }
}

/// Fetches the pictures an article shows, in order, within `limits` and
/// before `deadline`, keeping each that is a picture Ruqoku shows, in a
/// format it reads and within its size limits, under a numbered name.
fn fetch_images(
    urls: &[WebUrl],
    fetch: &dyn Fetch,
    limits: &Limits,
    deadline: Instant,
    cancel: &AtomicBool,
    insecure: &mut HashSet<String>,
    skipped: &mut Skipped,
) -> Result<(Vec<(AssetName, Vec<u8>)>, HashMap<WebUrl, AssetName>), CaptureError> {
    let mut assets = Vec::new();
    let mut names = HashMap::new();
    let mut total = 0u64;
    let wanted = &urls[..urls.len().min(limits.images)];
    skipped.over_count = urls.len() - wanted.len();
    for (n, url) in wanted.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(CaptureError::Cancelled);
        }
        if fetch.now() >= deadline {
            skipped.out_of_time += wanted.len() - n;
            break;
        }
        let room = limits.total_image_bytes - total;
        if room == 0 {
            skipped.over_total += 1;
            continue;
        }
        let limit = limits.image_bytes.min(room);
        match get_secure(url, fetch, limit, deadline, insecure) {
            Err(FetchError::TimedOut) => skipped.out_of_time += 1,
            Err(_) => skipped.failed += 1,
            Ok(r) if r.over_limit && limit < limits.image_bytes => skipped.over_total += 1,
            Ok(r) if r.over_limit => skipped.too_large += 1,
            Ok(r) => match images::probe(&r.body) {
                Ok(probe) => {
                    let name = AssetName::numbered(assets.len() + 1, probe.format);
                    total += r.body.len() as u64;
                    names.insert(url.clone(), name.clone());
                    assets.push((name, r.body));
                }
                Err(ImageError::TooManyPixels { .. }) => skipped.too_large += 1,
                Err(_) => skipped.failed += 1,
            },
        }
    }
    Ok((assets, names))
}

/// The saved page's file: `content` with its encoding and title.
fn saved_document(title: Option<&str>, content: &str) -> String {
    let mut s = String::from("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\">");
    if let Some(t) = title {
        s.push_str("<title>");
        extract::escape(t, false, &mut s);
        s.push_str("</title>");
    }
    s.push_str("</head><body>");
    s.push_str(content);
    s.push_str("</body></html>\n");
    s
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;

    use super::*;
    use crate::fsx;
    use crate::images::tests::{encoded, png_header};

    pub(crate) fn png(width: u32, height: u32) -> Vec<u8> {
        encoded(image::ImageFormat::Png, width, height, [0, 128, 255, 255])
    }

    /// A network in memory, whose clock moves on by `step` with each request.
    pub(crate) struct Fake {
        answers: HashMap<String, Result<(Option<String>, Vec<u8>), FetchError>>,
        clock: Cell<Instant>,
        step: Duration,
        pub(crate) asked: RefCell<Vec<String>>,
    }

    impl Fake {
        pub(crate) fn new() -> Fake {
            Fake {
                answers: HashMap::new(),
                clock: Cell::new(Instant::now()),
                step: Duration::ZERO,
                asked: RefCell::default(),
            }
        }

        pub(crate) fn page(mut self, url: &str, html: &str) -> Fake {
            self.answers.insert(url.into(), Ok((Some("text/html; charset=utf-8".into()), html.as_bytes().to_vec())));
            self
        }

        pub(crate) fn file(mut self, url: &str, content_type: &str, body: Vec<u8>) -> Fake {
            self.answers.insert(url.into(), Ok((Some(content_type.into()), body)));
            self
        }

        fn failing(mut self, url: &str, e: FetchError) -> Fake {
            self.answers.insert(url.into(), Err(e));
            self
        }

        fn step(mut self, step: Duration) -> Fake {
            self.step = step;
            self
        }
    }

    impl Fetch for Fake {
        fn get(&self, url: &WebUrl, limit: u64, deadline: Instant) -> Result<Response, FetchError> {
            self.asked.borrow_mut().push(url.as_str().to_string());
            self.clock.set(self.clock.get() + self.step);
            if self.clock.get() > deadline {
                return Err(FetchError::TimedOut);
            }
            let (content_type, mut body) =
                self.answers.get(url.as_str()).cloned().unwrap_or(Err(FetchError::Status(404)))?;
            let over_limit = body.len() as u64 > limit;
            body.truncate(limit as usize);
            Ok(Response { final_url: url.clone(), content_type, body, over_limit })
        }

        fn now(&self) -> Instant {
            self.clock.get()
        }
    }

    const PAGE_URL: &str = "https://blog.example.jp/2024/rashomon.html";

    /// The story with `pictures`, numbered from 1, as `/img/<n>.png`.
    pub(crate) fn story(pictures: usize) -> String {
        let imgs: String = (1..=pictures).map(|n| format!("<p><img src=\"/img/{n}.png\" alt=\"{n}\"></p>")).collect();
        extract::tests::blog("article").replace("</article>", &format!("{imgs}</article>"))
    }

    fn with_pictures(fake: Fake, pictures: &[(usize, Vec<u8>)]) -> Fake {
        pictures.iter().fold(fake, |f, (n, bytes)| {
            f.file(&format!("https://blog.example.jp/img/{n}.png"), "image/png", bytes.clone())
        })
    }

    fn url(s: &str) -> WebUrl {
        WebUrl::parse(s).unwrap()
    }

    fn run(fake: &Fake, limits: &Limits) -> Result<Captured, CaptureError> {
        capture(&url(PAGE_URL), fake, limits, &AtomicBool::new(false))
    }

    fn saved(r: Result<Captured, CaptureError>) -> SavedPage {
        match r {
            Ok(Captured::Saved(p)) => p,
            other => panic!("not saved: {other:?}"),
        }
    }

    fn names(p: &SavedPage) -> Vec<&str> {
        p.assets.iter().map(|(n, _)| n.as_str()).collect()
    }

    #[test]
    fn capture_keeps_prose_inside_a_form_and_links_inside_a_data_table() {
        let prose: String = extract::tests::RASHOMON.iter().map(|p| format!("<p>{p}</p>")).collect();
        let page = format!(
            r#"<html><body><form><article>{prose}
            <div class="scroll-table"><table><tr><th>作者</th><th>作品</th></tr>
            <tr><td>芥川</td><td><ul><li><a href="/a">鼻</a></li><li><a href="/b">芋粥</a></li></ul></td></tr>
            </table></div></article><button>submit</button></form></body></html>"#
        );
        let saved = saved(run(&Fake::new().page(PAGE_URL, &page), &Limits::CAPTURE));
        assert!(saved.html.contains("芋粥</a>") && saved.html.contains("羅生門"));
        assert!(!saved.html.contains("<form") && !saved.html.contains("submit"));
        assert!(markdown(&saved.html).markdown.contains("芥川"));
    }

    #[test]
    fn a_page_is_saved_with_its_pictures_under_numbered_names() {
        let gate = png(4, 3);
        let fake = Fake::new()
            .page(PAGE_URL, &story(2))
            .file("https://blog.example.jp/img/gate.png", "image/png", gate.clone())
            .file("https://blog.example.jp/img/1.png", "image/png", png(2, 2))
            .file(
                "https://blog.example.jp/img/2.png",
                "image/gif",
                encoded(image::ImageFormat::Gif, 2, 2, [0, 128, 255, 255]),
            );
        let p = saved(run(&fake, &Limits::CAPTURE));
        assert_eq!(p.title.as_deref(), Some("羅生門"));
        assert_eq!(p.final_url.as_str(), PAGE_URL);
        assert_eq!(names(&p), ["001.png", "002.png", "003.gif"]);
        assert_eq!(p.assets[0].1, gate);
        assert!(p.skipped.is_empty(), "{:?}", p.skipped);
        assert!(p.html.starts_with("<!DOCTYPE html>") && p.html.contains("<title>羅生門</title>"), "{}", p.html);
        for p_ in extract::tests::RASHOMON {
            assert!(p.html.contains(p_), "{}", p.html);
        }
        for n in ["001.png", "002.png", "003.gif"] {
            assert!(p.html.contains(&format!("src=\"assets/{n}\"")), "{n}: {}", p.html);
        }
        assert!(!p.html.contains("example.jp/img"), "no picture loads from the web: {}", p.html);
        let reloaded = sanitize_saved_page(&p.html);
        assert_eq!(reloaded, sanitize_saved_page(&reloaded), "the saved copy is what the load-time sanitiser keeps");
        assert!(reloaded.contains("src=\"assets/003.gif\"") && !reloaded.contains("<title>"), "{reloaded}");
    }

    #[test]
    fn a_page_a_script_builds_is_kept_as_a_bookmark() {
        let html = "<html><head><title>アプリ｜Example</title></head><body><div id=\"app\"></div><script>render()</script></body></html>";
        let fake = Fake::new().page(PAGE_URL, html);
        match run(&fake, &Limits::CAPTURE) {
            Ok(Captured::Bookmark { final_url, title }) => {
                assert_eq!((final_url.as_str(), title.as_deref()), (PAGE_URL, Some("アプリ")));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn failures_are_told_apart() {
        let cases = [
            (Fake::new().file(PAGE_URL, "application/pdf", b"%PDF-1.7".to_vec()), CaptureError::NotHtml),
            (Fake::new(), CaptureError::Status { status: 404 }),
            (Fake::new().failing(PAGE_URL, FetchError::Redirect), CaptureError::Redirect),
            (Fake::new().failing(PAGE_URL, FetchError::Connect), CaptureError::Network),
            (Fake::new().page(PAGE_URL, &story(0)).step(Duration::from_secs(31)), CaptureError::TimedOut),
        ];
        for (fake, want) in cases {
            assert_eq!(run(&fake, &Limits::CAPTURE).err(), Some(want));
        }
        let fake = Fake::new().page(PAGE_URL, &story(0));
        assert_eq!(
            capture(&url(PAGE_URL), &fake, &Limits::CAPTURE, &AtomicBool::new(true)).err(),
            Some(CaptureError::Cancelled)
        );
        assert!(fake.asked.borrow().is_empty());
        let untyped = Fake::new().file(PAGE_URL, "", story(0).into_bytes());
        assert!(matches!(run(&untyped, &Limits::CAPTURE), Ok(Captured::Saved(_))), "a page with no type is sniffed");
    }

    #[test]
    fn http_is_tried_over_https_first() {
        let http = "http://blog.example.jp/2024/rashomon.html";
        let both = Fake::new().page(PAGE_URL, &story(0)).page(http, &story(0));
        let p = saved(capture(&url(http), &both, &Limits::CAPTURE, &AtomicBool::new(false)));
        assert_eq!(p.final_url.as_str(), PAGE_URL);
        assert_eq!(both.asked.borrow()[0], PAGE_URL);
        assert!(!both.asked.borrow().iter().any(|u| u.starts_with("http:")), "{:?}", both.asked.borrow());

        let no_tls = Fake::new().failing(PAGE_URL, FetchError::Connect).page(http, &story(0));
        let p = saved(capture(&url(http), &no_tls, &Limits::CAPTURE, &AtomicBool::new(false)));
        assert_eq!(p.final_url.as_str(), http);
        assert_eq!(no_tls.asked.borrow()[..2], [PAGE_URL, http]);

        let refused = Fake::new().failing(PAGE_URL, FetchError::Status(403)).page(http, &story(0));
        let r = capture(&url(http), &refused, &Limits::CAPTURE, &AtomicBool::new(false));
        assert_eq!(r.err(), Some(CaptureError::Status { status: 403 }), "only a failed connection falls back");

        let https_only = Fake::new().failing(PAGE_URL, FetchError::Connect).page(http, &story(0));
        assert_eq!(run(&https_only, &Limits::CAPTURE).err(), Some(CaptureError::Network), "https is never downgraded");
        assert_eq!(*https_only.asked.borrow(), [PAGE_URL]);
    }

    #[test]
    fn pictures_are_tried_over_https_first() {
        let imgs = "<p><img src=\"http://a.example.jp/1.png\"></p><p><img src=\"http://b.example.jp/2.png\"></p>\
                    <p><img src=\"http://b.example.jp/3.png\"></p>";
        let html = extract::tests::blog("article").replace("</article>", &format!("{imgs}</article>"));
        let fake = Fake::new()
            .page(PAGE_URL, &html)
            .file("https://a.example.jp/1.png", "image/png", png(2, 2))
            .failing("https://b.example.jp/2.png", FetchError::Connect)
            .file("http://b.example.jp/2.png", "image/png", png(2, 2))
            .file("http://b.example.jp/3.png", "image/png", png(2, 2));
        let p = saved(run(&fake, &Limits::CAPTURE));
        assert_eq!(p.assets.len(), 3, "{:?}", p.skipped);
        assert_eq!(
            // After the page and the story's own picture.
            fake.asked.borrow()[2..],
            [
                "https://a.example.jp/1.png",
                "https://b.example.jp/2.png",
                "http://b.example.jp/2.png",
                "http://b.example.jp/3.png"
            ],
            "a host with no secure connection is not tried again"
        );
    }

    #[test]
    fn a_page_over_its_limit_keeps_its_start() {
        let html = story(0);
        let cut = html.find("</article>").unwrap();
        let limits = Limits { page_bytes: cut as u64, ..Limits::CAPTURE };
        let p = saved(run(&Fake::new().page(PAGE_URL, &html), &limits));
        assert!(p.skipped.page_cut);
        assert!(p.html.contains(extract::tests::RASHOMON[3]), "{}", p.html);
    }

    #[test]
    fn pictures_past_each_limit_are_skipped_and_the_rest_kept() {
        let small = png(2, 2);
        let big = png(512, 512);
        let pictures =
            [(1, small.clone()), (2, big.clone()), (3, small.clone()), (4, small.clone()), (5, small.clone())];
        let base = with_pictures(Fake::new().page(PAGE_URL, &story(5)), &pictures).file(
            "https://blog.example.jp/img/gate.png",
            "image/png",
            small.clone(),
        );
        // The lead picture is first: gate, 1, 2 (big), 3, 4, 5.
        let one = small.len() as u64;
        let limits = Limits { images: 5, image_bytes: one, ..Limits::CAPTURE };
        let p = saved(run(&base, &limits));
        assert_eq!(names(&p), ["001.png", "002.png", "003.png", "004.png"]);
        assert_eq!(p.skipped, Skipped { over_count: 1, too_large: 1, ..Skipped::default() });
        assert_eq!(p.html.matches("<img").count(), 4, "{}", p.html);

        let limits = Limits { total_image_bytes: one * 2 + one / 2, image_bytes: big.len() as u64, ..Limits::CAPTURE };
        let p = saved(run(&base, &limits));
        assert_eq!(names(&p), ["001.png", "002.png"]);
        assert_eq!(p.skipped, Skipped { over_total: 4, ..Skipped::default() });
    }

    #[test]
    fn pictures_ruqoku_cannot_show_are_skipped() {
        let fake = with_pictures(
            Fake::new().page(PAGE_URL, &story(3)),
            &[(1, png_header(20_000, 20_000)), (2, b"<html>not a picture</html>".to_vec())],
        )
        .file("https://blog.example.jp/img/gate.png", "image/png", png(2, 2));
        let p = saved(run(&fake, &Limits::CAPTURE));
        assert_eq!(names(&p), ["001.png"]);
        assert_eq!(p.skipped, Skipped { too_large: 1, failed: 2, ..Skipped::default() }, "3.png is missing");
    }

    #[test]
    fn the_deadline_keeps_what_was_fetched_in_time() {
        let pictures = [(1, png(2, 2)), (2, png(2, 2)), (3, png(2, 2))];
        // Each request takes 10 s of the 30: the page, then two pictures.
        let fake = with_pictures(Fake::new().page(PAGE_URL, &story(3)), &pictures)
            .file("https://blog.example.jp/img/gate.png", "image/png", png(2, 2))
            .step(Duration::from_secs(10));
        let p = saved(run(&fake, &Limits::CAPTURE));
        assert_eq!(names(&p), ["001.png", "002.png"]);
        assert_eq!(p.skipped, Skipped { out_of_time: 2, ..Skipped::default() });
        assert_eq!(fake.asked.borrow().len(), 3, "nothing is asked for after the deadline");
    }

    #[test]
    fn skipped_reads_as_notes() {
        let s = Skipped { page_cut: true, too_large: 2, failed: 1, ..Skipped::default() };
        assert_eq!(s.notes(Lang::En).len(), 3);
        assert!(Skipped::default().notes(Lang::Ja).is_empty());
        assert!(CaptureError::Status { status: 503 }.message(Lang::En).contains("503"));
    }

    /// The live lever: `RUQOKU_CAPTURE_URL=<address> RUQOKU_CAPTURE_OUT=<folder>
    /// cargo test -p ruqoku-core -- --ignored capture_a_live_page` captures
    /// one page over the network and writes what a web-page item would hold,
    /// with a `summary.txt`.
    #[test]
    #[ignore = "fetches the page RUQOKU_CAPTURE_URL names over the network"]
    fn capture_a_live_page() {
        let input = std::env::var("RUQOKU_CAPTURE_URL").expect("set RUQOKU_CAPTURE_URL");
        let out = PathBuf::from(std::env::var("RUQOKU_CAPTURE_OUT").expect("set RUQOKU_CAPTURE_OUT"));
        let url = WebUrl::from_input(&input).expect("a web address");
        let started = Instant::now();
        let result = capture(&url, &HttpFetch::default(), &Limits::CAPTURE, &AtomicBool::new(false));
        let took = started.elapsed();
        fsx::create_dir_durable(&out.join(ASSETS)).unwrap();
        let summary = match result {
            Ok(Captured::Saved(p)) => {
                fsx::write_atomic(&out.join(PAGE), p.html.as_bytes()).unwrap();
                for (name, bytes) in &p.assets {
                    fsx::write_atomic(&out.join(ASSETS).join(name.as_str()), bytes).unwrap();
                }
                let bytes: usize = p.assets.iter().map(|(_, b)| b.len()).sum();
                format!(
                    "saved\ntitle: {}\nfinal url: {}\nassets: {} ({bytes} bytes)\nskipped: {:?}\nhtml bytes: {}\ntook: {took:?}\n",
                    p.title.unwrap_or_default(),
                    p.final_url.as_str(),
                    p.assets.len(),
                    p.skipped,
                    p.html.len()
                )
            }
            Ok(Captured::Bookmark { final_url, title }) => {
                let final_url = final_url.as_str();
                format!("bookmark\ntitle: {}\nfinal url: {final_url}\ntook: {took:?}\n", title.unwrap_or_default())
            }
            Err(e) => format!("error: {e:?}\ntook: {took:?}\n"),
        };
        fsx::write_atomic(&out.join("summary.txt"), summary.as_bytes()).unwrap();
    }
}
