//! Disposable vocabulary, learned from the current manuscript only. Require
//! independent uses before correcting a split. Never promote a guess to a name.
use super::{Lexicon, han, katakana, numeral, predictor};
use crate::{Part, Scene, text::Readings};
use aho_corasick::{AhoCorasick, MatchKind};
use std::collections::{HashMap, HashSet};
use vaporetto::Sentence;

#[derive(Default)]
struct Evidence {
    count: usize,
    particles: u8,
    honorifics: usize,
    scenes: usize,
    last_scene: usize,
}

impl Evidence {
    fn observe(&mut self, scene: usize, particle: u8, honorific: bool) {
        if self.count == 0 || self.last_scene != scene {
            self.scenes += 1;
            self.last_scene = scene;
        }
        self.count += 1;
        self.particles |= particle;
        self.honorifics += usize::from(honorific);
    }
}

#[derive(Default)]
pub(crate) struct SharedJoins {
    words: HashSet<String>,
    matcher: Option<AhoCorasick>,
}

fn particle(c: char) -> u8 {
    match c {
        'は' => 1,
        'が' => 2,
        'を' => 4,
        'の' => 8,
        'に' => 16,
        'も' => 32,
        'と' => 64,
        'で' => 128,
        _ => 0,
    }
}

fn kana_word(word: &str) -> bool {
    // A recurrent clause like そんなこと is not an indivisible word.
    let Ok(mut sentence) = Sentence::from_raw(word) else {
        return false;
    };
    predictor().predict(&mut sentence);
    sentence.iter_tokens().count() == 1
}

const MAX_PATTERNS: usize = 512;
const MAX_CANDIDATES: usize = 16384;

fn title(right: &str) -> bool {
    right
        .strip_prefix(['様', '殿', '君'])
        .or_else(|| right.strip_prefix("先生"))
        .is_some_and(|tail| !tail.starts_with(han))
}

fn time_context(left: &str, right: &str) -> bool {
    left.ends_with(numeral)
        || right.starts_with(numeral)
        || ["午前", "午後", "朝", "夜", "晩", "今日の", "明日の"].iter().any(|s| left.ends_with(s))
        || [
            "半",
            "頃",
            "ごろ",
            "ころ",
            "過ぎ",
            "を過ぎ",
            "を回",
            "ちょうど",
            "の鐘",
            "前",
            "から",
            "まで",
            "に集合",
            "に出発",
            "に出る",
        ]
        .iter()
        .any(|s| right.starts_with(s))
}

fn matcher(patterns: Vec<&str>, limit: usize) -> Option<AhoCorasick> {
    if patterns.is_empty() || patterns.len() > limit {
        return None;
    }
    AhoCorasick::builder().match_kind(MatchKind::LeftmostLongest).build(patterns).ok()
}

fn word_matcher(mut patterns: Vec<&str>) -> Option<AhoCorasick> {
    // The same person can be annotated with and without their title.
    // Prefer the independently supported stem, not two frequency rows.
    let pairs: HashSet<_> = patterns.iter().copied().filter(|s| s.chars().nth(2).is_none()).collect();
    patterns.retain(|s| !s.strip_suffix(['殿', '様', '君']).is_some_and(|stem| pairs.contains(stem)));
    // Local and shared evidence each have their own bounded shortlist.
    matcher(patterns, 2 * MAX_PATTERNS)
}

impl Lexicon {
    pub fn labels(&self, scenes: &[Scene]) -> Option<AhoCorasick> {
        let mut labels = HashMap::<&str, usize>::new();
        for para in scenes.iter().flat_map(|s| s.doc.paragraphs()) {
            let line = &para.text;
            let mut open = None;
            for (i, bracket) in line.match_indices(['《', '》', '【', '】']) {
                let c = bracket.chars().next().unwrap();
                if c == '《' || c == '【' {
                    open = Some((i + c.len_utf8(), if c == '《' { '》' } else { '】' }));
                } else if matches!(c, '》' | '】')
                    && let Some((start, close)) = open.take()
                    && close == c
                    && i - start <= 96
                    && labels.len() < 4096
                {
                    let label = &line[start..i];
                    if (2..=24).contains(&label.chars().count())
                        && label.chars().all(|x| x.is_alphanumeric() || x == '・')
                        && label.contains(|x| han(x) || katakana(x) || super::upper(x))
                    {
                        *labels.entry(label).or_default() += 1;
                    }
                }
            }
        }
        matcher(
            labels
                .into_iter()
                .filter_map(|(s, count)| {
                    (count >= 2 && !self.common.contains(s) && !self.reserved.contains(s)).then_some(s)
                })
                .collect(),
            MAX_PATTERNS,
        )
    }

