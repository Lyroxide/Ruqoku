use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::WindowExt;
use gpui_kit::{
    App, AppContext, AssetSource, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement, PathPromptOptions,
    PromptButton, PromptLevel, Render, Styled, Subscription, Window, WindowDecorations, WindowOptions, div, prelude::*,
    px, size,
};

use ruqoku_core::i18n::Lang;
use ruqoku_core::keymap::{Keymap, Overrides};
use ruqoku_core::lock::LockError;
use ruqoku_core::project::backup::Schedule;
use ruqoku_core::project::{LEGACY_MANIFEST, ManifestError, OpenError, Project};
use ruqoku_core::recent::RecentList;
use ruqoku_core::save_queue::{Failure, SaveStatus};
use ruqoku_core::settings::AppSettings;
use ruqoku_core::workspace::{MIN_WINDOW, WorkspaceState};
use ruqoku_editor::{EditorConfig, Translate};
use ruqoku_editor::keymap::{self, ActiveKeymap};
use ruqoku_text::FontRegistry;

use crate::actions::*;
use crate::fonts_ui;
use crate::menus;
use crate::motion;
use crate::placement;
use crate::settings_page::{AppFiles, Category, SettingsEvent, SettingsPage, update_settings};
use crate::start::{StartEvent, StartScreen};
use crate::theme;
use crate::widgets;
use crate::workspace::{Workspace, WorkspaceEvent};

enum Screen {
    Start(Entity<StartScreen>),
    Project(Entity<Workspace>),
}

type Then = Box<dyn FnOnce(&mut RuqokuApp, &mut Window, &mut Context<RuqokuApp>)>;

enum ProjectTask {
    Converting { then: Option<Then> },
    Saving(Then),
    BackingUp,
}

pub struct RuqokuApp {
    screen: Screen,
    discord: crate::discord::Discord,
    settings: Option<Entity<SettingsPage>>,
    guide: Option<Entity<crate::guide::Guide>>,
    focus: FocusHandle,
    discard_ok: bool,
    task: Option<ProjectTask>,
    placed: Option<PathBuf>,
    _subs: Vec<Subscription>,
    screen_subs: Vec<Subscription>,
}

pub fn toggle_language(cx: &mut App) {
    let next = match cx.lang() {
        Lang::En => Lang::Ja,
        Lang::Ja => Lang::En,
    };
    set_language(next, cx);
}

pub(crate) fn set_language(lang: Lang, cx: &mut App) {
    update_settings(cx, |s| s.language = Some(lang));
    menus::install(cx);
}

fn project_to_reopen(recent: &RecentList, cx: &App) -> Option<PathBuf> {
    if !cx.global::<EditorConfig>().settings().reopen_last {
        return None;
    }
    recent.projects.first().filter(|p| RecentList::exists(p)).map(|p| p.path.clone())
}

impl RuqokuApp {
    fn new(reopen: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let start = cx.new(StartScreen::new);
        let mut app = RuqokuApp {
            screen: Screen::Start(start.clone()),
            discord: crate::discord::Discord::default(),
            settings: None,
            guide: None,
            focus: cx.focus_handle(),
            discard_ok: false,
            task: None,
            placed: reopen.as_deref().and_then(Project::resolve),
            _subs: Vec::new(),
            screen_subs: Vec::new(),
        };
        app.watch_start(&start, window, cx);
        app.sync_project(window, cx);
        app._subs.push(cx.observe_window_appearance(window, |_, window, cx| theme::apply(Some(window), cx)));
        app._subs.push(cx.observe_global_in::<EditorConfig>(window, |app, window, cx| app.sync_project(window, cx)));
        app._subs.push(cx.observe_global_in::<fonts_ui::SystemCatalogue>(window, |app, _, cx| {
            app.flush_font_notices(cx);
        }));
        if let Some(p) = reopen {
            app.open_path(&p, false, window, cx);
        }
        app
    }

    fn flush_font_notices(&self, cx: &mut Context<Self>) {
        let Some(ws) = self.workspace().cloned() else { return };
        let items = fonts_ui::drain_font_notices(cx);
        if items.is_empty() {
            return;
        }
        let notices = ws.read(cx).notices().clone();
        notices.update(cx, |n, cx| {
            for (msg, is_error) in items {
                if is_error {
                    n.error(msg, cx);
                } else {
                    n.text(msg, cx);
                }
            }
        });
    }

    fn sync_project(&mut self, window: &mut Window, cx: &mut App) {
        let name = cx.t("app.name");
        let (title, project) = match &self.screen {
            Screen::Start(_) => (name, None),
            Screen::Project(ws) => {
                let ws = ws.read(cx);
                (format!("{} — {name}", ws.title(cx)), Some(ws.project().clone()))
            }
        };
        self.discord.follow(project.as_ref(), cx);
        if window.window_title() != title {
            window.set_window_title(&title);
        }
    }

    fn watch_start(&mut self, start: &Entity<StartScreen>, window: &mut Window, cx: &mut Context<Self>) {
        start.update(cx, |s, cx| s.restore_focus(window, cx));
        self.screen_subs.clear();
        self.screen_subs.push(cx.subscribe_in(
            start,
            window,
            |this: &mut Self, _, ev: &StartEvent, window, cx| match ev {
                StartEvent::Created(p) => {
                    this.open_path(p, false, window, cx);
                    // Only the first open of a template selects its first
                    // page. Reopening a project must preserve empty panes.
                    if let Some(ws) = this.workspace() {
                        let project = ws.read(cx).project().read(cx).project();
                        if let Some(id) = project.manuscript_documents().first() {
                            ws.update(cx, |w, cx| w.open_in(0, id, true, window, cx));
                        }
                    }
                }
                StartEvent::Open(p) => this.open_path(p, false, window, cx),
                StartEvent::OpenDialog => this.open_project(&OpenProject, window, cx),
            },
        ));
    }

    fn watch_project(&mut self, ws: &Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) {
        self.screen_subs.clear();
        self.screen_subs.push(cx.subscribe_in(
            ws,
            window,
            |this: &mut Self, ws, ev: &WorkspaceEvent, window, cx| match ev {
                WorkspaceEvent::OpenSettings => this.open_settings(&OpenSettings, window, cx),
                WorkspaceEvent::OpenTargets => this.open_settings_at(Some(Category::Targets), window, cx),
                WorkspaceEvent::OpenFocusPresets => this.open_settings_at(Some(Category::Focus), window, cx),
                WorkspaceEvent::BackupDue => {
                    if this.task.is_none() {
                        let model = ws.read(cx).project().clone();
                        model.update(cx, |p, cx| p.start_daily_backup(cx));
                    }
                }
                WorkspaceEvent::Close => this.close_project(&CloseProject, window, cx),
            },
        ));
    }

    fn workspace(&self) -> Option<&Entity<Workspace>> {
        match &self.screen {
            Screen::Project(w) => Some(w),
            _ => None,
        }
    }

