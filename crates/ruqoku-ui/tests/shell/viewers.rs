//! The viewers beside the text: versions compared, pictures, PDFs and web pages.

use super::*;

fn toggle_writing_mode(cx: &mut TestAppContext, win: &Win) {
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_editor::actions::ToggleWritingMode), cx));
    win.settle(cx);
}

#[gpui::test]
fn the_older_version_stands_where_reading_begins(cx: &mut TestAppContext) {
    let (f, win) = start_comparing(cx);
    compare_with(cx, &win, &f.a, OLDER);
    toggle_side_by_side(cx, &win);
    win.settle(cx);
    let versions = |cx: &mut TestAppContext| {
        (win.bounds_of(cx, "compare-older"), win.bounds_of(cx, "compare-newer"))
    };
    let (older, newer) = versions(cx);
    assert!(older.right() <= newer.left(), "at the left in horizontal writing: {older:?} {newer:?}");
    toggle_writing_mode(cx, &win);
    let (older, newer) = versions(cx);
    assert!(newer.right() <= older.left(), "at the right in vertical writing: {older:?} {newer:?}");
    win.close(cx);
}

#[gpui::test]
fn versions_stand_one_over_the_other_in_a_narrow_pane(cx: &mut TestAppContext) {
    let (_f, win, _view) = comparing_beside(cx, OLDER, NEWER);
    gpui::VisualTestContext::from_window(win.window, cx).simulate_resize(size(px(1100.0), px(990.0)));
    toggle_side_by_side(cx, &win);
    win.settle(cx);
    for _ in 0..2 {
        let (older, newer) = (win.bounds_of(cx, "compare-older"), win.bounds_of(cx, "compare-newer"));
        assert!(older.bottom() <= newer.top(), "the older is over the newer: {older:?} {newer:?}");
        for button in ["compare-prev", "compare-next", "compare-restore", "compare-restore-change"] {
            assert!(win.shown(cx, button), "{button} has a place in the narrow bar");
        }
        toggle_writing_mode(cx, &win);
    }
    win.close(cx);
}

/// How many change numbers stand inside `selector`.
fn numbers_in(cx: &mut TestAppContext, win: &Win, selector: &'static str) -> usize {
    let within = win.bounds_of(cx, selector);
    win.with(cx, |w, cx| {
        frame(w, cx);
        let k = w.scale_factor();
        let quads = w.painted_quads();
        let mut numbers: Vec<_> = quads
            .iter()
            .filter(|q| {
                let at = point(px(q.bounds.origin.x.0 / k), px(q.bounds.origin.y.0 / k));
                let (height, corner) = (q.bounds.size.height.0 / k, q.corner_radii.top_left.0 / k);
                (height - 18.0).abs() < 0.6 && (corner - 9.0).abs() < 0.6 && within.contains(&at)
            })
            .map(|q| q.bounds)
            .collect();
        // The framework paints a rounded shape as strips that all carry its bounds.
        numbers.dedup();
        numbers.len()
    })
}

#[gpui::test]
fn each_change_has_its_number_in_both_versions(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, NEWER, "犬");
    // Wide enough for either half to show the whole text.
    let win = open_sized(cx, &f.root, size(px(1700.0), px(820.0)));
    win.open_item(cx, &f.a);
    let view = compare_with(cx, &win, &f.a, OLDER);
    let changes = view.read_with(cx, |v, cx| changes(v, cx)).unwrap();
    win.settle(cx);
    assert_eq!(numbers_in(cx, &win, "compare-inline-text"), changes);
    toggle_side_by_side(cx, &win);
    win.settle(cx);
    for mode in [WritingMode::Horizontal, WritingMode::Vertical] {
        for side in ["compare-older", "compare-newer"] {
            assert_eq!(numbers_in(cx, &win, side), changes, "{mode:?}, {side}: also where it has nothing of one");
        }
        toggle_writing_mode(cx, &win);
    }
    win.close(cx);
}

