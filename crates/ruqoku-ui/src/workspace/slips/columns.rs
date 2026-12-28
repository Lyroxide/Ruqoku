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
    App, Bounds, ClipboardItem, Context, Div, ElementInputHandler, Entity, EntityId, EntityInputHandler, Focusable,
    HitboxBehavior, InputHandler, InteractiveElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, Point, SharedString, Stateful, Styled, TextInputConfiguration, UTF16Selection,
    Window, canvas, div, fill, point, px, size,
};

use ruqoku_core::doc::Paragraph;
use ruqoku_core::project::WritingMode;
use ruqoku_core::settings::Tcy;
use ruqoku_core::text;
use ruqoku_editor::{EditorConfig, Typeface, tategaki};
use ruqoku_text::{Affinity, ParagraphLayout, Style};

use super::place::LINE;
use crate::scale;
use crate::theme::Chrome;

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

const LAYOUTS_PER_MEMO: usize = 4;

type CachedLayout = (Style, SharedString, Rc<Columns>);

#[derive(Default)]
pub struct LayoutCache(RefCell<HashMap<EntityId, Vec<CachedLayout>>>);

impl LayoutCache {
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
        let layouts = memos.entry(memo).or_default();
        if let Some((.., columns)) = layouts.iter().find(|(s, t, _)| *s == style && *t == text) {
            return columns.clone();
        }
        let columns = Rc::new(set(&text, &style));
        layouts.retain(|(_, t, _)| *t == text);
        if layouts.len() == LAYOUTS_PER_MEMO {
            layouts.remove(0);
        }
        layouts.push((style, text, columns.clone()));
        columns
    }

    pub fn retain(&mut self, live: &HashSet<EntityId>) {
        self.0.get_mut().retain(|memo, _| live.contains(memo));
    }
}

struct Part {
    start: usize,
    column: usize,
    set: ParagraphLayout,
}

pub(super) type Hit = (usize, Affinity);

pub struct Columns {
    parts: Vec<Part>,
    count: usize,
    length: f32,
}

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

    pub fn width(&self) -> f32 {
        self.count as f32 * LINE
    }

    pub fn caret(&self, (offset, affinity): Hit) -> (usize, f32) {
        let part = &self.parts[self.parts.partition_point(|p| p.start <= offset) - 1];
        let caret = part.set.caret(offset - part.start, affinity);
        (part.column + caret.line, caret.inline)
    }

    fn at(&self, column: usize, down: f32) -> Hit {
        let part = &self.parts[self.parts.partition_point(|p| p.column <= column) - 1];
        let line = (column - part.column).min(part.set.line_count() - 1);
        let (offset, affinity) = part.set.hit_line(line, down, None);
        (part.start + offset, affinity)
    }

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

    fn go(&self, text: &str, from: Hit, go: Go) -> Hit {
        let (column, down) = self.caret(from);
        match go {
            Go::Back => (text::prev_boundary(text, from.0), Affinity::Downstream),
            Go::On => (text::next_boundary(text, from.0), Affinity::Downstream),
            Go::NextColumn if column + 1 >= self.count => (text.len(), Affinity::Downstream),
            Go::NextColumn => self.at(column + 1, down),
            Go::LastColumn => column.checked_sub(1).map_or((0, Affinity::Downstream), |column| self.at(column, down)),
            Go::Head => self.at(column, 0.0),
            Go::Foot => self.at(column, f32::MAX),
        }
    }
}

// The text field knows the byte range, but not which side of a wrap
// the writer picked. Only a caret at that same offset keeps its affinity.
#[derive(Default)]
pub(super) struct Pen {
    upstream: Cell<Option<usize>>,
    drag: Cell<Option<Drag>>,
}

impl Pen {
    fn hit(&self, offset: usize) -> Hit {
        (offset, if self.upstream.get() == Some(offset) { Affinity::Upstream } else { Affinity::Downstream })
    }

    pub(super) fn follow(&self, offset: usize) -> Hit {
        if self.upstream.get() != Some(offset) {
            self.upstream.set(None);
        }
        self.hit(offset)
    }

