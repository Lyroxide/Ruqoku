//! Commands that change text (§5.8 to §5.11). Every edit is applied to the
//! document that owns the text, and none joins two documents (CV-3, CV-4).

use gpui_kit::{App, AppContext, ClipboardEntry, ClipboardItem, Context, Window};

use ruqoku_core::assists::{self, Plan};
use ruqoku_core::buffer::Buffer;
use ruqoku_core::doc::{Mark, Paragraph, Pos};
use ruqoku_core::edit::{self, Edit, InsertMode, RubyTarget};
use ruqoku_core::history::{self, Group, Selection, StepKind};
use ruqoku_core::i18n;
use ruqoku_core::notation;
use ruqoku_core::project::Reason;
use ruqoku_core::settings::TabInserts;
use ruqoku_core::warnings;
use ruqoku_text::Affinity;

use super::{DocPos, EditorEvent, EditorView, ViewSelection};
use crate::actions::*;
use crate::config::{EditorConfig, Translate};
use crate::ruby::{RubyPopover, RubyPopoverEvent};

impl EditorView {
    /// Runs an edit on one document's buffer, then brings the view's
    /// positions and rows up to date.
    pub(super) fn edit_doc<R>(&mut self, src: usize, cx: &mut Context<Self>, f: impl FnOnce(&mut Buffer) -> R) -> R {
        let (r, delta) = self.sources[src].model.clone().update(cx, |m, cx| m.edit(cx, f));
        if let Some(d) = delta {
            self.follow(src, &d, cx);
        }
        self.sync(cx);
        r
    }

