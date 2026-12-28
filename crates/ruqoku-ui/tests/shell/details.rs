use super::*;
use gpui_kit::{EntityInputHandler, ExternalPaths, FileDropEvent, VisualTestContext};
use ruqoku_core::memos::{self, MemoRef};
use ruqoku_core::project::{CustomFieldType, CustomValue};
use ruqoku_core::save_queue::{Failure, WriteError};
use ruqoku_core::workspace::InspectorTab;
use ruqoku_ui::inspector::Inspector;

fn inspector(cx: &mut TestAppContext, win: &Win) -> Entity<Inspector> {
    win.ws.read_with(cx, |ws, _| ws.inspector().clone())
}

pub(super) fn wide(cx: &mut TestAppContext, f: &Fixture) -> Win {
    let win = open_sized(cx, &f.root, size(px(1440.0), px(1000.0)));
    VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.open_item(cx, &f.a);
    win.settle(cx);
    win
}

fn with_memo(cx: &mut TestAppContext, words: &str) -> (Fixture, Win) {
    setup(cx);
    let f = fixture();
    let win = wide(cx, &f);
    write_memo(cx, &win, words);
    (f, win)
}

pub(super) fn write_memo(cx: &mut TestAppContext, win: &Win, words: &str) {
    win.click_on(cx, "add-memo");
    win.type_text(cx, words);
    win.settle(cx);
}

fn notes_of(cx: &mut TestAppContext, win: &Win, id: &ItemId) -> String {
    win.project(cx).read_with(cx, |p, _| p.project().plain_file(id, TextKind::Notes).read().unwrap())
}

fn drop_picture(cx: &mut TestAppContext, win: &Win, path: &Path, selector: &'static str) {
    drop_files(cx, win, vec![path.to_path_buf()], selector);
    win.settle(cx);
}

fn drop_files(cx: &mut TestAppContext, win: &Win, paths: Vec<PathBuf>, selector: &'static str) {
    let paths = ExternalPaths(paths.into_iter().collect());
    let position = win.bounds_of(cx, selector).center();
    win.point_at(cx, position.x.as_f32(), position.y.as_f32());
    win.with(cx, |w, cx| {
        for event in [
            FileDropEvent::Entered { position, paths },
            FileDropEvent::Pending { position },
            FileDropEvent::Submit { position },
        ] {
            w.dispatch_event(event.to_platform_input(), cx);
            frame(w, cx);
        }
    });
}

fn saved_to_close(cx: &mut TestAppContext, f: &Fixture, win: &Win) -> Project {
    let saved = win.with(cx, |w, cx| win.ws.update(cx, |ws, cx| ws.prepare_close(w, cx)));
    cx.foreground_executor().block_test(saved).unwrap();
    Project::open_unlocked(&f.root, Lang::En).unwrap()
}

pub(super) fn carry(cx: &mut TestAppContext, win: &Win, from: Point<Pixels>, to: Point<Pixels>) {
    win.with(cx, |w, cx| left_down(w, cx, from, 1));
    for position in [from + point(px(0.0), px(8.0)), to] {
        win.with(cx, |w, cx| drag_to(w, cx, position));
        win.settle(cx);
    }
}

pub(super) fn let_go(cx: &mut TestAppContext, win: &Win, position: Point<Pixels>) {
    win.with(cx, |w, cx| left_up(w, cx, position, 1));
    win.settle(cx);
}

pub(super) fn hold(cx: &mut TestAppContext, win: &Win, strip: &'static str) -> Point<Pixels> {
    let strip = win.bounds_of(cx, strip);
    point(strip.left() + px(12.0), strip.center().y)
}

pub(super) fn same(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    let near = |a: Pixels, b: Pixels| (a.as_f32() - b.as_f32()).abs() < 1.0;
    near(a.left(), b.left()) && near(a.top(), b.top()) && near(a.right(), b.right()) && near(a.bottom(), b.bottom())
}

fn caret_box(cx: &mut TestAppContext, win: &Win) -> Bounds<Pixels> {
    let pane = win.pane(cx, 0);
    let page = pane.read_with(cx, |p, cx| p.editor().expect("a document").read(cx).page_box());
    page.expect("a painted page").caret.expect("a caret in view")
}

pub(super) fn set_mode(cx: &mut TestAppContext, win: &Win, mode: WritingMode) {
    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().cloned()).expect("a document");
    editor.update(cx, |e, cx| e.set_mode(mode, cx));
    win.settle(cx);
}

pub(super) fn focus_on(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) {
    for _ in 0..200 {
        cx.update_window(window, |_, w, cx| {
            w.focus_next(cx);
            frame(w, cx);
        })
        .unwrap();
        if focused_is(cx, window, label) {
            return;
        }
    }
    panic!("{label} can't be reached by the keyboard");
}

pub(super) fn focused_is(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) -> bool {
    has_keys(cx, window, "gpui_focus", label)
}

/// Whether what the accessibility tree has as `place` is called `label`: the
/// control with the keys is there as `gpui_focus`, and the row of a menu that
/// they are on as `active_descendant_focus`.
pub(super) fn has_keys(cx: &mut TestAppContext, window: AnyWindowHandle, place: &str, label: &str) -> bool {
    let tree = cx.update_window(window, |_, w, cx| {
        frame(w, cx);
        w.debug_a11y_tree_json()
    });
    let tree = tree.unwrap().expect("a tree");
    let Some((_, rest)) = tree.split_once(&format!("\"{place}\": \"")) else { return false };
    let id = rest.split('"').next().unwrap_or_default();
    let Some((_, node)) = tree.split_once(&format!("\n    \"{id}\": {{")) else { return false };
    node.split("\n    }").next().unwrap_or_default().contains(&format!("\"{label}\""))
}

