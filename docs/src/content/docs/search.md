---
title: Find and search
description: Find and replace in the current view, regex, project-wide search and replace, and saving searches as collections.
---

Find (**Ctrl+F**) searches the active pane; Project search (**Ctrl+Shift+F**) searches every item in the project. Both share a **Shown text** / **Whole project** toggle, carry over your query and options, pre-fill selections up to **1,024 characters** (each paragraph break = 1 char), and share a **15-entry** search/replace history per session. Press **Tab** / **Shift+Tab** to move directly between Find and **Replace with**.

## Find and replace in the current view

- **Open:** **Ctrl+F** (Find) or **Ctrl+H** (Replace; macOS **Command+Option+F**). In Continuous view, searches every document shown. In PDFs/web pages, **Ctrl+F** searches the open copy; in Cards/Outline, it opens the view filter.
- **Step matches:** **Enter** / **F3** (macOS **Command+G**) next; **Shift+Enter** / **Shift+F3** (**Command+Shift+G**) previous; **Esc** closes.
- **Replace:** **Enter** in **Replace with** replaces the selected match and advances; **Ctrl+Enter** runs **Replace all** (takes an automatic snapshot before modifying any document; undoes in one step with **Ctrl+Z**). Matches identical to the replacement keep their ruby/emphasis and trigger no snapshot. Matches inside ruby readings are never replaced.

### Match options

| Button | Option | Default | Notes |
|---|---|---|---|
| `Aa` | **Match case** | Off | Latin letters only |
| `Ａa` | **Match full-width and half-width forms** | On | Equates `Ａ`/`A`, spaces, and `ガ`/`ｶﾞ`/combining dakuten |
| `あア` | **Match hiragana and katakana** | Off | Equates `あ` and `ア` |
| `.*` | **Regular expression** | Off | Pattern syntax below |
| `《》` | **Include ruby text** | Off | Base text always matches across ruby; enabling also searches readings (highlighted on the reading) |
| `[ ]` | **Within selection** | Off | Find bar only; tracks edits inside the marked range |

For multiline searches or replacements, paste breaks or type `\n` (and `\\` for a literal backslash; pasting paths preserves backslashes). Replacing `\n` with empty removes unused automatic indents while keeping typed spaces; replacing `\n` with `\n　` explicitly saves a full-width indent. Matches stay within one document or memo.

### Regular expressions

Supports `.`, `[…]`, `*`/`+`/`?`, `(…)`, `^`/`$`, `|`. In **Replace with**, `$1`, `${name}` and `$$` expand capture groups and literal `$` — captured text keeps its emphasis and complete rubies (including in project-wide replacements). Patterns match per paragraph unless they contain `\n` or a pasted break. Match options apply before Unicode properties (turn off `あア` to distinguish scripts with `\p{Katakana}`).

## Project search and replace (Ctrl+Shift+F)

Filters by fields (**Title**, **Text** [including read-only PDFs and saved web page bodies], **Synopsis**, **Notes**, **Keywords**) and top-level folders (**Trash** off by default). Results cap at **10,000 matches**.

- Click a result (or press **Enter** / **Shift+Enter** in the search field) to open it in the active or next unlocked pane; right-click for **Reveal in Tree**.
- After opening a result, **F3** / **Shift+F3** steps through matches across items (including synopses and memos — hidden memos open onto the page), skipping locked panes and unselected scopes.
- **Replace in project…:** Opens a checkbox preview (disabled while searching or when results hit the 10,000 cap). Replaces in enabled Title, Text, Synopsis and Notes fields (never Keywords or ruby readings). Leaves locked documents' text, non-UTF-8 files, externally modified items and documents with unreadable `comments.toml` untouched (reporting counts of each). Takes **Before replacing** snapshots and undoes in one step from the tree (**Ctrl+Z**).

## Save as collection

Click the bookmark button (**Save as collection**) beside the result count:

- **Save results as manual collection:** Fixed list of current matches (use this to keep PDF/web body matches, which rule-based collections do not search).
- **Save query as rule-based collection:** Dynamic rule using default match options (folder scope is dropped with a notice if multiple fields and partial folders were selected).

Clear the search field to list existing **Rule collections**. The built-in **Search results** collection always holds the last search.
