use std::cell::OnceCell;
use std::ops::Range;
use std::sync::Arc;

use super::{hunks, seq, shares_a_fifth};
use crate::doc::{Document, Paragraph};

const MAX_WEIGHED_PAIRS: usize = 1 << 16;

const SKETCH_SIZE: usize = 64;

const MIX: u64 = 0x9E37_79B9_7F4A_7C15;

const PARAGRAPH_EDGE: u64 = MIX;

pub(super) fn pairs(old: &Document, new: &Document) -> Vec<(usize, usize)> {
    let sides = Sides { a: Side::new(old.paragraphs()), b: Side::new(new.paragraphs()) };
    fn anchor_key(p: &Arc<Paragraph>) -> Option<&str> {
        (!p.text.trim().is_empty()).then_some(p.text.as_str())
    }
    let anchors = seq::patience_anchors(sides.a.paras.iter().map(anchor_key), sides.b.paras.iter().map(anchor_key));
    let mut out = Vec::new();
    for stretch in seq::stretches_between(anchors, 0..old.len(), 0..new.len()) {
        sides.pair_between(stretch.a, stretch.b, &mut out);
        out.extend(stretch.anchor_after);
    }
    out
}

struct Side<'a> {
    paras: &'a [Arc<Paragraph>],
    sketches: Vec<OnceCell<MinHashSketch>>,
}

impl<'a> Side<'a> {
    fn new(paras: &'a [Arc<Paragraph>]) -> Side<'a> {
        Side { paras, sketches: paras.iter().map(|_| OnceCell::new()).collect() }
    }

    fn sketch(&self, i: usize) -> &MinHashSketch {
        self.sketches[i].get_or_init(|| MinHashSketch::of(&self.paras[i]))
    }

    fn min_hashes(&self, range: Range<usize>) -> impl Iterator<Item = Option<u64>> {
        range.map(|i| self.sketch(i).lowest_hashes.first().copied())
    }
}

struct Sides<'a> {
    a: Side<'a>,
    b: Side<'a>,
}

