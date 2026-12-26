//! Japanese prose diagnostics on a snapshot of the manuscript.

use ruqoku_core::doc::Document;

mod context;
mod endings;
mod engine;
mod inflect;
mod lexicon;
mod names;
mod nearby;
mod terms;
mod text;

pub use engine::{analyze, analyze_cancellable};
pub use text::Counts;
use text::Part;

/// Check a selected spelling pack even when no manuscript is open.
pub fn validate_pack(pack: &str) -> Result<usize, String> {
    lexicon::visit_pack(pack, |_| {})
}

#[derive(Debug, Default)]
pub struct Book {
    pub names: Vec<String>,
    pub scenes: Vec<Document>,
}

#[derive(Clone)]
pub struct Settings {
    pub window: u32,
    pub min_repeats: usize,
    pub ending_run: usize,
    pub infer_continuations: bool,
    pub extra_quotes: bool,
    pub ignore: Vec<String>,
    pub names: Vec<String>,
    pub phrases: Vec<String>,
    pub groups: Vec<Vec<String>>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            window: 600,
            min_repeats: 2,
            ending_run: 3,
            infer_continuations: true,
            extra_quotes: false,
            ignore: Vec::new(),
            names: Vec::new(),
            phrases: Vec::new(),
            groups: Vec::new(),
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<(), String> {
        if !(20..=5000).contains(&self.window)
            || !(2..=20).contains(&self.min_repeats)
            || !(2..=20).contains(&self.ending_run)
        {
            return Err("Window must be 20-5000; repetition and ending thresholds must be 2-20".into());
        }
        let mut used = std::collections::HashSet::new();
        for group in &self.groups {
            if group.len() < 2 || group.iter().any(|s| s.trim().is_empty() || !used.insert(s.trim())) {
                return Err("Each custom group needs at least two distinct, non-overlapping spellings".into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct Report {
    pub scenes: Vec<Scene>,
    pub narration: Counts,
    pub dialogue: Counts,
    pub words: Vec<Word>,
    pub terms: Vec<Form>,
    pub repeats: Vec<Repeat>,
    pub endings: Vec<Ending>,
    pub spellings: Vec<Spelling>,
    pub pack_groups: usize,
}

#[derive(Debug, Default)]
pub struct Scene {
    pub doc: Document,
    pub narration: Counts,
    pub dialogue: Counts,
    pub unmatched_quotes: usize,
    pub unmatched_marks: Vec<Hit>,
    pub continued_marks: Vec<Hit>,
    pub dash_marks: Vec<Hit>,
}

/// Zero-based paragraph and half-open UTF-8 byte range within the visible text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    pub scene: u32,
    pub paragraph: u32,
    pub start: u32,
    pub end: u32,
    pub quoted: bool,
}

impl Part<'_> {
    pub(crate) fn hit(&self, scene: usize, start: usize, end: usize) -> Hit {
        Hit {
            scene: scene as u32,
            paragraph: self.paragraph as u32,
            start: (self.offset + start) as u32,
            end: (self.offset + end) as u32,
            quoted: self.quoted,
        }
    }
}

#[derive(Debug)]
pub struct Word {
    pub text: String,
    pub base: String,
    pub style: bool,
    pub hidden: Option<&'static str>,
    pub hits: Vec<Hit>,
}

#[derive(Debug)]
pub struct Repeat {
    pub text: String,
    pub distance: u32,
    pub phrase: bool,
    pub style: bool,
    pub hits: Vec<Hit>,
}

#[derive(Debug)]
pub struct Ending {
    pub ending: String,
    pub past: bool,
    pub hits: Vec<Hit>,
}

#[derive(Debug)]
pub struct Spelling {
    pub label: String,
    pub source: &'static str,
    pub forms: Vec<Form>,
    pub uncertain: Vec<Hit>,
}

#[derive(Debug)]
pub struct Form {
    pub text: String,
    pub hits: Vec<Hit>,
}

impl Form {
    pub fn has_kanji(&self) -> bool {
        self.text.contains(text::han)
    }
}

impl Spelling {
    fn new(label: &str, source: &'static str, forms: &[&str]) -> Self {
        Self {
            label: label.to_string(),
            source,
            forms: forms.iter().map(|&s| Form { text: s.to_owned(), hits: Vec::new() }).collect(),
            uncertain: Vec::new(),
        }
    }
}
