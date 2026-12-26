use super::*;

fn story(cx: &mut TestAppContext, a: &str, b: &str) -> (Fixture, Win) {
    setup(cx);
    let f = fixture();
    set_texts(&f, a, b);
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    (f, win)
}

#[gpui::test]
fn proofread_sees_the_draft_and_selects_visible_text_without_the_notation(cx: &mut TestAppContext) {
    let (f, win) = story(cx, "｜春《はる》の朝。\n\n｜《鈴》を見た。なぜか寒い。", "雨。");
    win.press(cx, if cfg!(target_os = "macos") { "cmd-down" } else { "ctrl-end" });
    win.type_text(cx, "何故か足が止まった。");
    let view = win.pane(cx, 0);
    let doc = win.doc(cx, 0);
    let before = doc.read_with(cx, |m, _| m.doc().clone());
    let line = &before.para(2).text;
    assert!(line.contains("《鈴》"));
    assert!(!fs::read_to_string(text_path(&f, &f.a)).unwrap().contains("何故か"));
    win.choose_finder(cx, FinderKind::Commands, "Proofread");
    assert!(win.shown(cx, "proofread-scan"));
    assert!(!win.shown(cx, "proofread-ready"), "the panel waits for Scan");
    win.press(cx, "enter enter enter");
    let start = line.find("なぜか").unwrap();
    assert_eq!(selected(cx, &view), ((2, start), (2, start + "なぜか".len())));
    assert!(!win.editor_focused(cx, 0));
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::ToggleInspector), cx));
    win.press(cx, "down");
    let end = line.find("何故か").unwrap();
    assert_eq!(selected(cx, &view), ((2, end), (2, end + "何故か".len())));
    win.click_on(cx, "proofread-form-2");
    assert!(win.shown(cx, "proofread-hit-0"));
    assert!(!win.shown(cx, "proofread-hit-1"));
    win.click_on(cx, "proofread-hit-0");
    assert!(win.editor_focused(cx, 0));
    assert_eq!(doc.read_with(cx, |m, _| m.doc().clone()), before, "previewing never rewrites a draft");
    win.type_text(cx, "なぜか");
    assert_eq!(text(cx, &doc), before.plain_text().replace("何故か", "なぜか"));
    assert!(win.shown(cx, "proofread-problem"));
    assert!(!win.shown(cx, "proofread-ready"), "an edit retires the old hits");
    win.click_on(cx, "proofread-scan");
    win.click_on(cx, "proofread-topic-spelling");
    assert!(win.shown(cx, "proofread-empty"), "the spellings now match");
    win.click_on(cx, "proofread-mode-2");
    assert!(win.shown(cx, "proofread-row-0"));
    win.close(cx);
}

#[gpui::test]
fn manuscript_scan_uses_export_order_and_opens_a_closed_folder_body_in_an_unlocked_pane(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let mut p = Project::open_unlocked(&f.root, Lang::En).unwrap();
    let ms = p.manifest().manuscript.clone();
    let folder = p.create_item(ItemKind::Folder, "C", Place::LastIn(ms)).unwrap();
    let notes = p.create_item(ItemKind::Text, "Notes", Place::LastIn(p.manifest().research.clone())).unwrap();
    p.set_meta(std::slice::from_ref(&f.b), MetaChange::IncludeInExport(false)).unwrap();
    for (id, text) in [
        (&f.a, "なぜか胸が痛んだ。"),
        (&f.b, "なぜか胸が痛んだ。"),
        (&folder, "朝。\n「何故か眠い。」"),
        (&notes, "何故か足が止まった。"),
    ] {
        p.save_text(id, notation::read_document(text), vec![]);
    }
    p.queue().flush(Duration::from_secs(5)).unwrap();
    drop(p);

    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    win.with(cx, |w, cx| w.dispatch_action(Box::new(ruqoku_ui::actions::ToggleLockPane), cx));
    win.click_on(cx, "spine-proofread");
    win.click_on(cx, "proofread-scope-1");
    win.click_on(cx, "proofread-scan");
    assert!(win.project(cx).read_with(cx, |m, _| m.open_doc(&folder).is_none()), "scanning doesn't open editors");
    win.click_on(cx, "proofread-topic-documents");
    assert!(win.shown(cx, "proofread-doc-1"));
    assert!(!win.shown(cx, "proofread-doc-2"));
    win.click_on(cx, "proofread-doc-1");
    win.click_on(cx, "proofread-topic-spelling");
    assert!(win.shown(cx, "proofread-empty"), "only one form in C");
    win.press(cx, "escape escape");
    win.click_on(cx, "proofread-topic-spelling");
    win.click_on(cx, "proofread-row-0");
    assert!(!win.shown(cx, "proofread-hit-2"), "no results from excluded B or research");
    win.press(cx, "down");
    win.settle(cx);
    assert_eq!(win.items(cx), [Some(f.a.clone()), Some(folder)]);
    let pane = win.pane(cx, 1);
    assert_eq!(selected(cx, &pane), ((1, "「".len()), (1, "「何故か".len())));
    assert!(!win.editor_focused(cx, 1));
    win.press(cx, "enter");
    assert!(win.editor_focused(cx, 1));
    win.close(cx);
}

