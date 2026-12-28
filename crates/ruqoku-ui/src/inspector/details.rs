use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme, Size};
use gpui_kit::{Hsla, Pixels};

use super::*;
use crate::theme::Chrome;
use crate::toolbar::fit::Ruler;

const NAME_COLUMN_WIDTH: Pixels = px(92.0);
const ROW: Pixels = px(34.0);
pub(super) const FIELD: Pixels = px(28.0);
const KEYWORD_ROW: Pixels = px(30.0);

pub(super) fn metadata_row(key: impl Into<ElementId>, name: String, value: AnyElement, c: &Chrome) -> Stateful<Div> {
    sized_row(key, name, value, px(0.0), c)
}

fn sized_row(key: impl Into<ElementId>, name: String, value: AnyElement, room: Pixels, c: &Chrome) -> Stateful<Div> {
    div()
        .id(key)
        .role(Role::Group)
        .aria_label(name.clone())
        .flex_none()
        .flex()
        .items_start()
        .flex_wrap()
        .gap_x(px(8.0))
        .min_h(ROW)
        .child(
            div()
                .w(NAME_COLUMN_WIDTH)
                .min_h(ROW)
                .flex_none()
                .flex()
                .items_center()
                .ui_small()
                .line_height(px(20.0))
                .text_color(c.muted)
                .child(div().min_w_0().child(name)),
        )
        .child(div().flex_1().flex_basis(room).min_w_0().min_h(ROW).flex().flex_col().justify_center().child(value))
}

fn fact(key: &'static str, name: String, value: String, c: &Chrome) -> Stateful<Div> {
    let shown = div().id("value").role(Role::Label).aria_value(value.clone()).ui_body().child(value);
    metadata_row(key, name, shown.into_any_element(), c)
}

fn chooser(id: SharedString, name: &str, text: String, mark: Option<AnyElement>, cx: &App) -> Button {
    let (c, t) = (chrome(cx), cx.theme());
    widgets::button(id)
        .ghost()
        .w_full()
        .h(FIELD)
        .px(px(9.0))
        .dropdown_caret(true)
        .accessibility_label(format!("{name}: {text}"))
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
    div().size(px(8.0)).flex_none().rounded_full().bg(c.label(color)).into_any_element()
}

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

