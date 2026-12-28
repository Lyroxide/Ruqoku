---
title: Importing text
description: Bring existing .txt drafts into a project with their ruby and emphasis, and split long files into documents.
---

Import turns `.txt` files into documents in your project. Ruqoku reads the ruby and emphasis notation of the site the text was written for, and can cut a long file into one document per episode or scene. The new documents are ordinary project documents. They keep no link to the files they came from.

## Import text files

1. Choose where the documents go. They go after the document you are editing, or after the item selected in the tree. With a top-level folder such as **Manuscript** selected, they go at its end. With nothing selected, they go at the end of **Manuscript**.
2. Choose **File > Import text files…**.
3. Pick one or more `.txt` files and confirm.
4. Check **Import into** in the dialog. Showing **Research** alone doesn't select it as the destination. Then choose where the text comes from and how to split it. The preview shows the documents you will get.
5. Click **Import**, or press **Enter**.

Press **Esc** or click **Cancel** to close the dialog without importing.

The new documents are selected in the tree, and a notice says how many were imported. Import is one step. To undo it, focus the tree and press **Ctrl+Z**.

Ruqoku reads only files whose names end in `.txt`, in capitals or not. Other files you pick are listed as left out. If none of them is a `.txt` file, the dialog doesn't open and a notice says **Only .txt files can be imported**. A file that can't be read shows the reason in the preview and is skipped.

The dialog keeps your choices in the project for the next import.

## Choose where the text comes from

**Text from** tells Ruqoku which notation the file uses.

| Text from | Ruby it reads | Emphasis it reads |
|---|---|---|
| **Ruqoku or カクヨム** | `｜鷺坂《さぎさか》`, also with a half-width vertical bar, and `鷺坂《さぎさか》` when the base is kanji | `《《余白》》` |
| **小説家になろう** | `｜鷺坂《さぎさか》`, `｜鷺坂(さぎさか)` and `｜鷺坂（さぎさか）`, and the same without the bar when the base is kanji and the reading is all kana | Readings of middle dots, as below |

Both read a bar before `《` as a literal `《`. In 小説家になろう text, a bar before a parenthesis makes a literal parenthesis too.

A reading of one emphasis mark, such as `｜明日《﹅》`, becomes emphasis with that mark, whichever notation you choose.

### Read middle-dot readings as emphasis

Web novels often mark emphasis with a middle dot as the reading of each character: `｜明《・》｜日《・》`. With **Read middle-dot ruby as emphasis** on, Ruqoku turns such a run into emphasis on 明日. The option is on at first and works with either notation. Turn it off to keep the dots as readings.

## Split a file into documents

**Split files** decides where a file is cut.

| Split files | A new document starts at |
|---|---|
| **Don’t split** | Nowhere. Each file is one document. |
| **At 第〇話 headings** | A line that starts with 第, a number and 話, such as `第一話` or `第12話　旅立ち`. The number can be in Arabic, full-width or kanji numerals. |
| **At lines of ＊** | A line of asterisks alone, such as `＊＊＊` or `＊　＊　＊`. Half-width `*` works too. |
| **At lines matching…** | A line that matches the regular expression you type, such as `^◆`. Without `^`, the pattern can match anywhere in the line. |

Ruqoku names the documents like this:

- The first document takes the file name without `.txt`.
- A dividing line with letters or digits, such as `第一話　赤鉛筆の印`, becomes the title of the document after it. It doesn't appear in the text.
- A dividing line of symbols only, such as `＊＊＊`, gives the next document a number after the file name, such as "長編 2". The number format follows the interface language.

Blank lines next to a dividing line are dropped, and so is an empty part before the first one.

## Check the preview

The preview lists each file with its encoding and the number of documents it makes. Under each file are the documents' titles and character counts. The bar at the bottom gives the total, such as **12 documents, 98,400 chars**.

The preview follows every change you make in the dialog. **Import** stays unavailable until the preview is ready. If the pattern for **At lines matching…** is empty or is not a valid regular expression, the bottom bar says so.

## Encodings and line endings

Ruqoku works out each file's encoding:

- A byte order mark decides when the file has one.
- Otherwise a file that is valid UTF-8 is read as UTF-8, and so is one with only a few damaged characters.
- Otherwise a file that is valid Shift_JIS is read as Shift_JIS.
- The rest is read as UTF-16 when that gives Japanese text, and as Shift_JIS when it doesn't.

The preview shows the encoding it chose. You can't choose it yourself. If a file reads wrongly, save it as UTF-8 in another editor and import it again.

Windows and old Mac line endings become ordinary line breaks. Each line of the file becomes a paragraph.

## Drop files on the tree

You can also drag `.txt` files from your file manager onto the tree. They are imported where you drop them, without the dialog. You can also drop them on a folder's tab on the spine, which puts them at the end of that folder. A dropped file is read as **Ruqoku or カクヨム** notation, with middle-dot readings as emphasis, and isn't split.

Files you copy in your file manager and paste in the tree with **Ctrl+V** are imported the same way. They go where a new document would go. Pictures and PDFs dropped or pasted with them are added as separate items, not converted to text. See [Research](../research/).