    /// The document an edit applies to, and the selection in it. A selection
    /// that crosses boundaries first loses its parts in the later documents —
    /// they are emptied, never joined — and the edit then applies to the
    /// first document's part (CV-4). None when that document is read-only.
    fn begin_edit(&mut self, cx: &mut Context<Self>) -> Option<(usize, Selection)> {
        let (start, end) = (self.sel.start(), self.sel.end());
        if self.read_only(start.src, cx) {
            return None;
        }
        if start.src != end.src {
            // ED-53: one action, one step in each document, linked as a group.
            let sequence = self.model(start.src).read(cx).buffer().history().sequence().clone();
            let g = Group::new(&sequence, end.src - start.src + 1);
            for src in start.src..=end.src {
                self.model(src).update(cx, |m, _| m.set_group(Some(g)));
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
        self.sel.in_one()
    }

    fn run_plan(&mut self, src: usize, before: Selection, plan: Plan, cx: &mut Context<Self>) {
        let after = self.edit_doc(src, cx, |b| b.run(plan, before));
        self.sel = ViewSelection::local(src, after);
        self.aff = Affinity::Downstream;
        self.goal = None;
        self.touch(cx);
    }

    /// Runs the assists' plan for an event at the selection.
    fn assisted(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&ruqoku_core::doc::Document, Selection, &assists::AssistState, &assists::AssistConfig) -> Plan,
    ) {
        let crossed = self.sel.in_one().is_none();
        let Some((src, sel)) = self.begin_edit(cx) else { return };
        let m = self.model(src).read(cx);
        // A selection crossing documents is replaced, never wrapped (CV-4).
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

    /// Ends the group of an edit across documents: each member learns how
    /// many documents took a step in it.
    pub(super) fn end_group(&mut self, cx: &mut Context<Self>) {
        let Some((g, range)) = self.group.take() else { return };
        let members: Vec<usize> =
            range.clone().filter(|&src| self.model(src).read(cx).buffer().history().in_group(g.id)).collect();
        for src in range {
            let n = members.len() as u32;
            self.model(src).update(cx, |m, _| {
                m.set_group(None);
                m.retag_group(g.id, n);
            });
        }
    }

    pub(super) fn insert_text(&mut self, s: &str, from_ime: bool, cx: &mut Context<Self>) {
        let s = notation::normalize_line_endings(s);
        self.assisted(cx, |d, sel, st, cfg| assists::on_insert(d, sel, &s, from_ime, st, cfg));
    }

    /// Replaces the selection with a fragment, without assists.
    fn replace_selection(
        &mut self,
        kind: StepKind,
        frag: &[Paragraph],
        mode: InsertMode,
        cx: &mut Context<Self>,
    ) -> Option<(usize, Selection, Edit)> {
        let Some((src, before)) = self.begin_edit(cx) else {
            self.end_group(cx);
            return None;
        };
        let e = self.edit_doc(src, cx, |b| b.replace(kind, before.range(), frag, mode, before));
        self.end_group(cx);
        let e = e?;
        self.sel = ViewSelection::caret(DocPos::new(src, e.inserted_end));
        self.goal = None;
        self.touch(cx);
        Some((src, before, e))
    }

    fn delete_selection(&mut self, kind: StepKind, cx: &mut Context<Self>) {
        self.replace_selection(kind, &[Paragraph::default()], InsertMode::Typed, cx);
    }

    pub(super) fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        // Across documents the selection alone goes, even where its first part is empty.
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
            // CV-4: deleting never reaches into the neighbouring document.
            if p.src != h.src {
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
        match cx.global::<EditorConfig>().settings().assists.tab_inserts {
            TabInserts::FullWidthSpace => self.insert_text("\u{3000}", false, cx),
            TabInserts::Tab => self.insert_text("\t", false, cx),
            TabInserts::Nothing => {}
        }
    }

    // ------------------------------------------------------------ undo

    /// The document whose step comes next: the latest undoable step, or the
    /// earliest redoable one, among the documents shown (CV-7). Each
    /// document keeps its own history, so an edit made in another pane is
    /// undone in its turn.
    /// A step that belongs to a group goes with the rest of it while every
    /// member is still the latest step of its document.
    fn history_turn(&self, redo: bool, cx: &App) -> Vec<usize> {
        let tops: Vec<_> = (0..self.sources.len())
            .map(|src| {
                let h = self.model(src).read(cx).buffer().history();
                if redo { h.redo_top() } else { h.undo_top() }
            })
            .collect();
        if redo { history::redo_plan(&tops) } else { history::undo_plan(&tops) }
    }

    fn step(&mut self, redo: bool, cx: &mut Context<Self>) {
        let srcs = self.history_turn(redo, cx);
        // The caret goes to the first document's step.
        let mut caret = None;
        for &src in &srcs {
            if let Some(s) = self.edit_doc(src, cx, |b| if redo { b.redo() } else { b.undo() })
                && caret.is_none()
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

    // ------------------------------------------------------------ clipboard

    /// The selected text; documents are joined with one blank line (CV-5).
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
        // ED-24: plain text in canonical notation plus the private format.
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
                // ED-25: plain text from elsewhere is read as canonical notation.
                return Some(notation::parse_fragment(&notation::normalize_line_endings(s.text())));
            }
        }
        None
    }

    pub(super) fn paste_item(&mut self, item: ClipboardItem, cx: &mut Context<Self>) {
        let Some(frag) = Self::fragment_from(&item) else { return };
        let count = frag.len();
        let Some((src, before, _)) = self.replace_selection(StepKind::Paste, &frag, InsertMode::Paste, cx) else {
            return;
        };
        // TA-12: optionally indent pasted paragraphs.
        if count > 1 && self.model(src).read(cx).config().indent_pasted {
            let start_para = before.start().para;
            let sup = self.model(src).read(cx).config().assist.indent_suppressing.clone();
            let Some((_, at)) = self.sel.in_one() else { return };
            // The step records the caret mapped through the indentation, so redo restores a valid one.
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
        // TA-18: no assist or conversion of any kind — the text is inserted literally.
        let Some(item) = cx.read_from_clipboard() else { return };
        let Some(t) = item.text() else { return };
        let frag: Vec<Paragraph> = notation::normalize_line_endings(&t).split('\n').map(Paragraph::new).collect();
        self.replace_selection(StepKind::Paste, &frag, InsertMode::Paste, cx);
    }

    // ------------------------------------------------------------ span commands

    /// The selection for a span command, which works inside one document.
    fn span_selection(&mut self, cx: &mut Context<Self>) -> Option<(usize, Selection)> {
        if self.composing.is_some() {
            return None;
        }
        let Some((src, sel)) = self.sel.in_one() else {
            self.hint("span.one_document", cx);
            return None;
        };
        (!self.read_only(src, cx)).then_some((src, sel))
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
        // Select the target so it is visible while editing.
        self.sel = ViewSelection::local(
            src,
            Selection::new(Pos::new(target.para, target.range.start), Pos::new(target.para, target.range.end)),
        );
        let base = self.doc(src, cx).para(target.para).text[target.range.clone()].to_string();
        let sites = self.model(src).read(cx).config().sites.clone();
        let anchor = self.anchor_for(DocPos::new(src, Pos::new(target.para, target.range.end)), cx);
        let vertical = self.mode == ruqoku_core::project::WritingMode::Vertical;
        let model = self.model(src).clone();
        let pop = cx.new(|cx| RubyPopover::new(target, base, sites, anchor, vertical, window, cx));
        cx.subscribe_in(&pop, window, move |this: &mut Self, _, ev: &RubyPopoverEvent, window, cx| {
            match ev {
                RubyPopoverEvent::Confirm(target, text) => {
                    // The document may have moved in the view meanwhile.
                    if let Some(src) = this.sources.iter().position(|s| s.model == model) {
                        this.apply_ruby(src, target.clone(), text.clone(), cx);
                    }
                }
                RubyPopoverEvent::Cancel => {}
            }
            this.ruby = None;
            this.focus.focus(window, cx);
            cx.notify();
        })
        .detach();
        pop.update(cx, |p, cx| p.focus(window, cx));
        self.ruby = Some(pop);
        cx.notify();
    }

    fn apply_ruby(&mut self, src: usize, target: RubyTarget, text: String, cx: &mut Context<Self>) {
        let caret = Selection::caret(Pos::new(target.para, target.range.end));
        let before = self.sel.in_one().filter(|(s, _)| *s == src).map_or(caret, |(_, sel)| sel);
        let res = self.edit_doc(src, cx, |b| {
            b.command(StepKind::Span, before, |d| match edit::apply_ruby(d, &target, &text) {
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

    pub(super) fn emphasis(&mut self, _: &Emphasis, _: &mut Window, cx: &mut Context<Self>) {
        let Some((src, before)) = self.span_selection(cx) else { return };
        if before.is_empty() {
            // RB-9: remove the span at the caret, or hint.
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
        self.edit_doc(src, cx, |b| {
            b.command(StepKind::Span, before, |d| {
                let o = edit::set_emphasis_mark(d, before.range(), mark);
                (o.changes, before, ())
            })
        });
        self.touch(cx);
    }

    // ------------------------------------------------------------ warnings and formatting

    pub(super) fn quick_fix(&mut self, _: &QuickFix, _: &mut Window, cx: &mut Context<Self>) {
        let h = self.sel.head;
        let m = self.model(h.src).read(cx);
        if m.config().warn_closing.is_empty() {
            return;
        }
        let mut ws = Vec::new();
        warnings::paragraph_warnings(&m.doc().para(h.pos.para).text, h.pos.para, &m.config().warn_closing, &mut ws);
        let Some(w) = ws.into_iter().find(|w| h.pos.off >= w.start && h.pos.off <= w.end + 3) else {
            self.hint("warning.none_at_caret", cx);
            return;
        };
        self.sel = ViewSelection::local(h.src, Selection::new(Pos::new(w.para, w.start), Pos::new(w.para, w.end)));
        self.delete_selection(StepKind::Command, cx);
    }

    pub(super) fn remove_all_period_warnings(
        &mut self,
        _: &RemoveAllPeriodWarnings,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for src in 0..self.sources.len() {
            let closing = self.model(src).read(cx).config().warn_closing.clone();
            if closing.is_empty() {
                continue;
            }
            let before = self.sel.in_one().filter(|(s, _)| *s == src).map_or_else(Selection::default, |(_, sel)| sel);
            self.edit_doc(src, cx, |b| {
                b.command(StepKind::Command, before, |d| {
                    let ws = warnings::document_warnings(d, &closing);
                    let mut changes = Vec::new();
                    for w in ws.iter().rev() {
                        let e = edit::delete(d, Pos::new(w.para, w.start)..Pos::new(w.para, w.end));
                        changes.push(e.change);
                    }
                    (changes, before, ())
                })
            });
        }
        self.touch(cx);
    }

    /// Moves the caret to the next convention warning, in this document or a later one (TA-15).
    pub fn goto_next_warning(&mut self, cx: &mut Context<Self>) {
        let h = self.sel.head;
        let n = self.sources.len();
        // The caret's document after the caret, the following documents, then from the top.
        for k in 0..=n {
            let src = (h.src + k) % n;
            let m = self.model(src).read(cx);
            let ws = warnings::document_warnings(m.doc(), &m.config().warn_closing);
            let found = if k == 0 {
                ws.iter().find(|w| w.pos() > h.pos).copied()
            } else if k == n {
                ws.first().filter(|w| w.pos() <= h.pos).copied()
            } else {
                ws.first().copied()
            };
            if let Some(w) = found {
                self.change_selection(ViewSelection::caret(DocPos::new(src, w.pos())), Affinity::Downstream, cx);
                return;
            }
        }
    }

    pub(super) fn format_indentation(&mut self, _: &FormatIndentation, _: &mut Window, cx: &mut Context<Self>) {
        // The selected paragraphs, or every paragraph shown.
        let parts: Vec<(usize, std::ops::Range<usize>)> = if self.sel.is_empty() {
            (0..self.sources.len()).map(|src| (src, 0..self.rows.paras(src))).collect()
        } else {
            self.selected_ranges(cx).into_iter().map(|(src, r)| (src, r.start.para..r.end.para + 1)).collect()
        };
        let mut total = None;
        for (src, range) in parts {
            let (sup, text, item) = {
                let m = self.model(src).read(cx);
                (m.config().assist.indent_suppressing.clone(), m.doc().clone(), m.item().clone())
            };
            // SN-3: over a whole document, its text before is kept as a snapshot.
            let whole = range.start == 0 && range.end >= text.len();
            let before = self.sel.in_one().filter(|(s, _)| *s == src).map_or_else(Selection::default, |(_, sel)| sel);
            let r = self.edit_doc(src, cx, |b| {
                b.command(StepKind::Command, before, |d| {
                    let (ch, after) = edit::format_indentation(d, range, &sup, before);
                    let count = ch.len();
                    (ch, after, (count, after))
                })
            });
            if let Some((c, after)) = r {
                if whole && c > 0 {
                    cx.emit(EditorEvent::Snapshot { item, before: text, reason: Reason::Format });
                }
                *total.get_or_insert(0) += c;
                if self.sel.in_one().is_some_and(|(s, _)| s == src) {
                    self.sel = ViewSelection::local(src, after);
                }
            }
        }
        if let Some(n) = total {
            cx.emit(EditorEvent::Hint(cx.t_args("format.indent_done", &[("n", &i18n::format_int(n))])));
        }
        self.touch(cx);
    }

    // ------------------------------------------------------------ view commands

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
