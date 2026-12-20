//! Rich Presence through the local Discord desktop client. The only project
//! data the client can see is what goes into an Activity.

use std::num::NonZeroUsize;
use std::time::{Duration, Instant};

use crate::i18n::{Lang, format_int};
use crate::targets::TargetStatus;
use crate::text::graphemes;

mod ipc;

/// The two lines under the app name and the tooltip on the logo.
#[derive(Clone, PartialEq, Eq)]
pub struct Activity {
    pub details: String,
    pub state: String,
    pub tooltip: String,
}

impl Activity {
    pub fn writing(lang: Lang, title: Option<&str>, count: usize, target: Option<NonZeroUsize>) -> Self {
        let details = match title.map(str::trim).filter(|s| !s.is_empty()) {
            Some(title) => writing_title(lang, title),
            None => lang.t("discord.writing"),
        };
        let Some(goal) = target.map(NonZeroUsize::get) else {
            let state = lang.format_chars(count);
            return Self { details, tooltip: state.clone(), state };
        };

        // Discord's timestamps would keep moving while the writer was away.
        // Put the playhead in the text instead, and the exact percentage on hover.
        let percent = TargetStatus::progress(count, goal, None).percent();
        let counts = format!("{} / {}", format_int(count), lang.format_chars(goal));
        const TRACK: usize = 8;
        let filled = (count.min(goal) as u128 * TRACK as u128 / goal as u128) as usize;
        let bar = format!("{}●{}", "━".repeat(filled), "─".repeat(TRACK - filled));
        Self { details, state: format!("{counts}  {bar}"), tooltip: format!("{counts} ({percent}%)") }
    }
}

/// Keep the translated sentence within Discord's 128 UTF-16 units without
/// splitting a kana from its combining mark or losing the closing quote.
fn writing_title(lang: Lang, title: &str) -> String {
    let title = title.replace(|c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'), " ");
    let mut room =
        128usize.saturating_sub(lang.t_args("discord.writing_title", &[("title", "")]).encode_utf16().count());
    for (start, cluster) in graphemes(&title) {
        let len = cluster.encode_utf16().count();
        if len > room || (len == room && start + cluster.len() < title.len()) {
            let short = format!("{}…", title[..start].trim_end());
            return lang.t_args("discord.writing_title", &[("title", &short)]);
        }
        room -= len;
    }
    lang.t_args("discord.writing_title", &[("title", &title)])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Unavailable,
    Rejected,
}

/// A single connection, used on a background thread. Do not repeat an
/// unchanged activity, but notice if Discord restarts even between edits.
#[derive(Default)]
pub struct Client {
    connected: Option<Connection>,
}

struct Connection {
    socket: ipc::Socket,
    shown: Activity,
    checked: Instant,
}

impl Client {
    /// A new request can replace this one while Discord is answering the
    /// handshake, in particular when the writer turns sharing off.
    pub fn update(&mut self, next: Option<&Activity>, cancelled: impl Fn() -> bool) -> Result<(), Error> {
        self.update_with(next, cancelled, ipc::Socket::connect)
    }

    fn update_with(
        &mut self,
        next: Option<&Activity>,
        cancelled: impl Fn() -> bool,
        connect: impl FnOnce() -> Result<ipc::Socket, Error>,
    ) -> Result<(), Error> {
        let Some(next) = next else {
            if let Some(mut connection) = self.connected.take() {
                connection.socket.clear();
            }
            return Ok(());
        };
        let mut socket = match self.connected.take() {
            Some(mut connection) if &connection.shown == next => {
                if connection.checked.elapsed() >= Duration::from_secs(15) {
                    connection.socket.ping()?;
                    connection.checked = Instant::now();
                }
                self.connected = Some(connection);
                return Ok(());
            }
            Some(connection) => connection.socket,
            None => connect()?,
        };
        if !cancelled() {
            socket.show(next)?;
            self.connected = Some(Connection { socket, shown: next.clone(), checked: Instant::now() });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manuscript_without_a_goal_shows_only_its_count() {
        let a = Activity::writing(Lang::En, None, 1, None);
        assert_eq!(a.details, "Writing a story");
        assert_eq!(a.state, "1 char");
        let a = Activity::writing(Lang::Ja, Some("鷺坂の白地図"), 12_345, None);
        assert_eq!(a.details, "『鷺坂の白地図』を執筆中");
        assert_eq!(a.state, "12,345字");
    }

    #[test]
    fn progress_stops_at_the_goal_but_the_numbers_do_not() {
        let progress = |count| Activity::writing(Lang::En, None, count, NonZeroUsize::new(10_000));
        assert_eq!(progress(0).state, "0 / 10,000 chars  ●────────");
        assert_eq!(progress(1_250).state, "1,250 / 10,000 chars  ━●───────");
        assert_eq!(progress(2_500).state, "2,500 / 10,000 chars  ━━●──────");
        assert_eq!(progress(9_999).state, "9,999 / 10,000 chars  ━━━━━━━●─");
        assert_eq!(progress(10_000).state, "10,000 / 10,000 chars  ━━━━━━━━●");
        assert_eq!(progress(11_000).state, "11,000 / 10,000 chars  ━━━━━━━━●");
        assert_eq!(progress(11_000).tooltip, "11,000 / 10,000 chars (110%)");
        let a = Activity::writing(Lang::Ja, None, 500, NonZeroUsize::new(1_000));
        assert_eq!(a.state, "500 / 1,000字  ━━━━●────");
    }

    #[test]
    fn titles_are_single_line_and_fit_even_with_non_bmp_and_combining_characters() {
        assert_eq!(writing_title(Lang::En, "A\nB\u{2028}C"), "Writing “A B C”");
        for lang in Lang::ALL {
            let name = "𠮷か\u{3099}".repeat(100);
            let line = writing_title(lang, &name);
            assert!(line.encode_utf16().count() <= 128);
            assert!(line.contains("𠮷…") || line.contains("か\u{3099}…"));
            assert!(!line.contains("か…"));
        }
    }
}
