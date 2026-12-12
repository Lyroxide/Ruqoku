---
title: "13. Export and copy for posting"
---

*Requirements prefixed `EX`. Milestone M1 (copy for posting and single-document export). M2 (full export dialog).*

Version 0.1 produces plain text only.

## 13.1 Profiles

A **profile** decides how spans are written:

| Profile | Ruby | Emphasis dots | Literal `《` |
|---|---|---|---|
| **カクヨム / Kakuyomu** | `｜base《ruby》` | `《《text》》` for every span, whatever its mark | `｜《` |
| **小説家になろう / Narou** | `｜base《ruby》` | One ruby per character holding the emphasis character of EX-13 (default `・`): `｜字《・》` for each character, whatever the span's mark | `｜《` |
| **Plain, readings in parentheses** | `base（ruby）` | Dropped (text kept) | `《` |
| **Plain, no readings** | Base text only | Dropped (text kept) | `《` |

Details of each site's notation and limits are in Appendix C.

- **EX-13** The character the Narou profile writes as each per-character ruby is a project setting: the middle dot `・` (default) or any of the ten marks of TY-18.
- **EX-15** **Marks are converted only on the way out.** By default both site profiles turn every emphasis span, Standard or explicit, into the site's own emphasis as shown in the table; the manuscript keeps its marks. The project setting **"Keep explicit marks when posting"** (default off) instead writes spans with an explicit mark as one ruby per character holding that mark (`｜強《●》｜調《●》`), which both sites display as the chosen mark above each character. Standard spans are unaffected by the setting.
- **EX-16** **No profile is the project's default.** A writer may post to both sites, to one, or to none. The project instead records its **posting sites**: any of カクヨム and 小説家になろう, or neither (the initial state). The list never restricts anything. It decides only which site limits are mentioned while writing (RB-5) and which entries come first in the copy chooser (EX-1).

## 13.2 Copy for posting

The fastest path for a web-novel author: finish an episode, copy, paste into the site's editor.

- **EX-1** **Copy for posting** (`Mod+Shift+C`) opens a small chooser at the caret listing the four profiles, the project's posting sites first, with the profile last used in this project highlighted. `Enter` or a click converts the subject to that profile and places it on the clipboard as plain text; `Esc` cancels. Copying for the same site again is therefore `Mod+Shift+C`, `Enter`. The subject is the active pane's document; for a container, the stitched text of its descendants; in the tree, the selection.
- **EX-2** Each profile is also a command of its own ("Copy for カクヨム", "Copy for 小説家になろう", "Copy as plain text with readings", "Copy as plain text") in the menus and the palette, with no chooser, and can be given a shortcut. A confirmation notice reports the character count and the profile ("Copied 3,214 characters for カクヨム").
- **EX-3** Before copying, the text is checked against the profile's rules (Appendix C). Problems — a ruby too long for the site, a character the site does not accept in ruby, a construct the site would read differently from Ruqoku, text that looks shorter or longer than the site's limits — are listed in the notice with "Show" links that jump to each place. The copy still happens. Length checks are estimates: each site counts in its own way, and its own counter is the authority.
- **EX-4** When a subject contains several documents, they are taken in the order of §3.4 (so a manual collection is copied in its own order) and joined by the project's **stitch separator** (EX-8).

## 13.3 Export to files

- **EX-5** **Export…** (`Mod+Shift+E`) opens a dialog with:

| Option | Choices | Default |
|---|---|---|
| Scope | Whole manuscript; the tree selection; the current document; a collection | Whole manuscript |
| Profile | §13.1 | The profile last used in this project |
| Split into files | One file; one file per top-level item of the scope; one file per item at depth 2; one file per document | One file per top-level item |
| File names | Template with `{n}` (sequence number, zero-padded), `{title}`, `{parent}` | `{n}_{title}.txt` |
| Titles | Omit; write each file's title as its first line; write every document's title | Omit |
| Stitch separator | See EX-8 | Project setting |
| Line endings | LF, CRLF | LF (CRLF on Windows) |
| Encoding | UTF-8, UTF-8 with BOM | UTF-8 |

  The top level of a scope is the manuscript's children, or the selected items or the current document themselves; a root selected in the tree is like the whole manuscript, its children the top level. An item above the level files are cut at makes a file of its own text only, so a chapter's own text comes before its episodes'. A file's title is that of the item it is cut at (for one file of the whole manuscript, the project title), and `{parent}` is the title above it. `{n}` has as many digits as the number of files, and at least two; files that would have the same name get a number after it, and a name too long for file systems is shortened. A title is a line of its own, followed by a blank line. Export does not write into the project's folder. Collections join the scopes with M4.

- **EX-6** Items with "Include in export" off are skipped. Empty documents are skipped. Research is never exported.
- **EX-7** The dialog lists the files it will write, shows the opening lines of the chosen one as they will be written, and shows a summary before writing (number of files, total characters, problems found by the profile check) and, after writing, offers to open the destination folder. Existing files are overwritten only after confirmation.
- **EX-8** The **stitch separator** placed between consecutive documents within one output is a project setting: *N* blank lines (default 1), or a custom line such as `＊＊＊` surrounded by blank lines.
- **EX-9** Export never changes the project. Editor fonts, sizes, writing mode and all display aids have no effect on output.

## 13.4 Later

EPUB, PDF with vertical layout, DOCX, Aozora Bunko format, Shift_JIS output, and per-item foreword and afterword fields (前書き, 後書き) are `[Later]`.

## 13.5 Import

*Milestone: M2.*

- **EX-10** **Import text files…** creates one `text` item per selected `.txt` file, titled with the file name. UTF-8, UTF-16 and Shift_JIS are detected. Canonical notation, half-width bars and bar-less kanji ruby are recognised (§5.2).
- **EX-14** The import dialog asks where the text comes from, because the sites' notations differ: **Ruqoku or カクヨム** (the rules of §5.2, default) or **小説家になろう**, which reads bar-less `《》` after kanji as ruby only when its content is hiragana or katakana, additionally reads kana in parentheses directly after kanji as ruby, and reads a bar directly before an opening parenthesis as an escape, the inverse of what the Narou profile writes (Appendix C). Text exported with the Narou profile and imported with this option comes back as the same document, apart from the emphasis character (EX-12).
- **EX-11** An option splits one file into several documents at a separator: a line matching a chosen pattern (for example lines starting with `第` and ending with `話`, or a line of `＊`) becomes the title of a new document. A separator line with no letters or digits, such as `＊＊＊`, is not a title: its document is numbered after the file as a split names one (ED-43), and is left out when empty.
- **EX-12** Per-character mark ruby comes in as emphasis. A ruby that is exactly one of the ten marks of TY-18 always becomes emphasis with that mark, by the ordinary reading rules (§5.2, rule 7). In addition, when the import option "Read middle-dot ruby as emphasis" is on (default on), a run of consecutive single characters each carrying a ruby of exactly `・` becomes one emphasis span with the Standard mark.
