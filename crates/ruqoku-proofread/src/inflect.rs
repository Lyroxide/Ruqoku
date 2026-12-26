//! Closed paradigms only for the words we explicitly list. Inferring a lemma
//! from the last kana of an arbitrary string is especially risky in fiction.

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Class {
    Plain,
    Ichidan,
    Godan,
    Adjective,
}

impl Class {
    pub fn parse(line: &str) -> (Self, Vec<&str>) {
        let mut words = line.split_whitespace();
        let class = match words.clone().next() {
            Some("v1") => Self::Ichidan,
            Some("v5") => Self::Godan,
            Some("adj") => Self::Adjective,
            _ => Self::Plain,
        };
        if class != Self::Plain {
            words.next();
        }
        (class, words.collect())
    }

    pub fn expand(self, word: &str, mut add: impl FnMut(&str)) {
        add(word);
        if self == Self::Plain || word.ends_with('イ') {
            return;
        }
        let (pos, last) = word.char_indices().next_back().unwrap();
        let stem = &word[..pos];
        let mut attach = |prefix: &str, suffixes: &[&str]| {
            for suffix in suffixes {
                add(&format!("{stem}{prefix}{suffix}"));
            }
        };
        if self == Self::Adjective {
            assert_eq!(last, 'い');
            attach(
                "",
                &[
                    "かった",
                    "く",
                    "くて",
                    "くない",
                    "くなかった",
                    "かったら",
                    "ければ",
                    "くなければ",
                    "くなって",
                    "くなる",
                ],
            );
            if let Some(root) =
                word.strip_suffix("ない").filter(|s| matches!(*s, "かもしれ" | "かも知れ" | "にちがい" | "に違い"))
            {
                // The polite forms of the two modal expressions differ.
                let forms: &[&str] = if root.starts_with("かも") {
                    &[
                        "ません",
                        "ませんでした",
                        "ず",
                        "ぬ",
                        "ん",
                        "ませぬ",
                        "ねえ",
                        "ねぇ",
                        "ねど",
                        "なかろう",
                        "なかつた",
                    ]
                } else {
                    &[
                        "ありません",
                        "ありませんでした",
                        "ありませぬ",
                        "あるまい",
                        "ございません",
                        "ございませぬ",
                        "御座いません",
                        "なかろう",
                        "なかつた",
                        "ねえ",
                        "ねぇ",
                    ]
                };
                for suffix in forms {
                    add(&format!("{root}{suffix}"));
                }
            } else {
                attach("", &["さ", "くって"]);
                if !matches!(word, "かわいい" | "可愛い") {
                    attach("", &["そう"]);
                }
            }
            return;
        }
        let (negative, polite, past, link, conditional, volitional) = match (self, last) {
            (Self::Ichidan, 'る') => ("", "", "た", "て", "れば", "よう"),
            (Self::Godan, 'う') => ("わ", "い", "った", "って", "えば", "おう"),
            (Self::Godan, 'つ') => ("た", "ち", "った", "って", "てば", "とう"),
            (Self::Godan, 'る') => ("ら", "り", "った", "って", "れば", "ろう"),
            (Self::Godan, 'く') => ("か", "き", "いた", "いて", "けば", "こう"),
            (Self::Godan, 'ぐ') => ("が", "ぎ", "いだ", "いで", "げば", "ごう"),
            (Self::Godan, 'す') => ("さ", "し", "した", "して", "せば", "そう"),
            (Self::Godan, 'ぶ') => ("ば", "び", "んだ", "んで", "べば", "ぼう"),
            (Self::Godan, 'む') => ("ま", "み", "んだ", "んで", "めば", "もう"),
            (Self::Godan, 'ぬ') => ("な", "に", "んだ", "んで", "ねば", "のう"),
            _ => panic!("Invalid inflection class for {word}"),
        };
        attach(negative, &["ない", "なかった", "なく", "なくて", "なければ", "ず", "ぬ"]);
        let passive = if self == Self::Ichidan { "られ".to_owned() } else { format!("{negative}れ") };
        attach(&passive, &["る", "ない", "た", "て", "ている", "なかった", "ます", "ました"]);
        attach(polite, &["ます", "ました", "ません", "ませんでした", "たい", "たかった"]);
        attach("", &[conditional, volitional]);
        match word {
            "指さす" | "指差す" | "ゆびさす" => attach(polite, &["ながら"]),
            "おぼえる" | "覚える" | "憶える" => attach(
                link,
                &[
                    "居る",
                    "居た",
                    "居ない",
                    "居なかった",
                    "居ます",
                    "居ました",
                    "いらっしゃる",
                    "いらっしゃった",
                    "いらっしゃいます",
                    "いらっしゃいました",
                    "いらっしゃいません",
                    "おられる",
                    "おられた",
                    "おられます",
                    "おられました",
                ],
            ),
            "言う" | "云う" | "いう" => {
                attach("う", &["て", "てた", "てます", "てました", "た", "たり", "たら"]);
            }
            "できる" | "出来る" => attach(
                "",
                &[
                    "ん",
                    "まい",
                    "べき",
                    "ましょう",
                    "ませぬ",
                    "そう",
                    "ねえ",
                    "ねぇ",
                    "なくって",
                    "っこない",
                    "っこねえ",
                ],
            ),
            "わかる" | "分かる" | "判る" | "解る" | "分る" => {
                attach("ら", &["ん", "ねえ", "ねぇ"]);
                attach("り", &["ゃ", "ませぬ", "ましょう"]);
                if word == "分る" {
                    attach("", &["り"]);
                }
            }
            _ => (),
        }
        attach(past, &["", "ら", "り"]);
        attach(
            link,
            &[
                "",
                "いる",
                "いた",
                "いない",
                "いなかった",
                "います",
                "いました",
                "いません",
                "いませんでした",
                "いて",
                "ます",
                "ました",
                "ません",
                "ませんでした",
                "る",
                "た",
                "ない",
                "なかった",
            ],
        );
    }
}
