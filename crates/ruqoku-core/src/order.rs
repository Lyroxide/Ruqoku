//! Fractional order keys (PF-5, PF-19).
//!
//! A key is a non-empty string over `0-9A-Za-z`, compared in byte order, that
//! does not end in `0`; it is read as a base-62 fraction, so a key always
//! exists strictly between two different keys.

const DIGITS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const BASE: u32 = 62;
/// Keys longer than this trigger a rebalance (PF-19).
pub const MAX_KEY_LEN: usize = 32;

fn val(b: u8) -> u32 {
    match b {
        b'0'..=b'9' => (b - b'0') as u32,
        b'A'..=b'Z' => (b - b'A') as u32 + 10,
        b'a'..=b'z' => (b - b'a') as u32 + 36,
        _ => 0,
    }
}

pub fn is_valid(key: &str) -> bool {
    !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric()) && !key.ends_with('0')
}

/// Midpoint of fractions `a` (may be empty = 0) and `b` (`None` = 1).
fn midpoint(a: &[u8], b: Option<&[u8]>) -> Vec<u8> {
    if let Some(b) = b {
        // Common prefix, padding `a` with zeros.
        let mut n = 0;
        while n < b.len() && a.get(n).copied().unwrap_or(b'0') == b[n] {
            n += 1;
        }
        if n > 0 {
            let mut out = b[..n].to_vec();
            let rest_a = if a.len() > n { &a[n..] } else { &[][..] };
            out.extend(midpoint(rest_a, Some(&b[n..])));
            return out;
        }
    }
    let da = a.first().map(|&c| val(c)).unwrap_or(0);
    let db = b.map(|b| b.first().map(|&c| val(c)).unwrap_or(0)).unwrap_or(BASE);
    if db > da + 1 {
        let mid = (da + db) / 2;
        return vec![DIGITS[mid as usize]];
    }
    // Consecutive digits.
    if let Some(b) = b {
        if b.len() > 1 {
            return vec![b[0]];
        }
    }
    let mut out = vec![DIGITS[da as usize]];
    let rest = if a.len() > 1 { &a[1..] } else { &[][..] };
    out.extend(midpoint(rest, None));
    out
}

/// A key strictly between `a` and `b` (either may be absent). Returns `None`
/// when no key exists (equal or misordered neighbours, PF-13) or the key would
/// exceed [`MAX_KEY_LEN`] — the caller then rebalances.
pub fn between(a: Option<&str>, b: Option<&str>) -> Option<String> {
    if let (Some(a), Some(b)) = (a, b) {
        if a >= b {
            return None;
        }
    }
    let k = midpoint(a.unwrap_or("").as_bytes(), b.map(|s| s.as_bytes()));
    let k = String::from_utf8(k).ok()?;
    debug_assert!(is_valid(&k), "{k}");
    if k.len() > MAX_KEY_LEN {
        return None;
    }
    Some(k)
}

/// `n` fresh, evenly spaced keys in increasing order (PF-19).
pub fn spread(n: usize) -> Vec<String> {
    let mut len = 1;
    while (BASE as u128).pow(len as u32) <= (n as u128 + 1) {
        len += 1;
    }
    let total = (BASE as u128).pow(len as u32);
    (1..=n)
        .map(|i| {
            let mut v = i as u128 * total / (n as u128 + 1);
            let mut digits = vec![b'0'; len];
            for d in digits.iter_mut().rev() {
                *d = DIGITS[(v % BASE as u128) as usize];
                v /= BASE as u128;
            }
            while digits.last() == Some(&b'0') {
                digits.pop();
            }
            String::from_utf8(digits).unwrap()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic() {
        let k = between(None, None).unwrap();
        assert!(is_valid(&k));
        let a = between(Some(&k), None).unwrap();
        assert!(a > k);
        let b = between(None, Some(&k)).unwrap();
        assert!(b < k);
        let m = between(Some(&b), Some(&k)).unwrap();
        assert!(b < m && m < k);
        assert_eq!(between(Some("a"), Some("a")), None);
    }

    #[test]
    fn repeated_prepend_append_and_same_gap() {
        let mut keys = vec![between(None, None).unwrap()];
        for _ in 0..100 {
            let k = between(None, Some(&keys[0])).unwrap();
            assert!(is_valid(&k) && k < keys[0]);
            keys.insert(0, k);
        }
        for _ in 0..100 {
            let k = between(Some(keys.last().unwrap()), None).unwrap();
            assert!(is_valid(&k) && &k > keys.last().unwrap());
            keys.push(k);
        }
        // Same-gap insertion until the key would be too long.
        let (mut lo, hi) = (keys[10].clone(), keys[11].clone());
        let mut count = 0;
        while let Some(k) = between(Some(&lo), Some(&hi)) {
            assert!(lo < k && k < hi && is_valid(&k));
            lo = k;
            count += 1;
        }
        assert!(count > 30);
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(sorted, keys);
    }

    #[test]
    fn spread_is_sorted_and_valid() {
        for n in [1, 2, 61, 62, 63, 500, 5000] {
            let k = spread(n);
            assert_eq!(k.len(), n);
            assert!(k.iter().all(|k| is_valid(k)));
            assert!(k.windows(2).all(|w| w[0] < w[1]));
            assert!(between(None, Some(&k[0])).is_some());
        }
    }
}
