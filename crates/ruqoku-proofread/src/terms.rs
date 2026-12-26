//! Recurring runs of script are a second view of the manuscript, not a claim
//! that every run is a word. In particular this can recover compounds the
//! short-unit segmenter split differently on different pages.
use crate::{Form, Hit, Part, Spelling, context::numeral, lexicon::Piece, text::han};
use std::collections::{HashMap, HashSet};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub(crate) struct Terms {
    items: HashMap<String, Occurrences>,
}

struct Occurrences {
    hits: Vec<Hit>,
    candidate: bool,
}

pub(crate) fn katakana(c: char) -> bool {
    matches!(c,'ァ'..='ヺ'|'\u{31f0}'..='\u{31ff}'|'ｦ'..='ﾝ')
}

pub(crate) fn upper(c: char) -> bool {
    c.is_ascii_uppercase() || ('Ａ'..='Ｚ').contains(&c)
}

pub(crate) fn acronym(text: &str, start: usize, end: usize) -> bool {
    let identifier =
        |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '＿' | '０'..='９' | 'ａ'..='ｚ' | 'Ａ'..='Ｚ');
    let word = &text[start..end];
    word.len() <= 36
        && (2..=12).contains(&word.chars().count())
        && word.chars().all(upper)
        && !text[..start].ends_with(identifier)
        && !text[end..].starts_with(identifier)
}

fn numbered_term(run: &str) -> bool {
    let tail = run.trim_start_matches(numeral);
    // 二十面相 and 六郎氏 are worth inspecting; 三時間 and 十二月十日 aren't.
    tail.graphemes(true).nth(1).is_some()
        && !tail.contains(numeral)
        && !matches!(
            tail,
            "時間"
                | "時間目"
                | "年生"
                | "度目"
                | "分間"
                | "秒間"
                | "年間"
                | "日間"
                | "週間"
                | "箇月"
                | "ヶ月"
                | "年代"
                | "世紀"
                | "年前"
                | "年後"
                | "日前"
                | "日後"
                | "日目"
                | "時頃"
                | "時半"
                | "分後"
                | "分前"
                | "時間後"
                | "時間前"
                | "週間後"
                | "週間前"
                | "丁目"
                | "番地"
                | "種類"
                | "人目"
                | "人分"
                | "回目"
        )
}

// A learned boundary can fall after an attached particle (探偵団って)
// or inside the inflection of an adjacent word (一軒置いて). Preserve
// a short noun ending in 二重廻しを, not just the kanji 二重廻.
fn term_end(text: &str, end: usize, last: &Piece) -> Option<usize> {
    if last.end <= end {
        return Some(end);
    }
    let tail = &text[end..last.end];
    if matches!(tail, "は" | "を" | "に" | "で" | "と" | "の" | "が" | "も" | "って" | "ら" | "たち" | "さん" | "くん")
    {
        return Some(end);
    }
    let next = &text[last.end..];
    (matches!(tail, "し" | "い" | "り" | "み" | "き" | "け")
        && (next.is_empty() || next.starts_with(|c: char| !c.is_alphanumeric() || "はをにでとのがもだ".contains(c))))
    .then_some(last.end)
}

fn kana_key(s: &str) -> String {
    // Compare observed alternatives only. Don't derive new strings for a
    // writer to adopt, or collapse the original surface counts.
    s.strip_suffix('ー')
        .unwrap_or(s)
        .replace("ヴァ", "バ")
        .replace("ヴィ", "ビ")
        .replace("ヴェ", "ベ")
        .replace("ヴォ", "ボ")
        .replace('ヴ', "ブ")
        .chars()
        .map(|c| match c {
            'ァ' => 'ア',
            'ィ' => 'イ',
            'ゥ' => 'ウ',
            'ェ' => 'エ',
            'ォ' => 'オ',
            other => other,
        })
        .collect()
}

impl Terms {
    fn add(&mut self, text: &str, hit: Hit, candidate: bool) {
        if let Some(entry) = self.items.get_mut(text) {
            entry.hits.push(hit);
            entry.candidate |= candidate;
        } else {
            self.items.insert(text.to_owned(), Occurrences { hits: vec![hit], candidate });
        }
    }

    // Repeated explicit labels can contain particles (e.g. 《星の欠片》).
    // Include unmarked uses too, without double-counting ordinary script runs.
    pub fn labelled(
        &mut self,
        scene: usize,
        part: Part<'_>,
        pieces: &[Piece],
        labels: &aho_corasick::AhoCorasick,
        explicit: bool,
    ) {
        for m in labels.find_iter(part.text) {
            let (a, b) = (m.start(), m.end());
            let i = pieces.partition_point(|p| p.end <= a);
            let Some(first) = pieces.get(i) else {
                continue;
            };
            let span = pieces[i..].iter().take_while(|p| p.start < b);
            if first.start != a
                || span.clone().any(|p| p.hidden == Some("name"))
                || span.last().is_none_or(|p| p.end != b)
            {
                continue;
            }
            let word = &part.text[a..b];
            // A ruby-supported pair may still be two tokens here (e.g.
            // a clock time). Keep ordinary unsplit words off the Terms list.
            let pair = !explicit && word.chars().nth(2).is_none();
            if pair && first.end != b {
                continue;
            }
            let candidate = !pair || first.repaired;
            let hit = part.hit(scene, a, b);
            if let Some(entry) = self.items.get_mut(word) {
                entry.candidate |= candidate;
                let key = |h: &Hit| (h.scene, h.paragraph, h.start);
                if let Err(j) = entry.hits.binary_search_by_key(&key(&hit), key) {
                    entry.hits.insert(j, hit);
                }
            } else {
                self.add(word, hit, candidate);
            }
        }
    }

