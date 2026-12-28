use std::time::Duration;

use super::*;
use crate::comments::AnchoredComments;
use crate::doc::{Document, Pos};
use crate::fsx;
use crate::images::{ImageError, MAX_FILE_BYTES};
use crate::save_queue::{Accepted, Timing, WriteError};
use crate::web::tests::png as png_bytes;
use crate::web::{self, Captured, PageError, SavedPage, Skipped, WebUrl};

pub(crate) struct Dir {
    path: PathBuf,
    _tmp: tempfile::TempDir,
}

impl std::ops::Deref for Dir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

fn tmp() -> Dir {
    let t = tempfile::TempDir::new().unwrap();
    Dir { path: t.path().to_path_buf(), _tmp: t }
}

pub(crate) fn new_project(template: Template) -> (Dir, Project) {
    let Dir { path, _tmp } = tmp();
    let path = Project::create(&path, "t", template, WritingMode::Vertical, Lang::En).unwrap();
    let p = Project::open_unlocked(&path, Lang::En).unwrap();
    (Dir { path, _tmp }, p)
}

fn flush(p: &Project) {
    p.queue().flush(Duration::from_secs(60)).unwrap();
}

fn replace(p: &mut Project, items: &[Replacement]) -> Result<Outcome, StoreError> {
    p.replace_in_project(items, &|_, _| None)
}

fn opened(p: &Project, id: &ItemId) -> Body {
    let (body, version) = p.body_file(id).read_version().unwrap();
    assert_ne!(p.queue().accept(&version), Accepted::Stale);
    body
}

fn texts_of(p: &Project, ids: &[ItemId]) -> Vec<(ItemId, DocumentTexts)> {
    let read = |id: &ItemId| {
        let plain = |kind| p.plain_file(id, kind).read().unwrap();
        let body = p.body_file(id).read().unwrap().doc;
        let comments = AnchoredComments::load(p.comments_file(id).read_checked().unwrap(), &body);
        (
            id.clone(),
            DocumentTexts { body, comments, synopsis: plain(TextKind::Synopsis), notes: plain(TextKind::Notes) },
        )
    };
    ids.iter().map(read).collect()
}

fn copy(p: &mut Project, ids: &[ItemId], title: impl Fn(&Item) -> String) -> Result<Outcome, StoreError> {
    let texts = texts_of(p, &p.duplicate_plan(ids)?);
    p.duplicate(ids, texts, title)
}

fn merge(p: &mut Project, plan: &[ItemId]) {
    let texts = texts_of(p, plan).into_iter().map(|(_, t)| t).collect();
    p.merge_with(plan, texts).unwrap();
}

fn reopen(p: &Project) -> Project {
    flush(p);
    Project::open_unlocked(p.root(), Lang::En).unwrap()
}

#[test]
fn named_layouts_are_independent_of_the_last_session() {
    use crate::layout::{Dir, Layout};
    use crate::workspace::{InspectorTab, PaneState, SavedLayout, SidebarTab, ViewKind, WindowLayout};

    let (_dir, p) = new_project(Template::Blank);
    assert!(p.load_layouts().unwrap().is_empty());
    let mut layout = Layout::single(PaneState { zoom: 1.25, ..Default::default() });
    let board = PaneState {
        view: Some(ViewKind::Cards),
        subject: vec![p.manifest().manuscript.clone()],
        locked: true,
        ..Default::default()
    };
    layout.split_at(0, Dir::Down, board).unwrap();
    layout.set_ratio(&[], 0.7);
    let saved = SavedLayout {
        windows: vec![
            WindowLayout { layout, active_pane: 1, bounds: None },
            WindowLayout::detached(PaneState { zoom: 1.5, ..Default::default() }, None),
        ],
        tree_visible: false,
        tree_width: 320.0,
        tree_root: p.manifest().trash.clone(),
        sidebar: SidebarTab::Collections,
        inspector_visible: true,
        inspector_width: 345.0,
        inspector_tab: InspectorTab::Comments,
    };
    let layouts = SavedLayouts::from([("推敲 / 2".into(), saved)]);
    let session = WorkspaceState { layout: Some(Layout::single(PaneState::default())), ..Default::default() };
    p.save_layouts(&layouts);
    p.save_workspace_state(&session);
    let p = reopen(&p);
    assert_eq!(p.load_layouts().unwrap(), layouts);
    assert_eq!(WorkspaceState::load(&p.workspace_path()), session);

    let mut data = serde_json::to_value(&layouts).unwrap();
    data["推敲 / 2"].as_object_mut().unwrap().remove("tree_root");
    assert!(serde_json::from_value::<SavedLayouts>(data).is_err(), "a named layout needs a tree root");
    let mut data = serde_json::to_value(&layouts).unwrap();
    let windows = data["推敲 / 2"]["windows"].as_array_mut().unwrap();
    windows.push(windows[0].clone());
    fs::write(p.layouts_path(), serde_json::to_vec(&data).unwrap()).unwrap();
    assert!(p.load_layouts().is_err(), "don't discard unsupported splits in a detached window");
    let mut data = serde_json::to_value(&layouts).unwrap();
    let windows = data["推敲 / 2"]["windows"].as_array_mut().unwrap();
    windows.push(windows[1].clone());
    windows.push(windows[1].clone());
    assert!(serde_json::from_value::<SavedLayouts>(data).is_err(), "the pane limit is project-wide");
    let mut data = serde_json::to_value(&layouts).unwrap();
    data["推敲 / 2"]["windows"] = serde_json::json!([]);
    assert!(serde_json::from_value::<SavedLayouts>(data).is_err(), "a layout always has a main window");
    let mut data = serde_json::to_value(&layouts).unwrap();
    data["推敲 / 2"]["windows"][0]["layout"] = serde_json::Value::Null;
    fs::write(p.layouts_path(), serde_json::to_vec(&data).unwrap()).unwrap();
    assert!(p.load_layouts().is_err(), "an unreadable library isn't an empty one");
}

#[test]
fn named_layouts_hold_the_first_write_after_an_external_change() {
    for (initial, external) in [(None, Some("{ }")), (Some("{}"), Some("{  }")), (Some("{}"), None)] {
        let (_dir, p) = new_project(Template::Blank);
        let path = p.layouts_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        if let Some(initial) = initial {
            fs::write(&path, initial).unwrap();
        }
        let layouts = p.load_layouts().unwrap();
        if let Some(external) = external {
            fs::write(&path, external).unwrap();
        } else {
            fs::remove_file(&path).unwrap();
        }
        p.save_layouts(&layouts);
        flush(&p);
        assert_eq!(p.queue().conflicts(), [path.clone()]);
        assert_eq!(fs::read_to_string(&path).ok().as_deref(), external);
        p.resolve_conflict(&path, true, None).unwrap();
        flush(&p);
        let copy = p.root().join(originals::DIR).join("layouts.txt");
        assert_eq!(fs::read_to_string(copy).ok().as_deref(), external);
        assert!(p.queue().conflicts().is_empty());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{}");
    }
}

#[test]
fn template_labels_follow_the_ui_but_sheet_text_stays_japanese() {
    let (_dir, mut p) = new_project(Template::WebNovel);
    for (key, heading) in [("character", "プロフィール"), ("location", "概要"), ("beats", "導入")] {
        p.set_language(Lang::En);
        let english_ui = p.document_template(key).unwrap();
        p.set_language(Lang::Ja);
        let japanese_ui = p.document_template(key).unwrap();
        assert_ne!(english_ui.name, japanese_ui.name);
        assert!(english_ui.preview().starts_with(heading));
        assert_eq!(english_ui.body, japanese_ui.body);
    }
}

#[test]
fn template_web_novel_target_and_sheets_do_not_change_imported_text() {
    let dir = tmp();
    let target = DocumentTarget::new(3000, Some(3500));
    let root = Project::create_with_target(&dir, "story", Template::WebNovel, WritingMode::Vertical, Lang::Ja, target)
        .unwrap();
    let mut p = Project::open_unlocked(&root, Lang::Ja).unwrap();
    let ms = p.manifest().manuscript.clone();
    let ep = p.children(&p.children(&ms)[0])[0].clone();
    assert_eq!(p.item(&ep).unwrap().target, target);
    let cast = p.roots()[1].clone();
    p.rename(&cast, "Cast").unwrap();
    let id = p.create_name_page(&cast, "Aki", PageNames::default()).unwrap();
    let body = p.body_file(&id).read().unwrap().doc;
    assert!(notation::write_document(&body).contains("プロフィール"));
    assert!(crate::cards::text_standin(&body, 80).is_empty());
    let edited = Document::from_plain(&format!("{}Aki", body.plain_text()));
    assert!(crate::cards::text_standin(&edited, 80).contains("Aki"));
    let imported = p
        .import_documents(vec![("import".into(), notation::read_document("original"))], Place::LastIn(cast))
        .unwrap()
        .items[0]
        .clone();
    assert_eq!(p.body_file(&imported).read().unwrap().doc, notation::read_document("original"));
    p.move_items(std::slice::from_ref(&imported), Place::After(ep.clone())).unwrap();
    assert_eq!(p.item(&imported).unwrap().target, None);
    p.set_meta(std::slice::from_ref(&ep), MetaChange::Icon(Some("moon".into()))).unwrap();
    let seed = p.capture_document(&ep, &body).unwrap();
    let key = p.save_document_template(seed, "A", None).unwrap();
    let other = p.document_template(&key).unwrap();
    let copy = p.save_document_template(other, "B", None).unwrap();
    let mut p = reopen(&p);
    assert_eq!(p.document_template(&copy).unwrap().target(), target);
    let research = p.manifest().research.clone();
    let id = p.create_document("sheet", Place::LastIn(research), TemplateDefault::Set(key), None).unwrap();
    assert_eq!(p.item(&id).unwrap().target, target);
    assert_eq!(p.item(&id).unwrap().icon.as_deref(), Some("moon"));
    assert_eq!(p.body_file(&id).read().unwrap().doc, body);
}

#[test]
fn template_inheritance_is_independent_and_creation_is_one_step() {
    let (_dir, mut p) = new_project(Template::WebNovel);
    let ms = p.manifest.manuscript.clone();
    let chapter = p.children(&ms)[0].clone();
    let ep = p.children(&chapter)[0].clone();
    let target = DocumentTarget::new(2500, Some(3000)).unwrap();
    p.set_meta(
        &[ms],
        MetaChange::Defaults(DocumentDefaults {
            target: TargetDefault::Set(target),
            template: TemplateDefault::Set("beats".into()),
        }),
    )
    .unwrap();
    p.save_plain(&ep, TextKind::Synopsis, "summary");
    p.save_plain(&ep, TextKind::Notes, "memo");
    let seed = p.capture_document(&ep, &notation::read_document("｜東京《とうきょう》")).unwrap();
    assert_eq!(seed.preview(), "東京\n\nsummary\n\nmemo");
    assert_eq!(p.save_document_template(seed.clone(), &Lang::Ja.t("sheet.beats"), None), Err(StoreError::NameTaken));
    let key = p.save_document_template(seed, "My sheet", None).unwrap();
    p.set_meta(
        std::slice::from_ref(&chapter),
        MetaChange::Defaults(DocumentDefaults { template: TemplateDefault::Set(key.clone()), ..Default::default() }),
    )
    .unwrap();
    let mut p = reopen(&p);
    let id = p.create_item(ItemKind::Text, "next", Place::After(ep.clone())).unwrap();
    assert_eq!(p.item(&ep).unwrap().target, None);
    assert_eq!(p.item(&id).unwrap().target, Some(target));
    assert_eq!(p.plain_file(&id, TextKind::Notes).read().unwrap(), "memo");
    assert_eq!(p.plain_file(&id, TextKind::Synopsis).read().unwrap(), "summary");
    p.undo().unwrap().unwrap();
    assert!(p.in_trash(&id));
    p.redo().unwrap().unwrap();
    assert_eq!(p.body_file(&id).read().unwrap().doc, notation::read_document("｜東京《とうきょう》"));
    p.set_meta(
        std::slice::from_ref(&chapter),
        MetaChange::Defaults(DocumentDefaults {
            target: TargetDefault::Off,
            template: TemplateDefault::Set(key.clone()),
        }),
    )
    .unwrap();
    let blank = p.create_document("", Place::After(id.clone()), TemplateDefault::Set("blank".into()), None).unwrap();
    assert!(p.body_file(&blank).read().unwrap().doc.is_empty());
    assert_eq!(p.item(&blank).unwrap().target, None);
    p.delete_document_template(&key).unwrap();
    let p = reopen(&p);
    assert_eq!(p.item(&chapter).unwrap().defaults.template.key(), Some("blank"));
    assert_eq!(p.item(&id).unwrap().target, Some(target));
    assert!(p.document_template(&key).is_none());
}

#[test]
fn template_editor_settings_keep_colours_but_omit_project_images() {
    use crate::focus::Backdrop;

    let (_dir, mut p) = new_project(Template::Blank);
    let dir = tmp();
    let from_template = |p: &Project, title, settings| {
        let options = CaptureOptions { settings, ..Default::default() };
        let template = p.capture_project(title, "", &options, &HashMap::new()).unwrap();
        let path = template.create(&dir, title, WritingMode::Vertical, Lang::En).unwrap();
        Project::open_unlocked(&path, Lang::En).unwrap().manifest().editor.clone()
    };
    p.update_manifest(|m| {
        m.editor.backdrop = Some(Backdrop::Color(0x126575));
        m.editor.paper_opacity = 70;
    });
    assert_eq!(from_template(&p, "Colour", true), p.manifest.editor);
    assert_eq!(from_template(&p, "No settings", false), EditorAppearance::default());
    p.update_manifest(|m| m.editor.backdrop = Some(Backdrop::with_image(None, "sun.png".into())));
    let copy = from_template(&p, "Photo", true);
    assert_eq!(copy, EditorAppearance::default());
}

#[test]
fn template_project_is_private_by_default_and_remaps_selected_content() {
    let (_dir, mut p) = new_project(Template::WebNovel);
    let plot = p.items().find(|i| i.defaults.template.key() == Some("beats")).unwrap().id.clone();
    let beat = p.create_item(ItemKind::Text, "Plot secret", Place::LastIn(plot.clone())).unwrap();
    let position = CardPos::new(12.0, 34.0).unwrap();
    p.set_card_positions(plot.as_str(), &[(beat.clone(), position)]).unwrap();
    p.create_collection(
        "Names",
        None,
        CollectionKind::Rules { match_mode: MatchMode::All, rules: vec![Rule::Names { page: beat.clone() }] },
    )
    .unwrap();
    let ms = p.manifest.manuscript.clone();
    let doc = p.create_item(ItemKind::Text, "Title secret", Place::LastIn(ms.clone())).unwrap();
    let open = HashMap::from([(doc, notation::read_document("private prose"))]);
    let clean = p.capture_project("Default", "", &CaptureOptions::default(), &open).unwrap();
    let raw = toml::to_string(&clean).unwrap();
    assert!(!raw.contains("secret") && !raw.contains("private prose") && !raw.contains(ms.as_str()));
    let options = CaptureOptions { contents: HashSet::from([plot]), ..Default::default() };
    let template = p.capture_project("Selected", "", &options, &open).unwrap();
    let dir = tmp();
    template.save(&dir, None).unwrap();
    let (_, template) = ProjectBlueprint::list(&dir).entries.pop().unwrap();
    let folder = template.create(&dir, "Next", WritingMode::Vertical, Lang::En).unwrap();
    let copy = Project::open_unlocked(&folder, Lang::En).unwrap();
    assert_ne!(copy.manifest.id, p.manifest.id);
    assert_ne!(copy.manifest.manuscript, ms);
    let copied = copy.items().find(|i| i.title == "Plot secret").unwrap();
    assert_ne!(copied.id, beat);
    assert_eq!(copied.card_position(copied.parent.as_ref().unwrap().as_str()), Some(position));
    let CollectionKind::Rules { rules, .. } = &copy.collections()[1].kind else { panic!() };
    assert_eq!(rules, &[Rule::Names { page: copied.id.clone() }]);
    assert!(!copy.body_file(&copied.id).read().unwrap().doc.is_empty());
    assert!(!copy.items().any(|it| it.title == "Title secret"));
    let CollectionKind::Rules { rules, .. } = &copy.collections()[0].kind else { panic!() };
    assert!(rules.iter().any(|r| matches!(r,Rule::Location {container,..} if *container==copy.manifest.manuscript)));
}

#[test]
fn template_bad_rows_do_not_block_the_project_or_erase_future_fields() {
    use toml_edit::{DocumentMut, value};
    let (dir, mut p) = new_project(Template::WebNovel);
    let ms = p.manifest.manuscript.clone();
    let ch = p.children(&ms)[0].clone();
    let seed = p.document_template("beats").unwrap();
    let good = p.save_document_template(seed.clone(), "Working", None).unwrap();
    let bad = p.save_document_template(seed, "Broken", None).unwrap();
    let target = DocumentTarget::new(2500, None).unwrap();
    p.set_meta(
        &[ms],
        MetaChange::Defaults(DocumentDefaults {
            template: TemplateDefault::Set(good.clone()),
            target: TargetDefault::Set(target),
        }),
    )
    .unwrap();
    p.set_meta(
        std::slice::from_ref(&ch),
        MetaChange::Defaults(DocumentDefaults { template: TemplateDefault::Set(bad.clone()), ..Default::default() }),
    )
    .unwrap();
    drop(p);
    let file = dir.join(MANIFEST);
    let mut raw: DocumentMut = fs::read_to_string(&file).unwrap().parse().unwrap();
    let rows = raw["document_templates"].as_array_of_tables_mut().unwrap();
    rows.get_mut(0).unwrap()["future"] = value("keep");
    rows.get_mut(1).unwrap().remove("body");
    let mut extra = rows.get(0).unwrap().clone();
    rows.push(extra.clone());
    extra["id"] = value("character");
    rows.push(extra);
    fs::write(&file, raw.to_string()).unwrap();
    let mut p = Project::open_unlocked(&dir, Lang::En).unwrap();
    assert_eq!(p.manifest.templates.len(), 1);
    assert!(p.document_template(&bad).is_none());
    assert_eq!(p.default_template_at(&Place::LastIn(ch.clone())).unwrap().key(), Some("blank"));
    let id = p.create_item(ItemKind::Text, "new", Place::LastIn(ch)).unwrap();
    assert_eq!(p.item(&id).unwrap().target, Some(target));
    assert!(p.body_file(&id).read().unwrap().doc.is_empty());
    let replacement = p.capture_document(&id, &Document::from_plain("edited")).unwrap();
    p.save_document_template(replacement, "Renamed", Some(&good)).unwrap();
    let p = reopen(&p);
    assert_eq!(p.document_template(&good).unwrap().preview(), "edited");
    let raw: DocumentMut = fs::read_to_string(file).unwrap().parse().unwrap();
    assert_eq!(raw["document_templates"][0]["future"].as_str(), Some("keep"));
}

#[test]
fn template_library_skips_bad_files_and_copies_only_the_requested_settings() {
    let (_source, mut p) = new_project(Template::Blank);
    let ms = p.manifest.manuscript.clone();
    let id = p.create_item(ItemKind::Text, "Draft", Place::LastIn(ms.clone())).unwrap();
    let label = p.manifest.labels[0].id.clone();
    p.set_meta(std::slice::from_ref(&id), MetaChange::Label(Some(label))).unwrap();
    p.update_manifest(|m| {
        m.targets.deadline = crate::timestamp::parse_day("2027-02-01");
        m.primary_count = count::CountBasis::All;
    });
    let seed = p.capture_document(&id, &Document::from_plain("prompt")).unwrap();
    let key = p.save_document_template(seed, "Seed", None).unwrap();
    p.set_meta(
        &[ms],
        MetaChange::Defaults(DocumentDefaults { template: TemplateDefault::Set(key), ..Default::default() }),
    )
    .unwrap();
    let options = CaptureOptions { schema: false, ..Default::default() };
    let mut data = p.capture_project("Original", "", &options, &HashMap::new()).unwrap();
    let dir = tmp();
    let original = data.save(&dir, None).unwrap();
    data.name = "Renamed".into();
    assert_eq!(data.save(&dir, Some(&original)).unwrap(), original);
    data.name = "Duplicate".into();
    let duplicate = data.save(&dir, None).unwrap();
    assert_ne!(duplicate, original);
    fs::write(dir.join("bad.toml"), [0xff]).unwrap();
    fs::write(dir.join("invalid.toml"), "not toml").unwrap();
    let library = ProjectBlueprint::list(&dir);
    assert!(library.incomplete);
    assert_eq!(library.entries.len(), 2);
    ProjectBlueprint::delete(&dir, &duplicate).unwrap();
    let (_, saved) = ProjectBlueprint::list(&dir).entries.pop().unwrap();
    assert_eq!(saved.name, "Renamed");
    let folder = saved.create(&dir, "New", WritingMode::Vertical, Lang::En).unwrap();
    let mut next = Project::open_unlocked(&folder, Lang::En).unwrap();
    assert_eq!(next.manifest.targets.deadline, None);
    assert_eq!(next.manifest.primary_count, count::CountBasis::All);
    assert!(p.manifest.targets.deadline.is_some());
    let doc = next.create_item(ItemKind::Text, "", Place::LastIn(next.manifest.manuscript.clone())).unwrap();
    assert_eq!(next.item(&doc).unwrap().label, None);
    assert_eq!(next.body_file(&doc).read().unwrap().doc.plain_text(), "prompt");
}

fn open_failing(dir: &Path, committer: impl fsx::Committer + 'static) -> Project {
    let timing =
        Timing { idle: Duration::from_millis(20), max: Duration::from_millis(100), retry: Duration::from_secs(60) };
    Project::open_unlocked_with(dir, SaveQueue::with(timing, Box::new(committer)), Lang::En).unwrap()
}

fn titles(p: &Project, parent: &ItemId) -> Vec<String> {
    p.children(parent).iter().map(|c| p.item(c).unwrap().title.clone()).collect()
}

fn text(p: &mut Project, kind: ItemKind, title: &str, place: Place) -> ItemId {
    p.create_item(kind, title, place).unwrap()
}

#[test]
fn english_ui_creates_japanese_tree_titles_without_translating_saved_names() {
    let (_dir, mut p) = new_project(Template::WebNovel);
    let roots = p.roots();
    let names: Vec<_> = roots.iter().map(|id| p.item(id).unwrap().title.as_str()).collect();
    assert_eq!(names, ["原稿", "登場人物", "世界観", "プロット", "資料", "ごみ箱"]);
    let ms = &p.manifest().manuscript;
    assert_eq!(titles(&p, ms), ["第一章"]);
    let chapter = p.children(ms)[0].clone();
    assert_eq!(titles(&p, &chapter), ["第一話"]);
    p.rename(&chapter, "Chapter 1").unwrap();
    flush(&p);
    let reopened = Project::open_unlocked(p.root(), Lang::Ja).unwrap();
    assert_eq!(reopened.item(&chapter).unwrap().title, "Chapter 1");
}

#[test]
fn create_and_open_web_novel() {
    let base = tmp();
    let dir = Project::create(&base, "鏤刻の街", Template::WebNovel, WritingMode::Vertical, Lang::Ja).unwrap();
    assert_eq!(dir.file_name().unwrap(), "鏤刻の街");
    assert_eq!(fs::read_to_string(dir.join(".gitignore")).unwrap(), storage::IGNORE);
    let index = dir.join(MANIFEST);
    assert_eq!(Project::resolve(&dir), Some(dir.clone()));
    assert_eq!(Project::resolve(&index), Some(dir.clone()));
    assert_eq!(Project::resolve(&dir.join(".gitignore")), None);
    let p = Project::open(&index, false, Lang::En).unwrap();
    assert!(p.repairs().is_empty(), "{:?}", p.repairs());
    let roots = p.roots();
    let ms = p.manifest().manuscript.clone();
    assert_eq!(titles(&p, &ms), ["第一章"]);
    assert_eq!(titles(&p, &p.children(&ms)[0]), ["第一話"]);
    let named: Vec<(&str, bool)> =
        roots.iter().map(|r| (p.item(r).unwrap().title.as_str(), p.recognises_names(r))).collect();
    assert_eq!(
        named,
        [
            ("原稿", false),
            ("登場人物", true),
            ("世界観", true),
            ("プロット", false),
            ("資料", false),
            ("ごみ箱", false)
        ]
    );
    let m = p.manifest();
    assert_eq!(m.label_title, "ラベル");
    assert_eq!(m.labels.len(), 6);
    assert_eq!(m.label("lbl-01").unwrap().name, "赤");
    assert_eq!(m.label("lbl-01").unwrap().color, "#B8464E");
    assert_eq!(m.statuses.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["未着手", "下書き", "推敲中", "完成"]);
    assert!(m.keywords.is_empty());
}

#[test]
fn unknown_keys_preserved() {
    let (dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let id = text(&mut p, ItemKind::Text, "Scene", Place::LastIn(ms));
    flush(&p);
    edit_row(&dir, &id, |it| it["future_key"] = toml_edit::value("keep me"));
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
    let m = fs::read_to_string(&mpath).unwrap();
    assert!(m.contains("future_key = \"keep me\""));
    assert!(m.contains("Renamed"));
    assert!(m.contains("shape = \"star\"") && m.contains("Hero") && !m.contains("lbl-02"), "{m}");
    let p = Project::open_unlocked(&dir, Lang::En).unwrap();
    assert_eq!(p.manifest().labels.len(), 5);
}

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
fn names_round_trip_tidied_with_unknown_keys_kept() {
    let s = "kind = \"text\"\ntitle = \"駅長\"\norder = \"V\"\nrecognise_names = true\n\
             [names]\nreading = \" えきちょう \"\nmood = \"kept\"\n\
             aliases = [{ text = \" 祖父 \", reading = \"そふ\", note = \"x\" }, \"おじいちゃん\", { text = \"祖父\" }, \
             { text = \"  \" }, { text = \"爺\", reading = \"\" }, 3]\n";
    let it = Item::from_toml(ItemId::parse("a").unwrap(), s).unwrap();
    assert!(it.recognise_names);
    let alias =
        |text: &str, reading: Option<&str>| Alias { text: text.into(), reading: reading.map(Into::into), ..Alias::default() };
    let tidy = PageNames {
        reading: Some("えきちょう".into()),
        aliases: vec![alias("祖父", Some("そふ")), alias("おじいちゃん", None), alias("爺", None)],
        ..PageNames::default()
    };
    assert_eq!(it.names, tidy);
    let out = it.to_toml();
    assert!(out.contains("mood = \"kept\"") && out.contains("recognise_names = true"), "{out}");
    let again = Item::from_toml(ItemId::parse("a").unwrap(), &out).unwrap();
    assert_eq!((&again.names, again.recognise_names), (&tidy, true));

    let mut cleared = again;
    cleared.names = PageNames { off: true, ..PageNames::default() };
    cleared.recognise_names = false;
    let out = cleared.to_toml();
    assert!(!out.contains("recognise_names") && !out.contains("reading") && !out.contains("aliases"), "{out}");
    assert!(out.contains("off = true") && out.contains("mood = \"kept\""), "{out}");

    let table_form = "kind = \"text\"\ntitle = \"t\"\n[[names.aliases]]\ntext = \"甲\"\nreading = \"こう\"\n";
    let it = Item::from_toml(ItemId::parse("b").unwrap(), table_form).unwrap();
    assert_eq!(it.names.aliases, [alias("甲", Some("こう"))]);
    let plain = Item::from_toml(ItemId::parse("c").unwrap(), "kind = \"text\"\ntitle = \"t\"\n").unwrap();
    assert_eq!(plain.names, PageNames::default());
    let out = plain.to_toml();
    assert!(!out.contains("names"), "a default writes nothing: {out}");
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
    edit_row(&dir, &a, |t| t["parent"] = toml_edit::value(b.as_str()));
    edit_row(&dir, &c, |t| {
        t.remove("kind");
    });
    fs::write(dir.join("原稿/A/B.txt"), [0x61, 0xff, 0x62]).unwrap();
    let p = Project::open_unlocked(&dir, Lang::En).unwrap();
    let orphan = outside_item(&p, "O", "missing-parent");
    drop(p);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/tmp", dir.join("原稿/link")).unwrap();
        fs::create_dir_all(dir.join("原稿/a:b")).unwrap();
    }
    let mut p = Project::open(&dir, false, Lang::En).unwrap();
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
    assert_eq!(p.body_file(&c).read().unwrap().doc.plain_text(), "残す");
    let s = row(&dir, &orphan);
    assert!(!s.contains(recovered.as_str()));
    let body = p.body_file(&b).read().unwrap();
    assert_eq!(body.doc.plain_text(), "a\u{FFFD}b");
    assert!(body.invalid_utf8);
    p.body_loaded(&b, body.invalid_utf8);
    p.body_loaded(&b, body.invalid_utf8);
    assert_eq!(p.repairs().iter().filter(|r| r.kind == RepairKind::InvalidUtf8).count(), 1);
    p.rename(&orphan, "O2").unwrap();
    flush(&p);
    assert!(p.item_path(&recovered).is_dir());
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
    p.restore_from_trash(std::slice::from_ref(&c)).unwrap();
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
    edit_row(&dir, &rs, |t| t["parent"] = toml_edit::value(child.as_str()));
    let mut p = Project::open_unlocked(&dir, Lang::En).unwrap();
    assert!(p.item(&rs).unwrap().parent.is_none());
    assert!(p.repairs().contains(&Repair { item: rs.to_string(), kind: RepairKind::RootParent }), "{:?}", p.repairs());
    assert_eq!(p.root_of(&child).as_ref(), Some(&rs));
    assert_eq!(p.subtree(&rs), vec![rs.clone(), child.clone()]);
    p.rename(&child, "F2").unwrap();
    let p = reopen(&p);
    assert!(p.repairs().is_empty(), "{:?}", p.repairs());
}

#[cfg(unix)]
#[test]
fn failed_write_is_kept_and_retried() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    p.move_to_trash(std::slice::from_ref(&a)).unwrap();
    flush(&p);
    let d = dir.path.clone();
    fs::set_permissions(&d, fs::Permissions::from_mode(0o555)).unwrap();
    if fs::write(d.join("probe"), b"").is_ok() {
        fs::set_permissions(&d, fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }
    p.restore_from_trash(std::slice::from_ref(&a)).unwrap();
    assert_eq!(p.children(&ms), std::slice::from_ref(&a));
    let failures = p.queue().flush(Duration::from_secs(5)).unwrap_err();
    assert_eq!(failures[0].path, p.item_path(&a));
    assert!(p.queue().copyable_failures().is_empty(), "a failed move has no text to rescue");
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
    let s = fs::read_to_string(&path).unwrap().replace("format = 2", "format = 9");
    fs::write(&path, s).unwrap();
    assert!(matches!(Project::open_unlocked(&dir, Lang::En), Err(OpenError::Manifest(ManifestError::NewerFormat { format: 9, .. }))));
    assert!(matches!(Project::open_unlocked(&base, Lang::En), Err(OpenError::NotAProject)));
}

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
    p.restore_from_trash(std::slice::from_ref(&a)).unwrap();
    let done = |p: &Project| {
        assert_eq!(titles(p, &ms), ["A"]);
        assert_eq!(titles(p, &a), ["B2"]);
        assert_eq!(p.item(&b).unwrap().label.as_deref(), Some("lbl-02"));
    };
    done(&p);
    done(&reopen(&p));

    type Check<'a> = Box<dyn Fn(&Project) + 'a>;
    let steps: [Check<'_>; 7] = [
        Box::new(|p: &Project| assert!(p.in_trash(&a))),
        Box::new(|p: &Project| assert!(!p.in_trash(&a) && p.item(&a).unwrap().trash.is_none())),
        Box::new(|p: &Project| assert!(p.item(&a).unwrap().label.is_none() && p.item(&b).unwrap().label.is_none())),
        Box::new(|p: &Project| assert_eq!(titles(p, &ms), ["A", "B2"])),
        Box::new(|p: &Project| assert_eq!(titles(p, &ms), ["A", "B"])),
        Box::new(|p: &Project| assert!(p.in_trash(&b) && titles(p, &ms) == ["A"])),
        Box::new(|p: &Project| assert!(p.in_trash(&a) && p.children(&ms).is_empty())),
    ];
    for check in &steps {
        p.undo().unwrap().unwrap();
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
    assert_eq!(o, Outcome { subject: Some(a.clone()), items: vec![a], ..Outcome::default() });
}

