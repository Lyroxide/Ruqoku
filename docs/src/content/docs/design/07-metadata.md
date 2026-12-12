---
title: "7. Metadata"
---

*Requirements prefixed `MD`. Milestone M2 (label, status, keywords, include-in-export). M4 (custom fields).*

## 7.1 Label

One label per item, or none. A label has a name and a colour. It is the primary colour-coding device and appears in the tree, on cards, in the outline and as lanes.

- **MD-1** New projects start with labels 赤 / Red, 橙 / Orange, 黄 / Yellow, 緑 / Green, 青 / Blue, 紫 / Purple (names localised at creation), in muted mid tones that read as categories rather than alarms on both themes; new labels take their colours from the same muted palette. Labels can be added, renamed, recoloured, reordered and deleted in Project settings. Deleting a label clears it from its items after confirmation.
- **MD-2** The field's own title is renamable per project (for example to 視点 "Point of view"), and the new title appears everywhere the field is shown.

## 7.2 Status

One status per item, or none, expressing the revision stage.

- **MD-3** Defaults: 未着手 / To do, 下書き / Draft, 推敲中 / Revising, 完成 / Done. Statuses are managed like labels (MD-1) and the field title is renamable (MD-2).

## 7.3 Keywords

Any number of keywords per item.

- **MD-4** Keywords are project-wide. Each has a name and an automatically assigned colour that can be changed. Keyword colours come from their own palette of greyer tones that no default label uses, so a keyword never reads as a label. Typing in the keyword field suggests existing keywords; a new name creates one.
- **MD-5** Project settings list all keywords with their usage count, and allow rename (applied to all items), merge and delete.

## 7.4 Custom fields

- **MD-6** A project can define custom fields, each with a name and a type:

| Type | Value | Outline cell |
|---|---|---|
| Text | Single-line string | Text input |
| Number | Decimal number | Numeric input, summed in the footer |
| Date | Calendar date (no time) | Date picker |
| Checkbox | True or false | Checkbox |
| Choice | One of a defined list of options, each with an optional colour | Menu |

- **MD-7** Custom fields appear in the inspector's Metadata tab, as optional outline columns, as lane fields in Cards (Choice type) and as criteria in rule-based collections.
- **MD-8** Deleting a custom field removes its values from all items after confirmation. Renaming keeps the values.

## 7.5 Other item properties

- **MD-9** **Include in export** (default on) controls whether the item's own text is included by export and "copy for posting" and counted toward the manuscript total. It does not cascade: turning it off for a folder excludes the folder's own text only. A separate command "Exclude with descendants" sets it on a whole subtree.
- **MD-10** **Created** is stored. **Modified** is derived from the most recent change to the item's files.
- **MD-11** **Document target** — see §10.2.
