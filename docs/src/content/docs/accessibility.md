---
title: Accessibility
description: Using Ruqoku from the keyboard and with a screen reader, and how it handles motion, contrast, text size and notices.
---

You can run every command in Ruqoku from the keyboard, and a screen reader can read the interface and the text you write. This page also covers motion, contrast, text size and notices. For the full list of keys, see [Keyboard shortcuts](../shortcuts/).

## Use the keyboard

The command palette holds every command. Press **Ctrl+Shift+P**, type part of a command's name, and press **Enter**. The search matches the English and the Japanese name, so either works whichever language the interface uses. Each command shows its shortcut beside its name. In a project, typing `>` in the search field of the title bar opens the palette too.

Other keys that help you move around:

- **Ctrl+P** opens **Quick open**, which finds a document by its title or a phrase in its text.
- **Tab** and **Shift+Tab** move between the controls of the start screen, Settings, the inspector and dialogs.
- In the editor, **Tab** types instead of moving the focus. What it types is set in **Settings > Writing > Tab inserts**. **Nothing** makes it type nothing.
- In the project tree and the outline, the arrow keys move between items. **Enter** opens one, **F2** renames it and **Delete** moves it to the trash.
- In the cards view, the arrow keys move between cards and **Ctrl+Enter** opens one. **Enter** adds a new card after the selected one.
- To move from the editor to the project tree, choose **Reveal in Tree** in the command palette. This shows the tree and selects the current document. **Shift+F10** opens the selected row's context menu.
- **Ctrl+Alt+Left**, **Ctrl+Alt+Right**, **Ctrl+Alt+Up** and **Ctrl+Alt+Down** move between panes.
- **F1** opens this guide. On the chapter tabs, use **Left** and **Right** to change chapters or **Up** and **Down** to move through topics. In the article, the arrow keys, **Page Up**, **Page Down**, **Home** and **End** scroll. **Esc** clears a search or closes the guide if the search is empty.

On Windows and Linux the menus are in the title bar. When a menu name has the focus, **Enter** or **Space** opens it. While a menu is open, **Left** and **Right** open the menu beside it, and **Esc** closes it. On macOS the menus are in the system's menu bar.

You can change any shortcut in **Settings > Keyboard**. See [Keyboard shortcuts](../shortcuts/).

## See where the focus is

The control that has the keyboard focus shows a ring in the accent colour. Ruqoku adjusts the ring's colour so that it has a contrast of at least 4.5:1 with the background, in both themes and with every accent colour.

## Use a screen reader

Ruqoku describes its interface and the editor's text to screen readers, such as Orca on Linux, VoiceOver on macOS, and NVDA or Narrator on Windows.

### The interface

Buttons, switches, tabs, choices, text fields and the rows of the project tree each give the screen reader their kind and their name. Notices are read out as they appear. An error interrupts what the screen reader is saying, and other notices wait until it finishes. The save state in the status bar is read out when it changes, and a failed save is read out at once.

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
- Linux: animations turned off in GNOME, or the animation speed set to instant in KDE Plasma.

With reduced motion, Ruqoku shows the end of each animation at once. That covers the fades between views and panels, the fade of the focus mode bar, the ink on the start screen, and the movements of menus and other controls.

Ruqoku reads the setting when it starts. If you change it while Ruqoku is open, restart Ruqoku.

## Stop the caret blinking

To keep the caret solid, turn off **Settings > Editor > Caret blink**. This setting is separate from reduced motion. When the caret blinks, it stays solid while you type. In the same group, **Caret width** makes the caret up to 4 px wide, and **Highlight the current line** marks the line that holds the caret.

## Contrast and colour

Choose **Light**, **Dark** or **Follow system** in **Settings > General > Theme**. With every theme and accent colour:

- Text, links and focus rings in the accent colour have a contrast of at least 4.5:1 with the background. Ruqoku darkens or lightens the accent until they do.
- The colours for success, warnings and errors are adjusted the same way.
- The label on a button filled with the accent colour is white or near-black, whichever stands out more.

On dark backgrounds, selected text has a solid highlight in the accent colour. Ruqoku adjusts the shade so the selection stands out and the text stays readable.

The editor's palettes are **White**, **Paper**, **Sepia**, **Dark** and **Black**. On opaque paper each gives the text a contrast of at least 4.5:1 with the page. A backdrop showing through the paper can reduce the contrast. Set **Paper opacity** to 100% or choose **None** for the backdrop. Choose a palette for each theme in [Settings > Editor](../settings/).

Colour is never the only sign of something:

- In the compare view, added text is underlined and removed text is struck through.
- Warnings have a wavy underline, and the status bar shows how many there are.
- The inspector and the outline's label column show a label's name beside its colour.

## Text size and zoom

The interface follows the display scale of your system. Its text sizes have no setting of their own.

To change the editor's text for good, set **Settings > Editor > Size**, from 10 to 48 px. Vertical and horizontal writing each keep their own size. **Line spacing**, **Letter spacing** and **Line length** are beside it, under **Size and spacing**.

To zoom one pane's text:

- **Ctrl+=** or **Ctrl++** zooms in.
- **Ctrl+-** zooms out.
- **Ctrl+0** goes back to 100%.

Zoom goes from 50% to 300% in steps of 10%. Each pane keeps its own zoom, and Ruqoku remembers it with the layout. When a pane isn't at 100%, the status bar shows its zoom. Click the number to go back to 100%. In focus mode, the zoom commands are in the **Appearance** menu of the focus mode bar.

The bundled fonts include BIZ UDMincho and BIZ UDGothic, which are designed to be easy to read. See [Fonts](../fonts/).

## Notices

Notices appear at the bottom right of the window, up to four at a time.

- A notice that goes by itself leaves after five seconds.
- While the pointer moves over the notices, they stay. They leave five seconds after the pointer leaves them. A pointer that is already resting where a notice appears doesn't hold it, so move the pointer a little.
- When you type in a document, or open Settings or this guide, notices that the pointer was holding start their five seconds again.
- An error stays until you close it with its **Dismiss** button.
- The **Dismiss notices** command in the command palette closes every notice at once.
