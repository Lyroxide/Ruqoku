//! Snapshots of document bodies (§9, PF-18).
//!
//! A snapshot is two files in the item's `snapshots/` folder, named by the
//! snapshot's ULID: the body in canonical notation, and a description. The
//! body is written first and the description second, so a crash between
//! them leaves an untitled snapshot, never a description with nothing to
//! restore. Listing and reading run on any thread (AR-21).

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use toml_edit::{DocumentMut, value};

use super::ReadError;
use crate::doc::Document;
use crate::fsx;
use crate::notation;
use crate::timestamp::{Day, Timestamp};
use crate::util;

/// A snapshot's ID: a ULID, which names its two files (PF-18). Holding one
/// means the name was checked and can be joined to a path (SP-6).
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct SnapshotId(String);

impl SnapshotId {
    #[cfg(test)]
    fn generate() -> SnapshotId {
        SnapshotId(util::new_ulid())
    }

    /// The next ID from `ids`, which keeps IDs taken within one millisecond
    /// in order, so the list stays newest first (SN-2).
    pub(super) fn next(ids: &std::sync::Mutex<ulid::Generator>) -> SnapshotId {
        let mut g = ids.lock().unwrap_or_else(|e| e.into_inner());
        SnapshotId(g.generate().unwrap_or_else(|_| ulid::Ulid::new()).to_string())
    }

    fn parse(s: &str) -> Option<SnapshotId> {
        util::is_ulid(s).then(|| SnapshotId(s.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// When the ID was made: the moment of an untitled snapshot (PF-18).
    fn taken(&self) -> Option<Timestamp> {
        Timestamp::from_unix((util::ulid_millis(&self.0)? / 1000) as i64)
    }
}

impl fmt::Display for SnapshotId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotKind {
    /// Taken by the writer; kept until deleted (SN-4).
    Manual,
    /// Taken before an operation; pruned beyond the per-document limit (SN-3, SN-4).
    Auto,
}

/// Why an automatic snapshot was taken (SN-3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Restore,
    Split,
    Merge,
    Replace,
    Format,
    Conflict,
    Daily,
    Recovery,
}

impl Reason {
    /// The catalogue key of the label shown for it.
    pub fn key(self) -> &'static str {
        match self {
            Reason::Restore => "snapshot.reason.restore",
            Reason::Split => "snapshot.reason.split",
            Reason::Merge => "snapshot.reason.merge",
            Reason::Replace => "snapshot.reason.replace",
            Reason::Format => "snapshot.reason.format",
            Reason::Conflict => "snapshot.reason.conflict",
            Reason::Daily => "snapshot.reason.daily",
            Reason::Recovery => "snapshot.reason.recovery",
        }
    }
}

/// What the snapshots list shows of one snapshot (SN-2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotInfo {
    pub id: SnapshotId,
    /// None when the description names no moment.
    pub taken: Option<Timestamp>,
    pub kind: SnapshotKind,
    pub title: String,
    pub reason: Option<Reason>,
    /// The character count when it was taken, on the project's primary basis.
    pub chars: usize,
}

impl SnapshotInfo {
    pub(super) fn new(id: SnapshotId, kind: SnapshotKind, title: &str, reason: Option<Reason>, chars: usize) -> SnapshotInfo {
        SnapshotInfo { id, taken: Some(Timestamp::now()), kind, title: title.to_string(), reason, chars }
    }

    pub(super) fn to_toml(&self) -> String {
        let mut d = DocumentMut::new();
        if let Some(t) = self.taken {
            d["taken"] = t.to_toml();
        }
        d["kind"] = value(util::name_of(&self.kind));
        d["title"] = value(&self.title);
        d["reason"] = value(self.reason.map(|r| util::name_of(&r)).unwrap_or_default());
        d["chars"] = value(self.chars as i64);
        d.to_string()
    }

    fn from_toml(id: SnapshotId, s: &str) -> SnapshotInfo {
        let d = DocumentMut::from_str(s).unwrap_or_default();
        let str_of = |k: &str| d.get(k).and_then(|v| v.as_str()).unwrap_or_default().to_string();
        SnapshotInfo {
            taken: Timestamp::from_toml(d.get("taken")).or_else(|| id.taken()),
            kind: util::from_name(&str_of("kind")).unwrap_or(SnapshotKind::Manual),
            title: str_of("title"),
            reason: util::from_name(&str_of("reason")),
            chars: d.get("chars").and_then(|v| v.as_integer()).unwrap_or(0).max(0) as usize,
            id,
        }
    }

    /// The description of a body with none: untitled, dated from its ID.
    fn untitled(id: SnapshotId) -> SnapshotInfo {
        SnapshotInfo { taken: id.taken(), kind: SnapshotKind::Manual, title: String::new(), reason: None, chars: 0, id }
    }
}

/// One item's snapshots folder. Any thread can read it.
#[derive(Clone, Debug)]
pub struct Snapshots {
    item_dir: PathBuf,
    dir: PathBuf,
}

impl Snapshots {
    pub(super) fn new(item_dir: PathBuf) -> Snapshots {
        let dir = item_dir.join("snapshots");
        Snapshots { item_dir, dir }
    }

    #[cfg(test)]
    fn dir(&self) -> &Path {
        &self.dir
    }

    pub(super) fn body_path(&self, id: &SnapshotId) -> PathBuf {
        self.dir.join(format!("{id}.txt"))
    }

    pub(super) fn description_path(&self, id: &SnapshotId) -> PathBuf {
        self.dir.join(format!("{id}.toml"))
    }

