---
title: Copying and exporting
description: Preview vertical pages, export a PDF, EPUB, DOCX or text files, and copy text for nine Japanese publishing sites.
---

Press **F8** to see the current document on paper. Use **File > Export…** (**Ctrl+Shift+E**) to write files, or **Copy for posting** to put text on the clipboard. Ruqoku never posts anything itself.

## What goes out

- Every document and folder with text in the chosen items goes out, in the order of the tree or of the collection.
- An item whose **Include in export** box is cleared in the inspector's **Details** tab is left out. See [Planning](../planning/).
- Empty documents are skipped. A document with only an illustration still goes into a PDF, EPUB or DOCX.
- Synopses and memos stay in the project. Only text files and text copied for posting can include revision notes.

## Automatic numbering

You can call a scene `駅での再会` in the tree and publish it as `第一話`. For text files, set **Headings** to **Heading per document**, then choose **Episode (第一話)** under **Heading style**. To name the files the same way, choose **One per document** and set **File names** to `{heading}.txt`. The default `{n}_{title}.txt` still includes your working title.

Ruqoku numbers the headings from one in the order they go out. Empty, excluded and illustration-only documents don't take a number. Numbering continues across files, but starts at one for a selection, a single document or a collection. Reorder the scenes and export again to renumber them. Nothing changes in the tree or in your text.

**Heading style** is shared by text and book exports. Choose **Original title** to use your own titles, or use `第一話`, `第1話`, `第一章` or `第1章`. **Copy for posting** doesn't insert headings.

## Print preview

Open a document in **Manuscript** and press **F8** or choose **File > Print preview**. The **…** menu of the toolbar (**Pane menu**) has it too. The preview opens near the caret. It shows vertical pages even when you're editing horizontally.

Choose a layout and check the page number. Use **Zoom in** for a closer look at ruby and punctuation. **Left** or **Page Down** turns to the next page, **Right** or **Page Up** to the previous one. **Home** and **End** go to the first and last pages. Press **F8** again, press **Esc** or click **Back to editing** to resume writing.

The preview and PDF use the same glyphs and page breaks for the same layout. To check page numbers across the whole manuscript, choose **PDF** and the **Manuscript** scope in **Export…**.

## Export a book

1. Choose **File > Export…**. Under **Format**, change **Text** to **PDF**, **EPUB** or **DOCX**.
2. Choose the scope: **Manuscript**, the tree **Selection**, the current **Document** or a **Collection**. Check the pages for PDF or the **Contents** list for EPUB and DOCX.
3. Click **Export…**, choose a folder outside the project, and click **Export here**. Ruqoku writes one file named after the project and asks before replacing an existing file.

Each document starts on a new page in PDF and DOCX, or a new chapter in EPUB. **Heading style** sets the chapter names in the EPUB table of contents and the running heads of book-size PDFs. A4 layouts have no running heads. For DOCX, numbered headings become Word bookmarks; original working titles aren't written to the file.

These formats don't add headings to the body. To print a heading in the text, write it in the document.

### PDF for print or submission

Choose the layout that matches your paper and column count. For example, **40字×34行** means 40 characters down and 34 columns across, starting at the right.

| Paper | Characters × columns | Type |
|---|---|---|
| A6 paperback (bunko, 105 × 148 mm) | 42 × 17 | 8 pt |
| B6 (128 × 182 mm) | 42 × 17 | 10 pt |
| A5 (148 × 210 mm) | 42 × 17 | 11.5 pt |
| A4 landscape | 40 × 34 | 12 pt |
| A4 portrait | 42 × 17 | 16 pt |
| A4 landscape, manuscript paper (原稿用紙) | 20 × 20 | 22 pt, ruled cells |

Book sizes have a running title and a page number at the outer edge. The A4 layouts omit the running title and project author and keep punctuation inside the column. Check the contest's rules before submitting. The project title is still in the file name and metadata.

Ruqoku uses your vertical writing font and embeds the glyphs it needs. The paper layout sets the printed type size and spacing, so changing the size on screen doesn't change the printout. The PDF keeps ruby, emphasis and your **Horizontal-in-vertical** setting.

