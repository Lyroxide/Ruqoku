use proptest::prelude::*;

use super::*;
use crate::buffer::Buffer;
use crate::history::Sequence;
use crate::{notation, text};

fn compare(before: &str, after: &str) -> Comparison {
    diff(&notation::read_document(before), &notation::read_document(after))
}

fn rows(c: &Comparison) -> Vec<String> {
    let text = |m: &Marked, i: usize| notation::write_paragraph(m.doc.para(i));
    let show = |row: &Row| match row {
        Row::Same { old, .. } => format!("= {}", text(c.old(), *old)),
        Row::Changed { old, new, .. } => format!("~ {} | {}", text(c.old(), *old), text(c.new(), *new)),
        Row::Removed { old } => format!("< {}", text(c.old(), *old)),
        Row::Added { new } => format!("> {}", text(c.new(), *new)),
    };
    c.rows().iter().map(show).collect()
}

fn show(m: &Marked) -> Vec<String> {
    let paragraph = |(i, p): (usize, &Arc<Paragraph>)| {
        let (mut out, mut at) = (String::new(), 0);
        for mark in m.marks.iter().filter(|mark| mark.para == i) {
            let (open, close) = if mark.kind == MarkKind::Deleted { ("[-", "-]") } else { ("{+", "+}") };
            match &mark.extent {
                Extent::Paragraph => out = format!("{} ", &open[1..]),
                Extent::Range(r) => {
                    out += &notation::write_paragraph(&p.slice(at..r.start));
                    out += &format!("{open}{}{close}", notation::write_paragraph(&p.slice(r.clone())));
                    at = r.end;
                }
            }
        }
        out + &notation::write_paragraph(&p.slice(at..p.len()))
    };
    m.doc.paragraphs().iter().enumerate().map(paragraph).collect()
}

fn without(m: &Marked, kind: MarkKind) -> Document {
    let mut paras = Vec::new();
    for (i, p) in m.doc.paragraphs().iter().enumerate() {
        let marks: Vec<&Mark> = m.marks.iter().filter(|mark| mark.para == i && mark.kind == kind).collect();
        if marks.iter().any(|mark| mark.extent == Extent::Paragraph) {
            continue;
        }
        let (mut text, mut spans, mut at) = (String::new(), Vec::new(), 0);
        let mut keep = |range: Range<usize>| {
            let piece = p.slice(range);
            spans.extend(piece.spans.into_iter().map(|s| Span::new(s.start + text.len(), s.end + text.len(), s.kind)));
            text.push_str(&piece.text);
        };
        for mark in marks {
            if let Extent::Range(r) = &mark.extent {
                keep(at..r.start);
                at = r.end;
            }
        }
        keep(at..p.len());
        paras.push(Paragraph::with_spans(text, spans));
    }
    Document::from_paragraphs(paras)
}

fn distinct_kanji(i: usize) -> String {
    (0..12).filter_map(|k| char::from_u32((0x4E00 + i * 12 + k) as u32)).collect()
}

#[test]
fn the_same_text_has_no_changes() {
    let c = compare("吾輩は猫である。\n\n名前はまだ無い。", "吾輩は猫である。\n\n名前はまだ無い。");
    assert_eq!(rows(&c), ["= 吾輩は猫である。", "= ", "= 名前はまだ無い。"]);
    assert_eq!(c.changes(), 0);
    assert_eq!(show(c.inline()), ["吾輩は猫である。", "", "名前はまだ無い。"]);
}

#[test]
fn restore_change_keeps_other_edits_and_takes_one_undo_step() {
    let c = compare(
        "｜朝《あさ》の光が部屋に差し込み、彼女は《《ゆっくり》》と目を開けた。",
        "｜朝《あした》の光が部屋に差し込み、彼女は《《ゆっくり》》と瞼を開けた。",
    );
    assert_eq!(c.changes(), 2);
    let mut draft = Buffer::new(c.new().doc.clone(), false, Sequence::new());
    assert!(c.restore_change(0, &mut draft));
    let partial = notation::read_document("｜朝《あさ》の光が部屋に差し込み、彼女は《《ゆっくり》》と瞼を開けた。");
    assert_eq!(draft.doc(), &partial);
    assert!(!c.restore_change(1, &mut draft), "the old comparison is stale, even for a span-only edit");
    assert!(diff(&c.old().doc, &partial).restore_change(0, &mut draft));
    assert_eq!(draft.doc(), &c.old().doc);
    draft.undo().unwrap();
    assert_eq!(draft.doc(), &partial);
    draft.undo().unwrap();
    assert_eq!(draft.doc(), &c.new().doc);
    draft.redo().unwrap();
    assert_eq!(draft.doc(), &partial);
}

