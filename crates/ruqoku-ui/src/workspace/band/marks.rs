//! Where the notes stand over the bars. Foreshadowing is an arc from where it
//! is planted to where it pays off, or a stem with an open ring while nothing
//! pays it off. A handful are all drawn; of more, only the open ones and those
//! that touch the caret's scene are, and the rest leave a dot at each end and
//! show themselves when pointed at.
//!
//! Distances are from the left end of the strip and from its top.

/// As many as are all drawn.
const HANDFUL: usize = 3;
/// Half of what a note's end takes up, for pointing at it.
const END: f32 = 9.0;
/// How near the pointer has to come to an arc.
const NEAR: f32 = 7.0;
/// The longest a label gets, in characters.
const LONGEST: usize = 14;

/// A foreshadowing note.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Thread {
    pub planted: f32,
    pub quote: String,
    /// Where it pays off, and the words there.
    pub payoffs: Vec<(f32, String)>,
    /// Paid off, though perhaps nothing says where.
    pub done: bool,
    /// One of its ends is in the caret's scene.
    pub near: bool,
    /// It is the one followed, and the only one drawn in full then.
    pub on: bool,
}

/// The room the marks have.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Room {
    pub width: f32,
    /// Where the marks stand, a little over the bars.
    pub foot: f32,
    pub words: Words,
}

/// Where a label goes, for how tall the band is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Words {
    /// Under its arc, and over a ring.
    Apart,
    /// In the line of its arc, which breaks for it, and beside a ring on the
    /// side the text begins (`true` for the right).
    InLine(bool),
    /// There is no room for any.
    None,
}

impl Words {
    fn slim(self) -> bool {
        self == Words::None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Label {
    /// Its middle.
    pub x: f32,
    /// The line it stands on.
    pub y: f32,
    pub half: f32,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Arc {
    pub a: f32,
    pub b: f32,
    pub height: f32,
}

impl Arc {
    fn new(a: f32, b: f32, room: Room) -> Arc {
        let height = if room.words.slim() { 7.0 } else { (12.0 + (a - b).abs() * 0.1).min(room.foot - 8.0) };
        Arc { a, b, height }
    }

    /// How high its curve is pulled: it reaches three quarters of the way.
    pub fn pull(self) -> f32 {
        self.height * 1.33
    }

    fn distance(self, (x, y): (f32, f32), foot: f32) -> f32 {
        let at = |t: f32| {
            let s = 1.0 - t;
            let along = s * s * s + 3.0 * s * s * t;
            (self.a * along + self.b * (1.0 - along), foot - 3.0 * s * t * self.pull())
        };
        (0..24)
            .map(|i| to_segment((x, y), at(i as f32 / 24.0), at((i + 1) as f32 / 24.0)))
            .fold(f32::INFINITY, f32::min)
    }
}

fn to_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx * dx + dy * dy;
    let t = if len == 0.0 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len).clamp(0.0, 1.0) };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

/// A thread as it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Drawn {
    /// Which of the threads given it is.
    pub thread: usize,
    /// Drawn in full. One that isn't has its ends only, until pointed at.
    pub main: bool,
    /// The one followed.
    pub on: bool,
    pub planted: f32,
    /// Nothing pays it off yet.
    pub open: bool,
    pub arcs: Vec<Arc>,
    pub label: Option<Label>,
}

impl Drawn {
    pub fn hit(&self, at: (f32, f32), room: Room) -> bool {
        let by_end = |x: f32| (at.0 - x).abs() <= END && (room.foot - 12.0..=room.foot + 4.0).contains(&at.1);
        if self.open {
            return (at.0 - self.planted).abs() <= 12.0 && (0.0..=room.foot + 2.0).contains(&at.1);
        }
        let on_words = |l: &Label| (at.0 - l.x).abs() <= l.half && (at.1 - l.y + 5.0).abs() <= 8.0;
        by_end(self.planted)
            || self.arcs.iter().any(|a| by_end(a.b) || (self.main && a.distance(at, room.foot) <= NEAR))
            || (self.main && self.label.as_ref().is_some_and(on_words))
    }
}

/// Whether a revision note's tick at `x` is pointed at.
pub(super) fn hits_tick(at: (f32, f32), x: f32, room: Room) -> bool {
    (at.0 - x).abs() <= END && (room.foot - 12.0..=room.foot + 4.0).contains(&at.1)
}

