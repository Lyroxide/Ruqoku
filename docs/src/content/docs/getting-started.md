---
title: Getting started
description: Make a copy of the sample story, find your way around the window, run a command, open the help and close the project.
---

This tutorial walks through a first session with Ruqoku: making your own copy of the sample story, getting your bearings in the window, running a command from the palette, opening the built-in guide, and closing the project.

## Shortcuts on your system

This guide writes shortcuts for Windows and Linux. On macOS, read **Ctrl** as **Command** and **Alt** as **Option**, unless a separate Mac shortcut is given. For example, **Ctrl+Shift+P** is **Command+Shift+P** on a Mac. Menus and the command palette always display the keys for your system. See [Keyboard shortcuts](../shortcuts/) for the full list and how to customise them.

## Choose your language

On first launch, Ruqoku opens in Japanese if Japanese is in your system's preferred languages, and in English otherwise. To the right of the brush circle sit **New project** and **Open project**. On your first visit, **鷺坂の白地図** and **Try the sample** appear below them; once you have opened a project, **Try the sample** moves beside **Recent projects**.

1. At the bottom right of the start screen, next to the globe icon, click **English** or **日本語**.
2. The start screen switches at once.

You can change the interface language anytime in **Settings > General > Interface language**, or by clicking the language name at the right end of the status bar. Built-in templates use Japanese folder and document titles even with English menus, and switching the language never renames items in an existing project.

## Make a copy of the sample

The sample project is a short Japanese story, **鷺坂の白地図**, complete with ruby, emphasis dots, synopses and notes so you can experiment right away.

1. Click **Try the sample**. A form opens with **Title** set to **鷺坂の白地図** and **Location** set to your Documents folder.
2. To save the project somewhere else, click **Choose…** next to **Location** and pick a folder.
3. Click **Create**. Ruqoku creates a folder named after the title, opens the project, and displays the scene **赤鉛筆の印** in vertical writing.

Feel free to edit anything in this copy. Because Ruqoku is built for writing Japanese stories, the sample's prose, titles, synopses and notes are in Japanese regardless of the interface language. Projects can only be created in a new or empty folder, so give a second copy a different title or location.

## Around the window

The project window has five main areas: the title bar at the top, the project tree on the left, the editor in the middle, the inspector on the right, and the status bar along the bottom.

### Title bar

On Windows and Linux, Ruqoku's seal sits at the left of the title bar, followed by the menus: **File**, **Edit**, **View**, **Document**, **Project**, **Window** and **Help**. When the window is narrow, those menus fold into a single menu button beside the seal. On macOS, the same menus live in the menu bar at the top of the screen.

In the centre is a search field labelled **Search 鷺坂の白地図**. Type a word to search the whole project, or start with `>` to run a command. See [Find and search](../search/).

On the right are four buttons: toggle the tree, toggle the inspector, **Settings**, and **Close project** (followed on Windows and Linux by the window controls).

### Project tree

The sample project has four top-level folders:

- **原稿** (Manuscript): your story, in reading order.
- **登場人物と舞台** (Characters and places): name pages for the sample's cast and setting.
- **資料** (Research): reference material that stays out of the story, such as **鷺坂の調査メモ** (Sagisaka survey notes).
- **ごみ箱** (Trash): deleted items, kept until you empty the trash.

Try navigating between scenes:

1. Under **原稿**, expand **十一月の測量** (November survey) to see **赤鉛筆の印**, **蔦の奥** (Behind the ivy) and **四番地の灯** (The light at No. 4).
2. Click **蔦の奥** to open it in the editor.
3. Click **赤鉛筆の印** to return.

Above the tree are three tabs: **Tree**, **Collections** and **Search**. Press **Ctrl+Shift+L** to show or hide the panel. See [The project tree](../project-tree/) for adding, moving and deleting items.

### Editor

The editor displays the open document. On the first line of **赤鉛筆の印**, the small reading さぎさか sits beside 鷺坂, and emphasis dots stand beside 余白.

