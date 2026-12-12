---
title: "Appendix D — Counting rules"
---

**Unit.** One extended grapheme cluster is one character. A kanji with a variation selector, a surrogate pair, a combining sequence and an emoji sequence are each one.

**What is counted**

| Content | Excluding whitespace (default) | Including whitespace |
|---|---|---|
| Kanji, kana, Latin letters, digits, punctuation, symbols, emoji | Counted | Counted |
| Full-width space, half-width space, tab | Not counted | Counted |
| Line breaks | Not counted | Not counted |
| Ruby text | Not counted | Not counted |
| Notation delimiters — the `｜`, `《`, `》` that mark a ruby or emphasis on disk | Not counted — they do not exist in the document model | Not counted |
| Literal `｜`, `《`, `》` in the text (`《注》` is three characters) | Counted | Counted |
| Document titles, synopses, item notes | Not counted | Not counted |
| Text of items with "Include in export" off | Counted for the item itself, excluded from the manuscript total | Same |

**Manuscript-paper pages (原稿用紙換算).** A page is 20 lines of 20 characters. Each paragraph occupies ⌈*n* ÷ 20⌉ lines, where *n* is its character count including whitespace, and an empty paragraph occupies one line. The page count is ⌈total lines ÷ 20⌉. Line-breaking rules are ignored, so the figure is the conventional estimate rather than an exact typeset count.

**Paragraphs.** Non-empty paragraphs only.

**Reading time.** Characters excluding whitespace ÷ the reading-speed setting, rounded up to the minute.

**Three separate figures.** *Body counts* (this table) measure the text as it stands. *Activity counts* (TG-10, TG-11, TG-15, TG-16) measure what the writer typed and deleted, in manuscript documents and, separately, in the body text of documents outside the manuscript; they are recorded in both bases (TG-17) and shown in the primary one. *Outline totals* (OL-6) add body counts so that each item is counted once.
