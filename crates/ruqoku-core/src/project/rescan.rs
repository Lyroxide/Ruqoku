//! Changes made outside Ruqoku (§14.3): a batch from the folder watcher
//! (AS-11) is looked at again in two steps.
//!
//! [`Scanner::scan`] reads, on a background thread (AR-21), every file of
//! the batch that is not as Ruqoku last saw it, without noting what it read.
//! [`Project::apply_scan`] then takes, on the thread that owns the project,
//! what it may: an item's metadata (AS-13), the manifest, and texts for
//! open documents to reload (AS-18). A file with a write of Ruqoku's waiting
//! or under way is left alone; its write is held as a conflict instead
//! (AS-19, AS-12). So is a file Ruqoku read or wrote after the scan began,
//! since what the scan found of it is out of date.
//!
//! What the new state needs repaired is repaired in memory only, as at load
//! (AS-20, §19.8), and items repaired before are looked at afresh: an item
//! moved to Recovered because its parent was missing goes back once a `git
//! pull` brings the parent.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::item::Item;
use super::{ItemId, MANIFEST, Manifest, Project, Repair, RepairKind, Text, TextKind};
use crate::doc::Document;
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
    /// The manifest, when the batch named it and it changed.
    manifest: Option<Found>,
    items: Vec<(ItemId, ItemScan)>,
    /// Folders that cannot be items (SP-6).
    skipped: Vec<Repair>,
}

enum ItemScan {
    /// The item's folder is gone.
    Gone,
    /// The item's folder is a redirection, which is not followed (PF-17).
    Redirected,
    Present {
        meta: Meta,
        /// The texts that changed, read here rather than on the UI thread (AR-21).
        texts: Vec<Reload>,
        /// Whether the folder holds any text, for an unreadable item (PF-12).
        has_text: bool,
    },
}

enum Meta {
    Unchanged,
    Changed(Found),
    /// Not readable: a redirection, or an error reading it.
    Unreadable,
}

/// A text that changed on disk with no write of Ruqoku's pending: an open
/// document reloads it (AS-18). It counts as read once taken with
/// [`Project::take_reload`]; one left untaken is still someone else's
/// version, and a write over it is held as a conflict (AS-12).
#[derive(Debug)]
pub struct Reload {
    pub id: ItemId,
    pub kind: TextKind,
    pub text: Text,
    /// The body is not valid UTF-8 and opens read-only (PF-14).
    pub invalid_utf8: bool,
    found: Found,
}

/// What [`Project::apply_scan`] changed.
#[derive(Debug, Default)]
pub struct Rescan {
    /// Items or project settings changed: the tree is shown afresh.
    pub tree: bool,
    /// Items whose folders went.
    pub removed: Vec<ItemId>,
    /// Texts to reload where they are open.
    pub texts: Vec<Reload>,
    /// Repairs not reported before, for the report (PF-15).
    pub repairs: Vec<Repair>,
}

/// Which files of an item a batch names.
#[derive(Default)]
struct Want {
    meta: bool,
    kinds: Vec<TextKind>,
}

impl Want {
    fn all() -> Want {
        Want { meta: true, kinds: vec![TextKind::Body, TextKind::Synopsis, TextKind::Notes] }
    }
}

const TEXTS: [TextKind; 3] = [TextKind::Body, TextKind::Synopsis, TextKind::Notes];

impl Project {
    /// What a scan of a batch needs, to take to a background thread.
    pub fn scanner(&self) -> Scanner {
        let seen = self.queue.fingerprints().clone();
        Scanner { root: self.root.clone(), known: self.items.keys().cloned().collect(), epoch: seen.epoch(), seen }
    }

