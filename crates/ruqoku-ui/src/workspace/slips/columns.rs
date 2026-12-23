//! The writing on a memo in vertical lines. A text field keeps the words, the
//! typing, the input method and the history, but only knows lines that run
//! from left to right. So the field stays out of sight; the columns are set
//! here, and here it is worked out what the pointer and the arrow keys mean
//! among them.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::actions::{SelectDown, SelectLeft, SelectRight, SelectUp};
use gpui_kit::component::input::{
    MoveDown, MoveEnd, MoveHome, MoveLeft, MoveRight, MoveUp, SelectToEndOfLine, SelectToStartOfLine, Textarea,
    TextareaState,
};
use gpui_kit::{
    App, Bounds, ClipboardItem, Div, ElementInputHandler, Entity, EntityId, EntityInputHandler, Focusable,
    HitboxBehavior, InputHandler, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, Point, SharedString, Stateful, Styled, TextInputConfiguration, UTF16Selection,
    Window, canvas, div, fill, point, px, size,
};

use ruqoku_core::doc::Paragraph;
use ruqoku_core::project::WritingMode;
use ruqoku_core::settings::Tcy;
use ruqoku_core::text;
use ruqoku_editor::{EditorConfig, Typeface, tategaki};
use ruqoku_text::{ParagraphLayout, Style};

use super::place::LINE;
use crate::scale;
use crate::theme::Chrome;

/// How far each line of a memo reaches, set one way or the other in the
/// pencil face.
fn style(mode: WritingMode, length: f32, cx: &App) -> Style {
    let settings = cx.global::<EditorConfig>().settings();
    Style {
        mode,
        chain: Typeface::Pencil.chain(cx),
        size: scale::LIST.as_f32(),
        pitch: LINE,
        letter_spacing: 0.0,
        line_length: length + 0.5,
        strictness: settings.strictness,
        hanging: false,
        tcy: Tcy::TwoDigits,
        standard_mark: settings.standard_mark(mode),
    }
}

/// How many settings of one memo are kept: that of its slip, and those tried
/// for the slip before it had a height.
const KEPT: usize = 4;

/// How a memo was set, its words, and what became of them.
type Set = (Style, SharedString, Rc<Columns>);

/// The memos as they were last set. Slips are drawn anew with every frame, and
/// a long memo takes a while to set.
#[derive(Default)]
pub struct Sets(RefCell<HashMap<EntityId, Vec<Set>>>);

impl Sets {
    /// A memo set in lines of `length`, whichever way they run.
    pub fn of(&self, input: &Entity<TextareaState>, mode: WritingMode, length: f32, cx: &App) -> Rc<Columns> {
        let engine = cx.global::<EditorConfig>().engine();
        self.kept(input.entity_id(), input.read(cx).value(), style(mode, length, cx), |text, style| {
            Columns::set(text, length, |p| engine.layout(&Paragraph::new(p), style))
        })
    }

    fn kept(
        &self,
        memo: EntityId,
        text: SharedString,
        style: Style,
        set: impl FnOnce(&str, &Style) -> Columns,
    ) -> Rc<Columns> {
        let mut memos = self.0.borrow_mut();
        let sets = memos.entry(memo).or_default();
        if let Some((.., columns)) = sets.iter().find(|(s, t, _)| *s == style && *t == text) {
            return columns.clone();
        }
        let columns = Rc::new(set(&text, &style));
        sets.retain(|(_, t, _)| *t == text);
        if sets.len() == KEPT {
            sets.remove(0);
        }
        sets.push((style, text, columns.clone()));
        columns
    }

    /// Lets go of all but the memos in `live`.
    pub fn retain(&mut self, live: &HashSet<EntityId>) {
        self.0.get_mut().retain(|memo, _| live.contains(memo));
    }
}

struct Part {
    /// Where the paragraph starts in the text, and in which column.
    start: usize,
    column: usize,
    set: ParagraphLayout,
}

/// A memo set in columns, or in lines when only its size is asked for.
pub struct Columns {
    parts: Vec<Part>,
    count: usize,
    length: f32,
}

/// Where the caret goes from where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Go {
    Back,
    On,
    NextColumn,
    LastColumn,
    Head,
    Foot,
}

impl Columns {
    fn set(text: &str, length: f32, lay: impl Fn(&str) -> ParagraphLayout) -> Self {
        let (mut start, mut count) = (0, 0);
        let parts = text
            .split('\n')
            .map(|p| {
                let part = Part { start, column: count, set: lay(p) };
                start += p.len() + 1;
                count += part.set.line_count();
                part
            })
            .collect();
        Columns { parts, count, length }
    }

