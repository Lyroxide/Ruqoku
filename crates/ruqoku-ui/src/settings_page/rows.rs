//! What a tab of the settings is made of: rows, each a setting and its
//! control, on a card under a title. Every row knows how the page's band shows
//! it.

use super::*;
use crate::page::{Stroke, StrokeGroup};

/// The room on each side of what stands on a card.
pub(crate) const GUTTER: f32 = 18.0;

/// A row as it is drawn, and as its stroke on the band is.
pub(super) struct Shown {
    pub element: AnyElement,
    pub stroke: Stroke,
}

impl Shown {
    fn named(name: &str, element: AnyElement) -> Shown {
        // Twenty-two characters are as long as a setting's name gets.
        let length = name.chars().count() as f32 / 22.0;
        Shown { element, stroke: Stroke { length, ..Stroke::default() } }
    }

    pub fn changed(mut self, changed: bool) -> Shown {
        self.stroke.changed = changed;
        self
    }

    /// The same row with something round it.
    pub fn within(self, draw: impl FnOnce(AnyElement) -> AnyElement) -> Shown {
        Shown { element: draw(self.element), stroke: self.stroke }
    }
}

/// Something without a name of its own: a list, a preview, a note.
impl From<AnyElement> for Shown {
    fn from(element: AnyElement) -> Shown {
        Shown { element, stroke: Stroke { length: 1.0, ..Stroke::default() } }
    }
}

/// One row of a group, and the words a search finds it by.
pub(super) struct Entry {
    pub terms: Vec<String>,
    pub element: Shown,
}

/// Settings that belong together, under one title and on one card. A
/// group that isn't a card draws itself: a notice over the cards, or an
/// editor with titles and cards of its own.
pub(super) struct Group {
    pub title: Option<&'static str>,
    pub entries: Vec<Entry>,
    pub card: bool,
    /// Whether the title is drawn over it. A group that draws itself draws its
    /// own.
    pub headed: bool,
    /// Buttons at the end of the title's line.
    pub tools: Option<AnyElement>,
}

impl Group {
    fn new(title: Option<&'static str>, entries: Vec<Entry>, card: bool, headed: bool) -> Self {
        Group { title, entries, card, headed, tools: None }
    }

    pub fn titled(title: &'static str, entries: Vec<Entry>) -> Self {
        Group::new(Some(title), entries, true, true)
    }

    pub fn untitled(entries: Vec<Entry>) -> Self {
        Group::new(None, entries, true, true)
    }

    /// Something that brings titles and cards of its own. `title` names it on
    /// the band.
    pub fn bare(title: &'static str, entry: Entry) -> Self {
        Group::new(Some(title), vec![entry], false, false)
    }

    /// Something with a title that needs no card under it.
    pub fn open(title: &'static str, entry: Entry) -> Self {
        Group::new(Some(title), vec![entry], false, true)
    }

    pub fn with_tools(mut self, tools: impl IntoElement) -> Self {
        self.tools = Some(tools.into_any_element());
        self
    }

    pub fn strokes(&self, cx: &App) -> StrokeGroup {
        StrokeGroup {
            name: self.title.map(|t| cx.t(t)).unwrap_or_default(),
            strokes: self.entries.iter().map(|e| e.element.stroke).collect(),
        }
    }
}

pub(super) fn terms_of(keys: &[&str]) -> Vec<String> {
    let mut out = Vec::with_capacity(keys.len() * Lang::ALL.len());
    for k in keys {
        for l in Lang::ALL {
            out.push(l.t(k));
        }
    }
    out
}

pub(super) fn matches_terms(q: &str, terms: &[String]) -> bool {
    let q = q.trim();
    q.is_empty() || terms.iter().any(|t| fuzzy::contains(q, t))
}

/// Marks the rows that answer `q`: every one where the tab's own name or the
/// group's title does, and otherwise those with words of their own that do.
pub(super) fn mark_found(tab: &str, groups: &mut [Group], q: &str) {
    let whole = matches_terms(q, &terms_of(&[tab]));
    for g in groups {
        let whole = whole || g.title.is_some_and(|t| matches_terms(q, &terms_of(&[t])));
        for e in &mut g.entries {
            e.element.stroke.found = (whole || matches_terms(q, &e.terms)) as usize;
        }
    }
}