#[test]
fn revision_follows_item_changes() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let r0 = p.revision();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    let r1 = p.revision();
    assert_ne!(r1, r0);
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

#[test]
fn undo_restores_rebalanced_keys() {
    let (dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    let b = text(&mut p, ItemKind::Text, "B", Place::LastIn(ms.clone()));
    drop(p);
    for id in [&a, &b] {
        edit_row(&dir, id, |t| t["order"] = toml_edit::value("V"));
    }
    let mut p = Project::open_unlocked(&dir, Lang::En).unwrap();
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

#[test]
fn stale_undo_refused() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms));
    p.rename(&a, "A2").unwrap();
    p.items.get_mut(&a).unwrap().title = "Theirs".into();
    assert_eq!(p.undo(), Some(Err(StoreError::Changed)));
    assert_eq!(p.item(&a).unwrap().title, "Theirs");
    p.items.get_mut(&a).unwrap().title = "A".into();
    p.undo().unwrap().unwrap();
    assert!(p.in_trash(&a));
}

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
    p.record(Some(a.clone()), changed);
    assert_eq!(p.children(&ms), &[a.clone(), b.clone()]);
    assert_eq!(p.children(&a), &[x.clone(), y.clone()]);
    assert_eq!(reopen(&p).children(&a), &[x.clone(), y.clone()]);
    p.undo().unwrap().unwrap();
    assert!(p.in_trash(&a) && p.in_trash(&b));
    assert_eq!(p.children(&rs), &[x, y]);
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
    assert_eq!(n, 200);
    assert_eq!(p.item(&a).unwrap().title, "49");
}

#[test]
fn refused_commands_change_nothing() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let rs = p.manifest().research.clone();
    let trash = p.manifest().trash.clone();
    let f = text(&mut p, ItemKind::Folder, "F", Place::LastIn(ms.clone()));
    let g = text(&mut p, ItemKind::Text, "G", Place::LastIn(f.clone()));
    let img = text(&mut p, ItemKind::Image, "I", Place::LastIn(rs.clone()));
    let web = text(&mut p, ItemKind::Folder, "W", Place::LastIn(rs.clone()));
    let page = text(&mut p, ItemKind::Webpage, "page", Place::LastIn(web.clone()));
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
        (p.move_items(&one(&web), Place::LastIn(ms.clone())), StoreError::NotForManuscript),
        (p.move_items(&one(&g), Place::LastIn(img.clone())), StoreError::CannotHold),
        (p.move_items(&one(&g), Place::LastIn(trash.clone())), StoreError::InTrash),
        (p.move_items(&one(&rs), Place::LastIn(ms.clone())), StoreError::Root),
        (p.move_items(&one(&g), Place::Before(g.clone())), StoreError::BadPlace),
        (p.rename(&ms, "x"), StoreError::FixedRoot),
        (p.set_meta(&one(&g), MetaChange::Label(Some("lbl-99".into()))), StoreError::UnknownValue),
        (p.set_meta(&one(&g), MetaChange::AddKeyword("kw-01".into())), StoreError::UnknownValue),
        (p.set_meta(&[g.clone(), ms.clone()], MetaChange::Title("x".into())), StoreError::FixedRoot),
        (p.check_place(ItemKind::Image, &Place::After(g.clone())), StoreError::NotForManuscript),
        (p.check_place(ItemKind::Image, &Place::LastIn(trash.clone())), StoreError::InTrash),
        (p.check_place(ItemKind::Image, &Place::LastIn(img.clone())), StoreError::CannotHold),
    ];
    for (i, (r, e)) in cases.into_iter().enumerate() {
        assert_eq!(r, Err(e), "case {i}");
    }
    assert_eq!(p.item(&g).unwrap().title, "G");
    assert_eq!(p.check_place(ItemKind::Image, &Place::After(img.clone())), Ok(()));
    assert!(p.opens_in_pane(&img) && !p.opens_in_pane(&trash));
    p.undo().unwrap().unwrap();
    assert!(p.in_trash(&page));
    assert_eq!(p.items().count(), reopen(&p).items().count());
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
    p.move_items(&[d.clone(), b.clone(), child.clone(), c.clone()], Place::Before(a.clone())).unwrap();
    assert_eq!(titles(&p, &ms), ["B", "C", "D", "A"]);
    assert_eq!(titles(&p, c), ["c1"]);
    p.move_items(std::slice::from_ref(c), Place::FirstIn(rs.clone())).unwrap();
    assert_eq!(titles(&p, &rs), ["C"]);
    assert_eq!(p.root_of(&child).as_ref(), Some(&rs));
    let q = reopen(&p);
    assert_eq!(titles(&q, &ms), ["B", "D", "A"]);
    assert_eq!(titles(&q, c), ["c1"]);
    p.move_items(std::slice::from_ref(d), Place::After(b.clone())).unwrap();
    assert_eq!(p.undo().unwrap().unwrap().subject.as_ref(), Some(c));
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
fn board_filter_searches_visible_values_not_ids_or_body_text() {
    use crate::search::BoardFilter;

    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "夜の駅", "本編");
    p.update_manifest(|m| {
        m.keywords.push(Keyword { id: "kw-01".into(), name: "回想".into(), color: String::new() });
        m.labels[0].name = "人物".into();
        m.statuses[0].name = "Draft".into();
    });
    let field = p.add_custom_field("POV", CustomFieldType::Choice).unwrap();
    let option = p.add_choice_option(&field, "Ｍｉｏ", None).unwrap();
    for change in [
        MetaChange::Label(Some(p.manifest().labels[0].id.clone())),
        MetaChange::Status(Some(p.manifest().statuses[0].id.clone())),
        MetaChange::AddKeyword("kw-01".into()),
        MetaChange::Custom { field, value: Some(CustomValue::Choice(option.clone())) },
    ] {
        p.set_meta(std::slice::from_ref(&a), change).unwrap();
    }
    let matches = |q| BoardFilter::new(q).unwrap().matches(&p, &a, Some("雨\n夕焼け"), Lang::En);
    for q in ["駅", "夕焼", "回想", "人物", "draft", " mio "] {
        assert!(matches(q), "{q}");
    }
    for q in ["本編", "kw-01", "POV", ".*", &option] {
        assert!(!matches(q), "{q}");
    }
    assert!(BoardFilter::new("  ").is_none());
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
    });
    p.set_meta(std::slice::from_ref(&a), MetaChange::Status(Some("st-02".into()))).unwrap();
    for key in ["kw-02".into(), "kw-01".into(), "kw-02".into()] {
        p.set_meta(std::slice::from_ref(&a), MetaChange::AddKeyword(key)).unwrap();
    }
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
    p.undo().unwrap().unwrap();
    p.undo().unwrap().unwrap();
    assert!(p.item(&a).unwrap().include_in_export && p.item(&b).unwrap().include_in_export);
    for key in ["kw-01", "kw-02"] {
        p.set_meta(std::slice::from_ref(&a), MetaChange::RemoveKeyword(key.into())).unwrap();
    }
    p.set_meta(std::slice::from_ref(&a), MetaChange::Status(None)).unwrap();
    flush(&p);
    let s = row(p.root(), &a);
    assert!(!s.contains("keywords") && !s.contains("status"), "{s}");
}

fn mark(p: &mut Project, id: &ItemId, on: bool) {
    p.set_meta(std::slice::from_ref(id), MetaChange::RecogniseNames(on)).unwrap();
}

fn set_custom(p: &mut Project, id: &ItemId, field: &str, value: CustomValue) -> Result<(), StoreError> {
    p.set_meta(std::slice::from_ref(id), MetaChange::Custom { field: field.into(), value: Some(value) })
}

#[test]
fn a_name_page_is_made_in_one_step_in_a_folder_marked_for_names() {
    let (_dir, mut p) = new_project(Template::Blank);
    let (research, ms) = (p.manifest().research.clone(), p.manifest().manuscript.clone());
    assert!(p.name_folders().is_empty());
    let cast = text(&mut p, ItemKind::Folder, "登場人物", Place::LastIn(research.clone()));
    let world = text(&mut p, ItemKind::Folder, "世界", Place::LastIn(research.clone()));
    let lands = text(&mut p, ItemKind::Folder, "国", Place::LastIn(world.clone()));
    let drafts = text(&mut p, ItemKind::Folder, "下書き", Place::LastIn(ms));
    for id in [&world, &cast, &drafts] {
        mark(&mut p, id, true);
    }
    assert_eq!(p.name_folders(), [cast.clone(), world.clone()], "in tree order, and never in the Manuscript");
    mark(&mut p, &lands, true);
    assert_eq!(p.name_folders(), [cast.clone(), world.clone(), lands]);

    let names = PageNames { reading: Some("そら".into()), ruby: true, ..PageNames::default() };
    let page = p.create_name_page(&cast, "蒼穹", names.clone()).unwrap();
    let q = reopen(&p);
    let it = q.item(&page).unwrap();
    assert_eq!((it.title.as_str(), it.parent.as_ref(), &it.names), ("蒼穹", Some(&cast), &names));
    assert!(q.is_name_page(&page));
    assert_eq!(q.children(&cast).last(), Some(&page), "last in the folder");
    drop(q);
    p.undo().unwrap().unwrap();
    assert!(p.in_trash(&page) && !p.is_name_page(&page), "one undo takes the page back to the Trash");
    assert!(p.children(&cast).is_empty());
}

#[test]
fn name_pages_are_documents_below_a_marked_folder_outside_manuscript_and_trash() {
    let (_dir, mut p) = new_project(Template::Blank);
    let (ms, research) = (p.manifest().manuscript.clone(), p.manifest().research.clone());
    let cast = text(&mut p, ItemKind::Folder, "登場人物", Place::LastIn(research.clone()));
    let mio = text(&mut p, ItemKind::Text, "澪", Place::LastIn(cast.clone()));
    let enemies = text(&mut p, ItemKind::Folder, "敵", Place::LastIn(cast.clone()));
    let boss = text(&mut p, ItemKind::Text, "魔王", Place::LastIn(enemies.clone()));
    let note = text(&mut p, ItemKind::Text, "メモ", Place::LastIn(research.clone()));
    let pages = |p: &Project| [&mio, &enemies, &boss, &note, &cast].map(|id| p.is_name_page(id));
    assert_eq!(pages(&p), [false; 5], "nothing is marked yet");

    mark(&mut p, &cast, true);
    assert_eq!(pages(&p), [true, false, true, false, false], "documents at any depth; never a folder");
    assert!(p.recognises_names(&cast) && p.recognises_names(&enemies) && !p.recognises_names(&research));
    p.set_meta(std::slice::from_ref(&mio), MetaChange::Names(PageNames { off: true, ..PageNames::default() })).unwrap();
    assert!(!p.is_name_page(&mio), "a page switched off");
    p.undo().unwrap().unwrap();
    assert!(p.is_name_page(&mio));

    p.move_to_trash(std::slice::from_ref(&cast)).unwrap();
    assert!(!p.is_name_page(&mio) && !p.recognises_names(&cast), "the trash");
    p.undo().unwrap().unwrap();
    assert!(p.is_name_page(&mio));
    p.move_items(&[cast.clone()], Place::LastIn(ms.clone())).unwrap();
    assert!(!p.is_name_page(&mio) && !p.recognises_names(&cast), "the manuscript");
    p.undo().unwrap().unwrap();
    mark(&mut p, &ms, true);
    let scene = text(&mut p, ItemKind::Text, "第一話", Place::LastIn(ms.clone()));
    assert!(!p.is_name_page(&scene), "a mark on the manuscript does nothing");

    mark(&mut p, &cast, false);
    mark(&mut p, &research, true);
    assert!(p.is_name_page(&mio) && p.is_name_page(&note), "a root's mark reaches its documents");
    mark(&mut p, &research, false);
    mark(&mut p, &note, true);
    let under_note = text(&mut p, ItemKind::Text, "子", Place::LastIn(note.clone()));
    assert!(!p.is_name_page(&under_note), "only roots and folders are marked");
}

#[test]
fn a_names_ruby_switch_is_kept_in_item_toml() {
    let s = "kind = \"text\"\ntitle = \"蒼穹\"\n[names]\nreading = \"そら\"\nruby = true\n\
             aliases = [{ text = \"天\", reading = \"あま\", ruby = true }, { text = \"空\", reading = \"そら\" }]\n";
    let it = Item::from_toml(ItemId::parse("a").unwrap(), s).unwrap();
    let alias = |text: &str, ruby| Alias { text: text.into(), reading: Some(if ruby { "あま" } else { "そら" }.into()), ruby };
    let names = PageNames {
        reading: Some("そら".into()),
        ruby: true,
        aliases: vec![alias("天", true), alias("空", false)],
        ..PageNames::default()
    };
    assert_eq!(it.names, names);
    let out = it.to_toml();
    assert_eq!(Item::from_toml(ItemId::parse("a").unwrap(), &out).unwrap().names, names, "{out}");
    assert_eq!(out.matches("ruby = true").count(), 2, "only the names switched on say so: {out}");

    let mut off = it;
    off.names = PageNames { reading: Some("そら".into()), ..PageNames::default() };
    let out = off.to_toml();
    assert!(!out.contains("ruby"), "a switch left off writes nothing: {out}");
}

#[test]
fn names_and_marks_are_written_tidied_and_undone() {
    let (_dir, mut p) = new_project(Template::Blank);
    let research = p.manifest().research.clone();
    let cast = text(&mut p, ItemKind::Folder, "登場人物", Place::LastIn(research));
    let page = text(&mut p, ItemKind::Text, "駅長", Place::LastIn(cast.clone()));
    p.take_touched_items();
    mark(&mut p, &cast, true);
    assert_eq!(p.take_touched_items(), [cast.clone()]);
    let messy = PageNames {
        reading: Some(" えきちょう ".into()),
        aliases: vec![
            Alias { text: "祖父 ".into(), reading: Some("そふ".into()), ruby: true },
            Alias { text: "祖父".into(), reading: None, ruby: false },
            Alias { text: "".into(), reading: Some("なし".into()), ruby: false },
        ],
        ..PageNames::default()
    };
    let revision = p.revision();
    p.set_meta(std::slice::from_ref(&page), MetaChange::Names(messy)).unwrap();
    assert!(p.revision() > revision);
    assert_eq!(p.take_touched_items(), [page.clone()]);
    let tidy = PageNames {
        reading: Some("えきちょう".into()),
        aliases: vec![Alias { text: "祖父".into(), reading: Some("そふ".into()), ruby: true }],
        ..PageNames::default()
    };
    let q = reopen(&p);
    assert_eq!(q.item(&page).unwrap().names, tidy);
    assert!(q.item(&cast).unwrap().recognise_names);
    drop(q);
    p.undo().unwrap().unwrap();
    assert_eq!(p.item(&page).unwrap().names, PageNames::default());
    p.undo().unwrap().unwrap();
    assert!(!p.item(&cast).unwrap().recognise_names);
    p.redo().unwrap().unwrap();
    p.redo().unwrap().unwrap();
    assert_eq!(reopen(&p).item(&page).unwrap().names, tidy);
    let copies = copy(&mut p, &[cast], |it| format!("{}の写し", it.title)).unwrap();
    let copied = |id: &ItemId| (p.item(id).unwrap().recognise_names, p.item(id).unwrap().names.clone());
    assert_eq!(copies.items.iter().map(copied).collect::<Vec<_>>(), [(true, PageNames::default()), (false, tidy)]);
}

#[test]
fn new_items_are_written() {
    let (dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms));
    assert!(!p.item(&a).unwrap().memory_only);
    p.save_text(&a, notation::read_document("一行目"), vec![]);
    flush(&p);
    assert!(row(&dir, &a).contains("原稿/A.txt"));
    assert_eq!(p.text_path(&a), dir.join("原稿/A.txt"));
    assert!(!dir.join("items").exists());
    assert_eq!(fs::read_to_string(p.text_path(&a)).unwrap(), "一行目\n");
    let body = Project::open_unlocked(&dir, Lang::En).unwrap().body_file(&a).read().unwrap();
    assert_eq!(body.doc.plain_text(), "一行目");
}

#[test]
fn bodies_read_on_any_thread() {
    fn send<T: Send + 'static>() {}
    send::<Project>();
    let (_dir, mut p) = new_project(Template::WebNovel);
    let ep = p.manuscript_documents()[1].clone();
    p.save_text(&ep, notation::read_document("遠く"), vec![]);
    flush(&p);
    let file = p.body_file(&ep);
    let body = std::thread::spawn(move || file.read()).join().unwrap().unwrap();
    assert_eq!(body.doc.plain_text(), "遠く");
    let ms = p.manifest().manuscript.clone();
    let id = text(&mut p, ItemKind::Text, "new", Place::LastIn(ms));
    flush(&p);
    assert_eq!(fs::metadata(p.text_path(&id)).unwrap().len(), 0);
    assert_eq!(p.body_file(&id).read().unwrap().doc.plain_text(), "");
}

#[test]
fn writes_go_through_the_queue() {
    for step in fsx::STEPS {
        if step == fsx::Step::FlushDir {
            continue;
        }
        let (dir, p) = new_project(Template::Blank);
        drop(p);
        let mut p = open_failing(&dir, fsx::FailAt(step));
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

fn body(p: &Project, id: &ItemId) -> String {
    p.body_file(id).read().unwrap().doc.plain_text()
}

fn doc(s: &str) -> Document {
    notation::read_document(s)
}

fn written(p: &mut Project, title: &str, text: &str) -> ItemId {
    let ms = p.manifest().manuscript.clone();
    let id = self::text(p, ItemKind::Text, title, Place::LastIn(ms));
    p.save_text(&id, doc(text), vec![]);
    flush(p);
    id
}

#[test]
fn restoring_a_selection_is_one_tree_step() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ids = ["A", "B", "C"].map(|title| written(&mut p, title, title));
    p.move_to_trash(&ids).unwrap();
    p.restore_from_trash(&ids).unwrap();
    p.undo().unwrap().unwrap();
    assert!(ids.iter().all(|id| p.in_trash(id)));
    p.redo().unwrap().unwrap();
    assert_eq!(titles(&reopen(&p), &p.manifest().manuscript), ["A", "B", "C"]);
}

#[test]
fn split_and_its_undo() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "一\n二\n三");
    let ms = p.manifest().manuscript.clone();
    let o = p.split(&a, &doc("一\n二\n三"), Default::default(), Pos::new(1, 0), "A 2").unwrap();
    let b = o.subject.clone().unwrap();
    assert_eq!(titles(&p, &ms), ["A", "A 2"]);
    assert_eq!(o.texts, [(b.clone(), TextKind::Body, Text::Body(doc("二\n三"))), (a.clone(), TextKind::Body, Text::Body(doc("一")))]);
    assert_eq!(body(&p, &b), "二\n三");
    let q = reopen(&p);
    assert_eq!((body(&q, &a), body(&q, &b)), ("一".into(), "二\n三".into()));
    assert!(q.repairs().is_empty(), "{:?}", q.repairs());
    let snaps = p.snapshots(&a).list();
    assert_eq!(snaps.len(), 1);
    assert_eq!((snaps[0].kind, snaps[0].reason), (SnapshotKind::Auto, Some(Reason::Split)));
    assert_eq!(p.snapshots(&a).read(&snaps[0].id).unwrap().plain_text(), "一\n二\n三");

    let u = p.undo().unwrap().unwrap();
    assert_eq!(u.texts, [(a.clone(), TextKind::Body, Text::Body(doc("一\n二\n三")))]);
    assert!(p.in_trash(&b));
    let q = reopen(&p);
    assert_eq!((body(&q, &a), body(&q, &b)), ("一\n二\n三".into(), "二\n三".into()));
    p.redo().unwrap().unwrap();
    assert_eq!(titles(&p, &ms), ["A", "A 2"]);
    assert_eq!(body(&reopen(&p), &a), "一");
}

#[test]
fn split_preserves_the_export_boundary_and_moves_notes_with_their_words() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "雨。\n海辺にて");
    p.set_meta(std::slice::from_ref(&a), MetaChange::IncludeInExport(false)).unwrap();
    let text = doc("雨。\n海辺にて");
    let mut note = Comment::new(&text, Pos::new(1, 0)..Pos::new(1, 6), comments::Kind::REVISION, "where".into());
    p.save_comments(&a, std::slice::from_ref(&note));
    flush(&p);
    let notes = AnchoredComments::load(vec![note.clone()], &text);
    let b = p.split(&a, &text, notes, Pos::new(1, 0), "B").unwrap().subject.unwrap();
    let q = reopen(&p);
    assert!(!q.item(&b).unwrap().include_in_export);
    assert!(q.comments_file(&a).read_checked().unwrap().is_empty());
    assert_eq!(q.comments_file(&b).read_checked().unwrap()[0].range(), Pos::new(0, 0)..Pos::new(0, 6));
    p.undo().unwrap().unwrap();
    assert_eq!(reopen(&p).comments_file(&a).read_checked().unwrap(), [note.clone()]);
    p.redo().unwrap().unwrap();
    merge(&mut p, &[a.clone(), b.clone()]);
    note.start.para = 2;
    note.end.para = 2;
    assert_eq!(reopen(&p).comments_file(&a).read_checked().unwrap(), [note]);
    p.undo().unwrap().unwrap();
    assert!(reopen(&p).comments_file(&a).read_checked().unwrap().is_empty());
    p.save_text(&b, doc("海辺にて。追伸。"), vec![]);
    flush(&p);
    assert_eq!(p.redo().unwrap(), Err(StoreError::Changed));
    assert!(!p.in_trash(&b));
    assert_eq!(body(&reopen(&p), &b), "海辺にて。追伸。");
}

#[test]
fn a_split_can_be_undone_when_clipping_ties_note_ranges() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "雨の日\n雨の日");
    let text = doc("雨の日\n雨の日");
    let revision = |off| Comment::new(&text, Pos::default()..Pos::new(0, off), comments::Kind::REVISION, "note".into());
    let mut shorter = revision(6);
    let mut longer = revision(9);
    longer.created = shorter.created;
    shorter.id = "z".into();
    longer.id = "a".into();
    let end = Pos::new(0, 9);
    let image = comments::Kind::Illustration(ItemId::generate());
    let notes = [shorter, longer, Comment::new(&text, end..end, image, String::new())];
    p.save_comments(&a, &notes);
    flush(&p);

    let anchored = AnchoredComments::load(notes.to_vec(), &text);
    let b = p.split(&a, &text, anchored, Pos::new(0, 3), "B").unwrap().subject.unwrap();
    let q = reopen(&p);
    let mut moved = q.comments_file(&b).read_checked().unwrap();
    assert!(!comments::reanchor_comments(&mut moved, &doc("の日\n雨の日")));
    assert_eq!(moved[0].start, Pos::new(0, 6), "the picture stays with the split paragraph");
    p.undo().unwrap().unwrap();
    assert_eq!(reopen(&p).comments_file(&a).read_checked().unwrap(), notes);
    p.redo().unwrap().unwrap();
    assert_eq!(reopen(&p).comments_file(&a).read_checked().unwrap()[0].id, "a");
}

#[test]
fn duplicating_a_note_keeps_its_copy_independent_and_retargets_copied_links() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "雨。");
    let b = written(&mut p, "B", "傘。");
    let note = Comment::new(&doc("雨。"), Pos::default()..Pos::new(0, 3), comments::Kind::FORESHADOWING, "雨".into());
    let to = comments::Target::Note { doc: a.clone(), note: note.id.clone() };
    let link = Comment::new(&doc("傘。"), Pos::default()..Pos::new(0, 3), comments::Kind::Link(to), String::new());
    p.save_comments(&a, std::slice::from_ref(&note));
    p.save_comments(&b, &[link]);
    let copies = copy(&mut p, &[a, b], |i| i.title.clone()).unwrap().items;
    let p = reopen(&p);
    let copied = &p.comments_file(&copies[0]).read_checked().unwrap()[0];
    assert_ne!(copied.id, note.id);
    let target = comments::Target::Note { doc: copies[0].clone(), note: copied.id.clone() };
    assert_eq!(p.comments_file(&copies[1]).read_checked().unwrap()[0].target(), Some(&target));
}

#[test]
fn split_undo_cannot_hide_new_writing_and_merge_cannot_publish_excluded_text() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "abcd");
    let b = p.split(&a, &doc("abcd"), Default::default(), Pos::new(0, 2), "B").unwrap().subject.unwrap();
    flush(&p);
    let current = |id: &ItemId, kind: TextKind| (id == &b && kind == TextKind::Body).then(|| Text::Body(doc("cdef")));
    assert_eq!(p.undo_with(&current).unwrap(), Err(StoreError::Changed));
    assert!(!p.in_trash(&b));
    p.set_meta(std::slice::from_ref(&b), MetaChange::IncludeInExport(false)).unwrap();
    assert_eq!(p.merge_plan(std::slice::from_ref(&a)), Err(StoreError::MixedExport));
    assert_eq!(p.merge_plan(&[a, b]), Err(StoreError::MixedExport));
}

#[test]
fn writing_direction_lock_round_trips_without_locking_text() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "一");
    let ids = std::slice::from_ref(&a);
    for lock in [Some(WritingMode::Horizontal), Some(WritingMode::Vertical), None] {
        p.set_meta(ids, MetaChange::ModeLock(lock)).unwrap();
        let q = reopen(&p);
        assert_eq!(q.item(&a).unwrap().mode_lock, lock);
        assert!(!q.is_locked(&a));
    }
}

#[test]
fn a_lock_is_kept_and_refuses_what_would_rewrite_the_text() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "一\n二");
    let b = written(&mut p, "B", "三");
    let ms = p.manifest().manuscript.clone();
    assert_eq!(p.set_meta(std::slice::from_ref(&ms), MetaChange::Locked(true)), Err(StoreError::NotText));
    p.split(&b, &doc("三"), Default::default(), Pos::new(0, 0), "B 2").unwrap();
    p.set_meta(&[a.clone(), b.clone()], MetaChange::Locked(true)).unwrap();
    assert!(p.is_locked(&a) && p.is_locked(&b));
    let q = reopen(&p);
    assert!(q.is_locked(&a), "the lock is written with the item");

    assert_eq!(p.split(&a, &doc("一\n二"), Default::default(), Pos::new(1, 0), "A 2"), Err(StoreError::Locked));
    assert_eq!(p.merge_plan(std::slice::from_ref(&a)), Err(StoreError::Locked));
    let snap = p.take_snapshot(&a, &doc("一\n二"), SnapshotKind::Manual, "s", None);
    let snap = p.snapshots(&a).read(&snap.id).unwrap();
    assert_eq!(p.restore_snapshot(&a, &doc("一\n二"), snap), Err(StoreError::Locked));
    let body_of_a =
        Replacement::new(a.clone(), None, vec![(TextKind::Body, Text::Body(doc("一\n二")), Text::Body(doc("一\n三")))]);
    assert_eq!(replace(&mut p, std::slice::from_ref(&body_of_a)), Err(StoreError::Locked));
    let title_of_a = Replacement::new(a.clone(), Some(("A".into(), "甲".into())), vec![]);
    replace(&mut p, std::slice::from_ref(&title_of_a)).unwrap();
    assert_eq!(titles(&p, &ms)[0], "甲", "the title is not the text");
    assert_eq!(body(&reopen(&p), &a), "一\n二");

    // Undo takes the steps back in order: the rename, then the lock.
    p.undo().unwrap().unwrap();
    p.undo().unwrap().unwrap();
    assert!(!p.is_locked(&a));
    let dup = copy(&mut p, std::slice::from_ref(&a), |it| format!("{} copy", it.title)).unwrap();
    assert!(!p.is_locked(&dup.subject.unwrap()), "a copy is there to be edited");
    p.undo().unwrap().unwrap();

    // A lock that never went on the undo stack, as one written by another
    // program, still keeps an undone split from changing the text.
    p.items.get_mut(&b).unwrap().locked = true;
    assert_eq!(p.undo(), Some(Err(StoreError::Locked)));
    assert_eq!(body(&reopen(&p), &b), "");
}

#[test]
fn undo_checks_texts() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "一二");
    p.split(&a, &doc("一二"), Default::default(), Pos::new(0, 3), "B").unwrap();
    flush(&p);
    let pane = |id: &ItemId, k: TextKind| (*id == a && k == TextKind::Body).then(|| Text::Body(doc("一")));
    p.save_text(&a, doc("一と"), vec![]);
    flush(&p);
    p.undo_with(&pane).unwrap().unwrap();
    assert_eq!(body(&reopen(&p), &a), "一二");
    p.redo().unwrap().unwrap();
    p.save_text(&a, doc("一と"), vec![]);
    flush(&p);
    assert_eq!(p.undo(), Some(Err(StoreError::Changed)));
    assert_eq!(body(&reopen(&p), &a), "一と");
}

#[test]
fn merge_and_its_undo() {
    let (_dir, mut p) = new_project(Template::Blank);
    p.update_manifest(|m| {
        for k in ["k1", "k2"] {
            m.keywords.push(Keyword { id: k.into(), name: k.into(), color: String::new() });
        }
    });
    let a = written(&mut p, "A", "あ");
    let b = written(&mut p, "B", "い");
    let c = written(&mut p, "C", "");
    let d = text(&mut p, ItemKind::Text, "D", Place::LastIn(b.clone()));
    p.set_meta(std::slice::from_ref(&a), MetaChange::AddKeyword("k1".into())).unwrap();
    for key in ["k2".into(), "k1".into()] {
        p.set_meta(std::slice::from_ref(&b), MetaChange::AddKeyword(key)).unwrap();
    }
    p.save_plain(&b, TextKind::Synopsis, "要約");
    flush(&p);
    assert_eq!(p.merge_plan(std::slice::from_ref(&c)), Err(StoreError::NothingToMerge));
    assert_eq!(p.merge_plan(&[a.clone(), d.clone()]), Err(StoreError::NotSiblings));
    assert_eq!(p.merge_plan(std::slice::from_ref(&a)).unwrap(), [a.clone(), b.clone()]);
    let plan = p.merge_plan(&[c.clone(), a.clone(), b.clone()]).unwrap();
    assert_eq!(plan, [a.clone(), b.clone(), c.clone()]);
    p.save_plain(&b, TextKind::Notes, "踊り場");
    flush(&p);
    p.save_plain(&a, TextKind::Notes, "石段");
    merge(&mut p, &plan);
    let ms = p.manifest().manuscript.clone();
    assert_eq!(titles(&p, &ms), ["A"]);
    assert_eq!(titles(&p, &a), ["D"]);
    assert!(p.in_trash(&b) && p.in_trash(&c));
    assert_eq!(p.item(&a).unwrap().keywords, ["k1", "k2"]);
    let q = reopen(&p);
    assert_eq!(body(&q, &a), "あ\n\nい");
    assert_eq!(q.plain_file(&a, TextKind::Synopsis).read().unwrap(), "要約");
    assert_eq!(q.plain_file(&a, TextKind::Notes).read().unwrap(), "石段\n\n踊り場");
    assert_eq!(body(&q, &b), "い", "the absorbed text stays in the trash");
    assert_eq!(p.snapshots(&b).list().len(), 1);

    p.undo().unwrap().unwrap();
    assert_eq!(titles(&p, &ms), ["A", "B", "C"]);
    assert_eq!(titles(&p, &b), ["D"]);
    let q = reopen(&p);
    assert_eq!(body(&q, &a), "あ");
    assert_eq!(q.plain_file(&a, TextKind::Synopsis).read().unwrap(), "");
    assert_eq!(q.plain_file(&a, TextKind::Notes).read().unwrap(), "石段");
    assert!(!q.item_dir(&a).join("synopsis.txt").exists(), "an empty synopsis has no file");
}

