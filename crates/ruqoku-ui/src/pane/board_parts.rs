//! A board's tools as the toolbar takes them, each with what becomes of it
//! where the toolbar is short of room. What sets how a board looks opens the
//! same menu from its own button and from the … menu.

use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, Icon, IconName, Side};
use gpui_kit::{
    App, AppContext, Bounds, Context, Div, DragMoveEvent, Entity, MouseButton, MouseDownEvent, Pixels, Role, Stateful,
    StatefulInteractiveElement, WeakEntity, Window, canvas, div, prelude::*, px, relative,
};

use ruqoku_core::cards::{
    CARD_WIDTH, CardArrangement, CardAspect, CardField, CardForm, CardSpacing, DEFAULT_CARD_WIDTH, LaneField,
};
use ruqoku_core::i18n::Lang;
use ruqoku_core::outline::OutlineColumn;
use ruqoku_core::project::{CustomFieldKind, Manifest, WritingMode};
use ruqoku_editor::Translate;

use super::{DragCardWidth, Pane, PaneContent, PaneEvent, board_tools};
use crate::cards::CardsView;
use crate::outline::{self, OutlineView};
use crate::scale::{self, TypeScale};
use crate::theme::Chrome;
use crate::toolbar::dropdown;
use crate::toolbar::fit::{Part, Ruler, Turn};
use crate::widgets::{self, IconButton, Named, act};

/// The longest name of a field that the lanes' button shows whole.
const FIELD_NAME: f32 = 140.0;
/// The widths the … menu offers in place of the slider.
const WIDTHS: [f32; 6] = [160.0, 200.0, 240.0, DEFAULT_CARD_WIDTH, 340.0, 400.0];

