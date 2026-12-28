---
title: The project tree
description: Create, open, move, split, merge and delete the documents and folders of a project in the tree.
---

The tree holds every item in your project: documents, folders, pictures, PDFs and web pages. Its order is the order of your story. The top-level folders stand as tabs on the spine, and the panel beside the spine shows what is in the one you opened. This page covers how to create, open, select, move, split, merge, lock and delete items.

## Open a folder from the spine

Click a tab on the spine to open its panel. Click the same tab again, press **Ctrl+Shift+L**, or choose **View > Show or hide the panel beside the spine** to close it. The open tab has a mark in the accent colour. When you are writing in another folder, that folder's tab has a smaller mark.

At the top of the panel is the folder's name, which you can click to open the folder itself. Beside it are buttons for **Filter by title**, **New document** and **New folder**.

When the window is too low for every tab, the last folders go under **More**. Click it and choose a folder. You can also use **Tab** to reach **More** or the project title, then press **Enter** to open the menu.

To see icons instead of names on the spine, right-click a tab and choose **Show the spine as icons**. A folder without an icon of its own shows a character from its name.

## Top-level folders hold everything else

Every project has these three folders. Built-in templates use their Japanese names even with English menus. Existing projects and personal templates keep their saved names.

| Folder | What it holds |
|---|---|
| **原稿** (Manuscript) | The story itself. Export and **Copy for posting…** read the documents in it, in tree order. Only documents and folders can go here. |
| **資料** (Research) | Notes, pictures, PDFs and web pages that are not part of the story. |
| **ごみ箱** (Trash) | Items you have deleted. They stay here until you empty the trash. |

A **Web novel** project starts with **登場人物** (Characters), **世界観** (World) and **プロット** (Plot) between **原稿** and **資料**. You can rename those three, but not **原稿**, **資料** or **ごみ箱**.

You can put the top-level folders in the order you like. Drag a tab along the spine, right-click it and choose **Move up** or **Move down**, or press **Ctrl+Up** or **Ctrl+Down** while the tab has focus. **ごみ箱** always stays at the foot of the spine. Each folder keeps its contents and purpose. You can't delete a top-level folder or put it inside another folder.

A small card at the end of a folder's row means the folder recognises names: the documents under it are name pages, and their names are marked in your text. For a top-level folder, right-click its tab to see whether **Recognise names** is ticked. See [Names](../names/).

To see character pictures in **Collections**, right-click a folder outside **Manuscript** and **Trash** and choose **Show character portraits**. This is separate from **Recognise names**. See [Planning](../planning/).

Inside the top-level folders, a folder groups items and a document holds text. A folder can have text of its own, and a document can have documents under it. Pictures, PDFs and web pages can't hold other items. For pictures, PDFs and web pages, see [Research](../research/).

If Ruqoku finds items it can't place when it opens a damaged project, it puts them in a **Recovered** folder inside **Research**. See [Saving and recovery](../saving/).

## Create documents and folders

1. Select the item the new one should follow, or keep writing in a document.
2. Press **Ctrl+N** for a document or **Ctrl+Shift+N** for a folder. The **+** button and the folder button at the top of the panel do the same, as do **File > New document** and **File > New folder**.
3. The panel opens at the new item. Type a title and press **Enter**.

The new item goes directly after the document you are writing in, or after the selected row if the tree has focus. If that row is a top-level folder, the new item goes at the end of it. With nothing selected, or with the selection in the trash, it goes at the end of **Manuscript**. The buttons at the top of the panel always create the item in the folder the panel shows. If the list is filtered by title, the filter is cleared so that you can see the new item. A new document opens in the active pane.

## Start from a document template

You can assign a default template to any folder so that every new document inside it starts with headings or prompts already filled in.

1. Select a folder (including a top-level folder), open the **Details** tab of the inspector and find **New document defaults**.
2. Choose a template. **Inherit** uses the nearest parent folder's setting; **Blank** stops inheritance. The folder's [character target](../targets/) is configured independently.

**Ctrl+N**, new cards (including **Enter** in Cards) and new name pages all use the destination folder's defaults. **Enter** in the tree still opens the selected row. To create a document inside a folder or document instead of after it, right-click it and choose **New child document**. To preview templates or pick a different one just once, choose **File > New document from template…**. It opens with the destination folder's template chosen. Pick another, look at its preview, and click **Create document**. Template headings are ordinary text and count toward the document's length.

