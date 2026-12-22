use super::*;
use crate::recovery;
use crate::watch::Batch;
use std::time::Duration;

const MS: &str = "01MA9PC4VGBEBM6XW4FN2M7Z81";
const RS: &str = "01MA9PC4VGBEBM6XW4FN2M7Z82";
const BIN: &str = "01MA9PC4VGBEBM6XW4FN2M7Z83";
const CH: &str = "01MA9PC4VGBEBM6XW4FN2M7Z84";
const A: &str = "01MA9PC4VGBEBM6XW4FN2M7Z85";
const B: &str = "01MA9PC4VGBEBM6XW4FN2M7Z86";
const PROJECT: &str = "01MA9PC4VGBEBM6XW4FN2M7Z87";
const NOTE: &str = "01MA9PC4VGBEBM6XW4FN2M7Z88";
const FIELD: &str = "01ma9pc4vgbebm6xw4fn2m7z89";
const CHOICE: &str = "01ma9pc4vgbebm6xw4fn2m7z8a";
const LABEL: &str = "01ma9pc4vgbebm6xw4fn2m7z8b";

fn put(path: PathBuf, bytes: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn old_project(root: &Path) {
    put(
        root.join(LEGACY_MANIFEST),
        format!(
            r##"format = 1
id = "{PROJECT}"
title = "夜明け"
future = "preserve"
[roots]
manuscript = "{MS}"
research = "{RS}"
trash = "{BIN}"

[[labels]]
id = "{LABEL}"
name = "昼"
color = "#123456"

[[custom_fields]]
id = "{FIELD}"
name = "場所"
type = "choice"
options = [{{ id = "{CHOICE}", name = "京都" }}]
"##
        ),
    );
    put(
        root.join(COLLECTIONS),
        format!(
            r#"extension = "preserve"
[[collection]]
id = "col-01"
name = "Favorites"
type = "manual"
items = ["{B}", "{A}"]

[[collection]]
id = "col-02"
name = "Near"
type = "rules"
rules = [{{ field = "location", op = "inside", value = "{CH}" }}, {{ field = "custom:{FIELD}", op = "is", value = "{CHOICE}" }}]
"#
        ),
    );
    for (id, title, kind, parent, order) in [
        (MS, "原稿", "root", "", "A"),
        (RS, "資料", "root", "", "B"),
        (BIN, "ごみ箱", "root", "", "C"),
        (CH, "第一章", "folder", MS, "A"),
        (A, "始まり", "text", CH, "A"),
        (B, "始まり", "text", CH, "B"),
    ] {
        let mut meta = format!("id = \"{id}\"\ntitle = \"{title}\"\nkind = \"{kind}\"\norder = \"{order}\"\n");
        if !parent.is_empty() {
            meta.push_str(&format!("parent = \"{parent}\"\n"));
        }
        if id == A {
            meta.push_str(&format!(
                r#"label = "{LABEL}"
[custom]
"{FIELD}" = "{CHOICE}"
[card."{CH}"]
x = 12
y = 4
links = [{{ to = "{B}", label = "next" }}]
"#
            ));
        }
        put(root.join("items").join(id).join("item.toml"), meta);
    }
    let dir = root.join("items").join(A);
    put(dir.join("text.txt"), "｜朝《あさ》\r\n");
    put(dir.join("notes.txt"), format!("literal key {A}"));
    put(dir.join("snapshots").join(format!("{A}.txt")), "earlier\n");
    put(dir.join("snapshots").join(format!("{B}.txt")), "later\n");
    put(
        dir.join(COMMENTS_FILE),
        format!(
            r#"[[comments]]
id = "{NOTE}"
kind = "link"
target = "{B}"
body = "see also"
"#
        ),
    );
    put(root.join("items").join(B).join("text.txt"), "続き\n");
    put(root.join(".gitignore"), "private/\n.ruqoku/\n");
    put(root.join("memo-images/picture.png"), [7, 4, 2]);
    put(root.join("history/2026-01.jsonl"), format!("{{\"session\":\"{A}\"}}\n"));
    put(root.join(".ruqoku/workspace.json"), format!(r#"{{"expanded":["{CH}"],"carets":{{"{A}":{{"off":2}}}}}}"#));
    put(root.join(".ruqoku/recovery").join(format!("{A}.text.txt")), "unwritten");
    put(root.join(".ruqoku/cache/thumbnails").join(format!("{A}-0123456789abcdef-32.png")), "thumbnail");
    put(root.join("personal.txt"), "unrelated");
}

fn flush(p: &Project) {
    p.queue().flush(Duration::from_secs(5)).unwrap();
    assert_eq!(p.queue().conflicts(), Vec::<PathBuf>::new());
}

fn chapter(p: &Project) -> (ItemId, ItemId, ItemId) {
    let ch = p.children(&p.manifest.manuscript)[0].clone();
    let ids = p.children(&ch);
    (ch, ids[0].clone(), ids[1].clone())
}

fn verify_conversion(p: &Project) {
    let root = p.root();
    let (ch, a, b) = chapter(p);
    assert_eq!(p.item_path(&ch), root.join("原稿/第一章"));
    assert_eq!(p.item_path(&a), root.join("原稿/第一章/始まり.txt"));
    assert_eq!(p.item_path(&b), root.join("原稿/第一章/始まり (2).txt"));
    assert_eq!(fs::read_to_string(p.text_path(&a)).unwrap(), "｜朝《あさ》\r\n");
    assert_eq!(fs::read_to_string(p.text_path(&b)).unwrap(), "続き\n");
    assert_eq!(p.plain_file(&a, TextKind::Notes).read().unwrap(), format!("literal key {A}"));
    let snapshots = p.snapshots(&a);
    let list = snapshots.list();
    assert_eq!(list.len(), 2);
    assert_eq!(snapshots.read(&list[0].id).unwrap().plain_text(), "later");
    assert!(list.iter().all(|s| crate::timestamp::stamp_micros(s.id.as_str()).is_some()));
    assert_eq!(p.manual_collection_members("col-01"), [b.clone(), a.clone()]);
    let it = p.item(&a).unwrap();
    assert_eq!(it.label.as_deref(), Some("label-昼"));
    assert_eq!(it.card_boards[ch.as_str()].links[0].to, b);
    assert_eq!(p.manifest.custom_fields[0].id, "field-場所");
    assert!(it.custom.contains_key("field-場所"));
    assert!(fs::read_to_string(p.item_dir(&a).join(COMMENTS_FILE)).unwrap().contains(&format!("target = \"{b}\"")));
    let raw = fs::read_to_string(root.join(MANIFEST)).unwrap();
    assert!(raw.starts_with("# Ruqoku project\n"));
    assert_eq!(raw.matches("# Ruqoku project\n").count(), 1);
    assert!(raw.contains("future = \"preserve\""));
    assert!(raw.contains("extension = \"preserve\""));
    assert!(raw.contains("option-京都") && raw.contains("custom:field-場所"), "{raw}");
    for old in [MS, RS, BIN, A, B, CH, PROJECT, FIELD, LABEL, CHOICE] {
        assert!(!raw.contains(old), "{old} remains\n{raw}");
    }
    let local = fs::read_to_string(p.workspace_path()).unwrap();
    assert!(local.contains(ch.as_str()) && local.contains(a.as_str()));
    assert!(recovery::recovery_dir(root).join(format!("{a}.text.txt")).exists());
    assert!(root.join(".ruqoku/cache/thumbnails").join(format!("{a}-0123456789abcdef-32.png")).is_file());
    assert_eq!(fs::read(root.join(DATA).join("memo-images/picture.png")).unwrap(), [7, 4, 2]);
    assert!(!fs::read_to_string(root.join(DATA).join("history/2026-01.jsonl")).unwrap().contains(A));
    assert!(fs::read_to_string(root.join(".gitignore")).unwrap().starts_with("private/\n"));
    for old in [LEGACY_MANIFEST, COLLECTIONS, "items", "memo-images", "history"] {
        assert!(!root.join(old).exists(), "{old}");
    }
}

#[test]
fn inspect_without_converting_then_convert_on_normal_open() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    old_project(root);
    let legacy = Project::open_unlocked(root, Lang::Ja).unwrap();
    let source = backup::Source::new(&legacy);
    let original = root.join(".ruqoku/before-conversion.zip");
    assert!(!original.exists());
    assert!(root.join(LEGACY_MANIFEST).is_file() && !root.join(MANIFEST).exists());
    drop(legacy);
    let p = Project::open(&root.join(LEGACY_MANIFEST), false, Lang::Ja).unwrap();
    verify_conversion(&p);
    assert_eq!(fs::read_to_string(root.join("personal.txt")).unwrap(), "unrelated");
    let restored = tempfile::tempdir().unwrap();
    let mut zip = zip::ZipArchive::new(fs::File::open(&original).unwrap()).unwrap();
    zip.extract(restored.path()).unwrap();
    assert!(!restored.path().join("personal.txt").exists());
    assert!(!restored.path().join(".ruqoku/lock").exists());
    assert_eq!(
        fs::read(restored.path().join("items").join(A).join("text.txt")).unwrap(),
        "｜朝《あさ》\r\n".as_bytes()
    );
    assert!(Project::open_unlocked(restored.path(), Lang::Ja).unwrap().legacy);
    verify_conversion(&Project::open(restored.path(), false, Lang::Ja).unwrap());
    assert_eq!(source.key(), backup::Source::new(&p).key());
    let index = fs::read(root.join(MANIFEST)).unwrap();
    drop(p);
    let p = Project::open(root, false, Lang::En).unwrap();
    verify_conversion(&p);
    assert_eq!(fs::read(root.join(MANIFEST)).unwrap(), index);
}

#[test]
fn conversion_preserves_templates_filters_trash_locations_and_cover() {
    use crate::collections::{CollectionKind, KeywordsRuleOp, RefRuleOp, Rule};
    const STATUS: &str = "01MA9PC4VGBEBM6XW4FN2M7Z8C";
    const KEYWORD: &str = "01MA9PC4VGBEBM6XW4FN2M7Z8D";
    const TEMPLATE: &str = "01MA9PC4VGBEBM6XW4FN2M7Z8E";
    const DELETED: &str = "01MA9PC4VGBEBM6XW4FN2M7Z8F";
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    old_project(root);
    let manifest = root.join(LEGACY_MANIFEST);
    let old = fs::read_to_string(&manifest).unwrap();
    put(
        manifest,
        format!(
            r##"cover = "picture.png"
{old}
[[statuses]]
id = "{STATUS}"
name = "Draft"
[[keywords]]
id = "{KEYWORD}"
name = "Dawn"
color = "#123456"
[[document_templates]]
id = "{TEMPLATE}"
title = "Opening"
kind = "text"
body = "{STATUS}"
synopsis = ""
notes = ""
status = "{STATUS}"
keywords = ["{KEYWORD}"]
"##
        ),
    );
    let folder = root.join("items").join(CH).join("item.toml");
    let meta = fs::read_to_string(&folder).unwrap();
    put(folder, format!("document_template = \"{TEMPLATE}\"\n{meta}"));
    put(
        root.join("items").join(DELETED).join("item.toml"),
        format!(
            r#"id = "{DELETED}"
title = "Discard"
kind = "text"
parent = "{BIN}"
status = "{STATUS}"
keywords = ["{KEYWORD}"]
[trash]
from_parent = "{CH}"
"#
        ),
    );
    put(
        root.join(COLLECTIONS),
        format!(
            r#"[[collection]]
id = "filter"
name = "Filter"
type = "rules"
rules = [
    {{ field = "names", op = "includes", value = "{A}" }},
    {{ field = "status", op = "is", value = "{STATUS}" }},
    {{ field = "keywords", op = "includes", value = "{KEYWORD}" }},
]
"#
        ),
    );
    let p = Project::open(root, false, Lang::En).unwrap();
    let (ch, a, _) = chapter(&p);
    let template = p.document_defaults(&ch).template;
    assert_eq!(template.key(), Some("template-Opening"));
    assert_eq!(p.document_template(template.key().unwrap()).unwrap().body, STATUS, "prose is not an ID");
    let deleted = p.item(&p.children(&p.manifest.trash)[0]).unwrap();
    assert_eq!(deleted.trash.as_ref().unwrap().from_parent, ch);
    assert_eq!(deleted.status.as_deref(), Some("status-Draft"));
    assert_eq!(deleted.keywords, ["keyword-Dawn"]);
    let CollectionKind::Rules { rules, .. } = &p.collection("filter").unwrap().kind else { panic!() };
    assert_eq!(
        rules,
        &[
            Rule::Names { page: a },
            Rule::Status(RefRuleOp::Is("status-Draft".into())),
            Rule::Keywords(KeywordsRuleOp::Includes("keyword-Dawn".into())),
        ]
    );
    assert_eq!(p.memo_image(p.manifest.cover.as_ref().unwrap()).read().unwrap(), [7, 4, 2]);
    let raw = fs::read_to_string(root.join(MANIFEST)).unwrap();
    assert_eq!(raw.matches(STATUS).count(), 1);
    for key in [KEYWORD, TEMPLATE, DELETED, CH, A] {
        assert!(!raw.contains(key), "{key}");
    }
}

#[test]
fn a_backup_failure_leaves_the_legacy_project_untouched_and_retryable() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    old_project(root);
    let obstruction = root.join(".ruqoku/backup-key");
    fs::create_dir(&obstruction).unwrap();
    assert!(matches!(Project::open(root, false, Lang::En), Err(OpenError::ConversionBackup(_))));
    assert!(root.join(LEGACY_MANIFEST).exists());
    assert!(!root.join(MANIFEST).exists());
    assert!(!root.join("原稿").exists());
    assert_eq!(fs::read(root.join("items").join(A).join("text.txt")).unwrap(), "｜朝《あさ》\r\n".as_bytes());
    fs::remove_dir(obstruction).unwrap();
    verify_conversion(&Project::open(root, false, Lang::En).unwrap());
}

#[test]
fn a_conversion_retry_reuses_only_an_unchanged_backup() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    old_project(root);
    let backup = root.join(".ruqoku/before-conversion.zip");
    put(backup.clone(), b"not ours");
    let mut p = Project::open_unlocked(root, Lang::En).unwrap();
    for _ in 0..2 {
        assert!(p.convert_legacy(&fsx::CrashAt::new(0)).is_err());
        assert!(root.join(".ruqoku/before-conversion (2).zip").is_file());
        assert!(!root.join(".ruqoku/before-conversion (3).zip").exists());
        assert!(root.join(LEGACY_MANIFEST).is_file());
    }
    drop(p);
    put(root.join("items").join(A).join("text.txt"), "updated");
    let _p = Project::open(root, false, Lang::En).unwrap();
    assert_eq!(fs::read(backup).unwrap(), b"not ours");
    assert!(root.join(".ruqoku/before-conversion (3).zip").is_file());
}

