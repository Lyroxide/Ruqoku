//! Files that another program writes while Ruqoku reads them, counts them or
//! asks about them.

use super::*;
use ruqoku_core::comments::{self, Comment, Kind};

/// Lets what was begun go on for `n` steps, any of which another program can
/// come between.
fn steps(cx: &mut TestAppContext, n: usize) {
    for _ in 0..n {
        cx.executor().tick();
    }
}

/// Tells the window that `paths` were written, in the midst of what goes on.
fn rescan(cx: &mut TestAppContext, win: &Win, paths: &[&Path]) {
    let paths = paths.iter().map(|p| p.to_path_buf()).collect();
    let batch = ruqoku_core::watch::Batch { paths, everything: false };
    let scan = win.project(cx).read_with(cx, |m, _| m.project().scanner()).scan(&batch);
    win.with(cx, |_, cx| win.ws.update(cx, |ws, cx| ws.outside_changed(scan, cx)));
}

fn body(cx: &mut TestAppContext, win: &Win, id: &ItemId) -> String {
    win.project(cx).read_with(cx, |m, cx| m.current_body(id, cx).unwrap().plain_text())
}

fn in_trash(cx: &mut TestAppContext, win: &Win, id: &ItemId) -> bool {
    win.project(cx).read_with(cx, |m, _| m.project().in_trash(id))
}

fn conflicts(cx: &mut TestAppContext, win: &Win) -> Vec<PathBuf> {
    flush(cx, win);
    win.ws.read_with(cx, |ws, cx| ws.queue(cx).conflicts())
}

/// The files under `folder` with what they hold and when they were written.
fn files(folder: &Path) -> Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            let written = fs::metadata(&path).unwrap().modified().unwrap();
            found.push((path.clone(), fs::read(&path).unwrap(), written));
        }
    }
    found.sort();
    found
}

#[gpui::test]
fn a_merge_has_what_another_program_wrote_while_it_read(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let path = text_path(&f, &f.b);
    let mut overtaken = 0;
    for n in 0..8 {
        let both = vec![f.a.clone(), f.b.clone()];
        win.tree(cx).update(cx, |_, cx| cx.emit(TreeEvent::Run(TreeCommand::Merge, both)));
        steps(cx, n);
        let theirs = format!("外の版{n}");
        let merged = in_trash(cx, &win, &f.b);
        if !merged {
            fs::write(&path, format!("{theirs}\n")).unwrap();
        }
        win.settle(cx);
        assert!(in_trash(cx, &win, &f.b), "merged after {n} steps");
        if !merged {
            let joined = body(cx, &win, &f.a);
            assert!(joined.contains(&theirs), "after {n} steps: {joined}");
            overtaken += 1;
        }
        win.project(cx).update(cx, |m, cx| m.undo_tree(false, cx)).unwrap().unwrap();
        win.settle(cx);
        assert_eq!(body(cx, &win, &f.a), "一二三");
        if !merged {
            assert_eq!(body(cx, &win, &f.b), theirs, "undo brings back what they wrote");
        }
        assert!(conflicts(cx, &win).is_empty());
    }
    assert!(overtaken > 1, "the other program came between {overtaken} times");
    win.close(cx);
}

