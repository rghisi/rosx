# bench-ab wall time — cut the icount judge from about 50 minutes to a few

> **Status:** planned (2026-12-15). Written against `main@af42d8d`. Nothing in this plan is built yet.
> **Origin:** PR #224 (`Replace KConfig with the Platform trait`) judged its change with `cargo xtask bench-ab`, whose default icount judge boots 6 times at about 8.3 min each. The maintainer asked for a drastic cut that keeps the judge's accuracy.
> **Evidence base:** `xtask/src/bench_ab.rs`, `apps/bench/src/windows.rs`, `apps/bench/src/main.rs`, `tests-integration/tests/bench_baseline.rs`, `tests-integration/src/qemu.rs`, `docs/decisions/bench-performance-authority.md`, `docs/decisions/bench-ab-icount-is-the-default-judge.md`, `plans/measurement-harness-impl.md` (M4 and the spin-kernel runs), `docs/architecture/boot-media-and-harness.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and `docs/architecture/boot-media-and-harness.md` first. Every milestone gate needs QEMU (`qemu-system-x86_64`), mtools and a built release kernel; the planning session had none, so no number below was measured by the author.

## Goal

A. **Phase 1 — parallel boots.** `bench-ab` boots the A and B kernels of a round concurrently.
B. **Phase 2 — one round under icount.** Under icount the default is 1 round per kernel (2 boots in all, concurrent). KVM keeps at least 3 rounds.
C. **Phase 3 — TSC timing under icount.** The bench app times its windows with the TSC when the run is icount, so windows shrink from 800–1200 ms to about 30–50 ms of virtual time.
D. **Fallback, only if the viability gate at the end of M3 fails:** one timed rep under icount, fixed iteration counts with no calibration, and a `--quick` row set.

Target: the default `bench-ab` takes about 8 min after M2 and about 1–2 min after M3 (estimates, not measurements; M0 records the real baseline).

Unchanged: kernel code, ABI, `system/`, `protocol/*`, the 486 floor, x86_32 (still not covered by icount, `docs/todo/x86-32-icount-sweep-budget.md`), the KVM protocol (3+ rounds, tick clock, best-of-3). New `unsafe` tokens: none expected; M0 settles whether `_rdtsc` needs one (see Unverified).

## Today

- `xtask/src/bench_ab.rs`: `bench_ab_command` loops `rounds` (default `DEFAULT_ROUNDS = 3`, minimum 2) and runs `run_bench_round` twice per round, one after the other, alternating order. Each call is a nested `cargo test -p tests-integration --test bench_baseline -- --ignored` with `ROSX_KERNEL_ELF`, `ROSX_QEMU_ACCEL`, `ROSX_QEMU_ICOUNT=1`, `BENCH_RECORD=1`, `BENCH_RAW=1` and `BENCH_RECORD_DIR`. Each call must yield exactly one new record in the shared records directory; the judge finds it by name-set difference before and after (`record_names`, `new_record_names`).
- Default icount judge = 3 rounds × 2 kernels = 6 boots × about 8.3 min ≈ 50 min (`docs/decisions/bench-performance-authority.md`: 8 min 23 s and 8 min 12 s; judge proof: about 8.3 min each).
- `apps/bench/src/windows.rs`: per row, `calibrate` (from 64 iterations, until a window of at least `MIN_WINDOW_MS = 800`, target `TARGET_WINDOW_MS = 1200`, cap `MAX_ITERATIONS = 64_000_000`), `warm_up` (a quarter of the iterations), then `MEASURE_REPS = 3` timed windows reporting best-of-3. Time is `Syscall::now()` in milliseconds from the 10 ms guest tick.
- `apps/bench/src/main.rs`: the default sweep is four benchmarks (`alloc`, `alloc_cached`, `alloc_churn`, `yield`), 46 rows. Arguments after the program name select benchmarks.
- `tests-integration/tests/bench_baseline.rs`: `SWEEP_BUDGET` is 600 s of wall time for one whole sweep; `BOOT_BUDGET` is 90 s.
- `tests-integration/src/qemu.rs`: each `QemuSession` owns a `tempfile::TempDir` (its own boot-disk copy and monitor socket), so two sessions share no host path.
- Under `-icount shift=0,sleep=off` virtual time is one nanosecond per counted guest instruction; 46 of 46 rows were bit-identical across two boots and the residual across six boots is at most 0.5 % on 12 rows, the tick-grid phase (`bench-performance-authority.md`).
- Floor: `floor_pct` adds the quantization of both sides to the wider spread across rounds; the verdict words are `above floor`, `within floor`, `inconclusive`; the window is valid when pure-user `alloc_cached` controls (size ≤ 2048) drift at most 3 %.
- **Unverified:** that two concurrent TCG boots both finish inside `SWEEP_BUDGET` on a 4-core host. M0 measures it.
- **Unverified:** that ring-3 `rdtsc` is permitted in the kernel's user mode. M0 settles it by running it.
- **Unverified:** that the TSC under `-icount shift=0` advances with the virtual clock at 1 ns per instruction, and is bit-identical across boots. M0 settles it.
- **Unverified:** that `core::arch::x86_64::_rdtsc` is a safe function on the pinned nightly. If it needs `unsafe`, phase 3 stops at M3 and the `record-unsafe-or-baseline-raise` skill decides whether a decision record is warranted; this plan does not raise a baseline on its own.
- **Unverified:** the real wall time of one boot split between boot, calibration, warm-up and timed reps. M0 measures it from a `BENCH_RAW=1` capture.

## Design

- **Concurrency (M1).** `run_bench_round` is split into spawning and collecting. The round starts A and B together, each with its own `BENCH_RECORD_DIR` (a per-label subdirectory of `target/bench-ab-records/`), so the "exactly one new record" check stays per kernel and cannot race. Output of each child is captured, as today. Failure of either child fails the round with that child's output. The judge, not host load, decides every verdict, which is sound only under icount: concurrent boots are used under icount only. Under KVM the boots stay sequential, because host contention changes real-time rows. Domain knowledge stays with the subsystem: no kernel or harness-facing ABI changes.
- **One round (M2).** `--rounds` defaults to 1 under icount and 3 under KVM. `--rounds 1` is accepted under icount only. With one sample per side the spread term is 0 and the floor is the quantization term alone, so the three verdict words keep their meaning; the `exact`/`changed` column is unchanged. KVM and non-icount TCG keep the minimum of 2 and the alternating order. A decision record, `docs/decisions/bench-ab-icount-runs-one-round.md` (status `decided` at the end of M2 once its gate passes), carries the reason and the revisit trigger.
- **TSC timing (M3).** `apps/bench/src/windows.rs` gains a clock chosen at the start of the sweep: the tick clock (default, today's behaviour) or the TSC clock. The harness selects the TSC clock by an argument to `bench` (for example `bench --clock tsc`), not by a kernel change, so the kernel and the ABI do not change and `Syscall::now()` stays the only clock the kernel offers. Under the TSC clock the windows are `MIN_WINDOW` ≈ 30 ms and `TARGET_WINDOW` ≈ 50 ms of TSC time, the cycle counter is converted to the same `elapsed_ms`-compatible quantity the record format already stores (record format unchanged; M0 decides the unit conversion from the measured TSC-to-instruction ratio, and the record header gains no field unless M0 shows one is needed). `bench_baseline.rs` and `bench-ab` pass the argument only when `ROSX_QEMU_ICOUNT=1`. Under icount only: on KVM or plain TCG the TSC is host time and not deterministic.
- **Viability gate for phase 3 (end of M3).** Phase 3 is viable only if all three hold: (1) the three M0 spike claims are confirmed; (2) two icount boots of the same kernel with the TSC clock are bit-identical on at least 44 of the 46 rows; (3) the spin-injected kernel (see M2's gate) is flagged on the same rows and in the same direction as under the tick clock. If any fails, record the evidence in the impl log and execute M4 to M6; M3's code is removed or left behind a flag, whichever the failure shows is cleaner, and the decision is recorded.
- **Fallback (M4 to M6).** One timed rep under icount (M4); fixed iteration counts passed as arguments or read from a table in the bench app, no calibration, under icount only (M5); a `--quick` row set chosen by code-path class from the recorded 46-row table (M6).
- Principles: the harness measures, the kernel is untouched; test code follows production rules (no comments, no `#[allow]`); any new `unsafe` is recorded per `AGENTS.md`.

## Milestones

### M0 — baseline and the viability spike

No product code. Everything here goes in the impl log.
1. Record the baseline: `cargo xtask build x86_64`, one default icount boot with `BENCH_RAW=1` and its wall time; split the time per row into calibrate, warm-up and reps from the raw `iterations=` and `elapsed_ms=` lines.
2. Settle the Unverified claims about concurrency: run two icount `bench_baseline` boots at once on this host; record both wall times and whether either exceeds `SWEEP_BUDGET`; confirm both records are bit-identical with a solo run on at least 44 of 46 rows.
3. Settle the TSC claims with a throwaway local app or patch that is not committed: ring-3 `rdtsc` runs; its delta over a known loop under icount equals the loop's instruction count to within the counted-instruction rules; two boots give the identical delta; `_rdtsc` is safe or needs `unsafe` on the pinned nightly.
4. Write the verdict for each claim into the impl log. If the TSC claims fail, M3 is dropped and M4 to M6 become the plan; record that and continue.

Gate: `cargo xtask check` green; the impl log holds the baseline wall time, the per-row time split, the concurrency result and the TSC verdict. No file other than `plans/` and `docs/` changes.

### M1 — phase 1: concurrent boots under icount

Change `xtask/src/bench_ab.rs`: split `run_bench_round`, per-label record directories, concurrent start of A and B in each round when icount is on. Unit tests for the pure parts (the per-label directory names, the single-new-record check). Update `docs/architecture/boot-media-and-harness.md` and the `~9 min` message.

Gate: `cargo xtask check`; `cargo xtask bench-ab --rounds 2 target/rosx/release/rosx target/rosx/release/rosx` exits 0 with 46/46 `within floor`, window valid; wall time at most 60 % of the sequential baseline from M0; both children inside `SWEEP_BUDGET`.

### M2 — phase 2: one round under icount

Change `bench_ab.rs`: the rounds default and minimum per accelerator and icount as in Design; unit tests; the decision record; update `boot-media-and-harness.md`, `docs/decisions/bench-ab-icount-is-the-default-judge.md` (the "about 9 minutes" consequence) and the `bench-ab` usage text.

Gate: `cargo xtask check`; unit tests for the defaults and the minimum; the A/A run `cargo xtask bench-ab main main` (one round, default flags) exits 0, 46/46 `within floor`, window valid; the spin-injected kernel from `plans/measurement-harness-impl.md` (the 300-iteration spin, run C) is still `above floor` on at least the 34 rows it flagged with two rounds and the two unaffected pure-slab control rows read `exact`; wall time about 8 min.

### M3 — phase 3: TSC timing under icount (and the viability gate)

Change `apps/bench/src/windows.rs` and `main.rs` for the clock argument; `bench_baseline.rs` and `bench_ab.rs` pass it under icount; docs updated. Apply the unsafe rules from M0's verdict. Evaluate the viability gate.

Gate: `cargo xtask check`; the three viability conditions with their evidence in the impl log; if met, `bench-ab` default wall time recorded (target 1–2 min) and the decision record `bench-ab-icount-uses-the-tsc-clock.md` written; if not met, the verdict "not viable" and its evidence are recorded and M4 starts.

### M4 — fallback phase 3: one timed rep under icount

Only if the gate in M3 failed. `MEASURE_REPS` becomes 1 under icount, selected by a bench argument as in M3.

Gate: `cargo xtask check`; A/A run clean; spin-kernel run flags the same rows as M2's gate; per-boot wall time recorded.

### M5 — fallback phase 4: no calibration under icount

Fixed iteration counts per row, recorded from a calibrated run and committed with their regeneration command; the bench app uses them under icount only.

Gate: `cargo xtask check`; A/A run clean; spin-kernel run as in M4; a note in the impl log on what makes the table stale.

### M6 — fallback phase 5: `--quick` row set

A `--quick` flag selects one row per code-path class chosen from the recorded 46-row table, plus the controls and `yield`; the full sweep stays the default.

Gate: `cargo xtask check`; the quick set's verdicts agree with the full sweep's on the A/A run and the spin-kernel run; wall time recorded.

### V — merge evidence

`cargo xtask verify` through the `xtask-verify` skill, on the final head, plus the before and after wall times of the default `bench-ab` from the M0 baseline and the final A/A and spin-kernel runs.

## Out of scope

- x86_32 icount runs: `docs/todo/x86-32-icount-sweep-budget.md`.
- The `rep`-prefixed string counting check: `docs/todo/icount-rep-string-counting.md`.
- A two-tier screen (quick first, full only when flagged): `docs/todo/bench-ab-two-tier-screen.md`.
- Cutting the KVM protocol: it stays at 3+ rounds.
