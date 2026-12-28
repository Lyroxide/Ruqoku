use ruqoku_core::doc::{Document, Mark, Paragraph, Span, SpanKind};
use ruqoku_core::notation::read_document;
use ruqoku_proofread::{Book, Hit, Report, ScanError, Settings, analyze, analyze_cancellable, validate_pack};

fn book(texts: &[&str]) -> Book {
    Book { scenes: texts.iter().map(|s| read_document(s)).collect(), ..Book::default() }
}

fn prose(text: &str) -> Report {
    analyze(book(&[text]), &Settings::default(), "").unwrap()
}

fn at(report: &Report, hit: Hit) -> &str {
    &report.scenes[hit.scene as usize].doc.para(hit.paragraph as usize).text[hit.start as usize..hit.end as usize]
}

fn crutches<'a>(report: &'a Report, base: &str) -> Vec<&'a str> {
    let mut hits: Vec<_> =
        report.words.iter().filter(|w| w.style && w.hidden.is_none() && w.base == base).flat_map(|w| &w.hits).collect();
    hits.sort_by_key(|h| (h.scene, h.paragraph, h.start));
    hits.iter().map(|&&h| at(report, h)).collect()
}

fn counts(report: &Report, label: &str) -> Vec<usize> {
    report
        .spellings
        .iter()
        .find(|g| g.label == label)
        .unwrap_or_else(|| panic!("Missing {label}: {:#?}", report.spellings))
        .forms
        .iter()
        .map(|f| f.hits.len())
        .collect()
}

#[test]
fn live_spans_and_literal_brackets_keep_the_editors_paragraph_and_byte_offsets() {
    let prefix = "恐縮の体である。か\u{3099}𠮷。星《ひかり》と《《雪》》。";
    let line = Paragraph::with_spans(
        format!("{prefix}何故か雨。なぜか雪。体が冷える。"),
        vec![
            Span::new("恐縮の".len(), "恐縮の体".len(), SpanKind::Ruby("てい".into())),
            Span::new(prefix.len(), prefix.len() + "何故か".len(), SpanKind::Emphasis(Mark::Standard)),
        ],
    );
    let doc = Document::from_paragraphs(vec![Paragraph::new("前。"), Paragraph::default(), line, Paragraph::default()]);
    let mut b = book(&["先。"]);
    b.scenes.push(doc.clone());
    let r = analyze(b, &Settings::default(), "").unwrap();
    assert_eq!(r.scenes[1].doc, doc);
    assert_eq!(counts(&r, "からだ"), [0, 1, 0, 0]);
    assert_eq!(counts(&r, "なぜか"), [1, 1]);
    let hit = r.spellings.iter().find(|g| g.label == "なぜか").unwrap().forms[1].hits[0];
    assert_eq!((hit.scene, hit.paragraph, hit.start as usize), (1, 2, prefix.len()));
    assert_eq!(&doc.para(2).text[hit.start as usize..hit.end as usize], "何故か");
}

#[test]
fn cancelling_in_a_long_document_does_not_return_partial_results() {
    let checks = std::cell::Cell::new(0);
    let draft = book(&[&"なぜか足が止まった。\n".repeat(100)]);
    let result = analyze_cancellable(draft, &Settings::default(), "", || {
        checks.set(checks.get() + 1);
        checks.get() >= 20
    });
    assert!(matches!(result, Err(ScanError::Cancelled)));
}

#[test]
fn rejects_an_incomplete_snapshot_instead_of_returning_partial_results() {
    assert!(analyze(Book::default(), &Settings::default(), "").is_err());
    let bad = analyze(book(&["雨。", "雪。\0雨。"]), &Settings::default(), "");
    assert!(matches!(bad, Err(ScanError::Nul(1))));
}

#[test]
fn same_context_needs_matching_neighbors_in_one_voice_and_respects_filtered_hits() {
    let settings = Settings { groups: vec![vec!["時計".into(), "とけい".into()]], ..Settings::default() };
    let a = "古びた時計を見た。古びた時計を見た。古びた時計、見た。\n「古びたとけいを見た。」\n時計です。とけいです。";
    let b = "古びたとけいを見た。別のとけいを見た。";
    let report = analyze(book(&[a, b]), &settings, "").unwrap();
    let group = report.spellings.iter().find(|g| g.label == "時計").unwrap();
    let hits = report.same_context(&group.forms);
    assert_eq!(hits.iter().map(|&hit| at(&report, hit)).collect::<Vec<_>>(), ["時計", "時計", "とけい"]);
    assert!(hits.iter().all(|h| !h.quoted && h.paragraph == 0));
    let first = analyze(book(&[a]), &settings, "").unwrap();
    let group = first.spellings.iter().find(|g| g.label == "時計").unwrap();
    assert!(first.same_context(&group.forms).is_empty());
}

#[test]
fn ending_passages_can_select_the_whole_written_suffix_without_changing_run_counts() {
    let report = prose("朝でした。行きました。眠くなかった。笑った。帰りました。");
    let run = &report.endings[0];
    let forms = report.suffixes(run);
    assert_eq!(forms.iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), ["ました", "でした", "なかった", "た"]);
    assert_eq!(forms[0].hits.len(), 2);
    for form in forms {
        assert!(form.hits.iter().all(|&hit| at(&report, hit) == form.text));
    }
    assert_eq!(run.hits.len(), 5);
    assert!(run.hits.iter().all(|&h| at(&report, h) == "た"));
}

#[test]
fn counts_base_letters_and_quoted_letters_not_markup_or_punctuation() {
    let r = prose("｜春《はる》だ。「雪？」");
    assert_eq!((r.narration.letters, r.narration.kanji), (2, 1));
    assert_eq!((r.dialogue.letters, r.dialogue.kanji), (1, 1));
    assert_eq!(r.narration.sentences + r.dialogue.sentences, 2);
    let r = prose("「『青』だ」\n『雪国』を読んだ。\n「ずっと\nここで」");
    assert_eq!((r.dialogue.letters, r.dialogue.kanji), (8, 1));
    assert_eq!(r.narration.letters, 6);
    assert_eq!(r.scenes[0].unmatched_marks.len(), 0);
}

#[test]
fn unmatched_quotes_do_not_leak_between_scenes() {
    let r = analyze(book(&["「閉じない。二行目。", "続く。「夜」"]), &Settings::default(), "").unwrap();
    assert_eq!(r.scenes[0].unmatched_marks.len(), 1);
    assert_eq!(r.dialogue.letters, 1);
    assert_eq!(r.scenes[1].unmatched_marks.len(), 0);
}

#[test]
fn unmatched_openers_do_not_swallow_other_balanced_dialogue() {
    let r = prose("「閉じない。\n「開いて閉じる。」\n空だ。「海「波」だ」");
    assert_eq!(r.scenes[0].unmatched_marks.len(), 1);
    assert_eq!(r.dialogue.letters, 9);
    assert_eq!(r.narration.letters, 6);
    assert_eq!(at(&r, r.scenes[0].unmatched_marks[0]), "「");
    assert!(r.scenes[0].continued_marks.is_empty());
    assert_eq!(prose("余分」。「空」").dialogue.letters, 1);
}

#[test]
fn swapped_corner_quotes_do_not_capture_intervening_narration() {
    let s = "「片方だけ』\n　雨が降った。\n「夕方だ」\n　星を見た。\n『もう片方」";
    let r = prose(s);
    assert_eq!(r.dialogue.letters, 3);
    let marks: Vec<_> = r.scenes[0].unmatched_marks.iter().map(|&h| at(&r, h)).collect();
    assert_eq!(marks, ["「", "」"]);
    let strict = analyze(book(&[s]), &Settings { infer_continuations: false, ..Settings::default() }, "").unwrap();
    assert_eq!(strict.scenes[0].unmatched_marks.len(), 0);
    assert!(strict.dialogue.letters > r.dialogue.letters);
    let nested = prose("「『空』\n　という題です」");
    assert_eq!(nested.scenes[0].unmatched_marks.len(), 0);
    assert_eq!(nested.narration.letters, 0);
}

#[test]
fn alternative_speech_is_opt_in_and_never_crosses_inline_titles_or_skills() {
    let s = "走る。\n　『止まる。戻る？』\n｜《急げ！》\n『夏の夜』\n｜《光の矢》\n本は『約束！』だ。\n「内側は『引用』です」";
    let normal = prose(s);
    let alt = analyze(book(&[s]), &Settings { extra_quotes: true, ..Settings::default() }, "").unwrap();
    assert_eq!(alt.dialogue.letters, normal.dialogue.letters + 7);
    assert_eq!(alt.narration.letters + 7, normal.narration.letters);
    assert_eq!(normal.scenes[0].doc, alt.scenes[0].doc);
    assert!(!alt.endings.iter().any(|r| r.ending == "る"));
    for w in alt.words {
        for h in w.hits {
            assert_eq!(h.quoted, matches!(h.paragraph, 1 | 2 | 6));
        }
    }
}

#[test]
fn other_dialogue_brackets_do_not_close_an_unmatched_run() {
    let settings = Settings { extra_quotes: true, ..Settings::default() };
    for end in ["『朝だ。』", "《朝だ。》"] {
        let r = analyze(book(&[&format!("「雨だ。\n「雪だ。\n{end}")]), &settings, "").unwrap();
        assert_eq!(r.scenes[0].unmatched_marks.len(), 2);
        assert!(r.scenes[0].continued_marks.is_empty());
        assert_eq!(r.dialogue.letters, 2);
    }
}

#[test]
fn repeated_margin_openers_need_a_closing_pair_and_can_be_reviewed_or_disabled() {
    let text = "　「雨だ。\n「雪だ。\n「朝だ。」と彼は言った。";
    let r = prose(text);
    assert_eq!(r.dialogue.letters, 6);
    assert_eq!(r.narration.letters, 6);
    assert_eq!(r.scenes[0].unmatched_marks.len(), 0);
    let marks = &r.scenes[0].continued_marks;
    assert_eq!(marks.iter().map(|h| h.paragraph).collect::<Vec<_>>(), [1, 2]);
    assert!(marks.iter().all(|&h| at(&r, h) == "「"));
    let strict = analyze(book(&[text]), &Settings { infer_continuations: false, ..Settings::default() }, "").unwrap();
    assert_eq!(strict.dialogue.letters, 2);
    assert_eq!(strict.scenes[0].unmatched_marks.len(), 2);
    for broken in ["「一\n「二\n「三", "「一\n「二\n\n「三」", "「一\n途中「二\n「三」"] {
        let r = prose(broken);
        assert!(r.scenes[0].continued_marks.is_empty());
        assert!(r.scenes[0].unmatched_marks.len() >= 2);
    }
}

#[test]
fn recurring_dash_pairs_keep_literal_quotes_and_trailing_narration_separate() {
    let text = "　──春だ。 」と彼は言った。「夜」\n──夏だ」\n ──秋だ」余分」\n──冬だ。\n──「空」外」";
    let r = prose(text);
    let scene = &r.scenes[0];
    assert_eq!(r.dialogue.letters, 8);
    assert_eq!(r.narration.letters, 11);
    assert_eq!(scene.unmatched_marks.len(), 2);
    assert_eq!(scene.dash_marks.iter().map(|h| h.paragraph).collect::<Vec<_>>(), [0, 1, 2]);
    assert!(scene.dash_marks.iter().all(|&h| h.quoted && at(&r, h) == "──"));
    assert!(scene.unmatched_marks.iter().all(|&h| at(&r, h) == "」"));
    let strict = analyze(book(&[text]), &Settings { infer_continuations: false, ..Settings::default() }, "").unwrap();
    assert_eq!(strict.dialogue.letters, 2);
    assert_eq!(strict.narration.letters, 17);
    assert_eq!(strict.scenes[0].unmatched_marks.len(), 5);
    assert!(strict.scenes[0].dash_marks.is_empty());
}

