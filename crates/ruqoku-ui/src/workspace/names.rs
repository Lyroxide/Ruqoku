use gpui_kit::{AppContext, Context, Entity, Focusable, Subscription, Window};

use ruqoku_core::doc::Document;
use ruqoku_core::i18n::{self, Lang};
use ruqoku_core::name_ruby::{self, PlaceKind, RubyPlace};
use ruqoku_core::names::Name;
use ruqoku_core::project::{BodyFile, ItemId, PageNames, Replacement, Text, TextKind, display_title};
use ruqoku_core::search::{self, CONTEXT, Field};
use ruqoku_editor::Translate;

use super::Workspace;
use crate::finder::FinderKind;
use crate::notices::NoticeAction;
use crate::replace_preview::{PreviewEvent, PreviewItem, PreviewLine, ReplacePreview, Tick, Wording};

const RUBY: Wording = Wording { title: "name_ruby.title", summary: "name_ruby.summary", confirm: "name_ruby.confirm" };

/// The places listed to add ruby to names: each document's text as it was
/// reviewed, with its places in the order of the preview's lines.
pub(super) struct RubyReview {
    pub(super) preview: Entity<ReplacePreview>,
    docs: Vec<(ItemId, Document, Vec<RubyPlace>)>,
    _sub: Subscription,
}

enum Source {
    Open(Document),
    File(BodyFile),
}

