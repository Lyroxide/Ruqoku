---
title: Focus mode
description: Write full screen with nothing but your text, and choose or design how the page looks.
---

Focus mode fills the screen with the text you are writing and hides everything else. A bar at the bottom edge appears only when you want it. Presets decide how the page looks, and you can make your own.

## Enter and leave focus mode

Press **Ctrl+Shift+Enter** or **F11** to enter focus mode, or choose **Focus mode** from the **View** menu or from **…** on the toolbar. On macOS the shortcut is **Command+Shift+Enter**, and **F11** isn't bound.

The window goes full screen and shows the active pane's text alone, on the page of your default preset. The toolbar, the spine and its panel, the inspector, the other panes and the band are hidden. The caret stays where it was. The page shows whole lines only, with a blank strip of the same size at both ends.

Focus mode needs text to show. In Cards or the outline, select one document first, and focus mode opens it.

To leave, do one of these:

- Press **Ctrl+Shift+Enter** or **F11** again.
- Press **Esc**. If the find bar is open, the first **Esc** closes it, and the next one leaves focus mode.
- Click **Leave focus mode**, the × at the end of the bar.

The window returns to the size it had. Commands that bring back the tree or the inspector, such as **Ctrl+Shift+I**, also leave focus mode. So do creating a document or folder and opening snapshots.

## Use the bar

Move the pointer to the bottom edge of the screen to bring up the bar. With a manuscript frame, the bar sits inside the lower edge of the frame. You can also move the pointer there to reveal it. The text stays in place. The bar stays while the pointer moves and fades two seconds after it stops.

To reach the bar from the keyboard, run **Focus mode: show the bar** from the command palette (**Ctrl+Shift+P**). Press **Tab** to move through its controls, and **Esc** to go back to the text.

From left to right, the bar shows:

- The document's title.
- Its character count, with its target and a bar when it has one. See [Targets and statistics](../targets/).
- The session count, with the session target when you have one.
- **縦** and **横**, to switch between vertical and horizontal writing, as **Ctrl+Shift+T** does.
- **Appearance**, a menu for the text size and the preset.
- **Leave focus mode**.

The **Appearance** menu starts with the text size, such as **Text size: 100%**, with **Zoom in**, **Zoom out** and **Reset zoom**. Below them it lists the presets. Choosing one changes the page at once and makes it your default. **Edit presets…** opens **Settings > Focus mode**.

## Typewriter scrolling

Typewriter scrolling keeps the line you are writing in the middle of the page. The text moves instead of the caret.

In focus mode, the preset decides whether typewriter scrolling is on. It is on in every built-in preset.

Outside focus mode, choose **View > Toggle typewriter scrolling**, or turn on **Typewriter scrolling: keep the current line in the middle** in **Settings > Editor**.

## Choose a preset

Three presets come with Ruqoku. They can't be changed or deleted, but you can duplicate one and change the copy.

| Preset | Page |
|---|---|
| **Paper** | The page and ink of your theme. In the light, the page fills the whole screen. In the dark, it lies on a darker ground. |
| **Night** | Light grey ink on a dark page, on a darker backdrop. |
| **Mishima Pond** | Dark ink on a translucent page with a pond scene behind it. In the dark, the scene is dimmed and the page and ink are the theme's. |

All three set 40 characters to a line, with margins of 3 characters, and dim nothing. Paper is the default and is also used if a saved preset is no longer available.

Your default preset is the one focus mode opens with. Set it from the bar's **Appearance** menu, or with **Make default** in **Settings > Focus mode**. Presets belong to the app, not to a project, so the same ones are there in every project.

When you leave focus mode, your theme and the project's backdrop return. The theme is in **Settings > Appearance**, and the backdrop is under **Editor backdrop (this project)** in **Settings > Editor**. See [Settings](../settings/).

### Local collections

Cards marked **Collection** are originals installed on this computer. Choose **Duplicate to edit** to make your own version. Deleting a copy leaves the original and its picture in place.

To install a local collection, quit Ruqoku and put its `collection` folder inside `focus` in the [settings folder](../settings/). The folder holds `presets.toml`, the pictures it names and, optionally, a `previews` folder with smaller pictures of the same names. Keep these files together when moving the collection. Your own presets are stored separately in `focus/presets.toml`.

