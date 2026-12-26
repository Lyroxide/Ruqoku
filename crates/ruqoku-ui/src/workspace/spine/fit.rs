use ruqoku_editor::Typeface;

use super::TOOLS;

pub(super) const LOW: f32 = 800.0;
const FOOT: f32 = 66.0;
pub(super) const ARROW: f32 = 14.0;
pub(super) const ARROW_GAP: f32 = 6.0;
const TAB_LONGEST: f32 = 176.0;
const TAB_LEAST_BEFORE_TITLE: f32 = 72.0;
const TAB_LEAST: f32 = 40.0;
pub(super) const COUNT: f32 = 18.0;
pub(super) const COUNT_GAP: f32 = 2.0;
pub(super) const RULE: f32 = 1.0;
pub(super) const SUB_DROP: f32 = 4.0;
pub(super) const MARK: f32 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Hand {
    pub face: Typeface,
    pub em: f32,
    pub spacing: f32,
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

pub(super) trait Measure {
    fn measure(&mut self, text: &str, hand: Hand, length: Option<f32>) -> (usize, f32);
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Folder {
    pub name: String,
    pub stays: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Wanted {
    pub height: f32,
    pub low: bool,
    pub icons: bool,
    pub title: String,
    pub folders: Vec<Folder>,
    pub others: [String; TOOLS.len()],
    pub more: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Padding {
    pub over: f32,
    pub under: f32,
}

impl Padding {
    pub fn both(self) -> f32 {
        self.over + self.under
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Spacing {
    pub top: f32,
    pub bottom: f32,
    pub gap: f32,
    pub tab: Padding,
    pub hand: Hand,
    pub icon: f32,
    pub rule: f32,
    pub title: Padding,
    pub after: f32,
    pub least: f32,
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
                tab: Padding { over: 8.0, under: 8.0 },
                hand: Hand::tab(16.0, 0.08),
                icon: 40.0,
                rule: 8.0,
                title: Padding { over: 12.0, under: 11.0 },
                after: 8.0,
                least: 90.0,
                here: 3.0,
            };
        }
        let (tab, hand) = if low {
            (Padding { over: 6.0, under: 5.0 }, Hand::tab(15.0, 0.0))
        } else {
            (Padding { over: 8.0, under: 7.0 }, Hand::tab(15.0, 0.02))
        };
        Spacing {
            top,
            bottom,
            gap,
            tab,
            hand,
            icon: 36.0,
            rule: 3.0,
            title: Padding { over: 8.0, under: 7.0 },
            after: 2.0,
            least: 0.0,
            here: 0.0,
        }
    }

    fn round_title(&self) -> f32 {
        self.title.both() + ARROW_GAP + ARROW
    }
}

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
    pub sub: Option<Set>,
    pub whole: bool,
}

impl Title {
    fn height(&self) -> f32 {
        self.main.height.max(self.sub.as_ref().map_or(0.0, |s| s.height + SUB_DROP))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Fit {
    pub spacing: Spacing,
    pub title: Title,
    pub folders: Vec<Option<f32>>,
    pub more: Option<f32>,
    pub others: [f32; TOOLS.len()],
    pub others_as_icons: bool,
}

impl Fit {
    pub fn title_height(&self) -> f32 {
        (self.title.height() + self.spacing.round_title()).max(self.spacing.least)
    }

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

    pub fn more_top(&self) -> f32 {
        self.slots().1.map_or(0.0, |(top, _)| top)
    }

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

fn need(title: &str) -> f32 {
    ((title.chars().count() as f32 * 17.7).ceil() + 2.0).min(108.0)
}

fn split(title: &str) -> Option<(&str, &str)> {
    title.char_indices().find_map(|(at, c)| {
        let (main, sub) = (title[..at].trim_end(), &title[at..]);
        let dash = matches!(c, '〜' | '～' | '~' | '―' | '—' | '–');
        (dash && main.chars().count() >= 4 && sub.chars().count() > 1).then_some((main, sub))
    })
}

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

fn first(text: &str, ways: &[(f32, usize)], room: f32, m: &mut impl Measure) -> Option<Set> {
    ways.iter().find_map(|&(em, columns)| even(text, Hand::title(em, columns), columns, room, m))
}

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
    others: [f32; TOOLS.len()],
    others_as_icons: bool,
}

impl Tabs {
    fn new(w: &Wanted, level: Level, m: &mut impl Measure) -> Tabs {
        let spacing = Spacing::of(level, w.low);
        let others_as_icons = w.icons || level == Level::Tight;
        let mut named = |name: &str| {
            let text = m.measure(name, spacing.hand, None).1;
            (text + spacing.tab.both()).min(TAB_LONGEST)
        };
        let folders = w.folders.iter().map(|f| Some(if w.icons { spacing.icon } else { named(&f.name) })).collect();
        let others = w.others.each_ref().map(|name| if others_as_icons { spacing.icon } else { named(name) });
        Tabs { spacing, folders, more: None, others, others_as_icons }
    }

    fn room(&self, height: f32) -> f32 {
        let s = &self.spacing;
        let tabs = self.folders.iter().flatten().chain(&self.more).chain(&self.others);
        let (count, tall) = tabs.fold((0usize, 0.0f32), |(n, tall), h| (n + 1, tall + h));
        let gaps = s.gap * (count + 3) as f32;
        height - s.top - s.bottom - s.round_title() - s.after - tall - gaps - 2.0 * s.rule - RULE - FOOT
    }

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
        let Tabs { spacing, folders, more, others, others_as_icons } = self;
        Fit { spacing, title, folders, more, others, others_as_icons }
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
        s.tab.both() + m.measure(&w.more, s.hand, None).1 + COUNT_GAP + COUNT
    };
    while tabs.room(w.height) < need {
        let last = (0..w.folders.len()).rev().find(|&i| tabs.folders[i].is_some() && !w.folders[i].stays);
        let Some(last) = last else { break };
        tabs.folders[last] = None;
        tabs.more = Some(more);
    }
    let start = need.min(60.0);
    for (tab, title) in [(TAB_LEAST_BEFORE_TITLE, need), (TAB_LEAST_BEFORE_TITLE, start), (TAB_LEAST, start)] {
        let over = title - tabs.room(w.height);
        if over <= 0.0 {
            break;
        }
        if !w.icons {
            tabs.shorten(over, tab);
        }
    }
    if tabs.more.is_some() && tabs.room(w.height) < start {
        tabs.more = Some(s.icon);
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
    use ruqoku_core::i18n::Lang;

    use super::*;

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
            others: TOOLS.map(|(_, _, key, _)| Lang::Ja.t(key)),
            more: Lang::Ja.t("spine.more"),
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
        assert!(f.folders.iter().all(Option::is_some) && f.more.is_none() && !f.others_as_icons);
        assert_eq!(f.spacing, Spacing::of(Level::Open, false));
    }

    #[test]
    fn a_short_spine_keeps_the_tools_and_the_open_folder_in_either_language() {
        for lang in Lang::ALL {
            let mut w = wanted(430.0, "鷺坂の白地図", 12);
            w.folders[2].stays = true;
            w.others = TOOLS.map(|(_, _, key, _)| lang.t(key));
            w.more = lang.t("spine.more");
            let f = fit(&w, &mut Square);
            assert!(f.folders[2].is_some() && f.more.is_some());
            assert!(f.others_as_icons && f.others.iter().all(|&h| h == f.spacing.icon));
            assert!(f.title.height() >= 14.0 && used(&f) <= w.height, "{lang:?}: {} used", used(&f));
        }
    }

    #[test]
    fn nothing_lies_over_anything_else() {
        let titles = ["雪", "鷺坂の白地図", "海辺の町で暮らす人々の話 〜夏のはじめから冬の終わりまで〜"];
        let long = "長い題名".repeat(12);
        for title in titles.into_iter().chain([long.as_str()]) {
            for folders in 2..16 {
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
        assert!(!hidden.is_empty() && f.others_as_icons);
        let shown = *hidden.first().unwrap();
        assert_eq!(hidden, (shown..11).collect::<Vec<_>>());
    }

    #[test]
    fn the_tabs_close_up_before_any_becomes_an_icon() {
        let fits: Vec<Fit> = (520..1000).rev().map(|h| fit(&wanted(h as f32, "鷺坂の白地図", 5), &mut Square)).collect();
        let stage = |f: &Fit| match (f.spacing.after < 8.0, f.others_as_icons, f.more.is_some()) {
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
