//! The last session (`.ruqoku/workspace.json`) and the layouts the writer
//! saved by name (`.ruqoku/data/layouts.json`).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};

use crate::collections::{CollectionRef, Subject};
use crate::export::{self, Profile};
use crate::import;
use crate::layout::{Layout, MAX_PANES};
use crate::project::{ItemId, WritingMode};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CaretState {
    pub para: usize,
    pub off: usize,
    /// Scroll offset along the block axis, in layout pixels.
    #[serde(default)]
    pub scroll: f32,
}

/// A window's place on screen, in logical pixels. For a
/// maximised window, the place it returns to when it is restored.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

/// Minimum sizes of the project window and a single pane, in logical pixels.
pub const MIN_WINDOW: (f32, f32) = (960.0, 600.0);
pub const MIN_PANE_WINDOW: (f32, f32) = (360.0, 280.0);

const MIN_VISIBLE_TITLE_BAR_WIDTH: f32 = 100.0;
const MIN_VISIBLE_TITLE_BAR_HEIGHT: f32 = 40.0;

impl WindowState {
    /// The state as it can be applied: at least the minimum size.
    /// None when a value is not a number, as in a file edited by hand.
    pub fn sanitized(self) -> Option<WindowState> {
        self.sanitized_for(MIN_WINDOW)
    }

    pub fn sanitized_for(self, minimum: (f32, f32)) -> Option<WindowState> {
        let numbers = [self.x, self.y, self.width, self.height].iter().all(|v| v.is_finite());
        numbers.then(|| WindowState {
            width: self.width.max(minimum.0),
            height: self.height.max(minimum.1),
            ..self
        })
    }

    /// Whether the window can go back to where it was among these displays,
    /// each `(x, y, width, height)`: its top edge must lie on one of them far
    /// enough to be grabbed. A display unplugged since leaves it nowhere.
    pub fn is_on(&self, displays: &[(f32, f32, f32, f32)]) -> bool {
        displays.iter().any(|&(x, y, w, h)| {
            let across = (self.x + self.width).min(x + w) - self.x.max(x);
            across >= MIN_VISIBLE_TITLE_BAR_WIDTH.min(self.width)
                && self.y >= y
                && self.y + MIN_VISIBLE_TITLE_BAR_HEIGHT <= y + h
        })
    }
}

/// One pane of the layout: what it shows, its writing mode (`None`
/// for the project's default), its zoom, and where it left each document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaneState {
    /// The document shown, or in the Continuous view the one holding the caret.
    #[serde(deserialize_with = "known_or_none")]
    pub item: Option<ItemId>,
    /// The view shown in this pane, or none for an empty pane.
    #[serde(default, deserialize_with = "known_or_none", skip_serializing_if = "Option::is_none")]
    pub view: Option<ViewKind>,
    /// The subject shown in [`Self::view`]: one item or a multi-selection.
    #[serde(default, deserialize_with = "known_ids", skip_serializing_if = "Vec::is_empty")]
    pub subject: Vec<ItemId>,
    /// The collection shown in [`Self::view`], if any.
    #[serde(default, deserialize_with = "known_or_none", skip_serializing_if = "Option::is_none")]
    pub collection: Option<CollectionRef>,
    /// Caret and scroll position of the Continuous view, when active.
    #[serde(deserialize_with = "known_or_none", skip_serializing_if = "Option::is_none")]
    pub continuous_caret: Option<CaretState>,
    #[serde(deserialize_with = "known_or_none")]
    pub mode: Option<WritingMode>,
    pub zoom: f32,
    /// Caret and scroll per document, in this pane.
    #[serde(deserialize_with = "known_entries", skip_serializing_if = "HashMap::is_empty")]
    pub carets: HashMap<ItemId, CaretState>,
    /// The pane ignores requests from the side panel to open something.
    #[serde(skip_serializing_if = "is_false")]
    pub locked: bool,
    /// Opening a card in this pane targets another pane instead of replacing it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub open_in_other: bool,
    /// Card arrangement for the Cards view in this pane.
    #[serde(default, deserialize_with = "known_or_none", skip_serializing_if = "Option::is_none")]
    pub cards_arrangement: Option<crate::cards::CardArrangement>,
    /// Lane configuration for the Cards view in this pane.
    #[serde(default, deserialize_with = "known_or_none", skip_serializing_if = "Option::is_none")]
    pub cards_lanes: Option<crate::cards::LanesConfig>,
}