impl Sides<'_> {
    fn same(&self, i: usize, j: usize) -> bool {
        self.a.paras[i] == self.b.paras[j]
    }

    fn pair_weight(&self, i: usize, j: usize) -> usize {
        if self.a.paras[i].text == self.b.paras[j].text {
            self.a.sketch(i).distinct_bigrams
        } else {
            self.a.sketch(i).pair_weight(self.b.sketch(j))
        }
    }

    fn pair_between(&self, mut a: Range<usize>, mut b: Range<usize>, out: &mut Vec<(usize, usize)>) {
        while !a.is_empty() && !b.is_empty() && self.same(a.start, b.start) {
            out.push((a.start, b.start));
            (a.start, b.start) = (a.start + 1, b.start + 1);
        }
        let mut same_tail = Vec::new();
        while !a.is_empty() && !b.is_empty() && self.same(a.end - 1, b.end - 1) {
            (a.end, b.end) = (a.end - 1, b.end - 1);
            same_tail.push((a.end, b.end));
        }
        if a.len() * b.len() <= MAX_WEIGHED_PAIRS {
            self.pair_heaviest(a, b, out);
        } else {
            self.pair_around_min_hash_anchors(a, b, out);
        }
        out.extend(same_tail.into_iter().rev());
    }

    fn pair_around_min_hash_anchors(&self, a: Range<usize>, b: Range<usize>, out: &mut Vec<(usize, usize)>) {
        let anchors = seq::patience_anchors(self.a.min_hashes(a.clone()), self.b.min_hashes(b.clone()));
        let mut anchors: Vec<(usize, usize)> = anchors.into_iter().map(|(i, j)| (a.start + i, b.start + j)).collect();
        anchors.retain(|&(i, j)| self.pair_weight(i, j) > 0);
        for stretch in seq::stretches_between(anchors, a, b) {
            if stretch.a.len() * stretch.b.len() <= MAX_WEIGHED_PAIRS {
                self.pair_heaviest(stretch.a, stretch.b, out);
            } else {
                self.pair_only_same(stretch.a, stretch.b, out);
            }
            out.extend(stretch.anchor_after);
        }
    }

    fn pair_only_same(&self, a: Range<usize>, b: Range<usize>, out: &mut Vec<(usize, usize)>) {
        let mut runs = Vec::new();
        seq::myers_common(a, b, |i, j| self.same(i, j), &mut runs);
        out.extend(runs.iter().flat_map(|run| (0..run.len).map(|k| (run.a_start + k, run.b_start + k))));
    }

    fn pair_heaviest(&self, a: Range<usize>, b: Range<usize>, out: &mut Vec<(usize, usize)>) {
        let (n, m) = (a.len(), b.len());
        if n == 0 || m == 0 {
            return;
        }
        let mut weights = vec![0; n * m];
        let mut heaviest_from = vec![0; (n + 1) * (m + 1)];
        let at = |i: usize, j: usize| i * (m + 1) + j;
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                let weight = self.pair_weight(a.start + i, b.start + j);
                weights[i * m + j] = weight;
                let paired = if weight > 0 { heaviest_from[at(i + 1, j + 1)] + weight } else { 0 };
                heaviest_from[at(i, j)] = paired.max(heaviest_from[at(i + 1, j)]).max(heaviest_from[at(i, j + 1)]);
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n && j < m {
            let weight = weights[i * m + j];
            if weight > 0 && heaviest_from[at(i, j)] == heaviest_from[at(i + 1, j + 1)] + weight {
                out.push((a.start + i, b.start + j));
                (i, j) = (i + 1, j + 1);
            } else if heaviest_from[at(i, j)] == heaviest_from[at(i + 1, j)] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
}

struct MinHashSketch {
    lowest_hashes: Vec<u64>,
    distinct_bigrams: usize,
}

impl MinHashSketch {
    fn of(p: &Paragraph) -> MinHashSketch {
        let units = hunks::units(p);
        let mut before = PARAGRAPH_EDGE;
        let mut bigrams: Vec<u64> = units
            .iter()
            .map(|u| u.hash)
            .chain([PARAGRAPH_EDGE])
            .map(|hash| {
                let bigram = ordered_pair_hash(before, hash);
                before = hash;
                bigram
            })
            .collect();
        bigrams.sort_unstable();
        bigrams.dedup();
        let distinct_bigrams = bigrams.len();
        bigrams.truncate(SKETCH_SIZE);
        MinHashSketch { lowest_hashes: bigrams, distinct_bigrams }
    }

    fn pair_weight(&self, other: &MinHashSketch) -> usize {
        let (both, either) = self.overlap_among_lowest_of_either(other);
        if !shares_a_fifth(both, either) {
            return 0;
        }
        intersection_from_jaccard(both, either, self.distinct_bigrams + other.distinct_bigrams)
    }

    fn overlap_among_lowest_of_either(&self, other: &MinHashSketch) -> (usize, usize) {
        let (a, b) = (&self.lowest_hashes, &other.lowest_hashes);
        let (mut i, mut j, mut both) = (0, 0, 0);
        for _ in 0..SKETCH_SIZE.min(a.len() + b.len()) {
            match (a.get(i), b.get(j)) {
                (Some(x), Some(y)) if x == y => {
                    both += 1;
                    (i, j) = (i + 1, j + 1);
                }
                (Some(x), Some(y)) if x < y => i += 1,
                (Some(_), None) => i += 1,
                (None, None) => break,
                _ => j += 1,
            }
        }
        (both, i + j - both)
    }
}

fn ordered_pair_hash(first: u64, second: u64) -> u64 {
    first.wrapping_mul(MIX) ^ second
}

fn intersection_from_jaccard(both: usize, either: usize, sizes_summed: usize) -> usize {
    both * sizes_summed / (either + both)
}
