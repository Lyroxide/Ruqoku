use gpui_kit::{Bounds, Pixels, Point, point, px};

use ruqoku_core::project::WritingMode;
use ruqoku_text::Style;

use super::page::Page;
use crate::glyphs::Place;

/// Below this line spacing the reading beside a word reaches the rule between
/// the lines, and the rule breaks off beside it.
const RULES_CLEAR_RUBY: f32 = 2.15;

/// Lines run along the inline axis and follow each other along the block
/// axis, on which line `n` of the text has the band from `n` pitches to
/// `n + 1`: first the gap its ruby stands in, then its characters. A ruled
/// line goes through the middle of the gap, so the box between two rules
/// reaches half a gap further than the band ([`Geom::half_gap`]).
#[derive(Clone)]
pub(super) struct Geom {
    pub mode: WritingMode,
    pub style: Style,
    pub title_style: Style,
    pub show_title: bool,
    pub band: f32,
    pub origin_inline: f32,
    pub origin_block: f32,
    /// How far in from the leading edge (top, or right in vertical writing)
    /// of the part of the view that shows lines the text's first band starts.
    pub lead: f32,
    /// How much of the view shows lines.
    pub viewport: f32,
    /// Blank page before the first line and after the last, in whole lines.
    pub before: f32,
    pub after: f32,
    pub margin: f32,
    /// `None` with a look, which has a sheet of paper of its own.
    pub page: Option<Page>,
    /// How much further from its word a reading stands than the layout puts
    /// it, so that a mark on the word never touches it.
    pub lift: f32,
    pub breaks_beside_ruby: bool,
    /// The screen's pixels to one of the view's.
    pub scale: f32,
}

/// How much wider than its characters a mark on a word is, on either side,
/// where a reading leaves it that much.
pub(super) const HAIR: f32 = 1.0;

/// `v` on a whole pixel of the screen. One that lies between two always goes
/// the same way, however it was rounded before.
pub(super) fn whole(v: f32, scale: f32) -> f32 {
    (v * scale - 0.1).round() / scale
}

/// The whole pixels of the screen in `v`, at least one.
fn pixels(v: f32, scale: f32) -> f32 {
    (v * scale + 1e-3).floor().max(1.0)
}

/// How thick a ruled line is: a pixel of the view, or the whole pixels of the
/// screen that come nearest under it.
pub(super) fn hair(scale: f32) -> f32 {
    pixels(1.0, scale) / scale
}

impl Geom {
    /// The space before document `src`'s title in Continuous view: an empty
    /// line, and none before the first.
    pub fn band_before(&self, src: usize) -> f32 {
        if src > 0 { self.band } else { 0.0 }
    }

    pub fn point(&self, inline: f32, block: f32, scroll: f32) -> Point<Pixels> {
        match self.mode {
            WritingMode::Horizontal => point(px(self.origin_inline + inline), px(self.origin_block + block - scroll)),
            WritingMode::Vertical => point(px(self.origin_block - (block - scroll)), px(self.origin_inline + inline)),
        }
    }

    pub fn rect(&self, i0: f32, i1: f32, b0: f32, b1: f32, scroll: f32) -> Bounds<Pixels> {
        let a = self.point(i0, b0, scroll);
        let b = self.point(i1, b1, scroll);
        Bounds::from_corners(point(a.x.min(b.x), a.y.min(b.y)), point(a.x.max(b.x), a.y.max(b.y)))
    }

    /// What lies between `b0` and `b1` on the block axis, on whole pixels of
    /// the screen there and so as wide on every line of the text.
    pub fn band(&self, i0: f32, i1: f32, (b0, b1): (f32, f32), scroll: f32) -> Bounds<Pixels> {
        let mut r = self.rect(i0, i1, b0, b1, scroll);
        let on_whole = |from: Pixels, len: Pixels| {
            let start = whole(from.as_f32(), self.scale);
            let end = whole((from + len).as_f32(), self.scale).max(start + 1.0 / self.scale);
            (px(start), px(end - start))
        };
        match self.mode {
            WritingMode::Horizontal => (r.origin.y, r.size.height) = on_whole(r.origin.y, r.size.height),
            WritingMode::Vertical => (r.origin.x, r.size.width) = on_whole(r.origin.x, r.size.width),
        }
        r
    }

