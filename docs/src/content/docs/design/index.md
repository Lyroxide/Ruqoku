---
title: "Design specification"
description: The design of Ruqoku 0.1, with the requirement IDs the code refers to.
sidebar:
  label: Overview
---

| | |
|---|---|
| **Status** | Draft 0.3 — design done, implementation WIP. Revised after an independent review and the project owner's answers of 2026-11-12 |
| **Date** | 2026-11-12 |
| **Scope** | Version 0.1 of the desktop application, delivered through milestones M0–M5 |
| **Source** | `IDEA.md` plus the decisions recorded in §1.6 |

Ruqoku is a desktop text editor for writing Japanese stories. It combines a plain, fast editor that understands Japanese typesetting (vertical and horizontal writing, ruby, emphasis dots, line-breaking rules) with tools for structuring and planning a long manuscript.

## Contents

- [0. How to read this document](#0-how-to-read-this-document)
- [1. Product overview](/design/01-product-overview/)
- [2. Terminology](/design/02-terminology/)
- [3. Core concepts](/design/03-core-concepts/)
- [4. Application shell](/design/04-application-shell/)
- [5. The editor](/design/05-editor/)
- [6. Structure and planning views](/design/06-structure-and-planning-views/)
- [7. Metadata](/design/07-metadata/)
- [8. Collections and search](/design/08-collections-and-search/)
- [9. Snapshots and compare](/design/09-snapshots-and-compare/)
- [10. Targets, statistics and writing history](/design/10-targets-statistics-and-writing-history/)
- [11. Focus mode](/design/11-focus-mode/)
- [12. Research](/design/12-research/)
- [13. Export and copy for posting](/design/13-export-and-copy-for-posting/)
- [14. Auto-save and data safety](/design/14-auto-save-and-data-safety/)
- [15. Settings](/design/15-settings/)
- [16. Keyboard shortcuts](/design/16-keyboard-shortcuts/)
- [17. Internationalization](/design/17-internationalization/)
- [18. Fonts](/design/18-fonts/)
- [19. Project storage format](/design/19-project-storage-format/)
- [20. Technical architecture](/design/20-technical-architecture/)
- [21. Accessibility](/design/21-accessibility/)
- [22. Security and privacy](/design/22-security-and-privacy/)
- [23. Risks and mitigations](/design/23-risks-and-mitigations/)
- [24. Roadmap](/design/24-roadmap/)
- [25. Out of scope and future work](/design/25-out-of-scope-and-future-work/)
- [26. Open questions](/design/26-open-questions/)
- [Appendix A — Line-breaking character classes](/design/appendix-a-line-breaking-character-classes/)
- [Appendix B — Bracket pairs](/design/appendix-b-bracket-pairs/)
- [Appendix C — Posting-site notation](/design/appendix-c-posting-site-notation/)
- [Appendix D — Counting rules](/design/appendix-d-counting-rules/)

## 0. How to read this document

**Requirement IDs.** Testable requirements carry an ID made of an area prefix and a number, for example `TA-3`. IDs are stable; a removed requirement is struck through and its number is not reused.

| Prefix | Area | Prefix | Area |
|---|---|---|---|
| `SH` | Application shell | `SN` | Snapshots |
| `TR` | Tree sidebar | `TG` | Targets, statistics, history |
| `PN` | Panes | `FM` | Focus mode |
| `ED` | Editor basics | `RS` | Research |
| `TY` | Typesetting | `EX` | Export |
| `IM` | Input and IME | `AS` | Auto-save and safety |
| `TA` | Typing assists | `FN` | Fonts |
| `RB` | Ruby and emphasis | `PF` | Project format |
| `CV` | Continuous view | `IN` | Internationalization |
| `CD` | Cards view | `AR` | Architecture |
| `OL` | Outline view | `AC` | Accessibility |
| `MD` | Metadata | `SP` | Security and privacy |
| `CL` | Collections | `SR` | Search |

**Milestones.** Each section states the milestone that delivers it (`M0`–`M5`, defined in §24). A requirement tagged `[Later]` is designed here so that the architecture leaves room for it, but it is not part of version 0.1.

**Key notation.** `Mod` means `Ctrl` on Windows and Linux and `Cmd` (⌘) on macOS. `Alt` means `Option` (⌥) on macOS.

**Normative words.** "Must" marks behaviour that a release cannot ship without. "Should" marks the intended behaviour, which may be deferred if a milestone runs out of time. "May" marks an option.

**Facts that need re-checking.** Statements about third-party behaviour (posting-site limits, framework APIs) were checked on the date above. Items that could not be confirmed from a primary source are marked *(verify)*.
