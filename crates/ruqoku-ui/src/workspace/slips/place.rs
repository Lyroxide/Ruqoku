//! Where the slips on the page lie, and how large they are. Lengths are in
//! logical pixels. `x` counts from the side the book is bound on, `y` from the
//! top, so nothing here knows which way round the window is, and opening a
//! panel at the far side moves no slip off its text.

use ruqoku_core::memos::{OwnSize, Spot};

/// The strip along a slip's top, by which it is moved.
pub const STRIP: f32 = 28.0;
/// From one line of a memo to the next.
pub const LINE: f32 = 28.0;
/// The paper around the writing.
pub const PAPER: f32 = 10.0;
/// The line that says whose memo it is.
pub const SOURCE: f32 = 24.0;
/// A picture on a slip in vertical writing, and the gap before it.
pub const PICTURE: f32 = 232.0;
pub const PICTURE_GAP: f32 = 10.0;
/// How wide a slip in horizontal writing is until its corner is pulled.
pub const WIDTH: f32 = 304.0;

const HEIGHTS: [f32; 3] = [392.0, 316.0, 240.0];
const MOST_LINES: f32 = 13.0;
const LEAST_ACROSS: (f32, f32) = (116.0, 100.0);
const LEAST_ALONG: (f32, f32) = (150.0, 220.0);
const AIR: f32 = 8.0;
const STICK: f32 = 14.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn holds(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }

    pub fn overlap(&self, other: &Rect) -> f32 {
        let across = self.right().min(other.right()) - self.x.max(other.x);
        let down = self.bottom().min(other.bottom()) - self.y.max(other.y);
        across.max(0.0) * down.max(0.0)
    }

    fn grown(&self, by: f32) -> Rect {
        Rect { x: self.x - by, y: self.y - by, w: self.w + by * 2.0, h: self.h + by * 2.0 }
    }
}

/// One pane's text, as far as the slips over it need to know it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Page {
    pub pitch: f32,
    /// The near edge of any whole line: an `x` in vertical writing, a `y` in
    /// horizontal.
    pub first: f32,
    pub text: Rect,
    pub pane: Rect,
    pub caret: Option<Rect>,
}

/// The area the slips lie on, with the pages under them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Desk {
    pub vertical: bool,
    pub w: f32,
    pub h: f32,
    pub pages: Vec<Page>,
}

/// A slip waiting to be laid down.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Want {
    pub size: (f32, f32),
    /// The place the writer chose for it.
    pub at: Option<(f32, f32)>,
    pub foot: bool,
    /// The page a new one belongs to, and the line it would like to be near.
    pub page: usize,
    pub near: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Laid {
    /// Where the writer put it.
    Chosen(f32, f32),
    /// Somewhere else for now: another slip is in the way there.
    Aside(f32, f32),
    /// The first place of a slip that had none.
    New(f32, f32),
    NoRoom,
}

/// A length in whole lines, no less than `least` and no more than `most`.
fn whole(length: f32, least: f32, most: f32, pitch: f32) -> f32 {
    let lines = (length / pitch).ceil().min((most / pitch).floor()).max((least / pitch).ceil());
    lines * pitch
}

/// How long the columns are on a slip this high.
pub fn column(height: f32) -> f32 {
    (height - STRIP - PAPER * 2.0).max(LINE)
}

/// Whether a slip hides the caret, or is about to.
fn covers_caret(slip: &Rect, caret: &Rect) -> bool {
    caret.right() > slip.x
        && caret.x < slip.right()
        && caret.bottom() > slip.y - 30.0
        && caret.y < slip.bottom() + 30.0
}

impl Desk {
    pub fn pitch(&self) -> f32 {
        self.pages.first().map_or(1.0, |p| p.pitch.max(1.0))
    }

    /// The same with the carets gone and every page's lines where `lines` has
    /// them.
    fn still(&self, lines: impl Fn(&Page) -> f32) -> Desk {
        let mut desk = self.clone();
        for p in &mut desk.pages {
            (p.first, p.caret) = (lines(p), None);
        }
        desk
    }

    /// What the slips are laid out by.
    pub fn without_carets(&self) -> Desk {
        self.still(|p| p.first)
    }

