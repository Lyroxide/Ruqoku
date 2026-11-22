//! IN-2, IN-7: the interface language changes at once, without a restart, is
//! remembered, and leaves the names stored in a project as they were.
//!
//! The language is the application's, taken from its settings, so it is
//! read through the app context rather than from anything global.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{AnyWindowHandle, App, AppContext, TestAppContext, Window, px, size};

use ruqoku_core::i18n::Lang;
use ruqoku_core::project::{ItemKind, Place, Project, Template, WritingMode};
use ruqoku_core::save_queue::SaveQueue;
use ruqoku_core::settings::AppSettings;
use ruqoku_editor::{EditorConfig, Translate, keymap};
use ruqoku_text::FontRegistry;
use ruqoku_ui::app::toggle_language;
use ruqoku_ui::settings_page::AppFiles;
use ruqoku_ui::workspace::Workspace;

/// The names a new project stores in the language it was made in (IN-7).
fn stored_names(p: &Project) -> Vec<String> {
    let m = p.manifest();
    let mut names: Vec<String> =
        [&m.manuscript, &m.research, &m.trash].iter().map(|id| p.item(id).unwrap().title.clone()).collect();
    names.extend([m.label_title.clone(), m.status_title.clone()]);
    names.extend(m.labels.iter().map(|l| l.name.clone()));
    names.extend(m.statuses.iter().map(|s| s.name.clone()));
    names
}

fn frame(window: &mut Window, cx: &mut App) {
    window.refresh();
    window.draw(cx).clear(cx);
}

#[gpui::test]
fn switching_language_takes_effect_at_once(cx: &mut TestAppContext) {
    let dir = tempfile::TempDir::new().unwrap();
    let settings = dir.path().join("config").join("settings.toml");
    cx.update(|cx| {
        gpui_kit::init(cx);
        let fonts = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts"));
        let english = AppSettings { language: Some(Lang::En), ..AppSettings::default() };
        cx.set_global(EditorConfig::new(english, Arc::new(FontRegistry::new(fonts))));
        keymap::install_defaults(cx);
        let keymap_file = dir.path().join("config").join("keymap.toml");
        cx.set_global(AppFiles { queue: Arc::new(SaveQueue::new()), settings: settings.clone(), keymap: keymap_file });
    });

    // A project made in English, holding a document with no title yet.
    let root = Project::create(dir.path(), "t", Template::Blank, WritingMode::Horizontal, Lang::En).unwrap();
    let untitled = {
        let mut p = Project::open_unlocked(&root, Lang::En).unwrap();
        let ms = p.manifest().manuscript.clone();
        let id = p.create_item(ItemKind::Text, "", Place::LastIn(ms)).unwrap();
        p.queue().flush(Duration::from_secs(5)).unwrap();
        id
    };
    let project = Project::open_unlocked(&root, Lang::En).unwrap();
    let english = stored_names(&project);
    let handle = cx.open_window(size(px(1280.0), px(820.0)), move |window, cx| Workspace::new(project, window, cx));
    let ws = handle.update(cx, |_, _, cx| cx.entity()).unwrap();
    let window: AnyWindowHandle = handle.into();
    cx.update_window(window, |_, w, cx| ws.update(cx, |ws, cx| ws.open_in(0, &untitled, true, w, cx))).unwrap();
    // The pane reads the body in the background.
    cx.run_until_parked();
    let doc = ws.read_with(cx, |ws, cx| ws.project().read(cx).open_doc(&untitled).unwrap().clone());
    let title = |cx: &mut TestAppContext| doc.read_with(cx, |m, _| m.title().to_string());
    let lang = |cx: &mut TestAppContext| cx.update(|cx| cx.lang());
    assert_eq!(title(cx), Lang::En.t("item.untitled"));

    cx.update(toggle_language);
    assert_eq!(lang(cx), Lang::Ja);
    // IN-2: what the window shows follows at once.
    assert_eq!(title(cx), Lang::Ja.t("item.untitled"));
    cx.update_window(window, |_, w, cx| frame(w, cx)).unwrap();
    // The choice is saved where the application's settings go.
    assert_eq!(cx.read_global::<EditorConfig, _>(|c, _| c.settings().language), Some(Lang::Ja));
    cx.read_global::<AppFiles, _>(|f, _| f.queue.clone()).flush(Duration::from_secs(5)).unwrap();
    assert_eq!(AppSettings::load_from(&settings).0.language, Some(Lang::Ja));
    // IN-7: names the project stored are its own, in the language they were written in.
    assert_eq!(ws.read_with(cx, |ws, cx| stored_names(ws.project().read(cx).project())), english);

    cx.update(toggle_language);
    assert_eq!(lang(cx), Lang::En);
    assert_eq!(title(cx), Lang::En.t("item.untitled"));
    cx.read_global::<AppFiles, _>(|f, _| f.queue.clone()).flush(Duration::from_secs(5)).unwrap();
    assert_eq!(AppSettings::load_from(&settings).0.language, Some(Lang::En));

    let flush = cx.update_window(window, |_, w, cx| ws.update(cx, |ws, cx| ws.prepare_close(w, cx))).unwrap();
    cx.foreground_executor().block_test(flush).unwrap();
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
}
