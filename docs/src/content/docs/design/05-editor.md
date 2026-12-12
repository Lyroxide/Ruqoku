---
title: "5. The editor"
---

*Milestone: M0 proves the risky parts (§24). M1 delivers §5.1–§5.11 and §5.13. M2 delivers §5.12, §5.14 and §5.15.*

The manuscript editor is a custom component built on Ruqoku's own text engine (§20.3). It is used for the body text of `folder` and `text` items in the Editor view, the Continuous view, focus mode and the snapshot compare view.

## 5.1 Document text model

A document's body is a sequence of **paragraphs**. A paragraph is a run of text with no line break in it; paragraphs are separated by a single line feed. An empty paragraph is a blank line and is meaningful (web novels use blank lines for pacing).

In memory a paragraph consists of:

- its **base text** — the characters the reader reads, with no markup characters; and
- a set of **spans** over that text. A span is a range of base text with one of two types:
  - **ruby**, carrying the ruby text;
  - **emphasis**, carrying its **mark**: either *Standard* or one of the ten explicit marks of TY-18.

Rules for spans:

- **ED-1** A span never crosses a paragraph boundary and never has zero length. Deleting all the base text of a span deletes the span.
- **ED-2** Spans never overlap. A character has at most one span (posting sites do not allow ruby and emphasis on the same text). Ruby takes precedence, because a reading cannot be divided or rebuilt: applying ruby to a range removes any emphasis on that range, trimming an emphasis span that sticks out; applying emphasis skips characters that carry ruby, and a brief notice says so. Touching emphasis spans with the same mark are always merged into one; spans with different marks stay separate.
- **ED-3** Text typed strictly inside a span becomes part of it. Text typed at either edge of a span stays outside it.
- **ED-4** Ruby text is a non-empty single-line string that contains none of `《`, `》` or a line break.
- **ED-47** Span boundaries always fall on grapheme-cluster boundaries.
- **ED-48** **Representable spans.** A ruby base contains none of `｜`, `|` (the half-width bar), `《` and `》`. Emphasised text contains neither `《` nor `》`; emphasised text with an explicit mark is stored in the ruby form (§5.2) and so also contains no bar. The ruby and emphasis commands are disabled, with the reason shown, for a selection containing one of these characters. This guarantees that every document can be written in the notation of §5.2 and read back unchanged.

**How edits affect spans**

| Edit | Ruby span | Emphasis span |
|---|---|---|
| Insert text strictly inside | Joins the base; reading unchanged | Becomes emphasised |
| Insert text at either edge | Stays outside | Stays outside |
| Insert a character the span may not contain (ED-48) | The ruby is removed; the base text stays | The span is split around the character |
| Delete part of the text | The base shrinks; reading unchanged | The span shrinks |
| Delete all of the text | The span is removed | The span is removed |
| Paragraph break, or document split, inside | The ruby is removed; the base text stays on both sides | Split into two spans |
| Join two paragraphs | Unaffected | Unaffected, then merged with a touching emphasis span of the same mark |
| Replace a range that partly overlaps the span | The ruby is removed | The span is trimmed |
| Copy or cut part of the text | The copied part carries no ruby | The copied part stays emphasised |
| Copy or cut all of the text | Copied with its ruby | Copied emphasised |
| Paste inside | Pasted text joins the base as plain text; spans in the pasted content are dropped | Pasted text becomes emphasised, except pasted ruby, which keeps its ruby (ED-2) |

A reading is never divided between two spans. Whenever a ruby is removed as a side effect of another edit, the removal belongs to the same undo step, so one undo brings the reading back.

The caret moves through base text only. Ruby text is edited through the ruby command (§5.9), never by placing the caret in it.

This structured model keeps counting, searching, caret movement and vertical layout simple. On disk the same content is written in a posting-site-compatible notation (§5.2), so files stay portable.

## 5.2 Canonical notation (on disk)

Body text is stored as UTF-8 plain text with line feeds, in the following notation. For ordinary text it is exactly what カクヨム and 小説家になろう accept, so a stored file can normally be pasted into カクヨム unchanged. The notation is nevertheless defined by the rules below, not by any site: it must store every permitted document without loss. The few places where a site would read the same characters differently — a literal bar directly before emphasis, for example — are reported by the export check (EX-3).

| Construct | Written as | Example |
|---|---|---|
| Ruby | `｜` + base + `《` + ruby + `》` | `｜鏤刻《るこく》` |
| Emphasis, Standard mark | `《《` + text + `》》` | `《《ここが重要》》` |
| Emphasis, explicit mark | `｜` + text + `《` + the mark character + `》` | `｜ここが重要《●》` |
| Literal `《` | `｜《` | `｜《注》` displays as 《注》 |

`｜` is U+FF5C, `《` is U+300A, `》` is U+300B.

**Reading rules** (applied in this order at each position in a paragraph):

1. `《《` … `》》` on one line, with non-empty content containing no `《` or `》`, is an emphasis span.
2. A bar (`｜`, or the half-width U+007C) followed immediately by an emphasis construct as defined in rule 1 is a literal bar followed by that emphasis span.
3. A bar followed immediately by `《`, where rule 2 does not apply, is a literal `《`; the bar is dropped.
4. A bar, then one or more characters that are not a bar, `《`, `》` or a line break, then `《`, then ruby text (ED-4), then `》`, is a ruby span over those characters.
5. A run of kanji (Appendix A, class *Kanji*) followed immediately by `《` + ruby text + `》`, with no bar, is a ruby span over that kanji run. This matches カクヨム. 小説家になろう applies bar-less ruby only when the reading is kana (Appendix C); the difference never affects stored text, because Ruqoku always writes the bar (ED-5).
6. Anything else is literal text, including a bar that starts no ruby and an unmatched `》`.

