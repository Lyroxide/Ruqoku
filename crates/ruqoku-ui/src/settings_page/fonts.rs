//! The font list a writer chooses the editor's or a preset's font from,
//! and the sample of their writing the Editor tab shows.

use std::ops::Range;

use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::{ScrollStrategy, Stateful, UniformListScrollHandle, uniform_list};

use ruqoku_core::history::Sequence;
use ruqoku_core::notation;
use ruqoku_core::project::ItemId;
use ruqoku_editor::{DocConfig, DocModel, EditorPaper, EditorView};

use super::*;

/// A row of the font list, and the room under a section's name.
const ROW: f32 = 40.0;

/// How tall the list stands before it scrolls: half a row short of a
/// whole one, so a list that scrolls shows a row cut off.
const LIST_H: f32 = 9.5 * ROW;

/// How tall the sample stands: the writing runs down a column in
/// vertical writing, so it needs more height than across.
const PREVIEW_VERTICAL: f32 = 300.0;
const PREVIEW_HORIZONTAL: f32 = 200.0;

/// What choosing a row of the font list does.
#[derive(Clone)]
enum Pick {
    /// A preset takes the editor's font.
    Editor,
    Family(FamilyId),
    /// A system family, in the style its name alone stands for.
    System(SystemFontEntry),
}

#[derive(Clone)]
enum Item {
    /// The catalogue key of a section's name.
    Section(&'static str),
    Note(String),
    Font {
        name: String,
        /// The face its name is drawn in.
        face: Option<SharedString>,
        /// `None`: the family can't be read.
        pick: Option<Pick>,
        selected: bool,
        imported: bool,
        unusable: Option<String>,
    },
}

/// Paragraphs of the sample, with ruby and dialogue.
pub(super) fn sample_view(paper: Option<Entity<EditorPaper>>, window: &mut Window, cx: &mut App) -> Entity<EditorView> {
    let doc = notation::read_document(&cx.t("fonts.preview_sample"));
    let config = DocConfig { checks: Default::default(), ..DocConfig::default() };
    let model = cx.new(|_| DocModel::new(ItemId::generate(), "", doc, true, config, Sequence::new()));
    cx.new(|cx| {
        let view = EditorView::with_sources(vec![model], WritingMode::Vertical, window, cx);
        match paper {
            Some(paper) => view.with_paper(paper, cx),
            None => view,
        }
    })
}

/// `view`, framed and out of the pointer's reach, `height` tall. It isn't
/// focusable, so it has no caret and takes no keys.
pub(super) fn sample_frame(c: &Chrome, id: &'static str, view: &Entity<EditorView>, height: f32) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .relative()
        .w_full()
        .h(px(height))
        .flex_none()
        .rounded(px(widgets::CONTROL_RADIUS))
        .border_1()
        .border_color(c.card_edge)
        .overflow_hidden()
        .child(view.clone())
        .child(div().id(SharedString::from(format!("{id}-cover"))).absolute().inset_0().block_mouse_except_scroll())
}

impl SettingsPage {
    /// The sample on the Editor tab, in the mode chosen there.
    pub(super) fn preview_entry(&self, c: &Chrome) -> Entry {
        let height = if self.mode == WritingMode::Vertical { PREVIEW_VERTICAL } else { PREVIEW_HORIZONTAL };
        Entry {
            terms: terms_of(&["settings.preview", "settings.theme", "focus.backdrop"]),
            element: div()
                .px(px(GUTTER))
                .py(px(14.0))
                .child(sample_frame(c, "settings-preview", &self.preview, height))
                .into_any_element()
                .into(),
        }
    }

    /// The writing mode the Editor tab shows and sets.
    pub(super) fn set_mode(&mut self, mode: WritingMode, cx: &mut Context<Self>) {
        self.mode = mode;
        self.preview.update(cx, |v, cx| v.set_mode(mode, cx));
        cx.notify();
    }

