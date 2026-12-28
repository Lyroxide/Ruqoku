//! The list of recent projects the start screen shows (`recent.json`).

use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::blurb;
use crate::doc::Document;
use crate::i18n::Lang;
use crate::project::{ItemId, Project, WritingMode};
use crate::settings::paths;
use crate::targets::{ProjectTargets, WeekdaySet};
use crate::timestamp::{self, Timestamp};

pub const MAX_RECENT: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentProject {
    pub path: PathBuf,
    pub title: String,
    pub last_opened: Timestamp,
    pub manuscript_chars: usize,
    pub details: Details,
}

/// What a cover says about a book without opening it, as it was when the book
/// was last open here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Details {
    #[serde(serialize_with = "with_offset")]
    pub created: Option<Timestamp>,
    /// The manuscript's. A session's target says nothing once it is over.
    #[serde(with = "targets")]
    pub targets: ProjectTargets,
    /// The scene the writer was in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<ItemId>,
    /// Its last line, as it is quoted.
    pub last_line: String,
    /// Its name, after those of the folders it is in.
    pub place: String,
    /// Whether the book is set vertically, and so opens at the right.
    pub vertical: bool,
}

impl Details {
    /// What `project` says of itself. `scene` is the document the writer was
    /// in, with its text.
    pub fn new(project: &Project, scene: Option<(&ItemId, &Document)>, lang: Lang) -> Details {
        let m = project.manifest();
        let (last_line, place) = match scene {
            Some((id, body)) => {
                let titles = project.path_titles(id, lang);
                (blurb::last_line(body), titles.get(1..).unwrap_or_default().join("・"))
            }
            None => Default::default(),
        };
        Details {
            created: m.created,
            targets: ProjectTargets { session: None, ..m.targets.clone() },
            scene: scene.map(|(id, _)| id.clone()),
            last_line,
            place,
            vertical: m.default_mode == WritingMode::Vertical,
        }
    }
}

fn with_offset<S: Serializer>(t: &Option<Timestamp>, s: S) -> Result<S::Ok, S::Error> {
    t.map(Timestamp::with_offset).serialize(s)
}

mod targets {
    use super::*;

    #[derive(Serialize, Deserialize)]
    struct Stored {
        chars: Option<NonZeroUsize>,
        deadline: Option<String>,
        writing_days: Option<Vec<String>>,
    }

