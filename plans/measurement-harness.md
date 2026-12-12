# Measurement harness — KVM-capable boots and an A/B judge for benchmarks

> **Status:** planned (2026-12-10), DRAFT for maintainer approval. Written against `main@de9a630`. Nothing in this plan is built yet.
> **Origin:** the review rounds of PR #216 showed that kernel changes were judged by ad-hoc scripts, one boot per kernel and an unmeasured noise floor. PR #217 landed the KVM-capable calibration and the profiler. This plan builds the rest of the tooling as its own change, before the static dispatch plan (`plans/static-dispatch-platform-v2.md`, its own PR), whose M0 depends on it.
> **Evidence base:** `tests-integration/src/bench_history.rs`, `tests-integration/tests/bench_baseline.rs`, `tests-integration/src/qemu.rs`, `apps/bench/src/windows.rs`, `xtask/tcgprof/README.md`, `docs/rationale/pit-lapic-calibration.md`, `docs/architecture/boot-media-and-harness.md`, `benchmarks/`, the PR #216 impl log (friction log, KVM table).
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/boot-media-and-harness.md` and the `qemu-integration-debugging` and `xtask-verify` skills first. The host must have `/dev/kvm` and QEMU for M1 onward; without them stop at M0 and say so.

## Goal

A. **One accelerator knob.** The integration harness boots QEMU under `kvm` or `tcg` on request, and refuses to fall back silently. The bench record states which accelerator ran.
B. **One A/B judge.** `cargo xtask bench-ab <elf>...` boots kernels alternately, applies window controls, and prints one verdict word per row, with the noise floor measured from an A/A run.
C. **A known noise floor.** The floor of the bench protocol under KVM is measured, its source named, and the protocol changed only where a measurement shows a source.
D. **A recorded decision** on whether `-icount` gives deterministic bench rows.

Unchanged: kernel code, ABI, `system/`, `protocol/*`, `unsafe` counts, the 486 floor. The change touches `tests-integration/`, `xtask/`, and `apps/bench/` only if M2 shows a cause there.

## Today

- Records: `bench_history.rs` renders and parses records with a header (`kvm_available`, `virtualization`, ...) and rows keyed by identity; `compare` flags a drop beyond a fixed `tolerance_pct` of `ops_per_sec`; `latest_record` picks the baseline by file order. **Unverified:** whether `latest_record` can pick a record of another accelerator or arch; M0 settles it.
- `apps/bench/src/windows.rs`: each row calibrates to at least 200 ms (`MIN_WINDOW_MS`), warms up, runs 3 repetitions, reports best-of-3, with `MAX_ITERATIONS = 4 000 000`. Timing uses `Syscall::now()` in milliseconds. PR #216 attributed a ±12 % KVM floor to 1 ms quantization. **Unverified:** that claim does not fit a 200 ms window (0.5 %); only rows capped by `MAX_ITERATIONS` run shorter. M2 finds the real source.
- PR #216's KVM numbers: one boot per kernel, five kernels, pure-user control rows spread 12.5 %.
- The harness launches QEMU from `tests-integration` (`qemu.rs`/`arch.rs`); **Unverified:** the exact launch site and whether an accelerator argument is already passed. M1 locates it. `xtask/tcgprof/execlog-shim.sh` injects `-accel` through PATH and is a profiler tool, not the knob.
- KVM boot works on x86_64 since PR #217; ~2–3 s boot stalls remain (`docs/todo/chase-the-remaining-boot-stalls-under-kvm.md`).
- **Unverified:** KVM for `qemu-system-i386` with the 486-floor kernel; `-icount` with the harness and the PIT-based calibration.

## Design

- `ROSX_QEMU_ACCEL=kvm|tcg` selects the accelerator in `tests-integration`. Unset means today's default. `kvm` aborts the run when `/dev/kvm` is not usable. The resolved accelerator and the QEMU command line go into the record header, and `compare`/`bench-ab` refuse to compare records of different accelerators.
- `bench-ab` is a subcommand of `xtask` that drives the existing `bench_baseline` test per kernel, so it reuses boot, record and parse code. It runs ≥ 3 rounds, alternating kernel order each round, on one disk and in one session.
- Pure functions (median, spread, floor, verdict, control check) live in a small module with unit tests; process orchestration stays thin.
- Verdict vocabulary: `above floor`, `within floor`, `inconclusive` (floor larger than the effect asked about). Nothing else.
- Window controls: the pure-user `alloc_cached` rows up to 2048 B. A window whose controls drift more than 3 % across kernels is invalid and reported as such.
- Records go to `benchmarks/`, chosen by explicit path or by header match, never by modification time.

## Milestones

### M0 — pin the behaviour

Characterisation tests on unchanged code: `parse_record`/`render_record` round trip, `compare` at the tolerance edge, `latest_record` ordering, `context_mismatches`. Settle the first **Unverified** (can `latest_record` cross accelerators or arches). Record the QEMU launch site in the impl log.

Gate: `cargo xtask check`; the new tests pass on the unchanged code; the impl log names the launch site.

### M1 — accelerator knob

Add `ROSX_QEMU_ACCEL`; header fields `accel` and `qemu_cmdline`; cross-accelerator comparison refused. Document it in `boot-media-and-harness.md` and the `qemu-integration-debugging` skill.

Gate: `cargo xtask check`; `ROSX_QEMU_ACCEL=kvm` boot of the x86_64 kernel reaches the shell prompt and the record header says `accel=kvm`; with `/dev/kvm` hidden the run aborts; `cargo xtask test` unchanged under the default.

### M2 — find the noise floor and its source

Run the unchanged `main` kernel as A/A: ≥ 5 boots under KVM and under TCG, x86_64. Record per-row spread. For each row above 3 % spread, name the source from measurements (iteration cap, millisecond quantization, host frequency scaling, boot-to-boot placement) and change the protocol only for a named source (for example raise `MAX_ITERATIONS` for capped rows). Keep the chosen settings and the measured floor in the impl log.

Gate: `cargo xtask check`; the impl log holds the A/A table and a named source for every row above 3 %, or `inconclusive` for rows without one; the bench suite still passes under TCG.

### M3 — `cargo xtask bench-ab`

Implement the judge as designed, with unit tests for the pure functions (median, spread, verdict, control check, window validity). The first run is `bench-ab main main`. It must print `within floor` for every row, or the tool is wrong.

Gate: `cargo xtask check`; unit tests pass; `bench-ab main main` under KVM prints `within floor` on every row; `bench-ab` with a deliberately slowed kernel (a throwaway build with a busy loop in the syscall entry) prints `above floor` on the kernel-entry rows and `within floor` on the controls.

### M4 — icount decision

Boot with `-icount shift=0,sleep=off` under TCG with the PR #217 calibration. Decide whether bench rows become a deterministic function of guest instructions (same kernel twice gives equal rows, or equal within 0.1 %). Record the decision `bench-performance-authority` in `docs/decisions/`. If icount works, add it to `bench-ab` as a second verdict column.

Gate: `cargo xtask check`; the decision record exists with the two-run table.

### M5 — x86_32 under KVM

Try `qemu-system-i386 -accel kvm` with the 486-floor kernel under M1's knob. Record whether it boots and benches, and the noise floor if it does. If it fails, record the failure and use TCG or icount for x86_32 in later plans.

Gate: the impl log holds the result and, if it fails, a `docs/todo/` file with the symptom.

### V — merge evidence

`cargo xtask verify` through `xtask-verify` on the final head. The PR body states the accelerators and arches run, the A/A floor, and what was not run (real hardware).

## Out of scope

- Any kernel change, including the static dispatch refactor (`plans/static-dispatch-platform-v2.md`, its own plan PR).
- The remaining KVM boot stalls: `docs/todo/chase-the-remaining-boot-stalls-under-kvm.md`.
- Real-hardware benchmarking.
