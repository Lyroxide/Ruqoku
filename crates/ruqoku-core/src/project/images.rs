//! Image items' pictures in the store: adding them, where
//! each is read from, and the thumbnails cached for cards.

use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use super::commands::{Outcome, Place, StoreError};
use super::item::{AssetName, ImageRef, ItemId, ItemKind};
use super::Project;
use crate::fsx;
use crate::images::{self, ImageError, ImageFormat, MAX_FILE_BYTES};
use crate::journal::Operation;
use crate::save_queue::{Content, Folder, SaveQueue};

/// How much of a linked file is read at first to tell its format.
const HEAD: usize = 64 * 1024;

/// A picture to add, checked when made: bytes to copy into the
/// project, or a file to link.
pub struct NewImage {
    title: String,
    source: Source,
}

enum Source {
    Copy { bytes: Vec<u8>, format: ImageFormat },
    Link(PathBuf),
}

impl NewImage {
    /// A picture to copy into the project, such as one pasted from the
    /// clipboard. Its format comes from its content.
    pub fn copy(title: &str, bytes: Vec<u8>) -> Result<NewImage, ImageError> {
        let len = bytes.len() as u64;
        if len > MAX_FILE_BYTES {
            return Err(ImageError::TooLarge { bytes: len });
        }
        let format = images::probe(&bytes)?.format;
        Ok(NewImage { title: title.to_string(), source: Source::Copy { bytes, format } })
    }

    /// A picture file, titled by its name without the extension: copied, or
    /// linked by its absolute path when `link` is set. Its size is checked
    /// before it is read, and of a linked raster picture only the header is
    /// read.
    pub fn from_file(path: &Path, link: bool) -> Result<NewImage, ImageError> {
        let meta = fs::metadata(path).map_err(|_| ImageError::Missing)?;
        if !meta.is_file() {
            return Err(ImageError::Unsupported);
        }
        if meta.len() > MAX_FILE_BYTES {
            return Err(ImageError::TooLarge { bytes: meta.len() });
        }
        let title = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        if !link {
            return NewImage::copy(&title, read_picture(path)?);
        }
        let file = File::open(path).map_err(|_| ImageError::Missing)?;
        images::probe_from(BufReader::with_capacity(HEAD, file))?;
        let path = std::path::absolute(path).map_err(|_| ImageError::Missing)?;
        Ok(NewImage { title, source: Source::Link(path) })
    }

    fn reference(&self) -> ImageRef {
        match &self.source {
            Source::Copy { format, .. } => ImageRef::File(AssetName::copied(*format)),
            Source::Link(path) => ImageRef::Link(path.clone()),
        }
    }
}

