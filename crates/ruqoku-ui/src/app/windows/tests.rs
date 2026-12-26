use std::fs;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{EntityInputHandler, Modifiers, TestAppContext, VisualTestContext, point, px, size};
use ruqoku_core::fsx::write_atomic;
use ruqoku_core::i18n::Lang;
use ruqoku_core::project::backup::{BackupSettings, Schedule, Source};
use ruqoku_core::project::{ItemKind, MANIFEST, Place, Template, WritingMode};
use ruqoku_core::recent::RecentList;
use ruqoku_core::save_queue::{Folder, SaveQueue};
use ruqoku_core::watch::Batch;
use ruqoku_editor::keymap;
use ruqoku_text::FontRegistry;
use tempfile::TempDir;

use super::*;
use crate::actions::{CloseProject, NewProject, OpenProject, OpenProjectSettings, OpenRecentProject, OpenSettings};
use crate::app::{Screen, Told, install_interface_font, remember};
use crate::menus;
use crate::pane::PaneEvent;
use crate::settings_page::AppFiles;
use crate::start::StartEvent;
use crate::tree::{PaneTarget, TreeEvent};
use crate::workspace::Workspace;

struct Books {
    temp: TempDir,
    one: PathBuf,
    two: PathBuf,
}

fn setup(cx: &mut TestAppContext) -> Books {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let make = |name| Project::create(&base, name, Template::Blank, WritingMode::Horizontal, Lang::En).unwrap();
    let (one, two) = (make("Book 1"), make("Book 2"));
    cx.update(|cx| {
        gpui_kit::init(cx);
        install_interface_font(cx);
        let (mut files, mut settings) = AppFiles::load(base.join("settings.toml"), base.join("keys.toml"));
        files.recent = base.join("recent.json");
        settings.language = Some(Lang::En);
        cx.set_global(files);
        cx.set_global(EditorConfig::new(settings, FontRegistry::bundled().unwrap().into()));
        keymap::install_defaults(cx);
        menus::set_recent(&RecentList::default(), cx);
        install(cx);
    });
    Books { temp, one, two }
}

fn wait(cx: &mut TestAppContext, seconds: u64) {
    cx.executor().advance_clock(Duration::from_secs(seconds));
    cx.run_until_parked();
}

fn main_for(path: &Path, cx: &mut TestAppContext) -> Main {
    cx.update(|cx| cx.global::<Windows>().mains.iter().find(|m| m.root.as_deref() == Some(path)).cloned().unwrap())
}

fn open_pair(cx: &mut TestAppContext) -> (Books, Main, Main) {
    let books = setup(cx);
    cx.update(|cx| {
        open_external(books.one.clone(), cx);
        open_external(books.two.clone(), cx);
    });
    cx.run_until_parked();
    let one = main_for(&books.one, cx);
    let two = main_for(&books.two, cx);
    (books, one, two)
}

impl Main {
    fn with<T>(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut RuqokuApp, &mut Window, &mut Context<RuqokuApp>) -> T,
    ) -> T {
        cx.update(|cx| self.update(cx, f).unwrap())
    }

    fn queue(&self, cx: &mut TestAppContext) -> Arc<SaveQueue> {
        self.with(cx, |app, _, cx| app.workspace().unwrap().read(cx).queue(cx))
    }

    fn document(&self, detached: bool, cx: &mut TestAppContext) -> PathBuf {
        let path = self.with(cx, |app, w, cx| {
            let ws = app.workspace().unwrap();
            let project = ws.read(cx).project().clone();
            let id = project.update(cx, |m, cx| {
                let parent = m.project().manifest().manuscript.clone();
                m.command(cx, |p| p.create_item(ItemKind::Text, "Scene", Place::LastIn(parent)).unwrap())
            });
            let path = project.read(cx).project().text_path(&id);
            if detached {
                let tree = ws.read(cx).tree().clone();
                tree.update(cx, |_, cx| cx.emit(TreeEvent::OpenIn { items: vec![id], target: PaneTarget::NewWindow }));
            } else {
                ws.update(cx, |ws, cx| ws.open_in(0, &id, true, w, cx));
            }
            path
        });
        cx.run_until_parked();
        path
    }

    fn edit(&self, text: &str, composing: bool, cx: &mut TestAppContext) {
        let (handle, pane) = self.with(cx, |app, w, cx| {
            let ws = app.workspace().unwrap().read(cx);
            ws.detached_panes(cx).pop().unwrap_or_else(|| (w.window_handle(), ws.active_pane().clone()))
        });
        handle
            .update(cx, |_, w, cx| {
                let editor = pane.read(cx).editor().unwrap().clone();
                editor.update(cx, |e, cx| {
                    if composing {
                        e.replace_and_mark_text_in_range(None, text, None, w, cx);
                    } else {
                        e.replace_text_in_range(None, text, w, cx);
                    }
                });
            })
            .unwrap();
    }

    /// Begins to read a picture for a memo. It is read once what is returned
    /// is dropped.
    fn import(&self, picture: &str, cx: &mut TestAppContext) -> async_channel::Sender<()> {
        let (reading, read) = async_channel::bounded::<()>(1);
        self.with(cx, |app, _, cx| {
            let inspector = app.workspace().unwrap().read(cx).inspector().clone();
            let task = cx.spawn(async move |_, _| {
                let _ = read.recv().await;
            });
            inspector.update(cx, |i, cx| i.import(picture.into(), task, cx));
        });
        reading
    }

    fn is_reading(&self, cx: &mut TestAppContext) -> bool {
        self.with(cx, |app, _, cx| app.workspace().unwrap().read(cx).has_deferred_writes(cx))
    }

    /// Presses `keys` in a field of the open settings, at the end of what it
    /// holds.
    fn press_in(&self, row: &'static str, keys: &str, cx: &mut TestAppContext) {
        let mut window = VisualTestContext::from_window(self.handle, cx);
        window.update(|w, _| w.activate_window());
        window.run_until_parked();
        window.update(|w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        });
        let row = window.debug_bounds(row).expect("the row is drawn");
        window.simulate_click(point(row.right() - px(60.0), row.center().y), Modifiers::default());
        window.simulate_keystrokes(keys);
    }

    fn close_book(&self, cx: &mut TestAppContext) {
        self.with(cx, |app, w, cx| app.close_project(&CloseProject, w, cx));
        cx.run_until_parked();
    }

    fn request_quit(&self, cx: &mut TestAppContext) {
        self.with(cx, |app, w, cx| app.quit(&Quit, w, cx));
        cx.run_until_parked();
    }

    fn back_up_on_close(&self, folder: &Path, cx: &mut TestAppContext) -> PathBuf {
        let source = self.with(cx, |app, _, cx| {
            let model = app.workspace().unwrap().read(cx).project().read(cx);
            Source::new(model.project())
        });
        cx.update(|cx| {
            cx.global_mut::<EditorConfig>().update_settings(|s| {
                s.backups.insert(
                    source.key().to_owned(),
                    BackupSettings { folder: folder.to_owned(), schedule: Schedule::OnClose, keep: 7 },
                );
            });
        });
        source.directory(folder)
    }
}

