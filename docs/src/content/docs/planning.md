---
title: Planning
description: Write synopses and notes in the inspector, tag items with labels, statuses, keywords and your own fields, and gather them in collections.
---

Planning in Ruqoku happens beside the story, not in it. The inspector holds a synopsis, notes and metadata for each item. Collections gather items from anywhere in the tree without moving them. None of this goes into the text you export.

## Open the inspector

Press **Ctrl+Shift+I**, or choose **View > Show or hide the inspector**. The **Details** button on the toolbar does the same. The inspector opens at the side of the window away from the spine: at the left in vertical writing, at the right in horizontal. Press the same key again to hide it.

The inspector follows the selection in the tree, collections, Cards or Outline, or the document in the active pane. **Details** brings the synopsis, memos and metadata together, and for a name page its reading and aliases under **Names**, as [Names](../names/) describes. Documents and folders with text also have a **Comments** tab, which lists their [notes](../writing/), a [Snapshots](../snapshots/) tab, and a **Related** tab, which lists where a name page's names appear, or the name pages a document names, and the links leaving and arriving, as [Names](../names/) describes. The **Related** tab of the **Manuscript** and the other top-level folders lists the project's foreshadowing.

## Write a synopsis and notes

In **Details**, write a short summary under **Synopsis**. This also appears on the item's card in Cards. For an image, the picture appears above the synopsis. Top-level folders such as **Manuscript** show only the synopsis and memos. When you edit metadata for several items at once, top-level folders are skipped.

Click the dashed **Add memo** box below the last memo to start another one. Click a memo's text to edit it. The synopsis and memos save as you type and stay out of the manuscript and exports. [Project search](../search/) calls the memos **Notes**.

- Drop image files on a memo, or on **Add memo** for a new one. You can also choose **Add images…** from the menu of a memo (**Memo actions**). Ruqoku copies the pictures into the project. Click a picture to see it large. Drag to pan and turn the wheel to zoom, even while dragging. At 100%, each image pixel takes up one screen pixel. While the picture is enlarged, typing won't change the memo. It closes when you press **Esc** or go back to the text. **Remove image**, the button on the picture, detaches it.
- To remove a memo, open its menu and choose **Delete**. The notice **Memo deleted** has **Undo**, which puts the memo back where it was. If it can't be put back, a notice says so and offers **Undo** again.

### Keep a memo beside the text

A memo can leave the inspector and lie on the page as a slip of paper, or be tucked into the band until you need it. It still belongs to its item.

- **Put it on the page.** Drag the memo from **Details** onto the page, or choose **Put on the page** from its menu. The slip stays there when you hide the inspector or open another document. Write in it as you would in **Details**. In vertical writing its text runs in columns too. **Home** and **End** go to the top and bottom of the current column. **Shift+click** moves the active end of the selection. Double-click and drag to select whole words, or triple-click and drag for paragraphs.
- **Move and resize it.** Drag the strip at the top of the slip to move it. Drag its bottom corner to change its size, and double-click that corner to go back to the automatic size. Slips follow the text grid even with narrow line spacing. They don't overlap one another. When the caret's line runs under a slip, the slip turns to glass so you can read through it.
- **See whose it is.** The strip names the item the memo belongs to. Click the name to show that item in **Details**.
- **Tuck it into the band.** Drag the slip onto the band, or choose **Tuck into the band**. Its end shows above the edge of the band. Point at it to read the memo, and click it to take it out again.
- **Bring it back.** Choose **Back to Details** on the strip or in the menu. While a memo is out, **Details** says whether it is on the page or in the band, with **Bring back** beside it.

From the keyboard, **Tab** to the strip of a slip. The arrow keys move the slip, **Shift** with the arrow keys resizes it, **Enter** starts writing in it, and **Esc** returns to your text.

When the page has no room left for every slip, Ruqoku tucks the rest into the band and says how many.

While you [follow foreshadowing](../writing/), slips move aside from the passages you are shown. They go back to their places when you are done. The memos of an item in the **Trash** lie on the page only while you look at that item.

## Set a label, status and keywords

The status stands beside the title in **Details**. Click it to change it. All the fields are under **Metadata**, after the memos.

| Field | What it does |
|---|---|
| **Label** | A coloured tag. Choose one from the list, or **None**. |
| **Status** | A stage of work, such as **First draft**. Choose one, or **None**. |
| **Keywords** | Any number of tags. Click **Add** to choose or type one. |
| Custom fields | The fields you define for the project, described below. |
| **Include in export** | Whether the item's text goes into exports. See [Copying and exporting](../export/). |
| **Target** and **Upper limit** | A character goal for one document. See [Targets and statistics](../targets/). |
| **Created**, **Modified** | When the item was created and last changed. |
| **Characters**, **With contents** | The item's own count, and for a folder the count with everything inside it. |

A new project has six labels and four statuses. The labels are **Red**, **Orange**, **Yellow**, **Green**, **Blue** and **Purple**. The statuses are **To do**, **First draft**, **Revising** and **Done**. You can rename and change all of them in project settings.

