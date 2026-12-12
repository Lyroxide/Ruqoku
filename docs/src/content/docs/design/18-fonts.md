---
title: "18. Fonts"
---

*Requirements prefixed `FN`. Milestone M1 (bundled fonts, selection). M2 (imported fonts, system fonts).*

## 18.1 Rule

The manuscript editor can use three kinds of font: **bundled fonts**, **imported fonts** and **system fonts** installed on the computer (D11). In every case the text engine reads glyph tables directly from the font *file* to do vertical layout, so a font is usable only if Ruqoku can read its file. Bundled fonts look identical on all three platforms; imported and system fonts depend on the machine.

Font and size settings affect the editor only, never export (EX-9).

## 18.2 Bundled fonts

All bundled fonts come from Google Fonts under the SIL Open Font License 1.1, which permits redistribution with the application. Each font's licence text ships beside it.

| Family | Style | Weights bundled | Role |
|---|---|---|---|
| **Noto Serif JP** | Mincho | Regular, Bold | Default for both writing modes; fallback for all serif faces |
| **Noto Sans JP** | Gothic | Regular, Bold | Interface CJK face; final fallback |
| **Shippori Mincho** | Mincho, literary | Regular | Choice |
| **Zen Old Mincho** | Mincho, old style | Regular | Choice |
| **BIZ UDMincho** | Mincho, high legibility | Regular | Choice |
| **BIZ UDGothic** | Gothic, high legibility | Regular | Choice |
| **Zen Maru Gothic** | Rounded Gothic | Regular | Choice |
| **Klee One** | Textbook (教科書体) style | Regular | Choice |
| **Noto Color Emoji** | Emoji | — | Linux builds only, used when the system has no colour emoji font. macOS and Windows use the system emoji font (TY-24) |

- **FN-1** Bundled fonts are static single-face files (not variable fonts), so the text engine and the renderer always agree on the exact glyph outlines and metrics.
- **FN-2** Every bundled text font must pass the vertical-writing checks of FN-6 with no warnings; this is verified by an automated test.
- **FN-3** The total size of bundled fonts is budgeted at 70 MB uncompressed. If the list above exceeds the budget, families are dropped from the bottom of the "Choice" rows first *(verify actual sizes in M1)*.

## 18.3 Imported fonts

- **FN-4** Settings ▸ Fonts ▸ **Add font…** accepts `.ttf`, `.otf`, `.ttc` and `.otc` files. The file is copied into the application's font folder (§19.9), so the font keeps working if the original moves. For a collection file the user picks which faces to add.
- **FN-5** Imported fonts appear in the editor's font menus beside bundled fonts, marked as imported, each with a preview line of Japanese text in both writing modes. An imported font can be removed; documents using it fall back to the default with a notice.
- **FN-6** On import, and when a system font is first selected, the font is validated and the result shown:

| Check | If it fails |
|---|---|
| The file parses and contains outlines | The import is refused |
| Coverage of hiragana, katakana and the JIS level-1 kanji | Warning: "Missing characters will be drawn in the fallback font" |
| Vertical alternates (`vert` or `vrt2`) | Warning: "Punctuation and brackets will use the fallback font in vertical writing" |
| Vertical metrics (`vmtx`) | Note: "Glyphs will be centred in vertical writing" |
| A variable font | Note: "The instance matching the chosen style will be used" (FN-14); for an imported file with no matching named instance, the default instance |

- **FN-7** Fonts are loaded at startup and on import without restarting. A font file that has become unreadable is skipped with a notice and does not prevent startup.
- **FN-8** Downloading additional font families from within the application is `[Later]`.

## 18.4 System fonts

- **FN-11** The editor's font menus have three sections — **Bundled**, **Imported** and **System** — with a search field. The System section lists the font families installed on the computer, found through the operating system's font catalogue (fontconfig on Linux, Core Text on macOS, DirectWrite on Windows), each with its styles.
- **FN-12** By default the System section shows only families that cover Japanese (hiragana, katakana and the JIS level-1 kanji); a switch shows all families. The list is built in the background after launch and refreshed when the settings page is opened, so fonts installed while Ruqoku is running appear without a restart.
- **FN-13** Choosing a system font makes Ruqoku read the font's file from where it is installed. The file is **never copied** into the project or the application's folders — system fonts are often licensed for that computer only — and the setting stores the family and style names, not a path. The face is then registered under a private name and verified exactly like a bundled font (AR-10), so the same installed font cannot be confused with another version.
- **FN-14** System fonts commonly live in collection files holding several faces, and some are variable fonts. Ruqoku extracts the chosen face from its collection, and for a variable font uses the named instance matching the chosen style (weight). Both cases are covered by spike S1.
- **FN-15** A system font whose file cannot be read — some platforms keep certain fonts where applications cannot open them — is shown greyed in the list with the reason, and cannot be selected.
- **FN-16** If a selected system font is missing at the next launch (uninstalled, or the settings were carried to another computer), the editor falls back to the bundled default for that writing mode and says so once. The stored choice is kept, so the font comes back into use when it is installed again.
- **FN-17** Only the fonts actually selected are loaded. Listing the catalogue reads names and coverage, not whole files, and font files are memory-mapped rather than read into memory.

## 18.5 Interface font

- **FN-9** The interface uses the operating system's UI font for Latin text. For Japanese text it prefers bundled **Noto Sans JP**, so that kanji are always drawn with Japanese glyph forms regardless of the system's locale and font configuration (a system set to another CJK locale would otherwise substitute different regional forms).
- **FN-10** The interface font is not user-configurable in v1. Interface scale follows the operating system's display scaling, with an additional zoom setting `[Later]`.

## 18.6 Fallback chain

For a character missing from the selected editor font: (1) the bundled Noto face of the same class (serif or sans); (2) the other bundled Noto face; (3) a missing-glyph box showing the code point. Emoji are recognised before this chain and handled as described in TY-24. System fonts are used only when the writer selects one; they are never brought in as automatic fallback, so the same document always falls back the same way on every computer.