#[gpui_kit::test]
fn open_dialog_recent_and_desktop_paths_share_one_owner_per_folder(cx: &mut TestAppContext) {
    let books = setup(cx);
    cx.update(|cx| {
        open_external(books.one.clone(), cx);
        open_external(books.one.join(MANIFEST), cx);
        assert_eq!(cx.global::<Windows>().opening.len(), 1);
    });
    cx.run_until_parked();
    let one = main_for(&books.one, cx);
    let draft = one.document(false, cx);
    one.edit("甲", false, cx);
    one.with(cx, |app, w, cx| app.open_project(&OpenProject, w, cx));
    cx.simulate_path_prompt_response(|options| {
        assert!(options.multiple);
        Some(vec![books.two.join(MANIFEST), books.two.clone()])
    });
    cx.run_until_parked();
    let two = main_for(&books.two, cx);
    assert_ne!(one.handle, two.handle);
    assert_eq!(cx.update(|cx| cx.windows().len()), 2);
    assert!(!cx.has_pending_prompt());
    let other = two.document(false, cx);
    two.edit("乙", false, cx);

    let alias = books.two.join("..").join("Book 1").join(MANIFEST);
    two.with(cx, |app, w, cx| app.open_recent(&OpenRecentProject { path: alias }, w, cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.active_window()), Some(one.handle));
    #[cfg(unix)]
    {
        let link = books.temp.path().join("alias");
        std::os::unix::fs::symlink(&books.two, &link).unwrap();
        cx.update(|cx| open_external(link, cx));
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.active_window()), Some(two.handle));
    }
    assert_eq!(cx.update(|cx| cx.windows().len()), 2);
    assert!(!cx.has_pending_prompt());
    let list = cx.update(|cx| menus::recent(cx));
    assert_eq!(list.projects.len(), 2);
    cx.update(|cx| cx.global::<AppFiles>().queue.flush(Duration::from_secs(5))).unwrap();
    assert_eq!(RecentList::load_from(&books.temp.path().join("recent.json")), list);
    one.request_quit(cx);
    assert!(cx.update(|cx| cx.windows().is_empty()));
    assert_eq!(fs::read_to_string(draft).unwrap().trim(), "甲");
    assert_eq!(fs::read_to_string(other).unwrap().trim(), "乙");
    assert!(!books.one.join(".ruqoku/lock").exists());
    assert!(!books.two.join(".ruqoku/lock").exists());
}

#[gpui_kit::test]
fn an_alias_keeps_its_recent_path_but_shares_the_opening_window(cx: &mut TestAppContext) {
    let books = setup(cx);
    #[cfg(unix)]
    let alias = {
        let path = books.temp.path().join("alias");
        std::os::unix::fs::symlink(&books.one, &path).unwrap();
        path
    };
    #[cfg(windows)]
    let alias = books.temp.path().join("Book 1");
    cx.update(|cx| {
        menus::update_recent(cx, |recent| recent.touch(&books.one, "Earlier", Some(12)));
        open_external(alias.join(MANIFEST), cx);
        open_external(books.one.clone(), cx);
        assert_eq!(cx.global::<Windows>().opening.len(), 1);
    });
    cx.run_until_parked();
    let one = main_for(&books.one, cx);
    assert_eq!(one.with(cx, |app, _, cx| app.workspace().unwrap().read(cx).root(cx)), alias);
    one.with(cx, |app, w, cx| app.open_path(&books.one, w, cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows()), [one.handle]);
    assert!(!cx.has_pending_prompt());
    let draft = one.document(false, cx);
    one.edit("原稿", false, cx);
    one.request_quit(cx);
    assert_eq!(fs::read_to_string(draft).unwrap().trim(), "原稿");
    let recent = cx.update(|cx| menus::recent(cx));
    assert_eq!(recent.projects.len(), 1);
    assert_eq!(recent.projects[0].path, alias);
    assert_eq!(recent.projects[0].manuscript_chars, 2);
}

