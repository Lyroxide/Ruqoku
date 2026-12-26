mod windows;

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui_kit::{
    App, AppContext, AssetSource, Context, Entity, EntityId, FocusHandle, Focusable, IntoElement, ParentElement,
    PathPromptOptions, PromptButton, PromptLevel, Render, Styled, Subscription, Task, Window, WindowBounds,
    WindowDecorations, WindowOptions, div, prelude::*, px, size,
};

use ruqoku_core::doc::Document;
use ruqoku_core::i18n::Lang;
use ruqoku_core::keymap::{Keymap, Overrides};
use ruqoku_core::lock::LockError;
use ruqoku_core::project::backup::Schedule;
use ruqoku_core::project::{ItemId, ManifestError, OpenError, Project};
use ruqoku_core::recent::{Details, RecentList};
use ruqoku_core::save_queue::{Failure, ProjectRevision, SaveStatus};
use ruqoku_core::settings::AppSettings;
use ruqoku_editor::keymap::{self, ActiveKeymap};
use ruqoku_editor::{EditorConfig, Translate, Typeface};
use ruqoku_text::FontRegistry;
use ruqoku_text::fonts::MappedFile;

use crate::actions::*;
use crate::fonts_ui;
use crate::menus;
use crate::motion;
use crate::placement;
use crate::project::{ProjectEvent, ProjectModel};
use crate::settings_page::{AppFiles, Category, SettingsEvent, SettingsPage, update_settings};
use crate::start::{StartEvent, StartScreen};
use crate::theme;
use crate::widgets;
use crate::workspace::{Workspace, WorkspaceEvent};
pub(crate) use windows::refresh_active;
use windows::{Approval, Launch, ProjectPath};

/// How long after a save the start screen's list is brought up to date, and
/// how long it then waits at a time while something isn't saved.
const REMEMBER: Duration = Duration::from_secs(30);
const UNSAVED: Duration = Duration::from_secs(1);

enum Screen {
    Start(Entity<StartScreen>),
    Project(Entity<Workspace>),
}

enum Close {
    Project,
    Window,
    Quit { send: async_channel::Sender<Approval>, checked: Option<ProjectRevision> },
}

enum ProjectTask {
    Saving(Close),
    BackingUp(Close),
}

