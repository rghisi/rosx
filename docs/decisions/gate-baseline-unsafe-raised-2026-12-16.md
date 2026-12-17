---
status: decided
date: 2026-12-16
revisit-when: the raised counts can be driven back down
---

## Question
Why was the `unsafe` baseline raised?

## Chosen
apps/bench cycle_counter reads the x86 cycle counter once per window under QEMU icount for the TSC bench clock; rdtsc is declared unsafe in the pinned toolchain, ring-3 execution and the 1 ns/instruction relation were verified in the M0 spike, and the rationale docs/rationale/bench-tsc-cycle-counter.md records the invariants

- apps/bench: 4 -> 5

## Alternatives
Fixing the cause so the baseline stays put.

## Consequences
The `unsafe` ratchet now allows the counts above.
