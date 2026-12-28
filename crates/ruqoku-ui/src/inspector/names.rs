use ruqoku_core::project::{Alias, PageNames};

use super::details::{FIELD, metadata_row};
use super::*;

struct AliasFields {
    text: Entity<InputState>,
    reading: Entity<InputState>,
    ruby: bool,
    _subs: [Subscription; 4],
}

pub(super) struct NamesState {
    of: Option<ItemId>,
    original: PageNames,
    reading: Entity<InputState>,
    ruby: bool,
    aliases: Vec<AliasFields>,
    _sub: Subscription,
}

impl NamesState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Inspector>) -> NamesState {
        let reading = cx.new(|cx| InputState::new(window, cx));
        let _sub = cx.subscribe_in(&reading, window, Inspector::on_name_field);
        NamesState { of: None, original: PageNames::default(), reading, ruby: false, aliases: Vec::new(), _sub }
    }

    fn fields_changed(&self, names: &PageNames) -> bool {
        names.reading != self.original.reading
            || names.ruby != self.original.ruby
            || names.aliases != self.original.aliases
    }

    fn fields(&self) -> impl Iterator<Item = &Entity<InputState>> {
        std::iter::once(&self.reading).chain(self.aliases.iter().flat_map(|a| [&a.text, &a.reading]))
    }
}

impl Inspector {
    /// The field for how the shown name page's title reads.
    pub fn title_reading_input(&self) -> &Entity<InputState> {
        &self.names.reading
    }

    /// The fields of each alias of the shown name page: its text, then its
    /// reading.
    pub fn alias_inputs(&self) -> Vec<(Entity<InputState>, Entity<InputState>)> {
        self.names.aliases.iter().map(|a| (a.text.clone(), a.reading.clone())).collect()
    }

    fn name_page(&self, cx: &App) -> Option<ItemId> {
        let id = self.one()?;
        let p = self.project.read(cx).project();
        let it = p.item(id)?;
        let under = it.parent.as_ref().is_some_and(|parent| p.recognises_names(parent));
        (it.kind == ItemKind::Text && under).then(|| id.clone())
    }

    fn names_focused(&self, window: &Window, cx: &App) -> bool {
        self.names.fields().any(|f| f.read(cx).focus_handle(cx).is_focused(window))
    }

    pub(super) fn sync_names(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.name_page(cx);
        if page == self.names.of && self.names_focused(window, cx) {
            return;
        }
        let names = page.as_ref().and_then(|id| self.project.read(cx).project().item(id)).map(|it| it.names.clone());
        self.names.of = page;
        let names = names.unwrap_or_default();
        let put = |input: &Entity<InputState>, text: &str, window: &mut Window, cx: &mut Context<Self>| {
            input.update(cx, |s, cx| {
                if s.value().as_ref() != text {
                    s.set_value(text.to_string(), window, cx);
                }
            });
        };
        put(&self.names.reading.clone(), names.reading.as_deref().unwrap_or(""), window, cx);
        self.names.ruby = names.ruby;
        self.names.aliases.truncate(names.aliases.len());
        while self.names.aliases.len() < names.aliases.len() {
            let fields = self.alias_fields(window, cx);
            self.names.aliases.push(fields);
        }
        for (fields, alias) in self.names.aliases.iter_mut().zip(&names.aliases) {
            put(&fields.text, &alias.text, window, cx);
            put(&fields.reading, alias.reading.as_deref().unwrap_or(""), window, cx);
            fields.ruby = alias.ruby;
        }
        self.names.original = names;
    }

    fn alias_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AliasFields {
        let text = cx.new(|cx| InputState::new(window, cx));
        let reading = cx.new(|cx| InputState::new(window, cx));
        let _subs = [
            widgets::placeholder(&text, "inspector.alias", window, cx),
            widgets::placeholder(&reading, "inspector.reading_hint", window, cx),
            cx.subscribe_in(&text, window, Self::on_name_field),
            cx.subscribe_in(&reading, window, Self::on_name_field),
        ];
        AliasFields { text, reading, ruby: false, _subs }
    }

