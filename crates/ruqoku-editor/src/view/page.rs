//! Where the page stands in its view: the lines that frame it at both ends
//! of its lines of text, the margin its notes are written in, and how many
//! whole lines show. It knows no font and no window, so every size comes in
//! as a number.
//!
//! Sizes along a line run from the view's top in vertical writing and from
//! its left in horizontal writing. Sizes across the lines run the way they
//! are read, from the view's right or from its top.

use ruqoku_core::comments::Kind;
use ruqoku_core::project::WritingMode;
use ruqoku_core::settings::{HeadMargin, HeadNotes};

/// From a line of the frame to the text.
const PAD: f32 = 9.0;
/// How thick the frame's lines are on a screen fine enough to show it.
const BORDER: f32 = 1.5;
/// What the frame takes of a line's length.
const FRAME: f32 = 2.0 * (PAD + BORDER);
/// Below the frame in vertical writing.
const FOOT: f32 = 20.0;
/// Before the frame in horizontal writing.
const SIDE: f32 = 40.0;
/// How wide a note is beside horizontal lines.
const NOTE_WIDTH: f32 = 214.0;
/// How wide a round mark is.
const MARK: f32 = 22.0;
/// How far the paper goes past what is on it, over a backdrop.
const PAPER: f32 = 12.0;

/// How the notes about the text are shown in its margin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HeadMode {
    /// There are none to show.
    #[default]
    None,
    /// A round mark for each line that has notes.
    Mini,
    /// Written out.
    Full,
}

/// The margin the notes are written in: over the columns in vertical
/// writing, right of the lines in horizontal writing.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Head {
    pub mode: HeadMode,
    /// Whether notes written out in full would leave too little for the text.
    pub tight: bool,
    /// How deep the margin is, from the edge of the view to the frame.
    pub size: f32,
    /// Between the frame and the notes, for the threads that join a note to
    /// its line.
    pub zone: f32,
    /// How long a line of a note may be: the notes' height in vertical
    /// writing, their width in horizontal writing.
    pub length: f32,
    /// The edge of the notes that is nearest the text: the foot they stand
    /// on over columns, their left side beside lines.
    pub foot: f32,
}

/// What a page is made to fit.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub mode: WritingMode,
    pub width: f32,
    pub height: f32,
    /// A character with its letter spacing.
    pub cell: f32,
    /// From one line to the next.
    pub pitch: f32,
    /// The characters a line should have, and whether it may have fewer
    /// where they don't fit.
    pub chars: f32,
    pub fit: bool,
    /// Whether there are notes to show.
    pub notes: bool,
    /// `None`: marks where the notes would leave too little for the text.
    pub margin: Option<HeadMargin>,
    /// The screen's pixels to one of the view's.
    pub scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Page {
    pub head: Head,
    /// Where the lines of text start, and how long they are.
    pub start: f32,
    pub length: f32,
    /// The outer edges of the frame's two lines, and how thick they are.
    pub frame: (f32, f32),
    pub border: f32,
    /// Blank page before the first line and after the last, in whole lines.
    pub lead: f32,
    pub trail: f32,
    /// How much of the view shows lines, from its leading edge. What is left
    /// over at the far edge stays blank, so no line is cut in two there.
    pub shown: f32,
    /// Where the paper is along a line, for a page laid on a backdrop: past
    /// the frame, and under the notes.
    pub paper: (f32, f32),
}

impl Room {
    fn snap(&self, v: f32) -> f32 {
        (v * self.scale).round() / self.scale
    }

    /// The whole lines nearest to `size`, at least one.
    fn lines(&self, size: f32) -> f32 {
        (size / self.pitch).round().max(1.0) * self.pitch
    }

    /// The part of a view `len` long that whole lines fill, at least `least`
    /// short of it. One too small for a line is used to its edge.
    fn whole(&self, len: f32, least: f32) -> f32 {
        lines_in(len - least, self.pitch).map_or(len, |n| n * self.pitch)
    }

