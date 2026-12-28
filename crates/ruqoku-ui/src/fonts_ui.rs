//! Imported & system font lifecycle, catalogue global, and picker helpers.

use std::collections::HashSet;

use gpui_kit::{App, Global};

use ruqoku_core::font::FamilyId;
use ruqoku_core::i18n::Lang;
use ruqoku_core::settings::paths;
use ruqoku_editor::{EditorConfig, Translate};
use ruqoku_text::{
    Family, FontError, FontRegistry, FontValidation, SystemFontCatalogue, SystemFontEntry, SystemFontScanner,
    scan_imported_fonts, validate_file_face,
};

/// Application-wide state for the background OS system-font catalogue and
/// font startup/fallback notices.
#[derive(Default)]
pub struct SystemCatalogue {
    pub catalogue: SystemFontCatalogue,
    pub loaded: bool,
    /// Queued `(message, is_error)` notices waiting to be shown on the workspace.
    pub pending_notices: Vec<(String, bool)>,
    /// System font IDs already reported missing once in this launch.
    pub reported_missing: HashSet<FamilyId>,
    scanner: SystemFontScanner,
    scanning: bool,
    scan_again: bool,
}

impl Global for SystemCatalogue {}

pub fn init_fonts(cx: &mut App) {
    init_imported_fonts(cx);
    if configured_system_fonts(cx).next().is_some() {
        refresh_system_catalogue(cx);
    }
}

/// Scans `paths::fonts_dir()` at startup without blocking launch,
/// registering every valid imported family and queuing notices for any
/// unreadable or invalid font files.
fn init_imported_fonts(cx: &mut App) {
    let dir = paths::fonts_dir();
    if !dir.is_dir() {
        return;
    }
    let registry = cx.global::<EditorConfig>().engine().fonts.clone();
    let task = cx.background_executor().spawn(async move { scan_imported_fonts(&dir, &registry) });
    cx.spawn(async move |cx| {
        let problems = task.await;
        cx.update(|cx| {
            if !problems.is_empty() {
                let lang = cx.lang();
                let state = cx.default_global::<SystemCatalogue>();
                for p in problems {
                    let file = p.file_name().and_then(|s| s.to_str()).unwrap_or_default().to_string();
                    let msg = lang.t_args("fonts.unreadable_startup", &[("file", &file)]);
                    state.pending_notices.push((msg, true));
                }
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

pub fn refresh_system_catalogue(cx: &mut App) {
    let state = cx.default_global::<SystemCatalogue>();
    if state.scanning {
        state.scan_again = true;
        return;
    }
    state.scanning = true;
    let mut scanner = std::mem::take(&mut state.scanner);
    let task = cx.background_executor().spawn(async move {
        let catalogue = scanner.scan();
        (scanner, catalogue)
    });
    cx.spawn(async move |cx| {
        let (scanner, catalogue) = task.await;
        cx.update(|cx| {
            let state = cx.global_mut::<SystemCatalogue>();
            state.scanner = scanner;
            state.scanning = false;
            let again = std::mem::take(&mut state.scan_again);
            if let Some(catalogue) = catalogue {
                apply_system_catalogue(catalogue, cx);
            }
            if again {
                refresh_system_catalogue(cx);
            }
        });
    })
    .detach();
}

pub fn apply_system_catalogue(catalogue: SystemFontCatalogue, cx: &mut App) {
    let state = cx.default_global::<SystemCatalogue>();
    state.catalogue = catalogue;
    state.loaded = true;
    resolve_configured_system_fonts(cx);
    cx.refresh_windows();
}

fn configured_system_fonts(cx: &App) -> impl Iterator<Item = &FamilyId> {
    let settings = cx.global::<EditorConfig>().settings();
    let mut seen = HashSet::new();
    [&settings.vertical.font, &settings.horizontal.font]
        .into_iter()
        .chain(crate::focus::presets(cx).user().iter().filter_map(|p| p.font.as_ref()))
        .filter(move |id| matches!(id, FamilyId::System { .. }) && seen.insert(*id))
}

fn resolve_configured_system_fonts(cx: &mut App) {
    let fonts: Vec<_> = configured_system_fonts(cx).cloned().collect();
    if fonts.is_empty() {
        return;
    }
    let cfg = cx.global::<EditorConfig>();
    let (registry, lang) = (cfg.engine().fonts.clone(), cfg.lang());
    let mut registered_any = false;
    let state = cx.global_mut::<SystemCatalogue>();
    for id in fonts {
        if let Some(fam) = state.catalogue.family_for_id(&id) {
            if registry.add_family(fam).is_ok() {
                registered_any = true;
            }
        } else if state.reported_missing.insert(id.clone()) {
            let name = display_family_id(&id, &registry);
            let message = lang.t_args("fonts.system_missing", &[("name", &name)]);
            state.pending_notices.push((message, false));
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

/// Registers an installed system font chosen in a picker, validating it on
/// selection, directly from its installed path without copying.
/// Returns its id, for the caller to set.
pub fn register_system_font(entry: &SystemFontEntry, cx: &mut App) -> Result<(FamilyId, FontValidation), FontError> {
    entry.readable.clone()?;
    let validation = validate_file_face(&entry.path, entry.face_index)?;
    let id = FamilyId::system(entry.family.clone(), Some(entry.style.clone()));
    let family = Family {
        id: id.clone(),
        name: entry.family.clone(),
        class: entry.class,
        faces: vec![entry.to_face_source()],
    };
    cx.global::<EditorConfig>().engine().fonts.add_family(family)?;
    Ok((id, validation))
}

pub fn font_error_reason(err: &FontError, lang: Lang) -> String {
    match err {
        FontError::NoOutlines => lang.t("fonts.error.no_outlines"),
        FontError::NotAFont => lang.t("fonts.error.not_a_font"),
        FontError::Unreadable(std::io::ErrorKind::PermissionDenied) => lang.t("fonts.error.permission_denied"),
        FontError::Unreadable(_) => lang.t("fonts.error.unreadable"),
        FontError::Unwritable(_) => lang.t("fonts.error.unwritable"),
        FontError::ImportManifest => lang.t("fonts.error.import_manifest"),
        _ => err.to_string(),
    }
}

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

/// Ensures the font `id` is loaded and registered with GPUI so a preview
/// renders in that typeface, in its regular weight even if another weight was
/// loaded before. Of the system fonts, call it only for the selected one.
pub fn ensure_gpui_family(id: &FamilyId, cx: &mut App) -> Option<String> {
    let fonts = cx.global::<EditorConfig>().engine().fonts.clone();
    if let Ok(face) = fonts.load(id, 400) {
        ruqoku_editor::config::register_pending_fonts(cx);
        return Some(fonts.face(face).private_name.clone());
    }
    fonts.faces().into_iter().find(|f| &f.family == id).map(|f| f.private_name.clone())
}

#[cfg(test)]
mod tests {
    use gpui_kit::{AppContext, Subscription, TestAppContext};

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
            cx.global_mut::<SystemCatalogue>().loaded = true;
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