To create your own template, choose **File > Save document as template…**. It saves the text, synopsis, notes, icon, target and planning fields inside this project (a folder must have text of its own). Type a name and click **Save**, or choose one of **My templates** and click **Replace**. To **Duplicate**, **Rename** or **Delete** a template, choose it in **New document from template…** and use the buttons at the foot. Built-in templates can only be duplicated, and their English and Japanese names are reserved. You can press **Enter** to confirm a replacement or deletion.

A few details to keep in mind:

- Built-in templates (**Character sheet**, **Location sheet** and **Episode beat sheet**) use Japanese headings in both the preview and new documents, even when the menus are in English. Custom templates keep whatever text you saved.
- If a folder points to a missing template, new documents start blank and **Details** flags it so you can pick another template or **Inherit**.
- Deleting a custom template resets any folders using it to **Blank** and clears tree undo history. Existing documents are never changed.
- Imports, duplicates, moves and splits don't apply folder defaults.

## Open an item

Click a row to open it in the active pane. The arrow keys only select rows. Press **Enter** to open the selected one.

What you see depends on the item:

- A document opens in the editor.
- A document with documents under it opens in the view you last used for it, the editor at first.
- A folder or top-level folder opens in the view you last used for it, the Continuous view at first.
- A picture, PDF or web page opens in its viewer.

An item shown in a pane has a short line in the accent colour at the edge of its row. If a Continuous view already shows the document you click, the view scrolls to it instead. Turn this off with **Clicking a document in the tree scrolls to it in the continuous view** in [Settings](../settings/).

To open an item in another pane, **Alt+click** it or click it with the middle button. For other ways, see [Panes](../panes/).

## Select several items

| To | Do this |
|---|---|
| Add or remove one row | **Ctrl+click** it |
| Select a range | **Shift+click** the last row |
| Extend the selection | **Shift+Up** or **Shift+Down** |

Right-clicking a row outside the selection selects that row alone. Commands in the context menu act on every selected item.

## Choose an item icon

Right-click a row or a tab and choose **Item icon…**. Click a symbol, such as **Character**, **Map** or **Scene**. Under **Make one from a character**, you can choose a character of the title instead, or type **Any one character**. You can change several selected rows together. Choose **Back to the default** to get the item's usual icon again. The icon doesn't change what the item can hold.

## Find an item by its title

Click **Filter by title** at the top of the panel, then type in the field that opens. The panel keeps the items in this folder whose titles contain what you type, and the folders that hold them. Hiragana and katakana match each other, as do full-width and half-width letters. Items the filter hides are no longer selected, so a command never reaches one you can't see. Clearing the filter goes back to the item you were on. If nothing matches, the panel says **No titles match**. To find an item in any folder, use [Quick open](../panes/).

Press **Enter** or **Down** to move from the field to the rows. Press **Esc** to clear the field. Press **Esc** again in the empty field to close it and go back to the rows. Clicking the filter button again clears and closes the field.

## Rename an item

Press **F2**, double-click the row, or choose **Rename** from the context menu. The document's name on the toolbar has the same menu. Type the new title and press **Enter**. Clicking elsewhere also keeps it. Press **Esc** to leave the old title. While you write, **Rename** in the command palette renames the document you are in.

Changing a title also renames the file or folder on disk. A chapter takes its documents with it. Notes, snapshots and links stay attached. If the name is already in use, Ruqoku adds a number to the filename, not to the title. See [The project folder](../project-files/).

## Move items

### Drag rows

Drag a row to a new place. A line or a frame shows where it lands.

- Drop on the upper or lower edge of a row to place the item before or after it. Drop in the space below the last row to place it after that row.
- Drop on the middle of a folder or document to put the item inside it, at the end.
- A picture, PDF or web page row only takes items before or after it.
- To move an item to another top-level folder, drop it on that folder's tab. Hold it over the tab for a moment to open the folder's panel and choose the exact place.

If you drag a selected row, every selected item moves with it. Hold the pointer over a closed folder and it opens after a moment. Drag near the top or bottom of the panel to scroll. Dropping an item on the trash at the foot of the spine deletes it. To open an item beside your draft instead, drag it onto a pane, as [Panes](../panes/) describes.

### Use the keyboard

These keys work while the tree has focus. They move one item, the row you last clicked or reached with the arrow keys.

| Key | Moves the item |
|---|---|
| **Ctrl+Up** | before the previous item at the same level |
| **Ctrl+Down** | after the next item at the same level |
| **Ctrl+Right** | into the previous item at the same level, at the end |
| **Ctrl+Left** | out of its folder, to directly after the folder |

Other tree keys:

| Key | Action |
|---|---|
| **Up**, **Down** | Previous or next row |
| **Right** | Expand, or go to the first item inside |
| **Left** | Collapse an open row, or select the parent of a closed or empty row |
| **Enter** | Open |

