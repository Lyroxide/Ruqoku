---
title: Writing Japanese
description: Vertical and horizontal writing, IME, ruby, emphasis dots, typing assists, checks, illustrations, notes, links, head notes and zoom.
---

## Vertical and horizontal writing

Switch the active pane with **Ctrl+Shift+T**, **View > Toggle vertical / horizontal**, or **縦** / **横** on the toolbar. Switching preserves the caret and view without changing the file. When all text panes use the same direction, the spine and panels move to its binding edge (right for vertical, left for horizontal).

Each pane keeps its own direction; new panes inherit **Settings > Project > Default writing mode**. To pin one document's direction across every pane, click the lock beside **縦** / **横** or choose **Document > Lock or unlock writing direction**. Continuous view still uses the pane's direction.

In vertical writing:

- Lines run top-to-bottom, right-to-left; scrolling down moves forward (left).
- Ruby and emphasis stand on the right of the line (above it in horizontal writing).
- Two half-width digits or `!!`, `!?`, `?!`, `??` set upright in one character width (縦中横) unless only part of the run carries ruby or emphasis. Configure **2 digits** (default), **Up to 3 digits** or **Off** in **Settings > Writing > Horizontal-in-vertical**.

Font, size, line spacing, letter spacing and line length are stored separately for vertical and horizontal writing. Change them from the toolbar's **Text 20 · 2.2** popover or **Settings > Editor**.

## Input, caret and selection

- **IME:** Unconfirmed text composes inline in the document's font and direction. Clicking in the text confirms composition; typing assists run once on confirmation. On macOS, **Ctrl+Command+Space** opens Emoji and symbols.
- **Caret:** Arrow keys follow visual direction — in vertical writing **Up**/**Down** move along the line and **Right**/**Left** move to previous/next lines. Word steps use Japanese segmentation. See [Keyboard shortcuts](../shortcuts/) for horizontal, vertical and macOS keys. When you scroll past the caret, click **To the caret** at the page edge to return.
- **Paragraphs and Tab:** Both **Enter** and **Shift+Enter** start a new paragraph (there are no soft line breaks). **Tab** inserts a full-width space by default (**Settings > Writing > Tab inserts**: full-width space, tab or nothing).
- **Clipboard:** **Ctrl+C** / **Ctrl+X** copy ruby and emphasis in Ruqoku notation for other apps; **Edit > Copy selection as plain text** copies base text only. **Ctrl+Shift+V** (**Edit > Paste without assists**) pastes literally without parsing notation or indenting. On Linux, selecting text populates the primary selection for middle-click paste.

## Ruby

1. Select the base text, or leave the caret directly after kanji you just typed to select that kanji run automatically.
2. Press **Ctrl+R** (**Edit > Ruby**), type the reading and press **Enter**.

To edit or remove ruby, place the caret inside or beside it and press **Ctrl+R** (or double-click the reading); clear the reading and press **Enter** to remove it. Switching apps keeps an open draft; if the text changes while the box is open, Ruqoku warns instead of applying to mismatched text.

Constraints:

- Ruby stays within one paragraph and cannot partially overlap existing ruby (selecting whole rubies replaces them with one reading).
- Base text cannot contain `｜`, `|`, `《`, `》`; readings cannot contain line breaks, `《`, `》`.
- Adding ruby over emphasised text removes the emphasis.
- The ruby box warns if the length or characters exceed a posting site's rules (advisory only; see [Import and export](../import-export/)).

Character and place names can receive ruby automatically via **Ctrl+J** or batch commands; see [Names](../names/).

## Emphasis dots

Select text and press **Ctrl+B** or **Ctrl+Shift+R** (**Edit > Emphasis dots**) to toggle standard emphasis (default: filled sesame `﹅` vertical, filled dot `•` horizontal; change in **Settings > Writing**).

- If every eligible character is marked, emphasis is removed; otherwise unmarked eligible characters get the standard mark. With no selection, removes emphasis at the caret.
- Characters with ruby are skipped. Standard emphasis skips literal `《` and `》`; explicit marks also skip `｜` and `|`.
- Multi-paragraph selections work in one undo step.