#[gpui::test]
fn a_memo_on_the_page_stays_as_documents_change_and_takes_dropped_pictures(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let root = win.manuscript(cx);
    let inspector = inspector(cx, &win);
    win.open_item(cx, &f.b);
    win.settle(cx);
    assert!(win.shown(cx, "inspector-pickers"));
    assert!(win.shown(cx, "inspector-metadata"));
    win.with(cx, |w, cx| inspector.update(cx, |i, cx| i.set_items(vec![root.clone()], w, cx)));
    win.settle(cx);
    assert_eq!(win.inspected(cx), [root.clone()]);
    assert!(!win.shown(cx, "inspector-pickers"));
    assert!(!win.shown(cx, "inspector-metadata"));
    write_memo(cx, &win, "原稿");
    let path = f.root.join("map.png");
    let bytes = png(45, 35);
    fs::write(&path, &bytes).unwrap();
    drop_picture(cx, &win, &path, "memo-0");
    assert!(win.shown(cx, "memo-image"), "{:?} {:?}", notes_of(cx, &win, &root), win.notice_texts(cx));
    fs::remove_file(path).unwrap();

    let body = win.bounds_of(cx, "pane-editor-body");
    let low = point(body.center().x, body.bottom() - px(330.0));
    let grip = win.bounds_of(cx, "memo-grip").center();
    carry(cx, &win, grip, low);
    assert!(win.shown(cx, "memo-held"), "it is seen in the hand");
    let_go(cx, &win, low);
    assert!(!win.shown(cx, "memo-held"));
    assert!(win.shown(cx, "slip-0") && win.shown(cx, "memo-image"));
    assert!(win.shown(cx, "memo-home"), "its card says where it is");

    let input = inspector.read_with(cx, |i, _| i.notes_input().expect("first memo").clone());
    write_memo(cx, &win, "別のメモ");
    win.with(cx, |w, cx| w.dispatch_action(cx.build_action("ruqoku::ToggleInspector", None).unwrap(), cx));
    win.settle(cx);
    assert!(!win.shown(cx, "inspector"));
    win.open_item(cx, &f.a);
    win.settle(cx);
    assert!(win.shown(cx, "slip-0") && win.shown(cx, "memo-image"));
    win.focus_input(cx, &input);
    win.press(cx, "end");
    win.type_text(cx, "。");
    win.settle(cx);

    let (slip, image) = (win.bounds_of(cx, "slip-0"), win.bounds_of(cx, "memo-image"));
    let from = hold(cx, &win, "memo-strip-0");
    let to = from + point(px(16.0), px(-60.0));
    carry(cx, &win, from, to);
    let (held, picture) = (win.bounds_of(cx, "memo-held"), win.bounds_of(cx, "memo-image"));
    let moved = |now: Bounds<Pixels>, was: Bounds<Pixels>| (now.left() - was.left()).as_f32();
    assert!((moved(held, slip) - 16.0).abs() < 1.0, "the slip moves before the button is let go");
    assert!((moved(picture, image) - 16.0).abs() < 1.0, "with its picture");
    assert!(held.top() < slip.top());
    let_go(cx, &win, to);
    let lying = win.bounds_of(cx, "slip-0");
    assert!(same(lying, held), "it stays where it was held: {held:?}, {lying:?}");

    let from = hold(cx, &win, "memo-strip-0");
    let to = from + point(px(60.0), px(40.0));
    carry(cx, &win, from, to);
    win.press(cx, "escape");
    win.settle(cx);
    let_go(cx, &win, to);
    assert!(same(win.bounds_of(cx, "slip-0"), lying), "Esc puts it back");

    win.click_on(cx, "slip-home-0");
    win.settle(cx);
    assert!(!win.shown(cx, "slip-0"));
    assert!(win.ws.read_with(cx, |ws, _| ws.memos_out().is_empty()));
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let text = p.plain_file(&root, TextKind::Notes).read().unwrap();
    let parts: Vec<_> = text.split(memos::SEPARATOR).map(memos::parse).collect();
    assert_eq!(parts[0].text, "原稿。");
    assert_eq!(parts[1].text, "別のメモ");
    assert_eq!(p.memo_image(&parts[0].images[0]).read().unwrap(), bytes);
}

#[gpui::test]
fn a_memo_tucked_into_the_band_is_read_there_and_taken_out_again(cx: &mut TestAppContext) {
    let (_f, win) = with_memo(cx, "石段は百十八段");
    win.click_on(cx, "memo-menu");
    win.settle(cx);
    win.choose_from_menu(cx, &["Put on the page"]);
    win.settle(cx);
    let lying = win.bounds_of(cx, "slip-0");

    win.click_on(cx, "slip-tuck-0");
    win.settle(cx);
    assert!(!win.shown(cx, "slip-0"));
    let (end, band) = (win.bounds_of(cx, "memo-end-0"), win.bounds_of(cx, "band"));
    assert!(end.bottom() <= band.top() + px(1.0), "{end:?} stands on the band's edge, {band:?}");
    assert!(!win.shown(cx, "memo-peek"));
    win.point_at(cx, end.center().x.as_f32(), end.center().y.as_f32());
    win.settle(cx);
    let peek = win.bounds_of(cx, "memo-peek");
    assert!(peek.bottom() <= win.bounds_of(cx, "memo-end-0").top() + px(1.0), "all of it shows over its end");
    win.point_at(cx, 700.0, 300.0);
    win.settle(cx);
    assert!(!win.shown(cx, "memo-peek"), "gone with the pointer");

    win.click_on(cx, "memo-end-0");
    win.settle(cx);
    assert!(!win.shown(cx, "memo-end-0"));
    assert!(same(win.bounds_of(cx, "slip-0"), lying), "it goes back to where it lay");
    win.click_on(cx, "memo-home");
    win.settle(cx);
    assert!(!win.shown(cx, "slip-0") && win.shown(cx, "memo-menu"), "home, to be written on in its card");
    win.close(cx);
}

