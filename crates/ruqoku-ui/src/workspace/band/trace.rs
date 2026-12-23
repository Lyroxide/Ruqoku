//! Where a name appears. While the writer holds the secondary modifier over a
//! name in the text, or has asked for one from its card, the band keeps only
//! the lines it is in, and says how many there are.

use std::cmp::Ordering;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::IconName;
use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement, IntoElement, ParentElement, Role,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use ruqoku_core::appearances::Cast;
use ruqoku_core::doc::Pos;
use ruqoku_core::i18n;
use ruqoku_core::keymap::{Keys, Platform};
use ruqoku_core::project::{ItemId, display_title};
use ruqoku_editor::{Translate, Typeface, Typeset};

use super::book::Book;
use super::readout::{PAD, SIDE, on_band, pill};
use super::strip::Band;
use crate::project::ProjectModel;
use crate::scale::TypeScale;
use crate::theme::Chrome;
use crate::widgets::{self, IconButton};

/// How near a place has to be for the pointer to mean it.
const NEAR: f32 = 14.0;

/// One place a name is written.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Use {
    pub scene: usize,
    pub at: Range<Pos>,
    /// The line of the scene it is on.
    pub line: usize,
}

/// Every place in the Manuscript that names a page, by its title or by any
/// other of its names, in reading order.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Uses {
    pub title: String,
    pub list: Vec<Use>,
    /// In how many scenes.
    pub scenes: usize,
}

impl Uses {
    fn of(book: &Book, page: &ItemId, title: String, casts: &[(ItemId, Arc<Cast>)]) -> Uses {
        let mut list = Vec::new();
        for (doc, cast) in casts {
            let Some(scene) = book.scene_of(doc) else { continue };
            let lines = &book.scenes[scene].lines;
            list.extend(cast.places(page).iter().map(|p| {
                let at = p.text_range();
                Use { scene, line: lines.line_of(at.start), at }
            }));
        }
        Uses::sorted(title, list)
    }

    fn sorted(title: String, mut list: Vec<Use>) -> Uses {
        list.sort_by_key(|u| (u.scene, u.at.start));
        let scenes = list.chunk_by(|a, b| a.scene == b.scene).count();
        Uses { title, list, scenes }
    }

    fn in_scene(&self, scene: usize) -> &[Use] {
        let from = self.list.partition_point(|u| u.scene < scene);
        let to = self.list.partition_point(|u| u.scene <= scene);
        &self.list[from..to]
    }

    pub fn count_in(&self, scene: usize) -> usize {
        self.in_scene(scene).len()
    }

    /// Whether a bar that stands for `lines` of a scene has it.
    pub fn on_bar(&self, scene: usize, lines: &Range<usize>) -> bool {
        self.in_scene(scene).iter().any(|u| lines.contains(&u.line))
    }

    /// The one nearest a point of the band, if any is near it.
    pub fn near(&self, x: f32, book: &Book) -> Option<&Use> {
        let far = |u: &Use| Some((book.plan.at(u.scene, u.line as f32 + 0.5)? - x).abs());
        let nearest = self.list.iter().filter_map(|u| Some((far(u)?, u)));
        nearest.min_by(|a, b| a.0.total_cmp(&b.0)).filter(|(far, _)| *far < NEAR).map(|(_, u)| u)
    }

    /// The one the caret is in or at an end of. Between two that touch it is
    /// the second, which is where a step to that one leaves the caret.
    pub fn at(&self, caret: (usize, Pos)) -> Option<usize> {
        let begun = self.list.partition_point(|u| (u.scene, u.at.start) <= caret);
        begun.checked_sub(1).filter(|&i| self.list[i].scene == caret.0 && caret.1 <= self.list[i].at.end)
    }

    /// The next one after the caret, or the one before it, going round at the
    /// ends of the book.
    pub fn step(&self, caret: Option<(usize, Pos)>, forward: bool) -> Option<&Use> {
        let count = self.list.len();
        if count == 0 {
            return None;
        }
        let round = |i: usize| if forward { (i + 1) % count } else { (i + count - 1) % count };
        let i = match caret.map(|c| (self.at(c), c)) {
            None => if forward { 0 } else { count - 1 },
            Some((Some(on), _)) => round(on),
            Some((None, c)) => {
                let after = self.list.partition_point(|u| (u.scene, u.at.start).cmp(&c) == Ordering::Less);
                if forward { after % count } else { (after + count - 1) % count }
            }
        };
        self.list.get(i)
    }
}

/// The name the band shows, and what was found for it.
#[derive(Default)]
pub(super) struct Tracing {
    /// Under the pointer, with the modifier held.
    held: Option<ItemId>,
    /// Asked for on the name's card, until Escape.
    kept: Option<ItemId>,
    found: Option<Found>,
}

struct Found {
    book: Rc<Book>,
    page: ItemId,
    title: String,
    casts: Arc<[(ItemId, Arc<Cast>)]>,
    uses: Rc<Uses>,
}

impl Tracing {
    pub fn hold(&mut self, page: Option<ItemId>) {
        self.held = page;
    }