#[test]
fn unreadable_legacy_metadata_is_recovered_with_the_original_in_the_backup() {
    for bad in [None, Some(&b"bad = ["[..]), Some(&[0xff][..])] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        old_project(root);
        let meta = root.join("items").join(A).join("item.toml");
        match bad {
            Some(bytes) => fs::write(&meta, bytes).unwrap(),
            None => fs::remove_file(&meta).unwrap(),
        }
        put(root.join(COLLECTIONS), "bad = [");
        put(root.join("items/aborted/.item.toml.123.12121212.tmp"), "unfinished");
        let p = Project::open(root, false, Lang::En).unwrap();
        assert!(p.repairs().iter().any(|r| r.kind == RepairKind::UnreadableMetadata));
        assert!(p.repairs().iter().any(|r| r.kind == RepairKind::CollectionsUnreadable));
        assert!(p.collections().is_empty());
        let recovered = &p.children(&p.manifest.research)[0];
        assert_eq!(p.children(recovered).len(), 1);
        let doc = &p.children(recovered)[0];
        assert_eq!(fs::read(p.text_path(doc)).unwrap(), "｜朝《あさ》\r\n".as_bytes());
        assert_eq!(p.snapshots(doc).list().len(), 2);
        assert!(!root.join("items").exists(), "an abandoned temporary item should not leave an empty v1 tree");
        assert!(!fs::read_to_string(root.join(MANIFEST)).unwrap().contains("folder-1 (2)"));
        let file = fs::File::open(root.join(".ruqoku/before-conversion.zip")).unwrap();
        let mut zip = zip::ZipArchive::new(file).unwrap();
        assert!(zip.by_name(COLLECTIONS).is_ok());
        assert_eq!(zip.by_name(&format!("items/{A}/item.toml")).is_ok(), bad.is_some());
    }
}

