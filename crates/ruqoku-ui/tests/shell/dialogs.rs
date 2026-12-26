//! Dialogs, writing history, compare and notices.

use super::*;
use ruqoku_core::workspace::MIN_WINDOW;
use ruqoku_ui::notices::Line;
use ruqoku_ui::posting::Chooser;

fn run(cx: &mut TestAppContext, win: &Win, action: &str) {
    win.with(cx, |w, cx| {
        let action = cx.build_action(action, None).unwrap();
        w.dispatch_action(action, cx);
    });
    win.settle(cx);
}

fn speak(cx: &mut TestAppContext, win: &Win, lang: Lang) {
    cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.language = Some(lang)));
    win.settle(cx);
}

/// `dialog` is wholly in the window, and each of `buttons` wholly in it.
fn fits(cx: &mut TestAppContext, win: &Win, dialog: &'static str, buttons: &[&'static str]) {
    let window = win.with(cx, |w, _| w.viewport_size());
    let panel = win.bounds_of(cx, dialog);
    let lang = cx.update(|cx| cx.lang());
    assert!(
        panel.top() >= px(0.0)
            && panel.left() >= px(0.0)
            && panel.bottom() <= window.height
            && panel.right() <= window.width,
        "{dialog} in {lang:?}: {panel:?} runs out of {window:?}"
    );
    for button in buttons {
        let at = win.bounds_of(cx, button);
        assert!(
            at.top() >= panel.top()
                && at.left() >= panel.left()
                && at.bottom() <= panel.bottom()
                && at.right() <= panel.right(),
            "{button} in {lang:?}: {at:?} runs out of {dialog}, {panel:?}"
        );
    }
}

fn posting(cx: &mut TestAppContext, win: &Win) -> Entity<Chooser> {
    run(cx, win, "ruqoku::CopyForPosting");
    win.ws.read_with(cx, |ws, _| ws.chooser().expect("the dialog").clone())
}

#[gpui::test]
fn dialogs_keep_their_buttons_in_the_smallest_window(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let dir = tempfile::TempDir::new().unwrap();
    let novel = dir.path().join("連載.txt");
    fs::write(&novel, "第一話　出会い\n\n晴れ。\n\n第二話\n雨。\n").unwrap();
    let win = open_sized(cx, &f.root, size(px(MIN_WINDOW.0), px(MIN_WINDOW.1)));
    win.open_item(cx, &f.a);
    win.focus_pane(cx, 0);
    let dialogs: [(&str, &'static str, &[&'static str]); 10] = [
        ("QuickOpen", "finder", &["finder-list"]),
        ("CommandPalette", "finder", &["finder-list"]),
        ("SaveLayout", "finder", &["finder-save"]),
        ("TakeSnapshotTitled", "snapshot-prompt", &["snapshot-prompt-cancel", "snapshot-prompt-take"]),
        ("AddWebPage", "web-prompt", &["web-prompt-cancel", "web-prompt-add"]),
        ("NewFromTemplate", "template-dialog", &["sheet.duplicate", "cancel-template", "commit-template"]),
        ("SaveDocumentTemplate", "template-dialog", &["cancel-template", "commit-template"]),
        ("SaveProjectTemplate", "template-dialog", &["cancel-template", "commit-template"]),
        ("CopyForPosting", "chooser", &["chooser-cancel", "chooser-copy"]),
        ("Export", "export-dialog", &["export-cancel", "export-confirm"]),
    ];
    for lang in [Lang::En, Lang::Ja] {
        speak(cx, &win, lang);
        for (action, dialog, buttons) in dialogs {
            run(cx, &win, &format!("ruqoku::{action}"));
            fits(cx, &win, dialog, buttons);
            win.press(cx, "escape");
            win.settle(cx);
            assert!(!win.shown(cx, dialog), "Escape closes {action}");
        }
        let files = vec![novel.clone()];
        win.ws(cx, move |ws, w, cx| ws.open_import(files, None, w, cx));
        win.settle(cx);
        fits(cx, &win, "import-dialog", &["import-cancel", "import-confirm"]);
        win.press(cx, "escape");
        win.settle(cx);
    }
    win.close(cx);
}

