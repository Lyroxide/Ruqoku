---
title: "Appendix A — Line-breaking character classes"
---

These classes tailor the Unicode line-breaking algorithm (TY-6 to TY-10). "Strict only" entries apply when the strictness setting is Strict.

| Class | Characters |
|---|---|
| **Line-start prohibited** (行頭禁則) — closing brackets | `）` `〕` `］` `｝` `〉` `》` `」` `』` `】` `〙` `〗` `〟` `’` `”` `｠` `»` `)` `]` `}` |
| — full stops and commas | `、` `。` `，` `．` `,` `.` |
| — middle dots, colons | `・` `：` `；` `:` `;` |
| — exclamation and question | `！` `？` `‼` `⁇` `⁈` `⁉` `!` `?` |
| — iteration marks | `々` `〻` `ゝ` `ゞ` `ヽ` `ヾ` |
| — prolonged sound mark (strict only) | `ー` |
| — small kana (strict only) | `ぁ` `ぃ` `ぅ` `ぇ` `ぉ` `っ` `ゃ` `ゅ` `ょ` `ゎ` `ゕ` `ゖ` `ァ` `ィ` `ゥ` `ェ` `ォ` `ッ` `ャ` `ュ` `ョ` `ヮ` `ヵ` `ヶ` and U+31F0–U+31FF |
| **Line-end prohibited** (行末禁則) — opening brackets | `（` `〔` `［` `｛` `〈` `《` `「` `『` `【` `〘` `〖` `〝` `‘` `“` `｟` `«` `(` `[` `{` |
| **Inseparable** (分離禁止) | Two or more consecutive `…`, `‥`, `―`, `—` |
| **Hanging** (ぶら下げ) | `、` `。` `，` `．` |
| **Kanji** (for RB-3 and bar-less ruby, §5.2 rule 5) | Characters with Unicode script Han, plus `〆` and `ヶ` *(verify against posting-site behaviour)* |