    /// A line along the text that starts at `b` on the block axis and is
    /// `thick` pixels of the screen thick.
    pub fn line(&self, i0: f32, i1: f32, b: f32, thick: f32, scroll: f32) -> Bounds<Pixels> {
        self.band(i0, i1, (b, b + thick / self.scale), scroll)
    }

    pub fn unmap(&self, p: Point<Pixels>, scroll: f32) -> (f32, f32) {
        match self.mode {
            WritingMode::Horizontal => (p.x.as_f32() - self.origin_inline, p.y.as_f32() - self.origin_block + scroll),
            WritingMode::Vertical => (p.y.as_f32() - self.origin_inline, self.origin_block - p.x.as_f32() + scroll),
        }
    }

    /// Half the gap between two lines: from the start of a line's band to
    /// the middle of the rule before it.
    pub fn half_gap(&self) -> f32 {
        self.style.gap() / 2.0
    }

    /// How thick a ruled line is.
    pub fn hair(&self) -> f32 {
        hair(self.scale)
    }

    /// The whole pixels of the screen in `v`, at least one.
    pub fn pixels(&self, v: f32) -> f32 {
        pixels(v, self.scale)
    }

    /// The room between a line's characters and a reading beside the next.
    fn to_the_reading(&self) -> f32 {
        (self.style.gap() - self.style.ruby_size() - self.lift).max(0.0)
    }

    /// `wanted` pixels of the screen, or as many as there is room for after
    /// a line's characters: a mark there stays clear of the rule and of what
    /// stands beside the next line.
    pub fn thick_after(&self, wanted: f32) -> f32 {
        let to_the_rule = to_the_rule(&self.style, self.hair());
        wanted.min(self.pixels(to_the_rule.min(self.to_the_reading()) - 2.0 * HAIR))
    }

    /// Where a line `thick` pixels of the screen thick starts after a line's
    /// characters, which end at `end`: past the marks on them, or where the
    /// next reading leaves no room for that, as far before it as it takes.
    pub fn after(&self, end: f32, thick: f32) -> f32 {
        end + HAIR.min(self.to_the_reading() - thick / self.scale)
    }

    /// How far a reading reaches past the start of its line's box, where the
    /// lines stand close. The view shows its lines from so far before a box,
    /// or it would cut the readings of the first one, and stops as far before
    /// another, whose readings it would show without their words.
    pub fn overhang(&self) -> f32 {
        if !self.breaks_beside_ruby {
            return 0.0;
        }
        let over = self.style.ruby_size() + self.lift - self.half_gap() + self.hair() / 2.0;
        (over * self.scale - 0.01).ceil().max(0.0) / self.scale
    }

    /// Where the rule before line `n`, counted from the first line of the
    /// text, is on the block axis: exactly halfway between the characters of
    /// that line and those of the one before it.
    pub fn rule(&self, n: i64) -> (f32, f32) {
        let middle = n as f32 * self.style.pitch + self.half_gap();
        (middle - self.hair() / 2.0, middle + self.hair() / 2.0)
    }

    /// Where the box round a line's characters starts, on the page and on the
    /// block axis: right after the rule before line `n`.
    pub fn box_start(&self, n: i64) -> f32 {
        self.rule(n).1
    }

    /// How far a title is moved from where its band puts it, so that its
    /// characters stand in the middle of the two lines each of its own takes.
    pub fn title_shift(&self) -> f32 {
        self.half_gap() - self.style.pitch + self.title_style.size / 2.0
    }

    /// How far across the view a point of the window is, from its leading
    /// edge.
    pub fn across(&self, p: Point<Pixels>) -> f32 {
        self.unmap(p, 0.0).1 + self.lead
    }

    /// Whether a point is where lines show, and not in what is left over
    /// past the last whole one.
    pub fn shows(&self, p: Point<Pixels>) -> bool {
        (0.0..self.viewport).contains(&self.across(p))
    }

    pub fn snap(&self, v: f32) -> f32 {
        (v * self.scale).round() / self.scale
    }

    /// The scroll nearest to `scroll` that rests on whole lines.
    pub fn whole_lines(&self, scroll: f32) -> f32 {
        (scroll / self.style.pitch + 0.5).floor() * self.style.pitch
    }

    /// How far from the view's leading edge the characters that end at
    /// `line_end` are centred, when nothing is scrolled.
    pub fn centre(&self, line_end: f32) -> f32 {
        self.lead + line_end - self.style.size / 2.0
    }

