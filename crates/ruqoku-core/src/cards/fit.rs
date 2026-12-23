//! How much of a card's text it has room for, so that what doesn't fit ends in
//! an ellipsis or is left out whole, and nothing is cut through at an edge.

use super::grid::Rect;

/// The size of a character and the distance from one line, or column, to the
/// next.
pub type Setting = (f32, f32);

/// The label's edge along a slip's top, and the room inside its other edges.
pub const SLIP_EDGE: f32 = 6.0;
pub const SLIP_SIDE: f32 = 12.0;
pub const SLIP_HEAD: f32 = 14.0;
pub const SLIP_TAIL: f32 = 13.0;
pub const SLIP_TITLE: Setting = (20.0, 28.0);
pub const SLIP_SYNOPSIS: Setting = (15.0, 26.0);
pub const SLIP_KEYWORDS: Setting = (14.0, 20.0);
/// Between the title, the synopsis and the keywords, and over the foot.
pub const SLIP_GAP: f32 = 8.0;
pub const SLIP_FOOT_GAP: f32 = 10.0;

/// The same for a wide card.
pub const WIDE_EDGE: f32 = 3.0;
pub const WIDE_SIDE: f32 = 14.0;
pub const WIDE_HEAD: f32 = 13.0;
pub const WIDE_TAIL: f32 = 11.0;
pub const WIDE_TITLE: Setting = (16.0, 24.0);
pub const WIDE_SYNOPSIS: Setting = (15.0, 23.0);
pub const WIDE_GAP: f32 = 6.0;
/// The icon before a wide card's title, with the gap after it.
pub const WIDE_ICON: (f32, f32) = (16.0, 7.0);

/// What stands at a card's foot: the size of a character and the height of a
/// line, the colour dot before a label and the mark before a status, and the
/// gap between two things on one line.
pub const FOOT: Setting = (13.0, 20.0);
pub const FOOT_DOT: f32 = 8.0;
pub const FOOT_MARK: f32 = 15.0;
pub const FOOT_GAP: f32 = 10.0;
/// Between a dot or a mark and its name.
pub const FOOT_NAME_GAP: f32 = 5.0;

/// About how many full-width characters a text is long, rather too many than
/// too few.
pub fn ems(text: &str) -> f32 {
    let em = |c: char| match c {
        '0'..='9' | 'a'..='z' | 'A'..='Z' => 0.6,
        c if c.is_ascii() => 0.35,
        _ => 1.0,
    };
    text.trim().chars().map(em).sum()
}

fn whole(room: f32, line: f32) -> usize {
    (room / line).max(0.0) as usize
}

/// How many columns each part of a slip's text takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlipFace {
    /// The height of a column.
    pub column: f32,
    pub title: usize,
    pub synopsis: usize,
    pub keywords: bool,
}

/// The parts of a slip of `size` with `foot` lines at its foot. The keywords
/// give way before the synopsis does.
pub fn slip_face((width, height): (f32, f32), title: &str, keywords: bool, foot: usize) -> SlipFace {
    let foot = if foot > 0 { SLIP_FOOT_GAP + foot as f32 * FOOT.1 } else { 0.0 };
    // The border's hairline is inside the slip, at the sides and at the foot.
    let column = (height - SLIP_EDGE - SLIP_HEAD - SLIP_TAIL - 1.0 - foot).max(SLIP_TITLE.0);
    let title = if ems(title) * SLIP_TITLE.0 <= column { 1 } else { 2 };
    let room = width - 2.0 - 2.0 * SLIP_SIDE - title as f32 * SLIP_TITLE.1 - SLIP_GAP;
    let beside = whole(room - SLIP_KEYWORDS.1 - SLIP_GAP, SLIP_SYNOPSIS.1);
    let keywords = keywords && beside > 0;
    SlipFace { column, title, synopsis: if keywords { beside } else { whole(room, SLIP_SYNOPSIS.1) }, keywords }
}

/// Whether a slip `width` wide has room for its label and its count on one
/// line of its foot.
pub fn slip_foot_joins(width: f32, label: &str, count: &str) -> bool {
    let label = FOOT_DOT + FOOT_NAME_GAP + ems(label) * FOOT.0;
    label + SLIP_GAP + ems(count) * FOOT.0 <= width - 2.0 - 2.0 * SLIP_SIDE
}

/// How many lines each part of a wide card's text takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WideFace {
    pub title: usize,
    pub synopsis: usize,
    /// Whether the rows for the keywords and for the writer's own fields fit.
    pub keywords: bool,
    pub custom: bool,
}

