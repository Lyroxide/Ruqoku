#![allow(clippy::print_stdout, reason = "a benchmark reports its timings")]

use std::hint::black_box;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use ruqoku_core::doc::Document;
use ruqoku_core::i18n::Lang;
use ruqoku_core::names::NameIndex;
use ruqoku_core::notation;
use ruqoku_core::project::{Alias, ItemKind, MetaChange, PageNames, Place, Project, Template, WritingMode};

const NAME_PAGES: usize = 300;
const MANUSCRIPT_ITEMS: usize = 500;
const DOC_CHARS: usize = 100_000;

const SURNAMES: &[(&str, &str)] = &[
    ("蒼井", "あおい"), ("高橋", "たかはし"), ("佐藤", "さとう"), ("鈴木", "すずき"), ("田中", "たなか"),
    ("渡辺", "わたなべ"), ("伊藤", "いとう"), ("山本", "やまもと"), ("中村", "なかむら"), ("小林", "こばやし"),
    ("加藤", "かとう"), ("吉田", "よしだ"), ("山田", "やまだ"), ("佐々木", "ささき"), ("山口", "やまぐち"),
    ("松本", "まつもと"), ("井上", "いのうえ"), ("木村", "きむら"), ("林", "はやし"), ("斎藤", "さいとう"),
    ("清水", "しみず"), ("山崎", "やまざき"), ("森", "もり"), ("池田", "いけだ"), ("橋本", "はしもと"),
    ("阿部", "あべ"), ("石川", "いしかわ"), ("山下", "やました"), ("中島", "なかじま"), ("石井", "いしい"),
    ("小川", "おがわ"), ("前田", "まえだ"), ("岡田", "おかだ"), ("長谷川", "はせがわ"), ("藤田", "ふじた"),
    ("後藤", "ごとう"), ("近藤", "こんどう"), ("村上", "むらかみ"), ("遠藤", "えんどう"), ("青木", "あおき"),
    ("坂本", "さかもと"), ("斉藤", "さいとう"), ("福田", "ふくだ"), ("太田", "おおた"), ("西村", "にしむら"),
    ("藤井", "ふじい"), ("金子", "かねこ"), ("岡本", "おかもと"), ("藤原", "ふじわら"), ("三浦", "みうら"),
];

const GIVEN: &[(&str, &str)] = &[
    ("空", "そら"), ("澪", "みお"), ("静", "しずか"), ("黒", "くろ"), ("清", "きよし"),
    ("蓮", "れん"), ("葵", "あおい"), ("陽翔", "はると"), ("凛", "りん"), ("結衣", "ゆい"),
    ("太郎", "たろう"), ("花子", "はなこ"), ("健太", "けんた"), ("美咲", "みさき"), ("大輔", "だいすけ"),
    ("彩乃", "あやの"), ("翔太", "しょうた"), ("千尋", "ちひろ"), ("直樹", "なおき"), ("真由", "まゆ"),
    ("悠真", "ゆうま"), ("さくら", "さくら"), ("晃一", "こういち"), ("理沙", "りさ"), ("拓海", "たくみ"),
    ("美緒", "みお"), ("慶太", "けいた"), ("春香", "はるか"), ("涼介", "りょうすけ"), ("夏海", "なつみ"),
    ("メロス", "めろす"), ("アリス", "ありす"), ("ルカ", "るか"), ("レオ", "れお"), ("ミオ", "みお"),
    ("ノア", "のあ"), ("エマ", "えま"), ("カイ", "かい"), ("リナ", "りな"), ("ソラ", "そら"),
];

const SHORT_NAMES: &[(&str, &str)] = &[
    ("空", "そら"), ("澪", "みお"), ("静", "しずか"), ("黒", "くろ"), ("清", "きよし"),
    ("蓮", "れん"), ("葵", "あおい"), ("凛", "りん"), ("Ｋ", "けい"), ("Ｍ", "えむ"),
    ("茜", "あかね"), ("楓", "かえで"), ("翠", "みどり"), ("暁", "あかつき"), ("雫", "しずく"),
];