#[gpui_kit::test]
fn repeated_opens_share_a_lock_prompt_and_cancel_releases_the_reservation(cx: &mut TestAppContext) {
    let books = setup(cx);
    let lock = books.two.join(".ruqoku/lock");
    fs::create_dir_all(lock.parent().unwrap()).unwrap();
    let foreign = br#"{"host":"other.example","pid":2,"time":"2026-01-01T00:00:00Z"}"#;
    write_atomic(&lock, foreign).unwrap();
    cx.update(|cx| {
        open_external(books.one.clone(), cx);
        open_external(books.two.clone(), cx);
    });
    cx.run_until_parked();
    let one = main_for(&books.one, cx);
    let two = main_for(&books.two, cx);
    assert!(cx.has_pending_prompt());
    one.with(cx, |app, w, cx| app.open_path(&books.two.join(MANIFEST), w, cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 2);
    assert!(one.with(cx, |app, _, _| app.workspace().is_some()));
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert_eq!(fs::read(&lock).unwrap(), foreign);
    two.with(cx, |app, w, cx| app.open_path(&books.two, w, cx));
    cx.run_until_parked();
    cx.simulate_prompt_answer("Open anyway");
    cx.run_until_parked();
    assert!(two.with(cx, |app, _, _| app.workspace().is_some()));
    assert_eq!(main_for(&books.two, cx).handle, two.handle);
    one.request_quit(cx);
    assert!(!lock.exists());
}

#[gpui_kit::test]
fn closing_the_original_book_leaves_the_other_book_and_its_panes_live(cx: &mut TestAppContext) {
    let (books, one, two) = open_pair(cx);
    let first = one.document(true, cx);
    let second = two.document(true, cx);
    one.edit("第一", true, cx);
    two.edit("第二", false, cx);
    one.with(cx, |app, w, cx| app.close_project(&CloseProject, w, cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 2);
    assert_eq!(fs::read_to_string(first).unwrap().trim(), "第一");
    assert!(!books.one.join(".ruqoku/lock").exists());
    assert!(books.two.join(".ruqoku/lock").exists());
    two.edit("章", false, cx);

    cx.update(|cx| open_external(books.one.clone(), cx));
    cx.run_until_parked();
    let reopened = main_for(&books.one, cx);
    assert_ne!(one.handle, reopened.handle);
    assert_eq!(cx.update(|cx| cx.windows().len()), 4);
    reopened.with(cx, |app, w, cx| assert!(!app.should_close(w, cx)));
    cx.run_until_parked();
    two.with(cx, |app, w, cx| app.close_project(&CloseProject, w, cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows()), [two.handle]);
    assert!(two.with(cx, |app, _, _| app.workspace().is_none()));
    assert_eq!(fs::read_to_string(second).unwrap().trim(), "第二章");
    assert!(!books.two.join(".ruqoku/lock").exists());
    two.request_quit(cx);
}

/// The start screen says of a book what was true of it when it was closed, and
/// goes on with it in the same window.
#[gpui_kit::test]
fn a_closed_book_is_quoted_on_its_cover_and_opened_from_it(cx: &mut TestAppContext) {
    let books = setup(cx);
    cx.update(|cx| open_external(books.one.clone(), cx));
    cx.run_until_parked();
    let one = main_for(&books.one, cx);
    let listed = |cx: &mut TestAppContext| {
        let book = cx.update(|cx| menus::recent(cx)).projects.remove(0);
        let details = book.details.expect("what its cover says");
        assert!(details.created.is_some() && !details.vertical);
        (book.manuscript_chars, details.last_line, details.place)
    };
    assert_eq!(listed(cx), (0, String::new(), String::new()));
    one.document(false, cx);
    one.edit("霧が出た", false, cx);
    one.with(cx, |app, w, cx| app.close_project(&CloseProject, w, cx));
    cx.run_until_parked();
    assert!(one.with(cx, |app, _, _| app.workspace().is_none()));
    assert_eq!(listed(cx), (4, "霧が出た".to_owned(), "Scene".to_owned()));

    let draw = |cx: &mut TestAppContext| {
        cx.update_window(one.handle, |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        })
        .unwrap();
    };
    one.with(cx, |_, w, _| w.activate_window());
    cx.run_until_parked();
    draw(cx);
    cx.simulate_keystrokes(one.handle, "enter");
    assert!(one.with(cx, |app, _, _| app.workspace().is_none()), "the jacket is folded away first");
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(one.with(cx, |app, _, _| app.workspace().is_some()));
    assert_eq!(cx.update(|cx| cx.windows()), [one.handle]);

    one.with(cx, |app, w, cx| app.close_project(&CloseProject, w, cx));
    cx.run_until_parked();
    one.with(cx, |app, _, cx| {
        let Screen::Start(start) = &app.screen else { panic!("the start screen") };
        start.update(cx, |_, cx| cx.emit(StartEvent::History(books.one.clone())));
    });
    cx.run_until_parked();
    assert!(one.with(cx, |app, _, cx| app.workspace().unwrap().read(cx).writing_history().is_some()));
    one.request_quit(cx);
}

/// From a board the cover goes on with the scene before it, but never with one
/// that has been thrown away.
#[gpui_kit::test]
fn a_cover_quotes_the_last_scene_that_the_book_still_has(cx: &mut TestAppContext) {
    let books = setup(cx);
    cx.update(|cx| open_external(books.one.clone(), cx));
    cx.run_until_parked();
    let one = main_for(&books.one, cx);
    let quoted = |cx: &mut TestAppContext| {
        one.with(cx, |app, _, cx| remember(&app.workspace().unwrap().clone(), Told::Closing, cx));
        cx.update(|cx| menus::recent(cx)).projects.remove(0).details.unwrap().last_line
    };
    one.document(false, cx);
    one.edit("朝になった", false, cx);
    one.document(false, cx);
    one.edit("霧が出た", false, cx);
    assert_eq!(quoted(cx), "霧が出た");
    let last = one.with(cx, |app, _, cx| {
        let ws = app.workspace().unwrap().read(cx);
        let (tree, model) = (ws.tree().clone(), ws.project().clone());
        let (board, scenes) = {
            let project = model.read(cx).project();
            (project.manifest().manuscript.clone(), project.manuscript_documents())
        };
        tree.update(cx, |_, cx| cx.emit(TreeEvent::OpenCards(vec![board])));
        scenes[1].clone()
    });
    cx.run_until_parked();
    one.with(cx, |app, _, cx| {
        assert_eq!(app.workspace().unwrap().read(cx).active_pane().read(cx).item(), None, "a board");
    });
    assert_eq!(quoted(cx), "霧が出た");
    one.with(cx, |app, _, cx| {
        let model = app.workspace().unwrap().read(cx).project().clone();
        model.update(cx, |m, cx| m.command(cx, |p| p.move_to_trash(&[last]).unwrap()));
    });
    assert_eq!(quoted(cx), "朝になった");
    one.request_quit(cx);
}

/// A document can be opened while its file is read, for a copy of it say, and
/// what is read then is not what it shows.
#[gpui_kit::test]
fn a_text_read_for_something_else_is_not_taken_for_what_an_open_document_shows(cx: &mut TestAppContext) {
    use ruqoku_core::notation::read_document;
    let (_books, one, _two) = open_pair(cx);
    let path = one.document(false, cx);
    let model = one.with(cx, |app, _, cx| app.workspace().unwrap().read(cx).project().clone());
    let queue = one.queue(cx);
    queue.flush(Duration::from_secs(5)).unwrap();
    let (id, file) = model.read_with(cx, |m, _| {
        let p = m.project();
        let id = p.items().map(|it| it.id.clone()).find(|id| p.text_path(id) == path).unwrap();
        assert!(m.open_doc(&id).is_some());
        (id.clone(), p.body_file(&id))
    });
    let (_, shown) = file.read_version().unwrap();
    assert!(model.update(cx, |m, cx| m.take_body(&id, &shown, cx)));

    fs::write(&path, "外の版\n").unwrap();
    let (_, theirs) = file.read_version().unwrap();
    assert!(!model.update(cx, |m, cx| m.take_body(&id, &theirs, cx)));
    model.update(cx, |m, _| m.project().save_text(&id, read_document("自分の版"), Vec::new()));
    let _ = queue.flush(Duration::from_secs(5));
    assert_eq!(queue.conflicts(), [path.clone()]);
    assert_eq!(fs::read_to_string(&path).unwrap(), "外の版\n");
}

/// The list lies outside the book, so it never has what the book hasn't.
#[gpui_kit::test]
fn a_cover_quotes_a_scene_that_is_not_open_from_its_file(cx: &mut TestAppContext) {
    use ruqoku_core::notation::read_document;
    use ruqoku_core::workspace::WorkspaceState;
    let books = setup(cx);
    let mut project = Project::open_unlocked(&books.one, Lang::En).unwrap();
    let parent = project.manifest().manuscript.clone();
    let scene = project.create_item(ItemKind::Text, "Scene", Place::LastIn(parent)).unwrap();
    project.save_text(&scene, read_document("霧が出た"), Vec::new());
    // Left with nothing open.
    project.save_workspace_state(&WorkspaceState::default());
    project.queue().flush(Duration::from_secs(5)).unwrap();
    let path = project.text_path(&scene);
    let window = cx.open_window(size(px(1000.), px(800.)), move |window, cx| Workspace::new(project, window, cx));
    cx.run_until_parked();
    let ws = window.update(cx, |_, _, cx| cx.entity()).unwrap();
    let model = ws.read_with(cx, |ws, _| ws.project().clone());
    let is_open = |cx: &mut TestAppContext| model.read_with(cx, |m, _| m.open_doc(&scene).is_some());
    let quoted = |cx: &mut TestAppContext| {
        cx.update(|cx| menus::recent(cx)).projects.remove(0).details.map(|d| d.last_line)
    };
    let held = |text: &str, cx: &mut TestAppContext| {
        model.update(cx, |m, _| m.project().save_text(&scene, read_document(text), Vec::new()));
        let _ = model.read_with(cx, |m, _| m.queue().flush(Duration::from_secs(5)));
    };

    cx.update(|cx| remember(&ws, Told::Opened(&books.one), cx));
    assert_eq!(cx.update(|cx| menus::recent(cx)).projects[0].title, "Book 1", "at once, whatever has to be read");
    assert_eq!(quoted(cx), None);
    cx.run_until_parked();
    assert_eq!(quoted(cx).as_deref(), Some("霧が出た"));
    assert!(!is_open(cx));

    held("朝になった", cx);
    cx.update(|cx| remember(&ws, Told::Saved, cx));
    // Another program writes, and what Ruqoku has next is not saved over it.
    fs::write(&path, "外の版\n").unwrap();
    held("まだ秘密", cx);
    cx.run_until_parked();
    cx.update(|cx| remember(&ws, Told::Saved, cx));
    cx.run_until_parked();
    assert_ne!(quoted(cx).as_deref(), Some("まだ秘密"), "what is not saved is not quoted");
    assert_eq!(fs::read_to_string(&path).unwrap(), "外の版\n");

    window.update(cx, |ws, _, cx| ws.resolve_conflict(path.clone(), true, cx)).unwrap();
    model.read_with(cx, |m, _| m.queue().flush(Duration::from_secs(5))).unwrap();
    window.update(cx, |ws, w, cx| ws.open_in(0, &scene, true, w, cx)).unwrap();
    assert!(!is_open(cx), "it is being read for its pane");
    cx.update(|cx| remember(&ws, Told::Saved, cx));
    cx.run_until_parked();
    assert!(is_open(cx));
    assert_eq!(quoted(cx).as_deref(), Some("まだ秘密"));
}

/// The kit forgets how its carets are to be whenever its theme changes, and
/// the desktop may ask for less motion at any time.
#[gpui_kit::test]
fn the_carets_in_fields_rest_with_the_one_in_the_text(cx: &mut TestAppContext) {
    use ruqoku_core::theme::BuiltIn;
    let books = setup(cx);
    cx.update(|cx| open_external(books.one.clone(), cx));
    cx.run_until_parked();
    let one = main_for(&books.one, cx);
    let steady = |cx: &mut TestAppContext| {
        cx.update_window(one.handle, |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        })
        .unwrap();
        cx.update(|cx| gpui_kit::base::Theme::global(cx).cursor_blink.is_steady())
    };
    assert!(!steady(cx));
    for still in [true, false] {
        cx.update(|cx| cx.set_reduce_motion(still));
        assert_eq!(steady(cx), still, "asked for by the desktop");
    }
    for blink in [false, true] {
        cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.caret_blink = blink));
        assert_eq!(steady(cx), !blink, "set by the writer");
    }
    for theme in [BuiltIn::Eink, BuiltIn::Wara] {
        cx.update(|cx| {
            cx.global_mut::<EditorConfig>().update_settings(|s| {
                s.wear(theme.id(), false);
                s.wear(theme.id(), true);
            });
            crate::theme::apply(None, cx);
        });
        assert_eq!(steady(cx), theme == BuiltIn::Eink, "{theme:?}");
    }
}

