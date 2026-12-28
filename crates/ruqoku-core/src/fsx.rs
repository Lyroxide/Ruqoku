//! Atomic, durable file replacement.
//!
//! The platform commit steps sit behind [`Committer`] so that tests can stop
//! a write after any step.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// The steps of one atomic replacement, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    CreateTemp,
    WriteTemp,
    CopyPermissions,
    FlushTemp,
    Rename,
    FlushDir,
}

pub const STEPS: [Step; 6] =
    [Step::CreateTemp, Step::WriteTemp, Step::CopyPermissions, Step::FlushTemp, Step::Rename, Step::FlushDir];

/// A hook consulted before each step; returning an error aborts the write
/// there (failure injection).
pub trait Committer: Send + Sync {
    fn before(&self, _step: Step) -> io::Result<()> {
        Ok(())
    }

    /// Consulted before each step of a multi-file operation, counted
    /// from 0 across its whole run. An error stops the operation there as a
    /// crash would: nothing is tidied up, so a test can reopen the project
    /// and see what recovery makes of it.
    fn before_op_step(&self, _index: usize) -> io::Result<()> {
        Ok(())
    }

    /// Exclusive rename is a filesystem capability, not just an OS feature.
    fn rename_exclusive(&self, from: &Path, to: &Path) -> io::Result<()> {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            use rustix::fs::{CWD, RenameFlags, renameat_with};
            renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE).map_err(Into::into)
        }
        #[cfg(windows)]
        {
            windows_move(from, to, false, || Ok(()))
        }
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        {
            Err(io::ErrorKind::Unsupported.into())
        }
    }
}

pub struct Real;
impl Committer for Real {}

#[cfg(all(test, unix))]
pub(crate) struct NoExclusiveRename;
#[cfg(all(test, unix))]
impl Committer for NoExclusiveRename {
    fn rename_exclusive(&self, _: &Path, _: &Path) -> io::Result<()> {
        Err(io::Error::from_raw_os_error(libc::EINVAL))
    }
}

#[cfg(test)]
pub struct FailAt(pub Step);
#[cfg(test)]
impl Committer for FailAt {
    fn before(&self, step: Step) -> io::Result<()> {
        if step == self.0 { Err(io::Error::other(format!("injected failure at {step:?}"))) } else { Ok(()) }
    }
}

#[cfg(test)]
pub struct CrashAt(pub usize, pub std::sync::atomic::AtomicBool);
#[cfg(test)]
impl CrashAt {
    pub fn new(n: usize) -> CrashAt {
        CrashAt(n, std::sync::atomic::AtomicBool::new(false))
    }

    fn dead(&self) -> io::Result<()> {
        if self.1.load(std::sync::atomic::Ordering::SeqCst) { Err(io::Error::other("crashed")) } else { Ok(()) }
    }
}
#[cfg(test)]
impl Committer for CrashAt {
    fn before(&self, _step: Step) -> io::Result<()> {
        self.dead()
    }

    fn before_op_step(&self, index: usize) -> io::Result<()> {
        self.dead()?;
        if index == self.0 {
            self.1.store(true, std::sync::atomic::Ordering::SeqCst);
            return Err(io::Error::other("crash"));
        }
        Ok(())
    }
}

pub(crate) fn temp_path(target: &Path) -> PathBuf {
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let pid = std::process::id();
    let nonce: u32 = rand_u32();
    target.with_file_name(format!(".{name}.{pid}.{nonce:08x}.tmp"))
}

fn rand_u32() -> u32 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let t = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
    static C: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    t ^ C.fetch_add(0x9E37_79B9, std::sync::atomic::Ordering::Relaxed)
}

