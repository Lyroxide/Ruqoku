---
title: User guide
description: How to write, structure, revise and export a story in Ruqoku 0.1. The app shows this guide when you press F1.
---

## Your first page

Choose **Try the sample** on the start screen. Check the location, then choose **Create**. You own this copy of *Shiomachi Station*. You can edit it, close it and return to it later. Creating another copy needs a different title or location.

1. Open **Tomorrow’s ticket** under **The last train**. The first line has a small reading beside 潮待 and emphasis marks beside 明日.
2. Add a paragraph. Changes save automatically. Look for **Saved** before moving the project or switching computers.
3. Press **Ctrl+Shift+T** to read the same page horizontally. Press it again to return to vertical writing.
4. Open the chapter and press **Ctrl+2** to see the scenes on cards. Try a new ending in **The reply**.

For your own work choose **File > New project**. **Web novel** gives you a first episode and folders for planning. **Blank** starts with Manuscript, Research and Trash. Select Manuscript and press **Ctrl+N** to add a document.

**On macOS, use Command instead of Ctrl and Option instead of Alt** in this guide unless a Mac shortcut is given separately. Press **F1** to return to the guide and **Esc** to close it.

## Projects and files

A project is a folder, not a single file. Its name comes from your title. **Open project** accepts the folder or the `project.ruqoku` file inside. The file alone contains project settings, not the story.

To get back to the start screen choose **File > Close project**. The next launch normally reopens your last project. Change this in **Settings > General**. Open a recent project by its title, or use **Ctrl+O** if you moved it.

Each document has a folder under `items/` named with a stable identifier. Its title is in `item.toml`, its body in `text.txt` and its planning text in `synopsis.txt` and `notes.txt`. Empty documents need not have all these files. Text is UTF-8. Renaming a chapter in the tree does not rename its folder.

To move or back up your work, close the project and copy **the entire folder**, including hidden files, to another location. Copy any linked pictures separately. Keep independent backups. Automatic saving, snapshots and exports are not a backup service.

## Writing in Japanese

Use your system’s Japanese input method. Convert and confirm the reading as usual. In vertical writing, move along a column with Up and Down, and between columns with Left and Right. Hold Shift to select.

**Ruby.** Select the base text, press **Ctrl+R**, enter the reading and confirm. For example, select 潮待 and type しおまち. To change a reading, open Ruby on it again. On disk this looks like `｜潮待《しおまち》`.

**Emphasis.** Select text and press **Ctrl+B** to toggle dots. The standard notation is `《《明日》》`. Ruby and emphasis cannot occupy the same characters. The command palette offers other marks.

**Settings > Typing assists** controls bracket pairing, indentation and conversion of typed notation. Try typing an opening Japanese quote at the beginning of a paragraph. If an automatic change is not what you meant, undo it with **Ctrl+Z**. **Ctrl+Shift+V** pastes without assists.

A wavy underline is a convention warning, not an automatic correction. Put the caret on it and press **Ctrl+.** to review a fix. Use **View** to show invisible characters.

## Structure and panes

Use **Ctrl+Shift+N** for a folder and **Ctrl+N** for a document. In the tree, use the arrows to select and expand, **F2** to rename, and **Enter** to open. Drag to reorder, or use **Ctrl+Up/Down** to move a selected item and **Ctrl+Right/Left** to indent or outdent it.

Open a folder or select several items. **Ctrl+1** switches between editor and Continuous view. You can edit across scenes without combining their files. **Ctrl+2** opens Cards; **Ctrl+3** opens Outline.

Use Cards to draft synopses. Grid follows the tree. Lanes groups cards by a field. Freeform lets you move cards without changing the manuscript order; use **Apply card order to manuscript** only when ready. In Cards, **Enter** adds a card and **Ctrl+Enter** opens one. Use Outline to scan totals and compare fields.

Drag a document from the tree to any edge of the editor to keep it beside your draft, or to the center to open it in place. To see two parts of the same draft, drag the dotted handle in its header to one of its own edges. The two views share edits but scroll independently.

Drag the handle to another pane's edge to move there, or to its center to swap places. The outline previews the layout. **Esc** cancels the drop. Drag a divider to resize, or double-click it to give each side half the space.

Up to four panes share the project. **View > Split pane right** and **Split down** also create panes. Switch with **Ctrl+Alt+arrow**, swap with **Ctrl+Alt+Shift+arrow** and close the active pane with **Ctrl+W**. **Ctrl+P** finds a title. **Alt+Enter** in Quick open opens it in another pane.

## Planning and research

Open the inspector with **Ctrl+Shift+I**. Use **Synopsis** for the summary shown on a card and notes for your own questions. Neither is appended to the exported body. Use **Metadata** for a label, status and keywords. Project settings let you adapt these lists and define your own fields.

**View > Show collections** gathers items without moving them. Use a manual collection for a reading list or rules for a changing list such as unfinished scenes. Removing an item from a collection does not delete it.

