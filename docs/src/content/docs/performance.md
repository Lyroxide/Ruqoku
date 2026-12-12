---
title: Performance
description: The performance budgets of the design, measured for Ruqoku 0.1.
---

These are the budgets from the design's §20.11, measured for the 0.1 release on
a Ryzen 5 3600 desktop with a GTX 1650 Super, on Linux. That machine is faster
than the spec's reference laptop, so a number well under its budget is the
only reassurance it gives. The benches are in the repository and run on any
machine (see [CONTRIBUTING.md](https://github.com/Lyroxide/Ruqoku/blob/main/CONTRIBUTING.md)).

| Measure | Budget | 0.1 | How |
|---|---|---|---|
| Key press to painted frame, long paragraph | p95 ≤ 16 ms | p95 9.4–9.8 ms | `cargo bench -p ruqoku-text` |
| First layout with cold caches | ≤ 50 ms | 0.6 ms | same |
| Open a 20,000-character document | ≤ 100 ms | 1.3 ms | same |
| Switch writing mode | ≤ 150 ms | about 5.5 ms | same |
| Project search over 1,000,000 characters | first ≤ 100 ms, all ≤ 500 ms | first ≤ 49 ms, all ≤ 53 ms | `cargo bench -p ruqoku-core` |
| Scrolling the Continuous view over 1,000,000 characters | no frame above 33 ms | p95 about 3.4 ms, worst 13.4 ms | `cargo bench -p ruqoku-editor --bench continuous` |
| Launch to start screen | ≤ 1.0 s | 761 ms cold, 282–333 ms warm | the installed release build, timed to its first window |
| Open a 1,000,000-character project of 2,000 items | ≤ 1.5 s | window after 363 ms | same, with a generated project |
| Memory | ≤ 400 MB | 242 MB at the start screen, 271 MB with that project open | resident set size |

Not measured for 0.1: composition updates on their own (they take the typing
path above), tree, cards and outline frame times with 2,000 items, and idle
CPU.
