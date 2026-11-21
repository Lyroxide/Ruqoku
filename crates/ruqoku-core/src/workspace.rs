//! Machine-local workspace state (`.ruqoku/workspace.json`, §15 scopes, SH-2, SH-4).
//! The project writes it through its save queue.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};

use crate::export::Profile;
use crate::import;
use crate::layout::Layout;
use crate::project::{ItemId, WritingMode};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CaretState {
    pub para: usize,
    pub off: usize,
    /// Scroll offset along the block axis, in layout pixels.
    #[serde(default)]
    pub scroll: f32,
}

/// The project window's place on screen (SH-4), in logical pixels. For a
/// maximised window, the place it returns to when it is restored.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

/// The smallest window, in logical pixels (SH-3).
pub const MIN_WINDOW: (f32, f32) = (960.0, 600.0);

/// How much of a window's top edge must lie on a display for the window to
/// be grabbed and moved there, in logical pixels.
const GRAB: (f32, f32) = (100.0, 40.0);

impl WindowState {
    /// The state as it can be applied: at least the minimum size (SH-3).
    /// None when a value is not a number, as in a file edited by hand.
    pub fn sanitized(self) -> Option<WindowState> {
        let numbers = [self.x, self.y, self.width, self.height].iter().all(|v| v.is_finite());
        numbers.then(|| WindowState {
            width: self.width.max(MIN_WINDOW.0),
            height: self.height.max(MIN_WINDOW.1),
            ..self
        })
    }

    /// Whether the window can go back to where it was among these displays,
    /// each `(x, y, width, height)`: its top edge must lie on one of them far
    /// enough to be grabbed. A display unplugged since leaves it nowhere.
    pub fn is_on(&self, displays: &[(f32, f32, f32, f32)]) -> bool {
        displays.iter().any(|&(x, y, w, h)| {
            let across = (self.x + self.width).min(x + w) - self.x.max(x);
            across >= GRAB.0.min(self.width) && self.y >= y && self.y + GRAB.1 <= y + h
        })
    }
}

/// One pane of the layout (§3.4): what it shows, its writing mode (`None`
/// for the project's default), its zoom, and where it left each document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaneState {
    /// The document shown, or in the Continuous view the one holding the caret.
    pub item: Option<ItemId>,
    /// The items the Continuous view stitches together (§6.1): one container
    /// or a multi-selection. Empty for the Editor view.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub continuous: Vec<ItemId>,
    pub mode: Option<WritingMode>,
    pub zoom: f32,
    /// Caret and scroll per document, in this pane (ED-22).
    pub carets: HashMap<ItemId, CaretState>,
    /// The pane ignores requests from the tree to open something (PN-5).
    #[serde(skip_serializing_if = "is_false")]
    pub locked: bool,
}

fn is_false(b: &bool) -> bool {
    !b
}

impl Default for PaneState {
    fn default() -> Self {
        PaneState { item: None, continuous: Vec::new(), mode: None, zoom: 1.0, carets: HashMap::new(), locked: false }
    }
}

/// A view a pane shows its subject in (§3.4, §6). Cards and Outline join
/// these with M3.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewKind {
    Editor,
    Continuous,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceState {
    pub tree_visible: bool,
    pub tree_width: f32,
    pub expanded: Vec<ItemId>,
    /// The panes and how they are split (SH-4, PN-1). Read through
    /// [`WorkspaceState::layout`].
    #[serde(deserialize_with = "known_or_none")]
    pub layout: Option<Layout<PaneState>>,
    /// The panes from left to right, as earlier versions saved them; read
    /// when there is no layout, never written.
    #[serde(skip_serializing)]
    pub panes: Vec<PaneState>,
    /// The active pane's number in reading order (PN-4).
    pub active_pane: usize,
    pub window: Option<WindowState>,
    /// The profile last used for Copy for posting in this project (EX-1).
    /// One this version does not know reads as none.
    #[serde(deserialize_with = "known_or_none")]
    pub last_profile: Option<Profile>,
    /// What the import dialog was last set to in this project (§13.5). One
    /// with a value this version does not know reads as none.
    #[serde(deserialize_with = "known_or_none", skip_serializing_if = "Option::is_none")]
    pub last_import: Option<import::Choice>,
    /// The inspector (§4.6, SH-2).
    pub inspector_visible: bool,
    pub inspector_width: f32,
    /// The tab shown; one this version does not know reads as the first.
    #[serde(deserialize_with = "known_or_none")]
    pub inspector_tab: Option<InspectorTab>,
    /// The synopsis's share of the Synopsis tab's height, above the notes.
    pub synopsis_share: f32,
    /// The view last used for each container (§6). An entry naming a view
    /// this version does not know is dropped; the others are kept.
    #[serde(deserialize_with = "known_entries", skip_serializing_if = "HashMap::is_empty")]
    pub views: HashMap<ItemId, ViewKind>,
}

