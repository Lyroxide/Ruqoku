//! A portable copy of the saved project, without this computer's working files.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::{COLLECTIONS, MANIFEST, Project};
use crate::fsx;
use crate::i18n::Lang;
use crate::save_queue::{SaveQueue, SaveStatus};
use crate::timestamp::Timestamp;
use crate::util;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Schedule {
    Off,
    OnClose,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupSettings {
    pub folder: PathBuf,
    pub schedule: Schedule,
    pub keep: u32,
}

impl BackupSettings {
    pub const DEFAULT_KEEP: u32 = 7;
    pub const MAX_KEEP: u32 = 999;
}

#[derive(Clone)]
pub struct Source {
    root: PathBuf,
    key: String,
    queue: Arc<SaveQueue>,
}

pub struct Saved {
    pub path: PathBuf,
    pub cleanup_error: Option<io::Error>,
}

#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("choose a folder outside the project")]
    InsideProject,
    #[error("unsafe file or folder: {0}")]
    Unsafe(PathBuf),
    #[error("the project changed while making the backup")]
    Changed,
    #[error("the project manifest is missing, invalid, or belongs to another project")]
    Manifest,
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Zip(#[from] zip::result::ZipError),
}

impl BackupError {
    pub fn message(&self, lang: Lang) -> String {
        match self {
            Self::InsideProject => lang.t("backup.outside"),
            Self::Unsafe(path) => lang.t_args("backup.unsafe", &[("path", &path.to_string_lossy())]),
            Self::Changed => lang.t("backup.changed"),
            Self::Manifest => lang.t("backup.manifest"),
            Self::Io(_) | Self::Zip(_) => self.to_string(),
        }
    }
}

// Copies of a project have the same manifest ID. They must not prune each other's archives.
fn project_key(root: &Path, id: &str) -> String {
    let mut hash = blake3::Hasher::new();
    hash.update(root.as_os_str().as_encoded_bytes()).update(&[0]).update(id.as_bytes());
    hash.finalize().to_hex()[..24].to_string()
}

impl Source {
    pub fn new(project: &Project) -> Self {
        let root = project.root().canonicalize().unwrap_or_else(|_| project.root().to_owned());
        let key = project_key(&root, &project.manifest().id);
        Self { root, key, queue: project.queue().clone() }
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn directory(&self, folder: &Path) -> PathBuf {
        let name = self.root.file_name().unwrap_or_default().to_string_lossy();
        let name = util::sanitize_folder_name(&name.chars().take(40).collect::<String>());
        folder.join(format!("Ruqoku-{name}-{}", &self.key[..12]))
    }

    pub fn check_folder(&self, path: &Path) -> Result<PathBuf, BackupError> {
        let folder = path.canonicalize()?;
        if !path.is_absolute() || !folder.is_dir() || folder.to_str().is_none() {
            return Err(BackupError::Unsafe(path.into()));
        }
        let root = self.root.canonicalize()?;
        let dir = self.directory(&folder);
        if folder.starts_with(&root) || dir == root {
            return Err(BackupError::InsideProject);
        }
        if fsx::is_redirection(&dir) {
            return Err(BackupError::Unsafe(dir));
        }
        Ok(folder)
    }

    pub fn write(&self, settings: &BackupSettings) -> Result<Saved, BackupError> {
        let folder = self.check_folder(&settings.folder)?;
        if folder != settings.folder {
            return Err(BackupError::Unsafe(settings.folder.clone()));
        }
        let dir = self.directory(&folder);
        fsx::create_dir_durable(&dir)?;
        let version = self.queue.version();
        if !matches!(self.queue.status(), SaveStatus::Saved) {
            return Err(BackupError::Changed);
        }
        let files = inventory(&self.root)?;
        let (manifest, _, _) =
            Project::read_and_verify_manifest(&self.root, Lang::En).map_err(|_| BackupError::Manifest)?;
        let roots = [&manifest.manuscript, &manifest.research, &manifest.trash];
        if project_key(&self.root, &manifest.id) != self.key
            || roots.iter().any(|id| !self.root.join("items").join(id.as_str()).join("item.toml").is_file())
        {
            return Err(BackupError::Manifest);
        }

        let now = Timestamp::now().to_local();
        let name = format!(
            "ruqoku-{}-{:02}{:02}{:02}-{}.zip",
            now.date(), now.hour(), now.minute(), now.second(), util::new_ulid()
        );
        let path = dir.join(&name);
        let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
        let marker = format!("Ruqoku {} {name}", self.key);
        write_zip(temp.as_file_mut(), &self.root, &files, &marker)?;
        fsx::full_flush(temp.as_file())?;
        verify(temp.reopen()?, &files)?;
        if files != inventory(&self.root)? || self.queue.version() != version {
            return Err(BackupError::Changed);
        }

        temp.persist_noclobber(&path).map_err(|e| e.error)?;
        fsx::flush_dir(&dir)?;
        let cleanup_error = prune(&dir, &path, &self.key, settings.keep.saturating_sub(1) as usize).err();
        Ok(Saved { path, cleanup_error })
    }
}

#[derive(PartialEq, Eq)]
struct Entry {
    name: String,
    length: u64,
    modified: SystemTime,
}

fn inventory(root: &Path) -> Result<Vec<Entry>, BackupError> {
    let mut files = Vec::new();
    for name in [MANIFEST, COLLECTIONS, ".gitignore", "items", "memo-images", "history"] {
        let path = root.join(name);
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound && !matches!(name, MANIFEST | "items") => continue,
            Err(e) => return Err(e.into()),
        };
        if meta.is_dir() != matches!(name, "items" | "memo-images" | "history") {
            return Err(BackupError::Unsafe(path));
        }
        collect(root, name.to_owned(), meta, &mut files)?;
    }
    files.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    Ok(files)
}

fn collect(root: &Path, name: String, meta: fs::Metadata, files: &mut Vec<Entry>) -> Result<(), BackupError> {
    let path = root.join(&name);
    if fsx::is_redirection(&path) || !(meta.is_dir() || meta.is_file()) {
        return Err(BackupError::Unsafe(path));
    }
    if meta.is_file() {
        files.push(Entry { name, length: meta.len(), modified: meta.modified()? });
        return Ok(());
    }
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let leaf = entry.file_name();
        let Some(leaf) = leaf.to_str().filter(|s| !s.contains(['\\', ':'])) else {
            return Err(BackupError::Unsafe(entry.path()));
        };
        if leaf.starts_with('.') && (leaf.ends_with(".tmp") || leaf.ends_with(".next")) {
            continue;
        }
        collect(root, format!("{name}/{leaf}"), entry.metadata()?, files)?;
    }
    Ok(())
}

