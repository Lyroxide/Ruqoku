//! The check for a newer release in Settings ▸ General ▸ About. It runs
//! only when the writer presses its button. Its state is a global, so a
//! check still running when Settings closes is found finished when it
//! opens again.

use gpui_kit::{App, Global};

use ruqoku_core::timestamp::Timestamp;
use ruqoku_core::updates::{self, Outcome, Release, UpdateError};

#[derive(Clone, Debug, Default, PartialEq)]
pub enum UpdateCheck {
    /// Not asked yet since launch.
    #[default]
    Idle,
    Checking,
    /// No release is newer, as of `at`.
    Latest { at: Timestamp },
    Available(Release),
    Failed(UpdateError),
}

impl Global for UpdateCheck {}

pub fn state(cx: &App) -> UpdateCheck {
    cx.try_global::<UpdateCheck>().cloned().unwrap_or_default()
}

/// Asks GitHub, away from the UI thread, unless a check is running.
pub fn check(cx: &mut App) {
    if state(cx) == UpdateCheck::Checking {
        return;
    }
    cx.set_global(UpdateCheck::Checking);
    let fetch = crate::project::network(cx);
    let task = cx.background_executor().spawn(async move { updates::check(&*fetch, env!("CARGO_PKG_VERSION")) });
    cx.spawn(async move |cx| {
        let found = match task.await {
            Ok(Outcome::Latest) => UpdateCheck::Latest { at: Timestamp::now() },
            Ok(Outcome::Newer(release)) => UpdateCheck::Available(release),
            Err(e) => UpdateCheck::Failed(e),
        };
        cx.update(|cx| cx.set_global(found));
    })
    .detach();
}
