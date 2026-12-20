---
title: Getting started
description: Make a copy of the sample story, find your way around the window, run a command, open the help and close the project.
---

This tutorial takes you through a first session with Ruqoku. You make your own copy of a short sample story, look at each part of the window, run a command from the command palette, open the help, and close the project.

## Read the shortcuts for your system

This guide writes shortcuts for Windows and Linux. On macOS, read **Ctrl** as **Command** and **Alt** as **Option**, unless the guide gives a separate Mac shortcut. For example, **Ctrl+Shift+P** is **Command+Shift+P** on a Mac. The menus and the command palette always show the keys for your system. [Keyboard shortcuts](../shortcuts/) lists every default and tells you how to change them.

## Choose your language

On first launch, Ruqoku opens in Japanese if Japanese is anywhere in your system's preferred languages. Otherwise it opens in English. Look to the right of the brush circle for **New project** and **Open project**. On your first visit, the cover of *Shiomachi Station* and **Try the sample** appear below these buttons. Later, **Try the sample** sits beside **Recent projects**.

1. Look at the bottom right of the start screen. Next to a globe are **English** and **日本語**.
2. Choose the language you want for the menus, buttons and messages. The start screen changes at once.

Change the language in **Settings > General > Interface language**, or click the language name at the right end of the status bar. Built-in templates use Japanese folder and document titles even with English menus. Changing the interface language never renames items in an existing project.

## Make a copy of the sample

The sample is a short story, *Shiomachi Station*, with ruby, emphasis dots, synopses and notes to try things on.

1. Choose **Try the sample**. A form opens. **Title** reads *Shiomachi Station*, and **Location** is your Documents folder.
2. To keep the project somewhere else, choose **Choose…** next to **Location** and pick a folder.
3. Choose **Create**. Ruqoku makes a folder named after the title in that location, opens the project, and shows the scene **明日の切符** (Tomorrow’s ticket) in vertical writing.

The copy is yours to change. The story and its chapter and scene titles are in Japanese. Synopses and notes use the interface language at creation. Ruqoku creates a project only in a folder that is new or empty. To make a second copy, give it another title or location.

## Tour the window

The project window has five parts: the title bar at the top, the project tree on the left, the editor in the middle, the inspector on the right, and the status bar at the bottom.

### The title bar

On Windows and Linux, the seal of Ruqoku is at the left of the title bar, followed by the menus: **File**, **Edit**, **View**, **Document**, **Project**, **Window** and **Help**. On macOS, the same menus are in the menu bar at the top of the screen. On Windows and Linux, when the window is too narrow for the menus to clear the middle of the bar, they fold into one menu button beside the seal.

In the middle is a search field that reads **Search Shiomachi Station**. Type a word there to search the whole project. Type `>` to run a command instead. [Find and search](../search/) explains the search.

At the right are four buttons: show or hide the tree, show or hide the inspector, **Settings**, and **Close project**. On Windows and Linux, the window's minimize, maximize and close buttons follow them at the far right.

### The project tree

The sample's tree has four top-level folders:

- **原稿** (Manuscript) holds the story in reading order.
- **登場人物と舞台** (Characters and places) holds the sample's name pages.
- **資料** (Research) holds material that stays out of the story, such as **潮待駅の時刻表** (Station timetable).
- **ごみ箱** (Trash) holds what you delete until you empty it.

1. Find **終列車** (The last train) under **原稿**. Expand it to see **明日の切符**, **引き潮のホーム** (At low tide) and **返事** (The reply).
2. Click **引き潮のホーム**. It opens in the editor.
3. Click **明日の切符** to go back.

Above the tree are three tabs: **Tree**, **Collections** and **Search**. **Ctrl+Shift+L** shows or hides the whole panel. [The project tree](../project-tree/) tells you how to add, move and delete items.

### The editor

The editor shows the open document. In the first line of **明日の切符**, a small reading, しおまち, stands beside 潮待, and dots stand beside 明日.

Above the text, the pane header shows where the document sits in the tree. At its right are the **縦** and **横** toggle for the writing direction, the view switch, and the pane menu.

1. Click after the last character of the story and press **Enter**. The new paragraph starts with a full-width space, which Ruqoku adds for you in the manuscript.
2. Type a sentence with your input method. The status bar shows **Saving…** and then **Saved**. Ruqoku saves every change by itself.
3. Press **Ctrl+Shift+T**. The same text is now set horizontally. Press it again to go back to vertical writing.

[Writing Japanese](../writing/) covers typing, ruby and emphasis. [Views](../views/) and [Panes](../panes/) cover the other ways to show a document and how to show several at once.

### The inspector

The inspector on the right shows details of the selected item.

- **Details** holds the synopsis, memos, label, status and other metadata. For **明日の切符**, the synopsis reads "Mio finds a ticket dated tomorrow at her grandfather’s station. He has vanished."
- **Snapshots** holds saved versions of a document's text.
- **Related** lists the name pages a document names. For a character's page, it lists every document the character appears in.

**Ctrl+Shift+I** shows or hides the inspector. In a narrow window, the inspector covers the right side of the editor instead of making room for itself. [Planning](../planning/), [Snapshots and compare](../snapshots/) and [Names](../names/) explain the tabs.

### The status bar

The status bar shows the state of your work. From left to right:

| Part | What it shows | Click it to |
|---|---|---|
| Save state | **Saved**, **Saving…**, or **Not saved:** with the reason | |
| Document | The characters in the open document. With a target, a bar and a percentage. With a selection, **N selected**. | Set the document's target |
| Warnings | **N warnings** when the document has convention warnings | Move the caret to the next warning |
| Session | The characters you have written in this session, and the session target | Open the statistics |
| Manuscript | The characters in the whole manuscript, and its target | Open the statistics |
| Zoom | The text zoom, when it is not 100% | Reset the zoom |
| Language | **English** or **日本語** | Switch the interface language |

Each scene of the sample has a target of 300 characters, so the status bar shows a bar for **明日の切符**. [Targets and statistics](../targets/) explains the counts. If a change can't be saved, buttons appear beside the save state. [Saving and recovery](../saving/) tells you what to do.

Short messages, such as the result of a command, appear at the bottom right above the status bar and fade after a few seconds.

## Run a command from the palette

Every command is in the command palette, with its shortcut.

1. Press **Ctrl+Shift+P**. The command palette opens. Its field reads **Run a command…**, and each command shows its shortcut beside its name.
2. Type `invisible`. The list narrows to **Show or hide invisible characters**. You can type a command's name in English or in Japanese, whichever the interface uses.
3. Press **Enter**. Faint marks appear in the text: a box for each full-width space at the start of a paragraph, and a return mark at the end of each paragraph.
4. Run the command again to hide the marks. To close the palette without running anything, press **Esc**.

Typing `>` in the title bar's search field opens the same palette. **Ctrl+P** opens **Quick open**, which finds a document by its title or a phrase in its text. Both work while a project is open.

## Get help with F1

1. Press **F1** to open the guide across the window.
2. Choose a chapter from the tabs at the top. If it has several topics, choose one above the article.
3. Press **Ctrl+F** (**Command+F** on macOS) to search the whole guide. Choose a result or press **Enter** to open the first match.
4. **Esc** clears a search, then closes the guide. **F1** and **Back** always close it.

Inside an article, a vertical bar marks each new section. A thin line under a heading marks a subsection. Paragraphs have more space between them than lines within a paragraph.

The help shows the pages of this guide in the interface language. It needs no internet connection. You can also open it with **Help > User guide**, or with **User guide** at the bottom left of the start screen.

## Start your own project

1. Choose **File > New project**, or **New project** on the start screen. The form opens with an empty **Title**.
2. Type the story's title. The project folder gets the same name.
3. Check **Location**.
4. Choose a **Template**. The table below shows what each one starts with.
5. Choose a **Writing mode**, **Vertical** or **Horizontal**. Panes use it until you switch them. You can change it later in **Settings > Project > Default writing mode**.
6. Choose **Create**. With **Web novel**, **第一話** (Episode 1) opens. With **Blank**, the editor shows a **New document** button.

| Template | What the project starts with |
|---|---|
| **Web novel** | **原稿 > 第一章 > 第一話** (Manuscript > Chapter 1 > Episode 1), **登場人物** (Characters), **世界観** (World), **プロット** (Plot), **資料**, **ごみ箱** and an **Unfinished** collection |
| **Blank** | **原稿**, **資料** and **ごみ箱** |
| **Sample story** | A copy of *Shiomachi Station* |

To leave the form, choose **Cancel** or press **Esc**. In the project, **Ctrl+N** adds a document and **Ctrl+Shift+N** adds a folder.

With **Web novel**, set an optional episode target of 2,500, 3,000 or a custom number of characters. It applies to **第一話** and new documents in **原稿**. **登場人物**, **世界観** and **プロット** start with [document templates](../project-tree/) for new pages.

## Reuse a project setup

The new project can keep your character targets, but it always starts without a deadline. Set its own date in [Targets](../targets/).

Choose **File > Save project as template…**. Give the template a name and an optional description. By default you keep folders, document templates, folder defaults, metadata definitions, writing settings, targets and smart collections. Smart collections require the metadata definitions. A rule that refers to an omitted item leaves that collection out.

The template keeps the order of the top-level folders, the icons of included items and which folders show character portraits. Writing settings include the project palettes and a colour backdrop, but not a backdrop image.

Document titles and prose are off by default. To reuse a beat sheet, select **プロット** under **Include text, synopses and notes under**. This includes all descendants. Check the selected folders, template text, names and collection rules for private material before saving. Trash, pictures, PDFs, web pages, revision comments, history and snapshots are never included.

In **New project**, choose a saved setup under **My templates**. Each project is independent. To rename, duplicate, replace or delete a personal template, select it in **Save project as template…**. Enter a different name for a duplicate. Replacing captures the current project with the options shown. Templates are stored on this computer, not in the source project.

## Open a project

The start screen lists your **Recent projects**. Each row shows the title, folder, manuscript character count and date last opened. Hover over a row for the full path and opening time. Click the row to return to your story.

Choose **…** beside a project to show its folder in your file manager or **Remove from list**. Removing an entry leaves its files alone. If the folder has moved or gone, the row reads **Folder not found** and only **Remove from list** is available.

To open any other project, choose **Open project** or press **Ctrl+O**. Pick the project folder, or the `project.ruqoku` file inside it. **File > Open recent** lists the same recent projects as the start screen. [The project folder](../project-files/) describes what a project holds.

## Close the project

1. Choose **File > Close project**, or **Close project** in the title bar. Ruqoku finishes saving and returns to the start screen.
2. Look at **Recent projects**. *Shiomachi Station* is at the top of the list.

To quit, press **Ctrl+Q** or choose **File > Quit**.

When you start Ruqoku again, it reopens the project you used last, with its panes, open documents, caret positions and tree as you left them. To start at the start screen instead, turn off **Settings > General > Reopen last project on launch**. Ruqoku also starts at the start screen when that project's folder is gone.