#[test]
fn restore_change_includes_just_the_right_paragraph_breaks_and_spans() {
    for (a, b) in [
        ("そこへ行なった時のことだ。", "そこへ行った時のことだ。"),
        ("これは《《とても》》大事な話だ。", "これは《《とても大事》》な話だ。"),
        ("《《朝》》の《《光》》", "《《朝の光》》"),
        ("初め\n\n中\n最後", "中\n最後"),
        ("初め\n中\n\n最後", "初め\n中"),
        ("初め\n\n最後", "初め\n最後"),
        ("初め\n\n", "初め"),
        ("初め\n終わり", "初め\n別\n新"),
        ("｜朝《あさ》\n\n夜", "昼\n夕"),
        ("", "｜朝《あさ》"),
    ] {
        for (before, after) in [(a, b), (b, a)] {
            let c = compare(before, after);
            assert_eq!(c.changes(), 1, "{before} to {after}");
            let mut draft = Buffer::new(c.new().doc.clone(), false, Sequence::new());
            assert!(!c.restore_change(1, &mut draft));
            assert!(c.restore_change(0, &mut draft));
            assert_eq!(draft.doc(), &c.old().doc, "{before} from {after}");
            draft.undo().unwrap();
            assert_eq!(draft.doc(), &c.new().doc);
        }
    }
}

#[test]
fn a_changed_character_is_marked_in_each_text() {
    let c = compare("吾輩は猫である。", "吾輩は犬である。");
    assert_eq!(show(c.old()), ["吾輩は[-猫-]である。"]);
    assert_eq!(show(c.new()), ["吾輩は{+犬+}である。"]);
    assert_eq!(show(c.inline()), ["吾輩は[-猫-]{+犬+}である。"]);
    assert_eq!(c.changes(), 1);
}

#[test]
fn an_edited_paragraph_is_paired_with_the_one_it_was_not_the_one_in_its_place() {
    let c = compare("彼は静かに窓の外を眺めていた。", "雨が降っている。\n彼は黙って窓の外を眺めていた。");
    assert_eq!(rows(&c), ["> 雨が降っている。", "~ 彼は静かに窓の外を眺めていた。 | 彼は黙って窓の外を眺めていた。"]);
    assert_eq!(show(c.inline()), ["+ 雨が降っている。", "彼は[-静かに-]{+黙って+}窓の外を眺めていた。"]);
}

#[test]
fn blank_lines_do_not_decide_the_pairing() {
    let c = compare(
        "彼は静かに窓の外を眺めていた。\n\n風が強く吹いていた。",
        "雨が降っている。\n\n彼は黙って窓の外を眺めていた。\n\n風が弱く吹いていた。",
    );
    assert_eq!(
        rows(&c),
        [
            "> 雨が降っている。",
            "> ",
            "~ 彼は静かに窓の外を眺めていた。 | 彼は黙って窓の外を眺めていた。",
            "= ",
            "~ 風が強く吹いていた。 | 風が弱く吹いていた。",
        ]
    );
}

#[test]
fn paragraphs_with_nothing_in_common_are_removed_and_added() {
    let c = compare("吾輩は猫である。", "メロスは激怒した。");
    assert_eq!(rows(&c), ["< 吾輩は猫である。", "> メロスは激怒した。"]);
    assert_eq!(show(c.inline()), ["- 吾輩は猫である。", "+ メロスは激怒した。"]);
    assert_eq!(c.changes(), 1);

    let c = compare("", "書き出し。");
    assert_eq!(rows(&c), ["< ", "> 書き出し。"]);
}