#[gpui::test]
fn the_print_preview_keeps_its_buttons_in_the_smallest_window(cx: &mut TestAppContext) {
    use ruqoku_ui::export_dialog::Format;
    setup(cx);
    let f = fixture();
    let win = open_sized(cx, &f.root, size(px(MIN_WINDOW.0), px(MIN_WINDOW.1)));
    win.open_item(cx, &f.a);
    run(cx, &win, "ruqoku::Export");
    let export = win.ws.read_with(cx, |ws, _| ws.export_dialog().unwrap().clone());
    for lang in [Lang::En, Lang::Ja] {
        speak(cx, &win, lang);
        for format in [Format::Pdf, Format::Epub, Format::Docx] {
            export.update(cx, |d, cx| d.set_format(format, cx));
            win.settle(cx);
            fits(cx, &win, "book-preview", &["book-back", "book-settings", "book-export"]);
            let (back, settings) = (win.bounds_of(cx, "book-back"), win.bounds_of(cx, "book-settings"));
            assert!(back.bottom() <= settings.top(), "the settings have a strip of their own");
        }
    }
    win.click_on(cx, "book-back");
    win.settle(cx);
    assert!(win.ws.read_with(cx, |ws, _| ws.export_dialog().is_none()), "back to the text");
    win.close(cx);
}

#[gpui::test]
fn versions_in_conflict_are_settled_in_the_smallest_window(cx: &mut TestAppContext) {
    let (_f, win, path) = in_conflict(cx, "一二三", "四", "外の版\n");
    gpui_kit::VisualTestContext::from_window(win.window, cx)
        .simulate_resize(size(px(MIN_WINDOW.0), px(MIN_WINDOW.1)));
    win.settle(cx);
    for lang in [Lang::En, Lang::Ja] {
        speak(cx, &win, lang);
        fits(cx, &win, "compare", &["compare-mine", "compare-theirs"]);
        let answers = win.bounds_of(cx, "compare-mine").top();
        for text in ["compare-older", "compare-newer"] {
            let at = win.bounds_of(cx, text);
            assert!(at.bottom() < answers && at.size.height > px(230.0), "{text} in {lang:?} is cut: {at:?}");
        }
    }
    win.click_on(cx, "compare-theirs");
    flush(cx, &win);
    assert!(win.ws.read_with(cx, |ws, cx| ws.queue(cx).conflicts()).is_empty());
    assert_eq!(fs::read_to_string(&path).unwrap(), "外の版\n");
    win.close(cx);
}

#[gpui::test]
fn quick_open_turns_to_the_commands_and_back(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.press(cx, "ctrl-p");
    let finder = win.ws.read_with(cx, |ws, _| ws.finder().unwrap().clone());
    let first = |cx: &mut TestAppContext, typed: &str| {
        win.with(cx, |w, cx| finder.update(cx, |f, cx| f.set_query(typed, w, cx)));
        win.settle(cx);
        finder.read_with(cx, |f, _| f.rows()[0][0].to_string())
    };
    let command = cx.update(|cx| cx.t("cmd.take_snapshot_titled"));
    assert_eq!(first(cx, &format!(">{command}")), command);
    assert_eq!(first(cx, "B"), "B", "the titles once the sign is gone");
    assert_eq!(first(cx, &format!("＞{command}")), command, "as a Japanese input method writes it");
    win.press(cx, "enter");
    win.settle(cx);
    assert!(win.ws.read_with(cx, |ws, _| ws.snapshot_prompt().is_some()), "the command runs");
    win.close(cx);
}

#[gpui::test]
fn a_title_that_is_found_comes_before_the_search_of_the_text(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.press(cx, "ctrl-p");
    let finder = win.ws.read_with(cx, |ws, _| ws.finder().unwrap().clone());
    win.type_text(cx, "B");
    win.settle(cx);
    let onward = cx.update(|cx| cx.t_args("finder.search_text", &[("words", "B")]));
    finder.read_with(cx, |f, _| {
        assert_eq!(f.rows().iter().map(|r| r[0]).collect::<Vec<_>>(), ["B", onward.as_str()]);
    });
    win.press(cx, "enter");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    win.close(cx);
}

