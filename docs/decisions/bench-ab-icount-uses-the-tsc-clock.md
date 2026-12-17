---
status: decided
date: 2026-12-16
revisit-when: the bench record grows a sub-millisecond time field (which would reopen the 30–50 ms windows), QEMU changes its icount-to-TSC relation, or a review question needs the judge to resolve regressions below about 1 %
---

## Question

Under TCG with icount, which clock measures the bench sweep's windows: the kernel tick (`Syscall::now`, a 10 ms grid forcing 800–1200 ms windows and a ~9-minute default judge) or the x86 cycle counter, which under `-icount shift=0,sleep=off` advances one tick per counted guest instruction?

## Chosen

The TSC clock, selected by `bench --clock tsc`, sent by the harness only when `ROSX_QEMU_ICOUNT=1` (`plans/bench-ab-wall-time.md` M3, evidence in `plans/bench-ab-wall-time-impl.md`). Windows are 100 ms minimum and 150 ms target; `elapsed_ms` stays the record's integer-millisecond quantity (rounded cycle delta), so the record format, the judge's formulas and the kernel are untouched. The clock exists on x86_64 only; other architectures refuse the flag, and KVM and non-icount TCG never send it because there the counter is host time.

Reasons:

- The default judge drops from 525.7 s to 75.6 s (about 7×) with verdicts at least as good as the tick clock's: A/A reads 46/46 `within floor` with 41/46 `exact`, every residual ≤0.6 % against 1.2–1.3 % floors — the tick clock's own across-boot residual is ≤0.94 % against 1.6–1.9 % floors, and its solo-vs-solo bit-identity was 33/46 (M0). The 300-iteration spin kernel is flagged `above floor` on exactly the same 34 rows in both directions at 21.8–46.0 % against 1.2–1.3 % floors.
- The plan's first-draft windows (30/50 ms) were measured and rejected: the record stores integer milliseconds, a 1 ms rounding bin is 2–3 % of a 30 ms window, and the MIN=30 ms calibration boundary sits in the convergence zone — the A/A run read 33/46 `exact` with residuals up to 2.4 % and floors of 2.4–5.6 %, weakening the judge to catch regressions below ~5 %. At 100/150 ms the same physics gives 1.2–1.3 % floors, as good as the tick clock.
- The plan's viability condition "two TSC boots bit-identical on ≥44/46 rows" does not hold at any window size, because 1 ms bins make rounding flips unavoidable; the maintainer was shown the measured table (30/46 tick, 33/46 at 30/50 ms, 41/46 at 100/150 ms) and chose to keep the TSC clock with the deviation recorded, per the M0 and M2 precedents. Every observed flip lands inside the floor with ≥2× margin, so no verdict depends on the failed wording.

## Alternatives

- TSC clock at the plan's 30/50 ms windows: rejected — fastest judge (27.8 s) but floors widen to 2.4–5.6 %, losing detection of the 2–5 % regressions the tick clock catches.
- Declare phase 3 not viable and execute the plan's M4–M6 fallback on the tick clock: rejected — the fallback lands at ~3–4 minutes, and its own machinery (one rep, fixed iteration table, quick rows) attacks the same costs the TSC clock removes outright.
- A sub-millisecond record field: rejected for now — it would reopen the small windows, but it is a record-format change the plan defers until a consumer needs it.
- Keep the tick clock: rejected — 525.7 s per judge run buys nothing the TSC clock does not deliver at 75.6 s with equal or better residuals.

## Consequences

- Under icount the judge's floor grid step is 1 ms (`record_grid_ms`), not the 10 ms tick step; KVM and non-icount TCG records keep the 10 ms step.
- The `exact`/`changed` column under icount is a lottery at the 1 ms bin: expect a few rows per run to read `changed` at ≤0.6 %; only `above floor`/`within floor` carry verdicts.
- The bench app carries one `unsafe` token (`cycle_counter`, baseline raised with `docs/decisions/gate-baseline-unsafe-raised-2026-12-16.md`); the rationale is `docs/rationale/bench-tsc-cycle-counter.md`.
- x86_32 is unaffected: the flag is refused there, and icount does not cover x86_32 (`docs/todo/x86-32-icount-sweep-budget.md`).
- The M4–M6 fallback milestones of `plans/bench-ab-wall-time.md` are not executed; the plan's own fallback trigger (a failed viability gate) was answered by the measured table and the maintainer's decision recorded above.
