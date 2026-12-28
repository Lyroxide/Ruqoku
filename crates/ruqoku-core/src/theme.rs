//! The colours the app is drawn in.
//!
//! A theme is two colours for each side, light and dark: a page, which is all
//! but white or all but black and only just tinted, and a dye. Every surface is
//! that page with some of the dye mixed in, and the more a surface matters the
//! more dye it has, so nothing is a plain grey and a stronger surface is always
//! a more colourful one. What lies over the page, a menu or a dialog, is the
//! page with white in it and no dye.
//!
//! A yellow bright enough to be yellow is too bright to write with. The gold
//! themes therefore have a bright dye, more of it in their surfaces, and the
//! same yellow brought down until it can be read for the accent.

use serde::{Deserialize, Serialize};

use crate::writing_history::DEPTHS;

/// A colour in sRGB, each part from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const WHITE: Color = Color::hex(0xFFFFFF);
    pub const BLACK: Color = Color::hex(0x000000);
    pub const CLEAR: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

    pub const fn hex(v: u32) -> Color {
        const fn part(v: u32) -> f32 {
            (v & 0xFF) as f32 / 255.0
        }
        Color { r: part(v >> 16), g: part(v >> 8), b: part(v), a: 1.0 }
    }

    pub fn to_hex(self) -> u32 {
        let part = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        (part(self.r) << 16) | (part(self.g) << 8) | part(self.b)
    }

    /// `share` of this colour in `ground`, both opaque.
    pub fn mixed(self, share: f32, ground: Color) -> Color {
        let part = |x: f32, y: f32| x * share + y * (1.0 - share);
        Color { r: part(self.r, ground.r), g: part(self.g, ground.g), b: part(self.b, ground.b), a: 1.0 }
    }

    /// `share` of this colour in `ground` as the eye mixes them, which keeps a
    /// strong colour clean where [`mixed`](Self::mixed) would grey it.
    pub fn blended(self, share: f32, ground: Color) -> Color {
        let share = f64::from(share);
        let lab = |c: Oklch| {
            let (sin, cos) = c.h.to_radians().sin_cos();
            (c.l, c.c * cos, c.c * sin)
        };
        let (x, y) = (lab(self.oklch()), lab(ground.oklch()));
        let part = |x: f64, y: f64| x * share + y * (1.0 - share);
        let (l, a, b) = (part(x.0, y.0), part(x.1, y.1), part(x.2, y.2));
        Oklch::new(l, a.hypot(b), b.atan2(a).to_degrees()).color()
    }

    pub fn film(self, a: f32) -> Color {
        Color { a, ..self }
    }

    /// This colour, see-through or not, laid on an opaque one.
    pub fn over(self, ground: Color) -> Color {
        Color { a: 1.0, ..self }.mixed(self.a, ground)
    }

    /// The grey that is as light as this colour.
    pub fn grey(self) -> Color {
        let grey = Oklch { c: 0.0, ..self.oklch() }.color();
        Color { a: self.a, ..grey }
    }

    fn luminance(self) -> f32 {
        let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * lin(self.r) + 0.7152 * lin(self.g) + 0.0722 * lin(self.b)
    }

    /// The WCAG 2.1 contrast ratio of two opaque colours, from 1 to 21.
    pub fn contrast(self, other: Color) -> f32 {
        let (x, y) = (self.luminance(), other.luminance());
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    pub fn oklch(self) -> Oklch {
        let lin = |v: f32| {
            let v = f64::from(v);
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        let (r, g, b) = (lin(self.r), lin(self.g), lin(self.b));
        let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
        let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
        let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
        let x = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
        let y = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;
        Oklch {
            l: 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
            c: x.hypot(y),
            h: y.atan2(x).to_degrees().rem_euclid(360.0),
        }
    }
}

/// A colour as the eye sees it: how light, how strong, and which hue in
/// degrees. Two colours of one lightness here read equally well on a page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oklch {
    pub l: f64,
    pub c: f64,
    pub h: f64,
}

impl Oklch {
    pub const fn new(l: f64, c: f64, h: f64) -> Oklch {
        Oklch { l, c, h }
    }

    /// The colour on a screen, made weaker until a screen can show it.
    pub fn color(self) -> Color {
        let (sin, cos) = self.h.to_radians().sin_cos();
        let mut c = self.c.max(0.0);
        loop {
            let (a, b) = (c * cos, c * sin);
            let l = (self.l + 0.3963377774 * a + 0.2158037573 * b).powi(3);
            let m = (self.l - 0.1055613458 * a - 0.0638541728 * b).powi(3);
            let s = (self.l - 0.0894841775 * a - 1.2914855480 * b).powi(3);
            let rgb = [
                4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
                -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
                -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
            ];
            if c > 0.0 && rgb.iter().any(|v| !(-0.0005..=1.0005).contains(v)) {
                c = (c - 0.004).max(0.0);
                continue;
            }
            let [r, g, b] = rgb.map(|v| {
                let v = v.clamp(0.0, 1.0);
                (if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }) as f32
            });
            return Color { r, g, b, a: 1.0 };
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum BuiltIn {
    Wara,
    #[default]
    Usuzumi,
    Matsuba,
    Asagi,
    Sakura,
    Kinari,
    Kon,
    Yamabuki,
    Eink,
}

impl BuiltIn {
    pub const ALL: [BuiltIn; 9] = [
        BuiltIn::Usuzumi,
        BuiltIn::Wara,
        BuiltIn::Matsuba,
        BuiltIn::Asagi,
        BuiltIn::Sakura,
        BuiltIn::Kinari,
        BuiltIn::Kon,
        BuiltIn::Yamabuki,
        BuiltIn::Eink,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            BuiltIn::Wara => "wara",
            BuiltIn::Usuzumi => "usuzumi",
            BuiltIn::Matsuba => "matsuba",
            BuiltIn::Asagi => "asagi",
            BuiltIn::Sakura => "sakura",
            BuiltIn::Kinari => "kinari",
            BuiltIn::Kon => "kon",
            BuiltIn::Yamabuki => "yamabuki",
            BuiltIn::Eink => "eink",
        }
    }

    pub fn from_id(id: &str) -> Option<BuiltIn> {
        Self::ALL.into_iter().find(|t| t.id() == id)
    }

    /// The interface's name for it, as a key of the locale file.
    pub const fn key(self) -> &'static str {
        match self {
            BuiltIn::Wara => "theme.wara",
            BuiltIn::Usuzumi => "theme.usuzumi",
            BuiltIn::Matsuba => "theme.matsuba",
            BuiltIn::Asagi => "theme.asagi",
            BuiltIn::Sakura => "theme.sakura",
            BuiltIn::Kinari => "theme.kinari",
            BuiltIn::Kon => "theme.kon",
            BuiltIn::Yamabuki => "theme.yamabuki",
            BuiltIn::Eink => "theme.eink",
        }
    }