    pub fn scan(&mut self, scene: usize, part: Part<'_>, pieces: &[Piece]) {
        let mut spans = part.text.grapheme_indices(true).peekable();
        let mut at = 0;
        while let Some((start, g)) = spans.next() {
            let first = g.chars().next().unwrap();
            if upper(first) {
                while at < pieces.len() && pieces[at].end <= start {
                    at += 1;
                }
                if let Some(p) = pieces.get(at)
                    && p.start == start
                    && p.hidden != Some("name")
                    && acronym(part.text, start, p.end)
                {
                    self.add(&part.text[start..p.end], part.hit(scene, start, p.end), true);
                }
                continue;
            }
            let kana = katakana(first);
            if !kana && !han(first) {
                continue;
            }
            let mut end = start + g.len();
            let mut length = 1;
            while let Some(&(i, next)) = spans.peek() {
                let c = next.chars().next().unwrap();
                let join = if kana {
                    katakana(c)
                        || c == 'ー'
                        || (matches!(c, '・' | '･') && part.text[i + next.len()..].starts_with(katakana))
                } else {
                    han(c)
                        || (matches!(c, 'ヶ' | 'ケ') && !numeral(first) && part.text[i + next.len()..].starts_with(han))
                };
                if !join {
                    break;
                }
                spans.next();
                end = i + next.len();
                length += 1;
            }
            if (kana && !(2..=28).contains(&length))
                || (!kana
                    && (!(2..=12).contains(&length) || (numeral(first) && !numbered_term(&part.text[start..end]))))
            {
                continue;
            }
            // Nicknames like 赤シャツ are neither pure kanji nor katakana.
            let mut prefix = start;
            if kana {
                let mut prior = part.text[..start].chars().rev().take_while(|&c| han(c) && !numeral(c));
                for c in prior.by_ref().take(2) {
                    prefix -= c.len_utf8();
                }
                if prior.next().is_some() {
                    prefix = start;
                }
            }
            while at < pieces.len() && pieces[at].end <= prefix {
                at += 1;
            }
            // Don't clip a leading numeral inside a whole word such as 一角.
            // A detached quantity, on the other hand, isn't a nickname.
            if prefix != start
                && let Some(piece) = pieces.get(at)
            {
                if piece.start < prefix {
                    prefix = if piece.end == start
                        && part.text[piece.start..start].chars().all(han)
                        && part.text[piece.start..start].chars().count() <= 3
                    {
                        piece.start
                    } else {
                        start
                    };
                } else if part.text[..prefix].ends_with(numeral) {
                    prefix = start;
                }
            }
            if prefix != start && !pieces[at..].iter().take_while(|p| p.start < end).any(|p| p.hidden == Some("name")) {
                self.add(&part.text[prefix..end], part.hit(scene, prefix, end), true);
            }
            if kana && length < 3 {
                continue;
            }
            while at < pieces.len() && pieces[at].end <= start {
                at += 1;
            }
            let mut tokens = pieces[at..].iter().take_while(|p| p.start < end);
            let Some(first) = tokens.next() else { continue };
            let mut last = first;
            let mut common = first.hidden == Some("common");
            let mut protected = first.hidden == Some("name");
            for p in tokens {
                last = p;
                common &= p.hidden == Some("common");
                protected |= p.hidden == Some("name");
            }
            if protected || (!kana && common) {
                continue;
            }
            // Two-kanji words are common. Surface them here only if the model
            // split at least one occurrence, and include *all* their uses.
            let split = first.start == start && first.end < end;
            let mut start = start;
            if !kana {
                let Some(full_end) = term_end(part.text, end, last) else {
                    continue;
                };
                end = full_end;
                if part.text[start..end].ends_with('様')
                    && part.text[..start].ends_with('お')
                    && at > 0
                    && pieces[at - 1].hidden != Some("name")
                    && pieces[at - 1].start == start - 'お'.len_utf8()
                {
                    start -= 'お'.len_utf8();
                    length += 1;
                }
            }
            self.add(&part.text[start..end], part.hit(scene, start, end), length >= 3 || split);
        }
    }

    pub fn finish(self, groups: &mut Vec<Spelling>) -> Vec<Form> {
        let covered = groups.iter().flat_map(|g| g.forms.iter().map(|f| f.text.as_str())).collect::<HashSet<_>>();
        let mut kata = HashMap::<String, Vec<Form>>::new();
        let mut terms = Vec::new();
        for (text, Occurrences { hits, candidate }) in self.items {
            if !candidate {
                continue;
            }
            if text.starts_with(katakana) && !covered.contains(text.as_str()) {
                let key = kana_key(&text);
                if key.chars().count() >= 4 {
                    kata.entry(key).or_default().push(Form { text: text.clone(), hits: hits.clone() });
                }
            }
            if hits.len() >= 3 {
                terms.push(Form { text, hits });
            }
        }
        for mut forms in kata.into_values().filter(|forms| (2..=6).contains(&forms.len())) {
            forms.sort_by(|a, b| a.text.cmp(&b.text));
            groups.push(Spelling { label: forms[0].text.clone(), source: "katakana", forms, uncertain: Vec::new() });
        }
        terms.sort_by(|a, b| b.hits.len().cmp(&a.hits.len()).then(a.text.cmp(&b.text)));
        terms
    }
}
