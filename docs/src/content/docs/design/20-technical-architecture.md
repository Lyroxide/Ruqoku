---
title: "20. Technical architecture"
---

*Requirements prefixed `AR`.*

## 20.1 Stack

| Concern | Choice | Notes |
|---|---|---|
| Language | Rust, 2024 edition | Minimum toolchain is whatever the pinned GPUI Kit release requires (1.100 at the time of writing) |
| UI runtime | **GPUI**, through **GPUI Kit** | `gpui-kit` 0.13.0 at the time of writing; it pins a matching GPUI snapshot. The exact version is fixed in M0 and upgraded deliberately |
| Components | GPUI Kit's component library | Dock (pane splits and side docks), tree, virtual list, data table, title bar, menus and context menus, dialogs, popovers, command list, settings page, inputs, sliders, colour picker, date picker, charts, notifications, HTML text view, tooltips |
| Manuscript text layout | **Ruqoku text engine** (§20.3) | Custom, because the framework lays out horizontal text only |
| Shaping | HarfRust | OpenType shaping including vertical direction and the `vert`/`vrt2` features |
| Font parsing | Skrifa / read-fonts | Metrics, vertical metrics, coverage, outlines |
| Font rewriting | write-fonts or equivalent | Private family names, extracting a face from a collection, pinning a variable instance (AR-10) |
| System font catalogue | A font-enumeration library over each platform's catalogue | Family and style names, file path and face index for system fonts (§18.4) |
| Segmentation and properties | ICU4X | Grapheme, word and line segmentation with Japanese tailoring; Vertical_Orientation data |
| Text storage | A rope | One per document |
| Serialisation | TOML through a format-preserving editor (keeps unknown keys, PF-8); JSON for history and workspace state | |
| File watching | `notify` | |
| Difference engine | A Myers-family diff library | Paragraph alignment, then graphemes |
| Web capture | A blocking HTTP client with rustls, a readability extractor, an allow-list HTML sanitiser, `encoding_rs` with charset detection | Only used for §12.3 |
| Translations | `rust-i18n` | The version GPUI Kit's own catalogue requires |
| Logging | `tracing` with a rotating file sink | |
| Tests | Property tests, snapshot tests, benchmarks (§20.10) | |

- **AR-1** Named libraries are candidates. M0 confirms each for maintenance status and licence compatibility (§20.13) and records the pinned versions in `Cargo.lock` and a short dependency note.
- **AR-2** GPUI and GPUI Kit are pre-1.0 and change between releases. Ruqoku depends on one pinned release at a time; upgrades are separate, tested changes.

## 20.2 Repository layout

```
ruqoku/
├── Cargo.toml                 workspace
├── crates/
│   ├── ruqoku-core/           model, notation, assists, project store, counting, search, diff, export, history
│   ├── ruqoku-text/           text engine: fonts, itemising, shaping, line breaking, ruby, layout, hit testing
│   ├── ruqoku-editor/         the editor component: element, input handler, selection, painting, scrolling
│   ├── ruqoku-ui/             shell: workspace, panes, tree, cards, outline, inspector, settings, dialogs
│   └── ruqoku/                the binary: startup, command line, platform glue, packaging metadata
├── assets/                    fonts, icons, locales, project templates
├── docs/                      the documentation site (Astro Starlight); this design is in src/content/docs/design/
├── references/                inspiration images; listed in .gitignore, never committed
└── IDEA.md
```

- **AR-3** Dependencies point one way: `core` ← `text` ← `editor` ← `ui` ← `ruqoku`. `ruqoku-core` and `ruqoku-text` do not depend on GPUI, so the document model, typing assists, notation, storage and layout are tested headlessly and quickly.
- **AR-4** Typing assists are pure functions in `ruqoku-core`: given a document state, the assist state and an editor event (insertion, deletion, paragraph break, caret leaving a paragraph; §5.8), they return the edits to apply and the new assist state. The tables of examples in §5.8 are their test cases.

## 20.3 Text engine

The engine turns a paragraph (base text plus spans) into positioned glyphs, in an axis-neutral coordinate system, and answers geometry questions about it.

