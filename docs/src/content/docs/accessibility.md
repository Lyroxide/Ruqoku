---
title: Accessibility
description: Where Ruqoku 0.1 stands against the accessibility requirements of the design.
---

This is where Ruqoku 0.1 stands against the accessibility requirements of the
design, §21 (AC-1 to AC-9). The audit was done for the 0.1 release on Linux
(Hyprland, AT-SPI). macOS and Windows use the same code through AccessKit, but
nobody has tried them with VoiceOver, NVDA or Narrator yet.

| | Requirement | 0.1 |
|---|---|---|
| AC-1 | Everything works from the keyboard, with focus visible | Met |
| AC-2 | WCAG 2.1 AA contrast in every theme and palette | Met, and tested |
| AC-3 | Colour is never the only way something is shown | Met |
| AC-4 | Shell controls expose roles, names and states | Met |
| AC-5 | The editor exposes its text, selection and caret | Met. Vertical navigation and spoken ruby come later |
| AC-6 | Motion follows the system's reduced-motion setting | Met |
| AC-7 | Pointer targets are at least 24 × 24 px | Not met: compact controls are 20 px |
| AC-8 | The UI scales with the system, the editor to 300% | Met |
| AC-9 | Notices stay while the pointer is over them | Met, and tested |

## AC-1: keyboard

Every command is in the command palette (ctrl+shift+p), and every shortcut
can be changed in Settings → Keyboard. The scenario tests drive the start
screen, the tree, cards, the outline, compare, conflicts, recovery and export
presets from the keyboard alone (`crates/ruqoku-ui/tests/shell_scenarios.rs`).
Tab and shift+Tab move through a surface's controls, and a focused control
has a ring.

## AC-2: contrast

The theme picks its colours to reach AA. On every surface (page, sidebar,
hover and popover):

- Accent-coloured text is darkened in light mode and lightened in dark mode
  until it reaches 4.5:1.
- Success, warning and danger colours are adjusted the same way.
- The label on an accent-filled button is white or near-black, whichever has
  more contrast with the fill. In dark mode it's near-black on every accent.
- The Paper and Sepia palettes' secondary ink was darkened so that it reaches
  4.5:1.

Tests check every theme and accent combination
(`interface_colours_read_at_aa_contrast`), every editor palette's inks
(`palette_inks_read_at_aa_contrast`), and the change marks of compare
(`marks_read_on_light_and_dark_paper`).

## AC-3: colour

Labels show their name on hover and in the inspector. Compare marks
insertions with an underline and deletions with strike-through. Warnings get a
wavy underline and a count in the status bar.

## AC-4: shell controls

An AT-SPI walk of the running app found a role and a name on every button,
toggle, tab, radio button, text field and tree row in these places: the
workspace with a document open, the tree, the inspector, the status bar and
Settings. Groups are exposed as unnamed panels, which is what they are. The
status bar's save state is a status, and a failed save is announced at once.

## AC-5: the manuscript editor

The editor is a multi-line text field for assistive technology. Its name is
the document's title. Its text is the base text of every paragraph shown, each
paragraph a line, and in the Continuous view that covers every document in
it. It gives the caret and the selection, and the field is marked read-only
when the document is locked. A character is a grapheme cluster, the same unit
the caret moves by. Word starts are where ctrl+arrow stops, so word-by-word
reading matches the editor. A text over 1 MB gives only about 1 MB of whole
paragraphs around the caret, which keeps each frame cheap.

On Linux, Orca can read the text through AT-SPI's Text interface. The caret
offset follows arrow keys, and the selection reads back as the selected
characters. Unit tests cover the text runs, and a scenario test covers the
tree (`the_editor_is_a_text_field_for_assistive_technology`).

Not given yet, as AC-5 allows:

- ruby readings (a reader hears the base text),
- emphasis marks,
- the titles the Continuous view shows between documents,
- where each character is on screen, so pointing at text with a screen
  reader's mouse review doesn't work,
- the order of vertical lines: a screen reader steps through the text in
  reading order, but "next line" means the next paragraph.

## AC-6: motion

At startup Ruqoku reads the desktop's setting and passes it to GPUI's
reduced-motion flag:

- Linux: GNOME's `enable-animations`, or KDE's animation speed of 0, through
  the settings portal.
- macOS: Reduce motion.
- Windows: "Animation effects".

With reduced motion the start screen shows the finished ink circle and seal
immediately. The focus bar's fade and the kit's own transitions are skipped.
Nothing flashes. The caret blink can be turned off in Settings → Editor.

## AC-7: target size

Not met. Most toolbar and inspector controls use the component kit's compact
size, which is 20 × 20 px. They are spaced so that a 24 px circle around each
one doesn't overlap its neighbours, which passes WCAG 2.2's target-size rule
(2.5.8) through its spacing exception. They are still smaller than AC-7's
24 px. Either the compact size goes or AC-7 changes to the WCAG wording. That
is a design decision, and it is open.

## AC-8: scaling

The interface follows the system's display scale, as GPUI does. ctrl+= and
ctrl+- zoom the editor's text from 50% to 300% (ED-23), without changing the
interface around it.

## AC-9: notices

A notice that goes by itself stays while the pointer is over the notices. It
goes a few seconds after the pointer leaves, a key is pressed or the document
changes. A pointer already resting where a notice appears doesn't hold it.
`a_notice_stays_while_the_pointer_is_over_the_notices` tests this.