    /// Whether the two differ at most in their carets and in how far their
    /// lines have been scrolled.
    pub fn alike(&self, other: &Desk) -> bool {
        self.still(|_| 0.0) == other.still(|_| 0.0)
    }

    /// Where the lines of each page are.
    pub fn lines(&self) -> Vec<f32> {
        self.pages.iter().map(|p| p.first).collect()
    }

    /// Whether a caret has come to a slip.
    pub fn caret_under(&self, slip: &Rect) -> bool {
        self.pages.iter().filter_map(|p| p.caret).any(|caret| covers_caret(slip, &caret))
    }

    fn page_at(&self, x: f32, y: f32) -> Option<&Page> {
        self.pages.iter().find(|p| p.pane.holds(x, y)).or(self.pages.first())
    }

    fn page_under(&self, (w, _): (f32, f32), (x, y): (f32, f32)) -> Option<&Page> {
        self.page_at(x + w / 2.0, y + 20.0)
    }

    /// A slip grows across the lines with its writing until it scrolls. In
    /// vertical writing it takes whichever height covers least of the page and
    /// keeps it. `writing` tells how far the writing reaches across when its
    /// lines are as long as asked.
    pub fn size(&self, spot: &mut Spot, writing: impl Fn(f32) -> f32) -> (f32, f32) {
        let (w, h, pitch) = (self.w, self.h, self.pitch());
        if !self.vertical {
            return match spot.own {
                Some(own) => (
                    own.along.min(w - 40.0).max(LEAST_ACROSS.0),
                    whole(own.lines as f32 * pitch, LEAST_ACROSS.1, h - 20.0, pitch),
                ),
                None => {
                    let wide = WIDTH.min(w - 40.0).max(LEAST_ACROSS.0);
                    let high = writing(wide - PAPER * 2.0) + STRIP + PAPER * 2.0;
                    (wide, whole(high, 120.0, h * 0.62, pitch))
                }
            };
        }
        if let Some(own) = spot.own {
            let high = own.along.min(h - 8.0).max(STRIP * 2.0);
            return (whole(own.lines as f32 * pitch, LEAST_ACROSS.0, w - 40.0, pitch), high);
        }
        let high = |height: f32| height.min(h - 30.0).max(STRIP * 2.0);
        let wide = |height: f32| {
            let most = (MOST_LINES * LINE + 46.0).min(w * 0.6);
            whole(writing(column(high(height))) + PAPER * 2.0, LEAST_ACROSS.0, most, pitch)
        };
        let height = *spot.height.get_or_insert_with(|| {
            let area = |h: &f32| wide(*h) * h;
            HEIGHTS.into_iter().min_by(|a, b| area(a).total_cmp(&area(b))).unwrap_or(HEIGHTS[0])
        });
        (wide(height), high(height))
    }

    /// Lays a slip dropped at a place onto the ruled lines, inside its pane,
    /// and level with the head or the foot of the text when nearly so.
    pub fn settle(&self, size: (f32, f32), (x, y): (f32, f32)) -> (f32, f32) {
        let (w, h) = size;
        let page = self.page_under(size, (x, y));
        let (mut near, mut far, mut top) = (0.0, self.w - w, 0.0);
        if let Some(p) = page.filter(|p| self.pages.len() > 1 && p.pane.w >= w && p.pane.h >= h) {
            (near, far, top) = (p.pane.x, p.pane.right() - w, p.pane.y);
        }
        let x = x.min(far).max(near);
        let y = y.min(self.h - h).max(top);
        let Some(p) = page else { return (x, y) };
        let on = |v: f32, least: f32, most: f32| {
            let line = |v: f32| (v - p.first) / p.pitch;
            let k = line(v).round().max(line(least).ceil()).min(line(most).floor());
            p.first + k * p.pitch
        };
        if !self.vertical {
            return (x, on(y, top, self.h - h));
        }
        let level = [p.text.bottom() - h, p.text.y].into_iter().find(|v| (y - v).abs() < STICK);
        (on(x, near - 1.0, far + 1.0), level.unwrap_or(y))
    }