Select **Research** for material that must stay out of the manuscript. Add an ordinary text document for notes. **File > Import image** copies the image into the project. **Link image** keeps a reference to the original on this computer. Moving that file can break the link.

**File > Add web page** can fetch a page and its pictures for offline reading. A bookmark keeps the address instead of a saved article. Capturing or refreshing contacts the site. Opening an external link hands it to your browser. A saved article is a reading copy, not a live site.

## Revision and search

Before rewriting a scene, press **Ctrl+Shift+S** to take a snapshot. **Document > Snapshots** shows saved versions of the text. Compare with the current draft, or select two versions. Use **F7** and **Shift+F7** to step between changes. Restoring a snapshot first preserves the text it replaces. A snapshot does not restore the project tree.

Use **Ctrl+F** to find in the current view. Replace is **Ctrl+H** on Windows and Linux or **Command+Option+F** on macOS. **Ctrl+Shift+F** searches the project. Narrow the fields or enable kana folding and readings as needed. Check the matches in the preview before replacing across documents.

**Ctrl+K** splits at the caret. **Ctrl+Shift+K** uses selected text as the new title. Select adjacent documents in the tree and use **Ctrl+Shift+M** to merge. To undo a tree operation, focus the tree before pressing **Ctrl+Z**. Text undo belongs to the document.

Deleted items go to **Trash**. Restore from the tree before emptying it. **Empty trash** permanently removes those items, including their snapshots.

## Targets and focus

**Project > Targets** sets a manuscript goal, deadline and session goal. Use the inspector for an individual document’s target. The default count ignores whitespace and counts the base text of ruby, not the reading or notation.

Open **Project > Statistics** to check totals, reading time and progress. **Writing history** shows daily activity. The current session is separate from the manuscript total; **Reset session** starts another sitting without deleting the story.

Press **Ctrl+Shift+Enter** to enter or leave Focus mode. The command palette also has **Focus mode: show the bar**. Adjust the page, backdrop and margins in Settings. Typewriter scrolling keeps the active line near the same position as you write.

## Import and export

Choose **File > Import text files** for existing `.txt` drafts. Pick the source notation. For 小説家になろう, check whether readings made of middle dots should become emphasis. Preview document boundaries before splitting on episode headings, asterisks or a pattern. Import creates project documents, not a live connection to the source files.

**Ctrl+Shift+C** copies for posting. Choose カクヨム, 小説家になろう, or plain text with or without readings. Check the result in the site’s own preview before publishing. Ruqoku does not post on your behalf. Ordinary **Ctrl+C** is for editing, not choosing a posting format.

**Ctrl+Shift+E** exports UTF-8 text files. Choose the scope and format, then a single file or separate files by level or document. Review file names, headings, separators, encoding and warnings. Choose a destination **outside the project**. Check before replacing existing files.

If something is missing, check that it has body text, belongs to Manuscript and is included in export. Fonts, vertical layout and planning fields are not part of plain text.

## Saving and recovery

**Ctrl+S** requests an immediate save. If saving fails, keep the window open, check available space and permissions, and use **Save a copy elsewhere**. Open the copy and verify the latest lines before discarding anything.

Use one writer at a time. If another computer holds a lock, check that the other instance is closed and any file transfer has finished. Do not force a project open to work on it in two places.

When another program edits a file you are changing, compare both versions. **Keep mine** keeps the window’s version. **Use theirs** takes the disk version. For document text, the other version is kept as a snapshot. Copy out any notes you need before resolving a conflict.

After an interruption, compare **Recovered text** with **On disk** before deciding. Recovery is best effort. If a project reports damaged items, first make a separate copy of the folder. Inspect **Recovered** items and check the tree before saving repairs. Do not edit the project’s hidden working files.

## Settings and help

Choose **English** or **日本語** on the start screen, or press **Ctrl+,** and change **General > Interface language** at any time. Names already stored in projects stay as written. Editor font and size are independent of the interface. **Ctrl++**, **Ctrl+-** and **Ctrl+0** change or reset text zoom.

For consistent text, choose a bundled Japanese font. Imported fonts are copied to your application settings. System fonts stay on this computer. Neither travels in a project. After changing computers, reselect missing fonts or use a bundled face.

**Ctrl+Shift+P** searches commands in English or Japanese while a project is open. Use **Help > Keyboard shortcuts** to inspect or change bindings. The guide uses defaults. In this guide use Up and Down on the topic list, Tab to reach the text, and Page Up and Page Down to scroll.

Ruqoku runs locally. There is no account, telemetry, built-in sync or automatic update. **Help > About Ruqoku > Releases** opens the download page. Keep a backup before upgrading. Screen-reader navigation of vertical columns and spoken ruby are not supported in 0.1.

For a problem report, include the version, operating system, input method and steps with a short invented example. Remove private text, titles, paths and URLs from screenshots and logs.
