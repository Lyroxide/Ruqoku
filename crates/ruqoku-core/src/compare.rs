//! Two versions of a text side by side, paragraph against paragraph: the
//! recovered and the on-disk text (AS-10), or mine and theirs after a change
//! made outside Ruqoku (AS-12). From M4 the compare view of §9 builds on it.
//!
//! The paragraphs both versions share are matched (a longest common
//! subsequence, after the common start and end are set aside); what lies
//! between two matches is paired off row by row, so an edited paragraph
//! sits beside the paragraph it was. Aligning is a diff: it runs on the
//! background executor (AR-21).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

/// One row of the comparison: a paragraph of either side, by index, or of
/// one side only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub left: Option<usize>,
    pub right: Option<usize>,
    /// Both sides hold the same paragraph.
    pub same: bool,
}

/// Beyond this many cells the middle is paired by position instead of
/// matched, so that two unrelated long texts cannot take long or much memory.
const MATCH_CELLS: usize = 4_000_000;

/// Aligns the paragraphs of `left` and `right`.
pub fn align<S: AsRef<str>>(left: &[S], right: &[S]) -> Vec<Row> {
    let key = |s: &S| {
        let mut h = DefaultHasher::new();
        s.as_ref().hash(&mut h);
        h.finish()
    };
    let (a, b): (Vec<u64>, Vec<u64>) = (left.iter().map(key).collect(), right.iter().map(key).collect());
    let eq = |i: usize, j: usize| a[i] == b[j] && left[i].as_ref() == right[j].as_ref();
    let mut start = 0;
    while start < a.len() && start < b.len() && eq(start, start) {
        start += 1;
    }
    let mut end = 0;
    while end < a.len() - start && end < b.len() - start && eq(a.len() - 1 - end, b.len() - 1 - end) {
        end += 1;
    }
    let (am, bm) = (start..a.len() - end, start..b.len() - end);
    let mut rows: Vec<Row> = (0..start).map(|i| Row { left: Some(i), right: Some(i), same: true }).collect();
    let pairs = if am.len().saturating_mul(bm.len()) <= MATCH_CELLS {
        matches(am.clone(), bm.clone(), &eq)
    } else {
        Vec::new()
    };
    // Between two matches, the paragraphs of each side are paired off.
    let (mut i, mut j) = (am.start, bm.start);
    for (mi, mj) in pairs.into_iter().chain([(am.end, bm.end)]) {
        let n = (mi - i).max(mj - j);
        for k in 0..n {
            let l = (i + k < mi).then_some(i + k);
            let r = (j + k < mj).then_some(j + k);
            rows.push(Row { left: l, right: r, same: false });
        }
        if mi < am.end {
            rows.push(Row { left: Some(mi), right: Some(mj), same: true });
        }
        (i, j) = (mi + 1, mj + 1);
    }
    let (la, lb) = (a.len(), b.len());
    rows.extend((0..end).map(|k| Row { left: Some(la - end + k), right: Some(lb - end + k), same: true }));
    rows
}

/// The pairs of a longest common subsequence of the two ranges, in order.
fn matches(
    a: std::ops::Range<usize>,
    b: std::ops::Range<usize>,
    eq: &dyn Fn(usize, usize) -> bool,
) -> Vec<(usize, usize)> {
    let (n, m) = (a.len(), b.len());
    if n == 0 || m == 0 {
        return Vec::new();
    }
    // lcs[i][j]: the longest common subsequence of a[i..] and b[j..].
    let w = m + 1;
    let mut lcs = vec![0u32; (n + 1) * w];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i * w + j] = if eq(a.start + i, b.start + j) {
                lcs[(i + 1) * w + j + 1] + 1
            } else {
                lcs[(i + 1) * w + j].max(lcs[i * w + j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < n && j < m {
        if eq(a.start + i, b.start + j) {
            out.push((a.start + i, b.start + j));
            i += 1;
            j += 1;
        } else if lcs[(i + 1) * w + j] >= lcs[i * w + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows as text: `=` same, `~` paired but different, `<` left only, `>` right only.
    fn show(left: &[&str], right: &[&str]) -> Vec<String> {
        align(left, right)
            .into_iter()
            .map(|r| match (r.left, r.right) {
                (Some(l), Some(_)) if r.same => format!("= {}", left[l]),
                (Some(l), Some(r2)) => format!("~ {} | {}", left[l], right[r2]),
                (Some(l), None) => format!("< {}", left[l]),
                (None, Some(r2)) => format!("> {}", right[r2]),
                (None, None) => unreachable!(),
            })
            .collect()
    }

    #[test]
    fn identical_texts_are_all_same() {
        assert_eq!(show(&["一", "二"], &["一", "二"]), ["= 一", "= 二"]);
        assert!(align::<&str>(&[], &[]).is_empty());
    }

    /// An edited paragraph sits beside the one it was.
    #[test]
    fn an_edit_is_paired() {
        assert_eq!(show(&["一", "二", "三"], &["一", "弐", "三"]), ["= 一", "~ 二 | 弐", "= 三"]);
    }

    #[test]
    fn insertions_and_removals_are_one_sided() {
        assert_eq!(show(&["一", "三"], &["一", "二", "三"]), ["= 一", "> 二", "= 三"]);
        assert_eq!(show(&["一", "二", "三"], &["一", "三"]), ["= 一", "< 二", "= 三"]);
        assert_eq!(show(&[], &["一"]), ["> 一"]);
    }

    /// Paragraphs shared in the middle are matched, around changes on both sides.
    #[test]
    fn shared_paragraphs_in_the_middle_are_matched() {
        let left = ["a", "x", "b", "c", "y", "d"];
        let right = ["a", "b", "z", "c", "d", "w"];
        assert_eq!(show(&left, &right), ["= a", "< x", "= b", "> z", "= c", "< y", "= d", "> w"]);
    }

    /// Every paragraph of each side appears once, in order.
    #[test]
    fn every_paragraph_appears_once_in_order() {
        let left: Vec<String> = (0..40).map(|i| format!("{}", i % 7)).collect();
        let right: Vec<String> = (0..35).map(|i| format!("{}", (i * 3) % 5)).collect();
        let rows = align(&left, &right);
        let l: Vec<usize> = rows.iter().filter_map(|r| r.left).collect();
        let r: Vec<usize> = rows.iter().filter_map(|r| r.right).collect();
        assert_eq!(l, (0..40).collect::<Vec<_>>());
        assert_eq!(r, (0..35).collect::<Vec<_>>());
        for row in rows.iter().filter(|r| r.same) {
            assert_eq!(left[row.left.unwrap()], right[row.right.unwrap()]);
        }
    }
}
