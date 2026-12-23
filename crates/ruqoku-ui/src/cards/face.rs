//! What a card shows. In 横 it is wide, with its text in lines. In 縦 it is a
//! tall slip, its title and synopsis in columns that start at the right, and
//! its figures level at the foot.

use gpui_kit::component::Icon;
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::{
    AnyElement, AppContext, BoxShadow, ClickEvent, Context, Div, Empty, Hsla, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, ObjectFit, ParentElement, Role, SharedString, Stateful, StatefulInteractiveElement,
    Styled, StyledImage, Window, div, img, prelude::*, px, relative,
};

use ruqoku_core::cards::{self, CardArrangement, CardField, Rect};
use ruqoku_core::collections::Subject;
use ruqoku_core::i18n;
use ruqoku_core::project::{DropAt, ItemId, ItemKind, display_title};
use ruqoku_core::settings::CardLabel;
use ruqoku_core::targets::TargetStatus;
use ruqoku_editor::{EditorConfig, Translate, Typeface, Typeset, tategaki};

use super::{CardEdit, CardsEvent, CardsView, card_context_menu};
use crate::project::Thumb;
use crate::scale;
use crate::theme::{Chrome, parse_hex};
use crate::tree::DraggedItems;
use crate::widgets;

const RADIUS: f32 = 3.0;

/// Where a card is drawn this time, and how large next to its own size.
#[derive(Clone, Copy)]
pub(super) struct CardDraw {
    pub rect: Rect,
    pub scale: f32,
    pub drop_at: Option<DropAt>,
}

/// What there is to show of an item, as the card face settings choose.
struct Facts {
    title: SharedString,
    untitled: bool,
    kind: ItemKind,
    icon: widgets::ItemIcon,
    icon_ink: Hsla,
    label: Option<Label>,
    keywords: Vec<String>,
    custom: Option<SharedString>,
    count: Option<Count>,
    status: Option<(String, usize, usize)>,
    /// A document without a word in it yet.
    unwritten: bool,
    /// Whether a pane shows the document.
    open: bool,
}

struct Label {
    name: SharedString,
    color: Option<Hsla>,
}

struct Count {
    text: String,
    ink: Hsla,
    progress: Option<TargetStatus>,
}

/// A label's colour as the theme can show it: e-paper has only its lightness.
pub(crate) fn label_tone(color: Hsla, c: &Chrome) -> Hsla {
    if c.eink { Hsla { s: 0.0, ..color } } else { color }
}

/// Part of a card that does something of its own on a double click. A single
/// one is the card's.
fn on_double(
    part: Stateful<Div>,
    id: &ItemId,
    cx: &mut Context<CardsView>,
    act: impl Fn(&mut CardsView, &ItemId, &mut Window, &mut Context<CardsView>) + 'static,
) -> Stateful<Div> {
    let id = id.clone();
    part.on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
        if ev.click_count() >= 2 && !ev.modifiers().modified() {
            cx.stop_propagation();
            this.select_only(&id, cx);
            act(this, &id, window, cx);
        }
    }))
}

fn opens(_: &mut CardsView, id: &ItemId, _: &mut Window, cx: &mut Context<CardsView>) {
    cx.emit(CardsEvent::OpenItem(id.clone()));
}

impl CardsView {
    /// The characters written in a card's document, or in all of them under a
    /// folder. `None` until they are counted.
    fn card_chars(&self, id: &ItemId, cx: &mut Context<Self>) -> Option<usize> {
        let p = self.project.read(cx).project();
        let it = p.item(id)?;
        let is_collection = matches!(self.subject, Subject::Collection(_));
        let basis = p.manifest().primary_count;
        if !p.is_document(id) && is_collection {
            return Some(0);
        }
        let docs: Vec<ItemId> = if it.kind == ItemKind::Text || is_collection {
            vec![id.clone()]
        } else {
            p.subtree(id).into_iter().filter(|d| p.is_document(d)).collect()
        };
        self.project.update(cx, |m, cx| {
            let mut sum = 0;
            for d in &docs {
                sum += m.counts(d, cx)?.primary(basis);
            }
            Some(sum)
        })
    }

