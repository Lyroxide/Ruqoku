//! Atomic, durable file replacement (AS-4, AS-17).
//!
//! The platform commit steps sit behind [`Committer`] so that tests can stop
//! a write after any step (AR-23).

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
}

/// The real committer.
pub struct Real;
impl Committer for Real {}

/// Fails at a chosen step.
pub struct FailAt(pub Step);
impl Committer for FailAt {
    fn before(&self, step: Step) -> io::Result<()> {
        if step == self.0 { Err(io::Error::other(format!("injected failure at {step:?}"))) } else { Ok(()) }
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
    // F_FULLFSYNC reaches the physical device (AS-17).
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
    let wide = |p: &Path| p.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let (from, to) = (wide(temp), wide(target));
    // A sharing violation (another program holding the file) is retried with back-off (AS-17).
    let mut delay = std::time::Duration::from_millis(20);
    for attempt in 0..8 {
        // SAFETY: both paths are NUL-terminated UTF-16 buffers that outlive the call.
        let ok = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) };
        if ok != 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        // ERROR_SHARING_VIOLATION = 32, ERROR_ACCESS_DENIED = 5 (often transient).
        if !matches!(err.raw_os_error(), Some(32) | Some(5)) || attempt == 7 {
            return Err(err);
        }
        std::thread::sleep(delay);
        delay *= 2;
    }
    Ok(())
}

/// Atomically and durably replaces `target` with `data`, keeping the original
/// file's permissions.
pub fn write_atomic(target: &Path, data: &[u8]) -> io::Result<()> {
    write_atomic_with(target, data, &Real)
}

pub fn write_atomic_with(target: &Path, data: &[u8], c: &dyn Committer) -> io::Result<()> {
    let dir = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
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
    flush_dir(dir)?;
    Ok(())
}

/// Creates `dir` and any missing parents, flushing each new folder's parent
/// so that the folders survive power loss like the files in them (AS-17).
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
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with('.') && n.ends_with(".tmp") {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

/// Whether `p` is a symbolic link or other redirection (PF-17, SP-6).
pub fn is_redirection(p: &Path) -> bool {
    match fs::symlink_metadata(p) {
        Ok(m) => {
            if m.file_type().is_symlink() {
                return true;
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                // FILE_ATTRIBUTE_REPARSE_POINT: junctions and other reparse points.
                return m.file_attributes() & 0x400 != 0;
            }
            #[allow(unreachable_code, reason = "the Windows branch above returns first")]
            false
        }
        Err(_) => false,
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write fixtures and damaged files directly")]
mod tests {
    use super::*;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ruqoku-fsx-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn writes_and_replaces() {
        let d = tmpdir("basic");
        let p = d.join("a.txt");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"two");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn keeps_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmpdir("perm");
        let p = d.join("a.txt");
        fs::write(&p, b"x").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o640)).unwrap();
        write_atomic(&p, b"y").unwrap();
        assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o640);
    }

    /// A failure at any step leaves either the complete old file or the
    /// complete new one, and no temporary file behind (AS-4).
    #[test]
    fn failure_at_every_step() {
        for step in STEPS {
            let d = tmpdir(&format!("{step:?}"));
            let p = d.join("a.txt");
            write_atomic(&p, b"old content").unwrap();
            let r = write_atomic_with(&p, b"new content", &FailAt(step));
            assert!(r.is_err());
            let now = fs::read(&p).unwrap();
            if step == Step::FlushDir {
                assert_eq!(now, b"new content");
            } else {
                assert_eq!(now, b"old content", "{step:?}");
            }
            let names: Vec<_> = fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name()).collect();
            assert_eq!(names.len(), 1, "{step:?}: {names:?}");
        }
    }
}
