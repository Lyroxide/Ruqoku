//! Fetching over the network: the one place Ruqoku makes a request,
//! for a capture or a check for updates.

use std::io::Read;
use std::time::{Duration, Instant};

use super::WebUrl;

/// The most redirects one request follows.
pub const MAX_REDIRECTS: usize = 5;
/// How long connecting to a server may take, so that an `http` address
/// whose server does not answer over `https` leaves time to try `http`.
const CONNECT_TIME: Duration = Duration::from_secs(10);

/// What a server answered, after any redirects.
#[derive(Clone, Debug)]
pub struct Response {
    /// The address the answer came from.
    pub final_url: WebUrl,
    /// The `Content-Type` header, as sent.
    pub content_type: Option<String>,
    /// The body, expanded when it was compressed, and at most the byte
    /// limit of the request.
    pub body: Vec<u8>,
    /// The expanded body was longer than the limit, and only its start
    /// was read.
    pub over_limit: bool,
}

/// Why a request got no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchError {
    /// No connection could be made, or no secure one: the server is down,
    /// refuses it, or its certificate is not trusted.
    Connect,
    /// The connection failed some other way, or the server's answer could
    /// not be read.
    Network,
    /// The server answered with an error status.
    Status(u16),
    /// More than [`MAX_REDIRECTS`] redirects, or one to an address that
    /// is not `http` or `https`.
    Redirect,
    /// The deadline passed.
    TimedOut,
}

/// Fetches by GET. Captures and update checks go through this, so that
/// tests can stand in for the network.
pub trait Fetch {
    /// The body at `url`, following redirects, reading at most `limit`
    /// bytes of it, and giving up at `deadline`.
    fn get(&self, url: &WebUrl, limit: u64, deadline: Instant) -> Result<Response, FetchError>;

    /// The time by this fetcher's clock, which a capture's deadline is set
    /// and checked by.
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// The real network: no cookies are kept or sent, no referrer is
/// sent, and the only identification is `User-Agent: Ruqoku/<version>`.
/// Redirects are followed here rather than by the HTTP library, so that
/// each one is checked and counted the same way.
pub struct HttpFetch {
    agent: ureq::Agent,
}

impl Default for HttpFetch {
    fn default() -> Self {
        HttpFetch::with(ureq::AgentBuilder::new())
    }
}

impl HttpFetch {
    pub fn new() -> HttpFetch {
        HttpFetch::default()
    }

    /// `builder` has no cookie store: the library is built without one.
    fn with(builder: ureq::AgentBuilder) -> HttpFetch {
        HttpFetch { agent: builder.redirects(0).timeout_connect(CONNECT_TIME).build() }
    }