On the A4 grids, a long reading can use free space beside adjacent cells without moving the text. Ruqoku won't shrink ruby below one third of the body size. If a reading still won't fit, the preview shows the document's title from the tree and the base text, even with numbering on. Shorten or split the ruby, or choose another layout.

If a character is missing, choose a [font](../fonts/) that has it or replace the character. Emoji can't be printed. If a font doesn't allow embedding the glyphs used in the PDF, the preview names it, even if it's a fallback. Choose another vertical writing font before exporting.

### EPUB for a reader or tablet

EPUB 3 turns pages right to left and sets the text vertically, with ruby, emphasis and horizontal-in-vertical numbers. The text reflows: the reader's screen, fonts and settings decide where pages break. Check the exported file in the reader you plan to use.

To include a cover, first click the cover at the top of the **Collections** panel and choose a picture. Then turn on **Include project cover** in EPUB export. It's off by default.

Every EPUB of a project carries the same identifier, so a file you export again can be recognised as the same book. The file also carries the book's [number](../getting-started/).

### DOCX for editing

Choose the paper layout as for PDF. Ruqoku writes editable vertical Japanese text with Word ruby, the closest available emphasis marks and a document grid for the chosen character and column counts. Word and other readers lay out the pages using the fonts available to them. Check the result there before submitting. Only PDF draws the ruled cells on manuscript paper.

### Illustrations between paragraphs

Choose **Edit > Insert illustration…** and select an image from **Research**. It goes after the current paragraph, or takes its place if the paragraph is empty. You can edit its alternative text in the inspector. See [Writing Japanese](../writing/).

The picture gets its own page in print and its own place in the EPUB reading order. If a picture is missing, restore it or remove the placement before exporting the book. Posting copies and text files leave out both pictures and alternative text.

With automatic numbering on, a document containing only illustrations appears as `挿絵` in the EPUB table of contents and gets no Word bookmark. A document with both text and illustrations gets one number as usual.

If Ruqoku can't read a document's `comments.toml`, it stops book export so pictures won't be left out. After repairing the file or [resolving a save conflict](../saving/), reopen the preview to check the placements.

## Text files and posting

Text files and posting copies leave out fonts and page layout. Between two documents Ruqoku puts blank lines, and a separator line if you set one. The defaults are in **Settings > Project**:

| Setting | Default |
|---|---|
| **Blank lines between documents** | 1, from 0 to 5. |
| **Separator line between documents** | None. Type a line such as `＊　＊　＊`. |

Ruqoku leaves at least one blank line on each side of the separator. To indent the separator, start it with full-width spaces. A line of spaces alone counts as empty.

### Choose a profile

A profile is the notation the text is written in.

| Profile | Ruby | Emphasis |
|---|---|---|
| **カクヨム** | `｜鷺坂《さぎさか》` | `《《余白》》` |
| **小説家になろう** | `｜鷺坂《さぎさか》` | `｜余《・》｜白《・》`, a mark on each character |
| **アルファポリス** | `#鷺坂__さぎさか__#` | `《《余白》》` |
| **ハーメルン** | `｜鷺坂《さぎさか》` | `《《余白》》` |
| **pixiv小説** | `[[rb:鷺坂 > さぎさか]]` | `[[emphasismark:余白>﹅]]` |
| **ノベルアップ＋** | `｜鷺坂《さぎさか》` | `｜余《・》｜白《・》` |
| **TALES** | `｜鷺坂《さぎさか》` | `《《余白》》` |
| **note** | `｜鷺坂《さぎさか》` | `｜余《・》｜白《・》` |
| **エブリスタ** | `｜鷺坂《さぎさか》` | `《《余白》》` |
| **Plain text, readings in parentheses** | `鷺坂（さぎさか）` | Left out. |
| **Plain text, no readings** | `鷺坂` | Left out. |

カクヨム, 小説家になろう, ノベルアップ＋ and エブリスタ write a literal `《` as `｜《`. 小説家になろう also protects parentheses after kanji containing up to 10 kana, as in `東京（とうきょう）`. ハーメルン writes a literal `《《` as `《！《` and splits emphasis longer than 100 characters into adjacent runs.

Two settings in **Settings > Project** change how emphasis is written:

- **Emphasis character for ruby dots** sets the mark for 小説家になろう, ノベルアップ＋ and note. The default is `・`. Per-character marks skip spaces and punctuation.
- **Keep explicit marks when posting** writes individually chosen marks as ruby on each character, such as `｜明《﹅》｜日《﹅》`, using the destination's ruby notation. It is off by default. pixiv小説 always preserves explicit marks in its own tag.

## Copy for posting

1. Show what you want to copy. Ruqoku copies one of these:
   - The document open in the active pane, without the items under it.
   - Every document in a Continuous view.
   - The selected cards in Cards or the outline, or the whole view when nothing is selected.
   - The selected items, when the tree has the focus.
   - The selected items, or the whole collection, when the collections list has the focus.

   Like export, it copies only documents in **Manuscript**.
2. Press **Ctrl+Shift+C**, or choose **File > Copy for posting…**.
3. Choose the profile in **Posting to**, or change it with **Up** and **Down**. The one you used last is chosen at first.
4. Read the text at the right, as it will be copied, and what the checks found under **Check**. **Show** closes the dialog and goes to the place in your text.
5. Click **Copy**, or press **Enter**. Press **Esc** to cancel.
6. Paste the text into the site's editor, and check it in the site's own preview before you publish.

**Scope** changes what is copied: what you chose in step 1, the document in the active pane or the whole **Manuscript**. **Revision notes** is **Omit** each time. Choose another setting to copy your notes with the text, for example to send a draft to someone for comments. An empty preview leaves the clipboard unchanged.

If the notes file cannot be read, copying or exporting with revision notes stops and names the document. Choose **Omit** to send the text without notes.

A notice confirms the copy, such as **Copied 3,200 chars for カクヨム**. When the checks below find problems, the notice lists up to 20 of them and stays until you close it. Click a problem to go to its place in the text.

For direct copying, **File > Copy as** has one command per profile. They have no default shortcuts. Assign keys in [Keyboard shortcuts](../shortcuts/). The tree's context menu also has **Copy for posting…** for the selected items.

**Ctrl+C** in the editor is for editing. It copies the selection in Ruqoku's own notation, which カクヨム also reads. **Edit > Copy selection as plain text** copies the selection without readings or notation.

## Posting checks

Ruqoku checks the text against the rules of the site the profile is for. A problem never stops the copy or the export.

| Profile | Ruby base / reading | Length per copy or file |
|---|---|---|
| カクヨム | 20 / 50 | Not checked |
| 小説家になろう | 10 / 10 | 200 to 70,000 |
| アルファポリス | Not checked | Up to 100,000 |
| ハーメルン | 20 each, or 60 for a side containing only ASCII letters and digits | 1,000 to 150,000 |
| ノベルアップ＋ | 50 / 50 (estimate) | Not checked |
| エブリスタ | 20 / 50 | Up to 100,000 per page |

The ruby box names sites where the base or reading exceeds these limits as you type. See [Writing Japanese](../writing/).

Minimums and the 小説家になろう maximum use the [manuscript count without spaces](../targets/). Other maximums estimate the input length including notation, titles, spaces and line breaks. The displayed character count follows the project’s space setting, which doesn’t affect these limits.

Ruqoku also flags possible conflicts, such as `&`, `"`, `<` or `>` in 小説家になろう ruby, a bar before emphasis on カクヨム or エブリスタ, literal pixiv tags like `[newpage]`, and parentheses like `東京(とうきょう)` on TALES. Check the site's preview, especially for アルファポリス emphasis and ノベルアップ＋ ruby dots. The plain-text profiles have no checks.

## Export text files

1. Choose **File > Export…**, or press **Ctrl+Shift+E**. To export particular items, select them in the tree and choose **Export…** from its context menu. Pressing **Ctrl+Shift+E** again returns to the open dialog without resetting your choices.
2. Leave **Format** at **Text**. Choose the scope, the profile and how the text is cut into files. The right side of the dialog shows the files under **Files to write**.
3. Read the opening of a file below the list, up to 40 lines, as it will be written. With several files, click one in the list or press **Up** or **Down** to choose which.
4. Click **Export…**, choose a folder, and click **Export here**.

Press **Esc** or click **Cancel** to close the dialog without exporting. Even then, Ruqoku remembers the profile, heading placement and style, separators, split, last valid file name pattern, line endings and encoding for this project. The profile is shared with **Copy for posting**. **Revision notes** always reopens at **Omit**.