    /// How far the lines reach across.
    pub fn width(&self) -> f32 {
        self.count as f32 * LINE
    }

    /// The column a place in the text stands in, and how far down.
    pub fn caret(&self, offset: usize) -> (usize, f32) {
        let i = self.parts.partition_point(|p| p.start <= offset).saturating_sub(1);
        let Some(part) = self.parts.get(i) else { return (0, 0.0) };
        let caret = part.set.caret(offset - part.start, Default::default());
        (part.column + caret.line, caret.inline)
    }

    fn at(&self, column: usize, down: f32) -> usize {
        let i = self.parts.partition_point(|p| p.column <= column).saturating_sub(1);
        let Some(part) = self.parts.get(i) else { return 0 };
        let line = (column - part.column).min(part.set.line_count() - 1);
        part.start + part.set.hit_line(line, down, None).0
    }

    /// The columns a range runs through, each with where it starts and ends.
    pub fn marked(&self, range: &Range<usize>) -> Vec<(usize, f32, f32)> {
        self.parts
            .iter()
            .filter(|p| p.start < range.end)
            .flat_map(|p| {
                let within = range.start.saturating_sub(p.start)..range.end - p.start;
                p.set.range_rects(within).into_iter().map(move |(line, from, to)| (p.column + line, from, to))
            })
            .collect()
    }

    fn go(&self, text: &str, from: usize, go: Go) -> usize {
        let (column, down) = self.caret(from);
        match go {
            Go::Back => text::prev_boundary(text, from),
            Go::On => text::next_boundary(text, from),
            Go::NextColumn if column + 1 >= self.count => text.len(),
            Go::NextColumn => self.at(column + 1, down),
            Go::LastColumn => column.checked_sub(1).map_or(0, |column| self.at(column, down)),
            Go::Head => self.at(column, 0.0),
            Go::Foot => self.at(column, f32::MAX),
        }
    }
}

fn step(input: &Entity<TextareaState>, columns: &Columns, go: Go, extend: bool, cx: &mut App) {
    input.update(cx, |s, cx| {
        let (range, reversed) = (s.selected_range(), s.is_selection_reversed());
        let (anchor, head) = if reversed { (range.end, range.start) } else { (range.start, range.end) };
        let to = match go {
            Go::Back if !extend && !range.is_empty() => range.start,
            Go::On if !extend && !range.is_empty() => range.end,
            _ => columns.go(&s.value(), head, go),
        };
        if extend {
            s.set_selected_range_with_direction(anchor.min(to)..anchor.max(to), to < anchor, cx);
        } else {
            s.set_selected_range(to..to, cx);
        }
    });
}

/// The top right corner of a column, and its box down to `length`.
fn column_box(area: Bounds<Pixels>, column: usize, from: f32, to: f32) -> Bounds<Pixels> {
    let left = area.right() - px((column + 1) as f32 * LINE);
    Bounds::new(point(left, area.top() + px(from)), size(px(LINE), px(to - from)))
}

/// The field's own handler, but for where the words stand on screen, which is
/// where the input method puts its candidates.
struct Vertical {
    field: ElementInputHandler<TextareaState>,
    input: Entity<TextareaState>,
    columns: Rc<Columns>,
    area: Bounds<Pixels>,
}

impl InputHandler for Vertical {
    fn selected_text_range(&mut self, ignore: bool, window: &mut Window, cx: &mut App) -> Option<UTF16Selection> {
        self.field.selected_text_range(ignore, window, cx)
    }

    fn marked_text_range(&mut self, window: &mut Window, cx: &mut App) -> Option<Range<usize>> {
        self.field.marked_text_range(window, cx)
    }

    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<String> {
        self.field.text_for_range(range, adjusted, window, cx)
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut App) {
        self.field.replace_text_in_range(range, text, window, cx)
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.field.replace_and_mark_text_in_range(range, text, selected, window, cx)
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut App) {
        self.field.unmark_text(window, cx)
    }

    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut App) {
        self.field.paste(item, window, cx)
    }

    fn bounds_for_range(&mut self, range: Range<usize>, _: &mut Window, cx: &mut App) -> Option<Bounds<Pixels>> {
        let offset = text::utf16_to_byte(&self.input.read(cx).value(), range.start);
        let (column, down) = self.columns.caret(offset);
        Some(column_box(self.area, column, down, down + scale::LIST.as_f32()))
    }

    fn character_index_for_point(&mut self, at: Point<Pixels>, _: &mut Window, cx: &mut App) -> Option<usize> {
        let offset = under(&self.columns, self.area, at);
        Some(text::byte_to_utf16(&self.input.read(cx).value(), offset))
    }

    fn set_selected_text_range(&mut self, range: Range<usize>, window: &mut Window, cx: &mut App) {
        self.field.set_selected_text_range(range, window, cx)
    }

    fn text_length_utf16(&mut self, window: &mut Window, cx: &mut App) -> Option<usize> {
        self.field.text_length_utf16(window, cx)
    }

    fn accepts_text_input(&mut self, window: &mut Window, cx: &mut App) -> bool {
        self.field.accepts_text_input(window, cx)
    }

    fn text_input_configuration(&mut self, window: &mut Window, cx: &mut App) -> TextInputConfiguration {
        self.field.text_input_configuration(window, cx)
    }
}