#[gpui::test]
fn a_closed_file_that_changed_after_the_scan_never_gets_the_old_selection(cx: &mut TestAppContext) {
    let (f, win) = story(cx, "なぜか静かだった。", "月夜のことだ。何故か静かだった。");
    win.click_on(cx, "spine-proofread");
    win.press(cx, "right enter enter enter");
    assert!(win.shown(cx, "proofread-hit-1"));
    fs::write(text_path(&f, &f.b), "雪。").unwrap();
    win.click_on(cx, "proofread-hit-1");
    win.settle(cx);
    assert!(win.shown(cx, "proofread-problem"));
    assert!(!win.shown(cx, "proofread-hit-1"));
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    assert_eq!(win.caret(cx, 0), (0, 0));
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "雪。");
    win.close(cx);
}

#[gpui::test]
fn opening_a_changed_file_outside_proofread_also_retires_the_old_report(cx: &mut TestAppContext) {
    let (f, win) = story(cx, "なぜか静かだった。", "月夜のことだ。何故か静かだった。");
    win.click_on(cx, "spine-proofread");
    win.press(cx, "right enter");
    assert!(win.shown(cx, "proofread-ready"));
    fs::write(text_path(&f, &f.b), "雪。").unwrap();
    win.open_item(cx, &f.b);
    win.settle(cx);
    assert!(win.shown(cx, "proofread-problem"));
    assert!(!win.shown(cx, "proofread-ready"));
    win.close(cx);
}

#[gpui::test]
fn outside_notes_and_synopses_do_not_retire_a_manuscript_scan(cx: &mut TestAppContext) {
    let (f, win) = story(cx, "なぜか静かだった。", "何故か静かだった。");
    win.click_on(cx, "spine-proofread");
    win.press(cx, "right enter enter");
    assert!(win.shown(cx, "proofread-row-0"));
    assert!(win.project(cx).read_with(cx, |m, _| m.open_doc(&f.b).is_none()));
    for kind in [TextKind::Notes, TextKind::Synopsis] {
        let path = win.project(cx).read_with(cx, |m, _| m.project().content_path(&f.b, kind));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "あとで確認").unwrap();
        outside(cx, &win, &[path]);
        assert!(win.shown(cx, "proofread-row-0"), "only {kind:?} changed");
    }
    let path = text_path(&f, &f.b);
    fs::write(&path, "雪。").unwrap();
    outside(cx, &win, &[path]);
    assert!(win.shown(cx, "proofread-problem"), "the body changed");
    win.close(cx);
}

#[gpui::test]
fn finishing_a_jump_cannot_take_focus_from_newer_input(cx: &mut TestAppContext) {
    let (_f, win) = story(cx, "なぜか静かだった。", "月夜のことだ。何故か静かだった。");
    win.click_on(cx, "spine-proofread");
    win.press(cx, "right enter enter enter");
    click_unparked(cx, win.window, "proofread-hit-1");
    assert!(win.pane(cx, 0).read_with(cx, |p, _| p.is_loading()));
    win.press(cx, "secondary-shift-p");
    win.settle(cx);
    win.type_text(cx, "proof");
    assert_eq!(win.ws.read_with(cx, |ws, cx| ws.finder().unwrap().read(cx).query(cx)), "proof");
    win.press(cx, "escape");
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "月夜のことだ。何故か静かだった。");
    assert_eq!(win.caret(cx, 0), (0, 0));
    win.close(cx);
}