    fn select(&self, anchor: usize, (head, affinity): Hit, state: &mut TextareaState, cx: &mut Context<TextareaState>) {
        let range = anchor.min(head)..anchor.max(head);
        let changed = self.hit(head).1 != affinity;
        self.upstream.set((affinity == Affinity::Upstream).then_some(head));
        if state.selected_range() != range || state.is_selection_reversed() != (head < anchor) {
            state.set_selected_range_with_direction(range, head < anchor, cx);
        } else if changed {
            cx.notify();
        }
    }
}

fn ends(state: &TextareaState) -> (usize, usize) {
    let range = state.selected_range();
    if state.is_selection_reversed() { (range.end, range.start) } else { (range.start, range.end) }
}

#[derive(Clone, Copy)]
enum Unit {
    Character,
    Word,
    Paragraph,
}

impl Unit {
    fn range(self, text: &str, at: usize) -> Range<usize> {
        match self {
            Self::Character => at..at,
            Self::Word => word(text, at),
            Self::Paragraph => paragraph(text, at),
        }
    }
}

#[derive(Clone, Copy)]
struct Drag {
    start: usize,
    end: usize,
    unit: Unit,
}

impl Drag {
    fn to(self, text: &str, hit: Hit) -> (usize, Hit) {
        if matches!(self.unit, Unit::Character) {
            return (self.start, hit);
        }
        let now = self.unit.range(text, hit.0);
        if now.start < self.start {
            (self.end, (now.start, Affinity::Downstream))
        } else {
            (self.start, (now.end.max(self.end), Affinity::Upstream))
        }
    }
}

fn key<A>(
    input: &Entity<TextareaState>,
    columns: &Rc<Columns>,
    pen: &Rc<Pen>,
    go: Go,
    extend: bool,
) -> impl Fn(&A, &mut Window, &mut App) + use<A> {
    let (input, columns, pen) = (input.clone(), columns.clone(), pen.clone());
    move |_, _, cx| {
        cx.stop_propagation();
        input.update(cx, |s, cx| {
            let (anchor, head) = ends(s);
            let to = match go {
                Go::Back if !extend && anchor != head => (anchor.min(head), Affinity::Downstream),
                Go::On if !extend && anchor != head => (anchor.max(head), Affinity::Upstream),
                _ => columns.go(&s.value(), pen.follow(head), go),
            };
            pen.select(if extend { anchor } else { to.0 }, to, s, cx);
        });
    }
}

fn column_box(area: Bounds<Pixels>, column: usize, from: f32, to: f32) -> Bounds<Pixels> {
    let left = area.right() - px((column + 1) as f32 * LINE);
    Bounds::new(point(left, area.top() + px(from)), size(px(LINE), px(to - from)))
}

struct ColumnsInputHandler {
    field: ElementInputHandler<TextareaState>,
    input: Entity<TextareaState>,
    columns: Rc<Columns>,
    pen: Rc<Pen>,
    area: Bounds<Pixels>,
}

