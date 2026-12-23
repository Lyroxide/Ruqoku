//! Memory-mapped read-only font files.

use std::fs::File;
use std::io;
use std::ops::Deref;
use std::path::Path;

use memmap2::{Mmap, MmapOptions};
use read_fonts::FontRef;
use read_fonts::types::Tag;

/// A font file's bytes, memory-mapped when the file is non-empty and the
/// filesystem supports mapping, or read into memory as a fallback.
pub enum MappedFile {
    Mapped(Mmap),
    Owned(Vec<u8>),
}

impl MappedFile {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        if len == 0 {
            return Ok(MappedFile::Owned(Vec::new()));
        }
        #[allow(
            unsafe_code,
            reason = "font files are memory-mapped rather than eagerly read whole into memory"
        )]
        // SAFETY: The file is opened read-only and is only accessed through `&[u8]`
        // for the lifetime of `MappedFile`. Font files in bundled, imported, and
        // system font directories are static binary assets.
        match unsafe { Mmap::map(&file) } {
            Ok(map) => Ok(MappedFile::Mapped(map)),
            Err(_) => std::fs::read(path).map(MappedFile::Owned),
        }
    }

    /// The font at `path` with `tables` in the place of its own, each no longer
    /// than the one there. Only the pages that differ from the file take up
    /// memory. It stays mapped, so this is for the fonts that come with the
    /// application, which nothing writes to while it runs. `None` when a table
    /// isn't there or doesn't fit.
    pub(super) fn with_tables(path: &Path, tables: &[(Tag, Vec<u8>)]) -> Option<Self> {
        let file = File::open(path).ok()?;
        #[allow(unsafe_code, reason = "the pages of a font that stay as they are in its file aren't copied")]
        // SAFETY: As in `open`. What is written goes to private copies of the
        // pages, never to the file.
        let Ok(mut map) = (unsafe { MmapOptions::new().map_copy(&file) }) else {
            let mut font = std::fs::read(path).ok()?;
            replace_tables(&mut font, tables)?;
            return Some(MappedFile::Owned(font));
        };
        replace_tables(&mut map, tables)?;
        Some(MappedFile::Mapped(map.make_read_only().ok()?))
    }
}

/// Writes `tables` over a font's own and sets its checksums right. On `None`
/// the font may be half changed.
fn replace_tables(font: &mut [u8], tables: &[(Tag, Vec<u8>)]) -> Option<()> {
    const HEADER: usize = 12;
    const RECORD: usize = 16;
    let records: Vec<(Tag, usize, usize)> = {
        let directory = FontRef::new(font).ok()?.table_directory;
        let records = directory.table_records().iter();
        records.map(|r| (r.tag(), r.offset() as usize, r.length() as usize)).collect()
    };
    let find = |tag: Tag| records.iter().position(|r| r.0 == tag);
    let mut grown = 0u32;
    for (tag, new) in tables {
        let i = find(*tag)?;
        let (_, at, len) = records[i];
        let room = at..at.checked_add(len.next_multiple_of(4))?;
        if new.len() > len || at % 4 != 0 || room.end > font.len() {
            return None;
        }
        let record = HEADER + i * RECORD;
        let record = record..record + RECORD;
        let before = checksum(&font[room.clone()]).wrapping_add(checksum(&font[record.clone()]));
        font[room.clone()].fill(0);
        font[at..at + new.len()].copy_from_slice(new);
        font[record.start + 4..record.start + 8].copy_from_slice(&checksum(new).to_be_bytes());
        font[record.start + 12..record.end].copy_from_slice(&(new.len() as u32).to_be_bytes());
        let after = checksum(&font[room]).wrapping_add(checksum(&font[record]));
        grown = grown.wrapping_add(after.wrapping_sub(before));
    }
    // What the whole file's sum lacks of a constant is kept in `head`.
    let lack = records[find(Tag::new(b"head"))?].1 + 8;
    let lack = font.get_mut(lack..lack + 4)?;
    let now = u32::from_be_bytes([lack[0], lack[1], lack[2], lack[3]]).wrapping_sub(grown);
    lack.copy_from_slice(&now.to_be_bytes());
    Some(())
}

fn checksum(table: &[u8]) -> u32 {
    let word = |w: &[u8]| w.iter().zip([24, 16, 8, 0]).fold(0, |sum, (&b, shift)| sum | u32::from(b) << shift);
    table.chunks(4).fold(0, |sum, w| sum.wrapping_add(word(w)))
}

impl Deref for MappedFile {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            MappedFile::Mapped(m) => m,
            MappedFile::Owned(v) => v,
        }
    }
}

impl AsRef<[u8]> for MappedFile {
    fn as_ref(&self) -> &[u8] {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_replaced_where_they_fit_and_the_sums_stay_right() {
        let dir = super::super::assets_dir().unwrap().join("fonts");
        for file in ["biz-udgothic/BIZUDGothic-Regular.ttf", "noto-serif-jp/NotoSerifJP-Regular.otf"] {
            let path = dir.join(file);
            let before = MappedFile::open(&path).unwrap();
            let (name, long) = (Tag::new(b"name"), before.len());
            let after = MappedFile::with_tables(&path, &[(name, b"new table".to_vec())]).unwrap();
            let (old, new) = (FontRef::new(&before).unwrap(), FontRef::new(&after).unwrap());
            assert_eq!(new.table_data(name).unwrap().as_bytes(), b"new table");
            assert_eq!(after.len(), long);
            for (a, b) in old.table_directory.table_records().iter().zip(new.table_directory.table_records()) {
                let (a_bytes, b_bytes) = (old.table_data(a.tag()).unwrap(), new.table_data(b.tag()).unwrap());
                assert_eq!(a.tag(), b.tag());
                match &a.tag().to_be_bytes() {
                    b"name" => assert_eq!(b.checksum(), checksum(b"new table")),
                    b"head" => assert_eq!(a_bytes.as_bytes()[12..], b_bytes.as_bytes()[12..]),
                    _ => assert_eq!((a.checksum(), a_bytes.as_bytes()), (b.checksum(), b_bytes.as_bytes())),
                }
            }
            assert_eq!(checksum(&after), checksum(&before), "{file}");
            assert!(MappedFile::with_tables(&path, &[(name, vec![0; long])]).is_none(), "too long");
            assert!(MappedFile::with_tables(&path, &[(Tag::new(b"none"), Vec::new())]).is_none(), "not there");
            assert_eq!(*MappedFile::open(&path).unwrap(), *before, "the file is as it was");
        }
    }
}