pub struct RuqokuApp {
    screen: Screen,
    settings: Option<Entity<SettingsPage>>,
    guide: Option<Entity<crate::guide::Guide>>,
    focus: FocusHandle,
    task: Option<ProjectTask>,
    placed: Option<PathBuf>,
    /// The start screen that was folded away over the book, which so doesn't
    /// come in as a new page as well.
    unfolded: Option<EntityId>,
    /// The project as the list of recent ones last knew it, and the next time
    /// it is told.
    remembered: Option<ProjectRevision>,
    remembering: Option<Task<()>>,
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

/// When the list of recent projects is told of a book.
#[derive(Clone, Copy)]
enum Told<'a> {
    /// It was opened at this folder just now.
    Opened(&'a Path),
    /// It was saved, and stays open.
    Saved,
    Closing,
}

/// Keeps for the start screen what it says of an open book. The list lies
/// outside the book and quotes it, so this is only for a book that is saved.
fn remember(ws: &Entity<Workspace>, told: Told, cx: &mut App) {
    let chars = ws.update(cx, |w, cx| w.manuscript_chars(cx));
    let w = ws.read(cx);
    let (root, title) = (w.root(cx), w.title(cx));
    let at = if let Told::Opened(folder) = told { folder } else { &root };
    let model = w.project().read(cx);
    let project = model.project();
    let scenes = project.manuscript_documents();
    // A pane in a window of its own counts first while that is in front. A
    // board is no scene, so then it is one open beside it, the one listed
    // before, or the first.
    let mut panes = vec![w.active_pane().clone()];
    panes.extend(w.panes());
    for (handle, pane) in w.detached_panes(cx) {
        if cx.active_window() == Some(handle) { panes.insert(0, pane) } else { panes.push(pane) }
    }
    let scene = panes
        .into_iter()
        .filter_map(|pane| pane.read(cx).item().cloned())
        .chain(menus::recent(cx).scene(at).cloned())
        .find(|id| scenes.contains(id))
        .or_else(|| scenes.first().cloned());
    let model = w.project().clone();
    menus::update_recent(cx, |recent| match told {
        Told::Opened(folder) => recent.touch(folder, &title, chars),
        Told::Saved | Told::Closing => recent.update_count(&root, &title, chars),
    });
    let ready = scene.as_ref().is_none_or(|id| model.read(cx).open_doc(id).is_some());
    // Nothing is left to wait for a book that closes.
    if ready || matches!(told, Told::Closing) {
        let body = scene.as_ref().and_then(|id| model.read(cx).current_body(id, cx).ok());
        quote(&model, at, scene.as_ref().zip(body.as_ref()), cx);
    } else if let Some(scene) = scene {
        quote_once_read(ws, at.to_path_buf(), scene, cx);
    }
}

fn quote(model: &Entity<ProjectModel>, at: &Path, scene: Option<(&ItemId, &Document)>, cx: &mut App) {
    let details = Details::new(model.read(cx).project(), scene, cx.lang());
    menus::update_recent(cx, |recent| recent.update_details(at, details));
}

/// Quotes a scene that isn't open yet once the load under way has it, or else
/// from its file, read in the background. What the list said goes on being
/// said until then, and longer if there is text that isn't saved: after that
/// is saved the list is told again.
fn quote_once_read(ws: &Entity<Workspace>, at: PathBuf, scene: ItemId, cx: &mut App) {
    let model = ws.read(cx).project().clone();
    let body = if model.read(cx).is_loading(&scene) {
        let (loaded, body) = async_channel::bounded(1);
        let id = scene.clone();
        let sub = cx.subscribe(&model, move |model, ev: &ProjectEvent, cx| {
            if ev.loaded(&id) {
                let _ = loaded.try_send(model.read(cx).open_doc(&id).map(|doc| doc.read(cx).doc().clone()));
            }
        });
        cx.spawn(async move |_| {
            let body = body.recv().await.ok().flatten();
            drop(sub);
            body
        })
    } else {
        let file = model.read(cx).project().body_file(&scene);
        cx.background_spawn(async move { file.read().ok().map(|b| b.doc) })
    };
    let ws = ws.downgrade();
    cx.spawn(async move |cx| {
        let body = body.await;
        let _ = ws.update(cx, |w, cx| {
            let model = w.project().clone();
            let project = model.read(cx).project();
            if !project.queue().is_pending(&project.text_path(&scene)) {
                quote(&model, &at, body.as_ref().map(|body| (&scene, body)), cx);
            }
        });
    })
    .detach();
}

/// Backups set up for a book before it was converted go on under the name it
/// has since.
fn keep_backups(ws: &Entity<Workspace>, cx: &mut App) {
    if cx.global::<EditorConfig>().settings().backups.is_empty() {
        return;
    }
    let source = ws.read(cx).project().read(cx).backups.clone();
    let Some(earlier) = source.earlier_key() else { return };
    if cx.global::<EditorConfig>().settings().backups.contains_key(&earlier) {
        update_settings(cx, |s| {
            s.move_backups(&earlier, source.key());
        });
    }
}

fn project_to_reopen(recent: &RecentList, reopen_last: bool) -> Option<PathBuf> {
    if !reopen_last {
        return None;
    }
    recent.projects.first().filter(|p| RecentList::exists(p)).map(|p| p.path.clone())
}

impl RuqokuApp {
    fn new(reopen: Option<ProjectPath>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        windows::register(window, cx);
        let start = cx.new(|cx| StartScreen::new(window, cx));
        let mut app = RuqokuApp {
            screen: Screen::Start(start.clone()),
            settings: None,
            guide: None,
            focus: cx.focus_handle(),
            task: None,
            placed: reopen.as_ref().map(|p| p.root.clone()),
            unfolded: None,
            remembered: None,
            remembering: None,
            _subs: Vec::new(),
            screen_subs: Vec::new(),
        };
        app.watch_start(&start, window, cx);
        app.sync_project(window, cx);
        app._subs.push(cx.observe_window_appearance(window, |_, window, cx| theme::apply(Some(window), cx)));
        app._subs.push(cx.observe_global_in::<EditorConfig>(window, |app, window, cx| app.sync_project(window, cx)));
        if let Some(path) = reopen {
            app.open_here(path, false, window, cx);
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
        let title = match &self.screen {
            Screen::Start(_) => name,
            Screen::Project(ws) => format!("{} — {name}", ws.read(cx).title(cx)),
        };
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
            |this: &mut Self, start, ev: &StartEvent, window, cx| {
                match ev {
                    StartEvent::Created(p) => {
                        this.open_path(p, window, cx);
                        // Only the first open of a template selects its first
                        // page. Reopening a project must preserve empty panes.
                        if let Some(ws) = this.workspace() {
                            let project = ws.read(cx).project().read(cx).project();
                            if let Some(id) = project.manuscript_documents().first() {
                                ws.update(cx, |w, cx| w.open_in(0, id, true, window, cx));
                            }
                        }
                    }
                    StartEvent::Open(p) => this.open_path(p, window, cx),
                    StartEvent::History(p) => {
                        this.open_path(p, window, cx);
                        windows::show_history(p, cx);
                    }
                    StartEvent::OpenDialog => return this.open_project(&OpenProject, window, cx),
                }
                if this.workspace().is_some() {
                    this.unfolded = Some(start.entity_id());
                }
            },
        ));
    }

    /// Tells the list of recent projects how far a book has come some time
    /// after it is saved, since the app may never get to close it.
    fn remember_soon(&mut self, ws: &Entity<Workspace>, cx: &mut Context<Self>) {
        let saved = ws.read(cx).queue(cx).saved_revision();
        if self.remembering.is_none() && saved.is_some() && saved != self.remembered {
            self.remember_after(REMEMBER, cx);
        }
    }