fn write_zip(dest: &mut File, root: &Path, files: &[Entry], marker: &str) -> Result<(), BackupError> {
    let mut zip = ZipWriter::new(BufWriter::new(dest));
    zip.set_comment(marker)?;
    let offset = crate::timestamp::local_offset();
    for entry in files {
        let path = root.join(&entry.name);
        let method = match path.extension().and_then(|s| s.to_str()) {
            Some("txt" | "toml" | "ruqoku" | "jsonl" | "html" | "css" | "svg") => CompressionMethod::Deflated,
            _ => CompressionMethod::Stored,
        };
        let modified = time::OffsetDateTime::from(entry.modified).to_offset(offset);
        let date = zip::DateTime::from_date_and_time(
            modified.year() as u16,
            modified.month() as u8,
            modified.day(),
            modified.hour(),
            modified.minute(),
            modified.second(),
        )
        .unwrap_or_default();
        let options = SimpleFileOptions::default()
            .compression_method(method)
            .last_modified_time(date)
            .large_file(entry.length >= u32::MAX as u64);
        zip.start_file(&entry.name, options)?;
        if fsx::is_redirection(&path) {
            return Err(BackupError::Unsafe(path));
        }
        if io::copy(&mut File::open(path)?, &mut zip)? != entry.length {
            return Err(BackupError::Changed);
        }
    }
    zip.finish()?.flush()?;
    Ok(())
}

fn verify(file: File, files: &[Entry]) -> Result<(), BackupError> {
    let mut archive = ZipArchive::new(BufReader::new(file))?;
    if archive.len() != files.len() {
        return Err(io::Error::other("Incomplete ZIP directory").into());
    }
    for entry in files {
        let mut reader = archive.by_name(&entry.name)?;
        // Reading through EOF also checks the ZIP entry's CRC.
        if io::copy(&mut reader, &mut io::sink())? != entry.length {
            return Err(io::Error::other("Incomplete ZIP entry").into());
        }
    }
    Ok(())
}

