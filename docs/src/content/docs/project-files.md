---
title: The project folder
description: What a Ruqoku project folder holds, how its text files are written, what you can edit with other programs, and where Ruqoku keeps its settings.
---

A Ruqoku project is a folder of ordinary files. The text is UTF-8 and opens in any text editor. This page is for when you want to back up a project, keep it in a synced folder or under version control, or read and edit its files outside Ruqoku.

## What a project folder holds

This is the folder of the sample project, *Shiomachi Station*, with one item shown:

```
潮待駅/
├── project.ruqoku
├── collections.toml
├── .gitignore
├── items/
│   └── 01JCG8M3E7A4QX2T9K5W6B8RZD/
│       ├── item.toml
│       ├── text.txt
│       ├── synopsis.txt
│       ├── notes.txt
│       └── snapshots/
├── history/
│   └── 2026-12.jsonl
└── .ruqoku/
```

| File or folder | What it holds |
|---|---|
| `project.ruqoku` | The project settings: title, author, default writing mode, editor palettes and backdrop, where names get their ruby, posting and export choices, targets, labels, statuses, keywords and custom fields. It also names the items that are **Manuscript**, **Research** and **Trash**. A folder is a Ruqoku project when it holds this file. |
| `collections.toml` | Your collections. |
| `.gitignore` | One line, `.ruqoku/`, so that git leaves out the hidden folder. |
| `items/` | One folder for each item in the tree. |
| `history/` | The writing history, one file per month. Its lines record your writing sessions day by day. |
| `.ruqoku/` | Working files for the computer the project is open on. See below. |

The folder takes its name from the title you gave when you created the project. Characters that file systems refuse, such as `/` and `?`, become `_`. Changing the title later in the project settings doesn't rename the folder. You can rename or move the folder yourself while the project is closed.

To open a project, choose its folder or its `project.ruqoku` file with **File > Open project** (**Ctrl+O**). `project.ruqoku` holds settings only. Your story is in `items/`.

## Each item's folder

Every item in the tree has a folder in `items/`: documents, folders, pictures, PDFs, web pages, and **Manuscript**, **Research** and **Trash** themselves. The folder's name is the item's ID, 26 letters and digits that never change. Renaming or moving items changes their `item.toml` files, not the names or locations of their folders. To find an item's folder, right-click the item in the tree and choose **Show in file manager**.

| File | What it holds |
|---|---|
| `item.toml` | The title, the kind of item, its place in the tree, its icon, its label, status, keywords and custom fields, its target, whether it is included in export, its card positions, whether a folder recognises names or shows character portraits, a name page's reading and aliases, and where it came from while it is in the trash. |
| `text.txt` | The body of a document or a folder. |
| `synopsis.txt` | The synopsis, as plain text. |
| `notes.txt` | The notes, as plain text. A web page keeps your notes here too. |
| `comments.toml` | The document's [notes and illustrations](../writing/): revision notes, foreshadowing, links and picture placements, each with its position, quote, text and timestamp. |
| `snapshots/` | Snapshots. For each one, `<ID>.txt` holds the text and `<ID>.toml` its title, time, kind and character count. |
| `asset.png`, `asset.jpg` or another picture file | A picture copied into the project with **File > Import image…**. |
| `asset.pdf` | The original bytes of a PDF copied into the project with **File > Import PDF…**. |
| `page.html` and `assets/` | A web page saved for reading offline, and its pictures. |

An empty synopsis or empty notes have no file. A linked picture isn't copied. Its `item.toml` records the full path of the picture on your computer.

In `notes.txt`, a line reading `<!-- memo -->` between blank lines separates memos. Memo pictures, the cover and the regular editor's backdrop share the project's `memo-images/` folder. Keep this folder with the project. Removing a picture from a memo or changing the backdrop leaves the copy in place because it may still be in use.

An `item.toml` for one of the sample's scenes looks like this:

```toml
id = "01JCG8M3E7A4QX2T9K5W6B8RZD"
kind = "text"
title = "明日の切符"
parent = "01JCG8M1P2RRRRRRRRRRRRRRRR"
order = "V"
created = 2026-12-01T09:30:15Z
include_in_export = true
status = "st-01"
indent_assist = "default"

[target]
chars = 300
```

`kind` is `root`, `folder`, `text`, `image`, `pdf` or `webpage`. `parent` and `order` place the item under its parent. After you reorder the top-level folders, their `root_position` values give their order. The Web novel template's extra folders keep their roles in `root_role`, independently of their names and positions. Labels, statuses and keywords are stored as IDs that `project.ruqoku` defines, so renaming a label never touches an item's file.

