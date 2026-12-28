use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementInputHandler, Entity, Focusable, InputEvent, InputHandler,
    Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, OperatingSystem, Pixels, PlatformInfo,
    PlatformTarget, Point, TestAppContext, UTF16Selection, Window, px, size,
};

use ruqoku_core::assists::AssistConfig;
use ruqoku_core::compare::{Extent, Mark, MarkKind};
use ruqoku_core::font::FamilyId;
use ruqoku_core::history::Sequence;
use ruqoku_core::keymap::{Keymap, Overrides};
use ruqoku_core::names::NameIndex;
use ruqoku_core::notation;
use ruqoku_core::project::{ItemId, WritingMode};
use ruqoku_core::settings::{AppSettings, BoundaryStyle, ModeAppearance};
use ruqoku_editor::colors::contrast;
use ruqoku_editor::keymap;
use ruqoku_editor::{
    DocConfig, DocModel, DocPos, EditorConfig, EditorEvent, EditorView, InvisibleKind, InvisibleMark, Meant, NameAt,
    NameMark, PageBox, ScrollPos, ViewSelection,
};
use ruqoku_text::fonts::FontClass;
use ruqoku_text::{FaceSource, Family, FontRegistry};

#[path = "editor/boxes.rs"]
mod boxes;
#[path = "editor/heads.rs"]
mod heads;
#[path = "editor/page.rs"]
mod page;

fn fonts_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts"))
}

fn setup(cx: &mut TestAppContext) {
    setup_on(cx, OperatingSystem::Linux);
}

fn setup_on(cx: &mut TestAppContext, os: OperatingSystem) {
    cx.set_platform_info(PlatformInfo { os, target: PlatformTarget::Native });
    cx.update(|cx| {
        let registry = Arc::new(FontRegistry::new(fonts_dir()));
        cx.set_global(EditorConfig::new(AppSettings::default(), registry));
        cx.set_global(ProjectSequence(Sequence::new()));
        keymap::install_defaults(cx);
    });
}

fn plain_assists() -> AssistConfig {
    AssistConfig {
        bracket_pairing: false,
        wrap_selection: false,
        convert_notation: false,
        substitute_marks: false,
        space_after_marks: false,
        indent: false,
        ..AssistConfig::default()
    }
}

struct ProjectSequence(Sequence);
impl gpui_kit::Global for ProjectSequence {}

fn doc_model(cx: &mut TestAppContext, item: &str, title: &str, text: &str, assist: AssistConfig) -> Entity<DocModel> {
    let doc = notation::read_document(text);
    let (item, title) = (ItemId::parse(item).unwrap(), title.to_string());
    let config = DocConfig { assist, ..DocConfig::default() };
    cx.update(|cx| {
        let sequence = cx.global::<ProjectSequence>().0.clone();
        cx.new(|_| DocModel::new(item, title, doc, false, config, sequence))
    })
}

fn model(cx: &mut TestAppContext, text: &str, assist: AssistConfig) -> Entity<DocModel> {
    doc_model(cx, "doc", "", text, assist)
}

const SIZE: (f32, f32) = (800.0, 600.0);

fn frame(window: &mut Window, cx: &mut App) {
    window.refresh();
    window.draw(cx).clear(cx);
}

struct Ime<'a> {
    handler: ElementInputHandler<EditorView>,
    window: &'a mut Window,
}

impl Ime<'_> {
    fn commit_text(&mut self, text: &str, cx: &mut App) {
        self.handler.replace_text_in_range(None, text, self.window, cx);
        frame(self.window, cx);
    }

    fn compose_text(&mut self, text: &str, selected: Option<std::ops::Range<usize>>, cx: &mut App) {
        self.handler.replace_and_mark_text_in_range(None, text, selected, self.window, cx);
        frame(self.window, cx);
    }

    fn marked_text_range(&mut self, cx: &mut App) -> Option<std::ops::Range<usize>> {
        self.handler.marked_text_range(self.window, cx)
    }

    fn selected_text_range(&mut self, cx: &mut App) -> Option<UTF16Selection> {
        self.handler.selected_text_range(false, self.window, cx)
    }

    /// Where the platform opens its panel: GPUI's own pick from the
    /// handler's answers, as on Wayland.
    fn panel_bounds(&mut self, cx: &mut App) -> Bounds<Pixels> {
        let marked = self.handler.marked_text_range(self.window, cx);
        let sel = self.handler.selected_text_range(true, self.window, cx).expect("a selection");
        let (h, w) = (&mut self.handler, &mut *self.window);
        gpui_kit::PlatformInputHandler::compute_ime_candidate_bounds(marked, &sel, |r| h.bounds_for_range(r, w, cx))
            .expect("the panel's bounds")
    }
}

struct Ed {
    window: AnyWindowHandle,
    view: Entity<EditorView>,
}

fn open(cx: &mut TestAppContext, docs: &[Entity<DocModel>], mode: WritingMode) -> Ed {
    let docs = docs.to_vec();
    let handle = cx
        .open_window(size(px(SIZE.0), px(SIZE.1)), move |window, cx| EditorView::with_sources(docs, mode, window, cx));
    let view = handle.update(cx, |_, _, cx| cx.entity()).expect("window");
    let ed = Ed { window: handle.into(), view };
    ed.with(cx, |w, cx| {
        ed.view.read(cx).focus_handle(cx).focus(w, cx);
        frame(w, cx);
    });
    ed
}

type Events<T> = Rc<RefCell<Vec<T>>>;

impl Ed {
    fn events<T: 'static>(
        &self,
        cx: &mut TestAppContext,
        project: impl Fn(&EditorEvent) -> Option<T> + 'static,
    ) -> (Events<T>, gpui_kit::Subscription) {
        let events = Events::default();
        let seen = events.clone();
        let sub = cx.update(|cx| {
            cx.subscribe(&self.view, move |_, ev: &EditorEvent, _| {
                if let Some(value) = project(ev) {
                    seen.borrow_mut().push(value);
                }
            })
        });
        (events, sub)
    }

    fn with<R>(&self, cx: &mut TestAppContext, f: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        cx.update_window(self.window, |_, window, cx| f(window, cx)).expect("window")
    }

    fn activate(&self, cx: &mut TestAppContext) {
        self.with(cx, |w, _| w.activate_window());
        cx.run_until_parked();
    }

    fn press(&self, cx: &mut TestAppContext, keys: &str) {
        for k in keys.split(' ') {
            self.with(cx, |w, cx| {
                let Ok(key) = Keystroke::parse_with_os(k, cx.platform_info().os) else { panic!("bad keystroke {k}") };
                frame(w, cx);
                w.dispatch_keystroke(key, cx);
                frame(w, cx);
            });
        }
    }

    fn type_text(&self, cx: &mut TestAppContext, text: &str) {
        for c in text.chars() {
            let s = c.to_string();
            self.with(cx, |w, cx| {
                let Ok(mut key) = Keystroke::parse_with_os(&s, cx.platform_info().os) else {
                    panic!("bad keystroke {s}")
                };
                key.key_char = Some(s);
                w.dispatch_keystroke(key, cx);
                frame(w, cx);
            });
        }
    }

    fn ime<R>(&self, cx: &mut TestAppContext, f: impl FnOnce(&mut Ime, &mut App) -> R) -> R {
        let view = self.view.clone();
        self.with(cx, move |w, cx| {
            let bounds = Bounds { origin: Point::default(), size: size(px(SIZE.0), px(SIZE.1)) };
            let mut input = Ime { handler: ElementInputHandler::new(bounds, view), window: w };
            f(&mut input, cx)
        })
    }

    fn click(&self, cx: &mut TestAppContext, position: Point<Pixels>) {
        self.clicks(cx, position, Modifiers::default(), 1);
    }

    fn clicks(&self, cx: &mut TestAppContext, position: Point<Pixels>, modifiers: Modifiers, count: usize) {
        self.with(cx, |w, cx| {
            for click_count in 1..=count {
                let (button, first_mouse) = (MouseButton::Left, false);
                w.dispatch_event(
                    MouseDownEvent { button, position, modifiers, click_count, first_mouse }.to_platform_input(),
                    cx,
                );
                frame(w, cx);
                w.dispatch_event(MouseUpEvent { button, position, modifiers, click_count }.to_platform_input(), cx);
                frame(w, cx);
            }
        });
    }

    fn sel(&self, cx: &mut TestAppContext) -> ((usize, usize), (usize, usize)) {
        let (a, h) = self.dsel(cx);
        assert_eq!((a.0, h.0), (0, 0), "selection outside the first document");
        ((a.1, a.2), (h.1, h.2))
    }

    fn dsel(&self, cx: &mut TestAppContext) -> ((usize, usize, usize), (usize, usize, usize)) {
        self.view.read_with(cx, |v, _| {
            let s = v.selection();
            ((s.anchor.src, s.anchor.pos.para, s.anchor.pos.off), (s.head.src, s.head.pos.para, s.head.pos.off))
        })
    }

    fn caret(&self, cx: &mut TestAppContext) -> (usize, usize) {
        self.sel(cx).1
    }

    fn scroll(&self, cx: &mut TestAppContext) -> f32 {
        self.view.read_with(cx, |v, _| v.scroll())
    }

    fn caret_rect(&self, cx: &mut TestAppContext) -> Bounds<Pixels> {
        self.ime(cx, |ime, cx| {
            let s = ime.selected_text_range(cx).expect("a selection");
            let head = if s.reversed { s.range.start } else { s.range.end };
            ime.handler.bounds_for_range(head..head, ime.window, cx).expect("the caret's bounds")
        })
    }

    fn caret_line_at(&self, cx: &mut TestAppContext, mode: WritingMode) -> f32 {
        let c = self.caret_rect(cx).center();
        match mode {
            WritingMode::Horizontal => c.y.as_f32(),
            WritingMode::Vertical => c.x.as_f32(),
        }
    }

    fn page(&self, cx: &mut TestAppContext) -> PageBox {
        self.view.read_with(cx, |v, _| v.page_box()).expect("a painted page")
    }

    fn middle(&self, cx: &mut TestAppContext, mode: WritingMode) -> f32 {
        let c = self.page(cx).text.center();
        match mode {
            WritingMode::Horizontal => c.y.as_f32(),
            WritingMode::Vertical => c.x.as_f32(),
        }
    }

    fn quads(&self, cx: &mut TestAppContext) -> impl Iterator<Item = Quad> + use<> {
        self.with(cx, |w, cx| {
            frame(w, cx);
            quads(w)
        })
    }

    fn hairlines(&self, cx: &mut TestAppContext) -> usize {
        self.quads(cx).filter(|(b, _)| b.size.height <= px(1.5) && b.size.width > px(100.0)).count()
    }

    fn bands(&self, cx: &mut TestAppContext) -> Vec<(f32, f32, f32, f32)> {
        self.quads(cx)
            .filter_map(|(b, fill)| fill.map(|_| rect(b)))
            .filter(|&(_, _, w, h)| w.min(h) > 3.0 && w.max(h) > 100.0)
            .filter(|&(_, _, w, h)| w < SIZE.0 - 1.0 || h < SIZE.1 - 1.0)
            .collect()
    }
}

type Quad = (Bounds<Pixels>, Option<gpui_kit::Hsla>);

fn quads(w: &Window) -> impl Iterator<Item = Quad> + use<> {
    let scale = w.scale_factor();
    w.painted_quads().into_iter().map(move |q| (q.bounds.map(|p| px(p.0 / scale)), q.background.as_solid()))
}

fn rect(b: Bounds<Pixels>) -> (f32, f32, f32, f32) {
    (b.left().as_f32(), b.top().as_f32(), b.size.width.as_f32(), b.size.height.as_f32())
}

fn text_fills(w: &Window) -> impl Iterator<Item = Option<gpui_kit::Hsla>> + use<> {
    quads(w)
        .filter(|(b, _)| b.size.width > px(4.0) && b.size.width < px(SIZE.0) && b.size.height > px(4.0))
        .map(|(_, color)| color)
}

fn settings(cx: &mut TestAppContext, f: impl FnOnce(&mut AppSettings)) {
    cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(f));
}

fn both_modes(cx: &mut TestAppContext, set: impl Fn(&mut ModeAppearance)) {
    settings(cx, |s| {
        for mode in MODES {
            set(s.appearance_mut(mode));
        }
    });
}

fn text(cx: &mut TestAppContext, m: &Entity<DocModel>) -> String {
    m.read_with(cx, |m, _| m.doc().plain_text())
}

#[gpui::test]
fn typing_enter_and_backspace(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    ed.type_text(cx, "あいう");
    assert_eq!(text(cx, &m), "あいう");
    assert_eq!(ed.caret(cx), (0, 9));
    ed.press(cx, "enter");
    ed.type_text(cx, "え");
    assert_eq!(text(cx, &m), "あいう\nえ");
    assert_eq!(ed.caret(cx), (1, 3));
    ed.press(cx, "backspace backspace");
    assert_eq!(text(cx, &m), "あいう");
    assert_eq!(ed.caret(cx), (0, 9));
    ed.press(cx, "left delete");
    assert_eq!(text(cx, &m), "あい");
}

#[gpui::test]
fn undo_and_redo_restore_text_and_caret(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    ed.type_text(cx, "雨");
    ed.press(cx, "enter");
    ed.type_text(cx, "風");
    ed.press(cx, "ctrl-z");
    assert_eq!(text(cx, &m), "雨\n");
    assert_eq!(ed.caret(cx), (1, 0));
    ed.press(cx, "ctrl-z ctrl-z");
    assert_eq!(text(cx, &m), "");
    assert_eq!(ed.caret(cx), (0, 0));
    ed.press(cx, "ctrl-shift-z ctrl-shift-z ctrl-shift-z");
    assert_eq!(text(cx, &m), "雨\n風");
    assert_eq!(ed.caret(cx), (1, 3));
}

#[gpui::test]
fn leaving_a_restored_auto_indent_preserves_redo(cx: &mut TestAppContext) {
    setup(cx);
    check_restored_indent(cx, "ctrl-end", "ctrl-home");
}

#[gpui::test]
fn mac_shortcuts_preserve_redo_after_leaving_a_restored_auto_indent(cx: &mut TestAppContext) {
    setup_on(cx, OperatingSystem::Mac);
    check_restored_indent(cx, "cmd-down", "cmd-up");
}

fn check_restored_indent(cx: &mut TestAppContext, end: &str, start: &str) {
    let a = model(cx, "雨", AssistConfig::default());
    let ed = open(cx, std::slice::from_ref(&a), WritingMode::Horizontal);
    ed.press(cx, end);
    ed.press(cx, "enter");
    ed.type_text(cx, "風");
    for leave_by_blur in [true, false] {
        ed.press(cx, "secondary-z");
        assert_eq!(a.read_with(cx, |m, _| m.buffer().blank_on_save()), [1]);
        if leave_by_blur {
            ed.with(cx, |w, cx| w.blur(cx));
            ed.with(cx, |w, cx| ed.view.read(cx).focus_handle(cx).focus(w, cx));
        } else {
            ed.press(cx, start);
            assert_eq!(ed.caret(cx), (0, 0));
        }
        ed.press(cx, "secondary-shift-z");
        assert_eq!(text(cx, &a), "雨\n　風");
        assert_eq!(ed.caret(cx), (1, "　風".len()));
    }
}

#[gpui::test]
fn undo_takes_typing_a_group_at_a_time(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    ed.type_text(cx, "あいう");
    ed.press(cx, "ctrl-z");
    assert_eq!(text(cx, &m), "", "one step for the run of typing");
    ed.press(cx, "ctrl-shift-z");
    assert_eq!(text(cx, &m), "あいう");
    ed.press(cx, "left right");
    ed.type_text(cx, "えお");
    ed.press(cx, "ctrl-z");
    assert_eq!(text(cx, &m), "あいう", "the caret move ended the group");
    ed.ime(cx, |i, cx| {
        i.compose_text("かん", None, cx);
        i.commit_text("漢", cx);
        i.compose_text("じ", None, cx);
        i.commit_text("字", cx);
    });
    ed.press(cx, "ctrl-z");
    assert_eq!(text(cx, &m), "あいう漢");
    ed.press(cx, "ctrl-z");
    assert_eq!(text(cx, &m), "あいう");
}

#[gpui::test]
fn assists_on_commit_are_undone_on_their_own(cx: &mut TestAppContext) {
    setup(cx);
    let assists = AssistConfig { convert_notation: true, indent: true, ..plain_assists() };
    let m = model(cx, "", assists);
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Vertical);
    ed.ime(cx, |i, cx| {
        i.compose_text("るこく", None, cx);
        i.commit_text("｜鏤刻《るこく》", cx);
    });
    let written = |cx: &mut TestAppContext| m.read_with(cx, |m, _| notation::write_document(m.doc()));
    assert_eq!(written(cx), "\u{3000}｜鏤刻《るこく》\n");
    assert_eq!(ed.caret(cx), (0, "\u{3000}鏤刻".len()));
    ed.press(cx, "ctrl-z");
    assert_eq!(text(cx, &m), "｜鏤刻《るこく》");
    assert_eq!(ed.caret(cx), (0, "｜鏤刻《るこく》".len()));
    ed.press(cx, "ctrl-z");
    assert_eq!(text(cx, &m), "");
    ed.press(cx, "ctrl-shift-z ctrl-shift-z");
    assert_eq!(written(cx), "\u{3000}｜鏤刻《るこく》\n");
}

#[gpui::test]
fn manuscript_dash_survives_vertical_pixel_snapping(cx: &mut TestAppContext) {
    setup(cx);
    cx.update(|cx| {
        let config = cx.global::<EditorConfig>();
        let id = config.engine().fonts.chain(&FamilyId::default(), 400)[0];
        let face = config.engine().fonts.face(id);
        let glyph = face.glyph_for('―').unwrap();
        let mask = ruqoku_editor::config::rotated_glyph(cx, id, glyph).unwrap();
        for size in [10.0, 18.0, 20.0, 30.0] {
            let width = (mask.y_max - mask.y_min) * size / face.upem;
            let length = (mask.x_max - mask.x_min) * size / face.upem;
            for phase in [0.0_f32, 0.25, 0.5, 0.75] {
                let snapped = (phase + width).round() - phase.round();
                assert!(snapped > 0.0, "the dash disappeared at {size}px");
                assert!((length * snapped / width - length).abs() < 1.0, "the dash stretched at {size}px");
            }
        }
    });
}