7. Afterwards, a ruby span found by rule 4 or 5 whose ruby text is exactly one of the ten mark characters of TY-18 is an **emphasis span with that mark**, not a ruby. Touching emphasis spans with the same mark are merged, so `｜強《●》｜調《●》` and `｜強調《●》` are the same document.

An explicit mark is stored in the ruby form on purpose: it needs no new syntax and no new escapes, the file remains valid site notation, and a site shown the raw file still draws the chosen mark above the text. The price is that a real reading consisting of a single mark character cannot be stored as ruby; it becomes emphasis with that mark, which looks the same over a single character.

Worked cases: `｜《注》` is the literal text 《注》. `｜｜《` is a literal bar followed by a literal `《`. `｜《《強》》` is a literal bar followed by emphasised 強. `｜《《《強》》` is a literal `《` followed by emphasised 強. `｜漢｜《かん》` is the literal text ｜漢《かん》 with no ruby.

**Writing rules:**

- **ED-5** Ruby is always written with the full-width bar, even over pure kanji.
- **ED-6** Every literal `《` in the base text is written as `｜《`.
- **ED-55** Emphasis with the Standard mark is written as `《《text》》`. Emphasis with an explicit mark is written as one ruby over the whole span whose ruby text is the mark character.
- **ED-49** A literal bar of either width is written as it is. Rules 2 to 4 and ED-48 together ensure that it is never read back as the start of a ruby or as an escape.
- **ED-7** The writer and reader must round-trip: reading the written form of any document permitted by ED-1 to ED-4, ED-47 and ED-48 yields an identical document. This is enforced by property tests (§20.10) that generate documents with bars, double angle brackets and kanji in every position relative to spans.
- **ED-8** A file is rewritten only when its document has been edited. Opening a hand-edited file that uses the half-width bar or bar-less ruby does not modify it until the user changes the document; from then on it is written canonically.

Constructs in the Aozora-style annotation form `［＃…］` are reserved for future features (explicit horizontal-in-vertical, page breaks). Version 0.1 treats them as literal text.

## 5.3 Writing modes

Each text pane is in one of two modes, switched with the 縦 / 横 toggle in the pane header or `Mod+Shift+T`.

| | Horizontal (横書き) | Vertical (縦書き) |
|---|---|---|
| Characters advance | Left to right | Top to bottom |
| Lines advance | Top to bottom | Right to left |
| Pane scrolls | Vertically | Horizontally; the text starts at the right edge |
| Ruby and emphasis side | Above the line | Right of the line |
| Latin letters and digits | Upright | Rotated 90° clockwise, except horizontal-in-vertical runs |

- **ED-9** Switching mode keeps the caret on the same character and scrolls it into view. It does not change the document.
- **ED-10** The mode is remembered per pane. A new pane starts in the project's default mode (project setting, chosen at project creation).
- **ED-11** Font family, font size, line spacing and line length are configured separately for each mode (§5.13), so a writer can, for example, keep Mincho for vertical text and draft horizontally in a Gothic face. Both modes default to Mincho, the face a novel is printed in, so switching direction doesn't change the look of the prose.

## 5.4 Typesetting

*Requirements prefixed `TY`. Milestone M1 unless tagged.*

**Line length and pitch**

- **TY-1** The line length is measured in full-width characters (字詰め). It is either **fixed** at *N* characters or **fit to pane** with an upper limit of *N*. Defaults: vertical — fit to pane, limit 40; horizontal — fit to pane, limit 40. Range 10–80.
- **TY-2** The text block is centred in the pane across the line direction (horizontally for horizontal writing). In vertical writing lines start a fixed margin below the pane header and the block begins at the right edge with a margin.
- **TY-3** The line pitch (行送り) is the font size multiplied by the line-spacing setting (default 1.8 in vertical writing and 2.0 in horizontal, range 1.5–3.0). Horizontal lines stand a little further apart, so ruby over a line keeps clear of the line above it. The pitch is constant: lines do not move apart when ruby or emphasis marks appear.
- **TY-30** Ruby and emphasis marks live in the gap between lines, whose size is the pitch minus one em. They are set at 50% of the base size, raised toward 10 px over smaller text but never past 60% of it, so a reading stays legible on screen; sesame marks take 80% of that (TY-14, TY-17). Whatever the font, they are confined to that gap: if a font's ruby glyphs would extend past the gap (unusual metrics in an imported or fallback font), they are scaled down until they fit. Annotations therefore never touch the neighbouring line, whatever the font.
- **TY-4** Paragraph spacing is zero. Blank lines are real empty paragraphs.
- **TY-5** Text is set solid (ベタ組み) with no justification. Line ends are ragged where proportional or half-width characters occur. Letter spacing is a setting (default 0, range 0–0.2 em).

**Line breaking (禁則処理)**

