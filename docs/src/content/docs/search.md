---
title: Find and search
description: Find and replace in the current view, search every item in the project, and replace across documents after a preview.
---

Ruqoku looks for text in two ranges. The find bar searches the text in front of you, in one pane. Project search looks through every item in the project and lists what it finds. Both can replace what they find.

Both start with the same switch, **Shown text** and **Whole project**. Your words go along when you change it, and only one of the two is open at a time.

## Find in the current view

Press **Ctrl+F**, or choose **Edit > Find**. The find bar opens over the text of the active pane. A selection of up to 1,024 characters in one document fills the search field. Each paragraph break counts as one character. For a longer passage, paste it into the field.

As you type, Ruqoku highlights every match and selects the first one after the caret. The current match is a stronger yellow than the others, or black in the **E-paper** theme. If the match is in a ruby reading, the highlight appears on the reading itself. The bar shows where you are:

- **3 / 17** means the selected match is the third of 17.
- **17 found** gives the total when the selection is not on a match.
- **No results** means there is no match.

In the Continuous view, the find bar searches every document the view shows. See [Views](../views/).

To move between matches, use these keys or the **Previous match** and **Next match** buttons. Moving past the last match goes round to the first.

| Key | Action |
|---|---|
| **Enter** in the find field, or **F3** | **Find next** |
| **Shift+Enter** in the find field, or **Shift+F3** | **Find previous** |
| **Esc** | Close the find bar |

On macOS, **Command+G** and **Command+Shift+G** also find the next and previous match. **F3** opens the find bar when it is closed.

To look for the same words in every document, click **Whole project** in the find bar. The bar closes and the **Search** panel opens with your words and the same find options.

In a PDF or saved web page, **Ctrl+F** finds text in the open copy. See [Research](../research/). In Cards and Outline, **Ctrl+F** opens the view's own filter, as [Views](../views/) describes. A picture has no text to look in.

## Choose the find options

The buttons beside the find field change how text matches. A button is lit while it is on.

| Button | Option | When it is on | At first |
|---|---|---|---|
| `Aa` | **Match case** | Latin letters match only in the same case. | Off |
| `Ａa` | **Match full-width and half-width forms** | `Ａ` matches `A`, and a full-width space matches a space. `ガ` matches `ｶﾞ` and `カ` plus a combining dakuten. | On |
| `あア` | **Match hiragana and katakana** | `あ` and `ア` match each other. | Off |
| `.*` | **Regular expression** | The search text is a pattern. See below. | Off |
| `《》` | **Include ruby text** | Readings are searched too. | Off |
| `[ ]` | **Within selection** | Only matches inside the selection count. | Off |

Find looks at the base text of each document, so a word matches even where part of it carries ruby. For example, `鷺坂の石段` finds 鷺坂の石段 although 鷺坂 has the reading さぎさか. With **Include ruby text** on, `さぎさか` finds 鷺坂 too.

To find a passage across paragraphs, select it before opening Find or Project Search, paste it in the search field, or type `\n` for each break. For example, `「待って」\n「何？」` finds two consecutive lines of dialogue. In a literal search or a replacement, type `\n` for a break or `\\` for a backslash. Pasting a path such as `C:\new` preserves its backslashes. A match on a break highlights a short space at the end of the paragraph. Matches stay inside one document or memo.

The down arrows in the search and replacement fields open **Search history** and **Replace history**. Pick an entry to reuse it. Find and Project Search share the last 15 entries in each list while the project is open. Opening the list doesn't add what you're typing.

**Within selection** keeps to the text that was selected when you opened the find bar, or to the selection you have now. If you already have a search term, selecting several paragraphs and pressing **Ctrl+H** keeps that term. The passage follows edits even while the field is empty. If nothing is selected, Ruqoku says **Select the text to search within first**.

## Replace in the current view

Press **Ctrl+H**, or choose **Edit > Replace**. On macOS the shortcut is **Command+Option+F**. You can also click the arrow at the start of the find bar, **Show or hide replace**. A second field, **Replace with**, opens under the find field.

