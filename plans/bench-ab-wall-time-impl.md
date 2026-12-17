# bench-ab wall time — implementation evidence log

Parent document: `plans/bench-ab-wall-time.md`. Base: `main@af42d8d`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- The baseline wall time was measured with the test binary pre-built (`cargo test --no-run` first), so the measured seconds are boot+sweep and exclude cargo's compile step. The plan asks for "one default icount boot ... and its wall time"; the compile step is not part of a boot.
- The concurrent runs each got their own `BENCH_RECORD_DIR` (a subdirectory per label), matching the M1 design in the plan, so the per-kernel "exactly one new record" check cannot race and same-second record filenames cannot collide.
- The TSC spike's workload loop needed `core::hint::black_box(0)` folded into the accumulated term: a release build eliminates a pure `wrapping_mul`/`wrapping_add` series outright (mod-2^64 is a ring; LLVM closed the form — verified on the host with the same rustc). The first spike run measured the dead loop. The spike is throwaway; the fact is recorded here for M3.
- The plan's M0 step-2 guard ("each concurrent record bit-identical with a solo run on at least 44 of 46 rows") FAILED as written (31/46 and 29/46), and its premise — that independent boots are ≥44/46 bit-identical — does not hold on this host: two solo runs agree on 33/46. The maintainer was asked and chose to keep the plan text as-is; the evidence and its reading live in this log. The M1 and M2 gates judge "within floor", not bit-identity, so nothing downstream depends on the failed wording.
- The plan's M2 gate sub-condition "the two unaffected pure-slab control rows read `exact`" FAILED as written: `alloc_cached` 64 and 256 read `within floor changed` — a 0.3 % shift, one tick-grid step against 1.6–1.9 % floors — the same boot-phase lottery as M0's guard. The maintainer was asked and chose record-and-proceed (the M0 precedent); the plan text stays. The gate's substance passed on its own terms and is recorded below.

## Milestones

### M0 — pin the behaviour

No product code changed; the only committed file is this log. Host facts from the v6 record header: Linux, host=dev, 4 cores, Intel Core i5-8500 @ 3.00GHz, 7.5 GB RAM, /dev/kvm usable (runs pinned to `ROSX_QEMU_ACCEL=tcg`), QEMU 10.2.1, toolchain nightly-2026-10-03 (rustc 1.101.0-nightly 0abfedbc7). Kernel: `target/rosx/release/rosx` from `cargo xtask build x86_64` at b408795.

#### 1. Baseline: one default icount boot, solo

The test binary was pre-built, then:

    ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=<abs>/target/rosx/release/rosx \
    ROSX_QEMU_ACCEL=tcg ROSX_QEMU_ICOUNT=1 BENCH_RECORD=1 BENCH_RAW=1 \
    BENCH_RECORD_DIR=/tmp/opencode/m0-records \
    cargo test -p tests-integration --test bench_baseline -- --ignored --test-threads=1 --nocapture

Result: exit 0, 46/46 rows, record `bench-x86_64-20261215-225016.txt`. Wall **539.23 s** (the test itself 538.61 s) = 8 min 59 s — the "~8.3 min" of `docs/decisions/bench-performance-authority.md` reproduces on this host.

