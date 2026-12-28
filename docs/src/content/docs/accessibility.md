---
title: Accessibility
description: Keyboard navigation quirks, screen reader behaviour and limits, reduced motion, contrast, scaling and notices.
---

## Keyboard navigation

Every command is reachable from the command palette (**Ctrl+Shift+P**, matching both English and Japanese names) and customizable in **Settings > Keyboard** (see [Keyboard shortcuts](../shortcuts/)).

- **Tab** / **Shift+Tab** cycle controls (and stay trapped inside open dialogs). Inside the editor, **Tab** inserts text instead of moving focus (**Settings > Writing > Tab inserts**).
- **Head notes** in the margin are outside the **Tab** order; use the inspector's **Comments** tab (**Document > Comments**) for keyboard access to the same notes.
- **Windows / Linux menu:** Focus the seal at the left end of the toolbar, press **Enter** or **Space**, navigate with arrow keys, and close with **Esc** or **Tab**.
- **Tree from editor:** Run **Reveal in Tree** from the command palette, then use **Shift+F10** for the row context menu.

## Screen readers

Works with Orca (Linux), VoiceOver (macOS), and NVDA / Narrator (Windows).

- Controls, icon buttons, notices and band position (slider **Place in the manuscript**) are labelled. Error notices interrupt speech; save failures, external edits and return-to-saved announce immediately. Routine auto-saves are silent (press **Ctrl+S** to hear confirmation).
- The editor exposes a multiline text field named after the document (or covering all documents in Continuous view), tracking caret, selection, grapheme characters, Japanese word boundaries and read-only state.

**Editor limitations for screen readers:**

- Ruby readings and emphasis dots are not exposed (base text only).
- Document titles between scenes in Continuous view are not exposed.
- Each paragraph is exposed as one line; vertical column order is not exposed.
- Mouse-review hit testing is not supported.
- For texts over ~350,000 Japanese characters (1 MiB UTF-8), only a ~350,000-character window around the caret is exposed.

## Motion, caret blink and contrast

- **Reduced motion:** Follows Windows **Animation effects** (off), macOS **Reduce motion**, and Linux desktop portal **Reduce motion** (read at startup — restart after changing). Disables fades, transitions and caret blinking. The **E-paper** theme does the same regardless of OS settings.
- **Caret:** Turn off **Settings > Editor > Caret blink** to keep all text carets solid, adjust **Caret width** (1–4 px), or enable **Highlight the current line**.
- **Contrast:** Every built-in and custom theme enforces ≥ 9:1 contrast for body text and ≥ 4.5:1 for UI text, band text, links and focus rings. Enable **Pure black background in dark** or **E-paper** for maximum contrast. Set **Paper opacity** to 100% (or **Backdrop: None**) if a project backdrop reduces readability.
- **Non-colour cues:** Compare view underlines additions and strikes through removals; warnings use wavy underlines plus a band count; the band uses filled vs hollow bars for narration vs dialogue, arcs for linked foreshadowing and rings for open foreshadowing; the open spine tab has an edge mark; labels include text names.

## Text scaling and notices

- **Scaling:** Interface size follows OS display scaling. Editor text size is set per writing direction (**10–48 px**) plus per-pane zoom (**50–300%**). Bundled fonts include **BIZ UDMincho** and **BIZ UDGothic**.
- **Notices:** Up to **4** display above the band. Non-error notices auto-dismiss after **5 seconds** (held open while the pointer moves over them or a button has keyboard focus; typing or opening Settings/Guide restarts the timer). Errors persist until **Dismiss**. Run **Dismiss notices** from the command palette to clear all at once.