    fn mode(&self, tight: bool) -> HeadMode {
        match self.margin.unwrap_or(HeadMargin::unchosen(tight)) {
            _ if !self.notes => HeadMode::None,
            HeadMargin::Marks => HeadMode::Mini,
            HeadMargin::Full | HeadMargin::Low => HeadMode::Full,
        }
    }

    /// As many characters as `room` holds, but at least one: a line kept
    /// longer than that would end where nothing scrolls to.
    fn length(&self, room: f32) -> f32 {
        if !self.fit {
            return self.chars * self.cell;
        }
        (room / self.cell + 1e-3).floor().max(1.0).min(self.chars) * self.cell
    }
}

impl Page {
    pub fn new(r: &Room) -> Page {
        match r.mode {
            WritingMode::Vertical => Page::of_columns(r),
            WritingMode::Horizontal => Page::of_lines(r),
        }
    }

    fn of_columns(r: &Room) -> Page {
        const TALL: (f32, f32) = (130.0, 30.0);
        let low = r.margin == Some(HeadMargin::Low);
        let ((tall, zone), grows) = if low { ((92.0, 20.0), 0.0) } else { (TALL, 90.0) };
        let room = r.height - FRAME;
        let full = tall + zone + 10.0;
        let tight = (room - (TALL.0 + TALL.1 + 10.0) - FOOT) / r.cell < 24.0;
        let mode = r.mode(tight);
        let mut size = match mode {
            HeadMode::None => 26.0,
            HeadMode::Mini => 50.0,
            HeadMode::Full => full,
        };
        let mut length = tall;
        let mut spare = (room - size - FOOT - r.chars * r.cell).max(0.0);
        if mode == HeadMode::Full {
            // Height to spare goes to the notes first, so that they are cut
            // short less often.
            let more = (spare * 0.6).min(grows);
            length += more;
            size += more;
            spare -= more;
            if spare > size * 0.6 {
                size += (spare - size * 0.6) / 2.0;
            }
        } else {
            size += spare / 2.0;
        }
        let zone = match mode {
            HeadMode::None => 0.0,
            HeadMode::Mini => 9.0,
            HeadMode::Full => zone,
        };
        let size = r.snap(size);
        let head = Head { mode, tight, size, zone, length, foot: size - zone };
        let lead = r.lines(46.0);
        let mut p = Page::framed(r, head, size, room - size - FOOT, (lead, lead), r.whole(r.width, 10.0));
        if mode != HeadMode::None {
            p.paper.0 = 0.0;
        }
        p
    }

    fn of_lines(r: &Room) -> Page {
        let tight = r.width < 800.0;
        let mode = r.mode(tight);
        let (zone, side) = match mode {
            HeadMode::None => (0.0, SIDE),
            HeadMode::Mini => (14.0, 84.0),
            HeadMode::Full => (42.0, 42.0 + NOTE_WIDTH + 24.0),
        };
        let room = r.width - SIDE - side - FRAME;
        let extra = ((room - r.chars * r.cell) / 2.0).max(0.0);
        let head = Head { mode, tight, zone, length: NOTE_WIDTH, ..Head::default() };
        let from = r.snap(SIDE + extra);
        let shown = r.whole(r.height, 0.0);
        let mut p = Page::framed(r, head, from, room - 2.0 * extra, (r.lines(26.0), r.pitch), shown);
        p.head.foot = p.frame.1 + zone;
        p.head.size = r.width - p.frame.1;
        p.paper.1 = PAPER
            + match mode {
                HeadMode::None => p.frame.1,
                HeadMode::Mini => p.head.foot + MARK,
                HeadMode::Full => p.head.foot + NOTE_WIDTH,
            };
        p
    }

