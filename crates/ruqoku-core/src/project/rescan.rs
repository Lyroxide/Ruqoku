use super::discovery::Disk;
use super::*;
use crate::save_queue::Found;
use crate::watch::Batch;

pub struct Scanner {
    root: PathBuf,
    files: Arc<storage::Files>,
    bodies: HashSet<ItemId>,
    seen: Fingerprints,
    epoch: u64,
    lang: Lang,
}

pub struct Scan {
    epoch: u64,
    manifest: Option<(Found, Option<storage::Index>)>,
    disk: Option<Disk>,
    texts: Vec<Reload>,
    comments: Vec<CommentsReload>,
    damaged_comments: Vec<PathBuf>,
}

/// A text that changed on disk with no write of Ruqoku's pending: an open
/// document reloads it. It counts as read once taken with
/// [`Project::take_reload`]; one left untaken is still someone else's
/// version, and a write over it is held as a conflict.
#[derive(Debug)]
pub struct Reload {
    pub id: ItemId,
    pub kind: TextKind,
    pub text: Text,
    /// The body is not valid UTF-8 and opens read-only.
    pub invalid_utf8: bool,
    found: Found,
}

/// Revision notes (`comments.toml`) that changed on disk outside Ruqoku.
#[derive(Debug)]
pub struct CommentsReload {
    pub id: ItemId,
    pub comments: Vec<Comment>,
    found: Found,
}

#[derive(Debug, Default)]
pub struct Rescan {
    /// Items or project settings changed: the tree is shown afresh.
    pub tree: bool,
    /// An index write or move overtook this scan. Scan the whole tree again
    /// once the queue has settled; there may be no further watcher event.
    pub retry: bool,
    /// Items no longer in the index or whose file or folder is gone.
    pub removed: Vec<ItemId>,
    pub texts: Vec<Reload>,
    pub comments: Vec<CommentsReload>,
    /// Keep the last readable notes in memory and refresh their warning.
    pub comments_damaged: bool,
}

impl Project {
    pub fn scanner(&self) -> Scanner {
        let seen = self.queue.fingerprints().clone();
        Scanner {
            root: self.root.clone(),
            files: storage::scan_files(&self.files, &self.missing),
            bodies: self.items().filter(|it| it.kind.has_text()).map(|it| it.id.clone()).collect(),
            epoch: seen.epoch(),
            seen,
            lang: self.lang,
        }
    }

    pub fn apply_scan(&mut self, scan: Scan) -> Rescan {
        let seen = self.queue.fingerprints().clone();
        let busy = |path: &Path| self.queue.is_pending(path) || seen.noted_since(path, scan.epoch);
        let current_or_look_again = |found: &Found| {
            let busy = busy(&found.path);
            if busy && !self.queue.is_pending(&found.path) {
                seen.look_again(found);
            }
            !busy
        };
        let mut out = Rescan::default();
        let take_tree = !busy(&self.root.join(MANIFEST));
        out.retry = !take_tree && (scan.disk.is_some() || scan.manifest.is_some());
        // Reconciliation transfers fingerprints to the new paths. Check
        // for newer saves before doing so, not against our own transfer.
        let texts: Vec<_> = scan.texts.into_iter().filter(|r| current_or_look_again(&r.found)).collect();
        let comments: Vec<_> = scan.comments.into_iter().filter(|r| current_or_look_again(&r.found)).collect();
        for path in scan.damaged_comments {
            if !busy(&path) && !seen.unconfirmed(&path) {
                seen.invalidate(&path);
                out.comments_damaged = true;
            }
        }
        if take_tree && let Some((f, index)) = scan.manifest {
            let Some(index) = index else {
                tracing::warn!("cannot reload the changed project index");
                texts.iter().map(|r| &r.found).chain(comments.iter().map(|r| &r.found)).for_each(|f| seen.look_again(f));
                return out;
            };
            seen.take(&f);
            out.removed.extend(self.items.keys().filter(|id| !index.items.contains_key(*id)).cloned());
            self.manifest = index.manifest;
            self.collections.reload(index.collections);
            self.items = index.items;
            self.files = index.files;
            self.missing = index.missing;
            self.next_item = self.next_item.max(index.next_item);
            self.recovered = None;
            self.repair_structure();
            self.rebuild_children();
            self.fill_missing_paths();
            self.publish_files();
            self.revision += 1;
            out.tree = true;
        }
        if take_tree && let Some(disk) = scan.disk {
            self.reconcile(disk, &mut out);
        }
        out.texts = texts
            .into_iter()
            .filter(|r| {
                self.items.contains_key(&r.id)
                    && self.content_path(&r.id, r.kind) == r.found.path
                    && (r.kind != TextKind::Body || r.found.bytes.is_some() || self.files[&r.id].directory)
            })
            .collect();
        out.comments = comments.into_iter().filter(|r| self.items.contains_key(&r.id)).collect();
        out
    }

    /// Takes a reloaded text as read: the next write goes over it.
    pub fn take_reload(&self, r: &Reload) {
        self.queue.fingerprints().take(&r.found);
    }

