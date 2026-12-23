//! Main windows own their projects. The application only keeps weak routes
//! to them, plus reservations while GPUI is creating new windows.

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Context, Global, WeakEntity, Window, component::WindowExt, prelude::*,
};
use ruqoku_core::project::Project;
use ruqoku_core::save_queue::ProjectRevision;
use ruqoku_core::workspace::{MIN_WINDOW, WorkspaceState};
use ruqoku_editor::{EditorConfig, Translate};

use super::{Close, CloseWindow, Quit, RuqokuApp, fonts_ui, placement, window_options};
use crate::discord::Discord;

#[derive(Clone)]
struct Main {
    handle: AnyWindowHandle,
    view: WeakEntity<RuqokuApp>,
    root: Option<PathBuf>,
}

impl Main {
    fn update<T>(
        &self,
        cx: &mut App,
        f: impl FnOnce(&mut RuqokuApp, &mut Window, &mut Context<RuqokuApp>) -> T,
    ) -> Option<T> {
        let view = self.view.upgrade()?;
        self.handle.update(cx, |_, w, cx| view.update(cx, |app, cx| f(app, w, cx))).ok()
    }
}

#[derive(Clone, PartialEq)]
pub(super) enum Launch {
    Start,
    New,
    Project(ProjectPath),
}

/// The folder the writer chose is distinct from the identity we reserve
/// across aliases, especially on Windows where canonical paths use \\?\.
#[derive(Clone, PartialEq)]
pub(super) struct ProjectPath {
    pub folder: PathBuf,
    pub root: PathBuf,
}

impl ProjectPath {
    pub fn new(folder: PathBuf) -> Self {
        let folder = std::path::absolute(&folder).unwrap_or(folder);
        let root = folder.canonicalize().unwrap_or_else(|_| folder.clone());
        Self { folder, root }
    }
}

#[derive(Default)]
struct Windows {
    mains: Vec<Main>,
    opening: Vec<Launch>,
    quitting: bool,
    front: Option<AnyWindowHandle>,
    discord: Discord,
}

impl Global for Windows {}

pub(super) fn install(cx: &mut App) {
    if cx.try_global::<Windows>().is_some() {
        return;
    }
    cx.set_global(Windows::default());
    cx.on_window_closed(|cx, id| {
        cx.global_mut::<Windows>().mains.retain(|m| m.handle.window_id() != id);
        refresh_active(cx);
        if cx.windows().is_empty() && cx.global::<Windows>().opening.is_empty() && !quitting(cx) {
            cx.quit();
        }
    })
    .detach();
    cx.observe_global::<EditorConfig>(refresh_active).detach();
    cx.observe_global::<fonts_ui::SystemCatalogue>(refresh_active).detach();

    // A modal can have focus outside the view's action subtree.
    cx.on_action(|_: &Quit, cx| {
        let active = cx.active_window();
        cx.defer(move |cx| {
            if quitting(cx) {
                return;
            }
            if let Some(handle) = active {
                let _ = handle.update(cx, |_, w, cx| w.close_all_dialogs(cx));
            }
            quit(cx);
        });
    });
    cx.on_action(|_: &CloseWindow, cx| {
        let Some(active) = cx.active_window() else { return };
        cx.defer(move |cx| {
            if quitting(cx) {
                return;
            }
            let Some(main) = owner(active, cx) else { return };
            main.update(cx, |app, w, cx| {
                if main.handle == active {
                    w.close_all_dialogs(cx);
                    app.close_window(&CloseWindow, w, cx);
                } else if let Some(ws) = app.workspace() {
                    ws.update(cx, |ws, cx| ws.close_pane_window(active, w, cx));
                }
            });
        });
    });
}

pub(super) fn register(window: &mut Window, cx: &mut Context<RuqokuApp>) {
    install(cx);
    let main = Main { handle: window.window_handle(), view: cx.weak_entity(), root: None };
    cx.global_mut::<Windows>().mains.push(main);
    cx.observe_window_activation(window, |_, _, cx| refresh_active(cx)).detach();
}

fn owner(handle: AnyWindowHandle, cx: &App) -> Option<Main> {
    let mains = &cx.global::<Windows>().mains;
    mains
        .iter()
        .find(|m| m.handle == handle)
        .or_else(|| {
            mains.iter().find(|m| {
                m.view.upgrade().is_some_and(|view| {
                    view.read(cx).workspace().is_some_and(|ws| ws.read(cx).owns_pane_window(handle))
                })
            })
        })
        .cloned()
}