    /// A frame that starts at `from`, round lines of at most `room`.
    fn framed(r: &Room, head: Head, from: f32, room: f32, (lead, trail): (f32, f32), shown: f32) -> Page {
        let border = (BORDER * r.scale).floor().max(1.0) / r.scale;
        let length = r.length(room);
        let start = from + r.snap(PAD) + border;
        let end = r.snap(start + length + PAD) + border;
        let paper = (from - PAPER, end + PAPER);
        Page { head, start, length, frame: (from, end), border, lead, trail, shown, paper }
    }

    /// From a line of the frame to the text.
    pub fn pad(&self) -> f32 {
        self.start - self.frame.0 - self.border
    }

    /// The least the lines reach across, so that they fill the view however
    /// short the text is.
    pub fn least(&self) -> f32 {
        (self.shown - self.lead - self.trail).max(0.0)
    }
}

/// How many whole lines fill `len`, or `None` where there aren't even two.
fn lines_in(len: f32, pitch: f32) -> Option<f32> {
    // A hair more than nothing, so that a view an exact number of lines long
    // isn't robbed of one by the rounding of its size.
    let n = (len / pitch + 1e-3).floor();
    (n >= 2.0).then_some(n)
}

/// Where a look shows its lines in a view `len` long: how much stays blank
/// at either end, and how much the whole lines between take. Where the
/// caret's line keeps to the middle there is an odd number of them, so that
/// it stands in the very middle.
pub fn centred_lines(len: f32, pitch: f32, odd: bool) -> (f32, f32) {
    let Some(n) = lines_in(len, pitch) else { return (0.0, len) };
    let n = if odd && n > 2.0 && n % 2.0 == 0.0 { n - 1.0 } else { n };
    ((len - n * pitch) / 2.0, n * pitch)
}

