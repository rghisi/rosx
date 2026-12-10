---
status: decided
date: 2026-12-10
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
P3 locator: scheduler::<P>() erased slot cast (docs/decisions/gate-baseline-unsafe-raised-2026-12-10.md)

- kernel: 381 -> 382

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
