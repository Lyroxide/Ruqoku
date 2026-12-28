---
title: Keyboard shortcuts
description: Default shortcuts by scope, macOS differences, shortcut editor and keymap.toml format.
---

Shortcuts below are for Windows and Linux. On macOS, read **Ctrl** as **Command** and **Alt** as **Option** unless noted otherwise (**Enter** = Return, **Backspace** = Delete, **Delete** = Fn+Delete).

Each shortcut belongs to a scope (**Everywhere**, **Project window**, **Editor**, **Editor, horizontal**, **Editor, vertical**, **Tree**, **Cards**, **Outline**, **Lists**, **Settings**, **Ruby and note boxes**, **Compare view**). Inner scopes take precedence; editor shortcuts pause while an IME is composing. Commands without defaults run from menus or the command palette (**Ctrl+Shift+P**).

## Everywhere and Project window

| Scope / Menu | Command | Shortcut | macOS |
|---|---|---|---|
| Everywhere | Open project / Quit / Settings / User guide | **Ctrl+O** / **Ctrl+Q** / **Ctrl+,** / **F1** | |
| Everywhere | Focus mode | **Ctrl+Shift+Enter**, **F11** | **Command+Shift+Enter** |
| File | Save now / New document / New folder | **Ctrl+S** / **Ctrl+N** / **Ctrl+Shift+N** | |
| File | Copy for posting… / Print preview / Export… | **Ctrl+Shift+C** / **F8** / **Ctrl+Shift+E** | |
| File | Take snapshot | **Ctrl+Shift+S** | |
| Edit | Find / Replace / Search in project | **Ctrl+F** / **Ctrl+H** / **Ctrl+Shift+F** | Replace: **Command+Option+F** |
| Edit | Find next / Find previous | **F3** / **Shift+F3** | Also **Command+G** / **Command+Shift+G** |
| View | Toggle vertical / horizontal | **Ctrl+Shift+T** | |
| View | Show/hide spine panel / Inspector / Proofread | **Ctrl+Shift+L** / **Ctrl+Shift+I** / **F7** | |
| View | Editor–Continuous / Cards / Outline | **Ctrl+1** / **Ctrl+2** / **Ctrl+3** | |
| View | Split pane right / down / Close pane | **Ctrl+\\** / **Ctrl+Shift+\\** / **Ctrl+W** | |
| View | Quick open / Command palette | **Ctrl+P** / **Ctrl+Shift+P** | |
| Document | Split at caret / Split with selection as title / Merge | **Ctrl+K** / **Ctrl+Shift+K** / **Ctrl+Shift+M** | |
| Window | Focus / Swap adjacent pane | **Ctrl+Alt+Arrow** / **Ctrl+Alt+Shift+Arrow** | |
| Window | Back / Forward in pane | **Alt+Left** / **Alt+Right** | **Command+[** / **Command+]** |
| Window | Previous / Next document | **Alt+Page Up** / **Alt+Page Down** | |

## Editor

Add **Shift** to any movement key below to extend the selection.

| Move | Horizontal | Vertical | macOS (Horizontal / Vertical) |
|---|---|---|---|
| Prev / next char | **Left** / **Right** | **Up** / **Down** | Same |
| Prev / next line | **Up** / **Down** | **Right** / **Left** | Same |
| Prev / next word | **Ctrl+Left** / **Right** | **Ctrl+Up** / **Down** | **Option+Left**/**Right** / **Option+Up**/**Down** |
| Prev / next paragraph | **Ctrl+Up** / **Down** | **Ctrl+Right** / **Left** | **Option+Up**/**Down** / **Option+Right**/**Left** |
| Start / end of line | **Home** / **End** | **Home** / **End** | Also **Command+Left**/**Right** / **Command+Up**/**Down** |
| Start / end of doc | **Ctrl+Home** / **End** | **Ctrl+Home** / **End** | **Command+Up**/**Down** / **Command+Right**/**Left** |
| Page back / forward | **Page Up** / **Page Down** | **Page Up** / **Page Down** | Same |

Editing, names, links and zoom (zoom also works in image, PDF and web viewers):

| Command | Shortcut | macOS |
|---|---|---|
| Delete prev / next word | **Ctrl+Backspace** / **Ctrl+Delete** | **Option+Backspace** / **Option+Delete** |
| Undo / Redo | **Ctrl+Z** / **Ctrl+Shift+Z**, **Ctrl+Y** | Redo: **Command+Shift+Z** |
| Paste without assists | **Ctrl+Shift+V** | |
| Ruby / Emphasis dots | **Ctrl+R** / **Ctrl+B**, **Ctrl+Shift+R** | |
| Add comment… / Quick fix | **Ctrl+Alt+M** / **Ctrl+.** | |
| Look up / Open name or link | **Ctrl+I** / **Ctrl+Enter** | |
| Insert name / Link to… | **Ctrl+J** / **Ctrl+L** | |
| Zoom in / out / reset | **Ctrl+=**, **Ctrl++** / **Ctrl+-** / **Ctrl+0** | |
| Emoji and symbols | — | **Control+Command+Space** |