// Only the front project publishes activity and consumes app-wide notices.
// Defer until focus changes and the owning view's update have both settled.
pub(crate) fn refresh_active(cx: &mut App) {
    if cx.try_global::<Windows>().is_none() {
        return;
    }
    cx.defer(|cx| {
        let main = cx.active_window().and_then(|h| owner(h, cx)).or_else(|| {
            let windows = cx.global::<Windows>();
            windows.mains.iter().find(|m| Some(m.handle) == windows.front).cloned()
        });
        let view = main.as_ref().and_then(|m| m.view.upgrade());
        let project = view.as_ref().and_then(|v| v.read(cx).workspace()).map(|ws| ws.read(cx).project().clone());
        cx.update_global::<Windows, _>(|windows, cx| {
            windows.front = main.map(|m| m.handle);
            windows.discord.follow(project.as_ref(), cx);
        });
        if let Some(view) = view {
            view.update(cx, |app, cx| app.flush_font_notices(cx));
        }
    });
}

pub(super) fn set_root(window: &Window, root: Option<PathBuf>, cx: &mut App) {
    let windows = cx.global_mut::<Windows>();
    if let Some(main) = windows.mains.iter_mut().find(|m| m.handle == window.window_handle()) {
        main.root = root;
    }
}

pub(super) fn has_other_main(window: &Window, cx: &App) -> bool {
    cx.global::<Windows>().mains.iter().any(|m| m.handle != window.window_handle())
}

pub(super) fn occupied(window: &Window, cx: &App) -> bool {
    cx.global::<Windows>().mains.iter().any(|m| m.handle == window.window_handle() && m.root.is_some())
}

pub(super) fn activate(window: &mut Window, title: &str, notice: &'static str, cx: &mut App) {
    window.activate_window();
    // Activation can be asynchronous. If the compositor only signals
    // urgency, identify the destination in the window still in front.
    if let Some(active) = cx.active_window().filter(|h| *h != window.window_handle()) {
        let message = cx.lang().t_args(notice, &[("title", title)]);
        let _ = active.update(cx, |_, w, _| {
            w.on_next_frame(move |w, cx| {
                if cx.active_window() == Some(active) {
                    w.push_notification(message, cx);
                }
            });
        });
    }
}

pub(super) fn focus_existing(root: &Path, cx: &mut App) -> bool {
    let windows = cx.global::<Windows>();
    if let Some(main) = windows.mains.iter().find(|m| m.root.as_deref() == Some(root)).cloned() {
        cx.defer(move |cx| {
            main.update(cx, |app, w, cx| match app.workspace() {
                Some(ws) => activate(w, &ws.read(cx).title(cx), "open.already_open", cx),
                None => w.activate_window(),
            });
        });
        return true;
    }
    windows.opening.iter().any(|intent| matches!(intent, Launch::Project(p) if p.root == root))
}

/// Shows the writing history of the book in `folder`, in whichever window it
/// is open.
pub(super) fn show_history(folder: &Path, cx: &mut App) {
    let Some(root) = Project::resolve(folder).map(|found| ProjectPath::new(found).root) else { return };
    let mains = &cx.global::<Windows>().mains;
    let Some(main) = mains.iter().find(|m| m.root.as_ref() == Some(&root)).cloned() else { return };
    cx.defer(move |cx| {
        main.update(cx, |app, w, cx| {
            let Some(ws) = app.workspace().cloned() else { return };
            // Either would cover it.
            app.guide = None;
            app.settings = None;
            ws.update(cx, |ws, cx| ws.open_writing_history(w, cx));
            cx.notify();
        });
    });
}

pub(super) fn open_external(path: PathBuf, cx: &mut App) {
    if quitting(cx) {
        return;
    }
    let windows = cx.global::<Windows>();
    let start = windows.mains.iter().find(|m| m.root.is_none() && Some(m.handle) == windows.front).cloned();
    if let Some(main) = start {
        main.update(cx, |app, w, cx| {
            w.activate_window();
            app.open_path(&path, w, cx);
        });
    } else {
        let project = ProjectPath::new(Project::resolve(&path).unwrap_or(path));
        if !focus_existing(&project.root, cx) {
            launch(Launch::Project(project), cx);
        }
    }
}