### Where items can't go

Ruqoku refuses a move it can't make and tells you why. Only documents and folders can go in **Manuscript**. Pictures, PDFs and web pages can't hold other items. An item can't go inside itself, and items in the trash can't take new items until you restore them.

## Add files from outside

Drop files from your file manager onto a row or onto a tab of the spine. Text files become documents in that place. Pictures and PDFs become separate items outside **Manuscript**. A drop directly into **Manuscript** adds only the text files.

Press **Ctrl+V** in the tree to paste what you copied: a picture, files, or web addresses, one per line. Each address becomes a web page. To import text with more control, see [Importing text](../import/). For pictures, PDFs and web pages, see [Research](../research/).

## The context menu

Right-click a row, or select it with the arrow keys and press **Shift+F10**. A tab on the spine and the name on the toolbar have the same menu. It shows only what applies to the selected items.

| Item | What it does |
|---|---|
| **Open in** | Opens the items in a chosen pane, a **New pane** or a **New window** |
| **New document**, **New folder** | Creates an item after this one, or at the end of a top-level folder |
| **New child document** | Creates a document inside this folder or document |
| **Save document as template…**, **New document from template…** | Saves a document template or creates a document from one, as described above |
| **Import image…**, **Link image instead of copying…**, **Import PDF…**, **Add web page…** | Adds a picture, PDF or web page, as [Research](../research/) describes |
| **Rename** | Edits the title in place |
| **Duplicate** | Copies the items, as described below |
| **Convert to folder**, **Convert to document** | Changes the kind of item |
| **Lock**, **Unlock** | Keeps the text from changing, as described below |
| **Recognise names** | Makes the documents under a folder name pages, as [Names](../names/) describes |
| **Show character portraits** | Shows a strip of portraits for this folder in **Collections** |
| **Item icon…** | Chooses a symbol for the selected items or restores their usual icons |
| **Move up**, **Move down** | Moves a top-level folder along the spine |
| **Take out the memo** | Puts one of the item's [memos](../planning/) on the page |
| **Label**, **Status** | Sets a label or status, or **None** |
| **Add to collection** | Adds the items to a manual collection, or to a **New manual collection…** |
| **Exclude from export with descendants**, **Include in export with descendants** | Sets whether export uses these documents |
| **Take snapshot**, **Take snapshot with title** | Saves a copy of the text, as [Snapshots and compare](../snapshots/) describes |
| **Snapshot all episodes** | On **Manuscript** or a folder inside it, saves a [snapshot](../snapshots/) of each episode underneath it |
| **Open as continuous view**, **Open in cards view**, **Open in outline view** | Opens the items in that view |
| **Copy for posting…**, **Export…** | Sends the items out, as [Copying and exporting](../export/) describes |
| **Merge documents** | Joins the documents into one |
| **Show in file manager** | Opens the item's folder on disk |
| **Move to trash** | Deletes the items |

Labels, statuses and collections are covered in [Planning](../planning/).

## Duplicate an item

Choose **Duplicate** from the context menu or **Document > Duplicate**. The copy appears directly after the original and is named like "赤鉛筆の印 (copy)". Everything under the item is copied too, with the same titles.

Copies keep the icon, label, status, keywords, custom fields, comments, target, writing direction and export setting. They are unlocked for editing. Snapshots stay with the original. Pictures, PDFs and web pages can't be duplicated.

## Change a folder into a document

Choose **Convert to folder** or **Convert to document** from the context menu, or **Document > Convert between folder and document**. Only the kind changes. The text and the items inside stay as they are.

## Lock a document

Lock a document you don't want to change by accident, such as a finished chapter. Choose **Lock** from the context menu or **Document > Lock or unlock document**. A lock appears at the end of its row in the tree and beside its name on the toolbar.

While a document is locked, you can read it, select its text and copy it, but typing, pasting, deleting and undo do nothing, and a notice says **Unlock this document to edit it**. Splitting, merging and restoring a snapshot refuse it, and **Replace in project** leaves its text alone. Its title, synopsis, notes, label and other fields can still change.

To unlock it, choose **Unlock** from the context menu, or click the lock on the toolbar. A folder's own text locks the same way. Locking a folder doesn't lock the documents under it.

## Split a document in two

1. Put the caret where the new document should begin.
2. Press **Ctrl+K** or choose **Document > Split at caret**.
3. Type a title for the new document and press **Enter**.

The text from the caret onward moves into a new document directly after the original, at the same level. Its title starts as the old title followed by " 2". Both parts keep the original export setting. Comments move with the start of their passage. A comment spanning the split stays on the first part.

