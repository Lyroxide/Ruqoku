---
title: Getting started
description: Make a copy of the sample story, find your way around the window, run a command, open the help and close the project.
---

This tutorial walks through a first session with Ruqoku: making your own copy of the sample story, getting your bearings in the window, running a command from the palette, opening the built-in guide, and closing the project.

## Shortcuts on your system

This guide writes shortcuts for Windows and Linux. On macOS, read **Ctrl** as **Command** and **Alt** as **Option**, unless a separate Mac shortcut is given. For example, **Ctrl+Shift+P** is **Command+Shift+P** on a Mac. Menus and the command palette always display the keys for your system. See [Keyboard shortcuts](../shortcuts/) for the full list and how to customise them.

## Choose your language

On first launch, Ruqoku opens in Japanese if Japanese is in your system's preferred languages, and in English otherwise.

The start screen is the jacket of a book, laid open. On your first visit, the front on the left has **New project** and **Open project**, and the back on the right shows the sample story **鷺坂の白地図** with **Try the sample**. The words printed on the jacket are in Japanese in either language.

1. At the bottom right of the start screen, next to the globe icon, click **English** or **日本語**.
2. The buttons and menus switch at once.

You can change the interface language anytime in **Settings > General > Interface language**. Built-in templates use Japanese folder and document titles even with English menus, and switching the language never renames items in an existing project.

## Make a copy of the sample

The sample project is a short Japanese story, **鷺坂の白地図**, complete with ruby, emphasis dots, synopses and notes so you can experiment right away.

1. Click **Try the sample**. A form opens on the start screen with **Title** set to **鷺坂の白地図** and **Location** set to your Documents folder.
2. To save the project somewhere else, click **Choose…** next to **Location** and pick a folder.
3. Click **Create**. Ruqoku creates a folder named after the title, opens the project, and displays the scene **赤鉛筆の印** in vertical writing.

Feel free to edit anything in this copy. Because Ruqoku is built for writing Japanese stories, the sample's prose, titles, synopses and notes are in Japanese regardless of the interface language. Projects can only be created in a new or empty folder, so give a second copy a different title or location.

## Around the window

The project window is laid out like a book. A toolbar runs along the top. The spine stands on the side the book is bound on, with the folders of the project as tabs. The page takes the middle, the inspector opens on the side away from the spine, and a band goes round the foot.

A book written vertically is bound on the right, so the sample has its spine on the right. In a book written horizontally, the spine is on the left and the inspector opens on the right.

### Toolbar

On Windows and Linux, Ruqoku's seal at the left end of the toolbar opens the menu, with **File**, **Edit**, **View**, **Document**, **Project**, **Window** and **Help**. You can go back to an earlier menu by clicking its open row, even from a nested submenu. On macOS, these menus are in the menu bar at the top of the screen.

The rest of the toolbar belongs to the page you are on:

- **Details** shows or hides the inspector.
- The two arrows go back to the document you were in and forward again.
- The place field shows the chapter and the name of the open document. Click the name to go to another document.
- **Head notes** chooses what is written in the margin of the page.
- **Text 20 · 2.2** gives the size and the line spacing of the text. Click it to change them, along with the font.
- **縦** and **横** switch between vertical and horizontal writing.
- **Editor** names the current view and opens the list of views.
- **…** holds everything else, and any tool the window has no room for.

While you type, the toolbar and the spine fade a little.

### Spine

At the top of the spine is the title of the book. Click it for a menu with **Project settings**, **Export…**, your recent projects and **Close project**.

Under the title is a tab for each top-level folder. The sample has three of them, and the trash at the foot of the spine:

- **原稿** (Manuscript): your story, in reading order.
- **登場人物と舞台** (Characters and places): name pages for the sample's cast and setting.
- **資料** (Research): reference material that stays out of the story, such as **鷺坂の調査メモ** (Sagisaka survey notes).
- **ごみ箱** (Trash): deleted items, kept until you empty the trash.

Under the folders are **Collections**, **Search**, and [Proofread](../proofreading/). The **Settings** button is at the foot. Click a tab to open its panel beside the spine, and click it again to close it.

Try navigating between scenes:

1. Click **原稿** on the spine. A panel opens with what is in the folder.
2. Expand **十一月の測量** (November survey) to see **赤鉛筆の印**, **蔦の奥** (Behind the ivy) and **四番地の灯** (The light at No. 4).
3. Click **蔦の奥** to open it on the page.
4. Click **赤鉛筆の印** to return.

Press **Ctrl+Shift+L** to show or hide the panel. See [The project tree](../project-tree/) for adding, moving and deleting items.

### Page

The page shows the open document. On the first line of **赤鉛筆の印**, the small reading さぎさか sits beside 鷺坂, and emphasis dots stand beside 余白. The head notes in the margin show the scene's synopsis and the notes on its text.