const TITLES: &[(&str, &str)] = &[
    ("駅長", "えきちょう"), ("先生", "せんせい"), ("番頭", "ばんとう"), ("船長", "せんちょう"),
    ("博士", "はかせ"), ("師匠", "ししょう"), ("隊長", "たいちょう"), ("書生", "しょせい"),
    ("管理人", "かんりにん"), ("語り部", "かたりべ"),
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

fn build_project(dir: &std::path::Path) -> (Project, Vec<String>) {
    let root = Project::create(dir, "cast", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
    let mut p = Project::open_unlocked(&root, Lang::Ja).unwrap();
    let ms = p.manifest().manuscript.clone();
    let mut chapter = ms.clone();
    for i in 0..MANUSCRIPT_ITEMS {
        if i % 25 == 0 {
            let name = format!("第{}部", i / 25 + 1);
            chapter = p.create_item(ItemKind::Folder, &name, Place::LastIn(ms.clone())).unwrap();
        }
        p.create_item(ItemKind::Text, &format!("第{}話", i + 1), Place::LastIn(chapter.clone())).unwrap();
    }

    let research = p.manifest().research.clone();
    let cast = p.create_item(ItemKind::Folder, "登場人物", Place::LastIn(research)).unwrap();
    p.set_meta(std::slice::from_ref(&cast), MetaChange::RecogniseNames(true)).unwrap();

    let mut cast_names = Vec::new();
    for i in 0..NAME_PAGES {
        let (s, sr) = SURNAMES[i % SURNAMES.len()];
        let (g, gr) = GIVEN[(i / SURNAMES.len() * 7 + i) % GIVEN.len()];
        let title = if i < SHORT_NAMES.len() {
            SHORT_NAMES[i].0.to_string()
        } else {
            format!("{s}{g}")
        };
        let reading = if i < SHORT_NAMES.len() {
            SHORT_NAMES[i].1.to_string()
        } else {
            format!("{sr}{gr}")
        };
        let mut aliases = Vec::new();
        if i < SHORT_NAMES.len() {
            let full = format!("{s}{}", SHORT_NAMES[i].0);
            let full_r = format!("{sr}{}", SHORT_NAMES[i].1);
            aliases.push(Alias { text: full.clone(), reading: Some(full_r), ruby: false });
            cast_names.push(full);
        } else if i % 3 == 0 {
            let (t, tr) = TITLES[i % TITLES.len()];
            let nick = format!("{s}{t}");
            aliases.push(Alias { text: nick.clone(), reading: Some(format!("{sr}{tr}")), ruby: false });
            cast_names.push(nick);
        } else if i % 3 == 1 {
            aliases.push(Alias { text: s.to_string(), reading: Some(sr.to_string()), ruby: false });
            cast_names.push(s.to_string());
        } else {
            let alt = format!("{g}{}", (i % 9) + 1);
            aliases.push(Alias { text: alt.clone(), reading: None, ruby: false });
            cast_names.push(alt);
        }
        cast_names.push(title.clone());
        let id = p.create_item(ItemKind::Text, &title, Place::LastIn(cast.clone())).unwrap();
        let names = PageNames { reading: Some(reading), aliases, ..PageNames::default() };
        p.set_meta(std::slice::from_ref(&id), MetaChange::Names(names)).unwrap();
    }
    p.queue().flush(Duration::from_secs(60)).unwrap();
    (p, cast_names)
}

fn build_prose(cast_names: &[String], target_chars: usize) -> Document {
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

fn quantile(samples: &[Duration], q: f64) -> Duration {
    let mut s = samples.to_vec();
    s.sort();
    s[((s.len() - 1) as f64 * q).round() as usize]
}

fn report(label: &str, samples: &[Duration], detail: &str) {
    let ms = |d: Duration| format!("{:>8.3} ms", d.as_secs_f64() * 1000.0);
    println!(
        "{:<44} min={}  p50={}  p95={}  max={}  {}",
        label,
        ms(quantile(samples, 0.0)),
        ms(quantile(samples, 0.5)),
        ms(quantile(samples, 0.95)),
        ms(quantile(samples, 1.0)),
        detail,
    );
}

fn main() -> ExitCode {
    let dir = tempfile::TempDir::new().unwrap();
    let (project, cast_names) = build_project(dir.path());
    let doc = build_prose(&cast_names, DOC_CHARS);
    let doc_chars: usize = doc.paragraphs().iter().map(|p| p.text.chars().count()).sum();
    let index = NameIndex::build(&project);
    println!(
        "=== ruqoku-core names benchmark ({NAME_PAGES} name pages, {} names, {} manuscript items, {} paras, {} chars) ===",
        index.names().len(),
        MANUSCRIPT_ITEMS,
        doc.len(),
        doc_chars,
    );

    index_build(&project);
    unchanged_rebuild(&index, &project);
    find_in_document(&index, &doc);
    find_in_viewport(&index, &doc);
    let long_para: String = doc.paragraphs().iter().take(1000).map(|p| p.text.as_str()).collect();
    find_in_long_paragraph(&index, &long_para);
    find_with_no_matches(&index, doc.len());
    word_boundaries_in_document(&doc);
    word_boundaries_in_long_paragraph(&long_para);
    lookup_by_reading(&index);

    ExitCode::SUCCESS
}

fn index_build(project: &Project) {
    black_box(NameIndex::build(project));
    let build_samples: Vec<_> = (0..25)
        .map(|_| {
            let t = Instant::now();
            let idx = NameIndex::build(project);
            let dt = t.elapsed();
            black_box(idx.stamp());
            dt
        })
        .collect();
    report("NameIndex::build (300 pages, ~600 names)", &build_samples, "");
}

fn unchanged_rebuild(index: &NameIndex, project: &Project) {
    let unchanged_samples: Vec<_> = (0..50)
        .map(|_| {
            let t = Instant::now();
            let r = index.rebuild_if_changed(project);
            let dt = t.elapsed();
            assert!(r.is_none());
            dt
        })
        .collect();
    report("NameIndex::rebuild_if_changed (unchanged)", &unchanged_samples, "");
}

fn find_in_document(index: &NameIndex, doc: &Document) {
    let mut hits = 0usize;
    for p in doc.paragraphs() {
        hits += index.find(&p.text).len();
    }
    black_box(hits);
    let find_doc_samples: Vec<_> = (0..25)
        .map(|_| {
            let t = Instant::now();
            let mut n = 0usize;
            for p in doc.paragraphs() {
                n += index.find(&p.text).len();
            }
            let dt = t.elapsed();
            black_box(n);
            dt
        })
        .collect();
    let per_para_us = quantile(&find_doc_samples, 0.5).as_secs_f64() * 1e6 / doc.len() as f64;
    report(
        "NameIndex::find (100k chars, all paras)",
        &find_doc_samples,
        &format!("({hits} hits, {per_para_us:.2} us/para)"),
    );
}

fn find_in_viewport(index: &NameIndex, doc: &Document) {
    let screen = &doc.paragraphs()[..30.min(doc.len())];
    let screen_samples: Vec<_> = (0..200)
        .map(|_| {
            let t = Instant::now();
            let mut n = 0usize;
            for p in screen {
                n += index.find(&p.text).len();
            }
            let dt = t.elapsed();
            black_box(n);
            dt
        })
        .collect();
    report("NameIndex::find (30-para viewport)", &screen_samples, "");
}

fn find_in_long_paragraph(index: &NameIndex, long_para: &str) {
    let long_hits = index.find(long_para).len();
    let long_samples: Vec<_> = (0..15)
        .map(|_| {
            let t = Instant::now();
            let n = index.find(long_para).len();
            let dt = t.elapsed();
            black_box(n);
            dt
        })
        .collect();
    report(
        &format!("NameIndex::find (1 para, {} chars)", long_para.chars().count()),
        &long_samples,
        &format!("({long_hits} hits)"),
    );
}

fn find_with_no_matches(index: &NameIndex, paras: usize) {
    let plain_paras: Vec<String> =
        (0..paras).map(|_| "　雨上がりの石畳を歩きながら、遠い鐘の音に耳を澄ませていた。".to_string()).collect();
    let no_hit_samples: Vec<_> = (0..25)
        .map(|_| {
            let t = Instant::now();
            let mut n = 0usize;
            for p in &plain_paras {
                n += index.find(p).len();
            }
            let dt = t.elapsed();
            black_box(n);
            dt
        })
        .collect();
    report("NameIndex::find (100k chars, 0 matches)", &no_hit_samples, "");
}

fn word_boundaries_in_document(doc: &Document) {
    let wb_samples: Vec<_> = (0..10)
        .map(|_| {
            let t = Instant::now();
            let mut n = 0usize;
            for p in doc.paragraphs() {
                n += ruqoku_core::text::word_boundaries(&p.text).len();
            }
            let dt = t.elapsed();
            black_box(n);
            dt
        })
        .collect();
    report("text::word_boundaries (100k chars, all)", &wb_samples, "");
}

fn word_boundaries_in_long_paragraph(long_para: &str) {
    let wb_long_samples: Vec<_> = (0..10)
        .map(|_| {
            let t = Instant::now();
            let n = ruqoku_core::text::word_boundaries(long_para).len();
            let dt = t.elapsed();
            black_box(n);
            dt
        })
        .collect();
    report("text::word_boundaries (1 para, 35k)", &wb_long_samples, "");
}

fn lookup_by_reading(index: &NameIndex) {
    let prefixes = ["あ", "さ", "たか", "そら", "みお", "えき", "めろ", "ん"];
    let reading_samples: Vec<_> = (0..200)
        .map(|_| {
            let t = Instant::now();
            let mut n = 0usize;
            for q in prefixes {
                n += index.by_reading(q).count();
            }
            let dt = t.elapsed();
            black_box(n);
            dt
        })
        .collect();
    report("NameIndex::by_reading (8 queries)", &reading_samples, "");
}
