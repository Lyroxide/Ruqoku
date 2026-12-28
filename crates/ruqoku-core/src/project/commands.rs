use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use super::custom::{ChoiceOption, CustomField, CustomFieldKind, CustomFieldType, CustomScalar, CustomValue};
use super::item::{CardPos, IndentAssist, Item, ItemId, ItemKind, PageNames, TrashInfo};
use super::snapshots::{Reason, SnapshotKind};
use super::{Manifest, Project, TemplateDefault, TextKind, naming};
use crate::collections::{CollectionKind, KeywordsRuleOp, Rule};
use crate::comments::{self, AnchoredComments, Comment};
use crate::doc::{Document, Paragraph, Pos};
use crate::journal::Operation;
use crate::order;
use crate::save_queue::{Accepted, Content, Folder, Version};
use crate::targets::DocumentTarget;
use crate::timestamp::Timestamp;

/// Why a tree command was refused. Nothing changed and nothing was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    #[error("no such item")]
    NoSuchItem,
    #[error("top-level folders can only be reordered at the top level")]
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
    #[error("the items changed since")]
    Changed,
    #[error("only siblings can be merged")]
    NotSiblings,
    #[error("select two or more documents to merge")]
    NothingToMerge,
    #[error("the documents have different export settings")]
    MixedExport,
    #[error("the item has no text")]
    NotText,
    #[error("a text could not be read")]
    TextUnavailable,
    #[error("images, PDFs and web pages cannot be duplicated")]
    NotDuplicable,
    #[error("the item is not in the trash")]
    NotInTrash,
    #[error("the name is empty")]
    EmptyName,
    #[error("another one has that name")]
    NameTaken,
    #[error("the item is not an image")]
    NotImage,
    #[error("the document is locked")]
    Locked,
    #[error("the item's file is not valid UTF-8")]
    NotUtf8,
}

impl StoreError {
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
            StoreError::Changed => "tree.error.changed",
            StoreError::NotSiblings => "tree.error.not_siblings",
            StoreError::NothingToMerge => "tree.error.nothing_to_merge",
            StoreError::MixedExport => "tree.error.mixed_export",
            StoreError::NotText => "tree.error.not_text",
            StoreError::TextUnavailable => "tree.error.text_unavailable",
            StoreError::NotDuplicable => "tree.error.not_duplicable",
            StoreError::NotInTrash => "tree.error.not_in_trash",
            StoreError::EmptyName => "tree.error.empty_name",
            StoreError::NameTaken => "tree.error.name_taken",
            StoreError::NotImage => "tree.error.not_image",
            StoreError::Locked => "tree.error.locked",
            StoreError::NotUtf8 => "tree.error.not_utf8",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardLinkChange {
    /// Add an arrow or replace its label. Empty labels are valid.
    Set(String),
    Remove,
    Reverse,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Before(ItemId),
    After(ItemId),
    FirstIn(ItemId),
    LastIn(ItemId),
}

/// The keyboard moves of an item among its siblings and levels in the tree.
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

/// A change to item properties, applied to every item given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MetaChange {
    Title(String),
    Icon(Option<String>),
    Portraits(bool),
    Label(Option<String>),
    Status(Option<String>),
    /// Adds one keyword to each item, keeping the others it has.
    AddKeyword(String),
    /// Takes one keyword off each item that has it.
    RemoveKeyword(String),
    IncludeInExport(bool),
    IndentAssist(IndentAssist),
    /// Locks a document's or folder's text, or unlocks it.
    Locked(bool),
    ModeLock(Option<super::WritingMode>),
    Target(Option<DocumentTarget>),
    Defaults(super::DocumentDefaults),
    /// Gives each item a target of this many characters, keeping its upper
    /// limit where that is at or above the target. 0 clears the target.
    TargetChars(usize),
    /// Changes the upper limit of each existing target without creating one.
    TargetMax(Option<usize>),
    /// Converts a folder to a document or back. Only those two kinds
    /// convert, and nothing else about the item changes.
    Kind(ItemKind),
    /// Sets or clears a project-defined custom field.
    Custom { field: String, value: Option<CustomValue> },
    /// Marks a root or folder so that the documents below it are name
    /// pages, or takes the mark off.
    RecogniseNames(bool),
    /// Gives a page its off switch, reading and aliases, tidied as the
    /// file is when read.
    Names(PageNames),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropAt {
    Before,
    Into,
    After,
}

impl DropAt {
    /// A row that can only take the dragged items as siblings.
    pub fn beside(fraction: f32) -> DropAt {
        if fraction < 0.5 { DropAt::Before } else { DropAt::After }
    }