#[gpui::test]
fn a_failed_read_does_not_turn_into_a_partial_manuscript_report(cx: &mut TestAppContext) {
    let (f, win) = story(cx, "なぜか静かだった。何故か胸が痛む。", "雪。");
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    let path = text_path(&f, &f.b);
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    win.click_on(cx, "spine-proofread");
    win.press(cx, "right enter");
    assert!(!win.shown(cx, "proofread-ready"));
    assert!(win.a11y(cx).contains("Could not read “B”"));
    win.press(cx, "left enter");
    assert!(win.shown(cx, "proofread-ready"), "A alone can still be scanned");
    win.close(cx);
}

#[gpui::test]
fn an_invalid_manuscript_document_is_named_in_the_scan_error(cx: &mut TestAppContext) {
    let (f, win) = story(cx, "朝。", "夜。");
    fs::write(text_path(&f, &f.b), "夜。\0朝。").unwrap();
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.click_on(cx, "spine-proofread");
    win.press(cx, "right enter");
    assert!(win.shown(cx, "proofread-problem"));
    assert!(!win.shown(cx, "proofread-ready"));
    let message = win.a11y(cx);
    assert!(message.contains("“B”") && message.contains("NUL"));
    win.close(cx);
}

#[gpui::test]
fn proofread_filters_the_same_scan_by_voice_and_ignores_a_habit_without_editing(cx: &mut TestAppContext) {
    let (_f, win) = story(cx, "ふと窓を見た。ふと立ち止まった。\n「ふと、何かが見えた。」", "雨。");
    let doc = win.doc(cx, 0);
    let before = text(cx, &doc);
    win.click_on(cx, "spine-proofread");
    win.click_on(cx, "proofread-scan");
    win.click_on(cx, "proofread-dialogue");
    win.click_on(cx, "proofread-topic-habits");
    assert!(win.shown(cx, "proofread-empty"), "only one in dialogue");
    win.click_on(cx, "proofread-singles");
    win.click_on(cx, "proofread-row-0");
    assert_eq!(win.caret(cx, 0), (1, "「ふと".len()));
    win.press(cx, "escape escape");
    win.click_on(cx, "proofread-narration");
    win.click_on(cx, "proofread-topic-habits");
    win.click_on(cx, "proofread-singles");
    win.click_on(cx, "proofread-row-0");
    assert!(win.shown(cx, "proofread-hit-1"));
    assert!(!win.shown(cx, "proofread-hit-2"));
    win.click_on(cx, "proofread-ignore");
    assert!(win.shown(cx, "proofread-empty"));
    win.click_on(cx, "proofread-show_hidden");
    assert!(win.shown(cx, "proofread-row-0"));
    assert_eq!(text(cx, &doc), before);
    win.close(cx);
}

#[gpui::test]
fn ignoring_a_word_keeps_the_position_in_the_list_even_at_the_end(cx: &mut TestAppContext) {
    let draft = "ガラス。ガラス。バナナ。バナナ。カーテン。カーテン。リボン。リボン。";
    let (_f, win) = story(cx, draft, "空。");
    win.click_on(cx, "spine-proofread");
    win.press(cx, "enter");
    win.click_on(cx, "proofread-topic-words");
    win.click_on(cx, "proofread-row-2");
    for next in ["リボン", "バナナ"] {
        win.click_on(cx, "proofread-ignore");
        win.press(cx, "enter");
        let pane = win.pane(cx, 0);
        let start = draft.find(next).unwrap();
        assert_eq!(selected(cx, &pane), ((0, start), (0, start + next.len())));
    }
    win.close(cx);
}

#[gpui::test]
fn ignoring_a_group_applies_across_voices_and_can_be_revealed_after_rescanning(cx: &mut TestAppContext) {
    let (_f, win) = story(cx, "なぜか眠い。なぜか寒い。\n「何故か胸が痛んだ。何故か足が止まった。」", "雪。");
    win.click_on(cx, "spine-proofread");
    win.press(cx, "enter");
    win.click_on(cx, "proofread-dialogue");
    win.click_on(cx, "proofread-topic-habits");
    win.click_on(cx, "proofread-row-0");
    win.click_on(cx, "proofread-ignore");
    win.press(cx, "escape");
    win.click_on(cx, "proofread-narration");
    win.click_on(cx, "proofread-topic-habits");
    assert!(win.shown(cx, "proofread-empty"), "ignoring 何故か in grouped mode also ignores なぜか");
    win.press(cx, "escape escape enter");
    win.click_on(cx, "proofread-topic-nearby");
    assert!(win.shown(cx, "proofread-empty"));
    win.click_on(cx, "proofread-show_hidden");
    assert!(win.shown(cx, "proofread-row-1"), "the two hidden repeats survived the scan");
    win.click_on(cx, "proofread-row-1");
    assert_eq!(win.caret(cx, 0), (1, "「何故か".len()));
    win.click_on(cx, "proofread-ignore");
    win.click_on(cx, "proofread-show_hidden");
    assert!(win.shown(cx, "proofread-row-1"), "restoring 何故か removed the original group ignore");
    win.press(cx, "escape home enter");
    win.click_on(cx, "proofread-row-0");
    assert!(win.shown(cx, "proofread-hit-3"), "all four spellings remain comparable");
    win.close(cx);
}