#[gpui::test]
fn manuscript_assists_wait_for_commit_and_leave_paste_alone(cx: &mut TestAppContext) {
    setup(cx);
    for mode in MODES {
        let m = model(cx, "「", AssistConfig::default());
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.press(cx, "ctrl-end");
        ed.ime(cx, |i, cx| {
            i.compose_text("え！？本当...--", None, cx);
            assert!(i.marked_text_range(cx).is_some());
            assert_eq!(m.read(cx).doc().plain_text(), "「");
            i.commit_text("え！？本当...そう--」", cx);
            assert!(i.marked_text_range(cx).is_none());
        });
        assert_eq!(text(cx, &m), "「え！？　本当……そう――」");
        assert_eq!(ed.caret(cx), (0, text(cx, &m).len()));
        ed.press(cx, "ctrl-z");
        assert_eq!(text(cx, &m), "「え！？本当...そう--」");
        ed.press(cx, "ctrl-z");
        assert_eq!(text(cx, &m), "「");
        cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("え？次...--".into())));
        ed.press(cx, "ctrl-v ctrl-shift-v");
        assert_eq!(text(cx, &m), "「え？次...--え？次...--");
    }
}

#[gpui::test]
fn manuscript_next_warning_and_quick_fix_agree_in_both_modes(cx: &mut TestAppContext) {
    setup(cx);
    for mode in MODES {
        let m = model(cx, "「え？本当...。」\n雨― ", plain_assists());
        let ed = open(cx, std::slice::from_ref(&m), mode);
        for expected in [
            "「え？　本当...。」\n雨― ",
            "「え？　本当……。」\n雨― ",
            "「え？　本当……」\n雨― ",
            "「え？　本当……」\n　雨― ",
            "「え？　本当……」\n　雨―― ",
            "「え？　本当……」\n　雨――",
        ] {
            ed.view.update(cx, |v, cx| v.goto_next_warning(cx));
            ed.press(cx, "ctrl-.");
            assert_eq!(text(cx, &m), expected, "{mode:?}");
        }
        ed.press(cx, "ctrl-z");
        assert_eq!(text(cx, &m), "「え？　本当……」\n　雨―― ");
    }
}

#[gpui::test]
fn tidy_manuscript_preserves_notes_links_and_undo_in_one_step(cx: &mut TestAppContext) {
    use ruqoku_core::comments::{Kind, Target};
    use ruqoku_core::doc::Pos;
    setup(cx);
    let original = "雨...風？東京―  \n「次。」";
    let m = model(cx, original, plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Vertical);
    let at = |s: &str| {
        let a = original.find(s).unwrap();
        Pos::new(0, a)..Pos::new(0, a + s.len())
    };
    m.update(cx, |m, cx| {
        m.add_comment(at("風"), Kind::REVISION, "語句".into(), cx);
        let link = Kind::Link(Target::Document(ItemId::parse("place").unwrap()));
        m.add_comment(at("東京"), link, String::new(), cx);
    });
    let before = m.read_with(cx, |m, _| m.comments().to_vec());
    let tidy = |cx: &mut TestAppContext| {
        ed.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_editor::actions::TidyManuscript), cx));
    };
    tidy(cx);
    tidy(cx);
    let expected = "　雨……風？　東京――\n「次」";
    assert_eq!(text(cx, &m), expected);
    m.read_with(cx, |m, _| {
        for (i, word) in ["風", "東京"].iter().enumerate() {
            let c = &m.comments()[i];
            assert_eq!(c.id, before[i].id);
            assert_eq!(&expected[c.start.off..c.end.off], *word);
        }
    });
    ed.press(cx, "ctrl-z");
    assert_eq!(text(cx, &m), original);
    assert_eq!(m.read_with(cx, |m, _| m.comments().to_vec()), before);
    ed.press(cx, "ctrl-shift-z");
    assert_eq!(text(cx, &m), expected);
}

#[gpui::test]
fn tidy_manuscript_limits_continuous_edits_to_selected_unlocked_paragraphs(cx: &mut TestAppContext) {
    setup(cx);
    let a = titled(cx, "A", "前…\n一…");
    let b = titled(cx, "B", "二…");
    let c = titled(cx, "C", "三…\n後…");
    b.update(cx, |m, cx| m.set_lock(Some(ruqoku_core::buffer::TextLock::Manual), cx));
    let ed = open(cx, &[a.clone(), b.clone(), c.clone()], WritingMode::Horizontal);
    ed.select(cx, (2, 0, "三…".len()), (0, 1, 0));
    ed.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_editor::actions::TidyManuscript), cx));
    assert_eq!(text(cx, &a), "前…\n　一……");
    assert_eq!(text(cx, &b), "二…");
    assert_eq!(text(cx, &c), "　三……\n後…");
    assert_eq!(ed.dsel(cx), ((2, 0, "　三……".len()), (0, 1, 0)));
    ed.press(cx, "ctrl-z");
    assert_eq!(text(cx, &c), "三…\n後…");
    assert_eq!(text(cx, &a), "前…\n　一……");
    ed.press(cx, "ctrl-z");
    assert_eq!(text(cx, &a), "前…\n一…");
    ed.select(cx, (0, 0, 0), (0, 1, 0));
    ed.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_editor::actions::TidyManuscript), cx));
    assert_eq!(text(cx, &a), "　前……\n一…");
}

#[gpui::test]
fn line_moves_keep_the_position_in_both_modes(cx: &mut TestAppContext) {
    setup(cx);
    let keys = [(WritingMode::Horizontal, "right", "down", "up"), (WritingMode::Vertical, "down", "left", "right")];
    for (mode, forward, next, prev) in keys {
        let m = model(cx, &"あ".repeat(120), plain_assists());
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.press(cx, "end");
        let per_line = ed.caret(cx).1 / 3;
        assert!((2..120).contains(&per_line), "{mode:?}: the paragraph wraps after {per_line}");
        ed.press(cx, &format!("home {forward} {forward}"));
        assert_eq!(ed.caret(cx), (0, 6));
        ed.press(cx, next);
        assert_eq!(ed.caret(cx), (0, 3 * (per_line + 2)), "{mode:?}");
        ed.press(cx, next);
        assert_eq!(ed.caret(cx), (0, 3 * (2 * per_line + 2)), "{mode:?}");
        ed.press(cx, &format!("{prev} {prev}"));
        assert_eq!(ed.caret(cx), (0, 6), "{mode:?}");
        ed.press(cx, &vec![next; 120 / per_line + 1].join(" "));
        assert_eq!(ed.caret(cx), (0, 360), "{mode:?}");
    }
}

#[gpui::test]
fn indent_assist_on_typing(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "", AssistConfig::default());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Vertical);
    ed.ime(cx, |i, cx| i.commit_text("雨", cx));
    assert_eq!(text(cx, &m), "\u{3000}雨");
    ed.press(cx, "enter");
    ed.ime(cx, |i, cx| i.commit_text("「", cx));
    assert_eq!(text(cx, &m), "\u{3000}雨\n「」");
    assert_eq!(ed.caret(cx), (1, "「".len()));
}

#[gpui::test]
fn selection_movement_and_replacement(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "abc def\nghi", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    assert_eq!(ed.caret(cx), (0, 0));
    ed.press(cx, "right right shift-right shift-right");
    assert_eq!(ed.sel(cx), ((0, 2), (0, 4)));
    ed.type_text(cx, "X");
    assert_eq!(text(cx, &m), "abXdef\nghi");
    ed.press(cx, "down");
    assert_eq!(ed.caret(cx).0, 1);
    ed.press(cx, "ctrl-end");
    assert_eq!(ed.caret(cx), (1, 3));
    ed.press(cx, "ctrl-shift-home");
    assert_eq!(ed.sel(cx), ((1, 3), (0, 0)));
    ed.press(cx, "ctrl-a");
    assert_eq!(ed.sel(cx), ((0, 0), (1, 3)));
    ed.press(cx, "backspace");
    assert_eq!(text(cx, &m), "");
}

#[gpui::test]
fn composition_commit_and_cancel(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "前後", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Vertical);
    ed.press(cx, "down");
    ed.ime(cx, |i, cx| {
        i.compose_text("かんじ", Some(3..3), cx);
        assert_eq!(i.marked_text_range(cx), Some(1..4));
        let s = i.selected_text_range(cx).unwrap();
        assert_eq!(s.range, 4..4);
    });
    assert_eq!(text(cx, &m), "前後");
    ed.ime(cx, |i, cx| i.commit_text("漢字", cx));
    assert_eq!(text(cx, &m), "前漢字後");
    assert_eq!(ed.caret(cx), (0, "前漢字".len()));
    ed.ime(cx, |i, cx| {
        i.compose_text("か", None, cx);
        i.compose_text("", None, cx);
        assert_eq!(i.marked_text_range(cx), None);
    });
    assert_eq!(text(cx, &m), "前漢字後");
    assert_eq!(ed.caret(cx), (0, "前漢字".len()));
}

#[gpui::test]
fn composition_stays_in_its_window_across_scale_and_focus_changes(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "前後", plain_assists());
    let a = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    let b = open(cx, std::slice::from_ref(&m), WritingMode::Vertical);
    cx.simulate_window_scale_factor_change(a.window, 1.0);
    let activate = |ed: &Ed, cx: &mut TestAppContext| {
        ed.activate(cx);
        a.with(cx, frame);
        b.with(cx, frame);
    };
    activate(&a, cx);
    a.press(cx, "end");
    let caret = a.caret_rect(cx);
    activate(&b, cx);
    b.press(cx, "down");
    let panel = b.ime(cx, |i, cx| {
        i.compose_text("にほん", None, cx);
        i.panel_bounds(cx)
    });
    for scale in [1.0, 1.25, 2.0] {
        cx.simulate_window_scale_factor_change(b.window, scale);
        b.with(cx, frame);
        assert_eq!(b.with(cx, |w, _| w.scale_factor()), scale);
        assert_eq!(a.with(cx, |w, _| w.scale_factor()), 1.0);
        b.ime(cx, |i, cx| {
            assert_eq!(i.marked_text_range(cx), Some(1..4));
            let now = i.panel_bounds(cx);
            let moved = [now.origin - panel.origin, now.bottom_right() - panel.bottom_right()];
            assert!(
                moved.iter().all(|by| by.x.abs() < px(1.0) && by.y.abs() < px(1.0)),
                "the IME anchor uses logical pixels: {panel:?} -> {now:?} at {scale}"
            );
        });
        assert_eq!(a.ime(cx, |i, cx| i.marked_text_range(cx)), None);
        assert_eq!(a.caret_rect(cx), caret);
        assert_eq!(text(cx, &m), "前後");
    }
    b.ime(cx, |i, cx| i.commit_text("日本", cx));
    assert_eq!(text(cx, &m), "前日本後");

    // If the platform didn't cancel the preedit first, blur commits it once.
    b.ime(cx, |i, cx| i.compose_text("語", None, cx));
    activate(&a, cx);
    assert_eq!(b.ime(cx, |i, cx| i.marked_text_range(cx)), None);
    assert_eq!(text(cx, &m), "前日本語後");
    a.type_text(cx, "。");
    activate(&b, cx);
    assert_eq!(text(cx, &m), "前日本語後。");
    assert_eq!(b.caret(cx), (0, "前日本語".len()));
}

#[gpui::test]
fn composition_over_a_selection_spanning_paragraphs(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "ab\ncd\nef", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    ed.press(cx, "right shift-down");
    assert_eq!(ed.sel(cx), ((0, 1), (1, 1)));
    ed.ime(cx, |i, cx| {
        i.compose_text("X", None, cx);
        assert_eq!(i.marked_text_range(cx), Some(1..2));
    });
    assert_eq!(text(cx, &m), "ab\ncd\nef");
    ed.ime(cx, |i, cx| i.commit_text("Y", cx));
    assert_eq!(text(cx, &m), "aYd\nef");
    assert_eq!(ed.caret(cx), (0, 2));
}

#[gpui::test]
fn the_caret_after_inserted_marked_text_is_reported_after_it(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "前後", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    ed.press(cx, "right");
    let reported = ed.ime(cx, |i, cx| {
        i.compose_text("かな", Some(6..6), cx);
        let s = i.selected_text_range(cx).unwrap();
        assert_eq!(s.range, 3..3);
        i.handler.bounds_for_range(3..3, i.window, cx).unwrap()
    });
    ed.ime(cx, |i, cx| i.commit_text("かな", cx));
    assert_eq!(reported, ed.caret_rect(cx));
}

#[gpui::test]
fn the_input_method_panel_clears_vertical_marked_text(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "前後", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Vertical);
    ed.press(cx, "down");
    let words = ["に", "にほ", "にほん"];
    let mut panels: Vec<_> = words
        .iter()
        .map(|t| {
            ed.ime(cx, |i, cx| {
                i.compose_text(t, Some(t.len()..t.len()), cx);
                i.panel_bounds(cx)
            })
        })
        .collect();
    // The input method converting the first character as a clause of its own.
    panels.push(ed.ime(cx, |i, cx| {
        i.compose_text("二ほん", Some(0.."二".len()), cx);
        i.panel_bounds(cx)
    }));
    ed.ime(cx, |i, cx| i.commit_text("にほん", cx));
    // The caret's box at each place the marked text ran through.
    let mut boxes = vec![ed.caret_rect(cx)];
    for _ in words {
        ed.press(cx, "up");
        boxes.insert(0, ed.caret_rect(cx));
    }
    for (k, panel) in panels.iter().enumerate() {
        let after = boxes[(k + 1).min(words.len())];
        // Windows keeps only a point halfway down the left edge, which must lie past the text.
        let want = if cfg!(target_os = "windows") { after } else { boxes[0].union(&after) };
        assert_eq!(*panel, want, "panel {k}: the marked text and the caret after it, so the panel clears both");
    }
}

#[gpui::test]
fn an_input_method_can_own_activation_while_the_editor_still_has_preedit(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "前後", plain_assists());
    let ed = open(cx, &[m], WritingMode::Vertical);
    let next = |cx: &mut TestAppContext| ed.with(cx, |w, cx| {
        assert!(!w.is_window_active());
        frame(w, cx);
        w.simulate_next_frame(cx)
    });
    next(cx);
    ed.ime(cx, |i, cx| i.compose_text("に", None, cx));
    assert_eq!(next(cx), 1, "place the candidate panel even without window activation");
    assert_eq!(next(cx), 0, "no repeated placement");
    ed.ime(cx, |i, cx| i.compose_text("にほん", None, cx));
    assert_eq!(next(cx), 1, "follow the changing preedit");
    ed.ime(cx, |i, cx| i.commit_text("日本", cx));
    cx.simulate_window_scale_factor_change(ed.window, 2.0);
    assert_eq!(next(cx), 0, "stop placing the panel after commit in an inactive window");
}

#[gpui::test]
fn the_platform_hears_when_the_caret_or_composition_moves(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "前後", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Vertical);
    // Asking for the panel's place takes a next-frame callback; count those.
    ed.activate(cx);
    let next = |cx: &mut TestAppContext| {
        ed.with(cx, |w, cx| {
            frame(w, cx);
            w.simulate_next_frame(cx)
        })
    };
    next(cx);
    assert_eq!(next(cx), 0, "nothing moved");
    ed.ime(cx, |i, cx| i.compose_text("に", Some(3..3), cx));
    assert_eq!(next(cx), 1, "composing");
    assert_eq!(next(cx), 0, "nothing moved");
    cx.simulate_window_scale_factor_change(ed.window, 1.25);
    assert_eq!(next(cx), 1, "a scale change moved the panel in device pixels");
    assert_eq!(next(cx), 0, "nothing moved");
    ed.ime(cx, |i, cx| i.compose_text("にほ", Some(6..6), cx));
    assert_eq!(next(cx), 1, "the marked text grew");
    ed.ime(cx, |i, cx| i.commit_text("日本", cx));
    assert_eq!(next(cx), 1, "committed");
    ed.press(cx, "down");
    assert_eq!(next(cx), 1, "the caret moved");
    assert_eq!(next(cx), 0, "nothing moved");
    let other = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    other.activate(cx);
    next(cx);
    cx.simulate_window_scale_factor_change(ed.window, 2.0);
    assert_eq!(next(cx), 0, "an inactive window must not reposition the active window's panel");
}

#[gpui::test]
fn input_handler_reports_utf16_offsets(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "あ𠮷\nい", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    ed.press(cx, "ctrl-end");
    ed.ime(cx, |i, cx| {
        let s = i.selected_text_range(cx).unwrap();
        assert_eq!(s.range, 5..5);
    });
}

/// The input method's index of paragraph lengths is of the text one view last
/// asked about, which another program may have replaced since.
#[gpui::test]
fn typing_after_the_file_was_replaced_reaches_every_view(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "一\n二", plain_assists());
    let a = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    let b = open(cx, std::slice::from_ref(&m), WritingMode::Vertical);
    let caret16 = |cx: &mut TestAppContext, ed: &Ed| ed.ime(cx, |i, cx| i.selected_text_range(cx).unwrap().range);
    b.press(cx, "ctrl-end");
    assert_eq!(caret16(cx, &b), 3..3);

    let replace = |cx: &mut TestAppContext, text: &str| {
        m.update(cx, |m, cx| m.reload(notation::read_document(text), false, cx));
    };
    replace(cx, "一\n二\n三\n四\n五");
    a.press(cx, "ctrl-end");
    a.type_text(cx, "六");
    assert_eq!(text(cx, &m), "一\n二\n三\n四\n五六");
    b.press(cx, "ctrl-end");
    assert_eq!(caret16(cx, &b), 10..10);

    replace(cx, "一二三\n二\n三\n四\n五六");
    a.press(cx, "ctrl-end");
    a.type_text(cx, "七");
    b.press(cx, "ctrl-end");
    assert_eq!(caret16(cx, &b), 13..13);
}

#[gpui::test]
fn another_pane_editing_keeps_the_caret_on_its_text(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "一二三四五", plain_assists());
    let a = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    let b = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    b.press(cx, "ctrl-end left left");
    assert_eq!(b.caret(cx), (0, 9));
    a.press(cx, "ctrl-home");
    a.type_text(cx, "あい");
    assert_eq!(b.caret(cx), (0, 15));
    a.press(cx, "enter");
    assert_eq!(text(cx, &m), "あい\n一二三四五");
    assert_eq!(b.caret(cx), (1, 9));
    a.press(cx, "ctrl-end");
    a.type_text(cx, "六");
    assert_eq!(b.caret(cx), (1, 9));
    a.press(cx, "ctrl-z ctrl-z");
    assert_eq!(text(cx, &m), "あい一二三四五");
    assert_eq!(b.caret(cx), (0, 15));
    a.press(cx, "ctrl-home shift-end backspace");
    assert_eq!(text(cx, &m), "");
    assert_eq!(b.caret(cx), (0, 0));
}

