//! The lines of every document, for the band: an open one's as it is now, a
//! closed one's from its file, read in the background.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{AppContext, Context};
use ruqoku_core::band::Lines;
use ruqoku_core::project::{BodyFile, ItemId};

use super::super::{ProjectModel, par_map};

#[derive(Default)]
pub(super) struct LineCache {
    known: HashMap<ItemId, Known>,
    /// Being read, and whether the text changed since.
    reading: HashMap<ItemId, bool>,
}

struct Known {
    lines: Arc<Lines>,
    /// The version of the open document they are of.
    version: Option<u64>,
    stale: bool,
}

impl LineCache {
    pub(super) fn changed(&mut self, id: &ItemId) {
        if let Some(known) = self.known.get_mut(id) {
            known.stale = true;
        }
        if let Some(changed) = self.reading.get_mut(id) {
            *changed = true;
        }
    }

    pub(super) fn forget(&mut self, id: &ItemId) {
        self.known.remove(id);
        self.changed(id);
    }
}

impl ProjectModel {
    /// The lines of each of `ids`, none for one not read yet. Those that
    /// aren't open are read in the background, and an observer hears once
    /// they are.
    pub(crate) fn lines_of(&mut self, ids: &[ItemId], cx: &mut Context<Self>) -> Vec<Option<Arc<Lines>>> {
        let mut unread = Vec::new();
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            let cache = &mut self.appearances.lines;
            let known = cache.known.get(id);
            if let Some(doc) = self.docs.get(id) {
                let doc = doc.read(cx);
                let version = doc.buffer().version();
                if let Some(k) = known.filter(|k| !k.stale && k.version == Some(version)) {
                    out.push(Some(k.lines.clone()));
                    continue;
                }
                let lines = Arc::new(Lines::of(doc.doc()));
                let now = Known { lines: lines.clone(), version: Some(version), stale: false };
                cache.known.insert(id.clone(), now);
                out.push(Some(lines));
                continue;
            }
            if known.is_none_or(|k| k.stale) && !cache.reading.contains_key(id) && !self.loading.contains_key(id) {
                unread.push(id.clone());
            }
            out.push(known.map(|k| k.lines.clone()));
        }
        self.read_lines(unread, cx);
        out
    }

    fn read_lines(&mut self, ids: Vec<ItemId>, cx: &mut Context<Self>) {
        if ids.is_empty() {
            return;
        }
        let ids = ids.into_iter().filter(|id| self.project.is_document(id));
        let files: Vec<(ItemId, BodyFile)> = ids.map(|id| (id.clone(), self.project.body_file(&id))).collect();
        self.appearances.lines.reading.extend(files.iter().map(|(id, _)| (id.clone(), false)));
        let read = cx.background_spawn(async move {
            par_map(files, |(id, file): (ItemId, BodyFile)| (id, file.read().map(|b| Lines::of(&b.doc)).ok()))
        });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |m, cx| {
                for (id, lines) in read {
                    let cache = &mut m.appearances.lines;
                    let changed = cache.reading.remove(&id).unwrap_or(true);
                    if !m.project.is_document(&id) || m.docs.contains_key(&id) {
                        continue;
                    }
                    // One that can't be read has no lines, rather than being read over and over.
                    let lines = Arc::new(lines.unwrap_or_default());
                    cache.known.insert(id, Known { lines, version: None, stale: changed });
                }
                cx.notify();
            });
        })
        .detach();
    }
}