    /// Takes what a scan found (see the module documentation).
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
                // A damaged or newer manifest is not taken; this version stays (PF-9).
                _ => tracing::warn!("the project file changed outside Ruqoku and cannot be read; it is not reloaded"),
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
                    // Kept while Ruqoku is writing it, and kept if it lives in memory only.
                    let writing =
                        ["item.toml", "text.txt", "synopsis.txt", "notes.txt"].iter().any(|f| busy(self, &dir.join(f)));
                    let on_disk = self.items.get(&id).is_some_and(|it| !(it.memory_only && it.toml.is_empty()));
                    if on_disk && !writing {
                        // Gone as the scan found it: a folder put back later is someone
                        // else's, even byte for byte (AS-19, AS-20).
                        if !redirected {
                            seen.note_read(&meta_path, None);
                        }
                        self.items.remove(&id);
                        out.removed.push(id);
                        out.tree = true;
                    }
                }
                ItemScan::Present { meta, texts, has_text } => {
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
                        // PF-12: shown under Recovered with its texts, as at load.
                        Some(Err(())) => {
                            self.items.remove(&id);
                            if has_text {
                                unreadable.push(id.clone());
                            }
                            self.repaired(Repair { item: id.to_string(), kind: RepairKind::UnreadableMetadata });
                            out.tree = true;
                        }
                    }
                    out.texts.extend(texts.into_iter().filter(|r| !busy(self, &dir.join(r.kind.file_name()))));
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

    /// Puts every item repaired in memory back as its `item.toml` has it,
    /// so that the repairs are made afresh for the tree as it is now.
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

    /// Removes the Recovered folder when nothing is left in it and it was
    /// never saved.
    fn drop_empty_recovered(&mut self) {
        let Some(r) = self.recovered.clone() else { return };
        let empty = !self.items.values().any(|i| i.parent.as_ref() == Some(&r));
        if empty && self.items.get(&r).is_some_and(|i| i.memory_only) {
            self.items.remove(&r);
            self.recovered = None;
        }
    }

    /// Records a repair for the report, once (PF-15).
    pub(super) fn repaired(&mut self, r: Repair) {
        if !self.repairs.contains(&r) {
            self.repairs.push(r);
        }
    }

    /// Whether anything repaired in memory is still unsaved (AS-20).
    pub fn has_unsaved_repairs(&self) -> bool {
        self.items.values().any(|i| i.memory_only)
    }

    /// "Save repairs" (AS-20): writes every item repaired in memory — the
    /// Recovered folder, recreated roots, items moved to Recovered — as one
    /// operation. Returns how many files it writes.
    pub fn save_repairs(&mut self) -> usize {
        let mut ids: Vec<ItemId> = self.items.values().filter(|i| i.memory_only).map(|i| i.id.clone()).collect();
        ids.sort();
        let mut op = crate::journal::Operation::journaled(&self.root, "save_repairs");
        let mut n = 0;
        for id in ids {
            // Written already, as an ancestor of one before it.
            if !self.items.get(&id).is_some_and(|i| i.memory_only) {
                continue;
            }
            op.involve(id.as_str());
            for (path, folder, bytes) in self.item_writes(&id) {
                op.write(path, folder, crate::save_queue::Content::Bytes(std::sync::Arc::new(bytes)));
                n += 1;
            }
        }
        self.queue.run_op(op);
        n
    }
}

/// An item read from the `item.toml` of folder `id`, under the folder's
/// name (PF-16), and whether the file names another ID. Such an item is
/// rewritten with its next change, or by "Save repairs" (AS-20).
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
            TextKind::Body => match std::str::from_utf8(bytes) {
                Ok(s) => (Text::Body(notation::read_document(s)), false),
                Err(_) => (Text::Body(notation::read_document(&String::from_utf8_lossy(bytes))), true),
            },
            _ => (Text::Plain(notation::normalize_line_endings(&String::from_utf8_lossy(bytes))), false),
        };
        // A missing body is an empty one (PF-2).
        let text = match (found.bytes.is_none(), text) {
            (true, Text::Body(_)) => Text::Body(Document::new()),
            (_, t) => t,
        };
        Reload { id, kind, text, invalid_utf8, found }
    }
}

impl Scanner {
    /// Reads what the batch names (see the module documentation). Runs on
    /// any thread.
    pub fn scan(self, batch: &Batch) -> Scan {
        let items_dir = self.root.join("items");
        // The project folder or `items/` itself: whatever is in them may have changed.
        let everything = batch.everything || batch.paths.iter().any(|p| *p == self.root || *p == items_dir);
        let mut wanted: BTreeMap<ItemId, Want> = BTreeMap::new();
        let mut skipped = Vec::new();
        let mut manifest = everything;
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
            let Ok(rel) = p.strip_prefix(&items_dir) else { continue };
            let mut parts = rel.iter();
            let Some(name) = parts.next().map(|n| n.to_string_lossy().into_owned()) else { continue };
            let Some(id) = folder_id(&name, &items_dir.join(&name), &mut skipped) else { continue };
            let file = parts.next().and_then(|f| f.to_str());
            if parts.next().is_some() {
                // Inside a snapshot folder or the like: not the item's own files.
                continue;
            }
            let w = wanted.entry(id).or_default();
            match file {
                None => *w = Want::all(),
                Some("item.toml") => w.meta = true,
                Some(f) => {
                    if let Some(k) = TEXTS.into_iter().find(|k| k.file_name() == f)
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
            .filter(|(_, w)| w.meta || !w.kinds.is_empty())
            .map(|(id, w)| {
                let dir = items_dir.join(&id);
                let s = if fsx::is_redirection(&dir) {
                    ItemScan::Redirected
                } else if !dir.is_dir() {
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
                        .filter_map(|k| Some(Reload::new(id.clone(), *k, peek(&dir.join(k.file_name()))?)))
                        .collect();
                    let has_text = TEXTS.iter().any(|k| dir.join(k.file_name()).is_file());
                    ItemScan::Present { meta, texts, has_text }
                };
                (id, s)
            })
            .collect();
        let manifest = manifest.then(|| peek(&self.root.join(MANIFEST))).flatten();
        Scan { epoch: self.epoch, manifest, items, skipped }
    }
}

/// The item a folder under `items/` is, if its name can be one (SP-6);
/// one that cannot is reported. Hidden names are skipped quietly, as at load.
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
