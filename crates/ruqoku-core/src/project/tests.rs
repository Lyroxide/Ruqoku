use std::time::Duration;

use super::*;
use crate::fsx;
use crate::i18n;
use crate::save_queue::Timing;
use crate::util;

/// A folder in a temporary folder that is removed when this drops.
struct Dir {
    path: PathBuf,
    _tmp: tempfile::TempDir,
}

impl std::ops::Deref for Dir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for Dir {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

fn tmp() -> Dir {
    let t = tempfile::TempDir::new().unwrap();
    Dir { path: t.path().to_path_buf(), _tmp: t }
}

/// A new project; the folder goes when both are dropped.
fn new_project(template: Template) -> (Dir, Project) {
    let Dir { path, _tmp } = tmp();
    let path = Project::create(&path, "t", template, WritingMode::Vertical, Lang::En).unwrap();
    let p = Project::open_unlocked(&path, Lang::En).unwrap();
    (Dir { path, _tmp }, p)
}

fn flush(p: &Project) {
    p.queue().flush(Duration::from_secs(5)).unwrap();
}

/// The project as it is on disk.
fn reopen(p: &Project) -> Project {
    flush(p);
    Project::open_unlocked(p.root(), Lang::En).unwrap()
}

fn titles(p: &Project, parent: &ItemId) -> Vec<String> {
    p.children(parent).iter().map(|c| p.item(c).unwrap().title.clone()).collect()
}

fn text(p: &mut Project, kind: ItemKind, title: &str, place: Place) -> ItemId {
    p.create_item(kind, title, place).unwrap()
}

#[test]
fn create_and_open_web_novel() {
    let base = tmp();
    let dir = Project::create(&base, "鏤刻の街", Template::WebNovel, WritingMode::Vertical, Lang::Ja).unwrap();
    assert_eq!(dir.file_name().unwrap(), "鏤刻の街");
    assert_eq!(fs::read_to_string(dir.join(".gitignore")).unwrap(), ".ruqoku/\n");
    let p = Project::open(&dir, false, Lang::En).unwrap();
    assert!(p.repairs().is_empty(), "{:?}", p.repairs());
    let roots = p.roots();
    assert_eq!(roots.len(), 6);
    assert_eq!(p.item(&roots[0]).unwrap().title, "原稿");
    let ms = p.manifest().manuscript.clone();
    assert_eq!(titles(&p, &ms), ["第一章"]);
    assert_eq!(titles(&p, &p.children(&ms)[0]), ["第一話"]);
    // Default labels and statuses, typed and localised (MD-1, MD-3).
    let m = p.manifest();
    assert_eq!(m.label_title, "ラベル");
    assert_eq!(m.labels.len(), 6);
    assert_eq!(m.label("lbl-01").unwrap().name, "赤");
    assert_eq!(m.label("lbl-01").unwrap().color, "#D9534F");
    assert_eq!(m.statuses.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["未着手", "下書き", "推敲中", "完成"]);
    assert!(m.keywords.is_empty());
}

#[test]
fn unknown_keys_preserved() {
    let (dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let id = text(&mut p, ItemKind::Text, "Scene", Place::LastIn(ms));
    flush(&p);
    let path = p.item_dir(&id).join("item.toml");
    let mut s = fs::read_to_string(&path).unwrap();
    s.push_str("future_key = \"keep me\"\n");
    fs::write(&path, s).unwrap();
    // A label row with a key from a newer version (PF-8).
    let mpath = dir.join(MANIFEST);
    let m = fs::read_to_string(&mpath).unwrap().replacen("id = \"lbl-01\"", "id = \"lbl-01\"\nshape = \"star\"", 1);
    fs::write(&mpath, m).unwrap();

    let mut p = Project::open_unlocked(&dir, Lang::En).unwrap();
    p.rename(&id, "Renamed").unwrap();
    p.update_manifest(|m| {
        m.labels[0].name = "Hero".into();
        m.labels.remove(1);
    });
    flush(&p);
    let s = fs::read_to_string(&path).unwrap();
    assert!(s.contains("future_key = \"keep me\""));
    assert!(s.contains("Renamed"));
    let m = fs::read_to_string(&mpath).unwrap();
    assert!(m.contains("shape = \"star\"") && m.contains("Hero") && !m.contains("lbl-02"), "{m}");
    let p = Project::open_unlocked(&dir, Lang::En).unwrap();
    assert_eq!(p.manifest().labels.len(), 5);
}

/// PF-8: a trash table written inline keeps, on rewrite, the keys this
/// version does not know and a time it cannot read.
#[test]
fn inline_trash_table_round_trips() {
    let s = "kind = \"text\"\ntitle = \"x\"\norder = \"V\"\n\
             trash = { from_parent = \"p\", from_order = \"V\", deleted = \"someday\", why = \"kept\" }\n";
    let it = Item::from_toml(ItemId::parse("a").unwrap(), s).unwrap();
    assert!(it.trash.is_some());
    let out = it.to_toml();
    assert!(out.contains("deleted = \"someday\"") && out.contains("why = \"kept\""), "{out}");
}

#[test]
fn robustness_on_load() {
    let (dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    let b = text(&mut p, ItemKind::Text, "B", Place::LastIn(a.clone()));
    let c = text(&mut p, ItemKind::Text, "C", Place::LastIn(ms.clone()));
    p.save_text(&c, notation::read_document("残す"), vec![]);
    drop(p);
    // A cycle: A's parent becomes B (B's parent is A).
    let pa = dir.join("items").join(&a).join("item.toml");
    let s = fs::read_to_string(&pa).unwrap().replace(&format!("parent = \"{ms}\""), &format!("parent = \"{b}\""));
    fs::write(&pa, s).unwrap();
    // Unreadable metadata with text.
    let pc = dir.join("items").join(&c);
    fs::write(pc.join("item.toml"), "this is = = not toml").unwrap();
    // Orphan.
    let orphan = ItemId::generate();
    fs::create_dir_all(dir.join("items").join(&orphan)).unwrap();
    fs::write(
        dir.join("items").join(&orphan).join("item.toml"),
        format!("kind = \"text\"\ntitle = \"O\"\nparent = \"{}\"\norder = \"V\"\n", util::new_ulid()),
    )
    .unwrap();
    // Invalid UTF-8.
    fs::write(dir.join("items").join(&b).join("text.txt"), [0x61, 0xff, 0x62]).unwrap();
    // Symlinked item folder.
    #[cfg(unix)]
    std::os::unix::fs::symlink("/tmp", dir.join("items").join("01JLINKLINKLINKLINKLINKLIN")).unwrap();
    // A folder whose name cannot be an ID (SP-6); Windows cannot even make one.
    #[cfg(unix)]
    {
        fs::create_dir_all(dir.join("items").join("a:b")).unwrap();
        fs::write(dir.join("items").join("a:b").join("item.toml"), "kind = \"text\"\n").unwrap();
    }

    let mut p = Project::open_unlocked(&dir, Lang::En).unwrap();
    let kinds: Vec<_> = p.repairs().iter().map(|r| r.kind.clone()).collect();
    assert!(kinds.contains(&RepairKind::Cycle), "{kinds:?}");
    assert!(kinds.contains(&RepairKind::UnreadableMetadata));
    assert!(kinds.contains(&RepairKind::ParentMissing));
    #[cfg(unix)]
    assert!(kinds.contains(&RepairKind::Redirection));
    #[cfg(unix)]
    assert!(p.repairs().contains(&Repair { item: "a:b".into(), kind: RepairKind::InvalidName }));
    assert!(p.items().all(|it| it.id.as_str() != "a:b"));
    let recovered = p.recovered.clone().unwrap();
    assert!(p.children(&recovered).contains(&c));
    assert!(p.children(&recovered).contains(&orphan));
    assert_eq!(p.read_body(&c).unwrap().doc.plain_text(), "残す");
    // Repairs are in memory only (AS-20): the orphan's file is unchanged.
    let s = fs::read_to_string(dir.join("items").join(&orphan).join("item.toml")).unwrap();
    assert!(!s.contains(recovered.as_str()));
    let body = p.read_body(&b).unwrap();
    assert_eq!(body.doc.plain_text(), "a\u{FFFD}b");
    assert!(body.invalid_utf8);
    p.body_loaded(&b, body.invalid_utf8);
    p.body_loaded(&b, body.invalid_utf8);
    assert_eq!(p.repairs().iter().filter(|r| r.kind == RepairKind::InvalidUtf8).count(), 1);
    // Editing a recovered item writes the Recovered folder first.
    p.rename(&orphan, "O2").unwrap();
    flush(&p);
    assert!(dir.join("items").join(&recovered).join("item.toml").is_file());
    let p = Project::open_unlocked(&dir, Lang::En).unwrap();
    assert_eq!(p.item(&orphan).unwrap().parent.as_ref(), Some(&recovered));
}

#[test]
fn trash_and_restore() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    let b = text(&mut p, ItemKind::Text, "B", Place::After(a.clone()));
    let c = text(&mut p, ItemKind::Text, "C", Place::After(a.clone()));
    assert_eq!(p.children(&ms), &[a.clone(), c.clone(), b.clone()]);
    p.move_to_trash(std::slice::from_ref(&c)).unwrap();
    assert!(p.in_trash(&c));
    assert_eq!(p.children(&ms), &[a.clone(), b.clone()]);
    assert_eq!(p.move_to_trash(std::slice::from_ref(&c)), Err(StoreError::InTrash));
    assert_eq!(p.move_to_trash(std::slice::from_ref(&ms)), Err(StoreError::Root));
    p.restore_from_trash(&c).unwrap();
    assert_eq!(p.children(&ms), &[a, c, b]);
    assert_eq!(reopen(&p).children(&ms).len(), 3);
}

#[test]
fn invalid_root_ids_refused() {
    let base = tmp();
    let dir = Project::create(&base, "t", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
    let path = dir.join(MANIFEST);
    let good = fs::read_to_string(&path).unwrap();
    let research = Project::open_unlocked(&dir, Lang::En).unwrap().manifest().research.clone();
    let outside = base.join("outside");
    for bad in ["../outside", outside.to_str().unwrap(), "..", ".hidden", "a/b", "a\\b", "C:x", ""] {
        let s = good.replace(&format!("research = \"{research}\""), &format!("research = {bad:?}"));
        assert_ne!(s, good);
        fs::write(&path, s).unwrap();
        assert!(matches!(Project::open_unlocked(&dir, Lang::En), Err(OpenError::Manifest(ManifestError::InvalidRoot("research")))), "{bad:?}");
    }
    assert!(!outside.exists());
    fs::write(&path, good).unwrap();
    assert!(Project::open_unlocked(&dir, Lang::En).is_ok());
    assert!(ItemId::parse(ItemId::generate().as_str()).is_some());
    for bad in ["../outside", "..", ".hidden", "a/b", "a\\b", "C:x", "", "a\nb"] {
        assert_eq!(ItemId::parse(bad), None, "{bad:?}");
        assert!(serde_json::from_str::<ItemId>(&format!("{bad:?}")).is_err(), "{bad:?}");
    }
}

#[test]
fn root_inside_its_own_subtree() {
    let (dir, mut p) = new_project(Template::Blank);
    let rs = p.manifest().research.clone();
    let child = text(&mut p, ItemKind::Folder, "F", Place::LastIn(rs.clone()));
    drop(p);
    // Research's parent becomes its own child; the child is the newest item of the loop.
    let pr = dir.join("items").join(&rs).join("item.toml");
    let s = fs::read_to_string(&pr).unwrap();
    fs::write(&pr, format!("parent = \"{child}\"\n{s}")).unwrap();
    let mut p = Project::open_unlocked(&dir, Lang::En).unwrap();
    assert!(p.item(&rs).unwrap().parent.is_none());
    assert!(p.repairs().contains(&Repair { item: rs.to_string(), kind: RepairKind::RootParent }), "{:?}", p.repairs());
    assert_eq!(p.root_of(&child).as_ref(), Some(&rs));
    assert_eq!(p.subtree(&rs), vec![rs.clone(), child.clone()]);
    // Writing a descendant persists the repaired root.
    p.rename(&child, "F2").unwrap();
    let p = reopen(&p);
    assert!(p.repairs().is_empty(), "{:?}", p.repairs());
}

/// A write that fails keeps the change in memory, reports it, and lands once
/// the disk accepts it again (AS-6); the file meanwhile holds the old state.
#[cfg(unix)]
#[test]
fn failed_write_is_kept_and_retried() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    p.move_to_trash(std::slice::from_ref(&a)).unwrap();
    flush(&p);
    let d = p.item_dir(&a);
    fs::set_permissions(&d, fs::Permissions::from_mode(0o555)).unwrap();
    if fs::write(d.join("probe"), b"").is_ok() {
        // Permissions are not enforced (running as root): nothing to inject.
        fs::set_permissions(&d, fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }
    p.restore_from_trash(&a).unwrap();
    assert_eq!(p.children(&ms), std::slice::from_ref(&a));
    let failures = p.queue().flush(Duration::from_secs(5)).unwrap_err();
    assert_eq!(failures[0].path, d.join("item.toml"));
    assert!(p.queue().is_failing());
    assert!(Project::open_unlocked(&dir, Lang::En).unwrap().in_trash(&a));
    fs::set_permissions(&d, fs::Permissions::from_mode(0o755)).unwrap();
    flush(&p);
    assert_eq!(Project::open_unlocked(&dir, Lang::En).unwrap().children(&ms), &[a]);
}

#[test]
fn many_inserts_rebalance() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let first = text(&mut p, ItemKind::Text, "0", Place::LastIn(ms.clone()));
    let last = text(&mut p, ItemKind::Text, "end", Place::LastIn(ms.clone()));
    let mut expected = vec![first.clone()];
    let mut prev = first;
    for i in 0..200 {
        let id = text(&mut p, ItemKind::Text, &i.to_string(), Place::After(prev));
        expected.push(id.clone());
        prev = id;
    }
    expected.push(last);
    assert_eq!(p.children(&ms), expected.as_slice());
    assert_eq!(reopen(&p).children(&ms), expected.as_slice());
}

#[test]
fn newer_format_refused() {
    let base = tmp();
    let dir = Project::create(&base, "t", Template::Blank, WritingMode::Vertical, Lang::En).unwrap();
    let path = dir.join(MANIFEST);
    let s = fs::read_to_string(&path).unwrap().replace("format = 1", "format = 9");
    fs::write(&path, s).unwrap();
    assert!(matches!(Project::open_unlocked(&dir, Lang::En), Err(OpenError::Manifest(ManifestError::NewerFormat { format: 9, .. }))));
    assert!(matches!(Project::open_unlocked(&base, Lang::En), Err(OpenError::NotAProject)));
}

// ------------------------------------------------------------ commands and undo

/// Every command undoes and redoes, in memory and on disk (TR-11).
#[test]
fn undo_and_redo_every_command() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let rs = p.manifest().research.clone();
    let a = text(&mut p, ItemKind::Folder, "A", Place::LastIn(ms.clone()));
    let b = text(&mut p, ItemKind::Text, "B", Place::LastIn(ms.clone()));
    p.rename(&b, "B2").unwrap();
    p.move_items(std::slice::from_ref(&b), Place::LastIn(a.clone())).unwrap();
    p.set_meta(&[a.clone(), b.clone()], MetaChange::Label(Some("lbl-02".into()))).unwrap();
    p.move_to_trash(std::slice::from_ref(&a)).unwrap();
    p.restore_from_trash(&a).unwrap();
    let done = |p: &Project| {
        assert_eq!(titles(p, &ms), ["A"]);
        assert_eq!(titles(p, &a), ["B2"]);
        assert_eq!(p.item(&b).unwrap().label.as_deref(), Some("lbl-02"));
    };
    done(&p);
    done(&reopen(&p));

    type Check<'a> = Box<dyn Fn(&Project) + 'a>;
    let steps: [(CommandKind, Check<'_>); 7] = [
        (CommandKind::Restore, Box::new(|p: &Project| assert!(p.in_trash(&a)))),
        (CommandKind::Trash, Box::new(|p: &Project| assert!(!p.in_trash(&a) && p.item(&a).unwrap().trash.is_none()))),
        (
            CommandKind::Metadata,
            Box::new(|p: &Project| assert!(p.item(&a).unwrap().label.is_none() && p.item(&b).unwrap().label.is_none())),
        ),
        (CommandKind::Move, Box::new(|p: &Project| assert_eq!(titles(p, &ms), ["A", "B2"]))),
        (CommandKind::Rename, Box::new(|p: &Project| assert_eq!(titles(p, &ms), ["A", "B"]))),
        // Undoing a creation moves the new item to the trash, never deletes it.
        (CommandKind::Create, Box::new(|p: &Project| assert!(p.in_trash(&b) && titles(p, &ms) == ["A"]))),
        (CommandKind::Create, Box::new(|p: &Project| assert!(p.in_trash(&a) && p.children(&ms).is_empty()))),
    ];
    for (kind, check) in &steps {
        let o = p.undo().unwrap().unwrap();
        assert_eq!(o.kind, *kind);
        check(&p);
        check(&reopen(&p));
    }
    assert!(p.undo().is_none());
    for _ in &steps {
        p.redo().unwrap().unwrap();
    }
    assert!(p.redo().is_none());
    done(&p);
    done(&reopen(&p));
    // A new command clears the redo stack.
    p.undo().unwrap().unwrap();
    text(&mut p, ItemKind::Text, "C", Place::LastIn(rs));
    assert!(p.redo().is_none());
}

#[test]
fn undo_reports_its_subject() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms));
    p.rename(&a, "A2").unwrap();
    let o = p.undo().unwrap().unwrap();
    assert_eq!(o, Outcome { kind: CommandKind::Rename, subject: Some(a.clone()), items: vec![a] });
}