1. Click after the last character of the story and press **Enter**. In **原稿**, Ruqoku automatically indents the new paragraph with a full-width space.
2. Type a sentence with your input method. The band at the foot briefly shows **Saving…** and then **Saved**. Every edit saves automatically.
3. Press **Ctrl+Shift+T** to switch to horizontal writing, and press it again to return to vertical writing. The spine changes sides with the text.

See [Writing Japanese](../writing/) for typing, ruby and emphasis, and [Views](../views/) and [Panes](../panes/) for other ways to display and arrange documents.

### Inspector

Click **Details** on the toolbar or press **Ctrl+Shift+I** to open the inspector. It shows what belongs to the selected item and has four tabs:

- **Details**: synopsis, memos, label, status and other metadata. For **赤鉛筆の印**, the synopsis reads "鷺坂の石段の踊り場で、三宅は実体のない「三丁目四番地」を地図から消そうとするが、上の家から止められる。"
- **Comments**: revision notes, foreshadowing and links in the document's text.
- **Snapshots**: saved versions of a document's text.
- **Related**: name pages mentioned in the document (or, for a character's page, every document where that character appears), plus links and foreshadowing.

See [Planning](../planning/), [Snapshots and compare](../snapshots/) and [Names](../names/).

### Band

The band at the foot is the whole Manuscript in one strip, from the first scene to the last. It starts at the spine, so the sample's band runs from right to left. Each bar is a short stretch of text, filled for narration and hollow for dialogue. Dashes stand for what is left to a scene's target, and frames show what is on the screen.

- Point at the band to read the text at that place. If you change a label colour or a status name in project settings, the band updates too.
- Click it to go there.
- Drag along it to look through the story without moving the caret.

At the end under the spine, **Written** shows how much of the Manuscript is written. Click it for **How to read the band**, which explains every mark. You can also change the theme and the height of the band there.

At the other end, the band shows the state of your work:

| Part | What it shows | Click it to |
|---|---|---|
| Save state | **Saved**, **Saving…**, or **Not saved:** with the reason | |
| Warnings | **N warnings** when the document has convention warnings | Jump to the next warning |
| Session | Characters written in this session, and the session target | Open statistics |
| Manuscript | Characters in the Manuscript and its target, or **Set a target** when it has none | Open statistics, or set the target |
| Document | Characters in the open document, with its target if it has one, or in the selection | Set the document's target |
| Zoom | Current text zoom, shown whenever it isn't 100% | Reset zoom |

In a low window, the band is slimmer and shows fewer of these. See [Targets and statistics](../targets/) for how counts work. If a change fails to save, buttons appear beside the save state; see [Saving and recovery](../saving/).

Brief notifications, such as the result of a command, appear above the middle of the band and fade after a few seconds.

## Run a command from the palette

Every command is available from the command palette, together with its shortcut.

1. Press **Ctrl+Shift+P** to open the command palette (**Run a command…**).
2. Type `invisible` to filter the list down to **Show or hide invisible characters**. You can search by either the English or Japanese command name regardless of your interface language.
3. Press **Enter**. Faint marks appear in the text: boxes for full-width spaces and return marks at the end of paragraphs.
4. Run the command again to hide them, or press **Esc** to close the palette without running anything.

Commands that change items, such as **Rename** and **Move to trash**, act on the document you are writing in. If you were in the tree, on the cards or in another list, they act on what is selected there. If nothing is selected, the tree comes out for you to choose an item, and nothing changes.

Press **Ctrl+P** for **Quick open**, which goes to any document by its title. Type `>` there to turn it into the command palette. Both are available whenever a project is open.

## Get help with F1

1. Press **F1** to open this guide inside the window.
2. Pick a chapter from the tabs on the band at the top. If a chapter has several pages, choose one in the row under the band.
3. Press **Ctrl+F** (**Command+F** on macOS) to search the entire guide. Click a result to jump to its section, or press **Enter** to open the best match.
4. Press **Esc** to clear a search, and **Esc** again to close the guide. **F1** and **Back** close it immediately. If you cancel closing the project after a failed backup, you can continue using the guide from the keyboard.

To follow a link in a page, press **Tab** or **Shift+Tab** until the link is outlined, then press **Enter**.

The built-in guide matches your interface language and works completely offline. You can also open it from **Help > User guide**, or with **User guide** at the foot of the start screen.

## Start your own project

1. Choose **File > New project**, or click **New project** on the start screen. The form opens on the start screen.
2. Enter your story's **Title**. It appears on the cover as you type, and the project folder takes the same name. On the cover, a subtitle beginning with a dash such as 〜 gets a separate column if the main title has at least four characters, not counting trailing spaces.
3. Check **Location** and pick another folder if you like. If the destination is not empty, change the title or location.
4. Choose a **Template** (see the table below).
5. Choose a **Writing mode** (**Vertical** or **Horizontal**). New panes use this direction until you switch them; you can change the default later in **Settings > Project > Default writing mode**.
6. Click **Create**. **Web novel** opens straight to **第一話** (Episode 1), while **Blank** shows a **New document** button on the page.

| Template | What it starts with |
|---|---|
| **Web novel** | **原稿 > 第一章 > 第一話** (Manuscript > Chapter 1 > Episode 1), **登場人物** (Characters), **世界観** (World), **プロット** (Plot), **資料**, **ごみ箱**, and an **Unfinished** collection |
| **Blank** | **原稿**, **資料** and **ごみ箱** |
| **Sample story** | A copy of **鷺坂の白地図** |

Click **Cancel** or press **Esc** to leave the form. Once inside a project, press **Ctrl+N** to add a document and **Ctrl+Shift+N** to add a folder.

With **Web novel**, you can also set an **Episode target** of 2,500, 3,000 or a custom character count. It applies to **第一話** and any new documents you add under **原稿**. **登場人物**, **世界観** and **プロット** come with [document templates](../project-tree/) ready for new pages.

## Reuse a project setup

If you like the folder layout, settings and metadata you've built for a project, you can save it as a personal template for future stories.

1. Choose **File > Save project as template…**.
2. Give the template a name and an optional description, then choose what to include.

By default, a template saves your folder structure (including top-level folder order, icons and which folders show character portraits), document templates, folder defaults, metadata definitions, writing settings (including a colour backdrop, though not a backdrop image), character targets and smart collections. Smart collections depend on metadata definitions, so any collection whose rules refer to an omitted item is left out. Character targets carry over to new projects, but deadlines do not—set a new deadline in [Targets](../targets/).

Document titles and prose are excluded by default. To carry over something like a beat sheet, tick **プロット** under **Include text, synopses and notes under** (this includes all subfolders and documents inside it). Before saving, check your chosen folders, template text, names and collection rules to make sure no private material slips in. Trash, images, PDFs, web pages, revision comments, writing history and snapshots are never included.

To use a saved template, choose it under **My templates** in **New project**. Each new project is independent. To manage your templates, open **Save project as template…** and select one in the list at the side. **Duplicate** and **Rename** ask for a name, **Delete** asks you to confirm, and **Replace** captures the current project again with the options you ticked. Personal templates are stored on this computer, not inside the source project.

## Open a project

The front of the start screen shows the book you opened last: its title, the last words you wrote and how far along it is. Click **Keep writing** or press **Enter** to go on with it. If nothing is written yet, the button says **Start writing**.

Your other books are on the back, newest first, with the date you last opened each one and its characters. Click a book to open it, or point at it to see its folder. When there are more than fit, **N more books** lists the rest. In a narrow window, only the front is shown, and **More** has everything from the back.

Right-click a book to show its folder in your file manager or to choose **Remove from list**. Removing it leaves your files untouched. If a project folder was moved, click its book and choose **Find the folder…** to show Ruqoku where it is now. Selecting its original folder keeps the book in the list. Paths that point to the same folder share one entry, even if you open it through a symbolic link.

To open any other project, click **Open project** or press **Ctrl+O**, then select the project folder or the `project.toml` file inside it. **File > Open recent** and the menu of the title on the spine list your recent projects too. A project you open for the first time starts with the first document of its Manuscript on the page. See [The project folder](../project-files/) for what lives inside a project.

### The number of a book

The back of the jacket carries a label with a number and two barcodes. The number is the moment you began the book, and it never changes. Click the label to copy the number, to save the barcode as an image or to open the book's writing history. EPUB files you export carry the same number as their identifier.

### Work on several projects

With Book 1 open, use **File > Open project** or **File > Open recent** to open Book 2. It gets its own window, so you can put the books side by side or on different screens. **File > New project** also opens a separate window. Repeat for more books. Ruqoku sets no fixed limit on the number of open projects.

Each project has its own [pane layouts](../panes/), undo history, saves and backups. If you choose a project that's already open, Ruqoku brings its main window forward instead of opening a second copy. If your desktop prevents the switch, look for the window named in the notification.

## Close the project

1. Choose **File > Close project**, or click the title on the spine and choose **Close project**. Ruqoku saves that project and closes its separate panes. Other projects stay open. If this is the only main window, it returns to the start screen.
2. To quit the app, press **Ctrl+Q** or choose **File > Quit**. Ruqoku checks every open project before closing any of them. If you cancel a [save or backup](../saving/) prompt, all the projects stay open.

Next time you launch Ruqoku, only the most recently opened project reopens, with its panes, open documents, caret positions and tree state intact. To start on the start screen instead, turn off **Settings > General > Reopen last project on launch**. Ruqoku also shows the start screen if the last project's folder is no longer there.
