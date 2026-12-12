---
status: open
date: 2026-12-12
revisit-when: a step's bench-ab verdict misses the budget, or the maintainer reopens the numbers before S1 starts
---

# Performance budget for the static dispatch refactor

## Question

`plans/static-dispatch-platform-v2.md` replaces boot-time `dyn` injection with compile-time wiring. What performance cost prices "acceptable" for that design, and what stops a step that exceeds it?

## Chosen

The plan's Budget, as written (proposed defaults; the maintainer deferred confirmation until after the M0 measurements):

- Per step: no kernel-entry row (`yield`, `alloc`, `alloc_cached` ≥ 4097) worse than `max(A/A floor, 3 %)`; release `.text` growth ≤ 1.5 % on either arch.
- Cumulative at V: kernel-entry rows ≤ 5 % worse than the M0 baseline; `.text` ≤ +5 % on either arch.
- A step that misses its limit does not start the next step: bisect into smaller commits, apply the plan's inline policy, re-measure, then the maintainer decides — accept as the price of the design, or change the design. The agent never decides this alone.
- A gain above floor is recorded and not required.

Measurement authority (settled by `plans/measurement-harness.md`, decision `bench-performance-authority`): icount guest-instruction counts where deterministic, KVM medians of ≥ 3 alternating boots per kernel against the A/A floor; TCG wall time never judges.

## Measured floor at the M0 head

`cargo xtask bench-ab --accel kvm --rounds 3 target/rosx/release/rosx target/rosx/release/rosx` at `cb25189` (kernel code identical to `main@d4d6b8c`), 2026-12-12, records in `target/bench-ab-records/`:

- **All 46 rows `within floor`**, window valid (controls drift 0.1 % across 10 control rows), exit 0.
- Per-row floors 2.4–4.6 %; the kernel-entry rows sit at 2.6–4.6 % (`yield` 3.5 %). The effective per-step limit is therefore `max(floor, 3 %)` ≈ 3–4.6 % per row on this host.

The maintainer was asked at M0 and chose to defer confirmation until after these measurements; the numbers above are the plan's proposal, unchanged, and **S1 does not start until the maintainer confirms or changes them**.

## Alternatives

- Looser limits (the PR #216 TCG-era ±12 % floor): rejected — the KVM floor measured here is 2.4–4.6 %, and a budget priced at the old noise would let a real regression through.
- Tighter limits (per-row 3 % flat): rejected — the floor itself reaches 4.6 % on some rows; a limit below the floor accuses noise.

## Consequences

Every step's gate records its `bench-ab` verdict words and `.text` deltas against these numbers in the plan's impl log and the PR description. Reopening the budget is a maintainer call.