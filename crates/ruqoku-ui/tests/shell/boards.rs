//! Cards, lanes, the outline and the collections overview.

use super::*;
use ruqoku_core::cards::{CardArrangement, GridMove};
use ruqoku_core::settings::GridDirection;
use ruqoku_ui::cards::CardsView;

/// A board of scenes alone in its window, in a book of its own.
struct Board {
    _dir: tempfile::TempDir,
    win: Win,
    scenes: Vec<ItemId>,
    cards: Entity<CardsView>,
}

/// Opens the board of a new book set in `mode`, with the scenes S1 to S`n`,
/// after [`setup`].
fn board(cx: &mut TestAppContext, mode: WritingMode, n: usize) -> Board {
    cx.update(|cx| cx.set_reduce_motion(true));
    let dir = tempfile::TempDir::new().unwrap();
    let root = Project::create(dir.path(), "t", Template::Blank, mode, Lang::En).unwrap();
    let (ms, scenes) = {
        let mut p = Project::open_unlocked(&root, Lang::En).unwrap();
        let ms = p.manifest().manuscript.clone();
        let scenes: Vec<_> = (1..=n)
            .map(|i| p.create_item(ItemKind::Text, &format!("S{i}"), Place::LastIn(ms.clone())).unwrap())
            .collect();
        p.save_workspace_state(&WorkspaceState::default());
        p.queue().flush(Duration::from_secs(5)).unwrap();
        (ms, scenes)
    };
    let win = open_sized(cx, &root, size(px(1520.0), px(990.0)));
    let cards = show_cards(cx, &win, &ms);
    Board { _dir: dir, win, scenes, cards }
}

fn show_cards(cx: &mut TestAppContext, win: &Win, folder: &ItemId) -> Entity<CardsView> {
    let pane = win.pane(cx, 0);
    win.with(cx, |w, cx| {
        pane.update(cx, |p, cx| {
            p.open_cards(vec![folder.clone()], w, cx);
            p.focus(w, cx);
        });
        frame(w, cx);
    });
    win.settle(cx);
    pane.read_with(cx, |p, _| p.cards().cloned()).expect("the cards")
}

