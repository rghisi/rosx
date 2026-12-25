---
status: decided
date: 2026-12-23
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
plans/user-task-entry.md M2 adds one unsafe transmute per side of the thread-entry ABI: kernel user_thread_wrapper turns the Spawn entry address into fn(usize), and usrlib thread_start turns the function address into fn() - both are addresses the other side produced, unverifiable by the type system. Approved by the plan PR (#245).

- kernel: 375 -> 376
- usrlib: 70 -> 71

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
