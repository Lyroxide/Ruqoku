//! Item icons made of one character. A stamp is stored where an icon's name
//! is, as the character itself. No drawn icon has a name that short, so an
//! app that knows only the drawn ones shows the item's usual icon and keeps
//! the character in the file.

use super::Item;

/// Stands for a folder whose name has no letter to stamp.
const NAMELESS: char = '？';

impl Item {
    /// The character on the item's stamp, when its icon is one.
    pub fn stamp(&self) -> Option<char> {
        stamp_of(self.icon.as_deref()?)
    }
}

/// The character `icon` is a stamp of, or `None` for the name of a drawn icon.
pub fn stamp_of(icon: &str) -> Option<char> {
    let mut chars = icon.chars();
    let c = chars.next()?;
    (chars.next().is_none() && printable(c)).then_some(c)
}

/// The character typed last in `text`, for a field that makes a stamp of it.
pub fn typed_stamp(text: &str) -> Option<char> {
    text.trim().chars().rfind(|c| printable(*c))
}

/// The characters of `title` a stamp can be made of, each once and at most
/// `most` of them.
pub fn stamp_letters(title: &str, most: usize) -> Vec<char> {
    let mut letters = Vec::new();
    for c in title.chars().filter(|c| c.is_alphanumeric()) {
        if letters.len() == most {
            break;
        }
        if !letters.contains(&c) {
            letters.push(c);
        }
    }
    letters
}

/// A stamp for each of `titles`, in order: the first character of the title
/// that isn't in `taken` and that no title before it was given. A title with
/// nothing left takes its first character all the same.
pub fn stamps<'a>(titles: impl IntoIterator<Item = &'a str>, taken: impl IntoIterator<Item = char>) -> Vec<char> {
    let mut taken: Vec<char> = taken.into_iter().collect();
    let stamp = |title: &str| {
        let letters = stamp_letters(title, usize::MAX);
        let free = letters.iter().find(|c| !taken.contains(c)).or(letters.first()).copied().unwrap_or(NAMELESS);
        taken.push(free);
        free
    };
    titles.into_iter().map(stamp).collect()
}

/// Not a space, a control character, or a mark that only shows on the
/// character before it.
fn printable(c: char) -> bool {
    !c.is_whitespace()
        && !c.is_control()
        && !matches!(c, '\u{200B}'..='\u{200F}' | '\u{3099}' | '\u{309A}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}')
        && !matches!(c, '\u{0300}'..='\u{036F}' | '\u{E0100}'..='\u{E01EF}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stamp_is_one_character_and_a_drawn_icon_has_a_name() {
        assert_eq!(stamp_of("春"), Some('春'));
        assert_eq!(stamp_of("A"), Some('A'));
        for name in ["", "crown", "春夏", " ", "　", "\u{3099}"] {
            assert_eq!(stamp_of(name), None, "{name:?}");
        }
    }

    #[test]
    fn a_typed_stamp_is_the_last_character_typed() {
        assert_eq!(typed_stamp("春"), Some('春'));
        assert_eq!(typed_stamp("春夏 "), Some('夏'));
        assert_eq!(typed_stamp("葛\u{E0100}"), Some('葛'));
        assert_eq!(typed_stamp("　"), None);
    }

    #[test]
    fn the_letters_of_a_title_leave_out_marks_and_repeats() {
        assert_eq!(stamp_letters("「人物・人物表」2", 7), ['人', '物', '表', '2']);
        assert_eq!(stamp_letters("没にした場面", 3), ['没', 'に', 'し']);
        assert!(stamp_letters("――", 7).is_empty());
    }

    #[test]
    fn folders_that_begin_alike_get_different_stamps() {
        assert_eq!(stamps(["世界観", "世界", "地図", "世"], []), ['世', '界', '地', '世']);
        assert_eq!(stamps(["地図", "……"], ['地']), ['図', '？']);
    }
}
