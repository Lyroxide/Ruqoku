
use std::time::{Duration, Instant};

use gpui_kit::accesskit::Live;
use gpui_kit::base::TooltipDefaults;
use gpui_kit::{
    Anchor, AnyElement, AnyWindowHandle, App, AppContext, Context, Empty, Entity, EventEmitter, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Pixels, Render, Role, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Task, Window, anchored, deferred, div, point, prelude::*, px, relative,
};

use ruqoku_core::cards::text_standin;
use ruqoku_core::comments::{Comment, Kind, Target};
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::keymap::Platform;
use ruqoku_core::links::Reach;
use ruqoku_core::memos::{self, MemoRef};
use ruqoku_core::project::{CustomValue, Item, ItemId, Manifest, TextKind, WritingMode, display_title};
use ruqoku_core::timestamp;
use ruqoku_editor::{Meant, NameAt, Translate, Typeface, Typeset};

use crate::inspector::paper::{CarriedMemo, Lift, gist, sheet};
use crate::inspector::quoted;
use crate::project::ProjectModel;
use crate::scale::TypeScale;
use crate::theme::{chrome, parse_hex};
use crate::widgets;

const OPENING_CHARS: usize = 160;
/// How much of a memo the card shows.
const MEMO_CHARS: usize = 40;

const LINGER: Duration = Duration::from_millis(300);

const GAP: f32 = 4.0;

const MARGIN: f32 = 8.0;

const WIDTH: f32 = 320.0;
const MAX_HEIGHT: f32 = 420.0;

/// What a name's card says about one of its pages.
#[derive(Clone, Debug, PartialEq)]
pub struct PageSummary {
    pub page: ItemId,
    pub title: String,
    /// How the title reads.
    pub reading: Option<String>,
    /// The page's other names.
    pub aliases: Vec<String>,
    /// The label's name and its `#RRGGBB` colour.
    pub label: Option<(String, String)>,
    /// The status's name, its place among the project's statuses and how
    /// many there are.
    pub status: Option<(String, usize, usize)>,
    /// Each custom field the page has a value for, by name, in the
    /// project's order.
    pub fields: Vec<(String, String)>,
    pub text: PageText,
    /// The start of each memo on the page that has something on it, and its
    /// place among them.
    pub memos: Vec<(usize, String)>,
}

/// What stands for a page's text on its card.
#[derive(Clone, Debug, PartialEq)]
pub enum PageText {
    /// Still being read.
    Loading,
    Synopsis(String),
    /// The page has no synopsis: the first lines of its text.
    Opening(String),
    /// Neither.
    None,
}

impl PageSummary {
    /// What `item`, page `page`, holds in memory. Its text is still to be
    /// read.
    pub fn of(page: &ItemId, item: &Item, manifest: &Manifest, lang: Lang) -> PageSummary {
        let label = item.label.as_deref().and_then(|id| manifest.label(id)).map(|l| (l.name.clone(), l.color.clone()));
        let status = item.status.as_deref().and_then(|id| {
            let rank = manifest.statuses.iter().position(|s| s.id == id)?;
            Some((manifest.statuses[rank].name.clone(), rank, manifest.statuses.len()))
        });
        let fields = manifest
            .custom_fields
            .iter()
            .filter_map(|f| {
                let value = match item.custom_value(f)? {
                    CustomValue::Text(s) => s,
                    CustomValue::Number(n) => n.format_grouped(),
                    CustomValue::Date(d) => timestamp::format_day(d),
                    CustomValue::Checkbox(true) => "✓".to_string(),
                    CustomValue::Checkbox(false) => return None,
                    CustomValue::Choice(id) => f.option(&id)?.name.clone(),
                };
                Some((f.name.clone(), value))
            })
            .collect();
        PageSummary {
            page: page.clone(),
            title: display_title(item, lang),
            reading: item.names.reading.clone(),
            aliases: item.names.aliases.iter().map(|a| a.text.clone()).collect(),
            label,
            status,
            fields,
            text: PageText::Loading,
            memos: Vec::new(),
        }
    }
}

fn memos_in(notes: &str, lang: Lang) -> Vec<(usize, String)> {
    let parts = notes.split(memos::SEPARATOR).enumerate();
    let found = parts.filter_map(|(i, part)| {
        let memo = memos::parse(part);
        let pictures = !memo.images.is_empty();
        (pictures || !memo.text.trim().is_empty()).then(|| (i, gist(memo.text, pictures, MEMO_CHARS, lang)))
    });
    found.collect()
}