    pub fn serialize<S: Serializer>(t: &ProjectTargets, s: S) -> Result<S::Ok, S::Error> {
        let days = t.writing_days;
        let named = || days.to_toml_names().into_iter().map(str::to_owned).collect();
        let stored = Stored {
            chars: t.manuscript,
            deadline: t.deadline.map(timestamp::format_day),
            writing_days: (days != WeekdaySet::ALL).then(named),
        };
        stored.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<ProjectTargets, D::Error> {
        let stored = Stored::deserialize(d)?;
        Ok(ProjectTargets {
            manuscript: stored.chars,
            deadline: stored.deadline.as_deref().and_then(timestamp::parse_day),
            writing_days: stored
                .writing_days
                .map_or(WeekdaySet::ALL, |days| WeekdaySet::from_toml_names(days.iter().map(String::as_str))),
            session: None,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentList {
    #[serde(serialize_with = "saveable", deserialize_with = "readable")]
    pub projects: Vec<RecentProject>,
}

fn readable<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<RecentProject>, D::Error> {
    let entries = Vec::<serde_json::Value>::deserialize(d)?;
    Ok(entries.into_iter().filter_map(|v| serde_json::from_value(v).ok()).take(MAX_RECENT).collect())
}

// A native path that JSON cannot represent must not prevent saving the other books.
fn saveable<S: Serializer>(projects: &[RecentProject], s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(projects.iter().filter(|p| p.path.to_str().is_some()))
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

    pub fn bytes(&self) -> std::io::Result<Vec<u8>> {
        Ok(serde_json::to_vec_pretty(self)?)
    }

    fn index(&self, path: &Path) -> Option<usize> {
        if let Some(i) = self.projects.iter().position(|p| p.path == path) {
            return Some(i);
        }
        let root = path.canonicalize().ok()?;
        self.projects.iter().position(|p| p.path == root || p.path.canonicalize().is_ok_and(|other| other == root))
    }

    /// Moves a project to the top of the list. A count not known yet keeps the
    /// one listed.
    pub fn touch(&mut self, path: &Path, title: &str, chars: Option<usize>) {
        let known = self.index(path).map(|i| self.projects.remove(i));
        let chars = chars.or(known.as_ref().map(|p| p.manuscript_chars)).unwrap_or(0);
        self.projects.insert(
            0,
            RecentProject {
                path: path.to_path_buf(),
                title: title.to_string(),
                last_opened: Timestamp::now(),
                manuscript_chars: chars,
                details: known.map(|p| p.details).unwrap_or_default(),
            },
        );
        self.projects.truncate(MAX_RECENT);
    }

    /// Updates a project's title and count. A count not known yet keeps the one
    /// listed.
    pub fn update_count(&mut self, path: &Path, title: &str, chars: Option<usize>) {
        if let Some(i) = self.index(path) {
            let p = &mut self.projects[i];
            p.manuscript_chars = chars.unwrap_or(p.manuscript_chars);
            p.title = title.to_string();
        }
    }

    pub fn scene(&self, path: &Path) -> Option<&ItemId> {
        self.projects[self.index(path)?].details.scene.as_ref()
    }

    pub fn update_details(&mut self, path: &Path, details: Details) {
        if let Some(i) = self.index(path) {
            self.projects[i].details = details;
        }
    }

    /// Follows a project whose folder was moved from `lost` to `found`. One
    /// already listed there stays as it is, and only the lost entry goes.
    pub fn relocate(&mut self, lost: &Path, found: &Path) {
        let Some(at) = self.projects.iter().position(|p| p.path == lost) else { return };
        if self.index(found).is_some_and(|i| i != at) {
            self.projects.remove(at);
        } else {
            self.projects[at].path = found.to_path_buf();
        }
    }

    pub fn remove(&mut self, path: &Path) {
        self.projects.retain(|p| p.path != path);
    }

    /// Whether the project's folder still exists (missing ones are greyed).
    pub fn exists(p: &RecentProject) -> bool {
        Project::resolve(&p.path).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Template;
    use crate::targets::SessionTarget;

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
        recent.touch(&alias, "Second", None);
        assert_eq!(recent.projects.len(), 1);
        assert_eq!(recent.projects[0].manuscript_chars, 18);
        recent.update_count(&root, "Revised", Some(24));
        assert_eq!(recent.projects[0].path, alias);
        assert_eq!(recent.projects[0].title, "Revised");

        let path = dir.path().join("recent.json");
        std::fs::write(&path, recent.bytes().unwrap()).unwrap();
        assert_eq!(RecentList::load_from(&path), recent);
    }

    #[test]
    fn a_moved_book_is_found_again_and_listed_once() {
        let mut recent = RecentList::default();
        let (lost, found) = (Path::new("/p/lost"), Path::new("/p/found"));
        recent.touch(lost, "海", Some(7));
        recent.touch(Path::new("/p/other"), "灯台", None);
        recent.relocate(lost, found);
        let listed = |recent: &RecentList| -> Vec<PathBuf> { recent.projects.iter().map(|p| p.path.clone()).collect() };
        assert_eq!(listed(&recent), [Path::new("/p/other"), found]);
        assert_eq!(recent.projects[1].manuscript_chars, 7);
        recent.touch(lost, "海", None);
        recent.relocate(lost, found);
        assert_eq!(listed(&recent), [Path::new("/p/other"), found]);
        recent.relocate(lost, found);
        recent.relocate(found, found);
        assert_eq!(listed(&recent), [Path::new("/p/other"), found]);
        assert_eq!(recent.projects[1].manuscript_chars, 7);
    }

    #[cfg(unix)]
    #[test]
    fn a_non_unicode_folder_does_not_stop_the_rest_of_the_list_being_saved() {
        use std::os::unix::ffi::OsStrExt;
        let mut recent = RecentList::default();
        let path = Path::new(std::ffi::OsStr::from_bytes(b"/p/\xff"));
        recent.touch(path, "a", None);
        recent.touch(Path::new("/p/b"), "b", Some(5));
        let saved: RecentList = serde_json::from_slice(&recent.bytes().unwrap()).unwrap();
        assert_eq!(recent.projects.len(), 2);
        assert_eq!(saved.projects, recent.projects[..1]);
    }

    #[test]
    fn a_broken_cover_does_not_erase_the_other_recent_projects() {
        let mut recent = RecentList::default();
        recent.touch(Path::new("a"), "A", Some(10));
        recent.touch(Path::new("b"), "B", Some(15));
        let mut file = serde_json::to_value(&recent).unwrap();
        let incomplete = serde_json::json!({"path": "bad", "title": "Missing fields"});
        file["projects"].as_array_mut().unwrap().insert(1, incomplete);
        let path = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(path.path(), serde_json::to_vec(&file).unwrap()).unwrap();
        let mut read = RecentList::load_from(path.path());
        assert_eq!(read, recent);
        read.touch(Path::new("c"), "C", Some(20));
        std::fs::write(path.path(), read.bytes().unwrap()).unwrap();
        assert_eq!(RecentList::load_from(path.path()).projects[1..], recent.projects);
    }

    #[test]
    fn the_cover_keeps_its_quote_and_local_creation_time() {
        let dir = tempfile::tempdir().unwrap();
        let (at, stored) = (dir.path().join("book"), dir.path().join("recent.json"));
        let mut recent = RecentList::default();
        recent.touch(&at, "灯台", Some(7));
        let details = Details {
            created: Timestamp::parse("2026-12-01T06:00:00+09:00"),
            targets: ProjectTargets {
                manuscript: NonZeroUsize::new(60_000),
                deadline: timestamp::parse_day("2027-03-31"),
                writing_days: WeekdaySet::from_toml_names(["mon", "sat"]),
                session: None,
            },
            scene: Some(ItemId::generate()),
            last_line: "霧の向こうで、鐘が鳴った。".into(),
            place: "第一章・霧".into(),
            vertical: true,
        };
        recent.update_details(&at, details.clone());
        recent.update_details(Path::new("/p/3"), Details::default());
        recent.touch(&at, "灯台", None);
        assert_eq!(recent.projects[0].details, details, "opening it again keeps what is known");
        assert_eq!((recent.scene(&at), recent.scene(Path::new("/p/2"))), (details.scene.as_ref(), None));
        std::fs::write(&stored, recent.bytes().unwrap()).unwrap();
        let read = RecentList::load_from(&stored);
        assert_eq!(read, recent);
        let begun = read.projects[0].details.created.unwrap();
        assert_eq!(begun.with_offset(), "2026-12-01T06:00:00+09:00", "its number is read from the clock there");
        for key in ["details", "manuscript_chars"] {
            let mut entry = serde_json::to_value(&read.projects[0]).unwrap();
            entry.as_object_mut().unwrap().remove(key);
            assert!(serde_json::from_value::<RecentProject>(entry).is_err(), "{key} is required");
        }
    }

    #[test]
    fn a_project_tells_its_cover_what_the_writer_was_in() {
        let dir = tempfile::tempdir().unwrap();
        let path = Project::create(dir.path(), "灯台", Template::WebNovel, WritingMode::Vertical, Lang::Ja).unwrap();
        let mut project = Project::open_unlocked(&path, Lang::Ja).unwrap();
        project.update_manifest(|m| {
            m.targets.manuscript = NonZeroUsize::new(3000);
            m.targets.session = SessionTarget::fixed(500);
        });
        let scene = project.manuscript_documents()[0].clone();
        let body = crate::notation::read_document("朝。\n「もう行くよ」\n\n");
        let details = Details::new(&project, Some((&scene, &body)), Lang::Ja);
        assert_eq!((details.scene.as_ref(), details.last_line.as_str()), (Some(&scene), "もう行くよ"));
        assert_eq!(details.place, project.path_titles(&scene, Lang::Ja)[1..].join("・"));
        assert_eq!((details.targets.manuscript, details.targets.session), (NonZeroUsize::new(3000), None));
        assert!(details.vertical && details.created == project.manifest().created && details.created.is_some());
        assert_eq!(Details::new(&project, None, Lang::Ja).last_line, "");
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
    }
}