```
 paragraph text + spans + style
            |
   1. itemise      split into runs by font (after fallback), orientation
            |      (upright / sideways / horizontal-in-vertical) and span
   2. shape        glyph IDs, advances and offsets per run
            |
   3. measure      inline size of every cluster; ruby spans measured as units
            |
   4. break        break opportunities + line-breaking rules -> lines
            |
   5. position     glyphs, ruby, emphasis marks, decorations in (inline, block)
            |
   6. map          (inline, block) -> (x, y) for the writing mode
            v
     ParagraphLayout  -->  paint, hit testing, caret and selection geometry
```

**Coordinates.** Layout is computed with an *inline* axis (along the line) and a *block* axis (across lines). Only the last step knows the writing mode:

| | Inline axis maps to | Block axis maps to |
|---|---|---|
| Horizontal | x, increasing rightward | y, increasing downward |
| Vertical | y, increasing downward | x, decreasing leftward from the right edge |

All logic for line breaking, ruby, hit testing and selection is therefore written once.

**1. Itemise.** Each grapheme cluster is assigned (a) a font by walking the fallback chain until one covers it; (b) an orientation — in vertical mode from Vertical_Orientation, with horizontal-in-vertical runs detected by TY-21; always upright in horizontal mode; (c) its span, if any. Adjacent clusters with equal assignments form a run.

**2. Shape.** Upright runs in vertical mode are shaped top-to-bottom with vertical alternates enabled, giving vertical advances and origins from the font's vertical metrics (or synthesised: advance of one em, glyph centred, when the font has none). Sideways runs and horizontal-in-vertical runs are shaped left-to-right like horizontal text. Horizontal mode shapes everything left-to-right. Ruby text is shaped as its own run at half size in the paragraph's mode.

**3. Measure.** Every cluster gets an inline advance. A ruby span becomes one unbreakable unit whose advance is the larger of its base and its ruby, less whatever overhang its neighbours take (TY-15). A horizontal-in-vertical run becomes one unit of one em; if its natural width exceeds one em it is set at a proportionally smaller size.

**4. Break.** Break opportunities come from the line segmenter at the configured strictness. The engine fills lines greedily to the line length, then applies TY-7 to TY-12. The result is a list of lines, each a range of the paragraph.

**5. Position.** For each line the engine emits glyph positions on the line's centre (vertical) or baseline (horizontal); ruby glyphs offset to the ruby side; emphasis marks per character; and decoration geometry (composition underlines, warning marks, selection and find highlights are computed on demand from ranges).

**6. Map.** Coordinates are converted for the writing mode and the paragraph's position in the document.

**Outputs and queries**

- `ParagraphLayout`: lines, glyph runs, a cluster table mapping text offsets to inline positions, ruby boxes.
- *Offset to rectangle* (caret and IME rectangles), *point to offset* (clicks, with ruby boxes hit-testing to their span), *range to rectangles* (selection, highlights), *line navigation* (move by line keeping the goal position).

**Caching and scale**

- **AR-5** A paragraph's layout is cached and reused until its text, spans, style or line length changes. An edit re-lays out only the edited paragraph. Subsequent paragraphs shift without being re-laid out.
- **AR-6** The document view keeps, per paragraph, its block extent (number of lines) in a balanced tree that answers "which paragraph is at this scroll offset" and "what is the total extent" in logarithmic time. Paragraphs not yet laid out use an estimate (character count ÷ line length, rounded up), which is exact for pure full-width text, and are corrected when laid out; corrections above the viewport adjust the scroll offset so the visible text does not jump.
- **AR-7** Only paragraphs intersecting the viewport, plus a margin of one viewport each side, are laid out and painted. A background task pre-computes layouts further out while idle.
- **AR-8** Shaping results are cached per (font face, size, direction, feature set, text run), so ordinary typing reshapes only the run being typed in, and switching writing mode can never reuse glyphs shaped for the other direction. Caches are bounded: least-recently-used entries are evicted beyond a fixed memory budget.
- **AR-39** **Long paragraphs.** Viewport virtualisation works between paragraphs, so a single very long paragraph (pasted text with no line breaks, for instance) needs its own protection. Shaping is done in segments of bounded length cut at safe boundaries (places where no shaping interaction is possible, such as between two full-width characters), so an edit reshapes one segment. Line breaking restarts at the line containing the edit and stops as soon as a line break falls where it did before. The budgets of §20.11 include a 20,000-character single paragraph; beyond 100,000 characters in one paragraph the editor stays correct but the budgets are no longer promised, and this limit is documented.
- **AR-9** The Continuous view is the same document view fed by several buffers in sequence, with boundary decorations between them. It adds no second layout path.