impl Board {
    fn selector(&self, i: usize) -> &'static str {
        Box::leak(format!("card-{}", self.scenes[i]).into_boxed_str())
    }

    fn card(&self, cx: &mut TestAppContext, i: usize) -> Bounds<gpui_kit::Pixels> {
        self.win.bounds_of(cx, self.selector(i))
    }

    fn drawn(&self, cx: &mut TestAppContext, i: usize) -> bool {
        self.win.shown(cx, self.selector(i))
    }

    fn select(&self, cx: &mut TestAppContext, i: usize) {
        self.cards.update(cx, |v, cx| v.select_only(&self.scenes[i], cx));
        self.win.settle(cx);
    }

    /// The scenes chosen, by their first places.
    fn chosen(&self, cx: &mut TestAppContext) -> Vec<Option<usize>> {
        let chosen = self.cards.read_with(cx, |v, _| v.selection());
        chosen.iter().map(|id| self.scenes.iter().position(|s| s == id)).collect()
    }

    /// The order the scenes stand in now, by their first places.
    fn order(&self, cx: &mut TestAppContext) -> Vec<Option<usize>> {
        let order = self.cards.read_with(cx, |v, _| v.cards().to_vec());
        order.iter().map(|id| self.scenes.iter().position(|s| s == id)).collect()
    }

    fn title(&self, cx: &mut TestAppContext, i: usize) -> String {
        self.win.project(cx).read_with(cx, |m, _| m.project().item(&self.scenes[i]).unwrap().title.clone())
    }

    fn synopsis(&self, cx: &mut TestAppContext, i: usize) -> String {
        self.win.project(cx).read_with(cx, |m, _| {
            m.queue().flush(Duration::from_secs(5)).unwrap();
            m.project().plain_file(&self.scenes[i], TextKind::Synopsis).read().unwrap()
        })
    }

    /// Whether a title or a synopsis is being written.
    fn writing(&self, cx: &mut TestAppContext) -> (bool, bool) {
        self.cards.read_with(cx, |v, _| (v.title_input().is_some(), v.synopsis_input().is_some()))
    }

    /// Takes the middle of card `i` to `to` and lets go.
    fn drag(&self, cx: &mut TestAppContext, i: usize, to: gpui_kit::Point<gpui_kit::Pixels>) {
        self.carry(cx, i, to);
        self.let_go(cx, to);
    }

    /// Takes the middle of card `i` to `to`, still in the hand.
    fn carry(&self, cx: &mut TestAppContext, i: usize, to: gpui_kit::Point<gpui_kit::Pixels>) {
        let start = self.card(cx, i).center();
        let (button, modifiers) = (MouseButton::Left, Modifiers::default());
        self.win.with(cx, |w, cx| {
            let down = MouseDownEvent { button, position: start, modifiers, click_count: 1, first_mouse: false };
            w.dispatch_event(down.to_platform_input(), cx);
            frame(w, cx);
            for position in [point(start.x + px(8.0), start.y), point(to.x + px(2.0), to.y), to] {
                let moved = MouseMoveEvent { position, pressed_button: Some(button), modifiers };
                w.dispatch_event(moved.to_platform_input(), cx);
                frame(w, cx);
            }
        });
    }

    fn let_go(&self, cx: &mut TestAppContext, position: gpui_kit::Point<gpui_kit::Pixels>) {
        let (button, modifiers) = (MouseButton::Left, Modifiers::default());
        self.win.with(cx, |w, cx| {
            w.dispatch_event(MouseUpEvent { button, position, modifiers, click_count: 1 }.to_platform_input(), cx);
            frame(w, cx);
        });
        self.win.settle(cx);
    }
}

#[gpui::test]
fn a_vertical_book_s_cards_are_slips_that_run_from_the_right(cx: &mut TestAppContext) {
    setup(cx);
    let b = board(cx, WritingMode::Vertical, 3);
    let (first, second) = (b.card(cx, 0), b.card(cx, 1));
    assert!(first.size.height > first.size.width * 1.8, "a slip is tall: {first:?}");
    assert!(second.right() < first.left());
    assert_eq!(second.top(), first.top());

    b.select(cx, 0);
    b.win.press(cx, "left");
    assert_eq!(b.chosen(cx), [Some(1)], "Left goes on to the next card");
    b.win.press(cx, "right");
    assert_eq!(b.chosen(cx), [Some(0)]);

    cx.update(|cx| {
        cx.global_mut::<EditorConfig>().update_settings(|s| s.cards_direction = GridDirection::LeftToRight);
    });
    b.win.settle(cx);
    let (first, second) = (b.card(cx, 0), b.card(cx, 1));
    assert!(second.left() > first.right(), "the writer's own direction comes before the book's");
    assert!(first.size.height > first.size.width, "and leaves the cards as slips");
    b.win.press(cx, "right");
    assert_eq!(b.chosen(cx), [Some(1)]);
    b.win.close(cx);
}

#[gpui::test]
fn a_horizontal_book_s_cards_are_wide_until_the_book_turns(cx: &mut TestAppContext) {
    setup(cx);
    let b = board(cx, WritingMode::Horizontal, 3);
    let (first, second) = (b.card(cx, 0), b.card(cx, 1));
    assert!(first.size.width > first.size.height, "a wide card: {first:?}");
    assert!(second.left() > first.right());

    // Turning the text turns the book, and its cards with it.
    b.win.open_item(cx, &b.scenes[0]);
    b.win.focus_pane(cx, 0);
    b.win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_editor::actions::ToggleWritingMode), cx));
    b.win.settle(cx);
    let ms = b.win.manuscript(cx);
    show_cards(cx, &b.win, &ms);
    let (first, second) = (b.card(cx, 0), b.card(cx, 1));
    assert!(first.size.height > first.size.width);
    assert!(second.right() < first.left());
    b.win.close(cx);
}

