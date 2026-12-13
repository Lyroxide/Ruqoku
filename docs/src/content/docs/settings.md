---
title: Settings
description: Every setting in Ruqoku, section by section, with what it does and its default.
---

Settings holds the choices that shape how Ruqoku looks and behaves. Most of them belong to the application and apply to every project on this computer. The **Project** section and the project targets belong to the open project and are saved with it. This page goes through the sections in the order Settings lists them.

## Open Settings

- Choose **File > Settings** or press **Ctrl+,**. This works on the start screen too. On macOS, **Ruqoku > Settings** also opens it.
- Choose **Project > Project settings** to open the **Project** section.
- Choose **Project > Targets** to open the **Targets** section.
- Choose **Help > Keyboard shortcuts** to open the **Keyboard** section.

Settings takes the place of the project or the start screen in the window. The sections are listed on the left. To find a setting, type in **Search settings** above the list. The search matches English and Japanese names and shows every section that has a match.

A change applies and is saved as soon as you make it. A setting you changed shows **Reset to default**, an arrow before its control. Choose it to go back to the default.

To close Settings, press **Esc** or choose **Close settings** in the title bar. While you type in the search field, the first **Esc** clears the search instead.

## Where settings are kept

The application settings are in `settings.toml` in Ruqoku's settings folder:

- Linux: `~/.config/ruqoku/`
- macOS: `~/Library/Application Support/Ruqoku/`
- Windows: `%APPDATA%\Ruqoku\`

The same folder holds `keymap.toml` for changed shortcuts, `fonts` for imported fonts and `focus` for focus-mode presets. If `settings.toml` can't be read, Ruqoku starts with the defaults and says so at the top of Settings. Changes then apply until you quit but aren't saved, so the file isn't overwritten. Fix or remove the file and restart Ruqoku to save settings again.

The project settings are in the project's `project.ruqoku` file. See [The project folder](../project-files/).

## General

| Setting | What it does | Default |
|---|---|---|
| **Interface language** | Shows menus, dialogs and this guide in **English** or **日本語**. The start screen has the same choice. Names a project already holds, such as **Manuscript**, stay as written. | The system's language: Japanese if the system uses Japanese, otherwise English |
| **Reopen last project on launch** | Opens the most recent project when Ruqoku starts, if its folder still exists. Off, Ruqoku starts on the start screen. | On |
| **Accent colour** | Colours buttons, selections, switches, focus rings and links. The choices are **Blue**, **Indigo**, **Purple**, **Pink**, **Vermilion**, **Orange**, **Green** and **Teal**. | **Vermilion** |
| **Theme** | **Follow system**, **Light** or **Dark**, for the whole interface. | **Follow system** |

## Editor

The first row, **Settings for**, chooses **Vertical** or **Horizontal**. The font and the rows below it down to **Shorten lines to fit the window** apply to that writing mode only, so each mode keeps its own values.

| Setting | What it does | Default |
|---|---|---|
| **Font** | The typeface of the text. See [Fonts](../fonts/). | Noto Serif JP |
| **Size** | The text size, from 10 to 48 px. | 20 px vertical, 18 px horizontal |
| **Line spacing** | The distance from one line to the next, as a multiple of the text size, from 1.5 to 3.0. | 1.8 vertical, 2.0 horizontal |
| **Letter spacing** | Extra space between characters, as a share of the text size, from 0 to 0.20. | 0.00 |
| **Line length** | The most characters a line holds, from 10 to 80. | 40 chars |
| **Shorten lines to fit the window** | On, lines shorten when the pane is too small for the full line length. Off, every line has the full length. | On |

### Editor palette

The palette is the page and ink colours of the editor. You choose one for each theme. The choices are **White**, **Paper**, **Sepia**, **Dark** and **Black**.

| Setting | What it does | Default |
|---|---|---|
| **With the light theme** | The palette while the interface is light. | **Paper** |
| **With the dark theme** | The palette while the interface is dark. | **Dark** |

### Caret and display

| Setting | What it does | Default |
|---|---|---|
| **Caret blink** | Off, the caret stays solid. On, it blinks, and stays solid while you type. | On |
| **Caret width** | From 1 to 4 px. | 2 px |
| **Highlight the current line** | Marks the line that holds the caret. | Off |
| **Show the document title above the text** | Shows the title before the first line of a document. | On |
| **Typewriter scrolling: keep the current line in the middle** | Scrolls as you write so the caret's line stays in the middle of the editor. **View > Toggle typewriter scrolling** switches it too. | Off |
| **Show invisible characters** | Draws faint marks for spaces, tabs and paragraph ends. **View > Show or hide invisible characters** switches it too. | Off |
| **Show full-width spaces only** | Draws faint boxes for full-width spaces and nothing else. | Off |

## Typesetting

| Setting | What it does | Default |
|---|---|---|
| **Line-breaking strictness** | How strictly lines avoid starting with certain characters. Closing brackets, 、。 and iteration marks such as 々 never start a line. **Strict** also keeps small kana such as っ and ゃ and the long vowel mark ー from starting a line. **Normal** allows them, and **Loose** breaks lines in more places still. | **Strict** |
| **Hanging punctuation** | Lets 、。，． hang past the end of a full line instead of moving to the next one. | On |
| **Horizontal-in-vertical** | In vertical writing, sets a short run of half-width digits, or of ! and ?, across one column. **Off**, **2 digits** or **Up to 3 digits**. | **2 digits** |
| **Standard emphasis mark (vertical)** | The mark that standard emphasis shows in vertical writing, out of ten marks. | **Filled sesame** ﹅ |
| **Standard emphasis mark (horizontal)** | The mark that standard emphasis shows in horizontal writing. | **Filled dot** • |

## Typing assists

These settings change what happens as you type. [Writing Japanese](../writing/) explains each assist. A project can use its own copy of them, set in the **Project** section.

| Setting | Default |
|---|---|
| **Bracket pairing** | On |
| **Bracket pairs** | 「」『』（）【】 |
| **Wrap selection with brackets** | On |
| **Convert typed notation to ruby and emphasis** | On |
| **Indent new paragraphs (Manuscript)** | On |
| **Indent new paragraphs (elsewhere)** | Off |
| **Apply indentation to pasted paragraphs** | Off |
| **Warn about 。 before a closing bracket** | On |
| **Closing brackets to watch** | 」』 |
| **Tab inserts** | **Full-width space** |

## Structure views

These settings change the Continuous view, the Cards view and the tree. See [Views](../views/) and [The project tree](../project-tree/).

| Setting | What it does | Default |
|---|---|---|
| **Show document titles between documents** | In the Continuous view, shows each document's title where it starts. | On |
| **Boundary between documents** | In the Continuous view, a **Line** between documents, or **Extra space only**. | **Line** |
| **Clicking a document in the tree scrolls to it in the continuous view** | When the active pane shows that document in the Continuous view, a click in the tree scrolls to it instead of opening it alone. | On |
| **Card label colour** | Shows a card's label colour as a **Stripe** along one edge, or as a **Card tint** over the whole card. | **Stripe** |
| **Row direction** | Fills the Cards grid **Left to right** or **Right to left**. | **Left to right** |
| **Label colour** | In the tree, shows an item's label colour on its **Icon**, or as a **Row tint**. | **Icon** |
| **Badge at the end of each row** | What the tree shows at the end of each row: **None**, the **Character count**, the status, or **Target progress**. The status choice takes the name the project gives that field. | **None** |

## Snapshots

See [Snapshots and compare](../snapshots/).

| Setting | What it does | Default |
|---|---|---|
| **Take an automatic snapshot at the first edit of each day** | Saves a snapshot of a document before you first change it each day. | Off |
| **Automatic snapshots kept per document** | How many automatic snapshots each document keeps, from 1 to 999. | 20 |

## Targets

The first four settings belong to the application. **Project targets** belong to the open project and need one to be open. [Targets and statistics](../targets/) explains them.

| Setting | Default |
|---|---|
| **Show a notice when a target is reached** | On |
| **Writing day starts at** | 04:00 |
| **Restart session when the writing day changes** | Off |
| **Reading speed (chars/min)** | 500, from 100 to 5,000 |
| **Manuscript target** | None |
| **Deadline** | None |
| **Writing days** | Every day of the week |
| **Session target** | **None**, or **Fixed** or **Daily** |
| **Session** | **Reset session** starts a new session count |

## Focus mode

This section lists the focus-mode presets and edits the one you select. **Paper**, **Night**, **Terminal** and **Mist** are built in and can't be changed. **Duplicate** one to make your own, **Make default** to use it in focus mode, and **Delete** to remove one you made. A preset sets the text and paper colours, the paper's width, opacity and margins, the font, size and line spacing, typewriter scrolling, dimming, and the backdrop. [Focus mode](../focus-mode/) explains each one.

## Fonts

This section imports fonts and lists the ones you imported. [Fonts](../fonts/) explains it.

## Keyboard

This section is the shortcut editor. [Keyboard shortcuts](../shortcuts/) explains it.

## Project

These settings belong to the open project and are saved in its `project.ruqoku`. Without an open project the section says **Open a project to change its settings**.

| Setting | What it does | Default |
|---|---|---|
| **Title** | The project's name. It appears in the search field at the top of the window and in the list of recent projects. It can't be empty. | The title you gave the project |
| **Author** | Your name, kept with the project. | Empty |
| **Default writing mode** | The writing mode documents open in. **Ctrl+Shift+T** switches a pane to the other one. | The mode you chose when you created the project |
| **Primary count** | Whether counts and targets count **Without spaces** or **All characters**. | **Without spaces** |
| **Post to カクヨム**, **Post to 小説家になろう** | Puts that site first when you copy for posting. The ruby box then warns when a reading breaks that site's ruby rules. | Off |
| **Keep explicit marks when posting** | When you copy for posting, writes an emphasis mark other than the standard one, such as ●, as that mark instead of the site's usual emphasis. | Off |
| **小説家になろう emphasis character** | The character that stands for an emphasis mark in text for 小説家になろう. | **Middle dot** ・ |
| **Blank lines between documents** | Blank lines between documents when you copy or export several, from 0 to 5. | 1 |
| **Separator line between documents** | A line of text, such as ＊＊＊, between documents when you copy or export several. | Empty |

[Copying and exporting](../export/) explains the posting and export settings.

Under **Typing assists**, **Use application defaults** is on at first. Turn it off to give this project its own copy of the typing assists. Changes to the copy affect only this project.

The section ends with the lists of labels, statuses and keywords, and with **Custom fields**. [Planning](../planning/) explains them.