#[gpui::test]
fn another_pane_editing_keeps_the_selection_on_its_text(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "一二三\n四五六", plain_assists());
    let a = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    let b = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    b.press(cx, "ctrl-end shift-left shift-left");
    assert_eq!(b.sel(cx), ((1, 9), (1, 3)));
    a.press(cx, "ctrl-home enter");
    a.type_text(cx, "序");
    assert_eq!(text(cx, &m), "\n序一二三\n四五六");
    assert_eq!(b.sel(cx), ((2, 9), (2, 3)));
    a.press(cx, "down home backspace");
    assert_eq!(text(cx, &m), "\n序一二三四五六");
    assert_eq!(b.sel(cx), ((1, 21), (1, 15)));
}

#[gpui::test]
fn another_pane_pasting_with_indentation_keeps_the_caret_on_its_text(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "abc", plain_assists());
    m.update(cx, |m, cx| m.set_config(DocConfig { indent_pasted: true, ..m.config().clone() }, cx));
    let a = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    let b = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    b.press(cx, "ctrl-end");
    assert_eq!(b.caret(cx), (0, 3));
    cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("\n\u{3000}「".to_string())));
    a.press(cx, "ctrl-home ctrl-v");
    assert_eq!(text(cx, &m), "\n「abc");
    assert_eq!(b.caret(cx), (1, 6));
}

#[gpui::test]
fn the_first_edit_is_told_from_its_moment(cx: &mut TestAppContext) {
    use ruqoku_editor::DocEvent;

    setup(cx);
    let m = model(cx, "雨", plain_assists());
    let heard: Rc<RefCell<Vec<String>>> = Rc::default();
    let h = heard.clone();
    cx.update(|cx| {
        cx.subscribe(&m, move |_, ev: &DocEvent, _| {
            if let DocEvent::FirstEdit(before) = ev {
                h.borrow_mut().push(before.plain_text());
            }
        })
        .detach()
    });
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    m.update(cx, |m, _| m.watch_first_edit(Some(ruqoku_editor::FirstEditWatch::After(i64::MAX))));
    ed.press(cx, "end");
    ed.type_text(cx, "が");
    assert!(heard.borrow().is_empty(), "its moment has not come");
    m.update(cx, |m, _| m.watch_first_edit(Some(ruqoku_editor::FirstEditWatch::Immediately)));
    ed.type_text(cx, "降");
    ed.type_text(cx, "る");
    assert_eq!(*heard.borrow(), ["雨が"]);
    assert_eq!(m.read_with(cx, |m, _| m.watching_first_edit()), None);
}

#[gpui::test]
fn edits_are_announced_with_what_changed(cx: &mut TestAppContext) {
    use ruqoku_core::buffer::Cause;
    use ruqoku_core::history::StepKind;
    use ruqoku_editor::DocEvent;

    setup(cx);
    let m = model(cx, "", plain_assists());
    let heard: Rc<RefCell<Vec<Cause>>> = Rc::default();
    let h = heard.clone();
    cx.update(|cx| {
        cx.subscribe(&m, move |_, ev: &DocEvent, _| {
            if let DocEvent::Edited(d) = ev {
                h.borrow_mut().extend(d.applied.iter().map(|a| a.cause));
            }
        })
        .detach()
    });
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    ed.press(cx, "backspace delete");
    assert!(heard.borrow().is_empty());
    ed.type_text(cx, "雨");
    ed.press(cx, "ctrl-z");
    let kinds: Vec<_> = heard
        .borrow()
        .iter()
        .map(|c| match *c {
            Cause::Edit { kind, .. } => ("edit", kind),
            Cause::Undo { kind, .. } => ("undo", kind),
            Cause::Redo { kind, .. } => ("redo", kind),
            Cause::Reset => ("reset", StepKind::Command),
        })
        .collect();
    assert_eq!(kinds, [("edit", StepKind::Typing), ("undo", StepKind::Typing)]);
}

#[gpui::test]
fn long_documents_scroll_to_the_caret(cx: &mut TestAppContext) {
    setup(cx);
    let body: Vec<String> = (0..400).map(|i| format!("{i}行目の段落。")).collect();
    let m = model(cx, &body.join("\n"), plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    assert_eq!(ed.scroll(cx), 0.0);
    ed.press(cx, "ctrl-end");
    ed.with(cx, frame);
    assert_eq!(ed.caret(cx).0, 399);
    let far = ed.scroll(cx);
    assert!(far > 1000.0, "scrolled to the end: {far}");
    ed.press(cx, "pageup");
    assert!(ed.caret(cx).0 < 399);
    assert!(ed.scroll(cx) < far);
    ed.press(cx, "ctrl-home");
    ed.with(cx, frame);
    assert_eq!(ed.caret(cx), (0, 0));
    assert_eq!(ed.scroll(cx), 0.0);
}

#[gpui::test]
fn clicking_places_the_caret(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "あいうえお\nかきくけこ", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    ed.press(cx, "ctrl-end");
    ed.click(cx, gpui_kit::point(px(400.0), px(580.0)));
    assert_eq!(ed.caret(cx).0, 1);
    ed.click(cx, gpui_kit::point(px(5.0), px(5.0)));
    assert_eq!(ed.caret(cx), (0, 0));
}

#[gpui::test]
fn copy_and_paste_keep_notation(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "｜漢字《かんじ》の\n二段落目", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    ed.press(cx, "ctrl-a ctrl-c ctrl-end");
    ed.press(cx, "enter ctrl-v");
    let written = m.read_with(cx, |m, _| notation::write_document(m.doc()));
    assert_eq!(written, "｜漢字《かんじ》の\n二段落目\n｜漢字《かんじ》の\n二段落目\n");
    assert_eq!(ed.caret(cx), (3, "二段落目".len()));
    ed.press(cx, "ctrl-z");
    assert_eq!(text(cx, &m), "漢字の\n二段落目\n");
}

#[gpui::test]
fn the_title_sits_above_the_text(cx: &mut TestAppContext) {
    setup(cx);
    let m = doc_model(cx, "doc", "題名", "本文", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    ed.press(cx, "ctrl-end");
    ed.click(cx, gpui_kit::point(px(400.0), px(30.0)));
    assert_eq!(ed.caret(cx), (0, 0));
    ed.type_text(cx, "x");
    assert_eq!(text(cx, &m), "x本文");
}

#[gpui::test]
fn wheel_scrolls_without_moving_the_caret(cx: &mut TestAppContext) {
    setup(cx);
    let body: Vec<String> = (0..200).map(|i| format!("{i}")).collect();
    let m = model(cx, &body.join("\n"), plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Vertical);
    ed.wheel(cx, 500.0);
    assert!(ed.scroll(cx) > 400.0, "scrolled: {}", ed.scroll(cx));
    assert_eq!(ed.caret(cx), (0, 0));
}

impl Ed {
    fn wheel(&self, cx: &mut TestAppContext, forward: f32) {
        self.with(cx, |w, cx| {
            let ev = gpui_kit::ScrollEvent {
                position: gpui_kit::point(px(SIZE.0 / 4.0), px(SIZE.1 / 4.0)),
                delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.0), px(-forward))),
                ..Default::default()
            };
            w.dispatch_event(ev.to_platform_input(), cx);
            frame(w, cx);
        });
    }

    fn scroll_pos(&self, cx: &mut TestAppContext) -> ScrollPos {
        self.view.read_with(cx, |v, _| v.scroll_pos())
    }
}

#[gpui::test]
fn a_scroll_position_survives_rewrapping(cx: &mut TestAppContext) {
    setup(cx);
    let body: Vec<String> = (0..200).map(|i| format!("{i:03}{}", "あ".repeat(60))).collect();
    let m = model(cx, &body.join("\n"), plain_assists());
    let at = ScrollPos { src: 0, para: 120, into: 0.5 };
    for mode in MODES {
        let (wide, narrow) = (open(cx, std::slice::from_ref(&m), mode), open(cx, std::slice::from_ref(&m), mode));
        cx.simulate_window_resize(narrow.window, size(px(SIZE.0 / 2.0), px(SIZE.1 / 2.0)));
        let mut offsets = Vec::new();
        for (ed, (width, height)) in [(&wide, SIZE), (&narrow, (SIZE.0 / 2.0, SIZE.1 / 2.0))] {
            ed.view.update(cx, |v, cx| v.scroll_to(at, cx));
            ed.with(cx, frame);
            ed.with(cx, frame);
            let now = ed.scroll_pos(cx);
            assert!(now.para == at.para && (now.into - at.into).abs() < 0.01, "{mode:?} at {width}: {now:?}");
            offsets.push(ed.scroll(cx));
            let leading_edge = match mode {
                WritingMode::Horizontal => gpui_kit::point(px(width / 2.0), px(22.0)),
                WritingMode::Vertical => gpui_kit::point(px(width - 22.0), px(height / 2.0)),
            };
            ed.click(cx, leading_edge);
            assert_eq!(ed.caret(cx).0, at.para, "{mode:?} at {width}: the paragraph at the leading edge");
        }
        assert!(offsets[1] > offsets[0] * 1.2, "{mode:?}: the narrow view wraps into more lines: {offsets:?}");
    }
}

#[gpui::test]
fn only_the_writers_scrolling_is_announced(cx: &mut TestAppContext) {
    setup(cx);
    let body: Vec<String> = (0..300).map(|i| format!("{i}行目の段落。")).collect();
    let m = model(cx, &body.join("\n"), plain_assists());
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let scrolled = Rc::new(std::cell::Cell::new(0));
        let seen = scrolled.clone();
        let _sub = cx.update(|cx| {
            cx.subscribe(&ed.view, move |_, ev: &EditorEvent, _| {
                if matches!(ev, EditorEvent::Scrolled) {
                    seen.set(seen.get() + 1);
                }
            })
        });
        let heard = |cx: &mut TestAppContext| {
            cx.run_until_parked();
            scrolled.replace(0)
        };
        ed.wheel(cx, -200.0);
        assert_eq!(heard(cx), 0, "{mode:?}: at the start the wheel back moves nothing");
        ed.wheel(cx, 500.0);
        assert_eq!(heard(cx), 1, "{mode:?}: the wheel");
        ed.view.update(cx, |v, cx| v.scroll_to(ScrollPos { src: 0, para: 200, into: 0.0 }, cx));
        ed.with(cx, frame);
        ed.view.update(cx, |v, cx| v.jump_to(DocPos::new(0, ruqoku_core::doc::Pos::new(50, 0)), cx));
        ed.with(cx, frame);
        assert!(ed.scroll_pos(cx).para.abs_diff(50) < 30, "{mode:?}: the jump brought the caret into view");
        assert_eq!(heard(cx), 0, "{mode:?}: moves made from outside");
        ed.press(cx, "ctrl-end");
        assert!(heard(cx) > 0, "{mode:?}: the caret taken out of view");
        ed.press(cx, "pageup");
        assert!(heard(cx) > 0, "{mode:?}: the page keys");
    }
}

#[gpui::test]
fn typewriter_scrolling_keeps_the_line_in_the_middle(cx: &mut TestAppContext) {
    setup(cx);
    settings(cx, |s| s.typewriter_scrolling = true);
    let body: Vec<String> = (0..200).map(|i| format!("{i}行目")).collect();
    let m = model(cx, &body.join("\n"), plain_assists());
    for (mode, next_line) in [(WritingMode::Horizontal, "down"), (WritingMode::Vertical, "left")] {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.press(cx, "ctrl-home");
        let (centre, near) = (ed.middle(cx, mode), ed.page(cx).pitch / 2.0 + 0.5);
        let at = ed.caret_line_at(cx, mode);
        assert!((at - centre).abs() <= near, "{mode:?}: the first line is at {at}, not {centre}");
        assert!(ed.scroll(cx) < 0.0, "{mode:?}: the view starts before the text");
        for keys in [next_line, "pagedown", "ctrl-end", "enter", "x", "pageup"] {
            if keys == "x" {
                ed.type_text(cx, keys);
            } else {
                ed.press(cx, keys);
            }
            let now = ed.caret_line_at(cx, mode);
            assert!((now - at).abs() < 0.5, "{mode:?}: after {keys}, the caret's line is at {now}, not {at}");
        }
    }
    settings(cx, |s| s.typewriter_scrolling = false);
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    ed.press(cx, "ctrl-end ctrl-home");
    assert_eq!(ed.scroll(cx), 0.0);
}

#[gpui::test]
fn typewriter_scrolling_waits_for_typing_after_a_click(cx: &mut TestAppContext) {
    setup(cx);
    settings(cx, |s| s.typewriter_scrolling = true);
    let body: Vec<String> = (0..200).map(|i| format!("{i}行目")).collect();
    let m = model(cx, &body.join("\n"), plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    ed.press(cx, "ctrl-home");
    ed.click(cx, gpui_kit::point(px(400.0), px(450.0)));
    assert!(ed.caret(cx).0 > 3, "the click went below the first line: {:?}", ed.caret(cx));
    let at = ed.caret_line_at(cx, WritingMode::Horizontal);
    assert!((at - 450.0).abs() < 32.0, "the clicked line stayed under the pointer: {at}");
    ed.type_text(cx, "x");
    let at = ed.caret_line_at(cx, WritingMode::Horizontal);
    assert!((at - SIZE.1 / 2.0).abs() <= 20.5, "typing brings the line to the centre: {at}");
}

#[gpui::test]
fn the_current_line_is_highlighted(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "一行目\n二行目\n三行目", plain_assists());
    for (mode, next_line, select) in
        [(WritingMode::Horizontal, "down", "shift-left"), (WritingMode::Vertical, "left", "shift-up")]
    {
        settings(cx, |s| s.highlight_current_line = false);
        let ed = open(cx, std::slice::from_ref(&m), mode);
        assert!(ed.bands(cx).is_empty(), "{mode:?}: off by default");
        settings(cx, |s| s.highlight_current_line = true);
        let first = band_at_caret(&ed, cx, mode);
        ed.press(cx, next_line);
        let second = band_at_caret(&ed, cx, mode);
        assert_ne!(first, second, "{mode:?}: the band follows the caret");
        ed.press(cx, select);
        assert!(ed.bands(cx).is_empty(), "{mode:?}: no band under a selection");
    }
}

fn band_at_caret(ed: &Ed, cx: &mut TestAppContext, mode: WritingMode) -> (f32, f32, f32, f32) {
    let bands = ed.bands(cx);
    assert_eq!(bands.len(), 1, "{mode:?}: {bands:?}");
    let (x, y, w, h) = bands[0];
    let c = ed.caret_rect(cx);
    let (l, t, r, b) = (c.left().as_f32(), c.top().as_f32(), c.right().as_f32(), c.bottom().as_f32());
    assert!(
        x <= l + 0.5 && y <= t + 0.5 && x + w >= r - 0.5 && y + h >= b - 0.5,
        "{mode:?}: the band {:?} does not hold the caret {c:?}",
        bands[0]
    );
    let along = match mode {
        WritingMode::Horizontal => w,
        WritingMode::Vertical => h,
    };
    assert!(along > 300.0, "{mode:?}: the band runs along the line, not {along}px of it");
    bands[0]
}

fn titled(cx: &mut TestAppContext, title: &str, text: &str) -> Entity<DocModel> {
    doc_model(cx, title, title, text, plain_assists())
}

impl Ed {
    fn select(&self, cx: &mut TestAppContext, a: (usize, usize, usize), h: (usize, usize, usize)) {
        let p = |(s, para, off): (usize, usize, usize)| DocPos::new(s, ruqoku_core::doc::Pos::new(para, off));
        self.view.update(cx, |v, cx| v.set_selection(ViewSelection::new(p(a), p(h)), cx));
        self.with(cx, frame);
    }
}

#[gpui::test]
fn movement_crosses_document_boundaries(cx: &mut TestAppContext) {
    setup(cx);
    let a = titled(cx, "A", "一二\n三");
    let b = titled(cx, "B", "四五");
    let ed = open(cx, &[a.clone(), b.clone()], WritingMode::Horizontal);
    assert_eq!(ed.dsel(cx).1, (0, 0, 0));
    ed.press(cx, "ctrl-end");
    assert_eq!(ed.dsel(cx).1, (1, 0, 6));
    ed.press(cx, "home left");
    assert_eq!(ed.dsel(cx).1, (0, 1, 3));
    ed.press(cx, "right");
    assert_eq!(ed.dsel(cx).1, (1, 0, 0));
    ed.press(cx, "up up");
    assert_eq!(ed.dsel(cx).1.0, 0);
    ed.press(cx, "ctrl-down ctrl-down");
    assert_eq!(ed.dsel(cx).1, (1, 0, 0));
}

#[gpui::test]
fn edits_go_to_the_document_holding_the_caret(cx: &mut TestAppContext) {
    setup(cx);
    let a = titled(cx, "A", "一");
    let b = titled(cx, "B", "二");
    let ed = open(cx, &[a.clone(), b.clone()], WritingMode::Vertical);
    ed.press(cx, "ctrl-end");
    ed.type_text(cx, "x");
    ed.press(cx, "enter");
    ed.ime(cx, |i, cx| i.commit_text("三", cx));
    assert_eq!(text(cx, &a), "一");
    assert_eq!(text(cx, &b), "二x\n三");
    assert_eq!(ed.dsel(cx).1, (1, 1, 3));
    ed.view.read_with(cx, |v, cx| assert_eq!(v.caret_source().read(cx).item().as_str(), "B"));
}

#[gpui::test]
fn boundaries_survive_backspace_and_delete(cx: &mut TestAppContext) {
    setup(cx);
    let a = titled(cx, "A", "一");
    let b = titled(cx, "B", "二");
    let ed = open(cx, &[a.clone(), b.clone()], WritingMode::Horizontal);
    ed.select(cx, (1, 0, 0), (1, 0, 0));
    ed.press(cx, "backspace");
    ed.select(cx, (0, 0, 3), (0, 0, 3));
    ed.press(cx, "delete ctrl-delete");
    assert_eq!((text(cx, &a), text(cx, &b)), ("一".into(), "二".into()));
}

#[gpui::test]
fn a_selection_across_documents_is_replaced_without_joining(cx: &mut TestAppContext) {
    setup(cx);
    let a = titled(cx, "A", "abc\ndef");
    let b = titled(cx, "B", "ghi\njkl");
    let c = titled(cx, "C", "mno");
    let ed = open(cx, &[a.clone(), b.clone(), c.clone()], WritingMode::Horizontal);
    ed.select(cx, (0, 0, 1), (2, 0, 2));
    ed.press(cx, "ctrl-c");
    let copied = cx.read_from_clipboard().and_then(|i| i.text());
    assert_eq!(copied.as_deref(), Some("bc\ndef\n\nghi\njkl\n\nmn"));
    ed.type_text(cx, "X");
    assert_eq!(text(cx, &a), "aX");
    assert_eq!(text(cx, &b), "");
    assert_eq!(text(cx, &c), "o");
    assert_eq!(ed.dsel(cx), ((0, 0, 2), (0, 0, 2)));
}

