//! The notes in the margin.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::VisualTestContext;

use ruqoku_core::comments::{Kind, Target};
use ruqoku_core::doc::Pos;
use ruqoku_core::settings::HeadMargin;
use ruqoku_core::theme::{BuiltIn, Color, Colors};
use ruqoku_editor::HeadNote;
use ruqoku_editor::colors::hsla;

use super::*;

/// What a note takes across the lines: its kind, and each of its own lines.
const TAG: f32 = 20.0;
const LINE: f32 = 25.0;
const MARK: f32 = 24.0;
/// How many characters each paragraph of `lines` has.
const CHARS: usize = 12;

fn lines(cx: &mut TestAppContext, count: usize) -> Entity<DocModel> {
    model(cx, &vec!["あ".repeat(CHARS); count].join("\n"), plain_assists())
}

/// Adds a note about some characters of a paragraph.
fn note(
    cx: &mut TestAppContext,
    m: &Entity<DocModel>,
    para: usize,
    chars: std::ops::Range<usize>,
    kind: Kind,
    body: &str,
) -> String {
    let range = Pos::new(para, 3 * chars.start)..Pos::new(para, 3 * chars.end);
    m.update(cx, |m, cx| m.add_comment(range, kind, body.into(), cx)).id
}

fn link() -> Target {
    Target::Document(ItemId::parse("elsewhere").unwrap())
}

/// Whether notes are written out or folded into marks is up to the test, not
/// to the size of its window.
fn marks_only(cx: &mut TestAppContext, on: bool) {
    settings(cx, |s| s.head_notes.margin = Some(if on { HeadMargin::Marks } else { HeadMargin::Full }));
}

fn boxed(mode: WritingMode, b: Bounds<Pixels>) -> LineBox {
    LineBox::new(mode, (b.left().as_f32(), b.top().as_f32(), b.right().as_f32(), b.bottom().as_f32()))
}

impl Ed {
    fn notes(&self, cx: &mut TestAppContext) -> Vec<HeadNote> {
        self.with(cx, frame);
        self.view.read_with(cx, |v, _| v.head_notes())
    }

    /// The boxes of the next frame that are filled with a colour of the theme
    /// and that `pick` picks by their size along a line and across it.
    fn filled(
        &self,
        cx: &mut TestAppContext,
        mode: WritingMode,
        color: impl Fn(&Colors) -> Color,
        pick: impl Fn(f32, f32) -> bool,
    ) -> Vec<LineBox> {
        self.with(cx, |w, cx| {
            frame(w, cx);
            let k = w.scale_factor();
            let color = hsla(color(cx.global::<EditorConfig>().colors()));
            let quads = w.painted_quads();
            let filled = quads.iter().filter(|q| q.background.as_solid() == Some(color));
            let boxes = filled.map(|q| {
                let (left, top) = (q.bounds.origin.x.0 / k, q.bounds.origin.y.0 / k);
                let (width, height) = (q.bounds.size.width.0 / k, q.bounds.size.height.0 / k);
                LineBox::new(mode, (left, top, left + width, top + height))
            });
            // The framework paints a rounded shape as strips that all carry its bounds.
            boxes.filter(|b| pick(b.i1 - b.i0, b.b1 - b.b0)).fold(Vec::new(), |mut kept, b| {
                if !kept.contains(&b) {
                    kept.push(b);
                }
                kept
            })
        })
    }

    /// What has been painted under a name a test can ask for.
    fn named(&self, cx: &mut TestAppContext, name: &'static str) -> Option<Bounds<Pixels>> {
        VisualTestContext::from_window(self.window, cx).debug_bounds(name)
    }

    /// The middle of the ruled line before a paragraph of one line.
    fn rule_before(&self, cx: &mut TestAppContext, mode: WritingMode, para: usize) -> f32 {
        let (above, below) = (self.caret_box(cx, mode, para - 1, 0), self.caret_box(cx, mode, para, 0));
        (above.b1 + below.b0) / 2.0
    }

