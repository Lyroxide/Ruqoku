//! The list of recent projects (`recent.json`, §19.9, SH-14).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fsx;
use crate::settings::paths;

pub const MAX_RECENT: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentProject {
    pub path: PathBuf,
    pub title: String,
    /// RFC 3339.
    pub last_opened: String,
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
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn load() -> RecentList {
        Self::load_from(&Self::path())
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        fsx::write_atomic(path, serde_json::to_string_pretty(self).unwrap().as_bytes())
    }

    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&Self::path())
    }

    /// Moves a project to the top of the list, updating its details. A count
    /// not known yet keeps the one listed.
    pub fn touch(&mut self, path: &Path, title: &str, chars: Option<usize>) {
        let known = self.projects.iter().find(|p| p.path == path).map(|p| p.manuscript_chars);
        let chars = chars.or(known).unwrap_or(0);
        self.projects.retain(|p| p.path != path);
        self.projects.insert(
            0,
            RecentProject {
                path: path.to_path_buf(),
                title: title.to_string(),
                last_opened: crate::util::now_rfc3339(),
                manuscript_chars: chars,
            },
        );
        self.projects.truncate(MAX_RECENT);
    }

    /// Updates a project's details. A count not known yet keeps the one listed.
    pub fn update_count(&mut self, path: &Path, title: &str, chars: Option<usize>) {
        if let Some(p) = self.projects.iter_mut().find(|p| p.path == path) {
            p.manuscript_chars = chars.unwrap_or(p.manuscript_chars);
            p.title = title.to_string();
        }
    }

    pub fn remove(&mut self, path: &Path) {
        self.projects.retain(|p| p.path != path);
    }

    /// Whether the project's folder still exists (SH-17: missing ones are greyed).
    pub fn exists(p: &RecentProject) -> bool {
        p.path.join(crate::project::MANIFEST).is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let d = std::env::temp_dir().join(format!("ruqoku-recent-{}", std::process::id()));
        let path = d.join("recent.json");
        r.save_to(&path).unwrap();
        assert_eq!(RecentList::load_from(&path), r);
    }
}