#[gpui::test]
fn undo_follows_the_order_of_edits_across_documents(cx: &mut TestAppContext) {
    setup(cx);
    let a = titled(cx, "A", "");
    let b = titled(cx, "B", "");
    let ed = open(cx, &[a.clone(), b.clone()], WritingMode::Horizontal);
    ed.type_text(cx, "1");
    ed.press(cx, "ctrl-end");
    ed.type_text(cx, "2");
    ed.press(cx, "ctrl-home");
    ed.type_text(cx, "3");
    ed.press(cx, "ctrl-z");
    assert_eq!((text(cx, &a), text(cx, &b)), ("1".into(), "2".into()));
    ed.press(cx, "ctrl-z");
    assert_eq!((text(cx, &a), text(cx, &b)), ("1".into(), "".into()));
    assert_eq!(ed.dsel(cx).1, (1, 0, 0));
    ed.press(cx, "ctrl-shift-z");
    assert_eq!((text(cx, &a), text(cx, &b)), ("1".into(), "2".into()));
    ed.press(cx, "ctrl-shift-z");
    assert_eq!(text(cx, &a), "31");
}

#[gpui::test]
fn a_caret_move_past_an_auto_indent_keeps_continuous_redo(cx: &mut TestAppContext) {
    setup(cx);
    let a = doc_model(cx, "a", "A", "雨", AssistConfig::default());
    let b = titled(cx, "B", "風");
    let ed = open(cx, &[a.clone(), b.clone()], WritingMode::Horizontal);
    ed.press(cx, "end enter");
    ed.type_text(cx, "雪");
    ed.press(cx, "ctrl-end");
    ed.type_text(cx, "。");
    ed.press(cx, "ctrl-z ctrl-z ctrl-end ctrl-shift-z ctrl-shift-z");
    assert_eq!(text(cx, &a), "雨\n　雪");
    assert_eq!(text(cx, &b), "風。");
}

#[gpui::test]
fn passing_an_indent_in_one_document_keeps_a_newer_redo_in_another(cx: &mut TestAppContext) {
    setup(cx);
    let a = doc_model(cx, "a", "A", "雨", AssistConfig::default());
    let b = titled(cx, "B", "風");
    let ed = open(cx, &[a.clone(), b.clone()], WritingMode::Horizontal);
    ed.press(cx, "end enter");
    ed.type_text(cx, "雪");
    ed.press(cx, "ctrl-z ctrl-end");
    ed.type_text(cx, "。");
    ed.press(cx, "ctrl-z home left");
    assert_eq!(ed.dsel(cx).1, (0, 1, "　".len()));
    ed.press(cx, "right ctrl-shift-z");
    assert_eq!(text(cx, &b), "風。");
    assert_eq!(a.read_with(cx, |m, _| m.buffer().blank_on_save()), [1]);
}

#[gpui::test]
fn a_background_continuous_view_does_not_link_independent_edits(cx: &mut TestAppContext) {
    setup(cx);
    let a = titled(cx, "A", "a");
    let b = titled(cx, "B", "b");
    let _continuous = open(cx, &[a.clone(), b.clone()], WritingMode::Horizontal);
    let first = open(cx, std::slice::from_ref(&a), WritingMode::Horizontal);
    let second = open(cx, std::slice::from_ref(&b), WritingMode::Horizontal);
    first.type_text(cx, "1");
    first.press(cx, "ctrl-z");
    second.type_text(cx, "2");
    first.press(cx, "ctrl-shift-z");
    assert_eq!((text(cx, &a), text(cx, &b)), ("1a".into(), "2b".into()));
}

fn grouped_replacement(cx: &mut TestAppContext) -> (Ed, [Entity<DocModel>; 2]) {
    use ruqoku_core::search::{Matcher, Query};
    use ruqoku_editor::FindQuery;

    let a = titled(cx, "A", "雨");
    let b = titled(cx, "B", "雨");
    let both = open(cx, &[a.clone(), b.clone()], WritingMode::Horizontal);
    both.view.update(cx, |v, cx| {
        let matcher = Matcher::new(&Query::new("雨")).unwrap();
        v.set_find(Some(FindQuery { matcher, within: None }), cx);
        assert_eq!(v.replace_all("雪", cx), 2);
    });
    (both, [a, b])
}

#[gpui::test]
fn single_document_redo_reaches_typing_after_a_grouped_replacement(cx: &mut TestAppContext) {
    setup(cx);
    let (both, [a, b]) = grouped_replacement(cx);
    let single = open(cx, std::slice::from_ref(&a), WritingMode::Horizontal);
    single.press(cx, "end");
    single.type_text(cx, "。");
    single.press(cx, "ctrl-z ctrl-z");
    assert_eq!((text(cx, &a), text(cx, &b)), ("雨".into(), "雪".into()));
    single.press(cx, "ctrl-shift-z");
    assert_eq!(text(cx, &a), "雪");
    single.press(cx, "ctrl-shift-z");
    assert_eq!((text(cx, &a), text(cx, &b)), ("雪。".into(), "雪".into()));

    both.activate(cx);
    both.press(cx, "ctrl-z ctrl-z");
    assert_eq!((text(cx, &a), text(cx, &b)), ("雨".into(), "雨".into()));
    both.press(cx, "ctrl-shift-z");
    assert_eq!((text(cx, &a), text(cx, &b)), ("雪".into(), "雪".into()));
}

#[gpui::test]
fn returning_to_continuous_can_redo_either_document_of_a_group(cx: &mut TestAppContext) {
    setup(cx);
    for i in [0, 1] {
        let (both, docs) = grouped_replacement(cx);
        let single = open(cx, std::slice::from_ref(&docs[i]), WritingMode::Horizontal);
        single.press(cx, "end");
        single.type_text(cx, "。");
        single.press(cx, "ctrl-z ctrl-z");
        assert_eq!(text(cx, &docs[i]), "雨");
        assert_eq!(text(cx, &docs[1 - i]), "雪");

        both.activate(cx);
        both.press(cx, "ctrl-shift-z");
        assert_eq!(text(cx, &docs[i]), "雪", "redo in document {i}");
        both.press(cx, "ctrl-shift-z");
        assert_eq!(text(cx, &docs[i]), "雪。");
        assert_eq!(text(cx, &docs[1 - i]), "雪");
        both.press(cx, "ctrl-z ctrl-z");
        assert_eq!(docs.each_ref().map(|doc| text(cx, doc)), ["雨", "雨"]);
    }
}

#[gpui::test]
fn a_newer_edit_in_the_other_document_still_blocks_continuous_redo(cx: &mut TestAppContext) {
    setup(cx);
    let (both, [a, b]) = grouped_replacement(cx);
    let first = open(cx, std::slice::from_ref(&a), WritingMode::Horizontal);
    first.press(cx, "ctrl-z");
    let second = open(cx, std::slice::from_ref(&b), WritingMode::Horizontal);
    second.press(cx, "end");
    second.type_text(cx, "。");
    both.activate(cx);
    both.press(cx, "ctrl-shift-z");
    assert_eq!((text(cx, &a), text(cx, &b)), ("雨".into(), "雪。".into()));
}

#[gpui::test]
fn redo_does_not_replay_the_surviving_half_of_a_diverged_group(cx: &mut TestAppContext) {
    setup(cx);
    let a = titled(cx, "A", "a");
    let b = titled(cx, "B", "b");
    let both = open(cx, &[a.clone(), b.clone()], WritingMode::Horizontal);
    both.select(cx, (0, 0, 0), (1, 0, 1));
    both.press(cx, "delete ctrl-z");
    let single = open(cx, std::slice::from_ref(&b), WritingMode::Horizontal);
    single.type_text(cx, "!");
    single.press(cx, "ctrl-z");
    both.activate(cx);
    both.press(cx, "ctrl-shift-z");
    assert_eq!((text(cx, &a), text(cx, &b)), ("a".into(), "b".into()));
}

#[gpui::test]
fn a_new_edit_retires_continuous_redo_in_every_document(cx: &mut TestAppContext) {
    setup(cx);
    let a = titled(cx, "A", "abc");
    let b = titled(cx, "B", "def");
    let ed = open(cx, &[a.clone(), b.clone()], WritingMode::Horizontal);
    for end in [(0, 0, 3), (1, 0, 3)] {
        ed.select(cx, (0, 0, 0), end);
        ed.press(cx, "delete ctrl-z ctrl-end");
        assert_eq!((text(cx, &a), text(cx, &b)), ("abc".into(), "def".into()));
        ed.type_text(cx, "!");
        ed.press(cx, "ctrl-shift-z");
        assert_eq!((text(cx, &a), text(cx, &b)), ("abc".into(), "def!".into()));
        ed.press(cx, "ctrl-z");
        assert_eq!((text(cx, &a), text(cx, &b)), ("abc".into(), "def".into()));
    }
}

#[gpui::test]
fn mixed_locked_selections_are_not_partially_replaced(cx: &mut TestAppContext) {
    setup(cx);
    let a = titled(cx, "A", "abc");
    let b = titled(cx, "B", "def");
    let c = titled(cx, "C", "ghi");
    b.update(cx, |m, cx| m.set_lock(Some(ruqoku_core::buffer::TextLock::Manual), cx));
    let ed = open(cx, &[a.clone(), b.clone(), c.clone()], WritingMode::Horizontal);
    let (hints, _sub) = ed.events(cx, |ev| match ev {
        EditorEvent::Hint(message) => Some(message.clone()),
        _ => None,
    });
    ed.select(cx, (0, 0, 1), (2, 0, 2));
    ed.press(cx, "delete");
    ed.type_text(cx, "X");
    assert!(hints.borrow().iter().any(|msg| msg.contains('B')), "name the locked middle document");
    assert_eq!(ed.dsel(cx), ((0, 0, 1), (2, 0, 2)));
    ed.select(cx, (1, 0, 2), (1, 0, 2));
    ed.press(cx, "ctrl-backspace ctrl-delete");
    assert_eq!(ed.dsel(cx), ((1, 0, 2), (1, 0, 2)));
    ed.select(cx, (1, 0, 1), (2, 0, 2));
    ed.ime(cx, |i, cx| i.commit_text("書", cx));
    assert_eq!((text(cx, &a), text(cx, &b), text(cx, &c)), ("abc".into(), "def".into(), "ghi".into()));
}

#[gpui::test]
fn a_selection_cannot_grow_over_a_new_neighbour(cx: &mut TestAppContext) {
    setup(cx);
    let a = titled(cx, "A", "abc");
    let b = titled(cx, "B", "def");
    let c = titled(cx, "C", "ghi");
    let ed = open(cx, &[a.clone(), b.clone()], WritingMode::Horizontal);
    ed.select(cx, (0, 0, 1), (1, 0, 2));
    ed.view.update(cx, |v, cx| v.set_sources(vec![a, c.clone(), b], cx));
    assert_eq!(ed.dsel(cx), ((2, 0, 2), (2, 0, 2)));
    ed.type_text(cx, "X");
    assert_eq!(text(cx, &c), "ghi");
}

#[gpui::test]
fn find_inks_the_matching_layer_on_both_kinds_of_paper(cx: &mut TestAppContext) {
    use ruqoku_core::search::{Matcher, Query};
    use ruqoku_editor::FindQuery;
    use ruqoku_editor::colors::{find_colors, hsla};

    setup(cx);
    let doc = model(cx, "海｜空《海》", plain_assists());
    let mut query = Query::new("海");
    query.opts.include_ruby = true;
    for mode in [WritingMode::Horizontal, WritingMode::Vertical] {
        let ed = open(cx, std::slice::from_ref(&doc), mode);
        ed.activate(cx);
        for dark in [false, true] {
            cx.update(|cx| cx.global_mut::<EditorConfig>().set_dark(dark));
            let colors = cx.update(|cx| *cx.global::<EditorConfig>().colors());
            let matcher = Matcher::new(&query).unwrap();
            ed.view.update(cx, |v, cx| v.set_find(Some(FindQuery { matcher, within: None }), cx));
            for current in [0, 1] {
                ed.view.update(cx, |v, cx| v.select_match(current, cx));
                let ink = glyph_ink(cx, &ed);
                assert_eq!(ink.len(), 3);
                assert_eq!(ink[0].1, find_colors(&colors, current == 0).ink);
                let base = if current == 1 { colors.pick_ink } else { colors.ink };
                assert_eq!(ink[1].1, hsla(base), "a ruby hit selects its base and no more");
                assert_eq!(ink[2].1, find_colors(&colors, current == 1).ink);
            }
        }
    }
}

#[gpui::test]
fn find_inks_the_whole_vertical_number_and_paints_the_current_hit_last(cx: &mut TestAppContext) {
    use ruqoku_core::search::{Matcher, Query};
    use ruqoku_editor::FindQuery;
    use ruqoku_editor::colors::find_colors;

    setup(cx);
    let colors = cx.update(|cx| *cx.global::<EditorConfig>().colors());
    let active = find_colors(&colors, true);
    for (digits, needle) in [("12", "1"), ("12", "2"), ("11", "1")] {
        let doc = model(cx, digits, plain_assists());
        let ed = open(cx, &[doc], WritingMode::Vertical);
        let matcher = Matcher::new(&Query::new(needle)).unwrap();
        ed.view.update(cx, |v, cx| {
            v.set_find(Some(FindQuery { matcher, within: None }), cx);
            v.select_match(0, cx);
        });
        let ink = glyph_ink(cx, &ed);
        assert_eq!(ink.len(), 2);
        assert!(ink.iter().all(|(_, color)| *color == active.ink), "{needle} in {digits}");
        let fills = ed.with(cx, |w, _| text_fills(w).flatten().collect::<Vec<_>>());
        let mut expected = Vec::new();
        if digits == "11" {
            expected.push(find_colors(&colors, false).fill);
        }
        expected.push(active.fill);
        assert_eq!(fills, expected, "no selection tint over {needle} in {digits}");
    }
}

#[gpui::test]
fn replace_all_history_keeps_an_untouched_indent_provisional_as_it_moves(cx: &mut TestAppContext) {
    use ruqoku_core::search::{Matcher, Query};
    use ruqoku_editor::FindQuery;

    setup(cx);
    let doc = model(cx, "雨", AssistConfig::default());
    let ed = open(cx, std::slice::from_ref(&doc), WritingMode::Horizontal);
    ed.press(cx, "ctrl-end enter");
    ed.type_text(cx, "雪");
    ed.press(cx, "ctrl-z");
    ed.view.update(cx, |v, cx| {
        let matcher = Matcher::new(&Query::new("雨")).unwrap();
        v.set_find(Some(FindQuery { matcher, within: None }), cx);
        assert_eq!(v.replace_all(r"雨\n風", cx), 1);
    });
    let saved = |cx: &mut TestAppContext| doc.read_with(cx, |m, _| m.buffer().document_for_save().plain_text());
    assert_eq!(saved(cx), "雨\n風\n");
    ed.press(cx, "ctrl-z");
    assert_eq!(saved(cx), "雨\n");
    ed.press(cx, "ctrl-shift-z");
    assert_eq!(saved(cx), "雨\n風\n");
    assert_eq!(ed.caret(cx), (2, "　".len()));
    ed.type_text(cx, "雪");
    assert_eq!(saved(cx), "雨\n風\n　雪");
    ed.press(cx, "ctrl-z");
    assert_eq!(saved(cx), "雨\n風\n");
}

#[gpui::test]
fn replace_all_joins_drop_only_an_automatic_indent(cx: &mut TestAppContext) {
    use ruqoku_core::search::{Matcher, Query};
    use ruqoku_editor::FindQuery;

    setup(cx);
    let doc = model(cx, "雨\n　", AssistConfig::default());
    let ed = open(cx, std::slice::from_ref(&doc), WritingMode::Horizontal);
    ed.press(cx, "ctrl-end enter");
    ed.type_text(cx, "雪");
    ed.press(cx, "ctrl-z");
    assert_eq!(doc.read_with(cx, |m, _| m.buffer().blank_on_save()), [2]);
    ed.view.update(cx, |v, cx| {
        let matcher = Matcher::new(&Query::new(r"\n")).unwrap();
        v.set_find(Some(FindQuery { matcher, within: None }), cx);
        assert_eq!(v.replace_all("", cx), 2);
    });
    assert_eq!(text(cx, &doc), "雨　");
    assert_eq!(ed.caret(cx), (0, "雨　".len()));
    ed.press(cx, "ctrl-z");
    assert_eq!(text(cx, &doc), "雨\n　\n　");
    assert_eq!(doc.read_with(cx, |m, _| m.buffer().blank_on_save()), [2]);
    ed.press(cx, "ctrl-shift-z");
    assert_eq!(text(cx, &doc), "雨　");
}

#[gpui::test]
fn replace_all_counts_matches_and_keeps_another_pane_on_the_noted_occurrence(cx: &mut TestAppContext) {
    use ruqoku_core::comments::Kind;
    use ruqoku_core::doc::Pos;
    use ruqoku_core::search::{Matcher, Query};
    use ruqoku_editor::FindQuery;

    setup(cx);
    let doc = model(cx, "雨と雨と雨", plain_assists());
    let ed = open(cx, std::slice::from_ref(&doc), WritingMode::Horizontal);
    let other = open(cx, std::slice::from_ref(&doc), WritingMode::Vertical);
    doc.update(cx, |m, cx| {
        m.add_comment(Pos::new(0, 6)..Pos::new(0, 9), Kind::REVISION, "second".into(), cx);
    });
    other.select(cx, (0, 0, 6), (0, 0, 9));
    ed.activate(cx);
    let count = ed.view.update(cx, |v, cx| {
        let matcher = Matcher::new(&Query::new("雨")).unwrap();
        v.set_find(Some(FindQuery { matcher, within: None }), cx);
        v.replace_all("雨粒", cx)
    });
    assert_eq!(count, 3);
    let check = |cx: &mut TestAppContext, start, end, quote: &str| {
        other.with(cx, frame);
        assert_eq!(other.sel(cx), ((0, start), (0, end)));
        doc.read_with(cx, |m, _| {
            let note = &m.comments()[0];
            assert_eq!(note.range(), Pos::new(0, start)..Pos::new(0, end));
            assert_eq!(note.quote, quote);
        });
    };
    check(cx, 9, 15, "雨粒");
    ed.press(cx, "ctrl-z");
    check(cx, 6, 9, "雨");
    ed.press(cx, "ctrl-shift-z");
    check(cx, 9, 15, "雨粒");
}

