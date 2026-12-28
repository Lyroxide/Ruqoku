use super::details::focus_on;
use super::*;
use gpui_kit::{Pixels, ScrollDelta, ScrollEvent, VisualTestContext, WindowHandle};
use ruqoku_core::settings::{Accent, BandHeight, InterfaceFont, ThemeChoice};
use ruqoku_core::theme::OwnTheme;

pub(super) fn settings_at(
    cx: &mut TestAppContext,
    category: Category,
    width: f32,
    height: f32,
) -> (tempfile::TempDir, WindowHandle<SettingsPage>) {
    setup(cx);
    let dir = tempfile::TempDir::new().unwrap();
    keep_settings_in(cx, dir.path());
    let page = cx.open_window(size(px(width), px(height)), |w, cx| SettingsPage::new(None, w, cx));
    page.update(cx, |p, w, cx| {
        w.activate_window();
        p.set_category(category, w, cx);
        p.focus_handle(cx).focus(w, cx);
    })
    .unwrap();
    cx.run_until_parked();
    draw(cx, page.into());
    (dir, page)
}

fn another_page(cx: &mut TestAppContext, category: Category) -> WindowHandle<SettingsPage> {
    let page = cx.open_window(size(px(1000.0), px(3200.0)), |w, cx| SettingsPage::new(None, w, cx));
    page.update(cx, |p, w, cx| p.set_category(category, w, cx)).unwrap();
    cx.run_until_parked();
    draw(cx, page.into());
    page
}

fn draw(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, w, cx| frame(w, cx)).unwrap();
}

pub(super) fn bounds(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    selector: &'static str,
) -> Option<Bounds<Pixels>> {
    VisualTestContext::from_window(window, cx).debug_bounds(selector)
}

pub(super) fn now(cx: &mut TestAppContext) -> AppSettings {
    cx.read_global::<EditorConfig, _>(|c, _| c.settings().clone())
}

fn worn(cx: &mut TestAppContext) -> [String; 2] {
    let s = now(cx);
    [false, true].map(|dark| s.theme_of(dark).id().to_string())
}

fn search_for(cx: &mut TestAppContext, page: WindowHandle<SettingsPage>, text: &str) {
    let search = page.read_with(cx, |p, _| p.search().clone()).unwrap();
    page.update(cx, |_, w, cx| search.update(cx, |s, cx| s.set_value(text.to_string(), w, cx))).unwrap();
    cx.run_until_parked();
    draw(cx, page.into());
}

fn project_page(
    cx: &mut TestAppContext,
    project: &Entity<ProjectModel>,
    category: Category,
) -> WindowHandle<SettingsPage> {
    let page =
        cx.open_window(size(px(1000.0), px(3400.0)), |w, cx| SettingsPage::new(Some(project.downgrade()), w, cx));
    let window = page.into();
    page.update(cx, |p, w, cx| {
        w.activate_window();
        p.set_category(category, w, cx);
    })
    .unwrap();
    draw(cx, window);
    page
}

#[gpui::test]
fn closing_settings_commits_the_focused_project_field_without_enter(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    keep_settings_in(cx, f._dir.path());
    let project = win.project(cx);
    let page = project_page(cx, &project, Category::Project);
    let window = page.into();
    let pending = |cx: &mut TestAppContext, field, text| {
        draw(cx, window);
        click_in(cx, window, field);
        press_in(cx, window, "secondary-a");
        type_in(cx, window, text);
        page.update(cx, |p, w, cx| p.commit_pending(w, cx)).unwrap();
        cx.run_until_parked();
        project.read_with(cx, |m, _| m.project().manifest().clone())
    };
    assert_eq!(pending(cx, "ptitle-input", "河口").title, "河口");
    assert_eq!(pending(cx, "author-input", "水島").author, "水島");
    page.update(cx, |p, w, cx| p.set_category(Category::Targets, w, cx)).unwrap();
    assert_eq!(pending(cx, "tg-goal-input", "１２，３４５").targets.manuscript.unwrap().get(), 12345);
    let date = ruqoku_core::timestamp::parse_day("2096-02-29").unwrap();
    assert_eq!(pending(cx, "tg-date-input", "2096-02-29").targets.deadline, Some(date));
    assert_eq!(pending(cx, "tg-date-input", "2095-02-29").targets.deadline, Some(date));
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    win.close(cx);
}