    /// The zone of a row the pointer is in, `fraction` of the way down it.
    /// A row that can hold items takes them in its middle half; a top-level
    /// folder takes ordinary items anywhere.
    pub fn at(fraction: f32, can_hold: bool, root: bool) -> DropAt {
        if root {
            DropAt::Into
        } else if !can_hold {
            Self::beside(fraction)
        } else if fraction < 0.25 {
            DropAt::Before
        } else if fraction > 0.75 {
            DropAt::After
        } else {
            DropAt::Into
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Text {
    Body(Document),
    Plain(String),
}

impl Text {
    pub(super) fn content(&self) -> Content {
        match self {
            Text::Body(doc) => Content::Text { doc: doc.clone(), blank: Vec::new() },
            Text::Plain(s) if s.is_empty() => Content::Absent,
            Text::Plain(s) => Content::Bytes(Arc::new(s.clone().into_bytes())),
        }
    }
}

/// What a command, an undo or a redo did, so that the tree can show it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// The item the command was about: for a split, the new document.
    pub subject: Option<ItemId>,
    /// Every item that changed.
    pub items: Vec<ItemId>,
    /// The texts it wrote. A document open in a pane takes its new text from
    /// here and starts a fresh history; the files hold them already.
    pub texts: Vec<(ItemId, TextKind, Text)>,
    pub comments: Vec<(ItemId, Vec<Comment>)>,
    /// Items skipped by Replace in project because their anchors cannot be read.
    pub unreadable_comments: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ValueKind {
    Label,
    Status,
    Keyword,
}

/// What is written on a document now, wherever that is: on the screen, on its
/// way to the disk, or in its files.
#[derive(Clone, Debug)]
pub struct DocumentTexts {
    pub body: Document,
    pub comments: AnchoredComments,
    pub synopsis: String,
    pub notes: String,
}

/// One item's part in a replace in project: its title, as the writer saw it
/// and after, and each text it changes, as (kind, text seen, text after).
#[derive(Clone, Debug)]
pub struct Replacement {
    pub id: ItemId,
    pub title: Option<(String, String)>,
    pub texts: Vec<(TextKind, Text, Text)>,
    pub(crate) body_edits: crate::search::BodyEdits,
}

impl Replacement {
    pub fn new(id: ItemId, title: Option<(String, String)>, texts: Vec<(TextKind, Text, Text)>) -> Self {
        Self { id, title, texts, body_edits: Default::default() }
    }
}

const DEPTH: usize = 200;

enum Target {
    State(Box<Item>),
    Trash,
}

struct Restore {
    id: ItemId,
    /// The item as the command left it; undo is refused once it differs.
    expect: Box<Item>,
    target: Target,
}

struct TextRestore {
    id: ItemId,
    kind: TextKind,
    expect: Text,
    target: Text,
}

struct MemberRestore {
    collection: String,
    expect: Vec<ItemId>,
    target: Vec<ItemId>,
}

struct Entry {
    id: u64,
    subject: Option<ItemId>,
    restores: Vec<Restore>,
    members: Vec<MemberRestore>,
    texts: Vec<TextRestore>,
    comments: Vec<CommentEdit>,
}

struct CommentEdit {
    id: ItemId,
    before: Vec<Comment>,
    after: Vec<Comment>,
}

impl CommentEdit {
    fn guard(id: &ItemId, notes: Vec<Comment>) -> Self {
        Self { id: id.clone(), before: notes.clone(), after: notes }
    }

    fn update(id: &ItemId, notes: AnchoredComments, after: Vec<Comment>) -> Self {
        if notes.current == after {
            Self::guard(id, notes.into_stored())
        } else {
            Self { id: id.clone(), before: notes.into_stored(), after }
        }
    }
}

#[derive(Default)]
pub(super) struct History {
    undo: VecDeque<Entry>,
    redo: Vec<Entry>,
    made: u64,
}

/// What a transaction changed, each as it was before: items, and the raw
/// member lists of manual collections.
#[derive(Default)]
pub(super) struct Touched {
    pub(super) items: Vec<(ItemId, Option<Item>)>,
    pub(super) members: Vec<(String, Vec<ItemId>)>,
    comments: Vec<CommentEdit>,
}

impl Touched {
    pub(super) fn is_empty(&self) -> bool {
        self.items.is_empty() && self.members.is_empty() && self.comments.is_empty()
    }

    fn updated_comments(&self) -> Vec<(ItemId, Vec<Comment>)> {
        self.comments.iter().filter(|c| c.before != c.after).map(|c| (c.id.clone(), c.after.clone())).collect()
    }
}

impl Project {

    pub(super) fn item_mut(&mut self, id: &ItemId) -> Option<&mut Item> {
        self.touch(id);
        self.items.get_mut(id)
    }

    fn insert_item(&mut self, it: Item) {
        self.touch(&it.id);
        self.items.insert(it.id.clone(), it);
    }

    fn touch(&mut self, id: &ItemId) {
        let Some(tx) = &mut self.tx else {
            debug_assert!(false, "item changed outside a transaction");
            return;
        };
        if !tx.items.iter().any(|(t, _)| t == id) {
            tx.items.push((id.clone(), self.items.get(id).cloned()));
        }
    }

    /// The raw member list of manual collection `id`, trashed members
    /// included, for a transaction to change.
    pub(super) fn manual_members_mut(&mut self, id: &str) -> Result<&mut Vec<ItemId>, StoreError> {
        let col = self.collections.collections.iter_mut().find(|c| c.id == id).ok_or(StoreError::UnknownValue)?;
        let CollectionKind::Manual { items } = &mut col.kind else {
            return Err(StoreError::CannotHold);
        };
        match &mut self.tx {
            Some(tx) if !tx.members.iter().any(|(c, _)| c == id) => tx.members.push((id.to_string(), items.clone())),
            Some(_) => {}
            None => debug_assert!(false, "collection changed outside a transaction"),
        }
        Ok(items)
    }

    pub(super) fn command<R>(
        &mut self,
        subject: Option<ItemId>,
        f: impl FnOnce(&mut Self) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        let (value, changed) = self.run(f)?;
        self.record(subject, changed);
        Ok(value)
    }

    pub(super) fn run<R>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<R, StoreError>,
    ) -> Result<(R, Touched), StoreError> {
        let (v, changed) = self.transact(f)?;
        if !changed.is_empty() {
            let op = Operation::journaled(&self.root, "items");
            self.write_changed(op, &changed, &[]);
        }
        Ok((v, changed))
    }

    pub(super) fn transact<R>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<R, StoreError>,
    ) -> Result<(R, Touched), StoreError> {
        assert!(self.tx.is_none(), "nested transaction");
        self.tx = Some(Touched::default());
        let r = f(self);
        let touched = self.tx.take().unwrap_or_default();
        let changed = Touched {
            comments: touched.comments,
            items: touched
                .items
                .into_iter()
                .filter(|(id, before)| match (before, self.items.get(id)) {
                    (Some(b), Some(a)) => b.to_toml() != a.to_toml(),
                    _ => true,
                })
                .collect(),
            members: touched
                .members
                .into_iter()
                .filter(|(id, before)| self.manual_items(id) != Some(before.as_slice()))
                .collect(),
        };
        match r {
            Ok(v) => {
                if !changed.is_empty() {
                    self.revision += 1;
                }
                self.rebuild_children();
                Ok((v, changed))
            }
            Err(e) => {
                for (id, before) in changed.items.into_iter().rev() {
                    match before {
                        Some(it) => self.items.insert(id, it),
                        None => self.items.remove(&id),
                    };
                }
                for (id, before) in changed.members {
                    if let Some(col) = self.collections.collections.iter_mut().find(|c| c.id == id) {
                        col.kind = CollectionKind::Manual { items: before };
                    }
                }
                self.rebuild_children();
                Err(e)
            }
        }
    }

    pub(super) fn write_changed(&mut self, mut op: Operation, changed: &Touched, texts: &[(ItemId, TextKind, Text)]) {
        for edit in &changed.comments {
            let path = self.item_dir(&edit.id).join(super::COMMENTS_FILE);
            let bytes = || Content::Bytes(Arc::new(comments::to_toml(&edit.after).into_bytes()));
            if !self.files.contains_key(&edit.id) {
                if !edit.after.is_empty() {
                    op.create_file(path, bytes());
                }
            } else if edit.before != edit.after {
                if edit.after.is_empty() {
                    op.remove(path);
                } else {
                    op.write(path, Folder::Item { create: true }, bytes());
                }
            }
        }
        self.tree_steps(&mut op, changed, texts);
        if op.is_empty() && changed.items.len() <= 1 && op.name() == "items" {
            self.save_index();
        } else {
            self.commit_tree(op);
        }
    }
    fn entry(&mut self, subject: Option<ItemId>, changed: Touched, texts: Vec<(ItemId, TextKind, Text, Text)>) -> Entry {
        let restores = changed
            .items
            .into_iter()
            .map(|(id, before)| Restore {
                expect: Box::new(self.items[&id].clone()),
                target: before.map_or(Target::Trash, |b| Target::State(Box::new(b))),
                id,
            })
            .collect();
        let members = changed
            .members
            .into_iter()
            .map(|(collection, before)| MemberRestore {
                expect: self.manual_items(&collection).unwrap_or_default().to_vec(),
                target: before,
                collection,
            })
            .collect();
        let texts = texts
            .into_iter()
            .map(|(id, kind, before, after)| TextRestore { id, kind, expect: after, target: before })
            .collect();
        self.history.made += 1;
        Entry { id: self.history.made, subject, restores, members, texts, comments: changed.comments }
    }

    pub(super) fn record(&mut self, subject: Option<ItemId>, changed: Touched) {
        self.record_with_texts(subject, changed, Vec::new());
    }

    /// Applies `f` to every state of item `id` that undo or redo compares
    /// with or puts back, for a change made beneath the history rather than
    /// as a step of it, such as a new saved copy of a web page: undoing an
    /// earlier command then keeps the change instead of refusing, or
    /// putting back a state that no longer matches the item's files.
    pub(super) fn rebase_history(&mut self, id: &ItemId, f: impl Fn(&mut Item)) {
        for e in self.history.undo.iter_mut().chain(self.history.redo.iter_mut()) {
            for r in e.restores.iter_mut().filter(|r| r.id == *id) {
                f(&mut r.expect);
                if let Target::State(it) = &mut r.target {
                    f(it);
                }
            }
        }
    }

    fn record_with_texts(
        &mut self,
        subject: Option<ItemId>,
        changed: Touched,
        texts: Vec<(ItemId, TextKind, Text, Text)>,
    ) {
        if changed.is_empty() && texts.is_empty() {
            return;
        }
        let e = self.entry(subject, changed, texts);
        self.history.undo.push_back(e);
        if self.history.undo.len() > DEPTH {
            self.history.undo.pop_front();
        }
        self.history.redo.clear();
    }

    fn finish(
        &mut self,
        op: Operation,
        changed: Touched,
        undo: Vec<(ItemId, TextKind, Text, Text)>,
        mut done: Outcome,
    ) -> Outcome {
        done.comments = changed.updated_comments();
        self.write_changed(op, &changed, &done.texts);
        self.record_with_texts(done.subject.clone(), changed, undo);
        done
    }

    #[cfg(test)]
    pub fn undo(&mut self) -> Option<Result<Outcome, StoreError>> {
        self.undo_with(&|_, _| None)
    }

    #[cfg(test)]
    pub fn redo(&mut self) -> Option<Result<Outcome, StoreError>> {
        self.redo_with(&|_, _| None)
    }

    /// Undoes the last tree command. `current` gives the text of a document
    /// open in a pane, which may be newer than its file; for the rest the
    /// files are read.
    pub fn undo_with(&mut self, current: &dyn Fn(&ItemId, TextKind) -> Option<Text>) -> Option<Result<Outcome, StoreError>> {
        let e = self.history.undo.pop_back()?;
        Some(self.replay(e, current).map(|(opposite, outcome)| {
            self.history.redo.push(opposite);
            outcome
        }))
    }

    pub fn redo_with(&mut self, current: &dyn Fn(&ItemId, TextKind) -> Option<Text>) -> Option<Result<Outcome, StoreError>> {
        let e = self.history.redo.pop()?;
        Some(self.replay(e, current).map(|(opposite, outcome)| {
            self.history.undo.push_back(opposite);
            outcome
        }))
    }

    /// The command that undo would revert next, by a number no other
    /// command gets: it stays the same until that command is undone or
    /// another one is made.
    pub fn next_undo(&self) -> Option<u64> {
        self.history.undo.back().map(|e| e.id)
    }

    fn current_text(
        &self,
        id: &ItemId,
        kind: TextKind,
        current: &dyn Fn(&ItemId, TextKind) -> Option<Text>,
    ) -> Result<(Text, Option<Version>), StoreError> {
        if let Some(t) = current(id, kind) {
            return Ok((t, None));
        }
        let (text, version) = self.read_text(id, kind).map_err(|_| StoreError::TextUnavailable)?;
        if kind == TextKind::Body && version.not_utf8() {
            return Err(StoreError::NotUtf8);
        }
        Ok((text, Some(version)))
    }

    fn accept_last_before_commit<'a>(&self, versions: impl IntoIterator<Item = &'a Version>) -> Result<(), StoreError> {
        match versions.into_iter().any(|v| self.queue.accept(v) == Accepted::Stale) {
            true => Err(StoreError::Changed),
            false => Ok(()),
        }
    }

    /// Whether a command may put another body in place of an item's own.
    pub fn can_rewrite(&self, id: &ItemId) -> Result<(), StoreError> {
        match self.text_lock(id) {
            Some(crate::buffer::TextLock::Manual) => return Err(StoreError::Locked),
            Some(crate::buffer::TextLock::Trash) => return Err(StoreError::InTrash),
            None => {}
        }
        if self.is_not_utf8(id) {
            return Err(StoreError::NotUtf8);
        }
        Ok(())
    }

