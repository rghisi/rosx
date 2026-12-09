---
status: decided
date: 2026-12-09
revisit-when: the raised counts can be driven back down
---

## Question
Why does the `unsafe` baseline of the `kernel` crate rise from 371 to 382?

## Chosen
The baseline rises because five tests call the unsafe `GlobalAlloc` and `ForGroupMemory` entry points (`alloc`, `dealloc`, `realloc`, `free_owned`, `sweep_group`) in `kernel/src/memory/memory_manager.rs`. The maintainer approved the raise in the review of PR #214: a test that needs `unsafe` is better than no test.

- kernel: 371 -> 382

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
