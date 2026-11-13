//! The application: startup, the window and switching between the start
//! screen, a project and the settings page (§4.10, §14.4, AS-7).

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{
    App, AppContext, Bounds, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement, PathPromptOptions,
    PromptLevel, Render, Styled, Subscription, Window, WindowBounds, WindowOptions, div, prelude::*, px, size,
};

use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::keymap::{Keymap, Overrides};
use ruqoku_core::lock::LockError;
use ruqoku_core::project::{OpenError, Project};
use ruqoku_core::recent::RecentList;
use ruqoku_core::save_queue::{Failure, SaveQueue, SaveStatus};
use ruqoku_core::settings::AppSettings;
use ruqoku_editor::EditorConfig;
use ruqoku_editor::keymap::{self, ActiveKeymap};
use ruqoku_text::FontRegistry;

use crate::actions::*;
use crate::settings_page::{AppFiles, SettingsEvent, SettingsPage, update_settings};
use crate::start::{StartEvent, StartScreen};
use crate::theme;
use crate::workspace::{Workspace, WorkspaceEvent};

enum Screen {
    Start(Entity<StartScreen>),
    Project(Entity<Workspace>),
}

/// What to do once the open project's writes are flushed.
type Then = Box<dyn FnOnce(&mut RuqokuApp, &mut Window, &mut Context<RuqokuApp>)>;

pub struct RuqokuApp {
    screen: Screen,
    settings: Option<Entity<SettingsPage>>,
    focus: FocusHandle,
    /// The writer chose to quit without the failing writes (AS-7).
    discard_ok: bool,
    /// A flush is under way; this runs when it succeeds.
    after_flush: Option<Then>,
    _subs: Vec<Subscription>,
    screen_subs: Vec<Subscription>,
}

/// Switches between the two interface languages (status bar shortcut).
pub fn toggle_language(cx: &mut App) {
    let next = match i18n::lang() {
        Lang::En => Lang::Ja,
        Lang::Ja => Lang::En,
    };
    update_settings(cx, |s| s.language = Some(next));
    i18n::set_lang(next);
    cx.refresh_windows();
}

