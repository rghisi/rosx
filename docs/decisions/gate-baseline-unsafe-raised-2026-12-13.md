---
status: decided
date: 2026-12-13
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
The erased scheduler cell accessor (kernel/src/scheduler/mod.rs, active_scheduler::<P>()) casts an erased *mut () slot to *mut KernelCell<ActiveScheduler<P>>: a static cannot name the platform parameter P (E0401) and one static is shared across monomorphizations, so the erasure is the only shape; the invariants live in docs/rationale/erased-scheduler-cell.md. Approved by the maintainer 2026-12-13 as the S4b scheduler-cell erasure rework (plans/static-dispatch-platform-v2-impl.md).

- kernel: 381 -> 382

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
