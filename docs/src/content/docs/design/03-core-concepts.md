---
title: "3. Core concepts"
---

## 3.1 Project

A project is one story. On disk it is one folder (§19). A window shows exactly one project. Version 0.1 opens one project window at a time; multiple windows are `[Later]`.

## 3.2 Items

Everything in a project is an **item** in a single ordered tree.

| Kind | Holds | Can have children | Appears in export |
|---|---|---|---|
| `root` | Nothing of its own | Yes | — |
| `folder` | Optional text, synopsis, notes | Yes | Its text, then its children |
| `text` | Text, synopsis, notes | Yes | Its text, then its children |
| `image` | One image file, synopsis, notes | No | Never |
| `webpage` | One saved web page, synopsis, notes | No | Never |

A `folder` and a `text` differ only in icon and in the default view opened for them (a folder opens in the container's last-used structure view, a text opens in the editor). Either can be converted to the other at any time without losing content.

Every item has: a stable ID, a title, a parent, a position among its siblings, a synopsis, notes, and metadata (§7).

## 3.3 Roots

A new project contains three fixed roots that cannot be deleted, renamed away or nested:

- **Manuscript (原稿)** — the story. Counts, targets, history and export consider only this root unless stated otherwise.
- **Research (資料)** — reference material. Accepts every item kind.
- **Trash (ゴミ箱)** — deleted items, restorable until the trash is emptied.

The user can add further **custom roots** (for example 登場人物, 世界観, アイデア). A custom root behaves like Research. Project templates (§4.10) pre-create some.

Only `folder` and `text` items may live under Manuscript. Dragging an image or web page into Manuscript is refused with an explanation.

## 3.4 Workspace, panes and views

The window's central area is divided into one to four **panes**. Each pane shows one **subject** (an item, a multi-selection of items, or a collection) through one **view**:

| View | Subject | Purpose |
|---|---|---|
| Editor | One document | Write and revise |
| Continuous | A container, a selection or a collection | Edit several documents as one text |
| Cards | A container or a collection | Plan with synopses |
| Outline | A container or a collection | Review structure and metadata in columns |
| Image viewer | One image | Reference |
| Web snapshot viewer | One saved web page | Reference |

A document open in two panes is the same document: an edit in one pane appears in the other immediately. Each pane keeps its own caret, selection, scroll position, writing mode and navigation history.

**Which items a subject contains, and in what order.** Every view, count and export that works on a subject uses the same enumeration:

| Subject | Members | Order |
|---|---|---|
| One item | The item, then its descendants | Tree order, depth first; an item comes before its children |
| Multi-selection | Each selected item with its descendants. An item reached through a selected ancestor is listed once, under that ancestor | Tree order |
| Manual collection | Exactly the items in the collection. Descendants are not added | The collection's own order |
| Rule-based collection | Exactly the matching items. Descendants are not added | Tree order |

Items in the trash are never members. Each view then narrows the list: Continuous view and export keep the items that have text; Cards shows the top level of the list only (the item's children, the selected items themselves, or the collection's members); Outline shows the whole list, as a tree for the first two rows and flat for collections.
