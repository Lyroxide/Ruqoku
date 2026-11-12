//! Editor commands and the default keymap (§5.5, §16.2, AR-17).
//!
//! Arrow keys are visual: the same key maps to a different logical movement
//! in each writing mode, chosen by key context rather than by conditionals in
//! handlers.

use gpui_kit::{App, KeyBinding};

gpui_kit::actions!(
    rq_editor,
    [
        PrevChar,
        NextChar,
        PrevLine,
        NextLine,
        PrevWord,
        NextWord,
        PrevPara,
        NextPara,
        LineStart,
        LineEnd,
        DocStart,
        DocEnd,
        PageBack,
        PageForward,
        SelectPrevChar,
        SelectNextChar,
        SelectPrevLine,
        SelectNextLine,
        SelectPrevWord,
        SelectNextWord,
        SelectPrevPara,
        SelectNextPara,
        SelectLineStart,
        SelectLineEnd,
        SelectDocStart,
        SelectDocEnd,
        SelectPageBack,
        SelectPageForward,
        SelectAll,
        Backspace,
        Delete,
        DeleteWordBack,
        DeleteWordForward,
        NewParagraph,
        InsertTab,
        Undo,
        Redo,
        Copy,
        Cut,
        Paste,
        PasteWithoutAssists,
        CopyPlainReading,
        Ruby,
        Emphasis,
        MarkStandard,
        MarkSesameFilled,
        MarkSesameOpen,
        MarkDotFilled,
        MarkDotOpen,
        MarkCircleFilled,
        MarkCircleOpen,
        MarkDoubleCircleFilled,
        MarkDoubleCircleOpen,
        MarkTriangleFilled,
        MarkTriangleOpen,
        QuickFix,
        RemoveAllPeriodWarnings,
        FormatIndentation,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        ToggleWritingMode,
        CancelPopover,
        ShowCharacterPalette,
    ]
);


/// A key binding whose `secondary-` modifier means Cmd on macOS and Ctrl
/// elsewhere (§16.1). The framework's static constructor does not resolve it.
pub fn kb<A: gpui_kit::Action>(keys: &'static str, action: A, context: Option<&str>) -> KeyBinding {
    let keys: &'static str = if keys.contains("secondary-") {
        let m = if cfg!(target_os = "macos") { "cmd-" } else { "ctrl-" };
        Box::leak(keys.replace("secondary-", m).into_boxed_str())
    } else {
        keys
    };
    KeyBinding::new(keys, action, context)
}

// IM-5: no editor shortcut is dispatched while a composition is active.
const H: &str = "RqEditor && !vertical && !composing";
const V: &str = "RqEditor && vertical && !composing";
const E: &str = "RqEditor && !composing";