    fn facts(&self, id: &ItemId, c: &Chrome, cx: &mut Context<Self>) -> Option<Facts> {
        let lang = cx.lang();
        let is_reference = self.project.read(cx).project().item(id)?.kind.is_reference();
        let chars = if is_reference { None } else { self.card_chars(id, cx) };
        let model = self.project.read(cx);
        let p = model.project();
        let it = p.item(id)?;
        let label = it
            .label
            .as_deref()
            .filter(|_| self.face.shows(&CardField::Label))
            .and_then(|l| p.manifest().label(l))
            .map(|l| Label { name: l.name.trim().to_string().into(), color: parse_hex(&l.color) });
        let keywords = if self.face.shows(&CardField::Keywords) {
            it.keywords.iter().filter_map(|k| Some(p.manifest().keyword(k)?.name.clone())).collect()
        } else {
            Vec::new()
        };
        let status = it.status.as_deref().filter(|_| self.face.shows(&CardField::Status)).and_then(|s| {
            let all = &p.manifest().statuses;
            let i = all.iter().position(|st| st.id == s)?;
            Some((all[i].name.clone(), i, all.len()))
        });
        let count = (self.face.shows(&CardField::Count) && !is_reference).then(|| {
            let target = it.target.filter(|_| it.kind == ItemKind::Text);
            match (chars, target) {
                (None, _) => Count { text: "…".into(), ink: c.muted, progress: None },
                (Some(n), None) => Count { text: i18n::format_int(n), ink: c.muted, progress: None },
                (Some(n), Some(t)) => {
                    let status = TargetStatus::progress(n, t.chars(), t.max_chars());
                    Count {
                        text: format!("{} / {}", i18n::format_int(n), i18n::format_int(t.chars())),
                        ink: widgets::target_tone(status, c),
                        progress: Some(status),
                    }
                }
            }
        });
        Some(Facts {
            title: display_title(it, lang).into(),
            untitled: it.title.trim().is_empty(),
            kind: it.kind,
            icon: widgets::item_icon(p, it, false),
            icon_ink: widgets::item_icon_color(p, it, c).map_or(c.muted, |ink| label_tone(ink, c)),
            label,
            keywords,
            custom: self.face.custom_line(it, p.manifest(), lang).map(SharedString::from),
            count,
            status,
            unwritten: it.kind == ItemKind::Text && chars == Some(0),
            open: model.is_shown(id),
        })
    }

    /// A card's synopsis, or how its text begins while it has none.
    pub(super) fn card_text(&self, id: &ItemId) -> (String, bool) {
        match self.texts.get(id) {
            Some(t) if !t.synopsis.trim().is_empty() => (t.synopsis.clone(), false),
            Some(t) => (t.standin.clone().unwrap_or_default(), true),
            None => (String::new(), true),
        }
    }

    /// Whether the card at `draw` is written on where it lies. A slip's
    /// columns can't be typed in, and neither can a card too small to read, so
    /// those turn into a sheet that can.
    pub(super) fn edits_in_place(&self, draw: CardDraw) -> bool {
        !self.layout.form.is_slip() && draw.scale >= 0.8 && draw.rect.3 >= 150.0 * draw.scale
    }

    pub(super) fn edited_card(&self) -> Option<&ItemId> {
        match &self.editing {
            Some(CardEdit::Title { item, .. } | CardEdit::Synopsis { item, .. }) => Some(item),
            _ => None,
        }
    }