    /// The middle of some characters of `lines`.
    fn over_words(&self, cx: &mut TestAppContext, para: usize, chars: std::ops::Range<usize>) -> Point<Pixels> {
        let start = para * (CHARS + 1);
        self.text_bounds(cx, start + chars.start..start + chars.end).center()
    }
}

#[gpui::test]
fn a_note_stands_in_the_margin_over_the_ruled_line_before_its_line(cx: &mut TestAppContext) {
    setup(cx);
    marks_only(cx, false);
    let m = lines(cx, 30);
    let id = note(cx, &m, 4, 2..4, Kind::REVISION, "短く");
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let rule = ed.rule_before(cx, mode, 4);
        let notes = ed.notes(cx);
        let [one] = &notes[..] else { panic!("{mode:?}: one note, not {notes:?}") };
        assert_eq!((&one.comments[..], one.folded, one.lines), (std::slice::from_ref(&id), false, (1, 1)), "{mode:?}");
        let b = boxed(mode, one.bounds);
        assert!((b.b0 + TAG / 2.0 - rule).abs() <= 1.0, "{mode:?}: {b:?} is over the line at {rule}");
        assert!(near(b.b1 - b.b0, TAG + LINE), "{mode:?}: {b:?}");
        let head = ed.view.read_with(cx, |v, _| v.head()).expect("a margin");
        let text = boxed(mode, ed.page(cx).text);
        match mode {
            WritingMode::Vertical => assert!(near(b.i1, head.foot) && b.i1 + head.zone < text.i0, "{b:?} {text:?}"),
            WritingMode::Horizontal => assert!(near(b.i0, head.foot) && b.i0 - head.zone > text.i1, "{b:?} {text:?}"),
        }
    }
}

#[gpui::test]
fn a_thread_joins_a_note_to_the_head_of_its_passage(cx: &mut TestAppContext) {
    setup(cx);
    marks_only(cx, false);
    let m = lines(cx, 30);
    note(cx, &m, 4, 3..6, Kind::REVISION, "短く");
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let rule = ed.rule_before(cx, mode, 4);
        let words = (ed.caret_box(cx, mode, 4, 9).i0, ed.caret_box(cx, mode, 4, 18).i0);
        // Away from the note, which would light it.
        ed.select(cx, (0, 0, 0), (0, 0, 0));
        let threads = ed.filled(cx, mode, |c| c.revision.line, |_, across| across <= 1.01);
        assert!(!threads.is_empty(), "{mode:?}");
        assert!(threads.iter().all(|t| (t.mid() - rule).abs() <= 1.0), "{mode:?}: straight down {rule}: {threads:?}");
        let from = threads.iter().map(|t| t.i0).fold(f32::INFINITY, f32::min);
        let to = threads.iter().map(|t| t.i1).fold(f32::NEG_INFINITY, f32::max);
        let head = ed.view.read_with(cx, |v, _| v.head()).expect("a margin");
        let end = match mode {
            WritingMode::Vertical => {
                assert!(from < head.foot, "from the note at the foot of the margin: {threads:?}");
                assert!((to - (words.0 - 2.0)).abs() <= 1.5, "all the way to {}: {threads:?}", words.0);
                to
            }
            WritingMode::Horizontal => {
                assert!(to > head.foot - 10.0, "from the note beside the text: {threads:?}");
                assert!((from - (words.1 + 2.0)).abs() <= 1.5, "all the way to {}: {threads:?}", words.1);
                from
            }
        };
        let dots = ed.filled(cx, mode, |c| c.revision.line, |along, across| near(along, 7.0) && near(across, 7.0));
        let at_the_words = |d: &LineBox| ((d.i0 + d.i1) / 2.0 - end).abs() <= 1.0 && (d.mid() - rule).abs() <= 1.0;
        assert!(dots.len() == 2 && dots.iter().any(at_the_words), "{mode:?}: a dot at each end: {dots:?}");
    }
}