To apply a specific mark, run **Emphasis: …** from the command palette (**Ctrl+Shift+P**): standard, filled/open sesame (`﹅` `﹆`), filled/open dot (`•` `◦`), filled/open circle (`●` `○`), filled/open double circle (`◉` `◎`), or filled/open triangle (`▲` `△`). Explicit marks look identical in both directions.

## File notation

Documents save as plain UTF-8 text in カクヨム / 小説家になろう notation:

| Editor | Saved file |
|---|---|
| 鷺坂 with reading さぎさか | `｜鷺坂《さぎさか》` |
| 余白 with standard emphasis | `《《余白》》` |
| 余白 with explicit mark ● | `｜余白《●》` |
| Literal `《` | `｜《` |

On open, paste (**Ctrl+V**) or typed conversion, Ruqoku also accepts half-width `|` and barless kanji ruby (`鷺坂《さぎさか》`). A reading consisting solely of one of the ten mark characters becomes explicit emphasis. Ruqoku normalises to full-width `｜` on the next edit.

## Typing assists

Configure under **Settings > Writing > Typing assists**, or per project in **Settings > Project** (turn off **Use application defaults**).

- **Bracket pairing:** Inserts the matching closing bracket at paragraph end or before whitespace, closing brackets or `、。！？…`. Typing the closing bracket steps over it; **Backspace** in an empty pair deletes both; IME-confirmed pairs (`「」`) place the caret inside. Default pairs: `「」『』（）【】` (must have an even number of characters). **Wrap selection with brackets** wraps a single-paragraph selection when you type an opening bracket.
- **Paragraph indentation:** Indents new paragraphs with a full-width space (on in **Manuscript**, off elsewhere by default). Typing an opening bracket from **Bracket pairs** at paragraph start strips the indent; **Backspace** right after the indent suppresses it for that paragraph. A blank paragraph holding only an automatic indent saves as empty in files and snapshots. Enable **Apply indentation to pasted paragraphs** to indent pasted multi-paragraph text, or run **Edit > Format paragraph indentation** (snapshots the document first when run without a selection).
- **Convert typed notation:** Converts `｜漢字《かんじ》`, `漢字《かんじ》`, `《《傍点》》` on the closing `》`, and `｜《` / `|《` to literal `《`. If `《》` is in **Bracket pairs**, stepping over the auto-paired `》` does not convert.
- **Punctuation (Manuscript):** Converts `...` to `……` and `--` to `――` (skipped next to ASCII letters/digits such as `1...2`), and inserts a full-width space after `！` / `？` when followed by a letter or number (not before closing brackets or at paragraph end). Neither modifies pasted text.
- **Undo an assist:** Every assist is a separate undo step right after your keystroke. Press **Ctrl+Z** once to undo only the assist.

## Writing checks and Tidy Manuscript

Wavy underlines mark potential issues without altering saved text. Click **N warnings** on the band or run **Next warning** to step through them; press **Ctrl+.** (**Edit > Quick fix for warning at caret**) to fix one, or **Edit > Tidy Manuscript** to fix all enabled rules in the selection (or the whole view when nothing is selected; skips locked and read-only documents, takes a snapshot before changing a whole document). Configure rules in **Settings > Writing > Writing checks and tidying** (independent of typing assists):

| Check | Fix |
|---|---|
| Paired ellipses and dashes | `...` → `……`, `--` → `――`; odd runs of `…` or `―` gain one mark (long vowel `ー` untouched) |
| Space after `！` / `？` | Inserts a full-width space (or converts a single half-width space) before a following letter/number |
| Paragraph indentation (Manuscript) | Adds missing full-width indent; removes indent before opening brackets |
| Trailing whitespace | Strips trailing spaces and tabs on non-empty paragraphs |
| `。` before closing brackets | Removes `。` before watched closing brackets (default `」』`) |

**Remove every 。 before a closing bracket** (command palette) strips watched periods across every document in the current view even with a selection; it does nothing if **Warn about 。 before a closing bracket** is off, and takes no snapshot.

