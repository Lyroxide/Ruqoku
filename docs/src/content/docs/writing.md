---
title: Writing Japanese
description: Vertical and horizontal writing, the input method, caret movement, ruby, emphasis dots, typing assists, convention warnings, notes, foreshadowing, links, the head notes in the margin, invisible characters and text zoom.
---

This page covers the text itself: the writing direction, typing and moving the caret, ruby and emphasis dots, the small changes Ruqoku makes as you type, and the marks it can show over the text.

## Switch between vertical and horizontal writing

Each pane sets its text in vertical writing (縦書き) or horizontal writing (横書き). To switch the active pane, do one of these:

- Press **Ctrl+Shift+T**.
- Choose **View > Toggle vertical / horizontal**.
- Click **縦** or **横** on the toolbar. When the window is too narrow for them, they are **Vertical** and **Horizontal** in the **…** menu.

Switching keeps the caret on the same character and the same words in view. It changes how the text is shown, not the text that is saved. Once every pane that shows text runs the same way, the spine and the panels move to the side that direction is bound on.

Each pane keeps its own direction, so you can draft horizontally in one pane and read vertically in another. A pane that you haven't switched uses the project's default writing mode. You choose it when you create the project, and you change it in **Settings > Project > Default writing mode**.

To keep one document in a particular direction, open it on its own, choose **縦** or **横**, then click the lock beside those buttons or choose **Document > Lock or unlock writing direction**. The direction stays fixed in every pane, even after reopening the project. Click the lock again to use the pane’s direction. Continuous view still uses one direction for the whole group.

In vertical writing:

- Characters run from top to bottom, and lines run from right to left. The text starts at the right edge.
- The pane scrolls sideways. Turn the mouse wheel down to move forward through the text, to the left.
- Ruby and emphasis dots stand to the right of the line. In horizontal writing they stand above it.
- Half-width letters and digits lie on their side. Two half-width digits, or `!!`, `!?`, `?!` and `??`, stand upright side by side in the space of one character (縦中横). If only part of the group has ruby or emphasis, the characters stay separate. **Settings > Writing > Horizontal-in-vertical** sets this to **2 digits**, the default, **Up to 3 digits** or **Off**.

The font, size, line spacing, letter spacing and line length are set separately for each direction. **Change the font, size and spacing** below explains how.

## Type with your input method

Use your system's Japanese input method, and convert and confirm as you do in other programs.

- The text you are converting appears at the caret, in the document's font and direction, with a thin underline. The part being converted has a thick underline when your input method reports it.
- In horizontal writing the candidate window opens below the line. In vertical writing it opens below the text you are converting, or above it when the screen has no room below, and moves down as the text grows.
- Text you are composing is not part of the document until you confirm it. Typing assists act once, when you confirm.
- A click in the text confirms the composition where it is.

On macOS, **Ctrl+Command+Space** opens **Emoji and symbols**.

## Move the caret

The arrow keys move the way they point. In vertical writing, **Up** and **Down** move along the line, and **Left** and **Right** move to the next or the previous line.

On Windows and Linux:

| Move to | Horizontal writing | Vertical writing |
|---|---|---|
| Previous or next character | **Left**, **Right** | **Up**, **Down** |
| Previous or next line | **Up**, **Down** | **Right**, **Left** |
| Previous or next word | **Ctrl+Left**, **Ctrl+Right** | **Ctrl+Up**, **Ctrl+Down** |
| Previous or next paragraph | **Ctrl+Up**, **Ctrl+Down** | **Ctrl+Right**, **Ctrl+Left** |
| Start or end of the line | **Home**, **End** | **Home**, **End** |
| Start or end of the document | **Ctrl+Home**, **Ctrl+End** | **Ctrl+Home**, **Ctrl+End** |
| One screen back or forward | **Page Up**, **Page Down** | **Page Up**, **Page Down** |

macOS uses its own keys for words, paragraphs, lines and the document. Characters, lines and screens use the same keys as above, and **Home** and **End** also go to the start and end of the line.