#[cfg(unix)]
#[test]
fn unrelated_invalid_and_linked_legacy_items_are_left_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    old_project(root);
    let outside = tempfile::tempdir().unwrap();
    put(outside.path().join("text.txt"), "private");
    let link = root.join("items/linked");
    std::os::unix::fs::symlink(outside.path(), &link).unwrap();
    let invalid = root.join("items/not:valid/text.txt");
    put(invalid.clone(), "untouched");
    let p = Project::open(root, false, Lang::En).unwrap();
    assert!(p.repairs().iter().any(|r| r.kind == RepairKind::Redirection));
    assert!(p.repairs().iter().any(|r| r.kind == RepairKind::InvalidName));
    assert!(link.is_symlink());
    assert_eq!(fs::read(invalid).unwrap(), b"untouched");
    assert_eq!(fs::read(outside.path().join("text.txt")).unwrap(), b"private");
    assert_eq!(p.children(&p.manifest.manuscript).len(), 1);
}

#[test]
fn interrupted_conversion_retries_or_finishes_at_every_step() {
    let mut outcomes = [false; 2];
    for n in 0..128 {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        old_project(root);
        let mut old = Project::open_unlocked(root, Lang::Ja).unwrap();
        let c = fsx::CrashAt::new(n);
        let crashed = old.convert_legacy(&c).is_err();
        drop(old);
        let p = Project::open(root, false, Lang::Ja).unwrap_or_else(|e| panic!("step {n}: {e}"));
        verify_conversion(&p);
        for r in p.repairs() {
            match r.kind {
                RepairKind::OperationRolledBack => outcomes[0] = true,
                RepairKind::OperationCompleted => outcomes[1] = true,
                _ => panic!("step {n}: {r:?}"),
            }
        }
        assert_eq!(fs::read_dir(journal::journal_dir(root)).unwrap().count(), 0);
        if !crashed {
            assert_eq!(outcomes, [true; 2]);
            return;
        }
    }
    panic!("conversion never completed");
}

