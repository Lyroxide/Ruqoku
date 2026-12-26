use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use ruqoku_proofread::{Form, Hit, Report};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Topic {
    Spelling,
    Nearby,
    Endings,
    Habits,
    Words,
    Terms,
    Quotes,
}

impl Topic {
    pub(super) const ALL: [Self; 7] =
        [Self::Spelling, Self::Nearby, Self::Endings, Self::Habits, Self::Words, Self::Terms, Self::Quotes];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Voice {
    #[default]
    All,
    Narration,
    Dialogue,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Filter {
    pub(super) scene: Option<usize>,
    pub(super) voice: Voice,
    pub(super) as_written: bool,
    pub(super) show_hidden: bool,
    pub(super) singles: bool,
    pub(super) phrases_only: bool,
    pub(super) all_spellings: bool,
}

impl Filter {
    fn includes(self, hit: &Hit) -> bool {
        self.scene.is_none_or(|scene| hit.scene as usize == scene)
            && match self.voice {
                Voice::All => true,
                Voice::Narration => !hit.quoted,
                Voice::Dialogue => hit.quoted,
            }
    }

    fn hits(self, hits: &[Hit]) -> Vec<Hit> {
        let mut kept: Vec<_> = hits.iter().copied().filter(|h| self.includes(h)).collect();
        kept.sort_unstable_by_key(location);
        kept
    }
}

fn location(hit: &Hit) -> (u32, u32, u32, u32) {
    (hit.scene, hit.paragraph, hit.start, hit.end)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum QuoteKind {
    Unmatched,
    Continued,
    Dash,
}

#[derive(Debug)]
pub(super) enum Detail {
    Spelling { forms: Vec<Form>, source: &'static str, uncertain: Vec<Hit>, kanji: usize, split_by_voice: bool },
    Nearby { distance: u32, phrase: bool },
    Ending { past: bool },
    Word { hidden: Option<&'static str>, surface: Option<String>, forms: Vec<Form> },
    Term,
    Quote(QuoteKind),
}

#[derive(Debug)]
pub(super) struct Row {
    pub(super) label: String,
    pub(super) hits: Vec<Hit>,
    pub(super) detail: Detail,
}

impl Row {
    pub(super) fn rare_form(&self) -> Option<usize> {
        let Detail::Spelling { forms, split_by_voice: false, .. } = &self.detail else { return None };
        if forms.len() != 2 || self.hits.len() < 10 {
            return None;
        }
        forms.iter().position(|f| {
            let first = f.hits[0];
            f.hits.len() <= self.hits.len() / 10
                && f.hits.iter().all(|h| h.scene == first.scene && h.paragraph == first.paragraph)
        })
    }
}

pub(super) struct Index {
    pub(super) ignored: HashSet<String>,
    spelling: Vec<Row>,
    nearby: Vec<Row>,
    endings: Vec<Row>,
    habits: Vec<Row>,
    words: Vec<Row>,
    terms: Vec<Row>,
    quotes: Vec<Row>,
}

impl Index {
    pub(super) fn new(report: &Report, filter: Filter, ignore: &[String]) -> Self {
        let ignored: HashSet<_> = ignore.iter().cloned().collect();
        let habits = words(report, filter, &ignored, true);
        let words = words(report, filter, &ignored, false);
        let mut terms = Vec::new();
        for term in &report.terms {
            if !filter.show_hidden && ignored.contains(term.text.as_str()) {
                continue;
            }
            let hits = filter.hits(&term.hits);
            if !hits.is_empty() {
                terms.push(Row { label: term.text.clone(), hits, detail: Detail::Term });
            }
        }
        by_frequency(&mut terms);

        let hidden_forms: HashSet<_> =
            report.words.iter().filter(|w| ignored.contains(w.base.as_str())).map(|w| w.text.as_str()).collect();
        // Repeats and ending runs never cross a document or voice boundary.
        let nearby = report
            .repeats
            .iter()
            .filter(|r| filter.includes(&r.hits[0]) && (!filter.phrases_only || r.phrase))
            .filter(|r| {
                filter.show_hidden || !(ignored.contains(r.text.as_str()) || hidden_forms.contains(r.text.as_str()))
            })
            .map(|r| Row {
                label: r.text.clone(),
                hits: r.hits.clone(),
                detail: Detail::Nearby { distance: r.distance, phrase: r.phrase },
            })
            .collect();
        let mut endings: Vec<_> = report
            .endings
            .iter()
            .filter(|r| filter.includes(&r.hits[0]))
            .map(|r| Row { label: r.ending.clone(), hits: r.hits.clone(), detail: Detail::Ending { past: r.past } })
            .collect();
        endings.sort_by_key(|r| (Reverse(r.hits.len()), location(&r.hits[0])));

        let marks = Filter { voice: Voice::All, ..filter };
        let mut quotes = Vec::new();
        for kind in [QuoteKind::Unmatched, QuoteKind::Continued, QuoteKind::Dash] {
            let hits: Vec<_> = report
                .scenes
                .iter()
                .flat_map(|scene| match kind {
                    QuoteKind::Unmatched => &scene.unmatched_marks,
                    QuoteKind::Continued => &scene.continued_marks,
                    QuoteKind::Dash => &scene.dash_marks,
                })
                .copied()
                .filter(|h| marks.includes(h))
                .collect();
            if !hits.is_empty() {
                quotes.push(Row { label: String::new(), hits, detail: Detail::Quote(kind) });
            }
        }
        Self { ignored, spelling: spellings(report, filter), nearby, endings, habits, words, terms, quotes }
    }

    pub(super) fn rows(&self, topic: Topic) -> &[Row] {
        match topic {
            Topic::Spelling => &self.spelling,
            Topic::Nearby => &self.nearby,
            Topic::Endings => &self.endings,
            Topic::Habits => &self.habits,
            Topic::Words => &self.words,
            Topic::Terms => &self.terms,
            Topic::Quotes => &self.quotes,
        }
    }
}

fn combined(forms: &[Form]) -> Vec<Hit> {
    let mut hits: Vec<_> = forms.iter().flat_map(|f| &f.hits).copied().collect();
    hits.sort_unstable_by_key(location);
    hits
}

fn by_frequency(rows: &mut [Row]) {
    rows.sort_by_cached_key(|r| {
        let scenes = r.hits.chunk_by(|a, b| a.scene == b.scene).count();
        (Reverse(r.hits.len()), Reverse(scenes), location(&r.hits[0]))
    });
}

fn words(report: &Report, filter: Filter, ignored: &HashSet<String>, habits: bool) -> Vec<Row> {
    let mut groups = HashMap::<_, Vec<Form>>::new();
    for word in &report.words {
        if habits && !word.style {
            continue;
        }
        let hidden = if ignored.contains(word.text.as_str()) || ignored.contains(word.base.as_str()) {
            Some("ignored")
        } else {
            word.hidden
        };
        if !filter.show_hidden && hidden.is_some() {
            continue;
        }
        let hits = filter.hits(&word.hits);
        if hits.is_empty() {
            continue;
        }
        let key = if filter.as_written && !habits { &word.text } else { &word.base };
        let forms = groups.entry((key, hidden)).or_default();
        if let Some(form) = forms.iter_mut().find(|f| f.text == word.text) {
            form.hits.extend(hits);
            form.hits.sort_unstable_by_key(location);
        } else {
            forms.push(Form { text: word.text.clone(), hits });
        }
    }
    let mut rows = Vec::new();
    for ((key, hidden), mut forms) in groups {
        let (surface, hits) = if forms.len() == 1 {
            let form = forms.pop().unwrap();
            let surface = (key != &form.text && !key.contains('・')).then_some(form.text);
            (surface, form.hits)
        } else {
            (None, combined(&forms))
        };
        if filter.singles || hits.len() > 1 {
            rows.push(Row { label: key.clone(), hits, detail: Detail::Word { hidden, surface, forms } });
        }
    }
    by_frequency(&mut rows);
    rows
}

fn spellings(report: &Report, filter: Filter) -> Vec<Row> {
    let mut ranked = Vec::new();
    for group in &report.spellings {
        let mut forms = Vec::new();
        for form in &group.forms {
            let hits = filter.hits(&form.hits);
            if !hits.is_empty() {
                forms.push(Form { text: form.text.clone(), hits });
            }
        }
        if !filter.all_spellings && forms.len() < 2 {
            continue;
        }
        let uncertain = filter.hits(&group.uncertain);
        if forms.is_empty() && uncertain.is_empty() {
            continue;
        }
        let hits = combined(&forms);
        let kanji = forms.iter().filter(|f| f.has_kanji()).map(|f| f.hits.len()).sum();
        let split_by_voice = forms.len() == 2
            && [false, true].into_iter().all(|quoted| forms.iter().any(|f| f.hits.iter().all(|h| h.quoted == quoted)));
        let source = group.source;
        let peak = forms.iter().map(|f| f.hits.len()).max().unwrap_or(0);
        let dominant_minus_other_hits = peak as i64 - (hits.len() - peak) as i64;
        let rank = (
            forms.len() < 2,
            split_by_voice,
            source == "dictionary",
            Reverse(dominant_minus_other_hits),
            Reverse(hits.len()),
        );
        let detail = Detail::Spelling { forms, source, uncertain, kanji, split_by_voice };
        ranked.push((rank, Row { label: group.label.clone(), hits, detail }));
    }
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.into_iter().map(|(_, row)| row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruqoku_core::doc::Document;
    use ruqoku_proofread::{Book, Settings, analyze};

    fn report(scenes: &[&str]) -> Report {
        let scenes = scenes.iter().map(|s| Document::from_plain(s)).collect();
        analyze(Book { scenes, names: vec!["ルネフィア".into()] }, &Settings::default(), "").unwrap()
    }

    fn find<'a>(index: &'a Index, topic: Topic, label: &str) -> Option<&'a Row> {
        index.rows(topic).iter().find(|r| r.label == label)
    }

    #[test]
    fn spelling_checks_use_the_filtered_passages_and_do_not_count_ambiguous_uses() {
        let r = report(&["なぜか胸が痛んだ。", "「何故か足が止まった。」", "何故か分らない。"]);
        let both = Index::new(&r, Filter::default(), &[]);
        let row = find(&both, Topic::Spelling, "なぜか").unwrap();
        let Detail::Spelling { kanji, split_by_voice, uncertain, .. } = &row.detail else { panic!() };
        assert_eq!((*kanji, row.hits.len()), (1, 2));
        assert!(*split_by_voice);
        assert_eq!(uncertain.len(), 1);
        let scene = Filter { scene: Some(1), ..Filter::default() };
        assert!(find(&Index::new(&r, scene, &[]), Topic::Spelling, "なぜか").is_none());
        let show_all = Filter { all_spellings: true, ..scene };
        let all = Index::new(&r, show_all, &[]);
        let row = find(&all, Topic::Spelling, "なぜか").unwrap();
        assert_eq!(row.hits.len(), 1);
        assert_eq!(row.hits[0].scene, 1);
        let ambiguous = Index::new(&r, Filter { scene: Some(2), ..show_all }, &[]);
        let row = find(&ambiguous, Topic::Spelling, "なぜか").unwrap();
        assert!(row.hits.is_empty());
        assert!(matches!(&row.detail, Detail::Spelling { uncertain, .. } if uncertain.len() == 1));
    }

    #[test]
    fn rare_spelling_opens_only_for_one_paragraph_without_a_voice_split() {
        let usual = "なぜか胸が痛んだ。".repeat(18);
        for (exception, expect) in [
            ("何故か足が止まった。何故か足が止まった。", true),
            ("何故か足が止まった。\n何故か足が止まった。", false),
            ("「何故か足が止まった。何故か足が止まった。」", false),
            ("何故か足が止まった。何故か足が止まった。何故か足が止まった。", false),
        ] {
            let r = report(&[&usual, exception]);
            let index = Index::new(&r, Filter::default(), &[]);
            let row = find(&index, Topic::Spelling, "なぜか").unwrap();
            let Detail::Spelling { forms, .. } = &row.detail else { panic!() };
            assert_eq!(row.rare_form().map(|i| forms[i].text.as_str()), expect.then_some("何故か"), "{exception}");
        }
    }

    #[test]
    fn grouping_keeps_text_order_and_by_voice_counts() {
        let r = report(&["何故か足が止まった。なぜか胸が痛んだ。「なぜか風が冷たい。」"]);
        let grouped = Index::new(&r, Filter::default(), &[]);
        for topic in [Topic::Words, Topic::Habits] {
            let row = find(&grouped, topic, "なぜか").unwrap();
            let Detail::Word { forms, .. } = &row.detail else { panic!() };
            assert_eq!((forms.len(), row.hits.len()), (2, 3));
            assert_eq!(row.hits[0].start, 0);
            assert!(row.hits[2].quoted);
        }
        let written = Filter { as_written: true, ..Filter::default() };
        let index = Index::new(&r, written, &[]);
        assert_eq!(find(&index, Topic::Words, "なぜか").unwrap().hits.len(), 2);
        assert!(find(&index, Topic::Words, "何故か").is_none());
        let narration = Filter { voice: Voice::Narration, singles: true, ..written };
        let index = Index::new(&r, narration, &[]);
        assert_eq!(find(&index, Topic::Words, "何故か").unwrap().hits.len(), 1);
        assert_eq!(find(&index, Topic::Words, "なぜか").unwrap().hits.len(), 1);
    }

    #[test]
    fn names_and_ignored_words_stay_out_of_frequency_but_not_spelling_checks() {
        let r = report(&["ルネフィアの都。ルネフィアの港。なぜか胸が痛んだ。何故か足が止まった。"]);
        let ignore = ["なぜか".to_string()];
        let index = Index::new(&r, Filter::default(), &ignore);
        assert!(find(&index, Topic::Words, "ルネフィア").is_none());
        assert!(find(&index, Topic::Words, "なぜか").is_none());
        assert!(find(&index, Topic::Spelling, "なぜか").is_some());
        let index = Index::new(&r, Filter { show_hidden: true, ..Filter::default() }, &ignore);
        for (name, reason) in [("ルネフィア", "name"), ("なぜか", "ignored")] {
            let row = find(&index, Topic::Words, name).unwrap();
            assert!(matches!(&row.detail, Detail::Word { hidden: Some(why), .. } if *why == reason));
        }
    }

    #[test]
    fn phrase_only_keeps_long_expressions_but_not_long_names() {
        let r =
            report(&["カムパネルラの臆病な自尊心と尊大な羞恥心。カムパネルラは尊大な羞恥心も臆病な自尊心も捨てた。"]);
        let index = Index::new(&r, Filter::default(), &[]);
        assert!(find(&index, Topic::Nearby, "カムパネルラ").is_some());
        let index = Index::new(&r, Filter { phrases_only: true, ..Filter::default() }, &[]);
        assert!(find(&index, Topic::Nearby, "カムパネルラ").is_none());
        assert_eq!(find(&index, Topic::Nearby, "臆病な自尊心").unwrap().hits.len(), 2);
    }

    #[test]
    fn a_recurring_term_is_still_visible_in_a_scene_where_it_appears_once() {
        let r = report(&["僕は霜綴術を習った。", "霜綴術が光る。", "「霜綴術？」"]);
        let filter = Filter { scene: Some(2), ..Filter::default() };
        let index = Index::new(&r, filter, &[]);
        let row = find(&index, Topic::Terms, "霜綴術").unwrap();
        assert_eq!(row.hits.len(), 1);
        assert!(row.hits[0].quoted);
        let ignored = Index::new(&r, filter, &["霜綴術".into()]);
        assert!(find(&ignored, Topic::Terms, "霜綴術").is_none());
    }

    #[test]
    fn quote_marks_follow_the_scene_even_when_the_voice_is_uncertain() {
        let r = report(&[
            "「閉じない。",
            "「甘い！　苦い！　熱い！」",
            "──春だ」\n──夏だ」\n──秋だ」",
            "　「雨だ。\n「雪だ。\n「朝だ。」と彼は言った。",
        ]);
        let dialogue = Filter { voice: Voice::Dialogue, ..Filter::default() };
        let index = Index::new(&r, dialogue, &[]);
        let marks = index.rows(Topic::Quotes);
        assert_eq!(marks.len(), 3);
        assert_eq!(marks[0].hits[0].scene, 0);
        assert!(matches!(marks[0].detail, Detail::Quote(QuoteKind::Unmatched)));
        assert_eq!(marks[1].hits.len(), 2);
        assert!(matches!(marks[1].detail, Detail::Quote(QuoteKind::Continued)));
        assert_eq!(marks[2].hits.len(), 3);
        assert!(matches!(marks[2].detail, Detail::Quote(QuoteKind::Dash)));
        let filter = Filter { scene: Some(1), ..dialogue };
        let index = Index::new(&r, filter, &[]);
        assert!(index.rows(Topic::Quotes).is_empty());
        assert_eq!(find(&index, Topic::Endings, "い").unwrap().hits.len(), 3);
    }
}