#[gpui::test]
fn several_of_one_kind_on_one_line_have_numbers(cx: &mut TestAppContext) {
    setup(cx);
    marks_only(cx, false);
    let numbered = |along: f32, across: f32| near(along, 17.0) && near(across, 17.0);
    for mode in MODES {
        let m = lines(cx, 30);
        note(cx, &m, 6, 0..2, Kind::REVISION, "短く");
        note(cx, &m, 6, 3..4, Kind::FORESHADOWING, "傘");
        let ed = open(cx, std::slice::from_ref(&m), mode);
        assert!(ed.filled(cx, mode, |c| c.page, numbered).is_empty(), "{mode:?}: one of each needs none");
        note(cx, &m, 6, 6..8, Kind::REVISION, "語順");
        let numbers = ed.filled(cx, mode, |c| c.page, numbered);
        assert_eq!(numbers.len(), 4, "{mode:?}: on both notes and at the words of both: {numbers:?}");
    }
}

#[gpui::test]
fn numbers_at_one_passage_stand_side_by_side(cx: &mut TestAppContext) {
    setup(cx);
    marks_only(cx, false);
    let m = lines(cx, 30);
    for body in ["短く", "語順"] {
        note(cx, &m, 6, 4..6, Kind::REVISION, body);
    }
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let numbers = ed.filled(cx, mode, |c| c.page, |along, across| near(along, 17.0) && near(across, 17.0));
        assert_eq!(numbers.len(), 4, "{mode:?}: on both notes, and one for each at the words: {numbers:?}");
        for (k, a) in numbers.iter().enumerate() {
            let clear = |b: &LineBox| a.i1 <= b.i0 || b.i1 <= a.i0 || a.b1 <= b.b0 || b.b1 <= a.b0;
            assert!(numbers[k + 1..].iter().all(clear), "{mode:?}: none is over another: {numbers:?}");
        }
    }
}

#[gpui::test]
fn every_note_of_a_text_that_fits_the_view_shows(cx: &mut TestAppContext) {
    setup(cx);
    marks_only(cx, false);
    // As many lines as the view holds, and more notes than there is room for.
    for (mode, count) in [(WritingMode::Horizontal, 13), (WritingMode::Vertical, 15)] {
        let m = lines(cx, count);
        let ids: Vec<String> = (0..count).map(|para| note(cx, &m, para, 1..3, Kind::REVISION, "短く")).collect();
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let notes = ed.notes(cx);
        let shown: Vec<String> = notes.iter().flat_map(|n| n.comments.clone()).collect();
        assert_eq!(shown, ids, "{mode:?}");
        assert!(notes.iter().any(|n| !n.folded), "{mode:?}: those there is room for are written out");
        ed.wheel(cx, 500.0);
        assert_eq!(ed.scroll(cx), 0.0, "{mode:?}: nothing would have scrolled to the others");
    }
}

#[gpui::test]
fn a_low_margin_has_a_round_mark_for_each_line(cx: &mut TestAppContext) {
    setup(cx);
    marks_only(cx, true);
    let m = lines(cx, 30);
    let ids = [
        note(cx, &m, 6, 0..2, Kind::REVISION, "短く"),
        note(cx, &m, 6, 4..5, Kind::FORESHADOWING, "傘"),
        note(cx, &m, 9, 0..2, Kind::Link(link()), ""),
    ];
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.view.update(cx, |v, cx| v.set_synopses(vec![Some("雨の日の話".into())], cx));
        let notes = ed.notes(cx);
        let whose: Vec<&[String]> = notes.iter().map(|n| &n.comments[..]).collect();
        assert_eq!(whose, [&[] as &[String], &ids[..2], &ids[2..]], "{mode:?}");
        assert!(notes.iter().all(|n| n.folded && n.lines.0 == 0), "{mode:?}: {notes:?}");
        for n in &notes[1..] {
            let (w, h) = (n.bounds.size.width.as_f32(), n.bounds.size.height.as_f32());
            assert!(near(w, MARK) && near(h, MARK), "{mode:?}: {n:?}");
        }
        assert!(notes[0].bounds.size.width.as_f32() > 1.5 * MARK, "{mode:?}: a synopsis keeps its name");
    }
}

