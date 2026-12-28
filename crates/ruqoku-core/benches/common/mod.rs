use std::time::Duration;

use ruqoku_core::doc::Document;
use ruqoku_core::notation;
use ruqoku_core::project::{Alias, ItemKind, MetaChange, PageNames, Place, Project};

mod timing;
pub use timing::times;

pub const NAME_PAGES: usize = 300;
pub const DOC_CHARS: usize = 100_000;

const SURNAMES: &[(&str, &str)] = &[
    ("蒼井", "あおい"),
    ("高橋", "たかはし"),
    ("佐藤", "さとう"),
    ("鈴木", "すずき"),
    ("田中", "たなか"),
    ("渡辺", "わたなべ"),
    ("伊藤", "いとう"),
    ("山本", "やまもと"),
    ("中村", "なかむら"),
    ("小林", "こばやし"),
    ("加藤", "かとう"),
    ("吉田", "よしだ"),
    ("山田", "やまだ"),
    ("佐々木", "ささき"),
    ("山口", "やまぐち"),
    ("松本", "まつもと"),
    ("井上", "いのうえ"),
    ("木村", "きむら"),
    ("林", "はやし"),
    ("斎藤", "さいとう"),
    ("清水", "しみず"),
    ("山崎", "やまざき"),
    ("森", "もり"),
    ("池田", "いけだ"),
    ("橋本", "はしもと"),
    ("阿部", "あべ"),
    ("石川", "いしかわ"),
    ("山下", "やました"),
    ("中島", "なかじま"),
    ("石井", "いしい"),
    ("小川", "おがわ"),
    ("前田", "まえだ"),
    ("岡田", "おかだ"),
    ("長谷川", "はせがわ"),
    ("藤田", "ふじた"),
    ("後藤", "ごとう"),
    ("近藤", "こんどう"),
    ("村上", "むらかみ"),
    ("遠藤", "えんどう"),
    ("青木", "あおき"),
    ("坂本", "さかもと"),
    ("斉藤", "さいとう"),
    ("福田", "ふくだ"),
    ("太田", "おおた"),
    ("西村", "にしむら"),
    ("藤井", "ふじい"),
    ("金子", "かねこ"),
    ("岡本", "おかもと"),
    ("藤原", "ふじわら"),
    ("三浦", "みうら"),
];

const GIVEN: &[(&str, &str)] = &[
    ("空", "そら"),
    ("澪", "みお"),
    ("静", "しずか"),
    ("黒", "くろ"),
    ("清", "きよし"),
    ("蓮", "れん"),
    ("葵", "あおい"),
    ("陽翔", "はると"),
    ("凛", "りん"),
    ("結衣", "ゆい"),
    ("太郎", "たろう"),
    ("花子", "はなこ"),
    ("健太", "けんた"),
    ("美咲", "みさき"),
    ("大輔", "だいすけ"),
    ("彩乃", "あやの"),
    ("翔太", "しょうた"),
    ("千尋", "ちひろ"),
    ("直樹", "なおき"),
    ("真由", "まゆ"),
    ("悠真", "ゆうま"),
    ("さくら", "さくら"),
    ("晃一", "こういち"),
    ("理沙", "りさ"),
    ("拓海", "たくみ"),
    ("美緒", "みお"),
    ("慶太", "けいた"),
    ("春香", "はるか"),
    ("涼介", "りょうすけ"),
    ("夏海", "なつみ"),
    ("メロス", "めろす"),
    ("アリス", "ありす"),
    ("ルカ", "るか"),
    ("レオ", "れお"),
    ("ミオ", "みお"),
    ("ノア", "のあ"),
    ("エマ", "えま"),
    ("カイ", "かい"),
    ("リナ", "りな"),
    ("ソラ", "そら"),
];

const SHORT_NAMES: &[(&str, &str)] = &[
    ("空", "そら"),
    ("澪", "みお"),
    ("静", "しずか"),
    ("黒", "くろ"),
    ("清", "きよし"),
    ("蓮", "れん"),
    ("葵", "あおい"),
    ("凛", "りん"),
    ("Ｋ", "けい"),
    ("Ｍ", "えむ"),
    ("茜", "あかね"),
    ("楓", "かえで"),
    ("翠", "みどり"),
    ("暁", "あかつき"),
    ("雫", "しずく"),
];

const TITLES: &[(&str, &str)] = &[
    ("駅長", "えきちょう"),
    ("先生", "せんせい"),
    ("番頭", "ばんとう"),
    ("船長", "せんちょう"),
    ("博士", "はかせ"),
    ("師匠", "ししょう"),
    ("隊長", "たいちょう"),
    ("書生", "しょせい"),
    ("管理人", "かんりにん"),
    ("語り部", "かたりべ"),
];