#[test]
fn a_paragraph_that_keeps_under_a_fifth_is_removed_and_added() {
    let before = "朝の光あああ窓の外いいい風の音ううう夜の闇えええ";
    let after = "朝の光かかか窓の外ききき風の音くくく夜の闇けけけ";
    assert_eq!(rows(&compare(before, after)), [format!("< {before}"), format!("> {after}")]);
}

#[test]
fn a_rewritten_clause_is_one_change() {
    let c = compare("雨が降っていたので、傘を持って出かけた。", "雨が降りそうだったから、傘を持って出かけた。");
    assert_eq!(show(c.inline()), ["雨が降[-っていたので-]{+りそうだったから+}、傘を持って出かけた。"]);
    assert_eq!(c.changes(), 1);
}

#[test]
fn a_particle_between_two_changes_is_part_of_the_change() {
    let c = compare("彼は山で鳥を見た、と私に話してくれた。", "彼が海で魚を見た、と私に話してくれた。");
    assert_eq!(show(c.old()), ["彼[-は山で鳥-]を見た、と私に話してくれた。"]);
    assert_eq!(show(c.new()), ["彼{+が海で魚+}を見た、と私に話してくれた。"]);
    assert_eq!(c.changes(), 1);
}

#[test]
fn text_between_two_small_changes_stays_unchanged() {
    let c = compare(
        "朝の光が部屋に差し込み、彼女はゆっくりと目を開けた。",
        "朝の陽が部屋に差し込み、彼女はゆっくりと瞼を開けた。",
    );
    assert_eq!(show(c.inline()), ["朝の[-光-]{+陽+}が部屋に差し込み、彼女はゆっくりと[-目-]{+瞼+}を開けた。"]);
    assert_eq!(c.changes(), 2);

    let c = compare("そこへ行なった時のことだ。", "そこへ行った所のことだ。");
    assert_eq!(show(c.inline()), ["そこへ行[-な-]った[-時-]{+所+}のことだ。"]);
}

#[test]
fn a_phrase_kept_between_two_rewritten_clauses_stays_unchanged() {
    let c = compare("彼は駅前の喫茶店で、また、熱い珈琲を頼んだ。", "彼女は海辺の食堂で、また、冷えた麦酒を頼んだ。");
    assert_eq!(
        show(c.inline()),
        ["彼[-は駅前の喫茶店-]{+女は海辺の食堂+}で、また、[-熱い珈琲-]{+冷えた麦酒+}を頼んだ。"]
    );
    assert_eq!(c.changes(), 2);
}

#[test]
fn a_changed_reading_is_a_change_of_the_whole_ruby() {
    let c = compare("｜紫陽花《あじさい》が咲いた。", "｜紫陽花《しようか》が咲いた。");
    assert_eq!(show(c.inline()), ["[-｜紫陽花《あじさい》-]{+｜紫陽花《しようか》+}が咲いた。"]);
    assert_eq!(c.rows(), [Row::Changed { old: 0, new: 0, hunks: vec![Hunk { old: 0..9, new: 0..9 }] }]);
}

#[test]
fn an_added_ruby_is_a_change_of_its_base() {
    let c = compare("紫陽花が咲いた。", "｜紫陽花《あじさい》が咲いた。");
    assert_eq!(show(c.old()), ["[-紫陽花-]が咲いた。"]);
    assert_eq!(show(c.new()), ["{+｜紫陽花《あじさい》+}が咲いた。"]);
}

#[test]
fn changed_emphasis_is_a_change_of_the_characters_that_lost_it() {
    let c = compare("これは《《とても大事》》な話だ。", "これは《《とても》》大事な話だ。");
    assert_eq!(show(c.inline()), ["これは《《とても》》[-《《大事》》-]{+大事+}な話だ。"]);

    let c = compare("これは《《大事》》な話だ。", "これは｜大事《●》な話だ。");
    assert_eq!(show(c.inline()), ["これは[-《《大事》》-]{+｜大事《●》+}な話だ。"]);
}