## 20.4 Painting through GPUI

The editor is a custom GPUI element. In the paint phase it issues, for the visible paragraphs: background quads for selection and highlights; glyphs; ruby and emphasis glyphs; decoration lines; the caret.

- **AR-10** **Font identity.** Each font file is registered with the framework's text system at startup and also parsed by the text engine. The engine shapes with the file's glyph IDs and asks the framework to paint those IDs, which is only correct if the framework resolves to *that exact file*. The framework selects fonts by family name and style, not by a handle to the registered bytes, so a different version of the same family installed on the system (or imported earlier) could be chosen instead and the glyph IDs would then be wrong. Ruqoku therefore does not rely on names it does not control:
  - Before registration, each face is given a **private family name** unique to its file — derived from the file's content hash and face index — by rewriting the name table of the in-memory copy. No system font can share it.
  - The font registry maps (file hash, face index, variation instance) to the private name and to the framework's font ID.
  - After registration, and on every start, the registry **verifies** each face: for a fixed sample of glyph IDs it compares the advance the framework reports with the advance the engine reads from the file. A face that fails is not used in the editor and is reported.
  - A face that lives in a collection file is first extracted into a standalone font, and a variable font is pinned to one instance, before renaming and registration (FN-14).
  This is why the editor uses only fonts whose file Ruqoku can read (D11), why bundled fonts are static single-face files (FN-1), and how system fonts can be used safely: once read, a system font is just another file with a private name.
- **AR-11** **Upright glyphs** — kanji, kana, full-width forms, vertical alternates, ruby, emphasis marks, horizontal-in-vertical runs — are painted with the framework's glyph-painting call, which takes a baseline origin, a font, a glyph ID, a size and a colour. This is the great majority of all glyphs in a Japanese manuscript, and it uses the framework's own rasteriser and glyph atlas.
- **AR-12** **Sideways glyphs** — half-width Latin and digits in vertical mode — need a 90° rotation. The framework's public glyph call takes no transform at the time of writing *(verify against the pinned release in M0)*. M0 chooses among:

| Strategy | Description | Trade-off |
|---|---|---|
| **A. Pre-rotated coverage images** (planned default) | Ruqoku rasterises the rotated glyph outline itself, tints it with the text colour, caches it keyed by font, glyph, size, scale factor and colour, and paints it as an image | No framework changes. Rendering of rotated Latin differs slightly from the platform's text rendering |
| **B. Transform on the glyph call** | Contribute an optional transform to the framework's glyph painting (its sprite primitive already carries one internally) | Best quality and simplest code, but depends on upstream acceptance or carrying a patch |
| **C. Vector paths** | Paint rotated outlines as filled paths | No cache needed; lower quality at small sizes |
| **D. Upright only** (fallback) | Set Latin upright, one character per cell | Always possible; poor for long Latin words |

- **AR-13** Emoji runs are shaped by the framework's own text system and painted with its colour-glyph call (TY-24). The engine treats each emoji cluster as an upright one-em unit.
- **AR-14** Painting must not allocate per glyph in the steady state, and a frame showing 4,000 glyphs must fit the frame budget of §20.11.

## 20.5 Editor component and input

- **AR-15** The editor entity implements the framework's input-handler interface (IM-1). The framework addresses text in UTF-16 units; the editor converts between UTF-16 offsets and its own offsets within the focused document's composed text (IM-8, IM-9). Because the context is one document, conversion cost is bounded by the document, not the manuscript; a per-paragraph table of UTF-16 lengths keeps it logarithmic.
- **AR-16** Composition state is held beside the buffer, not in it: `{ replaced range in document, marked text, selected sub-range if reported }`. One function produces the composed text view used by both layout (which tags marked text for underlining) and the input handler, so the two can never disagree. Commit converts the composition into a real insertion and delivers one insertion event to the typing assists. Cancel discards the state and restores the original offsets.
- **AR-17** Key handling uses the framework's action and key-context system: every command is a named action; contexts are `Editor`, `Editor && vertical`, `Editor && composing`, `Tree`, `Cards`, `Outline`, `Compare`. Vertical mode rebinding of arrow keys (§5.5) is done by context, not by conditionals in handlers.
- **AR-18** The user keymap (§16.3) is loaded on top of the defaults by building key bindings from action names; unknown action names and unparsable keys are reported in Settings, never cause a panic, and never remove a default.
- **AR-19** Synopsis, notes, card text, titles and all dialog inputs use the component library's standard inputs (horizontal). The custom editor is used only where Japanese typesetting matters.

