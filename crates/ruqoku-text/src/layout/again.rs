//! A paragraph laid out again after an edit, from the layout it had before.
//!
//! The lines before the edit stay as they are up to the last whose end the
//! text of the edit may have had a say in. From there the lines are set
//! again, one window of the text after another, until one starts where a line
//! started before the edit: everything after that is as it was, and only
//! moves. The result is the layout the whole text would get, to the last bit.
//!
//! That rests on [`settled`] places, where the text before and the text after
//! have no part in each other's setting. Windows start and end at them, and
//! the runs that are shaped again meet the old ones there.

use super::*;

/// How many bytes past the edit are shaped at first. About half the time the
/// lines of prose fall in again with the old ones within that.
const AHEAD: usize = 1024;
/// How many bytes a paragraph has for this to be any faster than to lay it
/// out whole.
pub const LONG: usize = 3 * 1024;

/// Whether the text on either side of `b` is segmented, grouped and broken
/// into lines without regard to the other: a line may always break there.
pub(super) fn settled(s: &str, b: usize) -> bool {
    let mut before = s[..b].chars().rev();
    let (Some(prev), Some(next)) = (before.next(), s[b..].chars().next()) else { return true };
    if breaks_after(prev) && breaks_before(next) {
        return true;
    }
    prev == ' ' && next.is_ascii_alphabetic() && before.next().is_some_and(|c| c.is_ascii_alphabetic())
}

/// [`settled`], and not within a span.
fn loose(para: &Paragraph, b: usize) -> bool {
    let span = para.spans.partition_point(|s| s.end <= b);
    para.spans.get(span).is_none_or(|s| s.start >= b) && settled(&para.text, b)
}

/// What is the same in two versions of a paragraph. The rest starts and ends
/// outside every span.
struct Same {
    /// Bytes at the start and at the end.
    head: usize,
    tail: usize,
}

impl Same {
    fn of(was: &Paragraph, para: &Paragraph) -> Same {
        let (a, b) = (&was.text, &para.text);
        let mut head = text::shared_start(a, b);
        let mut tail = text::shared_end(a, b);
        let first = was.spans.iter().zip(&para.spans).take_while(|(x, y)| x == y && x.end <= head).count();
        let (old, new) = (&was.spans[first..], &para.spans[first..]);
        let last = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take_while(|(x, y)| {
                let alike = (a.len() - x.start, a.len() - x.end) == (b.len() - y.start, b.len() - y.end);
                alike && x.kind == y.kind && a.len() - x.start <= tail
            })
            .count();
        for (spans, len) in [(old, a.len()), (new, b.len())] {
            let (edited, after) = spans.split_at(spans.len() - last);
            for s in edited {
                head = head.min(s.start);
                tail = tail.min(len - s.end);
            }
            if let Some(s) = after.first() {
                head = head.min(s.start);
            }
        }
        // The two overlap where the edit repeats what is beside it, and
        // where it is of spans alone.
        Same { head, tail: tail.min(a.len().min(b.len()) - head) }
    }
}

/// Where to set a paragraph from.
struct Window {
    /// Where the text shaped for it starts, far enough before the first line
    /// for the readings that overhang that.
    byte: usize,
    /// How many clusters come before that.
    clusters: usize,
    /// The first line to set, and where it starts.
    line: usize,
    start: usize,
}

impl Window {
    /// The lines `old` has up to the edit stay.
    fn new(old: &ParagraphLayout, was: &Paragraph, same: &Same) -> Window {
        // The runs up to here end before the cluster the edit may have grown.
        let untouched = was.text[..same.head].char_indices().rev().map(|(i, _)| i).find(|&i| settled(&was.text, i));
        let shaped_alike = last_run(&old.trail.runs, was, untouched.unwrap_or(0));
        let line = old.trail.looked.iter().position(|&l| l as usize > shaped_alike).unwrap_or(0);
        let byte = if line < 2 { 0 } else { last_run(&old.trail.runs, was, old.lines[line - 2].start + 1) };
        let clusters = old.clusters.partition_point(|c| (c.start as usize) < byte);
        Window { byte, clusters, line, start: old.lines[line].start }
    }
}

