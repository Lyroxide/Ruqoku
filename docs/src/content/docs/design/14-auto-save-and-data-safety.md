---
title: "14. Auto-save and data safety"
---

*Requirements prefixed `AS`. Milestone M1 (AS-1 to AS-8, AS-14 and AS-17). M2 (AS-9 to AS-13, AS-15 and AS-16).*

## 14.1 Saving

- **AS-1** There is no unsaved state the user must manage. Every change to text, synopsis, notes, metadata, structure, collections and settings is written to disk automatically.
- **AS-2** Text changes are written after 1 second without typing, and at least every 10 seconds during continuous typing. Pending writes are flushed immediately when the pane or window loses focus, a document is closed, a snapshot is taken, an export or copy-for-posting starts, the project closes, or the application quits.
- **AS-3** Structure and metadata changes are written immediately.
- **AS-4** Every write of a text or metadata file is an **atomic replacement**: the new content is written to a temporary file in the same folder and then renamed over the old file, so a reader or a crash sees either the complete old file or the complete new one, never a partial file. The replacement keeps the original file's permissions.
- **AS-17** Replacement is also made **durable** — it survives power loss once reported as saved — on local file systems, by the steps each platform requires:

| Platform | Commit steps |
|---|---|
| Linux | Flush the temporary file to the device, rename, then flush the containing directory |
| macOS | Flush the temporary file with the full-flush request that reaches the physical device, rename, then flush the directory |
| Windows | Flush the temporary file, then replace the original with the write-through option; a sharing violation (another program holding the file) is retried with back-off before being reported (AS-6) |

On network shares, synchronised folders and file systems that do not honour these requests, atomic replacement still holds but durability is best effort; this is stated in the documentation. Durability is verified by fault-injection at the system-call boundary, since killing the process cannot simulate power loss.
- **AS-5** `Mod+S` flushes pending writes at once and shows "Saved". It exists for reassurance; it is never required.
- **AS-6** The status bar shows the save state. A failed write (disk full, permission denied, folder removed) shows a persistent error with the reason, keeps the text in memory, retries every 5 seconds, and offers "Save a copy elsewhere…".
- **AS-7** The application refuses to quit while a write is failing unless the user explicitly chooses to discard or to save a copy.
- **AS-8** A composition in progress (IME marked text) is committed before a flush on quit.

## 14.2 Crash recovery

- **AS-9** On a panic or fatal error the application attempts an emergency write of every buffer with pending changes into `.ruqoku/recovery/` inside the project, then exits.
- **AS-10** On the next open, recovery files newer than their documents are offered in a dialog that lists each document, shows the recovered and the on-disk text side by side, and offers "Use recovered text" (the on-disk text is first saved as an automatic snapshot) and "Discard". From M4 the side-by-side display is the compare view of §9.

## 14.3 Changes made outside Ruqoku

Because a project is plain files, they may change underneath the application: a `git pull`, another editor, a file-sync tool.

- **AS-11** The project folder is watched. External changes are not acted on one event at a time: Ruqoku waits until the folder has been quiet for one second (and, in a git repository, until no git lock file is present), then rescans what changed as one batch. A checkout that rewrites hundreds of files is therefore seen once, in its final state.
- **AS-18** After a batch, a document with no pending changes whose file changed reloads silently, keeping the caret as near as possible to its place; its undo history is cleared (ED-54). A document with a composition in progress counts as having pending changes (IM-10).
- **AS-19** Ruqoku remembers, for every file it has loaded or written, the size, modification time and content hash it last saw. Immediately before each write it checks the file on disk against that record; a mismatch means someone else wrote the file, and AS-12 applies instead of the write. A program that writes between that check and the rename can still be overwritten; this remaining window is a documented limit of working on plain files without a shared lock.
- **AS-20** Repairs made while loading or rescanning (§19.8) exist in memory only. Nothing is written to disk because of a repair until the user edits the repaired item or chooses "Save repairs" in the load report, so a half-finished external update is never frozen into the files.
- **AS-12** When a file is modified externally while the document has pending changes, or between a load and the next write, Ruqoku does not overwrite it. The user chooses "Keep mine" (the external version is saved as an automatic snapshot), "Use theirs" (mine is saved as an automatic snapshot), or "Compare".
- **AS-13** Item folders added, removed or changed externally are reflected in the tree. An item whose parent is missing or whose metadata is unreadable is placed in a folder **Recovered (復元された項目)** under Research rather than dropped (§19.8).

## 14.4 Single writer

- **AS-14** Opening a project creates a lock file naming the host, process and time. The file is created with the operating system's exclusive-create operation, so two instances starting at the same moment cannot both succeed. A second instance opening the same project is refused. A lock whose process no longer exists on the same host is treated as stale and replaced; a lock from another host is reported, with "Open anyway" available after an explicit warning.

## 14.5 Operations that touch several files

Split, merge, restoring a snapshot, emptying the trash, deleting a label or custom field, and rebalancing order keys each change more than one file. Atomic replacement of single files does not make such an operation safe: a crash halfway through a split could leave the text in neither document.

- **AS-15** **Create before destroy.** Every multi-file operation is ordered so that new content is durably written before any existing content is shortened or removed. A crash at any point can therefore duplicate text but never lose it.
- **AS-16** **Operation journal.** Before starting, the operation writes a small record to `.ruqoku/journal/` naming the operation, the items involved and its steps, and removes the record when finished. Each step is idempotent. On the next open, a leftover record is completed if the new content is fully present and rolled back otherwise, and the load report says which. The journal holds item IDs and step names only, never text.

Failure-injection tests stop each multi-file operation after every step and assert that reopening the project yields either the state before or the state after, with no text lost.

## 14.6 What is not provided

Version 0.1 has no backup, sync or version-control feature of its own. The format is deliberately suitable for the user's own tools: the project folder can be copied, placed in a synchronised folder, or put under git. The generated `.gitignore` (§19.2) excludes machine-local state.
