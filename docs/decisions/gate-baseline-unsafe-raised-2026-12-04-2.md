---
status: decided
date: 2026-12-04
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
FakeUserMemory became a real arena-backed fake (review 4803379124): it no longer forwards to KernelUserMemory, so its own four raw views over the leaked test arena are new unsafe blocks, bounds-checked and test-only

- kernel: 380 -> 384

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