Standard editing keys (**Ctrl+A**, **Ctrl+C/X/V**, **Backspace**, **Shift+Backspace**, **Delete**, **Enter**, **Shift+Enter**, **Tab**, **Esc** to close find bar/cards) work as expected.

## Other views and dialogs

| Scope | Keys |
|---|---|
| **Tree** | Arrows / **Shift+Up/Down**, **Left**/**Right** collapse/expand, **Enter** open, **F2** rename, **Delete** (macOS **Command+Backspace**) trash, **Ctrl+Arrow** move/indent/outdent, **Ctrl+V** paste files/URLs, **Ctrl+Z** / **Ctrl+Shift+Z** (**Ctrl+Y**) undo/redo. System key **Shift+F10** opens the context menu (not rebindable). Spine tabs also support **Up**/**Down**, **Enter**, **F2**, **Ctrl+Up/Down**, undo/redo. |
| **Cards** | Arrows / **Shift+Arrow**, **Enter** new card, **Ctrl+Enter** open, **F2** rename, **Delete** (macOS **Command+Backspace**) trash, **Ctrl+A**, **Esc** cancel arrow selection, undo/redo. Freeform pan: **Space+drag**. |
| **Outline** | Arrows / **Shift+Up/Down**, **Left**/**Right** collapse/expand, **Enter** open, **F2** rename, **Shift+F2** edit synopsis, **Delete** (macOS **Command+Backspace**) trash, **Ctrl+A**, undo/redo. |
| **Lists** (palette, Quick open, posting) | **Up**/**Down**, **Enter** choose, **Alt+Enter** open in next pane, **Esc** close. |
| **Settings & User guide** | **Search settings** (**Ctrl+F**), **Next / Previous settings tab** (**Ctrl+Tab** / **Ctrl+Page Down**, **Ctrl+Shift+Tab** / **Ctrl+Page Up** — Control on macOS), **Close settings** (**Esc**). On tabs: **Left**/**Right**/**Home**/**End** (and **Up**/**Down** between guide pages; arrows/**Page Up**/**Page Down**/**Home**/**End** scroll guide text). |
| **Ruby and note boxes** | **Esc** cancel, **Tab** / **Shift+Tab** switch note kind. |
| **Compare view & Follow foreshadowing** | **F7** next, **Shift+F7** previous, **F6** other version/page, **Esc** exit (in Follow foreshadowing, **Enter** jumps to passage). |
| **Print preview / Export** (fixed) | **Left**/**Page Down** next page, **Right**/**Page Up** prev page, **Home**/**End** (PDF only), **Up**/**Down** layout (PDF/DOCX), **Ctrl+Tab**/**Ctrl+Shift+Tab** format, **F8**/**Esc** close. |
| **Band & memo slips** (fixed, reach with **Tab**) | Band: arrows, **Home**/**End**, **Enter**/**Esc**. Memo strip: arrows move, **Shift+arrows** resize, **Enter** edit, **Esc** return. |

## Customising shortcuts and keymap.toml

Open **Help > Keyboard shortcuts** (**Settings > Keyboard**). Search by English/Japanese command name or click **Search by keys** and press a combination.

- Click `+` at the end of a row to add a shortcut, `×` beside a key to remove it, the reset arrow **before the keys column** to restore one command, or **Reset all shortcuts** at the top.
- Conflicting shortcuts in overlapping scopes (same scope, **Everywhere**, or Editor + horizontal/vertical; prefix collisions also conflict) prompt **Reassign** or **Cancel**.

Overrides save to `<config>/keymap.toml` (see [The project folder](../project-files/)). `secondary` maps to Ctrl on Windows/Linux and Command on macOS; `[]` unbinds a command; multi-key sequences are space-separated:

```toml
[editor]
"rq_editor::Ruby" = ["secondary-shift-y"]
"rq_editor::Emphasis" = []
```

Valid table names: `global`, `workspace`, `editor`, `editor-horizontal`, `editor-vertical`, `tree`, `cards`, `outline`, `chooser`, `settings`, `ruby-popover`, `compare`. Invalid entries appear under **Not applied from keymap.toml**; an unreadable file disables editing until fixed or removed and restarted.
