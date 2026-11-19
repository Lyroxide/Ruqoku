//! The text the benchmark opens: Aozora Bunko's works when a directory of
//! its EPUBs is given, otherwise generated prose.
//!
//! The generated text is random words of common kanji and kana, with ruby,
//! emphasis and dialogue. Repeating a few sentences instead would let the
//! shaping cache answer nearly every line, which no manuscript does.

use std::path::{Path, PathBuf};

use ruqoku_core::doc::{Mark, Paragraph, Span, SpanKind};
use ruqoku_core::text::{is_kana, is_kanji};

/// A titled document of the manuscript.
#[derive(Clone)]
pub struct Work {
    pub title: String,
    pub paras: Vec<Paragraph>,
}

impl Work {
    pub fn chars(&self) -> usize {
        self.paras.iter().map(|p| p.text.chars().count()).sum()
    }
}

pub fn chars(works: &[Work]) -> usize {
    works.iter().map(Work::chars).sum()
}

/// How many readings and emphasis marks the text carries.
pub fn marks(works: &[Work]) -> (usize, usize) {
    let spans = || works.iter().flat_map(|w| &w.paras).flat_map(|p| &p.spans);
    let ruby = spans().filter(|s| s.kind.is_ruby()).count();
    (ruby, spans().count() - ruby)
}

/// The same text cut into `docs` documents of about the same length, each
/// ending at the end of a paragraph and holding some text.
pub fn cut(works: &[Work], docs: usize) -> Vec<Work> {
    let total = chars(works);
    let mut out = Vec::with_capacity(docs);
    let (mut paras, mut seen, mut own) = (Vec::new(), 0, 0);
    let title = |n: usize| format!("第{n}話");
    for p in works.iter().flat_map(|w| &w.paras) {
        let n = p.text.chars().count();
        (seen, own) = (seen + n, own + n);
        paras.push(p.clone());
        if out.len() + 1 < docs && own > 0 && seen * docs >= total * (out.len() + 1) {
            out.push(Work { title: title(out.len() + 1), paras: std::mem::take(&mut paras) });
            own = 0;
        }
    }
    if !paras.is_empty() {
        out.push(Work { title: title(out.len() + 1), paras });
    }
    out
}

/// Aozora Bunko's works in `dir`, in a fixed order that mixes authors and
/// periods, until they hold `need` characters. Works shorter than a short
/// story or longer than a long chapter, and those mostly not in Japanese,
/// are passed over.
pub fn aozora(dir: &Path, need: usize) -> Result<Vec<Work>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut files: Vec<PathBuf> =
        entries.filter_map(|e| Some(e.ok()?.path())).filter(|p| p.extension().is_some_and(|x| x == "epub")).collect();
    files.sort_by_cached_key(|p| fnv(p.file_name().unwrap_or_default().as_encoded_bytes()));
    let (mut works, mut total) = (Vec::new(), 0);
    for path in files {
        if total >= need {
            break;
        }
        let Some(work) = std::fs::read(&path).ok().and_then(|zip| epub::work(&zip)) else { continue };
        let n = work.chars();
        if (2_000..=100_000).contains(&n) && japanese(&work) {
            total += n;
            works.push(work);
        }
    }
    if total < need {
        return Err(format!("{} holds {total} characters of Japanese prose; {need} are needed", dir.display()));
    }
    Ok(works)
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// At least half kana and kanji, leaving out spaces.
fn japanese(work: &Work) -> bool {
    let (mut ja, mut all) = (0, 0);
    for c in work.paras.iter().flat_map(|p| p.text.chars()).filter(|c| !c.is_whitespace()) {
        all += 1;
        ja += usize::from(is_kana(c) || is_kanji(c));
    }
    ja * 2 >= all
}