    /// The snapshots, newest first (SN-2). A body without a description is
    /// an untitled snapshot dated from its ID; a description without a body
    /// is ignored (PF-18). Nothing is read through a redirection (SP-6).
    pub fn list(&self) -> Vec<SnapshotInfo> {
        if fsx::is_redirection(&self.item_dir) || fsx::is_redirection(&self.dir) {
            return Vec::new();
        }
        let Ok(rd) = fs::read_dir(&self.dir) else { return Vec::new() };
        let mut out: Vec<SnapshotInfo> = Vec::new();
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_suffix(".txt").and_then(SnapshotId::parse) else { continue };
            if fsx::is_redirection(&e.path()) {
                continue;
            }
            let desc = self.dir.join(format!("{id}.toml"));
            let info = match (!fsx::is_redirection(&desc)).then(|| fs::read_to_string(&desc).ok()).flatten() {
                Some(s) => SnapshotInfo::from_toml(id, &s),
                None => SnapshotInfo::untitled(id),
            };
            out.push(info);
        }
        // ULIDs order by time; the newest first.
        out.sort_by(|a, b| b.id.cmp(&a.id));
        out
    }

    /// Whether an automatic snapshot for the first edit of the day was
    /// taken on the writer's calendar day `day` (SN-3).
    pub fn has_daily_on(&self, day: Day) -> bool {
        self.list().iter().any(|s| s.reason == Some(Reason::Daily) && s.taken.is_some_and(|t| t.local_date() == day))
    }

    /// A snapshot's text.
    pub fn read(&self, id: &SnapshotId) -> Result<Document, ReadError> {
        let path = self.body_path(id);
        if fsx::is_redirection(&self.item_dir) || fsx::is_redirection(&self.dir) || fsx::is_redirection(&path) {
            return Err(ReadError::Redirected);
        }
        let bytes = fs::read(&path)?;
        Ok(notation::read_document(&String::from_utf8_lossy(&bytes)))
    }
}

/// Removes the oldest automatic snapshots beyond `keep` (SN-4). Manual
/// snapshots are never pruned.
pub(super) fn prune(item_dir: &Path, keep: usize) -> io::Result<()> {
    let s = Snapshots::new(item_dir.to_path_buf());
    let autos: Vec<SnapshotInfo> = s.list().into_iter().filter(|i| i.kind == SnapshotKind::Auto).collect();
    for old in autos.iter().skip(keep) {
        // The body first: a crash leaves a description without a body, which is ignored.
        fsx::remove_durable(&s.body_path(&old.id))?;
        fsx::remove_durable(&s.description_path(&old.id))?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "tests write fixtures directly")]
mod tests {
    use super::*;

    #[test]
    fn descriptions_round_trip_and_untitled_bodies_list() {
        let d = tempfile::TempDir::new().unwrap();
        let s = Snapshots::new(d.path().to_path_buf());
        fs::create_dir_all(s.dir()).unwrap();
        let a = SnapshotInfo::new(SnapshotId::generate(), SnapshotKind::Auto, "", Some(Reason::Split), 12);
        std::thread::sleep(std::time::Duration::from_millis(2));
        let b = SnapshotInfo::new(SnapshotId::generate(), SnapshotKind::Manual, "書き直し前", None, 30);
        for i in [&a, &b] {
            fs::write(s.body_path(&i.id), "本文\n").unwrap();
            fs::write(s.description_path(&i.id), i.to_toml()).unwrap();
        }
        // A body alone, and a description alone.
        std::thread::sleep(std::time::Duration::from_millis(2));
        let c = SnapshotId::generate();
        fs::write(s.body_path(&c), "x\n").unwrap();
        fs::write(s.description_path(&SnapshotId::generate()), b.to_toml()).unwrap();
        let list = s.list();
        assert_eq!(list.iter().map(|i| i.id.clone()).collect::<Vec<_>>(), [c.clone(), b.id.clone(), a.id.clone()]);
        assert_eq!(list[1], b);
        assert_eq!(list[2], a);
        assert_eq!((list[0].title.as_str(), list[0].kind), ("", SnapshotKind::Manual));
        assert!(list[0].taken.is_some(), "dated from its ID");
        assert_eq!(s.read(&b.id).unwrap().plain_text(), "本文");
    }

    #[test]
    fn ids_are_checked() {
        assert!(SnapshotId::parse("../x").is_none());
        assert!(SnapshotId::parse(&util::new_ulid()).is_some());
    }

    #[test]
    fn pruning_keeps_manual_snapshots() {
        let d = tempfile::TempDir::new().unwrap();
        let s = Snapshots::new(d.path().to_path_buf());
        fs::create_dir_all(s.dir()).unwrap();
        let mut autos = Vec::new();
        for k in 0..5 {
            let kind = if k == 0 { SnapshotKind::Manual } else { SnapshotKind::Auto };
            let i = SnapshotInfo::new(SnapshotId::generate(), kind, "", None, 0);
            fs::write(s.body_path(&i.id), "x\n").unwrap();
            fs::write(s.description_path(&i.id), i.to_toml()).unwrap();
            if kind == SnapshotKind::Auto {
                autos.push(i.id);
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        prune(d.path(), 2).unwrap();
        let left: Vec<SnapshotId> = s.list().into_iter().map(|i| i.id).collect();
        assert_eq!(left.len(), 3);
        assert!(left.contains(&autos[3]) && left.contains(&autos[2]) && !left.contains(&autos[0]));
        assert_eq!(fs::read_dir(s.dir()).unwrap().count(), 6);
    }
}
