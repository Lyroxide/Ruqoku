---
title: "17. Internationalization"
---

*Requirements prefixed `IN`. Milestone M1.*

- **IN-1** The interface is fully available in **English** and **Japanese**. No user-visible string is hard-coded; all go through the translation catalogue, including error messages, default item names and template content.
- **IN-2** The initial language is Japanese when the operating system's preferred language is Japanese, otherwise English. The language can be changed in Settings and takes effect immediately without restarting.
- **IN-3** Japanese interface text follows Japanese conventions: full-width punctuation, no space before units, terms from §2. English text uses sentence case.
- **IN-4** Dates, times and numbers are formatted for the interface language (for example `2026年11月11日` and `November 11, 2026`; `48,220字` and `48,220 chars`).
- **IN-5** Layouts tolerate the length difference between the languages: no truncated labels at the minimum window size in either language.
- **IN-6** Translation files are YAML, one key per string with both languages side by side, checked by a test that fails when a key lacks either language.
- **IN-7** Default names stored in a project (labels, statuses, template folders) are written in the interface language at the moment of creation and are ordinary user data afterwards; switching language does not rename them.
- **IN-8** The catalogue structure allows further languages to be added without code changes. Right-to-left interface languages are not planned.
