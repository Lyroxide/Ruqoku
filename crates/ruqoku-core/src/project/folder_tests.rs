use super::*;
use crate::watch::Batch;
use std::time::Duration;

fn put(path: PathBuf, bytes: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn open_chapters() -> (tempfile::TempDir, PathBuf, Project, ItemId, ItemId, ItemId) {
    let dir = tempfile::tempdir().unwrap();
    let root = Project::create(dir.path(), "夜明け", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
    let mut p = Project::open_unlocked(&root, Lang::Ja).unwrap();
    let ch = p.create_item(ItemKind::Folder, "第一章", Place::LastIn(p.manifest.manuscript.clone())).unwrap();
    let a = p.create_item(ItemKind::Text, "始まり", Place::LastIn(ch.clone())).unwrap();
    let b = p.create_item(ItemKind::Text, "始まり", Place::LastIn(ch.clone())).unwrap();
    p.set_meta(std::slice::from_ref(&a), MetaChange::Label(Some("lbl-01".into()))).unwrap();
    p.change_card_link(ch.as_str(), &a, &b, CardLinkChange::Set("next".into())).unwrap();
    p.create_collection("Favorites", None, CollectionKind::Manual { items: vec![b.clone(), a.clone()] }).unwrap();
    p.save_plain(&a, TextKind::Notes, "朝のメモ");
    for title in ["earlier", "later"] {
        p.take_snapshot(&a, &Document::from_plain(title), SnapshotKind::Manual, title, None);
    }
    flush(&p);
    put(p.text_path(&a), "｜朝《あさ》\r\n");
    put(p.text_path(&b), "続き\n");
    drop(p);
    let p = Project::open(&root, false, Lang::Ja).unwrap();
    (dir, root, p, ch, a, b)
}

fn flush(p: &Project) {
    p.queue().flush(Duration::from_secs(60)).unwrap();
    assert_eq!(p.queue().conflicts(), Vec::<PathBuf>::new());
}

#[test]
fn case_only_renames_do_not_add_a_number() {
    let temp = tempfile::tempdir().unwrap();
    let root = Project::create(temp.path(), "Names", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
    let mut p = Project::open(&root, false, Lang::En).unwrap();
    let folder = p.create_item(ItemKind::Folder, "part", Place::LastIn(p.manifest.manuscript.clone())).unwrap();
    let a = p.create_item(ItemKind::Text, "scene", Place::LastIn(folder.clone())).unwrap();
    p.save_text(&a, Document::from_plain("hello"), vec![]);
    flush(&p);
    p.rename(&a, "Scene").unwrap();
    p.rename(&folder, "Part").unwrap();
    flush(&p);
    assert_eq!(p.text_path(&a), root.join("原稿/Part/Scene.txt"));
    assert_eq!(fs::read_dir(root.join("原稿")).unwrap().next().unwrap().unwrap().file_name(), "Part");
    assert_eq!(fs::read_dir(p.item_path(&folder)).unwrap().next().unwrap().unwrap().file_name(), "Scene.txt");
    assert_eq!(fs::read_to_string(p.text_path(&a)).unwrap(), "hello\n");
}

#[test]
fn rename_reparents_pending_text_and_keeps_references_and_undo() {
    let (_dir, root, mut p, ch, a, b) = open_chapters();
    p.save_text(&a, Document::from_plain("最新"), vec![]);
    p.rename(&ch, "春/夏").unwrap();
    p.rename(&a, "朝").unwrap();
    assert_eq!(p.body_file(&a).read().unwrap().doc.plain_text(), "最新");
    flush(&p);
    assert!(!root.join("原稿/第一章").exists());
    assert_eq!(fs::read_to_string(root.join("原稿/春_夏/朝.txt")).unwrap(), "最新\n");
    assert_eq!(p.manual_collection_members("col-01"), [b.clone(), a.clone()]);
    assert_eq!(p.snapshots(&a).list().len(), 2);
    p.undo().unwrap().unwrap();
    p.undo().unwrap().unwrap();
    flush(&p);
    assert_eq!(fs::read_to_string(root.join("原稿/第一章/始まり.txt")).unwrap(), "最新\n");
    assert_eq!(p.item(&a).unwrap().card_boards[ch.as_str()].links[0].to, b);
}

#[test]
fn a_background_reader_follows_the_item_even_when_the_old_path_is_reused() {
    let (_dir, root, mut p, ch, a, _) = open_chapters();
    let before = p.body_file(&a);
    let original = p.text_path(&a);
    let expected = before.read().unwrap().doc;
    p.rename(&ch, "October").unwrap();
    flush(&p);
    assert_eq!(before.read().unwrap().doc, expected);
    put(original, "different document");
    p.save_text(&a, Document::from_plain("new text"), vec![]);
    p.rename(&a, "Dawn").unwrap();
    assert_eq!(before.read().unwrap().doc.plain_text(), "new text");
    flush(&p);
    let next = root.join("資料/Transferred.txt");
    fs::rename(p.text_path(&a), &next).unwrap();
    let all = Batch { paths: Default::default(), everything: true };
    p.apply_scan(p.scanner().scan(&all));
    assert_eq!(before.read().unwrap().doc.plain_text(), "new text");
    fs::remove_file(next).unwrap();
    assert!(before.read().is_err(), "a lost manuscript is not a blank page");
}

#[test]
fn taking_an_outside_index_cannot_discard_a_split_and_its_snapshot() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Project::create(tmp.path(), "Split", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
    let mut p = Project::open(&root, false, Lang::En).unwrap();
    let a = p.create_item(ItemKind::Text, "A", Place::LastIn(p.manifest.manuscript.clone())).unwrap();
    let current = Document::from_plain("head\ntail");
    p.save_text(&a, current.clone(), vec![]);
    flush(&p);
    let index = root.join(MANIFEST);
    let theirs = format!("{}\n# Outside edit\n", fs::read_to_string(&index).unwrap());
    fs::write(&index, &theirs).unwrap();
    let b = p.split(&a, &current, Default::default(), crate::doc::Pos::new(1, 0), "B").unwrap().subject.unwrap();
    let _ = p.queue().flush(Duration::from_secs(2));
    assert_eq!(p.queue().conflicts(), [index.clone()]);
    p.save_text(&a, Document::from_plain("changed head"), vec![]);
    p.queue().use_theirs(&index);
    assert_eq!(p.queue().conflicts(), [index.clone()]);
    assert_eq!(fs::read_to_string(&index).unwrap(), theirs);
    assert_eq!(fs::read_to_string(p.text_path(&a)).unwrap(), "head\ntail\n");
    p.queue().keep_mine(&index);
    flush(&p);
    drop(p);
    let p = Project::open(&root, false, Lang::En).unwrap();
    assert_eq!(p.body_file(&a).read().unwrap().doc.plain_text(), "changed head");
    assert_eq!(p.body_file(&b).read().unwrap().doc.plain_text(), "tail");
    let snaps = p.snapshots(&a);
    assert_eq!(snaps.read(&snaps.list()[0].id).unwrap(), current);
}

#[test]
fn directory_text_and_duplicate_names_are_lossless() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Project::create(tmp.path(), "作品", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
    let mut p = Project::open(&root, false, Lang::Ja).unwrap();
    let ms = p.manifest.manuscript.clone();
    let a = p.create_item(ItemKind::Text, "Title", Place::LastIn(ms.clone())).unwrap();
    p.save_text(&a, Document::from_plain("本文"), vec![]);
    let b = p.create_item(ItemKind::Text, "title", Place::LastIn(ms.clone())).unwrap();
    flush(&p);
    assert_eq!(p.text_path(&b), root.join("原稿/title (2).txt"));
    p.rename(&b, "title (2)").unwrap();
    flush(&p);
    assert_eq!(p.text_path(&b), root.join("原稿/title (2).txt"));
    let child = p.create_item(ItemKind::Text, "本文", Place::LastIn(a.clone())).unwrap();
    flush(&p);
    assert_eq!(p.text_path(&a), root.join("原稿/Title/本文.txt"));
    assert_eq!(p.text_path(&child), root.join("原稿/Title/本文 (2).txt"));
    assert_eq!(fs::read_to_string(p.text_path(&a)).unwrap(), "本文\n");
    p.move_items(&[child], Place::LastIn(ms)).unwrap();
    flush(&p);
    assert_eq!(p.text_path(&a), root.join("原稿/Title.txt"));
    assert_eq!(fs::read_to_string(p.text_path(&a)).unwrap(), "本文\n");
    assert!(!root.join("原稿/Title").exists());
}

#[test]
fn external_files_are_discovered_live_and_across_reopens() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Project::create(tmp.path(), "書庫", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
    let mut p = Project::open(&root, false, Lang::En).unwrap();
    put(root.join("原稿/章/節.txt"), "hello");
    let batch = Batch { paths: [root.join("原稿/章")].into_iter().collect(), everything: false };
    assert!(p.apply_scan(p.scanner().scan(&batch)).tree);
    let ch = p.children(&p.manifest.manuscript)[0].clone();
    let a = p.children(&ch)[0].clone();
    p.save_plain(&a, TextKind::Notes, "kept");
    flush(&p);
    fs::rename(root.join("原稿/章"), root.join("原稿/新章")).unwrap();
    let batch = Batch { paths: Default::default(), everything: true };
    assert!(p.apply_scan(p.scanner().scan(&batch)).tree);
    assert_eq!(p.item(&ch).unwrap().title, "新章");
    assert_eq!(p.text_path(&a), root.join("原稿/新章/節.txt"));
    flush(&p);
    drop(p);
    fs::rename(root.join("原稿/新章/節.txt"), root.join("資料/Scene.txt")).unwrap();
    put(root.join("原稿/新章/別.txt"), "new");
    let p = Project::open(&root, false, Lang::En).unwrap();
    assert_eq!(p.item(&a).unwrap().title, "Scene");
    assert_eq!(p.item(&a).unwrap().parent, Some(p.manifest.research.clone()));
    assert_eq!(p.plain_file(&a, TextKind::Notes).read().unwrap(), "kept");
    assert_eq!(p.body_file(&a).read().unwrap().doc.plain_text(), "hello");
    assert_eq!(p.children(&ch).len(), 1);
    assert_eq!(p.item(&p.children(&ch)[0]).unwrap().title, "別");
}

fn rescan_all(p: &mut Project) -> Rescan {
    let all = Batch { paths: Default::default(), everything: true };
    p.apply_scan(p.scanner().scan(&all))
}

/// On Windows and a Mac the old name still finds the file.
#[test]
fn a_new_capital_from_another_program_keeps_the_notes() {
    let temp = tempfile::tempdir().unwrap();
    let root = Project::create(temp.path(), "Names", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
    let mut p = Project::open(&root, false, Lang::En).unwrap();
    let ms = p.manifest.manuscript.clone();
    let folder = p.create_item(ItemKind::Folder, "part", Place::LastIn(ms.clone())).unwrap();
    let a = p.create_item(ItemKind::Text, "scene", Place::LastIn(folder.clone())).unwrap();
    p.save_plain(&a, TextKind::Notes, "kept");
    flush(&p);
    drop(p);

    let mut p = Project::open(&root, false, Lang::En).unwrap();
    fs::rename(root.join("原稿/part/scene.txt"), root.join("原稿/part/Scene.txt")).unwrap();
    assert!(rescan_all(&mut p).tree);
    assert_eq!(p.children(&folder), std::slice::from_ref(&a));
    assert_eq!(p.item(&a).unwrap().title, "Scene");
    flush(&p);
    drop(p);

    fs::rename(root.join("原稿/part"), root.join("原稿/Part")).unwrap();
    let p = Project::open(&root, false, Lang::En).unwrap();
    assert_eq!(p.children(&ms), std::slice::from_ref(&folder));
    assert_eq!(p.item(&folder).unwrap().title, "Part");
    assert_eq!(p.children(&folder), std::slice::from_ref(&a));
    assert_eq!(p.plain_file(&a, TextKind::Notes).read().unwrap(), "kept");
}

#[test]
fn a_large_drop_on_disk_appends_in_filename_order_and_survives_reopening() {
    let (_dir, root, mut p, ch, a, b) = open_chapters();
    let names: Vec<_> = (1..=400).map(|i| format!("{i:03}")).collect();
    for name in &names {
        put(p.item_path(&ch).join(format!("{name}.txt")), "text");
    }
    assert!(rescan_all(&mut p).tree);
    flush(&p);
    let check = |p: &Project| {
        let kids = p.children(&ch);
        assert_eq!(&kids[..2], &[a.clone(), b.clone()]);
        assert!(kids[2..].iter().map(|id| &p.items[id].title).eq(&names));
    };
    check(&p);
    drop(p);
    check(&Project::open(&root, false, Lang::Ja).unwrap());
}

#[test]
fn an_external_picture_rename_sets_the_extension_for_later_tree_edits() {
    let (_dir, root, mut p, ..) = open_chapters();
    put(root.join("資料/photo.jpeg"), b"original");
    rescan_all(&mut p);
    flush(&p);
    let picture = p.item_for_path(&root.join("資料/photo.jpeg")).unwrap();
    fs::rename(root.join("資料/photo.jpeg"), root.join("資料/photo.jpg")).unwrap();
    rescan_all(&mut p);
    p.rename(&picture, "map").unwrap();
    flush(&p);
    assert_eq!(fs::read(root.join("資料/map.jpg")).unwrap(), b"original");
    p.undo().unwrap().unwrap();
    flush(&p);
    assert_eq!(p.item_path(&picture), root.join("資料/photo.jpg"));
}

#[test]
fn references_moved_into_the_manuscript_remain_readable_until_and_after_repair() {
    let (_dir, root, mut p, ..) = open_chapters();
    let names = ["写真.png", "地図.pdf"];
    for file in names {
        put(root.join("資料/取材").join(file), file);
    }
    rescan_all(&mut p);
    flush(&p);
    let ids = names.map(|file| p.item_for_path(&root.join("資料/取材").join(file)).unwrap());
    fs::rename(root.join("資料/取材"), root.join("原稿/取材")).unwrap();
    put(root.join("原稿/取材/unknown.png"), b"not part of the book");
    rescan_all(&mut p);
    flush(&p);
    let check = |p: &Project| {
        for (id, file) in ids.iter().zip(names) {
            assert_eq!(fs::read_to_string(p.item_path(id)).unwrap(), file);
            assert_eq!(p.root_of(id).as_ref(), Some(&p.manifest.research));
        }
        assert!(p.item_for_path(&root.join("原稿/取材/unknown.png")).is_none());
    };
    check(&p);
    assert!(p.has_unsaved_repairs());
    drop(p);
    let mut p = Project::open(&root, false, Lang::Ja).unwrap();
    check(&p);
    assert!(p.save_repairs() > 0);
    flush(&p);
    check(&p);
    drop(p);
    let p = Project::open(&root, false, Lang::Ja).unwrap();
    assert!(p.repairs().is_empty());
    check(&p);
}

#[test]
fn saving_a_missing_item_repeatedly_keeps_its_record_stable() {
    let (_dir, root, mut p, _, a, b) = open_chapters();
    fs::remove_file(p.item_path(&a)).unwrap();
    rescan_all(&mut p);
    flush(&p);
    let record = || {
        let index = fs::read_to_string(root.join(MANIFEST)).unwrap();
        assert!(index.contains("missing = true"));
        index.rsplit_once("[[items]]").unwrap().0.chars().rev().take_while(|c| *c == '\n').count()
    };
    let initial = record();
    drop(p);
    for title in ["one", "two", "three"] {
        let mut p = Project::open(&root, false, Lang::Ja).unwrap();
        p.rename(&b, title).unwrap();
        flush(&p);
        assert_eq!(record(), initial);
    }
}

#[test]
fn a_missing_file_can_return_after_a_scan_or_reopen_with_a_new_file_number() {
    for reopen in [false, true] {
        let (_dir, root, mut p, ch, a, b) = open_chapters();
        let path = p.text_path(&a);
        let elsewhere = root.join("outside.txt");
        fs::rename(&path, &elsewhere).unwrap();
        let scan = rescan_all(&mut p);
        assert_eq!(scan.removed, [a.clone()]);
        assert!(scan.texts.iter().all(|r| r.id != a));
        flush(&p);
        if reopen {
            drop(p);
            p = Project::open(&root, false, Lang::Ja).unwrap();
        }
        assert!(p.item(&a).is_none());
        assert!(fs::read_to_string(root.join(MANIFEST)).unwrap().contains("missing = true"));
        fs::copy(&elsewhere, &path).unwrap();
        assert!(rescan_all(&mut p).tree);
        flush(&p);
        assert_eq!(p.children(&ch), [a.clone(), b.clone()]);
        assert_eq!(p.manual_collection_members("col-01"), [b.clone(), a.clone()]);
        assert_eq!(p.item(&a).unwrap().label.as_deref(), Some("lbl-01"));
        assert_eq!(p.plain_file(&a, TextKind::Notes).read().unwrap(), "朝のメモ");
        assert_eq!(p.snapshots(&a).list().len(), 2);
        assert!(!fs::read_to_string(root.join(MANIFEST)).unwrap().contains("missing = true"));
        drop(p);
        let p = Project::open(&root, false, Lang::Ja).unwrap();
        assert_eq!(p.children(&ch), [a.clone(), b.clone()]);
        assert_eq!(p.item(&a).unwrap().card_boards[ch.as_str()].links[0].to, b);
        assert_eq!(fs::read_to_string(p.text_path(&a)).unwrap(), "｜朝《あさ》\r\n");
        assert_eq!(p.snapshots(&a).list()[0].title, "later");
    }
}

#[test]
fn a_directory_restored_after_a_sync_gap_reclaims_its_items() {
    let (_dir, root, mut p, ch, a, b) = open_chapters();
    fs::rename(p.item_path(&ch), root.join("temporary")).unwrap();
    rescan_all(&mut p);
    flush(&p);
    drop(p);
    fs::rename(root.join("temporary"), root.join("原稿/Returned")).unwrap();
    let p = Project::open(&root, false, Lang::Ja).unwrap();
    assert_eq!(p.item(&ch).unwrap().title, "Returned");
    assert_eq!(p.children(&ch), [a.clone(), b]);
    assert_eq!(p.snapshots(&a).list().len(), 2);
}

#[test]
fn a_missing_document_reserves_its_name_and_follows_its_chapter() {
    let (_dir, root, mut p, ch, a, _) = open_chapters();
    let outside = root.join("elsewhere.txt");
    fs::rename(p.text_path(&a), &outside).unwrap();
    rescan_all(&mut p);
    flush(&p);
    let new = p.create_item(ItemKind::Text, "始まり", Place::LastIn(ch.clone())).unwrap();
    assert_eq!(p.text_path(&new), root.join("原稿/第一章/始まり (3).txt"));
    p.rename(&ch, "Second").unwrap();
    flush(&p);
    fs::rename(p.item_path(&ch), root.join("原稿/Third")).unwrap();
    assert!(rescan_all(&mut p).tree);
    flush(&p);
    drop(p);
    fs::copy(outside, root.join("原稿/Third/始まり.txt")).unwrap();
    let p = Project::open(&root, false, Lang::Ja).unwrap();
    assert_eq!(p.text_path(&a), root.join("原稿/Third/始まり.txt"));
    assert_eq!(p.plain_file(&a, TextKind::Notes).read().unwrap(), "朝のメモ");
    assert_eq!(p.snapshots(&a).list().len(), 2);
    assert_eq!(p.body_file(&new).read().unwrap().doc.plain_text(), "");
}

#[test]
fn purging_a_folder_does_not_resurrect_it_or_destroy_unmanaged_files() {
    let (_dir, root, mut p, ch, _, _) = open_chapters();
    put(p.item_path(&ch).join(".keep"), "private");
    put(p.item_path(&ch).join("references.md"), "external");
    p.move_to_trash(&[ch.clone()]).unwrap();
    flush(&p);
    let trash_dir = p.item_path(&ch);
    assert_eq!(p.empty_trash(), 3);
    flush(&p);
    assert!(!rescan_all(&mut p).tree);
    assert_eq!(p.empty_trash(), 0);
    drop(p);
    let mut p = Project::open(&root, false, Lang::Ja).unwrap();
    assert!(p.children(&p.manifest.trash).is_empty());
    assert_eq!(fs::read(trash_dir.join(".keep")).unwrap(), b"private");
    assert_eq!(fs::read(trash_dir.join("references.md")).unwrap(), b"external");
    put(trash_dir.join("New.txt"), "visible");
    fs::create_dir(root.join("原稿/New chapter")).unwrap();
    rescan_all(&mut p);
    assert_eq!(p.children(&p.manifest.trash).len(), 1);
    assert_eq!(p.children(&p.manifest.manuscript).len(), 1);
}

#[test]
fn opening_cleans_only_ruqoku_temps_and_does_not_follow_links() {
    let (_dir, root, p, ch, a, _) = open_chapters();
    let folder = p.item_path(&ch);
    let paths = [root.to_path_buf(), folder.clone(), p.item_dir(&a)];
    drop(p);
    for dir in &paths {
        put(dir.join(".Story.txt.184.012345ab.tmp"), "stale");
        put(dir.join(".user.tmp"), "private");
    }
    #[cfg(unix)]
    let outside = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    {
        put(outside.path().join(".notes.txt.14.11111111.tmp"), "outside");
        std::os::unix::fs::symlink(outside.path(), folder.join("outside")).unwrap();
    }
    let _p = Project::open(&root, false, Lang::Ja).unwrap();
    for dir in paths {
        assert!(!dir.join(".Story.txt.184.012345ab.tmp").exists());
        assert_eq!(fs::read(dir.join(".user.tmp")).unwrap(), b"private");
    }
    #[cfg(unix)]
    assert_eq!(fs::read(outside.path().join(".notes.txt.14.11111111.tmp")).unwrap(), b"outside");
}

#[cfg(unix)]
#[test]
fn an_unreadable_subtree_does_not_block_opening_or_hide_its_siblings() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, root, p, ch, a, b) = open_chapters();
    let folder = p.item_path(&ch);
    drop(p);
    let before = fs::metadata(&folder).unwrap().permissions();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0)).unwrap();
    put(root.join("原稿/Sibling.txt"), "hello");
    let inaccessible = fs::read_dir(&folder).is_err();
    let opened = Project::open(&root, false, Lang::Ja);
    fs::set_permissions(&folder, before).unwrap();
    let p = opened.unwrap();
    assert_eq!(p.children(&ch), [a, b]);
    assert_eq!(p.children(&p.manifest.manuscript).len(), 2);
    if inaccessible {
        assert!(p.repairs().iter().any(|r| r.kind == RepairKind::UnreadableEntry));
    }
}