/// The revision moves with every change to items, and only then: views
/// showing the tree compare it to know they are current.
#[test]
fn revision_follows_item_changes() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let r0 = p.revision();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    let r1 = p.revision();
    assert_ne!(r1, r0);
    // Refused, and changing nothing, leave it alone.
    assert_eq!(p.rename(&ms, "M"), Err(StoreError::FixedRoot));
    p.rename(&a, "A").unwrap();
    p.move_items(std::slice::from_ref(&a), Place::LastIn(ms.clone())).unwrap();
    p.update_manifest(|m| m.author = "x".into());
    assert_eq!(p.revision(), r1);
    p.rename(&a, "A2").unwrap();
    let r2 = p.revision();
    assert_ne!(r2, r1);
    p.undo().unwrap().unwrap();
    assert_ne!(p.revision(), r2);
}

/// Undo puts back every key a rebalance changed (PF-19), and redo makes the
/// same change again.
#[test]
fn undo_restores_rebalanced_keys() {
    let (dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    let b = text(&mut p, ItemKind::Text, "B", Place::LastIn(ms.clone()));
    drop(p);
    // Equal keys (PF-13): nothing fits between them, so inserting rebalances.
    for id in [&a, &b] {
        let f = dir.join("items").join(id).join("item.toml");
        let s = fs::read_to_string(&f).unwrap();
        let order = s.lines().find(|l| l.starts_with("order")).unwrap().to_string();
        fs::write(&f, s.replace(&order, "order = \"V\"")).unwrap();
    }
    let mut p = Project::open_unlocked(&dir, Lang::En).unwrap();
    // Ties are broken by ID (PF-13), and IDs made in the same millisecond are random.
    let (a, b) = (p.children(&ms)[0].clone(), p.children(&ms)[1].clone());
    let c = text(&mut p, ItemKind::Text, "C", Place::After(a.clone()));
    assert_eq!(p.children(&ms), &[a.clone(), c.clone(), b.clone()]);
    assert_ne!(p.item(&a).unwrap().order, p.item(&b).unwrap().order);
    p.undo().unwrap().unwrap();
    assert!(p.in_trash(&c));
    assert_eq!(p.item(&a).unwrap().order, "V");
    assert_eq!(p.item(&b).unwrap().order, "V");
    let q = reopen(&p);
    assert_eq!(q.item(&b).unwrap().order, "V");
    p.redo().unwrap().unwrap();
    assert_eq!(reopen(&p).children(&ms), &[a, c, b]);
}

/// An entry whose items changed since no longer applies (TR-11).
#[test]
fn stale_undo_refused() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms));
    p.rename(&a, "A2").unwrap();
    // As a reload after an external edit would (AS-18).
    p.items.get_mut(&a).unwrap().title = "Theirs".into();
    assert_eq!(p.undo(), Some(Err(StoreError::Changed)));
    assert_eq!(p.item(&a).unwrap().title, "Theirs");
    // The stale entry is gone; the one before it applies once the item is as
    // that command left it.
    p.items.get_mut(&a).unwrap().title = "A".into();
    assert_eq!(p.undo().unwrap().unwrap().kind, CommandKind::Create);
}

