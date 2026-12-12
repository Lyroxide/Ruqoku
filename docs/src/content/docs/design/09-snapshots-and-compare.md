---
title: "9. Snapshots and compare"
---

*Requirements prefixed `SN`. Milestone M2 for taking, listing, restoring and deleting snapshots, including automatic ones (SN-1 to SN-5), because split, merge and replace in M2 depend on them. Milestone M4 for compare (SN-6 to SN-11).*

A snapshot is a saved copy of one document's body text at a moment in time.

- **SN-1** **Take snapshot** (`Mod+Shift+S`) saves the current document immediately. **Take snapshot with title** asks for a short description first. In the tree, the command applies to all selected documents.
- **SN-2** The inspector's Snapshots tab lists the document's snapshots, newest first, with date and time, title, character count and the difference in characters from the current text.
- **SN-3** **Automatic snapshots** are taken before: restoring a snapshot, split, merge, replace-in-project, replace-all in a document, Format paragraph indentation over a whole document, and resolving an external-change conflict (§14.3). They are labelled with the reason. A setting adds an automatic snapshot at the first edit of each day (default off).
- **SN-4** Manual snapshots are kept until deleted. Automatic snapshots are kept up to a per-document limit (setting, default 20); the oldest is pruned first.
- **SN-5** **Restore** replaces the document's text with the snapshot's after taking an automatic snapshot of the current text. It is undoable.
- **SN-6** **Compare** opens the compare view for a snapshot against the current text, or for two selected snapshots against each other.

**Compare view**

- **SN-7** The comparison is computed at character (grapheme) level within paragraphs, after aligning paragraphs, because Japanese text has no spaces to align words on.
- **SN-8** Two presentations: **inline** (one text; insertions underlined in green, deletions struck through in red) and **side by side** (older on one side, newer on the other, changed ranges tinted, scrolling linked). Both honour the pane's writing mode. Colours are paired with underline and strike-through so they do not rely on colour alone.
- **SN-9** "Next change" and "Previous change" step through differences; the header shows the count of changes and the net character difference.
- **SN-10** The compare view is read-only. Text can be selected and copied from either version. "Restore this version" is available from the header.
- **SN-11** Changes to ruby or emphasis spans count as changes and are shown on the affected characters.

Snapshots cover body text only. Synopsis, notes and metadata are not snapshotted in v1.