#[gpui::test]
fn settings_keeps_the_separator_indent_and_the_keys_after_hiding_a_session_amount(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let dir = tempfile::tempdir().unwrap();
    keep_settings_in(cx, dir.path());
    let project = win.project(cx);
    let page = project_page(cx, &project, Category::Targets);
    let window = page.into();
    click_in(cx, window, "tg-session-mode-1");
    click_in(cx, window, "session-amount");
    press_in(cx, window, "secondary-a");
    type_in(cx, window, "660");
    press_in(cx, window, "enter");
    assert_eq!(
        project.read_with(cx, |p, _| p.project().manifest().targets.session),
        ruqoku_core::targets::SessionTarget::fixed(660)
    );
    click_in(cx, window, "session-amount");
    click_in(cx, window, "tg-session-mode-2");
    press_in(cx, window, "ctrl-tab");
    assert_eq!(page.read_with(cx, |p, _| p.category()).unwrap(), Category::Focus);
    page.update(cx, |p, w, cx| p.set_category(Category::Project, w, cx)).unwrap();
    draw(cx, window);
    click_in(cx, window, "separator-line");
    press_in(cx, window, "secondary-a");
    type_in(cx, window, "　　＊　");
    press_in(cx, window, "enter");
    assert_eq!(project.read_with(cx, |p, _| p.project().manifest().separator_line.clone()), "　　＊");
    cx.update_window(window, |_, w, _| w.remove_window()).unwrap();
    win.close(cx);
}

#[gpui::test]
fn line_spacing_keeps_its_hundredths_after_stepping_in_settings(cx: &mut TestAppContext) {
    let (_dir, page) = settings_at(cx, Category::Editor, 1000.0, 3200.0);
    cx.update(|cx| ruqoku_ui::settings_page::update_settings(cx, |s| s.vertical.line_spacing = 2.15));
    draw(cx, page.into());
    click_in(cx, page.into(), "lsp-plus");
    assert_eq!(now(cx).vertical.line_spacing, 2.25);
    click_in(cx, page.into(), "lsp-minus");
    assert_eq!(now(cx).vertical.line_spacing, 2.15);
}

#[gpui::test]
fn the_dark_side_follows_the_light_theme_until_it_has_its_own(cx: &mut TestAppContext) {
    let (_dir, page) = settings_at(cx, Category::Look, 1000.0, 1600.0);
    let window = page.into();
    assert_eq!(worn(cx), ["usuzumi", "usuzumi"]);
    assert!(bounds(cx, window, "themes-reset").is_none(), "nothing to go back from");

    click_in(cx, window, "volume-asagi-light");
    assert_eq!(worn(cx), ["asagi", "asagi"]);
    click_in(cx, window, "volume-kon-dark");
    assert_eq!(worn(cx), ["asagi", "kon"]);
    click_in(cx, window, "volume-matsuba-light");
    assert_eq!(worn(cx), ["matsuba", "kon"], "the dark side keeps the one chosen for it");

    click_in(cx, window, "themes-reset");
    assert_eq!(worn(cx), ["usuzumi", "usuzumi"]);
    assert_eq!(now(cx).theme_dark, None, "and follows again");
    assert!(bounds(cx, window, "themes-reset").is_none());
}

#[gpui::test]
fn the_look_of_the_window_is_set_and_put_back(cx: &mut TestAppContext) {
    let (_dir, page) = settings_at(cx, Category::Look, 1000.0, 1600.0);
    let window = page.into();
    for (scheme, theme) in
        [("scheme-2", ThemeChoice::Dark), ("scheme-1", ThemeChoice::Light), ("scheme-0", ThemeChoice::System)]
    {
        click_in(cx, window, scheme);
        assert_eq!(now(cx).theme, theme);
    }

    click_in(cx, window, "accent-3");
    assert_eq!(now(cx).accent, Some(Accent::ALL[2]));
    click_in(cx, window, "accent-reset");
    assert_eq!(now(cx).accent, None);

    click_in(cx, window, "interface-font-1");
    assert_eq!(now(cx).interface_font, InterfaceFont::ALL[1]);
    click_in(cx, window, "interface-font-reset");
    assert_eq!(now(cx).interface_font, InterfaceFont::default());

    click_in(cx, window, "band-height-3");
    assert_eq!(now(cx).band_height, Some(BandHeight::Slim));
    click_in(cx, window, "band-height-0");
    assert_eq!(now(cx).band_height, None, "as tall as the window has room for");
}