    /// Keeps `page`, or lets it go when it is the one kept already.
    pub fn keep(&mut self, page: Option<ItemId>) {
        self.held = None;
        self.kept = page.filter(|p| self.kept.as_ref() != Some(p));
    }

    /// Only shown until the modifier is let go.
    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }

    /// The page whose names are shown; none once it has gone to the Trash.
    pub fn page(&self, project: &Entity<ProjectModel>, cx: &App) -> Option<ItemId> {
        let p = project.read(cx).project();
        let there = |id: &&ItemId| p.item(id).is_some() && !p.in_trash(id);
        self.held.as_ref().or(self.kept.as_ref()).filter(there).cloned()
    }

    pub fn uses(&mut self, project: &Entity<ProjectModel>, book: &Rc<Book>, cx: &mut App) -> Option<Rc<Uses>> {
        let page = self.page(project, cx)?;
        let casts = project.update(cx, |m, cx| m.appearances_of(&page, cx));
        let lang = cx.lang();
        let title = project.read(cx).project().item(&page).map(|it| display_title(it, lang)).unwrap_or_default();
        let same = |f: &&Found| {
            Rc::ptr_eq(&f.book, book) && f.page == page && f.title == title && Arc::ptr_eq(&f.casts, &casts)
        };
        if let Some(found) = self.found.as_ref().filter(same) {
            return Some(found.uses.clone());
        }
        let uses = Rc::new(Uses::of(book, &page, title.clone(), &casts));
        self.found = Some(Found { book: book.clone(), page, title, casts, uses: uses.clone() });
        Some(uses)
    }
}

/// What a click does while the modifier is held.
pub(super) fn held_key(cx: &App) -> &'static str {
    if widgets::key_platform(cx) == Platform::Mac { "band.open_held_mac" } else { "band.open_held" }
}

