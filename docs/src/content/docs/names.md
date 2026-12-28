---
title: Names
description: Mark the folders that hold your characters and places, give each name its reading and aliases, see the names marked in your text, look up or open a name's page or a link's target from where it appears, see every place a name appears, the links in a document and the project's foreshadowing, insert a name by its reading, give names their ruby, and make a name page from your text.
---

A long story has many names. Keep a page for each character, place or thing in a folder, mark the folder, and Ruqoku recognises every name from those pages wherever it appears in your text. The text itself never changes.

## Mark a folder of name pages

Right-click a folder outside the **Manuscript**, or the tab of a top-level folder such as **Research** on the spine, and choose **Recognise names**. The menu item has a check mark while the folder is marked, and a small card appears at the end of the folder's row in the tree. Choose it again to take the mark off. With the tree focused, **Ctrl+Z** undoes either change. See [The project tree](../project-tree/).

Every document under a marked folder is a name page, however deep it sits. Folders are not name pages, so the title of a folder that groups pages, such as **Family**, is not a name. The **Manuscript** and the **Trash** can't be marked, and a page moved to the **Trash** stops counting.

In a project made from the **Web novel** template, **登場人物** (Characters) and **世界観** (World) are marked from the start. In the **Sample story**, **登場人物と舞台** (Characters and places) is.

## Give a name its reading and aliases

Select a name page and open **Details** in the inspector. The **Names** section holds these fields.

| Field | What it does |
|---|---|
| **Recognise this page's names** | Turn it off to keep a page among the name pages without its names being recognised, such as a page of notes on the whole cast. |
| **Title reading** | How the page's title reads. |
| **Aliases** | Other names the page goes by, such as a nickname or a form of address like 先生, each with its own reading. |

Click **Add alias**, type the alias and press **Enter**. Type its reading in the field beside it. To remove an alias, click the **×** at the end of its row.

After each reading is a **《》** button, **Write the reading as ruby**. Turn it on for a name whose reading your readers need, and Ruqoku writes the reading as ruby over the name where the project's rule calls for it: when you insert the name, and when you add ruby to names. It is off for a new name, and a name with no reading gets no ruby. **Give names their ruby** below explains the rule.

What you type is saved when you press **Enter** or leave the field, and **Ctrl+Z** in the tree undoes it. An alias left empty is removed. Spaces around a name or reading are dropped, and an alias written twice is kept once.

Other documents have no **Names** section.

## What counts as a name

The title of each name page is a name, and so is each of its aliases. Names and readings must fit on one line. Ruqoku ignores a spelling or reading with a line break, even when it was added outside the app.

- A name of two or more characters counts wherever it appears, even inside a longer word: 太郎 is found in 太郎さん.
- A name of one character counts only where it stands as a word of its own: 空 is found in 空は but not in 青空 or 空気.
- Where two names start at the same place, the longer one wins: 蒼井空 over 蒼井.
- A name counts whether or not it carries ruby. The readings in ruby are never searched.
- Full-width and half-width forms match each other, so ＡＩ and AI are one name.
- When two pages have the same name, it stands for both.

A name page doesn't mark its own title and aliases in its own text. Names of other pages are marked there as anywhere else.

## The underline

The first time a document names a page, the name is underlined with a row of faint dots beside its line, on the side away from ruby and emphasis dots: under the text in horizontal writing, and to its left in vertical writing. Later uses have no underline until you rest the pointer on them. To underline every use, turn on **Settings > Editor > Underline every time a name appears**.

Names are marked in the editor and the Continuous view. A document's title has no underline, and neither has the paragraph you are converting text in with your input method until you confirm it. A note's line is drawn over the dots, and a name inside a [link](../writing/) has none.

The underline is drawn on the screen only. It is not saved in the text file, and copying and exporting leave it out.

To hide the underlines, or show them again, choose **View > Show or hide name underlines**. The menu item has a check mark while they are shown. The command is also in the command palette, **Ctrl+Shift+P**. **Settings > Editor > Underline names** sets the same thing. See [Settings](../settings/).

## Look up a name

Rest the pointer on a name, underlined or not, and after a moment a card shows the page the name stands for. The card sits below the name's line in horizontal writing and beside its column in vertical writing, never over the name. It shows:

- the page's title and its reading
- the page's other names
- its synopsis, or the first lines of its text if the synopsis is empty
- its label and status, if it has them
- each custom field that has a value
- the start of each of the page's [memos](../planning/). Click one, or drag it out of the card, to lay it on the page beside your text.
- **Open**, which opens the page in another pane
- **Show on the band**, with how many times the **Manuscript** names the page

When two pages share a name, the card shows both, the page whose title it is first. [Planning](../planning/) describes synopses, labels, statuses and custom fields.

You can move the pointer onto the card to scroll it or click what is on it. The card closes when the pointer leaves both the name and the card, and when you scroll, click elsewhere or press a key. It doesn't appear while you are converting text with your input method, while you drag to select text, or while the ruby box or the note box is open. The card never takes the keyboard focus, and the caret stays where it was.