#[test]
fn a_scan_overtaken_by_an_index_save_requests_a_retry() {
    let (_dir, root, mut p, _, _, _) = open_chapters();
    put(root.join("原稿/Extra.txt"), "external");
    let all = Batch { paths: Default::default(), everything: true };
    let scan = p.scanner().scan(&all);
    p.update_manifest(|m| m.author = "me".into());
    flush(&p);
    assert!(p.apply_scan(scan).retry);
    assert!(rescan_all(&mut p).tree);
    assert_eq!(p.children(&p.manifest.manuscript).len(), 2);
    assert_eq!(p.manifest.author, "me");
}

#[test]
fn a_move_and_an_edit_in_one_watcher_batch_reload_the_existing_document() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Project::create(tmp.path(), "Live", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
    put(root.join("原稿/Opening.txt"), "before\n");
    let mut p = Project::open(&root, false, Lang::En).unwrap();
    flush(&p);
    let id = p.children(&p.manifest.manuscript)[0].clone();
    let old = p.text_path(&id);
    assert_eq!(p.body_file(&id).read().unwrap().doc.plain_text(), "before");
    let new = root.join("資料/Notes.txt");
    fs::rename(&old, &new).unwrap();
    fs::write(&new, "changed outside\n").unwrap();
    let batch = Batch { paths: [old.clone(), new.clone()].into_iter().collect(), everything: false };
    let found = p.apply_scan(p.scanner().scan(&batch));
    assert!(found.tree && found.removed.is_empty());
    assert_eq!(found.texts.len(), 1);
    let r = &found.texts[0];
    assert_eq!(r.id, id);
    let Text::Body(doc) = &r.text else { panic!("expected a body") };
    assert_eq!(doc.plain_text(), "changed outside");
    p.take_reload(r);
    p.save_text(&id, Document::from_plain("after"), vec![]);
    flush(&p);
    assert_eq!(fs::read_to_string(new).unwrap(), "after\n");
    assert!(!old.exists());
}