#[gpui::test]
fn the_project_name_index_protects_aliases_and_refreshes_only_when_applicable(cx: &mut TestAppContext) {
    use ruqoku_core::project::{Alias, PageNames};
    setup(cx);
    let f = fixture();
    set_texts(&f, "ルネフィア。ルネフィア。", "雪。");
    let (_, cast) = name_pages(&f, &["アーシャ"]);
    let win = open(cx, &f.root);
    win.open_item(cx, &f.a);
    win.click_on(cx, "spine-proofread");
    win.press(cx, "enter");
    win.click_on(cx, "proofread-topic-words");
    assert!(win.shown(cx, "proofread-row-0"));
    let project = win.project(cx);
    project.update(cx, |m, cx| m.command(cx, |p| p.rename(&f.b, "別の章")).unwrap());
    win.settle(cx);
    assert!(win.shown(cx, "proofread-row-0"), "an unrelated rename does not invalidate the text");
    let names = PageNames {
        aliases: vec![Alias { text: "ルネフィア".into(), ..Alias::default() }],
        ..PageNames::default()
    };
    project.update(cx, |m, cx| m.command(cx, |p| p.set_meta(&cast, MetaChange::Names(names))).unwrap());
    win.settle(cx);
    assert!(win.shown(cx, "proofread-problem"));
    win.click_on(cx, "proofread-scan");
    win.click_on(cx, "proofread-topic-words");
    assert!(win.shown(cx, "proofread-empty"), "the new alias is protected");
    win.close(cx);
}

#[gpui::test]
fn cancel_and_completion_return_keyboard_control_only_if_still_in_the_panel(cx: &mut TestAppContext) {
    let (_f, win) = story(cx, "なぜか静かだった。", "雪。");
    win.click_on(cx, "spine-proofread");
    let begin = |cx: &mut TestAppContext| {
        click_unparked(cx, win.window, "proofread-scan");
        while win.shown(cx, "proofread-scan") && cx.executor().tick() {
            win.with(cx, frame);
        }
        assert!(win.shown(cx, "proofread-cancel"));
        win.tab_from_button(cx);
    };
    begin(cx);
    win.press_focused_button(cx);
    assert!(win.shown(cx, "proofread-scan"));
    win.press(cx, "enter");
    assert!(win.shown(cx, "proofread-ready"), "Enter can start a new scan after Cancel");

    win.press(cx, "escape");
    begin(cx);
    win.settle(cx);
    assert!(win.shown(cx, "proofread-ready"));
    win.press(cx, "escape");
    assert!(win.shown(cx, "proofread-scan"), "Escape still works after Cancel disappears");

    begin(cx);
    win.focus_pane(cx, 0);
    win.settle(cx);
    assert!(win.shown(cx, "proofread-ready"));
    assert!(win.editor_focused(cx, 0));
    win.close(cx);
}

#[gpui::test]
fn switch_to_dialogue_from_the_keyboard(cx: &mut TestAppContext) {
    let (_f, win) = story(cx, "なぜか眠い。「何故か寒い。」", "雪。");
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.click_on(cx, "spine-proofread");
    win.press(cx, "enter");
    details::focus_on(cx, win.window, "All 10 40.0%");
    win.press(cx, "down down enter");
    win.click_on(cx, "proofread-topic-spelling");
    assert!(win.shown(cx, "proofread-empty"));
    win.click_on(cx, "proofread-mode-2");
    win.click_on(cx, "proofread-row-0");
    assert_eq!(win.caret(cx, 0), (0, "なぜか眠い。「何故か".len()));
    win.close(cx);
}