Above the text, the pane header shows the document's path in the tree, followed on the right by the **縦** / **横** direction toggle, the view switcher, and the pane menu.

1. Click after the last character of the story and press **Enter**. In **原稿**, Ruqoku automatically indents the new paragraph with a full-width space.
2. Type a sentence with your input method. The status bar briefly shows **Saving…** and then **Saved**—every edit saves automatically.
3. Press **Ctrl+Shift+T** to switch to horizontal writing, and press it again to return to vertical writing.

See [Writing Japanese](../writing/) for typing, ruby and emphasis, and [Views](../views/) and [Panes](../panes/) for other ways to display and arrange documents.

### Inspector

The inspector on the right shows details for the selected item:

- **Details**: synopsis, memos, label, status and other metadata. For **赤鉛筆の印**, the synopsis reads "鷺坂の石段の踊り場で、三宅は実体のない「三丁目四番地」を地図から消そうとするが、上の家から止められる。"
- **Snapshots**: saved versions of a document's text.
- **Related**: name pages mentioned in the document (or, for a character's page, every document where that character appears), plus links and foreshadowing.

Press **Ctrl+Shift+I** to show or hide the inspector. When the window is narrow, the inspector overlays the right edge of the editor rather than squeezing it. See [Planning](../planning/), [Snapshots and compare](../snapshots/) and [Names](../names/).

### Status bar

The status bar at the bottom shows the state of your work, from left to right:

| Part | What it shows | Click it to |
|---|---|---|
| Save state | **Saved**, **Saving…**, or **Not saved:** with the reason | |
| Document | Character count for the open document (with a bar and percentage if a target is set, or **N selected** during a selection) | Set the document's target |
| Warnings | **N warnings** when the document has convention warnings | Jump to the next warning |
| Session | Characters written in this session, and the session target | Open statistics |
| Manuscript | Total characters in the manuscript, and its target | Open statistics |
| Zoom | Current text zoom, shown whenever it isn't 100% | Reset zoom |
| Language | **English** or **日本語** | Switch interface language |

Each scene in the sample has a 600-character target, so you'll see a progress bar for **赤鉛筆の印**. See [Targets and statistics](../targets/) for how counts work. If a change fails to save, action buttons appear beside the save state; see [Saving and recovery](../saving/).

Brief notifications, such as the result of a command, appear at the bottom right above the status bar and fade after a few seconds.

## Run a command from the palette

Every command is available from the command palette, together with its shortcut.

1. Press **Ctrl+Shift+P** to open the command palette (**Run a command…**).
2. Type `invisible` to filter the list down to **Show or hide invisible characters**. You can search by either the English or Japanese command name regardless of your interface language.
3. Press **Enter**. Faint marks appear in the text: boxes for full-width spaces and return marks at the end of paragraphs.
4. Run the command again to hide them, or press **Esc** to close the palette without running anything.

Typing `>` in the title bar's search field opens the same palette. Press **Ctrl+P** for **Quick open**, which jumps to any document by title or a phrase in its text. Both are available whenever a project is open.

## Get help with F1

1. Press **F1** to open this guide inside the window.
2. Pick a chapter from the tabs at the top; if a chapter has multiple topics, switch between them just below the tabs.
3. Press **Ctrl+F** (**Command+F** on macOS) to search the entire guide, then click a result or press **Enter** to open the top match.
4. Press **Esc** to clear a search, and **Esc** again to close the guide. **F1** and **Back** close it immediately.

To follow a link in a topic, press **Tab** or **Shift+Tab** until the link is outlined, then press **Enter**.

The built-in guide matches your interface language and works completely offline. You can also open it from **Help > User guide**, or via **User guide** at the bottom left of the start screen.

## Start your own project

1. Choose **File > New project**, or click **New project** on the start screen.
2. Enter your story's **Title**. The project folder takes the same name.
3. Check **Location** and pick another folder if you like.
4. Choose a **Template** (see the table below).
5. Choose a **Writing mode** (**Vertical** or **Horizontal**). New panes use this direction until you switch them; you can change the default later in **Settings > Project > Default writing mode**.
6. Click **Create**. **Web novel** opens straight to **第一話** (Episode 1), while **Blank** shows a **New document** button in the editor.

| Template | What it starts with |
|---|---|
| **Web novel** | **原稿 > 第一章 > 第一話** (Manuscript > Chapter 1 > Episode 1), **登場人物** (Characters), **世界観** (World), **プロット** (Plot), **資料**, **ごみ箱**, and an **Unfinished** collection |
| **Blank** | **原稿**, **資料** and **ごみ箱** |
| **Sample story** | A copy of **鷺坂の白地図** |

Click **Cancel** or press **Esc** to leave the form. Once inside a project, press **Ctrl+N** to add a document and **Ctrl+Shift+N** to add a folder.

With **Web novel**, you can also set an optional episode target of 2,500, 3,000 or a custom character count. It applies to **第一話** and any new documents you add under **原稿**. **登場人物**, **世界観** and **プロット** come with [document templates](../project-tree/) ready for new pages.

## Reuse a project setup

If you like the folder layout, settings and metadata you've built for a project, you can save it as a personal template for future stories.

1. Choose **File > Save project as template…**.
2. Give the template a name and an optional description, then choose what to include.

By default, a template saves your folder structure (including top-level folder order, icons and which folders show character portraits), document templates, folder defaults, metadata definitions, writing settings (including project palettes and colour backdrops, though not backdrop images), character targets and smart collections. Smart collections depend on metadata definitions, so any collection whose rules refer to an omitted item is left out. Character targets carry over to new projects, but deadlines do not—set a new deadline in [Targets](../targets/).

Document titles and prose are excluded by default. To carry over something like a beat sheet, tick **プロット** under **Include text, synopses and notes under** (this includes all subfolders and documents inside it). Before saving, check your chosen folders, template text, names and collection rules to make sure no private material slips in. Trash, images, PDFs, web pages, revision comments, writing history and snapshots are never included.

To use a saved template, choose it under **My templates** in **New project**. Each new project is independent. To rename, duplicate, replace or delete a template, open **Save project as template…** and select it there (enter a new name when duplicating; replacing recaptures the current project with the selected options). Personal templates are stored on this computer, not inside the source project.

## Open a project

The start screen lists your **Recent projects**, showing each project's title, folder, manuscript character count and date last opened. Paths that point to the same folder share one entry, even if you open it through a symbolic link. Hover over a row to see the full path and exact timestamp, and click a row to reopen it.

Click **…** beside an entry to open its folder in your file manager or choose **Remove from list** (which only removes the entry, leaving your files untouched). If a project folder was moved or deleted, its row reads **Folder not found** and only **Remove from list** is available.

To open any other project, click **Open project** or press **Ctrl+O**, then select the project folder or the `project.toml` file inside it. **File > Open recent** lists the same recent projects. See [The project folder](../project-files/) for what lives inside a project.

### Work on several projects

With Book 1 open, use **File > Open project** or **File > Open recent** to open Book 2. It gets its own window, so you can put the books side by side or on different screens. **File > New project** also opens a separate window. Repeat for more books. Ruqoku sets no fixed limit on the number of open projects.

Each project has its own [pane layouts](../panes/), undo history, saves and backups. If you choose a project that's already open, Ruqoku brings its main window forward instead of opening a second copy. If your desktop prevents the switch, look for the window named in the notification.

## Close the project

1. Choose **File > Close project** or click **Close project** in the title bar. Ruqoku saves that project and closes its separate panes. Other projects stay open. If this is the only main window, it returns to the start screen.
2. To quit the app, press **Ctrl+Q** or choose **File > Quit**. Ruqoku checks every open project before closing any of them. If you cancel a [save or backup](../saving/) prompt, all the projects stay open.

Next time you launch Ruqoku, only the most recently opened project reopens, with its panes, open documents, caret positions and tree state intact. To start on the start screen instead, turn off **Settings > General > Reopen last project on launch**. Ruqoku also shows the start screen if the last project's folder is no longer there.