impl RuqokuApp {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let start = cx.new(StartScreen::new);
        let mut app = RuqokuApp {
            screen: Screen::Start(start.clone()),
            settings: None,
            focus: cx.focus_handle(),
            discard_ok: false,
            after_flush: None,
            _subs: Vec::new(),
            screen_subs: Vec::new(),
        };
        app.watch_start(&start, window, cx);
        app._subs.push(cx.observe_window_appearance(window, |_, window, cx| theme::apply(Some(window), cx)));
        // SH-18: reopen the last project.
        let reopen = cx.global::<EditorConfig>().settings.reopen_last;
        if reopen
            && let Some(p) =
                RecentList::load().projects.first().filter(|p| RecentList::exists(p)).map(|p| p.path.clone())
        {
            app.open_path(&p, false, window, cx);
        }
        app
    }

    fn watch_start(&mut self, start: &Entity<StartScreen>, window: &mut Window, cx: &mut Context<Self>) {
        self.screen_subs.clear();
        self.screen_subs.push(cx.subscribe_in(
            start,
            window,
            |this: &mut Self, _, ev: &StartEvent, window, cx| match ev {
                StartEvent::Open(p) => this.open_path(&p.clone(), false, window, cx),
                StartEvent::OpenDialog => this.open_project(&OpenProject, window, cx),
            },
        ));
    }

    fn workspace(&self) -> Option<&Entity<Workspace>> {
        match &self.screen {
            Screen::Project(w) => Some(w),
            _ => None,
        }
    }

    // ------------------------------------------------------------ opening

    fn open_project(&mut self, _: &OpenProject, window: &mut Window, cx: &mut Context<Self>) {
        // SH-17: a project folder or its manifest file.
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: false,
            prompt: Some(i18n::t("start.open").into()),
        });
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
        let Some(root) = Project::resolve(path) else {
            self.show_message(PromptLevel::Warning, i18n::t("open.not_a_project"), None, window, cx);
            return;
        };
        if let Some(ws) = self.workspace().cloned() {
            if ws.read(cx).root(cx) == root {
                return;
            }
            // The project open now is closed first, once its writes are flushed.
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
        match Project::open(&root, force) {
            Ok(project) => {
                let title = project.manifest().title.clone();
                let ws = cx.new(|cx| Workspace::new(project, window, cx));
                // Not known yet: the manuscript is counted in the background (AR-22).
                let chars = ws.update(cx, |w, cx| w.manuscript_chars(cx));
                let mut recent = RecentList::load();
                recent.touch(&root, &title, chars);
                let _ = recent.save();
                self.screen_subs.clear();
                self.screen_subs.push(cx.subscribe_in(
                    &ws,
                    window,
                    |this: &mut Self, _, ev: &WorkspaceEvent, window, cx| match ev {
                        WorkspaceEvent::OpenSettings => this.open_settings(&OpenSettings, window, cx),
                        WorkspaceEvent::Close => this.close_project(&CloseProject, window, cx),
                    },
                ));
                window.set_window_title(&format!("{title} — {}", i18n::t("app.name")));
                self.screen = Screen::Project(ws);
                self.settings = None;
                cx.notify();
            }
            Err(OpenError::Locked(LockError::OtherHost(info))) => {
                // AS-14: another computer's lock; "Open anyway" after a warning.
                let msg = i18n::t_args(
                    "open.locked_other",
                    &[("host", &info.host), ("time", &i18n::format_timestamp(&info.time))],
                );
                let answers = [i18n::t("open.anyway"), i18n::t("common.cancel")];
                let answers: Vec<&str> = answers.iter().map(|s| s.as_str()).collect();
                let rx =
                    window.prompt(PromptLevel::Warning, &msg, Some(&i18n::t("open.locked_other_detail")), &answers, cx);
                let root = root.clone();
                cx.spawn_in(window, async move |this, cx| {
                    if rx.await == Ok(0) {
                        let _ = this
                            .update_in(cx, |app: &mut RuqokuApp, window, cx| app.open_path(&root, true, window, cx));
                    }
                })
                .detach();
            }
            Err(OpenError::Locked(LockError::HeldHere(info))) => {
                // SH-19: refused, naming the lock holder.
                let msg = i18n::t_args(
                    "open.locked",
                    &[
                        ("host", &info.host),
                        ("pid", &info.pid.to_string()),
                        ("time", &i18n::format_timestamp(&info.time)),
                    ],
                );
                self.show_message(PromptLevel::Warning, msg, None, window, cx);
            }
            Err(OpenError::NewerFormat { written_by, .. }) => {
                self.show_message(
                    PromptLevel::Warning,
                    i18n::t_args("open.newer", &[("version", &written_by)]),
                    None,
                    window,
                    cx,
                );
            }
            Err(OpenError::NotAProject) => {
                self.show_message(PromptLevel::Warning, i18n::t("open.not_a_project"), None, window, cx)
            }
            Err(e) => self.show_message(
                PromptLevel::Critical,
                i18n::t_args("open.failed", &[("error", &e.to_string())]),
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
        let ok = i18n::t("common.ok");
        drop(window.prompt(level, &msg, detail.as_deref(), &[ok.as_str()], cx));
    }

    // ------------------------------------------------------------ closing (AS-7, AS-8)

    /// Flushes the open project on the background executor (AR-21), then
    /// runs `then`; with no project open, runs it at once. While writes fail
    /// it asks first (AS-7): save a copy elsewhere, discard them and go on, or
    /// stay. A request made while a flush is under way replaces that flush's
    /// `then`, so the latest one wins.
    fn flush_then(
        &mut self,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ws) = self.workspace().cloned() else { return then(self, window, cx) };
        if self.discard_ok {
            return then(self, window, cx);
        }
        if self.after_flush.replace(Box::new(then)).is_some() {
            return;
        }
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
        let Some(then) = self.after_flush.take() else { return };
        // A composition started while the flush ran is committed and queued too (AS-8).
        ws.update(cx, |w, cx| w.commit_compositions(window, cx));
        match r {
            // Typing went on during the flush: flush that too before going on.
            Ok(()) if ws.read(cx).queue(cx).status() != SaveStatus::Saved => self.flush_then(then, window, cx),
            Ok(()) => then(self, window, cx),
            Err(failures) => self.ask_failing(ws, &failures, then, window, cx),
        }
    }

    fn ask_failing(
        &mut self,
        ws: &Entity<Workspace>,
        failures: &[Failure],
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let msg = i18n::t("quit.failing");
        let detail =
            failures.iter().map(|f| format!("{}: {}", f.path.display(), f.error)).collect::<Vec<_>>().join("\n");
        let answers = [i18n::t("quit.save_copy"), i18n::t("quit.discard"), i18n::t("common.cancel")];
        let answers: Vec<&str> = answers.iter().map(|s| s.as_str()).collect();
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

    /// The start screen in place of the project. Dropping the project
    /// releases its lock; its writes were flushed before.
    fn show_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ws) = self.workspace().cloned() {
            let (root, title, chars) = ws.update(cx, |w, cx| (w.root(cx), w.title(cx), w.manuscript_chars(cx)));
            let mut recent = RecentList::load();
            recent.update_count(&root, &title, chars);
            let _ = recent.save();
        }
        self.discard_ok = false;
        let start = cx.new(StartScreen::new);
        self.watch_start(&start, window, cx);
        self.screen = Screen::Start(start);
        self.settings = None;
        window.set_window_title(&i18n::t("app.name"));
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

    /// Window close request: refused until the writes are flushed, after
    /// which the window closes itself (AS-7).
    pub fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.workspace().is_none() || self.discard_ok {
            return true;
        }
        self.flush_then(|_, window, _| window.remove_window(), window, cx);
        false
    }

    fn new_project(&mut self, _: &NewProject, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_then(
            |app, window, cx| {
                if app.workspace().is_some() {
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

    // ------------------------------------------------------------ settings

    fn open_settings(&mut self, _: &OpenSettings, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            return;
        }
        let project = self.workspace().map(|w| w.read(cx).project().downgrade());
        let page = cx.new(|cx| SettingsPage::new(project, window, cx));
        self._subs.push(cx.subscribe_in(
            &page,
            window,
            |this: &mut Self, _, ev: &SettingsEvent, window, cx| match ev {
                SettingsEvent::Close => this.close_settings(&CloseSettings, window, cx),
                // Open documents follow the settings through the project (AR-20).
                SettingsEvent::Changed => {
                    theme::apply(Some(window), cx);
                    cx.notify();
                }
            },
        ));
        page.read(cx).focus_handle(cx).focus(window, cx);
        self.settings = Some(page);
        cx.notify();
    }

    fn close_settings(&mut self, _: &CloseSettings, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.take().is_some() {
            if let Some(ws) = self.workspace().cloned() {
                ws.update(cx, |w, cx| w.restore_focus(window, cx));
            }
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match (&self.settings, &self.screen) {
            (Some(s), _) => s.clone().into_any_element(),
            (None, Screen::Start(s)) => s.clone().into_any_element(),
            (None, Screen::Project(w)) => w.clone().into_any_element(),
        };
        div()
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::open_project))
            .on_action(cx.listener(Self::new_project))
            .on_action(cx.listener(Self::close_project))
            .on_action(cx.listener(Self::quit))
            .on_action(cx.listener(Self::open_settings))
            .on_action(cx.listener(Self::close_settings))
            .size_full()
            .font_family(cx.global::<UiFont>().0.clone())
            .child(content)
    }
}

/// The interface font family (§18.5).
pub struct UiFont(pub gpui_kit::SharedString);
impl gpui_kit::Global for UiFont {}

/// Installs the default keys with the user's from `keymap.toml` on top
/// (SH-23). What cannot be applied is logged and kept for Settings (AR-18).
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

/// Starts the application.
pub fn run() {
    let app = gpui_kit::application().with_assets(gpui_kit::assets::Assets);
    app.run(|cx: &mut App| {
        gpui_kit::init(cx);
        let (settings, err) = AppSettings::load();
        if let Some(e) = err {
            tracing::warn!(error = %e, "settings could not be read; using defaults");
        }
        i18n::set_lang(settings.effective_lang());
        let registry = match FontRegistry::bundled() {
            Some(r) => Arc::new(r),
            None => {
                // FN-1: the bundled fonts are part of the application; without them nothing can be typeset.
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
        cx.set_global(AppFiles(Arc::new(SaveQueue::new())));
        // Settings changed just before quitting are written before the process
        // ends. GPUI waits only briefly for a quit hook's future, so the flush
        // blocks here, as the application exits.
        cx.on_app_quit(|cx| {
            if let Err(f) = cx.global::<AppFiles>().0.flush(Duration::from_secs(5)) {
                tracing::error!(failures = ?f, "application files not saved");
            }
            async {}
        })
        .detach();
        cx.set_global(UiFont(gpui_kit::component::ActiveTheme::theme(cx).font_family.clone()));
        install_keymap(cx);
        theme::apply(None, cx);
        cx.on_action(|_: &Quit, cx: &mut App| cx.quit());
        let bounds = Bounds::centered(None, size(px(1280.0), px(820.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(960.0), px(600.0))),
            ..gpui_kit::component::TitleBar::window_options()
        };
        let opened = gpui_kit::open_window(options, cx, |window, cx| {
            window.set_window_title(&i18n::t("app.name"));
            let view = cx.new(|cx| RuqokuApp::new(window, cx));
            let v = view.clone();
            window.on_window_should_close(cx, move |window, cx| v.update(cx, |app, cx| app.should_close(window, cx)));
            view
        });
        match opened {
            Ok(_) => {}
            Err(e) => {
                tracing::error!(error = %e, "could not open the window");
                cx.quit();
            }
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