#[gpui::test]
fn a_local_spelling_pack_is_opt_in_and_removable(cx: &mut TestAppContext) {
    let (f, win) = story(cx, "さくら。桜。", "雨。");
    let pack = f._dir.path().join("spring.ruqpack");
    win.click_on(cx, "spine-proofread");
    for (line, valid) in [("さくら", false), ("さくら\t桜\n", true)] {
        fs::write(&pack, line).unwrap();
        win.click_on(cx, "proofread-add-pack");
        let path = pack.clone();
        cx.simulate_path_prompt_response(move |_| Some(vec![path]));
        win.settle(cx);
        assert_eq!(win.shown(cx, "proofread-pack-problem"), !valid);
        assert_eq!(win.shown(cx, "proofread-remove-pack"), valid);
    }
    win.click_on(cx, "proofread-scan");
    win.click_on(cx, "proofread-topic-spelling");
    win.click_on(cx, "proofread-row-0");
    assert!(win.shown(cx, "proofread-hit-1"));
    win.press(cx, "escape escape escape");
    win.click_on(cx, "proofread-remove-pack");
    win.press(cx, "enter");
    assert!(win.shown(cx, "proofread-ready"), "the panel still accepts keyboard input");
    win.click_on(cx, "proofread-topic-spelling");
    assert!(win.shown(cx, "proofread-empty"));
    win.close(cx);
}

#[gpui::test]
fn same_context_opens_only_the_matching_passages_without_losing_the_full_group(cx: &mut TestAppContext) {
    let story_text = "その朝なぜか胸が痛んだ。その朝何故か胸が痛んだ。翌朝なぜか足が止まった。";
    let (_f, win) = story(cx, story_text, "雪。");
    win.click_on(cx, "spine-proofread");
    win.press(cx, "enter enter");
    win.click_on(cx, "proofread-mode-1");
    win.click_on(cx, "proofread-row-0");
    assert!(win.shown(cx, "proofread-hit-1") && !win.shown(cx, "proofread-hit-2"));
    win.press(cx, "end");
    assert_eq!(win.caret(cx, 0), (0, "その朝なぜか胸が痛んだ。その朝何故か".len()));
    win.press(cx, "escape");
    win.click_on(cx, "proofread-mode-0");
    win.click_on(cx, "proofread-row-0");
    assert!(win.shown(cx, "proofread-hit-2"));
    win.close(cx);
}

#[gpui::test]
fn an_ending_run_can_show_just_the_matching_suffixes(cx: &mut TestAppContext) {
    let (_f, win) = story(cx, "歩きました。走った。戻りました。", "雪。");
    win.click_on(cx, "spine-proofread");
    win.press(cx, "enter");
    win.click_on(cx, "proofread-topic-endings");
    win.click_on(cx, "proofread-row-0");
    assert!(win.shown(cx, "proofread-hit-2"));
    win.click_on(cx, "proofread-form-1");
    assert!(win.shown(cx, "proofread-hit-1") && !win.shown(cx, "proofread-hit-2"));
    let pane = win.pane(cx, 0);
    assert_eq!(selected(cx, &pane), ((0, "歩き".len()), (0, "歩きました".len())));
    win.press(cx, "down");
    let start = "歩きました。走った。戻り".len();
    assert_eq!(selected(cx, &pane), ((0, start), (0, start + "ました".len())));
    win.close(cx);
}