#[test]
fn a_merge_joins_the_texts_it_is_given_without_reading_a_file() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "あ");
    let b = written(&mut p, "B", "い");
    p.save_plain(&b, TextKind::Notes, "踊り場");
    flush(&p);
    let plan = p.merge_plan(&[a.clone(), b.clone()]).unwrap();
    let texts = |body, synopsis: &str, notes: &str| DocumentTexts {
        body: doc(body),
        comments: AnchoredComments::default(),
        synopsis: synopsis.into(),
        notes: notes.into(),
    };
    assert!(matches!(p.merge_with(&plan, vec![texts("あ", "", "")]), Err(StoreError::Changed)));
    let given = vec![texts("あ", "", "石段"), texts("い", "二人が会う", "踊り場は六十四段目")];
    p.merge_with(&plan, given).unwrap();
    let q = reopen(&p);
    assert_eq!(q.plain_file(&a, TextKind::Synopsis).read().unwrap(), "二人が会う");
    assert_eq!(q.plain_file(&a, TextKind::Notes).read().unwrap(), "石段\n\n踊り場は六十四段目");
}

#[test]
fn snapshots_restore_and_prune() {
    let (_dir, mut p) = new_project(Template::Blank);
    p.set_snapshot_limit(2);
    let a = written(&mut p, "A", "初稿");
    let manual = p.take_snapshot(&a, &doc("初稿"), SnapshotKind::Manual, "first", None);
    p.save_text(&a, doc("改稿"), vec![]);
    flush(&p);
    let snap = p.snapshots(&a).read(&manual.id).unwrap();
    let o = p.restore_snapshot(&a, &doc("改稿"), snap).unwrap();
    assert_eq!(o.texts, [(a.clone(), TextKind::Body, Text::Body(doc("初稿")))]);
    assert_eq!(body(&reopen(&p), &a), "初稿");
    let list = p.snapshots(&a).list();
    assert_eq!(list.len(), 2);
    assert_eq!((list[0].reason, list[0].kind), (Some(Reason::Restore), SnapshotKind::Auto));
    assert_eq!(p.snapshots(&a).read(&list[0].id).unwrap().plain_text(), "改稿");
    p.undo().unwrap().unwrap();
    assert_eq!(body(&reopen(&p), &a), "改稿");
    for i in 0..3 {
        p.take_snapshot(&a, &doc(&i.to_string()), SnapshotKind::Auto, "", Some(Reason::Replace));
    }
    flush(&p);
    let list = p.snapshots(&a).list();
    let auto = list.iter().filter(|s| s.kind == SnapshotKind::Auto);
    let kept: Vec<String> = auto.map(|s| p.snapshots(&a).read(&s.id).unwrap().plain_text()).collect();
    assert_eq!(kept, ["2", "1"], "the oldest automatic snapshots go first");
    assert!(list.iter().any(|s| s.id == manual.id));
    p.delete_snapshot(&a, &manual.id);
    flush(&p);
    assert!(!p.snapshots(&a).list().iter().any(|s| s.id == manual.id));
}

#[test]
fn a_snapshot_reads_before_it_is_written() {
    let (dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "初稿");
    drop(p);
    let p = open_failing(&dir, fsx::FailAt(fsx::Step::CreateTemp));
    let snap = p.take_snapshot(&a, &doc("初稿"), SnapshotKind::Manual, "", None);
    assert!(p.queue().flush(Duration::from_secs(5)).is_err());
    assert!(!p.snapshots(&a).body_path(&snap.id).exists());
    assert_eq!(p.snapshots(&a).read(&snap.id).unwrap().plain_text(), "初稿");
    p.queue().discard_failing();
}

#[test]
fn daily_snapshot_is_found_for_its_day() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "初稿");
    let today = crate::timestamp::Timestamp::now().local_date();
    p.take_snapshot(&a, &doc("初稿"), SnapshotKind::Auto, "", Some(Reason::Replace));
    flush(&p);
    assert!(!p.snapshots(&a).has_daily_on(today));
    p.take_snapshot(&a, &doc("初稿"), SnapshotKind::Auto, "", Some(Reason::Daily));
    flush(&p);
    assert!(p.snapshots(&a).has_daily_on(today));
    assert!(!p.snapshots(&a).has_daily_on(today.previous_day().unwrap()));
}

#[test]
fn a_file_of_another_encoding_is_read_and_kept_when_rewritten() {
    use crate::search::{Field, Matcher, Query, TextSource};

    let sjis = |s: &str| encoding_rs::SHIFT_JIS.encode(s).0.into_owned();
    let (_dir, mut p) = new_project(Template::Blank);
    let originals = p.root().join(".ruqoku/originals");
    let a = written(&mut p, "猫", "一");
    fs::write(p.text_path(&a), sjis("｜猫《ねこ》が鳴く\r\n犬\r\n")).unwrap();
    let read = opened(&p, &a);
    assert!(read.invalid_utf8);
    assert_eq!(read.doc, doc("｜猫《ねこ》が鳴く\n犬"));
    let found = |p: &Project, what: &str| {
        let m = Matcher::new(&Query::new(what)).unwrap();
        TextSource::new(p, &a, &[Field::Text], || None)
            .unwrap()
            .search_limited(&m, &[Field::Text], &PageTextCache::new(|_| None), usize::MAX)
            .0
            .hits
            .len()
    };
    assert_eq!([found(&p, "猫が"), found(&p, "犬"), found(&p, "鳥")], [1, 1, 0]);
    flush(&p);
    assert!(!originals.exists(), "reading keeps nothing");

    p.save_text(&a, read.doc, vec![]);
    flush(&p);
    assert_eq!(fs::read_to_string(p.text_path(&a)).unwrap(), "｜猫《ねこ》が鳴く\n犬\n");
    let kept = |name: &str| fs::read(originals.join(name)).unwrap();
    assert_eq!(kept("猫.txt"), sjis("｜猫《ねこ》が鳴く\r\n犬\r\n"));
    p.save_text(&a, doc("犬"), vec![]);
    flush(&p);
    assert_eq!(fs::read_dir(&originals).unwrap().count(), 1, "a file in UTF-8 is not kept");

    // Another program's version given up for the writer's own, and the same
    // bytes a second time.
    for _ in 0..2 {
        p.save_text(&a, doc("こちら"), vec![]);
        fs::write(p.text_path(&a), sjis("あちら")).unwrap();
        flush(&p);
        assert_eq!(p.queue().conflicts(), [p.text_path(&a)]);
        p.resolve_conflict(&p.text_path(&a), true, None).unwrap();
        flush(&p);
        assert_eq!(fs::read_to_string(p.text_path(&a)).unwrap(), "こちら\n");
    }
    let snapshots = p.snapshots(&a);
    assert_eq!(snapshots.read(&snapshots.list()[0].id).unwrap(), doc("あちら"));
    assert_eq!(kept("猫 (2).txt"), sjis("あちら"));
    assert_eq!(fs::read_dir(&originals).unwrap().count(), 2);
}

#[test]
fn a_file_of_another_encoding_is_not_replaced_when_it_cannot_be_kept() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "一");
    let sjis = encoding_rs::SHIFT_JIS.encode("猫が鳴く").0.into_owned();
    fs::write(p.text_path(&a), &sjis).unwrap();
    let read = opened(&p, &a);
    let originals = p.root().join(".ruqoku/originals");
    fs::write(&originals, "in the way").unwrap();
    p.save_text(&a, read.doc, vec![]);
    assert!(p.queue().flush(Duration::from_millis(500)).is_err());
    assert_eq!(fs::read(p.text_path(&a)).unwrap(), sjis);
    fs::remove_file(&originals).unwrap();
    flush(&p);
    assert_eq!(fs::read_to_string(p.text_path(&a)).unwrap(), "猫が鳴く\n");
    assert_eq!(fs::read(originals.join("A.txt")).unwrap(), sjis);
}

/// The inspector edits notes whatever encoding they were in, and so may a
/// command: what they were is kept either way.
#[test]
fn notes_of_another_encoding_are_read_and_kept_when_rewritten() {
    let sjis = |s: &str| encoding_rs::SHIFT_JIS.encode(s).0.into_owned();
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "");
    let path = p.content_path(&a, TextKind::Notes);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, sjis("猫のメモ\r\n")).unwrap();
    let read = p.plain_file(&a, TextKind::Notes).read().unwrap();
    assert_eq!(read, "猫のメモ\n");
    p.save_plain(&a, TextKind::Notes, "猫のメモ、続き");
    flush(&p);
    assert_eq!(fs::read_to_string(&path).unwrap(), "猫のメモ、続き");
    let kept = |p: &Project, name: &str| fs::read(p.root().join(".ruqoku/originals").join(name)).unwrap();
    assert_eq!(kept(&p, "notes.txt"), sjis("猫のメモ\r\n"));

    // Changed again outside, they come back through a rescan and a command.
    fs::write(&path, sjis("犬のメモ")).unwrap();
    let r = p.scanner().scan(&batch(std::slice::from_ref(&path)));
    let r = p.apply_scan(r);
    assert_eq!(r.texts[0].text, Text::Plain("犬のメモ".into()));
    p.take_reload(&r.texts[0]);
    let after = Text::Plain("鳥のメモ".into());
    let texts = vec![(TextKind::Notes, r.texts[0].text.clone(), after)];
    replace(&mut p, &[Replacement::new(a.clone(), None, texts)]).unwrap();
    flush(&p);
    assert_eq!(fs::read_to_string(&path).unwrap(), "鳥のメモ");
    assert_eq!(kept(&p, "notes (2).txt"), sjis("犬のメモ"));
}

/// A body in another encoding is read-only until the writer has it rewritten,
/// so no command may do that on the way.
#[test]
fn a_file_of_another_encoding_refuses_what_would_rewrite_it() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "一");
    let b = written(&mut p, "B", "二");
    let sjis = encoding_rs::SHIFT_JIS.encode("abc猫が鳴く\r\n犬\r\n").0.into_owned();
    fs::write(p.text_path(&a), &sjis).unwrap();
    let read = opened(&p, &a);
    assert!(read.invalid_utf8 && p.is_not_utf8(&a) && !p.is_not_utf8(&b));
    let refused = Err(StoreError::NotUtf8);

    assert_eq!(p.split(&a, &read.doc, Default::default(), Pos::new(1, 0), "A 2"), refused);
    assert_eq!(p.restore_snapshot(&a, &read.doc, doc("一")), refused);
    assert_eq!(p.merge_plan(&[a.clone(), b.clone()]), Err(StoreError::NotUtf8));
    let body_of_a =
        Replacement::new(a.clone(), None, vec![(TextKind::Body, Text::Body(read.doc.clone()), Text::Body(doc("xyz")))]);
    assert_eq!(replace(&mut p, std::slice::from_ref(&body_of_a)), refused);
    assert!(p.snapshots(&a).list().is_empty());

    // The refusal follows the file when the title renames it.
    let title_of_a = Replacement::new(a.clone(), Some(("A".into(), "甲".into())), vec![]);
    replace(&mut p, std::slice::from_ref(&title_of_a)).unwrap();
    assert_eq!(replace(&mut p, std::slice::from_ref(&body_of_a)), refused);
    flush(&p);
    assert_eq!(replace(&mut p, std::slice::from_ref(&body_of_a)), refused);
    assert_eq!(fs::read(p.text_path(&a)).unwrap(), sjis, "not a byte was lost");

    // Once converted, or rewritten by the writer, the document is as any other.
    fs::write(p.text_path(&a), "abc猫\n").unwrap();
    let read = opened(&p, &a);
    p.split(&a, &read.doc, Default::default(), Pos::new(0, 3), "A 2").unwrap();
    fs::write(p.text_path(&b), &sjis).unwrap();
    let read = opened(&p, &b);
    assert_eq!(p.split(&b, &read.doc, Default::default(), Pos::new(1, 0), "B 2"), refused);
    p.save_text(&b, read.doc.clone(), vec![]);
    p.split(&b, &read.doc, Default::default(), Pos::new(1, 0), "B 2").unwrap();
}

/// The preview of a replace can stay open while a sync tool writes. What it
/// shows is then not what is there, and there would be no copy of the newer
/// text.
#[test]
fn replace_in_project_leaves_what_changed_since_the_preview() {
    let (_dir, mut p) = new_project(Template::Blank);
    let part =
        |id: &ItemId, kind, seen: Text, after: Text| Replacement::new(id.clone(), None, vec![(kind, seen, after)]);
    let ids: Vec<ItemId> = ["A", "B", "C", "D"].map(|title| written(&mut p, title, "猫")).into();
    p.save_plain(&ids[1], TextKind::Notes, "猫");
    flush(&p);
    let (cat, dog) = (Text::Body(doc("猫")), Text::Body(doc("犬")));
    let items = [
        part(&ids[0], TextKind::Body, cat.clone(), dog.clone()),
        part(&ids[1], TextKind::Notes, Text::Plain("猫".into()), Text::Plain("犬".into())),
        Replacement::new(ids[2].clone(), Some(("C".into(), "C2".into())), vec![]),
        part(&ids[3], TextKind::Body, cat.clone(), dog.clone()),
    ];
    fs::write(p.text_path(&ids[0]), "猫\n別の端末で書いた\n").unwrap();
    // The word count of a closed document reads the new text on its own.
    p.body_file(&ids[0]).read().unwrap();
    fs::write(p.content_path(&ids[1], TextKind::Notes), "猫、別の端末で").unwrap();
    p.rename(&ids[2], "C3").unwrap();

    let o = replace(&mut p, &items).unwrap();
    assert_eq!(o.items, [ids[3].clone()]);
    flush(&p);
    assert!(p.queue().conflicts().is_empty());
    assert_eq!(fs::read_to_string(p.text_path(&ids[0])).unwrap(), "猫\n別の端末で書いた\n");
    assert_eq!(fs::read_to_string(p.content_path(&ids[1], TextKind::Notes)).unwrap(), "猫、別の端末で");
    assert_eq!(p.item(&ids[2]).unwrap().title, "C3");
    assert_eq!(body(&p, &ids[3]), "犬");

    // With nothing left to do there is no step to undo.
    let step = p.next_undo();
    assert_eq!(replace(&mut p, &items), Ok(Outcome::default()));
    assert_eq!(p.next_undo(), step);
    // A document open in a pane is compared as it is there.
    let open = |id: &ItemId, _: TextKind| (*id == ids[3]).then(|| cat.clone());
    assert_eq!(p.replace_in_project(&items[3..], &open).unwrap().items, [ids[3].clone()]);
}

fn replace_both_words(id: &ItemId, with: &str) -> Replacement {
    use crate::search::{Field, ItemText, Matcher, Query};
    let text = ItemText {
        id: id.clone(),
        body: Some(doc("猫と猫")),
        title: String::new(),
        keywords: vec![],
        synopsis: String::new(),
        notes: String::new(),
    };
    let m = Matcher::new(&Query::literal("猫")).unwrap();
    let (item, count) = text.replacement(&m, &[Field::Text], with).unwrap();
    assert_eq!(count, 2);
    item
}

#[test]
fn replace_in_project_moves_notes_and_pictures_on_closed_documents_and_undo_restores_them() {
    use comments::Kind;
    for (with, at, quote) in [("子犬", Pos::new(0, 9), "子犬"), ("白い\\n犬", Pos::new(1, 6), "白い 犬")] {
        let (_dir, mut p) = new_project(Template::Blank);
        let id = written(&mut p, "A", "猫と猫");
        let d = doc("猫と猫");
        let notes = [
            Comment::new(&d, Pos::new(0, 6)..d.end(), Kind::FORESHADOWING, "二匹目".into()),
            Comment::new(&d, d.end()..d.end(), Kind::Illustration(ItemId::generate()), "絵".into()),
        ];
        p.save_comments(&id, &notes);
        flush(&p);
        let changed = replace(&mut p, &[replace_both_words(&id, with)]).unwrap();
        let after = &changed.comments[0].1;
        let end = opened(&p, &id).doc.end();
        assert_eq!(after[0].range(), at..end);
        assert_eq!(after[0].quote, quote);
        assert_eq!(after[1].range(), end..end);
        assert_eq!(reopen(&p).comments_file(&id).read_checked().unwrap(), *after);
        p.undo().unwrap().unwrap();
        assert_eq!(reopen(&p).comments_file(&id).read_checked().unwrap(), notes);
        p.redo().unwrap().unwrap();
        assert_eq!(reopen(&p).comments_file(&id).read_checked().unwrap(), *after);
        let mut edited = after.clone();
        edited[0].body = "直した".into();
        p.save_comments(&id, &edited);
        assert_eq!(p.undo().unwrap(), Err(StoreError::Changed));
        assert_eq!(reopen(&p).comments_file(&id).read_checked().unwrap(), edited);
    }
}

#[test]
fn replace_in_project_leaves_unseen_and_damaged_notes_with_their_text() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "猫と猫");
    let d = doc("猫と猫");
    let mut note = Comment::new(&d, d.start()..d.end(), comments::Kind::REVISION, "前".into());
    p.save_comments(&a, std::slice::from_ref(&note));
    flush(&p);
    let path = p.item_dir(&a).join(COMMENTS_FILE);
    note.body = "後".into();
    for (outside, unreadable) in [(comments::to_toml(&[note]), 0), ("[[partial".into(), 1)] {
        fs::write(&path, &outside).unwrap();
        let outcome = replace(&mut p, &[replace_both_words(&a, "子犬")]).unwrap();
        assert!(outcome.items.is_empty());
        assert_eq!(outcome.unreadable_comments, unreadable);
        flush(&p);
        assert_eq!(fs::read_to_string(&path).unwrap(), outside);
        assert_eq!(body(&p, &a), "猫と猫");
        assert!(p.snapshots(&a).list().is_empty());
    }
}

#[test]
fn replace_in_project_and_its_undo() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "猫の章", "猫が鳴く");
    let b = written(&mut p, "B", "犬");
    p.save_plain(&b, TextKind::Notes, "猫");
    flush(&p);
    let ms = p.manifest().manuscript.clone();
    let title = p.item(&ms).unwrap().title.clone();
    let refused = [Replacement::new(ms.clone(), Some((title, "x".into())), vec![])];
    assert_eq!(replace(&mut p, &refused), Err(StoreError::FixedRoot));
    let items = [
        Replacement::new(
            a.clone(),
            Some(("猫の章".into(), "犬の章".into())),
            vec![(TextKind::Body, Text::Body(doc("猫が鳴く")), Text::Body(doc("犬が鳴く")))],
        ),
        Replacement::new(b.clone(), None, vec![(TextKind::Notes, Text::Plain("猫".into()), Text::Plain("犬".into()))]),
    ];
    let o = replace(&mut p, &items).unwrap();
    assert_eq!(o.items, [a.clone(), b.clone()]);
    assert_eq!(titles(&p, &ms), ["犬の章", "B"]);
    let q = reopen(&p);
    assert_eq!(body(&q, &a), "犬が鳴く");
    assert_eq!(q.plain_file(&b, TextKind::Notes).read().unwrap(), "犬");
    let snaps = p.snapshots(&a).list();
    assert_eq!(snaps.len(), 1);
    assert_eq!((snaps[0].kind, snaps[0].reason), (SnapshotKind::Auto, Some(Reason::Replace)));
    assert_eq!(snaps[0].title, "猫の章", "named as the document was");
    assert_eq!(p.snapshots(&a).read(&snaps[0].id).unwrap().plain_text(), "猫が鳴く");
    assert!(p.snapshots(&b).list().is_empty(), "notes are not snapshotted");

    p.undo().unwrap().unwrap();
    assert_eq!(titles(&p, &ms), ["猫の章", "B"]);
    let q = reopen(&p);
    assert_eq!(body(&q, &a), "猫が鳴く");
    assert_eq!(q.plain_file(&b, TextKind::Notes).read().unwrap(), "猫");
    p.redo().unwrap().unwrap();
    assert_eq!(body(&reopen(&p), &a), "犬が鳴く");
}

#[test]
fn synopsis_and_notes() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "");
    p.save_plain(&a, TextKind::Notes, "メモ\r\n二行目");
    let q = reopen(&p);
    assert_eq!(q.plain_file(&a, TextKind::Notes).read().unwrap(), "メモ\n二行目");
    p.save_plain(&a, TextKind::Notes, "");
    flush(&p);
    assert!(!p.item_dir(&a).join("notes.txt").exists());
}

#[test]
fn invalid_utf8_in_a_note_is_not_an_edit_to_accept_or_write_back() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "雨だ。");
    let doc = doc("雨だ。");
    let note = Comment::new(&doc, doc.start()..doc.end(), comments::Kind::REVISION, "x".into());
    p.save_comments(&a, &[note]);
    flush(&p);
    let path = p.item_dir(&a).join(COMMENTS_FILE);
    let mut damaged = fs::read(&path).unwrap();
    let at = damaged.iter().position(|b| *b == b'x').unwrap();
    damaged[at] = 0xff;
    fs::write(&path, &damaged).unwrap();
    let scan = rescan(std::slice::from_ref(&path), &mut p);
    assert!(scan.comments.is_empty());
    assert!(scan.comments_damaged);
    assert!(p.comments_file(&a).check_for_export().is_err());
    assert!(matches!(p.comments_file(&a).read_checked(), Err(ReadError::MalformedComments)));
    assert_eq!(fs::read(path).unwrap(), damaged);
}

#[test]
fn unreadable_revision_notes_are_not_saved_over_unasked() {
    use crate::comments::{Comment, Kind};
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "あいうえお");
    fs::create_dir_all(p.item_dir(&a)).unwrap();
    let path = p.item_dir(&a).join(COMMENTS_FILE);
    let broken = "[[comments]]\nid = \"01\"\nstart_para = \"one\"\n";
    fs::write(&path, broken).unwrap();
    let file = p.comments_file(&a);
    assert!(file.read().unwrap().is_empty());
    assert!(matches!(file.read_checked(), Err(ReadError::MalformedComments)));
    let range = Pos::new(0, 0)..Pos::new(0, "あい".len());
    let note = Comment::new(&doc("あいうえお"), range, Kind::REVISION, "見直す".into());
    p.save_comments(&a, std::slice::from_ref(&note));
    assert!(matches!(file.read_checked(), Err(ReadError::MalformedComments)), "even while the save is pending");
    flush(&p);
    assert_eq!(p.queue().conflicts(), [path.clone()]);
    assert_eq!(file.read().unwrap(), [note], "a reopened editor sees the held notes");
    assert!(matches!(file.read_checked(), Err(ReadError::MalformedComments)), "a book cannot use them yet");
    assert_eq!(fs::read_to_string(&path).unwrap(), broken);
    assert!(matches!(p.resolve_conflict(&path, false, None), Err(ConflictError::CannotLoad)));
    assert_eq!(p.queue().conflicts(), [path.clone()]);
    assert!(file.check_for_export().is_err(), "Use theirs did not repair the file");
    fs::remove_file(&path).unwrap();
    p.resolve_conflict(&path, false, None).unwrap();
    let reload = rescan(&[path], &mut p);
    assert_eq!(reload.comments.len(), 1, "deletion of a damaged file is a change");
    p.take_comments_reload(&reload.comments[0]);
    file.check_for_export().unwrap();
}

#[test]
fn unchanged_metadata_does_not_try_to_save_the_index() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "first");
    flush(&p);
    let path = p.root().join(MANIFEST);
    let mut outside = fs::read_to_string(&path).unwrap();
    outside.push_str("\n# edit elsewhere\n");
    fs::write(&path, &outside).unwrap();
    p.set_meta(&[a], MetaChange::Title("A".into())).unwrap();
    flush(&p);
    assert!(p.queue().conflicts().is_empty());
    assert_eq!(fs::read_to_string(&path).unwrap(), outside);
}

#[test]
fn use_theirs_reloads_a_reverted_index_but_keeps_our_work_if_it_cannot_load() {
    let (_dir, mut p) = new_project(Template::Blank);
    let path = p.root().join(MANIFEST);
    let original = fs::read(&path).unwrap();
    let title = p.manifest().title.clone();
    fs::write(&path, "title = ").unwrap();
    p.update_manifest(|m| m.title = "unsaved".into());
    let _ = p.queue().flush(Duration::from_secs(5));
    assert!(matches!(p.resolve_conflict(&path, false, None), Err(ConflictError::CannotLoad)));
    assert_eq!(p.queue().conflicts(), [path.clone()]);
    fs::write(&path, &original).unwrap();
    let mine = p.queue().pending_bytes(&path).unwrap();
    p.resolve_conflict(&path, false, None).unwrap();
    assert_eq!(fs::read(p.root().join(originals::DIR).join("project.txt")).unwrap(), mine);
    assert!(rescan(&[path], &mut p).tree);
    assert_eq!(p.manifest().title, title);
}

#[test]
fn external_change_is_not_overwritten() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "mine");
    body(&p, &a);
    fs::write(p.text_path(&a), "theirs, longer\n").unwrap();
    p.save_text(&a, doc("mine again"), vec![]);
    flush(&p);
    assert_eq!(p.queue().conflicts(), [p.text_path(&a)]);
    assert_eq!(fs::read_to_string(p.text_path(&a)).unwrap(), "theirs, longer\n");
    let settled =
        |text| Some(Settled { id: a.clone(), kind: TextKind::Body, text: Text::Body(doc(text)), invalid_utf8: false });
    assert_eq!(p.resolve_conflict(&p.text_path(&a), true, None).unwrap(), settled("mine again"));
    flush(&p);
    assert_eq!(fs::read_to_string(p.text_path(&a)).unwrap(), "mine again\n");
    let s = p.snapshots(&a).list();
    assert_eq!(s[0].reason, Some(Reason::Conflict));
    assert_eq!(p.snapshots(&a).read(&s[0].id).unwrap().plain_text(), "theirs, longer", "their version is kept");
    fs::write(p.text_path(&a), "theirs again\n").unwrap();
    p.save_text(&a, doc("mine 3"), vec![]);
    flush(&p);
    assert_eq!(p.resolve_conflict(&p.text_path(&a), false, None).unwrap(), settled("theirs again"));
    flush(&p);
    assert_eq!(p.snapshots(&a).read(&p.snapshots(&a).list()[0].id).unwrap().plain_text(), "mine 3");
    p.save_text(&a, doc("after"), vec![]);
    flush(&p);
    assert_eq!(fs::read_to_string(p.text_path(&a)).unwrap(), "after\n");
}

fn swap_keeping_time(path: &Path, bytes: &[u8]) {
    let before = fs::metadata(path).unwrap();
    assert_eq!(before.len(), bytes.len() as u64, "the same size");
    fs::write(path, bytes).unwrap();
    fs::File::options().write(true).open(path).unwrap().set_modified(before.modified().unwrap()).unwrap();
}

#[test]
fn a_change_that_leaves_the_size_and_the_time_is_still_a_change() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "mine");
    flush(&p);
    let path = p.text_path(&a);
    swap_keeping_time(&path, "them\n".as_bytes());
    p.save_text(&a, doc("mine, longer"), vec![]);
    flush(&p);
    assert_eq!(p.queue().conflicts(), std::slice::from_ref(&path));
    assert_eq!(fs::read_to_string(&path).unwrap(), "them\n");
    p.resolve_conflict(&p.text_path(&a), false, None).unwrap();

    swap_keeping_time(&path, "back\n".as_bytes());
    let r = rescan(std::slice::from_ref(&path), &mut p);
    assert_eq!(r.texts[0].text, Text::Body(doc("back")), "word of a file is enough to read it");
}

#[test]
fn reading_a_document_in_the_background_is_not_seeing_it() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "最初");
    flush(&p);
    let path = p.text_path(&a);
    let (_, first) = p.body_file(&a).read_version().unwrap();
    fs::write(&path, "届いた原稿\n").unwrap();
    let (body, second) = p.body_file(&a).read_version().unwrap();
    assert_eq!(body.doc, doc("届いた原稿"));
    p.save_text(&a, doc("最初。"), vec![]);
    flush(&p);
    assert_eq!(p.queue().conflicts(), std::slice::from_ref(&path), "the views still held the first");
    p.resolve_conflict(&p.text_path(&a), false, None).unwrap();

    assert_eq!(p.queue().accept(&first), Accepted::Stale);
    assert_eq!(p.queue().accept(&second), Accepted::Known);

    fs::write(&path, "三つ目の原稿\n").unwrap();
    let (_, third) = p.body_file(&a).read_version().unwrap();
    assert_eq!(p.queue().fingerprints().take_changed(), HashSet::from([path.clone()]), "a rescan is to tell the views");
    assert_eq!(p.queue().accept(&third), Accepted::New);
    assert_eq!(p.queue().accept(&third), Accepted::Known);
    p.save_text(&a, doc("三つ目に足した"), vec![]);
    assert_eq!(p.queue().accept(&third), Accepted::Stale, "Ruqoku is about to write something else");
    let (_, queued) = p.body_file(&a).read_version().unwrap();
    assert_eq!(p.queue().accept(&queued), Accepted::Known);
    flush(&p);
    assert!(p.queue().conflicts().is_empty());
    assert_eq!(p.queue().accept(&queued), Accepted::Known, "written since");
    p.save_text(&a, doc("四つ目"), vec![]);
    flush(&p);
    assert_eq!(p.queue().accept(&queued), Accepted::Stale);
}

#[test]
fn a_change_the_scan_could_not_hand_over_is_looked_at_again() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "最初");
    flush(&p);
    let path = p.text_path(&a);
    fs::write(&path, "二つ目の版\n").unwrap();
    let (_, second) = p.body_file(&a).read_version().unwrap();
    let paths = [path.clone()];
    let scanner = p.scanner();
    fs::write(&path, "三つ目の版です\n").unwrap();
    let scan = scanner.scan(&batch(&paths));
    p.queue().accept(&second);
    p.queue().fingerprints().take_changed();
    assert!(p.apply_scan(scan).texts.is_empty(), "something was taken since the scan began");
    let again: Vec<PathBuf> = p.queue().fingerprints().take_changed().into_iter().collect();
    assert_eq!(again, paths);
    let r = rescan(&again, &mut p);
    assert_eq!(r.texts[0].text, Text::Body(doc("三つ目の版です")));
}

#[test]
fn a_command_goes_by_the_file_it_was_checked_against() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "猫");
    flush(&p);
    let path = p.text_path(&a);
    let dog = |seen: &str| {
        Replacement::new(a.clone(), None, vec![(TextKind::Body, Text::Body(doc(seen)), Text::Body(doc("犬")))])
    };
    fs::write(&path, "猫が二匹\n").unwrap();
    assert!(replace(&mut p, &[dog("猫")]).unwrap().items.is_empty(), "it is another text by now");
    assert_eq!(replace(&mut p, &[dog("猫が二匹")]).unwrap().items, std::slice::from_ref(&a));
    flush(&p);
    assert!(p.queue().conflicts().is_empty());
    assert_eq!(fs::read_to_string(&path).unwrap(), "犬\n");
    p.undo().unwrap().unwrap();
    flush(&p);
    assert_eq!(fs::read_to_string(&path).unwrap(), "猫が二匹\n");
}

#[test]
fn taking_their_version_keeps_its_encoding() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "mine");
    flush(&p);
    let path = p.text_path(&a);
    let sjis = encoding_rs::SHIFT_JIS.encode("アbc").0.into_owned();
    let utf16: Vec<u8> = "\u{feff}アbc".encode_utf16().flat_map(u16::to_le_bytes).collect();
    for theirs in [sjis, utf16] {
        fs::write(&path, &theirs).unwrap();
        p.save_text(&a, doc("mine again"), vec![]);
        flush(&p);
        assert_eq!(p.queue().conflicts(), std::slice::from_ref(&path));
        assert_eq!(decode_text(TextKind::Body, theirs.clone()), "アbc", "as the comparison shows it");
        let settled = p.resolve_conflict(&p.text_path(&a), false, None).unwrap();
        assert_eq!(
            settled,
            Some(Settled { id: a.clone(), kind: TextKind::Body, text: Text::Body(doc("アbc")), invalid_utf8: true })
        );
        assert_eq!(p.can_rewrite(&a), Err(StoreError::NotUtf8));
        flush(&p);
        assert_eq!(fs::read(&path).unwrap(), theirs, "nothing is converted unasked");
        p.save_text(&a, doc("アbc"), vec![]);
        flush(&p);
        assert_eq!(fs::read_to_string(&path).unwrap(), "アbc\n");
    }
}

