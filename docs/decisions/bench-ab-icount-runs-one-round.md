---
status: decided
date: 2026-12-16
revisit-when: a review question needs the within-kernel spread term to judge a row, or one icount sample per side is shown to hide a regression that two rounds would have caught
---

## Question

How many rounds does the default `cargo xtask bench-ab` judge run per kernel when the run is TCG with icount: the three rounds the KVM protocol uses, or one?

## Chosen

One round: two boots in all, A and B concurrently (`plans/bench-ab-wall-time.md`, M1 and M2; evidence in `plans/bench-ab-wall-time-impl.md`). `--rounds` defaults to 1 under icount and 3 under KVM and non-icount TCG; `--rounds 1` is refused outside icount, which keeps its minimum of 2 and the alternating order.

Reasons:

- Under `-icount shift=0,sleep=off` a row is a deterministic function of the guest's executed instructions: two boots of the same kernel gave 46/46 bit-identical rows, and the residual across six boots is at most one or two tick-grid steps, inside the floor (`docs/decisions/bench-performance-authority.md`). A second and third sample of the same deterministic quantity buy no information the floor does not already carry.
- With one sample per side the spread term is 0 and the floor is the two quantization terms alone; the verdict words keep their meaning and the `exact`/`changed` column is unchanged.
- The M2 gate proves the single round still discriminates: the A/A run reads 46/46 `within floor` with the window valid, and the 300-iteration spin kernel of run C (`plans/measurement-harness-impl.md`) stays `above floor` on all 34 rows it touches, by at least 22.5 % against floors of 1.6–1.9 %, with the 12 untouched rows `within floor` at 0.9 % drift or less.
- Wall time: the default judge run drops from about 50 minutes (3 sequential rounds) to about 9 (one concurrent round), measured on the 4-core host of the plan's M0; M3's TSC clock later cut the same one-round run to about 1.3 minutes (`docs/decisions/bench-ab-icount-uses-the-tsc-clock.md`).

## Alternatives

- Keep three rounds under icount: rejected — about 27 minutes even with M1's concurrency, for samples of a deterministic quantity.
- Two rounds under icount: rejected — still about 18 minutes; the spread term it would feed is 0-information under determinism.
- One round everywhere including KVM: rejected — KVM rows carry real-time noise, the spread term is the floor's main ingredient there, and the KVM protocol stays at 3+ rounds.

## Consequences

- The default icount verdict carries no spread term; a row's floor is one 10 ms tick step of each side's best window.
- `--rounds 1` outside icount fails with a message naming the alternating order; `--rounds 0` fails in every mode.
- The spin proof and the A/A proof name the head and the record files in `plans/bench-ab-wall-time-impl.md`; a future change to the rounds policy re-runs that gate.