#[gpui::test]
fn a_document_opens_with_the_text_and_the_notes_its_files_have_by_then(cx: &mut TestAppContext) {
    setup(cx);
    let note = |text: &str, words: &str| {
        let at = Pos::new(0, 0)..Pos::new(0, "四".len());
        Comment::new(&notation::read_document(text), at, Kind::REVISION, words.into())
    };
    let mut overtaken = 0;
    for n in 0..6 {
        let f = fixture();
        let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
        p.save_comments(&f.b, &[note("四五", "前の覚え")]);
        p.queue().flush(Duration::from_secs(5)).unwrap();
        drop(p);
        let noted = attachments(&f, &f.b).join("comments.toml");
        let win = open(cx, &f.root);
        let (project, all) = (win.project(cx), win.manuscript(cx));
        // The whole manuscript is read at once, for one page.
        win.with(cx, |w, cx| win.ws.update(cx, |ws, cx| ws.open_in(0, &all, true, w, cx)));
        steps(cx, n);
        let opened = |cx: &mut TestAppContext| project.read_with(cx, |m, _| m.open_doc(&f.b).cloned());
        if opened(cx).is_none() {
            overtaken += 1;
            let path = text_path(&f, &f.b);
            fs::write(&path, "四季\n").unwrap();
            fs::write(&noted, comments::to_toml(&[note("四季", "後の覚え")])).unwrap();
            rescan(cx, &win, &[&path, &noted]);
            win.settle(cx);
            let doc = opened(cx).expect("the document is open");
            assert_eq!(text(cx, &doc), "四季", "after {n} steps");
            doc.update(cx, |m, cx| {
                let end = m.doc().end();
                m.add_comment(end..end, Kind::REVISION, "自分の覚え".into(), cx);
            });
            assert!(conflicts(cx, &win).is_empty());
            let kept = fs::read_to_string(&noted).unwrap();
            assert!(kept.contains("後の覚え") && kept.contains("自分の覚え"), "after {n} steps: {kept}");
        }
        win.close(cx);
    }
    assert!(overtaken > 1, "the other program came between {overtaken} times");
}

/// A program that syncs can leave a file half written for a while.
#[gpui::test]
fn notes_that_were_half_written_when_they_were_read_are_read_again(cx: &mut TestAppContext) {
    setup(cx);
    let note = |words: &str| {
        let at = Pos::new(0, 0)..Pos::new(0, "四".len());
        Comment::new(&notation::read_document("四五"), at, Kind::REVISION, words.into())
    };
    let mut overtaken = 0;
    for n in 0..6 {
        let f = fixture();
        let noted = attachments(&f, &f.b).join("comments.toml");
        fs::create_dir_all(noted.parent().unwrap()).unwrap();
        let whole = comments::to_toml(&[note("前の覚え")]);
        fs::write(&noted, &whole[..whole.len() / 2]).unwrap();
        let win = open(cx, &f.root);
        let (project, all) = (win.project(cx), win.manuscript(cx));
        win.with(cx, |w, cx| win.ws.update(cx, |ws, cx| ws.open_in(0, &all, true, w, cx)));
        steps(cx, n);
        let opened = |cx: &mut TestAppContext| project.read_with(cx, |m, _| m.open_doc(&f.b).cloned());
        if opened(cx).is_none() {
            overtaken += 1;
            fs::write(&noted, &whole).unwrap();
            rescan(cx, &win, &[&noted]);
            win.settle(cx);
            let doc = opened(cx).expect("the document is open");
            doc.update(cx, |m, cx| {
                let end = m.doc().end();
                m.add_comment(end..end, Kind::REVISION, "自分の覚え".into(), cx);
            });
            assert!(conflicts(cx, &win).is_empty());
            let kept = fs::read_to_string(&noted).unwrap();
            assert!(kept.contains("前の覚え") && kept.contains("自分の覚え"), "after {n} steps: {kept}");
        }
        win.close(cx);
    }
    assert!(overtaken > 1, "the other program came between {overtaken} times");
}

/// More documents are opened than are kept once they are hidden.
#[gpui::test]
fn documents_that_were_only_read_are_never_written(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let mut all = vec![f.a.clone(), f.b.clone()];
    for n in 1..=9 {
        // Each lies inside the one before the last, whose text has a folder then.
        let place = Place::LastIn(all[n - 1].clone());
        all.push(p.create_item(ItemKind::Text, &format!("C{n}"), place).unwrap());
    }
    p.queue().flush(Duration::from_secs(5)).unwrap();
    // Not how Ruqoku writes them.
    fs::write(p.text_path(&all[4]), "一行目\r\n\r\n二行目").unwrap();
    let missing = p.text_path(&all[5]);
    if missing.exists() {
        ruqoku_core::fsx::remove_durable(&missing).unwrap();
    }
    drop(p);
    let win = open(cx, &f.root);
    let before = files(&f.root.join("原稿"));
    // Each by itself, all of them on one page, and by themselves again.
    let page = win.manuscript(cx);
    for id in all.iter().chain([&page]).chain(&all[..3]) {
        win.open_item(cx, id);
        win.settle(cx);
    }
    flush(cx, &win);
    assert_eq!(files(&f.root.join("原稿")), before);
    win.close(cx);
    assert_eq!(files(&f.root.join("原稿")), before, "nor on closing");
}