#[test]
fn dash_pairs_need_three_distinct_lines_of_the_same_kind_in_one_scene() {
    let r = analyze(
        book(&[
            "──朝」」」\n──昼」\n――夜」\n───外」\n──……」\n地の文──春」",
            "──秋」\n――海」\n――空」\n――風」\n「夏\n――雪」",
        ]),
        &Settings::default(),
        "",
    )
    .unwrap();
    assert!(r.scenes[0].dash_marks.is_empty());
    assert_eq!(r.scenes[0].unmatched_marks.len(), 8);
    assert_eq!(r.scenes[0].dialogue.letters, 0);
    assert_eq!(r.scenes[1].dash_marks.len(), 3);
    assert!(r.scenes[1].dash_marks.iter().all(|&h| at(&r, h) == "――"));
    assert_eq!(r.scenes[1].unmatched_marks.len(), 1);
    assert_eq!(r.scenes[1].dialogue.letters, 5);
}

#[test]
fn a_numbered_letter_can_contain_independent_nested_dialogue() {
    let r = prose("一\n\n「春だ。\n\n二\n\n「夏だ。\n「夜だ」\n秋だ。\n\n三\n\n「冬だ。\n終わり。」\n外だ。");
    assert_eq!(r.scenes[0].continued_marks.len(), 2);
    assert_eq!(r.scenes[0].unmatched_marks.len(), 0);
    assert!(r.words.iter().flat_map(|w| &w.hits).filter(|h| (2..=13).contains(&h.paragraph)).all(|h| h.quoted));
    assert_eq!(r.dialogue.sentences, 6);
    assert_eq!(r.narration.sentences, 1);
}

#[test]
fn chapter_numbers_are_not_sentences_or_part_of_an_ending_run() {
    let r = prose("一\n\n雨が降った。\n\n　十二\n\n風が吹いた。\n\n３\n\n雪が舞った。");
    assert_eq!(r.narration.sentences, 3);
    assert_eq!(r.narration.letters, 19);
    assert!(r.endings.is_empty());
    let r = prose("「一」\n二。\n三！\n第四話を読む。");
    assert_eq!(r.dialogue.sentences, 1);
    assert_eq!(r.narration.sentences, 3);
}

#[test]
fn combining_marks_supplementary_han_and_ivs_keep_locations() {
    let r = prose("か\u{3099}𠮷葛\u{e0100}。なぜか雪。何故か雨。");
    assert_eq!((r.narration.letters, r.narration.kanji), (11, 6));
    assert_eq!(counts(&r, "なぜか"), [1, 1]);
    for group in &r.spellings {
        for f in &group.forms {
            for &h in &f.hits {
                assert_eq!(at(&r, h), f.text);
            }
        }
    }
}

#[test]
fn run_is_reported_once_with_every_location_and_does_not_bridge_voices() {
    let r = prose("窓を開けた。外を見た。\nすぐに閉めた。また開けた。\n「誰？」彼は答えた。");
    assert_eq!(r.endings.len(), 1);
    let run = &r.endings[0];
    assert_eq!((&*run.ending, run.hits.len()), ("た", 4));
    assert!(run.hits.iter().all(|&hit| at(&r, hit) == "た" && !hit.quoted));
    assert!(prose("彼は書いた。彼女は読んだ。「なぜ？」彼は待った。").endings.is_empty());
    assert!(prose("彼は書いた。彼女は読んだ。\n\n彼は待った。").endings.is_empty());
}

#[test]
fn mixed_past_is_distinct_from_literal_ending() {
    let r = prose("彼は書いた。彼女は読んだ。私は待った。");
    assert_eq!(r.endings.len(), 1);
    assert!(r.endings[0].past);
    let r = prose("外は雨だ。手紙を読んだ。少し休んだ。");
    assert_eq!(r.endings.len(), 1);
    assert!(!r.endings[0].past);
    assert_eq!(r.endings[0].ending, "だ");
    for middle in ["あいつのせいだ", "これでいいんだ", "ここへ行くんだ", "夢みたいだ", "行ったんだ", "静かなんだ"]
    {
        let r = prose(&format!("彼は笑った。{middle}。そう思った。"));
        assert!(r.endings.is_empty(), "{middle}: {:?}", r.endings);
    }
    let r = prose("家を出た。川を泳いだ。岸に着いた。");
    assert!(r.endings.iter().any(|e| e.past));
    let r = prose("何があった⁉　転んだのか‼　知らないのか？　平気なのか……。");
    assert_eq!(r.narration.sentences, 4);
    assert!(r.endings.iter().any(|e| e.ending == "か" && e.hits.len() == 3));
}

#[test]
fn quoted_sentences_are_separate_from_outer_attribution() {
    let r = prose("彼は「甘い！　苦い！　熱い！」と言った。");
    assert_eq!((r.narration.sentences, r.dialogue.sentences), (1, 3));
    assert_eq!(r.endings.len(), 1);
    assert!(r.endings[0].hits.iter().all(|h| h.quoted));
}

#[test]
fn complete_phrases_survive_particle_filtering() {
    let r = prose("音がした気がした。誰かがいた気がした。呼ばれた気がした。");
    assert_eq!(r.repeats.len(), 1, "{:?}", r.repeats);
    assert_eq!(r.repeats[0].text, "気がした");
    assert_eq!(r.repeats[0].hits.len(), 3);
    assert_eq!(r.words.iter().find(|w| w.text == "気がした").unwrap().hits.len(), 3);
    let r = prose("ふと顔を上げた。ふと窓を見た。ふと、昔を思い出した。");
    assert!(r.words.iter().any(|w| w.text == "ふと" && w.hits.len() == 3 && w.hidden.is_none()));
    assert!(r.words.iter().all(|w| !matches!(&*w.text, "を" | "た") || w.hidden.is_some()));
}

#[test]
fn long_phrase_absorbs_matching_substrings() {
    let r = prose("青い扉の向こうに立つ。青い扉の向こうを見る。");
    assert!(r.repeats.iter().any(|v| v.text == "青い扉の向こう"), "{:?}", r.repeats);
    assert!(!r.repeats.iter().any(|v| matches!(v.text.as_str(), "青い扉" | "扉の向こう" | "青い")));
    let r = prose("雨が降った。雨の匂い。雨に濡れた。窓は暗い。窓を開ける。");
    assert!(r.repeats.iter().any(|v| v.text == "雨" && v.hits.len() == 3));
    assert!(!r.repeats.iter().any(|v| v.text == "窓"));
}

#[test]
fn near_repeats_respect_distance_voice_and_chapter() {
    let settings = Settings { window: 20, ..Settings::default() };
    let r = analyze(
        book(&["ゆっくり。あいうえおかきくけこさしすせそたちつてと。ゆっくり。", "ゆっくり。「ゆっくり」"]),
        &settings,
        "",
    )
    .unwrap();
    assert!(!r.repeats.iter().any(|v| v.text == "ゆっくり"));
    let r =
        analyze(book(&["ふと窓を開けた。\n\n「ふと、ね」\nふと空を見た。\n「ふと思った」"]), &settings, "").unwrap();
    let mut voices = r
        .repeats
        .iter()
        .filter(|r| r.text == "ふと")
        .map(|r| r.hits.iter().map(|h| h.quoted).collect::<Vec<_>>())
        .collect::<Vec<_>>();
    voices.sort();
    assert_eq!(voices, [[false, false], [true, true]]);
    let r = prose("彼は肩をすくめた。彼女も肩をすくめた。");
    assert!(r.repeats.iter().any(|r| r.text == "肩をすくめた"), "{:?}", r.repeats);
}

#[test]
fn one_phrase_can_account_for_more_than_one_echo_per_occurrence() {
    let echoes = "鈴をがらんがらんがらんがらんと振った。森に、がらんがらんがらんがらんとひびいた。";
    let r = prose(echoes);
    assert!(r.repeats.iter().any(|row| row.text == "がらんがらんがらんがらん" && row.hits.len() == 2));
    assert!(!r.repeats.iter().any(|row| row.text == "がらん"));
    let r = prose(&format!("{echoes}がらん。"));
    assert!(r.repeats.iter().any(|row| row.text == "がらん" && row.hits.len() == 5));
    let r = prose("目をつぶってぶるぶるぶるぶるふるえていた。目をつぶったままぶるぶるぶるぶるふるえていたが。");
    assert!(!r.repeats.iter().any(|row| row.text == "ぶるぶる"));
    assert!(r.repeats.iter().any(|row| row.text.starts_with("ぶるぶるぶるぶる")));
}