#[gpui::test]
fn there_are_no_notes_where_there_is_no_margin(cx: &mut TestAppContext) {
    setup(cx);
    let m = lines(cx, 10);
    note(cx, &m, 2, 0..2, Kind::REVISION, "短く");
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        assert_eq!(ed.notes(cx).len(), 1, "{mode:?}");
        settings(cx, |s| s.head_notes.revisions = false);
        assert!(ed.notes(cx).is_empty(), "{mode:?}: of a kind that isn't shown");
        settings(cx, |s| s.head_notes.revisions = true);
        assert_eq!(ed.notes(cx).len(), 1, "{mode:?}");
        look(cx, &ed, |_| {});
        assert!(ed.notes(cx).is_empty(), "{mode:?}: in focus mode");
    }
}

#[gpui::test]
fn the_notes_at_the_caret_or_under_the_pointer_are_lit(cx: &mut TestAppContext) {
    setup(cx);
    marks_only(cx, false);
    let m = lines(cx, 30);
    let (one, other) = (
        note(cx, &m, 3, 2..5, Kind::REVISION, "短く"),
        note(cx, &m, 8, 2..5, Kind::REVISION, "語順"),
    );
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let lit = |cx: &mut TestAppContext| -> Vec<String> {
            ed.notes(cx).iter().filter(|n| n.lit).flat_map(|n| n.comments.clone()).collect()
        };
        let deeper = |cx: &mut TestAppContext| ed.filled(cx, mode, |c| c.revision.active, |_, _| true).len();
        assert!(lit(cx).is_empty() && deeper(cx) == 0, "{mode:?}: the caret is elsewhere");
        ed.select(cx, (0, 3, 0), (0, 3, 0));
        assert_eq!((lit(cx), deeper(cx)), (vec![one.clone()], 1), "{mode:?}: the note of the caret's paragraph");

        let words = ed.over_words(cx, 8, 2..5);
        ed.point(cx, words, None);
        assert_eq!((lit(cx), deeper(cx)), (vec![other.clone()], 1), "{mode:?}: whose words are pointed at");
        let beside = ed.over_words(cx, 8, 8..9);
        ed.point(cx, beside, None);
        assert_eq!(lit(cx), [one.clone()], "{mode:?}: and back to the caret's");
        let shown = ed.notes(cx);
        let far = shown.iter().find(|n| n.comments == [other.clone()]).expect("the other note").bounds.center();
        ed.point(cx, far, None);
        assert_eq!((lit(cx), deeper(cx)), (vec![other.clone()], 1), "{mode:?}: a note lights its words");
        assert_eq!(ed.named(cx, "head-slip"), None, "{mode:?}: there is no more to it than it shows");
        ed.point(cx, beside, None);
        assert_eq!(lit(cx), [one.clone()], "{mode:?}");
    }
}