A folder marked to recognise names has `recognise_names = true`. A name page keeps its names in a `[names]` table:

```toml
[names]
reading = "てんこうせい"
ruby = true
aliases = [{ text = "彼女", reading = "かのじょ", ruby = true }]
```

`reading` is how the title reads. Each alias has its `text` and, when it has one, its `reading`. `ruby = true`, for the title or an alias, writes the reading as ruby over that name. `off = true` stops the page's names being recognised. A page with none of these has no `[names]` table. See [Names](../names/).

`project.ruqoku` keeps the rule for where names get their ruby in its own `[names]` table, as `ruby = "first"` for the first place in each document or `ruby = "every"` for every place.

The `[editor]` table in `project.ruqoku` holds the project's palette choices, backdrop and paper opacity. A theme without a saved palette follows the application's [Editor settings](../settings/).

`comments.toml` keeps each note in a `[[comments]]` table. Here a phrase is linked to a foreshadowing note in another document:

```toml
[[comments]]
id = "01JF0000000000000000000003"
start_para = 0
start_off = 0
end_para = 0
end_off = 12
quote = "鍵を回す"
body = ""
created = "2026-12-15T15:00:00Z"
kind = "link"
target = "01JCG8M3E7A4QX2T9K5W6B8RZD"
target_note = "01JF0000000000000000000001"
```

| Key | What it holds |
|---|---|
| `id` | The note's ID, which a link to it names. |
| `start_para`, `start_off`, `end_para`, `end_off` | Where the phrase starts and ends: the paragraph, counted from 0, and the offset in it, in bytes of UTF-8. |
| `quote` | The phrase, shortened if it is long. When the text changes outside Ruqoku, the note finds its phrase again by it. |
| `body` | The note's text or an illustration's alternative text. A link has none. |
| `created` | When the note was made. |
| `kind` | `"foreshadowing"`, `"link"` or `"illustration"`. A revision note has no `kind`. |
| `resolved` | `true` once a revision note is resolved or a foreshadowing note paid off. Left out otherwise. |
| `target` | The ID of a link's document or an illustration's image item. |
| `target_note` | The ID of the foreshadowing note a link points at, in that document. A link to a whole document has none. |

A file written before notes had kinds reads as revision notes. A note of a kind Ruqoku doesn't know, or a link without a `target`, reads as a revision note. Ruqoku keeps a note's keys it doesn't know when it rewrites the file.

## The notation in text.txt

`text.txt` holds the body as plain text, one paragraph to a line. The full-width space that indents a paragraph is part of its line. Ruby and emphasis are written in brackets:

| In the editor | In `text.txt` |
|---|---|
| 潮待 with the reading しおまち | `｜潮待《しおまち》` |
| The standard emphasis dots on 明日 | `《《明日》》` |
| Another emphasis mark on 明日, such as filled circles | `｜明日《●》` |
| A 《 that is part of the text | `｜《` |

The other emphasis marks are written with one of these characters between the brackets: `﹅` `﹆` `•` `◦` `●` `○` `◉` `◎` `▲` `△`.

When Ruqoku reads a file, it also accepts a half-width `|` as the bar, and ruby without a bar after a run of kanji, as in `潮待《しおまち》`. The next time it saves that document, it writes the full-width `｜` before every ruby. A paragraph that holds nothing but the indent that the typing assists added is saved as an empty line.

## Line endings and encoding

- Ruqoku writes UTF-8 without a byte-order mark, with line feeds on every system. A `text.txt` with text ends with a line feed.
- It also reads Windows and old Mac line endings and a byte-order mark. The next save of that file writes line feeds.
- A `text.txt` that isn't valid UTF-8, such as one saved in Shift_JIS, opens read-only. Bytes that can't be read show as �, and the pane's header shows **Read-only**. Click **Read-only** to see **Rewrite as UTF-8**, which saves the text as it is shown, placeholder characters included, and makes the document editable.

Don't rewrite a Shift_JIS file this way, because the placeholder characters replace your text. Convert it to UTF-8 in another program first, or bring it in with **File > Import text files…**, which reads UTF-8, UTF-16 and Shift_JIS. See [Importing text](../import/).

## Hidden working files

`.ruqoku/` belongs to the computer the project is open on.

