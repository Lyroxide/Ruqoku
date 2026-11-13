//! Creates a sample project for trying the editor:
//! `cargo run -p ruqoku-core --example sample_project -- <parent-folder> [chars]`
//!
//! The first episode holds a short passage with ruby, emphasis and a
//! convention warning; with `chars` given, a second document of about that
//! many characters is added (the M1 exit criterion uses 100,000).

use std::path::PathBuf;

use ruqoku_core::i18n::Lang;
use ruqoku_core::notation;
use ruqoku_core::project::{ItemKind, Place, Project, Template, WritingMode};

const PASSAGE: &str = "\u{3000}｜放課後《ほうかご》の教室は、いつもより静かだった。
\u{3000}窓の外では《《夕焼け》》が校庭を赤く染めている。
「明日も来る？」と彼女は訊いた。
\u{3000}僕は答えられなかった。十二月の風が、カーテンを揺らしていた。
「また明日。」
\u{3000}東京《とうきょう》から来た転校生の名前を、僕はまだ知らない。";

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
    // Dropping the project writes everything queued.
    drop(p);
    println!("{}", root.display());
}
