---
status: decided
date: 2026-11-29
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
The PR #198 review asked for an owner-routing debug guard in SlabHeap::deallocate; its Tier 0 membership walk (is_live_payload) and the two unit tests covering it add three unsafe blocks, each minimal and each behind the guard or in test code.

- kernel: 388 -> 391

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
