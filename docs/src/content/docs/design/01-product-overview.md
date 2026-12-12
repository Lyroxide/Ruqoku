---
title: "1. Product overview"
---

## 1.1 Vision

A writer opens Ruqoku and sees their story: the text they are working on, set the way Japanese prose is meant to be read, and beside it the shape of the whole manuscript. Small habits of Japanese manuscript writing — the opening full-width space, paired brackets, ruby — happen without thought. Rearranging chapters is a drag and drop. Nothing has to be saved by hand, and the manuscript on disk is ordinary text that will outlive the application.

## 1.2 Target users

| User | Needs |
|---|---|
| **Web-novel author** posting serially to sites such as 小説家になろう and カクヨム | Fast episode writing, ruby and emphasis dots in site notation, character counts per episode, one-step copy for posting |
| **Long-form novelist** preparing a book-length manuscript | Vertical writing, structure and outline tools, revision snapshots, progress targets |
| **Planner** who outlines before drafting | Cards, outline table, synopses, labels and status |
| **Discovery writer** who drafts first and restructures later | Write in any order, split and merge sections, reorder freely |

The interface is offered in English and Japanese. The manuscript language is Japanese; the editor must also handle embedded Latin text, digits and emoji correctly.

## 1.3 Design principles

1. **The text comes first.** The editor is the product. Every other tool supports it and stays out of the way until asked for.
2. **Japanese typesetting is native, not bolted on.** Vertical writing, ruby, emphasis dots and line-breaking rules are first-class behaviours of the editor.
3. **Plain files, no lock-in.** A project is a folder of UTF-8 text files in a notation that posting sites already accept. It can be read, searched, versioned and repaired without Ruqoku.
4. **Never lose words.** Saving is automatic and atomic. Destructive operations take a snapshot first or go through a trash.
5. **Opinionated defaults, everything switchable.** Typing assists follow common manuscript conventions out of the box. Each one has a setting.
6. **Clean and quiet.** A modern, low-chrome interface with generous whitespace, one accent colour and no decorative clutter.
7. **Offline and private.** No account, no telemetry. The network is touched only when the user explicitly asks (capturing a web page).

## 1.4 Goals and non-goals for version 0.1

**Goals**

- A dependable editor with vertical (縦書き) and horizontal (横書き) modes, ruby, emphasis dots and Japanese IME support on all three desktop platforms.
- Manuscripts made of sections of any size, organised in a tree and reorderable by drag and drop.
- Three ways to see structure: stitched continuous text, cards, and an outline table.
- Up to four panes side by side for writing next to reference material.
- Metadata (label, status, keywords, custom fields), collections, project-wide search.
- Snapshots with compare, automatic saving.
- Character-count targets for the manuscript, a document and a writing session, with a daily history.
- A distraction-free focus mode.
- Research items: text notes, images and saved web pages.
- Plain-text export and "copy for posting" in posting-site notation.

**Non-goals for version 0.1**

- Export formats other than plain text (EPUB, PDF, DOCX and print layout come later).
- Accounts, cloud sync and built-in backup.
- Grammar checking, spell checking and proofreading.
- Rich text (bold, italic, colours, font changes inside a document). Japanese manuscripts for posting are plain text; ruby and emphasis dots are the only inline constructs.
- PDF and audio research items.
- Mobile and browser builds.
- Collaboration and real-time co-editing.
- Plugin or scripting interfaces.

## 1.5 Platforms

| Platform | Baseline | Notes |
|---|---|---|
| **Linux** | Wayland or X11 session with a working Vulkan driver | Primary development environment is Arch Linux. Wayland is the first-class target. |
| **macOS** | The minimum supported by the pinned GPUI Kit release (macOS 15 at the time of writing) | Apple silicon and Intel. |
| **Windows** | Windows 10 or later, x86-64 | ARM64 `[Later]`. |

Mobile targets are disabled. No WebAssembly build is produced.

## 1.6 Decisions already made

| # | Decision | Choice | Origin |
|---|---|---|---|
| D1 | UI framework | **GPUI with GPUI Kit** (native Rust) | Project owner, 2026-11-11 |
| D2 | Project storage | **Folder of plain-text files** | Project owner, 2026-11-11 |
| D3 | Research in v1 | Text notes, **images**, **web pages**. PDF and audio later | Project owner, 2026-11-11 |
| D4 | Licence | **Open source, copyleft: GPL-3.0-or-later** (§20.13) | Project owner, 2026-11-11 and 2026-11-12 |
| D5 | Interface languages | English and Japanese | `IDEA.md` |
| D6 | Export in v1 | Plain text, pasteable into 小説家になろう and カクヨム | `IDEA.md` |
| D7 | Vertical text | A **custom text engine** inside Ruqoku. GPUI and GPUI Kit lay out text horizontally only | Consequence of D1 |
| D8 | Document model | Structured spans in memory; posting-site notation on disk (§5.1, §5.2) | Design |
| D9 | Web pages | Stored as **offline snapshots** rendered natively, not a live embedded browser (§12.3) | Design; an embedded web view would force the whole application onto X11 on Linux |
| D10 | Panes | One document per pane with back/forward history; no tab strips in v1 | Design |
| D11 | Fonts in the manuscript editor | Bundled, user-imported and system-installed fonts. In every case the text engine works from the font file itself (§18) | Project owner, 2026-11-12 (system fonts); design (the engine needs the font bytes) |
| D12 | Emphasis marks | Each emphasis span has its own mark; marks are converted to what a site accepts only at export or copy (TY-27, EX-15) | Project owner, 2026-11-12 |
| D13 | Posting profile | No default. A project lists the sites it is posted to — both, one or none — and the profile is chosen at each copy or export (EX-16) | Project owner, 2026-11-12 |
| D14 | Ruby longer than its base | **Overhangs neighbouring kana, brackets, commas and full stops** by up to one ruby character, as in JLREQ, instead of spreading the base; never kanji, another ruby or a line edge (TY-15) | Project owner, 2026-12-11 |
| D15 | Horizontal line spacing | **2.0** by default, where vertical writing keeps 1.8, so ruby over a horizontal line keeps clear of the line above (TY-3) | Project owner, 2026-12-11 |
| D16 | Size of sesame emphasis marks | **40%** of the base size, where other marks and ruby take 50%, so a sesame mark reads as emphasis and not as a stroke beside the text (TY-17) | Project owner, 2026-12-11 |
| D17 | Default text size and ruby size | **20 px** vertical, **18 px** horizontal; ruby and marks at 50% of the base, raised toward **10 px** over smaller text but never past 60% of it, so readings stay legible on screen (§5.13, TY-30) | Project owner, 2026-12-11 |
| D18 | Default accent | **Vermilion (朱)**, which sits with the warm neutrals, in place of blue (§4.11) | Project owner, 2026-12-11 |
| D19 | Inspector notes | The notes **fill the rest of the Synopsis tab** below the synopsis, which stays as tall as its text (§4.6) | Project owner, 2026-12-11 |
| D20 | Text zoom in the status bar | Shown **only while it is not 100%** (§4.7) | Project owner, 2026-12-11 |