| File or folder | What it holds |
|---|---|
| `workspace.json` | The window's size, the panes and what they show, the caret in each document, the folders open in the tree, the inspector, and the last import and export settings. |
| `lock` | Present while the project is open. See [Saving and recovery](../saving/). |
| `journal/` | A record of an operation that changes several files, while it runs. |
| `recovery/` | Text written when Ruqoku stopped unexpectedly, until you use or discard it. |
| `cache/thumbnails/` | Small copies of pictures for cards. |

While Ruqoku saves a file, a temporary file whose name starts with a dot and ends in `.tmp` or `.next` appears beside it for a moment. Ruqoku removes any left over when it opens the project.

Don't edit these files. You can leave `.ruqoku/` out of backups and syncing. Deleting it while the project is closed resets the window's layout. Don't delete it after a crash before you have opened the project again, because it may hold unsaved text or an unfinished operation.

## Back up, sync and version control

- **Automatic ZIP backups** include `project.ruqoku`, `collections.toml`, `.gitignore`, `items/`, `history/` and `memo-images/` when present. They omit temporary files, `.ruqoku/`, Git history and other files at the top level. See [Saving and recovery](../saving/). To make a manual copy, close the project and copy the whole folder, hidden files included.
- **In a synced folder**, the lock travels with the project, so another computer sees the project as open while it is open here. Close the project on one computer and let the sync finish before you open it on another.
- **Under git**, the `.gitignore` that Ruqoku creates already leaves out `.ruqoku/`. Each item is its own folder of plain text, so a change shows up in only the files it touches. Ruqoku waits until git has finished before it reads the changed files.

An item's modified time comes from the times of its `item.toml`, `text.txt`, `synopsis.txt` and `notes.txt`. A copy, a sync or a checkout that doesn't keep file times makes every item look freshly edited. That changes **Modified** in the inspector and the outline, the **Recently edited** collection, and collection rules that use dates.

## Edit files by hand

You can change a project's files with other programs, even while the project is open. Ruqoku reads the change once the folder has been quiet for a second.

| What you change | What Ruqoku does |
|---|---|
| `text.txt`, `synopsis.txt` or `notes.txt` | It shows the new text. If you had unsaved changes to the same text, you choose which version to keep. See [Saving and recovery](../saving/). |
| A value in `item.toml`, such as `title` | It shows the change. It keeps keys it doesn't know when it rewrites the file. If the file can't be read, the item moves to **Recovered**. |
| `project.ruqoku` | It reloads the settings. A version it can't read is ignored while the project is open, and the project doesn't open next time. |
| `collections.toml` | It reloads the collections. A version it can't read is ignored while the project is open. When you next open the project, it starts with no collections and shows a notice. |
| A folder you add to `items/` | It takes the folder for an item. Without a readable `item.toml`, the folder is reported and appears in **Recovered**. Use **File > Import text files…** to bring in text instead. |
| A copy of an item's folder | The copy appears beside the original, with a notice that its ID didn't match its folder. Use **Duplicate** in the tree instead. |
| An item's folder that you delete | The item leaves the tree, with its snapshots. |
| Anything in `.ruqoku/` | Don't. |

Ruqoku leaves alone the files and folders it doesn't know in the project folder, such as a README or a `.git` folder. It never reads or writes through a symbolic link or a junction inside `items/`.

## Where settings live

Your settings belong to Ruqoku on each computer, not to a project. None of them travel with a project folder.

| What | Linux | macOS | Windows |
|---|---|---|---|
| Settings, shortcuts, imported fonts and focus-mode presets | `~/.config/ruqoku` | `~/Library/Application Support/Ruqoku` | `%APPDATA%\Ruqoku` |
| The list of recent projects | `~/.local/state/ruqoku` | `~/Library/Application Support/Ruqoku` | `%LOCALAPPDATA%\Ruqoku` |

- `settings.toml` holds your settings.
- `keymap.toml` holds the shortcuts you changed.
- `fonts/` holds the fonts you imported.
- `focus/` holds your focus-mode presets and their backdrop pictures.
- `recent.json` holds the recent projects on the start screen: each one's title, folder, length and when you last opened it.

On Linux, `$XDG_CONFIG_HOME` and `$XDG_STATE_HOME` take the place of `~/.config` and `~/.local/state` when they are set. The environment variables `RUQOKU_CONFIG_DIR` and `RUQOKU_STATE_DIR` move the two folders anywhere you like. To take your settings to another computer, copy the settings folder. [Fonts](../fonts/) explains what happens to a font that the other computer doesn't have. [Troubleshooting](../troubleshooting/) says where the log is.
