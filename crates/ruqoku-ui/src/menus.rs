use gpui_kit::{
    Action, App, Global, Menu, MenuItem, OsAction, };

use ruqoku_core::recent::{RecentList, RecentProject};
use ruqoku_editor::actions as ed;
use ruqoku_editor::{EditorConfig, Translate};

use crate::actions::*;

#[derive(Clone)]
enum Entry {
    Command {
        label_key: &'static str,
        action: fn() -> Box<dyn Action>,
        os_action: Option<OsAction>,
        checked: Option<fn(&App) -> bool>,
    },
    Submenu {
        label_key: &'static str,
        items: &'static [Entry],
    },
    Recent,
    Separator,
}

struct TopMenu {
    label_key: &'static str,
    items: &'static [Entry],
}

const fn cmd(label_key: &'static str, action: fn() -> Box<dyn Action>) -> Entry {
    Entry::Command { label_key, action, os_action: None, checked: None }
}

const fn os_cmd(label_key: &'static str, action: fn() -> Box<dyn Action>, os_action: OsAction) -> Entry {
    Entry::Command { label_key, action, os_action: Some(os_action), checked: None }
}

const fn toggle_cmd(label_key: &'static str, action: fn() -> Box<dyn Action>, checked: fn(&App) -> bool) -> Entry {
    Entry::Command { label_key, action, os_action: None, checked: Some(checked) }
}

fn typewriter_on(cx: &App) -> bool {
    cx.try_global::<EditorConfig>().is_some_and(|c| c.settings().typewriter_scrolling)
}

fn invisibles_on(cx: &App) -> bool {
    cx.try_global::<EditorConfig>().is_some_and(|c| c.settings().show_invisibles)
}

fn name_underlines_on(cx: &App) -> bool {
    cx.try_global::<EditorConfig>().is_some_and(|c| c.settings().underline_names)
}

const COPY_AS_ITEMS: &[Entry] = &[
    cmd("cmd.copy_kakuyomu", || Box::new(CopyKakuyomu)),
    cmd("cmd.copy_narou", || Box::new(CopyNarou)),
    cmd("cmd.copy_alpha_polis", || Box::new(CopyAlphaPolis)),
    cmd("cmd.copy_hameln", || Box::new(CopyHameln)),
    cmd("cmd.copy_pixiv", || Box::new(CopyPixiv)),
    cmd("cmd.copy_novel_up", || Box::new(CopyNovelUp)),
    cmd("cmd.copy_tales", || Box::new(CopyTales)),
    cmd("cmd.copy_note", || Box::new(CopyNote)),
    cmd("cmd.copy_everystar", || Box::new(CopyEverystar)),
    cmd("cmd.copy_plain_readings", || Box::new(CopyPlainReadings)),
    cmd("cmd.copy_plain_text", || Box::new(CopyPlainText)),
];

const FILE_ITEMS: &[Entry] = &[
    cmd("cmd.new_project", || Box::new(NewProject)),
    cmd("cmd.open_project", || Box::new(OpenProject)),
    Entry::Recent,
    Entry::Separator,
    cmd("cmd.new_document", || Box::new(NewDocument)),
    cmd("sheet.create", || Box::new(NewFromTemplate)),
    cmd("cmd.new_folder", || Box::new(NewFolder)),
    Entry::Separator,
    cmd("cmd.import_text_files", || Box::new(ImportTextFiles)),
    cmd("cmd.import_image", || Box::new(ImportImage)),
    cmd("cmd.link_image", || Box::new(LinkImage)),
    cmd("cmd.import_pdf", || Box::new(ImportPdf)),
    cmd("cmd.add_web_page", || Box::new(AddWebPage)),
    cmd("cmd.print_preview", || Box::new(PrintPreview)),
    cmd("cmd.export", || Box::new(Export)),
    cmd("cmd.copy_for_posting", || Box::new(CopyForPosting)),
    Entry::Submenu { label_key: "menu.copy_as", items: COPY_AS_ITEMS },
    Entry::Separator,
    cmd("cmd.save_now", || Box::new(SaveNow)),
    cmd("sheet.save_doc", || Box::new(SaveDocumentTemplate)),
    cmd("sheet.save_project", || Box::new(SaveProjectTemplate)),
    cmd("cmd.take_snapshot", || Box::new(TakeSnapshot)),
    cmd("cmd.take_snapshot_titled", || Box::new(TakeSnapshotTitled)),
    Entry::Separator,
    cmd("cmd.open_settings", || Box::new(OpenSettings)),
    cmd("cmd.close_project", || Box::new(CloseProject)),
    cmd("cmd.quit", || Box::new(Quit)),
];

