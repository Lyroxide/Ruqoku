//! The log file (AR-31): appended to, and rotated at 5 MB, keeping five files.
//!
//! `ruqoku.log` is the current file, `ruqoku.log.1` the one before it, and so
//! on up to `ruqoku.log.4`, the oldest kept. A file is rotated before a write
//! that would take it past the limit. The log hands over one event per write,
//! so an event is never split between two files.
//!
//! Logging must never stop the application: a file that cannot be rotated
//! is written on, and one that cannot be opened is tried again on the next
//! write.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// A file is rotated before it passes this size (AR-31).
pub const MAX_BYTES: u64 = 5 * 1024 * 1024;
/// How many files are kept, the current one included (AR-31).
pub const KEEP: usize = 5;

pub struct LogFile {
    path: PathBuf,
    max: u64,
    keep: usize,
    file: Option<File>,
    /// The current file's length.
    len: u64,
    /// The length at which the next rotation is due: `max`, or further on
    /// after a rotation that failed.
    limit: u64,
}

impl LogFile {
    /// Opens `name` in `dir` for appending, with the limits of AR-31.
    pub fn open(dir: &Path, name: &str) -> io::Result<LogFile> {
        Self::with_limits(dir, name, MAX_BYTES, KEEP)
    }

    /// Opens `name` in `dir` for appending, creating the folder. A file
    /// already at the limit is rotated first.
    pub fn with_limits(dir: &Path, name: &str, max: u64, keep: usize) -> io::Result<LogFile> {
        fs::create_dir_all(dir)?;
        let mut log = LogFile { path: dir.join(name), max, keep: keep.max(1), file: None, len: 0, limit: max };
        log.reopen()?;
        if log.len >= max {
            log.rotate();
        }
        Ok(log)
    }

    /// The `n`th file: 0 is the current one, 1 the one before it.
    pub fn path_of(&self, n: usize) -> PathBuf {
        if n == 0 {
            return self.path.clone();
        }
        let mut name = self.path.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".{n}"));
        self.path.with_file_name(name)
    }

    fn reopen(&mut self) -> io::Result<()> {
        let file = OpenOptions::new().create(true).append(true).open(&self.path)?;
        self.len = file.metadata()?.len();
        self.file = Some(file);
        Ok(())
    }

    /// Moves each file one place older, drops the oldest, and starts an
    /// empty current file.
    fn rotate(&mut self) {
        // Closed first, so that no platform refuses to rename it.
        self.file = None;
        let _ = fs::remove_file(self.path_of(self.keep - 1));
        for n in (1..self.keep).rev() {
            let _ = fs::rename(self.path_of(n - 1), self.path_of(n));
        }
        let _ = self.reopen();
        // When the current file could not be moved aside, it goes on growing
        // and the next attempt is a whole file's length later, not at every write.
        self.limit = self.len + self.max;
    }
}

impl Write for LogFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.file.is_none() {
            let _ = self.reopen();
        }
        // A file with something in it is rotated rather than let past the
        // limit; an event longer than the limit goes into a file of its own.
        if self.len > 0 && self.len + buf.len() as u64 > self.limit {
            self.rotate();
        }
        let Some(file) = self.file.as_mut() else {
            // Nowhere to write: the event is dropped, and logging goes on.
            return Ok(buf.len());
        };
        let n = file.write(buf)?;
        self.len += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.as_mut().map_or(Ok(()), |f| f.flush())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(p: &Path) -> String {
        fs::read_to_string(p).unwrap_or_default()
    }

    /// Writes events `from..to` of 20 bytes each.
    fn events(log: &mut LogFile, range: std::ops::Range<usize>) {
        for i in range {
            log.write_all(format!("event {i:>13}\n").as_bytes()).unwrap();
        }
    }

    #[test]
    fn rotates_at_the_limit_and_keeps_the_newest_files() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut log = LogFile::with_limits(dir.path(), "t.log", 100, 3).unwrap();
        events(&mut log, 0..23);
        let files: Vec<String> = (0..4).map(|n| read(&log.path_of(n))).collect();
        assert!(!log.path_of(3).exists(), "three files are kept");
        for f in &files[..3] {
            assert!(f.len() <= 100, "a file passed the limit: {} bytes", f.len());
            assert!(f.lines().all(|l| l.len() == 19), "an event was split: {f:?}");
        }
        // Five events of 20 bytes fill a file; the oldest files are gone.
        let kept: Vec<&str> = files[..3].iter().rev().flat_map(|f| f.lines()).collect();
        let want: Vec<String> = (10..23).map(|i| format!("event {i:>13}")).collect();
        assert_eq!(kept, want);
    }

    #[test]
    fn a_full_file_is_rotated_when_opened() {
        let dir = tempfile::TempDir::new().unwrap();
        fs::write(dir.path().join("t.log"), "x".repeat(100)).unwrap();
        let mut log = LogFile::with_limits(dir.path(), "t.log", 100, 5).unwrap();
        events(&mut log, 0..1);
        assert_eq!(read(&log.path_of(1)), "x".repeat(100));
        assert_eq!(read(&log.path_of(0)), format!("event {:>13}\n", 0));
    }

    #[test]
    fn writing_appends_to_the_current_file() {
        let dir = tempfile::TempDir::new().unwrap();
        fs::write(dir.path().join("t.log"), "earlier\n").unwrap();
        let mut log = LogFile::with_limits(dir.path(), "t.log", 100, 5).unwrap();
        log.write_all(b"later\n").unwrap();
        assert_eq!(read(&log.path_of(0)), "earlier\nlater\n");
        assert!(!log.path_of(1).exists());
    }

    /// An event longer than the limit is not split: it gets a file of its own.
    #[test]
    fn a_long_event_gets_a_file_of_its_own() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut log = LogFile::with_limits(dir.path(), "t.log", 10, 5).unwrap();
        log.write_all(b"short\n").unwrap();
        let long = format!("{}\n", "y".repeat(30));
        log.write_all(long.as_bytes()).unwrap();
        log.write_all(b"next\n").unwrap();
        assert_eq!(read(&log.path_of(2)), "short\n");
        assert_eq!(read(&log.path_of(1)), long);
        assert_eq!(read(&log.path_of(0)), "next\n");
    }

    #[test]
    fn the_folder_is_created() {
        let dir = tempfile::TempDir::new().unwrap();
        let logs = dir.path().join("state").join("logs");
        let mut log = LogFile::open(&logs, "ruqoku.log").unwrap();
        log.write_all(b"hello\n").unwrap();
        assert_eq!(read(&logs.join("ruqoku.log")), "hello\n");
        assert_eq!(log.path_of(4), logs.join("ruqoku.log.4"));
    }
}