| Move to | Horizontal writing | Vertical writing |
|---|---|---|
| Previous or next word | **Option+Left**, **Option+Right** | **Option+Up**, **Option+Down** |
| Previous or next paragraph | **Option+Up**, **Option+Down** | **Option+Right**, **Option+Left** |
| Start or end of the line | **Command+Left**, **Command+Right** | **Command+Up**, **Command+Down** |
| Start or end of the document | **Command+Up**, **Command+Down** | **Command+Right**, **Command+Left** |

Ruqoku finds the words in Japanese text, so a word step stops at a likely word and not only where kanji turn to kana.

When you scroll away from the caret, **To the caret** appears at the edge of the page. Click it to go back to the line you were writing. A document you return to opens where you left it.

## Select text

- Add **Shift** to any of the keys above to select as you move.
- Press **Ctrl+A**, or choose **Edit > Select all**, to select the whole document.
- Click to place the caret, and drag to select. **Shift**-click extends the selection.
- Double-click to select a word, and triple-click to select a paragraph.
- On Linux, selected text also goes to the primary selection. A middle click pastes it at the pointer.

## Delete text and start paragraphs

- **Backspace** deletes the character before the caret, and **Delete** the character after it.
- **Ctrl+Backspace** and **Ctrl+Delete** delete a word. On macOS, use **Option+Backspace** and **Option+Delete**.
- **Enter** and **Shift+Enter** both start a new paragraph. A paragraph has no line breaks inside it, and a blank line is an empty paragraph.
- **Tab** types a full-width space. **Settings > Writing > Tab inserts** changes it to **Tab** or **Nothing**.

## Add ruby to a word

Ruby is the small reading beside a word, such as さぎさか beside 鷺坂.

1. Select the base text, for example 鷺坂.
2. Press **Ctrl+R**, or choose **Edit > Ruby**. The **Ruby** box opens beside the selection. As you type, it shows the base with the reading over it.
3. Type the reading, for example さぎさか, with your input method.
4. Press **Enter**. The reading appears beside the base, and the caret moves to after it.

To close the box without a change, press **Esc** or click outside it. Switching to another application keeps your draft reading. If the passage changes while the ruby or comment box is open, Ruqoku checks the selection before applying your draft and warns you if it no longer matches.

To add ruby to kanji you have just typed, leave the caret right after them and press **Ctrl+R** without selecting anything. Ruqoku selects the kanji before the caret and opens the box for them.

The names of your characters and places can get their ruby without the box. Insert a name with **Ctrl+J**, or add ruby to every name that lacks it in a document or the whole **Manuscript**. See **Give names their ruby** in [Names](../names/).

### Change or remove a reading

1. Put the caret inside or right beside the ruby and press **Ctrl+R**, or double-click the reading. The box opens with the current reading selected.
2. Type the new reading and press **Enter**.

To remove the ruby and keep the base text, delete the reading in the box and press **Enter**.

### What ruby can cover

- Ruby stays within one paragraph. A selection across paragraphs gets the notice **Ruby cannot span paragraphs**.
- A selection that covers part of an existing ruby gets the notice **The selection cuts through existing ruby**. A selection that contains whole rubies replaces them with one new reading.
- The base can't contain `｜`, `|`, `《` or `》`. The reading can't contain line breaks, `《` or `》`.
- Ruby and emphasis don't share characters. Ruby added over emphasised characters removes their emphasis.
- When the base or the reading goes over a posting site's ruby limits, the box names that site. This is advice and doesn't stop you. [Copying and exporting](../export/) lists the sites checked and their limits.

## Add emphasis dots

1. Select the text, for example 明日.
2. Press **Ctrl+B** or **Ctrl+Shift+R**, or choose **Edit > Emphasis dots**. A mark appears beside each character.

Run the command again on the same text to remove the marks. In detail:

- If every character that can take emphasis is marked, the command removes the marks. Literal `《` and `》` never take emphasis. When adding emphasis, only unmarked characters get the standard mark.
- Characters with ruby are left out, with the notice **Text with ruby was left without emphasis**.
- A selection across several paragraphs is fine, and it is one undo step.
- With no selection, the command removes the emphasis at the caret. If there is none, the notice **Select text first** appears.

### Choose the mark

The standard mark is a filled sesame (﹅) in vertical writing and a filled dot (•) in horizontal writing. Change them in **Settings > Writing > Standard emphasis mark (vertical)** and **Standard emphasis mark (horizontal)**.