- **TY-6** Break opportunities follow the Unicode line-breaking algorithm with the Japanese tailoring selected by the strictness setting: **Strict** (default; small kana and the prolonged sound mark may not start a line), **Normal**, **Loose**.
- **TY-7** A line must not start with a character of class *Line-start prohibited* and must not end with a character of class *Line-end prohibited* (Appendix A).
- **TY-8** Characters of class *Inseparable* (`……`, `――`, and similar repeated marks) are not split across lines.
- **TY-9** A violation is resolved by **pushing out** (追い出し): the engine searches backward from the point where the line would overflow for the nearest break that satisfies TY-7 and TY-8, and breaks there, so the offending characters move to the next line together.
- **TY-10** **Hanging punctuation** (ぶら下げ, setting, default on): a character of class *Hanging* (Appendix A) that would start a line is instead allowed to hang up to one full-width character beyond the line end. With the setting off, TY-9 applies.
- **TY-31** **Precedence and termination.** The rules cannot always all be satisfied, so they yield in this order. (1) The first character of a paragraph is exempt from the line-start prohibition: a paragraph may begin with `」`. (2) The backward search of TY-9 is limited to the current line. (3) If the line contains no permitted break at all — a run of opening brackets, or an inseparable run, longer than the line — the line is broken at the overflow point regardless of TY-7 and TY-8. (4) Every line holds at least one grapheme cluster. Line breaking therefore always finishes, in time proportional to the paragraph's length.
- **TY-11** A ruby span is unbreakable: its base and ruby stay on one line, and a span that does not fit at the end of a line moves whole to the next. A reading longer than the line never divides its base: it is compressed along the line to fit, down to half its natural length; beyond that it is cut with an ellipsis, and the full reading appears on hover and in the ruby popover. The one exception is a base that is itself longer than the line. Such a span starts a new line and is laid out as consecutive parts, divided between base characters, with the ruby text apportioned to the parts in proportion to their length and each part's ruby fitted as above. This division is for display only, and the stored reading is untouched.
- **TY-12** Latin words break at spaces. A Latin run longer than a full line is broken at the line end.
- **TY-13** Compressing punctuation to pull a character back (追い込み) and JLREQ-style spacing adjustment between adjacent punctuation are `[Later]`.

**Ruby**

- **TY-14** Ruby text is set at the ruby size of TY-30 (50% of the base font size, raised over small text) in the same family, on the ruby side of the line (above in horizontal writing, right in vertical writing), touching the base.
- **TY-15** Version 0.1 lays out every ruby span as **group ruby**: the ruby text is centred over its base as one unit. If the ruby is shorter, it is centred. If the ruby is longer, it may overhang each neighbouring character by up to one ruby character (half an em of the base, or the raised ruby size of TY-30), following JLREQ; the base's advance grows only by what the neighbours do not take, and the base text is centred under the ruby, so neighbouring characters move apart only by that remainder. A neighbour takes overhang if it is kana (hiragana, katakana, small kana or `ー`), or a full-width bracket, comma or full stop (`、` `。` `，` `．`) on either side. It takes none if it is kanji (Appendix A, so `ヶ` too), another span's base, any other character, or a character carrying an emphasis mark. A character between two long rubies is shared between them so that their texts stay at least half a ruby character apart. Ruby therefore never meets another ruby or a mark. Overhang never crosses a line edge: at the start of a line the ruby starts flush with the line, at the end it ends flush with it, and only the other side may overhang.
- **TY-16** Distributing short ruby with 1-2-1 spacing and per-character (mono) ruby layout are `[Later]`. Mono ruby can already be expressed by giving each base character its own span.

**Emphasis dots**

- **TY-17** Each character of an emphasis span carries one mark, centred on the character on the ruby side, at the ruby size (TY-30). A sesame mark (`﹅` `﹆`) is set smaller, at 80% of it (40% of the base), centred on the same point: its teardrop is as heavy as a stroke of the text at the full size and would read as a character rather than as emphasis. Whitespace and punctuation inside the span carry no mark.
- **TY-18** Ten marks are available — five shapes, each in a filled and an open form:

| Shape | Filled | Open | 日本語 (filled / open) |
|---|---|---|---|
| **Sesame** | `﹅` U+FE45 | `﹆` U+FE46 | 黒ゴマ / 白ゴマ |
| **Dot** | `•` U+2022 | `◦` U+25E6 | 小黒丸 / 小白丸 |
| **Circle** | `●` U+25CF | `○` U+25CB | 黒丸 / 白丸 |
| **Double circle** | `◉` U+25C9 | `◎` U+25CE | 蛇の目 / 二重丸 |
| **Triangle** | `▲` U+25B2 | `△` U+25B3 | 黒三角 / 白三角 |

- **TY-27** **The mark belongs to the span.** Every emphasis span has a mark of its own, so one document can use several. A span's mark is either one of the ten explicit marks, drawn as chosen in both writing modes, or **Standard**, which means "the usual emphasis mark" and is what the emphasis shortcut applies (RB-8). The mark is stored with the text (§5.2) and travels through copy and paste, snapshots and compare.
- **TY-26** Standard is drawn with the mark chosen in settings, separately for each writing mode. The defaults are **filled sesame** in vertical writing and **filled dot** in horizontal writing, the conventional choices for Japanese. The settings control shows each mark over sample text in the relevant writing mode.
- **TY-32** Posting sites offer one kind of emphasis. Marks are free while writing and are converted to what the destination accepts only when text is exported or copied for posting (§13.1, EX-15). Formats without that restriction, such as the planned EPUB export, will carry each span's mark exactly; a Standard span will carry the mark it is drawn with.
- **TY-28** The mark glyph is taken from the editor font when it has one, otherwise from the bundled Noto face of the same class. The two bundled Noto faces must contain all ten glyphs *(verify in M1)*; for any glyph they lack, the engine draws the shape geometrically so that every mark is always available.
- **TY-29** Marks are set upright in both writing modes and are not rotated or mirrored between them.

