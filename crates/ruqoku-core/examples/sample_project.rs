use std::path::PathBuf;
use std::time::Duration;

use ruqoku_core::i18n::Lang;
use ruqoku_core::notation;
use ruqoku_core::project::{
    Alias, CustomFieldType, CustomNumber, CustomValue, ItemKind, MetaChange, PageNames, Place, Project, Template,
    TextKind, WritingMode,
};

const PASSAGE: &str = "\u{3000}｜放課後《ほうかご》の教室は、いつもより静かだった。
\u{3000}窓の外では《《夕焼け》》が校庭を赤く染めている。
「明日も来る？」と彼女は訊いた。
\u{3000}僕は答えられなかった。十二月の風が、カーテンを揺らしていた。
「また明日。」
\u{3000}東京《とうきょう》から来た転校生の名前を、僕はまだ知らない。";

const GIRL: &str = "十二月の半ばに東京から転校してきた。窓際の席に座り、放課後はいつも最後まで教室に残っている。まだ誰にも名前を教えていない。";

const TOKYO: &str = "転校生が来た街。僕はまだ一度も行ったことがない。";

/// The narrator's page has text but no synopsis.
const ME: &str = "\u{3000}語り手。高校二年生で、写真部に入っている。
\u{3000}放課後の教室で、転校生に話しかけられずにいる。";

#[allow(clippy::print_stdout, reason = "the example prints the folder it created")]
fn main() {
    let mut args = std::env::args().skip(1);
    let parent = PathBuf::from(args.next().expect("usage: sample_project <parent-folder> [chars]"));
    let chars: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    std::fs::create_dir_all(&parent).unwrap();
    let root = Project::create(&parent, "サンプル", Template::WebNovel, WritingMode::Vertical, Lang::Ja).unwrap();
    let mut p = Project::open(&root, false, Lang::Ja).unwrap();
    let episode =
        p.manuscript_documents().into_iter().find(|id| p.item(id).is_some_and(|i| i.kind == ItemKind::Text)).unwrap();
    p.save_text(&episode, notation::read_document(PASSAGE), Vec::new());
    let marked: Vec<_> = p.roots().into_iter().filter(|r| p.recognises_names(r)).collect();
    let (characters, world) = (&marked[0], &marked[1]);
    let mut pages = Vec::new();
    for (root, title, reading, aliases) in [
        (characters, "転校生", "てんこうせい", vec![("彼女", "かのじょ")]),
        (characters, "僕", "ぼく", vec![]),
        (world, "東京", "とうきょう", vec![]),
    ] {
        let page = p.create_item(ItemKind::Text, title, Place::LastIn(root.clone())).unwrap();
        let aliases = aliases.into_iter().map(|(t, r)| Alias { text: t.into(), reading: Some(r.into()), ruby: false }).collect();
        let names = PageNames { reading: Some(reading.into()), aliases, ..PageNames::default() };
        p.set_meta(std::slice::from_ref(&page), MetaChange::Names(names)).unwrap();
        pages.push(page);
    }
    let [girl, me, tokyo] = &pages[..] else { unreachable!("three pages") };
    let age = p.add_custom_field("年齢", CustomFieldType::Number).unwrap();
    let first_person = p.add_custom_field("一人称", CustomFieldType::Text).unwrap();
    let custom = |field: &str, value| MetaChange::Custom { field: field.into(), value: Some(value) };
    for (page, change) in [
        (girl, MetaChange::Label(Some("lbl-05".into()))),
        (girl, MetaChange::Status(Some("st-02".into()))),
        (girl, custom(&age, CustomValue::Number(CustomNumber::new(16.0).unwrap()))),
        (girl, custom(&first_person, CustomValue::Text("わたし".into()))),
        (me, custom(&first_person, CustomValue::Text("僕".into()))),
    ] {
        p.set_meta(std::slice::from_ref(page), change).unwrap();
    }
    p.save_plain(girl, TextKind::Synopsis, GIRL);
    p.save_plain(tokyo, TextKind::Synopsis, TOKYO);
    p.save_text(me, notation::read_document(ME), Vec::new());
    if chars > 0 {
        let id = p.create_item(ItemKind::Text, "長編", Place::After(episode.clone())).unwrap();
        let mut s = String::new();
        let line = "\u{3000}雨の音が遠くで続いていた。彼は傘を閉じて、静かに駅の階段を上った。";
        while s.chars().count() < chars {
            s.push_str(line);
            s.push('\n');
        }
        p.save_text(&id, notation::read_document(&s), Vec::new());
    }
    p.queue().flush(Duration::from_secs(10)).unwrap();
    drop(p);
    println!("{}", root.display());
}
