use gpui_kit::{
    Action, App, Div, Global, InteractiveElement, Menu, MenuItem, OsAction, ParentElement, Role,
    StatefulInteractiveElement, Styled, Window, div,
};

use ruqoku_core::recent::{RecentList, RecentProject};
use ruqoku_editor::actions as ed;
use ruqoku_editor::{EditorConfig, Translate};

use crate::actions::*;

#[derive(Clone)]
enum Entry {
    Command {
        label_key: &'static str,
        #[cfg_attr(
            target_os = "macos",
            allow(dead_code, reason = "macOS's menu bar shows shortcuts itself; only the in-window menu reads it")
        )]
        cmd_id: &'static str,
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

const fn cmd(label_key: &'static str, cmd_id: &'static str, action: fn() -> Box<dyn Action>) -> Entry {
    Entry::Command { label_key, cmd_id, action, os_action: None, checked: None }
}

const fn os_cmd(
    label_key: &'static str,
    cmd_id: &'static str,
    action: fn() -> Box<dyn Action>,
    os_action: OsAction,
) -> Entry {
    Entry::Command { label_key, cmd_id, action, os_action: Some(os_action), checked: None }
}

const fn toggle_cmd(
    label_key: &'static str,
    cmd_id: &'static str,
    action: fn() -> Box<dyn Action>,
    checked: fn(&App) -> bool,
) -> Entry {
    Entry::Command { label_key, cmd_id, action, os_action: None, checked: Some(checked) }
}

fn typewriter_on(cx: &App) -> bool {
    cx.try_global::<EditorConfig>().is_some_and(|c| c.settings().typewriter_scrolling)
}

fn invisibles_on(cx: &App) -> bool {
    cx.try_global::<EditorConfig>().is_some_and(|c| c.settings().show_invisibles)
}

const COPY_AS_ITEMS: &[Entry] = &[
    cmd("cmd.copy_kakuyomu", "ruqoku::CopyKakuyomu", || Box::new(CopyKakuyomu)),
    cmd("cmd.copy_narou", "ruqoku::CopyNarou", || Box::new(CopyNarou)),
    cmd("cmd.copy_plain_readings", "ruqoku::CopyPlainReadings", || Box::new(CopyPlainReadings)),
    cmd("cmd.copy_plain_text", "ruqoku::CopyPlainText", || Box::new(CopyPlainText)),
];

const FILE_ITEMS: &[Entry] = &[
    cmd("cmd.new_project", "ruqoku::NewProject", || Box::new(NewProject)),
    cmd("cmd.open_project", "ruqoku::OpenProject", || Box::new(OpenProject)),
    Entry::Recent,
    Entry::Separator,
    cmd("cmd.new_document", "ruqoku::NewDocument", || Box::new(NewDocument)),
    cmd("cmd.new_folder", "ruqoku::NewFolder", || Box::new(NewFolder)),
    Entry::Separator,
    cmd("cmd.import_text_files", "ruqoku::ImportTextFiles", || Box::new(ImportTextFiles)),
    cmd("cmd.import_image", "ruqoku::ImportImage", || Box::new(ImportImage)),
    cmd("cmd.link_image", "ruqoku::LinkImage", || Box::new(LinkImage)),
    cmd("cmd.add_web_page", "ruqoku::AddWebPage", || Box::new(AddWebPage)),
    cmd("cmd.export", "ruqoku::Export", || Box::new(Export)),
    cmd("cmd.copy_for_posting", "ruqoku::CopyForPosting", || Box::new(CopyForPosting)),
    Entry::Submenu { label_key: "menu.copy_as", items: COPY_AS_ITEMS },
    Entry::Separator,
    cmd("cmd.save_now", "ruqoku::SaveNow", || Box::new(SaveNow)),
    cmd("cmd.take_snapshot", "ruqoku::TakeSnapshot", || Box::new(TakeSnapshot)),
    cmd("cmd.take_snapshot_titled", "ruqoku::TakeSnapshotTitled", || Box::new(TakeSnapshotTitled)),
    Entry::Separator,
    cmd("cmd.open_settings", "ruqoku::OpenSettings", || Box::new(OpenSettings)),
    cmd("cmd.close_project", "ruqoku::CloseProject", || Box::new(CloseProject)),
    cmd("cmd.quit", "ruqoku::Quit", || Box::new(Quit)),
];

