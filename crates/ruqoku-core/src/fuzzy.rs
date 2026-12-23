//! Fuzzy matching for quick open and the command palette.
//!
//! A candidate matches when the query's characters appear in it in order.
//! Matching folds case, full-width and half-width forms, and hiragana and
//! katakana. The score favours consecutive characters and matches at
//! the start of words, so the most likely candidate comes first.
//!
//! [`contains`] is the plainer test of the side panel's filter: the query
//! as one run of characters, folded the same way.

use crate::search::{fold_kana, fold_width, voiced};

fn folded(chars: impl Iterator<Item = char>) -> impl Iterator<Item = (char, usize)> {
    let mut chars = chars.enumerate().peekable();
    std::iter::from_fn(move || {
        let (i, c) = chars.next()?;
        let mut w = fold_width(c);
        if let Some(v) = chars.peek().and_then(|&(_, m)| voiced(w, m)) {
            w = v;
            chars.next();
        }
        let c = fold_kana(w);
        Some((c.to_lowercase().next().unwrap_or(c), i))
    })
}

fn fold_str(s: &str) -> Vec<char> {
    folded(s.chars()).map(|(c, _)| c).collect()
}

fn word_start(prev: Option<char>, c: char) -> bool {
    let Some(p) = prev else { return true };
    let class = |c: char| -> u8 {
        if c.is_alphanumeric() && c.is_ascii() {
            0
        } else if crate::text::is_kana(c) {
            1
        } else if c.is_alphanumeric() {
            2
        } else {
            3
        }
    };
    class(p) == 3 || (class(p) != class(c)) || (p.is_lowercase() && c.is_uppercase())
}

/// A match: its score (higher is better) and the matched characters'
/// indices in the candidate, for highlighting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub score: i32,
    pub positions: Vec<usize>,
}

/// Matches `query` against `candidate`. An empty query matches everything
/// with score 0. Spaces in the query are ignored.
pub fn score(query: &str, candidate: &str) -> Option<Match> {
    score_folded(&fold_query(query), candidate, &mut Scratch::default())
}

fn fold_query(query: &str) -> Vec<char> {
    folded(query.chars().filter(|c| !c.is_whitespace())).map(|(c, _)| c).collect()
}

#[derive(Default)]
struct Scratch {
    chars: Vec<char>,
    folded: Vec<(char, usize)>,
    hits: Vec<usize>,
}

fn score_folded(q: &[char], candidate: &str, scratch: &mut Scratch) -> Option<Match> {
    if q.is_empty() {
        return Some(Match { score: 0, positions: Vec::new() });
    }
    let Scratch { chars: cand, folded: letters, hits } = scratch;
    cand.clear();
    cand.extend(candidate.chars());
    if q.len() > cand.len() {
        return None;
    }
    letters.clear();
    letters.extend(folded(cand.iter().copied()));
    let mut best: Option<Match> = None;
    for start in (0..letters.len()).filter(|&i| letters[i].0 == q[0]) {
        hits.clear();
        hits.push(start);
        let mut j = start + 1;
        for &qc in &q[1..] {
            match (j..letters.len()).find(|&k| letters[k].0 == qc) {
                Some(k) => {
                    hits.push(k);
                    j = k + 1;
                }
                None => break,
            }
        }
        if hits.len() < q.len() {
            break;
        }
        let mut s = 0i32;
        for (n, &k) in hits.iter().enumerate() {
            s += 1;
            let p = letters[k].1;
            if word_start(p.checked_sub(1).map(|i| cand[i]), cand[p]) {
                s += 8;
            }
            if n > 0 && hits[n - 1] + 1 == k {
                s += 5;
            }
        }
        s -= (hits[0] as i32).min(10);
        s -= ((letters.len() - q.len()) as i32).min(20) / 4;
        if best.as_ref().is_none_or(|b| s > b.score) {
            let found = best.get_or_insert_with(|| Match { score: s, positions: Vec::with_capacity(q.len()) });
            found.score = s;
            found.positions.clear();
            let end = |k: usize| letters.get(k + 1).map_or(cand.len(), |f| f.1);
            found.positions.extend(hits.iter().flat_map(|&k| letters[k].1..end(k)));
        }
    }
    best
}

/// The indices of the candidates that match, best first; ties keep their order.
pub fn rank<T>(query: &str, items: &[T], text: impl Fn(&T) -> &str) -> Vec<(usize, Match)> {
    let q = fold_query(query);
    if q.is_empty() {
        return (0..items.len()).map(|i| (i, Match { score: 0, positions: Vec::new() })).collect();
    }
    let mut scratch = Scratch::default();
    let mut out: Vec<_> =
        items.iter().enumerate().filter_map(|(i, t)| score_folded(&q, text(t), &mut scratch).map(|m| (i, m))).collect();
    out.sort_unstable_by(|a, b| b.1.score.cmp(&a.1.score).then(a.0.cmp(&b.0)));
    out
}

/// Whether `candidate` holds `query` as one run of characters, folding as
/// [`score`] does. Spaces at either end of the query are ignored; an empty
/// query is in everything.
pub fn contains(query: &str, candidate: &str) -> bool {
    let q = fold_str(query.trim());
    q.is_empty() || fold_str(candidate).windows(q.len()).any(|w| w == q.as_slice())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_with_folding() {
        assert!(contains("二話", "第二話 出会い"));
        assert!(contains(" ＡＢ ", "xabx"));
        assert!(contains("ネコ", "ねこの章"));
        assert!(contains("ﾈｺ", "ねこ"));
        assert!(contains("だんす", "ﾀﾞﾝｽの夜"), "voicing marks join their kana");
        assert!(!contains("第話", "第二話"), "a run, not a subsequence");
        assert!(contains("", "何でも"));
        assert!(!contains("長い問い合わせ", "短い"));
    }

    #[test]
    fn subsequences_with_folding() {
        assert!(score("tsp", "Take snapshot").is_some());
        assert!(score("ｔｓ", "Take snapshot").is_some());
        assert!(score("ねこ", "ネコの章").is_some());
        assert!(score("ﾈｺ", "ねこの章").is_some());
        assert!(score("ﾀﾞﾝｽ", "ダンス").is_some());
        assert_eq!(score("だ", "ｱﾀﾞ").unwrap().positions, [1, 2], "a voicing mark lights up with its kana");
        assert!(score("xyz", "Take snapshot").is_none());
        assert_eq!(score("ts", "Take snapshot").unwrap().positions, [0, 5]);
    }

    #[test]
    fn word_starts_and_runs_rank_first() {
        let items = ["Toggle sidebar", "Take snapshot", "Split at caret"];
        let r = rank("ts", &items, |s| s);
        assert_eq!(items[r[0].0], "Take snapshot");
        let items = ["第十二話 再会", "第二話 出会い"];
        assert_eq!(items[rank("第二話", &items, |s| s)[0].0], "第二話 出会い");
        assert_eq!(rank("", &items, |s| s).len(), 2);
    }
}
