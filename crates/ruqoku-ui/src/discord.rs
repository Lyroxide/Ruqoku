//! Share one manuscript at a time, only while a project is open. Sampling
//! the existing count keeps all Discord work out of the typing path.

use std::time::{Duration, Instant};

use async_channel::Sender;
use gpui_kit::{App, AppContext, Entity, Global, Task, WeakEntity};
use ruqoku_core::discord::{Activity, Client, Error};
use ruqoku_core::i18n::Lang;
use ruqoku_editor::{EditorConfig, Translate};

use crate::project::ProjectModel;

const INTERVAL: Duration = Duration::from_secs(5);
const MAX_RETRY: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    Waiting,
    Shared,
    Rejected,
}

impl Global for Status {}

/// The preview and the actual activity use the same count and privacy settings.
pub(crate) fn activity(model: &mut ProjectModel, cx: &App) -> Option<Activity> {
    let count = model.manuscript_count(cx)?;
    let m = model.project().manifest();
    let title = cx.global::<EditorConfig>().settings().discord_project_title.then_some(m.title.as_str());
    Some(Activity::writing(cx.lang(), title, count, m.targets.manuscript))
}

#[derive(Default)]
pub(crate) struct Discord {
    sender: Option<Sender<Option<Activity>>>,
    watching: Option<(WeakEntity<ProjectModel>, Lang, bool)>,
    sampler: Option<Task<()>>,
}

impl Discord {
    /// Called on project and settings changes. Stopping and privacy changes
    /// take effect immediately, without waiting for the next sample.
    pub(crate) fn follow(&mut self, project: Option<&Entity<ProjectModel>>, cx: &mut App) {
        let settings = cx.global::<EditorConfig>().settings();
        let next = project
            .filter(|_| settings.discord_presence)
            .map(|p| (p.downgrade(), cx.lang(), settings.discord_project_title));
        if self.watching == next {
            return;
        }
        self.sampler = None;
        self.watching = next.clone();
        let Some((project, ..)) = next else {
            if let Some(sender) = &self.sender {
                let _ = sender.force_send(None);
            }
            return;
        };
        let sender = self.sender.get_or_insert_with(|| worker(cx)).clone();
        cx.set_global(Status::Waiting);
        self.sampler = Some(cx.spawn(async move |cx| {
            loop {
                let Ok(snapshot) = project.update(cx, |p, cx| activity(p, cx)) else {
                    let _ = sender.force_send(None);
                    return;
                };
                if sender.force_send(snapshot).is_err() {
                    return;
                }
                cx.background_executor().timer(INTERVAL).await;
            }
        }));
    }
}

