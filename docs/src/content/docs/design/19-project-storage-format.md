---
title: "19. Project storage format"
---

*Requirements prefixed `PF`. Milestone M1. Format version 1.*

## 19.1 Principles

- A project is a **folder**. Everything is a UTF-8 text file (no byte-order mark, line feeds) or an imported asset.
- **One folder per item.** Changing one item touches only that item's files, which keeps version-control diffs small and makes damage local.
- **Body text files contain nothing but the body**, in the canonical notation of §5.2. They can be opened in any editor and, for ordinary text, pasted into カクヨム as they are.
- File and folder names inside a project are ASCII identifiers, never titles, so Japanese titles cannot cause path-encoding, normalisation or length problems on any platform, and renaming an item never renames a file.
- Machine-local state lives apart from the story and is excluded from version control.

## 19.2 Layout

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

## 19.3 Item IDs

- **PF-4** An item ID is a ULID: 26 characters of Crockford base-32, time-ordered, generated when the item is created and never changed. It is the name of the item's folder and the way every other file refers to the item.

## 19.4 `project.ruqoku`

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

## 19.5 `item.toml`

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

## 19.6 Snapshots, history, collections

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

## 19.7 Format versioning

- **PF-9** `format` in `project.ruqoku` is an integer. A version of Ruqoku opens projects of its own format version and older.
- **PF-10** Opening an older format migrates it after copying the whole project (excluding `.ruqoku/`) to a sibling folder named `<project> (format N backup)`, and tells the user where the copy is.
- **PF-11** Opening a newer format is refused with a message naming the version of Ruqoku that wrote it.

## 19.8 Robustness on load

- **PF-12** Loading never fails as a whole because of one bad item. An unreadable `item.toml` is reported and its folder shown under **Recovered** with whatever text files it has.
- **PF-13** A cycle in `parent` references is broken at the newest item, which moves to **Recovered**. Duplicate `order` keys are tolerated; ties are broken by ID, and the duplicates are resolved by rebalancing the next time an item is placed between them (PF-19).
- **PF-16** Further structural faults are repaired the same way, in memory (AS-20): a fixed root missing from `items/` is recreated empty; an item whose folder name differs from the `id` in its `item.toml` is loaded under the folder name; an item whose parent cannot hold it (an image under Manuscript, a child of an image or web page) moves to **Recovered**; an item whose `parent` does not exist moves to **Recovered**.
- **PF-17** Symbolic links, junctions and other redirections inside `items/` are not followed. An item folder or file that is one is treated as unreadable and reported (SP-6).
- **PF-14** Body text that is not valid UTF-8 is opened read-only with invalid bytes shown as replacement characters, and the file is not rewritten unless the user confirms.
- **PF-15** A summary of everything repaired on load is shown once and written to the log.

## 19.9 Application folders

| Purpose | Linux | macOS | Windows |
|---|---|---|---|
| Configuration: `settings.toml`, `keymap.toml`, `fonts/`, `focus/` (presets and backdrops) | `$XDG_CONFIG_HOME/ruqoku/` | `~/Library/Application Support/Ruqoku/` | `%APPDATA%\Ruqoku\` |
| State: `recent.json`, window state | `$XDG_STATE_HOME/ruqoku/` | same as configuration | `%LOCALAPPDATA%\Ruqoku\` |
| Logs | `$XDG_STATE_HOME/ruqoku/logs/` | `~/Library/Logs/Ruqoku/` | `%LOCALAPPDATA%\Ruqoku\logs\` |
| Cache | `$XDG_CACHE_HOME/ruqoku/` | `~/Library/Caches/Ruqoku/` | `%LOCALAPPDATA%\Ruqoku\cache\` |