/// The groups with only the rows a search found, and none that has none left.
pub(super) fn only_found(groups: Vec<Group>) -> Vec<Group> {
    groups
        .into_iter()
        .filter_map(|mut g| {
            g.entries.retain(|e| e.element.stroke.found > 0);
            (!g.entries.is_empty()).then_some(g)
        })
        .collect()
}

pub(super) fn f32_changed(a: f32, b: f32) -> bool {
    (a - b).abs() > 1e-4
}

impl SettingsPage {
    /// The width of a text field in a setting's row, and of a number's or
    /// a date's, so the fields down the page share their edges.
    pub(crate) const TEXT_W: f32 = 320.0;
    pub(crate) const NUMBER_W: f32 = 200.0;

    /// A row's height at the least: a control's, with room above and below.
    pub(crate) const ROW_H: f32 = 52.0;

    /// A text field at the page's size.
    pub(crate) fn field(state: &Entity<InputState>) -> Input {
        // A large field's text and padding, at the page's field height.
        Input::new(state).large().h(scale::CONTROL).py_0()
    }

    /// The title over a group's card, on a line with the card's edge.
    pub(crate) fn group_title(text: String) -> Div {
        div().ui_list().line_height(px(24.0)).pb_2().child(text)
    }

    /// A card of settings: `rows` on one surface a step off the page,
    /// parted by hairlines that stop short of its edges.
    pub(crate) fn card(c: &Chrome, rows: impl IntoIterator<Item = AnyElement>) -> Div {
        let edge = if c.eink { c.edge } else { c.card_edge };
        let mut card = Self::panel(c).border_color(edge);
        for (i, row) in rows.into_iter().enumerate() {
            if i > 0 {
                card = card.child(Self::hairline(c));
            }
            card = card.child(row);
        }
        card
    }

    /// A card with nothing on it yet.
    pub(crate) fn panel(c: &Chrome) -> Div {
        div()
            .flex()
            .flex_col()
            .rounded(px(widgets::CONTROL_RADIUS))
            .border_1()
            .border_color(c.card_edge)
            .bg(c.card)
    }

    pub(crate) fn hairline(c: &Chrome) -> Div {
        div().flex_none().mx(px(GUTTER)).h(px(1.0)).bg(c.border_faint)
    }

    /// A group of settings: its title, if it has one, over its card.
    pub(crate) fn group(c: &Chrome, title: Option<String>, rows: impl IntoIterator<Item = AnyElement>) -> Div {
        div().flex().flex_col().children(title.map(Self::group_title)).child(Self::card(c, rows))
    }

    /// Draws `g`, its rows wrapped by `wrap`, which is told the place of each
    /// in the group.
    pub(super) fn draw_group(
        c: &Chrome,
        g: Group,
        cx: &App,
        wrap: impl Fn(usize, AnyElement) -> AnyElement,
    ) -> AnyElement {
        let title = g.title.filter(|_| g.headed).map(|t| {
            let title = Self::group_title(cx.t(t));
            match g.tools {
                Some(tools) => div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .min_h(scale::CONTROL)
                    .mb_2()
                    .child(title.pb_0())
                    .child(tools),
                None => title,
            }
        });
        let rows = g.entries.into_iter().enumerate().map(|(i, e)| wrap(i, e.element.element));
        let rows = if g.card {
            Self::card(c, rows)
        } else {
            div().flex().flex_col().gap_6().children(rows)
        };
        div().flex().flex_col().children(title).child(rows).into_any_element()
    }

    /// A line of a card that isn't a setting's row, as a list's item or a
    /// note: the rows' padding, at a row's height.
    pub(crate) fn line() -> Div {
        div().min_h(px(Self::ROW_H)).px(px(GUTTER)).py_2().flex().items_center().gap_3()
    }

    /// A note on a card in place of its rows, as when there is nothing to list.
    pub(crate) fn note(c: &Chrome, text: String) -> AnyElement {
        Self::line().ui_list().text_color(c.muted).child(text).into_any_element()
    }