    /// Its Japanese name, which stands on its cover in every language.
    pub const fn name(self) -> &'static str {
        match self {
            BuiltIn::Wara => "藁",
            BuiltIn::Usuzumi => "薄墨",
            BuiltIn::Matsuba => "松葉",
            BuiltIn::Asagi => "浅葱",
            BuiltIn::Sakura => "桜鼠",
            BuiltIn::Kinari => "生成り",
            BuiltIn::Kon => "紺",
            BuiltIn::Yamabuki => "山吹",
            BuiltIn::Eink => "電子ペーパー",
        }
    }

    /// How that name is read, where it needs saying.
    pub const fn reading(self) -> &'static str {
        match self {
            BuiltIn::Wara => "わら",
            BuiltIn::Usuzumi => "うすずみ",
            BuiltIn::Matsuba => "まつば",
            BuiltIn::Asagi => "あさぎ",
            BuiltIn::Sakura => "さくらねず",
            BuiltIn::Kinari => "きなり",
            BuiltIn::Kon => "こん",
            BuiltIn::Yamabuki => "やまぶき",
            BuiltIn::Eink => "",
        }
    }

    pub fn dyes(self) -> Dyes {
        let (page, dye, night, glow) = match self {
            BuiltIn::Wara => (0xFAF8F0, 0xD4B25C, 0x241E19, 0xF5C46E),
            BuiltIn::Usuzumi => (0xF5F6F8, 0x606A75, 0x1E1F21, 0xBEC5CC),
            BuiltIn::Matsuba => (0xF6F8F2, 0x467D25, 0x1A221B, 0x9ED87D),
            BuiltIn::Asagi => (0xF1F8F9, 0x057A92, 0x112127, 0x6DCEE1),
            BuiltIn::Sakura => (0xFCF4F5, 0xA95265, 0x281C1F, 0xF1AAB8),
            BuiltIn::Kinari => (0xF7F0E1, 0x8D663A, 0x25211D, 0xE0C6A8),
            BuiltIn::Kon => (0xF5F6F9, 0x244589, 0x12192A, 0x769EF9),
            BuiltIn::Yamabuki => (0xFAF8F2, 0xF1B112, 0x241D17, 0xFFB618),
            BuiltIn::Eink => (0xF1F1F1, 0x535353, 0x1A1A1A, 0xBDBDBD),
        };
        Dyes {
            page: Color::hex(page),
            dye: Color::hex(dye),
            night: Color::hex(night),
            glow: Color::hex(glow),
            gold: matches!(self, BuiltIn::Wara | BuiltIn::Yamabuki),
            bold: self == BuiltIn::Kon,
        }
    }
}

/// The two colours of each side of a theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dyes {
    /// The light page, and its dye.
    pub page: Color,
    pub dye: Color,
    /// The dark page, and its dye.
    pub night: Color,
    pub glow: Color,
    /// A yellow, which needs more of its dye in every surface.
    pub gold: bool,
    /// In light, the band is the dye itself with white letters on it.
    pub bold: bool,
}

/// A theme somebody made, from three numbers. How light it is isn't offered:
/// it is what keeps every theme readable.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OwnTheme {
    /// Tells it from the others for as long as it exists; never shown.
    pub id: String,
    pub name: String,
    /// The dye's hue in degrees, below 360.
    pub hue: u16,
    /// How strong the dye is, up to 100.
    pub strength: u8,
    /// How much of the dye the paper takes, up to 100.
    pub paper: u8,
    /// A band in the dye itself rather than a pale one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    /// What a later version keeps of a theme, written back as it was read.
    #[serde(flatten)]
    pub rest: toml::Table,
}

/// The longest name a theme's cover has room for.
pub const NAME_LIMIT: usize = 8;

#[derive(Clone, Copy)]
struct TraditionalColor {
    name: &'static str,
    reading: &'static str,
    hex: u32,
}

const TRADITIONAL: [TraditionalColor; 26] = [
    TraditionalColor { name: "躑躅", reading: "つつじ", hex: 0xE95295 },
    TraditionalColor { name: "牡丹", reading: "ぼたん", hex: 0xE7609E },
    TraditionalColor { name: "紅", reading: "くれない", hex: 0xD7003A },
    TraditionalColor { name: "茜", reading: "あかね", hex: 0xB7282E },
    TraditionalColor { name: "柿", reading: "かき", hex: 0xED6D3D },
    TraditionalColor { name: "朱", reading: "しゅ", hex: 0xEB6101 },
    TraditionalColor { name: "蜜柑", reading: "みかん", hex: 0xF08300 },
    TraditionalColor { name: "琥珀", reading: "こはく", hex: 0xBF783A },
    TraditionalColor { name: "鬱金", reading: "うこん", hex: 0xFABF14 },
    TraditionalColor { name: "芥子", reading: "からし", hex: 0xD0AF4C },
    TraditionalColor { name: "菜の花", reading: "なのはな", hex: 0xFFEC47 },
    TraditionalColor { name: "鶸", reading: "ひわ", hex: 0xD7CF3A },
    TraditionalColor { name: "若草", reading: "わかくさ", hex: 0xC3D825 },
    TraditionalColor { name: "萌黄", reading: "もえぎ", hex: 0xAACF53 },
    TraditionalColor { name: "常磐", reading: "ときわ", hex: 0x007B43 },
    TraditionalColor { name: "若竹", reading: "わかたけ", hex: 0x68BE8D },
    TraditionalColor { name: "青竹", reading: "あおたけ", hex: 0x7EBEAB },
    TraditionalColor { name: "浅葱", reading: "あさぎ", hex: 0x00A3AF },
    TraditionalColor { name: "縹", reading: "はなだ", hex: 0x2792C3 },
    TraditionalColor { name: "瑠璃", reading: "るり", hex: 0x1E50A2 },
    TraditionalColor { name: "群青", reading: "ぐんじょう", hex: 0x4C6CB3 },
    TraditionalColor { name: "藤", reading: "ふじ", hex: 0xBBBCDE },
    TraditionalColor { name: "桔梗", reading: "ききょう", hex: 0x5654A2 },
    TraditionalColor { name: "菫", reading: "すみれ", hex: 0x7058A3 },
    TraditionalColor { name: "江戸紫", reading: "えどむらさき", hex: 0x745399 },
    TraditionalColor { name: "菖蒲", reading: "あやめ", hex: 0xCC7EB1 },
];

