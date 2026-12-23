//! The icons an item can take: the drawn ones, and a stamp of one character,
//! out of the item's title or typed.

use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Enter, Escape, InputEvent, InputState};
use gpui_kit::component::{Disableable, Selectable};
use gpui_kit::{
    App, AppContext, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Pixels, Point, Render, Role, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Window, anchored, deferred, div, prelude::*, px,
};

use ruqoku_core::i18n;
use ruqoku_core::project::{ItemId, display_title, stamp_letters, typed_stamp};
use ruqoku_editor::Translate;

use crate::project::ProjectModel;
use crate::theme::chrome;
use crate::widgets::{self, IconButton, ItemIcon, Named};

const COLUMNS: usize = 7;
const CELL: f32 = 36.0;

pub(crate) enum Picked {
    /// The icon's name or the stamp's character, or `None` for the usual one.
    Icon(Option<String>),
    Closed,
}

pub(crate) struct IconPicker {
    heading: String,
    /// The icon all of the items have, when they have the same.
    now: Option<Option<String>>,
    letters: Vec<char>,
    typed: Entity<InputState>,
    at: Point<Pixels>,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
}

impl EventEmitter<Picked> for IconPicker {}

impl Focusable for IconPicker {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl IconPicker {
    pub fn new(
        project: Entity<ProjectModel>,
        items: Vec<ItemId>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let lang = cx.lang();
        let p = project.read(cx).project();
        let first = items.first().and_then(|id| p.item(id));
        let title = first.map(|it| display_title(it, lang)).unwrap_or_default();
        let heading = match items.len() {
            0 | 1 => lang.t_args("tree.icon_of", &[("title", &title)]),
            n => lang.t_args("tree.icon_of_n", &[("n", &i18n::format_int(n))]),
        };
        let now = widgets::common_value(&items, |id| p.item(id).and_then(|it| it.icon.clone()));
        let letters = stamp_letters(&title, COLUMNS);
        let typed = cx.new(|cx| InputState::new(window, cx));
        let subs = vec![
            widgets::placeholder(&typed, "tree.icon_letter", window, cx),
            cx.subscribe(&typed, |_: &mut Self, typed, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) && !typed.read(cx).is_composing() {
                    let stamp = typed_stamp(&typed.read(cx).value());
                    if let Some(c) = stamp {
                        cx.emit(Picked::Icon(Some(c.to_string())));
                    }
                }
            }),
        ];
        typed.update(cx, |s, cx| s.focus(window, cx));
        IconPicker { heading, now, letters, typed, at, focus: cx.focus_handle(), _subs: subs }
    }

    fn cell(&self, icon: ItemIcon, name: String, label: String, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let chosen = matches!(&self.now, Some(Some(now)) if *now == name);
        let id = format!("icon-{name}");
        widgets::bar_icon(SharedString::from(id.clone()))
            .debug_selector(move || id)
            .w(px(43.0))
            .h(px(CELL))
            .selected(chosen)
            .toggled(chosen)
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(Picked::Icon(Some(name.clone())))))
            .icon_tip(icon, label)
    }
}

fn grid() -> Div {
    div().flex().flex_wrap().gap(px(2.0))
}

impl Render for IconPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (lang, c) = (cx.lang(), chrome(cx));
        let drawn: Vec<_> = widgets::ITEM_ICONS
            .iter()
            .map(|(name, glyph, label)| self.cell(ItemIcon::Drawn(*glyph), (*name).to_owned(), lang.t(label), cx))
            .collect();
        let stamps: Vec<_> = self
            .letters
            .clone()
            .into_iter()
            .map(|letter| self.cell(ItemIcon::Stamp(letter), letter.to_string(), letter.to_string(), cx))
            .collect();
        let panel = div()
            .id("icon-picker")
            .debug_selector(|| "icon-picker".into())
            .role(Role::Dialog)
            .aria_label(self.heading.clone())
            .track_focus(&self.focus)
            .occlude()
            .w(px(COLUMNS as f32 * 45.0 - 2.0 + 34.0))
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(Picked::Closed)))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(Picked::Closed)))
            // A field of one line passes Enter on, and the tree under this
            // would open its item.
            .on_action(cx.listener(|_, _: &Enter, _, cx| cx.emit(Picked::Closed)))
            .on_key_down(cx.listener(|_, ev: &KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    cx.stop_propagation();
                    cx.emit(Picked::Closed);
                }
            }))
            .child(widgets::section_label(self.heading.clone(), &c).truncate())
            .child(grid().children(drawn))
            .child(widgets::section_label(lang.t("tree.icon_stamp"), &c).pt_1())
            .when(!stamps.is_empty(), |d| d.child(grid().children(stamps)))
            .child(widgets::input(&self.typed).aria_label(lang.t("tree.icon_letter")))
            .child(
                div().flex().justify_end().child(
                    widgets::button("icon-default")
                        .debug_selector(|| "icon-default".into())
                        .ghost()
                        .disabled(self.now == Some(None))
                        .named(lang.t("tree.icon.default"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(Picked::Icon(None)))),
                ),
            );
        let panel = widgets::lifted(panel, &c);
        deferred(anchored().position(self.at).snap_to_window_with_margin(px(8.0)).child(panel))
            .with_priority(gpui_kit::base::POPUP_PRIORITY)
    }
}
