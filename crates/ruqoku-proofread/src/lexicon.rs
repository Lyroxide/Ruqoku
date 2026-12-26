mod recurring;

use crate::{
    Part, Settings, Spelling, Word,
    context::{Decision, Rule, numeral},
    inflect::Class,
    names::Names,
    terms::{acronym, katakana, upper},
    text::han,
};
use aho_corasick::AhoCorasick;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use unicode_segmentation::UnicodeSegmentation;
use vaporetto::{Model, Predictor, Sentence};

pub(crate) struct Lexicon {
    names: Option<Names>,
    pub joins: Option<AhoCorasick>,
    expressions: AhoCorasick,
    patterns: Vec<Pattern>,
    vocabulary: Vec<String>,
    common: HashSet<&'static str>,
    style: HashSet<String>,
    ignore: HashSet<String>,
    reserved: HashSet<String>,
    pub groups: Vec<Spelling>,
}

#[derive(Clone, Copy)]
struct Pattern {
    rule: Rule,
    target: Target,
}

#[derive(Clone, Copy)]
enum Target {
    Spelling { group: usize, form: usize },
    Word(usize),
}

struct Candidate {
    start: usize,
    end: usize,
    pattern: Pattern,
    decision: Decision,
}

pub(crate) struct Piece {
    pub start: usize,
    pub end: usize,
    pub hidden: Option<&'static str>,
    pub base: Option<String>,
    pub style: bool,
    pub repaired: bool,
}

fn counter(word: &str) -> bool {
    matches!(
        word,
        "人" | "名"
            | "時"
            | "分"
            | "秒"
            | "日"
            | "月"
            | "ヶ月"
            | "カ月"
            | "か月"
            | "年"
            | "間"
            | "回"
            | "度"
            | "歩"
            | "歳"
            | "才"
            | "枚"
            | "冊"
            | "本"
            | "杯"
            | "匹"
            | "個"
            | "台"
            | "体"
            | "階"
            | "円"
            | "番"
            | "件"
            | "章"
            | "話"
            | "年生"
            | "周"
            | "行"
            | "点"
            | "組"
    )
}

pub(crate) fn visit_pack<'a>(pack: &'a str, mut emit: impl FnMut(&[&'a str])) -> Result<usize, String> {
    let mut count = 0;
    let mut forms = Vec::new();
    for (i, line) in pack.trim_start_matches('\u{feff}').lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        forms.clear();
        forms.extend(line.split('\t').take(65));
        if !(2..=64).contains(&forms.len())
            || forms
                .iter()
                .enumerate()
                .any(|(j, f)| f.trim().is_empty() || f.contains(char::is_control) || forms[..j].contains(f))
        {
            return Err(format!("Invalid spelling pack row {}", i + 1));
        }
        emit(&forms);
        count += 1;
    }
    if count == 0 {
        return Err("Empty spelling pack".to_string());
    }
    Ok(count)
}

fn predictor() -> &'static Predictor {
    static WORDS: OnceLock<Predictor> = OnceLock::new();
    WORDS.get_or_init(|| {
        let data = include_bytes!("../data/segmenter/bccwj-suw_c1.0.model");
        let model = Model::read(&data[..]).expect("bundled BCCWJ segmentation data");
        Predictor::new(model, false).expect("bundled word segmenter")
    })
}

// Consecutive uppercase letters are often a single in-world acronym.
// Do not split an identifier, model number or mixed-case Latin word.
fn acronyms(text: &str, cuts: &mut [bool], graphemes: &[bool]) {
    let mut at = 0;
    while let Some(pos) = text[at..].find(upper) {
        let start = at + pos;
        let after = text[start..].trim_start_matches(upper);
        at = text.len() - after.len();
        if graphemes[start] && graphemes[at] && acronym(text, start, at) {
            cuts[start] = true;
            cuts[start + 1..at].fill(false);
            cuts[at] = true;
        }
    }
}

