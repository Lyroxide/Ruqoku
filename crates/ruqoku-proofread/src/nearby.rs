use crate::{Hit, Part, Repeat, Settings, lexicon::Piece};
use std::collections::HashMap;

struct Last {
    start: u32,
    hit: Hit,
    burst: Option<usize>,
    style: bool,
}

struct Burst {
    first: u32,
    min_hits: usize,
    tiled: bool,
    repeat: Repeat,
}

impl Burst {
    fn is_continuous_echo(&self) -> bool {
        self.tiled
            && self
                .repeat
                .hits
                .windows(2)
                .all(|pair| pair[0].paragraph == pair[1].paragraph && pair[0].end == pair[1].start)
    }
}

fn tiled(fragment: &str, pieces: &[Piece]) -> bool {
    let start = pieces[0].start;
    for p in pieces.iter().skip(1).take(7) {
        let width = p.start - start;
        if width > fragment.len() / 2 {
            break;
        }
        if width > 0
            && fragment.len().is_multiple_of(width)
            && p.hidden.is_none()
            && fragment.as_bytes()[width..] == fragment.as_bytes()[..fragment.len() - width]
        {
            return true;
        }
    }
    false
}

fn covers(parent: &[Hit], child: &[Hit]) -> bool {
    let mut iter = parent.iter().peekable();
    child.iter().all(|h| {
        while iter.next_if(|p| (p.paragraph, p.end) <= (h.paragraph, h.start)).is_some() {}
        iter.peek()
            .is_some_and(|p| p.paragraph == h.paragraph && p.quoted == h.quoted && p.start <= h.start && h.end <= p.end)
    })
}

pub(crate) struct Nearby {
    window: u32,
    min: usize,
    sweep: u32,
    seen: [HashMap<String, Last>; 2],
    bursts: Vec<Burst>,
}

impl Nearby {
    pub fn new(settings: &Settings) -> Self {
        Self {
            window: settings.window,
            min: settings.min_repeats,
            sweep: 0,
            seen: Default::default(),
            bursts: Vec::new(),
        }
    }

    pub fn scan(&mut self, scene: usize, part: Part<'_>, pieces: &[Piece], base: u32, positions: &[u32]) {
        let voice = usize::from(part.quoted);
        for (i, first) in pieces.iter().enumerate() {
            if first.hidden.is_some() {
                continue;
            }
            let at = base + positions[first.start];
            if at.saturating_sub(self.sweep) > self.window {
                for seen in &mut self.seen {
                    seen.retain(|_, last| at - last.start <= self.window);
                }
                self.sweep = at;
            }
            let mut end = first.start;
            let mut content = 0;
            for piece in pieces[i..].iter().take(8) {
                if piece.start > end || matches!(piece.hidden, Some("name" | "ignored")) {
                    break;
                }
                content += usize::from(piece.hidden.is_none());
                end = piece.end;
                let len = positions[end] - positions[first.start];
                if len > 28 {
                    break;
                }
                let tail = &part.text[piece.start..end];
                if (len < 2 && !tail.starts_with(crate::text::han))
                    || (piece.hidden.is_some()
                        && !matches!(tail, "た" | "だ" | "て" | "ない" | "なかった" | "ず" | "ます" | "ました"))
                {
                    continue;
                }
                let fragment = &part.text[first.start..end];
                let style = first.style && end == first.end;
                let hit = part.hit(scene, first.start, end);
                if let Some(last) = self.seen[voice].get_mut(fragment) {
                    if last.hit.paragraph == hit.paragraph && last.hit.end > hit.start {
                        continue;
                    }
                    if at - last.start <= self.window {
                        let idx = *last.burst.get_or_insert_with(|| {
                            let index = self.bursts.len();
                            self.bursts.push(Burst {
                                first: last.start,
                                min_hits: if len == 1 { self.min.max(3) } else { self.min },
                                tiled: content > 1 && tiled(fragment, &pieces[i..]),
                                repeat: Repeat {
                                    text: fragment.to_owned(),
                                    distance: 0,
                                    phrase: false,
                                    style: last.style,
                                    hits: vec![last.hit],
                                },
                            });
                            index
                        });
                        let b = &mut self.bursts[idx];
                        b.repeat.distance = at - b.first + len;
                        b.repeat.phrase |= content >= 2 && len >= 4;
                        b.repeat.style &= style;
                        b.repeat.hits.push(hit);
                    } else {
                        last.burst = None;
                    }
                    last.start = at;
                    last.hit = hit;
                    last.style = style;
                } else {
                    self.seen[voice].insert(fragment.to_string(), Last { start: at, hit, burst: None, style });
                }
            }
        }
    }

    pub fn finish(mut self, out: &mut Vec<Repeat>) {
        self.bursts.retain(|b| b.repeat.hits.len() >= b.min_hits && !b.is_continuous_echo());
        self.bursts.sort_unstable_by_key(|b| std::cmp::Reverse(b.repeat.text.len()));
        let mut starts = HashMap::<(u32, u32), Vec<usize>>::new();
        for (i, b) in self.bursts.iter().enumerate() {
            let h = b.repeat.hits[0];
            starts.entry((h.paragraph, h.start)).or_default().push(i);
        }
        let mut hidden = vec![false; self.bursts.len()];
        for (i, b) in self.bursts.iter().enumerate() {
            if hidden[i] {
                continue;
            }
            let parent = &b.repeat;
            for (j, h) in parent.hits.iter().enumerate() {
                for (byte, _) in parent.text.char_indices() {
                    let Some(candidates) = starts.get(&(h.paragraph, h.start + byte as u32)) else {
                        continue;
                    };
                    for &k in candidates {
                        let child = &self.bursts[k].repeat;
                        if !hidden[k] && parent.text.len() > child.text.len() && covers(&parent.hits[j..], &child.hits)
                        {
                            hidden[k] = true;
                        }
                    }
                }
            }
        }
        out.extend(self.bursts.into_iter().zip(hidden).filter_map(|(b, hide)| (!hide).then_some(b.repeat)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inconsistent_splits_do_not_create_independent_repeats() {
        let burst = |text: &str, paragraphs: &[u32], start: u32| Burst {
            first: 0,
            min_hits: 2,
            tiled: false,
            repeat: Repeat {
                text: text.to_owned(),
                distance: 0,
                phrase: false,
                style: false,
                hits: paragraphs
                    .iter()
                    .map(|&paragraph| Hit { scene: 0, paragraph, start, end: start + text.len() as u32, quoted: false })
                    .collect(),
            },
        };
        let mut nearby = Nearby::new(&Settings::default());
        let mut echo = burst("どん", &[21, 21], 0);
        echo.repeat.hits[1].start += 6;
        echo.repeat.hits[1].end += 6;
        nearby.bursts = vec![
            burst("庄兵衞", &[1, 2, 3, 4, 5], 0),
            burst("庄兵", &[2, 4, 5], 0),
            burst("衞", &[1, 3, 4], 6),
            burst("老先生", &[10, 11, 12, 13], 0),
            burst("先生", &[10, 12, 14], 3),
            burst("どんどん", &[20, 21], 0),
            echo,
        ];
        let mut out = Vec::new();
        nearby.finish(&mut out);
        let words: Vec<_> = out.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(words.len(), 4);
        for w in ["庄兵衞", "老先生", "先生", "どんどん"] {
            assert!(words.contains(&w));
        }
    }
}