#[gpui::test]
fn the_arrows_go_from_choice_to_choice(cx: &mut TestAppContext) {
    let (_dir, page) = settings_at(cx, Category::Look, 1000.0, 1600.0);
    let window = page.into();
    click_in(cx, window, "scheme-2");
    for (key, theme) in [
        ("left", ThemeChoice::Light),
        ("up", ThemeChoice::System),
        ("left", ThemeChoice::Dark),
        ("right", ThemeChoice::System),
        ("down", ThemeChoice::Light),
    ] {
        press_in(cx, window, key);
        assert_eq!(now(cx).theme, theme, "{key}");
    }

    click_in(cx, window, "accent-2");
    let last = Accent::ALL.last().copied();
    for (key, accent) in [("left", Some(Accent::ALL[0])), ("left", None), ("left", last), ("right", None)] {
        press_in(cx, window, key);
        assert_eq!(now(cx).accent, accent, "{key}");
    }

    VisualTestContext::from_window(window, cx).simulate_accessibility_activation();
    draw(cx, window);
    let [first, second] = InterfaceFont::ALL;
    focus_on(cx, window, first.name());
    for (key, font) in [("right", second), ("right", first), ("left", second), ("up", first)] {
        press_in(cx, window, key);
        assert_eq!(now(cx).interface_font, font, "{key}");
    }
}

#[gpui::test]
fn the_arrows_go_from_theme_to_theme_in_the_bands_key(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open_sized(cx, &f.root, size(px(1440.0), px(1000.0)));
    let dir = tempfile::TempDir::new().unwrap();
    keep_settings_in(cx, dir.path());
    win.open_item(cx, &f.a);
    win.settle(cx);
    win.click_on(cx, "band-share");
    win.settle(cx);
    win.click_on(cx, "swatch-asagi");
    win.settle(cx);
    assert_eq!(worn(cx)[0], "asagi");
    for (key, theme) in [("right", "sakura"), ("left", "asagi"), ("up", "matsuba"), ("down", "asagi")] {
        win.press(cx, key);
        win.settle(cx);
        assert_eq!(worn(cx)[0], theme, "{key}");
    }
    assert!(win.shown(cx, "band-key"));
    win.close(cx);
}

#[gpui::test]
fn a_theme_is_made_changed_deleted_and_brought_back(cx: &mut TestAppContext) {
    let (_dir, page) = settings_at(cx, Category::Look, 1000.0, 1600.0);
    let window = page.into();
    click_in(cx, window, "look-make");
    assert!(bounds(cx, window, "look-dialog").is_some());
    press_in(cx, window, "escape");
    assert!(bounds(cx, window, "look-dialog").is_none(), "Escape closes the dialog and not the page");
    assert!(now(cx).own_themes.is_empty());

    click_in(cx, window, "look-make");
    click_in(cx, window, "look-hue");
    click_in(cx, window, "look-keep");
    let made = now(cx).own_themes;
    let [theme] = made.as_slice() else { panic!("one theme on the shelf: {made:?}") };
    assert!((178..=181).contains(&theme.hue), "the middle of the slider, not {}", theme.hue);
    assert_eq!(theme.name, theme.traditional().0);
    assert_eq!(worn(cx), ["own1", "own1"], "a new theme is worn at once");

    click_in(cx, window, "theme-edit-own1");
    press_in(cx, window, "ctrl-a");
    type_in(cx, window, "夜明け");
    click_in(cx, window, "look-hue");
    press_in(cx, window, "right");
    click_in(cx, window, "look-keep");
    let changed = now(cx).own_themes;
    assert_eq!(changed.len(), 1, "the same theme, changed");
    assert_eq!(changed[0].name, "夜明け", "a name of its own stays whatever the colour");

    click_in(cx, window, "theme-edit-own1");
    click_in(cx, window, "look-delete");
    assert!(now(cx).own_themes.is_empty());
    assert_eq!(worn(cx), ["usuzumi", "usuzumi"]);
    click_in(cx, window, "look-restore");
    assert_eq!(now(cx).own_themes, changed);
    assert_eq!(worn(cx), ["own1", "own1"], "worn again where it was");
}

