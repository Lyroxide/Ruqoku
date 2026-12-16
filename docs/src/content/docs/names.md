---
title: Names
description: Mark the folders that hold your characters and places, give each name its reading and aliases, and see the names underlined in your text.
---

A long story has many names. Keep a page for each character, place or thing in a folder, mark the folder, and Ruqoku underlines every name from those pages wherever it appears in your text. The text itself never changes.

## Mark a folder of name pages

Right-click a folder outside the **Manuscript**, or a top-level folder such as **Research**, and choose **Recognise names**. The menu item has a check mark while the folder is marked, and a small card appears at the end of its row in the tree. Choose it again to take the mark off. With the tree focused, **Ctrl+Z** undoes either change. See [The project tree](../project-tree/).

Every document under a marked folder is a name page, however deep it sits. Folders are not name pages, so the title of a folder that groups pages, such as **Family**, is not a name. The **Manuscript** and the **Trash** can't be marked, and a page moved to the **Trash** stops counting.

In a project made from the **Web novel** template, **Characters** and **World** are marked from the start. In the **Sample story**, **Characters and places** is.

## Give a name its reading and aliases

Select a name page and open **Details** in the inspector. The **Names** section holds these fields.

| Field | What it does |
|---|---|
| **Recognise this page's names** | Turn it off to keep a page among the name pages without its names being recognised, such as a page of notes on the whole cast. |
| **Title reading** | How the page's title reads. |
| **Aliases** | Other names the page goes by, such as a nickname or a form of address like 先生, each with its own reading. |

Click **Add alias**, type the alias and press **Enter**. Type its reading in the field beside it. To remove an alias, click the **×** at the end of its row.

What you type is saved when you press **Enter** or leave the field, and **Ctrl+Z** in the tree undoes it. An alias left empty is removed. Spaces around a name or reading are dropped, and an alias written twice is kept once.

Other documents have no **Names** section.

## What counts as a name

The title of each name page is a name, and so is each of its aliases.

- A name of two or more characters counts wherever it appears, even inside a longer word: 太郎 is found in 太郎さん.
- A name of one character counts only where it stands as a word of its own: 空 is found in 空は but not in 青空 or 空気.
- Where two names start at the same place, the longer one wins: 蒼井空 over 蒼井.
- A name counts whether or not it carries ruby. The readings in ruby are never searched.
- Full-width and half-width forms match each other, so ＡＩ and AI are one name.
- When two pages have the same name, it stands for both.

A name page never underlines its own title and aliases in its own text. Names of other pages are underlined there as anywhere else.

## The underline

A name is underlined with a row of faint blue dots beside its line, on the side away from ruby and emphasis dots: under the text in horizontal writing, and to its left in vertical writing. Underlines show in the editor and the Continuous view. A document's title has none, and neither has the paragraph you are converting text in with your input method until you confirm it. A revision note's line is drawn over the dots.

The underline is drawn on the screen only. It is not saved in `text.txt`, and copying and exporting leave it out.

To hide the underlines, or show them again, choose **View > Show or hide name underlines**. The menu item has a check mark while they are shown. The command is also in the command palette, **Ctrl+Shift+P**. **Settings > Editor > Underline names** sets the same thing. See [Settings](../settings/).

## How names are saved

A folder's mark and a page's names are kept in the item's `item.toml`, as [The project folder](../project-files/) describes.