#[gpui::test]
fn a_long_board_draws_only_the_cards_in_sight(cx: &mut TestAppContext) {
    setup(cx);
    const COUNT: usize = 60;
    let last = COUNT - 1;
    let b = board(cx, WritingMode::Vertical, COUNT);
    assert!(b.drawn(cx, 0));
    assert!(!b.drawn(cx, last), "a card far down isn't laid out");

    b.select(cx, last - 1);
    b.cards.update(cx, |v, cx| v.step_selection(GridMove::Left, false, cx));
    b.win.settle(cx);
    assert_eq!(b.chosen(cx), [Some(last)]);
    assert!(b.drawn(cx, last), "the board scrolls to the card the keys reach");
    assert!(!b.drawn(cx, 0));

    // A screen reader finds every card, in sight or not.
    gpui_kit::VisualTestContext::from_window(b.win.window, cx).simulate_accessibility_activation();
    let tree = b.win.a11y(cx);
    assert!(b.drawn(cx, 0) && b.drawn(cx, last));
    assert!(tree.contains("\"S1\"") && tree.contains("\"S60\""));
    b.win.close(cx);
}

#[gpui::test]
fn the_place_for_the_next_card_is_at_the_end_of_the_folder(cx: &mut TestAppContext) {
    setup(cx);
    let b = board(cx, WritingMode::Vertical, 3);
    b.win.click_on(cx, "board-filter-toggle");
    b.win.type_text(cx, "1");
    b.win.settle(cx);
    assert_eq!(b.order(cx), [Some(0)]);
    assert!(!b.win.shown(cx, "cards-new-tile"), "among the cards a filter leaves there is no next one");
    b.win.press(cx, "escape");
    b.win.settle(cx);

    b.select(cx, 0);
    b.win.click_on(cx, "cards-new-tile");
    b.win.settle(cx);
    assert_eq!(b.order(cx), [Some(0), Some(1), Some(2), None], "wherever the selection is");
    assert_eq!(b.chosen(cx), [None]);
    assert_eq!(b.writing(cx), (true, false), "and its title is ready to be written");
    b.win.close(cx);
}

#[gpui::test]
fn a_board_without_cards_has_the_place_for_one_or_says_so(cx: &mut TestAppContext) {
    setup(cx);
    let empty = board(cx, WritingMode::Horizontal, 0);
    assert!(empty.win.shown(cx, "cards-new-tile"));
    assert!(!empty.win.shown(cx, "cards-empty"), "nothing is written over it");
    empty.win.close(cx);

    let b = board(cx, WritingMode::Horizontal, 1);
    b.win.click_on(cx, "board-filter-toggle");
    b.win.type_text(cx, "9");
    b.win.settle(cx);
    assert!(b.order(cx).is_empty());
    assert!(b.win.shown(cx, "cards-empty") && !b.win.shown(cx, "cards-new-tile"));
    b.win.close(cx);
}

#[gpui::test]
fn all_of_a_wide_card_can_be_seen_between_two_open_panels(cx: &mut TestAppContext) {
    use ruqoku_core::workspace::MIN_WINDOW;
    setup(cx);
    let f = fixture();
    let win = open_sized(cx, &f.root, size(px(MIN_WINDOW.0), px(MIN_WINDOW.1)));
    let ms = win.manuscript(cx);
    show_cards(cx, &win, &ms);
    assert!(win.shown(cx, "tree") && win.shown(cx, "inspector"));
    let first: &'static str = Box::leak(format!("card-{}", f.a).into_boxed_str());
    for arrangement in [CardArrangement::Grid, CardArrangement::Lanes] {
        win.pane(cx, 0).update(cx, |p, cx| p.set_cards_arrangement(arrangement, cx));
        win.settle(cx);
        let (page, card) = (win.bounds_of(cx, "tile-area"), win.bounds_of(cx, first));
        assert!(card.left() >= page.left() && card.right() <= page.right(), "{arrangement:?}: {card:?} in {page:?}");
    }
    win.close(cx);
}