#[test]
fn a_checkout_without_empty_directories_or_local_cache_restores_the_tree() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Project::create(tmp.path(), "Original", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
    let mut p = Project::open(&root, false, Lang::Ja).unwrap();
    let ms = p.manifest.manuscript.clone();
    let a = p.create_item(ItemKind::Folder, "上", Place::LastIn(ms.clone())).unwrap();
    let b = p.create_item(ItemKind::Folder, "下", Place::LastIn(a.clone())).unwrap();
    flush(&p);
    let copy = tmp.path().join("Checkout");
    put(copy.join(MANIFEST), fs::read(root.join(MANIFEST)).unwrap());
    for _ in 0..2 {
        let p = Project::open(&copy, false, Lang::Ja).unwrap();
        assert!(p.repairs().is_empty());
        assert!(copy.join("原稿/上/下").is_dir());
        assert_eq!(p.children(&ms), std::slice::from_ref(&a));
        assert_eq!(p.children(&a), std::slice::from_ref(&b));
    }
}

/// Copies a project as a Mac archive or network drive does: `が` in a file name
/// becomes `か` and a combining mark, which is another name to Linux.
fn copy_decomposed(from: &Path, to: &Path) {
    let nfd = icu_normalizer::DecomposingNormalizer::new_nfd();
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let to = to.join(&*nfd.normalize(e.file_name().to_str().unwrap()));
        if e.path().is_dir() {
            copy_decomposed(&e.path(), &to);
        } else {
            fs::write(to, fs::read(e.path()).unwrap()).unwrap();
        }
    }
}