    /// Takes reloaded revision notes as read: the next write goes over them.
    pub fn take_comments_reload(&self, r: &CommentsReload) {
        self.queue.fingerprints().take(&r.found);
    }

    pub(super) fn repaired(&mut self, r: Repair) {
        if !self.repairs.contains(&r) {
            self.repairs.push(r);
        }
    }

    pub fn has_unsaved_repairs(&self) -> bool {
        self.items.values().any(|i| i.memory_only)
    }

    pub fn save_repairs(&mut self) -> usize {
        let mut touched = commands::Touched::default();
        for it in self.items.values().filter(|i| i.memory_only) {
            let before = Item::from_document(it.id.clone(), it.toml.clone()).ok();
            touched.items.push((it.id.clone(), before));
        }
        let count = touched.items.len();
        if count > 0 {
            let mut op = Operation::journaled(&self.root, "save_repairs");
            for (id, _) in &touched.items {
                if let Some(loc) = self.files.get(id)
                    && loc.directory
                {
                    op.make_dir(loc.path.clone());
                }
            }
            self.write_changed(op, &touched, &[]);
        }
        count
    }
}

impl Reload {
    fn new(id: ItemId, kind: TextKind, found: Found) -> Reload {
        let bytes = found.bytes.as_deref().unwrap_or_default();
        let (text, invalid_utf8) = match kind {
            TextKind::Body => {
                let b = super::BodyData::from_file(bytes.to_vec()).parse();
                (Text::Body(b.doc), b.invalid_utf8)
            }
            _ => (Text::Plain(import::decode(bytes).0), false),
        };
        Reload { id, kind, text, invalid_utf8, found }
    }
}

impl Scanner {
    pub fn scan(self, batch: &Batch) -> Scan {
        let all = batch.everything || batch.paths.contains(&self.root);
        let changed = |path: &Path| {
            if fsx::redirected_in(&self.root, path) {
                return Ok(None);
            }
            if batch.paths.contains(path) { self.seen.peek(path) } else { self.seen.peek_quickly(path) }
        };
        let peek = |path: &Path| {
            changed(path).unwrap_or_else(|e| {
                tracing::warn!(error = %e, "cannot read a changed file");
                None
            })
        };
        let global = self.root.join(MANIFEST);
        let manifest = (all || batch.paths.contains(&global)).then(|| peek(&global)).flatten().map(|found| {
            let index = found.bytes.as_deref().and_then(|b| storage::parse(&self.root, b, self.lang).ok());
            (found, index)
        });
        let indexed =
            manifest.as_ref().and_then(|(_, new)| new.as_ref()).map(|i| storage::scan_files(&i.files, &i.missing));
        let files = indexed.as_deref().unwrap_or(&self.files);
        let mut texts = Vec::new();
        let mut comments = Vec::new();
        let mut damaged_comments = Vec::new();
        let mut unknown: HashSet<_> =
            batch.paths.iter().filter(|p| **p != global && !p.starts_with(self.root.join(".ruqoku"))).collect();
        let wanted = |p: &Path| batch.paths.contains(p) || (all && self.seen.is_tracked(p));
        for (id, loc) in files {
            let dir = self.root.join(storage::ATTACHMENTS).join(id);
            for kind in TextKind::ALL {
                let path = if kind == TextKind::Body {
                    if !self.bodies.contains(id) {
                        continue;
                    }
                    loc.primary()
                } else {
                    dir.join(kind.file_name())
                };
                if !wanted(&path) {
                    continue;
                }
                if path.is_file() {
                    unknown.remove(&path);
                }
                if let Some(found) = peek(&path) {
                    texts.push(Reload::new(id.clone(), kind, found));
                }
            }
            let path = dir.join(COMMENTS_FILE);
            if wanted(&path) {
                match changed(&path) {
                    Ok(None) => {}
                    Ok(Some(found)) => match comments::from_bytes(found.bytes.as_deref().unwrap_or_default()) {
                        Ok(list) => comments.push(CommentsReload { id: id.clone(), comments: list, found }),
                        Err(_) => damaged_comments.push(path),
                    },
                    Err(_) => damaged_comments.push(path),
                }
            }
        }
        let disk = if all || !unknown.is_empty() || manifest.is_some() {
            Disk::read(&self.root, files, &self.seen)
                .map_err(|e| tracing::warn!(error = %e, "cannot scan project tree"))
                .ok()
        } else {
            None
        };
        if let Some(disk) = &disk {
            for (id, old, new) in disk.moved(files) {
                if !self.bodies.contains(id) {
                    continue;
                }
                let previous = old.primary();
                if !self.seen.is_tracked(&previous) {
                    continue;
                }
                let path = if old.directory { new.join(storage::FOLDER_BODY) } else { new.to_owned() };
                if !fsx::redirected_in(&self.root, &path)
                    && let Ok(Some(found)) = self.seen.peek_at(&previous, &path)
                {
                    texts.push(Reload::new(id.clone(), TextKind::Body, found));
                }
            }
        }
        Scan { epoch: self.epoch, manifest, disk, texts, comments, damaged_comments }
    }
}