#[gpui::test]
fn a_note_that_is_cut_short_opens_a_slip_with_all_of_it(cx: &mut TestAppContext) {
    setup(cx);
    marks_only(cx, false);
    let m = lines(cx, 30);
    let long = "この場面はもう少し短くして、雨の音だけを残すほうがいいかもしれない。".repeat(2);
    for from in [0, 3, 6] {
        note(cx, &m, 6, from..from + 2, Kind::REVISION, &long);
    }
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let notes = ed.notes(cx);
        let cut = notes.iter().find(|n| n.lines.0 < n.lines.1).unwrap_or_else(|| panic!("{mode:?}: {notes:?}"));
        let (written, whole) = cut.lines;
        assert!(written >= 2 && !cut.folded, "{mode:?}: {cut:?}");
        assert_eq!(ed.named(cx, "head-slip"), None, "{mode:?}: only when it is asked for");

        ed.point(cx, cut.bounds.center(), None);
        let slip = ed.named(cx, "head-slip").unwrap_or_else(|| panic!("{mode:?}: a slip"));
        let b = boxed(mode, slip);
        assert!(b.b1 - b.b0 > TAG + (whole - 1) as f32 * LINE, "{mode:?}: room for {whole} lines: {b:?}");
        assert!(slip.contains(&cut.bounds.center()), "{mode:?}: it opens over the note");
        // Out over the slip, past the note.
        let past = boxed(mode, cut.bounds).b1 + 6.0;
        let on_slip = match mode {
            WritingMode::Vertical => gpui_kit::point(px(-past), slip.center().y),
            WritingMode::Horizontal => gpui_kit::point(slip.center().x, px(past)),
        };
        ed.point(cx, on_slip, None);
        assert_eq!(ed.named(cx, "head-slip"), Some(slip), "{mode:?}: it stays while the pointer is on it");
        let away = ed.over_words(cx, 0, 4..5);
        ed.point(cx, away, None);
        ed.with(cx, frame);
        assert_eq!(ed.named(cx, "head-slip"), None, "{mode:?}: and goes with the pointer");
    }
}

#[gpui::test]
fn a_pressed_note_opens_where_it_belongs(cx: &mut TestAppContext) {
    setup(cx);
    let m = lines(cx, 30);
    let ids = [
        note(cx, &m, 6, 0..2, Kind::REVISION, "短く"),
        note(cx, &m, 6, 4..5, Kind::FORESHADOWING, "傘"),
        note(cx, &m, 12, 0..2, Kind::Link(link()), ""),
    ];
    for mode in MODES {
        marks_only(cx, false);
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.view.update(cx, |v, cx| v.set_synopses(vec![Some("雨の日の話".into())], cx));
        let told = Rc::new(RefCell::new(Vec::new()));
        let seen = told.clone();
        let _sub = cx.update(|cx| {
            cx.subscribe(&ed.view, move |_, ev: &EditorEvent, _| match ev {
                EditorEvent::NoteOpened { item, comments } => {
                    seen.borrow_mut().push((item.to_string(), comments.clone()));
                }
                EditorEvent::Open(Meant::Link(l)) => {
                    seen.borrow_mut().push((l.target.doc().to_string(), vec![l.note.clone()]));
                }
                _ => {}
            })
        });
        let press = |cx: &mut TestAppContext, comments: &[String]| {
            let shown = ed.notes(cx);
            let note = shown.iter().find(|n| n.comments == comments);
            let at = note.unwrap_or_else(|| panic!("{mode:?}: {comments:?} among {shown:?}")).bounds.center();
            ed.click(cx, at);
        };
        press(cx, &[]);
        assert_eq!(told.take(), [("doc".to_string(), vec![])], "{mode:?}: the synopsis");
        for id in &ids[..2] {
            press(cx, std::slice::from_ref(id));
            assert_eq!(told.take(), [("doc".to_string(), vec![id.clone()])], "{mode:?}");
        }
        press(cx, &ids[2..]);
        assert_eq!(told.take(), [("elsewhere".to_string(), ids[2..].to_vec())], "{mode:?}: a link is followed");

        marks_only(cx, true);
        press(cx, &ids[..2]);
        assert_eq!(told.take(), [("doc".to_string(), ids[..2].to_vec())], "{mode:?}: a mark opens all it stands for");
        let shown = ed.notes(cx);
        let mark = shown.iter().find(|n| n.comments.len() == 2).expect("the mark").bounds.center();
        ed.point(cx, mark, None);
        let second = ed.named(cx, "head-slip-note-1").expect("both notes on the slip");
        ed.point(cx, second.center(), None);
        ed.click(cx, second.center());
        assert_eq!(told.take(), [("doc".to_string(), vec![ids[1].clone()])], "{mode:?}: and its slip the one pressed");
        assert_eq!(ed.caret(cx), (0, 0), "{mode:?}: the caret stays");
    }
}

