---
title: Panes and focus mode
description: Split panes, detached windows, pane locks, Quick open, named layouts and Focus mode presets.
---

## Splitting and arranging panes

| Command | Shortcut |
|---|---|
| Split right | **Ctrl+\\** |
| Split down | **Ctrl+Shift+\\** |
| Close pane | **Ctrl+W** |
| Focus adjacent pane | **Ctrl+Alt+Arrow** |
| Swap with adjacent pane | **Ctrl+Alt+Shift+Arrow** |
| Back / Forward in pane | **Alt+Left** / **Alt+Right** (macOS: **Command+[** / **]**) |

Each project allows up to **4 panes** across its main and detached windows (at least 1 stays in the main window). Splitting opens the same document with an independent caret and scroll position (edits sync immediately). You can also drag a pane header's grip (or the toolbar title when only one pane exists) onto an edge of the same pane to split it, onto another pane's edge to move it, or onto its centre to swap. Double-click any pane divider, panel edge or inspector edge to reset its size.

Drag items from the tree onto a pane edge (**New pane**) or centre (**Open here**), or **Alt+click** / middle-click a row to open it in the next pane. Dropping onto Cards, Outline or Compare views uses the pane header.

- **Lock pane:** Click the header lock (or **View > Lock or unlock pane** / **… > Lock pane**). Tree clicks, Quick open and jumps open in another pane instead; if all panes are locked and fewer than 4 exist, a new pane opens (with 4 locked panes, Ruqoku notifies you).
- **Reveal in Tree (`View > Reveal in Tree`):** Clears tree filtering, expands parents and selects the active document (in Continuous view, the document at the caret).

## Detached windows

Open an item in a separate window via tree right-click **Open in > New window**, or move an existing pane with **… > Move pane to new window** (empty panes and comparisons stay in the main window).

- Detached windows include the toolbar and save state, without the spine, panels or band. You can edit, find/replace, zoom, switch direction, lock the pane and add comments.
- Commands requiring the main window — inspector, print preview, Focus mode, links, illustrations, name insertion/creation, split and merge — must be run in the main window (a notice prompts you if invoked in a detached pane; the detached `…` menu omits Focus mode, Print preview and Export).
- Return a pane via its toolbar return button, or recover panes from an unplugged monitor via **Window > Bring all panes back**. Closing a detached window closes only that view.

## Quick open (Ctrl+P)

Press **Ctrl+P** (or click the document name on the toolbar) and type characters in order (non-contiguous, kana- and width-insensitive) to jump to any item outside Trash.

- **Enter** opens in the active pane; **Alt+Enter** (or **Alt+click**) opens in the next pane.
- Choosing a top-level folder opens its tree panel and focuses it (**Ctrl+N** then creates inside it even if empty).
- Select the bottom row (or press **Ctrl+Shift+F**) to search the text across the project. Prefix with `>` to run commands from the palette.

## Named layouts

Save workspace arrangements per project via **Window > Save workspace layout…**, switch via **Apply workspace layout…** or the command palette, and remove via **Delete workspace layout…** (or the trash icon in the apply list).

Layouts store splits, views, directions, zoom, pane locks, panel/inspector widths and tabs, and detached window geometry (they do not move the main window or store text/carets). When applying a layout, your active manuscript document moves into the first unlocked manuscript editor or empty pane (preferring the main window); locked panes and detached windows reopen their saved items (renamed/moved items still open; deleted/trashed items leave a locked pane empty and skip detached windows).

## Focus mode

Enter full-screen distraction-free writing with **Ctrl+Shift+Enter** or **F11** (**Command+Shift+Enter** on macOS; not available in detached pane menus). In Cards or Outline, select a single document first. Leave with **Ctrl+Shift+Enter**, **F11**, **Esc** (closes an open find bar first), or by opening the tree, inspector, snapshots or creating an item.

- **Bottom bar:** Move the pointer to the bottom edge (or bottom of the manuscript frame) to reveal title, document/session counts, direction switch, **Appearance** menu (zoom and presets) and exit. Fades 2 seconds after pointer movement stops. From the keyboard, run **Focus mode: show the bar** in the command palette (**Tab** moves controls, **Esc** returns to text).
- **Typewriter scrolling:** Controlled per preset in Focus mode (on in all three built-in presets). Outside Focus mode, toggle via **View > Toggle typewriter scrolling**.

### Presets and frames

Built-in presets (**Paper**, **Night**, **Mishima Pond** — 40 chars/line, 3-char margins, no dimming) cannot be edited or deleted; click **Duplicate** in **Settings > Focus mode** to customise a copy. **Paper** is the default and fallback.

- **Theme following:** New presets and copies of **Paper** / **Mishima Pond** follow light/dark theme changes until you edit text colour, paper colour or backdrop. Reset all three to follow the theme again.
- **Manuscript frames:** Choose **None** or one of 8 frames (**Starlight**, **Washi**, **Bamboo lattice**, **Signal**, **Blossom**, **Fine line**, **Lantern**, **Veil**). **Frame and caret colour** and **Ruled lines** appear only when a frame is active; **Backdrop** is always available.
- **Backdrop images:** Accept JPEG or PNG up to 50 MB; copied into `<config>/focus/`. Fit modes: **Cover** (with horizontal/vertical position), **Contain**, **Tile**, plus **Darken** and **Blur** (0–100 px).
- **Dimming:** Fade everything except the current paragraph, sentence or line.
- **Local collections:** Quit Ruqoku and place a `collection/` folder (containing `presets.toml`, referenced images and optional `previews/`) inside `<config>/focus/`. Collection presets are read-only; duplicate to edit.
- **Unreadable `presets.toml`:** Ruqoku loads readable presets and keeps edits in memory until quit without overwriting the file. Fix or remove `<config>/focus/presets.toml` and restart.
