//! Web-page items in the store: adding a page as a
//! bookmark, taking what a capture made, and reading the saved copy back
//! with nothing outside the item's own folder loaded.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use super::Project;
use super::commands::{Outcome, Place, StoreError};
use super::images::read_capped;
use super::item::{AssetName, Item, ItemId, ItemKind, WebPageRef};
use crate::fsx;
use crate::images;
use crate::journal::Operation;
use crate::save_queue::{Content, Folder, SaveQueue};
use crate::timestamp::Timestamp;
use crate::web::{self, ASSETS, Captured, Limits, PAGE, PageError, SavedPage, WebUrl};

/// Where a web-page item's saved copy is read from, resolved so that any
/// thread can read it. Everything it reads is sanitised or checked
/// again, since a project may come from someone else.
#[derive(Clone, Debug)]
pub struct WebPageSource {
    dir: PathBuf,
    queue: Weak<SaveQueue>,
}

impl WebPageSource {
    /// The saved page, through the allow-list again, at most 15 MB.
    /// Its file is never read through a link, its own or its
    /// folder's; a copy still being written is read as it will be.
    pub fn read_page(&self) -> Result<String, PageError> {
        Ok(sanitized(&self.page_bytes()?))
    }

    fn page_bytes(&self) -> Result<Vec<u8>, PageError> {
        let path = self.dir.join(PAGE);
        match self.pending(&path) {
            Some(bytes) => bytes.ok_or(PageError::Missing),
            None if fsx::is_redirection(&self.dir) || fsx::is_redirection(&path) => Err(PageError::Redirected),
            None => read_capped(&path, Limits::CAPTURE.page_bytes)
                .map_err(|too_large| if too_large { PageError::TooLarge } else { PageError::Missing }),
        }
    }

    /// The bytes of the saved page's picture `name`, the one place its
    /// viewer loads pictures from: only a plain name in the item's
    /// own `assets/`, never through a link, at most 10 MB,
    /// and only a picture Ruqoku shows.
    pub fn asset(&self, name: &str) -> Option<Vec<u8>> {
        let name = AssetName::parse(name)?;
        let assets = self.dir.join(ASSETS);
        let path = assets.join(name.as_str());
        let bytes = match self.pending(&path) {
            Some(bytes) => bytes?,
            None if [&self.dir, &assets, &path].into_iter().any(|p| fsx::is_redirection(p)) => return None,
            None => read_capped(&path, Limits::CAPTURE.image_bytes).ok()?,
        };
        images::probe(&bytes).ok()?;
        Some(bytes)
    }

    /// What `path` will hold once the queue has written it, when a write is
    /// waiting: none inside when it is to be removed.
    fn pending(&self, path: &Path) -> Option<Option<Vec<u8>>> {
        Some(self.queue.upgrade()?.pending(path)?.recoverable())
    }
}

fn sanitized(bytes: &[u8]) -> String {
    web::sanitize_saved_page(&web::decode(bytes, None, None))
}

/// Reuse the viewer's plain text between keystrokes, never the HTML. Each
/// lookup still checks the file and pending writes, even for a cache hit.
pub struct PageTextCache {
    render: fn(&str) -> Option<String>,
    texts: Mutex<HashMap<blake3::Hash, Arc<String>>>,
}

impl PageTextCache {
    pub fn new(render: fn(&str) -> Option<String>) -> Self {
        Self { render, texts: Mutex::default() }
    }

    pub(crate) fn read(&self, page: &WebPageSource) -> Option<Arc<String>> {
        let bytes = page.page_bytes().ok()?;
        let key = blake3::hash(&bytes);
        if let Some(text) = self.texts.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return Some(text.clone());
        }
        let markdown = web::markdown(&sanitized(&bytes));
        let text = Arc::new((self.render)(&markdown.markdown)?);
        // A sequential scan can cycle through more pages than fit. Keep
        // the first ones rather than evicting all of them on every query.
        const MAX_BYTES: usize = 4 * 1024 * 1024;
        let mut texts = self.texts.lock().unwrap_or_else(|e| e.into_inner());
        if texts.len() < 128 && texts.values().map(|s| s.capacity()).sum::<usize>() + text.capacity() <= MAX_BYTES {
            texts.insert(key, text.clone());
        }
        Some(text)
    }
}

/// The pictures an earlier copy left in `assets` that `keep` does not
/// have. Only names a capture gives are touched, so a file of the writer's
/// own stays.
fn stale(assets: &Path, keep: &HashSet<&str>) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(assets) else { return Vec::new() };
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| !t.is_dir()))
        .filter_map(|e| AssetName::parse(e.file_name().to_str()?))
        .filter(|n| n.is_numbered() && !keep.contains(n.as_str()))
        .map(|n| assets.join(n.as_str()))
        .collect()
}