impl OwnTheme {
    pub fn draft(id: String) -> OwnTheme {
        let rest = toml::Table::new();
        let mut t = OwnTheme { id, name: String::new(), hue: 325, strength: 60, paper: 35, bold: false, rest };
        t.name = t.traditional().0.to_owned();
        t
    }

    pub fn from_built_in(theme: BuiltIn, id: String) -> OwnTheme {
        let d = theme.dyes();
        let (dye, page) = (d.dye.oklch(), d.page.oklch());
        let percent = |v: f64| (v.clamp(0.0, 1.0) * 100.0).round() as u8;
        OwnTheme {
            id,
            name: theme.name().to_owned(),
            hue: dye.h.round() as u16 % 360,
            strength: percent(if d.gold { (dye.c - 0.03) / 0.13 } else { dye.c / 0.155 }),
            paper: percent((page.c - 0.001) / 0.021),
            bold: d.bold,
            rest: toml::Table::new(),
        }
    }

    /// The traditional colour nearest its hue, and how that is read.
    pub fn traditional(&self) -> (&'static str, &'static str) {
        if self.strength < 12 {
            return ("墨染", "すみぞめ");
        }
        let hue_apart = |color: &TraditionalColor| {
            let hue = Color::hex(color.hex).oklch().h;
            ((hue - f64::from(self.hue) + 540.0).rem_euclid(360.0) - 180.0).abs()
        };
        let nearest = TRADITIONAL.into_iter().min_by(|a, b| hue_apart(a).total_cmp(&hue_apart(b)));
        let TraditionalColor { name, reading, .. } = nearest.unwrap_or(TRADITIONAL[0]);
        (name, reading)
    }

    /// How its name is read, when that is a traditional colour's.
    pub fn reading(&self) -> &'static str {
        if self.name == "墨染" {
            return "すみぞめ";
        }
        TRADITIONAL.iter().find(|color| color.name == self.name).map_or("", |color| color.reading)
    }

    /// A yellow strong enough to be one: a duller yellow is a brown.
    pub fn is_gold(&self) -> bool {
        (59..114).contains(&self.hue) && self.strength > 56
    }

    pub fn dyes(&self) -> Dyes {
        let (k, p, h) = (f64::from(self.strength) / 100.0, f64::from(self.paper) / 100.0, f64::from(self.hue));
        let (gold, bold) = (self.is_gold(), self.bold);
        let page = Oklch::new(0.984 - 0.027 * p, 0.001 + 0.021 * p, h);
        let (dye, night, glow) = if gold {
            (
                Oklch::new(0.785, 0.03 + 0.13 * k, h),
                Oklch::new(0.24, 0.002 + 0.012 * k + 0.008 * p, 62.0),
                Oklch::new(0.83, 0.04 + 0.12 * k, h.min(84.0)),
            )
        } else if bold {
            (
                Oklch::new(0.43, 0.155 * k, h),
                Oklch::new(0.222, 0.002 + 0.038 * k + 0.008 * p, h),
                Oklch::new(0.72, 0.165 * k, h),
            )
        } else {
            (
                Oklch::new(0.53, 0.155 * k, h),
                Oklch::new(0.24, 0.002 + 0.022 * k + 0.008 * p, h),
                Oklch::new(0.78, 0.135 * k, h),
            )
        };
        Dyes { page: page.color(), dye: dye.color(), night: night.color(), glow: glow.color(), gold, bold }
    }

    /// The theme as one line to hand to somebody: its name, hue, strength and
    /// paper, and 濃 for a bold band.
    pub fn code(&self) -> String {
        let bold = if self.bold { "/濃" } else { "" };
        format!("{}/{}/{}/{}{bold}", self.name, self.hue, self.strength, self.paper)
    }

    /// Reads [`code`](Self::code), with full-width slashes and digits too.
    pub fn from_code(code: &str, id: String) -> Result<OwnTheme, (&'static str, &str)> {
        let shape = ("look.code_shape", "");
        let parts: Vec<_> = code.split(['/', '／']).map(str::trim).take(6).collect();
        let [raw, hue, strength, paper, band @ ..] = parts.as_slice() else { return Err(shape) };
        let name = Self::clean_name(raw);
        if name.is_empty() || parts.iter().any(|part| part.is_empty()) || band.len() > 1 {
            return Err(shape);
        }
        let number = |part: &str| {
            let digits: String = part
                .chars()
                .map(|c| match c {
                    '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
                    c => c,
                })
                .collect();
            let value = digits.parse::<f64>().ok()?;
            (digits.bytes().next()?.is_ascii_digit() && value.is_finite()).then(|| value.round())
        };
        let hue = number(hue).ok_or(("look.code_hue", *hue))?.rem_euclid(360.0) as u16;
        let strength = number(strength).ok_or(("look.code_strength", *strength))?.min(100.0) as u8;
        let paper = number(paper).ok_or(("look.code_paper", *paper))?.min(100.0) as u8;
        let bold = match band.first() {
            None => false,
            Some(&"濃") => true,
            Some(part) => return Err(("look.code_band", part)),
        };
        Ok(OwnTheme { id, name, hue, strength, paper, bold, rest: toml::Table::new() })
    }

    /// Kept within the ranges its fields have, under a name.
    pub fn clamped(mut self) -> OwnTheme {
        self.hue %= 360;
        self.strength = self.strength.min(100);
        self.paper = self.paper.min(100);
        self.name = Self::clean_name(&self.name);
        if self.name.is_empty() {
            self.name = self.traditional().0.to_owned();
        }
        self
    }

    /// A name as a theme can have it: short enough for its cover, and without
    /// the slash that parts a written theme.
    pub fn clean_name(raw: &str) -> String {
        let fits = |c: &char| !matches!(c, '/' | '／') && !c.is_control();
        let name: String = raw.trim().chars().filter(fits).take(NAME_LIMIT).collect();
        name.trim_end().to_owned()
    }

    pub fn fresh_id<'a>(taken: impl IntoIterator<Item = &'a str>) -> String {
        let used: std::collections::HashSet<_> =
            taken.into_iter().filter_map(|id| id.strip_prefix("own")?.parse::<u64>().ok()).collect();
        let mut next = used.iter().copied().max().unwrap_or(0).wrapping_add(1).max(1);
        while used.contains(&next) {
            next += 1;
        }
        format!("own{next}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteColors {
    /// Lines and dots.
    pub line: Color,
    /// Under the words it is about.
    pub fill: Color,
    /// The same, while the note is the current one.
    pub active: Color,
    /// Small writing in its colour.
    pub text: Color,
}

const VERMILION: Color = Color::hex(0xC8372D);
const SEAL_PAPER: Color = Color::hex(0xF8F3EA);

/// Every colour of one side of a theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors {
    pub dark: bool,
    /// Drawn as on an e-reader: no shadows, no motion, edges in ink, and what
    /// is chosen turned round.
    pub eink: bool,

    pub page: Color,
    pub dye: Color,
    /// The caret, its line on the band, the open tab and progress.
    pub accent: Color,
    /// The writing history's.
    pub chart: Color,

    pub ink: Color,
    /// Small writing.
    pub ink2: Color,
    /// Marks and what is out of reach.
    pub ink3: Color,

    pub board: Color,
    pub spine: Color,
    /// A menu, a dialog, a card.
    pub raised: Color,
    /// A field.
    pub well: Color,
    /// The recess of a choice, and of the place field.
    pub track: Color,
    pub thumb: Color,
    /// Films laid over whatever is under them.
    pub hover: Color,
    pub selected: Color,
    pub selected_hover: Color,
    /// Writing on what is chosen, and small writing there.
    pub selected_ink: Color,
    pub selected_ink2: Color,

    /// Dividers: between rows, between panels, and round a field.
    pub line_faint: Color,
    pub line: Color,
    pub line_firm: Color,
    /// The ruled lines between two lines of text.
    pub rule: Color,
    /// The edges of the page, and the line under a panel's heading.
    pub edge: Color,

    /// The dye where it is read: the main button, ticks.
    pub primary: Color,
    pub on_primary: Color,

    pub memo: Color,
    pub memo_top: Color,
    pub memo_line: Color,

    pub obi: Color,
    /// A part of the band that is open or pointed at.
    pub obi_open: Color,
    pub obi_ink: Color,
    /// The inside of a line of dialogue on the band.
    pub obi_hollow: Color,
    /// The frame round what the editor shows.
    pub obi_frame: Color,
    pub obi_warning: Color,

    /// Selected text, and the writing on it.
    pub pick: Color,
    pub pick_ink: Color,
    /// What a search found, and the writing on it.
    pub found: Color,
    pub found_ink: Color,

    pub warning: Color,
    pub danger: Color,
    /// The ground of a button that destroys, dark enough to write on in white.
    pub danger_fill: Color,
    pub success: Color,
    /// The line beside a name.
    pub name: Color,
    /// Ruqoku's seal, red on every theme but 電子ペーパー, and the character
    /// cut in it.
    pub seal: Color,
    pub seal_ink: Color,

    pub revision: NoteColors,
    pub foreshadowing: NoteColors,
    pub link: NoteColors,
    pub illustration: NoteColors,
}