    pub fn preview(&self) -> &Entity<EditorView> {
        &self.preview
    }

    fn pick_font(&mut self, target: &FontTarget, pick: Pick, cx: &mut Context<Self>) {
        match pick {
            Pick::Editor => self.set_font(target, None, cx),
            Pick::Family(id) => self.set_font(target, Some(id), cx),
            Pick::System(entry) => self.select_system_font_entry(target, entry, cx),
        }
    }

    /// The rows of the list for `target`: the families that match `query`,
    /// in sections, each with its name in its own face.
    fn font_items(&self, target: &FontTarget, current: &Option<FamilyId>, query: &str, cx: &mut App) -> Vec<Item> {
        let lang = cx.lang();
        let matches = |name: &str| query.is_empty() || fuzzy::contains(query, name);
        let mut items = Vec::new();
        if let FontTarget::Preset(_) = target {
            let name = lang.t("focus.same_as_editor");
            if matches(&name) {
                let selected = current.is_none();
                let pick = Some(Pick::Editor);
                items.push(Item::Font { name, face: None, pick, selected, imported: false, unusable: None });
            }
        }
        let families = cx.global::<EditorConfig>().engine().fonts.families();
        for (key, imported) in [("fonts.section.bundled", false), ("fonts.section.imported", true)] {
            let shown: Vec<_> = families
                .iter()
                .filter(|f| {
                    let kind = if imported {
                        matches!(f.id, FamilyId::Imported(_))
                    } else {
                        matches!(f.id, FamilyId::Bundled(_))
                    };
                    kind && matches(&f.name)
                })
                .collect();
            if shown.is_empty() {
                continue;
            }
            items.push(Item::Section(key));
            for f in shown {
                items.push(Item::Font {
                    name: f.name.clone(),
                    face: fonts_ui::ensure_gpui_family(&f.id, cx).map(SharedString::from),
                    pick: Some(Pick::Family(f.id.clone())),
                    selected: current.as_ref() == Some(&f.id),
                    imported,
                    unusable: None,
                });
            }
        }
        let (loading, system) = match cx.try_global::<SystemCatalogue>() {
            Some(state) => (state.loading && !state.loaded, state.catalogue.families(self.show_all_system_fonts)),
            None => (false, Vec::new()),
        };
        let system: Vec<_> = system.into_iter().filter(|f| matches(&f.family)).collect();
        if loading {
            items.push(Item::Section("fonts.section.system"));
            items.push(Item::Note(lang.t("fonts.scanning")));
        } else if !system.is_empty() {
            items.push(Item::Section("fonts.section.system"));
            for f in system {
                let unusable = f.unusable().map(|e| lang.t(e.key()));
                let selected = matches!(current, Some(FamilyId::System { family, .. })
                    if family.eq_ignore_ascii_case(&f.family));
                items.push(Item::Font {
                    face: unusable.is_none().then(|| SharedString::from(f.family.clone())),
                    pick: f.regular().cloned().map(Pick::System),
                    name: f.family,
                    selected,
                    imported: false,
                    unusable,
                });
            }
        }
        if !items.iter().any(|i| matches!(i, Item::Font { .. })) && !loading {
            items.push(Item::Note(lang.t("fonts.none_matching")));
        }
        items
    }

