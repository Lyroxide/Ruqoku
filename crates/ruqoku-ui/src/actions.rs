//! Application, workspace, pane and tree commands with their default keys (§16.2).

use gpui_kit::App;
use ruqoku_editor::actions::kb;

gpui_kit::actions!(
    ruqoku,
    [
        NewProject,
        OpenProject,
        CloseProject,
        Quit,
        OpenSettings,
        CloseSettings,
        SaveNow,
        NewDocument,
        NewFolder,
        ToggleTree,
        CopyForPosting,
        CopyKakuyomu,
        CopyNarou,
        CopyPlainReadings,
        CopyPlainText,
        Export,
        NextWarning,
        SplitRight,
        ClosePane,
        TreeUp,
        TreeDown,
        TreeExpand,
        TreeCollapse,
        TreeOpen,
        TreeRename,
        TreeTrash,
        TreeRestore,
        TreeUndo,
        TreeRedo,
        TreeMoveUp,
        TreeMoveDown,
        TreeIndent,
        TreeOutdent,
        ChooserUp,
        ChooserDown,
        ChooserConfirm,
        ChooserCancel,
        DismissNotices,
    ]
);

pub const WORKSPACE: &str = "RqWorkspace";
pub const TREE: &str = "RqTree";
pub const CHOOSER: &str = "RqChooser";
pub const SETTINGS: &str = "RqSettings";

pub fn bind_keys(cx: &mut App) {
    let mac = cfg!(target_os = "macos");
    let mut b = vec![
        kb("secondary-o", OpenProject, None),
        kb("secondary-,", OpenSettings, None),
        kb("secondary-q", Quit, None),
        kb("secondary-s", SaveNow, Some(WORKSPACE)),
        kb("secondary-n", NewDocument, Some(WORKSPACE)),
        kb("secondary-shift-n", NewFolder, Some(WORKSPACE)),
        kb("secondary-shift-l", ToggleTree, Some(WORKSPACE)),
        kb("secondary-shift-c", CopyForPosting, Some(WORKSPACE)),
        kb("secondary-shift-e", Export, Some(WORKSPACE)),
        kb("secondary-\\", SplitRight, Some(WORKSPACE)),
        kb("secondary-w", ClosePane, Some(WORKSPACE)),
        kb("escape", CloseSettings, Some(SETTINGS)),
        kb("up", TreeUp, Some(TREE)),
        kb("down", TreeDown, Some(TREE)),
        kb("right", TreeExpand, Some(TREE)),
        kb("left", TreeCollapse, Some(TREE)),
        kb("enter", TreeOpen, Some(TREE)),
        kb("f2", TreeRename, Some(TREE)),
        kb("secondary-z", TreeUndo, Some(TREE)),
        kb("secondary-shift-z", TreeRedo, Some(TREE)),
        kb("secondary-up", TreeMoveUp, Some(TREE)),
        kb("secondary-down", TreeMoveDown, Some(TREE)),
        kb("secondary-right", TreeIndent, Some(TREE)),
        kb("secondary-left", TreeOutdent, Some(TREE)),
        kb("up", ChooserUp, Some(CHOOSER)),
        kb("down", ChooserDown, Some(CHOOSER)),
        kb("enter", ChooserConfirm, Some(CHOOSER)),
        kb("escape", ChooserCancel, Some(CHOOSER)),
    ];
    if mac {
        b.push(kb("cmd-backspace", TreeTrash, Some(TREE)));
        b.push(kb("delete", TreeTrash, Some(TREE)));
    } else {
        b.push(kb("delete", TreeTrash, Some(TREE)));
        b.push(kb("ctrl-y", TreeRedo, Some(TREE)));
    }
    cx.bind_keys(b);
}