    fn request(&self, url: &WebUrl, deadline: Instant) -> ureq::Request {
        self.agent
            .request_url("GET", url.url())
            .set("User-Agent", &user_agent())
            .timeout(deadline.saturating_duration_since(Instant::now()))
    }
}

/// What Ruqoku calls itself on the network, and nothing more.
pub fn user_agent() -> String {
    format!("Ruqoku/{}", env!("CARGO_PKG_VERSION"))
}

impl Fetch for HttpFetch {
    fn get(&self, url: &WebUrl, limit: u64, deadline: Instant) -> Result<Response, FetchError> {
        let failed = |e: FetchError| if Instant::now() >= deadline { FetchError::TimedOut } else { e };
        let mut url = url.clone();
        for _ in 0..=MAX_REDIRECTS {
            if Instant::now() >= deadline {
                return Err(FetchError::TimedOut);
            }
            let resp = match self.request(&url, deadline).call() {
                Ok(r) => r,
                Err(ureq::Error::Status(status, _)) => return Err(FetchError::Status(status)),
                Err(ureq::Error::Transport(t)) => {
                    // The error's own text names the address, so only its kind is logged.
                    tracing::debug!(kind = %t.kind(), "a request failed");
                    return Err(failed(match t.kind() {
                        ureq::ErrorKind::ConnectionFailed => FetchError::Connect,
                        _ => FetchError::Network,
                    }));
                }
            };
            if (300..400).contains(&resp.status())
                && let Some(location) = resp.header("location")
            {
                url = url.url().join(location).ok().and_then(WebUrl::from_url).ok_or(FetchError::Redirect)?;
                continue;
            }
            let content_type = resp.header("content-type").map(str::to_string);
            let mut body = Vec::new();
            resp.into_reader()
                .take(limit.saturating_add(1))
                .read_to_end(&mut body)
                .map_err(|_| failed(FetchError::Network))?;
            let over_limit = body.len() as u64 > limit;
            body.truncate(limit as usize);
            return Ok(Response { final_url: url, content_type, body, over_limit });
        }
        Err(FetchError::Redirect)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    /// What the fake server saw of each request: its address and headers.
    type Seen = Arc<Mutex<Vec<(String, Vec<(String, String)>)>>>;

    /// An [`HttpFetch`] whose requests never leave the process: `answer`
    /// gives the raw HTTP response to each address.
    fn offline(answer: impl Fn(&str) -> String + Send + Sync + 'static) -> (HttpFetch, Seen) {
        let seen: Seen = Arc::default();
        let log = seen.clone();
        let builder = ureq::AgentBuilder::new().middleware(move |req: ureq::Request, _next: ureq::MiddlewareNext| {
            let headers =
                req.header_names().into_iter().map(|n| (n.clone(), req.header(&n).unwrap().to_string())).collect();
            log.lock().unwrap().push((req.url().to_string(), headers));
            answer(req.url()).parse::<ureq::Response>()
        });
        (HttpFetch::with(builder), seen)
    }

    fn redirect(to: &str) -> String {
        format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nSet-Cookie: id=1\r\n\r\n")
    }

    fn ok(body: &str) -> String {
        format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{body}")
    }

    fn later() -> Instant {
        Instant::now() + Duration::from_secs(30)
    }

    fn url(s: &str) -> WebUrl {
        WebUrl::parse(s).unwrap()
    }

    #[test]
    fn requests_carry_only_the_user_agent() {
        let (fetch, seen) = offline(|u| if u.ends_with("/a") { redirect("/b") } else { ok("<p>x</p>") });
        let r = fetch.get(&url("https://example.com/a"), 1000, later()).unwrap();
        assert_eq!(r.final_url.as_str(), "https://example.com/b");
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        let ua = format!("Ruqoku/{}", env!("CARGO_PKG_VERSION"));
        let want = [("user-agent".to_string(), ua), ("accept-encoding".to_string(), "gzip".to_string())];
        for (_, headers) in seen.iter() {
            assert_eq!(headers, &want, "no cookie, referrer or anything else");
        }
    }

    #[test]
    fn five_redirects_are_followed_and_a_sixth_is_refused() {
        let hop = |u: &str| u.rsplit('/').next().unwrap().parse::<usize>().unwrap();
        let (fetch, seen) =
            offline(move |u| if hop(u) < 5 { redirect(&format!("/{}", hop(u) + 1)) } else { ok("end") });
        let r = fetch.get(&url("https://example.com/0"), 1000, later()).unwrap();
        assert_eq!((r.final_url.as_str(), r.body.as_slice()), ("https://example.com/5", b"end".as_slice()));
        assert_eq!(seen.lock().unwrap().len(), 6);

        let (fetch, seen) = offline(move |u| redirect(&format!("/{}", hop(u) + 1)));
        assert_eq!(fetch.get(&url("https://example.com/0"), 1000, later()).err(), Some(FetchError::Redirect));
        assert_eq!(seen.lock().unwrap().len(), 6, "the sixth redirect is not followed");
    }

    #[test]
    fn a_redirect_off_the_web_is_refused() {
        for to in ["file:///etc/passwd", "ftp://example.com/", "https://user:pw@example.com/"] {
            let to = to.to_string();
            let (fetch, seen) = offline(move |_| redirect(&to));
            assert_eq!(fetch.get(&url("https://example.com/"), 1000, later()).err(), Some(FetchError::Redirect));
            assert_eq!(seen.lock().unwrap().len(), 1);
        }
    }

    #[test]
    fn a_body_is_read_up_to_the_limit() {
        let (fetch, _) = offline(|_| ok("0123456789"));
        let r = fetch.get(&url("https://example.com/"), 4, later()).unwrap();
        assert_eq!((r.body.as_slice(), r.over_limit), (b"0123".as_slice(), true));
        let r = fetch.get(&url("https://example.com/"), 10, later()).unwrap();
        assert_eq!((r.body.as_slice(), r.over_limit), (b"0123456789".as_slice(), false));
        assert_eq!(r.content_type.as_deref(), Some("text/html; charset=utf-8"));
    }

    #[test]
    fn an_error_status_and_a_passed_deadline_are_told_apart() {
        let (fetch, seen) = offline(|_| "HTTP/1.1 404 Not Found\r\n\r\n".to_string());
        assert_eq!(fetch.get(&url("https://example.com/"), 10, later()).err(), Some(FetchError::Status(404)));
        assert_eq!(fetch.get(&url("https://example.com/"), 10, Instant::now()).err(), Some(FetchError::TimedOut));
        assert_eq!(seen.lock().unwrap().len(), 1, "nothing is requested after the deadline");
    }
}
