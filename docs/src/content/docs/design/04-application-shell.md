---
title: "4. Application shell"
---

*Milestone: M1 for the minimal shell (tree, one pane, status bar, settings). M2 for panes, inspector, palette and menus.*

## 4.1 Window layout

```
+--------------------------------------------------------------------------------------+
| [*] File Edit View ... Help  [ Search My Novel  [>] for commands ]  [Tree][Insp] _ # x|  Title bar
+----------------+---------------------------------------------+-----------------------+
| Tree | Col | Q |  <  >  Chapter 1 / Scene 2      [E][C][O] 縦 |  Synopsis | Meta | Snap|  Pane header / inspector tabs
|----------------|---------------------------------------------|-----------------------|
| v Manuscript   |                                             |  Synopsis             |
|   v Chapter 1  |                                             |  +-----------------+  |
|       Scene 1  |                                             |  | Akira meets ... |  |
|     > Scene 2  |          (document text, vertical           |  +-----------------+  |
|   > Chapter 2  |           or horizontal)                    |                       |
| v Characters   |                                             |  Notes                |
|     Akira      |                                             |  +-----------------+  |
| v Research     |                                             |  | check the date  |  |
|     Kyoto map  |                                             |  +-----------------+  |
|   Trash        |                                             |                       |
|                |                                             |  Label: POV Akira     |
+----------------+---------------------------------------------+-----------------------+
| Saved | 2,184 / 3,000 [===  ] 73%    Session 1,204 / 2,000   Manuscript 48,220   100%  日本語 |  Status bar
+--------------------------------------------------------------------------------------+
```

- **SH-1** The window consists of a title bar, a left sidebar (Tree), a central pane area, a right sidebar (Inspector) and a status bar.
- **SH-2** Both sidebars can be hidden, shown and resized by dragging their edge. Their widths and visibility persist per project.
- **SH-3** The minimum window size is 960 × 600 logical pixels. Below 1100 pixels of width the inspector overlays the pane area instead of shrinking it.
- **SH-4** Window size, position, maximised state and the pane layout are restored when the project is reopened.

## 4.2 Title bar

- **SH-5** The title bar shows a centred search field whose placeholder names the project it searches (`Search My Novel`, `My Novelを検索`) and how to reach the commands (`>`). A long title is cut short with an ellipsis before any of the rest is. The field opens project search (§8.2) or, with a leading `>`, the command palette (§4.8).
- **SH-6** On macOS the title bar integrates with the native traffic-light controls and the native application menu. On Windows and Linux the title bar is client-drawn, holds the window controls, and shows the application menus by name along it after the app's seal. While one menu is open, pointing at another name or pressing `Left` or `Right` opens that one instead.
- **SH-7** Toggle buttons for the tree and the inspector sit at the trailing end of the title bar.

## 4.3 Tree sidebar

*Milestone: M1 basic (create, rename, select, delete). M2 drag and drop, multi-selection, context menus.*

The sidebar has three tabs: **Tree**, **Collections** (§8.1) and **Search** (§8.2).

**Row anatomy.** Disclosure arrow, kind icon, title, and an optional trailing badge. The label colour appears in the kind icon or as a tint over the whole row (setting). What the active pane lays out (its container or each item of a multi-selection, and the cards or rows chosen in it) has its title in bold, unless the row is selected, as the selection's fill already marks it. Selected rows next to each other join into one band. Among several selected rows, only the one the inspector shows takes the accent's fill, as its card or row is ringed in the pane; the others share a neutral band. The trailing badge shows one of: nothing, character count, target progress, or status (setting).

- **TR-1** Single click selects an item and opens it in the active pane. `Alt`-click opens it in the next pane, creating a split if only one pane exists. Middle click does the same.
- **TR-2** Double click, or `F2`, starts inline renaming. `Enter` commits, `Esc` cancels. An empty title falls back to a placeholder ("Untitled" / "無題") without being stored.
- **TR-3** `Mod+N` creates a document after the selected item at the same level. `Mod+Shift+N` creates a folder. A new item enters rename mode immediately. When focus is in an editor, `Mod+N` creates the new document after the document being edited.
- **TR-4** Drag and drop reorders and reparents items. Drop indicators distinguish *before*, *after* and *into*. Hovering a collapsed container for 600 ms expands it. Dragging near the top or bottom edge scrolls the tree.
- **TR-5** Multi-selection uses `Mod`-click (toggle) and `Shift`-click (range). A multi-selection can be dragged, labelled, given a status, trashed, added to a collection, and opened as a continuous view, cards or outline.
- **TR-6** Keyboard: arrow keys move the selection; `Right`/`Left` expand and collapse; `Mod+Up`/`Mod+Down` move the item among its siblings; `Mod+Right`/`Mod+Left` indent and outdent it; `Delete` moves it to the trash; `Enter` opens it in the active pane and focuses that pane.
- **TR-7** Dropping an item onto a pane opens it there. Dropping onto a collection in the Collections tab adds it to that collection.
- **TR-8** Image files dropped from the operating system onto the tree are imported as `image` items at the drop position (under Research or a custom root). Text files (`.txt`) dropped onto the tree are imported as `text` items (§13.5).
- **TR-9** A filter field above the tree narrows it to items whose title matches; ancestors of matches stay visible.
- **TR-10** Moving an item to the trash never asks for confirmation; it is undoable with `Mod+Z` while the tree has focus and restorable from the trash. Emptying the trash asks for confirmation and states how many items and characters will be deleted permanently.
- **TR-11** Tree operations (create, move, rename, trash, restore, metadata change) have their own undo stack, separate from text undo, at least 100 steps deep.