#[gpui::test]
fn find_tracks_splits_undo_and_reordered_sources(cx: &mut TestAppContext) {
    use ruqoku_core::search::{Matcher, Query};
    use ruqoku_editor::FindQuery;
    setup(cx);
    let a = titled(cx, "A", "一一\n｜字《一》");
    let b = titled(cx, "B", "二一");
    let ed = open(cx, &[a.clone(), b.clone()], WritingMode::Horizontal);
    let other = open(cx, std::slice::from_ref(&a), WritingMode::Horizontal);
    let mut query = Query::new("一");
    query.opts.include_ruby = true;
    let matcher = Matcher::new(&query).unwrap();
    ed.view.update(cx, |v, cx| v.set_find(Some(FindQuery { matcher, within: None }), cx));
    let matches = |cx: &mut TestAppContext| {
        ed.view.update(cx, |v, cx| {
            v.matches(cx).iter().map(|m| (m.start.src, m.start.pos.para, m.end.pos.off, m.ruby)).collect::<Vec<_>>()
        })
    };
    let before = [(0, 0, 3, None), (0, 0, 6, None), (0, 1, 3, Some(0)), (1, 0, 6, None)];
    assert_eq!(matches(cx), before);
    other.press(cx, "right enter");
    assert_eq!(matches(cx), [(0, 0, 3, None), (0, 1, 3, None), (0, 2, 3, Some(0)), (1, 0, 6, None)]);
    other.press(cx, "ctrl-z");
    assert_eq!(matches(cx), before);
    ed.view.update(cx, |v, cx| v.set_sources(vec![b, a], cx));
    assert_eq!(matches(cx), [(0, 0, 6, None), (1, 0, 3, None), (1, 0, 6, None), (1, 1, 3, Some(0))]);
}

#[gpui::test]
fn reordering_keeps_the_caret_on_its_text(cx: &mut TestAppContext) {
    setup(cx);
    let a = titled(cx, "A", "一二");
    let b = titled(cx, "B", "三四");
    let ed = open(cx, &[a.clone(), b.clone()], WritingMode::Horizontal);
    ed.select(cx, (1, 0, 3), (1, 0, 3));
    ed.view.update(cx, |v, cx| v.set_sources(vec![b.clone(), a.clone()], cx));
    ed.with(cx, frame);
    assert_eq!(ed.dsel(cx).1, (0, 0, 3));
    ed.type_text(cx, "x");
    assert_eq!(text(cx, &b), "三x四");
    ed.view.update(cx, |v, cx| v.set_sources(vec![a.clone()], cx));
    ed.with(cx, frame);
    assert_eq!(ed.dsel(cx).1, (0, 0, 0));
}

#[gpui::test]
fn another_view_editing_above_keeps_this_view_still(cx: &mut TestAppContext) {
    setup(cx);
    let body: Vec<String> = (0..300).map(|i| format!("{i}行目")).collect();
    let m = model(cx, &body.join("\n"), plain_assists());
    let top = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    let deep = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    deep.press(cx, "ctrl-end pageup");
    let before = deep.scroll(cx);
    let caret = deep.caret(cx);
    assert!(before > 1000.0);
    top.press(cx, "ctrl-home enter");
    deep.with(cx, frame);
    let after = deep.scroll(cx);
    assert!(after > before, "{before} -> {after}");
    assert!(after - before < 100.0, "{before} -> {after}");
    assert_eq!(deep.caret(cx), (caret.0 + 1, caret.1));
}

#[gpui::test]
fn boundaries_follow_their_settings(cx: &mut TestAppContext) {
    setup(cx);
    settings(cx, |s| s.ruled_lines = false);
    let (a, b) = (titled(cx, "A", "一"), titled(cx, "B", "二"));
    let ed = open(cx, &[a, b], WritingMode::Horizontal);
    let set = |cx: &mut TestAppContext, f: fn(&mut AppSettings)| {
        settings(cx, f);
        ed.with(cx, frame);
    };
    let h = WritingMode::Horizontal;
    assert_eq!(ed.hairlines(cx), 1, "a line between the two documents, none above the first");
    ed.select(cx, (1, 0, 0), (1, 0, 0));
    let titled_at = ed.caret_line_at(cx, h);
    set(cx, |s| s.show_title = false);
    assert_eq!(ed.caret_line_at(cx, h), titled_at, "the Editor view's setting is another");
    set(cx, |s| s.continuous_titles = false);
    let bare_at = ed.caret_line_at(cx, h);
    assert!(bare_at < titled_at - 20.0, "the title's lines go: {titled_at} -> {bare_at}");
    assert_eq!(ed.hairlines(cx), 1, "the line stays");
    set(cx, |s| s.continuous_boundary = BoundaryStyle::Space);
    assert_eq!(ed.hairlines(cx), 0);
    assert_eq!(ed.caret_line_at(cx, h), bare_at, "the space stays");
    set(cx, |s| s.continuous_titles = true);
    assert_eq!(ed.caret_line_at(cx, h), titled_at);
    assert_eq!(ed.hairlines(cx), 0);
}

#[gpui::test]
fn boundary_titles_answer_clicks(cx: &mut TestAppContext) {
    setup(cx);
    let (a, b) = (titled(cx, "A", "一二三"), titled(cx, "B", "四五"));
    let ed = open(cx, &[a, b], WritingMode::Horizontal);
    let (events, sub) = ed.events(cx, |ev| match ev {
        EditorEvent::HeadingClicked(id) => Some(("click", id.clone())),
        EditorEvent::OpenAlone(id) => Some(("open", id.clone())),
        _ => None,
    });
    sub.detach();
    let id = |s: &str| ItemId::parse(s).unwrap();
    ed.select(cx, (1, 0, 3), (1, 0, 3));
    let boundary = gpui_kit::point(px(SIZE.0 / 2.0), px(30.0));
    ed.click(cx, boundary);
    assert_eq!(ed.dsel(cx).1, (0, 0, 0));
    assert_eq!(events.take(), [("click", id("A"))]);
    ed.clicks(cx, boundary, Modifiers::default(), 2);
    assert_eq!(events.take(), [("click", id("A")), ("open", id("A"))]);
    ed.select(cx, (1, 0, 3), (1, 0, 3));
    let in_text = ed.caret_rect(cx).center();
    ed.click(cx, in_text);
    assert_eq!(ed.dsel(cx).1.0, 1);
    assert!(events.take().is_empty());

    settings(cx, |s| s.continuous_titles = false);
    ed.with(cx, frame);
    ed.select(cx, (0, 0, 3), (0, 0, 3));
    let band = gpui_kit::point(px(SIZE.0 / 2.0), px(2.0));
    ed.click(cx, band);
    assert_eq!(ed.dsel(cx).1, (0, 0, 0), "the click landed in A's band");
    ed.clicks(cx, band, Modifiers::default(), 2);
    assert!(events.take().is_empty());
}

#[gpui::test]
fn two_thousand_documents_open_and_scroll(cx: &mut TestAppContext) {
    setup(cx);
    let docs: Vec<Entity<DocModel>> =
        (0..2000).map(|i| titled(cx, &format!("{i}"), "　雨が降っていた。\n「傘、忘れたの？」\n")).collect();
    let ed = open(cx, &docs, WritingMode::Vertical);
    ed.press(cx, "ctrl-end");
    assert_eq!(ed.dsel(cx).1, (1999, 1, 27));
    assert!(ed.scroll(cx) > 100_000.0, "{}", ed.scroll(cx));
    ed.press(cx, "ctrl-home");
    assert_eq!(ed.scroll(cx), 0.0);
}

#[gpui::test]
fn deleting_a_selection_across_documents_deletes_only_the_selection(cx: &mut TestAppContext) {
    setup(cx);
    let a = titled(cx, "A", "abc");
    let b = titled(cx, "B", "def");
    let ed = open(cx, &[a.clone(), b.clone()], WritingMode::Horizontal);
    ed.select(cx, (0, 0, 3), (1, 0, 1));
    ed.press(cx, "backspace");
    assert_eq!((text(cx, &a), text(cx, &b)), ("abc".into(), "ef".into()));
    ed.select(cx, (0, 0, 2), (1, 0, 1));
    ed.press(cx, "delete");
    assert_eq!((text(cx, &a), text(cx, &b)), ("ab".into(), "f".into()));
    assert_eq!(ed.dsel(cx), ((0, 0, 2), (0, 0, 2)));
}

#[gpui::test]
fn a_bracket_typed_over_documents_replaces_rather_than_wraps(cx: &mut TestAppContext) {
    setup(cx);
    let a = model(cx, "abc", AssistConfig::default());
    let b = model(cx, "def", AssistConfig::default());
    let ed = open(cx, &[a.clone(), b.clone()], WritingMode::Horizontal);
    ed.select(cx, (0, 0, 1), (1, 0, 1));
    ed.type_text(cx, "「");
    assert_eq!(text(cx, &b), "ef");
    assert!(!text(cx, &a).contains("bc"), "{}", text(cx, &a));
}

#[gpui::test]
fn reflow_keeps_the_words_in_view_where_they_were(cx: &mut TestAppContext) {
    setup(cx);
    let body: Vec<String> = (0..200).map(|i| format!("{i:03}{}", "あ".repeat(60))).collect();
    let m = model(cx, &body.join("\n"), plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    ed.wheel(cx, 4000.0);
    let top = gpui_kit::point(px(200.0), px(150.0));
    ed.click(cx, top);
    let before = ed.caret(cx).0;
    assert!(before > 20, "{before}");
    cx.simulate_window_resize(ed.window, size(px(400.0), px(SIZE.1)));
    ed.with(cx, frame);
    ed.click(cx, gpui_kit::point(px(100.0), px(150.0)));
    let after = ed.caret(cx).0;
    assert!(after.abs_diff(before) <= 1, "{before} -> {after}");
}

#[gpui::test]
fn user_keys_replace_the_defaults(cx: &mut TestAppContext) {
    setup(cx);
    cx.update(|cx| {
        let o = Overrides::parse("[editor]\n\"rq_editor::Undo\" = [\"ctrl-r\"]\n").unwrap();
        keymap::install(Keymap::new(keymap::platform(cx), &o), cx);
    });
    let m = model(cx, "", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    ed.type_text(cx, "雨");
    ed.press(cx, "ctrl-z");
    assert_eq!(text(cx, &m), "雨", "the default keys no longer undo");
    ed.press(cx, "ctrl-r");
    assert_eq!(text(cx, &m), "", "the user's keys undo rather than open ruby");
    ed.press(cx, "ctrl-shift-z");
    assert_eq!(text(cx, &m), "雨", "redo keeps its defaults");
}

#[gpui::test]
fn fonts_added_and_removed_while_editing(cx: &mut TestAppContext) {
    setup(cx);
    let mine = Family {
        id: FamilyId::Imported("Mine".into()),
        name: "Mine".into(),
        class: FontClass::Sans,
        faces: vec![FaceSource::static_face(fonts_dir().join("biz-udgothic/BIZUDGothic-Regular.ttf"), 0, 400)],
    };
    cx.update(|cx| {
        let cfg = cx.global_mut::<EditorConfig>();
        cfg.engine().fonts.add_family(mine.clone()).unwrap();
        cfg.update_settings(|s| s.vertical.font = mine.id.clone());
    });
    let m = model(cx, "縦書きabc", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Vertical);
    cx.update(|cx| {
        let fonts = &cx.global::<EditorConfig>().engine().fonts;
        assert!(fonts.faces().iter().any(|f| f.family == mine.id), "the view did not use the family");
        assert!(fonts.take_unregistered().is_empty(), "the view did not register the face");
    });
    ed.press(cx, "ctrl-end");
    cx.update(|cx| cx.global::<EditorConfig>().engine().fonts.remove_family(&mine.id).unwrap());
    ed.type_text(cx, "xyz");
    ed.press(cx, "up backspace");
    assert_eq!(text(cx, &m), "縦書きabcxz");
    assert_eq!(ed.caret(cx), (0, "縦書きabcx".len()));
}

#[gpui::test]
fn invisible_characters_in_both_modes(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "\u{3000}あ い\tう\n\n\u{3000}え", plain_assists());
    for mode in [WritingMode::Horizontal, WritingMode::Vertical] {
        settings(cx, |s| (s.show_invisibles, s.show_fullwidth_spaces) = (false, false));
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let marks = |cx: &mut TestAppContext| -> Vec<InvisibleMark> {
            ed.with(cx, |w, cx| {
                frame(w, cx);
                let bounds = Bounds::new(Point::default(), size(px(SIZE.0), px(SIZE.1)));
                ed.view.update(cx, |v, cx| v.invisible_marks(bounds, w, cx))
            })
        };
        assert!(marks(cx).is_empty(), "{mode:?}: default off emits no marks");

        settings(cx, |s| s.show_fullwidth_spaces = true);
        let fw = marks(cx);
        assert_eq!(fw.len(), 2, "{mode:?}: only the two full-width spaces");
        assert!(fw.iter().all(|m| m.kind == InvisibleKind::FullWidthSpace), "{mode:?}: {fw:?}");
        for m in &fw {
            assert!(m.bounds.size.width > px(1.0) && m.bounds.size.height > px(1.0), "{mode:?}: {m:?}");
        }

        settings(cx, |s| (s.show_invisibles, s.show_fullwidth_spaces) = (true, false));
        let all = marks(cx);
        let kinds: Vec<InvisibleKind> = all.iter().map(|m| m.kind).collect();
        assert_eq!(
            kinds,
            [
                InvisibleKind::FullWidthSpace,
                InvisibleKind::HalfWidthSpace,
                InvisibleKind::Tab,
                InvisibleKind::ParagraphEnd,
                InvisibleKind::ParagraphEnd,
                InvisibleKind::FullWidthSpace,
                InvisibleKind::ParagraphEnd,
            ],
            "{mode:?}"
        );
        let (p1_fw, p1_sp, p1_tab, p1_end) = (all[0].bounds, all[1].bounds, all[2].bounds, all[3].bounds);
        let p2_end = all[4].bounds;
        let p3_fw = all[5].bounds;
        match mode {
            WritingMode::Horizontal => {
                assert!(p1_fw.left() < p1_sp.left() && p1_sp.left() < p1_tab.left() && p1_tab.left() < p1_end.left());
                assert!(p1_end.top() < p2_end.top() && p2_end.top() < p3_fw.top());
            }
            WritingMode::Vertical => {
                assert!(p1_fw.top() < p1_sp.top() && p1_sp.top() < p1_tab.top() && p1_tab.top() < p1_end.top());
                assert!(p1_end.left() > p2_end.left() && p2_end.left() > p3_fw.left());
            }
        }

        settings(cx, |s| s.show_invisibles = false);
        assert!(marks(cx).is_empty(), "{mode:?}: turning off clears marks");
    }
}

fn look(cx: &mut TestAppContext, ed: &Ed, f: impl FnOnce(&mut ruqoku_core::focus::FocusPreset)) {
    let mut preset = ruqoku_core::focus::BUILT_IN[0].clone();
    f(&mut preset);
    ed.with(cx, |w, cx| {
        ed.view.update(cx, |v, cx| v.set_look(Some(ruqoku_editor::Look::from(&preset)), cx));
        frame(w, cx);
    });
}

fn glyph_ink(cx: &mut TestAppContext, ed: &Ed) -> Vec<(Point<Pixels>, gpui_kit::Hsla)> {
    ed.with(cx, |w, cx| {
        frame(w, cx);
        let bounds = Bounds::new(Point::default(), size(px(SIZE.0), px(SIZE.1)));
        ed.view.update(cx, |v, cx| v.glyph_ink(bounds, w, cx))
    })
}

/// The glyphs drawn: (at full ink, dimmed).
fn ink(cx: &mut TestAppContext, ed: &Ed) -> (usize, usize) {
    let ink = glyph_ink(cx, ed);
    let full = ink.iter().filter(|(_, c)| c.a > 0.99).count();
    (full, ink.len() - full)
}

#[gpui::test]
fn a_looks_typewriter_flag_overrides_the_setting(cx: &mut TestAppContext) {
    setup(cx);
    let body: Vec<String> = (0..200).map(|i| format!("{i}行目")).collect();
    let m = model(cx, &body.join("\n"), plain_assists());
    for (setting, flag) in [(false, true), (true, false)] {
        settings(cx, |s| s.typewriter_scrolling = setting);
        let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
        look(cx, &ed, |p| p.typewriter = flag);
        ed.press(cx, "ctrl-end ctrl-home");
        let at = ed.caret_line_at(cx, WritingMode::Horizontal);
        if flag {
            assert!((at - SIZE.1 / 2.0).abs() < 1.0, "the look's typewriter keeps the line in the middle: {at}");
        } else {
            assert_eq!(ed.scroll(cx), 0.0, "the look turns typewriter scrolling off");
        }
    }
}

#[gpui::test]
fn a_look_paints_only_a_centred_column_of_paper(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "一行目", plain_assists());
    for mode in [WritingMode::Horizontal, WritingMode::Vertical] {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        look(cx, &ed, |p| p.backdrop = ruqoku_core::focus::Backdrop::Color(0x404040));
        let quads: Vec<_> = ed.quads(cx).map(|(b, _)| rect(b)).collect();
        assert!(
            !quads.iter().any(|&(_, _, w, h)| w >= SIZE.0 && h >= SIZE.1),
            "{mode:?}: nothing covers the whole editor: {quads:?}"
        );
        let paper = quads.iter().find(|&&(_, _, w, h)| match mode {
            WritingMode::Horizontal => h >= SIZE.1 && w > 100.0,
            WritingMode::Vertical => w >= SIZE.0 && h > 100.0,
        });
        let Some(&(x, y, w, h)) = paper else { panic!("{mode:?}: no paper in {quads:?}") };
        match mode {
            WritingMode::Horizontal => assert!((x + w / 2.0 - SIZE.0 / 2.0).abs() < 1.0, "{paper:?}"),
            WritingMode::Vertical => assert!((y + h / 2.0 - SIZE.1 / 2.0).abs() < 1.0, "{paper:?}"),
        }
        let c = ed.caret_rect(cx).center();
        let (cx_, cy) = (c.x.as_f32(), c.y.as_f32());
        assert!(x < cx_ && cx_ < x + w && y < cy && cy < y + h, "{mode:?}: the text is on the paper");
    }
}

#[gpui::test]
fn paper_on_its_own_colour_fills_the_editor(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "一行目", plain_assists());
    for mode in [WritingMode::Horizontal, WritingMode::Vertical] {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        look(cx, &ed, |p| p.backdrop = ruqoku_core::focus::Backdrop::Color(p.paper));
        let quads: Vec<_> = ed.quads(cx).map(|(b, _)| (b.size.width.as_f32(), b.size.height.as_f32())).collect();
        assert!(
            quads.iter().any(|&(w, h)| w >= SIZE.0 && h >= SIZE.1),
            "{mode:?}: the paper is the whole editor, with no edge on the backdrop: {quads:?}"
        );
    }
}

