//! The notes in the margin, and where they lead.

use super::*;
use gpui_kit::VisualTestContext;
use ruqoku_core::comments::Kind;
use ruqoku_core::settings::HeadMargin;
use ruqoku_core::workspace::InspectorTab;

/// The first pane's notes, written out however narrow it is.
fn notes(cx: &mut TestAppContext, win: &Win) -> Vec<(Vec<String>, Bounds<gpui_kit::Pixels>)> {
    win.with(cx, frame);
    let editor = win.pane(cx, 0).read_with(cx, |p, _| p.editor().cloned()).expect("an editor");
    let notes = editor.read_with(cx, |e, _| e.head_notes());
    notes.into_iter().map(|n| (n.comments, n.bounds)).collect()
}

fn press(cx: &mut TestAppContext, win: &Win, note: &str) {
    let all = notes(cx, win);
    let found = all.iter().find(|(ids, _)| ids.iter().eq([note]));
    let at = found.unwrap_or_else(|| panic!("{note} among {all:?}")).1.center();
    win.click_at(cx, at.x.as_f32(), at.y.as_f32());
    win.settle(cx);
}

fn open_with_notes(cx: &mut TestAppContext, f: &Fixture, item: &ItemId) -> Win {
    cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.head_notes.margin = Some(HeadMargin::Full)));
    let win = open(cx, &f.root);
    win.open_item(cx, item);
    win.settle(cx);
    // The other documents' notes are read a little later.
    win.wait(cx, 1000);
    win.settle(cx);
    win
}

#[gpui::test]
fn a_note_leads_to_the_panel_and_foreshadowing_to_its_two_ends(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let (planted, _) = plant(&f);
    let win = open_with_notes(cx, &f, &f.a);
    win.ws(cx, |ws, w, cx| ws.inspector().update(cx, |i, cx| i.set_tab(InspectorTab::Details, w, cx)));
    let caret = win.caret(cx, 0);
    let revision = win.doc(cx, 0).read_with(cx, |m, _| {
        m.comments().iter().find(|c| c.kind == Kind::REVISION).expect("the revision note").id.clone()
    });
    press(cx, &win, &revision);
    assert_eq!(win.ws.read_with(cx, |ws, cx| ws.inspector().read(cx).tab()), InspectorTab::Comments);
    assert!(!win.shown(cx, "thread"));
    assert_eq!(win.caret(cx, 0), caret, "the caret stays where it is");

    press(cx, &win, &planted.id);
    assert!(win.shown(cx, "thread"), "both ends of the foreshadowing");
    win.close(cx);
}

#[gpui::test]
fn a_link_in_the_margin_says_where_it_leads_and_leads_there(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    let (_, links) = plant(&f);
    let win = open_with_notes(cx, &f, &f.b);
    VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    let tree = win.a11y(cx);
    assert!(tree.contains("Link 1 “古い鍵” in A"), "one to a note says so: {tree}");
    // It has a number if its line has the other links too.
    assert!(["\"Link A\"", "\"Link 3 A\""].iter().any(|said| tree.contains(said)), "one to a scene: {tree}");
    press(cx, &win, &links[2].id);
    assert!(win.items(cx).contains(&Some(f.a.clone())), "{:?}", win.items(cx));
    win.close(cx);
}

#[gpui::test]
fn the_name_of_a_link_in_the_margin_follows_the_language(cx: &mut TestAppContext) {
    setup(cx);
    let f = fixture();
    plant(&f);
    let win = open_with_notes(cx, &f, &f.b);
    VisualTestContext::from_window(win.window, cx).simulate_accessibility_activation();
    assert!(win.a11y(cx).contains("“古い鍵” in A"));
    cx.update(|cx| cx.global_mut::<EditorConfig>().update_settings(|s| s.language = Some(Lang::Ja)));
    win.settle(cx);
    let tree = win.a11y(cx);
    assert!(tree.contains("Aの「古い鍵」") && !tree.contains("“古い鍵” in A"), "{tree}");
    win.close(cx);
}

#[gpui::test]
fn a_font_is_named_in_its_regular_weight(cx: &mut TestAppContext) {
    use ruqoku_core::font::FamilyId;
    setup(cx);
    let fonts = cx.read_global::<EditorConfig, _>(|c, _| c.engine().fonts.clone());
    for family in ["noto-sans-jp", "noto-serif-jp"] {
        let id = FamilyId::Bundled(family.into());
        let (bold, regular) = (fonts.load(&id, 700).unwrap(), fonts.load(&id, 400).unwrap());
        let shown = cx.update(|cx| ruqoku_ui::fonts_ui::ensure_gpui_family(&id, cx)).expect("a face to draw it in");
        assert_eq!(shown, fonts.face(regular).private_name);
        assert_ne!(shown, fonts.face(bold).private_name, "though the headings have loaded that one too");
    }
}
