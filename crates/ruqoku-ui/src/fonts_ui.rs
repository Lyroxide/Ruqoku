//! Imported & system font lifecycle, catalogue global, and picker helpers
//! (FN-4..FN-7, FN-11..FN-17).

use std::collections::HashSet;
use std::path::Path;

use gpui_kit::{
    App, Context, Global, IntoElement, ParentElement, SharedString, Styled, Subscription, div, px,
};

use ruqoku_core::font::FamilyId;
use ruqoku_core::i18n::Lang;
use ruqoku_core::project::WritingMode;
use ruqoku_core::settings::paths;
use ruqoku_editor::{EditorConfig, Translate};
use ruqoku_text::{
    FaceSource, Family, FontError, FontRegistry, FontValidation, IssueSeverity, SystemFontCatalogue, SystemFontEntry,
    scan_imported_fonts, validate_file_face,
};

use crate::settings_page::update_settings;
use crate::theme::Chrome;

/// Application-wide state for the background OS system-font catalogue and
/// font startup/fallback notices (FN-7, FN-12, FN-16).
#[derive(Default)]
pub struct SystemCatalogue {
    pub catalogue: SystemFontCatalogue,
    pub loading: bool,
    pub loaded: bool,
    /// Queued `(message, is_error)` notices waiting to be shown on the workspace.
    pub pending_notices: Vec<(String, bool)>,
    /// System font IDs already reported missing once in this launch (FN-16).
    pub reported_missing: HashSet<FamilyId>,
    pub generation: u64,
}

impl Global for SystemCatalogue {}

/// Scans `paths::fonts_dir()` at startup without blocking launch (FN-7),
/// registering every valid imported family and queuing notices for any
/// unreadable or invalid font files.
pub fn init_imported_fonts(cx: &mut App) {
    let dir = paths::fonts_dir();
    let registry = cx.global::<EditorConfig>().engine().fonts.clone();
    let problems = scan_imported_fonts(&dir, &registry);
    if problems.is_empty() {
        return;
    }
    let lang = cx.lang();
    let state = cx.default_global::<SystemCatalogue>();
    for p in problems {
        let file = p.path.file_name().and_then(|s| s.to_str()).unwrap_or_default().to_string();
        let msg = lang.t_args("fonts.unreadable_startup", &[("file", &file)]);
        state.pending_notices.push((msg, true));
    }
}

/// Starts a background scan of the OS system-font catalogue (FN-12).
/// Called after launch and whenever the Settings page is opened.
pub fn refresh_system_catalogue(cx: &mut App) {
    let generation = {
        let state = cx.default_global::<SystemCatalogue>();
        state.generation = state.generation.wrapping_add(1);
        state.loading = true;
        state.generation
    };
    let task = cx.background_executor().spawn(async { SystemFontCatalogue::scan() });
    cx.spawn(async move |cx| {
        let catalogue = task.await;
        cx.update(|cx| apply_system_catalogue(catalogue, Some(generation), cx));
    })
    .detach();
}

/// Installs a scanned `SystemFontCatalogue` (ignoring stale scans if
/// `generation` does not match), registers any configured system fonts, and
/// emits a one-time notice if a configured system font is missing (FN-12, FN-16).
pub fn apply_system_catalogue(catalogue: SystemFontCatalogue, generation: Option<u64>, cx: &mut App) {
    if let Some(g) = generation
        && cx.try_global::<SystemCatalogue>().is_some_and(|s| g != s.generation)
    {
        return;
    }
    {
        let state = cx.default_global::<SystemCatalogue>();
        if let Some(g) = generation
            && g != state.generation
        {
            return;
        }
        state.catalogue = catalogue;
        state.loading = false;
        state.loaded = true;
    }
    resolve_configured_system_fonts(cx);
    cx.refresh_windows();
}