#[cfg(unix)]
#[test]
fn a_filesystem_without_exclusive_renames_can_convert_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    old_project(dir.path());
    let mut old = Project::open_unlocked(dir.path(), Lang::Ja).unwrap();
    old.convert_legacy(&fsx::NoExclusiveRename).unwrap();
    drop(old);
    verify_conversion(&Project::open(dir.path(), false, Lang::Ja).unwrap());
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
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    old_project(root);
    let mut p = Project::open(root, false, Lang::Ja).unwrap();
    let (ch, a, b) = chapter(&p);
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
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    old_project(root);
    let mut p = Project::open(root, false, Lang::Ja).unwrap();
    let (ch, a, _) = chapter(&p);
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
    p.apply_scan(p.scanner().scan(&all), Lang::Ja);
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
    let b = p.split(&a, &current, crate::doc::Pos::new(1, 0), "B").unwrap().subject.unwrap();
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
    assert!(p.apply_scan(p.scanner().scan(&batch), Lang::En).tree);
    let ch = p.children(&p.manifest.manuscript)[0].clone();
    let a = p.children(&ch)[0].clone();
    p.save_plain(&a, TextKind::Notes, "kept");
    flush(&p);
    fs::rename(root.join("原稿/章"), root.join("原稿/新章")).unwrap();
    let batch = Batch { paths: Default::default(), everything: true };
    assert!(p.apply_scan(p.scanner().scan(&batch), Lang::En).tree);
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
    p.apply_scan(p.scanner().scan(&all), Lang::En)
}

