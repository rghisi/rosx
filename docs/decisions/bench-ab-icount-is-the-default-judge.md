---
status: decided
date: 2026-12-14
revisit-when: icount rows disagree with a KVM or real-hardware measurement on a change that the judge called exact, or the x86_32 icount run fits the sweep budget and shows a different default is needed there
---

## Question

Which mode does `cargo xtask bench-ab` run when the caller names none: KVM real timing, or TCG with `-icount shift=0,sleep=off`?

## Chosen

TCG with icount is the default. An unset `--accel` and an unset `ROSX_QEMU_ACCEL` resolve to `tcg` with icount on. `--no-icount` runs TCG without icount. `--accel kvm` (or `ROSX_QEMU_ACCEL=kvm`) runs the real-timing mode with icount off, and `--icount` with KVM stays refused.

Reasons, all from earlier records:

- icount rows are a deterministic function of the executed instructions: 46 of 46 rows bit-identical across two boots, at most 0.5% residual across six (`docs/decisions/bench-performance-authority.md`). A busy host cannot change a virtual-time row.
- The KVM judge has floors of 2–5% and noisy rows. The M2 evidence of PR #220 (`plans/release-profile-size-ab-impl.md`, on that branch, not yet merged) shows the KVM `yield` row reading +43.6% with a 21.1% floor, while icount read 8.9%.
- TCG wall time without icount is rejected by measurement (2–6% variance), and it can mislead through host-side layout effects (PR #216 review rounds).

## Alternatives

- Keep KVM as the default: rejected, because the floor hides sub-5% effects and the host load changes the result.
- Make icount the only mode: rejected, because icount assigns the same cost to every instruction. It cannot see cache, branch, memory-latency or code-layout effects, so KVM stays the real-timing column on x86_64.

## Consequences

- An icount verdict is an instruction-path verdict. A claim about speed on real hardware stays "not verified" until a run on real hardware or on the KVM judge supports it.
- A default icount judge run is one round of two concurrent boots (`docs/decisions/bench-ab-icount-runs-one-round.md`, evidence in `plans/bench-ab-wall-time-impl.md`); with the TSC bench clock (`docs/decisions/bench-ab-icount-uses-the-tsc-clock.md`) the round costs about 1.3 minutes of wall clock, against about 9 minutes on the tick clock and about 5 for a KVM boot. The host wall clock still limits each boot: the harness sweep budget is 600 s of real time.
- x86_32 is not covered here. Its icount run exceeded the sweep budget on the 486 guest, and `--arch` lives in PR #220 (`docs/todo/x86-32-icount-sweep-budget.md`).
- How the TCG icount counter counts `rep`-prefixed string instructions is unverified (`docs/todo/icount-rep-string-counting.md`). Profile or codegen A/B comparisons that change `rep stos` use wait for that check.