#[gpui::test]
fn project_options_and_ignores_survive_reopen_but_local_packs_and_results_do_not(cx: &mut TestAppContext) {
    let (f, win) = story(cx, "ふと立ち止まった。ふと考えた。さくら。桜。", "雪。");
    let pack = f._dir.path().join("spring.ruqpack");
    fs::write(&pack, "さくら\t桜\n").unwrap();
    win.click_on(cx, "spine-proofread");
    win.click_on(cx, "proofread-add-pack");
    cx.simulate_path_prompt_response(move |_| Some(vec![pack]));
    win.settle(cx);
    assert!(win.shown(cx, "proofread-remove-pack"));
    win.click_on(cx, "proofread-ending_run");
    win.press(cx, "secondary-a");
    win.type_text(cx, "1");
    win.click_on(cx, "proofread-scan");
    assert!(win.shown(cx, "proofread-problem"), "one sentence cannot make a run");
    win.click_on(cx, "proofread-ending_run");
    win.press(cx, "secondary-a");
    win.type_text(cx, "2");
    win.click_on(cx, "proofread-scan");
    win.click_on(cx, "proofread-topic-habits");
    win.click_on(cx, "proofread-row-0");
    win.click_on(cx, "proofread-ignore");
    win.close(cx);

    let path = WorkspaceState::path_in(&f.root);
    let stored = fs::read_to_string(&path).unwrap();
    assert!(!stored.contains("spring.ruqpack") && !stored.contains("さくら") && !stored.contains("立ち止まった"));
    let options = WorkspaceState::load(&path).last_proofread.unwrap();
    assert_eq!(options.ignore, ["ふと"]);
    assert_eq!(options.ending_run, 2);
    let win = open(cx, &f.root);
    win.click_on(cx, "spine-proofread");
    assert!(win.shown(cx, "proofread-add-pack") && !win.shown(cx, "proofread-ready"));
    win.press(cx, "enter");
    win.click_on(cx, "proofread-topic-endings");
    assert!(win.shown(cx, "proofread-row-0"), "the threshold of two was restored");
    win.press(cx, "escape");
    win.click_on(cx, "proofread-topic-habits");
    assert!(win.shown(cx, "proofread-empty"));
    win.click_on(cx, "proofread-show_hidden");
    win.click_on(cx, "proofread-row-0");
    win.click_on(cx, "proofread-ignore");
    win.click_on(cx, "proofread-show_hidden");
    assert!(win.shown(cx, "proofread-row-0"));
    win.close(cx);
    assert!(WorkspaceState::load(&path).last_proofread.unwrap().ignore.is_empty());
}

#[gpui::test]
fn document_results_survive_a_detour_to_cards(cx: &mut TestAppContext) {
    let (f, win) = story(cx, "なぜか静かだった。何故か眠い。", "雨。");
    win.click_on(cx, "spine-proofread");
    win.press(cx, "enter enter");
    assert!(win.shown(cx, "proofread-row-0"));
    win.focus_pane(cx, 0);
    win.press(cx, "secondary-2");
    win.settle(cx);
    let pane = win.pane(cx, 0);
    assert!(pane.read_with(cx, |p, _| p.cards().is_some()));
    assert!(win.shown(cx, "proofread-row-0"), "cards have no new document to scan");
    win.click_on(cx, "proofread-back");
    win.click_on(cx, "proofread-rescan");
    win.click_on(cx, "proofread-topic-spelling");
    win.click_on(cx, "proofread-row-0");
    assert_eq!(win.items(cx), [Some(f.a.clone())]);
    assert_eq!(selected(cx, &pane), ((0, 0), (0, "なぜか".len())));
    win.close(cx);
}

#[gpui::test]
fn in_continuous_view_document_scope_follows_the_caret_and_hits_keep_the_view(cx: &mut TestAppContext) {
    let (f, win) = story(cx, "なぜか暗い。", "庭から、何故か光が射した。なぜか暖かい。");
    let manuscript = win.manuscript(cx);
    win.open_item(cx, &manuscript);
    win.ws(cx, |ws, w, cx| ws.open_in(0, &f.a, false, w, cx));
    win.click_on(cx, "spine-proofread");
    win.press(cx, "enter enter");
    assert!(win.shown(cx, "proofread-empty"));
    win.focus_pane(cx, 0);
    win.press(cx, if cfg!(target_os = "macos") { "cmd-down" } else { "ctrl-end" });
    assert_eq!(win.items(cx), [Some(f.b.clone())]);
    assert!(win.shown(cx, "proofread-scan"));
    win.click_on(cx, "proofread-scan");
    win.press(cx, "enter enter");
    assert_eq!(win.caret(cx, 0), (0, "庭から、何故か".len()));
    assert_eq!(win.continuous(cx, 0), [manuscript]);
    assert_eq!(win.sources(cx, 0), 2);
    assert!(win.shown(cx, "proofread-hit-1") && !win.shown(cx, "proofread-hit-2"));
    win.close(cx);
}

