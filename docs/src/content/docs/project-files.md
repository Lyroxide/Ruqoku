---
title: The project folder
description: What a Ruqoku project folder holds, how its text files are written, what you can edit with other programs, and where Ruqoku keeps its settings.
---

A Ruqoku project is a folder of ordinary files. The text is UTF-8 and opens in any text editor. This page is for when you want to back up a project, keep it in a synced folder or under version control, or read and edit its files outside Ruqoku.

## What a project folder holds

The folders and documents in the tree are the folders and files you see on disk. Here is the sample project, **鷺坂の白地図**:

```
鷺坂の白地図/
├── project.toml
├── 原稿/
│   └── 十一月の測量/
│       ├── 赤鉛筆の印.txt
│       ├── 蔦の奥.txt
│       └── 四番地の灯.txt
├── 登場人物と舞台/
│   ├── 三宅.txt
│   ├── 園部.txt
│   ├── 笠井.txt
│   └── 鷺坂.txt
├── 資料/
│   └── 鷺坂の調査メモ.txt
├── ごみ箱/
├── .gitignore
└── .ruqoku/
    └── data/
        └── attachments/
```

Choose **File > Open project** (**Ctrl+O**) and select the folder or `project.toml`. You can also use **Open with** in your file manager to open that file in Ruqoku. Your prose lives in the `.txt` files, not in the project index. Right-click an item and choose **Show in file manager** to go straight to it.

To open several projects together, select more than one in the file picker where supported, or pass their paths on the command line, for example `ruqoku "Book 1" "Book 2/project.toml"`. Each project folder opens in its own window. If `project.toml` cannot be read, check the detail below the message. It can identify a missing `[roots]` entry, an invalid item ID or a path used twice.

## Names and folders

- Rename or move a chapter in the tree and its folder and contents follow. Moving an item to **Trash** moves its file into `ごみ箱/`. Reordering siblings changes their order in the index, not the sort order in your file manager.
- A document is a text file. If you add children to it, it becomes a folder and its own text moves to `本文.txt` inside. Moving its last child out turns it back into a file. A folder with its own text also uses `本文.txt`.
- Ruqoku keeps Japanese names and spaces. It replaces characters such as `/` and `?` with `_`, shortens very long names, and distinguishes duplicates with ` (2)`, ` (3)` and so on. The tree still shows your original titles.
- Pictures and PDFs copied into the project have their own filenames. A `.link` file points to a linked picture on your computer; the picture itself isn't copied. A `.url` file holds a web address.
- The project folder takes its name from the title you gave at creation. Changing the title in project settings doesn't rename that outer folder. Move or rename it yourself with the project closed.

## The project index

`project.toml` holds project settings, labels, statuses, keywords, custom fields, targets, collections and tree order. Each `[[items]]` entry records a path relative to the project folder and a stable key. For example, here are some fields from the sample:

```toml
[[items]]
id = "scene-1-mark"
kind = "text"
title = "赤鉛筆の印"
path = "原稿/十一月の測量/赤鉛筆の印.txt"
parent = "chapter-1"
order = "F"
```

`id` is how collections, notes and card links refer to a document even when you change its title or move it. Don't change these keys by hand. `kind` is `root`, `folder`, `text`, `image`, `pdf` or `webpage`. `parent` and `order` place the item in the tree. The Web novel template's extra folders keep their roles in `root_role`, independently of their names and positions.

A folder marked to recognise names has `recognise_names = true`. A name page keeps its names in a `[items.names]` table:

```toml
[items.names]
reading = "てんこうせい"
ruby = true
aliases = [{ text = "彼女", reading = "かのじょ", ruby = true }]
```

`reading` is how the title reads. Each alias has its `text` and, when it has one, its `reading`. `ruby = true`, for the title or an alias, writes the reading as ruby over that name. `off = true` stops the page's names being recognised. A page with none of these has no `[items.names]` table. See [Names](../names/).

`project.toml` keeps the rule for where names get their ruby in its own `[names]` table, as `ruby = "first"` for the first place in each document or `ruby = "every"` for every place.

The `[editor]` table in `project.toml` holds the project's backdrop and paper opacity. A project without a backdrop has no `[editor]` table. The colours of the page come from the theme in [Settings > Appearance](../settings/), not from the project.

`created` is when the book was begun, by the clock and time zone of the computer you began it on. The book's number is worked out from it, so leave it as it is.

`comments.toml` keeps each note in a `[[comments]]` table. Here a phrase is linked to a foreshadowing note in another document:

```toml
[[comments]]
id = "note-2026-12-15_15-00-00.000000Z"
start_para = 0
start_off = 0
end_para = 0
end_off = 12
quote = "鍵を回す"
body = ""
created = "2026-12-15T15:00:00Z"
kind = "link"
target = "scene-1-mark"
target_note = "note-2026-12-15_14-30-00.000000Z"
```

