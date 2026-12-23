//! How the spine shares out its height between the title and the tabs. The
//! title gets smaller and takes more columns first. Then the tabs close up,
//! the two panels that aren't folders become icons, and the last folders go
//! under one tab that lists them. Nothing ever lies over anything else.

use ruqoku_editor::Typeface;

/// A window no taller than this counts as a low one, where the spine leaves
/// its edges out.
pub(super) const LOW: f32 = 800.0;
/// The trash and the settings at the foot.
const FOOT: f32 = 66.0;
/// The arrow under the title, and the space above it.
pub(super) const ARROW: f32 = 14.0;
pub(super) const ARROW_GAP: f32 = 6.0;
const TAB_LONGEST: f32 = 176.0;
/// How far a tab is cut before the title gives way, and how far at all.
const TAB_SHORT: f32 = 72.0;
const TAB_SHORTEST: f32 = 40.0;
/// The count of the folders that have no tab of their own.
pub(super) const COUNT: f32 = 18.0;
pub(super) const COUNT_GAP: f32 = 2.0;
pub(super) const RULE: f32 = 1.0;
/// How much lower the subtitle starts than the title.
pub(super) const SUB_DROP: f32 = 4.0;
/// The mark that shows where a folder held by the pointer goes.
pub(super) const MARK: f32 = 3.0;

/// How a piece of text on the spine is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Hand {
    pub face: Typeface,
    pub em: f32,
    pub spacing: f32,
    /// From one column to the next.
    pub pitch: f32,
}

impl Hand {
    fn tab(em: f32, spacing: f32) -> Hand {
        Hand { face: Typeface::Gothic, em, spacing, pitch: (em * 1.4).round() }
    }

    fn title(em: f32, columns: usize) -> Hand {
        let bold = columns == 1 && em >= 18.0;
        let (face, spacing) = if bold { (Typeface::SerifBold, 0.12) } else { (Typeface::Serif, 0.04) };
        Hand { face, em, spacing, pitch: (em * 1.25).round() }
    }

    const SUBTITLE: Hand = Hand { face: Typeface::Serif, em: 13.0, spacing: 0.0, pitch: 16.0 };
}

/// What tells how much room a text takes.
pub(super) trait Measure {
    /// How many columns `text` takes, `length` down or without a bound, and
    /// how long the longest is.
    fn measure(&mut self, text: &str, hand: Hand, length: Option<f32>) -> (usize, f32);
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Folder {
    pub name: String,
    /// It keeps its tab however little room there is.
    pub stays: bool,
}

/// All that decides how the spine is laid out.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Wanted {
    pub height: f32,
    pub low: bool,
    pub icons: bool,
    pub title: String,
    pub folders: Vec<Folder>,
    pub others: [String; 2],
    /// The name of the tab the last folders go under.
    pub more: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Spacing {
    pub top: f32,
    pub bottom: f32,
    pub gap: f32,
    /// Over and under the name in a tab, and how it is set.
    pub tab: (f32, f32),
    pub hand: Hand,
    /// How tall a tab with an icon is.
    pub icon: f32,
    /// Over and under the short line.
    pub rule: f32,
    /// Over and under the title, and between it and the first tab.
    pub title: (f32, f32),
    pub after: f32,
    /// How tall the title is at least.
    pub least: f32,
    /// How far down the tab the mark of the folder being written in stands.
    pub here: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Level {
    Open,
    Snug,
    Tight,
}

impl Spacing {
    fn of(level: Level, low: bool) -> Spacing {
        let (top, bottom, gap) = if low { (4.0, 0.0, 0.0) } else { (12.0, 10.0, 2.0) };
        if level == Level::Open {
            return Spacing {
                top,
                bottom,
                gap,
                tab: (11.0, 10.0),
                hand: Hand::tab(16.0, 0.08),
                icon: 40.0,
                rule: 8.0,
                title: (12.0, 11.0),
                after: 8.0,
                least: 90.0,
                here: 3.0,
            };
        }
        let (tab, hand) =
            if low { ((6.0, 5.0), Hand::tab(15.0, 0.0)) } else { ((8.0, 7.0), Hand::tab(15.0, 0.02)) };
        Spacing {
            top,
            bottom,
            gap,
            tab,
            hand,
            icon: 36.0,
            rule: 3.0,
            title: (8.0, 7.0),
            after: 2.0,
            least: 0.0,
            here: 0.0,
        }
    }

    /// What the title takes besides its text.
    fn round_title(&self) -> f32 {
        self.title.0 + self.title.1 + ARROW_GAP + ARROW
    }
}

/// Text that has its place: as tall as `height`, in at most `columns`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Set {
    pub text: String,
    pub hand: Hand,
    pub columns: usize,
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Title {
    pub main: Set,
    /// A 〜subtitle〜, in a small column of its own.
    pub sub: Option<Set>,
    /// None of it was cut or left out.
    pub whole: bool,
}

impl Title {
    fn height(&self) -> f32 {
        self.main.height.max(self.sub.as_ref().map_or(0.0, |s| s.height + SUB_DROP))
    }
}

/// The spine with every part given its height.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Fit {
    pub spacing: Spacing,
    pub title: Title,
    /// How tall each folder's tab is, in their order. One without a height is
    /// in the list of the tab `more`.
    pub folders: Vec<Option<f32>>,
    pub more: Option<f32>,
    pub others: [f32; 2],
    /// The two panels that aren't folders show their icons alone.
    pub drawn: bool,
}

impl Fit {
    pub fn title_height(&self) -> f32 {
        (self.title.height() + self.spacing.round_title()).max(self.spacing.least)
    }