A small round mark shows how far along the list a status is: a dashed ring for the first, a ring that fills with each stage, and a ring with a tick for the last. The tree, the cards and the outline show the same mark.

You can also set a label or a status from the tree. Right-click an item and open the **Label** or **Status** submenu.

### Add and remove keywords

1. Click **Add** beside **Keywords**. A list of the project's keywords opens.
2. Click a keyword to add it to the item. Click it again to take it off. Type to narrow the list.
3. To make a new keyword, type it and press **Enter**. It gets its own colour. If a keyword already exists with different capitalization, Enter adds the existing keyword instead.

Each keyword on the item shows as a chip. Click the **×** on a chip to remove the keyword from the item.

### Change several items at once

Select several items in the tree, a collection, Cards or Outline. The **Details** tab then changes all of them together. Where the items have different values, the field says **Mixed**. Choosing a value gives it to every selected item. A keyword chip appears only for keywords that every selected item has.

If a target, name reading, alias or custom field changes elsewhere while you type, Ruqoku keeps the newer value. Check the field again before re-entering your change.

## Fill in custom fields

Custom fields appear on the **Details** tab under the keywords. How you fill one in depends on its type.

| Type | How to fill it in |
|---|---|
| **Text** | Type, then press **Enter** or leave the field. Clear the field to remove the value. |
| **Number** | Type a number, then press **Enter** or leave the field. Full-width digits, a sign, a decimal point and grouping commas are accepted. Anything else is put back to the previous value. |
| **Date** | Type a date as `YYYY-MM-DD`, or click the calendar button (**Pick a date**). The calendar has **Previous month**, **Next month**, **Today** and **Clear**. |
| **Checkbox** | Click to check or uncheck. |
| **Choice** | Choose one of the field's options, or **None**. |

## Edit the labels, statuses and keywords

Choose **Project > Project settings**. Settings opens at **Project**. The label, status and keyword lists come after the other project settings.

- **Field name** renames the label or status field for this project. For example, rename **Label** to *Point of view*. The new name is used in the inspector, the tree's menu and collections. Clear it to go back to the default name.
- **Add label** and **Add status** add a value called **New label** or **New status**, with its name selected so you can type over it.
- Click a label's or keyword's colour swatch to change its colour. Statuses have no colour.
- Use **Move up** and **Move down** to reorder labels and statuses. The order of the statuses is the order of the stages.
- Click **Delete** to remove a value. If no item uses it, it goes at once. If items use it, Ruqoku asks first and says how many items will lose it. Deleting cannot be undone.

Keywords are added from the inspector, not here. The keyword list shows how many items have each keyword.

### Merge two keywords

1. Find the keyword you want to get rid of.
2. Click **Merge into…** and choose the keyword to keep.
3. Confirm with **Merge**.

Every item with the first keyword gets the second one instead, and the first keyword is deleted. Merging cannot be undone. Renaming a keyword to the name of another keyword offers the same merge.

## Define custom fields

Custom fields are your own metadata, such as a scene's date in the story or its location. They are under **Custom fields**, at the end of **Settings > Project**.

1. Click **Add custom field** and choose a type: **Text**, **Number**, **Date**, **Checkbox** or **Choice**.
2. A field called **New field** appears. Type its name in **Field name**.
3. For a **Choice** field, click **Add option** for each option and name it in **Option name**.

The type shows beside the field's name. You choose the type when you add the field and can't change it later.

- Use **Move up** and **Move down** to change the order of the fields in the inspector.
- Click **Delete** to remove a field. If items have a value for it, Ruqoku says how many and asks first. Their values are deleted with the field, and this cannot be undone.
- A choice option can have a colour. Click **Set colour** to give it one, and **Clear colour** to remove it. Options also have **Move up**, **Move down** and **Delete**.

## Gather items in collections

A collection lists items from anywhere in the tree without moving them. Removing an item from a collection never deletes it.

Choose **View > Show collections**, or click **Collections** on the spine. The list under the cover has two collections that are always there:

- **Recently edited** lists the 30 documents you changed most recently, newest first.
- **Search results** lists the items found by the last project search.

Your own collections follow. A manual collection holds exactly the items you put in it. A rule-based collection holds every item that meets its rules and updates as your project changes. The sample project and a new **Web novel** project start with a rule-based collection called **Unfinished**. It holds every item in the Manuscript whose status is not **Done**.

### Cover and characters

The cover stands at the top of the panel, beside the title, the author and the length of the manuscript. Click it to choose a picture, or drop an image file on it. Ruqoku copies the picture into the project. Click it again to replace it, or right-click and choose **Remove cover**. This does not remove the picture from any memos. Without a picture, the cover shows the title.

Any project can show character portraits below its collections. In a **Blank** project, make a folder under **Research**, right-click it in the tree and choose **Show character portraits**. You can also use **Research** itself: right-click its tab on the spine. In a **Web novel** project this is already on for **Characters**.