To look up the name at the caret, press **Ctrl+I** (**Command+I** on macOS), or choose **Look up name or link** in the command palette. The card appears beside the caret at once. Press **Esc** to close it and go on typing where you were. A screen reader reads out the page's title and can read the rest of the card. If there is no name or link at the caret, Ruqoku says **No name or link at the caret**.

### A link's card

A [link](../writing/) has a card too, by the pointer or by **Ctrl+I**, and where a link covers a name, the card is the link's. A screen reader reads it as **Link to** and what the link points at, such as **Link to “古い鍵” in 第一話**.

- For a foreshadowing note, the card shows the note's phrase, its text, and then its kind, whether it is paid off and its document. Click **Follow link** to go there.
- For a document, the card shows the document as a name's card shows a page. Click **Open** to open it.
- For a broken link, the card says why: the document is in the **Trash**, or what the link pointed at no longer exists.

## See a name on the band

Hold **Ctrl** (**Command** on macOS) with the pointer over a name. The band at the foot keeps only the lines the name is in, so you can see where in the story it comes up, and every use of it in the text is marked with a solid line. In place of the counts, the band says how many uses there are and in how many scenes, such as **12 uses in 4 scenes**. Let go of the key and everything is as it was.

To keep it showing while you read, choose **Show on the band** in the name's card.

- Click a line on the band, or use **Previous use** and **Next use**, to go from one use to the next.
- Click **Done** or press **Esc** to end it.

Only the **Manuscript** is on the band. A page it never names says **Not in the manuscript yet**. Focus mode has no band, so this and the memos on the card aren't available there.

## Open a name's page

There are three ways to open the page a name stands for:

- **Ctrl+click** a name (**Command+click** on macOS). A click without **Ctrl** only places the caret.
- In a name's card, click **Open**.
- Press **Ctrl+Enter** (**Command+Enter** on macOS), or choose **Open name's page or link** in the command palette, to open the page of the name at the caret.

The page opens in the next pane, as with **Alt+click** in the tree. With only one pane, Ruqoku makes a new one on the right. See [Panes](../panes/). When a name stands for two pages, **Ctrl+click** and **Ctrl+Enter** open the page whose title it is before a page it is an alias of, and otherwise the page higher in the tree.

While the underlines are hidden, resting the pointer on a name shows no card, and **Ctrl** with the pointer does nothing special. **Ctrl+I** and **Ctrl+Enter** still work.

