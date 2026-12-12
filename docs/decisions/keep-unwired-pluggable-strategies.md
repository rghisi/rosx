---
status: decided
date: 2026-12-12
revisit-when: a pluggable strategy or allocator kept unwired for more than one plan cycle with no experiment queued against it
---

# Unwired pluggable strategies may stay in the codebase

## Question

S2 of `plans/static-dispatch-platform-v2.md` deletes the scheduler factory; afterwards `FifoStrategy` has no production caller. The repo rule deletes a production API with no caller. Should `FifoStrategy` be deleted?

## Chosen

No. The maintainer decided on 2026-12-12: pluggable algorithms kept as future options for experimentation are allowed to stay in the codebase even when they are not wired or used. `FifoStrategy` stays; memory allocators and similar pluggable pieces follow the same rule. This record is the maintainer's approval for that exception to the no-test-only-production-surface rule.

## Alternatives

- Delete `FifoStrategy` with the factory; git history keeps it. Rejected: the maintainer wants the experiment option present.

## Consequences

`FifoStrategy` keeps its unit tests and a scheduler test that constructs it, so it stays compile-verified against the `SchedulingAlgorithm` treaty. A future wiring (for example the `docs/todo/runtime-scheduler-selection-layer.md` option) can select it without re-landing the type.