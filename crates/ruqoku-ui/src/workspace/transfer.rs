//! Import (§13.5), copy for posting and export (§13).

use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::{App, AppContext, ClipboardItem, Context, Entity, Focusable, PathPromptOptions, Window};

use ruqoku_core::export::{self, Files, Profile, Split, Titles};
use ruqoku_core::fsx;
use ruqoku_core::i18n;
use ruqoku_core::project::{ItemId, display_title};
use ruqoku_editor::Translate;

use super::Workspace;
use crate::export_dialog::{self, ExportDialog, ExportEvent, Pending, ScopeMember};
use crate::import_dialog::{ImportDialog, ImportEvent};
use crate::notices::NoticeAction;
use crate::posting::{self, Chooser, ChooserEvent};
use crate::search::SidebarTab;
use crate::widgets;

impl Workspace {
    /// EX-10: "Import text files…" asks for the files, then how to read them.
    pub(super) fn import_text_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editing = self.editing(window, cx);
        let prompt = Some(cx.t("import.pick").into());
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt });
        cx.spawn_in(window, async move |ws, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = ws.update_in(cx, |ws: &mut Workspace, window, cx| ws.open_import(paths, editing, window, cx));
            }
        })
        .detach();
    }

    /// The import dialog for `paths`, set as this project's last import left
    /// it (EX-11, EX-12, EX-14). The documents go where a new document
    /// would (TR-3): after `editing` when it is set.
    pub fn open_import(&mut self, paths: Vec<PathBuf>, editing: Option<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        if !paths.iter().any(|p| ruqoku_core::import::is_text_file(p)) {
            self.notices.update(cx, |n, cx| n.text(cx.t("tree.import_txt_only"), cx));
            return;
        }
        let choice = self.state.last_import.clone().unwrap_or_default();
        let basis = self.project.read(cx).project().manifest().primary_count;
        let dialog = cx.new(|cx| ImportDialog::new(paths, choice, basis, window, cx));
        let sub = cx.subscribe_in(&dialog, window, |ws: &mut Self, _, ev: &ImportEvent, window, cx| match ev {
            ImportEvent::Import { files, choice } => {
                let Some((_, editing, _)) = ws.import.take() else { return };
                ws.state.last_import = Some(choice.clone());
                let files = files.clone();
                ws.tree.update(cx, |t, cx| {
                    let place = t.new_item_place(editing, cx);
                    t.finish_import(files, place, cx);
                });
                // The new documents are selected in the tree, and Mod+Z there takes them back.
                ws.show_sidebar(SidebarTab::Tree, window, cx);
                ws.tree.read(cx).focus_handle(cx).focus(window, cx);
                ws.save_state(cx);
                cx.notify();
            }
            ImportEvent::Cancel => {
                let open = ws.import.take().is_some();
                ws.overlay_closed(open, window, cx);
            }
        });
        dialog.read(cx).focus_handle(cx).focus(window, cx);
        self.import = Some((dialog, editing, sub));
        cx.notify();
    }

    /// What a command acts on (EX-1, ED-45, SN-1): the tree's selection
    /// when the tree has focus; otherwise the document holding the active
    /// pane's caret, or with `whole_view` all that its Continuous view shows.
    pub(super) fn subject(&self, whole_view: bool, window: &Window, cx: &App) -> Vec<ItemId> {
        let tree = self.tree.read(cx);
        if tree.focus_handle(cx).contains_focused(window, cx) {
            let selected = tree.selection(cx);
            if !selected.is_empty() {
                return selected;
            }
        }
        let pane = self.active_pane().read(cx);
        if whole_view && pane.is_continuous() {
            return pane.continuous().to_vec();
        }
        pane.item().cloned().into_iter().collect()
    }

    pub(super) fn open_chooser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let subject = self.subject(true, window, cx);
        self.open_chooser_for(subject, window, cx);
    }

    pub(super) fn open_chooser_for(&mut self, subject: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        if subject.is_empty() {
            self.notices.update(cx, |n, cx| n.text(cx.t("copy.nothing"), cx));
            return;
        }
        let anchor = self.active_pane().update(cx, |p, cx| p.caret_anchor(cx));
        let manifest = self.project.read(cx).project().manifest().clone();
        let last = self.state.last_profile;
        let chooser = cx.new(|cx| Chooser::new(subject, &manifest, last, anchor, cx));
        let sub = cx.subscribe_in(&chooser, window, |ws: &mut Self, _, ev: &ChooserEvent, window, cx| match ev {
            ChooserEvent::Picked { profile, subject } => {
                let (profile, subject) = (*profile, subject.clone());
                ws.close_chooser(window, cx);
                ws.copy(profile, subject, window, cx);
            }
            ChooserEvent::Dismissed => ws.close_chooser(window, cx),
        });
        chooser.read(cx).focus_handle(cx).focus(window, cx);
        self.chooser = Some((chooser, sub));
        cx.notify();
    }

    fn close_chooser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.chooser.take().is_some();
        self.overlay_closed(open, window, cx);
    }

    pub(super) fn copy_direct(&mut self, profile: Profile, window: &mut Window, cx: &mut Context<Self>) {
        let subject = self.subject(true, window, cx);
        if subject.is_empty() {
            self.notices.update(cx, |n, cx| n.text(cx.t("copy.nothing"), cx));
            return;
        }
        self.copy(profile, subject, window, cx);
    }

    fn copy(&mut self, profile: Profile, subject: Vec<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        // AS-2: flush before copy and export. Open documents are converted
        // as they are in memory, so nothing here waits for the writes.
        let lang = cx.lang();
        self.commit_compositions(window, cx);
        let model = self.project.read(cx);
        model.queue().flush_soon();
        let converted = match model.documents_of(&subject, cx) {
            Ok(docs) => posting::convert(&docs, profile, model.project().manifest(), lang),
            Err((id, e)) => {
                let title = model.project().item(&id).map(|it| display_title(it, lang)).unwrap_or_default();
                let msg = lang.t_args("export.read_failed", &[("title", &title), ("error", &e.message(lang))]);
                self.notices.update(cx, |n, cx| n.error(msg, cx));
                return;
            }
        };
        self.state.last_profile = Some(profile);
        self.save_state(cx);
        let sticky = !converted.detail.is_empty();
        cx.write_to_clipboard(ClipboardItem::new_string(converted.text));
        let msg = lang.t_args(
            "copy.done",
            &[("n", &lang.format_chars(converted.chars)), ("profile", &lang.t(profile.key()))],
        );
        self.notices.update(cx, |n, cx| n.post_with(msg, converted.detail, false, sticky, None, cx));
    }

    /// EX-5: "Export…", set to the whole manuscript, or to `selection` when
    /// the tree's menu asked for it. The tree's selection and the active
    /// pane's document are the other scopes.
    pub(super) fn open_export(&mut self, selection: Option<Vec<ItemId>>, window: &mut Window, cx: &mut Context<Self>) {
        let lang = cx.lang();
        // AS-2: flush before export. Open documents are exported as they are in memory.
        self.commit_compositions(window, cx);
        let initial = if selection.is_some() { export::Scope::Selection } else { export::Scope::Manuscript };
        let selection = selection.unwrap_or_else(|| self.tree.read(cx).selection(cx));
        let document = self.active_pane().read(cx).item().cloned();
        let model = self.project.read(cx);
        model.queue().flush_soon();
        let p = model.project();
        let m = p.manifest();
        let title = |id: &ItemId| match p.item(id) {
            _ if *id == m.manuscript => m.title.clone(),
            Some(it) => display_title(it, lang),
            None => String::new(),
        };
        let subjects = [
            (export::Scope::Manuscript, vec![m.manuscript.clone()]),
            (export::Scope::Selection, selection),
            (export::Scope::Document, Vec::from_iter(document)),
        ];
        let mut texts = HashMap::new();
        let mut scopes = Vec::new();
        for (scope, subject) in subjects {
            if subject.is_empty() {
                continue;
            }
            let mut members = Vec::new();
            // EX-6: research is never exported.
            for (id, depth) in p.members_at_depth(&subject).into_iter().filter(|(id, _)| p.in_manuscript(id)) {
                let Some(it) = p.item(&id) else { continue };
                let text = it.kind.has_text() && it.include_in_export;
                if text && !texts.contains_key(&id) {
                    texts.insert(id.clone(), model.export_text(&id, cx));
                }
                let parent = it.parent.as_ref().map(&title).unwrap_or_default();
                members.push(ScopeMember { title: title(&id), parent, depth, text, id });
            }
            scopes.push((scope, members));
        }
        let profiles = posting::ordered_profiles(m);
        let profile = self.state.last_profile.filter(|p| profiles.contains(p)).unwrap_or(profiles[0]);
        let mut opts = m.export_options();
        opts.crlf = cfg!(target_os = "windows");
        let files = Files { split: Split::TopLevel, template: export::DEFAULT_TEMPLATE.into(), titles: Titles::Omit };
        let choice = export_dialog::Choice { scope: initial, profile, files, opts };
        let basis = m.primary_count;
        let texts: Vec<_> = texts.into_iter().collect();
        let dialog = cx.new(|cx| ExportDialog::new(scopes, texts, choice, profiles, basis, window, cx));
        let sub = cx.subscribe_in(&dialog, window, |ws: &mut Self, dialog, ev: &ExportEvent, window, cx| match ev {
            ExportEvent::Choose(pending) => ws.choose_export_folder(dialog.clone(), pending.clone(), window, cx),
            ExportEvent::Cancel => ws.close_export(window, cx),
        });
        dialog.read(cx).focus_handle(cx).focus(window, cx);
        self.export = Some((dialog, sub));
        cx.notify();
    }

    fn close_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.export.take().is_some();
        self.overlay_closed(open, window, cx);
    }

    /// Whether `dialog` is still the export dialog open: an answer to a
    /// question it asked is dropped once it was cancelled.
    fn is_export(&self, dialog: &Entity<ExportDialog>) -> bool {
        self.export.as_ref().is_some_and(|(d, _)| d == dialog)
    }

    fn choose_export_folder(
        &mut self,
        dialog: Entity<ExportDialog>,
        pending: Pending,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompt = Some(cx.t("export.pick").into());
        let rx = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt });
        cx.spawn_in(window, async move |ws, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(dir) = paths.into_iter().next()
            {
                let _ = ws.update_in(cx, |ws: &mut Workspace, window, cx| ws.export_to(dialog, dir, pending, window, cx));
            }
        })
        .detach();
    }

    /// Writes the files `dialog` showed into `dir`, asking first when that
    /// replaces files there (EX-7). The project's own folder is refused, so
    /// that export cannot write over the project (EX-9).
    fn export_to(
        &mut self,
        dialog: Entity<ExportDialog>,
        dir: PathBuf,
        pending: Pending,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_export(&dialog) {
            return;
        }
        let root = self.project.read(cx).project().root().to_path_buf();
        let paths: Vec<PathBuf> = pending.files.iter().map(|f| dir.join(&f.name)).collect();
        let target = dir.clone();
        let check = cx.background_spawn(async move {
            let inside = target.canonicalize().ok().zip(root.canonicalize().ok()).is_some_and(|(d, r)| d.starts_with(r));
            // A link is replaced too, even one to nothing.
            (inside, paths.iter().filter(|p| std::fs::symlink_metadata(p).is_ok()).count())
        });
        cx.spawn_in(window, async move |ws, cx| {
            let (inside, existing) = check.await;
            let _ = ws.update_in(cx, |ws: &mut Workspace, window, cx| {
                let lang = cx.lang();
                if !ws.is_export(&dialog) {
                    return;
                }
                if inside {
                    ws.notices.update(cx, |n, cx| n.error(lang.t("export.inside_project"), cx));
                    return;
                }
                if existing == 0 {
                    ws.write_export(dir, pending, window, cx);
                    return;
                }
                let msg = lang.t_args(
                    "export.overwrite",
                    &[("n", &i18n::format_int(existing)), ("path", &dir.display().to_string())],
                );
                let confirmed = widgets::confirm(&msg, None, "export.overwrite_go", window, cx);
                cx.spawn_in(window, async move |ws, cx| {
                    if confirmed.await {
                        let _ = ws.update_in(cx, |ws: &mut Workspace, window, cx| {
                            if ws.is_export(&dialog) {
                                ws.write_export(dir, pending, window, cx);
                            }
                        });
                    }
                })
                .detach();
            });
        })
        .detach();
    }

    fn write_export(&mut self, dir: PathBuf, pending: Pending, window: &mut Window, cx: &mut Context<Self>) {
        let lang = cx.lang();
        self.close_export(window, cx);
        self.state.last_profile = Some(pending.profile);
        self.save_state(cx);
        let (files, to) = (pending.files.clone(), dir.clone());
        let write = cx.background_spawn(async move {
            for f in files.iter() {
                // EX-9: export never changes the project; each file is written atomically.
                fsx::write_atomic(&to.join(&f.name), f.text.as_bytes()).map_err(|e| format!("{}: {e}", f.name))?;
            }
            Ok::<(), String>(())
        });
        cx.spawn(async move |ws, cx| {
            let r = write.await;
            let _ = ws.update(cx, |ws: &mut Workspace, cx| {
                ws.notices.update(cx, |n, cx| match r {
                    Ok(()) => {
                        let msg = lang.t_args(
                            "export.done",
                            &[
                                ("n", &i18n::format_int(pending.files.len())),
                                ("path", &dir.display().to_string()),
                                ("profile", &lang.t(pending.profile.key())),
                            ],
                        );
                        n.post_with(msg, pending.detail, false, true, Some(NoticeAction::OpenFolder(dir)), cx)
                    }
                    Err(e) => n.error(lang.t_args("export.failed", &[("error", &e)]), cx),
                })
            });
        })
        .detach();
    }
}