/// The words of a label, cut when they are a whole sentence.
fn short(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

fn half_width(text: &str) -> f32 {
    text.chars().map(|c| if c.is_ascii() { 3.6 } else { 6.5 }).sum::<f32>() + 4.0
}

/// What already has words, which another label keeps clear of.
struct Taken {
    x: f32,
    /// None for what takes the whole height.
    y: Option<f32>,
    half: f32,
}

struct Labels {
    width: f32,
    taken: Vec<Taken>,
}

impl Labels {
    fn at(&mut self, x: f32, y: f32, text: &str) -> Option<Label> {
        let half = half_width(text);
        let clear = |t: &Taken| (t.x - x).abs() >= t.half + half || t.y.is_some_and(|ty| (ty - y).abs() >= 13.0);
        if text.is_empty() || x < half || x > self.width - half || !self.taken.iter().all(clear) {
            return None;
        }
        self.taken.push(Taken { x, y: Some(y), half });
        Some(Label { x, y, half, text: text.to_string() })
    }

    /// As near the middle of an arc as there is room.
    fn along(&mut self, arc: Arc, y: f32, text: &str) -> Option<Label> {
        let middle = (arc.a + arc.b) / 2.0;
        [0.0, -0.12, 0.12, -0.24, 0.24].into_iter().find_map(|f| self.at(middle + (arc.b - arc.a) * f, y, text))
    }
}

/// Decides what is drawn of each of `threads` and which have words. `names`
/// are the middles of the chapters' names, which run the whole height.
pub(super) fn place(threads: &[Thread], names: &[f32], room: Room) -> Vec<Drawn> {
    let few = threads.len() <= HANDFUL;
    let followed = threads.iter().any(|t| t.on);
    let foot = room.foot;
    let mut labels = Labels { width: room.width, taken: Vec::new() };
    if !room.words.slim() {
        labels.taken.extend(names.iter().map(|&x| Taken { x, y: None, half: 10.0 }));
        // A ring is clear of its own words and in the way of others.
        let rise = if room.words == Words::Apart { 9.0 } else { 4.0 };
        let rings = threads.iter().filter(|t| !t.done && t.payoffs.is_empty() && (t.on || !followed));
        labels.taken.extend(rings.map(|t| Taken { x: t.planted, y: Some(foot - rise), half: 5.0 }));
    }
    let mut order: Vec<usize> = (0..threads.len()).collect();
    order.sort_by_key(|&i| {
        let t = &threads[i];
        (!t.on, t.done || !t.payoffs.is_empty(), !t.near)
    });
    order
        .into_iter()
        .map(|i| {
            let t = &threads[i];
            let open = !t.done && t.payoffs.is_empty();
            let main = if followed { t.on } else { open || few || t.near };
            let arcs: Vec<Arc> = t.payoffs.iter().map(|(b, _)| Arc::new(t.planted, *b, room)).collect();
            let label = match (room.words, arcs.first()) {
                (Words::None, _) => None,
                (words, Some(&arc)) => {
                    let text = short(&t.payoffs[0].1);
                    let y = foot - arc.height + if words == Words::Apart { 16.0 } else { 5.0 };
                    if main {
                        labels.along(arc, y, &text)
                    } else {
                        // Shown when pointed at, over whatever is there.
                        let half = half_width(&text);
                        Some(Label { x: (arc.a + arc.b) / 2.0, y, half, text })
                    }
                }
                (Words::Apart, None) if open => labels.at(t.planted, foot - 22.0, &short(&t.quote)),
                (Words::InLine(right), None) if open => {
                    let text = short(&t.quote);
                    let off = (half_width(&text) + 9.0) * if right { -1.0 } else { 1.0 };
                    let y = foot - 9.0;
                    labels.at(t.planted + off, y, &text).or_else(|| labels.at(t.planted - off, y, &text))
                }
                _ => None,
            };
            Drawn { thread: i, main, on: t.on, planted: t.planted, open, arcs, label }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: Room = Room { width: 1200.0, foot: 38.0, words: Words::Apart };

    fn paid(a: f32, b: f32) -> Thread {
        Thread { planted: a, quote: "鍵".into(), payoffs: vec![(b, "開いた扉".into())], done: true, ..Thread::default() }
    }

    fn unpaid(a: f32) -> Thread {
        Thread { planted: a, quote: "古い手紙".into(), ..Thread::default() }
    }

    #[test]
    fn a_handful_are_drawn_whole_and_of_more_the_open_and_the_near() {
        let few = [paid(100.0, 500.0), paid(700.0, 900.0), unpaid(1000.0)];
        assert!(place(&few, &[], FULL).iter().all(|d| d.main && d.label.is_some()));

        let mut many: Vec<Thread> = (0..8).map(|i| paid(100.0 + i as f32 * 60.0, 900.0)).collect();
        many[5].near = true;
        many.push(unpaid(1100.0));
        let drawn = place(&many, &[], FULL);
        assert_eq!(drawn.len(), many.len());
        let whole: Vec<usize> = drawn.iter().filter(|d| d.main).map(|d| d.thread).collect();
        assert_eq!(whole, [8, 5], "the open one first, then the caret's scene");
    }

    #[test]
    fn only_the_one_followed_is_drawn_whole() {
        let mut threads = [paid(100.0, 500.0), paid(700.0, 900.0), unpaid(1000.0)];
        threads[1].on = true;
        let drawn = place(&threads, &[], FULL);
        let whole: Vec<usize> = drawn.iter().filter(|d| d.main).map(|d| d.thread).collect();
        assert_eq!(whole, [1]);
        assert!(drawn[0].on && drawn[0].label.is_some(), "it takes the room for its words first");
        assert!(drawn.iter().any(|d| d.thread == 2 && d.hit((1000.0, 24.0), FULL)), "the others are still pointed at");
    }

    #[test]
    fn no_two_labels_meet_and_none_leaves_the_strip() {
        let threads: Vec<Thread> = (0..3).map(|i| paid(200.0 + i as f32 * 4.0, 500.0 + i as f32 * 4.0)).collect();
        let labels: Vec<Label> = place(&threads, &[345.0], FULL).into_iter().filter_map(|d| d.label).collect();
        for (i, a) in labels.iter().enumerate() {
            assert!((a.x - 345.0).abs() >= a.half + 10.0, "clear of the chapter's name");
            for b in &labels[i + 1..] {
                assert!((a.x - b.x).abs() >= a.half + b.half || (a.y - b.y).abs() >= 13.0, "{a:?} {b:?}");
            }
        }
        assert_eq!(place(&[unpaid(5.0)], &[], FULL)[0].label, None, "too near the end for its words");
    }

    #[test]
    fn a_low_band_puts_words_beside_a_ring_on_the_side_the_text_begins() {
        let room = |right| Room { width: 1200.0, foot: 25.0, words: Words::InLine(right) };
        let beside = |right, x| place(&[unpaid(x)], &[], room(right))[0].label.as_ref().map(|l| l.x < x);
        assert_eq!(beside(true, 600.0), Some(true));
        assert_eq!(beside(false, 600.0), Some(false));
        assert_eq!(beside(true, 20.0), Some(false), "on the other side where there is no room");
        let slim = Room { width: 1200.0, foot: 9.0, words: Words::None };
        assert_eq!(place(&[unpaid(600.0), paid(100.0, 300.0)], &[], slim).iter().find_map(|d| d.label.clone()), None);
    }

    #[test]
    fn an_arc_is_pointed_at_along_its_line_and_a_faint_one_at_its_ends() {
        let drawn = place(&[paid(100.0, 500.0)], &[], FULL);
        let top = FULL.foot - drawn[0].arcs[0].height;
        assert!(drawn[0].hit((300.0, top), FULL), "at its top");
        assert!(drawn[0].hit((100.0, 36.0), FULL));
        assert!(!drawn[0].hit((300.0, 60.0), FULL), "the bars under it are not it");
        let faint = Drawn { main: false, ..drawn[0].clone() };
        assert!(!faint.hit((300.0, top), FULL));
        assert!(faint.hit((500.0, 36.0), FULL));
        let ring = &place(&[unpaid(700.0)], &[], FULL)[0];
        assert!(ring.hit((705.0, 10.0), FULL) && !ring.hit((730.0, 10.0), FULL));
    }

    #[test]
    fn a_note_paid_off_with_no_link_is_neither_open_nor_an_arc() {
        let settled = Thread { done: true, ..unpaid(300.0) };
        let drawn = &place(&[settled], &[], FULL)[0];
        assert!(!drawn.open && drawn.arcs.is_empty() && drawn.label.is_none());
    }

    #[test]
    fn a_long_quote_is_cut() {
        assert_eq!(short("あの日、彼女が置いていった古い手紙のことを"), "あの日、彼女が置いていった古…");
        assert_eq!(short(" 鍵 "), "鍵");
    }
}