#[test]
fn a_search_reads_a_file_that_changed_its_encoding_behind_its_back() {
    use crate::search::{Field, Matcher, Query, TextSource};

    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "word");
    flush(&p);
    let path = p.text_path(&a);
    let hits = |p: &Project, query: &str| {
        let m = Matcher::new(&Query::literal(query)).unwrap();
        let source = TextSource::new(p, &a, &[Field::Text], || None).unwrap();
        let (r, failed) = source.search_limited(&m, &[Field::Text], &PageTextCache::new(|_| None), usize::MAX);
        assert!(!failed);
        r.hits.len()
    };
    assert_eq!((hits(&p, "word"), hits(&p, "abc")), (1, 0));
    swap_keeping_time(&path, b"\x83\x41bc\n");
    for query in ["abc", "word", "Abc"] {
        assert_eq!(hits(&p, query), 0, "{query}");
    }
    for query in ["ア", "bc", "アbc"] {
        assert_eq!(hits(&p, query), 1, "{query}");
    }
}

/// A search, the Cards or a collection rule reads notes that the inspector may
/// still show as they were. That must not pass for the writer having seen them.
#[test]
fn a_look_at_changed_notes_does_not_let_them_be_overwritten() {
    use crate::search::{Field, TextSource};

    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "");
    let path = p.content_path(&a, TextKind::Notes);
    let look = |p: &Project| TextSource::new(p, &a, &[Field::Notes], || None).unwrap().read().0.notes;
    p.save_plain(&a, TextKind::Notes, "最初");
    flush(&p);
    fs::write(&path, "同期で届いたメモ").unwrap();
    assert_eq!(look(&p), "同期で届いたメモ", "the search finds what is there now");
    p.save_plain(&a, TextKind::Notes, "最初。");
    flush(&p);
    assert_eq!(p.queue().conflicts(), std::slice::from_ref(&path));
    assert_eq!(fs::read_to_string(&path).unwrap(), "同期で届いたメモ");
    p.resolve_conflict(&path, false, None).unwrap();
    assert_eq!(fs::read_to_string(p.root().join(originals::DIR).join("notes.txt")).unwrap(), "最初。");

    // Without an edit in between, the look sends a rescan to the file, even
    // when no event told of the change.
    fs::write(&path, "また届いたメモ").unwrap();
    look(&p);
    let changed: Vec<PathBuf> = p.queue().fingerprints().take_changed().into_iter().collect();
    assert_eq!(changed, std::slice::from_ref(&path));
    let r = rescan(&changed, &mut p);
    assert_eq!(r.texts[0].text, Text::Plain("また届いたメモ".into()));
    p.take_reload(&r.texts[0]);
    look(&p);
    assert!(p.queue().fingerprints().take_changed().is_empty());
    p.save_plain(&a, TextKind::Notes, "また届いたメモ、読んだ");
    flush(&p);
    assert!(p.queue().conflicts().is_empty());

    // A file that came where there was none is a change too.
    let synopsis = p.content_path(&a, TextKind::Synopsis);
    assert_eq!(p.plain_file(&a, TextKind::Synopsis).read().unwrap(), "");
    fs::write(&synopsis, "届いたあらすじ").unwrap();
    p.plain_file(&a, TextKind::Synopsis).read().unwrap();
    p.save_plain(&a, TextKind::Synopsis, "書いたあらすじ");
    flush(&p);
    assert_eq!(p.queue().conflicts(), [synopsis]);
}

#[test]
fn a_choice_applies_only_to_the_versions_compared() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "old");
    let path = p.content_path(&a, TextKind::Synopsis);
    p.save_plain(&a, TextKind::Synopsis, "base");
    flush(&p);
    fs::write(&path, "them").unwrap();
    p.save_plain(&a, TextKind::Synopsis, "mine");
    flush(&p);
    let compare = || ConflictVersion::read(p.root(), &path, p.queue().pending(&path).unwrap()).unwrap();
    let (shown, versions) = compare();
    assert_eq!(versions, [b"mine".to_vec(), b"them".to_vec()]);
    swap_keeping_time(&path, b"next");
    for keep in [true, false] {
        assert!(matches!(p.resolve_conflict(&path, keep, Some(&shown)), Err(ConflictError::Changed)));
    }
    let (shown, _) = compare();
    p.save_plain(&a, TextKind::Synopsis, "later");
    assert!(matches!(p.resolve_conflict(&path, false, Some(&shown)), Err(ConflictError::Changed)));
    let originals = p.root().join(originals::DIR);
    assert!(!originals.exists());
    let (shown, _) = compare();
    fs::write(&originals, "not a directory").unwrap();
    assert!(matches!(p.resolve_conflict(&path, true, Some(&shown)), Err(ConflictError::Read(_))));
    assert_eq!(p.queue().conflicts(), std::slice::from_ref(&path));
    assert_eq!(fs::read_to_string(&path).unwrap(), "next");
    fs::remove_file(&originals).unwrap();
    p.resolve_conflict(&path, true, Some(&shown)).unwrap();
    flush(&p);
    assert_eq!(fs::read_to_string(&path).unwrap(), "later");
    assert_eq!(fs::read_to_string(originals.join("synopsis.txt")).unwrap(), "next");
}

#[test]
fn unreadable_external_text_cannot_be_replaced_with_an_empty_snapshot() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "old");
    let path = p.text_path(&a);
    fs::write(&path, "outside\n").unwrap();
    p.save_text(&a, doc("mine"), vec![]);
    flush(&p);
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    for mine in [true, false] {
        assert!(p.resolve_conflict(&p.text_path(&a), mine, None).is_err());
        assert_eq!(p.queue().conflicts(), std::slice::from_ref(&path));
        assert!(p.snapshots(&a).list().is_empty());
    }
}

#[test]
fn recovering_a_synopsis_keeps_the_old_bytes_and_refuses_an_unreadable_original() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "old");
    let path = p.content_path(&a, TextKind::Synopsis);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "その前").unwrap();
    crate::recovery::write_unsaved(p.root(), &[(path.clone(), "復元".as_bytes().to_vec())]);
    let r = crate::recovery::pending(p.root()).pop().unwrap();
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(p.resolve_recovery(&r, true).is_err());
    assert!(r.file.exists());
    fs::remove_dir(&path).unwrap();
    fs::write(&path, "その前").unwrap();
    assert_eq!(p.resolve_recovery(&r, true).unwrap(), Resolution::Used(Text::Plain("復元".into())));
    flush(&p);
    assert_eq!(fs::read_to_string(p.root().join(originals::DIR).join("synopsis.txt")).unwrap(), "その前");
    assert!(!r.file.exists());
}

#[test]
fn recovery_rechecks_both_versions_even_when_discarding_or_the_file_is_blank() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "disk");
    let path = p.text_path(&a);
    let offer = || crate::recovery::pending(p.root()).pop().unwrap();
    crate::recovery::write_unsaved(p.root(), &[(path.clone(), b"draft\n".to_vec())]);
    let old = offer();
    swap_keeping_time(&path, b"edit\n");
    for use_it in [true, false] {
        assert_eq!(p.resolve_recovery(&old, use_it).unwrap(), Resolution::Changed);
    }
    let current = offer();
    swap_keeping_time(&old.file, b"newer\n");
    for use_it in [true, false] {
        assert_eq!(p.resolve_recovery(&current, use_it).unwrap(), Resolution::Changed);
    }
    assert_eq!(fs::read_to_string(&old.file).unwrap(), "newer\n");
    assert_eq!(fs::read_to_string(&path).unwrap(), "edit\n");
    assert!(p.snapshots(&a).list().is_empty());

    fs::write(&old.file, "").unwrap();
    let blank = offer();
    fs::remove_file(&old.file).unwrap();
    assert_eq!(p.resolve_recovery(&blank, true).unwrap(), Resolution::Changed);
    assert_eq!(fs::read_to_string(&path).unwrap(), "edit\n");
}

#[test]
fn recovery_never_supersedes_unsaved_typing() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "disk");
    crate::recovery::write_unsaved(p.root(), &[(p.text_path(&a), b"draft\n".to_vec())]);
    fs::write(p.text_path(&a), "another version\n").unwrap();
    let offered = crate::recovery::pending(p.root()).pop().unwrap();
    p.save_text(&a, doc("still typing"), vec![]);
    flush(&p);
    assert_eq!(p.resolve_recovery(&offered, true).unwrap(), Resolution::Busy);
    p.resolve_conflict(&p.text_path(&a), true, None).unwrap();
    flush(&p);
    assert_eq!(p.resolve_recovery(&offered, true).unwrap(), Resolution::Changed);
    assert_eq!(fs::read_to_string(p.text_path(&a)).unwrap(), "still typing\n");
    assert_eq!(fs::read_to_string(offered.file).unwrap(), "draft\n");
}

#[test]
fn recovered_text_is_used_after_a_snapshot() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "disk");
    crate::recovery::write_unsaved(p.root(), &[(p.text_path(&a), b"crash\n".to_vec())]);
    let r = crate::recovery::pending(p.root());
    assert_eq!(r.len(), 1);
    assert_eq!(p.resolve_recovery(&r[0], true).unwrap(), Resolution::Used(Text::Body(doc("crash"))));
    let q = reopen(&p);
    assert_eq!(body(&q, &a), "crash");
    assert_eq!(q.snapshots(&a).list()[0].reason, Some(Reason::Recovery));
    assert!(crate::recovery::pending(q.root()).is_empty());
}

fn assert_no_journal_leftovers(root: &Path) {
    let dir = root.join(".ruqoku").join("journal");
    if let Ok(rd) = fs::read_dir(dir) {
        let leftover: Vec<_> = rd
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".json"))
            .collect();
        assert!(leftover.is_empty(), "leftover journal records: {leftover:?}");
    }
}

/// Stops a multi-file operation before every step (`CrashAt::new(n)`),
/// reopens the project, and asserts that recovery yields either the exact
/// state before or the exact state after, with no text lost.
fn crash_at_every_step<S, R>(
    setup: impl Fn() -> (Dir, S),
    run: impl Fn(&mut Project, &S) -> R,
    verify: impl Fn(usize, &Project, &S, &R) -> bool,
) {
    let mut saw_rolled_back = false;
    let mut saw_completed = false;
    for n in 0.. {
        let (dir, state) = setup();
        let mut p = open_failing(&dir, fsx::CrashAt::new(n));
        let res = run(&mut p, &state);
        let crashed = p.queue().flush(Duration::from_secs(5)).is_err();
        drop(p);
        let q = Project::open_unlocked(&dir, Lang::En).unwrap();
        assert_no_journal_leftovers(&dir);
        let kinds: Vec<RepairKind> = q.repairs().iter().map(|r| r.kind.clone()).collect();
        if !crashed {
            assert!(kinds.is_empty(), "clean finish should have no repairs: {kinds:?}");
            assert!(verify(n, &q, &state, &res), "clean finish must be in after state");
            assert!(saw_rolled_back, "never hit a pre-commit crash");
            assert!(saw_completed, "never hit a post-commit crash");
            break;
        }
        let is_after = verify(n, &q, &state, &res);
        if is_after {
            saw_completed = true;
            assert_eq!(kinds, [RepairKind::OperationCompleted], "step {n}");
        } else {
            let expected: &[RepairKind] = if n == 0 { &[] } else { &[RepairKind::OperationRolledBack] };
            assert_eq!(kinds, expected, "step {n}");
            if n > 0 {
                saw_rolled_back = true;
            }
        }
        assert!(n < 100, "too many crash steps");
    }
}

#[test]
fn interrupted_split_recovers() {
    crash_at_every_step(
        || {
            let (dir, mut p) = new_project(Template::Blank);
            let a = written(&mut p, "A", "一\n二");
            (dir, a)
        },
        |p, a| p.split(a, &doc("一\n二"), Default::default(), Pos::new(1, 0), "B").unwrap().subject.unwrap(),
        |n, q, a, b| match q.item(b) {
            Some(_) => {
                assert_eq!((body(q, a), body(q, b)), ("一".into(), "二".into()), "step {n}");
                true
            }
            None => {
                assert_eq!(body(q, a), "一\n二", "step {n}");
                assert_eq!(titles(q, &q.manifest().manuscript), ["A"], "step {n}");
                false
            }
        },
    );
}

#[test]
fn interrupted_merge_recovers() {
    crash_at_every_step(
        || {
            let (dir, mut p) = new_project(Template::Blank);
            let a = written(&mut p, "A", "あ");
            let b = written(&mut p, "B", "い");
            text(&mut p, ItemKind::Text, "D", Place::LastIn(b.clone()));
            flush(&p);
            (dir, (a, b))
        },
        |p, (a, b)| {
            let plan = vec![a.clone(), b.clone()];
            merge(p, &plan);
        },
        |n, q, (a, b), _| {
            let ms = q.manifest().manuscript.clone();
            if q.in_trash(b) {
                assert_eq!(titles(q, &ms), ["A"], "step {n}");
                assert_eq!(titles(q, a), ["D"], "step {n}");
                assert_eq!(body(q, a), "あ\n\nい", "step {n}");
                assert_eq!(body(q, b), "い", "step {n}");
                assert!(q.snapshots(a).list().iter().any(|s| s.reason == Some(Reason::Merge)), "step {n}");
                assert!(q.snapshots(b).list().iter().any(|s| s.reason == Some(Reason::Merge)), "step {n}");
                true
            } else {
                assert_eq!(titles(q, &ms), ["A", "B"], "step {n}");
                assert_eq!(titles(q, b), ["D"], "step {n}");
                assert_eq!((body(q, a), body(q, b)), ("あ".into(), "い".into()), "step {n}");
                assert!(q.snapshots(a).list().is_empty(), "step {n}");
                assert!(q.snapshots(b).list().is_empty(), "step {n}");
                false
            }
        },
    );
}

#[test]
fn interrupted_restore_snapshot_recovers() {
    crash_at_every_step(
        || {
            let (dir, mut p) = new_project(Template::Blank);
            let a = written(&mut p, "A", "初稿");
            let snap = p.take_snapshot(&a, &doc("初稿"), SnapshotKind::Manual, "v1", None);
            p.save_text(&a, doc("改稿"), vec![]);
            flush(&p);
            (dir, (a, snap.id))
        },
        |p, (a, snap)| {
            let saved = p.snapshots(a).read(snap).unwrap();
            p.restore_snapshot(a, &doc("改稿"), saved).unwrap();
        },
        |n, q, (a, _), _| {
            let text = body(q, a);
            let snaps = q.snapshots(a).list();
            if text == "初稿" {
                assert_eq!(snaps.len(), 2, "step {n}");
                let kept = snaps.iter().find(|s| s.reason == Some(Reason::Restore)).unwrap_or_else(|| panic!("step {n}"));
                assert_eq!(q.snapshots(a).read(&kept.id).unwrap().plain_text(), "改稿", "step {n}");
                true
            } else {
                assert_eq!(text, "改稿", "step {n}");
                assert_eq!(snaps.len(), 1, "step {n}");
                false
            }
        },
    );
}

#[test]
fn interrupted_empty_trash_recovers() {
    crash_at_every_step(
        || {
            let (dir, mut p) = new_project(Template::Blank);
            let a = written(&mut p, "A", "消す一");
            let b = written(&mut p, "B", "消す二");
            let keep = written(&mut p, "Keep", "残す");
            p.move_to_trash(&[a.clone(), b.clone()]).unwrap();
            flush(&p);
            (dir, (a, b, keep))
        },
        |p, _| {
            assert_eq!(p.empty_trash(), 2);
        },
        |n, q, (a, b, keep), _| {
            assert_eq!(body(q, keep), "残す", "step {n}");
            if q.item(a).is_none() {
                assert!(q.item(b).is_none(), "step {n}");
                assert!(q.children(&q.manifest().trash).is_empty(), "step {n}");
                true
            } else {
                assert!(q.in_trash(a) && q.in_trash(b), "step {n}");
                assert_eq!((body(q, a), body(q, b)), ("消す一".into(), "消す二".into()), "step {n}");
                false
            }
        },
    );
}

#[test]
fn interrupted_remove_value_recovers() {
    crash_at_every_step(
        || {
            let (dir, mut p) = new_project(Template::Blank);
            let a = written(&mut p, "A", "一");
            let b = written(&mut p, "B", "二");
            let red = p.manifest().labels[0].id.clone();
            p.set_meta(&[a.clone(), b.clone()], MetaChange::Label(Some(red.clone()))).unwrap();
            flush(&p);
            (dir, (a, b, red))
        },
        |p, (_, _, red)| {
            p.remove_value(ValueKind::Label, red).unwrap();
        },
        |n, q, (a, b, red), _| {
            assert_eq!((body(q, a), body(q, b)), ("一".into(), "二".into()), "step {n}");
            if q.manifest().label(red).is_none() {
                assert_eq!(q.item(a).unwrap().label, None, "step {n}");
                assert_eq!(q.item(b).unwrap().label, None, "step {n}");
                true
            } else {
                assert_eq!(q.item(a).unwrap().label.as_deref(), Some(red.as_str()), "step {n}");
                assert_eq!(q.item(b).unwrap().label.as_deref(), Some(red.as_str()), "step {n}");
                false
            }
        },
    );
}

#[test]
fn interrupted_replace_in_project_recovers() {
    crash_at_every_step(
        || {
            let (dir, mut p) = new_project(Template::Blank);
            let a = written(&mut p, "猫の章", "猫が鳴く");
            let b = written(&mut p, "B", "犬");
            p.save_plain(&b, TextKind::Notes, "猫のメモ");
            flush(&p);
            (dir, (a, b))
        },
        |p, (a, b)| {
            let items = [
                Replacement::new(
                    a.clone(),
                    Some(("猫の章".into(), "犬の章".into())),
                    vec![(TextKind::Body, Text::Body(doc("猫が鳴く")), Text::Body(doc("犬が鳴く")))],
                ),
                Replacement::new(
                    b.clone(),
                    None,
                    vec![(TextKind::Notes, Text::Plain("猫のメモ".into()), Text::Plain("犬のメモ".into()))],
                ),
            ];
            replace(p, &items).unwrap();
        },
        |n, q, (a, b), _| {
            if body(q, a) == "犬が鳴く" {
                assert_eq!(q.item(a).unwrap().title, "犬の章", "step {n}");
                assert_eq!(q.plain_file(b, TextKind::Notes).read().unwrap(), "犬のメモ", "step {n}");
                assert!(q.snapshots(a).list().iter().any(|s| s.reason == Some(Reason::Replace)), "step {n}");
                true
            } else {
                assert_eq!(body(q, a), "猫が鳴く", "step {n}");
                assert_eq!(q.item(a).unwrap().title, "猫の章", "step {n}");
                assert_eq!(q.plain_file(b, TextKind::Notes).read().unwrap(), "猫のメモ", "step {n}");
                assert!(q.snapshots(a).list().is_empty(), "step {n}");
                false
            }
        },
    );
}

#[test]
fn interrupted_rebalance_recovers() {
    crash_at_every_step(
        || {
            let (dir, mut p) = new_project(Template::Blank);
            let a = written(&mut p, "A", "一");
            let b = written(&mut p, "B", "二");
            let c = written(&mut p, "C", "三");
            // Give A and B identical order keys so inserting C between them forces a rebalance.
            let set_order = |p: &Project, id: &ItemId, key: &str| {
                edit_row(p.root(), id, |t| t["order"] = toml_edit::value(key));
            };
            let (first, second, t1, t2) = if a < b { (a, b, "一", "二") } else { (b, a, "二", "一") };
            set_order(&p, &first, "V");
            set_order(&p, &second, "V");
            set_order(&p, &c, "z");
            drop(p);
            (dir, (first, second, c, t1, t2))
        },
        |p, (first, _, c, _, _)| {
            p.move_items(std::slice::from_ref(c), Place::After(first.clone())).unwrap();
        },
        |n, q, (first, second, c, t1, t2), _| {
            let ms = q.manifest().manuscript.clone();
            let children = q.children(&ms);
            assert_eq!((body(q, first), body(q, second), body(q, c)), ((*t1).into(), (*t2).into(), "三".into()), "step {n}");
            if children == [first.clone(), c.clone(), second.clone()] {
                let orders: Vec<&str> = children.iter().map(|id| q.item(id).unwrap().order.as_str()).collect();
                assert!(orders[0] < orders[1] && orders[1] < orders[2], "step {n}: {orders:?}");
                true
            } else {
                assert_eq!(children, [first.clone(), second.clone(), c.clone()], "step {n}");
                assert_eq!(q.item(first).unwrap().order, "V", "step {n}");
                assert_eq!(q.item(second).unwrap().order, "V", "step {n}");
                false
            }
        },
    );
}

#[test]
fn multi_item_moves_are_journaled() {
    let (dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let rs = p.manifest().research.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    let b = text(&mut p, ItemKind::Text, "B", Place::LastIn(ms.clone()));
    flush(&p);
    drop(p);
    let mut p = open_failing(&dir, fsx::CrashAt::new(2));
    p.move_items(&[a.clone(), b.clone()], Place::LastIn(rs.clone())).unwrap();
    assert!(p.queue().flush(Duration::from_secs(5)).is_err());
    drop(p);
    let q = Project::open_unlocked(&dir, Lang::En).unwrap();
    assert_eq!(titles(&q, &ms), ["A", "B"]);
    assert!(titles(&q, &rs).is_empty());
}

#[test]
fn split_points() {
    let (_dir, mut p) = new_project(Template::Blank);
    for (at, head, tail) in [
        (Pos::new(1, 0), "一", "二\n三"),
        (Pos::new(0, 3), "一", "二\n三"),
        (Pos::new(1, 3), "一\n二", "三"),
        (Pos::new(2, 3), "一\n二\n三", ""),
        (Pos::new(0, 0), "", "一\n二\n三"),
    ] {
        let a = written(&mut p, "A", "一\n二\n三");
        let o = p.split(&a, &doc("一\n二\n三"), Default::default(), at, "B").unwrap();
        let b = o.subject.unwrap();
        assert_eq!((body(&p, &a), body(&p, &b)), (head.to_string(), tail.to_string()), "{at:?}");
    }
}

#[test]
fn split_keeps_children_on_original() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "一\n二\n三");
    text(&mut p, ItemKind::Text, "Child 1", Place::LastIn(a.clone()));
    text(&mut p, ItemKind::Folder, "Child 2", Place::LastIn(a.clone()));
    let ms = p.manifest().manuscript.clone();

    let o = p.split(&a, &doc("一\n二\n三"), Default::default(), Pos::new(1, 0), "A 2").unwrap();
    let b = o.subject.unwrap();

    assert_eq!(titles(&p, &ms), ["A", "A 2"]);
    assert_eq!(titles(&p, &a), ["Child 1", "Child 2"]);
    assert!(p.children(&b).is_empty());

    let q = reopen(&p);
    assert_eq!(titles(&q, &ms), ["A", "A 2"]);
    assert_eq!(titles(&q, &a), ["Child 1", "Child 2"]);
    assert!(q.children(&b).is_empty());
}

#[test]
fn titles_from_selections() {
    assert_eq!(title_from_selection("  第一章\n 始まり  "), "第一章 始まり");
    assert_eq!(title_from_selection(&"あ".repeat(80)).chars().count(), 60);
}

#[test]
fn import_creates_documents() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let docs = crate::import::read("第一話\n一\n第二話\n二", "f", &crate::import::Options {
        separator: Some(regex::Regex::new("^第.話$").unwrap()),
        ..Default::default()
    });
    let o = p.import_documents(docs.into_iter().map(|d| (d.title, d.doc)).collect(), Place::LastIn(ms.clone())).unwrap();
    assert_eq!(titles(&p, &ms), ["第一話", "第二話"]);
    let q = reopen(&p);
    assert_eq!(body(&q, &o.items[1]), "二");
    p.undo().unwrap().unwrap();
    assert!(p.children(&ms).is_empty());
}

#[test]
fn removing_a_value_clears_its_users() {
    let (_dir, mut p) = new_project(Template::Blank);
    let k = p.add_value(ValueKind::Keyword, "伏線", "");
    let l = p.add_value(ValueKind::Label, "要確認", "#cc3333");
    let a = written(&mut p, "A", "");
    p.set_meta(std::slice::from_ref(&a), MetaChange::AddKeyword(k.clone())).unwrap();
    p.set_meta(std::slice::from_ref(&a), MetaChange::Label(Some(l.clone()))).unwrap();
    p.remove_value(ValueKind::Keyword, &k).unwrap();
    let q = reopen(&p);
    assert!(q.item(&a).unwrap().keywords.is_empty());
    assert!(q.manifest().keyword(&k).is_none());
    assert_eq!(q.item(&a).unwrap().label.as_deref(), Some(l.as_str()));
}

#[test]
fn values_are_renamed_recoloured_and_reordered() {
    let (_dir, p) = new_project(Template::Blank);
    let path = p.root().join(MANIFEST);
    let mut d: toml_edit::DocumentMut = fs::read_to_string(&path).unwrap().parse().unwrap();
    let rows = d["labels"].as_array_of_tables_mut().unwrap();
    for (i, note) in ["赤", "橙"].into_iter().enumerate() {
        let mut extra = toml_edit::Table::new();
        extra["note"] = toml_edit::value(note);
        rows.get_mut(i).unwrap().insert("extra", toml_edit::Item::Table(extra));
    }
    fs::write(&path, d.to_string()).unwrap();
    let mut p = reopen(&p);
    let a = written(&mut p, "A", "");
    let red = p.manifest().labels[0].id.clone();
    let orange = p.manifest().labels[1].name.clone();
    p.set_meta(std::slice::from_ref(&a), MetaChange::Label(Some(red.clone()))).unwrap();
    flush(&p);
    let item_file = row(p.root(), &a);
    p.rename_value(ValueKind::Label, &red, "  視点：太郎 ").unwrap();
    p.recolor_value(ValueKind::Label, &red, "#123456").unwrap();
    assert_eq!(p.rename_value(ValueKind::Label, &red, &orange), Err(StoreError::NameTaken));
    assert_eq!(p.rename_value(ValueKind::Label, &red, "  "), Err(StoreError::EmptyName));
    assert_eq!(p.rename_value(ValueKind::Label, "nope", "x"), Err(StoreError::UnknownValue));
    p.rename_value(ValueKind::Label, &red, "視点：太郎").unwrap();
    let todo = p.manifest().statuses[0].id.clone();
    p.rename_value(ValueKind::Status, &todo, "視点：太郎").unwrap();
    assert_eq!(p.recolor_value(ValueKind::Status, &todo, "#123456"), Err(StoreError::UnknownValue));
    p.move_value(ValueKind::Label, &red, 99).unwrap();
    p.move_value(ValueKind::Status, &todo, 1).unwrap();
    assert_eq!(p.move_value(ValueKind::Keyword, "nope", 0), Err(StoreError::UnknownValue));
    let q = reopen(&p);
    let m = q.manifest();
    assert_eq!(m.labels.len(), 6);
    assert_eq!(m.labels[5], Label { id: red.clone(), name: "視点：太郎".into(), color: "#123456".into() });
    assert_eq!(m.labels[0].name, orange);
    assert_eq!([&m.statuses[0].name, &m.statuses[1].name], ["First draft", "視点：太郎"]);
    assert_eq!(q.item(&a).unwrap().label.as_deref(), Some(red.as_str()));
    assert_eq!(row(q.root(), &a), item_file);
    let d: toml_edit::DocumentMut = fs::read_to_string(&path).unwrap().parse().unwrap();
    let note = |id: &str| {
        let rows = d["labels"].as_array_of_tables().unwrap();
        let row = rows.iter().find(|t| t["id"].as_str() == Some(id)).unwrap();
        row.get("extra").and_then(|e| e["note"].as_str()).map(str::to_string)
    };
    assert_eq!((note("lbl-01"), note("lbl-02")), (Some("赤".into()), Some("橙".into())));
}

#[test]
fn new_values_get_free_names_and_colours() {
    let (_dir, mut p) = new_project(Template::Blank);
    let first = p.manifest().fresh_color(ValueKind::Label);
    assert!(!p.manifest().labels.iter().any(|l| l.color.eq_ignore_ascii_case(first)));
    assert_eq!(p.manifest().fresh_name(ValueKind::Label, "New label"), "New label");
    p.add_value(ValueKind::Label, "New label", first);
    let m = p.manifest();
    assert_eq!(m.fresh_name(ValueKind::Label, "New label"), "New label 2");
    assert_eq!(m.fresh_name(ValueKind::Status, "New label"), "New label");
    assert_ne!(m.fresh_color(ValueKind::Label), first);
    assert_eq!(m.fresh_color(ValueKind::Keyword), KEYWORD_COLORS[0]);
    for c in KEYWORD_COLORS {
        p.add_value(ValueKind::Keyword, c, c);
    }
    assert_eq!(p.manifest().fresh_color(ValueKind::Keyword), KEYWORD_COLORS[0]);
    p.add_value(ValueKind::Keyword, "x", KEYWORD_COLORS[0]);
    assert_eq!(p.manifest().fresh_color(ValueKind::Keyword), KEYWORD_COLORS[1]);
}

#[test]
fn keywords_never_take_a_label_colour() {
    let (_dir, p) = new_project(Template::Blank);
    for l in &p.manifest().labels {
        assert!(!KEYWORD_COLORS.iter().any(|k| k.eq_ignore_ascii_case(&l.color)), "{}", l.color);
    }
}

#[test]
fn keywords_are_counted_merged_and_deleted() {
    use crate::collections::{KeywordsRuleOp, MatchMode, Rule};
    let (_dir, mut p) = new_project(Template::Blank);
    let night = p.add_value(ValueKind::Keyword, "夜", "#5B8DEF");
    let yoru = p.add_value(ValueKind::Keyword, "よる", "#4FA36B");
    let rain = p.add_value(ValueKind::Keyword, "雨", "#D9534F");
    let (a, b, c) = (written(&mut p, "A", ""), written(&mut p, "B", ""), written(&mut p, "C", ""));
    let one = |id: &ItemId| std::slice::from_ref(id).to_vec();
    for key in [rain.clone(), yoru.clone()] {
        p.set_meta(&one(&a), MetaChange::AddKeyword(key)).unwrap();
    }
    for key in [yoru.clone(), night.clone()] {
        p.set_meta(&one(&b), MetaChange::AddKeyword(key)).unwrap();
    }
    p.set_meta(&one(&c), MetaChange::AddKeyword(night.clone())).unwrap();
    p.move_to_trash(&one(&c)).unwrap();
    let usage = p.value_usage(ValueKind::Keyword);
    assert_eq!((usage[&night], usage[&yoru], usage[&rain]), (2, 2, 1));
    let before = p.revision();
    p.rename_value(ValueKind::Keyword, &rain, "時雨").unwrap();
    assert!(p.revision() > before);
    assert_eq!(p.merge_keywords(&yoru, "nope"), Err(StoreError::UnknownValue));
    let kind = |id: &str| CollectionKind::Rules {
        match_mode: MatchMode::Any,
        rules: vec![
            Rule::Keywords(KeywordsRuleOp::Includes(id.into())),
            Rule::Keywords(KeywordsRuleOp::NotIncludes(id.into())),
        ],
    };
    let rule_id = p.create_collection("night", None, kind(&yoru)).unwrap();
    p.merge_keywords(&yoru, &night).unwrap();
    assert!(p.undo().is_none(), "the undo history is dropped");
    assert_eq!(p.merge_keywords(&yoru, &night), Err(StoreError::UnknownValue));
    let q = reopen(&p);
    assert_eq!(q.item(&a).unwrap().keywords, [rain.clone(), night.clone()], "in the source's place");
    assert_eq!(q.item(&b).unwrap().keywords, [night.clone()], "once");
    assert!(q.manifest().keyword(&yoru).is_none());
    assert_eq!(q.value_usage(ValueKind::Keyword)[&night], 3);
    assert_eq!(q.collections().iter().find(|c| c.id == rule_id).unwrap().kind, kind(&night));

    let red = p.manifest().labels[0].id.clone();
    p.set_meta(&[a.clone(), b.clone()], MetaChange::Label(Some(red.clone()))).unwrap();
    assert_eq!(p.value_usage(ValueKind::Label)[&red], 2);
    p.remove_value(ValueKind::Label, &red).unwrap();
    assert_eq!(p.remove_value(ValueKind::Label, &red), Err(StoreError::UnknownValue));
    let q = reopen(&p);
    assert!(q.item(&a).unwrap().label.is_none() && q.item(&b).unwrap().label.is_none());
    assert_eq!(q.manifest().labels.len(), 5);
    assert!(q.repairs().is_empty());
}

