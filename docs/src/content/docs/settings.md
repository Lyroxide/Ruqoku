---
title: Settings, themes and fonts
description: Navigating Settings, custom themes and sharing codes, project backdrops, bundled/system/imported fonts and Discord Rich Presence.
---

## Navigating Settings (Ctrl+,)

Settings applies and saves changes immediately (the **Project** tab, **Project targets**, **Backups for this project** and **Editor backdrop** apply to the open project; everything else is per computer).

- **Ctrl+F** searches across all tabs in both English and Japanese; **Ctrl+Tab** / **Ctrl+Page Down** and **Ctrl+Shift+Tab** / **Ctrl+Page Up** switch tabs (using Control on macOS; disabled while **Make/Edit a theme** or **Add from text** is open).
- Dots over the top band mark modified settings; click the reset arrow beside any control to restore its default.
- **Unreadable `settings.toml`:** Unreadable keys fall back to defaults (a bad custom theme leaves the others intact), and app-setting changes stay in memory until quit without overwriting the file (shortcuts and project settings still save; check the notice if automatic backups were paused). Fix or remove `settings.toml` (see [The project folder](../project-files/)) and restart.

## Themes and sharing (Settings > Appearance)

Choose **Automatic**, **Light** or **Dark** (plus **Pure black background in dark**). Click a theme's light or dark book independently to pair different themes for light and dark mode (dark follows light until chosen separately).

Nine themes are built in: **Straw** (default), **Thin ink**, **Pine needle**, **Pale indigo**, **Grey cherry**, **Unbleached**, **Navy**, **Kerria** and **E-paper** (monochrome, disables animations and caret blink, renders labels/images in greyscale).

- **Custom themes:** Click **Make a theme** or the copy button under any built-in theme except **E-paper**. Ruqoku computes lightness automatically to guarantee readable contrast. Name takes up to 8 characters (defaults to the nearest traditional Japanese colour). After deleting a custom theme, **Restore** recovers it until you close Settings or add/edit another theme.
- **Share codes:** Format is `name/hue/strength/tint` (append `/濃` for a bold band), e.g. `菖蒲/325/60/35`. **Add from text** accepts full-width `／` and digits too.

## Project editor backdrop (Settings > Editor)

Shown while a project is open; saved in `project.toml` and applied across both writing modes and all panes (independent of Focus mode presets and exports; unchanged between light and dark mode).

Choose **None**, **Colour**, or **Image** (PNG, JPEG, WebP, GIF, BMP or SVG up to 50 MB / 100 MP, copied into the project). Adjust **Paper opacity** (default 90%), fit (**Cover** with position, **Contain**, **Tile**), **Darken** and **Blur** (0–100 px). If a saved backdrop image goes missing, the editor falls back to opaque paper.

## Fonts (Settings > Editor)

Font, size (`10–48 px`), line spacing (`1.5–3.0`), letter spacing (`0–0.20`) and line length (`10–80 chars`) are stored separately for **Vertical** and **Horizontal** writing.

### Bundled fonts (SIL OFL 1.1)

Portable across every Ruqoku installation:

| Font | Style | Weights |
|---|---|---|
| **Noto Serif JP** | Mincho (default for vertical & horizontal) | Regular, Bold |
| **Noto Sans JP** | Gothic | Regular, Bold |
| **Shippori Mincho**, **Zen Old Mincho**, **BIZ UDMincho** | Mincho | Regular |
| **BIZ UDGothic**, **Zen Maru Gothic** | Gothic / Rounded Gothic | Regular |
| **Klee One** | Handwritten (treated as Mincho; used for synopses/memos/head notes) | Regular |

On Linux, **Noto Color Emoji** is also bundled for UI emoji fallback. Missing glyphs fall back to **Noto Serif JP** (for Mincho) or **Noto Sans JP** (for Gothic).

### System and imported fonts

- **System fonts:** Scanned on startup only if a system font is currently configured, and every time Settings opens. By default shows only families covering hiragana, katakana and JIS level-1 kanji; tick **Show all families** for all installed fonts.
- **Imported fonts (`Add font…`):** Accepts `.ttf`, `.otf`, `.ttc`, `.otc` and copies selected faces into `<config>/fonts/`, tracked by `imported.toml`. Removing an imported font resets affected editor/focus settings to default. If `imported.toml` cannot be read, imported fonts are skipped rather than restoring removed faces; fix/restore the file and restart.
- **Font checks:** Ruqoku warns (without blocking) if a system or imported font lacks JIS level-1 kanji, vertical forms, vertical metrics, or is a variable font.
- **Portability:** Font choices live in per-computer settings. If a configured system or imported font is absent on another computer, Ruqoku falls back to **Noto Serif JP** while keeping the saved font name.

### Interface fonts

Choose **BIZ UDゴシック** (default; pairs with Noto Sans JP for proportional Latin/digits) or **Noto Sans JP** in **Settings > Appearance > Interface font**. Fixed UI faces: **Noto Serif JP** (titles), **Zen Old Mincho** (cover/book text), **Noto Sans JP Bold** (large figures) and **Klee One** (synopses, memos and head notes).

## Discord Rich Presence (Settings > General)

Requires the Discord desktop app running and signed in (the browser version does not work). The preview works offline. Displays manuscript count (and a progress bar when a manuscript target is set; hover the logo for %) for whichever open project window is active. See [Privacy](../privacy/) for what is shared.
