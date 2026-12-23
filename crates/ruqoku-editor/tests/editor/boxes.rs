//! Where text is in the window, for what the host lays over it.

use ruqoku_core::doc::Pos;

use super::*;

impl Ed {
    /// What of a paragraph's bytes is in view.
    fn boxes(&self, cx: &mut TestAppContext, mode: WritingMode, bytes: std::ops::Range<usize>) -> Vec<LineBox> {
        let range = Pos::new(0, bytes.start)..Pos::new(0, bytes.end);
        let boxes = self.view.update(cx, |v, cx| v.boxes_in_view(0, &range, cx));
        boxes.into_iter().map(|b| line_box(mode, b)).collect()
    }

    /// The cell of a character of the first paragraph, and what stands beside
    /// its line.
    fn cell(&self, cx: &mut TestAppContext, mode: WritingMode, off: usize) -> Option<(LineBox, Vec<LineBox>)> {
        let at = DocPos::new(0, Pos::new(0, off));
        let (cell, beside) = self.view.update(cx, |v, cx| v.cell_in_view(at, cx))?;
        Some((line_box(mode, cell), beside.into_iter().map(|b| line_box(mode, b)).collect()))
    }

    /// How many characters a line has.
    fn line_length(&self, cx: &mut TestAppContext, mode: WritingMode) -> usize {
        let (text, caret) = (line_box(mode, self.page(cx).text), line_box(mode, self.caret_rect(cx)));
        ((text.i1 - text.i0) / (caret.i1 - caret.i0)).round() as usize
    }
}

fn line_box(mode: WritingMode, b: Bounds<Pixels>) -> LineBox {
    LineBox::new(mode, (b.left().as_f32(), b.top().as_f32(), b.right().as_f32(), b.bottom().as_f32()))
}

#[gpui::test]
fn a_combining_mark_at_the_end_of_a_line_is_on_that_line(cx: &mut TestAppContext) {
    setup(cx);
    for mode in MODES {
        let long = {
            let m = model(cx, &"あ".repeat(200), plain_assists());
            open(cx, &[m], mode).line_length(cx, mode)
        };
        let last = 3 * (long - 1);
        let text = format!("{}か\u{3099}{}", "あ".repeat(long - 1), "い".repeat(long));
        let m = model(cx, &text, plain_assists());
        let ed = open(cx, &[m], mode);
        let (cell, _) = ed.cell(cx, mode, last).expect("the last character of the line");
        let (next, _) = ed.cell(cx, mode, last + 6).expect("the one after it");
        assert!(next.b0 > cell.b1 && next.i0 < cell.i0, "{mode:?}: it is on the next line: {cell:?} {next:?}");
        for passage in [last..last + 6, last + 3..last + 6] {
            let boxes = ed.boxes(cx, mode, passage.clone());
            let [one] = boxes[..] else { panic!("{mode:?}: one box for {passage:?}, not {boxes:?}") };
            assert!(near(one.i0, cell.i0) && near(one.i1, cell.i1) && near(one.b0, cell.b0), "{mode:?}: {one:?}");
        }
    }
}

#[gpui::test]
fn of_a_long_paragraph_only_the_lines_in_view_have_boxes(cx: &mut TestAppContext) {
    setup(cx);
    let chars = 12_000;
    let m = model(cx, &"あ".repeat(chars), plain_assists());
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let end = 3 * chars;
        assert_eq!(ed.cell(cx, mode, end - 3), None, "{mode:?}: its end is not in view");
        ed.select(cx, (0, 0, end - 3), (0, 0, end - 3));
        let (cell, _) = ed.cell(cx, mode, end - 3).expect("the last character");
        let caret = line_box(mode, ed.caret_rect(cx));
        assert!(near(cell.i0, caret.i0) && near(cell.b0, caret.b0), "{mode:?}: {cell:?} is where {caret:?} is");
        assert_eq!(ed.cell(cx, mode, 0), None, "{mode:?}: and its start no longer is");

        let page = ed.page(cx);
        let (text, boxes) = (line_box(mode, page.text), ed.boxes(cx, mode, 0..end));
        let most = (text.b1 - text.b0) / page.pitch;
        assert!(boxes.len() > 5 && boxes.len() as f32 <= most + 0.1, "{mode:?}: {} boxes on {most} lines", boxes.len());
        assert!(boxes.windows(2).all(|w| near(w[1].b0 - w[0].b0, page.pitch)), "{mode:?}: one for each: {boxes:?}");
        let within = |b: &LineBox| b.b0 >= text.b0 - 0.5 && b.b1 <= text.b1 + 0.5 && near(b.i0, text.i0);
        assert!(boxes.iter().all(within), "{mode:?}: whole lines, from their start: {boxes:?}");
        let last = boxes[boxes.len() - 1];
        assert!(near(last.b0, cell.b0) && near(last.i1, cell.i1), "{mode:?}: down to {cell:?}: {last:?}");
    }
}

#[gpui::test]
fn a_cell_comes_with_the_readings_beside_its_line(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "前の｜漢字《かんじ》と《《点》》", plain_assists());
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let (cell, beside) = ed.cell(cx, mode, "前の".len()).expect("the word with a reading");
        let [reading, mark] = beside[..] else { panic!("{mode:?}: a reading and a mark, not {beside:?}") };
        let (em, end) = (cell.i1 - cell.i0, cell.i0 + 2.0 * (cell.i1 - cell.i0));
        assert!(reading.i0 >= cell.i0 - 1.0 && reading.i1 <= end + 1.0, "{mode:?}: {reading:?} by {cell:?}");
        assert!(near(mark.i0, end + em) && near(mark.i1, end + 2.0 * em), "{mode:?}: {mark:?} by {cell:?}");
        for b in [reading, mark] {
            assert!(b.b1 <= cell.b0 && cell.b0 - b.b1 < 2.0, "{mode:?}: in the gap before the line: {b:?}");
        }
        let blank = ed.boxes(cx, mode, 6..6);
        assert_eq!(blank, [cell], "{mode:?}: a stretch with nothing in it is the cell it stands before");
    }
}