/// The last of the runs to start before `limit`, at a [`loose`] place.
fn last_run(runs: &[u32], para: &Paragraph, limit: usize) -> usize {
    let before = &runs[..runs.partition_point(|&r| (r as usize) < limit)];
    before.iter().rev().map(|&r| r as usize).find(|&r| loose(para, r)).unwrap_or(0)
}

/// Where a window over the text up to `least` can end.
fn window_end(para: &Paragraph, least: usize) -> usize {
    let len = para.text.len();
    (least..len).find(|&b| para.text.is_char_boundary(b) && loose(para, b)).unwrap_or(len)
}

/// The lines set again, in the places they have in the paragraph.
#[derive(Default)]
struct Fresh {
    lines: Vec<Line>,
    clusters: Vec<ClusterBox>,
    rubies: Vec<RubyBox>,
    /// By layer.
    glyphs: [Vec<PGlyph>; 3],
    trail: Trail,
}

impl Fresh {
    /// Adds the lines of a window, which count from its start. `spans` come
    /// before it.
    fn add(&mut self, window: &Window, spans: usize, part: ParagraphLayout) {
        let byte = window.byte as u32;
        self.lines.extend(part.lines.into_iter().map(|l| Line {
            start: l.start + window.byte,
            end: l.end + window.byte,
            first_cluster: l.first_cluster + window.clusters,
            ..l
        }));
        self.clusters.extend(part.clusters.into_iter().map(|c| ClusterBox { start: c.start + byte, end: c.end + byte, ..c }));
        self.rubies.extend(part.rubies.into_iter().map(|r| RubyBox { span: r.span + spans, ..r }));
        for g in part.glyphs {
            self.glyphs[g.layer as usize].push(PGlyph { cluster: g.cluster + window.clusters as u32, ..g });
        }
        let in_paragraph = |b: u32| if b == TO_THE_END { b } else { b + byte };
        self.trail.looked.extend(part.trail.looked.into_iter().map(in_paragraph));
        self.trail.runs.retain(|&r| r < byte);
        self.trail.runs.extend(part.trail.runs.into_iter().map(in_paragraph));
    }
}

impl Engine {
    /// The [`layout`](Self::layout) of `para`, taken from the one `was` has
    /// in the same style. After an edit within a long paragraph that is far
    /// less work, unless its lines never again start where they did.
    pub fn relayout(
        &self,
        para: &Paragraph,
        style: &Style,
        was: &Paragraph,
        old: Arc<ParagraphLayout>,
    ) -> ParagraphLayout {
        if para.text.len() < LONG {
            return self.layout(para, style);
        }
        self.relayout_ahead(para, style, was, old, AHEAD)
    }