#[gpui::test]
fn notes_scroll_with_their_lines_and_stay_where_they_are(cx: &mut TestAppContext) {
    setup(cx);
    marks_only(cx, false);
    let m = lines(cx, 300);
    let bodies = ["短く", "この一文は前の章と重なるので、どちらかを削る", "語順"];
    for (k, para) in (2..290).step_by(4).enumerate() {
        let kind = if k % 3 == 0 { Kind::FORESHADOWING } else { Kind::REVISION };
        note(cx, &m, para, 1..3, kind, bodies[k % bodies.len()]);
    }
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        // The notes all of which shows, and where they are in the text.
        let whole = |cx: &mut TestAppContext| -> Vec<(HeadNote, f32)> {
            let (notes, scroll) = (ed.notes(cx), ed.scroll(cx));
            let all = |n: &HeadNote| {
                let b = boxed(mode, n.bounds);
                n.folded || near(b.b1 - b.b0, TAG + n.lines.0 as f32 * LINE)
            };
            let at = |n: &HeadNote| boxed(mode, n.bounds).b0 + scroll;
            notes.iter().filter(|n| all(n)).map(|n| (n.clone(), at(n))).collect()
        };
        let mut before = whole(cx);
        for step in 0..40 {
            ed.wheel(cx, 97.0);
            let now = whole(cx);
            assert!(!now.is_empty(), "{mode:?}: step {step}");
            for (n, at) in &now {
                let Some((o, was)) = before.iter().find(|(o, _)| o.comments == n.comments) else { continue };
                let same = (n.folded, n.lines) == (o.folded, o.lines) && (at - was).abs() <= 1.0;
                assert!(same, "{mode:?}: step {step}: {o:?} at {was} became {n:?} at {at}");
            }
            before = now;
        }
    }
}

#[gpui::test]
fn a_note_half_out_of_view_shows_whole_lines(cx: &mut TestAppContext) {
    setup(cx);
    marks_only(cx, false);
    let m = lines(cx, 120);
    for para in (2..110).step_by(5) {
        note(cx, &m, para, 1..3, Kind::REVISION, "この一文は前の章と重なるので、どちらかを削る");
    }
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let mut parts = 0;
        for _ in 0..30 {
            ed.wheel(cx, 31.0);
            let text = boxed(mode, ed.page(cx).text);
            for n in ed.notes(cx).iter().filter(|n| !n.folded) {
                let b = boxed(mode, n.bounds);
                assert!(b.b0 >= text.b0 - 1.0 && b.b1 <= text.b1 + 1.0, "{mode:?}: {b:?} in {text:?}");
                let across = b.b1 - b.b0;
                let whole = |size: f32| near(size, (size / LINE).round().max(1.0) * LINE);
                assert!(whole(across) || whole(across - TAG), "{mode:?}: {across} of {n:?}");
                parts += usize::from(!near(across, TAG + n.lines.0 as f32 * LINE));
            }
        }
        assert!(parts > 0, "{mode:?}: some were half out of view");
    }
}

#[gpui::test]
fn each_document_has_its_synopsis_at_its_head(cx: &mut TestAppContext) {
    setup(cx);
    marks_only(cx, false);
    let (a, b) = (titled(cx, "A", "一\n二\n三\n四"), titled(cx, "B", "五\n六"));
    for mode in MODES {
        let ed = open(cx, &[a.clone(), b.clone()], mode);
        ed.view.update(cx, |v, cx| v.set_synopses(vec![Some("雨の日。".into()), Some("晴れの日。".into())], cx));
        let last = ed.caret_box(cx, mode, 3, 0);
        let notes = ed.notes(cx);
        let whose: Vec<(usize, usize)> = notes.iter().map(|n| (n.src, n.comments.len())).collect();
        assert_eq!(whose, [(0, 0), (1, 0)], "{mode:?}");
        let (first, second) = (boxed(mode, notes[0].bounds), boxed(mode, notes[1].bounds));
        assert!(first.b1 < second.b0 && second.b0 > last.mid(), "{mode:?}: {first:?} {second:?} {last:?}");
    }
}