To give text a particular mark, select it, press **Ctrl+Shift+P**, and run one of these commands. With no selection, the command changes the mark of the emphasis at the caret. These commands are in the command palette only and have no default shortcut. You can give them one in [Keyboard shortcuts](../shortcuts/).

| Command | Mark |
|---|---|
| **Emphasis: standard** | The standard mark of each direction |
| **Emphasis: filled sesame** | ﹅ |
| **Emphasis: open sesame** | ﹆ |
| **Emphasis: filled dot** | • |
| **Emphasis: open dot** | ◦ |
| **Emphasis: filled circle** | ● |
| **Emphasis: open circle** | ○ |
| **Emphasis: filled double circle** | ◉ |
| **Emphasis: open double circle** | ◎ |
| **Emphasis: filled triangle** | ▲ |
| **Emphasis: open triangle** | △ |

A particular mark looks the same in both directions, and one document can use several. Posting sites accept fewer kinds of emphasis, so copying for posting converts the marks. [Copying and exporting](../export/) explains how.

## How ruby and emphasis are saved

Ruqoku saves the text in the notation that カクヨム and 小説家になろう use, so a document stays readable as plain text.

| In the editor | In the file |
|---|---|
| 鷺坂 with the reading さぎさか | `｜鷺坂《さぎさか》` |
| 余白 with the standard mark | `《《余白》》` |
| 余白 with filled circles | `｜余白《●》` |
| The character 《 | `｜《` |

Ruqoku reads these forms when it opens a file, when you paste text from another program, and when you type notation:

- A bar, the base, and the reading in `《》`, as in `｜鷺坂《さぎさか》`. The bar can be full-width `｜` or half-width `|`.
- Kanji followed by a reading with no bar, as in `鷺坂《さぎさか》`. The reading covers the run of kanji just before `《`.
- Text in doubled brackets, as in `《《余白》》`, is emphasis with the standard mark.
- A reading that is exactly one of the ten mark characters, as in `｜余白《●》`, is emphasis with that mark, not ruby.
- A bar just before `《`, as in `｜《`, is the character `《` itself.
- Anything else stays as it is written, such as a bar that starts no ruby.

Ruqoku always writes ruby with the full-width bar. Opening a file that you edited by hand doesn't change it. Ruqoku writes it in its own forms the next time you edit that document. [The project folder](../project-files/) describes the files.

## Typing assists

Typing assists are small changes Ruqoku makes as you type. Each one has a switch in **Settings > Writing**, under **Typing assists**. A project can have its own assists. In **Settings > Project**, turn off **Use application defaults** and set them there.

### Bracket pairing

With **Bracket pairing** on, typing an opening bracket adds its closing bracket after the caret, and the caret stays between them. This happens when the caret is at the end of the paragraph, or before a space, a closing bracket, or one of `、。！？…`.

- Typing the closing bracket when it is the next character moves past it instead of adding another one. This also works after **Backspace** joins lines entered together inside the pair.
- **Backspace** right after the opening bracket of an empty pair deletes both brackets.
- When your input method confirms both brackets at once, such as `「」`, the caret goes between them.
- **Bracket pairs** lists the pairs, `「」『』（）【】` by default. Write each pair as its opening bracket followed by its closing bracket.
- With **Wrap selection with brackets** also on, typing an opening bracket while text in one paragraph is selected puts the pair around the selection. Type the matching closing bracket to move past it without replacing the selected words.

In these examples, `▮` is the caret:

| Before | You type | After |
|---|---|---|
| `彼は言った。▮` | `「` | `彼は言った。「▮」` |
| `「こんにちは▮」` | `」` | `「こんにちは」▮` |
| `「▮」` | **Backspace** | `▮` |

### Paragraph indentation

A Japanese paragraph starts with a full-width space, unless it starts with an opening bracket. By default, **Indent new paragraphs (Manuscript)** is on and **Indent new paragraphs (elsewhere)** is off, so this assist works in the documents under **Manuscript** only.

