---
title: "23. Risks and mitigations"
---

| # | Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|---|
| R1 | The custom vertical text engine takes far longer than planned or has typographic defects | Medium | High | M0 spike before anything else; axis-neutral design so horizontal and vertical share code; golden and image tests against a reference rendering; `[Later]` list keeps advanced typography (justification, ruby overhang) out of v1 |
| R2 | Rotated glyphs cannot be drawn well through the framework | Medium | Medium | Four strategies in AR-12, the last always possible; affects only half-width Latin in vertical mode |
| R3 | IME behaviour differs or breaks on some Linux desktop and input-method combinations | Medium | High | M0 spike on the full matrix; release gate (§5.7); composition logic covered by scenario tests; Wayland is first-class and no feature forces X11 (D9) |
| R13 | The framework does not pass on everything the input method provides (reported for the active clause range on Wayland), so composition looks or behaves worse than in native applications | High | Medium | IM-2 and IM-3 define acceptable behaviour without the information; S3 records what each backend delivers; a small framework patch is budgeted in M0 and offered upstream |
| R16 | System fonts cannot be used reliably: the file is unreadable, sits in a collection, is a variable font, or lacks vertical glyphs | Medium | Low | Read-in-place with private-name registration and verification (FN-13, AR-10); extraction and instance pinning proved in S1 (FN-14); unreadable fonts greyed out (FN-15); validation warnings (FN-6); bundled fonts always available as fallback |
| R14 | A very long single paragraph makes every keystroke slow, because virtualisation works between paragraphs | Medium | Medium | Segmented shaping and resynchronising line breaking (AR-39); a long-paragraph benchmark in §20.11 and S4; a documented limit |
| R15 | A multi-file operation interrupted by a crash, or an external tool rewriting files mid-session, leaves the project inconsistent | Medium | High | Create-before-destroy ordering and the operation journal (§14.5); batched rescans, pre-write checks and in-memory-only repairs (§14.3); failure injection after every step |
| R4 | GPUI or GPUI Kit changes incompatibly, or a needed fix is unavailable | Medium | Medium | Pin one release (AR-2); keep `core` and `text` free of the framework (AR-3); isolate framework calls in `editor` and `ui`; contribute fixes upstream |
| R5 | Glyph IDs or metrics disagree between the text engine and the framework's rasteriser for some font — most likely because the framework picked a different installed version of the same family | Medium | High | Private family names and start-up verification of every face (AR-10); static single-face bundled fonts (FN-1); S1 tests with a conflicting system font installed; import validation (FN-6) |
| R6 | Bundled fonts make the download too large | Medium | Low | Size budget (FN-3); drop optional families; on-demand font packs `[Later]` |
| R7 | The framework requires Vulkan on Linux and a recent macOS, excluding some users | Low | Medium | State requirements clearly; follow the framework's baseline (§1.5) |
| R8 | Data loss through a save or migration bug | Low | Very high | Atomic writes (AS-4); automatic snapshots before destructive operations; failure-injection tests; migration always copies first (PF-10); plain-text format recoverable by hand |
| R9 | The feature set is too broad for one release | High | Medium | Milestones each produce a usable application; M1 alone is a complete editor for one story |
| R10 | Reader-mode extraction fails on many sites | Medium | Low | Bookmark fallback (RS-9); "Open original in browser" always present |
| R11 | Drag and drop in the tree or between views is limited by the component library | Low | Medium | M0 spike S5; fall back to a custom tree on the virtual list |
| R12 | Screen-reader support for a custom editor falls short | High | Medium | Expose text and selection (AC-5); document the limitation; revisit after 1.0 |