To title the new part with words from the text, select those words and press **Ctrl+Shift+K** or choose **Document > Split with selection as title**. The split happens at the start of the selection, and the selected words stay at the top of the new document.

Ruqoku takes a snapshot of the document before it splits, so you can get the old text back. See [Snapshots and compare](../snapshots/).

## Merge documents into one

1. Select documents that sit at the same level, or select one document to merge it with the one after it.
2. Press **Ctrl+Shift+M**, or choose **Document > Merge documents** or **Merge documents** from the context menu.

The first document keeps everything. The texts are joined in tree order with one blank line between them. Synopses and notes are joined the same way, and keywords are combined. Items under the other documents move to the end of the first one.

The other documents go to the trash with their text unchanged. Ruqoku also takes a snapshot of every document first. If the documents are not at the same level, the command says **Only documents at the same level can be merged**.

Select at least two rows in a filtered tree, Cards or Outline. In Continuous view, select the documents in the tree. In an unfiltered tree or a single document you can still merge with the next sibling. The documents must have the same export setting.

Comments follow their passages into the merged document. Split and merge results open in an unlocked pane.

If you edited the text in another app and Ruqoku found a comment's passage in a new position, you can still undo a split or merge in the tree. **Undo** and **Redo** stop if they would hide newer writing or overwrite a later change to a comment.

## Leave documents out of export

Choose **Exclude from export with descendants** to keep a part of **Manuscript** out of export and posting copy. The documents stay where they are. Their rows are fainter and have a crossed-out eye at the end. Choose **Include in export with descendants** to bring them back. To change one document at a time, use the inspector or the **Export** column of the Outline view, as [Views](../views/) and [Copying and exporting](../export/) describe.

## Delete items and empty the trash

Choose **Document > Move to trash** to move the current document or selected items to the trash. With the tree focused, you can also press **Delete** (**Command+Backspace** also works on a Mac). You can also choose **Move to trash** from the context menu, or drag the items onto the trash at the foot of the spine.

To put the items straight back, click **Undo** in the **Moved to the trash** notice.

### Restore an item

An open document marked **In Trash** is read-only, even after you reopen the project. Restore it to edit the text. Any lock you set before moving it to the trash stays in place.

Click the trash at the foot of the spine to open it. Click the **Restore** button on an item at the top level, or choose **Restore from trash** from the context menu. The item goes back to where it was. If that place is gone, it goes to **Research**. To put it somewhere else, drag it onto another tab of the spine.

### Delete for good

To delete one item for good, right-click it in the trash and choose **Delete permanently**. To delete everything in the trash, right-click the trash on the spine and choose **Empty trash**, or choose **Project > Empty trash**.

Ruqoku asks first and shows how many items and characters you are about to delete. Their snapshots are deleted with them. This can't be undone.

Files Ruqoku doesn't manage, such as `references.md`, stay on disk. A folder left behind only for those files won't reappear in the trash.

## Undo changes to the tree

The tree has its own undo history, separate from the text. With the tree or the spine focused, press **Ctrl+Z** to undo the last change to the project's structure, and **Ctrl+Shift+Z** or **Ctrl+Y** to redo it. The **Undo** button in a notice applies only to the latest change. After another change the button disappears and the notice closes on its own.

The history covers creating, renaming, moving, deleting and restoring items, splitting and merging, duplicating, importing, and changes to labels, statuses, locks and other fields. **Ctrl+Z** in the Cards and Outline views uses the same history. It keeps the last 200 changes.

- Undoing the creation of an item moves the item to the trash.
- If undo or redo would discard later edits, Ruqoku keeps the edits and says **The item has changed, so this step can't be applied**.
- Emptying the trash or deleting an item for good clears the history.
- The history ends when you close the project.

Undo for text works per document in the editor. See [Writing Japanese](../writing/).

## Change what each row shows

In [Settings](../settings/), on the **Views** tab under **Tree**:

- **Label colour** shows a label's colour on the **Icon** or as a **Row tint**.
- **Badge at the end of each row** shows **None**, the status, the **Character count** of the item and everything under it, or **Target progress**. At first it shows the status as a small mark; rest the pointer on the mark to read its name. For targets, see [Targets and statistics](../targets/).

Other marks appear at the end of a row when they apply: a slip of paper for an item with [memos](../planning/), a card for a folder that recognises names, a crossed-out eye for an item left out of export, and a lock. Click the slip of paper, or drag it onto the page, to take the memo out. When an item has several memos, a number stands on the mark and a click lists them.