fn prune(dir: &Path, current: &Path, key: &str, keep_old: usize) -> io::Result<()> {
    let mut old = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path == current || !entry.file_type()?.is_file() || fsx::is_redirection(&path) {
            continue;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(stem) = name.strip_prefix("ruqoku-").and_then(|s| s.strip_suffix(".zip")) else { continue };
        let Some((_, id)) = stem.rsplit_once('-').filter(|(_, id)| util::is_ulid(id)) else { continue };
        let marker = format!("Ruqoku {key} {name}");
        let archive = ZipArchive::new(BufReader::new(File::open(&path)?));
        if archive.is_ok_and(|z| z.comment() == marker.as_bytes()) {
            old.push((id.to_string(), path));
        }
    }
    old.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    for (_, path) in old.into_iter().skip(keep_old) {
        fsx::remove_durable(&path)?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write fixtures and damaged files directly")]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::notation;
    use crate::project::{ItemKind, Place, SnapshotKind, Template, TextKind, WritingMode};

    fn sample() -> (tempfile::TempDir, Project, BackupSettings) {
        let temp = tempfile::tempdir().unwrap();
        let root = Project::create(temp.path(), "潮待駅", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
        let project = Project::open_unlocked(&root, Lang::Ja).unwrap();
        let folder = temp.path().canonicalize().unwrap();
        let settings = BackupSettings { folder, schedule: Schedule::OnClose, keep: 2 };
        (temp, project, settings)
    }

    #[test]
    fn backup_reopens_as_an_independent_project() {
        let (temp, mut p, settings) = sample();
        let chapter = p.create_item(ItemKind::Text, "第一話", Place::LastIn(p.manifest().manuscript.clone())).unwrap();
        let doc = notation::read_document("｜東京《とうきょう》の《《夜》》");
        p.save_text(&chapter, doc.clone(), Vec::new());
        p.save_plain(&chapter, TextKind::Notes, "あらすじ");
        let snap = p.take_snapshot(&chapter, &doc, SnapshotKind::Manual, "before", None);
        p.queue().flush(Duration::from_secs(5)).unwrap();
        for file in ["memo-images/写真.jpg", "history/2026-11.jsonl", ".ruqoku/cache/a", ".git/index", "items/.a.next"]
        {
            let path = p.root().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"data").unwrap();
        }
        let source = Source::new(&p);
        let result = source.write(&settings).unwrap();
        assert!(result.cleanup_error.is_none());
        let mut zip = ZipArchive::new(File::open(result.path).unwrap()).unwrap();
        let copy = temp.path().join("copy");
        zip.extract(&copy).unwrap();
        assert_eq!(fs::read(copy.join("memo-images/写真.jpg")).unwrap(), b"data");
        assert!(copy.join("history/2026-11.jsonl").exists());
        for name in [".git", ".ruqoku", "items/.a.next"] {
            assert!(!copy.join(name).exists());
        }
        let reopened = Project::open_unlocked(&copy, Lang::Ja).unwrap();
        assert_eq!(reopened.body_file(&chapter).read().unwrap().doc, doc);
        assert_eq!(reopened.plain_file(&chapter, TextKind::Notes).read().unwrap(), "あらすじ");
        assert_eq!(reopened.snapshots(&chapter).read(&snap.id).unwrap(), doc);
        assert_ne!(Source::new(&reopened).key(), source.key());
    }

    #[test]
    fn backup_only_prunes_its_own_older_archives_after_success() {
        let (_temp, p, mut settings) = sample();
        let source = Source::new(&p);
        let first = source.write(&settings).unwrap().path;
        let dir = first.parent().unwrap();
        let other = dir.join(format!("ruqoku-2025-01-01-000000-{}.zip", util::new_ulid()));
        let personal = dir.join(format!("ruqoku-personal-{}.zip", util::new_ulid()));
        fs::copy(&first, &personal).unwrap();
        fs::write(&other, b"not an archive").unwrap();
        let second = source.write(&settings).unwrap().path;
        assert!(first.exists() && second.exists());
        let third = source.write(&settings).unwrap().path;
        assert!(!first.exists() && second.exists() && third.exists());
        settings.keep = 1;
        let newest = source.write(&settings).unwrap().path;
        assert!(newest.exists() && !second.exists() && !third.exists());
        fs::write(p.root().join(MANIFEST), b"broken").unwrap();
        assert!(matches!(source.write(&settings), Err(BackupError::Manifest)));
        assert!(newest.exists() && other.exists() && personal.exists());
        assert_eq!(fs::read_dir(dir).unwrap().count(), 3);
    }

    #[test]
    fn backup_verification_rejects_damaged_file_contents() {
        let (_temp, p, settings) = sample();
        fs::create_dir_all(p.root().join("memo-images")).unwrap();
        fs::write(p.root().join("memo-images/a.png"), b"unique-payload").unwrap();
        let path = Source::new(&p).write(&settings).unwrap().path;
        let mut bytes = fs::read(&path).unwrap();
        let start = bytes.windows(14).position(|w| w == b"unique-payload").unwrap();
        bytes[start] ^= 1;
        fs::write(&path, bytes).unwrap();
        assert!(verify(File::open(path).unwrap(), &inventory(p.root()).unwrap()).is_err());
    }

    #[test]
    fn backup_does_not_follow_links_or_archive_itself() {
        let (temp, p, settings) = sample();
        let source = Source::new(&p);
        assert!(matches!(source.check_folder(&p.root().join("items")), Err(BackupError::InsideProject)));
        assert!(source.check_folder(&temp.path().join("absent")).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let alias = temp.path().join("alias");
            symlink(p.root(), &alias).unwrap();
            assert!(matches!(source.check_folder(&alias), Err(BackupError::InsideProject)));
            let good = source.write(&settings).unwrap().path;
            symlink(temp.path(), p.root().join("items/escape")).unwrap();
            assert!(matches!(source.write(&settings), Err(BackupError::Unsafe(_))));
            assert!(good.exists());
        }
        #[cfg(not(unix))]
        drop(settings);
    }
}
