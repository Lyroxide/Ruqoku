---
title: "24. Roadmap"
---

Each milestone ends with an application that can be used for real writing, apart from M0.

## M0 — Feasibility

Throwaway prototypes are acceptable. The goal is evidence, not product code.

| Spike | Question | Passes when |
|---|---|---|
| S1 Vertical line and font identity | Can a paragraph be shaped top-to-bottom with vertical alternates and painted through the framework, with the framework provably using the same font file? | A fixed test page (mixed kanji, kana, brackets, `、。ー…`, all four orientation classes of TY-19) in Noto Serif JP matches the reference rendering in glyph choice and placement. The reference is the same page and font file rendered by a Chromium-based browser with CSS vertical writing, kept in the repository as an image. The private-name registration and verification of AR-10 work on all three platforms, including with a different version of the same family installed on the system. A system font taken from a collection file, and one that is a variable font, load and render correctly (FN-14) |
| S2 Sideways and horizontal-in-vertical | Which AR-12 strategy? | Rotated Latin is clean at 14–24 px on 1× and 2× displays, and 1,000 cached rotated glyphs paint in under 1 ms. Caret stops inside a ligature and inside a horizontal-in-vertical cell work (ED-51, ED-52) |
| S3 IME | Does composition work in a custom element, in both modes, and what does each backend report? | The §5.7 matrix passes on all three platforms with the candidate window correctly placed. A table records, per backend, whether the active clause range reaches the application; where it does not, a framework patch is written and measured (IM-2, IM-3) |
| S4 Scale | Do the budgets hold? | A virtualised view over 1,000,000 characters scrolls and types within §20.11, and so does a single 20,000-character paragraph (AR-39). The benchmark texts are fixed files in the repository |
| S5 Shell | Do the components fit? | A 2 × 2 pane layout, a tree with drag and drop, and a live English/Japanese switch work |
| S6 Dependencies | Are the libraries sound and licence-compatible? | Versions pinned; licence check clean |

**Exit:** all six pass. A spike that does not pass may be closed by a fallback only if the requirements it affects are amended in this document at the same time, with the project owner's agreement — choosing AR-12 strategy D, for example, means rewriting TY-19 to say that Latin text is set upright, not leaving TY-19 in place unmet. M0 includes the time to write and carry small framework patches (IM-2, AR-12 strategy B); needing one is an expected outcome, not a failure. If S1 or S3 cannot be made to pass even with patches, the project owner is consulted before any further work.

## M1 — Write

Project create and open; storage format v1; the single-writer lock (AS-14); basic tree; one pane; the editor in both writing modes with typesetting (§5.4), IME, typing assists, ruby and emphasis, clipboard and undo; auto-save with atomic and durable writes (AS-4, AS-17); bundled fonts and editor appearance settings; English and Japanese interface; character count in the status bar; copy for posting and single-document export.

**Exit:** a 100,000-character story can be written from an empty project in either mode on all three platforms; notation round-trip and assist tests pass; the IME matrix passes; no data loss under failure-injection tests.

## M2 — Structure

Tree drag and drop, multi-selection and context menus; panes (up to four); Continuous view; inspector with synopsis, notes and basic metadata; label, status, keywords; snapshots — taking, automatic snapshots, listing and restoring (SN-1 to SN-5) — and the operation journal (AS-15, AS-16), both delivered before the features that rely on them; find and replace; project search; split and merge; import; full export dialog; command palette, quick open, menus, shortcut editor; font import and system fonts; external-change handling and crash recovery; display aids.

**Exit:** a manuscript of 200 documents can be restructured, searched and revised in split panes without touching the file system by hand.

## M3 — Plan and track

Cards (Grid); Outline; targets; statistics; sessions and writing history; focus mode.

**Exit:** a writer can plan a book on cards, track daily progress against a deadline, and write in focus mode.

## M4 — Revise and research

Snapshot compare; collections; custom fields; Cards Lanes and Freeform; images; web pages.

**Exit:** every feature of §1.4 "Goals" is present.

## M5 — Release

Packaging for the three platforms; performance work to meet every budget; accessibility audit; a sample project and first-run guidance; user documentation in both languages; licence notices; version 0.1.