/// The only pane of a book can be in a window of its own, which closes before
/// the book does.
#[gpui_kit::test]
fn a_cover_quotes_the_scene_written_in_a_window_of_its_own(cx: &mut TestAppContext) {
    let books = setup(cx);
    let quoted = |cx: &mut TestAppContext| {
        cx.update(|cx| menus::recent(cx)).projects.remove(0).details.expect("what its cover says").last_line
    };
    cx.update(|cx| open_external(books.one.clone(), cx));
    cx.run_until_parked();
    let one = main_for(&books.one, cx);
    let look = |cx: &mut TestAppContext| {
        one.with(cx, |app, _, cx| remember(&app.workspace().unwrap().clone(), Told::Closing, cx));
    };
    one.document(false, cx);
    one.edit("朝になった", false, cx);
    look(cx);
    assert_eq!(quoted(cx), "朝になった");
    one.document(false, cx);
    one.with(cx, |app, _, cx| {
        let pane = app.workspace().unwrap().read(cx).active_pane().clone();
        pane.update(cx, |_, cx| cx.emit(PaneEvent::ToggleWindow));
    });
    cx.run_until_parked();
    let child = one.with(cx, |app, _, cx| {
        let ws = app.workspace().unwrap().read(cx);
        assert_eq!(ws.active_pane().read(cx).item(), None, "the main window has none left");
        ws.detached_panes(cx)[0].0
    });
    one.edit("霧が出た", false, cx);
    look(cx);
    assert_eq!(quoted(cx), "霧が出た");

    // Beside another scene the window in front decides, also on quitting.
    one.document(false, cx);
    one.with(cx, |_, w, _| w.activate_window());
    cx.run_until_parked();
    look(cx);
    assert_eq!(quoted(cx), "", "the new scene is empty");
    child.update(cx, |_, w, _| w.activate_window()).unwrap();
    cx.run_until_parked();
    one.request_quit(cx);
    assert!(cx.update(|cx| cx.windows().is_empty()));
    assert_eq!(quoted(cx), "霧が出た");
}

