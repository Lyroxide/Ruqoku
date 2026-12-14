//! Atomic, durable file replacement.
//!
//! The platform commit steps sit behind [`Committer`] so that tests can stop
//! a write after any step.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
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
}

pub struct Real;
impl Committer for Real {}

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
#[allow(unsafe_code, reason = "fcntl(F_FULLFSYNC) has no safe wrapper")]
fn full_flush(f: &File) -> io::Result<()> {
    use std::os::unix::io::AsRawFd;
    // F_FULLFSYNC reaches the physical device.
    // SAFETY: `f` keeps the descriptor open for the call, and F_FULLFSYNC takes no argument.
    let r = unsafe { libc::fcntl(f.as_raw_fd(), libc::F_FULLFSYNC) };
    if r == -1 { f.sync_all() } else { Ok(()) }
}

#[cfg(not(target_os = "macos"))]
fn full_flush(f: &File) -> io::Result<()> {
    f.sync_all()
}

#[cfg(unix)]
fn flush_dir(dir: &Path) -> io::Result<()> {
    let d = File::open(dir)?;
    #[cfg(target_os = "macos")]
    {
        return full_flush(&d);
    }
    #[cfg(not(target_os = "macos"))]
    d.sync_all()
}

#[cfg(windows)]
fn flush_dir(_dir: &Path) -> io::Result<()> {
    // The write-through replace below makes the rename durable.
    Ok(())
}

#[cfg(unix)]
#[allow(clippy::disallowed_methods, reason = "this is the write path the lint points to")]
fn replace_file(temp: &Path, target: &Path) -> io::Result<()> {
    fs::rename(temp, target)
}

#[cfg(windows)]
#[allow(unsafe_code, reason = "MoveFileExW has no safe wrapper")]
fn replace_file(temp: &Path, target: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW};
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let (from, to) = (wide(temp), wide(target));
    // A sharing violation (another program holding the file) is retried with back-off.
    let mut delay = std::time::Duration::from_millis(20);
    for attempt in 0..8 {
        // SAFETY: both paths are NUL-terminated UTF-16 buffers that outlive the call.
        let ok = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) };
        if ok != 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if !matches!(err.raw_os_error(), Some(ERROR_SHARING_VIOLATION) | Some(ERROR_ACCESS_DENIED)) || attempt == 7 {
            return Err(err);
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
    let temp = temp_path(target);
    let cleanup = |e: io::Error| {
        let _ = fs::remove_file(&temp);
        e
    };
    c.before(Step::CreateTemp)?;
    let mut f = OpenOptions::new().write(true).create_new(true).open(&temp)?;
    let result = (|| {
        c.before(Step::WriteTemp)?;
        f.write_all(data)?;
        c.before(Step::CopyPermissions)?;
        if let Ok(meta) = fs::metadata(target) {
            fs::set_permissions(&temp, meta.permissions())?;
        }
        c.before(Step::FlushTemp)?;
        full_flush(&f)?;
        drop(f);
        c.before(Step::Rename)?;
        replace_file(&temp, target)?;
        Ok(())
    })();
    result.map_err(cleanup)?;
    c.before(Step::FlushDir)?;
    flush_dir(parent_dir(target))?;
    Ok(())
}

/// Renames a file written in full beside `target` over it, atomically and
/// durably: the commit of a staged file. It keeps the original
/// file's permissions.
pub fn commit_staged(staged: &Path, target: &Path) -> io::Result<()> {
    if let Ok(meta) = fs::metadata(target) {
        fs::set_permissions(staged, meta.permissions())?;
    }
    replace_file(staged, target)?;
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

/// Reads a file with the size and modification time of what was read, from
/// the same open file, so that the two describe the same content.
pub fn read_with_meta(path: &Path) -> io::Result<(Vec<u8>, fs::Metadata)> {
    use std::io::Read;
    let mut f = File::open(path)?;
    let meta = f.metadata()?;
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    f.read_to_end(&mut bytes)?;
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

/// Removes leftover temporary files of interrupted writes in `dir`.
pub fn remove_stale_temps(dir: &Path) {
    let _ = clean_stale_temps(dir);
}

/// Removes leftover temporary files in `dir` in a single directory scan,
/// returning `true` if `dir` is now empty.
pub fn clean_stale_temps(dir: &Path) -> bool {
    let Ok(rd) = fs::read_dir(dir) else { return false };
    let mut has_remaining = false;
    for e in rd.flatten() {
        let name = e.file_name();
        let bytes = name.as_encoded_bytes();
        if bytes.starts_with(b".") && bytes.ends_with(b".tmp") {
            if fs::remove_file(e.path()).is_err() {
                has_remaining = true;
            }
        } else {
            has_remaining = true;
        }
    }
    !has_remaining
}

/// Whether `dir` is a folder with nothing in it, as an interrupted
/// creation can leave an item's folder.
pub fn is_empty_dir(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|mut d| d.next().is_none())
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
    fn writes_and_replaces() {
        let d = TempDir::new().unwrap();
        let p = d.path().join("a.txt");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"two");
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);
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
