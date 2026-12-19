/// The text of an exported heading, independent of where it is inserted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Heading {
    #[default]
    Original,
    EpisodeKanji,
    EpisodeArabic,
    ChapterKanji,
    ChapterArabic,
}

impl Heading {
    pub const ALL: [Self; 5] =
        [Self::Original, Self::EpisodeKanji, Self::EpisodeArabic, Self::ChapterKanji, Self::ChapterArabic];

    pub fn key(self) -> &'static str {
        match self {
            Self::Original => "export.heading.original",
            Self::EpisodeKanji => "export.heading.episode_kanji",
            Self::EpisodeArabic => "export.heading.episode_arabic",
            Self::ChapterKanji => "export.heading.chapter_kanji",
            Self::ChapterArabic => "export.heading.chapter_arabic",
        }
    }

    /// `n` is one-based, in the order headings reach the reader.
    pub fn title(self, original: &str, n: usize) -> String {
        match self {
            Self::Original => original.to_owned(),
            Self::EpisodeKanji => format!("第{}話", kanji(n)),
            Self::EpisodeArabic => format!("第{n}話"),
            Self::ChapterKanji => format!("第{}章", kanji(n)),
            Self::ChapterArabic => format!("第{n}章"),
        }
    }
}

fn kanji(n: usize) -> String {
    const DIGITS: [char; 10] = ['〇', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
    let mut text = String::new();
    // Each group of four digits has its own tens, hundreds and thousands.
    for (i, unit) in ["", "万", "億", "兆", "京"].into_iter().enumerate().rev() {
        let group = (n as u64 / 10_000u64.pow(i as u32) % 10_000) as usize;
        if group == 0 {
            continue;
        }
        for (place, suffix) in [(1000, "千"), (100, "百"), (10, "十"), (1, "")] {
            let digit = group / place % 10;
            if digit != 0 {
                if digit != 1 || place == 1 {
                    text.push(DIGITS[digit]);
                }
                text.push_str(suffix);
            }
        }
        text.push_str(unit);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_replace_working_titles_only_when_numbered() {
        assert_eq!(
            Heading::ALL.map(|h| h.title("駅での再会", 12)),
            ["駅での再会", "第十二話", "第12話", "第十二章", "第12章"]
        );
    }

    #[test]
    fn kanji_use_place_values_and_skip_empty_groups() {
        for (n, expected) in [
            (1, "一"),
            (10, "十"),
            (11, "十一"),
            (20, "二十"),
            (100, "百"),
            (105, "百五"),
            (1010, "千十"),
            (9876, "九千八百七十六"),
            (10_000, "一万"),
            (100_000_003, "一億三"),
        ] {
            assert_eq!(kanji(n), expected);
        }
    }
}
