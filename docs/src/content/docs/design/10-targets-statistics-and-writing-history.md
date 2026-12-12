---
title: "10. Targets, statistics and writing history"
---

*Requirements prefixed `TG`. Milestone M3.*

## 10.1 Counting

Japanese manuscripts are measured in characters (文字数), not words. The exact rules are in Appendix D. In short:

- **TG-1** One grapheme cluster counts as one character. Ruby text, notation characters and line breaks are never counted.
- **TG-2** The project chooses the **primary count**: *excluding whitespace* (default) or *including whitespace*. The primary count is used for every target, progress bar and history figure. Statistics show both.
- **TG-3** A selection's count replaces the document count in the status bar while the selection exists.
- **TG-4** The **manuscript total** is the sum over all items under Manuscript whose "Include in export" is on.

## 10.2 Targets

| Target | Scope | Set in |
|---|---|---|
| **Manuscript target** | Manuscript total | Project ▸ Targets |
| **Document target** | One document's own text | Inspector, outline, status bar |
| **Session target** | Characters written in the current session | Project ▸ Targets |

- **TG-5** A document target is a single number of characters. Progress is count ÷ target, shown as a bar in the status bar, on the card, in the outline and optionally in the tree. The bar's colour moves from neutral to the accent as it fills and turns to the success colour at 100%. An optional upper limit marks the bar as "over" beyond it (useful for posting-site episode limits).
- **TG-6** The manuscript target may have a **deadline** and a set of **writing days** (days of the week). The application then shows the daily amount needed: remaining characters ÷ remaining writing days, recalculated each day.
- **TG-7** The session target can be fixed, or set to follow the daily amount from TG-6.
- **TG-8** Reaching a target shows a brief, unobtrusive notice once (setting, default on). No sounds.

## 10.3 Sessions and history

- **TG-9** A **session** starts when a project is opened and ends when it is closed. "Reset session" restarts the count by hand. A setting restarts the session automatically when the day changes.
- **TG-10** The **session count** is kept as a ledger of the writer's own text edits, not as a difference between two totals. Each edit made in an editor — typing, an IME commit, deletion, cut, paste — adds the characters it inserted and subtracts the characters it removed. Typing 500 characters and deleting 200 gives 300; cutting a passage and pasting it elsewhere gives zero. Undo and redo reverse and reapply an edit's contribution.
- **TG-15** An edit counts toward the manuscript figure when, at the moment it is made, the document is under Manuscript with "Include in export" on; otherwise it counts toward the "outside the manuscript" figure. Edits to synopses, item notes and titles are not counted at all.
- **TG-16** Everything that changes totals without the writer writing is left out of session and history figures: moving items between roots, trashing and restoring, toggling "Include in export", split and merge, import, snapshot restore, replace-in-project and replace-all, Format paragraph indentation, and external reloads. The manuscript total itself always reflects the current text, so the two can legitimately differ. Text pasted from outside Ruqoku counts as written.
- **TG-11** The application also records gross characters added and gross characters deleted, and active writing time (time with an edit at least every 2 minutes).
- **TG-12** The **day** for history purposes starts at a configurable hour (default 04:00 local time), so writing after midnight belongs to the evening it continues. A session that stays open across a day boundary is recorded as one segment per day; each day receives only the edits made within it.
- **TG-17** History figures are recorded in both count bases (excluding and including whitespace), so changing the project's primary count later re-reads old days correctly instead of mixing units.
- **TG-13** The **Writing history** window shows, per day: net characters in the manuscript, net characters in the body text of documents outside the manuscript (TG-15), gross added, gross deleted, active time, and whether the day's target — as it stood on that day — was met. It offers a bar chart by day, week or month, a calendar heat map, the current and longest streak of writing days, and averages. It can be exported as CSV.
- **TG-14** History is stored in the project (§19.6) so it travels with the project folder.

## 10.4 Statistics popover

Opened from the status bar. Shows for the manuscript, the current document and the selection: characters excluding and including whitespace; paragraphs; **manuscript-paper pages** (原稿用紙換算, 400 characters per page, Appendix D); number of documents; average document length; estimated reading time (setting for characters per minute, default 500); and the three targets with their progress.
