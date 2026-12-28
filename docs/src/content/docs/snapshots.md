---
title: Snapshots and compare
description: Save versions of a document's text, compare them with the draft or with each other, and restore one.
---

A snapshot is a saved copy of one document's text at a moment. Take one before you rewrite a scene. Later you can compare it with the draft, see each change, and restore it if the old version was better.

## Take a snapshot

Press **Ctrl+Shift+S**, or choose **File > Take snapshot** or **Document > Take snapshot**. The notice says **Snapshot taken**.

What the snapshot covers depends on where you are working:

- With the tree focused, Ruqoku takes a snapshot of each selected document. The notice says how many.
- In Cards or Outline, it takes a snapshot of each selected card or row.
- Anywhere else, it takes a snapshot of the document in the active pane.

Folders have text of their own, so they can have snapshots too. Images, PDFs, web pages and top-level folders can't.

If a new paragraph contains only an automatic indent, the snapshot keeps the paragraph blank, just as Save does. Spaces you typed are preserved.

### Take a snapshot of every episode

Before a rewrite, right-click **Manuscript** or a folder inside it and choose **Snapshot all episodes**. Ruqoku takes a manual snapshot of each episode under it, including nested episodes, locked episodes and those left out of export. It skips the folders' own text. Use **Take snapshot** for that text.

The snapshots share a title with the folder name, date and time. Find that title in each episode's **Snapshots** tab to compare or restore the episodes one at a time. If Ruqoku can't read an episode, it reports the skipped count and keeps the snapshots of the others.

### Give a snapshot a title

A title helps you find the version later, for example *Before the new ending*.

1. Choose **File > Take snapshot with title** or **Document > Take snapshot with title**. The tree's right-click menu has the same command.
2. Type the title in **Snapshot title (optional)**.
3. Press **Enter**. Press **Esc** to cancel.

You can also take a snapshot from the **Snapshots** tab of the inspector. Type a title in the field at the top if you want one, and click **Take** at the end of the field or press **Enter**.

## Automatic snapshots

Ruqoku takes a snapshot by itself before an operation that changes a lot of text at once. An automatic snapshot is named after the reason, followed by the document's title.

| Name | Taken before |
|---|---|
| **Before restoring a snapshot** | Restoring a snapshot |
| **Before splitting** | Splitting a document, with **Ctrl+K** or **Ctrl+Shift+K** |
| **Before merging** | Merging documents, with **Ctrl+Shift+M** |
| **Before replacing** | **Replace all** in the find bar, or a replace in project |
| **Before formatting** | **Tidy Manuscript** or **Format paragraph indentation** changes a whole document |
| **Before resolving a conflict** | Choosing a version when another program changed the file. See [Saving and recovery](../saving/). |
| **Before using recovered text** | Using text recovered after Ruqoku stopped unexpectedly. See [Saving and recovery](../saving/). |
| **First edit of the day** | Your first change to a document each day, when the setting below is on |

**Settings > General** has two settings under **Snapshots**:

- **Take an automatic snapshot at the first edit of each day** is off at first.
- **Automatic snapshots kept per document** is 20 at first, and can be from 1 to 999. When a document has more automatic snapshots than this, the oldest automatic ones are deleted.

The snapshots you take yourself are never deleted by Ruqoku. They stay until you delete them.

## See a document's snapshots

Choose **Document > Snapshots** or **Project > Snapshots**. The inspector opens on the **Snapshots** tab for the current document. You can also open the inspector with **Ctrl+Shift+I** and click **Snapshots**.

The command also gives the newest snapshot the keyboard. Press **Enter** to show its buttons and **Tab** to move to them, or **Tab** on its own to go to the next snapshot. If the document has no snapshots yet, the caret is in the title field for a new one.

The list shows the newest snapshot first. Each row has:

- the snapshot's name: its title, **Snapshot** if it has none, or the reason for an automatic one
- when it was taken and its length in characters
- how much longer or shorter the text is now, such as **+120**, or **same as now**, updated as you type or undo
- **Manual** for one you took yourself, or **Automatic**

Click a snapshot to show its buttons: **Compare with the current text**, **Restore this snapshot** and **Delete**. Pointing at a row shows the same three as icons.

For images, PDFs, web pages, top-level folders and multiple selections, the inspector shows only **Details**.

## Compare versions

The compare view takes the place of the document in a pane. It uses the pane's writing mode and zoom.

