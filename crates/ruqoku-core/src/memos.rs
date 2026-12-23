//! Memos stay in notes.txt. A plain pre-existing note is one memo, with
//! paragraphs intact. Only our own relative picture links are attachments.
//!
//! A memo that is out of the details lies on the page or is tucked into the
//! band. Which ones are, and where, belongs to the session, so it is kept in
//! `workspace.json` and never in the notes.
use serde::{Deserialize, Deserializer, Serialize};

use crate::project::{AssetName, ItemId, WritingMode};

pub const SEPARATOR: &str = "\n\n<!-- memo -->\n\n";
const LINK: &str = "\n![](../../memo-images/";

pub struct Memo<'a> {
    pub text: &'a str,
    pub images: Vec<AssetName>,
}

pub fn first_text(notes: &str) -> &str {
    let first = notes.split_once(SEPARATOR).map_or(notes, |(first, _)| first);
    parse(first).text
}

pub fn first_image(notes: &str) -> Option<AssetName> {
    notes.split(SEPARATOR).find_map(|part| parse(part).images.into_iter().next())
}

pub fn parse(mut part: &str) -> Memo<'_> {
    let mut images = Vec::new();
    while let Some((text, tail)) = part.rsplit_once(LINK) {
        let Some(name) = tail.strip_suffix(')').and_then(AssetName::parse) else { break };
        let Some((hash, ext)) = name.as_str().split_once('.') else { break };
        if hash.len() != 64
            || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            || !matches!(ext, "png" | "jpg" | "gif" | "webp" | "bmp" | "svg")
        {
            break;
        }
        images.push(name);
        part = text;
    }
    images.reverse();
    Memo { text: part, images }
}

pub fn encode(text: &str, images: &[AssetName]) -> String {
    let mut out = text.to_owned();
    for image in images {
        out.push_str(LINK);
        out.push_str(image.as_str());
        out.push(')');
    }
    out
}

/// One memo: the `index`th on `item`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MemoRef {
    pub item: ItemId,
    pub index: usize,
}

impl MemoRef {
    pub fn new(item: ItemId, index: usize) -> Self {
        MemoRef { item, index }
    }
}

/// A size the writer gave a slip: so many lines of the text across, and so
/// many pixels along them.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct OwnSize {
    pub lines: u32,
    pub along: f32,
}

/// Where a slip lies in one writing direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spot {
    /// Pixels from the side the book is bound on, and from the top of the
    /// page. Opening a panel at the far side leaves both as they are.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<(f32, f32)>,
    /// How long the columns of a slip in vertical writing are.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own: Option<OwnSize>,
    /// It stands on the foot of the text, and stays there when the window
    /// gets taller or shorter.
    pub foot: bool,
}

/// A memo taken out of the details. The list of them is in the order they
/// were last touched, which is also how they lie on each other.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutMemo {
    #[serde(flatten)]
    pub memo: MemoRef,
    #[serde(default)]
    pub tucked: bool,
    /// Tucked only because the page had no room for it. It comes back when
    /// there is some.
    #[serde(default)]
    pub waiting: bool,
    #[serde(default)]
    pub vertical: Spot,
    #[serde(default)]
    pub horizontal: Spot,
}

impl OutMemo {
    pub fn new(memo: MemoRef) -> Self {
        OutMemo { memo, tucked: false, waiting: false, vertical: Spot::default(), horizontal: Spot::default() }
    }

    pub fn spot(&self, mode: WritingMode) -> &Spot {
        match mode {
            WritingMode::Vertical => &self.vertical,
            WritingMode::Horizontal => &self.horizontal,
        }
    }

    pub fn spot_mut(&mut self, mode: WritingMode) -> &mut Spot {
        match mode {
            WritingMode::Vertical => &mut self.vertical,
            WritingMode::Horizontal => &mut self.horizontal,
        }
    }
}

/// Forgets a deleted memo, and gives those after it on the same item their
/// new numbers. Returns the entry it had and its place among the others.
pub fn forget(out: &mut Vec<OutMemo>, memo: &MemoRef) -> Option<(usize, OutMemo)> {
    let at = out.iter().position(|o| o.memo == *memo);
    let gone = at.map(|i| (i, out.remove(i)));
    for o in out.iter_mut().filter(|o| o.memo.item == memo.item && o.memo.index > memo.index) {
        o.memo.index -= 1;
    }
    gone
}

/// Makes room among the numbers for a memo put back, and puts back its entry
/// under the number it has now.
pub fn remember(out: &mut Vec<OutMemo>, memo: &MemoRef, entry: Option<(usize, OutMemo)>) {
    for o in out.iter_mut().filter(|o| o.memo.item == memo.item && o.memo.index >= memo.index) {
        o.memo.index += 1;
    }
    if let Some((at, entry)) = entry {
        out.insert(at.min(out.len()), OutMemo { memo: memo.clone(), ..entry });
    }
}

