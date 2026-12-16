//! A fresh, editable story, never a project opened in the installation folder.
//! The manuscript is Japanese in both languages. Its planning material is localised.

use super::{Alias, DocumentTarget, Item, ItemKind, Manifest, PageNames, TextKind, write_new_item};
use crate::i18n::Lang;
use crate::{fsx, notation, order};
use std::io;
use std::path::Path;

pub(super) fn write(root: &Path, manifest: &Manifest, lang: Lang) -> io::Result<()> {
    let scenes = [
        ("sample.ticket", "sample.ticket_synopsis", "sample.ticket_notes", include_str!("../../../../assets/sample/ticket.txt")),
        ("sample.platform", "sample.platform_synopsis", "sample.platform_notes", include_str!("../../../../assets/sample/platform.txt")),
        ("sample.reply", "sample.reply_synopsis", "sample.reply_notes", include_str!("../../../../assets/sample/reply.txt")),
    ];
    let chapter = Item::new(
        ItemKind::Folder,
        &lang.t("sample.chapter"),
        Some(manifest.manuscript.clone()),
        order::spread(1).remove(0),
    );
    write_new_item(root, &chapter)?;
    for (i, ((title, synopsis, notes, body), key)) in scenes.into_iter().zip(order::spread(scenes.len())).enumerate() {
        let mut scene = Item::new(ItemKind::Text, &lang.t(title), Some(chapter.id.clone()), key);
        scene.status = Some(manifest.statuses[3 - i].id.clone());
        scene.label = Some(manifest.labels[[4, 1, 4][i]].id.clone());
        scene.target = DocumentTarget::new(300, None);
        let dir = write_new_item(root, &scene)?;
        let body = notation::write_document(&notation::read_document(body.trim_end()));
        for (kind, text) in [
            (TextKind::Body, body),
            (TextKind::Synopsis, lang.t(synopsis)),
            (TextKind::Notes, lang.t(notes)),
        ] {
            fsx::write_atomic(&dir.join(kind.file_name()), text.as_bytes())?;
        }
    }
    let research = Item::new(
        ItemKind::Text,
        &lang.t("sample.timetable"),
        Some(manifest.research.clone()),
        order::spread(1).remove(0),
    );
    let dir = write_new_item(root, &research)?;
    fsx::write_atomic(&dir.join(TextKind::Body.file_name()), lang.t("sample.timetable_text").as_bytes())?;
    write_names(root, lang)
}

/// A root marked to recognise names, with pages for Mio, her grandfather
/// and the station under the names the story calls them by. The names are
/// Japanese in both languages, as the story is.
fn write_names(root: &Path, lang: Lang) -> io::Result<()> {
    let mut folder = Item::new(ItemKind::Root, &lang.t("sample.names"), None, order::spread(1).remove(0));
    folder.recognise_names = true;
    write_new_item(root, &folder)?;
    let alias =
        |text: &str, reading: Option<&str>| Alias { text: text.into(), reading: reading.map(Into::into), ruby: false };
    let pages = [
        ("澪", "みお", vec![], "sample.mio_synopsis"),
        (
            "駅長",
            "えきちょう",
            vec![alias("祖父", Some("そふ")), alias("おじいちゃん", None)],
            "sample.stationmaster_synopsis",
        ),
        ("潮待", "しおまち", vec![], "sample.shiomachi_synopsis"),
    ];
    for ((title, reading, aliases, synopsis), key) in pages.into_iter().zip(order::spread(3)) {
        let mut page = Item::new(ItemKind::Text, title, Some(folder.id.clone()), key);
        page.names = PageNames { reading: Some(reading.into()), aliases, ..PageNames::default() };
        let dir = write_new_item(root, &page)?;
        fsx::write_atomic(&dir.join(TextKind::Synopsis.file_name()), lang.t(synopsis).as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names::NameIndex;
    use crate::project::{CreateError, MANIFEST, Project, Template, WritingMode};
    use std::time::Duration;

    #[test]
    fn sample_is_a_localised_independent_editable_project() {
        let parent = tempfile::tempdir().unwrap();
        for lang in Lang::ALL {
            let create = || Project::create(parent.path(), lang.code(), Template::Sample, WritingMode::Horizontal, lang);
            let root = create().unwrap();
            let p = Project::open(&root.join(MANIFEST), false, lang).unwrap();
            assert!(p.repairs().is_empty());
            assert_eq!(p.manifest().default_mode, WritingMode::Horizontal);
            let docs: Vec<_> = p.manuscript_documents().into_iter().filter(|id| p.item(id).unwrap().kind == ItemKind::Text).collect();
            assert_eq!(docs.len(), 3);
            for id in &docs {
                let it = p.item(id).unwrap();
                assert!(it.status.is_some() && it.label.is_some() && it.target.is_some());
                assert!(!p.plain_file(id, TextKind::Synopsis).read().unwrap().is_empty());
                assert!(!p.body_file(id).read().unwrap().doc.para(0).text.is_empty());
            }
            let first = &docs[0];
            assert_eq!(p.item(first).unwrap().title, lang.t("sample.ticket"));
            let text = notation::write_document(&p.body_file(first).read().unwrap().doc);
            assert!(text.contains("《しおまち》") && text.contains("《《明日》》"));
            let note = &p.children(&p.manifest().research)[0];
            assert_eq!(p.item(note).unwrap().title, lang.t("sample.timetable"));
            assert!(!docs.contains(note));
            let index = NameIndex::build(&p);
            let names: Vec<&str> = index.names().iter().map(|n| n.text.as_str()).collect();
            assert_eq!(names, ["澪", "駅長", "祖父", "おじいちゃん", "潮待"]);
            for name in index.names().iter().filter(|n| n.is_title) {
                let synopsis = p.plain_file(&name.page, TextKind::Synopsis).read().unwrap();
                assert!(name.reading.is_some() && !synopsis.is_empty(), "{}", name.text);
            }
            let opening = p.body_file(first).read().unwrap().doc.para(0).text.clone();
            let found: Vec<&str> = index.find(&opening).into_iter().map(|m| &opening[m.range]).collect();
            assert_eq!(found, ["潮待", "澪"], "{opening}");
            p.save_text(first, notation::read_document("次の朝"), Vec::new());
            p.queue().flush(Duration::from_secs(5)).unwrap();
            drop(p);
            assert!(matches!(create(), Err(CreateError::NotEmpty)));
            let reopened = Project::open(&root, false, Lang::En).unwrap();
            assert_eq!(reopened.item(first).unwrap().title, lang.t("sample.ticket"));
            assert_eq!(reopened.body_file(first).read().unwrap().doc.para(0).text, "次の朝");
        }
    }
}