    pub(super) fn render_card(
        &self,
        id: &ItemId,
        draw: CardDraw,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let CardDraw { rect: (x, y, w, h), scale: s, drop_at } = draw;
        let facts = self.facts(id, c, cx)?;
        let slip = self.layout.form.is_slip();
        let selected = self.selection.contains(id);
        // Among several chosen cards the keyboard's own stands out.
        let focal = selected && (self.selection.len() == 1 || self.cursor.as_ref() == Some(id));
        let editing = self.edited_card() == Some(id);
        let label_color = facts.label.as_ref().and_then(|l| l.color).map(|ink| label_tone(ink, c));
        let as_tint = cx.global::<EditorConfig>().settings().cards_label == CardLabel::Tint;
        let (edge, tint) = if as_tint { (None, label_color) } else { (label_color, None) };
        let radius = px((RADIUS * s).max(2.0));
        let edge_h = if slip { cards::SLIP_EDGE } else { cards::WIDE_EDGE };

        let face = if slip {
            self.slip_text(id, &facts, (w / s, h / s), s, c, cx)
        } else {
            self.wide_text(id, &facts, draw, editing, c, cx)
        };
        // How far the target is reached runs along the card's lower edge, with
        // no track under it: a card has edge enough.
        let meter = facts.count.as_ref().and_then(|n| n.progress).map(|status| {
            let (reached, ink) = match status {
                TargetStatus::Progress { ratio, .. } => (ratio.clamp(0.0, 1.0), c.accent),
                TargetStatus::Met { .. } => (1.0, c.success),
                TargetStatus::Over { .. } => (1.0, c.warning),
            };
            let thick = (if slip { 5.0 } else { 3.0 } * s).max(1.0);
            div().absolute().left_0().bottom_0().h(px(thick)).w(relative(reached)).bg(ink)
        });

        let (id_click, id_right, id_menu, id_grab) = (id.clone(), id.clone(), id.clone(), id.clone());
        let firm = c.field_edge;
        let mut card = div()
            .id(SharedString::from(format!("card-{id}")))
            .role(Role::ListItem)
            .aria_label(facts.title.clone())
            .aria_selected(selected)
            .when(facts.open, |d| d.aria_description(cx.t("cards.shown_in_pane")))
            .relative()
            .size_full()
            .overflow_hidden()
            .rounded(radius)
            .border_1()
            .border_color(if facts.open { c.accent } else { c.border })
            // What isn't written yet has no paper of its own.
            .bg(if facts.unwritten { c.surround } else { c.raised })
            .when(!facts.unwritten && !c.eink, |d| {
                let shade = gpui_kit::black().opacity(if c.dark { 0.24 } else { 0.06 });
                d.shadow(vec![BoxShadow::new(px(0.0), px(1.0), shade).blur_radius(px(2.0))])
            })
            .when(!selected && !facts.open, |d| d.hover(move |d| d.border_color(firm)))
            .when_some(tint, |d, ink| d.child(div().absolute().inset_0().bg(ink.opacity(0.12))))
            .child(face)
            .children(meter)
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| this.card_click(&id_click, ev, window, cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    this.focus.focus(window, cx);
                    if !this.selection.contains(&id_right) {
                        this.select_only(&id_right, cx);
                    }
                }),
            );

        if !editing && self.filter.is_none() {
            let freeform = self.board.arrangement == CardArrangement::Freeform;
            let items = self.targets(id);
            let name = if items.len() == 1 {
                facts.title.to_string()
            } else {
                cx.lang().t_args("tree.n_items", &[("n", &i18n::format_int(items.len()))])
            };
            let drag = DraggedItems::new(items, name);
            // Freeform already moves the cards themselves with the pointer.
            card = if freeform {
                card.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, _| {
                        this.freeform.grab = Some((id_grab.clone(), ev.position));
                    }),
                )
                .on_drag(drag, |_, _, _, cx| cx.new(|_| Empty))
            } else {
                card.on_drag(drag, |d, _, _, cx| cx.new(|_| d.clone()))
            };
        }

        // Off the card by a hairline, so it never reads as the card's own edge.
        let ring = (drop_at == Some(DropAt::Into) || selected).then(|| {
            let thick = if focal || drop_at.is_some() { 2.0 } else { 1.0 };
            let off = px(-1.0 - thick);
            div()
                .absolute()
                .top(off)
                .bottom(off)
                .left(off)
                .right(off)
                .rounded(radius + px(3.0))
                .border(px(thick))
                .border_color(c.accent)
        });
        let edge = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px((edge_h * s).max(1.5)))
            .rounded_t(radius)
            .bg(edge.unwrap_or(if facts.open { c.accent } else { c.border }));
        let weak = cx.entity().downgrade();
        let selector = id.clone();
        Some(
            div()
                .debug_selector(move || format!("card-{selector}"))
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(w))
                .h(px(h))
                .child(card.context_menu(move |menu, window, cx| card_context_menu(&weak, &id_menu, menu, window, cx)))
                .child(edge)
                .children(ring)
                .into_any_element(),
        )
    }

    fn slip_text(
        &self,
        id: &ItemId,
        facts: &Facts,
        size: (f32, f32),
        s: f32,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> Div {
        let label = facts.label.as_ref();
        let joined = match (label, &facts.count) {
            (Some(l), Some(n)) => cards::slip_foot_joins(size.0, &l.name, &n.text),
            _ => true,
        };
        let line = || {
            div()
                .flex_none()
                .h(px(cards::FOOT.1 * s))
                .line_height(px(cards::FOOT.1 * s))
                .flex()
                .items_center()
                .gap(px(cards::SLIP_GAP * s))
        };
        let label = label.map(|l| label_mark(l, s, c));
        let count = facts.count.as_ref().map(count_text);
        let mut lines = Vec::with_capacity(4);
        if joined {
            if label.is_some() || count.is_some() {
                lines.push(line().children(label).children(count));
            }
        } else {
            lines.push(line().children(label));
            lines.push(line().children(count));
        }
        if let Some(text) = facts.custom.clone() {
            lines.push(line().child(custom_text(id, text)));
        }
        // The last line ends in what the card is, which opens it.
        let icon = div()
            .id(SharedString::from(format!("card-icon-{id}")))
            .flex_none()
            .child(Icon::new(facts.icon).size(px(16.0 * s)).text_color(facts.icon_ink));
        let status = facts.status.as_ref().map(|st| status_text(id, st, true, s, c));
        lines.push(
            line().child(div().flex_1().min_w_0().flex().children(status)).child(on_double(icon, id, cx, opens)),
        );

        let fit = cards::slip_face(size, &facts.title, !facts.keywords.is_empty(), lines.len());
        let column = px(fit.column * s);
        let (em, pitch) = cards::SLIP_TITLE;
        let title = div().id(SharedString::from(format!("card-title-{id}"))).flex_none().h(column).child(
            tategaki(facts.title.clone())
                .face(Typeface::SerifBold)
                .em(px(em * s))
                .pitch(px(pitch * s))
                .ink(if facts.untitled { c.muted } else { c.fg })
                .columns(fit.title)
                .h(column),
        );
        let title = on_double(title, id, cx, |this, id, window, cx| this.start_rename(id, window, cx));

        let picture = self.picture(id, facts, s, c, cx);
        let body = picture.unwrap_or_else(|| {
            let (em, pitch) = cards::SLIP_SYNOPSIS;
            let (text, lead) = self.card_text(id);
            // Twice what fits in full-width characters: Latin letters are half as long.
            let most = (fit.synopsis as f32 * fit.column / em * 2.0) as usize + 8;
            let text = cards::run_in(&text, most);
            let text = (fit.synopsis > 0 && !text.is_empty()).then(|| {
                tategaki(text)
                    .face(if lead { Typeface::Serif } else { Typeface::Pencil })
                    .em(px(em * s))
                    .pitch(px(pitch * s))
                    .ink(if lead { c.muted } else { c.fg })
                    .columns(fit.synopsis)
                    .h(column)
                    .w(px(fit.synopsis as f32 * pitch * s))
            });
            let body = div().id(SharedString::from(format!("card-body-{id}"))).flex_1().min_w_0().h(column);
            let body = body.flex().justify_end().overflow_hidden().children(text);
            on_double(body, id, cx, |this, id, window, cx| this.start_synopsis_edit(id, window, cx))
        });
        let keywords = fit.keywords.then(|| {
            let (em, pitch) = cards::SLIP_KEYWORDS;
            let names: SharedString = facts.keywords.join("　").into();
            div()
                .id(SharedString::from(format!("card-kw-{id}")))
                .flex_none()
                .h(column)
                .child(
                    tategaki(names.clone()).em(px(em * s)).pitch(px(pitch * s)).ink(c.muted).columns(1).h(column),
                )
                .tooltip(move |window, cx| widgets::tooltip(names.clone(), cx).build(window, cx))
        });

        div()
            .size_full()
            .flex()
            .flex_col()
            .pt(px((cards::SLIP_EDGE + cards::SLIP_HEAD) * s - 1.0))
            .pb(px(cards::SLIP_TAIL * s))
            .px(px(cards::SLIP_SIDE * s))
            .child(
                div()
                    .flex_none()
                    .h(column)
                    .flex()
                    .flex_row_reverse()
                    .gap(px(cards::SLIP_GAP * s))
                    .child(title)
                    .child(body)
                    .children(keywords),
            )
            .child(
                div()
                    .pt(px(cards::SLIP_FOOT_GAP * s))
                    .flex()
                    .flex_col()
                    .text_size(scale::COUNT * s)
                    .text_color(c.muted)
                    .children(lines),
            )
    }

    fn wide_text(
        &self,
        id: &ItemId,
        facts: &Facts,
        draw: CardDraw,
        editing: bool,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> Div {
        let s = draw.scale;
        let size = (draw.rect.2 / s, draw.rect.3 / s);
        let has_foot = facts.label.is_some() || facts.count.is_some() || facts.status.is_some();
        let fit = cards::wide_face(size, &facts.title, !facts.keywords.is_empty(), facts.custom.is_some(), has_foot);
        let here = editing && self.edits_in_place(draw);

        let icon = div()
            .id(SharedString::from(format!("card-icon-{id}")))
            .flex_none()
            .h(px(cards::WIDE_TITLE.1 * s))
            .flex()
            .items_center()
            .child(Icon::new(facts.icon).size(px(cards::WIDE_ICON.0 * s)).text_color(facts.icon_ink));
        let title: AnyElement = match &self.editing {
            Some(CardEdit::Title { input, .. }) if here => {
                self.title_field(id, input, cx).flex_1().min_w_0().into_any_element()
            }
            _ => {
                let title = div()
                    .id(SharedString::from(format!("card-title-{id}")))
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .line_clamp(fit.title)
                    .text_size(scale::LIST * s)
                    .line_height(px(cards::WIDE_TITLE.1 * s))
                    .face(Typeface::Serif, cx)
                    .text_color(if facts.untitled { c.muted } else { c.fg })
                    .child(facts.title.clone());
                on_double(title, id, cx, |this, id, window, cx| this.start_rename(id, window, cx)).into_any_element()
            }
        };
        let header = div()
            .flex_none()
            .flex()
            .items_start()
            .gap(px(cards::WIDE_ICON.1 * s))
            .child(on_double(icon, id, cx, opens))
            .child(title);

        let body: AnyElement = match &self.editing {
            Some(CardEdit::Synopsis { input, .. }) if here => {
                self.synopsis_field(input, cx).flex_1().min_h_0().mx(px(-6.0)).into_any_element()
            }
            _ => self.picture(id, facts, s, c, cx).unwrap_or_else(|| {
                let (text, lead) = self.card_text(id);
                let text = (fit.synopsis > 0 && !text.is_empty()).then(|| {
                    div()
                        .text_size(scale::BODY * s)
                        .line_height(px(cards::WIDE_SYNOPSIS.1 * s))
                        .face(if lead { Typeface::Serif } else { Typeface::Pencil }, cx)
                        .text_color(if lead { c.muted } else { c.fg.opacity(0.88) })
                        .line_clamp(fit.synopsis)
                        .text_ellipsis()
                        .child(text)
                });
                let body = div().id(SharedString::from(format!("card-body-{id}"))).flex_1().min_h_0();
                let body = body.overflow_hidden().children(text);
                on_double(body, id, cx, |this, id, window, cx| this.start_synopsis_edit(id, window, cx))
            })
            .into_any_element(),
        };

        let line = || div().flex_none().h(px(cards::FOOT.1 * s)).line_height(px(cards::FOOT.1 * s));
        let keywords = fit.keywords.then(|| {
            let names: SharedString = facts.keywords.join("　").into();
            line()
                .id(SharedString::from(format!("card-kw-{id}")))
                .truncate()
                .child(names.clone())
                .tooltip(move |window, cx| widgets::tooltip(names.clone(), cx).build(window, cx))
        });
        let custom = facts.custom.clone().filter(|_| fit.custom).map(|text| line().child(custom_text(id, text)));
        let foot = has_foot.then(|| {
            let count = facts.count.as_ref().map_or("", |n| n.text.as_str());
            let name = facts.status.as_ref().map_or("", |st| st.0.as_str());
            let named = cards::wide_foot_names(size.0, facts.label.is_some(), count, name);
            line()
                .flex()
                .items_center()
                .gap(px(cards::FOOT_GAP * s))
                .children(facts.label.as_ref().map(|l| label_mark(l, s, c)))
                .children(facts.count.as_ref().map(count_text))
                .child(div().flex_1())
                .children(facts.status.as_ref().map(|st| status_text(id, st, named, s, c).flex_none()))
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(cards::WIDE_GAP * s))
            .pt(px((cards::WIDE_EDGE + cards::WIDE_HEAD) * s - 1.0))
            .pb(px(cards::WIDE_TAIL * s))
            .px(px(cards::WIDE_SIDE * s))
            .text_size(scale::COUNT * s)
            .text_color(c.muted)
            .child(header)
            .child(body)
            .children(keywords)
            .children(custom)
            .children(foot)
    }

    /// An image item's card shows its picture where others show the synopsis.
    fn picture(
        &self,
        id: &ItemId,
        facts: &Facts,
        s: f32,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if facts.kind != ItemKind::Image {
            return None;
        }
        let picture: AnyElement = match self.project.update(cx, |m, cx| m.thumb(id, cx))? {
            Thumb::Ready(path) => img(path)
                .debug_selector(|| "card-picture".into())
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            Thumb::Pending => div()
                .debug_selector(|| "card-picture-pending".into())
                .size_full()
                .rounded(px(RADIUS * s))
                .bg(c.hover.opacity(0.5))
                .into_any_element(),
            Thumb::Failed(_) => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(gpui_kit::assets::IconName::Image).size(px(24.0 * s)).text_color(c.muted))
                .into_any_element(),
        };
        let body = div().id(SharedString::from(format!("card-body-{id}"))).flex_1().min_w_0().min_h_0().relative();
        Some(on_double(body.child(picture), id, cx, opens))
    }
}

fn label_mark(label: &Label, s: f32, c: &Chrome) -> Div {
    div()
        .min_w(px(cards::FOOT_DOT * s))
        .flex()
        .items_center()
        .gap(px(cards::FOOT_NAME_GAP * s))
        .when_some(label.color, |d, ink| {
            d.child(div().flex_none().size(px(cards::FOOT_DOT * s)).rounded_full().bg(label_tone(ink, c)))
        })
        .child(div().min_w_0().truncate().child(label.name.clone()))
}

fn count_text(count: &Count) -> Div {
    div()
        .debug_selector(|| "card-count".into())
        .flex_none()
        .whitespace_nowrap()
        .text_color(count.ink)
        .child(count.text.clone())
}

fn custom_text(id: &ItemId, text: SharedString) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!("card-fields-{id}")))
        .debug_selector(|| "card-custom-fields".into())
        .flex_1()
        .min_w_0()
        .truncate()
        .child(text.clone())
        .tooltip(move |window, cx| widgets::tooltip(text.clone(), cx).build(window, cx))
}