impl Colors {
    /// `accent` is one the writer chose over the theme's own, which 電子ペーパー
    /// has no colour to take. `black` puts a dark side on a page of #000.
    pub fn new(theme: &Theme, dark: bool, black: bool, accent: Option<Color>) -> Colors {
        let eink = theme.is_eink();
        let dyes = theme.dyes();
        let accent = accent.filter(|_| !eink);
        let mut c = if dark { Self::dark(dyes, black, accent) } else { Self::light(dyes, accent) };
        if eink {
            c.flatten_for_eink(black);
        }
        c
    }

    /// The squares of the writing history, from a day nothing was written on
    /// to one that doubled its target.
    pub fn depths(&self) -> [Color; DEPTHS] {
        let bare = if self.dark { self.dye.mixed(0.10, self.raised) } else { self.track };
        let part = |share: f32| self.chart.mixed(share, bare);
        let twice = if self.eink { self.ink } else { self.chart.mixed(0.58, self.ink) };
        [bare, part(0.23), part(0.46), part(0.66), self.chart, twice]
    }

    fn light(d: Dyes, accent: Option<Color>) -> Colors {
        let (page, dye) = (d.page, d.dye);
        let ink = Color::hex(0x1F262D);
        let hue = dye.oklch().h;
        let (deep, chart) = if d.gold {
            (Oklch::new(0.535, 0.115, hue).color(), Oklch::new(0.7, 0.145, hue - 5.0).color())
        } else {
            (dye, dye)
        };
        let accent = accent.unwrap_or(deep);
        let share = |pale: f32, gold: f32| if d.gold { gold } else { pale };
        let tint = |v: f32| dye.mixed(v, page);
        let line = dye.mixed(0.5, ink);
        let (obi, obi_open, obi_ink, obi_hollow, obi_frame, obi_warning) = if d.bold {
            let (obi, open) = if d.gold {
                (deep.mixed(0.68, ink), deep.mixed(0.92, ink))
            } else {
                (deep.mixed(0.76, ink), deep.mixed(0.87, page))
            };
            let hollow = Color::WHITE.mixed(0.5, deep);
            (obi, open, Color::WHITE, hollow, Color::WHITE.film(0.12), Color::hex(0xFFC0B0))
        } else {
            let (obi, open) = (tint(share(0.26, 0.42)), tint(share(0.09, 0.15)));
            (obi, open, ink, Color::WHITE, Color::WHITE.film(0.5), Color::hex(0x8F1D0C))
        };
        let picked = accent.oklch();
        let note = |line, text, bright: u32, fill: f32, active: f32| NoteColors {
            line: Color::hex(line),
            text: Color::hex(text),
            fill: Color::hex(bright).mixed(fill, page),
            active: Color::hex(bright).mixed(active, page),
        };
        Colors {
            dark: false,
            eink: false,
            page,
            dye,
            accent,
            chart,
            ink,
            ink2: ink.mixed(0.74, page),
            ink3: ink.mixed(0.57, page),
            board: tint(0.06),
            spine: tint(share(0.08, 0.13)),
            raised: Color::WHITE.mixed(0.72, page),
            well: Color::WHITE.mixed(0.72, page),
            track: tint(share(0.12, 0.22)),
            thumb: tint(0.38),
            hover: dye.film(share(0.15, 0.22)),
            selected: dye.film(share(0.26, 0.40)),
            selected_hover: dye.film(share(0.33, 0.48)),
            selected_ink: ink,
            selected_ink2: ink.mixed(0.88, page),
            line_faint: line.film(0.14),
            line: line.film(0.23),
            line_firm: line.film(0.40),
            rule: line.film(0.12),
            edge: ink,
            primary: deep,
            on_primary: Color::WHITE,
            memo: tint(share(0.13, 0.20)),
            memo_top: tint(share(0.24, 0.36)),
            memo_line: line.film(0.18),
            obi,
            obi_open,
            obi_ink,
            obi_hollow,
            obi_frame,
            obi_warning,
            pick: Oklch::new(0.84, picked.c.min(0.075), picked.h).color(),
            pick_ink: ink,
            found: Color::hex(0xF3C04B),
            found_ink: ink,
            warning: Color::hex(0xC2410C),
            danger: Color::hex(0xB3302A),
            danger_fill: Color::hex(0xB3302A),
            success: Color::hex(0x3F7350),
            name: tint(0.62),
            seal: VERMILION,
            seal_ink: SEAL_PAPER,
            revision: note(0xB08A1E, 0x735700, 0xF2C72C, 0.24, 0.44),
            foreshadowing: note(0x47618F, 0x3F5785, 0x8FA9DC, 0.22, 0.42),
            link: note(0x1D7F78, 0x17665F, 0x4FB5AC, 0.18, 0.34),
            illustration: note(0x8A5596, 0x74457F, 0xC39BD0, 0.20, 0.38),
        }
    }

