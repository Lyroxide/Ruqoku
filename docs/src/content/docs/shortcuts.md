---
title: Keyboard shortcuts
description: Every default shortcut in Ruqoku, where each one works, and how to change them.
---

This page lists every default shortcut, grouped by where it works, and explains how to change them. The tables give the keys for Windows and Linux. On macOS, read Ctrl as Command and Alt as Option. Where a Mac shortcut differs in another way, the table gives it in a macOS column. On a Mac keyboard, Enter is Return, Backspace is Delete, and Delete is the forward delete key, Fn+Delete.

## Where a shortcut works

Each shortcut belongs to a place, and works while the keyboard focus is in that place. The tables below use these places, with the names the shortcut editor shows:

- **Everywhere**: the start screen, Settings and the project window.
- **Project window**: anywhere in an open project.
- **Editor**: while the caret is in a document. Some keys differ in horizontal and vertical writing, because the arrow keys follow the direction of the text.
- **Tree**, **Cards** and **Outline**: while that view has the focus.
- **Lists**: the command palette, quick open, the formats of **Copy for posting…** and other lists you choose from.
- **Settings**, **Ruby and note boxes** and **Compare view**.

The same keys can do different things in different places. **Delete** moves the selected item to the trash in the tree and deletes the next character in the editor. When one place is inside another, the inner one wins: the tree's shortcuts work in the tree, and the project window's work everywhere else in the window.

While an input method is composing text, the editor's shortcuts don't run. Keys such as **Enter** and the arrows go to the input method until you confirm or cancel the composition.

Commands without a default shortcut run from their menu or from the command palette (**Ctrl+Shift+P**). You can give any command a shortcut.

## Everywhere

These work on the start screen, in Settings and in the project window.

| Command | Shortcut | macOS |
|---|---|---|
| Open project | **Ctrl+O** |  |
| Quit | **Ctrl+Q** |  |
| Settings | **Ctrl+,** |  |
| User guide | **F1** |  |
| Focus mode | **Ctrl+Shift+Enter**, **F11** | **Command+Shift+Enter** |

## Project window

These work anywhere in a project window. They are grouped by the menu that holds each command.

### The File menu

| Command | Shortcut |
|---|---|
| Save now | **Ctrl+S** |
| New document | **Ctrl+N** |
| New folder | **Ctrl+Shift+N** |
| Copy for posting… | **Ctrl+Shift+C** |
| Print preview | **F8** |
| Export… | **Ctrl+Shift+E** |
| Take snapshot | **Ctrl+Shift+S** |

### The Edit menu

| Command | Shortcut | macOS |
|---|---|---|
| Find | **Ctrl+F** |  |
| Replace | **Ctrl+H** | **Command+Option+F** |
| Find next | **F3** | **F3**, **Command+G** |
| Find previous | **Shift+F3** | **Shift+F3**, **Command+Shift+G** |
| Search in project | **Ctrl+Shift+F** |  |

### The View menu

| Command | Shortcut |
|---|---|
| Toggle vertical / horizontal | **Ctrl+Shift+T** |
| Show or hide the panel beside the spine | **Ctrl+Shift+L** |
| Proofread, and scan again after an edit | **F7** |
| Show or hide the inspector | **Ctrl+Shift+I** |
| Switch between the editor and the continuous view | **Ctrl+1** |
| Cards view | **Ctrl+2** |
| Outline view | **Ctrl+3** |
| Split pane right | **Ctrl+\\** |
| Split pane down | **Ctrl+Shift+\\** |
| Close pane | **Ctrl+W** |
| Quick open | **Ctrl+P** |
| Command palette | **Ctrl+Shift+P** |

### The Document menu

| Command | Shortcut |
|---|---|
| Split at caret | **Ctrl+K** |
| Split with selection as title | **Ctrl+Shift+K** |
| Merge documents | **Ctrl+Shift+M** |

### The Window menu