/// The parts of a wide card of `size`. A low card keeps a line of its synopsis
/// before its keywords, and the title before either.
pub fn wide_face((width, height): (f32, f32), title: &str, keywords: bool, custom: bool, foot: bool) -> WideFace {
    let row = WIDE_GAP + FOOT.1;
    let across = width - 2.0 - 2.0 * WIDE_SIDE - WIDE_ICON.0 - WIDE_ICON.1;
    let room = height - WIDE_EDGE - WIDE_HEAD - WIDE_TAIL - 1.0 - WIDE_GAP - if foot { row } else { 0.0 };
    let title = if ems(title) * WIDE_TITLE.0 > across && room >= 2.0 * WIDE_TITLE.1 + WIDE_SYNOPSIS.1 { 2 } else { 1 };
    let mut room = room - title as f32 * WIDE_TITLE.1;
    let mut take = |wanted: bool| {
        let fits = wanted && room - row >= WIDE_SYNOPSIS.1;
        if fits {
            room -= row;
        }
        fits
    };
    let (custom, keywords) = (take(custom), take(keywords));
    WideFace { title, synopsis: whole(room, WIDE_SYNOPSIS.1), keywords, custom }
}

/// Whether the foot of a wide card `width` wide has room for the name of its
/// status after its count, or only for the mark that goes before it. A label's
/// name takes what is left and is cut short.
pub fn wide_foot_names(width: f32, label: bool, count: &str, status: &str) -> bool {
    let label = if label { FOOT_DOT + FOOT_NAME_GAP + 2.0 * FOOT.0 + FOOT_GAP } else { 0.0 };
    let status = FOOT_MARK + FOOT_NAME_GAP + ems(status) * FOOT.0;
    label + ems(count) * FOOT.0 + FOOT_GAP + status <= width - 2.0 - 2.0 * WIDE_SIDE
}

/// A passage's paragraphs run on from one another, for a column that has no
/// line ends of its own, and cut after `most` characters.
pub fn run_in(text: &str, most: usize) -> String {
    let mut out = String::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if !out.is_empty() {
            out.push('　');
        }
        out.push_str(line);
        if let Some((end, _)) = out.char_indices().nth(most) {
            out.truncate(end);
            break;
        }
    }
    out
}

/// A sheet to write on is at least this wide and high, whatever the size of
/// the card it opens over, and keeps this far from the board's edges.
const SHEET: (f32, f32) = (288.0, 236.0);
const SHEET_MARGIN: f32 = 8.0;

/// The sheet over `card` once it is open: from the corner the card's text
/// starts in, and as far off it as `within`, what the board shows, makes it.
pub fn sheet_rect(card: Rect, within: Rect, rtl: bool) -> Rect {
    let (w, h) = (SHEET.0.max(card.2), SHEET.1.max(card.3));
    let keep = |at: f32, start: f32, room: f32, len: f32| {
        let first = start + SHEET_MARGIN;
        at.min(start + room - SHEET_MARGIN - len).max(first)
    };
    let x = if rtl { card.0 + card.2 - w } else { card.0 };
    (keep(x, within.0, within.2, w), keep(card.1, within.1, within.3, h), w, h)
}

/// The place in `view` nearest to `want` where something as large lies clear
/// of everything at `covered`. None where there is no such room.
pub fn clear_of(want: Rect, view: Rect, covered: &[Rect]) -> Option<(f32, f32)> {
    let (x, y, w, h) = want;
    let clear = |&(x, y): &(f32, f32)| {
        !covered.iter().any(|c| x < c.0 + c.2 && x + w > c.0 && y < c.1 + c.3 && y + h > c.1)
    };
    // The nearest is level with `want`, or against an edge of the view or of
    // what is in the way.
    let along = |at: f32, len: f32, (start, room): (f32, f32), side: fn(&Rect) -> (f32, f32)| {
        let end = start + room - len;
        let edges = covered.iter().map(side).flat_map(|(from, to)| [from - len, to]);
        let places = [at, start, end].into_iter().chain(edges);
        places.filter(|p| *p >= start - 0.5 && *p <= end + 0.5).collect::<Vec<_>>()
    };
    let across = along(x, w, (view.0, view.2), |c| (c.0, c.0 + c.2));
    let down = along(y, h, (view.1, view.3), |c| (c.1, c.1 + c.3));
    let off = |&(px, py): &(f32, f32)| (px - x).powi(2) + (py - y).powi(2);
    let places = across.iter().flat_map(|&x| down.iter().map(move |&y| (x, y)));
    places.filter(clear).min_by(|a, b| off(a).total_cmp(&off(b)))
}