const KANJI: &str = "人日本大年出中子見生行手時事自分気前上下方今間物言思何話家心目私来会外顔声道彼女男先後部屋母父兄弟友名学校町村山川海空雨雪風花木草森林火水金土石光夜朝昼夕月星音色白黒赤青春夏秋冬東西南北左右口耳足頭体血肉命死愛恋夢力強弱高低長短新古早近遠多少明暗静動走歩立座開閉読書聞知考答問題意味理由世界国都市店駅車船橋窓門庭池島岸波浜港犬猫鳥魚馬虫紙筆机椅子箱鍵灯影煙涙息胸腕指肩背腰膝";
const KANA: &str = "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわをんがぎぐげござじずぜぞだでどばびぶべぼぱぴぷぺぽ";
const SMALL: &str = "っゃゅょ";

/// `chapters` chapters of generated prose, each of at least `each` characters.
pub fn generated(chapters: usize, each: usize) -> Vec<Work> {
    let mut g = Gen { rng: 0x2545_f491_4f6c_dd1d, kanji: KANJI.chars().collect(), kana: KANA.chars().collect() };
    (1..=chapters)
        .map(|n| {
            let mut paras = Vec::new();
            let mut total = 0;
            while total < each {
                let p = g.paragraph();
                total += p.text.chars().count();
                paras.push(p);
            }
            Work { title: format!("第{n}章"), paras }
        })
        .collect()
}

struct Gen {
    rng: u64,
    kanji: Vec<char>,
    kana: Vec<char>,
}

impl Gen {
    /// xorshift64*: fixed, so every run lays out the same text.
    fn below(&mut self, n: usize) -> usize {
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        (self.rng.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) as usize % n
    }

    fn chance(&mut self, one_in: usize) -> bool {
        self.below(one_in) == 0
    }

    fn push_kana(&mut self, s: &mut String, n: usize) {
        for _ in 0..n {
            let i = self.below(self.kana.len());
            s.push(self.kana[i]);
            if self.chance(12) {
                s.push(SMALL.chars().nth(self.below(4)).unwrap_or('っ'));
            }
        }
    }

    /// A word: kanji, perhaps with a reading, then kana; or kana alone,
    /// perhaps emphasised.
    fn word(&mut self, s: &mut String, spans: &mut Vec<Span>) {
        let start = s.len();
        if self.chance(4) {
            let n = 2 + self.below(3);
            self.push_kana(s, n);
            if self.chance(25) {
                spans.push(Span::new(start, s.len(), SpanKind::Emphasis(Mark::Standard)));
            }
            return;
        }
        for _ in 0..1 + self.below(2) {
            let i = self.below(self.kanji.len());
            s.push(self.kanji[i]);
        }
        if self.chance(10) {
            let mut reading = String::new();
            let n = 2 + self.below(3);
            self.push_kana(&mut reading, n);
            spans.push(Span::new(start, s.len(), SpanKind::Ruby(reading)));
        }
        let n = 1 + self.below(3);
        self.push_kana(s, n);
    }

    fn sentence(&mut self, s: &mut String, spans: &mut Vec<Span>) {
        for _ in 0..3 + self.below(8) {
            self.word(s, spans);
            if self.chance(5) {
                s.push('、');
            }
        }
        s.push(['。', '。', '。', '。', '？', '！'][self.below(6)]);
    }

    /// Narration indented by a space, a line of dialogue, or a blank line.
    fn paragraph(&mut self) -> Paragraph {
        let (mut s, mut spans) = (String::new(), Vec::new());
        match self.below(20) {
            0 => {}
            1..=5 => {
                s.push('「');
                for _ in 0..1 + self.below(3) {
                    self.sentence(&mut s, &mut spans);
                }
                s.pop();
                s.push('」');
            }
            _ => {
                s.push('　');
                for _ in 0..1 + self.below(6) {
                    self.sentence(&mut s, &mut spans);
                }
            }
        }
        Paragraph::with_spans(s, spans)
    }
}

/// Aozora Bunko's EPUBs: the text of each `xhtml/NNNN.xhtml` in turn, up to
/// the colophon, with ruby and emphasis marks.
mod epub {
    use super::Work;
    use ruqoku_core::doc::{Mark, Paragraph, Span, SpanKind};

