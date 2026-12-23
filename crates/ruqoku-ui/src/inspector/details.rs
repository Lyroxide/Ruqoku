//! What is set for the items shown: the synopsis, and the rows of their
//! metadata with the fields each is set in.

use gpui_kit::Pixels;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme, Size};

use super::*;
use crate::cards::label_tone;
use crate::theme::Chrome;

/// The column of the names, in which the longest take two lines.
const NAMES: Pixels = px(92.0);
const ROW: Pixels = px(34.0);
/// A field in a row, lower than one on its own, to keep the rows together.
pub(super) const FIELD: Pixels = px(28.0);
/// A row of the list of keywords.
const KEYWORD_ROW: Pixels = px(30.0);

/// A name and what is set or known under it.
pub(super) fn metadata_row(key: impl Into<ElementId>, name: String, value: AnyElement, c: &Chrome) -> Stateful<Div> {
    div()
        .id(key)
        .role(Role::Group)
        .aria_label(name.clone())
        .flex_none()
        .flex()
        .items_start()
        .gap(px(8.0))
        .min_h(ROW)
        // The name sits level with the value's first line, so a value of
        // several rows (keywords) doesn't pull it down to its middle.
        .child(
            div()
                .w(NAMES)
                .min_h(ROW)
                .flex_none()
                .flex()
                .items_center()
                .ui_small()
                .line_height(px(20.0))
                .text_color(widgets::label_ink(c))
                .child(div().min_w_0().child(name)),
        )
        .child(div().flex_1().min_w_0().min_h(ROW).flex().flex_col().justify_center().child(value))
}

/// Something known about the items rather than set.
fn fact(key: &'static str, name: String, value: String, c: &Chrome) -> Stateful<Div> {
    let shown = div().id("value").role(Role::Label).aria_value(value.clone()).ui_body().child(value);
    metadata_row(key, name, shown.into_any_element(), c)
}

/// A field that opens a menu, with what is chosen in it.
fn chooser(id: SharedString, name: &str, text: String, mark: Option<AnyElement>, cx: &App) -> Button {
    let (c, t) = (chrome(cx), cx.theme());
    widgets::button(id)
        .ghost()
        .w_full()
        .h(FIELD)
        .px(px(9.0))
        .dropdown_caret(true)
        .accessibility_label(format!("{name}: {text}"))
        // The fill and edge of the text inputs above and below it.
        .bg(t.input_background())
        .border_1()
        .border_color(t.input)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap_2()
                .text_color(c.fg)
                .children(mark)
                .child(div().min_w_0().truncate().ui_body().child(text)),
        )
}

fn dot(color: Hsla, c: &Chrome) -> AnyElement {
    div().size(px(8.0)).flex_none().rounded_full().bg(label_tone(color, c)).into_any_element()
}

/// How the items shown stand to a keyword.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Has {
    All,
    Some,
    None,
}

impl Has {
    fn of(having: usize, all: usize) -> Has {
        match having {
            0 => Has::None,
            n if n == all => Has::All,
            _ => Has::Some,
        }
    }
}

fn has_keyword(items: &[Item], keyword: &str) -> Has {
    Has::of(items.iter().filter(|it| it.keywords.iter().any(|k| k == keyword)).count(), items.len())
}

impl Inspector {
    fn add_typed_keyword(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.keyword.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let id = self.project.update(cx, |m, cx| m.keyword_named(&name, cx));
        self.set_meta(MetaChange::AddKeyword(id), cx);
        self.keyword.update(cx, |s, cx| s.set_value("", window, cx));
    }