/// The list of recent books lies outside the book. A line that isn't saved
/// yet may still be thrown away, and one that was is quoted nowhere.
#[cfg(unix)]
#[gpui_kit::test]
fn a_cover_quotes_only_what_was_saved(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let books = setup(cx);
    let recent = books.temp.path().join("recent.json");
    let quoted = |cx: &mut TestAppContext| {
        cx.update(|cx| cx.global::<AppFiles>().queue.flush(Duration::from_secs(5))).unwrap();
        RecentList::load_from(&recent).projects.remove(0).details.expect("what its cover says").last_line
    };
    cx.update(|cx| open_external(books.one.clone(), cx));
    cx.run_until_parked();
    let one = main_for(&books.one, cx);
    let scene = one.document(false, cx);
    let queue = one.queue(cx);
    queue.flush(Duration::from_secs(5)).unwrap();
    // Half a minute from now the list hears of the new scene.
    wait(cx, 1);

    let folder = scene.parent().unwrap();
    let writable = |on: bool| {
        let mode = if on { 0o755 } else { 0o555 };
        fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
    };
    writable(false);
    if write_atomic(&folder.join("probe"), b"").is_ok() {
        return writable(true);
    }
    one.edit("霧が出た。", false, cx);
    queue.flush(Duration::from_secs(5)).unwrap_err();
    wait(cx, 60);
    assert_eq!(quoted(cx), "", "it isn't saved yet");
    writable(true);
    queue.flush(Duration::from_secs(5)).unwrap();
    wait(cx, 2);
    assert_eq!(quoted(cx), "霧が出た。", "the list hears of it as soon as it is");

    writable(false);
    one.edit("だれにも言わない。", false, cx);
    one.with(cx, |app, w, cx| app.close_project(&CloseProject, w, cx));
    cx.run_until_parked();
    cx.simulate_prompt_answer("Close without saving");
    cx.run_until_parked();
    assert!(one.with(cx, |app, _, _| app.workspace().is_none()));
    wait(cx, 60);
    assert_eq!(quoted(cx), "霧が出た。");
    writable(true);
    one.request_quit(cx);
}

/// A title that can't be saved may yet be thrown away, like a line.
#[cfg(unix)]
#[gpui_kit::test]
fn the_list_of_books_hears_of_a_title_once_it_is_saved(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let books = setup(cx);
    let recent = books.temp.path().join("recent.json");
    let listed = |cx: &mut TestAppContext| {
        cx.update(|cx| cx.global::<AppFiles>().queue.flush(Duration::from_secs(5))).unwrap();
        RecentList::load_from(&recent).projects.remove(0).title
    };
    cx.update(|cx| open_external(books.one.clone(), cx));
    cx.run_until_parked();
    let one = main_for(&books.one, cx);
    let queue = one.queue(cx);
    one.with(cx, |app, w, cx| app.open_project_settings(&OpenProjectSettings, w, cx));
    cx.run_until_parked();
    one.press_in("row-ptitle", "x enter", cx);
    queue.flush(Duration::from_secs(5)).unwrap();
    wait(cx, 2);
    assert_eq!(listed(cx), "Book 1x");

    let writable = |on: bool| {
        let mode = if on { 0o755 } else { 0o555 };
        fs::set_permissions(&books.one, fs::Permissions::from_mode(mode)).unwrap();
    };
    writable(false);
    if write_atomic(&books.one.join("probe"), b"").is_ok() {
        return writable(true);
    }
    one.press_in("row-ptitle", "y enter", cx);
    queue.flush(Duration::from_secs(5)).unwrap_err();
    wait(cx, 2);
    assert_eq!(listed(cx), "Book 1x", "it isn't saved yet");
    one.close_book(cx);
    cx.simulate_prompt_answer("Close without saving");
    cx.run_until_parked();
    assert!(one.with(cx, |app, _, _| app.workspace().is_none()));
    wait(cx, 60);
    assert_eq!(listed(cx), "Book 1x");
    writable(true);
    one.request_quit(cx);
}