- **Enter** starts the new paragraph with a full-width space, unless the text that moves to it already starts with a space or an opening bracket. The same rule applies when you select a line break and press **Enter**.
- Typing an opening bracket from **Bracket pairs** at the start of a paragraph removes the space, so `「` starts at the edge.
- Typing into an empty paragraph, or inserting a name there with **Ctrl+J**, puts the space before the first character, unless that character is a space or an opening bracket.
- A paragraph with only an automatic indent stays blank in saved files and snapshots. This holds even if you edit the next line, undo and redo other changes, or turn off indentation. Deleting the preceding line break removes the automatic space too.
- A space you type or paste is saved, even if you select the automatic space and replace it with an identical one.
- The automatic space disappears when you leave the blank paragraph, except when **Undo** has just restored it. In that case you can move the caret or open Find and still **Redo** the text.
- **Backspace** right after the space deletes it. The assist doesn't put it back while you stay in that paragraph.

Pasted text keeps its own indentation. To fix the indentation of pasted text with several paragraphs as you paste it, turn on **Apply indentation to pasted paragraphs**.

To fix the indentation of a whole document, choose **Edit > Format paragraph indentation**. It adds the space to each paragraph that starts with neither a space nor an opening bracket, and it removes the space before an opening bracket. With a selection, it changes only the selected paragraphs. A notice says how many paragraphs changed, such as **Indented 12 paragraphs**. Before it changes a whole document, Ruqoku takes a snapshot of the old text.

### Typed notation

With **Convert typed notation to ruby and emphasis** on, typing the closing `》` of `｜鷺坂《さぎさか》`, `鷺坂《さぎさか》` or `《《余白》》` turns the notation into ruby or emphasis. Typing `｜《` or `|《` gives you a literal `《` immediately. With the assist off, the characters stay as you typed them, and Ruqoku saves each `《` as `｜《` so that it stays a bracket.

If `《》` is in **Bracket pairs**, moving past the `》` that pairing added converts nothing. You can use `《》` as ordinary brackets that way.

### Punctuation as you type

In **Manuscript**, these two typing assists are on by default:

- Type `...` for `……` or `--` for `――`. A single `…` or `―` stays as you type it. Ruqoku skips shortcuts next to half-width letters or digits, as in `1...2`.
- Type `え！？本当` and you get `え！？　本当`. The full-width space goes in when you type the next letter or number. Nothing goes between the marks, before a closing bracket or at the end of a paragraph.

Both assists wait for you to confirm an input method conversion. Neither changes pasted text. You can turn either one off in **Settings > Writing > Typing assists**.

### Undo an assist

What an assist changes is its own undo step, right after the step for what you typed. Press **Ctrl+Z** once to take back the assist and keep exactly what you typed. Press it again to take back the typing.

For example, type `「` in an empty paragraph of the manuscript. Bracket pairing adds `」`. Press **Ctrl+Z**, and `「` stays alone.

### Paste without assists

**Ctrl+Shift+V**, or **Edit > Paste without assists**, pastes the clipboard text exactly as it is. Notation in it stays as plain characters, and no indentation is applied. An ordinary paste with **Ctrl+V** reads ruby and emphasis notation in text from other programs.

## Copy text

- **Ctrl+C** and **Ctrl+X** copy the text with its ruby and emphasis. Pasted in Ruqoku, they come back as ruby and emphasis. Pasted in another program, they appear as notation, such as `｜鷺坂《さぎさか》`.
- **Edit > Copy selection as plain text** copies the base text only, with no readings and no notation.

To copy a whole scene for a posting site, see [Copying and exporting](../export/).

## Check and tidy a manuscript

Ruqoku marks possible corrections with a wavy underline. The warnings themselves never change your text and aren't saved or exported.

To compare spellings such as なぜか and 何故か or check for repeated phrases, use [Proofread](../proofreading/). Those results are separate from the warnings.

- Click **3 warnings** beside the save state on the band, or run **Next warning** from the command palette, to move to the next mark and see the suggested change.
- Press **Ctrl+.** or choose **Edit > Quick fix for warning at caret** to apply just that change.
- Choose **Edit > Tidy Manuscript** to fix all enabled warnings in the selected paragraphs. Without a selection it checks the whole document, or every document in the Continuous view. Locked and read-only documents stay as they are.

Choose the rules in **Settings > Writing > Writing checks and tidying**. These switches control both the warnings and **Tidy Manuscript**, independently of typing assists.