#[gpui::test]
fn a_saved_layout_is_deleted_from_the_list(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.choose_finder(cx, FinderKind::Commands, "Save workspace layout");
    win.choose_finder(cx, FinderKind::SaveLayout, "Drafting");
    let before = win.items(cx);
    run(cx, &win, "ruqoku::ApplyLayout");
    win.click_on(cx, "finder-delete-0");
    win.settle(cx);
    assert!(win.ws.read_with(cx, |ws, _| ws.finder().is_none()));
    assert!(cx.has_pending_prompt(), "it asks first");
    let delete = cx.update(|cx| cx.t("sheet.delete"));
    cx.simulate_prompt_answer(&delete);
    win.settle(cx);
    assert_eq!(win.items(cx), before, "the window stays as it is");
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    assert!(p.load_layouts().unwrap().is_empty());
}

#[gpui::test]
fn a_notice_stands_over_the_band_and_offers_to_undo(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    win.project(cx).update(cx, |m, cx| {
        m.command(cx, |p| p.rename(&f.b, "乙")).unwrap();
    });
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    let step = win.project(cx).read_with(cx, |m, _| m.project().next_undo());
    notices.update(cx, |n, cx| {
        n.clear(cx);
        n.undoable("renamed", step, cx);
    });
    win.settle(cx);
    let (shown, band) = (win.bounds_of(cx, "notices"), win.bounds_of(cx, "band"));
    assert!(shown.bottom() <= band.top(), "{shown:?} lies over the band, {band:?}");
    let id = notices.read_with(cx, |n, _| n.list()[0].id);
    win.click_on(cx, Box::leak(format!("notice-action-{id}").into_boxed_str()));
    win.settle(cx);
    assert_eq!(tree_titles(cx, &win), ["A", "B"]);
    assert!(notices.read_with(cx, |n, _| n.list().is_empty()), "the notice goes with it");
    win.close(cx);
}

/// Undo takes back the last change, so only the notice of that one offers it.
#[gpui::test]
fn a_notice_offers_to_undo_nothing_but_the_last_change(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let (project, notices) = (win.project(cx), win.ws.read_with(cx, |ws, _| ws.notices().clone()));
    let trashed = |cx: &mut TestAppContext, id: &ItemId| {
        project.update(cx, |m, cx| m.command(cx, |p| p.move_to_trash(std::slice::from_ref(id)))).unwrap();
        let step = project.read_with(cx, |m, _| m.project().next_undo());
        notices.update(cx, |n, cx| n.undoable("trashed", step, cx));
        win.settle(cx);
        step
    };
    let offers = |cx: &mut TestAppContext| {
        notices.read_with(cx, |n, _| n.list().iter().map(|n| n.action.is_some()).collect::<Vec<_>>())
    };
    let first = trashed(cx, &f.b);
    assert_eq!(offers(cx), [true]);
    trashed(cx, &f.a);
    assert_eq!(offers(cx), [false, true], "the first is not the last any more");
    project.update(cx, |m, cx| m.undo_tree(false, cx)).unwrap().unwrap();
    win.settle(cx);
    assert_eq!(offers(cx), [false, false]);

    // Pressed in the moment before the notice loses it.
    let undo = NoticeAction::UndoTree(first.unwrap());
    let ms = win.manuscript(cx);
    project.update(cx, |m, cx| m.command(cx, |p| p.create_item(ItemKind::Text, "C", Place::LastIn(ms)))).unwrap();
    notices.update(cx, |_, cx| cx.emit(NoticeEvent::Action(undo)));
    win.settle(cx);
    assert_eq!(tree_titles(cx, &win), ["A", "C"], "nothing else is undone in its place");
    win.close(cx);
}

