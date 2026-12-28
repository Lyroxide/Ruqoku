---
title: Saving and recovery
description: When Ruqoku saves your work, how to read the save state, and what to do when a save fails, a file changes outside Ruqoku, or Ruqoku stops unexpectedly.
---

Ruqoku saves every change into the project folder by itself. There is no unsaved state to look after. This page explains when saving happens and what to do when something gets in its way: a failed save, a project open somewhere else, a file changed by another program, a crash or a damaged item.

## When Ruqoku saves

- Text you type in a document, a synopsis or notes is saved 1 second after you stop typing. While you keep typing, it is saved at least every 10 seconds.
- Changes to the tree, titles, metadata, collections and project settings are saved at once.
- Waiting text is saved at once when you leave the document, close it in a pane, take a snapshot, copy for posting, export, close the project or quit.
- Closing the project or quitting also keeps a title, detail or note you are still typing, and waits for pictures you have just dropped on a memo.

Each file is replaced in one step. Ruqoku writes the new version to a temporary file beside the old one, then puts it in place. A crash or a power cut leaves either the old file or the new one, never a mix of both. An operation that changes several files, such as splitting, merging, importing or restoring a snapshot, is recorded before it starts. If it is cut short, Ruqoku finishes or undoes it the next time you open the project.

### Save now

Press **Ctrl+S** or choose **File > Save now**. Ruqoku confirms what you are still typing in a field or converting with the input method, writes everything that is waiting, and shows **Saved** in a notice. If something could not be saved, the notice gives the reason instead.

You never need **Ctrl+S**. Use it when you want to be sure, for example before you switch off the computer.

## Read the save state

The save state is on the band along the bottom of the window, at the end away from the spine: at the left in vertical writing, at the right in horizontal.

| Status | Meaning |
|---|---|
| **Saved** | Everything is on disk. |
| **Saving…** | Changes are waiting or being written. |
| **Not saved:** and a reason | A file could not be written. Ruqoku keeps trying. |
| **A file was changed outside Ruqoku** | Another program changed a file that you also changed. You choose which version to keep. |

## When a save fails

When a file can't be written, the band shows **Not saved:** followed by the reason, and a screen reader announces it. Your text stays in the window. Ruqoku tries again every 5 seconds, and the status goes back to **Saved** as soon as a write succeeds. After you fix the cause, press **Ctrl+S** to try again at once.

| Reason | What to do |
|---|---|
| A message from the system, such as a full disk or a permission error | Free some space on the disk, or give yourself permission to write to the project folder. |
| **its folder was removed** | The project folder or a document's folder was moved, renamed or deleted while the project was open, or its drive was disconnected. Put the folder back or reconnect the drive. |
| **the folder is a link, which is not followed** | A document's folder in the project is a symbolic link or a junction. Ruqoku never writes through one. Replace it with an ordinary folder. |
| **the write did not finish in time** | The disk was slow to answer, as a network drive can be. This reason appears only after **Ctrl+S** or when you close the project. Wait a moment and press **Ctrl+S** again. |
| **it could not be read in time** | A picture you dropped on a memo, or a document or memo that Ruqoku has to read first, did not arrive within 5 seconds of closing. Reconnect its drive, then choose **Retry**. |

### Keep a copy while saving fails

1. Click **Save a copy elsewhere…** next to the save state.
2. Choose a place outside the project, such as your Documents folder. Ruqoku suggests the document's title as the file name.
3. If more than one document failed, click **Save a copy elsewhere…** again. Each click offers the next document that has no copy yet.
4. Open each copy and check that it ends with your latest lines before you give up the unsaved changes.

A copy of a document holds its text in the notation that [The project folder](../project-files/) describes, with ruby and emphasis written out.

### Close or quit while saving fails

Ruqoku saves everything before it closes a project or quits. If a file still can't be written, it asks what to do. The message **Some changes could not be saved** lists each file and its reason.

- **Save a copy…** saves a copy, as above, and keeps the project open. When there is no text to copy, for example if only a rename or move failed, the band and the closing dialog offer **Retry** instead. The dialog also offers **Retry** for an unfinished read.
- **Close without saving** gives up the changes that could not be saved and closes.
- **Cancel** keeps the project open.

When you quit with several projects open, answer any save or backup prompt already open in its own window first. New prompts name the project and appear in the active window. Ruqoku waits for all decisions before closing any window. For example, if you choose **Close without saving** for Book 1 and then **Cancel** for Book 2, Book 1 still has its unsaved changes. Files and backups already written stay on disk.

## A project open somewhere else

