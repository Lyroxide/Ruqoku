//! The two menus of every pane: what it shows its content as, and what can
//! be done with the pane.

use gpui_kit::component::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{App, ClickEvent, Context, IntoElement, WeakEntity, Window};

use ruqoku_core::collections::Subject;
use ruqoku_core::project::{ItemId, ItemKind};
use ruqoku_core::workspace::ViewKind;
use ruqoku_editor::Translate;

use super::{Pane, PaneContent, PaneEvent};
use crate::actions::{Export, Find, PrintPreview, ToggleFocusMode};
use crate::toolbar::dropdown;
use crate::toolbar::fit::{Part, Rows, Ruler, Turn};
use crate::widgets::{self, act};

/// The views as their menu lists them. The two of the text share a command,
/// which goes from one to the other.
const VIEWS: [(ViewKind, &str, &str); 4] = [
    (ViewKind::Continuous, "pane.view_continuous", "ruqoku::ToggleContinuous"),
    (ViewKind::Editor, "pane.view_editor", "ruqoku::ToggleContinuous"),
    (ViewKind::Cards, "pane.view_cards", "ruqoku::ViewCards"),
    (ViewKind::Outline, "pane.view_outline", "ruqoku::ViewOutline"),
];

/// How a menu makes a row of a label and the command whose keys it shows.
type Row = fn(String, &str, &App) -> PopupMenuItem;

fn tall_row(label: String, command: &str, cx: &App) -> PopupMenuItem {
    dropdown::row(label, Some(command), cx)
}

/// A press that runs `action` in the pane, whichever pane was the active one.
fn run<A: gpui_kit::Action + Clone>(
    pane: &WeakEntity<Pane>,
    action: A,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    act(pane, move |p: &mut Pane, window, cx| {
        p.focus(window, cx);
        cx.emit(PaneEvent::Activated);
        window.dispatch_action(Box::new(action.clone()), cx);
    })
}

impl Pane {
    /// The view by name, opening a menu of all four, or nothing where the
    /// content can only be shown one way. Every view keeps its place in the
    /// menu; one the subject can't show is disabled rather than removed.
    pub(super) fn view_part(&self, ruler: &Ruler, cx: &mut Context<Self>) -> Option<Part> {
        let current = match self.content {
            PaneContent::Viewer { .. } | PaneContent::Empty => return None,
            _ => self.view_kind()?,
        };
        let document = self.document_shown(cx);
        let pane = cx.entity().downgrade();
        let rows = move |menu: PopupMenu, row: Row, cx: &App| {
            VIEWS.into_iter().fold(menu, |menu, (kind, key, command)| {
                let target = document.clone();
                menu.item(
                    row(cx.t(key), command, cx)
                        .checked(kind == current)
                        .disabled(kind == ViewKind::Editor && target.is_none())
                        .on_click(act(&pane, move |p, window, cx| {
                            p.choose_view(kind, target.as_ref(), window, cx);
                        })),
                )
            })
        };
        let name = VIEWS.iter().find(|(kind, ..)| *kind == current).map(|(_, key, _)| cx.t(key))?;
        let (on_bar, title) = (rows.clone(), cx.t("pane.view"));
        let button = dropdown::word("pane-view", name.clone()).accessibility_label(format!("{title}: {name}"));
        let menu = dropdown::menu(button, move |menu, _, cx| on_bar(menu, tall_row, cx));
        Some(Part::new(ruler.drop(&name, false), widgets::tip("pane-view", menu, title.clone())).or_rows(
            Turn::View,
            move |menu, window, cx| {
                let rows = rows.clone();
                menu.submenu(title.clone(), window, cx, move |menu, _, cx| rows(menu, widgets::menu_item, cx))
            },
        ))
    }

    /// The document that the editor would show of what the pane shows.
    fn document_shown(&self, cx: &App) -> Option<ItemId> {
        match &self.content {
            PaneContent::Editor { item, .. } | PaneContent::Compare { item, .. } => Some(item.clone()),
            PaneContent::Continuous { item, .. } => item.clone(),
            PaneContent::Cards { subject: Subject::Items(items), .. }
            | PaneContent::Outline { subject: Subject::Items(items), .. } => {
                let [one] = items.as_slice() else { return None };
                let item = self.project.read(cx).project().item(one)?;
                (item.kind == ItemKind::Text).then(|| one.clone())
            }
            _ => None,
        }
    }

