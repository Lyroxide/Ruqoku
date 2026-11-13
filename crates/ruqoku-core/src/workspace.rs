//! Machine-local workspace state (`.ruqoku/workspace.json`, §15 scopes, SH-2, SH-4).
//! The project writes it through its save queue.

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::project::WritingMode;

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
    pub item: Option<String>,
    pub mode: Option<WritingMode>,
    pub zoom: f32,
    /// Caret and scroll per document, in this pane (ED-22).
    pub carets: HashMap<String, CaretState>,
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
    pub expanded: Vec<String>,
    /// The panes from left to right (SH-4, PN-1).
    pub panes: Vec<PaneState>,
    pub active_pane: usize,
    pub window: Option<WindowState>,
    /// The profile last used for Copy for posting in this project (EX-1).
    pub last_profile: Option<String>,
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