    fn open_project(&mut self, _: &OpenProject, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = Some(cx.t("start.open").into());
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: true, multiple: false, prompt });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut v))) = rx.await
                && let Some(p) = v.pop()
            {
                let _ = this.update_in(cx, |app: &mut RuqokuApp, window, cx| app.open_path(&p, false, window, cx));
            }
        })
        .detach();
    }

    fn open_path(&mut self, path: &Path, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        let lang = cx.lang();
        let Some(root) = Project::resolve(path) else {
            self.show_message(PromptLevel::Warning, lang.t("open.not_a_project"), None, window, cx);
            return;
        };
        if self.workspace().is_some() || matches!(self.task, Some(ProjectTask::Converting { .. })) {
            if self.workspace().is_some_and(|ws| ws.read(cx).root(cx) == root) {
                return;
            }
            self.flush_then(
                move |app, window, cx| {
                    app.show_start(window, cx);
                    app.open_path(&root, force, window, cx);
                },
                window,
                cx,
            );
            return;
        }
        if root.join(LEGACY_MANIFEST).is_file() {
            // Backing up and verifying a large project can take much longer
            // than an ordinary open. Keep the window responsive throughout.
            self.task = Some(ProjectTask::Converting { then: None });
            self.focus.focus(window, cx);
            cx.notify();
            let open = cx.background_spawn(async move {
                let project = Project::open(&root, force, lang);
                (root, project)
            });
            cx.spawn_in(window, async move |this, cx| {
                let (root, project) = open.await;
                let _ = this.update_in(cx, |app, window, cx| {
                    let Some(ProjectTask::Converting { then }) = app.task.take() else { return };
                    cx.notify();
                    if let Some(then) = then {
                        drop(project);
                        then(app, window, cx);
                    } else {
                        if project.is_err() {
                            app.restore_focus(window, cx);
                        }
                        app.finish_open(root, project, window, cx);
                    }
                });
            })
            .detach();
            return;
        }
        let project = Project::open(&root, force, lang);
        self.finish_open(root, project, window, cx);
    }

    fn finish_open(
        &mut self,
        root: PathBuf,
        project: Result<Project, OpenError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lang = cx.lang();
        match project {
            Ok(project) => {
                let title = project.manifest().title.clone();
                let ws = cx.new(|cx| Workspace::new(project, window, cx));
                if self.placed.take().as_ref() != Some(&root)
                    && let Some(s) = ws.read(cx).window_state()
                {
                    placement::restore_size(s, window, cx);
                }
                let chars = ws.update(cx, |w, cx| w.manuscript_chars(cx));
                let mut recent = RecentList::load();
                recent.touch(&root, &title, chars);
                menus::set_recent(&recent, cx);
                cx.background_spawn(async move {
                    let _ = recent.save();
                })
                .detach();
                self.watch_project(&ws, window, cx);
                self.screen = Screen::Project(ws);
                self.guide = None;
                self.settings = None;
                self.sync_project(window, cx);
                self.flush_font_notices(cx);
                cx.notify();
            }
            Err(OpenError::Locked(LockError::OtherHost(info))) => {
                let msg = lang.t_args(
                    "open.locked_other",
                    &[("host", &info.host), ("time", &lang.format_timestamp(info.time))],
                );
                let detail = lang.t("open.locked_other_detail");
                let confirmed = widgets::confirm(&msg, Some(&detail), "open.anyway", window, cx);
                let root = root.clone();
                cx.spawn_in(window, async move |this, cx| {
                    if confirmed.await {
                        let _ = this
                            .update_in(cx, |app: &mut RuqokuApp, window, cx| app.open_path(&root, true, window, cx));
                    }
                })
                .detach();
            }
            Err(OpenError::Locked(LockError::HeldHere(info))) => {
                let msg = lang.t_args(
                    "open.locked",
                    &[
                        ("host", &info.host),
                        ("pid", &info.pid.to_string()),
                        ("time", &lang.format_timestamp(info.time)),
                    ],
                );
                self.show_message(PromptLevel::Warning, msg, None, window, cx);
            }
            Err(OpenError::Locked(LockError::Busy)) => {
                self.show_message(PromptLevel::Warning, lang.t("open.lock_busy"), None, window, cx)
            }
            Err(OpenError::Manifest(ManifestError::NewerFormat { written_by, .. })) => {
                self.show_message(
                    PromptLevel::Warning,
                    lang.t_args("open.newer", &[("version", &written_by)]),
                    None,
                    window,
                    cx,
                );
            }
            Err(OpenError::Manifest(e)) => {
                self.show_message(PromptLevel::Critical, lang.t("open.corrupt"), Some(e.to_string()), window, cx)
            }
            Err(OpenError::NotAProject) => {
                self.show_message(PromptLevel::Warning, lang.t("open.not_a_project"), None, window, cx)
            }
            Err(OpenError::Recovery(e)) => {
                let key = if e.kind() == std::io::ErrorKind::AlreadyExists {
                    "open.recovery_occupied"
                } else {
                    "open.recovery_failed"
                };
                self.show_message(PromptLevel::Critical, lang.t(key), Some(e.to_string()), window, cx);
            }
            Err(OpenError::ConversionBackup(e)) => {
                self.show_message(
                    PromptLevel::Critical,
                    lang.t("open.backup_failed"),
                    Some(e.message(lang)),
                    window,
                    cx,
                );
            }
            Err(e) => self.show_message(
                PromptLevel::Critical,
                lang.t_args("open.failed", &[("error", &e.to_string())]),
                None,
                window,
                cx,
            ),
        }
    }

    fn show_message(
        &mut self,
        level: PromptLevel,
        msg: String,
        detail: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ok = PromptButton::ok(cx.t("common.ok"));
        drop(window.prompt(level, &msg, detail.as_deref(), &[ok], cx));
    }

    fn flush_then(
        &mut self,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(ProjectTask::Converting { then: next }) = &mut self.task {
            *next = Some(Box::new(then));
            return;
        }
        let Some(ws) = self.workspace().cloned() else { return then(self, window, cx) };
        if self.task.is_some() {
            return;
        }
        if let Some(page) = self.settings.clone() {
            page.update(cx, |p, cx| p.commit_pending(window, cx));
        }
        if self.discard_ok {
            return then(self, window, cx);
        }
        self.task = Some(ProjectTask::Saving(Box::new(then)));
        let flush = ws.update(cx, |w, cx| w.prepare_close(window, cx));
        cx.spawn_in(window, async move |this, cx| {
            let r = flush.await;
            let _ = this.update_in(cx, |app: &mut RuqokuApp, window, cx| app.flushed(&ws, r, window, cx));
        })
        .detach();
    }

    fn flushed(
        &mut self,
        ws: &Entity<Workspace>,
        r: Result<(), Vec<Failure>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ProjectTask::Saving(then)) = self.task.take() else { return };
        ws.update(cx, |w, cx| w.commit_compositions(window, cx));
        match r {
            Ok(()) => match ws.read(cx).queue(cx).status() {
                SaveStatus::Saved => self.backup_then(ws, then, window, cx),
                SaveStatus::Conflict(path) => {
                    self.guide = None;
                    self.settings = None;
                    let notices = ws.update(cx, |w, cx| {
                        w.open_compare(path, window, cx);
                        w.notices().clone()
                    });
                    notices.update(cx, |n, cx| n.error(cx.t("save.conflict"), cx));
                    cx.notify();
                }
                _ => self.flush_then(then, window, cx),
            },
            Err(failures) => self.ask_failing(ws, &failures, then, window, cx),
        }
    }

    fn backup_then(&mut self, ws: &Entity<Workspace>, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        let model = ws.read(cx).project().read(cx);
        let source = &model.backups;
        let settings = &cx.global::<EditorConfig>().settings().backups;
        let Some(config) = settings.get(source.key()).filter(|b| match b.schedule {
            Schedule::Off => false,
            Schedule::OnClose => true,
            Schedule::Daily => model.daily_due(true, cx).is_some(),
        }) else {
            return then(self, window, cx);
        };
        let (source, config) = (source.clone(), config.clone());
        let folder = source.directory(&config.folder);
        let queue = ws.read(cx).queue(cx);
        let revision = queue.saved_revision();
        self.task = Some(ProjectTask::BackingUp);
        self.focus.focus(window, cx);
        cx.notify();
        let work = cx.background_spawn(async move { source.write(&config) });
        cx.spawn_in(window, async move |this, cx| {
            enum Decision { Close, Retry, Cancel }
            let decision = match work.await {
                Ok(saved) => {
                    if let Some(error) = saved.cleanup_error {
                        let Ok(rx) = this.update_in(cx, |_, window, cx| {
                            let detail = format!("{}\n{error}", folder.display());
                            let ok = PromptButton::ok(cx.t("common.ok"));
                            window.prompt(PromptLevel::Warning, &cx.t("backup.cleanup"), Some(&detail), &[ok], cx)
                        }) else { return };
                        let _ = rx.await;
                    }
                    Decision::Close
                }
                Err(error) => {
                    let Ok(rx) = this.update_in(cx, |_, window, cx| {
                        let detail = format!("{}\n{}", folder.display(), error.message(cx.lang()));
                        let buttons = [
                            PromptButton::new(cx.t("backup.retry")),
                            PromptButton::new(cx.t("backup.skip")),
                            PromptButton::cancel(cx.t("common.cancel")),
                        ];
                        window.prompt(PromptLevel::Warning, &cx.t("backup.failed"), Some(&detail), &buttons, cx)
                    }) else { return };
                    match rx.await {
                        Ok(0) => Decision::Retry,
                        Ok(1) => Decision::Close,
                        _ => Decision::Cancel,
                    }
                }
            };
            let _ = this.update_in(cx, |app, window, cx| {
                app.task = None;
                cx.notify();
                match decision {
                    Decision::Close if revision.is_some() && queue.saved_revision() == revision => then(app, window, cx),
                    Decision::Close | Decision::Retry => app.flush_then(then, window, cx),
                    Decision::Cancel => app.restore_focus(window, cx),
                }
            });
        })
        .detach();
    }

    fn ask_failing(
        &mut self,
        ws: &Entity<Workspace>,
        failures: &[Failure],
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lang = cx.lang();
        let msg = lang.t("quit.failing");
        let detail = failures
            .iter()
            .map(|f| format!("{}: {}", f.path.display(), f.error.message(lang)))
            .collect::<Vec<_>>()
            .join("\n");
        let answers = [
            PromptButton::new(lang.t("quit.save_copy")),
            PromptButton::new(lang.t("quit.discard")),
            PromptButton::cancel(lang.t("common.cancel")),
        ];
        let rx = window.prompt(PromptLevel::Critical, &msg, Some(&detail), &answers, cx);
        let ws = ws.clone();
        cx.spawn_in(window, async move |this, cx| match rx.await {
            Ok(0) => {
                let _ = ws.update_in(cx, |w, window, cx| w.save_copy_elsewhere(window, cx));
            }
            Ok(1) => {
                let _ = this.update_in(cx, |app: &mut RuqokuApp, window, cx| {
                    ws.read(cx).queue(cx).discard_failing();
                    app.discard_ok = true;
                    then(app, window, cx);
                });
            }
            _ => {}
        })
        .detach();
    }

    fn show_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ws) = self.workspace().cloned() {
            let (root, title, chars) = ws.update(cx, |w, cx| (w.root(cx), w.title(cx), w.manuscript_chars(cx)));
            let mut recent = RecentList::load();
            recent.update_count(&root, &title, chars);
            let _ = recent.save();
            menus::set_recent(&recent, cx);
        }
        self.discard_ok = false;
        let start = cx.new(StartScreen::new);
        self.watch_start(&start, window, cx);
        self.screen = Screen::Start(start);
        self.guide = None;
        self.settings = None;
        self.sync_project(window, cx);
        cx.notify();
    }

    fn close_project(&mut self, _: &CloseProject, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace().is_some() {
            self.flush_then(|app, window, cx| app.show_start(window, cx), window, cx);
        }
    }

    fn quit(&mut self, _: &Quit, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_then(|_, _, cx| cx.quit(), window, cx);
    }

    /// The title bar's close button: the same as the compositor's close
    /// request.
    fn close_window(&mut self, _: &CloseWindow, window: &mut Window, cx: &mut Context<Self>) {
        if self.should_close(window, cx) {
            window.remove_window();
        }
    }

    /// Window close request: refused until the writes are flushed, after
    /// which the window closes itself.
    pub fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.task.is_none() && (self.workspace().is_none() || self.discard_ok) {
            return true;
        }
        self.flush_then(|_, window, _| window.remove_window(), window, cx);
        false
    }

    fn new_project(&mut self, _: &NewProject, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_then(
            |app, window, cx| {
                if app.workspace().is_some() || app.settings.is_some() || app.guide.is_some() {
                    app.show_start(window, cx);
                }
                if let Screen::Start(s) = &app.screen {
                    s.update(cx, |s, cx| s.show_new_form(window, cx));
                }
            },
            window,
            cx,
        );
    }

    fn open_settings_at(&mut self, category: Option<Category>, window: &mut Window, cx: &mut Context<Self>) {
        self.guide = None;
        if let Some(page) = self.settings.clone() {
            if let Some(cat) = category {
                page.update(cx, |p, cx| p.set_category(cat, window, cx));
            }
            page.read(cx).focus_handle(cx).focus(window, cx);
            cx.notify();
            return;
        }
        let project = self.workspace().map(|w| w.read(cx).project().downgrade());
        // Settings hides the notices, so the pointer can't be seen leaving them.
        if let Some(notices) = self.workspace().map(|w| w.read(cx).notices().clone()) {
            notices.update(cx, |n, cx| n.hover(false, cx));
        }
        fonts_ui::refresh_system_catalogue(cx);
        let mode = self.workspace().and_then(|w| w.read(cx).active_pane().read(cx).mode(cx));
        let page = cx.new(|cx| SettingsPage::new(project, window, cx));
        page.update(cx, |p, _| p.set_pane_mode(mode));
        if let Some(cat) = category {
            page.update(cx, |p, cx| p.set_category(cat, window, cx));
        }
        self._subs.push(cx.subscribe_in(
            &page,
            window,
            |this: &mut Self, _, ev: &SettingsEvent, window, cx| match ev {
                SettingsEvent::Close => this.close_settings(&CloseSettings, window, cx),
                SettingsEvent::AppSettingsChanged => {
                    theme::apply(Some(window), cx);
                    menus::install(cx);
                    cx.notify();
                }
                SettingsEvent::Notice(msg, is_error) => {
                    if let Some(ws) = this.workspace().cloned() {
                        let notices = ws.read(cx).notices().clone();
                        let msg = msg.clone();
                        let is_error = *is_error;
                        notices.update(cx, |n, cx| {
                            if is_error {
                                n.error(msg, cx);
                            } else {
                                n.text(msg, cx);
                            }
                        });
                    }
                }
            },
        ));
        page.read(cx).focus_handle(cx).focus(window, cx);
        self.settings = Some(page);
        cx.notify();
    }

    fn open_settings(&mut self, _: &OpenSettings, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_at(None, window, cx);
    }

    fn open_keyboard_shortcuts(&mut self, _: &OpenKeyboardShortcuts, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_at(Some(Category::Keyboard), window, cx);
    }

    fn open_project_settings(&mut self, _: &OpenProjectSettings, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace().is_some() {
            self.open_settings_at(Some(Category::Project), window, cx);
        }
    }

    fn open_targets(&mut self, _: &OpenTargets, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_at(Some(Category::Targets), window, cx);
    }

    fn open_recent(&mut self, a: &OpenRecentProject, window: &mut Window, cx: &mut Context<Self>) {
        self.open_path(&a.path, false, window, cx);
    }

    fn restore_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = &self.settings {
            page.read(cx).focus_handle(cx).focus(window, cx);
        } else {
            match &self.screen {
                Screen::Start(s) => s.update(cx, |s, cx| s.restore_focus(window, cx)),
                Screen::Project(ws) => ws.update(cx, |w, cx| w.restore_focus(window, cx)),
            }
        }
    }

    fn user_guide(&mut self, _: &UserGuide, window: &mut Window, cx: &mut Context<Self>) {
        if self.guide.take().is_some() {
            self.restore_focus(window, cx);
        } else {
            if let Some(ws) = self.workspace() {
                let notices = ws.read(cx).notices().clone();
                notices.update(cx, |n, cx| n.hover(false, cx));
            }
            self.guide = Some(cx.new(|cx| crate::guide::Guide::new(window, cx)));
        }
        cx.notify();
    }

    /// Settings ▸ General, scrolled to About.
    fn about(&mut self, _: &About, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_at(Some(Category::General), window, cx);
        if let Some(page) = self.settings.clone() {
            page.update(cx, |p, cx| p.show_about(window, cx));
        }
    }

    fn close_settings(&mut self, _: &CloseSettings, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.take().is_some() {
            self.restore_focus(window, cx);
            cx.notify();
        }
    }
}