## 20.6 Application state

```
App (global)
├── Settings            application settings, observed by every view
├── FontRegistry        bundled + imported fonts; shared by text engine and text system
├── Keymap              defaults + user overrides
└── Project             one open project
    ├── ItemStore       all items, the tree index, metadata; emits change events
    ├── BufferStore     open document buffers (shared by panes), dirty tracking
    ├── SaveQueue       debounced atomic writes on a background thread
    ├── Watcher         external-change detection
    ├── Counts          per-item counts, totals, session and history figures
    ├── Collections     manual lists and rule evaluation
    └── Workspace       panes -> (subject, view, history), sidebars, focus
            └── views: Editor, Continuous, Cards, Outline, Image, WebSnapshot,
                       Tree, CollectionsPanel, SearchPanel, Inspector
```

- **AR-20** State lives in entities; views observe entities and re-render on change. No view owns project data. An edit made anywhere (editor, card, outline cell, inspector) goes through `ItemStore` or `BufferStore`, and every view showing that data updates.
- **AR-21** The UI thread never performs file or network I/O and never runs a search, a diff or a whole-project count. Those run on the background executor and deliver results back as updates; long ones are cancellable and superseded by newer requests.
- **AR-22** At project open, `item.toml` files are read first and the tree is shown; body texts are then loaded in the background, the visible document first. Counts appear as they are computed and are cached in `.ruqoku/cache/` keyed by file size and modification time.

## 20.7 Persistence

- **AR-23** All writes go through `SaveQueue`, which coalesces repeated writes to the same file, performs the pre-write check of AS-19 and the commit steps of AS-4 and AS-17, and runs multi-file operations under the journal of AS-16. The platform-specific commit code sits behind one small interface so that tests can inject a failure at every step.
- **AR-24** The watcher ignores changes caused by Ruqoku's own writes by remembering the size, modification time and content hash of what it last wrote.
- **AR-25** The body of a document is serialised from the buffer on the background thread from an immutable snapshot of the rope and spans, so typing is never blocked by a save.

## 20.8 Search

- **AR-26** Project search scans the in-memory texts directly. A novel is a few megabytes, so no index is kept in v1.
- **AR-27** Width and kana folding are implemented by searching a normalised shadow of each text with an offset map back to the original, so matches highlight the right characters.
- **AR-28** Regular expressions use a linear-time engine, so a pathological pattern cannot hang the application.

## 20.9 Errors and logging

- **AR-29** Recoverable errors (a file that cannot be read, a font that fails to parse, a capture that times out) are shown to the user in plain language with the affected item and an action, and are logged.
- **AR-30** A panic in a background task is caught, logged and reported as a failed operation. A panic on the UI thread triggers AS-9.
- **AR-31** Logs rotate at 5 MB and keep five files. They contain item IDs, sizes and timings, never manuscript text, titles or URLs (SP-4).

## 20.10 Testing

