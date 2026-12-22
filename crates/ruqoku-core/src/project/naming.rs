//! Names shared by project creation, the tree and conversion of older projects.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use icu_normalizer::ComposingNormalizer;

use super::ItemKind;
use crate::{timestamp, util};

// Leave room for duplicate numbers, recovery extensions and atomic write names.
const MAX_STEM: usize = 160;

pub(super) fn stem(title: &str, fallback: &str) -> String {
    let title = title.trim();
    let title = if title.trim_matches(['.', ' ']).is_empty() { fallback } else { title };
    let title = ComposingNormalizer::new_nfc().normalize(title);
    let mut name = util::sanitize_folder_name(&title[..title.floor_char_boundary(MAX_STEM)]);
    if name.starts_with('.') || legacy_millis(&name).is_some() {
        name.insert(0, '_');
    }
    name
}

pub(super) fn item_stem(kind: ItemKind, title: &str) -> String {
    let fallback = match kind {
        ItemKind::Folder | ItemKind::Root => "Folder",
        ItemKind::Text => "Document",
        ItemKind::Image => "Image",
        ItemKind::Webpage => "Web page",
        ItemKind::Pdf => "PDF",
    };
    stem(title, fallback)
}

pub(super) fn project_id(title: &str) -> String {
    format!("{} - {}", stem(title, "Project"), timestamp::file_stamp())
}

/// A title from a name on disk: `か` and its combining mark, as archives made
/// on a Mac and some network drives write it, become `が`. A name with nothing
/// to join is kept as it is, since normalizing would also swap some kanji, such
/// as U+FA19, for their common forms.
pub(super) fn title(name: &str) -> String {
    let joined = ComposingNormalizer::new_nfc().normalize(name);
    if joined.chars().count() < name.chars().count() { joined.into_owned() } else { name.to_owned() }
}

pub(super) fn same_spelling(a: &str, b: &str) -> bool {
    let nfc = ComposingNormalizer::new_nfc();
    nfc.normalize(a) == nfc.normalize(b)
}

pub(super) fn folded(name: &str) -> String {
    ComposingNormalizer::new_nfc().normalize(&name.to_uppercase()).into_owned()
}

pub(super) fn portable(name: &str) -> bool {
    !name.starts_with('.') && name.len() <= 255 && util::sanitize_folder_name(name) == name
}

#[derive(Default)]
pub(super) struct Names(HashSet<String>);

impl Names {
    pub(super) fn reserve(&mut self, name: &str) -> bool {
        self.0.insert(folded(name))
    }

    pub(super) fn take_key(&mut self, base: &str) -> String {
        if self.reserve(base) {
            return base.to_owned();
        }
        (2..).map(|n| format!("{base}-{n}")).find(|name| self.reserve(name)).unwrap()
    }

    pub(super) fn file(&mut self, base: &str, ext: &str, occupied: impl Fn(&str) -> bool) -> String {
        for n in 1usize.. {
            let name = if n == 1 { format!("{base}{ext}") } else { format!("{base} ({n}){ext}") };
            if self.0.insert(folded(&name)) && !occupied(&name) {
                return name;
            }
        }
        unreachable!("ran out of file names")
    }
}

/// Check the entry itself: a dangling link and an empty folder are both taken.
pub(super) fn occupied(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

pub(super) fn key<'a>(prefix: &str, name: &str, used: impl IntoIterator<Item = &'a str>) -> String {
    let mut names = Names::default();
    for id in used {
        names.reserve(id);
    }
    names.take_key(&format!("{prefix}-{}", stem(name, "untitled")))
}

/// Version 1 generated 26 Crockford base32 characters. Read the 48-bit
/// timestamp only after checking the whole name, including the padding bits.
pub(super) fn legacy_millis(s: &str) -> Option<i64> {
    const DIGITS: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    if s.len() != 26 || s.as_bytes()[0] > b'7' {
        return None;
    }
    let mut millis = 0;
    for (i, byte) in s.bytes().enumerate() {
        let digit = DIGITS.iter().position(|&d| d == byte.to_ascii_uppercase())?;
        if i < 10 {
            millis = millis * 32 + digit as i64;
        }
    }
    Some(millis)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readable_portable_names() {
        let mut names = Names::default();
        for (title, expected) in [
            (" 第一話 ", "第一話"),
            ("第一話", "第一話 (2)"),
            ("a/b:c?", "a_b_c_"),
            ("A_B_C_", "A_B_C_ (2)"),
            ("...", "Document"),
            ("", "Document (2)"),
            (".hidden", "_.hidden"),
            ("NUL.txt", "_NUL.txt"),
            ("が", "が"),
            ("か\u{3099}", "が (2)"),
        ] {
            assert_eq!(names.file(&item_stem(ItemKind::Text, title), "", |_| false), expected);
        }
        let long = names.file(&item_stem(ItemKind::Folder, &"章".repeat(1000)), "", |_| false);
        assert!(long.as_str().len() <= MAX_STEM);
        assert!(long.as_str().ends_with('章'));
    }

    #[test]
    fn titles_join_marks_and_keep_variant_kanji() {
        assert_eq!(title("か\u{3099}くや"), "がくや");
        for kept in ["がくや", "\u{FA19}社", "第一話"] {
            assert_eq!(title(kept), kept);
        }
        assert!(same_spelling("か\u{3099}", "が") && !same_spelling("か", "が"));
    }

    #[test]
    fn only_legacy_keys_have_creation_times() {
        assert_eq!(legacy_millis("00000000010000000000000000"), Some(1));
        assert_eq!(legacy_millis("000000000a0000000000000000"), Some(10));
        for other in ["First draft", "80000000000000000000000000", "0000000001000000000000000I"] {
            assert_eq!(legacy_millis(other), None);
        }
    }
}