#[test]
fn a_copy_with_decomposed_names_keeps_its_order_notes_and_titles() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Project::create(tmp.path(), "夜", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
    let mut p = Project::open(&root, false, Lang::Ja).unwrap();
    let ms = p.manifest.manuscript.clone();
    let bin = p.manifest.trash.clone();
    let chapter = p.create_item(ItemKind::Folder, "がくや", Place::LastIn(ms.clone())).unwrap();
    let mut kids = Vec::new();
    for title in ["ざしき", "はな", "ぎんが"] {
        let id = p.create_item(ItemKind::Text, title, Place::LastIn(chapter.clone())).unwrap();
        p.save_text(&id, Document::from_plain(title), vec![]);
        p.save_plain(&id, TextKind::Notes, &format!("{title}のメモ"));
        kids.push(id);
    }
    let gone = p.create_item(ItemKind::Text, "ごみ", Place::LastIn(ms.clone())).unwrap();
    p.move_to_trash(std::slice::from_ref(&gone)).unwrap();
    flush(&p);
    drop(p);

    let copy = tmp.path().join("Copy");
    copy_decomposed(&root, &copy);
    // The first open takes the names as they are on disk; the second finds
    // them in the index.
    for _ in 0..2 {
        let p = Project::open(&copy, false, Lang::Ja).unwrap();
        assert!(p.repairs().is_empty(), "{:?}", p.repairs());
        assert_eq!(p.children(&ms), std::slice::from_ref(&chapter));
        assert_eq!(p.children(&chapter), kids);
        assert_eq!(p.children(&bin), std::slice::from_ref(&gone));
        for (id, title) in kids.iter().zip(["ざしき", "はな", "ぎんが"]) {
            assert_eq!(p.item(id).unwrap().title, title);
            assert_eq!(p.body_file(id).read().unwrap().doc.plain_text(), title);
            assert_eq!(p.plain_file(id, TextKind::Notes).read().unwrap(), format!("{title}のメモ"));
        }
        assert_eq!(p.item(&chapter).unwrap().title, "がくや");
        assert_eq!(fs::read_dir(&copy).unwrap().filter(|e| e.as_ref().unwrap().path().is_dir()).count(), 4);
        p.save_text(&kids[0], Document::from_plain("ざしき"), vec![]);
        flush(&p);
        assert_eq!(fs::read_dir(p.item_path(&chapter)).unwrap().count(), 3, "written where it was");
    }

    // A new file comes in under the name the rest of Ruqoku writes.
    let mut p = Project::open(&copy, false, Lang::Ja).unwrap();
    put(p.item_path(&chapter).join("か\u{3099}いろ.txt"), "灯");
    let batch = Batch { paths: Default::default(), everything: true };
    let scan = p.apply_scan(p.scanner().scan(&batch));
    assert!(scan.tree && p.repairs().is_empty());
    let new = p.children(&chapter).last().unwrap().clone();
    assert_eq!(p.item(&new).unwrap().title, "がいろ");
}

