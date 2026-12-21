//! A portable copy of the saved project, without this computer's working files.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::{MANIFEST, Project};
use crate::fsx;
use crate::i18n::Lang;
use crate::journal::{self, OpStep, Operation};
use crate::save_queue::SaveQueue;
use crate::timestamp::{Day, Timestamp};
use crate::util;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Schedule {
    Off,
    OnClose,
    Daily,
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
pub(super) fn project_key(root: &Path, id: &str) -> String {
    let mut hash = blake3::Hasher::new();
    hash.update(root.as_os_str().as_encoded_bytes()).update(&[0]).update(id.as_bytes());
    hash.finalize().to_hex()[..24].to_string()
}

fn bound_key(root: &Path, id: &str) -> String {
    let key = project_key(root, id);
    let alias = root.join(".ruqoku/backup-key");
    if !fsx::redirected_in(root, &alias)
        && let Ok(s) = fs::read_to_string(alias)
        && let Some((expected, old)) = s.trim().split_once('\n')
        && expected == key
        && old.len() == 24
        && old.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return old.into();
    }
    key
}

impl Source {
    pub fn new(project: &Project) -> Self {
        let root = project.root().canonicalize().unwrap_or_else(|_| project.root().to_owned());
        let key = bound_key(&root, &project.manifest().id);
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
        self.write_at(settings, Timestamp::now(), || true)
    }

    /// A daily job may wait for history writes. Use its original local day
    /// and recheck permission before publishing or removing anything.
    pub fn write_at(
        &self,
        settings: &BackupSettings,
        now: Timestamp,
        enabled: impl Fn() -> bool,
    ) -> Result<Saved, BackupError> {
        let revision = self.queue.saved_revision().ok_or(BackupError::Changed)?;
        let folder = self.check_folder(&settings.folder)?;
        if folder != settings.folder {
            return Err(BackupError::Unsafe(settings.folder.clone()));
        }
        let dir = self.directory(&folder);
        fsx::create_dir_durable(&dir)?;
        let now = now.to_local();
        if settings.schedule == Schedule::Daily
            && let Some(archive) = archives(&dir, &self.key, Some(now.date()))?.pop()
        {
            return Ok(Saved { path: archive.path, cleanup_error: None });
        }
        let files = inventory(&self.root, &self.key)?;
        let base = format!("ruqoku-{}-{:02}{:02}{:02}", now.date(), now.hour(), now.minute(), now.second());
        let name = super::naming::Names::default().file(&base, ".zip", |n| super::naming::occupied(&dir.join(n)));
        let path = dir.join(&name);
        let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
        let marker = format!("Ruqoku {} {name}", self.key);
        write_zip(temp.as_file_mut(), &self.root, &files, &marker)?;
        fsx::full_flush(temp.as_file())?;
        verify(temp.reopen()?, &files)?;
        if files != inventory(&self.root, &self.key)? || !enabled() || self.queue.saved_revision() != Some(revision) {
            return Err(BackupError::Changed);
        }

        temp.persist_noclobber(&path).map_err(|e| e.error)?;
        fsx::flush_dir(&dir)?;
        let cleanup_error = prune(&dir, &path, &self.key, settings.keep.saturating_sub(1) as usize, enabled).err();
        Ok(Saved { path, cleanup_error })
    }
}

#[derive(PartialEq, Eq)]
struct Entry {
    name: String,
    length: u64,
    modified: SystemTime,
}

/// Capture every original file the conversion will move, remove or rewrite.
/// Unrelated files and skipped links are not read and stay where they were.
fn conversion_files(root: &Path, op: &Operation) -> Result<Vec<Entry>, BackupError> {
    let mut files = Vec::new();
    for step in op.steps() {
        let path = match step {
            OpStep::Move { from, .. } => from,
            OpStep::Remove { path } | OpStep::Write { path, new: false, .. } => path,
            _ => continue,
        };
        if fsx::redirected_in(root, path) {
            return Err(BackupError::Unsafe(path.clone()));
        }
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_file() => meta,
            Ok(_) => return Err(BackupError::Unsafe(path.clone())),
            Err(e) if e.kind() == io::ErrorKind::NotFound && matches!(step, OpStep::Write { .. }) => continue,
            Err(e) => return Err(io::Error::new(e.kind(), format!("{}: {e}", path.display())).into()),
        };
        let name = journal::relative(root, path).ok_or_else(|| BackupError::Unsafe(path.clone()))?;
        if name.contains([':', '\\']) {
            return Err(BackupError::Unsafe(path.clone()));
        }
        collect(root, name, meta, &mut files)?;
    }
    files.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    files.dedup_by(|a, b| a.name == b.name);
    Ok(files)
}

