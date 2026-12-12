---
title: "8. Collections and search"
---

## 8.1 Collections

*Requirements prefixed `CL`. Milestone M4.*

A collection is a named list of items drawn from anywhere in the project. It is a second way to look at the same items; it never copies them.

- **CL-1** A **manual collection** contains the items the user adds, in an order the user sets. Items are added by context menu ("Add to collection"), by dragging onto the collection, or from search results. Removing an item from a collection does not affect the item.
- **CL-2** A **rule-based collection** contains every item matching its rules and updates as the project changes. It has no order of its own; it lists items in tree order.
- **CL-3** Rules are a list of conditions joined by "all of" or "any of". Each condition is a field, an operator and a value:

| Field | Operators |
|---|---|
| Title, Text, Synopsis, Notes | contains, does not contain, matches regular expression |
| Label, Status | is, is not, is empty |
| Keywords | includes, does not include, is empty |
| Custom field | By type: contains / equals / greater or less than / before or after / is checked / is empty |
| Kind | is, is not |
| Characters | greater than, less than |
| Target | is set, is met, is not met |
| Created, Modified | before, after, within the last *N* days |
| Location | is inside (a chosen container), is not inside |
| Include in export | is on, is off |

- **CL-4** A collection has a name and an optional colour. The Collections tab lists them; selecting one shows its members as a flat list in the sidebar.
- **CL-5** A collection can be opened in a pane as Continuous view, Cards or Outline. Its members and their order are those of §3.4: a manual collection reads in its own order, and members' descendants are not pulled in. In a manual collection, dragging reorders the collection, not the manuscript.
- **CL-6** Items in the trash are hidden from collections and reappear if restored. Permanently deleted items are removed from manual collections.
- **CL-7** Two built-in dynamic entries sit above the user's collections: **Recently edited** (the 30 most recently modified documents) and **Search results** (the last project search).
- **CL-8** A new project created from the "Web novel" template includes the rule-based collection **未完成 / Unfinished** (status is not 完成, location is inside Manuscript).

## 8.2 Project search

*Requirements prefixed `SR`. Milestone M2.*

- **SR-1** `Mod+Shift+F` opens the Search tab. Results appear as the query is typed, grouped by item, each with its match count and one-line excerpts with the match highlighted.
- **SR-2** Scope switches select what is searched: Title, Text, Synopsis, Notes, Keywords (all on by default), and which roots (Manuscript, Research, custom roots; trash off by default).
- **SR-3** Options are those of ED-34 (match case, fold width, fold kana, regular expression) plus "Include ruby text" (ED-35).
- **SR-4** Clicking a result opens the item in the active pane with all matches highlighted and the caret at the clicked match. `F3` continues through matches and on into the next item.
- **SR-5** **Replace in project** replaces across all matched documents after a preview that lists every change, with a checkbox per item. An automatic snapshot of every affected document is taken first. Title, synopsis and notes matches are replaced only if their scope switch is on.
- **SR-6** **Save as collection** turns the current results into a manual collection, or the current query into a rule-based one.
- **SR-7** Search over a one-million-character project returns first results within 100 ms and completes within 500 ms (§20.11).