1. Type the search text, then the replacement in **Replace with**.
2. Click **Replace** to replace the selected match and go to the next one. **Enter** in **Replace with** does the same.
3. Click **Replace all** to replace every match at once. **Ctrl+Enter** in **Replace with** does the same. If the buttons are out of view in a short pane, the first press scrolls them into view without replacing anything.

**Tab** in the search field goes straight to **Replace with**, and **Shift+Tab** goes back. The options beside the search field come after **Replace with**. It is the same in Project Search.

After **Replace all**, the notice says how many matches were replaced. With **Within selection** on, only matches inside the selection change.

- To join paragraphs, replace `\n` with an empty field. **Replace**, **Replace all** and **Replace in project** remove an unused automatic indent with the break, but keep spaces you typed.
- To save a full-width space after a line break, replace `\n` with `\n` followed by that space. This counts as a change even if an automatic space is already visible on the blank line.
- Press **Ctrl+Z** in the text to undo **Replace all**. In Continuous view, undoing immediately restores the changed documents together. If you undo in one document opened on its own, **Redo** applies only to that document, even after you return to Continuous view.
- Before **Replace all**, Ruqoku takes an automatic snapshot of every document it changes. See [Snapshots and compare](../snapshots/).
- A match already identical to the replacement keeps its ruby and emphasis. It doesn't count as a change or trigger a snapshot.
- A match in a reading is never replaced. Ruqoku says **Matches in ruby text are not replaced** when **Replace** skips one.

## Use regular expressions

Turn on **Regular expression** (`.*`) to search with a pattern. These are the most useful parts:

| Pattern | Matches |
|---|---|
| `.` | Any one character |
| `[あいう]` | One of the characters in the brackets |
| `[ぁ-ん]` | One character in the range |
| `x*`, `x+`, `x?` | `x` any number of times, at least once, or at most once |
| `(…)` | A group, for use in the replacement |
| `^`, `$` | The start and the end of a paragraph |

A vertical bar between two patterns matches either of them. For example, `明日|あした` finds both spellings.

In **Replace with**, `$1` stands for the text of the first group, `${name}` for a group named `name`, and `$$` for a dollar sign. For example, find `「(.+?)」` and replace with `『$1』` to change every 「…」 to 『…』. The group keeps its emphasis and any complete ruby bases with their readings, including in project-wide replacements.

Ruqoku searches one paragraph at a time unless the pattern contains an explicit break (`\n` or a pasted line break). For example, replacing `^\s+` with nothing removes indentation without removing blank lines.

The other options still apply. With **Match full-width and half-width forms** on, a full-width character in the pattern matches its half-width form too, even when you write it as a code such as `\u3000`. Unicode properties apply to the text after matching options take effect. Turn off **Match hiragana and katakana** to distinguish scripts with `\p{Katakana}`. If the pattern is not valid, the find bar says **Invalid regular expression**.

Rule-based collections use the same patterns in their **matches regex** condition. See [Planning](../planning/).

## Search the whole project

Press **Ctrl+Shift+F**, choose **Edit > Search in project**, or click **Search** on the spine. The search panel opens beside the spine and its field takes the keyboard. As in Find, a selection of up to 1,024 characters in one document fills the search field.

From [Quick open](../panes/), the last row, such as **Search the text for “鷺坂”**, brings what you typed here too. Click **Shown text** at the top of the panel to go back to the find bar.

Ruqoku searches as you type. The panel has the same option buttons as the find bar, except **Within selection**. Under them are two groups of buttons that set where to look.

- The first group holds the fields: **Title**, **Text**, **Synopsis**, **Notes** and **Keywords**. All are on at first. Click one to leave it out. **Text** includes documents, folders, text in PDFs and the body of each saved web page. PDFs and saved web pages are read-only. Bookmarks and scans without embedded text have no body to search.
- The second group has a button for each top-level folder, such as **Manuscript**, **Research** and **Trash**. All are on at first except **Trash**.

The line under the buttons sums up the search, for example **24 results in 5 items**. It adds **Searching…** while the search runs. If there are more than 10,000 matches, it says **Too many results; showing the first ones**. If a file could not be read, it says how many.