### Compare a snapshot with the current text

Click **Compare with the current text** on the snapshot's row. The heading over the text names the snapshot, when it was taken and the **Current text**.

While the compare view is open, the comparison follows your edits. Edit the document in another pane, and the compare view updates when you pause.

### Compare two snapshots

1. Click the first snapshot.
2. **Ctrl**+click the second. The foot of the tab says **Two snapshots selected**.
3. Click **Compare the two**.

The snapshot taken earlier is the older version, whichever you clicked first. **Compare the two** appears when exactly two snapshots are selected.

### Read the comparison

The bar over the comparison holds the controls.

| Control | What it does |
|---|---|
| **Inline**, **Side by side** | Shows one text with both versions, or the two versions next to each other. |
| **+120 chars** | Characters added, less those removed. **Same length** when the two are equal. |
| **Previous change**, **Next change** | Moves to the previous or next change. The arrows point the way the text runs. |
| **Change 3 / 12** | Which change you are at, and how many there are. It says **No changes** when the texts are the same. |
| **Restore this version**, **Restore older**, **Restore newer** | Restores a version, as described below. |
| **Restore this change** | Takes just the highlighted passage from the snapshot, leaving other changes in the draft. |
| **Close** | Closes the compare view and shows the document again. |

In both presentations, added text has a green tint and a line under it, or on its right in vertical writing. Removed text has a red tint and is struck through. Each change has its number beside it. The change you are at is drawn stronger than the others.

- **Inline** shows a single text that holds what was removed and what was added.
- **Side by side** shows the older version and the newer version, and they scroll together. Above each one stands its name, with a line that says which of the two it is and how its changes are marked. In vertical writing the older version is at the right, in horizontal at the left. In a narrow pane, the two stand one above the other.

A change of a ruby reading or an emphasis mark counts as a change. The compared texts can't be edited. Ruqoku remembers the presentation you chose.

These keys work in the compare view:

| Key | Action |
|---|---|
| **F7** | **Next change** |
| **Shift+F7** | **Previous change** |
| **F6** | **Go to the other version**, side by side |

Stepping past the last change goes round to the first. The command palette also has **Toggle inline / side by side**.

If the versions can't be compared, the view gives the reason, with **Compare again** and **Back to the text**.

## Restore one change

Compare a snapshot with the current text. In either view, use **F7** or **Shift+F7** to reach the change you want. Choose **Restore this change** to put the snapshot's text, ruby and emphasis back at that spot. A run of added or removed paragraphs can count as one change. To keep the draft's wording, just move on.

The comparison stays open and highlights the nearest remaining change. To undo a restore, press **Ctrl+Z** in the document, not the tree. Each change takes one undo step, without a separate **Before restoring a snapshot** copy.

You can't restore a single change between two snapshots, while the comparison is updating, or if the draft is locked, read-only or has an unresolved save conflict.

## Restore a snapshot

Restore a snapshot in either of these ways:

- Click **Restore this snapshot** on its row in the **Snapshots** tab.
- In the compare view, click **Restore this version**. When you compare two snapshots, choose **Restore older** or **Restore newer**.

Before the text is replaced, Ruqoku takes an automatic snapshot of the current text, named **Before restoring a snapshot**. If the snapshot file is unreadable or isn’t valid UTF-8, Ruqoku leaves the draft alone. A [locked document](../project-tree/) can't be restored until you unlock it.

After a restore, the notice says **Snapshot restored**. The **Snapshots** tab shows the same message with **Undo restore**. Click it to put back the text you had. You can also move the keyboard to the tree and press **Ctrl+Z**.

Restoring from the compare view closes it and shows the restored document.

## Delete a snapshot

Click **Delete** on the snapshot's row. Ruqoku asks **Delete this snapshot permanently?**. Confirm with **Delete**. A deleted snapshot can't be brought back.

## What a snapshot does not cover

A snapshot keeps only the document's text, with its ruby and emphasis.

- It doesn't keep the title, the synopsis, the notes or the metadata.
- It doesn't keep the document's place in the tree. Restoring never moves items or brings back deleted ones.
- Snapshots are kept in the project folder, with their document. Emptying the Trash deletes the snapshots of the items in it.
- Snapshots are not a backup. If the project folder is lost, its snapshots are lost with it. See [Saving and recovery](../saving/) and [The project folder](../project-files/).