#[gpui::test]
fn a_memo_is_dragged_between_its_three_places(cx: &mut TestAppContext) {
    let (_f, win) = with_memo(cx, "石段は百十八段");
    let page = win.bounds_of(cx, "pane-editor-body").center();
    let grip = win.bounds_of(cx, "memo-grip").center();
    carry(cx, &win, grip, page);
    assert!(win.shown(cx, "memo-place"), "the band has a place for it");
    let_go(cx, &win, page);
    assert!(win.shown(cx, "slip-0") && !win.shown(cx, "memo-place"));

    let band = win.bounds_of(cx, "band").center();
    let from = hold(cx, &win, "memo-strip-0");
    carry(cx, &win, from, band);
    let_go(cx, &win, band);
    assert!(win.shown(cx, "memo-end-0") && !win.shown(cx, "slip-0"));

    let details = win.bounds_of(cx, "inspector").center();
    let end = win.bounds_of(cx, "memo-end-0").center();
    carry(cx, &win, end, details);
    let_go(cx, &win, details);
    assert!(!win.shown(cx, "memo-end-0") && win.shown(cx, "memo-menu"));
    assert!(win.ws.read_with(cx, |ws, _| ws.memos_out().is_empty()));
    win.close(cx);
}

fn undo_deletion(cx: &mut TestAppContext, win: &Win, nth: u64) {
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    let undo = NoticeAction::UndoMemo(nth);
    let offered = notices.read_with(cx, |n, _| n.list().iter().any(|n| n.action.as_ref() == Some(&undo)));
    assert!(offered, "the notice offers Undo");
    notices.update(cx, |_, cx| cx.emit(NoticeEvent::Action(undo)));
    win.settle(cx);
}

#[gpui::test]
fn the_only_memo_of_a_document_comes_back_alone_after_another_was_deleted(cx: &mut TestAppContext) {
    let (f, win) = with_memo(cx, "一枚目");
    for (id, words) in [(&f.a, None), (&f.b, Some("二枚目"))] {
        win.open_item(cx, id);
        win.settle(cx);
        if let Some(words) = words {
            write_memo(cx, &win, words);
        }
        win.ws(cx, |ws, w, cx| ws.show_memo(id.clone(), 0, w, cx));
        win.settle(cx);
        let strip = hold(cx, &win, "memo-strip-0");
        win.right_click_at(cx, strip);
        win.choose_from_menu(cx, &["Tuck into the band", "Back to Details", "Add images…", "Delete"]);
        win.settle(cx);
        assert!(!win.shown(cx, "slip-0"));
        assert_eq!(notes_of(cx, &win, id), "");
    }
    undo_deletion(cx, &win, 1);
    assert!(win.shown(cx, "slip-0"));
    assert_eq!(notes_of(cx, &win, &f.a), "一枚目", "with no empty memo after it");
    assert_eq!(notes_of(cx, &win, &f.b), "");
    win.close(cx);
}

fn delete_first_memo(cx: &mut TestAppContext, win: &Win, id: &ItemId) {
    win.ws(cx, |ws, w, cx| ws.show_memo(id.clone(), 0, w, cx));
    win.settle(cx);
    let strip = hold(cx, win, "memo-strip-0");
    win.right_click_at(cx, strip);
    win.choose_from_menu(cx, &["Tuck into the band", "Back to Details", "Add images…", "Delete"]);
    win.settle(cx);
}

fn with_deleted_memos(cx: &mut TestAppContext) -> (Fixture, Win) {
    let (f, win) = with_memo(cx, "一枚目");
    delete_first_memo(cx, &win, &f.a);
    win.open_item(cx, &f.b);
    win.settle(cx);
    write_memo(cx, &win, "二枚目");
    delete_first_memo(cx, &win, &f.b);
    win.flush(cx);
    (f, win)
}

#[gpui::test]
fn undo_stays_until_a_deleted_memo_is_back(cx: &mut TestAppContext) {
    let (f, win) = with_deleted_memos(cx);
    let notes = attachments(&f, &f.a).join("notes.txt");
    fs::create_dir_all(&notes).unwrap();
    undo_deletion(cx, &win, 1);
    assert!(!win.shown(cx, "slip-0"));
    let failed = cx.update(|cx| cx.t("memo.not_restored"));
    assert!(win.notice_texts(cx).contains(&failed), "{:?}", win.notice_texts(cx));

    fs::remove_dir(&notes).unwrap();
    undo_deletion(cx, &win, 1);
    assert!(win.shown(cx, "slip-0"));
    assert_eq!(notes_of(cx, &win, &f.a), "一枚目");
    win.close(cx);
}

#[gpui::test]
fn closing_tells_of_a_memo_that_could_not_go_back_and_tries_again(cx: &mut TestAppContext) {
    let (f, win) = with_deleted_memos(cx);
    let notes = win.project(cx).read_with(cx, |m, _| m.project().content_path(&f.a, TextKind::Notes));
    fs::create_dir_all(&notes).unwrap();
    undo_deletion(cx, &win, 1);
    let saved = win.with(cx, |w, cx| win.ws.update(cx, |ws, cx| ws.prepare_close(w, cx)));
    let lost = cx.foreground_executor().block_test(saved).unwrap_err();
    assert_eq!(lost, [Failure { path: notes.clone(), error: WriteError::NotRestored }]);
    let failed = cx.update(|cx| cx.t("memo.not_restored"));
    assert_eq!(win.notice_texts(cx).iter().filter(|text| **text == failed).count(), 1, "it says so once");

    fs::remove_dir(&notes).unwrap();
    let p = saved_to_close(cx, &f, &win);
    assert_eq!(p.plain_file(&f.a, TextKind::Notes).read().unwrap(), "一枚目");
    win.close(cx);
}

#[gpui::test]
fn a_memo_on_its_way_back_is_waited_for_when_the_window_closes(cx: &mut TestAppContext) {
    let (f, win) = with_deleted_memos(cx);
    let notices = win.ws.read_with(cx, |ws, _| ws.notices().clone());
    notices.update(cx, |_, cx| cx.emit(NoticeEvent::Action(NoticeAction::UndoMemo(1))));
    let p = saved_to_close(cx, &f, &win);
    assert_eq!(p.plain_file(&f.a, TextKind::Notes).read().unwrap(), "一枚目");
    win.close(cx);
}