fn status_text(
    id: &ItemId,
    (name, rank, count): &(String, usize, usize),
    named: bool,
    s: f32,
    c: &Chrome,
) -> Stateful<Div> {
    let tip = SharedString::from(name.clone());
    div()
        .id(SharedString::from(format!("card-status-{id}")))
        .min_w(px(cards::FOOT_MARK * s))
        .flex()
        .items_center()
        .gap(px(cards::FOOT_NAME_GAP * s))
        .when(*count > 1, |d| {
            let mark = widgets::status_mark(c, *rank, *count, px(cards::FOOT_MARK * s));
            d.child(div().flex_none().child(mark))
        })
        .when(named, |d| d.child(div().min_w_0().truncate().child(name.clone())))
        .when(!named, |d| d.tooltip(move |window, cx| widgets::tooltip(tip.clone(), cx).build(window, cx)))
}

/// The bar where dropped cards would land, its middle at `x`.
pub(super) fn drop_bar(x: f32, y: f32, h: f32, c: &Chrome) -> Div {
    div().absolute().left(px(x - 1.5)).top(px(y)).w(px(3.0)).h(px(h)).rounded_full().bg(c.accent)
}

/// The cards to draw on a board that scrolls: those in sight and the one at
/// `keep`, which is being written on. A system that reads the window out needs
/// `all` of them in it.
pub(super) fn drawn(rects: &[Rect], scrolled: f32, height: f32, keep: Option<usize>, all: bool) -> Vec<usize> {
    if all {
        return (0..rects.len()).collect();
    }
    let mut shown = cards::cards_in_sight(rects, scrolled, height);
    if let Some(i) = keep.filter(|i| !shown.contains(i)) {
        shown.push(i);
    }
    shown
}