const ORIGINAL: &str = "Ruqoku before conversion";

fn matches_original(path: &Path, root: &Path, files: &[Entry]) -> Result<bool, BackupError> {
    let mut zip = ZipArchive::new(BufReader::new(File::open(path)?))?;
    if zip.comment() != ORIGINAL.as_bytes() || zip.len() != files.len() {
        return Ok(false);
    }
    for entry in files {
        let mut archived = zip.by_name(&entry.name)?;
        let original = root.join(&entry.name);
        if archived.size() != entry.length || fsx::redirected_in(root, &original) {
            return Ok(false);
        }
        let mut a = blake3::Hasher::new();
        let mut b = blake3::Hasher::new();
        io::copy(&mut archived, &mut a)?;
        io::copy(&mut File::open(original)?, &mut b)?;
        if a.finalize() != b.finalize() {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(super) fn before_conversion(root: &Path, op: &Operation) -> Result<(), BackupError> {
    let dir = root.join(".ruqoku");
    if fsx::redirected_in(root, &dir) {
        return Err(BackupError::Unsafe(dir));
    }
    fsx::create_dir_durable(&dir)?;
    let files = conversion_files(root, op)?;
    let mut names = super::naming::Names::default();
    let path = loop {
        let name = names.file("before-conversion", ".zip", |_| false);
        let path = dir.join(name);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => break path,
            Err(e) => return Err(e.into()),
            Ok(m)
                if m.is_file()
                    && !fsx::is_redirection(&path)
                    && matches_original(&path, root, &files).unwrap_or(false) =>
            {
                return Ok(());
            }
            _ => {}
        }
    };
    let temp = fsx::temp_path(&path);
    let mut file = File::create_new(&temp)?;
    let result = (|| {
        write_zip(&mut file, root, &files, ORIGINAL)?;
        fsx::full_flush(&file)?;
        drop(file);
        verify(File::open(&temp)?, &files)?;
        if files != conversion_files(root, op)? {
            return Err(BackupError::Changed);
        }
        fsx::move_file(&temp, &path, &fsx::Real)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn inventory(root: &Path, key: &str) -> Result<Vec<Entry>, BackupError> {
    let mut files = Vec::new();
    let path = root.join(MANIFEST);
    if fsx::is_redirection(&path) {
        return Err(BackupError::Unsafe(path));
    }
    let index = super::storage::parse(root, &fs::read(path)?, Lang::En).map_err(|_| BackupError::Manifest)?;
    let m = &index.manifest;
    if bound_key(root, &m.id) != key {
        return Err(BackupError::Manifest);
    }
    for id in [&m.manuscript, &m.research, &m.trash] {
        if !index.items.get(id).is_some_and(|it| it.kind == super::ItemKind::Root) {
            return Err(BackupError::Manifest);
        }
    }
    let mut names = vec![MANIFEST, ".gitignore", super::DATA];
    for item in index.items.values().filter(|i| i.kind == super::ItemKind::Root) {
        names.push(index.files[&item.id].path.file_name().and_then(|n| n.to_str()).ok_or(BackupError::Manifest)?);
    }
    for name in names {
        let path = root.join(name);
        if fsx::redirected_in(root, &path) {
            return Err(BackupError::Unsafe(path));
        }
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound && matches!(name, ".gitignore" | super::DATA) => continue,
            Err(e) => return Err(e.into()),
        };
        if meta.is_dir() == matches!(name, MANIFEST | ".gitignore") {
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
    files.push(Entry { name: format!("{name}/"), length: 0, modified: meta.modified()? });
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
        if entry.name.ends_with('/') {
            zip.add_directory(&entry.name, options)?;
            continue;
        }
        zip.start_file(&entry.name, options)?;
        if fsx::redirected_in(root, &path) {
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

struct Archive {
    path: PathBuf,
    order: (SystemTime, u64),
}

// An existing ZIP is also the daily receipt on reopening. Check its data
// before skipping a day's backup. Pruning needs only the ownership marker.
fn archives(dir: &Path, key: &str, day: Option<Day>) -> io::Result<Vec<Archive>> {
    let mut found = Vec::new();
    let prefix = day.map_or_else(|| "ruqoku-".to_string(), |d| format!("ruqoku-{d}-"));
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_file() || fsx::is_redirection(&path) {
            continue;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(stem) = name.strip_prefix(&prefix).and_then(|s| s.strip_suffix(".zip")) else { continue };
        let ordinal =
            stem.strip_suffix(')').and_then(|s| s.rsplit_once(" (")).and_then(|(_, n)| n.parse().ok()).unwrap_or(1);
        let marker = format!("Ruqoku {key} {name}");
        let Ok(mut zip) = ZipArchive::new(BufReader::new(File::open(&path)?)) else { continue };
        if zip.comment() != marker.as_bytes() {
            continue;
        }
        if day.is_some()
            && ((zip.by_name(MANIFEST).is_err() && zip.by_name(super::LEGACY_MANIFEST).is_err())
                || !(0..zip.len())
                    .all(|i| zip.by_index(i).is_ok_and(|mut file| io::copy(&mut file, &mut io::sink()).is_ok())))
        {
            continue;
        }
        found.push(Archive { path, order: (entry.metadata()?.modified()?, ordinal) });
        if day.is_some() {
            break;
        }
    }
    Ok(found)
}

fn prune(dir: &Path, current: &Path, key: &str, keep_old: usize, enabled: impl Fn() -> bool) -> io::Result<()> {
    let mut old = archives(dir, key, None)?;
    old.retain(|a| a.path != current);
    old.sort_unstable_by_key(|a| std::cmp::Reverse(a.order));
    for archive in old.into_iter().skip(keep_old) {
        if !enabled() {
            break;
        }
        fsx::remove_durable(&archive.path)?;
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
        let root = Project::create(temp.path(), "鷺坂の白地図", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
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
        p.save_layouts(&Default::default());
        let snap = p.take_snapshot(&chapter, &doc, SnapshotKind::Manual, "before", None);
        p.queue().flush(Duration::from_secs(5)).unwrap();
        for file in [
            ".ruqoku/data/memo-images/写真.jpg",
            ".ruqoku/data/history/2026-11.jsonl",
            ".ruqoku/cache/a",
            ".git/index",
            "原稿/.a.next",
        ] {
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
        assert_eq!(fs::read(copy.join(".ruqoku/data/memo-images/写真.jpg")).unwrap(), b"data");
        assert!(copy.join(".ruqoku/data/history/2026-11.jsonl").exists());
        assert!(copy.join(".ruqoku/data/layouts.json").exists());
        for name in [".git", ".ruqoku/cache", ".ruqoku/workspace.json", "原稿/.a.next"] {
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
        let other = dir.join(format!("ruqoku-2025-01-01-000000-{}.zip", crate::timestamp::file_stamp()));
        let personal = dir.join(format!("ruqoku-personal-{}.zip", crate::timestamp::file_stamp()));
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
    fn daily_backup_needs_a_successful_project_save_not_window_state() {
        let (_temp, mut p, _) = sample();
        let today = Timestamp::now().local_date();
        let saved = |p: &Project| {
            p.queue().flush(Duration::from_secs(5)).unwrap();
            p.queue().saved_revision().filter(|r| r.saved_on(today))
        };
        p.save_workspace_state(&Default::default());
        assert_eq!(saved(&p), None);
        let id = p.create_item(ItemKind::Text, "海", Place::LastIn(p.manifest().manuscript.clone())).unwrap();
        let first = saved(&p).unwrap();
        p.save_workspace_state(&Default::default());
        assert_eq!(saved(&p), Some(first));
        p.save_plain(&id, TextKind::Notes, "次の章");
        assert_eq!(p.queue().saved_revision(), None, "still saving");
        let second = saved(&p).unwrap();
        assert_ne!(first, second);
        assert!(!second.saved_on(today.next_day().unwrap()));
        p.take_snapshot(&id, &notation::read_document("海"), SnapshotKind::Manual, "before", None);
        assert_ne!(saved(&p), Some(second));
    }

    #[test]
    fn daily_backup_uses_the_archive_across_reopens_and_rolls_over_at_local_midnight() {
        let (_temp, p, mut settings) = sample();
        settings.schedule = Schedule::Daily;
        let midnight = Timestamp::now().local_date().midnight().assume_offset(crate::timestamp::local_offset());
        let before = Timestamp::from_unix(midnight.unix_timestamp() - 1).unwrap();
        let after = Timestamp::from_unix(midnight.unix_timestamp()).unwrap();
        let root = p.root().to_owned();
        let first = Source::new(&p).write_at(&settings, before, || true).unwrap().path;
        drop(p);
        let reopened = Project::open_unlocked(&root, Lang::Ja).unwrap();
        let source = Source::new(&reopened);
        assert_eq!(source.write_at(&settings, before, || true).unwrap().path, first);
        let second = source.write_at(&settings, after, || true).unwrap().path;
        assert_ne!(first, second);
        assert_eq!(source.write_at(&settings, after, || true).unwrap().path, second);
        assert_eq!(fs::read_dir(second.parent().unwrap()).unwrap().count(), 2);
    }

    #[test]
    fn daily_backup_discards_a_stale_or_cancelled_copy_before_pruning() {
        let (_temp, mut p, mut settings) = sample();
        let id = p.create_item(ItemKind::Text, "海", Place::LastIn(p.manifest().manuscript.clone())).unwrap();
        p.queue().flush(Duration::from_secs(5)).unwrap();
        let source = Source::new(&p);
        settings.keep = 1;
        settings.schedule = Schedule::Daily;
        let midnight = Timestamp::now().local_date().midnight().assume_offset(crate::timestamp::local_offset());
        let yesterday = Timestamp::from_unix(midnight.unix_timestamp() - 1).unwrap();
        let now = Timestamp::now();
        let old = source.write_at(&settings, yesterday, || true).unwrap().path;
        let stale = source.write_at(&settings, now, || {
            p.save_plain(&id, TextKind::Notes, "新しいメモ");
            true
        });
        assert!(matches!(stale, Err(BackupError::Changed)));
        p.queue().flush(Duration::from_secs(5)).unwrap();
        assert!(matches!(source.write_at(&settings, now, || false), Err(BackupError::Changed)));
        assert!(old.exists());
        assert_eq!(fs::read_dir(old.parent().unwrap()).unwrap().count(), 1);

        let current = source
            .write_at(&settings, now, || {
                p.save_workspace_state(&Default::default());
                p.queue().flush(Duration::from_secs(5)).unwrap();
                true
            })
            .unwrap();
        assert!(current.cleanup_error.is_none() && !old.exists());
        let mut zip = ZipArchive::new(File::open(current.path).unwrap()).unwrap();
        let notes = zip.by_name(&format!(".ruqoku/data/attachments/{}/notes.txt", id.as_str())).unwrap();
        assert_eq!(io::read_to_string(notes).unwrap(), "新しいメモ");
    }

    #[test]
    fn backup_verification_rejects_damaged_file_contents() {
        let (_temp, p, mut settings) = sample();
        fs::create_dir_all(p.root().join(".ruqoku/data/memo-images")).unwrap();
        fs::write(p.root().join(".ruqoku/data/memo-images/a.png"), b"unique-payload").unwrap();
        settings.schedule = Schedule::Daily;
        let path = Source::new(&p).write(&settings).unwrap().path;
        let mut bytes = fs::read(&path).unwrap();
        let start = bytes.windows(14).position(|w| w == b"unique-payload").unwrap();
        bytes[start] ^= 1;
        fs::write(&path, bytes).unwrap();
        assert!(verify(File::open(&path).unwrap(), &inventory(p.root(), Source::new(&p).key()).unwrap()).is_err());
        let retry = Source::new(&p).write(&settings).unwrap();
        assert_ne!(retry.path, path, "a damaged ZIP doesn't count as today's backup");
    }

    #[test]
    fn backup_does_not_follow_links_or_archive_itself() {
        let (temp, p, settings) = sample();
        let source = Source::new(&p);
        assert!(matches!(source.check_folder(&p.root().join("原稿")), Err(BackupError::InsideProject)));
        assert!(source.check_folder(&temp.path().join("absent")).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let alias = temp.path().join("alias");
            symlink(p.root(), &alias).unwrap();
            assert!(matches!(source.check_folder(&alias), Err(BackupError::InsideProject)));
            let good = source.write(&settings).unwrap().path;
            symlink(temp.path(), p.root().join("原稿/escape")).unwrap();
            assert!(matches!(source.write(&settings), Err(BackupError::Unsafe(_))));
            assert!(good.exists());
        }
        #[cfg(not(unix))]
        drop(settings);
    }
}