#[gpui::test]
fn a_scan_commits_the_current_composition_before_taking_its_snapshot(cx: &mut TestAppContext) {
    use gpui_kit::EntityInputHandler;
    let (_f, win) = story(cx, "なぜか静かだった。", "雪。");
    win.click_on(cx, "spine-proofread");
    win.focus_pane(cx, 0);
    win.press(cx, "end");
    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().unwrap().clone());
    win.with(cx, |w, cx| {
        editor.update(cx, |e, cx| e.replace_and_mark_text_in_range(None, "何故か寒い。", None, w, cx))
    });
    assert!(editor.read_with(cx, |e, _| e.is_composing()));
    win.click_on(cx, "proofread-scan");
    assert!(!editor.read_with(cx, |e, _| e.is_composing()));
    win.press(cx, "enter enter end");
    assert_eq!(win.caret(cx, 0), (0, "なぜか静かだった。何故か".len()));
    let doc = win.doc(cx, 0);
    assert_eq!(text(cx, &doc), "なぜか静かだった。何故か寒い。");
    win.close(cx);
}

#[gpui::test]
fn after_an_edit_the_shortcut_the_panel_shows_scans_again_from_the_manuscript(cx: &mut TestAppContext) {
    let (_f, win) = story(cx, "なぜか寒い。何故か眠い。", "雨。");
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    let doc = win.doc(cx, 0);
    win.press(cx, "f7");
    assert!(win.shown(cx, "proofread-scan") && !win.shown(cx, "proofread-ready"), "the first press only opens the panel");
    win.press(cx, "enter");
    win.settle(cx);
    assert!(win.shown(cx, "proofread-ready"));

    win.focus_pane(cx, 0);
    win.press(cx, "f7");
    win.settle(cx);
    assert!(win.shown(cx, "proofread-ready") && !win.editor_focused(cx, 0), "results still current are gone back to");

    win.focus_pane(cx, 0);
    win.press(cx, "end");
    win.type_text(cx, "雪。");
    win.settle(cx);
    assert!(win.shown(cx, "proofread-problem"));
    assert!(win.a11y(cx).contains("Press F7 to scan again"));
    win.press(cx, "f7");
    win.settle(cx);
    assert!(win.shown(cx, "proofread-ready"));
    win.press(cx, "enter enter");
    assert!(win.shown(cx, "proofread-hit-0"), "and the keyboard is in the results");
    assert_eq!(text(cx, &doc), "なぜか寒い。何故か眠い。雪。");
    win.close(cx);
}

#[gpui::test]
fn the_shortcut_scans_again_from_a_panes_own_window(cx: &mut TestAppContext) {
    let (f, win) = story(cx, "なぜか寒い。何故か眠い。", "雨。");
    win.press(cx, "f7 enter");
    win.settle(cx);
    let (window, _) = win.open_window(cx, &f.a);
    let child = Win { window, ws: win.ws.clone() };
    child.with(cx, |w, _| w.activate_window());
    child.settle(cx);
    child.type_text(cx, "雪。");
    child.settle(cx);
    assert!(win.shown(cx, "proofread-problem"));
    child.press(cx, "f7");
    win.settle(cx);
    assert!(win.shown(cx, "proofread-ready"));
    assert_eq!(cx.update(|cx| cx.active_window()), Some(win.window), "where the results are");
    win.close(cx);
}

#[gpui::test]
fn the_shortcut_scans_again_after_a_scan_that_could_not_read_the_text(cx: &mut TestAppContext) {
    let (_f, win) = story(cx, "なぜか寒い。\0", "雨。");
    win.press(cx, "f7 enter");
    win.settle(cx);
    assert!(win.shown(cx, "proofread-problem"));
    win.focus_pane(cx, 0);
    win.press(cx, "end backspace f7");
    win.settle(cx);
    assert!(win.shown(cx, "proofread-ready"));
    win.close(cx);
}

#[gpui::test]
fn the_panel_does_not_name_a_key_the_writer_gave_to_another_command(cx: &mut TestAppContext) {
    use ruqoku_core::keymap::{Keymap, Overrides};
    use ruqoku_editor::keymap;
    let (_f, win) = story(cx, "なぜか寒い。何故か眠い。", "雨。");
    cx.update(|cx| {
        let o = Overrides::parse("[workspace]\n\"ruqoku::SplitRight\" = [\"f7\"]\n").unwrap();
        keymap::install(Keymap::new(keymap::platform(cx), &o), cx);
    });
    gpui_kit::VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    win.click_on(cx, "spine-proofread");
    win.press(cx, "enter");
    win.settle(cx);
    win.focus_pane(cx, 0);
    win.type_text(cx, "雪。");
    win.settle(cx);
    let tree = win.a11y(cx);
    assert!(tree.contains("Scan again to update the results") && !tree.contains("Press F7"));
    win.close(cx);
}
