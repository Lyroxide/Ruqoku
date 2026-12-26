//! Conservative use checks. A shared reading is never evidence of a shared
//! sense. Never use the chosen glyph (e.g. 憶 vs 覚) as a memory cue.
use crate::{Part, terms::katakana, text::han};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rule {
    Exact,
    Custom,
    Adverb,
    Nominal,
    Say(usize),
    Request(usize),
    Ability(usize),
    Remember,
    Sense(&'static str),
    Phrase,
    Modal,
    Completion,
    UserPhrase,
    Lexeme,
}

#[derive(Clone, Copy)]
pub(crate) enum Decision {
    Accept,
    Other(usize),
    Uncertain,
    WordOnly,
    Skip,
}

pub(crate) fn numeral(c: char) -> bool {
    c.is_numeric() || "〇零一二三四五六七八九十百千万億兆壱弐参".contains(c)
}

fn ends(text: &str, words: &str) -> bool {
    words.split_whitespace().any(|w| text.ends_with(w))
}

fn starts(text: &str, words: &str) -> bool {
    words.split_whitespace().any(|w| text.starts_with(w))
}

fn follows_quantity(left: &str) -> bool {
    let mut it = left.chars().rev();
    let Some(last) = it.next() else { return false };
    numeral(last)
        || ("人名年月日週時分秒歩枚冊本杯個台円回度尺寸里間坪歳才匹軒".contains(last) && it.next().is_some_and(numeral))
        || ["時間", "日間", "週間", "年間", "ヶ月", "か月", "キロ", "メートル"]
            .iter()
            .any(|suffix| left.strip_suffix(suffix).is_some_and(|s| s.ends_with(numeral)))
}

// といった調子 describes a manner, even after a quotation. Do not
// match 風 by itself (「帰る」と言った風太郎) or unrestricted permission
// to speak (「帰る」と言っていい？).
fn describes_manner(current: &str, right: &str) -> bool {
    match current {
        "いった" | "言った" | "云った" => {
            starts(right, "ふう 風に 風の 風な 風で 風情 様な 様に ような ように 調子 感じ 表情 顔をし 顔で 様子 具合")
        }
        "いって" | "言って" | "云って" => ["いい", "よい", "良い"]
            .iter()
            .any(|word| right.strip_prefix(word).is_some_and(|s| starts(s, "くらい ぐらい 位 ほど 程"))),
        _ => false,
    }
}

// 一体 can be the intensifier in a question, a counter or part of
// a compound. The next clause is much stronger evidence than the glyph.
fn ittai(left: &str, right: &str) -> Decision {
    use Decision::*;
    let tail = right.trim_start_matches(['、', ' ', '　']);
    let question = |s| starts(s, "何 なん なに 誰 だれ いつ いか いく いず なぜ ど 如何 どう");
    if question(tail) || tail.starts_with(['?', '？', '!', '！']) {
        return Accept;
    }
    if starts(right, "の に と 化 ずつ だけ も が は を で 目 分 だ じゃ ぐらい くらい いる いた いて 一体 感 構造 型")
        || ends(left, "もう あと また 一体")
        || left.ends_with('の') && !tail.starts_with(['…', '？', '?'])
        || left.ends_with(han) && tail.starts_with(['》', '。'])
        || tail.starts_with("二体")
        || tail.chars().take(8).any(numeral) && tail.chars().take(9).any(|c| c == '体')
    {
        return WordOnly;
    }
    if tail
        .char_indices()
        .take(24)
        .take_while(|&(_, c)| !matches!(c, '。' | '、' | '！' | '!'))
        .enumerate()
        .any(|(n, (i, c))| matches!(c, '?' | '？') || n < 10 && question(&tail[i..]))
        || (tail.starts_with('…') || tail.is_empty()) && ends(left, "は が って")
    {
        Accept
    } else {
        Uncertain
    }
}

// Whole predicted tokens can still be a stem or part of an auxiliary.
// These exclusions apply only to optional dictionary candidates.
pub(crate) fn pack_form(left: &str, word: &str, right: &str, forms: &[&str]) -> bool {
    match word {
        "おけ" => !left.ends_with(['て', 'で']) && !starts(right, "る れ ば"),
        "てれ" => !starts(right, "ば てれ") && !left.ends_with("てれ"),
        "もれ" => !ends(left, "てた でた"),
        "反し" if forms.contains(&"かえし") => !left.ends_with('に') && !starts(right, "た て ま ながら"),
        "空け" if forms.contains(&"うつけ") => !left.ends_with('を') && !starts(right, "た て ば る な ま"),
        "がらん" if forms.contains(&"伽藍") => !starts(right, "と どう"),
        "おおせ" if forms.contains(&"仰せ") => {
            !starts(right, "た て る られ") || !left.ends_with(char::is_alphanumeric)
        }
        "かって" if forms.contains(&"勝手") => !ends(left, "なの ないの たの だの"),
        "除け" | "避け" | "よけ" => !starts(right, "者 ば て た られ ながら ない ます れば"),
        "しかけ" => {
            !((left.ends_with(han) || ends(left, "口に ようと け")) && starts(right, "た て る な ま れ られ"))
        }
        // A correct form (ただしくは) isn't the emphatic adverb まさしく.
        "正しく" if forms.contains(&"まさしく") => {
            !ends(left, "礼儀 行儀 規則") && !starts(right, "は ない なかっ なけれ ありません")
        }
        _ => true,
    }
}

fn remember(mut left: &str, current: &str) -> Decision {
    use Decision::*;
    for adverb in [
        "はっきりと",
        "はっきり",
        "今でも",
        "今も",
        "いつまでも",
        "いまだに",
        "いまも",
        "まだ",
        "ちゃんと",
        "よく",
        "ずっと",
        "もう",
        "鮮明に",
        "かすかに",
        "しっかり",
    ] {
        if let Some(rest) = left.strip_suffix(adverb) {
            left = rest.trim_end_matches(['、', ' ']);
        }
    }
    if left.ends_with(['は', 'が'])
        && let Some((i, _)) = left.char_indices().rev().take(8).find(|&(_, c)| c == 'を')
        && !left[i..].contains(['。', '？', '！'])
    {
        left = &left[..i + 'を'.len_utf8()];
    }
    let object = left.strip_suffix(['を', 'は', 'も', 'が']).unwrap_or(left);
    if ends(
        object,
        "感 不安 寒気 痛み 恐怖 憤り 怒り 喜び 震え めまい 眩暈 吐き気 空腹 興味 疲れ 眠気 戸惑い 苛立ち 衝動 満足 さ 味 方 仕事 技術 泳ぎ 運転",
    ) {
        return WordOnly;
    }
    let memory_noun = ends(
        object,
        "名前 名 顔 声 言葉 番号 合言葉 住所 記憶 景色 光景 出来事 あの日 約束 頃 日付 道順 場所 匂い 歌詞 姿 手紙 合図 文字 単語 台詞 せりふ 夢 のこと の事",
    ) && !object.ends_with("近頃");
    if memory_noun || left.ends_with('か') || ends(object, "たこと た事 だこと だ事 たの だの") {
        return Accept;
    }
    // しびれるのを覚えた can describe a current sensation. A sustained
    // recollection without an object (まだ覚えている) is a better cue.
    if !left.ends_with('を')
        && !ends(left, "習い のは のが")
        && current
            .split_once("えて")
            .is_some_and(|(_, tail)| starts(tail, "い る た ない なかった ます ました ません 居 おられ"))
    {
        return Accept;
    }
    Uncertain
}

fn ability(left: &str, current: &str, right: &str, person: usize) -> Decision {
    // In 飛んできた or 泳いできた, で belongs to the previous verb.
    if left.ends_with(['ん', 'い']) && starts(current, "できた できて できました できます できそう できましょう")
    {
        return Decision::Skip;
    }
    // よくできた人 is an assessment. Don't move 信用できる人,
    // 料理ができる人 or できた人形 into the same comparison.
    if matches!(current, "できた" | "出来た" | "できる" | "出来る")
        && (!left.ends_with(char::is_alphanumeric)
            || ends(left, "は な なんて なんと よく 良く だから あまり なかなか より ずいぶん 随分 実に"))
        && ["人物", "人間", "人", "子", "男", "女", "王", "奴", "方", "やつ"]
            .iter()
            .any(|noun| right.strip_prefix(noun).is_some_and(|s| !s.starts_with(han)))
    {
        return Decision::Other(person);
    }
    Decision::Accept
}

fn request(left: &str, verb: usize) -> Decision {
    use Decision::*;
    let clause = left.rsplit(['。', '、', '！', '？', '「', '」']).next().unwrap_or("");
    if left.ends_with(['を', 'が', 'は', 'も'])
        || (left.ends_with('に') && clause.chars().rev().take(8).any(|c| c == 'を'))
    {
        return Other(verb);
    }
    // An honorific on the object (御茶を私にください) is not
    // evidence for an auxiliary. Look for an adjacent request.
    if left.ends_with(['て', 'で'])
        || clause.contains(['お', 'ご'])
        || ends(
            left,
            "御覧 御用心 御心配 御容赦 御寛恕 御安心 御辛抱 御判断 御理解 御説明 御注意 御確認 御連絡 御検討 御遠慮 御相談 御協力 御利用",
        )
    {
        Accept
    } else {
        Uncertain
    }
}

fn introduces_name(before_to: &str) -> bool {
    // Look for an introduction (一人は…といって、), not a farewell
    // (さようならといって、). Keep the name candidate short and local.
    let Some((i, _)) = before_to.char_indices().rev().take(10).find(|&(_, c)| c == 'は') else {
        return false;
    };
    let topic = &before_to[..i];
    let name = &before_to[i + 'は'.len_utf8()..];
    let plausible =
        name.chars().nth(1).is_some() && name.chars().all(|c| han(c) || katakana(c) || matches!(c, 'の' | 'ー'));
    plausible
        && (ends(topic, "名前 名 一人 ひとり これ それ あれ 会場")
            || ends(name, "屋 亭 館 郎 荘")
            || name.chars().all(katakana))
}

fn quoted_clause(before: &str, current: &str, right: &str, description: usize) -> Option<Decision> {
    use Decision::*;
    // An object followed by a short label is often a definition even in
    // dialogue (これを月石というんだ). Don't infer this from と alone.
    let before_name = before.trim_end_matches('、');
    let head = before_name.trim_end_matches(|c| han(c) || katakana(c) || c == 'ー');
    let name = &before_name[head.len()..];
    if !name.is_empty()
        && name.chars().nth(12).is_none()
        && name != "何"
        && !name.ends_with('然')
        && !right.starts_with("のけ")
        && (ends(head, "を 昔は 以前は 名は 名前は")
            || matches!(current, "いいます" | "言います" | "云います") && ends(head, "私は 僕は 俺は わたしは"))
    {
        return Some(Other(description));
    }

    // 違うと言う者 and 雪と言う名 look alike at the right edge.
    // Require a preceding predicate or an explicit report break. Leave a
    // bare sentence-final 〜たという alone: it can be narrative hearsay.
    let statement = before.strip_suffix('、').unwrap_or(before);
    let separated = statement.len() != before.len();
    let command = ends(statement, "くれ せよ しろ なさい 来い 行け よせ やめろ げろ べろ きろ 見ろ");
    let predicate = statement.ends_with([
        'い', 'う', 'く', 'ぐ', 'す', 'つ', 'ぬ', 'ぶ', 'む', 'る', 'た', 'だ', 'ん', 'よ', 'ろ', 'な', 'か',
    ]);
    if command || predicate || separated && statement.ends_with(['の', 'ね', 'わ', 'て', 'ど', 'れ', 'せ']) {
        let speaker = right.strip_prefix(['人', '者']).is_some_and(|s| !s.starts_with(han));
        if matches!(current, "いう" | "言う" | "云う")
            && (speaker
                || starts(
                    right,
                    "が、 けれど けど んで んだ んなら んじゃ しかな 女が 男が な。 なよ し、",
                )
                || (command || ends(statement,"たい ほしい 欲しい")) && starts(right,"なら のなら")
                // どちらかというと introduces a qualification.
                || !before.ends_with('か')
                && right.starts_with('と') && !starts(right, "ところ とき とおり")
                || (separated || command) && (right.is_empty() || right.starts_with('。')))
        {
            return Some(Accept);
        }
        if matches!(current, "いった" | "言った" | "云った") && (speaker || separated && starts(right, "こと 事"))
        {
            return Some(Accept);
        }
    }
    None
}

fn say(part: Part<'_>, start: usize, end: usize, cuts: &[bool], description: usize) -> Decision {
    use Decision::*;
    let left = &part.text[..start];
    let current = &part.text[start..end];
    let right = &part.text[end..];
    let prev = |words| ends(left, words);
    let next = |words| starts(right, words);
    // 遮っ|て|言う is not the quotative 小林|って|いう.
    let tte = left.ends_with("って") && cuts[start - "って".len()] && !cuts[start - "て".len()];
    let deictic = prev("そう こう ああ どう");
    let noun = right.starts_with(|c| han(c) || katakana(c))
        || next("ひと こと もの わけ ふう のは のが より とき ところ お前");
    // こと and もっと have no quotative particle. Require the start
    // of that word too: こけっこっこと is an entire sound plus と.
    if left.ends_with('と')
        && !cuts[start - 'と'.len_utf8()]
        && ["もっと", "ずっと", "ちょっと", "そっと", "わざと", "じっと", "きっと", "こと"]
            .iter()
            .any(|s| left.strip_suffix(s).is_some_and(|p| cuts[p.len()]))
    {
        return if current.starts_with("いっ") || next("までもない") { Uncertain } else { Accept };
    }
    if (prev("と") || tte || deictic) && describes_manner(current, right) {
        return Other(description);
    }
    if matches!(current, "いう" | "言う" | "云う") {
        if (prev("とか") && (noun || next("ような")) && !next("前 度 間 時 理由 訳"))
            || (prev("とは") && cuts[start - "とは".len()] && next("ものの ものゝ"))
        {
            return Other(description);
        }
        if (tte && next("けれど けど"))
            || (prev("たいと くれと せと ろと 来いと なさいと") && next("のを のに"))
            || (prev("と") && next("のを聞 のをきい"))
        {
            return Accept;
        }
        if prev("おうと ようと こうと ごうと そうと ろうと") && next("ものがない ものもない")
        {
            return Uncertain;
        }
    }
    // A name and って sometimes arrive as one token. Don't
    // broaden this fallback to single-kanji verb stems like 遮.
    let named = left
        .strip_suffix("って")
        .is_some_and(|word| word.ends_with(katakana) || word.chars().rev().take_while(|&c| han(c)).nth(1).is_some())
        && (noun || next("もん ほど くらい"));
    if current.starts_with("いっ") && left.ends_with("って") && !tte {
        if prev("に向かって に向って") {
            if (part.next_line_quoted && matches!(right, "" | "。"))
                || (part.before_quote && matches!(right, "" | "。" | "、"))
            {
                return Accept;
            }
            return Uncertain;
        }
        return WordOnly;
    }
    let report = part.offset != 0
        && !part.quoted
        && (left.is_empty() || left.starts_with('と') || left.starts_with("って"))
        && left.chars().nth(14).is_none()
        && !left.contains(['。', '！', '？', '!', '?']);
    if current == "いったり" && next("きたり 来たり") {
        return WordOnly;
    }
    if current.starts_with("いっ") && !tte && prev("て んで いで") {
        // A quotation earlier in the sentence doesn't make 消えていった speech.
        return WordOnly;
    }
    // Examples and concessions are not reports of speech. Keep an
    // attribution such as 「行こう」といった人 in the speech bucket.
    if !report {
        if deictic
            && (matches!(current, "いう" | "言う" | "云う")
                && next("の 、 つもり もん お方")
                && !next("のなら ので のか の？ のを聞 のをきい")
                && !(prev("はそう がそう もそう とそう") && next("のだ つもり"))
                || current == "いった" && next("者 、"))
        {
            return Other(description);
        }
        if matches!(current, "いえば" | "言えば" | "云えば")
            && (prev("実を 一言で ひとことで") || current == "いえば" && prev("で") && !prev("声で 口で ここで そこで"))
        {
            return Other(description);
        }
        if let Some(before) = left.strip_suffix('と').or_else(|| tte.then(|| &left[..start - "って".len()]))
            && let Some(decision) = quoted_clause(before, current, right, description)
        {
            return decision;
        }
        if matches!(current, "いって" | "言って" | "云って")
            && (prev("からと") || left.strip_suffix("かと").is_some_and(|s| !s.ends_with(char::is_alphanumeric)))
        {
            return Other(description);
        }
        if current == "いった"
            && (deictic || prev("と"))
            && (noun || right.starts_with(|c: char| c.is_ascii_uppercase() || ('Ａ'..='Ｚ').contains(&c)))
            && !next("瞬間 途端 直後 時 前 後 彼 私 俺 僕 男 女 店主 者 のは のが")
            && !prev("だったと ろと くれと ようと なさいと")
        {
            return Other(description);
        }
    }
    if !report && let Some(before) = left.strip_suffix('と') {
        if matches!(current, "いって" | "言って" | "云って") && right.starts_with('、') && introduces_name(before)
        {
            return Other(description);
        }
        if before.ends_with(|c| han(c) || katakana(c)) && !before.ends_with('何') {
            if matches!(current, "いったら" | "言ったら" | "云ったら")
                && starts(right.trim_start_matches('、'), "それこそ まるで まったく 大変 ありません 微塵")
            {
                return Other(description);
            }
            // X といったのは may identify a referent or a speaker.
            if current == "いった" && next("のは、") {
                return Uncertain;
            }
        }
    }
    let quoted_noun = next("名前 名 意味 呼び名 言葉 こと 事 もの のは のが")
        || (noun && !next("前 度 間 時 理由 訳") && (left != "と" || current == "いう"));
    if matches!(current, "いう" | "言う" | "云う")
        && ((prev("と") || tte || named) && (!report || quoted_noun) && !(part.quoted && next("んだ けれど"))
            || (deictic && noun && !next("前に 度に 間も")))
    {
        Other(description)
    } else if (prev("と") || tte)
        && !report
        && (matches!(current, "いえば" | "言えば" | "云えば")
            || (current == "いったら" && next("ない 無い"))
            || (matches!(current, "いって" | "言って" | "いった" | "言った" | "云って" | "云った")
                && next("も こと 事 ところ 人 もの よう")))
    {
        Other(description)
    } else if current.starts_with("いっ") && !report && !prev("と そう こう ああ") && !tte {
        // ていった and 駅にいった do not establish an act of speech.
        WordOnly
    } else if current.starts_with(['言', '云'])
        || report
        || tte
        || prev("と そう こう ああ が は を に で 何も")
        || right.is_empty()
        || right.starts_with(['。', '？', '！', '!', '?'])
    {
        Accept
    } else {
        Uncertain
    }
}

impl Rule {
    pub fn classify(self, part: Part<'_>, start: usize, end: usize, cuts: &[bool]) -> Decision {
        use Decision::*;
        let left = &part.text[..start];
        let current = &part.text[start..end];
        let right = &part.text[end..];
        let prev = |words| ends(left, words);
        let next = |words| starts(right, words);
        match self {
            Self::Adverb if next("知らな 知りま しらな わから わかりま 分から 分かりま 分ら 分りま 判ら 解ら") => {
                Uncertain
            }
            Self::Adverb
                if prev("のは 理由は 原因は")
                    || next("って と聞 と尋 は を が も しら という と言 と云 と謂 といえ 。 ？ ！ ? !") =>
            {
                Skip
            }
            Self::Nominal
                if prev("とある 或る")
                    || current == "事" && prev("祝い 習い 願い 争い 笑い 困り 頼み")
                    || !left.ends_with([
                        'る', 'う', 'つ', 'す', 'く', 'ぐ', 'ぶ', 'む', 'ぬ', 'た', 'だ', 'い', 'な', 'の',
                    ])
                    || !(next(
                        "ができ が出来 があ がな にし にな を決め なく もなく のでき はでき はな に気 を知 を忘 もあ がわか が分 だ です",
                    ) || (prev("た だ る う")
                        && next("は忘 も忘 を覚 は覚 を憶 は憶 をおぼ はおぼ を思い出 が好き が嫌い に決め"))) =>
            {
                Skip
            }
            Self::Remember => remember(left, current),
            Self::Modal if current.starts_with("かも") && prev("どこの馬の骨 何処の馬の骨") => Uncertain,
            Self::Completion if current.starts_with('で') && !prev("ん い") => Skip,
            // The short-unit model splits 行き|たく|ない. Check both
            // sides rather than hiding independent verbs like 薪をたく.
            Self::Lexeme
                if current == "たく"
                    && !(left.ends_with(|c: char| {
                        "いきぎしじちぢにひびぴみりえけげせぜてでねへべぺめれ見食着出来居似得寝棄".contains(c)
                    }) && next("な て は も とも あり 思 考え 願 無 ねえ 努め")) =>
            {
                Skip
            }
            Self::Lexeme if current == "したく" && !next("を が の に") => Skip,
            Self::Lexeme if current == "ついで" && next("に は の が だ も") => Skip,
            Self::Lexeme
                if current == "について"
                    && (next(
                        "いく 行 きた きて くる 来 いっ いる いた いれ いな います ゆく おいで しま もら くれ ください 下さい",
                    ) || prev("後 あと すぐ後")) =>
            {
                Skip
            }
            Self::Say(description) => say(part, start, end, cuts, description),
            Self::Request(verb) => request(left, verb),
            Self::Ability(person) => ability(left, current, right, person),
            Self::Sense(cues)
                if cues.contains("名前を")
                    && prev("名前を")
                    && !prev("に名前を")
                    && next("ことはな ことがな ことはあ ことがあ") =>
            {
                Uncertain
            }
            Self::Sense(cues)
                if !prev(cues)
                    && !(cues.contains("かと") && part.after_question && matches!(left, "と" | "って" | "")) =>
            {
                WordOnly
            }
            // Spatial どこか is still a word. Only the adverb (どこか
            // 寂しい) belongs in the style table and its nearby clusters.
            Self::Phrase
                if current == "どこか"
                    && next("に で へ の を から まで")
                    && !next("にている にてる にていた できる") =>
            {
                WordOnly
            }
            Self::Phrase
                if match current {
                    "つい" => next("てった てって ていく てきた てくる"),
                    "ほっと" => next("け い か く"),
                    "ではないか" => next("もしれ も知れ"),
                    "思わず" => prev("とは とも") || right.starts_with("には"),
                    "それに" => left.ends_with(char::is_alphanumeric) || next("は も つい 似 対し 関し 触れ 比べ"),
                    "それで" => {
                        left.ends_with(char::is_alphanumeric) || next("は も いい 良い よい 結構 十分 なければ なく")
                    }
                    "それでも" => next("ない なく なかった ありません"),
                    "しかし" => {
                        left.ends_with(char::is_alphanumeric) && next("ない なかっ なく ません てな ていな ていません")
                    }
                    "あまり" => follows_quantity(left),
                    "つまり" => prev("言葉が 言葉に ことばが ことばに 喉が 喉に 鼻が 息が 胸が 返事に 答えに"),
                    "ただ" => {
                        next("ならぬ ならな")
                            || ["事", "ごと", "者", "もの"]
                                .iter()
                                .any(|s| right.strip_prefix(s).is_some_and(|tail| starts(tail, "で じゃ だ なら")))
                            || next("や な ね")
                                && (prev("っ") || (prev("し") && cuts[start - 'し'.len_utf8()] && !prev("しかし")))
                    }
                    "すると" | "だが" | "だから" | "だけど" | "ところが" => {
                        left.ends_with(char::is_alphanumeric)
                    }
                    _ => false,
                } =>
            {
                Skip
            }
            Self::Exact => {
                if current.starts_with("行っ") {
                    let route = left.strip_suffix('を').is_some_and(|s| {
                        ends(s, "通り ところ ほう 街道 山道 本道 車道 歩道 坂道 小道 一本道 道路 通路 路地")
                            || s.char_indices()
                                .next_back()
                                .is_some_and(|(i, c)| cuts[i] && "道路橋川山坂野町街間中上下先後所方".contains(c))
                    });
                    if route || (current == "行ったり" && next("来たり きたり")) {
                        return WordOnly;
                    }
                    return if prev("を") {
                        Accept
                    } else if prev("に へ まで て で から へか でも 一度 一人")
                        || next("ほう 方 来る きた しま")
                        || current == "行って" && next("くる こい 戻 もど 帰")
                        || current == "行った" && next("先で 先に 先の")
                    {
                        WordOnly
                    } else {
                        Uncertain
                    };
                }
                if left.ends_with(numeral)
                    && current.starts_with(['一', '二', '三', '１', '２', '３', '1', '2', '3', '体'])
                {
                    return Skip;
                }
                let unrelated = match current {
                    "からだ" => {
                        prev("』 》")
                            || left.ends_with(char::is_alphanumeric)
                                && (cuts[start + 1..end].iter().any(|&v| v) || !prev("の は が も と を に で な"))
                    }
                    "一人" => prev("第") || next("まえ 前 称"),
                    "今" => next("宵 年度") || next("時") && !next("時間 時刻 時計"),
                    "なるほど" => prev("く に") && !next("と"),
                    "体" | "身体" | "躰" => {
                        left.ends_with(han)
                            || next("検査 能力 的 測定 温 感覚 感重量 強化 機能 構造 操作 部位 管理")
                            || current == "体"
                                && (next("を成し を成す をなす をなし を為 たらく の良い のいい よく 裁 面")
                                    || prev("やっとの ほうほうの 這々の")
                                    || prev("という といった") && next("で を保"))
                    }
                    "はじめて" => {
                        prev("を")
                            || left.ends_with(char::is_alphanumeric)
                                && !prev("が は に も で て")
                                && next("いる いた いま しま くれ")
                    }
                    "初めて" => prev("白み 咲き 見 染め"),
                    "始めて" => {
                        next("から 以来 くれ くださ 下さ み い しま お も ほし ちょうだい")
                            || (left.ends_with(char::is_alphanumeric)
                                && !prev("今 時 間 とき は に で て も が から こそ")
                                && !(prev("を") && next("見た 見る")))
                    }
                    form if form.starts_with("分っ") => prev("袂を 勝敗を 明暗を 二つに 左右に"),
                    "一体" => return ittai(left, right),
                    "直ぐ" | "すぐ" => prev("真っ まっ 眞っ"),
                    "だめ" | "駄目" | "ダメ" => next("出し 押し だしを おしを"),
                    "形" | "かたち" => left.ends_with(|c: char| han(c) || ('ァ'..='ヶ').contains(&c)),
                    "まわり" | "あたり" => left.ends_with(char::is_alphanumeric) && !prev("の"),
                    "みな" => {
                        next("い く かっ さん さま 様 まで")
                            || prev("小刻 好")
                            || prev("と") && next("す され した して そう")
                            || prev("て で") && (right.is_empty() || next("よ ヨ ？ ? ！ ! 。 さい"))
                    }
                    "皆" => next("さん さま 様"),
                    _ => false,
                };
                if unrelated { Skip } else { Accept }
            }
            _ => Accept,
        }
    }
}
