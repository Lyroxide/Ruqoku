//! Copies of text files that were not UTF-8, from before they were rewritten.

use std::fs;
use std::io;
use std::path::Path;

use super::naming::{self, Names};
use crate::fsx::{self, Committer};
use crate::save_queue::WriteError;

pub(crate) const DIR: &str = ".ruqoku/originals";

/// Keeps `bytes`, what the text file at `path` holds. A copy kept already, by
/// a write that then failed, is not made again.
pub(crate) fn keep(root: &Path, path: &Path, bytes: &[u8], c: &dyn Committer) -> Result<(), WriteError> {
    let dir = root.join(DIR);
    if fsx::redirected_in(root, &dir) {
        return Err(WriteError::Redirected);
    }
    fsx::create_dir_durable(&dir)?;
    let stem = naming::stem(&path.file_stem().unwrap_or_default().to_string_lossy(), "Text");
    let mut names = Names::default();
    let copy = loop {
        let copy = dir.join(names.file(&stem, ".txt", |_| false));
        match fs::symlink_metadata(&copy) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => break copy,
            Err(e) => return Err(e.into()),
            Ok(m) if m.is_file() && fs::read(&copy).is_ok_and(|kept| kept == bytes) => return Ok(()),
            Ok(_) => {}
        }
    };
    Ok(fsx::write_atomic_with(&copy, bytes, c)?)
}