    pub(super) fn on_keyword_field(
        &mut self,
        _: &Entity<InputState>,
        ev: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev {
            InputEvent::PressEnter { .. } => self.add_typed_keyword(window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        }
    }

    /// The picture of an image item, above its synopsis.
    fn picture(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Option<Div> {
        let p = self.project.read(cx).project();
        let id = self.one().filter(|id| p.item(id).is_some_and(|it| it.kind == ItemKind::Image)).cloned()?;
        let thumb = self.project.update(cx, |m, cx| m.thumb(&id, cx))?;
        let frame =
            div().mt(px(12.0)).h(px(160.0)).flex_none().relative().flex().items_center().justify_center();
        Some(match thumb {
            Thumb::Ready(path) => frame.child(
                img(path)
                    .grayscale(c.eink)
                    .debug_selector(|| "inspector-picture".into())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            ),
            Thumb::Pending => frame.rounded(px(widgets::CONTROL_RADIUS)).bg(c.track),
            Thumb::Failed(_) => frame.child(Icon::new(AssetIcon::ImageOff).large().text_color(c.muted)),
        })
    }

    fn render_synopsis(&mut self, c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let name = cx.t("inspector.synopsis");
        let field = Textarea::new(&self.synopsis)
            .with_size(Size::XSmall)
            .appearance(false)
            .readonly(self.texts_of.is_none())
            .aria_label(name.clone())
            .face(Typeface::Pencil, cx)
            .ui_list()
            .line_height(px(29.0));
        div()
            .flex_none()
            .flex()
            .flex_col()
            .children(self.picture(c, cx))
            .child(section_name(name, c))
            // The field keeps this much of its box on each side to itself.
            .child(div().mx(px(-4.0)).child(field))
            .into_any_element()
    }

    /// The status beside the item's title, to be changed there.
    pub(super) fn status_word(&self, c: &Chrome, cx: &mut Context<Self>) -> Option<AnyElement> {
        let items: Vec<Item> = self.metadata_items(cx).cloned().collect();
        if items.is_empty() {
            return None;
        }
        let m = self.project.read(cx).project().manifest().clone();
        let (text, mark) = self.status_shown(&items, px(16.0), c, cx);
        // Without one it says what could be set here.
        let (text, ink) = match text {
            Some(text) => (text, c.fg),
            None => (m.status_title.clone(), c.muted),
        };
        let word = widgets::tool("insp-status")
            .debug_selector(|| "inspector-pickers".into())
            .flex_none()
            .max_w(px(170.0))
            .text_color(ink)
            .dropdown_caret(true)
            .accessibility_label(format!("{}: {text}", m.status_title))
            .children(mark)
            .child(div().min_w_0().truncate().ui_body().child(text));
        Some(self.status_menu(word, &items, cx).into_any_element())
    }

    /// The status the items share, if they do, with its mark.
    fn status_shown(&self, items: &[Item], size: Pixels, c: &Chrome, cx: &App) -> (Option<String>, Option<AnyElement>) {
        let m = self.project.read(cx).project().manifest();
        match widgets::common_value(items, |it| it.status.clone()) {
            None => (Some(cx.t("meta.mixed")), None),
            Some(None) => (None, None),
            Some(Some(id)) => match m.statuses.iter().position(|s| s.id == id) {
                Some(rank) => (
                    Some(m.statuses[rank].name.clone()),
                    Some(widgets::status_mark(c, rank, m.statuses.len(), size).into_any_element()),
                ),
                None => (None, None),
            },
        }
    }

    fn status_menu(&self, button: Button, items: &[Item], cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let m = self.project.read(cx).project().manifest();
        let statuses: Vec<_> = m.statuses.iter().map(|s| (s.id.clone(), s.name.clone())).collect();
        let now = widgets::common_value(items, |it| it.status.clone());
        let (none, pick) = (cx.t("meta.none"), self.pick(cx));
        button.dropdown_menu(move |menu, _, _| {
            let checked = widgets::MenuCheck::from_shared(now.as_ref());
            widgets::value_menu(menu, &none, &statuses, checked, MetaChange::Status, pick.clone())
        })
    }

    /// Sets something for the items shown, from a menu.
    fn pick(&self, cx: &mut Context<Self>) -> impl Fn(MetaChange, &mut App) + Clone + 'static + use<> {
        let weak = cx.weak_entity();
        move |change, cx| {
            let _ = weak.update(cx, |i, cx| i.set_meta(change, cx));
        }
    }

    fn label_row(&self, items: &[Item], c: &Chrome, cx: &mut Context<Self>) -> Stateful<Div> {
        let m = self.project.read(cx).project().manifest().clone();
        let now = widgets::common_value(items, |it| it.label.clone());
        let none = cx.t("meta.none");
        let (text, mark) = match &now {
            None => (cx.t("meta.mixed"), None),
            Some(label) => match label.as_ref().and_then(|l| m.label(l)) {
                Some(l) => (l.name.clone(), parse_hex(&l.color).map(|color| dot(color, c))),
                None => (none.clone(), None),
            },
        };
        let options: Vec<_> = m
            .labels
            .iter()
            .map(|l| (l.id.clone(), l.name.clone(), parse_hex(&l.color).map(|color| label_tone(color, c))))
            .collect();
        let pick = self.pick(cx);
        let field = chooser("insp-label".into(), &m.label_title, text, mark, cx).dropdown_menu(move |menu, _, _| {
            let pick = pick.clone();
            widgets::choice_menu(
                menu,
                &none,
                &options,
                widgets::MenuCheck::from_shared(now.as_ref()),
                move |label, cx| pick(MetaChange::Label(label), cx),
            )
        });
        metadata_row("row-label", m.label_title.clone(), field.into_any_element(), c)
    }

    fn status_row(&self, items: &[Item], c: &Chrome, cx: &mut Context<Self>) -> Stateful<Div> {
        let title = self.project.read(cx).project().manifest().status_title.clone();
        let (text, mark) = self.status_shown(items, px(16.0), c, cx);
        let text = text.unwrap_or_else(|| cx.t("meta.none"));
        let field = chooser("insp-status-field".into(), &title, text, mark, cx);
        let field = self.status_menu(field, items, cx).into_any_element();
        metadata_row("row-status", title, field, c)
    }

    fn keywords_row(&self, items: &[Item], c: &Chrome, cx: &mut Context<Self>) -> Stateful<Div> {
        let lang = cx.lang();
        let m = self.project.read(cx).project().manifest().clone();
        let common: Vec<String> =
            items[0].keywords.iter().filter(|k| has_keyword(items, k) == Has::All).cloned().collect();
        let some_differ = items.iter().any(|it| it.keywords.iter().any(|k| !common.contains(k)));
        let mut chips = div().flex().flex_wrap().items_center().gap(px(4.0)).py(px(4.0));
        for k in &common {
            let Some(kw) = m.keyword(k) else { continue };
            let color = label_tone(parse_hex(&kw.color).unwrap_or(c.muted), c);
            let id = k.clone();
            chips = chips.child(
                div()
                    .id(SharedString::from(format!("kw-{k}")))
                    .role(Role::Group)
                    .aria_label(kw.name.clone())
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .h(px(25.0))
                    .pl(px(7.0))
                    .pr(px(2.0))
                    .max_w_full()
                    .min_w_0()
                    .rounded(px(widgets::CONTROL_RADIUS))
                    .bg(c.track)
                    .ui_small()
                    .child(widgets::keyword_mark(color, px(8.0)))
                    .child(div().min_w_0().truncate().child(kw.name.clone()))
                    .child(
                        widgets::button(SharedString::from(format!("kw-x-{k}")))
                            .ghost()
                            .with_size(px(16.0))
                            .size(px(20.0))
                            .px_0()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_meta(MetaChange::RemoveKeyword(id.clone()), cx)
                            }))
                            .icon_tip(IconName::Close, lang.t("inspector.remove_keyword")),
                    ),
            );
        }
        if some_differ {
            chips = chips.child(div().ui_small().text_color(c.muted).child(lang.t("meta.mixed")));
        }
        let chips = chips.child(self.keyword_adder(cx));
        metadata_row("row-keywords", lang.t("inspector.keywords"), chips.into_any_element(), c)
    }

    /// The word that opens the list of the book's keywords, with a field that
    /// narrows it and makes new ones.
    fn keyword_adder(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (weak, field) = (cx.weak_entity(), self.keyword.clone());
        let button = widgets::tool("insp-kw-add")
            .debug_selector(|| "insp-kw-add".into())
            .with_size(px(20.0))
            .h(px(25.0))
            .px(px(6.0))
            .icon(IconName::Plus)
            .accessibility_label(cx.t("inspector.add_keyword"))
            .child(div().ui_body().child(cx.t("inspector.add")));
        Popover::new("insp-keywords")
            .appearance(false)
            .trigger(button)
            .on_open_change(move |open: &bool, window, cx| {
                field.update(cx, |s, cx| {
                    s.set_value("", window, cx);
                    if *open {
                        s.focus(window, cx);
                    }
                });
            })
            .content(move |_, _, cx| {
                let list = weak.update(cx, |this, cx| this.keyword_list(cx));
                widgets::lifted(div().p(px(8.0)), &chrome(cx)).children(list.ok())
            })
    }

    fn keyword_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let items: Vec<Item> = self.metadata_items(cx).cloned().collect();
        let keywords = self.project.read(cx).project().manifest().keywords.clone();
        let typed = self.keyword.read(cx).value().trim().to_string();
        let wanted = typed.to_lowercase();
        let row = |id: String, name: String| {
            let selector = id.clone();
            widgets::tool(SharedString::from(id))
                .debug_selector(move || selector)
                .w_full()
                .h(KEYWORD_ROW)
                .px(px(8.0))
                .accessibility_label(name)
        };
        let words = |text: String| div().flex_1().min_w_0().truncate().ui_body().child(text);
        let mut list = div().id("insp-kw-list").flex().flex_col().max_h(px(300.0)).overflow_y_scroll();
        for kw in keywords.iter().filter(|k| k.name.to_lowercase().contains(&wanted)) {
            let has = has_keyword(&items, &kw.id);
            let mark = match has {
                Has::All => Some(Icon::new(IconName::Check).small().text_color(c.accent_text)),
                Has::Some => Some(Icon::new(IconName::Minus).small().text_color(c.muted)),
                Has::None => None,
            };
            let color = label_tone(parse_hex(&kw.color).unwrap_or(c.muted), &c);
            let id = kw.id.clone();
            list = list.child(
                row(format!("kw-s-{}", kw.id), kw.name.clone())
                    .role(Role::MenuItemCheckBox)
                    .toggled(has == Has::All)
                    .child(widgets::keyword_mark(color, px(8.0)))
                    .child(words(kw.name.clone()))
                    .child(div().size(px(18.0)).flex_none().flex().items_center().justify_center().children(mark))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let change = match has {
                            Has::All => MetaChange::RemoveKeyword(id.clone()),
                            Has::Some | Has::None => MetaChange::AddKeyword(id.clone()),
                        };
                        this.set_meta(change, cx);
                    })),
            );
        }
        let new = !typed.is_empty() && !keywords.iter().any(|k| k.name.to_lowercase() == wanted);
        if new {
            let name = lang.t_args("inspector.new_keyword", &[("name", &typed)]);
            list = list.child(
                row("kw-new".into(), name.clone())
                    .icon(IconName::Plus)
                    .child(words(name))
                    .on_click(cx.listener(|this, _, window, cx| this.add_typed_keyword(window, cx))),
            );
        }
        div()
            .w(px(256.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            // Enter in the field makes a keyword and goes no further.
            .on_action(|_: &text_input::Enter, _, _| {})
            .on_key_down(|e: &KeyDownEvent, window, cx| {
                match e.keystroke.key.as_str() {
                    "down" => window.focus_next(cx),
                    "up" => window.focus_prev(cx),
                    _ => return,
                }
                cx.stop_propagation();
            })
            .child(widgets::input(&self.keyword).aria_label(lang.t("inspector.add_keyword")))
            .when(new || !keywords.is_empty(), |d| d.child(list))
            .into_any_element()
    }

    fn custom_row(&self, field: &CustomField, items: &[Item], c: &Chrome, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lang = cx.lang();
        let row = |value: AnyElement| {
            let id = SharedString::from(format!("row-cf-{}", field.id));
            metadata_row(id, field.name.clone(), value, c).into_any_element()
        };
        let input = self.custom_inputs.get(&field.id).map(|r| r.input.clone());
        match &field.kind {
            CustomFieldKind::Text | CustomFieldKind::Number => {
                let Some(input) = input else { return Vec::new() };
                vec![row(Styled::h(widgets::input(&input), FIELD).aria_label(field.name.clone()).into_any_element())]
            }
            CustomFieldKind::Date => {
                let Some(input) = input else { return Vec::new() };
                self.date_rows(field, items, &input, row, c, cx)
            }
            CustomFieldKind::Checkbox => {
                let shared = widgets::common_value(items, |it| {
                    matches!(it.custom_value(field), Some(CustomValue::Checkbox(true)))
                });
                let id = field.id.clone();
                let check = Checkbox::new(SharedString::from(format!("insp-cf-cb-{}", field.id)))
                    .accessibility_label(field.name.clone())
                    .checked(shared == Some(true))
                    .indeterminate(shared.is_none())
                    .when(shared.is_none(), |cb| cb.label(lang.t("meta.mixed")))
                    .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                        let value = Some(CustomValue::Checkbox(*checked));
                        this.set_meta(MetaChange::Custom { field: id.clone(), value }, cx);
                    }));
                vec![row(check.into_any_element())]
            }
            CustomFieldKind::Choice(options) => {
                let shared = widgets::common_value(items, |it| match it.custom_value(field) {
                    Some(CustomValue::Choice(opt)) => Some(opt),
                    _ => None,
                });
                let none = lang.t("meta.none");
                let (color, text) = match &shared {
                    None => (None, lang.t("meta.mixed")),
                    Some(chosen) => match chosen.as_ref().and_then(|id| field.option(id)) {
                        Some(opt) => (opt.color.as_deref().and_then(parse_hex), opt.name.clone()),
                        None => (None, none.clone()),
                    },
                };
                let options: Vec<(String, String, Option<Hsla>)> = options
                    .iter()
                    .map(|o| {
                        let color = o.color.as_deref().and_then(parse_hex);
                        (o.id.clone(), o.name.clone(), color.map(|color| label_tone(color, c)))
                    })
                    .collect();
                let (id, pick) = (field.id.clone(), self.pick(cx));
                let button = SharedString::from(format!("insp-cf-choice-{}", field.id));
                let mark = color.map(|color| dot(color, c));
                let menu = chooser(button, &field.name, text, mark, cx).dropdown_menu(move |menu, _, _| {
                    let (id, pick) = (id.clone(), pick.clone());
                    widgets::choice_menu(
                        menu,
                        &none,
                        &options,
                        widgets::MenuCheck::from_shared(shared.as_ref()),
                        move |chosen, cx| {
                            let value = chosen.map(CustomValue::Choice);
                            pick(MetaChange::Custom { field: id.clone(), value }, cx);
                        },
                    )
                });
                vec![row(menu.into_any_element())]
            }
        }
    }

    /// A date, typed or picked from a calendar that opens under its row.
    fn date_rows(
        &self,
        field: &CustomField,
        items: &[Item],
        input: &Entity<InputState>,
        row: impl Fn(AnyElement) -> AnyElement,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let lang = cx.lang();
        let selected = widgets::common_value(items, |it| match it.custom_value(field) {
            Some(CustomValue::Date(d)) => Some(d),
            _ => None,
        })
        .flatten();
        let month = self.date_picker.as_ref().filter(|(id, _)| *id == field.id).map(|(_, month)| *month);
        let id = field.id.clone();
        let value = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Styled::h(widgets::input(input), FIELD).aria_label(field.name.clone())),
            )
            .child(
                widgets::mini_icon(SharedString::from(format!("insp-cf-date-btn-{}", field.id)))
                    .selected(month.is_some())
                    .toggled(month.is_some())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_date_picker(id.clone(), selected, cx);
                    }))
                    .icon_tip(IconName::Calendar, lang.t("date.pick")),
            );
        let mut rows = vec![row(value.into_any_element())];
        if let Some((year, month)) = month {
            let (shift, pick, clear) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
            let (picked, cleared) = (field.id.clone(), field.id.clone());
            let today = Timestamp::local_day().0;
            let calendar = widgets::date_picker_panel(
                format!("insp-cf-dp-{}", field.id),
                widgets::DatePickerView { year, month, selected, today },
                lang,
                c,
                move |delta, _, cx| {
                    let _ = shift.update(cx, |this, cx| this.shift_date_picker(delta, cx));
                },
                move |day, window, cx| {
                    let _ = pick.update(cx, |this, cx| this.pick_date(&picked, Some(day), window, cx));
                },
                move |window, cx| {
                    let _ = clear.update(cx, |this, cx| this.pick_date(&cleared, None, window, cx));
                },
            );
            rows.push(calendar.flex_none().my(px(4.0)).into_any_element());
        }
        rows
    }

    fn include_row(&self, items: &[Item], c: &Chrome, cx: &mut Context<Self>) -> Stateful<Div> {
        let lang = cx.lang();
        let include = widgets::common_value(items, |it| it.include_in_export);
        let check = Checkbox::new("insp-include")
            .accessibility_label(match include {
                Some(_) => lang.t("inspector.include"),
                None => lang.t("inspector.include_mixed"),
            })
            .checked(include == Some(true))
            .indeterminate(include.is_none())
            .when(include.is_none(), |c| c.label(lang.t("meta.mixed")))
            .on_click(
                cx.listener(|this, checked: &bool, _, cx| this.set_meta(MetaChange::IncludeInExport(*checked), cx)),
            );
        metadata_row("row-include", lang.t("inspector.include"), check.into_any_element(), c)
    }

    /// The target of one document and the most it may have, and by how much
    /// it is over that. How far it has come shows on the band, on its card
    /// and in the outline.
    fn target_rows(&self, it: &Item, own: Option<usize>, c: &Chrome, cx: &App) -> Vec<AnyElement> {
        let lang = cx.lang();
        let row = |key: &'static str, input: &Entity<InputState>, name: String| {
            let filled = !input.read(cx).value().is_empty();
            let field = Styled::h(widgets::input(input), FIELD).aria_label(name.clone());
            // An empty field says that nothing is set, which has no unit.
            let field = if filled {
                field.suffix(div().ui_body().text_color(c.muted).child(lang.t("unit.chars_suffix")))
            } else {
                field
            };
            metadata_row(key, name, field.into_any_element(), c).into_any_element()
        };
        let status = it.target.zip(own).map(|(t, own)| TargetStatus::progress(own, t.chars(), t.max_chars()));
        let mut rows = vec![row("row-target", &self.target_chars, lang.t("inspector.target"))];
        if let Some(TargetStatus::Over { max, .. }) = status {
            rows.push(
                div()
                    .id("row-target-over")
                    .role(Role::Label)
                    .flex_none()
                    .pl(NAMES + px(8.0))
                    .pb_1()
                    .ui_small()
                    .text_color(c.warning)
                    .child(lang.t_args("target.over_limit", &[("max", &lang.format_chars(max))]))
                    .into_any_element(),
            );
        }
        rows.push(row("row-target-max", &self.target_max, lang.t("inspector.target_max")));
        rows
    }

    /// The characters of the items, and with everything in them.
    fn counted(&mut self, ids: &[ItemId], members: &[ItemId], cx: &mut Context<Self>) -> [Option<usize>; 2] {
        let basis = self.project.read(cx).project().manifest().primary_count;
        self.project.update(cx, |model, cx| {
            [ids, members].map(|of| {
                // Every one is asked for, so that those not counted yet will be.
                of.iter().fold(Some(0), |sum, id| {
                    if !model.project().is_document(id) {
                        return sum;
                    }
                    sum.zip(model.counts(id, cx)).map(|(sum, c)| sum + c.primary(basis))
                })
            })
        })
    }

    fn render_metadata(&mut self, items: &[Item], c: &Chrome, cx: &mut Context<Self>) -> Stateful<Div> {
        let lang = cx.lang();
        let ids: Vec<ItemId> = items.iter().map(|it| it.id.clone()).collect();
        let p = self.project.read(cx).project();
        let (members, custom) = (p.members(&ids), p.manifest().custom_fields.clone());
        let [own, all] = self.counted(&ids, &members, cx);
        // The count including descendants says something only when there are some.
        let nested = members.len() > ids.len();
        let count = |n: Option<usize>| n.map(|n| lang.format_chars(n)).unwrap_or_else(|| "—".into());
        let all_have_text = items.iter().all(|it| it.kind.has_text());
        let one = self.one().is_some();
        let created = items[0].created.filter(|_| one);
        let modified = self.modified.as_ref().filter(|(id, _)| Some(id) == self.one()).and_then(|(_, t)| *t);

        let mut rows = div()
            .id("inspector-metadata")
            .debug_selector(|| "inspector-metadata".into())
            .flex_none()
            .flex()
            .flex_col()
            .child(if one {
                section_head(lang.t("inspector.metadata"), c)
            } else {
                section_name(lang.t("inspector.metadata"), c)
            })
            .child(self.label_row(items, c, cx))
            .child(self.status_row(items, c, cx))
            .child(self.keywords_row(items, c, cx));
        for field in &custom {
            rows = rows.children(self.custom_row(field, items, c, cx));
        }
        if all_have_text {
            rows = rows.child(self.include_row(items, c, cx));
            if one {
                rows = rows.children(self.target_rows(&items[0], own, c, cx));
            }
        }
        // A folder with no text of its own shows only what it holds, so a
        // zero never sits beside the count the band shows.
        if items.iter().any(|it| it.kind.has_text()) && !(nested && own == Some(0)) {
            rows = rows.child(fact("row-chars-own", lang.t("inspector.chars_own"), count(own), c));
        }
        if nested {
            rows = rows.child(fact("row-chars-all", lang.t("inspector.chars_all"), count(all), c));
        }
        if let Some(t) = created {
            rows = rows.child(fact("row-created", lang.t("inspector.created"), lang.format_timestamp(t), c));
        }
        if let Some(t) = modified {
            rows = rows.child(fact("row-modified", lang.t("inspector.modified"), lang.format_timestamp(t), c));
        }
        rows
    }

    pub(super) fn render_details(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let p = self.project.read(cx).project();
        if !self.items.iter().any(|id| p.item(id).is_some()) {
            return note(lang.t("inspector.nothing"), &c);
        }
        let items: Vec<Item> = self.metadata_items(cx).cloned().collect();
        let one = self.one().cloned();
        if items.is_empty() && one.is_none() {
            return note(lang.t("inspector.several"), &c);
        }
        let mut body = div()
            .id("inspector-details")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(16.0))
            .pb(px(24.0))
            .flex()
            .flex_col();
        if let Some(id) = &one {
            // `memo_row` counts on these two being the first.
            body = body.child(self.render_synopsis(&c, cx)).children(self.memo_rows(window, cx));
            body = body.children(self.render_names(&c, cx));
            let p = self.project.read(cx).project();
            let holds = p.item(id).is_some_and(|it| matches!(it.kind, ItemKind::Root | ItemKind::Folder));
            if holds && !p.in_trash(id) {
                body = body.children(self.defaults.clone().map(|defaults| {
                    div().flex_none().mt(px(12.0)).pt(px(4.0)).border_t_1().border_color(c.border).child(defaults)
                }));
            }
        }
        if !items.is_empty() {
            body = body.child(self.render_metadata(&items, &c, cx));
        }
        body.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keyword_is_on_all_of_the_items_on_some_or_on_none() {
        assert_eq!(Has::of(2, 2), Has::All);
        assert_eq!(Has::of(1, 2), Has::Some);
        assert_eq!(Has::of(0, 2), Has::None);
    }
}