#[gpui::test]
fn memos_deleted_one_after_another_come_back_in_their_order(cx: &mut TestAppContext) {
    let (f, win) = with_memo(cx, "一枚目");
    write_memo(cx, &win, "二枚目");
    write_memo(cx, &win, "三枚目");
    delete_first_memo(cx, &win, &f.a);
    delete_first_memo(cx, &win, &f.a);
    assert_eq!(notes_of(cx, &win, &f.a), "三枚目");
    undo_deletion(cx, &win, 1);
    undo_deletion(cx, &win, 2);
    assert_eq!(notes_of(cx, &win, &f.a), ["一枚目", "二枚目", "三枚目"].join(memos::SEPARATOR));
    let mut out = win.ws.read_with(cx, |ws, _| ws.memos_out().iter().map(|o| o.memo.index).collect::<Vec<_>>());
    out.sort();
    assert_eq!(out, [0, 1], "each slip is that of its own memo");
    win.close(cx);
}

#[gpui::test]
fn pictures_dropped_on_a_memo_are_waited_for_when_the_window_closes(cx: &mut TestAppContext) {
    let (f, win) = with_memo(cx, "見取り図");
    let file = |n: u32| {
        let path = f.root.join(format!("plan{n}.png"));
        fs::write(&path, png(40 + n, 35)).unwrap();
        path
    };
    let paths = (0..4).map(file).collect();
    drop_files(cx, &win, paths, "memo-0");
    let p = saved_to_close(cx, &f, &win);
    let text = p.plain_file(&f.a, TextKind::Notes).read().unwrap();
    assert_eq!(memos::parse(&text).images.len(), 4, "{text}");
    win.close(cx);
}

fn merging(cx: &mut TestAppContext) -> (Fixture, Win) {
    setup(cx);
    let f = fixture();
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    p.save_plain(&f.a, TextKind::Notes, "石段");
    p.save_plain(&f.b, TextKind::Notes, "踊り場");
    p.queue().flush(Duration::from_secs(5)).unwrap();
    drop(p);
    let win = wide(cx, &f);
    let input = inspector(cx, &win).read_with(cx, |i, _| i.notes_input().expect("first memo").clone());
    win.focus_input(cx, &input);
    win.press(cx, "end");
    let both = vec![f.a.clone(), f.b.clone()];
    win.tree(cx).update(cx, |_, cx| cx.emit(TreeEvent::Run(TreeCommand::Merge, both)));
    (f, win)
}

#[gpui::test]
fn a_merge_keeps_what_is_written_on_a_memo_while_it_reads(cx: &mut TestAppContext) {
    let (f, win) = merging(cx);
    win.type_text(cx, "は百十八段");
    win.settle(cx);
    assert_eq!(notes_of(cx, &win, &f.a), "石段は百十八段\n\n踊り場");
    win.close(cx);
}

#[gpui::test]
fn a_merge_keeps_both_memos_while_one_is_being_composed(cx: &mut TestAppContext) {
    let (f, win) = merging(cx);
    let input = inspector(cx, &win).read_with(cx, |i, _| i.notes_input().expect("first memo").clone());
    win.with(cx, |w, cx| {
        input.update(cx, |s, cx| s.replace_and_mark_text_in_range(None, "は", None, w, cx));
    });
    assert!(input.read_with(cx, |s, _| s.is_composing()));
    win.settle(cx);
    assert_eq!(notes_of(cx, &win, &f.a), "石段は\n\n踊り場");
    win.project(cx).update(cx, |m, cx| m.undo_tree(false, cx)).unwrap().unwrap();
    win.settle(cx);
    assert_eq!(notes_of(cx, &win, &f.a), "石段は");
    assert_eq!(notes_of(cx, &win, &f.b), "踊り場");
    win.close(cx);
}

#[gpui::test]
fn a_merge_joins_the_notes_as_they_are_by_then(cx: &mut TestAppContext) {
    let (f, win) = merging(cx);
    let project = win.project(cx);
    let mut last = 0;
    while !project.read_with(cx, |m, _| m.project().in_trash(&f.b)) {
        last += 1;
        assert!(last < 10_000, "the merge is never made");
        project.update(cx, |m, cx| m.save_plain(&f.b, TextKind::Notes, &format!("踊り場{last}"), cx));
        cx.executor().tick();
    }
    win.settle(cx);
    assert_eq!(notes_of(cx, &win, &f.a), format!("石段\n\n踊り場{last}"));
    win.close(cx);
}

#[gpui::test]
fn a_merge_is_waited_for_when_the_window_closes(cx: &mut TestAppContext) {
    let (f, win) = merging(cx);
    let p = saved_to_close(cx, &f, &win);
    assert!(p.in_trash(&f.b));
    assert_eq!(p.plain_file(&f.a, TextKind::Notes).read().unwrap(), "石段\n\n踊り場");
    win.close(cx);
}

#[gpui::test]
fn a_merge_is_a_change_from_when_it_begins_to_read(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = wide(cx, &f);
    let asked = |cx: &mut TestAppContext| win.ws.read_with(cx, |ws, cx| ws.queue(cx).submission_generation());
    let before = asked(cx);
    let both = vec![f.a.clone(), f.b.clone()];
    win.tree(cx).update(cx, |_, cx| cx.emit(TreeEvent::Run(TreeCommand::Merge, both)));
    assert!(!win.project(cx).read_with(cx, |m, _| m.project().in_trash(&f.b)), "it is still reading");
    assert_ne!(asked(cx), before);
    win.settle(cx);
    win.close(cx);
}