const TEMPLATES: &[&str] = &[
    "　{a}は改札の向こうで{b}の背中を見送り、青い空の下へ歩き出した。",
    "「{a}さん、もうすぐ列車が来ますよ」と{b}は静かに声をかけた。",
    "　黒い外套を羽織った{a}は、空気の冷たい待合室で切符を握りしめていた。",
    "　{a}と{b}は駅前の坂道を登り、潮の匂いが満ちる港の灯りを眺めた。",
    "　清らかな風が吹き抜け、{a}は手帳を開いて{b}の言葉を書き留めた。",
    "　窓の外では雨が降り続き、{a}は机の上の古い写真をそっと伏せた。",
    "「本当に{a}がここへ戻るのか」と{b}は低く呟き、時計の針を見上げた。",
    "　石畳の路地を抜けると、{a}の前に見慣れた看板と温かい明かりが現れた。",
];

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % n
    }
}

pub fn add_cast(p: &mut Project, include_ruby: impl Fn(usize) -> bool) -> Vec<String> {
    let research = p.manifest().research.clone();
    let cast = p.create_item(ItemKind::Folder, "登場人物", Place::LastIn(research)).unwrap();
    p.set_meta(std::slice::from_ref(&cast), MetaChange::RecogniseNames(true)).unwrap();

    let mut cast_names = Vec::new();
    for i in 0..NAME_PAGES {
        let (s, sr) = SURNAMES[i % SURNAMES.len()];
        let (g, gr) = GIVEN[(i / SURNAMES.len() * 7 + i) % GIVEN.len()];
        let title = if i < SHORT_NAMES.len() { SHORT_NAMES[i].0.to_string() } else { format!("{s}{g}") };
        let reading = if i < SHORT_NAMES.len() { SHORT_NAMES[i].1.to_string() } else { format!("{sr}{gr}") };
        let mut aliases = Vec::new();
        let ruby = include_ruby(i);
        if i < SHORT_NAMES.len() {
            let full = format!("{s}{}", SHORT_NAMES[i].0);
            let full_r = format!("{sr}{}", SHORT_NAMES[i].1);
            aliases.push(Alias { text: full.clone(), reading: Some(full_r), ruby });
            cast_names.push(full);
        } else if i % 3 == 0 {
            let (t, tr) = TITLES[i % TITLES.len()];
            let nick = format!("{s}{t}");
            aliases.push(Alias { text: nick.clone(), reading: Some(format!("{sr}{tr}")), ruby });
            cast_names.push(nick);
        } else if i % 3 == 1 {
            aliases.push(Alias { text: s.to_string(), reading: Some(sr.to_string()), ruby });
            cast_names.push(s.to_string());
        } else {
            let alt = format!("{g}{}", (i % 9) + 1);
            aliases.push(Alias { text: alt.clone(), reading: None, ruby: false });
            cast_names.push(alt);
        }
        cast_names.push(title.clone());
        let id = p.create_item(ItemKind::Text, &title, Place::LastIn(cast.clone())).unwrap();
        let names = PageNames { reading: Some(reading), ruby, aliases, ..PageNames::default() };
        p.set_meta(std::slice::from_ref(&id), MetaChange::Names(names)).unwrap();
    }
    p.queue().flush(Duration::from_secs(60)).unwrap();
    cast_names
}

pub fn build_prose(cast_names: &[String], target_chars: usize) -> Document {
    let mut rng = Rng(0x5eed_cafe_1234);
    let mut paras = Vec::new();
    let mut chars = 0;
    while chars < target_chars {
        let tmpl = TEMPLATES[rng.below(TEMPLATES.len())];
        let a = &cast_names[rng.below(cast_names.len())];
        let b = &cast_names[rng.below(cast_names.len())];
        let line = tmpl.replace("{a}", a).replace("{b}", b);
        chars += line.chars().count();
        paras.push(line);
    }
    notation::read_document(&paras.join("\n"))
}

pub fn quantiles(samples: &[Duration]) -> [Duration; 4] {
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    [0.0, 0.5, 0.95, 1.0].map(|q| sorted[((sorted.len() - 1) as f64 * q).round() as usize])
}

pub fn report(label: &str, samples: &[Duration], detail: &str) {
    let [min, p50, p95, max] = quantiles(samples).map(|d| format!("{:>8.3} ms", d.as_secs_f64() * 1000.0));
    println!("{label:<46} min={min}  p50={p50}  p95={p95}  max={max}  {detail}");
}