#[gpui::test]
fn notes_stay_while_text_is_composed_beside_them(cx: &mut TestAppContext) {
    setup(cx);
    marks_only(cx, false);
    for mode in MODES {
        let m = lines(cx, 20);
        let ids = [note(cx, &m, 4, 2..5, Kind::REVISION, "短く"), note(cx, &m, 5, 0..2, Kind::REVISION, "語順")];
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let shown = |cx: &mut TestAppContext| -> Vec<String> {
            ed.notes(cx).iter().flat_map(|n| n.comments.clone()).collect()
        };
        assert_eq!(shown(cx), ids);
        ed.select(cx, (0, 4, 3), (0, 4, 3));
        ed.ime(cx, |ime, cx| ime.compose_text("あめが", None, cx));
        assert_eq!(shown(cx), ids, "{mode:?}: while it is composed");
        ed.ime(cx, |ime, cx| ime.commit_text("雨が", cx));
        assert_eq!(shown(cx), ids, "{mode:?}: and after");
        // Text over the passage itself.
        ed.select(cx, (0, 4, 0), (0, 5, 6));
        ed.ime(cx, |ime, cx| ime.compose_text("か", None, cx));
        ed.notes(cx);
        ed.ime(cx, |ime, cx| ime.commit_text("風", cx));
        ed.press(cx, "ctrl-z ctrl-z");
        assert_eq!(shown(cx), ids, "{mode:?}: and with the edits undone");
    }
}

#[gpui::test]
fn threads_are_told_apart_without_colour(cx: &mut TestAppContext) {
    setup(cx);
    marks_only(cx, false);
    let m = lines(cx, 30);
    note(cx, &m, 6, 5..8, Kind::FORESHADOWING, "傘");
    for mode in MODES {
        let pieces = |cx: &mut TestAppContext, theme: BuiltIn| {
            settings(cx, |s| s.theme_light = theme.id().into());
            let ed = open(cx, std::slice::from_ref(&m), mode);
            let color = move |c: &Colors| match theme {
                BuiltIn::Eink => c.foreshadowing.line,
                _ => c.foreshadowing.line.film(0.7).over(c.page),
            };
            let thin = |_: f32, across: f32| across <= 1.01;
            ed.filled(cx, mode, color, thin).iter().map(|t| t.i1 - t.i0).collect::<Vec<f32>>()
        };
        let whole = pieces(cx, BuiltIn::Wara);
        assert!(whole.len() <= 3 && whole.iter().any(|&l| l > 60.0), "{mode:?}: one thread: {whole:?}");
        let dashed = pieces(cx, BuiltIn::Eink);
        let short = dashed.iter().filter(|&&l| l <= 5.01).count();
        assert!(short > 8, "{mode:?}: it is dashed: {dashed:?}");
    }
}

#[gpui::test]
fn notes_are_buttons_for_assistive_technology(cx: &mut TestAppContext) {
    setup(cx);
    marks_only(cx, false);
    let m = lines(cx, 30);
    note(cx, &m, 4, 0..2, Kind::REVISION, "ここは短く");
    let nameless = note(cx, &m, 9, 0..2, Kind::Link(link()), "");
    let ed = open(cx, &[m], WritingMode::Vertical);
    let names = std::collections::HashMap::from([(nameless, "転校生".into())]);
    ed.view.update(cx, |v, cx| v.set_note_names(Arc::new(names), cx));
    VisualTestContext::from_window(ed.window, cx).simulate_accessibility_activation();
    ed.with(cx, frame);
    let json = ed.with(cx, |w, _| w.debug_a11y_tree_json()).expect("a tree");
    let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
    let buttons = tree["nodes"].as_object().unwrap().values().filter(|n| n["aria"]["role"] == "Button");
    let labels: Vec<&str> = buttons.filter_map(|n| n["aria"]["label"].as_str()).collect();
    for said in ["ここは短く", "転校生"] {
        assert!(labels.iter().any(|l| l.ends_with(said)), "{said} among {labels:?}");
    }
}