    /// The characters of a line and a hair on either side, on the block
    /// axis: how wide every mark on words is. The line's own ruby and that of
    /// the next line may leave less than a hair, and then it is only that.
    pub fn marked(&self, (e0, e1): (f32, f32)) -> (f32, f32) {
        (e0 - HAIR.min(self.lift), e1 + HAIR.min(self.to_the_reading()))
    }
}

/// From a line's characters to the rule beside them, which is `hair` thick.
fn to_the_rule(style: &Style, hair: f32) -> f32 {
    (style.gap() - hair) / 2.0
}

/// The ruby's distance from its word: a twentieth of a character more than
/// touching it. Where the rule goes on past the ruby it may be less, to keep
/// the ruby off the rule. Where the rule breaks off there is none, unless the
/// gap has room for it on either side of the ruby.
pub(super) fn lift(style: &Style, line_spacing: f32, hair: f32) -> f32 {
    let wanted = (style.size / 20.0).round().max(1.0);
    if !breaks_beside_ruby(style, line_spacing, hair) {
        wanted.min(to_the_rule(style, hair) - style.ruby_size())
    } else if (style.gap() - style.ruby_size()) / 2.0 >= wanted {
        wanted
    } else {
        0.0
    }
}

/// Whether the ruby beside a line reaches the rule in the middle of its gap,
/// which is `hair` thick.
pub(super) fn breaks_beside_ruby(style: &Style, line_spacing: f32, hair: f32) -> bool {
    line_spacing < RULES_CLEAR_RUBY || style.ruby_size() > to_the_rule(style, hair)
}

/// The view's geometry as it stands scrolled.
pub(super) struct Scrolled<'a> {
    pub geom: &'a Geom,
    pub scroll: f32,
}