const EDIT_ITEMS: &[Entry] = &[
    os_cmd("cmd.undo", || Box::new(ed::Undo), OsAction::Undo),
    os_cmd("cmd.redo", || Box::new(ed::Redo), OsAction::Redo),
    Entry::Separator,
    os_cmd("cmd.cut", || Box::new(ed::Cut), OsAction::Cut),
    os_cmd("cmd.copy", || Box::new(ed::Copy), OsAction::Copy),
    os_cmd("cmd.paste", || Box::new(ed::Paste), OsAction::Paste),
    cmd("cmd.paste_without_assists", || Box::new(ed::PasteWithoutAssists)),
    cmd("cmd.copy_plain_reading", || Box::new(ed::CopyPlainReading)),
    os_cmd("cmd.select_all", || Box::new(ed::SelectAll), OsAction::SelectAll),
    Entry::Separator,
    cmd("cmd.find", || Box::new(Find)),
    cmd("cmd.replace", || Box::new(Replace)),
    cmd("cmd.find_next", || Box::new(FindNext)),
    cmd("cmd.find_previous", || Box::new(FindPrevious)),
    cmd("cmd.find_in_project", || Box::new(FindInProject)),
    Entry::Separator,
    cmd("cmd.ruby", || Box::new(ed::Ruby)),
    cmd("cmd.emphasis", || Box::new(ed::Emphasis)),
    cmd("cmd.insert_name", || Box::new(InsertName)),
    cmd("cmd.add_name_page", || Box::new(AddNamePage)),
    cmd("cmd.add_comment", || Box::new(ed::AddComment)),
    cmd("cmd.add_link", || Box::new(AddLink)),
    cmd("cmd.insert_illustration", || Box::new(InsertIllustration)),
    cmd("cmd.tidy_manuscript", || Box::new(ed::TidyManuscript)),
    cmd("cmd.format_indentation", || Box::new(ed::FormatIndentation)),
    cmd("cmd.quick_fix", || Box::new(ed::QuickFix)),
];

const VIEW_ITEMS: &[Entry] = &[
    cmd("cmd.toggle_continuous", || Box::new(ToggleContinuous)),
    cmd("cmd.view_cards", || Box::new(ViewCards)),
    cmd("cmd.view_outline", || Box::new(ViewOutline)),
    cmd("cmd.toggle_writing_mode", || Box::new(ed::ToggleWritingMode)),
    Entry::Separator,
    cmd("cmd.toggle_tree", || Box::new(ToggleTree)),
    cmd("cmd.show_collections", || Box::new(ShowCollections)),
    cmd("cmd.toggle_inspector", || Box::new(ToggleInspector)),
    Entry::Separator,
    cmd("cmd.split_right", || Box::new(SplitRight)),
    cmd("cmd.split_down", || Box::new(SplitDown)),
    cmd("cmd.close_pane", || Box::new(ClosePane)),
    cmd("cmd.toggle_lock_pane", || Box::new(ToggleLockPane)),
    Entry::Separator,
    cmd("cmd.toggle_focus_mode", || Box::new(ToggleFocusMode)),
    Entry::Separator,
    cmd("cmd.zoom_in", || Box::new(ed::ZoomIn)),
    cmd("cmd.zoom_out", || Box::new(ed::ZoomOut)),
    cmd("cmd.zoom_reset", || Box::new(ed::ZoomReset)),
    Entry::Separator,
    toggle_cmd("cmd.toggle_typewriter", || Box::new(ToggleTypewriterScrolling), typewriter_on),
    toggle_cmd("cmd.toggle_invisibles", || Box::new(ToggleInvisibleCharacters), invisibles_on),
    toggle_cmd("cmd.toggle_name_underlines", || Box::new(ToggleNameUnderlines), name_underlines_on),
    Entry::Separator,
    cmd("cmd.quick_open", || Box::new(QuickOpen)),
    cmd("cmd.reveal_in_tree", || Box::new(RevealInTree)),
    cmd("cmd.command_palette", || Box::new(CommandPalette)),
];