#[test]
fn history_depth() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms));
    for i in 0..250 {
        p.rename(&a, &i.to_string()).unwrap();
    }
    let mut n = 0;
    while let Some(r) = p.undo() {
        r.unwrap();
        n += 1;
    }
    assert!(n >= 100, "{n}");
    assert_eq!(n, 200);
    assert_eq!(p.item(&a).unwrap().title, "49");
}

#[test]
fn refused_commands_change_nothing() {
    let (dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let rs = p.manifest().research.clone();
    let trash = p.manifest().trash.clone();
    let f = text(&mut p, ItemKind::Folder, "F", Place::LastIn(ms.clone()));
    let g = text(&mut p, ItemKind::Text, "G", Place::LastIn(f.clone()));
    let img = text(&mut p, ItemKind::Image, "I", Place::LastIn(rs.clone()));
    let web = text(&mut p, ItemKind::Folder, "W", Place::LastIn(rs.clone()));
    text(&mut p, ItemKind::Webpage, "page", Place::LastIn(web.clone()));
    let one = |id: &ItemId| vec![id.clone()];
    let cases: Vec<(Result<(), StoreError>, StoreError)> = vec![
        (p.create_item(ItemKind::Image, "x", Place::LastIn(ms.clone())).map(drop), StoreError::NotForManuscript),
        (p.create_item(ItemKind::Text, "x", Place::LastIn(img.clone())).map(drop), StoreError::CannotHold),
        (p.create_item(ItemKind::Text, "x", Place::LastIn(trash.clone())).map(drop), StoreError::InTrash),
        (p.create_item(ItemKind::Root, "x", Place::LastIn(rs.clone())).map(drop), StoreError::Root),
        (p.create_item(ItemKind::Text, "x", Place::After(ms.clone())).map(drop), StoreError::BadPlace),
        (p.create_item(ItemKind::Text, "x", Place::LastIn(ItemId::parse("nope").unwrap())).map(drop), StoreError::NoSuchItem),
        (p.move_items(&one(&f), Place::LastIn(g.clone())), StoreError::IntoItself),
        (p.move_items(&one(&f), Place::LastIn(f.clone())), StoreError::IntoItself),
        (p.move_items(&one(&img), Place::LastIn(ms.clone())), StoreError::NotForManuscript),
        // A folder holding a web page cannot enter the manuscript either.
        (p.move_items(&one(&web), Place::LastIn(ms.clone())), StoreError::NotForManuscript),
        (p.move_items(&one(&g), Place::LastIn(img.clone())), StoreError::CannotHold),
        (p.move_items(&one(&g), Place::LastIn(trash.clone())), StoreError::InTrash),
        (p.move_items(&one(&rs), Place::LastIn(ms.clone())), StoreError::Root),
        (p.move_items(&one(&g), Place::Before(g.clone())), StoreError::BadPlace),
        (p.rename(&ms, "x"), StoreError::FixedRoot),
        (p.set_meta(&one(&g), MetaChange::Label(Some("lbl-99".into()))), StoreError::UnknownValue),
        (p.set_meta(&one(&g), MetaChange::Keywords(vec!["kw-01".into()])), StoreError::UnknownValue),
        // The first item changes before the second is refused: both stay as they were.
        (p.set_meta(&[g.clone(), ms.clone()], MetaChange::Title("x".into())), StoreError::FixedRoot),
    ];
    for (i, (r, e)) in cases.into_iter().enumerate() {
        assert_eq!(r, Err(e), "case {i}");
    }
    assert_eq!(p.item(&g).unwrap().title, "G");
    assert_eq!(p.undo().unwrap().unwrap().kind, CommandKind::Create);
    assert_eq!(p.items().count(), reopen(&p).items().count());
    let _ = dir;
}

/// Steps composed in one transaction see each other's results, as split
/// and merge will (ED-43 to ED-45), and undo as one command.
#[test]
fn compound_steps_see_each_other() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let rs = p.manifest().research.clone();
    let x = text(&mut p, ItemKind::Text, "X", Place::LastIn(rs.clone()));
    let y = text(&mut p, ItemKind::Text, "Y", Place::LastIn(rs.clone()));
    let ((a, b), changed) = p
        .run(|p| {
            let a = p.create_in(ItemKind::Text, "A", &Place::LastIn(ms.clone()))?;
            let b = p.create_in(ItemKind::Text, "B", &Place::After(a.clone()))?;
            p.move_in(std::slice::from_ref(&x), &Place::LastIn(a.clone()))?;
            p.move_in(std::slice::from_ref(&y), &Place::LastIn(a.clone()))?;
            Ok((a, b))
        })
        .unwrap();
    p.record(CommandKind::Create, Some(a.clone()), changed);
    assert_eq!(p.children(&ms), &[a.clone(), b.clone()]);
    assert_eq!(p.children(&a), &[x.clone(), y.clone()]);
    assert_eq!(reopen(&p).children(&a), &[x.clone(), y.clone()]);
    p.undo().unwrap().unwrap();
    assert!(p.in_trash(&a) && p.in_trash(&b));
    assert_eq!(p.children(&rs), &[x, y]);
}

