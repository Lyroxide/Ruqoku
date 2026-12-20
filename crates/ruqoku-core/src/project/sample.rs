//! The bundled sample project in `assets/sample/`, copied into a fresh,
//! editable folder when the writer creates a sample.

use super::{Item, ItemId, ItemKind, MANIFEST, WritingMode};
use crate::timestamp::Timestamp;
use crate::{fsx, util};
use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::str::FromStr;
use std::sync::OnceLock;
use toml_edit::{DocumentMut, Item as TItem, Table, value};

include!(concat!(env!("OUT_DIR"), "/sample_project.rs"));

struct Summary {
    title: String,
    synopsis: String,
}

fn summary() -> &'static Summary {
    static CACHE: OnceLock<Summary> = OnceLock::new();
    CACHE.get_or_init(read_summary)
}

/// The sample project's title from `assets/sample/project.ruqoku`.
pub fn title() -> &'static str {
    &summary().title
}

/// The synopsis of the sample project's opening manuscript scene.
pub fn synopsis() -> &'static str {
    &summary().synopsis
}

fn embedded_file(rel: &str) -> Option<&'static [u8]> {
    SAMPLE_FILES.binary_search_by_key(&rel, |&(p, _)| p).ok().map(|i| SAMPLE_FILES[i].1)
}

fn read_summary() -> Summary {
    let manifest_bytes = embedded_file(MANIFEST).expect("assets/sample/project.ruqoku must be embedded");
    let manifest_str = std::str::from_utf8(manifest_bytes).expect("sample manifest is UTF-8");
    let doc = DocumentMut::from_str(manifest_str).expect("sample manifest is valid TOML");
    let title = doc.get("title").and_then(|v| v.as_str()).unwrap_or_default().to_string();
    let manuscript = doc
        .get("roots")
        .and_then(|t| t.get("manuscript"))
        .and_then(|v| v.as_str())
        .unwrap_or_default();

    let mut children: HashMap<String, Vec<(String, String, ItemKind)>> = HashMap::new();
    for &(rel, bytes) in SAMPLE_FILES {
        let Some(rest) = rel.strip_prefix("items/") else { continue };
        let Some((id, file)) = rest.split_once('/') else { continue };
        if file != "item.toml" {
            continue;
        }
        let Ok(src) = std::str::from_utf8(bytes) else { continue };
        let Some(item_id) = ItemId::parse(id) else { continue };
        let Ok(item) = Item::from_toml(item_id, src) else { continue };
        if let Some(parent) = item.parent {
            children.entry(parent.as_str().to_string()).or_default().push((
                item.order,
                id.to_string(),
                item.kind,
            ));
        }
    }
    for list in children.values_mut() {
        list.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    }
    let synopsis = first_text_id(manuscript, &children)
        .and_then(|id| embedded_file(&format!("items/{id}/synopsis.txt")))
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    Summary { title, synopsis }
}

fn first_text_id(parent: &str, children: &HashMap<String, Vec<(String, String, ItemKind)>>) -> Option<String> {
    let list = children.get(parent)?;
    for (_, id, kind) in list {
        if *kind == ItemKind::Text {
            return Some(id.clone());
        }
        if let Some(found) = first_text_id(id, children) {
            return Some(found);
        }
    }
    None
}

pub(super) fn create(dir: &Path, title: &str, mode: WritingMode) -> io::Result<()> {
    fsx::create_dir_durable(dir)?;
    let mut manifest_bytes: Option<&[u8]> = None;
    for &(rel, bytes) in SAMPLE_FILES {
        if rel == MANIFEST {
            manifest_bytes = Some(bytes);
            continue;
        }
        let dest = dir.join(rel);
        if let Some(parent) = dest.parent() {
            fsx::create_dir_durable(parent)?;
        }
        fsx::write_atomic(&dest, bytes)?;
    }
    fsx::write_atomic(&dir.join(".gitignore"), b".ruqoku/\n")?;

    let raw = manifest_bytes
        .and_then(|b| std::str::from_utf8(b).ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing embedded sample manifest"))?;
    let mut doc = DocumentMut::from_str(raw)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    doc["id"] = value(ulid::Ulid::new().to_string());
    doc["title"] = value(title);
    doc["created"] = Timestamp::now().to_toml();
    if !doc.contains_table("writing") {
        doc["writing"] = TItem::Table(Table::new());
    }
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
    use crate::project::{CreateError, Project, Template, TextKind};
    use crate::warnings::{self, Checks};
    use crate::notation;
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

    #[test]
    fn checked_in_sample_project_opens_cleanly() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/sample");
        let p = Project::open_unlocked(&dir, Lang::Ja).unwrap();
        assert!(p.repairs().is_empty(), "repairs: {:?}", p.repairs());
        assert_eq!(p.manifest().title, title());
    }
}