    fn font_row(item: &Item, i: usize, pre: &'static str, target: &FontTarget, cx: &mut Context<Self>) -> AnyElement {
        let c = chrome(cx);
        match item {
            Item::Section(key) => div()
                .h(px(ROW))
                .px_3()
                .pt_2()
                .flex()
                .items_center()
                .ui_body()
                .text_color(c.muted)
                .child(cx.t(key))
                .into_any_element(),
            Item::Note(text) => div()
                .h(px(ROW))
                .px_3()
                .flex()
                .items_center()
                .ui_body()
                .text_color(c.muted)
                .child(text.clone())
                .into_any_element(),
            Item::Font { name, face, pick, selected, imported, unusable } => {
                let selector = format!("{pre}-family-{name}");
                let check = div()
                    .size(px(16.0))
                    .flex_none()
                    .when(*selected, |d| d.child(Icon::new(IconName::Check)));
                let label = div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .ui_title()
                    .when_some(face.clone(), |d, face| d.font_family(face))
                    .when(unusable.is_some(), |d| d.text_color(c.muted))
                    .child(name.clone());
                let badge = imported.then(|| {
                    div()
                        .flex_none()
                        .px_1()
                        .rounded(px(3.0))
                        .border_1()
                        .border_color(c.card_edge)
                        .ui_small()
                        .text_color(c.muted)
                        .child(cx.t("fonts.badge.imported"))
                });
                let why = unusable.clone().map(|why| div().flex_none().ui_body().text_color(c.muted).child(why));
                let row = div()
                    .id(SharedString::from(format!("{pre}-row-{i}")))
                    .debug_selector(move || selector)
                    .role(Role::ListBoxOption)
                    .aria_label(name.clone())
                    .aria_selected(*selected)
                    .w_full()
                    .h(px(ROW))
                    .px_3()
                    .rounded(px(widgets::CONTROL_RADIUS))
                    .flex()
                    .items_center()
                    .gap_3()
                    .when(*selected, |d| d.bg(c.selected).text_color(c.selected_ink))
                    .child(check)
                    .child(label)
                    .children(badge)
                    .children(why);
                match pick.clone() {
                    Some(pick) => {
                        let target = target.clone();
                        row.cursor_pointer()
                            .when(!*selected, |d| d.hover(|d| d.bg(c.hover)))
                            .on_click(cx.listener(move |this, _, _, cx| this.pick_font(&target, pick.clone(), cx)))
                            .into_any_element()
                    }
                    None => row.aria_description(unusable.clone().unwrap_or_default()).into_any_element(),
                }
            }
        }
    }