fn keep_echo(text: &str, cuts: &mut [bool]) {
    // Don't lose the first が of がたがたがたがた to the particle filter.
    // Require three complete cycles up to an existing word boundary.
    if text.len() < 18 || !text.starts_with(|c| ('ぁ'..='ゖ').contains(&c)) {
        return;
    }
    for unit in [6, 9, 12] {
        if text.len() < unit * 3 || text.as_bytes()[..unit] != text.as_bytes()[unit..unit * 2] {
            continue;
        }
        let Some(first) = text.get(..unit).filter(|s| s.chars().all(|c| ('ぁ'..='ゖ').contains(&c))) else {
            continue;
        };
        let end = text
            .as_bytes()
            .chunks_exact(unit)
            .take(84 / unit + 1)
            .take_while(|&chunk| chunk == first.as_bytes())
            .count()
            * unit;
        if end >= unit * 3 && end <= 84 && (end == text.len() || cuts[end]) {
            cuts[1..end].fill(false);
            break;
        }
    }
}

// Permit a boundary between two complete adverbs even if the segmenter
// attaches a kana from one to the other. Avoid unrestricted substring search.
const LEAD_INS: &[&str] = &["もう", "いつか", "また", "ただ", "ふと", "なぜか", "何故か", "ずっと", "少し", "ちょっと"];
const DISTINCTIVE: &[&str] =
    &["すこし", "とても", "ぼんやり", "まるで", "ゆっくり", "なんとなく", "どことなく", "ひょっとして"];
const TITLES: &[&str] = &["館長", "所長", "店長", "駅長", "会長", "室長"];

fn attached_adverb(left: &str, word: &str, cuts: &[bool]) -> bool {
    // ますこし is an older もう少し. Don't cut into a preceding
    // verb ending in ます, or into だますこしらえ.
    if word == "すこし" && left.strip_suffix('ま').is_some_and(|s| !s.ends_with(char::is_alphanumeric)) {
        return true;
    }
    LEAD_INS
        .iter()
        .copied()
        .chain(["ので"])
        .any(|word| left.strip_suffix(word).is_some_and(|before| cuts[before.len()]))
}

// Only rescue すると|きのこ|は when this scene has already supplied
// きのこ as a word. Merely seeing するとき is not enough.
fn recover_following_word(text: &str, cuts: &mut [bool], seen: &impl Fn(&str) -> bool) {
    for (index, (byte, c)) in text.char_indices().take(9).enumerate() {
        if !('ぁ'..='ゖ').contains(&c) {
            break;
        }
        if index >= 2 && matches!(c, 'は' | 'が' | 'の' | 'を') && cuts[byte] && seen(&text[..byte]) {
            cuts[0] = true;
            cuts[1..byte].fill(false);
            break;
        }
    }
}

// The model sometimes attaches the か of なぜか to a following noun or
// mimetic. Don't cut arbitrary か-initial verbs such as なぜかぶるのか.
fn adverb_tail(right: &str, cuts: &[bool]) -> bool {
    let mut ends = right.char_indices().skip(1).take(8).map(|(i, _)| i).filter(|&i| cuts[i]);
    let Some(mut end) = ends.next() else {
        return false;
    };
    // In かすき|焼|を the noun after か crosses one more boundary.
    if right[end..].starts_with(han)
        && right[..end].chars().all(|c| ('ぁ'..='ゖ').contains(&c))
        && let Some(next) = ends.next()
    {
        end = next;
    }
    let (word, tail) = right.split_at(end);
    let mimetic = word.strip_suffix('と').or_else(|| tail.starts_with('と').then_some(word));
    if let Some(s) = mimetic
        && s.ends_with(['り', 'っ'])
        && (3..=5).contains(&s.chars().count())
        && s.chars().all(|c| ('ぁ'..='ゖ').contains(&c))
    {
        return true;
    }
    tail.starts_with(['へ', 'の', 'が', 'を', 'は', 'も', 'に'])
        && (matches!(word, "わたし" | "わたくし" | "ぼく" | "おれ" | "あなた" | "あたし")
            || word.ends_with(han) && word.chars().take_while(|c| ('ぁ'..='ゖ').contains(c)).nth(1).is_some())
}

