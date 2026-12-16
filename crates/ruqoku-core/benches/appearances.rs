#![allow(clippy::print_stdout, reason = "a benchmark reports its timings")]

use std::collections::HashMap;
use std::hint::black_box;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use ruqoku_core::appearances::Cast;
use ruqoku_core::comments::{Comment, Kind, Target};
use ruqoku_core::doc::{Document, Pos};
use ruqoku_core::i18n::Lang;
use ruqoku_core::links::Notes;
use ruqoku_core::name_ruby::{self, RubyPlace};
use ruqoku_core::names::{NameIndex, RubyRule};
use ruqoku_core::notation;
use ruqoku_core::project::{Alias, ItemId, ItemKind, MetaChange, PageNames, Place, Project, Template, WritingMode};
use ruqoku_core::timestamp::Timestamp;

const NAME_PAGES: usize = 300;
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

fn build_project(dir: &std::path::Path) -> (Project, ItemId, Vec<String>) {
    let root = Project::create(dir, "cast", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
    let mut p = Project::open_unlocked(&root, Lang::Ja).unwrap();
    let ms = p.manifest().manuscript.clone();
    let episode = p.create_item(ItemKind::Text, "長編", Place::LastIn(ms)).unwrap();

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
        let ruby = i % 2 == 0;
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
    (p, episode, cast_names)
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

fn build_3k_tree(dir: &std::path::Path) -> (Project, Vec<ItemId>, HashMap<ItemId, Vec<Comment>>) {
    let root = Project::create(dir, "tree3k", Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap();
    let mut p = Project::open_unlocked(&root, Lang::Ja).unwrap();
    let ms = p.manifest().manuscript.clone();
    let mut docs = Vec::with_capacity(3000);
    let mut folder = ms.clone();
    for i in 0..3000 {
        if i % 100 == 0 {
            folder = p.create_item(ItemKind::Folder, &format!("第{}部", i / 100 + 1), Place::LastIn(ms.clone())).unwrap();
        }
        let id = p.create_item(ItemKind::Text, &format!("第{}話", i + 1), Place::LastIn(folder.clone())).unwrap();
        docs.push(id);
    }
    p.queue().flush(Duration::from_secs(60)).unwrap();

    let sample_doc = notation::read_document("　古い鍵をポケットにしまった。\n　改札の向こうで振り返った。");
    let ts = Timestamp::parse("2026-12-15T15:00:00Z").unwrap();
    let mut notes_map: HashMap<ItemId, Vec<Comment>> = HashMap::new();
    let mut setup_ids: Vec<String> = Vec::new();
    for (i, id) in docs.iter().enumerate().take(1000) {
        let setup = Comment::with_timestamp(
            &sample_doc,
            Pos::new(0, "　".len())..Pos::new(0, "　古い鍵".len()),
            Kind::FORESHADOWING,
            format!("第{}話の伏線", i + 1),
            ts,
        );
        let target_idx = i / 2;
        let target = if target_idx < setup_ids.len() {
            Target::Note { doc: docs[target_idx].clone(), note: setup_ids[target_idx].clone() }
        } else {
            Target::Document(docs[0].clone())
        };
        setup_ids.push(setup.id.clone());
        let rev = Comment::with_timestamp(
            &sample_doc,
            Pos::new(0, 0)..Pos::new(0, "　古い鍵".len()),
            Kind::REVISION,
            "見直す".into(),
            ts,
        );
        let link = Comment::with_timestamp(
            &sample_doc,
            Pos::new(1, "　".len())..Pos::new(1, "　改札の向こう".len()),
            Kind::Link(target),
            String::new(),
            ts,
        );
        notes_map.insert(id.clone(), vec![setup, rev, link]);
    }
    (p, docs, notes_map)
}

fn quantile(samples: &[Duration], q: f64) -> Duration {
    let mut s = samples.to_vec();
    s.sort();
    s[((s.len() - 1) as f64 * q).round() as usize]
}

fn report(label: &str, samples: &[Duration], detail: &str) {
    let ms = |d: Duration| format!("{:>8.3} ms", d.as_secs_f64() * 1000.0);
    println!(
        "{:<46} min={}  p50={}  p95={}  max={}  {}",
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
    let (project, episode, cast_names) = build_project(dir.path());
    let doc = build_prose(&cast_names, DOC_CHARS);
    let doc_chars: usize = doc.paragraphs().iter().map(|p| p.text.chars().count()).sum();
    let index = NameIndex::build(&project);
    println!(
        "=== ruqoku-core appearances & ruby benchmark ({NAME_PAGES} pages, {} names, {} paras, {} chars) ===",
        index.names().len(),
        doc.len(),
        doc_chars,
    );

    cast_find(&index, &episode, &doc);
    let first_places = review_first(&index, &doc);
    review_every(&index, &doc);
    review_after_applying(&index, &doc, &first_places);
    written_at_the_end(&index, &doc);
    look_up(&index);

    let dir3k = tempfile::TempDir::new().unwrap();
    let (p3k, order3k, notes3k) = build_3k_tree(dir3k.path());
    documents_in_order_walk(&p3k);
    notes_foreshadowing(&order3k, &notes3k);
    notes_arriving(&order3k, &notes3k);

    ExitCode::SUCCESS
}

fn cast_find(index: &NameIndex, episode: &ItemId, doc: &Document) {
    let cast_warm = Cast::find(index, episode, doc);
    let cast_pages = cast_warm.pages().count();
    let cast_hits: usize = cast_warm.pages().map(|(_, h)| h.len()).sum();
    let place_vec_bytes: usize = cast_hits * std::mem::size_of::<ruqoku_core::appearances::Place>();
    let total_cast_bytes = place_vec_bytes + cast_pages * 48;
    let cast_samples: Vec<_> = (0..25)
        .map(|_| {
            let t = Instant::now();
            let c = Cast::find(index, episode, doc);
            let dt = t.elapsed();
            black_box(c.pages().count());
            dt
        })
        .collect();
    report(
        "Cast::find (100k chars, 300 pages)",
        &cast_samples,
        &format!(
            "({cast_pages} pages, {cast_hits} hits, ~{:.2} MB/100k -> ~{:.1} MB/1M)",
            total_cast_bytes as f64 / (1024.0 * 1024.0),
            total_cast_bytes as f64 * 10.0 / (1024.0 * 1024.0),
        ),
    );
}

fn review_first(index: &NameIndex, doc: &Document) -> Vec<RubyPlace> {
    let first_places = name_ruby::review(index, doc, RubyRule::First);
    let review_first_samples: Vec<_> = (0..25)
        .map(|_| {
            let t = Instant::now();
            let r = name_ruby::review(index, doc, RubyRule::First);
            let dt = t.elapsed();
            black_box(r.len());
            dt
        })
        .collect();
    report(
        "name_ruby::review First (100k, bare)",
        &review_first_samples,
        &format!("({} places)", first_places.len()),
    );
    first_places
}

fn review_every(index: &NameIndex, doc: &Document) {
    let every_places = name_ruby::review(index, doc, RubyRule::Every);
    let review_every_samples: Vec<_> = (0..25)
        .map(|_| {
            let t = Instant::now();
            let r = name_ruby::review(index, doc, RubyRule::Every);
            let dt = t.elapsed();
            black_box(r.len());
            dt
        })
        .collect();
    report(
        "name_ruby::review Every (100k, bare)",
        &review_every_samples,
        &format!("({} places)", every_places.len()),
    );
}

fn review_after_applying(index: &NameIndex, doc: &Document, first_places: &[RubyPlace]) {
    let mut applied_doc = doc.clone();
    let given = name_ruby::apply(&mut applied_doc, first_places);
    let review_after_samples: Vec<_> = (0..25)
        .map(|_| {
            let t = Instant::now();
            let r = name_ruby::review(index, &applied_doc, RubyRule::First);
            let dt = t.elapsed();
            black_box(r.len());
            dt
        })
        .collect();
    report(
        "name_ruby::review First (100k, applied)",
        &review_after_samples,
        &format!("(applied {given}, remaining {})", name_ruby::review(index, &applied_doc, RubyRule::First).len()),
    );
}

fn written_at_the_end(index: &NameIndex, doc: &Document) {
    let ruby_name = index.names().iter().find(|n| n.canonical_ruby().is_some()).unwrap();
    let end_pos = Pos::new(doc.len() - 1, doc.para(doc.len() - 1).text.len());
    let written_samples: Vec<_> = (0..25)
        .map(|_| {
            let t = Instant::now();
            let p = name_ruby::written(index, doc, end_pos, ruby_name, RubyRule::First);
            let dt = t.elapsed();
            black_box(p.spans.len());
            dt
        })
        .collect();
    report("name_ruby::written First (at end of 100k)", &written_samples, "");
}

fn look_up(index: &NameIndex) {
    let queries = ["あ", "さ", "たか", "そら", "みお", "えき", "蒼井", "メロス"];
    let lookup_samples: Vec<_> = (0..200)
        .map(|_| {
            let t = Instant::now();
            let mut n = 0usize;
            for q in queries {
                n += index.look_up(q).len();
            }
            let dt = t.elapsed();
            black_box(n);
            dt
        })
        .collect();
    report("NameIndex::look_up (8 queries, 600 names)", &lookup_samples, "");
}

fn documents_in_order_walk(p3k: &Project) {
    let walk_samples: Vec<_> = (0..100)
        .map(|_| {
            let t = Instant::now();
            let m = p3k.manifest();
            let roots = std::iter::once(m.manuscript.clone())
                .chain(p3k.roots().into_iter().filter(|r| *r != m.manuscript && *r != m.trash));
            let docs: Vec<ItemId> = roots.flat_map(|r| p3k.subtree(&r)).filter(|id| p3k.is_document(id)).collect();
            let dt = t.elapsed();
            black_box(docs.len());
            dt
        })
        .collect();
    report("documents_in_order walk (3,000 docs)", &walk_samples, "");
}

fn notes_foreshadowing(order3k: &[ItemId], notes3k: &HashMap<ItemId, Vec<Comment>>) {
    let notes_samples: Vec<_> = (0..100)
        .map(|_| {
            let t = Instant::now();
            let notes = Notes::new(order3k, |id| notes3k.get(id).map(Vec::as_slice));
            let f = notes.foreshadowing();
            let dt = t.elapsed();
            black_box(f.len());
            dt
        })
        .collect();
    report("Notes::new + foreshadowing (3k docs, 1k noted)", &notes_samples, "");
}

fn notes_arriving(order3k: &[ItemId], notes3k: &HashMap<ItemId, Vec<Comment>>) {
    let target_doc = &order3k[0];
    let arriving_samples: Vec<_> = (0..100)
        .map(|_| {
            let t = Instant::now();
            let notes = Notes::new(order3k, |id| notes3k.get(id).map(Vec::as_slice));
            let a = notes.arriving(target_doc);
            let dt = t.elapsed();
            black_box(a.len());
            dt
        })
        .collect();
    report("Notes::new + arriving (3k docs, 1k noted)", &arriving_samples, "");
}