/// Two spellings of one name can be two files on Linux. The indexed one keeps
/// its place and its notes.
#[cfg(target_os = "linux")]
#[test]
fn a_decomposed_twin_does_not_displace_the_indexed_file() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Project::create(tmp.path(), "Novel", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
    put(root.join("原稿/がくや.txt"), "mine");
    let mut p = Project::open(&root, false, Lang::Ja).unwrap();
    flush(&p);
    let id = p.children(&p.manifest.manuscript)[0].clone();
    put(root.join("原稿/か\u{3099}くや.txt"), "another");
    let batch = Batch { paths: Default::default(), everything: true };
    let scan = p.apply_scan(p.scanner().scan(&batch));
    assert!(!scan.tree && scan.removed.is_empty());
    assert_eq!(p.children(&p.manifest.manuscript), std::slice::from_ref(&id));
    assert_eq!(p.body_file(&id).read().unwrap().doc.plain_text(), "mine");
    // Renamed there instead of copied, it is the same document still.
    fs::remove_file(root.join("原稿/がくや.txt")).unwrap();
    let scan = p.apply_scan(p.scanner().scan(&batch));
    assert!(scan.removed.is_empty());
    assert_eq!(p.children(&p.manifest.manuscript), std::slice::from_ref(&id));
    assert_eq!(p.item(&id).unwrap().title, "がくや");
    assert_eq!(p.body_file(&id).read().unwrap().doc.plain_text(), "another");
}