const EDIT_ITEMS: &[Entry] = &[
    os_cmd("cmd.undo", "rq_editor::Undo", || Box::new(ed::Undo), OsAction::Undo),
    os_cmd("cmd.redo", "rq_editor::Redo", || Box::new(ed::Redo), OsAction::Redo),
    Entry::Separator,
    os_cmd("cmd.cut", "rq_editor::Cut", || Box::new(ed::Cut), OsAction::Cut),
    os_cmd("cmd.copy", "rq_editor::Copy", || Box::new(ed::Copy), OsAction::Copy),
    os_cmd("cmd.paste", "rq_editor::Paste", || Box::new(ed::Paste), OsAction::Paste),
    cmd("cmd.paste_without_assists", "rq_editor::PasteWithoutAssists", || Box::new(ed::PasteWithoutAssists)),
    cmd("cmd.copy_plain_reading", "rq_editor::CopyPlainReading", || Box::new(ed::CopyPlainReading)),
    os_cmd("cmd.select_all", "rq_editor::SelectAll", || Box::new(ed::SelectAll), OsAction::SelectAll),
    Entry::Separator,
    cmd("cmd.find", "ruqoku::Find", || Box::new(Find)),
    cmd("cmd.replace", "ruqoku::Replace", || Box::new(Replace)),
    cmd("cmd.find_next", "ruqoku::FindNext", || Box::new(FindNext)),
    cmd("cmd.find_previous", "ruqoku::FindPrevious", || Box::new(FindPrevious)),
    cmd("cmd.find_in_project", "ruqoku::FindInProject", || Box::new(FindInProject)),
    Entry::Separator,
    cmd("cmd.ruby", "rq_editor::Ruby", || Box::new(ed::Ruby)),
    cmd("cmd.emphasis", "rq_editor::Emphasis", || Box::new(ed::Emphasis)),
    cmd("cmd.format_indentation", "rq_editor::FormatIndentation", || Box::new(ed::FormatIndentation)),
    cmd("cmd.quick_fix", "rq_editor::QuickFix", || Box::new(ed::QuickFix)),
];

const VIEW_ITEMS: &[Entry] = &[
    cmd("cmd.toggle_continuous", "ruqoku::ToggleContinuous", || Box::new(ToggleContinuous)),
    cmd("cmd.view_cards", "ruqoku::ViewCards", || Box::new(ViewCards)),
    cmd("cmd.view_outline", "ruqoku::ViewOutline", || Box::new(ViewOutline)),
    cmd("cmd.toggle_writing_mode", "rq_editor::ToggleWritingMode", || Box::new(ed::ToggleWritingMode)),
    Entry::Separator,
    cmd("cmd.toggle_tree", "ruqoku::ToggleTree", || Box::new(ToggleTree)),
    cmd("cmd.show_collections", "ruqoku::ShowCollections", || Box::new(ShowCollections)),
    cmd("cmd.toggle_inspector", "ruqoku::ToggleInspector", || Box::new(ToggleInspector)),
    Entry::Separator,
    cmd("cmd.split_right", "ruqoku::SplitRight", || Box::new(SplitRight)),
    cmd("cmd.split_down", "ruqoku::SplitDown", || Box::new(SplitDown)),
    cmd("cmd.close_pane", "ruqoku::ClosePane", || Box::new(ClosePane)),
    cmd("cmd.toggle_lock_pane", "ruqoku::ToggleLockPane", || Box::new(ToggleLockPane)),
    Entry::Separator,
    cmd("cmd.toggle_focus_mode", "ruqoku::ToggleFocusMode", || Box::new(ToggleFocusMode)),
    Entry::Separator,
    cmd("cmd.zoom_in", "rq_editor::ZoomIn", || Box::new(ed::ZoomIn)),
    cmd("cmd.zoom_out", "rq_editor::ZoomOut", || Box::new(ed::ZoomOut)),
    cmd("cmd.zoom_reset", "rq_editor::ZoomReset", || Box::new(ed::ZoomReset)),
    Entry::Separator,
    toggle_cmd("cmd.toggle_typewriter", "ruqoku::ToggleTypewriterScrolling", || Box::new(ToggleTypewriterScrolling), typewriter_on),
    toggle_cmd("cmd.toggle_invisibles", "ruqoku::ToggleInvisibleCharacters", || Box::new(ToggleInvisibleCharacters), invisibles_on),
    Entry::Separator,
    cmd("cmd.quick_open", "ruqoku::QuickOpen", || Box::new(QuickOpen)),
    cmd("cmd.command_palette", "ruqoku::CommandPalette", || Box::new(CommandPalette)),
];