#[test]
fn a_paragraph_with_every_span_changed_is_still_the_paragraph_it_was() {
    let c = compare("それは嘘だった。", "《《それは嘘だった》》。");
    assert_eq!(rows(&c), ["~ それは嘘だった。 | 《《それは嘘だった》》。"]);
    assert_eq!(show(c.inline()), ["[-それは嘘だった-]{+《《それは嘘だった》》+}。"]);

    let c = compare("｜漢字《かんじ》", "｜漢字《かじ》");
    assert_eq!(show(c.inline()), ["[-｜漢字《かんじ》-]{+｜漢字《かじ》+}"]);
}

#[test]
fn readings_added_to_several_words_are_a_change_each() {
    let c = compare("紫陽花と薔薇と向日葵が咲いた。", "｜紫陽花《あじさい》と｜薔薇《ばら》と｜向日葵《ひまわり》が咲いた。");
    assert_eq!(
        show(c.inline()),
        ["[-紫陽花-]{+｜紫陽花《あじさい》+}と[-薔薇-]{+｜薔薇《ばら》+}と[-向日葵-]{+｜向日葵《ひまわり》+}が咲いた。"]
    );
    assert_eq!(c.changes(), 3);
}

#[test]
fn a_mark_moved_to_another_copy_of_a_character_changes_both_where_they_are() {
    let c = compare("ここは《《山》》山山です。", "ここは山山《《山》》です。");
    assert_eq!(show(c.inline()), ["ここは[-《《山》》-]{+山+}山[-山-]{+《《山》》+}です。"]);
    assert_eq!(c.changes(), 2);
}

#[test]
fn removed_and_added_paragraphs_in_a_row_are_one_change() {
    let c = compare(
        "吾輩は猫である。\n名前はまだ無い。\nどこで生れたかとんと見当がつかぬ。",
        "吾輩は猫である。\nメロスは激怒した。\n必ず、かの邪智暴虐の王を除かなければならぬと決意した。\nどこで生れたかとんと見当がつかぬ。",
    );
    assert_eq!(
        show(c.inline()),
        [
            "吾輩は猫である。",
            "- 名前はまだ無い。",
            "+ メロスは激怒した。",
            "+ 必ず、かの邪智暴虐の王を除かなければならぬと決意した。",
            "どこで生れたかとんと見当がつかぬ。",
        ]
    );
    assert_eq!(c.changes(), 1);
}

#[test]
fn an_unchanged_paragraph_between_them_makes_two_changes() {
    let c = compare(
        "吾輩は猫である。\n名前はまだ無い。\nどこで生れたかとんと見当がつかぬ。",
        "メロスは激怒した。\n名前はまだ無い。\n必ず、かの邪智暴虐の王を除かなければならぬと決意した。",
    );
    assert_eq!(
        rows(&c),
        [
            "< 吾輩は猫である。",
            "> メロスは激怒した。",
            "= 名前はまだ無い。",
            "< どこで生れたかとんと見当がつかぬ。",
            "> 必ず、かの邪智暴虐の王を除かなければならぬと決意した。",
        ]
    );
    assert_eq!(c.changes(), 2);
}

#[test]
fn a_blank_line_between_two_rewritten_paragraphs_does_not_split_the_change() {
    let c = compare(
        "吾輩は猫である。\n\n名前はまだ無い。",
        "メロスは激怒した。\n\n必ず、かの邪智暴虐の王を除かなければならぬと決意した。",
    );
    assert_eq!(
        show(c.inline()),
        [
            "- 吾輩は猫である。",
            "- ",
            "- 名前はまだ無い。",
            "+ メロスは激怒した。",
            "+ ",
            "+ 必ず、かの邪智暴虐の王を除かなければならぬと決意した。",
        ]
    );
    assert_eq!(c.changes(), 1);
}

#[test]
fn a_blank_line_beside_a_removed_paragraph_stays() {
    let c = compare("吾輩は猫である。\n\n名前はまだ無い。", "\n必ず、かの邪智暴虐の王を除かなければならぬと決意した。");
    assert_eq!(
        rows(&c),
        ["< 吾輩は猫である。", "= ", "< 名前はまだ無い。", "> 必ず、かの邪智暴虐の王を除かなければならぬと決意した。"]
    );
}