#[gpui::test]
fn a_slip_opens_into_a_level_sheet_to_be_written_on(cx: &mut TestAppContext) {
    setup(cx);
    let b = board(cx, WritingMode::Vertical, 3);
    b.select(cx, 0);
    b.win.press(cx, "f2");
    b.win.settle(cx);
    let (slip, sheet) = (b.card(cx, 0), b.win.bounds_of(cx, "card-sheet"));
    assert!(sheet.size.width > slip.size.width, "a line has room on it: {sheet:?} over {slip:?}");
    assert!(sheet.intersects(&slip), "it opens where the slip is");

    b.win.type_text(cx, "夜明け");
    b.win.press(cx, "tab");
    assert_eq!(b.title(cx, 0), "夜明け");
    assert_eq!(b.writing(cx), (false, true));
    b.win.type_text(cx, "山の朝");
    b.win.press(cx, "secondary-enter");
    b.win.settle(cx);
    assert_eq!(b.synopsis(cx, 0), "山の朝");
    assert!(!b.win.shown(cx, "card-sheet"));
    b.win.press(cx, "left");
    assert_eq!(b.chosen(cx), [Some(1)], "the keys are the board's again");

    // The other of the two texts is a click away.
    b.win.press(cx, "f2 tab");
    b.win.settle(cx);
    b.win.click_on(cx, "card-sheet-title");
    assert_eq!(b.writing(cx), (true, false));
    b.win.type_text(cx, "雨");
    b.win.press(cx, "escape");
    b.win.settle(cx);
    assert_eq!(b.title(cx, 1), "S2", "Escape leaves the title as it was");
    assert!(!b.win.shown(cx, "card-sheet"));
    b.win.close(cx);
}

#[gpui::test]
fn a_wide_card_is_written_on_where_it_lies(cx: &mut TestAppContext) {
    setup(cx);
    let b = board(cx, WritingMode::Horizontal, 2);
    b.select(cx, 0);
    b.win.press(cx, "f2");
    b.win.settle(cx);
    assert_eq!(b.writing(cx), (true, false));
    assert!(!b.win.shown(cx, "card-sheet"));
    b.win.type_text(cx, "雨");
    b.win.press(cx, "tab");
    b.win.type_text(cx, "傘");
    b.win.press(cx, "secondary-enter");
    assert_eq!((b.title(cx, 0), b.synopsis(cx, 0)), ("雨".into(), "傘".into()));
    b.win.close(cx);
}

#[gpui::test]
fn a_card_dropped_on_the_side_reading_comes_from_goes_before(cx: &mut TestAppContext) {
    setup(cx);
    let b = board(cx, WritingMode::Vertical, 3);
    let first = b.card(cx, 0);
    b.drag(cx, 2, point(first.right() - px(8.0), first.center().y));
    assert_eq!(b.order(cx), [Some(2), Some(0), Some(1)]);
    let first = b.card(cx, 1);
    b.drag(cx, 2, point(first.left() + px(8.0), first.center().y));
    assert_eq!(b.order(cx), [Some(0), Some(1), Some(2)]);
    b.win.close(cx);
}