#[cfg(target_os = "linux")]
#[test]
fn an_outside_case_collision_does_not_displace_the_indexed_file() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Project::create(tmp.path(), "Novel", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
    put(root.join("原稿/scene.txt"), "mine");
    let mut p = Project::open(&root, false, Lang::En).unwrap();
    flush(&p);
    let id = p.children(&p.manifest.manuscript)[0].clone();
    put(root.join("原稿/Scene.txt"), "another");
    let batch = Batch { paths: Default::default(), everything: true };
    let scan = p.apply_scan(p.scanner().scan(&batch));
    assert!(!scan.tree && scan.removed.is_empty());
    assert!(p.repairs().iter().any(|r| r.kind == RepairKind::InvalidName));
    assert_eq!(p.children(&p.manifest.manuscript), std::slice::from_ref(&id));
    assert_eq!(p.body_file(&id).read().unwrap().doc.plain_text(), "mine");
    p.rename(&id, "New title").unwrap();
    flush(&p);
    assert_eq!(fs::read_to_string(root.join("原稿/Scene.txt")).unwrap(), "another");
    assert_eq!(fs::read_to_string(root.join("原稿/New title.txt")).unwrap(), "mine");
}

#[test]
fn an_immediate_undo_of_a_folder_rename_never_numbers_the_original_path() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Project::create(tmp.path(), "Fast", Template::WebNovel, WritingMode::Vertical, Lang::Ja).unwrap();
    let mut p = Project::open(&root, false, Lang::Ja).unwrap();
    let ch = p.children(&p.manifest.manuscript)[0].clone();
    let doc = p.children(&ch)[0].clone();
    let path = p.text_path(&doc);
    for i in 1..=5 {
        p.rename(&ch, &format!("変更 {i}")).unwrap();
        p.save_text(&doc, Document::from_plain(&format!("保存 {i}")), vec![]);
        p.undo().unwrap().unwrap();
        assert_eq!(p.text_path(&doc), path);
    }
    flush(&p);
    assert_eq!(fs::read_to_string(path).unwrap(), "保存 5\n");
    assert_eq!(fs::read_dir(root.join("原稿")).unwrap().count(), 1);
}

