---
title: Proofread
description: Local Japanese prose analysis for spelling variants, repetitions, sentence endings, kanji ratios and custom lists.
---

**Proofread** (**F7**, spine **Proofread**, or **View > Proofread**) analyses text locally and never modifies your draft.

## Running a scan

Choose **Document** (document at caret, even in Continuous view; results persist across Cards/Outline switches and clear when moving to another document) or **Manuscript** (export-included text in tree order, filterable **By document**), then click **Scan**. Unsaved edits are included; ruby helps disambiguate words while counts use base text only. Scans halt and name the file if any document contains a NUL byte or exceeds **64 MiB** (text + ruby).

Editing text clears results; press **F7** to rescan the same scope.

## Spelling variants and context

- **Mixed** shows groups with multiple spellings; **All groups** includes consistent spellings and uncertain uses (listed separately, excluded from variant totals).
- **Same context** surfaces pairs differing only in spelling (e.g. `その朝なぜか胸が痛んだ` vs `その朝何故か胸が痛んだ`), comparing up to 3 characters on each side (at least 5 letters/digits; never pairs narration with dialogue).
- Use **Up** / **Down** and **Enter** in lists; in passage lists, **Up** / **Down** select each occurrence in the editor, **Enter** focuses the editor and **Esc** returns.

## Narration, dialogue and kanji ratios

Filter the summary by **All**, **Narration** or **Dialogue**. Character totals count letters and digits only (excluding spaces and punctuation). Summary kanji percentage measures kanji among letters/digits; a spelling group's percentage shows the share of uses written with kanji.

Paired `「」` marks dialogue; **Quotation marks** lists unmatched brackets and inferred multi-paragraph speech (always covers both narration and dialogue). Enable **Include dialogue in 『』 and 《》** before scanning to treat whole-paragraph `『…』` / `《…》` containing sentence punctuation as dialogue (inline titles stay narration; neither closes `「`).

## Repetitions and frequency

Configure distance, minimum uses and ending-run length before scanning:

- **Nearby repeats:** Checks narration and dialogue separately per document (default within **600 characters** from start to start; single kanji require ≥3 uses; filterable by **Phrases** or **Crutch words**).
- **Sentence endings:** Flags runs of identical endings (default **3**; drill into specific suffixes such as `〜ました`).
- **Crutch words:** Counts expressions like ふと / なんとなく plus your **Tracked phrases** (tracking a word like こと preserves its spelling comparison with 事).
- **Word frequency:** Groups inflections, shows **per 10k** rate, and hides hapax legomena, particles and recognised names by default.
- **Recurring terms:** Finds multi-token compounds (marking `【暁の鐘】` ≥2 times also finds unbracketed occurrences).

## Custom lists and .ruqpack dictionaries

Enter one entry per line before scanning:

- **Ignored words:** Hides from frequency and repetition lists without removing from spelling variants. Also toggleable from passage lists; enable **Show hidden words** to restore.
- **Protected names:** Keeps compounds intact (project [names and aliases](../names/) are included automatically; width- and dakuten-insensitive, case-sensitive).
- **Spelling groups:** Separate variants with `/` (e.g. `時計 / とけい`; each spelling may appear in one group only; overrides built-in groups; whole-word match so `物 / もの` ignores `動物`).
- **Spelling packs (`Add spelling pack…`):** Load a local `.ruqpack` UTF-8 file up to **32 MiB** with **2–64** distinct tab-separated spellings per line.

Scan options and custom lists save in `.ruqoku/workspace.json`; scan results and loaded `.ruqpack` files are not persisted (re-select packs after reopening).
