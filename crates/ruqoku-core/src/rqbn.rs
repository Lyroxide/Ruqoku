//! The number of a book, as a shop's book has its ISBN: RQBN, the Ruqoku Book
//! Number. It is the second in which the book was begun, so nobody has to hand
//! numbers out, it never changes, and every project has had one all along.
//!
//! `2-261220-76868-4` is the 2 that shops may use as they like, the day, the
//! second of that day, and the check digit. The code printed under it is made
//! as the one that carries a book's price in Japan: 0093 is Japanese fiction,
//! and a book's price here is its characters, so it goes up as it is written.

use std::fmt;
use std::ops::Range;
use std::path::Path;
use std::time::Duration;

use time::OffsetDateTime;

use crate::i18n::Lang;
use crate::project::{Manifest, OpenError, Project};
use crate::timestamp::Timestamp;

/// How many modules wide a code is, without the quiet edge around it.
pub const MODULES: usize = 95;

/// The left half's patterns with an odd number of dark modules, a bit to each
/// module, the leftmost first. The others are made from them.
const ODD: [u8; 10] = [
    0b0001101, 0b0011001, 0b0010011, 0b0111101, 0b0100011, 0b0110001, 0b0101111, 0b0111011, 0b0110111, 0b0001011,
];

/// Which of the six digits on the left are even. They say the first digit,
/// which has no bars of its own.
const EVEN: [[bool; 6]; 10] = {
    const O: bool = false;
    const E: bool = true;
    [
        [O, O, O, O, O, O],
        [O, O, E, O, E, E],
        [O, O, E, E, O, E],
        [O, O, E, E, E, O],
        [O, E, O, O, E, E],
        [O, E, E, O, O, E],
        [O, E, E, E, O, O],
        [O, E, O, E, O, E],
        [O, E, O, E, E, O],
        [O, E, E, O, E, O],
    ]
};

/// Thirteen digits, the last of which checks the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ean13([u8; 13]);

impl Ean13 {
    fn new(twelve: [u8; 12]) -> Ean13 {
        let sum: u32 = twelve.iter().enumerate().map(|(i, &d)| u32::from(d) * if i % 2 == 1 { 3 } else { 1 }).sum();
        let mut all = [0; 13];
        all[..12].copy_from_slice(&twelve);
        all[12] = ((10 - sum % 10) % 10) as u8;
        Ean13(all)
    }

    /// `n` as the last twelve digits before the check digit.
    fn of(mut n: u64) -> Ean13 {
        let mut twelve = [0; 12];
        for d in twelve.iter_mut().rev() {
            *d = (n % 10) as u8;
            n /= 10;
        }
        Ean13::new(twelve)
    }

    /// The code's modules from left to right, dark where it is `true`.
    pub fn modules(&self) -> [bool; MODULES] {
        let mut out = [false; MODULES];
        let mut at = 0;
        let mut put = |bits: u8, n: usize| {
            for i in (0..n).rev() {
                out[at] = (bits >> i) & 1 == 1;
                at += 1;
            }
        };
        let right = |d: u8| !ODD[usize::from(d)] & 0x7F;
        let even = |d: u8| right(d).reverse_bits() >> 1;
        put(0b101, 3);
        for (&d, is_even) in self.0[1..7].iter().zip(EVEN[usize::from(self.0[0])]) {
            put(if is_even { even(d) } else { ODD[usize::from(d)] }, 7);
        }
        put(0b01010, 5);
        for &d in &self.0[7..] {
            put(right(d), 7);
        }
        put(0b101, 3);
        out
    }

    /// The dark bars, each as the modules it covers.
    pub fn bars(&self) -> Vec<Range<usize>> {
        let modules = self.modules();
        let mut bars: Vec<Range<usize>> = Vec::new();
        for i in (0..MODULES).filter(|&i| modules[i]) {
            match bars.last_mut() {
                Some(b) if b.end == i => b.end += 1,
                _ => bars.push(i..i + 1),
            }
        }
        bars
    }
}

impl fmt::Display for Ean13 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|d| write!(f, "{d}"))
    }
}

/// A book's number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BookNumber {
    begun: OffsetDateTime,
    code: Ean13,
}

impl BookNumber {
    /// The number of a book begun at `created`, by the clock `created` was
    /// written with: a new book's says where it was begun, an older one's is in
    /// UTC. It never depends on the computer it is read on, so the same project
    /// has the same number everywhere.
    pub fn new(created: Timestamp) -> BookNumber {
        let begun = created.datetime();
        let (year, month, day) = begun.to_calendar_date();
        let day = year.rem_euclid(100) as u64 * 10_000 + u64::from(u8::from(month)) * 100 + u64::from(day);
        let (h, m, s) = begun.to_hms();
        let second = u64::from(h) * 3600 + u64::from(m) * 60 + u64::from(s);
        BookNumber { begun, code: Ean13::of((2_000_000 + day) * 100_000 + second) }
    }