fn has_keyword(items: &[&Item], keyword: &str) -> Has {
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

    pub(super) fn status_word(&self, c: &Chrome, cx: &Context<Self>) -> Option<AnyElement> {
        let items: Vec<_> = self.metadata_items(cx).collect();
        if items.is_empty() {
            return None;
        }
        let m = self.project.read(cx).project().manifest();
        let (text, mark) = self.status_shown(&items, px(16.0), c, cx);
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
        Some(self.choice(word, widgets::ChoiceField::Status, cx))
    }

    fn status_shown(
        &self,
        items: &[&Item],
        size: Pixels,
        c: &Chrome,
        cx: &App,
    ) -> (Option<String>, Option<AnyElement>) {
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

    fn choice(&self, button: Button, field: widgets::ChoiceField, cx: &Context<Self>) -> AnyElement {
        let weak = cx.weak_entity();
        button
            .dropdown_menu(move |menu, _, cx| {
                let Some(view) = weak.upgrade() else { return menu };
                let inspector = view.read(cx);
                let targets = inspector.metadata_ids(cx);
                let weak = weak.clone();
                field.menu(
                    menu,
                    inspector.project.read(cx).project(),
                    &targets,
                    move |change, cx| {
                        let _ = weak.update(cx, |i, cx| i.set_meta(change, cx));
                    },
                    cx,
                )
            })
            .into_any_element()
    }

    fn label_row(&self, items: &[&Item], c: &Chrome, cx: &Context<Self>) -> Stateful<Div> {
        let m = self.project.read(cx).project().manifest();
        let now = widgets::common_value(items, |it| it.label.clone());
        let none = cx.t("meta.none");
        let (text, mark) = match &now {
            None => (cx.t("meta.mixed"), None),
            Some(label) => match label.as_ref().and_then(|l| m.label(l)) {
                Some(l) => (l.name.clone(), parse_hex(&l.color).map(|color| dot(color, c))),
                None => (none, None),
            },
        };
        let button = chooser("insp-label".into(), &m.label_title, text, mark, cx);
        let field = self.choice(button, widgets::ChoiceField::Label, cx);
        metadata_row("row-label", m.label_title.clone(), field, c)
    }

    fn status_row(&self, items: &[&Item], c: &Chrome, cx: &Context<Self>) -> Stateful<Div> {
        let title = self.project.read(cx).project().manifest().status_title.clone();
        let (text, mark) = self.status_shown(items, px(16.0), c, cx);
        let text = text.unwrap_or_else(|| cx.t("meta.none"));
        let field = chooser("insp-status-field".into(), &title, text, mark, cx);
        let field = self.choice(field, widgets::ChoiceField::Status, cx);
        metadata_row("row-status", title, field, c)
    }

    fn keywords_row(&self, items: &[&Item], c: &Chrome, cx: &Context<Self>) -> Stateful<Div> {
        let lang = cx.lang();
        let m = self.project.read(cx).project().manifest();
        let common: Vec<String> =
            items[0].keywords.iter().filter(|k| has_keyword(items, k) == Has::All).cloned().collect();
        let some_differ = items.iter().any(|it| it.keywords.iter().any(|k| !common.contains(k)));
        let mut chips = div().flex().flex_wrap().items_center().gap(px(4.0)).py(px(4.0));
        for k in &common {
            let Some(kw) = m.keyword(k) else { continue };
            let color = c.label(parse_hex(&kw.color).unwrap_or(c.muted));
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
        metadata_row("row-keywords", lang.t("field.keywords"), chips.into_any_element(), c)
    }

    fn keyword_adder(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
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

    fn keyword_list(&self, cx: &Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let c = chrome(cx);
        let items: Vec<_> = self.metadata_items(cx).collect();
        let keywords = &self.project.read(cx).project().manifest().keywords;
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
            let color = c.label(parse_hex(&kw.color).unwrap_or(c.muted));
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
            .on_action(widgets::keep_enter_in_field)
            .on_key_down(widgets::arrows_move_focus)
            .child(widgets::input(&self.keyword).aria_label(lang.t("inspector.add_keyword")))
            .when(new || !keywords.is_empty(), |d| d.child(list))
            .into_any_element()
    }

    fn custom_row(
        &self,
        field: &CustomField,
        items: &[&Item],
        c: &Chrome,
        ruler: &Ruler,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let lang = cx.lang();
        let state = self.custom_inputs.get(&field.id);
        let row = |value: AnyElement| {
            let id = SharedString::from(format!("row-cf-{}", field.id));
            let number = state.filter(|r| r.field_type == CustomFieldType::Number);
            let room = number.map_or(0.0, |r| ruler.word(&r.initial) + 24.0);
            sized_row(id, field.name.clone(), value, px(room), c).into_any_element()
        };
        let input = state.map(|r| r.input.clone());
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
            CustomFieldKind::Choice(_) => {
                let shared = widgets::common_value(items, |it| match it.custom_value(field) {
                    Some(CustomValue::Choice(opt)) => Some(opt),
                    _ => None,
                });
                let none = lang.t("meta.none");
                let (color, text) = match &shared {
                    None => (None, lang.t("meta.mixed")),
                    Some(chosen) => match chosen.as_ref().and_then(|id| field.option(id)) {
                        Some(opt) => (opt.color.as_deref().and_then(parse_hex), opt.name.clone()),
                        None => (None, none),
                    },
                };
                let button = SharedString::from(format!("insp-cf-choice-{}", field.id));
                let mark = color.map(|color| dot(color, c));
                let button = chooser(button, &field.name, text, mark, cx);
                vec![row(self.choice(button, widgets::ChoiceField::Custom(field.id.clone()), cx))]
            }
        }
    }

    fn date_rows(
        &self,
        field: &CustomField,
        items: &[&Item],
        input: &Entity<InputState>,
        row: impl Fn(AnyElement) -> AnyElement,
        c: &Chrome,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let lang = cx.lang();
        let selected = widgets::common_value(items, |it| match it.custom_value(field) {
            Some(CustomValue::Date(d)) => Some(d),
            _ => None,
        })
        .flatten();
        let month = self.date_picker.as_ref().filter(|(id, _)| *id == field.id).map(|(_, month)| *month);
        let id = field.id.clone();
        let button = SharedString::from(format!("insp-cf-date-btn-{}", field.id));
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
                widgets::pressed(widgets::mini_icon(button), month.is_some(), cx)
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

    fn include_row(&self, items: &[&Item], c: &Chrome, cx: &Context<Self>) -> Stateful<Div> {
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

    fn target_rows(&self, it: &Item, own: Option<usize>, c: &Chrome, ruler: &Ruler, cx: &App) -> Vec<AnyElement> {
        let lang = cx.lang();
        let unit = lang.t("unit.chars_suffix");
        let row = |key: &'static str, input: &Entity<InputState>, name: String, stored: &str| {
            let field = Styled::h(widgets::input(input), FIELD).aria_label(name.clone());
            let field = if input.read(cx).value().is_empty() {
                field
            } else {
                field.suffix(div().ui_body().text_color(c.muted).child(unit.clone()))
            };
            let room = px(ruler.word(stored) + ruler.word(&unit) + 28.0);
            sized_row(key, name, field.into_any_element(), room, c)
                .debug_selector(move || key.into())
                .into_any_element()
        };
        let status = it.target.zip(own).map(|(t, own)| TargetStatus::progress(own, t.chars(), t.max_chars()));
        let mut rows = vec![row("row-target", &self.target_chars, lang.t("inspector.target"), &self.synced_target.0)];
        if let Some(TargetStatus::Over { max, .. }) = status {
            rows.push(
                div()
                    .id("row-target-over")
                    .role(Role::Label)
                    .flex_none()
                    .pl(NAME_COLUMN_WIDTH + px(8.0))
                    .pb_1()
                    .ui_small()
                    .text_color(c.warning)
                    .child(lang.t_args("target.over_limit", &[("max", &lang.format_chars(max))]))
                    .into_any_element(),
            );
        }
        rows.push(row("row-target-max", &self.target_max, lang.t("inspector.target_max"), &self.synced_target.1));
        rows
    }

    fn counted(&mut self, ids: &[ItemId], members: &[ItemId], cx: &mut Context<Self>) -> [Option<usize>; 2] {
        let basis = self.project.read(cx).project().manifest().primary_count;
        self.project.update(cx, |model, cx| {
            [ids, members].map(|of| {
                of.iter().try_fold(0usize, |n, id| {
                    if model.project().is_document(id) {
                        n.checked_add(model.counts(id, cx)?.primary(basis))
                    } else {
                        Some(n)
                    }
                })
            })
        })
    }

    fn render_metadata(
        &mut self,
        ids: &[ItemId],
        c: &Chrome,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ruler = Ruler::new(window, cx);
        let lang = cx.lang();
        let p = self.project.read(cx).project();
        let members = p.members(ids);
        let in_trash = ids.iter().any(|id| p.in_trash(id));
        let [own, all] = self.counted(ids, &members, cx);
        let nested = members.len() > ids.len();
        let one = self.one().is_some();
        let count = |n: Option<usize>| n.map(|n| lang.format_chars(n)).unwrap_or_else(|| "—".into());
        let modified = self.one().and_then(|id| {
            self.project.update(cx, |m, cx| {
                m.load_modified(Some(std::slice::from_ref(id)), cx);
                m.modified_time(id)
            })
        });

        let items = &self.metadata_items(cx).collect::<Vec<_>>();
        let all_have_text = items.iter().all(|it| it.kind.has_text());
        let created = items[0].created.filter(|_| one);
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
        for field in &self.project.read(cx).project().manifest().custom_fields {
            rows = rows.children(self.custom_row(field, items, c, &ruler, cx));
        }
        if all_have_text {
            if !in_trash {
                rows = rows.child(self.include_row(items, c, cx));
            }
            if one {
                rows = rows.children(self.target_rows(items[0], own, c, &ruler, cx));
            }
        }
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
        let ids = self.metadata_ids(cx);
        let one = self.one().cloned();
        if ids.is_empty() && one.is_none() {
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
        if !ids.is_empty() {
            body = body.child(self.render_metadata(&ids, &c, window, cx));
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