**Character orientation in vertical writing**

- **TY-19** Each character is set according to its Unicode Vertical_Orientation property (UAX #50), which has four values:

| Value | Typical characters | Treatment |
|---|---|---|
| `U` upright | Kanji, kana, full-width letters and digits | Set upright |
| `R` rotated | Half-width Latin letters, digits and symbols | Rotated 90° clockwise |
| `Tu` transformed, upright fallback | `、` `。` small kana | The font's vertical alternate glyph if it has one; otherwise the ordinary glyph set upright |
| `Tr` transformed, rotated fallback | Brackets, `ー`, `…`, `―`, `〜` | The font's vertical alternate glyph if it has one, set upright; otherwise the ordinary glyph rotated 90° clockwise |

- **TY-20** Vertical alternates come from the OpenType `vert`/`vrt2` features, so `、。` sit in the upper right of their cell, brackets turn, and `ー` and `…` stand vertically. Whether a `Tu` or `Tr` character has an alternate is decided per glyph, after shaping with those features, not per font; only a `Tr` character that came back unchanged is sent down the rotated path.
- **TY-21** **Horizontal-in-vertical** (縦中横, setting, default on): a run of exactly two half-width digits, or `!!`, `!?`, `?!`, that is not adjacent to another half-width alphanumeric, is set upright side by side within one character cell, scaled to fit the cell width. The setting offers "2 digits" (default), "up to 3 digits" and "off". This is a display rule only; nothing is stored in the text.
- **TY-22** A font lacking vertical alternates or vertical metrics is still usable: glyphs are centred in their cell and punctuation is taken from the bundled fallback font. The font picker flags such fonts (§18.3).

**Fallback and special content**

- **TY-23** A character missing from the chosen font is drawn from the fallback chain (§18.6). A character missing from every font is drawn as a box with its code point.
- **TY-24** Emoji are drawn in colour, upright in both modes, each occupying one full-width cell, and count as one character per grapheme cluster. Unlike all other text, emoji runs are shaped and painted by the framework's own text system with the platform's colour emoji font rather than by the text engine, because they need no vertical typesetting and colour-font formats differ between platforms.
- **TY-25** A tab character advances to the next multiple of four full-width characters. Half-width and full-width spaces have their font advance.

## 5.5 Caret, selection and navigation

**Caret.** A thin bar: vertical in horizontal writing, horizontal across the line in vertical writing. It blinks (setting) and stops blinking while typing. At a soft line wrap the caret has an affinity so that `End` followed by typing appends to the line just left.

**Arrow keys are visual**, so they always move in the direction they point:

| Key | Horizontal writing | Vertical writing |
|---|---|---|
| `Left` | Previous character | Next line |
| `Right` | Next character | Previous line |
| `Up` | Previous line | Previous character |
| `Down` | Next line | Next character |
| `Home` / `End` | Start / end of the visual line | Start (top) / end (bottom) of the visual line |
| `Mod+Home` / `Mod+End` | Start / end of the document | Start / end of the document |
| `PageUp` / `PageDown` | One viewport back / forward | One viewport back (rightward) / forward (leftward) |
| Word step | `Mod+Left` / `Mod+Right` | `Mod+Up` / `Mod+Down` |
| Paragraph step | `Mod+Up` / `Mod+Down` | `Mod+Right` / `Mod+Left` |

The table shows the Windows and Linux bindings. macOS follows its own conventions instead: `Option` with the character-direction arrows steps by word, `Option` with the line-direction arrows steps by paragraph, `Cmd` with the character-direction arrows goes to the start or end of the line, and `Cmd` with the line-direction arrows goes to the start or end of the document. On every platform, adding `Shift` to a movement extends the selection.

- **ED-12** Moving between lines keeps the caret's position along the line (the "goal column") until a non-line movement occurs.
- **ED-13** The caret moves by grapheme cluster. A surrogate pair, a variation-selector sequence or an emoji sequence is one step and one deletion.
- **ED-51** The units of editing are grapheme clusters, which are not always the units the shaper produces. Where one shaped glyph covers several graphemes (a Latin ligature such as `fi`), the caret still stops between them: the glyph's extent is divided evenly among its graphemes for caret placement, selection and hit testing.
- **ED-52** A horizontal-in-vertical cell (TY-21) holds two or three digits that remain separately editable. Inside the cell the caret is drawn as a short vertical bar between the digits; the character-direction keys (`Up`/`Down` in vertical writing) step through the digits in reading order, and a click selects the nearer gap. This is the one place where character movement does not follow the arrow's direction on screen.
- **ED-14** Word boundaries come from dictionary-based Japanese word segmentation, so a word step and a double click select a plausible word rather than a whole kana run.
- **ED-15** Mouse: click places the caret; drag selects; `Shift`-click extends; double click selects a word; triple click selects the paragraph. Double-clicking ruby text opens the ruby popover for that span.
- **ED-16** `Mod+A` selects the whole document (in Continuous view, the whole stitched text).
- **ED-17** One selection and one caret per pane. Multiple cursors and rectangular selection are not provided.
- **ED-18** Dragging selected text to move it is `[Later]`.

## 5.6 Scrolling

- **ED-19** In vertical writing the mouse wheel's vertical axis scrolls the text horizontally: wheel down moves forward (leftward). A horizontal wheel or trackpad gesture scrolls naturally. `Shift`+wheel is not needed but is accepted.
- **ED-20** After any caret movement or edit the caret is scrolled into view with a margin of two lines.
- **ED-21** **Typewriter scrolling** (setting, default off; default on in focus mode): the line containing the caret is kept at a fixed position — the vertical centre in horizontal writing, the horizontal centre in vertical writing.
- **ED-22** Scrolling is smooth (pixel-based) and the scrollbar auto-hides. The scroll position of each document is remembered per pane.
- **ED-23** Text zoom (`Mod+=`, `Mod+-`, `Mod+0`) scales the editor font for the pane without changing the setting. Range 50–300%.

## 5.7 Input and IME

*Requirements prefixed `IM`. Milestone M0 (proof) and M1.*

Japanese is typed through an input method editor. Correct IME behaviour is a release gate on every platform.

- **IM-1** The editor implements the platform text-input protocol through the framework's input handler: it reports the selected range, accepts composition text ("marked text"), replaces ranges, and reports rectangles for ranges in the coordinate space the framework asks for (window coordinates in the pinned release).
- **IM-2** Composition text is displayed inline at the caret, in the document's font and writing mode, laid out and line-wrapped like ordinary text. It is underlined with a thin line. When the platform reports which part is being converted, that clause is underlined with a thick line; when it does not, the whole composition has the thin line. In vertical writing the "underline" is drawn on the left side of the line.
- **IM-3** The editor reports the rectangle of the composition's active clause when it is known, otherwise of the whole composition, so the candidate window appears next to the text and does not cover it, in both writing modes.
- **IM-4** Composition is not part of the document until committed. It creates no undo step and does not trigger auto-save, counting, typing assists or convention warnings. Committing is an insertion like any other: it produces one undo step for the committed text, followed by one step for the assists it triggered, if any (TA-14).
- **IM-5** While a composition is active, editor shortcuts are not dispatched; keys go to the IME. Clicking elsewhere, switching panes or losing window focus commits the composition in place.
- **IM-6** Reconversion (再変換) of selected text is supported where the platform offers it `[Later on Linux]`.
- **IM-7** Dead keys, the macOS press-and-hold accent menu and the emoji picker of each platform work.
- **IM-8** **What the input method sees.** During a composition the input handler answers every query — text for a range, selected range, marked range, rectangle for a range, character at a point — against the *composed text*: the document with the composition text in place of the range it replaces. Offsets after the composition therefore shift with it, and they shift back if the composition is cancelled. The document itself is unchanged until commit.
- **IM-9** **Bounded context.** The input method is given the focused document only, never the whole stitched text of a Continuous view. Offsets it receives are UTF-16 offsets within that document's composed text. Moving the caret to another document ends any composition (IM-5) and switches the context.
- **IM-10** A document with a composition in progress is treated as having pending changes for the purposes of §14.3, so it is never reloaded underneath the composition.

The review of this document reported that the Wayland backend of the pinned framework release forwards composition text without the cursor and selection range supplied by the compositor, which is what IM-2 and IM-3 need to identify the active clause. Spike S3 (§24) confirms what each backend delivers. Where the information is dropped by the framework, the plan is to carry a small framework patch and offer it upstream; IM-2 and IM-3 already define the behaviour without it.

**Test matrix (must pass before each release):**

| Platform | Input methods |
|---|---|
| Linux, Wayland | fcitx5 + Mozc, IBus + Mozc on GNOME, KDE Plasma and one wlroots compositor |
| Linux, X11 | fcitx5 + Mozc, IBus + Mozc |
| macOS | Apple Japanese IME, Google Japanese Input |
| Windows | Microsoft IME, Google Japanese Input |

For each: type and convert a sentence; convert clause by clause; cancel a composition; commit with `Enter`; verify candidate-window position in both writing modes; verify the typing assists of §5.8 fire once on commit.

## 5.8 Typing assists

*Requirements prefixed `TA`. Milestone M1. Each group of assists has a setting (§15).*

Assists respond to four kinds of **editor event**: an *insertion* (a typed character, or the text committed by an IME); a *deletion* by `Backspace` or `Delete`; a *paragraph break*; and the *caret leaving a paragraph*. They never act on composition text, pasted text (unless stated) or programmatic changes such as replace-all.

Assists keep a small amount of **assist state** per document, in memory only: which closing brackets are pending (TA-3), which leading spaces were placed by the indentation assist and not yet confirmed by typing (TA-9), and in which paragraph the user has declined the indent (TA-10). This state is discarded when the document is closed or reloaded.

### 5.8.1 Bracket pairing

Enabled pairs are a setting (Appendix B). The default set is `「」`, `『』`, `（）`, `【】`.

One switch, **Bracket pairing**, turns TA-1 to TA-4 on or off together; with it off, brackets are inserted exactly as typed and nothing is pending. **Wrap selection** (TA-5) is a separate switch beneath it. Changing either switch, or the list of pairs, clears all pending closing brackets.

- **TA-1** **Auto-close.** When an insertion ends with an opening bracket of an enabled pair, and the caret is at the end of the paragraph or the next character is whitespace, a closing bracket or one of `、。！？…`, the matching closing bracket is inserted after the caret. The caret stays between the two.
- **TA-2** **Both typed at once.** When an insertion is exactly an opening bracket followed by its closing bracket (for example an IME commit of `「」`), it is inserted as typed and the caret is placed between them. No extra closing bracket is added.
- **TA-3** **Type-over.** A closing bracket placed by TA-1 or TA-2 is *pending* while the caret stays in the paragraph and no edit occurs outside the pair. Typing that same closing bracket when it is the next character moves the caret past it instead of inserting a second one.
- **TA-4** **Pair delete.** `Backspace` immediately after an opening bracket whose pending closing bracket is the next character deletes both.
- **TA-5** **Wrap selection** (setting, default on). Typing an opening bracket with a non-empty selection in a single paragraph surrounds the selection with the pair and keeps the selection on the inner text.

Examples (`▮` marks the caret):

| Before | Insertion | After |
|---|---|---|
| `彼は言った。▮` | `「` | `彼は言った。「▮」` |
| `▮` | `「」` (one IME commit) | `「▮」` |
| `「こんにちは▮」` (pending) | `」` | `「こんにちは」▮` |
| `「▮」` (pending) | `Backspace` | `▮` |
| `▮こんにちは` | `「` | `「▮こんにちは` (next character is not whitespace or punctuation, so no auto-close) |
| `彼は▮` | `こう言った「` (one IME commit) | `彼はこう言った「▮」` |

### 5.8.2 Paragraph indentation

Japanese prose paragraphs begin with one full-width space (U+3000), except paragraphs that begin with an opening bracket. The assist is on by default for documents under Manuscript and off elsewhere; each document can override it from the pane menu.

*Indent-suppressing characters* are a setting; the default is the opening bracket of every enabled pair.

- **TA-6** **New paragraph.** `Enter` splits the paragraph. The new paragraph begins with one full-width space and the caret is placed after it — unless the text that moved to the new paragraph already begins with whitespace or an indent-suppressing character, in which case nothing is added.
- **TA-7** **Bracket erases the indent.** When an indent-suppressing character is inserted at the start of a paragraph or directly after its leading full-width space, that leading space is removed. Bracket pairing (TA-1, TA-2) then applies as usual.
- **TA-8** **First character of an empty paragraph.** When the first insertion into an empty paragraph begins with a character that is neither whitespace nor indent-suppressing, a full-width space is inserted before it. This covers the first line of a new document and typing on a blank line.
- **TA-9** **No stray spaces.** When the caret leaves a paragraph whose entire content is the assist's full-width space — by `Enter`, an arrow key, a click or a pane change — that space is removed and the paragraph becomes a true blank line. Pressing `Enter` several times therefore produces blank lines, not lines holding a lone space. The same holds on disk: when a document is saved while the caret is still in such a paragraph, the paragraph is written as blank, so a crash or reload never leaves the space behind.
- **TA-10** `Backspace` directly after the leading full-width space deletes it; the next `Backspace` joins the paragraph to the previous one (at the start of a document in Continuous view it does nothing, CV-4). Deleting the space **declines the indent** for that paragraph: TA-8 does not put it back while the caret stays in the paragraph. Once the caret has left, the paragraph is treated like any other.
- **TA-11** **Format paragraph indentation** is a command for the selection or the whole document: every non-empty paragraph that begins with neither whitespace nor an indent-suppressing character gains a leading full-width space, and every paragraph that begins with a full-width space followed by an indent-suppressing character loses the space. The command reports how many paragraphs changed and is one undo step.
- **TA-12** Pasted text is inserted unchanged by default. The setting "Apply indentation to pasted paragraphs" (default off) applies TA-11 to pasted multi-paragraph text.

Examples (`␣` shows a full-width space, `↵` a paragraph break):

| Before | Action | After |
|---|---|---|
| `␣雨が降っていた。▮` | `Enter` | `␣雨が降っていた。↵␣▮` |
| `␣▮` (new paragraph) | type `「` | `「▮」` |
| `␣▮` (new paragraph) | `Enter` | `↵␣▮` (the first paragraph is now blank) |
| `▮` (empty document) | type `雨` | `␣雨▮` |
| `␣▮こんにちは` | type `「` | `「▮こんにちは` |
| `␣雨が▮降っていた。` | `Enter` | `␣雨が↵␣▮降っていた。` |

### 5.8.3 Convention warnings

Warnings are advisory marks drawn in the editor. They never change the text by themselves and are never written to disk or export.

- **TA-13** **Full stop before a closing bracket** (setting, default on). A `。` immediately before `」` or `』` is marked with a wavy line in the warning colour. Hovering shows the explanation; the context menu and the quick-fix shortcut (`Mod+.`) offer "Remove 。" and "Remove all in this document"; "Ignore in this project" turns the rule off in project settings. The set of closing brackets the rule watches is a setting.
- **TA-14** **Assists are separately undoable.** All automatic changes caused by one editor event (a closing bracket, an indent space, an erased indent, in any combination) form a single undo step directly after the step for the event itself. One `Mod+Z` undoes the assists together and leaves exactly what the user typed, with the caret where typing alone would have left it; a second undoes the typing. Undoing an assist clears any pending closing bracket it created and declines the indent it added (TA-10). Redo restores the text and the caret but not the pending state.
- **TA-15** The status bar shows the number of warnings in the current document; clicking it moves the caret to the next one.

Further rule-based hints are `[Later]`, each off by default: `！` or `？` not followed by a full-width space mid-sentence; an odd number of `…` or `―`; a paragraph without indentation; half-width alphanumerics in the manuscript; ruby exceeding the limits of one of the project's posting sites. These are manuscript-format conventions, not grammar or spelling checks, which remain out of scope.

### 5.8.4 Other input behaviour

- **TA-16** `Tab` inserts a full-width space (setting: full-width space, tab character, or nothing).
- **TA-17** `Enter` and `Shift+Enter` both start a new paragraph. There is no soft line break.
- **TA-18** **Paste without assists** (`Mod+Shift+V`) inserts clipboard text with no assist or conversion of any kind.
- **TA-19** Automatic replacement while typing (for example `...` to `……`) is `[Later]` and will be off by default.
- **TA-20** **Typed notation becomes a span** (setting, default on). Many writers type ruby the way posting sites take it. When an inserted `》` completes a ruby or emphasis construct in the current paragraph according to the reading rules of §5.2 — for example `｜鏤刻《るこく》`, `鏤刻《るこく》` after kanji, or `《《強調》》` — the typed notation is replaced by the span it describes. This is an assist like the others: it is its own undo step (TA-14), so one `Mod+Z` returns the literal characters. With the setting off, the characters stay literal text and are escaped on disk (ED-6). Typing over a pending closing bracket (TA-3) is not an insertion and does not trigger the conversion, so a writer who enables the `《》` pair to bracket terms — `魔法《ファイアボール》` as a skill name — keeps literal brackets, which are then escaped on disk and shown as brackets by the sites.

## 5.9 Ruby and emphasis commands

*Requirements prefixed `RB`. Milestone M1.*

**Ruby** — default shortcut `Mod+R`.

- **RB-1** With a selection inside one paragraph, the command opens the **ruby popover** next to the selection (below it in horizontal writing, to its left in vertical writing). The popover is a single-line input with IME enabled. `Enter` applies the ruby to the selection, `Esc` cancels. Focus returns to the editor with the caret after the span.
- **RB-2** If the selection exactly covers an existing ruby span, or there is no selection and the caret is inside or directly beside a ruby span, the popover opens pre-filled with that span's ruby text for editing. Confirming an empty input removes the ruby and keeps the base text.
- **RB-3** With no selection and the caret directly after a run of kanji, the command selects that kanji run back to the nearest non-kanji character and opens the popover for it. With no selection and no kanji before the caret, a brief hint says to select text first.
- **RB-4** A selection that fully contains existing ruby spans replaces them with one new span. A selection that cuts through an existing ruby span, or spans more than one paragraph, disables the command and shows the reason.
- **RB-5** The popover shows a live preview of the base with its ruby, and, when the project lists posting sites (EX-16), an advisory naming any of them whose limits the base or ruby exceeds (Appendix C). With no posting sites listed there is no advisory. The advisory never blocks.
- **RB-6** Typing a space-separated reading with as many parts as the base has characters (for example `とう きょう` for `東京`) offers "Apply per character", creating one span per character `[Later]`.
- **RB-7** Suggesting a reading from a dictionary to pre-fill the popover is `[Later]`.

**Emphasis dots** — default shortcuts `Mod+Shift+R` and `Mod+B`.

- **RB-8** With a selection, the command toggles emphasis. Characters that carry ruby are left out of consideration (ED-2). If every remaining character of the selection is emphasised, whatever the marks, the emphasis is removed. Otherwise every remaining character that is not yet emphasised gets the **Standard** mark, and characters already emphasised keep the mark they have. A selection spanning several paragraphs is handled paragraph by paragraph and is one undo step.
- **RB-9** With no selection and the caret inside an emphasis span, the command removes that span. Otherwise a brief hint says to select text first.
- **RB-11** **Emphasis mark ▸** is a submenu in the Edit menu and the editor context menu listing Standard and the ten marks of TY-18, each drawn over a sample character, with the current span's mark ticked. Choosing an entry gives that mark to the selection — emphasising what is not yet emphasised and changing the mark of what is — or, with no selection, changes the mark of the span containing the caret. Each entry is also a command in the palette ("Emphasis: filled circle") to which a shortcut can be assigned.
- **RB-10** All these commands are in the Edit menu, the editor context menu and the command palette, and their shortcuts are configurable (§16).

## 5.10 Clipboard

- **ED-24** **Copy** and **Cut** place two representations on the clipboard: plain text in canonical notation (§5.2), and a private Ruqoku format carrying the base text and spans.
- **ED-25** **Paste** from the private format restores spans exactly. Paste of plain text from elsewhere parses canonical notation, so ruby copied from a posting site's source arrives as ruby. Line endings are normalised to line feeds; other characters are inserted unchanged.
- **ED-26** **Copy as plain reading text** (context menu) copies base text only, with all ruby and emphasis dropped.
- **ED-27** On Linux the primary selection (middle-click paste) is supported.

## 5.11 Undo and redo

- **ED-28** Each document has its own unlimited undo history for the session, shared by every pane and view showing it. Undo always means "undo the latest step of this document", whichever pane made it. Histories are not persisted across restarts; snapshots (§9) serve long-term recovery.
- **ED-53** Every undo step carries a project-wide sequence number. One user action that changes several documents (a deletion across document boundaries in Continuous view, for instance) is recorded as one step in each affected document, linked as a group.
- **ED-54** A document's undo history is cleared when its text is replaced from outside its own editing: an external reload (AS-11), a snapshot restore, a split or a merge. Those operations have their own way back (the automatic snapshot, or the tree's undo stack).
- **ED-29** Consecutive typing is grouped into one step until a pause of 800 ms, a caret movement, a paragraph break or a different kind of edit. An IME commit is always its own step.
- **ED-30** Span changes (adding, editing or removing ruby and emphasis) are undoable steps. Undo restores the caret and selection as they were before the step.
- **ED-31** `Mod+Z` undoes; `Mod+Shift+Z` redoes (also `Mod+Y` on Windows and Linux).

