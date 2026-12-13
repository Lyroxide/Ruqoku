---
title: "16. Keyboard shortcuts"
---

*Milestone: M1 for the default keymap. M2 for the shortcut editor.*

## 16.1 Principles

- Every command can be run from the keyboard and appears in the command palette.
- Every shortcut is configurable. Defaults follow each platform's conventions.
- Shortcuts are scoped to a context (global, tree, editor, cards, outline, compare view). The same keys may do different things in different contexts.

## 16.2 Default keymap

| Command | Context | Windows / Linux | macOS |
|---|---|---|---|
| New document | Global | `Ctrl+N` | `Cmd+N` |
| New folder | Global | `Ctrl+Shift+N` | `Cmd+Shift+N` |
| Open project | Global | `Ctrl+O` | `Cmd+O` |
| Save now | Global | `Ctrl+S` | `Cmd+S` |
| Settings | Global | `Ctrl+,` | `Cmd+,` |
| Command palette | Global | `Ctrl+Shift+P` | `Cmd+Shift+P` |
| Quick open | Global | `Ctrl+P` | `Cmd+P` |
| Find in project | Global | `Ctrl+Shift+F` | `Cmd+Shift+F` |
| Toggle tree | Global | `Ctrl+Shift+L` | `Cmd+Shift+L` |
| Toggle inspector | Global | `Ctrl+Shift+I` | `Cmd+Shift+I` |
| Focus mode | Global | `Ctrl+Shift+Enter`, `F11` | `Cmd+Shift+Enter` |
| View: Editor / Continuous | Pane | `Ctrl+1` | `Cmd+1` |
| View: Cards | Pane | `Ctrl+2` | `Cmd+2` |
| View: Outline | Pane | `Ctrl+3` | `Cmd+3` |
| Toggle vertical / horizontal | Pane | `Ctrl+Shift+T` | `Cmd+Shift+T` |
| Split pane right | Pane | `Ctrl+\` | `Cmd+\` |
| Split pane down | Pane | `Ctrl+Shift+\` | `Cmd+Shift+\` |
| Close pane | Pane | `Ctrl+W` | `Cmd+W` |
| Focus pane in direction | Global | `Ctrl+Alt+Arrow` | `Cmd+Option+Arrow` |
| Swap pane in direction | Global | `Ctrl+Alt+Shift+Arrow` | `Cmd+Option+Shift+Arrow` |
| Back / forward in pane | Pane | `Alt+Left` / `Alt+Right` | `Cmd+[` / `Cmd+]` |
| Previous / next document | Pane | `Alt+PageUp` / `Alt+PageDown` | `Option+PageUp` / `Option+PageDown` |
| Undo / redo | Editor, tree | `Ctrl+Z` / `Ctrl+Shift+Z`, `Ctrl+Y` | `Cmd+Z` / `Cmd+Shift+Z` |
| Cut / copy / paste | Editor | `Ctrl+X` / `Ctrl+C` / `Ctrl+V` | `Cmd+X` / `Cmd+C` / `Cmd+V` |
| Paste without assists | Editor | `Ctrl+Shift+V` | `Cmd+Shift+V` |
| Select all | Editor | `Ctrl+A` | `Cmd+A` |
| **Ruby** | Editor | `Ctrl+R` | `Cmd+R` |
| **Emphasis dots** | Editor | `Ctrl+Shift+R`, `Ctrl+B` | `Cmd+Shift+R`, `Cmd+B` |
| Quick fix for warning at caret | Editor | `Ctrl+.` | `Cmd+.` |
| Find | Editor | `Ctrl+F` | `Cmd+F` |
| Replace | Editor | `Ctrl+H` | `Cmd+Option+F` |
| Find next / previous | Editor | `F3` / `Shift+F3` | `Cmd+G` / `Cmd+Shift+G` |
| Text zoom in / out / reset | Editor | `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | `Cmd+=` / `Cmd+-` / `Cmd+0` |
| Take snapshot | Editor, tree | `Ctrl+Shift+S` | `Cmd+Shift+S` |
| Split at caret | Editor | `Ctrl+K` | `Cmd+K` |
| Split with selection as title | Editor | `Ctrl+Shift+K` | `Cmd+Shift+K` |
| Merge with next | Editor, tree | `Ctrl+Shift+M` | `Cmd+Shift+M` |
| Copy for posting | Editor, tree | `Ctrl+Shift+C` | `Cmd+Shift+C` |
| Export | Global | `Ctrl+Shift+E` | `Cmd+Shift+E` |
| Rename | Tree, cards, outline | `F2` | `F2` |
| Move item up / down | Tree | `Ctrl+Up` / `Ctrl+Down` | `Cmd+Up` / `Cmd+Down` |
| Indent / outdent item | Tree | `Ctrl+Right` / `Ctrl+Left` | `Cmd+Right` / `Cmd+Left` |
| Move to trash | Tree, cards, outline | `Delete` | `Cmd+Backspace` |
| Next / previous change | Compare | `F7` / `Shift+F7` | `F7` / `Shift+F7` |

Caret movement keys are listed in §5.5.

## 16.3 Shortcut editor

- **SH-20** Settings ▸ Keyboard lists every command with its context and current shortcuts, searchable by command name (in either language) or by pressing a key combination.
- **SH-21** A shortcut is changed by selecting the command and pressing the new keys. A command may have several shortcuts. A conflict within the same context is shown before it is accepted, with the choice to reassign or cancel.

  A command is listed once for each context its keys are in, so a caret movement appears for each writing mode. A new shortcut is recorded as one key press with its modifiers, and `Esc` cancels the recording; sequences of key presses are written in `keymap.toml`. While `keymap.toml` cannot be read, the editor shows why and changes nothing, so the file is never overwritten.

- **SH-22** Each command, and the whole keymap, can be reset to defaults.
- **SH-23** User bindings are stored as overrides in `keymap.toml` (§19.9); defaults stay in the application, so new commands in later versions get their defaults automatically.
- **SH-24** Changing a shortcut updates menus, tooltips and the palette at once.