| Command | Shortcut | macOS |
|---|---|---|
| Focus pane to the left | **Ctrl+Alt+Left** |  |
| Focus pane to the right | **Ctrl+Alt+Right** |  |
| Focus pane above | **Ctrl+Alt+Up** |  |
| Focus pane below | **Ctrl+Alt+Down** |  |
| Swap with pane to the left | **Ctrl+Alt+Shift+Left** |  |
| Swap with pane to the right | **Ctrl+Alt+Shift+Right** |  |
| Swap with pane above | **Ctrl+Alt+Shift+Up** |  |
| Swap with pane below | **Ctrl+Alt+Shift+Down** |  |
| Back in pane | **Alt+Left** | **Command+[** |
| Forward in pane | **Alt+Right** | **Command+]** |
| Previous document | **Alt+Page Up** |  |
| Next document | **Alt+Page Down** |  |

## Print preview

In [Print preview](../export/), pages turn from right to left.

| Command | Shortcut |
|---|---|
| Next page | **Left**, **Page Down** |
| Previous page | **Right**, **Page Up** |
| First page | **Home** |
| Last page | **End** |
| Back to editing | **F8**, **Esc** |
| Previous or next paper layout | **Up**, **Down** |
| Next or previous export format | **Ctrl+Tab**, **Ctrl+Shift+Tab** (also **Control** on macOS, not **Command**) |

## Editor

These work while the caret is in the editor. In vertical writing, Up and Down move along a column, and Left and Right move between columns. Right goes back to the previous line and Left goes on to the next.

### Move the caret

| Command | Horizontal writing | Vertical writing |
|---|---|---|
| Previous character | **Left** | **Up** |
| Next character | **Right** | **Down** |
| Previous line | **Up** | **Right** |
| Next line | **Down** | **Left** |
| Previous word | **Ctrl+Left** | **Ctrl+Up** |
| Next word | **Ctrl+Right** | **Ctrl+Down** |
| Previous paragraph | **Ctrl+Up** | **Ctrl+Right** |
| Next paragraph | **Ctrl+Down** | **Ctrl+Left** |
| Start of line | **Home** | **Home** |
| End of line | **End** | **End** |
| Start of document | **Ctrl+Home** | **Ctrl+Home** |
| End of document | **Ctrl+End** | **Ctrl+End** |
| Page back | **Page Up** | **Page Up** |
| Page forward | **Page Down** | **Page Down** |

### Select text

| Command | Horizontal writing | Vertical writing |
|---|---|---|
| Select to previous character | **Shift+Left** | **Shift+Up** |
| Select to next character | **Shift+Right** | **Shift+Down** |
| Select to previous line | **Shift+Up** | **Shift+Right** |
| Select to next line | **Shift+Down** | **Shift+Left** |
| Select to previous word | **Ctrl+Shift+Left** | **Ctrl+Shift+Up** |
| Select to next word | **Ctrl+Shift+Right** | **Ctrl+Shift+Down** |
| Select to previous paragraph | **Ctrl+Shift+Up** | **Ctrl+Shift+Right** |
| Select to next paragraph | **Ctrl+Shift+Down** | **Ctrl+Shift+Left** |
| Select to start of line | **Shift+Home** | **Shift+Home** |
| Select to end of line | **Shift+End** | **Shift+End** |
| Select to start of document | **Ctrl+Shift+Home** | **Ctrl+Shift+Home** |
| Select to end of document | **Ctrl+Shift+End** | **Ctrl+Shift+End** |
| Select a page back | **Shift+Page Up** | **Shift+Page Up** |
| Select a page forward | **Shift+Page Down** | **Shift+Page Down** |

### Edit text