| Layer | Method |
|---|---|
| Notation | Property tests: any generated document writes and reads back identically (ED-7); any text reads without panicking; fuzzing of the reader |
| Typing assists | Table-driven tests from §5.8, plus property tests that an assist followed by its undo restores the previous state |
| Counting, export profiles, fractional ordering, rules | Unit tests with fixed fixtures, including Appendix C cases |
| Text engine | Golden tests: the positioned-glyph output for a corpus of paragraphs (punctuation at line edges, ruby longer and shorter than its base, each of the ten emphasis marks, mixed Latin, emoji, horizontal-in-vertical) is compared with stored results for both modes. Image comparison tests render the same corpus with bundled fonts and compare against approved images |
| Editor | Scenario tests through the input-handler interface: composition, commit, cancel, assists on commit, undo grouping, caret movement in both modes |
| Shell | Headless window tests from the component library's test support: open a project, create and move items, split panes, switch language |
| Storage | Round-trip of whole projects; injected failures at every commit step of a write (AS-17) and after every step of each multi-file operation (AS-15, AS-16); corrupt and partial projects (PF-12 to PF-17); external-change scenarios including a simulated checkout that rewrites many files (AS-11, AS-18 to AS-20); order-key allocation under repeated prepend, append, same-gap insertion and duplicate keys (PF-5, PF-19) |
| Spans | Table-driven tests for every row of "How edits affect spans" (§5.1), in both writing modes and across document boundaries in Continuous view |
| Undo | Scenario tests for per-document histories, grouped steps and Continuous-view ordering (ED-28, ED-53, ED-54, CV-7), including the same document edited in two panes |
| Accounting | Ledger tests for session and history figures across every operation listed in TG-16, a session that crosses a day boundary, and a truncated history file |
| Performance | Benchmarks for the budgets of §20.11, run in CI with regression thresholds |
| IME | The manual matrix of §5.7, run before each release, with a written checklist |

- **AR-32** Continuous integration builds and tests on Linux, macOS and Windows for every change.

## 20.11 Performance budgets

Reference machine: a four-core laptop from 2019 with integrated graphics and an SSD.

| Measure | Budget | Conditions |
|---|---|---|
| Key press to painted frame | ≤ 16 ms at the 95th percentile; never above 33 ms | 20,000-character document, either mode |
| Key press to painted frame, long paragraph | Same | One 20,000-character paragraph, edits at its start, middle and end (AR-39) |
| First layout with cold caches | ≤ 50 ms for the visible lines | Opening a 20,000-character document after launch |
| Composition update to painted frame | ≤ 16 ms at the 95th percentile | Same |
| Scrolling | Display refresh rate; no frame above 33 ms | Continuous view over 1,000,000 characters |
| Launch to start screen | ≤ 1.0 s | Warm file cache |
| Open project to first editable document | ≤ 1.5 s | 1,000,000 characters in 2,000 items |
| Open a document | ≤ 100 ms | 20,000 characters |
| Switch writing mode | ≤ 150 ms | 20,000 characters |
| Project search | First results ≤ 100 ms; complete ≤ 500 ms | 1,000,000 characters |
| Tree, cards, outline interaction | ≤ 16 ms per frame | 2,000 items |
| Memory | ≤ 400 MB | 1,000,000-character project, all bundled fonts loaded |
| Idle CPU | No repaint except caret blink | Window focused, no input |

## 20.12 Packaging and distribution

| Platform | Artefacts | Integration |
|---|---|---|
| Linux | `.tar.gz`, AppImage, an AUR package (source and binary). Flatpak `[Later]` | Desktop entry `ruqoku.desktop` with `StartupWMClass=ruqoku`, matching the window's app ID `ruqoku`, which every package keeps, icon, MIME type `application/x-ruqoku-project` for `project.ruqoku` |
| macOS | Universal application bundle in a `.dmg`, signed and notarised when a developer identity is available | File association for `project.ruqoku` |
| Windows | Per-user installer (no administrator rights) and a portable `.zip` | File association, Start menu entry |

- **AR-33** Releases are built by CI from a version tag. Fonts, locale files, icons and templates are embedded in or shipped beside the binary so the application runs without network access.
- **AR-34** There is no automatic update in v1. Help ▸ About shows the version and a link to the releases page.

## 20.13 Licensing

- **AR-35** Ruqoku is free software under a copyleft licence (D4). The licence is **GPL-3.0-or-later**.
- **AR-36** Every dependency must have a licence compatible with that choice (for example MIT, BSD, ISC, Zlib, Apache-2.0, MPL-2.0, Unicode). GPUI and GPUI Kit are Apache-2.0, which is compatible with GPL version 3 but not version 2; the licence must therefore not be "GPL-2.0". A licence check runs in CI.
- **AR-37** Bundled fonts are distributed under the SIL Open Font License alongside the program, each with its licence and copyright notice; the About dialog lists them.
- **AR-38** No source code is copied from other writing applications. The images in `references/` are inspiration only; they are never committed, shipped or reproduced.