#[test]
fn an_added_blank_line_is_marked_as_a_paragraph() {
    let c = compare("春はあけぼの。\n夏は夜。", "春はあけぼの。\n\n夏は夜。");
    assert_eq!(rows(&c), ["= 春はあけぼの。", "> ", "= 夏は夜。"]);
    let added = |para| Mark { para, extent: Extent::Paragraph, kind: MarkKind::Inserted, change: 0 };
    assert_eq!(c.old().marks, []);
    assert_eq!(c.new().marks, [added(1)]);
    assert_eq!(c.inline().marks, [added(1)]);
}

#[test]
fn every_change_has_a_place_in_each_text() {
    let c = compare(
        "吾輩は猫である。\nどこで生れたかとんと見当がつかぬ。",
        "メロスは激怒した。\n吾輩は犬である。\nどこで生れたか見当がつかぬ。",
    );
    assert_eq!(
        show(c.inline()),
        ["+ メロスは激怒した。", "吾輩は[-猫-]{+犬+}である。", "どこで生れたか[-とんと-]見当がつかぬ。"]
    );
    assert_eq!(c.changes(), 3);
    assert_eq!(c.old().anchors, [Pos::new(0, 0), Pos::new(0, 9), Pos::new(1, 21)]);
    assert_eq!(c.new().anchors, [Pos::new(0, 0), Pos::new(1, 9), Pos::new(2, 21)]);
    assert_eq!(c.inline().anchors, [Pos::new(0, 0), Pos::new(1, 9), Pos::new(2, 21)]);

    let part = |para, range, kind, change| Mark { para, extent: Extent::Range(range), kind, change };
    let whole = |para, kind, change| Mark { para, extent: Extent::Paragraph, kind, change };
    use MarkKind::{Deleted, Inserted};
    assert_eq!(c.old().marks, [part(0, 9..12, Deleted, 1), part(1, 21..30, Deleted, 2)]);
    assert_eq!(c.new().marks, [whole(0, Inserted, 0), part(1, 9..12, Inserted, 1)]);
    assert_eq!(
        c.inline().marks,
        [whole(0, Inserted, 0), part(1, 9..12, Deleted, 1), part(1, 12..15, Inserted, 1), part(2, 21..30, Deleted, 2)]
    );
}

#[test]
fn a_paragraph_removed_at_the_end_is_placed_at_the_end_of_the_newer_text() {
    let c = compare("春はあけぼの。\n夏は夜。", "春はあけぼの。");
    assert_eq!(rows(&c), ["= 春はあけぼの。", "< 夏は夜。"]);
    assert_eq!(c.old().anchors, [Pos::new(1, 0)]);
    assert_eq!(c.new().anchors, [Pos::new(0, 21)]);
}

#[test]
fn runs_that_would_join_into_one_character_are_not_laid_end_to_end() {
    // か and then the voicing mark alone would read が, of which half is
    // deleted and half inserted.
    let c = compare("かなしみ", "\u{3099}なしみ");
    assert_eq!(rows(&c), ["< かなしみ", "> \u{3099}なしみ"]);

    // Half a flag and then a whole one would read as another flag and a half.
    let c = compare("旗は🇯", "旗は🇯🇵");
    assert_eq!(rows(&c), ["< 旗は🇯", "> 旗は🇯🇵"]);
}

#[test]
fn every_paragraph_of_an_indented_text_is_paired_with_the_one_it_was() {
    let before: Vec<String> = (0..300).map(distinct_kanji).collect();
    let after: Vec<String> = [distinct_kanji(1000)].into_iter().chain(before.iter().map(|p| format!("　{p}"))).collect();
    let c = compare(&before.join("\n"), &after.join("\n"));
    let indented = |i| Row::Changed { old: i, new: i + 1, hunks: vec![Hunk { old: 0..0, new: 0..3 }] };
    let expected: Vec<Row> = [Row::Added { new: 0 }].into_iter().chain((0..300).map(indented)).collect();
    assert_eq!(c.rows(), expected);
    assert_eq!(c.changes(), 301);
}