impl Focusable for RuqokuApp {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for RuqokuApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let progress = match self.task {
            Some(ProjectTask::Converting { .. }) => Some("open.converting"),
            Some(ProjectTask::BackingUp) => Some("backup.working"),
            _ => None,
        };
        if let Some(message) = progress {
            let c = theme::chrome(cx);
            return div()
                .track_focus(&self.focus)
                .size_full()
                .bg(c.bg)
                .text_color(c.fg)
                .font(interface_font(cx))
                .flex()
                .items_center()
                .justify_center()
                .child(cx.t(message));
        }
        let (screen, content) = match (&self.guide, &self.settings, &self.screen) {
            (Some(g), _, _) => (g.entity_id(), g.clone().into_any_element()),
            (_, Some(s), _) => (s.entity_id(), s.clone().into_any_element()),
            (_, _, Screen::Start(s)) => (s.entity_id(), crate::start::screen(s, window, cx).into_any_element()),
            (_, _, Screen::Project(w)) => (w.entity_id(), w.clone().into_any_element()),
        };
        let remaining = motion::change("screen", Some(screen), motion::PAGE, window, cx);
        div()
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::open_project))
            .on_action(cx.listener(Self::open_recent))
            .on_action(cx.listener(Self::new_project))
            .on_action(cx.listener(Self::close_project))
            .on_action(cx.listener(Self::quit))
            .on_action(cx.listener(Self::close_window))
            .on_action(cx.listener(Self::open_settings))
            .on_action(cx.listener(Self::open_keyboard_shortcuts))
            .on_action(cx.listener(Self::open_project_settings))
            .on_action(cx.listener(Self::open_targets))
            .on_action(cx.listener(Self::user_guide))
            .on_action(cx.listener(Self::about))
            .on_action(cx.listener(Self::close_settings))
            .size_full()
            .bg(theme::chrome(cx).bg)
            .font(interface_font(cx))
            // Text in a saved web page is selected through it.
            .child(gpui_kit::base::TextSelectionLayer)
            .child(motion::rise(div().size_full().child(content), remaining))
    }
}