/// What brought a card up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShownBy {
    /// The pointer resting on the name: the card goes once the pointer has
    /// left both.
    Pointer,
    /// The command for the name at the caret: the card stays until a key
    /// is pressed or a click lands elsewhere.
    Caret,
}

/// What a link's card says of where the link points.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkEnd {
    pub target: Target,
    pub reach: Reach,
    /// The title of the document it points at, or into.
    pub title: String,
    /// The note it points at, once read.
    pub note: Option<Comment>,
}

pub enum NameCardEvent {
    /// The writer chose a page on the card, to open it in the other pane.
    Open(ItemId),
    /// The writer chose the note a link points at, to go to it in the
    /// other pane.
    Follow(Target),
    /// The writer wants to see on the band where the page's names are.
    Trace(ItemId),
    /// The writer chose one of the page's memos, to lay it on the text.
    TakeMemo(MemoRef),
    /// A key closed the card.
    Dismissed,
}

pub struct NameCard {
    project: Entity<ProjectModel>,
    window: AnyWindowHandle,
    state: State,
    closed_at: Option<Instant>,
    keys: Option<Subscription>,
    /// The band and the memos on the text are there, which they aren't in
    /// focus mode.
    band: bool,
}

enum State {
    Hidden,
    Waiting {
        at: Meant,
        _show: Task<()>,
    },
    Shown(Box<Shown>),
}

struct Shown {
    at: Meant,
    by: ShownBy,
    pages: Vec<PageSummary>,
    link: Option<LinkEnd>,
    on_name: bool,
    on_card: bool,
    closing: Option<Task<()>>,
    _read: Task<()>,
}

fn same(a: &Meant, b: &Meant) -> bool {
    match (a, b) {
        (Meant::Name(a), Meant::Name(b)) => (a.start, a.end) == (b.start, b.end) && a.names == b.names,
        (Meant::Link(a), Meant::Link(b)) => (a.start, a.end, &a.note) == (b.start, b.end, &b.note),
        _ => false,
    }
}

impl EventEmitter<NameCardEvent> for NameCard {}

impl NameCard {
    pub fn new(project: Entity<ProjectModel>, window: &Window) -> Self {
        let window = window.window_handle();
        NameCard { project, window, state: State::Hidden, closed_at: None, keys: None, band: true }
    }

    pub fn has_band(&mut self, band: bool) {
        self.band = band;
    }

    /// Whether the card is currently shown on screen.
    pub fn is_shown(&self) -> bool {
        matches!(self.state, State::Shown(_))
    }

    /// Whether the card is shown or waiting to appear.
    pub fn is_active(&self) -> bool {
        !matches!(self.state, State::Hidden)
    }

    /// What brought the card up and the pages on it, while it is up.
    pub fn shown(&self) -> Option<(ShownBy, &[PageSummary])> {
        match &self.state {
            State::Shown(s) => Some((s.by, &s.pages)),
            State::Hidden | State::Waiting { .. } => None,
        }
    }

    /// Where the link the card is up for points.
    pub fn link(&self) -> Option<&LinkEnd> {
        match &self.state {
            State::Shown(s) => s.link.as_ref(),
            State::Hidden | State::Waiting { .. } => None,
        }
    }