#[gpui::test]
fn the_theme_dialog_keeps_the_keys_and_then_gives_them_back(cx: &mut TestAppContext) {
    let (_dir, page) = settings_at(cx, Category::Look, 1000.0, 1600.0);
    let window: AnyWindowHandle = page.into();
    let view = page.update(cx, |_, _, cx| cx.entity()).unwrap();
    cx.update_window(window, |_, w, cx| {
        w.replace_root(cx, |w, cx| gpui_kit::base::Root::new(view, w, cx));
    })
    .unwrap();
    VisualTestContext::from_window(window, cx).simulate_accessibility_activation();
    draw(cx, window);
    let with_keys = |cx: &mut TestAppContext| cx.update_window(window, |_, w, cx| w.focused(cx)).unwrap();
    let make = cx.update(|cx| cx.t("look.make"));
    focus_on(cx, window, &make);
    let button = with_keys(cx);
    click_in(cx, window, "look-make");
    let name = with_keys(cx);
    assert!(name.is_some() && name != button, "the name is there to be typed");
    for key in ["tab", "shift-tab"] {
        let mut stops = 0;
        loop {
            press_in(cx, window, key);
            stops += 1;
            if with_keys(cx) == name {
                break;
            }
            assert!(stops < 15, "{key} left the dialog, which has fewer controls than the page");
        }
        assert!(stops > 5, "{key} goes to every control in it, not only {stops}");
    }
    press_in(cx, window, "escape");
    assert!(bounds(cx, window, "look-dialog").is_none());
    assert!(with_keys(cx) == button, "the button that opened it has the keys again");
}

#[gpui::test]
fn themes_made_in_two_windows_do_not_replace_each_other(cx: &mut TestAppContext) {
    let (_dir, page) = settings_at(cx, Category::Look, 1000.0, 1600.0);
    let (first, second): (AnyWindowHandle, AnyWindowHandle) = (page.into(), another_page(cx, Category::Look).into());
    let shelf = |cx: &mut TestAppContext| now(cx).own_themes.into_iter().map(|t| t.id).collect::<Vec<_>>();
    click_in(cx, first, "look-make");
    click_in(cx, second, "look-make");
    click_in(cx, first, "look-keep");
    click_in(cx, second, "look-keep");
    assert_eq!(shelf(cx), ["own1", "own2"]);
    assert_eq!(worn(cx), ["own2", "own2"]);

    draw(cx, first);
    click_in(cx, first, "theme-edit-own1");
    click_in(cx, second, "theme-edit-own1");
    click_in(cx, second, "look-delete");
    assert_eq!(shelf(cx), ["own2"]);
    click_in(cx, first, "look-keep");
    assert_eq!(shelf(cx), ["own2", "own1"]);
    assert_eq!(worn(cx), ["own2", "own2"]);
    draw(cx, second);
    click_in(cx, second, "look-restore");
    assert_eq!(shelf(cx), ["own3", "own2", "own1"], "and the one deleted comes back beside it");
}

#[gpui::test]
fn an_old_dialog_leaves_the_themes_of_another_window_alone(cx: &mut TestAppContext) {
    let (_dir, page) = settings_at(cx, Category::Look, 1000.0, 1600.0);
    let first: AnyWindowHandle = page.into();
    let old = OwnTheme { hue: 20, ..OwnTheme::draft("own1".into()) };
    cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.own_themes.push(old)));
    draw(cx, first);
    click_in(cx, first, "theme-edit-own1");
    let second: AnyWindowHandle = another_page(cx, Category::Look).into();
    click_in(cx, second, "theme-edit-own1");
    click_in(cx, second, "look-delete");
    let second: AnyWindowHandle = another_page(cx, Category::Look).into();
    click_in(cx, second, "look-make");
    click_in(cx, second, "look-keep");
    let shelf = |cx: &mut TestAppContext| now(cx).own_themes.into_iter().map(|t| (t.id, t.hue)).collect::<Vec<_>>();
    let made = ("own1".to_string(), 325_u16);
    assert_eq!(shelf(cx), [made.clone()]);
    click_in(cx, first, "look-keep");
    assert_eq!(shelf(cx), [made.clone(), ("own2".to_string(), 20)], "both stay");
    assert_eq!(worn(cx), ["own1", "own1"], "and what is worn");

    click_in(cx, first, "theme-edit-own2");
    draw(cx, second);
    click_in(cx, second, "theme-edit-own2");
    click_in(cx, second, "look-hue");
    click_in(cx, second, "look-keep");
    let changed = shelf(cx);
    assert_ne!(changed[1].1, 20);
    click_in(cx, first, "look-delete");
    assert_eq!(shelf(cx), changed);
    click_in(cx, first, "theme-edit-own2");
    click_in(cx, first, "look-delete");
    assert_eq!(shelf(cx), [made], "opened again it does");
}

