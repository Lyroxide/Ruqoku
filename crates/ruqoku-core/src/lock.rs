//! The single-writer lock.

use std::fs::{self, OpenOptions};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use crate::timestamp::Timestamp;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LockInfo {
    pub host: String,
    pub pid: u32,
    /// Process start time where the platform provides it, to survive PID reuse.
    #[serde(default)]
    pub start: Option<u64>,
    /// Shared by all windows of this run, even without an OS start time.
    #[serde(default)]
    pub instance: Option<u64>,
    /// When the lock was taken.
    pub time: Timestamp,
}

#[derive(Debug, thiserror::Error)]
pub enum LockError {
    #[error("project is open in another Ruqoku (pid {} on {})", .0.pid, .0.host)]
    HeldHere(LockInfo),
    /// A lock from another computer; "Open anyway" is possible.
    #[error("project is locked by {} (pid {})", .0.host, .0.pid)]
    OtherHost(LockInfo),
    #[error("the lock could not be taken in time")]
    Busy,
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// A held lock; removed on drop.
#[derive(Debug)]
pub struct ProjectLock {
    path: PathBuf,
    info: LockInfo,
}

impl Drop for ProjectLock {
    fn drop(&mut self) {
        if let Ok(s) = fs::read_to_string(&self.path)
            && serde_json::from_str::<LockInfo>(&s).ok().as_ref() == Some(&self.info)
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[allow(unsafe_code, reason = "gethostname has no safe wrapper in std")]
fn hostname() -> String {
    #[cfg(unix)]
    {
        let mut buf = [0u8; 256];
        // SAFETY: `buf` is writable for `buf.len()` bytes, the length passed in.
        let r = unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) };
        if r == 0 {
            let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            return String::from_utf8_lossy(&buf[..end]).into_owned();
        }
        String::from("unknown")
    }
    #[cfg(windows)]
    {
        std::env::var("COMPUTERNAME").unwrap_or_else(|_| "unknown".into())
    }
}

#[cfg(target_os = "linux")]
fn process_start(pid: u32) -> Option<u64> {
    let s = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // Field 22 (starttime) comes after the parenthesised command name.
    let rest = &s[s.rfind(')')? + 2..];
    rest.split_whitespace().nth(19)?.parse().ok()
}

#[cfg(not(target_os = "linux"))]
fn process_start(_pid: u32) -> Option<u64> {
    None
}

#[cfg(unix)]
#[allow(unsafe_code, reason = "kill(pid, 0) has no safe wrapper in std")]
fn process_alive(pid: u32) -> bool {
    // SAFETY: signal 0 sends nothing; it only checks that the process exists.
    let r = unsafe { libc::kill(pid as libc::pid_t, 0) };
    r == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(windows)]
#[allow(unsafe_code, reason = "the process query API has no safe wrapper")]
fn process_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: the handle is checked for null before use and closed exactly once, and
    // `code` is a valid place for GetExitCodeProcess to write.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code);
        CloseHandle(h);
        ok != 0 && code == STILL_ACTIVE as u32
    }
}

fn holder_alive(info: &LockInfo) -> bool {
    if !process_alive(info.pid) {
        return false;
    }
    match (info.start, process_start(info.pid)) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    }
}

fn my_info() -> LockInfo {
    static INSTANCE: LazyLock<u64> = LazyLock::new(|| RandomState::new().hash_one(()));
    let pid = std::process::id();
    LockInfo { host: hostname(), pid, start: process_start(pid), instance: Some(*INSTANCE), time: Timestamp::now() }
}

/// Acquires the lock at `path` (`.ruqoku/lock`). `force` replaces a lock from
/// another host after the user's explicit choice.
pub fn acquire(path: &Path, force: bool) -> Result<ProjectLock, LockError> {
    acquire_as(path, force, my_info(), holder_alive)
}

fn acquire_as(
    path: &Path,
    force: bool,
    info: LockInfo,
    alive: impl Fn(&LockInfo) -> bool,
) -> Result<ProjectLock, LockError> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let body = serde_json::to_string_pretty(&info).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if Instant::now() > deadline {
            return Err(LockError::Busy);
        }
        if publish(path, body.as_bytes())? {
            return Ok(ProjectLock { path: path.to_path_buf(), info });
        }
        let Ok(seen) = fs::read(path) else { continue };
        match serde_json::from_slice::<LockInfo>(&seen).ok() {
            Some(other) if other.host == info.host => {
                // The OS can recycle our own PID after a crash. Only this
                // run's windows share our instance, including on Windows
                // and macOS where we don't have a process start time.
                let held = if other.pid == info.pid { other.instance == info.instance } else { alive(&other) };
                if held {
                    return Err(LockError::HeldHere(other));
                }
            }
            Some(other) => {
                if !force {
                    return Err(LockError::OtherHost(other));
                }
            }
            // Unreadable: still being written where hard links are missing, or stale.
            None if age(path).is_some_and(|a| a < Duration::from_secs(2)) => {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            None => {}
        }
        reclaim(path, &seen);
    }
}