/// Whether notes of `kind` are written in the margin.
pub fn shown(notes: &HeadNotes, kind: &Kind) -> bool {
    match kind {
        Kind::Revision { .. } => notes.revisions,
        Kind::Foreshadowing { .. } => notes.foreshadowing,
        Kind::Link(_) | Kind::Illustration(_) => notes.links,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLUMNS: Room = Room {
        mode: WritingMode::Vertical,
        width: 1118.0,
        height: 828.0,
        cell: 20.0,
        pitch: 44.0,
        chars: 40.0,
        fit: true,
        notes: true,
        margin: None,
        scale: 1.0,
    };
    const LINES: Room = Room { mode: WritingMode::Horizontal, cell: 18.0, pitch: 40.0, ..COLUMNS };

    #[test]
    fn notes_are_written_out_where_the_columns_keep_twenty_four_characters() {
        let p = Page::new(&COLUMNS);
        assert_eq!((p.head.mode, p.head.zone, p.head.length), (HeadMode::Full, 30.0, 130.0));
        assert_eq!((p.head.size, p.head.foot), (170.0, 140.0));
        assert_eq!(p.length, 600.0);
        // Down to where 24 characters are left, and no further.
        let least = FRAME + 170.0 + FOOT + 24.0 * 20.0;
        assert_eq!(Page::new(&Room { height: least, ..COLUMNS }).head.mode, HeadMode::Full);
        let p = Page::new(&Room { height: least - 1.0, ..COLUMNS });
        assert_eq!((p.head.mode, p.head.zone, p.head.size), (HeadMode::Mini, 9.0, 50.0));
        assert_eq!(p.head.foot, 41.0);
    }

    #[test]
    fn the_low_margin_and_the_marks_are_the_writers_to_choose() {
        let low = Page::new(&Room { margin: Some(HeadMargin::Low), ..COLUMNS });
        assert_eq!((low.head.size, low.head.zone, low.head.length), (122.0, 20.0, 92.0));
        let small = [Room { height: 300.0, ..COLUMNS }, Room { width: 799.0, ..LINES }];
        for (room, tight) in [(COLUMNS, false), (LINES, false), (small[0], true), (small[1], true)] {
            for margin in std::iter::once(None).chain(HeadMargin::ALL.map(Some)) {
                let head = Page::new(&Room { margin, ..room }).head;
                let marks = margin.map_or(tight, |m| m == HeadMargin::Marks);
                assert_eq!(head.mode, if marks { HeadMode::Mini } else { HeadMode::Full }, "{margin:?}");
                assert_eq!(head.tight, tight, "whatever is chosen: {margin:?}");
                let none = Page::new(&Room { notes: false, margin, ..room });
                assert_eq!((none.head.mode, none.head.zone), (HeadMode::None, 0.0));
            }
        }
    }

    #[test]
    fn spare_height_goes_to_the_notes_and_then_to_both_ends() {
        let tall = |height| Page::new(&Room { height, chars: 30.0, ..COLUMNS });
        // 811 px hold thirty characters exactly.
        let (exact, some, much) = (tall(811.0), tall(911.0), tall(1311.0));
        assert_eq!(exact.head.length, 130.0);
        assert_eq!(some.head.length, 190.0, "six tenths of the hundred to spare");
        assert_eq!(some.head.size, exact.head.size + 60.0);
        assert_eq!(much.head.length, 220.0, "and no more than a note can use");
        assert!(much.head.size > 260.0, "what is left is shared: {much:?}");
        assert!([exact, some, much].iter().all(|p| p.length == 600.0));
        let bare = Page::new(&Room { height: 811.0, chars: 30.0, notes: false, ..COLUMNS });
        let below = 811.0 - bare.frame.1;
        assert!((bare.frame.0 - 26.0 - (below - FOOT)).abs() <= 1.0, "even at both ends: {bare:?}");
    }

    #[test]
    fn notes_stand_beside_horizontal_lines_where_there_is_width_for_them() {
        let p = Page::new(&LINES);
        assert_eq!((p.head.mode, p.head.length), (HeadMode::Full, NOTE_WIDTH));
        assert_eq!(p.head.foot, p.frame.1 + 42.0);
        assert!(p.head.foot + p.head.length + 24.0 <= LINES.width + 1.0, "{p:?}");
        let narrow = Page::new(&Room { width: 799.0, ..LINES });
        assert_eq!((narrow.head.mode, narrow.head.zone), (HeadMode::Mini, 14.0));
        let bare = Page::new(&Room { notes: false, ..LINES });
        assert!((bare.frame.0 - (LINES.width - bare.frame.1)).abs() <= 1.5, "in the middle: {bare:?}");
    }

    #[test]
    fn the_text_stands_as_far_from_one_line_of_its_frame_as_from_the_other() {
        for (room, scale) in [(COLUMNS, 1.0), (LINES, 1.0), (COLUMNS, 1.25), (LINES, 1.5), (COLUMNS, 2.0)] {
            for notes in [false, true] {
                let p = Page::new(&Room { scale, notes, ..room });
                let before = p.start - (p.frame.0 + p.border);
                let after = p.frame.1 - p.border - (p.start + p.length);
                assert!((before - after).abs() <= 1.0 / scale, "{scale}: {before} and {after}");
                let whole = |v: f32| ((v * scale).round() - v * scale).abs() < 1e-2;
                assert!([p.frame.0, p.frame.1, p.border, p.start].into_iter().all(whole), "{scale}: {p:?}");
            }
        }
    }

    #[test]
    fn the_paper_reaches_past_the_frame_and_under_the_notes() {
        for room in [COLUMNS, LINES] {
            for margin in [HeadMargin::Marks, HeadMargin::Full] {
                let p = Page::new(&Room { margin: Some(margin), ..room });
                let notes = if room.mode == WritingMode::Vertical {
                    (0.0, p.head.foot)
                } else {
                    (p.head.foot, p.head.foot + if margin == HeadMargin::Marks { MARK } else { NOTE_WIDTH })
                };
                assert!(p.paper.0 <= notes.0.min(p.frame.0) && p.paper.1 >= notes.1.max(p.frame.1), "{p:?}");
            }
            let bare = Page::new(&Room { notes: false, ..room });
            assert_eq!(bare.paper, (bare.frame.0 - PAPER, bare.frame.1 + PAPER));
        }
    }

    #[test]
    fn only_whole_lines_show() {
        for room in [COLUMNS, LINES] {
            for step in 0..90 {
                let grown = Room { width: room.width + step as f32, height: room.height + step as f32, ..room };
                let p = Page::new(&grown);
                let across = if room.mode == WritingMode::Vertical { grown.width } else { grown.height };
                let least = if room.mode == WritingMode::Vertical { 10.0 } else { 0.0 };
                let left = across - p.shown;
                assert!(left >= least - 0.1 && left < least + room.pitch + 0.1, "{left} of {across}");
                for size in [p.shown, p.lead, p.trail, p.least()] {
                    assert!((size / room.pitch).fract().abs() < 1e-3, "{size} is not whole lines");
                }
            }
        }
        // 46 px and 26 px of blank page, or as near as whole lines come.
        assert_eq!(Page::new(&COLUMNS).lead, 44.0);
        assert_eq!(Page::new(&Room { pitch: 30.0, ..COLUMNS }).lead, 60.0);
        assert_eq!(Page::new(&LINES).lead, 40.0);
        assert_eq!(Page::new(&Room { pitch: 90.0, ..LINES }).lead, 90.0);
    }

    #[test]
    fn a_look_shows_whole_lines_in_the_middle_of_its_view() {
        for len in (100..900).map(|n| n as f32) {
            for odd in [false, true] {
                let (blank, lines) = centred_lines(len, 40.0, odd);
                assert!((2.0 * blank + lines - len).abs() < 1e-3, "{len}: as much blank at both ends");
                let n = lines / 40.0;
                assert!((n - n.round()).abs() < 1e-3 && blank >= 0.0 && blank < 40.0, "{len}: {blank}, {n} lines");
                assert!(!odd || n % 2.0 == 1.0 || n == 2.0, "{len}: none of {n} lines is in the middle");
                assert!(odd || blank < 20.0, "{len}: room for one more line");
            }
        }
        assert_eq!(centred_lines(60.0, 40.0, true), (0.0, 60.0), "too small for two");
    }

    #[test]
    fn a_line_never_goes_past_a_narrow_view() {
        // Large type in a narrow pane.
        for (room, len) in [(COLUMNS, 260.0), (LINES, 260.0), (COLUMNS, 360.0), (LINES, 360.0)] {
            for notes in [false, true] {
                let r = Room { width: len, height: len, cell: 54.0, pitch: 119.0, notes, ..room };
                let p = Page::new(&r);
                assert!(p.length >= 54.0 && p.length < 6.0 * 54.0, "{:?} in {len}: {p:?}", r.mode);
                assert!(p.frame.1 <= len, "{:?} in {len}, notes {notes}: {p:?}", r.mode);
            }
        }
    }

    #[test]
    fn a_small_view_keeps_a_character_to_a_line() {
        for room in [COLUMNS, LINES] {
            let p = Page::new(&Room { width: 60.0, height: 60.0, ..room });
            assert_eq!(p.length, room.cell);
            assert!(p.shown > 0.0 && p.least() >= 0.0, "{p:?}");
            let fixed = Page::new(&Room { width: 60.0, height: 60.0, fit: false, ..room });
            assert_eq!(fixed.length, 40.0 * room.cell, "unless the writer fixed the length");
        }
    }

    #[test]
    fn each_kind_of_note_is_shown_or_hidden_by_its_own_setting() {
        let on = HeadNotes::default();
        assert!(shown(&on, &Kind::REVISION) && shown(&on, &Kind::FORESHADOWING));
        assert!(!shown(&HeadNotes { revisions: false, ..on }, &Kind::REVISION));
        assert!(shown(&HeadNotes { revisions: false, ..on }, &Kind::FORESHADOWING));
        assert!(!shown(&HeadNotes { foreshadowing: false, ..on }, &Kind::FORESHADOWING));
    }
}