**Ctrl+click** and **Ctrl+Enter** on a link follow it instead, as [Writing Japanese](../writing/) describes. To go back, press **Alt+Left** (**Command+[** on macOS) in the pane the page or link opened in.

## See where a name appears

Select a name page and choose **Document > Related**, or open the **Related** tab in the inspector. The command, which is also in the command palette, gives the list the keyboard. The tab lists every document whose text holds the page's title or one of its aliases. The **Manuscript**'s documents come first, in their order, and the rest follow under **Elsewhere**. Each shows how many times it names the page.

The line at the top sums them up, such as **3 times in 2 documents**. A page named nowhere says so, such as **No document names 転校生.** Documents in the **Trash** aren't listed, and the page's own text doesn't count.

Click a document, or press **Enter** or **Space** on it, to list the places it names the page. Each place is a line of the text with the name highlighted, as in [Find and search](../search/). Click the document again to fold them away. Click a place to open the document in the next pane with the name selected. The pane you were in stays active, so you can open one place after another. With only one pane, Ruqoku makes a new one on the right.

The list is one stop for **Tab**. In it, **Up** and **Down** move from row to row, **Home** and **End** go to the first and last row, and **Page Up** and **Page Down** move a screenful. **Enter** or **Space** does what a click on the row does. The other lists in the **Related** tab work the same way.

The first time you open the tab, Ruqoku looks through the project in the background, and the line at the top says **Looking through the project…** until it is done. After that, the list keeps up with your writing. A moment after you stop typing, the counts change. Changes made to the files outside Ruqoku and changes to the names themselves, such as a new alias, are counted too.

## See the names in a document

Select any other document, such as a scene, and the **Related** tab lists the name pages its text names: the scene's cast. They are in the order the text first names them, each with how many times. The line at the top says how many pages, or **No name page is named here.**

- Click a page to open it in the next pane.
- Click the target button at the end of its row to select the first place the text names it. The document's pane takes the keyboard, so you can type there at once.

To gather every scene a character appears in, make a collection with the **Names in text** condition. See [Planning](../planning/).

## See the links in a document

At the end of any document's **Related** tab, its [links](../writing/) are listed under two headings, each with how many:

- **Links from here**: the phrases in this document that link elsewhere, each with what it points at.
- **Links to here**: the links in other documents that point at this document or at a foreshadowing note in it, each with its phrase, its document and the note it points at.

Click a link to open the other end in the next pane: what a link from here points at, or the phrase of a link to here. The target button at the end of a link from here selects its phrase in the text.

A broken link says why in place of its target, and has a button at the end of its row, **Remove the broken link**, which deletes that link. The text stays as it is. The lists keep up with your writing and with changes made to the files outside Ruqoku, as the names do.

## See the project's foreshadowing

Choose **Document > Foreshadowing in the project**, also in the command palette. Ruqoku selects the **Manuscript** and shows its **Related** tab, which lists every foreshadowing note in the project. The inspector takes the keyboard, so **Tab** goes on to the filter and then to the list, where **Up** and **Down** move from note to note. Selecting the **Manuscript**, **Research** or another top-level folder and opening its **Related** tab shows the same list.

The notes are grouped under the top-level folder they are in, the **Manuscript** first, in the order of the text. Each row shows the note's phrase, its text, its document, whether it is **Open** or **Paid off**, and how many payoffs link to it. The line at the top sums them up, such as **5 foreshadowing notes, 2 open with no payoff yet**. Notes in the **Trash** aren't listed.

**All** lists every note. **Open, no payoff yet** lists only the notes still open that no link pays off yet: the threads you have left hanging. Click a note to open its document in the next pane with the phrase selected. Click **Follow**, the button at the end of its row, to see where it is planted and where it is paid off side by side. To plant foreshadowing, follow it or mark it paid off, see [Writing Japanese](../writing/).

## Insert a name

Press **Ctrl+J** in the text (**Command+J** on macOS), or choose **Edit > Insert name**. A list of the project's names opens. Each row shows the name, its reading and its page. A reading the name is written with as ruby is shown in 《》.

Type the reading in kana, or part of the name. The list narrows as you type, while your input method is still composing too, so you don't need to convert the reading. Hiragana and katakana match each other, and so do full-width and half-width forms. Names whose reading starts with what you typed come first, in the order of their readings, and then names that contain it. Choose one with **Up** and **Down** and press **Enter**.

The name goes in at the caret and replaces any selection. **Ctrl+Z** takes it out again. **Esc** closes the list and leaves the text as it was. When the name's **《》** button is on, the name comes with its reading as ruby where the project's rule calls for it.

A name that starts a paragraph is indented as if you had typed it. The indent is its own undo step, so the first **Ctrl+Z** takes back only the indent and the second takes out the name. See **Paragraph indentation** in [Writing Japanese](../writing/).

When the project has no names yet, Ruqoku says how to mark a folder instead of opening the list.

## Give names their ruby

**Settings > Project > Names > Ruby on names** sets where a name gets its ruby. See [Settings](../settings/).

- **First in each document**, the default: the first place a document names a name. Ruby goes on a name unless an earlier place in the same document already writes that name with that ruby.
- **Every time**: every place.

Only names with the **《》** button on and a reading get ruby. Ruqoku never adds ruby by itself. The rule applies when you insert a name and when you add ruby to names as below.

### Add ruby to names in your text

Choose **Document > Add ruby to names in this document…** for the document at the caret, or **Project > Add ruby to names in the Manuscript…** for every document in the **Manuscript**. Both are in the command palette too.

Ruqoku finds each place where the rule calls for ruby and the name has none, and lists the places by document in a preview. Each line shows the reading after the name. Click a checkbox to include or skip one occurrence, or the checkbox by a document's title to change all its occurrences at once.

Click **Add ruby** or press **Enter** to apply the checked changes. **Esc** or **Cancel** closes the preview and changes nothing.

- Ruqoku only adds ruby. A name that already carries other ruby keeps it, and the preview lists the place under **Has other ruby** so you can look at it. A name with emphasis dots is left alone.
- When two pages give one spelling different readings, Ruqoku leaves that name alone.
- The ruby goes into open and closed documents alike. The notice that follows has an **Undo** button, which takes the whole change back at once. With the tree focused, **Ctrl+Z** does the same. Ruqoku also keeps a snapshot of each document it changed from before, as **Replace in project** does. See [Find and search](../search/).
- Locked documents and documents whose file isn't valid UTF-8 keep their text, and a notice says how many. So do documents that another program changes while the preview is open.
- Running the command again finds nothing more to add, apart from the places you left unticked.

## Make a name page from your text

Select a name in the text, within one paragraph, and choose **Edit > Add name page from selection**. The command is also in the text's right-click menu and in the command palette.

Ruqoku creates a new page in the folder marked for names, titled with the selected text (without ruby or surrounding spaces). If ruby spans the whole selection, its reading becomes the page's **Title reading** with **《》** turned on.

- When several folders are marked, click a folder in the list or press **Enter** to pick the highlighted one (type to filter).
- When no folder is marked, Ruqoku tells you how to mark one.
- When the selection is already a name, Ruqoku names the existing page instead of creating a duplicate, with an **Open** button in the notice.

A notice confirms the new page with an **Open** button to show it in the next pane, and the name is marked in your text right away. With the tree focused, **Ctrl+Z** moves the new page to **Trash**.

New name pages inherit the destination folder's [document template and target](../project-tree/). In a new **Web novel** project, **登場人物** starts each page with a character sheet and **世界観** with a location sheet. Until you edit a built-in sheet, the name card leaves out its headings. Add a synopsis when you want a summary on the card.

## How names are saved

A folder's mark, a page's names and the rule for ruby on names are all kept in `project.toml`, as [The project folder](../project-files/) describes.
