//! Fuzzy matching for quick open and the command palette (SH-11, SH-12).
//!
//! A candidate matches when the query's characters appear in it in order.
//! Matching folds case, full-width and half-width forms, and hiragana and
//! katakana (§8.2). The score favours consecutive characters and matches at
//! the start of words, so the most likely candidate comes first.

/// A character as matching sees it.
fn fold(c: char) -> char {
    let c = match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFF01 + 0x21).unwrap_or(c),
        '\u{3000}' => ' ',
        '\u{30A1}'..='\u{30F6}' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
        _ => c,
    };
    c.to_lowercase().next().unwrap_or(c)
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
    let q: Vec<char> = query.chars().filter(|c| !c.is_whitespace()).map(fold).collect();
    if q.is_empty() {
        return Some(Match { score: 0, positions: Vec::new() });
    }
    let cand: Vec<char> = candidate.chars().collect();
    let folded: Vec<char> = cand.iter().copied().map(fold).collect();
    // Greedy from each possible start of the first character; keep the best.
    let mut best: Option<Match> = None;
    for start in (0..folded.len()).filter(|&i| folded[i] == q[0]) {
        let mut positions = vec![start];
        let mut j = start + 1;
        for &qc in &q[1..] {
            match (j..folded.len()).find(|&k| folded[k] == qc) {
                Some(k) => {
                    positions.push(k);
                    j = k + 1;
                }
                None => break,
            }
        }
        if positions.len() < q.len() {
            break;
        }
        let mut s = 0i32;
        for (n, &p) in positions.iter().enumerate() {
            s += 1;
            if word_start(p.checked_sub(1).map(|i| cand[i]), cand[p]) {
                s += 8;
            }
            if n > 0 && positions[n - 1] + 1 == p {
                s += 5;
            }
        }
        s -= (positions[0] as i32).min(10);
        s -= ((cand.len() - q.len()) as i32).min(20) / 4;
        if best.as_ref().is_none_or(|b| s > b.score) {
            best = Some(Match { score: s, positions });
        }
    }
    best
}

/// The indices of the candidates that match, best first; ties keep their order.
pub fn rank<T>(query: &str, items: &[T], text: impl Fn(&T) -> &str) -> Vec<(usize, Match)> {
    let mut out: Vec<(usize, Match)> =
        items.iter().enumerate().filter_map(|(i, t)| score(query, text(t)).map(|m| (i, m))).collect();
    out.sort_by(|a, b| b.1.score.cmp(&a.1.score).then(a.0.cmp(&b.0)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subsequences_with_folding() {
        assert!(score("tsp", "Take snapshot").is_some());
        assert!(score("ｔｓ", "Take snapshot").is_some());
        assert!(score("ねこ", "ネコの章").is_some());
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