Make a document for each character and attach a picture to its memos. The strip shows the first picture for each document, or the first letter of its title while it has none. Click a portrait to open the document, use the arrows to see more characters, or click the folder name to go to it in the tree.

You can turn portraits on for several folders outside **Manuscript** and **Trash**. If one is inside another, each document appears only in its nearest strip. Choose **Show character portraits** again to hide a strip without removing any pictures.

### Work with the items in a collection

Click a collection to list its items below the collections, under its name.

- Click an item to open it. Double-click to open it and move the keyboard to it. **Alt**+click opens it in the next pane.
- **Ctrl**+click adds an item to the selection, and **Shift**+click selects a range. **Up** and **Down** move through the list, and **Enter** opens the item.
- The buttons beside the collection's name open the whole collection in a view: **Open as continuous view**, **Open in cards view** and **Open in outline view**. See [Views](../views/).
- Right-click an item for **Open item**, **Open in other pane** or **Reveal in Tree**. The last command selects the item in the tree without opening it.

### Create a manual collection

1. Click **+** (**New collection**) beside the **Collections** heading and choose **New manual collection**.
2. Type a name. Click a colour if you want one, or the first swatch for none.
3. Click **Save**, or press **Enter**.

To put items in a manual collection, do any of these:

- Drag items from the tree onto the collection in the list.
- Right-click items in the tree and choose **Add to collection**, then the collection.
- Right-click items in the tree and choose **Add to collection > New manual collection…**. This creates a collection called **New collection** that holds them.

An item can be in a collection once. Top-level folders and items in the Trash can't be added.

Drag items within the list to change their order. To take items out, select them and press **Delete** or **Backspace**, or right-click and choose **Remove from collection**. To undo adding or removing items, move the keyboard to the tree and press **Ctrl+Z**.

### Create a rule-based collection

1. Click **+** (**New collection**) and choose **New rule-based collection**.
2. Type a name and choose a colour if you want one.
3. Choose **Match all** to list items that meet every rule, or **Match any** for items that meet at least one.
4. Set the first rule. Choose a field, then a condition, then a value if the condition needs one.
5. Click **Add rule** for each further rule. Click **Remove rule** (**×**) to delete one.
6. Click **Save**.

Ruqoku says **Complete every rule before saving** if a rule has no value, and **Enter a valid number** if a number is wrong. Rules look at every item outside the Trash, except the top-level folders, and list matches in tree order.

### Rule conditions

| Field | Conditions | Value |
|---|---|---|
| **Title**, **Text**, **Synopsis**, **Notes** | **contains**, **does not contain**, **matches regex** | Text |
| **Label** | **is**, **is not**, **is empty** | A label |
| **Status** | **is**, **is not**, **is empty** | A status |
| **Keywords** | **includes**, **does not include**, **is empty** | A keyword |
| **Names in text** | **includes** | A [name page](../names/) |
| **Kind** | **is**, **is not** | **Document**, **Folder**, **Image**, **PDF** or **Web page** |
| **Characters** | **greater than**, **less than** | A number |
| **Target** | **is set**, **is met**, **is not met** | None |
| **Created**, **Modified** | **before**, **after**, **within last** | A date, or a number of **days** |
| **Location** | **is inside**, **is not inside** | A folder |
| **Include in export** | **is on**, **is off** | None |
| A **Text** custom field | **contains**, **does not contain**, **equals**, **is empty** | Text |
| A **Number** custom field | **equals**, **greater than**, **less than**, **is empty** | A number |
| A **Date** custom field | **before**, **after**, **equals**, **is empty** | A date |
| A **Checkbox** custom field | **is checked**, **is not checked** | None |
| A **Choice** custom field | **is**, **is not**, **is empty** | An option |

The fields **Label** and **Status** carry the names you gave them in project settings. Custom fields are listed after the built-in fields.

- **contains** ignores the case of Latin letters and matches full-width and half-width forms, as find does by default. **matches regex** takes a regular expression, as in [Find and search](../search/).
- **Characters** is the item's own count, the one the **Details** tab shows as **Characters**.
- **Target** with **is met** means the document's count has reached its target.
- **before** and **after** compare calendar days and leave out the day itself. **within last** looks back that many 24-hour days from now. Items leave the list and the selection as soon as they fall outside that window.
- **Location** with **is inside** covers everything under the folder at any depth, but not the folder itself.
- **Names in text** lists every document whose text names the page, by its title or an alias, such as each scene a character appears in. A page's own text doesn't count. The rule follows the page when you rename it, and lists nothing while the page is in the Trash or no longer a name page. See [Names](../names/).

You can also save a project search as a collection. See [Find and search](../search/).

### Edit or delete a collection

To change a collection's name, colour or rules, select it and click **Edit collection**, the last button beside its name, or right-click it and choose **Edit collection**. Click **Save** when you are done, or **Cancel**.

To delete a collection, right-click it, choose **Delete collection**, then confirm with **Delete**. A deleted collection can't be brought back. The items in it stay where they are in the tree.