/// A single writer serialises changes and clears across project switches.
/// Only the newest request matters if Discord is slow to answer.
fn worker(cx: &mut App) -> Sender<Option<Activity>> {
    let (send, receive) = async_channel::bounded::<Option<Activity>>(1);
    let (report, statuses) = async_channel::bounded(1);
    let mut task = cx.background_spawn(async move {
        let mut client = Client::default();
        let mut retry: Option<(Instant, Duration)> = None;
        while let Ok(next) = receive.recv().await {
            // Back off while Discord is absent or rejecting requests. A
            // clear always goes through and resets the delay.
            if next.is_some() && retry.is_some_and(|(at, _)| at > Instant::now()) {
                continue;
            }
            let superseded = || !receive.is_empty() || receive.is_closed();
            let result = client.update(next.as_ref(), superseded);
            retry = result.err().map(|_| {
                let delay = retry.map_or(INTERVAL, |(_, last)| (last * 2).min(MAX_RETRY));
                (Instant::now() + delay, delay)
            });
            if next.is_some() && !superseded() {
                let status = match result {
                    Ok(()) => Status::Shared,
                    Err(Error::Unavailable) => Status::Waiting,
                    Err(Error::Rejected) => Status::Rejected,
                };
                let _ = report.force_send(status);
            }
        }
    });
    cx.spawn(async move |cx| {
        while let Ok(status) = statuses.recv().await {
            cx.update(|cx| {
                if cx.try_global::<Status>() != Some(&status) {
                    cx.set_global(status);
                }
            });
        }
    })
    .detach();
    let quit = send.clone();
    cx.on_app_quit(move |cx| {
        // GPUI no longer drives foreground tasks at shutdown. Give only
        // the socket worker a moment to clear, even if Discord is hung.
        let _ = quit.force_send(None);
        quit.close();
        let _ = cx.foreground_executor().block_with_timeout(Duration::from_millis(100), &mut task);
        async {}
    })
    .detach();
    send
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruqoku_core::notation;
    use ruqoku_core::project::{ItemKind, Place, Project, Template, WritingMode};
    use ruqoku_core::settings::AppSettings;
    use ruqoku_text::FontRegistry;
    use std::num::NonZeroUsize;

    #[gpui_kit::test]
    fn discord_samples_the_open_manuscript_and_honours_privacy_changes_immediately(cx: &mut gpui_kit::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let root = Project::create(dir.path(), "鷺坂の白地図", Template::Blank, WritingMode::Horizontal, Lang::En).unwrap();
        let mut project = Project::open_unlocked(&root, Lang::En).unwrap();
        let ms = project.manifest().manuscript.clone();
        let episode = project.create_item(ItemKind::Text, "Private chapter", Place::LastIn(ms)).unwrap();
        project.save_text(&episode, notation::read_document("｜鷺坂《さぎさか》 町"), Vec::new());
        project.queue().flush(Duration::from_secs(5)).unwrap();
        let project = cx.update(|cx| {
            let settings = AppSettings { language: Some(Lang::En), ..Default::default() };
            cx.set_global(EditorConfig::new(settings, FontRegistry::bundled().unwrap().into()));
            cx.new(|cx| ProjectModel::new(project, cx))
        });
        cx.run_until_parked();

        // Observe requests in place of the user's Discord client.
        let (send, requests) = async_channel::bounded(1);
        let mut discord = Discord { sender: Some(send), ..Default::default() };
        let share = |discord: &mut Discord, cx: &mut gpui_kit::TestAppContext, enabled, title| {
            cx.update(|cx| {
                cx.global_mut::<EditorConfig>().update_settings(|s| {
                    s.discord_presence = enabled;
                    s.discord_project_title = title;
                });
                discord.follow(Some(&project), cx);
            });
            cx.run_until_parked();
        };
        share(&mut discord, cx, false, true);
        assert!(requests.is_empty());
        share(&mut discord, cx, true, false);
        let first = requests.try_recv().unwrap().unwrap();
        assert_eq!(first.details, "Writing a story");
        assert_eq!(first.state, "3 chars");
        share(&mut discord, cx, true, true);
        assert_eq!(requests.try_recv().unwrap().unwrap().details, "Writing “鷺坂の白地図”");
        share(&mut discord, cx, true, false);
        assert_eq!(requests.try_recv().unwrap().unwrap().details, "Writing a story");

        project.update(cx, |p, cx| {
            p.command(cx, |p| p.move_to_trash(&[episode])).unwrap();
            p.update_targets(cx, |targets| targets.manuscript = NonZeroUsize::new(12));
        });
        assert!(requests.is_empty(), "changes are batched, not sent on every edit");
        cx.executor().advance_clock(INTERVAL);
        cx.run_until_parked();
        assert_eq!(requests.try_recv().unwrap().unwrap().state, "0 / 12 chars  ●────────");

        share(&mut discord, cx, false, false);
        assert!(requests.try_recv().unwrap().is_none());
        cx.executor().advance_clock(INTERVAL);
        cx.run_until_parked();
        assert!(requests.is_empty(), "the old sampler stopped");
        share(&mut discord, cx, true, false);
        cx.update(|cx| discord.follow(None, cx));
        assert!(requests.try_recv().unwrap().is_none(), "closing replaces any pending status with a clear");
    }
}
