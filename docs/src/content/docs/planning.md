---
title: Planning
description: Write synopses and notes in the inspector, tag items with labels, statuses, keywords and your own fields, and gather them in collections.
---

Planning in Ruqoku happens beside the story, not in it. The inspector holds a synopsis, notes and metadata for each item. Collections gather items from anywhere in the tree without moving them. None of this goes into the text you export.

## Open the inspector

Press **Ctrl+Shift+I**, or choose **View > Show or hide the inspector**. The inspector opens at the right of the window. Press the same key again to hide it.

The inspector follows the selection in the tree, collections, Cards or Outline, or the document in the active pane. **Details** brings the synopsis, memos and metadata together, and for a name page its reading and aliases under **Names**, as [Names](../names/) describes. Documents and folders with text also have a **Comments** tab, which lists their [notes](../writing/), a [Snapshots](../snapshots/) tab, and a **Related** tab, which lists where a name page's names appear, or the name pages a document names, and the links leaving and arriving, as [Names](../names/) describes. The **Related** tab of the **Manuscript** and the other top-level folders lists the project's foreshadowing. When the inspector is narrow, the tabs you aren't on show only their icons. Rest the pointer on one to see its name.

## Write a synopsis and notes

In **Details**, write a short summary under **Synopsis**. This also appears on the item's card in Cards. For an image, the picture appears above the synopsis. Top-level folders such as **Manuscript** show only the synopsis and memos. When you edit metadata for several items at once, top-level folders are skipped.

Click the dotted **Add memo** box below the last memo to start another one. Click a memo's text to edit it. The synopsis and memos save as you type and stay out of the manuscript and exports. [Project search](../search/) calls the memos **Notes**.

- Drag the page icon at the left of a memo onto the editor, or open its menu and choose **Float over editor**. Drag the top edge to move the whole sheet, including its pictures. It stays editable when you hide the inspector or switch documents. **Return to inspector** puts it back on its original item.
- Drop image files on a memo or choose **Add images** from its menu. Ruqoku copies the pictures into the project. Use the **×** on a picture to detach it.
- To remove a memo, open its menu and choose **Delete**.

## Set a label, status and keywords

Choose the label and status just under the title in **Details**. The other fields follow the memos.

| Field | What it does |
|---|---|
| **Label** | A coloured tag. Choose one from the list, or **None**. |
| **Status** | A stage of work, such as **First draft**. Choose one, or **None**. |
| **Keywords** | Any number of tags. Type a keyword and press **Enter**. |
| Custom fields | The fields you define for the project, described below. |
| **Include in export** | Whether the item's text goes into exports. See [Copying and exporting](../export/). |
| **Target** and **Upper limit** | A character goal for one document. See [Targets and statistics](../targets/). |
| **Created**, **Modified** | When the item was created and last changed. |
| **Characters**, **With contents** | The item's own count, and for a folder the count with everything inside it. |

A new project has six labels and four statuses. The labels are **Red**, **Orange**, **Yellow**, **Green**, **Blue** and **Purple**. The statuses are **To do**, **First draft**, **Revising** and **Done**. You can rename and change all of them in project settings.

The status shows its place in the list of statuses beside its name. The cards and the outline show the same figure, so a status reads as a stage.

You can also set a label or a status from the tree. Right-click an item and open the **Label** or **Status** submenu.

### Add and remove keywords

1. Click the **Keywords** field and type a keyword.
2. While you type, keywords already in the project that contain your text appear under the field. Click one to add it.
3. Press **Enter** to add what you typed. A keyword the project doesn't have yet is created with its own colour.

Each keyword on the item shows as a chip. Click the **×** on a chip to remove the keyword from the item.

### Change several items at once

Select several items in the tree, a collection, Cards or Outline. The **Details** tab then changes all of them together. Where the items have different values, the field says **Mixed**. Choosing a value gives it to every selected item. A keyword chip appears only for keywords that every selected item has.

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

Choose **View > Show collections**, or click **Collections** at the top of the sidebar, beside **Tree** and **Search**. The list at the top has two collections that are always there:

- **Recently edited** lists the 30 documents you changed most recently, newest first.
- **Search results** lists the items found by the last project search.

Your own collections follow. A manual collection holds exactly the items you put in it. A rule-based collection holds every item that meets its rules and updates as your project changes. The sample project and a new **Web novel** project start with a rule-based collection called **Unfinished**. It holds every item in the Manuscript whose status is not **Done**.

### Cover and characters

Click the cover beside the project title to choose a picture, or drop an image file on it. Ruqoku copies the picture into the project. Click it again to replace it, or right-click and choose **Remove cover**. This does not remove the picture from any memos.

Any project can show character portraits below its collections. In a **Blank** project, make a folder under **Research**, right-click it in the tree and choose **Show character portraits**. You can also use **Research** itself. In a **Web novel** project this is already on for **Characters**.

Make a document for each character and attach a picture to its memos. The strip shows the first picture for each document. Click a portrait to open the document, use the arrows to see more characters, or click the folder name to jump to it in the tree.

You can turn portraits on for several folders outside **Manuscript** and **Trash**. If one is inside another, each document appears only in its nearest strip. Choose **Show character portraits** again to hide a strip without removing any pictures.

### Work with the items in a collection

Click a collection to list its items under it.

- Click an item to open it. Double-click to open it and move the keyboard to it. **Alt**+click opens it in the next pane.
- **Ctrl**+click adds an item to the selection, and **Shift**+click selects a range. **Up** and **Down** move through the list, and **Enter** opens the item.
- The buttons below the list open the whole collection in a view: **Open as continuous view**, **Open in cards view** and **Open in outline view**. See [Views](../views/).
- Right-click an item for **Open item**, **Open in other pane** or **Reveal in Tree**. The last command selects the item in the tree without opening it.

### Create a manual collection

1. Click **+** (**New collection**) at the top of the collections panel and choose **New manual collection**.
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
- **before** and **after** compare calendar days and leave out the day itself. **within last** looks back that many 24-hour days from now.
- **Location** with **is inside** covers everything under the folder at any depth, but not the folder itself.
- **Names in text** lists every document whose text names the page, by its title or an alias, such as each scene a character appears in. A page's own text doesn't count. The rule follows the page when you rename it, and lists nothing while the page is in the Trash or no longer a name page. See [Names](../names/).

You can also save a project search as a collection. See [Find and search](../search/).

### Edit or delete a collection

To change a collection's name, colour or rules, select it and click **Edit collection** (the gear below its items), or right-click it and choose **Edit collection**. Click **Save** when you are done, or **Cancel**.

To delete a collection, right-click it, choose **Delete collection**, then confirm with **Delete**. A deleted collection can't be brought back. The items in it stay where they are in the tree.
