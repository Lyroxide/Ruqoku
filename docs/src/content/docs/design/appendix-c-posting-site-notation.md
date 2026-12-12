---
title: "Appendix C — Posting-site notation"
---

## カクヨム (Kakuyomu)

Confirmed from the site's notation help page on 2026-11-11, and again from the help text supplied by the project owner on 2026-11-12.

| Topic | Rule |
|---|---|
| Ruby with bar | `｜` or half-width bar, base, `《`, ruby, `》`. The base may contain any characters |
| Ruby without bar | `《ruby》` directly after kanji applies to the part before it that consists only of kanji. The ruby may be any text (`彼女《ヒロイン》`) |
| Limits | Base up to 20 characters; ruby up to 50 characters |
| Emphasis dots | `《《text》》` |
| Literal `《` | `｜《` |
| Restrictions | Neither construct may span a line break. Ruby and emphasis dots cannot be applied to the same text. Both work only in the episode body |
| Other notations | These two are the only ones today; the site says more may be added |

Profile behaviour: ruby, Standard emphasis and escapes are written exactly as stored. Emphasis with an explicit mark is rewritten from its stored ruby form to `《《text》》`, or to one ruby per character when "Keep explicit marks when posting" is on (EX-15). The check (EX-3) reports a ruby whose base exceeds 20 characters or whose ruby exceeds 50, and a literal bar directly before emphasis (`｜《《…》》`), which the site is likely to read as an escaped bracket rather than as Ruqoku does (§5.2 rule 2).

## 小説家になろう (Narou)

Confirmed from the site's help text supplied by the project owner on 2026-11-12, except the two rows marked *(verify)*, which that text does not cover.

| Topic | Rule |
|---|---|
| Ruby with bar | `｜` or half-width bar at the start of the base, then `《ruby》` after it: `｜山田太郎《やまだたろう》` |
| Ruby without bar | Allowed only when the base is kanji **and** the ruby is hiragana or katakana; it then applies to the kanji directly before `《》`. This is narrower than カクヨム, where the ruby may be any text |
| Ruby in parentheses | When the base is kanji and the ruby is hiragana or katakana, parentheses work instead of `《》`: `山田太郎(やまだたろう)` is shown as ruby |
| Limits | One phrase of 1 to 10 characters as base; ruby up to 10 characters |
| Symbols | With `&`, `"`, `<` or `>` in it, a ruby may fail to be set even within the limits |
| Where ruby works | Body, foreword (前書き) and afterword (後書き) |
| Emphasis dots | No notation; the help describes ruby only. The convention is one ruby of `・` per character: `｜強《・》｜調《・》` |
| Preventing parenthesis ruby | A bar directly before the parenthesis: `山田太郎｜(やまだたろう)` is shown with its parentheses |
| Literal `《` *(verify)* | The help text gives the bar escape for parentheses only. This document assumes `｜《` works as it does on カクヨム |
| Episode length *(verify)* | Believed to be 200 to 70,000 characters per episode; not covered by the help text supplied |

Profile behaviour:

- Ruby is written canonically, always with the bar, so the kana-only condition on bar-less ruby never matters for ruby Ruqoku writes.
- Each emphasised character is written as `｜字《・》`, with `・` replaced by the project's Narou emphasis character when one is set (EX-13), or by the span's own mark when the span has an explicit mark and "Keep explicit marks when posting" is on (EX-15); whitespace and punctuation inside the span are written plain.
- A literal `（` or `(` that directly follows kanji and encloses only hiragana or katakana, 10 characters or fewer, is written with a bar before it, so the site does not turn it into ruby.
- A literal `《` is written `｜《`, as stored *(verify)*. The case where this matters is a bracketed term directly after kanji whose content is all kana, such as `魔法《ファイアボール》`: without the bar the site shows it as ruby.
- The check reports a ruby whose base or ruby exceeds 10 characters; a ruby with `&`, `"`, `<` or `>` in its base or its ruby text; and text that appears to be outside the episode length limits (an estimate, EX-3).
- Import with the source set to 小説家になろう reverses these rules (EX-14).

## Plain profiles

- **Readings in parentheses:** `base（ruby）`; emphasis dropped; literal `《` written as `《`.
- **No readings:** base text only.