Per-row split of the 46 rows (reps exact from the raw `rep=` lines; warm-up and calibration derived from the `windows.rs` algorithm at each row's measured rate — estimates, flagged as such):

| part | virtual ms | share of sweep |
|---|---|---|
| 3 timed reps (exact) | 165,860 | 65 % |
| warm-up, iters/4 (est.) | 13,790 | 5 % |
| calibration, simulated (est.) | 74,630 | 29 % |
| sweep total | ~254,300 | ~4.2 min virtual |

The sweep's wall/virtual ratio is ~2.1 (539 s wall against ~254 s virtual, boot included). The ratio is workload-dependent: the spike's pure arithmetic ran at ~1 G guest-instructions per wall second against the sweep's ~0.5 G. Boot+shell is ~1.4 s wall (the first, loop-eliminated spike run measured the whole test at 1.45 s). The 9 minutes is essentially all bench sweep: reps dominate at 65 %, calibration next at 29 % — the two things M3's 30–50 ms windows shrink ~25×, and M1/M2 cut the boot count.

#### 2. Concurrency: two icount boots at once

Two `cargo test` bench_baseline runs started simultaneously (same kernel, default icount flags, per-label record dirs), each under `/usr/bin/time`:

| run | wall s | test s | exit |
|---|---|---|---|
| c1 | 516.30 | 516.17 | 0 |
| c2 | 515.38 | 515.25 | 0 |

- **SWEEP_BUDGET claim confirmed:** both runs are inside the 600 s budget, and neither was slower than the solo 539 s (they were slightly faster — host state, not a concurrency effect). On this 4-core host two icount TCG boots do not contend.
- Cargo printed "Blocking waiting for file lock" lines at startup, but the waits were negligible (wall − test ≈ 0.1 s each): the two test phases ran truly concurrently. `cargo test` does not serialize the test run itself; M1 can spawn two `cargo test` children per round.
- Determinism, pairwise on `ops_per_sec` per row (four full-sweep boots: solo, solo2, c1, c2):

| pair | bit-identical | max residual |
|---|---|---|
| c1 vs c2 (concurrent pair) | **44/46** | −0.24 % |
| solo vs c1 | 31/46 | +0.94 % |
| solo vs c2 | 29/46 | +0.94 % |
| solo vs solo2 | 33/46 | +0.94 % |
| solo2 vs c1 | 30/46 | +0.94 % |
| solo2 vs c2 | 32/46 | +0.94 % |

- The differing rows are the documented tick-grid phase residual (`docs/decisions/bench-performance-authority.md`: at most 0.5 % across six boots; today up to 0.94 %, on 13–17 of 46 rows per pair). The residual is a per-boot lottery of the tick phase and calibration's iteration choice, not a concurrency effect: two solo runs disagree with each other (33/46) exactly as a solo run disagrees with the concurrent pair (29–31/46), and the two concurrent boots — launched simultaneously under symmetric host conditions — agree with each other on 44/46.
- **The plan's literal guard (each concurrent record ≥44/46 bit-identical with a solo run) fails: 31 and 29.** The guard's premise is host- and day-dependent and does not hold here. The judge absorbs the observed residual with room: the floor on these windows is spread + one 10 ms tick step of each side (≥ ~2 %), every observed delta is ≤0.94 %. The maintainer chose to keep the plan text as-is; this entry is the record.
- A second solo boot (solo2, same flags as the first) was run solely to discriminate "concurrency shifts the phase" from "host-timing lottery"; its wall time was 557.66 s, exit 0.

#### 3. TSC spike (throwaway, not committed)

Design: a temporary `tscspike` benchmark in the bench app (registered outside the default sweep) measuring, per attempt, `Syscall::now()` and `_rdtsc` around a 100M-iteration `wrapping_mul`/`wrapping_add` accumulation; driven by a temporary ignored integration test that boots, sends `bench tscspike` and captures the output. Both files were removed and `main.rs` restored before the gate; the tree is clean.

First run: the loop was **eliminated by the release optimizer** — `tsc_delta=6`, `tick_delta_ms=0`, the printed `sink` equalled the closed-form true sum, and the host rustc reproduced the elimination in 0.001 s. Two facts came out of the failure anyway: ring-3 `rdtsc` executes without trapping, and a spike workload must be proven to run (non-zero elapsed on both clocks) before its numbers mean anything.

Second design with `black_box(0)` folded into the accumulated term (loop proven live on the host first): two boots, two attempts each, every window ~1.2 G instructions:

| boot | attempt | tsc_delta | tick_delta_ms | sink |
|---|---|---|---|---|
| 1 | 1 | 1,200,039,531 | 1200 | 12511683876411554432 |
| 1 | 2 | 1,200,038,025 | 1200 | 12511683876411554432 |
| 2 | 1 | 1,200,046,798 | 1200 | 12511683876411554432 |
| 2 | 2 | 1,200,038,025 | 1200 | 12511683876411554432 |

Verdicts on the Unverified claims:

- **Ring-3 `rdtsc` is permitted:** confirmed — the app ran and printed in all boots, no trap.
- **The TSC advances with the virtual clock at 1 ns per counted instruction:** confirmed — `tsc_delta / 1e6` lands within one tick step (10 ms) of `tick_delta_ms` in 4/4 windows, and the magnitude excludes both alternatives (a host-rate TSC would read ~2500× larger over the same ~2.8 s wall; a frozen TSC would read 0). The tick clock measures virtual ms, which under `-icount shift=0` is by definition the counted-instruction count, so the TSC delta equals the loop's instruction count to within the counted-instruction rules.
- **Bit-identical across boots:** not strictly. The four deltas span 8,773 of ~1.2e9 (0.0007 %) — timer-IRQ work landing in the window at a phase-dependent count (one attempt pair is bit-identical across boots, the other differs by 7,267). The residual is four orders of magnitude below the tick clock's 0.5–0.94 %; after M3's conversion to the record's integer-ms quantity, deltas of 0.0007 % of a 30–50 ms window (≤ ~350 ns) round identically except within ~0.03 % of a rounding boundary. The M3 viability gate (44/46 rows bit-identical across boots) is the judge; this spike says it should pass with margin.
- **`_rdtsc` safety:** settled from the pinned toolchain source, not by running — `library/stdarch/crates/core_arch/src/x86/rdtsc.rs` in nightly-2026-10-03 declares `pub unsafe fn _rdtsc() -> u64`. M3 needs one `unsafe` token, recorded per `record-unsafe-or-baseline-raise` when it lands. The plan's fallback ("phase 3 stops at M3 if it needs unsafe") is about the decision record, not about dropping the phase; the phase proceeds.

#### Gate

`bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check` → **PASS**, exit=0, head=b408795937d3, 88 s (log `target/suite-logs/m0-check.log`). The gate ran on the clean tree at b408795; the commit that carries this entry changes `plans/` only, which no check stage reads. No file other than `plans/` and `docs/` is changed by M0 — confirmed by `git status`.

### M1 — phase 1: concurrent boots under icount

#### Edits

- `xtask/src/bench_ab.rs`: `run_bench_round` split into `spawn_bench_round` (builds the child command, snapshots the record-name set) and `wait_bench_round` (waits, checks, parses), plus `absorb` for the sample merge. Each kernel records into its own per-label subdirectory of `target/bench-ab-records/` (`records_dir_for`), so the per-kernel "exactly one new record" check (`single_new_record`) stays per kernel and cannot race, and same-second record filenames cannot collide. Under icount a round spawns A and B together and waits for both; if one child fails, the sibling is killed before the exit so no orphan QEMU survives. Under KVM and non-icount TCG the boots stay sequential with the order flipping each round, because host contention changes real-time rows. The round messages carry the time estimates: "~9 min per round" for a concurrent icount round, "~5 min each" for sequential. Two new unit tests cover the pure parts (the per-label directory names, the single-new-record check); 18 bench_ab tests pass.
- `docs/architecture/boot-media-and-harness.md`: the judge paragraph now states the concurrency rule (concurrent under icount, sequential under KVM), the per-label record directories and why the name-set-difference check stays per kernel.

#### Deviation during the milestone

The first spawn/collect version used `cmd.spawn()` without `Stdio::piped()`; `wait_with_output()` then returned empty stdout (the child output leaked into bench-ab's own stdout — 180 raw `.best` lines in the run log), so every floor read `inf` and every row `inconclusive`. The bench-ab gate caught it; the fix is explicit `Stdio::piped()` on both streams. Recorded as friction (ENV-TRAP). The first run still proved the concurrency mechanics: exit 0, wall 1039.11 s, two concurrent rounds, records found per label dir.

#### Gate

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check cargo xtask check` → **PASS**, exit=0, head=a9286e3cc9ab, 16 s, DIRTY-TREE (the standard pre-commit pattern: the suite runs before its own commit). Re-run on the final tree after the Stdio fix: **PASS m1-check2 exit=0 head=a9286e3cc9ab seconds=16** (log `target/suite-logs/m1-check2.log`), DIRTY-TREE for the same reason; the commit carries exactly that tree.
- The plan's gate command, timed:

      cargo xtask bench-ab --rounds 2 target/rosx/release/rosx target/rosx/release/rosx

  → exit 0, wall **1050.94 s** (17 min 31 s), **46/46 `within floor`**, window valid (controls drift 0.8 % within the 3 % limit across 10 control rows), 31 `exact` / 15 `changed`. Records: two per label dir (`target/bench-ab-records/A/`, `…/B/`); the record timestamps put each concurrent round at ~8.5 min. Both children were inside `SWEEP_BUDGET` — the test asserts the 600 s sweep budget internally, and exit 0 proves both passed (M0 measured concurrent boots at ~516 s each).
- Wall-time ratio: the sequential baseline for the same command is 4 sequential boots; M0 measured one solo icount boot at 539.23 s, so the estimate is 4 × 539.23 = 2156.9 s. The measured concurrent wall is 1050.94 s = **48.7 %**, inside the ≤60 % gate. (The baseline is an estimate from M0's single-boot measurement; no 4-boot sequential run was made.)

#### What it proves

Two icount boots run concurrently on this 4-core host inside the sweep budget, without degrading the verdicts (46/46 within floor, controls drift 0.8 %), at less than half the sequential wall time. The judge, not host load, still decides every verdict.

### M2 — phase 2: one round under icount

#### Edits

- `xtask/src/bench_ab.rs`: `DEFAULT_ROUNDS` replaced by `rounds_policy(icount) -> (default, minimum)` — `(1, 1)` under icount, `(3, 2)` under KVM and non-icount TCG — and `resolve_rounds(requested, icount)`, which applies the default when `--rounds` is absent and refuses `--rounds 1` outside icount (message names the alternating order) and any value below the mode's minimum. `bench_ab_command` parses `--rounds` as an option and resolves it after the accelerator and icount decision. Two unit tests pin the defaults and the minimum (20 bench_ab tests pass in the gate). The single-sample floor needed no change: `spread_pct` returns 0.0 below two samples and the existing `floor_adds_both_knife_quantization_terms_to_the_wider_spread` test pins the one-sample floor at the two quantization terms.
- `xtask/src/main.rs`: the usage text states the rounds default and minimum.
- `docs/architecture/boot-media-and-harness.md`: the judge paragraph states the per-mode rounds default and points at the new decision record.
- `docs/decisions/bench-ab-icount-is-the-default-judge.md`: the "about 9 minutes" consequence now describes the default run's shape (one concurrent round, ~9 min total) and points at the new record.
- `docs/decisions/bench-ab-icount-runs-one-round.md`: new decision record, status `decided` (its gate passed; see the deviation below for the one sub-condition that failed as written), with the reason, the alternatives and the revisit trigger.

#### Spin-kernel proof (throwaway, per plans/measurement-harness-impl.md)

- Patch: the 300-iteration zero-seeded wrapping mul-add spin with `black_box`, four lines at the top of `handle_syscall` in `kernel/src/syscall/mod.rs`; built, copied to `/tmp/opencode/rosx-slow-300`, reverted (`git status` shows no kernel file), clean kernel rebuilt; the two ELFs differ. The built spin ELF's `handle_syscall` disassembly keeps a counted loop with a backward branch — the loop was not folded (the M0 lesson applied before spending judge time).

#### Gate

- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-check cargo xtask check` → **PASS m2-check exit=0 head=784be47b63b9 seconds=20**, DIRTY-TREE (the standard pre-commit pattern: the suite runs before its own commit; the commit carries exactly that tree).
- A/A run, default flags (= one icount round): `cargo xtask bench-ab target/rosx/release/rosx target/rosx/release/rosx` → **exit 0, wall 525.72 s (8 min 46 s)**, `rounds=1`, A and B concurrent, **46/46 `within floor`**, no `above floor` or `inconclusive`, window valid (controls drift 0.9 % within the 3 % limit across 10 control rows), 30 `exact` / 16 `changed`. Matches the plan's "~8 min" target; M1's two-round run cost 1050.94 s, so the round saved ~9 min as designed. Records: `target/bench-ab-records/A/bench-x86_64-20261216-003136.txt`, `…/B/bench-x86_64-20261216-003156.txt`.
- Spin run, same flags (`cargo xtask bench-ab target/rosx/release/rosx /tmp/opencode/rosx-slow-300`) → **exit 0, wall 514.32 s (8 min 34 s)**, **34 `above floor`** — exactly the 34 rows run C flagged with two rounds: all 22 `alloc` rows (deltas 28.1–46.2 %), the 11 `alloc_cached` rows ≥ 8192 B (26.3–42.9 %), and `yield` (22.5 %, the minimum). The other 12 rows read `within floor` at −0.3…0.9 % against 1.6–1.9 % floors: 4 `exact` (`alloc_cached` 512/1000/4096, `alloc_churn`) and 8 `changed` at one tick step. Window valid (controls drift 0.9 %). Records: `…/A/bench-x86_64-20261216-004041.txt`, `…/B/bench-x86_64-20261216-003853.txt`.
- **The gate's `exact`-control sub-condition failed as written and is recorded, not waived**: the plan names the two unaffected pure-slab control rows (`alloc_cached` 64 and 256); they read `within floor changed` at 0.3 %, one tick-grid step against 1.6–1.9 % floors — the same per-boot tick-phase lottery that broke M0's bit-identity guard (M0 measured solo-vs-solo at 33/46 bit-identical; this run reached 43/46, and 3 of the 4 pure-slab controls plus `alloc_churn` read `exact`). The maintainer was asked and chose record-and-proceed per the M0 precedent; the plan text stays as-is. The substance the sub-condition guards — untouched rows stay inside the floor while the spin shows — passed with 12× margin at the weakest spin row.

#### What it proves

One icount round of two concurrent boots (~8.8 min) keeps the judge's discriminating power: A/A reads 46/46 `within floor`, and a kernel with a 300-iteration spin injected into every syscall is flagged `above floor` on exactly the 34 rows the spin touches, by 22.5–46.2 % against floors of 1.6–1.9 %. The default judge cost drops from ~50 min (3 sequential rounds) to ~9 min. The rounds policy is pinned by unit tests, and `--rounds 1` outside icount fails with a message naming the alternating order.

### M3 — phase 3: TSC timing under icount (and the viability gate)

#### Edits

- `apps/bench/src/windows.rs`: the sweep clock becomes selectable — a `CLOCK_TSC` flag set once by `main` before the benchmarks spawn (`set_clock_tsc`), `now_ms()` dispatching between `Syscall::now()` and the cycle counter, and `window_bounds_ms()` returning `(100, 150)` ms under the TSC clock versus `(800, 1200)` on the tick clock. `cycle_counter` is the milestone's one `unsafe` token (see the bullet below); the TSC-only constants and code are `cfg(target_arch = "x86_64")`-gated and other architectures refuse the flag via `tsc_supported()`. `elapsed_ms` stays the record's integer-millisecond quantity under both clocks (rounded cycle delta vs tick diff), so the record format, `ops_per_sec`, `ns_per_op`, calibration's algorithm and every harness formula are unchanged.
- `apps/bench/src/main.rs`: `--clock <tick|tsc>` is split out of the argument list before benchmark selection (`split_clock_flag`); an unknown or missing value is refused, and `tsc` is refused off x86_64 with a message.
- `tests-integration/tests/bench_baseline.rs`: sends `bench --clock tsc` when `accel::icount_requested()` — the same env the judge sets, so the record's clock and the judge's floor grid can never disagree.
- `xtask/src/bench_ab.rs`: the floor's grid step becomes clock-aware — `TICK_GRID_MS` (10) / `TSC_GRID_MS` (1) and `record_grid_ms(icount)`; `quantization_pct` and `floor_pct` take the step as a parameter and the judge passes `record_grid_ms(icount)`. Without this the hardcoded 10 ms step would floor TSC records at 33–66 % on 30–50 ms windows and the judge would accuse nothing. The concurrent-round message now says ~2 min. Tests updated and one pins the 1 ms step.
- Docs: `docs/architecture/boot-media-and-harness.md` (floor grid step per clock, the `--clock tsc` rule, window sizes); `docs/rationale/bench-tsc-cycle-counter.md` (new, linked from the doc comment on `cycle_counter`); `docs/decisions/bench-ab-icount-uses-the-tsc-clock.md` (new, status `decided`); the wall-time claims in `bench-ab-icount-runs-one-round.md` and `bench-ab-icount-is-the-default-judge.md` updated to the measured ~1.3 min round; `docs/decisions/gate-baseline-unsafe-raised-2026-12-16.md` (auto-written by `check-style --update-baseline`).

New `unsafe` bullet (per `record-unsafe-or-baseline-raise`):

- `apps/bench/src/windows.rs:127` — `cycle_counter` reads the x86 cycle counter with `_rdtsc`, declared `pub unsafe fn` in the pinned toolchain (nightly-2026-10-03); ring-3 execution and the 1 ns-per-instruction relation were verified in the M0 spike; the read is a bare counter read with no memory or register preconditions, wrapped in the smallest possible block behind `now_ms()`.

#### Deviations (both maintainer-approved, plan text kept as-is per the M0/M2 precedent)

1. **Window parameters: 100/150 ms, not the plan's ≈30/≈50 ms.** Measured, not guessed: at 30/50 the record's integer-millisecond bin is 2–3 % of a window and the MIN=30 ms calibration boundary sits in the convergence zone, so the A/A run read 33/46 `exact` with residuals to 2.4 % and floors of 2.4–5.6 % — the judge would miss regressions below ~5 %. At 100/150 the same physics gives 1.2–1.3 % floors and residuals ≤0.6 %. The maintainer chose 100/150 from the measured table.
2. **Viability condition (2) ("two TSC boots bit-identical on ≥44/46 rows") fails at every window size measured** — 43/46 (raw pair at 30/50), 33/46 (bench-ab pair at 30/50), 41/46 (bench-ab pair at 100/150) — because 1 ms bins make rounding flips unavoidable. The tick clock has the same lottery (M0: solo-vs-solo 33/46, residuals ≤0.94 % against floors ≥1.6 %). The maintainer was shown the table and chose to keep the TSC clock with the deviation recorded; every observed flip lands inside the floor with ≥2× margin, so no verdict depends on the failed wording. Conditions (1) and (3) pass; the plan's M4–M6 fallback is not executed (the decision record carries the reasoning and the alternatives).

#### Gate

- `cargo xtask check`: **PASS m3-check3 exit=0 head=eace76d04459**, DIRTY-TREE (the standard pre-commit pattern). Earlier in the milestone: m3-check FAIL (exit=101, a lifetime error in `split_clock_flag` caught by the x86_32 build surface — the gate doing its job), fixed, then PASS m3-check2.
- Viability condition (1): the three M0 TSC claims — confirmed in M0 §3 (ring-3 `rdtsc` permitted; TSC tracks the virtual clock at 1 ns/instruction within one tick step in 4/4 windows; `_rdtsc` is `unsafe` on the pinned nightly, now recorded).
- Viability condition (2), at the chosen 100/150 ms windows: A/A bench-ab (`cargo xtask bench-ab target/rosx/release/rosx target/rosx/release/rosx`, default flags) → exit 0, **wall 75.59 s**, 46/46 `within floor`, **41/46 `exact`**, every residual ≤0.6 % against 1.2–1.3 % floors, controls drift 0.0 %. **Below the 44/46 wording — recorded as deviation 2.** The 30/50 ms first draft measured: wall 27.83 s, 46/46 within floor, 33/46 exact, residuals ≤2.4 %, floors 2.4–5.6 %, controls drift 2.4 %; a raw concurrent pair at 30/50 agreed on 43/46 rows (the two failing rows were calibration-boundary flips — one boot stopping at 409600 iterations where the other measured just under 30 ms and continued to 819200 — and one 1 ms rounding flip).
- Viability condition (3): spin run (`cargo xtask bench-ab target/rosx/release/rosx /tmp/opencode/rosx-slow-300`, the M2 spin ELF — kernel code unchanged since M2) → exit 0, wall 74.85 s, **34 `above floor` — exactly the 34 rows run C and the M2 gate flagged** (22 `alloc`, 11 `alloc_cached` ≥8192, `yield`), deltas **21.8–46.0 %** against 1.2–1.3 % floors (≥17× margin), controls drift 0.2 %. At 30/50 ms the same run flagged the same 34 rows at 22.3–46.7 %. Same rows, same direction, as the tick clock.
- Wall time of the default judge: **525.72 s (M2, tick clock) → 75.59 s (7.0×)**; the plan's 1–2 min target is met. The 30/50 ms variant reached 27.83 s (19×) but was rejected on floor width (deviation 1).
- Not run: the KVM path (unchanged code path, no claim made about it) and x86_32 boots (x86_32 refuses the flag; its build surface passes in the gate).

#### What it proves

Under icount the bench sweep measures its windows with the cycle counter at 100/150 ms and the default judge costs 75.6 s instead of 525.7 s, with verdicts at least as good as the tick clock's: smaller floors (1.2–1.3 % vs 1.6–1.9 %), smaller residuals (≤0.6 % vs ≤0.94 %), and the spin injection flagged on exactly the same 34 rows at ≥17× the floor. The kernel, the ABI and the record format are untouched; the only `unsafe` is the counter read, baselined and reasoned.

## V — merge evidence

- `bash .claude/skills/xtask-verify/scripts/suite.sh v-check2 cargo xtask verify` → **PASS v-check2 exit=0 head=51bd7e3bd4d0 seconds=346** (log `target/suite-logs/v-check2.log`): gate, build, integration on every arch and boot-test all green — 202 `test result: ok` lines, boot-test 26 checkpoints / 0 failures, on the clean tree at the final head.
- The first verify attempt (`v-check`) FAILed at `vfs_hdd_flow` (x86_64): two runs timed out waiting for `rose>` after a command with an **empty** capture — the catalogued zero-echo input flake (`plans/integration-flakiness-assessment-2026-11-20.md` §M2: i8042 queue overflow under TCG stalls; `send_line` has no retry). The single target was rerun: FAIL once, **PASS in 13 s on the third run at the same head** (`v-check-rerun-vfs_hdd_flow-x86_64`). No file in this PR touches the input path; the failure was the flake, and `v-check2` then passed the full suite.
- Before and after, the default `bench-ab` judge (this host, icount TCG):
  - before: ~50 min (3 sequential rounds; `docs/decisions/bench-performance-authority.md`), M0's one solo boot 539.23 s, M2's one-round tick-clock run 525.72 s.
  - after: **75.59 s** (one concurrent round, TSC clock, head `51bd7e3`), 46/46 within floor, window valid, spin proof intact (34 rows at 21.8–46.0 % against 1.2–1.3 % floors, wall 74.85 s).

### Review round 1 (PR #227, review of `94c4988`)

Three comments from the maintainer; all three addressed in one commit.

1. **Required — `sibling.kill()` orphaned the sibling's QEMU** (`xtask/src/bench_ab.rs`): `Child::kill` signals only the `cargo` child; the test binary and the QEMU under it are descendants and survived. Fixed with a process-group kill, approved by the maintainer when asked (the fix needs `libc`, a new dependency edge for `xtask`): `spawn_bench_round` spawns every round with `process_group(0)`, and the failure path calls `kill_process_group(sibling.id())` (`libc::killpg`, SIGKILL) before waiting. The failing child itself needs no group kill — `wait_with_output` returned, so its `cargo` exited, and `cargo` exits only after its test binary (and with it the QEMU session's `Drop`) is done. One new `unsafe` token:

   - `xtask/src/bench_ab.rs:598` — `kill_process_group` sends SIGKILL to the sibling's process group via `libc::killpg`; std cannot signal a process group, `Child::kill` would orphan the sibling's QEMU, and a failed `killpg` on an already-dead group is ignored by design. Baseline raised (`unsafe xtask 1`, `docs/decisions/gate-baseline-unsafe-raised-2026-12-17.md`); rationale `docs/rationale/bench-ab-sibling-kill.md`.

   The first gate run (`review-fix1`) FAILed at check-arch — `xtask: depends on libc, which its rule does not allow` — the dependency-arrow gate doing its job; `xtask/arch-rules.txt` gained `libc` under the maintainer's approval, then **PASS review-fix2 exit=0 head=94c4988c80bf seconds=19** (DIRTY-TREE, pre-commit pattern).

   Proof the claim now holds, two parts. (a) Group membership during a live round (`ps -eo pid,pgid,ppid,comm` at ~18 s into a normal run): both `cargo` children are group leaders (pgid == own pid) and each of their `bench_baseline` test binary and `qemu-system-x86` process carries that same pgid — one `killpg(sibling.id())` reaches the whole tree. (b) The failure path end-to-end: with a 256 MiB file as kernel A (mcopy overflows the 16 MiB boot master, the child fails in 0.25 s) bench-ab exits 1 naming kernel A, the sibling's group is signalled and waited, and no `qemu-system`, `bench_baseline` or `cargo test` process survives.

2. **Question — x86_32 + icount had no defined result** (`tests-integration/tests/bench_baseline.rs`): with `ROSX_ARCH=x86_32 ROSX_QEMU_ICOUNT=1` the test sent `bench --clock tsc`, the bench app refused the flag on x86_32, and the test died on the 600 s sweep timeout with no message. Fixed: the test now panics up front with a message naming the architecture and `docs/todo/x86-32-icount-sweep-budget.md` — a defined, immediate failure. (Before M3 the same configuration ran the tick clock and failed on the sweep budget; neither outcome was clear.)

3. **Note — missing EOF newlines** in `apps/bench/src/windows.rs` and `xtask/src/bench_ab.rs`: restored.

- Gate: **PASS review-fix2** (above). The `v-check2` verdict at `51bd7e3` is stale by the rule "do not cite a verdict across a gate change" — this commit touches `xtask/` — so `cargo xtask verify` re-runs on the new head; its verdict is recorded below once it lands.
- Merge evidence re-run on the review head: `bash .claude/skills/xtask-verify/scripts/suite.sh v-check3 cargo xtask verify` → **PASS v-check3 exit=0 head=c1577486ca30 seconds=346** (log `target/suite-logs/v-check3.log`): gate, build, integration on every arch and boot-test all green, no flake this time. This verdict supersedes `v-check2` (head `51bd7e3`) for merge purposes.

### Review round 2 (PR #227, review of `1acd21d`)

Two comments from the maintainer; both addressed in one commit.

1. **Required — `process_group(0)` detached the rounds from the terminal foreground group** (`xtask/src/bench_ab.rs:510`): Ctrl-C reached bench-ab but not the `cargo` children, their test binaries or QEMU; an interrupted run left QEMU alive for the rest of its round. Fixed with the reviewer's first option — a SIGINT handler: `bench_ab_command` installs `forward_sigint_to_live_rounds` before the round loop (panicking if `libc::signal` reports `SIG_ERR`, so the pin cannot silently rot), each live round's pid is stored in `LIVE_ROUND_PIDS` between spawn and wait, and the handler calls `kill_process_group` for every live pid, then restores `SIG_DFL` and re-raises so bench-ab dies of the signal itself. The handler holds only async-signal-safe calls (`killpg`, atomic loads, `raise`); `process::exit` is deliberately kept out of signal context. Four new `unsafe` tokens (the handler's `unsafe extern "C"` declaration and its `libc::signal`/`libc::raise` block, the installer's `libc::signal` block and its handler cast):

   - `xtask/src/bench_ab.rs:626` — `forward_sigint_to_live_rounds` is a signal-context handler; `unsafe extern "C"` is the ABI the C library calls through, and the body is restricted to async-signal-safe calls.
   - `xtask/src/bench_ab.rs:633` — the handler restores `SIG_DFL` and re-raises with `libc::signal`/`libc::raise` so bench-ab dies of the default action; both are FFI into the C library.
   - `xtask/src/bench_ab.rs:644` — `install_sigint_forwarder` registers the handler with `libc::signal`; std has no signal API.
   - `xtask/src/bench_ab.rs:647` — this libc's `sighandler_t` is a `usize`, so the handler is cast through `unsafe extern "C" fn(i32)` to install.

   Baseline raised (`unsafe xtask 5`, `docs/decisions/gate-baseline-unsafe-raised-2026-12-17-2.md`); rationale extended in `docs/rationale/bench-ab-sibling-kill.md`.

   Gate: **PASS review2-check exit=0 head=1acd21df004a seconds=16** (DIRTY-TREE, pre-commit pattern).

   Proof end-to-end: a normal icount bench-ab was started, SIGINT sent to the xtask process ~14 s in (both rounds live, each `cargo` → test binary → `qemu-system-x86` tree up per `ps`); bench-ab exited 130 (128 + SIGINT — the handler forwarded, then died of the default disposition) and two seconds later no `qemu-system`, `bench_baseline` or `cargo test` process survived. The same session's first attempt completed a full run to a valid verdict before the signal was delivered, pinning that the spawn/wait pid tracking does not disturb the normal path.

2. **Note — `docs/rationale/bench-ab-sibling-kill.md` had no final newline**: restored (same `write`-tool artifact as round 1; logged as friction).

- Merge evidence re-run on the review head: `bash .claude/skills/xtask-verify/scripts/suite.sh v-check4 cargo xtask verify` → **PASS v-check4 exit=0 head=e575c823912d seconds=346** (log `target/suite-logs/v-check4.log`): gate, build, integration on every arch and boot-test all green, no flake. This verdict supersedes `v-check3` (head `c157748`) for merge purposes.

### Merge with main (pre-merge step)

main moved on with #222 (runner registry decoupling), #224 (Platform trait) and a new final-newline gate rule; `git merge origin/main` conflicted in four files, resolved in `2bb65f3`:

- `xtask/Cargo.toml` / `xtask/arch-rules.txt`: kept both dependency stories — this branch's `libc` for the process-group kill and main's `runner-core`/`runner-registry`; main's `x86-runner` line replaced the branch's stale one.
- `Cargo.lock`: taken from main, then regenerated the single xtask→libc edge by building.
- `xtask/src/bench_ab.rs`: kept the branch's two record tests; main's side of the conflict was only its EOF-newline fix.
- The new final-newline rule flagged three earlier files of this branch (`bench-ab-icount-runs-one-round.md`, `bench-ab-icount-uses-the-tsc-clock.md`, `bench-tsc-cycle-counter.md`); newlines appended — same `write`-tool artifact the friction log already records.

Gate on the merge result: **PASS merge-main2 exit=0 head=32d9a7953711 seconds=23** (DIRTY-TREE, pre-commit pattern; the pre-commit hook then re-ran the gate green at the merge commit). The merge touches kernel/, arch/ and xtask/, so every verdict above is stale for merge purposes; `cargo xtask verify` re-runs on the merge head, verdict recorded below once it lands.

The first post-merge verify (**FAIL v-check5 exit=101 head=2bb65f374a7a seconds=37**) caught a semantic merge break the gate does not: #222 removed the `tests_integration::arch::Arch` enum, and the round-1 x86_32+icount guard in `bench_baseline.rs` imported it — `cargo xtask check` does not compile that ignored test target, verify does. Fixed to main's pattern (`arch::current().facts().name`, as `disk_boot.rs` already does), gate **PASS merge-fix exit=0 head=2bb65f374a7a seconds=15**, target compiles.
- Merge evidence on the merged head: `bash .claude/skills/xtask-verify/scripts/suite.sh v-check6 cargo xtask verify` → **PASS v-check6 exit=0 head=a22acda1d19a seconds=348** (log `target/suite-logs/v-check6.log`): gate, build, integration on every arch and boot-test all green, no flake. This verdict supersedes `v-check4` (head `e575c82`) for merge purposes; the merge touches kernel/, arch/ and xtask/.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | TSC spike's pure wrapping-mul/add loop was eliminated by the release optimizer (closed form, mod-2^64 is a ring); the first spike run measured a dead loop and looked like a pass | ENV-TRAP | one wasted spike boot plus a host-side verification cycle (~10 min)
M0 | the plan's 44/46-vs-solo bit-identity guard failed because boot-to-boot bit-identity does not hold on this host (solo-vs-solo 33/46); the premise came from another host's records | PLAN-DEFECT | one extra solo boot (~9 min) to discriminate plus one maintainer question
M1 | the spawn/collect split used cmd.spawn() without Stdio::piped(); wait_with_output() then returned empty stdout and every floor read inf — caught by the bench-ab gate, not by the unit tests | ENV-TRAP | one 17-minute gate re-run
M2 | the plan gate's exact-control sub-condition depends on boot-to-boot bit-identity, which this host does not guarantee (M0 measured solo-vs-solo 33/46); alloc_cached 64/256 read changed at one tick step while the gate's substance passed with 12x margin | PLAN-DEFECT | one maintainer question; plan text kept as-is per the M0 precedent
M3 | the plan's 30/50 ms TSC windows and its 44/46 bit-identity viability condition collide with the record's integer-millisecond field (a 1 ms rounding bin is 2-3 % of a 30 ms window, and the MIN boundary sits in the calibration convergence zone); no window size reaches 44/46 | PLAN-DEFECT | four judge runs (~4 min total, cheap because the TSC clock had already cut them to ~30 s) plus one maintainer question with a measured table
V | vfs_hdd_flow failed twice with the catalogued zero-echo signature (empty capture, 60 s timeout after a send_line) and passed on the third run at the same head — a catalogued flake, not a regression, but it cost one full verify abort plus two reruns | ENV-TRAP | one aborted verify (~4 min) plus two single-target reruns (~2 min)
R1+R2 | the `write` tool stripped the trailing newline from every file it created (`windows.rs`, `bench_ab.rs` in round 1; the rationale file in round 2), and each strip cost a review note until `tail -c 2 | xxd` became the habit | ENV-TRAP | two review-note rounds on the same artifact