/// The bundled face the interface draws Japanese text with, under its
/// own family name, so kanji keep Japanese forms whatever the system's locale.
pub const UI_CJK: &str = "Noto Sans JP";

fn interface_cjk_family() -> Option<&'static ruqoku_text::fonts::BundledFamily> {
    ruqoku_text::fonts::BUNDLED.iter().find(|f| f.name == UI_CJK)
}

#[derive(Default)]
struct InterfaceBearings(HashMap<char, (f32, f32)>);

impl gpui_kit::Global for InterfaceBearings {}

/// Blank space to the left and right of the ink, in ems of regular UI_CJK.
/// Reading an outline is costly; the bundled face never changes.
pub(crate) fn interface_bearings(ch: char, cx: &mut App) -> Option<(f32, f32)> {
    if let Some(&pair) = cx.try_global::<InterfaceBearings>().and_then(|cache| cache.0.get(&ch)) {
        return Some(pair);
    }
    let family = ruqoku_core::font::FamilyId::Bundled(interface_cjk_family()?.id.into());
    let fonts = &EditorConfig::global(cx).engine().fonts;
    let face = fonts.face(fonts.load(&family, 400).ok()?);
    let glyph = face.font.charmap().map_unicode(ch)?;
    let metrics = face.font.glyph_metrics().scaled_f32(1.0);
    let ink = metrics.extents(glyph)?;
    if ink.width <= 0.0 {
        return None;
    }
    let pair = (ink.x_bearing, metrics.h_advance(glyph) - ink.x_bearing - ink.width);
    cx.default_global::<InterfaceBearings>().0.insert(ch, pair);
    Some(pair)
}

/// The interface's font: the theme's family as GPUI Kit has resolved it,
/// falling back to [`UI_CJK`]. The virtual `.SystemUIFont` fails to load on
/// Linux and GPUI then substitutes a font of its own without our fallbacks,
/// so Japanese would be drawn a pixel or two low by whatever CJK face the
/// system offers. Set it on every root the window draws, the prompt's too,
/// which lies outside the app's view.
pub(crate) fn interface_font(cx: &App) -> gpui_kit::Font {
    gpui_kit::Font {
        family: gpui_kit::component::ActiveTheme::theme(cx).font_family.clone(),
        features: gpui_kit::FontFeatures::default(),
        fallbacks: Some(gpui_kit::FontFallbacks::from_fonts(vec![UI_CJK.to_string()])),
        weight: gpui_kit::FontWeight::NORMAL,
        style: gpui_kit::FontStyle::Normal,
    }
}