/// Resolves `vertical.font` and `horizontal.font` against the loaded
/// `SystemFontCatalogue` (FN-13, FN-16).
pub fn resolve_configured_system_fonts(cx: &mut App) {
    let (v_font, h_font, registry, lang) = {
        let cfg = cx.global::<EditorConfig>();
        let s = cfg.settings();
        (s.vertical.font.clone(), s.horizontal.font.clone(), cfg.engine().fonts.clone(), cfg.lang())
    };
    if !matches!(v_font, FamilyId::System { .. }) && !matches!(h_font, FamilyId::System { .. }) {
        return;
    }
    if cx.try_global::<SystemCatalogue>().is_none_or(|s| !s.loaded) {
        return;
    }
    let mut registered_any = false;
    let mut missing_notices = Vec::new();
    {
        let state = cx.global_mut::<SystemCatalogue>();
        for id in [v_font, h_font] {
            if !matches!(id, FamilyId::System { .. }) {
                continue;
            }
            if let Some(fam) = state.catalogue.family_for_id(&id) {
                if registry.add_family(fam).is_ok() {
                    registered_any = true;
                }
            } else if state.reported_missing.insert(id.clone()) {
                let name = display_family_id(&id, &registry);
                missing_notices.push(lang.t_args("fonts.system_missing", &[("name", &name)]));
            }
        }
        for msg in missing_notices {
            state.pending_notices.push((msg, false));
        }
    }
    if registered_any {
        cx.global_mut::<EditorConfig>().update_settings(|_| {});
    }
}

/// Drains any pending startup/system-font notices so `RuqokuApp` can display
/// them on the active workspace's `Notices`.
pub fn drain_font_notices(cx: &mut App) -> Vec<(String, bool)> {
    if cx.try_global::<SystemCatalogue>().is_none_or(|s| s.pending_notices.is_empty()) {
        return Vec::new();
    }
    std::mem::take(&mut cx.global_mut::<SystemCatalogue>().pending_notices)
}

/// Selects an installed system font for `mode`, validating it on selection
/// (FN-6) and registering it directly from its installed path without copying
/// (FN-13).
pub fn select_system_font(
    entry: &SystemFontEntry,
    mode: WritingMode,
    cx: &mut App,
) -> Result<FontValidation, FontError> {
    if let Err(e) = &entry.readable {
        return Err(match e {
            ruqoku_text::SystemFontError::PermissionDenied => FontError::Unreadable(std::io::ErrorKind::PermissionDenied),
            ruqoku_text::SystemFontError::Unreadable(k) => FontError::Unreadable(*k),
            ruqoku_text::SystemFontError::NotAFont => FontError::NotAFont,
            ruqoku_text::SystemFontError::NoOutlines => FontError::NoOutlines,
        });
    }
    let validation = validate_file_face(&entry.path, entry.face_index)?;
    let id = FamilyId::system(entry.family.clone(), Some(entry.style.clone()));
    let family = Family {
        id: id.clone(),
        name: entry.family.clone(),
        class: entry.class,
        faces: vec![FaceSource {
            path: entry.path.clone(),
            index: entry.face_index,
            weight: entry.weight,
            style: entry.style.clone(),
            named_instance: entry.named_instance,
        }],
    };
    cx.global::<EditorConfig>().engine().fonts.add_family(family)?;
    update_settings(cx, |s| s.appearance_mut(mode).font = id);
    Ok(validation)
}

/// Formats FN-6 validation warnings/notes in localized text.
pub fn validation_messages(v: &FontValidation, lang: Lang) -> Vec<(IssueSeverity, String)> {
    v.issues().into_iter().map(|issue| (issue.severity(), lang.t(issue.key()))).collect()
}

/// Localized description for a [`FontError`] during import.
pub fn font_error_reason(err: &FontError, lang: Lang) -> String {
    match err {
        FontError::NoOutlines => lang.t("fonts.error.no_outlines"),
        FontError::NotAFont => lang.t("fonts.error.not_a_font"),
        FontError::Unreadable(std::io::ErrorKind::PermissionDenied) => lang.t("fonts.error.permission_denied"),
        FontError::Unreadable(_) => lang.t("fonts.error.unreadable"),
        _ => err.to_string(),
    }
}

/// Human-readable display label for a [`FamilyId`].
pub fn display_family_id(id: &FamilyId, registry: &FontRegistry) -> String {
    if let Some(fam) = registry.family(id) {
        if let Some((_, Some(style))) = id.system_family() {
            return format!("{} ({style})", fam.name);
        }
        return fam.name;
    }
    match id {
        FamilyId::Bundled(s) | FamilyId::Imported(s) => s.clone(),
        FamilyId::System { family, style: Some(style) } => format!("{family} ({style})"),
        FamilyId::System { family, style: None } => family.clone(),
    }
}

/// Returns the registered GPUI private family name for `id` if a face for it
/// is already loaded (without eagerly loading unselected fonts, FN-17).
pub fn loaded_gpui_family(id: &FamilyId, cx: &App) -> Option<String> {
    let fonts = &cx.global::<EditorConfig>().engine().fonts;
    fonts.faces().into_iter().find(|f| &f.family == id).map(|f| f.private_name.clone())
}