For spelling variants, repeated phrases and kanji ratios, use [Proofread](../proofreading/).

## Illustrations

1. Import an image into the project (see [Research](../research/)).
2. Place the caret in the paragraph **before** where the illustration belongs (use a blank first paragraph for a frontispiece) and choose **Edit > Insert illustration…**.

Illustrations render on their own page in Print preview, PDF, EPUB and DOCX (replacing a blank paragraph) and are omitted from character counts, text exports and posting copies. Manage alternative text (for EPUB/DOCX; clear for decorative images) and remove placements in **Document > Comments > Illustrations**. Placements follow edits, splits, merges and duplicates without duplicating the image file.

## Notes, foreshadowing, links and head notes

Select a phrase (or place the caret in a sentence) and press **Ctrl+Alt+M** (**Edit > Add comment…**) to attach a note, or **Ctrl+L** (**Edit > Link to…**) to link it to another document or a foreshadowing note. Press **Tab** in the comment box to switch between **Revision note** (yellow) and **Foreshadowing** (blue); links highlight in teal. In the **E-paper** theme, foreshadowing is hatched and links are dotted.

Notes live in `.ruqoku/data/attachments/<id>/comments.toml` and never modify the `.txt` file. Only revision notes can be exported (with text/posting exports). Anchors track edits and undo; if an external edit removes the quoted text, the note keeps its quote as a point marker.

- **Head notes:** Shown in the margin (above vertical lines, right of horizontal lines), with threads to their phrases. Click a synopsis for **Details**, a revision note or illustration for **Comments**, a link to follow it, or foreshadowing to open **Follow foreshadowing**. Configure visible types and height (**Full**, **Low**, **Marks**) from **Head notes** on the toolbar.
- **Comments tab (`Document > Comments`):** Lists notes in reading order, filterable by type and state, with edit, resolve/pay off, kind-conversion (preserves done state) and delete actions. Links accept optional notes via **… > Edit note**.
- **Follow links:** **Ctrl+click** or press **Ctrl+Enter** inside a link to open its target in the next pane while keeping focus in the draft. Hover or press **Ctrl+I** for a preview card (links take priority over [Names](../names/)). Deleted or trashed targets show a wavy broken-link underline; restoring from Trash mends the link.
- **Follow foreshadowing:** Click a band arc, margin note, **Follow** in **Comments**/**Related**, or run **Document > Follow the foreshadowing at the caret** to view plant and payoff side by side (read-only; unresolved notes list later matching phrases). Keys: **F7** / **Shift+F7** next/previous foreshadowing, **F6** switch page, **Enter** jump into text, **Esc** return to panes.

## Display, zoom and undo

- **Display toggles:** The toolbar's **Text 20 · 2.2** popover toggles **Typewriter scrolling** (keeps the caret line centred; also **View > Toggle typewriter scrolling**), **Show invisible characters**, **Underline names** and **Ruled lines**. **Settings > Writing** also controls **Line-breaking strictness** (**Strict** keeps small kana and `ー` off line starts) and **Hanging punctuation** (`、。`).
- **Invisible characters:** **View > Show or hide invisible characters** marks full-width spaces (box), half-width spaces (dot), tabs (arrow) and paragraph ends (return) on screen only. Enable **Settings > Editor > Show full-width spaces only** to show only full-width spaces.
- **Zoom:** **Ctrl++** / **Ctrl+=**, **Ctrl+-**, **Ctrl+0** scale the active pane from 50% to 300% in 10% steps without changing Settings. Non-100% zoom shows on the band (click to reset).
- **Undo / Redo:** **Ctrl+Z**, **Ctrl+Shift+Z** (**Ctrl+Y** on Windows/Linux). Per-document history shared across panes showing that document; cleared on quit (use [Snapshots](../snapshots/) for persistent versions). In Continuous view, Undo steps across documents in edit order, and a new edit clears Redo for that view.
- **Split at caret:** **Ctrl+K** moves text after the caret into a new document; see [The project tree](../project-tree/).