impl Workspace {
    /// Lists the project's names to write one at the active editor's caret.
    pub(super) fn choose_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.active_pane().clone();
        if pane.read(cx).editor().is_none() {
            return;
        }
        if !self.has_names(cx) {
            return;
        }
        pane.update(cx, |p, cx| p.commit_composition(window, cx));
        self.open_finder(FinderKind::Names, window, cx);
    }

    pub(super) fn insert_name(&mut self, name: &Name, _: &mut Window, cx: &mut Context<Self>) {
        let rule = self.project.read(cx).project().manifest().name_ruby;
        let Some(editor) = self.active_pane().read(cx).editor().cloned() else { return };
        editor.update(cx, |e, cx| e.insert_name(name, rule, cx));
    }

    /// Makes a name page from the name selected in the text, in the folder
    /// marked for names, or the one of them the writer chooses.
    pub(super) fn add_name_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lang = cx.lang();
        let pane = self.active_pane().clone();
        pane.update(cx, |p, cx| p.commit_composition(window, cx));
        let Some(editor) = pane.read(cx).editor().cloned() else { return };
        let sel = editor.read(cx).selection();
        let (a, b) = (sel.start(), sel.end());
        let say = |ws: &mut Self, key: &str, cx: &mut Context<Self>| {
            let msg = lang.t(key);
            ws.notices.update(cx, |n, cx| n.text(msg, cx));
        };
        if a.src != b.src || a.pos.para != b.pos.para {
            return say(self, "name_page.one_paragraph", cx);
        }
        let taken = {
            let doc = editor.read(cx).source(a.src).read(cx).doc();
            name_ruby::taken(doc.para(a.pos.para), a.pos.off..b.pos.off)
        };
        let Some((text, reading)) = taken else { return say(self, "name_page.need_selection", cx) };
        let m = self.project.read(cx);
        let whole = m.names().find(&text).into_iter().find(|n| n.range == (0..text.len()));
        if let Some(page) = whole.and_then(|n| n.names.first().map(|n| n.page.clone())) {
            let title = m.project().item(&page).map(|it| display_title(it, lang)).unwrap_or_default();
            let msg = lang.t_args("name_page.exists", &[("name", &text), ("page", &title)]);
            let open = Some(NoticeAction::OpenPage(page));
            self.notices.update(cx, |n, cx| n.post_with(msg, Vec::new(), false, false, open, cx));
            return;
        }
        let folders = m.project().name_folders();
        self.new_name = Some((text, reading));
        match folders.as_slice() {
            [] => say(self, "name_page.no_folder", cx),
            [only] => self.make_name_page(&only.clone(), window, cx),
            _ => self.open_finder(FinderKind::NameFolders, window, cx),
        }
    }

    pub(super) fn make_name_page(&mut self, folder: &ItemId, _: &mut Window, cx: &mut Context<Self>) {
        let Some((text, reading)) = self.new_name.take() else { return };
        let names = PageNames { reading: reading.clone(), ruby: reading.is_some(), ..PageNames::default() };
        match self.project.update(cx, |m, cx| m.command(cx, |p| p.create_name_page(folder, &text, names))) {
            Ok(page) => {
                let lang = cx.lang();
                let p = self.project.read(cx).project();
                let folder = p.item(folder).map(|it| display_title(it, lang)).unwrap_or_default();
                let name = match &reading {
                    Some(r) => format!("{text}《{r}》"),
                    None => text,
                };
                let msg = lang.t_args("name_page.made", &[("name", &name), ("folder", &folder)]);
                let open = Some(NoticeAction::OpenPage(page));
                self.notices.update(cx, |n, cx| n.post_with(msg, Vec::new(), false, false, open, cx));
            }
            Err(e) => self.refused(e, cx),
        }
    }

    /// Whether the project has names, saying how to have them if not.
    fn has_names(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.project.read(cx).names().names().is_empty() {
            return true;
        }
        let msg = cx.t("names.none");
        self.notices.update(cx, |n, cx| n.text(msg, cx));
        false
    }

    /// Finds where the project's rule calls for ruby on a name that lacks
    /// it, in the document at the caret or in every document of the
    /// Manuscript, and lists the places to choose from.
    pub(super) fn review_name_ruby(&mut self, manuscript: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_names(cx) {
            return;
        }
        self.commit_compositions(window, cx);
        let m = self.project.read(cx);
        let p = m.project();
        let ids: Vec<ItemId> = if manuscript {
            p.subtree(&p.manifest().manuscript).into_iter().filter(|id| p.is_document(id)).collect()
        } else {
            let pane = self.active_pane().read(cx);
            let here = pane.caret(cx).map(|(id, _)| id).or_else(|| pane.item().cloned());
            here.filter(|id| p.is_document(id)).into_iter().collect()
        };
        if ids.is_empty() {
            return;
        }
        let (index, rule) = (m.names().clone(), p.manifest().name_ruby);
        let sources: Vec<(ItemId, Source)> = ids
            .into_iter()
            .map(|id| {
                let src = match m.open_doc(&id) {
                    Some(d) => Source::Open(d.read(cx).doc().clone()),
                    None => Source::File(p.body_file(&id)),
                };
                (id, src)
            })
            .collect();
        let found = cx.background_spawn(async move {
            crate::project::par_map(sources, |(id, src): (ItemId, Source)| {
                let doc = match src {
                    Source::Open(d) => Some(d),
                    Source::File(f) => f.read().ok().map(|b| b.doc),
                };
                let found = doc.map(|doc| {
                    let places = name_ruby::review(&index, &doc, rule);
                    (doc, places)
                });
                (id, found)
            })
        });
        cx.spawn_in(window, async move |ws, cx| {
            let found = found.await;
            let _ = ws.update_in(cx, |ws: &mut Workspace, window, cx| ws.show_ruby_review(found, window, cx));
        })
        .detach();
    }

    fn show_ruby_review(
        &mut self,
        found: Vec<(ItemId, Option<(Document, Vec<RubyPlace>)>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lang = cx.lang();
        let failed = found.iter().filter(|(_, f)| f.is_none()).count();
        if failed > 0 {
            let msg = lang.t_args("search.unreadable", &[("n", &i18n::format_int(failed))]);
            self.notices.update(cx, |n, cx| n.error(msg, cx));
        }
        let (mut items, mut docs, mut locked) = (Vec::new(), Vec::new(), 0);
        {
            let p = self.project.read(cx).project();
            for (id, (doc, places)) in found.into_iter().filter_map(|(id, f)| Some((id, f?))) {
                let missing = places.iter().any(|pl| pl.kind == PlaceKind::Missing);
                if places.is_empty() {
                    continue;
                }
                if p.is_locked(&id) {
                    locked += usize::from(missing);
                    continue;
                }
                let Some(title) = p.item(&id).map(|it| display_title(it, lang)) else { continue };
                let lines = places.iter().map(|pl| ruby_line(&doc, pl, lang)).collect();
                items.push(PreviewItem { id: id.clone(), title, lines, checked: missing });
                docs.push((id, doc, places));
            }
        }
        if locked > 0 {
            let msg = lang.t_args("replace.locked", &[("n", &i18n::format_int(locked))]);
            self.notices.update(cx, |n, cx| n.text(msg, cx));
        }
        if items.is_empty() {
            self.notices.update(cx, |n, cx| n.text(lang.t("name_ruby.nothing"), cx));
            return;
        }
        let preview = cx.new(|cx| ReplacePreview::new(items, cx).worded(RUBY));
        let sub = cx.subscribe_in(&preview, window, |ws: &mut Self, _, ev: &PreviewEvent, window, cx| match ev {
            PreviewEvent::Confirm => ws.apply_name_ruby(window, cx),
            PreviewEvent::Cancel => ws.close_ruby_review(window, cx),
        });
        preview.read(cx).focus_handle(cx).focus(window, cx);
        self.ruby_review = Some(RubyReview { preview, docs, _sub: sub });
        cx.notify();
    }

    fn close_ruby_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.ruby_review.take().is_some();
        self.overlay_closed(open, window, cx);
    }

    /// Adds the ruby ticked, in open and closed documents alike, as one
    /// step of the tree's undo.
    fn apply_name_ruby(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.ruby_review.take() else { return };
        self.commit_compositions(window, cx);
        let (mut reps, mut n) = (Vec::new(), 0);
        for (it, (id, doc, places)) in r.preview.read(cx).items().iter().zip(&r.docs) {
            let ticked: Vec<RubyPlace> = places
                .iter()
                .zip(&it.lines)
                .filter(|(_, l)| it.checked && l.tick == Tick::Own(true))
                .map(|(pl, _)| pl.clone())
                .collect();
            if ticked.is_empty() {
                continue;
            }
            let before = match self.project.read(cx).open_doc(id) {
                Some(d) => d.read(cx).doc().clone(),
                None => doc.clone(),
            };
            let mut after = before.clone();
            let given = name_ruby::apply(&mut after, &ticked);
            if given > 0 {
                n += given;
                let texts = vec![(TextKind::Body, Text::Body(before), Text::Body(after))];
                reps.push(Replacement { id: id.clone(), title: None, texts });
            }
        }
        if !reps.is_empty() {
            let result = self.project.update(cx, |m, cx| m.command_with_texts(cx, |p| p.replace_in_project(&reps)));
            match result {
                Ok(_) => {
                    let (n, items) = (i18n::format_int(n), i18n::format_int(reps.len()));
                    let msg = cx.t_args("name_ruby.done", &[("n", &n), ("items", &items)]);
                    // The editors' own undo starts afresh in the documents
                    // changed, so the tree's undo is the way back.
                    let undo = Some(NoticeAction::UndoTree);
                    self.notices.update(cx, |nt, cx| nt.post_with(msg, Vec::new(), false, false, undo, cx));
                    self.inspector.update(cx, |i, cx| i.snapshots_changed(window, cx));
                    self.search.update(cx, |s, cx| s.refresh(cx));
                }
                Err(e) => self.refused(e, cx),
            }
        }
        self.overlay_closed(true, window, cx);
    }
}

/// A place as the preview lists it: a name to add ruby to, its reading
/// shown after it, or one that keeps the other ruby it has, shown as
/// notation.
fn ruby_line(doc: &Document, place: &RubyPlace, lang: Lang) -> PreviewLine {
    let text = &doc.para(place.para).text;
    match &place.kind {
        PlaceKind::Missing => {
            let (excerpt, h) = search::excerpt(text, place.range.clone(), CONTEXT);
            let with = format!("《{}》", place.ruby);
            PreviewLine { field: Field::Text, excerpt, old: h.end..h.end, with, tick: Tick::Own(true) }
        }
        PlaceKind::Differs { over, written } => {
            let (e, h) = search::excerpt(text, over.clone(), CONTEXT);
            let excerpt = format!("{}{}", &e[..h.start], &e[h.end..]);
            let tick = Tick::Listed(lang.t("name_ruby.other"));
            PreviewLine { field: Field::Text, excerpt, old: h.start..h.start, with: written.clone(), tick }
        }
    }
}