    /// A notice over the cards that a file could not be read: what, why in
    /// the file's own words, and what that means for changes made here.
    pub(super) fn unreadable_notice(c: &Chrome, heading: String, error: String, after: String, cx: &App) -> Div {
        let mono = gpui_kit::component::ActiveTheme::theme(cx).mono_font_family.clone();
        div()
            .px(px(GUTTER))
            .py_3()
            .rounded(px(widgets::CONTROL_RADIUS))
            .border_1()
            .border_color(c.warning.opacity(0.5))
            .bg(c.warning.opacity(0.08))
            .flex()
            .flex_col()
            .gap_1()
            .ui_body()
            .child(div().ui_list().text_color(c.warning).child(heading))
            .child(div().text_color(c.warning).font_family(mono).child(error))
            .child(div().text_color(c.muted).child(after))
    }

    /// A setting's row: its label, and its control at the right, on the edge
    /// every control down the card ends on.
    pub(crate) fn row(id: &str, label: String, control: impl IntoElement) -> AnyElement {
        Self::named_row(id, label, control).element
    }

    /// [`row`](Self::row) for the page itself.
    pub(super) fn named_row(id: &str, label: String, control: impl IntoElement) -> Shown {
        Self::row_full(id, label, None, control, None)
    }

    /// A row with `hint`, a line under the label that says more, and
    /// `lead`, which stands before the control.
    pub(super) fn row_full(
        id: &str,
        label: String,
        hint: Option<AnyElement>,
        control: impl IntoElement,
        lead: Option<AnyElement>,
    ) -> Shown {
        let selector = format!("row-{id}");
        let name = label.clone();
        let element = div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .role(Role::Group)
            .aria_label(label.clone())
            .min_h(px(Self::ROW_H))
            .px(px(GUTTER))
            .py_2()
            .flex()
            .items_center()
            .justify_between()
            .gap_6()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(div().ui_list().child(label))
                    .children(hint),
            )
            .child(div().flex_none().flex().items_center().gap_2().children(lead).child(control))
            .into_any_element();
        Shown::named(&name, element)
    }

    /// The button that puts a setting back to its default.
    pub(super) fn reset_button(
        id: &str,
        cx: &mut Context<Self>,
        on_reset: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let selector = format!("{id}-reset");
        let muted = chrome(cx).muted;
        widgets::bar_icon(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .text_color(muted)
            .on_click(cx.listener(move |this, _, window, cx| {
                // Reset removes this button, sometimes its neighbours too.
                // Keep Escape and the tab commands on the page.
                this.focus.focus(window, cx);
                on_reset(this, window, cx);
            }))
            .icon_tip(Lucide::Undo2, cx.t("settings.reset"))
            .into_any_element()
    }

    /// A row whose setting can go back to its default. The reset button
    /// comes before the control, so the control stays on the card's edge
    /// whether the button shows or not.
    pub(super) fn row_with_reset(
        c: &Chrome,
        id: &str,
        label: String,
        control: impl IntoElement,
        changed: bool,
        cx: &mut Context<Self>,
        on_reset: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Shown {
        Self::row_with_hint(c, id, label, None, control, changed, cx, on_reset)
    }

    /// A [`row_with_reset`](Self::row_with_reset) with a line under its label.
    #[allow(clippy::too_many_arguments, reason = "internal settings row builder")]
    pub(super) fn row_with_hint(
        c: &Chrome,
        id: &str,
        label: String,
        hint: Option<(String, bool)>,
        control: impl IntoElement,
        changed: bool,
        cx: &mut Context<Self>,
        on_reset: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Shown {
        let reset = changed.then(|| Self::reset_button(id, cx, on_reset));
        let hint = hint.map(|(text, warn)| {
            div().ui_small().text_color(if warn { c.warning } else { c.muted }).child(text).into_any_element()
        });
        Self::row_full(id, label, hint, control, reset).changed(changed)
    }

    pub(super) fn choice<T: Copy + PartialEq + 'static>(
        id: &str,
        options: Vec<(T, String)>,
        current: T,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, T, &mut Context<Self>) + Clone + 'static,
    ) -> AnyElement {
        let options = options.into_iter().map(|(v, label)| (v, label, true));
        widgets::page_choices(id, options, current, cx, move |this, v, _, cx| on(this, v, cx))
            .justify_end()
            .into_any_element()
    }

    pub(super) fn mark_choice<T: Copy + PartialEq + 'static>(
        id: &str,
        options: Vec<(T, char, String)>,
        current: T,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, T, &mut Context<Self>) + Clone + 'static,
    ) -> AnyElement {
        let options = options.into_iter().map(|(v, mark, name)| (v, mark.to_string(), Some(name), true));
        widgets::page_named_choices(id, options, current, cx, move |this, v, _, cx| on(this, v, cx))
            .justify_end()
            .into_any_element()
    }

    pub(super) fn toggle(
        id: &str,
        name: &str,
        checked: bool,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, bool, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        Self::toggle_in(id, name, checked, cx, move |this, v, _, cx| on(this, v, cx))
    }

    pub(super) fn toggle_in(
        id: &str,
        name: &str,
        checked: bool,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, bool, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let entity = cx.entity().downgrade();
        Switch::new(SharedString::from(id.to_string()))
            .large()
            .accessibility_label(name.to_string())
            .checked(checked)
            .on_click(move |v: &bool, window: &mut Window, cx: &mut App| {
                let v = *v;
                if let Some(e) = entity.upgrade() {
                    e.update(cx, |this, cx| on(this, v, window, cx));
                }
            })
            .into_any_element()
    }

    pub(super) fn stepper(
        id: &str,
        name: &str,
        value: String,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, i32, &mut Context<Self>) + Clone + 'static,
    ) -> AnyElement {
        Self::stepper_in(id, name, value, false, cx, on)
    }

    /// A [`stepper`](Self::stepper) that shows its value, and, `disabled`,
    /// takes no steps.
    pub(super) fn stepper_in(
        id: &str,
        name: &str,
        value: String,
        disabled: bool,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, i32, &mut Context<Self>) + Clone + 'static,
    ) -> AnyElement {
        let on2 = on.clone();
        let lang = cx.lang();
        let c = chrome(cx);
        let (minus, plus) = (format!("{id}-minus"), format!("{id}-plus"));
        // On a segmented control's track, so it reads as one control of the
        // card's height, as the fields and segments above and below it do.
        widgets::segment_track(&c)
            .child(
                widgets::button(SharedString::from(minus.clone()))
                    .debug_selector(|| minus)
                    .large()
                    .ghost()
                    .size(scale::SEGMENT)
                    .disabled(disabled)
                    .on_click(cx.listener(move |this, _, _, cx| on(this, -1, cx)))
                    .icon_tip(IconName::Minus, lang.t_args("settings.decrease", &[("name", name)])),
            )
            .child(
                div()
                    .id(SharedString::from(format!("{id}-value")))
                    .role(Role::Label)
                    .aria_value(value.clone())
                    // A segment's height, so the track keeps a control's, and
                    // room for "40 chars", so the steppers down a card line up.
                    .h(scale::SEGMENT)
                    .min_w(px(84.0))
                    .px_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .whitespace_nowrap()
                    .ui_list()
                    .when(disabled, |d| d.text_color(c.muted))
                    .child(value),
            )
            .child(
                widgets::button(SharedString::from(plus.clone()))
                    .debug_selector(|| plus)
                    .large()
                    .ghost()
                    .size(scale::SEGMENT)
                    .disabled(disabled)
                    .on_click(cx.listener(move |this, _, _, cx| on2(this, 1, cx)))
                    .icon_tip(IconName::Plus, lang.t_args("settings.increase", &[("name", name)])),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments, reason = "internal settings row builder")]
    pub(super) fn choice_row<T: Copy + PartialEq + 'static>(
        c: &Chrome,
        key: &str,
        id: &str,
        options: Vec<(T, String)>,
        current: T,
        default: T,
        cx: &mut Context<Self>,
        write: impl Fn(&mut AppSettings, T) + Clone + 'static,
    ) -> Entry {
        let mut terms = terms_of(&[key]);
        terms.extend(options.iter().map(|(_, label)| label.clone()));
        let write_reset = write.clone();
        let control = Self::choice(id, options, current, cx, move |this, v, cx| this.set(cx, |s| write(s, v)));
        let element = Self::row_with_reset(
            c,
            id,
            cx.t(key),
            control,
            current != default,
            cx,
            move |this, _, cx| this.set(cx, |s| write_reset(s, default)),
        );
        Entry { terms, element }
    }

    pub(super) fn toggle_row(
        c: &Chrome,
        key: &str,
        id: &str,
        on: bool,
        default: bool,
        cx: &mut Context<Self>,
        write: impl Fn(&mut AppSettings, bool) + Clone + 'static,
    ) -> Entry {
        let name = cx.t(key);
        let write_reset = write.clone();
        let control = Self::toggle(id, &name, on, cx, move |this, v, cx| this.set(cx, |s| write(s, v)));
        let element = Self::row_with_reset(
            c,
            id,
            name,
            control,
            on != default,
            cx,
            move |this, _, cx| this.set(cx, |s| write_reset(s, default)),
        );
        Entry { terms: terms_of(&[key]), element }
    }

    #[allow(clippy::too_many_arguments, reason = "internal settings row builder")]
    pub(super) fn stepper_row(
        c: &Chrome,
        key: &str,
        id: &str,
        value: String,
        changed: bool,
        cx: &mut Context<Self>,
        write: impl Fn(&mut AppSettings, i32) + Clone + 'static,
        reset: impl Fn(&mut AppSettings) + 'static,
    ) -> Entry {
        let name = cx.t(key);
        let control = Self::stepper(id, &name, value, cx, move |this, d, cx| this.set(cx, |s| write(s, d)));
        let element =
            Self::row_with_reset(c, id, name, control, changed, cx, move |this, _, cx| this.set(cx, |s| reset(s)));
        Entry { terms: terms_of(&[key]), element }
    }

    pub(super) fn proj_assist_toggle(
        c: &Chrome,
        key: &str,
        id: &str,
        on: bool,
        app_default: bool,
        cx: &mut Context<Self>,
        write: impl Fn(&mut AssistSettings, bool) + Clone + 'static,
    ) -> Entry {
        let name = cx.t(key);
        let write_reset = write.clone();
        let control = Self::toggle(id, &name, on, cx, move |this, v, cx| {
            this.update_project_assists(cx, |a| write(a, v));
        });
        let element = Self::row_with_reset(c, id, name, control, on != app_default, cx, move |this, _, cx| {
            this.update_project_assists(cx, |a| write_reset(a, app_default));
        });
        Entry { terms: terms_of(&[key]), element }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(key: &'static str) -> Entry {
        Entry { terms: terms_of(&[key]), element: Shown::from(div().into_any_element()) }
    }

    fn found(tab: &str, q: &str) -> Vec<Vec<usize>> {
        let mut groups = [
            Group::titled("settings.startup", vec![entry("settings.reopen_last")]),
            Group::titled("settings.assists", vec![entry("settings.tab_inserts"), entry("settings.wrap_selection")]),
        ];
        mark_found(tab, &mut groups, q);
        groups.iter().map(|g| g.entries.iter().map(|e| e.element.stroke.found).collect()).collect()
    }

    #[test]
    fn a_search_finds_a_row_by_its_words_or_all_of_them_by_the_title_over_them() {
        assert_eq!(found("settings.general", "括弧で囲む"), [vec![0], vec![0, 1]]);
        assert_eq!(found("settings.general", "入力補助"), [vec![0], vec![1, 1]]);
        assert_eq!(found("settings.general", "一般"), [vec![1], vec![1, 1]]);
        assert_eq!(found("settings.general", "どこにもない"), [vec![0], vec![0, 0]]);
    }

    #[test]
    fn a_group_with_nothing_found_goes() {
        let mut groups = vec![
            Group::titled("settings.startup", vec![entry("settings.reopen_last")]),
            Group::titled("settings.assists", vec![entry("settings.tab_inserts"), entry("settings.wrap_selection")]),
        ];
        mark_found("settings.general", &mut groups, "括弧で囲む");
        let left = only_found(groups);
        assert_eq!(left.len(), 1);
        assert_eq!((left[0].title, left[0].entries.len()), (Some("settings.assists"), 1));
    }

    #[test]
    fn a_stroke_is_as_long_as_the_settings_name() {
        let row = |name: &str| Shown::named(name, div().into_any_element()).stroke.length;
        assert_eq!(row("行間"), 2.0 / 22.0);
        assert!(row("タイプライタースクロール") > row("フォント"));
    }
}