#[gpui::test]
fn a_comparison_that_failed_is_made_again_or_left(cx: &mut TestAppContext) {
    let (f, win) = start_comparing(cx);
    let snap = win.project(cx).read_with(cx, |m, _| {
        m.project().take_snapshot(&f.a, &notation::read_document(OLDER), SnapshotKind::Manual, "", None)
    });
    flush(cx, &win);
    let file = attachments(&f, &f.a).join("snapshots").join(format!("{}.txt", snap.id.as_str()));
    let kept = fs::read(&file).unwrap();
    fs::remove_file(&file).unwrap();
    let view = press_compare(cx, &win, snap.clone());
    assert!(win.shown(cx, "compare-failed"));

    fs::write(&file, kept).unwrap();
    win.click_on(cx, "compare-again");
    win.settle(cx);
    assert!(!win.shown(cx, "compare-failed"));
    assert_eq!(view.read_with(cx, |v, cx| changes(v, cx)), Some(3));
    close_compare(cx, &win, &view);

    fs::remove_file(&file).unwrap();
    press_compare(cx, &win, snap);
    win.click_on(cx, "compare-back");
    win.settle(cx);
    assert!(shown_compare(cx, &win).is_none(), "the pane shows the document again");
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), NEWER);
    win.close(cx);
}

#[gpui::test]
fn a_picture_is_zoomed_from_the_toolbar(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let map = dir.path().join("地図.png");
    fs::write(&map, png(3, 2)).unwrap();
    let id = win.import_images(cx, vec![map], false).remove(0);
    win.open_item(cx, &id);
    win.settle(cx);
    let view = win.image_view(cx, 0);
    for (button, level) in [("image-zoom-in", "125%"), ("image-zoom-out", "100%"), ("image-zoom-out", "80%")] {
        win.click_on(cx, button);
        win.settle(cx);
        assert_eq!(view.read_with(cx, |v, _| v.summary()[2].clone()), level, "{button}");
    }
    win.close(cx);
}

#[gpui::test]
fn what_was_written_of_a_picture_stands_under_it(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let map = dir.path().join("地図.png");
    fs::write(&map, png(3, 2)).unwrap();
    let id = win.import_images(cx, vec![map], false).remove(0);
    win.open_item(cx, &id);
    win.settle(cx);
    assert!(!win.shown(cx, "image-caption"), "with nothing written, the picture has all the room");

    let project = win.project(cx);
    project.update(cx, |m, cx| m.save_plain(&id, TextKind::Synopsis, "丘の上から見た町。\n", cx));
    win.settle(cx);
    let (picture, caption) = (win.bounds_of(cx, "image-picture"), win.bounds_of(cx, "image-caption"));
    assert!(picture.bottom() <= caption.top(), "{picture:?} {caption:?}");

    win.flush(cx);
    win.open_item(cx, &f.a);
    win.settle(cx);
    win.open_item(cx, &id);
    win.settle(cx);
    let view = win.image_view(cx, 0);
    assert_eq!(view.read_with(cx, |v, _| v.description().to_string()), "丘の上から見た町。", "read with the picture");
    assert!(win.shown(cx, "image-caption"));
    win.close(cx);
}

#[gpui::test]
fn a_picture_that_came_back_is_read_again(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let dir = tempfile::TempDir::new().unwrap();
    let map = dir.path().join("地図.png");
    fs::write(&map, png(3, 2)).unwrap();
    let id = win.import_images(cx, vec![map.clone()], true).remove(0);
    fs::remove_file(&map).unwrap();
    win.open_item(cx, &id);
    win.settle(cx);
    assert!(win.shown(cx, "image-missing"));

    win.click_on(cx, "image-again");
    win.settle(cx);
    assert!(win.shown(cx, "image-missing"), "it is still gone");
    fs::write(&map, png(3, 2)).unwrap();
    win.click_on(cx, "image-again");
    win.settle(cx);
    assert!(win.shown(cx, "image-picture") && !win.shown(cx, "image-missing"));
    win.close(cx);
}