#[gpui::test]
fn a_card_dropped_in_another_lane_takes_its_label_and_its_place(cx: &mut TestAppContext) {
    setup(cx);
    let b = board(cx, WritingMode::Vertical, 3);
    let project = b.win.project(cx);
    let labels: Vec<_> =
        project.read_with(cx, |m, _| m.project().manifest().labels.iter().take(2).map(|l| l.id.clone()).collect());
    project.update(cx, |m, cx| {
        for (scene, label) in b.scenes.iter().zip(&labels) {
            let label = MetaChange::Label(Some(label.clone()));
            m.command(cx, |p| p.set_meta(std::slice::from_ref(scene), label)).unwrap();
        }
    });
    let pane = b.win.pane(cx, 0);
    pane.update(cx, |p, cx| p.set_cards_arrangement(CardArrangement::Lanes, cx));
    b.win.settle(cx);
    let (first, second) = (b.card(cx, 0), b.card(cx, 1));
    assert!(second.top() > first.bottom(), "each lane has its own row of slips");
    let name = b.win.bounds_of(cx, "cards-lane-header-0");
    assert!(name.left() >= first.right(), "a lane's name stands where its row starts");

    b.drag(cx, 1, point(first.right() - px(8.0), first.center().y));
    let label = project.read_with(cx, |m, _| m.project().item(&b.scenes[1]).unwrap().label.clone());
    assert_eq!(label.as_ref(), labels.first());
    assert_eq!(b.order(cx), [Some(1), Some(0), Some(2)]);
    b.win.close(cx);
}

#[gpui::test]
fn a_sorted_outline_says_so_and_goes_back_to_the_order_of_the_text(cx: &mut TestAppContext) {
    use ruqoku_core::outline::OutlineColumn;
    setup(cx);
    let b = board(cx, WritingMode::Vertical, 3);
    let (ms, pane) = (b.win.manuscript(cx), b.win.pane(cx, 0));
    b.win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_outline(vec![ms], w, cx)));
    let outline = pane.read_with(cx, |p, _| p.outline().cloned()).expect("the outline");
    let rows = |cx: &mut TestAppContext| {
        outline.read_with(cx, |v, _| v.rows().iter().map(|r| r.id.clone()).collect::<Vec<_>>())
    };
    assert!(!b.win.shown(cx, "outline-restore-order"));
    outline.update(cx, |v, cx| {
        v.cycle_sort(OutlineColumn::Title, cx);
        v.cycle_sort(OutlineColumn::Title, cx);
    });
    b.win.settle(cx);
    let backwards: Vec<_> = b.scenes.iter().rev().cloned().collect();
    assert_eq!(rows(cx), backwards);
    b.win.click_on(cx, "outline-restore-order");
    assert!(outline.read_with(cx, |v, _| v.sort().is_none()));
    assert_eq!(rows(cx), b.scenes);
    assert!(!b.win.shown(cx, "outline-restore-order"));
    b.win.close(cx);
}

#[gpui::test]
fn the_fill_of_a_target_under_the_pointer_is_as_wide_as_the_number(cx: &mut TestAppContext) {
    use ruqoku_core::project::MetaChange;
    setup(cx);
    let b = board(cx, WritingMode::Vertical, 1);
    let (ms, pane) = (b.win.manuscript(cx), b.win.pane(cx, 0));
    b.win.with(cx, |w, cx| pane.update(cx, |p, cx| p.open_outline(vec![ms], w, cx)));
    let outline = pane.read_with(cx, |p, _| p.outline().cloned()).expect("the outline");
    outline.update(cx, |v, cx| v.apply_meta(&b.scenes[0], MetaChange::TargetChars(600), cx));
    b.win.settle(cx);
    let cell = b.win.bounds_of(cx, "outline-tgt");
    let fills = |cx: &mut TestAppContext| {
        b.win.with(cx, |w, _| {
            let k = w.scale_factor();
            let places = w.painted_quads().into_iter().map(|q| q.bounds.map(|v| px(v.0 / k)));
            places.filter(|q| cell.contains(&q.center()) && q.size.width <= cell.size.width).collect::<Vec<_>>()
        })
    };
    let before = fills(cx);
    // Over the number, and where the cell is empty.
    for x in [cell.right() - px(10.0), cell.left() + px(4.0)] {
        b.win.point_at(cx, x.as_f32(), cell.center().y.as_f32());
        let new: Vec<_> = fills(cx).into_iter().filter(|q| !before.contains(q)).collect();
        assert!(!new.is_empty(), "the number answers the pointer at {x:?}");
        for fill in new {
            assert_eq!(fill.right(), cell.right(), "the number stays at its column's edge");
            assert!(fill.size.width < px(50.0), "{fill:?} in {cell:?}");
        }
    }
    b.win.close(cx);
}