#[derive(Default)]
struct Builder {
    texts: Vec<String>,
    patterns: Vec<Pattern>,
    groups: Vec<Spelling>,
    vocabulary: Vec<String>,
    reserved: HashSet<String>,
}

impl Builder {
    fn add(&mut self, text: &str, pattern: Pattern) {
        if self.reserved.insert(text.to_owned()) {
            self.texts.push(text.to_string());
            self.patterns.push(pattern);
        }
    }

    fn word(&mut self, forms: &[&str], rule: Rule, class: Class) {
        self.word_as(forms[0], forms, rule, class);
    }

    fn word_as(&mut self, label: &str, forms: &[&str], rule: Rule, class: Class) {
        let target = Target::Word(self.vocabulary.len());
        self.vocabulary.push(label.to_owned());
        for text in forms {
            class.expand(text, |s| self.add(s, Pattern { rule, target }));
        }
    }

    fn split_group(&mut self, label: &str, alternate: &str, forms: &[&str], rule: fn(usize) -> Rule, class: Class) {
        if forms.iter().any(|&f| self.reserved.contains(f)) {
            return;
        }
        let other = self.groups.len();
        self.groups.push(Spelling::new(alternate, "builtin", forms));
        self.group(label, forms, rule(other), class);
    }

    fn group(&mut self, label: &str, forms: &[&str], rule: Rule, class: Class) {
        if forms.iter().any(|&f| self.reserved.contains(f)) {
            return;
        }
        let group = self.groups.len();
        let source = if rule == Rule::Custom { "custom" } else { "builtin" };
        self.groups.push(Spelling::new(label, source, forms));
        for (form, &text) in forms.iter().enumerate() {
            let target = Target::Spelling { group, form };
            class.expand(text, |s| self.add(s, Pattern { rule, target }));
        }
    }
}