/// A sheet part of the way open: `folded` is 1 over the card itself and 0 at
/// its own size.
pub fn unfolding(card: Rect, open: Rect, folded: f32) -> Rect {
    let part = |from: f32, to: f32| to + (from - to) * folded.clamp(0.0, 1.0);
    (part(card.0, open.0), part(card.1, open.1), part(card.2, open.2), part(card.3, open.3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slip_holds_whole_columns_beside_its_title() {
        let size = (172.0, 348.0);
        let face = slip_face(size, "第一話　硝子の街", false, 2);
        assert_eq!(face, SlipFace { column: 264.0, title: 1, synopsis: 4, keywords: false });
        // The title takes a second column before it is cut, at the cost of the synopsis.
        let long = slip_face(size, "名前のない猫と、名前を忘れた少女の話", false, 2);
        assert_eq!((long.title, long.synopsis), (2, 3));
        assert_eq!(slip_face(size, "The Glass Town in the Rain", false, 2).title, 2);
        // Keywords take a column of their own while the synopsis keeps one.
        let tagged = slip_face(size, "雨", true, 2);
        assert_eq!((tagged.synopsis, tagged.keywords), (3, true));
        let narrow = slip_face((96.0, 348.0), "雨", true, 2);
        assert_eq!((narrow.synopsis, narrow.keywords), (1, false));
        assert_eq!(slip_face((60.0, 348.0), "雨", true, 2).synopsis, 0);
        // Without a foot the columns run down to the slip's end.
        assert_eq!(slip_face(size, "雨", false, 0).column, 314.0);
        assert!(slip_face((60.0, 40.0), "雨", true, 2).column >= SLIP_TITLE.0);

        assert!(slip_foot_joins(172.0, "場面", "3,210 / 4,000"));
        assert!(!slip_foot_joins(172.0, "クライマックス", "3,210 / 4,000"));
    }

    #[test]
    fn a_wide_card_holds_whole_lines_under_its_title() {
        let size = (300.0, 179.0);
        let face = wide_face(size, "硝子の街", false, false, true);
        assert_eq!(face, WideFace { title: 1, synopsis: 4, keywords: false, custom: false });
        assert_eq!(wide_face(size, "硝子の街", false, false, false).synopsis, 5);
        let full = wide_face(size, "硝子の街", true, true, true);
        assert_eq!((full.synopsis, full.keywords, full.custom), (1, true, true));
        // A long title takes a second line where the synopsis keeps one.
        let long = "名前のない猫と、名前を忘れた少女の話";
        assert_eq!(wide_face(size, long, false, false, true).title, 2);
        assert_eq!(wide_face((150.0, 100.0), long, false, false, true).title, 1);
        // A low card gives up its keywords and then its synopsis, and never overflows.
        let low = wide_face((150.0, 100.0), "雨", true, true, true);
        assert_eq!((low.synopsis, low.keywords, low.custom), (0, false, false));

        assert!(wide_foot_names(300.0, true, "3,210 / 4,000", "推敲中"));
        assert!(!wide_foot_names(150.0, true, "3,210 / 4,000", "推敲中"));
    }

    #[test]
    fn paragraphs_run_into_one_column() {
        assert_eq!(run_in("　雨が降る。\n\n傘がない。\n", 80), "雨が降る。　傘がない。");
        assert_eq!(run_in("雨が降る。\n傘がない。", 7), "雨が降る。　傘");
        assert_eq!(run_in("雨", 1), "雨");
        assert_eq!(run_in(" \n　\n", 80), "");
    }

    #[test]
    fn what_is_put_down_goes_beside_what_lies_there() {
        let view = (0.0, 0.0, 900.0, 700.0);
        let want = (300.0, 100.0, 200.0, 300.0);
        assert_eq!(clear_of(want, view, &[]), Some((300.0, 100.0)));
        assert_eq!(clear_of(want, view, &[(500.0, 0.0, 200.0, 700.0)]), Some((300.0, 100.0)), "side by side");
        assert_eq!(clear_of(want, view, &[(450.0, 0.0, 200.0, 700.0)]), Some((250.0, 100.0)));
        // Between two there isn't room, so it goes past the nearer one.
        let two = [(450.0, 0.0, 200.0, 700.0), (150.0, 0.0, 150.0, 700.0)];
        assert_eq!(clear_of(want, view, &two), Some((650.0, 100.0)));
        assert_eq!(clear_of(want, view, &[(0.0, 0.0, 900.0, 390.0)]), Some((300.0, 390.0)));
        assert_eq!(clear_of(want, view, &[(0.0, 0.0, 900.0, 450.0)]), None);
        assert_eq!(clear_of(want, (0.0, 0.0, 100.0, 700.0), &[]), None, "larger than the view");
    }

    #[test]
    fn a_sheet_opens_from_the_corner_the_text_starts_in() {
        let within = (0.0, 0.0, 900.0, 700.0);
        let slip = (500.0, 26.0, 172.0, 348.0);
        assert_eq!(sheet_rect(slip, within, true), (384.0, 26.0, 288.0, 348.0));
        assert_eq!(sheet_rect(slip, within, false), (500.0, 26.0, 288.0, 348.0));
        // It stays on the board at either side, and at the foot.
        assert_eq!(sheet_rect((30.0, 26.0, 172.0, 348.0), within, true).0, 8.0);
        assert_eq!(sheet_rect((700.0, 26.0, 172.0, 348.0), within, false).0, 604.0);
        assert_eq!(sheet_rect((30.0, 600.0, 200.0, 90.0), within, false), (30.0, 456.0, 288.0, 236.0));
        // On a board narrower than itself it starts at the left.
        assert_eq!(sheet_rect(slip, (0.0, 0.0, 200.0, 700.0), true).0, 8.0);

        let open = sheet_rect(slip, within, true);
        assert_eq!(unfolding(slip, open, 1.0), slip);
        assert_eq!(unfolding(slip, open, 0.0), open);
        assert_eq!(unfolding(slip, open, 0.5), (442.0, 26.0, 230.0, 348.0));
    }
}