#[gpui::test]
fn what_is_being_typed_is_saved_when_the_window_closes(cx: &mut TestAppContext) {
    let (f, _, _) = plant(cx);
    let win = wide(cx, &f);
    let place = win.project(cx).update(cx, |m, cx| {
        m.values(cx, |p| p.add_custom_field("Place", CustomFieldType::Text)).unwrap()
    });
    win.settle(cx);
    let input = inspector(cx, &win).read_with(cx, |i, _| i.custom_input(&place).unwrap());
    win.focus_input(cx, &input);
    win.with(cx, |w, cx| input.update(cx, |s, cx| s.set_value("踊り場", w, cx)));
    let p = saved_to_close(cx, &f, &win);
    let field = p.manifest().custom_field(&place).unwrap();
    assert_eq!(p.item(&f.a).unwrap().custom_value(field), Some(CustomValue::Text("踊り場".into())));

    let input = inspector(cx, &win).read_with(cx, |i, _| i.target_chars_input().clone());
    win.focus_input(cx, &input);
    win.with(cx, |w, cx| input.update(cx, |s, cx| s.set_value("3000", w, cx)));
    let p = saved_to_close(cx, &f, &win);
    assert_eq!(p.item(&f.a).unwrap().target.map(|t| t.chars()), Some(3000));

    win.focus_tree(cx);
    win.press(cx, "f2");
    win.type_text(cx, "序章");
    let p = saved_to_close(cx, &f, &win);
    assert_eq!(p.item(&f.a).unwrap().title, "序章", "in the list");
    win.press(cx, "secondary-shift-p");
    assert!(win.ws.read_with(cx, |ws, _| ws.finder().is_some()), "should the window stay, the shortcuts work");
    win.press(cx, "escape");
    win.settle(cx);

    let pane = win.pane(cx, 0);
    win.with(cx, |w, cx| pane.update(cx, |p, cx| p.edit_title(w, cx)));
    win.settle(cx);
    win.type_text(cx, "終章");
    let p = saved_to_close(cx, &f, &win);
    assert_eq!(p.item(&f.a).unwrap().title, "終章", "in the toolbar");

    win.ws(cx, |ws, w, cx| ws.inspector().update(cx, |i, cx| i.set_tab(InspectorTab::Comments, w, cx)));
    win.settle(cx);
    win.click_on(cx, "comment-menu-0");
    win.settle(cx);
    win.choose_from_menu(cx, &["Edit note"]);
    win.settle(cx);
    win.type_text(cx, "雨の匂い");
    let p = saved_to_close(cx, &f, &win);
    assert_eq!(p.comments_file(&f.a).read().unwrap()[0].body, "雨の匂い");
    win.close(cx);
}

#[gpui::test]
fn a_composition_on_a_memo_is_saved_when_the_window_closes(cx: &mut TestAppContext) {
    let (f, win) = with_memo(cx, "石段");
    let input = inspector(cx, &win).read_with(cx, |i, _| i.notes_input().expect("first memo").clone());
    win.with(cx, |w, cx| {
        input.update(cx, |s, cx| s.replace_and_mark_text_in_range(None, "は", None, w, cx));
    });
    assert!(input.read_with(cx, |s, _| s.is_composing()));
    let p = saved_to_close(cx, &f, &win);
    assert_eq!(p.plain_file(&f.a, TextKind::Notes).read().unwrap(), "石段は");
    win.close(cx);
}

#[gpui::test]
fn a_deleted_memo_comes_back_from_its_notice_to_where_it_lay(cx: &mut TestAppContext) {
    let (f, win) = with_memo(cx, "一枚目");
    write_memo(cx, &win, "二枚目");
    win.ws(cx, |ws, w, cx| ws.show_memo(f.a.clone(), 0, w, cx));
    win.settle(cx);
    let first = win.bounds_of(cx, "slip-0");
    win.ws(cx, |ws, w, cx| ws.show_memo(f.a.clone(), 1, w, cx));
    win.settle(cx);
    let second = win.bounds_of(cx, "slip-1");
    assert!(same(win.bounds_of(cx, "slip-0"), first), "a new slip leaves the others where they are");
    assert!(!first.intersects(&second), "{first:?} {second:?}");

    let strip = hold(cx, &win, "memo-strip-0");
    win.right_click_at(cx, strip);
    let entries = ["Tuck into the band", "Back to Details", "Tuck all into the band", "Add images…", "Delete"];
    win.choose_from_menu(cx, &entries);
    win.settle(cx);
    assert!(!win.shown(cx, "slip-1"));
    assert!(same(win.bounds_of(cx, "slip-0"), second), "the other one is the first now, in its own place");
    assert!(win.notice_texts(cx).contains(&"Memo deleted".to_string()));

    undo_deletion(cx, &win, 1);
    assert!(same(win.bounds_of(cx, "slip-0"), first) && same(win.bounds_of(cx, "slip-1"), second));
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let text = p.plain_file(&f.a, TextKind::Notes).read().unwrap();
    assert_eq!(text, ["一枚目", "二枚目"].join(memos::SEPARATOR));
}

#[gpui::test]
fn vertical_memo_selection_keeps_its_anchor_and_the_unit_under_the_mouse(cx: &mut TestAppContext) {
    let (_f, win) = with_memo(cx, "海辺の町で");
    win.click_on(cx, "memo-grip");
    win.settle(cx);
    set_mode(cx, &win, WritingMode::Vertical);
    let input = inspector(cx, &win).read_with(cx, |i, _| i.notes_input().expect("first memo").clone());
    let selected =
        |cx: &mut TestAppContext| input.read_with(cx, |s, _| (s.selected_range(), s.is_selection_reversed()));
    let area = win.bounds_of(cx, "memo-columns");
    let gesture = |cx: &mut TestAppContext, shift, click_count, path: &[f32]| {
        let (button, modifiers) = (MouseButton::Left, Modifiers { shift, ..Default::default() });
        let at = |y| point(area.right() - px(8.0), area.top() + px(y));
        win.with(cx, |w, cx| {
            let down = MouseDownEvent { button, position: at(path[0]), modifiers, click_count, first_mouse: false };
            w.dispatch_event(down.to_platform_input(), cx);
            frame(w, cx);
            for &y in &path[1..] {
                let moved = MouseMoveEvent { position: at(y), pressed_button: Some(button), modifiers };
                w.dispatch_event(moved.to_platform_input(), cx);
                frame(w, cx);
            }
            let up = MouseUpEvent { button, position: at(*path.last().unwrap()), modifiers, click_count };
            w.dispatch_event(up.to_platform_input(), cx);
        });
        win.settle(cx);
    };
    gesture(cx, false, 1, &[1.0, 64.0]);
    assert_eq!(selected(cx), (0..12, false));
    gesture(cx, true, 1, &[32.0]);
    assert_eq!(selected(cx), (0..6, false));
    gesture(cx, false, 1, &[64.0]);
    gesture(cx, true, 1, &[16.0]);
    assert_eq!(selected(cx), (3..12, true));
    win.press(cx, "shift-up");
    assert_eq!(selected(cx), (0..12, true));
    gesture(cx, false, 1, &[16.0, 48.0, 16.0]);
    assert_eq!(selected(cx), (3..3, false));
    gesture(cx, false, 3, &[50.0, 51.0]);
    assert_eq!(selected(cx), (0..15, false));
    win.close(cx);
}