const DOCUMENT_ITEMS: &[Entry] = &[
    cmd("cmd.take_snapshot", || Box::new(TakeSnapshot)),
    cmd("cmd.take_snapshot_titled", || Box::new(TakeSnapshotTitled)),
    cmd("cmd.open_comments", || Box::new(OpenComments)),
    cmd("cmd.open_snapshots", || Box::new(OpenSnapshots)),
    cmd("cmd.open_related", || Box::new(OpenRelated)),
    cmd("cmd.show_foreshadowing", || Box::new(ShowForeshadowing)),
    cmd("cmd.follow_foreshadowing", || Box::new(FollowForeshadowing)),
    cmd("cmd.next_change", || Box::new(NextChange)),
    cmd("cmd.previous_change", || Box::new(PreviousChange)),
    cmd("cmd.restore_change", || Box::new(RestoreChange)),
    cmd("cmd.other_version", || Box::new(OtherVersion)),
    cmd("cmd.toggle_side_by_side", || Box::new(ToggleSideBySide)),
    Entry::Separator,
    cmd("cmd.split_at_caret", || Box::new(SplitAtCaret)),
    cmd("cmd.split_with_title", || Box::new(SplitWithTitle)),
    cmd("cmd.merge", || Box::new(Merge)),
    cmd("cmd.ruby_names_in_document", || Box::new(RubyNamesInDocument)),
    Entry::Separator,
    cmd("cmd.duplicate", || Box::new(Duplicate)),
    cmd("cmd.convert_item", || Box::new(ConvertItem)),
    cmd("cmd.toggle_lock_document", || Box::new(ToggleLockDocument)),
    cmd("cmd.toggle_mode_lock", || Box::new(ToggleModeLock)),
    cmd("cmd.tree_trash", || Box::new(TreeTrash)),
];

const PROJECT_ITEMS: &[Entry] = &[
    cmd("cmd.open_project_settings", || Box::new(OpenProjectSettings)),
    cmd("cmd.open_targets", || Box::new(OpenTargets)),
    cmd("cmd.open_statistics", || Box::new(OpenStatistics)),
    cmd("cmd.open_writing_history", || Box::new(OpenWritingHistory)),
    cmd("cmd.reset_session", || Box::new(ResetSession)),
    cmd("cmd.open_snapshots", || Box::new(OpenSnapshots)),
    cmd("cmd.ruby_names_in_manuscript", || Box::new(RubyNamesInManuscript)),
    Entry::Separator,
    cmd("cmd.empty_trash", || Box::new(EmptyTrash)),
];

const WINDOW_ITEMS: &[Entry] = &[
    cmd("cmd.save_layout", || Box::new(SaveLayout)),
    cmd("cmd.apply_layout", || Box::new(ApplyLayout)),
    cmd("cmd.delete_layout", || Box::new(DeleteLayout)),
    Entry::Separator,
    cmd("cmd.move_pane_to_window", || Box::new(MovePaneToWindow)),
    #[cfg(target_os = "macos")]
    cmd("cmd.return_pane_to_main", || Box::new(ReturnPaneToMain)),
    cmd("cmd.bring_all_panes_back", || Box::new(BringAllPanesBack)),
    Entry::Separator,
    cmd("cmd.focus_pane_left", || Box::new(FocusPaneLeft)),
    cmd("cmd.focus_pane_right", || Box::new(FocusPaneRight)),
    cmd("cmd.focus_pane_up", || Box::new(FocusPaneUp)),
    cmd("cmd.focus_pane_down", || Box::new(FocusPaneDown)),
    cmd("cmd.swap_pane_left", || Box::new(SwapPaneLeft)),
    cmd("cmd.swap_pane_right", || Box::new(SwapPaneRight)),
    cmd("cmd.swap_pane_up", || Box::new(SwapPaneUp)),
    cmd("cmd.swap_pane_down", || Box::new(SwapPaneDown)),
    Entry::Separator,
    cmd("cmd.go_back", || Box::new(GoBack)),
    cmd("cmd.go_forward", || Box::new(GoForward)),
    cmd("cmd.previous_document", || Box::new(PreviousDocument)),
    cmd("cmd.next_document", || Box::new(NextDocument)),
];

const HELP_ITEMS: &[Entry] = &[
    cmd("cmd.guide", || Box::new(UserGuide)),
    cmd("cmd.open_keyboard_shortcuts", || Box::new(OpenKeyboardShortcuts)),
    cmd("cmd.about", || Box::new(About)),
];

const TOP_MENUS: &[TopMenu] = &[
    TopMenu { label_key: "menu.file", items: FILE_ITEMS },
    TopMenu { label_key: "menu.edit", items: EDIT_ITEMS },
    TopMenu { label_key: "menu.view", items: VIEW_ITEMS },
    TopMenu { label_key: "menu.document", items: DOCUMENT_ITEMS },
    TopMenu { label_key: "menu.project", items: PROJECT_ITEMS },
    TopMenu { label_key: "menu.window", items: WINDOW_ITEMS },
    TopMenu { label_key: "menu.help", items: HELP_ITEMS },
];