| Check | What changes |
|---|---|
| Ellipses and dashes | `...` becomes `……` and `--` becomes `――`. An odd run of `…` or `―` gets one more mark. Longer even runs and the long vowel mark in `コーヒー` stay as they are. |
| Spacing | Before the next letter or number, `！` and `？` get a full-width space in place of a missing space or a single half-width space. `「本当！？」` stays as it is. |
| Paragraph indentation | In **Manuscript**, add a missing indent or remove it before an opening bracket. A line that wraps isn't a new paragraph. |
| Trailing whitespace | Remove spaces and tabs at the ends of paragraphs. Leave blank lines alone. |
| Periods before closing brackets | `「はい。」` becomes `「はい」`. **Closing brackets to watch** defaults to `」』`. Ordinary sentence endings keep their `。`. |

To remove only the periods, run **Remove every 。 before a closing bracket** from the command palette. It works on every document in the current view, even with a selection.

After tidying, a notice shows how many corrections were made. **Ctrl+Z** undoes them one document at a time. Before tidying a whole document, Ruqoku takes a [snapshot](../snapshots/) if anything will change.

## Insert an illustration

1. Add a picture to the project with **File > Import image…**. See [Research](../research/) for other ways to add pictures.
2. In the manuscript, put the caret in the paragraph **before** the picture. For a picture before the opening text, use a blank first paragraph.
3. Choose **Edit > Insert illustration…** or right-click and choose **Insert illustration…**. Type to narrow the list of pictures, then press **Enter** or click one.

A small mark appears at the end of the paragraph. The picture appears on its own page in the preview, PDF, EPUB and DOCX. On a blank paragraph, it takes the place of the blank line. It adds no characters to the document, text exports or copies for posting.

Choose **Document > Comments**, then **Illustrations**, to see thumbnails. The **…** menu of each one has **Edit alternative text**, for the text EPUB and DOCX carry with the picture. It starts as the picture's title. For a decorative picture, clear the field and press **Enter**. **Remove illustration from text** takes out this placement without deleting the picture. To move it, remove it here and insert it again.

Placements follow edits within a document. Undoing a paragraph join puts the picture back beside its original paragraph. When you split or merge documents, placements follow the paragraph ends. Duplicating a document also copies its placements, not the image files.

## Notes on your text

To leave a note on a phrase or sentence without writing it into your prose:

1. Select a phrase or sentence, or place the caret inside a sentence.
2. Press **Ctrl+Alt+M** (**Option+Command+M** on macOS), choose **Edit > Add comment…**, or right-click in the text and choose **Add comment…**.
3. At the top of the box, choose the kind of note. **Revision note** is chosen at first. Click the kind or use **Switch the note's kind** (by default, **Tab**) to switch to **Foreshadowing** and back.
4. Type the note and press **Enter**. Focus returns to the text right away so you can keep drafting.

Press **Esc** or click outside the box to cancel.

| Kind | What it is for | How the phrase is marked |
|---|---|---|
| **Revision note** | Something to fix, such as "Check the tone". Mark it resolved once it is done. | Yellow |
| **Foreshadowing** | A hint you plant for later, such as "The key opens the cellar". Mark it paid off once the story pays it off. | Blue |
| **Link** | A phrase that leads to a document or to a foreshadowing note. See **Link a phrase** below. | Teal |

- A resolved revision note keeps a fainter mark. With the **E-paper** theme, foreshadowing is hatched and links are dotted, so you can tell the kinds apart without colour.
- The marks follow your text as you edit or undo. If a word appears more than once, a note stays on the occurrence you marked. When you reload a document and the quoted words are gone, the note keeps its quotation and marks a point instead of highlighting the new text.
- Notes are saved in `comments.toml` under `.ruqoku/data/attachments/` and never modify the document’s text file. Only revision notes can go into a text export: choose **Revision notes** in **File > Export…** to include them for self-proofreading. See [Copying and exporting](../export/).

### Head notes

The margin of the page shows the notes beside the text they belong to: above the lines in vertical writing, and to the right of them in horizontal writing. The scene's synopsis stands at its beginning, and a thread joins every other note to its phrase. The note for the paragraph with the caret is darker than the others. Point at a note or its phrase to light up both.

Click a note to go on from it:

- A synopsis opens in the **Details** tab of the inspector.
- A revision note or an illustration opens in the **Comments** tab.
- A link goes where it points.
- A foreshadowing note opens beside its payoff. See **Follow foreshadowing** below.

When a note is cut short with "…", or folded into a round mark because the margin is crowded, point at it to read all of it.

**Head notes** on the toolbar chooses what the margin shows. Tick or untick **Synopsis**, **Revision notes**, **Foreshadowing** and **Links**. Under **Height of the head notes**, choose one of three: **Full**, **Low**, which makes the margin over vertical text lower, or **Marks**, which shows only a round mark for each line that has notes. Until you choose, Ruqoku shows marks by itself when the window has too little room for the notes. The menu stays open while you try the choices, and they apply to every page.

### The Comments tab

Open the **Comments** tab of the inspector, or choose **Document > Comments**, to see the document's notes in reading order. The command also gives the keyboard to the note at the caret, or else to the first one listed. When none are listed, it goes to the buttons that choose a kind. In Continuous view, adding a comment from this tab targets the document shown in the inspector. If the caret is in a different document, it moves to the start of the inspected one.

- The buttons at the top choose a kind: **Revision notes**, **Foreshadowing**, **Links** or **Illustrations**, each with how many the document has. When the caret is in a note, the tab shows that note's kind.
- Filter revision notes by **All**, **Open** or **Resolved**, and foreshadowing by **All**, **Open** or **Paid off**.
- The **…** menu of a note edits it, marks it resolved or paid off, turns a revision note into foreshadowing and back, or deletes it. A note keeps whether it was done when its kind changes.
- Click a note, or press **Enter** on it, to jump to its phrase in the text.

Under each foreshadowing note are the links that point at it, its payoffs. An open note with none says **No payoff yet**. Click a payoff to open its document in the next pane with the phrase selected, or click **Follow** to see the note and its payoffs side by side.

## Follow foreshadowing

Ruqoku can show the place where you plant something next to the place where it pays off. To open this view, do one of these:

- Click an arc over the band at the foot of the window.
- Click a foreshadowing note in the margin.
- Click **Follow** under a note in the **Comments** tab, or in the **Related** tab.
- Put the caret in the phrase and choose **Document > Follow the foreshadowing at the caret**.

The two passages take the place of your panes, each in the middle of its page. With more than one payoff, the buttons over the second page choose which one to show. If nothing pays the note off yet, that page lists later places where the same words come up.

| Do this | Shortcut |
|---|---|
| Go to the next or the previous foreshadowing | **F7**, **Shift+F7** |
| Move to the other page | **F6** |
| Close the view and go to the passage in your text (**Go to this passage**) | **Enter** |
| Go back to your panes as they were (**Back to where you were**) | **Esc** |

You can read and scroll both pages here, but not type in them.

## Link a phrase

A link ties a phrase to another document, such as a setting sheet or an earlier scene, or to one foreshadowing note, so you can jump there from the text. A link to a foreshadowing note is one of its payoffs. Nothing is written into the text.

1. Select the phrase, or place the caret in a sentence to link the whole sentence.
2. Press **Ctrl+L** (**Command+L** on macOS), choose **Edit > Link to…**, or right-click in the text and choose **Link to…**. The command is also in the command palette.
3. A list opens with the project's foreshadowing notes first, then its documents. A note's row shows its phrase, its text and its document. Type to narrow the list, while your input method is still composing too. Choose one with **Up** and **Down** and press **Enter**.

A notice says what the phrase now links to, and the caret sits at the end of the phrase. **Esc** closes the list and makes no link, and your caret or selection is as it was.

To add a note without changing the link, go to **Document > Comments > Links** and choose **Edit note** from its **…** menu. To remove just the note, clear the field and press **Enter**.

To follow a link, **Ctrl+click** it (**Command+click** on macOS), or put the caret in it and press **Ctrl+Enter**. Its document opens in the next pane, at the top or with the foreshadowing note's phrase selected, and the text you were in keeps the keyboard. Resting the pointer on a link, or pressing **Ctrl+I** in it, shows a card with what it points at. Where a link covers a name, the link wins. See [Names](../names/).

A link whose document or note is deleted, or whose document is in the **Trash**, is broken. It gets a wavy line, its card says why, and following it shows a notice instead. Restoring the document from the **Trash** mends the link. The **Related** tab lists the links leaving and arriving at a document, and has a button to remove a broken one. See [Names](../names/).