#[test]
fn moves() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let rs = p.manifest().research.clone();
    let ids: Vec<ItemId> =
        ["A", "B", "C", "D"].iter().map(|t| text(&mut p, ItemKind::Text, t, Place::LastIn(ms.clone()))).collect();
    let (a, b, c, d) = (&ids[0], &ids[1], &ids[2], &ids[3]);
    let child = text(&mut p, ItemKind::Text, "c1", Place::LastIn(c.clone()));
    // Several items keep their tree order wherever they are dropped; an item
    // inside a moved item moves with it, once.
    p.move_items(&[d.clone(), b.clone(), child.clone(), c.clone()], Place::Before(a.clone())).unwrap();
    assert_eq!(titles(&p, &ms), ["B", "C", "D", "A"]);
    assert_eq!(titles(&p, c), ["c1"]);
    p.move_items(std::slice::from_ref(c), Place::FirstIn(rs.clone())).unwrap();
    assert_eq!(titles(&p, &rs), ["C"]);
    assert_eq!(p.root_of(&child).as_ref(), Some(&rs));
    let q = reopen(&p);
    assert_eq!(titles(&q, &ms), ["B", "D", "A"]);
    assert_eq!(titles(&q, c), ["c1"]);
    // Dropping an item where it already is changes nothing and records nothing.
    p.move_items(std::slice::from_ref(d), Place::After(b.clone())).unwrap();
    assert_eq!(p.undo().unwrap().unwrap().subject.as_ref(), Some(c));
    // Moving an item out of the trash restores it there.
    p.move_to_trash(std::slice::from_ref(a)).unwrap();
    p.move_items(std::slice::from_ref(a), Place::LastIn(rs.clone())).unwrap();
    assert!(p.item(a).unwrap().trash.is_none());
    assert_eq!(titles(&p, &rs), ["A"]);
}