| Key | What it holds |
|---|---|
| `id` | The note's ID, which a link to it names. |
| `start_para`, `start_off`, `end_para`, `end_off` | Where the phrase starts and ends: the paragraph, counted from 0, and the offset in it, in bytes of UTF-8. |
| `quote` | The phrase, shortened if it is long. When the text changes outside Ruqoku, the note finds its phrase again by it. |
| `body` | The note's text or an illustration's alternative text. A link has `body = ""`. |
| `created` | When the note was made. |
| `kind` | `"revision"`, `"foreshadowing"`, `"link"` or `"illustration"`. |
| `resolved` | `true` once a revision note is resolved or a foreshadowing note paid off. Left out otherwise. |
| `target` | The ID of a link's document or an illustration's image item. |
| `target_note` | The ID of the foreshadowing note a link points at, in that document. A link to a whole document has none. |

Every note needs a `kind`, a `quote` and a `body`, even when the text is empty. Links and illustrations also need a `target`. If a required key is missing or the kind is unknown, the **Comments** tab reports that it can't read the file. Ruqoku keeps extra keys when it rewrites a note.

If `comments.toml` becomes unreadable while the document is open, the warning appears above the last notes Ruqoku could read. Once you repair the file, Ruqoku reloads the notes unless you have edits of your own to resolve.

## Text notation

A file such as `赤鉛筆の印.txt` holds the body as plain text, one paragraph to a line. The full-width space that indents a paragraph is part of its line. Ruby and emphasis are written in brackets:

| In the editor | In the file |
|---|---|
| 鷺坂 with the reading さぎさか | `｜鷺坂《さぎさか》` |
| The standard emphasis dots on 余白 | `《《余白》》` |
| Another emphasis mark on 余白, such as filled circles | `｜余白《●》` |
| A 《 that is part of the text | `｜《` |

The other emphasis marks are written with one of these characters between the brackets: `﹅` `﹆` `•` `◦` `●` `○` `◉` `◎` `▲` `△`.

When Ruqoku reads a file, it also accepts a half-width `|` as the bar, and ruby without a bar after a run of kanji, as in `鷺坂《さぎさか》`. The next time it saves that document, it writes the full-width `｜` before every ruby. A paragraph that holds nothing but the indent that the typing assists added is saved as an empty line.

## Line endings and encoding

- Ruqoku writes UTF-8 without a byte-order mark, with line feeds on every system. A document with text ends with a line feed.
- It also reads Windows and old Mac line endings and a byte-order mark. The next save of that file writes line feeds.
- A text file that isn't valid UTF-8, such as one saved in Shift_JIS or UTF-16, opens read-only, and the toolbar shows **Read-only**. Ruqoku works out its encoding as [importing](../import/) does and shows its text. Characters that can't be read show as �.
- To edit such a document, check that its text reads correctly, click **Read-only** and choose **Rewrite as UTF-8**. This saves the text as it is shown.
- Until a document is rewritten, its file stays as it is. It can't be split, merged or restored from a snapshot, and replacing across the project leaves its text alone.
- Notes and synopses in another encoding are read the same way. You can edit them at once, and the first edit saves them as UTF-8.

Before Ruqoku replaces a file that isn't valid UTF-8, it copies the original to `.ruqoku/originals/`. If the text was read wrongly, open that copy in another editor and save it as UTF-8.

## What to keep in .ruqoku

**Keep `.ruqoku/data/` with your project.** The hidden folder holds both project material and temporary working files. Don't exclude the whole folder from backups or delete it to reset your layout.

| Inside `.ruqoku/` | What it holds |
|---|---|
| `data/attachments/<key>/` | An item's `synopsis.txt`, `notes.txt`, `comments.toml`, snapshots and offline web pages (`page.html` and `assets/`). The key is the item's `id` in `project.toml`. Empty notes and synopses have no file. |
| `data/memo-images/` | Pictures used in memos, the cover and the editor backdrop. |
| `data/history/` | One writing history file per month. |
| `data/layouts.json` | [Pane layouts](../panes/) saved by name, independent of the last session. Each layout includes the side panel's top-level folder (`tree_root`) and any separate windows. |
| `originals/` | Originals of files converted to UTF-8, and copies set aside during recovery or conflict resolution. A number is added when a name is taken. These copies aren't included in scheduled backups. You can delete them once you've checked the rewritten text. |
| `workspace.json` | The last session's windows, panes, carets, expanded folders, inspector, import and export settings, [proofreading options and lists](../proofreading/), and which memos lie on the page or are tucked into the band. The memos' own text stays in `notes.txt`. Each saved caret includes its scroll position, and each outline column needs both a width and a visibility setting. |
| `lock`, `journal/` and `recovery/` | The open-project lock, unfinished operations and text saved after a crash. See [Saving and recovery](../saving/). |
| `files.json` and `cache/` | Local file information for detecting renames and cached thumbnails. |