    /// `button` with what can be done with the pane, after `folded`, the
    /// tools that the toolbar had no room for.
    pub(super) fn pane_menu(
        &self,
        button: Button,
        folded: Vec<Rows>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let pane = cx.entity().downgrade();
        let (can_split, can_close, locked) = (self.can_split, self.can_close, self.locked);
        let (detached, on) = (self.detached, self.open_in_other);
        let movable = self.movable() && (can_split || can_close);
        // For the views whose selection can drive another pane.
        let open_other = match &self.content {
            PaneContent::Cards { .. } => Some("cards.open_in_other"),
            PaneContent::Outline { .. } => Some("outline.open_in_other"),
            _ => None,
        };
        let button = button.icon(IconName::Ellipsis).accessibility_label(cx.t("pane.menu"));
        dropdown::menu(button, move |mut menu, window, cx| {
            // Tools that open menus of their own come in the kit's rows, and
            // a menu has rows of one height.
            let row: Row = if folded.is_empty() { tall_row } else { widgets::menu_item };
            for rows in &folded {
                menu = rows(menu, window, cx);
            }
            let emit = |ev: PaneEvent| act(&pane, move |_, _, cx| cx.emit(ev.clone()));
            let selection = open_other.map(|key| {
                row(cx.t(key), "", cx).checked(on).on_click(act(&pane, move |p, window, cx| {
                    p.set_open_in_other(!on, cx);
                    p.focus(window, cx);
                }))
            });
            let menu = menu.separator();
            if detached {
                let menu = match selection {
                    Some(item) => menu.item(item).separator(),
                    None => menu,
                };
                return menu
                    .item(
                        row(cx.t("cmd.return_pane_to_main"), "ruqoku::ReturnPaneToMain", cx)
                            .on_click(emit(PaneEvent::ToggleWindow)),
                    )
                    .item(row(cx.t("cmd.close_window"), "ruqoku::ClosePane", cx).on_click(emit(PaneEvent::Close)))
                    .separator()
                    .item(row(cx.t("cmd.find"), "ruqoku::Find", cx).on_click(run(&pane, Find)));
            }
            let menu = menu
                .item(
                    row(cx.t("pane.split_right"), "ruqoku::SplitRight", cx)
                        .disabled(!can_split)
                        .on_click(emit(PaneEvent::SplitRight)),
                )
                .item(
                    row(cx.t("pane.split_down"), "ruqoku::SplitDown", cx)
                        .disabled(!can_split)
                        .on_click(emit(PaneEvent::SplitDown)),
                )
                .item(row(cx.t("pane.lock"), "ruqoku::ToggleLockPane", cx).checked(locked).on_click(act(
                    &pane,
                    |p, window, cx| {
                        p.set_locked(!p.locked, cx);
                        p.focus(window, cx);
                    },
                )))
                .item(
                    row(cx.t("cmd.move_pane_to_window"), "ruqoku::MovePaneToWindow", cx)
                        .disabled(!movable)
                        .on_click(emit(PaneEvent::ToggleWindow)),
                );
            let menu = match selection {
                Some(item) => menu.item(item),
                None => menu,
            };
            menu.item(
                row(cx.t("pane.close"), "ruqoku::ClosePane", cx)
                    .disabled(!can_close)
                    .on_click(emit(PaneEvent::Close)),
            )
            .separator()
            .item(row(cx.t("cmd.find"), "ruqoku::Find", cx).on_click(run(&pane, Find)))
            .item(row(cx.t("cmd.print_preview"), "ruqoku::PrintPreview", cx).on_click(run(&pane, PrintPreview)))
            .item(
                row(cx.t("cmd.toggle_focus_mode"), "ruqoku::ToggleFocusMode", cx)
                    .on_click(run(&pane, ToggleFocusMode)),
            )
            .item(row(cx.t("cmd.export"), "ruqoku::Export", cx).on_click(run(&pane, Export)))
        })
    }
}