#[test]
fn nudges() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let ids: Vec<ItemId> =
        ["A", "B", "C"].iter().map(|t| text(&mut p, ItemKind::Text, t, Place::LastIn(ms.clone()))).collect();
    let (a, b, c) = (&ids[0], &ids[1], &ids[2]);
    let nudge = |p: &mut Project, id: &ItemId, n: Nudge| {
        let place = p.nudge_place(id, n).unwrap();
        p.move_items(std::slice::from_ref(id), place).unwrap();
    };
    assert_eq!(p.nudge_place(a, Nudge::Up), None);
    assert_eq!(p.nudge_place(c, Nudge::Down), None);
    assert_eq!(p.nudge_place(a, Nudge::Indent), None);
    assert_eq!(p.nudge_place(a, Nudge::Outdent), None);
    assert_eq!(p.nudge_place(&ms, Nudge::Up), None);
    nudge(&mut p, c, Nudge::Up);
    assert_eq!(titles(&p, &ms), ["A", "C", "B"]);
    nudge(&mut p, a, Nudge::Down);
    assert_eq!(titles(&p, &ms), ["C", "A", "B"]);
    nudge(&mut p, b, Nudge::Indent);
    assert_eq!(titles(&p, &ms), ["C", "A"]);
    assert_eq!(titles(&p, a), ["B"]);
    nudge(&mut p, b, Nudge::Outdent);
    assert_eq!(titles(&p, &ms), ["C", "A", "B"]);
    assert_eq!(titles(&reopen(&p), &ms), ["C", "A", "B"]);
}