    fn remember_after(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.remembering = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            while let Ok(false) = this.update(cx, |app, cx| app.remember_saved(cx)) {
                cx.background_executor().timer(UNSAVED).await;
            }
        }));
    }

    /// Returns false while the book holds something that isn't saved, which
    /// the writer may yet throw away.
    fn remember_saved(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(ws) = self.workspace().cloned() {
            let saved = ws.read(cx).queue(cx).saved_revision();
            if saved.is_none() {
                return false;
            }
            self.remembered = saved;
            remember(&ws, Told::Saved, cx);
        }
        self.remembering = None;
        true
    }

    fn watch_project(&mut self, ws: &Entity<Workspace>, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        windows::set_root(window, Some(root), cx);
        refresh_active(cx);
        self.screen_subs.clear();
        self.screen_subs.push(cx.subscribe_in(
            ws,
            window,
            |this: &mut Self, ws, ev: &WorkspaceEvent, window, cx| match ev {
                WorkspaceEvent::OpenSettings => this.open_settings(&OpenSettings, window, cx),
                WorkspaceEvent::OpenTargets => this.open_settings_at(Some(Category::Targets), window, cx),
                WorkspaceEvent::OpenFocusPresets => this.open_settings_at(Some(Category::Focus), window, cx),
                WorkspaceEvent::OpenEditorSettings => this.open_settings_at(Some(Category::Editor), window, cx),
                WorkspaceEvent::OpenLook => this.open_settings_at(Some(Category::Look), window, cx),
                WorkspaceEvent::BackupDue => {
                    if this.task.is_none() && !windows::quitting(cx) {
                        let model = ws.read(cx).project().clone();
                        model.update(cx, |p, cx| p.start_daily_backup(cx));
                    }
                }
                WorkspaceEvent::Close => this.close_project(&CloseProject, window, cx),
                WorkspaceEvent::Quit => this.quit(&Quit, window, cx),
            },
        ));
        self.remembered = ws.read(cx).queue(cx).saved_revision();
        self.remembering = None;
        self.screen_subs.push(cx.observe(ws, |this: &mut Self, ws, cx| this.remember_soon(&ws, cx)));
    }

    fn workspace(&self) -> Option<&Entity<Workspace>> {
        match &self.screen {
            Screen::Project(w) => Some(w),
            _ => None,
        }
    }

    fn open_project(&mut self, _: &OpenProject, window: &mut Window, cx: &mut Context<Self>) {
        if windows::quitting(cx) {
            return;
        }
        let prompt = Some(cx.t("start.open").into());
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: true, multiple: true, prompt });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = this.update_in(cx, |app, window, cx| {
                    for path in paths {
                        app.open_path(&path, window, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn open_path(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if windows::quitting(cx) {
            return;
        }
        let Some(path) = Project::resolve(path).map(ProjectPath::new) else {
            self.show_message(PromptLevel::Warning, cx.t("open.not_a_project"), None, window, cx);
            return;
        };
        if windows::focus_existing(&path.root, cx) {
            return;
        }
        if windows::occupied(window, cx) {
            windows::launch(Launch::Project(path), cx);
        } else {
            self.open_here(path, false, window, cx);
        }
    }

    fn open_here(&mut self, path: ProjectPath, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        let lang = cx.lang();
        let project = Project::open(&path.folder, force, lang);
        if !matches!(project, Ok(_) | Err(OpenError::Locked(LockError::OtherHost(_)))) {
            windows::set_root(window, None, cx);
        }
        match project {
            Ok(project) => {
                let ws = cx.new(|cx| Workspace::new(project, window, cx));
                if self.placed.take().as_ref() != Some(&path.root)
                    && let Some(s) = ws.read(cx).window_state()
                {
                    placement::restore_size(s, window, cx);
                }
                keep_backups(&ws, cx);
                remember(&ws, Told::Opened(&path.folder), cx);
                self.unfolded = None;
                self.watch_project(&ws, path.root, window, cx);
                self.screen = Screen::Project(ws);
                self.guide = None;
                self.settings = None;
                self.sync_project(window, cx);
                cx.notify();
            }
            Err(OpenError::Locked(LockError::OtherHost(info))) => {
                windows::set_root(window, Some(path.root.clone()), cx);
                let msg = lang.t_args(
                    "open.locked_other",
                    &[("host", &info.host), ("time", &lang.format_timestamp(info.time))],
                );
                let detail = lang.t("open.locked_other_detail");
                let confirmed = widgets::confirm(&msg, Some(&detail), "open.anyway", window, cx);
                cx.spawn_in(window, async move |this, cx| {
                    let open = confirmed.await;
                    let _ = this.update_in(cx, |app, window, cx| {
                        if open && !windows::quitting(cx) {
                            app.open_here(path, true, window, cx);
                        } else {
                            windows::set_root(window, None, cx);
                        }
                    });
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

    fn window_failed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.activate_window();
        self.show_message(PromptLevel::Critical, cx.t("open.window_failed"), None, window, cx);
    }

    // A compositor can refuse to raise a background window. Keep Quit
    // decisions visible, even when requested from another book's pane.
    fn close_prompt(
        &self,
        level: PromptLevel,
        key: &'static str,
        detail: &str,
        buttons: &[PromptButton],
        window: &mut Window,
        cx: &mut App,
    ) -> impl Future<Output = Option<usize>> + use<> {
        let mut message = cx.t(key);
        let mut host = None;
        if windows::quitting(cx) {
            host = cx.active_window().filter(|h| *h != window.window_handle());
            if let Some(ws) = self.workspace()
                && (host.is_some() || windows::has_other_main(window, cx))
            {
                let title = ws.read(cx).title(cx);
                message = cx.lang().t_args("quit.project_prompt", &[("title", &title), ("message", &message)]);
            }
        }
        let ask = |w: &mut Window, cx: &mut App| w.prompt(level, &message, Some(detail), buttons, cx);
        let rx = host.and_then(|h| h.update(cx, |_, w, cx| ask(w, cx)).ok()).unwrap_or_else(|| {
            window.activate_window();
            ask(window, cx)
        });
        async move { rx.await.ok() }
    }

    fn pending_close(&mut self) -> Option<&mut Close> {
        match self.task.as_mut()? {
            ProjectTask::Saving(then) | ProjectTask::BackingUp(then) => Some(then),
        }
    }

    /// Takes in what is typed in the settings and the book's windows and not
    /// saved yet. Both can still be typed in while a close is under way.
    fn commit_typed(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = &self.settings {
            page.update(cx, |p, cx| p.commit_pending(window, cx));
        }
        if let Some(ws) = self.workspace() {
            ws.update(cx, |ws, cx| ws.commit_compositions(window, cx));
        }
    }

    fn flush_then(&mut self, then: Close, window: &mut Window, cx: &mut Context<Self>) {
        if self.task.is_some() {
            return;
        }
        self.commit_typed(window, cx);
        let Some(ws) = self.workspace().cloned() else { return self.approve(then, false, window, cx) };
        self.task = Some(ProjectTask::Saving(then));
        let flush = ws.update(cx, |w, cx| w.prepare_close(window, cx));
        let generation = ws.read(cx).queue(cx).submission_generation();
        cx.spawn_in(window, async move |this, cx| {
            let r = flush.await;
            let _ = this.update_in(cx, |app, window, cx| app.flushed(&ws, generation, r, window, cx));
        })
        .detach();
    }

    fn flushed(
        &mut self,
        ws: &Entity<Workspace>,
        generation: u64,
        r: Result<(), Vec<Failure>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ProjectTask::Saving(then)) = self.task.take() else { return };
        self.commit_typed(window, cx);
        let queue = ws.read(cx).queue(cx);
        // A failed write can mask a separate conflict on the band.
        // Discarding the failed write must never discard that conflict.
        if let Some(path) = queue.conflicts().into_iter().next() {
            windows::activate(window, &ws.read(cx).title(cx), "quit.conflict_window", cx);
            self.guide = None;
            self.settings = None;
            let notices = ws.update(cx, |w, cx| {
                w.open_compare(path, window, cx);
                w.notices().clone()
            });
            notices.update(cx, |n, cx| n.error(cx.t("save.conflict"), cx));
            cx.notify();
            return;
        }
        match r {
            Ok(()) if queue.status() == SaveStatus::Saved && !ws.read(cx).has_deferred_writes(cx) => {
                self.backup_then(ws, then, window, cx)
            }
            Err(failures) if queue.submission_generation() == generation => {
                self.ask_failing(ws, &failures, then, window, cx);
            }
            _ => self.flush_then(then, window, cx),
        }
    }

    fn backup_then(&mut self, ws: &Entity<Workspace>, then: Close, window: &mut Window, cx: &mut Context<Self>) {
        let queue = ws.read(cx).queue(cx);
        let revision = queue.saved_revision();
        // A late resize needs another session flush, not a second archive
        // of the same project or a second decision to skip its backup.
        if let Close::Quit { checked: Some(checked), .. } = &then
            && revision == Some(*checked)
        {
            return self.approve(then, false, window, cx);
        }
        let model = ws.read(cx).project().read(cx);
        let source = &model.backups;
        let settings = &cx.global::<EditorConfig>().settings().backups;
        let Some(config) = settings.get(source.key()).filter(|b| match b.schedule {
            Schedule::Off => false,
            Schedule::OnClose => true,
            Schedule::Daily => model.daily_due(true, cx).is_some(),
        }) else {
            return self.approve(then, false, window, cx);
        };
        let (source, config) = (source.clone(), config.clone());
        let folder = source.directory(&config.folder);
        self.task = Some(ProjectTask::BackingUp(then));
        self.focus.focus(window, cx);
        cx.notify();
        let work = cx.background_spawn(async move { source.write(&config) });
        cx.spawn_in(window, async move |this, cx| {
            enum Decision { Close, Retry, Cancel }
            let decision = match work.await {
                Ok(saved) => {
                    if let Some(error) = saved.cleanup_error {
                        let Ok(rx) = this.update_in(cx, |app, window, cx| {
                            let detail = format!("{}\n{error}", folder.display());
                            let ok = PromptButton::ok(cx.t("common.ok"));
                            app.close_prompt(PromptLevel::Warning, "backup.cleanup", &detail, &[ok], window, cx)
                        }) else {
                            return;
                        };
                        let _ = rx.await;
                    }
                    Decision::Close
                }
                Err(error) => {
                    let Ok(rx) = this.update_in(cx, |app, window, cx| {
                        let detail = format!("{}\n{}", folder.display(), error.message(cx.lang()));
                        let buttons = [
                            PromptButton::new(cx.t("backup.retry")),
                            PromptButton::new(cx.t("backup.skip")),
                            PromptButton::cancel(cx.t("common.cancel")),
                        ];
                        app.close_prompt(PromptLevel::Warning, "backup.failed", &detail, &buttons, window, cx)
                    }) else {
                        return;
                    };
                    match rx.await {
                        Some(0) => Decision::Retry,
                        Some(1) => Decision::Close,
                        _ => Decision::Cancel,
                    }
                }
            };
            let _ = this.update_in(cx, |app, window, cx| {
                let Some(ProjectTask::BackingUp(then)) = app.task.take() else { return };
                cx.notify();
                // The main window was busy, but an editor on another screen
                // could still have started a composition during the backup.
                app.commit_typed(window, cx);
                match decision {
                    Decision::Close if revision.is_some() && queue.saved_revision() == revision => {
                        app.restore_focus(window, cx);
                        app.approve(then, false, window, cx);
                    }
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
        then: Close,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lang = cx.lang();
        let detail = failures
            .iter()
            .map(|f| format!("{}: {}", f.path.display(), f.error.message(lang)))
            .collect::<Vec<_>>()
            .join("\n");
        // Of what wasn't read there is nothing to copy yet.
        let copy = !ws.read(cx).queue(cx).failing_paths().is_empty();
        let answers = [
            PromptButton::new(lang.t(if copy { "quit.save_copy" } else { "backup.retry" })),
            PromptButton::new(lang.t("quit.discard")),
            PromptButton::cancel(lang.t("common.cancel")),
        ];
        let rx = self.close_prompt(PromptLevel::Critical, "quit.failing", &detail, &answers, window, cx);
        // The prompt is modal in just one window. Keep the decision
        // pending in the project that owns the failed write.
        self.task = Some(ProjectTask::Saving(then));
        let ws = ws.clone();
        let queue = ws.read(cx).queue(cx);
        let generation = queue.submission_generation();
        cx.spawn_in(window, async move |this, cx| {
            let answer = rx.await;
            let _ = this.update_in(cx, |app, window, cx| {
                let Some(ProjectTask::Saving(then)) = app.task.take() else { return };
                match answer {
                    Some(0) if copy => ws.update(cx, |w, cx| w.save_copy_elsewhere(window, cx)),
                    Some(0) => app.flush_then(then, window, cx),
                    Some(1) => {
                        // A newer edit in another window wasn't part of
                        // the warning, even if it was to the same file.
                        app.commit_typed(window, cx);
                        if queue.submission_generation() == generation && queue.conflicts().is_empty() {
                            app.approve(then, true, window, cx);
                        } else {
                            app.flush_then(then, window, cx);
                        }
                    }
                    _ => {}
                }
            });
        })
        .detach();
    }

    fn approve(&mut self, then: Close, discard: bool, window: &mut Window, cx: &mut Context<Self>) {
        match then {
            Close::Quit { send, .. } => {
                let queue = self.workspace().map(|ws| ws.read(cx).queue(cx));
                let generation = queue.as_ref().map_or(0, |q| q.submission_generation());
                let checked = if discard { None } else { queue.and_then(|q| q.saved_revision()) };
                let _ = send.try_send(Approval { generation, discard, checked });
            }
            Close::Project => self.finish_close(!windows::has_other_main(window, cx), discard, window, cx),
            Close::Window => self.finish_close(false, discard, window, cx),
        }
    }

    fn still_ready(&self, approval: Approval, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.commit_typed(window, cx);
        let Some(ws) = self.workspace() else { return true };
        let queue = ws.read(cx).queue(cx);
        if queue.submission_generation() != approval.generation {
            return false;
        }
        // The warning told of what was still being read. Waiting for it again
        // would only bring the warning back.
        match approval.discard {
            true => queue.conflicts().is_empty(),
            false => queue.status() == SaveStatus::Saved && !ws.read(cx).has_deferred_writes(cx),
        }
    }

    fn finish_close(&mut self, show_start: bool, discard: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ws) = self.workspace().cloned() {
            if discard {
                // The open texts still hold what is thrown away here, so the
                // list goes on saying what it said.
                ws.read(cx).queue(cx).discard_failing();
            } else {
                // The scene can be in one of the windows closed below.
                remember(&ws, Told::Closing, cx);
            }
            ws.update(cx, |w, cx| w.close_detached(cx));
        }
        if !show_start {
            window.remove_window();
            return;
        }
        windows::set_root(window, None, cx);
        refresh_active(cx);
        self.remembering = None;
        let start = cx.new(|cx| StartScreen::new(window, cx));
        self.watch_start(&start, window, cx);
        self.screen = Screen::Start(start);
        self.guide = None;
        self.settings = None;
        self.sync_project(window, cx);
        cx.notify();
    }

    fn close_project(&mut self, _: &CloseProject, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace().is_some() && !windows::quitting(cx) {
            self.flush_then(Close::Project, window, cx);
        }
    }

    fn quit(&mut self, _: &Quit, _: &mut Window, cx: &mut Context<Self>) {
        windows::quit(cx);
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
        if windows::quitting(cx) {
            return false;
        }
        if self.workspace().is_none() {
            return true;
        }
        self.flush_then(Close::Window, window, cx);
        false
    }

    fn new_project(&mut self, _: &NewProject, window: &mut Window, cx: &mut Context<Self>) {
        if windows::quitting(cx) {
            return;
        }
        if windows::occupied(window, cx) {
            windows::launch(Launch::New, cx);
        } else {
            self.show_new_form(window, cx);
        }
    }

    fn show_new_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.guide = None;
        self.settings = None;
        if let Screen::Start(s) = &self.screen {
            s.update(cx, |s, cx| s.show_new_form(window, cx));
        }
        cx.notify();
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
                SettingsEvent::ProjectRenamed => {
                    this.sync_project(window, cx);
                    this.remember_after(UNSAVED, cx);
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
                                n.done(msg, cx);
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
        self.open_path(&a.path, window, cx);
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
            let project = self.workspace().is_some();
            self.guide = Some(cx.new(|cx| crate::guide::Guide::new(project, window, cx)));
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
        motion::rest_carets(cx);
        if matches!(self.task, Some(ProjectTask::BackingUp(_))) {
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
                .child(cx.t("backup.working"));
        }
        let (screen, content) = match (&self.guide, &self.settings, &self.screen) {
            (Some(g), _, _) => (g.entity_id(), g.clone().into_any_element()),
            (_, Some(s), _) => (s.entity_id(), s.clone().into_any_element()),
            (_, _, Screen::Start(s)) => (s.entity_id(), crate::start::screen(s, window, cx).into_any_element()),
            (_, _, Screen::Project(w)) => {
                (self.unfolded.unwrap_or_else(|| w.entity_id()), w.clone().into_any_element())
            }
        };
        let remaining = motion::change("screen", Some(screen), motion::PAGE, window, cx);
        // The jacket arrives in its own way.
        let on_start = matches!(&self.screen, Screen::Start(s) if s.entity_id() == screen);
        let remaining = if on_start { 0.0 } else { remaining };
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

/// The interface's font: the bundled gothic the writer chose, its Latin from a
/// face of its own. Without it GPUI substitutes the system's fonts, and Japanese
/// would be drawn a pixel or two low by whatever CJK face the system offers. Set
/// it on every root the window draws, the prompt's too, which lies outside the
/// app's view.
pub(crate) fn interface_font(cx: &App) -> gpui_kit::Font {
    Typeface::Gothic.font(cx)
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

/// The bundled families the interface sets text in, under their own names.
const INTERFACE_FAMILIES: [&str; 5] = ["biz-udgothic", "noto-sans-jp", "noto-serif-jp", "zen-old-mincho", "klee-one"];

/// The face whose Latin the interface's gothic takes, as it lies in the fonts' folder.
const LATIN_SOURCE: &str = "noto-sans-jp/NotoSansJP-Regular.otf";

/// The files of [`Typeface`]'s faces, mapped for as long as the process runs:
/// the framework keeps every font it is given that long.
static INTERFACE_FACES: LazyLock<Vec<MappedFile>> = LazyLock::new(|| {
    let Some(dir) = ruqoku_text::fonts::assets_dir().map(|d| d.join("fonts")) else { return Vec::new() };
    let families = ruqoku_text::fonts::BUNDLED.iter().filter(|family| INTERFACE_FAMILIES.contains(&family.id));
    let paths = families.flat_map(|family| family.files.iter().map(|(_, file)| dir.join(family.id).join(file)));
    // Their line box is the kanji's own, so Japanese sits level with the
    // icons and Latin beside it rather than a pixel low.
    let whole = paths.filter_map(|path| ruqoku_text::fonts::with_typo_line_metrics(&path).ok());
    whole.chain(ruqoku_text::fonts::latin_face(&dir.join(LATIN_SOURCE))).collect()
});

/// Gives the framework [`INTERFACE_FACES`] under their own family names; the
/// editor registers the same files under private names of its own.
fn register_interface_faces(cx: &mut App) {
    let data = INTERFACE_FACES.iter().map(|face| std::borrow::Cow::Borrowed(&**face)).collect();
    if let Err(e) = cx.text_system().add_fonts(data) {
        tracing::error!(error = %e, "the interface's Japanese faces were not registered");
    }
    #[cfg(target_os = "linux")]
    {
        let Some(path) = ruqoku_text::fonts::assets_dir().map(|d| d.join(ruqoku_text::fonts::EMOJI_FILE)) else { return };
        cx.defer(move |cx| {
            if cx.text_system().all_font_names().iter().any(|name| name == "Noto Color Emoji") {
                return;
            }
            let read = cx.background_spawn(async move { MappedFile::open(&path) });
            cx.spawn(async move |cx| match read.await {
                Ok(font) => {
                    let bytes: &'static [u8] = Box::leak(Box::new(font));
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

fn load_keymap(platform: ruqoku_core::keymap::Platform) -> Keymap {
    let (overrides, unreadable) = Overrides::load();
    let mut resolved = Keymap::new(platform, &overrides);
    if let Some(p) = unreadable {
        resolved.report(p);
    }
    resolved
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
        BookmarkPlus,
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
        ZoomOut,
        ListChevronsUpDown,
        ListChevronsDownUp,
        Globe,
        Tag,
        CircleDashed,
        Contrast,
        FolderPlus,
        LogOut,
        RotateCcwClock,
        LifeBuoy,
        ListChecks,
        ListFilter,
        Lock,
        IdCard,
        Type,
        PenLine,
        PencilLine,
        Target,
        Focus,
        Keyboard,
        Download,
        LocateFixed,
        Link,
        Unlink,
        ArrowUpRight,
        ArrowRightLeft,
        CornerDownRight,
        ArrowDownLeft,
        BookOpen,
        Book,
        CalendarDays,
        ChartNoAxesColumn,
        Circle,
        CircleCheck,
        Columns2,
        Contact,
        CornerDownLeft,
        Droplet,
        EyeOff,
        FileInput,
        FilePlus,
        FileType,
        GripHorizontal,
        LayoutTemplate,
        LockOpen,
        PanelsTopLeft,
        PictureInPicture2,
        Printer,
        Replace,
        Rows2,
        Rows3,
        ScrollText,
        Settings2,
        SlidersHorizontal,
        Share,
        Sprout,
        Square,
        StickyNote,
        Undo2,
        X,
        Pencil,
        Copy,
        Check,
        Scissors,
        Tags,
        Milestone,
        Glasses,
        Highlighter,
        Quote,
        ChevronsUp,
        ChevronsDown,
        TextAlignJustify,
        Languages,
        Palette,
        Sun,
        Moon,
        SunMoon,
        Monitor,
        Terminal,
        ListOrdered
    ]
);

struct AppAssets;

/// The start screen uses the whole seal (scripts/logo.py) and the brush
/// and ink flecks from scripts/enso.py. The chrome uses just 刻.
pub(crate) const SEAL: &str = "ruqoku/logo.svg";
pub(crate) const APP_ICON: &str = "ruqoku/icon.png";
pub(crate) const ENSO: &str = "ruqoku/enso.svgz";
pub const SEAL_MARK: &str = "ruqoku/seal-mark.svg";

pub(crate) const TUCK: &str = "ruqoku/tuck.svg";
pub(crate) const COMMENT: &str = "ruqoku/comment.svg";
pub(crate) const SNAPSHOT: &str = "ruqoku/snapshot.svg";

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        let own: Option<&'static [u8]> = match path {
            SEAL => Some(include_bytes!("../../../docs/src/assets/logo.svg")),
            APP_ICON => Some(include_bytes!("../../../packaging/icons/ruqoku.png")),
            ENSO => Some(include_bytes!("../../../assets/icons/enso.svgz")),
            SEAL_MARK => Some(include_bytes!("../../../assets/icons/ruqoku-mark.svg")),
            TUCK => Some(include_bytes!("../../../assets/icons/tuck.svg")),
            COMMENT => Some(include_bytes!("../../../assets/icons/comment.svg")),
            SNAPSHOT => Some(include_bytes!("../../../assets/icons/snapshot.svg")),
            _ => None,
        };
        if let Some(bytes) = own {
            return Ok(Some(std::borrow::Cow::Borrowed(bytes)));
        }
        if let Some(stamp) = crate::stamp::load(path) {
            return Ok(Some(std::borrow::Cow::Owned(stamp)));
        }
        let icon = match ExtraIcons.load(path)? {
            Some(bytes) => Some(bytes),
            None => gpui_kit::assets::Assets.load(path)?,
        };
        Ok(icon.map(thinned))
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<gpui_kit::SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

/// Lucide draws with a line 2 wide on its grid of 24, which is heavy beside
/// the interface's thin type. Icons drawn with another line keep it. GPUI asks
/// for an icon only once per size.
fn thinned(svg: std::borrow::Cow<'static, [u8]>) -> std::borrow::Cow<'static, [u8]> {
    const HEAVY: &str = "stroke-width=\"2\"";
    let drawn = std::str::from_utf8(&svg).ok().filter(|s| s.contains(HEAVY));
    let thin = drawn.map(|s| s.replace(HEAVY, "stroke-width=\"1.5\""));
    thin.map_or(svg, |s| std::borrow::Cow::Owned(s.into_bytes()))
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

pub(crate) fn window_options(bounds: WindowBounds, min: (f32, f32)) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(bounds),
        window_min_size: Some(size(px(min.0), px(min.1))),
        app_id: Some("ruqoku".into()),
        // A tiling compositor can grant a server frame and draw nothing,
        // leaving the title bar without buttons. Draw our own on Linux.
        window_decorations: cfg!(target_os = "linux").then_some(WindowDecorations::Client),
        ..gpui_kit::component::TitleBar::window_options()
    }
}

pub fn run(projects: impl IntoIterator<Item = PathBuf>) {
    let app = gpui_kit::application().with_assets(AppAssets);
    // Finder can send the document before the window exists, or to an
    // already running app. Use the same lock and save path as File > Open.
    let (send, opens) = async_channel::unbounded();
    for path in projects {
        let _ = send.try_send(path);
    }
    app.on_open_urls(move |urls| {
        for path in urls.iter().filter_map(|s| local_file_url(s)) {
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
        register_interface_faces(cx);
        #[cfg(target_os = "linux")]
        theme::ask_system(cx);
        theme::apply(None, cx);
        crate::motion::follow_system(cx);
        let platform = keymap::platform(cx);
        let reopen_last = opens.is_empty() && cx.global::<EditorConfig>().settings().reopen_last;
        windows::install(cx);
        cx.spawn(async move |cx| {
            // Let the platform process startup events, including the input
            // method connection, before restored editors request focus.
            let (keys, recent, reopen) = cx
                .background_spawn(async move {
                    let keys = load_keymap(platform);
                    let recent = RecentList::load();
                    let reopen = project_to_reopen(&recent, reopen_last);
                    (keys, recent, reopen)
                })
                .await;
            cx.update(|cx| {
                keymap::install(keys, cx);
                for p in cx.global::<ActiveKeymap>().keymap().problems() {
                    tracing::warn!(problem = %p, "a key binding was not applied");
                }
                menus::set_recent(&recent, cx);
                match opens.try_recv().ok().or(reopen) {
                    Some(path) => windows::open_external(path, cx),
                    None => windows::launch(Launch::Start, cx),
                }
            });
            // Opening a file is an application request, even after the
            // original window has been closed.
            while let Ok(path) = opens.recv().await {
                cx.update(|cx| windows::open_external(path, cx));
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
    use ruqoku_core::workspace::WorkspaceState;

    #[test]
    fn desktop_open_only_accepts_local_files_and_decodes_the_name() {
        let path = std::env::temp_dir().join("原稿 #1").join("project.toml");
        let url = url::Url::from_file_path(&path).unwrap();
        assert_eq!(local_file_url(url.as_str()), Some(path));
        for input in ["https://example.org/project.toml", "file://remote/share/project.toml", "file:///a#b"] {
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
        // Every one the sources name, too.
        fn sources(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() { sources(&path, out) } else { out.push(path) }
            }
        }
        let bundled: std::collections::HashSet<String> = AppAssets
            .list("icons")
            .unwrap()
            .iter()
            .map(|path| path.trim_start_matches("icons/").trim_end_matches(".svg").replace('-', ""))
            .collect();
        let mut files = Vec::new();
        sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            for prefix in ["AssetIcon::", "Glyph::", "assets::IconName::"] {
                for (at, _) in text.match_indices(prefix) {
                    let name: String = text[at + prefix.len()..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
                    if !name.starts_with(|c: char| c.is_ascii_uppercase()) || name == "ALL" {
                        continue;
                    }
                    let known = bundled.contains(&name.to_ascii_lowercase());
                    assert!(known, "{name}, named in {}, is not bundled", file.display());
                }
            }
        }
        let item_icons = crate::widgets::ITEM_ICONS.iter().map(|(_, glyph, _)| *glyph);
        for icon in named.into_iter().chain(item_icons) {
            let path = icon.path();
            assert!(AppAssets.load(&path).unwrap().is_some(), "{path} is not bundled");
        }
        for path in [SEAL, APP_ICON, ENSO, COMMENT] {
            assert!(AppAssets.load(path).unwrap().is_some(), "{path} is not bundled");
        }
    }

    #[test]
    fn icons_are_drawn_with_a_thin_line() {
        let load = |path: &str| String::from_utf8(AppAssets.load(path).unwrap().unwrap().into_owned()).unwrap();
        for icon in [IconName::Search, IconName::ChevronDown, IconName::ListOrdered] {
            let svg = load(&icon.path());
            assert!(svg.contains("stroke-width=\"1.5\"") && !svg.contains("stroke-width=\"2\""), "{svg}");
        }
        assert!(load(TUCK).contains("stroke-width=\"1.5\""), "the app's own icons sit beside them");
        let close = load(&IconName::WindowClose.path());
        assert!(close.contains("stroke-width=\"1\""), "a window's buttons are drawn as they are");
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
            app.watch_project(&ws, root.canonicalize().unwrap(), window, cx);
            app.screen = Screen::Project(ws);
            app
        });
        cx.run_until_parked();
        (window, source.directory(&folder))
    }

    fn detached_editor(
        main: gpui_kit::WindowHandle<RuqokuApp>,
        cx: &mut gpui_kit::TestAppContext,
    ) -> (gpui_kit::AnyWindowHandle, Entity<crate::pane::Pane>) {
        use crate::tree::{PaneTarget, TreeEvent};
        use ruqoku_core::project::{ItemKind, Place};

        let ws = main.update(cx, |app, _, _| app.workspace().unwrap().clone()).unwrap();
        let (tree, project) = ws.read_with(cx, |ws, _| (ws.tree().clone(), ws.project().clone()));
        let id = project.update(cx, |m, cx| {
            let parent = m.project().manifest().manuscript.clone();
            m.command(cx, |p| p.create_item(ItemKind::Text, "A", Place::LastIn(parent)).unwrap())
        });
        tree.update(cx, |_, cx| cx.emit(TreeEvent::OpenIn { items: vec![id], target: PaneTarget::NewWindow }));
        cx.run_until_parked();
        ws.read_with(cx, |ws, cx| ws.detached_panes(cx).pop().unwrap())
    }

    #[gpui_kit::test]
    fn detached_quit_waits_for_saves_and_cancel_keeps_both_windows_usable(cx: &mut gpui_kit::TestAppContext) {
        use ruqoku_core::save_queue::Folder;

        let temp = tempfile::tempdir().unwrap();
        let (main, _) = backup_window(&temp, Schedule::Off, cx);
        let (child, pane) = detached_editor(main, cx);
        let (queue, root) = main.update(cx, |app, _, cx| {
            let ws = app.workspace().unwrap().read(cx);
            (ws.queue(cx), ws.root(cx))
        }).unwrap();
        let path = root.join(".ruqoku/absent/pending");
        queue.write_now(&path, Folder::Existing, b"edited".to_vec());
        child.update(cx, |_, w, cx| {
            w.activate_window();
            w.draw(cx).clear(cx);
            w.dispatch_action(Box::new(Quit), cx);
        }).unwrap();
        cx.run_until_parked();
        assert!(cx.has_pending_prompt());
        child.update(cx, |_, w, cx| w.dispatch_action(Box::new(Quit), cx)).unwrap();
        cx.run_until_parked();
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        assert!(!cx.has_pending_prompt(), "one decision covers both quit requests");
        assert_eq!(cx.update(|cx| cx.windows().len()), 2);
        assert!(main.update(cx, |app, _, _| app.workspace().is_some()).unwrap());
        child.update(cx, |_, w, cx| w.dispatch_action(Box::new(Find), cx)).unwrap();
        cx.run_until_parked();
        assert!(pane.read_with(cx, |p, _| p.find_open()));
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        main.update(cx, |app, w, cx| assert!(!app.should_close(w, cx))).unwrap();
        cx.run_until_parked();
        assert!(!cx.has_pending_prompt(), "save status after retry: {:?}", queue.status());
        assert_eq!(std::fs::read(path).unwrap(), b"edited");
        assert!(cx.update(|cx| cx.windows().is_empty()));
    }

    #[gpui_kit::test]
    fn detached_edit_after_a_failure_is_not_discarded_by_the_old_prompt(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::EntityInputHandler;
        use ruqoku_core::save_queue::Folder;

        let temp = tempfile::tempdir().unwrap();
        let (main, _) = backup_window(&temp, Schedule::Off, cx);
        let (child, pane) = detached_editor(main, cx);
        let editor = pane.read_with(cx, |p, _| p.editor().unwrap().clone());
        let path = main.update(cx, |app, w, cx| {
            let ws = app.workspace().unwrap().read(cx);
            let failed = ws.root(cx).join(".ruqoku/absent/pending");
            ws.queue(cx).write_now(&failed, Folder::Existing, b"failed".to_vec());
            let path = ws.project().read(cx).project().text_path(pane.read(cx).item().unwrap());
            assert!(!app.should_close(w, cx));
            path
        }).unwrap();
        cx.run_until_parked();
        assert!(cx.has_pending_prompt());
        child.update(cx, |_, w, cx| {
            editor.update(cx, |e, cx| e.replace_and_mark_text_in_range(None, "雪", None, w, cx));
        }).unwrap();
        cx.simulate_prompt_answer("Close without saving");
        cx.run_until_parked();
        assert_eq!(std::fs::read_to_string(path).unwrap().trim(), "雪");
        assert!(cx.has_pending_prompt(), "the original failure still needs a decision");
        cx.simulate_prompt_answer("Close without saving");
        cx.run_until_parked();
        assert!(cx.update(|cx| cx.windows().is_empty()));
    }

    #[gpui_kit::test]
    fn failed_backup_can_cancel_then_retry_close_once(cx: &mut gpui_kit::TestAppContext) {
        let temp = tempfile::tempdir().unwrap();
        let (window, dir) = backup_window(&temp, Schedule::OnClose, cx);
        let (child, _) = detached_editor(window, cx);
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
        assert!(child.update(cx, |_, _, _| ()).is_ok());
        close(cx);
        std::fs::create_dir(dir.parent().unwrap()).unwrap();
        cx.simulate_prompt_answer("Retry");
        cx.run_until_parked();
        assert!(window.update(cx, |_, _, _| ()).is_err());
        assert!(child.update(cx, |_, _, _| ()).is_err());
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
    fn backups_go_on_for_a_book_that_was_converted(cx: &mut gpui_kit::TestAppContext) {
        let temp = tempfile::tempdir().unwrap();
        let (window, _) = backup_window(&temp, Schedule::Daily, cx);
        let ws = window.update(cx, |app, _, _| app.workspace().unwrap().clone()).unwrap();
        cx.update(|cx| {
            let mut files = AppFiles::load(temp.path().join("settings.toml"), temp.path().join("keymap.toml")).0;
            files.recent = temp.path().join("recent.json");
            cx.set_global(files);
        });
        let (now, root) =
            ws.read_with(cx, |ws, cx| (ws.project().read(cx).backups.key().to_owned(), ws.root(cx)));
        let earlier = "0123456789abcdef01234567";
        let set_up = |cx: &mut gpui_kit::TestAppContext| {
            cx.update(|cx| keep_backups(&ws, cx));
            cx.update(|cx| cx.global::<EditorConfig>().settings().backups.clone())
        };
        let before = set_up(cx);
        assert_eq!(before.keys().collect::<Vec<_>>(), [&now]);
        cx.update_global::<EditorConfig, _>(|config, _| {
            config.update_settings(|s| {
                let it = s.backups.remove(&now).unwrap();
                s.backups.insert(earlier.to_owned(), it);
            });
        });
        assert_eq!(set_up(cx).keys().collect::<Vec<_>>(), [earlier], "nothing says it is this book's");
        std::fs::create_dir_all(root.join(".ruqoku")).unwrap();
        std::fs::write(root.join(".ruqoku/backup-key"), format!("{now}\n{earlier}\n")).unwrap();
        assert_eq!(set_up(cx), before);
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