#[gpui::test]
fn a_theme_being_made_is_not_lost_to_the_keys_that_change_tabs(cx: &mut TestAppContext) {
    use ruqoku_ui::actions::{NextSettingsTab, PreviousSettingsTab};
    let (_dir, page) = settings_at(cx, Category::Look, 1000.0, 1600.0);
    let window = page.into();
    click_in(cx, window, "look-make");
    cx.update_window(window, |_, w, cx| w.dispatch_action(Box::new(NextSettingsTab), cx)).unwrap();
    cx.run_until_parked();
    draw(cx, window);
    assert!(bounds(cx, window, "look-dialog").is_some());
    press_in(cx, window, "escape");
    cx.update_window(window, |_, w, cx| w.dispatch_action(Box::new(PreviousSettingsTab), cx)).unwrap();
    cx.run_until_parked();
    assert_eq!(page.read_with(cx, |p, _| p.category()).unwrap(), Category::General);
}

#[gpui::test]
fn a_copy_of_a_built_in_theme_goes_on_the_shelf_beside_it(cx: &mut TestAppContext) {
    let (_dir, page) = settings_at(cx, Category::Look, 1000.0, 1600.0);
    let window = page.into();
    click_in(cx, window, "theme-copy-matsuba");
    click_in(cx, window, "look-keep");
    let own = now(cx).own_themes;
    assert_eq!(own.len(), 1);
    assert!(own[0].name.contains("松葉"), "named after it: {}", own[0].name);
    assert!(bounds(cx, window, "volume-matsuba-light").is_some() && bounds(cx, window, "volume-own1-light").is_some());
}

#[gpui::test]
fn a_theme_is_read_from_a_line_of_text(cx: &mut TestAppContext) {
    let (_dir, page) = settings_at(cx, Category::Look, 1000.0, 1600.0);
    let window = page.into();
    click_in(cx, window, "look-load");
    type_in(cx, window, "菖蒲/赤/60/35");
    press_in(cx, window, "enter");
    assert!(now(cx).own_themes.is_empty(), "red is not a number");
    assert!(bounds(cx, window, "look-dialog").is_some(), "the text stays to be put right");

    press_in(cx, window, "ctrl-a");
    type_in(cx, window, "菖蒲/325/60/35/濃");
    click_in(cx, window, "look-keep");
    assert!(bounds(cx, window, "look-dialog").is_none());
    let own = now(cx).own_themes;
    assert_eq!(own.iter().map(|t| t.code()).collect::<Vec<_>>(), ["菖蒲/325/60/35/濃"]);
    assert_eq!(worn(cx), ["own1", "own1"]);
}

