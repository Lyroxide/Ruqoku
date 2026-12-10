//! Web-page items in the store (§12.3, §19.2, §19.5): adding a page as a
//! bookmark, taking what a capture made, and reading the saved copy back
//! with nothing outside the item's own folder loaded (SP-6, SP-8).

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use super::Project;
use super::commands::{Outcome, Place, StoreError};
use super::item::{AssetName, Item, ItemId, ItemKind, WebPageRef};
use crate::fsx;
use crate::images;
use crate::journal::Operation;
use crate::save_queue::{Content, Folder, SaveQueue};
use crate::timestamp::Timestamp;
use crate::web::{self, ASSETS, Captured, Limits, PAGE, PageError, SavedPage, WebUrl};

/// Where a web-page item's saved copy is read from, resolved so that any
/// thread can read it (AR-22). Everything it reads is sanitised or checked
/// again, since a project may come from someone else (SP-8).
#[derive(Clone, Debug)]
pub struct WebPageSource {
    dir: PathBuf,
    queue: Weak<SaveQueue>,
}

impl WebPageSource {
    /// The saved page, through the allow-list again (SP-8), at most 15 MB
    /// (RS-12). Its file is never read through a link, its own or its
    /// folder's (SP-6); a copy still being written is read as it will be.
    pub fn read_page(&self) -> Result<String, PageError> {
        let path = self.dir.join(PAGE);
        let bytes = match self.pending(&path) {
            Some(bytes) => bytes.ok_or(PageError::Missing)?,
            None if fsx::is_redirection(&self.dir) || fsx::is_redirection(&path) => return Err(PageError::Redirected),
            None => read_capped(&path, Limits::RS12.page_bytes)
                .map_err(|too_large| if too_large { PageError::TooLarge } else { PageError::Missing })?,
        };
        Ok(web::sanitize_saved_page(&web::decode(&bytes, None, None)))
    }

    /// The bytes of the saved page's picture `name`, the one place its
    /// viewer loads pictures from (SP-8): only a plain name in the item's
    /// own `assets/`, never through a link (SP-6), at most 10 MB (RS-12),
    /// and only a picture Ruqoku shows (RS-1, RS-5).
    pub fn asset(&self, name: &str) -> Option<Vec<u8>> {
        let name = AssetName::parse(name)?;
        let assets = self.dir.join(ASSETS);
        let path = assets.join(name.as_str());
        let bytes = match self.pending(&path) {
            Some(bytes) => bytes?,
            None if [&self.dir, &assets, &path].into_iter().any(|p| fsx::is_redirection(p)) => return None,
            None => read_capped(&path, Limits::RS12.image_bytes).ok()?,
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

/// A file of its own of at most `limit` bytes; the error says whether it
/// was too large rather than missing.
fn read_capped(path: &Path, limit: u64) -> Result<Vec<u8>, bool> {
    let file = File::open(path).map_err(|_| false)?;
    let meta = file.metadata().map_err(|_| false)?;
    if !meta.is_file() {
        return Err(false);
    }
    if meta.len() > limit {
        return Err(true);
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).map_err(|_| false)?;
    if bytes.len() as u64 > limit {
        return Err(true);
    }
    Ok(bytes)
}

/// The pictures an earlier copy left in `assets` that `keep` does not
/// have. Only names a capture gives are touched, so a file of the writer's
/// own stays (PF-3).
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
    /// Adds the web pages at `urls` at `place`, in order (RS-6, RS-11): at
    /// once, each as a bookmark titled from its address (RS-9), for a
    /// capture to fill in with [`Project::apply_capture`]. One command;
    /// undo moves the items to the trash. The outcome lists them; its
    /// subject is the first. Web pages do not belong in the Manuscript (§3.3).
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

    /// Takes what a capture of web-page item `id` made (RS-6, RS-9).
    ///
    /// A saved copy replaces `page.html`, the pictures in `assets/` and the
    /// `[webpage]` table in one operation (AS-16), and removes the pictures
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

    /// The writer asked for a new copy of web-page item `id` (RS-8), having
    /// seen the copy there is, or been told it cannot be read: the save
    /// queue takes the copy's files as they are now, so that the capture
    /// replaces them rather than being held (AS-12). A file changed after
    /// this is still caught. Nothing is read through a link (SP-6).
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
        // nothing outside the item is removed (SP-6, PF-17).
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
