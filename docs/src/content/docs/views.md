---
title: Views
description: Read and plan your story in the editor, the Continuous view, Cards and Outline, and switch between them.
---

A pane can show your project in four views. The editor shows one document. The Continuous view shows several documents as one text. Cards show each item as an index card, and Outline shows the same items as rows of a table. This page covers what each view is for and how to use it.

## Switch views

| View | Key | Menu |
|---|---|---|
| Editor or Continuous | **Ctrl+1** | **View > Switch between the editor and the continuous view** |
| Cards | **Ctrl+2** | **View > Cards view** |
| Outline | **Ctrl+3** | **View > Outline view** |

The toolbar has a button named after the current view, such as **Editor**. Click it to choose **Continuous**, **Editor**, **Cards** or **Outline**. **Editor** is unavailable when the pane shows a folder, a collection or several items.

Each switch keeps your place:

- From the editor, **Ctrl+1** shows the same document in the Continuous view, with anything under it, and keeps the caret where it was.
- From the Continuous view, **Ctrl+1** shows the document the caret is in, alone in the editor.
- From Cards or Outline, **Ctrl+1** shows the same items in the Continuous view.
- From the editor, Cards and Outline show the folder that holds the document, with the document selected.
- In an empty pane, **Ctrl+2** and **Ctrl+3** show the items selected in the tree, or **Manuscript** if nothing is selected.

Ruqoku remembers the last view you used for each folder and opens the folder in it next time. To open items straight in a view, select them in the tree, right-click, and choose **Open as continuous view**, **Open in cards view** or **Open in outline view**. Dragging several items from the tree onto a pane also opens them in the Continuous view.

The place field on the toolbar shows the folders above the document and then the document's name. Click a folder to go up to it. The Continuous view and Outline stay in their view, and the editor and Cards show the folder as cards. The folder opens with the document you came from selected.

## Write one document in the editor

The editor shows a single document. Each pane keeps its own writing direction and zoom. Writing, ruby, emphasis, the writing direction and zoom are covered in [Writing Japanese](../writing/).

Press **Alt+Page Down** to show the next document in tree order and **Alt+Page Up** for the previous one. They stay within the same top-level folder. The same commands are in the **Window** menu as **Next document** and **Previous document**.

## Read several documents in the Continuous view

The Continuous view shows every document in a folder or a selection as one text, in tree order. It includes documents nested under others and folders that have text. You can read and edit across scene breaks, and each document keeps its own file.

If a selection crosses a locked or read-only document, typing or deleting leaves the entire selection unchanged. A message names the locked document. If moving or removing a document would change which passages are selected, the selection collapses to a caret.

- Click a document's title to select the document in the tree.
- Double-click a title to open that document alone in the editor.
- Press **Alt+Page Down** or **Alt+Page Up** to move the caret to the start of the next or previous document.
- The place field names the document the caret is in, and the band shows how many documents the view holds. When you select text, the band counts only the documents in that selection.

In [Settings](../settings/), on the **Views** tab under **Continuous**, **Show document titles between documents** turns the titles on or off, and **Boundary between documents** draws a **Line** or leaves **Extra space only**.

## Plan scenes in Cards

Cards show the items inside a folder as index cards, in tree order. Use them to draft synopses and to see the shape of a chapter.

In a book written vertically, the cards are tall slips of paper with vertical text, and they run from the right. In a book written horizontally, they are wide cards that run from the left. In a narrow pane, the cards shrink to fit.

### What a card shows

An untouched built-in [document template](../project-tree/) leaves the card's text preview empty rather than showing the sheet headings. A synopsis still appears as usual.

By default, each card shows the item's title, synopsis, label, keywords, character count and status. A card without a synopsis shows the start of its text, dimmed. A folder's count is the total of everything in it. A document with a target shows its count against the target with a bar. A picture's card shows the picture. The card of a document that is open in a pane has an accent-coloured edge.

Open the menu labelled **Grid**, **Lanes** or **Freeform** on the toolbar and choose **Card fields** to hide the label, keywords, status or **Characters**, or to show custom fields such as *Location*. Hiding the label also hides its colour. Hiding the count hides the target bar. These choices apply to every Cards pane in this project.