## Show invisible characters

Choose **View > Show or hide invisible characters** to draw faint marks for characters you can't see. The menu item has a check mark while the marks are shown.

| Character | Mark |
|---|---|
| Full-width space | A box |
| Half-width space | A dot |
| Tab | An arrow |
| End of a paragraph | A return mark |

To see the full-width spaces only, turn on **Settings > Editor > Show full-width spaces only**. The marks are drawn on the screen only.

## Change the font, size and spacing

**Text 20 · 2.2** on the toolbar shows the size and the line spacing of the text in the active pane. Click it to change them. The page changes behind the menu as you choose.

- Choose a font, and set **Size**, **Line spacing**, **Letter spacing** and **Longest line**. When the window has room for fewer characters than **Longest line**, the menu says how many fit.
- Tick **Typewriter scrolling**, **Show invisible characters**, **Underline names** or **Ruled lines** to turn them on. While **Underline names** is on, **Underline every time a name appears** is below it.
- **Editor settings…** opens the rest in **Settings > Editor**.

The font, the size and the spacing apply to every pane in the same writing direction, in every project. To set the other direction, switch to it first, or choose it in **Settings > Editor > Settings for**. [Settings](../settings/) and [Fonts](../fonts/) have the details.

## Zoom the text

| Action | Shortcut |
|---|---|
| **Zoom in** | **Ctrl++** or **Ctrl+=** |
| **Zoom out** | **Ctrl+-** |
| **Reset zoom** | **Ctrl+0** |

The same commands are in the **View** menu. Zoom goes from 50% to 300% in steps of 10%. It applies to the active pane only and doesn't change the font size in Settings. Each pane keeps its own zoom. While the zoom is not 100%, the band shows the percentage. Click it to reset the zoom.

## Undo and redo

- Press **Ctrl+Z**, or choose **Edit > Undo**, to undo.
- Press **Ctrl+Shift+Z**, or choose **Edit > Redo**, to redo. On Windows and Linux, **Ctrl+Y** also redoes.

Each document has its own history, shared by every pane that shows it. Undo in any pane takes back the latest change to that document. Typing is one step until you pause, move the caret or start a new paragraph. Each conversion you confirm with the input method is its own step, and so is each change to ruby or emphasis.

In Continuous view, Undo follows the order of edits across documents. Moving between documents keeps Redo available. A new edit in that view clears Redo for the whole view. Editing a single document in a separate pane doesn't clear Redo in the others.

The history is not kept after you quit. [Snapshots and compare](../snapshots/) keeps older versions of a document. Undo in the tree is separate from undo in the text. [The project tree](../project-tree/) explains it.

## Split a document at the caret

Press **Ctrl+K** to move the text after the caret into a new document. [The project tree](../project-tree/) covers splitting and merging documents.

## Settings that change the page

These settings change how the text looks, never the text itself. [Settings](../settings/) lists every setting.

| Setting | Tab | What it does |
|---|---|---|
| **Line-breaking strictness** | **Writing** | **Strict**, the default, keeps small kana such as `っ` and the long vowel mark `ー` from starting a line. **Normal** and **Loose** allow it. Closing brackets, `、` and `。` never start a line. |
| **Hanging punctuation** | **Writing** | On by default. Lets `、` and `。` hang past the end of a line. With it off, the last character of the line moves down to the next line with them. |
| **Highlight the current line** | **Editor** | Tints the line with the caret. |
| **Show the document title above the text** | **Editor** | Shows the title before the first line. On by default. |
| **Typewriter scrolling: keep the current line in the middle** | **Editor** | Keeps the line with the caret in the middle of the pane as you write. **View > Toggle typewriter scrolling** switches it too. |
| **Ruled lines** | **Editor** | Draws thin lines between the lines of text. On by default. |
| **Caret blink**, **Caret width** | **Editor** | Set how the caret looks. It doesn't blink with the **E-paper** theme or while your system asks for less motion. On Linux, Ruqoku reads this preference from the desktop portal at startup. |
| **Underline names** | **Editor** | Underlines the names of characters, places and other name pages where each document first uses them. On by default. See [Names](../names/). |
