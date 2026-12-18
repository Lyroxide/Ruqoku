---
title: Copying and exporting
description: Copy text for posting to カクヨム or 小説家になろう, and export the manuscript as text files.
---

There are two ways to take your story out of Ruqoku. **Copy for posting** puts the text on the clipboard, ready to paste into a posting site. **Export** writes text files to a folder. Both turn ruby and emphasis into the notation you choose and check the text against the site's rules. Ruqoku never posts anything itself.

## What goes out

- Every document and folder with text in the chosen items goes out, in the order of the tree or of the collection.
- An item whose **Include in export** box is cleared in the inspector's **Details** tab is left out. See [Planning](../planning/).
- Empty documents are skipped.
- Synopses and notes never go out. Neither do fonts or vertical layout, because the result is plain text.

Between two documents Ruqoku puts blank lines, and a separator line if you set one. The defaults are in **Settings > Project**:

| Setting | Default |
|---|---|
| **Blank lines between documents** | 1, from 0 to 5. |
| **Separator line between documents** | None. Type a line such as `＊　＊　＊`. |

With a separator line, at least one blank line goes on each side of it.

## Choose a profile

A profile is the notation the text is written in.

| Profile | Ruby | Emphasis |
|---|---|---|
| **カクヨム** | `｜潮待《しおまち》` | `《《明日》》` |
| **小説家になろう** | `｜潮待《しおまち》` | `｜明《・》｜日《・》`, a mark on each character |
| **Plain text, readings in parentheses** | `潮待（しおまち）` | Left out. |
| **Plain text, no readings** | `潮待` | Left out. |

In the two site profiles, a literal `《` in your text is written as `｜《`, so the site shows it as it is. The 小説家になろう profile also puts `｜` before a literal parenthesis that follows kanji and holds up to 10 kana, such as `東京（とうきょう）`, so the site doesn't read it as ruby. In 小説家になろう emphasis, spaces and punctuation get no mark.

Two settings in **Settings > Project** change how emphasis is written:

- **小説家になろう emphasis character** is the mark the 小説家になろう profile uses. It is the middle dot `・` at first. You can choose any emphasis mark instead, such as `﹅`.
- **Keep explicit marks when posting** is off at first. Turn it on to keep a mark you chose for some emphasis, such as open sesame or a circle. Both site profiles then write that emphasis as the mark on each character, such as `｜明《﹅》｜日《﹅》`. While it is off, all emphasis is written the profile's usual way.

## Copy for posting

1. Show what you want to copy. Ruqoku copies one of these:
   - The document open in the active pane.
   - Every document in a Continuous view.
   - The selected cards in Cards or the outline, or the whole view when nothing is selected.
   - The selected items, when the tree has the focus.
   - The selected items, or the whole collection, when the collections list has the focus.

   Like export, it copies only documents in **Manuscript**.
2. Press **Ctrl+Shift+C**, or choose **File > Copy for posting…**.
3. Click a profile to copy, or choose one with **Up** and **Down** and press **Enter**. Press **Esc** to cancel.
4. Paste the text into the site's editor, and check it in the site's own preview before you publish.

The list shows the profiles in the order of the table above, and the profile you used last is selected.

A notice confirms the copy, such as **Copied 3,200 chars for カクヨム**. When the checks below find problems, the notice lists up to 20 of them and stays until you close it. Click a problem to go to its place in the text.

To copy in one profile without the list, use **File > Copy as**: **Copy for カクヨム**, **Copy for 小説家になろう**, **Copy as plain text with readings** and **Copy as plain text**. They have no default shortcut. You can give them keys in [Keyboard shortcuts](../shortcuts/). The tree's context menu also has **Copy for posting…** for the selected items.

**Ctrl+C** in the editor is for editing. It copies the selection in Ruqoku's own notation, which カクヨム also reads. **Edit > Copy selection as plain text** copies the selection without readings or notation.

## Posting checks

Ruqoku checks the text against the rules of the site the profile is for. A problem never stops the copy or the export.

| Check | カクヨム | 小説家になろう |
|---|---|---|
| Ruby base too long | Over 20 characters | Over 10 characters |
| Reading too long | Over 50 characters | Over 10 characters |
| Symbols in ruby | No check | `&`, `"`, `<` or `>` in the base or the reading |
| Bar before emphasis | A `｜` just before emphasis, which the site may read as ruby | No check |
| Too short | No check | Under 200 characters |
| Too long | No check | Over 70,000 characters |