A project has one main window. Its [separate panes](../panes/) share the same edits and saves. Opening the same project folder or its `project.toml` again brings that main window forward. While the project is open, Ruqoku keeps a lock file in it, `.ruqoku/lock`. It records the computer name, process ID, the process start time when available, an identifier unique to this run and the time of opening. Closing the project removes the lock.

| Message | What it means |
|---|---|
| **This project is already open in Ruqoku on…**, with a computer name, a process number and a time | Another Ruqoku on this computer has the project open. Switch to that window. |
| **This project appears to be open on another computer…**, with its name and a time | The lock comes from another computer, as happens with a project in a synced folder or on a shared drive. Close the project on the other computer and wait until the sync has finished, then open it here. |
| **The project could not be locked for editing. Try again in a moment.** | Another Ruqoku was opening the project at the same moment. Try again. |

When the lock comes from another computer, **Open anyway** takes the project over. Choose it only when you are sure that the project isn't open there, for example after that computer crashed. Editing in both places can overwrite the changes made on the other computer.

A lock left by a Ruqoku on this computer that is no longer running, after a crash for example, is cleared by itself when you open the project.

## Files changed by another program

A project is a folder of plain files, so other programs can change them: a text editor, a sync service or `git pull`. Ruqoku watches the project folder. It reads changes after the folder has been quiet for a second. In a Git repository it also waits for active locks. A lock left unchanged for a minute no longer blocks updates. On a network drive that doesn't report changes, Ruqoku looks every few seconds.

- A file that has no unsaved changes in Ruqoku is read again. An open document shows the new text, and the caret stays on text that both versions share. Undo in that document starts again from the new text. The tree, the project settings and the collections follow their files the same way.
- A file that also has unsaved changes in this window is not overwritten. The band shows **A file was changed outside Ruqoku** and three buttons. The same happens when you are converting text with the input method in that document.

### Choose which version to keep

- **Keep mine** saves the version in this window over the other one.
- **Use theirs** takes the version on disk and drops the one in this window.
- **Compare** opens **Changed outside Ruqoku:** and the item's title, with **Mine (this window)** and **Theirs (on disk)** side by side. Choose **Keep mine** or **Use theirs** there. **Close** or **Esc** leaves the choice for later.

If either version changes before you choose, Ruqoku updates the comparison instead of saving. Even after you choose **Keep mine**, Ruqoku checks the file just before replacing it. If another program has edited it again, compare the new text and choose again.

For a document's text, the version you give up is kept as an automatic snapshot named **Before resolving a conflict**. You can get it back from [Snapshots and compare](../snapshots/). For other files, including notes, synopses, comments, layouts and the project index, Ruqoku keeps the version you give up in `.ruqoku/originals/` unless it's empty. The copy ends in `.txt`, for example `comments.txt` for `comments.toml`.

While you edit a revision note in **Comments**, Ruqoku waits to reload outside changes to that document’s comments. **Esc** drops your draft and loads the outside version. Saving a changed note brings up a conflict for the whole `comments.toml` file. If the outside comments, saved layouts or project index can’t be read, **Use theirs** leaves the conflict open until you repair the file.

If another program changed `.ruqoku/data/layouts.json`, Ruqoku asks which version to keep when you save or delete a [named layout](../panes/). **Keep mine** and **Use theirs** apply to the whole set of saved layouts, not to the manuscript or the panes currently on screen.

If `project.toml` changed while you were splitting, merging or importing documents, **Use theirs** could discard unsaved text along with the tree changes. In that case Ruqoku leaves the conflict open. Copy the outside `project.toml` somewhere safe, then choose **Keep mine** to save the documents and the tree together.

If a conflict is still open when you close the project or quit, Ruqoku opens the comparison instead of closing.

## Recovery after a crash

When Ruqoku itself stops because of an error, it first writes any text that wasn't saved yet into the project's hidden `.ruqoku/recovery` folder. The next time you open the project, **Recovered text** shows each text that differs from its file, even if another program saved a newer version after the crash.

1. Compare the two versions, **On disk** and **Recovered**, side by side. A synopsis or notes are shown with their kind after the document's title.
2. Choose **Use recovered text** to keep the recovered version. For a document's text, the version on disk is kept as an automatic snapshot named **Before using recovered text**.
3. Or choose **Discard** to keep the file as it is and delete the recovered copy.

When you recover notes or a synopsis, the previous file is copied to `.ruqoku/originals`. If another crash leaves a second draft of the same text, the earlier draft goes there too.

A split, merge or restore can change several files at once. If another program edits a file after it’s too late to cancel the operation, Ruqoku keeps a copy of that edit in `.ruqoku/originals` before finishing. This also applies when Ruqoku resumes the operation after a crash.