#[gpui::test]
fn a_file_changed_while_it_is_counted_is_counted_again(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let path = text_path(&f, &f.b);
    for n in 0..8 {
        fs::write(&path, "四\n").unwrap();
        rescan(cx, &win, &[&path]);
        steps(cx, n);
        fs::write(&path, format!("{}\n", "字".repeat(n + 5))).unwrap();
        rescan(cx, &win, &[&path]);
        win.settle(cx);
        assert_eq!(win.ws(cx, |ws, _, cx| ws.manuscript_chars(cx)), Some(3 + n + 5), "after {n} steps");
    }
    win.close(cx);
}

#[gpui::test]
fn the_total_follows_a_text_that_is_reloaded_and_then_edited(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    win.open_item(cx, &f.a);
    let total = |cx: &mut TestAppContext| win.ws(cx, |ws, _, cx| ws.manuscript_chars(cx));
    assert_eq!(total(cx), Some(5));
    for theirs in ["一二三四五六七八", "一", "一二三"] {
        fs::write(text_path(&f, &f.a), format!("{theirs}\n")).unwrap();
        outside(cx, &win, &[text_path(&f, &f.a)]);
        win.type_text(cx, "字");
        win.settle(cx);
        assert_eq!(total(cx), Some(theirs.chars().count() + 1 + 2), "{theirs}");
        assert!(conflicts(cx, &win).is_empty());
    }
    win.close(cx);
}

#[gpui::test]
fn what_joins_the_trash_is_not_deleted_before_it_was_asked_about(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let (tree, project, research) = (win.tree(cx), win.project(cx), win.research(cx));
    let c = project
        .update(cx, |m, cx| m.command(cx, |p| p.create_item(ItemKind::Text, "C", Place::LastIn(research))))
        .unwrap();
    let (empty, cancel) = cx.update(|cx| (cx.t("tree.empty_trash"), cx.t("common.cancel")));
    let asked = |cx: &mut TestAppContext| {
        win.settle(cx);
        cx.pending_prompt().expect("a question").0
    };
    let of = |cx: &mut TestAppContext, n: usize, chars: usize| {
        cx.update(|cx| {
            let chars = cx.lang().format_chars(chars);
            cx.t_args("trash.confirm", &[("n", &n.to_string()), ("chars", &chars)])
        })
    };

    tree.update(cx, |t, cx| t.trash(std::slice::from_ref(&f.b), cx));
    tree.update(cx, |_, cx| cx.emit(TreeEvent::Run(TreeCommand::EmptyTrash, Vec::new())));
    // B is still being counted.
    tree.update(cx, |t, cx| t.trash(std::slice::from_ref(&f.a), cx));
    assert_eq!(asked(cx), of(cx, 2, 5), "A joined it");

    tree.update(cx, |t, cx| t.trash(std::slice::from_ref(&c), cx));
    cx.simulate_prompt_answer(&empty);
    assert_eq!(asked(cx), of(cx, 3, 5), "C joined it while the question was open");
    project.read_with(cx, |m, _| assert!([&f.a, &f.b, &c].iter().all(|id| m.project().in_trash(id))));
    cx.simulate_prompt_answer(&cancel);
    win.settle(cx);

    let only = vec![f.b.clone()];
    tree.update(cx, |_, cx| cx.emit(TreeEvent::Run(TreeCommand::DeletePermanently, only)));
    assert_eq!(asked(cx), of(cx, 1, 2));
    let delete = cx.update(|cx| cx.t("tree.delete_permanently"));
    cx.simulate_prompt_answer(&delete);
    win.settle(cx);
    project.read_with(cx, |m, _| {
        let p = m.project();
        assert!(p.item(&f.b).is_none());
        assert!(p.in_trash(&f.a) && p.in_trash(&c), "the rest stays");
    });
    win.close(cx);
}

