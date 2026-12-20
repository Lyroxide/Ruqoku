//! Pictures and PDFs dropped together are one ordered, undoable import.
//! Search can read a PDF or a saved web page, but neither has an editable body.

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::SystemTime;

use super::images::read_capped;
use super::{ItemId, ItemKind, NewImage, Outcome, Place, Project, StoreError, WebPageSource};
use crate::fsx;
use crate::journal::Operation;
use crate::pdf::{self, PdfError};
use crate::save_queue::{Content, SaveQueue};
use crate::web;

pub struct NewPdf {
    title: String,
    bytes: Arc<Vec<u8>>,
}

impl NewPdf {
    /// Validate before creating an item, not after writing the file.
    pub fn from_file(path: &Path) -> Result<Self, PdfError> {
        let bytes = read_pdf(path)?;
        pdf::Document::open(bytes.clone())?;
        let title = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        Ok(Self { title, bytes })
    }
}

fn read_pdf(path: &Path) -> Result<Arc<Vec<u8>>, PdfError> {
    if !path.is_file() {
        return Err(PdfError::Missing);
    }
    read_capped(path, pdf::MAX_FILE_BYTES)
        .map(Arc::new)
        .map_err(|large| if large { PdfError::TooLarge } else { PdfError::Missing })
}

pub enum NewReference {
    Image(NewImage),
    Pdf(NewPdf),
}

#[derive(Clone, Debug)]
pub struct PdfSource {
    root: PathBuf,
    path: PathBuf,
    queue: Weak<SaveQueue>,
}

impl PdfSource {
    pub const FILE_NAME: &str = "asset.pdf";

    /// The file given to the system viewer. Never follow a link in a
    /// project, even if the file was replaced while the pane was open.
    pub fn saved_path(&self) -> Result<&Path, PdfError> {
        self.metadata_at(&self.path)?;
        Ok(&self.path)
    }

    fn metadata(&self) -> Result<fs::Metadata, PdfError> {
        self.metadata_at(&super::read_path(&self.queue, &self.path))
    }

    fn metadata_at(&self, path: &Path) -> Result<fs::Metadata, PdfError> {
        if fsx::redirected_in(&self.root, path) {
            return Err(PdfError::Redirected);
        }
        let meta = fs::metadata(path).map_err(|_| PdfError::Missing)?;
        if !meta.is_file() {
            return Err(PdfError::Missing);
        }
        if meta.len() > pdf::MAX_FILE_BYTES {
            return Err(PdfError::TooLarge);
        }
        Ok(meta)
    }

    fn pending(&self) -> Result<Option<Arc<Vec<u8>>>, PdfError> {
        match self.queue.upgrade().and_then(|q| q.pending(&self.path)) {
            Some(Content::Bytes(bytes)) => Ok(Some(bytes)),
            Some(_) => Err(PdfError::Missing),
            None => Ok(None),
        }
    }

    pub fn open(&self) -> Result<pdf::Document, PdfError> {
        let bytes = match self.pending()? {
            Some(bytes) => bytes,
            None => {
                let path = super::read_path(&self.queue, &self.path);
                self.metadata_at(&path)?;
                read_pdf(&path)?
            }
        };
        pdf::Document::open(bytes)
    }
}

impl Project {
    pub fn pdf_source(&self, id: &ItemId) -> Option<PdfSource> {
        (self.item(id)?.kind == ItemKind::Pdf).then(|| PdfSource {
            root: self.root.clone(),
            path: self.item_path(id),
            queue: Arc::downgrade(&self.queue),
        })
    }

    /// Journal each copied file with its item metadata so a crash leaves
    /// both or neither. Undo moves the added items to the trash.
    pub fn add_references(&mut self, files: Vec<NewReference>, place: Place) -> Result<Outcome, StoreError> {
        let (ids, changed) = self.transact(|p| {
            let mut ids = Vec::with_capacity(files.len());
            let mut at = place;
            for file in &files {
                let id = match file {
                    NewReference::Image(image) => {
                        let id = p.create_in(ItemKind::Image, &image.title, &at)?;
                        p.item_mut(&id).ok_or(StoreError::NoSuchItem)?.image = Some(image.reference());
                        id
                    }
                    NewReference::Pdf(pdf) => p.create_in(ItemKind::Pdf, &pdf.title, &at)?,
                };
                at = Place::After(id.clone());
                ids.push(id);
            }
            Ok(ids)
        })?;
        let mut op = Operation::journaled(&self.root, "add_references");
        self.tree_steps(&mut op, &changed, &[]);
        for (id, file) in ids.iter().zip(files) {
            let (path, bytes) = match file {
                NewReference::Image(image) => {
                    let Some((_, bytes)) = image.into_asset() else { continue };
                    (self.item_path(id), Arc::new(bytes))
                }
                NewReference::Pdf(pdf) => (self.item_path(id), pdf.bytes),
            };
            op.create_file(path, Content::Bytes(bytes));
        }
        self.commit_tree(op);
        let subject = ids.first().cloned();
        self.record(subject.clone(), changed);
        Ok(Outcome { subject, items: ids, texts: Vec::new() })
    }
}

pub(crate) enum PageSource {
    Web(WebPageSource),
    Pdf(PdfSource),
}

