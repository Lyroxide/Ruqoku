//! The writer's scan settings, separate from source text, results and optional spelling packs.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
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
    pub fn validate(&self) -> Result<(), SettingsError> {
        if !(20..=5000).contains(&self.window)
            || !(2..=20).contains(&self.min_repeats)
            || !(2..=20).contains(&self.ending_run)
        {
            return Err(SettingsError::Threshold);
        }
        let mut used = std::collections::HashSet::new();
        for group in &self.groups {
            if group.len() < 2 || group.iter().any(|s| s.trim().is_empty() || !used.insert(s.trim())) {
                return Err(SettingsError::SpellingGroup);
            }
        }
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("Window must be 20-5000; repetition and ending thresholds must be 2-20")]
    Threshold,
    #[error("Each custom group needs at least two distinct, non-overlapping spellings")]
    SpellingGroup,
}