#[test]
fn metadata_is_typed_and_written() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    let b = text(&mut p, ItemKind::Text, "B", Place::LastIn(a.clone()));
    p.update_manifest(|m| {
        m.keywords.push(Keyword { id: "kw-01".into(), name: "回想".into(), color: "#5B8DEF".into() });
        m.keywords.push(Keyword { id: "kw-02".into(), name: "夜".into(), color: String::new() });
        m.label_title = "視点".into();
        // The fixed roots cannot be changed this way.
        m.trash = ItemId::parse("elsewhere").unwrap();
    });
    p.set_meta(std::slice::from_ref(&a), MetaChange::Status(Some("st-02".into()))).unwrap();
    p.set_meta(std::slice::from_ref(&a), MetaChange::Keywords(vec!["kw-02".into(), "kw-01".into(), "kw-02".into()]))
        .unwrap();
    // "Exclude with descendants" (MD-9) is one command over the subtree.
    p.set_meta(&p.subtree(&a), MetaChange::IncludeInExport(false)).unwrap();
    p.set_meta(std::slice::from_ref(&b), MetaChange::IndentAssist(IndentAssist::Off)).unwrap();
    assert!(p.manuscript_documents().is_empty());
    let q = reopen(&p);
    let it = q.item(&a).unwrap();
    assert_eq!(it.status.as_deref(), Some("st-02"));
    assert_eq!(it.keywords, ["kw-02", "kw-01"]);
    assert!(!it.include_in_export && !q.item(&b).unwrap().include_in_export);
    assert_eq!(q.item(&b).unwrap().indent_assist, IndentAssist::Off);
    assert_eq!(q.manifest().keyword("kw-01").unwrap().name, "回想");
    assert_eq!(q.manifest().label_title, "視点");
    assert_eq!(q.manifest().trash, p.manifest().trash);
    p.undo().unwrap().unwrap();
    p.undo().unwrap().unwrap();
    assert!(p.item(&a).unwrap().include_in_export && p.item(&b).unwrap().include_in_export);
    p.set_meta(std::slice::from_ref(&a), MetaChange::Keywords(Vec::new())).unwrap();
    p.set_meta(std::slice::from_ref(&a), MetaChange::Status(None)).unwrap();
    let s = fs::read_to_string(p.item_dir(&a).join("item.toml")).unwrap_or_default();
    flush(&p);
    let s2 = fs::read_to_string(p.item_dir(&a).join("item.toml")).unwrap();
    assert!(!s2.contains("keywords") && !s2.contains("status"), "{s} / {s2}");
}

