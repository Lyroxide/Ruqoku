---
title: "11. Focus mode"
---

*Requirements prefixed `FM`. Milestone M3.*

Focus mode shows only the text.

- **FM-1** `Mod+Shift+Enter` (also `F11` on Windows and Linux) enters focus mode for the active pane's document or continuous subject: the window goes full screen, all chrome disappears, and the text column is centred on a plain backdrop. `Esc` or the same shortcut leaves it and restores the previous window state, with the caret unchanged.
- **FM-2** Focus mode uses the pane's writing mode and can be toggled between vertical and horizontal without leaving.
- **FM-3** Moving the pointer to the screen's bottom edge reveals a slim bar with: document title, character count and targets, writing-mode toggle, an appearance menu that holds the text zoom and the presets, and exit button. It fades after two seconds without pointer movement. The pointer itself hides while typing.
- **FM-4** Appearance is configured separately from the normal editor and saved as named **presets**:

| Property | Options |
|---|---|
| Text colour, paper colour | Any colour |
| Backdrop | A colour, or an image (fit: cover, contain, tile) with adjustable dimming and blur |
| Paper | Width (line length in characters), opacity (0–100%), margins |
| Font, size, line spacing | As §5.13, or "same as editor". On a screen taller than 1000 px (and wider than 1600 px) the size grows with it, to at most 1.6 times, so a large display holds a page rather than a narrow column |
| Typewriter scrolling | On by default |
| Dimming | None, or dim everything except the current paragraph, sentence or line |

- **FM-5** Built-in presets: **紙 / Paper** (dark ink on cream), **夜 / Night** (soft white on near-black), **端末 / Terminal** (green on black), **霞 / Mist** (text on a blurred image backdrop). Users can duplicate, edit and delete presets.
- **FM-6** All editing features work in focus mode: typing assists, ruby and emphasis, find, undo, snapshots, split. The command palette and quick open work and appear as overlays.
- **FM-7** Backdrop images are copied into the application's configuration folder, not into projects.