    fn dark(d: Dyes, black: bool, accent: Option<Color>) -> Colors {
        let (page, ink) = if black { (Color::BLACK, Color::hex(0xECEBEC)) } else { (d.night, Color::hex(0xF8F6F8)) };
        let dye = d.glow;
        let accent = accent.map_or(dye, |a| {
            let a = a.oklch();
            Oklch::new(a.l.max(0.76), a.c.min(0.15), a.h).color()
        });
        let picked = accent.oklch();
        let tint = |v: f32| dye.mixed(v, page);
        let line = dye.mixed(0.66, Color::WHITE);
        let obi = tint(if d.gold { 0.45 } else { 0.38 });
        let note = |line: u32, text: u32, fill: f32, active: f32| NoteColors {
            line: Color::hex(line),
            text: Color::hex(text),
            fill: Color::hex(line).mixed(fill, page),
            active: Color::hex(line).mixed(active, page),
        };
        Colors {
            dark: true,
            eink: false,
            page,
            dye,
            accent,
            chart: dye,
            ink,
            ink2: Color::WHITE.mixed(0.76, page),
            ink3: Color::WHITE.mixed(0.46, page),
            board: page,
            spine: tint(0.08),
            raised: Color::WHITE.mixed(0.11, page),
            well: Color::WHITE.mixed(0.05, page),
            track: tint(0.10),
            thumb: tint(0.38),
            hover: dye.film(0.19),
            selected: dye.film(0.30),
            selected_hover: dye.film(0.37),
            selected_ink: ink,
            selected_ink2: Color::WHITE.mixed(0.90, page),
            line_faint: line.film(0.16),
            line: line.film(0.28),
            line_firm: line.film(0.44),
            rule: line.film(0.13),
            edge: Color::WHITE.mixed(0.34, tint(0.08)),
            primary: dye,
            on_primary: page.mixed(0.70, Color::BLACK),
            memo: tint(0.17),
            memo_top: tint(0.30),
            memo_line: line.film(0.24),
            obi,
            obi_open: tint(0.22),
            obi_ink: Color::WHITE,
            obi_hollow: page.mixed(0.78, obi),
            obi_frame: page.film(0.48),
            obi_warning: Color::hex(0xFFA79C),
            pick: Oklch::new(0.395, picked.c.min(0.075), picked.h).color(),
            pick_ink: Color::WHITE,
            found: Color::hex(0xF7C948),
            found_ink: Color::hex(0x14110A),
            warning: Color::hex(0xFFA15C),
            danger: Color::hex(0xFF8A80),
            danger_fill: Color::hex(0xB3302A),
            success: Color::hex(0x8FCB9F),
            name: tint(0.62),
            seal: VERMILION,
            seal_ink: SEAL_PAPER,
            revision: note(0xF2BD45, 0xF3C65C, 0.19, 0.32),
            foreshadowing: note(0x86B6FB, 0x9CC2FB, 0.21, 0.34),
            link: note(0x55D3C3, 0x6CD8CB, 0.19, 0.31),
            illustration: note(0xD6A3E6, 0xDDB3EA, 0.20, 0.33),
        }
    }