## 5.12 Find and replace in a document

*Milestone: M2.*

- **ED-32** `Mod+F` opens a find bar in the pane, pre-filled with the selection if it is within one paragraph. Matches are highlighted as the query is typed; the bar shows "3 / 17". `Enter` / `Shift+Enter` (also `F3` / `Shift+F3`) move between matches; `Esc` closes the bar and keeps the caret at the current match.
- **ED-33** `Mod+H` (`Mod+Alt+F` on macOS) adds the replace field with "Replace" and "Replace all". "Replace all" is one undo step.
- **ED-34** Options: match case for Latin text; **fold width** (full-width and half-width forms match each other, default on); **fold kana** (hiragana and katakana match each other, default off); regular expression; search within selection.
- **ED-35** Search runs over base text, so a word matches even when part of it carries ruby. The option "Include ruby text" also matches inside ruby text; such matches are highlighted on the ruby and are skipped by Replace.
- **ED-36** Replacement follows the span rules of §5.1: replacing text strictly inside a span keeps the span; replacing a range that partly overlaps a ruby removes the ruby; replacing a range that partly overlaps emphasis trims it.
- **ED-37** In Continuous view the find bar covers the whole stitched text.

## 5.13 Editor appearance

Settings in this section affect the editor only. They never alter the stored text or anything exported.

