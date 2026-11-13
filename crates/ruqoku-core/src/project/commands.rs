//! Tree commands and their undo stack (TR-3, TR-4, TR-6, TR-10, TR-11).
//!
//! Every change to items runs as a transaction: the command changes items in
//! memory through [`Project::item_mut`], which records each item's state
//! before its first change. On success the changed items are queued for
//! writing and the recorded states become an undo entry; on failure they are
//! put back and nothing is written. Undoing an entry is itself a transaction,
//! and what it records becomes the redo entry, so undo and redo are the same
//! mechanism and both survive rebalancing (PF-19).
//!
//! An item that did not exist before a command is undone by moving it to the
//! trash, never by deleting it: the writer may have typed into it since.
//!
//! Compound commands (split and merge, ED-43 to ED-46) compose the `*_in`
//! steps inside one [`Project::run`]. Each structural step leaves the
//! children index current, so the next step sees its result.

use std::collections::VecDeque;

use super::Project;
use super::item::{IndentAssist, Item, ItemId, ItemKind, TrashInfo, is_valid_id};
use crate::order;
use crate::util;

/// Why a tree command was refused. Nothing changed and nothing was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    #[error("no such item")]
    NoSuchItem,
    #[error("top-level folders cannot be moved or deleted")]
    Root,
    #[error("fixed roots cannot be renamed")]
    FixedRoot,
    #[error("the target cannot hold items")]
    CannotHold,
    #[error("an item cannot move into itself")]
    IntoItself,
    #[error("only documents and folders belong in the manuscript")]
    NotForManuscript,
    #[error("the item is in the trash")]
    InTrash,
    #[error("no such place")]
    BadPlace,
    #[error("no such label, status or keyword")]
    UnknownValue,
    #[error("the item's folder name cannot be written")]
    InvalidId,
    #[error("the items changed since")]
    Changed,
}

impl StoreError {
    pub const ALL: [StoreError; 11] = [
        StoreError::NoSuchItem,
        StoreError::Root,
        StoreError::FixedRoot,
        StoreError::CannotHold,
        StoreError::IntoItself,
        StoreError::NotForManuscript,
        StoreError::InTrash,
        StoreError::BadPlace,
        StoreError::UnknownValue,
        StoreError::InvalidId,
        StoreError::Changed,
    ];

    /// The catalogue key of the explanation shown to the writer.
    pub fn key(self) -> &'static str {
        match self {
            StoreError::NoSuchItem => "tree.error.no_item",
            StoreError::Root => "tree.error.root",
            StoreError::FixedRoot => "tree.error.fixed_root",
            StoreError::CannotHold => "tree.error.cannot_hold",
            StoreError::IntoItself => "tree.error.into_itself",
            StoreError::NotForManuscript => "tree.error.manuscript_kind",
            StoreError::InTrash => "tree.error.in_trash",
            StoreError::BadPlace => "tree.error.bad_place",
            StoreError::UnknownValue => "tree.error.unknown_value",
            StoreError::InvalidId => "tree.error.invalid_id",
            StoreError::Changed => "tree.error.changed",
        }
    }
}

/// Where items go: next to a sibling, or at either end of a container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Before(ItemId),
    After(ItemId),
    FirstIn(ItemId),
    LastIn(ItemId),
}

/// The keyboard moves of TR-6.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nudge {
    /// Before the previous sibling.
    Up,
    /// After the next sibling.
    Down,
    /// Into the previous sibling, as its last child.
    Indent,
    /// Out of the parent, directly after it.
    Outdent,
}

/// A change to item properties (§7), applied to every item given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MetaChange {
    Title(String),
    Label(Option<String>),
    Status(Option<String>),
    Keywords(Vec<String>),
    IncludeInExport(bool),
    IndentAssist(IndentAssist),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandKind {
    Create,
    Rename,
    Move,
    Trash,
    Restore,
    Metadata,
}

/// What an undo or redo did, so that the tree can show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub kind: CommandKind,
    /// The item the command was about.
    pub subject: Option<ItemId>,
    /// Every item that changed.
    pub items: Vec<ItemId>,
}

/// At least 100 steps (TR-11).
const DEPTH: usize = 200;

enum Target {
    State(Box<Item>),
    /// The item did not exist: it goes to the trash.
    Trash,
}

struct Restore {
    id: ItemId,
    /// The item file as the entry left it; anything else means the item
    /// changed since, and the entry no longer applies.
    expect: String,
    target: Target,
}