#[gpui::test]
fn a_pdf_is_searched_from_the_toolbar_and_read_again_when_it_comes_back(cx: &mut TestAppContext) {
    let (_f, win) = start(cx);
    let id = win.import_pdf(cx, false);
    let view = win.pdf(cx, 0);
    for open in [true, false] {
        win.click_on(cx, "pdf-find");
        win.settle(cx);
        assert_eq!(view.read_with(cx, |v, _| v.find_open()), open);
    }

    win.flush(cx);
    let path = win.project(cx).read_with(cx, |m, _| m.project().item_path(&id));
    win.rescan_files(cx, [path.clone()]); // The project's own write.
    let kept = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    win.rescan_files(cx, [path.clone()]);
    assert!(win.shown(cx, "pdf-failed"));
    assert!(!win.shown(cx, "pdf-failed-open"), "no app can open a file that is gone");
    fs::write(&path, kept).unwrap();
    win.click_on(cx, "pdf-again");
    win.settle(cx);
    assert!(win.shown(cx, "pdf-page-0") && !win.shown(cx, "pdf-failed"));
    win.close(cx);
}

#[gpui::test]
fn a_page_whose_copy_is_gone_still_leads_to_the_original(cx: &mut TestAppContext) {
    let (f, win) = start(cx);
    let _web = fake_web(cx);
    let id = win.add_page(cx, PAGE);
    win.open_item(cx, &id);
    win.flush(cx);
    let page = attachments(&f, &id).join("page.html");
    win.rescan_files(cx, [page.clone()]); // The project's own write.
    fs::remove_file(&page).unwrap();
    win.rescan_files(cx, [page]);
    assert!(win.shown(cx, "web-failed") && win.shown(cx, "web-failed-capture"));
    win.click_on(cx, "web-failed-open");
    assert_eq!(cx.opened_url().as_deref(), Some(PAGE));
    win.close(cx);
}

#[gpui::test]
fn a_pages_title_and_address_share_a_line_where_there_is_room(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open_sized(cx, &f.root, size(px(1700.0), px(820.0)));
    let _web = fake_web(cx);
    let id = win.add_page(cx, PAGE);
    win.open_item(cx, &id);
    win.settle(cx);
    let names = |cx: &mut TestAppContext| (win.bounds_of(cx, "web-title"), win.bounds_of(cx, "web-url"));
    let (title, address) = names(cx);
    assert!(title.right() <= address.left(), "{title:?} {address:?}");

    win.focus_pane(cx, 0);
    win.press(cx, "ctrl-\\");
    win.settle(cx);
    let (title, address) = names(cx);
    assert!(title.bottom() <= address.top(), "the address is under the title in a narrow pane: {title:?} {address:?}");
    win.close(cx);
}

#[gpui::test]
fn a_long_address_takes_no_room_from_the_title(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let win = open_sized(cx, &f.root, size(px(1700.0), px(820.0)));
    let web = fake_web(cx);
    let long = format!("{PAGE}?from={}", "a".repeat(400));
    web.serve(&long, "text/html; charset=utf-8", story_page(""));
    let mut title = |url: &str| {
        let id = win.add_page(cx, url);
        win.open_item(cx, &id);
        win.settle(cx);
        win.bounds_of(cx, "web-title").size.width
    };
    assert_eq!(title(PAGE), title(&long));
    win.close(cx);
}

#[gpui::test]
fn a_bar_that_goes_gives_the_keyboard_to_the_text(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    set_texts(&f, "猫と犬", "犬と鳥");
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    let toggle = |cx: &mut TestAppContext| {
        win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::ToggleTree), cx));
        win.settle(cx);
    };
    win.press(cx, "ctrl-shift-f");
    win.type_text(cx, "犬");
    win.settle(cx);
    win.press(cx, "enter enter");
    win.settle(cx);
    assert!(!win.shown(cx, "find-bar"), "the search beside the text says it already");
    toggle(cx);
    assert!(win.shown(cx, "find-bar"));
    let query = win.pane(cx, 0).read_with(cx, |p, _| p.find_input().cloned()).expect("the bar's field");
    win.with(cx, |w, cx| query.update(cx, |q, cx| q.focus(w, cx)));
    win.settle(cx);
    assert!(!win.editor_focused(cx, 0));
    toggle(cx);
    assert!(!win.shown(cx, "find-bar") && win.editor_focused(cx, 0));
    win.press(cx, "f11");
    win.settle(cx);
    assert!(win.shown(cx, "find-bar"), "focus mode has no search beside the text");
    win.close(cx);
}
