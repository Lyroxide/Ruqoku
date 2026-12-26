//! Emergency recovery.
//!
//! When the UI thread panics, every text with changes still waiting in a
//! project's save queue is written to `.ruqoku/recovery/` in that project,
//! one file per text, named after the item and the text. On the next open,
//! the recovery files that differ from their documents are offered back.
//!
//! [`Emergency`] is owned by the application: it holds the open projects'
//! queues weakly, and the panic hook it installs captures it, so nothing
//! here is global state.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::thread::ThreadId;
use std::time::SystemTime;

use crate::fsx;
use crate::import;
use crate::project::{ItemId, MANIFEST, TextKind, recovery_paths};
use crate::save_queue::SaveQueue;

/// The open projects whose unsaved texts a panic writes out.
#[derive(Clone, Default)]
pub struct Emergency {
    projects: Arc<Mutex<Vec<(PathBuf, Weak<SaveQueue>)>>>,
}

impl Emergency {
    pub fn new() -> Emergency {
        Emergency::default()
    }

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

/// Writes the texts among `unsaved` to the project's recovery folder.
/// A pending index can name new documents or paths changed by a rename.
pub fn write_unsaved(root: &Path, unsaved: &[(PathBuf, Vec<u8>)]) -> usize {
    let dir = recovery_dir(root);
    if fsx::redirected_in(root, &dir) {
        return 0;
    }
    let manifest = root.join(MANIFEST);
    let mut paths = if !fsx::is_redirection(&manifest)
        && let Ok(bytes) = fs::read(&manifest)
    {
        recovery_paths(root, &bytes)
    } else {
        Default::default()
    };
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
        if fsx::create_dir_durable(&dir).and_then(|()| fsx::write_atomic(&target, bytes)).is_ok() {
            n += 1;
        }
    }
    n
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveredText {
    pub id: ItemId,
    pub kind: TextKind,
    pub file: PathBuf,
    pub text: String,
    /// What the document's file holds, to show beside it.
    pub on_disk: String,
}

/// The recovery files that hold something their documents may lack, sorted by
/// item. One that is the same as its document, or older than it, is stale and
/// is removed. One as old as its document is offered: neither is known to be
/// the later. Those of items not on disk stay, since they may be of new items
/// whose files never landed.
pub fn pending(root: &Path) -> Vec<RecoveredText> {
    let dir = recovery_dir(root);
    if fsx::redirected_in(root, &dir) {
        return Vec::new();
    }
    let Ok(rd) = fs::read_dir(&dir) else { return Vec::new() };
    let manifest = root.join(MANIFEST);
    let paths: std::collections::HashMap<_, _> = if !fsx::is_redirection(&manifest)
        && let Ok(bytes) = fs::read(&manifest)
    {
        recovery_paths(root, &bytes).into_iter().map(|(path, key)| (key, path)).collect()
    } else {
        return Vec::new();
    };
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
        let Ok(text) = fs::read(&file) else { continue };
        let saved = fs::read(doc);
        let unreadable = saved.as_ref().is_err_and(|e| e.kind() != io::ErrorKind::NotFound);
        let on_disk = saved.unwrap_or_default();
        let older = matches!((modified(&file), modified(doc)), (Some(kept), Some(saved)) if kept < saved);
        if !unreadable && (older || text == on_disk) {
            let _ = fsx::remove_durable(&file);
            continue;
        }
        let (text, on_disk) = (String::from_utf8_lossy(&text).into_owned(), import::decode(&on_disk).0);
        out.push(RecoveredText { id, kind, file, text, on_disk });
    }
    out.sort_by(|a, b| (a.id.as_str(), a.kind as u8).cmp(&(b.id.as_str(), b.kind as u8)));
    out
}

fn modified(p: &Path) -> Option<SystemTime> {
    fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn parse_name(name: &str) -> Option<(ItemId, TextKind)> {
    TextKind::ALL.into_iter().find_map(|kind| {
        let id = name.strip_suffix(kind.file_name())?.strip_suffix('.')?;
        Some((ItemId::parse(id)?, kind))
    })
}

pub fn discard(r: &RecoveredText) -> io::Result<()> {
    fsx::remove_durable(&r.file)
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write fixtures directly")]
mod tests {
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
        assert_eq!(p[0].on_disk, "old\n");
        assert_eq!(fs::read_dir(recovery_dir(root)).unwrap().count(), 1, "the stale file went");
        discard(&p[0]).unwrap();
        assert!(pending(root).is_empty());
    }

    #[test]
    fn a_text_as_old_as_its_document_is_offered_rather_than_lost() {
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
        assert_eq!((offered[0].text.as_str(), offered[0].on_disk.as_str()), ("まだ保存していない\n", "保存した\n"));
        assert!(file.exists(), "it stays until the writer answers");

        let file = keep("保存した\n", saved);
        assert!(pending(root).is_empty(), "the same text is nothing to ask about");
        assert!(!file.exists());

        let file = keep("前のもの\n", saved - std::time::Duration::from_secs(1));
        assert!(pending(root).is_empty(), "the document was saved after it");
        assert!(!file.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_document_that_cannot_be_read_costs_no_recovered_text() {
        let d = tempfile::TempDir::new().unwrap();
        let (project, a) = example(d.path());
        let (root, body) = (project.root(), project.text_path(&a));
        assert_eq!(write_unsaved(root, &[(body.clone(), "まだ保存していない\n".into())]), 1);
        // A folder in its place can be looked at but not read, and is newer.
        fs::remove_file(&body).unwrap();
        fs::create_dir(&body).unwrap();
        let later = SystemTime::now() + std::time::Duration::from_secs(60);
        fs::File::open(&body).unwrap().set_modified(later).unwrap();
        assert_eq!(pending(root).len(), 1);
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
        let e = Emergency::new();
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