#[gpui::test]
fn a_memo_has_a_place_for_each_direction_and_keeps_it_from_day_to_day(cx: &mut TestAppContext) {
    let (f, win) = with_memo(cx, "石段は百十八段");
    win.click_on(cx, "memo-grip");
    win.settle(cx);
    let from = hold(cx, &win, "memo-strip-0");
    let to = from + point(px(-30.0), px(130.0));
    carry(cx, &win, from, to);
    let_go(cx, &win, to);
    let across = win.bounds_of(cx, "slip-0");

    set_mode(cx, &win, WritingMode::Vertical);
    let new = win.bounds_of(cx, "slip-0");
    let from = hold(cx, &win, "memo-strip-0");
    let to = from + point(px(-90.0), px(0.0));
    carry(cx, &win, from, to);
    let_go(cx, &win, to);
    let down = win.bounds_of(cx, "slip-0");
    assert!(down.left() < new.left(), "{new:?} went to {down:?}");
    let input = inspector(cx, &win).read_with(cx, |i, _| i.notes_input().expect("first memo").clone());
    win.focus_input(cx, &input);
    win.type_text(cx, "。");
    win.settle(cx);
    assert!(input.read_with(cx, |s, _| s.value().contains('。')), "and is written on in columns");

    set_mode(cx, &win, WritingMode::Horizontal);
    assert!(same(win.bounds_of(cx, "slip-0"), across));
    set_mode(cx, &win, WritingMode::Vertical);
    assert!(same(win.bounds_of(cx, "slip-0"), down));
    set_mode(cx, &win, WritingMode::Horizontal);
    win.close(cx);

    let win = wide(cx, &f);
    let again = win.bounds_of(cx, "slip-0");
    assert!(same(again, across), "{across:?} has become {again:?}");
    win.close(cx);
}

#[gpui::test]
fn a_memo_turns_to_glass_over_the_line_being_written(cx: &mut TestAppContext) {
    let (_f, win) = with_memo(cx, "石段は百十八段");
    win.click_on(cx, "memo-grip");
    win.settle(cx);
    win.focus_pane(cx, 0);
    win.settle(cx);
    let caret = caret_box(cx, &win);
    assert!(!win.bounds_of(cx, "slip-0").intersects(&caret), "a new one keeps off the line");

    let from = hold(cx, &win, "memo-strip-0");
    let to = caret.origin + point(px(-20.0), px(-10.0));
    carry(cx, &win, from, to);
    let_go(cx, &win, to);
    assert!(win.bounds_of(cx, "slip-0").intersects(&caret), "the writer lays it there all the same");
    assert!(win.editor_focused(cx, 0), "the caret stays in the text");
    win.type_text(cx, "あ");
    win.settle(cx);
    assert!(win.shown(cx, "slip-glass-0") && !win.shown(cx, "slip-0"));

    let over = win.bounds_of(cx, "slip-glass-0").center();
    win.point_at(cx, over.x.as_f32(), over.y.as_f32());
    assert!(win.shown(cx, "slip-glass-0"), "the pointer going across it changes nothing");
    win.wait(cx, 200);
    assert!(win.shown(cx, "slip-0"), "it clears once the pointer rests on it");
    win.close(cx);
}

#[gpui::test]
fn another_pages_memo_comes_onto_the_page_without_leaving_the_scene(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    super::panels::write_notes(&f, &f.b, &["石段は百十八段", "踊り場は\n六十四段目"].join(memos::SEPARATOR));
    let win = wide(cx, &f);
    win.focus_pane(cx, 0);
    let caret = win.caret(cx, 0);
    win.ws(cx, |ws, w, cx| ws.show_memo(f.b.clone(), 0, w, cx));
    win.settle(cx);
    assert!(win.shown(cx, "slip-0"));

    let words = "六十四".len();
    win.ws(cx, |ws, w, cx| ws.show_memo_match(&f.b, 2, 0..words, w, cx));
    win.settle(cx);
    assert!(!win.bounds_of(cx, "slip-1").intersects(&win.bounds_of(cx, "slip-0")));
    let out = win.ws.read_with(cx, |ws, _| ws.memos_out().iter().map(|o| o.memo.clone()).collect::<Vec<_>>());
    assert_eq!(out, [MemoRef::new(f.b.clone(), 0), MemoRef::new(f.b.clone(), 1)]);
    assert_eq!((win.items(cx), win.inspected(cx)), (vec![Some(f.a.clone())], vec![f.a.clone()]));
    assert_eq!(win.caret(cx, 0), caret);
    assert!(win.editor_focused(cx, 0));

    win.click_on(cx, "memo-source-1");
    win.settle(cx);
    assert_eq!(win.inspected(cx), [f.b.clone()], "its page is shown in the details");
    assert_eq!(win.items(cx), [Some(f.a.clone())], "beside the scene");
    win.close(cx);
}

#[gpui::test]
fn the_memos_of_a_document_in_the_trash_are_out_only_while_it_is_looked_at(cx: &mut TestAppContext) {
    let (f, win) = with_memo(cx, "石段");
    win.open_item(cx, &f.b);
    win.ws(cx, |ws, w, cx| ws.show_memo(f.a.clone(), 0, w, cx));
    win.settle(cx);
    assert!(win.shown(cx, "slip-0"));
    win.tree(cx).update(cx, |t, cx| t.trash(std::slice::from_ref(&f.a), cx));
    win.settle(cx);
    assert!(!win.shown(cx, "slip-0"));
    win.open_item(cx, &f.a);
    win.settle(cx);
    assert_eq!(win.inspected(cx), [f.a.clone()]);
    assert!(win.shown(cx, "slip-0"));
    win.close(cx);
}