/// How many deleted memos can be brought back.
const KEPT: usize = 8;

/// A memo that was deleted and can be put back.
#[derive(Clone, Debug, PartialEq)]
pub struct Deleted {
    /// What it is known by, which no other deletion is.
    pub key: u64,
    /// Where it goes among the memos its item has now.
    pub memo: MemoRef,
    pub text: String,
    /// What [`forget`] returned for it.
    pub entry: Option<(usize, OutMemo)>,
    /// It was asked back and isn't there yet, so that these are its only
    /// words.
    pub wanted: bool,
}

/// The memos deleted last. Those of an item are in the order they had on it,
/// so that each goes back between the right ones, whichever goes back first.
#[derive(Debug, Default)]
pub struct Deletions {
    list: Vec<Deleted>,
    made: u64,
}

impl Deletions {
    /// Keeps a memo that was just taken off its item, and returns its key.
    pub fn add(&mut self, memo: MemoRef, text: String, entry: Option<(usize, OutMemo)>) -> u64 {
        let mut at = self.list.len();
        let after = |d: &Deleted| d.memo.item == memo.item && d.memo.index > memo.index;
        for (i, d) in self.list.iter_mut().enumerate().filter(|(_, d)| after(d)) {
            d.memo.index -= 1;
            at = at.min(i);
        }
        self.made += 1;
        self.list.insert(at, Deleted { key: self.made, memo, text, entry, wanted: false });
        if self.list.len() > KEPT
            && let Some(oldest) = self.list.iter().filter(|d| !d.wanted).map(|d| d.key).min()
        {
            self.list.retain(|d| d.key != oldest);
        }
        self.made
    }

    pub fn get(&self, key: u64) -> Option<&Deleted> {
        self.list.iter().find(|d| d.key == key)
    }

    /// Notes that a memo is to go back, and returns it. It is kept until it
    /// is there.
    pub fn want(&mut self, key: u64) -> Option<&Deleted> {
        let gone = self.list.iter_mut().find(|d| d.key == key)?;
        gone.wanted = true;
        Some(gone)
    }

    /// The memos that were asked back and aren't there yet.
    pub fn wanted(&self) -> impl Iterator<Item = &Deleted> {
        self.list.iter().filter(|d| d.wanted)
    }

    /// Lets go of a memo that is on its item again, as the `index`th.
    pub fn restored(&mut self, key: u64, index: usize) -> Option<Deleted> {
        let i = self.list.iter().position(|d| d.key == key)?;
        let mut back = self.list.remove(i);
        back.memo.index = index;
        for d in self.list[i..].iter_mut().filter(|d| d.memo.item == back.memo.item) {
            d.memo.index += 1;
        }
        Some(back)
    }
}

