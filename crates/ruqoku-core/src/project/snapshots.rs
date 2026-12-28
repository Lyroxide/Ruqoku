use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Weak;

use serde::{Deserialize, Serialize};
use toml_edit::{DocumentMut, value};

use super::ReadError;
use crate::doc::Document;
use crate::fsx;
use crate::notation;
use crate::save_queue::{Content, SaveQueue};
use crate::timestamp::{Day, Timestamp, file_stamp, stamp_micros};
use crate::util;

/// A snapshot's timestamp names both its files. Holding one
/// means the name was checked and can be joined to a path.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct SnapshotId(String);

impl SnapshotId {
    pub(super) fn next() -> SnapshotId {
        SnapshotId(file_stamp())
    }

    fn parse(s: &str) -> Option<SnapshotId> {
        stamp_micros(s).map(|_| SnapshotId(s.to_string()))
    }

    fn taken(&self) -> Timestamp {
        stamp_micros(&self.0)
            .and_then(|t| Timestamp::from_unix(t.div_euclid(1_000_000)))
            .expect("a snapshot id is a checked UTC timestamp")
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
    /// Taken by the writer; kept until deleted.
    Manual,
    /// Taken before an operation; pruned beyond the per-document limit.
    Auto,
}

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotInfo {
    pub id: SnapshotId,
    pub taken: Timestamp,
    pub kind: SnapshotKind,
    pub title: String,
    pub reason: Option<Reason>,
    /// The character count when it was taken, on the project's primary basis.
    pub chars: usize,
}

impl SnapshotInfo {
    pub(super) fn new(
        id: SnapshotId,
        kind: SnapshotKind,
        title: &str,
        reason: Option<Reason>,
        chars: usize,
    ) -> SnapshotInfo {
        SnapshotInfo { id, taken: Timestamp::now(), kind, title: title.to_string(), reason, chars }
    }

    pub(super) fn to_toml(&self) -> String {
        let mut d = DocumentMut::new();
        d["taken"] = self.taken.to_toml();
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
            taken: Timestamp::from_toml(d.get("taken")).unwrap_or_else(|| id.taken()),
            kind: util::from_name(&str_of("kind")).unwrap_or(SnapshotKind::Manual),
            title: str_of("title"),
            reason: util::from_name(&str_of("reason")),
            chars: d.get("chars").and_then(|v| v.as_integer()).unwrap_or(0).max(0) as usize,
            id,
        }
    }
}

/// One item's snapshots folder. Any thread can read it.
#[derive(Clone, Debug)]
pub struct Snapshots {
    root: PathBuf,
    dir: PathBuf,
    queue: Weak<SaveQueue>,
}

impl Snapshots {
    pub(super) fn new(root: PathBuf, item_dir: PathBuf, queue: Weak<SaveQueue>) -> Snapshots {
        let dir = item_dir.join("snapshots");
        Snapshots { root, dir, queue }
    }

    pub(super) fn body_path(&self, id: &SnapshotId) -> PathBuf {
        self.dir.join(format!("{id}.txt"))
    }

    pub(super) fn description_path(&self, id: &SnapshotId) -> PathBuf {
        self.dir.join(format!("{id}.toml"))
    }

    /// The snapshots, newest first. A body without a description is
    /// an untitled snapshot dated from its ID; a description without a body
    /// is ignored. Nothing is read through a redirection.
    pub fn list(&self) -> Vec<SnapshotInfo> {
        if fsx::redirected_in(&self.root, &self.dir) {
            return Vec::new();
        }
        let Ok(rd) = fs::read_dir(&self.dir) else { return Vec::new() };
        let mut out: Vec<SnapshotInfo> = Vec::new();
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_suffix(".txt").and_then(SnapshotId::parse) else { continue };
            if !e.file_type().is_ok_and(|t| t.is_file()) || fsx::is_redirection(&e.path()) {
                continue;
            }
            let desc = self.description_path(&id);
            let text = if fsx::is_redirection(&desc) { None } else { fsx::read_text(&desc).ok() };
            out.push(SnapshotInfo::from_toml(id, &text.unwrap_or_default()));
        }
        out.sort_unstable_by(|a, b| b.id.cmp(&a.id));
        out
    }

    /// Whether an automatic snapshot for the first edit of the day was
    /// taken on the writer's calendar day `day`.
    pub fn has_daily_on(&self, day: Day) -> bool {
        self.list().iter().any(|s| s.reason == Some(Reason::Daily) && s.taken.local_date() == day)
    }

    /// A snapshot's text. One the save queue has yet to write is read from
    /// the queue, so a snapshot listed as soon as it is taken can be
    /// compared and restored at once.
    pub fn read(&self, id: &SnapshotId) -> Result<Document, ReadError> {
        let path = self.body_path(id);
        if fsx::redirected_in(&self.root, &path) {
            return Err(ReadError::Redirected);
        }
        if let Some(Content::Text { doc, .. }) = self.queue.upgrade().and_then(|q| q.pending(&path)) {
            return Ok(doc);
        }
        Ok(notation::read_document(&fsx::read_text(&path)?))
    }
}

