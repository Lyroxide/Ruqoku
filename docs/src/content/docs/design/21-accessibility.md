---
title: "21. Accessibility"
---

*Requirements prefixed `AC`. Milestone M5 for the audit; individual items land with their features.*

- **AC-1** Every function is reachable from the keyboard. Focus is always visible. Focus order follows visual order.
- **AC-2** Text and essential icons meet WCAG 2.1 AA contrast in every theme and editor palette.
- **AC-3** Colour is never the only carrier of meaning: labels show their name on hover and in the inspector; comparison marks use underline and strike-through; warnings use a wavy line and a status-bar count.
- **AC-4** Shell controls expose roles, names and states to assistive technology through the component library's accessibility support.
- **AC-5** The manuscript editor exposes itself as a multi-line text field with its text, selection and caret position. Screen-reader navigation of vertical text and spoken ruby are `[Later]` and are tracked as a known limitation.
- **AC-6** Motion respects the system's reduced-motion preference. Nothing flashes.
- **AC-7** Pointer targets are at least 24 × 24 logical pixels.
- **AC-8** The interface and the editor scale with the system's display scaling; editor text scales independently to 300% (ED-23).
- **AC-9** A notice that goes by itself stays once the pointer moves onto the notices, and goes a few seconds after the pointer leaves them, a key is pressed or the document is edited, which covers text from an input method. A pointer that is already resting where a notice appears does not hold it.