    /// Whether a slip there stands on the foot of the text.
    pub fn on_foot(&self, size: (f32, f32), at: (f32, f32)) -> bool {
        let page = self.page_under(size, at);
        self.vertical && page.is_some_and(|p| (at.1 + size.1 - p.text.bottom()).abs() < 1.0)
    }

    /// The place chosen for a slip, as the window is now.
    pub fn lie(&self, size: (f32, f32), at: (f32, f32), foot: bool) -> (f32, f32) {
        let page = self.page_under(size, at).filter(|_| foot && self.vertical);
        self.settle(size, page.map_or(at, |p| (at.0, p.text.bottom() - size.1)))
    }

    /// The place that hides the least text, not the caret's line and not
    /// another slip, as near as can be to the line it came from.
    pub fn spot(&self, want: &Want, others: &[Rect]) -> (f32, f32) {
        let (w, h) = want.size;
        let Some(page) = self.pages.get(want.page).or(self.pages.first()) else {
            let n = (others.len() % 8) as f32;
            return self.settle(want.size, (24.0 + n * 28.0, self.h - h - 34.0 - n * 20.0));
        };
        let lines = |most: f32| {
            let first = page.first - (page.first / page.pitch).floor() * page.pitch;
            let n = ((most - first) / page.pitch).floor().max(-1.0) as i32 + 1;
            (0..n).map(move |k| first + k as f32 * page.pitch).collect::<Vec<_>>()
        };
        let (xs, ys) = if self.vertical {
            let inside = |y: f32| y.min(self.h - h).max(0.0);
            (lines(self.w - w), vec![inside(page.text.bottom() - h), inside(page.text.y)])
        } else {
            let beside = (self.w - w - 14.0).min(page.text.right() + 14.0);
            (vec![page.text.right() - w, beside, page.text.x], lines(self.h - h))
        };
        let mut best: Option<(f32, (f32, f32))> = None;
        for &x in &xs {
            for (i, &y) in ys.iter().enumerate() {
                let slip = Rect::new(x, y, w, h);
                let crowd: f32 = others.iter().map(|o| o.grown(AIR).overlap(&slip)).sum();
                let away = if self.vertical { x } else { y } - want.near;
                let mut cost = page.text.overlap(&slip) + crowd * 3.0 + away.abs() * 8.0;
                if self.vertical && i > 0 {
                    cost += 300.0;
                }
                let line = page.caret.map(|c| {
                    let c = c.grown(4.0);
                    if self.vertical { Rect::new(c.x, 0.0, c.w, self.h) } else { Rect::new(0.0, c.y, self.w, c.h) }
                });
                if line.is_some_and(|line| line.overlap(&slip) > 0.0) {
                    cost += 60_000.0;
                }
                if !within(&page.pane, &slip) {
                    cost += 30_000.0;
                }
                if best.is_none_or(|(least, _)| cost < least) {
                    best = Some((cost, (x, y)));
                }
            }
        }
        self.settle(want.size, best.map_or((24.0, 24.0), |(_, at)| at))
    }

    /// Lays the slips down again after the window, a panel, the panes or the
    /// lines changed. The one touched last, at the end, has first claim. What
    /// is in its way goes to the nearest free place, and what finds none is
    /// left out.
    ///
    /// A new slip goes where the others leave room, and they stay where they
    /// are. Only when there is none do they make way for it.
    pub fn make_room(&self, wants: &[Want]) -> Vec<Laid> {
        let last_first = || (0..wants.len()).rev();
        let (lying, new): (Vec<usize>, Vec<usize>) = last_first().partition(|&i| wants[i].at.is_some());
        let laid = self.lay(wants, lying.into_iter().chain(new));
        let asked_for = wants.last().is_some_and(|w| w.at.is_none());
        if asked_for && laid.last() == Some(&Laid::NoRoom) { self.lay(wants, last_first()) } else { laid }
    }

