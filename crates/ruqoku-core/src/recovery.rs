//! Emergency recovery.
//!
//! When the UI thread panics, every text with changes still waiting in a
//! project's save queue is written to `.ruqoku/recovery/` in that project,
//! one file per text, named after the item and the text. On the next open,
//! the recovery files that differ from their documents are offered back.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::thread::ThreadId;

use crate::fsx;
use crate::import;
use crate::project::{ItemId, MANIFEST, Text, TextKind, originals, recovery_paths};
use crate::save_queue::SaveQueue;

/// The open projects whose unsaved texts a panic writes out.
#[derive(Clone, Default)]
pub struct Emergency {
    projects: Arc<Mutex<Vec<(PathBuf, Weak<SaveQueue>)>>>,
}

impl Emergency {
    /// Adds an open project; it drops out when its queue is gone.
    pub fn register(&self, root: &Path, queue: &Arc<SaveQueue>) {
        let mut p = self.projects.lock().unwrap_or_else(|e| e.into_inner());
        p.retain(|(_, q)| q.strong_count() > 0);
        p.push((root.to_path_buf(), Arc::downgrade(queue)));
    }

    /// Writes the unsaved texts of every open project. Returns how
    /// many files were written.
    pub fn write_all(&self) -> usize {
        let projects = match self.projects.try_lock() {
            Ok(p) => p.clone(),
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner().clone(),
            Err(std::sync::TryLockError::WouldBlock) => return 0,
        };
        let mut n = 0;
        for (root, q) in projects {
            if let Some(q) = q.upgrade() {
                n += write_unsaved(&root, &q.unsaved());
            }
        }
        n
    }

    /// Installs a panic hook that runs [`Self::write_all`] when the thread
    /// installing it panics, the UI thread, then the hook before it.
    /// Panics elsewhere are left to the hook before.
    pub fn install(&self, ui: ThreadId) {
        let me = self.clone();
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if std::thread::current().id() == ui {
                let n = me.write_all();
                tracing::error!(files = n, "the application stopped; unsaved text was written for recovery");
            }
            previous(info);
        }));
    }
}

pub fn recovery_dir(root: &Path) -> PathBuf {
    root.join(".ruqoku").join("recovery")
}

fn saved_paths(root: &Path) -> HashMap<PathBuf, (ItemId, TextKind)> {
    let manifest = root.join(MANIFEST);
    if !fsx::is_redirection(&manifest)
        && let Ok((bytes, _)) = fsx::read_with_meta(&manifest)
    {
        recovery_paths(root, &bytes)
    } else {
        HashMap::new()
    }
}

fn save(root: &Path, target: &Path, bytes: &[u8]) -> io::Result<()> {
    match fsx::read_with_meta(target) {
        Ok((previous, _)) if previous == bytes => return Ok(()),
        Ok((previous, _)) => originals::keep(root, target, &previous, &fsx::Real).map_err(io::Error::other)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return fsx::create_private_with(target, bytes, &fsx::Real),
        Err(e) => return Err(e),
    }
    fsx::write_private_with(target, bytes, &fsx::Real)
}