/// An entry this version can't read is dropped, and so is a second one for
/// the same memo.
pub(crate) fn read_out<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<OutMemo>, D::Error> {
    let serde_json::Value::Array(entries) = serde_json::Value::deserialize(d)? else { return Ok(Vec::new()) };
    let mut out: Vec<OutMemo> = Vec::with_capacity(entries.len());
    for entry in entries.into_iter().filter_map(|v| serde_json::from_value::<OutMemo>(v).ok()) {
        if out.iter().all(|o| o.memo != entry.memo) {
            out.push(entry);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_a_memo_renumbers_the_ones_after_it_and_putting_it_back_undoes_that() {
        let (a, b) = (ItemId::generate(), ItemId::generate());
        let out = |item: &ItemId, index| OutMemo::new(MemoRef::new(item.clone(), index));
        let mut list = vec![out(&a, 2), out(&a, 1), out(&b, 1), out(&a, 0)];
        let before = list.clone();
        let gone = forget(&mut list, &MemoRef::new(a.clone(), 1));
        assert_eq!(list, [out(&a, 1), out(&b, 1), out(&a, 0)]);
        remember(&mut list, &MemoRef::new(a.clone(), 1), gone);
        assert_eq!(list, before);

        // One that lies at home has no entry, but still has a number.
        assert_eq!(forget(&mut list, &MemoRef::new(b.clone(), 0)), None);
        assert_eq!(list[2].memo.index, 0);
        remember(&mut list, &MemoRef::new(b, 0), None);
        assert_eq!(list, before);
    }

    /// Deletes and brings back in every order, and compares with the memos
    /// that were never deleted.
    #[test]
    fn deleted_memos_go_back_between_the_right_ones_in_any_order() {
        let item = ItemId::generate();
        let orders = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
        for gone in orders {
            for back in orders {
                let all = ["A", "B", "C", "D"];
                let mut notes = all.to_vec();
                let mut out: Vec<OutMemo> = (0..4).map(|i| OutMemo::new(MemoRef::new(item.clone(), i))).collect();
                let mut deleted = Deletions::default();
                let mut keys = [0; 3];
                for which in gone {
                    let index = notes.iter().position(|n| *n == all[which]).unwrap();
                    let memo = MemoRef::new(item.clone(), index);
                    let entry = forget(&mut out, &memo);
                    keys[which] = deleted.add(memo, notes.remove(index).into(), entry);
                }
                assert_eq!((notes.as_slice(), out.len()), (["D"].as_slice(), 1));
                let mut there = vec!["D"];
                for which in back {
                    let index = deleted.get(keys[which]).unwrap().memo.index.min(notes.len());
                    let memo = deleted.restored(keys[which], index).unwrap();
                    assert_eq!(memo.text, all[which]);
                    notes.insert(index, all[which]);
                    remember(&mut out, &memo.memo, memo.entry);
                    there.push(all[which]);
                    there.sort();
                    assert_eq!(notes, there, "deleted {gone:?}, brought back {back:?}");
                    let mut numbers: Vec<usize> = out.iter().map(|o| o.memo.index).collect();
                    numbers.sort();
                    assert_eq!(numbers, (0..notes.len()).collect::<Vec<_>>());
                }
                assert_eq!(deleted.restored(keys[0], 0), None, "it comes back once");
            }
        }
    }

    #[test]
    fn only_the_memos_deleted_last_are_kept_and_each_item_has_its_own_order() {
        let (a, b) = (ItemId::generate(), ItemId::generate());
        let mut deleted = Deletions::default();
        let first = deleted.add(MemoRef::new(a.clone(), 3), "a".into(), None);
        let other = deleted.add(MemoRef::new(b, 0), "b".into(), None);
        assert_eq!(deleted.get(first).unwrap().memo.index, 3, "another item's memo changes nothing");
        deleted.restored(other, 0).unwrap();
        assert_eq!(deleted.get(first).unwrap().memo.index, 3);
        for _ in 0..KEPT {
            deleted.add(MemoRef::new(a.clone(), 0), String::new(), None);
        }
        assert_eq!(deleted.get(first), None);
        assert!(deleted.get(first + 2).is_some());
    }

    #[test]
    fn a_memo_asked_back_is_kept_until_it_is_there() {
        let item = ItemId::generate();
        let mut deleted = Deletions::default();
        let first = deleted.add(MemoRef::new(item.clone(), 0), "A".into(), None);
        assert_eq!(deleted.wanted().count(), 0);
        assert_eq!(deleted.want(first).map(|d| d.text.as_str()), Some("A"));
        for _ in 0..=KEPT {
            deleted.add(MemoRef::new(item.clone(), 0), String::new(), None);
        }
        assert_eq!(deleted.wanted().map(|d| d.key).collect::<Vec<_>>(), [first]);
        assert_eq!(deleted.get(first + 1), None, "the others make way");
        deleted.restored(first, 0).unwrap();
        assert_eq!(deleted.wanted().count(), 0);
        assert_eq!(deleted.want(first), None);
    }

    #[test]
    fn a_place_is_read_from_an_entry_that_lacks_the_rest() {
        #[derive(Deserialize)]
        struct Holder(#[serde(deserialize_with = "read_out")] Vec<OutMemo>);
        let id = ItemId::generate();
        let list = serde_json::json!([
            {"item": id, "index": 1, "vertical": {"at": [12.0, 34.0]}},
            {"item": id, "index": 1, "tucked": true},
            {"item": 7, "index": 0},
            "slip",
        ]);
        let Holder(out) = serde_json::from_value(list).unwrap();
        let mut one = OutMemo::new(MemoRef::new(id, 1));
        one.vertical.at = Some((12.0, 34.0));
        assert_eq!(out, [one]);
        let Holder(none) = serde_json::from_value(serde_json::json!({"old": true})).unwrap();
        assert!(none.is_empty());
    }

    #[test]
    fn paragraphs_and_attachments_round_trip_without_interpreting_other_links() {
        let text = "古いメモ\n\n![](../../memo-images/../not-a-picture)";
        let images = ["png", "jpg"].map(|ext| AssetName::parse(&format!("{}.{ext}", "a".repeat(64))).unwrap());
        let encoded = encode(text, &images);
        let memo = parse(&encoded);
        assert_eq!(memo.text, text);
        assert_eq!(memo.images, images);
        assert_eq!(first_image(&format!("bio{SEPARATOR}{encoded}")), Some(images[0].clone()));
        assert_eq!(first_image(text), None);
        assert_eq!(parse(text).text, text);
    }
}