const DOCUMENT_ITEMS: &[Entry] = &[
    cmd("cmd.take_snapshot", "ruqoku::TakeSnapshot", || Box::new(TakeSnapshot)),
    cmd("cmd.take_snapshot_titled", "ruqoku::TakeSnapshotTitled", || Box::new(TakeSnapshotTitled)),
    cmd("cmd.open_snapshots", "ruqoku::OpenSnapshots", || Box::new(OpenSnapshots)),
    cmd("cmd.next_change", "ruqoku::NextChange", || Box::new(NextChange)),
    cmd("cmd.previous_change", "ruqoku::PreviousChange", || Box::new(PreviousChange)),
    cmd("cmd.other_version", "ruqoku::OtherVersion", || Box::new(OtherVersion)),
    cmd("cmd.toggle_side_by_side", "ruqoku::ToggleSideBySide", || Box::new(ToggleSideBySide)),
    Entry::Separator,
    cmd("cmd.split_at_caret", "ruqoku::SplitAtCaret", || Box::new(SplitAtCaret)),
    cmd("cmd.split_with_title", "ruqoku::SplitWithTitle", || Box::new(SplitWithTitle)),
    cmd("cmd.merge", "ruqoku::Merge", || Box::new(Merge)),
    Entry::Separator,
    cmd("cmd.duplicate", "ruqoku::Duplicate", || Box::new(Duplicate)),
    cmd("cmd.convert_item", "ruqoku::ConvertItem", || Box::new(ConvertItem)),
    cmd("cmd.toggle_lock_document", "ruqoku::ToggleLockDocument", || Box::new(ToggleLockDocument)),
    cmd("cmd.tree_trash", "ruqoku::TreeTrash", || Box::new(TreeTrash)),
];

const PROJECT_ITEMS: &[Entry] = &[
    cmd("cmd.open_project_settings", "ruqoku::OpenProjectSettings", || Box::new(OpenProjectSettings)),
    cmd("cmd.open_targets", "ruqoku::OpenTargets", || Box::new(OpenTargets)),
    cmd("cmd.open_statistics", "ruqoku::OpenStatistics", || Box::new(OpenStatistics)),
    cmd("cmd.open_writing_history", "ruqoku::OpenWritingHistory", || Box::new(OpenWritingHistory)),
    cmd("cmd.reset_session", "ruqoku::ResetSession", || Box::new(ResetSession)),
    cmd("cmd.open_snapshots", "ruqoku::OpenSnapshots", || Box::new(OpenSnapshots)),
    Entry::Separator,
    cmd("cmd.empty_trash", "ruqoku::EmptyTrash", || Box::new(EmptyTrash)),
];

const WINDOW_ITEMS: &[Entry] = &[
    cmd("cmd.focus_pane_left", "ruqoku::FocusPaneLeft", || Box::new(FocusPaneLeft)),
    cmd("cmd.focus_pane_right", "ruqoku::FocusPaneRight", || Box::new(FocusPaneRight)),
    cmd("cmd.focus_pane_up", "ruqoku::FocusPaneUp", || Box::new(FocusPaneUp)),
    cmd("cmd.focus_pane_down", "ruqoku::FocusPaneDown", || Box::new(FocusPaneDown)),
    cmd("cmd.swap_pane_left", "ruqoku::SwapPaneLeft", || Box::new(SwapPaneLeft)),
    cmd("cmd.swap_pane_right", "ruqoku::SwapPaneRight", || Box::new(SwapPaneRight)),
    cmd("cmd.swap_pane_up", "ruqoku::SwapPaneUp", || Box::new(SwapPaneUp)),
    cmd("cmd.swap_pane_down", "ruqoku::SwapPaneDown", || Box::new(SwapPaneDown)),
    Entry::Separator,
    cmd("cmd.go_back", "ruqoku::GoBack", || Box::new(GoBack)),
    cmd("cmd.go_forward", "ruqoku::GoForward", || Box::new(GoForward)),
    cmd("cmd.previous_document", "ruqoku::PreviousDocument", || Box::new(PreviousDocument)),
    cmd("cmd.next_document", "ruqoku::NextDocument", || Box::new(NextDocument)),
];

