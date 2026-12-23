//! What stands on a toolbar where the window has less room than its parts
//! ask for. Each part says when it gives way and to what: a narrower form of
//! itself, rows in the … menu, or nothing.

use std::rc::Rc;

use gpui_kit::{AnyElement, App, Context, Font, IntoElement, Pixels, SharedString, Window, WindowTextSystem};

use crate::popup::PopupMenu;
use crate::scale;

/// The room between two parts of a toolbar.
pub(crate) const GAP: f32 = 5.0;

/// When a part gives way, the first of these first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Turn {
    /// What stands elsewhere too.
    Readout,
    /// Fine adjustments: the steps of a zoom, a slider.
    Adjust,
    /// A word beside an icon that says the same.
    Word,
    /// What is pressed now and then.
    Rare,
    /// The tools of the view.
    Tool,
    /// Which view it is and which way it runs.
    View,
    /// The way back and forward.
    Way,
}

/// Adds what left the toolbar to the … menu.
pub(crate) type Rows = Rc<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;

struct Form {
    turn: Turn,
    width: f32,
    element: Option<AnyElement>,
}

/// A part of a toolbar as wide as [`Ruler`] says it comes out.
pub(crate) struct Part {
    width: f32,
    element: AnyElement,
    /// What it becomes at each turn, in the turns' order.
    forms: Vec<Form>,
    rows: Option<Rows>,
}

impl Part {
    pub(crate) fn new(width: f32, element: impl IntoElement) -> Self {
        Part { width, element: element.into_any_element(), forms: Vec::new(), rows: None }
    }

    /// The narrower form it takes at `turn`.
    pub(crate) fn or(mut self, turn: Turn, width: f32, element: impl IntoElement) -> Self {
        self.forms.push(Form { turn, width, element: Some(element.into_any_element()) });
        self
    }

    /// At `turn` it goes, since what it says can be read elsewhere.
    pub(crate) fn or_nothing(mut self, turn: Turn) -> Self {
        self.forms.push(Form { turn, width: 0.0, element: None });
        self
    }

    /// At `turn` it goes into the … menu, as the rows that `rows` adds there.
    pub(crate) fn or_rows(
        mut self,
        turn: Turn,
        rows: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Self {
        self.rows = Some(Rc::new(rows));
        self.or_nothing(turn)
    }

    fn steps(&self) -> Steps {
        Steps { width: self.width, then: self.forms.iter().map(|f| (f.turn, f.width)).collect() }
    }
}

/// What came of fitting parts into a room.
pub(crate) struct Fitted {
    /// Each part as it stands, or none where it went.
    pub parts: Vec<Option<AnyElement>>,
    pub rows: Vec<Rows>,
    /// What the parts take up, a gap after each.
    pub width: f32,
}

/// Makes `parts` give way in turn until they fit in `room`.
pub(crate) fn fit(parts: Vec<Part>, room: f32) -> Fitted {
    let steps: Vec<Steps> = parts.iter().map(Part::steps).collect();
    let taken = give_way(&steps, room);
    let width = steps.iter().zip(&taken).map(|(s, n)| s.after(*n)).sum();
    let mut rows = Vec::new();
    let parts = parts
        .into_iter()
        .zip(taken)
        .map(|(part, taken)| match taken.checked_sub(1) {
            None => Some(part.element),
            Some(last) => {
                let shown = part.forms.into_iter().nth(last).and_then(|f| f.element);
                if shown.is_none() {
                    rows.extend(part.rows);
                }
                shown
            }
        })
        .collect();
    Fitted { parts, rows, width }
}

/// How wide a part is, and at its turns after that: nothing where it goes.
#[derive(Clone, Debug)]
struct Steps {
    width: f32,
    then: Vec<(Turn, f32)>,
}

impl Steps {
    /// The room it takes, with the gap after it, once `taken` turns are past.
    fn after(&self, taken: usize) -> f32 {
        let width = taken.checked_sub(1).map_or(self.width, |i| self.then[i].1);
        if width > 0.0 { width + GAP } else { 0.0 }
    }
}

/// How many of its turns each part has to take for all to stand in `room`.
fn give_way(parts: &[Steps], room: f32) -> Vec<usize> {
    let mut taken = vec![0; parts.len()];
    let mut turns: Vec<(Turn, usize)> =
        parts.iter().enumerate().flat_map(|(i, p)| p.then.iter().map(move |(turn, _)| (*turn, i))).collect();
    // Of parts whose turn is the same, the first on the bar goes first.
    turns.sort_by_key(|(turn, _)| *turn);
    for (_, i) in turns {
        let width: f32 = parts.iter().zip(&taken).map(|(p, n)| p.after(*n)).sum();
        if width <= room {
            break;
        }
        taken[i] += 1;
    }
    taken
}

/// Measures the parts of a toolbar before they are laid out.
#[derive(Clone)]
pub(crate) struct Ruler {
    text: Rc<WindowTextSystem>,
    font: Font,
}

impl Ruler {
    pub(crate) fn new(window: &Window, cx: &App) -> Self {
        Ruler { text: window.text_system().clone(), font: crate::app::interface_font(cx) }
    }

    /// A word in the size of the controls.
    pub(crate) fn word(&self, text: &str) -> f32 {
        self.measure(text, scale::BODY)
    }

    /// A word in the size of what stands on the band.
    pub(crate) fn small(&self, text: &str) -> f32 {
        self.measure(text, scale::SMALL)
    }

