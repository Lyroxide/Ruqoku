//! The bundled sample project in `assets/sample/`, copied into a fresh,
//! editable folder when the writer creates a sample.

use super::{MANIFEST, WritingMode};
use crate::timestamp::Timestamp;
use crate::{fsx, util};
use std::io;
use std::path::Path;
use std::str::FromStr;
use std::sync::OnceLock;
use toml_edit::{DocumentMut, value};

include!(concat!(env!("OUT_DIR"), "/sample_project.rs"));

fn embedded_text(rel: &str) -> &'static str {
    let i = SAMPLE_FILES.binary_search_by_key(&rel, |&(p, _)| p).expect("bundled sample file");
    std::str::from_utf8(SAMPLE_FILES[i].1).expect("sample text is UTF-8")
}

pub fn title() -> &'static str {
    static TITLE: OnceLock<String> = OnceLock::new();
    TITLE.get_or_init(|| {
        let doc = DocumentMut::from_str(embedded_text(MANIFEST)).expect("valid sample project");
        doc["title"].as_str().expect("sample title").to_owned()
    })
}

pub fn synopsis() -> &'static str {
    embedded_text(".ruqoku/data/attachments/scene-1-mark/synopsis.txt").trim()
}

pub(super) fn create(dir: &Path, title: &str, mode: WritingMode) -> io::Result<()> {
    fsx::create_dir_durable(dir)?;
    for &(rel, bytes) in SAMPLE_FILES {
        if rel == MANIFEST {
            continue;
        }
        let dest = dir.join(rel);
        fsx::create_dir_durable(fsx::parent_dir(&dest))?;
        fsx::write_atomic(&dest, bytes)?;
    }
    fsx::write_atomic(&dir.join(".gitignore"), super::storage::IGNORE.as_bytes())?;

    let raw = embedded_text(MANIFEST);
    let mut doc = DocumentMut::from_str(raw).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let index = super::storage::parse(dir, raw.as_bytes(), crate::i18n::Lang::Ja).map_err(io::Error::other)?;
    for loc in index.files.values().filter(|loc| loc.directory) {
        fsx::create_dir_durable(&loc.path)?;
    }
    doc["id"] = value(super::naming::project_id(title));
    doc["title"] = value(title);
    doc["created"] = Timestamp::here().to_toml_with_offset();
    doc["app_version"] = value(super::APP_VERSION);
    doc["writing"]["default_mode"] = value(util::name_of(&mode));
    // Only a complete project should be recognised by Open or the desktop.
    fsx::write_atomic(&dir.join(MANIFEST), doc.to_string().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;
    use crate::links::Notes;
    use crate::names::NameIndex;
    use crate::notation;
    use crate::project::{CreateError, ItemKind, Project, Template, TextKind};
    use crate::warnings::{self, Checks};
    use std::time::Duration;

    #[test]
    fn sample_is_a_real_independent_editable_project() {
        assert_eq!(title(), "鷺坂の白地図");
        assert!(!synopsis().is_empty());

        let parent = tempfile::tempdir().unwrap();
        let checks = Checks {
            closing: vec!['」', '』', '）', '】'],
            paired_marks: true,
            spacing: true,
            indent: Some(vec!['「', '『', '（', '【']),
            trailing: true,
        };
        let mut ids = Vec::new();
        for lang in Lang::ALL {
            let create = || Project::create(parent.path(), lang.code(), Template::Sample, WritingMode::Horizontal, lang);
            let root = create().unwrap();
            let p = Project::open(&root.join(MANIFEST), false, lang).unwrap();
            assert!(p.repairs().is_empty());
            assert_eq!(p.manifest().title, lang.code());
            assert_eq!(p.manifest().default_mode, WritingMode::Horizontal);
            ids.push(p.manifest().id.clone());

            let docs: Vec<_> =
                p.manuscript_documents().into_iter().filter(|id| p.item(id).unwrap().kind == ItemKind::Text).collect();
            assert_eq!(docs.len(), 3);
            for id in &docs {
                let it = p.item(id).unwrap();
                assert!(it.status.is_some() && it.label.is_some() && it.target.is_some());
                assert!(!p.plain_file(id, TextKind::Synopsis).read().unwrap().is_empty());
                let doc = p.body_file(id).read().unwrap().doc;
                assert!(!doc.para(0).text.is_empty());
                assert!(warnings::document_warnings(&doc, 0..doc.len(), &checks).is_empty(), "warnings in {}", it.title);
            }
            let first = &docs[0];
            assert_eq!(p.item(first).unwrap().title, "赤鉛筆の印");
            assert_eq!(p.plain_file(first, TextKind::Synopsis).read().unwrap().trim(), synopsis());
            let text = notation::write_document(&p.body_file(first).read().unwrap().doc);
            assert!(text.contains("《さぎさか》") && text.contains("《《余白》》"));
            let all_comments: Vec<_> = docs.iter().map(|id| p.comments_file(id).read().unwrap()).collect();
            assert_eq!(all_comments[0].len(), 1);
            assert_eq!(all_comments[1].len(), 1);
            assert_eq!(all_comments[2].len(), 1);
            let notes = Notes::new(&docs, |id| docs.iter().position(|d| d == id).map(|i| all_comments[i].as_slice()));
            let planted = notes.foreshadowing();
            assert_eq!(planted.len(), 1);
            assert_eq!(planted[0].payoffs, 1);

            let note = &p.children(&p.manifest().research)[0];
            assert_eq!(p.item(note).unwrap().title, "鷺坂の調査メモ");
            assert!(!docs.contains(note));

            let index = NameIndex::build(&p);
            let names: Vec<&str> = index.names().iter().map(|n| n.text.as_str()).collect();
            assert_eq!(names, ["三宅", "調査員", "園部", "先輩", "笠井", "鷺坂"]);
            for name in index.names().iter().filter(|n| n.is_title) {
                let synopsis = p.plain_file(&name.page, TextKind::Synopsis).read().unwrap();
                assert!(name.reading.is_some() && !synopsis.is_empty(), "{}", name.text);
            }
            let opening = p.body_file(first).read().unwrap().doc.para(0).text.clone();
            let found: Vec<&str> = index.find(&opening).into_iter().map(|m| &opening[m.range]).collect();
            assert_eq!(found, ["鷺坂", "三宅"], "{opening}");

            p.save_text(first, notation::read_document("次の朝"), Vec::new());
            p.queue().flush(Duration::from_secs(5)).unwrap();
            drop(p);
            assert!(matches!(create(), Err(CreateError::NotEmpty)));
            let reopened = Project::open(&root, false, Lang::En).unwrap();
            assert_eq!(reopened.item(first).unwrap().title, "赤鉛筆の印");
            assert_eq!(reopened.body_file(first).read().unwrap().doc.para(0).text, "次の朝");
        }
        assert_ne!(ids[0], ids[1], "each copy gets its own project id");
    }
}