#[test]
fn two_long_texts_with_nothing_in_common_are_one_change() {
    let before: Vec<String> = (0..400).map(distinct_kanji).collect();
    let after: Vec<String> = (400..800).map(distinct_kanji).collect();
    let c = compare(&before.join("\n"), &after.join("\n"));
    let expected: Vec<Row> =
        (0..400).map(|old| Row::Removed { old }).chain((0..400).map(|new| Row::Added { new })).collect();
    assert_eq!(c.rows(), expected);
    assert_eq!(c.changes(), 1);
}

#[test]
fn the_same_line_between_three_hundred_rewritten_paragraphs_still_matches() {
    let with_breaks =
        |from: usize| (from..from + 300).map(|i| format!("{}\n＊", distinct_kanji(i))).collect::<Vec<_>>().join("\n");
    let c = compare(&with_breaks(0), &with_breaks(300));
    let rewritten = |i: usize| {
        [Row::Removed { old: 2 * i }, Row::Added { new: 2 * i }, Row::Same { old: 2 * i + 1, new: 2 * i + 1 }]
    };
    let expected: Vec<Row> = (0..300).flat_map(rewritten).collect();
    assert_eq!(c.rows(), expected);
    assert_eq!(c.changes(), 300);
}

#[test]
fn six_hundred_corrections_in_one_long_paragraph_are_six_hundred_changes() {
    let kanji = |n: usize| char::from_u32(n as u32).unwrap_or('字');
    let before: String = (0..3000).map(|i| kanji(0x4E00 + i)).collect();
    let after: String = (0..3000).map(|i| kanji(if i % 5 == 2 { 0x8000 + i } else { 0x4E00 + i })).collect();
    let c = compare(&before, &after);
    let corrected = |i: usize| Hunk { old: i * 3..i * 3 + 3, new: i * 3..i * 3 + 3 };
    let hunks: Vec<Hunk> = (0..3000).filter(|i| i % 5 == 2).map(corrected).collect();
    assert_eq!(c.rows(), [Row::Changed { old: 0, new: 0, hunks }]);
    assert_eq!(c.changes(), 600);
}

fn atom() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "猫",
        "犬",
        "は",
        "が",
        "、",
        "。",
        "　",
        "｜漢字《かんじ》",
        "｜漢字《かんし》",
        "漢字",
        "《《強》》",
        "《《調》》",
        "｜強《●》",
        "強",
        "\u{3099}",
        "e\u{301}",
        "🇯",
        "🇯🇵",
        "👍🏽",
    ])
}

fn paragraph(len: std::ops::Range<usize>) -> impl Strategy<Value = Vec<&'static str>> {
    prop::collection::vec(atom(), len)
}

fn revision() -> impl Strategy<Value = (Document, Document)> {
    let edit = (0..5u8, 0..12usize, 0..4usize, paragraph(0..4));
    let added = (0..8usize, paragraph(0..12));
    (prop::collection::vec((paragraph(0..12), edit), 1..7), prop::collection::vec(added, 0..3)).prop_map(
        |(paras, added)| {
            let before: Vec<String> = paras.iter().map(|(p, _)| p.concat()).collect();
            let mut after: Vec<String> = Vec::new();
            for (p, (kind, at, len, with)) in paras {
                let mut p = p;
                match kind {
                    0 | 1 => {}
                    2 | 3 => {
                        let at = at.min(p.len());
                        p.splice(at..(at + len).min(p.len()), with);
                    }
                    _ => continue,
                }
                after.push(p.concat());
            }
            for (at, p) in added {
                after.insert(at.min(after.len()), p.concat());
            }
            (notation::read_document(&before.join("\n")), notation::read_document(&after.join("\n")))
        },
    )
}