#[test]
fn emptying_the_trash_removes_folders() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "消す");
    let b = text(&mut p, ItemKind::Text, "B", Place::LastIn(a.clone()));
    p.take_snapshot(&a, &doc("消す"), SnapshotKind::Manual, "", None);
    p.move_to_trash(std::slice::from_ref(&a)).unwrap();
    flush(&p);
    let paths = [p.item_path(&a), p.item_path(&b), p.item_dir(&a)];
    assert!(paths.iter().all(|path| path.exists()));
    assert_eq!(p.empty_trash(), 2);
    let q = reopen(&p);
    assert!(q.item(&a).is_none() && q.item(&b).is_none());
    assert!(paths.iter().all(|path| !path.exists()));
    assert!(q.repairs().is_empty());
    assert!(p.undo().is_none());
}

#[test]
fn members_of_a_subject() {
    let (_dir, mut p) = new_project(Template::Blank);
    let (ms, research) = (p.manifest().manuscript.clone(), p.manifest().research.clone());
    let ch1 = text(&mut p, ItemKind::Folder, "1", Place::LastIn(ms.clone()));
    let s1 = text(&mut p, ItemKind::Text, "1-1", Place::LastIn(ch1.clone()));
    let s2 = text(&mut p, ItemKind::Text, "1-2", Place::LastIn(ch1.clone()));
    let s21 = text(&mut p, ItemKind::Text, "1-2-1", Place::LastIn(s2.clone()));
    let ch2 = text(&mut p, ItemKind::Folder, "2", Place::LastIn(ms.clone()));
    let s3 = text(&mut p, ItemKind::Text, "2-1", Place::LastIn(ch2.clone()));
    let gone = text(&mut p, ItemKind::Text, "2-2", Place::LastIn(ch2.clone()));
    let img = text(&mut p, ItemKind::Image, "map", Place::LastIn(research.clone()));
    p.move_to_trash(std::slice::from_ref(&gone)).unwrap();
    assert_eq!(p.members(std::slice::from_ref(&ch1)), [ch1.clone(), s1.clone(), s2.clone(), s21.clone()]);
    assert_eq!(
        p.members(&[s3.clone(), s21.clone(), ch1.clone()]),
        [ch1.clone(), s1.clone(), s2.clone(), s21.clone(), s3.clone()]
    );
    let depths = |subject: &[ItemId]| -> Vec<usize> { p.members_at_depth(subject).into_iter().map(|(_, d)| d).collect() };
    assert_eq!(depths(std::slice::from_ref(&ch1)), [1, 2, 2, 3]);
    assert_eq!(depths(&[s3.clone(), s21.clone(), ch1.clone()]), [1, 2, 2, 3, 1]);
    assert_eq!(depths(std::slice::from_ref(&ms)), [0, 1, 2, 2, 3, 1, 2]);
    assert_eq!(p.members(std::slice::from_ref(&ms)).len(), 7, "the root and its six untrashed items");
    assert!(p.members(std::slice::from_ref(&gone)).is_empty(), "trashed items are never members");
    assert_eq!(p.members(std::slice::from_ref(&research)), [research.clone(), img]);
    assert!(p.text_members(std::slice::from_ref(&research)).is_empty());
    assert_eq!(p.text_members(std::slice::from_ref(&ch2)), [ch2, s3]);
}

#[test]
fn roots_reorder_as_siblings_without_changing_their_jobs() {
    let (_dir, mut p) = new_project(Template::Blank);
    let (ms, rs, trash) = (p.manifest.manuscript.clone(), p.manifest.research.clone(), p.manifest.trash.clone());
    let doc = text(&mut p, ItemKind::Text, "First", Place::LastIn(ms.clone()));
    let folder = text(&mut p, ItemKind::Folder, "Research", Place::LastIn(rs.clone()));
    let gone = text(&mut p, ItemKind::Text, "Gone", Place::LastIn(rs.clone()));
    p.move_to_trash(&[gone]).unwrap();
    let before = p.roots();
    let one = std::slice::from_ref(&rs);
    assert_eq!(p.nudge_place(&rs, Nudge::Indent), None);
    assert_eq!(p.nudge_place(&rs, Nudge::Outdent), None);
    let up = p.nudge_place(&rs, Nudge::Up).unwrap();
    p.move_items(one, up).unwrap();
    assert_eq!(p.roots(), [rs.clone(), ms.clone(), trash.clone()]);
    let undo = p.next_undo();
    p.move_items(one, Place::Before(ms.clone())).unwrap();
    assert_eq!(p.next_undo(), undo);
    assert_eq!(p.in_tree_order(&[doc.clone(), rs.clone(), ms.clone()]), [rs.clone(), ms.clone(), doc.clone()]);
    let reopened = reopen(&p);
    assert_eq!(reopened.roots(), p.roots());
    assert_eq!(reopened.manuscript_documents(), [doc.clone()]);
    assert_eq!(reopened.roots_without_trash(), [rs.clone(), ms.clone()]);
    assert_eq!(reopened.documents_in_order().collect::<Vec<_>>(), [doc.clone(), folder]);
    assert!(reopened.in_trash(&trash) && !reopened.in_trash(&doc));
    assert!(reopened.roots().iter().all(|id| reopened.item(id).unwrap().parent.is_none()));
    assert!(p.move_items(one, Place::After(doc.clone())).is_err());
    assert!(p.move_items(one, Place::LastIn(ms.clone())).is_err());
    assert!(p.move_items(&[doc.clone(), ms.clone()], Place::Before(rs.clone())).is_err());
    assert!(p.move_items(&[doc], Place::Before(ms.clone())).is_err());
    assert_eq!(p.move_to_trash(std::slice::from_ref(&trash)), Err(StoreError::Root));
    assert_eq!(p.roots(), reopened.roots());
    p.undo().unwrap().unwrap();
    assert_eq!(p.roots(), before);
    p.redo().unwrap().unwrap();
    assert_eq!(p.roots(), [rs.clone(), ms, trash]);
    p.move_items(one, p.nudge_place(&rs, Nudge::Down).unwrap()).unwrap();
    assert_eq!(p.roots(), before);
}

#[test]
fn the_trash_is_always_the_last_root() {
    let (_dir, mut p) = new_project(Template::WebNovel);
    let trash = p.manifest.trash.clone();
    let roots = p.roots();
    let (first, last) = (roots[0].clone(), roots[roots.len() - 2].clone());
    assert_eq!(roots.last(), Some(&trash));
    assert_eq!(p.nudge_place(&trash, Nudge::Up), None);
    assert_eq!(p.nudge_place(&last, Nudge::Down), None);
    let trash_only = std::slice::from_ref(&trash);
    assert_eq!(p.move_items(trash_only, Place::Before(first.clone())), Err(StoreError::BadPlace));
    assert_eq!(p.move_items(&[first.clone(), trash.clone()], Place::After(last)), Err(StoreError::BadPlace));
    p.move_items(std::slice::from_ref(&first), Place::After(trash.clone())).unwrap();
    let moved = p.roots();
    assert_eq!(moved[moved.len() - 2..], [first, trash.clone()]);
    p.items.get_mut(&trash).unwrap().root_position = Some(0);
    assert_eq!(p.roots(), moved);
}

#[test]
fn a_folder_goes_to_the_gap_it_is_dropped_in() {
    let (_dir, mut p) = new_project(Template::WebNovel);
    let trash = p.manifest.trash.clone();
    let start: Vec<_> = p.roots().into_iter().filter(|r| *r != trash).collect();
    let n = start.len();
    assert!(n > 2);
    for from in 0..n {
        for gap in 0..=n {
            let id = &start[from];
            let Some(place) = p.root_place(id, gap) else {
                assert!(gap == from || gap == from + 1);
                continue;
            };
            p.move_items(std::slice::from_ref(id), place).unwrap();
            let mut wanted = start.clone();
            let id = wanted.remove(from);
            wanted.insert(gap - usize::from(gap > from), id);
            wanted.push(trash.clone());
            assert_eq!(p.roots(), wanted, "{from} to the gap {gap}");
            p.undo().unwrap().unwrap();
        }
    }
    assert_eq!(p.root_place(&trash, 0), None);
}

#[test]
fn a_stamp_is_kept_like_any_icon() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest.manuscript.clone();
    let doc = text(&mut p, ItemKind::Text, "First", Place::LastIn(ms));
    let stamp = MetaChange::Icon(Some("春".into()));
    p.set_meta(std::slice::from_ref(&doc), stamp).unwrap();
    assert_eq!(reopen(&p).item(&doc).unwrap().stamp(), Some('春'));
    p.undo().unwrap().unwrap();
    assert_eq!(p.item(&doc).unwrap().stamp(), None);
}

#[test]
fn character_folder_keeps_its_role_after_renaming_reordering_and_retemplating() {
    let (_dir, mut p) = new_project(Template::WebNovel);
    let cast = p.roots()[1].clone();
    p.rename(&cast, "Cast").unwrap();
    assert!(p.item(&cast).unwrap().portraits);
    p.move_items(std::slice::from_ref(&cast), Place::After(p.manifest.trash.clone())).unwrap();
    p.set_meta(std::slice::from_ref(&cast), MetaChange::Portraits(false)).unwrap();
    p.set_meta(std::slice::from_ref(&cast), MetaChange::Icon(Some("crown".into()))).unwrap();
    let p = reopen(&p);
    let template = p.capture_project("Custom", "", &CaptureOptions::default(), &HashMap::new()).unwrap();
    let parent = tmp();
    let path = template.create(&parent, "New", WritingMode::Vertical, Lang::Ja).unwrap();
    let copy = Project::open_unlocked(&path, Lang::Ja).unwrap();
    for project in [&p, &copy] {
        let roots = project.roots();
        let it = project.item(&roots[roots.len() - 2]).unwrap();
        assert_eq!(it.title, "Cast");
        assert_eq!(it.root_role, Some(RootRole::Characters));
        assert!(!it.portraits);
        assert_eq!(it.icon.as_deref(), Some("crown"));
        assert_eq!(project.item(&roots[1]).unwrap().root_role, Some(RootRole::World));
    }
}

#[test]
fn blank_projects_can_choose_portrait_folders_and_change_icons_together() {
    let (_dir, mut p) = new_project(Template::Blank);
    let (ms, rs) = (p.manifest.manuscript.clone(), p.manifest.research.clone());
    let folder = text(&mut p, ItemKind::Folder, "Cast", Place::LastIn(rs.clone()));
    let page = text(&mut p, ItemKind::Text, "Name", Place::LastIn(folder.clone()));
    assert!(p.is_reference_folder(&folder) && p.is_reference_folder(&rs));
    assert!(!p.is_reference_folder(&ms) && !p.is_reference_folder(&page));
    p.set_meta(std::slice::from_ref(&folder), MetaChange::Portraits(true)).unwrap();
    let ids = [folder.clone(), page.clone(), rs.clone()];
    p.set_meta(&ids, MetaChange::Icon(Some("star".into()))).unwrap();
    let reloaded = reopen(&p);
    assert!(reloaded.item(&folder).unwrap().portraits);
    assert!(ids.iter().all(|id| reloaded.item(id).unwrap().icon.as_deref() == Some("star")));
    p.undo().unwrap().unwrap();
    assert!(ids.iter().all(|id| p.item(id).unwrap().icon.is_none()));
    p.undo().unwrap().unwrap();
    assert!(!p.item(&folder).unwrap().portraits);
    p.redo().unwrap().unwrap();
    p.redo().unwrap().unwrap();
    p.set_meta(&ids, MetaChange::Icon(None)).unwrap();
    assert!(reopen(&p).item(&page).unwrap().icon.is_none());
    p.move_items(std::slice::from_ref(&folder), Place::LastIn(ms)).unwrap();
    assert!(!p.is_reference_folder(&folder));
    p.undo().unwrap().unwrap();
    assert!(p.is_reference_folder(&folder) && p.item(&folder).unwrap().portraits);
}

#[test]
fn drop_places() {
    use DropAt::*;
    assert_eq!([0.1, 0.5, 0.9].map(|f| DropAt::at(f, true, false)), [Before, Into, After]);
    assert_eq!([0.1, 0.4, 0.6].map(|f| DropAt::at(f, false, false)), [Before, Before, After]);
    assert_eq!([0.1, 0.9].map(|f| DropAt::at(f, true, true)), [Into, Into]);
    let (_dir, mut p) = new_project(Template::Blank);
    let (ms, research) = (p.manifest().manuscript.clone(), p.manifest().research.clone());
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    let a1 = text(&mut p, ItemKind::Text, "A1", Place::LastIn(a.clone()));
    let img = text(&mut p, ItemKind::Image, "map", Place::LastIn(research.clone()));
    assert_eq!(p.drop_place(&ms, Before, false), Some(Place::LastIn(ms.clone())));
    assert_eq!(p.drop_place(&a, Into, false), Some(Place::LastIn(a.clone())));
    assert_eq!(p.drop_place(&a, After, false), Some(Place::After(a.clone())));
    assert_eq!(p.drop_place(&a, After, true), Some(Place::FirstIn(a.clone())), "the line is above its first child");
    assert_eq!(p.drop_place(&a1, Before, false), Some(Place::Before(a1.clone())));
    assert_eq!(p.drop_place(&img, Into, false), None);
    let b = text(&mut p, ItemKind::Text, "B", Place::LastIn(ms.clone()));
    p.move_items(std::slice::from_ref(&b), p.drop_place(&a, After, true).unwrap()).unwrap();
    assert_eq!(titles(&p, &a), ["B", "A1"]);
}

#[test]
fn conversion_and_keywords_over_several_items() {
    let (_dir, mut p) = new_project(Template::Blank);
    let (ms, research) = (p.manifest().manuscript.clone(), p.manifest().research.clone());
    let a = text(&mut p, ItemKind::Folder, "A", Place::LastIn(ms.clone()));
    let b = text(&mut p, ItemKind::Text, "B", Place::LastIn(ms.clone()));
    let img = text(&mut p, ItemKind::Image, "map", Place::LastIn(research));
    p.set_meta(std::slice::from_ref(&a), MetaChange::Kind(ItemKind::Text)).unwrap();
    assert_eq!(reopen(&p).item(&a).unwrap().kind, ItemKind::Text);
    p.undo().unwrap().unwrap();
    assert_eq!(p.item(&a).unwrap().kind, ItemKind::Folder);
    assert_eq!(p.set_meta(std::slice::from_ref(&img), MetaChange::Kind(ItemKind::Text)), Err(StoreError::NotText));
    assert_eq!(p.set_meta(std::slice::from_ref(&b), MetaChange::Kind(ItemKind::Image)), Err(StoreError::NotText));
    let k1 = p.add_value(ValueKind::Keyword, "夜", "#5B8DEF");
    let k2 = p.add_value(ValueKind::Keyword, "雨", "#4FA36B");
    p.set_meta(std::slice::from_ref(&a), MetaChange::AddKeyword(k2.clone())).unwrap();
    let both = [a.clone(), b.clone()];
    p.set_meta(&both, MetaChange::AddKeyword(k1.clone())).unwrap();
    assert_eq!(p.item(&a).unwrap().keywords, [k2.clone(), k1.clone()]);
    assert_eq!(p.item(&b).unwrap().keywords, [k1.clone()]);
    p.set_meta(&both, MetaChange::RemoveKeyword(k2.clone())).unwrap();
    assert_eq!(p.item(&a).unwrap().keywords, [k1.clone()]);
    assert_eq!(p.set_meta(&both, MetaChange::AddKeyword("nope".into())), Err(StoreError::UnknownValue));
    p.undo().unwrap().unwrap();
    assert_eq!(p.item(&a).unwrap().keywords, [k2, k1]);
}

#[test]
fn duplicating_copies_subtrees() {
    let (_dir, mut p) = new_project(Template::Blank);
    let (ms, research) = (p.manifest().manuscript.clone(), p.manifest().research.clone());
    let ch = text(&mut p, ItemKind::Folder, "第一章", Place::LastIn(ms.clone()));
    let s1 = text(&mut p, ItemKind::Text, "一", Place::LastIn(ch.clone()));
    let s2 = text(&mut p, ItemKind::Text, "二", Place::LastIn(ch.clone()));
    let s21 = text(&mut p, ItemKind::Text, "二の一", Place::LastIn(s2.clone()));
    text(&mut p, ItemKind::Text, "後", Place::LastIn(ms.clone()));
    let l = p.add_value(ValueKind::Label, "要確認", "#cc3333");
    p.set_meta(std::slice::from_ref(&s1), MetaChange::Label(Some(l.clone()))).unwrap();
    p.set_meta(std::slice::from_ref(&s1), MetaChange::ModeLock(Some(WritingMode::Horizontal))).unwrap();
    p.set_meta(std::slice::from_ref(&s1), MetaChange::TargetChars(500)).unwrap();
    p.set_meta(std::slice::from_ref(&s2), MetaChange::IncludeInExport(false)).unwrap();
    p.save_text(&s1, doc("本文"), vec![]);
    p.save_plain(&s2, TextKind::Synopsis, "要約");
    flush(&p);
    assert_eq!(
        p.duplicate_plan(&[s21.clone(), ch.clone()]).unwrap(),
        [ch.clone(), s1.clone(), s2.clone(), s21.clone()],
        "an item inside another is copied once"
    );
    let o = copy(&mut p, std::slice::from_ref(&ch), |it| format!("{}（複製）", it.title)).unwrap();
    assert_eq!(titles(&p, &ms), ["第一章", "第一章（複製）", "後"]);
    let copy = p.children(&ms)[1].clone();
    assert_eq!(o.subject.as_ref(), Some(&copy));
    assert_eq!(o.items.len(), 4);
    assert_eq!(titles(&p, &copy), ["一", "二"], "descendants keep their titles");
    let (c1, c2) = (p.children(&copy)[0].clone(), p.children(&copy)[1].clone());
    assert_eq!(titles(&p, &c2), ["二の一"]);
    assert_eq!(p.item(&c1).unwrap().label.as_deref(), Some(l.as_str()));
    assert!(!p.item(&c2).unwrap().include_in_export);
    let q = reopen(&p);
    assert_eq!(body(&q, &c1), "本文");
    assert_eq!(q.item(&c1).unwrap().mode_lock, Some(WritingMode::Horizontal));
    assert_eq!(q.item(&c1).unwrap().target, crate::targets::DocumentTarget::new(500, None));
    assert_eq!(q.plain_file(&c2, TextKind::Synopsis).read().unwrap(), "要約");
    assert!(!q.item_dir(&c2).join("notes.txt").exists(), "an empty text writes no file");
    assert_eq!(body(&q, &s1), "本文", "the original keeps its text");
    assert!(q.snapshots(&c1).list().is_empty());

    p.undo().unwrap().unwrap();
    assert_eq!(titles(&p, &ms), ["第一章", "後"]);
    assert!(p.in_trash(&copy));

    assert_eq!(p.duplicate_plan(std::slice::from_ref(&ms)), Err(StoreError::Root));
    assert_eq!(p.duplicate_plan(std::slice::from_ref(&copy)), Err(StoreError::InTrash));
    let img = text(&mut p, ItemKind::Image, "map", Place::LastIn(research.clone()));
    assert_eq!(p.duplicate_plan(std::slice::from_ref(&img)), Err(StoreError::NotDuplicable));
    assert_eq!(p.duplicate_plan(std::slice::from_ref(&research)), Err(StoreError::Root));
}

#[test]
fn a_duplicate_never_leaves_a_text_out() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = written(&mut p, "A", "一");
    let b = written(&mut p, "B", "二");
    let texts = texts_of(&p, &p.duplicate_plan(std::slice::from_ref(&a)).unwrap());
    p.move_items(std::slice::from_ref(&b), Place::LastIn(a.clone())).unwrap();
    let before = titles(&p, &ms);
    let title = |it: &Item| format!("{} copy", it.title);
    assert_eq!(p.duplicate(std::slice::from_ref(&a), texts, title), Err(StoreError::Changed));
    assert_eq!(titles(&p, &ms), before, "nothing was copied without its text");
    let o = copy(&mut p, std::slice::from_ref(&a), title).unwrap();
    assert_eq!(o.items.iter().map(|id| body(&p, id)).collect::<Vec<_>>(), ["一", "二"]);
}

#[test]
fn duplicating_several_items() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    let b = text(&mut p, ItemKind::Text, "B", Place::LastIn(ms.clone()));
    let o = copy(&mut p, &[b.clone(), a.clone()], |it| format!("{} copy", it.title)).unwrap();
    assert_eq!(titles(&p, &ms), ["A", "A copy", "B", "B copy"]);
    assert_eq!(o.items.len(), 2);
    assert_eq!(p.item(&o.items[0]).unwrap().title, "A copy");
    p.undo().unwrap().unwrap();
    assert_eq!(titles(&p, &ms), ["A", "B"]);
    p.redo().unwrap().unwrap();
    assert_eq!(titles(&p, &ms), ["A", "A copy", "B", "B copy"]);
}

#[test]
fn deleting_from_the_trash() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "消す");
    let a1 = text(&mut p, ItemKind::Text, "A1", Place::LastIn(a.clone()));
    let b = written(&mut p, "B", "残す");
    let c = written(&mut p, "C", "");
    assert_eq!(p.trash_plan(Some(std::slice::from_ref(&a))), Err(StoreError::NotInTrash));
    p.move_to_trash(&[a.clone(), b.clone()]).unwrap();
    let trash = p.manifest().trash.clone();
    assert_eq!(p.trash_plan(Some(std::slice::from_ref(&trash))), Err(StoreError::NotInTrash));
    assert_eq!(p.trash_plan(Some(&[a.clone(), c.clone()])), Err(StoreError::NotInTrash), "nothing goes");
    assert_eq!(p.delete_planned(Some(&[a1.clone(), a.clone()]), &[a.clone(), a1.clone()]), Ok(2));
    let q = reopen(&p);
    assert!(q.item(&a).is_none() && q.item(&a1).is_none());
    assert_eq!(titles(&q, &trash), ["B"]);
    assert!(q.in_trash(&b));
    assert_eq!(body(&q, &b), "残す");
    assert!(p.undo().is_none(), "the undo history may name them");
}

#[test]
fn only_what_the_writer_was_asked_about_is_deleted_for_good() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "消す");
    let b = written(&mut p, "B", "あとから");
    let c = written(&mut p, "C", "中へ");
    p.move_to_trash(std::slice::from_ref(&a)).unwrap();
    let asked = p.trash_plan(None).unwrap();
    assert_eq!(asked, std::slice::from_ref(&a));
    p.move_to_trash(std::slice::from_ref(&b)).unwrap();
    assert_eq!(p.delete_planned(None, &asked), Err(StoreError::Changed));

    p.restore_from_trash(std::slice::from_ref(&a)).unwrap();
    assert_eq!(p.trash_plan(None).unwrap().len(), asked.len());
    assert_eq!(p.delete_planned(None, &asked), Err(StoreError::Changed));

    let ids = std::slice::from_ref(&b);
    let asked = p.trash_plan(Some(ids)).unwrap();
    p.items.get_mut(&c).unwrap().parent = Some(b.clone());
    p.rebuild_children();
    assert_eq!(p.delete_planned(Some(ids), &asked), Err(StoreError::Changed));
    for (id, text) in [(&a, "消す"), (&b, "あとから"), (&c, "中へ")] {
        assert_eq!(body(&p, id), text);
    }

    let asked = p.trash_plan(Some(ids)).unwrap();
    assert_eq!(p.delete_planned(Some(ids), &asked), Ok(2));
    assert_eq!(body(&reopen(&p), &a), "消す");
}

#[test]
fn filtering_keeps_ancestors() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let ch = text(&mut p, ItemKind::Folder, "第一章", Place::LastIn(ms.clone()));
    let s1 = text(&mut p, ItemKind::Text, "雨の駅", Place::LastIn(ch.clone()));
    let s2 = text(&mut p, ItemKind::Text, "晴れ", Place::LastIn(ch.clone()));
    let s11 = text(&mut p, ItemKind::Text, "その後", Place::LastIn(s1.clone()));
    let shown = p.filtered("駅");
    assert!(shown.contains(&s1) && shown.contains(&ch) && shown.contains(&ms));
    assert!(!shown.contains(&s2) && !shown.contains(&s11), "descendants of a match are not kept");
    assert_eq!(shown.len(), 3);
    assert_eq!(p.filtered("").len(), p.items().count());
    assert!(p.filtered("無い").is_empty());
}

#[test]
fn adjacent_documents_in_tree_order() {
    let (_d, mut p) = new_project(Template::Blank);
    let (ms, research) = (p.manifest().manuscript.clone(), p.manifest().research.clone());
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    let f = text(&mut p, ItemKind::Folder, "F", Place::LastIn(ms.clone()));
    let b = text(&mut p, ItemKind::Text, "B", Place::LastIn(f.clone()));
    let c = text(&mut p, ItemKind::Text, "C", Place::LastIn(ms.clone()));
    let r = text(&mut p, ItemKind::Text, "R", Place::LastIn(research));
    assert_eq!(p.adjacent_document(&a, true), Some(b.clone()), "into the folder, past it");
    assert_eq!(p.adjacent_document(&b, true), Some(c.clone()));
    assert_eq!(p.adjacent_document(&c, false), Some(b.clone()));
    assert_eq!(p.adjacent_document(&b, false), Some(a.clone()));
    assert_eq!(p.adjacent_document(&a, false), None);
    assert_eq!(p.adjacent_document(&c, true), None, "not on into Research");
    assert_eq!(p.adjacent_document(&r, false), None);
    assert_eq!(p.adjacent_document(&f, true), Some(b), "from a folder shown alone");
}

fn batch(paths: &[PathBuf]) -> crate::watch::Batch {
    crate::watch::Batch { paths: paths.iter().cloned().collect(), everything: false }
}

fn rescan(paths: &[PathBuf], p: &mut Project) -> Rescan {
    let scan = p.scanner().scan(&batch(paths));
    p.apply_scan(scan)
}

fn index_document(root: &Path) -> toml_edit::DocumentMut {
    fs::read_to_string(root.join(MANIFEST)).unwrap().parse().unwrap()
}

fn row(root: &Path, id: &ItemId) -> String {
    index_document(root)["items"]
        .as_array_of_tables()
        .unwrap()
        .iter()
        .find(|t| t["id"].as_str() == Some(id.as_str()))
        .unwrap()
        .to_string()
}

fn edit_row(root: &Path, id: &ItemId, edit: impl FnOnce(&mut toml_edit::Table)) {
    let mut d = index_document(root);
    let t = d["items"]
        .as_array_of_tables_mut()
        .unwrap()
        .iter_mut()
        .find(|t| t["id"].as_str() == Some(id.as_str()))
        .unwrap();
    edit(t);
    fs::write(root.join(MANIFEST), d.to_string()).unwrap();
}

fn without_row(p: &Project, id: &ItemId) -> (PathBuf, Vec<u8>) {
    let path = p.root().join(MANIFEST);
    let bytes = fs::read(&path).unwrap();
    let mut d = index_document(p.root());
    d["items"].as_array_of_tables_mut().unwrap().retain(|t| t["id"].as_str() != Some(id.as_str()));
    fs::write(&path, d.to_string()).unwrap();
    (path, bytes)
}

fn outside_item(p: &Project, title: &str, parent: &str) -> ItemId {
    let id = ItemId::generate();
    let parent = ItemId::parse(parent).unwrap();
    let folder = if p.item(&parent).is_some() { p.item_path(&parent) } else { p.root().join("原稿/Parent") };
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(format!("{title}.txt"));
    fs::write(&path, "").unwrap();
    let mut d = index_document(p.root());
    let mut row = Item::new(id.clone(), ItemKind::Text, title, Some(parent), "W".into()).to_document().into_table();
    row["path"] = toml_edit::value(journal::relative(p.root(), &path).unwrap());
    d["items"].as_array_of_tables_mut().unwrap().push(row);
    fs::write(p.root().join(MANIFEST), d.to_string()).unwrap();
    id
}

#[test]
fn an_unreadable_folder_stays_in_recovered_with_its_children() {
    let (dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let ch = text(&mut p, ItemKind::Folder, "Ch", Place::LastIn(ms));
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ch.clone()));
    flush(&p);
    assert!(TextKind::ALL.into_iter().all(|k| !p.content_path(&ch, k).exists()), "the folder has no text");
    let kept = |p: &Project| {
        let recovered = p.recovered.clone().expect("a Recovered folder");
        assert_eq!(p.children(&recovered), [ch.clone()]);
        assert_eq!(p.children(&ch), [a.clone()], "its children stay in it");
        assert_eq!(p.repairs(), [Repair { item: ch.to_string(), kind: RepairKind::UnreadableMetadata }]);
    };

    edit_row(&dir, &ch, |row| {
        row.remove("kind");
    });
    rescan(&[dir.join(MANIFEST)], &mut p);
    kept(&p);
    drop(p);
    kept(&Project::open_unlocked(&dir, Lang::En).unwrap());
}

#[test]
fn outside_changes_are_taken() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = written(&mut p, "A", "一");
    let b = written(&mut p, "B", "二");
    let c = written(&mut p, "C", "三");
    body(&p, &a);
    let revision = p.revision();
    fs::write(p.text_path(&a), "外から変えた\n").unwrap();
    edit_row(p.root(), &b, |row| row["title"] = toml_edit::value("B from git"));
    let n = outside_item(&p, "New", ms.as_str());
    fs::remove_file(p.item_path(&c)).unwrap();
    let paths = [p.text_path(&a), p.root().join(MANIFEST), p.item_path(&ms), p.item_path(&c)];
    let r = rescan(&paths, &mut p);
    assert!(r.tree);
    assert!(p.revision() > revision);
    let mut shown = titles(&p, &ms);
    shown.sort();
    assert_eq!(shown, ["A", "B from git", "New"]);
    assert_eq!(r.removed, [c.clone()]);
    assert!(p.item(&c).is_none());
    assert!(p.repairs().is_empty(), "{:?}", p.repairs());
    assert_eq!(r.texts.len(), 1);
    assert_eq!((&r.texts[0].id, r.texts[0].kind), (&a, TextKind::Body));
    assert_eq!(r.texts[0].text, Text::Body(doc("外から変えた")));
    p.save_text(&a, doc("mine"), vec![]);
    flush(&p);
    assert_eq!(p.queue().conflicts(), [p.text_path(&a)]);
    p.resolve_conflict(&p.text_path(&a), false, None).unwrap();
    fs::write(p.text_path(&a), "また外から\n").unwrap();
    let r = rescan(&[p.text_path(&a)], &mut p);
    p.take_reload(&r.texts[0]);
    p.save_text(&a, doc("mine after the reload"), vec![]);
    flush(&p);
    assert!(p.queue().conflicts().is_empty());
    assert_eq!(body(&p, &a), "mine after the reload");
    p.rename(&n, "Renamed").unwrap();
    flush(&p);
    assert!(row(p.root(), &n).contains("Renamed"));
}

