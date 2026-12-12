---
title: "6. Structure and planning views"
---

A **container** is any item with children. Each of the three views below shows a container (or a multi-selection, or a collection) and is chosen with the view switch in the pane header or `Mod+1` (Editor / Continuous), `Mod+2` (Cards), `Mod+3` (Outline). The view last used for a container is remembered.

## 6.1 Continuous view

*Requirements prefixed `CV`. Milestone M2.*

The Continuous view stitches the text of several documents into one scrolling, editable text, in tree order. It lets the writer read and revise a chapter — or the whole manuscript — as a whole while it stays stored as separate documents.

```
+--------------------------------------------------------------+
|  <  >  Manuscript / Chapter 1                 [E][C][O]  横  |
|--------------------------------------------------------------|
|                                                              |
|  -- Scene 1 ------------------------------------------------ |
|  　雨が降っていた。                                            |
|  「傘、忘れたの？」                                             |
|                                                              |
|  -- Scene 2 ------------------------------------------------ |
|  　駅までの道は、いつもより長く感じられた。                       |
|                                                              |
|--------------------------------------------------------------|
|  6,412 chars   3 documents   in: Scene 2                     |
+--------------------------------------------------------------+
```

- **CV-1** The view shows the text-bearing members of the subject in the order defined in §3.4: tree order for an item or a selection, with a container's own text before its children's, and collection order for a manual collection. Items of other kinds and empty containers with no text are skipped.
- **CV-2** Between documents a **boundary** is drawn: a hairline with the document's title, in the secondary ink colour, a line's space clear of the text before it and of the title after it. Boundaries are not text; the caret cannot enter them. Settings: show titles (default on), boundary style (line, extra space only). In vertical writing the boundary is a vertical hairline between two lines with the title set vertically.
- **CV-3** Editing works exactly as in the Editor view, and every edit is applied to the document that owns the edited text. Typing assists, ruby and emphasis commands, find and replace, and undo all work.
- **CV-4** Document boundaries are preserved by all edits. `Backspace` at the start of a document and `Delete` at its end do nothing. Deleting or replacing a selection that crosses boundaries removes the selected part of each document but never joins documents; replacement text goes into the first one. Joining is done only by the Merge command (ED-45).
- **CV-5** A selection may cross boundaries for copying and counting. Copied text joins the documents with one blank line.
- **CV-6** A document with no text shows one empty paragraph so the caret can be placed there.
- **CV-7** Undo in Continuous view undoes the step with the highest sequence number (ED-53) among the documents shown, using each document's own history. An edit made to one of those documents in another pane is therefore undone in its proper turn. When the step belongs to a group and every member of the group is still the latest step of its document, the whole group is undone together; otherwise only that one step is. Redo mirrors this.
- **CV-8** The tree highlights the document containing the caret, and the inspector follows it. Clicking a boundary title selects that document in the tree; double-clicking it opens the document alone.
- **CV-9** Clicking a document in the tree while its container is open in Continuous view scrolls to that document instead of leaving the view (setting, default on).
- **CV-10** Split at caret works and inserts a new boundary. Reordering is done in the tree; the view updates in place and keeps the caret on the same text.
- **CV-11** The view is virtualised: only documents near the viewport are laid out. The whole manuscript (target: one million characters across two thousand documents) must open in Continuous view and scroll smoothly (§20.11).

## 6.2 Cards view

*Requirements prefixed `CD`. Milestone M3 (Grid). M4 (Lanes, Freeform).*

Every child of the subject is a **card**. Moving a card moves the manuscript section it represents.

```
+--------------------------------------------------------------------------+
|  <  >  Manuscript / Chapter 1          [E][C][O]   Grid v   Size --o--   |
|--------------------------------------------------------------------------|
|  +---------------------+  +---------------------+  +-------------------+ |
|  |# Scene 1          o |  |# Scene 2          o |  |# Scene 3        o | |
|  |---------------------|  |---------------------|  |-------------------| |
|  | Akira forgets his   |  | The long walk to    |  | (first lines of   | |
|  | umbrella. Mio       |  | the station. First  |  |  the text, greyed)| |
|  | offers hers.        |  | hint of the letter. |  |                   | |
|  |                     |  |                     |  |                   | |
|  | 1,204          Draft|  | 2,184 / 3,000  Draft|  | 310          To do| |
|  +---------------------+  +---------------------+  +-------------------+ |
|--------------------------------------------------------------------------|
|  3 cards   3,698 chars                                                   |
+--------------------------------------------------------------------------+
```

**Card anatomy.** Kind icon and title; the synopsis; a footer with character count (and target when set) and status. The label colours a stripe on the card's leading edge, or tints the whole card (setting). The label's name, after a dot of its colour, and up to five keywords are named in a muted line above the footer; the keywords' colours are shown in the inspector and in lanes, not on the card. An image item shows its picture instead of a synopsis. When the synopsis is empty, the first lines of the document's text are shown greyed as a stand-in; they are not stored as the synopsis.