    /// The font rows for `target`: its font and the way back to `default`,
    /// a search over a list of every family, whether the list shows the
    /// system's families without Japanese, and the chosen system family's
    /// weights.
    pub(super) fn font_entries(
        &mut self,
        c: &Chrome,
        target: FontTarget,
        current: Option<FamilyId>,
        default: Option<FamilyId>,
        cx: &mut Context<Self>,
    ) -> Vec<Entry> {
        let lang = cx.lang();
        let registry = cx.global::<EditorConfig>().engine().fonts.clone();
        let (search, pre, scroll): (_, &'static str, UniformListScrollHandle) = match &target {
            FontTarget::Mode(_) => (self.font_search.clone(), "font", self.font_scroll.clone()),
            FontTarget::Preset(_) => (self.preset_font_search.clone(), "pfont", self.preset_font_scroll.clone()),
        };
        let query = search.read(cx).value().trim().to_string();
        let current_label = match &current {
            Some(id) => fonts_ui::display_family_id(id, &registry),
            None => lang.t("focus.same_as_editor"),
        };
        let reset = (current != default).then(|| {
            let target = target.clone();
            Self::reset_button(pre, cx, move |this, _, cx| this.set_font(&target, default.clone(), cx))
        });
        let mut out = vec![Entry {
            terms: terms_of(&["settings.font", "fonts.current"]),
            element: Self::row_full(
                pre,
                lang.t("fonts.current"),
                None,
                div().ui_body().text_color(c.muted).child(current_label),
                reset,
            ),
        }];

        // The band only needs to know that there is a list.
        let items = if self.drawing { self.font_items(&target, &current, &query, cx) } else { Vec::new() };
        let items = std::rc::Rc::new(items);
        // The chosen font comes into sight when it is first shown, and
        // whenever it changes.
        if self.drawing && self.fonts_revealed.get(pre) != Some(&current) {
            let at = items.iter().position(|i| matches!(i, Item::Font { selected: true, .. }));
            if let Some(at) = at {
                scroll.scroll_to_item(at, ScrollStrategy::Nearest);
            }
            self.fonts_revealed.insert(pre, current.clone());
        }
        let mut list_terms = terms_of(&["settings.font", "fonts.section.bundled", "fonts.section.imported"]);
        list_terms.extend(terms_of(&["fonts.section.system", "fonts.search_placeholder"]));
        list_terms.extend(items.iter().filter_map(|i| match i {
            Item::Font { name, .. } => Some(name.clone()),
            _ => None,
        }));
        let count = items.len();
        let list_target = target.clone();
        let rows = items.clone();
        let list = uniform_list(
            SharedString::from(format!("{pre}-list")),
            count,
            cx.processor(move |_, range: Range<usize>, _, cx| {
                range.map(|i| Self::font_row(&rows[i], i, pre, &list_target, cx)).collect::<Vec<_>>()
            }),
        )
        .track_scroll(&scroll)
        .size_full();
        out.push(Entry {
            terms: list_terms,
            element: div()
                .px(px(GUTTER))
                .py_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(Self::field(&search).cleanable(true).prefix(Icon::new(IconName::Search).text_color(c.muted)))
                .child(
                    div()
                        .id(SharedString::from(format!("{pre}-picker-list")))
                        .role(Role::ListBox)
                        .aria_label(lang.t("settings.font"))
                        .relative()
                        .h(px((count as f32 * ROW).min(LIST_H)))
                        .child(list)
                        .vertical_scrollbar(&scroll),
                )
                .into_any_element()
                .into(),
        });

        let show_all = lang.t("fonts.show_all_system");
        let show_all_id = format!("{pre}-show-all");
        let switch = Self::toggle(&show_all_id, &show_all, self.show_all_system_fonts, cx, |this, v, cx| {
            this.set_show_all_system_fonts(v, cx);
        });
        out.push(Entry {
            terms: terms_of(&["fonts.show_all_system", "fonts.section.system"]),
            element: Self::named_row(&show_all_id, show_all, switch),
        });
        out.extend(self.weight_entry(pre, &target, &current, cx));
        if let Some((name, issues)) = &self.font_validation {
            out.push(Entry {
                terms: terms_of(&["settings.font"]),
                element: div()
                    .px(px(GUTTER))
                    .py_3()
                    .child(Self::render_validation_banner(c, name, issues))
                    .into_any_element()
                    .into(),
            });
        }
        out
    }

    /// The weights of the chosen system family, when it has more than one
    /// a writer can use.
    fn weight_entry(
        &self,
        pre: &'static str,
        target: &FontTarget,
        current: &Option<FamilyId>,
        cx: &mut Context<Self>,
    ) -> Option<Entry> {
        let Some(FamilyId::System { family, style }) = current else { return None };
        let catalogue = &cx.try_global::<SystemCatalogue>()?.catalogue;
        let found = catalogue.families(true).into_iter().find(|f| f.family.eq_ignore_ascii_case(family))?;
        let weights: Vec<SystemFontEntry> = found.weights().into_iter().cloned().collect();
        if weights.len() < 2 {
            return None;
        }
        // A family named without a style draws in its regular face.
        let shown = match style.as_deref() {
            Some(s) => weights.iter().position(|e| e.style.eq_ignore_ascii_case(s)),
            None => found.regular().and_then(|r| weights.iter().position(|e| e.style == r.style)),
        };
        let at = shown.unwrap_or(0);
        let options = weights.iter().enumerate().map(|(i, e)| (i, e.style.clone())).collect();
        let id = format!("{pre}-weight");
        let target = target.clone();
        let control = Self::choice(&id, options, at, cx, move |this, i, cx| {
            this.select_system_font_entry(&target, weights[i].clone(), cx);
        });
        let mut terms = terms_of(&["fonts.weight"]);
        terms.push(found.family.clone());
        Some(Entry { terms, element: Self::named_row(&id, cx.t("fonts.weight"), control) })
    }
}
