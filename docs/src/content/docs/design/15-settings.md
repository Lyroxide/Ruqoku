---
title: "15. Settings"
---

*Milestone: M1 for the settings needed by M1 features; each later feature adds its own.*

Settings open with `Mod+,` as a page with a searchable list of categories. Changes apply immediately; there is no "Apply" button. Every setting has a "Reset to default" action.

While `settings.toml` cannot be read, the defaults apply and the page shows why. Changes apply until the application quits but are not saved, so the file is never overwritten.

**Scopes**

| Scope | Stored in | Examples |
|---|---|---|
| **Application** | The user's configuration folder (§19.9) | Language, theme, fonts, typing assists, shortcuts, focus-mode presets |
| **Project** | `project.ruqoku` in the project folder | Labels, statuses, custom fields, targets, counting, export profile, default writing mode |
| **Workspace** | `.ruqoku/` in the project folder (machine-local) | Pane layout, sidebar widths, outline columns, caret positions |

A project may override the application's typing-assist settings ("Use application defaults" is on by default).

**Catalogue**

| Category | Setting | Default |
|---|---|---|
| **General** | Interface language | System language if Japanese, otherwise English |
| | Reopen last project on launch | On |
| | Accent colour | Blue |
| | Theme | Follow system |
| **Editor** | Vertical: font, size, line spacing, letter spacing, line length | §5.13 |
| | Horizontal: font, size, line spacing, letter spacing, line length | §5.13 |
| | Editor palette (light theme, dark theme) | Paper, Dark |
| | Caret blink; caret width | On; 2 px |
| | Highlight current line | Off |
| | Show document title above text | On |
| | Typewriter scrolling | Off |
| | Invisible characters; show full-width spaces only | Off; Off |
| **Typesetting** | Line-breaking strictness | Strict |
| | Hanging punctuation | On |
| | Horizontal-in-vertical | 2 digits |
| | Standard emphasis mark (vertical, horizontal) — ten choices, TY-18, TY-26 | Filled sesame, Filled dot |
| **Typing assists** | Bracket pairing (auto-close, type-over, pair delete; TA-1 to TA-4) | On |
| | Bracket pairs | `「」『』（）【】` |
| | Wrap selection with brackets (TA-5) | On |
| | Convert typed notation to ruby and emphasis (TA-20) | On |
| | Indent new paragraphs with a full-width space | On under Manuscript, off elsewhere |
| | Indent-suppressing characters | Opening brackets of enabled pairs |
| | Apply indentation to pasted paragraphs | Off |
| | Warn about `。` before a closing bracket | On |
| | Closing brackets watched by that warning | `」』` |
| | `Tab` inserts | Full-width space |
| **Structure views** | Continuous view: show titles; boundary style | On; Line |
| | Tree click scrolls within Continuous view | On |
| | Tree: label display (icon, row tint); trailing badge | Icon; None |
| | Cards: label display (stripe, tint); grid direction | Stripe; Left to right |
| **Snapshots** | Automatic snapshot at first edit of the day | Off |
| | Automatic snapshots kept per document | 20 |
| **Targets** | Notify when a target is reached | On |
| | Day starts at | 04:00 |
| | Restart session when the day changes | Off |
| | Reading speed for estimates | 500 characters per minute |
| **Focus mode** | Presets; default preset | Paper |
| **Fonts** | Imported fonts (list, add, remove) | — |
| **Keyboard** | Shortcut editor (§16.3) | — |
| **Project** | Title, author | — |
| | Default writing mode | Chosen at creation |
| | Primary count | Excluding whitespace |
| | Posting sites (EX-16) | None |
| | Keep explicit marks when posting (EX-15) | Off |
| | Stitch separator | One blank line |
| | Narou emphasis character (EX-13) | `・` |
| | Labels, statuses, keywords, custom fields | §7 |
| | Targets | §10.2 |