/// The keys are moved to a notice, as with Tab, which is read and answered at
/// leisure, and go back to the text once it is gone.
#[gpui::test]
fn a_notice_with_the_keys_on_it_stays_and_then_gives_them_back(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let (project, notices) = (win.project(cx), win.ws.read_with(cx, |ws, _| ws.notices().clone()));
    let post = |cx: &mut TestAppContext, title: &str| {
        project.update(cx, |m, cx| m.command(cx, |p| p.rename(&f.b, title))).unwrap();
        let step = project.read_with(cx, |m, _| m.project().next_undo());
        win.focus_pane(cx, 0);
        notices.update(cx, |n, cx| {
            n.clear(cx);
            n.undoable("renamed", step, cx);
        });
        win.settle(cx);
        for _ in 0..200 {
            let on_it = win.with(cx, |w, cx| notices.read(cx).list()[0].focus.contains_focused(w, cx));
            if on_it {
                return;
            }
            win.tab_from_button(cx);
        }
        panic!("the keys never come to the notice");
    };
    let left = |cx: &mut TestAppContext| notices.read_with(cx, |n, _| n.list().len());
    post(cx, "乙");
    win.wait(cx, 20_000);
    assert_eq!(left(cx), 1, "it stays while the keys are on it");
    win.press_focused_button(cx);
    win.settle(cx);
    assert_eq!(left(cx), 0);
    assert_eq!(tree_titles(cx, &win), ["A", "B"], "its button does what it says");
    assert!(win.editor_focused(cx, 0));
    win.type_text(cx, "字");
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "字一二三", "the keys work in the text at once");

    post(cx, "丙");
    win.focus_pane(cx, 0);
    win.wait(cx, 20_000);
    assert_eq!(left(cx), 0, "it goes by itself once the keys have left it");

    // What it offered goes as another change is made.
    post(cx, "丁");
    project.update(cx, |m, cx| m.command(cx, |p| p.rename(&f.b, "戊"))).unwrap();
    win.settle(cx);
    assert!(win.editor_focused(cx, 0), "the button that had them is gone");
    win.close(cx);
}

#[gpui::test]
fn notices_keep_off_the_line_being_written(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, &"行を書く。\n".repeat(80), "別");
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    win.focus_pane(cx, 0);
    win.press(cx, "ctrl-end");
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    notices.update(cx, |n, cx| n.error("the message ".repeat(8), cx));
    win.settle(cx);
    let pane = win.pane(cx, 0);
    for keys in ["up", "up up up", "pageup"] {
        for _ in 0..2 {
            win.press(cx, keys);
            win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_editor::actions::ToggleWritingMode), cx));
            win.settle(cx);
            let line = cx.update(|cx| Line::in_pane(&pane, cx)).expect("a caret on the page");
            let shown = win.bounds_of(cx, "notices");
            let apart = shown.right().as_f32() <= line.left
                || shown.left().as_f32() >= line.right
                || shown.bottom().as_f32() <= line.top
                || shown.top().as_f32() >= line.bottom;
            assert!(apart, "{shown:?} covers {line:?}");
        }
    }
    win.close(cx);
}

#[gpui::test]
fn the_text_for_posting_is_read_and_checked_before_it_is_copied(cx: &mut TestAppContext) {
    use ruqoku_core::comments::Kind;
    use ruqoku_core::export::CommentExport;

    setup(cx);
    let f = fixture();
    set_texts(&f, &format!("雨。\n｜東京《{}》", "と".repeat(60)), "四五");
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    win.focus_pane(cx, 0);
    let doc = win.doc(cx, 0);
    doc.update(cx, |m, cx| {
        m.add_comment(Pos::new(0, 0)..Pos::new(0, 3), Kind::REVISION, "要確認".into(), cx);
    });
    let chooser = posting(cx, &win);
    let names = cx.update(|cx| [cx.t("export.scope.document"), cx.t("export.scope.manuscript")]);
    chooser.read_with(cx, |d, _| assert_eq!(d.scopes(), names));
    let has = |cx: &mut TestAppContext, words: &str| {
        win.settle(cx);
        chooser.read_with(cx, |d, _| d.lines().unwrap().iter().any(|l| l.contains(words)))
    };
    assert!(has(cx, "雨。") && !has(cx, "四五"), "the document in front");
    chooser.update(cx, |d, cx| d.choose_scope(1, cx));
    assert!(has(cx, "雨。") && has(cx, "四五"), "the whole manuscript");
    assert!(!has(cx, "要確認"), "notes are left out unless they are asked for");
    chooser.update(cx, |d, cx| d.choose_notes(CommentExport::EndnotesAll, cx));
    assert!(has(cx, "要確認"));

    chooser.update(cx, |d, cx| d.choose_site(Profile::Kakuyomu, cx));
    win.settle(cx);
    win.click_on(cx, "copy-problem-0");
    win.settle(cx);
    assert!(!win.shown(cx, "chooser"), "Show leaves for the ruby that is too long");
    assert_eq!(win.caret(cx, 0).0, 1);
    assert!(cx.read_from_clipboard().is_none(), "nothing was copied");
    win.close(cx);
}