    // Short scenes may contain just one use apiece. Collect evidence across
    // scenes only with a higher support threshold and multiple witnesses.
    pub fn shared_joins(&self, scenes: &[Scene], readings: &[Readings]) -> SharedJoins {
        if scenes.len() < 3 {
            return SharedJoins::default();
        }
        let shared = self.candidates(scenes, readings);
        let words = shared.iter().map(|s| s.to_string()).collect();
        SharedJoins { words, matcher: word_matcher(shared) }
    }

    pub fn learn_joins(&mut self, scene: &Scene, readings: &Readings, shared: &SharedJoins) {
        let mut local = self.candidates(std::slice::from_ref(scene), std::slice::from_ref(readings));
        local.retain(|s| !shared.words.contains(*s));
        self.joins = if local.is_empty() {
            shared.matcher.clone()
        } else {
            local.extend(shared.words.iter().map(String::as_str));
            word_matcher(local)
        };
    }

    fn candidates<'a>(&self, scenes: &'a [Scene], readings: &[Readings]) -> Vec<&'a str> {
        // Repeated ruby supplies word boundaries, not a name dictionary.
        // Still require independent grammatical evidence below.
        let mut marked = HashMap::<&str, usize>::new();
        for (scene, hints) in scenes.iter().zip(readings) {
            for word in hints.units(&scene.doc) {
                if marked.len() < MAX_CANDIDATES || marked.contains_key(word) {
                    *marked.entry(word).or_default() += 1;
                }
            }
        }
        marked.retain(|_, n| *n >= 2);
        let mut words = HashMap::<&str, Evidence>::new();
        let mut frequency = HashMap::<char, usize>::new();
        for (scene, line) in
            scenes.iter().enumerate().flat_map(|(i, s)| s.doc.paragraphs().iter().map(move |p| (i, &p.text)))
        {
            let mut kana = None;
            let mut sep = true;
            let mut run = 0;
            let mut first = 0;
            for (i, c) in line.char_indices() {
                if han(c) {
                    *frequency.entry(c).or_default() += 1;
                    if run == 0 {
                        first = i;
                    } else if run == 2
                        && title(&line[i..])
                        && marked.contains_key(&line[first..i])
                        && (words.len() < MAX_CANDIDATES || words.contains_key(&line[first..i]))
                    {
                        words.entry(&line[first..i]).or_default().observe(scene, 0, true);
                    }
                    run += 1;
                } else {
                    let bit = particle(c);
                    let honorific = matches!(c, 'ち' | 'さ' | 'く')
                        && ["ちゃん", "さん", "さま", "くん"].iter().any(|s| line[i..].starts_with(s));
                    if bit != 0 || honorific {
                        let start = if run == 3 || (run == 2 && marked.contains_key(&line[first..i])) {
                            Some(first)
                        } else {
                            kana.filter(|&start| (12..=24).contains(&(i - start)))
                        };
                        if let Some(start) = start
                            && (words.len() < MAX_CANDIDATES || words.contains_key(&line[start..i]))
                        {
                            words.entry(&line[start..i]).or_default().observe(scene, bit, honorific);
                        }
                    }
                    run = 0;
                }
                if !('ぁ'..='ゖ').contains(&c) {
                    kana = None;
                } else if sep {
                    kana = Some(i);
                }
                sep = !c.is_alphanumeric();
            }
        }
        let mut joins = Vec::new();
        for (word, e) in words {
            let varied = e.particles.count_ones() >= 3 && e.particles & 3 != 0 && e.particles & 28 != 0;
            let titled = e.honorifics >= 3 && e.particles.count_ones() >= 2;
            if e.count < 6
                || (scenes.len() > 1 && (e.count < 12 || e.scenes < 3))
                || !(varied || titled)
                || self.common.contains(word)
                || self.reserved.contains(word)
            {
                continue;
            }
            if word.chars().nth(2).is_none() {
                let head = word.chars().next().unwrap();
                let tail = &word[head.len_utf8()..];
                // A surname resembling a time needs titles in this very
                // document. Do not promote dates, amounts or pure numerals.
                if tail.starts_with(numeral)
                    || (numeral(head) && super::counter(tail) && !(tail == "時" && titled && scenes.len() == 1))
                {
                    continue;
                }
            } else if word.starts_with(han) {
                // Without ruby, avoid joining a common suffix such as 山 to any preceding noun.
                let last = word.chars().next_back().unwrap();
                if word.contains(numeral) || (e.count * 5 < frequency[&last] * 3 && !marked.contains_key(word)) {
                    continue;
                }
            } else if !kana_word(word) {
                continue;
            }
            let support = (word.chars().nth(2).is_some(), titled, e.count);
            joins.push((std::cmp::Reverse(support), word));
        }
        // A series can supply hundreds of ordinary two-kanji nouns.
        // Keep the longer terms, then the strongest pairs. Break ties by
        // spelling to keep the cutoff stable between scans.
        if joins.len() > MAX_PATTERNS {
            joins.select_nth_unstable(MAX_PATTERNS);
            joins.truncate(MAX_PATTERNS);
        }
        joins.into_iter().map(|(_, word)| word).collect()
    }

    pub(super) fn repair_boundaries(
        &self,
        part: Part<'_>,
        readings: &Readings,
        cuts: &mut [bool],
        graphemes: &[bool],
    ) -> Vec<usize> {
        let mut repaired = Vec::new();
        let Some(joins) = &self.joins else {
            return repaired;
        };
        let text = part.text;
        for m in joins.find_iter(text) {
            let (a, b) = (m.start(), m.end());
            if !graphemes[a] || !graphemes[b] {
                continue;
            }
            let (left, right) = (&text[..a], &text[b..]);
            let pair = text[a..b].chars().nth(2).is_none();
            let before_title = pair && title(right);
            if text[a..b].starts_with(han) {
                if !cuts[a] && left.ends_with(han) || right.starts_with(han) && !cuts[b] && !before_title {
                    continue;
                }
                if pair
                    && text[a..b].starts_with(numeral)
                    && text[a..b].ends_with('時')
                    && (readings.clock(part.paragraph, part.offset + a) || time_context(left, right))
                {
                    continue;
                }
            } else if !cuts[a]
                && !left.ends_with(|c| particle(c) != 0 || matches!(c, 'や' | 'た' | 'へ' | 'る' | 'い' | 'な' | 'て'))
                && !["から", "ながら", "れば", "それぞれ"].iter().any(|s| left.ends_with(s))
            {
                continue;
            }
            if !cuts[b]
                && !before_title
                && right.starts_with(char::is_alphanumeric)
                && !right.starts_with(|c| particle(c) != 0 || matches!(c, 'へ' | 'や'))
                && !["ちゃん", "さん", "くん", "たち", "から", "まで"].iter().any(|s| right.starts_with(s))
            {
                continue;
            }
            if pair && cuts[a + 1..b].contains(&true) {
                repaired.push(a);
            }
            cuts[a] = true;
            cuts[a + 1..b].fill(false);
            cuts[b] = true;
            // The と joining two names is not part of the adverb ちゃんと.
            for title in ["ちゃん", "さん", "くん"] {
                if right.strip_prefix(title).is_some_and(|s| s.starts_with(['と', 'や'])) {
                    let j = b + title.len();
                    let k = j + 'と'.len_utf8();
                    if graphemes[j] && graphemes[k] {
                        cuts[j] = true;
                        cuts[k] = true;
                    }
                }
            }
        }
        repaired
    }
}
