use crate::{Ending, Hit, Part};
use unicode_segmentation::UnicodeSegmentation;

fn past_candidate(sentence: &str) -> bool {
    if let Some(stem) = sentence.strip_suffix("んだ") {
        // 行くんだ, そうなんだ and 見たんだ are explanatory, not
        // the nasal sound change in 読んだ or 飛んだ.
        return stem.ends_with(crate::text::han)
            || stem.ends_with(['よ', 'あ', 'か', 'と', 'え', 'こ', 'し', 'は', 'お']);
    }
    if let Some(stem) = sentence.strip_suffix("いだ") {
        return stem.ends_with([
            '泳', '急', '騒', '稼', '注', '脱', '防', '繋', '継', '漕', '潜', '凌', '仰', '嗅', '研', '塞', '担', '揺',
            '削', '紡', '薙', '跨', '剥',
        ]);
    }
    sentence.ends_with('た') && !["あなた", "かなた", "また", "あした"].iter().any(|s| sentence.ends_with(s))
}

#[derive(Default)]
pub(crate) struct Endings {
    stream: usize,
    literal: Vec<Hit>,
    last: String,
    past: Vec<Hit>,
    mixed: bool,
    min: usize,
    found: Vec<Ending>,
}

impl Endings {
    pub fn new(min: usize) -> Self {
        Self { min, ..Self::default() }
    }

    fn close_literal(&mut self) {
        if self.literal.len() >= self.min {
            self.found.push(Ending { ending: self.last.clone(), past: false, hits: std::mem::take(&mut self.literal) });
        }
        self.literal.clear();
    }

    fn close_past(&mut self) {
        // A plain run of た or だ is already in the literal results.
        if self.mixed && self.past.len() >= self.min {
            self.found.push(Ending { ending: "た・だ".into(), past: true, hits: std::mem::take(&mut self.past) });
        }
        self.mixed = false;
        self.past.clear();
    }

    pub fn finish(mut self, output: &mut Vec<Ending>) {
        self.close_literal();
        self.close_past();
        self.found.sort_by_key(|run| (run.hits[0].paragraph, run.hits[0].start));
        output.append(&mut self.found);
    }

    pub fn scan(&mut self, scene: usize, part: Part<'_>) -> usize {
        if self.stream != part.stream {
            self.close_literal();
            self.close_past();
            self.stream = part.stream;
        }
        if part.offset == 0 && !part.before_quote && crate::text::number_line(part.text) {
            self.close_literal();
            self.close_past();
            return 0;
        }
        let mut count = 0;
        let mut offset = 0;
        for (i, m) in part
            .text
            .match_indices(['。', '！', '？', '!', '?', '‼', '⁇', '⁈', '⁉'])
            .chain((!part.before_quote).then_some((part.text.len(), "")))
        {
            let sentence = part.text[offset..i]
                .trim_end_matches(|c: char| c.is_whitespace() || "』」）】〕〉》”\"…‥―─\u{2014}・～".contains(c));
            if sentence.contains(char::is_alphanumeric) {
                count += 1;
                let (last, sound) = sentence.grapheme_indices(true).next_back().unwrap();
                let hit = part.hit(scene, offset + last, offset + sentence.len());
                let changed = self.last != sound;
                if changed {
                    self.close_literal();
                    self.last.clear();
                    self.last.push_str(sound);
                }
                // Mixed past-tense runs are a conservative pattern, not a claim
                // that a copula like 雨だ or a sentence particle like のだ is past.
                if past_candidate(sentence) {
                    self.mixed |= changed && !self.past.is_empty();
                    self.past.push(hit);
                } else {
                    self.close_past();
                }
                if sound.starts_with(char::is_alphabetic) {
                    self.literal.push(hit);
                }
            }
            offset = i + m.len();
        }
        count
    }
}