Custom values share one line in project settings order. Rest the pointer on it to read the whole line. Empty fields and unchecked boxes stay off the card. To change a value, use the [inspector](../planning/) or Outline.

If you select several items in the tree and open Cards, you see those items grouped under their folders. Each group includes the text inside its folder cards in its character count. A document shown twice counts only in the first group. You can't reorder or add cards in that case. A collection shows its members as cards. See [Planning](../planning/) for synopses, labels, keywords and collections.

### Select and open cards

| To | Do this |
|---|---|
| Select a card | Click it, or use the arrow keys |
| Add or remove a card | **Ctrl+click** it |
| Select a range | **Shift+click** (a connected group in Freeform), or **Shift** with an arrow key |
| Select with a box | Drag across empty space. Hold **Ctrl** or **Shift** to add to the selection. |
| Select every card | **Ctrl+A** |
| Open a card | **Ctrl+Enter**, or double-click its icon or picture |
| Rename a card | **F2**, or double-click its title |
| Edit the synopsis | Double-click the synopsis |
| Add a card | **Enter**, or the **New card** button on the toolbar |
| Add a card at the end | Click the dashed outline after the last card in the grid |
| Delete cards | **Delete**. On a Mac, **Command+Backspace** also works. |
| Undo or redo | **Ctrl+Z**, **Ctrl+Shift+Z** or **Ctrl+Y** |

Opening the card of a folder, or of a document with items under it, shows the cards inside it. Opening any other document's card shows the document in the editor.

A new card is a new document placed after the selected card, or at the end if nothing is selected. Type its title and press **Enter** to start the synopsis. When you rename an existing card, **Enter** finishes the rename. **Tab** moves from either title to the synopsis. Even if the new title no longer matches a filter, the card stays until you finish editing the synopsis.

You write on a wide card where it lies. Over a slip, or a card too small to read, a sheet opens with a field for the title and one for the synopsis, both in horizontal writing.

Switching to another app leaves the field open. If another program changes an open synopsis before you start typing, the new text appears in the field. If you've already made changes, [resolve the conflict](../saving/) when you save.

In the synopsis, **Enter** starts another line. Press **Ctrl+Enter** or click elsewhere to keep the synopsis, or **Esc** to cancel it. Back on the board, press **Enter** to start the next card.

Deleting cards shows a notice with an **Undo** button. Undo in Cards shares its history with the tree, as [The project tree](../project-tree/) describes.

Right-click a card for **Open card**, **Open in other pane**, **Rename card**, **Edit synopsis**, the label and status menus, and **Move card to trash**. In a manual collection, the menu also has **Remove from collection**.

### Arrange cards in a grid, in lanes or freely

Click the current arrangement on the toolbar to choose another, or use **Cards: Grid**, **Cards: Lanes** or **Cards: Freeform** in the command palette.

| Arrangement | What it does |
|---|---|
| **Grid** | Cards follow the tree order in rows. Drag a card to change its place in the manuscript. |
| **Lanes** | Cards sit in rows grouped by a field, such as label or status. |
| **Freeform** | Cards go wherever you drop them. The manuscript order stays as it is until you apply it. |

The same menu sets the **Aspect ratio** of wide cards (3:2, 4:3, 1:1 or 5:3) or the **Height** of slips (**Low**, **Normal**, **Tall** or **Tallest**), and the **Spacing** (**Compact**, **Normal** or **Wide**). Drag the **Width** slider to make cards wider or narrower. Size and spacing apply to every pane in the project. Each pane keeps its own arrangement.

When the window has no room for all of these tools, the rest move into the **…** menu.

In [Settings](../settings/), on the **Views** tab under **Cards**, **Card label colour** shows a label as a **Stripe** or a **Card tint**. **Row direction** runs the cards **As the book is bound**, from the right in a vertical book, or always **Left to right** or **Right to left**.

### Reorder cards in the grid

Drag a card between two others to move it there. Drop it on the middle of a folder's or document's card to put it inside that item. Drop it on empty space to move it to the end. You can also drag items from the tree onto the cards to move them into this folder at that spot.

### Group cards in lanes

1. Open the arrangement menu and choose **Lanes**.
2. Choose the field from the **By** button: **Label**, **Status**, **Keywords**, or a choice field of your own.
3. For keywords, choose which keywords get a lane from **Keyword lanes**.

