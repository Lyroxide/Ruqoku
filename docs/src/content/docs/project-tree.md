---
title: The project tree
description: Top-level folders, document templates, organizing items, locking, splitting, merging, Trash and tree undo.
---

Toggle the tree panel beside the spine with **Ctrl+Shift+L** or by clicking its spine tab. Right-click a spine tab to switch to **Show the spine as icons**.

## Top-level folders

Every project has three core roots that cannot be renamed, nested or deleted (built-in templates use their Japanese names even with English menus):

- **原稿** (Manuscript): story text in reading/export order. Accepts only documents and folders.
- **資料** (Research): notes, images, PDFs and web pages excluded from exports.
- **ごみ箱** (Trash): deleted items, pinned to the bottom of the spine.

The **Web novel** template adds **登場人物**, **世界観** and **プロット** (renameable). Reorder non-Trash roots by dragging along the spine, right-clicking (**Move up** / **Move down**), or pressing **Ctrl+Up** / **Ctrl+Down** while focused on the tab.

Inside any folder, folders can hold text of their own and documents can hold child documents. Images, PDFs and web pages cannot hold children. Folders outside **原稿** and **ごみ箱** can be marked **Recognise names** (see [Names](../names/)) or **Show character portraits** (for **Collections**; see [Planning](../planning/)). Items that cannot be placed on open go into **Recovered** inside **資料**.

## Creating items and document templates

- **Ctrl+N** creates a document and **Ctrl+Shift+N** creates a folder after the active document (or after the selected tree row, or at the end of a selected root, or at the end of **原稿** if nothing/Trash is selected). Panel header buttons always create inside the open root. Right-click an item for **New child document**.
- Assign a default template per folder (including non-Trash top-level folders; Trash and folders inside Trash have no defaults) in the inspector's **Details > New document defaults**. **Inherit** uses the nearest ancestor folder; **Blank** stops inheritance. Folder character targets are configured independently.
- **Ctrl+N**, new Cards and new name pages use the destination folder's default template. To pick a template once, use **File > New document from template…**. Template text is ordinary prose and counts toward character counts.
- Save a custom template inside the project with **File > Save document as template…** (saves text, synopsis, notes, icon, target and metadata; folders must have their own text). Duplicate, rename, replace or delete templates from **New document from template…** (built-in templates — Character sheet, Location sheet, Episode beat sheet — use Japanese headings in both languages and can only be duplicated).
- Deleting a custom template resets folders referencing it to **Blank** and clears tree undo without modifying existing documents. Imports, duplicates, moves and splits do not apply folder defaults.

## Navigating, filtering and moving

- Clicking a row opens it in the active pane (**Alt+click** or middle-click opens in the next pane). If a Continuous view already displays that document, clicking scrolls to it unless disabled in **Settings > Views > Continuous**.
- **Filter by title** (panel header) filters the open root with kana- and width-insensitive matching. Hidden rows are deselected so commands cannot hit unseen items. Press **Enter** or **Down** to jump to results, **Esc** to clear, **Esc** again to close. For cross-folder lookup, use [Quick open](../panes/).
- **Move items:** Drag rows (drop on a spine tab to move across roots; hold over a tab or collapsed folder to open it; drop on Trash to delete) or use **Ctrl+Up** / **Ctrl+Down** (reorder) and **Ctrl+Right** / **Ctrl+Left** (indent/outdent) while focused on the tree.
- **External files:** Drop files from your file manager onto rows or spine tabs, or press **Ctrl+V** in the tree to paste copied files, an image or newline-separated `http://`/`https://` URLs. Drops directly into **原稿** import only `.txt` files.

## Rename, duplicate, convert, lock and export flags

- **Rename (`F2` or double-click):** Also renames the file or folder on disk while keeping notes, snapshots and links attached. Duplicate filenames get a numeric suffix on disk without changing the title.
- **Duplicate (`Document > Duplicate`):** Copies the item and descendants with metadata, comments, illustration placements, target, direction and export flag. Copies are unlocked; snapshots stay with the original. Images, PDFs and web pages cannot be duplicated.
- **Convert (`Document > Convert between folder and document`):** Changes item kind while preserving text and children.
- **Lock (`Document > Lock or unlock document`):** Prevents text edits, undo, split, merge, snapshot restore and **Replace in project**; metadata remains editable. Locking a folder does not lock its children.
- **Exclude from export:** Context menu **Exclude/Include in export with descendants** toggles export inclusion for a subtree (marked with a crossed-out eye). For a single item, toggle **Include in export** in Details or Outline.
- **Item icon…:** Context menu sets a symbol or single character for one or more selected items (purely visual).

## Splitting and merging

- **Split at caret (`Ctrl+K`):** Moves text from the caret onward into a new sibling document after the current one, preserving the export flag and taking an automatic snapshot first. Comments move with the start of their passage (comments spanning the split stay on the first part).
- **Split with selection as title (`Ctrl+Shift+K`):** Splits at selection start and uses the selected text as the new title while keeping it at the top of the new document.
- **Merge documents (`Ctrl+Shift+M`):** Merges selected same-level siblings (or the current document with its next sibling in an unfiltered tree or single-document editor; must share the same export setting). Joins text, synopses and notes with one blank line, combines keywords, moves child items under the first document, moves merged sources to Trash, and snapshots every involved document first. Undo stops if newer edits or comment changes would be overwritten.

## Trash and tree undo

- **Delete (`Delete`, or `Command+Backspace` on macOS, or `Document > Move to trash`):** Moves items to **ごみ箱**. Trashed documents open read-only (keeping any lock) until restored via **Restore** / **Restore from trash** (returns to the previous parent, or **資料** if gone).
- **Permanent deletion:** Right-click an item in Trash for **Delete permanently**, or use **Project > Empty trash** / Trash tab menu. Deletes snapshots too, cannot be undone, and clears tree undo. Unmanaged files on disk (such as `references.md`) are left untouched.
- **Tree undo:** Separate from editor text undo. Focus the tree, spine, Cards or Outline and press **Ctrl+Z** / **Ctrl+Shift+Z** (**Ctrl+Y** on Windows/Linux). Keeps the last 200 structural/metadata actions; cleared on permanent delete, Empty trash or closing the project. Undoing creation moves the item to Trash; steps that would discard later edits are refused.

## Row marks and badges

Configure in **Settings > Views > Tree**: **Label colour** (**Icon** or **Row tint**) and **Badge at the end of each row** (**None**, status, **Character count** including children, or **Target progress**). Other end-of-row marks: paper slip (item has [memos](../planning/) — click or drag onto the page to open), card (name folder), crossed-out eye (excluded from export) and lock.
