use std::fs::File;
use std::io;
use std::ops::Deref;
use std::path::Path;

use memmap2::{Mmap, MmapMut, MmapOptions};
use read_fonts::FontRef;
use read_fonts::types::Tag;

/// Only the application's bundled fonts may use file-backed storage.
pub enum MappedFile {
    Mapped(Mmap),
    Owned(Vec<u8>),
}

pub(super) struct BundledAsset(File);

impl BundledAsset {
    pub(super) fn open(path: &Path) -> Option<Self> {
        let root = super::assets_dir()?.join("fonts");
        let relative = path.strip_prefix(root).ok()?;
        let family = super::BUNDLED.iter().find(|f| relative.parent() == Some(Path::new(f.id)))?;
        if !family.files.iter().any(|(_, name)| relative.file_name() == Some(name.as_ref()))
            || path.parent()?.is_symlink()
            || path.is_symlink()
        {
            return None;
        }
        File::open(path).ok().map(Self)
    }

    fn private_pages(&self) -> Option<MmapMut> {
        #[allow(unsafe_code, reason = "the pages of a font that stay as they are in its file aren't copied")]
        // SAFETY: Only immutable files in the application's bundled font list
        // are mapped. Table edits go to private pages, never to the file.
        let pages = unsafe { MmapOptions::new().map_copy(&self.0) };
        pages.ok()
    }

    pub(super) fn original(&self) -> Option<MappedFile> {
        self.private_pages()?.make_read_only().ok().map(MappedFile::Mapped)
    }

    pub(super) fn renamed(&self, name: Vec<u8>) -> Option<MappedFile> {
        let mut map = self.private_pages()?;
        replace_tables(&mut map, &[(Tag::new(b"name"), name)])?;
        Some(MappedFile::Mapped(map.make_read_only().ok()?))
    }
}

impl MappedFile {
    /// A font installer can truncate a file in place during a scan. Even a
    /// read-only mapping would fault on the next access to a truncated page.
    pub fn open(path: &Path) -> io::Result<Self> {
        std::fs::read(path).map(Self::Owned)
    }

    pub(super) fn bundled_with_tables<const N: usize>(
        path: &Path,
        tables: impl FnOnce(&[u8]) -> Option<[(Tag, Vec<u8>); N]>,
    ) -> Option<Self> {
        let patch = |font: &mut [u8]| {
            let tables = tables(font)?;
            replace_tables(font, &tables)
        };
        let Some(mut map) = BundledAsset::open(path).and_then(|file| file.private_pages()) else {
            let mut font = std::fs::read(path).ok()?;
            patch(&mut font)?;
            return Some(MappedFile::Owned(font));
        };
        patch(&mut map)?;
        Some(MappedFile::Mapped(map.make_read_only().ok()?))
    }
}

fn replace_tables(font: &mut [u8], tables: &[(Tag, Vec<u8>)]) -> Option<()> {
    const HEADER: usize = 12;
    const RECORD: usize = 16;
    const CHECKSUM_ADJUSTMENT: usize = 8;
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
    let at = records[find(Tag::new(b"head"))?].1 + CHECKSUM_ADJUSTMENT;
    let checksum_adjustment = font.get_mut(at..at + 4)?;
    let old = u32::from_be_bytes(checksum_adjustment.try_into().ok()?);
    checksum_adjustment.copy_from_slice(&old.wrapping_sub(grown).to_be_bytes());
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

#[test]
fn external_font_bytes_survive_an_in_place_update() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("installed.ttf");
    std::fs::write(&path, b"original").unwrap();
    let captured = MappedFile::open(&path).unwrap();
    std::fs::write(path, b"updated").unwrap();
    assert_eq!(&*captured, b"original");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_of_a_bundled_font_outside_the_application_is_not_mapped() {
        let dir = tempfile::tempdir().unwrap();
        let relative = "biz-udgothic/BIZUDGothic-Regular.ttf";
        let path = dir.path().join(relative);
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        std::fs::copy(super::super::assets_dir().unwrap().join("fonts").join(relative), &path).unwrap();
        assert!(BundledAsset::open(&path).is_none());
        let font = super::super::with_typo_line_metrics(&path).unwrap();
        assert!(matches!(font, MappedFile::Owned(_)));
    }

    #[test]
    fn tables_are_replaced_where_they_fit_and_the_sums_stay_right() {
        let dir = super::super::assets_dir().unwrap().join("fonts");
        for file in ["biz-udgothic/BIZUDGothic-Regular.ttf", "noto-serif-jp/NotoSerifJP-Regular.otf"] {
            let path = dir.join(file);
            let before = MappedFile::open(&path).unwrap();
            let (name, long) = (Tag::new(b"name"), before.len());
            let after = MappedFile::bundled_with_tables(&path, |_| Some([(name, b"new table".to_vec())])).unwrap();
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
            assert!(MappedFile::bundled_with_tables(&path, |_| Some([(name, vec![0; long])])).is_none(), "too long");
            assert!(
                MappedFile::bundled_with_tables(&path, |_| Some([(Tag::new(b"none"), Vec::new())])).is_none(),
                "not there"
            );
            assert_eq!(*MappedFile::open(&path).unwrap(), *before, "the file is as it was");
        }
    }
}
