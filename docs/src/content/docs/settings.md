---
title: Settings
description: Every setting in Ruqoku, tab by tab, with what it does and its default.
---

Settings holds the choices that shape how Ruqoku looks and behaves. Most apply to every project on this computer. The **Project** tab, project targets and the editor palette and backdrop you choose in a project are saved with that project. This page goes through the tabs in the order Settings shows them.

## Open Settings

- Choose **File > Settings** or press **Ctrl+,**. This works on the start screen too. On macOS, **Ruqoku > Settings** also opens it.
- Choose **Project > Project settings** to open the **Project** tab.
- Choose **Project > Targets** to open the **Targets** tab.
- Choose **Help > Keyboard shortcuts** to open the **Keyboard** tab.
- Choose **Help > About Ruqoku** to open the **General** tab at **About**. On macOS, **Ruqoku > About Ruqoku** does the same.

Settings takes the place of the project or the start screen in the window. At the top are **Back**, the search field and the tabs: **General**, **Editor**, **Writing**, **Views**, **Targets**, **Focus mode**, **Keyboard** and **Project**. The chosen tab shows its settings below, in titled groups. When the window is too narrow for the names of the tabs, the tabs show only their icons. Point at an icon to see its name.

To change tabs from the keyboard, press **Ctrl+Page Down** or **Ctrl+Tab** for the next tab, and **Ctrl+Page Up** or **Ctrl+Shift+Tab** for the previous one. After the last tab comes the first. On macOS, these keys use Control, not Command.

To find a setting, press **Ctrl+F** or click **Search settings**, and type. The search looks in every tab and matches English and Japanese names. It lists what it finds under the name of each tab. When the title of a group matches, the whole group is shown.

A change applies and is saved as soon as you make it. A setting you changed shows **Reset to default**, an arrow before its control. Choose it to go back to the default.

To close Settings, choose **Back** or press **Esc**. While the search field holds text, the first **Esc** clears the search instead.

## Where settings are kept

The application settings are in `settings.toml` in Ruqoku's settings folder:

- Linux: `~/.config/ruqoku/`
- macOS: `~/Library/Application Support/Ruqoku/`
- Windows: `%APPDATA%\Ruqoku\`

The same folder holds `keymap.toml` for changed shortcuts, `fonts` for imported fonts and `focus` for focus-mode presets. If some of `settings.toml` can't be read, Ruqoku uses the defaults for those settings. A notice in the project window says so, and whether the project's [automatic backups](../saving/) are still on. The top of Settings shows the error. Changes then apply until you quit but aren't saved, so the file isn't overwritten. Fix or remove the file and restart Ruqoku to save settings again.

The project settings are in the project's `project.toml` file. See [The project folder](../project-files/).

## General

### Interface

| Setting | What it does | Default |
|---|---|---|
| **Interface language** | Sets the language of menus, dialogs and this guide. You can also choose **English** or **日本語** on the start screen. Names a project already holds, such as **Manuscript**, stay as written. | **Follow system**: Japanese if it appears anywhere in your system's preferred languages, otherwise English |
| **Theme** | **Follow system**, **Light** or **Dark**, for the whole interface. | **Follow system** |
| **Accent colour** | Colours buttons, selections, switches, focus rings, links and the manuscript grid on the start screen. The choices are **Blue**, **Indigo**, **Purple**, **Pink**, **Vermilion**, **Orange**, **Green** and **Teal**. | **Vermilion** |

### Startup

| Setting | What it does | Default |
|---|---|---|
| **Reopen last project on launch** | Reopens only the most recently opened project, even if several were open. If the folder is missing or this is off, Ruqoku shows the start screen. | On |

### Snapshots

See [Snapshots and compare](../snapshots/).

| Setting | What it does | Default |
|---|---|---|
| **Take an automatic snapshot at the first edit of each day** | Saves a snapshot of a document before you first change it each day. | Off |
| **Automatic snapshots kept per document** | How many automatic snapshots each document keeps, from 1 to 999. | 20 |

### Backups for this project

These settings apply to the open project on this computer. See [Saving and recovery](../saving/) for how to open a ZIP.

| Setting | What it does | Default |
|---|---|---|
| **Automatic backups** | **On close** makes a ZIP each time you close the project. **Daily** makes one after the first save of project content each day. | Off |
| **Backup folder** | Choose a folder outside the project. Ruqoku shows the subfolder that holds this project's ZIPs. | None |
| **Backups to keep** | Keep this many recent ZIPs, from 1 to 999. Appears after you choose a folder. | 7 |

### Discord Rich Presence

Open a project to preview what others would see before you share it. These choices apply to every project on this computer. With several projects open, Discord shows progress for the one you're working in, including when you use a separate pane.

| Setting | What it does | Default |
|---|---|---|
| **Show writing progress on Discord** | Shows the Ruqoku logo and the manuscript character count on your Discord profile. A [manuscript target](../targets/) adds the goal and a progress bar. | Off |
| **Include the project title** | Replaces **Writing a story** with the name of the project, such as **Writing “鷺坂の白地図”**. Changes only the preview while sharing is off. | Off |

Start the Discord desktop app and sign in. **Waiting for Discord** changes to **Shared with Discord** when Discord accepts the activity. If others can't see it, check your activity privacy settings in Discord. The browser version alone doesn't work.

The bar moves as you write or delete text, not as time passes. Hover over the logo to see the percentage. A document or session target doesn't change the bar. Close all projects or turn sharing off to clear the activity. See [Privacy](../privacy/) for what gets shared.

### About

The group starts with Ruqoku's seal, its name and its version, such as **Version 0.1.1**. The rows below it are these:

| Row | What it does |
|---|---|
| **Updates** | **Check for updates** asks GitHub for the latest release. The line under **Updates** gives the answer, such as **Up to date, checked just now**. When a newer release is out, the line reads **Ruqoku 0.2.0 is available**, for example, and **Download** opens that release's page in your browser. |
| **Release notes** | **Open** shows what changed in each release, in your browser. |
| **Source code** | **Open** shows Ruqoku's source code on GitHub, in your browser. |
| **Licence** | Ruqoku is free software under GPL-3.0-or-later. The licence texts and credits come with Ruqoku. |
| **Bundled fonts** | The fonts that come with Ruqoku, all under SIL OFL 1.1. See [Fonts](../fonts/). |

Ruqoku checks for updates only when you choose **Check for updates**. It never checks by itself and never updates itself. [Privacy](../privacy/) says what the check sends.

If the check fails, the line starts with **Couldn't check:** and gives the reason, such as **GitHub can't be reached**. **No release found** means GitHub has no published release to name.

### Team

**Team** lists the people who make Ruqoku. **Profile** opens a person's GitHub profile in your browser. **All contributors** opens the list of everyone who has worked on Ruqoku's code.

## Editor

The first row, **Settings for**, chooses **Vertical** or **Horizontal**. Under it, a preview shows a few paragraphs of sample text, with ruby and dialogue. The editor draws the preview in that writing mode, with the font, size and spacing of that mode and the editor palette of the current theme. A change below shows in the preview at once.

The **Font** and **Size and spacing** groups apply to the chosen writing mode only, so each mode keeps its own values.

### Editor palette and backdrop

The palette sets the paper and ink colours. Choose **White**, **Paper**, **Sepia**, **Dark** or **Black** for each theme. With a project open, the choices apply to that project alone, in both writing modes and in every pane. **Reset to default** returns that theme to the application palette. To change the application palettes, open **Settings > Editor** from the start screen.

| Setting | What it does | Default |
|---|---|---|
| **With the light theme** | The palette while the interface is light. | **Paper** |
| **With the dark theme** | The palette while the interface is dark. | **Dark** |
| **Backdrop** | **None** fills the pane with paper. **Colour** adds a colour around the paper. **Image** asks for a picture to copy into the project. | **None** |
| **Paper opacity** | How much of the backdrop the paper hides. At 100% the backdrop shows only around the paper. | 90% |

For an image, **Cover** fills the pane. Use **Horizontal position** and **Vertical position** to choose which part stays in view. **Contain** fits the whole picture and **Tile** repeats it. Adjust **Darken** and **Blur** to keep the text easy to read. The folder button chooses another picture. The preview shows your changes.

If Ruqoku can't read a picture you choose, it keeps the previous backdrop. If the saved picture is missing from the project, the editor uses opaque paper. Choose another picture or set **Backdrop** to **None**.

The backdrop is shared by the two themes. It doesn't change your [Focus mode](../focus-mode/) presets or the exported text.

### Font

**In use** names the font of the chosen writing mode. Under it are **Search fonts** and the font list. The list has one row for each family, and each name is drawn in its own typeface. The rows are in three sections: **Bundled**, **Imported** and **System**. Choose a row to use that font.

| Setting | What it does | Default |
|---|---|---|
| **In use** | The typeface of the text. See [Fonts](../fonts/). | Noto Serif JP |
| **Show all families** | Off, the **System** section lists only the families that hold every hiragana, katakana and JIS level-1 kanji. On, it lists every family. | Off each time Settings opens |
| **Weight** | Shown when the chosen system family has more than one weight. Chooses the weight to use. | The weight nearest to Regular |

### Size and spacing

| Setting | What it does | Default |
|---|---|---|
| **Size** | The text size, from 10 to 48 px. | 20 px vertical, 18 px horizontal |
| **Line spacing** | The distance from one line to the next, as a multiple of the text size, from 1.5 to 3.0. | 1.8 vertical, 2.0 horizontal |
| **Letter spacing** | Extra space between characters, as a share of the text size, from 0 to 0.20. | 0.00 |
| **Line length** | The most characters a line holds, from 10 to 80. | 40 chars |
| **Shorten lines to fit the window** | On, lines shorten when the pane is too small for the full line length. Off, every line has the full length. | On |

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
| **Underline names** | Underlines the names of name pages in the text with faint dots. **View > Show or hide name underlines** switches it too. See [Names](../names/). | On |

### Imported fonts

**Add font…** imports a font file. Each font you imported is listed in its own typeface, with **Remove**. [Fonts](../fonts/) explains importing.

## Writing

### Typesetting

| Setting | What it does | Default |
|---|---|---|
| **Line-breaking strictness** | How strictly lines avoid starting with certain characters. Closing brackets, 、。 and iteration marks such as 々 never start a line. **Strict** also keeps small kana such as っ and ゃ and the long vowel mark ー from starting a line. **Normal** allows them, and **Loose** breaks lines in more places still. | **Strict** |
| **Hanging punctuation** | Lets 、。，． hang past the end of a full line instead of moving to the next one. | On |
| **Horizontal-in-vertical** | In vertical writing, sets a short run of half-width digits, or of ! and ?, across one column. **Off**, **2 digits** or **Up to 3 digits**. | **2 digits** |
| **Standard emphasis mark (vertical)** | The mark that standard emphasis shows in vertical writing, out of ten marks. | **Filled sesame** ﹅ |
| **Standard emphasis mark (horizontal)** | The mark that standard emphasis shows in horizontal writing. | **Filled dot** • |

### Typing assists

These settings change what happens as you type. [Writing Japanese](../writing/) explains each assist. A project can use its own copy of them, set in the **Project** tab.

| Setting | Default |
|---|---|
| **Bracket pairing** | On |
| **Bracket pairs** | 「」『』（）【】 |
| **Wrap selection with brackets** | On |
| **Convert typed notation to ruby and emphasis** | On |
| **Indent new paragraphs (Manuscript)** | On |
| **Indent new paragraphs (elsewhere)** | Off |
| **Apply indentation to pasted paragraphs** | Off |
| **Convert ... to …… and -- to ―― (Manuscript)** | On for new settings |
| **Insert a full-width space after ！ or ？ (Manuscript)** | On for new settings |
| **Tab inserts** | **Full-width space** |

When you upgrade, the two new punctuation assists stay off until you turn them on.

### Writing checks and tidying

Choose which conventions to mark with a wavy underline and correct with **Edit > Tidy Manuscript**. These settings don't change what you type. See [Writing Japanese](../writing/) for examples.

| Setting | Default |
|---|---|
| **Paired ellipses and dashes** | On |
| **Full-width space after ！ or ？** | On |
| **Paragraph indentation (Manuscript)** | On |
| **Trailing whitespace** | On |
| **Warn about 。 before a closing bracket** | On |
| **Closing brackets to watch** | 」』 |

## Views

These settings change the Continuous view, the Cards view and the tree. See [Views](../views/) and [The project tree](../project-tree/).

### Continuous

| Setting | What it does | Default |
|---|---|---|
| **Show document titles between documents** | Shows each document's title where it starts. | On |
| **Boundary between documents** | A **Line** between documents, or **Extra space only**. | **Line** |
| **Clicking a document in the tree scrolls to it in the continuous view** | When the active pane shows that document in the Continuous view, a click in the tree scrolls to it instead of opening it alone. | On |

### Cards

| Setting | What it does | Default |
|---|---|---|
| **Card label colour** | Shows a card's label colour as a **Stripe** along one edge, or as a **Card tint** over the whole card. | **Stripe** |
| **Row direction** | Fills the Cards grid **Left to right** or **Right to left**. | **Left to right** |

### Tree

| Setting | What it does | Default |
|---|---|---|
| **Label colour** | Shows an item's label colour on its **Icon**, or as a **Row tint**. | **Icon** |
| **Badge at the end of each row** | What the tree shows at the end of each row: **None**, the **Character count**, the status, or **Target progress**. The status choice takes the name the project gives that field. | **None** |

## Targets

The first group belongs to the application. **Project targets** belong to the open project and need one to be open. [Targets and statistics](../targets/) explains them.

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

This tab shows the focus-mode presets as cards. Each card has a picture of the preset's page and its name, and marks a built-in preset **Built in** and your default preset **Default**. Click a card to select that preset.

Above the cards are **New preset**, **Duplicate**, **Make default** and, for a preset you made, **Delete**. **Preview** shows sample text in the selected preset's look, on its backdrop. Below it are the preset's settings, in the groups **Appearance**, **Paper** and **Text**. A preset sets the text and paper colours, the backdrop, the paper's width, opacity and margins, the font, size and line spacing, typewriter scrolling, and dimming.

**Paper** and **Night** are built in. Like presets marked **Collection**, they can be duplicated but not changed or deleted. Choose **Duplicate to edit** to customise the frame, ruled lines and other settings on a copy. See [Focus mode](../focus-mode/).

## Keyboard

This tab is the shortcut editor. [Keyboard shortcuts](../shortcuts/) explains it.

## Project

These settings belong to the open project and are saved in its `project.toml`. Without an open project the tab says **Open a project to change its settings**.

### Details

| Setting | What it does | Default |
|---|---|---|
| **Title** | The project's name. It appears in the search field at the top of the window and in the list of recent projects. It can't be empty. | The title you gave the project |
| **Author** | Your name, stored in the project and in the metadata of exported books. The A4 layouts omit it. | Empty |
| **Default writing mode** | The writing mode documents open in. **Ctrl+Shift+T** switches a pane to the other one. | The mode you chose when you created the project |
| **Include spaces in character count** | Counts each space, full-width space and tab as one character, including in [targets and writing history](../targets/). | Off |

### Names

| Setting | What it does | Default |
|---|---|---|
| **Ruby on names** | Where a name whose reading is written as ruby gets its ruby, when you insert a name or add ruby to names: **First in each document** or **Every time**. | **First in each document** |

[Names](../names/) explains the rule.

### Export and posting

| Setting | What it does | Default |
|---|---|---|
| **Keep explicit marks when posting** | When you copy for posting, writes an emphasis mark other than the standard one, such as ●, as that mark instead of the site's usual emphasis. | Off |
| **Emphasis character for ruby dots** | The mark used in place of emphasis on 小説家になろう, ノベルアップ＋ and note. | **Middle dot** ・ |
| **Blank lines between documents** | Blank lines between documents in a posting copy or text file, from 0 to 5. | 1 |
| **Separator line between documents** | A line of text, such as ＊＊＊, between documents in a posting copy or text file. | Empty |

Posting copies always use these separators. Text files use them unless you set different values in **Export**. To follow the project settings again, click the undo arrow beside the changed field in **Export**. See [Copying and exporting](../export/).

### Typing assists

**Use application defaults** is on at first. Turn it off to give this project its own typing assists and writing checks. Changes to those settings affect only this project.

### Labels, statuses, keywords and custom fields

The tab ends with the lists of labels, statuses and keywords, and with **Custom fields**. [Planning](../planning/) explains them.
