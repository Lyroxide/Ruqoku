use std::ops::Range;

use gpui_kit::{App, AppContext, ClipboardEntry, ClipboardItem, Context, Entity, Focusable, Window};

use ruqoku_core::assists::{self, Plan};
use ruqoku_core::buffer::{Buffer, Cause};
use ruqoku_core::comments;
use ruqoku_core::doc::{Mark, Paragraph, Pos};
use ruqoku_core::edit::{self, InsertMode, RubyTarget};
use ruqoku_core::history::{self, Group, Selection, StepKind};
use ruqoku_core::i18n;
use ruqoku_core::name_ruby;
use ruqoku_core::names::{Name, RubyRule};
use ruqoku_core::notation;
use ruqoku_core::project::Reason;
use ruqoku_core::settings::TabInserts;
use ruqoku_core::{text, warnings};
use ruqoku_text::Affinity;

use super::{DocPos, EditorEvent, EditorView, ViewSelection};
use crate::actions::*;
use crate::comment::{CommentPopover, CommentPopoverEvent};
use crate::config::Translate;
use crate::model::DocModel;
use crate::ruby::{RubyPopover, RubyPopoverEvent};

enum Format {
    Periods,
    Indent,
    Tidy,
}

impl EditorView {
    pub(super) fn edit_doc<R>(&mut self, src: usize, cx: &mut Context<Self>, f: impl FnOnce(&mut Buffer) -> R) -> R {
        let (r, delta) = self.sources[src].model.clone().update(cx, |m, cx| m.edit(cx, f));
        if let Some(d) = delta {
            if self.sources.len() > 1 && d.applied.iter().any(|a| matches!(a.cause, Cause::Edit { .. })) {
                for other in &self.sources {
                    if other.model.read(cx).buffer().history().redo_top().is_some() {
                        other.model.update(cx, |m, cx| m.edit(cx, Buffer::discard_redo));
                    }
                }
            }
            self.follow(src, &d, cx);
            self.sync_source_delta(src, &d, cx);
        }
        self.sync(cx);
        r
    }

    fn clear_trailing_docs_in_undo_group(&mut self, start: DocPos, end: DocPos, cx: &mut Context<Self>) {
        let sequence = self.source(start.src).read(cx).buffer().history().sequence().clone();
        let g = Group::new(&sequence, end.src - start.src + 1);
        for src in start.src..=end.src {
            self.source(src).update(cx, |m, _| m.set_group(Some(g)));
        }
        self.group = Some((g, start.src..=end.src));
        for src in (start.src + 1..=end.src).rev() {
            let range = self.range_in(src, cx);
            let before = Selection::new(range.start, range.end);
            self.edit_doc(src, cx, |b| {
                b.replace(StepKind::Delete, range, &[Paragraph::default()], InsertMode::Typed, before)
            });
        }
        let first_end = DocPos::new(start.src, self.doc(start.src, cx).end());
        self.sel = if self.sel.anchor <= self.sel.head {
            ViewSelection::new(start, first_end)
        } else {
            ViewSelection::new(first_end, start)
        };
    }

    fn collapse_cross_doc_selection_for_edit(&mut self, cx: &mut Context<Self>) -> Option<(usize, Selection)> {
        let (start, end) = (self.sel.start(), self.sel.end());
        if self.refuses_selection(self.sel, cx) {
            return None;
        }
        if start.src != end.src {
            self.clear_trailing_docs_in_undo_group(start, end, cx);
        }
        self.sel.in_one()
    }

    fn run_plan(&mut self, src: usize, before: Selection, plan: Plan, cx: &mut Context<Self>) {
        let after = self.edit_doc(src, cx, |b| b.run(plan, before));
        self.sel = ViewSelection::local(src, after);
        self.aff = Affinity::Downstream;
        self.touch(cx);
    }