    pub fn code(&self) -> Ean13 {
        self.code
    }

    /// When the book was begun, by the clock its number is read from.
    pub fn begun(&self) -> OffsetDateTime {
        self.begun
    }
}

impl fmt::Display for BookNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let d = self.code.to_string();
        write!(f, "{}-{}-{}-{}", &d[..1], &d[1..7], &d[7..12], &d[12..])
    }
}

/// The code under the number: 200, 93 for Japanese fiction, and the
/// characters written so far.
pub fn price_code(chars: usize) -> Ean13 {
    Ean13::of(20_093 * 10_000_000 + (chars as u64).min(9_999_999))
}

/// Dates a project just made back to `begun`, when its cover first showed the
/// number it is to have.
pub fn begin(root: &Path, begun: Timestamp, lang: Lang) -> Result<(), OpenError> {
    let mut project = Project::open_unlocked(root, lang)?;
    project.update_manifest(|m| m.created = Some(begun));
    let written = project.queue().flush(Duration::from_secs(5));
    written.map_err(|_| std::io::Error::other("the project's index was not written").into())
}

/// The identifier a published book carries, the same each time it is
/// published. It comes from the project's own id, since a reader takes two
/// books with one identifier for the same book, and two begun in the same
/// second have the same number.
pub fn identifier(m: &Manifest) -> String {
    let hash = blake3::hash(m.id.as_bytes());
    let mut id: [u8; 16] = std::array::from_fn(|i| hash.as_bytes()[i]);
    // A UUID of the kind whose maker decides what the bits mean.
    id[6] = (id[6] & 0x0F) | 0x80;
    id[8] = (id[8] & 0x3F) | 0x80;
    let hex: String = id.iter().map(|b| format!("{b:02x}")).collect();
    format!("urn:uuid:{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// The number on the book's cover as a published book gives it, beside its
/// identifier; none when the project doesn't say when it was begun.
pub fn published_number(m: &Manifest) -> Option<String> {
    m.created.map(|created| format!("urn:rqbn:{}", BookNumber::new(created)))
}

/// Both codes with their digits under them, black on white, with the quiet
/// edge a reader needs, as an SVG image.
pub fn svg(number: &BookNumber, chars: usize) -> String {
    let mut out = String::from(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 238 252\" width=\"476\" height=\"504\">\n\
         <rect width=\"238\" height=\"252\" fill=\"#fff\"/>\n",
    );
    for (code, top) in [(number.code(), 14), (price_code(chars), 134)] {
        let bars: String =
            code.bars().iter().map(|b| format!("M{} {top}h{w}v90h-{w}z", 24 + b.start * 2, w = b.len() * 2)).collect();
        out.push_str(&format!(
            "<path d=\"{bars}\"/>\n<text x=\"119\" y=\"{}\" font-family=\"sans-serif\" font-size=\"16\" \
             letter-spacing=\"3\" text-anchor=\"middle\">{code}</text>\n",
            top + 108
        ));
    }
    out.push_str("</svg>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Template, WritingMode};

    /// Reads a code back from its modules the way a scanner does.
    fn scan(modules: &[bool; MODULES]) -> Option<String> {
        const LEFT: [&str; 10] = [
            "0001101", "0011001", "0010011", "0111101", "0100011", //
            "0110001", "0101111", "0111011", "0110111", "0001011",
        ];
        const FIRST: [&str; 10] = [
            "LLLLLL", "LLGLGG", "LLGGLG", "LLGGGL", "LGLLGG", "LGGLLG", "LGGGLL", "LGLGLG", "LGLGGL", "LGGLGL",
        ];
        let s: String = modules.iter().map(|&m| if m { '1' } else { '0' }).collect();
        let flipped = |p: &str| p.chars().map(|c| if c == '1' { '0' } else { '1' }).collect::<String>();
        let even = |p: &str| flipped(p).chars().rev().collect::<String>();
        if &s[..3] != "101" || &s[45..50] != "01010" || &s[92..] != "101" {
            return None;
        }
        let (mut digits, mut parity) = (String::new(), String::new());
        for i in 0..6 {
            let p = &s[3 + i * 7..10 + i * 7];
            if let Some(d) = LEFT.iter().position(|l| *l == p) {
                digits.push_str(&d.to_string());
                parity.push('L');
            } else {
                digits.push_str(&LEFT.iter().position(|l| even(l) == p)?.to_string());
                parity.push('G');
            }
        }
        for i in 0..6 {
            let p = &s[50 + i * 7..57 + i * 7];
            digits.push_str(&LEFT.iter().position(|l| flipped(l) == p)?.to_string());
        }
        Some(format!("{}{digits}", FIRST.iter().position(|f| *f == parity)?))
    }

    fn number(at: &str) -> BookNumber {
        BookNumber::new(Timestamp::parse(at).unwrap())
    }

    #[test]
    fn a_book_is_numbered_by_the_second_it_was_begun_in() {
        let n = number("2026-12-20T21:21:08+09:00");
        assert_eq!(n.to_string(), "2-261220-76868-4");
        assert_eq!(n.code().to_string(), "2261220768684");
        assert_eq!(number("2027-01-05T00:00:07+08:00").to_string(), "2-270105-00007-8");
        // Kept in UTC, it is read in UTC on every computer.
        let utc = number("2026-12-20T12:21:08Z");
        assert_eq!(utc.to_string(), "2-261220-44468-7");
        assert!(utc.begun().offset().is_utc());
    }

    #[test]
    fn check_digits_are_those_of_known_codes() {
        // Two examples from the standard's textbooks, and a paperback's ISBN.
        for known in [4_006_381_333_931_u64, 5_901_234_123_457, 9_784_101_010_014] {
            assert_eq!(Ean13::of(known / 10).to_string(), known.to_string());
        }
        assert_eq!(price_code(0).to_string(), "2009300000008");
        assert_eq!(price_code(1783).to_string(), "2009300017839");
        assert_eq!(&price_code(123_456_789).to_string()[..12], "200939999999", "no more digits than there are");
    }

    #[test]
    fn a_reader_gets_the_digits_back() {
        for first in 0..10u64 {
            let code = Ean13::of(first * 100_000_000_000 + 12_345_678_909);
            assert_eq!(scan(&code.modules()), Some(code.to_string()));
        }
        let code = number("2026-12-20T21:21:08+09:00").code();
        let bars = code.bars();
        assert_eq!((bars.len(), bars[0].clone(), bars[29].clone()), (30, 0..1, 94..95));
        let mut painted = [false; MODULES];
        bars.into_iter().flatten().for_each(|i| painted[i] = true);
        assert_eq!(painted, code.modules());
    }

    #[test]
    fn the_saved_picture_holds_both_codes() {
        let svg = svg(&number("2026-12-20T21:21:08+09:00"), 1783);
        let doc = roxmltree::Document::parse(&svg).unwrap();
        let texts: Vec<_> = doc.descendants().filter(|n| n.has_tag_name("text")).filter_map(|n| n.text()).collect();
        assert_eq!(texts, ["2261220768684", "2009300017839"]);
        let bars = doc.descendants().find(|n| n.has_tag_name("path")).unwrap().attribute("d").unwrap();
        assert!(bars.starts_with("M24 14h2v90h-2z"), "{bars}");
        assert_eq!(bars.matches('M').count(), 30);
    }

    #[test]
    fn a_new_book_gets_the_number_its_cover_showed() {
        let dir = tempfile::tempdir().unwrap();
        let begun = Timestamp::parse("2026-12-20T12:21:08Z").unwrap();
        for template in [Template::WebNovel, Template::Sample] {
            let title = format!("{template:?}");
            let path = Project::create(dir.path(), &title, template, WritingMode::Vertical, Lang::Ja).unwrap();
            begin(&path, begun, Lang::Ja).unwrap();
            let project = Project::open_unlocked(&path, Lang::Ja).unwrap();
            assert_eq!((project.manifest().created, &*project.manifest().title), (Some(begun), &*title));
        }
    }

    #[test]
    fn a_published_book_keeps_its_identifier() {
        let dir = tempfile::tempdir().unwrap();
        let path = Project::create(dir.path(), "灯台", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
        let project = Project::open_unlocked(&path, Lang::Ja).unwrap();
        let mut m = project.manifest().clone();
        let id = identifier(&m);
        assert_eq!((id.len(), &id[..9], &id[23..24]), (45, "urn:uuid:", "8"));
        let number = published_number(&m);
        assert_eq!(number, Some(format!("urn:rqbn:{}", BookNumber::new(m.created.unwrap()))));
        m.title = "灯台守".into();
        assert_eq!((identifier(&m), published_number(&m)), (id.clone(), number.clone()), "a new title makes no new book");
        let mut twin = m.clone();
        twin.id = "another".into();
        assert_eq!(published_number(&twin), number, "it was begun in the same second");
        assert_ne!(identifier(&twin), id, "but it is another book");
        m.created = None;
        assert_eq!((identifier(&m), published_number(&m)), (id, None));
    }
}