/// The inspector's tabs (§4.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InspectorTab {
    #[default]
    Synopsis,
    Metadata,
    Snapshots,
}

impl InspectorTab {
    pub const ALL: [InspectorTab; 3] = [InspectorTab::Synopsis, InspectorTab::Metadata, InspectorTab::Snapshots];

    pub fn key(self) -> &'static str {
        match self {
            InspectorTab::Synopsis => "inspector.synopsis",
            InspectorTab::Metadata => "inspector.metadata",
            InspectorTab::Snapshots => "inspector.snapshots",
        }
    }
}

/// The widths the inspector can be dragged to (SH-2).
pub const INSPECTOR_WIDTHS: (f32, f32) = (220.0, 520.0);

/// A value this version knows, or None, so that one unknown value does not
/// lose the rest of the state.
fn known_or_none<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(d: D) -> Result<Option<T>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v).ok())
}

/// The entries of a map whose keys are item IDs and whose values this
/// version knows; the others are dropped.
fn known_entries<'de, D: Deserializer<'de>, V: serde::de::DeserializeOwned>(
    d: D,
) -> Result<HashMap<ItemId, V>, D::Error> {
    let v = HashMap::<String, serde_json::Value>::deserialize(d)?;
    Ok(v.into_iter().filter_map(|(k, v)| Some((ItemId::parse(&k)?, serde_json::from_value(v).ok()?))).collect())
}

impl Default for WorkspaceState {
    fn default() -> Self {
        WorkspaceState {
            tree_visible: true,
            tree_width: 240.0,
            expanded: Vec::new(),
            layout: None,
            panes: Vec::new(),
            active_pane: 0,
            window: None,
            last_profile: None,
            last_import: None,
            inspector_visible: true,
            inspector_width: 280.0,
            inspector_tab: None,
            synopsis_share: 0.4,
            views: HashMap::new(),
        }
    }
}

impl WorkspaceState {
    /// Where a project folder keeps its workspace state.
    pub fn path_in(root: &Path) -> PathBuf {
        root.join(".ruqoku").join("workspace.json")
    }