    fn assisted(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&ruqoku_core::doc::Document, Selection, &assists::AssistState, &assists::AssistConfig) -> Plan,
    ) {
        let crossed = self.sel.in_one().is_none();
        let Some((src, sel)) = self.collapse_cross_doc_selection_for_edit(cx) else { return };
        let m = self.source(src).read(cx);
        let unwrapped;
        let cfg = if crossed {
            unwrapped = assists::AssistConfig { wrap_selection: false, ..m.config().assist.clone() };
            &unwrapped
        } else {
            &m.config().assist
        };
        let plan = f(m.doc(), sel, m.buffer().assist_state(), cfg);
        self.run_plan(src, sel, plan, cx);
        self.end_group(cx);
    }

    pub(super) fn end_group(&mut self, cx: &mut Context<Self>) {
        let Some((g, range)) = self.group.take() else { return };
        let n = range.clone().filter(|&src| self.source(src).read(cx).buffer().history().in_group(g.id)).count() as u32;
        for src in range {
            self.source(src).update(cx, |m, _| {
                m.set_group(None);
                m.retag_group(g.id, n);
            });
        }
    }

    pub(super) fn insert_text(&mut self, s: &str, from_ime: bool, cx: &mut Context<Self>) {
        let s = notation::normalize_line_endings(s);
        self.assisted(cx, |d, sel, st, cfg| assists::on_insert(d, sel, &s, from_ime, st, cfg));
    }

    fn replace_selection(
        &mut self,
        kind: StepKind,
        frag: &[Paragraph],
        mode: InsertMode,
        cx: &mut Context<Self>,
    ) -> Option<(usize, Selection, Selection)> {
        let Some((src, before)) = self.collapse_cross_doc_selection_for_edit(cx) else {
            self.end_group(cx);
            return None;
        };
        let e = self.edit_doc(src, cx, |b| b.replace(kind, before.range(), frag, mode, before));
        self.end_group(cx);
        let at = Selection::caret(e?.replaced.inserted_end);
        self.sel = ViewSelection::local(src, at);
        self.touch(cx);
        Some((src, before, at))
    }

    /// Writes `name` at the caret, over the selection: with its ruby where
    /// `rule` calls for it there, and the indent where it starts a paragraph.
    /// Nothing is written while text is composed or where the document takes
    /// no edits.
    pub fn insert_name(&mut self, name: &Name, rule: RubyRule, cx: &mut Context<Self>) {
        if self.composing.is_some() {
            return;
        }
        let at = self.sel.start();
        let written = name_ruby::written(&self.names, self.doc(at.src, cx), at.pos, name, rule);
        self.assisted(cx, |d, sel, st, cfg| assists::on_insert_name(d, sel, &written, st, cfg));
    }

    fn delete_selection(&mut self, kind: StepKind, cx: &mut Context<Self>) {
        self.replace_selection(kind, &[Paragraph::default()], InsertMode::Typed, cx);
    }

    pub(super) fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.sel.in_one().is_none() {
            return self.delete_selection(StepKind::Delete, cx);
        }
        self.assisted(cx, assists::on_backspace);
    }

    pub(super) fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.sel.in_one().is_none() {
            return self.delete_selection(StepKind::Delete, cx);
        }
        self.assisted(cx, |d, sel, st, _| assists::on_delete(d, sel, st));
    }

    fn delete_word(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.sel.is_empty() {
            let h = self.sel.head;
            let p = if forward { self.next_word(h, cx) } else { self.prev_word(h, cx) };
            if p.src != h.src || self.refuses_edit(h.src, cx) {
                return;
            }
            self.sel = ViewSelection::new(h, p);
        }
        if !self.sel.is_empty() {
            self.delete_selection(StepKind::Delete, cx);
        }
    }

    pub(super) fn delete_word_back(&mut self, _: &DeleteWordBack, _: &mut Window, cx: &mut Context<Self>) {
        self.delete_word(false, cx);
    }

    pub(super) fn delete_word_forward(&mut self, _: &DeleteWordForward, _: &mut Window, cx: &mut Context<Self>) {
        self.delete_word(true, cx);
    }

    pub(super) fn new_paragraph(&mut self, _: &NewParagraph, _: &mut Window, cx: &mut Context<Self>) {
        self.assisted(cx, assists::on_paragraph_break);
    }

    pub(super) fn insert_tab(&mut self, _: &InsertTab, _: &mut Window, cx: &mut Context<Self>) {
        match self.source(self.sel.start().src).read(cx).config().tab_inserts {
            TabInserts::FullWidthSpace => self.insert_text("\u{3000}", false, cx),
            TabInserts::Tab => self.insert_text("\t", false, cx),
            TabInserts::Nothing => {}
        }
    }

    fn history_turn(&self, redo: bool, cx: &App) -> Vec<usize> {
        let tops: Vec<_> = (0..self.sources.len())
            .map(|src| {
                let h = self.source(src).read(cx).buffer().history();
                if redo { h.redo_top() } else { h.undo_top() }
            })
            .collect();
        if !redo {
            return history::undo_plan(&tops);
        }
        let plan = history::redo_plan(&tops);
        if let Some(&first) = plan.first() {
            let pending = self.source(first).read(cx).buffer().history();
            if self.sources.iter().any(|s| pending.redo_blocked_by(s.model.read(cx).buffer().history())) {
                return Vec::new();
            }
        }
        plan
    }

    fn step(&mut self, redo: bool, cx: &mut Context<Self>) {
        let srcs = self.history_turn(redo, cx);
        // A step over several documents goes back whole or not at all.
        if let Some(&src) = srcs.iter().find(|&&src| self.read_only(src, cx)) {
            self.refuses_edit(src, cx);
            return;
        }
        let mut caret = None;
        for &src in &srcs {
            if let Some(s) = self.edit_doc(src, cx, |b| if redo { b.redo() } else { b.undo_in_view(srcs.len()) })
                && (caret.is_none() || src == self.sel.head.src)
            {
                caret = Some((src, s));
            }
        }
        if let Some((src, s)) = caret {
            self.sel = ViewSelection::local(src, s);
            self.touch(cx);
        }
    }

    pub(super) fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        self.step(false, cx);
    }

    pub(super) fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        self.step(true, cx);
    }

    pub(super) fn selected_fragment(&self, cx: &App) -> Vec<Paragraph> {
        let mut out = Vec::new();
        for (k, (src, range)) in self.selected_ranges(cx).into_iter().enumerate() {
            if k > 0 {
                out.push(Paragraph::default());
            }
            out.extend(self.doc(src, cx).fragment(range));
        }
        out
    }

    fn clipboard_item(&self, cx: &App) -> Option<ClipboardItem> {
        if self.sel.is_empty() {
            return None;
        }
        let s = notation::write_fragment(&self.selected_fragment(cx));
        Some(ClipboardItem::new_string_with_json_metadata(
            s.clone(),
            serde_json::json!({ "format": "ruqoku/1", "notation": s }),
        ))
    }

    pub(super) fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = self.clipboard_item(cx) {
            cx.write_to_clipboard(item);
        }
    }

    pub(super) fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        if self.refuses_selection(self.sel, cx) {
            return;
        }
        if let Some(item) = self.clipboard_item(cx) {
            cx.write_to_clipboard(item);
            self.delete_selection(StepKind::Cut, cx);
        }
    }

    pub(super) fn copy_plain_reading(&mut self, _: &CopyPlainReading, _: &mut Window, cx: &mut Context<Self>) {
        if self.sel.is_empty() {
            return;
        }
        let s: Vec<String> = self.selected_fragment(cx).into_iter().map(|p| p.text).collect();
        cx.write_to_clipboard(ClipboardItem::new_string(s.join("\n")));
    }

    fn fragment_from(item: &ClipboardItem) -> Option<Vec<Paragraph>> {
        for e in item.entries() {
            if let ClipboardEntry::String(s) = e {
                if let Some(v) = s.metadata_json::<serde_json::Value>()
                    && v.get("format").and_then(|f| f.as_str()) == Some("ruqoku/1")
                    && let Some(n) = v.get("notation").and_then(|n| n.as_str())
                {
                    return Some(notation::parse_fragment(n));
                }
                return Some(notation::parse_fragment(s.text()));
            }
        }
        None
    }

    pub(super) fn paste_item(&mut self, item: ClipboardItem, cx: &mut Context<Self>) {
        let Some(frag) = Self::fragment_from(&item) else { return };
        let count = frag.len();
        let Some((src, before, at)) = self.replace_selection(StepKind::Paste, &frag, InsertMode::Paste, cx) else {
            return;
        };
        if count > 1 && self.source(src).read(cx).config().indent_pasted {
            let start_para = before.start().para;
            let sup = self.source(src).read(cx).config().assist.indent_suppressing.clone();
            let after = self.edit_doc(src, cx, |b| {
                b.command(StepKind::Assist, at, |d| {
                    let (ch, after) = edit::format_indentation(d, start_para..start_para + count, &sup, at);
                    (ch, after, after)
                })
            });
            if let Some(a) = after {
                self.sel = ViewSelection::local(src, a);
            }
        }
    }

    pub(super) fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = cx.read_from_clipboard() {
            self.paste_item(item, cx);
        }
    }

    pub(super) fn paste_without_assists(&mut self, _: &PasteWithoutAssists, _: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else { return };
        let Some(t) = item.text() else { return };
        let frag: Vec<Paragraph> = notation::normalize_line_endings(&t).split('\n').map(Paragraph::new).collect();
        self.replace_selection(StepKind::Paste, &frag, InsertMode::Paste, cx);
    }

    fn selection_in_one_document(&mut self, hint: &str, cx: &mut Context<Self>) -> Option<(usize, Selection)> {
        if self.composing.is_some() {
            return None;
        }
        self.sel.in_one().or_else(|| {
            self.hint(hint, cx);
            None
        })
    }

    fn span_selection(&mut self, cx: &mut Context<Self>) -> Option<(usize, Selection)> {
        let (src, sel) = self.selection_in_one_document("span.one_document", cx)?;
        (!self.refuses_edit(src, cx)).then_some((src, sel))
    }

    pub(super) fn ruby(&mut self, _: &Ruby, window: &mut Window, cx: &mut Context<Self>) {
        let Some((src, sel)) = self.span_selection(cx) else { return };
        match edit::ruby_target(self.doc(src, cx), sel.range()) {
            Ok(t) => self.open_ruby_popover(src, t, window, cx),
            Err(e) => self.hint(e.key(), cx),
        }
    }

    pub(super) fn open_ruby_popover(
        &mut self,
        src: usize,
        target: RubyTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sel = ViewSelection::local(
            src,
            Selection::new(Pos::new(target.para, target.range.start), Pos::new(target.para, target.range.end)),
        );
        let base = self.doc(src, cx).para(target.para).text[target.range.clone()].to_string();
        let anchor = self.anchor_for(DocPos::new(src, Pos::new(target.para, target.range.end)), crate::ruby::WIDTH, cx);
        let model = self.source(src).clone();
        let pop = cx.new(|cx| RubyPopover::new(target, base.clone(), anchor, window, cx));
        cx.subscribe_in(&pop, window, move |this: &mut Self, popover, ev: &RubyPopoverEvent, window, cx| {
            let refocus = this.refocus_after(&popover, window, cx);
            if let RubyPopoverEvent::Confirm(original, text) = ev {
                let target = this.sources.iter().position(|s| s.model == model).and_then(|src| {
                    let sel = this.sel_in(src)?;
                    let doc = this.doc(src, cx);
                    let current = edit::ruby_target(doc, sel.range()).ok()?;
                    (current.existing == original.existing
                        && doc.para(current.para).text[current.range.clone()] == base)
                        .then_some((src, current))
                });
                let Some((src, target)) = target else {
                    popover.update(cx, |p, _| p.keep_open());
                    this.hint("span.changed", cx);
                    return;
                };
                if this.refuses_edit(src, cx) {
                    popover.update(cx, |p, _| p.keep_open());
                    return;
                }
                this.apply_ruby(src, &target, text, cx);
            }
            this.ruby = None;
            if refocus {
                this.focus.focus(window, cx);
            }
            cx.notify();
        })
        .detach();
        pop.update(cx, |p, cx| p.focus(window, cx));
        self.ruby = Some(pop);
        cx.notify();
    }

    fn refocus_after<T: Focusable + 'static>(&self, pop: &Entity<T>, window: &Window, cx: &App) -> bool {
        pop.read(cx).focus_handle(cx).contains_focused(window, cx)
            || window.focused(cx).is_none()
            || self.focus.is_focused(window)
    }

    fn apply_ruby(&mut self, src: usize, target: &RubyTarget, text: &str, cx: &mut Context<Self>) {
        let caret = Selection::caret(Pos::new(target.para, target.range.end));
        let before = self.sel_in(src).unwrap_or(caret);
        let res = self.edit_doc(src, cx, |b| {
            b.command(StepKind::Span, before, |d| match edit::apply_ruby(d, target, text) {
                Ok(c) => (vec![c], caret, Ok(())),
                Err(e) => (Vec::new(), before, Err(e)),
            })
        });
        match res {
            Some(Ok(())) => {
                self.sel = ViewSelection::local(src, caret);
                self.touch(cx);
            }
            Some(Err(e)) => self.hint(e.key(), cx),
            None => {}
        }
    }

    pub(super) fn add_comment_action(&mut self, _: &AddComment, window: &mut Window, cx: &mut Context<Self>) {
        self.open_comment_popover(window, cx);
    }

    /// The phrase a link made now would start from: the selection, or the
    /// sentence at the caret, which is selected so that the writer sees it.
    /// The caller moves the selection on once the link is made or not, so
    /// that the next key does not type over the phrase. `None`, with a hint
    /// that says why when it is not plain, when there is none.
    pub fn link_phrase(&mut self, cx: &mut Context<Self>) -> Option<(Entity<DocModel>, Range<Pos>)> {
        let (src, sel) = self.selection_in_one_document("comment.one_document", cx)?;
        if self.source(src).read(cx).buffer().is_read_only() {
            return None;
        }
        let range = comments::anchor_range(self.doc(src, cx), sel.range());
        if range.is_empty() {
            self.hint("link.no_phrase", cx);
            return None;
        }
        self.sel = ViewSelection::local(src, Selection::new(range.start, range.end));
        self.touch(cx);
        Some((self.source(src).clone(), range))
    }

    /// Opens the note box anchored to the current selection (or the
    /// sentence at the caret when nothing is selected), to add a revision
    /// note or foreshadowing.
    pub fn open_comment_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((src, sel)) = self.selection_in_one_document("comment.one_document", cx) else { return };
        if self.source(src).read(cx).buffer().is_read_only() {
            return;
        }
        let version = self.source(src).read(cx).buffer().version();
        let doc = self.doc(src, cx);
        let range = comments::anchor_range(doc, sel.range());
        let quote = comments::extract_quote(doc, range.clone());
        if range.start < range.end {
            self.sel = ViewSelection::local(src, Selection::new(range.start, range.end));
        }
        let anchor = self.anchor_for(DocPos::new(src, range.end), crate::comment::WIDTH, cx);
        let model = self.source(src).clone();
        let pop = cx.new(|cx| CommentPopover::new(quote.clone(), anchor, window, cx));
        cx.subscribe_in(&pop, window, move |this: &mut Self, popover, ev: &CommentPopoverEvent, window, cx| {
            let refocus = this.refocus_after(&popover, window, cx);
            let src = this.sources.iter().position(|s| s.model == model);
            let unchanged = model.read(cx).buffer().version() == version;
            match ev {
                CommentPopoverEvent::Confirm(kind, body) => {
                    let target = src.and_then(|src| {
                        if model.read(cx).buffer().is_read_only() {
                            return None;
                        }
                        let mapped = if unchanged { range.clone() } else { this.sel_in(src)?.range() };
                        let valid = unchanged || comments::extract_quote(this.doc(src, cx), mapped.clone()) == quote;
                        valid.then_some((src, mapped))
                    });
                    let Some((src, target)) = target else {
                        popover.update(cx, |p, _| p.keep_open());
                        this.hint("span.changed", cx);
                        return;
                    };
                    let added = model.update(cx, |m, cx| m.add_comment(target, kind.clone(), body.clone(), cx));
                    this.active_comment = Some(added.id);
                    this.sel = ViewSelection::local(src, Selection::caret(added.end));
                    this.touch(cx);
                }
                CommentPopoverEvent::Cancel => {
                    if let Some(src) = src
                        && unchanged
                    {
                        this.sel = ViewSelection::local(src, sel);
                    } else {
                        this.sel = ViewSelection::caret(this.clamp(this.sel.head, cx));
                    }
                }
            }
            this.comment = None;
            if refocus {
                this.focus.focus(window, cx);
            }
            cx.notify();
        })
        .detach();
        pop.update(cx, |p, cx| p.focus(window, cx));
        self.comment = Some(pop);
        cx.notify();
    }

    pub(super) fn emphasis(&mut self, _: &Emphasis, _: &mut Window, cx: &mut Context<Self>) {
        let Some((src, before)) = self.span_selection(cx) else { return };
        if before.is_empty() {
            let caret = before.head;
            let r = self.edit_doc(src, cx, |b| {
                b.command(StepKind::Span, before, |d| match edit::remove_emphasis_at(d, caret) {
                    Some(c) => (vec![c], before, true),
                    None => (Vec::new(), before, false),
                })
            });
            if r != Some(true) {
                self.hint("emphasis.select_first", cx);
            }
        } else {
            let r = self.edit_doc(src, cx, |b| {
                b.command(StepKind::Span, before, |d| {
                    let o = edit::toggle_emphasis(d, before.range());
                    (o.changes, before, o.skipped_ruby)
                })
            });
            if r == Some(true) {
                self.hint("emphasis.skipped_ruby", cx);
            }
        }
        self.touch(cx);
    }

    pub(super) fn set_mark(&mut self, mark: Mark, cx: &mut Context<Self>) {
        let Some((src, before)) = self.span_selection(cx) else { return };
        let skipped = self.edit_doc(src, cx, |b| {
            b.command(StepKind::Span, before, |d| {
                let o = edit::set_emphasis_mark(d, before.range(), mark);
                (o.changes, before, o.skipped_ruby)
            })
        });
        if skipped == Some(true) {
            self.hint("emphasis.skipped_ruby", cx);
        }
        self.touch(cx);
    }

    pub(super) fn quick_fix(&mut self, _: &QuickFix, _: &mut Window, cx: &mut Context<Self>) {
        let h = self.sel.head;
        if self.composing.is_some() || self.refuses_edit(h.src, cx) {
            return;
        }
        let m = self.source(h.src).read(cx);
        let p = m.doc().para(h.pos.para);
        let mut ws = Vec::new();
        warnings::paragraph_warnings(p, h.pos.para, &m.config().checks, &mut ws);
        let at_caret = ws.iter().find(|w| w.pos() == h.pos).or_else(|| {
            ws.iter().find(|w| {
                (w.start..=w.end).contains(&h.pos.off)
                    || (w.rule == warnings::Rule::Period && text::next_boundary(&p.text, w.end) == h.pos.off)
            })
        });
        let Some(w) = at_caret else {
            self.hint("warning.none_at_caret", cx);
            return;
        };
        self.apply_findings(h.src, std::slice::from_ref(w), cx);
        self.touch(cx);
    }

    pub fn goto_next_warning(&mut self, cx: &mut Context<Self>) {
        if self.composing.is_some() {
            return;
        }
        let h = self.sel.head;
        let n = self.sources.len();
        let mut ws = Vec::new();
        for k in 0..=n {
            let src = (h.src + k) % n;
            let m = self.source(src).read(cx);
            let start = if k == 0 { h.pos.para } else { 0 };
            let end = if k == n { h.pos.para + 1 } else { m.doc().len() };
            for i in start..end {
                ws.clear();
                warnings::paragraph_warnings(m.doc().para(i), i, &m.config().checks, &mut ws);
                if let Some(w) = ws.iter().find(|w| k != 0 || w.pos() > h.pos) {
                    self.change_selection(ViewSelection::caret(DocPos::new(src, w.pos())), Affinity::Downstream, cx);
                    self.hint(w.rule.hint(), cx);
                    return;
                }
            }
        }
    }

    pub(super) fn remove_all_period_warnings(
        &mut self,
        _: &RemoveAllPeriodWarnings,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.format_documents(Format::Periods, cx);
    }

    pub(super) fn format_indentation(&mut self, _: &FormatIndentation, _: &mut Window, cx: &mut Context<Self>) {
        self.format_documents(Format::Indent, cx);
    }

    pub(super) fn tidy_manuscript(&mut self, _: &TidyManuscript, _: &mut Window, cx: &mut Context<Self>) {
        self.format_documents(Format::Tidy, cx);
    }

    fn apply_findings(&mut self, src: usize, ws: &[warnings::Warning], cx: &mut Context<Self>) {
        let before = if self.sel.touches(src) {
            let r = self.range_in(src, cx);
            if self.sel.anchor <= self.sel.head {
                Selection::new(r.start, r.end)
            } else {
                Selection::new(r.end, r.start)
            }
        } else {
            Selection::default()
        };
        let after = self.edit_doc(src, cx, |b| {
            b.command(StepKind::Command, before, |d| {
                let (changes, after) = warnings::apply(d, ws, before);
                (changes, after, after)
            })
        });
        if let Some(after) = after {
            if self.sel.anchor.src == src {
                self.sel.anchor.pos = after.anchor;
            }
            if self.sel.head.src == src {
                self.sel.head.pos = after.head;
            }
        }
    }

    fn format_documents(&mut self, format: Format, cx: &mut Context<Self>) {
        if self.composing.is_some() {
            return;
        }
        let parts: Vec<_> = if self.sel.is_empty() || matches!(format, Format::Periods) {
            (0..self.sources.len()).map(|src| (src, 0..self.rows.paras(src))).collect()
        } else {
            self.selected_ranges(cx)
                .into_iter()
                .filter_map(|(src, r)| {
                    // Selecting up to the start of the next paragraph
                    // doesn't select any of its text.
                    let end = r.end.para + usize::from(r.end.off != 0 || src != self.sel.end().src);
                    (r.start.para < end).then_some((src, r.start.para..end))
                })
                .collect()
        };
        if parts.len() == 1 && self.refuses_edit(parts[0].0, cx) {
            return;
        }
        let mut total = 0;
        for (src, range) in parts {
            let m = self.source(src).read(cx);
            if !m.buffer().is_editable() {
                continue;
            }
            let cfg = m.config();
            let checks = match format {
                Format::Indent => {
                    warnings::Checks { indent: Some(cfg.assist.indent_suppressing.clone()), ..Default::default() }
                }
                Format::Periods => warnings::Checks { closing: cfg.checks.closing.clone(), ..Default::default() },
                Format::Tidy => cfg.checks.clone(),
            };
            let whole = range.start == 0 && range.end == m.doc().len();
            let ws = warnings::document_warnings(m.doc(), range, &checks);
            if ws.is_empty() {
                continue;
            }
            let snapshot = (whole && !matches!(format, Format::Periods)).then(|| EditorEvent::Snapshot {
                item: m.item().clone(),
                before: m.buffer().document_for_save(),
                reason: Reason::Format,
            });
            self.apply_findings(src, &ws, cx);
            if let Some(event) = snapshot {
                cx.emit(event);
            }
            total += ws.len();
        }
        let key = match format {
            Format::Tidy => Some("format.tidy_done"),
            Format::Indent => Some("format.indent_done"),
            Format::Periods => None,
        };
        if let Some(key) = key {
            cx.emit(EditorEvent::Hint(cx.t_args(key, &[("n", &i18n::format_int(total))])));
        }
        self.touch(cx);
    }

    pub(super) fn zoom_in(&mut self, _: &ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(self.zoom + 0.1, cx);
    }
    pub(super) fn zoom_out(&mut self, _: &ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(self.zoom - 0.1, cx);
    }
    pub(super) fn zoom_reset(&mut self, _: &ZoomReset, _: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(1.0, cx);
    }
    pub(super) fn toggle_mode(&mut self, _: &ToggleWritingMode, _: &mut Window, cx: &mut Context<Self>) {
        let m = self.mode.toggled();
        self.set_mode(m, cx);
    }
    pub(super) fn show_character_palette(
        &mut self,
        _: &ShowCharacterPalette,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        window.show_character_palette();
    }
}
