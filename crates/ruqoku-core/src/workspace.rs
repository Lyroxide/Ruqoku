//! Machine-local workspace state (`.ruqoku/workspace.json`, §15 scopes, SH-2, SH-4).
//! The project writes it through its save queue.

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Deserializer, Serialize};

use crate::export::Profile;
use crate::project::{ItemId, WritingMode};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CaretState {
    pub para: usize,
    pub off: usize,
    /// Scroll offset along the block axis, in layout pixels.
    #[serde(default)]
    pub scroll: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

/// One pane of the layout (§3.4): what it shows, its writing mode (`None`
/// for the project's default), its zoom, and where it left each document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaneState {
    pub item: Option<ItemId>,
    pub mode: Option<WritingMode>,
    pub zoom: f32,
    /// Caret and scroll per document, in this pane (ED-22).
    pub carets: HashMap<ItemId, CaretState>,
}

impl Default for PaneState {
    fn default() -> Self {
        PaneState { item: None, mode: None, zoom: 1.0, carets: HashMap::new() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceState {
    pub tree_visible: bool,
    pub tree_width: f32,
    pub expanded: Vec<ItemId>,
    /// The panes from left to right (SH-4, PN-1).
    pub panes: Vec<PaneState>,
    pub active_pane: usize,
    pub window: Option<WindowState>,
    /// The profile last used for Copy for posting in this project (EX-1).
    /// One this version does not know reads as none.
    #[serde(deserialize_with = "known_or_none")]
    pub last_profile: Option<Profile>,
}

/// A value this version knows, or None, so that one unknown value does not
/// lose the rest of the state.
fn known_or_none<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(d: D) -> Result<Option<T>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v).ok())
}

impl Default for WorkspaceState {
    fn default() -> Self {
        WorkspaceState {
            tree_visible: true,
            tree_width: 240.0,
            expanded: Vec::new(),
            panes: Vec::new(),
            active_pane: 0,
            window: None,
            last_profile: None,
        }
    }
}

impl WorkspaceState {
    pub fn load(path: &Path) -> WorkspaceState {
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let id = ItemId::generate();
        let mut s = WorkspaceState { last_profile: Some(Profile::Narou), ..WorkspaceState::default() };
        s.expanded.push(id.clone());
        s.panes.push(PaneState { item: Some(id.clone()), ..PaneState::default() });
        s.panes[0].carets.insert(id, CaretState { para: 2, off: 3, scroll: 10.0 });
        let back: WorkspaceState = serde_json::from_slice(&s.to_bytes()).unwrap();
        assert_eq!(back, s);
    }

    /// A profile this version does not know is forgotten, and nothing else is.
    #[test]
    fn unknown_profile_reads_as_none() {
        let s: WorkspaceState =
            serde_json::from_str(r#"{"tree_width": 300.0, "last_profile": "profile.kakuyomu"}"#).unwrap();
        assert_eq!((s.tree_width, s.last_profile), (300.0, None));
        let s: WorkspaceState = serde_json::from_str(r#"{"last_profile": "kakuyomu"}"#).unwrap();
        assert_eq!(s.last_profile, Some(Profile::Kakuyomu));
    }
}