impl Place for Scrolled<'_> {
    fn point(&self, inline: f32, block: f32) -> Point<Pixels> {
        self.geom.point(inline, block, self.scroll)
    }

    fn lift(&self) -> f32 {
        self.geom.lift
    }

    fn block_range(&self, cull: Bounds<Pixels>) -> Option<(f32, f32)> {
        let (_, b0) = self.geom.unmap(cull.origin, self.scroll);
        let (_, b1) = self.geom.unmap(point(cull.right(), cull.bottom()), self.scroll);
        Some((b0.min(b1), b0.max(b1)))
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use ruqoku_core::doc::ExplicitMark;
    use ruqoku_core::settings::Tcy;
    use ruqoku_core::text::Strictness;

    const SCALES: [f32; 6] = [1.0, 1.25, 1.5, 1.75, 2.0, 2.5];

    fn style(size: f32, line_spacing: f32) -> Style {
        Style {
            mode: WritingMode::Vertical,
            chain: Vec::new(),
            size,
            pitch: (size * line_spacing).round(),
            letter_spacing: 0.0,
            line_length: size * 40.0,
            strictness: Strictness::Strict,
            hanging: true,
            tcy: Tcy::TwoDigits,
            standard_mark: ExplicitMark::SesameFilled,
        }
    }

    pub fn geom(mode: WritingMode, size: f32, line_spacing: f32, scale: f32) -> Geom {
        let mut style = style(size, line_spacing);
        style.pitch = (style.pitch * scale).round() / scale;
        let hair = hair(scale);
        let mut g = Geom {
            mode,
            title_style: style.clone(),
            show_title: false,
            band: 0.0,
            origin_inline: 0.0,
            origin_block: 0.0,
            lead: 0.0,
            viewport: 600.0,
            before: 0.0,
            after: 0.0,
            margin: 0.0,
            page: Some(Page { lead: style.pitch, ..Page::default() }),
            lift: lift(&style, line_spacing, hair),
            breaks_beside_ruby: breaks_beside_ruby(&style, line_spacing, hair),
            scale,
            style,
        };
        g.lead = g.style.pitch - g.box_start(0);
        g.origin_block = if mode == WritingMode::Vertical { 1200.0 - g.lead } else { g.lead };
        g
    }

    /// Where something is across the lines, from the leading edge and in
    /// pixels of the screen.
    fn across(g: &Geom, b: Bounds<Pixels>) -> (f32, f32) {
        let (from, to) = match g.mode {
            WritingMode::Horizontal => (b.top().as_f32(), b.bottom().as_f32()),
            WritingMode::Vertical => (1200.0 - b.right().as_f32(), 1200.0 - b.left().as_f32()),
        };
        (from * g.scale, to * g.scale)
    }

    #[test]
    fn a_rule_is_exactly_halfway_between_two_lines_and_on_whole_pixels() {
        for (size, spacing) in [(20.0, 2.2), (18.0, 2.2), (17.0, 1.9), (23.0, 2.35), (15.0, 1.5)] {
            for scale in SCALES {
                let g = geom(WritingMode::Vertical, size, spacing, scale);
                for n in 1..40 {
                    let (a, b) = g.rule(n);
                    let above = n as f32 * g.style.pitch;
                    let below = above + g.style.gap();
                    assert!(((a - above) - (below - b)).abs() < 1e-3, "{size} at {spacing}: {a} to {b}");
                    let edge = (g.lead + a) * scale;
                    assert!((edge - edge.round()).abs() < 1e-2, "{size} at {spacing}: {edge} is not a whole pixel");
                }
            }
        }
    }

    #[test]
    fn a_mark_is_as_wide_on_every_line_and_its_line_starts_where_it_ends() {
        for mode in [WritingMode::Horizontal, WritingMode::Vertical] {
            for (size, spacing) in [(20.0, 2.2), (18.0, 2.2), (17.0, 1.9), (23.0, 2.35)] {
                for scale in SCALES {
                    let g = geom(mode, size, spacing, scale);
                    let mut widths = Vec::new();
                    for n in 0..3000 {
                        let end = (n + 1) as f32 * g.style.pitch;
                        // As the view stands scrolled to the line.
                        let scroll = n as f32 * g.style.pitch;
                        let (b0, b1) = g.marked((end - size, end));
                        let mark = across(&g, g.band(0.0, 100.0, (b0, b1), scroll));
                        let line = across(&g, g.line(0.0, 100.0, end + HAIR, 3.0, scroll));
                        assert!((line.0 - mark.1).abs() < 0.01, "{size} at {scale}: {line:?} after {mark:?}");
                        assert!((line.1 - line.0 - 3.0).abs() < 0.01, "{size} at {scale}: {line:?}");
                        assert!((mark.0 - mark.0.round()).abs() < 0.01, "{size} at {scale}: {mark:?}");
                        widths.push((mark.1 - mark.0).round());
                    }
                    assert!(widths.iter().all(|w| *w == widths[0]), "{mode:?}, {size} at {scale}: {widths:?}");
                }
            }
        }
    }

    #[test]
    fn a_line_under_words_stays_clear_of_the_rule_and_of_the_next_reading() {
        let g = geom(WritingMode::Horizontal, 20.0, 2.2, 1.0);
        assert_eq!([2.0, 3.0].map(|t| g.thick_after(t)), [2.0, 3.0]);
        for spacing in [1.5, 1.6, 1.8, 2.0, 2.2] {
            for scale in SCALES {
                let g = geom(WritingMode::Horizontal, 20.0, spacing, scale);
                let (thick, end) = (g.thick_after(9.0), g.style.pitch);
                let from = g.after(end, thick);
                let to = from + thick / scale;
                let next_reading = end + g.style.gap() - g.lift - g.style.ruby_size();
                assert!(to < g.rule(1).0 && to <= next_reading + 1e-3, "{spacing} at {scale}: {from} to {to}");
                assert!(from >= end - 1.0 / scale - 1e-3, "{spacing} at {scale}: {from} is on the characters");
                if spacing >= 1.8 {
                    assert_eq!(from, end + HAIR, "{spacing} at {scale}: past the marks on them");
                }
            }
        }
    }

    #[test]
    fn close_lines_show_their_readings_whole() {
        for (size, spacing) in [(20.0, 2.2), (18.0, 2.2), (20.0, 3.0)] {
            assert_eq!(geom(WritingMode::Vertical, size, spacing, 1.0).overhang(), 0.0, "{size} at {spacing}");
        }
        for (size, spacing) in [(20.0, 2.0), (20.0, 1.8), (20.0, 1.5), (14.0, 2.2)] {
            for scale in SCALES {
                let g = geom(WritingMode::Vertical, size, spacing, scale);
                let reading = g.style.gap() - g.lift - g.style.ruby_size();
                let edge = g.box_start(0) - g.overhang();
                let what = format!("{size} at {spacing}, {scale}: {edge}");
                assert!(edge <= reading + 0.01 && edge > reading - 1.01 / scale, "{what}");
                assert!(edge >= -0.01 - 0.5 * g.hair(), "{what}: the line before shows");
            }
        }
    }

    #[test]
    fn what_lies_between_two_pixels_always_goes_the_same_way() {
        for noise in [-0.004, 0.0, 0.004] {
            assert_eq!(whole(20.5 + noise, 1.0), 20.0);
            assert_eq!(whole(21.0 + noise, 1.0), 21.0);
            assert_eq!(whole(20.25 + noise, 2.0), 20.0);
        }
    }

    #[test]
    fn a_title_stands_in_the_middle_of_its_two_lines() {
        let mut g = geom(WritingMode::Vertical, 20.0, 2.2, 1.0);
        (g.title_style.size, g.title_style.pitch) = (32.0, 88.0);
        let (e0, e1) = (g.title_shift() + 88.0 - 32.0, g.title_shift() + 88.0);
        assert!(((e0 - g.rule(0).1) - (g.rule(2).0 - e1)).abs() < 1e-3, "{e0} to {e1}");
    }

    #[test]
    fn a_mark_is_a_hair_wider_than_its_characters_and_clear_of_the_ruby() {
        for size in [14.0, 18.0, 20.0, 28.0] {
            for spacing in [1.5, 1.6, 1.8, 2.0, 2.2, 3.0] {
                let g = geom(WritingMode::Horizontal, size, spacing, 1.0);
                let em = (g.style.gap(), g.style.pitch);
                let (a, b) = g.marked(em);
                let ruby_end = em.0 - g.lift;
                assert!(a >= ruby_end && a <= em.0, "{size} at {spacing}: {a} is under the ruby to {ruby_end}");
                let ruby_start = ruby_end - g.style.ruby_size();
                assert!(ruby_start >= -1e-3, "{size} at {spacing}: the ruby reaches the line before");
                let past = b - em.1;
                assert!(past >= 0.0 && past <= ruby_start.max(0.0), "{size} at {spacing}: {past} into the next ruby");
                if spacing >= 1.8 {
                    // Between a rule and its word the ruby has half a pixel
                    // to spare at one size, and so has the mark.
                    let hair = if (size, spacing) == (18.0, 2.2) { 0.5 } else { 1.0 };
                    assert_eq!((em.0 - a, past), (hair, 1.0), "{size} at {spacing}");
                }
            }
        }
    }

    #[test]
    fn rules_break_beside_ruby_only_where_it_reaches_them() {
        let breaks = |size, spacing| breaks_beside_ruby(&style(size, spacing), spacing, 1.0);
        assert!(!breaks(20.0, 2.2) && !breaks(18.0, 2.2) && !breaks(20.0, 2.15));
        assert!(breaks(20.0, 2.1) && breaks(20.0, 1.6));
        // Over small text the ruby is larger than half of it.
        assert!(breaks(12.0, 2.2));
        // As thick as the rule is, it leaves the ruby half a pixel too little.
        assert!(breaks(17.0, 2.2));
    }

    #[test]
    fn an_unbroken_rule_is_clear_of_the_ruby_beside_it() {
        for size in 16..=60 {
            for spacing in [2.15, 2.2, 2.35, 2.6, 3.0] {
                for scale in SCALES {
                    let g = geom(WritingMode::Horizontal, size as f32, spacing, scale);
                    if g.breaks_beside_ruby {
                        continue;
                    }
                    let what = format!("{size} at {spacing}, {scale}");
                    let ruby_end = g.style.gap() - g.lift;
                    let ruby_start = ruby_end - g.style.ruby_size();
                    assert!(g.lift >= 0.0, "{what}: {} onto the word", g.lift);
                    assert!(ruby_start >= g.rule(0).1 - 1e-3, "{what}: {ruby_start} is on the rule");
                    assert!(g.marked((g.style.gap(), g.style.pitch)).0 >= ruby_end, "{what}: the mark is on the ruby");
                }
            }
        }
    }

    #[test]
    fn scrolling_rests_on_whole_lines() {
        let g = geom(WritingMode::Vertical, 20.0, 2.2, 1.0);
        for g in [Geom { page: None, ..g.clone() }, g] {
            assert_eq!([0.0, 21.9, 22.0, 60.0, -30.0].map(|s| g.whole_lines(s)), [0.0, 0.0, 44.0, 44.0, -44.0]);
        }
    }
}
