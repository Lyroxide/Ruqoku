---
title: Getting started
description: Window layout, shortcuts, command palette, offline help, project creation and templates.
---

## Shortcut notation

Shortcuts are written for Windows and Linux. On macOS, read **Ctrl** as **Command** and **Alt** as **Option** unless noted otherwise. Menus and the command palette always show your system's keys. See [Keyboard shortcuts](../shortcuts/).

## First launch and language

On first launch, Ruqoku opens in Japanese if Japanese is in your system's preferred languages, and English otherwise. Switch at any time from the globe icon at the bottom right of the start screen or **Settings > General > Interface language**. Built-in templates and the start screen jacket use Japanese titles in either language; switching languages never renames items in existing projects.

Choose **Try the sample** on the start screen to copy the sample story *鷺坂の白地図* into a new or empty folder.

## Window layout

The workspace follows a bound book:

- **Spine:** Stands on the binding edge — right in vertical writing, left in horizontal — and switches sides when all text panes share the other direction. Click the book title at the top for project settings, export, recent projects and closing. Click a folder tab (**原稿**, **資料**, **ごみ箱**, plus **Collections**, **Search**, **Proofread**) to toggle its panel (**Ctrl+Shift+L**).
- **Toolbar:** On Windows and Linux, the seal at the left end opens the application menus (on macOS they are in the system menu bar).
- **Inspector** (**Ctrl+Shift+I**): Opens opposite the spine with **Details**, **Comments**, **Snapshots** and **Related** tabs.
- **Band:** Runs along the bottom in reading order from the spine. Filled bars represent narration, hollow bars dialogue, dashes remaining scene target, and frames the visible text. Hover to peek at text, click to jump, or drag to scrub without moving the caret. Click **Written** under the spine for **How to read the band**, theme and height controls. At the opposite end sit save status, warning count, session/manuscript/document counts (click to open statistics or set a target) and zoom (click to reset). Narrow or low windows hide secondary items.

## Command palette, Quick open and F1 guide

- **Ctrl+Shift+P** opens the command palette. Search matches both English and Japanese command names regardless of interface language. Item commands (**Rename**, **Move to trash**, etc.) act on the active document, or on the selection if the tree, Cards or another list has focus.
- **Ctrl+P** opens Quick open to jump by title; prefix with `>` to switch to the command palette.
- **F1** (or **Help > User guide** / **User guide** on the start screen) opens this offline guide. Press **Ctrl+F** to search and **Enter** to jump to the best match; **Esc** clears the search, then closes the guide. Use **Tab** / **Shift+Tab** and **Enter** to follow links.

## Projects and templates

Projects must be created in a new or empty folder; the folder takes the initial **Title**.

| Template | Initial structure |
|---|---|
| **Web novel** | **原稿 > 第一章 > 第一話**, **登場人物**, **世界観**, **プロット**, **資料**, **ごみ箱**, an **Unfinished** collection, built-in [document templates](../project-tree/), and an optional episode target (2,500 / 3,000 / custom) applied to new documents under **原稿** |
| **Blank** | **原稿**, **資料**, **ごみ箱** |
| **Sample story** | Copy of *鷺坂の白地図* |

### Save a project as a personal template

Choose **File > Save project as template…** to reuse a project's setup on this computer (stored in Ruqoku's settings folder, not inside the source project).

- Included by default: folder structure (top-level order, icons, portrait folders), document templates, folder defaults, metadata definitions, writing settings (including backdrop colour, not backdrop image), character targets (not deadlines) and smart collections whose referenced metadata definitions are included.
- Excluded by default: document titles and prose. Tick folders under **Include text, synopses and notes under** to carry over beats or outlines (check for private text first). Trash, images, PDFs, web pages, comments, writing history and snapshots are never included.
- Select saved templates under **My templates** in **New project**, or manage them (duplicate, rename, replace, delete) from the side list in **Save project as template…**.

## Start screen, multiple projects and closing

- The front cover shows the last opened book (**Enter** or **Keep writing** resumes it). Other books appear on the back; when more exist than fit, the overflow column is labelled `ほかN作` (narrow windows group the back under **More**). Right-click a book to open its folder or **Remove from list** (files stay untouched). If a project folder moved, click it and choose **Find the folder…**. Symlinks to the same folder share one entry.
- **Book number:** The barcode label on the back cover shows the fixed timestamp when the book was started, also written as the EPUB identifier. Click it to copy the number, save the barcode image or open writing history.
- **Multiple projects:** **File > Open project** (**Ctrl+O**), **Open recent** or **New project** while a project is open opens the new one in its own window, with independent [layouts](../panes/), undo, saves and backups. Opening an already-open project raises its main window.
- **Closing and relaunch:** **File > Close project** saves that project and closes its detached panes; **Ctrl+Q** checks every open project before closing any (cancelling a save or backup prompt keeps all projects open). On next launch, only the most recently opened project reopens unless **Settings > General > Reopen last project on launch** is off.