    /// The pointer came to rest on `at`, an underlined link or name, or
    /// left the one it rested on (`None`).
    pub fn pointed(&mut self, at: Option<Meant>, cx: &mut Context<Self>) {
        let Some(at) = at else {
            match &mut self.state {
                State::Waiting { .. } => self.state = State::Hidden,
                State::Shown(s) => s.on_name = false,
                State::Hidden => {}
            }
            self.linger(cx);
            return;
        };
        match &mut self.state {
            State::Shown(s) if same(&s.at, &at) => {
                s.on_name = true;
                s.closing = None;
                return;
            }
            State::Waiting { at: waiting, .. } if same(waiting, &at) => return,
            _ => {}
        }
        let defaults = TooltipDefaults::global(cx);
        let now = cx.background_executor().now();
        let recent = self.closed_at.is_some_and(|t| now.duration_since(t) < defaults.grace_period());
        if recent || matches!(self.state, State::Shown(_)) {
            self.show(at, ShownBy::Pointer, cx);
            return;
        }
        let delay = defaults.show_delay();
        let show = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |card, cx| {
                if let State::Waiting { at, .. } = std::mem::replace(&mut card.state, State::Hidden) {
                    card.show(at, ShownBy::Pointer, cx);
                }
            });
        });
        self.state = State::Waiting { at, _show: show };
    }

    /// Shows the card for `at`, the link or name at the caret, beside the caret.
    pub fn show_at_caret(&mut self, at: Meant, cx: &mut Context<Self>) {
        self.show(at, ShownBy::Caret, cx);
    }

    /// Takes the card away, or stops waiting to show it.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if let State::Shown(_) = std::mem::replace(&mut self.state, State::Hidden) {
            self.closed_at = Some(cx.background_executor().now());
            cx.notify();
        }
        self.keys = None;
    }

    fn show(&mut self, at: Meant, by: ShownBy, cx: &mut Context<Self>) {
        let (pages, link) = match &at {
            Meant::Name(name) => (self.summaries(name, cx), None),
            Meant::Link(link) => {
                let (end, pages) = self.link_end(&link.target, cx);
                (pages, Some(end))
            }
        };
        if pages.is_empty() && link.is_none() {
            self.close(cx);
            return;
        }
        let read = self.read_texts(&pages, cx);
        let on_name = by == ShownBy::Pointer;
        let shown = Shown { at, by, pages, link, on_name, on_card: false, closing: None, _read: read };
        self.state = State::Shown(Box::new(shown));
        if self.keys.is_none() {
            let (card, handle) = (cx.entity().downgrade(), self.window);
            self.keys = Some(cx.intercept_keystrokes(move |ev, window, cx| {
                if window.window_handle() != handle || ev.keystroke.is_modifier_key() {
                    return;
                }
                let Some(card) = card.upgrade() else { return };
                card.update(cx, |card, cx| {
                    card.close(cx);
                    cx.emit(NameCardEvent::Dismissed);
                });
                if ev.keystroke.key == "escape" && !ev.keystroke.modifiers.modified() {
                    cx.stop_propagation();
                }
            }));
        }
        cx.notify();
    }

    fn link_end(&self, target: &Target, cx: &mut Context<Self>) -> (LinkEnd, Vec<PageSummary>) {
        let (reach, note) = self.project.update(cx, |m, cx| m.end_of(target, cx));
        let p = self.project.read(cx).project();
        let lang = cx.lang();
        let item = p.item(target.doc());
        let title = item.map(|it| display_title(it, lang)).unwrap_or_default();
        let pages = match (reach, target, item) {
            (Reach::Whole, Target::Document(doc), Some(it)) => vec![PageSummary::of(doc, it, p.manifest(), lang)],
            _ => Vec::new(),
        };
        (LinkEnd { target: target.clone(), reach, title, note }, pages)
    }

    fn link_part(&self, end: &LinkEnd, by: ShownBy, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = chrome(cx);
        let lang = cx.lang();
        let say = |id: &'static str, text: String| div().id(id).role(Role::Label).aria_value(text.clone()).child(text);
        match end.reach {
            Reach::Trashed => {
                let text = lang.t_args("link.trashed", &[("title", &end.title)]);
                return Some(say("broken", text).ui_body().text_color(c.warning).into_any_element());
            }
            Reach::Gone => {
                return Some(say("broken", lang.t("link.gone")).ui_body().text_color(c.warning).into_any_element());
            }
            Reach::Whole => {}
        }
        let note = end.note.as_ref()?;
        let target = end.target.clone();
        let quote = say("quote", quoted(&note.quote, lang)).ui_body().line_height(relative(1.7));
        let quote = if by == ShownBy::Caret { widgets::announce(quote, Live::Polite) } else { quote };
        let open = lang.t("cards.open_other_pane");
        let follow = widgets::text_link("follow", lang.t("inspector.follow_link"), &c)
            .debug_selector(|| "name-card-follow".into())
            .role(Role::Link)
            .ml(px(-6.0))
            .tooltip(move |window, cx| widgets::tooltip(open.clone(), cx).build(window, cx))
            .on_click(cx.listener(move |card, _, _, cx| {
                cx.emit(NameCardEvent::Follow(target.clone()));
                card.close(cx);
            }));
        let state = match note.kind {
            Kind::Foreshadowing { paid_off: true } => Some(lang.t("inspector.paid_off_badge")),
            Kind::Foreshadowing { paid_off: false } => Some(lang.t("inspector.foreshadowing_open")),
            _ => None,
        };
        let kind = match note.kind {
            Kind::Foreshadowing { .. } => lang.t("comment.kind_foreshadowing"),
            Kind::Revision { .. } => lang.t("comment.kind_revision"),
            Kind::Link(_) => lang.t("inspector.link"),
            Kind::Illustration(_) => lang.t("illustration.kind"),
        };
        let place = [Some(kind), state, Some(end.title.clone())].into_iter().flatten().collect::<Vec<_>>().join("　");
        let body = (!note.body.is_empty()).then(|| say("body", note.body.clone()).ui_body().line_clamp(6));
        Some(
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(5.0))
                .child(say("place", place).ui_count().text_color(c.muted))
                .child(quote)
                .children(body)
                .child(follow)
                .into_any_element(),
        )
    }

    fn summaries(&self, at: &NameAt, cx: &App) -> Vec<PageSummary> {
        let p = self.project.read(cx).project();
        let lang = cx.lang();
        at.pages().iter().filter_map(|id| Some(PageSummary::of(id, p.item(id)?, p.manifest(), lang))).collect()
    }

    fn read_texts(&self, pages: &[PageSummary], cx: &mut Context<Self>) -> Task<()> {
        let m = self.project.read(cx);
        let p = m.project();
        let lang = cx.lang();
        let jobs: Vec<_> = pages
            .iter()
            .map(|s| {
                let id = &s.page;
                let (synopsis, notes) = (p.plain_file(id, TextKind::Synopsis), p.plain_file(id, TextKind::Notes));
                let (open, body) = match (p.is_document(id), m.open_doc(id)) {
                    (false, _) => (None, None),
                    (true, Some(doc)) => (Some(text_standin(doc.read(cx).doc(), OPENING_CHARS)), None),
                    (true, None) => (None, Some(p.body_file(id))),
                };
                (id.clone(), synopsis, notes, open, body)
            })
            .collect();
        let read = cx.background_spawn(async move {
            jobs.into_iter()
                .map(|(id, synopsis, notes, open, body)| {
                    let memos = memos_in(&notes.read().unwrap_or_default(), lang);
                    let synopsis = synopsis.read().unwrap_or_default();
                    if !synopsis.trim().is_empty() {
                        return (id, PageText::Synopsis(synopsis.trim().to_string()), memos);
                    }
                    let opening =
                        open.or_else(|| body.and_then(|f| f.read().ok()).map(|b| text_standin(&b.doc, OPENING_CHARS)));
                    let text = opening.filter(|s| !s.trim().is_empty()).map_or(PageText::None, PageText::Opening);
                    (id, text, memos)
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let texts = read.await;
            let _ = this.update(cx, |card, cx| {
                let State::Shown(s) = &mut card.state else { return };
                for (id, text, memos) in texts {
                    if let Some(page) = s.pages.iter_mut().find(|p| p.page == id) {
                        (page.text, page.memos) = (text, memos);
                    }
                }
                cx.notify();
            });
        })
    }

    fn hover_card(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if let State::Shown(s) = &mut self.state {
            s.on_card = hovered;
        }
        self.linger(cx);
    }

    fn linger(&mut self, cx: &mut Context<Self>) {
        let State::Shown(s) = &mut self.state else { return };
        if s.by == ShownBy::Caret || s.on_name || s.on_card {
            s.closing = None;
            return;
        }
        if s.closing.is_none() {
            s.closing = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(LINGER).await;
                let _ = this.update(cx, |card, cx| card.close(cx));
            }));
        }
    }

    /// How often the Manuscript names a page, and whether it is still being
    /// looked for.
    fn uses(&self, page: &ItemId, cx: &mut App) -> (usize, bool) {
        let casts = self.project.update(cx, |m, cx| m.appearances_of(page, cx));
        let m = self.project.read(cx);
        let written = casts.iter().filter(|(doc, _)| m.project().in_manuscript(doc));
        (written.map(|(_, cast)| cast.places(page).len()).sum(), m.finding_names())
    }

    /// What can be done from the card: open the page, and see on the band
    /// where it is named.
    fn ways(&self, i: usize, p: &PageSummary, named: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let c = chrome(cx);
        let lang = cx.lang();
        let (page, traced) = (p.page.clone(), p.page.clone());
        let beside = lang.t("cards.open_other_pane");
        let open = widgets::text_link("open", lang.t("name_page.open"), &c)
            .debug_selector(move || format!("name-card-open-{i}"))
            .role(Role::Link)
            .aria_description(p.title.clone())
            .tooltip(move |window, cx| widgets::tooltip(beside.clone(), cx).build(window, cx))
            .on_click(cx.listener(move |card, _, _, cx| {
                cx.emit(NameCardEvent::Open(page.clone()));
                card.close(cx);
            }));
        let (n, looking) = if named && self.band { self.uses(&p.page, cx) } else { (0, false) };
        let trace = (n > 0 || looking).then(|| {
            let held = if widgets::key_platform(cx) == Platform::Mac { "⌘" } else { "Ctrl" };
            let hint = lang.t_args("name_card.hold", &[("key", held)]);
            let count = (n > 0).then(|| {
                let count = lang.t_args("name_card.uses", &[("n", &i18n::format_int(n))]);
                div().ui_small().text_color(c.muted).child(count)
            });
            widgets::text_link("trace", lang.t("name_card.on_band"), &c)
                .debug_selector(move || format!("name-card-trace-{i}"))
                .aria_description(hint.clone())
                .children(count)
                .child(widgets::key_cap(held, &c, 18.0))
                .tooltip(move |window, cx| widgets::tooltip(hint.clone(), cx).build(window, cx))
                .on_click(cx.listener(move |card, _, _, cx| {
                    cx.emit(NameCardEvent::Trace(traced.clone()));
                    card.close(cx);
                }))
        });
        div().flex().flex_wrap().ml(px(-6.0)).child(open).children(trace)
    }

    /// The page's memos. A click lays one on the text, and a drag does so at
    /// a place.
    fn memos(&self, i: usize, p: &PageSummary, cx: &mut Context<Self>) -> Option<AnyElement> {
        if p.memos.is_empty() || !self.band {
            return None;
        }
        let c = chrome(cx);
        let out = cx.t("tree.memo_out");
        let slips = p.memos.iter().enumerate().map(|(k, (index, start))| {
            let memo = MemoRef::new(p.page.clone(), *index);
            let (carried, tip, ground) = (memo.clone(), out.clone(), c.memo_top);
            let slip = div()
                .id(("memo", k))
                .debug_selector(move || format!("name-card-memo-{i}-{k}"))
                .role(Role::Button)
                .aria_label(start.clone())
                .aria_description(out.clone())
                .cursor_grab()
                .px(px(10.0))
                .py(px(7.0))
                .ui_body()
                .line_height(px(24.0))
                .face(Typeface::Pencil, cx)
                .child(start.clone());
            sheet(slip, Lift::Card, false, &c)
                .hover(move |d| d.bg(ground))
                .tooltip(move |window, cx| widgets::tooltip(tip.clone(), cx).build(window, cx))
                .on_drag(CarriedMemo(carried), |_, _, _, cx| cx.new(|_| Empty))
                .on_click(cx.listener(move |card, _, _, cx| {
                    cx.emit(NameCardEvent::TakeMemo(memo.clone()));
                    card.close(cx);
                }))
        });
        let slips: Vec<_> = slips.collect();
        Some(div().flex().flex_col().gap(px(6.0)).mt(px(2.0)).mb(px(4.0)).children(slips).into_any_element())
    }

    fn page(
        &self,
        i: usize,
        p: &PageSummary,
        named: bool,
        by: ShownBy,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let c = chrome(cx);
        let lang = cx.lang();
        let line = |id: &'static str, text: String| div().id(id).role(Role::Label).aria_value(text.clone()).child(text);
        let title = line("title", p.title.clone()).min_w_0().ui_title().face(Typeface::Serif, cx);
        let title = if by == ShownBy::Caret && i == 0 { widgets::announce(title, Live::Polite) } else { title };
        let head = div()
            .flex()
            .items_baseline()
            .gap(px(8.0))
            .child(title)
            .children(p.reading.clone().map(|r| line("reading", r).flex_none().ui_count().text_color(c.muted)));
        let aliases = (!p.aliases.is_empty()).then(|| {
            let (name, list) = (lang.t("inspector.aliases"), p.aliases.join(&lang.t("common.list_sep")));
            div()
                .id("aliases")
                .role(Role::Label)
                .aria_value(format!("{name}: {list}"))
                .ui_small()
                .text_color(c.muted)
                .child(list)
        });
        let label = p.label.clone().map(|(name, color)| {
            let dot = parse_hex(&color).map_or(c.muted, |color| c.label(color));
            div()
                .id("label")
                .role(Role::Label)
                .aria_value(name.clone())
                .flex()
                .items_center()
                .gap_1()
                .min_w_0()
                .child(div().size(px(8.0)).flex_none().rounded_full().bg(dot))
                .child(div().min_w_0().truncate().child(name))
        });
        let status = p.status.clone().map(|(name, rank, count)| {
            div().id("status").role(Role::Label).aria_value(name.clone()).child(widgets::status_pill(
                &c,
                name,
                rank,
                count,
                px(12.0),
            ))
        });
        let marks = (label.is_some() || status.is_some())
            .then(|| div().flex().items_center().gap_3().ui_small().children(label).children(status));
        let text = match &p.text {
            PageText::Synopsis(s) => Some((s.clone(), c.fg, 6)),
            PageText::Opening(s) => Some((s.clone(), c.muted, 4)),
            PageText::Loading | PageText::None => None,
        }
        .map(|(s, ink, lines)| {
            line("text", s).ui_body().line_height(relative(1.7)).text_color(ink).line_clamp(lines)
        });
        let fields = (!p.fields.is_empty()).then(|| {
            div().flex().flex_col().gap_0p5().ui_small().children(p.fields.iter().enumerate().map(
                |(k, (name, value))| {
                    div()
                        .id(("field", k))
                        .role(Role::Label)
                        .aria_value(format!("{name}: {value}"))
                        .flex()
                        .gap_2()
                        .child(div().w(px(88.0)).flex_none().truncate().text_color(c.muted).child(name.clone()))
                        .child(div().flex_1().min_w_0().child(value.clone()))
                },
            ))
        });
        div()
            .id(("page", i))
            .role(Role::Group)
            .aria_label(p.title.clone())
            .flex()
            .flex_col()
            .gap(px(5.0))
            .when(i > 0, |d| d.pt(px(10.0)).border_t_1().border_color(c.border))
            .child(head)
            .children(aliases)
            .children(text)
            .children(marks)
            .children(fields)
            .children(self.memos(i, p, cx))
            .child(self.ways(i, p, named, cx))
    }
}