#[test]
fn a_missing_file_can_return_after_a_scan_or_reopen_with_a_new_file_number() {
    for reopen in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        old_project(root);
        let mut p = Project::open(root, false, Lang::Ja).unwrap();
        let (ch, a, b) = chapter(&p);
        let path = p.text_path(&a);
        let elsewhere = root.join("outside.txt");
        fs::rename(&path, &elsewhere).unwrap();
        let scan = rescan_all(&mut p);
        assert_eq!(scan.removed, [a.clone()]);
        assert!(scan.texts.iter().all(|r| r.id != a));
        flush(&p);
        if reopen {
            drop(p);
            p = Project::open(root, false, Lang::Ja).unwrap();
        }
        assert!(p.item(&a).is_none());
        assert!(fs::read_to_string(root.join(MANIFEST)).unwrap().contains("missing = true"));
        fs::copy(&elsewhere, &path).unwrap();
        assert!(rescan_all(&mut p).tree);
        flush(&p);
        assert_eq!(p.children(&ch), [a.clone(), b.clone()]);
        assert_eq!(p.manual_collection_members("col-01"), [b, a.clone()]);
        assert_eq!(p.item(&a).unwrap().label.as_deref(), Some("label-昼"));
        assert_eq!(p.plain_file(&a, TextKind::Notes).read().unwrap(), format!("literal key {A}"));
        assert_eq!(p.snapshots(&a).list().len(), 2);
        assert!(!fs::read_to_string(root.join(MANIFEST)).unwrap().contains("missing = true"));
        drop(p);
        verify_conversion(&Project::open(root, false, Lang::Ja).unwrap());
    }
}

