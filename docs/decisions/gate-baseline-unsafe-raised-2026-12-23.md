---
status: decided
date: 2026-12-23
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
plans/user-task-entry.md M1 adds usrlib _start: the unsafe extern declaration of the compiler-generated main symbol, the #[unsafe(no_mangle)] export the current nightly requires for it, and the call through it - a program entry point that cannot be expressed in safe Rust. Approved by the plan PR (#245).

- usrlib: 67 -> 70

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