- **CD-1** Card width (slider), aspect ratio (3:2, 4:3, 1:1, 5:3) and spacing are settings per project. Synopsis text is horizontal in v1.
- **CD-2** Selection: click, `Mod`-click, `Shift`-click, rubber-band drag on empty space, arrow keys. The inspector follows the selection.
- **CD-3** Editing: double click (or `F2`) on a title or synopsis edits it in place. `Enter` on a selected card creates a new card after it. `Delete` moves selected cards to the trash.
- **CD-4** Opening: double-clicking a card's icon, or `Mod+Enter`, opens the item — a container opens as cards of its children, a document opens in the Editor. The breadcrumb in the pane header leads back up.
- **CD-5** Dropping a card onto another card moves it inside that item (making it a container). Cards can be dragged to the tree and tree items can be dragged onto the board.

**Arrangements**

| Arrangement | Layout | Dragging a card |
|---|---|---|
| **Grid** | Cards flow in manuscript order and wrap to the pane width (rows in horizontal reading order; setting to flow right to left for writers who think in vertical order) | Reorders the manuscript |
| **Lanes** | One horizontal lane per value of a chosen field — label, status, a keyword set, or a single-choice custom field. Each lane has the value's colour. Cards are placed in manuscript order along the lanes, each at its own position in sequence, so the lanes read as parallel threads through the story | Along the sequence: reorders the manuscript. To another lane: changes the field's value |
| **Freeform** | Cards sit wherever they are put on an unbounded canvas that pans and zooms | Moves the card only; manuscript order is untouched |

- **CD-6** In Lanes, a card with no value for the field sits in an "Unassigned" lane. With keywords as the field, the user picks which keywords get lanes, and a card with several of them appears in the lane of the first.
- **CD-7** In Freeform, positions are stored per item per container. New cards appear at the next free spot near the last selected card. **"Apply order to manuscript"** reorders the items by position (reading order: top to bottom rows, each left to right, or right to left by setting) after showing a preview. **"Tidy"** snaps cards to a grid without changing their relative arrangement.
- **CD-8** Reordering by drag in Grid and Lanes is undoable from the tree's undo stack.
- **CD-9** When the subject is a collection, the cards are its members: dragging reorders a manual collection and is disabled for a rule-based one. When the subject is a multi-selection, the cards are the selected items in tree order and dragging to reorder is disabled, because the cards may come from different parents; creating a card (CD-3) is disabled too, because a new item would not be among the selected ones. Lanes and Freeform still work. In Grid, cards from more than one parent fall into runs, one per stretch of cards that share a parent, each under a heading with the parent's title, the number of its cards and their characters, so a selection across chapters keeps the chapters' shape; arrow keys move between runs as between rows.

## 6.3 Outline view

*Requirements prefixed `OL`. Milestone M3.*

The Outline shows the subject's descendants as an expandable tree table.

```
+------------------------------------------------------------------------------------+
|  <  >  Manuscript                         [E][C][O]              Columns v         |
|------------------------------------------------------------------------------------|
|  Title and synopsis               | Label     | Status | Chars  | Target | Progress|
|-----------------------------------+-----------+--------+--------+--------+---------|
|  v Chapter 1                      |           | Draft  |  3,698 |        |         |
|      Scene 1                      | * Akira   | Draft  |  1,204 |        |         |
|        Akira forgets his umbrella |           |        |        |        |         |
|      Scene 2                      | * Mio     | Draft  |  2,184 |  3,000 | ###-  73|
|      Scene 3                      | * Akira   | To do  |    310 |  2,500 | #---  12|
|  > Chapter 2                      |           | To do  |      0 |        |         |
|-----------------------------------+-----------+--------+--------+--------+---------|
|  6 items                                               |  3,698 |  5,500 |         |
+------------------------------------------------------------------------------------+
```

**Columns**

| Column | Content | Editable in place |
|---|---|---|
| Title | Icon and title, with the synopsis beneath it (option) | Yes |
| Label | Colour dot and name | Yes (menu) |
| Status | Name | Yes (menu) |
| Keywords | Chips | Yes (popover) |
| Characters | The item's own count | No |
| Total characters | The item plus all descendants | No |
| Target | The document target | Yes |
| Progress | Bar and percentage against the target | No |
| Include in export | Checkbox | Yes |
| Created, Modified | Date and time | No |
| *Each custom field* | By field type (§7.4) | Yes |

- **OL-1** Columns can be shown, hidden, reordered by dragging headers and resized. The configuration is remembered per project.
- **OL-2** Rows can be expanded and collapsed; "Expand all" and "Collapse all" are provided.
- **OL-3** Dragging rows reorders and reparents items, as in the tree.
- **OL-4** Clicking a column header sorts the view by that column; a second click reverses; a third restores manuscript order. Sorting changes the view only, never the manuscript. While sorted, drag reordering is disabled and a banner says so.
- **OL-5** Selecting several rows and editing a cell applies the value to all selected rows.
- **OL-6** A footer row totals the numeric columns, counting every item in the subject exactly once, whether its row is expanded, collapsed or scrolled out of view. For the two character columns the footer shows the same figure — the sum of each item's own characters — because adding up the "Total characters" cells would count a child once for itself and again inside each ancestor.
- **OL-7** `Enter` on a row opens it in the pane (or in the other pane when PN-8 is on); `F2` edits the title.
- **OL-8** The table is virtualised and must stay responsive with two thousand rows.
