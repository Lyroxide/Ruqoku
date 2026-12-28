---
title: Targets and statistics
description: Character counting rules, document and manuscript targets, deadlines, sessions, statistics and writing history.
---

## Character counting rules

Every visible character (grapheme cluster, including combining marks and emoji) counts as 1.

- Line breaks, ruby readings/notation and emphasis marks never count (`｜鷺坂《さぎさか》` = 2; `《《余白》》` = 2).
- Spaces, full-width spaces and tabs are excluded by default; enable **Settings > Project > Include spaces in character count** to include them (including paragraph indents). This setting also applies retroactively to writing history.
- **Manuscript count** sums only documents and text-bearing folders under **原稿** with **Include in export** enabled.
- [Proofread](../proofreading/) always counts letters and digits only, excluding punctuation and spaces regardless of this setting.

## Document and episode targets

- **Single document:** Click the document count on the bottom band, or edit **Target** and **Upper limit** in the inspector's **Details** tab (half- or full-width digits and commas accepted; `0` or blank clears; an upper limit below the target is ignored). Percentages stay `< 100%` until met and `> 0%` once at least one character is written; exceeding the upper limit shows **over** / **Over limit**.
- **New episodes (`Project > Targets > New manuscript documents`):** Sets the default template, target and optional upper limit for new documents under **原稿** (same defaults as **Details** on the **原稿** folder). **None** suppresses a template's target; **Inherit** falls back to ancestor folders, then the template. Never alters existing documents.

## Manuscript target, deadline and sessions

Configure in **Project > Targets**:

- **Manuscript target, Deadline (`YYYY-MM-DD`) and Writing days:** Spreads remaining characters across the chosen weekdays (today included). The daily quota is computed from the manuscript count at the start of the writing day and stays steady through that day.
- **Session target:** **None**, **Fixed** (default 1,000), or **Daily** (uses the deadline's daily quota).
- **Session count:** Net characters added minus deleted in **原稿** since opening the project (changes outside **原稿** are tracked separately). Typing, IME, paste, cut, assists and single replacements count; **Replace all** and quick fixes do not; undo subtracts. Active time excludes pauses longer than 2 minutes.
- **Writing day boundary:** Starts at **04:00** by default (**Settings > Targets > Writing day starts at**, `00:00`–`23:00`) so late-night writing counts toward the prior evening. Enable **Restart session when the writing day changes** to auto-reset at that hour, or reset manually via **Project > Reset session** (ended sessions remain in history). Target-reached notices can be disabled in **Settings > Targets**.

## Statistics and writing history

- **Statistics (`Project > Statistics` or click session/manuscript count on band):** Shows Document (or Continuous view), Selection and Manuscript counts, non-empty paragraphs, **400-character pages** (20 × 20 manuscript paper estimate where each paragraph starts a new line and blank paragraphs take one line — use [PDF export](../import-export/) for exact page counts) and reading time (**100–5,000** chars/min, default **500**, rounded up).
- **Writing history (`Project > Writing history`):** Stored per month in `.ruqoku/data/history/`. Tracks **Current / Longest streak** (days with ≥1 character added; non-writing days and today-before-writing do not break streaks), **Manuscript net** bar chart (30 days / 26 weeks / 12 months), 53-week Monday-top calendar, year paging (**Page Up** / **Page Down**), and **Export CSV…**.

**Targets**, **Statistics**, **Writing history** and **Reset session** have no default shortcuts; assign keys in [Keyboard shortcuts](../shortcuts/).