fn counted(rows: &[Row]) -> usize {
    let (mut n, mut run) = (0, false);
    for row in rows {
        let one_sided = matches!(row, Row::Removed { .. } | Row::Added { .. });
        match row {
            Row::Changed { hunks, .. } => n += hunks.len(),
            _ if one_sided && !run => n += 1,
            _ => {}
        }
        run = one_sided;
    }
    n
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn restore_change_matches_the_marked_passage((old, new) in revision()) {
        let c = diff(&old, &new);
        let mut draft = Buffer::new(new.clone(), false, Sequence::new());
        for k in 0..c.changes() {
            let mut expected = c.inline().clone();
            for m in &mut expected.marks {
                if m.change == k {
                    m.kind = match m.kind {
                        MarkKind::Inserted => MarkKind::Deleted,
                        MarkKind::Deleted => MarkKind::Inserted,
                    };
                }
            }
            prop_assert!(c.restore_change(k, &mut draft));
            prop_assert_eq!(draft.doc(), &without(&expected, MarkKind::Deleted));
            prop_assert!(draft.undo().is_some());
            prop_assert_eq!(draft.doc(), &new);
        }
    }

    #[test]
    fn the_inline_text_holds_both_versions((old, new) in revision()) {
        let c = diff(&old, &new);
        prop_assert_eq!(&c.old().doc, &old);
        prop_assert_eq!(&c.new().doc, &new);
        prop_assert_eq!(without(c.inline(), MarkKind::Inserted), old);
        prop_assert_eq!(without(c.inline(), MarkKind::Deleted), new);
    }

    #[test]
    fn rows_hold_every_paragraph_once_and_hunks_only_what_changed((old, new) in revision()) {
        let c = diff(&old, &new);
        let (mut i, mut j) = (0, 0);
        for row in c.rows() {
            match row {
                Row::Same { old: a, new: b } => {
                    prop_assert_eq!((*a, *b), (i, j));
                    prop_assert_eq!(old.para(*a), new.para(*b));
                }
                Row::Removed { old: a } => prop_assert_eq!(*a, i),
                Row::Added { new: b } => prop_assert_eq!(*b, j),
                Row::Changed { old: a, new: b, hunks } => {
                    prop_assert_eq!((*a, *b), (i, j));
                    prop_assert!(!hunks.is_empty());
                    let (was, now) = (old.para(*a), new.para(*b));
                    let (mut done_a, mut done_b) = (0, 0);
                    for h in hunks {
                        prop_assert!(!h.old.is_empty() || !h.new.is_empty());
                        prop_assert!(done_a <= h.old.start && done_b <= h.new.start);
                        prop_assert_eq!(was.slice(done_a..h.old.start), now.slice(done_b..h.new.start));
                        prop_assert_ne!(was.slice(h.old.clone()), now.slice(h.new.clone()));
                        (done_a, done_b) = (h.old.end, h.new.end);
                    }
                    prop_assert_eq!(was.slice(done_a..was.len()), now.slice(done_b..now.len()));
                }
            }
            i += usize::from(!matches!(row, Row::Added { .. }));
            j += usize::from(!matches!(row, Row::Removed { .. }));
        }
        prop_assert_eq!((i, j), (old.len(), new.len()));
    }

    #[test]
    fn marks_and_anchors_can_be_painted_and_scrolled_to((old, new) in revision()) {
        let c = diff(&old, &new);
        prop_assert_eq!(c.changes(), counted(c.rows()));
        prop_assert_eq!(c.inline().doc.len(), c.rows().len());
        prop_assert!(c.inline().doc.check_invariants().is_ok(), "{:?}", c.inline().doc.check_invariants());
        for m in [c.old(), c.new(), c.inline()] {
            prop_assert_eq!(m.anchors.len(), c.changes());
            prop_assert!(m.anchors.is_sorted());
            for &anchor in &m.anchors {
                prop_assert_eq!(m.doc.clamp(anchor), anchor);
            }
            prop_assert!(m.marks.is_sorted_by_key(|mark| (mark.para, mark.change)));
            for mark in &m.marks {
                prop_assert!(mark.change < c.changes());
                if let Extent::Range(r) = &mark.extent {
                    let t = &m.doc.para(mark.para).text;
                    prop_assert!(r.start < r.end && r.end <= t.len());
                    prop_assert!(text::is_boundary(t, r.start) && text::is_boundary(t, r.end), "{mark:?} in {t:?}");
                }
            }
        }
    }
}
