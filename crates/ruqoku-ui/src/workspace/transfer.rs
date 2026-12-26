use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::{App, AppContext, ClipboardItem, Context, Entity, Focusable, PathPromptOptions, Task, Window};

use ruqoku_core::collections::{CollectionRef, Subject};
use ruqoku_core::export::{self, CommentExport, Profile};
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::project::{ItemId, ItemKind, Place, display_title};
use ruqoku_core::web::{CaptureError, WebUrl};
use ruqoku_editor::Translate;

use super::Workspace;
use crate::export_dialog::{self, ExportDialog, ExportEvent, Pending, ScopeMember};
use crate::import_dialog::{ImportDialog, ImportEvent};
use crate::notices::{NoticeAction, NoticeKind};
use crate::pane::{Pane, collection_name};
use crate::posting::{self, Chooser, ChooserEvent, Converted, Taken};
use crate::project::CaptureOutcome;
use crate::search::SidebarTab;
use crate::tree::References;
use crate::web_prompt::{WebPrompt, WebPromptEvent};
use crate::widgets;

impl Workspace {
    pub(super) fn import_text_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let beside = self.beside(window, cx);
        let prompt = Some(cx.t("import.pick").into());
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt });
        cx.spawn_in(window, async move |ws, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = ws.update_in(cx, |ws: &mut Workspace, window, cx| ws.open_import(paths, beside, window, cx));
            }
        })
        .detach();
    }

    pub fn open_import(&mut self, paths: Vec<PathBuf>, beside: Option<ItemId>, window: &mut Window, cx: &mut Context<Self>) {
        if !paths.iter().any(|p| ruqoku_core::import::is_text_file(p)) {
            self.notices.update(cx, |n, cx| n.text(cx.t("tree.import_txt_only"), cx));
            return;
        }
        let choice = self.state.last_import.clone().unwrap_or_default();
        let basis = self.project.read(cx).project().manifest().primary_count;
        let dialog = cx.new(|cx| ImportDialog::new(paths, choice, basis, window, cx));
        let sub = cx.subscribe_in(&dialog, window, |ws: &mut Self, _, ev: &ImportEvent, window, cx| match ev {
            ImportEvent::Import { files, choice } => {
                let Some(pending) = ws.import.take() else { return };
                ws.state.last_import = Some(choice.clone());
                let files = files.clone();
                ws.tree.update(cx, |t, cx| {
                    let place = t.new_item_place(pending.beside, cx);
                    t.finish_import(files, place, cx);
                });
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
        self.import = Some(super::PendingImport { dialog, beside, _sub: sub });
        cx.notify();
    }

    /// "Import image…" and "Link image instead of copying…".
    pub(super) fn import_images(&mut self, link: bool, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = Some(cx.t(if link { "image.link_pick" } else { "import.pick" }).into());
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt });
        cx.spawn_in(window, async move |ws, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = ws.update_in(cx, |ws: &mut Workspace, window, cx| {
                    ws.import_images_from(paths, link, window, cx).detach()
                });
            }
        })
        .detach();
    }

    /// Adds picture files, copied or linked, where the panel's selection says,
    /// and shows them selected in the panel.
    pub fn import_images_from(
        &mut self,
        paths: Vec<PathBuf>,
        link: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Vec<ItemId>> {
        let task = self.tree.update(cx, |t, cx| {
            let place = t.reference_place(ItemKind::Image, cx);
            t.add_references(References::Images { paths, link }, place, cx)
        });
        self.show_sidebar(SidebarTab::Tree, window, cx);
        self.tree.read(cx).focus_handle(cx).focus(window, cx);
        task
    }

    pub(super) fn import_pdfs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = Some(cx.t("import.pick").into());
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt });
        cx.spawn_in(window, async move |ws, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = ws.update_in(cx, |ws, window, cx| ws.import_pdfs_from(paths, window, cx).detach());
            }
        })
        .detach();
    }

    /// Select the whole import, but open only the first PDF in an unlocked pane.
    pub fn import_pdfs_from(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Vec<ItemId>> {
        let added = self.tree.update(cx, |t, cx| {
            let place = t.reference_place(ItemKind::Pdf, cx);
            t.add_references(References::Pdfs(paths), place, cx)
        });
        self.show_sidebar(SidebarTab::Tree, window, cx);
        self.tree.read(cx).focus_handle(cx).focus(window, cx);
        cx.spawn_in(window, async move |ws, cx| {
            let ids = added.await;
            if let Some(first) = ids.first() {
                let _ = ws.update_in(cx, |ws, window, cx| {
                    if let Some(i) = ws.unlocked_pane(window, cx) {
                        ws.open_item(i, first, false, true, window, cx);
                        ws.activate_pane(i, window, cx);
                    }
                });
            }
            ids
        })
    }

    /// "Add web page…": asks for the address.
    pub(super) fn ask_web_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.web_prompt.is_some() {
            return;
        }
        let prompt = cx.new(|cx| WebPrompt::new(window, cx));
        let sub = cx.subscribe_in(&prompt, window, |ws: &mut Self, _, ev: &WebPromptEvent, window, cx| {
            let open = ws.web_prompt.take().is_some();
            ws.overlay_closed(open, window, cx);
            if let WebPromptEvent::Add(url) = ev {
                ws.add_web_page(url.clone(), window, cx);
            }
        });
        self.web_prompt = Some((prompt, sub));
        cx.notify();
    }

    /// Adds the page at `url` where the panel's selection says, selects it,
    /// starts its capture and shows it.
    pub fn add_web_page(&mut self, url: WebUrl, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.tree.update(cx, |t, cx| t.add_web_pages(vec![url], cx));
        let Some(id) = ids.first() else { return };
        self.show_sidebar(SidebarTab::Tree, window, cx);
        if let Some(i) = self.unlocked_pane(window, cx) {
            self.open_item(i, id, false, true, window, cx);
            self.activate_pane(i, window, cx);
        }
        self.tree.read(cx).focus_handle(cx).focus(window, cx);
    }

    /// Tells what a capture came to. A cancelled one
    /// was the writer's doing and needs no word.
    pub(super) fn captured(&mut self, id: &ItemId, outcome: CaptureOutcome, cx: &mut Context<Self>) {
        let lang = cx.lang();
        let Some(it) = self.project.read(cx).project().item(id) else { return };
        let title = display_title(it, lang);
        let title = [("title", title.as_str())];
        self.notices.update(cx, |n, cx| match outcome {
            CaptureOutcome::Saved(skipped) if skipped.is_empty() => n.done(lang.t_args("webpage.captured", &title), cx),
            CaptureOutcome::Saved(skipped) => {
                let notes = skipped.notes(lang).into_iter().map(|s| (s, None)).collect();
                let text = lang.t_args("webpage.captured_skipped", &title);
                n.post_with(text, notes, NoticeKind::Information, true, None, cx)
            }
            CaptureOutcome::Bookmark => n.text(lang.t_args("webpage.kept_bookmark", &title), cx),
            CaptureOutcome::Failed(CaptureError::Cancelled) => {}
            CaptureOutcome::Failed(e) => {
                let error = e.message(lang);
                let msg = lang.t_args("webpage.capture_failed", &[title[0], ("error", error.as_str())]);
                n.error(msg, cx)
            }
        });
    }

    /// Files dropped on a pane are added as references: last in the
    /// container the pane's Cards or Outline shows, which stays in view, or
    /// else last in Research, the first opening in the pane.
    pub(super) fn drop_references(
        &mut self,
        pane: &Entity<Pane>,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p = self.project.read(cx).project();
        let pn = pane.read(cx);
        let container = match pn.subject().as_slice() {
            [one] if pn.is_cards() || pn.is_outline() => {
                let place = Place::LastIn(one.clone());
                p.check_place(ItemKind::Image, &place).is_ok().then_some(place)
            }
            _ => None,
        };
        let stays = container.is_some();
        let place = container.unwrap_or_else(|| Place::LastIn(p.manifest().research.clone()));
        let added = self.tree.update(cx, |t, cx| t.add_references(References::Files(paths), place, cx));
        let pane = pane.clone();
        cx.spawn_in(window, async move |ws, cx| {
            let added = added.await;
            let Some(first) = added.first().filter(|_| !stays) else { return };
            let _ = ws.update_in(cx, |ws: &mut Workspace, window, cx| {
                let Some(i) = ws.layout.panes().iter().position(|s| s.pane == pane) else { return };
                let i = if ws.is_locked(i, cx) {
                    let Some(other) = ws.unlocked_pane(window, cx) else { return };
                    other
                } else {
                    i
                };
                ws.open_in(i, first, true, window, cx);
                ws.activate_pane(i, window, cx);
            });
        })
        .detach();
    }

    pub(super) fn subject(&self, whole_view: bool, window: &Window, cx: &App) -> Vec<ItemId> {
        let tree = self.tree.read(cx);
        if tree.focus_handle(cx).contains_focused(window, cx) {
            let selected = tree.selection(cx);
            if !selected.is_empty() {
                return selected;
            }
        }
        let pane = self.active_pane().read(cx);
        if pane.is_cards() || pane.is_outline() {
            let sel = pane.inspected_items(cx);
            if !sel.is_empty() {
                return sel;
            }
            if whole_view {
                return pane.subject();
            }
            return Vec::new();
        }
        if whole_view && pane.is_continuous() {
            return pane.continuous().to_vec();
        }
        pane.item().cloned().into_iter().collect()
    }

    pub(super) fn posting_subject(&self, window: &Window, cx: &App) -> Option<Taken> {
        let tree = self.tree.read(cx);
        if tree.focus_handle(cx).contains_focused(window, cx) {
            let selected = tree.selection(cx);
            if !selected.is_empty() {
                return Some(Taken::All(Subject::Items(selected)));
            }
        }
        let collections = self.collections.read(cx);
        if collections.focus_handle(cx).contains_focused(window, cx) {
            let sel = collections.selection();
            if !sel.is_empty() {
                return Some(Taken::All(Subject::Items(sel)));
            }
            return Some(Taken::All(Subject::Collection(collections.selected_collection().clone())));
        }
        let pane = self.active_pane().read(cx);
        if pane.is_cards() || pane.is_outline() {
            let sel = pane.inspected_items(cx);
            if !sel.is_empty() {
                return Some(Taken::All(Subject::Items(sel)));
            }
            return pane.pane_subject().map(Taken::All);
        }
        if pane.is_continuous() {
            return pane.pane_subject().map(Taken::All);
        }
        pane.item().cloned().map(Taken::Document)
    }

    pub(super) fn open_chooser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(taken) = self.posting_subject(window, cx) else {
            self.nothing_to_copy(cx);
            return;
        };
        self.open_chooser_for(taken, window, cx);
    }

    pub(super) fn open_chooser_for(&mut self, taken: Taken, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(&taken, Taken::All(Subject::Items(ids)) if ids.is_empty()) {
            self.nothing_to_copy(cx);
            return;
        }
        self.commit_compositions(window, cx);
        let scopes = self.posting_scopes(taken, cx);
        let (project, last) = (self.project.clone(), self.state.last_profile);
        let chooser = cx.new(|cx| Chooser::new(project, scopes, last, cx));
        let sub = cx.subscribe_in(&chooser, window, |ws: &mut Self, _, ev: &ChooserEvent, window, cx| match ev {
            ChooserEvent::Picked { profile, taken, notes } => {
                let (profile, taken, notes) = (*profile, taken.clone(), *notes);
                ws.close_chooser(window, cx);
                ws.copy(profile, taken, notes, window, cx);
            }
            ChooserEvent::Show(jump) => {
                ws.close_chooser(window, cx);
                ws.jump(jump.clone(), window, cx);
            }
            ChooserEvent::Dismissed => ws.close_chooser(window, cx),
        });
        chooser.read(cx).focus_handle(cx).focus(window, cx);
        self.chooser = Some((chooser, sub));
        cx.notify();
    }

    /// What can be copied from here, each with its name: `taken`, then the
    /// document in front and the whole manuscript where they are not that.
    fn posting_scopes(&self, taken: Taken, cx: &App) -> Vec<(String, Taken)> {
        let lang = cx.lang();
        let p = self.project.read(cx).project();
        let manuscript = Taken::All(Subject::Items(vec![p.manifest().manuscript.clone()]));
        let front = self.active_pane().read(cx).item().filter(|id| p.in_manuscript(id) && p.is_document(id));
        let front = front.map(|id| Taken::Document(id.clone()));
        // A document with none inside it is the same either way.
        let taken = match taken {
            Taken::All(Subject::Items(ids)) => match ids.as_slice() {
                [id] if p.is_document(id) && p.children(id).is_empty() => Taken::Document(id.clone()),
                _ => Taken::All(Subject::Items(ids)),
            },
            taken => taken,
        };
        let title = |id: &ItemId| p.item(id).map(|it| display_title(it, lang)).unwrap_or_default();
        let name = |taken: &Taken| match taken {
            t if front.as_ref() == Some(t) => lang.t(export::Scope::Document.key()),
            t if *t == manuscript => lang.t(export::Scope::Manuscript.key()),
            Taken::Document(id) => title(id),
            Taken::All(Subject::Items(ids)) => match ids.as_slice() {
                [id] => title(id),
                ids => lang.t_args("copy.selected", &[("n", &i18n::format_int(ids.len()))]),
            },
            Taken::All(Subject::Collection(col)) => collection_name(col, p, lang).unwrap_or_default(),
        };
        let mut scopes = vec![(name(&taken), taken)];
        for other in front.iter().chain([&manuscript]) {
            if scopes.iter().all(|(_, t)| t != other) {
                scopes.push((name(other), other.clone()));
            }
        }
        scopes
    }

    fn close_chooser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.chooser.take().is_some();
        self.overlay_closed(open, window, cx);
    }

    pub(super) fn copy_direct(&mut self, profile: Profile, window: &mut Window, cx: &mut Context<Self>) {
        let Some(taken) = self.posting_subject(window, cx) else {
            self.nothing_to_copy(cx);
            return;
        };
        if matches!(&taken, Taken::All(Subject::Items(ids)) if ids.is_empty()) {
            self.nothing_to_copy(cx);
            return;
        }
        self.copy(profile, taken, CommentExport::Omit, window, cx);
    }

    fn nothing_to_copy(&mut self, cx: &mut Context<Self>) {
        self.copying = None;
        self.notices.update(cx, |n, cx| n.text(cx.t("copy.nothing"), cx));
    }

    fn copy(
        &mut self,
        profile: Profile,
        taken: Taken,
        notes: CommentExport,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lang = cx.lang();
        self.commit_compositions(window, cx);
        let sources = self.project.update(cx, |m, cx| {
            m.queue().flush_soon();
            posting::sources(m, &taken, cx)
        });
        if sources.is_empty() {
            self.nothing_to_copy(cx);
            return;
        }
        let manifest = self.project.read(cx).project().manifest().clone();
        self.copying = Some(cx.spawn(async move |ws, cx| {
            let make = cx.background_spawn(async move {
                posting::read(sources, notes, lang)
                    .map(|parts| posting::convert(&parts, profile, notes, &manifest, lang))
            });
            let made = make.await;
            let _ = ws.update(cx, |ws, cx| match made {
                Ok(converted) => ws.copied(profile, converted, lang, cx),
                Err((id, e)) => {
                    let msg = posting::read_failed(ws.project.read(cx), &id, &e, lang);
                    ws.notices.update(cx, |n, cx| n.error(msg, cx));
                }
            });
        }));
    }

    fn copied(&mut self, profile: Profile, converted: Converted, lang: Lang, cx: &mut Context<Self>) {
        self.state.last_profile = Some(profile);
        self.save_state(cx);
        let sticky = !converted.detail.is_empty();
        cx.write_to_clipboard(ClipboardItem::new_string(converted.text));
        let msg = lang
            .t_args("copy.done", &[("n", &lang.format_chars(converted.chars)), ("profile", &lang.t(profile.key()))]);
        self.notices.update(cx, |n, cx| n.post_with(msg, converted.detail, NoticeKind::Done, sticky, None, cx));
    }

    pub(super) fn open_export(&mut self, selection: Option<Vec<ItemId>>, window: &mut Window, cx: &mut Context<Self>) {
        self.prepare_export(selection, false, window, cx);
    }

    pub(super) fn toggle_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.export.is_some() {
            self.close_export(window, cx);
        } else {
            self.prepare_export(None, true, window, cx);
        }
    }

    fn prepare_export(&mut self, selection: Option<Vec<ItemId>>, proof: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_compositions(window, cx);
        let reads = self.project.update(cx, |m, cx| m.read_collections(cx));
        if reads.is_empty() {
            return self.show_export(selection, proof, window, cx);
        }
        cx.spawn_in(window, async move |ws, cx| {
            for read in reads {
                read.await;
            }
            let _ = ws.update_in(cx, |ws, window, cx| ws.show_export(selection, proof, window, cx));
        })
        .detach();
    }

    fn show_export(&mut self, selection: Option<Vec<ItemId>>, proof: bool, window: &mut Window, cx: &mut Context<Self>) {
        let lang = cx.lang();
        let user_collections: Vec<(String, String, Vec<ItemId>)> = self.project.update(cx, |m, cx| {
            let cols: Vec<(String, String)> =
                m.project().collections().iter().map(|c| (c.id.clone(), c.name.clone())).collect();
            cols.into_iter()
                .map(|(id, name)| {
                    let members = m.collection_members(&CollectionRef::User(id.clone()), cx);
                    (id, name, members)
                })
                .collect()
        });
        let has_col = |id: &str| user_collections.iter().any(|(cid, _, _)| cid == id);
        let initial = if selection.is_some() {
            export::Scope::Selection
        } else if let Some(CollectionRef::User(id)) = self.active_pane().read(cx).collection()
            && has_col(id)
        {
            export::Scope::Collection(id.clone())
        } else if self.collections.read(cx).focus_handle(cx).contains_focused(window, cx)
            && let CollectionRef::User(id) = self.collections.read(cx).selected_collection()
            && has_col(id)
        {
            export::Scope::Collection(id.clone())
        } else {
            export::Scope::Manuscript
        };
        let selection = selection.unwrap_or_else(|| self.tree.read(cx).selection(cx));
        let document = self.active_pane().read(cx).item().cloned();
        let model = self.project.read(cx);
        model.queue().flush_soon();
        let p = model.project();
        let m = p.manifest();
        let active = document.as_ref().is_some_and(|id| p.in_manuscript(id));
        let initial = if proof && active { export::Scope::Document } else { initial };
        let caret = self.active_pane().read(cx).editor().map(|e| e.read(cx).selection().head.pos);
        let publication = export_dialog::Publication::new(p, proof, self.print_layout, caret);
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
        let mut member = |id: ItemId, depth| {
            let it = p.item(&id)?;
            let text = it.kind.has_text() && it.include_in_export;
            if text && !texts.contains_key(&id) {
                texts.insert(id.clone(), (model.export_text(&id, cx), model.export_comments(&id, cx)));
            }
            let parent = it.parent.as_ref().map(&title).unwrap_or_default();
            Some(ScopeMember { title: title(&id), parent, depth, exportable_text: text, id })
        };
        let mut scopes = Vec::new();
        for (scope, subject) in subjects {
            if subject.is_empty() {
                continue;
            }
            // The document is what the pane shows, without those inside it.
            let alone = scope == export::Scope::Document;
            let mut at_depth = p.members_at_depth(&subject);
            at_depth.retain(|(id, _)| p.in_manuscript(id) && (!alone || subject.contains(id)));
            let members: Vec<_> = at_depth.into_iter().filter_map(|(id, depth)| member(id, depth)).collect();
            scopes.push((scope, members));
        }
        let mut collection_labels = Vec::with_capacity(user_collections.len());
        for (col_id, col_name, raw_members) in user_collections {
            let in_manuscript = raw_members.into_iter().filter(|id| p.in_manuscript(id));
            let members: Vec<_> = in_manuscript.filter_map(|id| member(id, 1)).collect();
            scopes.push((export::Scope::Collection(col_id.clone()), members));
            collection_labels.push((col_id, col_name));
        }
        let profile = self.state.last_profile.unwrap_or(Profile::ALL[0]);
        let choice = export_dialog::Choice::new(
            initial,
            profile,
            m.export_options(),
            self.state.last_export.clone().unwrap_or_default(),
        );
        let texts: Vec<_> = texts.into_iter().map(|(id, (t, c))| (id, t, c)).collect();
        let dialog = cx.new(|cx| ExportDialog::new(scopes, collection_labels, texts, choice, publication, window, cx));
        let sub = cx.subscribe_in(&dialog, window, |ws: &mut Self, dialog, ev: &ExportEvent, window, cx| match ev {
            ExportEvent::Choose(pending) => ws.choose_export_folder(dialog.clone(), pending.clone(), window, cx),
            ExportEvent::Cancel => ws.close_export(window, cx),
        });
        dialog.read(cx).focus_handle(cx).focus(window, cx);
        self.export = Some((dialog, sub));
        cx.notify();
    }

    pub(super) fn remember_export(&mut self, cx: &App) {
        let Some((dialog, _)) = &self.export else { return };
        let choice = dialog.read(cx).choice();
        self.state.last_export = Some(choice.preferences(self.state.last_export.as_ref()));
        self.state.last_profile = Some(choice.profile);
    }

    fn close_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.remember_export(cx);
        if let Some((dialog, _)) = self.export.take() {
            self.print_layout = dialog.read(cx).layout();
            self.save_state(cx);
            self.overlay_closed(true, window, cx);
        }
    }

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
        let paths: Vec<PathBuf> = pending.output.names().iter().map(|name| dir.join(name)).collect();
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
        let file_count = pending.output.names().len();
        let profile = pending.output.label(lang);
        let to = dir.clone();
        let write = cx.background_spawn(async move { pending.output.write(&to) });
        cx.spawn(async move |ws, cx| {
            let r = write.await;
            let _ = ws.update(cx, |ws: &mut Workspace, cx| {
                ws.notices.update(cx, |n, cx| match r {
                    Ok(()) => {
                        let msg = lang.t_args(
                            "export.done",
                            &[
                                ("n", &i18n::format_int(file_count)),
                                ("path", &dir.display().to_string()),
                                ("profile", &profile),
                            ],
                        );
                        let open = Some(NoticeAction::OpenFolder(dir));
                        n.post_with(msg, pending.detail, NoticeKind::Done, true, open, cx)
                    }
                    Err(e) => n.error(lang.t_args("export.failed", &[("error", &e)]), cx),
                })
            });
        })
        .detach();
    }
}
