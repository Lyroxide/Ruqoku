use std::cell::RefCell;
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::{Context, EventEmitter};

use ruqoku_core::assists::AssistConfig;
use ruqoku_core::buffer::{Buffer, Delta};
use ruqoku_core::comments::{self, Comment, CommentHistory, Kind};
use ruqoku_core::doc::{Document, Pos};
use ruqoku_core::history::Sequence;
use ruqoku_core::project::ItemId;
use ruqoku_core::settings::{AssistSettings, TabInserts};
use ruqoku_core::warnings::Checks;

use crate::ime::Utf16Index;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocConfig {
    pub assist: AssistConfig,
    pub checks: Checks,
    pub indent_pasted: bool,
    pub tab_inserts: TabInserts,
}

impl Default for DocConfig {
    fn default() -> Self {
        DocConfig {
            assist: AssistConfig::default(),
            checks: AssistSettings::default().checks(true),
            indent_pasted: false,
            tab_inserts: TabInserts::FullWidthSpace,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstEditWatch {
    Immediately,
    After(i64),
}

/// The text changes only through [`DocModel::edit`], so that every view of
/// the document hears of each change; its title and configuration change
/// only through their setters, which re-render the views.
pub struct DocModel {
    item: ItemId,
    title: String,
    buffer: Buffer,
    config: DocConfig,
    comments: Vec<Comment>,
    comment_history: CommentHistory,
    watch_from: Option<FirstEditWatch>,
    last_delta: Option<Arc<Delta>>,
    /// Cached UTF-16 paragraph-length index at a buffer version, shared across
    /// editor views and updated incrementally on edits.
    lens16: RefCell<Option<(u64, Utf16Index)>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocEvent {
    Edited(Arc<Delta>),
    Reset(Arc<Delta>),
    /// Anchored notes changed (added, edited, resolved, of another kind,
    /// deleted, or shifted by a text edit).
    CommentsChanged,
    /// The first edit since the moment [`DocModel::watch_first_edit`] gave
    /// is about to be told, with the text before it. Replacing the whole text from
    /// outside does not count.
    FirstEdit(Document),
    Flush,
}

impl EventEmitter<DocEvent> for DocModel {}

impl DocModel {
    pub fn new(
        item: ItemId,
        title: impl Into<String>,
        doc: Document,
        read_only: bool,
        config: DocConfig,
        sequence: Sequence,
    ) -> Self {
        DocModel {
            item,
            title: title.into(),
            buffer: Buffer::new(doc, read_only, sequence),
            config,
            comments: Vec::new(),
            comment_history: CommentHistory::default(),
            watch_from: None,
            last_delta: None,
            lens16: RefCell::new(None),
        }
    }

    /// Runs `f` with this document's up-to-date UTF-16 paragraph index,
    /// building it lazily once and reusing it across pane switches.
    pub(crate) fn with_utf16_index<R>(&self, f: impl FnOnce(&Utf16Index) -> R) -> R {
        let version = self.buffer.version();
        let mut slot = self.lens16.borrow_mut();
        let fresh = slot.as_ref().is_some_and(|(v, idx)| *v == version && idx.len() == self.buffer.doc().len());
        if !fresh {
            *slot = Some((version, Utf16Index::from_doc(self.buffer.doc())));
        }
        f(&slot.as_ref().unwrap().1)
    }

    pub fn with_comments(mut self, mut list: Vec<Comment>) -> Self {
        comments::reanchor_comments(&mut list, self.buffer.doc());
        comments::sort_comments(&mut list);
        self.comments = list;
        self
    }

    pub fn comments(&self) -> &[Comment] {
        &self.comments
    }

    /// Replaces the comment list after an external file reload without
    /// queueing a write back to disk.
    pub fn reload_comments(&mut self, mut list: Vec<Comment>, cx: &mut Context<Self>) {
        comments::reanchor_comments(&mut list, self.buffer.doc());
        comments::sort_comments(&mut list);
        if self.comments != list {
            self.comments = list;
            self.comment_history = CommentHistory::default();
            cx.notify();
        }
    }

    pub fn add_comment(&mut self, range: Range<Pos>, kind: Kind, body: String, cx: &mut Context<Self>) -> Comment {
        let comment = Comment::new(self.buffer.doc(), range, kind, body);
        self.comments.push(comment.clone());
        comments::sort_comments(&mut self.comments);
        cx.emit(DocEvent::CommentsChanged);
        cx.notify();
        comment
    }

    pub fn update_comment(&mut self, id: &str, body: String, cx: &mut Context<Self>) -> bool {
        let Some(c) = self.comments.iter_mut().find(|c| c.id == id) else {
            return false;
        };
        if c.body == body {
            return false;
        }
        c.body = body;
        cx.emit(DocEvent::CommentsChanged);
        cx.notify();
        true
    }

    /// Resolves or reopens a revision note, or pays off or reopens a
    /// foreshadowing note.
    pub fn set_comment_done(&mut self, id: &str, done: bool, cx: &mut Context<Self>) -> bool {
        let Some(c) = self.comments.iter_mut().find(|c| c.id == id) else {
            return false;
        };
        if !c.set_done(done) {
            return false;
        }
        cx.emit(DocEvent::CommentsChanged);
        cx.notify();
        true
    }

    pub fn set_comment_kind(&mut self, id: &str, kind: Kind, cx: &mut Context<Self>) -> bool {
        let Some(c) = self.comments.iter_mut().find(|c| c.id == id) else {
            return false;
        };
        if c.kind == kind {
            return false;
        }
        c.kind = kind;
        cx.emit(DocEvent::CommentsChanged);
        cx.notify();
        true
    }

    pub fn remove_comment(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let before = self.comments.len();
        self.comments.retain(|c| c.id != id);
        if self.comments.len() == before {
            return false;
        }
        cx.emit(DocEvent::CommentsChanged);
        cx.notify();
        true
    }

    /// The delta of the most recent text change, if any.
    pub fn last_delta(&self) -> Option<&Arc<Delta>> {
        self.last_delta.as_ref()
    }

    pub fn item(&self) -> &ItemId {
        &self.item
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn config(&self) -> &DocConfig {
        &self.config
    }

    pub fn buffer(&self) -> &Buffer {
        &self.buffer
    }

    pub fn doc(&self) -> &Document {
        self.buffer.doc()
    }

    pub fn set_title(&mut self, title: String, cx: &mut Context<Self>) {
        if self.title != title {
            self.title = title;
            cx.notify();
        }
    }

    pub fn set_config(&mut self, config: DocConfig, cx: &mut Context<Self>) {
        if self.config != config {
            self.config = config;
            cx.notify();
        }
    }

    /// Locks the text, or unlocks it, as the writer set it on the item.
    pub fn set_locked(&mut self, locked: bool, cx: &mut Context<Self>) {
        if self.buffer.is_locked() != locked {
            self.buffer.set_locked(locked);
            cx.notify();
        }
    }

    /// Ends the open typing group: caret movement, focus change.
    pub fn close_group(&mut self) {
        self.buffer.close_group();
    }

    /// Links the steps recorded from now on into `group`.
    pub fn set_group(&mut self, group: Option<ruqoku_core::history::Group>) {
        self.buffer.set_group(group);
    }

    pub fn retag_group(&mut self, id: u64, members: u32) {
        self.buffer.retag_group(id, members);
    }

    /// The first edit matching `watch` emits [`DocEvent::FirstEdit`];
    /// `None` watches no edit.
    pub fn watch_first_edit(&mut self, watch: Option<FirstEditWatch>) {
        self.watch_from = watch;
    }

    pub fn watching_first_edit(&self) -> Option<FirstEditWatch> {
        self.watch_from
    }

    /// Replaces the text from outside its own editing — a split, a merge,
    /// a restored snapshot, a reload — with a fresh history.
    pub fn reset(&mut self, doc: Document, cx: &mut Context<Self>) {
        self.comment_history = CommentHistory::default();
        self.apply(false, cx, |b| b.reset(doc));
    }

    /// Takes the text another program wrote to the file: replaced
    /// like [`Self::reset`], so that views keep their carets on the text
    /// both versions share, and read-only when the file is not valid UTF-8.
    pub fn reload(&mut self, doc: Document, read_only: bool, cx: &mut Context<Self>) {
        if self.buffer.is_read_only() != read_only {
            self.buffer.set_read_only(read_only);
            cx.notify();
        }
        self.reset(doc, cx);
    }

    /// Runs an edit on the buffer. When the text changed, every view of the
    /// document and the shell's saving hear what changed; the delta
    /// is also returned to the caller, which has heard it then.
    pub fn edit<R>(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Buffer) -> R) -> (R, Option<Arc<Delta>>) {
        self.apply(true, cx, f)
    }

    fn apply<R>(
        &mut self,
        writing: bool,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Buffer) -> R,
    ) -> (R, Option<Arc<Delta>>) {
        let now = || {
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
            t.map_or(0, |d| d.as_secs() as i64)
        };
        let watched = writing
            && self.watch_from.is_some_and(|watch| match watch {
                FirstEditWatch::Immediately => true,
                FirstEditWatch::After(ts) => now() >= ts,
            });
        let before = watched.then(|| self.buffer.doc().clone());
        let r = f(&mut self.buffer);
        let delta = self.buffer.take_delta().map(Arc::new);
        if let Some(d) = &delta {
            self.last_delta = Some(d.clone());
            let version = self.buffer.version();
            let slot = self.lens16.get_mut();
            if let Some((ver, idx)) = slot.as_mut() {
                if *ver == d.from && version == d.to {
                    for ch in d.changes() {
                        idx.splice(
                            ch.start..ch.start + ch.old.len(),
                            ch.new.iter().map(|p| ruqoku_core::text::utf16_len(&p.text)),
                        );
                    }
                    *ver = version;
                } else {
                    *slot = None;
                }
            }
            let comments_moved = if writing {
                self.comment_history.map_through_delta(&mut self.comments, d, self.buffer.doc())
            } else {
                comments::reanchor_comments(&mut self.comments, self.buffer.doc())
            };
            if let Some(before) = before {
                self.watch_from = None;
                cx.emit(DocEvent::FirstEdit(before));
            }
            if writing {
                cx.emit(DocEvent::Edited(d.clone()));
            } else {
                cx.emit(DocEvent::Reset(d.clone()));
            }
            if comments_moved {
                cx.emit(DocEvent::CommentsChanged);
            }
            cx.notify();
        }
        (r, delta)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::AppContext;
    use ruqoku_core::doc::Paragraph;
    use ruqoku_core::edit::InsertMode;
    use ruqoku_core::history::{Selection, StepKind};
    use ruqoku_core::notation;

    #[gpui_kit::test]
    fn utf16_index_cache_matches_plain_across_edits_undo_and_reset(cx: &mut gpui_kit::TestAppContext) {
        let initial = notation::read_document("｜漢字《かんじ》\n\n😀👍🏽𠮷野e\u{0301}");
        let model = cx.new(|_| {
            DocModel::new(ItemId::parse("a").unwrap(), "", initial, false, DocConfig::default(), Sequence::new())
        });
        let assert_eq_plain = |cx: &gpui_kit::TestAppContext| {
            model.read_with(cx, |m, _| {
                let plain = Utf16Index::from_doc(m.doc());
                m.with_utf16_index(|cached| {
                    assert_eq!(cached.len(), plain.len());
                    assert_eq!(cached.total_utf16(), plain.total_utf16());
                    for i in 0..plain.len() {
                        assert_eq!(cached.para_len(i), plain.para_len(i), "para {i}");
                        assert_eq!(cached.start(i), plain.start(i), "start {i}");
                    }
                });
            });
        };
        assert_eq_plain(cx);
        model.update(cx, |m, cx| {
            let at = Pos::new(1, 0);
            m.edit(cx, |b| {
                b.replace(
                    StepKind::Paste,
                    at..at,
                    &[Paragraph::new("あ😀い"), Paragraph::new("《《強》》")],
                    InsertMode::Paste,
                    Selection::caret(at),
                );
            });
        });
        assert_eq_plain(cx);
        model.update(cx, |m, cx| {
            m.edit(cx, |b| b.undo());
        });
        assert_eq_plain(cx);
        model.update(cx, |m, cx| {
            m.edit(cx, |b| b.redo());
        });
        assert_eq_plain(cx);
        model.update(cx, |m, cx| {
            m.reset(notation::read_document("新しい\n段落𠮷"), cx);
        });
        assert_eq_plain(cx);
    }
}