#[cfg(target_os = "macos")]
pub(crate) fn full_flush(f: &File) -> io::Result<()> {
    use rustix::io::retry_on_intr;

    let Err(err) = retry_on_intr(|| rustix::fs::fcntl_fullfsync(f)) else { return Ok(()) };
    let error = io::Error::from(err);
    if !unsupported(&error) && !matches!(error.raw_os_error(), Some(libc::ENOTSUP | libc::ENOTTY)) {
        return Err(error);
    }
    // File::sync_all would ask for F_FULLFSYNC again on macOS.
    retry_on_intr(|| rustix::fs::fsync(f)).map_err(Into::into)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn full_flush(f: &File) -> io::Result<()> {
    f.sync_all()
}

#[cfg(unix)]
pub(crate) fn flush_dir(dir: &Path) -> io::Result<()> {
    full_flush(&File::open(dir)?)
}

#[cfg(windows)]
pub(crate) fn flush_dir(_dir: &Path) -> io::Result<()> {
    // The write-through replace below makes the rename durable.
    Ok(())
}

#[cfg(unix)]
#[allow(clippy::disallowed_methods, reason = "this is the write path the lint points to")]
fn replace_file<E: From<io::Error>>(
    temp: &Path,
    target: &Path,
    mut check: impl FnMut() -> Result<(), E>,
) -> Result<(), E> {
    check()?;
    fs::rename(temp, target).map_err(E::from)
}

#[cfg(windows)]
fn replace_file<E: From<io::Error>>(temp: &Path, target: &Path, check: impl FnMut() -> Result<(), E>) -> Result<(), E> {
    windows_move(temp, target, true, check)
}

#[cfg(windows)]
#[allow(unsafe_code, reason = "MoveFileExW has no safe wrapper")]
fn windows_move<E: From<io::Error>>(
    temp: &Path,
    target: &Path,
    replace: bool,
    mut check: impl FnMut() -> Result<(), E>,
) -> Result<(), E> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW};
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    // The parent exists even for a new destination. Its canonical Windows
    // path carries the verbatim prefix needed for deep project trees.
    let wide = |p: &Path| -> io::Result<Vec<u16>> {
        let path = parent_dir(p).canonicalize()?.join(p.file_name().ok_or(io::ErrorKind::InvalidInput)?);
        Ok(path.as_os_str().encode_wide().chain(Some(0)).collect())
    };
    let (from, to) = (wide(temp)?, wide(target)?);
    let flags = MOVEFILE_WRITE_THROUGH | if replace { MOVEFILE_REPLACE_EXISTING } else { 0 };
    // A sharing violation (another program holding the file) is retried with back-off.
    let mut delay = std::time::Duration::from_millis(20);
    for attempt in 0..8 {
        // The program holding a sharing lock may have edited the target.
        check()?;
        // SAFETY: both paths are NUL-terminated UTF-16 buffers that outlive the call.
        let ok = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), flags) };
        if ok != 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if !matches!(err.raw_os_error(), Some(ERROR_SHARING_VIOLATION) | Some(ERROR_ACCESS_DENIED)) || attempt == 7 {
            return Err(err.into());
        }
        std::thread::sleep(delay);
        delay *= 2;
    }
    Ok(())
}

pub(crate) fn parent_dir(path: &Path) -> &Path {
    path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

/// Atomically and durably replaces `target` with `data`, keeping the original
/// file's permissions.
pub fn write_atomic(target: &Path, data: &[u8]) -> io::Result<()> {
    write_atomic_with(target, data, &Real)
}

pub fn write_atomic_with(target: &Path, data: &[u8], c: &dyn Committer) -> io::Result<()> {
    write_file(target, data, Publish::Replace, c, || Ok(()))
}

/// As [`write_atomic`], for a file outside a project that holds some of the
/// writer's text: nobody else on the computer may read it, even when the file
/// it replaces let them.
pub fn write_private_with(target: &Path, data: &[u8], c: &dyn Committer) -> io::Result<()> {
    write_file(target, data, Publish::Private, c, || Ok(()))
}

pub(crate) fn create_private_with(target: &Path, data: &[u8], c: &dyn Committer) -> io::Result<()> {
    write_file(target, data, Publish::NewPrivate, c, || Ok(()))
}

pub(crate) enum Publish {
    Replace,
    Private,
    NewPrivate,
}

#[cfg(unix)]
fn mode_no_more_readable_than_target(target: Option<&fs::Permissions>, private: bool) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    match target {
        Some(p) => (p.mode() & 0o777) | 0o600,
        None if private => 0o600,
        None => 0o666,
    }
}