type Fill = fn(&Entity<Pane>, PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu;

/// `fill` as what builds a menu, which reads the pane as it is when it opens.
fn of(
    pane: &WeakEntity<Pane>,
    fill: Fill,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static + use<> {
    let pane = pane.clone();
    move |menu, window, cx| match pane.upgrade() {
        Some(pane) => fill(&pane, menu.check_side(Side::Right), window, cx),
        None => menu,
    }
}

/// `fill` as a menu of the … menu, under `label`.
fn under(
    label: String,
    pane: &WeakEntity<Pane>,
    fill: Fill,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static + use<> {
    let pane = pane.clone();
    move |menu, window, cx| menu.submenu(label.clone(), window, cx, of(&pane, fill))
}

impl Pane {
    /// The tools of the board the pane shows, in their order on the toolbar.
    pub(super) fn board_parts(&self, ruler: &Ruler, c: &Chrome, cx: &mut Context<Self>) -> Vec<Part> {
        let mut parts = match &self.content {
            PaneContent::Cards { view, .. } => self.cards_parts(view.clone(), ruler, c, cx),
            PaneContent::Outline { view, .. } => self.outline_parts(view.clone(), ruler, cx),
            _ => return Vec::new(),
        };
        let pane = cx.entity().downgrade();
        parts.push(Part::new(scale::CONTROL.as_f32(), self.board_filter_button(cx)).or_rows(
            Turn::Tool,
            move |menu, _, cx| {
                let open = pane.upgrade().is_some_and(|p| p.read(cx).board_filter.is_some());
                menu.item(
                    widgets::menu_item(cx.t("board.filter"), "ruqoku::Find", cx)
                        .checked(open)
                        .on_click(act(&pane, toggle_filter)),
                )
            },
        ));
        parts
    }

    fn cards_parts(&self, view: Entity<CardsView>, ruler: &Ruler, c: &Chrome, cx: &mut Context<Self>) -> Vec<Part> {
        let lang = cx.lang();
        let pane = cx.entity().downgrade();
        let control = scale::CONTROL.as_f32();
        let mut parts = Vec::new();

        if view.read(cx).is_single_container() {
            let label = lang.t("cards.new_card");
            let button = || {
                let view = view.clone();
                widgets::button("cards-new")
                    .debug_selector(|| "cards-new".into())
                    .primary()
                    .on_click(move |_, window, cx| view.update(cx, |v, cx| v.new_card(window, cx)))
            };
            parts.push(
                Part::new(ruler.button(&label, true), button().icon(IconName::Plus).named(label.clone())).or(
                    Turn::Word,
                    control,
                    button().icon_tip(IconName::Plus, label),
                ),
            );
        }

        let arrangement = self.cards_board.arrangement;
        let icon = match arrangement {
            CardArrangement::Grid => AssetIcon::Grid2x2,
            CardArrangement::Lanes => AssetIcon::Columns3,
            CardArrangement::Freeform => AssetIcon::LayoutFreeform,
        };
        let name = lang.t(arrangement.key());
        let spoken = field_value(lang, &lang.t("cards.arrangement_short"), &name);
        let options = dropdown::word("cards-options", name.clone()).icon(icon).accessibility_label(spoken);
        parts.push(
            Part::new(
                ruler.drop(&name, true),
                widgets::tip(
                    "cards-options",
                    dropdown::menu(options, of(&pane, options_menu)),
                    lang.t("cards.options"),
                ),
            )
            .or_rows(Turn::Tool, under(lang.t("cards.options"), &pane, options_menu)),
        );

        match arrangement {
            CardArrangement::Grid => {}
            CardArrangement::Lanes => {
                let manifest = self.project.read(cx).project().manifest();
                let field = self.cards_board.lanes.sanitized(manifest).field;
                let title = field_title(&field, manifest, lang);
                let short = lang.t("cards.lane_field_short");
                let spoken = field_value(lang, &lang.t("cards.lane_field"), &title);
                let by = field_value(lang, &short, "");
                let width = ruler.word(&by) + ruler.word(&title).min(FIELD_NAME) + ruler.drop("", false);
                let button = widgets::tool("cards-lane-field")
                    .debug_selector(|| "cards-lane-field".into())
                    .px(px(dropdown::INSET))
                    .accessibility_label(spoken.clone())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .ui_body()
                            .child(div().flex_none().text_color(c.muted).child(by))
                            .child(div().max_w(px(FIELD_NAME)).truncate().child(title)),
                    )
                    .dropdown_caret(true);
                parts.push(
                    Part::new(
                        width,
                        widgets::tip("cards-lane-field", dropdown::menu(button, of(&pane, lane_menu)), spoken.clone()),
                    )
                    .or_rows(Turn::Rare, under(spoken, &pane, lane_menu)),
                );
                if field == LaneField::Keywords {
                    let label = lang.t("cards.lane_keywords");
                    let button = dropdown::word("cards-lane-keywords", label.clone());
                    parts.push(
                        Part::new(ruler.drop(&label, false), dropdown::menu(button, of(&pane, keywords_menu)))
                            .or_rows(Turn::Rare, under(label, &pane, keywords_menu)),
                    );
                }
            }
            CardArrangement::Freeform => {
                let cards = view.read(cx);
                let can_tidy = !cards.cards().is_empty() && cards.filter_counts().is_none();
                let can_apply = cards.can_apply_order(cx);
                let (tidy, apply) = (lang.t("cards.tidy"), lang.t("cards.apply_order"));
                let (v_tidy, v_row) = (view.clone(), view.clone());
                parts.push(
                    Part::new(
                        ruler.button(&tidy, false),
                        widgets::tool("cards-tidy")
                            .debug_selector(|| "cards-tidy".into())
                            .named(tidy.clone())
                            .disabled(!can_tidy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                v_tidy.update(cx, |v, cx| v.tidy_freeform(cx));
                                this.focus(window, cx);
                            })),
                    )
                    .or_rows(Turn::Rare, move |menu, _, _| {
                        let view = v_row.clone();
                        menu.item(
                            PopupMenuItem::new(tidy.clone())
                                .disabled(!can_tidy)
                                .on_click(move |_, _, cx| view.update(cx, |v, cx| v.tidy_freeform(cx))),
                        )
                    }),
                );
                let (v_apply, v_row) = (view.clone(), view.clone());
                parts.push(
                    Part::new(
                        ruler.button(&apply, false),
                        widgets::tool("cards-apply-order")
                            .debug_selector(|| "cards-apply-order".into())
                            .named(apply.clone())
                            .disabled(!can_apply)
                            .on_click(move |_, window, cx| {
                                v_apply.update(cx, |v, cx| v.open_apply_order_preview(window, cx));
                            }),
                    )
                    .or_rows(Turn::Rare, move |menu, _, _| {
                        let view = v_row.clone();
                        menu.item(
                            PopupMenuItem::new(apply.clone()).disabled(!can_apply).on_click(move |_, window, cx| {
                                view.update(cx, |v, cx| v.open_apply_order_preview(window, cx));
                            }),
                        )
                    }),
                );
                let v_fit = view.clone();
                let zoom = div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(board_tools::zoom(view.clone(), c, cx))
                    .child(
                        widgets::bar_icon("cards-zoom-fit")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                v_fit.update(cx, |v, cx| v.fit_freeform(cx));
                                this.focus(window, cx);
                            }))
                            .icon_tip(AssetIcon::Maximize, lang.t("cards.zoom_fit")),
                    );
                parts.push(Part::new(ZOOM, zoom).or_rows(Turn::Adjust, move |menu, _, cx| zoom_rows(&view, menu, cx)));
            }
        }

        let label = lang.t("cards.width_short");
        let slider = div()
            .flex_none()
            .flex()
            .items_center()
            .gap_3()
            .px_1p5()
            .child(div().ui_body().text_color(c.muted).child(label.clone()))
            .child(self.width_slider(c, cx));
        parts.push(
            Part::new(ruler.word(&label) + 12.0 + SLIDER + 12.0, slider)
                .or_rows(Turn::Adjust, under(lang.t("cards.width"), &pane, width_menu)),
        );
        parts
    }

    fn width_slider(&self, c: &Chrome, cx: &mut Context<Self>) -> Stateful<Div> {
        let lang = cx.lang();
        let layout = self.cards_layout.clamped();
        let (min_w, max_w) = CARD_WIDTH;
        let frac = ((layout.width - min_w) / (max_w - min_w)).clamp(0.0, 1.0);
        let sb = self.slider_bounds.clone();
        let sb_click = self.slider_bounds.clone();
        let width_label = lang.t("cards.width");
        let width_value = format!("{}px", layout.width.round() as i32);
        let tip = format!("{width_label}: {width_value}");
        let slider_probe = canvas(move |bounds, _, _| sb.set(bounds), |_, _, _, _| {}).absolute().inset_0();
        let width_from_x = move |x: Pixels, bounds: Bounds<Pixels>| {
            let f = ((x - bounds.left()).as_f32() / bounds.size.width.as_f32().max(1.0)).clamp(0.0, 1.0);
            (min_w + f * (max_w - min_w)).round()
        };
        // In the ink the other tools are in: the accent is for what is
        // chosen, and a width is a setting, not a choice.
        div()
            .id("cards-width-slider")
            .debug_selector(|| "cards-width-slider".into())
            .role(Role::Slider)
            .aria_label(width_label)
            .aria_value(width_value)
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), cx).build(window, cx))
            .relative()
            .w(px(SLIDER))
            .h(scale::CONTROL)
            .flex()
            .items_center()
            .cursor_pointer()
            .child(slider_probe)
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(4.0))
                    .rounded_full()
                    .bg(c.track)
                    .child(div().h_full().rounded_full().bg(c.fg.opacity(0.6)).w(relative(frac))),
            )
            .child(
                div()
                    .absolute()
                    .left(relative(frac))
                    .ml(px(-6.0))
                    .size(px(12.0))
                    .rounded_full()
                    .bg(c.thumb)
                    .border_1()
                    .border_color(c.field_edge),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let bounds = sb_click.get();
                    if bounds.size.width.as_f32() > 0.0 {
                        let w = width_from_x(ev.position.x, bounds);
                        this.update_cards_layout(|l| l.width = w, cx);
                    }
                }),
            )
            .on_drag(DragCardWidth(cx.entity_id()), |d, _, _, cx| cx.new(|_| d.clone()))
            .on_drag_move(cx.listener(move |this, ev: &DragMoveEvent<DragCardWidth>, _, cx| {
                if ev.drag(cx).0 != cx.entity_id() {
                    return;
                }
                let w = width_from_x(ev.event.position.x, ev.bounds);
                this.update_cards_layout(|l| l.width = w, cx);
            }))
    }

    fn outline_parts(&self, view: Entity<OutlineView>, ruler: &Ruler, cx: &mut Context<Self>) -> Vec<Part> {
        let lang = cx.lang();
        let pane = cx.entity().downgrade();
        let filtering = view.read(cx).filter_counts().is_some();
        let mut parts = Vec::new();
        if self.collection().is_none() {
            for (id, icon, key, expand) in [
                ("outline-expand-all", AssetIcon::ListChevronsUpDown, "outline.expand_all", true),
                ("outline-collapse-all", AssetIcon::ListChevronsDownUp, "outline.collapse_all", false),
            ] {
                let (label, on_bar, in_menu) = (lang.t(key), view.clone(), view.clone());
                let button = widgets::bar_icon(id)
                    .disabled(filtering)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        fold_all(&on_bar, expand, cx);
                        this.focus(window, cx);
                    }))
                    .icon_tip(icon, label.clone());
                parts.push(Part::new(scale::CONTROL.as_f32(), button).or_rows(Turn::Rare, move |menu, _, _| {
                    let view = in_menu.clone();
                    menu.item(
                        PopupMenuItem::new(label.clone())
                            .disabled(filtering)
                            .on_click(move |_, _, cx| fold_all(&view, expand, cx)),
                    )
                }));
            }
        }
        let label = lang.t("outline.columns");
        let button = dropdown::word("outline-columns", label.clone()).icon(AssetIcon::Columns3);
        parts.push(
            Part::new(ruler.drop(&label, true), dropdown::menu(button, of(&pane, columns_menu)))
                .or_rows(Turn::Tool, under(label, &pane, columns_menu)),
        );
        parts
    }
}