fn is_false(b: &bool) -> bool {
    !b
}

fn is_default_cards(c: &crate::cards::CardsLayout) -> bool {
    *c == crate::cards::CardsLayout::default()
}

fn is_default_card_face(face: &crate::cards::CardFace) -> bool {
    *face == crate::cards::CardFace::default()
}

fn is_default_outline(o: &crate::outline::OutlineConfig) -> bool {
    *o == crate::outline::OutlineConfig::default()
}

impl Default for PaneState {
    fn default() -> Self {
        PaneState {
            item: None,
            view: None,
            subject: Vec::new(),
            collection: None,
            continuous_caret: None,
            mode: None,
            zoom: 1.0,
            carets: HashMap::new(),
            locked: false,
            open_in_other: false,
            cards_arrangement: None,
            cards_lanes: None,
        }
    }
}

impl PaneState {
    /// The view and its subject. The caret's item need not be the subject.
    pub fn resolved_subject(&self) -> Option<(ViewKind, Subject)> {
        let view = self.view?;
        let subject = match &self.collection {
            Some(col) => Subject::Collection(col.clone()),
            None if self.subject.is_empty() => return None,
            None => Subject::Items(self.subject.clone()),
        };
        Some((view, subject))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewKind {
    Editor,
    Continuous,
    Cards,
    Outline,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidebarTab {
    #[default]
    Tree,
    Collections,
    Search,
    Proofread,
}

pub type SavedLayouts = BTreeMap<String, SavedLayout>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedLayout {
    /// The main window, then one window per detached pane.
    #[serde(deserialize_with = "read_windows")]
    pub windows: Vec<WindowLayout>,
    pub tree_visible: bool,
    pub tree_width: f32,
    /// The top-level folder the side panel lists. None, as in a layout saved
    /// before it was kept, leaves the one that is listed.
    #[serde(default, deserialize_with = "known_or_none", skip_serializing_if = "Option::is_none")]
    pub tree_root: Option<ItemId>,
    pub sidebar: SidebarTab,
    pub inspector_visible: bool,
    pub inspector_width: f32,
    pub inspector_tab: InspectorTab,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowLayout {
    #[serde(deserialize_with = "read_layout")]
    pub layout: Layout<PaneState>,
    pub active_pane: usize,
    /// Only detached windows move when applying a named layout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds: Option<WindowState>,
}

impl WindowLayout {
    pub fn detached(pane: PaneState, bounds: Option<WindowState>) -> Self {
        Self { layout: Layout::single(pane), active_pane: 0, bounds }
    }
}

fn read_windows<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<WindowLayout>, D::Error> {
    let windows = Vec::<WindowLayout>::deserialize(d)?;
    if let Some((main, rest)) = windows.split_first()
        && main.layout.count() + rest.len() <= MAX_PANES
        && rest.iter().all(|w| w.layout.count() == 1)
    {
        return Ok(windows);
    }
    Err(serde::de::Error::custom("unsupported window layout"))
}

fn read_detached<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<WindowLayout>, D::Error> {
    let serde_json::Value::Array(entries) = serde_json::Value::deserialize(d)? else { return Ok(Vec::new()) };
    Ok(entries
        .into_iter()
        .filter_map(|v| serde_json::from_value::<WindowLayout>(v).ok())
        .filter(|w| w.layout.count() == 1)
        .take(MAX_PANES - 1)
        .collect())
}

fn read_layout<'de, D: Deserializer<'de>>(d: D) -> Result<Layout<PaneState>, D::Error> {
    Layout::deserialize(d)?.sanitized().ok_or_else(|| serde::de::Error::custom("empty pane layout"))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceState {
    pub tree_visible: bool,
    pub tree_width: f32,
    /// The top-level folder the side panel lists; the Manuscript when unset.
    #[serde(deserialize_with = "known_or_none", skip_serializing_if = "Option::is_none")]
    pub tree_root: Option<ItemId>,
    /// The side the book is bound on: vertical text on the right, horizontal
    /// on the left.
    #[serde(deserialize_with = "known_or_none", skip_serializing_if = "Option::is_none")]
    pub binding: Option<WritingMode>,
    #[serde(deserialize_with = "known_ids")]
    pub expanded: Vec<ItemId>,
    /// The panes and how they are split. Read through
    /// [`WorkspaceState::layout`].
    #[serde(deserialize_with = "known_or_none")]
    pub layout: Option<Layout<PaneState>>,
    /// The active pane's number in reading order.
    pub active_pane: usize,
    pub window: Option<WindowState>,
    #[serde(deserialize_with = "read_detached", skip_serializing_if = "Vec::is_empty")]
    pub detached: Vec<WindowLayout>,
    /// The profile shared by Copy for posting and Export in this project.
    /// One this version does not know reads as none.
    #[serde(deserialize_with = "known_or_none")]
    pub last_profile: Option<Profile>,
    #[serde(deserialize_with = "known_or_none", skip_serializing_if = "Option::is_none")]
    pub last_export: Option<export::Preferences>,
    #[serde(deserialize_with = "known_or_none", skip_serializing_if = "Option::is_none")]
    pub last_proofread: Option<crate::proofread::Settings>,
    /// What the import dialog was last set to in this project. One
    /// with a value this version does not know reads as none.
    #[serde(deserialize_with = "known_or_none", skip_serializing_if = "Option::is_none")]
    pub last_import: Option<import::Choice>,
    pub inspector_visible: bool,
    pub inspector_width: f32,
    /// The tab shown; one this version does not know reads as the first.
    #[serde(deserialize_with = "known_or_none")]
    pub inspector_tab: Option<InspectorTab>,
    /// How the compare view was last shown; one this version does
    /// not know reads as none.
    #[serde(deserialize_with = "known_or_none", skip_serializing_if = "Option::is_none")]
    pub compare: Option<ComparePresentation>,
    /// The view last used for each container. An entry naming a view
    /// this version does not know is dropped; the others are kept.
    #[serde(deserialize_with = "known_entries", skip_serializing_if = "HashMap::is_empty")]
    pub views: HashMap<ItemId, ViewKind>,
    /// Per-project layout settings for the Cards view.
    #[serde(default, skip_serializing_if = "is_default_cards")]
    pub cards: crate::cards::CardsLayout,
    #[serde(default, skip_serializing_if = "is_default_card_face")]
    pub card_face: crate::cards::CardFace,
    /// Per-project column configuration for the Outline view.
    #[serde(default, skip_serializing_if = "is_default_outline")]
    pub outline: crate::outline::OutlineConfig,
    /// The memos on the page and in the band, the last one on top.
    #[serde(deserialize_with = "crate::memos::read_out", skip_serializing_if = "Vec::is_empty")]
    pub memos: Vec<crate::memos::OutMemo>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InspectorTab {
    #[default]
    Details,
    Comments,
    Snapshots,
    /// Where a name page's names appear, or which name pages a document names.
    Related,
}

impl InspectorTab {
    pub const ALL: [InspectorTab; 4] =
        [InspectorTab::Details, InspectorTab::Comments, InspectorTab::Snapshots, InspectorTab::Related];

    pub fn key(self) -> &'static str {
        match self {
            InspectorTab::Details => "inspector.details",
            InspectorTab::Comments => "inspector.comments",
            InspectorTab::Snapshots => "inspector.snapshots",
            InspectorTab::Related => "inspector.related",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComparePresentation {
    #[default]
    Inline,
    SideBySide,
}

/// The inspector stays wide enough for its fields and the date picker.
pub const INSPECTOR_WIDTHS: (f32, f32) = (300.0, 520.0);

fn known_or_none<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(d: D) -> Result<Option<T>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v).ok())
}

fn known_ids<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<ItemId>, D::Error> {
    let v = Vec::<serde_json::Value>::deserialize(d)?;
    Ok(v.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
}

fn known_entries<'de, D: Deserializer<'de>, V: serde::de::DeserializeOwned>(
    d: D,
) -> Result<HashMap<ItemId, V>, D::Error> {
    let v = HashMap::<String, serde_json::Value>::deserialize(d)?;
    Ok(v.into_iter().filter_map(|(k, v)| Some((ItemId::parse(&k)?, serde_json::from_value(v).ok()?))).collect())
}

impl Default for WorkspaceState {
    fn default() -> Self {
        WorkspaceState {
            tree_visible: false,
            tree_width: 304.0,
            tree_root: None,
            binding: None,
            expanded: Vec::new(),
            layout: None,
            active_pane: 0,
            window: None,
            detached: Vec::new(),
            last_profile: None,
            last_export: None,
            last_proofread: None,
            last_import: None,
            inspector_visible: false,
            inspector_width: 336.0,
            inspector_tab: None,
            compare: None,
            views: HashMap::new(),
            cards: crate::cards::CardsLayout::default(),
            card_face: crate::cards::CardFace::default(),
            outline: crate::outline::OutlineConfig::default(),
            memos: Vec::new(),
        }
    }
}

impl WorkspaceState {
    pub fn path_in(root: &Path) -> PathBuf {
        root.join(".ruqoku").join("workspace.json")
    }

    pub fn load(path: &Path) -> WorkspaceState {
        let saved = std::fs::read_to_string(path).unwrap_or_default();
        let mut state: WorkspaceState = serde_json::from_str(&saved).unwrap_or_else(|_| Self::readable_part(&saved));
        state.outline = state.outline.sanitized();
        state
    }

    fn readable_part(s: &str) -> WorkspaceState {
        use serde_json::{Map, Value};
        let Ok(mut entries) = serde_json::from_str::<Map<String, Value>>(s) else { return Self::default() };
        entries.retain(|key, value| {
            let alone = Map::from_iter([(key.clone(), value.clone())]);
            serde_json::from_value::<WorkspaceState>(Value::Object(alone)).is_ok()
        });
        serde_json::from_value(Value::Object(entries)).unwrap_or_default()
    }

    /// The saved outline column configuration, sanitized.
    pub fn outline(&self) -> crate::outline::OutlineConfig {
        self.outline.sanitized()
    }

    /// The saved layout, mended. None when there is none.
    pub fn layout(&self) -> Option<Layout<PaneState>> {
        self.layout.clone().and_then(Layout::sanitized)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).expect("workspace state serialises")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detached_session_skips_bad_windows_without_losing_the_main_pane() {
        let pane = PaneState { view: Some(ViewKind::Editor), subject: vec![ItemId::generate()], ..Default::default() };
        let main = Layout::single(pane.clone());
        let session = WorkspaceState { layout: Some(main.clone()), ..Default::default() };
        let mut data = serde_json::to_value(&session).unwrap();
        assert!(data.get("detached").is_none());
        let good = WindowLayout::detached(pane, None);
        let mut split = good.clone();
        split.layout.split_at(0, crate::layout::Dir::Down, PaneState::default()).unwrap();
        data["detached"] = serde_json::json!([null, {"layout": null}, split, good]);
        let restored = serde_json::from_value::<WorkspaceState>(data).unwrap();
        assert_eq!(restored.layout(), Some(main));
        assert_eq!(restored.detached, [good]);
    }

    #[test]
    fn round_trip() {
        let id = ItemId::generate();
        let mut s = WorkspaceState { last_profile: Some(Profile::Narou), ..WorkspaceState::default() };
        s.expanded.push(id.clone());
        let mut pane = PaneState {
            item: Some(id.clone()),
            view: Some(ViewKind::Editor),
            subject: vec![id.clone()],
            ..PaneState::default()
        };
        pane.carets.insert(id, CaretState { para: 2, off: 3, scroll: 10.0 });
        let mut memo = crate::memos::OutMemo::new(crate::memos::MemoRef::new(ItemId::generate(), 2));
        memo.horizontal.own = Some(crate::memos::OwnSize { lines: 5, along: 304.0 });
        memo.tucked = true;
        s.memos.push(memo);
        let mut layout = Layout::single(pane.clone());
        layout.split_at(0, crate::layout::Dir::Down, PaneState::default()).unwrap();
        s.layout = Some(layout);
        let back: WorkspaceState = serde_json::from_slice(&s.to_bytes()).unwrap();
        assert_eq!(back, s);
        assert_eq!(back.layout().unwrap().panes()[0], &pane);
        let s: WorkspaceState = serde_json::from_str(r#"{"layout": {"bad": 1}}"#).unwrap();
        assert_eq!(s.layout(), None);
    }

    #[test]
    fn one_damaged_value_costs_only_itself() {
        let (a, b) = (ItemId::generate(), ItemId::generate());
        let pane = PaneState {
            item: Some(a.clone()),
            view: Some(ViewKind::Editor),
            subject: vec![a.clone()],
            ..PaneState::default()
        };
        let session = WorkspaceState {
            tree_width: 330.0,
            tree_root: Some(a.clone()),
            expanded: vec![a.clone(), b.clone()],
            layout: Some(Layout::single(pane)),
            window: Some(window(10.0, 20.0, 1280.0, 820.0)),
            inspector_width: 400.0,
            ..WorkspaceState::default()
        };
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("workspace.json");
        let read = |key: &str, value: serde_json::Value| {
            let mut data = serde_json::to_value(&session).unwrap();
            data[key] = value;
            std::fs::write(&path, data.to_string()).unwrap();
            WorkspaceState::load(&path)
        };
        let whole = read("tree_width", serde_json::json!(330.0));
        assert_eq!((&whole.tree_root, &whole.layout, whole.window), (&Some(a), &session.layout, session.window));
        for bad in [serde_json::json!(""), serde_json::json!(7)] {
            assert_eq!(read("tree_root", bad), WorkspaceState { tree_root: None, ..whole.clone() });
        }
        let some = read("expanded", serde_json::json!(["", b]));
        assert_eq!(some, WorkspaceState { expanded: vec![b], ..whole.clone() });
        let half = read("window", serde_json::json!({ "x": 10.0 }));
        assert_eq!(half, WorkspaceState { window: None, ..whole.clone() });
        let word = read("inspector_width", serde_json::json!("wide"));
        let width = WorkspaceState::default().inspector_width;
        assert_eq!(word, WorkspaceState { inspector_width: width, ..whole.clone() });

        let text = serde_json::to_string(&session.layout).unwrap().replacen("\"item\":\"", "\"item\":\"../", 1);
        let layout = read("layout", serde_json::from_str(&text).unwrap()).layout().unwrap();
        assert_eq!(layout.panes()[0], &PaneState { item: None, ..session.layout().unwrap().panes()[0].clone() });
        std::fs::write(&path, "{ \"tree_width\": 330").unwrap();
        assert_eq!(WorkspaceState::load(&path).tree_width, WorkspaceState::default().tree_width);
    }

    fn window(x: f32, y: f32, width: f32, height: f32) -> WindowState {
        WindowState { x, y, width, height, maximized: false }
    }

    #[test]
    fn saved_windows_are_sanitized() {
        assert_eq!(window(10.0, 20.0, 400.0, 2000.0).sanitized(), Some(window(10.0, 20.0, 960.0, 2000.0)));
        assert_eq!(window(f32::NAN, 0.0, 1280.0, 820.0).sanitized(), None);
        assert_eq!(window(0.0, 0.0, f32::INFINITY, 820.0).sanitized(), None);
    }

    #[test]
    fn a_window_goes_back_only_onto_a_display() {
        let displays = [(0.0, 0.0, 1920.0, 1080.0), (1920.0, -200.0, 2560.0, 1440.0)];
        assert!(window(100.0, 100.0, 1280.0, 820.0).is_on(&displays));
        assert!(window(2000.0, -150.0, 1280.0, 820.0).is_on(&displays), "on the second display");
        assert!(window(1800.0, 100.0, 1280.0, 820.0).is_on(&displays[..1]));
        assert!(!window(1850.0, 100.0, 1280.0, 820.0).is_on(&displays[..1]), "too little left to grab");
        assert!(!window(100.0, -30.0, 1280.0, 820.0).is_on(&displays[..1]), "title bar above the screen");
        assert!(!window(100.0, 1060.0, 1280.0, 820.0).is_on(&displays[..1]), "title bar below the screen");
        assert!(!window(2000.0, 100.0, 1280.0, 820.0).is_on(&displays[..1]), "its display is gone");
        assert!(!window(100.0, 100.0, 1280.0, 820.0).is_on(&[]));
    }

    #[test]
    fn continuous_panes_and_the_inspector() {
        let (a, b) = (ItemId::generate(), ItemId::generate());
        let pane = PaneState {
            item: Some(b),
            view: Some(ViewKind::Continuous),
            subject: vec![a.clone()],
            ..PaneState::default()
        };
        assert_eq!(pane.resolved_subject(), Some((ViewKind::Continuous, Subject::Items(vec![a]))));
        let s = WorkspaceState {
            layout: Some(Layout::single(pane.clone())),
            inspector_tab: Some(InspectorTab::Snapshots),
            ..WorkspaceState::default()
        };
        let back: WorkspaceState = serde_json::from_slice(&s.to_bytes()).unwrap();
        assert_eq!(back.layout().unwrap().panes()[0], &pane);
        assert_eq!(back.inspector_tab, Some(InspectorTab::Snapshots));
        let plain = serde_json::to_string(&PaneState::default()).unwrap();
        assert!(
            !plain.contains("continuous")
                && !plain.contains("locked")
                && !plain.contains("view")
                && !plain.contains("subject")
                && !plain.contains("collection")
                && !plain.contains("open_in_other"),
            "{plain}"
        );
        let locked = PaneState { locked: true, ..PaneState::default() };
        let back: PaneState = serde_json::from_str(&serde_json::to_string(&locked).unwrap()).unwrap();
        assert!(back.locked, "a locked pane stays locked");
        let s: WorkspaceState = serde_json::from_str(r#"{"inspector_tab": "cards", "inspector_width": 300.0}"#).unwrap();
        assert_eq!((s.inspector_tab, s.inspector_width, s.inspector_visible), (None, 300.0, false));
    }

    #[test]
    fn the_compare_presentation_is_kept() {
        let s = WorkspaceState { compare: Some(ComparePresentation::SideBySide), ..WorkspaceState::default() };
        let back: WorkspaceState = serde_json::from_slice(&s.to_bytes()).unwrap();
        assert_eq!(back.compare, Some(ComparePresentation::SideBySide));
        assert!(!String::from_utf8(WorkspaceState::default().to_bytes()).unwrap().contains("compare"));
        let s: WorkspaceState = serde_json::from_str(r#"{"tree_width": 300.0, "compare": "overlay"}"#).unwrap();
        assert_eq!((s.tree_width, s.compare), (300.0, None));
    }

    #[test]
    fn views_of_containers() {
        let (a, b, c, d) = (ItemId::generate(), ItemId::generate(), ItemId::generate(), ItemId::generate());
        let mut s = WorkspaceState::default();
        assert!(!String::from_utf8(s.to_bytes()).unwrap().contains("views"));
        s.views.insert(a.clone(), ViewKind::Editor);
        s.views.insert(b.clone(), ViewKind::Continuous);
        s.views.insert(c.clone(), ViewKind::Cards);
        s.views.insert(d.clone(), ViewKind::Outline);
        let back: WorkspaceState = serde_json::from_slice(&s.to_bytes()).unwrap();
        assert_eq!(back.views, s.views);
        let json = format!(
            r#"{{"tree_width": 300.0, "views": {{"{a}": "cards", "{b}": "continuous", "{d}": "outline", "{c}": "timeline", "../x": "editor"}}}}"#
        );
        let s: WorkspaceState = serde_json::from_str(&json).unwrap();
        assert_eq!(s.tree_width, 300.0);
        assert_eq!(s.views.get(&a), Some(&ViewKind::Cards));
        assert_eq!(s.views.get(&b), Some(&ViewKind::Continuous));
        assert_eq!(s.views.get(&d), Some(&ViewKind::Outline));
        assert_eq!(s.views.get(&c), None, "unknown future view is dropped");
        assert_eq!(s.views.len(), 3);
    }

    #[test]
    fn cards_pane_state_and_subject() {
        let (a, b) = (ItemId::generate(), ItemId::generate());
        assert_eq!(PaneState::default().resolved_subject(), None);

        let cards_pane = PaneState {
            view: Some(ViewKind::Cards),
            subject: vec![a.clone(), b.clone()],
            open_in_other: true,
            ..PaneState::default()
        };
        assert_eq!(cards_pane.resolved_subject(), Some((ViewKind::Cards, Subject::Items(vec![a.clone(), b]))));
        let back: PaneState = serde_json::from_str(&serde_json::to_string(&cards_pane).unwrap()).unwrap();
        assert_eq!(back, cards_pane);
        assert!(back.open_in_other);

        let future: PaneState =
            serde_json::from_str(&format!(r#"{{"view": "timeline", "subject": ["{a}"]}}"#)).unwrap();
        assert_eq!(future.view, None);
        assert_eq!(future.resolved_subject(), None);

        let def_ws = WorkspaceState::default();
        assert!(!String::from_utf8(def_ws.to_bytes()).unwrap().contains("\"cards\""));
        let custom_cards = crate::cards::CardsLayout {
            width: 260.0,
            aspect: crate::cards::CardAspect::FourThree,
            spacing: crate::cards::CardSpacing::Wide,
            ..crate::cards::CardsLayout::default()
        };
        let ws = WorkspaceState { cards: custom_cards, ..WorkspaceState::default() };
        let ws_back: WorkspaceState = serde_json::from_slice(&ws.to_bytes()).unwrap();
        assert_eq!(ws_back.cards, custom_cards);
    }

    #[test]
    fn card_fields_are_optional_and_an_empty_face_stays_empty() {
        use crate::cards::CardField;

        let mut ws = WorkspaceState::default();
        assert!(!String::from_utf8(ws.to_bytes()).unwrap().contains("card_face"));
        for field in CardField::BUILTINS {
            assert!(ws.card_face.shows(&field));
            ws.card_face.toggle(field);
        }
        let back: WorkspaceState = serde_json::from_slice(&ws.to_bytes()).unwrap();
        assert_eq!(back.card_face, ws.card_face);

        let json = r#"{"card_face":["label","custom:pov","label","later","custom:"]}"#;
        let back: WorkspaceState = serde_json::from_str(json).unwrap();
        assert_eq!(serde_json::to_string(&back.card_face).unwrap(), r#"["label","custom:pov"]"#);
    }

    #[test]
    fn outline_pane_and_config_round_trip() {
        use crate::outline::{OutlineColumn, OutlineConfig};

        let a = ItemId::generate();
        let pane = PaneState { view: Some(ViewKind::Outline), subject: vec![a.clone()], ..PaneState::default() };
        assert_eq!(pane.resolved_subject(), Some((ViewKind::Outline, Subject::Items(vec![a]))));
        let back: PaneState = serde_json::from_str(&serde_json::to_string(&pane).unwrap()).unwrap();
        assert_eq!(back, pane);

        let def_ws = WorkspaceState::default();
        assert!(!String::from_utf8(def_ws.to_bytes()).unwrap().contains("\"outline\""));

        let mut custom = OutlineConfig::default();
        custom.toggle_column(OutlineColumn::Keywords);
        custom.set_width(OutlineColumn::Title, 360.0);
        custom.set_show_synopsis(false);
        let ws = WorkspaceState { outline: custom.clone(), ..WorkspaceState::default() };
        let ws_back: WorkspaceState = serde_json::from_slice(&ws.to_bytes()).unwrap();
        assert_eq!(ws_back.outline(), custom);

        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join("workspace.json");
        std::fs::write(
            &path,
            r#"{"tree_width": 310.0, "outline": {"columns": [{"column": "future_col", "visible": true, "width": 100.0}, {"column": "title", "visible": false, "width": 50.0}], "show_synopsis": false}}"#,
        )
        .unwrap();
        let loaded = WorkspaceState::load(&path);
        assert_eq!(loaded.tree_width, 310.0);
        assert!(!loaded.outline.show_synopsis);
        assert_eq!(loaded.outline.columns.len(), OutlineColumn::ALL.len());
        assert_eq!(loaded.outline.columns[0].column, OutlineColumn::Title);
        assert!(loaded.outline.columns[0].visible);
        assert_eq!(loaded.outline.columns[0].width, OutlineColumn::Title.min_width());
    }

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
    fn proofread_settings_default_individually_and_do_not_displace_the_layout() {
        let old = String::from_utf8(WorkspaceState::default().to_bytes()).unwrap();
        assert!(!old.contains("proofread"));
        let saved: WorkspaceState =
            serde_json::from_str(r#"{"last_proofread":{"ignore":["ふと"],"groups":[["時計","とけい"]]}}"#).unwrap();
        let back: WorkspaceState = serde_json::from_slice(&saved.to_bytes()).unwrap();
        let options = back.last_proofread.unwrap();
        assert_eq!(options.window, 600);
        assert_eq!(options.ignore, ["ふと"]);
        assert_eq!(options.groups, [["時計", "とけい"]]);
        let other: WorkspaceState =
            serde_json::from_str(r#"{"tree_width":300,"last_proofread":{"groups":true}}"#).unwrap();
        assert_eq!((other.tree_width, other.last_proofread), (300.0, None));
    }

    #[test]
    fn export_preferences_are_optional_and_unknown_values_do_not_lose_the_workspace() {
        let old: WorkspaceState = serde_json::from_str(r#"{"last_profile":"pixiv"}"#).unwrap();
        assert_eq!((old.last_profile, old.last_export), (Some(Profile::Pixiv), None));
        let partial: WorkspaceState = serde_json::from_str(r#"{"last_export":{"files":{"split":"one"}}}"#).unwrap();
        let files = export::Files { split: export::Split::One, ..Default::default() };
        assert_eq!(partial.last_export, Some(export::Preferences { files, ..Default::default() }));
        let future: WorkspaceState = serde_json::from_str(
            r#"{"tree_width":300,"last_profile":"pixiv","last_export":{"files":{"heading":"unknown"}}}"#,
        )
        .unwrap();
        assert_eq!((future.tree_width, future.last_profile, future.last_export), (300.0, Some(Profile::Pixiv), None));
    }

    #[test]
    fn unknown_profile_reads_as_none() {
        let s: WorkspaceState =
            serde_json::from_str(r#"{"tree_width": 300.0, "last_profile": "profile.kakuyomu"}"#).unwrap();
        assert_eq!((s.tree_width, s.last_profile), (300.0, None));
        let s: WorkspaceState = serde_json::from_str(r#"{"last_profile": "kakuyomu"}"#).unwrap();
        assert_eq!(s.last_profile, Some(Profile::Kakuyomu));
    }

    #[test]
    fn collection_pane_state_round_trip() {
        let col_pane = PaneState {
            view: Some(ViewKind::Cards),
            collection: Some(CollectionRef::User("col-01".into())),
            ..PaneState::default()
        };
        assert_eq!(
            col_pane.resolved_subject(),
            Some((ViewKind::Cards, Subject::Collection(CollectionRef::User("col-01".into()))))
        );
        let json = serde_json::to_string(&col_pane).unwrap();
        let back: PaneState = serde_json::from_str(&json).unwrap();
        assert_eq!(back, col_pane);

        let recent_pane = PaneState {
            view: Some(ViewKind::Continuous),
            collection: Some(CollectionRef::RecentlyEdited),
            ..PaneState::default()
        };
        assert_eq!(
            recent_pane.resolved_subject(),
            Some((ViewKind::Continuous, Subject::Collection(CollectionRef::RecentlyEdited)))
        );
        let back_recent: PaneState = serde_json::from_str(&serde_json::to_string(&recent_pane).unwrap()).unwrap();
        assert_eq!(back_recent, recent_pane);

        let search_pane = PaneState {
            view: Some(ViewKind::Outline),
            collection: Some(CollectionRef::SearchResults),
            ..PaneState::default()
        };
        assert_eq!(
            search_pane.resolved_subject(),
            Some((ViewKind::Outline, Subject::Collection(CollectionRef::SearchResults)))
        );
        let back_search: PaneState = serde_json::from_str(&serde_json::to_string(&search_pane).unwrap()).unwrap();
        assert_eq!(back_search, search_pane);

        let future: PaneState = serde_json::from_str(r#"{"view": "cards", "collection": "smart_magic"}"#).unwrap();
        assert_eq!(future.collection, None);
        assert_eq!(future.resolved_subject(), None);
    }

    #[test]
    fn cards_arrangement_and_lanes_pane_state_round_trip_and_unknown_tolerance() {
        use crate::cards::{CardArrangement, LaneField, LanesConfig};

        let plain = serde_json::to_string(&PaneState::default()).unwrap();
        assert!(!plain.contains("cards_arrangement") && !plain.contains("cards_lanes"), "{plain}");

        let pane = PaneState {
            view: Some(ViewKind::Cards),
            cards_arrangement: Some(CardArrangement::Lanes),
            cards_lanes: Some(LanesConfig {
                field: LaneField::Custom { id: "cf-01".into() },
                keywords: vec!["kw-01".into()],
            }),
            ..PaneState::default()
        };
        let json = serde_json::to_string(&pane).unwrap();
        let back: PaneState = serde_json::from_str(&json).unwrap();
        assert_eq!(back, pane);

        let future: PaneState = serde_json::from_str(
            r#"{"view": "cards", "cards_arrangement": "kanban_3d", "cards_lanes": {"field": {"kind": "future_field"}}}"#,
        )
        .unwrap();
        assert_eq!(future.view, Some(ViewKind::Cards));
        assert_eq!(future.cards_arrangement, None);
        assert_eq!(future.cards_lanes, None);
    }
}
