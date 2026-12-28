---
title: Planning
description: Inspector tabs, synopses, floating memo slips, labels, statuses, keywords, custom fields and collections.
---

Planning data stays beside the story and never enters exported text.

## Inspector (Ctrl+Shift+I)

Opens opposite the spine and tracks the selection in the tree, Collections, Cards, Outline or active pane.

- Documents and folders with text show **Details**, **Comments**, **Snapshots** and **Related**.
- Non-Trash top-level folders show **Details** (synopsis, memos and **New document defaults**) and **Related** (project foreshadowing).
- **Trash**, images, PDFs, web pages and multi-selections show only **Details** (Trash has no **New document defaults**).

## Synopses, memos and floating slips

In **Details**, **Synopsis** (also shown on Cards) and memos save as you type. Project search refers to memos as **Notes**.

- **Images on memos:** Drop image files onto a memo (or **Add memo**) or use **Memo actions > Add images…**; files are copied into the project. Click an image to zoom/pan (**Esc** closes).
- **Floating slips:** Drag a memo onto the page or choose **Put on the page** (also accessible from the tree row's paper-slip icon). Slips stay visible across documents and inspector toggles, write vertically in vertical mode, snap to the text grid without overlapping, and turn translucent when the caret's line passes underneath.
- **Slip controls:** Drag the top strip to move, drag the bottom corner to resize (double-click to reset), click the item name on the strip to inspect it, or drag onto the band / choose **Tuck into the band** (overflow slips tuck automatically; hover the tab on the band to read, click to reopen). From the keyboard, **Tab** to the strip: arrow keys move, **Shift+arrows** resize, **Enter** edits, **Esc** returns to text. Slips move aside during **Follow foreshadowing**; memos of trashed items show only while viewing that item.

## Labels, statuses, keywords and custom fields

New projects include 6 labels and 4 statuses (indicated across tree, Cards and Outline by a progressive ring icon). Click **Add** beside **Keywords** to assign or create tags (case-insensitive deduplication on **Enter**).

- **Multi-item editing:** Selecting multiple items shows **Mixed** where values differ and shows only shared keywords; non-root items update together (top-level folders are skipped).
- **Customise in `Project > Project settings`:** Rename the **Label** / **Status** field titles, edit/reorder/delete values, merge keywords (**Merge into…** or rename to an existing keyword; permanent), and define **Custom fields** (**Text**, **Number**, **Date**, **Checkbox**, **Choice** — type cannot change later; deleting a used value or field cannot be undone). **Number** accepts full-width digits, sign, decimal point and grouping commas; **Date** accepts `YYYY-MM-DD` or the calendar picker.

## Collections

Open via **View > Show collections** or the **Collections** tab on the spine. Removing an item from a collection never deletes it.

- **Built-in:** **Recently edited** (30 most recently modified documents) and **Search results** (last project search). **Web novel** projects start with a rule-based **Unfinished** collection; the sample story starts with **未完成** (its collection and statuses stay Japanese in either interface language).
- **Cover and character portraits:** Click or drop an image onto the cover at the top of the panel (copied into the project; right-click **Remove cover** to clear). To display a character portrait strip below collections, right-click any folder outside **原稿** and **ごみ箱** and toggle **Show character portraits** (already on for **登場人物** in Web novel). Each portrait shows the first image attached to that document's memos; nested portrait folders list each document only in its nearest strip.
- **Manual collections:** Add items by dragging onto the collection or via tree right-click **Add to collection** (top-level folders and Trash items cannot be added). Drag to reorder; **Delete** / **Backspace** removes from the collection (undo via tree **Ctrl+Z**).
- **Rule-based collections:** Choose **Match all** or **Match any** across all non-Trash, non-root items (listed in tree order).

### Rule conditions

| Field | Conditions | Notes |
|---|---|---|
| **Title**, **Text**, **Synopsis**, **Notes** | contains, does not contain, matches regex | `contains` ignores Latin case and full/half-width; regex matches [Search](../search/) |
| **Label**, **Status**, Choice custom field | is, is not, is empty | Uses custom field names if renamed |
| **Keywords** | includes, does not include, is empty | |
| **Names in text** | includes | Matches title or alias of a [name page](../names/) (excludes page's own text and trashed/unmarked pages) |
| **Kind** | is, is not | Document, Folder, Image, PDF, Web page |
| **Characters** | greater than, less than | Item's own character count |
| **Target** | is set, is met, is not met | |
| **Created**, **Modified** | before, after, within last | `before`/`after` exclude the day itself; `within last` is a rolling 24-hour window |
| **Location** | is inside, is not inside | Descendants at any depth, excluding the folder itself |
| **Include in export** | is on, is off | |
| Text / Number / Date / Checkbox custom fields | text/numeric/date/checked comparisons | |

Deleting a collection cannot be undone; its items stay in the tree.
