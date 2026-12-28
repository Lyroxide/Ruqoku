use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{AppContext, Context};
use ruqoku_core::band::Lines;
use ruqoku_core::buffer::Delta;
use ruqoku_core::project::{BodyFile, ItemId};

use super::super::{ProjectModel, par_map};

#[derive(Default)]
pub(super) struct LineCache {
    known: HashMap<ItemId, Known>,
    reading: HashMap<ItemId, Reading>,
}

#[derive(Default)]
struct Reading {
    changed_since: bool,
}

struct Known {
    lines: Arc<Lines>,
    version: Option<u64>,
    stale: bool,
}

impl Known {
    fn update(&mut self, version: u64, delta: Option<&Delta>) -> bool {
        if self.stale {
            return false;
        }
        if self.version == Some(version) {
            return true;
        }
        let Some(delta) = delta.filter(|d| d.to == version && self.version == Some(d.from)) else { return false };
        if !Arc::make_mut(&mut self.lines).follow(delta.changes()) {
            return false;
        }
        self.version = Some(version);
        true
    }
}

impl LineCache {
    pub(super) fn changed(&mut self, id: &ItemId) {
        if let Some(known) = self.known.get_mut(id) {
            known.stale = true;
        }
        self.changed_while_reading(id);
    }

    fn changed_while_reading(&mut self, id: &ItemId) {
        if let Some(reading) = self.reading.get_mut(id) {
            reading.changed_since = true;
        }
    }

    pub(super) fn edited(&mut self, id: &ItemId, delta: &Delta) {
        if let Some(known) = self.known.get_mut(id) {
            known.stale = !known.update(delta.to, Some(delta));
        }
        self.changed_while_reading(id);
    }

    pub(super) fn forget(&mut self, id: &ItemId) {
        self.known.remove(id);
        self.changed(id);
    }

    pub(super) fn seed_open(&mut self, id: &ItemId, lines: Arc<Lines>, version: u64) {
        self.known.insert(id.clone(), Known { lines, version: Some(version), stale: false });
        self.changed_while_reading(id);
    }

    pub(super) fn begin_disk_read(&mut self, id: &ItemId) -> bool {
        if self.known.get(id).is_some_and(|k| !k.stale) || self.reading.contains_key(id) {
            return false;
        }
        self.reading.insert(id.clone(), Reading::default());
        true
    }

    pub(super) fn finish_disk_read(&mut self, id: ItemId, lines: Option<Lines>, keep: bool) {
        let changed = self.reading.remove(&id).is_none_or(|r| r.changed_since);
        if !keep || (changed && self.known.get(&id).is_some_and(|k| !k.stale)) {
            return;
        }
        let lines = Arc::new(lines.unwrap_or_default());
        self.known.insert(id, Known { lines, version: None, stale: changed });
    }
}