/// Gives every window root — and the overlays GPUI Kit mounts beside the app,
/// such as tooltips, menus, sheets and dialogs — the interface's font with its
/// Japanese fallback. Call after `gpui_kit::init`, so this runs after GPUI
/// Kit's own plugin sets only `font_family`.
pub fn install_interface_font(cx: &mut App) {
    gpui_kit::base::Root::register_plugin::<InterfaceFont>(cx, |_, _| InterfaceFont);
}

struct InterfaceFont;

impl Render for InterfaceFont {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui_kit::Empty
    }
}

impl gpui_kit::base::RootPlugin for InterfaceFont {
    fn style(&self, surface: &mut gpui_kit::Stateful<gpui_kit::Div>, _: &mut Window, cx: &mut App) {
        use gpui_kit::Refineable as _;
        surface.style().refine(&gpui_kit::StyleRefinement::default().font(interface_font(cx)));
    }

    fn has_open_layers(&self, _: &App) -> bool {
        false
    }
}

/// Gives the framework the bundled Noto Sans JP files as they are, under
/// their own family name; the editor registers the same files under private
/// names of its own.
fn register_interface_cjk(cx: &mut App) {
    let Some(dir) = ruqoku_text::fonts::assets_dir().map(|d| d.join("fonts")) else { return };
    let Some(family) = interface_cjk_family() else { return };
    let paths: Vec<PathBuf> = family.files.iter().map(|(_, file)| dir.join(family.id).join(file)).collect();
    let data: Vec<std::borrow::Cow<'static, [u8]>> = std::thread::scope(|s| {
        let handles: Vec<_> = paths
            .into_iter()
            .map(|p| {
                s.spawn(move || {
                    std::fs::read(p)
                        .ok()
                        // Its line box is the kanji's own, so Japanese sits level with the
                        // icons and Latin beside it rather than a pixel low.
                        .map(ruqoku_text::fonts::with_typo_line_metrics)
                        .map(std::borrow::Cow::Owned)
                })
            })
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok().flatten()).collect()
    });
    if let Err(e) = cx.text_system().add_fonts(data) {
        tracing::error!(error = %e, "the interface's Japanese face was not registered");
    }
    #[cfg(target_os = "linux")]
    {
        let path = dir.join("..").join(ruqoku_text::fonts::EMOJI_FILE);
        cx.defer(move |cx| {
            if cx.text_system().all_font_names().iter().any(|name| name == "Noto Color Emoji") {
                return;
            }
            let read = cx.background_spawn(async move { std::fs::read(path) });
            cx.spawn(async move |cx| match read.await {
                Ok(bytes) => {
                    let _ = cx.update(|cx| {
                        if let Err(e) = cx.text_system().add_fonts(vec![bytes.into()]) {
                            tracing::warn!(error = %e, "could not register the fallback emoji font");
                        } else {
                            cx.refresh_windows();
                        }
                    });
                }
                Err(e) => tracing::warn!(error = %e, "could not read the fallback emoji font"),
            })
            .detach();
        });
    }
}

fn install_keymap(cx: &mut App) {
    let (overrides, unreadable) = Overrides::load();
    let mut resolved = Keymap::new(keymap::platform(cx), &overrides);
    if let Some(p) = unreadable {
        resolved.report(p);
    }
    keymap::install(resolved, cx);
    for p in cx.global::<ActiveKeymap>().keymap().problems() {
        tracing::warn!(problem = %p, "a key binding was not applied");
    }
}

gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        BookMarked,
        Clock,
        Feather,
        FileClock,
        ImagePlus,
        Layers,
        NotebookPen,
        Users,
        Waypoints,
        MessageCircle,
        Drama,
        Swords,
        Crown,
        MapPin,
        House,
        Castle,
        Compass,
        Notebook,
        Lightbulb,
        Key,
        Puzzle,
        Music,
        Flag,
        ListTodo,
        Image,
        ImageOff,
        RotateCcw,
        Bookmark,
        Files,
        FileStack,
        UnfoldHorizontal,
        Columns3,
        Grid2x2,
        LayoutFreeform,
        LayoutGrid,
        GripVertical,
        ArrowLeftRight,
        Move,
        Ban,
        ListTree,
        Trash,
        ZoomIn,
        ListChevronsUpDown,
        ListChevronsDownUp,
        Globe,
        Tag,
        CircleDashed,
        Contrast,
        FolderPlus,
        LogOut,
        LifeBuoy,
        ListChecks,
        ListFilter,
        Lock,
        IdCard,
        Type,
        PenLine,
        Target,
        Focus,
        Keyboard,
        Download,
        LocateFixed,
        Link,
        Unlink,
        ArrowUpRight,
        ArrowRightLeft,
        CornerDownRight
    ]
);

struct AppAssets;

/// The start screen uses the whole seal (scripts/logo.py) and the brush
/// and ink flecks from scripts/enso.py. The chrome uses just 刻.
pub(crate) const SEAL: &str = "ruqoku/logo.svg";
pub(crate) const APP_ICON: &str = "ruqoku/icon.png";
pub(crate) const ENSO: &str = "ruqoku/enso.svgz";
pub(crate) const SEAL_SPRAY: &str = "ruqoku/seal-spray.svg";
pub const SEAL_MARK: &str = "ruqoku/seal-mark.svg";

/// The sidebar's and the inspector's switches, each a window with its panel
/// marked, tinted while the panel is shown: the state is in the figure, the
/// two read as left and right at a glance, and neither outweighs the line
/// icons beside them.
pub const PANEL_LEFT: &str = "ruqoku/panel-left.svg";
pub(crate) const FOLD: &str = "ruqoku/fold.svg";
pub(crate) const MEMOS: &str = "ruqoku/memos.svg";
pub(crate) const COMMENT: &str = "ruqoku/comment.svg";
pub(crate) const SNAPSHOT: &str = "ruqoku/snapshot.svg";
pub const PANEL_LEFT_SHOWN: &str = "ruqoku/panel-left-shown.svg";
pub const PANEL_RIGHT: &str = "ruqoku/panel-right.svg";
pub const PANEL_RIGHT_SHOWN: &str = "ruqoku/panel-right-shown.svg";

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        let own: Option<&'static [u8]> = match path {
            SEAL => Some(include_bytes!("../../../docs/src/assets/logo.svg")),
            APP_ICON => Some(include_bytes!("../../../packaging/icons/ruqoku.png")),
            ENSO => Some(include_bytes!("../../../assets/icons/enso.svgz")),
            SEAL_SPRAY => Some(include_bytes!("../../../assets/icons/seal-spray.svg")),
            SEAL_MARK => Some(include_bytes!("../../../assets/icons/ruqoku-mark.svg")),
            PANEL_LEFT => Some(include_bytes!("../../../assets/icons/panel-left.svg")),
            FOLD => Some(include_bytes!("../../../assets/icons/fold.svg")),
            MEMOS => Some(include_bytes!("../../../assets/icons/memos.svg")),
            COMMENT => Some(include_bytes!("../../../assets/icons/comment.svg")),
            SNAPSHOT => Some(include_bytes!("../../../assets/icons/snapshot.svg")),
            PANEL_LEFT_SHOWN => Some(include_bytes!("../../../assets/icons/panel-left-shown.svg")),
            PANEL_RIGHT => Some(include_bytes!("../../../assets/icons/panel-right.svg")),
            PANEL_RIGHT_SHOWN => Some(include_bytes!("../../../assets/icons/panel-right-shown.svg")),
            _ => None,
        };
        if let Some(bytes) = own {
            return Ok(Some(std::borrow::Cow::Borrowed(bytes)));
        }
        match ExtraIcons.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<gpui_kit::SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