#[test]
fn own_writes_come_to_nothing() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "一");
    p.rename(&a, "A2").unwrap();
    p.save_plain(&a, TextKind::Synopsis, "あらすじ");
    flush(&p);
    let paths = [p.text_path(&a), p.content_path(&a, TextKind::Synopsis), p.root().join(MANIFEST)];
    let revision = p.revision();
    let r = rescan(&paths, &mut p);
    assert!(!r.tree && r.texts.is_empty() && r.removed.is_empty() && p.repairs().is_empty(), "{r:?}");
    assert_eq!(p.revision(), revision);
    let bytes = fs::read(p.text_path(&a)).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    fsx::write_atomic(&p.text_path(&a), &bytes).unwrap();
    assert!(rescan(&[p.text_path(&a)], &mut p).texts.is_empty());
}

#[test]
fn a_queued_body_has_the_same_blank_paragraphs_as_the_file() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "雨");
    p.save_text(&a, doc("雨\n　\n　"), vec![2]);
    assert_eq!(body(&p, &a), "雨\n　\n");
    flush(&p);
    assert_eq!(body(&p, &a), "雨\n　\n");
}

#[test]
fn pending_writes_are_not_reloaded() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "一");
    body(&p, &a);
    fs::write(p.text_path(&a), "theirs, longer\n").unwrap();
    p.save_text(&a, doc("typed"), vec![]);
    let r = rescan(&[p.text_path(&a)], &mut p);
    assert!(r.texts.is_empty());
    flush(&p);
    assert_eq!(p.queue().conflicts(), [p.text_path(&a)]);
}

#[test]
fn a_stale_scan_is_not_taken() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let b = written(&mut p, "B", "二");
    edit_row(p.root(), &b, |row| row["title"] = toml_edit::value("Theirs"));
    let scan = p.scanner().scan(&batch(&[p.root().join(MANIFEST)]));
    p.rename(&b, "Mine").unwrap();
    let _ = p.queue().flush(Duration::from_secs(5));
    let r = p.apply_scan(scan);
    assert!(!r.tree);
    assert_eq!(titles(&p, &ms), ["Mine"]);
}

#[test]
fn repairs_follow_the_tree() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let missing = ItemId::generate();
    let orphan = outside_item(&p, "Orphan", missing.as_str());
    rescan(&[p.root().join(MANIFEST)], &mut p);
    assert_eq!(p.repairs(), [Repair { item: orphan.to_string(), kind: RepairKind::ParentMissing }]);
    let recovered = p.recovered.clone().unwrap();
    assert_eq!(p.item(&orphan).unwrap().parent.as_ref(), Some(&recovered));
    assert!(p.has_unsaved_repairs());
    assert!(row(p.root(), &orphan).contains(missing.as_str()), "memory only");
    rescan(&[p.item_dir(&orphan)], &mut p);
    assert_eq!(p.repairs().len(), 1);
    let mut d = index_document(p.root());
    let mut folder =
        Item::new(missing.clone(), ItemKind::Folder, "Parent", Some(ms), "V".into()).to_document().into_table();
    folder["path"] = toml_edit::value("原稿/Parent");
    d["items"].as_array_of_tables_mut().unwrap().push(folder);
    let path = p.root().join(MANIFEST);
    fs::write(&path, d.to_string()).unwrap();
    let r = rescan(&[path], &mut p);
    assert!(r.tree && p.repairs().len() == 1);
    assert_eq!(p.item(&orphan).unwrap().parent.as_ref(), Some(&missing));
    assert!(p.item(&recovered).is_none(), "the empty Recovered folder goes");
    assert!(p.recovered.is_none());
    assert!(!p.has_unsaved_repairs());
    assert_eq!(titles(&p, &missing), ["Orphan"]);
}

#[test]
fn save_repairs_writes_them() {
    let (dir, p) = new_project(Template::Blank);
    let orphan = outside_item(&p, "Orphan", ItemId::generate().as_str());
    drop(p);
    let mut p = Project::open_unlocked(&dir, Lang::En).unwrap();
    assert!(p.has_unsaved_repairs());
    let recovered = p.recovered.clone().unwrap();
    p.update_manifest(|m| m.author = "Edited during repairs".into());
    flush(&p);
    let raw = fs::read_to_string(dir.join(MANIFEST)).unwrap();
    assert!(raw.contains("Edited during repairs"));
    assert!(!raw.contains(&format!("id = \"{recovered}\"")));
    assert!(reopen(&p).has_unsaved_repairs());
    assert_eq!(p.save_repairs(), 2, "the Recovered folder and the orphan");
    assert!(!p.has_unsaved_repairs());
    let p = reopen(&p);
    assert!(p.repairs().is_empty(), "{:?}", p.repairs());
    assert_eq!(p.item(&orphan).unwrap().parent.as_ref(), Some(&recovered));
    assert!(!p.has_unsaved_repairs());
}

#[test]
fn save_repairs_leaves_a_restored_root() {
    let (dir, p) = new_project(Template::Blank);
    let (meta, bytes) = without_row(&p, &p.manifest().research);
    drop(p);
    let mut p = Project::open_unlocked(&dir, Lang::En).unwrap();
    assert!(p.has_unsaved_repairs());
    assert_eq!(p.item(&p.manifest().research).unwrap().title, "資料");
    let restored = [bytes.as_slice(), b"# restored\n"].concat();
    fs::write(&meta, &restored).unwrap();
    p.save_repairs();
    let _ = p.queue().flush(Duration::from_secs(5));
    assert_eq!(fs::read(&meta).unwrap(), restored);
}

#[test]
fn a_root_put_back_is_taken_back() {
    let (_dir, mut p) = new_project(Template::Blank);
    let research = p.manifest().research.clone();
    let (meta, bytes) = without_row(&p, &research);
    rescan(&[meta.clone()], &mut p);
    assert!(p.has_unsaved_repairs());
    fs::write(&meta, &bytes).unwrap();
    rescan(&[meta.clone()], &mut p);
    p.save_repairs();
    let _ = p.queue().flush(Duration::from_secs(5));
    assert_eq!(fs::read(&meta).unwrap(), bytes);
    assert!(!p.has_unsaved_repairs());
}

#[test]
fn everything_is_looked_at_when_events_were_lost() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    outside_item(&p, "Unannounced", ms.as_str());
    let scan = p.scanner().scan(&crate::watch::Batch { paths: Default::default(), everything: true });
    let r = p.apply_scan(scan);
    assert!(r.tree);
    assert_eq!(titles(&p, &ms), ["Unannounced"]);
}

#[test]
fn scans_run_on_any_thread() {
    fn send<T: Send + 'static>() {}
    send::<Scanner>();
    send::<Scan>();
    send::<Reload>();
}

#[test]
fn app_assists_apply_in_full_while_the_project_uses_them() {
    let (_dir, p) = new_project(Template::Blank);
    let app = crate::settings::AssistSettings::default();
    assert!(app.warn_period);
    let path = p.root().join(MANIFEST);
    let mut d: toml_edit::DocumentMut = fs::read_to_string(&path).unwrap().parse().unwrap();
    assert_eq!(d["assists"]["use_app_defaults"].as_bool(), Some(true));
    d["assists"]["warn_period_before_bracket"] = toml_edit::value(false);
    d["assists"]["warn_period"] = toml_edit::value(false);
    fs::write(&path, d.to_string()).unwrap();

    let mut p = reopen(&p);
    assert!(p.manifest().effective_assists(&app).warn_period, "the application's 。」 warning applies");
    p.update_manifest(|m| m.use_app_assists = false);
    assert!(!p.manifest().effective_assists(&app).warn_period, "the project's override turns it off");
    p.update_manifest(|m| m.assists.as_mut().unwrap().warn_period = true);
    assert!(p.manifest().effective_assists(&app).warn_period, "and on again");
    assert!(reopen(&p).manifest().effective_assists(&app).warn_period);
}

#[test]
fn next_undo_names_a_command_until_it_is_undone() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    let b = text(&mut p, ItemKind::Text, "B", Place::LastIn(ms));
    p.rename(&b, "乙").unwrap();
    let renamed = p.next_undo();
    p.restore_snapshot(&a, &notation::read_document("一"), notation::read_document("初稿")).unwrap();
    let restored = p.next_undo();
    assert!(restored.is_some() && restored != renamed);
    flush(&p);
    p.undo().unwrap().unwrap();
    assert_eq!(p.next_undo(), renamed, "undoing the restore leaves the rename next");
    p.redo().unwrap().unwrap();
    assert!(![renamed, restored].contains(&p.next_undo()), "a redone command is a new one");
}

#[test]
fn document_target_round_trip_unknown_keys_and_undo() {
    let (dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "第一話", Place::LastIn(ms));
    let t1 = DocumentTarget::new(3000, Some(6000)).unwrap();
    let t2 = DocumentTarget::new(4000, None).unwrap();

    p.set_meta(std::slice::from_ref(&a), MetaChange::Target(Some(t1))).unwrap();
    assert_eq!(p.item(&a).unwrap().target, Some(t1));
    flush(&p);

    let path = p.root().join(MANIFEST);
    let raw = fs::read_to_string(&path).unwrap();
    assert!(
        raw.contains("[items.target]") && raw.contains("chars = 3000") && raw.contains("max_chars = 6000"),
        "{raw}"
    );
    fs::write(&path, raw.replace("max_chars = 6000", "max_chars = 6000\nfuture_field = \"keep\"")).unwrap();

    let mut p = Project::open_unlocked(&dir, Lang::En).unwrap();
    assert_eq!(p.item(&a).unwrap().target, Some(t1));

    p.set_meta(std::slice::from_ref(&a), MetaChange::Target(Some(t2))).unwrap();
    flush(&p);
    let raw = fs::read_to_string(&path).unwrap();
    assert!(raw.contains("chars = 4000") && !raw.contains("max_chars") && raw.contains("future_field = \"keep\""), "{raw}");

    p.undo().unwrap().unwrap();
    assert_eq!(p.item(&a).unwrap().target, Some(t1));
    p.redo().unwrap().unwrap();
    assert_eq!(p.item(&a).unwrap().target, Some(t2));

    p.set_meta(std::slice::from_ref(&a), MetaChange::Target(None)).unwrap();
    assert_eq!(p.item(&a).unwrap().target, None);
    flush(&p);
    let raw = fs::read_to_string(&path).unwrap();
    assert!(!raw.contains("[items.target]"), "{raw}");
    assert_eq!(reopen(&p).item(&a).unwrap().target, None);

    p.undo().unwrap().unwrap();
    assert_eq!(p.item(&a).unwrap().target, Some(t2));
}

#[test]
fn target_chars_keeps_each_upper_limit_that_still_fits() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "a", Place::LastIn(ms.clone()));
    let b = text(&mut p, ItemKind::Text, "b", Place::LastIn(ms.clone()));
    let c = text(&mut p, ItemKind::Text, "c", Place::LastIn(ms));
    p.set_meta(std::slice::from_ref(&a), MetaChange::Target(DocumentTarget::new(1000, Some(5000)))).unwrap();
    p.set_meta(std::slice::from_ref(&b), MetaChange::Target(DocumentTarget::new(2000, Some(3000)))).unwrap();
    let all = [a.clone(), b.clone(), c.clone()];

    p.set_meta(&all, MetaChange::TargetChars(4000)).unwrap();
    assert_eq!(p.item(&a).unwrap().target, DocumentTarget::new(4000, Some(5000)));
    assert_eq!(p.item(&b).unwrap().target, DocumentTarget::new(4000, None));
    assert_eq!(p.item(&c).unwrap().target, DocumentTarget::new(4000, None));

    p.undo().unwrap().unwrap();
    assert_eq!(p.item(&a).unwrap().target, DocumentTarget::new(1000, Some(5000)));
    assert_eq!(p.item(&b).unwrap().target, DocumentTarget::new(2000, Some(3000)));
    assert_eq!(p.item(&c).unwrap().target, None);

    p.set_meta(&all, MetaChange::TargetMax(Some(1500))).unwrap();
    assert_eq!(p.item(&a).unwrap().target, DocumentTarget::new(1000, Some(1500)));
    assert_eq!(p.item(&b).unwrap().target, DocumentTarget::new(2000, None));
    assert_eq!(p.item(&c).unwrap().target, None);
    p.undo().unwrap().unwrap();
    assert_eq!(p.item(&b).unwrap().target, DocumentTarget::new(2000, Some(3000)));
    p.set_meta(&all, MetaChange::TargetMax(None)).unwrap();
    assert_eq!(p.item(&a).unwrap().target, DocumentTarget::new(1000, None));
    assert_eq!(p.item(&b).unwrap().target, DocumentTarget::new(2000, None));

    p.set_meta(&all, MetaChange::TargetChars(0)).unwrap();
    assert!(all.iter().all(|id| p.item(id).unwrap().target.is_none()));
}

#[test]
fn item_custom_toml_round_trip_unknown_non_scalars_and_empty_table_removal() {
    let day = crate::timestamp::Day::from_calendar_date(1998, time::Month::July, 21).unwrap();
    let f_text = CustomField { id: "cf-text".into(), name: "メモ".into(), kind: CustomFieldKind::Text };
    let f_num = CustomField { id: "cf-num".into(), name: "話数".into(), kind: CustomFieldKind::Number };
    let f_date = CustomField { id: "cf-date".into(), name: "日付".into(), kind: CustomFieldKind::Date };
    let f_check = CustomField { id: "cf-check".into(), name: "済".into(), kind: CustomFieldKind::Checkbox };
    let f_choice = CustomField {
        id: "cf-choice".into(),
        name: "場所".into(),
        kind: CustomFieldKind::Choice(vec![ChoiceOption { id: "opt-01".into(), name: "京都".into(), color: None }]),
    };

    let raw = "\
kind = \"text\"
title = \"第一話\"
order = \"V\"

[custom]
cf-text = \"雨の夜\"
cf-num = 42.5
cf-date = 1998-07-21
cf-check = true
cf-choice = \"opt-01\"
future_array = [1, 2, 3]
future_table = { nested = \"keep\" }
";
    let mut it = Item::from_toml(ItemId::parse("a").unwrap(), raw).unwrap();
    assert_eq!(it.custom_value(&f_text), Some(CustomValue::Text("雨の夜".into())));
    assert_eq!(it.custom_value(&f_num), Some(CustomValue::Number(CustomNumber::new(42.5).unwrap())));
    assert_eq!(it.custom_value(&f_date), Some(CustomValue::Date(day)));
    assert_eq!(it.custom_value(&f_check), Some(CustomValue::Checkbox(true)));
    assert_eq!(it.custom_value(&f_choice), Some(CustomValue::Choice("opt-01".into())));

    let wrong = CustomField { id: "cf-num".into(), name: "wrong".into(), kind: CustomFieldKind::Text };
    assert_eq!(it.custom_value(&wrong), None);
    let bad_opt = CustomField {
        id: "cf-choice".into(),
        name: "場所".into(),
        kind: CustomFieldKind::Choice(vec![ChoiceOption { id: "opt-99".into(), name: "大阪".into(), color: None }]),
    };
    assert_eq!(it.custom_value(&bad_opt), None);

    // Removing a parsed scalar deletes it from [custom] while preserving non-scalar keys.
    it.custom.remove("cf-text");
    let out = it.to_toml();
    assert!(!out.contains("cf-text"), "{out}");
    assert!(out.contains("cf-date = 1998-07-21"), "{out}");
    assert!(out.contains("future_array = [1, 2, 3]"), "{out}");
    assert!(out.contains("nested = \"keep\""), "{out}");

    // Removing all scalars when no unknown keys exist drops [custom] completely.
    let plain_raw = "kind = \"text\"\ntitle = \"A\"\norder = \"V\"\n[custom]\ncf-num = 10\n";
    let mut it2 = Item::from_toml(ItemId::parse("b").unwrap(), plain_raw).unwrap();
    assert_eq!(it2.custom_value(&f_num), Some(CustomValue::Number(CustomNumber::new(10.0).unwrap())));
    it2.custom.clear();
    let out2 = it2.to_toml();
    assert!(!out2.contains("[custom]"), "{out2}");
}

#[test]
fn custom_fields_crud_validation_normalization_undo_duplicate_and_merge() {
    let (_dir, mut p) = new_project(Template::Blank);
    let a = written(&mut p, "A", "本文A");
    let b = written(&mut p, "B", "本文B");
    let c = written(&mut p, "C", "本文C");

    assert_eq!(p.add_custom_field("   ", CustomFieldType::Text), Err(StoreError::EmptyName));
    let f_text = p.add_custom_field("  メモ ", CustomFieldType::Text).unwrap();
    assert_eq!(p.add_custom_field("メモ", CustomFieldType::Number), Err(StoreError::NameTaken));
    let f_num = p.add_custom_field("話数", CustomFieldType::Number).unwrap();
    let f_date = p.add_custom_field("作中日付", CustomFieldType::Date).unwrap();
    let f_check = p.add_custom_field("校正済", CustomFieldType::Checkbox).unwrap();
    let f_choice = p.add_custom_field("場所", CustomFieldType::Choice).unwrap();

    assert_eq!(p.add_choice_option(&f_text, "x", None), Err(StoreError::UnknownValue));
    assert_eq!(p.add_choice_option(&f_choice, "  ", None), Err(StoreError::EmptyName));
    let opt1 = p.add_choice_option(&f_choice, "京都", Some("#8E6FD8")).unwrap();
    assert_eq!(p.add_choice_option(&f_choice, "京都", None), Err(StoreError::NameTaken));
    let opt2 = p.add_choice_option(&f_choice, "東京", Some("  ")).unwrap();
    assert_eq!(p.manifest().custom_field(&f_choice).unwrap().option(&opt2).unwrap().color, None);

    assert_eq!(set_custom(&mut p, &a, "nope", CustomValue::Text("x".into())), Err(StoreError::UnknownValue));
    assert_eq!(set_custom(&mut p, &a, &f_num, CustomValue::Text("42".into())), Err(StoreError::UnknownValue));
    assert_eq!(set_custom(&mut p, &a, &f_choice, CustomValue::Choice("missing".into())), Err(StoreError::UnknownValue));

    // Normalization: Text collapses newlines; empty/whitespace removes; Checkbox(false) removes.
    let day = crate::timestamp::Day::from_calendar_date(2001, time::Month::April, 5).unwrap();
    set_custom(&mut p, &a, &f_text, CustomValue::Text("一行目\r\n二行目\n三行目".into())).unwrap();
    assert_eq!(p.item(&a).unwrap().custom.get(&f_text), Some(&CustomScalar::Str("一行目 二行目 三行目".into())));

    set_custom(&mut p, &a, &f_num, CustomValue::Number(CustomNumber::new(12.5).unwrap())).unwrap();
    set_custom(&mut p, &a, &f_date, CustomValue::Date(day)).unwrap();
    set_custom(&mut p, &a, &f_check, CustomValue::Checkbox(true)).unwrap();
    set_custom(&mut p, &a, &f_choice, CustomValue::Choice(opt1.clone())).unwrap();
    set_custom(&mut p, &b, &f_choice, CustomValue::Choice(opt2.clone())).unwrap();
    set_custom(&mut p, &c, &f_choice, CustomValue::Choice(opt1.clone())).unwrap();

    set_custom(&mut p, &a, &f_check, CustomValue::Checkbox(false)).unwrap();
    assert!(!p.item(&a).unwrap().custom.contains_key(&f_check));
    p.undo().unwrap().unwrap();
    assert_eq!(p.item(&a).unwrap().custom.get(&f_check), Some(&CustomScalar::Bool(true)));
    p.redo().unwrap().unwrap();
    assert!(!p.item(&a).unwrap().custom.contains_key(&f_check));
    p.undo().unwrap().unwrap();

    set_custom(&mut p, &b, &f_text, CustomValue::Text("  \n  ".into())).unwrap();
    assert!(!p.item(&b).unwrap().custom.contains_key(&f_text));

    let dup_out = copy(&mut p, std::slice::from_ref(&a), |it| format!("{} copy", it.title)).unwrap();
    let dup_id = dup_out.subject.unwrap();
    assert_eq!(p.item(&dup_id).unwrap().custom, p.item(&a).unwrap().custom);

    let plan = p.merge_plan(&[a.clone(), dup_id.clone()]).unwrap();
    set_custom(&mut p, &dup_id, &f_num, CustomValue::Number(CustomNumber::new(999.0).unwrap())).unwrap();
    merge(&mut p, &plan);
    assert_eq!(p.item(&a).unwrap().custom.get(&f_num), Some(&CustomScalar::Number(CustomNumber::new(12.5).unwrap())));

    // Trashed items count toward usage (dup_id is in trash after merge).
    assert_eq!(p.custom_field_usage(&f_choice), 4);
    assert_eq!(p.choice_option_usage(&f_choice, &opt1), 3);
    assert_eq!(p.choice_option_usage(&f_choice, &opt2), 1);
    assert_eq!(p.choice_option_usage(&f_text, &opt1), 0);

    flush(&p);
    let a_bytes_before = row(p.root(), &a);
    p.rename_custom_field(&f_text, "あらすじメモ").unwrap();
    assert_eq!(p.rename_custom_field(&f_text, "話数"), Err(StoreError::NameTaken));
    assert_eq!(p.rename_custom_field(&f_text, " "), Err(StoreError::EmptyName));
    assert_eq!(p.rename_custom_field("nope", "x"), Err(StoreError::UnknownValue));
    p.move_custom_field(&f_choice, 0).unwrap();
    p.rename_choice_option(&f_choice, &opt1, "平安京").unwrap();
    p.recolor_choice_option(&f_choice, &opt1, None).unwrap();
    p.recolor_choice_option(&f_choice, &opt2, Some("#4FA36B")).unwrap();
    p.move_choice_option(&f_choice, &opt2, 0).unwrap();
    flush(&p);
    assert_eq!(row(p.root(), &a), a_bytes_before);

    p.remove_choice_option(&f_choice, &opt1).unwrap();
    assert!(p.undo().is_none(), "journaled choice option removal clears undo");
    let q = reopen(&p);
    assert_eq!(q.manifest().custom_fields[0].id, f_choice);
    assert_eq!(q.manifest().custom_field(&f_choice).unwrap().kind.options().len(), 1);
    assert_eq!(q.manifest().custom_field(&f_choice).unwrap().kind.options()[0].id, opt2);
    assert!(!q.item(&a).unwrap().custom.contains_key(&f_choice));
    assert!(!q.item(&c).unwrap().custom.contains_key(&f_choice));
    assert!(!q.item(&dup_id).unwrap().custom.contains_key(&f_choice));
    assert_eq!(q.item(&b).unwrap().custom.get(&f_choice), Some(&CustomScalar::Str(opt2.clone())));

    // Journaled delete of a custom field removes it from manifest and all items (including trashed).
    let mut p = q;
    p.remove_custom_field(&f_num).unwrap();
    assert_eq!(p.remove_custom_field(&f_num), Err(StoreError::UnknownValue));
    let q = reopen(&p);
    assert!(q.manifest().custom_field(&f_num).is_none());
    assert!(!q.item(&a).unwrap().custom.contains_key(&f_num));
    assert!(!q.item(&dup_id).unwrap().custom.contains_key(&f_num));
    assert_eq!(q.item(&a).unwrap().custom.get(&f_text), Some(&CustomScalar::Str("一行目 二行目 三行目".into())));
    assert!(q.repairs().is_empty());
}

#[test]
fn interrupted_remove_custom_field_recovers() {
    crash_at_every_step(
        || {
            let (dir, mut p) = new_project(Template::Blank);
            let a = written(&mut p, "A", "一");
            let b = written(&mut p, "B", "二");
            let field = p.add_custom_field("話数", CustomFieldType::Number).unwrap();
            p.set_meta(
                &[a.clone(), b.clone()],
                MetaChange::Custom { field: field.clone(), value: Some(CustomValue::Number(CustomNumber::new(7.0).unwrap())) },
            )
            .unwrap();
            flush(&p);
            drop(p);
            (dir, (a, b, field))
        },
        |p, (_, _, field)| {
            p.remove_custom_field(field).unwrap();
        },
        |n, q, (a, b, field), _| {
            assert_eq!((body(q, a), body(q, b)), ("一".into(), "二".into()), "step {n}");
            if q.manifest().custom_field(field).is_none() {
                assert!(!q.item(a).unwrap().custom.contains_key(field), "step {n}");
                assert!(!q.item(b).unwrap().custom.contains_key(field), "step {n}");
                true
            } else {
                assert!(q.item(a).unwrap().custom.contains_key(field), "step {n}");
                assert!(q.item(b).unwrap().custom.contains_key(field), "step {n}");
                false
            }
        },
    );
}

#[test]
fn card_positions_toml_round_trip_validation_and_unknown_key_preservation() {
    assert_eq!(CardPos::new(f64::NAN, 1.0), None);
    assert_eq!(CardPos::new(1.0, f64::INFINITY), None);
    assert_eq!(CardPos::new(f64::NEG_INFINITY, 0.0), None);
    assert_eq!(CardPos::from_f32(f32::NAN, 0.0), None);
    assert_eq!(CardPos::from_f32(0.0, f32::INFINITY), None);

    let z1 = CardPos::new(-0.0, -0.0).unwrap();
    let z2 = CardPos::from_f32(0.0, 0.0).unwrap();
    assert_eq!(z1, z2);
    assert_eq!(z1.x().to_bits(), 0.0f64.to_bits());
    assert_eq!(z1.y().to_bits(), 0.0f64.to_bits());
    assert_eq!((z1.x_f32(), z1.y_f32()), (0.0, 0.0));

    let raw = r#"
kind = "text"
title = "Scene"
order = "V"

[card]
future_flag = true

[card.c1]
x = 120
y = 340
pinned = true

[card.c2]
x = 10.5
y = -20.25

[card."collection:user:col-01"]
x = 0.0
y = 50.0

[card.c_invalid]
x = nan
y = 10.0

[card.c_incomplete]
x = 10.0
note = "keep"
"#;
    let mut it = Item::from_toml(ItemId::parse("item1").unwrap(), raw).unwrap();
    assert_eq!(it.card_boards.len(), 3);
    assert_eq!(it.card_position("c1"), Some(CardPos::new(120.0, 340.0).unwrap()));
    assert_eq!(it.card_position("c2"), Some(CardPos::new(10.5, -20.25).unwrap()));
    assert_eq!(
        it.card_position("collection:user:col-01"),
        Some(CardPos::new(0.0, 50.0).unwrap())
    );
    assert!(!it.card_boards.contains_key("c_invalid"));
    assert!(!it.card_boards.contains_key("c_incomplete"));

    it.card_boards.entry("c1".into()).or_default().pos = Some(CardPos::new(200.0, 400.0).unwrap());
    it.card_boards.remove("c2");
    it.card_boards.entry("c3".into()).or_default().pos = Some(CardPos::new(15.0, 25.0).unwrap());

    let out1 = it.to_toml();
    assert!(out1.contains("future_flag = true"), "{out1}");
    assert!(out1.contains("pinned = true"), "{out1}");
    assert!(out1.contains("note = \"keep\""), "{out1}");
    assert!(out1.contains("c_invalid"), "{out1}");
    assert!(!out1.contains("[card.c2]"), "{out1}");

    let reparsed = Item::from_toml(ItemId::parse("item1").unwrap(), &out1).unwrap();
    assert_eq!(reparsed.card_boards, it.card_boards);
    assert_eq!(reparsed.to_toml(), out1);

    let mut it2 = reparsed;
    it2.card_boards.remove("c1");
    let out2 = it2.to_toml();
    assert!(out2.contains("pinned = true"), "{out2}");
    let reparsed2 = Item::from_toml(ItemId::parse("item1").unwrap(), &out2).unwrap();
    assert!(!reparsed2.card_boards.contains_key("c1"));

    let mut clean = Item::from_toml(
        ItemId::parse("item2").unwrap(),
        "kind = \"text\"\ntitle = \"Clean\"\norder = \"V\"\n[card.k1]\nx = 1.0\ny = 2.0\n",
    )
    .unwrap();
    assert_eq!(clean.card_boards.len(), 1);
    clean.card_boards.clear();
    let empty_out = clean.to_toml();
    assert!(!empty_out.contains("[card"), "{empty_out}");
}

#[test]
fn card_links_tolerate_missing_targets_bad_records_and_future_attributes() {
    let raw = r#"
kind = "text"
title = "Night"
order = "V"
[card.plot]
note = "unknown"
links = [
  { to = "source" },
  { to = "../invalid" },
  { to = "missing", label = "  同級生  ", future = true },
  { to = "missing", label = "duplicate" },
  { to = "second" },
  { label = "incomplete" },
]
[card.cast]
x = -2
y = 3
links = [{ to = "second", label = "親友" }]
"#;
    let source = ItemId::parse("source").unwrap();
    let missing = ItemId::parse("missing").unwrap();
    let second = ItemId::parse("second").unwrap();
    let mut item = Item::from_toml(source.clone(), raw).unwrap();
    assert_eq!(item.card_position("plot"), None);
    assert_eq!(item.card_boards["plot"].links.len(), 2);
    assert_eq!(item.card_link("plot", &missing).unwrap().label, "同級生");
    assert_eq!(item.card_link("plot", &second).unwrap().label, "");
    assert_eq!(item.card_link("cast", &second).unwrap().label, "親友");
    item.set_card_link("plot", &missing, Some("幼なじみ"));
    item.set_card_link("cast", &second, None);
    let output = item.to_toml();
    assert!(output.contains("future = true"), "{output}");
    let mut back = Item::from_toml(source.clone(), &output).unwrap();
    assert_eq!(back.card_boards, item.card_boards);
    assert_eq!(back.card_position("cast"), CardPos::new(-2.0, 3.0));
    assert!(back.card_link("cast", &second).is_none());
    back.set_card_link("plot", &missing, None);
    back.set_card_link("plot", &second, None);
    let output = back.to_toml();
    assert!(output.contains("note = \"unknown\""));
    assert!(!output.contains("links"));
    assert_eq!(Item::from_toml(source, &output).unwrap().card_boards, back.card_boards);
}

#[test]
fn card_links_are_directional_board_local_and_atomic_in_history() {
    use CardLinkChange::{Remove, Reverse, Set};
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let board = ms.as_str();
    let other = "collection:user:cast";
    let a = written(&mut p, "A", "");
    let b = written(&mut p, "B", "");
    let pos = CardPos::new(13.0, -5.0).unwrap();
    p.set_card_positions(board, &[(a.clone(), pos)]).unwrap();
    let before = p.revision();
    assert_eq!(p.change_card_link(board, &a, &a, Set("self".into())), Err(StoreError::BadPlace));
    assert_eq!(p.change_card_link(board, &a, &ItemId::generate(), Set("".into())), Err(StoreError::NoSuchItem));
    assert_eq!(p.change_card_link(board, &ItemId::generate(), &a, Remove), Err(StoreError::NoSuchItem));
    assert_eq!(p.revision(), before);
    p.change_card_link(board, &a, &b, Set("".into())).unwrap();
    let added = p.next_undo();
    p.change_card_link(board, &a, &b, Set("".into())).unwrap();
    assert_eq!(p.next_undo(), added);
    assert_eq!(p.item(&a).unwrap().card_boards[board].links.len(), 1);
    p.change_card_link(board, &a, &b, Set("翌日".into())).unwrap();
    p.undo().unwrap().unwrap();
    assert_eq!(p.item(&a).unwrap().card_link(board, &b).unwrap().label, "");
    p.redo().unwrap().unwrap();
    p.change_card_link(other, &a, &b, Set("姉妹".into())).unwrap();
    p.change_card_link(board, &a, &b, Reverse).unwrap();
    let rev = p.revision();
    p.change_card_link(board, &a, &b, Reverse).unwrap();
    assert_eq!(p.revision(), rev, "replaying the command never flips it back");
    let q = reopen(&p);
    assert_eq!(q.item(&a).unwrap().card_position(board), Some(pos));
    assert_eq!(q.item(&b).unwrap().card_position(board), None);
    assert!(q.item(&a).unwrap().card_link(board, &b).is_none());
    assert_eq!(q.item(&b).unwrap().card_link(board, &a).unwrap().label, "翌日");
    assert_eq!(q.item(&a).unwrap().card_link(other, &b).unwrap().label, "姉妹");
    p.undo().unwrap().unwrap();
    assert_eq!(p.item(&a).unwrap().card_link(board, &b).unwrap().label, "翌日");
    assert!(!p.item(&b).unwrap().card_boards.contains_key(board));
    p.redo().unwrap().unwrap();
    p.change_card_link(board, &a, &b, Set("前日".into())).unwrap();
    let rev = p.revision();
    assert_eq!(p.change_card_link(board, &a, &b, Reverse), Err(StoreError::Changed));
    assert_eq!(p.revision(), rev, "a reciprocal arrow must never be overwritten");
    p.change_card_link(board, &b, &a, Remove).unwrap();
    let removed = p.next_undo();
    p.change_card_link(board, &b, &a, Remove).unwrap();
    assert_eq!(p.next_undo(), removed);
    assert!(reopen(&p).item(&b).unwrap().card_boards.is_empty());
    p.undo().unwrap().unwrap();
    assert_eq!(p.item(&b).unwrap().card_link(board, &a).unwrap().label, "翌日");
}

#[test]
fn card_links_in_project_templates_remap_both_directions_and_omit_excluded_items() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = written(&mut p, "A", "");
    let b = written(&mut p, "B", "");
    let c = written(&mut p, "C", "");
    let col = p.create_collection("Cast", None, CollectionKind::Rules {
        match_mode: MatchMode::All,
        rules: vec![Rule::Names { page: a.clone() }],
    }).unwrap();
    let collection = format!("collection:user:{col}");
    for (board, from, to, label) in [
        (ms.as_str(), &a, &b, "later"),
        (ms.as_str(), &b, &a, "earlier"),
        (&collection, &a, &b, "sisters"),
        (ms.as_str(), &a, &c, "secret"),
    ] {
        p.change_card_link(board, from, to, CardLinkChange::Set(label.into())).unwrap();
    }
    let options = CaptureOptions { contents: HashSet::from([a.clone(), b.clone()]), ..Default::default() };
    let template = p.capture_project("Cast", "", &options, &HashMap::new()).unwrap();
    let raw = toml::to_string(&template).unwrap();
    for private in [a.as_str(), b.as_str(), c.as_str(), ms.as_str(), "secret"] {
        assert!(!raw.contains(private), "template leaked {private}");
    }
    let dir = tmp();
    let folder = template.create(&dir, "New", WritingMode::Vertical, Lang::En).unwrap();
    let copy = Project::open_unlocked(&folder, Lang::En).unwrap();
    let a = copy.items().find(|it| it.title == "A").unwrap();
    let b = copy.items().find(|it| it.title == "B").unwrap();
    let board = copy.manifest().manuscript.as_str();
    assert_eq!(a.card_link(board, &b.id).unwrap().label, "later");
    assert_eq!(b.card_link(board, &a.id).unwrap().label, "earlier");
    assert_eq!(a.card_link(&collection, &b.id).unwrap().label, "sisters");
    let options = CaptureOptions { collections: false, ..options };
    let no_collections = p.capture_project("Cast", "", &options, &HashMap::new()).unwrap();
    assert!(!toml::to_string(&no_collections).unwrap().contains("sisters"));
}