### Go through the results

Right-click a result and choose **Reveal in Tree** to select the item in the project tree without opening it.

The results list each item that matches, with its number of matches. Under each item are its matches, each with a few characters around it.

- A match outside the text shows the field's name, such as **Synopsis**.
- A match in a reading shows the reading in 《》 after its base.

Click a match to open the item with the match selected. Click an item's row to go to its first match. The item opens in the active pane, or in the next pane that is not locked. See [Panes](../panes/).

Press **Enter** in the search field for the next result and **Shift+Enter** for the previous one. Going past the last result goes round to the first.

After you open a result, the pane's find bar holds the same search, with **Whole project** chosen. **F3**, **Enter** in the find field and the next arrow move through the document, PDF or saved page, then on to the next item with results. A locked pane keeps its document, and the next item opens in another pane. **Shift+F3** goes back the same way. When you change the words in the panel, **F3** looks for the new ones. It also skips the texts and folders you leave out of the search there. Click **Shown text** in the bar to stay in this text.

When a match is in a synopsis, its item opens and the inspector shows the match in the **Details** tab. When a match is in **Notes**, Ruqoku selects the words in the [memo](../planning/) that holds them. If the memo's card is in sight in the **Details** tab, you see it there. Otherwise the memo comes out onto the page, from the band too. Your text stays where it is, and **F3** goes on to the next memo match in the same item before advancing to another item. The results stay up to date as you edit.

### Replace across documents

1. Click the arrow at the left of the search field, **Show or hide replace**.
2. Type the replacement in **Replace with**.
3. Click **Replace in project…**, or press **Enter** in **Replace with**.
4. Check the preview, **Replace in project**. It lists each item with a checkbox and its number of changes. Each change shows the old text struck through and the new text after it. Long passages wrap onto more lines.
5. Click an item's checkbox to leave it out. Click again to include it. The summary, such as **12 changes in 5 items**, follows your choice.
6. Click **Replace**, or press **Enter**. Click **Cancel**, or press **Esc**, to change nothing.

The notice says how many matches were replaced in how many items. When you try again, the notices about skipped items show only the result of the latest replacement.

- Ruqoku replaces in the fields that are on: titles, text, synopses and notes. Keywords and readings are searched but never replaced.
- **Replace in project…** is not available while the search runs or when the results were cut short.
- A [locked document](../project-tree/) keeps its text. Only its title, synopsis and notes are replaced, and a notice says how many locked documents kept their text.
- Text whose file [isn't valid UTF-8](../project-files/), such as a Shift_JIS file, is left alone too, and a notice says how many documents that was.
- If another program changes an item while the preview is open, that item is left alone, and a notice says how many there were. Search again to see its new text.
- Comments, links and illustrations follow the edits, even in closed documents. If Ruqoku can't read `comments.toml` for a document whose text would change, it skips that item and reports it separately. Check the file before trying again.
- Before replacing, Ruqoku takes an automatic snapshot, **Before replacing**, of each document whose text changes.
- The whole replace is one undo step. Move the keyboard to the tree and press **Ctrl+Z** to put back every title, text and note position it changed.

### Save a search as a collection

When a search has finished, click the bookmark button (**Save as collection**) beside the summary and choose one of these:

- **Save results as manual collection** keeps the items found now as a fixed list.
- **Save query as rule-based collection** keeps the search itself, so the collection follows the project as it changes.

The collection is named after the search text and opens in **Collections** on the spine. See [Planning](../planning/).

A rule-based collection matches with the default options, whatever options the search had. For **Keywords**, it lists the keywords that matched when you saved it. If several fields were on and some top-level folders were off, the folder choice can't be kept. Ruqoku then says **Saved without folder scope because multiple search fields were selected**.

Rule-based collections don't search the text inside PDFs or saved web pages. To keep items that matched only in the body, save the results as a manual collection.

Clear the search field to see **Rule collections**, including any searches you saved as rules. Click a name to open it in **Collections**.

The built-in **Search results** collection always holds the items of the last search.