The bottom bar gives the number of files and characters, and the number of problems the checks found. Problems are listed in red under their file.

### Scope

| Scope | What it exports |
|---|---|
| **Manuscript** | Everything in **Manuscript**. |
| **Selection** | The items selected in the tree, with their contents. |
| **Document** | The document open in the active pane, without the items under it. |
| **Collection** | The members of a collection. A menu beside the scope picks which one. It appears when the project has collections. |

A scope with nothing in it can't be chosen. Export takes only items that are in **Manuscript**, whatever the scope.

The dialog opens with **Selection** when you start it from the tree's context menu. It opens with **Collection** when the active pane shows a collection or the collections list has the focus. Otherwise it opens with **Manuscript**.

### Text

| Setting | What it does |
|---|---|
| **Profile** | The notation, as described above. The profile you used last is chosen at first. |
| **Headings** | **Omit** writes no headings. **Heading per file** puts a heading on the first line of each file. **Heading per document** adds one before each document's text. A blank line follows each heading. |
| **Heading style** | Use the original title or number the headings automatically. Appears when you insert headings or use `{heading}` in the file name. |
| **Revision notes** | **Omit** leaves revision notes out (the default for posting). For self-proofreading, choose **After each paragraph** or **At end of document** (either **open** notes only or **all** notes including resolved ones) to include each note with its quoted phrase and timestamp. Foreshadowing notes and links are never exported. |
| **Blank lines** | The blank lines between documents in one file, from 0 to 5. |
| **Separator line** | A line of text between documents, or nothing. Type it, or pick one of the **Common lines**: `＊　＊　＊`, `◇　◇　◇`, `＊＊＊` or `――――`. |

**Blank lines** and **Separator line** each follow the project's settings until you change them here. Click the arrow beside the name, **Restore project setting**, to use the project setting again. These changes don't affect posting copies.

For a single **pixiv小説** work, choose **One file** under **Split**. Under **Headings**, choose **Chapters by top-level item, pages by document** to turn folders into chapters, or **Chapter and page per document**. Both insert `[chapter:第一章]` with the chosen heading and use `[newpage]` between nonempty documents instead of the usual separator. A heading containing `]` is left as text with a warning. These options apply only to file export.

Other profiles show **Omit** for either pixiv option. Switching back to **pixiv小説** restores your choice unless you pick another **Headings** option.

### Files

| Split | One file for |
|---|---|
| **One file** | The whole scope. |
| **One per top-level item** | Each item at the top of the scope, with everything inside it. For the manuscript, each item directly in **Manuscript**. This is the default. |
| **One per item at depth 2** | Each item one level further down, such as each episode in a chapter. An item at the top with text of its own gets a file for that text. |
| **One per document** | Each document and each folder with text. |

**File names** is a pattern for each file's name. It is `{n}_{title}.txt` at first.

- `{n}` is the file's number, with at least two digits: 01, 02 and so on.
- `{heading}` uses the file's number and **Heading style**, for example `第二話` for the second file, even if each file contains several documents. With **Original title** it works like `{title}`.
- `{title}` is the title of the item the file is made from. A file of the whole manuscript takes the project's title.
- `{parent}` is the title of that item's parent. For an item directly in **Manuscript**, it is the project's title.

Characters that a file name can't hold are replaced. When two files would get the same name, even with different capitalization or separately encoded voicing marks, the second gets a number, such as `第一話 (2).txt`. Very long names are shortened. The field can't be empty.

**Encoding** sets the line endings and the byte order mark together, such as **LF · UTF-8** or **CRLF · UTF-8 with BOM**. CRLF is the default on Windows, and LF on macOS and Linux. Files are always UTF-8.

### Choose the folder

Ruqoku doesn't write into the project folder. If you choose a folder inside it, a notice asks you to choose one outside.

If some of the files already exist in the folder, Ruqoku asks before it replaces them. Click **Replace** to go on.

When the files are written, a notice such as **Exported 4 files to /home/you/Documents (カクヨム)** lists any problems. Click **Open folder** in it to see the files.

If a document can't be read, nothing is exported, and a notice names the document.