impl Project {
    /// Adds the web pages at `urls` at `place`, in order: at
    /// once, each as a bookmark titled from its address, for a
    /// capture to fill in with [`Project::apply_capture`]. One command;
    /// undo moves the items to the trash. The outcome lists them; its
    /// subject is the first. Web pages do not belong in the Manuscript.
    pub fn add_web_pages(&mut self, urls: Vec<WebUrl>, place: Place) -> Result<Outcome, StoreError> {
        let (ids, changed) = self.run(|p| {
            let mut ids: Vec<ItemId> = Vec::new();
            for url in urls {
                let at = ids.last().map_or_else(|| place.clone(), |prev| Place::After(prev.clone()));
                let id = p.create_in(ItemKind::Webpage, &url.readable(), &at)?;
                p.item_mut(&id).ok_or(StoreError::NoSuchItem)?.webpage = Some(WebPageRef::bookmark(url));
                ids.push(id);
            }
            Ok(ids)
        })?;
        let subject = ids.first().cloned();
        self.record(subject.clone(), changed);
        Ok(Outcome { subject, items: ids, texts: Vec::new() })
    }

    /// Takes what a capture of web-page item `id` made.
    ///
    /// A saved copy replaces `page.html`, the pictures in `assets/` and the
    /// `[webpage]` table in one operation, and removes the pictures
    /// of an earlier copy that the new one does not have. A bookmark leaves
    /// an earlier copy as it is; without one, it notes the address and
    /// title the page gave. While the item still has the title
    /// [`Project::add_web_pages`] gave it, it takes the page's.
    ///
    /// This is not a step of the history: undo and redo of earlier
    /// commands keep it, so that `[webpage]` always describes the files.
    /// An item that is no longer there, or is not a web page, gives
    /// [`StoreError::NoSuchItem`].
    pub fn apply_capture(&mut self, id: &ItemId, captured: Captured) -> Result<(), StoreError> {
        let it = self.items.get(id).filter(|it| it.kind == ItemKind::Webpage).ok_or(StoreError::NoSuchItem)?;
        let derived = it.webpage.as_ref().and_then(|w| w.url.as_ref()).map(WebUrl::readable);
        let has_copy = it.webpage.as_ref().is_some_and(|w| !w.bookmark_only);
        let (next, copy) = match captured {
            Captured::Saved(page) => {
                let next = WebPageRef {
                    url: Some(page.final_url.clone()),
                    page_title: page.title.clone(),
                    captured: Some(Timestamp::now()),
                    bookmark_only: false,
                };
                (next, Some(page))
            }
            Captured::Bookmark { .. } if has_copy => return Ok(()),
            Captured::Bookmark { final_url, title } => {
                (WebPageRef { url: Some(final_url), page_title: title, captured: None, bookmark_only: true }, None)
            }
        };
        let title =
            next.page_title.clone().unwrap_or_else(|| next.url.as_ref().map(WebUrl::readable).unwrap_or_default());
        let apply = |it: &mut Item| {
            if derived.as_deref() == Some(it.title.as_str()) {
                it.title.clone_from(&title);
            }
            it.webpage = Some(next.clone());
        };
        let ((), changed) = self.transact(|p| {
            apply(p.item_mut(id).ok_or(StoreError::NoSuchItem)?);
            Ok(())
        })?;
        let mut op = Operation::journaled(&self.root, "capture_web_page");
        for (c, _) in &changed.items {
            self.item_steps(&mut op, c);
        }
        if let Some(page) = copy {
            self.copy_steps(&mut op, id, page);
        }
        self.queue.run_op(op);
        self.rebase_history(id, apply);
        Ok(())
    }

    /// The writer asked for a new copy of web-page item `id`, having
    /// seen the copy there is, or been told it cannot be read: the save
    /// queue takes the copy's files as they are now, so that the capture
    /// replaces them rather than being held. A file changed after
    /// this is still caught. Nothing is read through a link.
    pub fn release_copy(&self, id: &ItemId) {
        let dir = self.item_dir(id);
        let assets = dir.join(ASSETS);
        if fsx::is_redirection(&dir) {
            return;
        }
        let seen = self.queue.fingerprints();
        let listed = if fsx::is_redirection(&assets) { None } else { fs::read_dir(&assets).ok() };
        let pictures = listed.into_iter().flatten().flatten().map(|e| e.path());
        for path in std::iter::once(dir.join(PAGE)).chain(pictures).filter(|p| !fsx::is_redirection(p)) {
            if let Ok(Some(found)) = seen.peek(&path) {
                seen.take(&found);
            }
        }
    }

    fn copy_steps(&self, op: &mut Operation, id: &ItemId, page: SavedPage) {
        op.involve(id.as_str());
        let dir = self.item_dir(id);
        let assets = dir.join(ASSETS);
        op.write(dir.join(PAGE), Folder::Item { create: false }, Content::Bytes(Arc::new(page.html.into_bytes())));
        // An earlier copy is listed only when no link leads there, so that
        // nothing outside the item is removed.
        if !fsx::is_redirection(&dir) && !fsx::is_redirection(&assets) {
            let keep: HashSet<&str> = page.assets.iter().map(|(n, _)| n.as_str()).collect();
            for path in stale(&assets, &keep) {
                op.remove(path);
            }
        }
        for (name, bytes) in page.assets {
            op.write(assets.join(name.as_str()), Folder::InItem, Content::Bytes(Arc::new(bytes)));
        }
    }

    /// Where a web-page item's saved copy is read from; none for another
    /// kind of item.
    pub fn web_page_source(&self, id: &ItemId) -> Option<WebPageSource> {
        (self.items.get(id)?.kind == ItemKind::Webpage)
            .then(|| WebPageSource { dir: self.item_dir(id), queue: Arc::downgrade(&self.queue) })
    }
}