#[test]
fn a_directory_restored_after_a_sync_gap_reclaims_its_items() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    old_project(root);
    let mut p = Project::open(root, false, Lang::Ja).unwrap();
    let (ch, a, b) = chapter(&p);
    fs::rename(p.item_path(&ch), root.join("temporary")).unwrap();
    rescan_all(&mut p);
    flush(&p);
    drop(p);
    fs::rename(root.join("temporary"), root.join("原稿/Returned")).unwrap();
    let p = Project::open(root, false, Lang::Ja).unwrap();
    assert_eq!(p.item(&ch).unwrap().title, "Returned");
    assert_eq!(p.children(&ch), [a.clone(), b]);
    assert_eq!(p.snapshots(&a).list().len(), 2);
}

#[test]
fn a_missing_document_reserves_its_name_and_follows_its_chapter() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    old_project(root);
    let mut p = Project::open(root, false, Lang::Ja).unwrap();
    let (ch, a, _) = chapter(&p);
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
    let p = Project::open(root, false, Lang::Ja).unwrap();
    assert_eq!(p.text_path(&a), root.join("原稿/Third/始まり.txt"));
    assert_eq!(p.plain_file(&a, TextKind::Notes).read().unwrap(), format!("literal key {A}"));
    assert_eq!(p.snapshots(&a).list().len(), 2);
    assert_eq!(p.body_file(&new).read().unwrap().doc.plain_text(), "");
}