#[test]
fn discarding_a_conflicted_rename_does_not_move_the_text() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Project::create(tmp.path(), "Conflict", Template::WebNovel, WritingMode::Vertical, Lang::Ja).unwrap();
    let mut p = Project::open(&root, false, Lang::Ja).unwrap();
    let ch = p.children(&p.manifest.manuscript)[0].clone();
    let a = p.children(&ch)[0].clone();
    let original = p.text_path(&a);
    let index = root.join(MANIFEST);
    let theirs = fs::read_to_string(&index).unwrap().replace("author = \"\"", "author = \"Edited outside\"");
    fs::write(&index, &theirs).unwrap();
    p.rename(&ch, "Mine").unwrap();
    p.rename(&a, "New").unwrap();
    let _ = p.queue().flush(Duration::from_secs(2));
    assert_eq!(p.queue().conflicts(), [index.clone()]);
    p.save_text(&a, Document::from_plain("still typing"), vec![]);
    p.queue().use_theirs(&index);
    flush(&p);
    let batch = Batch { paths: [index.clone()].into_iter().collect(), everything: false };
    assert!(p.apply_scan(p.scanner().scan(&batch)).tree);
    assert_eq!(p.manifest().author, "Edited outside");
    assert_eq!(p.text_path(&a), original);
    assert_eq!(fs::read_to_string(original).unwrap(), "still typing\n");
    assert_eq!(fs::read_to_string(index).unwrap(), theirs);
    assert!(!root.join("原稿/Mine").exists());
}