/// B lies inside A, which is open.
fn one_inside_the_other(cx: &mut TestAppContext) -> (Fixture, Win) {
    setup(cx);
    let f = fixture();
    let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    p.move_items(std::slice::from_ref(&f.b), Place::LastIn(f.a.clone())).unwrap();
    p.queue().flush(Duration::from_secs(5)).unwrap();
    drop(p);
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    (f, win)
}

#[gpui::test]
fn a_document_is_exported_without_those_inside_it(cx: &mut TestAppContext) {
    use ruqoku_core::export::{Scope, Split};
    let (f, win) = one_inside_the_other(cx);
    emit(cx, &win, TreeEvent::Run(TreeCommand::Export, vec![f.a.clone()]));
    let dialog = win.ws.read_with(cx, |ws, _| ws.export_dialog().unwrap().clone());
    dialog.update(cx, |d, cx| d.choose(cx, |c| c.files.split = Split::One));
    for (scope, both) in [(Scope::Document, false), (Scope::Selection, true), (Scope::Manuscript, true)] {
        dialog.update(cx, |d, cx| d.set_scope(scope.clone(), cx));
        win.settle(cx);
        dialog.read_with(cx, |d, _| {
            assert_eq!(d.choice().scope, scope);
            let written = d.opening().unwrap().join("\n");
            assert!(written.contains("一二三"), "{scope:?}: {written}");
            assert_eq!(written.contains("四五"), both, "{scope:?}: {written}");
        });
    }
    win.close(cx);
}

#[gpui::test]
fn a_document_is_copied_for_posting_without_those_inside_it(cx: &mut TestAppContext) {
    let (f, win) = one_inside_the_other(cx);
    let [document, manuscript] = cx.update(|cx| [cx.t("export.scope.document"), cx.t("export.scope.manuscript")]);
    let offered = |cx: &mut TestAppContext| {
        let chooser = posting(cx, &win);
        let names = chooser.read_with(cx, |d, _| d.scopes().iter().map(|n| n.to_string()).collect::<Vec<_>>());
        let both = (0..names.len()).map(|scope| {
            chooser.update(cx, |d, cx| d.choose_scope(scope, cx));
            win.settle(cx);
            let lines = chooser.read_with(cx, |d, _| d.lines().unwrap());
            assert!(lines.iter().any(|l| l.contains("一二三")), "{lines:?}");
            lines.iter().any(|l| l.contains("四五"))
        });
        let both: Vec<bool> = both.collect();
        win.press(cx, "escape");
        win.settle(cx);
        names.into_iter().zip(both).collect::<Vec<_>>()
    };
    win.focus_pane(cx, 0);
    assert_eq!(offered(cx), [(document.clone(), false), (manuscript.clone(), true)]);
    win.tree(cx).update(cx, |t, cx| t.select_only(&f.a, cx));
    win.focus_tree(cx);
    assert_eq!(offered(cx), [("A".into(), true), (document, false), (manuscript, true)], "what is chosen, with all in it");
    win.close(cx);
}

#[gpui::test]
fn line_endings_and_encoding_are_chosen_together(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    run(cx, &win, "ruqoku::Export");
    let export = win.ws.read_with(cx, |ws, _| ws.export_dialog().unwrap().clone());
    for (downs, crlf, bom) in [("down down down down", true, true), ("down", false, false)] {
        win.click_on(cx, "export.encoding");
        win.settle(cx);
        win.press(cx, downs);
        win.press(cx, "enter");
        win.settle(cx);
        export.read_with(cx, |d, _| assert_eq!((d.choice().opts.crlf, d.choice().opts.bom), (crlf, bom)));
        let opening = export.read_with(cx, |d, _| d.opening().unwrap());
        assert_eq!(opening[0].starts_with('\u{feff}'), bom);
    }
    win.close(cx);
}