| Command | Horizontal writing | Vertical writing |
|---|---|---|
| Select all | **Ctrl+A** | **Ctrl+A** |
| Delete previous character | **Backspace**, **Shift+Backspace** | **Backspace**, **Shift+Backspace** |
| Delete next character | **Delete** | **Delete** |
| Delete previous word | **Ctrl+Backspace** | **Ctrl+Backspace** |
| Delete next word | **Ctrl+Delete** | **Ctrl+Delete** |
| New paragraph | **Enter**, **Shift+Enter** | **Enter**, **Shift+Enter** |
| Tab key input | **Tab** | **Tab** |
| Undo | **Ctrl+Z** | **Ctrl+Z** |
| Redo | **Ctrl+Shift+Z**, **Ctrl+Y** | **Ctrl+Shift+Z**, **Ctrl+Y** |
| Copy | **Ctrl+C** | **Ctrl+C** |
| Cut | **Ctrl+X** | **Ctrl+X** |
| Paste | **Ctrl+V** | **Ctrl+V** |
| Paste without assists | **Ctrl+Shift+V** | **Ctrl+Shift+V** |
| Ruby | **Ctrl+R** | **Ctrl+R** |
| Emphasis dots | **Ctrl+Shift+R**, **Ctrl+B** | **Ctrl+Shift+R**, **Ctrl+B** |
| Add comment… | **Ctrl+Alt+M** | **Ctrl+Alt+M** |
| Quick fix for warning at caret | **Ctrl+.** | **Ctrl+.** |
| Zoom in | **Ctrl+=**, **Ctrl++** | **Ctrl+=**, **Ctrl++** |
| Zoom out | **Ctrl+-** | **Ctrl+-** |
| Reset zoom | **Ctrl+0** | **Ctrl+0** |
| Close the find bar | **Esc** | **Esc** |

### Names and links

| Command | Horizontal writing | Vertical writing |
|---|---|---|
| Look up name or link | **Ctrl+I** | **Ctrl+I** |
| Open name's page or link | **Ctrl+Enter** | **Ctrl+Enter** |
| Insert name | **Ctrl+J** | **Ctrl+J** |
| Link to… | **Ctrl+L** | **Ctrl+L** |

While a name's or a link's card is open, **Esc** closes it. In the list of names or of what to link to, **Up** and **Down** choose a row, **Enter** inserts the name or makes the link, and **Esc** closes the list. See [Names](../names/) and [Writing Japanese](../writing/).

### On macOS

On macOS, these editor shortcuts differ from the tables above in more than Command and Option. The editor's other shortcuts follow the general rule.

| Command | Horizontal writing | Vertical writing |
|---|---|---|
| Previous word | **Option+Left** | **Option+Up** |
| Next word | **Option+Right** | **Option+Down** |
| Previous paragraph | **Option+Up** | **Option+Right** |
| Next paragraph | **Option+Down** | **Option+Left** |
| Start of line | **Command+Left**, **Home** | **Command+Up**, **Home** |
| End of line | **Command+Right**, **End** | **Command+Down**, **End** |
| Start of document | **Command+Up** | **Command+Right** |
| End of document | **Command+Down** | **Command+Left** |
| Select to previous word | **Option+Shift+Left** | **Option+Shift+Up** |
| Select to next word | **Option+Shift+Right** | **Option+Shift+Down** |
| Select to previous paragraph | **Option+Shift+Up** | **Option+Shift+Right** |
| Select to next paragraph | **Option+Shift+Down** | **Option+Shift+Left** |
| Select to start of line | **Command+Shift+Left**, **Shift+Home** | **Command+Shift+Up**, **Shift+Home** |
| Select to end of line | **Command+Shift+Right**, **Shift+End** | **Command+Shift+Down**, **Shift+End** |
| Select to start of document | **Command+Shift+Up** | **Command+Shift+Right** |
| Select to end of document | **Command+Shift+Down** | **Command+Shift+Left** |
| Delete previous word | **Option+Backspace** | **Option+Backspace** |
| Delete next word | **Option+Delete** | **Option+Delete** |
| Redo | **Command+Shift+Z** | **Command+Shift+Z** |
| Emoji and symbols | **Control+Command+Space** | **Control+Command+Space** |

## Tree

These work while the project tree has the focus. See [The project tree](../project-tree/).