#[gpui::test]
fn every_tab_says_that_the_settings_could_not_be_read(cx: &mut TestAppContext) {
    setup(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("settings.toml");
    fs::write(&path, "reading_speed = \"fast\"\n").unwrap();
    let (files, _) = AppFiles::load(path, dir.path().join("keymap.toml"));
    assert!(files.settings_unreadable());
    cx.update(|cx| cx.set_global(files));
    let page = cx.open_window(size(px(1000.0), px(800.0)), |w, cx| SettingsPage::new(None, w, cx));
    cx.run_until_parked();
    for category in Category::ALL {
        page.update(cx, |p, w, cx| p.set_category(category, w, cx)).unwrap();
        draw(cx, page.into());
        assert!(bounds(cx, page.into(), "settings-unreadable").is_some(), "{category:?}");
    }
    search_for(cx, page, "reading");
    assert!(bounds(cx, page.into(), "settings-unreadable").is_some());
}

#[gpui::test]
fn a_copy_of_paper_goes_with_the_theme_as_paper_does(cx: &mut TestAppContext) {
    use ruqoku_core::focus::{FocusPreset, PAPER};
    use ruqoku_ui::focus;
    let (dir, page) = settings_at(cx, Category::Focus, 1000.0, 3200.0);
    let window = page.into();
    let turn = |cx: &mut TestAppContext, theme: ThemeChoice| {
        cx.update(|cx| {
            ruqoku_ui::settings_page::update_settings(cx, |s| s.theme = theme);
            ruqoku_ui::theme::apply(None, cx);
        });
        cx.run_until_parked();
        draw(cx, window);
    };
    cx.update(|cx| cx.set_global(focus::Presets::load(dir.path().join("focus"))));
    turn(cx, ThemeChoice::Dark);
    let copy = page.update(cx, |p, _, cx| p.duplicate_preset(PAPER, cx)).unwrap().unwrap();
    draw(cx, window);
    click_in(cx, window, "pwidth-plus");
    let shown = |cx: &mut TestAppContext, id: &str| -> FocusPreset {
        cx.update(|cx| focus::worn(focus::presets(cx).resolve(id), cx))
    };
    let mut papers = Vec::new();
    for theme in [ThemeChoice::Dark, ThemeChoice::Light] {
        turn(cx, theme);
        let (paper, own) = (shown(cx, PAPER), shown(cx, &copy));
        assert_eq!((own.text, own.paper, &own.backdrop), (paper.text, paper.paper, &paper.backdrop), "{theme:?}");
        assert_eq!(own.paper_width, paper.paper_width + 1);
        let look = page.read_with(cx, |p, cx| p.preset_preview().read(cx).look().cloned()).unwrap();
        assert_eq!(look.expect("a look").paper, ruqoku_editor::Look::from(&own).paper, "the preview wears it");
        papers.push(own.paper);
    }
    assert_ne!(papers[0], papers[1]);
}

#[gpui::test]
fn a_field_left_alone_follows_another_window(cx: &mut TestAppContext) {
    use ruqoku_core::focus::PAPER;
    use ruqoku_ui::focus;
    let (dir, page) = settings_at(cx, Category::Focus, 1000.0, 3200.0);
    cx.update(|cx| cx.set_global(focus::Presets::load(dir.path().join("focus"))));
    let copy = page.update(cx, |p, _, cx| p.duplicate_preset(PAPER, cx)).unwrap().unwrap();
    page.update(cx, |p, _, cx| p.make_default_preset(copy.clone(), cx)).unwrap();
    draw(cx, page.into());
    let other = another_page(cx, Category::Focus);
    let field = |cx: &mut TestAppContext, page: WindowHandle<SettingsPage>| {
        page.read_with(cx, |p, _| p.preset_name_field().cloned()).unwrap().expect("a name to type")
    };
    let shown = |cx: &mut TestAppContext, page: WindowHandle<SettingsPage>| {
        field(cx, page).read_with(cx, |s, _| s.value().to_string())
    };
    let name = |cx: &mut TestAppContext| cx.update(|cx| focus::presets(cx).resolve(&copy).name.clone());
    let write = |cx: &mut TestAppContext, page: WindowHandle<SettingsPage>, text: &str| {
        let field = field(cx, page);
        page.update(cx, |_, w, cx| field.update(cx, |s, cx| s.set_value(text.to_string(), w, cx))).unwrap();
    };
    let leave = |cx: &mut TestAppContext, page: WindowHandle<SettingsPage>| {
        page.update(cx, |p, w, cx| p.commit_pending(w, cx)).unwrap();
        cx.run_until_parked();
    };

    write(cx, page, "夜明け");
    leave(cx, page);
    assert_eq!(name(cx), "夜明け");
    leave(cx, other);
    assert_eq!(name(cx), "夜明け", "nothing was typed in the other window");
    draw(cx, other.into());
    assert_eq!(shown(cx, other), "夜明け");

    write(cx, other, "夕暮れ");
    draw(cx, other.into());
    write(cx, page, "真昼");
    leave(cx, page);
    draw(cx, other.into());
    assert_eq!(shown(cx, other), "夕暮れ", "what is being typed stays");
    leave(cx, other);
    assert_eq!(name(cx), "夕暮れ");
    draw(cx, page.into());
    assert_eq!(shown(cx, page), "夕暮れ");
}

#[gpui::test]
fn the_band_leads_to_a_menu_that_a_search_of_the_shortcuts_hid(cx: &mut TestAppContext) {
    let (_dir, page) = settings_at(cx, Category::Keyboard, 1520.0, 700.0);
    let window = page.into();
    let rows = |cx: &mut TestAppContext| page.read_with(cx, |p, cx| p.shortcuts().read(cx).rows(cx).len()).unwrap();
    let all = rows(cx);
    let query = page.read_with(cx, |p, cx| p.shortcuts().read(cx).query().clone()).unwrap();
    page.update(cx, |_, w, cx| query.update(cx, |s, cx| s.set_value("Split pane right", w, cx))).unwrap();
    cx.run_until_parked();
    draw(cx, window);
    assert_eq!(rows(cx), 1);
    click_in(cx, window, "cat-7-group-0");
    assert_eq!(rows(cx), all, "the search ends, as the menu is what was asked for");
    assert_eq!(query.read_with(cx, |s, _| s.value().to_string()), "");
}

#[gpui::test]
fn the_band_leads_down_the_page_and_back(cx: &mut TestAppContext) {
    let (_dir, page) = settings_at(cx, Category::Look, 1520.0, 500.0);
    let window: AnyWindowHandle = page.into();
    let settle = |cx: &mut TestAppContext| {
        cx.executor().advance_clock(Duration::from_secs(1));
        draw(cx, window);
        draw(cx, window);
    };
    let hidden = |cx: &mut TestAppContext| bounds(cx, window, "row-accent").is_none_or(|b| b.top() >= px(500.0));
    assert!(hidden(cx), "the last group starts below the window");
    click_in(cx, window, "cat-1-group-3");
    settle(cx);
    assert!(!hidden(cx), "its rows came up");
    let tab = bounds(cx, window, "cat-1").unwrap();
    let at = point(tab.center().x, tab.bottom() - px(12.0));
    VisualTestContext::from_window(window, cx).simulate_click(at, Modifiers::default());
    settle(cx);
    assert!(hidden(cx), "back at the top");
}

#[gpui::test]
fn a_tab_pressed_during_a_search_opens_at_what_was_found(cx: &mut TestAppContext) {
    let (_dir, page) = settings_at(cx, Category::General, 1520.0, 500.0);
    let window = page.into();
    search_for(cx, page, "画面のフォント");
    assert!(bounds(cx, window, "row-interface-font").is_some_and(|b| b.top() < px(500.0)), "found on another tab");
    assert!(bounds(cx, window, "row-lang").is_none());
    click_in(cx, window, "cat-1");
    draw(cx, window);
    assert_eq!(page.read_with(cx, |p, _| p.category()).unwrap(), Category::Look);
    assert_eq!(page.read_with(cx, |p, cx| p.search().read(cx).value().to_string()).unwrap(), "");
    assert!(bounds(cx, window, "row-interface-font").is_some_and(|b| b.top() < px(500.0)), "and brought up here");
}

#[gpui::test]
fn a_tab_reached_with_the_keys_during_a_search_opens_at_what_was_found(cx: &mut TestAppContext) {
    let (_dir, page) = settings_at(cx, Category::General, 1520.0, 500.0);
    let window = page.into();
    press_in(cx, window, "ctrl-f");
    search_for(cx, page, "画面のフォント");
    press_in(cx, window, "ctrl-tab");
    draw(cx, window);
    assert_eq!(page.read_with(cx, |p, _| p.category()).unwrap(), Category::Look);
    assert_eq!(page.read_with(cx, |p, cx| p.search().read(cx).value().to_string()).unwrap(), "");
    assert!(bounds(cx, window, "row-interface-font").is_some_and(|b| b.top() < px(500.0)), "and not at its top");
}

#[gpui::test]
fn tab_goes_from_the_search_to_the_open_tab_and_the_arrows_on_from_there(cx: &mut TestAppContext) {
    let (_dir, page) = settings_at(cx, Category::Look, 1000.0, 700.0);
    let window = page.into();
    press_in(cx, window, "ctrl-f");
    cx.update_window(window, |_, w, cx| {
        w.focus_next(cx);
        frame(w, cx);
    })
    .unwrap();
    press_in(cx, window, "right");
    assert_eq!(page.read_with(cx, |p, _| p.category()).unwrap(), Category::Editor);
}

#[gpui::test]
fn a_search_of_the_settings_finds_commands_too(cx: &mut TestAppContext) {
    let (_dir, page) = settings_at(cx, Category::General, 1000.0, 1600.0);
    let shown = |cx: &mut TestAppContext| {
        page.read_with(cx, |p, cx| p.shortcuts().read(cx).rows(cx).iter().map(|r| r.command.id).collect::<Vec<_>>())
            .unwrap()
    };
    let all = shown(cx).len();
    search_for(cx, page, "Split pane right");
    assert_eq!(shown(cx), ["ruqoku::SplitRight"]);
    assert!(bounds(cx, page.into(), "sc-row-0").is_some(), "listed with what the other tabs have");
    search_for(cx, page, "");
    assert_eq!(shown(cx).len(), all, "and every one of them again after it");
}

#[gpui::test]
fn every_tab_stays_in_a_narrow_window(cx: &mut TestAppContext) {
    for width in [700.0, 560.0] {
        let (_dir, page) = settings_at(cx, Category::Look, width, 700.0);
        for tab in ["cat-0", "cat-8", "page-search", "scheme-2", "volume-wara-dark"] {
            let b = bounds(cx, page.into(), tab).unwrap_or_else(|| panic!("{tab} is drawn at {width}px"));
            assert!(b.left() >= px(0.0) && b.right() <= px(width), "{tab} is in the window at {width}px: {b:?}");
        }
        let search = bounds(cx, page.into(), "page-search").unwrap();
        assert_eq!(search.size.height, px(32.0), "as tall as the buttons beside it");
        page.update(cx, |_, w, _| w.remove_window()).unwrap();
    }
}

#[gpui::test]
fn the_wheel_moves_a_list_to_its_end_before_the_page_around_it(cx: &mut TestAppContext) {
    let (dir, page) = settings_at(cx, Category::Editor, 1000.0, 1100.0);
    system_fonts(cx, 0);
    cx.update(|cx| {
        cx.set_global(ruqoku_ui::focus::Presets::load(dir.path().join("focus")));
        for _ in 0..16 {
            ruqoku_ui::focus::update_presets(cx, |p| p.create(Lang::En));
        }
    });
    let families = cx.update(|cx| cx.global::<EditorConfig>().engine().fonts.families());
    let font = selector("font-family", &families[4].name);

    for (category, row, beside) in
        [(Category::Editor, font, "settings-preview"), (Category::Focus, "focus-preset-4", "focus-new")]
    {
        page.update(cx, |p, w, cx| p.set_category(category, w, cx)).unwrap();
        cx.run_until_parked();
        draw(cx, page.into());
        let position = bounds(cx, page.into(), row).unwrap().center();
        let turn = |cx: &mut TestAppContext, by: f32| {
            let delta = ScrollDelta::Pixels(point(px(0.0), px(by)));
            let event = ScrollEvent { position, delta, ..Default::default() };
            cx.update_window(page.into(), |_, w, cx| {
                w.dispatch_event(event.to_platform_input(), cx);
                frame(w, cx);
            })
            .unwrap();
            [row, beside].map(|part| bounds(cx, page.into(), part).unwrap().top())
        };
        let start = turn(cx, 0.0);
        assert_eq!(turn(cx, -20.0), [start[0] - px(20.0), start[1]], "{category:?}: only the list goes down");
        assert_eq!(turn(cx, 20.0), start, "{category:?}: and up again");
        let end = (0..100).map(|_| turn(cx, -20.0)).find(|at| at[1] != start[1]).expect("the page scrolls");
        assert!(end[0] < start[0] - px(60.0), "{category:?}: the page moves once the list is at its end");
        assert_eq!(turn(cx, 20.0), [end[0] + px(20.0), end[1]], "{category:?}: the list goes back up first");
    }
}