If either version changes while you compare, check the updated text and choose again. If a file can’t be read, check its permissions and retry. After a change or a problem, **Decide later** keeps the recovery file for the next time you open the project. **Esc** doesn't close this dialog.

A power cut or forced quit gives Ruqoku no chance to write a recovery file. An operation that was cut short is finished or undone when you next open the project, and a notice says which: **An operation interrupted by a crash was completed** or **An operation interrupted by a crash was undone; nothing was lost**.

## Damaged items and the Recovered folder

When Ruqoku can open the project despite a problem, it lists what it repaired or skipped under **Some files needed attention when opening the project**. After changes in another program the notice starts with **Some files changed outside Ruqoku need attention**.

If the notice offers **Save repairs**, check the tree before saving the proposed changes. If a sync or a git checkout was only half done, let it finish and open the project again.

| Repair | What happened |
|---|---|
| **Unreadable item information; the item was kept in Recovered** | An item's `kind` in `project.toml` was missing or unrecognized. Look for its text in **Recovered**. |
| **An inaccessible file or folder was skipped** | Ruqoku keeps the item's information. Check the permissions and reopen the project. |
| **An item whose folder was missing was moved to Recovered** | The folder the item was in no longer exists. |
| **An item in a place it cannot be was moved to Recovered** | For example, a picture inside **Manuscript**. |
| **A loop in the tree was broken** | Items named each other as their parent. The newest one moved to **Recovered**. |
| **A missing top-level folder was recreated** | **Manuscript**, **Research** or **Trash** was missing and was made again, empty. |
| **A top-level folder found inside another item was moved back to the top level** | **Manuscript**, **Research** or **Trash** was placed inside another item. It is shown at the top level again. |
| **A linked folder was skipped** | Ruqoku does not follow symbolic links or junctions in the tree. |
| **A file or folder with an unsupported name was skipped** | Change the name to one that works across computers and open the project again. |
| **A document is not valid UTF-8 and opened read-only** | See [The project folder](../project-files/). |
| **A record of an interrupted operation could not be read and was set aside** | Ruqoku renamed the record without changing it and opened the project as it was. |

**Recovered** is a folder at the end of **Research**. To deal with damaged items:

1. Close the project and copy the whole project folder somewhere else. Saving repairs rewrites the files of the damaged items.
2. Open the project, look at the items in **Recovered**, and check the tree.
3. If the notice offers **Save repairs**, choose it. Ruqoku confirms with **The repairs were saved**.
4. Move the recovered items where they belong. Moving an item out of **Recovered** also saves its new place. Delete **Recovered** when it is empty.

## Backups

Snapshots and recovered text live inside the project. To keep a copy outside it, turn on automatic ZIP backups. Backups are off by default. Each computer has its own settings for each project.

1. Open the project. Go to **Settings > General > Backups for this project**.
2. Set **Automatic backups** to **On close** or **Daily**. Choose a folder outside the project. Use another drive to protect against drive failure.
3. Set **Backups to keep**. Ruqoku keeps the latest 7 by default.

- **On close** saves the project and makes a ZIP when you close it or quit. Opening or switching to another project's window doesn't trigger a backup. While Quit waits for another project, moving or resizing a window doesn't create another ZIP, but editing the project does.
- **Daily** makes one ZIP after the first successful save of project content each local day. Notes and project settings count. Moving the window doesn't. You can keep writing. If the project changes during the copy, Ruqoku tries again once the changes are saved. Reopening the project doesn't make another copy that day. Choose **On close** instead to include your last edit of the day.

Ruqoku checks the new ZIP before deleting older backups of this project in the same folder. Turning backups off or choosing a different folder leaves existing copies in place. If you move the project, set up backups again. Nothing runs while Ruqoku is closed.

If a backup fails, the saved project and earlier backups remain. **Daily** tries again on the next save or when you close the project. If a backup fails at close, reconnect the drive and choose **Retry**, choose **Close without backup**, or choose **Cancel** to keep working.

The ZIP is not encrypted. Keep the hidden `.ruqoku/data/` folder when extracting it: it includes your notes and other project material. It includes snapshots, Trash and pictures copied into the project. Copy linked pictures separately. See [The project folder](../project-files/) for details.

### Open a backup

1. Open the folder shown under **Backup folder**. Each project has its own folder starting with `Ruqoku-`.
2. Extract the dated ZIP into a new, empty folder. Don't extract over the original.
3. Choose **File > Open project** and select the folder containing `project.toml`. Check your latest writing before you use the copy.
