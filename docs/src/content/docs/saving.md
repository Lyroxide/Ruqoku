---
title: Saving and recovery
description: Auto-save timing, save failures, project locks, external edit conflicts, crash recovery, repairs and ZIP backups.
---

## Auto-save and Save now (Ctrl+S)

- Document prose, synopses and memos save **1 second** after typing pauses, and at least every **10 seconds** during continuous typing.
- Tree changes, titles, metadata, collections and project settings save immediately.
- Pending edits flush immediately when leaving a document, taking a snapshot, copying for posting, exporting, closing or quitting.
- Writes use atomic temporary-file replacement. Multi-file operations (split, merge, import, snapshot restore) are journaled so an interrupted operation finishes or rolls back on next open.
- **Ctrl+S** (**File > Save now**) commits active input fields/IME composition and flushes immediately.

## Save failures

If a write fails, the band shows **Not saved:** with the reason (announced to screen readers), keeps your text in memory, and retries every **5 seconds**. Press **Ctrl+S** to retry immediately after fixing the cause (disk full, permissions, moved/unmounted folder, symbolic link/junction in the tree, slow network drive timeout, or a dropped image/file not read within 5 seconds of close).

- Click **Save a copy elsewhere…** next to the save state to export each unsaved document outside the project in Ruqoku notation. Verify the exported file ends with your latest lines before choosing **Close without saving**.
- When quitting with multiple projects open, Ruqoku collects decisions for every prompt before closing any window; cancelling one prompt keeps all projects open.

## Project locks

Open projects hold `.ruqoku/lock` (recording host, PID, process start time, instance ID and open time).

- **Already open on this computer:** Switch to that window. Stale locks from a crashed process on this computer clear automatically on open.
- **Open on another computer (synced folder / shared drive):** Close the project there and let syncing finish before opening here. **Open anyway** overrides the lock — use it only if the other computer crashed, or concurrent edits can overwrite each other.

## External edits and conflicts

Ruqoku watches the project folder and reloads after **1 second** of quiet (waiting up to **60 seconds** for active Git locks; polling every **2 seconds** on network drives).

- Unmodified open documents reload automatically (keeping caret on shared text; resetting undo).
- If a file also has unsaved edits (or active IME composition), the band offers **Keep mine**, **Use theirs** and **Compare**. Before **Keep mine** writes, Ruqoku re-checks disk and updates the comparison if the file changed again.
- Discarded document prose becomes an automatic **Before resolving a conflict** snapshot; other discarded files (notes, synopses, comments, layouts, index) are copied to `.ruqoku/originals/` (with a `.txt` suffix) unless empty.
- Unreadable external `comments.toml`, `layouts.json` or `project.toml` keeps the conflict open until repaired. If `project.toml` changed during a split, merge or import, **Use theirs** is blocked to protect unsaved text: back up the external `project.toml`, then choose **Keep mine**. Unresolved conflicts open **Compare** instead of closing.

## Crash recovery and repairs

- **App crash:** Unsaved edits flush to `.ruqoku/recovery/`. On next open, **Recovered text** compares **On disk** and **Recovered**: **Use recovered text** saves the disk version as a **Before using recovered text** snapshot (or `.ruqoku/originals/` for synopses/notes); **Decide later** preserves the recovery file (**Esc** does not dismiss).
- **Power cut / forced quit:** Interrupted multi-file operations complete or roll back from the journal on next open (external edits encountered during resume are copied to `.ruqoku/originals/`).
- **Damaged items (`Recovered` folder at the end of `資料`):** Triggered by invalid `kind`, missing parent folder, invalid placement (e.g. an image inside **原稿**), parent loops, missing/nested core roots, skipped symlinks or unsupported filenames, non-UTF-8 files, or unreadable journals. Before clicking **Save repairs**, close Ruqoku and copy the whole project folder as a backup (if a sync or `git checkout` was mid-flight, finish it first and reopen). After saving repairs, move items out of **Recovered** and delete it once empty.

## Automatic ZIP backups

Off by default; configured per computer and project folder in **Settings > General > Backups for this project** (reconfigure if you move the project folder).

- **On close:** Writes a ZIP when closing that project or quitting.
- **Daily:** Writes one ZIP after the first content save each local day (retries on next save/close if it fails).
- **Backup folder & retention:** Choose a folder outside the project (ideally another drive). Each project gets a `Ruqoku-` subfolder; keeps the latest **7** by default (**1–999**), verifying the new ZIP before pruning older ones.
- **Contents:** Unencrypted ZIP containing `project.toml`, tree folders, `.ruqoku/data/` and `.gitignore` (omits linked images, temp files, `.ruqoku/originals/` and Git history).
- **Restore:** Extract the dated ZIP into a **new, empty folder** (keeping hidden `.ruqoku/data/` intact; never extract over the original) and open its `project.toml`.