/// Writes open projects' unsaved texts when the UI thread panics. The
/// application holds it; workspaces register their projects.
pub struct EmergencyWriter(pub ruqoku_core::recovery::Emergency);

impl gpui_kit::Global for EmergencyWriter {}

fn local_file_url(s: &str) -> Option<PathBuf> {
    let url = url::Url::parse(s).ok()?;
    if url.scheme() != "file" || url.host().is_some() || url.query().is_some() || url.fragment().is_some() {
        return None;
    }
    url.to_file_path().ok()
}

pub fn run(project: Option<PathBuf>) {
    let app = gpui_kit::application().with_assets(AppAssets);
    // Finder can send the document before the window exists, or to an
    // already running app. Use the same lock and save path as File > Open.
    let (send, opens) = async_channel::unbounded();
    app.on_open_urls(move |urls| {
        if let Some(path) = urls.iter().find_map(|s| local_file_url(s)) {
            let _ = send.try_send(path);
        }
    });
    app.run(move |cx: &mut App| {
        gpui_kit::init(cx);
        install_interface_font(cx);
        // Grayscale edges. GPUI's subpixel default fringes each stroke in
        // colour, and dense kanji at the interface's small sizes smear into
        // the fringes on a display at scale 1.
        cx.set_text_rendering_mode(gpui_kit::TextRenderingMode::Grayscale);
        crate::alert::install(cx);
        let (files, settings) = AppFiles::load(AppSettings::path(), Overrides::path());
        let registry = match FontRegistry::bundled() {
            Some(r) => Arc::new(r),
            None => {
                tracing::error!("the asset folder with the bundled fonts was not found");
                #[allow(clippy::print_stderr, reason = "the app quits next; stderr is all a terminal user sees")]
                {
                    eprintln!("Ruqoku: the bundled fonts could not be found. Set RUQOKU_ASSETS to the assets folder.");
                }
                cx.quit();
                return;
            }
        };
        cx.set_global(EditorConfig::new(settings, registry));
        cx.set_global(files);
        cx.set_global(fonts_ui::SystemCatalogue::default());
        cx.set_global(crate::focus::Presets::load(ruqoku_core::focus::focus_dir()));
        fonts_ui::init_imported_fonts(cx);
        fonts_ui::refresh_system_catalogue(cx);
        let emergency = ruqoku_core::recovery::Emergency::new();
        emergency.install(std::thread::current().id());
        cx.set_global(EmergencyWriter(emergency));
        cx.set_global(crate::project::Network(Arc::new(ruqoku_core::web::HttpFetch::default())));
        // Settings changed just before quitting are written before the process
        // ends. GPUI waits only briefly for a quit hook's future, so the flush
        // blocks here, as the application exits.
        cx.on_app_quit(|cx| {
            if let Err(f) = cx.global::<AppFiles>().queue.flush(Duration::from_secs(5)) {
                tracing::error!(failures = ?f, "application files not saved");
            }
            async {}
        })
        .detach();
        register_interface_cjk(cx);
        install_keymap(cx);
        let recent = RecentList::load();
        menus::set_recent(&recent, cx);
        #[cfg(target_os = "linux")]
        theme::ask_system(cx);
        theme::apply(None, cx);
        crate::motion::follow_system(cx);
        let reopen = project.or_else(|| opens.try_recv().ok()).or_else(|| project_to_reopen(&recent, cx));
        let saved = reopen
            .as_deref()
            .and_then(Project::resolve)
            .and_then(|root| WorkspaceState::load(&WorkspaceState::path_in(&root)).window);
        let options = WindowOptions {
            window_bounds: Some(placement::opening_bounds(saved, cx)),
            window_min_size: Some(size(px(MIN_WINDOW.0), px(MIN_WINDOW.1))),
            app_id: Some("ruqoku".into()),
            // The window draws its own frame and buttons on Linux. Asked for
            // the compositor's instead, a tiling one such as Hyprland grants
            // that and draws nothing, and GPUI Kit's title bar then draws no
            // buttons either.
            window_decorations: cfg!(target_os = "linux").then_some(WindowDecorations::Client),
            ..gpui_kit::component::TitleBar::window_options()
        };
        let opening = gpui_kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| RuqokuApp::new(reopen, window, cx));
            let v = view.clone();
            window.on_window_should_close(cx, move |window, cx| v.update(cx, |app, cx| app.should_close(window, cx)));
            view
        });
        cx.spawn(async move |cx| {
            match opening.await {
                Ok((handle, view)) => {
                    let _ = handle.update(cx, |_, window, _| {
                        tracing::info!(decorations = ?window.window_decorations(), "window opened");
                    });
                    // A modal lives outside the app's focus subtree. Quitting
                    // from it must still resolve conflicts and flush edits.
                    let weak = view.downgrade();
                    let closing = weak.clone();
                    cx.update(|cx| {
                        cx.on_action(move |_: &Quit, cx| {
                            let weak = weak.clone();
                            cx.defer(move |cx| {
                                let _ = handle.update(cx, |_, window, cx| {
                                    window.close_all_dialogs(cx);
                                    let _ = weak.update(cx, |app, cx| app.quit(&Quit, window, cx));
                                });
                            });
                        });
                        // The title bar's close button sends its action from
                        // the focus, which can be outside the app's subtree
                        // too, so it must still close the window from there.
                        cx.on_action(move |_: &CloseWindow, cx| {
                            let closing = closing.clone();
                            cx.defer(move |cx| {
                                let _ = handle.update(cx, |_, window, cx| {
                                    window.close_all_dialogs(cx);
                                    let _ = closing.update(cx, |app, cx| app.close_window(&CloseWindow, window, cx));
                                });
                            });
                        });
                    });
                    while let Ok(path) = opens.recv().await {
                        let opened = handle.update(cx, |_, window, cx| {
                            window.activate_window();
                            view.update(cx, |app, cx| app.open_path(&path, false, window, cx));
                        });
                        if opened.is_err() {
                            break;
                        }
                    }
                }
                Err(e) => {
                    tracing::error!(error = %e, "could not open the window");
                    cx.update(|cx| cx.quit());
                }
            }
        })
        .detach();
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::assets::IconName;

    #[test]
    fn desktop_open_only_accepts_local_files_and_decodes_the_name() {
        let path = std::env::temp_dir().join("原稿 #1").join("project.ruqoku");
        let url = url::Url::from_file_path(&path).unwrap();
        assert_eq!(local_file_url(url.as_str()), Some(path));
        for input in ["https://example.org/project.ruqoku", "file://remote/share/project.ruqoku", "file:///a#b"] {
            assert_eq!(local_file_url(input), None);
        }
    }

    /// An icon the kit doesn't bundle and the app doesn't add is drawn as
    /// nothing, with no error, so every one the app names must load.
    #[test]
    fn every_icon_the_app_names_is_bundled() {
        use IconName::*;
        let named = [
            BookMarked,
            Clock,
            Feather,
            FileClock,
            ImagePlus,
            Layers,
            NotebookPen,
            Users,
            Waypoints,
            ArrowDown,
            ArrowUp,
            Bookmark,
            Columns3,
            Copy,
            Download,
            ExternalLink,
            Focus,
            FolderPlus,
            Globe,
            Grid2x2,
            IdCard,
            Image,
            ImageOff,
            Keyboard,
            LayoutFreeform,
            LifeBuoy,
            ListChevronsDownUp,
            ListChevronsUpDown,
            ListChecks,
            ListFilter,
            LocateFixed,
            LogOut,
            Maximize,
            Minus,
            PenLine,
            Plus,
            RefreshCw,
            RotateCcw,
            Star,
            Tag,
            Target,
            Trash,
            TriangleAlert,
            Type,
        ];
        let item_icons = crate::widgets::ITEM_ICONS.iter().map(|(_, glyph, _)| *glyph);
        for icon in named.into_iter().chain(item_icons) {
            let path = icon.path();
            assert!(AppAssets.load(&path).unwrap().is_some(), "{path} is not bundled");
        }
        for path in [SEAL, APP_ICON, ENSO, SEAL_SPRAY, COMMENT] {
            assert!(AppAssets.load(path).unwrap().is_some(), "{path} is not bundled");
        }
    }

    /// Help ▸ About opens Settings ▸ General scrolled down to About, past
    /// the settings over it.
    #[gpui_kit::test]
    fn about_opens_general_settings_at_about(cx: &mut gpui_kit::TestAppContext) {
        use ruqoku_core::project::{Template, WritingMode};
        let dir = tempfile::TempDir::new().unwrap();
        let root = Project::create(dir.path(), "t", Template::Blank, WritingMode::Horizontal, Lang::En).unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
        install_interface_font(cx);
            let settings = AppSettings { language: Some(Lang::En), ..AppSettings::default() };
            cx.set_global(EditorConfig::new(settings, FontRegistry::bundled().unwrap().into()));
            keymap::install_defaults(cx);
            let (files, _) = AppFiles::load(dir.path().join("settings.toml"), dir.path().join("keymap.toml"));
            cx.set_global(files);
        });
        let opened = root.clone();
        let window = cx.open_window(size(px(1280.), px(600.)), move |window, cx| {
            let mut app = RuqokuApp::new(None, window, cx);
            let project = Project::open_unlocked(&opened, Lang::En).unwrap();
            app.screen = Screen::Project(cx.new(|cx| Workspace::new(project, window, cx)));
            app
        });
        let draw = |cx: &mut gpui_kit::TestAppContext| {
            cx.update_window(window.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .unwrap();
        };
        // Settings opened elsewhere first, so About has to move it.
        window.update(cx, |app, window, cx| app.open_settings_at(Some(Category::Keyboard), window, cx)).unwrap();
        cx.run_until_parked();
        draw(cx);

        cx.update_window(window.into(), |_, window, cx| window.dispatch_action(Box::new(About), cx)).unwrap();
        cx.run_until_parked();
        draw(cx);
        draw(cx);
        let page = window.update(cx, |app, _, _| app.settings.clone()).unwrap().expect("settings are open");
        assert_eq!(page.read_with(cx, |p, _| p.category()), Category::General);
        let mut vcx = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let about = vcx.debug_bounds("about-header").expect("About is drawn");
        assert!(about.top().as_f32() >= 0.0 && about.bottom().as_f32() <= 600.0, "About is in view at {about:?}");
        let language = vcx.debug_bounds("row-lang").expect("the language row is drawn");
        assert!(language.bottom().as_f32() <= 0.0, "the page scrolled past the settings over About to {language:?}");
    }

    fn backup_window(
        temp: &tempfile::TempDir,
        schedule: Schedule,
        cx: &mut gpui_kit::TestAppContext,
    ) -> (gpui_kit::WindowHandle<RuqokuApp>, PathBuf) {
        use ruqoku_core::project::backup::{BackupSettings, Source};
        use ruqoku_core::project::{Template, WritingMode};
        let root = Project::create(temp.path(), "t", Template::Blank, WritingMode::Horizontal, Lang::En).unwrap();
        let project = Project::open_unlocked(&root, Lang::En).unwrap();
        let source = Source::new(&project);
        let folder = temp.path().canonicalize().unwrap().join("drive");
        let config = BackupSettings { folder: folder.clone(), schedule, keep: 7 };
        cx.update(|cx| {
            gpui_kit::init(cx);
            install_interface_font(cx);
            let mut settings = AppSettings { language: Some(Lang::En), ..AppSettings::default() };
            settings.backups.insert(source.key().to_owned(), config);
            cx.set_global(EditorConfig::new(settings, FontRegistry::bundled().unwrap().into()));
            keymap::install_defaults(cx);
        });
        let window = cx.open_window(size(px(1000.), px(800.)), move |window, cx| {
            let mut app = RuqokuApp::new(None, window, cx);
            let ws = cx.new(|cx| Workspace::new(project, window, cx));
            app.watch_project(&ws, window, cx);
            app.screen = Screen::Project(ws);
            app
        });
        cx.run_until_parked();
        (window, source.directory(&folder))
    }

    #[gpui_kit::test]
    fn closing_while_converting_waits_for_the_verified_backup_and_the_new_index(cx: &mut gpui_kit::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let legacy = root.join(LEGACY_MANIFEST);
        ruqoku_core::fsx::write_atomic(
            &legacy,
            br#"format = 1
id = "old"
title = "Novel"
[roots]
manuscript = "manuscript"
research = "research"
trash = "trash"
"#,
        )
        .unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            install_interface_font(cx);
            let settings = AppSettings { language: Some(Lang::En), ..AppSettings::default() };
            cx.set_global(EditorConfig::new(settings, FontRegistry::bundled().unwrap().into()));
            keymap::install_defaults(cx);
        });
        let window = cx.open_window(size(px(1000.), px(800.)), |w, cx| RuqokuApp::new(None, w, cx));
        window
            .update(cx, |app, w, cx| {
                app.open_path(&legacy, false, w, cx);
                assert!(matches!(app.task, Some(ProjectTask::Converting { then: None })));
                assert!(!app.should_close(w, cx));
            })
            .unwrap();
        cx.run_until_parked();
        assert!(window.update(cx, |_, _, _| ()).is_err());
        assert!(root.join(".ruqoku/before-conversion.zip").is_file());
        assert!(root.join(ruqoku_core::project::MANIFEST).is_file());
        assert!(!legacy.exists());
        assert!(Project::open(root, false, Lang::En).is_ok(), "the worker released the project lock");
    }

    #[gpui_kit::test]
    fn failed_backup_can_cancel_then_retry_close_once(cx: &mut gpui_kit::TestAppContext) {
        let temp = tempfile::tempdir().unwrap();
        let (window, dir) = backup_window(&temp, Schedule::OnClose, cx);
        let close = |cx: &mut gpui_kit::TestAppContext| {
            window.update(cx, |app, w, cx| {
                assert!(!app.should_close(w, cx));
                assert!(!app.should_close(w, cx));
            }).unwrap();
            cx.run_until_parked();
            assert!(cx.has_pending_prompt());
        };
        close(cx);
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert!(window.update(cx, |app, _, _| app.workspace().is_some()).unwrap());
        close(cx);
        std::fs::create_dir(dir.parent().unwrap()).unwrap();
        cx.simulate_prompt_answer("Retry");
        cx.run_until_parked();
        assert!(window.update(cx, |_, _, _| ()).is_err());
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 1);
    }

    #[gpui_kit::test]
    fn daily_backup_retries_an_unavailable_drive_on_the_next_content_save(cx: &mut gpui_kit::TestAppContext) {
        let temp = tempfile::tempdir().unwrap();
        let (window, dir) = backup_window(&temp, Schedule::Daily, cx);
        let ws = window.update(cx, |app, _, _| app.workspace().unwrap().clone()).unwrap();
        let project = ws.read_with(cx, |w, _| w.project().clone());
        let save = |cx: &mut gpui_kit::TestAppContext, title: &str| {
            project.update(cx, |p, cx| p.update_manifest(cx, |m| m.title = title.into()));
            project.read_with(cx, |p, _| p.queue().flush(Duration::from_secs(5))).unwrap();
        };
        let poll = |cx: &mut gpui_kit::TestAppContext| {
            cx.executor().advance_clock(Duration::from_millis(250));
            cx.run_until_parked();
        };
        ws.update(cx, |w, cx| w.save_state(cx));
        project.read_with(cx, |p, _| p.queue().flush(Duration::from_secs(5))).unwrap();
        poll(cx);
        let warnings = |cx: &mut gpui_kit::TestAppContext| {
            ws.read_with(cx, |w, cx| {
                w.notices().read(cx).list().iter().filter(|n| n.text.contains("Daily backup failed")).count()
            })
        };
        assert_eq!(warnings(cx), 0);
        save(cx, "first");
        poll(cx);
        assert_eq!(warnings(cx), 1);
        save(cx, "still offline");
        poll(cx);
        assert_eq!(warnings(cx), 1, "do not stack the same warning on every save");
        std::fs::create_dir(dir.parent().unwrap()).unwrap();
        poll(cx);
        assert!(!dir.exists(), "no automatic retry loop");
        save(cx, "second");
        poll(cx);
        assert_eq!(warnings(cx), 0, "a successful retry clears the warning");
        let first = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
        save(cx, "third");
        poll(cx);
        window.update(cx, |app, w, cx| assert!(!app.should_close(w, cx))).unwrap();
        cx.run_until_parked();
        assert!(window.update(cx, |_, _, _| ()).is_err());
        assert!(first.exists());
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 1);
    }

    #[gpui_kit::test]
    fn disabling_daily_backup_cancels_the_pending_copy(cx: &mut gpui_kit::TestAppContext) {
        let temp = tempfile::tempdir().unwrap();
        let (window, dir) = backup_window(&temp, Schedule::Daily, cx);
        std::fs::create_dir(dir.parent().unwrap()).unwrap();
        window.update(cx, |app, _, cx| {
            let project = app.workspace().unwrap().read(cx).project().clone();
            project.update(cx, |p, cx| {
                p.update_manifest(cx, |m| m.title = "new".into());
                p.queue().flush(Duration::from_secs(5)).unwrap();
                p.start_daily_backup(cx);
            });
            cx.update_global::<EditorConfig, _>(|config, _| {
                config.update_settings(|s| s.backups.values_mut().next().unwrap().schedule = Schedule::Off);
            });
        }).unwrap();
        cx.run_until_parked();
        window.update(cx, |app, w, cx| assert!(!app.should_close(w, cx))).unwrap();
        cx.run_until_parked();
        assert!(window.update(cx, |_, _, _| ()).is_err());
        assert!(!dir.exists() || std::fs::read_dir(dir).unwrap().next().is_none());
    }

    #[gpui_kit::test]
    fn closing_during_daily_backup_waits_for_one_zip(cx: &mut gpui_kit::TestAppContext) {
        let temp = tempfile::tempdir().unwrap();
        let (window, dir) = backup_window(&temp, Schedule::Daily, cx);
        std::fs::create_dir(dir.parent().unwrap()).unwrap();
        window.update(cx, |app, w, cx| {
            let project = app.workspace().unwrap().read(cx).project().clone();
            project.update(cx, |p, cx| {
                p.update_manifest(cx, |m| m.title = "one".into());
                p.queue().flush(Duration::from_secs(5)).unwrap();
                p.start_daily_backup(cx);
            });
            assert!(!app.should_close(w, cx));
        }).unwrap();
        cx.run_until_parked();
        assert!(window.update(cx, |_, _, _| ()).is_err());
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 1);
    }

    #[gpui_kit::test]
    fn daily_backup_can_run_for_the_first_save_at_close(cx: &mut gpui_kit::TestAppContext) {
        let temp = tempfile::tempdir().unwrap();
        let (window, dir) = backup_window(&temp, Schedule::Daily, cx);
        std::fs::create_dir(dir.parent().unwrap()).unwrap();
        window.update(cx, |app, w, cx| {
            let project = app.workspace().unwrap().read(cx).project().clone();
            project.update(cx, |p, cx| p.update_manifest(cx, |m| m.title = "first".into()));
            assert!(!app.should_close(w, cx));
        }).unwrap();
        cx.run_until_parked();
        assert!(window.update(cx, |_, _, _| ()).is_err());
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 1);
    }

    /// The title bar's close button closes the window as the compositor's
    /// close request does: the project is written first, with where the
    /// window stood, and the window goes once that is done.
    #[gpui_kit::test]
    fn the_title_bars_close_writes_the_project_before_the_window_goes(cx: &mut gpui_kit::TestAppContext) {
        use ruqoku_core::project::{Template, WritingMode};
        let dir = tempfile::TempDir::new().unwrap();
        let root = Project::create(dir.path(), "t", Template::Blank, WritingMode::Horizontal, Lang::En).unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
        install_interface_font(cx);
            let settings = AppSettings { language: Some(Lang::En), ..AppSettings::default() };
            cx.set_global(EditorConfig::new(settings, FontRegistry::bundled().unwrap().into()));
            keymap::install_defaults(cx);
        });
        let opened = root.clone();
        let window = cx.open_window(size(px(1280.), px(820.)), move |window, cx| {
            let mut app = RuqokuApp::new(None, window, cx);
            let project = Project::open_unlocked(&opened, Lang::En).unwrap();
            app.screen = Screen::Project(cx.new(|cx| Workspace::new(project, window, cx)));
            app
        });
        let state = || WorkspaceState::load(&WorkspaceState::path_in(&root));
        assert!(state().window.is_none());

        window.update(cx, |_, window, cx| window.dispatch_action(Box::new(CloseWindow), cx)).unwrap();
        cx.run_until_parked();
        assert!(state().window.is_some(), "the window's place is written as it closes");
        assert!(window.update(cx, |_, _, _| ()).is_err(), "the window is closed");
    }
}