    fn on_name_field(&mut self, _: &Entity<InputState>, ev: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
            self.commit_names(window, cx);
        }
    }

    pub(super) fn commit_names(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.names.of.clone() else { return };
        let Some(now) = self.project.read(cx).project().item(&id).map(|it| it.names.clone()) else { return };
        let value = |input: &Entity<InputState>| input.read(cx).value().to_string();
        let aliases = self.names.aliases.iter().map(|a| Alias {
            text: value(&a.text),
            reading: Some(value(&a.reading)),
            ruby: a.ruby,
        });
        let names = PageNames {
            off: now.off,
            reading: Some(value(&self.names.reading)),
            ruby: self.names.ruby,
            aliases: aliases.collect(),
        };
        let names = names.tidy();
        if names != now && self.names.fields_changed(&names) {
            if self.names.fields_changed(&now) {
                self.refused(StoreError::Changed, cx);
                self.names.of = None;
            } else {
                self.names.original = names.clone();
                self.set_meta(MetaChange::Names(names), cx);
            }
        }
        self.sync_names(window, cx);
    }

    fn set_ruby(&mut self, alias: Option<usize>, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        match alias {
            None => self.names.ruby = on,
            Some(i) => match self.names.aliases.get_mut(i) {
                Some(a) => a.ruby = on,
                None => return,
            },
        }
        self.commit_names(window, cx);
        cx.notify();
    }

    fn add_alias(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let fields = self.alias_fields(window, cx);
        fields.text.update(cx, |s, cx| s.focus(window, cx));
        self.names.aliases.push(fields);
        cx.notify();
    }

    fn remove_alias(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if i < self.names.aliases.len() {
            self.names.aliases.remove(i);
            self.commit_names(window, cx);
            cx.notify();
        }
    }

    fn recognise_page(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(id) = &self.names.of else { return };
        let Some(now) = self.project.read(cx).project().item(id).map(|it| it.names.clone()) else { return };
        if now.off == on {
            self.set_meta(MetaChange::Names(PageNames { off: !on, ..now }), cx);
        }
    }

    fn ruby_toggle(
        &self,
        id: String,
        alias: Option<usize>,
        on: bool,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let tip = cx.t("inspector.name_ruby");
        let selector = id.clone();
        widgets::button(SharedString::from(id))
            .debug_selector(move || selector)
            .ghost()
            .flex_none()
            .h(FIELD)
            .px_0()
            .w(px(32.0))
            .named("《》")
            .selected(on)
            .toggled(on)
            .when(on, |b| b.bg(c.selected))
            .text_color(if on { c.selected_ink } else { c.muted })
            .accessibility_label(tip.clone())
            .on_click(cx.listener(move |this, _, window, cx| this.set_ruby(alias, !on, window, cx)))
            .tip(tip)
    }

    fn alias_row(&self, i: usize, a: &AliasFields, c: &Chrome, cx: &mut Context<Self>) -> Stateful<Div> {
        let lang = cx.lang();
        let field = |input: &Entity<InputState>, name: &str| {
            div().flex_1().min_w_0().child(Styled::h(widgets::input(input), FIELD).aria_label(lang.t(name)))
        };
        div()
            .id(SharedString::from(format!("row-alias-{i}")))
            .role(Role::Group)
            .aria_label(lang.t("inspector.alias"))
            .min_h(px(34.0))
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(field(&a.text, "inspector.alias"))
            .child(field(&a.reading, "inspector.alias_reading"))
            .child(self.ruby_toggle(format!("insp-alias-ruby-{i}"), Some(i), a.ruby, c, cx))
            .child(
                widgets::mini_icon(SharedString::from(format!("insp-alias-x-{i}")))
                    .debug_selector(move || format!("insp-alias-x-{i}"))
                    .on_click(cx.listener(move |this, _, window, cx| this.remove_alias(i, window, cx)))
                    .icon_tip(IconName::Close, lang.t("inspector.remove_alias")),
            )
    }

    pub(super) fn render_names(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.names.of.clone().filter(|id| self.name_page(cx).as_ref() == Some(id))?;
        let on = self.project.read(cx).project().item(&id).is_some_and(|it| !it.names.off);
        let lang = cx.lang();
        let switch_label = lang.t("inspector.names_recognise");
        let switch = div()
            .id("row-names-on")
            .flex()
            .items_center()
            .gap(px(8.0))
            .min_h(px(34.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .ui_small()
                    .line_height(px(20.0))
                    .text_color(c.muted)
                    .child(switch_label.clone()),
            )
            .child(
                div().flex_none().debug_selector(|| "insp-names-on".into()).child(
                    widgets::switch("insp-names-on", switch_label, on)
                        .on_click(cx.listener(|this, on: &bool, _, cx| this.recognise_page(*on, cx))),
                ),
            );
        let reading = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        Styled::h(widgets::input(&self.names.reading), FIELD)
                            .aria_label(lang.t("inspector.title_reading")),
                    ),
            )
            .child(self.ruby_toggle("insp-names-ruby".into(), None, self.names.ruby, c, cx));
        let mut aliases = div()
            .id("row-names-aliases")
            .role(Role::Group)
            .aria_label(lang.t("inspector.aliases"))
            .flex()
            .flex_col();
        if !self.names.aliases.is_empty() {
            let name = div().ui_small().line_height(px(20.0)).text_color(c.muted);
            aliases = aliases.child(name.min_h(px(26.0)).pt(px(5.0)).child(lang.t("inspector.aliases")));
        }
        for (i, a) in self.names.aliases.iter().enumerate() {
            aliases = aliases.child(self.alias_row(i, a, c, cx));
        }
        let add = widgets::tool("insp-names-add")
            .debug_selector(|| "insp-names-add".into())
            .with_size(px(20.0))
            .h(FIELD)
            .px(px(6.0))
            .icon(IconName::Plus)
            .text_color(c.muted)
            .named(lang.t("inspector.add_alias"))
            .on_click(cx.listener(|this, _, window, cx| this.add_alias(window, cx)));
        let section = div()
            .id("inspector-names")
            .debug_selector(|| "inspector-names".into())
            .flex_none()
            .flex()
            .flex_col()
            .on_action(widgets::keep_enter_in_field)
            .child(section_head(lang.t("inspector.names"), c))
            .child(switch)
            .child(metadata_row("row-names-reading", lang.t("inspector.title_reading"), reading.into_any_element(), c))
            .child(aliases)
            .child(div().flex().ml(px(-6.0)).pt(px(3.0)).child(add));
        Some(section.into_any_element())
    }
}