    /// Lays slips down one after the other, each beside those before it.
    fn lay(&self, wants: &[Want], order: impl Iterator<Item = usize>) -> Vec<Laid> {
        let mut put: Vec<Rect> = Vec::new();
        let mut laid = vec![Laid::NoRoom; wants.len()];
        for i in order {
            let want = &wants[i];
            let (w, h) = want.size;
            let area = (w * h).max(1.0);
            let hidden = |r: &Rect| put.iter().map(|o| o.overlap(r)).fold(0.0, f32::max) / area;
            let rect = |(x, y): (f32, f32)| Rect::new(x, y, w, h);
            let mut now = match want.at {
                None => {
                    let (x, y) = self.spot(want, &put);
                    Laid::New(x, y)
                }
                Some(at) => {
                    let (x, y) = self.lie(want.size, at, want.foot);
                    let r = rect((x, y));
                    let astride = self.pages.len() > 1 && !self.pages.iter().any(|p| within(&p.pane, &r));
                    if hidden(&r) > 0.06 || astride {
                        let near = if self.vertical { at.0 } else { at.1 };
                        let (x, y) = self.spot(&Want { near, ..*want }, &put);
                        Laid::Aside(x, y)
                    } else {
                        Laid::Chosen(x, y)
                    }
                }
            };
            if let Laid::Chosen(x, y) | Laid::Aside(x, y) | Laid::New(x, y) = now {
                let r = rect((x, y));
                if hidden(&r) > 0.2 {
                    now = Laid::NoRoom;
                } else {
                    put.push(r);
                }
            }
            laid[i] = now;
        }
        laid
    }

    /// The size a slip lying at `at` takes when its far corner is pulled by so
    /// much: away from the binding, and down.
    pub fn pulled(&self, (w, h): (f32, f32), at: (f32, f32), (out, down): (f32, f32)) -> OwnSize {
        let pitch = self.pitch();
        let lines = |length: f32, least: f32| (length / pitch).round().max((least / pitch).ceil()) as u32;
        if !self.vertical {
            let along = (w + out).min(self.w * 0.6).max(LEAST_ALONG.1);
            return OwnSize { lines: lines(h + down, LEAST_ACROSS.1), along };
        }
        let along = (h + down).min(self.h - at.1 - 4.0).max(LEAST_ALONG.0);
        let foot = self.page_under((w, h), at).map(|p| p.text.bottom() - at.1);
        let along = foot.filter(|f| (along - f).abs() < STICK).unwrap_or(along);
        OwnSize { lines: lines(w + out, LEAST_ACROSS.0), along }
    }
}