| Command | Shortcut | macOS |
|---|---|---|
| Previous item | **Up** |  |
| Next item | **Down** |  |
| Extend selection up | **Shift+Up** |  |
| Extend selection down | **Shift+Down** |  |
| Expand | **Right** |  |
| Collapse | **Left** |  |
| Open item | **Enter** |  |
| Open the context menu | **Shift+F10** |  |
| Rename | **F2** |  |
| Move to trash | **Delete** | **Command+Backspace**, **Delete** |
| Undo in the tree | **Ctrl+Z** |  |
| Redo in the tree | **Ctrl+Shift+Z**, **Ctrl+Y** | **Command+Shift+Z** |
| Move item up | **Ctrl+Up** |  |
| Move item down | **Ctrl+Down** |  |
| Indent item | **Ctrl+Right** |  |
| Outdent item | **Ctrl+Left** |  |
| Paste in the tree | **Ctrl+V** |  |

## Spine, band and memos

On the tabs of the spine, **Up** and **Down** go from tab to tab. **Enter** opens a tab, and closes it when it is open. The tree's shortcuts for **Rename**, **Move item up**, **Move item down**, **Undo in the tree** and **Redo in the tree** work there too.

The band and a memo on the page have keys of their own, which can't be changed. Reach either with **Tab**.

| On the band | Keys |
|---|---|
| Next or previous scene | **Left** and **Right**, in the direction the story runs, or **Down** and **Up** |
| First or last scene | **Home**, **End** |
| Back to the text | **Enter**, **Esc** |

| On the strip of a memo | Keys |
|---|---|
| Move the memo | The arrow keys |
| Change its size | **Shift** with the arrow keys |
| Write in it | **Enter** |
| Back to the text | **Esc** |

## Cards

These work in the Cards view. See [Views](../views/).

| Command | Shortcut | macOS |
|---|---|---|
| Card to the left | **Left** |  |
| Card to the right | **Right** |  |
| Card above | **Up** |  |
| Card below | **Down** |  |
| Extend selection left | **Shift+Left** |  |
| Extend selection right | **Shift+Right** |  |
| Extend selection up | **Shift+Up** |  |
| Extend selection down | **Shift+Down** |  |
| New card after selection | **Enter** |  |
| Open card | **Ctrl+Enter** |  |
| Rename card | **F2** |  |
| Move card to trash | **Delete** | **Command+Backspace**, **Delete** |
| Undo in cards | **Ctrl+Z** |  |
| Redo in cards | **Ctrl+Shift+Z**, **Ctrl+Y** | **Command+Shift+Z** |
| Select all cards | **Ctrl+A** |  |
| Cancel arrow selection | **Esc** |  |

## Outline

These work in the Outline view.

| Command | Shortcut | macOS |
|---|---|---|
| Previous row | **Up** |  |
| Next row | **Down** |  |
| Extend selection up | **Shift+Up** |  |
| Extend selection down | **Shift+Down** |  |
| Expand row | **Right** |  |
| Collapse row | **Left** |  |
| Open row | **Enter** |  |
| Rename row | **F2** |  |
| Edit synopsis | **Shift+F2** |  |
| Move row to trash | **Delete** | **Command+Backspace**, **Delete** |
| Undo in outline | **Ctrl+Z** |  |
| Redo in outline | **Ctrl+Shift+Z**, **Ctrl+Y** | **Command+Shift+Z** |
| Select all rows | **Ctrl+A** |  |

## Lists

These work in the command palette, quick open and the other lists you choose from.

| Command | Shortcut |
|---|---|
| Previous choice | **Up** |
| Next choice | **Down** |
| Choose | **Enter** |
| Choose, in the next pane | **Alt+Enter** |
| Close the list | **Esc** |

## Settings and the user guide

These work in [Settings](../settings/) and the [user guide](../getting-started/). While the search field holds text, the first **Esc** clears the search.

| Command | Shortcut | macOS |
|---|---|---|
| Search | **Ctrl+F** |  |
| Next tab | **Ctrl+Page Down**, **Ctrl+Tab** | **Control+Page Down**, **Control+Tab** |
| Previous tab | **Ctrl+Page Up**, **Ctrl+Shift+Tab** | **Control+Page Up**, **Control+Shift+Tab** |
| Close | **Esc** |  |

