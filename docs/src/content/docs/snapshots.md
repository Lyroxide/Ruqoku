---
title: Snapshots and compare
description: Manual and automatic snapshots, inline and side-by-side comparison, and restoring full versions or single changes.
---

A snapshot saves one document's text (including ruby and emphasis) at a point in time.

## Taking snapshots

- **Ctrl+Shift+S** (**File/Document > Take snapshot**): snapshots the active document, or every selected item when the tree, Cards or Outline has focus. Folders with text can have snapshots; images, PDFs, web pages and top-level folders cannot. Paragraphs containing only an automatic indent save blank.
- **Titled snapshot:** **File/Document > Take snapshot with title**, or enter a title at the top of the inspector's **Snapshots** tab and click **Take**.
- **Snapshot all episodes:** Right-click **原稿** or any folder inside it to take a shared-title manual snapshot of every nested episode (including locked and export-excluded episodes; skips folders' own text).

## Automatic snapshots

Ruqoku automatically takes a snapshot before bulk text operations (named after the trigger and document title):

| Trigger | Automatic snapshot |
|---|---|
| Restoring a snapshot | **Before restoring a snapshot** |
| Splitting (`Ctrl+K`, `Ctrl+Shift+K`) | **Before splitting** |
| Merging (`Ctrl+Shift+M`) | **Before merging** |
| **Replace all**, **Replace in project**, or **Add ruby to names** | **Before replacing** |
| **Tidy Manuscript** or **Format paragraph indentation** on a whole document | **Before formatting** |
| Resolving an external-edit conflict | **Before resolving a conflict** |
| Applying crash-recovered text | **Before using recovered text** |
| First edit of the day (when enabled) | **First edit of the day** |

Configure **Take an automatic snapshot at the first edit of each day** (off by default) and **Automatic snapshots kept per document** (**1–999**, default **20**) in **Settings > General > Snapshots**. Oldest automatic snapshots prune past the limit; manual snapshots are never deleted automatically.

## Comparing and restoring

Open **Document > Snapshots** (or **Ctrl+Shift+I** > **Snapshots**). Click a snapshot to compare, restore or delete (**Delete** is permanent). To compare two snapshots against each other, **Ctrl+click** both and click **Compare the two** (the earlier snapshot is always treated as older).

- **Compare view:** Uses the pane's writing mode and zoom, and updates live as you edit the document in another pane. Added text is tinted green and underlined; removed text is tinted red and struck through (ruby and emphasis differences count as changes). Switch between **Inline** and **Side by side** (command palette: **Toggle inline / side by side**). Keys: **F7** (**Next change**), **Shift+F7** (**Previous change**), **F6** (**Go to the other version** side by side).
- **Restore one change:** When comparing a snapshot with the current text, navigate to a change and click **Restore this change** to revert only that hunk (undoable per change in the editor with **Ctrl+Z**; no automatic snapshot is added). Unavailable when comparing two snapshots, while updating, or if the draft is locked, read-only or has an unresolved conflict.
- **Restore whole snapshot:** Takes **Before restoring a snapshot** first, refuses locked or unreadable/non-UTF-8 files, and can be undone via **Undo restore** or tree **Ctrl+Z**.

## Scope

Snapshots store text, ruby and emphasis only — not titles, synopses, notes, metadata or tree positions. They live inside `.ruqoku/data/attachments/<id>/snapshots/` and are deleted when you empty Trash; use automatic ZIP backups in [Saving and recovery](../saving/) for copies outside the project.