/// Nothing holds the settings back while the book is being saved to close.
#[gpui_kit::test]
fn what_is_typed_in_the_settings_while_a_book_closes_is_saved(cx: &mut TestAppContext) {
    let books = setup(cx);
    cx.update(|cx| open_external(books.one.clone(), cx));
    cx.run_until_parked();
    let one = main_for(&books.one, cx);
    one.with(cx, |app, w, cx| app.open_project_settings(&OpenProjectSettings, w, cx));
    cx.run_until_parked();
    let reading = one.import("plan.png", cx);
    one.close_book(cx);
    one.press_in("row-author", "m o r i", cx);
    drop(reading);
    cx.run_until_parked();
    assert!(one.with(cx, |app, _, _| app.workspace().is_none()));
    let p = Project::open_unlocked(&books.one, Lang::En).unwrap();
    assert_eq!(p.manifest().author, "mori");
    one.request_quit(cx);
}

/// A drive that went away may never answer.
#[gpui_kit::test]
fn a_book_with_a_picture_that_is_never_read_can_still_be_closed(cx: &mut TestAppContext) {
    let books = setup(cx);
    cx.update(|cx| open_external(books.one.clone(), cx));
    cx.run_until_parked();
    let one = main_for(&books.one, cx);
    let reading = one.import("plan.png", cx);
    one.close_book(cx);
    assert!(!cx.has_pending_prompt(), "it may yet be read");
    wait(cx, 6);
    let (_, detail) = cx.pending_prompt().expect("a decision is asked for");
    assert!(detail.contains("plan.png"), "{detail}");
    cx.simulate_prompt_answer("Retry");
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt(), "it waits again");
    wait(cx, 6);
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(one.is_reading(cx), "the picture can still arrive");
    one.close_book(cx);
    drop(reading);
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert!(one.with(cx, |app, _, _| app.workspace().is_none()));

    one.with(cx, |app, w, cx| app.open_path(&books.one, w, cx));
    cx.run_until_parked();
    let _reading = one.import("plan.png", cx);
    one.close_book(cx);
    wait(cx, 6);
    cx.simulate_prompt_answer("Close without saving");
    cx.run_until_parked();
    assert!(one.with(cx, |app, _, _| app.workspace().is_none()));
    one.request_quit(cx);
}

#[gpui_kit::test]
fn quit_gives_up_a_picture_only_when_every_book_agrees(cx: &mut TestAppContext) {
    let (books, one, two) = open_pair(cx);
    let _first = one.import("first.png", cx);
    let b = books.two.join(".ruqoku/offline/second");
    two.queue(cx).write_now(&b, Folder::Existing, b"two".to_vec());
    two.request_quit(cx);
    wait(cx, 6);
    assert!(cx.pending_prompt().unwrap().1.contains("first.png"));
    cx.simulate_prompt_answer("Close without saving");
    cx.run_until_parked();
    assert!(cx.pending_prompt().unwrap().0.contains("Book 2"));
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(one.is_reading(cx));

    two.request_quit(cx);
    wait(cx, 6);
    cx.simulate_prompt_answer("Close without saving");
    cx.run_until_parked();
    let _second = one.import("second.png", cx);
    cx.simulate_prompt_answer("Close without saving");
    wait(cx, 6);
    let (_, detail) = cx.pending_prompt().expect("the earlier decision doesn't cover the new picture");
    assert!(detail.contains("second.png"), "{detail}");
    cx.simulate_prompt_answer("Close without saving");
    cx.run_until_parked();
    assert!(cx.update(|cx| cx.windows().is_empty()));
}

#[gpui_kit::test]
fn new_project_uses_a_separate_form_and_quit_waits_for_a_pending_window(cx: &mut TestAppContext) {
    let books = setup(cx);
    cx.update(|cx| open_external(books.one.clone(), cx));
    cx.run_until_parked();
    let one = main_for(&books.one, cx);
    one.with(cx, |app, w, cx| app.new_project(&NewProject, w, cx));
    cx.run_until_parked();
    let form = cx.update(|cx| cx.global::<Windows>().mains.iter().find(|m| m.root.is_none()).cloned().unwrap());
    assert_ne!(form.handle, one.handle);
    assert!(one.with(cx, |app, _, _| app.workspace().is_some()));
    form.with(cx, |app, w, cx| app.open_path(&books.two, w, cx));
    cx.run_until_parked();
    assert_eq!(main_for(&books.two, cx).handle, form.handle);
    // The four-pane budget is per project, not a cap on project windows.
    let create =
        |name| Project::create(books.temp.path(), name, Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
    for name in ["Book 3", "Book 4", "Book 5"] {
        cx.update(|cx| open_external(create(name), cx));
    }
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 5);
    let pending = create("Book 6");
    one.with(cx, |app, w, cx| {
        app.open_path(&pending, w, cx);
        assert!(!cx.global::<Windows>().opening.is_empty());
        app.quit(&Quit, w, cx);
    });
    cx.run_until_parked();
    assert!(cx.update(|cx| cx.windows().is_empty()));
    assert_eq!(cx.update(|cx| menus::recent(cx).projects.len()), 6);
    assert!(!pending.join(".ruqoku/lock").exists());
}

/// A cover beside an open book asks for the history in the book's own window,
/// where nothing may stand in front of it.
#[gpui_kit::test]
fn the_history_asked_for_on_a_cover_opens_where_the_book_is(cx: &mut TestAppContext) {
    let books = setup(cx);
    cx.update(|cx| open_external(books.one.clone(), cx));
    cx.run_until_parked();
    let one = main_for(&books.one, cx);
    one.with(cx, |app, w, cx| {
        app.open_settings(&OpenSettings, w, cx);
        app.new_project(&NewProject, w, cx);
    });
    cx.run_until_parked();
    let other = cx.update(|cx| cx.global::<Windows>().mains.iter().find(|m| m.root.is_none()).cloned().unwrap());
    other.with(cx, |app, _, cx| {
        let Screen::Start(start) = &app.screen else { panic!("the start screen") };
        start.update(cx, |_, cx| cx.emit(StartEvent::History(books.one.clone())));
    });
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.active_window()), Some(one.handle));
    one.with(cx, |app, _, cx| {
        assert!(app.settings.is_none(), "the settings no longer cover the book");
        assert!(app.workspace().unwrap().read(cx).writing_history().is_some());
    });
    assert!(other.with(cx, |app, _, _| app.workspace().is_none()), "the cover stays a cover");
    one.request_quit(cx);
}

