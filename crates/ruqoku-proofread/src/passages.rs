use std::collections::HashMap;

use unicode_segmentation::UnicodeSegmentation;

use crate::{Ending, Form, Hit, Report};

impl Report {
    /// Pass the forms still visible after filtering by document and voice.
    /// Keep occurrences with the same surroundings but a different spelling.
    pub fn same_context(&self, forms: &[Form]) -> Vec<Hit> {
        struct Uses {
            first_form: usize,
            mixed: bool,
            hits: Vec<Hit>,
        }
        let mut contexts = HashMap::new();
        for (i, form) in forms.iter().enumerate() {
            for &hit in &form.hits {
                let line = &self.scenes[hit.scene as usize].doc.para(hit.paragraph as usize).text;
                let left = &line[..hit.start as usize];
                let right = &line[hit.end as usize..];
                let left = &left[left.grapheme_indices(true).rev().nth(2).map_or(0, |(at, _)| at)..];
                let right = &right[..right.grapheme_indices(true).nth(3).map_or(right.len(), |(at, _)| at)];
                let chars = left.chars().chain(right.chars());
                if chars.clone().any(|c| matches!(c, '「' | '」') || (self.extra_quotes && "『』《》".contains(c)))
                    || chars.filter(|c| c.is_alphanumeric()).count() < 5
                {
                    continue;
                }
                let uses = contexts.entry((hit.quoted, left, right)).or_insert_with(|| Uses {
                    first_form: i,
                    mixed: false,
                    hits: Vec::new(),
                });
                uses.mixed |= i != uses.first_form;
                uses.hits.push(hit);
            }
        }
        let mut hits: Vec<_> = contexts.into_values().filter(|uses| uses.mixed).flat_map(|uses| uses.hits).collect();
        hits.sort_unstable_by_key(|h| (h.scene, h.paragraph, h.start));
        hits
    }

    /// Longer written endings within a run of た. Select the complete suffix.
    pub fn suffixes(&self, run: &Ending) -> Vec<Form> {
        if run.ending != "た" {
            return Vec::new();
        }
        let mut forms: Vec<Form> = Vec::new();
        for &hit in &run.hits {
            let line = &self.scenes[hit.scene as usize].doc.para(hit.paragraph as usize).text;
            let before = &line[..hit.end as usize];
            let suffix = ["なかった", "ました", "でした", "だった", "ていた", "でいた", "かった", "なった"]
                .into_iter()
                .find(|s| before.ends_with(s))
                .unwrap_or("た");
            let hit = Hit { start: hit.end - suffix.len() as u32, ..hit };
            if let Some(form) = forms.iter_mut().find(|f| f.text == suffix) {
                form.hits.push(hit);
            } else {
                forms.push(Form { text: suffix.into(), hits: vec![hit] });
            }
        }
        if forms.len() == 1 && forms[0].text == "た" {
            return Vec::new();
        }
        forms.sort_by_key(|f| std::cmp::Reverse(f.hits.len()));
        forms
    }
}