    pub fn work(zip: &[u8]) -> Option<Work> {
        let files = unzip(zip, |name| {
            let file = name.rsplit('/').next().unwrap_or(name);
            name.contains("xhtml/")
                && file.strip_suffix(".xhtml").is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
        })?;
        let mut title = None;
        let mut paras = Vec::new();
        for (_, data) in files {
            let xhtml = String::from_utf8_lossy(&data);
            title = title.or_else(|| between(&xhtml, "<title>", "</title>").map(text));
            Reader::default().read(&xhtml, &mut paras);
        }
        // The colophon: 底本, input and proofreading, and the library's note.
        if let Some(end) = paras.iter().position(|p| p.text.starts_with("底本：")) {
            paras.truncate(end);
        }
        while paras.last().is_some_and(|p| p.text.is_empty()) {
            paras.pop();
        }
        Some(Work { title: title.filter(|t| !t.is_empty())?, paras })
    }

    fn between<'a>(s: &'a str, open: &str, close: &str) -> Option<&'a str> {
        let start = s.find(open)? + open.len();
        Some(&s[start..start + s[start..].find(close)?])
    }

    /// The files of a ZIP archive whose names `keep` accepts, in the order
    /// of its central directory.
    fn unzip(zip: &[u8], keep: impl Fn(&str) -> bool) -> Option<Vec<(String, Vec<u8>)>> {
        let u16_at = |at: usize| zip.get(at..at + 2).map(|b| usize::from(u16::from_le_bytes([b[0], b[1]])));
        let u32_at = |at: usize| zip.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
        // The end of central directory record, after which only a comment comes.
        let last = zip.len().checked_sub(22)?;
        let end = (last.saturating_sub(0xffff)..=last).rev().find(|&i| u32_at(i) == Some(0x0605_4b50))?;
        let (count, mut at) = (u16_at(end + 10)?, u32_at(end + 16)?);
        let mut files = Vec::new();
        for _ in 0..count {
            if u32_at(at)? != 0x0201_4b50 {
                return None;
            }
            let (method, size, local) = (u16_at(at + 10)?, u32_at(at + 20)?, u32_at(at + 42)?);
            let (name, extra, comment) = (u16_at(at + 28)?, u16_at(at + 30)?, u16_at(at + 32)?);
            let name_str = String::from_utf8_lossy(zip.get(at + 46..at + 46 + name)?).into_owned();
            at += 46 + name + extra + comment;
            if !keep(&name_str) {
                continue;
            }
            if u32_at(local)? != 0x0403_4b50 {
                return None;
            }
            let start = local + 30 + u16_at(local + 26)? + u16_at(local + 28)?;
            let data = zip.get(start..start + size)?;
            let data = match method {
                0 => data.to_vec(),
                8 => miniz_oxide::inflate::decompress_to_vec(data).ok()?,
                _ => return None,
            };
            files.push((name_str, data));
        }
        Some(files)
    }

    /// Text with its character references resolved and its line breaks,
    /// which only lay out the source, left out.
    fn text(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut rest = s;
        while let Some(amp) = rest.find('&') {
            out.extend(rest[..amp].chars().filter(|c| !matches!(c, '\n' | '\r' | '\t')));
            rest = &rest[amp..];
            let Some(semi) = rest.find(';').filter(|&i| i <= 10) else {
                out.push('&');
                rest = &rest[1..];
                continue;
            };
            let c = match &rest[1..semi] {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some('\u{a0}'),
                r => r
                    .strip_prefix("#x")
                    .map_or_else(
                        || r.strip_prefix('#').and_then(|d| d.parse().ok()),
                        |h| u32::from_str_radix(h, 16).ok(),
                    )
                    .and_then(char::from_u32),
            };
            match c {
                Some(c) => {
                    out.push(c);
                    rest = &rest[semi + 1..];
                }
                None => {
                    out.push('&');
                    rest = &rest[1..];
                }
            }
        }
        out.extend(rest.chars().filter(|c| !matches!(c, '\n' | '\r' | '\t')));
        out
    }

    /// Reads the body of one XHTML file into paragraphs.
    #[derive(Default)]
    struct Reader {
        text: String,
        spans: Vec<Span>,
        /// Inside `<ruby>`: where the base of the next reading starts.
        base: Option<usize>,
        /// Inside `<rt>`: the reading so far.
        reading: Option<String>,
        /// Inside `<rp>`, whose parentheses are for readers without ruby.
        hidden: usize,
        /// The open `<span>`s, each with where its emphasis starts, if it marks one.
        open: Vec<Option<usize>>,
    }

    impl Reader {
        fn read(mut self, xhtml: &str, out: &mut Vec<Paragraph>) {
            let Some(body) = xhtml.find("<body") else { return };
            let mut rest = &xhtml[body..];
            while let Some(lt) = rest.find('<') {
                self.chars(&rest[..lt]);
                // A tag left open ends the file.
                let Some(gt) = rest[lt..].find('>').map(|i| lt + i) else {
                    rest = "";
                    break;
                };
                self.tag(&rest[lt + 1..gt], out);
                rest = &rest[gt + 1..];
            }
            self.chars(rest);
            self.end(out, false);
        }

        fn chars(&mut self, s: &str) {
            if self.hidden > 0 || s.is_empty() {
                return;
            }
            let s = text(s);
            match &mut self.reading {
                Some(r) => r.push_str(&s),
                None => self.text.push_str(&s),
            }
        }

        fn tag(&mut self, tag: &str, out: &mut Vec<Paragraph>) {
            let (close, tag) = tag.strip_prefix('/').map_or((false, tag), |t| (true, t));
            let name = tag.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
            let empty = tag.ends_with('/');
            match (name, close) {
                // A `<p>` is a paragraph even when empty, as `<p><br/></p>` is a blank line.
                ("p", true) => self.end(out, true),
                ("p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li" | "td" | "th" | "table" | "body", _) => {
                    self.end(out, false)
                }
                ("br", _) => self.end(out, false),
                ("ruby", false) => self.base = Some(self.text.len()),
                ("ruby", true) => (self.base, self.reading) = (None, None),
                ("rt", false) => self.reading = Some(String::new()),
                ("rt", true) => {
                    if let (Some(start), Some(reading)) = (self.base, self.reading.take()) {
                        self.spans.push(Span::new(start, self.text.len(), SpanKind::Ruby(reading)));
                    }
                    self.base = self.base.map(|_| self.text.len());
                }
                ("rp", false) if !empty => self.hidden += 1,
                ("rp", true) => self.hidden = self.hidden.saturating_sub(1),
                ("span" | "em", false) if !empty => {
                    let class = between(tag, "class=\"", "\"").unwrap_or("");
                    let marks = class.split(' ').any(|c| c.contains("sesame") || c.contains("dot"));
                    self.open.push(marks.then_some(self.text.len()));
                }
                ("span" | "em", true) => {
                    if let Some(Some(start)) = self.open.pop() {
                        self.spans.push(Span::new(start, self.text.len(), SpanKind::Emphasis(Mark::Standard)));
                    }
                }
                _ => {}
            }
        }

        /// Ends the paragraph: always at `</p>`, elsewhere if it holds text.
        /// Marks still open go on into the next one.
        fn end(&mut self, out: &mut Vec<Paragraph>, always: bool) {
            if self.text.chars().all(|c| c.is_ascii_whitespace()) {
                self.text.clear();
                self.spans.clear();
                if !always {
                    return;
                }
            }
            let len = self.text.len();
            for start in self.open.iter_mut().flatten() {
                self.spans.push(Span::new(*start, len, SpanKind::Emphasis(Mark::Standard)));
                *start = 0;
            }
            self.base = self.base.map(|_| 0);
            let (text, spans) = (std::mem::take(&mut self.text), std::mem::take(&mut self.spans));
            out.push(Paragraph::with_spans(text, spans));
        }
    }
}