    fn relayout_ahead(
        &self,
        para: &Paragraph,
        style: &Style,
        was: &Paragraph,
        old: Arc<ParagraphLayout>,
        mut ahead: usize,
    ) -> ParagraphLayout {
        let fits = old.trail.looked.len() == old.lines.len()
            && old.lines.last().is_some_and(|l| l.end == was.text.len())
            && (old.pitch, old.size) == (style.pitch, style.size);
        if !fits || para.text.is_empty() {
            return self.layout(para, style);
        }
        let len = para.text.len();
        let same = Same::of(was, para);
        let unedited = len - same.tail;
        let was_at = |at: usize| at + was.text.len() - len;
        let mut fresh = Fresh::default();
        let mut window = Window::new(&old, was, &same);
        let first = (window.line, window.byte);
        let mut least = unedited;
        let rejoins = loop {
            least += ahead;
            let to = window_end(para, least);
            let spans = para.spans.partition_point(|s| s.end <= window.byte);
            let text = Paragraph {
                text: para.text[window.byte..to].into(),
                spans: para.spans[spans..]
                    .iter()
                    .take_while(|s| s.start < to)
                    .map(|s| Span::new(s.start - window.byte, s.end - window.byte, s.kind.clone()))
                    .collect(),
            };
            let set = self.shape_paragraph(Shaper::new(&self.cache), &text, style, false);
            // Runs are cut from left to right, so where one starts that did
            // before, and only the text after the edit has a say, the rest
            // are the same too.
            let rejoin = set.base.runs.iter().copied().find(|&r| {
                let at = window.byte + r as usize;
                let prev = para.text[..at].chars().next_back().map_or(0, char::len_utf8);
                at >= unedited + prev
                    && old.trail.runs.binary_search(&(was_at(at) as u32)).is_ok()
                    && loose(para, at)
            });
            // A reading before that place may overhang the two units after it.
            let alike = rejoin.map_or(usize::MAX, |r| set.unit_at(r as usize) + 2);
            let unit = set.unit_at(window.start - window.byte);
            let (ends, old_line) = set_lines(&text, &set, style, unit, to == len, |unit| {
                let start = (unit >= alike).then(|| was_at(window.byte + set.byte_at(unit)))?;
                old.lines.binary_search_by_key(&start, |l| l.start).ok()
            });
            let next = ends.last().map_or(unit, |e| e.unit);
            let mut part = position(&text, &set, (unit, window.line), &ends, style);
            let start = window.byte + set.byte_at(next);
            part.trail.runs = set.base.runs;
            fresh.add(&window, spans, part);
            if let (Some(line), Some(run)) = (old_line, rejoin) {
                let run = window.byte as u32 + run;
                fresh.trail.runs.retain(|&r| r < run);
                break Some((line, was_at(run as usize)));
            }
            if to == len {
                break None;
            }
            (window.line, window.start) = (first.0 + fresh.lines.len(), start);
            if let [.., line, _] = &fresh.lines[..] {
                let byte = last_run(&fresh.trail.runs, para, line.start + 1);
                if byte >= fresh.lines[0].start.max(window.byte + 1) {
                    window.byte = byte;
                    let past = fresh.clusters.partition_point(|c| (c.start as usize) < byte);
                    window.clusters = fresh.lines[0].first_cluster + past;
                }
            }
            ahead *= 2;
        };
        splice(Arc::unwrap_or_clone(old), fresh, first, rejoins, was, para, style)
    }
}

/// The ends of the lines from unit `first` on, as far as the text of a window
/// tells, or up to a unit that `rejoins` an old line.
fn set_lines(
    text: &Paragraph,
    set: &Unbroken,
    style: &Style,
    first: usize,
    whole: bool,
    rejoins: impl Fn(usize) -> Option<usize>,
) -> (Vec<End>, Option<usize>) {
    // The last run may go on past the window.
    let mut sure = set.base.runs.last().map_or(0, |&r| r as usize);
    if let Some(s) = text.spans.iter().find(|s| s.start < sure && sure < s.end) {
        sure = s.start;
    }
    let breaker = Breaker::new(&text.text, set, style);
    let mut ends = Vec::new();
    let mut unit = first;
    while unit < set.units.len() {
        if let Some(line) = rejoins(unit) {
            return (ends, Some(line));
        }
        let end = breaker.line(unit);
        if !whole && (end.looked > set.units.len() || set.byte_at(end.looked) > sure) {
            break;
        }
        unit = end.unit;
        ends.push(end);
    }
    (ends, None)
}