In `notes.txt`, a line reading `<!-- memo -->` between blank lines separates memos. Each snapshot has two files in `snapshots/` with the same timestamp: a `.txt` for the text and a `.toml` for its title, time, kind and character count.

## Back up, sync and version control

- **Automatic ZIP backups** include `project.toml`, the tree folders, `.ruqoku/data/` and `.gitignore` when present. They omit temporary files, local window state, Git history and unrelated files at the top level. To make a manual copy, close the project and copy the whole folder, including hidden files.
- **Sync** the visible folders, `project.toml` and `.ruqoku/data/` together. Close the project and let syncing finish before opening it on another computer. Archives made on a Mac and some network drives store the voicing mark of a kana such as が separately in file names. Ruqoku still matches those files to their notes and places in the tree.
- **Git:** The supplied `.gitignore` leaves out local state but keeps `.ruqoku/data/`. If you have your own ignore rules, check that this folder is included. Ruqoku waits for active Git locks before reloading changes. It ignores locks untouched for a minute.

The inspector, outline and collections use the item's own modification time and the times of its body, synopsis and notes. Times are shown with the local clock offset for that date, including daylight saving time. Copying files without preserving timestamps may make them look recently edited.

## Edit files by hand

You can edit the UTF-8 files in another editor. Ruqoku checks for changes after a second of quiet, and again when you open the project. If both editors changed the same text, you choose which version to keep.

New folders and `.txt` files inside the tree appear automatically. New files found together in a folder follow its existing items in filename order. PDFs and supported pictures outside **Manuscript** can also appear this way. If you move a folder containing known pictures or PDFs into **Manuscript** outside Ruqoku, those items appear under **Recovered** in **Research**. Their files stay where they are until you save the repairs. A folder containing only unrelated files, such as `references.md`, stays outside the tree, as do files next to `project.toml`. Ruqoku skips inaccessible folders and does not follow symbolic links or junctions.

If a document or folder disappears during a sync, it leaves the tree but keeps its entry in `project.toml` with `missing = true`. Return it to the same place to get its notes, snapshots, order and collection memberships back, even if you've closed the project in the meantime. A missing entry is not a backup of the text.

For moves and renames, prefer the tree. Ruqoku can recognise a file moved on the same computer, but a copy followed by deletion or a sync to another device may look like a new file. Use **Duplicate** to copy an item with its metadata. Deleting a text file in the file manager bypasses **Trash**.

A change to `project.toml` reloads the project settings and tree. If it is malformed, Ruqoku keeps the open version in memory. Fix the file before reopening. Leave hidden working files and temporary files ending in `.tmp` or `.next` alone.

## Where settings live

Your settings belong to Ruqoku on each computer, not to a project. None of them travel with a project folder.

| What | Linux | macOS | Windows |
|---|---|---|---|
| Settings, shortcuts, imported fonts and focus-mode presets | `~/.config/ruqoku` | `~/Library/Application Support/Ruqoku` | `%APPDATA%\Ruqoku` |
| The list of recent projects | `~/.local/state/ruqoku` | `~/Library/Application Support/Ruqoku` | `%LOCALAPPDATA%\Ruqoku` |

- `settings.toml` holds your settings and the themes you made.
- `keymap.toml` holds the shortcuts you changed.
- `fonts/` holds the fonts you imported.
- `focus/` holds your focus-mode presets and their backdrop pictures.
- `recent.json` holds the recent projects on the start screen: each one's title, folder, length and when you last opened it. It also keeps what the covers show without opening the project: when the book was begun, its target, deadline and writing days, the scene you were last in and the last line of that scene. If you had no scene open, it keeps the one before, or else the first scene of the book. **Remove from list** on the start screen removes a project's entry. A folder whose path can't be represented as Unicode appears only for the current session; the other entries are still saved.

Each entry in `recent.json` needs a character count and cover details. Ruqoku skips unreadable entries and keeps the rest. Open a missing project from its folder to put it back on the start screen. The project files aren't affected.

On Linux, `$XDG_CONFIG_HOME` and `$XDG_STATE_HOME` take the place of `~/.config` and `~/.local/state` when they are set. The environment variables `RUQOKU_CONFIG_DIR` and `RUQOKU_STATE_DIR` move the two folders anywhere you like. To take your settings to another computer, copy the settings folder. [Fonts](../fonts/) explains what happens to a font that the other computer doesn't have. [Troubleshooting](../troubleshooting/) says where the log is.
