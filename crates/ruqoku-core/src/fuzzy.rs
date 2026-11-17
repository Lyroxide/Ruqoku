//! Fuzzy matching for quick open and the command palette (SH-11, SH-12).
//!
//! A candidate matches when the query's characters appear in it in order.
//! Matching folds case, full-width and half-width forms, and hiragana and
//! katakana (§8.2). The score favours consecutive characters and matches at
//! the start of words, so the most likely candidate comes first.
//!
//! [`contains`] is the plainer test of the tree's filter (TR-9): the query
//! as one run of characters, folded the same way.

use crate::search::{fold_kana, fold_width, voiced};

/// Characters as matching sees them, each with the index in `cs` of the
/// character it comes from. A half-width voicing mark joins the kana
/// before it, as in a search.
fn folded(cs: &[char]) -> Vec<(char, usize)> {
    let mut out = Vec::with_capacity(cs.len());
    let mut i = 0;
    while i < cs.len() {
        let w = fold_width(cs[i]);
        let (c, n) = match cs.get(i + 1).and_then(|&m| voiced(w, m)) {
            Some(v) => (v, 2),
            None => (w, 1),
        };
        let c = fold_kana(c);
        out.push((c.to_lowercase().next().unwrap_or(c), i));
        i += n;
    }
    out
}

/// A text as matching sees it.
fn fold_str(s: &str) -> Vec<char> {
    folded(&s.chars().collect::<Vec<_>>()).into_iter().map(|(c, _)| c).collect()
}

/// Where a word starts: after a space or punctuation, or where the script
/// changes between kanji, kana and Latin.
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
    let q = fold_str(&query.chars().filter(|c| !c.is_whitespace()).collect::<String>());
    if q.is_empty() {
        return Some(Match { score: 0, positions: Vec::new() });
    }
    let cand: Vec<char> = candidate.chars().collect();
    let folded = folded(&cand);
    // Greedy from each possible start of the first character; keep the best.
    // `hits` index `folded`.
    let mut best: Option<(i32, Vec<usize>)> = None;
    for start in (0..folded.len()).filter(|&i| folded[i].0 == q[0]) {
        let mut hits = vec![start];
        let mut j = start + 1;
        for &qc in &q[1..] {
            match (j..folded.len()).find(|&k| folded[k].0 == qc) {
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
            let p = folded[k].1;
            if word_start(p.checked_sub(1).map(|i| cand[i]), cand[p]) {
                s += 8;
            }
            if n > 0 && hits[n - 1] + 1 == k {
                s += 5;
            }
        }
        s -= (hits[0] as i32).min(10);
        s -= ((folded.len() - q.len()) as i32).min(20) / 4;
        if best.as_ref().is_none_or(|b| s > b.0) {
            best = Some((s, hits));
        }
    }
    // Back to the candidate's characters, a voicing mark with its kana.
    let end = |k: usize| folded.get(k + 1).map_or(cand.len(), |f| f.1);
    best.map(|(score, hits)| Match { score, positions: hits.iter().flat_map(|&k| folded[k].1..end(k)).collect() })
}

/// The indices of the candidates that match, best first; ties keep their order.
pub fn rank<T>(query: &str, items: &[T], text: impl Fn(&T) -> &str) -> Vec<(usize, Match)> {
    let mut out: Vec<(usize, Match)> =
        items.iter().enumerate().filter_map(|(i, t)| score(query, text(t)).map(|m| (i, m))).collect();
    out.sort_by(|a, b| b.1.score.cmp(&a.1.score).then(a.0.cmp(&b.0)));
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