/// A new item exists on disk once written, and an item that is not written
/// yet is created with its folder (AS-3).
#[test]
fn new_items_are_written() {
    let (dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms));
    assert!(!p.item(&a).unwrap().memory_only);
    p.save_text(&a, notation::read_document("一行目"), vec![]);
    flush(&p);
    assert!(dir.join("items").join(&a).join("item.toml").is_file());
    assert_eq!(fs::read_to_string(p.text_path(&a)).unwrap(), "一行目\n");
    let body = Project::open_unlocked(&dir, Lang::En).unwrap().read_body(&a).unwrap();
    assert_eq!(body.doc.plain_text(), "一行目");
}

/// Reading a body needs nothing from the project once its file is resolved,
/// so it can run on a background thread (AR-21, AR-22).
#[test]
fn bodies_read_on_any_thread() {
    fn send<T: Send + 'static>() {}
    send::<Project>();
    send::<BodyFile>();
    let (_dir, mut p) = new_project(Template::WebNovel);
    let ep = p.manuscript_documents()[1].clone();
    p.save_text(&ep, notation::read_document("遠く"), vec![]);
    flush(&p);
    let file = p.body_file(&ep);
    let body = std::thread::spawn(move || file.read()).join().unwrap().unwrap();
    assert_eq!(body.doc.plain_text(), "遠く");
    // A new document has no text file until it has text (PF-2).
    let ms = p.manifest().manuscript.clone();
    let id = text(&mut p, ItemKind::Text, "new", Place::LastIn(ms));
    flush(&p);
    assert!(!p.text_path(&id).exists());
    assert_eq!(p.read_body(&id).unwrap().doc.plain_text(), "");
}