/// The width slider's track.
const SLIDER: f32 = 84.0;
/// The zoom's steps with the percentage between them, and the button that
/// shows the whole board.
const ZOOM: f32 = 28.0 + 48.0 + 28.0 + 4.0 + 2.0 + 32.0;

fn toggle_filter(pane: &mut Pane, window: &mut Window, cx: &mut Context<Pane>) {
    if pane.board_filter.take().is_none() {
        return pane.open_board_filter(window, cx);
    }
    pane.apply_board_filter(cx);
    pane.focus(window, cx);
    cx.notify();
}

fn field_value(lang: Lang, field: &str, value: &str) -> String {
    lang.t_args("cards.field_value", &[("field", field), ("value", value)])
}

fn field_title(field: &LaneField, manifest: &Manifest, lang: Lang) -> String {
    match field {
        LaneField::Label => outline::column_title(&OutlineColumn::Label, manifest, lang),
        LaneField::Status => outline::column_title(&OutlineColumn::Status, manifest, lang),
        LaneField::Keywords => lang.t("field.keywords"),
        LaneField::Custom { id } => manifest.custom_field(id).map(|field| field.name.clone()).unwrap_or_default(),
    }
}

fn fold_all(view: &Entity<OutlineView>, expand: bool, cx: &mut App) {
    view.update(cx, |v, cx| if expand { v.expand_all(cx) } else { v.collapse_all(cx) });
}

