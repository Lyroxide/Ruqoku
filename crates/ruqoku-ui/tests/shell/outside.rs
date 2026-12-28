use super::*;
use ruqoku_core::comments::{self, Comment, Kind};
use ruqoku_core::project::StoreError;

fn steps(cx: &mut TestAppContext, n: usize) {
    for _ in 0..n {
        cx.executor().tick();
    }
}

fn rescan(cx: &mut TestAppContext, win: &Win, paths: &[&Path]) {
    let paths = paths.iter().map(|p| p.to_path_buf()).collect();
    let batch = ruqoku_core::watch::Batch { paths, everything: false };
    let scan = win.project(cx).read_with(cx, |m, _| m.project().scanner()).scan(&batch);
    win.with(cx, |_, cx| win.ws.update(cx, |ws, cx| ws.outside_changed(scan, cx)));
}

fn body(cx: &mut TestAppContext, win: &Win, id: &ItemId) -> String {
    win.project(cx).read_with(cx, |m, cx| m.current_body(id, cx).unwrap().plain_text())
}

fn conflicts(cx: &mut TestAppContext, win: &Win) -> Vec<PathBuf> {
    flush(cx, win);
    win.ws.read_with(cx, |ws, cx| ws.queue(cx).conflicts())
}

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
fn tree_undo_after_a_split_checks_stored_notes_not_reanchored_positions(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let note =
        Comment::new(&notation::read_document("一二三"), Pos::default()..Pos::new(0, 3), Kind::REVISION, "A".into());
    write_comments(&f, &[(&f.a, &[note])]);
    let notes = attachments(&f, &f.a).join("comments.toml");
    let original = fs::read(&notes).unwrap();
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let path = text_path(&f, &f.a);
    fs::write(&path, "前一二三\n").unwrap();
    rescan(cx, &win, &[&path]);
    win.settle(cx);
    let shown = win.doc(cx, 0).read_with(cx, |m, _| m.comments()[0].clone());
    assert_eq!(shown.range(), Pos::new(0, 3)..Pos::new(0, 6));
    win.press(cx, "home right right secondary-k escape");
    assert_eq!(body(cx, &win, &f.a), "前一");
    let project = win.project(cx);
    project.update(cx, |m, cx| m.undo_tree(false, cx)).unwrap().unwrap();
    assert_eq!(body(cx, &win, &f.a), "前一二三");
    project.update(cx, |m, cx| m.undo_tree(true, cx)).unwrap().unwrap();
    flush(cx, &win);
    assert_eq!(fs::read(&notes).unwrap(), original, "the split never rewrote the note");

    fs::write(&notes, comments::to_toml(&[shown])).unwrap();
    assert_eq!(project.update(cx, |m, cx| m.undo_tree(false, cx)), Some(Err(StoreError::Changed)));
    win.close(cx);
}