struct Entry {
    kind: CommandKind,
    subject: Option<ItemId>,
    restores: Vec<Restore>,
}

#[derive(Default)]
pub(super) struct History {
    undo: VecDeque<Entry>,
    redo: Vec<Entry>,
}

/// The state of each item a transaction touched, before its first change.
pub(super) type Touched = Vec<(ItemId, Option<Item>)>;

impl Project {
    // ------------------------------------------------------------ transactions

    /// The item, recording its state for the open transaction.
    pub(super) fn item_mut(&mut self, id: &str) -> Option<&mut Item> {
        self.touch(id);
        self.items.get_mut(id)
    }

    fn insert_item(&mut self, it: Item) {
        self.touch(&it.id);
        self.items.insert(it.id.clone(), it);
    }

    fn touch(&mut self, id: &str) {
        let Some(tx) = &mut self.tx else {
            debug_assert!(false, "item changed outside a transaction");
            return;
        };
        if !tx.iter().any(|(t, _)| t == id) {
            tx.push((id.to_string(), self.items.get(id).cloned()));
        }
    }

    /// Runs `f` as one transaction. On success every changed item is queued
    /// for writing (AS-3) and the states before are returned; on failure they
    /// are put back.
    pub(super) fn run<R>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<R, StoreError>,
    ) -> Result<(R, Touched), StoreError> {
        assert!(self.tx.is_none(), "nested transaction");
        self.tx = Some(Vec::new());
        let r = f(self);
        let touched = self.tx.take().unwrap_or_default();
        let changed: Touched = touched
            .into_iter()
            .filter(|(id, before)| match (before, self.items.get(id)) {
                (Some(b), Some(a)) => b.to_toml() != a.to_toml(),
                _ => true,
            })
            .collect();
        let r =
            r.and_then(
                |v| if changed.iter().all(|(id, _)| is_valid_id(id)) { Ok(v) } else { Err(StoreError::InvalidId) },
            );
        match r {
            Ok(v) => {
                for (id, _) in &changed {
                    self.queue_item(id);
                }
                if !changed.is_empty() {
                    self.revision += 1;
                }
                self.rebuild_children();
                Ok((v, changed))
            }
            Err(e) => {
                for (id, before) in changed.into_iter().rev() {
                    match before {
                        Some(it) => self.items.insert(id, it),
                        None => self.items.remove(&id),
                    };
                }
                self.rebuild_children();
                Err(e)
            }
        }
    }

    fn entry(&self, kind: CommandKind, subject: Option<ItemId>, changed: Touched) -> Entry {
        let restores = changed
            .into_iter()
            .map(|(id, before)| Restore {
                expect: self.items.get(&id).map(Item::to_toml).unwrap_or_default(),
                target: before.map_or(Target::Trash, |b| Target::State(Box::new(b))),
                id,
            })
            .collect();
        Entry { kind, subject, restores }
    }

    /// Records a finished command on the undo stack.
    pub(super) fn record(&mut self, kind: CommandKind, subject: Option<ItemId>, changed: Touched) {
        if changed.is_empty() {
            return;
        }
        let e = self.entry(kind, subject, changed);
        self.history.undo.push_back(e);
        if self.history.undo.len() > DEPTH {
            self.history.undo.pop_front();
        }
        self.history.redo.clear();
    }

    /// Undoes the last tree command (TR-11). `None` when there is nothing to
    /// undo. An entry whose items changed since is dropped with
    /// [`StoreError::Changed`].
    pub fn undo(&mut self) -> Option<Result<Outcome, StoreError>> {
        let e = self.history.undo.pop_back()?;
        Some(self.replay(e).map(|(opposite, outcome)| {
            self.history.redo.push(opposite);
            outcome
        }))
    }

    pub fn redo(&mut self) -> Option<Result<Outcome, StoreError>> {
        let e = self.history.redo.pop()?;
        Some(self.replay(e).map(|(opposite, outcome)| {
            self.history.undo.push_back(opposite);
            outcome
        }))
    }

    fn replay(&mut self, e: Entry) -> Result<(Entry, Outcome), StoreError> {
        if e.restores.iter().any(|r| self.items.get(&r.id).map(Item::to_toml).as_ref() != Some(&r.expect)) {
            return Err(StoreError::Changed);
        }
        let ((), changed) = self.run(|p| {
            for r in e.restores.iter().rev() {
                if let Target::State(it) = &r.target {
                    if let Some(cur) = p.item_mut(&r.id) {
                        *cur = (**it).clone();
                    }
                }
            }
            p.rebuild_children();
            let trash: Vec<ItemId> =
                e.restores.iter().filter(|r| matches!(r.target, Target::Trash)).map(|r| r.id.clone()).collect();
            if !trash.is_empty() {
                p.trash_in(&trash)?;
            }
            Ok(())
        })?;
        let outcome = Outcome {
            kind: e.kind,
            subject: e.subject.clone(),
            items: e.restores.iter().map(|r| r.id.clone()).collect(),
        };
        Ok((self.entry(e.kind, e.subject, changed), outcome))
    }

    // ------------------------------------------------------------ places and keys

    /// The parent a place is in and the index among its children, not
    /// counting `moving`.
    fn locate(&self, place: &Place, moving: &[ItemId]) -> Result<(ItemId, usize), StoreError> {
        let sibling = |a: &ItemId| -> Result<(ItemId, usize), StoreError> {
            let it = self.items.get(a).ok_or(StoreError::NoSuchItem)?;
            let parent = it.parent.clone().ok_or(StoreError::BadPlace)?;
            if moving.contains(a) {
                return Err(StoreError::BadPlace);
            }
            let i = self.siblings(&parent, moving).iter().position(|s| s == a).ok_or(StoreError::BadPlace)?;
            Ok((parent, i))
        };
        match place {
            Place::Before(a) => sibling(a),
            Place::After(a) => sibling(a).map(|(p, i)| (p, i + 1)),
            Place::FirstIn(p) => Ok((p.clone(), 0)),
            Place::LastIn(p) => Ok((p.clone(), self.siblings(p, moving).len())),
        }
    }

    fn siblings(&self, parent: &str, moving: &[ItemId]) -> Vec<ItemId> {
        self.children(parent).iter().filter(|c| !moving.contains(c)).cloned().collect()
    }

    /// `k` order keys for items placed at `idx` among the children of
    /// `parent` (not counting `moving`), rebalancing the siblings when no
    /// keys fit (PF-19).
    fn alloc_keys(&mut self, parent: &str, idx: usize, k: usize, moving: &[ItemId]) -> Vec<String> {
        let sibs = self.siblings(parent, moving);
        let order_of = |p: &Project, i: usize| p.items[&sibs[i]].order.clone();
        let hi = sibs.get(idx).map(|_| order_of(self, idx));
        let mut lo = idx.checked_sub(1).map(|i| order_of(self, i));
        let mut keys = Vec::with_capacity(k);
        for _ in 0..k {
            match order::between(lo.as_deref(), hi.as_deref()) {
                Some(key) => {
                    lo = Some(key.clone());
                    keys.push(key);
                }
                None => break,
            }
        }
        if keys.len() == k {
            return keys;
        }
        let spread = order::spread(sibs.len() + k);
        for (i, s) in sibs.iter().enumerate() {
            let key = &spread[if i < idx { i } else { i + k }];
            if self.items[s].order != *key {
                self.item_mut(s).unwrap().order = key.clone();
            }
        }
        spread[idx..idx + k].to_vec()
    }

    /// `ids` without repeats and without items inside another of them, in tree order.
    fn top_level(&self, ids: &[ItemId]) -> Result<Vec<ItemId>, StoreError> {
        let mut out: Vec<ItemId> = Vec::new();
        for id in ids {
            if !self.items.contains_key(id) {
                return Err(StoreError::NoSuchItem);
            }
            if !out.contains(id) {
                out.push(id.clone());
            }
        }
        let all = out.clone();
        out.retain(|id| !all.iter().any(|a| a != id && self.is_within(id, a)));
        out.sort_by_cached_key(|id| self.tree_path(id));
        Ok(out)
    }

    /// Sibling indices from the top level down: sorting by it is tree order.
    fn tree_path(&self, id: &str) -> Vec<usize> {
        let mut path = Vec::new();
        let mut cur = self.items.get(id);
        while let Some(it) = cur {
            match &it.parent {
                Some(p) => path.push(self.children(p).iter().position(|c| *c == it.id).unwrap_or(usize::MAX)),
                None => path.push(self.roots().iter().position(|r| *r == it.id).unwrap_or(usize::MAX)),
            }
            cur = it.parent.as_ref().and_then(|p| self.items.get(p));
            if path.len() > self.items.len() {
                break;
            }
        }
        path.reverse();
        path
    }

    /// Whether `parent` may hold items of `kinds` (§3.2, §3.3).
    fn check_container(&self, parent: &str, kinds: impl IntoIterator<Item = ItemKind>) -> Result<(), StoreError> {
        let p = self.items.get(parent).ok_or(StoreError::NoSuchItem)?;
        if !p.kind.can_have_children() {
            return Err(StoreError::CannotHold);
        }
        if self.in_trash(parent) {
            return Err(StoreError::InTrash);
        }
        if self.in_manuscript(parent) && kinds.into_iter().any(|k| !k.has_text()) {
            return Err(StoreError::NotForManuscript);
        }
        Ok(())
    }

    // ------------------------------------------------------------ commands

    /// Creates an item at `place` (TR-3). It starts empty: its text file is
    /// written with its first text.
    pub fn create_item(&mut self, kind: ItemKind, title: &str, place: Place) -> Result<ItemId, StoreError> {
        let (id, changed) = self.run(|p| p.create_in(kind, title, &place))?;
        self.record(CommandKind::Create, Some(id.clone()), changed);
        Ok(id)
    }

    pub(super) fn create_in(&mut self, kind: ItemKind, title: &str, place: &Place) -> Result<ItemId, StoreError> {
        if kind == ItemKind::Root {
            return Err(StoreError::Root);
        }
        let (parent, idx) = self.locate(place, &[])?;
        self.check_container(&parent, [kind])?;
        let key = self.alloc_keys(&parent, idx, 1, &[]).remove(0);
        let it = Item::new(kind, title, Some(parent), key);
        let id = it.id.clone();
        self.insert_item(it);
        self.rebuild_children();
        Ok(id)
    }

    /// Renames an item (TR-2). The fixed roots keep their names (§3.3).
    pub fn rename(&mut self, id: &str, title: &str) -> Result<(), StoreError> {
        self.set_meta(&[id.to_string()], MetaChange::Title(title.to_string()))
    }

    /// Applies one property change to every item in `ids` as one command (SH-9, MD-9).
    pub fn set_meta(&mut self, ids: &[ItemId], change: MetaChange) -> Result<(), StoreError> {
        let kind = if matches!(change, MetaChange::Title(_)) { CommandKind::Rename } else { CommandKind::Metadata };
        let ((), changed) = self.run(|p| p.set_meta_in(ids, &change))?;
        self.record(kind, ids.first().cloned(), changed);
        Ok(())
    }

    pub(super) fn set_meta_in(&mut self, ids: &[ItemId], change: &MetaChange) -> Result<(), StoreError> {
        let m = &self.manifest;
        let known = match change {
            MetaChange::Label(Some(l)) => m.label(l).is_some(),
            MetaChange::Status(Some(s)) => m.status(s).is_some(),
            MetaChange::Keywords(ks) => ks.iter().all(|k| m.keyword(k).is_some()),
            _ => true,
        };
        if !known {
            return Err(StoreError::UnknownValue);
        }
        for id in ids {
            if matches!(change, MetaChange::Title(_)) && self.is_fixed_root(id) {
                return Err(StoreError::FixedRoot);
            }
            let it = self.item_mut(id).ok_or(StoreError::NoSuchItem)?;
            match change.clone() {
                MetaChange::Title(t) => it.title = t,
                MetaChange::Label(l) => it.label = l,
                MetaChange::Status(s) => it.status = s,
                MetaChange::Keywords(ks) => {
                    let mut unique = Vec::with_capacity(ks.len());
                    for k in ks {
                        if !unique.contains(&k) {
                            unique.push(k);
                        }
                    }
                    it.keywords = unique;
                }
                MetaChange::IncludeInExport(v) => it.include_in_export = v,
                MetaChange::IndentAssist(v) => it.indent_assist = v,
            }
        }
        Ok(())
    }

    /// Moves items, with their descendants, to `place` (TR-4, TR-5). Items
    /// inside another moved item move with it; the rest keep their tree order.
    /// An item moved out of the trash is restored there.
    pub fn move_items(&mut self, ids: &[ItemId], place: Place) -> Result<(), StoreError> {
        let ((), changed) = self.run(|p| p.move_in(ids, &place))?;
        self.record(CommandKind::Move, ids.first().cloned(), changed);
        Ok(())
    }

    pub(super) fn move_in(&mut self, ids: &[ItemId], place: &Place) -> Result<(), StoreError> {
        let moving = self.top_level(ids)?;
        if moving.is_empty() {
            return Ok(());
        }
        let (parent, idx) = self.locate(place, &moving)?;
        for id in &moving {
            if self.items[id].kind == ItemKind::Root {
                return Err(StoreError::Root);
            }
            if self.is_within(&parent, id) {
                return Err(StoreError::IntoItself);
            }
        }
        let kinds: Vec<ItemKind> =
            moving.iter().flat_map(|id| self.subtree(id)).filter_map(|d| self.items.get(&d).map(|i| i.kind)).collect();
        self.check_container(&parent, kinds)?;
        let mut after = self.siblings(&parent, &moving);
        after.splice(idx..idx, moving.iter().cloned());
        if after == self.children(&parent) {
            return Ok(());
        }
        let keys = self.alloc_keys(&parent, idx, moving.len(), &moving);
        for (id, key) in moving.iter().zip(keys) {
            let it = self.item_mut(id).unwrap();
            it.parent = Some(parent.clone());
            it.order = key;
            it.trash = None;
        }
        self.rebuild_children();
        Ok(())
    }

    /// The place a keyboard move takes an item to, if it can move (TR-6).
    pub fn nudge_place(&self, id: &str, nudge: Nudge) -> Option<Place> {
        let parent = self.items.get(id)?.parent.clone()?;
        let sibs = self.children(&parent);
        let i = sibs.iter().position(|s| s == id)?;
        match nudge {
            Nudge::Up => i.checked_sub(1).map(|j| Place::Before(sibs[j].clone())),
            Nudge::Down => sibs.get(i + 1).map(|s| Place::After(s.clone())),
            Nudge::Indent => i.checked_sub(1).map(|j| Place::LastIn(sibs[j].clone())),
            Nudge::Outdent => self.items[&parent].parent.as_ref().map(|_| Place::After(parent.clone())),
        }
    }

    /// Moves items to the trash with their descendants (TR-10). The trash
    /// remembers where each came from.
    pub fn move_to_trash(&mut self, ids: &[ItemId]) -> Result<(), StoreError> {
        let ((), changed) = self.run(|p| p.trash_in(ids))?;
        self.record(CommandKind::Trash, ids.first().cloned(), changed);
        Ok(())
    }

    pub(super) fn trash_in(&mut self, ids: &[ItemId]) -> Result<(), StoreError> {
        let moving = self.top_level(ids)?;
        for id in &moving {
            if self.items[id].kind == ItemKind::Root {
                return Err(StoreError::Root);
            }
            if self.in_trash(id) {
                return Err(StoreError::InTrash);
            }
        }
        let trash = self.manifest.trash.clone();
        let end = self.children(&trash).len();
        let keys = self.alloc_keys(&trash, end, moving.len(), &[]);
        let deleted = util::now_rfc3339();
        for (id, key) in moving.iter().zip(keys) {
            let it = self.item_mut(id).unwrap();
            it.trash = Some(TrashInfo {
                from_parent: it.parent.clone().unwrap_or_default(),
                from_order: it.order.clone(),
                deleted: deleted.clone(),
            });
            it.parent = Some(trash.clone());
            it.order = key;
        }
        self.rebuild_children();
        Ok(())
    }

    /// Restores a trashed item to where it came from, or to Research when
    /// that place is gone. An item that was not trashed itself (it is inside
    /// a trashed item) is left alone.
    pub fn restore_from_trash(&mut self, id: &str) -> Result<(), StoreError> {
        let ((), changed) = self.run(|p| p.restore_in(id))?;
        self.record(CommandKind::Restore, Some(id.to_string()), changed);
        Ok(())
    }

    pub(super) fn restore_in(&mut self, id: &str) -> Result<(), StoreError> {
        let it = self.items.get(id).ok_or(StoreError::NoSuchItem)?;
        let Some(info) = it.trash.clone() else { return Ok(()) };
        let kinds: Vec<ItemKind> = self.subtree(id).iter().filter_map(|d| self.items.get(d).map(|i| i.kind)).collect();
        let parent = if self.check_container(&info.from_parent, kinds).is_ok() && !self.is_within(&info.from_parent, id)
        {
            info.from_parent.clone()
        } else {
            self.manifest.research.clone()
        };
        let taken = self.children(&parent).iter().any(|s| self.items[s].order == info.from_order);
        let order = if taken || !order::is_valid(&info.from_order) {
            let end = self.children(&parent).len();
            self.alloc_keys(&parent, end, 1, &[]).remove(0)
        } else {
            info.from_order.clone()
        };
        let it = self.item_mut(id).unwrap();
        it.parent = Some(parent);
        it.order = order;
        it.trash = None;
        self.rebuild_children();
        Ok(())
    }
}