Cards without a value go in the **Unassigned** lane. A card with several of the chosen keywords goes in the lane of the first one. Within a lane, cards run in manuscript order.

Drag a card to another lane to change its value. Moving it to **Unassigned** clears the value. Drag a card along its lane to change its place in the manuscript. A lane with many cards runs on over several rows. **Left** and **Right** move along a lane, and **Up** and **Down** move to the next row, in the same lane or the next one with cards.

### Lay out cards freely

**Freeform** opens with the whole board in view, just like **Fit**. Drag cards anywhere on the board without changing the manuscript. The positions are saved with the folder or collection. For a selection of several items, they last only while the view is open. A new card takes a free place, clear of the other cards and of the memos on the page.

| To | Do this |
|---|---|
| Pan | Hold **Space** and drag, even over a card. You can also scroll or drag with the middle button. **Shift** with the wheel pans sideways. |
| Zoom | Click **−** or **+** on either side of the percentage, or hold **Ctrl** and scroll |
| Reset the zoom to 100% | Click the percentage |
| See every card | Click **Fit**, the four corners beside **+** |
| Line up the cards | **Tidy**, or **Tidy cards** in the command palette |

**Tidy** snaps the cards to a grid and keeps them in the same reading order. Drag an item from the tree onto the board to move it into this folder. If it's already here, you move only its card, not its place in the manuscript. You can scroll while dragging; the card lands where you let go.

### Connect cards with arrows

Use arrows in **Freeform** to map relationships or put events in time order. Select a card and drag the round handle on its edge to another card. Or select the first card, **Ctrl+click** the second, then right-click either and choose **Connect cards**.

- Select a card and **Shift+click** another. If visible arrows connect them, you select the whole group, including branches, regardless of arrow direction. Otherwise you select the usual range in manuscript order.
- Click an arrow or its label to select it. Press **Enter** to edit the label, then **Enter** to save or **Esc** to cancel. Labels grow as you zoom in. Leave space between cards to see them.
- Right-click an arrow and choose **Reverse arrow** to change its direction. To show both directions, draw a second arrow back instead. Each can have its own label.
- Press **Delete** to remove the selected arrow without removing either card. **Ctrl+Z** undoes the change.

Arrows belong to the folder or collection, not to a temporary selection of items. They appear when both cards are on the board and don't create links in **Related**.

### Apply the card order to the manuscript

When the freeform layout tells the story in the order you want, make it the manuscript order.

1. Click **Apply order**, or choose **Apply card order to manuscript** from the command palette.
2. Check the new order in **Apply order to manuscript**. Cards are read in rows from top to bottom, and in each row in the **Row direction** from Settings. Each card shows its new place, and a card that moves also shows where it was.
3. Click **Apply** or press **Enter**. Press **Esc** to cancel.

**Apply** is unavailable when the cards are already in manuscript order. **Apply order** works on one folder or a manual collection with at least two cards. Undo it with **Ctrl+Z** in Cards or in the tree.

## Compare and edit fields in Outline

Outline shows the items inside a folder as rows, with their fields in columns. Use it to scan character counts and progress, and to change labels, statuses and targets for many items at once.

### Rows

Rows follow the tree. Click the arrow beside a row, or press **Right** and **Left**, to expand or collapse it. **Expand all** and **Collapse all** on the toolbar work on every row.

| To | Do this |
|---|---|
| Select a row | Click it, or use **Up** and **Down** |
| Add or remove a row | **Ctrl+click** it |
| Select a range | **Shift+click**, or **Shift+Up** and **Shift+Down** |
| Select every row | **Ctrl+A** |
| Open a row | **Enter**, or double-click it |
| Rename a row | **F2** |
| Edit a synopsis | Click it, or press **Shift+F2** |
| Delete rows | **Delete**. On a Mac, **Command+Backspace** also works. |
| Undo or redo | **Ctrl+Z**, **Ctrl+Shift+Z** or **Ctrl+Y** |

Opening the row of a folder, or of a document with items under it, shows its contents in Outline. Opening any other document's row shows the document in the editor. Drag rows to move them before, after or into other rows. You can also drag items from the tree onto the rows.