#[gpui::test]
fn tree_undo_after_a_merge_keeps_reanchored_source_notes_on_disk(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let note = |text: &str| {
        Comment::new(&notation::read_document(text), Pos::default()..Pos::new(0, 3), Kind::REVISION, text.into())
    };
    write_comments(&f, &[(&f.a, &[note("一二三")]), (&f.b, &[note("四五")])]);
    let notes = || [&f.a, &f.b].map(|id| fs::read(attachments(&f, id).join("comments.toml")).unwrap());
    let original = notes();
    fs::write(text_path(&f, &f.a), "前一二三\n").unwrap();
    fs::write(text_path(&f, &f.b), "前四五\n").unwrap();
    let win = open(cx, &f.root);
    let project = win.project(cx);
    assert!(project.read_with(cx, |m, _| m.open_doc(&f.b).is_none()));
    emit(cx, &win, TreeEvent::Run(TreeCommand::Merge, vec![f.a.clone(), f.b.clone()]));
    win.settle(cx);
    assert!(in_trash(cx, &win, &f.b));
    let anchors = win.doc(cx, 0).read_with(cx, |m, _| m.comments().iter().map(Comment::range).collect::<Vec<_>>());
    assert_eq!(anchors, [Pos::new(0, 3)..Pos::new(0, 6), Pos::new(2, 3)..Pos::new(2, 6)]);
    project.update(cx, |m, cx| m.undo_tree(false, cx)).unwrap().unwrap();
    assert!(!in_trash(cx, &win, &f.b));
    assert_eq!(body(cx, &win, &f.b), "前四五");
    flush(cx, &win);
    assert_eq!(notes(), original);
    project.update(cx, |m, cx| m.undo_tree(true, cx)).unwrap().unwrap();
    assert!(in_trash(cx, &win, &f.b));
    win.close(cx);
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

#[gpui::test]
fn documents_that_were_only_read_are_never_written(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let mut all = vec![f.a.clone(), f.b.clone()];
    for n in 1..=9 {
        let place = Place::LastIn(all[n - 1].clone());
        all.push(p.create_item(ItemKind::Text, &format!("C{n}"), place).unwrap());
    }
    p.queue().flush(Duration::from_secs(5)).unwrap();
    fs::write(p.text_path(&all[4]), "一行目\r\n\r\n二行目").unwrap();
    ruqoku_core::fsx::remove_durable(&p.text_path(&all[5])).unwrap();
    drop(p);
    let win = open(cx, &f.root);
    let before = files(&f.root.join("原稿"));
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
fn losing_the_quoted_text_on_disk_does_not_rewrite_the_note(cx: &mut TestAppContext) {
    let original = notation::read_document("雨だ。");
    let f = fixture_with(cx, "雨だ。", "四五");
    let range = original.start()..Pos::new(0, "雨".len());
    let note = Comment::new(&original, range, Kind::REVISION, "あとで".into());
    write_comments(&f, &[(&f.a, std::slice::from_ref(&note))]);
    let file = attachments(&f, &f.a).join("comments.toml");
    let saved = fs::read(&file).unwrap();
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let doc = win.doc(cx, 0);
    let path = text_path(&f, &f.a);
    fs::write(&path, "書き直し。\n").unwrap();
    outside(cx, &win, std::slice::from_ref(&path));
    assert!(doc.read_with(cx, |m, _| m.comments()[0].is_point()));
    flush(cx, &win);
    assert_eq!(fs::read(&file).unwrap(), saved);
    fs::write(&path, "雨だ。\n").unwrap();
    outside(cx, &win, &[path]);
    assert_eq!(doc.read_with(cx, |m, _| m.comments()[0].clone()), note);
    win.close(cx);
    assert_eq!(fs::read(file).unwrap(), saved);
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
    let (empty, cancel) = cx.update(|cx| (cx.t("cmd.empty_trash"), cx.t("common.cancel")));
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
        let why = [StoreError::Changed, StoreError::TextUnavailable].map(|e| cx.update(|cx| cx.t(e.key())));
        let notices = win.notice_texts(cx);
        let refused = notices.iter().any(|n| why.contains(n));
        assert_eq!(count(cx) == 2, refused, "after {n} steps: {notices:?}");
        assert!(!(copied && refused));
        for id in project.read_with(cx, |m, _| m.project().subtree(&ms)) {
            if project.read_with(cx, |m, _| m.project().is_document(&id)) {
                assert!(["一二三", "四五"].contains(&body(cx, &win, &id).as_str()), "after {n} steps");
            }
        }
        win.close(cx);
    }
}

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
    win.ws(cx, |ws, w, cx| ws.resolve_conflict(path.clone(), false, w, cx));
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

#[gpui::test]
fn names_get_no_ruby_in_a_text_that_changed_under_their_review(cx: &mut TestAppContext) {
    use ruqoku_core::project::PageNames;
    let f = fixture_with(cx, "蒼穹を見た。", "蒼穹だ。");
    let (_, pages) = name_pages(&f, &["蒼穹"]);
    let names = PageNames { reading: Some("そら".into()), ruby: true, ..PageNames::default() };
    change_pages(&f, [(pages.as_slice(), MetaChange::Names(names))]);
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    win.dispatch_and_settle(cx, ruqoku_ui::actions::RubyNamesInManuscript);
    assert!(win.ws.read_with(cx, |ws, _| ws.ruby_review().is_some()));
    fs::write(text_path(&f, &f.a), "蒼穹、蒼穹、蒼穹。\n").unwrap();
    outside(cx, &win, &[text_path(&f, &f.a)]);
    assert!(win.ws.read_with(cx, |ws, _| ws.ruby_review().is_some()));
    win.press(cx, "enter");
    win.settle(cx);
    assert_eq!(win.written(cx, &f.a), "蒼穹、蒼穹、蒼穹。");
    assert_eq!(win.written(cx, &f.b), "｜蒼穹《そら》だ。");
    win.close(cx);
}