impl InputHandler for ColumnsInputHandler {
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
        let (column, down) = self.columns.caret(self.pen.hit(offset));
        Some(column_box(self.area, column, down, down + scale::LIST.as_f32()))
    }

    fn character_index_for_point(&mut self, at: Point<Pixels>, _: &mut Window, cx: &mut App) -> Option<usize> {
        let (offset, _) = under(&self.columns, self.area, at);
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

fn under(columns: &Columns, area: Bounds<Pixels>, at: Point<Pixels>) -> Hit {
    let column = ((area.right() - at.x).as_f32() / LINE).floor().max(0.0) as usize;
    columns.at(column.min(columns.count.saturating_sub(1)), (at.y - area.top()).as_f32())
}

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

pub fn field(
    input: &Entity<TextareaState>,
    columns: Rc<Columns>,
    label: SharedString,
    pen: Rc<Pen>,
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
    let caret = columns.caret(pen.hit(head));
    let length = columns.length;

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

    let hands = {
        let (input, columns, pen) = (input.clone(), columns.clone(), pen.clone());
        canvas(
            |area, window, _| window.insert_hitbox(area, HitboxBehavior::Normal),
            move |area, hitbox, window, cx| {
                let focus = input.read(cx).focus_handle(cx);
                let handler = ColumnsInputHandler {
                    field: ElementInputHandler::new(area, input.clone()),
                    input: input.clone(),
                    columns: columns.clone(),
                    pen: pen.clone(),
                    area,
                };
                window.handle_input(&focus, handler, cx);
                let (pressed, set, held) = (input.clone(), columns.clone(), pen.clone());
                window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                    if !phase.bubble() || ev.button != MouseButton::Left || !hitbox.is_hovered(window) {
                        return;
                    }
                    let at = under(&set, area, ev.position);
                    pressed.update(cx, |s, cx| {
                        s.focus(window, cx);
                        let unit = match ev.click_count {
                            1 => Unit::Character,
                            2 => Unit::Word,
                            _ => Unit::Paragraph,
                        };
                        let first = if ev.click_count == 1 && ev.modifiers.shift { ends(s).0 } else { at.0 };
                        let Range { start, end } = unit.range(&s.value(), first);
                        let drag = Drag { start, end, unit };
                        held.drag.set(Some(drag));
                        let (anchor, head) = drag.to(&s.value(), at);
                        held.select(anchor, head, s, cx);
                    });
                    window.prevent_default();
                    cx.stop_propagation();
                });
                let held = pen.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                    let Some(drag) = held.drag.get().filter(|_| phase.capture()) else { return };
                    if ev.pressed_button != Some(MouseButton::Left) {
                        return held.drag.set(None);
                    }
                    let at = under(&columns, area, ev.position);
                    input.update(cx, |s, cx| {
                        let (anchor, head) = drag.to(&s.value(), at);
                        held.select(anchor, head, s, cx);
                    });
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, _| {
                    if phase.capture() {
                        pen.drag.set(None);
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    };

    let (words, ink) = if value.is_empty() { (&hint, c.muted) } else { (&value, c.fg) };
    div()
        .id("memo-columns")
        .debug_selector(|| "memo-columns".into())
        .relative()
        .flex_none()
        .w(px(columns.width()))
        .h(px(length))
        .cursor_vertical_text()
        .capture_action(key::<MoveUp>(input, &columns, &pen, Go::Back, false))
        .capture_action(key::<MoveDown>(input, &columns, &pen, Go::On, false))
        .capture_action(key::<MoveLeft>(input, &columns, &pen, Go::NextColumn, false))
        .capture_action(key::<MoveRight>(input, &columns, &pen, Go::LastColumn, false))
        .capture_action(key::<MoveHome>(input, &columns, &pen, Go::Head, false))
        .capture_action(key::<MoveEnd>(input, &columns, &pen, Go::Foot, false))
        .capture_action(key::<SelectUp>(input, &columns, &pen, Go::Back, true))
        .capture_action(key::<SelectDown>(input, &columns, &pen, Go::On, true))
        .capture_action(key::<SelectLeft>(input, &columns, &pen, Go::NextColumn, true))
        .capture_action(key::<SelectRight>(input, &columns, &pen, Go::LastColumn, true))
        .capture_action(key::<SelectToStartOfLine>(input, &columns, &pen, Go::Head, true))
        .capture_action(key::<SelectToEndOfLine>(input, &columns, &pen, Go::Foot, true))
        .child(
            div().absolute().top_0().right_0().size(px(1.0)).overflow_hidden().opacity(0.0).child(
                div().w(px(480.0)).child(Textarea::new(input).appearance(false).aria_label(label)),
            ),
        )
        .child(under_text)
        .child(div().absolute().inset_0().child(read(words, ink)))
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
    let at = text.floor_char_boundary(at);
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
        assert_eq!(c.caret((0, Affinity::Downstream)), (0, 0.0));
        assert_eq!(c.caret(("海辺".len(), Affinity::Downstream)), (0, 20.0));
        assert_eq!(c.caret(("海辺の町で".len(), Affinity::Downstream)), (1, 10.0));
        assert_eq!(c.caret(("海辺の町で\n".len(), Affinity::Downstream)), (2, 0.0), "the empty line");
        assert_eq!(c.caret((TEXT.len(), Affinity::Downstream)), (3, 20.0));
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
        let (mut layouts, times) = (LayoutCache::default(), Cell::new(0));
        let (one, two) = (EntityId::from(1u64), EntityId::from(2u64));
        let set = |layouts: &LayoutCache, memo: EntityId, text: &'static str, length: f32| {
            let columns = layouts.kept(memo, text.into(), style(length), |text, _| {
                times.set(times.get() + 1);
                Columns::set(text, length, four)
            });
            (columns.count, times.get())
        };
        assert_eq!(set(&layouts, one, TEXT, 40.0), (4, 1));
        assert_eq!(set(&layouts, one, TEXT, 40.0), (4, 1), "the next frame");
        assert_eq!(set(&layouts, one, TEXT, 80.0), (4, 2), "another length");
        assert_eq!(set(&layouts, two, "雨", 40.0), (1, 3), "another memo");
        assert_eq!(set(&layouts, one, TEXT, 40.0), (4, 3), "both lengths are kept");
        assert_eq!(set(&layouts, one, "雨", 40.0), (1, 4), "it was written on");
        layouts.retain(&HashSet::from([two]));
        assert_eq!(set(&layouts, two, "雨", 40.0), (1, 4));
        assert_eq!(set(&layouts, one, "雨", 40.0), (1, 5));
    }

    #[test]
    fn arrows_go_down_the_column_and_left_to_the_next() {
        let c = set();
        let foot = c.go(TEXT, (0, Affinity::Downstream), Go::Foot);
        assert_eq!(c.caret(foot), (0, 40.0));
        assert_eq!(c.go(TEXT, foot, Go::Foot), foot);
        assert_eq!(c.at(0, 75.0), foot);
        assert_eq!(c.caret((foot.0, Affinity::Downstream)), (1, 0.0));
        assert_eq!(c.go(TEXT, (0, Affinity::Downstream), Go::On).0, "海".len());
        assert_eq!(c.go(TEXT, ("海".len(), Affinity::Downstream), Go::Back).0, 0);
        assert_eq!(c.go(TEXT, (0, Affinity::Downstream), Go::NextColumn).0, "海辺の町".len());
        assert_eq!(c.go(TEXT, (TEXT.len(), Affinity::Downstream), Go::LastColumn).0, "海辺の町で\n".len());
        assert_eq!(c.go(TEXT, (TEXT.len(), Affinity::Downstream), Go::NextColumn).0, TEXT.len());
        assert_eq!(c.go(TEXT, ("海".len(), Affinity::Downstream), Go::LastColumn).0, 0);
        assert_eq!(c.go(TEXT, (TEXT.len(), Affinity::Downstream), Go::Head).0, "海辺の町で\n\n".len());
        assert_eq!(c.go(TEXT, ("海辺の町で\n\n".len(), Affinity::Downstream), Go::Foot).0, TEXT.len());
    }

    #[test]
    fn a_double_click_takes_a_word_and_a_third_the_paragraph() {
        assert_eq!(paragraph(TEXT, 3), 0.."海辺の町で".len());
        assert_eq!(paragraph(TEXT, TEXT.len()), "海辺の町で\n\n".len()..TEXT.len());
        assert_eq!(paragraph("海", 7), 0..3, "a place in a text that was longer");
        assert_eq!(paragraph("海", 2), 0..3);
        assert_eq!(word("rain falls", 1), 0..4);
        assert_eq!(word("rain", 4), 4..4);
        let drag = Drag { start: 5, end: 10, unit: Unit::Word };
        let at = |i| drag.to("rain falls again", (i, Affinity::Downstream));
        assert_eq!(at(7), (5, (10, Affinity::Upstream)));
        assert_eq!(at(2), (10, (0, Affinity::Downstream)));
        assert_eq!(at(12), (5, (16, Affinity::Upstream)));
    }
}