/// The commands in each menu and in the menus under it, by the key of the
/// menu's name. The shortcuts are listed the way the menus are.
pub(crate) fn commands() -> Vec<(&'static str, Vec<&'static str>)> {
    fn collect(items: &[Entry], out: &mut Vec<&'static str>) {
        for item in items {
            match item {
                Entry::Command { action, .. } => out.push(action().name()),
                Entry::Submenu { items, .. } => collect(items, out),
                Entry::Recent | Entry::Separator => {}
            }
        }
    }
    let of = |menu: &TopMenu| {
        let mut ids = Vec::new();
        collect(menu.items, &mut ids);
        (menu.label_key, ids)
    };
    TOP_MENUS.iter().map(of).collect()
}

/// Builds the native application menus for the current language,
/// shortcuts, settings and recent-project list.
pub fn build_native_menus(cx: &App) -> Vec<Menu> {
    let lang = cx.lang();
    let mut menus = Vec::with_capacity(TOP_MENUS.len() + 1);
    #[cfg(target_os = "macos")]
    {
        menus.push(Menu::new(lang.t("app.name")).items([
            MenuItem::action(lang.t("cmd.about"), About),
            MenuItem::separator(),
            MenuItem::action(lang.t("cmd.open_settings"), OpenSettings),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", gpui_kit::SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action(lang.t("cmd.quit"), Quit),
        ]));
    }
    for top in TOP_MENUS {
        menus.push(Menu::new(lang.t(top.label_key)).items(build_native_entries(top.items, cx)));
    }
    menus
}

/// Installs (or refreshes) the native application menus via `cx.set_menus`.
/// Call whenever the interface language, shortcuts or toggle settings change.
/// [`set_recent`] installs them when the recent list changes.
pub fn install(cx: &mut App) {
    cx.set_menus(build_native_menus(cx));
}

/// All windows share the same list, including changes not yet on disk.
/// The native menu only shows projects that still exist.
pub(crate) struct RecentMenu {
    all: RecentList,
    shown: Vec<RecentProject>,
}

impl Global for RecentMenu {}

/// Lists the projects of `recent` that still exist under Open Recent and
/// installs the menus. Call at startup and wherever the recent list is saved,
/// so the other rebuilds don't touch the disk.
pub fn set_recent(recent: &RecentList, cx: &mut App) {
    let shown = recent.projects.iter().filter(|p| RecentList::exists(p)).cloned().collect();
    cx.set_global(RecentMenu { all: recent.clone(), shown });
    install(cx);
}

pub(crate) fn recent(cx: &App) -> RecentList {
    cx.try_global::<RecentMenu>().map(|r| r.all.clone()).unwrap_or_default()
}

pub(crate) fn update_recent(cx: &mut App, change: impl FnOnce(&mut RecentList)) {
    let mut list = recent(cx);
    change(&mut list);
    if cx.try_global::<RecentMenu>().is_some_and(|r| r.all == list) {
        return;
    }
    if let Some(files) = cx.try_global::<crate::settings_page::AppFiles>() {
        match list.bytes() {
            Ok(bytes) => files.queue.write_now(&files.recent, ruqoku_core::save_queue::Folder::Create, bytes),
            Err(error) => tracing::warn!(%error, "could not save recent projects"),
        }
    }
    set_recent(&list, cx);
}

fn build_native_entries(entries: &[Entry], cx: &App) -> Vec<MenuItem> {
    let lang = cx.lang();
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        match entry {
            Entry::Command { label_key, action, os_action, checked, .. } => {
                out.push(MenuItem::Action {
                    name: lang.t(label_key).into(),
                    action: (action)(),
                    os_action: *os_action,
                    checked: checked.is_some_and(|f| f(cx)),
                    disabled: false,
                });
            }
            Entry::Submenu { label_key, items } => {
                out.push(MenuItem::submenu(Menu::new(lang.t(label_key)).items(build_native_entries(items, cx))));
            }
            Entry::Recent => {
                let items = recent_native_items(cx);
                out.push(MenuItem::submenu(Menu::new(lang.t("menu.open_recent")).items(items)));
            }
            Entry::Separator => out.push(MenuItem::separator()),
        }
    }
    out
}

