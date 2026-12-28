use gpui_kit::{PromptButton, PromptLevel};
use ruqoku_core::project::backup::{BackupSettings, Schedule};

use super::*;
use crate::widgets::Named;

impl SettingsPage {
    fn choose_backup_folder(&mut self, schedule: Schedule, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, project)) = self.active_project() else { return };
        let source = project.read(cx).backups.clone();
        let prompt = Some(cx.t("backup.choose").into());
        let rx = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt });
        cx.spawn_in(window, async move |this, cx| {
            let Some(mut paths) = crate::widgets::file_choice(rx.await, cx) else { return };
            let Some(path) = paths.pop() else { return };
            let key = source.key().to_owned();
            let checked = cx.background_spawn(async move { source.check_folder(&path) }).await;
            let _ = this.update_in(cx, |page, window, cx| match checked {
                Ok(folder) => page.set(cx, |s| {
                    if let Some(current) = s.backups.get_mut(&key) {
                        current.folder = folder;
                    } else {
                        s.backups.insert(key, BackupSettings { folder, schedule, keep: BackupSettings::DEFAULT_KEEP });
                    }
                }),
                Err(error) => {
                    let ok = PromptButton::ok(cx.t("common.ok"));
                    drop(window.prompt(PromptLevel::Warning, &error.message(cx.lang()), None, &[ok], cx));
                }
            });
        })
        .detach();
    }

    pub(super) fn backup_group(&self, c: &Chrome, settings: &AppSettings, cx: &mut Context<Self>) -> Option<Group> {
        let (_, project) = self.active_project()?;
        let source = &project.read(cx).backups;
        let key = source.key().to_owned();
        let config = settings.backups.get(&key);
        let schedule = config.map_or(Schedule::Off, |b| b.schedule);
        let folder = config.map(|b| source.directory(&b.folder).display().to_string());
        let lang = cx.lang();
        let options = [
            (Schedule::Off, lang.t("backup.off"), true),
            (Schedule::OnClose, lang.t("backup.on_close"), true),
            (Schedule::Daily, lang.t("backup.daily"), true),
        ];
        let configured = config.is_some();
        let schedule_key = key.clone();
        let choose = move |page: &mut Self, next, window: &mut Window, cx: &mut Context<Self>| {
            if configured {
                page.set(cx, |s| {
                    if let Some(b) = s.backups.get_mut(&schedule_key) {
                        b.schedule = next;
                    }
                });
            } else if next != Schedule::Off {
                page.choose_backup_folder(next, window, cx);
            }
        };
        let choices = widgets::choices("backup-schedule", options, schedule, cx, choose);
        let button = widgets::button("backup-folder")
            .debug_selector(|| "backup-folder".into())
            .named(lang.t("backup.choose"))
            .on_click(cx.listener(move |page, _, w, cx| page.choose_backup_folder(schedule, w, cx)));
        let hint = folder.map(|path| {
            let label = div().truncate().ui_small().text_color(c.muted).child(path.clone());
            widgets::tip("backup-path", label, path).into_any_element()
        });
        let mut entries = vec![
            Entry {
                terms: terms_of(&["backup.schedule", "backup.on_close", "backup.daily"]),
                element: Self::named_row("backup-schedule", lang.t("backup.schedule"), choices),
            },
            Entry {
                terms: terms_of(&["backup.folder", "backup.choose"]),
                element: Self::row_full("backup-folder", lang.t("backup.folder"), hint, button, None),
            },
        ];
        if let Some(b) = config {
            let reset = key.clone();
            entries.push(Self::stepper_row(
                c,
                "backup.keep",
                "backup-keep",
                i18n::format_int(b.keep as usize),
                b.keep != BackupSettings::DEFAULT_KEEP,
                cx,
                move |s, d| {
                    if let Some(b) = s.backups.get_mut(&key) {
                        b.keep = b.keep.saturating_add_signed(d).clamp(1, BackupSettings::MAX_KEEP);
                    }
                },
                move |s| {
                    if let Some(b) = s.backups.get_mut(&reset) {
                        b.keep = BackupSettings::DEFAULT_KEEP;
                    }
                },
            ));
        }
        Some(Group::titled("backup.title", entries))
    }
}