#[test]
fn set_card_positions_persists_validates_and_undoes() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    let b = text(&mut p, ItemKind::Text, "B", Place::LastIn(ms.clone()));
    let missing = ItemId::generate();

    let pos_a = CardPos::new(100.0, 200.0).unwrap();
    let pos_b = CardPos::new(350.5, 200.0).unwrap();

    assert_eq!(
        p.set_card_positions(ms.as_str(), &[(a.clone(), pos_a), (missing, pos_b)]),
        Err(StoreError::NoSuchItem)
    );
    assert!(p.item(&a).unwrap().card_boards.is_empty());

    let rev0 = p.revision();
    p.set_card_positions(ms.as_str(), &[(a.clone(), pos_a), (b.clone(), pos_b)]).unwrap();
    assert!(p.revision() > rev0);
    assert_eq!(p.item(&a).unwrap().card_position(ms.as_str()), Some(pos_a));
    assert_eq!(p.item(&b).unwrap().card_position(ms.as_str()), Some(pos_b));

    let rev1 = p.revision();
    let undo_id = p.next_undo();
    p.set_card_positions(ms.as_str(), &[(a.clone(), pos_a), (b.clone(), pos_b)]).unwrap();
    assert_eq!(p.revision(), rev1);
    assert_eq!(p.next_undo(), undo_id);

    let q = reopen(&p);
    assert_eq!(q.item(&a).unwrap().card_position(ms.as_str()), Some(pos_a));
    assert_eq!(q.item(&b).unwrap().card_position(ms.as_str()), Some(pos_b));

    p.undo().unwrap().unwrap();
    assert!(p.item(&a).unwrap().card_boards.is_empty());
    assert!(p.item(&b).unwrap().card_boards.is_empty());
    p.redo().unwrap().unwrap();
    assert_eq!(p.item(&a).unwrap().card_position(ms.as_str()), Some(pos_a));
    assert_eq!(p.item(&b).unwrap().card_position(ms.as_str()), Some(pos_b));
}

#[test]
fn reorder_children_validates_reorders_and_undoes() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let trash = p.manifest().trash.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    let b = text(&mut p, ItemKind::Text, "B", Place::LastIn(ms.clone()));
    let c = text(&mut p, ItemKind::Text, "C", Place::LastIn(ms.clone()));
    let res = p.manifest().research.clone();
    let outside = text(&mut p, ItemKind::Text, "Outside", Place::LastIn(res));

    assert_eq!(p.reorder_children(&ItemId::generate(), &[]), Err(StoreError::NoSuchItem));
    assert_eq!(p.reorder_children(&trash, &[]), Err(StoreError::InTrash));
    assert_eq!(p.reorder_children(&ms, &[a.clone(), b.clone()]), Err(StoreError::Changed));
    assert_eq!(p.reorder_children(&ms, &[a.clone(), a.clone(), b.clone()]), Err(StoreError::Changed));
    assert_eq!(p.reorder_children(&ms, &[a.clone(), b.clone(), outside]), Err(StoreError::Changed));

    let rev0 = p.revision();
    let undo0 = p.next_undo();
    p.reorder_children(&ms, &[a.clone(), b.clone(), c.clone()]).unwrap();
    assert_eq!(p.revision(), rev0);
    assert_eq!(p.next_undo(), undo0);

    p.reorder_children(&ms, &[c.clone(), a.clone(), b.clone()]).unwrap();
    assert_eq!(p.children(&ms), &[c.clone(), a.clone(), b.clone()]);

    let q = reopen(&p);
    assert_eq!(q.children(&ms), &[c.clone(), a.clone(), b.clone()]);

    p.undo().unwrap().unwrap();
    assert_eq!(p.children(&ms), &[a.clone(), b.clone(), c.clone()]);
    p.redo().unwrap().unwrap();
    assert_eq!(p.children(&ms), &[c, a, b]);
}

#[test]
fn move_and_set_meta_is_atomic_with_single_undo() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    let b = text(&mut p, ItemKind::Text, "B", Place::LastIn(ms.clone()));
    let c = text(&mut p, ItemKind::Text, "C", Place::LastIn(ms.clone()));
    let lbl = p.manifest().labels[0].id.clone();
    let kw = p.add_value(ValueKind::Keyword, "Action", "#5B8DEF");

    assert_eq!(
        p.move_and_set_meta(
            std::slice::from_ref(&c),
            Some(Place::Before(a.clone())),
            &[MetaChange::Label(Some("no-such-label".into()))],
        ),
        Err(StoreError::UnknownValue)
    );
    assert_eq!(p.children(&ms), &[a.clone(), b.clone(), c.clone()]);
    assert_eq!(p.item(&c).unwrap().label, None);

    p.move_and_set_meta(
        std::slice::from_ref(&c),
        Some(Place::Before(a.clone())),
        &[MetaChange::Label(Some(lbl.clone())), MetaChange::AddKeyword(kw.clone())],
    )
    .unwrap();
    assert_eq!(p.children(&ms), &[c.clone(), a.clone(), b.clone()]);
    assert_eq!(p.item(&c).unwrap().label.as_deref(), Some(lbl.as_str()));
    assert_eq!(p.item(&c).unwrap().keywords, vec![kw.clone()]);

    p.undo().unwrap().unwrap();
    assert_eq!(p.children(&ms), &[a.clone(), b.clone(), c.clone()]);
    assert_eq!(p.item(&c).unwrap().label, None);
    assert!(p.item(&c).unwrap().keywords.is_empty());

    p.redo().unwrap().unwrap();
    assert_eq!(p.children(&ms), &[c.clone(), a, b]);
    assert_eq!(p.item(&c).unwrap().label.as_deref(), Some(lbl.as_str()));
    assert_eq!(p.item(&c).unwrap().keywords, vec![kw]);

    p.move_and_set_meta(std::slice::from_ref(&c), None, &[MetaChange::Label(None)]).unwrap();
    assert_eq!(p.item(&c).unwrap().label, None);
}

fn manual(p: &mut Project, items: &[ItemId]) -> String {
    p.create_collection("M", None, CollectionKind::Manual { items: items.to_vec() }).unwrap()
}

#[test]
fn collection_membership_undo_and_redo() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    let b = text(&mut p, ItemKind::Text, "B", Place::LastIn(ms.clone()));
    let c = text(&mut p, ItemKind::Text, "C", Place::LastIn(ms.clone()));
    let col = manual(&mut p, &[a.clone(), b.clone()]);

    assert_eq!(p.add_to_collection(&col, std::slice::from_ref(&c)).unwrap(), 1);
    p.reorder_collection_items(&col, &[c.clone(), a.clone(), b.clone()]).unwrap();
    assert_eq!(p.remove_from_collection(&col, std::slice::from_ref(&a)).unwrap(), 1);
    assert_eq!(p.manual_collection_members(&col), [c.clone(), b.clone()]);

    let steps = [vec![c.clone(), a.clone(), b.clone()], vec![a.clone(), b.clone(), c.clone()], vec![a.clone(), b.clone()]];
    for members in &steps {
        p.undo().unwrap().unwrap();
        assert_eq!(&p.manual_collection_members(&col), members);
        assert_eq!(&reopen(&p).manual_collection_members(&col), members);
    }
    for members in steps.iter().rev().skip(1) {
        p.redo().unwrap().unwrap();
        assert_eq!(&p.manual_collection_members(&col), members);
    }
    p.redo().unwrap().unwrap();
    assert_eq!(p.manual_collection_members(&col), [c.clone(), b.clone()]);
    assert_eq!(reopen(&p).manual_collection_members(&col), [c, b]);
}

#[test]
fn place_in_collection_is_one_step() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    let b = text(&mut p, ItemKind::Text, "B", Place::LastIn(ms.clone()));
    let c = text(&mut p, ItemKind::Text, "C", Place::LastIn(ms.clone()));
    let col = manual(&mut p, &[a.clone(), b.clone()]);
    let lbl = p.manifest().labels[0].id.clone();
    let dropped = [b.clone(), c.clone()];

    let unknown = MetaChange::Label(Some("no-such-label".into()));
    assert_eq!(
        p.place_in_collection(&col, &dropped, &[b.clone(), c.clone(), a.clone()], std::slice::from_ref(&unknown)),
        Err(StoreError::UnknownValue)
    );
    assert_eq!(p.manual_collection_members(&col), [a.clone(), b.clone()]);

    let label = MetaChange::Label(Some(lbl.clone()));
    let added = p.place_in_collection(&col, &dropped, &[b.clone(), c.clone(), a.clone()], &[label]).unwrap();
    assert_eq!(added, 1);
    let done = |p: &Project| {
        assert_eq!(p.manual_collection_members(&col), [b.clone(), c.clone(), a.clone()]);
        assert!(dropped.iter().all(|id| p.item(id).unwrap().label.as_deref() == Some(lbl.as_str())));
    };
    done(&p);
    done(&reopen(&p));

    p.undo().unwrap().unwrap();
    let undone = |p: &Project| {
        assert_eq!(p.manual_collection_members(&col), [a.clone(), b.clone()]);
        assert!(dropped.iter().all(|id| p.item(id).unwrap().label.is_none()));
    };
    undone(&p);
    undone(&reopen(&p));
    p.redo().unwrap().unwrap();
    done(&p);
}

#[test]
fn collection_undo_refused_after_the_collection_changed() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    let b = text(&mut p, ItemKind::Text, "B", Place::LastIn(ms.clone()));
    let col = manual(&mut p, &[a.clone(), b.clone()]);

    p.reorder_collection_items(&col, &[b.clone(), a.clone()]).unwrap();
    p.update_collection(&col, "M", None, CollectionKind::Manual { items: vec![a.clone()] }).unwrap();
    assert_eq!(p.undo(), Some(Err(StoreError::Changed)));
    assert_eq!(p.manual_collection_members(&col), [a.clone()]);

    p.add_to_collection(&col, std::slice::from_ref(&b)).unwrap();
    p.update_collection(&col, "M", None, CollectionKind::Rules { match_mode: MatchMode::All, rules: Vec::new() })
        .unwrap();
    assert_eq!(p.undo(), Some(Err(StoreError::Changed)));

    let other = manual(&mut p, &[a.clone(), b.clone()]);
    p.reorder_collection_items(&other, &[b.clone(), a.clone()]).unwrap();
    p.delete_collection(&other).unwrap();
    assert_eq!(p.undo(), Some(Err(StoreError::Changed)));
    assert!(p.collection(&other).is_none());

    let emptied = manual(&mut p, std::slice::from_ref(&a));
    p.remove_from_collection(&emptied, std::slice::from_ref(&a)).unwrap();
    p.delete_collection(&emptied).unwrap();
    let fresh = manual(&mut p, &[]);
    assert_ne!(fresh, emptied, "a deleted collection's ID isn't reused while undo can name it");
    assert_eq!(p.undo(), Some(Err(StoreError::Changed)));
    assert!(p.manual_collection_members(&fresh).is_empty());
}

#[test]
fn collection_ids_stay_retired_across_an_outside_reload() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms));
    manual(&mut p, &[]);
    let emptied = manual(&mut p, std::slice::from_ref(&a));
    p.remove_from_collection(&emptied, std::slice::from_ref(&a)).unwrap();
    p.delete_collection(&emptied).unwrap();
    flush(&p);
    let path = p.root().join(MANIFEST);
    let edited = fs::read_to_string(&path).unwrap().replace("name = \"M\"", "name = \"Renamed outside\"");
    fs::write(&path, edited).unwrap();
    assert!(rescan(std::slice::from_ref(&path), &mut p).tree);

    let fresh = manual(&mut p, &[]);
    assert_ne!(fresh, emptied, "a reload keeps deleted collection IDs retired");
    assert_eq!(p.undo(), Some(Err(StoreError::Changed)));
    assert!(p.manual_collection_members(&fresh).is_empty());
}

#[test]
fn trashed_members_keep_their_slots_across_collection_undo() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let a = text(&mut p, ItemKind::Text, "A", Place::LastIn(ms.clone()));
    let b = text(&mut p, ItemKind::Text, "B", Place::LastIn(ms.clone()));
    let c = text(&mut p, ItemKind::Text, "C", Place::LastIn(ms.clone()));
    let col = manual(&mut p, &[a.clone(), b.clone(), c.clone()]);

    p.move_to_trash(std::slice::from_ref(&b)).unwrap();
    p.reorder_collection_items(&col, &[c.clone(), a.clone()]).unwrap();
    assert_eq!(p.manual_collection_members(&col), [c.clone(), a.clone()]);

    p.undo().unwrap().unwrap();
    assert_eq!(p.manual_collection_members(&col), [a.clone(), c.clone()]);
    p.undo().unwrap().unwrap();
    assert_eq!(p.manual_collection_members(&col), [a.clone(), b.clone(), c.clone()]);

    p.redo().unwrap().unwrap();
    p.redo().unwrap().unwrap();
    assert_eq!(p.manual_collection_members(&col), [c.clone(), a.clone()]);
    p.restore_from_trash(std::slice::from_ref(&b)).unwrap();
    assert_eq!(p.manual_collection_members(&col), [c, b, a]);
}

fn add_image(p: &mut Project, image: NewImage) -> ItemId {
    let research = p.manifest().research.clone();
    p.add_references(vec![NewReference::Image(image)], Place::LastIn(research)).unwrap().subject.unwrap()
}

fn copied_asset() -> Option<ImageRef> {
    Some(ImageRef::File(AssetName::parse("asset.png").unwrap()))
}

#[test]
fn added_pictures_are_copied_into_their_items() {
    let (_dir, mut p) = new_project(Template::Blank);
    let research = p.manifest().research.clone();
    let (a, b) = (png_bytes(3, 2), png_bytes(5, 4));
    let images = [NewImage::copy("一", a.clone()).unwrap(), NewImage::copy("二", b.clone()).unwrap()];
    let o = p.add_references(images.map(NewReference::Image).into(), Place::LastIn(research.clone())).unwrap();
    assert_eq!(titles(&p, &research), ["一", "二"]);
    assert_eq!(o.items, p.children(&research));
    assert_eq!(o.subject.as_ref(), o.items.first());
    flush(&p);
    let first = &o.items[0];
    assert_eq!(fs::read(p.item_path(first)).unwrap(), a);
    let toml = fs::read_to_string(p.root().join(MANIFEST)).unwrap();
    assert!(toml.contains("path = \"資料/一.png\"") && !toml.contains("asset.png"), "{toml}");
    let q = reopen(&p);
    let it = q.item(first).unwrap();
    assert_eq!((it.kind, it.image.clone()), (ItemKind::Image, copied_asset()));
    let source = q.image_source(&o.items[1]).unwrap();
    assert!(!source.linked);
    assert_eq!(source.read().unwrap(), b);
}

#[test]
fn pdf_and_picture_travel_with_the_project_and_undo_together() {
    let (_dir, mut p) = new_project(Template::Blank);
    let outside = tmp();
    let source = outside.join("時刻表.PDF");
    let bytes = crate::pdf::tests::sample();
    fs::write(&source, &bytes).unwrap();
    let image = NewReference::Image(NewImage::copy("map", png_bytes(5, 4)).unwrap());
    let pdf = NewReference::Pdf(NewPdf::from_file(&source).unwrap());
    fs::remove_file(&source).unwrap();
    let research = p.manifest().research.clone();
    let items = p.add_references(vec![pdf, image], Place::LastIn(research.clone())).unwrap().items;
    let id = &items[0];
    assert_eq!(titles(&p, &research), ["時刻表", "map"]);
    assert_eq!(p.pdf_source(id).unwrap().open().unwrap().sizes().len(), 2);
    assert!(p.pdf_source(&items[1]).is_none());
    assert!(p.opens_in_pane(id) && !p.is_document(id));
    assert_eq!(p.duplicate_plan(&items[..1]), Err(StoreError::NotDuplicable));
    let manuscript = Place::LastIn(p.manifest().manuscript.clone());
    assert_eq!(p.move_items(&items[..1], manuscript), Err(StoreError::NotForManuscript));
    assert_eq!(p.check_place(ItemKind::Text, &Place::LastIn(id.clone())), Err(StoreError::CannotHold));
    p.save_plain(id, TextKind::Notes, "p. 2");
    p.undo().unwrap().unwrap();
    assert!(items.iter().all(|id| p.in_trash(id)));
    p.redo().unwrap().unwrap();
    p.rename(id, "trains").unwrap();
    let q = reopen(&p);
    assert_eq!(q.item(id).unwrap().kind, ItemKind::Pdf);
    assert_eq!(q.plain_file(id, TextKind::Notes).read().unwrap(), "p. 2");
    assert_eq!(fs::read(q.pdf_source(id).unwrap().saved_path().unwrap()).unwrap(), bytes);
    assert!(q.image_source(&items[1]).unwrap().read().is_ok());
    assert!(!q.text_path(id).exists());
    let source = backup::Source::new(&p);
    let folder = source.check_folder(&outside).unwrap();
    let settings = backup::BackupSettings { folder, schedule: backup::Schedule::OnClose, keep: 1 };
    let archive = source.write(&settings).unwrap().path;
    let mut zip = zip::ZipArchive::new(fs::File::open(archive).unwrap()).unwrap();
    let stored = zip.by_name("資料/trains.pdf").unwrap();
    assert_eq!(stored.size(), bytes.len() as u64);
}

#[test]
fn overlapping_pdf_searches_share_one_extraction_until_the_file_changes() {
    use std::sync::{Arc, Barrier};
    let (_dir, mut p) = new_project(Template::Blank);
    let outside = tmp();
    let input = outside.join("sea.pdf");
    fs::write(&input, crate::pdf::tests::sample()).unwrap();
    let place = Place::LastIn(p.manifest().research.clone());
    let pdf = NewReference::Pdf(NewPdf::from_file(&input).unwrap());
    let id = p.add_references(vec![pdf], place).unwrap().subject.unwrap();
    flush(&p);
    let page = PageSource::Pdf(p.pdf_source(&id).unwrap());
    let cache = PageTextCache::new(|_| unreachable!());
    let ready = Barrier::new(5);
    let text = std::thread::scope(|scope| {
        let searches: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    ready.wait();
                    cache.read(&page).unwrap()
                })
            })
            .collect();
        ready.wait();
        let first = cache.read(&page).unwrap();
        for search in searches {
            assert!(Arc::ptr_eq(&first, &search.join().unwrap()));
        }
        first
    });
    assert!(Arc::ptr_eq(&text, &cache.read(&page).unwrap()));
    let path = p.item_path(&id);
    let mut bytes = fs::read(&path).unwrap();
    let i = bytes.windows(3).position(|s| s == b"sea").unwrap();
    bytes[i..i + 3].copy_from_slice(b"bay");
    let old = fs::metadata(&path).unwrap().modified().unwrap() - Duration::from_secs(10);
    fs::write(&path, bytes).unwrap();
    fs::File::options().write(true).open(&path).unwrap().set_modified(old).unwrap();
    assert!(cache.read(&page).unwrap().starts_with("bay"));
}

#[test]
fn pdf_search_hits_are_read_only_and_a_broken_asset_preserves_notes() {
    use crate::pdf::PdfError;
    use crate::search::{Field, Matcher, Query, TextSource};
    let (_dir, mut p) = new_project(Template::Blank);
    let outside = tmp();
    let source = outside.join("map.pdf");
    fs::write(&source, "bad").unwrap();
    assert_eq!(NewPdf::from_file(&source).err(), Some(PdfError::Damaged));
    fs::File::create(&source).unwrap().set_len(crate::pdf::MAX_FILE_BYTES + 1).unwrap();
    assert_eq!(NewPdf::from_file(&source).err(), Some(PdfError::TooLarge));
    fs::write(&source, crate::pdf::tests::sample()).unwrap();
    let place = Place::LastIn(p.manifest().research.clone());
    let pdf = NewReference::Pdf(NewPdf::from_file(&source).unwrap());
    let id = p.add_references(vec![pdf], place).unwrap().subject.unwrap();
    p.save_plain(&id, TextKind::Notes, "sea");
    let fields = [Field::Text, Field::Notes];
    let texts = || TextSource::new(&p, &id, &fields, || unreachable!()).unwrap();
    let m = Matcher::new(&Query::new("sea")).unwrap();
    let cache = PageTextCache::new(|_| unreachable!());
    let search = || texts().search_limited(&m, &fields, &cache, 50);
    let (results, failed) = search();
    assert!(!failed);
    assert_eq!(results.hits.len(), 5);
    assert_eq!((results.hits[3].para, results.hits[3].range.clone()), (1, 4..7));
    let read = texts().read().0;
    assert!(read.body.is_none());
    let edits = crate::search::preview_replace(&m, &read.texts(), &fields, "land");
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].field, Field::Notes);
    flush(&p);
    let asset = p.item_path(&id);
    fs::remove_file(&asset).unwrap();
    let (results, failed) = search();
    assert!(failed);
    assert_eq!(results.hits.len(), 1);
    assert_eq!(results.hits[0].field, Field::Notes);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&source, &asset).unwrap();
        let src = p.pdf_source(&id).unwrap();
        assert_eq!(src.open().err(), Some(PdfError::Redirected));
        assert_eq!(src.saved_path(), Err(PdfError::Redirected));
        assert!(search().1);
    }
}

#[test]
fn a_copied_file_is_kept_by_its_content_not_its_name() {
    let (_dir, mut p) = new_project(Template::Blank);
    let outside = tmp();
    let file = outside.join("photo.jpg");
    fs::write(&file, png_bytes(4, 4)).unwrap();
    let id = add_image(&mut p, NewImage::from_file(&file, false).unwrap());
    flush(&p);
    assert_eq!(p.item(&id).unwrap().title, "photo");
    assert_eq!(p.item(&id).unwrap().image, copied_asset());
    assert!(p.item_path(&id).is_file());
}

#[test]
fn a_linked_picture_keeps_only_its_path() {
    let (_dir, mut p) = new_project(Template::Blank);
    let outside = tmp();
    let file = outside.join("photo.png");
    let bytes = png_bytes(4, 4);
    fs::write(&file, &bytes).unwrap();
    let id = add_image(&mut p, NewImage::from_file(&file, true).unwrap());
    let q = reopen(&p);
    assert_eq!(q.item(&id).unwrap().image, Some(ImageRef::Link(file.clone())));
    assert!(!q.item_dir(&id).exists());
    assert_eq!(q.item_path(&id).extension().unwrap(), "link");
    assert_eq!(fs::read_to_string(q.item_path(&id)).unwrap().trim(), file.to_str().unwrap());
    let toml = fs::read_to_string(q.root().join(MANIFEST)).unwrap();
    let manifest: toml::Table = toml.parse().unwrap();
    assert!(manifest["items"].as_array().unwrap().iter().any(|item| {
        item.get("image").and_then(|image| image.get("link")).and_then(|link| link.as_str()) == file.to_str()
    }));
    let source = q.image_source(&id).unwrap();
    assert!(source.linked);
    assert_eq!(source.viewer_path().unwrap(), file);
    assert_eq!(source.read().unwrap(), bytes);
    fs::remove_file(&file).unwrap();
    assert_eq!(source.read().err(), Some(ImageError::Missing));
}

#[cfg(windows)]
#[test]
fn linked_network_pictures_need_an_explicit_choice_each_time_the_project_opens() {
    let (_dir, mut p) = new_project(Template::Blank);
    let id = add_image(&mut p, NewImage::copy("x", png_bytes(2, 2)).unwrap());
    for path in [r"\\host.invalid\share\p.png", r"\\?\UNC\host.invalid\share\p.png", r"\\.\sharing\p.png"] {
        let path = Path::new(path);
        p.relink_image(&id, path).unwrap();
        assert_eq!(p.image_source(&id).unwrap().viewer_path().unwrap(), path);
        let q = reopen(&p);
        let source = q.image_source(&id).unwrap();
        assert!(source.linked);
        assert_eq!(source.viewer_path(), Err(ImageError::UnconfirmedLink));
        assert_eq!(source.read(), Err(ImageError::UnconfirmedLink));
        assert_eq!(source.thumbnail(64), Err(ImageError::UnconfirmedLink));
    }
}

#[test]
fn the_system_viewer_only_gets_picture_file_names() {
    let (_dir, mut p) = new_project(Template::Blank);
    let outside = tmp();
    let file = outside.join("notes.txt");
    fs::write(&file, png_bytes(2, 2)).unwrap();
    let id = add_image(&mut p, NewImage::from_file(&file, true).unwrap());
    let source = p.image_source(&id).unwrap();
    assert!(source.read().is_ok(), "Ruqoku uses the file's contents");
    assert_eq!(source.viewer_path(), Err(ImageError::Unsupported));
}

#[test]
fn typing_into_a_folder_just_converted_to_text_is_not_an_outside_conflict() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let id = p.create_item(ItemKind::Folder, "章", Place::LastIn(ms)).unwrap();
    flush(&p);
    let (_, version) = p.body_file(&id).read_version().unwrap();
    p.queue().accept(&version);
    p.set_meta(std::slice::from_ref(&id), MetaChange::Kind(ItemKind::Text)).unwrap();
    p.save_text(&id, doc("打った文"), vec![]);
    flush(&p);
    assert!(p.queue().conflicts().is_empty());
    assert_eq!(fs::read_to_string(p.text_path(&id)).unwrap(), "打った文\n");
}

#[cfg(unix)]
#[test]
fn an_image_link_from_another_system_stays_a_link_after_a_rename() {
    let (_dir, mut p) = new_project(Template::Blank);
    let outside = tmp();
    let file = outside.join("か\u{3099}ぞう.png");
    fs::write(&file, png_bytes(4, 4)).unwrap();
    let id = add_image(&mut p, NewImage::from_file(&file, true).unwrap());
    assert_eq!(p.item(&id).unwrap().title, "がぞう");
    flush(&p);
    let link = r"C:\Users\k\photo.png";
    edit_row(p.root(), &id, |row| row["image"]["link"] = toml_edit::value(link));
    fs::write(p.item_path(&id), link).unwrap();
    let mut p = reopen(&p);
    p.rename(&id, "map").unwrap();
    flush(&p);
    assert_eq!(p.item_path(&id).extension().unwrap(), "link");
    assert_eq!(fs::read_to_string(p.item_path(&id)).unwrap(), link);
}

#[test]
fn a_file_over_50_mb_is_refused_before_it_is_read() {
    let outside = tmp();
    let file = outside.join("huge.png");
    fs::File::create(&file).unwrap().set_len(MAX_FILE_BYTES + 1).unwrap();
    for link in [false, true] {
        assert_eq!(NewImage::from_file(&file, link).err(), Some(ImageError::TooLarge { bytes: MAX_FILE_BYTES + 1 }));
    }
    let text = outside.join("notes.png");
    fs::write(&text, "not a picture").unwrap();
    assert_eq!(NewImage::from_file(&text, true).err(), Some(ImageError::Unsupported));
}

#[test]
fn adding_pictures_is_undone_to_the_trash_and_refused_in_the_manuscript() {
    let (_dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let image = NewReference::Image(NewImage::copy("x", png_bytes(2, 2)).unwrap());
    let refused = p.add_references(vec![image], Place::LastIn(ms.clone()));
    assert_eq!(refused.err(), Some(StoreError::NotForManuscript));
    assert!(p.children(&ms).is_empty());
    let id = add_image(&mut p, NewImage::copy("x", png_bytes(2, 2)).unwrap());
    p.undo().unwrap().unwrap();
    assert!(p.in_trash(&id));
}

#[test]
fn only_images_can_link_to_absolute_paths() {
    let cases = [
        ("image", "link = \"../x.png\""),
        ("image", "link = 1"),
        ("image", "link = \"relative/x.png\""),
        ("text", "link = \"/tmp/picture.png\""),
    ];
    for (kind, table) in cases {
        let s = format!("kind = \"{kind}\"\ntitle = \"x\"\norder = \"V\"\n\n[image]\n{table}\n");
        let it = Item::from_toml(ItemId::parse("a").unwrap(), &s).unwrap();
        assert_eq!(it.image, None, "{table}");
        assert!(it.to_toml().contains(table), "{table}");
    }
}

#[cfg(unix)]
#[test]
fn a_copied_picture_that_is_a_link_is_not_read() {
    let (_dir, mut p) = new_project(Template::Blank);
    let id = add_image(&mut p, NewImage::copy("x", png_bytes(2, 2)).unwrap());
    flush(&p);
    let outside = tmp();
    let elsewhere = outside.join("elsewhere.png");
    fs::write(&elsewhere, png_bytes(3, 3)).unwrap();
    let asset = p.item_path(&id);
    fs::remove_file(&asset).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &asset).unwrap();
    let source = p.image_source(&id).unwrap();
    assert_eq!(source.viewer_path(), Err(ImageError::Redirected));
    assert_eq!(source.read().err(), Some(ImageError::Redirected));
    assert_eq!(source.thumbnail(64).err(), Some(ImageError::Redirected));
}