Each problem is reported in words, such as **Ruby base longer than 10 characters**.

The length checks count the characters of the whole copy, or of each exported file, without spaces. See [Targets and statistics](../targets/). The plain-text profiles have no checks.

The ruby box checks a reading against the ruby limits of both sites as you type it. When the base or the reading goes over a site's limits, the box says so, for example **Exceeds the ruby limits of 小説家になろう**. See [Writing Japanese](../writing/).

## Export text files

1. Choose **File > Export…**, or press **Ctrl+Shift+E**. To export particular items, select them in the tree and choose **Export…** from its context menu.
2. Choose the scope, the profile and how the text is cut into files. The right side of the dialog shows the files under **Files to write**.
3. Read the opening of a file below the list, up to 40 lines, as it will be written. With several files, click one in the list to choose which.
4. Click **Export…**, choose a folder, and click **Export here**.

Press **Esc** or click **Cancel** to close the dialog without exporting.

The bottom bar gives the number of files and characters, and the number of problems the checks found. Problems are listed in red under their file.

### Scope

| Scope | What it exports |
|---|---|
| **Manuscript** | Everything in **Manuscript**. |
| **Selection** | The items selected in the tree, with their contents. |
| **Document** | The document open in the active pane. |
| **Collection** | The members of a collection. A menu beside the scope picks which one. It appears when the project has collections. |

A scope with nothing in it can't be chosen. Export takes only items that are in **Manuscript**, whatever the scope.

The dialog opens with **Selection** when you start it from the tree's context menu. It opens with **Collection** when the active pane shows a collection or the collections list has the focus. Otherwise it opens with **Manuscript**.

### Text

| Setting | What it does |
|---|---|
| **Profile** | The notation, as described above. The profile you used last is chosen at first. |
| **Titles** | **Omit** writes no titles. **File’s title as its first line** starts each file with the title of the item it is made from. **Every document’s title** puts each document's title before its text. A blank line follows each title. |
| **Revision notes** | **Omit** leaves revision notes out (the default for posting). For self-proofreading, choose **After each paragraph** or **At end of document** (either **open** notes only or **all** notes including resolved ones) to include each note with its quoted phrase and timestamp. Foreshadowing notes and links are never exported. |
| **Blank lines between** | The blank lines between documents in one file, from 0 to 5. |
| **Line** | A separator line between documents, or nothing. Type it, or pick one of the **Common lines**: `＊　＊　＊`, `◇　◇　◇`, `＊＊＊` or `――――`. |

**Blank lines between** and **Line** start from the project's settings. A change in the dialog applies to that export only.

### Files

| Split | One file for |
|---|---|
| **One file** | The whole scope. |
| **One per top-level item** | Each item at the top of the scope, with everything inside it. For the manuscript, each item directly in **Manuscript**. This is the default. |
| **One per item at depth 2** | Each item one level further down, such as each episode in a chapter. An item at the top with text of its own gets a file for that text. |
| **One per document** | Each document and each folder with text. |

**File names** is a pattern for each file's name. It is `{n}_{title}.txt` at first.

- `{n}` is the file's number, with at least two digits: 01, 02 and so on.
- `{title}` is the title of the item the file is made from. A file of the whole manuscript takes the project's title.
- `{parent}` is the title of that item's parent. For an item directly in **Manuscript**, it is the project's title.

Characters that a file name can't hold are replaced. When two files would get the same name, the second gets a number, such as `第一話 (2).txt`. Very long names are shortened. The field can't be empty.

Click **Line endings and encoding** to show two more settings:

| Setting | Choices |
|---|---|
| **Line endings** | **LF** or **CRLF**. CRLF is the default on Windows, and LF on macOS and Linux. |
| **Encoding** | **UTF-8** or **UTF-8 with BOM**. Files are always UTF-8. |

### Choose the folder

Ruqoku doesn't write into the project folder. If you choose a folder inside it, a notice asks you to choose one outside.

If some of the files already exist in the folder, Ruqoku asks before it replaces them. Click **Replace** to go on.

When the files are written, a notice such as **Exported 4 files to /home/you/Documents (カクヨム)** lists any problems. Click **Open folder** in it to see the files.

If a document can't be read, nothing is exported, and a notice names the document.

The profile you choose is remembered for the next copy or export. The other choices start from their defaults each time.
