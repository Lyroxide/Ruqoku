//! Checking GitHub for a newer release of Ruqoku. It runs only when the
//! writer asks for it, as one request through [`Fetch`], and sends nothing
//! but what every request sends.

use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use serde::Deserialize;

use crate::web::{Fetch, FetchError, WebUrl};

/// Where Ruqoku's source lives, on GitHub.
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// The most of GitHub's answer that is read.
const LIMIT: u64 = 1024 * 1024;

/// How long a check may take.
const DEADLINE: Duration = Duration::from_secs(15);

/// The page listing every release.
pub fn releases_url() -> String {
    format!("{REPOSITORY}/releases")
}

/// The page listing everyone who contributed.
pub fn contributors_url() -> String {
    format!("{REPOSITORY}/graphs/contributors")
}

/// GitHub's answer naming the latest published release, which leaves out
/// drafts and pre-releases.
fn latest_url() -> String {
    let path = REPOSITORY.trim_start_matches("https://github.com/").trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    format!("https://api.github.com/repos/{path}/releases/latest")
}

/// A release's number, `major.minor.patch`, ordered as numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl FromStr for Version {
    type Err = UpdateError;

    /// `0.2.0` or `v0.2.0`; anything else, such as a pre-release's
    /// `0.2.0-beta`, is refused.
    fn from_str(s: &str) -> Result<Version, UpdateError> {
        let s = s.strip_prefix('v').unwrap_or(s);
        let mut parts = s.split('.').map(|p| {
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            p.parse::<u64>().ok()
        });
        match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some(Some(major)), Some(Some(minor)), Some(Some(patch)), None) => Ok(Version { major, minor, patch }),
            _ => Err(UpdateError::Malformed),
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// A published release: its number and its page on GitHub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub url: String,
}

/// What a check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// No release is newer than this one.
    Latest,
    Newer(Release),
}

/// Why a check found nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum UpdateError {
    /// GitHub found no release: it answered 404.
    #[error("no release found")]
    NoRelease,
    /// GitHub could not be reached, or answered with an error.
    #[error("GitHub could not be reached")]
    Network(FetchError),
    /// The answer was not a release Ruqoku can read.
    #[error("GitHub's answer could not be read")]
    Malformed,
}

#[derive(Deserialize)]
struct Latest {
    tag_name: String,
    html_url: String,
}

/// The release in GitHub's answer for the latest one. Its page has to be
/// one of the repository's own releases, as it is opened in a browser.
pub fn parse_latest(body: &[u8]) -> Result<Release, UpdateError> {
    let latest: Latest = serde_json::from_slice(body).map_err(|_| UpdateError::Malformed)?;
    let version = latest.tag_name.parse()?;
    if !latest.html_url.starts_with(&format!("{}/", releases_url())) {
        return Err(UpdateError::Malformed);
    }
    Ok(Release { version, url: latest.html_url })
}

