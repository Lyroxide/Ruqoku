---
title: Proofread
description: Compare spellings, find repeated words and sentence endings, and check narration and dialogue separately.
---

Use **Proofread** to compare passages where you wrote なぜか with those where you wrote 何故か. Ruqoku checks the text on your computer and never rewrites it.

## Scan the text

1. Press **F7**, click **Proofread** on the spine or choose **View > Proofread**.
2. Choose **Document** for the document at the caret, even in [Continuous view](../views/). Choose **Manuscript** for the text of documents and folders included in [export](../export/), in tree order.
3. Click **Scan**. The scan includes edits that Ruqoku hasn't saved yet. Ruby readings help distinguish words, but only the base text counts.

**Manuscript** leaves out Research and Trash. If the scan covers several documents, choose **By document** to see the results for just one.

You can switch to Cards or Outline without losing a document's results. Moving the caret to another document clears them. Changes to notes and synopses don't affect a scan.

If a document contains a NUL character or its text and ruby exceed 64 MiB, Ruqoku names the document and stops the scan.

## Compare spellings in context

1. Open **Spelling variants**. At first, the list shows only groups with more than one spelling in the text.
2. Choose a group, then a spelling. For example, choose 何故か to see just those passages. Uses that Ruqoku can't classify appear separately and don't count toward either spelling.
3. Click a passage to select the words in the editor. Once you edit the text, the results go away. Press **F7** to scan the same text again.

Choose **Same context** to find pairs such as `その朝なぜか胸が痛んだ` and `その朝何故か胸が痛んだ`. Ruqoku compares up to three characters on each side, including punctuation. At least five of them must be letters or digits. It never pairs dialogue with narration. The group totals stay the same. Choose **All** in the group to read the other passages.

**Mixed** shows groups with multiple spellings. **All groups** also shows consistent spellings and groups with only uncertain uses.

With the keyboard in the results, use **Up** and **Down** to move and **Enter** to open a row. In the list of passages, **Up** and **Down** select the words on the page. Press **Enter** to move to the editor or **Esc** to go back.

## Check narration and dialogue separately

In the summary, choose **Narration** or **Dialogue**. A phrase that looks frequent in the whole manuscript may belong to one speaker. Choose **All** to compare the two again.

The summary counts letters and digits, without spaces or punctuation. The kanji percentage shows what share of those characters are kanji. In a spelling group, it shows how often you used a form with kanji. If you wrote なぜか twice and 何故か once, one in three uses contains kanji.

Ruqoku treats paired 「」 as dialogue. Check **Quotation marks** for unmatched brackets and places where Ruqoku inferred continued speech. This list covers both narration and dialogue.

If you use 『』 or 《》 for speech, turn on **Include dialogue in 『』 and 《》** before scanning. The brackets must enclose a whole paragraph with sentence punctuation, as in `『待って！』`. Neither kind closes an earlier 「. A book title in the middle of a sentence stays in the narration.

## Find repetitions

Before scanning, you can change the distance between repeats, the minimum number of uses, and the number of matching endings in a row.

- **Nearby repeats** checks narration and dialogue separately in each document. By default, each use must start within 600 characters of the previous one. The result shows the whole stretch from the first use to the end of the last. A single kanji needs at least three uses.
- **Sentence endings** finds runs of three matching endings by default. Every sentence in `起きた。窓を開けました。外を見ました。` ends in た. Open the run and select **〜ました** to see just the last two.
- **Crutch words** counts expressions such as ふと and なんとなく. To check an expression of your own, add it to **Tracked phrases** before scanning. You can track a common word such as こと without losing the spelling comparison with 事.
- **Word frequency** groups forms of the same word. By default, it hides single occurrences, common words such as particles, and recognized names.
- **Recurring terms** helps find compounds such as place names that Ruqoku may have split into several words. When you mark a term such as 【暁の鐘】 more than once, Ruqoku also looks for uses without brackets.

In **Nearby repeats**, choose **Phrases** for longer expressions, or **Crutch words** for clusters of the same habit. In the frequency and crutch word lists, **per 10k** is the number of uses per 10,000 characters in the selected text.

## Use your own lists

Before scanning, choose a list and enter one item per line. Add words to **Ignored words** to hide them from frequency and repetition lists without removing them from spelling comparisons. Add names under **Protected names** to keep them together. Ruqoku already uses the project's [names and aliases](../names/). A protected name matches both full-width and half-width forms, including ガ, ｶﾞ and ガ. Uppercase and lowercase letters still differ.

In **Spelling groups**, separate the spellings on each line with `/`, for example `時計 / とけい`. Use each spelling in only one group. Your group replaces any built-in group that shares a spelling with it. Ruqoku looks for whole words, so `物 / もの` doesn't count the 物 in 動物.

For a longer list, click **Add spelling pack…** and choose a local `.ruqpack` file. Use UTF-8 text up to 32 MiB. Put 2 to 64 distinct spellings on each line, separated by tabs instead of slashes.

You can also ignore a word from its list of passages. Ruqoku keeps your place in the list. To bring a word back, turn on **Show hidden words**, open the word, and choose **Remove from ignored words**. If you ignored a whole group, restoring any spelling brings back the group.

Ruqoku remembers the options and lists you use for a scan, including words you ignore or restore, in the project's [workspace file](../project-files/). It doesn't save the results, the spelling pack, or the pack's location. Choose the pack again when you reopen the project.