const HELP_ITEMS: &[Entry] = &[
    cmd("cmd.guide", "ruqoku::UserGuide", || Box::new(UserGuide)),
    cmd("cmd.open_keyboard_shortcuts", "ruqoku::OpenKeyboardShortcuts", || Box::new(OpenKeyboardShortcuts)),
    cmd("cmd.about", "ruqoku::About", || Box::new(About)),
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

/// The projects the native Open Recent menu lists: those of the recent list
/// whose folders existed when it was last set.
struct RecentMenu(Vec<RecentProject>);

impl Global for RecentMenu {}

/// Lists the projects of `recent` that still exist under Open Recent and
/// installs the menus. Call at startup and wherever the recent list is saved,
/// so the other rebuilds don't touch the disk.
pub fn set_recent(recent: &RecentList, cx: &mut App) {
    let shown = recent.projects.iter().filter(|p| RecentList::exists(p)).cloned().collect();
    cx.set_global(RecentMenu(shown));
    install(cx);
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
    let shown = cx.try_global::<RecentMenu>().map_or(&[][..], |r| &r.0);
    let mut out: Vec<MenuItem> =
        shown.iter().map(|p| MenuItem::action(p.title.clone(), OpenRecentProject { path: p.path.clone() })).collect();
    if out.is_empty() {
        out.push(MenuItem::action(cx.t("start.none"), OpenProject).disabled(true));
    }
    out
}

/// The start of every title bar: the seal, then on Windows and Linux the
/// application's menus, File to Help, along the bar. On
/// macOS the system's menu bar holds the menus, so the seal stands alone.
pub fn title_bar_start(window: &mut Window, cx: &mut App) -> Div {
    let seal = div()
        .id("tb-seal")
        .role(Role::Image)
        .aria_label(cx.t("app.name"))
        // In a control's square, so it stands where an icon button's glyph
        // would, over the sidebar's text.
        .flex_none()
        .size(crate::scale::CONTROL)
        .flex()
        .items_center()
        .justify_center()
        .child(crate::widgets::seal(18.0));
    let bar = div().flex_none().flex().items_center().gap_1().child(seal);
    #[cfg(target_os = "macos")]
    {
        let _ = window;
        bar
    }
    #[cfg(not(target_os = "macos"))]
    bar.child(window.use_keyed_state("menu-bar", cx, |_, _| popup::MenuBar::default()))
}

/// The menus along the title bar, where there is no menu bar of the system's.
#[cfg(not(target_os = "macos"))]
mod popup {
    use gpui_kit::base::actions::{SelectLeft, SelectRight};
    use gpui_kit::component::Selectable;
    use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
    use gpui_kit::{
        Anchor, ClickEvent, Context, DismissEvent, Entity, FocusHandle, Focusable, InteractiveElement,
        IntoElement, MouseButton, ParentElement, Render, Role, StatefulInteractiveElement, Styled, Subscription,
        Window, anchored, deferred, div, prelude::FluentBuilder, px,
    };

    use ruqoku_core::recent::RecentList;
    use ruqoku_editor::Translate;

    use super::{Entry, TOP_MENUS};
    use crate::actions::OpenRecentProject;
    use crate::widgets;

    /// Which menu is open, if any. A press on a menu's name opens it and a
    /// press on it again closes it; while one is open, the name under the
    /// pointer, or Left and Right, open the others in its place.
    #[derive(Default)]
    pub(super) struct MenuBar {
        open: Option<(usize, Entity<PopupMenu>)>,
        /// What had the focus before a menu opened: its commands go there,
        /// and the focus goes back there when the menus close.
        action_context: Option<FocusHandle>,
        _dismiss: Option<Subscription>,
    }

    impl MenuBar {
        fn open_index(&self) -> Option<usize> {
            self.open.as_ref().map(|(ix, _)| *ix)
        }

        fn show(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
            if self.open_index() == Some(ix) {
                return;
            }
            if self.open.is_none() {
                self.action_context = window.focused(cx);
            }
            let top = &TOP_MENUS[ix];
            let (items, name) = (top.items, cx.t(top.label_key));
            let context = self.action_context.clone();
            let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
                let menu = match context {
                    Some(handle) => menu.action_context(handle),
                    None => menu,
                };
                build_popup_entries(menu.accessibility_label(name), items, window, cx)
            });
            menu.focus_handle(cx).focus(window, cx);
            // The menu closes itself on Escape, a command or a press outside
            // it; a menu already replaced by another has nothing to close.
            self._dismiss = Some(cx.subscribe_in(&menu, window, |this, menu, _: &DismissEvent, _, cx| {
                if this.open.as_ref().is_some_and(|(_, open)| open == menu) {
                    this.open = None;
                    this.action_context = None;
                    this._dismiss = None;
                    cx.notify();
                }
            }));
            self.open = Some((ix, menu));
            cx.notify();
        }

        fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            self.open = None;
            self._dismiss = None;
            if let Some(handle) = self.action_context.take() {
                handle.focus(window, cx);
            }
            cx.notify();
        }

        fn toggle(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
            if self.open_index() == Some(ix) {
                self.close(window, cx);
            } else {
                self.show(ix, window, cx);
            }
        }

        fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
            let Some(ix) = self.open_index() else { return };
            let n = TOP_MENUS.len() as isize;
            self.show((ix as isize + by).rem_euclid(n) as usize, window, cx);
        }
    }

    impl Render for MenuBar {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let lang = cx.lang();
            let open = self.open_index();
            let mut bar = div()
                .id("menu-bar")
                .role(Role::MenuBar)
                .aria_label(lang.t("menu.app"))
                .flex()
                .items_center()
                // The menus pass the arrows on that open no submenu.
                .on_action(cx.listener(|this, _: &SelectLeft, window, cx| this.step(-1, window, cx)))
                .on_action(cx.listener(|this, _: &SelectRight, window, cx| this.step(1, window, cx)));
            for (ix, top) in TOP_MENUS.iter().enumerate() {
                let name = widgets::tool(("menu-bar-name", ix))
                    .debug_selector(move || format!("menu-bar-name-{ix}"))
                    .label(lang.t(top.label_key))
                    .role(Role::MenuItem)
                    .selected(open == Some(ix))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            // Taken here, so the bar doesn't move the window.
                            window.prevent_default();
                            cx.stop_propagation();
                            this.toggle(ix, window, cx);
                        }),
                    )
                    // A press opened it already; this is Enter or Space.
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        if !matches!(e, ClickEvent::Mouse(_)) {
                            this.toggle(ix, window, cx);
                        }
                    }));
                let menu = self.open.as_ref().filter(|(open, _)| *open == ix).map(|(_, menu)| menu.clone());
                bar = bar.child(
                    div()
                        .id(("menu-bar-menu", ix))
                        .child(name)
                        .on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
                            if *hovered && this.open.is_some() {
                                this.show(ix, window, cx);
                            }
                        }))
                        .when_some(menu, |d, menu| {
                            d.child(deferred(
                                anchored()
                                    .anchor(Anchor::TopLeft)
                                    .snap_to_window_with_margin(px(8.0))
                                    .child(
                                        div()
                                            .debug_selector(move || format!("menu-bar-open-{ix}"))
                                            .occlude()
                                            .mt(px(6.0))
                                            .child(menu),
                                    ),
                            ))
                        }),
                );
            }
            bar
        }
    }

    fn build_popup_entries(
        mut menu: PopupMenu,
        entries: &'static [Entry],
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let lang = cx.lang();
        for entry in entries {
            match entry {
                Entry::Command { label_key, cmd_id, action, checked, .. } => {
                    let mut item = widgets::menu_item(lang.t(label_key), cmd_id, cx).action((action)());
                    if let Some(f) = checked {
                        item = item.checked(f(cx));
                    }
                    menu = menu.item(item);
                }
                Entry::Submenu { label_key, items } => {
                    let items = *items;
                    menu = menu.submenu(lang.t(label_key), window, cx, move |sub, window, cx| {
                        build_popup_entries(sub, items, window, cx)
                    });
                }
                Entry::Recent => {
                    menu = menu.submenu(lang.t("menu.open_recent"), window, cx, |mut sub, _, cx| {
                        let recent = RecentList::load();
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