    pub fn load(path: &Path) -> WorkspaceState {
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    /// The saved layout, mended, or the panes earlier versions saved as a
    /// row. None when there is neither.
    pub fn layout(&self) -> Option<Layout<PaneState>> {
        self.layout.clone().and_then(Layout::sanitized).or_else(|| Layout::row(self.panes.clone())?.sanitized())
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
        let mut pane = PaneState { item: Some(id.clone()), ..PaneState::default() };
        pane.carets.insert(id, CaretState { para: 2, off: 3, scroll: 10.0 });
        let mut layout = Layout::single(pane.clone());
        layout.split(0, crate::layout::Axis::Column, PaneState::default()).unwrap();
        s.layout = Some(layout);
        let back: WorkspaceState = serde_json::from_slice(&s.to_bytes()).unwrap();
        assert_eq!(back, s);
        assert_eq!(back.layout().unwrap().panes()[0], &pane);
    }

    /// A list of panes saved by an earlier version becomes a row (SH-4).
    #[test]
    fn saved_pane_lists_become_a_row() {
        let s: WorkspaceState = serde_json::from_str(r#"{"panes": [{"zoom": 1.5}, {"zoom": 2.0}], "active_pane": 1}"#).unwrap();
        let l = s.layout().unwrap();
        assert_eq!(l.panes().iter().map(|p| p.zoom).collect::<Vec<_>>(), [1.5, 2.0]);
        assert_eq!(l.rects()[1].x, 0.5);
        assert!(!String::from_utf8(s.to_bytes()).unwrap().contains("\"panes\""));
        let s: WorkspaceState = serde_json::from_str(r#"{"layout": {"bad": 1}}"#).unwrap();
        assert_eq!(s.layout(), None);
    }

    fn window(x: f32, y: f32, width: f32, height: f32) -> WindowState {
        WindowState { x, y, width, height, maximized: false }
    }

    /// SH-3: a saved window is never smaller than the minimum; one with a
    /// value that is not a number is not used at all.
    #[test]
    fn saved_windows_are_sanitized() {
        assert_eq!(window(10.0, 20.0, 400.0, 2000.0).sanitized(), Some(window(10.0, 20.0, 960.0, 2000.0)));
        assert_eq!(window(f32::NAN, 0.0, 1280.0, 820.0).sanitized(), None);
        assert_eq!(window(0.0, 0.0, f32::INFINITY, 820.0).sanitized(), None);
    }

    /// SH-4: a window goes back where it was only if it can be grabbed there.
    #[test]
    fn a_window_goes_back_only_onto_a_display() {
        let displays = [(0.0, 0.0, 1920.0, 1080.0), (1920.0, -200.0, 2560.0, 1440.0)];
        assert!(window(100.0, 100.0, 1280.0, 820.0).is_on(&displays));
        assert!(window(2000.0, -150.0, 1280.0, 820.0).is_on(&displays), "on the second display");
        // Mostly off the right edge, but enough of its title bar is left to grab.
        assert!(window(1800.0, 100.0, 1280.0, 820.0).is_on(&displays[..1]));
        assert!(!window(1850.0, 100.0, 1280.0, 820.0).is_on(&displays[..1]), "too little left to grab");
        assert!(!window(100.0, -30.0, 1280.0, 820.0).is_on(&displays[..1]), "title bar above the screen");
        assert!(!window(100.0, 1060.0, 1280.0, 820.0).is_on(&displays[..1]), "title bar below the screen");
        assert!(!window(2000.0, 100.0, 1280.0, 820.0).is_on(&displays[..1]), "its display is gone");
        assert!(!window(100.0, 100.0, 1280.0, 820.0).is_on(&[]));
    }

    /// A Continuous pane keeps what it stitches; an Editor pane writes no
    /// list. The inspector's tab is kept, and one not known reads as none.
    #[test]
    fn continuous_panes_and_the_inspector() {
        let (a, b) = (ItemId::generate(), ItemId::generate());
        let pane = PaneState { item: Some(b.clone()), continuous: vec![a.clone()], ..PaneState::default() };
        let s = WorkspaceState {
            layout: Some(Layout::single(pane.clone())),
            inspector_tab: Some(InspectorTab::Snapshots),
            ..WorkspaceState::default()
        };
        let back: WorkspaceState = serde_json::from_slice(&s.to_bytes()).unwrap();
        assert_eq!(back.layout().unwrap().panes()[0], &pane);
        assert_eq!(back.inspector_tab, Some(InspectorTab::Snapshots));
        let plain = serde_json::to_string(&PaneState::default()).unwrap();
        assert!(!plain.contains("continuous") && !plain.contains("locked"), "{plain}");
        let locked = PaneState { locked: true, ..PaneState::default() };
        let back: PaneState = serde_json::from_str(&serde_json::to_string(&locked).unwrap()).unwrap();
        assert!(back.locked, "PN-5: a locked pane stays locked");
        let s: WorkspaceState = serde_json::from_str(r#"{"inspector_tab": "cards", "inspector_width": 300.0}"#).unwrap();
        assert_eq!((s.inspector_tab, s.inspector_width, s.inspector_visible), (None, 300.0, true));
    }

    /// §6: the view last used for each container is kept; one this version
    /// does not know is forgotten, and nothing else is.
    #[test]
    fn views_of_containers() {
        let (a, b) = (ItemId::generate(), ItemId::generate());
        let mut s = WorkspaceState::default();
        assert!(!String::from_utf8(s.to_bytes()).unwrap().contains("views"));
        s.views.insert(a.clone(), ViewKind::Editor);
        s.views.insert(b.clone(), ViewKind::Continuous);
        let back: WorkspaceState = serde_json::from_slice(&s.to_bytes()).unwrap();
        assert_eq!(back.views, s.views);
        let json =
            format!(r#"{{"tree_width": 300.0, "views": {{"{a}": "cards", "{b}": "continuous", "../x": "editor"}}}}"#);
        let s: WorkspaceState = serde_json::from_str(&json).unwrap();
        assert_eq!(s.tree_width, 300.0);
        assert_eq!(s.views.into_iter().collect::<Vec<_>>(), [(b, ViewKind::Continuous)]);
    }

    /// A profile this version does not know is forgotten, and nothing else is.
    #[test]
    fn import_choice_is_kept() {
        let choice = import::Choice { source: import::Source::Narou, split: import::Split::Pattern, pattern: "^◆".into(), ..import::Choice::default() };
        let s = WorkspaceState { last_import: Some(choice.clone()), ..WorkspaceState::default() };
        let back: WorkspaceState = serde_json::from_slice(&s.to_bytes()).unwrap();
        assert_eq!(back.last_import, Some(choice));
        let s: WorkspaceState = serde_json::from_str(r#"{"tree_width": 300.0, "last_import": {"split": "by_moon"}}"#).unwrap();
        assert_eq!((s.tree_width, s.last_import), (300.0, None));
        let s: WorkspaceState = serde_json::from_str(r#"{"last_import": {"source": "narou"}}"#).unwrap();
        assert_eq!(s.last_import, Some(import::Choice { source: import::Source::Narou, ..import::Choice::default() }));
    }

    #[test]
    fn unknown_profile_reads_as_none() {
        let s: WorkspaceState =
            serde_json::from_str(r#"{"tree_width": 300.0, "last_profile": "profile.kakuyomu"}"#).unwrap();
        assert_eq!((s.tree_width, s.last_profile), (300.0, None));
        let s: WorkspaceState = serde_json::from_str(r#"{"last_profile": "kakuyomu"}"#).unwrap();
        assert_eq!(s.last_profile, Some(Profile::Kakuyomu));
    }
}