fn age(p: &Path) -> Option<Duration> {
    fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok())
}

fn publish(path: &Path, body: &[u8]) -> io::Result<bool> {
    let tmp = crate::fsx::temp_path(path);
    let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    let written = f.write_all(body).and_then(|_| f.sync_all());
    drop(f);
    let linked = written.and_then(|_| fs::hard_link(&tmp, path));
    let _ = fs::remove_file(&tmp);
    match linked {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        // No hard links on this file system: plain exclusive create.
        Err(_) => match OpenOptions::new().write(true).create_new(true).open(path) {
            Ok(mut f) => {
                f.write_all(body)?;
                let _ = f.sync_all();
                Ok(true)
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
            Err(e) => Err(e),
        },
    }
}

fn reclaim(path: &Path, seen: &[u8]) {
    let Ok(guard) = OpenOptions::new().create(true).truncate(false).write(true).open(path.with_extension("reclaim"))
    else {
        return;
    };
    if guard.lock().is_ok() && fs::read(path).ok().as_deref() == Some(seen) {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write fixtures and damaged files directly")]
mod tests {
    use super::*;

    use tempfile::TempDir;

    #[test]
    fn simultaneous_acquire_has_one_winner() {
        use std::sync::{Arc, Barrier};
        let d = TempDir::new().unwrap();
        let p = d.path().join("lock");
        const STALE: u32 = 1;
        for round in 0..40 {
            if round % 2 == 0 {
                let stale = LockInfo { pid: STALE, start: None, instance: None, ..my_info() };
                fs::write(&p, serde_json::to_string(&stale).unwrap()).unwrap();
            }
            let barrier = Arc::new(Barrier::new(8));
            let threads: Vec<_> = (0..8u32)
                .map(|i| {
                    let (p, barrier) = (p.clone(), barrier.clone());
                    std::thread::spawn(move || {
                        let info = LockInfo { pid: 1000 + i, start: None, ..my_info() };
                        barrier.wait();
                        acquire_as(&p, false, info, |o| o.pid != STALE).ok()
                    })
                })
                .collect();
            let held: Vec<ProjectLock> = threads.into_iter().filter_map(|t| t.join().unwrap()).collect();
            assert_eq!(held.len(), 1, "round {round}");
            drop(held);
            assert!(!p.exists(), "round {round}");
        }
    }

    #[test]
    fn a_second_open_in_this_process_cannot_take_the_live_lock() {
        let d = TempDir::new().unwrap();
        let path = d.path().join("lock");
        let held = acquire(&path, false).unwrap();
        for force in [false, true] {
            assert!(matches!(acquire(&path, force), Err(LockError::HeldHere(info)) if info == held.info));
        }
        drop(held);
        assert!(acquire(&path, false).is_ok());
    }

    #[test]
    fn a_reused_pid_can_reclaim_an_earlier_runs_lock_without_a_start_time() {
        let d = TempDir::new().unwrap();
        let path = d.path().join("lock");
        let current = LockInfo { start: None, ..my_info() };
        for instance in [None, Some(current.instance.unwrap() ^ 1)] {
            let stale = LockInfo { instance, ..current.clone() };
            fs::write(&path, serde_json::to_vec(&stale).unwrap()).unwrap();
            let held = acquire_as(&path, false, current.clone(), |_| true).unwrap();
            assert_eq!(held.info, current);
            assert!(matches!(acquire_as(&path, true, current.clone(), |_| true), Err(LockError::HeldHere(_))));
            drop(held);
        }
    }

    #[test]
    fn exclusive_and_stale() {
        let d = TempDir::new().unwrap();
        let p = d.path().join("lock");
        let l = acquire(&p, false).unwrap();
        let mut info: LockInfo = serde_json::from_str(&fs::read_to_string(&p).unwrap()).unwrap();
        drop(l);
        assert!(!p.exists());
        // Simulate another live process: our parent (pid 1 may not be inspectable everywhere).
        #[cfg(unix)]
        {
            info.pid = std::os::unix::process::parent_id();
            info.start = process_start(info.pid);
            fs::write(&p, serde_json::to_string(&info).unwrap()).unwrap();
            assert!(matches!(acquire(&p, false), Err(LockError::HeldHere(_))));
        }
        info.pid = 999_999_999;
        info.start = None;
        fs::write(&p, serde_json::to_string(&info).unwrap()).unwrap();
        let l = acquire(&p, false).unwrap();
        drop(l);
        info.host = "elsewhere.example".into();
        fs::write(&p, serde_json::to_string(&info).unwrap()).unwrap();
        assert!(matches!(acquire(&p, false), Err(LockError::OtherHost(_))));
        assert!(acquire(&p, true).is_ok());
    }
}