#[gpui::test]
fn a_card_carried_along_the_top_of_a_board_stays_on_the_board(cx: &mut TestAppContext) {
    setup(cx);
    let b = board(cx, WritingMode::Vertical, 3);
    let (area, first) = (b.win.bounds_of(cx, "tile-area"), b.card(cx, 0));
    let top = point(first.right() - px(8.0), area.top() + px(12.0));
    b.carry(cx, 2, top);
    assert!(!b.win.shown(cx, "tile-preview"), "a pane on its own has no header to drop on");
    b.let_go(cx, top);
    let pane = b.win.pane(cx, 0);
    assert!(pane.read_with(cx, |p, _| p.is_cards()));
    b.win.close(cx);
}

#[gpui::test]
fn a_new_card_lies_clear_of_the_memos_and_the_other_cards(cx: &mut TestAppContext) {
    use ruqoku_core::project::CardPos;
    setup(cx);
    let b = board(cx, WritingMode::Vertical, 2);
    let project = b.win.project(cx);
    project.update(cx, |m, cx| m.save_plain(&b.scenes[1], TextKind::Notes, "石段は百十八段", cx));
    project.read_with(cx, |m, _| m.queue().flush(Duration::from_secs(5)).unwrap());
    let pane = b.win.pane(cx, 0);
    pane.update(cx, |p, cx| p.set_cards_arrangement(CardArrangement::Freeform, cx));
    b.win.settle(cx);
    b.win.ws(cx, |ws, w, cx| ws.show_memo(b.scenes[1].clone(), 0, w, cx));
    b.win.settle(cx);

    // The place that follows the first card is under the memo.
    let (slip, canvas) = (b.win.bounds_of(cx, "slip-0"), b.win.bounds_of(cx, "cards-freeform-canvas"));
    let (zoom, pan) = b.cards.read_with(cx, |v, _| (v.freeform_zoom(), v.freeform_pan()));
    let corner = point(slip.right() - px(20.0), slip.top()) - canvas.origin;
    let at = CardPos::from_f32((corner.x.as_f32() - pan.0) / zoom, (corner.y.as_f32() - pan.1) / zoom).unwrap();
    b.cards.update(cx, |v, cx| v.move_freeform_cards(&[(b.scenes[0].clone(), at)], cx));
    b.select(cx, 0);
    b.win.with(cx, |w, cx| b.cards.update(cx, |v, cx| v.new_card(w, cx)));
    b.win.settle(cx);

    let new = b.cards.read_with(cx, |v, _| v.selection()[0].clone());
    let card = b.win.bounds_of(cx, Box::leak(format!("card-{new}").into_boxed_str()));
    let slip = b.win.bounds_of(cx, "slip-0");
    assert!(!card.intersects(&slip), "{card:?} is under {slip:?}");
    assert!(card.left() >= canvas.left() && card.right() <= canvas.right(), "{card:?} in {canvas:?}");
    assert!(card.top() >= canvas.top() && card.bottom() <= canvas.bottom(), "{card:?} in {canvas:?}");
    let sheet = b.win.bounds_of(cx, "card-sheet");
    assert!(!sheet.intersects(&slip), "what is written on it shows too: {sheet:?} and {slip:?}");
    let places = b.cards.read_with(cx, |v, cx| v.freeform_positions(cx));
    let place = places.iter().find(|(id, _)| *id == new).expect("the new card").1;
    let (w, h) = (f64::from(card.size.width.as_f32() / zoom), f64::from(card.size.height.as_f32() / zoom));
    for (_, other) in places.iter().filter(|(id, _)| *id != new) {
        let apart = (place.x() - other.x()).abs() >= w - 1.0 || (place.y() - other.y()).abs() >= h - 1.0;
        assert!(apart, "{place:?} and {other:?}");
    }
    b.win.close(cx);
}