fn movement(cx: &mut App) {
    let mut b: Vec<KeyBinding> = Vec::new();
    // Character and line movement (§5.5).
    b.extend([
        kb("left", PrevChar, Some(H)),
        kb("right", NextChar, Some(H)),
        kb("up", PrevLine, Some(H)),
        kb("down", NextLine, Some(H)),
        kb("shift-left", SelectPrevChar, Some(H)),
        kb("shift-right", SelectNextChar, Some(H)),
        kb("shift-up", SelectPrevLine, Some(H)),
        kb("shift-down", SelectNextLine, Some(H)),
        kb("up", PrevChar, Some(V)),
        kb("down", NextChar, Some(V)),
        kb("right", PrevLine, Some(V)),
        kb("left", NextLine, Some(V)),
        kb("shift-up", SelectPrevChar, Some(V)),
        kb("shift-down", SelectNextChar, Some(V)),
        kb("shift-right", SelectPrevLine, Some(V)),
        kb("shift-left", SelectNextLine, Some(V)),
        kb("pageup", PageBack, Some(E)),
        kb("pagedown", PageForward, Some(E)),
        kb("shift-pageup", SelectPageBack, Some(E)),
        kb("shift-pagedown", SelectPageForward, Some(E)),
    ]);
    if cfg!(target_os = "macos") {
        b.extend([
            // Option + character direction: word; Option + line direction: paragraph.
            kb("alt-left", PrevWord, Some(H)),
            kb("alt-right", NextWord, Some(H)),
            kb("alt-up", PrevPara, Some(H)),
            kb("alt-down", NextPara, Some(H)),
            kb("alt-up", PrevWord, Some(V)),
            kb("alt-down", NextWord, Some(V)),
            kb("alt-right", PrevPara, Some(V)),
            kb("alt-left", NextPara, Some(V)),
            kb("alt-shift-left", SelectPrevWord, Some(H)),
            kb("alt-shift-right", SelectNextWord, Some(H)),
            kb("alt-shift-up", SelectPrevPara, Some(H)),
            kb("alt-shift-down", SelectNextPara, Some(H)),
            kb("alt-shift-up", SelectPrevWord, Some(V)),
            kb("alt-shift-down", SelectNextWord, Some(V)),
            kb("alt-shift-right", SelectPrevPara, Some(V)),
            kb("alt-shift-left", SelectNextPara, Some(V)),
            // Cmd + character direction: line ends; Cmd + line direction: document ends.
            kb("cmd-left", LineStart, Some(H)),
            kb("cmd-right", LineEnd, Some(H)),
            kb("cmd-up", DocStart, Some(H)),
            kb("cmd-down", DocEnd, Some(H)),
            kb("cmd-up", LineStart, Some(V)),
            kb("cmd-down", LineEnd, Some(V)),
            kb("cmd-right", DocStart, Some(V)),
            kb("cmd-left", DocEnd, Some(V)),
            kb("cmd-shift-left", SelectLineStart, Some(H)),
            kb("cmd-shift-right", SelectLineEnd, Some(H)),
            kb("cmd-shift-up", SelectDocStart, Some(H)),
            kb("cmd-shift-down", SelectDocEnd, Some(H)),
            kb("cmd-shift-up", SelectLineStart, Some(V)),
            kb("cmd-shift-down", SelectLineEnd, Some(V)),
            kb("cmd-shift-right", SelectDocStart, Some(V)),
            kb("cmd-shift-left", SelectDocEnd, Some(V)),
            kb("home", LineStart, Some(E)),
            kb("end", LineEnd, Some(E)),
            kb("shift-home", SelectLineStart, Some(E)),
            kb("shift-end", SelectLineEnd, Some(E)),
            kb("alt-backspace", DeleteWordBack, Some(E)),
            kb("alt-delete", DeleteWordForward, Some(E)),
            kb("ctrl-cmd-space", ShowCharacterPalette, Some(E)),
        ]);
    } else {
        b.extend([
            kb("ctrl-left", PrevWord, Some(H)),
            kb("ctrl-right", NextWord, Some(H)),
            kb("ctrl-up", PrevPara, Some(H)),
            kb("ctrl-down", NextPara, Some(H)),
            kb("ctrl-up", PrevWord, Some(V)),
            kb("ctrl-down", NextWord, Some(V)),
            kb("ctrl-right", PrevPara, Some(V)),
            kb("ctrl-left", NextPara, Some(V)),
            kb("ctrl-shift-left", SelectPrevWord, Some(H)),
            kb("ctrl-shift-right", SelectNextWord, Some(H)),
            kb("ctrl-shift-up", SelectPrevPara, Some(H)),
            kb("ctrl-shift-down", SelectNextPara, Some(H)),
            kb("ctrl-shift-up", SelectPrevWord, Some(V)),
            kb("ctrl-shift-down", SelectNextWord, Some(V)),
            kb("ctrl-shift-right", SelectPrevPara, Some(V)),
            kb("ctrl-shift-left", SelectNextPara, Some(V)),
            kb("home", LineStart, Some(E)),
            kb("end", LineEnd, Some(E)),
            kb("shift-home", SelectLineStart, Some(E)),
            kb("shift-end", SelectLineEnd, Some(E)),
            kb("ctrl-home", DocStart, Some(E)),
            kb("ctrl-end", DocEnd, Some(E)),
            kb("ctrl-shift-home", SelectDocStart, Some(E)),
            kb("ctrl-shift-end", SelectDocEnd, Some(E)),
            kb("ctrl-backspace", DeleteWordBack, Some(E)),
            kb("ctrl-delete", DeleteWordForward, Some(E)),
            kb("ctrl-y", Redo, Some(E)),
        ]);
    }
    cx.bind_keys(b);
}

pub fn bind_keys(cx: &mut App) {
    movement(cx);
    cx.bind_keys([
        kb("backspace", Backspace, Some(E)),
        kb("shift-backspace", Backspace, Some(E)),
        kb("delete", Delete, Some(E)),
        kb("enter", NewParagraph, Some(E)),
        kb("shift-enter", NewParagraph, Some(E)),
        kb("tab", InsertTab, Some(E)),
        kb("secondary-a", SelectAll, Some(E)),
        kb("secondary-z", Undo, Some(E)),
        kb("secondary-shift-z", Redo, Some(E)),
        kb("secondary-c", Copy, Some(E)),
        kb("secondary-x", Cut, Some(E)),
        kb("secondary-v", Paste, Some(E)),
        kb("secondary-shift-v", PasteWithoutAssists, Some(E)),
        kb("secondary-r", Ruby, Some(E)),
        kb("secondary-shift-r", Emphasis, Some(E)),
        kb("secondary-b", Emphasis, Some(E)),
        kb("secondary-.", QuickFix, Some(E)),
        kb("secondary-=", ZoomIn, Some(E)),
        kb("secondary-+", ZoomIn, Some(E)),
        kb("secondary--", ZoomOut, Some(E)),
        kb("secondary-0", ZoomReset, Some(E)),
        kb("secondary-shift-t", ToggleWritingMode, Some(E)),
        kb("escape", CancelPopover, Some("RqRubyPopover")),
    ]);
}