**Context menu.** New document, New folder, Rename, Duplicate, Convert to folder / document, Label ▸, Status ▸, Add to collection ▸, Take snapshot, Open in ▸ (pane choices), Open as ▸ (Continuous, Cards, Outline), Copy for posting ▸, Export…, Split and Merge commands when applicable, Reveal in file manager, Move to trash. In the trash: Restore, Delete permanently.

## 4.4 Panes

*Milestone: M2.*

- **PN-1** The pane area holds one to four panes. A pane is split to the right (`Mod+\`) or downward (`Mod+Shift+\`). Any nesting that yields at most four panes is allowed, including a 2 × 2 grid.
- **PN-2** Splitting duplicates the current subject and view into the new pane. A fifth split is refused; the command is disabled when four panes exist.
- **PN-3** Dividers between panes are draggable. Double-clicking a divider equalises the two sides.
- **PN-4** Exactly one pane is **active**. It is marked by an accent line on its header. The other panes' headers sit back: on the sidebar's tone, with their title and controls dimmed until the pointer is over them, and their chosen segments in the text's colour, as only the active pane's take the accent. Clicking inside a pane, or moving focus into it with `Mod+Alt+Arrow`, makes it active. Tree clicks and menu commands act on the active pane.
- **PN-5** A pane can be **locked** from its header menu. A locked pane ignores "open here" requests from the tree; the request goes to the next unlocked pane.
- **PN-6** Each pane has a navigation history. `Alt+Left`/`Alt+Right` (`Mod+[`/`Mod+]` on macOS) go back and forward. History entries remember subject, view, writing mode, caret and scroll position. Depth is 50 entries.
- **PN-7** `Mod+W` closes the active pane. The last remaining pane cannot be closed. Closing a pane never discards text because all buffers are saved automatically.
- **PN-8** A Cards or Outline pane has a toggle **"Open selection in other pane"** in its pane menu. When on, selecting a card or row opens that item in the neighbouring pane, so one pane can drive another.
- **PN-9** Tab strips inside panes are not provided in v1 (D10).
- **PN-10** Dragging a pane's header grip or title to its own edge duplicates the view there. An edge of another pane moves the live view there; the center swaps the two panes. A preview shows the resulting layout. Moving and swapping remain available at four panes. `Mod+Alt+Shift+Arrow` swaps with the neighbour in that direction, keeping focus on the moved pane.
- **PN-11** Dropping tree items on an editor edge opens them in a new pane; a center drop opens them in place. Cards and Outline keep their own body drop targets.

## 4.5 Pane header

**Header** (left to right): back and forward buttons; the breadcrumb path, ending in the subject's icon and its title, which is editable in place; the view switch, a menu button named by the current view and its icon that lists Editor, Continuous, Cards and Outline, with those the subject can't show disabled; the writing-mode toggle (縦 / 横) for text views; the pane menu (split right, split down, lock, close).

A pane has no footer. What it would say at its foot appears in the status bar while the pane is active (§4.7), so a split never stacks a bar under each pane above the window's own.

## 4.6 Inspector

*Milestone: M2 (Synopsis, Notes, Metadata, and the Snapshots tab without Compare). M4 (Compare).*

The inspector shows the **inspected item**: the document being edited in the active pane; in Continuous view the document containing the caret; in Cards and Outline the selected card or row; otherwise the pane's subject.

| Tab | Content |
|---|---|
| **Synopsis** | The synopsis editor (the text of the item's card) above the notes editor, each under its own heading. Each sits on a sheet of the page's tone with a soft edge and takes a raised frame while it is being edited. The synopsis is as tall as its text (a few lines when empty, scrolling past a cap); the notes fill the rest of the panel below it, never shorter than a few lines, and scroll within it. For image items the image thumbnail appears above the synopsis. |
| **Metadata** | Label, status, keywords, custom fields, "Include in export", document target, created and modified times, character counts (own and including descendants). |
| **Snapshots** | The snapshot list for the document with Take, Compare, Restore and Delete (§9). |

- **SH-8** Synopsis and notes are plain horizontal text edited with the standard multi-line input component. They are saved automatically like document text.
- **SH-9** When several items are inspected at once (multi-selection), the Metadata tab shows shared values, marks differing values as "Mixed" and applies an edit to all of them.

## 4.7 Status bar

One bar at the foot of the window. Left to right:

- save state ("Saved", "Saving…", or an error with a "Details" link);
- the active pane's readout: in a text view, the character count of the subject, or of the selection when one exists, with the document target and a progress bar when a target is set (click to set the target), and in Continuous view the number of documents and the title of the one containing the caret; in Cards, the number of cards, their characters and how many are selected; for an image or web page, its summary;
- the number of active convention warnings in the current document (click to jump to the next);
- at the trailing end, the session count against the session target, the manuscript count against the manuscript target, the active pane's text zoom while it is not 100% (click to reset) and the interface language.

The writing mode isn't repeated here: the pane header's 縦 / 横 toggle shows it.

- **SH-10** Clicking a count opens the Targets and statistics popover (§10.4).

## 4.8 Command palette and quick open

*Milestone: M2.*

- **SH-11** `Mod+Shift+P` opens the command palette: a fuzzy-searchable list of every command with its current shortcut. Commands are searchable in both interface languages regardless of the current one.
- **SH-12** `Mod+P` opens quick open: a fuzzy search over item titles across the project. `Enter` opens in the active pane, `Alt+Enter` in the next pane. Title matching folds full-width and half-width forms and hiragana and katakana (§8.2).

## 4.9 Menus

The application menu contains: **File** (New project, Open project, Open recent, New document, New folder, Import text files, Export, Copy for posting, Close project, Quit), **Edit** (Undo, Redo, Cut, Copy, Paste, Paste without assists, Select all, Find, Replace, Find in project, Ruby, Emphasis dots, Format paragraph indentation), **View** (view modes, writing mode, panes, sidebars, focus mode, zoom, typewriter scrolling, invisible characters), **Document** (Take snapshot, Snapshots, Split at caret, Split with selection as title, Merge, Move to trash, Convert), **Project** (Project settings, Targets, Writing history, Labels and statuses, Empty trash), **Window**, **Help** (Keyboard shortcuts, About).

- **SH-13** Every menu item is backed by the same command as its toolbar button, palette entry and shortcut, and shows the shortcut currently bound to it. Wherever a shortcut is shown (menus, button tooltips, the palette, the shortcut editor) it is drawn as key caps, one per key (`Ctrl` `Shift` `P`, or `⇧` `⌘` `P` on macOS).

## 4.10 Start screen and project management

*Milestone: M1.*

- **SH-14** With no project open, the window shows the start screen: a list of recent projects (title, folder path, last opened, manuscript character count), **New project** and **Open project**.
- **SH-15** **New project** asks for a title, a parent folder, a template and the default writing mode. It does not ask where the story will be posted (EX-16). It creates `<parent>/<title>/` (the folder name is the title with characters illegal in file names replaced).
- **SH-16** Templates in v1: **Blank** (the three fixed roots) and **Web novel** (Manuscript with 第一章 containing 第一話; custom roots 登場人物, 世界観, プロット). Template content is localised to the interface language at creation time.
- **SH-17** **Open project** accepts either a project folder or its manifest file `project.ruqoku`. Recent projects whose folder no longer exists are shown greyed with a "Remove from list" action.
- **SH-18** The application reopens the last project on launch (setting, default on).
- **SH-19** A project already open in another running instance is refused with a message naming the lock holder (§14.4).

## 4.11 Visual design

- **Tone.** Calm, flat, low contrast in the chrome and high contrast in the text. The editor reads as a sheet of paper on a neutral surround; everything else recedes.
- **Colour.** One accent colour (user-selectable from eight presets; vermilion, 朱, by default, which sits with the warm neutrals where a blue would stand apart from them). Label colours are the only other saturated colours in the interface. Semantic colours for success, warning and error are muted.
- **Shape and spacing.** 6 px corner radius on controls, 8 px on cards and popovers; a 4 px spacing grid; hairline dividers instead of boxes.
- **Typography.** The interface uses the system UI font with a bundled Japanese sans-serif as the preferred CJK face (§18.5). Interface text keeps to one scale of four sizes: 13 px for secondary text (the status bar, hints, counts, shortcuts and column headers), 14 px for body and control text, 16 px for titles and 18 px for the headings of dialogs and popovers. Nothing in the chrome is smaller than 13 px, and a test holds the chrome to the scale. The editor's typography is independent (§5.13).
- **Sizes.** Every control (button, field, dropdown, icon button, stepper, segmented track) is 24 px tall, and every list row 28 px. Icon buttons side by side stand 4 px apart.
- **Icons.** One outline icon family, taken from the component library's default set: 16 px in icon buttons, 14 px in list rows.
- **Motion.** Short (120–180 ms) fades and slides for sidebars, popovers and focus mode. No motion when the operating system requests reduced motion.
- **Themes.** Light, Dark and "Follow system". The editor surface has its own palette choice, independent of the interface theme: White, Paper (生成り), Sepia, Dark, Black. Custom themes are `[Later]`.