#[gpui::test]
fn dimming_leaves_the_caret_at_full_ink(cx: &mut TestAppContext) {
    use ruqoku_core::focus::Dimming;
    setup(cx);
    let m = model(cx, "一行目\n二行目\n三行目", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    assert_eq!(ink(cx, &ed), (9, 0), "without a look nothing is dimmed");
    look(cx, &ed, |p| p.dimming = Dimming::None);
    assert_eq!(ink(cx, &ed), (9, 0));
    look(cx, &ed, |p| p.dimming = Dimming::Paragraph);
    ed.press(cx, "ctrl-home down");
    assert_eq!(ink(cx, &ed), (3, 6), "the caret's paragraph is lit, the others dimmed");
    let lit: Vec<f32> =
        glyph_ink(cx, &ed).iter().filter(|(_, c)| c.a > 0.99).map(|(p, _)| p.y.as_f32()).collect();
    let at = ed.caret_rect(cx);
    assert!(lit.iter().all(|&y| y > at.top().as_f32() && y < at.bottom().as_f32()), "{lit:?} {at:?}");
    ed.type_text(cx, "x");
    assert_eq!(ink(cx, &ed), (4, 6), "typing stays lit");
    ed.view.update(cx, |v, cx| v.set_look(None, cx));
    assert_eq!(ink(cx, &ed), (10, 0), "leaving the look lights everything");

    let m = model(cx, "一つ目の文。二つ目の文。\n次の段落", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    look(cx, &ed, |p| p.dimming = Dimming::Sentence);
    ed.press(cx, "ctrl-home end");
    assert_eq!(ink(cx, &ed), (6, 10), "only the caret's sentence is lit");

    let long = "あ".repeat(25);
    let m = model(cx, &format!("{long}\n次"), plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    look(cx, &ed, |p| {
        p.dimming = Dimming::Line;
        p.paper_width = 10;
    });
    ed.press(cx, "ctrl-home");
    assert_eq!(ink(cx, &ed), (10, 16), "only the caret's line is lit");
}

const MODES: [WritingMode; 2] = [WritingMode::Horizontal, WritingMode::Vertical];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hue {
    Green,
    Red,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct LineBox {
    i0: f32,
    i1: f32,
    b0: f32,
    b1: f32,
}

impl LineBox {
    fn new(mode: WritingMode, b: Bounds<Pixels>) -> Self {
        let (left, top) = (b.left().as_f32(), b.top().as_f32());
        let (right, bottom) = (b.right().as_f32(), b.bottom().as_f32());
        match mode {
            WritingMode::Horizontal => LineBox { i0: left, i1: right, b0: top, b1: bottom },
            WritingMode::Vertical => LineBox { i0: top, i1: bottom, b0: -right, b1: -left },
        }
    }

    fn mid(&self) -> f32 {
        (self.b0 + self.b1) / 2.0
    }
}

struct ChangePaint {
    tints: Vec<(Hue, LineBox, gpui_kit::Hsla)>,
    lines: Vec<(Hue, LineBox, gpui_kit::Hsla)>,
}

fn part(para: usize, range: std::ops::Range<usize>, kind: MarkKind, change: usize) -> Mark {
    Mark { para, extent: Extent::Range(range), kind, change }
}

fn whole(para: usize, kind: MarkKind, change: usize) -> Mark {
    Mark { para, extent: Extent::Paragraph, kind, change }
}

impl Ed {
    fn mark_changes(&self, cx: &mut TestAppContext, marks: Vec<Mark>, current: Option<usize>) {
        self.view.update(cx, |v, cx| {
            v.set_change_marks(marks, cx);
            v.set_current_change(current, cx);
        });
    }

    fn change_paint(&self, cx: &mut TestAppContext, mode: WritingMode) -> ChangePaint {
        let quads = self.with(cx, |w, cx| {
            frame(w, cx);
            let c = cx.global::<EditorConfig>().colors();
            let others = [c.accent, c.rule, c.edge].map(ruqoku_editor::colors::hsla);
            quads(w).filter_map(move |(b, fill)| Some((b, fill.filter(|c| !others.contains(c))?)))
        });
        let mut paint = ChangePaint { tints: Vec::new(), lines: Vec::new() };
        for (bounds, color) in quads {
            let hue = match color.h {
                _ if color.s < 0.3 => continue,
                h if (0.4..0.52).contains(&h) => Hue::Green,
                h if !(0.05..0.95).contains(&h) => Hue::Red,
                _ => continue,
            };
            let at = LineBox::new(mode, bounds);
            let to = if at.b1 - at.b0 <= 3.0 { &mut paint.lines } else { &mut paint.tints };
            to.push((hue, at, color));
        }
        for v in [&mut paint.tints, &mut paint.lines] {
            v.sort_by(|x, y| (x.1.b0, x.1.i0).partial_cmp(&(y.1.b0, y.1.i0)).unwrap());
        }
        paint
    }

    fn caret_box(&self, cx: &mut TestAppContext, mode: WritingMode, para: usize, off: usize) -> LineBox {
        self.select(cx, (0, para, off), (0, para, off));
        LineBox::new(mode, self.caret_rect(cx))
    }

    fn paper(&self, cx: &mut TestAppContext) -> gpui_kit::Hsla {
        self.quads(cx)
            .find(|(b, _)| b.size.width >= px(SIZE.0) && b.size.height >= px(SIZE.1))
            .and_then(|(_, fill)| fill)
            .expect("the editor's paper")
    }
}

fn ten_per_line(cx: &mut TestAppContext) {
    both_modes(cx, |a| (a.fit, a.line_length) = (false, 10));
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.5
}

fn assert_on(mode: WritingMode, tint: LineBox, i0: f32, i1: f32, text: LineBox) {
    let before = text.b0 - tint.b0;
    let across = (0.49..1.01).contains(&before) && near(tint.b1, text.b1 + 1.0);
    let ok = near(tint.i0, i0) && near(tint.i1, i1) && across;
    assert!(ok, "{mode:?}: {tint:?} should run from {i0} to {i1} on the characters of {text:?}");
}

fn assert_beside(mode: WritingMode, line: LineBox, tint: LineBox, text: LineBox) {
    let past = match mode {
        WritingMode::Horizontal => line.b0 - text.b1,
        WritingMode::Vertical => text.b0 - line.b1,
    };
    let ok = near(line.i0, tint.i0) && near(line.i1, tint.i1) && past >= 0.0 && past < 1.5;
    assert!(ok, "{mode:?}: {line:?} should run along {tint:?} just past the text {text:?}");
    assert!((1.5..3.5).contains(&(line.b1 - line.b0)), "{mode:?}: {line:?} is about two pixels thick");
}

fn assert_through(mode: WritingMode, line: LineBox, band: LineBox, text: LineBox) {
    let ok = near(line.i0, band.i0) && near(line.i1, band.i1) && near(line.mid(), text.mid());
    assert!(ok, "{mode:?}: {line:?} should run along {band:?} through the middle of the text {text:?}");
}

#[gpui::test]
fn an_insertion_is_tinted_green_with_a_line_beside_it(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "あいうえお", plain_assists());
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.mark_changes(cx, vec![part(0, 3..9, MarkKind::Inserted, 0)], None);
        let (start, end) = (ed.caret_box(cx, mode, 0, 3), ed.caret_box(cx, mode, 0, 9));
        let p = ed.change_paint(cx, mode);
        let [(Hue::Green, tint, _)] = p.tints[..] else { panic!("{mode:?}: one green tint, not {:?}", p.tints) };
        assert_on(mode, tint, start.i0, end.i0, start);
        let [(Hue::Green, line, _)] = p.lines[..] else { panic!("{mode:?}: one green line, not {:?}", p.lines) };
        assert_beside(mode, line, tint, start);
    }
}

#[gpui::test]
fn a_deletion_is_tinted_red_and_struck_through(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "あいうえお", plain_assists());
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.mark_changes(cx, vec![part(0, 3..9, MarkKind::Deleted, 0)], None);
        let (start, end) = (ed.caret_box(cx, mode, 0, 3), ed.caret_box(cx, mode, 0, 9));
        let p = ed.change_paint(cx, mode);
        let [(Hue::Red, tint, _)] = p.tints[..] else { panic!("{mode:?}: one red tint, not {:?}", p.tints) };
        assert_on(mode, tint, start.i0, end.i0, start);
        let [(Hue::Red, line, _)] = p.lines[..] else { panic!("{mode:?}: one red line, not {:?}", p.lines) };
        assert_through(mode, line, tint, start);
    }
}

#[gpui::test]
fn an_added_paragraph_is_marked_along_its_text_like_any_other_words(cx: &mut TestAppContext) {
    setup(cx);
    ten_per_line(cx);
    let m = model(cx, &format!("前\n{}\n後", "あ".repeat(15)), plain_assists());
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.mark_changes(cx, vec![whole(1, MarkKind::Inserted, 0)], None);
        let (first, second) = (ed.caret_box(cx, mode, 1, 0), ed.caret_box(cx, mode, 1, 30));
        let end = first.i0 + 10.0 * (first.i1 - first.i0);
        let p = ed.change_paint(cx, mode);
        let [(Hue::Green, a, _), (Hue::Green, b, _)] = p.tints[..] else {
            panic!("{mode:?}: a green tint on each of the two lines, not {:?}", p.tints)
        };
        let after_five = first.i0 + 5.0 * (first.i1 - first.i0);
        assert_on(mode, a, first.i0, end, first);
        assert_on(mode, b, first.i0, after_five, second);
        let [(Hue::Green, la, _), (Hue::Green, lb, _)] = p.lines[..] else {
            panic!("{mode:?}: a green line beside each line, not {:?}", p.lines)
        };
        assert_beside(mode, la, a, first);
        assert_beside(mode, lb, b, second);
    }
}

#[gpui::test]
fn a_removed_blank_paragraph_shows_as_an_empty_cell(cx: &mut TestAppContext) {
    setup(cx);
    ten_per_line(cx);
    let m = model(cx, "前\n\n後", plain_assists());
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.mark_changes(cx, vec![whole(1, MarkKind::Deleted, 0)], None);
        let (before, blank) = (ed.caret_box(cx, mode, 0, 0), ed.caret_box(cx, mode, 1, 0));
        let p = ed.change_paint(cx, mode);
        let [(Hue::Red, cell, _)] = p.tints[..] else { panic!("{mode:?}: one red cell, not {:?}", p.tints) };
        assert_on(mode, cell, before.i0, before.i1, blank);
        let [(Hue::Red, line, _)] = p.lines[..] else { panic!("{mode:?}: one red line, not {:?}", p.lines) };
        assert_through(mode, line, cell, blank);
    }
}

#[gpui::test]
fn a_changed_ruby_is_marked_with_its_reading(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "前｜字《もじもじ》｜字《じもじも》後", plain_assists());
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.mark_changes(cx, vec![part(0, 3..6, MarkKind::Deleted, 0), part(0, 6..9, MarkKind::Inserted, 0)], None);
        let (front, old, new, back) = (
            ed.caret_box(cx, mode, 0, 0),
            ed.caret_box(cx, mode, 0, 3),
            ed.caret_box(cx, mode, 0, 6),
            ed.caret_box(cx, mode, 0, 9),
        );
        let em = front.i1 - front.i0;
        let p = ed.change_paint(cx, mode);
        let [(Hue::Red, over_old, _), (Hue::Green, over_new, _), (Hue::Red, red, _), (Hue::Green, green, _)] =
            p.tints[..]
        else {
            panic!("{mode:?}: a red tint then a green one, on the readings and then on the words, not {:?}", p.tints)
        };
        let between = (front.i0 + em + back.i0) / 2.0;
        assert_on(mode, red, front.i0 + em, between, old);
        assert_on(mode, green, between, back.i0, new);
        assert!(red.i1 - red.i0 > 1.5 * em, "{mode:?}: {red:?} is as wide as the reading, not the base");
        for (over, on) in [(over_old, red), (over_new, green)] {
            let along = near(over.i0, on.i0) && near(over.i1, on.i1);
            assert!(along && over.b1 <= on.b0 + 0.5, "{mode:?}: {over:?} is on the reading, clear of {on:?}");
        }
        let along = |pt: Point<Pixels>| match mode {
            WritingMode::Horizontal => pt.x.as_f32(),
            WritingMode::Vertical => pt.y.as_f32(),
        };
        let glyphs: Vec<f32> = glyph_ink(cx, &ed).into_iter().map(|(pt, _)| along(pt)).collect();
        for tint in [red, green] {
            let inside = glyphs.iter().filter(|&&i| i >= tint.i0 - 0.1 && i < tint.i1 - 0.1).count();
            assert_eq!(inside, 5, "{mode:?}: {tint:?} holds the base and the four kana of its reading");
        }
        let of = |hue: Hue| -> Vec<LineBox> { p.lines.iter().filter(|l| l.0 == hue).map(|l| l.1).collect() };
        let (removed, added) = (of(Hue::Red), of(Hue::Green));
        let ([reading, base], [beside]) = (&removed[..], &added[..]) else {
            panic!("{mode:?}: two red lines and a green one, not {:?}", p.lines)
        };
        assert_through(mode, *base, red, old);
        assert_through(mode, *reading, over_old, over_old);
        assert_beside(mode, *beside, green, if mode == WritingMode::Vertical { over_new } else { new });
    }
}

#[gpui::test]
fn the_line_beside_added_words_keeps_to_them_past_a_reading(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "前後｜漢字《かんじ》前後", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Vertical);
    ed.mark_changes(cx, vec![part(0, 0..18, MarkKind::Inserted, 0)], None);
    let (first, word, last) = (
        ed.caret_box(cx, WritingMode::Vertical, 0, 0),
        ed.caret_box(cx, WritingMode::Vertical, 0, 6),
        ed.caret_box(cx, WritingMode::Vertical, 0, 12),
    );
    let p = ed.change_paint(cx, WritingMode::Vertical);
    let mut pieces: Vec<LineBox> = p.lines.iter().map(|l| l.1).collect();
    pieces.sort_by(|a, b| a.i0.partial_cmp(&b.i0).unwrap());
    let [before, round, after] = pieces[..] else { panic!("one line in three pieces, not {pieces:?}") };
    assert!(near(before.i0, first.i0) && (before.i1 - word.i0).abs() <= 1.5, "{before:?} up to {word:?}");
    assert!((after.i0 - last.i0).abs() <= 1.5, "{after:?} from {last:?}");
    assert!(before.b0 == after.b0 && first.b0 - before.b1 < 1.5, "{before:?} {after:?} beside {first:?}");
    let reading = p.tints.iter().map(|t| t.1).find(|t| t.b1 < first.b0 + 0.5).expect("a tint on the reading");
    assert!(near(round.b1, reading.b0) && near(round.i0, before.i1) && near(round.i1, after.i0), "{round:?}");
}

#[gpui::test]
fn a_change_across_a_line_break_is_marked_on_both_lines(cx: &mut TestAppContext) {
    setup(cx);
    ten_per_line(cx);
    let m = model(cx, &"あ".repeat(15), plain_assists());
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.mark_changes(cx, vec![part(0, 24..36, MarkKind::Inserted, 0)], None);
        let (start, wrap, end) =
            (ed.caret_box(cx, mode, 0, 24), ed.caret_box(cx, mode, 0, 30), ed.caret_box(cx, mode, 0, 36));
        let line_end = wrap.i0 + 10.0 * (start.i1 - start.i0);
        let p = ed.change_paint(cx, mode);
        let [(Hue::Green, a, _), (Hue::Green, b, _)] = p.tints[..] else {
            panic!("{mode:?}: a green tint on each line, not {:?}", p.tints)
        };
        assert_on(mode, a, start.i0, line_end, start);
        assert_on(mode, b, wrap.i0, end.i0, end);
        assert!(b.b0 > a.b1 + 5.0, "{mode:?}: the gap between the lines stays bare: {a:?} {b:?}");
        let [(Hue::Green, la, _), (Hue::Green, lb, _)] = p.lines[..] else {
            panic!("{mode:?}: a green line on each line, not {:?}", p.lines)
        };
        assert_beside(mode, la, a, start);
        assert_beside(mode, lb, b, end);
    }
}

fn tint_alpha_and_line_width_of_each_mark(mut p: ChangePaint) -> Vec<(f32, f32)> {
    for v in [&mut p.tints, &mut p.lines] {
        v.sort_by(|x, y| x.1.i0.total_cmp(&y.1.i0));
    }
    assert_eq!((p.tints.len(), p.lines.len()), (4, 4), "{:?} {:?}", p.tints, p.lines);
    p.tints.into_iter().zip(p.lines).map(|(t, l)| (t.2.a, l.1.b1 - l.1.b0)).collect()
}

#[gpui::test]
fn the_current_change_is_drawn_stronger(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "あいうえおかきく", plain_assists());
    let marks = vec![
        part(0, 0..3, MarkKind::Deleted, 0),
        part(0, 3..6, MarkKind::Inserted, 0),
        part(0, 12..15, MarkKind::Deleted, 1),
        part(0, 15..18, MarkKind::Inserted, 1),
    ];
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let strength = |cx: &mut TestAppContext| tint_alpha_and_line_width_of_each_mark(ed.change_paint(cx, mode));
        ed.mark_changes(cx, marks.clone(), None);
        let w = strength(cx);
        assert!(w[0] == w[2] && w[1] == w[3], "{mode:?}: with no current change all are alike: {w:?}");
        for (current, strong, weak) in [(1, [2, 3], [0, 1]), (0, [0, 1], [2, 3])] {
            ed.view.update(cx, |v, cx| v.set_current_change(Some(current), cx));
            let w = strength(cx);
            for (s, k) in strong.into_iter().zip(weak) {
                assert!(w[s].0 > w[k].0 && w[s].1 > w[k].1, "{mode:?}: change {current} stands out: {w:?}");
            }
        }
        ed.view.update(cx, |v, cx| v.set_change_marks(marks.clone(), cx));
        let w = strength(cx);
        assert!(w[0] == w[2] && w[1] == w[3], "{mode:?}: new marks have no current change: {w:?}");
    }
}

#[gpui::test]
fn marks_outside_the_text_paint_nothing(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "あいう", plain_assists());
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        let marks = vec![
            part(0, 0..99, MarkKind::Inserted, 0),
            part(0, 1..2, MarkKind::Inserted, 1),
            part(0, 3..6, MarkKind::Inserted, 2),
            whole(7, MarkKind::Deleted, 3),
            part(9, 0..3, MarkKind::Deleted, 4),
        ];
        ed.mark_changes(cx, marks, None);
        let at = ed.caret_box(cx, mode, 0, 3);
        let p = ed.change_paint(cx, mode);
        let [(Hue::Green, tint, _)] = p.tints[..] else { panic!("{mode:?}: only the mark on い, not {:?}", p.tints) };
        assert!(near(tint.i0, at.i0), "{mode:?}: {tint:?} is on い at {at:?}");
        assert_eq!(p.lines.len(), 1, "{mode:?}: {:?}", p.lines);
    }
}