| Setting | Per writing mode | Default (vertical / horizontal) | Range |
|---|---|---|---|
| Font family | Yes | Noto Serif JP / Noto Serif JP | Bundled and imported fonts (§18) |
| Font size | Yes | 20 px / 18 px | 10–48 px |
| Line spacing | Yes | 1.8 / 2.0 | 1.5–3.0 |
| Letter spacing | Yes | 0 / 0 | 0–0.2 em |
| Line length | Yes | fit, max 40 / fit, max 40 | 10–80 characters |
| Editor palette | No | Paper (light theme), Dark (dark theme) | §4.11 |
| Caret blink | No | On | — |
| Caret width | No | 2 px | 1–4 px |
| Highlight current line | No | Off | — |
| Show document title above text | No | On | — |

- **ED-38** The document title shown above the text is an editable heading that is not part of the body. In vertical writing it appears as a larger line at the right, before the first line.
- **ED-39** Changing any appearance setting re-lays out open editors immediately and keeps the caret in view.

## 5.14 Display aids

*Milestone: M2.*

- **ED-40** **Invisible characters** (setting, default off): full-width spaces are shown as a faint box, half-width spaces as a faint dot, tabs as a faint arrow, paragraph ends as a faint mark. A separate switch shows only full-width spaces.
- **ED-41** **Dialogue tint** (setting, default off): text between `「` and `」` (and `『』`) is drawn in a secondary ink colour `[Later]`.
- **ED-42** **Manuscript-paper grid** (原稿用紙) behind the text is `[Later]`.

## 5.15 Splitting and merging documents

*Milestone: M2.*

- **ED-43** **Split at caret** (`Mod+K`) ends the current document at the caret and moves the text after it into a new document placed directly after the current one, at the same level. The new document is titled "<original title> 2" (localised) and enters rename mode. The caret goes to the start of the new document.
- **ED-44** **Split with selection as title** (`Mod+Shift+K`) does the same, splitting at the start of the selection and using the selected text (trimmed, at most 60 characters) as the new title. The selected text stays in the body.
- **ED-45** **Merge** joins two or more selected documents, or the current document with the next sibling, into the first in tree order. It is available only when the documents are siblings (same parent) and all are `text` or `folder` items; otherwise the command is disabled with the reason. Bodies are joined with one blank line between them; synopses and notes are joined the same way; keywords are united; label, status and custom fields are taken from the first document. Children of the absorbed documents move to the end of the surviving document's children, keeping their order, so no subtree is ever lost. The absorbed documents, now empty of children, go to the trash.
- **ED-50** A split leaves the original document's children with the original document.
- **ED-46** Before a split or a merge, an automatic snapshot of every affected document is taken (§9). Split and merge are undoable from the tree's undo stack, which restores texts, children and positions.