#[test]
fn unknown_keys_in_an_image_table_survive_a_rewrite() {
    let (dir, mut p) = new_project(Template::Blank);
    let id = add_image(&mut p, NewImage::copy("x", png_bytes(2, 2)).unwrap());
    flush(&p);
    let path = p.root().join(MANIFEST);
    edit_row(p.root(), &id, |t| {
        t["image"] = toml_edit::Item::Table(toml_edit::Table::new());
        t["image"]["caption"] = toml_edit::value("kept");
    });
    let mut p = Project::open_unlocked(&dir, Lang::En).unwrap();
    p.rename(&id, "y").unwrap();
    flush(&p);
    let s = fs::read_to_string(&path).unwrap();
    assert!(s.contains("caption = \"kept\"") && s.contains("path = \"資料/y.png\""), "{s}");
}

#[test]
fn a_thumbnail_is_made_once_and_remade_when_the_picture_changes() {
    let (_dir, mut p) = new_project(Template::Blank);
    let id = add_image(&mut p, NewImage::copy("x", png_bytes(200, 100)).unwrap());
    flush(&p);
    let source = p.image_source(&id).unwrap();
    let first = source.thumbnail(64).unwrap();
    assert!(first.starts_with(p.root().join(".ruqoku").join("cache")), "{}", first.display());
    let thumb = image::load_from_memory(&fs::read(&first).unwrap()).unwrap();
    assert_eq!((thumb.width(), thumb.height()), (64, 32));
    let old = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    fs::File::options().write(true).open(&first).unwrap().set_modified(old).unwrap();
    assert_eq!(source.thumbnail(64).unwrap(), first);
    assert_eq!(fs::metadata(&first).unwrap().modified().unwrap(), old, "a thumbnail is made once");
    fs::write(&first, br#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32"/>"#).unwrap();
    assert_eq!(source.thumbnail(64).unwrap(), first);
    let thumb = image::load_from_memory(&fs::read(&first).unwrap()).unwrap();
    assert_eq!((thumb.width(), thumb.height()), (64, 32), "a file planted in the cache is made again");
    fs::File::options().write(true).open(&first).unwrap().set_len(1 << 20).unwrap();
    assert_eq!(source.thumbnail(64).unwrap(), first);
    assert!(fs::metadata(&first).unwrap().len() < 1 << 20, "a cached file with more after its picture is made again");
    fs::write(p.item_path(&id), png_bytes(300, 100)).unwrap();
    let second = source.thumbnail(64).unwrap();
    assert_ne!(second, first);
    assert!(!first.exists());
    let thumb = image::load_from_memory(&fs::read(&second).unwrap()).unwrap();
    assert_eq!((thumb.width(), thumb.height()), (64, 21));
}

#[cfg(unix)]
#[test]
fn a_thumbnail_is_not_written_through_a_linked_cache() {
    let (_dir, mut p) = new_project(Template::Blank);
    let id = add_image(&mut p, NewImage::copy("x", png_bytes(20, 10)).unwrap());
    flush(&p);
    let outside = tempfile::TempDir::new().unwrap();
    let cache = p.root().join(".ruqoku").join("cache");
    fs::create_dir_all(&cache).unwrap();
    std::os::unix::fs::symlink(outside.path(), cache.join("thumbnails")).unwrap();
    assert_eq!(p.image_source(&id).unwrap().thumbnail(64), Err(ImageError::Redirected));
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0, "nothing is written outside the project");
}

#[test]
fn relinking_a_picture_is_undoable() {
    let (_dir, mut p) = new_project(Template::Blank);
    let id = add_image(&mut p, NewImage::copy("x", png_bytes(2, 2)).unwrap());
    let outside = tmp();
    let file = outside.join("found.png");
    fs::write(&file, png_bytes(3, 3)).unwrap();
    p.relink_image(&id, &file).unwrap();
    assert_eq!(p.item(&id).unwrap().image, Some(ImageRef::Link(file.clone())));
    let q = reopen(&p);
    assert_eq!(q.item(&id).unwrap().image, Some(ImageRef::Link(file.clone())));
    p.undo().unwrap().unwrap();
    assert_eq!(p.item(&id).unwrap().image, copied_asset());
    assert_eq!(reopen(&p).item(&id).unwrap().image, copied_asset());
    assert_eq!(fs::read(p.item_path(&id)).unwrap(), png_bytes(2, 2));
    assert_eq!(fs::read(&file).unwrap(), png_bytes(3, 3));
    let research = p.manifest().research.clone();
    assert_eq!(p.relink_image(&research, &file), Err(StoreError::NotImage));
}

#[test]
fn interrupted_add_images_recovers() {
    let bytes = png_bytes(3, 3);
    crash_at_every_step(
        || {
            let (dir, p) = new_project(Template::Blank);
            let research = p.manifest().research.clone();
            (dir, research)
        },
        |p, research| {
            let image = NewImage::copy("x", bytes.clone()).unwrap();
            p.add_references(vec![NewReference::Image(image)], Place::LastIn(research.clone()))
                .unwrap()
                .subject
                .unwrap()
        },
        |n, q, research, id| match q.item(id) {
            Some(it) => {
                assert_eq!(it.image, copied_asset(), "step {n}");
                assert_eq!(q.image_source(id).unwrap().read().unwrap(), bytes, "step {n}");
                true
            }
            None => {
                assert!(q.children(research).is_empty(), "step {n}");
                false
            }
        },
    );
}

const PAGE_URL: &str = "https://blog.example.jp/2024/rashomon.html";

fn web_url(s: &str) -> WebUrl {
    WebUrl::parse(s).unwrap()
}

fn add_page(p: &mut Project) -> ItemId {
    let research = p.manifest().research.clone();
    p.add_web_pages(vec![web_url(PAGE_URL)], Place::LastIn(research)).unwrap().subject.unwrap()
}

/// A capture of [`PAGE_URL`] titled `title`, showing `pictures`.
fn saved_page(title: &str, pictures: &[(&str, Vec<u8>)]) -> Captured {
    let imgs: String = pictures.iter().map(|(n, _)| format!(r#"<img src="assets/{n}">"#)).collect();
    Captured::Saved(SavedPage {
        final_url: web_url(PAGE_URL),
        title: Some(title.into()),
        html: format!(
            "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>{title}</title></head>\
             <body><h1>{title}</h1><p>本文</p>{imgs}</body></html>\n"
        ),
        assets: pictures.iter().map(|(n, b)| (AssetName::parse(n).unwrap(), b.clone())).collect(),
        skipped: Skipped::default(),
    })
}

fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> =
        fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

#[test]
fn a_web_page_is_added_as_a_bookmark_titled_from_its_address() {
    let (_dir, mut p) = new_project(Template::Blank);
    let id = add_page(&mut p);
    let it = p.item(&id).unwrap();
    assert_eq!((it.kind, it.title.as_str()), (ItemKind::Webpage, "blog.example.jp/2024/rashomon.html"));
    assert_eq!(it.webpage, Some(WebPageRef::bookmark(web_url(PAGE_URL))));
    let q = reopen(&p);
    assert_eq!(q.item(&id).unwrap().webpage, Some(WebPageRef::bookmark(web_url(PAGE_URL))));
    let toml = fs::read_to_string(q.root().join(MANIFEST)).unwrap();
    assert!(toml.contains(&format!("[items.webpage]\nurl = \"{PAGE_URL}\"\nbookmark_only = true\n")), "{toml}");
    assert_eq!(q.web_page_source(&id).unwrap().read_page(), Err(PageError::Missing));
    p.undo().unwrap().unwrap();
    assert!(p.in_trash(&id));

    let ms = p.manifest().manuscript.clone();
    let page = add_page(&mut p);
    let refused = [
        (Place::LastIn(ms.clone()), StoreError::NotForManuscript),
        (Place::LastIn(page.clone()), StoreError::CannotHold),
    ];
    for (place, e) in refused {
        assert_eq!(p.add_web_pages(vec![web_url(PAGE_URL)], place).err(), Some(e));
    }
    assert_eq!(p.create_item(ItemKind::Text, "x", Place::LastIn(page.clone())).err(), Some(StoreError::CannotHold));
    assert!(p.children(&ms).is_empty() && p.children(&page).is_empty());
}

#[test]
fn several_web_pages_are_added_in_order_as_one_step() {
    let (_dir, mut p) = new_project(Template::Blank);
    let research = p.manifest().research.clone();
    let urls = ["https://a.example.jp/1", "https://b.example.jp/2", "https://c.example.jp/3"];
    let o = p.add_web_pages(urls.iter().map(|u| web_url(u)).collect(), Place::LastIn(research.clone())).unwrap();
    assert_eq!(o.subject.as_ref(), o.items.first());
    assert_eq!(p.children(&research), o.items);
    assert_eq!(titles(&p, &research), ["a.example.jp/1", "b.example.jp/2", "c.example.jp/3"]);
    p.undo().unwrap().unwrap();
    assert!(o.items.iter().all(|id| p.in_trash(id)));
}

#[test]
fn a_web_page_out_of_place_is_recovered_on_load() {
    let (dir, mut p) = new_project(Template::Blank);
    let ms = p.manifest().manuscript.clone();
    let research = p.manifest().research.clone();
    let in_manuscript = add_page(&mut p);
    let holder = add_page(&mut p);
    let held = text(&mut p, ItemKind::Text, "N", Place::LastIn(research.clone()));
    flush(&p);
    drop(p);
    let reparent = |id: &ItemId, to: &ItemId| {
        edit_row(&dir, id, |t| t["parent"] = toml_edit::value(to.as_str()));
    };
    reparent(&in_manuscript, &ms);
    reparent(&held, &holder);
    let p = Project::open_unlocked(&dir, Lang::En).unwrap();
    let recovered = p.recovered.clone().unwrap();
    for id in [&in_manuscript, &held] {
        assert!(p.repairs().contains(&Repair { item: id.to_string(), kind: RepairKind::ParentCannotHold }), "{id}");
        assert_eq!(p.item(id).unwrap().parent.as_ref(), Some(&recovered));
    }
    assert_eq!(p.item(&in_manuscript).unwrap().webpage, Some(WebPageRef::bookmark(web_url(PAGE_URL))));
    assert_eq!(p.item(&holder).unwrap().parent.as_ref(), Some(&research));
}

#[test]
fn a_webpage_table_keeps_unknown_keys_and_no_other_scheme() {
    let id = ItemId::parse("a").unwrap();
    let s = "kind = \"webpage\"\ntitle = \"x\"\norder = \"V\"\n\n[webpage]\nurl = \"https://example.jp/a?b=1\"\n\
             page_title = \"題\"\ncaptured = 2025-01-02T03:04:05+09:00\nbookmark_only = false\narchive = \"kept\"\n";
    let it = Item::from_toml(id.clone(), s).unwrap();
    let w = it.webpage.clone().unwrap();
    assert_eq!(
        (w.url, w.page_title.as_deref(), w.bookmark_only),
        (WebUrl::parse("https://example.jp/a?b=1"), Some("題"), false)
    );
    assert!(w.captured.is_some());
    let out = it.to_toml();
    assert!(out.contains("archive = \"kept\"") && out.contains("captured = 2025-01-01T18:04:05Z"), "{out}");
    assert_eq!(Item::from_toml(id.clone(), &out).unwrap().webpage, it.webpage);

    let bad =
        ["javascript:alert(1)", "file:///etc/passwd", "data:text/html,x", "/relative", "https://user:pw@example.jp/"];
    for url in bad {
        let s = format!("kind = \"webpage\"\ntitle = \"x\"\norder = \"V\"\n\n[webpage]\nurl = \"{url}\"\n");
        let it = Item::from_toml(id.clone(), &s).unwrap();
        assert_eq!(
            it.webpage,
            Some(WebPageRef { url: None, page_title: None, captured: None, bookmark_only: true }),
            "{url}"
        );
        assert!(it.to_toml().contains(&format!("url = \"{url}\"")), "{url}");
    }
    let s = "kind = \"text\"\ntitle = \"x\"\norder = \"V\"\n\n[webpage]\nurl = \"https://example.jp/\"\n";
    assert_eq!(Item::from_toml(id, s).unwrap().webpage, None);
}

#[test]
fn saved_search_and_quick_open_agree_with_the_open_document() {
    use crate::search::{Field, ItemTexts, Matcher, Query, TextSource, search_item};
    let (_dir, mut p) = new_project(Template::Blank);
    let id = p.create_item(ItemKind::Text, "test", Place::LastIn(p.manifest().manuscript.clone())).unwrap();
    flush(&p);
    let mut bytes = "\u{feff}序\r\n東｜京《きょう》都と東京\r《《東京》》\nＡｶﾞ｜《".as_bytes().to_vec();
    bytes.extend_from_slice(b"\xff\r\n\r\n");
    fs::write(p.text_path(&id), &bytes).unwrap();
    let doc = p.body_file(&id).read().unwrap().doc;
    let source = |d| TextSource::new(&p, &id, &[Field::Text], || d).unwrap();
    let t = ItemTexts { body: Some(&doc), ..Default::default() };
    for (query, regex) in [("東京", false), ("aが", false), (r"東京\n東京", false), (r"^東.+", true), ("�\n", false)]
    {
        let mut q = Query::new(query);
        q.opts.fold_kana = true;
        q.opts.regex = regex;
        let m = Matcher::new(&q).unwrap();
        let expected = search_item(&m, &t, &[Field::Text]);
        assert!(!expected.is_empty());
        let (item, failed) =
            source(None).search_limited(&m, &[Field::Text], &PageTextCache::new(|_| unreachable!()), usize::MAX);
        assert!(!failed);
        assert_eq!(item.hits, expected, "{query}");
    }
    let m = Matcher::new(&Query::new("東京")).unwrap();
    for n in 0..=3 {
        let saved = source(None).matching_lines(&m, 12, n).unwrap();
        assert_eq!(saved.hits.len(), n.min(2));
        assert_eq!(saved, source(Some(doc.clone())).matching_lines(&m, 12, n).unwrap());
    }
    p.save_text(&id, Document::from_plain("東京"), Vec::new());
    assert_eq!(source(None).matching_lines(&m, 12, 200).unwrap().hits[0].para, 0);
}

#[test]
fn search_reads_saved_web_text_but_replace_never_edits_it() {
    use crate::search::{Field, Matcher, Query, TextSource};
    let (_dir, mut p) = new_project(Template::Blank);
    let id = add_page(&mut p);
    let source = |p: &Project, fields: &[Field]| TextSource::new(p, &id, fields, || None).unwrap();
    let m = Matcher::new(&Query::new("本文")).unwrap();
    let pages = PageTextCache::new(|markdown: &str| {
        assert!(markdown.contains("本文"));
        Some("羅生門\n本文\n".to_string())
    });
    let (bookmark, failed) = source(&p, &Field::ALL).search_limited(&m, &Field::ALL, &pages, usize::MAX);
    assert!(!failed && bookmark.hits.is_empty());
    p.apply_capture(&id, saved_page("羅生門", &[])).unwrap();
    let (page, failed) = source(&p, &Field::ALL).search_limited(&m, &Field::ALL, &pages, usize::MAX);
    assert!(!failed);
    assert_eq!(page.hits.len(), 1);
    assert_eq!(page.hits[0].field, Field::Text);
    assert_eq!(page.hits[0].excerpt, "本文");
    assert!(source(&p, &[Field::Title]).search_limited(&m, &[Field::Title], &pages, usize::MAX).0.hits.is_empty());
    assert!(source(&p, &Field::ALL).read().0.body.is_none());
}

#[test]
fn page_search_reuses_only_the_same_saved_content() {
    use crate::search::{Field, Matcher, Query, TextSource};
    use std::sync::atomic::{AtomicUsize, Ordering};
    static RENDERS: AtomicUsize = AtomicUsize::new(0);
    let (_dir, mut p) = new_project(Template::Blank);
    let id = add_page(&mut p);
    p.apply_capture(&id, saved_page("題", &[])).unwrap();
    let pages = PageTextCache::new(|markdown| {
        RENDERS.fetch_add(1, Ordering::Relaxed);
        Some(if markdown.contains("本文") { "題\n本文" } else { "題\n別文" }.into())
    });
    let search = |query| {
        let source = TextSource::new(&p, &id, &[Field::Text], || None).unwrap();
        let m = Matcher::new(&Query::new(query)).unwrap();
        let (item, failed) = source.search_limited(&m, &[Field::Text], &pages, 10);
        (item.hits.len(), failed)
    };
    assert_eq!(search("本"), (1, false));
    flush(&p);
    assert_eq!(search(r"題\n本文"), (1, false));
    assert_eq!(RENDERS.load(Ordering::Relaxed), 1);
    let path = p.item_dir(&id).join(web::PAGE);
    let html = fs::read_to_string(&path).unwrap();
    fs::write(&path, html.replace("本文", "別文")).unwrap();
    assert_eq!(search("本文"), (0, false));
    assert_eq!(search("別文"), (1, false));
    assert_eq!(RENDERS.load(Ordering::Relaxed), 2);
    fs::remove_file(&path).unwrap();
    assert_eq!(search("別文"), (0, true));
    #[cfg(unix)]
    {
        let other = p.root().join("elsewhere.html");
        fs::write(&other, html).unwrap();
        std::os::unix::fs::symlink(&other, &path).unwrap();
        assert_eq!(search("本文"), (0, true));
    }
}

#[test]
fn saved_page_can_expand_past_the_download_limit_but_has_its_own_cap() {
    let (_dir, mut p) = new_project(Template::Blank);
    let id = add_page(&mut p);
    p.apply_capture(&id, saved_page("題", &[])).unwrap();
    flush(&p);
    let path = p.item_dir(&id).join(web::PAGE);
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    let source = p.web_page_source(&id).unwrap();
    file.set_len(web::Limits::CAPTURE.page_bytes + 1).unwrap();
    assert!(source.page_bytes().is_ok());
    file.set_len(web::SAVED_PAGE_BYTES + 1).unwrap();
    assert_eq!(source.page_bytes().unwrap_err(), PageError::TooLarge);
}

#[test]
fn a_capture_writes_the_copy_and_takes_the_page_title() {
    let (_dir, mut p) = new_project(Template::Blank);
    let id = add_page(&mut p);
    let (a, b) = (png_bytes(3, 2), png_bytes(5, 4));
    p.apply_capture(&id, saved_page("羅生門", &[("001.png", a.clone()), ("002.png", b.clone())])).unwrap();
    let source = p.web_page_source(&id).unwrap();
    assert!(source.read_page().unwrap().contains("<p>本文</p>"), "a copy still being written is read");
    assert_eq!(source.asset("001.png"), Some(a.clone()));
    flush(&p);
    let it = p.item(&id).unwrap();
    assert_eq!(it.title, "羅生門");
    let w = it.webpage.clone().unwrap();
    assert_eq!((w.page_title.as_deref(), w.bookmark_only, w.captured.is_some()), (Some("羅生門"), false, true));
    let dir = p.item_dir(&id);
    assert_eq!(listing(&dir.join(web::ASSETS)), ["001.png", "002.png"]);
    let q = reopen(&p);
    assert_eq!(q.item(&id).unwrap().webpage, Some(w));
    let source = q.web_page_source(&id).unwrap();
    let page = source.read_page().unwrap();
    assert!(page.contains(r#"<h1>羅生門</h1><p>本文</p><img src="assets/001.png">"#), "{page}");
    assert!(!page.contains("<title") && !page.contains("<meta"), "{page}");
    assert_eq!(source.asset("002.png"), Some(b));
    for name in ["../comments.toml", "assets/001.png", "003.png", "comments.toml", "page.html", ""] {
        assert_eq!(source.asset(name), None, "{name}");
    }

    let mine = add_page(&mut p);
    p.rename(&mine, "自分の題").unwrap();
    p.apply_capture(&mine, saved_page("羅生門", &[])).unwrap();
    assert_eq!(p.item(&mine).unwrap().title, "自分の題", "a title the writer gave is kept");
    let research = p.manifest().research.clone();
    assert!(p.web_page_source(&research).is_none());
}

#[test]
fn a_new_copy_removes_only_the_pictures_the_old_one_left() {
    let (_dir, mut p) = new_project(Template::Blank);
    let id = add_page(&mut p);
    let (old, new) = (png_bytes(2, 2), png_bytes(4, 4));
    p.apply_capture(&id, saved_page("一", &[("001.png", old.clone()), ("002.png", old.clone())])).unwrap();
    flush(&p);
    let assets = p.item_dir(&id).join(web::ASSETS);
    fs::write(assets.join("notes.png"), &old).unwrap();
    fs::create_dir(assets.join("003.png")).unwrap();
    p.apply_capture(&id, saved_page("二", &[("001.png", new.clone())])).unwrap();
    flush(&p);
    assert_eq!(listing(&assets), ["001.png", "003.png", "notes.png"], "a file of the writer's own stays");
    assert_eq!(fs::read(assets.join("001.png")).unwrap(), new);
    let page = p.web_page_source(&id).unwrap().read_page().unwrap();
    assert!(page.contains("<h1>二</h1>") && !page.contains("002.png"), "{page}");
    assert_eq!(p.item(&id).unwrap().webpage.as_ref().unwrap().page_title.as_deref(), Some("二"));
}

#[test]
fn a_new_copy_the_writer_asked_for_replaces_one_changed_outside() {
    let (_dir, mut p) = new_project(Template::Blank);
    let (asked, not_asked) = (add_page(&mut p), add_page(&mut p));
    for id in [&asked, &not_asked] {
        p.apply_capture(id, saved_page("一", &[("001.png", png_bytes(2, 2))])).unwrap();
    }
    flush(&p);
    for id in [&asked, &not_asked] {
        let dir = p.item_dir(id);
        fs::remove_file(dir.join(web::PAGE)).unwrap();
        fs::write(dir.join(web::ASSETS).join("001.png"), png_bytes(3, 3)).unwrap();
    }

    p.release_copy(&asked);
    p.apply_capture(&asked, saved_page("二", &[("001.png", png_bytes(4, 4))])).unwrap();
    flush(&p);
    let dir = p.item_dir(&asked);
    assert!(fs::read_to_string(dir.join(web::PAGE)).unwrap().contains("<h1>二</h1>"));
    assert_eq!(fs::read(dir.join(web::ASSETS).join("001.png")).unwrap(), png_bytes(4, 4));

    p.apply_capture(&not_asked, saved_page("二", &[])).unwrap();
    assert!(p.queue().flush(Duration::from_secs(5)).is_err(), "a change the writer has not seen is held");
    assert!(!p.item_dir(&not_asked).join(web::PAGE).exists());
}

#[test]
fn a_copy_changed_outside_after_the_writer_asked_for_a_new_one_is_kept() {
    let (_dir, mut p) = new_project(Template::Blank);
    let id = add_page(&mut p);
    p.apply_capture(&id, saved_page("一", &[])).unwrap();
    flush(&p);
    p.release_copy(&id);
    let page = p.item_dir(&id).join(web::PAGE);
    fs::write(&page, "<p>mine</p>").unwrap();
    p.apply_capture(&id, saved_page("二", &[])).unwrap();
    assert!(p.queue().flush(Duration::from_secs(5)).is_err(), "held as a conflict");
    assert_eq!(fs::read_to_string(&page).unwrap(), "<p>mine</p>");
}

#[test]
fn a_page_that_comes_back_as_a_bookmark_keeps_an_earlier_copy() {
    let (_dir, mut p) = new_project(Template::Blank);
    let moved = web_url("https://example.jp/moved");
    let bookmark =
        || Captured::Bookmark { final_url: web_url("https://example.jp/moved"), title: Some("アプリ".into()) };
    let id = add_page(&mut p);
    p.apply_capture(&id, bookmark()).unwrap();
    let it = p.item(&id).unwrap();
    assert_eq!(it.title, "アプリ");
    let want =
        WebPageRef {
            url: Some(moved.clone()), page_title: Some("アプリ".into()), captured: None, bookmark_only: true
        };
    assert_eq!(it.webpage, Some(want));

    let saved = add_page(&mut p);
    p.apply_capture(&saved, saved_page("羅生門", &[("001.png", png_bytes(2, 2))])).unwrap();
    let before = p.item(&saved).unwrap().to_toml();
    p.apply_capture(&saved, bookmark()).unwrap();
    assert_eq!(p.item(&saved).unwrap().to_toml(), before);
    flush(&p);
    assert_eq!(listing(&p.item_dir(&saved)), ["assets", "page.html"]);
    assert!(p.web_page_source(&saved).unwrap().read_page().unwrap().contains("羅生門"));

    let research = p.manifest().research.clone();
    for target in [ItemId::generate(), research] {
        assert_eq!(p.apply_capture(&target, bookmark()), Err(StoreError::NoSuchItem));
    }
}

#[test]
fn undo_and_redo_keep_what_a_capture_wrote() {
    let (_dir, mut p) = new_project(Template::Blank);
    let id = add_page(&mut p);
    p.apply_capture(&id, saved_page("羅生門", &[("001.png", png_bytes(2, 2))])).unwrap();
    let captured = p.item(&id).unwrap().webpage.clone();
    p.undo().unwrap().unwrap();
    assert!(p.in_trash(&id));
    assert_eq!(p.item(&id).unwrap().webpage, captured);
    p.redo().unwrap().unwrap();
    assert!(!p.in_trash(&id));
    assert_eq!((p.item(&id).unwrap().title.as_str(), &p.item(&id).unwrap().webpage), ("羅生門", &captured));
    let q = reopen(&p);
    assert_eq!(q.item(&id).unwrap().webpage, captured);

    // The title the capture replaced is replaced in the history too, so
    // undoing a rename gives the page's title back, not its address.
    let renamed = add_page(&mut p);
    p.rename(&renamed, "自分の題").unwrap();
    p.apply_capture(&renamed, saved_page("羅生門", &[])).unwrap();
    let captured = p.item(&renamed).unwrap().webpage.clone();
    p.undo().unwrap().unwrap();
    assert_eq!((p.item(&renamed).unwrap().title.as_str(), &p.item(&renamed).unwrap().webpage), ("羅生門", &captured));
    p.undo().unwrap().unwrap();
    assert!(p.in_trash(&renamed));
    p.redo().unwrap().unwrap();
    p.redo().unwrap().unwrap();
    assert_eq!((p.item(&renamed).unwrap().title.as_str(), &p.item(&renamed).unwrap().webpage), ("自分の題", &captured));
    assert_eq!(reopen(&p).item(&renamed).unwrap().webpage, captured);
}

#[cfg(unix)]
#[test]
fn a_saved_copy_is_never_read_or_written_through_a_link() {
    use std::os::unix::fs::symlink;
    let pic = png_bytes(2, 2);
    let outside = tmp();
    fs::write(outside.join("page.html"), "<p>外</p>").unwrap();
    fs::write(outside.join("001.png"), &pic).unwrap();
    let (_dir, mut p) = new_project(Template::Blank);
    let (read, written) = (add_page(&mut p), add_page(&mut p));
    for id in [&read, &written] {
        p.apply_capture(id, saved_page("一", &[("001.png", pic.clone())])).unwrap();
    }
    flush(&p);

    let dir = p.item_dir(&read);
    let assets = dir.join(web::ASSETS);
    let source = p.web_page_source(&read).unwrap();
    fs::remove_file(dir.join(web::PAGE)).unwrap();
    symlink(outside.join("page.html"), dir.join(web::PAGE)).unwrap();
    assert_eq!(source.read_page(), Err(PageError::Redirected));
    fs::remove_file(assets.join("001.png")).unwrap();
    symlink(outside.join("001.png"), assets.join("001.png")).unwrap();
    assert_eq!(source.asset("001.png"), None);
    fs::remove_dir_all(&assets).unwrap();
    symlink(&*outside, &assets).unwrap();
    assert_eq!(source.asset("001.png"), None);
    let seen = p.queue().fingerprints();
    let epoch = seen.epoch();
    p.release_copy(&read);
    for f in [dir.join(web::PAGE), assets.join("001.png")] {
        assert!(!seen.noted_since(&f, epoch), "asking for a new copy does not read {f:?}");
    }

    // A new copy neither writes its pictures into the linked folder nor
    // removes the ones there.
    let assets = p.item_dir(&written).join(web::ASSETS);
    fs::remove_dir_all(&assets).unwrap();
    symlink(&*outside, &assets).unwrap();
    p.apply_capture(&written, saved_page("二", &[("002.png", pic.clone())])).unwrap();
    let failures = p.queue().flush(Duration::from_secs(5)).unwrap_err();
    assert!(failures.iter().any(|f| f.error == WriteError::Redirected), "{failures:?}");
    assert_eq!(listing(&outside), ["001.png", "page.html"]);
}

#[cfg(unix)]
#[test]
fn a_linked_item_folder_is_neither_read_nor_written() {
    let pic = png_bytes(2, 2);
    let (_dir, mut p) = new_project(Template::Blank);
    let id = add_page(&mut p);
    p.apply_capture(&id, saved_page("一", &[("001.png", pic.clone())])).unwrap();
    flush(&p);
    let outside = tmp();
    let moved = outside.join("item");
    let dir = p.item_dir(&id);
    fs::rename(&dir, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &dir).unwrap();
    let page = fs::read(moved.join(web::PAGE)).unwrap();
    let source = p.web_page_source(&id).unwrap();
    assert_eq!(source.read_page(), Err(PageError::Redirected));
    assert_eq!(source.asset("001.png"), None);
    p.apply_capture(&id, saved_page("二", &[("002.png", pic.clone())])).unwrap();
    let failures = p.queue().flush(Duration::from_secs(5)).unwrap_err();
    assert!(failures.iter().any(|f| f.error == WriteError::Redirected), "{failures:?}");
    assert_eq!(fs::read(moved.join(web::PAGE)).unwrap(), page);
    assert_eq!(listing(&moved.join(web::ASSETS)), ["001.png"]);
    fs::write(moved.join(web::PAGE), "<p>外</p>").unwrap();
    let seen = p.queue().fingerprints();
    let epoch = seen.epoch();
    p.release_copy(&id);
    assert!(!seen.noted_since(&dir.join(web::PAGE), epoch), "asking for a new copy does not read through the link");
}

#[test]
fn interrupted_capture_recovers() {
    let (old, new) = (png_bytes(2, 2), png_bytes(4, 4));
    crash_at_every_step(
        || {
            let (dir, mut p) = new_project(Template::Blank);
            let id = add_page(&mut p);
            let pictures = [("001.png", old.clone()), ("002.png", old.clone()), ("003.png", old.clone())];
            p.apply_capture(&id, saved_page("旧", &pictures)).unwrap();
            flush(&p);
            (dir, id)
        },
        |p, id| p.apply_capture(id, saved_page("新", &[("001.png", new.clone())])).unwrap(),
        |n, q, id, _| {
            let page = q.web_page_source(id).unwrap().read_page().unwrap();
            let title = q.item(id).unwrap().webpage.clone().unwrap().page_title.unwrap();
            let assets = q.item_dir(id).join(web::ASSETS);
            let first = fs::read(assets.join("001.png")).unwrap();
            if title == "新" {
                assert!(page.contains("<h1>新</h1>"), "step {n}: {page}");
                assert_eq!((listing(&assets), first), (vec!["001.png".to_string()], new.clone()), "step {n}");
                true
            } else {
                assert!(page.contains("<h1>旧</h1>"), "step {n}: {page}");
                assert_eq!(listing(&assets), ["001.png", "002.png", "003.png"], "step {n}");
                assert_eq!(first, old, "step {n}");
                false
            }
        },
    );
}
