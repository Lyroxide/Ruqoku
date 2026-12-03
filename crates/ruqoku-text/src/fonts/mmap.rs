//! Memory-mapped read-only font files (FN-17).

use std::fs::File;
use std::io;
use std::ops::Deref;
use std::path::Path;

use memmap2::Mmap;

/// A font file's bytes, memory-mapped when the file is non-empty and the
/// filesystem supports mapping, or read into memory as a fallback.
pub(crate) enum MappedFile {
    Mapped(Mmap),
    Owned(Vec<u8>),
}

impl MappedFile {
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        if len == 0 {
            return Ok(MappedFile::Owned(Vec::new()));
        }
        #[allow(
            unsafe_code,
            reason = "FN-17 requires memory-mapping font files rather than eagerly reading whole files into memory"
        )]
        // SAFETY: The file is opened read-only and is only accessed through `&[u8]`
        // for the lifetime of `MappedFile`. Font files in bundled, imported, and
        // system font directories are static binary assets.
        match unsafe { Mmap::map(&file) } {
            Ok(map) => Ok(MappedFile::Mapped(map)),
            Err(_) => std::fs::read(path).map(MappedFile::Owned),
        }
    }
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
