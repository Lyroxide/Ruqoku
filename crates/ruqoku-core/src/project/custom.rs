//! Project-defined custom fields and item values (§7.4, MD-6–MD-8, §19.4–§19.5).

use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};

use crate::timestamp::{self, Day};

/// The kind of values a custom field holds (MD-6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CustomFieldType {
    Text,
    Number,
    Date,
    Checkbox,
    Choice,
}

impl CustomFieldType {
    pub const ALL: [CustomFieldType; 5] = [
        CustomFieldType::Text,
        CustomFieldType::Number,
        CustomFieldType::Date,
        CustomFieldType::Checkbox,
        CustomFieldType::Choice,
    ];

    pub fn toml_name(self) -> &'static str {
        match self {
            CustomFieldType::Text => "text",
            CustomFieldType::Number => "number",
            CustomFieldType::Date => "date",
            CustomFieldType::Checkbox => "checkbox",
            CustomFieldType::Choice => "choice",
        }
    }

    pub fn from_toml_name(s: &str) -> Option<Self> {
        match s {
            "text" => Some(CustomFieldType::Text),
            "number" => Some(CustomFieldType::Number),
            "date" => Some(CustomFieldType::Date),
            "checkbox" => Some(CustomFieldType::Checkbox),
            "choice" => Some(CustomFieldType::Choice),
            _ => None,
        }
    }

    /// The catalogue key for this field type's name.
    pub fn key(self) -> &'static str {
        match self {
            CustomFieldType::Text => "custom_field.type.text",
            CustomFieldType::Number => "custom_field.type.number",
            CustomFieldType::Date => "custom_field.type.date",
            CustomFieldType::Checkbox => "custom_field.type.checkbox",
            CustomFieldType::Choice => "custom_field.type.choice",
        }
    }
}

/// One option of a [`CustomFieldKind::Choice`] field (§19.4). Items refer to it
/// by `id`, so renaming or recolouring never touches item files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChoiceOption {
    pub id: String,
    pub name: String,
    /// Optional `#RRGGBB` colour.
    pub color: Option<String>,
}

/// The type and type-specific configuration of a [`CustomField`].
/// Options exist only on [`CustomFieldKind::Choice`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CustomFieldKind {
    Text,
    Number,
    Date,
    Checkbox,
    Choice(Vec<ChoiceOption>),
}

impl CustomFieldKind {
    pub fn from_type(field_type: CustomFieldType) -> Self {
        match field_type {
            CustomFieldType::Text => CustomFieldKind::Text,
            CustomFieldType::Number => CustomFieldKind::Number,
            CustomFieldType::Date => CustomFieldKind::Date,
            CustomFieldType::Checkbox => CustomFieldKind::Checkbox,
            CustomFieldType::Choice => CustomFieldKind::Choice(Vec::new()),
        }
    }

    pub fn field_type(&self) -> CustomFieldType {
        match self {
            CustomFieldKind::Text => CustomFieldType::Text,
            CustomFieldKind::Number => CustomFieldType::Number,
            CustomFieldKind::Date => CustomFieldType::Date,
            CustomFieldKind::Checkbox => CustomFieldType::Checkbox,
            CustomFieldKind::Choice(_) => CustomFieldType::Choice,
        }
    }

    pub fn options(&self) -> &[ChoiceOption] {
        match self {
            CustomFieldKind::Choice(opts) => opts,
            _ => &[],
        }
    }
}

/// A project-defined custom field (§7.4, §19.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomField {
    pub id: String,
    pub name: String,
    pub kind: CustomFieldKind,
}

impl CustomField {
    pub fn option(&self, id: &str) -> Option<&ChoiceOption> {
        self.kind.options().iter().find(|o| o.id == id)
    }
}

/// A finite decimal number for a `Number` custom field (MD-6).
/// Rejects NaN and infinities, and normalises `-0.0` to `0.0`.
#[derive(Clone, Copy, Debug)]
pub struct CustomNumber(f64);

impl CustomNumber {
    pub fn new(n: f64) -> Option<Self> {
        if !n.is_finite() {
            return None;
        }
        Some(CustomNumber(if n == 0.0 { 0.0 } else { n }))
    }