pub(super) fn launch(intent: Launch, cx: &mut App) {
    let windows = cx.global_mut::<Windows>();
    if windows.quitting || windows.opening.contains(&intent) {
        return;
    }
    windows.opening.push(intent.clone());
    let project = match &intent {
        Launch::Project(project) => Some(project.clone()),
        Launch::Start | Launch::New => None,
    };
    let saved = project.as_ref().and_then(|p| WorkspaceState::load(&WorkspaceState::path_in(&p.folder)).window);
    let options = window_options(placement::opening_bounds(saved, cx), MIN_WINDOW);
    let new = intent == Launch::New;
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        let view = cx.new(|cx| RuqokuApp::new(project, window, cx));
        if new {
            view.update(cx, |app, cx| app.show_new_form(window, cx));
        }
        let weak = view.downgrade();
        window.on_window_should_close(cx, move |w, cx| {
            weak.update(cx, |app, cx| app.should_close(w, cx)).unwrap_or(true)
        });
        view
    });
    cx.spawn(async move |cx| {
        let result = opening.await;
        cx.update(|cx| {
            cx.global_mut::<Windows>().opening.retain(|i| *i != intent);
            if let Err(error) = result {
                tracing::error!(%error, "could not open a project window");
                if let Some(main) = cx.global::<Windows>().mains.last().cloned() {
                    main.update(cx, |app, w, cx| app.window_failed(w, cx));
                } else if cx.global::<Windows>().opening.is_empty() {
                    cx.quit();
                    return;
                }
            }
            refresh_active(cx);
            if quitting(cx) && cx.global::<Windows>().opening.is_empty() {
                prepare_quit(cx);
            }
        });
    })
    .detach();
}

pub(super) fn quitting(cx: &App) -> bool {
    cx.global::<Windows>().quitting
}

pub(super) fn quit(cx: &mut App) {
    let windows = cx.global_mut::<Windows>();
    if windows.quitting {
        return;
    }
    windows.quitting = true;
    if windows.opening.is_empty() {
        // Release the requesting view before joining any close it owns.
        cx.defer(prepare_quit);
    }
}

/// A discard decision, like a completed backup, applies only to the edits
/// that were present when the decision was made.
#[derive(Clone, Copy)]
pub(super) struct Approval {
    pub generation: u64,
    pub discard: bool,
    pub checked: Option<ProjectRevision>,
}

fn request(previous: Option<Approval>) -> (Close, async_channel::Receiver<Approval>) {
    let (send, receive) = async_channel::bounded(1);
    (Close::Quit { send, checked: previous.and_then(|a| a.checked) }, receive)
}

fn prepare_quit(cx: &mut App) {
    let mains = cx.global::<Windows>().mains.clone();
    // Adopt closes already in progress before asking another project.
    // Their existing prompts now approve Quit instead of closing a window.
    let mut joining = Vec::new();
    for (i, main) in mains.iter().enumerate() {
        main.update(cx, |app, _, _| {
            if let Some(pending) = app.pending_close() {
                let (then, receive) = request(None);
                *pending = then;
                joining.push((i, receive));
            }
        });
    }
    cx.spawn(async move |cx| {
        let mut ready = vec![None; mains.len()];
        loop {
            let next = cx.update(|cx| {
                if let Some((i, receive)) = joining.pop() {
                    if !receive.is_closed() {
                        mains[i].update(cx, |app, w, cx| {
                            if let Some(ws) = app.workspace() {
                                activate(w, &ws.read(cx).title(cx), "quit.pending_close", cx);
                            }
                        });
                    }
                    return Some((i, receive));
                }
                // Recheck earlier windows after the last prompt. A writer
                // could have edited one of them while another was saving.
                let pending = ready.iter().position(Option::is_none).or_else(|| {
                    mains.iter().enumerate().position(|(i, main)| {
                        main.update(cx, |app, w, cx| !app.still_ready(ready[i].unwrap(), w, cx)).unwrap_or(false)
                    })
                });
                if let Some(i) = pending {
                    let (then, receive) = request(ready[i]);
                    mains[i].update(cx, |app, w, cx| app.flush_then(then, w, cx));
                    return Some((i, receive));
                }
                // No window closes and no failed write is discarded until
                // every project has agreed, in this same foreground update.
                for (main, approval) in mains.iter().zip(&ready) {
                    main.update(cx, |app, w, cx| app.finish_close(false, approval.unwrap().discard, w, cx));
                }
                cx.quit();
                None
            });
            let Some((i, receive)) = next else { return };
            let Ok(approval) = receive.recv().await else {
                // Cancel, Save a Copy, conflict, or a disappearing window.
                cx.update(|cx| cx.global_mut::<Windows>().quitting = false);
                return;
            };
            ready[i] = Some(approval);
        }
    })
    .detach();
}