    fn measure(&self, text: &str, size: Pixels) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let run = gpui_kit::TextRun {
            len: text.len(),
            font: self.font.clone(),
            color: gpui_kit::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let text = SharedString::from(text.replace('\n', " "));
        self.text.shape_line(text, size, &[run], None).width.as_f32().ceil()
    }

    /// A button of a word, with an icon before it or without.
    pub(crate) fn button(&self, text: &str, icon: bool) -> f32 {
        let icon = if icon { scale::ICON.as_f32() + 8.0 } else { 0.0 };
        20.0 + icon + self.word(text)
    }

    /// A word that opens a menu, as [`super::dropdown::word`] draws it.
    pub(crate) fn drop(&self, text: &str, icon: bool) -> f32 {
        2.0 * super::dropdown::INSET - 20.0 + self.button(text, icon) + 8.0 + 16.0
    }
}

/// How wide the place field is where it has the room it asks for. Boards
/// have more tools beside it, so it gives them room sooner.
pub(crate) fn place_width(window: f32, board: bool) -> f32 {
    match (window <= 1240.0, board) {
        (true, true) => 220.0,
        (true, false) => 260.0,
        (false, true) if window <= 1420.0 => 300.0,
        _ => 420.0,
    }
}

/// How narrow it gets before the tools beside it give way. A window of a
/// pane's own can be narrower than any main window.
pub(crate) fn place_least(window: f32) -> f32 {
    if window < 700.0 { 84.0 } else { 180.0 }
}

/// The mark at the end of the place field, with the room round it.
pub(crate) const CHEVRON: f32 = 28.0;

/// How many of the chapters above a document its place field has room to
/// name, counted from the nearest: `ups` are their widths, outermost first.
/// The document's own name keeps the larger part, and one chapter alone is
/// cut short rather than left out where there is room for most of a name.
pub(crate) fn chapters_shown(width: f32, ups: &[f32], name: f32) -> usize {
    const ENDS: f32 = 13.0;
    const SEPARATOR: f32 = 27.0;
    let mut room = width - ENDS - CHEVRON - name.min(width * 0.45);
    let mut shown = 0;
    for up in ups.iter().rev() {
        let needs = up + SEPARATOR;
        if needs > room {
            break;
        }
        room -= needs;
        shown += 1;
    }
    if shown == 0 && !ups.is_empty() && room >= 72.0 + SEPARATOR { 1 } else { shown }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(width: f32, then: &[(Turn, f32)]) -> Steps {
        Steps { width, then: then.to_vec() }
    }

    #[test]
    fn parts_give_way_in_turn_and_only_as_far_as_they_must() {
        let parts = [
            part(80.0, &[(Turn::Word, 38.0)]),
            part(64.0, &[(Turn::Way, 0.0)]),
            part(160.0, &[(Turn::Word, 90.0), (Turn::Tool, 0.0)]),
            part(32.0, &[]),
        ];
        let whole = 80.0 + 64.0 + 160.0 + 32.0 + 4.0 * GAP;
        assert_eq!(give_way(&parts, whole), [0, 0, 0, 0]);
        assert_eq!(give_way(&parts, whole - 1.0), [1, 0, 0, 0], "the first word goes");
        assert_eq!(give_way(&parts, whole - 43.0), [1, 0, 1, 0], "then the next");
        assert_eq!(give_way(&parts, whole - 113.0), [1, 0, 2, 0], "then a tool, with its gap");
        assert_eq!(give_way(&parts, 0.0), [1, 1, 2, 0], "what has no turn stays");
    }

    #[test]
    fn at_every_width_the_parts_fit_or_have_all_given_way() {
        let parts = [
            part(82.0, &[(Turn::Word, 38.0), (Turn::Way, 0.0)]),
            part(64.0, &[(Turn::Way, 0.0)]),
            part(130.0, &[(Turn::Adjust, 0.0)]),
            part(150.0, &[(Turn::Tool, 0.0)]),
            part(78.0, &[(Turn::View, 0.0)]),
        ];
        let mut before = None;
        for room in (0..600).rev() {
            let taken = give_way(&parts, room as f32);
            let width: f32 = parts.iter().zip(&taken).map(|(p, n)| p.after(*n)).sum();
            assert!(width <= room as f32 || taken.iter().zip(&parts).all(|(n, p)| *n == p.then.len()));
            // A narrower bar never shows what a wider one didn't.
            if let Some(wider) = before.replace(taken.clone()) {
                assert!(taken.iter().zip(&wider).all(|(now, then): (&usize, &usize)| now >= then), "at {room}");
            }
        }
    }

    #[test]
    fn the_nearest_chapters_are_named_first() {
        assert_eq!(chapters_shown(420.0, &[90.0], 100.0), 1);
        assert_eq!(chapters_shown(420.0, &[90.0, 90.0], 100.0), 2);
        assert_eq!(chapters_shown(300.0, &[90.0, 90.0], 100.0), 1);
        assert_eq!(chapters_shown(300.0, &[500.0], 100.0), 1, "a long one alone is cut short");
        assert_eq!(chapters_shown(180.0, &[90.0], 100.0), 0);
        assert_eq!(chapters_shown(420.0, &[], 100.0), 0);
    }

    #[test]
    fn the_place_field_gives_boards_room_sooner() {
        assert_eq!(place_width(1536.0, true), place_width(1536.0, false));
        assert!(place_width(1300.0, true) < place_width(1300.0, false));
        for window in [360.0, 700.0, 960.0, 1240.0, 1420.0] {
            assert!(place_least(window) <= place_width(window, true));
        }
    }
}