/// A file of its own of at most `limit` bytes; the error says whether it
/// was too large rather than missing.
pub(super) fn read_capped(path: &Path, limit: u64) -> Result<Vec<u8>, bool> {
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

fn read_picture(path: &Path) -> Result<Vec<u8>, ImageError> {
    read_capped(path, MAX_FILE_BYTES)
        .map_err(|big| if big { ImageError::TooLarge { bytes: MAX_FILE_BYTES + 1 } } else { ImageError::Missing })
}

/// Where an image item's picture is read from, resolved so that any thread
/// can read it.
#[derive(Clone, Debug)]
pub struct ImageSource {
    /// The picture's file: the copy in the item's folder, or the linked file.
    pub path: PathBuf,
    /// The picture is a file outside the project.
    pub linked: bool,
    dir: PathBuf,
    thumbnails: PathBuf,
    id: ItemId,
    queue: Weak<SaveQueue>,
}

impl ImageSource {
    /// The picture's bytes. A copy is never read through a link, its own or
    /// its folder's; a linked file is followed, as the one
    /// file outside the project that is read. A copy still being written is
    /// read as it will be.
    pub fn read(&self) -> Result<Vec<u8>, ImageError> {
        if let Some(bytes) = self.pending() {
            return Ok(bytes);
        }
        self.metadata()?;
        read_picture(&self.path)
    }

    /// A PNG thumbnail of the picture whose longer side is at most `max_side`
    /// pixels, for cards. It is made once and kept in
    /// `.ruqoku/cache/thumbnails/` under a name that changes with the
    /// picture's size and modification time; thumbnails of an earlier version
    /// of the picture are removed.
    pub fn thumbnail(&self, max_side: u32) -> Result<PathBuf, ImageError> {
        if self.thumbnails.ancestors().take(3).any(fsx::is_redirection) {
            return Err(ImageError::Redirected);
        }
        let pending = self.pending();
        let version = match &pending {
            Some(bytes) => version_key(bytes.len() as u64, None),
            None => {
                let meta = self.metadata()?;
                version_key(meta.len(), meta.modified().ok())
            }
        };
        let path = self.thumbnails.join(format!("{}-{version}-{max_side}.png", self.id));
        if is_thumbnail(&path, max_side) {
            return Ok(path);
        }
        let bytes = match pending {
            Some(bytes) => bytes,
            None => self.read()?,
        };
        let png = images::thumbnail_png(&bytes, max_side)?;
        fsx::create_dir_durable(&self.thumbnails).and_then(|()| fsx::write_atomic(&path, &png)).map_err(|e| {
            tracing::warn!(error = %e, "a thumbnail could not be cached");
            ImageError::Missing
        })?;
        self.remove_thumbnails_but(&version);
        Ok(path)
    }

    fn pending(&self) -> Option<Vec<u8>> {
        self.queue.upgrade()?.pending(&self.path)?.recoverable()
    }

    fn metadata(&self) -> Result<fs::Metadata, ImageError> {
        if !self.linked && (fsx::is_redirection(&self.dir) || fsx::is_redirection(&self.path)) {
            return Err(ImageError::Redirected);
        }
        let meta = fs::metadata(&self.path).map_err(|_| ImageError::Missing)?;
        if !meta.is_file() {
            return Err(ImageError::Missing);
        }
        if meta.len() > MAX_FILE_BYTES {
            return Err(ImageError::TooLarge { bytes: meta.len() });
        }
        Ok(meta)
    }

    fn remove_thumbnails_but(&self, version: &str) {
        let Ok(entries) = fs::read_dir(&self.thumbnails) else { return };
        for e in entries.flatten() {
            let name = e.file_name();
            if name.to_str().and_then(|n| thumbnail_version(n, &self.id)).is_some_and(|v| v != version) {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

/// Names a version of a picture by its size and modification time.
fn version_key(len: u64, modified: Option<std::time::SystemTime>) -> String {
    let nanos = modified.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    let mut h = blake3::Hasher::new();
    h.update(&len.to_le_bytes());
    h.update(&nanos.to_le_bytes());
    h.finalize().to_hex()[..16].to_string()
}

/// Whether `path` is a file of its own, no longer than an uncompressed
/// picture of `max_side` × `max_side` pixels, whose header is a PNG no larger
/// than `max_side` each way. A cached thumbnail is shown without the checks
/// a picture passes, so anything else found there is made again.
fn is_thumbnail(path: &Path, max_side: u32) -> bool {
    let most = u64::from(max_side).pow(2) * 4 + 64 * 1024;
    if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() <= most) {
        return false;
    }
    let mut head = [0u8; 24];
    if File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_err() {
        return false;
    }
    let side = |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    head.starts_with(b"\x89PNG\r\n\x1a\n")
        && &head[12..16] == b"IHDR"
        && (1..=max_side).contains(&side(16))
        && (1..=max_side).contains(&side(20))
}

/// The version a thumbnail file of item `id` was made from, when `name` is
/// one: `<id>-<version>-<side>.png`.
fn thumbnail_version<'a>(name: &'a str, id: &ItemId) -> Option<&'a str> {
    let rest = name.strip_suffix(".png")?.strip_prefix(id.as_str())?.strip_prefix('-')?;
    let (version, side) = rest.split_once('-')?;
    let hex = version.len() == 16 && version.bytes().all(|b| b.is_ascii_hexdigit());
    (hex && !side.is_empty() && side.bytes().all(|b| b.is_ascii_digit())).then_some(version)
}

impl Project {
    /// Shared by content so duplicating or merging notes keeps pictures
    /// without copying them again. Never use a dropped file's name as a path.
    pub fn store_memo_image(&self, image: NewImage) -> Result<AssetName, ImageError> {
        let Source::Copy { bytes, format } = image.source else { return Err(ImageError::Unsupported) };
        let name = AssetName::parse(&format!("{}.{}", blake3::hash(&bytes), format.extension()))
            .ok_or(ImageError::Unsupported)?;
        let path = self.root.join("memo-images").join(name.as_str());
        self.queue.write_now(&path, Folder::InItem, bytes);
        Ok(name)
    }

    pub fn memo_image(&self, name: &AssetName) -> ImageSource {
        let dir = self.root.join("memo-images");
        ImageSource {
            path: dir.join(name.as_str()),
            linked: false,
            dir,
            thumbnails: self.root.join(".ruqoku").join("cache").join("thumbnails"),
            id: ItemId::parse(name.as_str()).expect("an asset name is a plain component"),
            queue: Arc::downgrade(&self.queue),
        }
    }

    /// Adds pictures as image items at `place`, in order, as one
    /// command written as one operation: each copied picture is written to
    /// its item's folder in the same operation as its `item.toml`, so that a
    /// crash leaves both or neither. A linked picture writes no file
    /// of its own. Undo moves the new items to the trash. The outcome lists
    /// them; its subject is the first. Pictures do not belong in the
    /// Manuscript.
    pub fn add_images(&mut self, images: Vec<NewImage>, place: Place) -> Result<Outcome, StoreError> {
        let (ids, changed) = self.transact(|p| {
            let mut ids: Vec<ItemId> = Vec::new();
            for image in &images {
                let at = match ids.last() {
                    Some(prev) => Place::After(prev.clone()),
                    None => place.clone(),
                };
                let id = p.create_in(ItemKind::Image, &image.title, &at)?;
                p.item_mut(&id).ok_or(StoreError::NoSuchItem)?.image = Some(image.reference());
                ids.push(id);
            }
            Ok(ids)
        })?;
        let mut op = Operation::journaled(&self.root, "add_images");
        for (id, _) in &changed.items {
            self.item_steps(&mut op, id);
        }
        for (id, image) in ids.iter().zip(images) {
            if let Source::Copy { bytes, format } = image.source {
                let path = self.item_dir(id).join(AssetName::copied(format).as_str());
                op.write(path, Folder::Item { create: false }, Content::Bytes(Arc::new(bytes)));
            }
        }
        self.queue.run_op(op);
        let subject = ids.first().cloned();
        self.record(subject.clone(), changed);
        Ok(Outcome { subject, items: ids, texts: Vec::new() })
    }

    /// Points an image item at a file outside the project ("Locate…" for a
    /// missing linked file). A relative path is taken from the current
    /// folder. Undoable.
    pub fn relink_image(&mut self, id: &ItemId, path: &Path) -> Result<(), StoreError> {
        if self.items.get(id).ok_or(StoreError::NoSuchItem)?.kind != ItemKind::Image {
            return Err(StoreError::NotImage);
        }
        let path = std::path::absolute(path).map_err(|_| StoreError::BadPlace)?;
        let ((), changed) = self.run(|p| {
            p.item_mut(id).ok_or(StoreError::NoSuchItem)?.image = Some(ImageRef::Link(path));
            Ok(())
        })?;
        self.record(Some(id.clone()), changed);
        Ok(())
    }

    /// Where an image item's picture is read from; none for another kind of
    /// item, or an image item whose reference cannot be used.
    pub fn image_source(&self, id: &ItemId) -> Option<ImageSource> {
        let dir = self.item_dir(id);
        let (path, linked) = match self.items.get(id)?.image.as_ref()? {
            ImageRef::File(name) => (dir.join(name.as_str()), false),
            ImageRef::Link(path) => (path.clone(), true),
        };
        Some(ImageSource {
            path,
            linked,
            dir,
            thumbnails: self.root.join(".ruqoku").join("cache").join("thumbnails"),
            id: id.clone(),
            queue: Arc::downgrade(&self.queue),
        })
    }
}