/// Writes the texts among `unsaved` to the project's recovery folder.
pub fn write_unsaved(root: &Path, unsaved: &[(PathBuf, Vec<u8>)]) -> usize {
    let dir = recovery_dir(root);
    if fsx::redirected_in(root, &dir) {
        return 0;
    }
    let manifest = root.join(MANIFEST);
    let mut paths = saved_paths(root);
    if let Some((_, bytes)) = unsaved.iter().find(|(path, _)| path == &manifest) {
        paths.extend(recovery_paths(root, bytes));
    }
    let mut n = 0;
    for (path, bytes) in unsaved {
        let Some((id, kind)) = paths.get(path) else { continue };
        let target = dir.join(format!("{id}.{}", kind.file_name()));
        if fsx::is_redirection(&target) {
            continue;
        }
        if fsx::create_dir_durable(&dir).and_then(|()| save(root, &target, bytes)).is_ok() {
            n += 1;
        }
    }
    n
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveredText {
    pub id: ItemId,
    pub kind: TextKind,
    pub(crate) file: PathBuf,
    pub(crate) path: PathBuf,
    pub(crate) disk_hash: Option<blake3::Hash>,
    pub text: String,
    /// A missing file is blank; an unreadable file cannot be compared.
    pub on_disk: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Resolution {
    Used(Text),
    Discarded,
    Changed,
    Busy,
}

/// Offer every differing text, even if another program saved a newer file.
/// Only an exact match is safe to discard. Keep unrecognised files too:
/// a new item's manifest entry may not have reached disk before the crash.
pub fn pending(root: &Path) -> Vec<RecoveredText> {
    let dir = recovery_dir(root);
    if fsx::redirected_in(root, &dir) {
        return Vec::new();
    }
    let Ok(rd) = fs::read_dir(&dir) else { return Vec::new() };
    let paths: HashMap<_, _> = saved_paths(root).into_iter().map(|(path, key)| (key, path)).collect();
    let mut out = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some((id, kind)) = parse_name(&name) else { continue };
        let file = e.path();
        if fsx::is_redirection(&file) {
            continue;
        }
        let Some(doc) = paths.get(&(id.clone(), kind)) else { continue };
        if fsx::redirected_in(root, doc) {
            continue;
        }
        let Ok((bytes, _)) = fsx::read_with_meta(&file) else { continue };
        let Ok(text) = String::from_utf8(bytes) else { continue };
        let (on_disk, disk_hash) = match fsx::read_with_meta(doc) {
            Ok((saved, _)) if saved == text.as_bytes() => {
                let _ = fsx::remove_durable(&file);
                continue;
            }
            Ok((saved, _)) => (Some(import::decode(&saved).0), Some(blake3::hash(&saved))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (Some(String::new()), None),
            Err(_) => (None, None),
        };
        out.push(RecoveredText { id, kind, file, path: doc.clone(), disk_hash, text, on_disk });
    }
    out.sort_by(|a, b| (a.id.as_str(), a.kind as u8).cmp(&(b.id.as_str(), b.kind as u8)));
    out
}

fn parse_name(name: &str) -> Option<(ItemId, TextKind)> {
    TextKind::ALL.into_iter().find_map(|kind| {
        let id = name.strip_suffix(kind.file_name())?.strip_suffix('.')?;
        Some((ItemId::parse(id)?, kind))
    })
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write fixtures directly")]
mod tests {
    use std::time::SystemTime;

    use super::*;
    use crate::i18n::Lang;
    use crate::project::{Project, Template, WritingMode};

    fn example(parent: &Path) -> (Project, ItemId) {
        let root = Project::create(parent, "Novel", Template::WebNovel, WritingMode::Vertical, Lang::En).unwrap();
        let p = Project::open_unlocked(&root, Lang::En).unwrap();
        let chapter = &p.children(&p.manifest().manuscript)[0];
        let episode = p.children(chapter)[0].clone();
        (p, episode)
    }

    #[test]
    fn unsaved_texts_come_back_once() {
        let d = tempfile::TempDir::new().unwrap();
        let (project, a) = example(d.path());
        let root = project.root();
        let body = project.text_path(&a);
        let notes = project.content_path(&a, TextKind::Notes);
        fs::create_dir_all(project.item_dir(&a)).unwrap();
        fs::write(&body, "old\n").unwrap();
        fs::File::options().write(true).open(&body).unwrap().set_modified(SystemTime::UNIX_EPOCH).unwrap();
        fs::write(&notes, "same\n").unwrap();
        let unsaved = vec![
            (body, b"new\n".to_vec()),
            (notes, b"same\n".to_vec()),
            (project.item_dir(&a).join("comments.toml"), b"x".to_vec()),
            (project.item_dir(&a).join("snapshots/x.txt"), b"x".to_vec()),
        ];
        assert_eq!(write_unsaved(root, &unsaved), 2);
        let p = pending(root);
        assert_eq!(p.len(), 1, "an unchanged text is not offered");
        assert_eq!((p[0].id.clone(), p[0].kind, p[0].text.as_str()), (a.clone(), TextKind::Body, "new\n"));
        assert_eq!(p[0].on_disk.as_deref(), Some("old\n"));
        assert_eq!(fs::read_dir(recovery_dir(root)).unwrap().count(), 1, "the stale file went");
        assert_eq!(project.resolve_recovery(&p[0], false).unwrap(), Resolution::Discarded);
        assert!(pending(root).is_empty());
    }

    #[test]
    fn differing_text_is_offered_even_if_the_document_is_as_new_or_newer() {
        let d = tempfile::TempDir::new().unwrap();
        let (project, a) = example(d.path());
        let (root, body) = (project.root(), project.text_path(&a));
        fs::write(&body, "保存した\n").unwrap();
        let saved = fs::metadata(&body).unwrap().modified().unwrap();
        let keep = |text: &str, at: SystemTime| {
            assert_eq!(write_unsaved(root, &[(body.clone(), text.as_bytes().to_vec())]), 1);
            let file = recovery_dir(root).join(format!("{a}.text.txt"));
            fs::File::options().write(true).open(&file).unwrap().set_modified(at).unwrap();
            file
        };
        let file = keep("まだ保存していない\n", saved);
        let offered = pending(root);
        assert_eq!(offered.len(), 1);
        assert_eq!(
            (offered[0].text.as_str(), offered[0].on_disk.as_deref().unwrap()),
            ("まだ保存していない\n", "保存した\n")
        );
        assert!(file.exists(), "it stays until the writer answers");

        let file = keep("保存した\n", saved);
        assert!(pending(root).is_empty(), "the same text is nothing to ask about");
        assert!(!file.exists());
        let previous = root.join(originals::DIR).join(format!("{a}.text.txt"));
        assert_eq!(fs::read_to_string(previous).unwrap(), "まだ保存していない\n");

        let file = keep("前のもの\n", saved - std::time::Duration::from_secs(1));
        let offered = pending(root);
        assert_eq!(offered.len(), 1);
        assert_eq!((offered[0].text.as_str(), offered[0].on_disk.as_deref().unwrap()), ("前のもの\n", "保存した\n"));
        assert!(file.exists(), "a later outside save says nothing about the recovered text");
    }

    #[test]
    fn damaged_recovery_files_stay_intact_instead_of_becoming_replacement_characters() {
        let d = tempfile::TempDir::new().unwrap();
        let (project, id) = example(d.path());
        let (root, body) = (project.root(), project.text_path(&id));
        assert_eq!(write_unsaved(root, &[(body.clone(), vec![0xff])]), 1);
        let file = recovery_dir(root).join(format!("{id}.text.txt"));
        assert!(pending(root).is_empty());
        assert_eq!(fs::read(&file).unwrap(), [0xff]);

        fs::write(root.join(originals::DIR), "not a directory").unwrap();
        assert_eq!(write_unsaved(root, &[(body, b"next".to_vec())]), 0);
        assert_eq!(fs::read(file).unwrap(), [0xff]);
    }

    #[cfg(unix)]
    #[test]
    fn a_document_that_cannot_be_read_costs_no_recovered_text() {
        let d = tempfile::TempDir::new().unwrap();
        let (project, a) = example(d.path());
        let (root, body) = (project.root(), project.text_path(&a));
        assert_eq!(write_unsaved(root, &[(body.clone(), "まだ保存していない\n".into())]), 1);
        fs::remove_file(&body).unwrap();
        fs::create_dir(&body).unwrap();
        let later = SystemTime::now() + std::time::Duration::from_secs(60);
        fs::File::open(&body).unwrap().set_modified(later).unwrap();
        let offered = pending(root);
        assert_eq!(offered.len(), 1);
        assert!(offered[0].on_disk.is_none());
        assert!(project.resolve_recovery(&offered[0], false).is_err());
        assert!(recovery_dir(root).join(format!("{a}.text.txt")).exists());
    }

    #[test]
    fn the_registry_writes_open_projects() {
        let d = tempfile::TempDir::new().unwrap();
        let (project, a) = example(d.path());
        let root = project.root();
        let slow = crate::save_queue::Timing {
            idle: std::time::Duration::from_secs(60),
            max: std::time::Duration::from_secs(60),
            retry: std::time::Duration::from_secs(60),
        };
        let q = Arc::new(SaveQueue::with(slow, Box::new(fsx::Real)));
        let e = Emergency::default();
        e.register(root, &q);
        q.text_changed(
            &project.text_path(&a),
            crate::save_queue::Folder::Existing,
            crate::notation::read_document("未保存"),
            vec![],
        );
        assert_eq!(e.write_all(), 1);
        assert!(recovery_dir(root).join(format!("{a}.text.txt")).exists());
        drop(q);
        assert_eq!(e.write_all(), 0, "a closed project drops out");
    }
}