pub(crate) fn write_file<E: From<io::Error>>(
    target: &Path,
    data: &[u8],
    publish: Publish,
    c: &dyn Committer,
    check: impl FnMut() -> Result<(), E>,
) -> Result<(), E> {
    let temp = temp_path(target);
    let private = !matches!(publish, Publish::Replace);
    let permissions = if private { None } else { fs::metadata(target).ok().map(|m| m.permissions()) };
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode_no_more_readable_than_target(permissions.as_ref(), private));
    }
    c.before(Step::CreateTemp)?;
    let mut f = options.open(&temp)?;
    let result = (|| {
        c.before(Step::WriteTemp)?;
        f.write_all(data)?;
        c.before(Step::CopyPermissions)?;
        if let Some(permissions) = permissions {
            fs::set_permissions(&temp, permissions)?;
        }
        c.before(Step::FlushTemp)?;
        full_flush(&f)?;
        drop(f);
        c.before(Step::Rename)?;
        if matches!(publish, Publish::NewPrivate) {
            move_file(&temp, target, c)?;
        } else {
            replace_file(&temp, target, check)?;
            c.before(Step::FlushDir)?;
            flush_dir(parent_dir(target))?;
        }
        Ok(())
    })();
    result.inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })
}

/// Renames a file written in full beside `target` over it, atomically and
/// durably: the commit of a staged file. It keeps the original
/// file's permissions.
pub fn commit_staged(staged: &Path, target: &Path) -> io::Result<()> {
    commit_checked(staged, target, || Ok(()))
}

pub(crate) fn commit_checked(staged: &Path, target: &Path, check: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    if let Ok(meta) = fs::metadata(target) {
        fs::set_permissions(staged, meta.permissions())?;
    }
    replace_file(staged, target, check)?;
    flush_dir(parent_dir(target))
}

/// Removes a file, durably; one already gone is not an error. A link is
/// removed itself, never what it points to.
pub fn remove_durable(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    }
    flush_dir(parent_dir(path))
}

/// A tree move must never replace a file the writer put at the destination.
/// The journal may replay it after the rename but before the directory flush.
pub(crate) fn move_file(from: &Path, to: &Path, c: &dyn Committer) -> io::Result<()> {
    move_entry(from, to, false, c)
}

pub(crate) fn move_directory(from: &Path, to: &Path, c: &dyn Committer) -> io::Result<()> {
    move_entry(from, to, true, c)
}

/// The two spellings must name one directory entry, not two hard links.
pub(crate) fn case_alias(from: &Path, to: &Path) -> bool {
    let (Some(a), Some(b)) = (from.file_name(), to.file_name()) else { return false };
    if from.parent() != to.parent()
        || a == b
        || a.to_string_lossy().to_uppercase() != b.to_string_lossy().to_uppercase()
    {
        return false;
    }
    if fs::symlink_metadata(from).is_err() || fs::symlink_metadata(to).is_err() {
        return false;
    }
    let Ok(entries) = fs::read_dir(parent_dir(from)) else { return false };
    let mut found = 0;
    for entry in entries {
        let Ok(entry) = entry else { return false };
        let name = entry.file_name();
        if name == a || name == b {
            found += 1;
        }
    }
    found == 1
}

#[cfg(unix)]
fn unsupported(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput)
        || matches!(e.raw_os_error(), Some(libc::ENOSYS | libc::EOPNOTSUPP))
}

#[cfg(unix)]
fn portable_move(from: &Path, to: &Path, directory: bool) -> io::Result<()> {
    if !directory {
        match fs::hard_link(from, to) {
            Ok(()) => {
                // Make the second name durable before dropping the first.
                flush_dir(parent_dir(to))?;
                return fs::remove_file(from);
            }
            Err(e) if unsupported(&e) || matches!(e.raw_os_error(), Some(libc::EPERM | libc::EMLINK)) => {}
            Err(e) => return Err(e),
        }
    }
    move_over_reservation(from, to, directory)
}

/// On a volume with neither primitive reserve the name exclusively.
/// Do not use exists() followed by a clobbering file rename.
#[cfg(unix)]
fn move_over_reservation(from: &Path, to: &Path, directory: bool) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let reservation = if directory {
        fs::create_dir(to)?;
        File::open(to)?
    } else {
        File::create_new(to)?
    };
    let ours = reservation.metadata()?;
    let untouched = || -> io::Result<bool> {
        let actual = fs::symlink_metadata(to)?;
        Ok((ours.dev(), ours.ino()) == (actual.dev(), actual.ino()) && (directory || actual.len() == 0))
    };
    if !untouched()? {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let result = replace_file(from, to, || Ok(()));
    // A transient failure must not leave our own placeholder blocking
    // the journal's next attempt. Never remove a replacement or contents.
    if result.is_err() && untouched().unwrap_or(false) {
        if directory {
            let _ = remove_empty(to);
        } else {
            let _ = remove_durable(to);
        }
    }
    result
}