## Make your own preset

1. Open **Settings > Focus mode**, or choose **Edit presets…** in the bar's **Appearance** menu.
2. Click **New preset**. The new preset is called **New preset** and starts out looking like **Paper**. To start from another preset instead, select its card and click **Duplicate**. The copy is called, for example, "Paper copy".
3. Change the preset's settings below **Preview**. Each change takes effect at once, and **Preview** shows it.

The presets are cards, four to a row. Each card has a picture of the preset's page and its name. It also says **Built in** for a built-in preset, and **Default** for your default. To select a preset, click its card. When the cards have the focus, the arrow keys, **Home** and **End** select a preset too.

**Preview** shows sample text with ruby and dialogue, in the selected preset's colours, font and backdrop. It uses the writing mode of the active pane, or the project's default writing mode.

A built-in preset shows every setting with its value, but you can't change them. Click **Duplicate to edit** to make a copy that you can change.

Click **Make default** to open focus mode with the selected preset. While your default isn't Paper, **Reset to default** beside **Make default** makes Paper the default again. Click **Delete** to remove one of your presets, and confirm. If it was your default, Paper becomes the default.

A new preset and a copy of **Paper** or **Mishima Pond** go with your theme, as the originals do. Once you change one of the colours or the backdrop, the preset keeps the colours it has when the theme changes. To make it go with the theme again, reset its text colour, paper colour and backdrop. Each setting has a reset button that returns it to the value a new preset starts with.

### Appearance

| Setting | What it does |
|---|---|
| **Name** | The name in the list and in the bar's menu. |
| **Text colour** | The colour of the text. |
| **Paper colour** | The colour of the page under the text. |
| **Manuscript frame** | Choose a centred frame for the text and bar, or **None** for the original page and floating bar. |
| **Frame and caret colour** | The accent for the frame, its controls and the text cursor. |
| **Ruled lines** | Draw faint rules along the text. They follow the line spacing, zoom and writing direction. |
| **Backdrop** | What surrounds the page: a **Colour**, or an **Image**. |

The last two frame settings appear only when you choose a frame. For a visual novel look, choose an image, then lower the paper's **Opacity** until you can see the scene behind the writing. The frame fits the screen in both vertical and horizontal writing.

For an image, click **Choose image…** and pick a JPEG or PNG file. Photos are shown in the orientation recorded by the camera. Ruqoku copies it into its settings folder, so moving or deleting the original doesn't affect the preset. These settings then appear:

| Setting | What it does |
|---|---|
| **Fit** | **Cover** fills the screen and crops the picture. **Contain** shows all of the picture. **Tile** repeats it. |
| **Horizontal position**, **Vertical position** | With **Cover**, choose which part stays in view when the picture is cropped. 50% centres it. For a low horizon on a wide screen, raise **Vertical position** towards 100% to keep the bottom in view. |
| **Darken** | Darkens the picture, from 0% to 100%. |
| **Blur** | Blurs the picture, from 0 to 100 pixels. |

### Paper

| Setting | What it does |
|---|---|
| **Width** | The longest line, from 10 to 80 characters. Lines are shorter when the screen is too narrow. |
| **Opacity** | How much the page hides the backdrop, from 0% to 100%. |
| **Margins** | The page beside the text on each side, from 0 to 10 characters. |

Without a frame, when the opacity is 100% and the backdrop is the paper colour, the page fills the whole screen. Otherwise the page is a sheet on the backdrop.

### Text

| Setting | What it does |
|---|---|
| **Font** | The typeface in focus mode, or **Same as editor**. See [Fonts](../fonts/). |
| **Size** | The text size, from 10 to 48 pixels, or **Same as editor**. |
| **Line spacing** | The space between lines, from 1.5 to 3.0, or **Same as editor**. |
| **Typewriter scrolling: keep the current line in the middle** | Turns typewriter scrolling on or off in focus mode. |
| **Dim all but the current** | Fades the text except around the caret: **Nothing**, **Paragraph**, **Sentence** or **Line**. |

### When the presets can't be read

Ruqoku keeps your presets in a file in its settings folder. If it can't read that file, **Settings > Focus mode** says so and shows the presets it could read. Your changes then apply until you quit but aren't saved, so the file isn't overwritten. Fix or remove the file and restart Ruqoku to save presets again.
