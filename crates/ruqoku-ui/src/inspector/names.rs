//! The Names section of a name page's details: how its title reads, the
//! other names it goes by with their readings, which of them are written
//! with their reading as ruby, and whether the page is recognised at all.

use gpui_kit::component::input as text_input;
use gpui_kit::component::switch::Switch;
use ruqoku_core::project::{Alias, PageNames};

use super::*;

struct AliasFields {
    text: Entity<InputState>,
    reading: Entity<InputState>,
    ruby: bool,
    _subs: [Subscription; 4],
}

pub(super) struct NamesState {
    /// The page the fields show.
    of: Option<ItemId>,
    reading: Entity<InputState>,
    ruby: bool,
    aliases: Vec<AliasFields>,
    _sub: Subscription,
}

impl NamesState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Inspector>) -> NamesState {
        let reading = cx.new(|cx| InputState::new(window, cx));
        let _sub = cx.subscribe_in(&reading, window, Inspector::on_name_field);
        NamesState { of: None, reading, ruby: false, aliases: Vec::new(), _sub }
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

    /// The one document chosen, when it is under a root or folder that
    /// recognises names, switched off or not.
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

    /// Fills the fields with the names of the page chosen, unless the
    /// writer is typing in one of them.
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
        let fields: Vec<_> = self.alias_inputs();
        for ((text, reading), alias) in fields.iter().zip(&names.aliases) {
            put(text, &alias.text, window, cx);
            put(reading, alias.reading.as_deref().unwrap_or(""), window, cx);
        }
        for (fields, alias) in self.names.aliases.iter_mut().zip(&names.aliases) {
            fields.ruby = alias.ruby;
        }
    }

    fn alias_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AliasFields {
        let text = cx.new(|cx| InputState::new(window, cx));
        let reading = cx.new(|cx| InputState::new(window, cx));
        let _subs = [
            widgets::placeholder(&text, "inspector.alias_hint", window, cx),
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

    /// Gives the page the names in the fields, tidied, when they differ
    /// from its own. Once the writer has left the fields they show the
    /// page's names again, so an alias left empty goes.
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
        if names != now {
            self.set_meta(MetaChange::Names(names), cx);
        }
        if !self.names_focused(window, cx) {
            self.sync_names(window, cx);
        }
    }

    /// Writes the reading of the title, or of alias `alias`, as ruby or
    /// not, with what the fields hold.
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

    /// The section, for a page under a root or folder that recognises
    /// names.
    pub(super) fn render_names(&mut self, c: &crate::theme::Chrome, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.names.of.clone().filter(|id| self.name_page(cx).as_ref() == Some(id))?;
        let on = self.project.read(cx).project().item(&id).is_some_and(|it| !it.names.off);
        let lang = cx.lang();
        let switch_label = lang.t("inspector.names_recognise");
        let switch = div()
            .id("row-names-on")
            .flex()
            .items_center()
            .gap_3()
            .min_h(px(30.0))
            .child(div().flex_1().min_w_0().ui_small().text_color(widgets::label_ink(c)).child(switch_label.clone()))
            .child(
                div().debug_selector(|| "insp-names-on".into()).child(
                    Switch::new("insp-names-on")
                        .accessibility_label(switch_label)
                        .checked(on)
                        .on_click(cx.listener(|this, on: &bool, _, cx| this.recognise_page(*on, cx))),
                ),
            );
        let ruby_toggle = |id: SharedString, alias: Option<usize>, on: bool, cx: &mut Context<Self>| {
            widgets::button(id.clone())
                .debug_selector(move || id.to_string())
                .ghost()
                .small()
                .px_0()
                .w(px(32.0))
                .label("《》")
                .selected(on)
                .toggled(on)
                .text_color(if on { widgets::chosen_ink(c) } else { widgets::off_ink(c) })
                .accessibility_label(lang.t("inspector.name_ruby"))
                .on_click(cx.listener(move |this, _, window, cx| this.set_ruby(alias, !on, window, cx)))
                .tip(lang.t("inspector.name_ruby"))
        };
        let reading = div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.names.reading).small().aria_label(lang.t("inspector.title_reading"))),
            )
            .child(ruby_toggle("insp-names-ruby".into(), None, self.names.ruby, cx));
        let mut aliases = div().flex().flex_col().gap_1();
        for (i, a) in self.names.aliases.iter().enumerate() {
            let remove = widgets::button(SharedString::from(format!("insp-alias-x-{i}")))
                .debug_selector(move || format!("insp-alias-x-{i}"))
                .ghost()
                .small()
                .on_click(cx.listener(move |this, _, window, cx| this.remove_alias(i, window, cx)))
                .icon_tip(IconName::Close, lang.t("inspector.remove_alias"));
            aliases = aliases.child(
                div()
                    .id(SharedString::from(format!("row-alias-{i}")))
                    .role(Role::Group)
                    .aria_label(lang.t("inspector.alias"))
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&a.text).small().aria_label(lang.t("inspector.alias"))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&a.reading).small().aria_label(lang.t("inspector.alias_reading"))),
                    )
                    .child(ruby_toggle(format!("insp-alias-ruby-{i}").into(), Some(i), a.ruby, cx))
                    .child(remove),
            );
        }
        let add_label = lang.t("inspector.add_alias");
        let add = widgets::button("insp-names-add")
            .debug_selector(|| "insp-names-add".into())
            .ghost()
            .small()
            .icon(IconName::Plus)
            .accessibility_label(add_label.clone())
            .child(div().ui_small().child(add_label))
            .on_click(cx.listener(|this, _, window, cx| this.add_alias(window, cx)));
        let section = div()
            .id("inspector-names")
            .debug_selector(|| "inspector-names".into())
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            // Enter puts what was typed on the page and goes no further.
            .on_action(|_: &text_input::Enter, _, _| {})
            .child(div().my_2().flex_none().h(px(1.0)).bg(c.border))
            .child(
                widgets::strong(div().flex().items_center().gap_2().ui_body())
                    .child(Icon::from(gpui_kit::assets::IconName::IdCard).small().text_color(c.accent_text))
                    .child(lang.t("inspector.names")),
            )
            .child(switch)
            .child(metadata_row("row-names-reading", lang.t("inspector.title_reading"), reading.into_any_element(), c))
            .child(
                div()
                    .id("row-names-aliases")
                    .role(Role::Group)
                    .aria_label(lang.t("inspector.aliases"))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().ui_small().text_color(widgets::label_ink(c)).child(lang.t("inspector.aliases")))
                    .child(aliases)
                    .child(div().flex().child(add)),
            );
        Some(section.into_any_element())
    }
}
