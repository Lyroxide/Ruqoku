use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::item::Item;
use super::{COLLECTIONS, COMMENTS_FILE, ItemId, MANIFEST, Manifest, Project, Repair, RepairKind, Text, TextKind};
use crate::collections::CollectionsFile;
use crate::comments::{self, Comment};
use crate::fsx;
use crate::i18n::Lang;
use crate::notation;
use crate::save_queue::{Fingerprints, Found};
use crate::watch::Batch;

/// What a scan looks at, taken from the project on its own thread.
pub struct Scanner {
    root: PathBuf,
    known: Vec<ItemId>,
    seen: Fingerprints,
    epoch: u64,
}

/// What a scan found, for [`Project::apply_scan`].
pub struct Scan {
    epoch: u64,
    manifest: Option<Found>,
    collections: Option<Found>,
    items: Vec<(ItemId, ItemScan)>,
    skipped: Vec<Repair>,
}

enum ItemScan {
    Gone,
    Redirected,
    Present {
        meta: Meta,
        texts: Vec<Reload>,
        comments: Option<CommentsReload>,
    },
}

enum Meta {
    Unchanged,
    Changed(Found),
    Unreadable,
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
    /// Items whose folders went.
    pub removed: Vec<ItemId>,
    /// Texts to reload where they are open.
    pub texts: Vec<Reload>,
    /// Revision notes to reload where open or inspected.
    pub comments: Vec<CommentsReload>,
    /// Repairs not reported before, for the report.
    pub repairs: Vec<Repair>,
}

#[derive(Default)]
struct Want {
    meta: bool,
    kinds: Vec<TextKind>,
    comments: bool,
}

impl Want {
    fn all() -> Want {
        Want { meta: true, kinds: TextKind::ALL.to_vec(), comments: true }
    }
}

impl Project {
    /// What a scan of a batch needs, to take to a background thread.
    pub fn scanner(&self) -> Scanner {
        let seen = self.queue.fingerprints().clone();
        Scanner { root: self.root.clone(), known: self.items.keys().cloned().collect(), epoch: seen.epoch(), seen }
    }