#[gpui::test]
fn selected_text_can_be_read_in_every_theme(cx: &mut TestAppContext) {
    use ruqoku_core::settings::Accent;
    use ruqoku_core::theme::BuiltIn;

    setup(cx);
    let m = model(cx, "あいうえお", plain_assists());
    let ed = open(cx, &[m], WritingMode::Horizontal);
    ed.activate(cx);
    ed.select(cx, (0, 0, 0), (0, 0, 9));
    for theme in BuiltIn::ALL {
        for (dark, accent) in [(false, None), (true, None), (false, Some(Accent::Red)), (true, Some(Accent::Blue))] {
            settings(cx, |s| {
                s.theme_light = theme.id().into();
                s.theme_dark = None;
                s.accent = accent;
            });
            cx.update(|cx| cx.global_mut::<EditorConfig>().set_dark(dark));
            let paper = ed.paper(cx);
            let ink = glyph_ink(cx, &ed)[0].1;
            let fill = ed
                .with(cx, |w, _| text_fills(w).next().flatten())
                .expect("selection behind the first three characters");
            assert_eq!(fill.a, 1.0);
            let read = contrast(ink, fill);
            assert!(read >= 6.0, "{theme:?} dark {dark} {accent:?}: selected text reads at {read:.1}:1");
            let apart = contrast(fill, paper);
            assert!(apart >= 1.4, "{theme:?} dark {dark} {accent:?}: a selection is {apart:.2}:1 from the paper");
        }
    }
}

#[gpui::test]
fn marks_read_on_light_and_dark_paper(cx: &mut TestAppContext) {
    setup(cx);
    let m = model(cx, "あいうえおかきく", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    let marks = vec![
        part(0, 0..3, MarkKind::Deleted, 0),
        part(0, 3..6, MarkKind::Inserted, 0),
        part(0, 12..15, MarkKind::Deleted, 1),
        part(0, 15..18, MarkKind::Inserted, 1),
    ];
    ed.mark_changes(cx, marks, Some(1));
    for dark in [false, true] {
        cx.update(|cx| cx.global_mut::<EditorConfig>().set_dark(dark));
        let paper = ed.paper(cx);
        let ink = glyph_ink(cx, &ed)[0].1;
        let p = ed.change_paint(cx, WritingMode::Horizontal);
        let hues: Vec<Hue> = p.tints.iter().map(|t| t.0).collect();
        assert_eq!(hues, [Hue::Red, Hue::Green, Hue::Red, Hue::Green], "dark {dark}");
        for (_, _, tint) in &p.tints {
            let behind = paper.blend(*tint);
            let c = contrast(ink, behind);
            assert!(c >= 4.5, "dark {dark}: text on {tint:?} has a contrast of only {c}");
        }
        for (_, _, line) in &p.lines {
            let c = contrast(*line, paper);
            assert!(c >= 3.0, "dark {dark}: {line:?} has a contrast of only {c} with the paper");
        }
    }
}

#[gpui::test]
fn the_editor_is_a_text_field_for_assistive_technology(cx: &mut TestAppContext) {
    setup(cx);
    let a = titled(cx, "一", "｜漢字《かんじ》の\n二段落目");
    let b = titled(cx, "二", "三");
    let ed = open(cx, &[a, b], WritingMode::Vertical);
    gpui_kit::VisualTestContext::from_window(ed.window, cx).simulate_accessibility_activation();
    ed.select(cx, (0, 1, 0), (0, 1, "二段".len()));
    let json = ed.with(cx, |w, _| w.debug_a11y_tree_json()).expect("a tree");
    let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
    let nodes = tree["nodes"].as_object().unwrap();
    let (key, field) =
        nodes.iter().find(|(_, n)| n["aria"]["role"] == "MultilineTextInput").expect("a multi-line text field");
    assert_eq!(field["aria"]["label"], "一");
    assert_eq!(tree["gpui_focus"], key.as_str());
    let runs: Vec<&serde_json::Value> =
        field["children"].as_array().unwrap().iter().map(|k| &nodes[k.as_str().unwrap()]).collect();
    assert!(runs.iter().all(|r| r["aria"]["role"] == "TextRun"));
    let text: String = runs.iter().map(|r| r["aria"]["value"].as_str().unwrap()).collect();
    assert_eq!(text, "漢字の\n二段落目\n三");
}

struct Cast {
    project: ruqoku_core::project::Project,
    folder: ItemId,
    _dir: tempfile::TempDir,
}

impl Cast {
    fn new() -> Cast {
        use ruqoku_core::project::{ItemKind, MetaChange, Place, Project, Template};
        let dir = tempfile::tempdir().unwrap();
        let root =
            Project::create(dir.path(), "t", Template::Blank, WritingMode::Vertical, ruqoku_core::i18n::Lang::Ja).unwrap();
        let mut project = Project::open_unlocked(&root, ruqoku_core::i18n::Lang::Ja).unwrap();
        let research = project.manifest().research.clone();
        let folder = project.create_item(ItemKind::Folder, "登場人物", Place::LastIn(research)).unwrap();
        project.set_meta(std::slice::from_ref(&folder), MetaChange::RecogniseNames(true)).unwrap();
        Cast { project, folder, _dir: dir }
    }

    fn page(&mut self, title: &str, aliases: &[&str]) -> ItemId {
        use ruqoku_core::project::{Alias, ItemKind, MetaChange, PageNames, Place};
        let id = self.project.create_item(ItemKind::Text, title, Place::LastIn(self.folder.clone())).unwrap();
        let aliases = aliases.iter().map(|a| Alias { text: (*a).into(), ..Alias::default() }).collect();
        let names = PageNames { aliases, ..PageNames::default() };
        self.project.set_meta(std::slice::from_ref(&id), MetaChange::Names(names)).unwrap();
        id
    }

    fn index(&self) -> Arc<NameIndex> {
        Arc::new(NameIndex::build(&self.project))
    }
}

impl Ed {
    fn set_names(&self, cx: &mut TestAppContext, index: Arc<NameIndex>) {
        self.with(cx, move |w, cx| {
            self.view.update(cx, |v, cx| v.set_names(index, cx));
            frame(w, cx);
        });
    }

    fn name_marks(&self, cx: &mut TestAppContext) -> Vec<NameMark> {
        self.with(cx, |w, cx| {
            frame(w, cx);
            let bounds = Bounds::new(Point::default(), size(px(SIZE.0), px(SIZE.1)));
            self.view.update(cx, |v, cx| v.name_marks(bounds, w, cx))
        })
    }

    fn underlined(&self, cx: &mut TestAppContext) -> Vec<(usize, String)> {
        let mut marks = self.name_marks(cx);
        marks.dedup_by(|a, b| (a.start, a.end) == (b.start, b.end));
        marks.into_iter().map(|m| (m.start.src, self.spelled(cx, m.start, m.end))).collect()
    }
}

fn found(names: &[(usize, &str)]) -> Vec<(usize, String)> {
    names.iter().map(|(src, s)| (*src, s.to_string())).collect()
}

const EPISODE: &str = "｜東京《とうきょう》から来た《《転校生》》の名前を、僕はまだ知らない。\n「明日も来る？」と彼女は訊いた。";

#[gpui::test]
fn names_are_underlined_beside_their_lines_in_both_writing_modes(cx: &mut TestAppContext) {
    setup(cx);
    settings(cx, |s| s.underline_every_name = true);
    let mut c = Cast::new();
    c.page("転校生", &["彼女"]);
    c.page("僕", &[]);
    c.page("東京", &[]);
    let m = model(cx, EPISODE, plain_assists());
    for mode in [WritingMode::Horizontal, WritingMode::Vertical] {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        assert!(ed.name_marks(cx).is_empty(), "{mode:?}: a view with no names underlines none");
        ed.set_names(cx, c.index());
        let want = found(&[(0, "東京"), (0, "転校生"), (0, "僕"), (0, "彼女")]);
        assert_eq!(ed.underlined(cx), want, "{mode:?}");
        let ink = glyph_ink(cx, &ed);
        for mark in ed.name_marks(cx) {
            let b = mark.bounds;
            let beside = |p: &Point<Pixels>| match mode {
                WritingMode::Horizontal => {
                    p.x >= b.left() && p.x < b.right() && p.y < b.top() && p.y > b.top() - px(40.0)
                }
                WritingMode::Vertical => {
                    p.y >= b.top() && p.y < b.bottom() && p.x > b.right() && p.x < b.right() + px(40.0)
                }
            };
            assert!(ink.iter().any(|(p, _)| beside(p)), "{mode:?}: {b:?} is not beside its name's line");
            let along = match mode {
                WritingMode::Horizontal => b.size.width > b.size.height,
                WritingMode::Vertical => b.size.height > b.size.width,
            };
            assert!(along, "{mode:?}: {b:?} runs along the line");
        }
    }
    assert_eq!(m.read_with(cx, |m, _| m.doc().clone()), notation::read_document(EPISODE), "the text is untouched");
}

#[gpui::test]
fn a_page_never_underlines_its_own_names_on_itself(cx: &mut TestAppContext) {
    setup(cx);
    let mut c = Cast::new();
    let girl = c.page("転校生", &["彼女"]);
    let me = c.page("僕", &[]);
    let teacher = c.page("先生", &[]);
    let hirota = c.page("広田", &["先生"]);
    let page = doc_model(cx, &girl.to_string(), "転校生", "転校生は僕と先生に会った。彼女は笑った。", plain_assists());
    let episode = model(cx, "転校生は僕と先生に会った。", plain_assists());
    let ed = open(cx, &[page, episode], WritingMode::Horizontal);
    ed.set_names(cx, c.index());
    let want = found(&[(0, "僕"), (0, "先生"), (1, "転校生"), (1, "僕"), (1, "先生")]);
    assert_eq!(ed.underlined(cx), want, "the page's title and alias go unmarked on it, and only there");
    let claimed = |ed: &Ed, src: usize, cx: &mut TestAppContext| -> Vec<Vec<ItemId>> {
        let marks = ed.name_marks(cx).into_iter().filter(|m| m.start.src == src);
        marks.map(|m| m.names.iter().map(|n| n.page.clone()).collect()).collect()
    };
    assert_eq!(claimed(&ed, 1, cx)[2], [teacher.clone(), hirota.clone()], "a name two pages claim stands for both");

    let teachers_page = doc_model(cx, &teacher.to_string(), "先生", "先生と僕。", plain_assists());
    let ed = open(cx, &[teachers_page], WritingMode::Horizontal);
    ed.set_names(cx, c.index());
    assert_eq!(ed.underlined(cx), found(&[(0, "先生"), (0, "僕")]));
    assert_eq!(claimed(&ed, 0, cx), [vec![hirota], vec![me]], "on 先生, its own name stands only for the other page");
}

#[gpui::test]
fn a_name_is_underlined_once_typed_and_follows_the_names(cx: &mut TestAppContext) {
    setup(cx);
    let mut c = Cast::new();
    c.page("東京", &[]);
    let m = model(cx, "僕は", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Vertical);
    let before = c.index();
    ed.set_names(cx, before.clone());
    ed.press(cx, "end");
    ed.type_text(cx, "東");
    assert!(ed.underlined(cx).is_empty(), "half a name is none");
    ed.type_text(cx, "京");
    assert_eq!(ed.underlined(cx), found(&[(0, "東京")]));
    assert_eq!(text(cx, &m), "僕は東京", "the underline is no part of the text");

    c.page("僕", &[]);
    ed.set_names(cx, c.index());
    assert_eq!(ed.underlined(cx), found(&[(0, "僕"), (0, "東京")]), "a new page's name, in text already there");
    ed.set_names(cx, before);
    assert_eq!(ed.underlined(cx), found(&[(0, "東京")]));
}

#[gpui::test]
fn text_being_composed_shows_no_underlines_in_its_paragraph(cx: &mut TestAppContext) {
    setup(cx);
    settings(cx, |s| s.underline_every_name = true);
    let mut c = Cast::new();
    c.page("東京", &[]);
    c.page("僕", &[]);
    let m = model(cx, "東京へ\n僕は", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Vertical);
    ed.set_names(cx, c.index());
    ed.press(cx, "ctrl-end");
    ed.ime(cx, |ime, cx| ime.compose_text("とうきょう", None, cx));
    assert_eq!(ed.underlined(cx), found(&[(0, "東京")]), "the composing paragraph's 僕 waits");
    ed.ime(cx, |ime, cx| ime.commit_text("東京", cx));
    assert_eq!(ed.underlined(cx), found(&[(0, "東京"), (0, "僕"), (0, "東京")]));
    assert_eq!(text(cx, &m), "東京へ\n僕は東京");
}

#[gpui::test]
fn the_setting_hides_the_underlines(cx: &mut TestAppContext) {
    setup(cx);
    let mut c = Cast::new();
    c.page("東京", &[]);
    let m = model(cx, "東京へ", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    ed.set_names(cx, c.index());
    assert_eq!(ed.underlined(cx).len(), 1);
    settings(cx, |s| s.underline_names = false);
    assert!(ed.name_marks(cx).is_empty());
    settings(cx, |s| s.underline_names = true);
    assert_eq!(ed.underlined(cx).len(), 1);
}

#[gpui::test]
fn name_underlines_read_on_light_and_dark_paper(cx: &mut TestAppContext) {
    setup(cx);
    let mut c = Cast::new();
    c.page("東京", &[]);
    let m = model(cx, "東京へ", plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    ed.set_names(cx, c.index());
    for dark in [false, true] {
        cx.update(|cx| cx.global_mut::<EditorConfig>().set_dark(dark));
        let paper = ed.paper(cx);
        let [mark] = &ed.name_marks(cx)[..] else { panic!("one underline") };
        let near = |v: Pixels, lo: Pixels, hi: Pixels| v >= lo - px(1.0) && v <= hi + px(1.0);
        let dots: Vec<_> = ed
            .quads(cx)
            .filter(|(b, _)| {
                b.size.width <= px(2.0)
                    && near(b.left(), mark.bounds.left(), mark.bounds.right())
                    && near(b.top(), mark.bounds.top(), mark.bounds.bottom())
            })
            .filter_map(|(_, fill)| fill)
            .collect();
        assert!(dots.len() >= 4, "dark {dark}: the underline is dotted, not {dots:?}");
        for dot in dots {
            let on = paper.blend(dot);
            let contrast = contrast(on, paper);
            assert!(contrast >= 1.4, "dark {dark}: {dot:?} has a contrast of only {contrast} with the paper");
        }
    }
}

struct Wash {
    at: LineBox,
    color: gpui_kit::Hsla,
}

impl Ed {
    fn on_words(&self, cx: &mut TestAppContext, mode: WritingMode) -> (Vec<Wash>, Vec<Wash>) {
        let mut found: Vec<Wash> = self
            .quads(cx)
            .filter_map(|(b, fill)| Some(Wash { at: LineBox::new(mode, b), color: fill? }))
            .filter(|w| (6.0..300.0).contains(&(w.at.i1 - w.at.i0)) && w.at.b1 - w.at.b0 < 40.0)
            .collect();
        found.sort_by(|a, b| a.at.i0.partial_cmp(&b.at.i0).unwrap());
        found.into_iter().partition(|w| w.at.b1 - w.at.b0 > 3.0)
    }
}

#[gpui::test]
fn each_kind_of_note_is_marked_apart_on_light_and_dark_paper(cx: &mut TestAppContext) {
    use ruqoku_core::comments::{Kind, Target};
    use ruqoku_core::doc::Pos;
    setup(cx);
    page::without_notes(cx);
    let mut c = Cast::new();
    c.page("東京", &[]);
    c.page("鍵", &[]);
    let text = "東京で修正した。その鍵が伏線になる。";
    let m = model(cx, text, plain_assists());
    let at = |s: &str| {
        let a = text.find(s).unwrap();
        Pos::new(0, a)..Pos::new(0, a + s.len())
    };
    let link = Kind::Link(Target::Document(ItemId::parse("elsewhere").unwrap()));
    m.update(cx, |m, cx| {
        m.add_comment(at("修正"), Kind::REVISION, "口調".into(), cx);
        m.add_comment(at("その鍵"), link, String::new(), cx);
        m.add_comment(at("伏線"), Kind::FORESHADOWING, "後で開く".into(), cx);
    });
    let hue_apart = |a: gpui_kit::Hsla, b: gpui_kit::Hsla| {
        let d = (a.h - b.h).abs();
        d.min(1.0 - d) * 360.0
    };
    for mode in [WritingMode::Horizontal, WritingMode::Vertical] {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.set_names(cx, c.index());
        assert_eq!(ed.underlined(cx), found(&[(0, "東京")]), "{mode:?}: the name the link covers is not dotted");
        for dark in [false, true] {
            cx.update(|cx| cx.global_mut::<EditorConfig>().set_dark(dark));
            let (paper, ink) = (ed.paper(cx), glyph_ink(cx, &ed)[0].1);
            let (washes, lines) = ed.on_words(cx, mode);
            assert!(lines.is_empty(), "{mode:?} dark {dark}: no line runs beside a note's phrase");
            let [revision, link, foreshadowing] = &washes[..] else {
                panic!("{mode:?} dark {dark}: one wash per note, not {}", washes.len())
            };
            let marks = [("revision", revision), ("link", link), ("foreshadowing", foreshadowing)];
            for (i, (a, x)) in marks.iter().enumerate() {
                for (b, y) in &marks[i + 1..] {
                    let apart = hue_apart(x.color, y.color);
                    assert!(apart >= 30.0, "{mode:?} dark {dark}: {a} and {b} are only {apart}° apart");
                }
            }
            for (what, wash) in marks {
                let seen = contrast(wash.color, paper);
                assert!(seen >= 1.08, "{mode:?} dark {dark}: the {what} is only {seen:.2}:1 from the paper");
                let read = contrast(ink, wash.color);
                assert!(read >= 4.5, "{mode:?} dark {dark}: text on the {what} reads at {read:.1}:1");
            }
        }
    }
}

#[derive(Debug, PartialEq)]
enum Told {
    Pointed(Option<Meant>),
    Open(Meant),
}

impl Ed {
    fn listen_for_names(&self, cx: &mut TestAppContext) -> Events<Told> {
        let (told, sub) = self.events(cx, |ev| match ev {
            EditorEvent::Pointed(at) => Some(Told::Pointed(at.clone())),
            EditorEvent::Open(at) => Some(Told::Open(at.clone())),
            _ => None,
        });
        sub.detach();
        told
    }

    fn text_bounds(&self, cx: &mut TestAppContext, range: std::ops::Range<usize>) -> Bounds<Pixels> {
        self.ime(cx, |ime, cx| ime.handler.bounds_for_range(range, ime.window, cx).expect("the text's bounds"))
    }

    fn point(&self, cx: &mut TestAppContext, position: Point<Pixels>, button: Option<MouseButton>) {
        self.with(cx, |w, cx| {
            let ev = gpui_kit::MouseMoveEvent { position, pressed_button: button, modifiers: Modifiers::default() };
            w.dispatch_event(ev.to_platform_input(), cx);
            frame(w, cx);
        });
    }

    fn spelled(&self, cx: &mut TestAppContext, start: DocPos, end: DocPos) -> String {
        self.view.read_with(cx, |v, cx| {
            v.source(start.src).read(cx).doc().para(start.pos.para).text[start.pos.off..end.pos.off].to_string()
        })
    }

    fn name_at_caret(&self, cx: &mut TestAppContext) -> Option<NameAt> {
        self.view.update(cx, |v, cx| v.name_at_caret(cx))
    }
}

fn encloses(outer: Bounds<Pixels>, inner: Bounds<Pixels>) -> bool {
    let e = px(0.5);
    outer.left() <= inner.left() + e
        && outer.right() >= inner.right() - e
        && outer.top() <= inner.top() + e
        && outer.bottom() >= inner.bottom() - e
}

#[gpui::test]
fn resting_the_pointer_on_a_name_tells_the_owner_which_name_and_where(cx: &mut TestAppContext) {
    setup(cx);
    let mut c = Cast::new();
    let girl = c.page("転校生", &["彼女"]);
    let tokyo = c.page("東京", &[]);
    let m = model(cx, EPISODE, plain_assists());
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.set_names(cx, c.index());
        let told = ed.listen_for_names(cx);
        let name = ed.text_bounds(cx, 6..9);
        ed.point(cx, name.center(), None);
        let [Told::Pointed(Some(Meant::Name(at)))] = &told.take()[..] else { panic!("{mode:?}: one name pointed at") };
        assert_eq!(
            (ed.spelled(cx, at.start, at.end), at.pages(), at.mode),
            ("転校生".into(), vec![girl.clone()], mode)
        );
        let underline = ed.name_marks(cx).into_iter().find(|m| m.start == at.start).expect("its underline").bounds;
        assert!(encloses(at.anchor, name), "{mode:?}: {:?} leaves the name {name:?} clear", at.anchor);
        assert!(encloses(at.anchor, underline), "{mode:?}: {:?} leaves the underline {underline:?} clear", at.anchor);

        ed.point(cx, gpui_kit::point(name.left() + name.size.width / 4.0, name.top() + name.size.height / 4.0), None);
        assert!(told.take().is_empty(), "{mode:?}: moving along the name tells nothing new");
        let (plain, tokyos) = (ed.text_bounds(cx, 10..12).center(), ed.text_bounds(cx, 0..2).center());
        ed.point(cx, plain, None);
        assert_eq!(told.take(), [Told::Pointed(None)], "{mode:?}: off the name");
        ed.point(cx, tokyos, None);
        let [Told::Pointed(Some(Meant::Name(at)))] = &told.take()[..] else { panic!("{mode:?}: a name with ruby") };
        assert_eq!((ed.spelled(cx, at.start, at.end), at.pages()), ("東京".into(), vec![tokyo.clone()]));
    }
}

#[gpui::test]
fn a_link_is_meant_over_the_name_it_covers(cx: &mut TestAppContext) {
    use ruqoku_core::comments::{Kind, Target};
    use ruqoku_core::doc::Pos;
    setup(cx);
    let mut c = Cast::new();
    c.page("東京", &[]);
    c.page("鍵", &[]);
    let text = "東京で古い鍵を拾った。";
    let m = model(cx, text, plain_assists());
    let sheet = ItemId::parse("sheet").unwrap();
    let target = Target::Document(sheet);
    let (a, b) = (text.find("古い鍵").unwrap(), text.find("を拾").unwrap());
    let phrase = Pos::new(0, a)..Pos::new(0, b);
    let link = m.update(cx, |m, cx| m.add_comment(phrase, Kind::Link(target.clone()), String::new(), cx));
    let secondary = cx.update(|cx| Modifiers::secondary_key(cx));
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.set_names(cx, c.index());
        let told = ed.listen_for_names(cx);
        let key = ed.text_bounds(cx, 5..6).center();
        ed.point(cx, key, None);
        let [Told::Pointed(Some(Meant::Link(at)))] = &told.take()[..] else { panic!("{mode:?}: the link pointed at") };
        assert_eq!((&at.note, &at.target, at.start.pos.off, at.end.pos.off), (&link.id, &target, a, b), "{mode:?}");
        ed.clicks(cx, key, secondary, 1);
        assert!(matches!(&told.take()[..], [Told::Open(Meant::Link(l))] if l.target == target), "{mode:?}: followed");

        let tokyo = ed.text_bounds(cx, 0..2).center();
        ed.point(cx, tokyo, None);
        assert!(matches!(&told.take()[..], [Told::Pointed(Some(Meant::Name(_)))]), "{mode:?}: the name beside it");

        ed.select(cx, (0, 0, b), (0, 0, b));
        let meant = ed.view.update(cx, |v, cx| v.meant_at_caret(cx));
        assert!(matches!(meant, Some(Meant::Link(l)) if l.note == link.id), "{mode:?}: the caret at its end");
        ed.select(cx, (0, 0, 3), (0, 0, 3));
        let meant = ed.view.update(cx, |v, cx| v.meant_at_caret(cx));
        assert!(matches!(meant, Some(Meant::Name(_))), "{mode:?}: the caret at the name");
    }
}

#[gpui::test]
fn no_name_is_pointed_at_while_composing_dragging_or_adding_ruby(cx: &mut TestAppContext) {
    setup(cx);
    cx.update(gpui_kit::init);
    let mut c = Cast::new();
    c.page("転校生", &[]);
    let m = model(cx, EPISODE, plain_assists());
    let ed = open(cx, std::slice::from_ref(&m), WritingMode::Horizontal);
    ed.set_names(cx, c.index());
    let told = ed.listen_for_names(cx);
    let (name, plain) = (ed.text_bounds(cx, 6..9).center(), ed.text_bounds(cx, 10..12).center());

    ed.press(cx, "ctrl-end");
    ed.ime(cx, |ime, cx| ime.compose_text("あ", None, cx));
    ed.point(cx, name, None);
    assert!(told.take().is_empty(), "while text is composed");
    ed.ime(cx, |ime, cx| ime.commit_text("あ", cx));
    ed.point(cx, name, None);
    assert!(matches!(&told.take()[..], [Told::Pointed(Some(_))]), "once it is committed");
    ed.point(cx, plain, None);
    told.take();

    ed.with(cx, |w, cx| {
        let down = MouseDownEvent {
            button: MouseButton::Left,
            position: plain,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        };
        w.dispatch_event(down.to_platform_input(), cx);
        frame(w, cx);
    });
    ed.point(cx, name, Some(MouseButton::Left));
    assert!(told.take().is_empty(), "while a selection is dragged");
    ed.with(cx, |w, cx| {
        let up =
            MouseUpEvent { button: MouseButton::Left, position: name, modifiers: Modifiers::default(), click_count: 1 };
        w.dispatch_event(up.to_platform_input(), cx);
        frame(w, cx);
    });
    ed.point(cx, plain, None);
    told.take();

    ed.select(cx, (0, 1, 3), (0, 1, 9));
    ed.press(cx, "ctrl-r");
    ed.point(cx, name, None);
    assert!(told.take().is_empty(), "while the ruby box is open");
    ed.press(cx, "escape");
    ed.point(cx, name + gpui_kit::point(px(1.0), px(0.0)), None);
    assert!(matches!(&told.take()[..], [Told::Pointed(Some(_))]), "once it is closed");
}

#[gpui::test]
fn a_secondary_click_on_a_name_asks_for_its_page_and_leaves_the_caret(cx: &mut TestAppContext) {
    setup(cx);
    let mut c = Cast::new();
    let girl = c.page("転校生", &[]);
    let m = model(cx, EPISODE, plain_assists());
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.set_names(cx, c.index());
        let told = ed.listen_for_names(cx);
        let secondary = cx.update(|cx| Modifiers::secondary_key(cx));
        let name = ed.text_bounds(cx, 6..9).center();
        ed.select(cx, (0, 1, 3), (0, 1, 3));
        ed.clicks(cx, name, secondary, 1);
        let [Told::Open(Meant::Name(at))] = &told.take()[..] else { panic!("{mode:?}: the page asked for") };
        assert_eq!((ed.spelled(cx, at.start, at.end), at.pages()), ("転校生".into(), vec![girl.clone()]));
        assert_eq!(ed.caret(cx), (1, 3), "{mode:?}: the caret stays where it was");

        ed.click(cx, name);
        assert!(told.take().is_empty(), "{mode:?}: a plain click asks for nothing");
        let (para, off) = ed.caret(cx);
        assert!(para == 0 && (18..=27).contains(&off), "{mode:?}: a plain click places the caret, at {off}");

        settings(cx, |s| s.underline_names = false);
        ed.with(cx, frame);
        ed.point(cx, name + gpui_kit::point(px(1.0), px(1.0)), None);
        ed.select(cx, (0, 1, 3), (0, 1, 3));
        ed.clicks(cx, name, secondary, 1);
        assert!(told.take().is_empty(), "{mode:?}: with the underlines hidden, the pointer means no name");
        assert_eq!(ed.caret(cx).0, 0, "{mode:?}: and the click places the caret");
        settings(cx, |s| s.underline_names = true);
    }
}