impl Band {
    /// Stands where the readouts do while a name is shown: which one, how
    /// often it appears, and the way from one place to the next.
    pub(super) fn count_box(
        &self,
        uses: &Uses,
        caret: Option<(usize, Pos)>,
        right: bool,
        slim: bool,
        c: &Chrome,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lang = cx.lang();
        let held = self.is_held();
        let row = || div().h(px(if slim { 24.0 } else { 26.0 })).flex().items_center().whitespace_nowrap();
        let on = caret.filter(|_| !held).and_then(|at| uses.at(at)).map(|i| i18n::format_int(i + 1));
        let none = uses.list.is_empty();
        let looking = none && self.project().read(cx).finding_names();
        // On a thin band it stands beside the name, which needs the room.
        let count = |short: bool| {
            if looking || none && !short {
                return lang.t(if looking { "band.looking" } else { "band.unused" });
            }
            let n = i18n::format_int(uses.list.len());
            let scenes = lang.t_args("band.scenes", &[("n", &i18n::format_int(uses.scenes))]);
            match (&on, short) {
                (Some(i), false) => lang.t_args("band.use_of", &[("i", i), ("n", &n), ("scenes", &scenes)]),
                (Some(i), true) => lang.t_args("band.use_of_short", &[("i", i), ("n", &n)]),
                (None, false) => lang.t_args("band.uses", &[("n", &n), ("scenes", &scenes)]),
                (None, true) => lang.t_args("band.uses_short", &[("n", &n)]),
            }
        };
        let said = lang.t_args("band.scene", &[("title", &uses.title), ("rest", &count(false))]);
        let count = count(slim);
        let name = div().max_w_full().truncate().face(Typeface::SerifBold, cx).child(uses.title.clone());
        let name = if slim { name.text_size(crate::scale::PANEL) } else { name.ui_heading() };
        let step = |id: &'static str, forward: bool, cx: &mut Context<Self>| {
            // The text goes on to the left when it is bound on the right.
            let icon = if forward == right { IconName::ChevronLeft } else { IconName::ChevronRight };
            let key = if forward { "band.next_use" } else { "band.previous_use" };
            widgets::mini_icon(id)
                .debug_selector(move || id.into())
                .text_color(c.obi_ink)
                .on_click(cx.listener(move |b, _, window, cx| b.step_use(forward, window, cx)))
                .icon_tip(icon, lang.t(key))
        };
        let platform = widgets::key_platform(cx);
        let ways = if held {
            row().child(lang.t(held_key(cx)))
        } else {
            let end = pill(widgets::text_button("band-trace-end", lang.t("band.end_trace")), c)
                .debug_selector(|| "band-trace-end".into())
                .flex()
                .items_center()
                .gap(px(6.0))
                .on_click(cx.listener(|b, _, window, cx| b.end_trace(window, cx)));
            let on = Chrome { raised: c.obi, ..on_band(c) };
            let cap = Keys::parse("escape", platform).ok().map(|k| widgets::key_caps_sized(&k, platform, &on, 18.0));
            let end = end.children(cap);
            let steps = (!none).then(|| {
                let (back, on) = (step("band-previous-use", false, cx), step("band-next-use", true, cx));
                let steps = div().flex().ml(px(-6.0)).mr(px(6.0));
                // The way the text goes on is on the side it goes on to.
                if right { steps.child(on).child(back) } else { steps.child(back).child(on) }
            });
            row().children(steps).child(end)
        };
        let count = row().flex_none().child(count);
        let text = div()
            .id("band-trace")
            .debug_selector(|| "band-trace".into())
            .role(Role::Status)
            .aria_label(said)
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(SIDE + PAD))
            .right(px(SIDE - PAD))
            .flex()
            .flex_col()
            .justify_center()
            .items_start()
            .ui_small();
        let text = widgets::announce(text, gpui_kit::accesskit::Live::Polite);
        if slim {
            let first = div().max_w_full().flex().items_center().gap(px(10.0)).child(name.min_w_0()).child(count);
            text.child(first).child(ways).into_any_element()
        } else {
            text.child(name.line_height(px(28.0))).child(count).child(ways).into_any_element()
        }
    }

    pub(super) fn step_use(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((uses, book)) = self.shown_uses(cx) else { return };
        let Some(to) = uses.step(self.caret(), forward) else { return };
        self.go_to(book.scenes[to.scene].id.clone(), Some(to.at.start), true, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(scene: usize, para: usize, off: usize) -> Use {
        Use { scene, at: Pos::new(para, off)..Pos::new(para, off + 6), line: para }
    }

    fn uses() -> Uses {
        Uses::sorted("東京".into(), vec![at(2, 0, 0), at(0, 3, 9), at(0, 1, 0)])
    }

    #[test]
    fn they_are_in_reading_order_and_counted_by_scene() {
        let u = uses();
        assert_eq!((u.list[0].at.start, u.list[1].at.start, u.list[2].scene), (Pos::new(1, 0), Pos::new(3, 9), 2));
        assert_eq!((u.scenes, u.count_in(0), u.count_in(1), u.count_in(2)), (2, 2, 0, 1));
        assert!(u.on_bar(0, &(2..4)) && !u.on_bar(0, &(4..9)) && !u.on_bar(2, &(1..4)));
    }

    #[test]
    fn stepping_goes_from_the_caret_and_round_the_ends() {
        let u = uses();
        let step = |caret, forward| u.step(caret, forward).map(|to| (to.scene, to.at.start));
        let (first, second, last) = ((0, Pos::new(1, 0)), (0, Pos::new(3, 9)), (2, Pos::new(0, 0)));
        assert_eq!(step(None, true), Some(first));
        assert_eq!(step(None, false), Some(last));
        assert_eq!(step(Some((0, Pos::new(2, 0))), true), Some(second));
        assert_eq!(step(Some((0, Pos::new(2, 0))), false), Some(first));
        assert_eq!(step(Some(second), true), Some(last), "not the one the caret is on");
        assert_eq!(step(Some((0, Pos::new(3, 12))), false), Some(first), "nor from inside it");
        assert_eq!(step(Some(last), true), Some(first));
        assert_eq!(step(Some(first), false), Some(last));
        assert_eq!(Uses::default().step(None, true), None);
    }

    #[test]
    fn the_caret_is_on_one_from_its_first_character_to_its_end() {
        let u = uses();
        assert_eq!(u.at((0, Pos::new(3, 9))), Some(1));
        assert_eq!(u.at((0, Pos::new(3, 15))), Some(1));
        assert_eq!(u.at((0, Pos::new(3, 16))), None);
        assert_eq!(u.at((1, Pos::new(3, 9))), None);
    }

    #[test]
    fn names_that_touch_are_gone_through_one_by_one() {
        // 広田先生。広田, where 先生 is another name for 広田.
        let u = Uses::sorted("広田".into(), vec![at(0, 0, 0), at(0, 0, 6), at(0, 0, 15)]);
        let starts = [0, 6, 15].map(|off| Pos::new(0, off));
        for (i, start) in starts.into_iter().enumerate() {
            assert_eq!(u.at((0, start)), Some(i), "a step to it is on it");
            let step = |forward| u.step(Some((0, start)), forward).map(|to| to.at.start);
            assert_eq!((step(true), step(false)), (Some(starts[(i + 1) % 3]), Some(starts[(i + 2) % 3])));
        }
        assert_eq!(u.at((0, Pos::new(0, 12))), Some(1), "the end of one that nothing touches");
    }

    #[test]
    fn a_name_asked_for_twice_is_let_go() {
        let (tokyo, sea) = (ItemId::parse("a").unwrap(), ItemId::parse("b").unwrap());
        let mut t = Tracing::default();
        t.keep(Some(tokyo.clone()));
        assert_eq!(t.kept.as_ref(), Some(&tokyo));
        t.hold(Some(sea.clone()));
        assert!(t.is_held());
        t.hold(None);
        assert_eq!(t.kept.as_ref(), Some(&tokyo), "holding the key over another one doesn't end it");
        t.keep(Some(tokyo));
        assert_eq!(t.kept, None);
        t.keep(Some(sea));
        t.keep(None);
        assert_eq!(t.kept, None);
    }
}