#[gpui_kit::test]
fn cancel_in_the_second_project_preserves_even_the_first_projects_failed_write(cx: &mut TestAppContext) {
    let (books, one, two) = open_pair(cx);
    one.document(true, cx);
    two.document(true, cx);
    let a = books.one.join(".ruqoku/offline/first");
    let b = books.two.join(".ruqoku/offline/second");
    let first = one.queue(cx);
    first.write_now(&a, Folder::Existing, b"one".to_vec());
    two.queue(cx).write_now(&b, Folder::Existing, b"two".to_vec());
    let child = two.with(cx, |app, _, cx| app.workspace().unwrap().read(cx).detached_panes(cx)[0].0);
    child.update(cx, |_, w, _| w.activate_window()).unwrap();
    two.request_quit(cx);
    assert!(cx.pending_prompt().unwrap().0.contains("Book 1"));
    assert_eq!(cx.update(|cx| cx.active_window()), Some(child));
    cx.simulate_prompt_answer("Close without saving");
    cx.run_until_parked();
    assert!(cx.pending_prompt().unwrap().0.contains("Book 2"));
    assert_eq!(cx.update(|cx| cx.active_window()), Some(child));
    assert_eq!(cx.update(|cx| cx.windows().len()), 4);
    one.with(cx, |app, w, cx| assert!(!app.should_close(w, cx)));
    two.request_quit(cx);
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(!cx.update(|cx| quitting(cx)));
    assert_eq!(cx.update(|cx| cx.windows().len()), 4);
    assert_eq!(first.pending_bytes(&a), Some(b"one".to_vec()));
    one.request_quit(cx);
    cx.simulate_prompt_answer("Close without saving");
    cx.run_until_parked();
    first.write_now(&a, Folder::Existing, b"newer".to_vec());
    cx.simulate_prompt_answer("Close without saving");
    cx.run_until_parked();
    assert!(cx.has_pending_prompt(), "the earlier discard no longer applies to the edited file");
    assert!(cx.pending_prompt().unwrap().0.contains("Book 1"));
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(first.pending_bytes(&a), Some(b"newer".to_vec()));
    assert_eq!(two.queue(cx).pending_bytes(&b), Some(b"two".to_vec()));
    fs::create_dir(a.parent().unwrap()).unwrap();
    fs::create_dir(b.parent().unwrap()).unwrap();
    one.request_quit(cx);
    assert!(cx.update(|cx| cx.windows().is_empty()));
    assert_eq!(fs::read(a).unwrap(), b"newer");
    assert_eq!(fs::read(b).unwrap(), b"two");
}

#[gpui_kit::test]
fn a_conflict_stops_quit_even_when_another_write_in_that_book_failed(cx: &mut TestAppContext) {
    let (books, one, two) = open_pair(cx);
    let path = two.document(false, cx);
    let queue = two.queue(cx);
    queue.flush(Duration::from_secs(5)).unwrap();
    two.edit("原稿", false, cx);
    write_atomic(&path, "外の版\n".as_bytes()).unwrap();
    two.with(cx, |app, _, cx| {
        let ws = app.workspace().unwrap();
        let batch = Batch { paths: [path.clone()].into(), everything: false };
        let scan = ws.read(cx).project().read(cx).project().scanner().scan(&batch);
        ws.update(cx, |ws, cx| ws.outside_changed(scan, cx));
    });
    let other = books.two.join(".ruqoku/offline/other");
    queue.write_now(&other, Folder::Existing, b"other".to_vec());
    one.request_quit(cx);
    assert!(!cx.has_pending_prompt());
    assert!(!cx.update(|cx| quitting(cx)));
    assert_eq!(cx.update(|cx| cx.windows().len()), 2);
    assert_eq!(cx.update(|cx| cx.active_window()), Some(two.handle));
    assert_eq!(fs::read_to_string(&path).unwrap(), "外の版\n");
    two.with(cx, |app, _, cx| {
        let ws = app.workspace().unwrap();
        assert!(ws.read(cx).conflict_dialog().is_some());
        ws.update(cx, |ws, cx| ws.resolve_conflict(path.clone(), true, cx));
    });
    fs::create_dir(other.parent().unwrap()).unwrap();
    two.request_quit(cx);
    assert!(cx.update(|cx| cx.windows().is_empty()));
    assert_eq!(fs::read_to_string(path).unwrap().trim(), "原稿");
    assert_eq!(fs::read(other).unwrap(), b"other");
}

#[gpui_kit::test]
fn a_detached_window_activates_its_book_but_quit_saves_both(cx: &mut TestAppContext) {
    let (_books, one, two) = open_pair(cx);
    let a = one.document(true, cx);
    let b = two.document(false, cx);
    one.edit("甲", true, cx);
    two.edit("乙", false, cx);
    let child = one.with(cx, |app, _, cx| app.workspace().unwrap().read(cx).detached_panes(cx)[0].0);
    two.with(cx, |app, w, cx| {
        w.activate_window();
        app.open_project_settings(&OpenProjectSettings, w, cx);
    });
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.global::<Windows>().front), Some(two.handle));
    child
        .update(cx, |_, w, cx| {
            w.activate_window();
            w.draw(cx).clear(cx);
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.global::<Windows>().front), Some(one.handle));
    child.update(cx, |_, w, cx| w.dispatch_action(Box::new(Quit), cx)).unwrap();
    cx.run_until_parked();
    assert!(cx.update(|cx| cx.windows().is_empty()));
    assert_eq!(fs::read_to_string(a).unwrap().trim(), "甲");
    assert_eq!(fs::read_to_string(b).unwrap().trim(), "乙");
}