fn move_entry(from: &Path, to: &Path, directory: bool, c: &dyn Committer) -> io::Result<()> {
    let parent = parent_dir(to);
    let right_kind = |meta: &fs::Metadata| if directory { meta.is_dir() } else { meta.is_file() };
    let source = match fs::symlink_metadata(from) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // A replay may already have moved the file. A missing source
            // alone isn't evidence of success: the destination must exist.
            if !fs::symlink_metadata(to).is_ok_and(|m| right_kind(&m)) {
                return Err(e);
            }
            if parent.is_dir() {
                flush_dir(parent)?;
            }
            return Ok(());
        }
        Ok(meta) if !right_kind(&meta) => return Err(io::Error::other("unexpected project entry type")),
        Err(e) => return Err(e),
        Ok(meta) => meta,
    };
    create_dir_durable(parent)?;
    if case_alias(from, to) {
        // A case-insensitive filesystem sees both names as occupied,
        // including when replaying a rename which already succeeded.
        replace_file(from, to, || Ok::<_, io::Error>(()))?;
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            // A crash between link and unlink left both names on disk.
            if !directory && fs::symlink_metadata(to).is_ok_and(|m| m.dev() == source.dev() && m.ino() == source.ino())
            {
                flush_dir(parent)?;
                return remove_durable(from);
            }
        }
        #[cfg(windows)]
        let _ = source;
        match c.rename_exclusive(from, to) {
            #[cfg(unix)]
            Err(e) if unsupported(&e) => portable_move(from, to, directory)?,
            result => result?,
        }
    }
    flush_dir(parent)?;
    if parent_dir(from) != parent {
        flush_dir(parent_dir(from))?;
    }
    Ok(())
}

pub(crate) fn create_empty(path: &Path) -> io::Result<()> {
    let parent = parent_dir(path);
    create_dir_durable(parent)?;
    File::create_new(path)?.sync_all()?;
    flush_dir(parent)
}

/// Remove a managed directory only if nothing else is in it. In particular
/// a tree move or emptying Trash must not delete unrecognised user files.
pub(crate) fn remove_empty(path: &Path) -> io::Result<()> {
    match fs::remove_dir(path) {
        Ok(()) => flush_dir(parent_dir(path)),
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::DirectoryNotEmpty) => Ok(()),
        Err(e) => Err(e),
    }
}

/// A machine-local hint for keeping notes and links with a file renamed
/// outside the app. Creation time distinguishes reused file numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct Identity {
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    number: u64,
    #[cfg(windows)]
    volume_file: Option<(u64, u64)>,
    created: Option<std::time::Duration>,
}

#[cfg(windows)]
fn windows_file_number(path: &Path) -> Option<(u64, u64)> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT};
    // A metadata-only handle works for folders too. Do not follow a
    // junction substituted between the directory listing and this open.
    let file = OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .ok()?;
    let info = winapi_util::file::information(&file).ok()?;
    (info.file_index() != 0).then(|| (info.volume_serial_number(), info.file_index()))
}

pub(crate) fn identity(_path: &Path, meta: &fs::Metadata) -> Identity {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    Identity {
        #[cfg(unix)]
        device: meta.dev(),
        #[cfg(unix)]
        number: meta.ino(),
        #[cfg(windows)]
        volume_file: windows_file_number(_path),
        created: meta.created().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()),
    }
}

/// Check every component below the chosen project root, not just the leaf.
pub(crate) fn redirected_in(root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else { return true };
    let mut current = root.to_owned();
    for part in rel.components() {
        let std::path::Component::Normal(name) = part else { return true };
        current.push(name);
        if is_redirection(&current) {
            return true;
        }
    }
    false
}

