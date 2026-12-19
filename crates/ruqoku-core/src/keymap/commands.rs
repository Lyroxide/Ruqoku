use super::{Platform, Scope};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum On {
    Any,
    Mac,
    Pc,
}
use On::{Any, Mac, Pc};

impl On {
    fn includes(self, p: Platform) -> bool {
        match self {
            Any => true,
            Mac => p == Platform::Mac,
            Pc => p == Platform::Other,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Command {
    /// The action's name, such as `rq_editor::Ruby`; also the key in `keymap.toml`.
    pub id: &'static str,
    /// The catalogue key of its name.
    pub label: &'static str,
    /// Where it applies, which the shortcut editor shows and binds in.
    /// Its default keys are in this scope, or for an editor command
    /// in one of the editor's writing modes.
    pub scope: Scope,
    /// Whether the command palette lists it. Caret movement and keys
    /// that only mean something inside one control are left out.
    pub palette: bool,
    defaults: Defaults,
}

impl Command {
    /// The default keys on `platform`, in each scope, as written in the table.
    pub fn defaults(&self, platform: Platform) -> impl Iterator<Item = (Scope, &'static str)> + '_ {
        self.defaults.iter().filter(move |(_, on, _)| on.includes(platform)).map(|&(s, _, k)| (s, k))
    }
}

pub fn command(id: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.id == id)
}

type Defaults = &'static [(Scope, On, &'static str)];

const fn shown(id: &'static str, label: &'static str, scope: Scope, defaults: Defaults) -> Command {
    Command { id, label, scope, palette: true, defaults }
}

const fn hidden(id: &'static str, label: &'static str, scope: Scope, defaults: Defaults) -> Command {
    Command { id, label, scope, palette: false, defaults }
}

const G: Scope = Scope::Global;
const W: Scope = Scope::Workspace;
const E: Scope = Scope::Editor;
const H: Scope = Scope::EditorHorizontal;
const V: Scope = Scope::EditorVertical;
const T: Scope = Scope::Tree;
const O: Scope = Scope::Outline;
const C: Scope = Scope::Chooser;

/// Every command. `secondary-` is Cmd on macOS and Ctrl elsewhere.
pub static COMMANDS: &[Command] = &[
    hidden("rq_editor::PrevChar", "cmd.prev_char", E, &[(H, Any, "left"), (V, Any, "up")]),
    hidden("rq_editor::NextChar", "cmd.next_char", E, &[(H, Any, "right"), (V, Any, "down")]),
    hidden("rq_editor::PrevLine", "cmd.prev_line", E, &[(H, Any, "up"), (V, Any, "right")]),
    hidden("rq_editor::NextLine", "cmd.next_line", E, &[(H, Any, "down"), (V, Any, "left")]),
    hidden(
        "rq_editor::PrevWord",
        "cmd.prev_word",
        E,
        &[(H, Mac, "alt-left"), (V, Mac, "alt-up"), (H, Pc, "ctrl-left"), (V, Pc, "ctrl-up")],
    ),
    hidden(
        "rq_editor::NextWord",
        "cmd.next_word",
        E,
        &[(H, Mac, "alt-right"), (V, Mac, "alt-down"), (H, Pc, "ctrl-right"), (V, Pc, "ctrl-down")],
    ),
    hidden(
        "rq_editor::PrevPara",
        "cmd.prev_para",
        E,
        &[(H, Mac, "alt-up"), (V, Mac, "alt-right"), (H, Pc, "ctrl-up"), (V, Pc, "ctrl-right")],
    ),
    hidden(
        "rq_editor::NextPara",
        "cmd.next_para",
        E,
        &[(H, Mac, "alt-down"), (V, Mac, "alt-left"), (H, Pc, "ctrl-down"), (V, Pc, "ctrl-left")],
    ),
    hidden("rq_editor::LineStart", "cmd.line_start", E, &[(H, Mac, "cmd-left"), (V, Mac, "cmd-up"), (E, Any, "home")]),
    hidden("rq_editor::LineEnd", "cmd.line_end", E, &[(H, Mac, "cmd-right"), (V, Mac, "cmd-down"), (E, Any, "end")]),
    hidden(
        "rq_editor::DocStart",
        "cmd.doc_start",
        E,
        &[(H, Mac, "cmd-up"), (V, Mac, "cmd-right"), (E, Pc, "ctrl-home")],
    ),
    hidden("rq_editor::DocEnd", "cmd.doc_end", E, &[(H, Mac, "cmd-down"), (V, Mac, "cmd-left"), (E, Pc, "ctrl-end")]),
    hidden("rq_editor::PageBack", "cmd.page_back", E, &[(E, Any, "pageup")]),
    hidden("rq_editor::PageForward", "cmd.page_forward", E, &[(E, Any, "pagedown")]),
    hidden("rq_editor::SelectPrevChar", "cmd.select_prev_char", E, &[(H, Any, "shift-left"), (V, Any, "shift-up")]),
    hidden("rq_editor::SelectNextChar", "cmd.select_next_char", E, &[(H, Any, "shift-right"), (V, Any, "shift-down")]),
    hidden("rq_editor::SelectPrevLine", "cmd.select_prev_line", E, &[(H, Any, "shift-up"), (V, Any, "shift-right")]),
    hidden("rq_editor::SelectNextLine", "cmd.select_next_line", E, &[(H, Any, "shift-down"), (V, Any, "shift-left")]),
    hidden(
        "rq_editor::SelectPrevWord",
        "cmd.select_prev_word",
        E,
        &[(H, Mac, "alt-shift-left"), (V, Mac, "alt-shift-up"), (H, Pc, "ctrl-shift-left"), (V, Pc, "ctrl-shift-up")],
    ),
    hidden(
        "rq_editor::SelectNextWord",
        "cmd.select_next_word",
        E,
        &[
            (H, Mac, "alt-shift-right"),
            (V, Mac, "alt-shift-down"),
            (H, Pc, "ctrl-shift-right"),
            (V, Pc, "ctrl-shift-down"),
        ],
    ),
    hidden(
        "rq_editor::SelectPrevPara",
        "cmd.select_prev_para",
        E,
        &[(H, Mac, "alt-shift-up"), (V, Mac, "alt-shift-right"), (H, Pc, "ctrl-shift-up"), (V, Pc, "ctrl-shift-right")],
    ),
    hidden(
        "rq_editor::SelectNextPara",
        "cmd.select_next_para",
        E,
        &[
            (H, Mac, "alt-shift-down"),
            (V, Mac, "alt-shift-left"),
            (H, Pc, "ctrl-shift-down"),
            (V, Pc, "ctrl-shift-left"),
        ],
    ),
    hidden(
        "rq_editor::SelectLineStart",
        "cmd.select_line_start",
        E,
        &[(H, Mac, "cmd-shift-left"), (V, Mac, "cmd-shift-up"), (E, Any, "shift-home")],
    ),
    hidden(
        "rq_editor::SelectLineEnd",
        "cmd.select_line_end",
        E,
        &[(H, Mac, "cmd-shift-right"), (V, Mac, "cmd-shift-down"), (E, Any, "shift-end")],
    ),
    hidden(
        "rq_editor::SelectDocStart",
        "cmd.select_doc_start",
        E,
        &[(H, Mac, "cmd-shift-up"), (V, Mac, "cmd-shift-right"), (E, Pc, "ctrl-shift-home")],
    ),
    hidden(
        "rq_editor::SelectDocEnd",
        "cmd.select_doc_end",
        E,
        &[(H, Mac, "cmd-shift-down"), (V, Mac, "cmd-shift-left"), (E, Pc, "ctrl-shift-end")],
    ),
    hidden("rq_editor::SelectPageBack", "cmd.select_page_back", E, &[(E, Any, "shift-pageup")]),
    hidden("rq_editor::SelectPageForward", "cmd.select_page_forward", E, &[(E, Any, "shift-pagedown")]),
    shown("rq_editor::SelectAll", "cmd.select_all", E, &[(E, Any, "secondary-a")]),
    hidden("rq_editor::Backspace", "cmd.backspace", E, &[(E, Any, "backspace"), (E, Any, "shift-backspace")]),
    hidden("rq_editor::Delete", "cmd.delete", E, &[(E, Any, "delete")]),
    hidden(
        "rq_editor::DeleteWordBack",
        "cmd.delete_word_back",
        E,
        &[(E, Mac, "alt-backspace"), (E, Pc, "ctrl-backspace")],
    ),
    hidden(
        "rq_editor::DeleteWordForward",
        "cmd.delete_word_forward",
        E,
        &[(E, Mac, "alt-delete"), (E, Pc, "ctrl-delete")],
    ),
    hidden("rq_editor::NewParagraph", "cmd.new_paragraph", E, &[(E, Any, "enter"), (E, Any, "shift-enter")]),
    hidden("rq_editor::InsertTab", "cmd.insert_tab", E, &[(E, Any, "tab")]),
    shown("rq_editor::Undo", "cmd.undo", E, &[(E, Any, "secondary-z")]),
    shown("rq_editor::Redo", "cmd.redo", E, &[(E, Any, "secondary-shift-z"), (E, Pc, "ctrl-y")]),
    shown("rq_editor::Copy", "cmd.copy", E, &[(E, Any, "secondary-c")]),
    shown("rq_editor::Cut", "cmd.cut", E, &[(E, Any, "secondary-x")]),
    shown("rq_editor::Paste", "cmd.paste", E, &[(E, Any, "secondary-v")]),
    shown("rq_editor::PasteWithoutAssists", "cmd.paste_without_assists", E, &[(E, Any, "secondary-shift-v")]),
    shown("rq_editor::CopyPlainReading", "cmd.copy_plain_reading", E, &[]),
    shown("rq_editor::Ruby", "cmd.ruby", E, &[(E, Any, "secondary-r")]),
    shown("rq_editor::Emphasis", "cmd.emphasis", E, &[(E, Any, "secondary-shift-r"), (E, Any, "secondary-b")]),
    shown("rq_editor::AddComment", "cmd.add_comment", E, &[(E, Any, "secondary-alt-m")]),
    shown("rq_editor::MarkStandard", "cmd.mark_standard", E, &[]),
    shown("rq_editor::MarkSesameFilled", "cmd.mark_sesame_filled", E, &[]),
    shown("rq_editor::MarkSesameOpen", "cmd.mark_sesame_open", E, &[]),
    shown("rq_editor::MarkDotFilled", "cmd.mark_dot_filled", E, &[]),
    shown("rq_editor::MarkDotOpen", "cmd.mark_dot_open", E, &[]),
    shown("rq_editor::MarkCircleFilled", "cmd.mark_circle_filled", E, &[]),
    shown("rq_editor::MarkCircleOpen", "cmd.mark_circle_open", E, &[]),
    shown("rq_editor::MarkDoubleCircleFilled", "cmd.mark_double_circle_filled", E, &[]),
    shown("rq_editor::MarkDoubleCircleOpen", "cmd.mark_double_circle_open", E, &[]),
    shown("rq_editor::MarkTriangleFilled", "cmd.mark_triangle_filled", E, &[]),
    shown("rq_editor::MarkTriangleOpen", "cmd.mark_triangle_open", E, &[]),
    hidden(
        "rq_editor::CancelPopover",
        "cmd.cancel_popover",
        Scope::RubyPopover,
        &[(Scope::RubyPopover, Any, "escape")],
    ),
    hidden(
        "rq_editor::NextNoteKind",
        "cmd.next_note_kind",
        Scope::RubyPopover,
        &[(Scope::RubyPopover, Any, "tab"), (Scope::RubyPopover, Any, "shift-tab")],
    ),
    shown("rq_editor::QuickFix", "cmd.quick_fix", E, &[(E, Any, "secondary-.")]),
    shown("rq_editor::RemoveAllPeriodWarnings", "cmd.remove_all_period_warnings", E, &[]),
    shown("rq_editor::FormatIndentation", "cmd.format_indentation", E, &[]),
    shown("rq_editor::ZoomIn", "cmd.zoom_in", E, &[(E, Any, "secondary-="), (E, Any, "secondary-+")]),
    shown("rq_editor::ZoomOut", "cmd.zoom_out", E, &[(E, Any, "secondary--")]),
    shown("rq_editor::ZoomReset", "cmd.zoom_reset", E, &[(E, Any, "secondary-0")]),
    shown("rq_editor::ToggleWritingMode", "cmd.toggle_writing_mode", W, &[(W, Any, "secondary-shift-t")]),
    shown("rq_editor::ShowCharacterPalette", "cmd.show_character_palette", E, &[(E, Mac, "ctrl-cmd-space")]),
    shown("ruqoku::NewProject", "cmd.new_project", G, &[]),
    shown("ruqoku::OpenProject", "cmd.open_project", G, &[(G, Any, "secondary-o")]),
    shown("ruqoku::CloseProject", "cmd.close_project", G, &[]),
    shown("ruqoku::Quit", "cmd.quit", G, &[(G, Any, "secondary-q")]),
    hidden("ruqoku::CloseWindow", "cmd.close_window", G, &[]),
    shown("ruqoku::OpenSettings", "cmd.open_settings", G, &[(G, Any, "secondary-,")]),
    shown("ruqoku::OpenKeyboardShortcuts", "cmd.open_keyboard_shortcuts", G, &[]),
    shown("ruqoku::UserGuide", "cmd.guide", G, &[(G, Any, "f1")]),
    shown("ruqoku::About", "cmd.about", G, &[]),
    hidden("ruqoku::CloseSettings", "cmd.close_settings", Scope::Settings, &[(Scope::Settings, Any, "escape")]),
    hidden(
        "ruqoku::FocusSettingsSearch",
        "cmd.focus_settings_search",
        Scope::Settings,
        &[(Scope::Settings, Any, "secondary-f")],
    ),
    hidden(
        "ruqoku::NextSettingsTab",
        "cmd.next_settings_tab",
        Scope::Settings,
        &[(Scope::Settings, Any, "ctrl-pagedown"), (Scope::Settings, Any, "ctrl-tab")],
    ),
    hidden(
        "ruqoku::PreviousSettingsTab",
        "cmd.previous_settings_tab",
        Scope::Settings,
        &[(Scope::Settings, Any, "ctrl-pageup"), (Scope::Settings, Any, "ctrl-shift-tab")],
    ),
    shown("ruqoku::SaveNow", "cmd.save_now", W, &[(W, Any, "secondary-s")]),
    shown("ruqoku::NewDocument", "cmd.new_document", W, &[(W, Any, "secondary-n")]),
    shown("ruqoku::NewFromTemplate", "sheet.create", W, &[]),
    shown("ruqoku::SaveDocumentTemplate", "sheet.save_doc", W, &[]),
    shown("ruqoku::SaveProjectTemplate", "sheet.save_project", W, &[]),
    shown("ruqoku::NewFolder", "cmd.new_folder", W, &[(W, Any, "secondary-shift-n")]),
    shown("ruqoku::ToggleTree", "cmd.toggle_tree", W, &[(W, Any, "secondary-shift-l")]),
    shown("ruqoku::ShowCollections", "cmd.show_collections", W, &[]),
    shown("ruqoku::ToggleInspector", "cmd.toggle_inspector", W, &[(W, Any, "secondary-shift-i")]),
    shown("ruqoku::ToggleContinuous", "cmd.toggle_continuous", W, &[(W, Any, "secondary-1")]),
    shown("ruqoku::ViewCards", "cmd.view_cards", W, &[(W, Any, "secondary-2")]),
    shown("ruqoku::ViewOutline", "cmd.view_outline", W, &[(W, Any, "secondary-3")]),
    shown(
        "ruqoku::ToggleFocusMode",
        "cmd.toggle_focus_mode",
        G,
        &[(G, Any, "secondary-shift-enter"), (G, Pc, "f11")],
    ),
    shown("ruqoku::ShowFocusBar", "cmd.show_focus_bar", W, &[]),
    shown("ruqoku::ToggleTypewriterScrolling", "cmd.toggle_typewriter", W, &[]),
    shown("ruqoku::ToggleInvisibleCharacters", "cmd.toggle_invisibles", W, &[]),
    shown("ruqoku::ToggleNameUnderlines", "cmd.toggle_name_underlines", W, &[]),
    shown("ruqoku::OpenProjectSettings", "cmd.open_project_settings", W, &[]),
    shown("ruqoku::OpenTargets", "cmd.open_targets", W, &[]),
    shown("ruqoku::OpenStatistics", "cmd.open_statistics", W, &[]),
    shown("ruqoku::OpenWritingHistory", "cmd.open_writing_history", W, &[]),
    shown("ruqoku::ResetSession", "cmd.reset_session", W, &[]),
    shown("ruqoku::OpenComments", "cmd.open_comments", W, &[]),
    shown("ruqoku::OpenSnapshots", "cmd.open_snapshots", W, &[]),
    shown("ruqoku::OpenRelated", "cmd.open_related", W, &[]),
    shown("ruqoku::ShowForeshadowing", "cmd.show_foreshadowing", W, &[]),
    shown("ruqoku::EmptyTrash", "cmd.empty_trash", W, &[]),
    shown("ruqoku::Duplicate", "cmd.duplicate", W, &[]),
    shown("ruqoku::ConvertItem", "cmd.convert_item", W, &[]),
    shown("ruqoku::ToggleLockDocument", "cmd.toggle_lock_document", W, &[]),
    shown("ruqoku::ToggleModeLock", "cmd.toggle_mode_lock", W, &[]),
    shown("ruqoku::NextWarning", "cmd.next_warning", W, &[]),
    shown("ruqoku::DismissNotices", "cmd.dismiss_notices", W, &[]),
    shown("ruqoku::CopyForPosting", "cmd.copy_for_posting", W, &[(W, Any, "secondary-shift-c")]),
    shown("ruqoku::CopyKakuyomu", "cmd.copy_kakuyomu", W, &[]),
    shown("ruqoku::CopyNarou", "cmd.copy_narou", W, &[]),
    shown("ruqoku::CopyPlainReadings", "cmd.copy_plain_readings", W, &[]),
    shown("ruqoku::CopyPlainText", "cmd.copy_plain_text", W, &[]),
    shown("ruqoku::Export", "cmd.export", W, &[(W, Any, "secondary-shift-e")]),
    shown("ruqoku::PrintPreview", "cmd.print_preview", W, &[(W, Any, "f8")]),
    shown("ruqoku::ImportTextFiles", "cmd.import_text_files", W, &[]),
    shown("ruqoku::ImportImage", "cmd.import_image", W, &[]),
    shown("ruqoku::LinkImage", "cmd.link_image", W, &[]),
    shown("ruqoku::AddWebPage", "cmd.add_web_page", W, &[]),
    shown("ruqoku::RotateImageLeft", "cmd.rotate_image_left", W, &[]),
    shown("ruqoku::RotateImageRight", "cmd.rotate_image_right", W, &[]),
    shown("ruqoku::SplitRight", "cmd.split_right", W, &[(W, Any, "secondary-\\")]),
    shown("ruqoku::SplitDown", "cmd.split_down", W, &[(W, Any, "secondary-shift-\\")]),
    shown("ruqoku::ClosePane", "cmd.close_pane", W, &[(W, Any, "secondary-w")]),
    shown("ruqoku::FocusPaneLeft", "cmd.focus_pane_left", W, &[(W, Any, "secondary-alt-left")]),
    shown("ruqoku::FocusPaneRight", "cmd.focus_pane_right", W, &[(W, Any, "secondary-alt-right")]),
    shown("ruqoku::FocusPaneUp", "cmd.focus_pane_up", W, &[(W, Any, "secondary-alt-up")]),
    shown("ruqoku::FocusPaneDown", "cmd.focus_pane_down", W, &[(W, Any, "secondary-alt-down")]),
    shown("ruqoku::SwapPaneLeft", "cmd.swap_pane_left", W, &[(W, Any, "secondary-alt-shift-left")]),
    shown("ruqoku::SwapPaneRight", "cmd.swap_pane_right", W, &[(W, Any, "secondary-alt-shift-right")]),
    shown("ruqoku::SwapPaneUp", "cmd.swap_pane_up", W, &[(W, Any, "secondary-alt-shift-up")]),
    shown("ruqoku::SwapPaneDown", "cmd.swap_pane_down", W, &[(W, Any, "secondary-alt-shift-down")]),
    shown("ruqoku::ToggleLockPane", "cmd.toggle_lock_pane", W, &[]),
    shown("ruqoku::GoBack", "cmd.go_back", W, &[(W, Pc, "alt-left"), (W, Mac, "cmd-[")]),
    shown("ruqoku::GoForward", "cmd.go_forward", W, &[(W, Pc, "alt-right"), (W, Mac, "cmd-]")]),
    shown("ruqoku::PreviousDocument", "cmd.previous_document", W, &[(W, Any, "alt-pageup")]),
    shown("ruqoku::NextDocument", "cmd.next_document", W, &[(W, Any, "alt-pagedown")]),
    shown("ruqoku::SplitAtCaret", "cmd.split_at_caret", W, &[(W, Any, "secondary-k")]),
    shown("ruqoku::SplitWithTitle", "cmd.split_with_title", W, &[(W, Any, "secondary-shift-k")]),
    shown("ruqoku::Merge", "cmd.merge", W, &[(W, Any, "secondary-shift-m")]),
    shown("ruqoku::TakeSnapshot", "cmd.take_snapshot", W, &[(W, Any, "secondary-shift-s")]),
    shown("ruqoku::TakeSnapshotTitled", "cmd.take_snapshot_titled", W, &[]),
    shown("ruqoku::NextChange", "cmd.next_change", Scope::Compare, &[(Scope::Compare, Any, "f7")]),
    shown("ruqoku::PreviousChange", "cmd.previous_change", Scope::Compare, &[(Scope::Compare, Any, "shift-f7")]),
    shown("ruqoku::OtherVersion", "cmd.other_version", Scope::Compare, &[(Scope::Compare, Any, "f6")]),
    shown("ruqoku::ToggleSideBySide", "cmd.toggle_side_by_side", Scope::Compare, &[]),
    shown("ruqoku::QuickOpen", "cmd.quick_open", W, &[(W, Any, "secondary-p")]),
    shown("ruqoku::CommandPalette", "cmd.command_palette", W, &[(W, Any, "secondary-shift-p")]),
    shown("ruqoku::Find", "cmd.find", W, &[(W, Any, "secondary-f")]),
    shown("ruqoku::Replace", "cmd.replace", W, &[(W, Pc, "ctrl-h"), (W, Mac, "cmd-alt-f")]),
    shown("ruqoku::FindNext", "cmd.find_next", W, &[(W, Any, "f3"), (W, Mac, "cmd-g")]),
    shown("ruqoku::FindPrevious", "cmd.find_previous", W, &[(W, Any, "shift-f3"), (W, Mac, "cmd-shift-g")]),
    shown("ruqoku::FindInProject", "cmd.find_in_project", W, &[(W, Any, "secondary-shift-f")]),
    hidden("ruqoku::CloseFind", "cmd.close_find", E, &[(E, Any, "escape")]),
    shown("ruqoku::LookUpName", "cmd.look_up_name", E, &[(E, Any, "secondary-i")]),
    shown("ruqoku::OpenNamePage", "cmd.open_name_page", E, &[(E, Any, "secondary-enter")]),
    shown("ruqoku::InsertName", "cmd.insert_name", E, &[(E, Any, "secondary-j")]),
    shown("ruqoku::AddLink", "cmd.add_link", E, &[(E, Any, "secondary-l")]),
    shown("ruqoku::InsertIllustration", "cmd.insert_illustration", E, &[]),
    shown("ruqoku::RubyNamesInDocument", "cmd.ruby_names_in_document", W, &[]),
    shown("ruqoku::RubyNamesInManuscript", "cmd.ruby_names_in_manuscript", W, &[]),
    shown("ruqoku::AddNamePage", "cmd.add_name_page", W, &[]),
    hidden("ruqoku::TreeUp", "cmd.tree_up", T, &[(T, Any, "up")]),
    hidden("ruqoku::TreeDown", "cmd.tree_down", T, &[(T, Any, "down")]),
    hidden("ruqoku::TreeSelectUp", "cmd.tree_select_up", T, &[(T, Any, "shift-up")]),
    hidden("ruqoku::TreeSelectDown", "cmd.tree_select_down", T, &[(T, Any, "shift-down")]),
    hidden("ruqoku::TreeExpand", "cmd.tree_expand", T, &[(T, Any, "right")]),
    hidden("ruqoku::TreeCollapse", "cmd.tree_collapse", T, &[(T, Any, "left")]),
    hidden("ruqoku::TreeOpen", "cmd.tree_open", T, &[(T, Any, "enter")]),
    shown("ruqoku::TreeRename", "cmd.tree_rename", T, &[(T, Any, "f2")]),
    shown("ruqoku::TreeTrash", "cmd.tree_trash", T, &[(T, Mac, "cmd-backspace"), (T, Any, "delete")]),
    shown("ruqoku::TreeRestore", "cmd.tree_restore", T, &[]),
    shown("ruqoku::TreeUndo", "cmd.tree_undo", T, &[(T, Any, "secondary-z")]),
    shown("ruqoku::TreeRedo", "cmd.tree_redo", T, &[(T, Any, "secondary-shift-z"), (T, Pc, "ctrl-y")]),
    shown("ruqoku::TreeMoveUp", "cmd.tree_move_up", T, &[(T, Any, "secondary-up")]),
    shown("ruqoku::TreeMoveDown", "cmd.tree_move_down", T, &[(T, Any, "secondary-down")]),
    shown("ruqoku::TreeIndent", "cmd.tree_indent", T, &[(T, Any, "secondary-right")]),
    shown("ruqoku::TreeOutdent", "cmd.tree_outdent", T, &[(T, Any, "secondary-left")]),
    shown("ruqoku::TreePaste", "cmd.tree_paste", T, &[(T, Any, "secondary-v")]),
    hidden("ruqoku::CardsLeft", "cmd.cards_left", Scope::Cards, &[(Scope::Cards, Any, "left")]),
    hidden("ruqoku::CardsRight", "cmd.cards_right", Scope::Cards, &[(Scope::Cards, Any, "right")]),
    hidden("ruqoku::CardsUp", "cmd.cards_up", Scope::Cards, &[(Scope::Cards, Any, "up")]),
    hidden("ruqoku::CardsDown", "cmd.cards_down", Scope::Cards, &[(Scope::Cards, Any, "down")]),
    hidden("ruqoku::CardsSelectLeft", "cmd.cards_select_left", Scope::Cards, &[(Scope::Cards, Any, "shift-left")]),
    hidden("ruqoku::CardsSelectRight", "cmd.cards_select_right", Scope::Cards, &[(Scope::Cards, Any, "shift-right")]),
    hidden("ruqoku::CardsSelectUp", "cmd.cards_select_up", Scope::Cards, &[(Scope::Cards, Any, "shift-up")]),
    hidden("ruqoku::CardsSelectDown", "cmd.cards_select_down", Scope::Cards, &[(Scope::Cards, Any, "shift-down")]),
    hidden("ruqoku::CardsNew", "cmd.cards_new", Scope::Cards, &[(Scope::Cards, Any, "enter")]),
    shown("ruqoku::CardsOpen", "cmd.cards_open", Scope::Cards, &[(Scope::Cards, Any, "secondary-enter")]),
    shown("ruqoku::CardsRename", "cmd.cards_rename", Scope::Cards, &[(Scope::Cards, Any, "f2")]),
    shown(
        "ruqoku::CardsTrash",
        "cmd.cards_trash",
        Scope::Cards,
        &[(Scope::Cards, Mac, "cmd-backspace"), (Scope::Cards, Any, "delete")],
    ),
    shown("ruqoku::CardsUndo", "cmd.cards_undo", Scope::Cards, &[(Scope::Cards, Any, "secondary-z")]),
    shown(
        "ruqoku::CardsRedo",
        "cmd.cards_redo",
        Scope::Cards,
        &[(Scope::Cards, Any, "secondary-shift-z"), (Scope::Cards, Pc, "ctrl-y")],
    ),
    shown("ruqoku::CardsSelectAll", "cmd.cards_select_all", Scope::Cards, &[(Scope::Cards, Any, "secondary-a")]),
    shown("ruqoku::CardsArrangementGrid", "cmd.cards_arrangement_grid", Scope::Cards, &[]),
    shown("ruqoku::CardsArrangementLanes", "cmd.cards_arrangement_lanes", Scope::Cards, &[]),
    shown("ruqoku::CardsArrangementFreeform", "cmd.cards_arrangement_freeform", Scope::Cards, &[]),
    shown("ruqoku::CardsTidy", "cmd.cards_tidy", Scope::Cards, &[]),
    shown("ruqoku::CardsApplyOrder", "cmd.cards_apply_order", Scope::Cards, &[]),
    hidden("ruqoku::OutlineUp", "cmd.outline_up", O, &[(O, Any, "up")]),
    hidden("ruqoku::OutlineDown", "cmd.outline_down", O, &[(O, Any, "down")]),
    hidden("ruqoku::OutlineSelectUp", "cmd.outline_select_up", O, &[(O, Any, "shift-up")]),
    hidden("ruqoku::OutlineSelectDown", "cmd.outline_select_down", O, &[(O, Any, "shift-down")]),
    hidden("ruqoku::OutlineExpand", "cmd.outline_expand", O, &[(O, Any, "right")]),
    hidden("ruqoku::OutlineCollapse", "cmd.outline_collapse", O, &[(O, Any, "left")]),
    hidden("ruqoku::OutlineOpen", "cmd.outline_open", O, &[(O, Any, "enter")]),
    shown("ruqoku::OutlineRename", "cmd.outline_rename", O, &[(O, Any, "f2")]),
    shown("ruqoku::OutlineTrash", "cmd.outline_trash", O, &[(O, Mac, "cmd-backspace"), (O, Any, "delete")]),
    shown("ruqoku::OutlineUndo", "cmd.outline_undo", O, &[(O, Any, "secondary-z")]),
    shown("ruqoku::OutlineRedo", "cmd.outline_redo", O, &[(O, Any, "secondary-shift-z"), (O, Pc, "ctrl-y")]),
    shown("ruqoku::OutlineSelectAll", "cmd.outline_select_all", O, &[(O, Any, "secondary-a")]),
    shown("ruqoku::OutlineExpandAll", "cmd.outline_expand_all", O, &[]),
    shown("ruqoku::OutlineCollapseAll", "cmd.outline_collapse_all", O, &[]),
    hidden("ruqoku::ChooserUp", "cmd.chooser_up", C, &[(C, Any, "up")]),
    hidden("ruqoku::ChooserDown", "cmd.chooser_down", C, &[(C, Any, "down")]),
    hidden("ruqoku::ChooserConfirm", "cmd.chooser_confirm", C, &[(C, Any, "enter")]),
    hidden("ruqoku::ChooserConfirmAside", "cmd.chooser_confirm_aside", C, &[(C, Any, "alt-enter")]),
    hidden("ruqoku::ChooserCancel", "cmd.chooser_cancel", C, &[(C, Any, "escape")]),
];
