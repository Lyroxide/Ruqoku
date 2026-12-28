---
title: Import and export
description: Importing .txt drafts, Print preview, PDF/EPUB/DOCX export, text export and copying for nine Japanese posting sites.
---

## Importing .txt files (File > Import text files…)

Imports `.txt` files (case-insensitive) into new independent documents (one tree-undo step with **Ctrl+Z**). Verify **Import into** in the dialog.

- **Notation (`Text from`):**
  - **Ruqoku or カクヨム:** `｜鷺坂《さぎさか》`, `|`, `鷺坂《さぎさか》`, `《《余白》》`, `｜《`.
  - **小説家になろう:** Also reads `｜鷺坂(さぎさか)`, `｜鷺坂（さぎさか）`, barless kanji + all-kana parens, and `｜(` / `｜（` escapes.
  - Both read single-mark readings (`｜明日《﹅》`) as explicit emphasis, and with **Read middle-dot ruby as emphasis** (default on) convert runs like `｜明《・》｜日《・》` to emphasis.
- **Splitting (`Split files`):** **Don't split**, **At 第〇話 headings** (Arabic, full-width or kanji numerals), **At lines of ＊** (`＊` / `*`), or **At lines matching…** (regex). Alphanumeric divider lines become the next document's title (omitted from text); symbol-only dividers number sequentially.
- **Encoding:** Auto-detected in order: BOM → valid/mostly-valid UTF-8 → Shift_JIS → UTF-16 (if Japanese text) → Shift_JIS fallback. If misread, resave as UTF-8 externally and re-import.
- **Drag-and-drop / `Ctrl+V` in tree:** Imports `.txt` immediately as Ruqoku/カクヨム notation with middle-dot emphasis and no splitting.

## Export scope and automatic numbering

Exports include only non-empty **原稿** documents/folders with **Include in export** enabled (illustration-only documents still enter PDF/EPUB/DOCX; synopses and memos never export; only text/posting exports can include revision notes).

**Heading style** (**Original title**, `第一話`, `第1話`, `第一章`, `第1章`) numbers sequentially across exported text documents (skipping empty, excluded and illustration-only items) without changing tree titles. Used by text headings, `{heading}` filenames, EPUB TOC, book-size PDF running heads and DOCX bookmarks. **Copy for posting** inserts no headings.

## Print preview (F8)

Opens the current **原稿** document near the caret in vertical pages (even when editing horizontally), using the exact glyphs and page breaks of PDF export. Keys: **Left** / **Page Down** next page, **Right** / **Page Up** previous page, **Home** / **End**, **Up** / **Down** switch paper layout (PDF/DOCX), **Ctrl+Tab** / **Ctrl+Shift+Tab** switch format, **F8** / **Esc** return to editing.

## Exporting books (PDF, EPUB, DOCX)

Choose **File > Export…** (**Ctrl+Shift+E**), switch **Format** from **Text**, pick a scope (**Manuscript**, **Selection**, **Document**, **Collection**) and export to a folder **outside** the project. Each document starts a new page (PDF/DOCX) or chapter (EPUB); body headings are never inserted automatically.

- **PDF:** Choose a layout:

| Paper | Grid (chars × cols) | Type |
|---|---|---|
| A6 bunko (105 × 148 mm) | 42 × 17 | 8 pt |
| B6 (128 × 182 mm) | 42 × 17 | 10 pt |
| A5 (148 × 210 mm) | 42 × 17 | 11.5 pt |
| A4 landscape | 40 × 34 | 12 pt |
| A4 portrait | 42 × 17 | 16 pt |
| A4 manuscript paper (原稿用紙) | 20 × 20 | 22 pt, ruled cells |

  Book sizes include running heads and page numbers; A4 layouts omit running heads, project author and hanging punctuation (project title stays in filename/metadata). Embeds a subset of your vertical font (emoji cannot print; fonts disallowing embedding — including fallbacks — block export and are named in preview). On A4 grids, ruby shrinks no smaller than 1/3 body size; overflowing readings are flagged by tree title and base text.