#[gpui_kit::test]
fn quit_joins_a_close_prompt_and_cancel_keeps_both_books(cx: &mut TestAppContext) {
    let (books, one, two) = open_pair(cx);
    let a = books.one.join(".ruqoku/offline/first");
    let b = books.two.join(".ruqoku/offline/second");
    one.queue(cx).write_now(&a, Folder::Existing, b"one".to_vec());
    two.queue(cx).write_now(&b, Folder::Existing, b"two".to_vec());
    one.with(cx, |app, w, cx| app.close_project(&CloseProject, w, cx));
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    two.with(cx, |_, w, _| w.activate_window());
    two.request_quit(cx);
    assert!(cx.update(|cx| quitting(cx)));
    cx.simulate_prompt_answer("Close without saving");
    cx.run_until_parked();
    assert!(cx.pending_prompt().unwrap().0.contains("Book 2"));
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(!cx.update(|cx| quitting(cx)));
    assert_eq!(one.queue(cx).pending_bytes(&a).unwrap(), b"one");
    assert_eq!(two.queue(cx).pending_bytes(&b).unwrap(), b"two");
    fs::create_dir(a.parent().unwrap()).unwrap();
    fs::create_dir(b.parent().unwrap()).unwrap();
    two.request_quit(cx);
    assert!(cx.update(|cx| cx.windows().is_empty()));
}

#[gpui_kit::test]
fn quit_waits_for_an_existing_backup_prompt_before_starting_another_book(cx: &mut TestAppContext) {
    let (books, one, two) = open_pair(cx);
    let base = books.temp.path().canonicalize().unwrap();
    let a = one.back_up_on_close(&base, cx);
    let folder = base.join("offline");
    let b = two.back_up_on_close(&folder, cx);
    two.with(cx, |app, w, cx| assert!(!app.should_close(w, cx)));
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    one.request_quit(cx);
    assert!(cx.update(|cx| quitting(cx)));
    assert!(!a.exists(), "the existing prompt gets the first decision");
    fs::create_dir(folder).unwrap();
    cx.simulate_prompt_answer("Retry");
    cx.run_until_parked();
    assert!(cx.update(|cx| cx.windows().is_empty()));
    assert_eq!(fs::read_dir(a).unwrap().count(), 1);
    assert_eq!(fs::read_dir(b).unwrap().count(), 1);
}

#[gpui_kit::test]
fn quit_keeps_late_window_moves_without_repeating_a_backup(cx: &mut TestAppContext) {
    let (books, one, two) = open_pair(cx);
    one.document(true, cx);
    let child = one.with(cx, |app, _, cx| app.workspace().unwrap().read(cx).detached_panes(cx)[0].0);
    let directory = one.back_up_on_close(&books.temp.path().canonicalize().unwrap(), cx);
    let queue = one.queue(cx);
    let b = books.two.join(".ruqoku/offline/second");
    two.queue(cx).write_now(&b, Folder::Existing, b"two".to_vec());
    two.request_quit(cx);
    assert!(cx.pending_prompt().unwrap().0.contains("Book 2"));
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
    let generation = queue.submission_generation();
    cx.simulate_window_resize(child, size(px(560.), px(720.)));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    queue.flush(Duration::from_secs(5)).unwrap();
    assert_ne!(queue.submission_generation(), generation);
    cx.simulate_window_resize(child, size(px(580.), px(720.)));
    cx.run_until_parked();
    cx.simulate_prompt_answer("Close without saving");
    cx.run_until_parked();
    assert!(cx.update(|cx| cx.windows().is_empty()));
    assert_eq!(fs::read_dir(directory).unwrap().count(), 1);
    let state = WorkspaceState::load(&WorkspaceState::path_in(&books.one));
    assert_eq!(state.detached[0].bounds.unwrap().width, 580.);
}

#[gpui_kit::test]
fn quit_rechecks_an_earlier_detached_editor_after_another_books_backup_prompt(cx: &mut TestAppContext) {
    let (books, one, two) = open_pair(cx);
    let text = one.document(true, cx);
    let folder = books.temp.path().canonicalize().unwrap().join("absent");
    let directory = two.back_up_on_close(&folder, cx);
    one.with(cx, |_, w, _| w.activate_window());
    one.request_quit(cx);
    assert!(cx.pending_prompt().unwrap().0.contains("Book 2"));
    assert_eq!(cx.update(|cx| cx.active_window()), Some(one.handle));
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 3);
    let first = one.back_up_on_close(folder.parent().unwrap(), cx);
    two.request_quit(cx);
    assert!(cx.has_pending_prompt());
    one.edit("雨", true, cx);
    fs::create_dir(&folder).unwrap();
    cx.simulate_prompt_answer("Retry");
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert!(cx.update(|cx| cx.windows().is_empty()));
    assert_eq!(fs::read_to_string(text).unwrap().trim(), "雨");
    assert_eq!(fs::read_dir(first).unwrap().count(), 2, "the new edit needs a new backup");
    assert_eq!(fs::read_dir(directory).unwrap().count(), 1);
}

/// The prompt stands in one window, and the details of the other book can
/// still be typed in. Nothing leaves that field before its window goes.
#[gpui_kit::test]
fn quit_saves_a_details_field_typed_in_beside_another_books_prompt(cx: &mut TestAppContext) {
    let (books, one, two) = open_pair(cx);
    one.document(false, cx);
    let b = books.two.join(".ruqoku/offline/second");
    two.queue(cx).write_now(&b, Folder::Existing, b"two".to_vec());
    two.request_quit(cx);
    assert!(cx.pending_prompt().unwrap().0.contains("Book 2"));
    one.with(cx, |app, w, cx| {
        let inspector = app.workspace().unwrap().read(cx).inspector().clone();
        let target = inspector.read(cx).target_chars_input().clone();
        target.update(cx, |s, cx| {
            s.focus(w, cx);
            s.replace_text_in_range(None, "3000", w, cx);
        });
    });
    cx.simulate_prompt_answer("Close without saving");
    cx.run_until_parked();
    assert!(cx.update(|cx| cx.windows().is_empty()));
    let p = Project::open_unlocked(&books.one, Lang::En).unwrap();
    let targets: Vec<_> = p.manuscript_documents().iter().filter_map(|id| p.item(id)?.target).collect();
    assert_eq!(targets.iter().map(|t| t.chars()).collect::<Vec<_>>(), [3000]);
}