/// How the cards lie and what they show.
fn options_menu(
    pane: &Entity<Pane>,
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let lang = cx.lang();
    let weak = pane.downgrade();
    let now = pane.read(cx).cards_board.arrangement;
    let menu = CardArrangement::ALL.into_iter().fold(menu, |menu, arrangement| {
        let icon = match arrangement {
            CardArrangement::Grid => AssetIcon::Grid2x2,
            CardArrangement::Lanes => AssetIcon::Columns3,
            CardArrangement::Freeform => AssetIcon::LayoutFreeform,
        };
        menu.item(
            PopupMenuItem::new(lang.t(arrangement.key()))
                .icon(Icon::from(icon))
                .checked(now == arrangement)
                .on_click(act(&weak, move |p, _, cx| p.set_cards_arrangement(arrangement, cx))),
        )
    });
    menu.separator()
        .submenu(lang.t(form(pane, cx).aspect_key()), window, cx, of(&weak, aspect_menu))
        .submenu(lang.t("cards.spacing"), window, cx, of(&weak, spacing_menu))
        .submenu(lang.t("cards.fields"), window, cx, of(&weak, fields_menu))
}

/// How the cards of `pane` are drawn: slips where the book reads down.
fn form(pane: &Entity<Pane>, cx: &App) -> CardForm {
    let p = pane.read(cx);
    CardForm::of(p.cards_board.arrangement, p.project.read(cx).binding() == WritingMode::Vertical)
}