/// Writes go through the queue: a committer failing at any step leaves the
/// change in memory and the old file on disk (AS-4, AS-6, AR-23).
#[test]
fn writes_go_through_the_queue() {
    for step in fsx::STEPS {
        if step == fsx::Step::FlushDir {
            continue;
        }
        let (dir, p) = new_project(Template::Blank);
        drop(p);
        let timing =
            Timing { idle: Duration::from_millis(20), max: Duration::from_millis(100), retry: Duration::from_secs(60) };
        let mut p = Project::open_unlocked_with(&dir, SaveQueue::with(timing, Box::new(fsx::FailAt(step))), Lang::En).unwrap();
        let ms = p.manifest().manuscript.clone();
        assert_eq!(p.rename(&ms, "x"), Err(StoreError::FixedRoot));
        let rs = p.manifest().research.clone();
        let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(rs));
        p.update_manifest(|m| m.author = "作者".into());
        let failing = p.queue().flush(Duration::from_secs(5)).unwrap_err();
        assert_eq!(failing.len(), 2, "{step:?}: {failing:?}");
        assert!(p.item(&a).is_some());
        let q = Project::open_unlocked(&dir, Lang::En).unwrap();
        assert!(q.item(&a).is_none(), "{step:?}");
        assert_eq!(q.manifest().author, "");
        p.queue().discard_failing();
    }
}

#[test]
fn store_error_keys_exist() {
    let have: Vec<&String> = i18n::keys().collect();
    for e in StoreError::ALL {
        assert!(have.iter().any(|k| *k == e.key()), "{e:?}: {}", e.key());
    }
}
