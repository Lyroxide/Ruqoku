---
title: Fonts
description: The Japanese fonts that come with Ruqoku, how to choose the editor's font, and how to use system and imported fonts.
---

Ruqoku draws your text in a font you choose for each writing mode. It comes with eight Japanese fonts, so your text looks the same on any computer that runs Ruqoku. You can also use fonts installed on the computer, or import font files.

## The bundled fonts

| Font | Style | Weights |
|---|---|---|
| Noto Serif JP | Mincho. The default for both writing modes. | Regular, Bold |
| Noto Sans JP | Gothic | Regular, Bold |
| Shippori Mincho | Mincho | Regular |
| Zen Old Mincho | Mincho | Regular |
| BIZ UDMincho | Mincho, a universal design face made for legibility | Regular |
| BIZ UDGothic | Gothic, a universal design face made for legibility | Regular |
| Zen Maru Gothic | Rounded Gothic | Regular |
| Klee One | A handwritten style. Ruqoku treats it as a Mincho, and writes synopses, memos and head notes in it. | Regular |

All of them are under the SIL Open Font License. **Settings > General** lists them under **About**, in **Bundled fonts**. On Linux, Ruqoku also brings Noto Color Emoji, which draws emoji in the interface when the system has no emoji font of its own.

When a font lacks a character, Ruqoku draws that character with Noto Serif JP or Noto Sans JP. It tries the one of the same style first: Noto Serif JP for a Mincho, Noto Sans JP for a Gothic.

## Choose the editor's font and size

1. Open **Settings** with **Ctrl+,** and choose **Editor**.
2. In **Settings for**, choose **Vertical** or **Horizontal**.
3. Under **Font**, choose a font. The font list has one row for each family, with its name drawn in that font. The rows are in three sections: **Bundled**, **Imported** and **System**. To narrow the list, type part of a name in **Search fonts**.
4. Under **Size and spacing**, set **Size** with the minus and plus buttons, from 10 to 48 px.

The preview at the top of the tab shows the opening of 吾輩は猫である, with ruby and dialogue. The editor draws it in the chosen writing mode, font and size, so it looks as your text will. Each writing mode keeps its own font and size. **In use** names the current font. To go back to Noto Serif JP, choose **Reset to default** beside it.

To make the text bigger or smaller in one pane without changing the setting, press **Ctrl++**, **Ctrl+-** or **Ctrl+0**. A focus-mode preset can use its own font, or **Same as editor**. See [Focus mode](../focus-mode/).

## Use a system font

The **System** section lists the fonts installed on this computer. At first it lists only the families that hold every hiragana, katakana and JIS level-1 kanji. Turn on **Show all families**, under the list, to list every family.

Each family has one row. Choose it to use the family's regular style, the weight nearest to Regular. When the family has other weights, such as W3 or Bold, a **Weight** row appears under **Show all families**. Choose the weight there. A family that Ruqoku can't read is greyed out with the reason, and you can't choose it. Ruqoku reads a system font where it is installed and never copies it.

Ruqoku looks for system fonts when it starts and each time you open Settings. **Scanning system fonts…** shows while it looks, so a font you installed with Ruqoku open appears the next time you open Settings.

## Checks on a new font

When you choose a system font or import one, Ruqoku checks it and shows what it found in Settings:

- **Missing characters will be drawn in the fallback font**: the font lacks some hiragana, katakana or JIS level-1 kanji.
- **Punctuation and brackets will use the fallback font in vertical writing**: the font has no vertical forms.
- **Glyphs will be centred in vertical writing**: the font has no vertical metrics.
- **The instance matching the chosen style will be used**: the font is a variable font.

The font still works. The messages tell you where it falls short.

## Import a font

Import a font file to use a font that isn't installed, or to keep a font even if the original file moves.

1. Open **Settings** and choose **Editor**.
2. Under **Imported fonts**, choose **Add font…** and pick a `.ttf`, `.otf`, `.ttc` or `.otc` file.
3. If the file holds several faces, a list of them appears. Clear the faces you don't want and choose **Import selected**.

Ruqoku copies the file into its fonts folder and shows a notice that names the font. The font then appears in the **Imported** section of the font list, and under **Imported fonts** with its name drawn in that font. If Ruqoku can't import the file, the notice starts with **Could not import font:** and gives one of these reasons: **Permission denied**, **Cannot read font file**, **Cannot write to the imported fonts folder**, **Not a valid font file** or **Font has no glyph outlines**.

When you import a font, any warnings about it, such as missing vertical forms, appear under that family in **Imported fonts**. Removing the family clears its warnings.

Importing a newer file with the same family, style and weight replaces that style. The family's other weights remain available.

### Where imported fonts are kept

Imported fonts are in the `fonts` folder of Ruqoku's settings folder:

- Linux: `~/.config/ruqoku/fonts/`
- macOS: `~/Library/Application Support/Ruqoku/fonts/`
- Windows: `%APPDATA%\Ruqoku\fonts\`

Ruqoku loads them when it starts. A file there that it can't read is skipped, with the notice **Skipped unreadable font file:** and the file's name.

The `imported.toml` file records which faces to use. If Ruqoku can't read it, it leaves the file alone and skips imported fonts rather than showing faces you removed. Restore a working copy and restart Ruqoku.

### Remove an imported font

In **Settings > Editor**, under **Imported fonts**, choose **Remove** beside the font. Ruqoku deletes its copy. The editor goes back to Noto Serif JP wherever it used that font. Your focus mode presets that used it switch to **Same as editor**. A notice tells you what changed.

## Fonts on another computer

Your font choices belong to the application settings on this computer, not to the project. A project you open on another computer shows in that computer's fonts, and imported fonts don't travel with a project. For text that looks the same everywhere, choose a bundled font.

If the settings name a system font that this computer lacks, Ruqoku shows **System font “…” is not installed; using the default font** and uses Noto Serif JP. If they name an imported font that is no longer in the fonts folder, the editor uses Noto Serif JP. The settings keep the font's name in both cases. Install or import the font, and Ruqoku uses it again.

## The interface font

Menus, lists, buttons and dialogs are drawn in BIZ UDGothic, one of the bundled fonts, so kanji keep their Japanese forms whatever the system's language. To use Noto Sans JP instead, open **Settings > Appearance** and change **Interface font** under **Details**. The list there writes the first one as **BIZ UDゴシック**. Your choice doesn't change the text you write.

Some parts of the window keep a font of their own: titles are in Noto Serif JP, and synopses, memos and head notes in Klee One. A character that the bundled fonts lack comes from the system's interface font. The size of the interface follows the system's display scaling. See [Accessibility](../accessibility/).
