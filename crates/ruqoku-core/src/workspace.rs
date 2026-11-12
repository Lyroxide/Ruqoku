//! Machine-local workspace state (`.ruqoku/workspace.json`, §15 scopes, SH-2, SH-4).

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::fsx;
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaneState {
    pub item: Option<String>,
    pub mode: Option<WritingMode>,
    pub zoom: f32,
}

impl Default for PaneState {
    fn default() -> Self {
        PaneState { item: None, mode: None, zoom: 1.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceState {
    pub tree_visible: bool,
    pub tree_width: f32,
    pub expanded: Vec<String>,
    pub pane: PaneState,
    /// Caret and scroll per document (ED-22).
    pub carets: HashMap<String, CaretState>,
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
            pane: PaneState::default(),
            carets: HashMap::new(),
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

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        fsx::write_atomic(path, &self.to_bytes())
    }
}