#[gpui::test]
fn a_picture_on_a_memo_is_looked_at_large(cx: &mut TestAppContext) {
    let (f, win) = with_memo(cx, "見取り図");
    let path = f.root.join("plan.png");
    fs::write(&path, png(45, 35)).unwrap();
    drop_picture(cx, &win, &path, "memo-0");
    fs::remove_file(path).unwrap();
    win.click_on(cx, "memo-picture-0");
    win.settle(cx);
    let small = win.bounds_of(cx, "memo-zoom-picture");
    assert!(small.size.width > px(45.0), "a small picture is enlarged");
    for factor in [1.0, 2.0] {
        cx.simulate_window_scale_factor_change(win.window, factor);
        win.settle(cx);
        let width = win.bounds_of(cx, "memo-zoom-picture").size.width.as_f32();
        let percent = (width * factor / 45.0 * 100.0).round();
        assert!(win.a11y(cx).contains(&format!("{percent}%")), "{percent}% at {factor}x");
    }
    win.press(cx, "secondary-=");
    win.settle(cx);
    assert!(win.bounds_of(cx, "memo-zoom-picture").size.width > small.size.width);

    win.press(cx, "secondary-shift-p");
    win.settle(cx);
    win.press(cx, "escape");
    win.settle(cx);
    assert!(win.shown(cx, "memo-zoom") && !win.editor_focused(cx, 0));
    win.press(cx, "escape");
    win.settle(cx);
    assert!(!win.shown(cx, "memo-zoom"));
    assert!(win.editor_focused(cx, 0), "the keys go to the text again");

    win.click_on(cx, "memo-picture-0");
    win.settle(cx);
    assert!(win.shown(cx, "memo-zoom"));
    win.focus_pane(cx, 0);
    win.settle(cx);
    assert!(!win.shown(cx, "memo-zoom"));

    win.click_on(cx, "memo-grip");
    win.settle(cx);
    let input = inspector(cx, &win).read_with(cx, |i, _| i.notes_input().expect("first memo").clone());
    for mode in [WritingMode::Horizontal, WritingMode::Vertical] {
        set_mode(cx, &win, mode);
        assert!(win.shown(cx, "slip-0"));
        win.click_on(cx, "memo-picture-0");
        win.settle(cx);
        assert!(win.shown(cx, "memo-zoom"));
        win.type_text(cx, "x");
        assert_eq!(input.read_with(cx, |s, _| s.value()), "見取り図");
        win.press(cx, "escape");
        win.settle(cx);
        assert!(!win.shown(cx, "memo-zoom"));
    }
    win.close(cx);
}

#[gpui::test]
fn a_slip_is_moved_sized_and_written_on_from_the_keyboard(cx: &mut TestAppContext) {
    let (f, win) = with_memo(cx, "石段は百十八段");
    win.click_on(cx, "memo-grip");
    win.settle(cx);
    focus_on(cx, win.window, "Move the memo of A");
    let was = win.bounds_of(cx, "slip-0");
    win.press(cx, "down");
    win.settle(cx);
    let lower = win.bounds_of(cx, "slip-0");
    assert!(lower.top() > was.top() && lower.size == was.size, "{was:?} went to {lower:?}");
    win.press(cx, "shift-down");
    win.settle(cx);
    let taller = win.bounds_of(cx, "slip-0");
    assert!(taller.size.height > lower.size.height, "{lower:?} became {taller:?}");
    win.press(cx, "enter");
    win.type_text(cx, "。");
    win.settle(cx);
    win.press(cx, "escape");
    win.settle(cx);
    assert!(win.editor_focused(cx, 0), "Esc goes back to the text");
    assert!(win.shown(cx, "slip-0"), "and leaves the memo where it is");
    win.close(cx);
    let p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    assert!(p.plain_file(&f.a, TextKind::Notes).read().unwrap().contains('。'));
}

#[gpui::test]
fn a_revision_note_in_progress_does_not_overwrite_a_change_on_disk(cx: &mut TestAppContext) {
    let (f, _, _) = plant(cx);
    let win = wide(cx, &f);
    let model = win.doc(cx, 0);
    let path = attachments(&f, &f.a).join(ruqoku_core::project::COMMENTS_FILE);
    let body = |cx: &mut TestAppContext| model.read_with(cx, |m, _| m.comments()[0].body.clone());
    let change_file = |cx: &mut TestAppContext, text: &str| {
        let mut list = model.read_with(cx, |m, _| m.comments().to_vec());
        list[0].body = text.to_string();
        fs::write(&path, ruqoku_core::comments::to_toml(&list)).unwrap();
        win.rescan_files(cx, [path.clone()]);
    };
    win.ws(cx, |ws, w, cx| ws.inspector().update(cx, |i, cx| i.set_tab(InspectorTab::Comments, w, cx)));
    let edit = |cx: &mut TestAppContext| {
        win.click_on(cx, "comment-menu-0");
        win.settle(cx);
        win.choose_from_menu(cx, &["Edit note"]);
        win.settle(cx);
    };
    win.settle(cx);
    edit(cx);
    win.type_text(cx, "取消");
    change_file(cx, "新しい版");
    win.press(cx, "escape");
    win.rescan_files(cx, []);
    assert_eq!(body(cx), "新しい版");

    edit(cx);
    change_file(cx, "もう一度");
    win.press(cx, "secondary-s");
    win.rescan_files(cx, []);
    assert_eq!(body(cx), "もう一度", "Save without typing does not reinstate an older note");

    edit(cx);
    win.type_text(cx, "手元の変更");
    win.away_and_back(cx);
    change_file(cx, "外部の変更");
    win.press(cx, "enter");
    win.flush(cx);
    assert_eq!(body(cx), "手元の変更");
    assert!(fs::read_to_string(&path).unwrap().contains("外部の変更"));
    assert_eq!(win.ws.read_with(cx, |ws, cx| ws.queue(cx).conflicts()), [path.clone()]);
    win.ws(cx, |ws, w, cx| ws.open_compare(path.clone(), w, cx));
    win.click_on(cx, "compare-theirs");
    win.rescan_files(cx, []);
    assert_eq!(body(cx), "外部の変更");
    let copy = fs::read_to_string(f.root.join(".ruqoku/originals/comments.txt")).unwrap();
    assert!(copy.contains("手元の変更"));
    win.close(cx);
}