If you select several items in the tree and open Outline, you see those items and everything under them. A collection shows its members as a flat list.

### Columns

| Column | Shows |
|---|---|
| **Title** | The item's title. This column is always shown. |
| **Label**, **Status**, **Keywords** | The item's fields |
| **Chars** | The item's own character count. A folder row shows the total of what it contains. |
| **Total chars** | The item's count plus everything under it |
| **Target**, **Progress** | The character target and how far you are toward it |
| **Upper limit** | The most characters you want to write for an item with a target |
| **Export** | Whether export includes the document |
| **Created**, **Modified** | When the item was created and last changed |

Fields you add in project settings appear as columns too. At first, Outline shows **Title**, **Label**, **Status**, **Chars**, **Target** and **Progress**.

- Click **Columns** on the toolbar to choose which columns to show. The same menu has **Show synopsis**, which shows each synopsis under its title, and **Reset columns**.
- Drag a column's header to move the column. Drag the edge of a header to resize it, and double-click the edge to reset its width. Count, target and upper limit columns stay wide enough to show every digit, including the total.
- Click a header to sort by that column. Click again to reverse the order, and a third time to return to manuscript order.

While the rows are sorted, a line above the table names the column, and you can't reorder rows by dragging. Click **Restore manuscript order** there to go back.

Column choices apply to every pane in the project.

### Edit fields in place

- Click the single-line synopsis under a title to edit the full text, including line breaks and anything after the ellipsis. To start one, press **Shift+F2** or right-click the row and choose **Edit synopsis**. As in the inspector, changes save as you type. **Enter** adds a line. Press **Esc** or click elsewhere to close the editor.
- Click a **Label** or **Status** cell and choose a value, or **None**.
- Click a **Keywords** cell to open **Edit keywords**. Check the full title at the top to see which item you're editing. Click a keyword to add or remove it. Type a new keyword and press **Enter** to create it.
- Click a **Target** cell, type a number and press **Enter**. To set a maximum, turn on **Columns > Upper limit** and edit that cell. An empty limit or one below the target clears the limit.
- Click the **Export** box to include or exclude the document.
- Fields of your own take text, numbers, dates, check boxes or choices in the same way.

In a title, target, upper limit, or custom text or number field, **Up** and **Down** save changes and move to the next editable row in the same column. **Esc** cancels the current edit.

When you edit a selected row, the change applies to all selected rows. Press **Enter** to copy the current value to the selection even if you haven't changed it. Saving or leaving an unchanged field keeps each row's own value. If the field changes on any of those rows while you type, Ruqoku skips the whole edit. Check the new values before trying again. A synopsis changes only on its own row. An upper limit applies only to rows with a target.

Right-click a row for **Open row**, **Open in other pane**, **Expand** or **Collapse**, **Rename row**, **Edit synopsis**, the label and status menus, **Edit keywords**, **Clear target** and **Move row to trash**. In a manual collection, the menu also has **Remove from collection**.

### Totals

The last line of the table shows the number of items, how many are selected, the total characters, the total target and the overall progress. Number fields of your own show their sums. For targets, see [Targets and statistics](../targets/).

## Filter Cards or Outline

In Cards or Outline, click **Filter** on the toolbar or press **Ctrl+F** to narrow down the visible items. Type part of a title, synopsis, label, status, keyword or custom field value. Matching ignores case and character width, and searches hidden fields too (though not document prose).

Press **Enter** to return to the matches. The filter stays active if you switch between Cards and Outline for the same items in that pane. Press **Esc** in the field or close the filter bar to clear it; opening another folder or collection, leaving these views, or adding a card also clears it.

In Outline, parent rows stay visible whenever a nested row matches, even inside collapsed folders. Match counts and **Select all** cover only matching rows, while each folder's figures and the summary totals still include hidden items. Cards keep their Freeform positions. Clear the filter before dragging or reordering items.

## Open selections in another pane

In Cards and Outline, the **…** menu on the toolbar has **Open selection in other pane**. With it on, selecting a single card or row opens it in another pane, so you can plan in one pane and read in the next. **Open row** also goes to the other pane. **Open card** opens the card in place; use **Open in other pane** to keep the board visible. See [Panes](../panes/).