/// Removes a folder with everything in it, durably; one already gone is not
/// an error. A folder that is a link is removed as a link, so nothing
/// outside it is touched.
pub fn remove_dir_durable(path: &Path) -> io::Result<()> {
    let r = if is_redirection(path) {
        fs::remove_file(path).or_else(|_| fs::remove_dir(path))
    } else {
        fs::remove_dir_all(path)
    };
    match r {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    }
    flush_dir(parent_dir(path))
}

/// Read a regular file up to `limit` bytes.
pub fn read_capped(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    read_regular(path, limit).map(|(bytes, _)| bytes)
}

pub(crate) fn read_text(path: &Path) -> io::Result<String> {
    io::read_to_string(open_regular(path)?.0)
}

/// Reads a file with the size and modification time of what was read, from
/// the same open file, so that the two describe the same content.
pub fn read_with_meta(path: &Path) -> io::Result<(Vec<u8>, fs::Metadata)> {
    read_regular(path, u64::MAX)
}

fn open_regular(path: &Path) -> io::Result<(File, fs::Metadata)> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        // A FIFO must not stall an import before we can check its type.
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok((file, meta))
}

fn read_regular(path: &Path, limit: u64) -> io::Result<(Vec<u8>, fs::Metadata)> {
    let (file, meta) = open_regular(path)?;
    if meta.len() > limit {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    // The file can grow after the metadata check.
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok((bytes, meta))
}

/// Creates `dir` and any missing parents, flushing each new folder's parent
/// so that the folders survive power loss like the files in them.
pub fn create_dir_durable(dir: &Path) -> io::Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    let parent = dir.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(p) = parent {
        create_dir_durable(p)?;
    }
    match fs::create_dir(dir) {
        Ok(()) => flush_dir(parent.unwrap_or(Path::new("."))),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && dir.is_dir() => Ok(()),
        Err(e) => Err(e),
    }
}

