# Ruqoku (鏤刻) — Design Specification

| | |
|---|---|
| **Status** | Draft 0.3 — design done, implementation WIP. Revised after an independent review and the project owner's answers of 2026-11-12 |
| **Date** | 2026-11-12 |
| **Scope** | Version 0.1 of the desktop application, delivered through milestones M0–M5 |
| **Source** | `IDEA.md` plus the decisions recorded in §1.6 |

Ruqoku is a desktop text editor for writing Japanese stories. It combines a plain, fast editor that understands Japanese typesetting (vertical and horizontal writing, ruby, emphasis dots, line-breaking rules) with tools for structuring and planning a long manuscript.

---

## Table of contents

0. [How to read this document](#0-how-to-read-this-document)
1. [Product overview](#1-product-overview)
2. [Terminology](#2-terminology)
3. [Core concepts](#3-core-concepts)
4. [Application shell](#4-application-shell)
5. [The editor](#5-the-editor)
6. [Structure and planning views](#6-structure-and-planning-views)
7. [Metadata](#7-metadata)
8. [Collections and search](#8-collections-and-search)
9. [Snapshots and compare](#9-snapshots-and-compare)
10. [Targets, statistics and writing history](#10-targets-statistics-and-writing-history)
11. [Focus mode](#11-focus-mode)
12. [Research](#12-research)
13. [Export and copy for posting](#13-export-and-copy-for-posting)
14. [Auto-save and data safety](#14-auto-save-and-data-safety)
15. [Settings](#15-settings)
16. [Keyboard shortcuts](#16-keyboard-shortcuts)
17. [Internationalization](#17-internationalization)
18. [Fonts](#18-fonts)
19. [Project storage format](#19-project-storage-format)
20. [Technical architecture](#20-technical-architecture)
21. [Accessibility](#21-accessibility)
22. [Security and privacy](#22-security-and-privacy)
23. [Risks and mitigations](#23-risks-and-mitigations)
24. [Roadmap](#24-roadmap)
25. [Out of scope and future work](#25-out-of-scope-and-future-work)
26. [Open questions](#26-open-questions)
- [Appendix A — Line-breaking character classes](#appendix-a--line-breaking-character-classes)
- [Appendix B — Bracket pairs](#appendix-b--bracket-pairs)
- [Appendix C — Posting-site notation](#appendix-c--posting-site-notation)
- [Appendix D — Counting rules](#appendix-d--counting-rules)

---

## 0. How to read this document

**Requirement IDs.** Testable requirements carry an ID made of an area prefix and a number, for example `TA-3`. IDs are stable; a removed requirement is struck through and its number is not reused.

| Prefix | Area | Prefix | Area |
|---|---|---|---|
| `SH` | Application shell | `SN` | Snapshots |
| `TR` | Tree sidebar | `TG` | Targets, statistics, history |
| `PN` | Panes | `FM` | Focus mode |
| `ED` | Editor basics | `RS` | Research |
| `TY` | Typesetting | `EX` | Export |
| `IM` | Input and IME | `AS` | Auto-save and safety |
| `TA` | Typing assists | `FN` | Fonts |
| `RB` | Ruby and emphasis | `PF` | Project format |
| `CV` | Continuous view | `IN` | Internationalization |
| `CD` | Cards view | `AR` | Architecture |
| `OL` | Outline view | `AC` | Accessibility |
| `MD` | Metadata | `SP` | Security and privacy |
| `CL` | Collections | `SR` | Search |

**Milestones.** Each section states the milestone that delivers it (`M0`–`M5`, defined in §24). A requirement tagged `[Later]` is designed here so that the architecture leaves room for it, but it is not part of version 0.1.

**Key notation.** `Mod` means `Ctrl` on Windows and Linux and `Cmd` (⌘) on macOS. `Alt` means `Option` (⌥) on macOS.

**Normative words.** "Must" marks behaviour that a release cannot ship without. "Should" marks the intended behaviour, which may be deferred if a milestone runs out of time. "May" marks an option.

**Facts that need re-checking.** Statements about third-party behaviour (posting-site limits, framework APIs) were checked on the date above. Items that could not be confirmed from a primary source are marked *(verify)*.

---

## 1. Product overview

### 1.1 Vision

A writer opens Ruqoku and sees their story: the text they are working on, set the way Japanese prose is meant to be read, and beside it the shape of the whole manuscript. Small habits of Japanese manuscript writing — the opening full-width space, paired brackets, ruby — happen without thought. Rearranging chapters is a drag and drop. Nothing has to be saved by hand, and the manuscript on disk is ordinary text that will outlive the application.

### 1.2 Target users

| User | Needs |
|---|---|
| **Web-novel author** posting serially to sites such as 小説家になろう and カクヨム | Fast episode writing, ruby and emphasis dots in site notation, character counts per episode, one-step copy for posting |
| **Long-form novelist** preparing a book-length manuscript | Vertical writing, structure and outline tools, revision snapshots, progress targets |
| **Planner** who outlines before drafting | Cards, outline table, synopses, labels and status |
| **Discovery writer** who drafts first and restructures later | Write in any order, split and merge sections, reorder freely |

The interface is offered in English and Japanese. The manuscript language is Japanese; the editor must also handle embedded Latin text, digits and emoji correctly.

### 1.3 Design principles

1. **The text comes first.** The editor is the product. Every other tool supports it and stays out of the way until asked for.
2. **Japanese typesetting is native, not bolted on.** Vertical writing, ruby, emphasis dots and line-breaking rules are first-class behaviours of the editor.
3. **Plain files, no lock-in.** A project is a folder of UTF-8 text files in a notation that posting sites already accept. It can be read, searched, versioned and repaired without Ruqoku.
4. **Never lose words.** Saving is automatic and atomic. Destructive operations take a snapshot first or go through a trash.
5. **Opinionated defaults, everything switchable.** Typing assists follow common manuscript conventions out of the box. Each one has a setting.
6. **Clean and quiet.** A modern, low-chrome interface with generous whitespace, one accent colour and no decorative clutter.
7. **Offline and private.** No account, no telemetry. The network is touched only when the user explicitly asks (capturing a web page).

### 1.4 Goals and non-goals for version 0.1

**Goals**

- A dependable editor with vertical (縦書き) and horizontal (横書き) modes, ruby, emphasis dots and Japanese IME support on all three desktop platforms.
- Manuscripts made of sections of any size, organised in a tree and reorderable by drag and drop.
- Three ways to see structure: stitched continuous text, cards, and an outline table.
- Up to four panes side by side for writing next to reference material.
- Metadata (label, status, keywords, custom fields), collections, project-wide search.
- Snapshots with compare, automatic saving.
- Character-count targets for the manuscript, a document and a writing session, with a daily history.
- A distraction-free focus mode.
- Research items: text notes, images and saved web pages.
- Plain-text export and "copy for posting" in posting-site notation.

**Non-goals for version 0.1**

- Export formats other than plain text (EPUB, PDF, DOCX and print layout come later).
- Accounts, cloud sync and built-in backup.
- Grammar checking, spell checking and proofreading.
- Rich text (bold, italic, colours, font changes inside a document). Japanese manuscripts for posting are plain text; ruby and emphasis dots are the only inline constructs.
- PDF and audio research items.
- Mobile and browser builds.
- Collaboration and real-time co-editing.
- Plugin or scripting interfaces.

### 1.5 Platforms

| Platform | Baseline | Notes |
|---|---|---|
| **Linux** | Wayland or X11 session with a working Vulkan driver | Primary development environment is Arch Linux. Wayland is the first-class target. |
| **macOS** | The minimum supported by the pinned GPUI Kit release (macOS 15 at the time of writing) | Apple silicon and Intel. |
| **Windows** | Windows 10 or later, x86-64 | ARM64 `[Later]`. |

Mobile targets are disabled. No WebAssembly build is produced.

### 1.6 Decisions already made

| # | Decision | Choice | Origin |
|---|---|---|---|
| D1 | UI framework | **GPUI with GPUI Kit** (native Rust) | Project owner, 2026-11-11 |
| D2 | Project storage | **Folder of plain-text files** | Project owner, 2026-11-11 |
| D3 | Research in v1 | Text notes, **images**, **web pages**. PDF and audio later | Project owner, 2026-11-11 |
| D4 | Licence | **Open source, copyleft: GPL-3.0-or-later** (§20.13) | Project owner, 2026-11-11 and 2026-11-12 |
| D5 | Interface languages | English and Japanese | `IDEA.md` |
| D6 | Export in v1 | Plain text, pasteable into 小説家になろう and カクヨム | `IDEA.md` |
| D7 | Vertical text | A **custom text engine** inside Ruqoku. GPUI and GPUI Kit lay out text horizontally only | Consequence of D1 |
| D8 | Document model | Structured spans in memory; posting-site notation on disk (§5.1, §5.2) | Design |
| D9 | Web pages | Stored as **offline snapshots** rendered natively, not a live embedded browser (§12.3) | Design; an embedded web view would force the whole application onto X11 on Linux |
| D10 | Panes | One document per pane with back/forward history; no tab strips in v1 | Design |
| D11 | Fonts in the manuscript editor | Bundled, user-imported and system-installed fonts. In every case the text engine works from the font file itself (§18) | Project owner, 2026-11-12 (system fonts); design (the engine needs the font bytes) |
| D12 | Emphasis marks | Each emphasis span has its own mark; marks are converted to what a site accepts only at export or copy (TY-27, EX-15) | Project owner, 2026-11-12 |
| D13 | Posting profile | No default. A project lists the sites it is posted to — both, one or none — and the profile is chosen at each copy or export (EX-16) | Project owner, 2026-11-12 |
| D14 | Ruby longer than its base | **Overhangs neighbouring kana, brackets, commas and full stops** by up to one ruby character, as in JLREQ, instead of spreading the base; never kanji, another ruby or a line edge (TY-15) | Project owner, 2026-12-11 |
| D15 | Horizontal line spacing | **2.0** by default, where vertical writing keeps 1.8, so ruby over a horizontal line keeps clear of the line above (TY-3) | Project owner, 2026-12-11 |
| D16 | Size of sesame emphasis marks | **40%** of the base size, where other marks and ruby take 50%, so a sesame mark reads as emphasis and not as a stroke beside the text (TY-17) | Project owner, 2026-12-11 |
| D17 | Default text size and ruby size | **20 px** vertical, **18 px** horizontal; ruby and marks at 50% of the base, raised toward **10 px** over smaller text but never past 60% of it, so readings stay legible on screen (§5.13, TY-30) | Project owner, 2026-12-11 |
| D18 | Default accent | **Vermilion (朱)**, which sits with the warm neutrals, in place of blue (§4.11) | Project owner, 2026-12-11 |
| D19 | Inspector notes | The notes **fill the rest of the Synopsis tab** below the synopsis, which stays as tall as its text (§4.6) | Project owner, 2026-12-11 |
| D20 | Text zoom in the status bar | Shown **only while it is not 100%** (§4.7) | Project owner, 2026-12-11 |

---

## 2. Terminology

The English and Japanese interface terms below are fixed. Code, settings keys and documentation use the English term.

| English | 日本語 | Meaning |
|---|---|---|
| Project | プロジェクト | One story and everything belonging to it; one folder on disk |
| Item | 項目 | Any node of the project tree |
| Document | 文書 | An item that holds manuscript or note text |
| Folder | フォルダ | An item that groups other items; may hold text of its own |
| Manuscript | 原稿 | The root that contains the story itself |
| Research | 資料 | The root that contains reference material |
| Trash | ゴミ箱 | The root that holds deleted items until emptied |
| Tree | ツリー | The sidebar showing the project hierarchy |
| Pane | ペイン | One of up to four content areas in the window |
| Editor | エディタ | The view that edits one document |
| Continuous view | 連結表示 | The view that edits several documents as one stitched text |
| Cards | カード | The view that shows items as cards with synopses |
| Outline | アウトライン | The view that shows items as a tree table with columns |
| Inspector | インスペクタ | The right sidebar with synopsis, notes, metadata and snapshots |
| Synopsis | あらすじ | A short summary of an item; the text on its card |
| Notes | メモ | Free notes attached to an item, never exported |
| Label | ラベル | A colour-coded category (one per item) |
| Status | ステータス | A revision stage (one per item) |
| Keyword | キーワード | A free tag (many per item) |
| Custom field | カスタム項目 | A user-defined metadata field |
| Collection | コレクション | A saved list of items, manual or rule-based |
| Snapshot | スナップショット | A saved earlier version of one document |
| Target | 目標 | A character-count goal |
| Session | セッション | One sitting of writing, used for the session target |
| Writing history | 執筆履歴 | The per-day record of characters written |
| Focus mode | 集中モード | The full-screen distraction-free editor |
| Vertical writing | 縦書き | Text set top to bottom, lines progressing right to left |
| Horizontal writing | 横書き | Text set left to right, lines progressing top to bottom |
| Ruby | ルビ | Small reading text set beside base characters (furigana) |
| Emphasis dots | 傍点 (圏点) | Marks set beside characters for emphasis; ten mark forms are offered (TY-18) |
| Line-breaking rules | 禁則処理 | Rules forbidding certain characters at line start or end |
| Horizontal-in-vertical | 縦中横 | A short horizontal run set upright inside a vertical line |
| Copy for posting | 投稿用にコピー | Copy text converted to a posting site's notation |

---

## 3. Core concepts

### 3.1 Project

A project is one story. On disk it is one folder (§19). A window shows exactly one project. Version 0.1 opens one project window at a time; multiple windows are `[Later]`.

### 3.2 Items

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

### 3.3 Roots

A new project contains three fixed roots that cannot be deleted, renamed away or nested:

- **Manuscript (原稿)** — the story. Counts, targets, history and export consider only this root unless stated otherwise.
- **Research (資料)** — reference material. Accepts every item kind.
- **Trash (ゴミ箱)** — deleted items, restorable until the trash is emptied.

The user can add further **custom roots** (for example 登場人物, 世界観, アイデア). A custom root behaves like Research. Project templates (§4.10) pre-create some.

Only `folder` and `text` items may live under Manuscript. Dragging an image or web page into Manuscript is refused with an explanation.

### 3.4 Workspace, panes and views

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

---

## 4. Application shell

*Milestone: M1 for the minimal shell (tree, one pane, status bar, settings). M2 for panes, inspector, palette and menus.*

### 4.1 Window layout

```
+--------------------------------------------------------------------------------------+
| [=] Ruqoku   My Novel                    [ Search / command ]       [Tree][Insp] _ # x|  Title bar
+----------------+---------------------------------------------+-----------------------+
| Tree | Col | Q |  <  >  Chapter 1 / Scene 2      [E][C][O] 縦 |  Synopsis | Meta | Snap|  Pane header / inspector tabs
|----------------|---------------------------------------------|-----------------------|
| v Manuscript   |                                             |  Synopsis             |
|   v Chapter 1  |                                             |  +-----------------+  |
|       Scene 1  |                                             |  | Akira meets ... |  |
|     > Scene 2  |          (document text, vertical           |  +-----------------+  |
|   > Chapter 2  |           or horizontal)                    |                       |
| v Characters   |                                             |  Notes                |
|     Akira      |                                             |  +-----------------+  |
| v Research     |                                             |  | check the date  |  |
|     Kyoto map  |                                             |  +-----------------+  |
|   Trash        |                                             |                       |
|                |                                             |  Label: POV Akira     |
+----------------+---------------------------------------------+-----------------------+
| Saved | 2,184 / 3,000 [===  ] 73%    Session 1,204 / 2,000   Manuscript 48,220   100%  日本語 |  Status bar
+--------------------------------------------------------------------------------------+
```

- **SH-1** The window consists of a title bar, a left sidebar (Tree), a central pane area, a right sidebar (Inspector) and a status bar.
- **SH-2** Both sidebars can be hidden, shown and resized by dragging their edge. Their widths and visibility persist per project.
- **SH-3** The minimum window size is 960 × 600 logical pixels. Below 1100 pixels of width the inspector overlays the pane area instead of shrinking it.
- **SH-4** Window size, position, maximised state and the pane layout are restored when the project is reopened.

### 4.2 Title bar

- **SH-5** The title bar shows the project title and a centred search field that opens project search (§8.2) or, with a leading `>`, the command palette (§4.8).
- **SH-6** On macOS the title bar integrates with the native traffic-light controls and the native application menu. On Windows and Linux the title bar is client-drawn, holds the window controls, and offers the application menu behind a menu button.
- **SH-7** Toggle buttons for the tree and the inspector sit at the trailing end of the title bar.

### 4.3 Tree sidebar

*Milestone: M1 basic (create, rename, select, delete). M2 drag and drop, multi-selection, context menus.*

The sidebar has three tabs: **Tree**, **Collections** (§8.1) and **Search** (§8.2).

**Row anatomy.** Disclosure arrow, kind icon, title, and an optional trailing badge. The label colour appears in the kind icon or as a tint over the whole row (setting). What the active pane lays out (its container or each item of a multi-selection, and the cards or rows chosen in it) has its title in bold, unless the row is selected, as the selection's fill already marks it. Selected rows next to each other join into one band. Among several selected rows, only the one the inspector shows takes the accent's fill, as its card or row is ringed in the pane; the others share a neutral band. The trailing badge shows one of: nothing, character count, target progress, or status (setting).

- **TR-1** Single click selects an item and opens it in the active pane. `Alt`-click opens it in the next pane, creating a split if only one pane exists. Middle click does the same.
- **TR-2** Double click, or `F2`, starts inline renaming. `Enter` commits, `Esc` cancels. An empty title falls back to a placeholder ("Untitled" / "無題") without being stored.
- **TR-3** `Mod+N` creates a document after the selected item at the same level. `Mod+Shift+N` creates a folder. A new item enters rename mode immediately. When focus is in an editor, `Mod+N` creates the new document after the document being edited.
- **TR-4** Drag and drop reorders and reparents items. Drop indicators distinguish *before*, *after* and *into*. Hovering a collapsed container for 600 ms expands it. Dragging near the top or bottom edge scrolls the tree.
- **TR-5** Multi-selection uses `Mod`-click (toggle) and `Shift`-click (range). A multi-selection can be dragged, labelled, given a status, trashed, added to a collection, and opened as a continuous view, cards or outline.
- **TR-6** Keyboard: arrow keys move the selection; `Right`/`Left` expand and collapse; `Mod+Up`/`Mod+Down` move the item among its siblings; `Mod+Right`/`Mod+Left` indent and outdent it; `Delete` moves it to the trash; `Enter` opens it in the active pane and focuses that pane.
- **TR-7** Dropping an item onto a pane opens it there. Dropping onto a collection in the Collections tab adds it to that collection.
- **TR-8** Image files dropped from the operating system onto the tree are imported as `image` items at the drop position (under Research or a custom root). Text files (`.txt`) dropped onto the tree are imported as `text` items (§13.5).
- **TR-9** A filter field above the tree narrows it to items whose title matches; ancestors of matches stay visible.
- **TR-10** Moving an item to the trash never asks for confirmation; it is undoable with `Mod+Z` while the tree has focus and restorable from the trash. Emptying the trash asks for confirmation and states how many items and characters will be deleted permanently.
- **TR-11** Tree operations (create, move, rename, trash, restore, metadata change) have their own undo stack, separate from text undo, at least 100 steps deep.

**Context menu.** New document, New folder, Rename, Duplicate, Convert to folder / document, Label ▸, Status ▸, Add to collection ▸, Take snapshot, Open in ▸ (pane choices), Open as ▸ (Continuous, Cards, Outline), Copy for posting ▸, Export…, Split and Merge commands when applicable, Reveal in file manager, Move to trash. In the trash: Restore, Delete permanently.

### 4.4 Panes

*Milestone: M2.*

- **PN-1** The pane area holds one to four panes. A pane is split to the right (`Mod+\`) or downward (`Mod+Shift+\`). Any nesting that yields at most four panes is allowed, including a 2 × 2 grid.
- **PN-2** Splitting duplicates the current subject and view into the new pane. A fifth split is refused; the command is disabled when four panes exist.
- **PN-3** Dividers between panes are draggable. Double-clicking a divider equalises the two sides.
- **PN-4** Exactly one pane is **active**. It is marked by an accent line on its header. The other panes' headers sit back: on the sidebar's tone, with their title and controls dimmed until the pointer is over them, and their chosen segments in the text's colour, as only the active pane's take the accent. Clicking inside a pane, or moving focus into it with `Mod+Alt+Arrow`, makes it active. Tree clicks and menu commands act on the active pane.
- **PN-5** A pane can be **locked** from its header menu. A locked pane ignores "open here" requests from the tree; the request goes to the next unlocked pane.
- **PN-6** Each pane has a navigation history. `Alt+Left`/`Alt+Right` (`Mod+[`/`Mod+]` on macOS) go back and forward. History entries remember subject, view, writing mode, caret and scroll position. Depth is 50 entries.
- **PN-7** `Mod+W` closes the active pane. The last remaining pane cannot be closed. Closing a pane never discards text because all buffers are saved automatically.
- **PN-8** A Cards or Outline pane has a toggle **"Open selection in other pane"** in its pane menu. When on, selecting a card or row opens that item in the neighbouring pane, so one pane can drive another.
- **PN-9** Tab strips inside panes are not provided in v1 (D10).

### 4.5 Pane header

**Header** (left to right): back and forward buttons; the breadcrumb path, ending in the subject's icon and its title, which is editable in place; the view switch, a menu button named by the current view and its icon that lists Editor, Continuous, Cards and Outline, with those the subject can't show disabled; the writing-mode toggle (縦 / 横) for text views; the pane menu (split right, split down, lock, close).

A pane has no footer. What it would say at its foot appears in the status bar while the pane is active (§4.7), so a split never stacks a bar under each pane above the window's own.

### 4.6 Inspector

*Milestone: M2 (Synopsis, Notes, Metadata, and the Snapshots tab without Compare). M4 (Compare).*

The inspector shows the **inspected item**: the document being edited in the active pane; in Continuous view the document containing the caret; in Cards and Outline the selected card or row; otherwise the pane's subject.

| Tab | Content |
|---|---|
| **Synopsis** | The synopsis editor (the text of the item's card) above the notes editor, each under its own heading. Each sits on a sheet of the page's tone with a soft edge and takes a raised frame while it is being edited. The synopsis is as tall as its text (a few lines when empty, scrolling past a cap); the notes fill the rest of the panel below it, never shorter than a few lines, and scroll within it. For image items the image thumbnail appears above the synopsis. |
| **Metadata** | Label, status, keywords, custom fields, "Include in export", document target, created and modified times, character counts (own and including descendants). |
| **Snapshots** | The snapshot list for the document with Take, Compare, Restore and Delete (§9). |

- **SH-8** Synopsis and notes are plain horizontal text edited with the standard multi-line input component. They are saved automatically like document text.
- **SH-9** When several items are inspected at once (multi-selection), the Metadata tab shows shared values, marks differing values as "Mixed" and applies an edit to all of them.

### 4.7 Status bar

One bar at the foot of the window. Left to right:

- save state ("Saved", "Saving…", or an error with a "Details" link);
- the active pane's readout: in a text view, the character count of the subject, or of the selection when one exists, with the document target and a progress bar when a target is set (click to set the target), and in Continuous view the number of documents and the title of the one containing the caret; in Cards, the number of cards, their characters and how many are selected; for an image or web page, its summary;
- the number of active convention warnings in the current document (click to jump to the next);
- at the trailing end, the session count against the session target, the manuscript count against the manuscript target, the active pane's text zoom while it is not 100% (click to reset) and the interface language.

The writing mode isn't repeated here: the pane header's 縦 / 横 toggle shows it.

- **SH-10** Clicking a count opens the Targets and statistics popover (§10.4).

### 4.8 Command palette and quick open

*Milestone: M2.*

- **SH-11** `Mod+Shift+P` opens the command palette: a fuzzy-searchable list of every command with its current shortcut. Commands are searchable in both interface languages regardless of the current one.
- **SH-12** `Mod+P` opens quick open: a fuzzy search over item titles across the project. `Enter` opens in the active pane, `Alt+Enter` in the next pane. Title matching folds full-width and half-width forms and hiragana and katakana (§8.2).

### 4.9 Menus

The application menu contains: **File** (New project, Open project, Open recent, New document, New folder, Import text files, Export, Copy for posting, Close project, Quit), **Edit** (Undo, Redo, Cut, Copy, Paste, Paste without assists, Select all, Find, Replace, Find in project, Ruby, Emphasis dots, Format paragraph indentation), **View** (view modes, writing mode, panes, sidebars, focus mode, zoom, typewriter scrolling, invisible characters), **Document** (Take snapshot, Snapshots, Split at caret, Split with selection as title, Merge, Move to trash, Convert), **Project** (Project settings, Targets, Writing history, Labels and statuses, Empty trash), **Window**, **Help** (Keyboard shortcuts, About).

- **SH-13** Every menu item is backed by the same command as its toolbar button, palette entry and shortcut, and shows the shortcut currently bound to it.

### 4.10 Start screen and project management

*Milestone: M1.*

- **SH-14** With no project open, the window shows the start screen: a list of recent projects (title, folder path, last opened, manuscript character count), **New project** and **Open project**.
- **SH-15** **New project** asks for a title, a parent folder, a template and the default writing mode. It does not ask where the story will be posted (EX-16). It creates `<parent>/<title>/` (the folder name is the title with characters illegal in file names replaced).
- **SH-16** Templates in v1: **Blank** (the three fixed roots) and **Web novel** (Manuscript with 第一章 containing 第一話; custom roots 登場人物, 世界観, プロット). Template content is localised to the interface language at creation time.
- **SH-17** **Open project** accepts either a project folder or its manifest file `project.ruqoku`. Recent projects whose folder no longer exists are shown greyed with a "Remove from list" action.
- **SH-18** The application reopens the last project on launch (setting, default on).
- **SH-19** A project already open in another running instance is refused with a message naming the lock holder (§14.4).

### 4.11 Visual design

- **Tone.** Calm, flat, low contrast in the chrome and high contrast in the text. The editor reads as a sheet of paper on a neutral surround; everything else recedes.
- **Colour.** One accent colour (user-selectable from eight presets; vermilion, 朱, by default, which sits with the warm neutrals where a blue would stand apart from them). Label colours are the only other saturated colours in the interface. Semantic colours for success, warning and error are muted.
- **Shape and spacing.** 6 px corner radius on controls, 8 px on cards and popovers; a 4 px spacing grid; hairline dividers instead of boxes.
- **Typography.** The interface uses the system UI font with a bundled Japanese sans-serif as the preferred CJK face (§18.5). Interface text is 13–14 px; the editor's typography is independent (§5.13).
- **Icons.** One outline icon family at 16 px, taken from the component library's default set.
- **Motion.** Short (120–180 ms) fades and slides for sidebars, popovers and focus mode. No motion when the operating system requests reduced motion.
- **Themes.** Light, Dark and "Follow system". The editor surface has its own palette choice, independent of the interface theme: White, Paper (生成り), Sepia, Dark, Black. Custom themes are `[Later]`.

---

## 5. The editor

*Milestone: M0 proves the risky parts (§24). M1 delivers §5.1–§5.11 and §5.13. M2 delivers §5.12, §5.14 and §5.15.*

The manuscript editor is a custom component built on Ruqoku's own text engine (§20.3). It is used for the body text of `folder` and `text` items in the Editor view, the Continuous view, focus mode and the snapshot compare view.

### 5.1 Document text model

A document's body is a sequence of **paragraphs**. A paragraph is a run of text with no line break in it; paragraphs are separated by a single line feed. An empty paragraph is a blank line and is meaningful (web novels use blank lines for pacing).

In memory a paragraph consists of:

- its **base text** — the characters the reader reads, with no markup characters; and
- a set of **spans** over that text. A span is a range of base text with one of two types:
  - **ruby**, carrying the ruby text;
  - **emphasis**, carrying its **mark**: either *Standard* or one of the ten explicit marks of TY-18.

Rules for spans:

- **ED-1** A span never crosses a paragraph boundary and never has zero length. Deleting all the base text of a span deletes the span.
- **ED-2** Spans never overlap. A character has at most one span (posting sites do not allow ruby and emphasis on the same text). Ruby takes precedence, because a reading cannot be divided or rebuilt: applying ruby to a range removes any emphasis on that range, trimming an emphasis span that sticks out; applying emphasis skips characters that carry ruby, and a brief notice says so. Touching emphasis spans with the same mark are always merged into one; spans with different marks stay separate.
- **ED-3** Text typed strictly inside a span becomes part of it. Text typed at either edge of a span stays outside it.
- **ED-4** Ruby text is a non-empty single-line string that contains none of `《`, `》` or a line break.
- **ED-47** Span boundaries always fall on grapheme-cluster boundaries.
- **ED-48** **Representable spans.** A ruby base contains none of `｜`, `|` (the half-width bar), `《` and `》`. Emphasised text contains neither `《` nor `》`; emphasised text with an explicit mark is stored in the ruby form (§5.2) and so also contains no bar. The ruby and emphasis commands are disabled, with the reason shown, for a selection containing one of these characters. This guarantees that every document can be written in the notation of §5.2 and read back unchanged.

**How edits affect spans**

| Edit | Ruby span | Emphasis span |
|---|---|---|
| Insert text strictly inside | Joins the base; reading unchanged | Becomes emphasised |
| Insert text at either edge | Stays outside | Stays outside |
| Insert a character the span may not contain (ED-48) | The ruby is removed; the base text stays | The span is split around the character |
| Delete part of the text | The base shrinks; reading unchanged | The span shrinks |
| Delete all of the text | The span is removed | The span is removed |
| Paragraph break, or document split, inside | The ruby is removed; the base text stays on both sides | Split into two spans |
| Join two paragraphs | Unaffected | Unaffected, then merged with a touching emphasis span of the same mark |
| Replace a range that partly overlaps the span | The ruby is removed | The span is trimmed |
| Copy or cut part of the text | The copied part carries no ruby | The copied part stays emphasised |
| Copy or cut all of the text | Copied with its ruby | Copied emphasised |
| Paste inside | Pasted text joins the base as plain text; spans in the pasted content are dropped | Pasted text becomes emphasised, except pasted ruby, which keeps its ruby (ED-2) |

A reading is never divided between two spans. Whenever a ruby is removed as a side effect of another edit, the removal belongs to the same undo step, so one undo brings the reading back.

The caret moves through base text only. Ruby text is edited through the ruby command (§5.9), never by placing the caret in it.

This structured model keeps counting, searching, caret movement and vertical layout simple. On disk the same content is written in a posting-site-compatible notation (§5.2), so files stay portable.

### 5.2 Canonical notation (on disk)

Body text is stored as UTF-8 plain text with line feeds, in the following notation. For ordinary text it is exactly what カクヨム and 小説家になろう accept, so a stored file can normally be pasted into カクヨム unchanged. The notation is nevertheless defined by the rules below, not by any site: it must store every permitted document without loss. The few places where a site would read the same characters differently — a literal bar directly before emphasis, for example — are reported by the export check (EX-3).

| Construct | Written as | Example |
|---|---|---|
| Ruby | `｜` + base + `《` + ruby + `》` | `｜鏤刻《るこく》` |
| Emphasis, Standard mark | `《《` + text + `》》` | `《《ここが重要》》` |
| Emphasis, explicit mark | `｜` + text + `《` + the mark character + `》` | `｜ここが重要《●》` |
| Literal `《` | `｜《` | `｜《注》` displays as 《注》 |

`｜` is U+FF5C, `《` is U+300A, `》` is U+300B.

**Reading rules** (applied in this order at each position in a paragraph):

1. `《《` … `》》` on one line, with non-empty content containing no `《` or `》`, is an emphasis span.
2. A bar (`｜`, or the half-width U+007C) followed immediately by an emphasis construct as defined in rule 1 is a literal bar followed by that emphasis span.
3. A bar followed immediately by `《`, where rule 2 does not apply, is a literal `《`; the bar is dropped.
4. A bar, then one or more characters that are not a bar, `《`, `》` or a line break, then `《`, then ruby text (ED-4), then `》`, is a ruby span over those characters.
5. A run of kanji (Appendix A, class *Kanji*) followed immediately by `《` + ruby text + `》`, with no bar, is a ruby span over that kanji run. This matches カクヨム. 小説家になろう applies bar-less ruby only when the reading is kana (Appendix C); the difference never affects stored text, because Ruqoku always writes the bar (ED-5).
6. Anything else is literal text, including a bar that starts no ruby and an unmatched `》`.

7. Afterwards, a ruby span found by rule 4 or 5 whose ruby text is exactly one of the ten mark characters of TY-18 is an **emphasis span with that mark**, not a ruby. Touching emphasis spans with the same mark are merged, so `｜強《●》｜調《●》` and `｜強調《●》` are the same document.

An explicit mark is stored in the ruby form on purpose: it needs no new syntax and no new escapes, the file remains valid site notation, and a site shown the raw file still draws the chosen mark above the text. The price is that a real reading consisting of a single mark character cannot be stored as ruby; it becomes emphasis with that mark, which looks the same over a single character.

Worked cases: `｜《注》` is the literal text 《注》. `｜｜《` is a literal bar followed by a literal `《`. `｜《《強》》` is a literal bar followed by emphasised 強. `｜《《《強》》` is a literal `《` followed by emphasised 強. `｜漢｜《かん》` is the literal text ｜漢《かん》 with no ruby.

**Writing rules:**

- **ED-5** Ruby is always written with the full-width bar, even over pure kanji.
- **ED-6** Every literal `《` in the base text is written as `｜《`.
- **ED-55** Emphasis with the Standard mark is written as `《《text》》`. Emphasis with an explicit mark is written as one ruby over the whole span whose ruby text is the mark character.
- **ED-49** A literal bar of either width is written as it is. Rules 2 to 4 and ED-48 together ensure that it is never read back as the start of a ruby or as an escape.
- **ED-7** The writer and reader must round-trip: reading the written form of any document permitted by ED-1 to ED-4, ED-47 and ED-48 yields an identical document. This is enforced by property tests (§20.10) that generate documents with bars, double angle brackets and kanji in every position relative to spans.
- **ED-8** A file is rewritten only when its document has been edited. Opening a hand-edited file that uses the half-width bar or bar-less ruby does not modify it until the user changes the document; from then on it is written canonically.

Constructs in the Aozora-style annotation form `［＃…］` are reserved for future features (explicit horizontal-in-vertical, page breaks). Version 0.1 treats them as literal text.

### 5.3 Writing modes

Each text pane is in one of two modes, switched with the 縦 / 横 toggle in the pane header or `Mod+Shift+T`.

| | Horizontal (横書き) | Vertical (縦書き) |
|---|---|---|
| Characters advance | Left to right | Top to bottom |
| Lines advance | Top to bottom | Right to left |
| Pane scrolls | Vertically | Horizontally; the text starts at the right edge |
| Ruby and emphasis side | Above the line | Right of the line |
| Latin letters and digits | Upright | Rotated 90° clockwise, except horizontal-in-vertical runs |

- **ED-9** Switching mode keeps the caret on the same character and scrolls it into view. It does not change the document.
- **ED-10** The mode is remembered per pane. A new pane starts in the project's default mode (project setting, chosen at project creation).
- **ED-11** Font family, font size, line spacing and line length are configured separately for each mode (§5.13), so a writer can, for example, keep Mincho for vertical text and draft horizontally in a Gothic face. Both modes default to Mincho, the face a novel is printed in, so switching direction doesn't change the look of the prose.

### 5.4 Typesetting

*Requirements prefixed `TY`. Milestone M1 unless tagged.*

**Line length and pitch**

- **TY-1** The line length is measured in full-width characters (字詰め). It is either **fixed** at *N* characters or **fit to pane** with an upper limit of *N*. Defaults: vertical — fit to pane, limit 40; horizontal — fit to pane, limit 40. Range 10–80.
- **TY-2** The text block is centred in the pane across the line direction (horizontally for horizontal writing). In vertical writing lines start a fixed margin below the pane header and the block begins at the right edge with a margin.
- **TY-3** The line pitch (行送り) is the font size multiplied by the line-spacing setting (default 1.8 in vertical writing and 2.0 in horizontal, range 1.5–3.0). Horizontal lines stand a little further apart, so ruby over a line keeps clear of the line above it. The pitch is constant: lines do not move apart when ruby or emphasis marks appear.
- **TY-30** Ruby and emphasis marks live in the gap between lines, whose size is the pitch minus one em. They are set at 50% of the base size, raised toward 10 px over smaller text but never past 60% of it, so a reading stays legible on screen; sesame marks take 80% of that (TY-14, TY-17). Whatever the font, they are confined to that gap: if a font's ruby glyphs would extend past the gap (unusual metrics in an imported or fallback font), they are scaled down until they fit. Annotations therefore never touch the neighbouring line, whatever the font.
- **TY-4** Paragraph spacing is zero. Blank lines are real empty paragraphs.
- **TY-5** Text is set solid (ベタ組み) with no justification. Line ends are ragged where proportional or half-width characters occur. Letter spacing is a setting (default 0, range 0–0.2 em).

**Line breaking (禁則処理)**

- **TY-6** Break opportunities follow the Unicode line-breaking algorithm with the Japanese tailoring selected by the strictness setting: **Strict** (default; small kana and the prolonged sound mark may not start a line), **Normal**, **Loose**.
- **TY-7** A line must not start with a character of class *Line-start prohibited* and must not end with a character of class *Line-end prohibited* (Appendix A).
- **TY-8** Characters of class *Inseparable* (`……`, `――`, and similar repeated marks) are not split across lines.
- **TY-9** A violation is resolved by **pushing out** (追い出し): the engine searches backward from the point where the line would overflow for the nearest break that satisfies TY-7 and TY-8, and breaks there, so the offending characters move to the next line together.
- **TY-10** **Hanging punctuation** (ぶら下げ, setting, default on): a character of class *Hanging* (Appendix A) that would start a line is instead allowed to hang up to one full-width character beyond the line end. With the setting off, TY-9 applies.
- **TY-31** **Precedence and termination.** The rules cannot always all be satisfied, so they yield in this order. (1) The first character of a paragraph is exempt from the line-start prohibition: a paragraph may begin with `」`. (2) The backward search of TY-9 is limited to the current line. (3) If the line contains no permitted break at all — a run of opening brackets, or an inseparable run, longer than the line — the line is broken at the overflow point regardless of TY-7 and TY-8. (4) Every line holds at least one grapheme cluster. Line breaking therefore always finishes, in time proportional to the paragraph's length.
- **TY-11** A ruby span is unbreakable: its base and ruby stay on one line, and a span that does not fit at the end of a line moves whole to the next. A reading longer than the line never divides its base: it is compressed along the line to fit, down to half its natural length; beyond that it is cut with an ellipsis, and the full reading appears on hover and in the ruby popover. The one exception is a base that is itself longer than the line. Such a span starts a new line and is laid out as consecutive parts, divided between base characters, with the ruby text apportioned to the parts in proportion to their length and each part's ruby fitted as above. This division is for display only, and the stored reading is untouched.
- **TY-12** Latin words break at spaces. A Latin run longer than a full line is broken at the line end.
- **TY-13** Compressing punctuation to pull a character back (追い込み) and JLREQ-style spacing adjustment between adjacent punctuation are `[Later]`.

**Ruby**

- **TY-14** Ruby text is set at the ruby size of TY-30 (50% of the base font size, raised over small text) in the same family, on the ruby side of the line (above in horizontal writing, right in vertical writing), touching the base.
- **TY-15** Version 0.1 lays out every ruby span as **group ruby**: the ruby text is centred over its base as one unit. If the ruby is shorter, it is centred. If the ruby is longer, it may overhang each neighbouring character by up to one ruby character (half an em of the base, or the raised ruby size of TY-30), following JLREQ; the base's advance grows only by what the neighbours do not take, and the base text is centred under the ruby, so neighbouring characters move apart only by that remainder. A neighbour takes overhang if it is kana (hiragana, katakana, small kana or `ー`), or a full-width bracket, comma or full stop (`、` `。` `，` `．`) on either side. It takes none if it is kanji (Appendix A, so `ヶ` too), another span's base, any other character, or a character carrying an emphasis mark. A character between two long rubies is shared between them so that their texts stay at least half a ruby character apart. Ruby therefore never meets another ruby or a mark. Overhang never crosses a line edge: at the start of a line the ruby starts flush with the line, at the end it ends flush with it, and only the other side may overhang.
- **TY-16** Distributing short ruby with 1-2-1 spacing and per-character (mono) ruby layout are `[Later]`. Mono ruby can already be expressed by giving each base character its own span.

**Emphasis dots**

- **TY-17** Each character of an emphasis span carries one mark, centred on the character on the ruby side, at the ruby size (TY-30). A sesame mark (`﹅` `﹆`) is set smaller, at 80% of it (40% of the base), centred on the same point: its teardrop is as heavy as a stroke of the text at the full size and would read as a character rather than as emphasis. Whitespace and punctuation inside the span carry no mark.
- **TY-18** Ten marks are available — five shapes, each in a filled and an open form:

| Shape | Filled | Open | 日本語 (filled / open) |
|---|---|---|---|
| **Sesame** | `﹅` U+FE45 | `﹆` U+FE46 | 黒ゴマ / 白ゴマ |
| **Dot** | `•` U+2022 | `◦` U+25E6 | 小黒丸 / 小白丸 |
| **Circle** | `●` U+25CF | `○` U+25CB | 黒丸 / 白丸 |
| **Double circle** | `◉` U+25C9 | `◎` U+25CE | 蛇の目 / 二重丸 |
| **Triangle** | `▲` U+25B2 | `△` U+25B3 | 黒三角 / 白三角 |

- **TY-27** **The mark belongs to the span.** Every emphasis span has a mark of its own, so one document can use several. A span's mark is either one of the ten explicit marks, drawn as chosen in both writing modes, or **Standard**, which means "the usual emphasis mark" and is what the emphasis shortcut applies (RB-8). The mark is stored with the text (§5.2) and travels through copy and paste, snapshots and compare.
- **TY-26** Standard is drawn with the mark chosen in settings, separately for each writing mode. The defaults are **filled sesame** in vertical writing and **filled dot** in horizontal writing, the conventional choices for Japanese. The settings control shows each mark over sample text in the relevant writing mode.
- **TY-32** Posting sites offer one kind of emphasis. Marks are free while writing and are converted to what the destination accepts only when text is exported or copied for posting (§13.1, EX-15). Formats without that restriction, such as the planned EPUB export, will carry each span's mark exactly; a Standard span will carry the mark it is drawn with.
- **TY-28** The mark glyph is taken from the editor font when it has one, otherwise from the bundled Noto face of the same class. The two bundled Noto faces must contain all ten glyphs *(verify in M1)*; for any glyph they lack, the engine draws the shape geometrically so that every mark is always available.
- **TY-29** Marks are set upright in both writing modes and are not rotated or mirrored between them.

**Character orientation in vertical writing**

- **TY-19** Each character is set according to its Unicode Vertical_Orientation property (UAX #50), which has four values:

| Value | Typical characters | Treatment |
|---|---|---|
| `U` upright | Kanji, kana, full-width letters and digits | Set upright |
| `R` rotated | Half-width Latin letters, digits and symbols | Rotated 90° clockwise |
| `Tu` transformed, upright fallback | `、` `。` small kana | The font's vertical alternate glyph if it has one; otherwise the ordinary glyph set upright |
| `Tr` transformed, rotated fallback | Brackets, `ー`, `…`, `―`, `〜` | The font's vertical alternate glyph if it has one, set upright; otherwise the ordinary glyph rotated 90° clockwise |

- **TY-20** Vertical alternates come from the OpenType `vert`/`vrt2` features, so `、。` sit in the upper right of their cell, brackets turn, and `ー` and `…` stand vertically. Whether a `Tu` or `Tr` character has an alternate is decided per glyph, after shaping with those features, not per font; only a `Tr` character that came back unchanged is sent down the rotated path.
- **TY-21** **Horizontal-in-vertical** (縦中横, setting, default on): a run of exactly two half-width digits, or `!!`, `!?`, `?!`, that is not adjacent to another half-width alphanumeric, is set upright side by side within one character cell, scaled to fit the cell width. The setting offers "2 digits" (default), "up to 3 digits" and "off". This is a display rule only; nothing is stored in the text.
- **TY-22** A font lacking vertical alternates or vertical metrics is still usable: glyphs are centred in their cell and punctuation is taken from the bundled fallback font. The font picker flags such fonts (§18.3).

**Fallback and special content**

- **TY-23** A character missing from the chosen font is drawn from the fallback chain (§18.6). A character missing from every font is drawn as a box with its code point.
- **TY-24** Emoji are drawn in colour, upright in both modes, each occupying one full-width cell, and count as one character per grapheme cluster. Unlike all other text, emoji runs are shaped and painted by the framework's own text system with the platform's colour emoji font rather than by the text engine, because they need no vertical typesetting and colour-font formats differ between platforms.
- **TY-25** A tab character advances to the next multiple of four full-width characters. Half-width and full-width spaces have their font advance.

### 5.5 Caret, selection and navigation

**Caret.** A thin bar: vertical in horizontal writing, horizontal across the line in vertical writing. It blinks (setting) and stops blinking while typing. At a soft line wrap the caret has an affinity so that `End` followed by typing appends to the line just left.

**Arrow keys are visual**, so they always move in the direction they point:

| Key | Horizontal writing | Vertical writing |
|---|---|---|
| `Left` | Previous character | Next line |
| `Right` | Next character | Previous line |
| `Up` | Previous line | Previous character |
| `Down` | Next line | Next character |
| `Home` / `End` | Start / end of the visual line | Start (top) / end (bottom) of the visual line |
| `Mod+Home` / `Mod+End` | Start / end of the document | Start / end of the document |
| `PageUp` / `PageDown` | One viewport back / forward | One viewport back (rightward) / forward (leftward) |
| Word step | `Mod+Left` / `Mod+Right` | `Mod+Up` / `Mod+Down` |
| Paragraph step | `Mod+Up` / `Mod+Down` | `Mod+Right` / `Mod+Left` |

The table shows the Windows and Linux bindings. macOS follows its own conventions instead: `Option` with the character-direction arrows steps by word, `Option` with the line-direction arrows steps by paragraph, `Cmd` with the character-direction arrows goes to the start or end of the line, and `Cmd` with the line-direction arrows goes to the start or end of the document. On every platform, adding `Shift` to a movement extends the selection.

- **ED-12** Moving between lines keeps the caret's position along the line (the "goal column") until a non-line movement occurs.
- **ED-13** The caret moves by grapheme cluster. A surrogate pair, a variation-selector sequence or an emoji sequence is one step and one deletion.
- **ED-51** The units of editing are grapheme clusters, which are not always the units the shaper produces. Where one shaped glyph covers several graphemes (a Latin ligature such as `fi`), the caret still stops between them: the glyph's extent is divided evenly among its graphemes for caret placement, selection and hit testing.
- **ED-52** A horizontal-in-vertical cell (TY-21) holds two or three digits that remain separately editable. Inside the cell the caret is drawn as a short vertical bar between the digits; the character-direction keys (`Up`/`Down` in vertical writing) step through the digits in reading order, and a click selects the nearer gap. This is the one place where character movement does not follow the arrow's direction on screen.
- **ED-14** Word boundaries come from dictionary-based Japanese word segmentation, so a word step and a double click select a plausible word rather than a whole kana run.
- **ED-15** Mouse: click places the caret; drag selects; `Shift`-click extends; double click selects a word; triple click selects the paragraph. Double-clicking ruby text opens the ruby popover for that span.
- **ED-16** `Mod+A` selects the whole document (in Continuous view, the whole stitched text).
- **ED-17** One selection and one caret per pane. Multiple cursors and rectangular selection are not provided.
- **ED-18** Dragging selected text to move it is `[Later]`.

### 5.6 Scrolling

- **ED-19** In vertical writing the mouse wheel's vertical axis scrolls the text horizontally: wheel down moves forward (leftward). A horizontal wheel or trackpad gesture scrolls naturally. `Shift`+wheel is not needed but is accepted.
- **ED-20** After any caret movement or edit the caret is scrolled into view with a margin of two lines.
- **ED-21** **Typewriter scrolling** (setting, default off; default on in focus mode): the line containing the caret is kept at a fixed position — the vertical centre in horizontal writing, the horizontal centre in vertical writing.
- **ED-22** Scrolling is smooth (pixel-based) and the scrollbar auto-hides. The scroll position of each document is remembered per pane.
- **ED-23** Text zoom (`Mod+=`, `Mod+-`, `Mod+0`) scales the editor font for the pane without changing the setting. Range 50–300%.

### 5.7 Input and IME

*Requirements prefixed `IM`. Milestone M0 (proof) and M1.*

Japanese is typed through an input method editor. Correct IME behaviour is a release gate on every platform.

- **IM-1** The editor implements the platform text-input protocol through the framework's input handler: it reports the selected range, accepts composition text ("marked text"), replaces ranges, and reports rectangles for ranges in the coordinate space the framework asks for (window coordinates in the pinned release).
- **IM-2** Composition text is displayed inline at the caret, in the document's font and writing mode, laid out and line-wrapped like ordinary text. It is underlined with a thin line. When the platform reports which part is being converted, that clause is underlined with a thick line; when it does not, the whole composition has the thin line. In vertical writing the "underline" is drawn on the left side of the line.
- **IM-3** The editor reports the rectangle of the composition's active clause when it is known, otherwise of the whole composition, so the candidate window appears next to the text and does not cover it, in both writing modes.
- **IM-4** Composition is not part of the document until committed. It creates no undo step and does not trigger auto-save, counting, typing assists or convention warnings. Committing is an insertion like any other: it produces one undo step for the committed text, followed by one step for the assists it triggered, if any (TA-14).
- **IM-5** While a composition is active, editor shortcuts are not dispatched; keys go to the IME. Clicking elsewhere, switching panes or losing window focus commits the composition in place.
- **IM-6** Reconversion (再変換) of selected text is supported where the platform offers it `[Later on Linux]`.
- **IM-7** Dead keys, the macOS press-and-hold accent menu and the emoji picker of each platform work.
- **IM-8** **What the input method sees.** During a composition the input handler answers every query — text for a range, selected range, marked range, rectangle for a range, character at a point — against the *composed text*: the document with the composition text in place of the range it replaces. Offsets after the composition therefore shift with it, and they shift back if the composition is cancelled. The document itself is unchanged until commit.
- **IM-9** **Bounded context.** The input method is given the focused document only, never the whole stitched text of a Continuous view. Offsets it receives are UTF-16 offsets within that document's composed text. Moving the caret to another document ends any composition (IM-5) and switches the context.
- **IM-10** A document with a composition in progress is treated as having pending changes for the purposes of §14.3, so it is never reloaded underneath the composition.

The review of this document reported that the Wayland backend of the pinned framework release forwards composition text without the cursor and selection range supplied by the compositor, which is what IM-2 and IM-3 need to identify the active clause. Spike S3 (§24) confirms what each backend delivers. Where the information is dropped by the framework, the plan is to carry a small framework patch and offer it upstream; IM-2 and IM-3 already define the behaviour without it.

**Test matrix (must pass before each release):**

| Platform | Input methods |
|---|---|
| Linux, Wayland | fcitx5 + Mozc, IBus + Mozc on GNOME, KDE Plasma and one wlroots compositor |
| Linux, X11 | fcitx5 + Mozc, IBus + Mozc |
| macOS | Apple Japanese IME, Google Japanese Input |
| Windows | Microsoft IME, Google Japanese Input |

For each: type and convert a sentence; convert clause by clause; cancel a composition; commit with `Enter`; verify candidate-window position in both writing modes; verify the typing assists of §5.8 fire once on commit.

### 5.8 Typing assists

*Requirements prefixed `TA`. Milestone M1. Each group of assists has a setting (§15).*

Assists respond to four kinds of **editor event**: an *insertion* (a typed character, or the text committed by an IME); a *deletion* by `Backspace` or `Delete`; a *paragraph break*; and the *caret leaving a paragraph*. They never act on composition text, pasted text (unless stated) or programmatic changes such as replace-all.

Assists keep a small amount of **assist state** per document, in memory only: which closing brackets are pending (TA-3), which leading spaces were placed by the indentation assist and not yet confirmed by typing (TA-9), and in which paragraph the user has declined the indent (TA-10). This state is discarded when the document is closed or reloaded.

#### 5.8.1 Bracket pairing

Enabled pairs are a setting (Appendix B). The default set is `「」`, `『』`, `（）`, `【】`.

One switch, **Bracket pairing**, turns TA-1 to TA-4 on or off together; with it off, brackets are inserted exactly as typed and nothing is pending. **Wrap selection** (TA-5) is a separate switch beneath it. Changing either switch, or the list of pairs, clears all pending closing brackets.

- **TA-1** **Auto-close.** When an insertion ends with an opening bracket of an enabled pair, and the caret is at the end of the paragraph or the next character is whitespace, a closing bracket or one of `、。！？…`, the matching closing bracket is inserted after the caret. The caret stays between the two.
- **TA-2** **Both typed at once.** When an insertion is exactly an opening bracket followed by its closing bracket (for example an IME commit of `「」`), it is inserted as typed and the caret is placed between them. No extra closing bracket is added.
- **TA-3** **Type-over.** A closing bracket placed by TA-1 or TA-2 is *pending* while the caret stays in the paragraph and no edit occurs outside the pair. Typing that same closing bracket when it is the next character moves the caret past it instead of inserting a second one.
- **TA-4** **Pair delete.** `Backspace` immediately after an opening bracket whose pending closing bracket is the next character deletes both.
- **TA-5** **Wrap selection** (setting, default on). Typing an opening bracket with a non-empty selection in a single paragraph surrounds the selection with the pair and keeps the selection on the inner text.

Examples (`▮` marks the caret):

| Before | Insertion | After |
|---|---|---|
| `彼は言った。▮` | `「` | `彼は言った。「▮」` |
| `▮` | `「」` (one IME commit) | `「▮」` |
| `「こんにちは▮」` (pending) | `」` | `「こんにちは」▮` |
| `「▮」` (pending) | `Backspace` | `▮` |
| `▮こんにちは` | `「` | `「▮こんにちは` (next character is not whitespace or punctuation, so no auto-close) |
| `彼は▮` | `こう言った「` (one IME commit) | `彼はこう言った「▮」` |

#### 5.8.2 Paragraph indentation

Japanese prose paragraphs begin with one full-width space (U+3000), except paragraphs that begin with an opening bracket. The assist is on by default for documents under Manuscript and off elsewhere; each document can override it from the pane menu.

*Indent-suppressing characters* are a setting; the default is the opening bracket of every enabled pair.

- **TA-6** **New paragraph.** `Enter` splits the paragraph. The new paragraph begins with one full-width space and the caret is placed after it — unless the text that moved to the new paragraph already begins with whitespace or an indent-suppressing character, in which case nothing is added.
- **TA-7** **Bracket erases the indent.** When an indent-suppressing character is inserted at the start of a paragraph or directly after its leading full-width space, that leading space is removed. Bracket pairing (TA-1, TA-2) then applies as usual.
- **TA-8** **First character of an empty paragraph.** When the first insertion into an empty paragraph begins with a character that is neither whitespace nor indent-suppressing, a full-width space is inserted before it. This covers the first line of a new document and typing on a blank line.
- **TA-9** **No stray spaces.** When the caret leaves a paragraph whose entire content is the assist's full-width space — by `Enter`, an arrow key, a click or a pane change — that space is removed and the paragraph becomes a true blank line. Pressing `Enter` several times therefore produces blank lines, not lines holding a lone space. The same holds on disk: when a document is saved while the caret is still in such a paragraph, the paragraph is written as blank, so a crash or reload never leaves the space behind.
- **TA-10** `Backspace` directly after the leading full-width space deletes it; the next `Backspace` joins the paragraph to the previous one (at the start of a document in Continuous view it does nothing, CV-4). Deleting the space **declines the indent** for that paragraph: TA-8 does not put it back while the caret stays in the paragraph. Once the caret has left, the paragraph is treated like any other.
- **TA-11** **Format paragraph indentation** is a command for the selection or the whole document: every non-empty paragraph that begins with neither whitespace nor an indent-suppressing character gains a leading full-width space, and every paragraph that begins with a full-width space followed by an indent-suppressing character loses the space. The command reports how many paragraphs changed and is one undo step.
- **TA-12** Pasted text is inserted unchanged by default. The setting "Apply indentation to pasted paragraphs" (default off) applies TA-11 to pasted multi-paragraph text.

Examples (`␣` shows a full-width space, `↵` a paragraph break):

| Before | Action | After |
|---|---|---|
| `␣雨が降っていた。▮` | `Enter` | `␣雨が降っていた。↵␣▮` |
| `␣▮` (new paragraph) | type `「` | `「▮」` |
| `␣▮` (new paragraph) | `Enter` | `↵␣▮` (the first paragraph is now blank) |
| `▮` (empty document) | type `雨` | `␣雨▮` |
| `␣▮こんにちは` | type `「` | `「▮こんにちは` |
| `␣雨が▮降っていた。` | `Enter` | `␣雨が↵␣▮降っていた。` |

#### 5.8.3 Convention warnings

Warnings are advisory marks drawn in the editor. They never change the text by themselves and are never written to disk or export.

- **TA-13** **Full stop before a closing bracket** (setting, default on). A `。` immediately before `」` or `』` is marked with a wavy line in the warning colour. Hovering shows the explanation; the context menu and the quick-fix shortcut (`Mod+.`) offer "Remove 。" and "Remove all in this document"; "Ignore in this project" turns the rule off in project settings. The set of closing brackets the rule watches is a setting.
- **TA-14** **Assists are separately undoable.** All automatic changes caused by one editor event (a closing bracket, an indent space, an erased indent, in any combination) form a single undo step directly after the step for the event itself. One `Mod+Z` undoes the assists together and leaves exactly what the user typed, with the caret where typing alone would have left it; a second undoes the typing. Undoing an assist clears any pending closing bracket it created and declines the indent it added (TA-10). Redo restores the text and the caret but not the pending state.
- **TA-15** The status bar shows the number of warnings in the current document; clicking it moves the caret to the next one.

Further rule-based hints are `[Later]`, each off by default: `！` or `？` not followed by a full-width space mid-sentence; an odd number of `…` or `―`; a paragraph without indentation; half-width alphanumerics in the manuscript; ruby exceeding the limits of one of the project's posting sites. These are manuscript-format conventions, not grammar or spelling checks, which remain out of scope.

#### 5.8.4 Other input behaviour

- **TA-16** `Tab` inserts a full-width space (setting: full-width space, tab character, or nothing).
- **TA-17** `Enter` and `Shift+Enter` both start a new paragraph. There is no soft line break.
- **TA-18** **Paste without assists** (`Mod+Shift+V`) inserts clipboard text with no assist or conversion of any kind.
- **TA-19** Automatic replacement while typing (for example `...` to `……`) is `[Later]` and will be off by default.
- **TA-20** **Typed notation becomes a span** (setting, default on). Many writers type ruby the way posting sites take it. When an inserted `》` completes a ruby or emphasis construct in the current paragraph according to the reading rules of §5.2 — for example `｜鏤刻《るこく》`, `鏤刻《るこく》` after kanji, or `《《強調》》` — the typed notation is replaced by the span it describes. This is an assist like the others: it is its own undo step (TA-14), so one `Mod+Z` returns the literal characters. With the setting off, the characters stay literal text and are escaped on disk (ED-6). Typing over a pending closing bracket (TA-3) is not an insertion and does not trigger the conversion, so a writer who enables the `《》` pair to bracket terms — `魔法《ファイアボール》` as a skill name — keeps literal brackets, which are then escaped on disk and shown as brackets by the sites.

### 5.9 Ruby and emphasis commands

*Requirements prefixed `RB`. Milestone M1.*

**Ruby** — default shortcut `Mod+R`.

- **RB-1** With a selection inside one paragraph, the command opens the **ruby popover** next to the selection (below it in horizontal writing, to its left in vertical writing). The popover is a single-line input with IME enabled. `Enter` applies the ruby to the selection, `Esc` cancels. Focus returns to the editor with the caret after the span.
- **RB-2** If the selection exactly covers an existing ruby span, or there is no selection and the caret is inside or directly beside a ruby span, the popover opens pre-filled with that span's ruby text for editing. Confirming an empty input removes the ruby and keeps the base text.
- **RB-3** With no selection and the caret directly after a run of kanji, the command selects that kanji run back to the nearest non-kanji character and opens the popover for it. With no selection and no kanji before the caret, a brief hint says to select text first.
- **RB-4** A selection that fully contains existing ruby spans replaces them with one new span. A selection that cuts through an existing ruby span, or spans more than one paragraph, disables the command and shows the reason.
- **RB-5** The popover shows a live preview of the base with its ruby, and, when the project lists posting sites (EX-16), an advisory naming any of them whose limits the base or ruby exceeds (Appendix C). With no posting sites listed there is no advisory. The advisory never blocks.
- **RB-6** Typing a space-separated reading with as many parts as the base has characters (for example `とう きょう` for `東京`) offers "Apply per character", creating one span per character `[Later]`.
- **RB-7** Suggesting a reading from a dictionary to pre-fill the popover is `[Later]`.

**Emphasis dots** — default shortcuts `Mod+Shift+R` and `Mod+B`.

- **RB-8** With a selection, the command toggles emphasis. Characters that carry ruby are left out of consideration (ED-2). If every remaining character of the selection is emphasised, whatever the marks, the emphasis is removed. Otherwise every remaining character that is not yet emphasised gets the **Standard** mark, and characters already emphasised keep the mark they have. A selection spanning several paragraphs is handled paragraph by paragraph and is one undo step.
- **RB-9** With no selection and the caret inside an emphasis span, the command removes that span. Otherwise a brief hint says to select text first.
- **RB-11** **Emphasis mark ▸** is a submenu in the Edit menu and the editor context menu listing Standard and the ten marks of TY-18, each drawn over a sample character, with the current span's mark ticked. Choosing an entry gives that mark to the selection — emphasising what is not yet emphasised and changing the mark of what is — or, with no selection, changes the mark of the span containing the caret. Each entry is also a command in the palette ("Emphasis: filled circle") to which a shortcut can be assigned.
- **RB-10** All these commands are in the Edit menu, the editor context menu and the command palette, and their shortcuts are configurable (§16).

### 5.10 Clipboard

- **ED-24** **Copy** and **Cut** place two representations on the clipboard: plain text in canonical notation (§5.2), and a private Ruqoku format carrying the base text and spans.
- **ED-25** **Paste** from the private format restores spans exactly. Paste of plain text from elsewhere parses canonical notation, so ruby copied from a posting site's source arrives as ruby. Line endings are normalised to line feeds; other characters are inserted unchanged.
- **ED-26** **Copy as plain reading text** (context menu) copies base text only, with all ruby and emphasis dropped.
- **ED-27** On Linux the primary selection (middle-click paste) is supported.

### 5.11 Undo and redo

- **ED-28** Each document has its own unlimited undo history for the session, shared by every pane and view showing it. Undo always means "undo the latest step of this document", whichever pane made it. Histories are not persisted across restarts; snapshots (§9) serve long-term recovery.
- **ED-53** Every undo step carries a project-wide sequence number. One user action that changes several documents (a deletion across document boundaries in Continuous view, for instance) is recorded as one step in each affected document, linked as a group.
- **ED-54** A document's undo history is cleared when its text is replaced from outside its own editing: an external reload (AS-11), a snapshot restore, a split or a merge. Those operations have their own way back (the automatic snapshot, or the tree's undo stack).
- **ED-29** Consecutive typing is grouped into one step until a pause of 800 ms, a caret movement, a paragraph break or a different kind of edit. An IME commit is always its own step.
- **ED-30** Span changes (adding, editing or removing ruby and emphasis) are undoable steps. Undo restores the caret and selection as they were before the step.
- **ED-31** `Mod+Z` undoes; `Mod+Shift+Z` redoes (also `Mod+Y` on Windows and Linux).

### 5.12 Find and replace in a document

*Milestone: M2.*

- **ED-32** `Mod+F` opens a find bar in the pane, pre-filled with the selection if it is within one paragraph. Matches are highlighted as the query is typed; the bar shows "3 / 17". `Enter` / `Shift+Enter` (also `F3` / `Shift+F3`) move between matches; `Esc` closes the bar and keeps the caret at the current match.
- **ED-33** `Mod+H` (`Mod+Alt+F` on macOS) adds the replace field with "Replace" and "Replace all". "Replace all" is one undo step.
- **ED-34** Options: match case for Latin text; **fold width** (full-width and half-width forms match each other, default on); **fold kana** (hiragana and katakana match each other, default off); regular expression; search within selection.
- **ED-35** Search runs over base text, so a word matches even when part of it carries ruby. The option "Include ruby text" also matches inside ruby text; such matches are highlighted on the ruby and are skipped by Replace.
- **ED-36** Replacement follows the span rules of §5.1: replacing text strictly inside a span keeps the span; replacing a range that partly overlaps a ruby removes the ruby; replacing a range that partly overlaps emphasis trims it.
- **ED-37** In Continuous view the find bar covers the whole stitched text.

### 5.13 Editor appearance

Settings in this section affect the editor only. They never alter the stored text or anything exported.

| Setting | Per writing mode | Default (vertical / horizontal) | Range |
|---|---|---|---|
| Font family | Yes | Noto Serif JP / Noto Serif JP | Bundled and imported fonts (§18) |
| Font size | Yes | 20 px / 18 px | 10–48 px |
| Line spacing | Yes | 1.8 / 2.0 | 1.5–3.0 |
| Letter spacing | Yes | 0 / 0 | 0–0.2 em |
| Line length | Yes | fit, max 40 / fit, max 40 | 10–80 characters |
| Editor palette | No | Paper (light theme), Dark (dark theme) | §4.11 |
| Caret blink | No | On | — |
| Caret width | No | 2 px | 1–4 px |
| Highlight current line | No | Off | — |
| Show document title above text | No | On | — |

- **ED-38** The document title shown above the text is an editable heading that is not part of the body. In vertical writing it appears as a larger line at the right, before the first line.
- **ED-39** Changing any appearance setting re-lays out open editors immediately and keeps the caret in view.

### 5.14 Display aids

*Milestone: M2.*

- **ED-40** **Invisible characters** (setting, default off): full-width spaces are shown as a faint box, half-width spaces as a faint dot, tabs as a faint arrow, paragraph ends as a faint mark. A separate switch shows only full-width spaces.
- **ED-41** **Dialogue tint** (setting, default off): text between `「` and `」` (and `『』`) is drawn in a secondary ink colour `[Later]`.
- **ED-42** **Manuscript-paper grid** (原稿用紙) behind the text is `[Later]`.

### 5.15 Splitting and merging documents

*Milestone: M2.*

- **ED-43** **Split at caret** (`Mod+K`) ends the current document at the caret and moves the text after it into a new document placed directly after the current one, at the same level. The new document is titled "<original title> 2" (localised) and enters rename mode. The caret goes to the start of the new document.
- **ED-44** **Split with selection as title** (`Mod+Shift+K`) does the same, splitting at the start of the selection and using the selected text (trimmed, at most 60 characters) as the new title. The selected text stays in the body.
- **ED-45** **Merge** joins two or more selected documents, or the current document with the next sibling, into the first in tree order. It is available only when the documents are siblings (same parent) and all are `text` or `folder` items; otherwise the command is disabled with the reason. Bodies are joined with one blank line between them; synopses and notes are joined the same way; keywords are united; label, status and custom fields are taken from the first document. Children of the absorbed documents move to the end of the surviving document's children, keeping their order, so no subtree is ever lost. The absorbed documents, now empty of children, go to the trash.
- **ED-50** A split leaves the original document's children with the original document.
- **ED-46** Before a split or a merge, an automatic snapshot of every affected document is taken (§9). Split and merge are undoable from the tree's undo stack, which restores texts, children and positions.

---

## 6. Structure and planning views

A **container** is any item with children. Each of the three views below shows a container (or a multi-selection, or a collection) and is chosen with the view switch in the pane header or `Mod+1` (Editor / Continuous), `Mod+2` (Cards), `Mod+3` (Outline). The view last used for a container is remembered.

### 6.1 Continuous view

*Requirements prefixed `CV`. Milestone M2.*

The Continuous view stitches the text of several documents into one scrolling, editable text, in tree order. It lets the writer read and revise a chapter — or the whole manuscript — as a whole while it stays stored as separate documents.

```
+--------------------------------------------------------------+
|  <  >  Manuscript / Chapter 1                 [E][C][O]  横  |
|--------------------------------------------------------------|
|                                                              |
|  -- Scene 1 ------------------------------------------------ |
|  　雨が降っていた。                                            |
|  「傘、忘れたの？」                                             |
|                                                              |
|  -- Scene 2 ------------------------------------------------ |
|  　駅までの道は、いつもより長く感じられた。                       |
|                                                              |
|--------------------------------------------------------------|
|  6,412 chars   3 documents   in: Scene 2                     |
+--------------------------------------------------------------+
```

- **CV-1** The view shows the text-bearing members of the subject in the order defined in §3.4: tree order for an item or a selection, with a container's own text before its children's, and collection order for a manual collection. Items of other kinds and empty containers with no text are skipped.
- **CV-2** Between documents a **boundary** is drawn: a hairline with the document's title, in the secondary ink colour, a line's space clear of the text before it and of the title after it. Boundaries are not text; the caret cannot enter them. Settings: show titles (default on), boundary style (line, extra space only). In vertical writing the boundary is a vertical hairline between two lines with the title set vertically.
- **CV-3** Editing works exactly as in the Editor view, and every edit is applied to the document that owns the edited text. Typing assists, ruby and emphasis commands, find and replace, and undo all work.
- **CV-4** Document boundaries are preserved by all edits. `Backspace` at the start of a document and `Delete` at its end do nothing. Deleting or replacing a selection that crosses boundaries removes the selected part of each document but never joins documents; replacement text goes into the first one. Joining is done only by the Merge command (ED-45).
- **CV-5** A selection may cross boundaries for copying and counting. Copied text joins the documents with one blank line.
- **CV-6** A document with no text shows one empty paragraph so the caret can be placed there.
- **CV-7** Undo in Continuous view undoes the step with the highest sequence number (ED-53) among the documents shown, using each document's own history. An edit made to one of those documents in another pane is therefore undone in its proper turn. When the step belongs to a group and every member of the group is still the latest step of its document, the whole group is undone together; otherwise only that one step is. Redo mirrors this.
- **CV-8** The tree highlights the document containing the caret, and the inspector follows it. Clicking a boundary title selects that document in the tree; double-clicking it opens the document alone.
- **CV-9** Clicking a document in the tree while its container is open in Continuous view scrolls to that document instead of leaving the view (setting, default on).
- **CV-10** Split at caret works and inserts a new boundary. Reordering is done in the tree; the view updates in place and keeps the caret on the same text.
- **CV-11** The view is virtualised: only documents near the viewport are laid out. The whole manuscript (target: one million characters across two thousand documents) must open in Continuous view and scroll smoothly (§20.11).

### 6.2 Cards view

*Requirements prefixed `CD`. Milestone M3 (Grid). M4 (Lanes, Freeform).*

Every child of the subject is a **card**. Moving a card moves the manuscript section it represents.

```
+--------------------------------------------------------------------------+
|  <  >  Manuscript / Chapter 1          [E][C][O]   Grid v   Size --o--   |
|--------------------------------------------------------------------------|
|  +---------------------+  +---------------------+  +-------------------+ |
|  |# Scene 1          o |  |# Scene 2          o |  |# Scene 3        o | |
|  |---------------------|  |---------------------|  |-------------------| |
|  | Akira forgets his   |  | The long walk to    |  | (first lines of   | |
|  | umbrella. Mio       |  | the station. First  |  |  the text, greyed)| |
|  | offers hers.        |  | hint of the letter. |  |                   | |
|  |                     |  |                     |  |                   | |
|  | 1,204          Draft|  | 2,184 / 3,000  Draft|  | 310          To do| |
|  +---------------------+  +---------------------+  +-------------------+ |
|--------------------------------------------------------------------------|
|  3 cards   3,698 chars                                                   |
+--------------------------------------------------------------------------+
```

**Card anatomy.** Kind icon and title; the synopsis; a footer with character count (and target when set) and status. The label colours a stripe on the card's leading edge, or tints the whole card (setting). The label's name, after a dot of its colour, and up to five keywords are named in a muted line above the footer; the keywords' colours are shown in the inspector and in lanes, not on the card. An image item shows its picture instead of a synopsis. When the synopsis is empty, the first lines of the document's text are shown greyed as a stand-in; they are not stored as the synopsis.

- **CD-1** Card width (slider), aspect ratio (3:2, 4:3, 1:1, 5:3) and spacing are settings per project. Synopsis text is horizontal in v1.
- **CD-2** Selection: click, `Mod`-click, `Shift`-click, rubber-band drag on empty space, arrow keys. The inspector follows the selection.
- **CD-3** Editing: double click (or `F2`) on a title or synopsis edits it in place. `Enter` on a selected card creates a new card after it. `Delete` moves selected cards to the trash.
- **CD-4** Opening: double-clicking a card's icon, or `Mod+Enter`, opens the item — a container opens as cards of its children, a document opens in the Editor. The breadcrumb in the pane header leads back up.
- **CD-5** Dropping a card onto another card moves it inside that item (making it a container). Cards can be dragged to the tree and tree items can be dragged onto the board.

**Arrangements**

| Arrangement | Layout | Dragging a card |
|---|---|---|
| **Grid** | Cards flow in manuscript order and wrap to the pane width (rows in horizontal reading order; setting to flow right to left for writers who think in vertical order) | Reorders the manuscript |
| **Lanes** | One horizontal lane per value of a chosen field — label, status, a keyword set, or a single-choice custom field. Each lane has the value's colour. Cards are placed in manuscript order along the lanes, each at its own position in sequence, so the lanes read as parallel threads through the story | Along the sequence: reorders the manuscript. To another lane: changes the field's value |
| **Freeform** | Cards sit wherever they are put on an unbounded canvas that pans and zooms | Moves the card only; manuscript order is untouched |

- **CD-6** In Lanes, a card with no value for the field sits in an "Unassigned" lane. With keywords as the field, the user picks which keywords get lanes, and a card with several of them appears in the lane of the first.
- **CD-7** In Freeform, positions are stored per item per container. New cards appear at the next free spot near the last selected card. **"Apply order to manuscript"** reorders the items by position (reading order: top to bottom rows, each left to right, or right to left by setting) after showing a preview. **"Tidy"** snaps cards to a grid without changing their relative arrangement.
- **CD-8** Reordering by drag in Grid and Lanes is undoable from the tree's undo stack.
- **CD-9** When the subject is a collection, the cards are its members: dragging reorders a manual collection and is disabled for a rule-based one. When the subject is a multi-selection, the cards are the selected items in tree order and dragging to reorder is disabled, because the cards may come from different parents; creating a card (CD-3) is disabled too, because a new item would not be among the selected ones. Lanes and Freeform still work. In Grid, cards from more than one parent fall into runs, one per stretch of cards that share a parent, each under a heading with the parent's title, the number of its cards and their characters, so a selection across chapters keeps the chapters' shape; arrow keys move between runs as between rows.

### 6.3 Outline view

*Requirements prefixed `OL`. Milestone M3.*

The Outline shows the subject's descendants as an expandable tree table.

```
+------------------------------------------------------------------------------------+
|  <  >  Manuscript                         [E][C][O]              Columns v         |
|------------------------------------------------------------------------------------|
|  Title and synopsis               | Label     | Status | Chars  | Target | Progress|
|-----------------------------------+-----------+--------+--------+--------+---------|
|  v Chapter 1                      |           | Draft  |  3,698 |        |         |
|      Scene 1                      | * Akira   | Draft  |  1,204 |        |         |
|        Akira forgets his umbrella |           |        |        |        |         |
|      Scene 2                      | * Mio     | Draft  |  2,184 |  3,000 | ###-  73|
|      Scene 3                      | * Akira   | To do  |    310 |  2,500 | #---  12|
|  > Chapter 2                      |           | To do  |      0 |        |         |
|-----------------------------------+-----------+--------+--------+--------+---------|
|  6 items                                               |  3,698 |  5,500 |         |
+------------------------------------------------------------------------------------+
```

**Columns**

| Column | Content | Editable in place |
|---|---|---|
| Title | Icon and title, with the synopsis beneath it (option) | Yes |
| Label | Colour dot and name | Yes (menu) |
| Status | Name | Yes (menu) |
| Keywords | Chips | Yes (popover) |
| Characters | The item's own count | No |
| Total characters | The item plus all descendants | No |
| Target | The document target | Yes |
| Progress | Bar and percentage against the target | No |
| Include in export | Checkbox | Yes |
| Created, Modified | Date and time | No |
| *Each custom field* | By field type (§7.4) | Yes |

- **OL-1** Columns can be shown, hidden, reordered by dragging headers and resized. The configuration is remembered per project.
- **OL-2** Rows can be expanded and collapsed; "Expand all" and "Collapse all" are provided.
- **OL-3** Dragging rows reorders and reparents items, as in the tree.
- **OL-4** Clicking a column header sorts the view by that column; a second click reverses; a third restores manuscript order. Sorting changes the view only, never the manuscript. While sorted, drag reordering is disabled and a banner says so.
- **OL-5** Selecting several rows and editing a cell applies the value to all selected rows.
- **OL-6** A footer row totals the numeric columns, counting every item in the subject exactly once, whether its row is expanded, collapsed or scrolled out of view. For the two character columns the footer shows the same figure — the sum of each item's own characters — because adding up the "Total characters" cells would count a child once for itself and again inside each ancestor.
- **OL-7** `Enter` on a row opens it in the pane (or in the other pane when PN-8 is on); `F2` edits the title.
- **OL-8** The table is virtualised and must stay responsive with two thousand rows.

---

## 7. Metadata

*Requirements prefixed `MD`. Milestone M2 (label, status, keywords, include-in-export). M4 (custom fields).*

### 7.1 Label

One label per item, or none. A label has a name and a colour. It is the primary colour-coding device and appears in the tree, on cards, in the outline and as lanes.

- **MD-1** New projects start with labels 赤 / Red, 橙 / Orange, 黄 / Yellow, 緑 / Green, 青 / Blue, 紫 / Purple (names localised at creation), in muted mid tones that read as categories rather than alarms on both themes; new labels take their colours from the same muted palette. Labels can be added, renamed, recoloured, reordered and deleted in Project settings. Deleting a label clears it from its items after confirmation.
- **MD-2** The field's own title is renamable per project (for example to 視点 "Point of view"), and the new title appears everywhere the field is shown.

### 7.2 Status

One status per item, or none, expressing the revision stage.

- **MD-3** Defaults: 未着手 / To do, 下書き / Draft, 推敲中 / Revising, 完成 / Done. Statuses are managed like labels (MD-1) and the field title is renamable (MD-2).

### 7.3 Keywords

Any number of keywords per item.

- **MD-4** Keywords are project-wide. Each has a name and an automatically assigned colour that can be changed. Keyword colours come from their own palette of greyer tones that no default label uses, so a keyword never reads as a label. Typing in the keyword field suggests existing keywords; a new name creates one.
- **MD-5** Project settings list all keywords with their usage count, and allow rename (applied to all items), merge and delete.

### 7.4 Custom fields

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

### 7.5 Other item properties

- **MD-9** **Include in export** (default on) controls whether the item's own text is included by export and "copy for posting" and counted toward the manuscript total. It does not cascade: turning it off for a folder excludes the folder's own text only. A separate command "Exclude with descendants" sets it on a whole subtree.
- **MD-10** **Created** is stored. **Modified** is derived from the most recent change to the item's files.
- **MD-11** **Document target** — see §10.2.

---

## 8. Collections and search

### 8.1 Collections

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

### 8.2 Project search

*Requirements prefixed `SR`. Milestone M2.*

- **SR-1** `Mod+Shift+F` opens the Search tab. Results appear as the query is typed, grouped by item, each with its match count and one-line excerpts with the match highlighted.
- **SR-2** Scope switches select what is searched: Title, Text, Synopsis, Notes, Keywords (all on by default), and which roots (Manuscript, Research, custom roots; trash off by default).
- **SR-3** Options are those of ED-34 (match case, fold width, fold kana, regular expression) plus "Include ruby text" (ED-35).
- **SR-4** Clicking a result opens the item in the active pane with all matches highlighted and the caret at the clicked match. `F3` continues through matches and on into the next item.
- **SR-5** **Replace in project** replaces across all matched documents after a preview that lists every change, with a checkbox per item. An automatic snapshot of every affected document is taken first. Title, synopsis and notes matches are replaced only if their scope switch is on.
- **SR-6** **Save as collection** turns the current results into a manual collection, or the current query into a rule-based one.
- **SR-7** Search over a one-million-character project returns first results within 100 ms and completes within 500 ms (§20.11).

---

## 9. Snapshots and compare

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

---

## 10. Targets, statistics and writing history

*Requirements prefixed `TG`. Milestone M3.*

### 10.1 Counting

Japanese manuscripts are measured in characters (文字数), not words. The exact rules are in Appendix D. In short:

- **TG-1** One grapheme cluster counts as one character. Ruby text, notation characters and line breaks are never counted.
- **TG-2** The project chooses the **primary count**: *excluding whitespace* (default) or *including whitespace*. The primary count is used for every target, progress bar and history figure. Statistics show both.
- **TG-3** A selection's count replaces the document count in the status bar while the selection exists.
- **TG-4** The **manuscript total** is the sum over all items under Manuscript whose "Include in export" is on.

### 10.2 Targets

| Target | Scope | Set in |
|---|---|---|
| **Manuscript target** | Manuscript total | Project ▸ Targets |
| **Document target** | One document's own text | Inspector, outline, status bar |
| **Session target** | Characters written in the current session | Project ▸ Targets |

- **TG-5** A document target is a single number of characters. Progress is count ÷ target, shown as a bar in the status bar, on the card, in the outline and optionally in the tree. The bar's colour moves from neutral to the accent as it fills and turns to the success colour at 100%. An optional upper limit marks the bar as "over" beyond it (useful for posting-site episode limits).
- **TG-6** The manuscript target may have a **deadline** and a set of **writing days** (days of the week). The application then shows the daily amount needed: remaining characters ÷ remaining writing days, recalculated each day.
- **TG-7** The session target can be fixed, or set to follow the daily amount from TG-6.
- **TG-8** Reaching a target shows a brief, unobtrusive notice once (setting, default on). No sounds.

### 10.3 Sessions and history

- **TG-9** A **session** starts when a project is opened and ends when it is closed. "Reset session" restarts the count by hand. A setting restarts the session automatically when the day changes.
- **TG-10** The **session count** is kept as a ledger of the writer's own text edits, not as a difference between two totals. Each edit made in an editor — typing, an IME commit, deletion, cut, paste — adds the characters it inserted and subtracts the characters it removed. Typing 500 characters and deleting 200 gives 300; cutting a passage and pasting it elsewhere gives zero. Undo and redo reverse and reapply an edit's contribution.
- **TG-15** An edit counts toward the manuscript figure when, at the moment it is made, the document is under Manuscript with "Include in export" on; otherwise it counts toward the "outside the manuscript" figure. Edits to synopses, item notes and titles are not counted at all.
- **TG-16** Everything that changes totals without the writer writing is left out of session and history figures: moving items between roots, trashing and restoring, toggling "Include in export", split and merge, import, snapshot restore, replace-in-project and replace-all, Format paragraph indentation, and external reloads. The manuscript total itself always reflects the current text, so the two can legitimately differ. Text pasted from outside Ruqoku counts as written.
- **TG-11** The application also records gross characters added and gross characters deleted, and active writing time (time with an edit at least every 2 minutes).
- **TG-12** The **day** for history purposes starts at a configurable hour (default 04:00 local time), so writing after midnight belongs to the evening it continues. A session that stays open across a day boundary is recorded as one segment per day; each day receives only the edits made within it.
- **TG-17** History figures are recorded in both count bases (excluding and including whitespace), so changing the project's primary count later re-reads old days correctly instead of mixing units.
- **TG-13** The **Writing history** window shows, per day: net characters in the manuscript, net characters in the body text of documents outside the manuscript (TG-15), gross added, gross deleted, active time, and whether the day's target — as it stood on that day — was met. It offers a bar chart by day, week or month, a calendar heat map, the current and longest streak of writing days, and averages. It can be exported as CSV.
- **TG-14** History is stored in the project (§19.6) so it travels with the project folder.

### 10.4 Statistics popover

Opened from the status bar. Shows for the manuscript, the current document and the selection: characters excluding and including whitespace; paragraphs; **manuscript-paper pages** (原稿用紙換算, 400 characters per page, Appendix D); number of documents; average document length; estimated reading time (setting for characters per minute, default 500); and the three targets with their progress.

---

## 11. Focus mode

*Requirements prefixed `FM`. Milestone M3.*

Focus mode shows only the text.

- **FM-1** `Mod+Shift+Enter` (also `F11` on Windows and Linux) enters focus mode for the active pane's document or continuous subject: the window goes full screen, all chrome disappears, and the text column is centred on a plain backdrop. `Esc` or the same shortcut leaves it and restores the previous window state, with the caret unchanged.
- **FM-2** Focus mode uses the pane's writing mode and can be toggled between vertical and horizontal without leaving.
- **FM-3** Moving the pointer to the screen's bottom edge reveals a slim bar with: document title, character count and targets, writing-mode toggle, an appearance menu that holds the text zoom and the presets, and exit button. It fades after two seconds without pointer movement. The pointer itself hides while typing.
- **FM-4** Appearance is configured separately from the normal editor and saved as named **presets**:

| Property | Options |
|---|---|
| Text colour, paper colour | Any colour |
| Backdrop | A colour, or an image (fit: cover, contain, tile) with adjustable dimming and blur |
| Paper | Width (line length in characters), opacity (0–100%), margins |
| Font, size, line spacing | As §5.13, or "same as editor". On a screen taller than 1000 px (and wider than 1600 px) the size grows with it, to at most 1.6 times, so a large display holds a page rather than a narrow column |
| Typewriter scrolling | On by default |
| Dimming | None, or dim everything except the current paragraph, sentence or line |

- **FM-5** Built-in presets: **紙 / Paper** (dark ink on cream), **夜 / Night** (soft white on near-black), **端末 / Terminal** (green on black), **霞 / Mist** (text on a blurred image backdrop). Users can duplicate, edit and delete presets.
- **FM-6** All editing features work in focus mode: typing assists, ruby and emphasis, find, undo, snapshots, split. The command palette and quick open work and appear as overlays.
- **FM-7** Backdrop images are copied into the application's configuration folder, not into projects.

---

## 12. Research

*Requirements prefixed `RS`. Milestone M4.*

Research items live under Research or a custom root and open in any pane, so reference material can sit beside the manuscript.

### 12.1 Text notes

Ordinary `text` and `folder` items outside Manuscript. They use the same editor (with paragraph indentation off by default), are searchable, can carry snapshots, and are never exported or counted toward the manuscript.

### 12.2 Images

- **RS-1** Supported formats: PNG, JPEG, WebP, GIF (first frame), BMP and SVG.
- **RS-2** Images are added by dropping files on the tree or a pane, by "Import image…", or by pasting an image from the clipboard while the tree has focus. The file is **copied into the project** by default; "Link instead of copy" keeps only a path, and a missing linked file shows a placeholder with a "Locate…" action.
- **RS-3** The image viewer offers fit to pane (default), actual size, zoom by wheel or pinch around the pointer, pan by drag, and rotate in 90° steps (view only).
- **RS-4** An image item has a synopsis and notes like any other item, and its card shows the picture.
- **RS-5** Limits are set on the decoded picture, not only on the file, because a small file can expand to an enormous bitmap. A file over 50 MB, or a picture of more than 100 megapixels, is refused with an explanation. A picture of more than 24 megapixels is decoded at reduced resolution for display, with a note in the viewer and an "Open in system viewer" action for the original. The picture's dimensions are read from the file header before any decoding. One image is decoded at a time; decoded images are released when their pane closes; card thumbnails are generated once and cached in `.ruqoku/cache/`.

### 12.3 Web pages

A web-page item is a **saved copy** of a page, kept inside the project and readable offline. Ruqoku does not embed a live browser (D9): the available embedded web view requires the whole application to run under X11 on Linux, which would degrade Wayland support and Japanese input for every user. A saved copy also survives the page changing or disappearing, which suits research.

- **RS-6** **Add web page…** asks for a URL. Ruqoku downloads the page, extracts its main content (article text, headings, lists, tables, images) with a reader-mode algorithm, removes scripts, styles, forms and trackers, downloads the images that remain, and stores the result in the item.
- **RS-7** The web snapshot viewer renders the saved content natively: readable typography in the interface font, selectable and copyable text, images, and clickable links that open in the system browser. It scrolls vertically and has its own text zoom and in-page find.
- **RS-8** The viewer's header shows the page title, the source URL, the capture date, and the actions **Open original in browser**, **Capture again** (replaces the copy after confirmation) and **Copy URL**.
- **RS-9** If the content cannot be extracted (for example a page built entirely by script), the item is still created as a **bookmark** holding the URL and title, with the notes area ready for the user's own notes and a button to open the page in the browser.
- **RS-10** Text encodings common on Japanese sites (UTF-8, Shift_JIS, EUC-JP, ISO-2022-JP) are detected and decoded correctly.
- **RS-11** Dropping a URL or a browser link onto the tree creates a web-page item and starts the capture.
- **RS-12** Capture limits: 15 MB of HTML, 200 images, 10 MB per image, 100 MB of images per page in total, 30 seconds overall. Captured images are subject to the decoded-size limits of RS-5. Compressed responses are expanded with the same byte limits applied to the expanded size. Exceeding a limit keeps what was fetched and says what was skipped.
- **RS-13** Network behaviour is specified in §22. A capture is the only time Ruqoku contacts the network.

### 12.4 Later

PDF items, audio items with transcription controls, and an optional live web view on platforms where it does not constrain the application are `[Later]`.

---

## 13. Export and copy for posting

*Requirements prefixed `EX`. Milestone M1 (copy for posting and single-document export). M2 (full export dialog).*

Version 0.1 produces plain text only.

### 13.1 Profiles

A **profile** decides how spans are written:

| Profile | Ruby | Emphasis dots | Literal `《` |
|---|---|---|---|
| **カクヨム / Kakuyomu** | `｜base《ruby》` | `《《text》》` for every span, whatever its mark | `｜《` |
| **小説家になろう / Narou** | `｜base《ruby》` | One ruby per character holding the emphasis character of EX-13 (default `・`): `｜字《・》` for each character, whatever the span's mark | `｜《` |
| **Plain, readings in parentheses** | `base（ruby）` | Dropped (text kept) | `《` |
| **Plain, no readings** | Base text only | Dropped (text kept) | `《` |

Details of each site's notation and limits are in Appendix C.

- **EX-13** The character the Narou profile writes as each per-character ruby is a project setting: the middle dot `・` (default) or any of the ten marks of TY-18.
- **EX-15** **Marks are converted only on the way out.** By default both site profiles turn every emphasis span, Standard or explicit, into the site's own emphasis as shown in the table; the manuscript keeps its marks. The project setting **"Keep explicit marks when posting"** (default off) instead writes spans with an explicit mark as one ruby per character holding that mark (`｜強《●》｜調《●》`), which both sites display as the chosen mark above each character. Standard spans are unaffected by the setting.
- **EX-16** **No profile is the project's default.** A writer may post to both sites, to one, or to none. The project instead records its **posting sites**: any of カクヨム and 小説家になろう, or neither (the initial state). The list never restricts anything. It decides only which site limits are mentioned while writing (RB-5) and which entries come first in the copy chooser (EX-1).

### 13.2 Copy for posting

The fastest path for a web-novel author: finish an episode, copy, paste into the site's editor.

- **EX-1** **Copy for posting** (`Mod+Shift+C`) opens a small chooser at the caret listing the four profiles, the project's posting sites first, with the profile last used in this project highlighted. `Enter` or a click converts the subject to that profile and places it on the clipboard as plain text; `Esc` cancels. Copying for the same site again is therefore `Mod+Shift+C`, `Enter`. The subject is the active pane's document; for a container, the stitched text of its descendants; in the tree, the selection.
- **EX-2** Each profile is also a command of its own ("Copy for カクヨム", "Copy for 小説家になろう", "Copy as plain text with readings", "Copy as plain text") in the menus and the palette, with no chooser, and can be given a shortcut. A confirmation notice reports the character count and the profile ("Copied 3,214 characters for カクヨム").
- **EX-3** Before copying, the text is checked against the profile's rules (Appendix C). Problems — a ruby too long for the site, a character the site does not accept in ruby, a construct the site would read differently from Ruqoku, text that looks shorter or longer than the site's limits — are listed in the notice with "Show" links that jump to each place. The copy still happens. Length checks are estimates: each site counts in its own way, and its own counter is the authority.
- **EX-4** When a subject contains several documents, they are taken in the order of §3.4 (so a manual collection is copied in its own order) and joined by the project's **stitch separator** (EX-8).

### 13.3 Export to files

- **EX-5** **Export…** (`Mod+Shift+E`) opens a dialog with:

| Option | Choices | Default |
|---|---|---|
| Scope | Whole manuscript; the tree selection; the current document; a collection | Whole manuscript |
| Profile | §13.1 | The profile last used in this project |
| Split into files | One file; one file per top-level item of the scope; one file per item at depth 2; one file per document | One file per top-level item |
| File names | Template with `{n}` (sequence number, zero-padded), `{title}`, `{parent}` | `{n}_{title}.txt` |
| Titles | Omit; write each file's title as its first line; write every document's title | Omit |
| Stitch separator | See EX-8 | Project setting |
| Line endings | LF, CRLF | LF (CRLF on Windows) |
| Encoding | UTF-8, UTF-8 with BOM | UTF-8 |

  The top level of a scope is the manuscript's children, or the selected items or the current document themselves; a root selected in the tree is like the whole manuscript, its children the top level. An item above the level files are cut at makes a file of its own text only, so a chapter's own text comes before its episodes'. A file's title is that of the item it is cut at (for one file of the whole manuscript, the project title), and `{parent}` is the title above it. `{n}` has as many digits as the number of files, and at least two; files that would have the same name get a number after it, and a name too long for file systems is shortened. A title is a line of its own, followed by a blank line. Export does not write into the project's folder. Collections join the scopes with M4.

- **EX-6** Items with "Include in export" off are skipped. Empty documents are skipped. Research is never exported.
- **EX-7** The dialog lists the files it will write, shows the opening lines of the chosen one as they will be written, and shows a summary before writing (number of files, total characters, problems found by the profile check) and, after writing, offers to open the destination folder. Existing files are overwritten only after confirmation.
- **EX-8** The **stitch separator** placed between consecutive documents within one output is a project setting: *N* blank lines (default 1), or a custom line such as `＊＊＊` surrounded by blank lines.
- **EX-9** Export never changes the project. Editor fonts, sizes, writing mode and all display aids have no effect on output.

### 13.4 Later

EPUB, PDF with vertical layout, DOCX, Aozora Bunko format, Shift_JIS output, and per-item foreword and afterword fields (前書き, 後書き) are `[Later]`.

### 13.5 Import

*Milestone: M2.*

- **EX-10** **Import text files…** creates one `text` item per selected `.txt` file, titled with the file name. UTF-8, UTF-16 and Shift_JIS are detected. Canonical notation, half-width bars and bar-less kanji ruby are recognised (§5.2).
- **EX-14** The import dialog asks where the text comes from, because the sites' notations differ: **Ruqoku or カクヨム** (the rules of §5.2, default) or **小説家になろう**, which reads bar-less `《》` after kanji as ruby only when its content is hiragana or katakana, additionally reads kana in parentheses directly after kanji as ruby, and reads a bar directly before an opening parenthesis as an escape, the inverse of what the Narou profile writes (Appendix C). Text exported with the Narou profile and imported with this option comes back as the same document, apart from the emphasis character (EX-12).
- **EX-11** An option splits one file into several documents at a separator: a line matching a chosen pattern (for example lines starting with `第` and ending with `話`, or a line of `＊`) becomes the title of a new document. A separator line with no letters or digits, such as `＊＊＊`, is not a title: its document is numbered after the file as a split names one (ED-43), and is left out when empty.
- **EX-12** Per-character mark ruby comes in as emphasis. A ruby that is exactly one of the ten marks of TY-18 always becomes emphasis with that mark, by the ordinary reading rules (§5.2, rule 7). In addition, when the import option "Read middle-dot ruby as emphasis" is on (default on), a run of consecutive single characters each carrying a ruby of exactly `・` becomes one emphasis span with the Standard mark.

---

## 14. Auto-save and data safety

*Requirements prefixed `AS`. Milestone M1 (AS-1 to AS-8, AS-14 and AS-17). M2 (AS-9 to AS-13, AS-15 and AS-16).*

### 14.1 Saving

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

### 14.2 Crash recovery

- **AS-9** On a panic or fatal error the application attempts an emergency write of every buffer with pending changes into `.ruqoku/recovery/` inside the project, then exits.
- **AS-10** On the next open, recovery files newer than their documents are offered in a dialog that lists each document, shows the recovered and the on-disk text side by side, and offers "Use recovered text" (the on-disk text is first saved as an automatic snapshot) and "Discard". From M4 the side-by-side display is the compare view of §9.

### 14.3 Changes made outside Ruqoku

Because a project is plain files, they may change underneath the application: a `git pull`, another editor, a file-sync tool.

- **AS-11** The project folder is watched. External changes are not acted on one event at a time: Ruqoku waits until the folder has been quiet for one second (and, in a git repository, until no git lock file is present), then rescans what changed as one batch. A checkout that rewrites hundreds of files is therefore seen once, in its final state.
- **AS-18** After a batch, a document with no pending changes whose file changed reloads silently, keeping the caret as near as possible to its place; its undo history is cleared (ED-54). A document with a composition in progress counts as having pending changes (IM-10).
- **AS-19** Ruqoku remembers, for every file it has loaded or written, the size, modification time and content hash it last saw. Immediately before each write it checks the file on disk against that record; a mismatch means someone else wrote the file, and AS-12 applies instead of the write. A program that writes between that check and the rename can still be overwritten; this remaining window is a documented limit of working on plain files without a shared lock.
- **AS-20** Repairs made while loading or rescanning (§19.8) exist in memory only. Nothing is written to disk because of a repair until the user edits the repaired item or chooses "Save repairs" in the load report, so a half-finished external update is never frozen into the files.
- **AS-12** When a file is modified externally while the document has pending changes, or between a load and the next write, Ruqoku does not overwrite it. The user chooses "Keep mine" (the external version is saved as an automatic snapshot), "Use theirs" (mine is saved as an automatic snapshot), or "Compare".
- **AS-13** Item folders added, removed or changed externally are reflected in the tree. An item whose parent is missing or whose metadata is unreadable is placed in a folder **Recovered (復元された項目)** under Research rather than dropped (§19.8).

### 14.4 Single writer

- **AS-14** Opening a project creates a lock file naming the host, process and time. The file is created with the operating system's exclusive-create operation, so two instances starting at the same moment cannot both succeed. A second instance opening the same project is refused. A lock whose process no longer exists on the same host is treated as stale and replaced; a lock from another host is reported, with "Open anyway" available after an explicit warning.

### 14.5 Operations that touch several files

Split, merge, restoring a snapshot, emptying the trash, deleting a label or custom field, and rebalancing order keys each change more than one file. Atomic replacement of single files does not make such an operation safe: a crash halfway through a split could leave the text in neither document.

- **AS-15** **Create before destroy.** Every multi-file operation is ordered so that new content is durably written before any existing content is shortened or removed. A crash at any point can therefore duplicate text but never lose it.
- **AS-16** **Operation journal.** Before starting, the operation writes a small record to `.ruqoku/journal/` naming the operation, the items involved and its steps, and removes the record when finished. Each step is idempotent. On the next open, a leftover record is completed if the new content is fully present and rolled back otherwise, and the load report says which. The journal holds item IDs and step names only, never text.

Failure-injection tests stop each multi-file operation after every step and assert that reopening the project yields either the state before or the state after, with no text lost.

### 14.6 What is not provided

Version 0.1 has no backup, sync or version-control feature of its own. The format is deliberately suitable for the user's own tools: the project folder can be copied, placed in a synchronised folder, or put under git. The generated `.gitignore` (§19.2) excludes machine-local state.

---

## 15. Settings

*Milestone: M1 for the settings needed by M1 features; each later feature adds its own.*

Settings open with `Mod+,` as a page with a searchable list of categories. Changes apply immediately; there is no "Apply" button. Every setting has a "Reset to default" action.

While `settings.toml` cannot be read, the defaults apply and the page shows why. Changes apply until the application quits but are not saved, so the file is never overwritten.

**Scopes**

| Scope | Stored in | Examples |
|---|---|---|
| **Application** | The user's configuration folder (§19.9) | Language, theme, fonts, typing assists, shortcuts, focus-mode presets |
| **Project** | `project.ruqoku` in the project folder | Labels, statuses, custom fields, targets, counting, export profile, default writing mode |
| **Workspace** | `.ruqoku/` in the project folder (machine-local) | Pane layout, sidebar widths, outline columns, caret positions |

A project may override the application's typing-assist settings ("Use application defaults" is on by default).

**Catalogue**

| Category | Setting | Default |
|---|---|---|
| **General** | Interface language | System language if Japanese, otherwise English |
| | Reopen last project on launch | On |
| | Accent colour | Blue |
| | Theme | Follow system |
| **Editor** | Vertical: font, size, line spacing, letter spacing, line length | §5.13 |
| | Horizontal: font, size, line spacing, letter spacing, line length | §5.13 |
| | Editor palette (light theme, dark theme) | Paper, Dark |
| | Caret blink; caret width | On; 2 px |
| | Highlight current line | Off |
| | Show document title above text | On |
| | Typewriter scrolling | Off |
| | Invisible characters; show full-width spaces only | Off; Off |
| **Typesetting** | Line-breaking strictness | Strict |
| | Hanging punctuation | On |
| | Horizontal-in-vertical | 2 digits |
| | Standard emphasis mark (vertical, horizontal) — ten choices, TY-18, TY-26 | Filled sesame, Filled dot |
| **Typing assists** | Bracket pairing (auto-close, type-over, pair delete; TA-1 to TA-4) | On |
| | Bracket pairs | `「」『』（）【】` |
| | Wrap selection with brackets (TA-5) | On |
| | Convert typed notation to ruby and emphasis (TA-20) | On |
| | Indent new paragraphs with a full-width space | On under Manuscript, off elsewhere |
| | Indent-suppressing characters | Opening brackets of enabled pairs |
| | Apply indentation to pasted paragraphs | Off |
| | Warn about `。` before a closing bracket | On |
| | Closing brackets watched by that warning | `」』` |
| | `Tab` inserts | Full-width space |
| **Structure views** | Continuous view: show titles; boundary style | On; Line |
| | Tree click scrolls within Continuous view | On |
| | Tree: label display (icon, row tint); trailing badge | Icon; None |
| | Cards: label display (stripe, tint); grid direction | Stripe; Left to right |
| **Snapshots** | Automatic snapshot at first edit of the day | Off |
| | Automatic snapshots kept per document | 20 |
| **Targets** | Notify when a target is reached | On |
| | Day starts at | 04:00 |
| | Restart session when the day changes | Off |
| | Reading speed for estimates | 500 characters per minute |
| **Focus mode** | Presets; default preset | Paper |
| **Fonts** | Imported fonts (list, add, remove) | — |
| **Keyboard** | Shortcut editor (§16.3) | — |
| **Project** | Title, author | — |
| | Default writing mode | Chosen at creation |
| | Primary count | Excluding whitespace |
| | Posting sites (EX-16) | None |
| | Keep explicit marks when posting (EX-15) | Off |
| | Stitch separator | One blank line |
| | Narou emphasis character (EX-13) | `・` |
| | Labels, statuses, keywords, custom fields | §7 |
| | Targets | §10.2 |

---

## 16. Keyboard shortcuts

*Milestone: M1 for the default keymap. M2 for the shortcut editor.*

### 16.1 Principles

- Every command can be run from the keyboard and appears in the command palette.
- Every shortcut is configurable. Defaults follow each platform's conventions.
- Shortcuts are scoped to a context (global, tree, editor, cards, outline, compare view). The same keys may do different things in different contexts.

### 16.2 Default keymap

| Command | Context | Windows / Linux | macOS |
|---|---|---|---|
| New document | Global | `Ctrl+N` | `Cmd+N` |
| New folder | Global | `Ctrl+Shift+N` | `Cmd+Shift+N` |
| Open project | Global | `Ctrl+O` | `Cmd+O` |
| Save now | Global | `Ctrl+S` | `Cmd+S` |
| Settings | Global | `Ctrl+,` | `Cmd+,` |
| Command palette | Global | `Ctrl+Shift+P` | `Cmd+Shift+P` |
| Quick open | Global | `Ctrl+P` | `Cmd+P` |
| Find in project | Global | `Ctrl+Shift+F` | `Cmd+Shift+F` |
| Toggle tree | Global | `Ctrl+Shift+L` | `Cmd+Shift+L` |
| Toggle inspector | Global | `Ctrl+Shift+I` | `Cmd+Shift+I` |
| Focus mode | Global | `Ctrl+Shift+Enter`, `F11` | `Cmd+Shift+Enter` |
| View: Editor / Continuous | Pane | `Ctrl+1` | `Cmd+1` |
| View: Cards | Pane | `Ctrl+2` | `Cmd+2` |
| View: Outline | Pane | `Ctrl+3` | `Cmd+3` |
| Toggle vertical / horizontal | Pane | `Ctrl+Shift+T` | `Cmd+Shift+T` |
| Split pane right | Pane | `Ctrl+\` | `Cmd+\` |
| Split pane down | Pane | `Ctrl+Shift+\` | `Cmd+Shift+\` |
| Close pane | Pane | `Ctrl+W` | `Cmd+W` |
| Focus pane in direction | Global | `Ctrl+Alt+Arrow` | `Cmd+Option+Arrow` |
| Back / forward in pane | Pane | `Alt+Left` / `Alt+Right` | `Cmd+[` / `Cmd+]` |
| Previous / next document | Pane | `Alt+PageUp` / `Alt+PageDown` | `Option+PageUp` / `Option+PageDown` |
| Undo / redo | Editor, tree | `Ctrl+Z` / `Ctrl+Shift+Z`, `Ctrl+Y` | `Cmd+Z` / `Cmd+Shift+Z` |
| Cut / copy / paste | Editor | `Ctrl+X` / `Ctrl+C` / `Ctrl+V` | `Cmd+X` / `Cmd+C` / `Cmd+V` |
| Paste without assists | Editor | `Ctrl+Shift+V` | `Cmd+Shift+V` |
| Select all | Editor | `Ctrl+A` | `Cmd+A` |
| **Ruby** | Editor | `Ctrl+R` | `Cmd+R` |
| **Emphasis dots** | Editor | `Ctrl+Shift+R`, `Ctrl+B` | `Cmd+Shift+R`, `Cmd+B` |
| Quick fix for warning at caret | Editor | `Ctrl+.` | `Cmd+.` |
| Find | Editor | `Ctrl+F` | `Cmd+F` |
| Replace | Editor | `Ctrl+H` | `Cmd+Option+F` |
| Find next / previous | Editor | `F3` / `Shift+F3` | `Cmd+G` / `Cmd+Shift+G` |
| Text zoom in / out / reset | Editor | `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | `Cmd+=` / `Cmd+-` / `Cmd+0` |
| Take snapshot | Editor, tree | `Ctrl+Shift+S` | `Cmd+Shift+S` |
| Split at caret | Editor | `Ctrl+K` | `Cmd+K` |
| Split with selection as title | Editor | `Ctrl+Shift+K` | `Cmd+Shift+K` |
| Merge with next | Editor, tree | `Ctrl+Shift+M` | `Cmd+Shift+M` |
| Copy for posting | Editor, tree | `Ctrl+Shift+C` | `Cmd+Shift+C` |
| Export | Global | `Ctrl+Shift+E` | `Cmd+Shift+E` |
| Rename | Tree, cards, outline | `F2` | `F2` |
| Move item up / down | Tree | `Ctrl+Up` / `Ctrl+Down` | `Cmd+Up` / `Cmd+Down` |
| Indent / outdent item | Tree | `Ctrl+Right` / `Ctrl+Left` | `Cmd+Right` / `Cmd+Left` |
| Move to trash | Tree, cards, outline | `Delete` | `Cmd+Backspace` |
| Next / previous change | Compare | `F7` / `Shift+F7` | `F7` / `Shift+F7` |

Caret movement keys are listed in §5.5.

### 16.3 Shortcut editor

- **SH-20** Settings ▸ Keyboard lists every command with its context and current shortcuts, searchable by command name (in either language) or by pressing a key combination.
- **SH-21** A shortcut is changed by selecting the command and pressing the new keys. A command may have several shortcuts. A conflict within the same context is shown before it is accepted, with the choice to reassign or cancel.

  A command is listed once for each context its keys are in, so a caret movement appears for each writing mode. A new shortcut is recorded as one key press with its modifiers, and `Esc` cancels the recording; sequences of key presses are written in `keymap.toml`. While `keymap.toml` cannot be read, the editor shows why and changes nothing, so the file is never overwritten.

- **SH-22** Each command, and the whole keymap, can be reset to defaults.
- **SH-23** User bindings are stored as overrides in `keymap.toml` (§19.9); defaults stay in the application, so new commands in later versions get their defaults automatically.
- **SH-24** Changing a shortcut updates menus, tooltips and the palette at once.

---

## 17. Internationalization

*Requirements prefixed `IN`. Milestone M1.*

- **IN-1** The interface is fully available in **English** and **Japanese**. No user-visible string is hard-coded; all go through the translation catalogue, including error messages, default item names and template content.
- **IN-2** The initial language is Japanese when the operating system's preferred language is Japanese, otherwise English. The language can be changed in Settings and takes effect immediately without restarting.
- **IN-3** Japanese interface text follows Japanese conventions: full-width punctuation, no space before units, terms from §2. English text uses sentence case.
- **IN-4** Dates, times and numbers are formatted for the interface language (for example `2026年11月11日` and `November 11, 2026`; `48,220字` and `48,220 chars`).
- **IN-5** Layouts tolerate the length difference between the languages: no truncated labels at the minimum window size in either language.
- **IN-6** Translation files are YAML, one key per string with both languages side by side, checked by a test that fails when a key lacks either language.
- **IN-7** Default names stored in a project (labels, statuses, template folders) are written in the interface language at the moment of creation and are ordinary user data afterwards; switching language does not rename them.
- **IN-8** The catalogue structure allows further languages to be added without code changes. Right-to-left interface languages are not planned.

---

## 18. Fonts

*Requirements prefixed `FN`. Milestone M1 (bundled fonts, selection). M2 (imported fonts, system fonts).*

### 18.1 Rule

The manuscript editor can use three kinds of font: **bundled fonts**, **imported fonts** and **system fonts** installed on the computer (D11). In every case the text engine reads glyph tables directly from the font *file* to do vertical layout, so a font is usable only if Ruqoku can read its file. Bundled fonts look identical on all three platforms; imported and system fonts depend on the machine.

Font and size settings affect the editor only, never export (EX-9).

### 18.2 Bundled fonts

All bundled fonts come from Google Fonts under the SIL Open Font License 1.1, which permits redistribution with the application. Each font's licence text ships beside it.

| Family | Style | Weights bundled | Role |
|---|---|---|---|
| **Noto Serif JP** | Mincho | Regular, Bold | Default for both writing modes; fallback for all serif faces |
| **Noto Sans JP** | Gothic | Regular, Bold | Interface CJK face; final fallback |
| **Shippori Mincho** | Mincho, literary | Regular | Choice |
| **Zen Old Mincho** | Mincho, old style | Regular | Choice |
| **BIZ UDMincho** | Mincho, high legibility | Regular | Choice |
| **BIZ UDGothic** | Gothic, high legibility | Regular | Choice |
| **Zen Maru Gothic** | Rounded Gothic | Regular | Choice |
| **Klee One** | Textbook (教科書体) style | Regular | Choice |
| **Noto Color Emoji** | Emoji | — | Linux builds only, used when the system has no colour emoji font. macOS and Windows use the system emoji font (TY-24) |

- **FN-1** Bundled fonts are static single-face files (not variable fonts), so the text engine and the renderer always agree on the exact glyph outlines and metrics.
- **FN-2** Every bundled text font must pass the vertical-writing checks of FN-6 with no warnings; this is verified by an automated test.
- **FN-3** The total size of bundled fonts is budgeted at 70 MB uncompressed. If the list above exceeds the budget, families are dropped from the bottom of the "Choice" rows first *(verify actual sizes in M1)*.

### 18.3 Imported fonts

- **FN-4** Settings ▸ Fonts ▸ **Add font…** accepts `.ttf`, `.otf`, `.ttc` and `.otc` files. The file is copied into the application's font folder (§19.9), so the font keeps working if the original moves. For a collection file the user picks which faces to add.
- **FN-5** Imported fonts appear in the editor's font menus beside bundled fonts, marked as imported, each with a preview line of Japanese text in both writing modes. An imported font can be removed; documents using it fall back to the default with a notice.
- **FN-6** On import, and when a system font is first selected, the font is validated and the result shown:

| Check | If it fails |
|---|---|
| The file parses and contains outlines | The import is refused |
| Coverage of hiragana, katakana and the JIS level-1 kanji | Warning: "Missing characters will be drawn in the fallback font" |
| Vertical alternates (`vert` or `vrt2`) | Warning: "Punctuation and brackets will use the fallback font in vertical writing" |
| Vertical metrics (`vmtx`) | Note: "Glyphs will be centred in vertical writing" |
| A variable font | Note: "The instance matching the chosen style will be used" (FN-14); for an imported file with no matching named instance, the default instance |

- **FN-7** Fonts are loaded at startup and on import without restarting. A font file that has become unreadable is skipped with a notice and does not prevent startup.
- **FN-8** Downloading additional font families from within the application is `[Later]`.

### 18.4 System fonts

- **FN-11** The editor's font menus have three sections — **Bundled**, **Imported** and **System** — with a search field. The System section lists the font families installed on the computer, found through the operating system's font catalogue (fontconfig on Linux, Core Text on macOS, DirectWrite on Windows), each with its styles.
- **FN-12** By default the System section shows only families that cover Japanese (hiragana, katakana and the JIS level-1 kanji); a switch shows all families. The list is built in the background after launch and refreshed when the settings page is opened, so fonts installed while Ruqoku is running appear without a restart.
- **FN-13** Choosing a system font makes Ruqoku read the font's file from where it is installed. The file is **never copied** into the project or the application's folders — system fonts are often licensed for that computer only — and the setting stores the family and style names, not a path. The face is then registered under a private name and verified exactly like a bundled font (AR-10), so the same installed font cannot be confused with another version.
- **FN-14** System fonts commonly live in collection files holding several faces, and some are variable fonts. Ruqoku extracts the chosen face from its collection, and for a variable font uses the named instance matching the chosen style (weight). Both cases are covered by spike S1.
- **FN-15** A system font whose file cannot be read — some platforms keep certain fonts where applications cannot open them — is shown greyed in the list with the reason, and cannot be selected.
- **FN-16** If a selected system font is missing at the next launch (uninstalled, or the settings were carried to another computer), the editor falls back to the bundled default for that writing mode and says so once. The stored choice is kept, so the font comes back into use when it is installed again.
- **FN-17** Only the fonts actually selected are loaded. Listing the catalogue reads names and coverage, not whole files, and font files are memory-mapped rather than read into memory.

### 18.5 Interface font

- **FN-9** The interface uses the operating system's UI font for Latin text. For Japanese text it prefers bundled **Noto Sans JP**, so that kanji are always drawn with Japanese glyph forms regardless of the system's locale and font configuration (a system set to another CJK locale would otherwise substitute different regional forms).
- **FN-10** The interface font is not user-configurable in v1. Interface scale follows the operating system's display scaling, with an additional zoom setting `[Later]`.

### 18.6 Fallback chain

For a character missing from the selected editor font: (1) the bundled Noto face of the same class (serif or sans); (2) the other bundled Noto face; (3) a missing-glyph box showing the code point. Emoji are recognised before this chain and handled as described in TY-24. System fonts are used only when the writer selects one; they are never brought in as automatic fallback, so the same document always falls back the same way on every computer.

---

## 19. Project storage format

*Requirements prefixed `PF`. Milestone M1. Format version 1.*

### 19.1 Principles

- A project is a **folder**. Everything is a UTF-8 text file (no byte-order mark, line feeds) or an imported asset.
- **One folder per item.** Changing one item touches only that item's files, which keeps version-control diffs small and makes damage local.
- **Body text files contain nothing but the body**, in the canonical notation of §5.2. They can be opened in any editor and, for ordinary text, pasted into カクヨム as they are.
- File and folder names inside a project are ASCII identifiers, never titles, so Japanese titles cannot cause path-encoding, normalisation or length problems on any platform, and renaming an item never renames a file.
- Machine-local state lives apart from the story and is excluded from version control.

### 19.2 Layout

```
My Novel/                              project folder (any name)
├── project.ruqoku                     project manifest (TOML)
├── collections.toml                   collections (§8.1)
├── .gitignore                         generated; contains ".ruqoku/"
├── items/
│   ├── 01JCG8M3E7A4QX2T9K5W6B8RZD/    one folder per item, named by item ID
│   │   ├── item.toml                  title, kind, position, metadata
│   │   ├── text.txt                   body text                 (folder, text)
│   │   ├── synopsis.txt               synopsis                  (optional)
│   │   ├── notes.txt                  notes                     (optional)
│   │   ├── asset.png                  the image                 (image)
│   │   ├── page.html                  saved page content        (webpage)
│   │   ├── assets/                    images of the saved page  (webpage)
│   │   └── snapshots/
│   │       ├── 01JCGB2K8R….txt        snapshot body, named by snapshot ID
│   │       └── 01JCGB2K8R….toml       snapshot description
│   └── ...
├── history/
│   └── 2026-11.jsonl                  writing history, one file per month
└── .ruqoku/                           machine-local state (not versioned)
    ├── workspace.json                 window, panes, sidebars, carets, scroll, last-used profile
    ├── lock                           single-writer lock
    ├── journal/                       records of multi-file operations in progress (§14.5)
    ├── cache/                         counts, thumbnails
    └── recovery/                      emergency writes (§14.2)
```

- **PF-1** A folder is a Ruqoku project if and only if it contains `project.ruqoku`.
- **PF-2** Files that are empty by nature are omitted: an item with no synopsis has no `synopsis.txt`.
- **PF-3** Unknown files and folders inside a project are left untouched, so users may keep their own files (a README, a `.git` folder) beside the project's.

### 19.3 Item IDs

- **PF-4** An item ID is a ULID: 26 characters of Crockford base-32, time-ordered, generated when the item is created and never changed. It is the name of the item's folder and the way every other file refers to the item.

### 19.4 `project.ruqoku`

```toml
format = 1                       # storage format version
id = "01JCG8K0Q3ZV4N7M2T5X8B6YHD"
title = "鏤刻の街"
author = "作者名"
created = 2026-11-11T09:00:00Z
app_version = "1.0.0"            # last version that wrote the project

[writing]
default_mode = "vertical"        # "vertical" | "horizontal"
primary_count = "no_whitespace"  # "no_whitespace" | "all"

[assists]                        # present only when the project overrides app defaults
use_app_defaults = true

[posting]
sites = ["kakuyomu", "narou"]    # any of "kakuyomu", "narou"; may be empty (EX-16)
keep_explicit_marks = false      # EX-15
narou_emphasis = "・"            # per-character ruby written by the Narou profile (EX-13)

[export]
separator_blank_lines = 1
separator_line = ""              # e.g. "＊＊＊"; empty means blank lines only

[targets]
manuscript = 120000
deadline = 2027-03-31
writing_days = ["mon", "tue", "wed", "thu", "fri", "sat"]
session = 2000                   # or "daily" to follow the deadline calculation

[fields]
label_title = "ラベル"
status_title = "ステータス"

[[labels]]
id = "lbl-01"
name = "アキラ視点"
color = "#B8464E"

[[statuses]]
id = "st-01"
name = "下書き"

[[keywords]]
id = "kw-01"
name = "回想"
color = "#6E7F96"

[[custom_fields]]
id = "cf-01"
name = "作中日付"
type = "date"                    # "text" | "number" | "date" | "checkbox" | "choice"

[[custom_fields]]
id = "cf-02"
name = "場所"
type = "choice"
options = [
  { id = "opt-01", name = "京都", color = "#8E6FD8" },
  { id = "opt-02", name = "東京" },
]

[roots]                          # IDs of the fixed roots
manuscript = "01JCG8K0Q4AAAAAAAAAAAAAAAA"
research   = "01JCG8K0Q4BBBBBBBBBBBBBBBB"
trash      = "01JCG8K0Q4CCCCCCCCCCCCCCCC"
```

Labels, statuses, keywords and options are referenced by their `id`, so renaming one never touches item files.

### 19.5 `item.toml`

```toml
id = "01JCG8M3E7A4QX2T9K5W6B8RZD"
kind = "text"                    # "root" | "folder" | "text" | "image" | "webpage"
title = "第一話　邂逅"
parent = "01JCG8M1P2RRRRRRRRRRRRRRRR"
order = "a3"                     # position among siblings (see PF-5)
created = 2026-11-11T09:30:15Z
include_in_export = true

label = "lbl-01"
status = "st-01"
keywords = ["kw-01"]
indent_assist = "default"        # "default" | "on" | "off"

[target]
chars = 3000
max_chars = 6000                 # optional upper limit

[custom]
cf-01 = 1998-07-21
cf-02 = "opt-01"

[card.01JCG8M1P2RRRRRRRRRRRRRRRR]  # freeform position within a given container
x = 120.0
y = 340.0

[trash]                          # present only while the item is in the trash
from_parent = "01JCG8M1P2RRRRRRRRRRRRRRRR"
from_order = "a3"
deleted = 2026-11-20T21:14:03Z

[image]                          # image items
file = "asset.png"               # or: link = "/absolute/path/to/file.png"

[webpage]                        # webpage items
url = "https://example.com/article"
page_title = "記事タイトル"
captured = 2026-11-12T03:11:45Z
bookmark_only = false
```

- **PF-5** `order` is a **fractional index**: a non-empty string over the alphabet `0-9A-Za-z`, compared in byte order, that does not end in `0` (so a key always exists between any two different keys). Moving an item between two siblings assigns it a key strictly between theirs, so an ordinary move rewrites exactly one `item.toml`.
- **PF-19** The siblings of one parent are **rebalanced** — given fresh, evenly spaced keys — in two cases: when a new key would exceed 32 characters, and when no key lies strictly between the two neighbours because their keys are equal (PF-13). Rebalancing is a multi-file operation (§14.5) and is the only time a move rewrites more than one file.
- **PF-6** The tree is defined entirely by `parent` and `order` in the item files. There is no separate tree file to fall out of step.
- **PF-7** `modified` is not stored. It is derived from the newest file-system modification time among `text.txt`, `synopsis.txt`, `notes.txt` and `item.toml`; snapshots, assets and anything under `.ruqoku/` do not count. Editing text therefore never rewrites `item.toml`. The cost is that file times are not the author's edit times: a fresh clone or a copied folder makes every item look modified at the moment of copying, which affects "Recently edited" and date-based rules until the items are next edited. The project owner accepted this for v1 (§26, Q13).
- **PF-8** Unknown keys in any TOML file are preserved when the file is rewritten, so a project written by a newer version is not damaged by an older one within the same format version.

### 19.6 Snapshots, history, collections

- **PF-18** A snapshot has its own ULID, which names its two files, so snapshots taken within the same second never collide. The body is written first and the description second. A body without a description is shown as an untitled snapshot dated from its ID; a description without a body is ignored.

**Snapshot description** (`snapshots/<snapshot ID>.toml`):

```toml
taken = 2026-11-11T09:30:15Z
kind = "manual"                  # "manual" | "auto"
title = "書き直し前"
reason = ""                      # for auto: "restore" | "split" | "merge" | "replace" | "format" | "conflict" | "daily" | "recovery"
chars = 2184
```

**History** (`history/YYYY-MM.jsonl`) — one JSON object per line. Each line describes one **segment**: the part of one session that falls within one history day (TG-12). Figures are pairs, `[excluding whitespace, including whitespace]` (TG-17).

```json
{"session":"01JCH0…","day":"2026-11-11","start":"2026-11-11T12:02:10Z","end":"2026-11-11T14:40:55Z","active_s":5820,"manuscript_net":[1204,1260],"other_net":[310,322],"added":[1630,1702],"deleted":[426,442],"manuscript_total":[48220,50114],"day_target":2000}
```

- The file is named for the month of `day`. `day_target` is the session or daily target in force during the segment, or absent.
- The file is **append-only**. A line is appended every 5 minutes while a segment is active and when it ends; a later line with the same `session` and `day` supersedes earlier ones. Appending is the one exception to AS-4: a line is written with a single write call and flushed.
- On reading, a final line that is incomplete or not valid JSON (a crash during the append) is ignored, and the file is repaired by truncating it at the next write. Unknown fields are ignored.

**Collections** (`collections.toml`):

```toml
[[collection]]
id = "col-01"
name = "回想シーン"
color = "#5B8DEF"
type = "manual"
items = ["01JCG8M3E7A4QX2T9K5W6B8RZD", "01JCG8N0…"]

[[collection]]
id = "col-02"
name = "未完成"
type = "rules"
match = "all"                    # "all" | "any"
rules = [
  { field = "status", op = "is_not", value = "st-04" },
  { field = "location", op = "inside", value = "01JCG8K0Q4AAAAAAAAAAAAAAAA" },
]
```

### 19.7 Format versioning

- **PF-9** `format` in `project.ruqoku` is an integer. A version of Ruqoku opens projects of its own format version and older.
- **PF-10** Opening an older format migrates it after copying the whole project (excluding `.ruqoku/`) to a sibling folder named `<project> (format N backup)`, and tells the user where the copy is.
- **PF-11** Opening a newer format is refused with a message naming the version of Ruqoku that wrote it.

### 19.8 Robustness on load

- **PF-12** Loading never fails as a whole because of one bad item. An unreadable `item.toml` is reported and its folder shown under **Recovered** with whatever text files it has.
- **PF-13** A cycle in `parent` references is broken at the newest item, which moves to **Recovered**. Duplicate `order` keys are tolerated; ties are broken by ID, and the duplicates are resolved by rebalancing the next time an item is placed between them (PF-19).
- **PF-16** Further structural faults are repaired the same way, in memory (AS-20): a fixed root missing from `items/` is recreated empty; an item whose folder name differs from the `id` in its `item.toml` is loaded under the folder name; an item whose parent cannot hold it (an image under Manuscript, a child of an image or web page) moves to **Recovered**; an item whose `parent` does not exist moves to **Recovered**.
- **PF-17** Symbolic links, junctions and other redirections inside `items/` are not followed. An item folder or file that is one is treated as unreadable and reported (SP-6).
- **PF-14** Body text that is not valid UTF-8 is opened read-only with invalid bytes shown as replacement characters, and the file is not rewritten unless the user confirms.
- **PF-15** A summary of everything repaired on load is shown once and written to the log.

### 19.9 Application folders

| Purpose | Linux | macOS | Windows |
|---|---|---|---|
| Configuration: `settings.toml`, `keymap.toml`, `fonts/`, `focus/` (presets and backdrops) | `$XDG_CONFIG_HOME/ruqoku/` | `~/Library/Application Support/Ruqoku/` | `%APPDATA%\Ruqoku\` |
| State: `recent.json`, window state | `$XDG_STATE_HOME/ruqoku/` | same as configuration | `%LOCALAPPDATA%\Ruqoku\` |
| Logs | `$XDG_STATE_HOME/ruqoku/logs/` | `~/Library/Logs/Ruqoku/` | `%LOCALAPPDATA%\Ruqoku\logs\` |
| Cache | `$XDG_CACHE_HOME/ruqoku/` | `~/Library/Caches/Ruqoku/` | `%LOCALAPPDATA%\Ruqoku\cache\` |

---

## 20. Technical architecture

*Requirements prefixed `AR`.*

### 20.1 Stack

| Concern | Choice | Notes |
|---|---|---|
| Language | Rust, 2024 edition | Minimum toolchain is whatever the pinned GPUI Kit release requires (1.100 at the time of writing) |
| UI runtime | **GPUI**, through **GPUI Kit** | `gpui-kit` 0.13.0 at the time of writing; it pins a matching GPUI snapshot. The exact version is fixed in M0 and upgraded deliberately |
| Components | GPUI Kit's component library | Dock (pane splits and side docks), tree, virtual list, data table, title bar, menus and context menus, dialogs, popovers, command list, settings page, inputs, sliders, colour picker, date picker, charts, notifications, HTML text view, tooltips |
| Manuscript text layout | **Ruqoku text engine** (§20.3) | Custom, because the framework lays out horizontal text only |
| Shaping | HarfRust | OpenType shaping including vertical direction and the `vert`/`vrt2` features |
| Font parsing | Skrifa / read-fonts | Metrics, vertical metrics, coverage, outlines |
| Font rewriting | write-fonts or equivalent | Private family names, extracting a face from a collection, pinning a variable instance (AR-10) |
| System font catalogue | A font-enumeration library over each platform's catalogue | Family and style names, file path and face index for system fonts (§18.4) |
| Segmentation and properties | ICU4X | Grapheme, word and line segmentation with Japanese tailoring; Vertical_Orientation data |
| Text storage | A rope | One per document |
| Serialisation | TOML through a format-preserving editor (keeps unknown keys, PF-8); JSON for history and workspace state | |
| File watching | `notify` | |
| Difference engine | A Myers-family diff library | Paragraph alignment, then graphemes |
| Web capture | A blocking HTTP client with rustls, a readability extractor, an allow-list HTML sanitiser, `encoding_rs` with charset detection | Only used for §12.3 |
| Translations | `rust-i18n` | The version GPUI Kit's own catalogue requires |
| Logging | `tracing` with a rotating file sink | |
| Tests | Property tests, snapshot tests, benchmarks (§20.10) | |

- **AR-1** Named libraries are candidates. M0 confirms each for maintenance status and licence compatibility (§20.13) and records the pinned versions in `Cargo.lock` and a short dependency note.
- **AR-2** GPUI and GPUI Kit are pre-1.0 and change between releases. Ruqoku depends on one pinned release at a time; upgrades are separate, tested changes.

### 20.2 Repository layout

```
ruqoku/
├── Cargo.toml                 workspace
├── crates/
│   ├── ruqoku-core/           model, notation, assists, project store, counting, search, diff, export, history
│   ├── ruqoku-text/           text engine: fonts, itemising, shaping, line breaking, ruby, layout, hit testing
│   ├── ruqoku-editor/         the editor component: element, input handler, selection, painting, scrolling
│   ├── ruqoku-ui/             shell: workspace, panes, tree, cards, outline, inspector, settings, dialogs
│   └── ruqoku/                the binary: startup, command line, platform glue, packaging metadata
├── assets/                    fonts, icons, locales, project templates
├── docs/
├── references/                inspiration images; listed in .gitignore, never committed
├── IDEA.md
└── SPEC.md
```

- **AR-3** Dependencies point one way: `core` ← `text` ← `editor` ← `ui` ← `ruqoku`. `ruqoku-core` and `ruqoku-text` do not depend on GPUI, so the document model, typing assists, notation, storage and layout are tested headlessly and quickly.
- **AR-4** Typing assists are pure functions in `ruqoku-core`: given a document state, the assist state and an editor event (insertion, deletion, paragraph break, caret leaving a paragraph; §5.8), they return the edits to apply and the new assist state. The tables of examples in §5.8 are their test cases.

### 20.3 Text engine

The engine turns a paragraph (base text plus spans) into positioned glyphs, in an axis-neutral coordinate system, and answers geometry questions about it.

```
 paragraph text + spans + style
            |
   1. itemise      split into runs by font (after fallback), orientation
            |      (upright / sideways / horizontal-in-vertical) and span
   2. shape        glyph IDs, advances and offsets per run
            |
   3. measure      inline size of every cluster; ruby spans measured as units
            |
   4. break        break opportunities + line-breaking rules -> lines
            |
   5. position     glyphs, ruby, emphasis marks, decorations in (inline, block)
            |
   6. map          (inline, block) -> (x, y) for the writing mode
            v
     ParagraphLayout  -->  paint, hit testing, caret and selection geometry
```

**Coordinates.** Layout is computed with an *inline* axis (along the line) and a *block* axis (across lines). Only the last step knows the writing mode:

| | Inline axis maps to | Block axis maps to |
|---|---|---|
| Horizontal | x, increasing rightward | y, increasing downward |
| Vertical | y, increasing downward | x, decreasing leftward from the right edge |

All logic for line breaking, ruby, hit testing and selection is therefore written once.

**1. Itemise.** Each grapheme cluster is assigned (a) a font by walking the fallback chain until one covers it; (b) an orientation — in vertical mode from Vertical_Orientation, with horizontal-in-vertical runs detected by TY-21; always upright in horizontal mode; (c) its span, if any. Adjacent clusters with equal assignments form a run.

**2. Shape.** Upright runs in vertical mode are shaped top-to-bottom with vertical alternates enabled, giving vertical advances and origins from the font's vertical metrics (or synthesised: advance of one em, glyph centred, when the font has none). Sideways runs and horizontal-in-vertical runs are shaped left-to-right like horizontal text. Horizontal mode shapes everything left-to-right. Ruby text is shaped as its own run at half size in the paragraph's mode.

**3. Measure.** Every cluster gets an inline advance. A ruby span becomes one unbreakable unit whose advance is the larger of its base and its ruby, less whatever overhang its neighbours take (TY-15). A horizontal-in-vertical run becomes one unit of one em; if its natural width exceeds one em it is set at a proportionally smaller size.

**4. Break.** Break opportunities come from the line segmenter at the configured strictness. The engine fills lines greedily to the line length, then applies TY-7 to TY-12. The result is a list of lines, each a range of the paragraph.

**5. Position.** For each line the engine emits glyph positions on the line's centre (vertical) or baseline (horizontal); ruby glyphs offset to the ruby side; emphasis marks per character; and decoration geometry (composition underlines, warning marks, selection and find highlights are computed on demand from ranges).

**6. Map.** Coordinates are converted for the writing mode and the paragraph's position in the document.

**Outputs and queries**

- `ParagraphLayout`: lines, glyph runs, a cluster table mapping text offsets to inline positions, ruby boxes.
- *Offset to rectangle* (caret and IME rectangles), *point to offset* (clicks, with ruby boxes hit-testing to their span), *range to rectangles* (selection, highlights), *line navigation* (move by line keeping the goal position).

**Caching and scale**

- **AR-5** A paragraph's layout is cached and reused until its text, spans, style or line length changes. An edit re-lays out only the edited paragraph. Subsequent paragraphs shift without being re-laid out.
- **AR-6** The document view keeps, per paragraph, its block extent (number of lines) in a balanced tree that answers "which paragraph is at this scroll offset" and "what is the total extent" in logarithmic time. Paragraphs not yet laid out use an estimate (character count ÷ line length, rounded up), which is exact for pure full-width text, and are corrected when laid out; corrections above the viewport adjust the scroll offset so the visible text does not jump.
- **AR-7** Only paragraphs intersecting the viewport, plus a margin of one viewport each side, are laid out and painted. A background task pre-computes layouts further out while idle.
- **AR-8** Shaping results are cached per (font face, size, direction, feature set, text run), so ordinary typing reshapes only the run being typed in, and switching writing mode can never reuse glyphs shaped for the other direction. Caches are bounded: least-recently-used entries are evicted beyond a fixed memory budget.
- **AR-39** **Long paragraphs.** Viewport virtualisation works between paragraphs, so a single very long paragraph (pasted text with no line breaks, for instance) needs its own protection. Shaping is done in segments of bounded length cut at safe boundaries (places where no shaping interaction is possible, such as between two full-width characters), so an edit reshapes one segment. Line breaking restarts at the line containing the edit and stops as soon as a line break falls where it did before. The budgets of §20.11 include a 20,000-character single paragraph; beyond 100,000 characters in one paragraph the editor stays correct but the budgets are no longer promised, and this limit is documented.
- **AR-9** The Continuous view is the same document view fed by several buffers in sequence, with boundary decorations between them. It adds no second layout path.

### 20.4 Painting through GPUI

The editor is a custom GPUI element. In the paint phase it issues, for the visible paragraphs: background quads for selection and highlights; glyphs; ruby and emphasis glyphs; decoration lines; the caret.

- **AR-10** **Font identity.** Each font file is registered with the framework's text system at startup and also parsed by the text engine. The engine shapes with the file's glyph IDs and asks the framework to paint those IDs, which is only correct if the framework resolves to *that exact file*. The framework selects fonts by family name and style, not by a handle to the registered bytes, so a different version of the same family installed on the system (or imported earlier) could be chosen instead and the glyph IDs would then be wrong. Ruqoku therefore does not rely on names it does not control:
  - Before registration, each face is given a **private family name** unique to its file — derived from the file's content hash and face index — by rewriting the name table of the in-memory copy. No system font can share it.
  - The font registry maps (file hash, face index, variation instance) to the private name and to the framework's font ID.
  - After registration, and on every start, the registry **verifies** each face: for a fixed sample of glyph IDs it compares the advance the framework reports with the advance the engine reads from the file. A face that fails is not used in the editor and is reported.
  - A face that lives in a collection file is first extracted into a standalone font, and a variable font is pinned to one instance, before renaming and registration (FN-14).
  This is why the editor uses only fonts whose file Ruqoku can read (D11), why bundled fonts are static single-face files (FN-1), and how system fonts can be used safely: once read, a system font is just another file with a private name.
- **AR-11** **Upright glyphs** — kanji, kana, full-width forms, vertical alternates, ruby, emphasis marks, horizontal-in-vertical runs — are painted with the framework's glyph-painting call, which takes a baseline origin, a font, a glyph ID, a size and a colour. This is the great majority of all glyphs in a Japanese manuscript, and it uses the framework's own rasteriser and glyph atlas.
- **AR-12** **Sideways glyphs** — half-width Latin and digits in vertical mode — need a 90° rotation. The framework's public glyph call takes no transform at the time of writing *(verify against the pinned release in M0)*. M0 chooses among:

| Strategy | Description | Trade-off |
|---|---|---|
| **A. Pre-rotated coverage images** (planned default) | Ruqoku rasterises the rotated glyph outline itself, tints it with the text colour, caches it keyed by font, glyph, size, scale factor and colour, and paints it as an image | No framework changes. Rendering of rotated Latin differs slightly from the platform's text rendering |
| **B. Transform on the glyph call** | Contribute an optional transform to the framework's glyph painting (its sprite primitive already carries one internally) | Best quality and simplest code, but depends on upstream acceptance or carrying a patch |
| **C. Vector paths** | Paint rotated outlines as filled paths | No cache needed; lower quality at small sizes |
| **D. Upright only** (fallback) | Set Latin upright, one character per cell | Always possible; poor for long Latin words |

- **AR-13** Emoji runs are shaped by the framework's own text system and painted with its colour-glyph call (TY-24). The engine treats each emoji cluster as an upright one-em unit.
- **AR-14** Painting must not allocate per glyph in the steady state, and a frame showing 4,000 glyphs must fit the frame budget of §20.11.

### 20.5 Editor component and input

- **AR-15** The editor entity implements the framework's input-handler interface (IM-1). The framework addresses text in UTF-16 units; the editor converts between UTF-16 offsets and its own offsets within the focused document's composed text (IM-8, IM-9). Because the context is one document, conversion cost is bounded by the document, not the manuscript; a per-paragraph table of UTF-16 lengths keeps it logarithmic.
- **AR-16** Composition state is held beside the buffer, not in it: `{ replaced range in document, marked text, selected sub-range if reported }`. One function produces the composed text view used by both layout (which tags marked text for underlining) and the input handler, so the two can never disagree. Commit converts the composition into a real insertion and delivers one insertion event to the typing assists. Cancel discards the state and restores the original offsets.
- **AR-17** Key handling uses the framework's action and key-context system: every command is a named action; contexts are `Editor`, `Editor && vertical`, `Editor && composing`, `Tree`, `Cards`, `Outline`, `Compare`. Vertical mode rebinding of arrow keys (§5.5) is done by context, not by conditionals in handlers.
- **AR-18** The user keymap (§16.3) is loaded on top of the defaults by building key bindings from action names; unknown action names and unparsable keys are reported in Settings, never cause a panic, and never remove a default.
- **AR-19** Synopsis, notes, card text, titles and all dialog inputs use the component library's standard inputs (horizontal). The custom editor is used only where Japanese typesetting matters.

### 20.6 Application state

```
App (global)
├── Settings            application settings, observed by every view
├── FontRegistry        bundled + imported fonts; shared by text engine and text system
├── Keymap              defaults + user overrides
└── Project             one open project
    ├── ItemStore       all items, the tree index, metadata; emits change events
    ├── BufferStore     open document buffers (shared by panes), dirty tracking
    ├── SaveQueue       debounced atomic writes on a background thread
    ├── Watcher         external-change detection
    ├── Counts          per-item counts, totals, session and history figures
    ├── Collections     manual lists and rule evaluation
    └── Workspace       panes -> (subject, view, history), sidebars, focus
            └── views: Editor, Continuous, Cards, Outline, Image, WebSnapshot,
                       Tree, CollectionsPanel, SearchPanel, Inspector
```

- **AR-20** State lives in entities; views observe entities and re-render on change. No view owns project data. An edit made anywhere (editor, card, outline cell, inspector) goes through `ItemStore` or `BufferStore`, and every view showing that data updates.
- **AR-21** The UI thread never performs file or network I/O and never runs a search, a diff or a whole-project count. Those run on the background executor and deliver results back as updates; long ones are cancellable and superseded by newer requests.
- **AR-22** At project open, `item.toml` files are read first and the tree is shown; body texts are then loaded in the background, the visible document first. Counts appear as they are computed and are cached in `.ruqoku/cache/` keyed by file size and modification time.

### 20.7 Persistence

- **AR-23** All writes go through `SaveQueue`, which coalesces repeated writes to the same file, performs the pre-write check of AS-19 and the commit steps of AS-4 and AS-17, and runs multi-file operations under the journal of AS-16. The platform-specific commit code sits behind one small interface so that tests can inject a failure at every step.
- **AR-24** The watcher ignores changes caused by Ruqoku's own writes by remembering the size, modification time and content hash of what it last wrote.
- **AR-25** The body of a document is serialised from the buffer on the background thread from an immutable snapshot of the rope and spans, so typing is never blocked by a save.

### 20.8 Search

- **AR-26** Project search scans the in-memory texts directly. A novel is a few megabytes, so no index is kept in v1.
- **AR-27** Width and kana folding are implemented by searching a normalised shadow of each text with an offset map back to the original, so matches highlight the right characters.
- **AR-28** Regular expressions use a linear-time engine, so a pathological pattern cannot hang the application.

### 20.9 Errors and logging

- **AR-29** Recoverable errors (a file that cannot be read, a font that fails to parse, a capture that times out) are shown to the user in plain language with the affected item and an action, and are logged.
- **AR-30** A panic in a background task is caught, logged and reported as a failed operation. A panic on the UI thread triggers AS-9.
- **AR-31** Logs rotate at 5 MB and keep five files. They contain item IDs, sizes and timings, never manuscript text, titles or URLs (SP-4).

### 20.10 Testing

| Layer | Method |
|---|---|
| Notation | Property tests: any generated document writes and reads back identically (ED-7); any text reads without panicking; fuzzing of the reader |
| Typing assists | Table-driven tests from §5.8, plus property tests that an assist followed by its undo restores the previous state |
| Counting, export profiles, fractional ordering, rules | Unit tests with fixed fixtures, including Appendix C cases |
| Text engine | Golden tests: the positioned-glyph output for a corpus of paragraphs (punctuation at line edges, ruby longer and shorter than its base, each of the ten emphasis marks, mixed Latin, emoji, horizontal-in-vertical) is compared with stored results for both modes. Image comparison tests render the same corpus with bundled fonts and compare against approved images |
| Editor | Scenario tests through the input-handler interface: composition, commit, cancel, assists on commit, undo grouping, caret movement in both modes |
| Shell | Headless window tests from the component library's test support: open a project, create and move items, split panes, switch language |
| Storage | Round-trip of whole projects; injected failures at every commit step of a write (AS-17) and after every step of each multi-file operation (AS-15, AS-16); corrupt and partial projects (PF-12 to PF-17); external-change scenarios including a simulated checkout that rewrites many files (AS-11, AS-18 to AS-20); order-key allocation under repeated prepend, append, same-gap insertion and duplicate keys (PF-5, PF-19) |
| Spans | Table-driven tests for every row of "How edits affect spans" (§5.1), in both writing modes and across document boundaries in Continuous view |
| Undo | Scenario tests for per-document histories, grouped steps and Continuous-view ordering (ED-28, ED-53, ED-54, CV-7), including the same document edited in two panes |
| Accounting | Ledger tests for session and history figures across every operation listed in TG-16, a session that crosses a day boundary, and a truncated history file |
| Performance | Benchmarks for the budgets of §20.11, run in CI with regression thresholds |
| IME | The manual matrix of §5.7, run before each release, with a written checklist |

- **AR-32** Continuous integration builds and tests on Linux, macOS and Windows for every change.

### 20.11 Performance budgets

Reference machine: a four-core laptop from 2019 with integrated graphics and an SSD.

| Measure | Budget | Conditions |
|---|---|---|
| Key press to painted frame | ≤ 16 ms at the 95th percentile; never above 33 ms | 20,000-character document, either mode |
| Key press to painted frame, long paragraph | Same | One 20,000-character paragraph, edits at its start, middle and end (AR-39) |
| First layout with cold caches | ≤ 50 ms for the visible lines | Opening a 20,000-character document after launch |
| Composition update to painted frame | ≤ 16 ms at the 95th percentile | Same |
| Scrolling | Display refresh rate; no frame above 33 ms | Continuous view over 1,000,000 characters |
| Launch to start screen | ≤ 1.0 s | Warm file cache |
| Open project to first editable document | ≤ 1.5 s | 1,000,000 characters in 2,000 items |
| Open a document | ≤ 100 ms | 20,000 characters |
| Switch writing mode | ≤ 150 ms | 20,000 characters |
| Project search | First results ≤ 100 ms; complete ≤ 500 ms | 1,000,000 characters |
| Tree, cards, outline interaction | ≤ 16 ms per frame | 2,000 items |
| Memory | ≤ 400 MB | 1,000,000-character project, all bundled fonts loaded |
| Idle CPU | No repaint except caret blink | Window focused, no input |

### 20.12 Packaging and distribution

| Platform | Artefacts | Integration |
|---|---|---|
| Linux | `.tar.gz`, AppImage, an AUR package (source and binary). Flatpak `[Later]` | Desktop entry `ruqoku.desktop` with `StartupWMClass=ruqoku`, matching the window's app ID `ruqoku`, which every package keeps, icon, MIME type `application/x-ruqoku-project` for `project.ruqoku` |
| macOS | Universal application bundle in a `.dmg`, signed and notarised when a developer identity is available | File association for `project.ruqoku` |
| Windows | Per-user installer (no administrator rights) and a portable `.zip` | File association, Start menu entry |

- **AR-33** Releases are built by CI from a version tag. Fonts, locale files, icons and templates are embedded in or shipped beside the binary so the application runs without network access.
- **AR-34** There is no automatic update in v1. Help ▸ About shows the version and a link to the releases page.

### 20.13 Licensing

- **AR-35** Ruqoku is free software under a copyleft licence (D4). The licence is **GPL-3.0-or-later**.
- **AR-36** Every dependency must have a licence compatible with that choice (for example MIT, BSD, ISC, Zlib, Apache-2.0, MPL-2.0, Unicode). GPUI and GPUI Kit are Apache-2.0, which is compatible with GPL version 3 but not version 2; the licence must therefore not be "GPL-2.0". A licence check runs in CI.
- **AR-37** Bundled fonts are distributed under the SIL Open Font License alongside the program, each with its licence and copyright notice; the About dialog lists them.
- **AR-38** No source code is copied from other writing applications. The images in `references/` are inspiration only; they are never committed, shipped or reproduced.

---

## 21. Accessibility

*Requirements prefixed `AC`. Milestone M5 for the audit; individual items land with their features.*

- **AC-1** Every function is reachable from the keyboard. Focus is always visible. Focus order follows visual order.
- **AC-2** Text and essential icons meet WCAG 2.1 AA contrast in every theme and editor palette.
- **AC-3** Colour is never the only carrier of meaning: labels show their name on hover and in the inspector; comparison marks use underline and strike-through; warnings use a wavy line and a status-bar count.
- **AC-4** Shell controls expose roles, names and states to assistive technology through the component library's accessibility support.
- **AC-5** The manuscript editor exposes itself as a multi-line text field with its text, selection and caret position. Screen-reader navigation of vertical text and spoken ruby are `[Later]` and are tracked as a known limitation.
- **AC-6** Motion respects the system's reduced-motion preference. Nothing flashes.
- **AC-7** Pointer targets are at least 24 × 24 logical pixels.
- **AC-8** The interface and the editor scale with the system's display scaling; editor text scales independently to 300% (ED-23).
- **AC-9** A notice that goes by itself stays once the pointer moves onto the notices, and goes a few seconds after the pointer leaves them, a key is pressed or the document is edited, which covers text from an input method. A pointer that is already resting where a notice appears does not hold it.

---

## 22. Security and privacy

*Requirements prefixed `SP`.*

- **SP-1** Ruqoku collects nothing. There is no telemetry, analytics, crash upload, account or licence check, and no network access at startup or in the background.
- **SP-2** The only network activity is capturing a web page (§12.3), started by an explicit user action for a URL the user supplied. Requests use HTTPS where the URL allows, follow at most five redirects, send no cookies and no referrer, identify as `Ruqoku/<version>` with no user or machine information, and execute no scripts.
- **SP-3** Saved pages are sanitised with an allow-list: structural and text elements, tables, images and links only. Scripts, styles, frames, forms, embedded objects and event attributes are removed. Image sources are rewritten to the local copies.
- **SP-8** Viewing a saved page makes no network request, and this does not depend on the page file being trustworthy: a project may come from someone else, and `page.html` can be edited by hand. The page is sanitised again every time it is loaded, and the viewer's image loader can read only files inside the item's own `assets/` folder — it has no network loader at all. SVG images, in saved pages and as image items, are rendered with external references and scripts disabled.
- **SP-4** Logs and error reports contain no manuscript text, titles, synopses, notes or URLs.
- **SP-5** Project files, imported text, fonts and images are untrusted input. Parsers are memory-safe, bounded in size and time, and report errors instead of crashing.
- **SP-6** **Confinement.** Everything Ruqoku reads or writes for a project stays inside the project folder. File references inside a project (`file` under `[image]`, the contents of `assets/`) must be plain file names inside the item's own folder; anything containing a path separator or `..` is rejected. Name checks alone are not enough, so symbolic links, junctions and other redirections found inside `items/` are never followed, for reading or for writing (PF-17): an `asset.png` that is a link to a file elsewhere is not opened, and an item folder that is a link is not written into. The project folder itself may be reached through a link. A linked image (RS-2) is the single deliberate exception: its absolute path is used only to read that one image.
- **SP-7** Links in saved pages and in the About dialog open in the system browser only after a click, and only for `http` and `https` schemes.

---

## 23. Risks and mitigations

| # | Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|---|
| R1 | The custom vertical text engine takes far longer than planned or has typographic defects | Medium | High | M0 spike before anything else; axis-neutral design so horizontal and vertical share code; golden and image tests against a reference rendering; `[Later]` list keeps advanced typography (justification, ruby overhang) out of v1 |
| R2 | Rotated glyphs cannot be drawn well through the framework | Medium | Medium | Four strategies in AR-12, the last always possible; affects only half-width Latin in vertical mode |
| R3 | IME behaviour differs or breaks on some Linux desktop and input-method combinations | Medium | High | M0 spike on the full matrix; release gate (§5.7); composition logic covered by scenario tests; Wayland is first-class and no feature forces X11 (D9) |
| R13 | The framework does not pass on everything the input method provides (reported for the active clause range on Wayland), so composition looks or behaves worse than in native applications | High | Medium | IM-2 and IM-3 define acceptable behaviour without the information; S3 records what each backend delivers; a small framework patch is budgeted in M0 and offered upstream |
| R16 | System fonts cannot be used reliably: the file is unreadable, sits in a collection, is a variable font, or lacks vertical glyphs | Medium | Low | Read-in-place with private-name registration and verification (FN-13, AR-10); extraction and instance pinning proved in S1 (FN-14); unreadable fonts greyed out (FN-15); validation warnings (FN-6); bundled fonts always available as fallback |
| R14 | A very long single paragraph makes every keystroke slow, because virtualisation works between paragraphs | Medium | Medium | Segmented shaping and resynchronising line breaking (AR-39); a long-paragraph benchmark in §20.11 and S4; a documented limit |
| R15 | A multi-file operation interrupted by a crash, or an external tool rewriting files mid-session, leaves the project inconsistent | Medium | High | Create-before-destroy ordering and the operation journal (§14.5); batched rescans, pre-write checks and in-memory-only repairs (§14.3); failure injection after every step |
| R4 | GPUI or GPUI Kit changes incompatibly, or a needed fix is unavailable | Medium | Medium | Pin one release (AR-2); keep `core` and `text` free of the framework (AR-3); isolate framework calls in `editor` and `ui`; contribute fixes upstream |
| R5 | Glyph IDs or metrics disagree between the text engine and the framework's rasteriser for some font — most likely because the framework picked a different installed version of the same family | Medium | High | Private family names and start-up verification of every face (AR-10); static single-face bundled fonts (FN-1); S1 tests with a conflicting system font installed; import validation (FN-6) |
| R6 | Bundled fonts make the download too large | Medium | Low | Size budget (FN-3); drop optional families; on-demand font packs `[Later]` |
| R7 | The framework requires Vulkan on Linux and a recent macOS, excluding some users | Low | Medium | State requirements clearly; follow the framework's baseline (§1.5) |
| R8 | Data loss through a save or migration bug | Low | Very high | Atomic writes (AS-4); automatic snapshots before destructive operations; failure-injection tests; migration always copies first (PF-10); plain-text format recoverable by hand |
| R9 | The feature set is too broad for one release | High | Medium | Milestones each produce a usable application; M1 alone is a complete editor for one story |
| R10 | Reader-mode extraction fails on many sites | Medium | Low | Bookmark fallback (RS-9); "Open original in browser" always present |
| R11 | Drag and drop in the tree or between views is limited by the component library | Low | Medium | M0 spike S5; fall back to a custom tree on the virtual list |
| R12 | Screen-reader support for a custom editor falls short | High | Medium | Expose text and selection (AC-5); document the limitation; revisit after 1.0 |

---

## 24. Roadmap

Each milestone ends with an application that can be used for real writing, apart from M0.

### M0 — Feasibility

Throwaway prototypes are acceptable. The goal is evidence, not product code.

| Spike | Question | Passes when |
|---|---|---|
| S1 Vertical line and font identity | Can a paragraph be shaped top-to-bottom with vertical alternates and painted through the framework, with the framework provably using the same font file? | A fixed test page (mixed kanji, kana, brackets, `、。ー…`, all four orientation classes of TY-19) in Noto Serif JP matches the reference rendering in glyph choice and placement. The reference is the same page and font file rendered by a Chromium-based browser with CSS vertical writing, kept in the repository as an image. The private-name registration and verification of AR-10 work on all three platforms, including with a different version of the same family installed on the system. A system font taken from a collection file, and one that is a variable font, load and render correctly (FN-14) |
| S2 Sideways and horizontal-in-vertical | Which AR-12 strategy? | Rotated Latin is clean at 14–24 px on 1× and 2× displays, and 1,000 cached rotated glyphs paint in under 1 ms. Caret stops inside a ligature and inside a horizontal-in-vertical cell work (ED-51, ED-52) |
| S3 IME | Does composition work in a custom element, in both modes, and what does each backend report? | The §5.7 matrix passes on all three platforms with the candidate window correctly placed. A table records, per backend, whether the active clause range reaches the application; where it does not, a framework patch is written and measured (IM-2, IM-3) |
| S4 Scale | Do the budgets hold? | A virtualised view over 1,000,000 characters scrolls and types within §20.11, and so does a single 20,000-character paragraph (AR-39). The benchmark texts are fixed files in the repository |
| S5 Shell | Do the components fit? | A 2 × 2 pane layout, a tree with drag and drop, and a live English/Japanese switch work |
| S6 Dependencies | Are the libraries sound and licence-compatible? | Versions pinned; licence check clean |

**Exit:** all six pass. A spike that does not pass may be closed by a fallback only if the requirements it affects are amended in this document at the same time, with the project owner's agreement — choosing AR-12 strategy D, for example, means rewriting TY-19 to say that Latin text is set upright, not leaving TY-19 in place unmet. M0 includes the time to write and carry small framework patches (IM-2, AR-12 strategy B); needing one is an expected outcome, not a failure. If S1 or S3 cannot be made to pass even with patches, the project owner is consulted before any further work.

### M1 — Write

Project create and open; storage format v1; the single-writer lock (AS-14); basic tree; one pane; the editor in both writing modes with typesetting (§5.4), IME, typing assists, ruby and emphasis, clipboard and undo; auto-save with atomic and durable writes (AS-4, AS-17); bundled fonts and editor appearance settings; English and Japanese interface; character count in the status bar; copy for posting and single-document export.

**Exit:** a 100,000-character story can be written from an empty project in either mode on all three platforms; notation round-trip and assist tests pass; the IME matrix passes; no data loss under failure-injection tests.

### M2 — Structure

Tree drag and drop, multi-selection and context menus; panes (up to four); Continuous view; inspector with synopsis, notes and basic metadata; label, status, keywords; snapshots — taking, automatic snapshots, listing and restoring (SN-1 to SN-5) — and the operation journal (AS-15, AS-16), both delivered before the features that rely on them; find and replace; project search; split and merge; import; full export dialog; command palette, quick open, menus, shortcut editor; font import and system fonts; external-change handling and crash recovery; display aids.

**Exit:** a manuscript of 200 documents can be restructured, searched and revised in split panes without touching the file system by hand.

### M3 — Plan and track

Cards (Grid); Outline; targets; statistics; sessions and writing history; focus mode.

**Exit:** a writer can plan a book on cards, track daily progress against a deadline, and write in focus mode.

### M4 — Revise and research

Snapshot compare; collections; custom fields; Cards Lanes and Freeform; images; web pages.

**Exit:** every feature of §1.4 "Goals" is present.

### M5 — Release

Packaging for the three platforms; performance work to meet every budget; accessibility audit; a sample project and first-run guidance; user documentation in both languages; licence notices; version 0.1.

---

## 25. Out of scope and future work

Collected from the `[Later]` tags, roughly in expected order of value:

1. Further export formats: EPUB, PDF with vertical layout, DOCX, Aozora Bunko text, Shift_JIS output.
2. Per-episode foreword and afterword, and site-specific posting helpers.
3. Advanced typography: punctuation compression, justified lines, ruby overhang and distribution, mono and jukugo ruby layout, manuscript-paper grid, explicit horizontal-in-vertical markup.
4. Reading suggestions for ruby; per-character ruby from a spaced reading.
5. Further convention hints (§5.8.3) and automatic replacements while typing.
6. PDF and audio research items; a live web view where the platform allows it.
7. Inline comments and highlighter marks; dialogue tint.
8. Tabs in panes; multiple project windows.
9. Character and place sheets with cross-references from the text.
10. Custom interface themes; interface zoom; more interface languages.
11. Backup, sync and built-in version history.
12. Downloadable font packs; free adjustment of variable-font axes.
13. Grammar and proofreading tools.
14. Full screen-reader support in the editor.

---

## 26. Open questions

Choices this document made on the project owner's behalf are listed here until they are confirmed. The one item still open is a fact to verify, not a choice.

### Still open

| # | Question | Working assumption |
|---|---|---|
| Q10 | Two 小説家になろう facts in Appendix C are still unconfirmed: whether `｜《` shows a literal `《` as it does on カクヨム, and the episode length limits. Everything else there is confirmed from the site's help text. This is a verification task, not a choice. | Assume `｜《` works and the limits are 200 to 70,000 characters; confirm both in M1 against the site's preview |

### Answered

| # | Question | Answer |
|---|---|---|
| Q1 | Which copyleft licence exactly? | GPL-3.0-or-later (§20.13). Confirmed 2026-11-12 |
| Q2 | Default shortcut for emphasis dots: `Ctrl+Shift+R` or `Ctrl+B`? | Both are bound (§16.2). Confirmed 2026-11-12 |
| Q3 | Is a saved offline copy acceptable for web pages in research? | Yes (§12.3, D9). Confirmed 2026-11-12 |
| Q4 | Which fonts are bundled, and what size is acceptable? | The list in §18.2 within 70 MB. Confirmed 2026-11-12 |
| Q5 | Is the `。」` warning on by default? | On (TA-13). Confirmed 2026-11-12 |
| Q6 | Is the default count "excluding whitespace"? | Yes (TG-2). Confirmed 2026-11-12 |
| Q7 | Are tabs inside panes wanted in v1? | No. A pane shows one document at a time (D10). Confirmed 2026-11-12 |
| Q8 | May the editor use system-installed fonts? | Yes, in v1 (§18.4, D11). Decided 2026-11-12 |
| Q9 | Is macOS 15 an acceptable minimum? | Yes (§1.5). Confirmed 2026-11-12 |
| Q11 | Which posting profile is the default for a project? | None. A project lists the sites it is posted to — both, one or neither — and the profile is chosen at each copy (EX-16, D13). Decided 2026-11-12 |
| Q12 | Can different emphasis marks be used within one document? | Yes. Each span has its own mark, converted to what a site accepts only at export or copy; unrestricted formats such as EPUB will keep the marks (TY-27, TY-32, EX-15, D12). Decided 2026-11-12 |
| Q13 | Is "Modified" taken from file times or stored? | File times in v1 (PF-7). Confirmed 2026-11-12 |
| Q14 | Does typed site notation turn into ruby by default? | Yes, on by default (TA-20). Confirmed 2026-11-12 |

---

## Appendix A — Line-breaking character classes

These classes tailor the Unicode line-breaking algorithm (TY-6 to TY-10). "Strict only" entries apply when the strictness setting is Strict.

| Class | Characters |
|---|---|
| **Line-start prohibited** (行頭禁則) — closing brackets | `）` `〕` `］` `｝` `〉` `》` `」` `』` `】` `〙` `〗` `〟` `’` `”` `｠` `»` `)` `]` `}` |
| — full stops and commas | `、` `。` `，` `．` `,` `.` |
| — middle dots, colons | `・` `：` `；` `:` `;` |
| — exclamation and question | `！` `？` `‼` `⁇` `⁈` `⁉` `!` `?` |
| — iteration marks | `々` `〻` `ゝ` `ゞ` `ヽ` `ヾ` |
| — prolonged sound mark (strict only) | `ー` |
| — small kana (strict only) | `ぁ` `ぃ` `ぅ` `ぇ` `ぉ` `っ` `ゃ` `ゅ` `ょ` `ゎ` `ゕ` `ゖ` `ァ` `ィ` `ゥ` `ェ` `ォ` `ッ` `ャ` `ュ` `ョ` `ヮ` `ヵ` `ヶ` and U+31F0–U+31FF |
| **Line-end prohibited** (行末禁則) — opening brackets | `（` `〔` `［` `｛` `〈` `《` `「` `『` `【` `〘` `〖` `〝` `‘` `“` `｟` `«` `(` `[` `{` |
| **Inseparable** (分離禁止) | Two or more consecutive `…`, `‥`, `―`, `—` |
| **Hanging** (ぶら下げ) | `、` `。` `，` `．` |
| **Kanji** (for RB-3 and bar-less ruby, §5.2 rule 5) | Characters with Unicode script Han, plus `〆` and `ヶ` *(verify against posting-site behaviour)* |

---

## Appendix B — Bracket pairs

| Pair | Enabled by default | Notes |
|---|---|---|
| `「` `」` | Yes | Dialogue |
| `『` `』` | Yes | Quotation within dialogue, titles |
| `（` `）` | Yes | Asides, thoughts |
| `【` `】` | Yes | Headings, system messages |
| `〈` `〉` | No | |
| `《` `》` | No | Stored escaped as `｜《` (§5.2) |
| `〔` `〕` | No | |
| `［` `］` | No | |
| `｛` `｝` | No | |
| `“` `”` | No | |
| `‘` `’` | No | |
| `(` `)`, `[` `]`, `{` `}` | No | Half-width |

Users can enable or disable each pair. The opening bracket of every enabled pair is indent-suppressing by default (§5.8.2); the two lists can be edited independently.

---

## Appendix C — Posting-site notation

### カクヨム (Kakuyomu)

Confirmed from the site's notation help page on 2026-11-11, and again from the help text supplied by the project owner on 2026-11-12.

| Topic | Rule |
|---|---|
| Ruby with bar | `｜` or half-width bar, base, `《`, ruby, `》`. The base may contain any characters |
| Ruby without bar | `《ruby》` directly after kanji applies to the part before it that consists only of kanji. The ruby may be any text (`彼女《ヒロイン》`) |
| Limits | Base up to 20 characters; ruby up to 50 characters |
| Emphasis dots | `《《text》》` |
| Literal `《` | `｜《` |
| Restrictions | Neither construct may span a line break. Ruby and emphasis dots cannot be applied to the same text. Both work only in the episode body |
| Other notations | These two are the only ones today; the site says more may be added |

Profile behaviour: ruby, Standard emphasis and escapes are written exactly as stored. Emphasis with an explicit mark is rewritten from its stored ruby form to `《《text》》`, or to one ruby per character when "Keep explicit marks when posting" is on (EX-15). The check (EX-3) reports a ruby whose base exceeds 20 characters or whose ruby exceeds 50, and a literal bar directly before emphasis (`｜《《…》》`), which the site is likely to read as an escaped bracket rather than as Ruqoku does (§5.2 rule 2).

### 小説家になろう (Narou)

Confirmed from the site's help text supplied by the project owner on 2026-11-12, except the two rows marked *(verify)*, which that text does not cover.

| Topic | Rule |
|---|---|
| Ruby with bar | `｜` or half-width bar at the start of the base, then `《ruby》` after it: `｜山田太郎《やまだたろう》` |
| Ruby without bar | Allowed only when the base is kanji **and** the ruby is hiragana or katakana; it then applies to the kanji directly before `《》`. This is narrower than カクヨム, where the ruby may be any text |
| Ruby in parentheses | When the base is kanji and the ruby is hiragana or katakana, parentheses work instead of `《》`: `山田太郎(やまだたろう)` is shown as ruby |
| Limits | One phrase of 1 to 10 characters as base; ruby up to 10 characters |
| Symbols | With `&`, `"`, `<` or `>` in it, a ruby may fail to be set even within the limits |
| Where ruby works | Body, foreword (前書き) and afterword (後書き) |
| Emphasis dots | No notation; the help describes ruby only. The convention is one ruby of `・` per character: `｜強《・》｜調《・》` |
| Preventing parenthesis ruby | A bar directly before the parenthesis: `山田太郎｜(やまだたろう)` is shown with its parentheses |
| Literal `《` *(verify)* | The help text gives the bar escape for parentheses only. This document assumes `｜《` works as it does on カクヨム |
| Episode length *(verify)* | Believed to be 200 to 70,000 characters per episode; not covered by the help text supplied |

Profile behaviour:

- Ruby is written canonically, always with the bar, so the kana-only condition on bar-less ruby never matters for ruby Ruqoku writes.
- Each emphasised character is written as `｜字《・》`, with `・` replaced by the project's Narou emphasis character when one is set (EX-13), or by the span's own mark when the span has an explicit mark and "Keep explicit marks when posting" is on (EX-15); whitespace and punctuation inside the span are written plain.
- A literal `（` or `(` that directly follows kanji and encloses only hiragana or katakana, 10 characters or fewer, is written with a bar before it, so the site does not turn it into ruby.
- A literal `《` is written `｜《`, as stored *(verify)*. The case where this matters is a bracketed term directly after kanji whose content is all kana, such as `魔法《ファイアボール》`: without the bar the site shows it as ruby.
- The check reports a ruby whose base or ruby exceeds 10 characters; a ruby with `&`, `"`, `<` or `>` in its base or its ruby text; and text that appears to be outside the episode length limits (an estimate, EX-3).
- Import with the source set to 小説家になろう reverses these rules (EX-14).

### Plain profiles

- **Readings in parentheses:** `base（ruby）`; emphasis dropped; literal `《` written as `《`.
- **No readings:** base text only.

---

## Appendix D — Counting rules

**Unit.** One extended grapheme cluster is one character. A kanji with a variation selector, a surrogate pair, a combining sequence and an emoji sequence are each one.

**What is counted**

| Content | Excluding whitespace (default) | Including whitespace |
|---|---|---|
| Kanji, kana, Latin letters, digits, punctuation, symbols, emoji | Counted | Counted |
| Full-width space, half-width space, tab | Not counted | Counted |
| Line breaks | Not counted | Not counted |
| Ruby text | Not counted | Not counted |
| Notation delimiters — the `｜`, `《`, `》` that mark a ruby or emphasis on disk | Not counted — they do not exist in the document model | Not counted |
| Literal `｜`, `《`, `》` in the text (`《注》` is three characters) | Counted | Counted |
| Document titles, synopses, item notes | Not counted | Not counted |
| Text of items with "Include in export" off | Counted for the item itself, excluded from the manuscript total | Same |

**Manuscript-paper pages (原稿用紙換算).** A page is 20 lines of 20 characters. Each paragraph occupies ⌈*n* ÷ 20⌉ lines, where *n* is its character count including whitespace, and an empty paragraph occupies one line. The page count is ⌈total lines ÷ 20⌉. Line-breaking rules are ignored, so the figure is the conventional estimate rather than an exact typeset count.

**Paragraphs.** Non-empty paragraphs only.

**Reading time.** Characters excluding whitespace ÷ the reading-speed setting, rounded up to the minute.

**Three separate figures.** *Body counts* (this table) measure the text as it stands. *Activity counts* (TG-10, TG-11, TG-15, TG-16) measure what the writer typed and deleted, in manuscript documents and, separately, in the body text of documents outside the manuscript; they are recorded in both bases (TG-17) and shown in the primary one. *Outline totals* (OL-6) add body counts so that each item is counted once.