/// The place in the text under a point of the window.
fn under(columns: &Columns, area: Bounds<Pixels>, at: Point<Pixels>) -> usize {
    let column = ((area.right() - at.x).as_f32() / LINE).floor().max(0.0) as usize;
    columns.at(column.min(columns.count.saturating_sub(1)), (at.y - area.top()).as_f32())
}

/// Text set in columns, to be read only.
pub fn read(text: &str, color: gpui_kit::Hsla) -> Div {
    div().flex_none().h_full().flex().flex_row_reverse().children(text.split('\n').map(|p| {
        tategaki(SharedString::from(p.to_owned()))
            .face(Typeface::Pencil)
            .em(scale::LIST)
            .pitch(px(LINE))
            .ink(color)
            .flex_none()
            .h_full()
    }))
}

/// A memo to write on in columns. `picking` is the end of a selection that
/// stays put while the pointer drags the other; the caller keeps it from one
/// frame to the next.
pub fn field(
    input: &Entity<TextareaState>,
    columns: Rc<Columns>,
    label: SharedString,
    picking: Rc<Cell<Option<usize>>>,
    c: &Chrome,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let state = input.read(cx);
    let value = state.value();
    let focused = state.focus_handle(cx).is_focused(window);
    let shown = state.has_selection_focus(window, cx);
    let hint = state.presentation().placeholder().clone();
    let (range, head) = (state.selected_range(), state.cursor());
    let marked = input.update(cx, |s, cx| s.marked_text_range(window, cx));
    let marked = marked.map(|m| text::utf16_to_byte(&value, m.start)..text::utf16_to_byte(&value, m.end));
    let caret = columns.caret(head);
    let length = columns.length;

    // Lies under the writing: what is selected, and the caret.
    let under_text = canvas(|_, _, _| {}, {
        let picked = if shown && !range.is_empty() { columns.marked(&range) } else { Vec::new() };
        let (ink, selection) = (c.accent, if c.eink { c.track } else { c.text_selection });
        let composing = marked.map(|m| columns.marked(&m)).unwrap_or_default();
        move |area, _, window, _| {
            for (column, from, to) in picked {
                window.paint_quad(fill(column_box(area, column, from, to), selection));
            }
            for (column, from, to) in composing {
                let b = column_box(area, column, from, to);
                let beside = Bounds::new(point(b.right() - px(3.0), b.top()), size(px(1.0), b.size.height));
                window.paint_quad(fill(beside, ink));
            }
            if focused {
                let (column, down) = caret;
                let b = column_box(area, column, down - 1.0, down + 1.0);
                let bar = Bounds::new(point(b.left() + px(3.0), b.top()), size(px(LINE - 6.0), px(2.0)));
                window.paint_quad(fill(bar, ink));
            }
        }
    })
    .absolute()
    .inset_0();

    // Over it: the pointer, and the input method.
    let hands = {
        let (input, columns) = (input.clone(), columns.clone());
        canvas(
            |area, window, _| window.insert_hitbox(area, HitboxBehavior::Normal),
            move |area, hitbox, window, cx| {
                let focus = input.read(cx).focus_handle(cx);
                let handler = Vertical {
                    field: ElementInputHandler::new(area, input.clone()),
                    input: input.clone(),
                    columns: columns.clone(),
                    area,
                };
                window.handle_input(&focus, handler, cx);
                let (pressed, set, held) = (input.clone(), columns.clone(), picking.clone());
                window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                    if !phase.bubble() || ev.button != MouseButton::Left || !hitbox.is_hovered(window) {
                        return;
                    }
                    let at = under(&set, area, ev.position);
                    pressed.update(cx, |s, cx| {
                        s.focus(window, cx);
                        let before = s.selected_range();
                        let picked = match ev.click_count {
                            1 if ev.modifiers.shift => before.start.min(at)..before.end.max(at),
                            1 => at..at,
                            2 => word(&s.value(), at),
                            _ => paragraph(&s.value(), at),
                        };
                        held.set(Some(if ev.modifiers.shift && at < before.end { before.end } else { picked.start }));
                        s.set_selected_range(picked, cx);
                    });
                    window.prevent_default();
                    cx.stop_propagation();
                });
                let held = picking.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                    let Some(anchor) = held.get().filter(|_| phase.capture()) else { return };
                    if ev.pressed_button != Some(MouseButton::Left) {
                        return held.set(None);
                    }
                    let to = under(&columns, area, ev.position);
                    if to != anchor {
                        input.update(cx, |s, cx| {
                            let range = anchor.min(to)..anchor.max(to);
                            s.set_selected_range_with_direction(range, to < anchor, cx);
                        });
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, _| {
                    if phase.capture() {
                        picking.set(None);
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    };

    let go = |go: Go, extend: bool| {
        let (input, columns) = (input.clone(), columns.clone());
        move |cx: &mut App| {
            cx.stop_propagation();
            step(&input, &columns, go, extend, cx);
        }
    };
    let keys = [
        go(Go::Back, false),
        go(Go::On, false),
        go(Go::NextColumn, false),
        go(Go::LastColumn, false),
        go(Go::Head, false),
        go(Go::Foot, false),
        go(Go::Back, true),
        go(Go::On, true),
        go(Go::NextColumn, true),
        go(Go::LastColumn, true),
        go(Go::Head, true),
        go(Go::Foot, true),
    ];
    let [up, down, left, right, home, end, up_to, down_to, left_to, right_to, home_to, end_to] = keys;
    div()
        .id("memo-columns")
        .relative()
        .flex_none()
        .w(px(columns.width()))
        .h(px(length))
        .cursor_vertical_text()
        .capture_action(move |_: &MoveUp, _, cx| up(cx))
        .capture_action(move |_: &MoveDown, _, cx| down(cx))
        .capture_action(move |_: &MoveLeft, _, cx| left(cx))
        .capture_action(move |_: &MoveRight, _, cx| right(cx))
        .capture_action(move |_: &MoveHome, _, cx| home(cx))
        .capture_action(move |_: &MoveEnd, _, cx| end(cx))
        .capture_action(move |_: &SelectUp, _, cx| up_to(cx))
        .capture_action(move |_: &SelectDown, _, cx| down_to(cx))
        .capture_action(move |_: &SelectLeft, _, cx| left_to(cx))
        .capture_action(move |_: &SelectRight, _, cx| right_to(cx))
        .capture_action(move |_: &SelectToStartOfLine, _, cx| home_to(cx))
        .capture_action(move |_: &SelectToEndOfLine, _, cx| end_to(cx))
        // The field itself takes the keys and speaks to a screen reader. Its
        // lines run the wrong way, so it is kept out of sight.
        .child(
            div().absolute().top_0().right_0().size(px(1.0)).overflow_hidden().opacity(0.0).child(
                div().w(px(480.0)).child(Textarea::new(input).appearance(false).aria_label(label)),
            ),
        )
        .child(under_text)
        .child(
            div().absolute().inset_0().child(if value.is_empty() {
                read(&hint, c.muted).into_any_element()
            } else {
                read(&value, c.fg).into_any_element()
            }),
        )
        .child(hands)
}

fn word(text: &str, at: usize) -> Range<usize> {
    let bounds = text::word_boundaries(text);
    let i = bounds.partition_point(|b| *b <= at);
    match bounds.get(i) {
        Some(end) => bounds[i.saturating_sub(1)]..*end,
        None => at..at,
    }
}

fn paragraph(text: &str, at: usize) -> Range<usize> {
    // The text may have changed since it was painted.
    let at = (0..=at.min(text.len())).rev().find(|&i| text.is_char_boundary(i)).unwrap_or(0);
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    start..end
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruqoku_core::doc::ExplicitMark;
    use ruqoku_core::text::Strictness;
    use ruqoku_text::layout::{ClusterBox, Line};

    /// Four characters to a column, ten pixels each.
    fn four(text: &str) -> ParagraphLayout {
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let clusters = chars
            .iter()
            .enumerate()
            .map(|(i, (at, ch))| ClusterBox {
                start: *at as u32,
                end: (at + ch.len_utf8()) as u32,
                line: (i / 4) as u32,
                inline0: (i % 4) as f32 * 10.0,
                inline1: (i % 4 + 1) as f32 * 10.0,
                tcy: None,
            })
            .collect();
        let lines = chars
            .chunks(4)
            .enumerate()
            .map(|(i, c)| Line {
                start: c[0].0,
                end: c.last().map_or(0, |(at, ch)| at + ch.len_utf8()),
                first_cluster: i * 4,
                extent: c.len() as f32 * 10.0,
            })
            .collect();
        ParagraphLayout { lines, clusters, pitch: LINE, size: 16.0, ..Default::default() }
    }

    const TEXT: &str = "海辺の町で\n\n雨が";

    fn set() -> Columns {
        Columns::set(TEXT, 40.0, four)
    }

    #[test]
    fn paragraphs_follow_each_other_in_columns_of_their_own() {
        let c = set();
        assert_eq!(c.count, 4);
        assert_eq!(c.caret(0), (0, 0.0));
        assert_eq!(c.caret("海辺".len()), (0, 20.0));
        assert_eq!(c.caret("海辺の町で".len()), (1, 10.0));
        assert_eq!(c.caret("海辺の町で\n".len()), (2, 0.0), "the empty line");
        assert_eq!(c.caret(TEXT.len()), (3, 20.0));
        let marked = c.marked(&("海辺".len().."海辺の町で\n\n雨".len()));
        assert_eq!(marked, [(0, 20.0, 40.0), (1, 0.0, 10.0), (3, 0.0, 10.0)]);
    }

    #[test]
    fn a_memo_is_set_again_only_once_it_or_its_length_changed() {
        let style = |line_length: f32| Style {
            mode: WritingMode::Vertical,
            chain: Vec::new(),
            size: 16.0,
            pitch: LINE,
            letter_spacing: 0.0,
            line_length,
            strictness: Strictness::Strict,
            hanging: false,
            tcy: Tcy::TwoDigits,
            standard_mark: ExplicitMark::SesameFilled,
        };
        let (mut sets, times) = (Sets::default(), Cell::new(0));
        let (one, two) = (EntityId::from(1u64), EntityId::from(2u64));
        let set = |sets: &Sets, memo: EntityId, text: &'static str, length: f32| {
            let columns = sets.kept(memo, text.into(), style(length), |text, _| {
                times.set(times.get() + 1);
                Columns::set(text, length, four)
            });
            (columns.count, times.get())
        };
        assert_eq!(set(&sets, one, TEXT, 40.0), (4, 1));
        assert_eq!(set(&sets, one, TEXT, 40.0), (4, 1), "the next frame");
        assert_eq!(set(&sets, one, TEXT, 80.0), (4, 2), "another length");
        assert_eq!(set(&sets, two, "雨", 40.0), (1, 3), "another memo");
        assert_eq!(set(&sets, one, TEXT, 40.0), (4, 3), "both lengths are kept");
        assert_eq!(set(&sets, one, "雨", 40.0), (1, 4), "it was written on");
        sets.retain(&HashSet::from([two]));
        assert_eq!(set(&sets, two, "雨", 40.0), (1, 4));
        assert_eq!(set(&sets, one, "雨", 40.0), (1, 5));
    }

    #[test]
    fn arrows_go_down_the_column_and_left_to_the_next() {
        let c = set();
        assert_eq!(c.go(TEXT, 0, Go::On), "海".len());
        assert_eq!(c.go(TEXT, "海".len(), Go::Back), 0);
        assert_eq!(c.go(TEXT, 0, Go::NextColumn), "海辺の町".len());
        assert_eq!(c.go(TEXT, TEXT.len(), Go::LastColumn), "海辺の町で\n".len());
        assert_eq!(c.go(TEXT, TEXT.len(), Go::NextColumn), TEXT.len());
        assert_eq!(c.go(TEXT, "海".len(), Go::LastColumn), 0);
        assert_eq!(c.go(TEXT, TEXT.len(), Go::Head), "海辺の町で\n\n".len());
        assert_eq!(c.go(TEXT, "海辺の町で\n\n".len(), Go::Foot), TEXT.len());
    }

    #[test]
    fn a_double_click_takes_a_word_and_a_third_the_paragraph() {
        assert_eq!(paragraph(TEXT, 3), 0.."海辺の町で".len());
        assert_eq!(paragraph(TEXT, TEXT.len()), "海辺の町で\n\n".len()..TEXT.len());
        assert_eq!(paragraph("海", 7), 0..3, "a place in a text that was longer");
        assert_eq!(paragraph("海", 2), 0..3);
        assert_eq!(word("rain falls", 1), 0..4);
        assert_eq!(word("rain", 4), 4..4);
    }
}