    pub fn get(self) -> f64 {
        self.0
    }

    pub fn sum(values: impl IntoIterator<Item = CustomNumber>) -> Option<Self> {
        const SCALE: f64 = 1_000_000_000.0;
        const MAX_SCALED: f64 = 1e15;
        let mut any = false;
        let mut float_sum = 0.0;
        let mut scaled: Option<i128> = Some(0);
        for n in values {
            any = true;
            let v = n.0;
            float_sum += v;
            if let Some(acc) = scaled {
                if v.abs() <= MAX_SCALED {
                    let rounded = (v * SCALE).round();
                    if rounded / SCALE == v {
                        scaled = acc.checked_add(rounded as i128);
                    } else {
                        scaled = None;
                    }
                } else {
                    scaled = None;
                }
            }
        }
        if !any {
            return None;
        }
        match scaled {
            Some(ticks) => Self::new(ticks as f64 / SCALE),
            None => Self::new(float_sum),
        }
    }

    /// Parses ASCII or full-width digits with an optional leading sign and
    /// decimal point, ignoring grouping commas and spaces.
    pub fn parse(s: &str) -> Option<Self> {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return None;
        }
        let mut chars = trimmed.chars().peekable();
        let mut buf = String::with_capacity(trimmed.len());
        if let Some(&c) = chars.peek() {
            match c {
                '+' | '＋' => {
                    chars.next();
                }
                '-' | '－' | '−' => {
                    buf.push('-');
                    chars.next();
                }
                _ => {}
            }
        }
        let mut has_digit = false;
        let mut has_dot = false;
        for c in chars {
            match c {
                '0'..='9' => {
                    buf.push(c);
                    has_digit = true;
                }
                '０'..='９' => {
                    let d = (c as u32 - '０' as u32) as u8;
                    buf.push((b'0' + d) as char);
                    has_digit = true;
                }
                '.' | '．' => {
                    if has_dot {
                        return None;
                    }
                    has_dot = true;
                    buf.push('.');
                }
                ',' | '_' | ' ' | '\u{3000}' => {}
                _ => return None,
            }
        }
        if !has_digit {
            return None;
        }
        buf.parse::<f64>().ok().and_then(Self::new)
    }

    /// Clean decimal without trailing `.0` for integers and never `-0`.
    pub fn format_plain(self) -> String {
        let n = if self.0 == 0.0 { 0.0 } else { self.0 };
        n.to_string()
    }

    /// Clean decimal with thousands commas on the integer part and Unicode
    /// minus (`−`) for negative numbers.
    pub fn format_grouped(self) -> String {
        let plain = self.format_plain();
        let (neg, rest) = match plain.strip_prefix('-') {
            Some(r) => (true, r),
            None => (false, plain.as_str()),
        };
        let (int_part, frac_part) = match rest.split_once('.') {
            Some((i, f)) => (i, Some(f)),
            None => (rest, None),
        };
        let mut out = String::with_capacity(plain.len() + int_part.len() / 3 + 3);
        if neg {
            out.push('−');
        }
        let bytes = int_part.as_bytes();
        let len = bytes.len();
        for (i, &b) in bytes.iter().enumerate() {
            if i > 0 && (len - i) % 3 == 0 {
                out.push(',');
            }
            out.push(b as char);
        }
        if let Some(frac) = frac_part {
            out.push('.');
            out.push_str(frac);
        }
        out
    }
}

impl PartialEq for CustomNumber {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}

impl Eq for CustomNumber {}

impl Ord for CustomNumber {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

impl PartialOrd for CustomNumber {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Hash for CustomNumber {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.to_bits().hash(state);
    }
}

impl fmt::Display for CustomNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format_plain())
    }
}

/// A typed custom field value projected against a [`CustomField`] definition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CustomValue {
    Text(String),
    Number(CustomNumber),
    Date(Day),
    Checkbox(bool),
    Choice(String),
}

impl CustomValue {
    pub fn field_type(&self) -> CustomFieldType {
        match self {
            CustomValue::Text(_) => CustomFieldType::Text,
            CustomValue::Number(_) => CustomFieldType::Number,
            CustomValue::Date(_) => CustomFieldType::Date,
            CustomValue::Checkbox(_) => CustomFieldType::Checkbox,
            CustomValue::Choice(_) => CustomFieldType::Choice,
        }
    }
}