    fn replay(
        &mut self,
        e: Entry,
        current: &dyn Fn(&ItemId, TextKind) -> Option<Text>,
    ) -> Result<(Entry, Outcome), StoreError> {
        let changed = |r: &Restore| self.items.get(&r.id).is_none_or(|now| now.to_toml() != r.expect.to_toml());
        if e.restores.iter().any(changed)
            || e.members.iter().any(|m| self.manual_items(&m.collection) != Some(m.expect.as_slice()))
        {
            return Err(StoreError::Changed);
        }
        let mut read = Vec::new();
        for edit in &e.comments {
            let (now, version) = self.comments_file(&edit.id).read_list().map_err(|_| StoreError::TextUnavailable)?;
            if now != edit.after {
                return Err(StoreError::Changed);
            }
            read.push(version);
        }
        for t in &e.texts {
            let (now, version) = self.current_text(&t.id, t.kind, current)?;
            if now != t.expect {
                return Err(StoreError::Changed);
            }
            read.extend(version);
        }
        let texts = e
            .texts
            .iter()
            .filter(|t| t.expect != t.target)
            .map(|t| (t.id.clone(), t.kind, t.target.clone()))
            .collect::<Vec<_>>();
        for (id, kind, _) in &texts {
            if *kind == TextKind::Body {
                self.can_rewrite(id)?;
            }
        }
        self.accept_last_before_commit(&read)?;
        let ((), mut changed) = self.transact(|p| {
            for m in &e.members {
                *p.manual_members_mut(&m.collection)? = m.target.clone();
            }
            for r in e.restores.iter().rev() {
                if let Target::State(it) = &r.target
                    && let Some(cur) = p.item_mut(&r.id)
                {
                    *cur = (**it).clone();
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
        changed.comments =
            e.comments.into_iter().map(|c| CommentEdit { id: c.id, before: c.after, after: c.before }).collect();
        self.write_changed(Operation::journaled(&self.root, "undo"), &changed, &texts);
        let mut items: Vec<ItemId> = e.restores.iter().map(|r| r.id.clone()).collect();
        for t in &e.texts {
            if !items.contains(&t.id) {
                items.push(t.id.clone());
            }
        }
        let outcome =
            Outcome { subject: e.subject.clone(), items, texts, comments: changed.updated_comments(), ..Outcome::default() };
        let swapped = e.texts.into_iter().map(|t| (t.id, t.kind, t.expect, t.target)).collect();
        Ok((self.entry(e.subject, changed, swapped), outcome))
    }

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

    fn siblings(&self, parent: &ItemId, moving: &[ItemId]) -> Vec<ItemId> {
        self.children(parent).iter().filter(|c| !moving.contains(c)).cloned().collect()
    }

    fn alloc_keys(&mut self, parent: &ItemId, idx: usize, k: usize, moving: &[ItemId]) -> Vec<String> {
        let sibs = self.siblings(parent, moving);
        let key = |id: &ItemId| self.items[id].order.as_str();
        let lo = idx.checked_sub(1).map(|i| key(&sibs[i]));
        if let Some(keys) = order::between_many(lo, sibs.get(idx).map(key), k) {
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

    fn top_level(&self, ids: &[ItemId]) -> Result<Vec<ItemId>, StoreError> {
        if ids.iter().any(|id| !self.items.contains_key(id)) {
            return Err(StoreError::NoSuchItem);
        }
        let mut out = self.in_tree_order(ids);
        let all = out.clone();
        out.retain(|id| !all.iter().any(|a| a != id && self.is_within(id, a)));
        Ok(out)
    }

    /// Items in tree order, each once, leaving out any that do not exist.
    pub fn in_tree_order(&self, ids: &[ItemId]) -> Vec<ItemId> {
        let mut v: Vec<ItemId> = Vec::new();
        for id in ids {
            if self.items.contains_key(id) && !v.contains(id) {
                v.push(id.clone());
            }
        }
        v.sort_by_cached_key(|id| self.tree_path(id));
        v
    }

    fn tree_path(&self, id: &ItemId) -> Vec<usize> {
        let mut path = Vec::new();
        for it in std::iter::once(id).chain(self.ancestors(id)).filter_map(|key| self.items.get(key)) {
            match &it.parent {
                Some(p) => path.push(self.children(p).iter().position(|c| *c == it.id).unwrap_or(usize::MAX)),
                None => path.push(self.roots().iter().position(|r| *r == it.id).unwrap_or(usize::MAX)),
            }
        }
        path.reverse();
        path
    }

    fn check_container(&self, parent: &ItemId, kinds: impl IntoIterator<Item = ItemKind>) -> Result<(), StoreError> {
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

    /// Whether an item of `kind` can go at `place`, and why not.
    pub fn check_place(&self, kind: ItemKind, place: &Place) -> Result<(), StoreError> {
        let (parent, _) = self.locate(place, &[])?;
        self.check_container(&parent, [kind])
    }

    pub fn create_item(&mut self, kind: ItemKind, title: &str, place: Place) -> Result<ItemId, StoreError> {
        if kind == ItemKind::Text {
            return self.create_document(title, place, TemplateDefault::Inherit, None);
        }
        let (id, changed) = self.run(|p| p.create_in(kind, title, &place))?;
        self.record(Some(id.clone()), changed);
        Ok(id)
    }

    /// Creates a name page titled `title`, with `names`, last in `folder`,
    /// as one step that undo takes back whole.
    pub fn create_name_page(&mut self, folder: &ItemId, title: &str, names: PageNames) -> Result<ItemId, StoreError> {
        self.create_document(title, Place::LastIn(folder.clone()), TemplateDefault::Inherit, Some(names))
    }

    pub fn default_template_at(&self, place: &Place) -> Result<TemplateDefault, StoreError> {
        let (parent, _) = self.locate(place, &[])?;
        Ok(self.document_defaults(&parent).template)
    }

    pub fn create_document(
        &mut self,
        title: &str,
        place: Place,
        template: TemplateDefault,
        names: Option<PageNames>,
    ) -> Result<ItemId, StoreError> {
        let (parent, _) = self.locate(&place, &[])?;
        let defaults = self.document_defaults(&parent);
        let key = template.key().or(defaults.template.key()).unwrap_or("blank");
        let seed = self.document_template(key).ok_or(StoreError::UnknownValue)?;
        let (id, changed) = self.transact(|p| {
            let id = p.create_in(ItemKind::Text, title, &place)?;
            let it = p.item_mut(&id).ok_or(StoreError::NoSuchItem)?;
            seed.apply(it, defaults.target);
            if let Some(names) = names {
                p.set_meta_in(std::slice::from_ref(&id), &MetaChange::Names(names))?;
            }
            Ok(id)
        })?;
        let done = Outcome {
            subject: Some(id.clone()),
            items: vec![id.clone()],
            texts: seed.texts(&id),
            ..Outcome::default()
        };
        self.finish(Operation::journaled(&self.root, "items"), changed, vec![], done);
        Ok(id)
    }

    pub(super) fn create_in(&mut self, kind: ItemKind, title: &str, place: &Place) -> Result<ItemId, StoreError> {
        if kind == ItemKind::Root {
            return Err(StoreError::Root);
        }
        let (parent, idx) = self.locate(place, &[])?;
        self.check_container(&parent, [kind])?;
        let key = self.alloc_keys(&parent, idx, 1, &[]).remove(0);
        let it = Item::new(self.allocate_id(kind), kind, title, Some(parent), key);
        let id = it.id.clone();
        self.insert_item(it);
        self.rebuild_children();
        Ok(id)
    }

    /// Renames an item. The fixed roots keep their names.
    pub fn rename(&mut self, id: &ItemId, title: &str) -> Result<(), StoreError> {
        self.set_meta(std::slice::from_ref(id), MetaChange::Title(title.to_string()))
    }

    /// Applies one property change to every item in `ids` as one command.
    pub fn set_meta(&mut self, ids: &[ItemId], change: MetaChange) -> Result<(), StoreError> {
        self.command(ids.first().cloned(), |p| p.set_meta_in(ids, &change))
    }

    pub(super) fn set_meta_in(&mut self, ids: &[ItemId], change: &MetaChange) -> Result<(), StoreError> {
        let m = &self.manifest;
        let known = match change {
            MetaChange::Defaults(d) => d.template.key().is_none_or(|key| self.has_template(key)),
            MetaChange::Label(Some(l)) => m.label(l).is_some(),
            MetaChange::Status(Some(s)) => m.status(s).is_some(),
            MetaChange::AddKeyword(k) => m.keyword(k).is_some(),
            MetaChange::Custom { field, value } => match m.custom_field(field) {
                None => false,
                Some(cf) => match value {
                    None => true,
                    Some(v) => match (&cf.kind, v) {
                        (CustomFieldKind::Text, CustomValue::Text(_))
                        | (CustomFieldKind::Number, CustomValue::Number(_))
                        | (CustomFieldKind::Date, CustomValue::Date(_))
                        | (CustomFieldKind::Checkbox, CustomValue::Checkbox(_)) => true,
                        (CustomFieldKind::Choice(opts), CustomValue::Choice(opt_id)) => {
                            opts.iter().any(|o| o.id == *opt_id)
                        }
                        _ => false,
                    },
                },
            },
            _ => true,
        };
        if !known {
            return Err(StoreError::UnknownValue);
        }
        for id in ids {
            if matches!(change, MetaChange::Title(_)) && self.is_fixed_root(id) {
                return Err(StoreError::FixedRoot);
            }
            if let MetaChange::Kind(k) = change {
                let from = self.items.get(id).ok_or(StoreError::NoSuchItem)?.kind;
                if !k.has_text() || !from.has_text() {
                    return Err(StoreError::NotText);
                }
            }
            if matches!(change, MetaChange::Locked(_) | MetaChange::ModeLock(_)) && !self.is_document(id) {
                return Err(StoreError::NotText);
            }
            if matches!(change, MetaChange::Portraits(_)) && !self.is_reference_folder(id) {
                return Err(StoreError::CannotHold);
            }
            let it = self.item_mut(id).ok_or(StoreError::NoSuchItem)?;
            match change.clone() {
                MetaChange::Defaults(d) if matches!(it.kind, ItemKind::Folder | ItemKind::Root) => it.defaults = d,
                MetaChange::Defaults(_) => return Err(StoreError::CannotHold),
                MetaChange::Title(t) => it.title = t,
                MetaChange::Icon(icon) => it.icon = icon,
                MetaChange::Portraits(show) => it.portraits = show,
                MetaChange::Label(l) => it.label = l,
                MetaChange::Status(s) => it.status = s,
                MetaChange::AddKeyword(k) => {
                    if !it.keywords.contains(&k) {
                        it.keywords.push(k);
                    }
                }
                MetaChange::RemoveKeyword(k) => it.keywords.retain(|x| *x != k),
                MetaChange::IncludeInExport(v) => it.include_in_export = v,
                MetaChange::IndentAssist(v) => it.indent_assist = v,
                MetaChange::Locked(v) => it.locked = v,
                MetaChange::ModeLock(mode) => it.mode_lock = mode,
                MetaChange::Target(t) => it.target = t,
                MetaChange::TargetChars(n) => {
                    it.target = DocumentTarget::new(n, it.target.and_then(DocumentTarget::max_chars))
                }
                MetaChange::TargetMax(max) => {
                    it.target = it.target.and_then(|t| DocumentTarget::new(t.chars(), max))
                }
                MetaChange::Kind(k) => it.kind = k,
                MetaChange::Custom { field, value } => match value {
                    None => {
                        it.custom.remove(&field);
                    }
                    Some(CustomValue::Text(s)) => {
                        let single_line = s.replace("\r\n", " ").replace(['\r', '\n'], " ");
                        if single_line.trim().is_empty() {
                            it.custom.remove(&field);
                        } else {
                            it.custom.insert(field, CustomScalar::Str(single_line));
                        }
                    }
                    Some(CustomValue::Number(n)) => {
                        it.custom.insert(field, CustomScalar::Number(n));
                    }
                    Some(CustomValue::Date(d)) => {
                        it.custom.insert(field, CustomScalar::Date(d));
                    }
                    Some(CustomValue::Checkbox(false)) => {
                        it.custom.remove(&field);
                    }
                    Some(CustomValue::Checkbox(true)) => {
                        it.custom.insert(field, CustomScalar::Bool(true));
                    }
                    Some(CustomValue::Choice(opt_id)) => {
                        it.custom.insert(field, CustomScalar::Str(opt_id));
                    }
                },
                MetaChange::RecogniseNames(v) => it.recognise_names = v,
                MetaChange::Names(n) => it.names = n.tidy(),
            }
        }
        Ok(())
    }

    /// Moves items, with their descendants, to `place`. Items
    /// inside another moved item move with it; the rest keep their tree order.
    /// An item moved out of the trash is restored there.
    pub fn move_items(&mut self, ids: &[ItemId], place: Place) -> Result<(), StoreError> {
        self.command(ids.first().cloned(), |p| p.move_in(ids, &place))
    }

    pub fn set_card_positions(&mut self, container: &str, positions: &[(ItemId, CardPos)]) -> Result<(), StoreError> {
        self.command(positions.first().map(|(id, _)| id.clone()), |p| {
            for (id, pos) in positions {
                let it = p.item_mut(id).ok_or(StoreError::NoSuchItem)?;
                it.card_boards.entry(container.to_string()).or_default().pos = Some(*pos);
            }
            Ok(())
        })
    }

    /// Reversing edits both source items in a single undo step. Never
    /// overwrite a separate arrow already going in the other direction.
    pub fn change_card_link(
        &mut self,
        board: &str,
        from: &ItemId,
        to: &ItemId,
        change: CardLinkChange,
    ) -> Result<(), StoreError> {
        if from == to || board.trim().is_empty() {
            return Err(StoreError::BadPlace);
        }
        self.command(None, |p| {
            let dest = p.item(to).ok_or(StoreError::NoSuchItem)?;
            let opposite = dest.card_link(board, from).is_some();
            let source = p.item_mut(from).ok_or(StoreError::NoSuchItem)?;
            match change {
                CardLinkChange::Set(label) => source.set_card_link(board, to, Some(&label)),
                CardLinkChange::Remove => source.set_card_link(board, to, None),
                CardLinkChange::Reverse => {
                    let Some(link) = source.card_link(board, to) else { return Ok(()) };
                    if opposite {
                        return Err(StoreError::Changed);
                    }
                    let label = link.label.clone();
                    source.set_card_link(board, to, None);
                    p.item_mut(to).ok_or(StoreError::NoSuchItem)?.set_card_link(board, from, Some(&label));
                }
            }
            Ok(())
        })
    }

    /// Reorders every direct child of `parent` to match `order`.
    pub fn reorder_children(&mut self, parent: &ItemId, order: &[ItemId]) -> Result<(), StoreError> {
        self.command(order.first().cloned(), |p| {
            if !p.items.contains_key(parent) {
                return Err(StoreError::NoSuchItem);
            }
            if p.in_trash(parent) {
                return Err(StoreError::InTrash);
            }
            let current = p.children(parent);
            if order.len() != current.len() {
                return Err(StoreError::Changed);
            }
            let expected: HashSet<&ItemId> = current.iter().collect();
            let mut seen: HashSet<&ItemId> = HashSet::with_capacity(order.len());
            for id in order {
                if !expected.contains(id) || !seen.insert(id) {
                    return Err(StoreError::Changed);
                }
            }
            if order == current {
                return Ok(());
            }
            let keys = order::spread(order.len());
            for (id, key) in order.iter().zip(keys) {
                if let Some(it) = p.item_mut(id) {
                    it.order = key;
                }
            }
            Ok(())
        })
    }

    /// Moves `ids` (when `place` is given) and applies `changes` in one atomic,
    /// single-undo transaction.
    pub fn move_and_set_meta(
        &mut self,
        ids: &[ItemId],
        place: Option<Place>,
        changes: &[MetaChange],
    ) -> Result<(), StoreError> {
        self.command(ids.first().cloned(), |p| {
            if let Some(place) = &place {
                p.move_in(ids, place)?;
            }
            for change in changes {
                p.set_meta_in(ids, change)?;
            }
            Ok(())
        })
    }

    pub(super) fn move_in(&mut self, ids: &[ItemId], place: &Place) -> Result<(), StoreError> {
        let moving = self.top_level(ids)?;
        if moving.is_empty() {
            return Ok(());
        }
        if moving.iter().any(|id| self.items[id].kind == ItemKind::Root) {
            if ids.iter().any(|id| self.items[id].kind != ItemKind::Root) {
                return Err(StoreError::Root);
            }
            return self.move_roots(&moving, place);
        }
        let (parent, idx) = self.locate(place, &moving)?;
        for id in &moving {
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

    fn move_roots(&mut self, moving: &[ItemId], place: &Place) -> Result<(), StoreError> {
        let trash = self.manifest.trash.clone();
        let (target, after) = match place {
            Place::Before(id) => (id, false),
            Place::After(id) => (id, *id != trash),
            _ => return Err(StoreError::Root),
        };
        if moving.contains(&trash) {
            return Err(StoreError::BadPlace);
        }
        let current = self.roots();
        let mut order: Vec<_> = current.iter().filter(|id| !moving.contains(id)).cloned().collect();
        let index = order.iter().position(|id| id == target).ok_or(StoreError::BadPlace)? + usize::from(after);
        order.splice(index..index, moving.iter().cloned());
        if order != current {
            for (position, id) in order.iter().enumerate() {
                self.item_mut(id).unwrap().root_position = Some(position);
            }
        }
        Ok(())
    }

    /// The place items dropped on `target` go: beside it, or into it
    /// at the end. Dropped after an expanded item with children, they go
    /// first among those children, which is where the line is drawn.
    pub fn drop_place(&self, target: &ItemId, at: DropAt, expanded: bool) -> Option<Place> {
        let it = self.items.get(target)?;
        let has_children = !self.children(target).is_empty();
        Some(match at {
            _ if it.parent.is_none() => Place::LastIn(target.clone()),
            DropAt::Into if it.kind.can_have_children() => Place::LastIn(target.clone()),
            DropAt::Into => return None,
            DropAt::After if expanded && has_children => Place::FirstIn(target.clone()),
            DropAt::After => Place::After(target.clone()),
            DropAt::Before => Place::Before(target.clone()),
        })
    }

    /// The place a keyboard move takes an item to, if it can move.
    pub fn nudge_place(&self, id: &ItemId, nudge: Nudge) -> Option<Place> {
        let parent = self.items.get(id)?.parent.as_ref();
        let roots;
        let sibs = if let Some(parent) = parent {
            self.children(parent)
        } else {
            roots = self.roots_without_trash();
            &roots
        };
        let i = sibs.iter().position(|s| s == id)?;
        match nudge {
            Nudge::Up => i.checked_sub(1).map(|j| Place::Before(sibs[j].clone())),
            Nudge::Down => sibs.get(i + 1).map(|s| Place::After(s.clone())),
            Nudge::Indent => parent.and(i.checked_sub(1)).map(|j| Place::LastIn(sibs[j].clone())),
            Nudge::Outdent => {
                let parent = parent?;
                self.items[parent].parent.as_ref().map(|_| Place::After(parent.clone()))
            }
        }
    }

    /// The place that takes a top-level folder to the `gap`th gap between the
    /// folders as they stand, the first being above them all. None where it
    /// would stay where it is, and for the trash, which isn't one of them.
    pub fn root_place(&self, id: &ItemId, gap: usize) -> Option<Place> {
        let folders = self.roots_without_trash();
        let from = folders.iter().position(|r| r == id)?;
        if gap == from || gap == from + 1 {
            return None;
        }
        match folders.get(gap) {
            Some(next) => Some(Place::Before(next.clone())),
            None => folders.last().map(|last| Place::After(last.clone())),
        }
    }

    /// Moves items to the trash with their descendants. The trash
    /// remembers where each came from.
    pub fn move_to_trash(&mut self, ids: &[ItemId]) -> Result<(), StoreError> {
        self.command(ids.first().cloned(), |p| p.trash_in(ids))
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
        let deleted = Some(Timestamp::now());
        for (id, key) in moving.iter().zip(keys) {
            let it = self.item_mut(id).unwrap();
            let from_parent = it.parent.replace(trash.clone()).ok_or(StoreError::Root)?;
            let from_order = std::mem::replace(&mut it.order, key);
            it.trash = Some(TrashInfo { from_parent, from_order, deleted });
        }
        self.rebuild_children();
        Ok(())
    }

    /// Restore the selection as one tree step, falling back to Research
    /// when an item's original parent is gone.
    pub fn restore_from_trash(&mut self, ids: &[ItemId]) -> Result<(), StoreError> {
        self.command(ids.first().cloned(), |p| {
            for id in p.top_level(ids)? {
                p.restore_in(&id)?;
            }
            Ok(())
        })
    }

    pub(super) fn restore_in(&mut self, id: &ItemId) -> Result<(), StoreError> {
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

    /// Splits a document at `at`: the text from `at` on moves
    /// into a new document placed directly after it, at the same level,
    /// titled `title`. `current` is the document's text now. An automatic
    /// snapshot is taken first; the new document's text is written
    /// before the original is shortened. The outcome's subject is
    /// the new document.
    pub fn split(
        &mut self,
        id: &ItemId,
        current: &Document,
        notes: AnchoredComments,
        at: Pos,
        title: &str,
    ) -> Result<Outcome, StoreError> {
        let it = self.items.get(id).ok_or(StoreError::NoSuchItem)?;
        if !it.kind.has_text() {
            return Err(StoreError::NotText);
        }
        if self.in_trash(id) {
            return Err(StoreError::InTrash);
        }
        let kind = it.kind;
        let include = it.include_in_export;
        self.can_rewrite(id)?;
        if self.comments_file(id).is_damaged() {
            return Err(StoreError::TextUnavailable);
        }
        let at = current.clamp(at);
        let (head, tail, tail_start) = split_at(current, at);
        let (new, mut changed) = self.transact(|p| {
            let new = p.create_in(kind, title, &Place::After(id.clone()))?;
            p.item_mut(&new).unwrap().include_in_export = include;
            Ok(new)
        })?;
        let (mut moved, mut kept): (Vec<_>, Vec<_>) =
            notes.current.iter().cloned().partition(|c| c.start >= tail_start);
        for c in &mut moved {
            for pos in [&mut c.start, &mut c.end] {
                pos.para -= tail_start.para;
                if pos.para == 0 {
                    pos.off -= tail_start.off;
                }
            }
            if c.start.para == 0 && tail_start.off > 0 && matches!(c.kind, comments::Kind::Illustration(_)) {
                c.quote = comments::extract_quote(&tail, c.range());
            }
        }
        for c in &mut kept {
            if c.end > head.end() {
                c.end = head.end();
                c.start = c.start.min(c.end);
                c.quote = comments::extract_quote(&head, c.range());
            }
        }
        comments::sort_comments(&mut kept);
        changed.comments.push(CommentEdit::update(id, notes, kept));
        changed.comments.push(CommentEdit::guard(&new, moved));
        let mut op = Operation::journaled(&self.root, "split");
        let original = self.items[id].title.clone();
        self.snapshot_steps(&mut op, id, current, SnapshotKind::Auto, &original, Some(Reason::Split));
        let texts = vec![
            (new.clone(), TextKind::Body, Text::Body(tail.clone())),
            (id.clone(), TextKind::Body, Text::Body(head.clone())),
        ];
        let items = changed.items.iter().map(|(i, _)| i.clone()).collect();
        let mut undo = vec![(id.clone(), TextKind::Body, Text::Body(current.clone()), Text::Body(head))];
        for (kind, text) in [
            (TextKind::Body, Text::Body(tail)),
            (TextKind::Notes, Text::Plain(String::new())),
            (TextKind::Synopsis, Text::Plain(String::new())),
        ] {
            undo.push((new.clone(), kind, text.clone(), text));
        }
        Ok(self.finish(op, changed, undo, Outcome { subject: Some(new), items, texts, ..Outcome::default() }))
    }

    /// The documents a merge of `ids` joins, in tree order, the survivor
    /// first. One document merges with its next sibling.
    pub fn merge_plan(&self, ids: &[ItemId]) -> Result<Vec<ItemId>, StoreError> {
        let mut plan = self.top_level(ids)?;
        if plan.len() != ids.iter().collect::<std::collections::HashSet<_>>().len() {
            return Err(StoreError::NotSiblings);
        }
        if let [one] = plan.as_slice() {
            let parent = self.items[one].parent.clone().ok_or(StoreError::Root)?;
            let sibs = self.children(&parent);
            let i = sibs.iter().position(|s| s == one).ok_or(StoreError::NoSuchItem)?;
            plan.push(sibs.get(i + 1).cloned().ok_or(StoreError::NothingToMerge)?);
        }
        if plan.len() < 2 {
            return Err(StoreError::NothingToMerge);
        }
        let parent = self.items[&plan[0]].parent.clone();
        for id in &plan {
            let it = &self.items[id];
            if !it.kind.has_text() {
                return Err(StoreError::NotText);
            }
            if it.parent != parent {
                return Err(StoreError::NotSiblings);
            }
            if self.in_trash(id) {
                return Err(StoreError::InTrash);
            }
        }
        for id in &plan {
            self.can_rewrite(id)?;
            if self.items[id].include_in_export != self.items[&plan[0]].include_in_export {
                return Err(StoreError::MixedExport);
            }
        }
        Ok(plan)
    }

    /// Merges the documents of `plan` into the first. Texts are
    /// joined with one blank line between them, keywords are united, and the
    /// others' children move to the end of the survivor's; the others, now
    /// empty of children, go to the trash with their texts unchanged. An
    /// automatic snapshot of every document is taken first.
    ///
    /// `texts` are the documents' texts now, in the order of `plan`. No file
    /// is read here.
    pub fn merge_with(&mut self, plan: &[ItemId], texts: Vec<DocumentTexts>) -> Result<Outcome, StoreError> {
        if self.merge_plan(plan)? != plan || texts.len() != plan.len() {
            return Err(StoreError::Changed);
        }
        let (mut bodies, mut synopses, mut notes, mut anchors) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for t in texts {
            bodies.push(t.body);
            synopses.push(t.synopsis);
            notes.push(t.notes);
            anchors.push(t.comments);
        }
        let survivor = plan[0].clone();
        let ((), mut changed) = self.transact(|p| {
            let mut keywords = p.items[&survivor].keywords.clone();
            for id in &plan[1..] {
                for k in &p.items[id].keywords {
                    if !keywords.contains(k) {
                        keywords.push(k.clone());
                    }
                }
            }
            p.item_mut(&survivor).ok_or(StoreError::NoSuchItem)?.keywords = keywords;
            let children: Vec<ItemId> = plan[1..].iter().flat_map(|id| p.children(id).to_vec()).collect();
            p.move_in(&children, &Place::LastIn(survivor.clone()))?;
            p.trash_in(&plan[1..])
        })?;
        let mut op = Operation::journaled(&self.root, "merge");
        for (id, body) in plan.iter().zip(&bodies) {
            let title = self.items[id].title.clone();
            self.snapshot_steps(&mut op, id, body, SnapshotKind::Auto, &title, Some(Reason::Merge));
        }
        let (body, combined) = join_bodies(&bodies, &anchors);
        changed.comments.push(CommentEdit::update(&survivor, std::mem::take(&mut anchors[0]), combined));
        let mut texts = vec![(survivor.clone(), TextKind::Body, Text::Body(body.clone()))];
        let mut undo = vec![(survivor.clone(), TextKind::Body, Text::Body(bodies[0].clone()), Text::Body(body))];
        for (i, id) in plan.iter().enumerate().skip(1) {
            changed.comments.push(CommentEdit::guard(id, std::mem::take(&mut anchors[i]).into_stored()));
            for (kind, text) in [
                (TextKind::Body, Text::Body(bodies[i].clone())),
                (TextKind::Synopsis, Text::Plain(synopses[i].clone())),
                (TextKind::Notes, Text::Plain(notes[i].clone())),
            ] {
                undo.push((id.clone(), kind, text.clone(), text));
            }
        }
        for (kind, parts) in [(TextKind::Synopsis, &synopses), (TextKind::Notes, &notes)] {
            let joined = if kind == TextKind::Notes && parts.iter().any(|s| {
                s.contains(crate::memos::SEPARATOR) || !crate::memos::parse(s).images.is_empty()
            }) {
                parts.iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(crate::memos::SEPARATOR)
            } else {
                join_plain(parts)
            };
            if joined != parts[0] {
                texts.push((survivor.clone(), kind, Text::Plain(joined.clone())));
                undo.push((survivor.clone(), kind, Text::Plain(parts[0].clone()), Text::Plain(joined)));
            }
        }
        let items = changed.items.iter().map(|(i, _)| i.clone()).collect();
        Ok(self.finish(op, changed, undo, Outcome { subject: Some(survivor), items, texts, ..Outcome::default() }))
    }

    /// Adds a label, status or keyword with a fresh ID and returns the ID.
    pub fn add_value(&mut self, kind: ValueKind, name: &str, color: &str) -> String {
        let prefix = match kind {
            ValueKind::Label => "label",
            ValueKind::Status => "status",
            ValueKind::Keyword => "keyword",
        };
        let id = naming::key(prefix, name, self.manifest.values(kind).into_iter().map(|v| v.0));
        let (name, color, id2) = (name.to_string(), color.to_string(), id.clone());
        self.update_manifest(move |m| match kind {
            ValueKind::Label => m.labels.push(super::Label { id: id2, name, color }),
            ValueKind::Status => m.statuses.push(super::Status { id: id2, name }),
            ValueKind::Keyword => m.keywords.push(super::Keyword { id: id2, name, color }),
        });
        id
    }

    /// How many items have each label, status or keyword of `kind`, by ID.
    /// Items in the trash count: deleting or merging the value
    /// changes them too.
    pub fn value_usage(&self, kind: ValueKind) -> HashMap<String, usize> {
        let mut usage = HashMap::new();
        for it in self.items.values() {
            let used: &[String] = match kind {
                ValueKind::Label => it.label.as_slice(),
                ValueKind::Status => it.status.as_slice(),
                ValueKind::Keyword => &it.keywords,
            };
            for (i, v) in used.iter().enumerate() {
                if !used[..i].contains(v) {
                    *usage.entry(v.clone()).or_insert(0) += 1;
                }
            }
        }
        usage
    }

    /// Renames a label, status or keyword. Items name it
    /// by ID, so every item that has it shows the new name and only the
    /// manifest is written. A name another of its kind has is refused.
    pub fn rename_value(&mut self, kind: ValueKind, id: &str, name: &str) -> Result<(), StoreError> {
        let name = name.trim();
        self.value_exists(kind, id)?;
        if name.is_empty() {
            return Err(StoreError::EmptyName);
        }
        match self.manifest.value_named(kind, name) {
            Some(other) if other == id => return Ok(()),
            Some(_) => return Err(StoreError::NameTaken),
            None => {}
        }
        self.update_manifest(|m| {
            if let Some((n, _)) = m.value_mut(kind, id) {
                *n = name.to_string();
            }
        });
        if kind == ValueKind::Keyword {
            self.revision += 1;
        }
        Ok(())
    }

    /// Recolours a label or keyword to `color`, `#RRGGBB`.
    /// Statuses have no colour.
    pub fn recolor_value(&mut self, kind: ValueKind, id: &str, color: &str) -> Result<(), StoreError> {
        match self.manifest.values(kind).iter().find(|(v, _, _)| *v == id) {
            None | Some((_, _, None)) => return Err(StoreError::UnknownValue),
            Some((_, _, Some(c))) if *c == color => return Ok(()),
            Some(_) => {}
        }
        self.update_manifest(|m| {
            if let Some((_, Some(c))) = m.value_mut(kind, id) {
                *c = color.to_string();
            }
        });
        Ok(())
    }

    /// Moves a label, status or keyword to place `to` in its list; past the
    /// end is the end.
    pub fn move_value(&mut self, kind: ValueKind, id: &str, to: usize) -> Result<(), StoreError> {
        let values = self.manifest.values(kind);
        let from = values.iter().position(|(v, _, _)| *v == id).ok_or(StoreError::UnknownValue)?;
        let to = to.min(values.len() - 1);
        if from == to {
            return Ok(());
        }
        fn shift<T>(v: &mut Vec<T>, from: usize, to: usize) {
            let x = v.remove(from);
            v.insert(to, x);
        }
        self.update_manifest(|m| match kind {
            ValueKind::Label => shift(&mut m.labels, from, to),
            ValueKind::Status => shift(&mut m.statuses, from, to),
            ValueKind::Keyword => shift(&mut m.keywords, from, to),
        });
        Ok(())
    }

    /// Deletes a label, status or keyword: every item that has
    /// it loses it.
    pub fn remove_value(&mut self, kind: ValueKind, id: &str) -> Result<(), StoreError> {
        self.value_exists(kind, id)?;
        self.rewrite_users(
            kind,
            id,
            "remove_value",
            |it| match kind {
                ValueKind::Label => it.label = None,
                ValueKind::Status => it.status = None,
                ValueKind::Keyword => it.keywords.retain(|k| k != id),
            },
            |m| match kind {
                ValueKind::Label => m.labels.retain(|v| v.id != id),
                ValueKind::Status => m.statuses.retain(|v| v.id != id),
                ValueKind::Keyword => m.keywords.retain(|v| v.id != id),
            },
        )
    }

    /// Merges keyword `from` into keyword `into`: each item that has
    /// `from` has `into` in its place, once, and `from` is deleted.
    pub fn merge_keywords(&mut self, from: &str, into: &str) -> Result<(), StoreError> {
        self.value_exists(ValueKind::Keyword, from)?;
        self.value_exists(ValueKind::Keyword, into)?;
        if from == into {
            return Ok(());
        }
        for collection in &mut self.collections.collections {
            let CollectionKind::Rules { rules, .. } = &mut collection.kind else { continue };
            for rule in rules {
                if let Rule::Keywords(KeywordsRuleOp::Includes(id) | KeywordsRuleOp::NotIncludes(id)) = rule
                    && id == from
                {
                    *id = into.to_owned();
                }
            }
        }
        self.rewrite_users(
            ValueKind::Keyword,
            from,
            "merge_keywords",
            |it| {
                let at = it.keywords.iter().position(|k| k == from);
                it.keywords.retain(|k| k != from);
                if let Some(at) = at
                    && !it.keywords.iter().any(|k| k == into)
                {
                    it.keywords.insert(at, into.to_string());
                }
            },
            |m| m.keywords.retain(|v| v.id != from),
        )
    }

    fn value_exists(&self, kind: ValueKind, id: &str) -> Result<(), StoreError> {
        match self.manifest.values(kind).iter().any(|(v, _, _)| *v == id) {
            true => Ok(()),
            false => Err(StoreError::UnknownValue),
        }
    }

    fn rewrite_users(
        &mut self,
        kind: ValueKind,
        id: &str,
        name: &'static str,
        item: impl Fn(&mut Item),
        manifest: impl FnOnce(&mut Manifest),
    ) -> Result<(), StoreError> {
        let users: Vec<ItemId> = self
            .items
            .values()
            .filter(|it| match kind {
                ValueKind::Label => it.label.as_deref() == Some(id),
                ValueKind::Status => it.status.as_deref() == Some(id),
                ValueKind::Keyword => it.keywords.iter().any(|k| k == id),
            })
            .map(|it| it.id.clone())
            .collect();
        self.rewrite_items_and_manifest(users, name, item, manifest)
    }

    pub(super) fn rewrite_items_and_manifest(
        &mut self,
        users: Vec<ItemId>,
        name: &'static str,
        item: impl Fn(&mut Item),
        manifest: impl FnOnce(&mut Manifest),
    ) -> Result<(), StoreError> {
        let ((), changed) = self.transact(|p| {
            for u in &users {
                item(p.item_mut(u).ok_or(StoreError::NoSuchItem)?);
            }
            Ok(())
        })?;
        manifest(&mut self.manifest);
        self.write_changed(Operation::journaled(&self.root, name), &changed, &[]);
        self.history.undo.clear();
        self.history.redo.clear();
        Ok(())
    }

    /// Adds a custom field with a fresh ID and returns its ID.
    pub fn add_custom_field(&mut self, name: &str, kind: CustomFieldType) -> Result<String, StoreError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(StoreError::EmptyName);
        }
        if self.manifest.custom_field_named(name).is_some() {
            return Err(StoreError::NameTaken);
        }
        let id = naming::key("field", name, self.manifest.custom_fields.iter().map(|f| f.id.as_str()));
        let (id2, name) = (id.clone(), name.to_string());
        self.update_manifest(move |m| {
            m.custom_fields.push(CustomField { id: id2, name, kind: CustomFieldKind::from_type(kind) });
        });
        Ok(id)
    }

    /// Renames a custom field. Items reference it by ID, so only the
    /// manifest is written and item values stay intact.
    pub fn rename_custom_field(&mut self, id: &str, name: &str) -> Result<(), StoreError> {
        let name = name.trim();
        if self.manifest.custom_field(id).is_none() {
            return Err(StoreError::UnknownValue);
        }
        if name.is_empty() {
            return Err(StoreError::EmptyName);
        }
        match self.manifest.custom_field_named(name) {
            Some(other) if other == id => return Ok(()),
            Some(_) => return Err(StoreError::NameTaken),
            None => {}
        }
        self.update_manifest(|m| {
            if let Some(f) = m.custom_fields.iter_mut().find(|f| f.id == id) {
                f.name = name.to_string();
            }
        });
        Ok(())
    }

    /// Moves a custom field to place `to` in the manifest; past the end is the end.
    pub fn move_custom_field(&mut self, id: &str, to: usize) -> Result<(), StoreError> {
        let from = self.manifest.custom_fields.iter().position(|f| f.id == id).ok_or(StoreError::UnknownValue)?;
        let to = to.min(self.manifest.custom_fields.len() - 1);
        if from == to {
            return Ok(());
        }
        self.update_manifest(|m| {
            let f = m.custom_fields.remove(from);
            m.custom_fields.insert(to, f);
        });
        Ok(())
    }

    /// Includes trashed items.
    pub fn custom_field_usage(&self, id: &str) -> usize {
        self.items.values().filter(|it| it.custom.contains_key(id)).count()
    }

    /// Deletes a custom field and removes its values from all items in one
    /// journaled operation. Clears tree undo/redo history.
    pub fn remove_custom_field(&mut self, id: &str) -> Result<(), StoreError> {
        if self.manifest.custom_field(id).is_none() {
            return Err(StoreError::UnknownValue);
        }
        let users: Vec<ItemId> = self
            .items
            .values()
            .filter(|it| {
                it.custom.contains_key(id)
                    || it.toml.get("custom").and_then(|v| v.as_table_like()).is_some_and(|t| t.contains_key(id))
            })
            .map(|it| it.id.clone())
            .collect();
        self.rewrite_items_and_manifest(
            users,
            "remove_custom_field",
            |it| {
                it.custom.remove(id);
                if let Some(tbl) = it.toml.get_mut("custom").and_then(|v| v.as_table_like_mut()) {
                    tbl.remove(id);
                }
            },
            |m| m.custom_fields.retain(|f| f.id != id),
        )
    }

    fn choice_options(&self, field_id: &str) -> Result<&[ChoiceOption], StoreError> {
        match self.manifest.custom_field(field_id) {
            Some(CustomField { kind: CustomFieldKind::Choice(options), .. }) => Ok(options),
            _ => Err(StoreError::UnknownValue),
        }
    }

    /// Adds an option to a `Choice` custom field and returns its ID.
    pub fn add_choice_option(
        &mut self,
        field_id: &str,
        name: &str,
        color: Option<&str>,
    ) -> Result<String, StoreError> {
        let opts = self.choice_options(field_id)?;
        let name = name.trim();
        if name.is_empty() {
            return Err(StoreError::EmptyName);
        }
        if opts.iter().any(|o| o.name == name) {
            return Err(StoreError::NameTaken);
        }
        let id = naming::key("option", name, opts.iter().map(|o| o.id.as_str()));
        let opt = ChoiceOption {
            id: id.clone(),
            name: name.to_string(),
            color: super::item::trimmed(color),
        };
        self.update_manifest(move |m| {
            if let Some(opts) = m.choice_options_mut(field_id)
            {
                opts.push(opt);
            }
        });
        Ok(id)
    }

    /// Renames an option of a `Choice` custom field. Only the manifest is written.
    pub fn rename_choice_option(&mut self, field_id: &str, opt_id: &str, name: &str) -> Result<(), StoreError> {
        let opts = self.choice_options(field_id)?;
        if !opts.iter().any(|o| o.id == opt_id) {
            return Err(StoreError::UnknownValue);
        }
        let name = name.trim();
        if name.is_empty() {
            return Err(StoreError::EmptyName);
        }
        match opts.iter().find(|o| o.name == name) {
            Some(o) if o.id == opt_id => return Ok(()),
            Some(_) => return Err(StoreError::NameTaken),
            None => {}
        }
        self.update_manifest(|m| {
            if let Some(opts) = m.choice_options_mut(field_id)
                && let Some(opt) = opts.iter_mut().find(|o| o.id == opt_id)
            {
                opt.name = name.to_string();
            }
        });
        Ok(())
    }

    /// Recolours (or clears the colour of) an option of a `Choice` custom field.
    pub fn recolor_choice_option(
        &mut self,
        field_id: &str,
        opt_id: &str,
        color: Option<&str>,
    ) -> Result<(), StoreError> {
        let opt = self.choice_options(field_id)?.iter().find(|o| o.id == opt_id).ok_or(StoreError::UnknownValue)?;
        let color = super::item::trimmed(color);
        if opt.color == color {
            return Ok(());
        }
        self.update_manifest(move |m| {
            if let Some(opts) = m.choice_options_mut(field_id)
                && let Some(opt) = opts.iter_mut().find(|o| o.id == opt_id)
            {
                opt.color = color;
            }
        });
        Ok(())
    }

    /// Moves an option of a `Choice` custom field to place `to`; past the end is the end.
    pub fn move_choice_option(&mut self, field_id: &str, opt_id: &str, to: usize) -> Result<(), StoreError> {
        let opts = self.choice_options(field_id)?;
        let from = opts.iter().position(|o| o.id == opt_id).ok_or(StoreError::UnknownValue)?;
        let to = to.min(opts.len() - 1);
        if from == to {
            return Ok(());
        }
        self.update_manifest(|m| {
            if let Some(opts) = m.choice_options_mut(field_id) {
                let opt = opts.remove(from);
                opts.insert(to, opt);
            }
        });
        Ok(())
    }

    /// Includes trashed items.
    pub fn choice_option_usage(&self, field_id: &str, option: &str) -> usize {
        if self.choice_options(field_id).is_err() {
            return 0;
        }
        self.items
            .values()
            .filter(|it| matches!(it.custom.get(field_id), Some(CustomScalar::Str(s)) if s == option))
            .count()
    }

    /// Deletes an option from a `Choice` custom field and clears it from every
    /// item that holds it in one journaled operation.
    pub fn remove_choice_option(&mut self, field_id: &str, opt_id: &str) -> Result<(), StoreError> {
        if !self.choice_options(field_id)?.iter().any(|o| o.id == opt_id) {
            return Err(StoreError::UnknownValue);
        }
        let users: Vec<ItemId> = self
            .items
            .values()
            .filter(|it| matches!(it.custom.get(field_id), Some(CustomScalar::Str(s)) if s == opt_id))
            .map(|it| it.id.clone())
            .collect();
        self.rewrite_items_and_manifest(
            users,
            "remove_choice_option",
            |it| {
                it.custom.remove(field_id);
            },
            |m| {
                if let Some(opts) = m.choice_options_mut(field_id) {
                    opts.retain(|o| o.id != opt_id);
                }
            },
        )
    }

    #[cfg(test)]
    pub fn empty_trash(&mut self) -> usize {
        let all = self.trash_plan(None).unwrap();
        self.delete_planned(None, &all).unwrap()
    }

    /// Every item that goes when `ids` in the trash are deleted for good,
    /// each with its descendants, or when the trash is emptied (`None`), in
    /// tree order. The writer is asked about these.
    pub fn trash_plan(&self, ids: Option<&[ItemId]>) -> Result<Vec<ItemId>, StoreError> {
        let tops = match ids {
            Some(ids) => self.top_level(ids)?,
            None => self.children(&self.manifest.trash).to_vec(),
        };
        if tops.iter().any(|id| *id == self.manifest.trash || !self.in_trash(id)) {
            return Err(StoreError::NotInTrash);
        }
        Ok(tops.iter().flat_map(|t| self.subtree(t)).collect())
    }

    /// Deletes the items the writer confirmed, as [`Self::trash_plan`] of
    /// `ids` gave them, for good. It refuses when the plan is another by now:
    /// something they were not asked about would go. One operation removes
    /// each item's file, attachments and snapshots, and removes tree folders
    /// only when empty. Clears the tree's undo history, since it may name
    /// deleted items. Returns how many items went.
    pub fn delete_planned(&mut self, ids: Option<&[ItemId]>, confirmed: &[ItemId]) -> Result<usize, StoreError> {
        if self.trash_plan(ids)? != confirmed {
            return Err(StoreError::Changed);
        }
        let name = if ids.is_some() { "delete" } else { "empty_trash" };
        Ok(self.delete_for_good(confirmed.to_vec(), name))
    }

    fn delete_for_good(&mut self, mut gone: Vec<ItemId>, name: &'static str) -> usize {
        if gone.is_empty() {
            return 0;
        }
        let count = gone.len();
        let folders: HashSet<_> =
            gone.iter().filter_map(|id| self.files.get(id)).filter(|l| l.directory).map(|l| l.path.as_path()).collect();
        gone.extend(
            self.missing
                .iter()
                .filter_map(|(id, (_, loc))| loc.path.ancestors().any(|p| folders.contains(p)).then(|| id.clone())),
        );
        let mut op = Operation::journaled(&self.root, name);
        let mut empty = Vec::new();
        for id in &gone {
            if let Some(loc) = Arc::make_mut(&mut self.files).remove(id) {
                op.remove(loc.primary());
                if loc.directory {
                    empty.push(loc.path);
                }
            }
            op.remove_dir(self.item_dir(id));
            self.items.remove(id);
            self.missing.remove(id);
            self.touched_items.remove(id);
        }
        empty.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
        for path in empty {
            op.remove_empty(path);
        }
        self.collections.remove_items(&gone.iter().collect());
        self.revision += 1;
        self.rebuild_children();
        self.write_changed(op, &Touched::default(), &[]);
        self.history.undo.clear();
        self.history.redo.clear();
        count
    }

    /// Creates one text document per imported part at `place`, in order,
    /// as one command written as one operation. Undo moves them to
    /// the trash. The outcome lists the new documents.
    pub fn import_documents(&mut self, docs: Vec<(String, Document)>, place: Place) -> Result<Outcome, StoreError> {
        if docs.is_empty() {
            return Ok(Outcome::default());
        }
        let (ids, changed) = self.transact(|p| {
            let mut ids: Vec<ItemId> = Vec::new();
            for (title, _) in &docs {
                let at = match ids.last() {
                    Some(prev) => Place::After(prev.clone()),
                    None => place.clone(),
                };
                ids.push(p.create_in(ItemKind::Text, title, &at)?);
            }
            Ok(ids)
        })?;
        let texts: Vec<(ItemId, TextKind, Text)> = ids
            .iter()
            .zip(docs)
            .filter(|(_, (_, d))| !d.is_empty())
            .map(|(id, (_, d))| (id.clone(), TextKind::Body, Text::Body(d)))
            .collect();
        let done = Outcome { subject: ids.first().cloned(), items: ids, texts, ..Outcome::default() };
        Ok(self.finish(Operation::journaled(&self.root, "import"), changed, Vec::new(), done))
    }

    /// Replaces a document's text with a snapshot's, after taking an
    /// automatic snapshot of `current`, its text now. Undoable.
    pub fn restore_snapshot(&mut self, id: &ItemId, current: &Document, snapshot: Document) -> Result<Outcome, StoreError> {
        let it = self.items.get(id).ok_or(StoreError::NoSuchItem)?;
        if !it.kind.has_text() {
            return Err(StoreError::NotText);
        }
        let title = it.title.clone();
        self.can_rewrite(id)?;
        let mut op = Operation::journaled(&self.root, "restore_snapshot");
        self.snapshot_steps(&mut op, id, current, SnapshotKind::Auto, &title, Some(Reason::Restore));
        let texts = vec![(id.clone(), TextKind::Body, Text::Body(snapshot.clone()))];
        let undo = vec![(id.clone(), TextKind::Body, Text::Body(current.clone()), Text::Body(snapshot))];
        let done = Outcome { subject: Some(id.clone()), items: vec![id.clone()], texts, ..Outcome::default() };
        Ok(self.finish(op, Touched::default(), undo, done))
    }
}

impl Project {
    /// The items a duplicate of `ids` copies, in tree order: each item with
    /// its descendants, an item inside another given one once. The
    /// caller reads their texts for [`Self::duplicate`]. Roots, items in the
    /// trash and reference items are refused. Duplication copies texts,
    /// not the files of reference items.
    pub fn duplicate_plan(&self, ids: &[ItemId]) -> Result<Vec<ItemId>, StoreError> {
        let mut plan = Vec::new();
        for top in self.top_level(ids)? {
            if self.items[&top].kind == ItemKind::Root {
                return Err(StoreError::Root);
            }
            if self.in_trash(&top) {
                return Err(StoreError::InTrash);
            }
            for id in self.subtree(&top) {
                if !self.items[&id].kind.has_text() {
                    return Err(StoreError::NotDuplicable);
                }
                plan.push(id);
            }
        }
        Ok(plan)
    }

    /// Duplicates items with their descendants. Each copy goes
    /// directly after its original and is titled by `copy_title`; the
    /// copies of its descendants keep their titles. A copy keeps its
    /// original's label, status, keywords and other properties, except a
    /// lock: a copy is there to be edited. `texts` are what is written on
    /// each item of [`Self::duplicate_plan`] now, in its order. An item that
    /// has come or gone since is not copied without its text: nothing is.
    /// Snapshots stay with the originals. One command, written
    /// as one operation; undo moves the copies to the trash. The outcome
    /// lists every copy in tree order; its subject is the first.
    pub fn duplicate(
        &mut self,
        ids: &[ItemId],
        texts: Vec<(ItemId, DocumentTexts)>,
        copy_title: impl Fn(&Item) -> String,
    ) -> Result<Outcome, StoreError> {
        if !self.duplicate_plan(ids)?.iter().eq(texts.iter().map(|(id, _)| id)) {
            return Err(StoreError::Changed);
        }
        let tops = self.top_level(ids)?;
        let titles: Vec<String> = tops.iter().map(|t| copy_title(&self.items[t])).collect();
        let (copies, mut changed) = self.transact(|p| {
            let mut copies: Vec<(ItemId, ItemId)> = Vec::new();
            for (top, title) in tops.iter().zip(&titles) {
                let copy = p.copy_in(top, &Place::After(top.clone()), title)?;
                copies.push((top.clone(), copy));
                for d in p.subtree(top).into_iter().skip(1) {
                    let parent = p.items[&d].parent.clone().ok_or(StoreError::Root)?;
                    let into = copies.iter().find(|(o, _)| *o == parent).map(|(_, c)| c.clone());
                    let into = into.ok_or(StoreError::BadPlace)?;
                    let title = p.items[&d].title.clone();
                    let copy = p.copy_in(&d, &Place::LastIn(into), &title)?;
                    copies.push((d, copy));
                }
            }
            Ok(copies)
        })?;
        let mut new_texts: Vec<(ItemId, TextKind, Text)> = Vec::new();
        let mut texts = texts;
        let mut note_ids = HashMap::new();
        for ((original, copy), (_, text)) in copies.iter().zip(&mut texts) {
            for c in &mut text.comments.current {
                let old = std::mem::replace(&mut c.id, comments::new_note_id());
                note_ids.insert(
                    comments::Target::Note { doc: original.clone(), note: old },
                    comments::Target::Note { doc: copy.clone(), note: c.id.clone() },
                );
            }
        }
        for ((_, copy), (_, DocumentTexts { body, comments, synopsis, notes })) in copies.iter().zip(texts) {
            let mut comments = comments.current;
            for c in &mut comments {
                if let comments::Kind::Link(target) = &mut c.kind
                    && let Some(new) = note_ids.get(target)
                {
                    target.clone_from(new);
                }
            }
            if !comments.is_empty() {
                comments::sort_comments(&mut comments);
                changed.comments.push(CommentEdit::guard(copy, comments));
            }
            if !body.is_empty() {
                new_texts.push((copy.clone(), TextKind::Body, Text::Body(body)));
            }
            for (kind, text) in [(TextKind::Synopsis, synopsis), (TextKind::Notes, notes)] {
                if !text.is_empty() {
                    new_texts.push((copy.clone(), kind, Text::Plain(text)));
                }
            }
        }
        let items: Vec<_> = copies.into_iter().map(|(_, c)| c).collect();
        let done = Outcome { subject: items.first().cloned(), items, texts: new_texts, ..Outcome::default() };
        Ok(self.finish(Operation::journaled(&self.root, "duplicate"), changed, Vec::new(), done))
    }

    fn copy_in(&mut self, from: &ItemId, place: &Place, title: &str) -> Result<ItemId, StoreError> {
        let src = self.items.get(from).ok_or(StoreError::NoSuchItem)?.clone();
        let id = self.create_in(src.kind, title, place)?;
        let it = self.item_mut(&id).ok_or(StoreError::NoSuchItem)?;
        it.include_in_export = src.include_in_export;
        it.mode_lock = src.mode_lock;
        it.target = src.target;
        it.defaults = src.defaults;
        it.indent_assist = src.indent_assist;
        it.icon = src.icon;
        it.portraits = src.portraits;
        it.label = src.label;
        it.status = src.status;
        it.keywords = src.keywords;
        it.custom = src.custom;
        it.recognise_names = src.recognise_names;
        it.names = src.names;
        it.toml = src.toml;
        Ok(id)
    }

    fn as_seen(
        &self,
        r: &Replacement,
        current: &dyn Fn(&ItemId, TextKind) -> Option<Text>,
    ) -> Option<Vec<(TextKind, Version)>> {
        let it = self.items.get(&r.id)?;
        if r.title.as_ref().is_some_and(|(seen, _)| *seen != it.title) {
            return None;
        }
        let mut read = Vec::new();
        for (kind, seen, _) in &r.texts {
            let (now, version) = match current(&r.id, *kind) {
                Some(open) => (open, None),
                None => self.read_text(&r.id, *kind).ok().map(|(text, version)| (text, Some((*kind, version))))?,
            };
            if now != *seen {
                return None;
            }
            read.extend(version);
        }
        Some(read)
    }

    /// Replace in project: the titles and texts of several items
    /// change at once. An automatic snapshot of every body that changes is
    /// taken first; the whole is one journaled operation
    /// and one step on the tree's undo stack, which puts back every
    /// title and text. Nothing changes when one item cannot take its part.
    ///
    /// The writer may have looked at the changes for a while before agreeing
    /// to them. An item that is no longer as they saw it, because of another
    /// program for example, is left alone and is not in the outcome.
    /// `current` is as for [`Self::undo_with`].
    pub fn replace_in_project(
        &mut self,
        items: &[Replacement],
        current: &dyn Fn(&ItemId, TextKind) -> Option<Text>,
    ) -> Result<Outcome, StoreError> {
        let mut read = Vec::new();
        let mut confirmed = Vec::with_capacity(items.len());
        let mut notes = Vec::new();
        let mut note_versions = Vec::new();
        let mut unreadable_comments = 0;
        for r in items {
            let Some(versions) = self.as_seen(r, current) else { continue };
            if !r.body_edits.is_empty()
                && let Some((_, Text::Body(old), Text::Body(new))) = r.texts.iter().find(|t| t.0 == TextKind::Body)
            {
                let file = self.comments_file(&r.id);
                let (before, version) = match file.read_list() {
                    Ok(notes) if !file.is_damaged() => notes,
                    _ => {
                        unreadable_comments += 1;
                        continue;
                    }
                };
                if file.seen.is_tracked(&file.path) && !self.queue.knows(&version) {
                    continue;
                }
                if !before.is_empty() {
                    let mut after = before.clone();
                    comments::replace_in_project(&mut after, old, &r.body_edits, new);
                    if after != before {
                        notes.push(CommentEdit { id: r.id.clone(), before, after });
                        note_versions.push(version);
                    }
                }
            }
            read.extend(versions);
            confirmed.push(r);
        }
        let items = confirmed;
        if items.is_empty() {
            return Ok(Outcome { unreadable_comments, ..Outcome::default() });
        }
        for r in &items {
            let it = self.items.get(&r.id).ok_or(StoreError::NoSuchItem)?;
            if r.title.is_some() && self.is_fixed_root(&r.id) {
                return Err(StoreError::FixedRoot);
            }
            if r.texts.iter().any(|(kind, _, _)| *kind == TextKind::Body) {
                if !it.kind.has_text() {
                    return Err(StoreError::NotText);
                }
                self.can_rewrite(&r.id)?;
            }
        }
        if read.iter().any(|(kind, version)| *kind == TextKind::Body && version.not_utf8()) {
            return Err(StoreError::NotUtf8);
        }
        self.accept_last_before_commit(read.iter().map(|(_, version)| version).chain(&note_versions))?;
        let titles: Vec<String> = items.iter().map(|r| self.items[&r.id].title.clone()).collect();
        let ((), mut changed) = self.transact(|p| {
            for r in &items {
                if let Some((_, t)) = &r.title {
                    p.item_mut(&r.id).ok_or(StoreError::NoSuchItem)?.title = t.clone();
                }
            }
            Ok(())
        })?;
        changed.comments = notes;
        let mut op = Operation::journaled(&self.root, "replace");
        for (r, title) in items.iter().zip(&titles) {
            for (kind, before, _) in &r.texts {
                if let (TextKind::Body, Text::Body(doc)) = (kind, before) {
                    self.snapshot_steps(&mut op, &r.id, doc, SnapshotKind::Auto, title, Some(Reason::Replace));
                }
            }
        }
        let texts: Vec<(ItemId, TextKind, Text)> =
            items.iter().flat_map(|r| r.texts.iter().map(|(k, _, after)| (r.id.clone(), *k, after.clone()))).collect();
        let renamed = changed.items.iter().map(|(id, _)| id);
        let replaced = items.iter().filter(|r| r.title.is_some() || !r.texts.is_empty()).map(|r| &r.id);
        let mut seen = HashSet::with_capacity(items.len());
        let ids = renamed.chain(replaced).filter(|&id| seen.insert(id)).cloned().collect();
        let undo = items
            .iter()
            .flat_map(|r| r.texts.iter().map(|(k, before, after)| (r.id.clone(), *k, before.clone(), after.clone())))
            .collect();
        Ok(self.finish(op, changed, undo, Outcome { items: ids, texts, unreadable_comments, ..Outcome::default() }))
    }
}

fn split_at(d: &Document, at: Pos) -> (Document, Document, Pos) {
    let (head_end, tail_start) = if at.para > 0 && at.off == 0 {
        (Pos::new(at.para - 1, d.para(at.para - 1).len()), at)
    } else if at.para + 1 < d.len() && at.off == d.para(at.para).len() {
        (at, Pos::new(at.para + 1, 0))
    } else {
        (at, at)
    };
    (
        Document::from_paragraphs(d.fragment(d.start()..head_end)),
        Document::from_paragraphs(d.fragment(tail_start..d.end())),
        tail_start,
    )
}

fn join_bodies(bodies: &[Document], anchors: &[AnchoredComments]) -> (Document, Vec<Comment>) {
    let mut paras: Vec<Arc<Paragraph>> = Vec::new();
    let mut notes = Vec::new();
    let mut ids = HashSet::new();
    for (b, anchored) in bodies.iter().zip(anchors) {
        let list = &anchored.current;
        if b.is_empty() && list.is_empty() {
            continue;
        }
        if !paras.is_empty() {
            paras.push(Arc::new(Paragraph::default()));
        }
        for mut c in list.iter().cloned() {
            if !ids.insert(c.id.clone()) {
                c.id = comments::new_note_id();
            }
            c.start.para += paras.len();
            c.end.para += paras.len();
            notes.push(c);
        }
        paras.extend(b.paragraphs().iter().cloned());
    }
    comments::sort_comments(&mut notes);
    (Document::from_arcs(paras), notes)
}

fn join_plain(parts: &[String]) -> String {
    let parts: Vec<&str> = parts.iter().map(|p| p.trim_end_matches('\n')).filter(|p| !p.is_empty()).collect();
    parts.join("\n\n")
}

/// The title a split takes from the selected text: trimmed, on one
/// line, at most 60 characters.
pub fn title_from_selection(s: &str) -> String {
    let one_line = s.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
    one_line.chars().take(60).collect::<String>().trim().to_string()
}