    /// Where each folder that has a tab starts and ends, and the tab `more`.
    fn slots(&self) -> (Vec<(usize, f32, f32)>, Option<(f32, f32)>) {
        let s = &self.spacing;
        let mut y = s.top + self.title_height() + s.after + s.gap;
        let mut place = |h: f32| {
            let at = (y, y + h);
            y += h + s.gap;
            at
        };
        let folders = self.folders.iter().enumerate().filter_map(|(i, h)| {
            let (top, bottom) = place((*h)?);
            Some((i, top, bottom))
        });
        let folders = folders.collect();
        (folders, self.more.map(place))
    }

    /// Where the tab that lists the last folders starts.
    pub fn more_top(&self) -> f32 {
        self.slots().1.map_or(0.0, |(top, _)| top)
    }

    /// Which gap between the folders one held at `y` goes to, counted over
    /// all of them, and where the mark that shows it stands.
    pub fn gap_at(&self, y: f32) -> (usize, f32) {
        let (slots, more) = self.slots();
        let mark = |edge: f32| (edge - MARK / 2.0).round();
        let half = self.spacing.gap / 2.0;
        if let Some((i, top, _)) = slots.iter().find(|(_, top, bottom)| y < (top + bottom) / 2.0) {
            return (*i, mark(top - half));
        }
        if let Some((top, bottom)) = more
            && y > top
        {
            return (self.folders.len(), mark(bottom + half));
        }
        slots.last().map_or((0, mark(self.spacing.top)), |(i, _, bottom)| (i + 1, mark(bottom + half)))
    }
}

/// How tall a title needs its text to be: a short one all of it at 17 px, a
/// long one enough for a good start.
fn need(title: &str) -> f32 {
    ((title.chars().count() as f32 * 17.7).ceil() + 2.0).min(108.0)
}

/// A title that ends in 〜a subtitle〜, in its two parts.
fn split(title: &str) -> Option<(&str, &str)> {
    title.char_indices().find_map(|(at, c)| {
        let (main, sub) = (title[..at].trim_end(), &title[at..]);
        let dash = matches!(c, '〜' | '～' | '~' | '―' | '—' | '–');
        (dash && main.chars().count() >= 4 && sub.chars().count() > 1).then_some((main, sub))
    })
}

/// The text in at most `columns` columns that are as even as they can be, if
/// it has the room for them.
fn even(text: &str, hand: Hand, columns: usize, room: f32, m: &mut impl Measure) -> Option<Set> {
    let set = |height| Set { text: text.to_owned(), hand, columns, height };
    if columns == 1 {
        let length = m.measure(text, hand, None).1;
        return (length <= room).then(|| set(length));
    }
    let mut fits = |height: usize| m.measure(text, hand, Some(height as f32)).0 <= columns;
    let (mut short, mut long) = (0, room.max(0.0) as usize);
    if !fits(long) {
        return None;
    }
    while short + 1 < long {
        let middle = (short + long) / 2;
        if fits(middle) { long = middle } else { short = middle }
    }
    Some(set(long as f32))
}

/// The first of these sizes and numbers of columns that has the room.
fn first(text: &str, ways: &[(f32, usize)], room: f32, m: &mut impl Measure) -> Option<Set> {
    ways.iter().find_map(|&(em, columns)| even(text, Hand::title(em, columns), columns, room, m))
}

/// The whole title in the largest type that has the room, if any has.
fn whole(title: &str, room: f32, m: &mut impl Measure) -> Option<Title> {
    if let Some(main) = first(title, &[(23.0, 1), (21.0, 1), (19.0, 1), (17.0, 1)], room, m) {
        return Some(Title { main, sub: None, whole: true });
    }
    let parts = split(title);
    let main = parts.map_or(title, |(main, _)| main);
    if let Some((_, sub)) = parts
        && let Some(main) = first(main, &[(19.0, 1), (17.0, 1), (16.0, 2), (15.0, 2)], room, m)
    {
        let (length, height) = (m.measure(sub, Hand::SUBTITLE, None).1, room - SUB_DROP);
        let sub = Set { text: sub.to_owned(), hand: Hand::SUBTITLE, columns: 1, height: length.min(height) };
        return Some(Title { main, sub: Some(sub), whole: length <= height });
    }
    let main = first(main, &[(17.0, 2), (16.0, 2), (15.0, 2), (15.0, 3), (14.0, 3)], room, m)?;
    Some(Title { main, sub: None, whole: parts.is_none() })
}

struct Tabs {
    spacing: Spacing,
    folders: Vec<Option<f32>>,
    more: Option<f32>,
    others: [f32; 2],
    drawn: bool,
}

impl Tabs {
    fn new(w: &Wanted, level: Level, m: &mut impl Measure) -> Tabs {
        let spacing = Spacing::of(level, w.low);
        let drawn = w.icons || level == Level::Tight;
        let mut named = |name: &str| {
            let text = m.measure(name, spacing.hand, None).1;
            (text + spacing.tab.0 + spacing.tab.1).min(TAB_LONGEST)
        };
        let folders = w.folders.iter().map(|f| Some(if w.icons { spacing.icon } else { named(&f.name) })).collect();
        let others = w.others.each_ref().map(|name| if drawn { spacing.icon } else { named(name) });
        Tabs { spacing, folders, more: None, others, drawn }
    }