    pub fn apply_scan(&mut self, scan: Scan, lang: Lang) -> Rescan {
        let seen = self.queue.fingerprints().clone();
        let busy = |p: &Project, path: &Path| p.queue.is_pending(path) || seen.noted_since(path, scan.epoch);
        let reported = self.repairs.len();
        let mut out = Rescan::default();
        let mut unreadable: Vec<ItemId> = Vec::new();
        for r in scan.skipped {
            self.repaired(r);
        }
        if let Some(f) = scan.manifest
            && !busy(self, &self.root.join(MANIFEST))
        {
            match f.bytes.as_deref().map(|b| Manifest::from_toml(&String::from_utf8_lossy(b), lang)) {
                Some(Ok(m)) => {
                    seen.take(&f);
                    self.manifest = m;
                    out.tree = true;
                }
                _ => tracing::warn!("the project file changed outside Ruqoku and cannot be read; it is not reloaded"),
            }
        }
        if let Some(f) = scan.collections
            && !busy(self, &self.root.join(COLLECTIONS))
        {
            let parsed = match f.bytes.as_deref() {
                None => Ok(CollectionsFile::default()),
                Some(bytes) => CollectionsFile::from_toml(&String::from_utf8_lossy(bytes)),
            };
            match parsed {
                Ok(cf) => {
                    seen.take(&f);
                    self.collections.reload(cf);
                    out.tree = true;
                }
                Err(_) => {
                    tracing::warn!("collections.toml changed outside Ruqoku and cannot be read; it is not reloaded");
                }
            }
        }
        for (id, s) in scan.items {
            let dir = self.item_dir(&id);
            let meta_path = dir.join("item.toml");
            let redirected = matches!(s, ItemScan::Redirected);
            match s {
                ItemScan::Gone | ItemScan::Redirected => {
                    if redirected {
                        self.repaired(Repair { item: id.to_string(), kind: RepairKind::Redirection });
                    }
                    let writing = busy(self, &meta_path)
                        || TextKind::ALL.iter().any(|k| busy(self, &dir.join(k.file_name())));
                    let on_disk = self.items.get(&id).is_some_and(|it| !(it.memory_only && it.toml.is_empty()));
                    if on_disk && !writing {
                        if !redirected {
                            seen.note_read(&meta_path, None);
                        }
                        self.items.remove(&id);
                        out.removed.push(id);
                        out.tree = true;
                    }
                }
                ItemScan::Present { meta, texts, comments } => {
                    let read = match meta {
                        Meta::Unchanged => None,
                        _ if busy(self, &meta_path) => None,
                        Meta::Changed(f) => {
                            seen.take(&f);
                            Some(f.bytes.ok_or(()).and_then(|b| from_disk(&id, &String::from_utf8_lossy(&b))))
                        }
                        Meta::Unreadable => Some(Err(())),
                    };
                    match read {
                        None => {}
                        Some(Ok((it, mismatch))) => {
                            if mismatch {
                                self.repaired(Repair { item: id.to_string(), kind: RepairKind::IdMismatch });
                            }
                            self.items.insert(id.clone(), it);
                            out.tree = true;
                        }
                        Some(Err(())) => {
                            self.items.remove(&id);
                            unreadable.push(id.clone());
                            self.repaired(Repair { item: id.to_string(), kind: RepairKind::UnreadableMetadata });
                            out.tree = true;
                        }
                    }
                    out.texts.extend(texts.into_iter().filter(|r| !busy(self, &dir.join(r.kind.file_name()))));
                    if let Some(c) = comments
                        && !busy(self, &dir.join(COMMENTS_FILE))
                    {
                        out.comments.push(c);
                    }
                }
            }
        }
        if out.tree {
            self.restore_repaired();
            self.repair_structure(unreadable, lang);
            self.drop_empty_recovered();
            self.rebuild_children();
            self.revision += 1;
        }
        out.repairs = self.repairs[reported..].to_vec();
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

    fn restore_repaired(&mut self) {
        let repaired: Vec<ItemId> =
            self.items.values().filter(|i| i.memory_only && !i.toml.is_empty()).map(|i| i.id.clone()).collect();
        for id in repaired {
            let text = self.items[&id].toml.to_string();
            if let Ok((it, _)) = from_disk(&id, &text) {
                self.items.insert(id, it);
            }
        }
    }

    fn drop_empty_recovered(&mut self) {
        let Some(r) = self.recovered.clone() else { return };
        let empty = !self.items.values().any(|i| i.parent.as_ref() == Some(&r));
        if empty && self.items.get(&r).is_some_and(|i| i.memory_only) {
            self.items.remove(&r);
            self.recovered = None;
        }
    }

    pub(super) fn repaired(&mut self, r: Repair) {
        if !self.repairs.contains(&r) {
            self.repairs.push(r);
        }
    }

    pub fn has_unsaved_repairs(&self) -> bool {
        self.items.values().any(|i| i.memory_only)
    }

    /// "Save repairs": writes every item repaired in memory — the
    /// Recovered folder, recreated roots, items moved to Recovered — as one
    /// operation. Returns how many files it writes.
    pub fn save_repairs(&mut self) -> usize {
        let mut ids: Vec<ItemId> = self.items.values().filter(|i| i.memory_only).map(|i| i.id.clone()).collect();
        ids.sort();
        let mut op = crate::journal::Operation::journaled(&self.root, "save_repairs");
        for id in ids {
            if !self.items.get(&id).is_some_and(|i| i.memory_only) {
                continue;
            }
            self.item_steps(&mut op, &id);
        }
        let n = op.steps().len();
        self.queue.run_op(op);
        n
    }
}

pub(super) fn from_disk(id: &ItemId, text: &str) -> Result<(Item, bool), ()> {
    let mut it = Item::from_toml(id.clone(), text).map_err(drop)?;
    let mismatch = it.toml.get("id").and_then(|v| v.as_str()).is_some_and(|written| written != id.as_str());
    it.memory_only = mismatch;
    Ok((it, mismatch))
}

impl Reload {
    fn new(id: ItemId, kind: TextKind, found: Found) -> Reload {
        let bytes = found.bytes.as_deref().unwrap_or_default();
        let (text, invalid_utf8) = match kind {
            TextKind::Body => {
                let b = super::body_from(bytes);
                (Text::Body(b.doc), b.invalid_utf8)
            }
            _ => (Text::Plain(notation::normalize_line_endings(&String::from_utf8_lossy(bytes))), false),
        };
        Reload { id, kind, text, invalid_utf8, found }
    }
}

impl Scanner {
    pub fn scan(self, batch: &Batch) -> Scan {
        let items_dir = self.root.join("items");
        let everything = batch.everything || batch.paths.iter().any(|p| *p == self.root || *p == items_dir);
        let mut wanted: BTreeMap<ItemId, Want> = BTreeMap::new();
        let mut skipped = Vec::new();
        let mut manifest = everything;
        let mut collections = everything;
        if everything {
            for id in &self.known {
                wanted.insert(id.clone(), Want::all());
            }
            if let Ok(rd) = std::fs::read_dir(&items_dir) {
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if let Some(id) = folder_id(&name, &e.path(), &mut skipped) {
                        wanted.insert(id, Want::all());
                    }
                }
            }
        }
        for p in &batch.paths {
            if *p == self.root.join(MANIFEST) {
                manifest = true;
                continue;
            }
            if *p == self.root.join(COLLECTIONS) {
                collections = true;
                continue;
            }
            let Ok(rel) = p.strip_prefix(&items_dir) else { continue };
            let mut parts = rel.iter();
            let Some(name) = parts.next().map(|n| n.to_string_lossy().into_owned()) else { continue };
            let Some(id) = folder_id(&name, &items_dir.join(&name), &mut skipped) else { continue };
            let file = parts.next().and_then(|f| f.to_str());
            if parts.next().is_some() {
                continue;
            }
            let w = wanted.entry(id).or_default();
            match file {
                None => *w = Want::all(),
                Some("item.toml") => w.meta = true,
                Some(COMMENTS_FILE) => w.comments = true,
                Some(f) => {
                    if let Some(k) = TextKind::from_file_name(f)
                        && !w.kinds.contains(&k)
                    {
                        w.kinds.push(k);
                    }
                }
            }
        }
        let peek = |path: &Path| -> Option<Found> {
            if fsx::is_redirection(path) {
                return None;
            }
            self.seen.peek(path).unwrap_or_else(|e| {
                tracing::warn!(error = %e, "could not read a file changed outside Ruqoku");
                None
            })
        };
        let items = wanted
            .into_iter()
            .filter(|(_, w)| w.meta || !w.kinds.is_empty() || w.comments)
            .map(|(id, w)| {
                let dir = items_dir.join(&id);
                let s = if fsx::is_redirection(&dir) {
                    ItemScan::Redirected
                } else if !dir.is_dir() || fsx::is_empty_dir(&dir) {
                    ItemScan::Gone
                } else {
                    let path = dir.join("item.toml");
                    let meta = match w.meta {
                        false => Meta::Unchanged,
                        true if fsx::is_redirection(&path) => Meta::Unreadable,
                        true => match self.seen.peek(&path) {
                            Ok(Some(f)) => Meta::Changed(f),
                            Ok(None) => Meta::Unchanged,
                            Err(_) => Meta::Unreadable,
                        },
                    };
                    let texts = w
                        .kinds
                        .iter()
                        .filter_map(|k| {
                            let p = dir.join(k.file_name());
                            if everything && !self.seen.is_tracked(&p) {
                                return None;
                            }
                            Some(Reload::new(id.clone(), *k, peek(&p)?))
                        })
                        .collect();
                    let comments = if w.comments {
                        let p = dir.join(COMMENTS_FILE);
                        if everything && !self.seen.is_tracked(&p) {
                            None
                        } else {
                            peek(&p).and_then(|found| {
                                let parsed = match found.bytes.as_deref() {
                                    None => Ok(Vec::new()),
                                    Some(b) => comments::from_toml(&String::from_utf8_lossy(b)),
                                };
                                match parsed {
                                    Ok(list) => Some(CommentsReload { id: id.clone(), comments: list, found }),
                                    Err(e) => {
                                        tracing::warn!(error = %e, "comments.toml changed outside Ruqoku and cannot be read");
                                        None
                                    }
                                }
                            })
                        }
                    } else {
                        None
                    };
                    ItemScan::Present { meta, texts, comments }
                };
                (id, s)
            })
            .collect();
        let manifest = manifest.then(|| peek(&self.root.join(MANIFEST))).flatten();
        let collections = collections.then(|| peek(&self.root.join(COLLECTIONS))).flatten();
        Scan { epoch: self.epoch, manifest, collections, items, skipped }
    }
}

fn folder_id(name: &str, path: &Path, skipped: &mut Vec<Repair>) -> Option<ItemId> {
    if name.starts_with('.') {
        return None;
    }
    let id = ItemId::parse(name);
    if id.is_none() && path.is_dir() {
        skipped.push(Repair { item: name.to_string(), kind: RepairKind::InvalidName });
    }
    id
}