fn recent_native_items(cx: &App) -> Vec<MenuItem> {
    let shown = cx.try_global::<RecentMenu>().map_or(&[][..], |r| &r.shown);
    let mut out: Vec<MenuItem> =
        shown.iter().map(|p| MenuItem::action(p.title.clone(), OpenRecentProject { path: p.path.clone() })).collect();
    if out.is_empty() {
        out.push(MenuItem::action(cx.t("start.none"), OpenProject).disabled(true));
    }
    out
}

/// The seal at the start of every window's bar. On Windows and Linux it opens
/// the application's menus; macOS has them along the top of the screen.
pub fn seal_menu(cx: &App) -> gpui_kit::AnyElement {
    #[cfg(target_os = "macos")]
    {
        use gpui_kit::{Role, div, prelude::*};
        div()
            .id("tb-seal")
            .role(Role::Image)
            .aria_label(cx.t("app.name"))
            .flex_none()
            .child(crate::widgets::seal(27.0))
            .into_any_element()
    }
    #[cfg(not(target_os = "macos"))]
    popup::menu_button(cx)
}

/// The menus under the seal, where there is no menu bar of the system's.
#[cfg(not(target_os = "macos"))]
mod popup {
    use gpui_kit::component::button::ButtonVariants;
    use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
    use gpui_kit::{
        AnyElement, App, Context, FocusHandle, InteractiveElement,
        IntoElement, MouseButton, ParentElement, Styled, Window, div,
    };

    use ruqoku_core::recent::RecentList;
    use ruqoku_editor::Translate;

    use super::{Entry, TOP_MENUS};
    use crate::actions::OpenRecentProject;
    use crate::widgets;

    pub(super) fn menu_button(cx: &App) -> AnyElement {
        let tip = cx.t("menu.app");
        div()
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(widgets::tip(
                "tb-menu",
                widgets::button("tb-menu")
                    .debug_selector(|| "app-menu".into())
                    .ghost()
                    .w(crate::scale::CONTROL)
                    .px_0()
                    .child(widgets::seal(27.0))
                    .accessibility_label(tip.clone())
                    .dropdown_menu(|mut menu, window, cx| {
                        let context = window.focused(cx);
                        if let Some(prev) = context.clone() {
                            menu = menu.action_context(prev);
                        }
                        let lang = cx.lang();
                        for top in TOP_MENUS {
                            let items = top.items;
                            let context = context.clone();
                            menu = menu.submenu(lang.t(top.label_key), window, cx, move |sub, window, cx| {
                                build_popup_entries(sub, items, context.clone(), window, cx)
                            });
                        }
                        menu
                    }),
                tip,
            ))
            .into_any_element()
    }

    fn build_popup_entries(
        mut menu: PopupMenu,
        entries: &'static [Entry],
        context: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let lang = cx.lang();
        for entry in entries {
            match entry {
                Entry::Command { label_key, action, checked, .. } => {
                    let cmd_id = (action)().name();
                    let action = *action;
                    let context = context.clone();
                    // Dispatch through `on_click` rather than `PopupMenuItem::action`:
                    // GPUI Kit draws its own plain-text shortcut next to any item that
                    // carries an action, which would duplicate `widgets::menu_item`'s
                    // key caps.
                    let mut item = widgets::menu_item(lang.t(label_key), cmd_id, cx).on_click(move |_, window, cx| {
                        if let Some(handle) = &context {
                            handle.focus(window, cx);
                        }
                        window.dispatch_action(action(), cx);
                    });
                    if let Some(f) = checked {
                        item = item.checked(f(cx));
                    }
                    menu = menu.item(item);
                }
                Entry::Submenu { label_key, items } => {
                    let items = *items;
                    let context = context.clone();
                    menu = menu.submenu(lang.t(label_key), window, cx, move |sub, window, cx| {
                        build_popup_entries(sub, items, context.clone(), window, cx)
                    });
                }
                Entry::Recent => {
                    menu = menu.submenu(lang.t("menu.open_recent"), window, cx, |mut sub, _, cx| {
                        let recent = super::recent(cx);
                        let mut count = 0;
                        for p in recent.projects {
                            if RecentList::exists(&p) {
                                sub = sub.item(
                                    PopupMenuItem::new(p.title).action(Box::new(OpenRecentProject { path: p.path })),
                                );
                                count += 1;
                            }
                        }
                        if count == 0 {
                            sub = sub.item(PopupMenuItem::new(cx.t("start.none")).disabled(true));
                        }
                        sub
                    });
                }
                Entry::Separator => {
                    menu = menu.separator();
                }
            }
        }
        menu
    }
}