fn aspect_menu(pane: &Entity<Pane>, menu: PopupMenu, _: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let now = pane.read(cx).cards_layout.aspect;
    let (lang, slips) = (cx.lang(), form(pane, cx).is_slip());
    let weak = pane.downgrade();
    CardAspect::ALL.into_iter().fold(menu, |menu, aspect| {
        menu.item(
            PopupMenuItem::new(if slips { lang.t(aspect.slip_key()) } else { aspect.label().into() })
                .checked(now == aspect)
                .on_click(act(&weak, move |p, _, cx| p.update_cards_layout(|l| l.aspect = aspect, cx))),
        )
    })
}

fn spacing_menu(pane: &Entity<Pane>, menu: PopupMenu, _: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let now = pane.read(cx).cards_layout.spacing;
    let weak = pane.downgrade();
    CardSpacing::ALL.into_iter().fold(menu, |menu, spacing| {
        menu.item(
            PopupMenuItem::new(cx.t(spacing.key()))
                .checked(now == spacing)
                .on_click(act(&weak, move |p, _, cx| p.update_cards_layout(|l| l.spacing = spacing, cx))),
        )
    })
}

fn width_menu(pane: &Entity<Pane>, menu: PopupMenu, _: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let now = pane.read(cx).cards_layout.clamped().width.round();
    let weak = pane.downgrade();
    WIDTHS.into_iter().fold(menu, |menu, width| {
        menu.item(
            PopupMenuItem::new(format!("{width} px"))
                .checked(now == width)
                .on_click(act(&weak, move |p, _, cx| p.update_cards_layout(|l| l.width = width, cx))),
        )
    })
}

fn fields_menu(pane: &Entity<Pane>, menu: PopupMenu, _: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let lang = cx.lang();
    let weak = pane.downgrade();
    let p = pane.read(cx);
    let m = p.project.read(cx).project().manifest();
    let item = |field: CardField, label: String| {
        PopupMenuItem::new(label)
            .checked(p.card_face.shows(&field))
            .on_click(act(&weak, move |_, _, cx| cx.emit(PaneEvent::ToggleCardField(field.clone()))))
    };
    let mut menu = menu
        .item(item(CardField::Label, outline::column_title(&OutlineColumn::Label, m, lang)))
        .item(item(CardField::Keywords, lang.t("field.keywords")))
        .item(item(CardField::Status, outline::column_title(&OutlineColumn::Status, m, lang)))
        .item(item(CardField::Count, lang.t("inspector.chars_own")));
    if !m.custom_fields.is_empty() {
        menu = menu.separator();
        for field in &m.custom_fields {
            menu = menu.item(item(CardField::Custom(field.id.clone()), field.name.clone()));
        }
    }
    menu.scrollable(true)
}

/// What the lanes stand for.
fn lane_menu(pane: &Entity<Pane>, menu: PopupMenu, _: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let lang = cx.lang();
    let weak = pane.downgrade();
    let p = pane.read(cx);
    let manifest = p.project.read(cx).project().manifest();
    let now = p.cards_board.lanes.sanitized(manifest).field;
    let every: Vec<String> = manifest.keywords.iter().map(|k| k.id.clone()).collect();
    let item = |field: LaneField| {
        let every = every.clone();
        PopupMenuItem::new(field_title(&field, manifest, lang)).checked(now == field).on_click(act(
            &weak,
            move |p, _, cx| {
                p.update_cards_lanes(
                    |l| {
                        l.field = field.clone();
                        // Lanes of keywords start with all of them.
                        if field == LaneField::Keywords && l.keywords.is_empty() {
                            l.keywords = every.clone();
                        }
                    },
                    cx,
                );
            },
        ))
    };
    let mut menu = menu.item(item(LaneField::Label)).item(item(LaneField::Status)).item(item(LaneField::Keywords));
    let choices = manifest.custom_fields.iter().filter(|cf| matches!(cf.kind, CustomFieldKind::Choice(_)));
    for (i, field) in choices.enumerate() {
        if i == 0 {
            menu = menu.separator();
        }
        menu = menu.item(item(LaneField::Custom { id: field.id.clone() }));
    }
    menu
}

