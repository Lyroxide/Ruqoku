---
title: Settings
description: Every setting in Ruqoku, tab by tab, with what it does and its default.
---

Settings holds the choices that shape how Ruqoku looks and behaves. Most apply to every project on this computer. The **Project** tab, project targets and the picture you put behind the editor are saved with the open project. This page goes through the tabs in the order Settings shows them.

## Open Settings

- Choose **File > Settings** or press **Ctrl+,**. This works on the start screen too. On macOS, **Ruqoku > Settings** also opens it.
- Choose **Project > Project settings** to open the **Project** tab.
- Choose **Project > Targets** to open the **Targets** tab.
- Choose **Help > Keyboard shortcuts** to open the **Keyboard** tab.
- Choose **Help > About Ruqoku** to open the **General** tab at **About**. On macOS, **Ruqoku > About Ruqoku** does the same.

Settings takes the place of the project or the start screen in the window. At the top are **Back** and the search field. Under them is a band with the tabs: **General**, **Appearance**, **Editor**, **Writing**, **Views**, **Targets**, **Focus mode**, **Keyboard** and **Project**. The chosen tab shows its settings below, in titled groups.

To change tabs from the keyboard, press **Ctrl+Page Down** or **Ctrl+Tab** for the next tab, and **Ctrl+Page Up** or **Ctrl+Shift+Tab** for the previous one. After the last tab comes the first. While you search, each tab opens at its first match. On macOS, these keys use Control, not Command. They do nothing while the dialog for making a theme is open.

To find a setting, press **Ctrl+F** or click **Search settings**, and type. The search looks in every tab and matches English and Japanese names. It lists what it finds under the name of each tab. When the title of a group matches, the whole group is shown.

## Read the band

Over the name of each tab is a row of short lines, one for each setting in it. A longer line is a setting with a longer name, and a gap parts one group from the next.

- **A frame** on the open tab goes round the settings that are on the screen. Scroll, and it moves.
- **A dot** over a line marks a setting you changed from its default.
- **While you search**, the lines of what was found stay dark and the others fade. A number beside the tab's name says how many there are.

Point at the lines of a group to see its name. In the open tab, click them to go to that group. On the **Keyboard** tab, this also ends a search for a shortcut that hid the group. Click the name of the open tab to go back to its top. During a search, click any tab to open it at the first setting that was found there.

In a narrow window the lines are left out, and in a narrower one the names too. Point at an icon to see the tab's name.

## Change a setting and put it back

A change applies and is saved as soon as you make it. A setting you changed shows **Reset to default**, an arrow before its control. Choose it to go back to the default.

To close Settings, choose **Back** or press **Esc**. While the search field holds text, the first **Esc** clears the search instead.

## Where settings are kept

The application settings are in `settings.toml` in Ruqoku's settings folder:

- Linux: `~/.config/ruqoku/`
- macOS: `~/Library/Application Support/Ruqoku/`
- Windows: `%APPDATA%\Ruqoku\`

The same folder holds `keymap.toml` for changed shortcuts, `fonts` for imported fonts and `focus` for focus-mode presets. If some of `settings.toml` can't be read, Ruqoku uses the defaults for those settings and keeps the rest. One theme that can't be read doesn't cost you the others. A notice in the project window says so, and whether the project's [automatic backups](../saving/) are still on. Every tab, and a search, shows the error at the top. Changes to the app's settings then apply until you quit but aren't saved, so the file isn't overwritten. Shortcuts and project settings are still saved. Fix or remove the file and restart Ruqoku to save settings again.

The project settings are in the project's `project.toml` file. See [The project folder](../project-files/).

## General

### Interface

| Setting | What it does | Default |
|---|---|---|
| **Interface language** | Sets the language of menus, including text field menus, the colour picker, dialogs and this guide. You can also choose **English** or **日本語** on the start screen. Names a project already holds, such as **Manuscript**, stay as written. | **Follow system**: Japanese if it appears anywhere in your system's preferred languages, otherwise English |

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

The backup schedule belongs to this project's ID and folder on this computer. If either changes, set up backups again. See [Saving and recovery](../saving/) for how to open a ZIP.

| Setting | What it does | Default |
|---|---|---|
| **Automatic backups** | **On close** makes a ZIP each time you close the project. **Daily** makes one after the first save of project content each day. | Off |
| **Backup folder** | Choose a folder outside the project. Changing it keeps your schedule and the number of backups to keep. Ruqoku shows the subfolder that holds this project's ZIPs. | None |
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

## Appearance

The current theme controls the colours of the window and the page in every project.

### Brightness

Three small windows show what each choice looks like in the themes you have chosen. **Automatic** follows the light or dark setting of your computer, and its picture shows both. **Light** and **Dark** stay as they are. **Automatic** is the default.

**Pure black background in dark** makes the page fully black whenever the window is dark. The theme's colour stays on the band and the buttons. It's off by default.

### Themes

A theme is a colour for the band, the paper and the marks around the text. Each one is drawn as a pair of books, a light one on the left and a dark one on the right. Click a light book to use that theme while the window is light, and a dark book to use it while the window is dark. A ring goes round the book in use, with a sun or a moon in its corner.

The dark side uses the same theme as the light side until you choose a dark book. The arrow beside the title puts both sides back to **Straw** and lets the dark side follow again.

The themes that come with Ruqoku are **Straw**, **Thin ink**, **Pine needle**, **Pale indigo**, **Grey cherry**, **Unbleached**, **Navy**, **Kerria** and **E-paper**. **E-paper** uses only black, white and greys, for labels and pictures too. It is meant for e-paper screens. Text is readable in all of them.

### Make a theme

Choose **Make a theme**, or point at a theme that comes with Ruqoku and choose the copy button under it to start from its colours. The two small windows show the light and the dark side as you change it.

| Setting | What it does |
|---|---|
| **Name** | Up to 8 characters, without trailing spaces. Until you type one, the theme is named after the traditional Japanese colour nearest to its own. |
| **Colour** | The hue. |
| **Strength** | How strong the colour is on the band and the buttons. |
| **Tint of the paper** | How much of the colour the paper takes. |
| **Band** | **Pale** gives a light band with dark text, and **Bold** a dark band with light text. |

Drag a slider, or click it and use the arrow keys. With **Shift** the arrow keys move ten at a time. You don't set how light the colours are. Ruqoku does, so the text stays readable in any colour.

**Make and use** puts the theme with the others and uses it on the side you're looking at. To change a theme you made, choose the pencil under it. If it was changed in another window in the meantime, Ruqoku keeps both versions. **Delete** is in the same dialog. After you delete a theme, **Restore** under the themes brings it back, until you close Settings or add another theme.

### Share a theme

The line beside **To share it**, such as `菖蒲/325/60/35`, holds the whole theme. The four parts are the name, colour, strength and paper tint. A bold band adds `/濃` at the end. **Copy** puts it on the clipboard, to send to someone else.

To add a theme you were given, choose **Add from text** and paste the line. The dialog shows the theme before you add it. If the line can't be read, the dialog says which part is wrong.

### Details

| Setting | What it does | Default |
|---|---|---|
| **Accent colour** | The colour of the caret, the open tab and progress. **Follow the theme** takes it from the theme. The other choices are **Blue**, **Indigo**, **Purple**, **Pink**, **Vermilion**, **Orange**, **Green** and **Teal**. The E-paper theme uses ink alone. | **Follow the theme** |
| **Interface font** | The Japanese font of menus, lists and buttons: **BIZ UDゴシック** or **Noto Sans JP**. It doesn't change the text you write. | **BIZ UDゴシック** |
| **Height of the band** | How tall the band under the text is: **Automatic**, **Full**, **Low** or **Slim**. **Automatic** makes it full, or slim when the window is low. | **Automatic** |
| **Show the spine as icons** | The spine is the strip at the side of the window with the folders. On, it shows their icons instead of their names. | Off |

## Editor

The first row, **Settings for**, chooses **Vertical** or **Horizontal**. Under it, a preview shows a few paragraphs of sample text, with ruby and dialogue. The editor draws the preview in that writing mode, with its font, size and spacing and the colours of the theme. A change below shows in the preview at once.

The **Font** and **Size and spacing** groups apply to the chosen writing mode only, so each mode keeps its own values.

### Editor backdrop (this project)

This group appears while a project is open. The backdrop is saved in the project and shown in both writing modes and in every pane. The colour of the paper itself comes from the theme in **Settings > Appearance**.

| Setting | What it does | Default |
|---|---|---|
| **Backdrop** | **None** fills the pane with paper. **Colour** adds a colour around the paper. **Image** asks for a picture to copy into the project. | **None** |
| **Paper opacity** | How much of the backdrop the paper hides. At 100% the backdrop shows only around the paper. | 90% |

For an image, **Cover** fills the pane. Use **Horizontal position** and **Vertical position** to choose which part stays in view. **Contain** fits the whole picture and **Tile** repeats it. Adjust **Darken** and **Blur** to keep the text easy to read. The folder button chooses another picture. The preview shows your changes.

If Ruqoku can't read a picture you choose, it keeps the previous backdrop. If the saved picture is missing from the project, the editor uses opaque paper. Choose another picture or set **Backdrop** to **None**.

The backdrop is the same in the light and in the dark. It doesn't change your [Focus mode](../focus-mode/) presets or the exported text.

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
| **Line spacing** | The distance from one line to the next, as a multiple of the text size, from 1.5 to 3.0. A step here adds or subtracts 0.1, so 2.15 becomes 2.25 or 2.05. | 2.2 |
| **Letter spacing** | Extra space between characters, as a share of the text size, from 0 to 0.20. | 0.00 |
| **Line length** | The most characters a line holds, from 10 to 80. | 40 chars |
| **Shorten lines to fit the window** | On, lines shorten when the pane is too small for the full line length. Off, every line has the full length. | On |

### Caret and display

| Setting | What it does | Default |
|---|---|---|
| **Caret blink** | Off, the caret stays solid. On, it blinks, and stays solid while you type. | On |
| **Caret width** | From 1 to 4 px. | 2 px |
| **Highlight the current line** | Marks the line that holds the caret. | Off |
| **Ruled lines** | Draws thin lines between the lines of text, leaving gaps for visible readings and emphasis marks where space is tight. | On |
| **Show the document title above the text** | Shows the title before the first line of a document. | On |
| **Typewriter scrolling: keep the current line in the middle** | Scrolls as you write so the caret's line stays in the middle of the editor. **View > Toggle typewriter scrolling** switches it too. | Off |
| **Show invisible characters** | Draws faint marks for spaces, tabs and paragraph ends. **View > Show or hide invisible characters** switches it too. | Off |
| **Show full-width spaces only** | Draws faint boxes for full-width spaces and nothing else. | Off |
| **Underline names** | Underlines the names of name pages in the text with faint dots, where each document first uses them. **View > Show or hide name underlines** switches it too. See [Names](../names/). | On |
| **Underline every time a name appears** | Underlines a name wherever it stands, not only the first time in a document. | Off |

### Head notes

Head notes stand in the margin over the lines they belong to.

| Setting | What it does | Default |
|---|---|---|
| **Synopsis**, **Revision notes**, **Foreshadowing**, **Links** | Chooses which kinds of notes the margin shows. | On |
| **Height of the head notes** | How much room the notes have: **Automatic**, **Full**, **Low** or **Marks**. **Low** makes the margin over vertical text lower, with fewer characters to a line. **Marks** shows a round mark for each line that has notes instead of the notes. **Automatic** is full, or marks where the text would have too little room. | **Automatic** |

### Imported fonts

**Add font…** imports a font file. Each font you imported is listed in its own typeface, with **Remove**. [Fonts](../fonts/) explains importing.

## Writing

### Typesetting

| Setting | What it does | Default |
|---|---|---|
| **Line-breaking strictness** | How strictly lines avoid starting with certain characters. Closing brackets, 、。 and iteration marks such as 々 never start a line. **Strict** also keeps small kana such as っ and ゃ and the long vowel mark ー from starting a line. **Normal** allows them, and **Loose** breaks lines in more places still. | **Strict** |
| **Hanging punctuation** | Lets 、。，． hang past the end of a full line instead of moving to the next one. In type so large that they would not fit in the window, they move to the next line all the same. | On |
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
| **Convert ... to …… and -- to ―― (Manuscript)** | On |
| **Insert a full-width space after ！ or ？ (Manuscript)** | On |
| **Tab inserts** | **Full-width space** |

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
| **Row direction** | Fills the Cards grid **As the book is bound**, which is from the right for a vertical book, or always **Left to right** or **Right to left**. | **As the book is bound** |

In `settings.toml`, the three values for `cards_direction` are `"binding"`, `"left_to_right"` and `"right_to_left"`, respectively.

### Tree

| Setting | What it does | Default |
|---|---|---|
| **Label colour** | Shows an item's label colour on its **Icon**, or as a **Row tint**. | **Icon** |
| **Badge at the end of each row** | What the tree shows at the end of each row: **None**, the **Character count**, the status, or **Target progress**. The status choice takes the name the project gives that field. | The status |

## Targets

The first group applies to every project. **Project targets** and **New manuscript documents** apply only to the open project. See [Targets and statistics](../targets/).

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
| **New manuscript documents** | **Inherit** for the template and for the character target and upper limit |

## Focus mode

This tab shows the focus-mode presets as cards. Each card has a picture of the preset's page and its name, and marks a built-in preset **Built in** and your default preset **Default**. Click a card to select that preset.

Above the cards are **New preset**, **Duplicate**, **Make default** and, for a preset you made, **Delete**. **Preview** shows sample text in the selected preset's look, on its backdrop. Below it are the preset's settings, in the groups **Appearance**, **Paper** and **Text**. A preset sets the text and paper colours, the backdrop, the paper's width, opacity and margins, the font, size and line spacing, typewriter scrolling, and dimming.

**Paper**, **Night** and **Mishima Pond** are built in. Like presets marked **Collection**, they can be duplicated but not changed or deleted. Choose **Duplicate to edit** to customise the frame, ruled lines and other settings on a copy. See [Focus mode](../focus-mode/).

## Keyboard

This tab is the shortcut editor, with the commands grouped by menu. [Keyboard shortcuts](../shortcuts/) explains it.

## Project

These settings belong to the open project and are saved in its `project.toml`. Without an open project the tab says **Open a project to change its settings**.

### Details

| Setting | What it does | Default |
|---|---|---|
| **Title** | The project's name. It appears on the spine, on the cover and in the list of recent projects. It can't be empty. | The title you gave the project |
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

The tab ends with the lists of labels, statuses and keywords, and with **Custom fields**. Names are saved without spaces at either end. A name you haven't edited follows changes made elsewhere, even while Settings is open. [Planning](../planning/) explains these lists.
