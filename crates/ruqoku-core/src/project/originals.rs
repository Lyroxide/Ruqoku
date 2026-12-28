use std::fs;
use std::io;
use std::path::Path;

use super::naming::{self, Names};
use crate::fsx::{self, Committer};
use crate::save_queue::WriteError;

pub(crate) const DIR: &str = ".ruqoku/originals";

pub(crate) fn keep(root: &Path, path: &Path, bytes: &[u8], c: &dyn Committer) -> Result<(), WriteError> {
    let dir = root.join(DIR);
    if fsx::redirected_in(root, &dir) {
        return Err(WriteError::Redirected);
    }
    fsx::create_dir_durable(&dir)?;
    let stem = naming::stem(&path.file_stem().unwrap_or_default().to_string_lossy(), "Text");
    let mut names = Names::default();
    loop {
        let copy = dir.join(names.file(&stem, ".txt", |_| false));
        match fs::symlink_metadata(&copy) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => match fsx::create_private_with(&copy, bytes, c) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                result => return result.map_err(WriteError::from),
            },
            Err(e) => return Err(e.into()),
            Ok(m)
                if m.is_file()
                    && m.len() == bytes.len() as u64
                    && fsx::read_capped(&copy, m.len()).is_ok_and(|kept| kept == bytes) =>
            {
                return Ok(());
            }
            Ok(_) => {}
        }
    }
}