fn keywords_menu(pane: &Entity<Pane>, menu: PopupMenu, _: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let weak = pane.downgrade();
    let p = pane.read(cx);
    let manifest = p.project.read(cx).project().manifest();
    if manifest.keywords.is_empty() {
        return menu.item(PopupMenuItem::new(cx.t("cards.no_keywords")).disabled(true));
    }
    let shown = p.cards_board.lanes.sanitized(manifest).keywords;
    manifest.keywords.iter().fold(menu, |menu, keyword| {
        let id = keyword.id.clone();
        menu.item(PopupMenuItem::new(keyword.name.clone()).checked(shown.contains(&id)).on_click(act(
            &weak,
            move |p, _, cx| {
                p.update_cards_lanes(
                    |l| match l.keywords.iter().position(|k| *k == id) {
                        Some(at) => {
                            l.keywords.remove(at);
                        }
                        None => l.keywords.push(id.clone()),
                    },
                    cx,
                );
            },
        )))
    })
}

fn zoom_rows(view: &Entity<CardsView>, menu: PopupMenu, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let percent = (view.read(cx).freeform_zoom() * 100.0).round() as i32;
    let step = |label: String, by: Option<f32>| {
        let view = view.clone();
        PopupMenuItem::new(label).on_click(move |_, _, cx| {
            view.update(cx, |v, cx| match by {
                Some(factor) => v.zoom_freeform(factor, cx),
                None => v.reset_freeform_zoom(cx),
            })
        })
    };
    let fit = view.clone();
    menu.item(step(cx.t("cards.zoom_in"), Some(1.25)))
        .item(step(cx.t("cards.zoom_out"), Some(1.0 / 1.25)))
        .item(step(format!("{} ({percent}%)", cx.t("cards.zoom_reset")), None))
        .item(PopupMenuItem::new(cx.t("cards.zoom_fit")).on_click(move |_, _, cx| {
            fit.update(cx, |v, cx| v.fit_freeform(cx));
        }))
}

/// The columns of the outline, and what stands under a title there.
fn columns_menu(pane: &Entity<Pane>, menu: PopupMenu, _: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let lang = cx.lang();
    let weak = pane.downgrade();
    let p = pane.read(cx);
    let manifest = p.project.read(cx).project().manifest();
    let config = p.outline_config.sanitized_for(&manifest.custom_fields);
    let (custom, own): (Vec<_>, Vec<_>) = config
        .columns
        .iter()
        .filter(|spec| !spec.column.is_required())
        .partition(|spec| spec.column.custom_id().is_some());
    let mut menu = menu;
    for group in [own, custom] {
        for spec in group {
            let column = spec.column.clone();
            menu = menu.item(
                PopupMenuItem::new(outline::column_title(&column, manifest, lang)).checked(spec.visible).on_click(act(
                    &weak,
                    move |p, _, cx| p.update_outline_config(|config| config.toggle_column(column.clone()), cx),
                )),
            );
        }
        menu = menu.separator();
    }
    let synopsis = config.show_synopsis;
    menu.item(PopupMenuItem::new(lang.t("outline.show_synopsis")).checked(synopsis).on_click(act(
        &weak,
        move |p, _, cx| p.update_outline_config(|config| config.set_show_synopsis(!synopsis), cx),
    )))
    .separator()
    .item(
        PopupMenuItem::new(lang.t("outline.reset_columns"))
            .on_click(act(&weak, |p, _, cx| p.update_outline_config(|config| config.reset(), cx))),
    )
    .scrollable(true)
}