#[test]
fn do_not_extract_fragments_out_of_real_words() {
    let r = prose(
        "寒気がした。吐き気がする。人気がしない。天気のせいか。病気のせい。空気のせい。どこから。ぼそっと。ごそっと。どきっと。くすっと。むすっと。じっとり。ほっといて。ほっとけ。始まるでしょう。決まるで。うまさに。",
    );
    let false_friends = [
        "気がした",
        "気がする",
        "気がしない",
        "気のせい",
        "気のせいか",
        "どこか",
        "そっと",
        "きっと",
        "すっと",
        "じっと",
        "ほっと",
        "まるで",
        "まさに",
    ];
    let bad: Vec<_> =
        r.words.iter().filter(|w| false_friends.contains(&w.text.as_str())).map(|w| w.text.as_str()).collect();
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn habitual_expressions_get_a_group_but_keep_original_forms() {
    let r = prose(
        "いつも笑っていた。それでも笑った。そんな気がした。そんな気がしている。優しい気がする。ふと、思わず笑う。",
    );
    let frequency = |base: &str| {
        r.words.iter().filter(|w| w.base == base && w.hidden.is_none()).map(|w| w.hits.len()).sum::<usize>()
    };
    assert_eq!(frequency("いつも"), 1);
    assert_eq!(frequency("それでも"), 1);
    assert_eq!(frequency("気がする"), 3);
    assert_eq!(frequency("笑う"), 3);
    for w in &r.words {
        for &h in &w.hits {
            assert_eq!(at(&r, h), w.text);
        }
    }
}

#[test]
fn adverb_tsui_is_not_a_verb_stem_or_a_longer_adverb() {
    let r = prose(
        "つい忘れた。つい、口にした。ついさっき。ついため息を漏らした。ついたべてしまった。\n\
         杖をついて歩いた。気がついた。影がついたり消えたり。駅についたら帰る。嘘をついてしまった。旅について。ついぞ見かけない。ついに着いた。",
    );
    assert_eq!(crutches(&r, "つい"), ["つい"; 5]);
    assert_eq!(crutches(&r, "ついに"), ["ついに"]);
    assert_eq!(crutches(&r, "ついぞ"), ["ついぞ"]);
    assert!(!r.words.iter().filter(|w| w.base == "つい").flat_map(|w| &w.hits).any(|h| h.paragraph == 1));
}

#[test]
fn tracked_spellings_count_as_written_without_losing_the_spelling_comparison() {
    let settings = Settings { phrases: vec![" こと ".into(), "いま".into()], ..Settings::default() };
    let r = analyze(
        book(&["大切であることに気がついた。雪が降った事に気づいた。つまらないことを言う。いま、行こう。いまは。"]),
        &settings,
        "",
    )
    .unwrap();
    assert_eq!(crutches(&r, "こと"), ["こと", "こと"]);
    assert_eq!(crutches(&r, "いま"), ["いま", "いま"]);
    assert_eq!(counts(&r, "こと・形式名詞"), [1, 1]);
}

#[test]
fn a_place_is_a_word_not_necessarily_a_habit() {
    let places = "どこかにいる。どこかで会った。どこかの町。どこかへ行く。どこかを探す。どこかから来た。";
    let r = prose(places);
    assert!(crutches(&r, "どこか").is_empty());
    assert_eq!(r.words.iter().find(|w| w.text == "どこか" && w.hidden.is_none()).unwrap().hits.len(), 6);
    assert!(!r.repeats.iter().any(|b| b.text == "どこか" && b.style));
    let r = prose("どこか似ている。どこか寂しい。どこかおかしい。どこかにている。");
    assert_eq!(crutches(&r, "どこか").len(), 4);
    let r =
        analyze(book(&[places]), &Settings { phrases: vec!["どこか".to_owned()], ..Settings::default() }, "").unwrap();
    assert_eq!(crutches(&r, "どこか").len(), 6);
}

#[test]
fn lexicalized_tada_and_following_are_not_adverbs() {
    let r = prose(
        "ただ、笑う。ただ見ている。ただ事実を述べた。つい忘れた。つい手を出した。\n\
        ただ事ではない。ただならぬ音だ。ただごとじゃない。ただ者ではない。一度ついてった。",
    );
    assert_eq!(crutches(&r, "ただ"), ["ただ"; 3]);
    assert_eq!(crutches(&r, "つい"), ["つい"; 2]);
    assert!(
        !r.words
            .iter()
            .filter(|w| w.style && matches!(w.text.as_str(), "ただ" | "つい"))
            .flat_map(|w| &w.hits)
            .any(|h| h.paragraph == 1)
    );
}

#[test]
fn topic_markers_and_pronouns_are_not_transitions() {
    let r = prose(
        "それに、今日は晴れだ。私はそれに触れた。私はそれには興味がない。それにしても暑い。それで、席を立った。それでいい。旅についての話。僕について来い。炭をついでいる。ついでに休む。",
    );
    for word in ["それに", "それで", "それにしても"] {
        assert_eq!(crutches(&r, word), [word]);
    }
    assert!(crutches(&r, "つい").is_empty());
    assert!(r.words.iter().any(|w| w.text == "について" && w.hits.len() == 1 && w.hidden == Some("common")));
    assert!(r.words.iter().any(|w| w.text == "ついて" && w.base == "つく" && w.hits.len() == 1));
    assert!(r.words.iter().any(|w| w.base == "ついで"));
}

#[test]
fn a_style_word_must_be_a_validated_expression_not_just_the_same_string() {
    let r = prose(
        "気の遠くなるほど白い。大人になるほど分かる。なるほど、そうだ。よくなるほどと頷いた。\
         言葉がつまり、立ち尽くした。返事につまりました。これがつまり肝心だ。つまり、そういうことだ。\
         その意味はそれでもない。彼はそれでも笑った。それでは御機嫌よう。それでなければ困る。それで、分かった。\
         五六寸あまりの長さ。十日あまり。私はあまり見ない。一同あまりに驚いた。",
    );
    assert_eq!(crutches(&r, "なるほど").len(), 2);
    assert_eq!(counts(&r, "なるほど"), [2, 0, 0]);
    assert_eq!(crutches(&r, "つまり").len(), 2);
    assert_eq!(crutches(&r, "それでも"), ["それでも"]);
    assert_eq!(crutches(&r, "それで"), ["それで"]);
    assert_eq!(crutches(&r, "あまり").len(), 2);
    assert!(!r.repeats.iter().any(|x| x.style && x.text == "つまり"));
}

#[test]
fn dialect_suffixes_and_solid_nouns_do_not_inflate_style_or_nominalizers() {
    let r = prose(
        "どうしただや。悪い心になっただな。しかしただ黙っていた。ただやりたかった。\
         とある事に気がついた。大切であることに気がついた。雪が降った事に気づいた。",
    );
    assert_eq!(crutches(&r, "ただ"), ["ただ", "ただ"]);
    assert_eq!(counts(&r, "こと・形式名詞"), [1, 1]);
}

#[test]
fn kana_adverbs_can_precede_an_unsegmented_hiragana_word() {
    let r = prose(
        "少し行った。すこしずつ変わる。扉がすこしあいている。すこしぐるぐるした。\
         するとかっこうは笑った。もういっしょに行こう。子供っぽい。走りっぱなし。",
    );
    assert_eq!(crutches(&r, "少し"), ["少し", "すこし", "すこし", "すこし"]);
    assert_eq!(counts(&r, "少し"), [1, 3]);
    for whole in ["かっこう", "いっしょ", "っぽい", "っぱなし"] {
        assert!(r.words.iter().any(|w| w.text == whole), "{whole}");
    }
    let r =
        prose("正面なのですこしまぶしい。ますこし休む。人をだますこしらえをした。ここは学校ですこしあんはありません。");
    assert_eq!(crutches(&r, "少し"), ["すこし", "すこし"]);
}

#[test]
fn earlier_kana_tokens_support_local_resegmentation_but_not_every_suru_toki() {
    let r = prose(
        "おい、きのこ。おい、りす。一本のくるみの木。\n\
         ききました。するときのこは笑った。\nたずねました。するとりすは、木の上から。\n\
         ありませんでした。ただくるみの木が見えた。\n\
         するときは言う。するときのことを考えた。するときのこつ。とてものがれられない。",
    );
    assert_eq!(crutches(&r, "すると"), ["すると"; 2]);
    assert_eq!(crutches(&r, "ただ"), ["ただ"]);
    assert_eq!(crutches(&r, "とても"), ["とても"]);
    for word in ["きのこ", "りす", "くるみ"] {
        assert!(r.words.iter().any(|w| w.text == word && w.hits.len() == 2), "{word}");
    }
    let r = analyze(book(&["おい、きのこ。", "ききました。するときのこは笑った。"]), &Settings::default(), "").unwrap();
    assert!(crutches(&r, "すると").is_empty());
}

#[test]
fn past_verb_before_mama_is_not_an_adverb_but_tsui_before_a_verb_can_be() {
    let r = prose("一杯をついだまま置いた。嘘をついたまま眠った。ついだまされた。ついためらった。");
    assert_eq!(crutches(&r, "つい"), ["つい"; 2]);
    assert!(r.words.iter().any(|w| w.text == "ついだ" && w.base == "つぐ"));
}

#[test]
fn the_desiderative_ending_does_not_compete_with_the_writers_words() {
    let r = prose(
        "何もしたくない。見たくはない。泣きたくなった。歩きたくて。\
         泣いてみたくもない。何もしたくない。汽車に乗りたくなった。\
         たくさん食べる。薪をたく。ご飯をたくな。旅のしたくをする。",
    );
    let count = |base: &str, hidden| {
        r.words
            .iter()
            .filter(|w| w.text == "たく" && w.base == base && w.hidden == hidden)
            .map(|w| w.hits.len())
            .sum::<usize>()
    };
    assert_eq!(count("たい", Some("common")), 7);
    assert_eq!(count("たく", None), 2);
    assert!(r.words.iter().any(|w| w.text == "したく" && w.hidden.is_none()));
    assert_eq!(crutches(&r, "たくさん"), ["たくさん"]);
    assert!(!r.repeats.iter().any(|r| r.text == "たくない"));
}

#[test]
fn a_title_can_follow_a_modifier_without_splitting_the_title() {
    let r = prose("老館長に声をかけた。老館長のそばで話した。新会長を迎える。停留所。");
    assert!(!r.words.iter().any(|w| w.text == "老館" || w.text == "新会"));
    assert!(r.words.iter().any(|w| w.text == "館長" && w.hits.len() == 2));
    assert!(r.words.iter().any(|w| w.text == "停留所"));
    let r = prose("探偵団っていう会がある。彼を遮って言う。主義って言う奴がいた。");
    assert_eq!(counts(&r, "いう・説明"), [1, 1, 0]);
    assert_eq!(counts(&r, "いう・発言"), [0, 1, 0]);
}

#[test]
fn auxiliary_completion_keeps_the_verb_and_the_full_surface() {
    let r = prose(
        "見てしまった。言ってしまった。してしまった。食べてしまった。読んでしまう。泣いてしまいました。泳いでしまって、忘れてしまったら。食べてしまった。\n\
         箱でしまった。手でしまう。立って、しまった。しまった！",
    );
    assert_eq!(
        crutches(&r, "てしまった"),
        [
            "てしまった",
            "てしまった",
            "てしまった",
            "てしまった",
            "でしまう",
            "てしまいました",
            "でしまって",
            "てしまったら",
            "てしまった"
        ]
    );
    assert!(r.words.iter().any(|w| w.base == "食べる" && w.text == "食べて" && w.hits.len() == 2));
    assert!(r.repeats.iter().any(|x| x.text == "食べてしまった" && x.hits.len() == 2));
    assert_eq!(counts(&r, "いう・発言"), [0, 1, 0]);
    for w in &r.words {
        assert!(w.hits.iter().all(|&h| at(&r, h) == w.text));
    }
}

#[test]
fn protected_terms_and_user_phrases_win_over_auxiliary_matches() {
    let r = analyze(
        book(&["見てしまった。話してしまった。歩いてしまった。"]),
        &Settings {
            names: vec!["見て".into()], phrases: vec!["話してしまった".into()], ..Settings::default()
        },
        "",
    )
    .unwrap();
    assert_eq!(crutches(&r, "てしまった"), ["てしまった"]);
    assert_eq!(crutches(&r, "話してしまった"), ["話してしまった"]);
    assert_eq!(
        r.words.iter().find(|w| w.text == "てしまった").unwrap().hits[0].start,
        "見てしまった。話してしまった。歩い".len() as u32
    );
}

#[test]
fn completion_with_a_fused_past_marker_still_requires_the_right_linker() {
    let r = prose("切れてしまったろう。なくしてしまったけなあ。箱でしまったろう。なんてしません。手でしまう。");
    assert_eq!(crutches(&r, "てしまった"), ["てしまった", "てしまった"]);
}

#[test]
fn counter_fragments_do_not_hide_independent_nouns() {
    let r = prose("二枚、三日目、六時、五百円、十六歳、一本の傘。停留所。違和感。本を開いた。");
    let visible: Vec<_> =
        r.words.iter().filter(|w| w.hidden.is_none()).map(|w| (w.text.as_str(), w.hits.len())).collect();
    for (text, _) in &visible {
        assert!(
            !["二", "三", "一", "日", "目", "円", "歳", "所", "感", "枚", "十", "六", "五百"].contains(text),
            "{visible:?}"
        );
    }
    for name in ["停留所", "違和感", "本", "傘"] {
        assert!(visible.contains(&(name, 1)), "{visible:?}");
    }
}

#[test]
fn names_and_custom_groups_never_split_a_grapheme() {
    let settings = Settings {
        names: vec!["葛飾".into()],
        groups: vec![vec!["鎌倉".into(), "かまくら".into()]],
        ..Settings::default()
    };
    let r = analyze(book(&["葛飾\u{e0100}。鎌倉\u{e0101}。"]), &settings, "").unwrap();
    assert!(r.words.iter().any(|w| w.text == "葛飾\u{e0100}" && w.hidden == Some("name")));
    assert!(r.spellings.is_empty());
    assert!(r.words.iter().any(|w| w.text.ends_with("倉\u{e0101}")));
}

#[test]
fn name_matching_folds_width_not_case_and_keeps_marks() {
    let mut b = book(&[
        "AIとＡＩ、ガロウとｶﾞﾛｳ。カ\u{3099}ロウ。ハﾟン。ﾊ\u{309a}ン。｟Ａ｠。aiは違う。空気の中で空を見た。ハクとハク\u{3099}。竜　太郎の後ろ。",
    ]);
    b.names = ["ＡＩ", "ｶﾞﾛｳ", "パン", "⦅A⦆", "空", "ハク", "竜 太郎"].into_iter().map(String::from).collect();
    let r = analyze(b, &Settings::default(), "").unwrap();
    let mut hits = r.words.iter().filter(|w| w.hidden == Some("name")).flat_map(|w| w.hits.iter()).collect::<Vec<_>>();
    hits.sort_by_key(|h| h.start);
    assert_eq!(
        hits.into_iter().map(|&h| at(&r, h)).collect::<Vec<_>>(),
        ["AI", "ＡＩ", "ガロウ", "ｶﾞﾛｳ", "カ\u{3099}ロウ", "ハﾟン", "ﾊ\u{309a}ン", "｟Ａ｠", "空", "ハク", "竜　太郎"]
    );
}

#[test]
fn ignoring_frequency_never_hides_spelling() {
    let settings = Settings { ignore: vec!["なぜか".into()], ..Settings::default() };
    let r = analyze(book(&["なぜか胸が痛んだ。何故か足が止まった。なぜか風が冷たい。"]), &settings, "").unwrap();
    assert_eq!(counts(&r, "なぜか"), [2, 1]);
    assert!(r.words.iter().filter(|w| w.base == "なぜか").all(|w| w.hidden == Some("ignored")));
    assert!(!r.repeats.iter().any(|v| v.text.contains("なぜか")));
}

#[test]
fn questions_and_compounds_do_not_pollute_groups() {
    let r = prose("なぜか胸が痛んだ。何故か足が止まった。彼が来ないのはなぜか、誰にも分からなかった。");
    assert_eq!(counts(&r, "なぜか"), [1, 1]);
    let r = prose("なぜか寂しい。何故か分らない。なぜか分りません。");
    assert_eq!(counts(&r, "なぜか"), [1, 0]);
    assert_eq!(r.spellings.iter().find(|g| g.label == "なぜか").unwrap().uncertain.len(), 2);
    let r = prose("ここなら食事ができる。ここなら話す事ができる。廊下でも話すことができる。事件のことを話した。");
    assert_eq!(counts(&r, "こと・形式名詞"), [1, 1]);
    assert!(prose("橋の上で箸を落とした。").spellings.is_empty());
}

#[test]
fn deictic_and_quoted_descriptions_do_not_inflate_speech_counts() {
    let r = prose(
        "「まあ」と田中という背の高い男が笑った。そういう態度。こういう場合。どういうルールだ。ああ云う環境。そういう人。そう言うだけだ。彼はいつもそう言う。そういうならいい。「嫌だ」と言う。",
    );
    assert_eq!(counts(&r, "いう・説明"), [5, 0, 1]);
    assert_eq!(counts(&r, "いう・発言"), [1, 3, 0]);
}

#[test]
fn saying_how_something_looks_is_not_a_speech_attribution() {
    let r = prose(
        "やれやれといったふうに座った。当然といった調子で話す。夢といった様なものだ。\
         彼は賛成と言った表情だ。古い宿と云った感じだ。そういったふうに振る舞った。\
         「帰る」といった彼女。「帰る」と言った風太郎。「はい」と云った。",
    );
    assert_eq!(counts(&r, "いう・説明"), [4, 1, 1]);
    assert_eq!(counts(&r, "いう・発言"), [1, 1, 1]);
}

#[test]
fn a_quote_does_not_turn_a_later_movement_into_speech() {
    let r = prose(
        "「違う」と呟いて消えていった。「行こう」と言って飛んでいった。\
        「待て」と大声でいった。「帰る」と彼はいった。「走ろう」といった人。そう言った人。",
    );
    assert_eq!(counts(&r, "いう・発言"), [3, 2, 0]);
    assert!(r.words.iter().any(|w| w.text == "いった" && w.base == "いった" && w.hits.len() == 2));
}

#[test]
fn statements_have_predicates_but_named_things_do_not() {
    let r = prose(
        "違う、と言う。私も行くと言うと、母は笑った。高いと言うが、売れた。\
        ひどい話だと言う者もいた。早く来いって言うんだ。帰りたいと言うな。嘘だと言った人。帰る、と言ったことがある。\
        早く来いという者もいた。逃げろというなら、逃げよう。\
        すみれという花。白雪と言う名の船。花を雪と言う。昔は青海といった。村は滅びたという。",
    );
    assert_eq!(counts(&r, "いう・発言"), [2, 8, 0]);
    assert_eq!(counts(&r, "いう・説明"), [3, 2, 0]);
}

#[test]
fn qualifications_and_conditionals_are_not_necessarily_statements() {
    let r = prose(
        "どちらかというと青い。なぜかというと、雨だからだ。雨だというなら傘が要る。雨が降ったというので、傘を買った。\
        彼がそう言うのを聞いた。あの人はそう言うのだ。嘘を平然と言った。",
    );
    assert_eq!(crutches(&r, "どちらかというと"), ["どちらかというと"]);
    assert_eq!(counts(&r, "いう・説明"), [3, 0, 0]);
    assert_eq!(counts(&r, "いう・発言"), [0, 3, 0]);
}

#[test]
fn descriptions_and_introductions_are_not_attributions() {
    let r = prose(
        "そういうのを選ぶ。こういう、青いのだ。そういった者たち。ああいうのだ。\
        「これを月石というんだ」「私は真冬といいます」実をいえば、寒い。長さでいえば三尺だ。\
        「頼む」というんだ。「おい」といいます。そういうなら待つ。そう言った者だ。",
    );
    assert_eq!(counts(&r, "いう・説明"), [8, 0, 0]);
    assert_eq!(counts(&r, "いう・発言"), [3, 1, 0]);
}

#[test]
fn approximate_names_and_comparisons_are_not_orders_or_permission_to_speak() {
    let r = prose(
        "「本来の」とかいう形容詞。港屋とか云う宿屋。霧島とか言う名の駅。\
         無限といっていいくらいだ。一緒と云ってよいほどだ。春とは言うものの寒い。\
         何とか言うだろう。何とか言う前に考える。「本当」と言っていいのか。\
         大きなことは言うものの、何もしない。",
    );
    assert_eq!(counts(&r, "いう・説明"), [2, 2, 2]);
    assert_eq!(counts(&r, "いう・発言"), [0, 4, 0]);
}

#[test]
fn a_to_inside_an_adverb_is_not_a_quotative_particle() {
    let r = prose(
        "もっといってみよう。もっと言ってよ。帰るといって出た。太郎はそういった。\
         そんなこと言うと笑う。ちょっと言うだけだ。きっと言う。彼はそっと言った。\
         こけっこっこと云うと、雌が鳴いた。",
    );
    assert_eq!(counts(&r, "いう・発言"), [2, 5, 0]);
    assert_eq!(counts(&r, "いう・説明"), [0, 0, 1]);
}

#[test]
fn titles_topics_commands_and_dialect_keep_distinct_saying_roles() {
    let r = prose(
        "一人は宮崎の三郎といって、舟を漕いだ。これは伊勢の小萩といって、彼の妹だ。\
         手といったら、それこそ真っ黒だ。顔といったらまるで別人だ。人を救おうという志だ。\
         さようならといって、出て行った。彼は失礼といって、席を立った。\
         「行こう」といった男。行きたいと言うのを聞いた。出せと言うのに、返事がない。\
         古いのなんのって言うけれど。行くのやと言うて、母は笑った。待っとろと言うたりして。",
    );
    assert_eq!(counts(&r, "いう・説明"), [5, 0, 0]);
    assert_eq!(counts(&r, "いう・発言"), [3, 5, 0]);
    assert!(r.words.iter().any(|w| w.text == "言うて"));
    assert!(r.words.iter().any(|w| w.text == "言うたり"));
    let r = prose("何と言ったらいいか。「帰る」と言ったら止められた。そう言うために来た。そう言うたびに。");
    assert_eq!(counts(&r, "いう・発言"), [0, 4, 0]);
    assert!(!r.words.iter().any(|w| w.text == "言うた"));
}

#[test]
fn distinguish_quotative_tte_from_conjugated_verbs() {
    let r = prose(
        "彼を遮って言う。君に向かって云う。小林っていう名前。友だちだっていった。学校へ送っていった。走っていって、立ち止まった。本を持っていった。母に向かっていった。\n「また明日」",
    );
    assert_eq!(counts(&r, "いう・説明"), [1, 0, 0]);
    assert_eq!(counts(&r, "いう・発言"), [2, 1, 1]);
    assert!(r.spellings.iter().find(|g| g.label == "いう・発言").unwrap().uncertain.is_empty());
}

#[test]
fn compare_address_forms_separately_and_skip_different_readings() {
    let r = prose(
        "「みなさん、皆さんもどうぞ」みんな、みな、皆だ。皆様、みなさま、皆さま。第一人者。一人まえの男。一人前の職人。一人称の文章。一人で歩く。ひとりで走る。今宵も。今は。いま、行こう。",
    );
    assert_eq!(counts(&r, "みんな"), [1, 1, 1]);
    assert_eq!(counts(&r, "みなさん"), [1, 1]);
    assert_eq!(counts(&r, "みなさま"), [1, 1, 1, 0]);
    assert_eq!(counts(&r, "ひとり"), [1, 1, 0, 0]);
    assert_eq!(counts(&r, "いま"), [1, 1]);
}

#[test]
fn contextual_variants_exclude_homographs_and_counters() {
    let r = prose(
        "雨が降ったからだ。からだが重い。体が重い。二体の像。身体検査。店をはじめて三年になる。初めて会った。十一人の客がいた。ひとりで帰った。一体の石像があった。いったい何が起きた。",
    );
    assert_eq!(counts(&r, "からだ"), [1, 1, 0, 0]);
    assert_eq!(counts(&r, "はじめて"), [0, 1, 0]);
    assert_eq!(counts(&r, "ひとり"), [1, 0, 0, 0]);
    assert_eq!(counts(&r, "いったい"), [1, 0]);
}

#[test]
fn repeated_readings_and_titles_can_disambiguate_a_counter_without_stealing_times() {
    let title =
        "｜九時《くとき》先生。｜九時《くとき》さん。九時先生。九時は笑った。九時が来た。九時を呼ぶ。九時の声。";
    let times = "午前九時に出る。九時半に戻る。午後九時。九時まで待つ。｜九時《くじ》だ。九時を過ぎた。九時の鐘。九時十五分。十九時。";
    let r = analyze(book(&[&format!("{title}\n{times}"), times, times]), &Settings::default(), "").unwrap();
    let name = r.words.iter().find(|w| w.text == "九時").unwrap();
    assert_eq!(name.hidden, None);
    assert_eq!(name.hits.len(), 7);
    assert_eq!(r.terms.iter().find(|w| w.text == "九時").unwrap().hits, name.hits);
    assert!(name.hits.iter().all(|&h| h.scene == 0 && h.paragraph == 0 && at(&r, h) == "九時"));
    assert_eq!(r.narration.letters, prose(&format!("{title}\n{times}\n{times}\n{times}")).narration.letters);
    assert!(
        !prose(&"｜九時《くじ》の鐘。九時から。九時に出る。九時がいい。九時は遅い。".repeat(4))
            .words
            .iter()
            .any(|w| w.text == "九時")
    );
}

#[test]
fn a_large_vocabulary_does_not_disable_cross_scene_evidence() {
    let mut chapter = String::from("｜雪氏《せつし》は来た。雪氏が来た。雪氏の家。雪氏を呼ぶ。雪氏も笑う。\n");
    for c in '\u{3400}'..='\u{3640}' {
        chapter.push_str(&format!("｜{c}氏《しし》は。{c}氏が。{c}氏を。{c}氏の。\n"));
    }
    let r = analyze(book(&[&chapter, &chapter, &chapter]), &Settings::default(), "").unwrap();
    assert_eq!(r.words.iter().filter(|w| w.text == "雪氏").map(|w| w.hits.len()).sum::<usize>(), 15);
}

#[test]
fn recurring_ruby_can_confirm_a_place_without_absorbing_every_mountain() {
    let text = "｜霧見山《きりみやま》は高い。｜霧見山《きりみやま》の上。霧見山が見える。霧見山を越えた。霧見山も近い。霧見山に行く。山から山へ。山は山だ。月見山だ。";
    let r = prose(text);
    let uses = |w: &str| r.words.iter().filter(|p| p.text == w).map(|p| p.hits.len()).sum::<usize>();
    assert_eq!(uses("霧見山"), 6);
    assert!(uses("山") >= 4);
    assert!(r.words.iter().any(|p| p.text == "月見"));
}

#[test]
fn repeated_ruby_on_a_full_title_does_not_split_frequency_rows() {
    let text = "｜霧葉《きりは》は去った。｜霧葉《きりは》が笑う。霧葉の家。霧葉を呼ぶ。霧葉と走る。霧葉も来た。\
        ｜霧葉殿《きりはどの》が来る。｜霧葉殿《きりはどの》は笑う。霧葉殿の家。霧葉殿を呼ぶ。霧葉殿と走る。霧葉殿も来た。殿を務める。";
    let r = prose(text);
    assert_eq!(r.words.iter().find(|w| w.text == "霧葉").unwrap().hits.len(), 12);
    assert!(!r.words.iter().any(|w| w.text == "霧葉殿"));
    assert!(r.words.iter().any(|w| w.text == "殿" && w.hidden.is_none() && w.hits.len() == 1));
    assert!(r.words.iter().any(|w| w.text == "殿" && w.hidden == Some("common") && w.hits.len() == 6));
}

#[test]
fn a_repeated_two_kanji_ruby_is_evidence_not_a_protected_name_or_a_substring_rule() {
    let text =
        "｜雪氏《せつし》は行く。｜雪氏《せつし》が笑う。雪氏の家。雪氏を呼ぶ。雪氏も走る。雪氏とは違う。雪氏が来る。";
    let r = prose(text);
    let w = r.words.iter().find(|w| w.text == "雪氏").unwrap();
    assert_eq!(w.hits.len(), 7);
    assert_eq!(w.hidden, None);
    assert!(w.hits.iter().all(|&h| at(&r, h) == "雪氏"));
    assert_eq!(r.terms.iter().find(|t| t.text == "雪氏").unwrap().hits, w.hits);
    let r = analyze(book(&[text]), &Settings { names: vec!["雪氏".into()], ..Settings::default() }, "").unwrap();
    assert!(r.words.iter().any(|w| w.text == "雪氏" && w.hidden == Some("name")));
    assert!(!r.terms.iter().any(|t| t.text == "雪氏"));
    let plain = prose("雪氏の家。雪氏を呼ぶ。");
    let once = prose("｜雪氏《せつし》の家。雪氏を呼ぶ。");
    assert_eq!(
        plain.words.iter().map(|w| &w.text).collect::<Vec<_>>(),
        once.words.iter().map(|w| &w.text).collect::<Vec<_>>()
    );
}

#[test]
fn strong_local_noun_evidence_repairs_split_words_without_borrowing_another_scene() {
    let sample = |w: &str| format!("{w}は行く。{w}が笑う。{w}の森。{w}と私。{w}を呼ぶ。{w}は走る。白い{w}と{w}。");
    let s = format!("{}{}青空だ。青空だ。", sample("青空奈"), sample("とりきゅう"));
    let other = "青空奈が笑う。青空の下。";
    let r = analyze(book(&[&s, other]), &Settings::default(), "").unwrap();
    let count = |r: &Report, word: &str, scene| {
        r.words.iter().filter(|w| w.text == word).flat_map(|w| &w.hits).filter(|h| h.scene == scene).count()
    };
    for word in ["青空奈", "とりきゅう"] {
        assert_eq!(count(&r, word, 0), 8, "{word}");
        assert!(r.words.iter().filter(|w| w.text == word).all(|w| w.hidden.is_none()));
    }
    assert_eq!(count(&r, "青空", 0), 2);
    assert_eq!(count(&r, "青空奈", 1), count(&prose(other), "青空奈", 0));
    assert!(!r.repeats.iter().any(|row| row.text == "奈" || row.text == "ととりきゅう"));
    let settings =
        Settings { names: vec!["青空奈".into()], ignore: vec!["とりきゅう".into()], ..Settings::default() };
    let r = analyze(book(&[&s]), &settings, "").unwrap();
    for (word, reason) in [("青空奈", "name"), ("とりきゅう", "ignored")] {
        assert!(r.words.iter().any(|w| w.text == word && w.hidden == Some(reason) && w.hits.len() == 8));
        assert!(!r.repeats.iter().any(|row| row.text.contains(word)));
    }
}

#[test]
fn distributed_nouns_survive_splitting_a_manuscript_into_short_scenes() {
    let scenes = [
        "青空奈が笑う。とりきゅうを呼ぶ。青空奈の声。とりきゅうは眠い。青空が広い。",
        "とりきゅうの声。青空奈を呼ぶ。とりきゅうが笑う。青空奈は眠い。",
        "青空奈が笑う。とりきゅうを呼ぶ。青空奈の声。とりきゅうは眠い。",
        "とりきゅうの声。青空奈を呼ぶ。とりきゅうが笑う。青空奈は眠い。",
        "青空奈が笑う。とりきゅうを呼ぶ。青空奈の声。とりきゅうは眠い。",
        "とりきゅうの声。青空奈を呼ぶ。とりきゅうが笑う。青空奈は眠い。",
    ];
    let split = analyze(book(&scenes), &Settings::default(), "").unwrap();
    for word in ["青空奈", "とりきゅう"] {
        let row = split.words.iter().find(|w| w.text == word).expect(word);
        assert_eq!(row.hits.len(), 12);
        assert!(row.hidden.is_none());
        assert!(row.hits.iter().all(|&h| at(&split, h) == word));
        assert_eq!(split.terms.iter().find(|t| t.text == word).unwrap().hits, row.hits);
    }
    assert_eq!(split.words.iter().find(|w| w.text == "青空").unwrap().hits.len(), 1);

    let full = scenes.join("\n");
    let other = "青空奈が笑う。青空の下。";
    let sparse = analyze(book(&[&full, other, "無関係。"]), &Settings::default(), "").unwrap();
    let tokens = |r: &Report, scene| {
        r.words
            .iter()
            .flat_map(|w| w.hits.iter().filter(move |h| h.scene == scene).map(move |h| (h.start, w.text.clone())))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    assert_eq!(tokens(&sparse, 1), tokens(&prose(other), 0));
}

#[test]
fn a_large_vocabulary_does_not_disable_recognition_of_repeated_labels() {
    let labels: String = (0..513).map(|i| format!("【暁の鐘{i}】")).collect();
    let text = format!("【朝の星】{labels}").repeat(3);
    let r = prose(&text);
    assert_eq!(r.terms.iter().find(|term| term.text == "朝の星").unwrap().hits.len(), 3);
}

#[test]
fn repeated_labels_include_unmarked_uses_but_not_readings_or_protected_names() {
    let early =
        analyze(book(&["鈴の剣を磨く。", "｜《鈴の剣》を運ぶ。", "｜《鈴の剣》を返す。"]), &Settings::default(), "")
            .unwrap();
    let label = early.terms.iter().find(|t| t.text == "鈴の剣").unwrap();
    assert_eq!(label.hits.iter().map(|h| h.scene).collect::<Vec<_>>(), [0, 1, 2]);
    let s = "｜《鈴の剣》。｜《鈴の剣》。鈴の剣を磨く。【暁の鐘】【暁の鐘】暁の鐘が鳴る。\
             ｜歌《星の道》。｜歌《星の道》。星の道がある。\
             ｜《銀河》。｜《銀河》。銀河に旅立つ。";
    let r = prose(s);
    for text in ["鈴の剣", "暁の鐘", "銀河"] {
        let term = r.terms.iter().find(|t| t.text == text).expect(text);
        assert_eq!(term.hits.len(), 3, "{text}");
        assert!(term.hits.windows(2).all(|h| h[0].start < h[1].start));
        assert!(term.hits.iter().all(|&h| at(&r, h) == text));
    }
    assert!(!r.terms.iter().any(|t| t.text == "星の道"));
    let protected = analyze(book(&[s]), &Settings { names: vec!["鈴の剣".into()], ..Settings::default() }, "").unwrap();
    assert!(!protected.terms.iter().any(|t| t.text == "鈴の剣"));
}

#[test]
fn compound_prefixes_and_uppercase_acronyms_are_not_torn_apart() {
    let r = prose(&"冬ヶ丘千夏。一角ロボ。三ヶ月。三匹ロボ。ＧＧＯサーバー。GGO本部。".repeat(3));
    for term in ["冬ヶ丘千夏", "一角ロボ"] {
        assert!(r.terms.iter().any(|t| t.text == term && t.hits.len() == 3), "{term}");
    }
    for term in ["丘千夏", "角ロボ", "三ヶ月", "匹ロボ", "三匹ロボ"] {
        assert!(!r.terms.iter().any(|t| t.text == term), "{term}");
    }
    for word in ["ＧＧＯ", "GGO"] {
        assert!(r.terms.iter().any(|t| t.text == word && t.hits.len() == 3));
        assert!(r.words.iter().any(|w| w.text == word && w.hits.len() == 3));
    }
    let protected =
        analyze(book(&["ＧＧＯの話。"]), &Settings { names: vec!["ＧＧＯ".into()], ..Settings::default() }, "")
            .unwrap();
    assert!(protected.words.iter().any(|w| w.text == "ＧＧＯ" && w.hidden == Some("name")));
}

#[test]
fn dictionary_candidates_must_respect_the_reading_of_this_occurrence_only() {
    let pack = "しょうぶ\t菖蒲\nあおぞら\t青空\nとなえ\t唱え\t称え\n";
    let s = "しょうぶだ。｜菖蒲《あやめ》が咲く。菖蒲を見た。｜菖蒲《しようぶ》を摘む。「｜菖蒲《ショウブ》だ」\n\
        あおぞら。｜青《せい》空。｜青空《そら》だ。\n\
        唱えた。｜称《たた》えた。";
    let r = analyze(book(&[s, "｜菖蒲《しょうぶ》が咲く。"]), &Settings::default(), pack).unwrap();
    assert_eq!(counts(&r, "しょうぶ"), [1, 4]);
    assert_eq!(counts(&r, "あおぞら"), [1, 1]);
    assert!(!r.spellings.iter().any(|g| g.label == "となえ"));
    assert_eq!(r.words.iter().find(|w| w.text == "菖蒲").unwrap().hits.len(), 5);
    assert!(!r.scenes[0].doc.plain_text().contains("あやめ"));
    let first = r.spellings.iter().find(|g| g.label == "しょうぶ").unwrap().forms[1].hits[0];
    assert_eq!(at(&r, first), "菖蒲");
    assert_eq!(first.start as usize, "しょうぶだ。菖蒲が咲く。".len());
}

#[test]
fn unrelated_stems_do_not_make_pack_groups_mixed() {
    let pack = "おおせ\t仰せ\nがらん\t伽藍\nうつけ\t空け\nかえし\t反し\t返し\n";
    let s = "逃げおおせた。仰せのままに。がらんとした伽藍。うつけ者。扉を空けた。王に反した。踵を返した。";
    let r = analyze(book(&[s]), &Settings::default(), pack).unwrap();
    assert!(r.spellings.iter().all(|g| g.source != "dictionary"));
    let r = analyze(book(&["おおせのままに。仰せのままに。"]), &Settings::default(), pack).unwrap();
    assert_eq!(counts(&r, "おおせ"), [1, 1]);
}

#[test]
fn pack_excludes_auxiliaries_and_unrelated_stems_per_occurrence() {
    let pack = "おけ\t桶\nもれ\t漏れ\nよけ\t避け\t除け\nかまい\t構い\nしかけ\t仕掛け\n";
    let s = "教室における発表。覚えておけ。食べておけば。おけを洗う。桶の水。\
             眠らせてたもれ。息が漏れた。雨よけの布。彼を除けば問題ない。障害を避けながら進む。\
             かまいたちが現れた。かまいません。構いません。転倒しかけた。時計の仕掛け。しかけがある。";
    let r = analyze(book(&[s]), &Settings::default(), pack).unwrap();
    assert_eq!(counts(&r, "おけ"), [1, 1]);
    assert_eq!(counts(&r, "かまい"), [1, 1]);
    assert_eq!(counts(&r, "しかけ"), [1, 1]);
    assert!(!r.spellings.iter().any(|g| matches!(g.label.as_str(), "もれ" | "よけ")));
    assert!(r.words.iter().any(|w| w.text == "かまいたち"));
}

#[test]
fn noun_spellings_are_not_verb_endings_or_conditionals() {
    let pack = "指差\t指差し\nてれ\t照れ\nしかけ\t仕掛け\nかまい\t構い\nまさしく\t正しく\n";
    let s = "空を指差す。海を指差した。角を指差しながら。山を指さしている。\
             話してればいい。残ってればいい。てれてれと歩く。照れがある。\
             口にしかけた。犬をけしかけた。転倒しかけた。仕掛けがある。\
             かまいたちって何？　銀色のかまいたちっすか？　構いません。\
             まさしくそれだ。正しくは三つ。規則正しく並ぶ。正しくない。";
    let r = analyze(book(&[s]), &Settings::default(), pack).unwrap();
    assert_eq!(counts(&r, "指さす"), [1, 3, 0]);
    assert!(!r.spellings.iter().any(|g| g.source == "dictionary"));
    assert!(r.words.iter().any(|w| w.text == "かまいたち" && w.hits.len() == 2));

    let s = "指差を禁止した。指差しを禁止した。てれがある。照れがある。\
             攻撃をしかけてくる。罠を仕掛けておく。かまいません。構いません。";
    let r = analyze(book(&[s]), &Settings::default(), pack).unwrap();
    for label in ["指差", "てれ", "しかけ", "かまい"] {
        assert_eq!(counts(&r, label), [1, 1], "{label}");
    }
}

#[test]
fn modern_examples_concessions_and_movement_are_not_speech_attributions() {
    let r = prose(
        "駅や学校といった場所。そういった問題。こういった悩み。\
         店といった風情だった。かといって、無視はできない。暑いからといって油断するな。\
         ふらふらといったりきたりする。\
         「進め」といった人。「行こう」といった店主。「帰る」と言った風太郎。\
         人間だったと言った者。そう言った瞬間、静かになった。",
    );
    assert_eq!(counts(&r, "いう・説明"), [6, 0, 0]);
    assert_eq!(counts(&r, "いう・発言"), [2, 3, 0]);
}

#[test]
fn ittai_requires_question_evidence_not_a_counter_or_a_compound() {
    let r = prose(
        "いったい何が。一体、誰が。一体どうして。一体？　一体彼らに何をした。\
         一体構造。一体感。心身一体。敵の一体。一体一体は弱い。もう一体は？\
         一体、二体と数える。一体見たら十体。一体でも逃げたら。人形が一体いた。\
         片方が一体、向こうに一体。二十一体。見つけた一体が走る。",
    );
    assert_eq!(counts(&r, "いったい"), [1, 4]);
    assert_eq!(crutches(&r, "いったい").len(), 5);
}

#[test]
fn common_homographs_in_modern_narration() {
    let r = prose(
        "皆でみな、出かけた。小刻みな音。好みな色。言ってみな？　読んでみなよ。\
         初めて会う。はじめて聞いた。暗くなりはじめている。傾きはじめていた。\
         体が寒い。体感重量。身体強化。やっとの体で帰る。話の体を成していない。\
         ダメだ。ダメ出し。駄目押し。すぐ行く。直ぐ行く。真っ直ぐ帰る。まっすぐ行く。\
         しかし、遅かった。１人しかしない。掃除しかしてない。少ししかしていなかった。",
    );
    assert_eq!(counts(&r, "みんな"), [0, 1, 1]);
    assert_eq!(counts(&r, "はじめて"), [1, 1, 0]);
    assert_eq!(counts(&r, "からだ"), [0, 1, 0, 0]);
    assert_eq!(counts(&r, "だめ"), [0, 0, 1]);
    assert_eq!(counts(&r, "すぐ"), [1, 1]);
    assert_eq!(counts(&r, "まっすぐ"), [1, 1, 0]);
    assert_eq!(crutches(&r, "しかし"), ["しかし"]);
}

#[test]
fn fictional_ruby_protects_inner_comparisons_but_not_adjacent_words_or_custom_groups() {
    let s = "｜いろいろな物《宝物》。いろいろ。｜そう云った会話《オハナシ》。\
             「はい」と云った。｜何故か《ナゼカ》笑う。";
    let r = prose(s);
    assert_eq!(counts(&r, "いろいろ"), [1, 0, 0]);
    assert_eq!(counts(&r, "いう・発言"), [0, 0, 1]);
    assert_eq!(counts(&r, "なぜか"), [0, 1]);
    let custom = Settings { groups: vec![vec!["いろいろ".into(), "種々".into()]], ..Settings::default() };
    let custom = analyze(book(&[s]), &custom, "").unwrap();
    assert_eq!(counts(&custom, "いろいろ"), [2, 0]);
    assert_eq!(r.scenes[0].doc, custom.scenes[0].doc);
}

#[test]
fn continuous_echo_reports_the_unit_not_every_multiple() {
    for (unit, n) in [("歩いた", 8), ("わからない", 13), ("早く", 17)] {
        let r = prose(&unit.repeat(n));
        assert_eq!(r.repeats.len(), 1, "{unit}: {:?}", r.repeats);
        assert_eq!(r.repeats[0].text, unit);
        assert_eq!(r.repeats[0].hits.len(), n);
    }
    for (input, term) in [
        ("どんどん進む。どんどん走る。", "どんどん"),
        ("行ったり来たり、行ったり来たり。", "行ったり来たり"),
        ("もっともっと進め。もっともっと速く。", "もっともっと"),
    ] {
        assert!(prose(input).repeats.iter().any(|r| r.text == term && r.hits.len() == 2));
    }
}

#[test]
fn explicit_ruby_can_veto_a_reading_without_changing_base_text_or_byte_locations() {
    let r = prose(
        "恐縮の体《てい》である。身体《からだ》が重い。｜体《たい》を捻る。\
         「自分の体《からだ》で試した。｜体《ボディ》は軽い」\n\
         体が冷える。からだを拭いた。｜身体《しんたい》を鍛える。\n\
         ｜一言《いちごん》もない。一言《ひとこと》だけ。｜一人《いちにん》と一人《ひとり》。\n\
         道を行《い》った。試験を行《おこな》った。",
    );
    assert_eq!(counts(&r, "からだ"), [1, 2, 1, 0]);
    assert_eq!(counts(&r, "ひとこと"), [0, 1, 0]);
    assert_eq!(counts(&r, "ひとり"), [0, 1, 0, 0]);
    assert_eq!(counts(&r, "おこなう"), [0, 1, 0]);
    let body = r.spellings.iter().find(|g| g.label == "からだ").unwrap();
    let hits = &body.forms[1].hits;
    assert!(hits[0].quoted);
    assert!(!hits[1].quoted);
    assert!(hits.iter().all(|&h| at(&r, h) == "体"));
    assert_eq!(r.scenes[0].doc.para(0).text, "恐縮の体である。身体が重い。体を捻る。「自分の体で試した。体は軽い」");
    let plain = prose(&r.scenes[0].doc.plain_text());
    assert_eq!(plain.narration.letters, r.narration.letters);
    assert_eq!(plain.dialogue.letters, r.dialogue.letters);
    let custom = analyze(
        book(&["体《てい》と姿。"]),
        &Settings { groups: vec![vec!["体".into(), "姿".into()]], ..Settings::default() },
        "",
    )
    .unwrap();
    assert_eq!(counts(&custom, "体"), [1, 1]);
}

#[test]
fn compare_grammatical_uses_not_competing_senses() {
    let r = prose(
        "手紙を下さい。待ってください。待って下さい。酒を飲んだ事がない。酒を飲んだことがない。調査を行った。学校へ行った。調査を行なった。",
    );
    assert_eq!(counts(&r, "ください・補助"), [1, 1]);
    assert_eq!(counts(&r, "ください・動詞"), [0, 1]);
    assert_eq!(counts(&r, "こと・形式名詞"), [1, 1]);
    assert_eq!(counts(&r, "おこなう"), [0, 1, 1]);
}

#[test]
fn a_joined_ka_before_a_pronoun_or_mimetic_is_not_always_a_question() {
    let r = prose(
        "来ると、なぜかわたしも笑った。なぜかため息をついた。何故かすき焼を頼んだ。\
                   今回はなぜかぶるりと震えた。見るが、なぜかすいっと消えた。\
                   勝つことはなぜかできた。彼女とは何故か話せる。\
                   なぜかぶるのか。なぜかしら。なぜかえるの？　なぜかと聞いた。",
    );
    assert_eq!(counts(&r, "なぜか"), [5, 2]);
    assert!(!r.words.iter().any(|w| matches!(w.text.as_str(), "かわたし" | "かため息" | "かぶるり")));
}

#[test]
fn interrogative_why_and_adverb_are_not_one_bucket() {
    let r = prose(
        "来ないのは何故か、誰も知らない。それはなぜか。なぜかというと、明日が休みだから。なぜかしら。なぜか胸が痛んだ。",
    );
    assert_eq!(counts(&r, "なぜか"), [1, 0]);
    assert_eq!(counts(&r, "なぜ"), [3, 1]);
}

#[test]
fn separate_indirect_questions_and_keep_unambiguous_adverbs_in_running_prose() {
    let r = prose(
        "それはなぜか懐かしい。何故か雨の匂いがした。なぜか分からない。何故か知らないが、彼がいた。それはなぜか。",
    );
    assert_eq!(counts(&r, "なぜか"), [1, 1]);
    let g = r.spellings.iter().find(|g| g.label == "なぜか").unwrap();
    assert_eq!(g.uncertain.len(), 2);
    let r = prose("言ったことは忘れない。言った事は忘れない。食事は忘れた。あの日のことを話した。");
    assert_eq!(counts(&r, "こと・形式名詞"), [1, 1]);
}

#[test]
fn protects_distinctive_adverbs_and_echoes_in_hiragana_runs() {
    let r = prose(
        "風はまるでけむりのようだ。もうまるで違った。いつかぼんやりした光が見えた。ぼんやりふだんの仕事を思う。がたがたがたがたふるえた。始まるでしょう。集まるでしょう。",
    );
    for (word, n) in [("ぼんやり", 2), ("まるで", 2), ("がたがたがたがた", 1)] {
        assert_eq!(r.words.iter().filter(|w| w.text == word).map(|w| w.hits.len()).sum::<usize>(), n, "{word}");
    }
    assert_eq!(counts(&r, "いつか"), [1, 0]);
}

#[test]
fn memory_in_polite_and_literary_speech_is_not_a_sensation_or_a_familiar_face() {
    let r = prose(
        "よく憶えていらっしゃいましたね。まだ覚えて居る。おぼえておられますか。\
        寒気を覚えていらっしゃる。泳ぎ方を憶えて居る。\
        見覚えがある。見憶えのある人。みおぼえはない。",
    );
    assert_eq!(counts(&r, "おぼえる・記憶"), [1, 1, 1]);
    let g = r.spellings.iter().find(|g| g.label == "おぼえる・記憶").unwrap();
    assert_eq!(at(&r, g.forms[2].hits[0]), "憶えていらっしゃいました");
    assert!(g.uncertain.is_empty());
    assert_eq!(counts(&r, "見覚え"), [1, 1, 1]);
}

#[test]
fn remember_is_not_feel_learn_or_take_a_liking() {
    let r = prose(
        "彼が笑ったのを覚えている。どこで会ったか憶えていない。興味を覚えた。酒の味を覚えた。酒を飲むことを覚えた。名前をまだ覚えている。",
    );
    assert_eq!(counts(&r, "おぼえる・記憶"), [0, 2, 1]);
}

#[test]
fn compare_kanji_choices_under_local_object_cues() {
    let r = prose(
        "映画を観る。夢を見る。映画を見た。鐘の音を聞いた。「どこ？」と聞いた。「いつ？」と訊いた。無理だと思った。故郷を思った。故郷を想った。犯人を探す。犯人を捜す。",
    );
    assert_eq!(counts(&r, "みる・鑑賞"), [1, 1]);
    assert_eq!(counts(&r, "きく・質問"), [1, 1]);
    assert_eq!(counts(&r, "おもう・追想"), [1, 1]);
    assert_eq!(counts(&r, "さがす・捜索"), [1, 1]);
}

#[test]
fn inflections_and_plural_suffixes_do_not_create_independent_groups() {
    let r = prose(
        "子供が泣いた。子どもたちが笑った。嬉しかった。うれしくて泣いた。彼に気付かれた。気づいていなかった。覚えられない。名前を憶えられなかった。",
    );
    assert_eq!(counts(&r, "こども"), [0, 1, 1]);
    assert_eq!(counts(&r, "うれしい"), [1, 1]);
    assert_eq!(counts(&r, "気づく"), [1, 1]);
    assert_eq!(counts(&r, "おぼえる・記憶"), [0, 0, 1]);
}

#[test]
fn short_and_polite_modal_endings_stay_in_their_own_spelling_family() {
    let r = prose(
        "雨が降るかもしれぬ。春かも知れん。噂かも知れませぬ。行くかも知れねえ。\
         雪ではないかも知れない。見事な観察であるかも知れないけだし彼は天才だ。\
         彼に違いありません。きみにちがいございません。春に違いなかろう。\
         床の横に違い棚がある。どこの馬の骨かも知れぬ男。どこの馬の骨かも知れない男。\
         これは雪ではないか。よいではないか。",
    );
    assert_eq!(counts(&r, "かもしれない"), [1, 5]);
    assert_eq!(crutches(&r, "かもしれない").len(), 6);
    assert_eq!(counts(&r, "に違いない"), [2, 1]);
    assert_eq!(crutches(&r, "ではないか").len(), 2);
}

#[test]
fn adjective_appearance_degree_and_colloquial_links_are_not_arbitrary_stems() {
    let r = prose(
        "うれしそうだ。嬉しそうに笑った。嬉しくってたまらない。\
         淋しくって。寂しさがつのる。寂しそうだ。かわいい。かわいそうに。可愛そうに。\
         可哀そうだ。悲しみの中の楽しみ。話しそう。永遠の楽しみ。",
    );
    assert_eq!(counts(&r, "うれしい"), [1, 2]);
    assert_eq!(counts(&r, "さびしい"), [0, 0, 2, 1]);
    assert_eq!(counts(&r, "かわいい"), [1, 0, 0]);
    assert!(!r.spellings.iter().any(|g| matches!(g.label.as_str(), "かなしい" | "楽しい")));
}

#[test]
fn evaluations_of_people_are_not_ordinary_abilities_or_objects() {
    let r = prose(
        "よくできた人物だ。なんて出来た子だ。なかなか出来る人だ。あれはできた王だ。\
        走ることができる人だ。信用できる人物に頼む。海に出来た島。よく出来た人形。\
        飛んできた子だ。できるだけ走る。",
    );
    assert_eq!(counts(&r, "できる・人物評"), [2, 2]);
    assert_eq!(counts(&r, "できる"), [3, 2]);
    let s = Settings { groups: vec![vec!["できる".to_owned(), "出来る".to_owned()]], ..Settings::default() };
    let custom = analyze(book(&["できる人だ。出来る人だ。"]), &s, "").unwrap();
    assert_eq!(counts(&custom, "できる"), [1, 1]);
    assert!(custom.spellings.iter().all(|g| g.label != "できる・人物評"));
}

#[test]
fn compounds_and_idioms_are_not_free_standing_spelling_choices() {
    let r = prose(
        "顔かたちが違う。そのかたちが違う。形を比べる。祝い事がある。願い事がある。よいことがある。良い事がある。\
        今年度の予定。今時の店。今の私。今も。いまは。皆知っている。皆で行く。｜皆《かい》の音。\
        体のいい理由だ。体の良い方便だ。学生という体で座った。親友という体を保つ。彼の体たらく。\
        体の奥だ。体を温める。身体を鍛える。",
    );
    assert_eq!(counts(&r, "かたち"), [1, 1]);
    assert_eq!(counts(&r, "こと・形式名詞"), [1, 1]);
    assert_eq!(counts(&r, "いま"), [1, 2]);
    assert_eq!(counts(&r, "みんな"), [0, 0, 2]);
    assert_eq!(counts(&r, "からだ"), [0, 2, 1, 0]);
}

#[test]
fn honorific_requests_keep_their_verb_and_contracted_memory_cues() {
    let r = prose(
        "御注意ください。御確認下さい。御用心ください。御容赦ください。お待ちください。ご覧下さい。\
        御菓子をください。御茶を私にください。水を下さい。御飯ください。\
        覚えてません。憶えてます。おぼえてました。寒気を覚えてます。",
    );
    assert_eq!(counts(&r, "ください・補助"), [4, 2]);
    assert_eq!(counts(&r, "ください・動詞"), [2, 1]);
    assert_eq!(r.spellings.iter().find(|g| g.label == "ください・補助").unwrap().uncertain.len(), 1);
    assert_eq!(counts(&r, "おぼえる・記憶"), [1, 1, 1]);
    for word in ["覚えてません", "憶えてます", "おぼえてました"] {
        assert!(r.words.iter().any(|w| w.text == word && w.base == "おぼえる・記憶"), "{word}");
    }
}

#[test]
fn older_okurigana_and_ability_forms_need_a_full_word() {
    let r = prose(
        "何があるか分らない。訳が分った。分りませぬ。分りゃいい。分るまで待つ。\
         分らん。分からん。わからん。袂を分った。肉が分れた。三分間歩いた。\
         保証が出来ん。出来ねえ。出来そうだ。できましょう。出来まい。出来べきはずだ。\
         出来っこない。出来なくって。出来事。出来上がった。飛んできそう。泳いできた。",
    );
    assert_eq!(counts(&r, "わかる"), [1, 1, 0, 0, 6]);
    assert_eq!(counts(&r, "できる"), [1, 7]);
}

#[test]
fn a_first_experience_is_not_starting_an_action() {
    let r = prose(
        "この時始めて気がついた。今始めて見た。彼は始めてだ。そこで始めて分かった。\
         初めて話した。はじめて見た。白み初めて来た。夜が明け始めて、雪も降り始めていた。\
         稽古を始めて三年。仕事をはじめてみよう。「はい」と始めて「失礼」と終える。始めてください。",
    );
    assert_eq!(counts(&r, "はじめて"), [1, 1, 4]);
}

#[test]
fn movement_and_hearing_keep_ambiguous_experiences_out_of_the_comparison() {
    let r = prose(
        "行ってくるよ。行った先で会う。行って戻る。式を行ってくる。調査を行ってみる。\
        検査は行ってください。調査は行ってみる。名前を聞いたことはない。彼に名前を聞いた。道を訊いた。",
    );
    assert_eq!(counts(&r, "おこなう"), [0, 2, 0]);
    let pending = |label| r.spellings.iter().find(|g| g.label == label).unwrap().uncertain.len();
    assert_eq!(pending("おこなう"), 2);
    assert_eq!(counts(&r, "きく・質問"), [1, 1]);
    assert_eq!(pending("きく・質問"), 1);
}

#[test]
fn going_is_not_conducting_or_speaking() {
    let r = prose(
        "学校へ行った。買い物に行ってくる。海にいった。車でいって。葬儀を行なった。式をおこなった。太郎はそういった。",
    );
    assert_eq!(counts(&r, "おこなう"), [1, 0, 1]);
    assert_eq!(counts(&r, "いう・発言"), [1, 0, 0]);
}

#[test]
fn routes_are_not_activities_even_with_wo() {
    let r = prose(
        "細い道を行った。藪の間を行ったり岩場に入ったり。野を行ったり来たりした。夜の街道を行った。家へ行った。駅から行ってきた。調査を行った。調査を行っている。儀式を行った。報道を行った。式を行なった。会議をおこなった。",
    );
    assert_eq!(counts(&r, "おこなう"), [1, 4, 1]);
}

#[test]
fn recall_without_an_object_but_not_a_present_sensation() {
    let r = prose(
        "お前もよく覚えている。少しも憶えていない。まだおぼえてる。判然とは覚えていません。覚えていてください。したのを私はまだ覚えています。\
         寒気を覚えている。泳ぎ方を覚えている。足の竦むのをおぼえた。心が緩んでいるのを覚えた。習い覚えた。満足を覚えた。見よげに覚えて、笑った。",
    );
    assert_eq!(counts(&r, "おぼえる・記憶"), [1, 4, 1]);
}

#[test]
fn context_checks_at_auxiliary_boundaries_and_after_interjections() {
    let r = prose(
        "ああほんとうに風が強い。本当だ。庭から飛んできた。海で泳いできた。完成した。ついにできた。準備が出来た。",
    );
    assert_eq!(counts(&r, "ほんとう"), [1, 1]);
    assert_eq!(counts(&r, "できる"), [1, 1]);
    let r = prose("「はい」と云った。「いいえ」と言った。夢というもの。夢と云うもの。");
    assert_eq!(counts(&r, "いう・発言"), [0, 1, 1]);
    assert_eq!(counts(&r, "いう・説明"), [1, 0, 1]);
}

#[test]
fn polite_fragments_and_volitional_endings_are_not_index_readings() {
    let r=analyze(book(&["昔の話でした。私の弟子だ。新しい仕事でございます。どうしましょう。今度こそやってやろう。この野郎。彼は取った。席をとった。"]),&Settings::default(),
        "でし\t弟子\nやろう\t野郎\nとっ\t取っ\n").unwrap();
    assert!(!r.spellings.iter().any(|g| g.source == "dictionary"));
    assert!(
        !r.words
            .iter()
            .any(|w| matches!(w.text.as_str(), "ござい" | "ましょう" | "やろう" | "でし") && w.hidden.is_none())
    );
    assert!(r.words.iter().any(|w| w.text == "ございます" && w.hidden == Some("common")));
}

#[test]
fn speech_contractions_keep_their_ending() {
    let r = prose("名前を覚えてる。名前を憶えてた。名前をおぼえてない。");
    assert_eq!(counts(&r, "おぼえる・記憶"), [1, 1, 1]);
    let g = r.spellings.iter().find(|g| g.label == "おぼえる・記憶").unwrap();
    assert_eq!(g.forms.iter().map(|f| at(&r, f.hits[0])).collect::<Vec<_>>(), ["おぼえてない", "覚えてる", "憶えてた"]);
}

#[test]
fn memory_only_not_feeling_or_skill() {
    let r = prose(
        "君の名前を覚えている。彼の名前を憶えている。寒気を覚えた。泳ぎ方を覚えた。妙な違和感を覚えた。もう覚えた。",
    );
    assert_eq!(counts(&r, "おぼえる・記憶"), [0, 1, 1]);
    let g = r.spellings.iter().find(|g| g.label == "おぼえる・記憶").unwrap();
    assert_eq!(g.uncertain.len(), 1);
    assert_eq!(at(&r, g.forms[2].hits[0]), "憶えている");
    assert_eq!(at(&r, g.uncertain[0]), "覚えた");
}

#[test]
fn three_way_groups_and_inflection() {
    let r = prose(
        "こどもが笑う。子どもが走る。子供が泣く。式を行なう。式をおこなう。式を行う。意味がわかった。意味が分かった。",
    );
    assert_eq!(counts(&r, "こども"), [1, 1, 1]);
    assert_eq!(counts(&r, "おこなう"), [1, 1, 1]);
    assert_eq!(counts(&r, "わかる"), [1, 1, 0, 0, 0]);
}

#[test]
fn custom_spellings_do_not_cut_into_compounds_or_longer_comparisons() {
    let settings = Settings { groups: vec![vec!["物".into(), "もの".into()]], ..Settings::default() };
    let text = "動物。荷物。物語。ものがたり。ものすごい。物を買う。ものを買う。";
    let r = analyze(book(&[text]), &settings, "").unwrap();
    assert_eq!(counts(&r, "物"), [1, 1]);
    assert_eq!(counts(&r, "ものがたり"), [1, 1]);
    for noun in ["動物", "荷物"] {
        assert!(r.words.iter().any(|word| word.text == noun && word.hits.len() == 1), "{noun}");
    }
    assert!(!r.repeats.iter().any(|repeat| repeat.text == "物" || repeat.text == "もの"));
}

#[test]
fn a_kana_name_does_not_hide_a_longer_spelling() {
    let mut b = book(&["はるか遠く。遥か遠く。はるが来た。はるくんに会った。"]);
    b.names.push("はる".into());
    let r = analyze(b, &Settings::default(), "").unwrap();
    assert_eq!(counts(&r, "はるか"), [1, 1, 0]);
    let name = r.words.iter().find(|w| w.text == "はる" && w.hidden == Some("name")).unwrap();
    assert_eq!(name.hits.len(), 2);
    assert_eq!(name.hits[0].start as usize, "はるか遠く。遥か遠く。".len());
    assert_eq!(name.hits[1].start as usize, "はるか遠く。遥か遠く。はるが来た。".len());
}

#[test]
fn custom_fantasy_words_and_name_protection() {
    let mut b = book(&["霜綴術を使う。霜つづり術を使う。ルネフィアの都。ルネフィアの港。"]);
    b.names = vec!["ルネフィア".into()];
    let settings = Settings { groups: vec![vec!["霜綴術".into(), "霜つづり術".into()]], ..Settings::default() };
    let r = analyze(b, &settings, "").unwrap();
    assert_eq!(counts(&r, "霜綴術"), [1, 1]);
    assert!(r.words.iter().any(|w| w.text == "ルネフィア" && w.hidden == Some("name") && w.hits.len() == 2));
    assert!(!r.repeats.iter().any(|v| v.text.contains("ルネ")));
}

#[test]
fn novel_terms_cross_scene_boundaries_without_becoming_approved_names() {
    let b = book(&[
        "僕は霜綴術を習った。ミル・フィーナの書だ。",
        "霜綴術が光る。ミル・フィーナが来た。",
        "「霜綴術？　ミル・フィーナの？」",
    ]);
    let r = analyze(b, &Settings::default(), "").unwrap();
    assert_eq!(r.terms.len(), 2);
    for term in &r.terms {
        assert!(matches!(term.text.as_str(), "霜綴術" | "ミル・フィーナ"));
        assert_eq!(term.hits.len(), 3);
        assert!(term.hits.iter().all(|&h| at(&r, h) == term.text));
    }
    assert!(!r.words.iter().any(|w| w.hidden == Some("name")));
    let mut b = book(&["ミル・フィーナ。ミル・フィーナ。ミル・フィーナ。"]);
    b.names.push("フィーナ".into());
    assert!(analyze(b, &Settings::default(), "").unwrap().terms.is_empty());
}

#[test]
fn whole_katakana_and_standalone_echoes_survive_context_and_particles() {
    let r = prose(
        "カムパネルラも言った。あのカムパネルラだ。「カムパネルラ！」\n「うわあ。」がたがたがたがた。\nがたがたがたがた。",
    );
    for (text, count) in [("カムパネルラ", 3), ("がたがたがたがた", 2)] {
        let w = r.words.iter().find(|w| w.text == text).unwrap();
        assert_eq!(w.hidden, None);
        assert_eq!(w.hits.len(), count);
        assert!(w.hits.iter().all(|&h| at(&r, h) == text));
    }
    assert!(!r.words.iter().any(|w| w.text == "カム" || w.text == "パネルラ"));
    assert!(r.repeats.iter().any(|r| r.text == "がたがたがたがた"));
}

#[test]
fn mixed_and_short_recurring_terms_can_be_promoted_even_inside_compounds() {
    let b = book(&[
        "赤シャツに会う。赤シャツが去る。赤シャツが来た。新赤シャツ時代だ。\n李徴は語る。李徴を待つ。李徴がいる。李徴先生だ。",
    ]);
    let terms = analyze(b, &Settings::default(), "").unwrap().terms;
    for term in ["赤シャツ", "李徴"] {
        let t = terms.iter().find(|t| t.text == term).unwrap_or_else(|| panic!("Missing {term} in {terms:?}"));
        assert_eq!(t.hits.len(), 3);
    }
    let settings = Settings { phrases: vec!["赤シャツ".into(), "李徴".into()], ..Settings::default() };
    let tracked =
        analyze(book(&["赤シャツに会う。新赤シャツ時代だ。李徴は語る。李徴先生だ。"]), &settings, "").unwrap();
    for term in ["赤シャツ", "李徴"] {
        let w = tracked.words.iter().find(|w| w.text == term).unwrap();
        assert_eq!(w.hits.len(), 2);
    }
}

#[test]
fn kanji_terms_can_begin_with_numbers_but_not_just_dates_and_units() {
    let terms = ["二十面相", "六郎氏", "千束町", "二宮巡査", "弐師将軍", "万年筆", "一角獣", "十字架", "三味線"];
    let noise = [
        "十一月",
        "十二月十日",
        "三時間",
        "二百万円",
        "三分間",
        "十年前",
        "三丁目",
        "三十分",
        "二十世紀",
        "一九八四年",
        "五年生",
        "二時間目",
    ];
    let text = terms.iter().chain(&noise).map(|t| format!("{t}。")).collect::<String>().repeat(3);
    let r = prose(&text);
    for term in terms {
        assert!(r.terms.iter().any(|w| w.text == term && w.hits.len() == 3), "{term}");
    }
    assert!(!r.terms.iter().any(|w| noise.contains(&w.text.as_str())));
    let protected =
        analyze(book(&[&text]), &Settings { names: vec!["二十面相".into()], ..Settings::default() }, "").unwrap();
    assert!(!protected.terms.iter().any(|w| w.text == "二十面相"));
    assert!(!protected.words.iter().any(|w| w.text == "面" || w.text == "相"));
}

#[test]
fn terms_do_not_end_in_the_middle_of_a_word_or_strip_an_honorific() {
    let r = prose(
        "見慣れた顔、見慣れない鼻、見慣れている。お客様と、お客様へ、お客様は。\
         私達は、私達の、私達に。彼等と彼等と彼等。彼等はそこにいた。\
         一軒置いて、一軒置いて、一軒置いて。虎狩。虎狩を。虎狩りを。\
         二重廻しを脱ぐ。二重廻しの袖。二重廻しを羽織る。\
         古本屋がある。古本屋の前。古本屋へ行く。お風呂場と風呂場とお風呂場。",
    );
    for bad in ["見慣", "客様", "私達", "彼等", "一軒置", "虎狩", "二重廻"] {
        assert!(!r.terms.iter().any(|t| t.text == bad), "{bad}");
    }
    for good in ["古本屋", "風呂場", "お客様", "二重廻し"] {
        let t = r.terms.iter().find(|t| t.text == good).unwrap_or_else(|| panic!("Missing {good} in {:?}", r.terms));
        assert_eq!(t.hits.len(), 3);
        assert!(t.hits.iter().all(|&h| at(&r, h) == good));
    }
}

#[test]
fn kana_fatigue_does_not_merge_into_tsuku_or_break_transitive_passives() {
    let r = prose(
        "走ってつかれて水を飲んだ。話すのもつかれる。壁についた。嘘をつかれた。\
         つい走った。犬殺しにやられる。私どもの店。私どもの店。私どもの店。",
    );
    let total = |base| r.words.iter().filter(|w| w.base == base).map(|w| w.hits.len()).sum::<usize>();
    assert_eq!(total("つかれる"), 2);
    assert_eq!(total("つく"), 2);
    assert_eq!(total("やる"), 1);
    assert_eq!(crutches(&r, "つい"), ["つい"]);
    assert!(!r.words.iter().any(|w| w.text == "ども" && w.hidden.is_none()));
    assert!(!r.repeats.iter().any(|t| t.text == "どもの店"));
}

#[test]
fn kana_candidates_only_compare_observed_unprotected_terms() {
    let r =
        prose("ルネフィアの都。ルネフイアの町。アルヴェインを出る。アルベインに着く。コンピューター。コンピュータ。");
    let g = r.spellings.iter().filter(|g| g.source == "katakana").collect::<Vec<_>>();
    assert_eq!(g.len(), 2);
    assert!(g.iter().flat_map(|g| &g.forms).all(|f| f.hits.len() == 1 && at(&r, f.hits[0]) == f.text));
    assert_eq!(counts(&r, "コンピューター"), [1, 1]);
    assert!(prose("カラー。カラ。カレー。カレ。").spellings.is_empty());
}

#[test]
fn chosen_pack_must_contain_valid_groups_before_scanning() {
    assert_eq!(validate_pack("\u{feff}さくら\t桜\r\n\nつき\t月\n").unwrap(), 2);
    for pack in ["", "\u{feff}\n", "春\t春\n", "月\tつき\n春", "色\t\n", "季\0節\tきせつ"] {
        assert!(validate_pack(pack).is_err());
    }
}

#[test]
fn optional_pack_needs_two_observed_forms_and_cannot_override_reviewed_sets() {
    let r =
        analyze(book(&["さくら。桜。子ども。こども。"]), &Settings::default(), "さくら\t桜\nこども\t子供\nつき\t月\n")
            .unwrap();
    assert_eq!(counts(&r, "さくら"), [1, 1]);
    assert_eq!(counts(&r, "こども"), [1, 1, 0]);
    assert_eq!(r.spellings.iter().filter(|g| g.source == "dictionary").count(), 1);
    let r = analyze(book(&["あす。明日。あした。"]), &Settings::default(), "あす\t明日\nあした\t明日\n").unwrap();
    assert!(r.spellings.iter().all(|g| g.source != "dictionary"));
    assert!(analyze(book(&["春"]), &Settings::default(), "春\t春\n").is_err());
}

#[test]
fn thresholds_and_group_collisions_are_validated() {
    for settings in [
        Settings { groups: vec![vec!["春".into(), "春".into()]], ..Settings::default() },
        Settings { ending_run: 1, ..Settings::default() },
        Settings { min_repeats: 1, ..Settings::default() },
    ] {
        assert!(analyze(book(&["春"]), &settings, "").is_err());
    }
}

#[test]
fn style_filter_prefers_tics_and_writers_watchwords_to_character_names() {
    let settings = Settings { phrases: vec!["雨を呼ぶ".into()], ..Settings::default() };
    let r = analyze(
        book(&["マリアがふと振り向いた。何故か、雨を呼ぶ気がした。ところが、マリアはなぜか黙った。"]),
        &settings,
        "",
    )
    .unwrap();
    let watched: Vec<_> = r.words.iter().filter(|w| w.style).map(|w| w.text.as_str()).collect();
    for word in ["ふと", "振り向いた", "なぜか", "何故か", "雨を呼ぶ", "気がした", "ところが"]
    {
        assert!(watched.contains(&word), "Missed {word}: {watched:?}");
    }
    assert!(!watched.contains(&"マリア"));
    assert!(!watched.contains(&"が"));
}

#[test]
fn phrase_filter_finds_motifs_without_long_single_names() {
    let r = prose("カムパネルラの臆病な自尊心と尊大な羞恥心。カムパネルラは尊大な羞恥心も臆病な自尊心も捨てた。");
    for phrase in ["臆病な自尊心", "尊大な羞恥心"] {
        assert!(r.repeats.iter().any(|v| v.phrase && v.text == phrase), "{:?}", r.repeats);
    }
    assert!(r.repeats.iter().any(|v| !v.phrase && v.text == "カムパネルラ"));
}

#[test]
fn style_labels_are_unique_and_observable() {
    let list: Vec<_> = include_str!("../data/style.txt").split_whitespace().collect();
    let r = prose(&list.join("\n"));
    let mut seen = std::collections::HashSet::new();
    for word in list {
        assert!(seen.insert(word), "Duplicate style label {word}");
        assert!(r.words.iter().any(|w| w.style && w.base == word && w.hidden.is_none()), "Unreachable {word}");
    }
}

#[test]
fn vocabulary_entries_are_reachable_and_not_stop_words() {
    use std::collections::HashSet;
    let phrases = include_str!("../data/phrases.txt");
    let common: HashSet<_> = include_str!("../data/common.txt").split_whitespace().collect();
    let mut used = HashSet::new();
    let mut samples = Vec::new();
    for line in phrases.lines() {
        let base = line.split_whitespace().next().unwrap();
        for word in line.split_whitespace() {
            assert!(used.insert(word), "Duplicate phrase {word}");
            assert!(!common.contains(word), "Unreachable phrase {word}");
            samples.push((word, base));
        }
    }
    let text = samples.iter().map(|&(word, _)| word).collect::<Vec<_>>().join("\n");
    let r = prose(&text);
    let missing = samples
        .iter()
        .filter(|&&(word, base)| {
            !r.words.iter().any(|w| w.text == word && w.base == base && w.hidden.is_none() && w.style)
        })
        .collect::<Vec<_>>();
    assert!(missing.is_empty(), "Unreachable: {missing:?}");
}

#[test]
fn every_authored_variant_has_a_single_family_and_an_observable_surface() {
    let mut used = std::collections::HashSet::new();
    let mut examples = Vec::new();
    for line in include_str!("../data/variants.txt").lines() {
        let forms = line.split_whitespace().filter(|w| !matches!(*w, "v1" | "v5" | "adj")).collect::<Vec<_>>();
        assert!(forms.len() >= 2, "{line}");
        for form in forms {
            assert!(used.insert(form), "Duplicate variant: {form}");
            examples.push(if form == "一体" { "一体？" } else { form });
        }
    }
    let r = prose(&examples.join("\n"));
    let observed = r
        .spellings
        .iter()
        .flat_map(|g| g.forms.iter())
        .filter(|f| f.hits.len() == 1)
        .map(|f| f.text.as_str())
        .collect();
    assert_eq!(used.difference(&observed).collect::<Vec<_>>(), Vec::<&&str>::new());
}
