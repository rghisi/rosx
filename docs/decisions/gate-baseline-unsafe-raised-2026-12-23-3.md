---
status: decided
date: 2026-12-23
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
M2 adds the MemoryModel seam: two unsafe fn declarations on the trait (release, destroy), their forwarding bodies in memory/flat's FlatMemory and the kernel test double TestMemoryModel, five migrated call sites (sweep to destroy, free to release), and four unsafe tokens in memory/flat's tests. Every token forwards the BlockStore safety contract already documented in docs/rationale/kernel-slab-heap.md and docs/rationale/group-stamped-program-memory.md; the seam cannot be safe Rust because a model must pass layouts and ownership through to the store without re-deriving its rules.

- kernel: 376 -> 382
- memory/flat: 0 -> 8

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