#[gpui::test]
fn the_name_at_the_caret_is_found_whether_underlined_or_not(cx: &mut TestAppContext) {
    setup(cx);
    cx.update(gpui_kit::init);
    let mut c = Cast::new();
    let hirota = c.page("広田", &["先生"]);
    let teacher = c.page("先生", &[]);
    let m = model(cx, "僕は先生に会った。", plain_assists());
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.set_names(cx, c.index());
        ed.select(cx, (0, 0, 9), (0, 0, 9));
        let at = ed.name_at_caret(cx).expect("the name the caret is in");
        assert_eq!(ed.spelled(cx, at.start, at.end), "先生");
        assert_eq!(at.pages(), [teacher.clone(), hirota.clone()], "the page titled so first");
        let (caret, a) = (ed.caret_rect(cx), at.anchor);
        let at_caret = match mode {
            WritingMode::Horizontal => {
                (a.left() - caret.left()).abs() < px(1.5) && a.top() <= caret.top() && a.bottom() >= caret.bottom()
            }
            WritingMode::Vertical => {
                (a.top() - caret.top()).abs() < px(1.5) && a.left() <= caret.left() && a.right() >= caret.right()
            }
        };
        assert!(at_caret, "{mode:?}: {a:?} is not across the line at the caret {caret:?}");

        for (off, what) in [(6, "just before"), (12, "just after")] {
            ed.select(cx, (0, 0, off), (0, 0, off));
            assert!(ed.name_at_caret(cx).is_some(), "{mode:?}: the caret {what} the name");
        }
        ed.select(cx, (0, 0, 3), (0, 0, 3));
        assert_eq!(ed.name_at_caret(cx), None, "{mode:?}: away from any name");

        settings(cx, |s| s.underline_names = false);
        ed.select(cx, (0, 0, 9), (0, 0, 9));
        assert!(ed.name_at_caret(cx).is_some(), "{mode:?}: with the underlines hidden");
        settings(cx, |s| s.underline_names = true);
        ed.ime(cx, |ime, cx| ime.compose_text("あ", None, cx));
        assert_eq!(ed.name_at_caret(cx), None, "{mode:?}: while text is composed");
        ed.ime(cx, |ime, cx| ime.commit_text("", cx));
        ed.select(cx, (0, 0, 6), (0, 0, 12));
        ed.press(cx, "ctrl-r");
        assert_eq!(ed.name_at_caret(cx), None, "{mode:?}: while the ruby box is open");
        ed.press(cx, "escape");
        assert!(ed.name_at_caret(cx).is_some(), "{mode:?}: once it is closed");
    }
}

struct BesideAnother {
    editor: Entity<EditorView>,
    other: gpui_kit::FocusHandle,
}

impl gpui_kit::Render for BesideAnother {
    fn render(&mut self, _: &mut Window, _: &mut gpui_kit::Context<Self>) -> impl gpui_kit::IntoElement {
        use gpui_kit::prelude::*;
        gpui_kit::div()
            .size_full()
            .child(self.editor.clone())
            .child(gpui_kit::div().absolute().size(px(1.0)).track_focus(&self.other))
    }
}

#[gpui::test]
fn tab_in_the_ruby_box_leaves_the_text_and_the_reading(cx: &mut TestAppContext) {
    setup(cx);
    cx.update(gpui_kit::init);
    let m = model(cx, "東京から来た。", plain_assists());
    let slot = Rc::new(RefCell::new(None));
    let put = slot.clone();
    let docs = vec![m.clone()];
    let handle = cx.open_window(size(px(SIZE.0), px(SIZE.1)), move |window, cx| {
        let editor = cx.new(|cx| EditorView::with_sources(docs, WritingMode::Horizontal, window, cx));
        *put.borrow_mut() = Some(editor.clone());
        let other = cx.focus_handle().tab_stop(true);
        let host = cx.new(|_| BesideAnother { editor, other });
        gpui_kit::base::Root::new(host, window, cx)
    });
    let view: Entity<EditorView> = slot.borrow_mut().take().expect("the editor");
    let ed = Ed { window: handle.into(), view };
    ed.with(cx, |w, cx| {
        // Focus events, which close the box when it loses the keyboard,
        // reach views only in the active window.
        w.activate_window();
        ed.view.read(cx).focus_handle(cx).focus(w, cx);
        frame(w, cx);
    });

    ed.select(cx, (0, 0, 0), (0, 0, "東京".len()));
    ed.press(cx, "ctrl-r");
    ed.type_text(cx, "とう");
    gpui_kit::VisualTestContext::from_window(ed.window, cx).deactivate_window();
    ed.with(cx, |w, cx| {
        w.activate_window();
        frame(w, cx);
    });
    ed.press(cx, "tab");
    ed.type_text(cx, "きょ");
    ed.press(cx, "shift-tab");
    assert_eq!(text(cx, &m), "東京から来た。", "the text is as it was");
    ed.type_text(cx, "う");
    ed.press(cx, "enter");
    assert_eq!(text(cx, &m), "東京から来た。");
    let written = m.read_with(cx, |m, _| notation::write_document(m.doc()));
    assert!(written.contains("《とうきょう》"), "the reading typed before and after the keys: {written}");

    ed.press(cx, "ctrl-end ctrl-shift-left ctrl-alt-m");
    m.update(cx, |m, cx| m.reset(notation::read_document("大阪"), cx));
    ed.press(cx, "escape");
    assert!(ed.dsel(cx).1.2 <= "大阪".len());
    ed.press(cx, "ctrl-a ctrl-r");
    ed.type_text(cx, "おおさか");
    m.update(cx, |m, cx| m.reset(notation::read_document("京"), cx));
    ed.press(cx, "enter escape");
    assert_eq!(m.read_with(cx, |m, _| notation::write_document(m.doc())).trim_end(), "京");
}

#[gpui::test]
fn the_name_is_told_again_once_the_pointer_moves_after_a_click(cx: &mut TestAppContext) {
    setup(cx);
    let mut c = Cast::new();
    c.page("転校生", &[]);
    let m = model(cx, EPISODE, plain_assists());
    let secondary = cx.update(|cx| Modifiers::secondary_key(cx));
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.set_names(cx, c.index());
        let told = ed.listen_for_names(cx);
        let name = ed.text_bounds(cx, 6..9).center();
        ed.point(cx, name, None);
        assert!(matches!(&told.take()[..], [Told::Pointed(Some(Meant::Name(_)))]), "{mode:?}: the name");
        ed.press(cx, "escape");
        ed.point(cx, name, None);
        assert!(told.take().is_empty(), "{mode:?}: a key that moves nothing leaves the name told");

        ed.click(cx, name);
        ed.point(cx, name, None);
        ed.press(cx, "right");
        ed.point(cx, name, None);
        assert!(told.take().is_empty(), "{mode:?}: a pointer that has not moved tells nothing");
        ed.point(cx, name + gpui_kit::point(px(1.0), px(1.0)), None);
        assert!(matches!(&told.take()[..], [Told::Pointed(Some(Meant::Name(_)))]), "{mode:?}: moved, it does");

        let other = doc_model(cx, "other", "", "雨の日は静かだ。", plain_assists());
        ed.with(cx, |w, cx| {
            ed.view.update(cx, |v, cx| v.set_sources(vec![other], cx));
            let (button, position, modifiers) = (MouseButton::Left, name, secondary);
            let down = MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false };
            w.dispatch_event(down.to_platform_input(), cx);
            w.dispatch_event(MouseUpEvent { button, position, modifiers, click_count: 1 }.to_platform_input(), cx);
            frame(w, cx);
        });
        assert!(told.take().is_empty(), "{mode:?}: the marks of the documents shown before lead nowhere");
    }
}

#[gpui::test]
fn a_shifted_or_doubled_secondary_click_on_a_name_opens_it_at_most_once(cx: &mut TestAppContext) {
    setup(cx);
    let mut c = Cast::new();
    c.page("転校生", &[]);
    let m = model(cx, EPISODE, plain_assists());
    let secondary = cx.update(|cx| Modifiers::secondary_key(cx));
    for mode in MODES {
        let ed = open(cx, std::slice::from_ref(&m), mode);
        ed.set_names(cx, c.index());
        let told = ed.listen_for_names(cx);
        let name = ed.text_bounds(cx, 6..9).center();

        ed.select(cx, (0, 1, 3), (0, 1, 3));
        ed.clicks(cx, name, Modifiers { shift: true, ..secondary }, 1);
        assert!(told.take().is_empty(), "{mode:?}: with Shift nothing opens");
        let (anchor, head) = ed.sel(cx);
        assert_eq!((anchor, head.0), ((1, 3), 0), "{mode:?}: the selection reaches the click");

        ed.select(cx, (0, 1, 3), (0, 1, 3));
        ed.clicks(cx, name, secondary, 2);
        assert!(matches!(&told.take()[..], [Told::Open(Meant::Name(_))]), "{mode:?}: opened once");
        assert_eq!(ed.sel(cx), ((1, 3), (1, 3)), "{mode:?}: and no word is selected");
    }
}