    fn flatten_for_eink(&mut self, black: bool) {
        let grey = |v: u32| Color::hex(v * 0x010101);
        self.eink = true;
        let (grain, flat) = if self.dark { (grey(0x5C), grey(0x3F)) } else { (grey(0xB4), grey(0xD3)) };
        if self.dark {
            self.ink = if black { grey(0xEC) } else { grey(0xE3) };
            self.ink2 = grey(0xB2);
            self.ink3 = grey(0x7E);
            self.chart = grey(0xB2);
            self.obi = grey(0x3B);
            self.memo_line = self.ink3;
            self.found_ink = grey(0x12);
        } else {
            let raised = grey(0xF8);
            self.ink = grey(0x12);
            self.ink2 = grey(0x4B);
            self.ink3 = grey(0x7B);
            self.chart = grey(0x56);
            self.board = grey(0xE7);
            self.spine = grey(0xE7);
            self.raised = raised;
            self.well = raised;
            self.track = grey(0xDE);
            self.thumb = grey(0xA3);
            self.hover = grey(0xD9);
            self.line = grey(0xA8);
            self.line_faint = grey(0xC9);
            self.rule = grey(0xD3);
            self.memo = raised;
            self.memo_top = grey(0xD9);
            self.memo_line = self.ink;
            self.obi = grey(0xDA);
            self.name = grey(0x7B);
            self.edge = self.ink;
            self.found_ink = raised;
        }
        let ink = self.ink;
        self.obi_open = self.page;
        self.obi_hollow = self.page;
        self.obi_frame = self.page;
        self.obi_ink = ink;
        self.obi_warning = ink;
        self.line_firm = ink;
        self.found = ink;
        self.accent = if self.dark { self.dye } else { ink };
        self.selected = ink;
        self.selected_hover = self.ink2;
        self.selected_ink = if self.dark { grey(0x12) } else { grey(0xF8) };
        self.selected_ink2 = self.selected_ink;
        self.primary = ink;
        self.on_primary = self.page;
        self.pick = ink;
        self.pick_ink = self.page;
        self.warning = ink;
        self.danger = ink;
        self.danger_fill = ink;
        self.success = ink;
        self.seal = grey(0x3A);
        self.seal_ink = grey(0xF3);
        self.revision = NoteColors { line: ink, fill: flat, active: grain, text: ink };
        let textured = NoteColors { line: self.ink2, fill: grain, active: self.ink3, text: ink };
        self.foreshadowing = textured;
        self.link = textured;
        self.illustration = textured;
    }

    /// What selected text lies on while the keyboard is elsewhere, the writing
    /// on it staying as it is on the page.
    pub fn pick_idle(&self) -> Color {
        self.pick.grey().mixed(if self.eink { 0.2 } else { 0.6 }, self.page)
    }
}

/// The start screen, a book's jacket in the dye itself with a pattern printed
/// in three tones of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Jacket {
    pub ground: Color,
    /// The pattern's tones: a little lighter than the ground, a little
    /// darker, and nearly paper.
    pub lighter: Color,
    pub darker: Color,
    pub pale: Color,
    pub ink: Color,
    /// The label with the seal and the one with the barcodes.
    pub label: Color,
    pub label_ink: Color,
    /// The line of small print at the foot of the band.
    pub strip: Color,
    pub strip_ink: Color,
    /// The oval with the count in it.
    pub burst: Color,
    pub burst_ink: Color,
    /// The main button, which on a band in the dye itself is paper, or it
    /// would sink into it.
    pub button: Color,
    pub button_ink: Color,
    pub button_hover: Color,
}