/// Lossless scalar stored under `[custom]` in `item.toml` (§19.5).
/// `Item::from_toml` parses without [`super::Manifest`], and both `Text` and
/// `Choice` values are TOML strings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CustomScalar {
    Str(String),
    Number(CustomNumber),
    Date(Day),
    Bool(bool),
}

impl CustomScalar {
    pub fn to_toml(&self) -> toml_edit::Item {
        match self {
            CustomScalar::Str(s) => toml_edit::value(s.as_str()),
            CustomScalar::Number(n) => {
                let v = n.get();
                if v.fract() == 0.0 && v >= i64::MIN as f64 && v < i64::MAX as f64 && (v as i64 as f64) == v {
                    toml_edit::value(v as i64)
                } else {
                    toml_edit::value(v)
                }
            }
            CustomScalar::Date(d) => timestamp::day_to_toml(*d),
            CustomScalar::Bool(b) => toml_edit::value(*b),
        }
    }

    pub fn from_toml(item: &toml_edit::Item) -> Option<Self> {
        if let Some(s) = item.as_str() {
            Some(CustomScalar::Str(s.to_string()))
        } else if let Some(b) = item.as_bool() {
            Some(CustomScalar::Bool(b))
        } else if let Some(i) = item.as_integer() {
            CustomNumber::new(i as f64).map(CustomScalar::Number)
        } else if let Some(f) = item.as_float() {
            CustomNumber::new(f).map(CustomScalar::Number)
        } else if item.as_datetime().is_some() {
            timestamp::day_from_toml(Some(item)).map(CustomScalar::Date)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn custom_field_type_metadata_and_round_trip() {
        for ty in CustomFieldType::ALL {
            assert_eq!(CustomFieldType::from_toml_name(ty.toml_name()), Some(ty));
            assert!(ty.key().starts_with("custom_field.type."));
            let kind = CustomFieldKind::from_type(ty);
            assert_eq!(kind.field_type(), ty);
            assert!(kind.options().is_empty());
        }
        assert_eq!(CustomFieldType::from_toml_name("unknown"), None);
    }

    #[test]
    fn custom_number_parsing_normalization_ordering_and_formatting() {
        assert_eq!(CustomNumber::new(f64::NAN), None);
        assert_eq!(CustomNumber::new(f64::INFINITY), None);
        assert_eq!(CustomNumber::new(f64::NEG_INFINITY), None);

        let zero = CustomNumber::new(0.0).unwrap();
        let neg_zero = CustomNumber::new(-0.0).unwrap();
        assert_eq!(zero, neg_zero);
        assert_eq!(zero.format_plain(), "0");
        assert_eq!(neg_zero.format_plain(), "0");
        assert_eq!(neg_zero.format_grouped(), "0");

        let mut set = HashSet::new();
        set.insert(zero);
        assert!(set.contains(&neg_zero));

        assert_eq!(CustomNumber::parse("42").unwrap().get(), 42.0);
        assert_eq!(CustomNumber::parse("+42").unwrap().get(), 42.0);
        assert_eq!(CustomNumber::parse("-42").unwrap().get(), -42.0);
        assert_eq!(CustomNumber::parse("−42").unwrap().get(), -42.0);
        assert_eq!(CustomNumber::parse("－４２").unwrap().get(), -42.0);
        assert_eq!(CustomNumber::parse("＋１,２３４．５").unwrap().get(), 1234.5);
        assert_eq!(CustomNumber::parse(" 1,234_567.25 ").unwrap().get(), 1_234_567.25);
        assert_eq!(CustomNumber::parse("\u{3000}１２ ３４５．５\u{3000}").unwrap().get(), 12_345.5);
        assert_eq!(CustomNumber::parse("-0.0").unwrap(), zero);
        assert_eq!(CustomNumber::parse(".5").unwrap().get(), 0.5);
        assert_eq!(CustomNumber::parse("5.").unwrap().get(), 5.0);

        for bad in ["", "   ", "-", "+", ".", "-.", "1.2.3", "1e5", "NaN", "inf", "abc", "12-3", "--5", "12\n3"] {
            assert_eq!(CustomNumber::parse(bad), None, "{bad:?}");
        }
        assert_eq!(CustomNumber::parse(&"9".repeat(400)), None);

        assert_eq!(CustomNumber::new(42.0).unwrap().format_plain(), "42");
        assert_eq!(CustomNumber::new(12.5).unwrap().format_plain(), "12.5");
        assert_eq!(CustomNumber::new(-1234.0).unwrap().format_plain(), "-1234");
        assert_eq!(CustomNumber::new(1234.5).unwrap().to_string(), "1234.5");

        assert_eq!(CustomNumber::new(999.0).unwrap().format_grouped(), "999");
        assert_eq!(CustomNumber::new(1000.0).unwrap().format_grouped(), "1,000");
        assert_eq!(CustomNumber::new(1234.5).unwrap().format_grouped(), "1,234.5");
        assert_eq!(CustomNumber::new(1_234_567.89).unwrap().format_grouped(), "1,234,567.89");
        assert_eq!(CustomNumber::new(-1234.0).unwrap().format_grouped(), "−1,234");
        assert_eq!(CustomNumber::new(-12.5).unwrap().format_grouped(), "−12.5");

        let mut nums = [
            CustomNumber::new(10.0).unwrap(),
            CustomNumber::new(-2.5).unwrap(),
            CustomNumber::new(0.0).unwrap(),
            CustomNumber::new(2.5).unwrap(),
        ];
        nums.sort();
        assert_eq!(
            nums.map(CustomNumber::get),
            [-2.5, 0.0, 2.5, 10.0]
        );

        for n in nums {
            assert_eq!(CustomNumber::parse(&n.format_plain()), Some(n));
            assert_eq!(CustomNumber::parse(&n.format_grouped()), Some(n));
        }
    }

    #[test]
    fn custom_scalar_toml_round_trip() {
        let day = Day::from_calendar_date(1998, time::Month::July, 21).unwrap();
        let cases = [
            CustomScalar::Str("京都".into()),
            CustomScalar::Str("1998-07-21".into()),
            CustomScalar::Number(CustomNumber::new(42.0).unwrap()),
            CustomScalar::Number(CustomNumber::new(-12.5).unwrap()),
            CustomScalar::Date(day),
            CustomScalar::Bool(true),
            CustomScalar::Bool(false),
        ];
        for c in cases {
            let item = c.to_toml();
            assert_eq!(CustomScalar::from_toml(&item), Some(c));
        }
        assert!(CustomScalar::Number(CustomNumber::new(42.0).unwrap()).to_toml().as_integer() == Some(42));
        assert!(CustomScalar::Number(CustomNumber::new(42.5).unwrap()).to_toml().as_float() == Some(42.5));
        assert!(CustomScalar::Date(day).to_toml().as_datetime().is_some());

        let full_dt: toml_edit::Datetime = "2027-03-31T09:00:00Z".parse().unwrap();
        assert_eq!(CustomScalar::from_toml(&toml_edit::value(full_dt)), None);
        assert_eq!(CustomScalar::from_toml(&toml_edit::value(f64::NAN)), None);
        assert_eq!(CustomScalar::from_toml(&toml_edit::value(f64::INFINITY)), None);
        assert_eq!(CustomScalar::from_toml(&toml_edit::Item::Table(toml_edit::Table::new())), None);
        assert_eq!(CustomScalar::from_toml(&toml_edit::value(toml_edit::Array::new())), None);
    }

    #[test]
    fn custom_number_sum_avoids_binary_float_drift() {
        let sum = CustomNumber::sum([CustomNumber::new(0.1).unwrap(), CustomNumber::new(0.2).unwrap()]);
        assert_eq!(sum, CustomNumber::new(0.3));
        let sum = CustomNumber::sum([CustomNumber::new(66.6).unwrap(), CustomNumber::new(0.1).unwrap()]);
        assert_eq!(sum, CustomNumber::new(66.7));
        assert_eq!(CustomNumber::sum([]), None);
    }
}