impl ProjectModel {
    pub(crate) fn lines_of(&mut self, ids: &[ItemId], cx: &mut Context<Self>) -> Vec<Option<Arc<Lines>>> {
        let mut unread = Vec::new();
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            let cache = &mut self.appearances.lines;
            if let Some(doc) = self.docs.get(id) {
                let doc = doc.read(cx);
                let version = doc.buffer().version();
                if let Some(k) = cache.known.get_mut(id)
                    && k.update(version, doc.last_delta().map(Arc::as_ref))
                {
                    out.push(Some(k.lines.clone()));
                    continue;
                }
                let lines = Arc::new(Lines::of(doc.doc()));
                cache.seed_open(id, lines.clone(), version);
                out.push(Some(lines));
                continue;
            }
            let known = cache.known.get(id);
            out.push(known.map(|k| k.lines.clone()));
            if known.is_none_or(|k| k.stale)
                && !self.loading.contains_key(id)
                && self.project.is_document(id)
                && cache.begin_disk_read(id)
            {
                unread.push((id.clone(), self.project.body_file(id)));
            }
        }
        self.read_lines(unread, cx);
        out
    }

    fn read_lines(&mut self, files: Vec<(ItemId, BodyFile)>, cx: &mut Context<Self>) {
        if files.is_empty() {
            return;
        }
        let read = cx.background_spawn(async move {
            par_map(files, |(id, file)| (id, file.read().map(|b| Lines::of(&b.doc)).ok()))
        });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |m, cx| {
                for (id, lines) in read {
                    let keep = m.project.is_document(&id) && !m.docs.contains_key(&id);
                    m.finish_disk_lines_read(id, lines, keep);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use ruqoku_core::buffer::Buffer;
    use ruqoku_core::doc::{Document, Paragraph, Pos};
    use ruqoku_core::edit::InsertMode;
    use ruqoku_core::history::{Selection, Sequence, StepKind};

    use super::*;

    #[test]
    fn the_lines_of_an_open_document_go_along_with_its_edits() {
        let id = ItemId::parse("a").unwrap();
        let mut b = Buffer::new(Document::from_plain("一\n二\n三"), false, Sequence::new());
        let known = Known { lines: Arc::new(Lines::of(b.doc())), version: Some(b.version()), stale: false };
        let drawn = known.lines.clone();
        let mut cache = LineCache { known: HashMap::from([(id.clone(), known)]), ..LineCache::default() };
        let long = [Paragraph::new("あ".repeat(100)), Paragraph::new("「い」")];
        let at = Pos::new(1, 0);
        b.replace(StepKind::Paste, at..at, &long, InsertMode::Paste, Selection::caret(at));
        cache.edited(&id, &b.take_delta().unwrap());
        b.undo();
        b.redo();
        cache.edited(&id, &b.take_delta().unwrap());
        let known = &cache.known[&id];
        assert_eq!((known.stale, known.version), (false, Some(b.version())), "nothing is left to read");
        assert_eq!(*known.lines, Lines::of(b.doc()));
        assert_eq!(drawn.len(), 3, "what is drawn already stays as it was");

        b.undo();
        let skipped = b.take_delta();
        b.redo();
        cache.edited(&id, &b.take_delta().unwrap());
        assert!(skipped.is_some() && cache.known[&id].stale, "an edit missed has them made again");
    }

    #[test]
    fn late_edited_event_after_delta_already_applied_does_not_mark_stale() {
        let id = ItemId::parse("a").unwrap();
        let mut b = Buffer::new(Document::from_plain("一\n二\n三"), false, Sequence::new());
        let known = Known { lines: Arc::new(Lines::of(b.doc())), version: Some(b.version()), stale: false };
        let mut cache = LineCache { known: HashMap::from([(id.clone(), known)]), ..LineCache::default() };
        let at = Pos::new(0, 0);
        b.replace(StepKind::Command, at..at, &[Paragraph::new("あ")], InsertMode::Typed, Selection::caret(at));
        let delta = b.take_delta().unwrap();
        assert!(cache.known.get_mut(&id).unwrap().update(b.version(), Some(&delta)));
        cache.edited(&id, &delta);
        assert!(!cache.known[&id].stale);
        assert_eq!(cache.known[&id].version, Some(delta.to));
        assert_eq!(*cache.known[&id].lines, Lines::of(b.doc()));
    }

    #[test]
    fn shared_disk_read_and_open_seed_keep_staleness_exact() {
        let id = ItemId::parse("a").unwrap();
        let mut cache = LineCache::default();
        assert!(cache.begin_disk_read(&id));
        assert!(!cache.begin_disk_read(&id), "already claimed");
        cache.changed(&id);
        let doc = Document::from_plain("｜漢字《かんじ》\n\n𠮷野e\u{0301}");
        cache.finish_disk_read(id.clone(), Some(Lines::of(&doc)), true);
        assert!(cache.known[&id].stale);
        assert_eq!(*cache.known[&id].lines, Lines::of(&doc));
        assert!(cache.begin_disk_read(&id));
        cache.seed_open(&id, Arc::new(Lines::of(&doc)), 0);
        cache.finish_disk_read(id.clone(), None, true);
        assert!(!cache.known[&id].stale);
        assert_eq!(cache.known[&id].version, Some(0));
        assert_eq!(*cache.known[&id].lines, Lines::of(&doc), "the late disk read cannot erase newly opened lines");
    }
}