impl Jacket {
    pub fn new(theme: &Theme, c: &Colors) -> Jacket {
        let Dyes { gold, bold, .. } = theme.dyes();
        let (page, dye) = (c.page, c.dye);
        let tint = |share: f32| dye.blended(share, page);
        let towards = if c.dark { Color::WHITE } else { Color::BLACK };
        let ink = Color::hex(0x1F262D);
        let strip = c.primary.blended(0.34, Color::hex(0x15181C));
        let light = Jacket {
            ground: dye,
            lighter: dye.blended(if gold { 0.62 } else { 0.76 }, Color::WHITE),
            darker: if gold { dye.blended(0.76, c.primary) } else { dye.blended(0.82, Color::BLACK) },
            pale: page.blended(0.78, dye),
            ink: if gold { ink } else { Color::WHITE },
            label: Color::hex(0xFFFEFB),
            label_ink: ink,
            strip,
            strip_ink: Color::WHITE,
            burst: strip,
            burst_ink: Color::WHITE,
            button: c.primary,
            button_ink: c.on_primary,
            button_hover: towards.mixed(if c.dark { 0.22 } else { 0.12 }, c.primary),
        };
        let grey = |v: u32| Color::hex(v * 0x010101);
        match (c.eink, c.dark) {
            (true, false) => Jacket {
                ground: grey(0xE7),
                darker: grey(0x8A),
                ink: c.ink,
                label: grey(0xF8),
                label_ink: c.ink,
                strip: c.ink,
                burst: c.ink,
                ..light
            },
            (true, true) => Jacket {
                ground: grey(0x1A),
                darker: grey(0x6A),
                ink: c.ink,
                label: grey(0xE3),
                label_ink: grey(0x12),
                strip: Color::BLACK,
                burst: dye,
                burst_ink: c.on_primary,
                ..light
            },
            (false, true) => Jacket {
                ground: tint(0.13),
                lighter: tint(0.30),
                darker: page.blended(0.78, Color::BLACK),
                pale: tint(0.58),
                ink: c.ink,
                label: Color::WHITE.blended(0.88, dye).blended(0.91, page),
                label_ink: Color::hex(0x1D1B1A),
                strip: page.blended(0.70, Color::BLACK),
                burst: dye,
                burst_ink: c.on_primary,
                ..light
            },
            (false, false) if bold => Jacket {
                ground: tint(0.13),
                lighter: tint(0.40),
                darker: tint(0.24),
                pale: tint(0.84),
                ink: c.ink,
                burst: Color::WHITE,
                burst_ink: c.primary,
                button: Color::WHITE,
                button_ink: c.primary,
                button_hover: Color::WHITE.mixed(0.90, c.primary),
                ..light
            },
            (false, false) => light,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Theme {
    BuiltIn(BuiltIn),
    Own(OwnTheme),
}

impl Default for Theme {
    fn default() -> Self {
        Theme::BuiltIn(BuiltIn::default())
    }
}

impl Theme {
    /// The theme of an id, which one that was deleted no longer has.
    pub fn find(id: &str, own: &[OwnTheme]) -> Option<Theme> {
        BuiltIn::from_id(id).map(Theme::BuiltIn).or_else(|| own.iter().find(|t| t.id == id).cloned().map(Theme::Own))
    }

    pub fn id(&self) -> &str {
        match self {
            Theme::BuiltIn(t) => t.id(),
            Theme::Own(t) => &t.id,
        }
    }

    /// Its name as it stands on its cover, in Japanese unless its maker chose
    /// otherwise.
    pub fn name(&self) -> &str {
        match self {
            Theme::BuiltIn(t) => t.name(),
            Theme::Own(t) => &t.name,
        }
    }

    pub fn dyes(&self) -> Dyes {
        match self {
            Theme::BuiltIn(t) => t.dyes(),
            Theme::Own(t) => t.dyes(),
        }
    }

    pub fn is_eink(&self) -> bool {
        matches!(self, Theme::BuiltIn(BuiltIn::Eink))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_theme() -> Vec<Theme> {
        let mut all: Vec<Theme> = BuiltIn::ALL.into_iter().map(Theme::BuiltIn).collect();
        for hue in (0..360).step_by(15) {
            for strength in [0, 40, 57, 100] {
                for paper in [0, 100] {
                    for bold in [false, true] {
                        let own = OwnTheme { hue, strength, paper, bold, ..OwnTheme::draft("own".into()) };
                        all.push(Theme::Own(own));
                    }
                }
            }
        }
        all
    }

    #[test]
    fn a_black_page_keeps_its_dye_and_kons_band_keeps_white_letters() {
        let dark = Colors::new(&Theme::default(), true, false, None);
        let black = Colors::new(&Theme::default(), true, true, None);
        assert_eq!(black.page.to_hex(), 0);
        assert_eq!(black.dye, dark.dye, "a black page leaves the dye alone");
        let kon = Colors::new(&Theme::BuiltIn(BuiltIn::Kon), false, false, None);
        assert!(kon.obi.contrast(Color::WHITE) > 7.0 && kon.obi_ink == Color::WHITE);
    }

    #[test]
    fn writing_can_be_read_in_every_theme_anybody_can_make() {
        let accents = [None, Some(Color::hex(0xB54A32)), Some(Color::hex(0x2C9A97)), Some(Color::hex(0xD07A2C))];
        for theme in every_theme() {
            for (dark, black) in [(false, false), (true, false), (true, true)] {
                for accent in accents {
                    let c = Colors::new(&theme, dark, black, accent);
                    let at = |name: &str, top: Color, ground: Color, least: f32| {
                        let got = top.contrast(ground);
                        assert!(got >= least, "{theme:?} dark={dark} black={black}: {name} is {got:.2}");
                    };
                    at("ink on the page", c.ink, c.page, 9.0);
                    at("small writing on the page", c.ink2, c.page, 4.5);
                    at("ink on a menu", c.ink, c.raised, 9.0);
                    at("small writing on a menu", c.ink2, c.raised, 4.5);
                    at("ink on a chosen row", c.selected_ink, c.selected.over(c.page), 4.5);
                    at("small writing there", c.selected_ink2, c.selected.over(c.page), 4.5);
                    at("ink on the spine", c.ink, c.spine, 7.0);
                    at("ink on the band", c.obi_ink, c.obi, 4.5);
                    at("the button's words", c.on_primary, c.primary, 4.4);
                    at("selected text", c.pick_ink, c.pick, 9.0);
                    if dark {
                        at("its ground on the page", c.pick, c.page, 1.4);
                    }
                    at("selected text without the keyboard", c.ink, c.pick_idle(), 7.0);
                    at("its ground on the page", c.pick_idle(), c.page, 1.2);
                    at("its ground beside the one with the keyboard", c.pick, c.pick_idle(), 1.1);
                    at("ink on a memo", c.ink, c.memo, 7.0);
                    for note in [c.revision, c.foreshadowing, c.link, c.illustration] {
                        at("a note's writing", note.text, c.page, 4.5);
                        at("a highlighted word", c.ink, note.active, if c.eink { 3.0 } else { 4.5 });
                    }
                }
            }
        }
    }

    #[test]
    fn a_jacket_can_be_read_in_every_theme() {
        assert_eq!(Color::WHITE.blended(0.0, Color::BLACK).to_hex(), 0);
        assert_eq!(Color::hex(0x057A92).blended(1.0, Color::WHITE).to_hex(), 0x057A92);
        for theme in every_theme() {
            for (dark, black) in [(false, false), (true, false), (true, true)] {
                let c = Colors::new(&theme, dark, black, None);
                let j = Jacket::new(&theme, &c);
                let at = |name: &str, top: Color, ground: Color, least: f32| {
                    let got = top.contrast(ground);
                    assert!(got >= least, "{theme:?} dark={dark} black={black}: {name} is {got:.2}");
                };
                at("the spine", j.ink, j.ground, 3.0);
                at("the label", j.label_ink, j.label, 9.0);
                at("the strip", j.strip_ink, j.strip, 7.0);
                at("the oval", j.burst_ink, j.burst, 4.4);
                at("the main button", j.button_ink, j.button, 4.4);
                at("the main button pointed at", j.button_ink, j.button_hover, 4.4);
                at("the oval on the band", j.burst, c.obi, 1.5);
            }
        }
        let eink = Theme::BuiltIn(BuiltIn::Eink);
        for dark in [false, true] {
            let j = Jacket::new(&eink, &Colors::new(&eink, dark, false, None));
            for v in [j.ground, j.darker, j.ink, j.label, j.label_ink, j.strip, j.burst, j.burst_ink, j.button] {
                assert!(v.r == v.g && v.g == v.b, "{v:?}");
            }
        }
        let kon = Theme::BuiltIn(BuiltIn::Kon);
        let c = Colors::new(&kon, false, false, None);
        let j = Jacket::new(&kon, &c);
        assert_eq!((j.button, j.ink), (Color::WHITE, c.ink), "a dark band has a pale jacket and a paper button");
    }

    #[test]
    fn a_better_day_stands_out_more_from_the_dialog() {
        for theme in every_theme() {
            for (dark, black) in [(false, false), (true, false), (true, true)] {
                let c = Colors::new(&theme, dark, black, None);
                let seen = c.depths().map(|d| d.contrast(c.raised));
                assert!(seen.windows(2).all(|w| w[0] < w[1]), "{theme:?} dark={dark} black={black}: {seen:?}");
                assert_eq!(c.depths()[4], c.chart);
            }
        }
    }

    #[test]
    fn colours_survive_the_way_to_oklch_and_back() {
        for hex in [0x000000, 0xFFFFFF, 0xD4B25C, 0x057A92, 0xA95265, 0x1F262D] {
            assert_eq!(Color::hex(hex).oklch().color().to_hex(), hex, "{hex:06X}");
        }
        let too_strong = Oklch::new(0.53, 0.4, 250.0).color();
        assert!((too_strong.oklch().h - 250.0).abs() < 0.5);
    }

    #[test]
    fn a_theme_travels_as_one_line() {
        let ayame = OwnTheme::draft("own1".into());
        assert_eq!(ayame.name, "菖蒲");
        assert_eq!(ayame.reading(), "あやめ");
        assert_eq!(ayame.code(), "菖蒲/325/60/35");
        assert_eq!(OwnTheme::from_code("菖蒲/325/60/35", "own1".into()), Ok(ayame.clone()));
        let bold = OwnTheme { bold: true, ..ayame };
        assert_eq!(bold.code(), "菖蒲/325/60/35/濃");
        assert_eq!(OwnTheme::from_code(" 菖蒲 ／３２５／６０／３５／濃 ", "own1".into()), Ok(bold));
        let rounded = OwnTheme::from_code("a/1.5/250/3", "x".into()).unwrap();
        assert_eq!((rounded.hue, rounded.strength), (2, 100));
        let short = OwnTheme::from_code("Morning Sun/350/40/12", "x".into()).unwrap();
        assert_eq!(short.name, "Morning");
        let far = OwnTheme::from_code("とても長い名前の配色です/700/500/101", "x".into()).unwrap();
        assert_eq!((far.name.chars().count(), far.hue, far.strength, far.paper), (NAME_LIMIT, 340, 100, 100));
    }

    #[test]
    fn a_bad_written_theme_says_which_part_failed() {
        for (bad, key, part) in [
            ("", "look.code_shape", ""),
            ("菖蒲", "look.code_shape", ""),
            ("菖蒲/325/60", "look.code_shape", ""),
            ("/325/60/35", "look.code_shape", ""),
            ("\0/325/60/35", "look.code_shape", ""),
            ("菖蒲/325/60/", "look.code_shape", ""),
            ("菖蒲/325/60/35/濃/extra", "look.code_shape", ""),
            ("菖蒲/赤/60/35", "look.code_hue", "赤"),
            ("菖蒲/1e999/60/35", "look.code_hue", "1e999"),
            ("菖蒲/325/-6/35", "look.code_strength", "-6"),
            ("菖蒲/325/60/35%", "look.code_paper", "35%"),
            ("菖蒲/325/60/35/薄", "look.code_band", "薄"),
        ] {
            assert_eq!(OwnTheme::from_code(bad, "x".into()), Err((key, part)), "{bad}");
        }
    }

    #[test]
    fn a_name_fits_its_cover_and_its_written_line() {
        assert_eq!(OwnTheme::clean_name("  夜明け "), "夜明け");
        assert_eq!(OwnTheme::clean_name("朝/夕／\n夜"), "朝夕夜");
        assert_eq!(OwnTheme::clean_name("とても長い名前の配色"), "とても長い名前の");
        let nameless = OwnTheme { name: " / ".into(), ..OwnTheme::draft("own1".into()) };
        assert_eq!(nameless.clamped().name, "菖蒲", "it can always be read out and written down");
    }

    #[test]
    fn a_new_theme_never_takes_an_id_something_still_points_at() {
        assert_eq!(OwnTheme::fresh_id([]), "own1");
        assert_eq!(OwnTheme::fresh_id(["own1", "own18446744073709551615"]), "own2");
        assert_eq!(OwnTheme::fresh_id(["wara", "own2", "own10", "ownership"]), "own11");
    }

    #[test]
    fn a_copy_starts_from_the_colours_it_copies() {
        for theme in BuiltIn::ALL.into_iter().filter(|t| *t != BuiltIn::Eink) {
            let copy = OwnTheme::from_built_in(theme, "own1".into());
            let (was, now) = (theme.dyes(), copy.dyes());
            assert_eq!((was.gold, was.bold), (now.gold, now.bold), "{theme:?}");
            let apart = |a: Color, b: Color| (a.r - b.r).abs().max((a.g - b.g).abs()).max((a.b - b.b).abs());
            assert!(apart(was.page, now.page) < 0.05, "{theme:?}");
            assert!(apart(was.dye, now.dye) < 0.13, "{theme:?}: {:06X} {:06X}", was.dye.to_hex(), now.dye.to_hex());
        }
    }

    #[test]
    fn a_colour_is_named_after_the_nearest_traditional_one() {
        let named = |hue, strength| OwnTheme { hue, strength, ..OwnTheme::draft(String::new()) }.traditional().0;
        assert_eq!(named(325, 60), "菖蒲");
        assert_eq!(named(325, 5), "墨染");
        let ruri = Color::hex(0x1E50A2).oklch().h.round() as u16;
        assert_eq!(named(ruri, 60), "瑠璃");
    }

    #[test]
    fn e_paper_takes_no_colour() {
        let eink = Theme::BuiltIn(BuiltIn::Eink);
        for dark in [false, true] {
            let c = Colors::new(&eink, dark, false, Some(Color::hex(0xB54A32)));
            let grounds = [c.page, c.obi, c.pick, c.pick_idle(), c.found, c.revision.fill, c.foreshadowing.fill];
            for v in grounds.into_iter().chain([c.accent, c.primary, c.seal, c.seal_ink]) {
                assert!(v.r == v.g && v.g == v.b, "{v:?}");
            }
            assert_eq!((c.pick, c.pick_ink), (c.ink, c.page), "selected text is turned round");
        }
        let wara = Colors::new(&Theme::BuiltIn(BuiltIn::Wara), true, false, None);
        assert_eq!(wara.seal.to_hex(), 0xC8372D, "the seal is red whatever the theme's dye is");
    }

    #[test]
    fn a_grey_keeps_how_light_a_colour_is() {
        let (yellow, blue) = (Color::hex(0xF2C72C).grey(), Color::hex(0x2F5BD0).grey());
        for v in [yellow, blue] {
            let v = v.to_hex();
            assert!((v >> 16) == (v & 0xFF) && ((v >> 8) & 0xFF) == (v & 0xFF), "{v:06X}");
        }
        assert!(yellow.r > blue.r + 0.25, "two labels as strong as each other stay apart: {yellow:?} {blue:?}");
        assert_eq!(Color::hex(0x808080).grey().to_hex(), 0x808080);
        assert_eq!(Color::hex(0xFF0000).film(0.5).grey().a, 0.5);
    }

    #[test]
    fn a_theme_is_found_by_its_id() {
        let own = [OwnTheme::draft("own1".into())];
        assert_eq!(Theme::find("kon", &own), Some(Theme::BuiltIn(BuiltIn::Kon)));
        assert_eq!(Theme::find("own1", &own).map(|t| t.name().to_owned()), Some("菖蒲".into()));
        assert_eq!(Theme::find("own2", &own), None);
    }
}