/// Puts the lines set again in the place of the old ones, from the `first`
/// line and run up to those they rejoin the old at, and moves the rest.
fn splice(
    mut l: ParagraphLayout,
    fresh: Fresh,
    first: (usize, usize),
    rejoins: Option<(usize, usize)>,
    was: &Paragraph,
    para: &Paragraph,
    style: &Style,
) -> ParagraphLayout {
    let last = rejoins.unwrap_or((l.lines.len(), was.text.len()));
    let lines = first.0..last.0;
    let clusters = l.clusters_on(lines.clone());
    let line_of = |line: usize| l.rubies.partition_point(|r| (r.line as usize) < line);
    let rubies = line_of(lines.start)..line_of(lines.end);
    let run_of = |byte: usize| l.trail.runs.partition_point(|&r| (r as usize) < byte);
    let runs = run_of(first.1)..run_of(last.1);

    // Each difference wraps, so that adding it can also take away.
    let bytes = para.text.len().wrapping_sub(was.text.len());
    let down = (lines.start + fresh.lines.len()).wrapping_sub(lines.end);
    let along = (clusters.start + fresh.clusters.len()).wrapping_sub(clusters.end);
    let spans = para.spans.len().wrapping_sub(was.spans.len());
    if bytes != 0 || along != 0 {
        for line in &mut l.lines[lines.end..] {
            line.start = line.start.wrapping_add(bytes);
            line.end = line.end.wrapping_add(bytes);
            line.first_cluster = line.first_cluster.wrapping_add(along);
        }
    }
    if bytes != 0 || down != 0 {
        let (bytes, down) = (bytes as u32, down as u32);
        for c in &mut l.clusters[clusters.end..] {
            c.start = c.start.wrapping_add(bytes);
            c.end = c.end.wrapping_add(bytes);
            c.line = c.line.wrapping_add(down);
        }
    }
    if bytes != 0 {
        let looked = l.trail.looked[lines.end..].iter_mut().filter(|l| **l != TO_THE_END);
        for at in looked.chain(&mut l.trail.runs[runs.end..]) {
            *at = at.wrapping_add(bytes as u32);
        }
    }
    if down != 0 || spans != 0 {
        for r in &mut l.rubies[rubies.end..] {
            r.span = r.span.wrapping_add(spans);
            r.line = r.line.wrapping_add(down as u32);
            r.block1 = r.line as f32 * style.pitch + style.gap();
            r.block0 = r.block1 - style.ruby_size();
        }
    }

    // From the last layer to the first, so that the places of the others hold.
    for (layer, own) in [Layer::Base, Layer::Ruby, Layer::Mark].into_iter().zip(fresh.glyphs).rev() {
        let place = |c: usize| l.glyphs.partition_point(|g| (g.layer, g.cluster as usize) < (layer, c));
        let (start, end, stop) = (place(clusters.start), place(clusters.end), place(usize::MAX));
        if along != 0 {
            for g in &mut l.glyphs[end..stop] {
                g.cluster = g.cluster.wrapping_add(along as u32);
            }
        }
        l.glyphs.splice(start..end, own);
    }
    l.clusters.splice(clusters, fresh.clusters);
    l.rubies.splice(rubies, fresh.rubies);
    l.trail.looked.splice(lines.clone(), fresh.trail.looked);
    l.trail.runs.splice(runs, fresh.trail.runs);
    l.lines.splice(lines, fresh.lines);
    l
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruqoku_core::font::FamilyId;

    fn style(e: &Engine, mode: WritingMode, chars: f32) -> Style {
        Style {
            mode,
            chain: e.fonts.chain(&FamilyId::Bundled("noto-serif-jp".into()), None, 400),
            size: 18.0,
            pitch: 32.0,
            letter_spacing: 0.0,
            line_length: chars * 18.0,
            strictness: Strictness::Strict,
            hanging: true,
            tcy: Tcy::TwoDigits,
            standard_mark: ExplicitMark::SesameFilled,
        }
    }

    const MODES: [WritingMode; 2] = [WritingMode::Horizontal, WritingMode::Vertical];

    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, sides: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 16) as usize % sides
        }

        fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
            from[self.roll(from.len())]
        }

        fn text(&mut self, from: &[&str], pieces: usize) -> String {
            (0..pieces).map(|_| self.pick(from)).collect()
        }

        /// Up to `most` characters of `s`, mostly from around one of the
        /// `seams`.
        fn range(&mut self, s: &str, most: usize, seams: &[usize]) -> Range<usize> {
            let on = |s: &str, at: usize| (0..=at.min(s.len())).rev().find(|&b| s.is_char_boundary(b)).unwrap_or(0);
            let start = match self.roll(3) {
                0 => on(s, self.roll(s.len() + 1)),
                _ => on(s, (seams[self.roll(seams.len())] + self.roll(19)).saturating_sub(12)),
            };
            let len = self.roll(most + 1);
            let end = s[start..].char_indices().nth(len).map_or(s.len(), |(i, _)| start + i);
            start..end
        }

        fn span(&mut self) -> SpanKind {
            match self.roll(6) {
                0 => SpanKind::Emphasis(Mark::Standard),
                1 => SpanKind::Emphasis(Mark::Explicit(ExplicitMark::SesameOpen)),
                n => SpanKind::Ruby(self.text(&KANA, 2 * n - 3)),
            }
        }

        /// A paragraph of `texts`, with a span at every other character if it
        /// is to be `annotated`.
        fn paragraph(&mut self, texts: &[&str], pieces: usize, annotated: bool) -> Paragraph {
            let text = self.text(texts, pieces);
            let mut spans = Vec::new();
            let mut chars = text.char_indices().map(|(i, _)| i);
            while annotated && let Some(start) = chars.nth(self.roll(3)) {
                let Some(end) = chars.nth(self.roll(2)) else { break };
                spans.push(Span::new(start, end, self.span()));
            }
            Paragraph::with_spans(text, spans)
        }
    }

    const PROSE: [&str; 14] = [
        "吾輩は猫である。",
        "名前はまだ無い。",
        "どこで生れたか、",
        "とんと見当がつかぬ。",
        "「ニャーニャー」",
        "と泣いていた事だけは",
        "記憶している",
        "……",
        "――",
        "ちょっと待って！",
        "『本当に？』",
        "　",
        "時々",
        "（笑）",
    ];
    const KANA: [&str; 8] = ["あ", "い", "う", "か", "漢", "字", "ア", "山"];
    const SHORT_WORDS: [&str; 10] = ["あ", "の", "漢", "字", "山", "が", "。", "」", "「", "、"];
    const LATIN: [&str; 9] = ["the ", "office ", "waffle ", "AVATAR ", "a ", "To, ", "fjord. ", "e\u{301}te\u{301} ", "\u{201C}ok\u{201D} "];
    const MIXED: [&str; 40] = [
        "あ", "漢字", "。", "、", "」", "「", "っ", "ー", "ゃ", "！？", "!?", "!!", "1", "12", "123", "2026年", "a", "Wi-Fi",
        "office ", " ", "  ", "　", "\t", "\u{3099}", "は\u{309A}", "\u{301}", "e\u{301}", "👨\u{200D}👩\u{200D}👧", "👍🏽", "🇯🇵", "\u{200D}",
        "葛\u{E0100}", "𠮷", "ﾊﾞ", "ไทยภาษา", "한국", "…", "→", "℃", "\u{E000}",
    ];

    /// One edit of the kind a writer makes, more often than not where a line
    /// or a run of text starts.
    fn edited(p: &Paragraph, old: &ParagraphLayout, dice: &mut Dice, texts: &[&str]) -> Paragraph {
        let runs = old.trail.runs.iter().map(|&r| r as usize);
        let seams: Vec<usize> = runs.chain(old.lines.iter().map(|l| l.start)).chain([0]).collect();
        let mut spans = p.spans.clone();
        let mut text = p.text.clone();
        match dice.roll(10) {
            kind @ 0..=6 => {
                let range = dice.range(&text, if kind < 4 { 0 } else { 6 }, &seams);
                let pieces = if kind == 4 { 0 } else { 1 + dice.roll(2) };
                let from = if dice.roll(3) == 0 { &MIXED[..] } else { texts };
                let with = dice.text(from, pieces);
                spans.retain(|s| s.end <= range.start || s.start >= range.end || (s.start <= range.start && range.end <= s.end));
                for s in &mut spans {
                    if s.start >= range.end && s.end > range.start {
                        s.start = s.start - range.len() + with.len();
                    }
                    if s.end > range.start {
                        s.end = s.end - range.len() + with.len();
                    }
                }
                text.replace_range(range, &with);
            }
            7 if !spans.is_empty() => {
                spans.remove(dice.roll(spans.len()));
            }
            8 if !spans.is_empty() => {
                let i = dice.roll(spans.len());
                if spans[i].kind.is_ruby() {
                    spans[i].kind = SpanKind::Ruby(dice.text(&KANA, 1 + i % 5));
                }
            }
            _ => {
                let range = dice.range(&text, 8, &seams);
                spans.retain(|s| s.end <= range.start || s.start >= range.end);
                spans.push(Span::new(range.start, range.end, dice.span()));
            }
        }
        spans.sort_by_key(|s| s.start);
        Paragraph::with_spans(text, spans)
    }

    fn assert_same(again: &ParagraphLayout, whole: &ParagraphLayout, p: &Paragraph, what: &str) {
        fn first<T: PartialEq + std::fmt::Debug>(a: &[T], b: &[T], name: &str, what: &str) {
            let i = a.iter().zip(b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
            assert!(a == b, "{what}: {name} {i} is {:?}, not {:?}; {} of {}", a.get(i), b.get(i), a.len(), b.len());
        }
        let what = &format!("{what} in {:?}", if p.text.len() < 600 { &p.text } else { "a longer text" });
        first(&again.lines, &whole.lines, "line", what);
        first(&again.clusters, &whole.clusters, "cluster", what);
        first(&again.glyphs, &whole.glyphs, "glyph", what);
        first(&again.rubies, &whole.rubies, "ruby", what);
        first(&again.trail.runs, &whole.trail.runs, "run", what);
        first(&again.trail.looked, &whole.trail.looked, "looked", what);
        assert!(again == whole, "{what}");
    }

    /// Each edit starts from the layout the one before it left, so anything
    /// an edit left wrong would also show in the next.
    fn edit_in_a_row(mode: WritingMode) {
        let e = Engine::new(Arc::new(FontRegistry::bundled().unwrap()));
        let texts: [(&str, &[&str], usize); 5] =
            [("prose", &PROSE, 90), ("ruby", &SHORT_WORDS, 400), ("kana", &KANA, 400), ("latin", &LATIN, 150), ("mixed", &MIXED, 300)];
        for (seed, (name, pieces, len)) in texts.into_iter().enumerate() {
            for (chars, strictness) in [(7.3, Strictness::Loose), (12.0, Strictness::Normal), (31.0, Strictness::Strict)] {
                let mut st = style(&e, mode, chars);
                st.strictness = strictness;
                st.hanging = strictness != Strictness::Normal;
                st.letter_spacing = if strictness == Strictness::Loose { 0.05 } else { 0.0 };
                st.tcy = if strictness == Strictness::Strict { Tcy::UpToThreeDigits } else { Tcy::TwoDigits };
                let mut dice = Dice(0x9E37_79B9_7F4A_7C15 ^ (seed as u64 + 1) ^ ((chars as u64) << 8));
                let mut was = dice.paragraph(pieces, len, name == "ruby");
                let mut old = Arc::new(e.layout(&was, &st));
                for i in 0..200 {
                    let p = edited(&was, &old, &mut dice, pieces);
                    let ahead = [1, 60, 300, AHEAD][dice.roll(4)];
                    let again = e.relayout_ahead(&p, &st, &was, old, ahead);
                    let what = format!("{mode:?} {name} at {chars}, edit {i} with {ahead} ahead");
                    assert_same(&again, &e.layout(&p, &st), &p, &what);
                    (was, old) = (p, Arc::new(again));
                }
            }
        }
    }

    #[test]
    fn edits_in_a_row_leave_the_vertical_layout_the_whole_text_gets() {
        edit_in_a_row(WritingMode::Vertical);
    }

    #[test]
    fn edits_in_a_row_leave_the_horizontal_layout_the_whole_text_gets() {
        edit_in_a_row(WritingMode::Horizontal);
    }

    #[test]
    fn a_character_typed_into_a_long_paragraph_sets_only_the_text_around_it() {
        let e = Engine::new(Arc::new(FontRegistry::bundled().unwrap()));
        let was = Paragraph::new(Dice(7).text(&PROSE, 6000));
        for mode in MODES {
            let st = style(&e, mode, 40.0);
            let shaped = |f: &dyn Fn() -> ParagraphLayout| {
                let (hits, misses) = e.cache_stats();
                let l = f();
                let (h, m) = e.cache_stats();
                (l, h + m - hits - misses)
            };
            let (old, whole) = shaped(&|| e.layout(&was, &st));
            assert!(whole > 500, "{whole} runs");
            let old = Arc::new(old);
            for at in [0, was.text.len() / 2, was.text.len()] {
                let at = (at..).find(|&i| was.text.is_char_boundary(i)).unwrap();
                let mut p = was.clone();
                p.text.insert(at, '猫');
                let (again, runs) = shaped(&|| e.relayout(&p, &st, &was, old.clone()));
                assert!(runs < 60, "{runs} of {whole} runs, typing at {at}");
                assert_same(&again, &e.layout(&p, &st), &p, &format!("{mode:?}, typing at {at}"));
            }
        }
    }

    /// A line and a run of text start between two of these readings. How far
    /// the second overhangs the character they share still depends on the first.
    #[test]
    fn a_reading_changed_before_the_start_of_a_line_moves_the_one_after_it() {
        let e = Engine::new(Arc::new(FontRegistry::bundled().unwrap()));
        let reading = |s: &str| SpanKind::Ruby(s.into());
        let (mut text, mut spans) = ("山".to_string(), Vec::new());
        for _ in 0..220 {
            spans.push(Span::new(text.len(), text.len() + 3, reading("かんじよ")));
            text.push_str("漢の");
        }
        let was = Paragraph::with_spans(text, spans);
        for mode in MODES {
            let st = style(&e, mode, 120.8);
            let old = Arc::new(e.layout(&was, &st));
            for i in 144..150 {
                let mut p = was.clone();
                p.spans[i].kind = reading("かな");
                let again = e.relayout_ahead(&p, &st, &was, old.clone(), 100);
                assert_same(&again, &e.layout(&p, &st), &p, &format!("{mode:?}, reading {i}"));
            }
        }
    }

    /// A window ends and runs are cut at these places, as if the segmenter
    /// started afresh there.
    #[test]
    fn a_line_may_break_at_every_settled_place() {
        let mut dice = Dice(99);
        for strictness in [Strictness::Strict, Strictness::Normal, Strictness::Loose] {
            let seg = line_segmenter(strictness);
            let mut settled_places = 0;
            for texts in [&PROSE[..], &LATIN, &MIXED] {
                let s = dice.text(texts, 2000);
                let breaks: Vec<usize> = seg.segment_str(&s).collect();
                let graphemes = text::grapheme_boundaries(&s);
                for b in (1..s.len()).filter(|&b| s.is_char_boundary(b) && settled(&s, b)) {
                    settled_places += 1;
                    assert!(graphemes.binary_search(&b).is_ok());
                    let i = breaks.binary_search(&b).unwrap_or_else(|_| panic!("{strictness:?}: {:?}", &s[..b]));
                    let end = (b + 300..s.len()).find(|&e| s.is_char_boundary(e) && settled(&s, e));
                    let Some(end) = end else { continue };
                    let window: Vec<usize> = seg.segment_str(&s[b..end]).map(|at| at + b).collect();
                    assert_eq!(window, breaks[i..i + window.len()], "{strictness:?}: {:?}", &s[b..end]);
                }
            }
            assert!(settled_places > 3000, "{settled_places}");
        }
    }
}
