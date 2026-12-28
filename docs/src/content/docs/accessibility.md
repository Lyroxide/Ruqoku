---
title: Accessibility
description: Using Ruqoku from the keyboard and with a screen reader, and how it handles motion, contrast, text size and notices.
---

You can run every command in Ruqoku from the keyboard, and a screen reader can read the interface and the text you write. This page also covers motion, contrast, text size and notices. For the full list of keys, see [Keyboard shortcuts](../shortcuts/).

## Use the keyboard

The command palette holds every command. Press **Ctrl+Shift+P**, type part of a command's name, and press **Enter**. The search matches the English and the Japanese name, so either works whichever language the interface uses. Each command shows its shortcut beside its name. In a project, typing `>` in Quick open turns its list into the palette too.

Other keys that help you move around:

- **Ctrl+P** opens **Quick open**, which finds a document or a folder by its title. Its last row searches the text for what you typed.
- **Tab** and **Shift+Tab** move between the controls of the start screen, Settings, the toolbar, the spine, the band, the inspector and dialogs. In a dialog they stay inside it until you close it.
- In **Settings**, the arrow keys go from one choice to the next in a row such as **Automatic**, **Light** and **Dark**.
- In the editor, **Tab** types instead of moving the focus. What it types is set in **Settings > Writing > Tab inserts**. **Nothing** makes it type nothing.
- In the project tree and the outline, the arrow keys move between items. **Enter** opens one, **F2** renames it and **Delete** moves it to the trash.
- On the tabs of the spine, **Up** and **Down** go from tab to tab, **Enter** opens a folder's panel, **F2** renames the folder, and **Ctrl+Up** and **Ctrl+Down** move it.
- On the band, the arrow keys go from scene to scene, and **Home** and **End** to the first and the last one. **Enter** or **Esc** goes back to the text.
- On the strip at the top of a memo on the page, the arrow keys move the memo, **Shift** with the arrow keys resizes it, and **Enter** starts writing in it.
- The head notes in the margin aren't among the stops of **Tab**. The **Comments** tab of the inspector lists the same notes for the keyboard.
- In the cards view, the arrow keys move between cards and **Ctrl+Enter** opens one. **Enter** adds a new card after the selected one.
- To move from the editor to the project tree, choose **Reveal in Tree** in the command palette. This shows the tree and selects the current document. **Shift+F10** opens the selected row's context menu.
- **Ctrl+Alt+Left**, **Ctrl+Alt+Right**, **Ctrl+Alt+Up** and **Ctrl+Alt+Down** move between panes.
- **F1** opens this guide. On the chapter tabs, use **Left** and **Right** to change chapters or **Up** and **Down** to move through topics. In the article, the arrow keys, **Page Up**, **Page Down**, **Home** and **End** scroll. **Esc** clears a search or closes the guide if the search is empty.

On Windows and Linux, Ruqoku's seal at the left end of the toolbar opens the menu. When it has the focus, **Enter** or **Space** opens it. **Up** and **Down** move through the menu, **Right** opens **File**, **Edit** and the others, **Left** goes back, and **Esc** or **Tab** closes it. A command you choose there acts on the text you were writing. On macOS the menus are in the system's menu bar.

You can change any shortcut in **Settings > Keyboard**. See [Keyboard shortcuts](../shortcuts/).

## See where the focus is

The control that has the keyboard focus shows a ring in the accent colour. Ruqoku adjusts the ring's colour so that it has a contrast of at least 4.5:1 with the background, in every theme and with every accent colour. In the **E-paper** theme, the ring is in ink.

## Use a screen reader

Ruqoku describes its interface and the editor's text to screen readers, such as Orca on Linux, VoiceOver on macOS, and NVDA or Narrator on Windows.

### The interface

Buttons, switches, tabs, choices, text fields and the rows of the project tree each give the screen reader their kind and their name. A button that shows only an icon has a name too, which you also see when you rest the pointer on it. Notices are read out as they appear. An error interrupts what the screen reader is saying, and other notices wait until it finishes. If a save fails, or a file was changed outside Ruqoku, that is read out at once. When everything is saved again, that is read out too. The ordinary saves after each pause in your writing are silent. To hear that everything is saved, press **Ctrl+S**.

The band itself is a slider called **Place in the manuscript**. Its value is the scene you are in, such as **蔦の奥, scene 2 of 3**. A head note in the margin is a button that reads out the note.

### The editor

To a screen reader, the editor is a text field with several lines. Its name is the document's title. Its text is the text of every paragraph in the pane, one line for each paragraph. In the continuous view, that covers every document the view shows.

The screen reader can follow the caret and read the selection. It can move by character, by word and by line:

- A character is what the caret moves over in one step, so a character with a combining mark counts as one.
- Words start where **Ctrl+Left** and **Ctrl+Right** stop in the editor.
- A line is a paragraph.

When a document can't be edited, the text field says it is read-only.

A screen reader doesn't get these:

- Ruby readings. The screen reader reads the base text without its reading.
- Emphasis dots.
- The titles that the continuous view shows between documents.
- The order of lines in vertical writing. Moving to the next line goes to the next paragraph, not to the next column.
- Where each character is on screen. Pointing at text with a screen reader's mouse review doesn't read it.

If a text is longer than about 350,000 Japanese characters, the screen reader gets about that much of it around the caret instead of the whole text.

## Reduce motion

Ruqoku follows your system's setting for reduced motion:

- Windows: **Animation effects**, turned off.
- macOS: **Reduce motion**, turned on.
- Linux: **Reduce motion** as reported by the desktop portal. If your desktop doesn't publish this preference, you can use the **E-paper** theme instead.

With reduced motion, Ruqoku shows the end of each animation at once. That covers the fades between views and panels, the fade of the focus mode bar, the movements on the start screen, and those of menus, dialogs and other controls. The caret doesn't blink either. The **E-paper** theme does the same, whatever your system's setting.

Ruqoku reads the setting when it starts. If you change it while Ruqoku is open, restart Ruqoku.

## Stop the caret blinking

To keep the caret solid, turn off **Settings > Editor > Caret blink**. It is solid without that when your system asks for reduced motion and in the **E-paper** theme. The carets in search boxes and other fields go by the same setting. When the caret blinks, it stays solid while you type. In the same group, **Caret width** makes the caret up to 4 px wide, and **Highlight the current line** marks the line that holds the caret.

## Contrast and colour

Choose **Automatic**, **Light** or **Dark** and a theme in **Settings > Appearance**. Ruqoku decides how light or dark each colour of a theme is, so these hold in every theme, one you make yourself included:

- Text on the page has a contrast of at least 9:1 with it, and small text in the window at least 4.5:1.
- Text on the band, links and focus rings have a contrast of at least 4.5:1 with what is behind them.
- Selected text and the row you chose in a list stay readable.
- The colours for success, warnings and errors are darkened or lightened until they can be read.

For the strongest contrast in the dark, turn on **Pure black background in dark**. **E-paper** uses only black, white and greys, for labels and pictures too, and no movement.

A backdrop showing through the paper can reduce the contrast. Set **Paper opacity** to 100% or choose **None** for the backdrop in [Settings > Editor](../settings/).

Colour is never the only sign of something:

- In the compare view, added text has a line under it, or on its right in vertical writing. Removed text is struck through.
- Warnings have a wavy underline, and the band shows how many there are.
- On the band, narration is filled and dialogue is hollow. An arc joins foreshadowing to its payoff, and a ring marks foreshadowing that isn't paid off yet.
- The open tab of the spine has a mark at its edge.
- The inspector and the outline's label column show a label's name beside its colour.

## Text size and zoom

The interface follows the display scale of your system. Its text sizes have no setting of their own.

To change the editor's text for good, set **Settings > Editor > Size**, from 10 to 48 px. Vertical and horizontal writing each keep their own size. **Line spacing**, **Letter spacing** and **Line length** are beside it, under **Size and spacing**.

To zoom one pane's text:

- **Ctrl+=** or **Ctrl++** zooms in.
- **Ctrl+-** zooms out.
- **Ctrl+0** goes back to 100%.

Zoom goes from 50% to 300% in steps of 10%. Each pane keeps its own zoom, and Ruqoku remembers it with the layout. When a pane isn't at 100%, the band shows its zoom. Click the number to go back to 100%. In focus mode, the zoom commands are in the **Appearance** menu of the focus mode bar.

The bundled fonts include BIZ UDMincho and BIZ UDGothic, which are designed to be easy to read. See [Fonts](../fonts/).

## Notices

Notices appear near the bottom of the window, above the middle of the band, up to four at a time.

- The mark on a notice says what kind it is: a tick for something done, an “i” for information and a triangle for an error.
- A notice that goes by itself leaves after five seconds.
- While the pointer moves over the notices, they stay. They leave five seconds after the pointer leaves them. A pointer that is already resting where a notice appears doesn't hold it, so move the pointer a little.
- A notice also stays while the keyboard focus is on one of its buttons. When the notice closes, the focus goes back to where you were working.
- When you type in a document, or open Settings or this guide, notices that the pointer was holding start their five seconds again.
- A notice offers **Undo** only while its change is the last one you made to the project's structure.
- An error stays until you close it with its **Dismiss** button.
- The **Dismiss notices** command in the command palette closes every notice at once.
