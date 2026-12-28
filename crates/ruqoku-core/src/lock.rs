//! The single-writer lock.

use std::fs::{self, OpenOptions};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use crate::fsx;
use crate::timestamp::Timestamp;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LockInfo {
    pub host: String,
    pub pid: u32,
    /// Process start time where the platform provides it, to survive PID reuse.
    pub start: Option<u64>,
    /// Shared by all windows of this run, even without an OS start time.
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

fn read_lock(path: &Path) -> io::Result<Vec<u8>> {
    if fsx::is_redirection(path) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    fsx::read_capped(path, 64 * 1024)
}

impl Drop for ProjectLock {
    fn drop(&mut self) {
        if let Ok(bytes) = read_lock(&self.path)
            && serde_json::from_slice::<LockInfo>(&bytes).ok().as_ref() == Some(&self.info)
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn hostname() -> String {
    #[cfg(unix)]
    {
        rustix::system::uname().nodename().to_string_lossy().into_owned()
    }
    #[cfg(windows)]
    {
        std::env::var("COMPUTERNAME").unwrap_or_else(|_| "unknown".into())
    }
}

#[cfg(target_os = "linux")]
fn start_ticks(pid: u32) -> Option<u64> {
    let s = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // Field 22 (starttime) comes after the parenthesised command name.
    let rest = &s[s.rfind(')')? + 2..];
    rest.split_whitespace().nth(19)?.parse().ok()
}

enum Process {
    Missing,
    Unknown,
    Started(u64),
}

impl Process {
    fn start(self) -> Option<u64> {
        match self {
            Self::Started(t) => Some(t),
            Self::Missing | Self::Unknown => None,
        }
    }

    fn can_hold(self, start: Option<u64>) -> bool {
        match self {
            Self::Missing => false,
            Self::Unknown => true,
            Self::Started(t) => start.is_none_or(|saved| saved == t),
        }
    }
}

fn process(pid: u32) -> Process {
    #[cfg(unix)]
    {
        use rustix::process::{Pid, test_kill_process};
        let Some(id) = i32::try_from(pid).ok().and_then(Pid::from_raw) else { return Process::Missing };
        if test_kill_process(id) == Err(rustix::io::Errno::SRCH) {
            return Process::Missing;
        }
    }
    #[cfg(target_os = "linux")]
    if let Some(start) = start_ticks(pid) {
        return Process::Started(start);
    }
    #[cfg(any(target_os = "macos", windows))]
    {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
        let pid = Pid::from_u32(pid);
        let this = Pid::from_u32(std::process::id());
        let mut system = System::new();
        system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid, this]), ProcessRefreshKind::new());
        if let Some(p) = system.process(pid) {
            if p.start_time() != 0 {
                return Process::Started(p.start_time());
            }
        } else if cfg!(windows) && system.process(this).is_some() {
            return Process::Missing;
        }
    }
    Process::Unknown
}

fn holder_alive(info: &LockInfo) -> bool {
    process(info.pid).can_hold(info.start)
}

fn my_info() -> LockInfo {
    static INSTANCE: LazyLock<u64> = LazyLock::new(|| RandomState::new().hash_one(()));
    static START: LazyLock<Option<u64>> = LazyLock::new(|| process(std::process::id()).start());
    LockInfo {
        host: hostname(),
        pid: std::process::id(),
        start: *START,
        instance: Some(*INSTANCE),
        time: Timestamp::now(),
    }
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
        let seen = match read_lock(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            result => result?,
        };
        match serde_json::from_slice::<LockInfo>(&seen).ok() {
            Some(other) if other.host == info.host => {
                // The OS can recycle our own PID after a crash. Only this
                // run's windows share our instance, even without a start time.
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
        reclaim(path, &seen)?;
    }
}

fn age(p: &Path) -> Option<Duration> {
    fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok())
}

fn publish(path: &Path, body: &[u8]) -> io::Result<bool> {
    let tmp = fsx::temp_path(path);
    let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    let written = f.write_all(body).and_then(|_| fsx::full_flush(&f));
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
                let _ = fsx::full_flush(&f);
                Ok(true)
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
            Err(e) => Err(e),
        },
    }
}

fn reclaim(path: &Path, seen: &[u8]) -> io::Result<()> {
    let lock = path.with_extension("reclaim");
    if fsx::is_redirection(&lock) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut opts = OpenOptions::new();
    opts.create(true).truncate(false).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY | libc::O_NOFOLLOW);
    }
    let guard = opts.open(lock)?;
    if !guard.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    match guard.try_lock() {
        Ok(()) => {
            if read_lock(path).ok().as_deref() == Some(seen) {
                fs::remove_file(path)?;
            }
        }
        Err(fs::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
        Err(fs::TryLockError::Error(e)) => return Err(e),
    }
    Ok(())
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

    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    #[test]
    fn a_live_pid_with_a_different_start_does_not_hold_the_lock() {
        let mut info = my_info();
        assert!(holder_alive(&info));
        info.start = Some(info.start.expect("start of our own process") ^ 1);
        assert!(!holder_alive(&info));
    }

    #[test]
    fn reclaim_requires_evidence_of_exit_or_pid_reuse() {
        for saved in [None, Some(20)] {
            assert!(Process::Unknown.can_hold(saved));
            assert!(Process::Started(20).can_hold(saved));
            assert!(!Process::Missing.can_hold(saved));
        }
        assert!(!Process::Started(21).can_hold(Some(20)));
    }

    #[test]
    fn a_bad_lock_cannot_stall_open_or_reclaim_a_different_lock() {
        let d = TempDir::new().unwrap();
        let p = d.path().join("lock");
        fs::create_dir(&p).unwrap();
        assert!(matches!(acquire(&p, false), Err(LockError::Io(_))));
        fs::remove_dir(&p).unwrap();
        fs::write(&p, "changed").unwrap();
        reclaim(&p, b"previous").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"changed");
        let guard = OpenOptions::new().write(true).open(p.with_extension("reclaim")).unwrap();
        guard.lock().unwrap();
        reclaim(&p, b"changed").unwrap();
        assert!(p.exists());
        drop(guard);
        reclaim(&p, b"changed").unwrap();
        assert!(!p.exists());
    }

    #[test]
    fn exclusive_and_stale() {
        let d = TempDir::new().unwrap();
        let p = d.path().join("lock");
        let mut info = my_info();
        // Simulate another live process: our parent (pid 1 may not be inspectable everywhere).
        #[cfg(unix)]
        {
            info.pid = std::os::unix::process::parent_id();
            info.start = process(info.pid).start();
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