// A pending import has no file timestamp yet. Identify the queue's copy
// without keeping its (possibly much larger) bytes alive after the save.
enum PdfVersion {
    Pending(Weak<Vec<u8>>),
    Saved(u64, SystemTime),
}

impl PartialEq for PdfVersion {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Pending(a), Self::Pending(b)) => a.ptr_eq(b),
            (Self::Saved(a, t), Self::Saved(b, u)) => a == b && t == u,
            _ => false,
        }
    }
}

struct CachedPdf {
    path: PathBuf,
    version: PdfVersion,
    text: OnceLock<Option<Arc<String>>>,
}

// Limit retained text to four full-length books, and cap empty scans too.
const MAX_PDF_TEXT: usize = 32 * 1024 * 1024;
const MAX_PDFS: usize = 128;

/// Keep only plain text between searches, never parsed documents or pages.
pub struct PageTextCache {
    render: fn(&str) -> Option<String>,
    web: Mutex<HashMap<blake3::Hash, Arc<String>>>,
    pdfs: Mutex<VecDeque<Arc<CachedPdf>>>,
}

impl PageTextCache {
    pub fn new(render: fn(&str) -> Option<String>) -> Self {
        Self { render, web: Mutex::default(), pdfs: Mutex::default() }
    }

    pub(crate) fn read(&self, page: &PageSource) -> Option<Arc<String>> {
        let bytes = match page {
            PageSource::Web(source) => source.page_bytes().ok()?,
            PageSource::Pdf(source) => return self.pdf_text(source),
        };
        let key = blake3::hash(&bytes);
        if let Some(text) = self.web.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return Some(text.clone());
        }
        let text = Arc::new((self.render)(&web::markdown(&super::webpages::sanitized(&bytes)).markdown)?);
        // Don't evict every entry on each pass over a project larger than the cache.
        const MAX_BYTES: usize = 4 * 1024 * 1024;
        let mut texts = self.web.lock().unwrap_or_else(|e| e.into_inner());
        if texts.len() < 128 && texts.values().map(|s| s.capacity()).sum::<usize>() + text.capacity() <= MAX_BYTES {
            texts.insert(key, text.clone());
        }
        Some(text)
    }

    /// An outside edit can preserve both the file's length and its timestamp.
    pub fn invalidate_pdf(&self, source: &PdfSource) {
        self.pdfs.lock().unwrap_or_else(|e| e.into_inner()).retain(|p| p.path != source.path);
    }

    fn pdf_text(&self, source: &PdfSource) -> Option<Arc<String>> {
        let extract = || Some(Arc::new(source.open().ok()?.text().ok()?.text));
        let version = match source.pending().ok()? {
            Some(bytes) => PdfVersion::Pending(Arc::downgrade(&bytes)),
            None => {
                let meta = source.metadata().ok()?;
                let Ok(time) = meta.modified() else { return extract() };
                PdfVersion::Saved(meta.len(), time)
            }
        };
        // An earlier query may still be extracting this book. Share its work
        // without holding the cache lock while reading or waiting for it.
        let entry = {
            let mut entries = self.pdfs.lock().unwrap_or_else(|e| e.into_inner());
            let old = entries.iter().position(|p| p.path == source.path).and_then(|i| entries.remove(i));
            if let Some(hit) = old.filter(|p| p.version == version) {
                entries.push_front(hit.clone());
                hit
            } else {
                let new = Arc::new(CachedPdf { path: source.path.clone(), version, text: OnceLock::new() });
                // Only a hit promotes a book to the front. Otherwise a sweep
                // larger than the cache would evict every book on every query.
                let at = entries.len().saturating_sub(1);
                entries.insert(at, new.clone());
                new
            }
        };
        if let Some(text) = entry.text.get() {
            return text.clone();
        }
        let text = entry.text.get_or_init(extract).clone();
        let mut entries = self.pdfs.lock().unwrap_or_else(|e| e.into_inner());
        let mut bytes = 0;
        entries.retain(|entry| match entry.text.get() {
            None => true,
            Some(None) => false,
            Some(Some(text)) => {
                bytes += text.capacity();
                bytes <= MAX_PDF_TEXT
            }
        });
        entries.truncate(MAX_PDFS);
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pdf_collection_larger_than_the_cache_still_gets_hits_on_the_next_pass() {
        let dir = tempfile::tempdir().unwrap();
        let cache = PageTextCache::new(|_| unreachable!());
        let bytes = pdf::tests::sample();
        let pages: Vec<_> = (0..MAX_PDFS + 1)
            .map(|i| {
                let path = dir.path().join(format!("{i}.pdf"));
                fsx::write_atomic(&path, &bytes).unwrap();
                PageSource::Pdf(PdfSource { root: dir.path().to_owned(), path, queue: Weak::new() })
            })
            .collect();
        let first: Vec<_> = pages.iter().map(|page| cache.read(page).unwrap()).collect();
        let hits = pages.iter().zip(first).filter(|(page, text)| Arc::ptr_eq(text, &cache.read(page).unwrap())).count();
        assert!(hits > MAX_PDFS / 2 && hits <= MAX_PDFS, "{hits} hits");
    }
}
