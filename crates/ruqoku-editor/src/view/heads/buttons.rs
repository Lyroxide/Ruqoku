//! What answers to the pointer in the margin. The notes are drawn with the
//! text, so that they scroll in step with it. Over each lies a button, and a
//! note that shows only a part of itself opens a slip with all of it.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, AvailableSpace, Bounds, BoxShadow, Context, Hsla, IntoElement, Pixels, Role, SharedString, Window,
    canvas, div, prelude::*, px, size,
};

use ruqoku_core::project::WritingMode;
use ruqoku_core::settings::HeadMargin;

use super::drawing::moved_into;
use super::placing::{LINE, TAG};
use super::plan::{Note, NoteId};
use super::writing::{Hand, Paper, Pen};
use super::{Over, Shown};
use crate::colors::hsla;
use crate::config::{EditorConfig, Translate};
use crate::glyphs;
use crate::view::EditorView;

/// Between a slip's edge and its notes, across the lines and along them, and
/// between one note and the next.
const PAD_COLUMNS: (f32, f32) = (12.0, 10.0);
const PAD_LINES: (f32, f32) = (10.0, 12.0);
const BETWEEN: f32 = 14.0;
/// How near a slip may come to the edge of the view.
const EDGE: f32 = 4.0;
/// How long the lines of a slip are over columns, where the note itself has
/// too little room or is a round mark.
const COLUMN: f32 = 156.0;

/// A slip before it is known where it fits: where it would open, across the
/// lines and along them, and how long its lines are.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Opening {
    across: f32,
    along: f32,
    length: f32,
}

/// Over a note that is cut short the slip has its words where they were.
/// Beside a round mark it leaves most of the mark free. `whole` is a whole
/// pixel of the screen at or after a place.
fn opening(s: &Shown, mode: WritingMode, low: bool, line: f32, whole: impl Fn(f32) -> f32) -> Opening {
    let (across, along) = (s.across.0, s.along.0);
    match (mode, s.folded) {
        (WritingMode::Vertical, true) => Opening { across: whole(across) + 20.0, along: along - 6.0, length: COLUMN },
        (WritingMode::Vertical, false) => Opening {
            across: whole(across) - PAD_COLUMNS.0,
            along: along - PAD_COLUMNS.1,
            length: if low { COLUMN } else { line },
        },
        (WritingMode::Horizontal, true) => {
            let wide = line + 2.0 * PAD_LINES.1;
            Opening { across: whole(across) - 8.0, along: along + 4.0 - wide, length: line }
        }
        (WritingMode::Horizontal, false) => {
            Opening { across: whole(across) - PAD_LINES.0, along: along - PAD_LINES.1, length: line }
        }
    }
}

/// How many lines each note on a slip may have, so that they all fit in
/// `room` across the lines. The longest are cut first. What still finds no
/// room is left off the end.
fn fit(lines: &[usize], room: f32) -> Vec<usize> {
    let taken = |lines: &[usize]| -> f32 {
        let notes: f32 = lines.iter().map(|&n| TAG + n as f32 * LINE).sum();
        notes + BETWEEN * lines.len().saturating_sub(1) as f32
    };
    let mut fitted = lines.to_vec();
    while taken(&fitted) > room {
        let longest = fitted.iter().copied().max().unwrap_or(0);
        if longest > 1 {
            fitted.iter_mut().filter(|n| **n == longest).for_each(|n| *n -= 1);
        } else if fitted.len() > 1 {
            fitted.pop();
        } else {
            break;
        }
    }
    fitted
}