/// Match only the names made by `temp_path`. A writer's .notes.tmp is
/// not ours to delete, even in a managed chapter folder.
pub(crate) fn write_temp(name: &str) -> bool {
    let Some(stem) = name.strip_prefix('.').and_then(|n| n.strip_suffix(".tmp")) else { return false };
    let Some((rest, nonce)) = stem.rsplit_once('.') else { return false };
    let Some((target, pid)) = rest.rsplit_once('.') else { return false };
    !target.is_empty() && pid.parse::<u32>().is_ok() && nonce.len() == 8 && nonce.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Called only at startup under the project lock, never during a live scan.
pub(crate) fn clean_stale_temps(dir: &Path, recursive: bool) {
    let mut dirs = vec![dir.to_owned()];
    while let Some(dir) = dirs.pop() {
        if is_redirection(&dir) {
            continue;
        }
        let Ok(rd) = fs::read_dir(dir) else { continue };
        for e in rd.flatten() {
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_file() && e.file_name().to_str().is_some_and(write_temp) && !is_redirection(&e.path()) {
                let _ = fs::remove_file(e.path());
            } else if recursive && kind.is_dir() {
                dirs.push(e.path());
            }
        }
    }
}

/// Whether `p` is a symbolic link or other redirection.
pub fn is_redirection(p: &Path) -> bool {
    match fs::symlink_metadata(p) {
        Ok(m) => {
            if m.file_type().is_symlink() {
                return true;
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
                return m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0;
            }
            #[cfg(not(windows))]
            false
        }
        Err(_) => false,
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write fixtures and damaged files directly")]
mod tests {
    use super::*;

    use tempfile::TempDir;

    #[test]
    fn bounded_reads_accept_the_exact_limit_and_only_regular_files() {
        let d = TempDir::new().unwrap();
        let path = d.path().join("file");
        fs::write(&path, "あ").unwrap();
        assert_eq!(read_capped(&path, 3).unwrap(), "あ".as_bytes());
        assert_eq!(read_capped(&path, 2).unwrap_err().kind(), io::ErrorKind::FileTooLarge);
        assert!(read_with_meta(d.path()).is_err());
        #[cfg(unix)]
        assert_eq!(read_capped(Path::new("/dev/null"), 0).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn writes_and_replaces() {
        let d = TempDir::new().unwrap();
        let p = d.path().join("a.txt");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"two");
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);
    }

    #[test]
    fn file_numbers_follow_renames_not_the_spelling_of_a_path() {
        let d = TempDir::new().unwrap();
        let path = d.path().join("A.txt");
        let renamed = d.path().join("B.txt");
        let key = |path: &Path| identity(path, &fs::symlink_metadata(path).unwrap());
        fs::write(&path, "first").unwrap();
        let original = key(&path);
        #[cfg(windows)]
        assert!(original.volume_file.is_some());
        fs::rename(&path, &renamed).unwrap();
        fs::write(&path, "replacement").unwrap();
        assert_eq!(key(&renamed), original);
        assert_ne!(key(&path), original);
    }

    #[cfg(unix)]
    #[test]
    fn an_unsuccessful_portable_move_can_be_retried_without_overwriting_a_neighbor() {
        let d = TempDir::new().unwrap();
        let from = d.path().join("source");
        let to = d.path().join("target");
        for directory in [false, true] {
            assert!(move_over_reservation(&from, &to, directory).is_err());
            assert!(!to.exists());
        }
        fs::write(&from, "my text").unwrap();
        fs::write(&to, "someone else's text").unwrap();
        assert_eq!(move_over_reservation(&from, &to, false).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&to).unwrap(), "someone else's text");
        fs::remove_file(&to).unwrap();
        move_over_reservation(&from, &to, false).unwrap();
        assert_eq!(fs::read_to_string(&to).unwrap(), "my text");
        assert!(!from.exists());
    }

    #[cfg(unix)]
    #[test]
    fn keeps_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let d = TempDir::new().unwrap();
        let p = d.path().join("a.txt");
        fs::write(&p, b"x").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o640)).unwrap();
        write_atomic(&p, b"y").unwrap();
        assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o640);
    }

    #[cfg(unix)]
    struct Readers(PathBuf, std::sync::Mutex<Vec<u32>>);
    #[cfg(unix)]
    impl Committer for Readers {
        fn before(&self, _step: Step) -> io::Result<()> {
            use std::os::unix::fs::PermissionsExt;
            for entry in fs::read_dir(&self.0)? {
                let entry = entry?;
                if entry.file_name().to_string_lossy().ends_with(".tmp") {
                    self.1.lock().unwrap().push(entry.metadata()?.permissions().mode() & 0o777);
                }
            }
            Ok(())
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_private_file_is_never_readable_by_others() {
        use std::os::unix::fs::PermissionsExt;
        let d = TempDir::new().unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let (new, old, kept) = (d.path().join("new"), d.path().join("old"), d.path().join("kept"));
        fs::write(&old, b"x").unwrap();
        fs::set_permissions(&old, fs::Permissions::from_mode(0o644)).unwrap();
        fs::write(&kept, b"x").unwrap();
        fs::set_permissions(&kept, fs::Permissions::from_mode(0o600)).unwrap();
        let readers = Readers(d.path().to_owned(), Default::default());
        write_private_with(&new, b"text", &readers).unwrap();
        write_private_with(&old, b"text", &readers).unwrap();
        write_atomic_with(&kept, b"text", &readers).unwrap();
        assert_eq!([mode(&new), mode(&old), mode(&kept)], [0o600; 3]);
        assert_eq!(fs::read(&old).unwrap(), b"text");
        let seen = readers.1.into_inner().unwrap();
        assert_eq!(seen, [0o600; 12], "four steps of each write have a file beside the target");
    }

    #[test]
    fn a_recovery_copy_never_replaces_an_existing_file() {
        let d = TempDir::new().unwrap();
        let path = d.path().join("note.txt");
        create_private_with(&path, b"first", &Real).unwrap();
        let err = create_private_with(&path, b"another", &Real).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&path).unwrap(), b"first");
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o077, 0);
        }
    }

    #[test]
    fn failure_at_every_step() {
        for step in STEPS {
            let d = TempDir::new().unwrap();
            let p = d.path().join("a.txt");
            write_atomic(&p, b"old content").unwrap();
            let r = write_atomic_with(&p, b"new content", &FailAt(step));
            assert!(r.is_err());
            let now = fs::read(&p).unwrap();
            if step == Step::FlushDir {
                assert_eq!(now, b"new content");
            } else {
                assert_eq!(now, b"old content", "{step:?}");
            }
            let names: Vec<_> = fs::read_dir(d.path()).unwrap().flatten().map(|e| e.file_name()).collect();
            assert_eq!(names.len(), 1, "{step:?}: {names:?}");
        }
    }
}