While a tab has the focus, **←** and **→** open the tab beside it, and **Home** and **End** the first and the last one. In the guide, **↑** and **↓** open the page before or after this one.

## Ruby and note boxes

These work in the box where you type a reading, and in the box where you type a note. See [Writing Japanese](../writing/).

| Command | Shortcut |
|---|---|
| Close without applying | **Esc** |
| Switch the note's kind | **Tab**, **Shift+Tab** |

## Compare view

These work while you compare two versions of a document. See [Snapshots and compare](../snapshots/).

| Command | Shortcut |
|---|---|
| Next change | **F7** |
| Previous change | **Shift+F7** |
| Go to the other version | **F6** |

## Change a shortcut

The shortcut editor lists every command with the place it works in and its keys. The commands are grouped by the menu that holds them, and those in no menu come last. On the band at the top, each group has a line, and a dot over it when you changed a shortcut in it. To open the editor, choose **Help > Keyboard shortcuts**, or open Settings and choose **Keyboard**. On macOS it shows keys as symbols, such as ⇧⌘P.

### Find a command

- Type part of a command's name in **Search commands**. Names match in English and Japanese. **Search settings** at the top of the window finds commands too.
- To find what a shortcut does, choose **Search by keys** and press the keys. The list shows the commands that use them. Choose **Search by name again** to go back.

### Add or remove keys

1. Find the command.
2. Choose **Add shortcut**, the plus button in its row. The row shows **Press keys… (Esc to cancel)**.
3. Press the new keys. A modifier key alone doesn't count.

The new keys work at once, in addition to the command's other keys. Menus, tooltips and the command palette show them too. To take keys away from a command, choose **Remove shortcut**, the cross beside the keys.

### When the keys are taken

If the keys already run another command in a place that overlaps, the editor doesn't apply them yet. It names the command that uses them, for example: **Ctrl+R is used by Ruby (Editor).** Choose **Reassign** to take the keys from that command and give them to yours, or **Cancel** to leave both as they were. Changing shortcuts in another window cancels the pending reassignment.

Two places overlap when they are the same place, when one of them is **Everywhere**, or when they are the editor and one of its writing modes. A place inside another, such as the tree inside the project window, doesn't overlap it. Keys that begin a longer shortcut also count as taken.

### Reset shortcuts

- **Reset to default**, the arrow at the end of a row, appears on a command you changed. It gives the command back its default keys in every place. If another command took one of those keys meanwhile, you choose **Reassign** or **Cancel** as above.
- **Reset all shortcuts** puts every command back to its defaults. Ruqoku asks **Reset every shortcut to its default?** first.

## Where your changes are kept

Ruqoku keeps only your changes, in `keymap.toml` in its settings folder:

- Linux: `~/.config/ruqoku/keymap.toml`
- macOS: `~/Library/Application Support/Ruqoku/keymap.toml`
- Windows: `%APPDATA%\Ruqoku\keymap.toml`

A command you never changed keeps its default keys. In the file, each table is a place, and each entry gives the complete list of keys for one command there. `secondary` is Ctrl on Windows and Linux and Command on macOS. An empty list leaves the command without keys in that place:

```toml
[editor]
"rq_editor::Ruby" = ["secondary-shift-y"]
"rq_editor::Emphasis" = []
```

The places are `global`, `workspace`, `editor`, `editor-horizontal`, `editor-vertical`, `tree`, `cards`, `outline`, `chooser`, `settings`, `ruby-popover` and `compare`. To get a command's entry, change its shortcut once in the shortcut editor and edit what it writes.

The shortcut editor records one key press at a time. In the file, a shortcut can be a sequence of key presses separated by spaces.

If an entry can't be used, such as a command or a key name that doesn't exist, the shortcut editor lists it under **Not applied from keymap.toml**, and the command keeps its default keys. If the whole file can't be read, Ruqoku uses the defaults and the shortcut editor can't change shortcuts until you fix or remove the file and restart Ruqoku.