/// Asks GitHub for the latest release, and whether it is newer than
/// `current`, this build's version.
pub fn check(fetch: &dyn Fetch, current: &str) -> Result<Outcome, UpdateError> {
    let current: Version = current.parse()?;
    let url = WebUrl::parse(&latest_url()).ok_or(UpdateError::Malformed)?;
    let answer = fetch.get(&url, LIMIT, fetch.now() + DEADLINE).map_err(|e| match e {
        FetchError::Status(404) => UpdateError::NoRelease,
        e => UpdateError::Network(e),
    })?;
    if answer.over_limit {
        return Err(UpdateError::Malformed);
    }
    let release = parse_latest(&answer.body)?;
    Ok(if release.version > current { Outcome::Newer(release) } else { Outcome::Latest })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::Instant;

    use super::*;
    use crate::web::Response;

    /// GitHub in memory: one answer to every request, and a note of each.
    struct Fake {
        answer: Result<Vec<u8>, FetchError>,
        asked: RefCell<Vec<(String, u64, Duration)>>,
        clock: Instant,
    }

    impl Fake {
        fn answering(answer: Result<Vec<u8>, FetchError>) -> Fake {
            Fake { answer, asked: RefCell::default(), clock: Instant::now() }
        }

        fn release(tag: &str) -> Fake {
            let body = format!(
                r#"{{"tag_name": "{tag}", "html_url": "{}/tag/{tag}", "name": "Ruqoku {tag}", "draft": false}}"#,
                releases_url()
            );
            Fake::answering(Ok(body.into_bytes()))
        }
    }

    impl Fetch for Fake {
        fn get(&self, url: &WebUrl, limit: u64, deadline: Instant) -> Result<Response, FetchError> {
            self.asked.borrow_mut().push((url.as_str().to_string(), limit, deadline - self.clock));
            let body = self.answer.clone()?;
            Ok(Response { final_url: url.clone(), content_type: Some("application/json".into()), body, over_limit: false })
        }

        fn now(&self) -> Instant {
            self.clock
        }
    }

    fn v(s: &str) -> Version {
        s.parse().unwrap()
    }

    #[test]
    fn versions_read_with_or_without_a_v_and_order_as_numbers() {
        assert_eq!(v("v0.2.0"), Version { major: 0, minor: 2, patch: 0 });
        assert_eq!(v("0.2.0"), v("v0.2.0"));
        assert!(v("0.10.0") > v("0.9.9"));
        assert!(v("1.0.0") > v("0.99.99"));
        assert!(v("0.1.1") > v("0.1.0"));
        assert_eq!(v("v1.2.3").to_string(), "1.2.3");
        for bad in ["", "0.2", "0.2.0.1", "v", "x.y.z", "0.2.0-beta", "0..1", " 0.2.0", "+1.2.3", "V0.2.0"] {
            assert_eq!(bad.parse::<Version>(), Err(UpdateError::Malformed), "{bad:?}");
        }
    }

    #[test]
    fn a_newer_release_is_offered_with_its_page() {
        let fake = Fake::release("v0.2.0");
        let found = check(&fake, "0.1.0").unwrap();
        let url = format!("{}/tag/v0.2.0", releases_url());
        assert_eq!(found, Outcome::Newer(Release { version: v("0.2.0"), url }));
        let asked = fake.asked.borrow();
        let api = latest_url();
        assert_eq!(asked.as_slice(), [(api.clone(), 1024 * 1024, Duration::from_secs(15))], "one request");
        assert!(api.starts_with("https://api.github.com/repos/") && api.ends_with("/releases/latest"), "{api}");
        assert!(!api.contains("github.com/https"), "{api}");
    }

    #[test]
    fn the_same_or_an_older_release_is_the_latest() {
        assert_eq!(check(&Fake::release("v0.1.0"), "0.1.0"), Ok(Outcome::Latest));
        assert_eq!(check(&Fake::release("0.0.9"), "0.1.0"), Ok(Outcome::Latest));
    }

    /// GitHub's answer for a published release carries much more than the
    /// two fields read, which are taken from among the rest.
    #[test]
    fn githubs_whole_answer_for_this_version_is_the_latest() {
        let body = format!(
            r#"{{
  "url": "https://api.github.com/repos/Lyroxide/Ruqoku/releases/270000000",
  "assets_url": "https://api.github.com/repos/Lyroxide/Ruqoku/releases/270000000/assets",
  "upload_url": "https://uploads.github.com/repos/Lyroxide/Ruqoku/releases/270000000/assets{{?name,label}}",
  "html_url": "{releases}/tag/v0.1.0",
  "id": 270000000,
  "author": {{"login": "Lyroxide", "id": 1, "type": "User", "site_admin": false}},
  "node_id": "RE_kwDOExample",
  "tag_name": "v0.1.0",
  "target_commitish": "main",
  "name": "Ruqoku 0.1.0",
  "draft": false,
  "immutable": false,
  "prerelease": false,
  "created_at": "2026-12-12T10:00:00Z",
  "updated_at": "2026-12-12T10:05:00Z",
  "published_at": "2026-12-12T10:05:00Z",
  "assets": [],
  "tarball_url": "https://api.github.com/repos/Lyroxide/Ruqoku/tarball/v0.1.0",
  "zipball_url": "https://api.github.com/repos/Lyroxide/Ruqoku/zipball/v0.1.0",
  "body": "The first release."
}}"#,
            releases = releases_url()
        );
        let release = parse_latest(body.as_bytes()).unwrap();
        assert_eq!(release, Release { version: v("0.1.0"), url: format!("{}/tag/v0.1.0", releases_url()) });
        assert_eq!(check(&Fake::answering(Ok(body.into_bytes())), "0.1.0"), Ok(Outcome::Latest));
    }

    #[test]
    fn no_release_found_is_told_apart_from_a_failure() {
        assert_eq!(check(&Fake::answering(Err(FetchError::Status(404))), "0.1.0"), Err(UpdateError::NoRelease));
        for e in [FetchError::Connect, FetchError::TimedOut, FetchError::Status(403), FetchError::Network] {
            assert_eq!(check(&Fake::answering(Err(e)), "0.1.0"), Err(UpdateError::Network(e)));
        }
    }

    #[test]
    fn an_answer_that_is_not_a_release_is_refused() {
        let releases = releases_url();
        for body in [
            "not json".to_string(),
            r#"{"message": "API rate limit exceeded"}"#.to_string(),
            format!(r#"{{"tag_name": "nightly", "html_url": "{releases}/tag/nightly"}}"#),
            r#"{"tag_name": "v9.0.0", "html_url": "https://example.com/ruqoku"}"#.to_string(),
        ] {
            let fake = Fake::answering(Ok(body.clone().into_bytes()));
            assert_eq!(check(&fake, "0.1.0"), Err(UpdateError::Malformed), "{body}");
        }
    }
}