    /// What is left for the title's text.
    fn room(&self, height: f32) -> f32 {
        let s = &self.spacing;
        let tabs = self.folders.iter().flatten().chain(&self.more).chain(&self.others);
        let (count, tall) = tabs.fold((0usize, 0.0f32), |(n, tall), h| (n + 1, tall + h));
        // Between the title, the tabs, the short line, the room to spare and
        // the foot.
        let gaps = s.gap * (count + 3) as f32;
        height - s.top - s.bottom - s.round_title() - s.after - tall - gaps - 2.0 * s.rule - RULE - FOOT
    }

    /// Cuts the longest names by `over` in all, but none to less than `least`.
    fn shorten(&mut self, over: f32, least: f32) {
        let longest = self.folders.iter().flatten().copied().fold(0.0, f32::max);
        let mut cap = longest;
        while cap > least && self.folders.iter().flatten().map(|h| (h - cap).max(0.0)).sum::<f32>() < over {
            cap = (cap - 1.0).max(least);
        }
        for h in self.folders.iter_mut().flatten() {
            *h = h.min(cap);
        }
    }

    fn with(self, title: Title) -> Fit {
        let Tabs { spacing, folders, more, others, drawn } = self;
        Fit { spacing, title, folders, more, others, drawn }
    }
}

pub(super) fn fit(w: &Wanted, m: &mut impl Measure) -> Fit {
    let need = need(&w.title);
    for level in [Level::Open, Level::Snug, Level::Tight] {
        let tabs = Tabs::new(w, level, m);
        let room = tabs.room(w.height);
        if room >= need.max(tabs.spacing.least - tabs.spacing.round_title())
            && let Some(title) = whole(&w.title, room, m)
        {
            return tabs.with(title);
        }
    }
    let mut tabs = Tabs::new(w, Level::Tight, m);
    let s = tabs.spacing;
    let more = if w.icons {
        s.icon
    } else {
        s.tab.0 + m.measure(&w.more, s.hand, None).1 + COUNT_GAP + COUNT + s.tab.1
    };
    while tabs.room(w.height) < need {
        let last = (0..w.folders.len()).rev().find(|&i| tabs.folders[i].is_some() && !w.folders[i].stays);
        let Some(last) = last else { break };
        tabs.folders[last] = None;
        tabs.more = Some(more);
    }
    let start = need.min(60.0);
    for (tab, title) in [(TAB_SHORT, need), (TAB_SHORT, start), (TAB_SHORTEST, start)] {
        let over = title - tabs.room(w.height);
        if over <= 0.0 {
            break;
        }
        if !w.icons {
            tabs.shorten(over, tab);
        }
    }
    let room = tabs.room(w.height).max(0.0).floor();
    let title = whole(&w.title, room, m).unwrap_or_else(|| {
        let main = split(&w.title).map_or(w.title.as_str(), |(main, _)| main);
        let main = Set { text: main.to_owned(), hand: Hand::title(14.0, 3), columns: 3, height: room };
        Title { main, sub: None, whole: false }
    });
    tabs.with(title)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character is as long as it is wide, and a column breaks anywhere.
    struct Square;

    impl Measure for Square {
        fn measure(&mut self, text: &str, hand: Hand, length: Option<f32>) -> (usize, f32) {
            let (n, each) = (text.chars().count(), hand.em * (1.0 + hand.spacing));
            let column = length.map_or(usize::MAX, |l| (((l + 0.5) / each) as usize).max(1));
            (n.div_ceil(column).max(1), (n.min(column) as f32 * each).ceil())
        }
    }

    fn wanted(height: f32, title: &str, folders: usize) -> Wanted {
        let names = ["原稿", "登場人物と舞台", "プロット", "世界観", "年表", "地図と小道具", "編集者とのやりとりの記録"];
        let folder = |i: usize| Folder { name: names[i % names.len()].into(), stays: i == 0 || i + 1 == folders };
        Wanted {
            height,
            low: height < LOW - 80.0,
            icons: false,
            title: title.into(),
            folders: (0..folders).map(folder).collect(),
            others: ["コレクション".into(), "検索".into()],
            more: "ほか".into(),
        }
    }

    fn used(f: &Fit) -> f32 {
        let s = &f.spacing;
        let tabs: Vec<f32> = f.folders.iter().flatten().chain(&f.more).chain(&f.others).copied().collect();
        s.top
            + s.bottom
            + f.title_height()
            + s.after
            + tabs.iter().sum::<f32>()
            + s.gap * (tabs.len() + 3) as f32
            + 2.0 * s.rule
            + RULE
            + FOOT
    }

    #[test]
    fn a_short_title_stands_large_over_every_tab() {
        let f = fit(&wanted(900.0, "鷺坂の白地図", 4), &mut Square);
        assert_eq!((f.title.main.hand.em, f.title.main.columns), (23.0, 1));
        assert_eq!(f.title.main.hand.face, Typeface::SerifBold);
        assert!(f.folders.iter().all(Option::is_some) && f.more.is_none() && !f.drawn);
        assert_eq!(f.spacing, Spacing::of(Level::Open, false));
    }

    #[test]
    fn nothing_lies_over_anything_else() {
        let titles = ["雪", "鷺坂の白地図", "海辺の町で暮らす人々の話 〜夏のはじめから冬の終わりまで〜"];
        let long = "長い題名".repeat(12);
        for title in titles.into_iter().chain([long.as_str()]) {
            for folders in 2..16 {
                // A window 600 px tall leaves the spine about 500, and 438
                // under the tallest band.
                for height in (430..1400).step_by(20) {
                    for icons in [false, true] {
                        for open in [None, Some(folders - 2)] {
                            let mut w = Wanted { icons, ..wanted(height as f32, title, folders) };
                            if let Some(open) = open {
                                w.folders[open].stays = true;
                            }
                            let f = fit(&w, &mut Square);
                            let at = format!("{title}, {folders} folders in {height}, icons: {icons}");
                            assert!(used(&f) <= w.height + 0.01, "{at}: {} used", used(&f));
                            let kept = |i: usize| f.folders[i].is_some() || !w.folders[i].stays;
                            assert!((0..folders).all(kept), "{at}");
                            assert_eq!(f.more.is_some(), f.folders.iter().any(Option::is_none), "{at}");
                            assert!(f.title.height() >= 14.0, "{at}");
                            let width = f.title.main.hand.pitch * f.title.main.columns as f32;
                            assert!(width + f.title.sub.as_ref().map_or(0.0, |s| s.hand.pitch) <= 58.0, "{at}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_last_folders_give_up_their_tabs_first() {
        let w = wanted(620.0, "鷺坂の白地図", 12);
        let f = fit(&w, &mut Square);
        let hidden: Vec<usize> = (0..12).filter(|&i| f.folders[i].is_none()).collect();
        assert!(!hidden.is_empty() && f.drawn);
        let shown = *hidden.first().unwrap();
        assert_eq!(hidden, (shown..11).collect::<Vec<_>>());
    }

    #[test]
    fn the_tabs_close_up_before_any_becomes_an_icon() {
        let fits: Vec<Fit> = (520..1000).rev().map(|h| fit(&wanted(h as f32, "鷺坂の白地図", 5), &mut Square)).collect();
        let stage = |f: &Fit| match (f.spacing.after < 8.0, f.drawn, f.more.is_some()) {
            (false, false, false) => 0,
            (true, false, false) => 1,
            (true, true, false) => 2,
            (true, true, true) => 3,
            other => panic!("{other:?}"),
        };
        assert_eq!(stage(&fits[0]), 0);
        assert!(fits.iter().any(|f| stage(f) == 1) && fits.iter().any(|f| stage(f) == 2));
    }

    #[test]
    fn a_long_title_puts_its_subtitle_in_a_column_of_its_own() {
        let title = "海辺の町で暮らす人々 〜夏のはじめから冬の終わりまで〜";
        assert_eq!(split(title), Some(("海辺の町で暮らす人々", "〜夏のはじめから冬の終わりまで〜")));
        assert_eq!(split("夏――君と"), None);
        assert_eq!(split("海辺の町へ〜"), None);
        assert_eq!(split("〜海辺の町〜"), None);
        let whole = whole(title, 260.0, &mut Square).unwrap();
        assert_eq!((whole.main.text.as_str(), whole.main.columns), ("海辺の町で暮らす人々", 1));
        assert_eq!(whole.sub.unwrap().hand, Hand::SUBTITLE);
    }

    #[test]
    fn a_title_in_columns_breaks_evenly() {
        let set = even(&"あ".repeat(10), Hand::title(16.0, 2), 2, 200.0, &mut Square).unwrap();
        assert_eq!(set.height, 83.0);
        assert_eq!(even(&"あ".repeat(40), Hand::title(16.0, 2), 2, 200.0, &mut Square), None);
    }

    #[test]
    fn a_held_folder_goes_to_the_nearest_gap() {
        let f = fit(&wanted(860.0, "鷺坂の白地図", 4), &mut Square);
        let (slots, _) = f.slots();
        assert_eq!(f.gap_at(0.0).0, 0);
        for (i, top, bottom) in &slots {
            assert_eq!(f.gap_at(top + 1.0).0, *i);
            assert_eq!(f.gap_at(bottom - 1.0).0, i + 1);
        }
        assert_eq!(f.gap_at(860.0).0, 4);
        // Past the list of the others it goes to the very end; before that,
        // after the last folder that has a tab.
        let mut w = wanted(620.0, "鷺坂の白地図", 12);
        w.folders.iter_mut().for_each(|f| f.stays = f.name == "原稿");
        let f = fit(&w, &mut Square);
        let (slots, more) = f.slots();
        let (more, last) = (more.unwrap(), slots.last().unwrap());
        assert_eq!(f.gap_at(last.2 - 1.0).0, last.0 + 1);
        assert!(last.0 + 1 < 12);
        let (gap, mark) = f.gap_at(more.0 + 1.0);
        assert_eq!(gap, 12);
        assert!(mark > last.2);
    }
}