#[test]
fn purging_a_folder_does_not_resurrect_it_or_destroy_unmanaged_files() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    old_project(root);
    let mut p = Project::open(root, false, Lang::Ja).unwrap();
    let (ch, _, _) = chapter(&p);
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
    let mut p = Project::open(root, false, Lang::Ja).unwrap();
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
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    old_project(root);
    let p = Project::open(root, false, Lang::Ja).unwrap();
    let (ch, a, _) = chapter(&p);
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
    let _p = Project::open(root, false, Lang::Ja).unwrap();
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
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    old_project(root);
    let p = Project::open(root, false, Lang::Ja).unwrap();
    let (ch, a, b) = chapter(&p);
    let folder = p.item_path(&ch);
    drop(p);
    let before = fs::metadata(&folder).unwrap().permissions();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0)).unwrap();
    put(root.join("原稿/Sibling.txt"), "hello");
    let inaccessible = fs::read_dir(&folder).is_err();
    let opened = Project::open(root, false, Lang::Ja);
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
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    old_project(root);
    let mut p = Project::open(root, false, Lang::Ja).unwrap();
    put(root.join("原稿/Extra.txt"), "external");
    let all = Batch { paths: Default::default(), everything: true };
    let scan = p.scanner().scan(&all);
    p.update_manifest(|m| m.author = "me".into());
    flush(&p);
    assert!(p.apply_scan(scan, Lang::Ja).retry);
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
    let found = p.apply_scan(p.scanner().scan(&batch), Lang::En);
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
        assert!(p.queue().conflicts().is_empty());
        assert_eq!(fs::read_dir(p.item_path(&chapter)).unwrap().count(), 3, "written where it was");
    }

    // A new file comes in under the name the rest of Ruqoku writes.
    let mut p = Project::open(&copy, false, Lang::Ja).unwrap();
    put(p.item_path(&chapter).join("か\u{3099}いろ.txt"), "灯");
    let batch = Batch { paths: Default::default(), everything: true };
    let scan = p.apply_scan(p.scanner().scan(&batch), Lang::Ja);
    assert!(scan.tree && scan.repairs.is_empty());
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
    let scan = p.apply_scan(p.scanner().scan(&batch), Lang::Ja);
    assert!(!scan.tree && scan.removed.is_empty());
    assert_eq!(p.children(&p.manifest.manuscript), std::slice::from_ref(&id));
    assert_eq!(p.body_file(&id).read().unwrap().doc.plain_text(), "mine");
    // Renamed there instead of copied, it is the same document still.
    fs::remove_file(root.join("原稿/がくや.txt")).unwrap();
    let scan = p.apply_scan(p.scanner().scan(&batch), Lang::Ja);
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
    let scan = p.apply_scan(p.scanner().scan(&batch), Lang::En);
    assert!(!scan.tree && scan.removed.is_empty());
    assert!(scan.repairs.iter().any(|r| r.kind == RepairKind::InvalidName));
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
    assert!(p.apply_scan(p.scanner().scan(&batch), Lang::Ja).tree);
    assert_eq!(p.manifest().author, "Edited outside");
    assert_eq!(p.text_path(&a), original);
    assert_eq!(fs::read_to_string(original).unwrap(), "still typing\n");
    assert_eq!(fs::read_to_string(index).unwrap(), theirs);
    assert!(!root.join("原稿/Mine").exists());
}

#[test]
fn interrupted_chapter_rename_moves_all_descendants_or_none() {
    for n in 0..40 {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        old_project(root);
        let p = Project::open(root, false, Lang::Ja).unwrap();
        let (ch, a, b) = chapter(&p);
        put(p.item_path(&ch).join(".keep"), "private");
        put(p.item_path(&ch).join("references.md"), "handwritten");
        drop(p);
        let mut p = Project::open_unlocked(root, Lang::Ja).unwrap();
        let mut changed = commands::Touched::default();
        let it = p.items.get_mut(&ch).unwrap();
        changed.items.push((ch.clone(), Some(it.clone())));
        it.title = "次の章".into();
        let mut op = Operation::journaled(root, "rename");
        p.tree_steps(&mut op, &changed, &[]);
        storage::write(&mut op, root.join(MANIFEST), p.index_bytes());
        let crash = journal::run(&mut op, &fsx::CrashAt::new(n), &mut vec![]).is_err();
        drop(p);
        let p = Project::open(root, false, Lang::Ja).unwrap();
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

#[cfg(unix)]
#[test]
fn conversion_refuses_redirected_input_and_can_be_retried_safely() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    old_project(root);
    let outside = tempfile::tempdir().unwrap();
    let notes = root.join("items").join(A).join("notes.txt");
    let original = outside.path().join("saved");
    fs::rename(&notes, &original).unwrap();
    std::os::unix::fs::symlink(&original, &notes).unwrap();
    assert!(Project::open(root, false, Lang::En).is_err());
    assert!(root.join(LEGACY_MANIFEST).exists() && !root.join(MANIFEST).exists());
    assert!(!root.join("原稿").exists());
    fs::remove_file(&notes).unwrap();
    fs::rename(original, notes).unwrap();
    verify_conversion(&Project::open(root, false, Lang::En).unwrap());
}
