---
status: decided
date: 2026-12-09
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
five unsafe entry-point mask-window tests in kernel/src/memory/memory_manager.rs (alloc, dealloc, realloc, free_owned, sweep_group; maintainer-approved in PR #214 review)

- kernel: 371 -> 385

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