impl Render for NameCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let holder = div().absolute();
        let State::Shown(s) = &self.state else { return holder };
        let (at, by, link) = (s.at.clone(), s.by, s.link.clone());
        let pages: Vec<PageSummary> = s.pages.clone();
        let c = chrome(cx);
        let label = match (&at, &link) {
            (_, Some(end)) => {
                let to = match &end.note {
                    Some(n) => {
                        let quote = quoted(&n.quote, cx.lang());
                        cx.t_args("link.to_note", &[("quote", &quote), ("title", &end.title)])
                    }
                    None => end.title.clone(),
                };
                cx.t_args("name_card.link", &[("target", &to)])
            }
            (Meant::Name(n), None) => {
                let name = n.names.first().map(|n| n.text.clone()).unwrap_or_default();
                cx.t_args("name_card.about", &[("name", &name)])
            }
            (Meant::Link(_), None) => String::new(),
        };
        let view = window.viewport_size();
        let a = at.anchor();
        let room = |before: Pixels, after: Pixels| before.max(after) - px(GAP + MARGIN);
        let (corner, anchor, offset, width, height) = match at.mode() {
            WritingMode::Horizontal => {
                let height = room(a.top(), view.height - a.bottom()).min(px(MAX_HEIGHT));
                (Anchor::BottomLeft, Anchor::TopLeft, point(px(0.0), px(GAP)), px(WIDTH), height)
            }
            WritingMode::Vertical => {
                let width = room(a.left(), view.width - a.right()).min(px(WIDTH));
                let height = (view.height - px(2.0 * MARGIN)).min(px(MAX_HEIGHT));
                (Anchor::TopLeft, Anchor::TopRight, point(px(-GAP), px(0.0)), width, height)
            }
        };
        let named = matches!(at, Meant::Name(_));
        let mut shown = Vec::new();
        for (i, p) in pages.iter().enumerate() {
            shown.push(self.page(i, p, named, by, cx).into_any_element());
        }
        let link = link.and_then(|end| self.link_part(&end, by, cx));
        let panel = div()
            .id("name-card")
            .debug_selector(|| "name-card".into())
            .role(Role::Group)
            .aria_label(SharedString::from(label))
            .occlude()
            .w(width)
            .max_h(height)
            .overflow_y_scroll()
            .px(px(15.0))
            .py(px(13.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .on_hover(cx.listener(|card, hovered: &bool, _, cx| card.hover_card(*hovered, cx)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|card, _, _, cx| card.close(cx)))
            .children(link)
            .children(shown);
        let panel = widgets::lifted(panel, &c);
        holder.child(
            deferred(
                anchored()
                    .attach(a, corner)
                    .anchor(anchor)
                    .offset(offset)
                    .snap_to_window_with_margin(px(MARGIN))
                    .child(panel),
            )
            .with_priority(1),
        )
    }
}