/// A child is put inside a document while that is read for a copy.
#[gpui::test]
fn a_copy_never_comes_without_the_text_of_what_is_in_it(cx: &mut TestAppContext) {
    setup(cx);
    for n in 0..6 {
        let f = fixture();
        let win = open(cx, &f.root);
        let (project, ms) = (win.project(cx), win.manuscript(cx));
        let count = |cx: &mut TestAppContext| project.read_with(cx, |m, _| m.project().manuscript_documents().len());
        win.tree(cx).update(cx, |_, cx| cx.emit(TreeEvent::Run(TreeCommand::Duplicate, vec![f.a.clone()])));
        steps(cx, n);
        let copied = count(cx) > 2;
        let inside = Place::LastIn(f.a.clone());
        project.update(cx, |m, cx| m.command(cx, |p| p.move_items(std::slice::from_ref(&f.b), inside))).unwrap();
        win.settle(cx);
        let changed = cx.update(|cx| cx.t(ruqoku_core::project::StoreError::Changed.key()));
        let refused = win.notice_texts(cx).contains(&changed);
        assert_eq!(count(cx) == 2, refused, "after {n} steps");
        assert!(!(copied && refused));
        for id in project.read_with(cx, |m, _| m.project().subtree(&ms)) {
            if project.read_with(cx, |m, _| m.project().is_document(&id)) {
                assert!(["一二三", "四五"].contains(&body(cx, &win, &id).as_str()), "after {n} steps");
            }
        }
        win.close(cx);
    }
}

/// 猫と犬 in Shift_JIS.
const THEIRS: &[u8] = b"\x94\x4C\x82\xC6\x8C\xA2\r\n";

#[gpui::test]
fn their_version_in_another_encoding_opens_as_it_would_from_the_file(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let path = text_path(&f, &f.a);
    win.open_item(cx, &f.a);
    win.press(cx, "end");
    win.type_text(cx, "四");
    fs::write(&path, THEIRS).unwrap();
    assert_eq!(conflicts(cx, &win), [path.clone()]);
    win.ws(cx, |ws, _, cx| ws.resolve_conflict(path.clone(), false, cx));
    win.settle(cx);
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "猫と犬");
    assert!(doc.read_with(cx, |m, _| m.buffer().is_read_only()));
    win.type_text(cx, "X");
    assert!(conflicts(cx, &win).is_empty());
    assert_eq!(fs::read(&path).unwrap(), THEIRS, "their file stays as it is");

    let rewrite = cx.update(|cx| cx.t("doc.rewrite_utf8"));
    win.click_on(cx, "doc-read-only");
    cx.simulate_prompt_answer(&rewrite);
    win.settle(cx);
    assert!(conflicts(cx, &win).is_empty());
    assert_eq!(fs::read_to_string(&path).unwrap(), "猫と犬\n", "until the writer converts it");
    win.close(cx);
}

/// Ruby for names is worked out from the texts as the writer went through them.
#[gpui::test]
fn names_get_no_ruby_in_a_text_that_changed_under_their_review(cx: &mut TestAppContext) {
    use ruqoku_core::project::PageNames;
    setup(cx);
    let f = fixture();
    set_texts(&f, "蒼穹を見た。", "蒼穹だ。");
    let (_, pages) = name_pages(&f, &["蒼穹"]);
    let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let names = PageNames { reading: Some("そら".into()), ruby: true, ..PageNames::default() };
    p.set_meta(&pages, MetaChange::Names(names)).unwrap();
    p.queue().flush(Duration::from_secs(5)).unwrap();
    drop(p);
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::RubyNamesInManuscript), cx));
    win.settle(cx);
    assert!(win.ws.read_with(cx, |ws, _| ws.ruby_review().is_some()));
    fs::write(text_path(&f, &f.a), "蒼穹、蒼穹、蒼穹。\n").unwrap();
    outside(cx, &win, &[text_path(&f, &f.a)]);
    assert!(win.ws.read_with(cx, |ws, _| ws.ruby_review().is_some()));
    win.press(cx, "enter");
    win.settle(cx);
    let written = |cx: &mut TestAppContext, id: &ItemId| {
        let doc = win.project(cx).read_with(cx, |m, cx| m.current_body(id, cx)).unwrap();
        notation::write_document(&doc).trim_end().to_string()
    };
    assert_eq!(written(cx, &f.a), "蒼穹、蒼穹、蒼穹。");
    assert_eq!(written(cx, &f.b), "｜蒼穹《そら》だ。");
    win.close(cx);
}
