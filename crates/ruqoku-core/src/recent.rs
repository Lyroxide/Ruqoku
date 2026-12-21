//! The list of recent projects the start screen shows (`recent.json`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fsx;
use crate::settings::paths;
use crate::timestamp::Timestamp;

pub const MAX_RECENT: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentProject {
    pub path: PathBuf,
    pub title: String,
    pub last_opened: Timestamp,
    #[serde(default)]
    pub manuscript_chars: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentList {
    pub projects: Vec<RecentProject>,
}

impl RecentList {
    pub fn path() -> PathBuf {
        paths::state_dir().join("recent.json")
    }

    pub fn load_from(path: &Path) -> RecentList {
        let mut recent: Self =
            std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        // Older lists can contain both a folder and its resolved path.
        // Keep the newest entry, including the writer's spelling of it.
        let mut seen = HashSet::new();
        recent.projects.retain(|p| seen.insert(p.path.canonicalize().unwrap_or_else(|_| p.path.clone())));
        recent
    }

    pub fn load() -> RecentList {
        Self::load_from(&Self::path())
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        fsx::write_atomic(path, &self.bytes()?)
    }

    pub fn bytes(&self) -> std::io::Result<Vec<u8>> {
        Ok(serde_json::to_vec_pretty(self)?)
    }

    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&Self::path())
    }

    fn index(&self, path: &Path) -> Option<usize> {
        if let Some(i) = self.projects.iter().position(|p| p.path == path) {
            return Some(i);
        }
        let root = path.canonicalize().ok()?;
        self.projects.iter().position(|p| p.path == root || p.path.canonicalize().is_ok_and(|other| other == root))
    }

    /// Moves a project to the top of the list, updating its details. A count
    /// not known yet keeps the one listed.
    pub fn touch(&mut self, path: &Path, title: &str, chars: Option<usize>) {
        let known = self.index(path).map(|i| self.projects.remove(i).manuscript_chars);
        let chars = chars.or(known).unwrap_or(0);
        self.projects.insert(
            0,
            RecentProject {
                path: path.to_path_buf(),
                title: title.to_string(),
                last_opened: Timestamp::now(),
                manuscript_chars: chars,
            },
        );
        self.projects.truncate(MAX_RECENT);
    }

    /// Updates a project's details. A count not known yet keeps the one listed.
    pub fn update_count(&mut self, path: &Path, title: &str, chars: Option<usize>) {
        if let Some(i) = self.index(path) {
            let p = &mut self.projects[i];
            p.manuscript_chars = chars.unwrap_or(p.manuscript_chars);
            p.title = title.to_string();
        }
    }

    pub fn remove(&mut self, path: &Path) {
        self.projects.retain(|p| p.path != path);
    }

    /// Whether the project's folder still exists (missing ones are greyed).
    pub fn exists(p: &RecentProject) -> bool {
        crate::project::Project::resolve(&p.path).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_share_one_recent_entry_and_keep_the_latest_path() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("book");
        std::fs::create_dir(&folder).unwrap();
        let root = folder.canonicalize().unwrap();
        #[cfg(unix)]
        let alias = folder.join("..").join("book");
        #[cfg(windows)]
        let alias = folder;
        let mut recent = RecentList::default();
        recent.touch(&root, "First", Some(18));
        let old = recent.projects[0].clone();
        recent.touch(&alias, "Second", None);
        assert_eq!(recent.projects.len(), 1);
        assert_eq!(recent.projects[0].manuscript_chars, 18);
        recent.update_count(&root, "Revised", Some(24));
        assert_eq!(recent.projects[0].path, alias);
        assert_eq!(recent.projects[0].title, "Revised");

        let path = dir.path().join("recent.json");
        recent.projects.push(old);
        recent.save_to(&path).unwrap();
        let loaded = RecentList::load_from(&path);
        assert_eq!(loaded.projects, recent.projects[..1]);
    }

    #[test]
    fn touch_orders_and_truncates() {
        let mut r = RecentList::default();
        for i in 0..25 {
            r.touch(Path::new(&format!("/p/{i}")), &i.to_string(), Some(i));
        }
        assert_eq!(r.projects.len(), MAX_RECENT);
        assert_eq!(r.projects[0].title, "24");
        r.touch(Path::new("/p/10"), "ten", None);
        assert_eq!(r.projects[0].title, "ten");
        assert_eq!(r.projects[0].manuscript_chars, 10, "an unknown count keeps the one listed");
        r.update_count(Path::new("/p/10"), "ten", Some(1));
        assert_eq!(r.projects[0].manuscript_chars, 1);
        assert_eq!(r.projects.iter().filter(|p| p.path == Path::new("/p/10")).count(), 1);
        let d = tempfile::TempDir::new().unwrap();
        let path = d.path().join("state").join("recent.json");
        r.save_to(&path).unwrap();
        assert_eq!(RecentList::load_from(&path), r);
    }
}