/// Ensures the active font `id` is loaded and registered with GPUI so the
/// Settings preview renders in that typeface (FN-5, FN-17). Call only for the
/// currently selected font.
pub fn ensure_gpui_family(id: &FamilyId, cx: &mut App) -> Option<String> {
    if let Some(name) = loaded_gpui_family(id, cx) {
        return Some(name);
    }
    let fonts = cx.global::<EditorConfig>().engine().fonts.clone();
    if !fonts.has_family(id) {
        return None;
    }
    let style = id.system_family().and_then(|(_, s)| s);
    let face_id = fonts.load_style(id, style, 400).ok()?;
    let private_name = fonts.face(face_id).private_name.clone();
    ruqoku_editor::config::register_pending_fonts(cx);
    Some(private_name)
}

/// Renders a Japanese preview line in both horizontal and vertical modes (FN-5).
pub fn render_dual_preview(c: &Chrome, family_override: Option<String>, lang: Lang) -> impl IntoElement {
    let sample = lang.t("fonts.preview_sample");
    let v_chars: Vec<String> = sample.chars().take(6).map(|ch| ch.to_string()).collect();
    let mut horiz = div().text_sm().text_color(c.fg).child(sample);
    let mut vert = div().flex().flex_col().items_center().text_xs().text_color(c.fg);
    for ch in v_chars {
        vert = vert.child(div().child(ch));
    }
    if let Some(fam) = family_override {
        let fam = SharedString::from(fam);
        horiz = horiz.font_family(fam.clone());
        vert = vert.font_family(fam);
    }
    div()
        .flex()
        .items_center()
        .gap_3()
        .px_2()
        .py_1()
        .rounded(px(4.0))
        .bg(c.sidebar)
        .border_1()
        .border_color(c.border)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(div().text_xs().text_color(c.muted).child(lang.t("fonts.preview_horizontal")))
                .child(horiz),
        )
        .child(
            div()
                .flex_none()
                .pl_2()
                .border_l_1()
                .border_color(c.border)
                .flex()
                .items_center()
                .gap_1()
                .child(div().text_xs().text_color(c.muted).child(lang.t("fonts.preview_vertical")))
                .child(vert),
        )
}

/// Checks whether a path has one of the font extensions accepted by FN-4.
pub fn is_supported_font_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc" | "otc"))
}

/// Ensures `SystemCatalogue` is observed by a view.
pub fn observe_catalogue<V: 'static>(cx: &mut Context<V>) -> Subscription {
    cx.observe_global::<SystemCatalogue>(|_, cx| cx.notify())
}

#[cfg(test)]
mod tests {
    use gpui_kit::{AppContext, TestAppContext};

    use super::*;

    struct Watcher {
        calls: usize,
        drained: Vec<(String, bool)>,
        _sub: Subscription,
    }

    #[gpui::test]
    fn drain_font_notices_observer_does_not_loop(cx: &mut TestAppContext) {
        let watcher = cx.update(|cx| {
            cx.set_global(SystemCatalogue::default());
            cx.new(|cx| {
                let _sub = cx.observe_global::<SystemCatalogue>(|this: &mut Watcher, cx| {
                    this.calls += 1;
                    assert!(this.calls <= 8, "observe_global::<SystemCatalogue> looped ({} calls)", this.calls);
                    this.drained.extend(drain_font_notices(cx));
                });
                Watcher { calls: 0, drained: Vec::new(), _sub }
            })
        });

        // Empty update must not re-trigger drain_font_notices infinitely.
        cx.update(|cx| {
            cx.global_mut::<SystemCatalogue>().loading = true;
        });
        cx.run_until_parked();
        watcher.read_with(cx, |w, _| {
            assert_eq!(w.calls, 1);
            assert!(w.drained.is_empty());
        });

        // Non-empty notice drains once and settles without looping.
        cx.update(|cx| {
            cx.global_mut::<SystemCatalogue>().pending_notices.push(("missing font".into(), false));
        });
        cx.run_until_parked();
        watcher.read_with(cx, |w, _| {
            assert_eq!(w.drained, vec![("missing font".to_string(), false)]);
            assert!(w.calls <= 3, "expected observer to settle after draining, got {} calls", w.calls);
        });
    }
}
