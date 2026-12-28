---
title: Names
description: Name folders, readings and aliases, underlines, lookup cards, band highlighting, Related tab, name insertion and batch ruby.
---

Keep one document per character, place or term inside a marked folder to recognise and cross-reference names across your draft without modifying text.

## Name folders, readings and aliases

Right-click any folder outside **原稿** and **ごみ箱** (or its spine tab) and toggle **Recognise names** (tree **Ctrl+Z** undoes). Every nested document becomes a name page; subfolders themselves are not names, and trashed pages stop matching. **Web novel** marks **登場人物** and **世界観**; the sample marks **登場人物と舞台**.

In a name page's **Details > Names** section:

- **Recognise this page's names:** Disable for overview sheets kept inside a name folder.
- **Title reading** and **Aliases** (each with an optional reading): single-line only (multiline values are ignored; trimmed and deduplicated).
- **《》 (Write the reading as ruby):** Off by default. Enable on names whose reading should be written as ruby when inserting (**Ctrl+J**) or running batch ruby commands (requires a non-empty reading).

## Matching rules and underlines

- Names of **2+ characters** match anywhere (`太郎` matches inside `太郎さん`); **1-character** names match only as standalone words (`空` in `空は`, not `青空`).
- Longest match wins (`蒼井空` over `蒼井`). Matching ignores ruby on base text, never searches ruby readings, and equates full-width and half-width forms. A name page does not highlight its own names in its own text.
- The first mention per document gets a faint dotted underline (or every mention via **Settings > Editor > Underline every time a name appears**; toggle globally with **View > Show or hide name underlines**). Underlines are display-only; [links](../writing/) take priority over names.

## Lookup card, band highlight and opening pages

- **Lookup card:** Hover a name or press **Ctrl+I** (**Look up name or link**) to inspect title, reading, aliases, synopsis/preview, metadata, memos (click or drag a memo out onto the page) and occurrence count. Where a link overlaps a name, the link's card appears instead.
- **Open page:** **Ctrl+click** a name, press **Ctrl+Enter** at the caret, or click **Open** on the card to open the page in the next pane (title matches beat aliases, then higher in the tree). **Ctrl+I** and **Ctrl+Enter** still work while underlines are hidden.
- **Show on the band:** Hold **Ctrl** (**Command** on macOS) while hovering a name to isolate its **原稿** occurrences on the bottom band, or click **Show on the band** on its card to pin it (step with **Previous use** / **Next use**, **Esc** to exit; unavailable in Focus mode).

## The Related tab (Document > Related)

- **On a name page:** Lists every non-Trash document mentioning its title or aliases (**原稿** first, then **Elsewhere**). Expand a document for highlighted snippets and click a snippet to open in the next pane. Updates automatically after typing or external edits.
- **On any other document:** Lists all name pages mentioned in it (scene cast; click to open, target button to jump to first mention), plus **Links from here** and **Links to here** (broken links include **Remove the broken link**).
- **On a non-Trash top-level folder (or `Document > Foreshadowing in the project`):** Lists all non-Trash foreshadowing notes across the project, filterable by **All** or **Open, no payoff yet**, with **Follow** to open plant and payoff side by side.

## Inserting names, batch ruby and creating pages

- **Insert name (`Ctrl+J`):** Filters by reading or name while your IME is still composing (kana- and width-insensitive; prefix matches first). Inserts at the caret, adds ruby if **《》** is on and the project rule matches, and applies paragraph indentation as a separate undo step.
- **Ruby rule (`Settings > Project > Names > Ruby on names`):** **First in each document** (default — adds ruby unless an earlier occurrence in the same document already has that ruby) or **Every time**.
- **Batch ruby:** Run **Document > Add ruby to names in this document…** or **Project > Add ruby to names in the Manuscript…** for a checkbox preview. Existing different ruby is skipped and listed under **Has other ruby**; emphasised text, spellings with conflicting readings across pages, locked, non-UTF-8 and externally changed documents are left untouched. Takes an automatic **Before replacing** snapshot on each changed document and undoes in one step from the tree (**Ctrl+Z**).
- **Create from text (`Edit > Add name page from selection`):** Creates a page in a marked folder (prompts if multiple; notifies with **Open** if already registered). If ruby spans the whole selection, its reading becomes **Title reading** with **《》** enabled. Inherits the folder's [document template and target](../project-tree/) (untouched built-in template headings stay hidden on name cards).