impl Lexicon {
    pub fn new(book_names: &[String], settings: &Settings) -> Result<Self, String> {
        let names = Names::new(book_names, &settings.names)?;
        let mut b = Builder::default();
        for group in &settings.groups {
            let forms: Vec<_> = group.iter().map(|s| s.trim()).collect();
            b.group(forms[0], &forms, Rule::Custom, Class::Plain);
        }
        b.group("おぼえる・記憶", &["おぼえる", "覚える", "憶える"], Rule::Remember, Class::Ichidan);
        b.group("こと・形式名詞", &["こと", "事"], Rule::Nominal, Class::Plain);
        b.split_group("いう・発言", "いう・説明", &["いう", "言う", "云う"], Rule::Say, Class::Godan);
        b.split_group("ください・補助", "ください・動詞", &["ください", "下さい"], Rule::Request, Class::Plain);
        for line in include_str!("../data/variants.txt").lines() {
            let (class, forms) = Class::parse(line);
            if forms.is_empty() || forms.iter().any(|&s| b.reserved.contains(s)) {
                continue;
            }
            if forms[0] == "できる" {
                b.split_group(forms[0], "できる・人物評", &forms, Rule::Ability, class);
                continue;
            }
            let rule = match forms[0] {
                "なぜか" => Rule::Adverb,
                "少し" => Rule::Phrase,
                "かもしれない" | "に違いない" => Rule::Modal,
                _ => Rule::Exact,
            };
            b.group(forms[0], &forms, rule, class);
        }
        let mut style: HashSet<_> = include_str!("../data/style.txt").split_whitespace().map(str::to_owned).collect();
        for phrase in settings.phrases.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
            style.insert(phrase.to_owned());
            b.word(&[phrase], Rule::UserPhrase, Class::Plain);
        }
        for line in include_str!("../data/phrases.txt").lines() {
            let forms: Vec<_> = line.split_whitespace().collect();
            if !forms.is_empty() {
                style.insert(forms[0].to_owned());
                b.word(&forms, Rule::Phrase, Class::Plain);
            }
        }
        style.insert("てしまった".to_owned());
        b.word_as("てしまった", &["てしまう", "でしまう"], Rule::Completion, Class::Godan);
        b.word_as(
            "てしまった",
            &["てしまい", "でしまい", "てしまいまして", "でしまいまして", "てしまえ", "でしまえ"],
            Rule::Completion,
            Class::Plain,
        );
        b.word_as("てしまった", &["てしまえる", "でしまえる"], Rule::Completion, Class::Ichidan);
        for line in include_str!("../data/senses.txt").lines() {
            let mut columns = line.split(" | ");
            let (class, forms) = Class::parse(columns.next().unwrap());
            let label = columns.next().expect("sense label");
            let cues = columns.next().expect("object cues");
            b.group(label, &forms, Rule::Sense(cues), class);
        }
        for line in include_str!("../data/auxiliary.txt").lines() {
            let forms: Vec<_> = line.split_whitespace().collect();
            if !forms.is_empty() {
                b.word(&forms, Rule::Lexeme, Class::Plain);
            }
        }
        for line in include_str!("../data/verbs.txt").lines() {
            let (class, words) = Class::parse(line);
            for lemma in words {
                b.word(&[lemma], Rule::Lexeme, class);
            }
        }
        for &noun in TITLES.iter().chain(&[
            "今宵",
            "一人前",
            "一人称",
            "第一人者",
            "かまいたち",
            "ついたて",
            "ついたち",
            "したく",
            "私ども",
            "わたくしども",
            "彼等",
        ]) {
            b.word(&[noun], Rule::Lexeme, Class::Plain);
        }
        let expressions = AhoCorasick::new(&b.texts).map_err(|e| e.to_string())?;
        Ok(Self {
            names,
            joins: None,
            expressions,
            patterns: b.patterns,
            vocabulary: b.vocabulary,
            groups: b.groups,
            reserved: b.reserved,
            style,
            common: include_str!("../data/common.txt").split_whitespace().collect(),
            ignore: settings.ignore.iter().map(|s| s.trim().to_owned()).collect(),
        })
    }

    fn is_style(&self, base: &str, written: &str) -> bool {
        self.style.contains(base) || (written != base && self.style.contains(written))
    }

    fn visibility(&self, word: &str, base: &str, phrase: bool) -> Option<&'static str> {
        if self.ignore.contains(word) || self.ignore.contains(base) {
            Some("ignored")
        } else if phrase {
            None
        } else if self.common.contains(word)
            || self.common.contains(base)
            || word.chars().all(|c| numeral(c) || !c.is_alphanumeric())
            || (word.chars().count() == 1 && word.starts_with(|c| ('ぁ'..='ゖ').contains(&c)))
        {
            Some("common")
        } else {
            None
        }
    }

    // Names win before word segmentation. Between validated expressions prefer
    // the longest one starting here, then fall back to the learned boundaries.
    pub fn pieces(
        &mut self,
        scene: usize,
        part: Part<'_>,
        reading_vetoes: &crate::text::Readings,
        seen: impl Fn(&str) -> bool,
    ) -> Vec<Piece> {
        let text = part.text;
        let mut cuts = vec![false; text.len() + 1];
        let mut graphemes = vec![false; text.len() + 1];
        cuts[0] = true;
        if let Ok(mut sentence) = Sentence::from_raw(text) {
            predictor().predict(&mut sentence);
            let mut byte = 0;
            for token in sentence.iter_tokens() {
                byte += token.surface().len();
                cuts[byte] = true;
            }
        }
        // Never separate punctuation from its own boundary or split a grapheme.
        let mut previous_kana = false;
        let mut run = 0;
        for (i, grapheme) in text.grapheme_indices(true) {
            graphemes[i] = true;
            cuts[i + 1..i + grapheme.len()].fill(false);
            // Foreign names often alternate between a single token and two
            // tokens depending on their neighbours. Preserve the whole run.
            let kana = grapheme.starts_with(katakana) || previous_kana && grapheme.starts_with('ー');
            if kana && previous_kana {
                cuts[i] = false;
            }
            previous_kana = kana;
            if !grapheme.starts_with(char::is_alphanumeric) {
                keep_echo(&text[run..i], &mut cuts[run..=i]);
                run = i + grapheme.len();
                cuts[i] = true;
                cuts[i + grapheme.len()] = true;
            }
        }
        keep_echo(&text[run..], &mut cuts[run..]);
        cuts[text.len()] = true;
        // A lone kana followed by a stranded small っ often belongs to
        // that token (か|っこう). Productive suffixes still stand alone.
        for (i, _) in text.match_indices('っ') {
            if i < 3 || !cuts[i] || !cuts[i - 3] || !text[..i].ends_with(|c| ('ぁ'..='ゖ').contains(&c)) {
                continue;
            }
            let right = &text[i..];
            if right.len() >= 9
                && !cuts[i + 3]
                && !cuts[i + 6]
                && !right.starts_with("っきり")
                && !right.starts_with("っぱなし")
                && !right.starts_with("っぽ")
                && !right.starts_with("って")
            {
                cuts[i] = false;
            }
        }
        graphemes[text.len()] = true;
        let protected = self.names.as_ref().map(|n| n.protect(text, &cuts, &graphemes)).unwrap_or_default();
        acronyms(text, &mut cuts, &graphemes);
        let repaired = self.repair_boundaries(part, reading_vetoes, &mut cuts, &graphemes);
        let mut matches = Vec::new();
        for m in self.expressions.find_overlapping_iter(text) {
            let (a, b) = (m.start(), m.end());
            let pattern = self.patterns[m.pattern().as_usize()];
            let current = &text[a..b];
            if !graphemes[a] || !graphemes[b] {
                continue;
            }
            // Keep 老|館長 despite the model's occasional 老館|長 split.
            let titled = pattern.rule == Rule::Lexeme
                && TITLES.contains(&current)
                && text[..a].ends_with(['老', '新', '前', '副', '元', '現'])
                && cuts[a - '老'.len_utf8()];
            if pattern.rule == Rule::Custom {
                // A coined spelling can span several tokens, but not cut into a word.
                if !cuts[a] || !cuts[b] {
                    continue;
                }
            } else if !matches!(pattern.rule, Rule::UserPhrase | Rule::Modal) && !titled {
                // The segmenter sometimes joins an interjection or preceding
                // adverb to the next word in a long string of hiragana.
                let link = pattern.rule == Rule::Completion && cuts[a + 'て'.len_utf8()];
                if !cuts[a] && !link && !matches!(pattern.rule, Rule::Exact | Rule::Adverb | Rule::Phrase) {
                    continue;
                }
                if !cuts[a]
                    && !link
                    && !(DISTINCTIVE.contains(&current) && attached_adverb(&text[..a], current, &cuts))
                    && !["ああ", "まあ", "あら", "おお", "へえ"].iter().any(|prefix| {
                        text[..a].strip_suffix(prefix).is_some_and(|before| !before.ends_with(char::is_alphanumeric))
                    })
                {
                    continue;
                }
                // The short-unit model can attach the past ending to まま
                // instead of its verb (つい|だまま).
                let before_mama = pattern.rule == Rule::Lexeme
                    && current.ends_with(['た', 'だ'])
                    && text[b..].starts_with("まま")
                    && cuts[b + "まま".len()];
                // The model sometimes emits a single たちって or たちっす.
                let before_colloquial = pattern.rule == Rule::Lexeme
                    && current.ends_with("たち")
                    && (text[b..].starts_with("って") || text[b..].starts_with("っす"));
                // Some endings join the last past marker: しまっ|たろう.
                let joined_past = pattern.rule == Rule::Completion
                    && current.ends_with("しまった")
                    && cuts[b - 'た'.len_utf8()]
                    && (text[b..].starts_with("ろう") || text[b..].starts_with("けな"));
                if !cuts[b] && matches!(current, "すると" | "ただ") && !text[..a].ends_with(char::is_alphanumeric)
                {
                    recover_following_word(&text[b..], &mut cuts[b..], &seen);
                }
                if !cuts[b] && pattern.rule == Rule::Adverb && adverb_tail(&text[b..], &cuts[b..]) {
                    cuts[b] = true;
                }
                if !cuts[b]
                    && !before_mama
                    && !before_colloquial
                    && !joined_past
                    && !DISTINCTIVE.contains(&current)
                    && !(LEAD_INS.contains(&current) && DISTINCTIVE.iter().any(|word| text[b..].starts_with(word)))
                    && (!matches!(pattern.rule, Rule::Adverb | Rule::Phrase)
                        || text[b..].starts_with(|c| ('ぁ'..='ゖ').contains(&c)))
                {
                    continue;
                }
            }
            let decision = if pattern.rule != Rule::Custom
                && matches!(pattern.target, Target::Spelling { .. })
                && reading_vetoes.veto(part.paragraph, part.offset + a, part.offset + b)
            {
                Decision::WordOnly
            } else {
                pattern.rule.classify(part, a, b, &cuts)
            };
            if !matches!(decision, Decision::Skip) {
                matches.push(Candidate { start: a, end: b, pattern, decision });
            }
        }
        matches.sort_unstable_by_key(|m| (m.start, m.pattern.rule != Rule::UserPhrase, std::cmp::Reverse(m.end)));
        let mut candidates = matches.into_iter().peekable();
        let mut names = protected.into_iter().peekable();
        let mut pieces = Vec::<Piece>::new();
        let mut a = 0;
        let mut share_link = false;
        while a < text.len() {
            let limit = names.peek().map_or(text.len(), |r| r.start);
            // 食べてしまった supplies both 食べて and てしまった. Only a
            // validated auxiliary may reuse the preceding verb's last kana.
            while let Some(m) = candidates.peek().filter(|m| m.start < a) {
                if share_link && m.pattern.rule == Rule::Completion && m.start + 'て'.len_utf8() == a && m.end <= limit
                {
                    a = m.start;
                    break;
                }
                candidates.next();
            }
            let mut base = None;
            let mut phrase = false;
            let mut accepted = false;
            let name = a == limit;
            share_link = !name;
            let end = if name {
                names.next().unwrap().end
            } else if let Some(m) = candidates.next_if(|m| m.start == a && m.end <= limit) {
                accepted = matches!(m.decision, Decision::Accept | Decision::Other(_));
                share_link = !matches!(m.pattern.rule, Rule::Custom | Rule::UserPhrase);
                let hit = part.hit(scene, a, m.end);
                match m.pattern.target {
                    Target::Word(idx) => {
                        let mut lemma = self.vocabulary[idx].as_str();
                        // つかれる usually stands on its own, but an explicit
                        // object in 嘘をつかれた supports the passive of つく.
                        if lemma == "つかれる" && m.pattern.rule == Rule::Lexeme && text[..a].ends_with('を') {
                            lemma = "つく";
                        }
                        if lemma != &text[a..m.end] {
                            base = Some(lemma.to_owned());
                        }
                        phrase = m.pattern.rule != Rule::Lexeme;
                    }
                    Target::Spelling { group, form } => match m.decision {
                        Decision::Accept | Decision::Other(_) => {
                            let group = if let Decision::Other(other) = m.decision { other } else { group };
                            let g = &mut self.groups[group];
                            g.forms[form].hits.push(hit);
                            base = Some(g.label.clone());
                            phrase = m.pattern.rule == Rule::Custom;
                        }
                        Decision::WordOnly => {
                            if matches!(m.pattern.rule, Rule::Sense(_) | Rule::Remember) {
                                base = Some(self.groups[group].forms[form].text.clone());
                            }
                        }
                        Decision::Uncertain => self.groups[group].uncertain.push(hit),
                        Decision::Skip => unreachable!(),
                    },
                }
                m.end
            } else {
                let mut b = a + 1;
                let until = candidates.peek().filter(|m| m.start > a).map_or(limit, |m| m.start.min(limit));
                while b < until && !cuts[b] {
                    b += 1;
                }
                // Short-unit models often detach the suffix in 停留|所 and
                // 違和|感. Join only a complete, adjacent suffix token.
                if b < until && text[a..b].ends_with(han) && !text[a..b].ends_with(numeral) {
                    let mut next = b + 1;
                    while next < until && !cuts[next] {
                        next += 1;
                    }
                    if matches!(
                        &text[b..next],
                        "感" | "所"
                            | "的"
                            | "性"
                            | "化"
                            | "術"
                            | "場"
                            | "者"
                            | "館"
                            | "駅"
                            | "室"
                            | "力"
                            | "店"
                            | "会"
                    ) {
                        b = next;
                    }
                }
                b
            };
            let word = &text[a..end];
            if word.contains(char::is_alphanumeric) {
                let hidden = if name {
                    Some("name")
                } else if (counter(word) && text[..a].ends_with(numeral))
                    || (word == "殿" && text[..a].ends_with(han) && !phrase)
                    || (word == "目"
                        && pieces.last().is_some_and(|p| {
                            p.end == a && counter(&text[p.start..p.end]) && text[..p.start].ends_with(numeral)
                        }))
                {
                    Some("common")
                } else {
                    self.visibility(word, base.as_deref().unwrap_or(word), phrase)
                };
                pieces.push(Piece {
                    start: a,
                    end,
                    repaired: repaired.binary_search(&a).is_ok(),
                    hidden,
                    style: accepted && self.is_style(base.as_deref().unwrap_or(word), word),
                    base,
                });
            }
            a = end;
        }
        pieces
    }

    // Match observed words instead of building a second automaton for the entire dictionary.
    pub fn add_pack(
        &mut self,
        pack: &str,
        words: &[Word],
        scenes: &[crate::Scene],
        readings: &[crate::text::Readings],
    ) -> Result<usize, String> {
        if pack.is_empty() {
            return Ok(0);
        }
        let mut observed = HashMap::<&str, Vec<&Word>>::new();
        for w in words {
            if w.hidden == Some("name")
                || self.common.contains(w.text.as_str())
                || w.text.ends_with(['っ', 'ッ'])
                || w.text.chars().all(numeral)
                || self.reserved.contains(&w.text)
            {
                continue;
            }
            // A particle in every sentence isn't support for an index reading.
            if w.text.chars().count() == 1 && w.text.starts_with(|c| ('ぁ'..='ゖ').contains(&c)) {
                continue;
            }
            observed.entry(&w.text).or_default().push(w);
        }
        let mut claimed = HashSet::new();
        let mut ambiguous = HashSet::new();
        let mut candidates = Vec::new();
        let count = visit_pack(pack, |forms| {
            let mut hits = 0;
            for &f in forms {
                if observed.contains_key(f) {
                    if !claimed.insert(f) {
                        ambiguous.insert(f);
                    }
                    hits += 1;
                }
            }
            if hits >= 2 && !forms.iter().any(|&f| self.reserved.contains(f)) {
                candidates.push(forms.to_vec());
            }
        })?;
        for forms in candidates {
            // A spelling in two groups makes both comparisons ambiguous.
            if forms.iter().any(|f| ambiguous.contains(f)) {
                continue;
            }
            let mut group = Spelling::new(forms[0], "dictionary", &forms);
            for form in &mut group.forms {
                if let Some(matches) = observed.get(form.text.as_str()) {
                    for w in matches {
                        form.hits.extend(w.hits.iter().copied().filter(|h| {
                            if readings[h.scene as usize].conflicts(*h, &w.text, &forms) {
                                return false;
                            }
                            let line = &scenes[h.scene as usize].doc.para(h.paragraph as usize).text;
                            crate::context::pack_form(
                                &line[..h.start as usize],
                                &w.text,
                                &line[h.end as usize..],
                                &forms,
                            )
                        }));
                    }
                    if matches.len() > 1 {
                        form.hits.sort_by_key(|h| (h.scene, h.paragraph, h.start));
                    }
                }
            }
            if group.forms.iter().filter(|f| !f.hits.is_empty()).nth(1).is_some() {
                self.groups.push(group);
            }
        }
        Ok(count)
    }
}