#[gpui::test]
fn a_note_is_changed_in_its_list_and_the_shortcuts_still_work(cx: &mut TestAppContext) {
    let (f, _, _) = plant(cx);
    let win = wide(cx, &f);
    let model = win.doc(cx, 0);
    let said = |cx: &mut TestAppContext| model.read_with(cx, |m, _| m.comments()[0].body.clone());
    let was = said(cx);
    win.ws(cx, |ws, w, cx| ws.inspector().update(cx, |i, cx| i.set_tab(InspectorTab::Comments, w, cx)));
    win.settle(cx);
    for (key, kept) in [("escape", was.as_str()), ("enter", "雨の匂いを足す")] {
        win.click_on(cx, "comment-menu-0");
        win.settle(cx);
        win.choose_from_menu(cx, &["Edit note"]);
        win.settle(cx);
        win.type_text(cx, "雨の匂いを足す");
        win.press(cx, key);
        win.settle(cx);
        assert_eq!(said(cx), kept);
        win.press(cx, "secondary-shift-p");
        assert!(win.ws.read_with(cx, |ws, _| ws.finder().is_some()), "after {key}");
        win.press(cx, "escape");
        win.settle(cx);
    }
    win.close(cx);
}

#[gpui::test]
fn keywords_are_chosen_and_made_in_their_list(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = wide(cx, &f);
    let project = win.project(cx);
    let night = project.update(cx, |m, cx| m.add_value(ValueKind::Keyword, "Night", "#5B8DEF", cx));
    assert_eq!(project.update(cx, |m, cx| m.keyword_named("night", cx)), night);
    win.settle(cx);
    let keywords = |cx: &mut TestAppContext| {
        project.read_with(cx, |m, _| m.project().item(&f.a).unwrap().keywords.clone())
    };
    win.click_on(cx, "insp-kw-add");
    win.settle(cx);
    win.type_text(cx, "雨");
    win.settle(cx);
    win.click_popup(cx, "kw-new");
    let rain = project.read_with(cx, |m, _| {
        m.project().manifest().value_named(ValueKind::Keyword, "雨").map(str::to_string)
    });
    let rain = rain.expect("the keyword typed is made");
    assert_eq!(keywords(cx), [rain.clone()]);

    let row = selector("kw-s", &night);
    win.click_popup(cx, row);
    assert_eq!(keywords(cx), [rain.clone(), night]);
    win.click_popup(cx, row);
    assert_eq!(keywords(cx), [rain], "a second click takes it off");
    win.close(cx);
}

#[gpui::test]
fn the_inspector_never_shows_another_documents_synopsis_after_a_read_error(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let synopsis = |id| attachments(&f, id).join(TextKind::Synopsis.file_name());
    fs::create_dir_all(attachments(&f, &f.a)).unwrap();
    fs::write(synopsis(&f.a), "秘密").unwrap();
    fs::create_dir_all(synopsis(&f.b)).unwrap();
    let win = wide(cx, &f);
    let input = inspector(cx, &win).read_with(cx, |i, _| i.synopsis_input().clone());
    assert_eq!(input.read_with(cx, |i, _| i.value().to_string()), "秘密");
    win.open_item(cx, &f.b);
    win.settle(cx);
    assert!(input.read_with(cx, |i, _| i.value().is_empty()));
    win.close(cx);
    assert!(synopsis(&f.b).is_dir());
}

#[gpui::test]
fn a_snapshot_is_taken_with_the_title_written_for_it(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = wide(cx, &f);
    let inspector = inspector(cx, &win);
    win.with(cx, |w, cx| inspector.update(cx, |i, cx| i.set_tab(InspectorTab::Snapshots, w, cx)));
    win.settle(cx);
    let take = win.bounds_of(cx, "snap-take");
    win.click_at(cx, take.left().as_f32() - 40.0, take.center().y.as_f32());
    win.type_text(cx, "初稿");
    win.click_on(cx, "snap-take");
    win.settle(cx);
    win.flush(cx);
    assert!(win.shown(cx, "snap-row-0"));
    let taken = win.project(cx).read_with(cx, |m, _| m.project().snapshots(&f.a).list());
    assert_eq!(taken.iter().map(|s| (s.kind, s.title.as_str())).collect::<Vec<_>>(), [(SnapshotKind::Manual, "初稿")]);
    let details = |cx: &mut TestAppContext| {
        win.with(cx, |w, cx| {
            frame(w, cx);
            w.debug_a11y_tree_json().unwrap()
        })
    };
    win.focus_pane(cx, 0);
    win.type_text(cx, "四五六七八九十");
    win.settle(cx);
    assert!(details(cx).contains("+7"), "changes while the snapshot list stays open");
    win.press(cx, "secondary-z");
    win.settle(cx);
    assert!(!details(cx).contains("+7"));
    win.with(cx, |w, cx| inspector.update(cx, |i, cx| i.set_tab(InspectorTab::Details, w, cx)));
    win.project(cx).read_with(cx, |m, _| {
        m.project().take_snapshot(&f.a, &notation::read_document("別稿"), SnapshotKind::Auto, "置換前", None)
    });
    win.with(cx, |w, cx| {
        inspector.update(cx, |i, cx| {
            i.snapshots_changed(w, cx);
            i.set_tab(InspectorTab::Snapshots, w, cx);
        })
    });
    win.settle(cx);
    assert!(win.shown(cx, "snap-row-1"));
    win.close(cx);
}