fn within(pane: &Rect, slip: &Rect) -> bool {
    slip.x >= pane.x - 1.0 && slip.right() <= pane.right() + 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page of forty lines, 44 pixels apart, whose first line starts 60
    /// pixels in.
    fn desk(vertical: bool) -> Desk {
        let text = if vertical { Rect::new(60.0, 80.0, 880.0, 600.0) } else { Rect::new(100.0, 60.0, 800.0, 660.0) };
        let page = Page { pitch: 44.0, first: 60.0, text, pane: Rect::new(0.0, 0.0, 1000.0, 760.0), caret: None };
        Desk { vertical, w: 1000.0, h: 760.0, pages: vec![page] }
    }

    fn lines_from_first(desk: &Desk, v: f32) -> f32 {
        (v - desk.pages[0].first) / desk.pages[0].pitch
    }

    #[test]
    fn a_slip_in_vertical_writing_covers_whole_lines_and_takes_the_least_of_the_page() {
        let d = desk(true);
        let mut spot = Spot::default();
        // Thirty characters, sixteen pixels each: two columns, three or four.
        let writing = |column: f32| (480.0 / column).ceil() * LINE + SOURCE;
        let (w, h) = d.size(&mut spot, writing);
        assert_eq!((w, h), (132.0, 240.0));
        assert_eq!(spot.height, Some(240.0));
        // It keeps that height while it is written on, and only gets wider.
        let (w, h) = d.size(&mut spot, |column| writing(column) + 300.0);
        assert_eq!((w, h), (396.0, 240.0));
        // More than it can show scrolls.
        assert_eq!(d.size(&mut spot, |_| 5000.0).0, 396.0);

        let low = Desk { h: 200.0, ..d };
        assert_eq!(low.size(&mut spot, writing).1, 170.0, "no higher than the window");
    }

    #[test]
    fn a_slip_in_horizontal_writing_grows_down_line_by_line() {
        let d = desk(false);
        let mut spot = Spot::default();
        assert_eq!(d.size(&mut spot, |_| 28.0), (304.0, 132.0));
        assert_eq!(d.size(&mut spot, |_| 200.0), (304.0, 264.0));
        assert_eq!(d.size(&mut spot, |_| 9000.0), (304.0, 440.0));
        spot.own = Some(OwnSize { lines: 5, along: 260.0 });
        assert_eq!(d.size(&mut spot, |_| 9000.0), (260.0, 220.0));
    }

    #[test]
    fn a_dropped_slip_goes_onto_the_lines_and_level_with_the_text() {
        let d = desk(true);
        let size = (132.0, 240.0);
        let (x, y) = d.settle(size, (300.0, 433.0));
        assert_eq!(lines_from_first(&d, x).fract(), 0.0);
        assert!((x - 300.0).abs() <= 22.0);
        assert_eq!(y, 440.0, "it stands on the foot of the text");
        assert!(d.on_foot(size, (x, y)));
        assert_eq!(d.settle(size, (300.0, 90.0)).1, 80.0, "level with the head");
        assert_eq!(d.settle(size, (300.0, 250.0)).1, 250.0);
        // Never off the page, however far it is carried.
        let (x, y) = d.settle(size, (4000.0, 4000.0));
        assert!(x + 132.0 <= 1001.0 && y + 240.0 <= 760.0);
        let (x, y) = d.settle(size, (-500.0, -500.0));
        assert!(x >= -1.0 && y >= 0.0);

        let d = desk(false);
        let (x, y) = d.settle((304.0, 132.0), (217.0, 250.0));
        assert_eq!(x, 217.0);
        assert_eq!(lines_from_first(&d, y).fract(), 0.0);
    }

    #[test]
    fn a_slip_on_the_foot_stays_there_when_the_window_gets_lower() {
        let mut d = desk(true);
        let size = (132.0, 240.0);
        let at = d.settle(size, (324.0, 440.0));
        d.h = 660.0;
        d.pages[0].pane.h = 660.0;
        d.pages[0].text.h = 500.0;
        assert_eq!(d.lie(size, at, true).1, 340.0);
        assert_eq!(d.lie(size, (at.0, 100.0), false).1, 100.0);
    }

    #[test]
    fn a_new_slip_keeps_off_the_line_being_written_and_off_the_others() {
        for vertical in [true, false] {
            let mut d = desk(vertical);
            let caret = if vertical { Rect::new(324.0, 300.0, 44.0, 2.0) } else { Rect::new(300.0, 324.0, 2.0, 44.0) };
            d.pages[0].caret = Some(caret);
            let size = if vertical { (132.0, 240.0) } else { (304.0, 132.0) };
            let want = Want { size, near: 324.0, ..Default::default() };
            let mut put: Vec<Rect> = Vec::new();
            for _ in 0..4 {
                let (x, y) = d.spot(&want, &put);
                let slip = Rect::new(x, y, size.0, size.1);
                let line = if vertical { (324.0, 0.0, 44.0, 760.0) } else { (0.0, 324.0, 1000.0, 44.0) };
                let line = Rect::new(line.0, line.1, line.2, line.3);
                assert_eq!(slip.overlap(&line), 0.0, "vertical {vertical}: {slip:?} hides the caret's line");
                assert!(put.iter().all(|o| o.overlap(&slip) == 0.0), "vertical {vertical}: {slip:?} over {put:?}");
                put.push(slip);
            }
        }
    }

    #[test]
    fn the_slip_touched_last_keeps_its_place_and_the_rest_make_room() {
        let d = desk(true);
        let want = |x: f32| Want { size: (132.0, 240.0), at: Some((x, 440.0)), foot: true, ..Default::default() };
        let laid = d.make_room(&[want(324.0), want(368.0)]);
        assert_eq!(laid[1], Laid::Chosen(368.0, 440.0));
        let Laid::Aside(x, y) = laid[0] else { panic!("{:?} lies under the other", laid[0]) };
        assert_eq!(Rect::new(x, y, 132.0, 240.0).overlap(&Rect::new(368.0, 440.0, 132.0, 240.0)), 0.0);
        // Alone again, it goes back to where the writer put it.
        assert_eq!(d.make_room(&[want(324.0)]), [Laid::Chosen(324.0, 440.0)]);

        // A new one leaves those that lie there alone.
        let new = Want { size: (132.0, 240.0), near: 324.0, ..Default::default() };
        let laid = d.make_room(&[want(324.0), new]);
        assert_eq!(laid[0], Laid::Chosen(324.0, 440.0));
        let Laid::New(x, y) = laid[1] else { panic!("{:?} had room", laid[1]) };
        assert_eq!(Rect::new(x, y, 132.0, 240.0).overlap(&Rect::new(324.0, 440.0, 132.0, 240.0)), 0.0);

        // Slips never lie on each other. What has no room is left out.
        let small = Desk { w: 300.0, h: 260.0, ..desk(true) };
        let laid = small.make_room(&[want(60.0), want(60.0), want(60.0), want(60.0)]);
        assert!(matches!(laid[3], Laid::Chosen(..) | Laid::Aside(..)));
        assert_eq!(laid[0], Laid::NoRoom);
        let full = small.make_room(&[want(60.0), want(60.0), want(60.0), new]);
        assert!(matches!(full[3], Laid::New(..)), "what the writer asks for is shown, though the others make way");
        let lying: Vec<Rect> = laid
            .iter()
            .filter_map(|l| match *l {
                Laid::Chosen(x, y) | Laid::Aside(x, y) | Laid::New(x, y) => Some(Rect::new(x, y, 132.0, 240.0)),
                Laid::NoRoom => None,
            })
            .collect();
        for (i, a) in lying.iter().enumerate() {
            assert!(lying[i + 1..].iter().all(|b| a.overlap(b) <= 0.2 * a.w * a.h));
        }
    }

    #[test]
    fn a_slip_between_two_panes_goes_into_one_of_them() {
        let mut d = desk(true);
        d.pages[0].pane.w = 500.0;
        d.pages[0].text.w = 400.0;
        d.pages.push(Page { first: 560.0, pane: Rect::new(500.0, 0.0, 500.0, 760.0), ..d.pages[0] });
        let want = Want { size: (132.0, 240.0), at: Some((440.0, 440.0)), ..Default::default() };
        let (x, _) = match d.make_room(&[want])[0] {
            Laid::Chosen(x, y) | Laid::Aside(x, y) => (x, y),
            other => panic!("{other:?}"),
        };
        assert!(x + 132.0 <= 501.0 || x >= 499.0, "{x} lies across the divider");
    }

    #[test]
    fn a_slip_turns_to_glass_as_the_caret_comes_near_its_end() {
        let slip = Rect::new(324.0, 440.0, 132.0, 240.0);
        let caret = |x: f32, y: f32| Rect::new(x, y, 20.0, 2.0);
        assert!(covers_caret(&slip, &caret(340.0, 500.0)));
        assert!(covers_caret(&slip, &caret(340.0, 415.0)), "the next characters go under it");
        assert!(!covers_caret(&slip, &caret(340.0, 300.0)));
        assert!(!covers_caret(&slip, &caret(300.0, 500.0)));
    }

    #[test]
    fn pulling_the_corner_gives_whole_lines_and_finds_the_foot() {
        let d = desk(true);
        let own = d.pulled((132.0, 240.0), (324.0, 300.0), (60.0, 130.0));
        assert_eq!(own, OwnSize { lines: 4, along: 380.0 });
        assert_eq!(d.pulled((132.0, 240.0), (324.0, 300.0), (-500.0, -500.0)), OwnSize { lines: 3, along: 150.0 });
        let mut spot = Spot { own: Some(own), ..Default::default() };
        assert_eq!(d.size(&mut spot, |_| 0.0), (176.0, 380.0));

        let own = desk(false).pulled((304.0, 132.0), (0.0, 0.0), (40.0, 50.0));
        assert_eq!(own, OwnSize { lines: 4, along: 344.0 });
    }
}
