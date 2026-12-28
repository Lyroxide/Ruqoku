---
title: The project folder
description: Project folder structure, project.toml, comments.toml, non-UTF-8 files, .ruqoku contents, Git/sync and app settings paths.
---

A project is a folder of plain UTF-8 `.txt` files and subfolders matching the tree. Open a project via its folder or `project.toml`, or pass multiple paths on the command line (`ruqoku "Book 1" "Book 2/project.toml"`). For text notation (`｜漢字《かんじ》`, `《《傍点》》`), see [Writing Japanese](../writing/).

## Filesystem layout

- Documents with children and folders with text store their own prose in `本文.txt` inside their folder; moving the last child out returns a document to a single `.txt` file. Moving an item to Trash moves it into `ごみ箱/`.
- Filenames keep Japanese text and spaces; OS-forbidden characters become `_`, long names shorten, and duplicates get ` (2)`, ` (3)` without changing tree titles. Linked images use `.link`; web pages use `.url`.
- Renaming the project in Settings does not rename the outer project folder (rename it yourself while closed).

## project.toml and comments.toml

`project.toml` stores project settings, labels, statuses, keywords, custom fields, targets, collections, `created` (used for the book number — do not edit) and `[[items]]` (`id`, `kind`, `title`, `path`, `parent`, `order`, `root_role`, `recognise_names`, `[items.names]`). Never change item `id`s by hand.

Each document's notes, foreshadowing, links and illustration placements live in `.ruqoku/data/attachments/<id>/comments.toml` as `[[comments]]` tables:

| Key | Purpose |
|---|---|
| `id` | Stable note ID referenced by links |
| `start_para`, `start_off`, `end_para`, `end_off` | 0-based paragraph index and UTF-8 byte offsets |
| `quote`, `body`, `created` | Anchored phrase (used to relocate after external edits), note/alt text (`""` for links), timestamp |
| `kind` | `"revision"`, `"foreshadowing"`, `"link"`, or `"illustration"` |
| `resolved` | `true` when resolved/paid off (omitted otherwise) |
| `target`, `target_note` | Target item ID (and target foreshadowing note ID for payoff links) |

Missing required keys (`kind`, `quote`, `body`, plus `target` for links/illustrations) flag the file unreadable in **Comments**; extra keys are preserved.

## Encoding and non-UTF-8 files

Ruqoku writes UTF-8 without BOM and LF line endings on all systems (reading CRLF/CR/BOM cleanly). Text files that are not valid UTF-8 (e.g. Shift_JIS) open **Read-only** decoded as in [Import](../import-export/); verify the text, then click **Read-only > Rewrite as UTF-8** (the original is backed up to `.ruqoku/originals/`). Non-UTF-8 synopses and notes convert on first edit.

## Inside .ruqoku/

**Keep `.ruqoku/data/` with your project** in backups, sync and Git; never delete `.ruqoku/` to reset layout.

| Path | Contents |
|---|---|
| `data/attachments/<id>/` | `synopsis.txt`, `notes.txt` (`<!-- memo -->` dividers), `comments.toml`, `snapshots/` (`.txt` + `.toml`), offline web pages (`page.html` + `assets/`) |
| `data/memo-images/` | Memo images, Collections cover, editor backdrop image |
| `data/history/` | Monthly writing history |
| `data/layouts.json` | Named [pane layouts](../panes/) |
| `originals/` | Originals from UTF-8 rewrites, conflict resolution and crash recovery (excluded from ZIP backups; safe to delete after verifying) |
| `workspace.json` | Last session windows, panes, carets, expanded folders, export/import prefs, [Proofread](../proofreading/) options/lists, floating memo slips |
| `lock`, `journal/`, `recovery/` | Open lock, in-flight multi-file journal, crash recovery drafts |
| `files.json`, `cache/` | Local rename tracking and thumbnail cache |

## Sync, Git and manual edits

- **Sync and Git:** Sync visible folders, `project.toml` and `.ruqoku/data/` together while closed. macOS NFD decomposed filenames match automatically. The generated `.gitignore` excludes local state while keeping `.ruqoku/data/`. Preserve file timestamps when copying so Modified dates stay accurate.
- **Manual edits:** New folders, `.txt` files (and media outside **原稿**) auto-appear; folders with only unrelated files stay ignored; symlinks and junctions are skipped. Missing synced items keep `missing = true` in `project.toml` and reattach notes/snapshots if restored to the same path. Prefer the tree for moves/renames; never touch `.tmp` or `.next` files.

## Application settings and state folders

Application-level data is per computer and never moves with a project folder:

| Data | Linux | macOS | Windows |
|---|---|---|---|
| Config (`settings.toml`, `keymap.toml`, `fonts/`, `focus/`, `project-templates/`) | `~/.config/ruqoku` (or `$XDG_CONFIG_HOME/ruqoku`) | `~/Library/Application Support/Ruqoku` | `%APPDATA%\Ruqoku` |
| State (`recent.json`, and `logs/` on Linux/Windows) | `~/.local/state/ruqoku` (or `$XDG_STATE_HOME/ruqoku`) | `~/Library/Application Support/Ruqoku` | `%LOCALAPPDATA%\Ruqoku` |

Override with `RUQOKU_CONFIG_DIR` and `RUQOKU_STATE_DIR` (on macOS, logs stay at `~/Library/Logs/Ruqoku` regardless of `RUQOKU_STATE_DIR`; see [Troubleshooting](../troubleshooting/)).