- **EPUB 3:** Reflowable vertical right-to-left book with ruby, emphasis and 縦中横. Optional **Include project cover** (off by default, uses the Collections cover). Preserves a stable book identifier and [book number](../getting-started/).
- **DOCX:** Editable vertical Word file with layout grid, Word ruby, closest emphasis marks and numbered bookmarks only (original working titles are omitted; A4 layouts omit project author, matching PDF). Ruled manuscript cells are PDF-only.
- **Illustrations:** Placed via **Edit > Insert illustration…**; get their own page/reading-order slot (illustration-only numbered docs appear as `挿絵` in EPUB TOC with no Word bookmark). Missing images or unreadable `comments.toml` halt book export.

## Posting profiles and Copy for posting (Ctrl+Shift+C)

Ruqoku never posts directly; **Ctrl+Shift+C** previews, checks and copies formatted text for the clipboard (direct per-site commands live under **File > Copy as**).

| Profile | Ruby | Emphasis | Limits (ruby base/read; length) |
|---|---|---|---|
| **カクヨム** | `｜鷺坂《さぎさか》` | `《《余白》》` | 20 / 50 |
| **小説家になろう** | `｜鷺坂《さぎさか》` | `｜余《・》｜白《・》` | 10 / 10; 200–70,000 chars (no spaces) |
| **アルファポリス** | `#鷺坂__さぎさか__#` | `《《余白》》` | ≤ 100,000 |
| **ハーメルン** | `｜鷺坂《さぎさか》` | `《《余白》》` | 20 (60 ASCII-alnum); 1,000–150,000 |
| **pixiv小説** | `[[rb:鷺坂 > さぎさか]]` | `[[emphasismark:余白>﹅]]` | — |
| **ノベルアップ＋** | `｜鷺坂《さぎさか》` | `｜余《・》｜白《・》` | 50 / 50 (est.) |
| **TALES** | `｜鷺坂《さぎさか》` | `《《余白》》` | — |
| **note** | `｜鷺坂《さぎさか》` | `｜余《・》｜白《・》` | — |
| **エブリスタ** | `｜鷺坂《さぎさか》` | `《《余白》》` | 20 / 50; ≤ 100,000/page |
| **Plain text (readings)** | `鷺坂（さぎさか）` | Omitted | — |
| **Plain text (no readings)** | `鷺坂` | Omitted | — |

- **Escaping:** カクヨム, 小説家になろう, ノベルアップ＋ and エブリスタ escape literal `《` as `｜《` (小説家になろう also protects kanji + ≤10 kana in parentheses). ハーメルン escapes `《《` as `《！《` and splits emphasis over 100 chars.
- **Project defaults (`Settings > Project`):** **Blank lines between documents** (`0–5`, default 1), **Separator line between documents** (always flanked by ≥1 blank line), **Emphasis character for ruby dots** (default `・` for なろう/ノベルアップ＋/note; skips spaces/punctuation), **Keep explicit marks when posting** (default off; pixiv小説 always keeps explicit marks).
- **Checks (advisory only):** Never block copying/exporting; notices list up to 20 clickable warnings. Minimums and 小説家になろう's maximum use manuscript count without spaces; other maximums estimate full input length including notation. Also warns on forbidden ruby symbols (`& " < >` on なろう, `> ]` on pixiv, `# __` on アルファポリス — also checked live in the ruby box), bar before emphasis (カクヨム, エブリスタ, TALES), literal pixiv tags (`[newpage]`), literal `#…__#`/`《《` (アルファポリス), and literal `《` or `東京(とうきょう)` (TALES).

## Exporting text files (Ctrl+Shift+E)

Leave **Format** at **Text** and export to a folder outside the project:

- **Headings:** **Omit**, **Heading per file** or **Heading per document**. For **pixiv小説** with **Split: One file**, choose **Chapters by top-level item, pages by document** or **Chapter and page per document** to emit `[chapter:…]` and `[newpage]` (headings containing `]` emit as plain text with a warning).
- **Revision notes:** Always resets to **Omit**; choose inline or endnotes (open or all) for self-proofreading (halts if `comments.toml` is unreadable; foreshadowing and links never export).
- **Split:** **One file**, **One per top-level item** (default), **One per item at depth 2**, or **One per document**.
- **File names:** Default `{n}_{title}.txt`. Tokens: `{n}` (≥2-digit index), `{heading}` (formatted with **Heading style**), `{title}`, `{parent}`. Duplicate names are numbered automatically.
- **Encoding:** Always UTF-8; choose LF or CRLF (default CRLF on Windows, LF on macOS/Linux) and optional BOM.