impl EditorView {
    /// The layer the notes in the margin are pressed in. It is placed after
    /// the text, whose frame finds them their places.
    pub(in crate::view) fn margin_layer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        canvas(
            move |bounds, window, cx| {
                let mut layer = view.update(cx, |v, cx| v.note_buttons(bounds, window, cx))?;
                let room = size(
                    AvailableSpace::Definite(bounds.size.width),
                    AvailableSpace::Definite(bounds.size.height),
                );
                layer.prepaint_as_root(bounds.origin, room, window, cx);
                Some(layer)
            },
            |_, layer: Option<AnyElement>, window, cx| {
                if let Some(mut layer) = layer {
                    layer.paint(window, cx);
                }
            },
        )
        .absolute()
        .inset_0()
    }

    fn note_buttons(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.heads.slip = None;
        // Selecting text goes on under the notes.
        if self.heads.shown.is_empty() || self.selecting.is_some() {
            return None;
        }
        let buttons: Vec<AnyElement> =
            self.heads.shown.iter().map(|s| self.note_button(s, bounds, cx).into_any_element()).collect();
        let slip = self.slip(bounds, window, cx);
        let layer = div().relative().w(bounds.size.width).h(bounds.size.height).children(buttons).children(slip);
        Some(layer.into_any_element())
    }

    /// A button over what shows of a note. The keyboard's way to a note is
    /// the panel's list of them.
    fn note_button(&self, s: &Shown, view: Bounds<Pixels>, cx: &Context<Self>) -> impl IntoElement + use<> {
        let id = s.notes[0].clone();
        let name: SharedString = match &id.comment {
            Some(comment) => format!("head-note-{comment}").into(),
            None => format!("head-note-synopsis-{}", id.src).into(),
        };
        let said = match &s.notes[..] {
            [one] => self.heads.plan.as_ref().and_then(|p| p.note(one)).map(|n| n.spoken(cx)).unwrap_or_default(),
            several => cx.t_args("head_notes.several", &[("n", &several.len().to_string())]),
        };
        let (selector, notes, anchor) = (name.to_string(), s.notes.clone(), s.bounds);
        let at = s.bounds.origin - view.origin;
        div()
            .id(name)
            .debug_selector(move || selector)
            .role(Role::Button)
            .aria_label(said)
            .absolute()
            .left(at.x)
            .top(at.y)
            .w(s.bounds.size.width)
            .h(s.bounds.size.height)
            .block_mouse_except_scroll()
            .cursor_pointer()
            .on_hover(cx.listener(move |v, hovered: &bool, window, cx| v.hover_note(&id, *hovered, window, cx)))
            .on_click(cx.listener(move |v, _, _, cx| v.open_notes(&notes, anchor, cx)))
    }

    /// The slip of the note under the pointer, if there is more to it than it
    /// shows.
    fn slip(&mut self, view: Bounds<Pixels>, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let over = self.heads.over.as_ref()?;
        let s = self.heads.shown.iter().find(|s| s.notes[0] == over.note && s.more)?.clone();
        let paper = self.heads.paper?;
        let line = self.head()?.length;
        let cfg = cx.global::<EditorConfig>();
        let (colors, low) = (*cfg.colors(), cfg.settings().head_notes.margin == Some(HeadMargin::Low));
        let notes: Vec<Note> = {
            let plan = self.heads.plan.as_ref()?;
            s.notes.iter().filter_map(|id| plan.note(id).cloned()).collect()
        };

        let scale = window.scale_factor();
        let vertical = self.mode == WritingMode::Vertical;
        let whole = |v: f32| (v * scale - 0.1).ceil() / scale;
        let open = opening(&s, self.mode, low, line, whole);
        // The note's own lines start between two pixels where its thread
        // does. The slip starts on one, and its writing where the note's is.
        let nudge = if s.folded { 0.0 } else { s.across.0 - whole(s.across.0) };
        let (pad_across, pad_along) = if vertical { PAD_COLUMNS } else { PAD_LINES };
        let room = view.dilate(px(-EDGE));
        let across_room = if vertical { room.size.width } else { room.size.height }.as_f32() - 2.0 * pad_across;

        let hand = Hand::new(self.mode, cx);
        let lines: Vec<usize> =
            notes.iter().map(|n| hand.body(&n.text, open.length, None, cx).line_count()).collect();
        let fitted = fit(&lines, across_room);
        let (mut entries, mut end) = (Vec::with_capacity(fitted.len()), pad_across);
        for (n, &lines) in notes.into_iter().zip(&fitted) {
            let across = (end, end + TAG + lines as f32 * LINE);
            end = across.1 + BETWEEN;
            entries.push((n, lines, across));
        }
        let box_across = (open.across, open.across + end - BETWEEN + pad_across);
        let bounds = paper.rect(box_across, (open.along, open.along + open.length + 2.0 * pad_along));
        let bounds = moved_into(bounds, room);
        self.heads.slip = Some(bounds);

        let own = Paper {
            mode: self.mode,
            across: if vertical { bounds.right() } else { bounds.top() }.as_f32(),
            along: if vertical { bounds.top() } else { bounds.left() }.as_f32(),
        };
        let several = entries.len() > 1;
        let mut children = Vec::with_capacity(entries.len());
        let mut set = Vec::with_capacity(entries.len());
        for (n, lines, across) in entries {
            let parts = n.label(true, cx);
            let label = hand.label(&parts, cx);
            set.push((label, hand.body(&n.text, open.length, Some(lines), cx), n, across));
        }
        let fonts = Rc::new(hand.fonts(cx));
        for (k, (label, body, n, across)) in set.into_iter().enumerate() {
            let at = own.rect(across, (pad_along, pad_along + open.length));
            let corner = at.origin - view.origin;
            let (inks, mode, fonts) = (n.topic.inks(&colors), self.mode, Rc::clone(&fonts));
            let (pointed, opened) = (n.id.clone(), n.id.clone());
            let film: Hsla = hsla(colors.hover);
            let said = n.spoken(cx);
            children.push(
                div()
                    .id(("head-slip-note", k))
                    .debug_selector(move || format!("head-slip-note-{k}"))
                    // One alone is already the button over its note.
                    .when(several, |d| d.role(Role::Button).aria_label(said))
                    .absolute()
                    .left(corner.x)
                    .top(corner.y)
                    .w(at.size.width)
                    .h(at.size.height)
                    .rounded(px(2.0))
                    .cursor_pointer()
                    .when(several, |d| d.hover(move |s| s.bg(film)))
                    .on_hover(cx.listener(move |v, hovered: &bool, _, cx| v.hover_entry(&pointed, *hovered, cx)))
                    .on_click(cx.listener(move |v, _, _, cx| v.open_notes(std::slice::from_ref(&opened), at, cx)))
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |b, _, window, cx| {
                                let (across, along) = match mode {
                                    WritingMode::Vertical => (b.right(), b.top()),
                                    WritingMode::Horizontal => (b.top(), b.left()),
                                };
                                let paper = Paper { mode, across: across.as_f32(), along: along.as_f32() };
                                let cull = b.dilate(px(LINE * 2.0));
                                let pen = Pen { paper, cull, fonts: &fonts, scale: window.scale_factor() };
                                let mut draws = Vec::new();
                                pen.note(&mut draws, &label, &body, (nudge, 0.0), inks, cx);
                                glyphs::paint(&draws, window, cx);
                            },
                        )
                        .size_full(),
                    )
                    .into_any_element(),
            );
        }
        let corner = bounds.origin - view.origin;
        let edge = if colors.eink { colors.ink } else { colors.line };
        let shade = gpui_kit::black().opacity(if colors.dark { 0.48 } else { 0.2 });
        let shadow = BoxShadow::new(px(0.0), px(6.0), shade).blur_radius(px(22.0));
        let panel = div()
            .id("head-slip")
            .debug_selector(|| "head-slip".into())
            .absolute()
            .left(corner.x)
            .top(corner.y)
            .w(bounds.size.width)
            .h(bounds.size.height)
            .block_mouse_except_scroll()
            .rounded(px(3.0))
            .bg(hsla(colors.raised))
            .border_color(hsla(edge))
            .map(|d| if colors.eink { d.border(px(1.5)) } else { d.border_1().shadow(vec![shadow]) })
            .on_hover(cx.listener(|v, hovered: &bool, _, cx| v.hover_slip(*hovered, cx)));
        // Beside the panel, not in it, so that the panel's edge doesn't move
        // them off their pixels.
        Some(div().absolute().inset_0().child(panel).children(children).into_any_element())
    }

    fn set_over(&mut self, over: Option<Over>, cx: &mut Context<Self>) {
        if self.heads.over != over {
            self.heads.over = over;
            cx.notify();
        }
    }

    /// The pointer came to a note or left it. One that goes from a note onto
    /// its slip has not left.
    fn hover_note(&mut self, note: &NoteId, hovered: bool, window: &Window, cx: &mut Context<Self>) {
        let over = if hovered {
            Some(Over { note: note.clone(), on_slip: false, entry: None })
        } else {
            match self.heads.over.clone() {
                Some(over) if over.note == *note && !over.on_slip => {
                    let on_slip = self.heads.slip.is_some_and(|b| b.contains(&window.mouse_position()));
                    on_slip.then_some(Over { on_slip, ..over })
                }
                other => other,
            }
        };
        self.set_over(over, cx);
    }

    fn hover_slip(&mut self, hovered: bool, cx: &mut Context<Self>) {
        let over = self.heads.over.clone();
        let over = if hovered { over.map(|o| Over { on_slip: true, ..o }) } else { over.filter(|o| !o.on_slip) };
        self.set_over(over, cx);
    }

    fn hover_entry(&mut self, note: &NoteId, hovered: bool, cx: &mut Context<Self>) {
        let Some(mut over) = self.heads.over.clone() else { return };
        if hovered {
            over.entry = Some(note.clone());
        } else if over.entry.as_ref() == Some(note) {
            over.entry = None;
        }
        self.set_over(Some(over), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::point;

    fn shown(folded: bool) -> Shown {
        Shown {
            notes: vec![NoteId { src: 0, comment: None }],
            folded,
            lines: (2, 6),
            more: true,
            across: (100.5, if folded { 124.5 } else { 170.5 }),
            along: (10.0, if folded { 34.0 } else { 140.0 }),
            bounds: Bounds::new(point(px(0.0), px(0.0)), size(px(1.0), px(1.0))),
        }
    }

    #[test]
    fn a_slip_has_the_words_of_a_cut_note_where_they_were() {
        let up = f32::ceil;
        let cut = opening(&shown(false), WritingMode::Vertical, false, 130.0, up);
        assert_eq!((cut.across + PAD_COLUMNS.0, cut.along + PAD_COLUMNS.1, cut.length), (101.0, 10.0, 130.0));
        let cut = opening(&shown(false), WritingMode::Horizontal, false, 214.0, up);
        assert_eq!((cut.across + PAD_LINES.0, cut.along + PAD_LINES.1, cut.length), (101.0, 10.0, 214.0));
        let low = opening(&shown(false), WritingMode::Vertical, true, 92.0, up);
        assert_eq!(low.length, COLUMN, "a low margin's notes get more room on a slip");
    }

    #[test]
    fn a_slip_leaves_a_mark_free_to_be_pressed() {
        let columns = opening(&shown(true), WritingMode::Vertical, false, 130.0, f32::ceil);
        assert!(columns.across > 116.0 && columns.across < 124.5, "past most of it, and touching it: {columns:?}");
        let lines = opening(&shown(true), WritingMode::Horizontal, false, 214.0, f32::ceil);
        let end = lines.along + lines.length + 2.0 * PAD_LINES.1;
        assert!(end > 10.0 && end < 18.0, "{lines:?}");
    }

    #[test]
    fn the_longest_notes_on_a_slip_are_cut_until_all_fit() {
        assert_eq!(fit(&[3, 9, 2], 1000.0), [3, 9, 2]);
        // 3 notes take 60 px for their names and 28 px between them.
        assert_eq!(fit(&[3, 9, 2], 88.0 + 10.0 * 25.0), [3, 5, 2]);
        assert_eq!(fit(&[3, 9, 2], 88.0 + 7.0 * 25.0), [2, 2, 2]);
        assert_eq!(fit(&[1, 1, 1, 1], 110.0), [1, 1]);
        assert_eq!(fit(&[8], 10.0), [1], "there is always one");
    }
}