#[test]
fn interrupted_chapter_rename_moves_all_descendants_or_none() {
    for n in 0..40 {
        let (_dir, root, p, ch, a, b) = open_chapters();
        put(p.item_path(&ch).join(".keep"), "private");
        put(p.item_path(&ch).join("references.md"), "handwritten");
        drop(p);
        let mut p = Project::open_unlocked(&root, Lang::Ja).unwrap();
        let mut changed = commands::Touched::default();
        let it = p.items.get_mut(&ch).unwrap();
        changed.items.push((ch.clone(), Some(it.clone())));
        it.title = "次の章".into();
        let mut op = Operation::journaled(&root, "rename");
        p.tree_steps(&mut op, &changed, &[]);
        op.write(root.join(MANIFEST), Folder::Existing, Content::Bytes(Arc::new(p.index_bytes())));
        let crash = journal::run(&mut op, &fsx::CrashAt::new(n), &Default::default()).is_err();
        drop(p);
        let p = Project::open(&root, false, Lang::Ja).unwrap();
        let title = &p.item(&ch).unwrap().title;
        assert!(title == "第一章" || title == "次の章");
        let dir = root.join("原稿").join(title);
        assert_eq!(p.item_path(&ch), dir);
        assert_eq!(fs::read_to_string(dir.join(".keep")).unwrap(), "private");
        assert_eq!(fs::read_to_string(dir.join("references.md")).unwrap(), "handwritten");
        assert_eq!(fs::read_dir(root.join("原稿")).unwrap().count(), 1);
        assert_eq!(p.children(&ch), [a.clone(), b.clone()]);
        assert_eq!(fs::read_to_string(p.text_path(&a)).unwrap(), "｜朝《あさ》\r\n");
        assert_eq!(fs::read_to_string(p.text_path(&b)).unwrap(), "続き\n");
        if !crash {
            assert_eq!(title, "次の章");
            return;
        }
    }
    panic!("rename never finished");
}