pub(super) fn prune(root: &Path, item_dir: &Path, keep: usize) -> io::Result<()> {
    let s = Snapshots::new(root.to_owned(), item_dir.to_path_buf(), Weak::new());
    for old in s.list().into_iter().filter(|i| i.kind == SnapshotKind::Auto).skip(keep) {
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
        let s = Snapshots::new(d.path().to_owned(), d.path().to_path_buf(), Weak::new());
        fs::create_dir_all(&s.dir).unwrap();
        let a = SnapshotInfo::new(SnapshotId::next(), SnapshotKind::Auto, "", Some(Reason::Split), 12);
        let b = SnapshotInfo::new(SnapshotId::next(), SnapshotKind::Manual, "書き直し前", None, 30);
        for i in [&a, &b] {
            fs::write(s.body_path(&i.id), "本文\n").unwrap();
            fs::write(s.description_path(&i.id), i.to_toml()).unwrap();
        }
        let c = SnapshotId::next();
        fs::write(s.body_path(&c), "x\n").unwrap();
        fs::write(s.description_path(&SnapshotId::next()), b.to_toml()).unwrap();
        let list = s.list();
        assert_eq!(list.iter().map(|i| i.id.clone()).collect::<Vec<_>>(), [c.clone(), b.id.clone(), a.id.clone()]);
        assert_eq!(list[1], b);
        assert_eq!(list[2], a);
        assert_eq!((list[0].title.as_str(), list[0].kind), ("", SnapshotKind::Manual));
        assert_eq!(list[0].taken, c.taken());
        assert_eq!(s.read(&b.id).unwrap().plain_text(), "本文");
        fs::write(s.body_path(&b.id), [0xff]).unwrap();
        assert!(s.read(&b.id).is_err(), "a damaged snapshot must not restore as replacement characters");
        fs::create_dir(s.body_path(&SnapshotId::next())).unwrap();
        assert_eq!(s.list(), list);
    }

    #[test]
    fn ids_are_checked() {
        assert!(SnapshotId::parse("../x").is_none());
        assert!(SnapshotId::parse(&crate::timestamp::file_stamp()).is_some());
    }

    #[test]
    fn pruning_keeps_manual_snapshots() {
        let d = tempfile::TempDir::new().unwrap();
        let s = Snapshots::new(d.path().to_owned(), d.path().to_path_buf(), Weak::new());
        fs::create_dir_all(&s.dir).unwrap();
        let mut autos = Vec::new();
        for k in 0..5 {
            let kind = if k == 0 { SnapshotKind::Manual } else { SnapshotKind::Auto };
            let i = SnapshotInfo::new(SnapshotId::next(), kind, "", None, 0);
            fs::write(s.body_path(&i.id), "x\n").unwrap();
            fs::write(s.description_path(&i.id), i.to_toml()).unwrap();
            if kind == SnapshotKind::Auto {
                autos.push(i.id);
            }
        }
        prune(d.path(), d.path(), 2).unwrap();
        let left: Vec<SnapshotId> = s.list().into_iter().map(|i| i.id).collect();
        assert_eq!(left.len(), 3);
        assert!(left.contains(&autos[3]) && left.contains(&autos[2]) && !left.contains(&autos[0]));
        assert_eq!(fs::read_dir(&s.dir).unwrap().count(), 6);
    }
}
