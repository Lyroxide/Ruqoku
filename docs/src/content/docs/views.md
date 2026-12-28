---
title: Views
description: Editor, Continuous view, Cards (Grid, Lanes, Freeform with arrows), Outline and filtering.
---

## Switching views

| Shortcut | View |
|---|---|
| **Ctrl+1** | Toggle between **Editor** and **Continuous** |
| **Ctrl+2** | **Cards** |
| **Ctrl+3** | **Outline** |

Each folder remembers its last view. From the editor, **Ctrl+2** / **Ctrl+3** open the parent folder with the current document selected; from Continuous view, **Ctrl+1** opens the document at the caret. Click an ancestor folder in the toolbar's place field to step up to it (Editor and Cards open it as Cards; Continuous and Outline keep their view).

## Continuous view

Displays every document (including nested documents and folders with text) in a folder or multi-selection as one editable stream while keeping separate files on disk.

- **Alt+Page Down** / **Alt+Page Up** jump between documents (also works in the single-document editor within the same top-level folder).
- Click a document title to select it in the tree; double-click to open it alone in the editor.
- Selections crossing a locked or read-only document block edits across the whole selection.
- Configure document titles and separators in **Settings > Views > Continuous**.

## Cards

In vertical books, cards render as tall vertical slips running right-to-left; in horizontal books, wide cards run left-to-right (override in **Settings > Views > Cards > Row direction**). Cards without a synopsis preview dimmed body text (untouched built-in document templates leave the preview blank).

Use the layout button (**Grid** / **Lanes** / **Freeform**) on the toolbar to switch arrangements, adjust size/spacing (shared across project panes), or pick **Card fields** (hiding **Label** hides its colour; hiding **Characters** hides target bars; custom fields share one line). Multi-selections from the tree group by folder and are read-only for ordering/adding.

Key actions (tree undo **Ctrl+Z** applies):

- **Enter** inserts a new document after the selected card (press **Enter** or **Tab** after typing its title to jump straight into the synopsis; **Ctrl+Enter** saves the synopsis, **Enter** inserts a newline, **Esc** cancels).
- **Ctrl+Enter** (or double-click icon/image) opens the card; **F2** renames; double-click synopsis edits it (slips and small cards open a horizontal overlay sheet).

### Grid and Lanes

- **Grid:** Drag cards to reorder the manuscript, or drop onto a card's centre to nest inside it.
- **Lanes:** Choose **By** (**Label**, **Status**, **Keywords** or a Choice custom field; pick **Keyword lanes** for keywords). Drag between lanes to change the field value (drop in **Unassigned** to clear) or along a lane to reorder in the manuscript.

### Freeform and arrows

Freeform saves card coordinates per folder or collection without changing manuscript order.

- **Pan / Zoom:** Hold **Space** and drag (or middle-drag / scroll; **Shift+wheel** pans horizontally). **Ctrl+scroll** zooms; click the percentage for 100%, **Fit** to frame all cards, **Tidy** to snap to a grid keeping reading order.
- **Arrows:** Drag the handle on a selected card's edge to another card, or **Ctrl+click** two cards and right-click **Connect cards**. **Shift+click** another connected card selects the whole connected group (ignoring direction). Click an arrow and press **Enter** to label it, right-click for **Reverse arrow**, **Delete** to remove without deleting cards. Arrows are board-only and do not create links in **Related**.
- **Apply order:** Click **Apply order** (or **Apply card order to manuscript** in the command palette) to preview and write the top-to-bottom row order back to the manuscript (works on a single folder or manual collection with ≥2 cards; undoable with **Ctrl+Z**).

## Outline

Displays items and metadata in columns (choose columns and **Show synopsis** from **Columns** on the toolbar; column choices apply to all project panes).

- **Sorting:** Click a column header to sort (ascending → descending → manuscript order). Drag reordering is disabled while sorted; click **Restore manuscript order** above the table to re-enable it.
- **Inline and batch editing:** Click cells to edit labels, statuses, keywords, targets, upper limits, export flags or custom fields (**Shift+F2** edits a synopsis). In title, target, upper limit, or custom text/number cells, **Up**/**Down** save and move vertically. Editing a field on a multi-row selection applies the change to every selected row (except synopses; upper limits apply only to rows with a target). Press **Enter** on an unchanged field to copy its value across the selection.
- The footer summarizes item/selection counts, total characters, total target, progress and sums of custom Number fields.

## Filtering and opening in another pane

- **Filter (`Ctrl+F` in Cards or Outline):** Matches title, synopsis, label, status, keywords and custom fields (including hidden columns, excluding body text), case- and width-insensitively. Persists when switching between Cards and Outline for the same items; clears on **Esc**, folder change or adding a card. In Outline, parent rows remain visible for nested matches and totals still include hidden items. Clear the filter before reordering.
- **Open selection in other pane:** Available in the **…** toolbar menu in Cards and Outline; selecting a single card or row opens it in another pane while keeping the board/table open.
